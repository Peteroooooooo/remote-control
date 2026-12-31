use super::*;
use super::hosting::serve_term;
use super::relay::their_relay;

/// A device not seen on the LAN for this long loses its LAN card (if not listed).
const LAN_FORGET: Duration = Duration::from_secs(10);
/// How often the status of a connected device is refreshed.
const STATUS_EVERY: Duration = Duration::from_secs(2);
/// A connected device is said hello to again every this many `STATUS_EVERY`.
const HELLO_AGAIN: u32 = 5;
/// A LAN-only temporary peer is probed more often with a shorter wait so a
/// silent disconnect on the LAN is detected in ~4-6 s instead of ~10-15 s.
const LAN_HELLO_AGAIN: u32 = 2;
const LAN_ASK_WAIT: Duration = Duration::from_secs(2);
/// After it refused this computer, a device is tried again this much later.
const REFIND_EVERY: Duration = Duration::from_secs(15);
/// A device that is not connected is tried again `REDIAL_FIRST` after the
/// first failed try, twice as long after each one more, up to `REDIAL_CAP`
/// (`rc_node::peer_book::redial_wait`). Any wake-up (another network, the
/// device on the LAN or calling in, a retry, the lobby window opening) starts over.
/// A deleted device that was not told yet is tried this many times per run.
const FORGOTTEN_TRIES: u32 = 2;
/// Hello on a connection while the device has a newer one to this computer:
/// this long for the answer before the newer one shows the card.
const RIVAL_ASK_WAIT: Duration = Duration::from_secs(2);
/// An incoming connection's path is logged once selected, or after this.
const PATH_LOG_WAIT: Duration = Duration::from_secs(1);
/// Cooldown before upgrading a public-only lobby connection to the peer's
/// self-hosted relay.
const RELAY_UPGRADE_COOLDOWN: Duration = Duration::from_secs(20);

impl Peer {
    pub(super) fn new() -> Peer {
        Peer {
            name: String::new(),
            met: None,
            lan: None,
            code_addrs: Vec::new(),
            token: None,
            invite: None,
            home: Vec::new(),
            reached_at: None,
            wan_hints: None,
            view_hints: Vec::new(),
            status: Status::Checking,
            rtt_filter: MeetRtt::default(),
            since: None,
            public_since: None,
            conn: None,
            wake: Arc::new(Notify::new()),
            running: false,
            ask: Ask::None,
            say_no: false,
            keeper: None,
            keep_after: None,
            keep_wait: KEEP_WAIT,
            redial: 0,
            phone: false,
            platform: proto::PLATFORM_PC,
            form: proto::FORM_UNKNOWN,
            version: String::new(),
            called: None,
            last_relay_upgrade: None,
            last_lan_upgrade: None,
        }
    }

    pub(super) fn fresh_view_hints(&self) -> impl Iterator<Item = SocketAddr> + '_ {
        self.view_hints.iter().filter(|(_, t)| t.elapsed() < VIEW_HINT_TTL).map(|(a, _)| *a)
    }

    pub(super) fn on_lan(&self) -> bool {
        self.lan.is_some_and(|(_, t)| t.elapsed() < LAN_FORGET)
    }

    fn on_lan_conn(&self) -> bool {
        self.conn.as_ref().is_some_and(is_lan_conn)
    }

    pub(super) fn lan_active(&self) -> bool {
        self.on_lan() || self.on_lan_conn()
    }
}

fn is_lan_conn(c: &Connection) -> bool {
    c.close_reason().is_none() && net::lan_addr(c).is_some()
}

/// Whether a lobby connection stuck on a public relay without a direct path
/// should upgrade onto the peer's self-hosted relay.
pub(super) fn should_upgrade_public_relay(
    kind: PathKind,
    has_direct: bool,
    elapsed: Duration,
    peer_has_self_hosted: bool,
    cooldown_ok: bool,
) -> bool {
    kind == PathKind::Public
        && !has_direct
        && cooldown_ok
        && rc_node::policy::RelayUpgradePolicy::desktop()
            .should_upgrade_public_relay(peer_has_self_hosted, false, elapsed)
}

impl Shared {
    /// Makes sure `id` has a peer entry and a running task.
    pub(super) fn ensure(self: &Arc<Self>, st: &mut St, id: EndpointId) {
        self.ensure_after(st, id, Duration::ZERO);
    }

    /// `ensure`, a new task making its first try `delay` from now (or when woken).
    pub(super) fn ensure_after(self: &Arc<Self>, st: &mut St, id: EndpointId, delay: Duration) {
        if id == self.me {
            return;
        }
        let p = st.peers.entry(id).or_insert_with(Peer::new);
        if !p.running {
            p.running = true;
            let wake = p.wake.clone();
            tokio::spawn(peer_loop(self.clone(), id, wake, delay));
        } else {
            p.wake.notify_one();
        }
    }

    /// Where to look for `id`: its addresses, and relays (its home, this
    /// computer's own relay, and the public ones every other round when its
    /// home is unknown or did not work; only every `net::PUBLIC_EVERY_SELF_HOSTED`
    /// rounds when its home is a self-hosted relay).
    pub(super) fn dial_plan(&self, st: &St, id: &EndpointId, round: u32) -> (Vec<SocketAddr>, Vec<RelayUrl>) {
        let p = st.peers.get(id);
        let d = st.store.devices.iter().find(|d| d.id == *id);
        let pending = st.pending_enrolls.code(id);
        let mut addrs: Vec<SocketAddr> = pending.map(|c| c.addrs.clone()).unwrap_or_default();
        if let Some(p) = p {
            if let Some((a, _)) = p.lan.filter(|_| p.on_lan()) {
                addrs.push(a);
            }
            // 房间临时设备只能补入当前可见的局域网地址，不能用旧地址或中转。
            if pending.is_none() && d.is_none() && p.met == Some(Met::Room) {
                addrs.retain(|a| self.lan_open(st) && net::is_lan(a.ip()));
                return (addrs, Vec::new());
            }
            addrs.extend(p.reached_at);
            addrs.extend(p.code_addrs.iter().copied());
        }
        if let Some(d) = d {
            addrs.extend(d.addrs.iter().copied());
        }
        let mut seen = BTreeSet::new();
        addrs.retain(|a| seen.insert(*a));
        // A LAN-only or EasyTier-room temporary peer stays local; never dial it via relays.
        if pending.is_none() && d.is_none() && p.is_some_and(|p| p.met == Some(Met::Lan)) {
            addrs.retain(|a| net::is_lan(a.ip()));
            return (addrs, Vec::new());
        }
        let public_ok = st.settings.public_relays;
        let disabled = st.settings.disabled_relay_urls();
        let mut relays: Vec<RelayUrl> = Vec::new();
        if let Some(c) = pending {
            match &c.find {
                Find::Relay(urls) => relays.extend(
                    rc_net::net::filter_disabled_relays(urls, &disabled)
                        .into_iter()
                        .filter(|u| public_ok || net::public_index(u).is_none()),
                ),
                Find::Public(n) if public_ok => relays.extend(net::public_relay(*n)),
                _ => {}
            }
        }
        let home: Vec<RelayUrl> = rc_net::net::filter_disabled_relays(
            &match p.map(|p| &p.home).filter(|h| !h.is_empty()) {
                Some(h) => h.clone(),
                None => d.map(|d| d.relays.clone()).unwrap_or_default(),
            },
            &disabled,
        );
        relays.extend(home.iter().filter(|h| public_ok || net::public_index(h).is_none()).cloned());
        relays.extend(own_map(&st.settings.active_relays(), &st.relay_active).unwrap_or_default());
        if public_ok && net::public_round(&home, round) {
            relays.extend(net::public_relays());
        }
        let mut seen = BTreeSet::new();
        relays.retain(|r| seen.insert(r.to_string()));
        (addrs, relays)
    }

    /// Offline Meet alone appends viewer-only candidates. Keep the boundary from
    /// this attempt: a mixed-route handshake failure can't identify the bad socket.
    pub(super) fn meet_plan(&self, st: &St, id: &EndpointId, round: u32) -> (Vec<SocketAddr>, Vec<RelayUrl>, usize) {
        let (mut addrs, relays) = self.dial_plan(st, id, round);
        #[cfg(feature = "desktop")]
        if !is_lan_temp(st, id) && let Some(addr) = self.easytier.cached_candidate(*id)
            && !addrs.contains(&addr)
        {
            addrs.push(addr);
        }
        let hint_start = addrs.len();
        if st.store.get(id).is_some_and(|d| !d.tell) && let Some(p) = st.peers.get(id)
            && p.conn.as_ref().is_none_or(|c| c.close_reason().is_some())
        {
            for addr in p.fresh_view_hints() {
                if !addrs.contains(&addr) { addrs.push(addr); }
            }
        }
        (addrs, relays, hint_start)
    }

    pub(super) fn purge_failed_meet(&self, st: &mut St, id: &EndpointId, addrs: &[SocketAddr], hint_start: usize) -> bool {
        let hints = &addrs[hint_start..];
        if hints.is_empty() {
            return self.purge_cached_addrs(st, id, Some(addrs));
        }
        if let Some(p) = st.peers.get_mut(id) {
            let before = p.view_hints.len();
            p.view_hints.retain(|(a, _)| !hints.contains(a));
            return before != p.view_hints.len();
        }
        false
    }

    /// Session endpoints use a fresh socket. Prefer the live path but keep
    /// distinct saved routes and the peer's advertised public fallback.
    pub(super) fn session_plan(&self, st: &St, id: &EndpointId) -> (Vec<SocketAddr>, Vec<RelayUrl>) {
        let (addrs, relays)=self.session_base_plan(st,id);
        #[cfg(feature = "desktop")]
        let addrs = {
            let mut addrs=addrs;
            if !is_lan_temp(st,id) && let Some(a)=self.easytier.cached_candidate(*id) && !addrs.contains(&a) { addrs.push(a); }
            addrs
        };
        (addrs,relays)
    }

    pub(super) fn session_base_plan(&self, st: &St, id: &EndpointId) -> (Vec<SocketAddr>, Vec<RelayUrl>) {
        let (mut addrs, mut relays) = self.dial_plan(st, id, 0);
        if is_lan_temp(st, id) || is_room_temp(st, id) {
            return (addrs, relays);
        }
        let peer = st.peers.get(id);
        let live = peer.and_then(|p| p.conn.as_ref())
            .filter(|c| c.close_reason().is_none()).and_then(net::direct_addr);
        let lan = peer.and_then(|p| p.lan.filter(|_| p.on_lan()).map(|(a, _)| a));
        #[cfg(feature = "desktop")]
        let live = live.filter(|a| !a.ip().to_canonical().is_loopback());
        if live.is_some() || lan.is_some() {
            addrs = net::merge_live_addrs(live, lan, &addrs);
        }
        let disabled = st.settings.disabled_relay_urls();
        let home = peer
            .and_then(|p| rc_net::net::filter_disabled_relays(&p.home, &disabled).into_iter().next())
            .or_else(|| st.store.get(id).and_then(|d| rc_net::net::filter_disabled_relays(&d.relays, &disabled).into_iter().next()));
        if home.as_ref().is_some_and(|u| net::public_index(u).is_none()) {
            relays.retain(|u| net::public_index(u).is_none());
        } else if st.settings.public_relays {
            for u in net::public_relays() {
                if !relays.iter().any(|r| rc_net::select::same_relay(r, &u)) {
                    relays.push(u);
                }
            }
        }
        (addrs, relays)
    }
}

/// Only a listed, idle peer may use this fallback. A new paste changes redial.
/// Code addresses/tokens can outlive an incoming meet, so don't use them as
/// a freshness signal after the ordinary dial has already timed out.
pub(super) fn saved_refresh_addrs<'a>(
    store: &'a Store, peer: Option<&Peer>, id: &EndpointId, redial: u64,
) -> Option<&'a [SocketAddr]> {
    let p = peer?;
    if p.redial != redial || p.on_lan()
        || p.conn.as_ref().is_some_and(|c| c.close_reason().is_none()) {
        return None;
    }
    Some(&store.get(id)?.addrs)
}

impl Shared {
    fn saved_port_targets(&self, id: &EndpointId, redial: u64) -> Vec<std::net::Ipv4Addr> {
        if self.is_stopped() || !self.opts.lan { return Vec::new(); }
        let st = self.st.lock().unwrap();
        // No relay configured, not just a round that happened to skip public relays.
        if st.settings.public_relays || !self.dial_plan(&st, id, 0).1.is_empty() {
            return Vec::new();
        }
        saved_refresh_addrs(&st.store, st.peers.get(id), id, redial)
            .map(discovery::saved_query_ips).unwrap_or_default()
    }
}

pub(super) const SAVED_PORT_REFRESH_EVERY: Duration = Duration::from_secs(30);

pub(super) fn saved_refresh_due(
    usable: bool, has_fallback: bool, outcome: &net::DialOutcome,
    last: Option<Instant>, now: Instant,
) -> bool {
    // The transport can report its own timeout before the outer dial budget
    // expires. Active handshake/authentication failures are not stale ports.
    let timed_out = match &outcome.result {
        net::DialResult::TimedOut => true,
        net::DialResult::Failed(err) => net::is_connect_timeout(err),
        net::DialResult::Connected(_) => false,
    };
    usable && !has_fallback && timed_out && !outcome.poisoned_addrs
        && last.is_none_or(|t| now.saturating_duration_since(t) >= SAVED_PORT_REFRESH_EVERY)
}

async fn dial_saved_port(
    sh: &Shared, id: EndpointId, redial: u64, ips: &[std::net::Ipv4Addr], tried: &[SocketAddr],
) -> Option<Connection> {
    let hint = discovery::saved_port_hint(&sh.me, &id, ips, tried).await?;
    let SocketAddr::V4(hint_v4) = hint else { return None };
    let current = || sh.saved_port_targets(&id, redial).contains(hint_v4.ip());
    if !current() { return None; }
    // Keep the hint separate from the normal round and its cache-purge path.
    // Only the ordinary authenticated meet/hello may report presence or save a route.
    let target = net::dial_addr(id, &[hint], &[]);
    let conn = tokio::time::timeout(Duration::from_secs(2), sh.ep().connect(target, meet::ALPN))
        .await.ok()?.ok()?;
    current().then_some(conn)
}

/// Keeps a meet connection to `id` while it should have a card (see the module comment).
/// The first try is `delay` from now, or sooner when woken.
async fn peer_loop(sh: Arc<Shared>, id: EndpointId, wake: Arc<Notify>, delay: Duration) {
    if !delay.is_zero() {
        let _ = tokio::time::timeout(delay, wake.notified()).await;
    }
    // Failed tries in a row (`redial_wait`); any wake-up starts over.
    let mut round = 0u32;
    let mut last_refresh = None;
    'dial: loop {
        let (addrs, relays, hint_start, lan_fallback, invite, redial, no_route) = {
            let mut st = sh.st.lock().unwrap();
            if !sh.wanted(&st, &id) {
                // LAN 消失时房间快照可能没有变化，直接沿用当前拨号任务。
                if !sh.is_stopped() && is_lan_temp(&st, &id) && sh.easytier_has_peer(id) {
                    st.peers.get_mut(&id).unwrap().met = Some(Met::Room);
                    round = 0;
                    continue;
                }
                if let Some(p) = st.peers.get_mut(&id) {
                    p.running = false;
                    if matches!(p.met, Some(Met::Lan | Met::Room)) {
                        p.met = None;
                    }
                    if let Some(c) = p.conn.take() {
                        c.close(0u32.into(), b"forgotten");
                    }
                }
                st.peers.retain(|k, p| *k != id || p.met.is_some() || p.on_lan());
                drop(st);
                sh.changed();
                return;
            }
            let (addrs, relays, hint_start) = sh.meet_plan(&st, &id, round);
            let lan_fallback = if relays.is_empty() {
                st.peers
                    .get(&id)
                    .and_then(|p| p.lan.filter(|_| p.on_lan()).map(|(a, _)| a))
                    .filter(|a| addrs.contains(a))
                    .into_iter()
                    .collect()
            } else {
                Vec::new()
            };
            let no_route = addrs.is_empty() && is_room_temp(&st, &id);
            (
                addrs,
                relays,
                hint_start,
                lan_fallback,
                st.peers.get(&id).and_then(|p| {
                    let invite = rc_net::net::filter_disabled_relays(p.invite.as_deref()?, &st.settings.disabled_relay_urls());
                    (!invite.is_empty()).then_some((invite, p.token?))
                }),
                st.peers.get(&id).map_or(0, |p| p.redial),
                no_route,
            )
        };
        if let Some((relay, token)) = invite {
            sh.bring_code(id, &relay, token, round).await;
        }
        round += 1;
        rc_relay::tls::learn_all(&relays);
        #[cfg(test)]
        let blocked = live::NO_DIAL.lock().unwrap().contains(&sh.me);
        #[cfg(not(test))]
        let blocked = false;
        let mut dial = std::pin::pin!(async {
            if blocked {
                tokio::time::sleep(CONNECT_WAIT).await;
                net::DialOutcome { result: net::DialResult::TimedOut, poisoned_addrs: false, funnel: Default::default() }
            } else {
                let ep = sh.ep();
                net::connect_with_fallback(&ep, id, &addrs, &relays, &lan_fallback, meet::ALPN, CONNECT_WAIT, || None).await
            }
        });
        let mut outcome = loop {
            if no_route { break None; }
            tokio::select! {
                res = &mut dial => break Some(res),
                _ = wake.notified() => {
                    if sh.is_stopped() || sh.st.lock().unwrap().peers.get(&id).is_some_and(|p| p.redial != redial) {
                        round = 0;
                        continue 'dial;
                    }
                }
            }
        };
        // A changed listening port cannot be learned by retrying the old socket.
        // Healthy peers pay no query or extra wait; even repeated wakes can't
        // bypass the per-peer cooldown. Stop/forget/new-code wakes take priority.
        if let Some(outcome) = &mut outcome
            && saved_refresh_due(sh.opts.lan && !blocked, !relays.is_empty() || !lan_fallback.is_empty(),
                outcome, last_refresh, Instant::now())
        {
            let ips = sh.saved_port_targets(&id, redial);
            if !ips.is_empty() {
                let mut refresh = std::pin::pin!(dial_saved_port(&sh, id, redial, &ips, &addrs));
                loop {
                    tokio::select! {
                        biased;
                        _ = wake.notified() => {
                            if sh.saved_port_targets(&id, redial) != ips {
                                round = 0;
                                continue 'dial;
                            }
                        }
                        refreshed = &mut refresh => {
                            last_refresh = Some(Instant::now());
                            if let Some(c) = refreshed {
                                log!("{}: authenticated meet dial after saved port refresh", id.fmt_short());
                                outcome.result = net::DialResult::Connected(c);
                            }
                            break;
                        }
                    }
                }
            }
        }
        if outcome.as_ref().is_some_and(|o| o.poisoned_addrs) {
            let mut st = sh.st.lock().unwrap();
            if st.peers.get(&id).is_some_and(|p| p.redial == redial)
                && sh.purge_failed_meet(&mut st, &id, &addrs, hint_start)
            {
                log!(
                    "{}: discarded suspect direct candidates after handshake abort",
                    id.fmt_short()
                );
            }
        }
        let mut conn = match outcome.map(|o| o.result) {
            Some(net::DialResult::Connected(c)) => c,
            other => {
                let why = match other {
                    None => "EasyTier forwarding port not ready".to_string(),
                    Some(net::DialResult::Failed(e)) => format!("{e:#}"),
                    _ => format!("no answer within {} s", CONNECT_WAIT.as_secs()),
                };
                let wait = rc_node::peer_book::redial_wait(round);
                let (give_up, retry) = {
                    let mut st = sh.st.lock().unwrap();
                    if !sh.wanted(&st, &id) || st.peers.get(&id).is_none_or(|p| p.redial != redial) {
                        round = 0;
                        continue;
                    }
                    // A deleted device that stays away is told next run (or
                    // when it shows up), not tried forever.
                    let give_up = round >= FORGOTTEN_TRIES && st.store.is_forgotten(&id) && st.pending_enrolls.code(&id).is_none();
                    let p = st.peers.get_mut(&id).unwrap();
                    // Its own connection to this computer still shows the card.
                    if p.conn.as_ref().is_none_or(|c| c.close_reason().is_some()) {
                        p.status = Status::Offline;
                        p.conn = None;
                        p.since = None;
                    }
                    if give_up {
                        p.running = false;
                    }
                    let retry = if round == 1 && p.met == Some(Met::Code) && p.token.is_some() {
                        Duration::from_secs(2)
                    } else {
                        wait
                    };
                    (give_up, retry)
                };
                if round <= 2 || round.is_multiple_of(20) {
                    let next = if give_up {
                        "deleted here: not tried again this run unless it shows up".to_string()
                    } else {
                        format!("next try in {} s", retry.as_secs())
                    };
                    log!("{} not reached ({} addresses, {} relays): {why}; {next}", id.fmt_short(), addrs.len(), relays.len());
                }
                sh.changed();
                if give_up { return; }
                // Woken (another network, seen on the LAN, it called in, a
                // retry, the lobby window opened): try now, from the start.
                if tokio::time::timeout(retry, wake.notified()).await.is_ok() {
                    round = 0;
                }
                continue;
            }
        };
        round = 0;
        sh.track(&conn);
        let refused = talk(&sh, id, &mut conn, &wake, redial).await;
        let gone = departed(&conn);
        let forgotten = !sh.wanted(&sh.st.lock().unwrap(), &id);
        conn.close(0u32.into(), if forgotten { b"forgotten" } else { b"bye" });
        {
            let mut st = sh.st.lock().unwrap();
            let listed = st.store.get(&id).is_some();
            if let Some(p) = st.peers.get_mut(&id) {
                if p.conn.as_ref().is_some_and(|c| c.stable_id() == conn.stable_id()) {
                    p.conn = None;
                    p.since = None;
                    if !refused {
                        p.status = Status::Offline;
                    }
                }
                if gone && !listed && p.redial == redial {
                    p.lan = None;
                    p.met = None;
                }
            }
        }
        sh.changed();
        if !refused && sh.st.lock().unwrap().peers.get(&id).is_some_and(|p| p.redial != redial || p.token.is_some()) {
            round = 0;
            continue;
        }
        let pause = if refused { REFIND_EVERY } else { Duration::from_secs(1) };
        let _ = tokio::time::timeout(pause, wake.notified()).await;
    }
}

pub(super) fn is_lan_temp(st: &St, id: &EndpointId) -> bool {
    !st.store.devices.iter().any(|d| d.id == *id)
        && st.pending_enrolls.code(id).is_none()
        && st.peers.get(id).is_some_and(|p| p.met == Some(Met::Lan))
}

pub(super) fn is_room_temp(st: &St, id: &EndpointId) -> bool {
    !st.store.devices.iter().any(|d| d.id == *id)
        && st.pending_enrolls.code(id).is_none()
        && st.peers.get(id).is_some_and(|p| p.met == Some(Met::Room))
}

#[cfg(feature = "desktop")]
struct ReverseDialGuard<'a>(&'a Shared, EndpointId);

#[cfg(feature = "desktop")]
impl Drop for ReverseDialGuard<'_> {
    fn drop(&mut self) {
        self.0.reverse_dials.lock().unwrap().remove(&self.1);
    }
}

async fn handle_reverse_dial(sh: Arc<Shared>, conn: Connection, send: iroh::endpoint::SendStream, viewer_id: [u8; 32], port: u16) {
    #[cfg(not(feature = "desktop"))]
    {
        let _ = (sh, conn, viewer_id, port);
        let _ = meet::answer(send, &Msg::ReverseDialResp { ok: false, reason: "headless host".into() }).await;
    }
    #[cfg(feature = "desktop")]
    {
        use iroh::{EndpointAddr, TransportAddr, endpoint::ConnectOptions};

        let from = conn.remote_id();
        let ep = sh.ep();
        let request = async {
            {
                let st = sh.st.lock().unwrap();
                anyhow::ensure!(!st.store.is_forgotten(&from) && sh.knows(&st, &from), "unknown Meet peer");
            }
            anyhow::ensure!(port != 0, "invalid viewer port");
            // The signalled port belongs to the viewer's IPv4 socket. Loopback
            // can be the local EasyTier forwarder rather than the peer.
            let ip = net::direct_addr(&conn).map(|a| a.ip().to_canonical())
                .filter(|ip| ip.is_ipv4() && !ip.is_loopback()).context("no direct IPv4 Meet peer address")?;
            let addr = SocketAddr::new(ip, port);
            let viewer = EndpointId::from_bytes(&viewer_id)?;
            anyhow::ensure!(sh.reverse_dials.lock().unwrap().insert(from), "reverse dial already pending");
            let guard = ReverseDialGuard(&sh, from);
            // A fresh viewer key must not inherit another endpoint's cached paths.
            anyhow::ensure!(viewer != ep.id() && ep.remote_info(viewer).await.is_none(), "viewer endpoint is not fresh");
            Ok::<_, anyhow::Error>((EndpointAddr::from_parts(viewer, [TransportAddr::Ip(addr)]), guard))
        }.await;
        let (target, guard) = match request {
            Ok(r) => r,
            Err(e) => {
                let _ = meet::answer(send, &Msg::ReverseDialResp { ok: false, reason: e.to_string() }).await;
                return;
            }
        };
        // The viewer may not accept its first handshake until this ACK arrives.
        if meet::answer(send, &Msg::ReverseDialResp { ok: true, reason: String::new() }).await.is_err() { return; }
        let dial = async {
            let options = ConnectOptions::new().with_transport_config(net::transport_config());
            Ok::<_, anyhow::Error>(ep.connect_with_opts(target, proto::REVERSE_DESKTOP_ALPN, options).await?.await?)
        };
        let result = tokio::time::timeout(Duration::from_secs(8), dial).await;
        drop(guard);
        match result {
            Ok(Ok(desktop)) => super::hosting::serve_desktop(sh.clone(), desktop, Some(from)).await,
            Ok(Err(e)) => log!("reverse desktop dial for {}: {e:#}", from.fmt_short()),
            Err(_) => log!("reverse desktop dial for {} timed out", from.fmt_short()),
        }
    }
}

/// Serve peer requests regardless of which side initiated Meet.
async fn serve_admin_on_outgoing(sh: Arc<Shared>, conn: Connection) {
    let from = conn.remote_id();
    loop {
        match meet::next_hi(&conn).await {
            Ok(Some((Msg::AdminReq { kind, payload }, send))) => {
                let sh = sh.clone();
                tokio::spawn(async move {
                    let reply = sh.handle_admin(from, kind, payload).await;
                    if let Err(e) = meet::answer(send, &reply).await {
                        log!("outgoing admin answer to {}: {e:#}", from.fmt_short());
                    }
                });
            }
            Ok(Some((Msg::ReverseDial { viewer_id, port }, send))) => {
                tokio::spawn(handle_reverse_dial(sh.clone(), conn.clone(), send, viewer_id, port));
            }
            Ok(Some(_)) => {}
            Ok(None) | Err(_) => break,
        }
    }
}

/// Keep the current meet usable until an authenticated candidate on the requested
/// relay has answered an ordinary hello, with the original peer generation still current.
async fn upgrade_public_meet(sh: &Arc<Shared>, old: &Connection, redial: u64, relays: &[RelayUrl]) -> Result<Option<Connection>> {
    let id = old.remote_id();
    let current = |st: &St| sh.wanted(st, &id) && !sh.leaving.load(std::sync::atomic::Ordering::SeqCst) && st.peers.get(&id).is_some_and(|p|
        p.redial == redial && p.conn.as_ref().is_some_and(|c| c.stable_id() == old.stable_id())
        && their_relay(p, st.store.get(&id), &st.settings.disabled_relay_urls()).as_deref() == Some(relays));
    let target = net::dial_addr(id, &[], relays);
    rc_relay::tls::learn_all(relays);
    let candidate = tokio::time::timeout(CONNECT_WAIT, sh.ep().connect(target, meet::ALPN)).await.context("relay upgrade timed out")??;
    let hi = {
        let st = sh.st.lock().unwrap();
        if !current(&st) { return Ok(None); }
        let (hi, _) = sh.hello(&st, &id);
        if !matches!(&hi, Msg::MeetHi { token: None, event: meet::EVENT_NONE, .. }) { return Ok(None); }
        hi
    };
    let Msg::MeetWelcome { name, home, event, platform, form, version, direct_wan_candidates } =
        meet::ask(&candidate, &hi).await.context("relay upgrade hello")? else { bail!("relay upgrade hello was not accepted"); };
    let mut st = sh.st.lock().unwrap();
    if !current(&st) || st.pending_enrolls.get(&id).is_some() || st.peers[&id].token.is_some()
        || candidate.close_reason().is_some() || net::selected_path_kind_rtt(old).0 != PathKind::Public
        || net::has_direct_path(old) || !candidate.paths().iter().any(|p| p.is_selected()
            && matches!(p.remote_addr(), iroh::TransportAddr::Relay(url) if relays.iter().any(|r| rc_net::select::same_relay(r, url))))
    { return Ok(None); }
    let regular = event == meet::EVENT_NONE && st.store.get(&id).is_some_and(|d| !d.tell);
    sh.welcomed(&mut st, &id, &candidate, name, home, meet::EVENT_NONE, event, platform, form, version);
    if regular { sh.receive_meet_wan(&mut st, &candidate, direct_wan_candidates); }
    drop(st);
    sh.track(&candidate);
    old.close(0u32.into(), b"relay upgraded");
    sh.changed();
    Ok(Some(candidate))
}

/// Says hello on `conn` (again whenever woken, and every `HELLO_AGAIN`
/// status rounds, or `LAN_HELLO_AGAIN` for LAN-only temporary peers), keeping
/// the status fresh, until the connection ends. Returns whether the other side refused.
async fn talk(sh: &Arc<Shared>, id: EndpointId, conn: &mut Connection, wake: &Notify, redial: u64) -> bool {
    let admin_task = tokio::spawn(serve_admin_on_outgoing(sh.clone(), conn.clone()));
    struct AbortOnDrop(tokio::task::JoinHandle<()>);
    impl Drop for AbortOnDrop {
        fn drop(&mut self) {
            self.0.abort();
        }
    }
    let mut _admin_guard = AbortOnDrop(admin_task);
    // When `conn` last answered a hello.
    let mut answered: Option<Instant> = None;
    let mut warmup = 8u32;
    let mut last_settle = Instant::now();
    loop {
        if conn.close_reason().is_some() {
            return false;
        }
        let (hi, sent, lan_temp, room_temp, probe) = {
            let st = sh.st.lock().unwrap();
            if !sh.wanted(&st, &id) || st.peers.get(&id).is_none_or(|p| p.redial != redial) {
                return false;
            }
            let (hi, sent) = sh.hello(&st, &id);
            // It called again since `conn` last answered: it may have given
            // `conn` up (another network), so this hello waits less, and its
            // newer connection shows the card if `conn` does not answer.
            let called = st.peers.get(&id).and_then(|p| p.called);
            let probe = matches!((answered, called), (Some(a), Some(c)) if c > a);
            (hi, sent, is_lan_temp(&st, &id), is_room_temp(&st, &id), probe)
        };
        let batch_token = match &hi { Msg::BatchEnroll { token, .. } => Some(*token), _ => None };
        let regular_hi = matches!(&hi, Msg::MeetHi { token: None, event: meet::EVENT_NONE, .. });
        let reply = if lan_temp || room_temp {
            meet::ask_within(conn, &hi, LAN_ASK_WAIT).await
        } else if probe {
            meet::ask_within(conn, &hi, RIVAL_ASK_WAIT).await
        } else {
            meet::ask(conn, &hi).await
        };
        if reply.is_ok() {
            answered = Some(Instant::now());
        }
        let (first, done, name) = {
            let mut st = sh.st.lock().unwrap();
            if st.peers.get(&id).is_none_or(|p| p.redial != redial)
                || st.pending_enrolls.get(&id) != batch_token
                || (lan_temp || room_temp) && conn.close_reason().is_some()
                || lan_temp && !sh.lan_open(&st)
            {
                return false;
            }
            if room_temp {
                if st.store.get(&id).is_some() {
                    // 同意与对方撤回可能交错，不能丢掉只发送一次的撤回通知。
                    if !matches!(reply, Ok(Msg::MeetWelcome { event: meet::EVENT_NO, .. })) { continue; }
                } else if !is_room_temp(&st, &id) || !sh.easytier_has_peer(id) {
                    return false;
                }
            }
            match reply {
                Ok(Msg::MeetWelcome { name, home, event, platform, form, version, direct_wan_candidates }) => {
                    if batch_token.is_some() {
                        if event != meet::EVENT_NONE || conn.remote_id() != id { return false; }
                        if let Err(e) = sh.confirm_pending(&mut st, id) { log!("save batch confirmation: {e:#}"); return false; }
                    }
                    let first = sent != meet::EVENT_FORGET && st.peers.get(&id).is_none_or(|p| p.conn.is_none());
                    let regular = regular_hi && event == meet::EVENT_NONE && conn.remote_id() == id
                        && st.store.get(&id).is_some_and(|d| !d.tell);
                    sh.welcomed(&mut st, &id, conn, name.clone(), home, sent, event, platform, form, version);
                    if regular { sh.receive_meet_wan(&mut st, conn, direct_wan_candidates); }
                    (first, sent == meet::EVENT_FORGET || !sh.wanted(&st, &id), name)
                }
                Ok(Msg::MeetRefuse { reason }) => {
                    if batch_token.is_some() {
                        if !matches!(reason, meet::REFUSE_BATCH_EXPIRED | meet::REFUSE_BATCH_FULL | meet::REFUSE_BATCH_INVALID) { return false; }
                        if let Err(e) = sh.clear_pending(&mut st, &id) { log!("save batch refusal: {e:#}"); return false; }
                    }
                    sh.refused(&mut st, &id, reason, sent);
                    drop(st);
                    sh.changed();
                    return true;
                }
                Ok(_) => return false,
                Err(e) => {
                    if conn.close_reason().is_some() || sh.is_stopped() {
                        // It ended meanwhile: not a hello without an answer.
                        return false;
                    }
                    let rival = sh.rival(&id, conn);
                    match (rival, st.peers.get_mut(&id)) {
                        (Some(r), Some(p)) => {
                            log!("hello to {}: {e:#}; its newer connection shows it", id.fmt_short());
                            if p.conn.as_ref().is_none_or(|c| c.stable_id() == conn.stable_id()) {
                                p.conn = Some(r);
                                p.rtt_filter.reset();
                                p.public_since = None;
                                p.since = Some(Instant::now());
                            }
                        }
                        _ => log!("hello to {}: {e:#}", id.fmt_short()),
                    }
                    return false;
                }
            }
        };
        if first {
            let (k, addr, rtt) = net::selected_path(conn);
            log!("met {} ({name}) via {} {addr}, {rtt:.0} ms", id.fmt_short(), net::path_label(k));
            if rtt > 240.0 {
                tokio::spawn(rc_net::net::settle_rtt(conn.clone()));
            }
        }
        sh.changed();
        if done { return false; }
        // Hello again now and then: when only this side can call, the other
        // side's news (a request to remember) comes back in the welcome.
        // Poll every 500 ms for the first 4 s of the connection so initial RTT
        // spikes settle visibly fast.
        let warmup_rounds = std::mem::take(&mut warmup);
        let mut rounds = 0u32;
        loop {
            let interval = if rounds < warmup_rounds {
                Duration::from_millis(500)
            } else {
                STATUS_EVERY
            };
            tokio::select! {
                _ = tokio::time::sleep(interval) => {
                    let (kind, rtt) = net::selected_path_kind_rtt(conn);
                    if rtt > 280.0 && last_settle.elapsed() >= Duration::from_secs(15) {
                        last_settle = Instant::now();
                        tokio::spawn(rc_net::net::settle_rtt(conn.clone()));
                    }
                    let (every, upgrade, changed) = {
                        let mut st = sh.st.lock().unwrap();
                        if !sh.wanted(&st, &id) { return false; }
                        let changed = sh.path_status(&mut st, &id);
                        let relays = st.peers.get(&id).and_then(|p| their_relay(p, st.store.get(&id), &st.settings.disabled_relay_urls()));
                        let upgrade = relays.filter(|_| st.peers.get_mut(&id).is_some_and(|p| {
                            let elapsed = p.public_since.map(|t| t.elapsed()).unwrap_or(Duration::ZERO);
                            let cooldown_ok = p.last_relay_upgrade.is_none_or(|t| t.elapsed() >= RELAY_UPGRADE_COOLDOWN);
                            if should_upgrade_public_relay(kind, net::has_direct_path(conn), elapsed, true, cooldown_ok) {
                                p.last_relay_upgrade = Some(Instant::now());
                                true
                            } else { false }
                        }));
                        (if is_lan_temp(&st, &id) || is_room_temp(&st, &id) { LAN_HELLO_AGAIN } else { HELLO_AGAIN }, upgrade, changed)
                    };
                    if changed { sh.changed(); }
                    if let Some(relays) = upgrade {
                        match upgrade_public_meet(sh, conn, redial, &relays).await {
                            Ok(Some(candidate)) => {
                                *conn = candidate;
                                _admin_guard = AbortOnDrop(tokio::spawn(serve_admin_on_outgoing(sh.clone(), conn.clone())));
                                answered = Some(Instant::now());
                                warmup = 8;
                                break;
                            }
                            Ok(None) => {} // Route or generation changed during the handshake.
                            Err(e) => log!("{}: keeping public meet; relay upgrade failed: {e:#}", id.fmt_short()),
                        }
                    }
                    rounds += 1;
                    // The 4 s of warmup rounds stand in for two `STATUS_EVERY` rounds.
                    let target = if warmup_rounds > 0 { warmup_rounds + every.saturating_sub(2) } else { every };
                    if rounds >= target {
                        break;
                    }
                }
                _ = wake.notified() => break,
                _ = conn.closed() => return false,
            }
        }
    }
}

/// Takes the connections of the endpoint `ep` while it is the current one.
pub(super) async fn accept_loop(sh: Arc<Shared>, ep: Endpoint) {
    while let Some(incoming) = ep.accept().await {
        let sh = sh.clone();
        let ep = ep.clone();
        tokio::spawn(async move {
            let from = sh.incoming_from(&incoming.remote_addr());
            let server_cfg = ep
                .create_server_config_builder(net::node_protocols())
                .set_transport_config(net::meet_transport_config())
                .build();
            let accepting = match incoming.accept_with(Arc::new(server_cfg)) {
                Ok(a) => a,
                Err(e) => return log!("incoming connection from {from} failed: {e:#}"),
            };
            let conn = match accepting.await {
                Ok(c) => c,
                Err(e) => return log!("incoming connection from {from} failed: {e:#}"),
            };
            if conn.alpn() == meet::ALPN {
                serve_meet(sh, conn).await;
            } else if conn.alpn() == proto::ALPN {
                #[cfg(feature = "desktop")]
                super::hosting::serve_desktop(sh, conn, None).await;
                #[cfg(not(feature = "desktop"))]
                conn.close(proto::CLOSE_DISPLAY_UNAVAILABLE.into(), b"headless host");
            } else if conn.alpn() == term::ALPN {
                serve_term(sh, conn).await;
            } else if conn.alpn() == rc_proto::files::FILES_ALPN {
                super::hosting::serve_files(sh, conn).await;
            } else {
                conn.close(0u32.into(), b"unknown protocol");
            }
        });
    }
}

/// Whether the other side closed `conn` because it went away or forgot
/// this computer, not for a moment (a new endpoint, a failed hello): a
/// LAN card then goes now instead of `LAN_FORGET` after the last answer.
fn departed(conn: &Connection) -> bool {
    matches!(conn.close_reason(), Some(iroh::endpoint::ConnectionError::ApplicationClosed(c))
        if c.error_code.into_inner() == u64::from(net::CLOSE_STOPPED) || &c.reason[..] == b"forgotten")
}

async fn serve_meet(sh: Arc<Shared>, conn: Connection) {
    let from = conn.remote_id();
    if sh.leaving.load(std::sync::atomic::Ordering::SeqCst) {
        return conn.close(net::CLOSE_STOPPED.into(), b"leaving");
    }
    sh.track(&conn);
    // Ends with the connection, by itself: it takes the card offline then.
    let mut watching = false;
    loop {
        match meet::next_hi(&conn).await {
            Ok(Some((Msg::MeetHi { name, home, token, event, platform, form, version, direct_wan_candidates }, send))) => {
                let forget = event == meet::EVENT_FORGET && token.is_none();
                // A device met only on the LAN is let in for its LAN path;
                // when its handshake finished over a relay, that path opens
                // a moment later.
                let wait_lan = token.is_none() && net::lan_addr(&conn).is_none() && {
                    let st = sh.st.lock().unwrap();
                    !sh.knows(&st, &from) && !st.store.is_forgotten(&from) && st.settings.lan_visible
                };
                if wait_lan && net::wait_lan_addr(&conn, Duration::from_millis(1500)).await.is_none() {
                    log!("{} ({name}) is not on this LAN yet: {}", from.fmt_short(), net::describe_paths(&conn));
                }
                let reply = sh.on_hi(from, &conn, name, home, token, event, platform, form, version, direct_wan_candidates);
                let welcomed = matches!(reply, Msg::MeetWelcome { .. });
                let refused_forgotten = matches!(reply, Msg::MeetRefuse { reason } if reason == meet::REFUSE_FORGOTTEN);
                if let Err(e) = meet::answer(send, &reply).await {
                    log!("answer to {}: {e:#}", from.fmt_short());
                    break;
                }
                if refused_forgotten {
                    let mut st = sh.st.lock().unwrap();
                    if !st.store.is_forgotten(&from) { break; }
                    log!("{} told via refusal that it was deleted here", from.fmt_short());
                    st.store.remove(&from);
                    sh.save(&mut st);
                    if let Some(p) = st.peers.get_mut(&from) {
                        p.lan = None;
                        p.met = None;
                        p.conn = None;
                        p.since = None;
                        p.status = Status::Offline;
                        p.wake.notify_one();
                    }
                    drop(st);
                    sh.changed();
                    break;
                }
                if forget {
                    break;
                }
                if welcomed && !watching {
                    watching = true;
                    tokio::spawn(watch_incoming(sh.clone(), conn.clone()));
                }
            }
            Ok(Some((Msg::BatchEnroll { name, home, token, platform, form, version }, send))) => {
                let reply = match sh.on_batch_enroll(from, name, home, token, platform, form, version) {
                    Ok(reply) => reply,
                    Err(e) => { log!("save batch enrollment: {e:#}"); break; } // retry; never signal success on a disk error
                };
                let welcomed = matches!(reply, Msg::MeetWelcome { .. });
                if let Err(e) = meet::answer(send, &reply).await {
                    log!("batch-enroll answer to {}: {e:#}", from.fmt_short());
                    break;
                }
                if welcomed && !watching {
                    watching = true;
                    tokio::spawn(watch_incoming(sh.clone(), conn.clone()));
                }
            }
            Ok(Some((Msg::AdminReq { kind, payload }, send))) => {
                let sh = sh.clone();
                tokio::spawn(async move {
                    let reply = sh.handle_admin(from, kind, payload).await;
                    if let Err(e) = meet::answer(send, &reply).await {
                        log!("admin answer to {}: {e:#}", from.fmt_short());
                    }
                });
            }
            Ok(Some((Msg::ReverseDial { viewer_id, port }, send))) => {
                tokio::spawn(handle_reverse_dial(sh.clone(), conn.clone(), send, viewer_id, port));
            }
            Ok(_) => break,
            Err(e) => {
                log!("meet connection from {}: {e:#}", from.fmt_short());
                break;
            }
        }
    }
}

/// A meet connection the other device opened. While this computer has no
/// connection of its own to it (its calls may not get through when only the
/// other side can reach out), the card shows this one, so both sides show
/// each other as long as either connection holds.
///
/// A device forgotten here (deleted, or a temporary one when the lobby
/// closed) loses this connection too: it dials again, is refused and drops
/// its card, instead of showing this computer online.
async fn watch_incoming(sh: Arc<Shared>, conn: Connection) {
    let from = conn.remote_id();
    let mine = |p: &Peer| p.conn.as_ref().is_some_and(|c| c.stable_id() == conn.stable_id());
    if let Some(p) = sh.st.lock().unwrap().peers.get_mut(&from) {
        p.called = Some(Instant::now());
        // Shown over this computer's connection: its task checks that one now.
        if p.conn.as_ref().is_some_and(|c| c.stable_id() != conn.stable_id() && c.close_reason().is_none()) {
            p.wake.notify_one();
        }
    }
    let mut last_settle = Instant::now();
    let mut initial_checked = false;
    let mut warmup_rounds = 0u32;
    let mut path_logged = false;
    let attached = Instant::now();
    loop {
        {
            let mut st = sh.st.lock().unwrap();
            // A LAN device holding a LAN connection here is on the LAN, even
            // when its discovery answers pause (a phone in the background) and
            // this computer's own connection to it went over a relay.
            let mut changed = false;
            let lan_ok = is_lan_conn(&conn)
                && st.peers.get_mut(&from).is_some_and(|p| {
                    if p.met == Some(Met::Lan)
                        && let Some(a) = net::lan_addr(&conn)
                    {
                        changed |= !p.on_lan() || p.lan.map(|(addr, _)| addr) != Some(a);
                        p.lan = Some((a, Instant::now()));
                    }
                    p.met == Some(Met::Lan)
                });
            if sh.is_stopped() || !(sh.knows(&st, &from) || sh.lan_open(&st) && lan_ok) {
                drop(st);
                if !sh.is_stopped() {
                    log!("{} no longer known or on this LAN: closing its connection ({})", from.fmt_short(), net::describe_paths(&conn));
                }
                conn.close(0u32.into(), b"forgotten");
                break;
            }
            if let Some(p) = st.peers.get_mut(&from) {
                if conn.close_reason().is_none() && p.conn.as_ref().is_none_or(|c| c.close_reason().is_some()) {
                    p.conn = Some(conn.clone());
                    p.rtt_filter.reset();
                    p.public_since = None;
                    p.since = Some(Instant::now());
                    changed = true;
                    path_logged = false;
                }
                if mine(p) && !path_logged {
                    // Logged once a path is selected (a moment after the handshake).
                    let (k, addr, rtt) = net::selected_path(&conn);
                    if k != PathKind::None || attached.elapsed() >= PATH_LOG_WAIT {
                        path_logged = true;
                        log!("{} reached this computer: shown over its connection, {} {addr}, {rtt:.0} ms", from.fmt_short(), net::path_label(k));
                        if rtt > 240.0 && !initial_checked {
                            initial_checked = true;
                            last_settle = Instant::now();
                            tokio::spawn(rc_net::net::settle_rtt(conn.clone()));
                        }
                    }
                }
                if mine(p) {
                    let (kind, rtt) = net::selected_path_kind_rtt(&conn);
                    if rtt > 280.0 && last_settle.elapsed() >= Duration::from_secs(15) {
                        last_settle = Instant::now();
                        tokio::spawn(rc_net::net::settle_rtt(conn.clone()));
                    }
                    changed |= sh.path_status(&mut st, &from);
                    let peer_has_self_hosted = st
                        .peers
                        .get(&from)
                        .is_some_and(|p| their_relay(p, st.store.get(&from), &st.settings.disabled_relay_urls()).is_some());
                    if let Some(p) = st.peers.get_mut(&from) {
                        let elapsed = p.public_since.map(|t| t.elapsed()).unwrap_or(Duration::ZERO);
                        let cooldown_ok = p.last_relay_upgrade.is_none_or(|t| t.elapsed() >= RELAY_UPGRADE_COOLDOWN);
                        if should_upgrade_public_relay(kind, net::has_direct_path(&conn), elapsed, peer_has_self_hosted, cooldown_ok) {
                            p.last_relay_upgrade = Some(Instant::now());
                            p.redial = p.redial.wrapping_add(1);
                            p.wake.notify_one();
                            changed = true;
                            log!("{} incoming on public relay while self-hosted relay exists: dialing over its relay", from.fmt_short());
                        }
                    }
                }
            }
            drop(st);
            if changed { sh.changed(); }
        }
        let interval = if warmup_rounds < 8 {
            warmup_rounds += 1;
            Duration::from_millis(500)
        } else {
            STATUS_EVERY
        };
        tokio::select! {
            _ = conn.closed() => break,
            _ = tokio::time::sleep(interval) => {}
        }
    }
    let mut st = sh.st.lock().unwrap();
    if departed(&conn)
        && st.store.get(&from).is_none()
        && let Some(p) = st.peers.get_mut(&from)
    {
        // It forgot this computer: only a new code or the LAN brings it back.
        p.lan = None;
        p.met = None;
    }
    if st.peers.get(&from).is_some_and(mine) {
        if let Some(p) = st.peers.get_mut(&from) {
            p.conn = None;
            p.rtt_filter.reset();
            p.since = None;
            p.status = Status::Offline;
        }
        sh.ensure(&mut st, from);
        drop(st);
        sh.changed();
    }
}
