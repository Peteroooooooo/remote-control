use super::*;
use super::session::run_connected;
use anyhow::Context;

fn session_key(a: &ViewArgs) -> Result<(SecretKey, String)> {
    let mut lines = std::io::stdin().lines();
    if a.private_display {
        let grant = lines.next().transpose()?.ok_or_else(|| anyhow!("missing private display grant"))?;
        if grant.parse::<EndpointId>().is_err() { bail!("invalid private display grant"); }
        *local().child_grant.lock().unwrap() = Some(grant);
    }
    if a.proof_stdin {
        let mut next = || lines.next().transpose().ok().flatten().unwrap_or_default();
        let (hex, proof) = (next(), next());
        let bytes: Vec<u8> = (0..hex.trim().len() / 2)
            .filter_map(|i| u8::from_str_radix(hex.trim().get(i * 2..i * 2 + 2)?, 16).ok())
            .collect();
        let arr: [u8; 32] = bytes.try_into().map_err(|_| anyhow!("--proof-stdin: bad session key"))?;
        return Ok((SecretKey::from_bytes(&arr), proof.trim().to_string()));
    }
    let device = net::load_key(&a.key.clone().unwrap_or_else(net::default_key_path))?;
    let session = SecretKey::generate();
    let proof = crate::ident::issue(&device, session.public());
    Ok((session, proof))
}

/// Parsed `"ok\t{addrs}\t{via}\t{own}\t{public}[\t{name}]"` reply from the local node's `dial` command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DialPlan {
    pub(crate) addrs: Vec<SocketAddr>,
    pub(crate) via: Vec<RelayUrl>,
    pub(crate) own: Vec<RelayUrl>,
    pub(crate) public: bool,
    forward: Option<net::Forward>,
}

impl DialPlan {
    pub(crate) fn from_node(body: &str) -> Result<Self> {
        let mut fields = body.split('\t');
        let mut addrs: Vec<SocketAddr> = fields.next().ok_or_else(|| anyhow!("missing addresses"))?.split(',').filter(|s| !s.is_empty())
            .map(str::parse).collect::<Result<_, _>>()?;
        let via = fields.next().ok_or_else(|| anyhow!("missing relay routes"))?.split(',').filter(|s| !s.is_empty())
            .map(str::parse).collect::<Result<_, _>>()?;
        let own = fields.next().ok_or_else(|| anyhow!("missing own relays"))?.split(',').filter(|s| !s.is_empty())
            .map(str::parse).collect::<Result<_, _>>()?;
        let public = match fields.next() { Some("1") => true, Some("0") => false, _ => bail!("invalid public relay policy") };
        let field = fields.nth(1);
        let forward = field.and_then(parse_forward_field).filter(|(a, _)| addrs.contains(a));
        // An explicitly reported but unsupported path must not become an untagged dial target.
        if field.is_some() {
            addrs.retain(|a| !a.ip().to_canonical().is_loopback() || forward.is_some_and(|(f, _)| f == *a));
        }
        Ok(Self { addrs, via, own, public, forward })
    }

    pub(crate) fn policy(&self) -> net::Relays {
        net::Relays { own: self.own.clone(), theirs: self.via.iter().filter(|u| net::public_index(u).is_none()).cloned().collect(),
            public: self.public, keep: false, token: None }
    }

    /// Signed auxiliary file sessions follow the same relay-only candidate policy as a viewer.
    pub(crate) fn restrict_file_route(&mut self, primary: &[RelayUrl], mode: &mut net::SessionRoute) {
        if mode.relay_only {
            let own = offered_relays(&self.via, primary);
            mode.relay_only = !own.is_empty();
            if mode.relay_only {
                self.via = own;
                self.addrs.clear();
                self.public = false;
            }
        }
    }

    pub(crate) fn cacheable(&self) -> bool {
        if self.via.is_empty() { return !self.public; }
        let offers_public = self.via.iter().any(|u| net::public_index(u).is_some());
        !offers_public || (self.public && net::public_relays().iter().all(|u| self.via.iter().any(|v| rc_net::select::same_relay(v, u))))
    }
}

pub(crate) fn primary_snapshot(key: &std::path::Path) -> Result<Vec<RelayUrl>> {
    let settings = crate::store::Settings::load_read_only(&crate::store::settings_path(key))?;
    Ok(if settings.primary {
        settings.relays.into_iter().next().filter(|r| r.enabled).map(|r| r.urls).unwrap_or_default()
    } else {
        Vec::new()
    })
}

pub(super) fn parse_dial_reply(reply: &str) -> Option<DialPlan> {
    DialPlan::from_node(reply.strip_prefix("ok\t")?).ok()
}

fn offered_relays(via: &[RelayUrl], primary: &[RelayUrl]) -> Vec<RelayUrl> {
    let own: Vec<_> = via.iter().filter(|u| net::public_index(u).is_none()).cloned().collect();
    let only: Vec<_> = own.iter().filter(|u| primary.iter().any(|p| rc_net::select::same_relay(p, u))).cloned().collect();
    if only.is_empty() { own } else { only }
}

/// How this window reaches the host, on either 线路.
pub(super) struct Link {
    id: EndpointId,
    secret: Option<SecretKey>,
    primary: Vec<RelayUrl>,
    #[cfg(windows)]
    source: Option<crate::lobby::ViewerSource>,
    #[cfg(windows)]
    confirmed: bool,
    relays: net::Relays,
    addrs: Vec<SocketAddr>,
    via: Vec<RelayUrl>,
    forward: Option<net::Forward>,
    /// Initial `--no-public` flag; node refreshes may never re-enable public relays.
    no_public: bool,
    /// Only lobby launches refresh dial candidates; CLI keeps its explicit addresses and relay policy.
    pub(super) from_lobby: bool,
}

impl Link {
    fn new(
        a: &ViewArgs,
        secret: Option<SecretKey>,
        proof: String,
        from_lobby: bool,
        primary: Option<Vec<RelayUrl>>,
    ) -> Result<Link> {
        let mut own = a.relay.clone();
        let mut theirs = a.via.clone();
        if a.no_public {
            own.retain(|u| net::public_index(u).is_none());
            theirs.retain(|u| net::public_index(u).is_none());
        }
        let mut via = theirs.clone();
        // An empty lobby plan is authoritative (e.g. temporary LAN peers).
        if via.is_empty() && !from_lobby {
            via = own.clone();
            if !a.no_public && via.is_empty() {
                via = net::public_relays();
            }
        }
        let relays = net::Relays { own, public: !a.no_public, theirs, token: Some(proof), keep: false };
        let primary = match primary {
            Some(p) => p,
            None => primary_snapshot(&a.key.clone().unwrap_or_else(net::default_key_path))?,
        };
        Ok(Link {
            primary,
            #[cfg(windows)] source: None,
            #[cfg(windows)] confirmed: false,
            id: a.id,
            secret,
            relays,
            addrs: a.addr.clone(),
            forward: None,
            via,
            no_public: a.no_public,
            from_lobby,
        })
    }



    /// The self-hosted relays to the host: what 只走中转 goes through (a
    /// public relay carries no session, see `rc_net::select`). With a
    /// primary relay set and offered by the host, only that one.
    pub(super) fn own(&self) -> Vec<RelayUrl> {
        offered_relays(&self.via, &self.primary)
    }

    fn dial_parts_with_primary(&self, relay_only: bool, primary: &[RelayUrl]) -> (Vec<SocketAddr>, Vec<RelayUrl>) {
        let own = offered_relays(&self.via, primary);
        match (relay_only, own.is_empty()) {
            (false, _) => (self.addrs.clone(), self.via.clone()),
            (true, true) if self.from_lobby || !self.relays.public => (Vec::new(), Vec::new()),
            // --relay-only without a self-hosted relay (tests): the relays it has.
            (true, true) => (Vec::new(), self.via.clone()),
            (true, false) => (Vec::new(), own),
        }
    }

    pub(super) fn dial_parts(&self, relay_only: bool) -> (Vec<SocketAddr>, Vec<RelayUrl>) {
        self.dial_parts_with_primary(relay_only, &self.primary)
    }

    fn dial_target_with_primary(&self, relay_only: bool, primary: &[RelayUrl]) -> EndpointAddr {
        let (ips, via) = self.dial_parts_with_primary(relay_only, primary);
        net::dial_addr(self.id, &ips, &via)
    }

    /// Merges a refreshed local-node dial plan into this `Link` while honoring
    /// `--no-public` and keeping fallback addresses if the node momentarily has
    /// none (e.g. during a host restart). Callers replace the endpoint rather
    /// than editing its live relay map.
    fn merge_dial(&mut self, plan: DialPlan) {
        self.forward = plan.forward;
        let allow_public = plan.public && !self.no_public;
        self.relays.public = allow_public;

        // A previous plugin generation's local port is never a fallback.
        #[cfg(feature = "desktop")]
        self.addrs.retain(|a| !a.ip().to_canonical().is_loopback());
        #[cfg(feature = "desktop")]
        let (ephemeral, ordinary): (Vec<_>, Vec<_>) = plan.addrs.into_iter()
            .partition(|a| a.ip().to_canonical().is_loopback());
        #[cfg(not(feature = "desktop"))]
        let (ephemeral, ordinary) = (Vec::<SocketAddr>::new(), plan.addrs);
        if !ordinary.is_empty() {
            let max_addrs = 8usize.max(ordinary.len());
            let mut merged = Vec::with_capacity(ordinary.len() + self.addrs.len());
            for a in ordinary {
                if !merged.contains(&a) {
                    merged.push(a);
                }
            }
            for &old in &self.addrs {
                if merged.len() >= max_addrs {
                    break;
                }
                if !merged.contains(&old) {
                    merged.push(old);
                }
            }
            self.addrs = merged;
        }

        for a in ephemeral { if !self.addrs.contains(&a) { self.addrs.push(a); } }

        let mut new_own: Vec<RelayUrl> = Vec::new();
        for u in plan.own {
            if net::public_index(&u).is_none() && !new_own.contains(&u) {
                new_own.push(u);
            }
        }
        self.relays.own = new_own;

        let mut new_via: Vec<RelayUrl> = Vec::new();
        for u in plan.via {
            if (!allow_public && net::public_index(&u).is_some()) || new_via.contains(&u) {
                continue;
            }
            new_via.push(u);
        }
        self.via = new_via.clone();
        self.relays.theirs = new_via;
    }

    fn endpoint_relays(&self, relay_only: bool) -> net::Relays {
        let own = self.own();
        match (relay_only, own.is_empty()) {
            (false, _) => self.relays.clone(),
            (true, true) if self.from_lobby || !self.relays.public => {
                net::Relays { public: false, theirs: Vec::new(), ..self.relays.clone() }
            }
            // --relay-only without a self-hosted relay (tests): the relays it has.
            (true, true) => self.relays.clone(),
            (true, false) => net::Relays { public: false, theirs: own, ..self.relays.clone() },
        }
    }

    fn initial_route(&self, a: &ViewArgs) -> net::SessionRoute {
        let mut route = crate::quality::saved(&a.id.to_string()).route();
        route.relay_only = a.relay_only || (route.relay_only && !self.own().is_empty());
        route
    }

    /// A new endpoint and the host's address. An endpoint with IP transports
    /// always finds the direct paths and one without never does, so another
    /// 线路 is another endpoint.
    async fn open(&self, route: net::SessionRoute) -> Result<crate::lobby::OutboundEndpoint> {
        #[cfg_attr(not(windows), allow(unused_mut))]
        let mut policy = self.endpoint_relays(route.relay_only);
        #[cfg(windows)]
        if let Some(source) = &self.source {
            policy.token = None;
            policy.theirs.retain(|url| net::public_index(url).is_none());
            return source.open(policy, self.primary.clone(), route, self.confirmed).await;
        }
        let key = self.secret.as_ref().expect("standalone viewer owns its key").clone();
        let endpoint = net::viewer_endpoint(key, &policy, route, Some(self.primary.clone())).await?;
        Ok(crate::lobby::OutboundEndpoint { endpoint, proof: self.relays.token.clone().unwrap_or_default(), borrowed: false, reused: false })
    }

    pub(super) fn testing_relay(&self) -> bool { !self.primary.is_empty() }

    fn reuses_secret_key(&self) -> bool {
        #[cfg(windows)]
        if self.source.is_some() {
            return false;
        }
        true
    }

    /// Spawns a viewer-scoped file transfer worker sharing the active viewer endpoint and live route.
    pub(super) fn spawn_file_worker(&self, rt: &tokio::runtime::Runtime, sh: Arc<Shared>) -> Arc<crate::files::TransferHub> {
        let (handle, rx) = crate::files::FileTransferHandle::channel();
        let hub = Arc::new(crate::files::TransferHub::new());
        let id = self.id;
        let from_lobby = self.from_lobby;
        let win_handle = crate::window::bound_handle();

        let events = sh.clone();
        rt.spawn(crate::session_log::task(crate::files::client::run(
            rx,
            hub.clone(),
            move |ev| match ev {
                crate::files::FileUiEvent::Jobs(jobs) => {
                    if let Some(w) = &win_handle {
                        w.with(|| crate::toolbar::set_file_jobs(jobs));
                        return;
                    }
                    crate::toolbar::set_file_jobs(jobs);
                }
                crate::files::FileUiEvent::Error { message } => {
                    *events.file_error.lock().unwrap() = Some((Instant::now(), message));
                }
                crate::files::FileUiEvent::Text { .. } => {}
            },
            move |_peer| {
                let sh = sh.clone();
                async move {
                    if sh.quit.load(Ordering::Acquire) {
                        return Err(rc_files::DialError::Fatal("viewer closed".into()).into());
                    }
                    let (active_ep, mut addrs, via, relay_only) = sh.file_dial.lock().unwrap().clone();
                    let Some(lease) = active_ep.acquire_file_lease() else {
                        return Err(rc_files::DialError::Transient("viewer route switching".into()).into());
                    };
                    if from_lobby && !relay_only
                        && let Some(reply) = local_node_reply(format!("dial-live-direct\t{id}")).await
                        && let Some((_, forward)) = parse_direct_fields(&reply, net::is_physical_on_link)
                    {
                        replace_forward(&mut addrs, forward);
                        net::set_viewer_forward(active_ep.outbound.endpoint.id(), id, forward);
                    }
                    let active = sh.active_conn.lock().unwrap().clone();
                    if !relay_only
                        && active.close_reason().is_none()
                        && let Some(addr) = rc_net::net::direct_addr(&active)
                    {
                        addrs.retain(|old| *old != addr);
                        addrs.insert(0, addr);
                    }
                    if sh.quit.load(Ordering::Acquire) {
                        return Err(rc_files::DialError::Fatal("viewer closed".into()).into());
                    }
                    let outcome = net::connect_with_fallback(
                        &active_ep.outbound.endpoint,
                        id,
                        &addrs,
                        &via,
                        &[],
                        rc_proto::files::FILES_ALPN,
                        Duration::from_secs(15),
                        || None,
                    )
                    .await;
                    if sh.quit.load(Ordering::Acquire) {
                        return Err(rc_files::DialError::Fatal("viewer closed".into()).into());
                    }
                    let conn = match outcome.result {
                        net::DialResult::Connected(c) => c,
                        net::DialResult::Failed(e) => return Err(e.into()),
                        net::DialResult::TimedOut => {
                            return Err(rc_files::DialError::Transient("file connection timed out".into()).into());
                        }
                    };
                    Ok(crate::files::client::FileLink::delegated(
                        conn,
                        active_ep.outbound.endpoint.clone(),
                        active_ep.outbound.proof.clone(),
                    )
                    .with_lease(lease))
                }
            },
        )));
        crate::toolbar::set_file_transfer(Some((id, handle)));
        hub
    }
}

/// How long 只走中转 tries the relay before it goes 自动 again; never with a
/// primary relay set: 只走中转 then tests that relay (see [`testing_relay`]).
pub(super) const RELAY_TRY: Duration = Duration::from_secs(10);

async fn dial_link(ep: &Endpoint, link: &mut Link, relay_only: bool, limit: Duration) -> (net::DialResult, net::DialFunnel) {
    // Unix lobby children receive plain socket addresses on the command line.
    // Recover their forward from the node before their first dial, not after connect.
    if link.from_lobby && !relay_only {
        let mut forward = link.forward.take();
        if forward.is_none() && link.addrs.iter().any(|a| a.ip().is_loopback()) {
            forward = live_forward(link.id).await;
        }
        replace_forward(&mut link.addrs, forward);
        net::set_viewer_forward(ep.id(), link.id, forward);
    }
    let (addrs, relays) = link.dial_parts(relay_only);
    let outcome = net::connect_with_fallback(ep, link.id, &addrs, &relays, &[], crate::proto::ALPN, limit, || None).await;
    if outcome.poisoned_addrs {
        // This viewer has its own UDP socket. The node's id-only clear would
        // discard addresses learned by a newer Meet while our dial was in flight.
        log!("stale direct address caused handshake abort; cleared this viewer's cached addresses");
        link.addrs.clear();
    }
    (outcome.result, outcome.funnel)
}

// Only a live Meet can carry the callback request. Its direction selects the head start.
fn meet_inbound_only(reply: Option<&str>) -> Option<bool> {
    match reply {
        Some("ok\t1\t0") => Some(false),
        Some("ok\t1\t1") => Some(true),
        _ => None,
    }
}

fn desktop_timeout(inbound_only: Option<bool>) -> &'static str {
    match inbound_only {
        Some(true) => tr("大厅在线，但桌面连接超时：当前大厅连接由对方发起。",
            "The device is online in the lobby, but the desktop connection timed out. The peer initiated the lobby connection."),
        Some(false) => tr("大厅在线，但桌面连接超时。", "The device is online in the lobby, but the desktop connection timed out."),
        None => tr("连不上对方：没有回应（对方没开机、没联网、睡着了，或者找不到通路）",
            "Cannot connect: no response (remote PC is off, offline, asleep, or unreachable)"),
    }
}

async fn reverse_dial_accept(
    peer: EndpointId, mut policy: net::Relays, primary: Vec<RelayUrl>,
    mode: net::SessionRoute, outbound: &crate::lobby::OutboundEndpoint, started: tokio::time::Instant,
    reply: impl AsyncFn(String) -> Option<String>,
) -> Result<(Connection, crate::lobby::OutboundEndpoint)> {
    struct CloseOnDrop(Option<Endpoint>);
    impl Drop for CloseOnDrop {
        fn drop(&mut self) {
            if let Some(ep) = self.0.take() {
                if let Ok(rt) = tokio::runtime::Handle::try_current() {
                    rt.spawn(async move { let _ = tokio::time::timeout(Duration::from_secs(2), ep.close()).await; });
                }
            }
        }
    }

    let status = reply(format!("meet-status\t{peer}")).await;
    let inbound_only = meet_inbound_only(status.as_deref()).context("no active Meet")?;
    if !inbound_only {
        tokio::time::sleep_until(started + Duration::from_millis(1500)).await;
    }
    let secret = SecretKey::generate();
    let viewer = secret.public();
    let proof = reply(format!("proof\t{viewer}")).await
        .and_then(|s| s.strip_prefix("ok\t").map(str::to_owned))
        .context("missing reverse session proof")?;
    anyhow::ensure!(crate::ident::identify(viewer, &proof)? == crate::ident::identify(outbound.endpoint.id(), &outbound.proof)?,
        "device identity changed");
    policy.token = Some(proof.clone());
    let mut guard = CloseOnDrop(Some(net::viewer_endpoint(secret, &policy, mode, Some(primary)).await?));
    let ep = guard.0.as_ref().unwrap();
    ep.set_alpns(vec![crate::proto::REVERSE_DESKTOP_ALPN.to_vec()]);
    let port = ep.bound_sockets().into_iter().find(SocketAddr::is_ipv4).context("no IPv4 reverse socket")?.port();
    let answer = reply(format!("reverse-dial\t{peer}\t{viewer}\t{port}")).await;
    anyhow::ensure!(matches!(answer.as_deref(), Some("ok" | "ok\t")), "reverse request was not accepted");
    let conn = accept_reverse_peer(ep, peer).await?;
    ep.set_alpns(Vec::new()); // This endpoint accepts only the one desktop connection.
    let endpoint = guard.0.take().unwrap();
    Ok((conn, crate::lobby::OutboundEndpoint { endpoint, proof, borrowed: false, reused: false }))
}

async fn accept_reverse_peer(endpoint: &Endpoint, peer: EndpointId) -> Result<Connection> {
    while let Some(incoming) = endpoint.accept().await {
        if let Ok(conn) = incoming.await {
            if conn.remote_id() == peer { return Ok(conn); }
            conn.close(0u32.into(), b"unexpected peer");
        }
    }
    bail!("reverse endpoint closed")
}

async fn initial_dial(
    lease: &mut crate::lobby::OutboundEndpoint, link: &mut Link, mode: net::SessionRoute,
    limit: Duration,
) -> (net::DialResult, net::DialFunnel) {
    if mode.relay_only { return dial_link(&lease.endpoint, link, true, limit).await; }
    let start = tokio::time::Instant::now();
    #[cfg(windows)]
    let source = link.source.clone();
    let winner = {
        let reverse = reverse_dial_accept(link.id, link.endpoint_relays(false), link.primary.clone(), mode, lease,
            start, async move |cmd| node_reply(cmd, #[cfg(windows)] source.clone()).await);
        let deadline = start + limit;
        let reverse = tokio::time::timeout_at(deadline, reverse);
        let forward = async {
            tokio::time::timeout_at(deadline, dial_link(&lease.endpoint, link, false, limit)).await
                .unwrap_or_else(|_| (net::DialResult::TimedOut, Default::default()))
        };
        tokio::pin!(forward, reverse);
        tokio::select! {
            biased;
            result = &mut forward => {
                if matches!(result.0, net::DialResult::Connected(_)) { return result; }
                match reverse.await {
                    Ok(Ok(winner)) => winner,
                    _ => return result,
                }
            }
            result = &mut reverse => match result {
                Ok(Ok(winner)) => winner,
                _ => return forward.await,
            },
        }
    };
    let (conn, owned) = winner;
    let elapsed = start.elapsed().as_millis();
    log!("initial dial: reverse desktop connected in {elapsed} ms");
    let previous = std::mem::replace(lease, owned);
    if !previous.borrowed { tokio::spawn(async move { previous.close_owned().await }); }
    (net::DialResult::Connected(conn), net::DialFunnel { total_elapsed_ms: elapsed, ..Default::default() })
}

fn replace_forward(addrs: &mut Vec<SocketAddr>, forward: Option<net::Forward>) {
    addrs.retain(|a| !a.ip().to_canonical().is_loopback());
    if let Some((a, _)) = forward { addrs.push(a); }
}

async fn live_forward(id: EndpointId) -> Option<net::Forward> {
    let reply = local_node_reply(format!("dial-live-direct\t{id}")).await?;
    parse_direct_fields(&reply, net::is_physical_on_link)?.1
}

/// Named-pipe I/O is blocking; never run it on the control/media reader.
async fn local_node_reply(req: String) -> Option<String> {
    node_reply(req, #[cfg(windows)] local().node.get().cloned()).await
}

async fn node_reply(req: String, #[cfg(windows)] source: Option<crate::lobby::ViewerSource>) -> Option<String> {
    let wait = crate::node::request_timeout(&req, Duration::from_millis(250));
    tokio::time::timeout(
        wait.max(Duration::from_millis(500)),
        tokio::task::spawn_blocking(crate::session_log::worker(move || {
            #[cfg(windows)]
            if let Some(source) = source { return source.local_reply(&req); }
            crate::node::call_here_with_wait(&req, wait)
        })),
    )
    .await
    .ok()?
    .ok()?
    .ok()
}

/// Read fresh candidates without changing the current endpoint's relay or pin map.
async fn refresh_link_from_node(link: &mut Link) -> Result<bool> {
    if !link.from_lobby { return Ok(false); }
    #[cfg(windows)]
    let plan = if let Some(source) = &link.source { Some(source.plan(link.id).await?) } else { None };
    #[cfg(not(windows))]
    let plan: Option<DialPlan> = None;
    let plan = match plan {
        Some(plan) => plan,
        None => {
            let Some(raw) = local_node_reply(format!("dial\t{}", link.id)).await else { return Ok(false) };
            parse_dial_reply(&raw).ok_or_else(|| anyhow!("invalid refreshed dial plan"))?
        }
    };
    let before = link.relays.clone();
    #[cfg(windows)]
    { link.confirmed &= link.source.as_ref().is_some_and(|source| source.confirms(&plan)); }
    link.merge_dial(plan);
    Ok(before != link.relays)
}

// merge_dial keeps fallbacks. Only a new port on the same WAN IP supersedes
// a failed candidate; a reordering of previously tried ports does not.
fn prune_replaced_wan(addrs: &mut Vec<SocketAddr>, tried: &[SocketAddr]) {
    let fresh: Vec<_> = addrs.iter().copied().filter(|a| a.port() != 0 && !tried.contains(a)).collect();
    addrs.retain(|a| {
        net::is_lan(a.ip()) || !tried.contains(a)
            || !fresh.iter().any(|b| b.ip() == a.ip() && b.port() != a.port())
    });
}

#[cfg(windows)]
pub(super) enum InitialGpu {
    Ready(Option<super::decode::SelectedGpu>),
    H264(std::thread::JoinHandle<Result<super::decode::SelectedGpu>>),
}

#[cfg(windows)]
impl InitialGpu {
    pub(super) fn take(self) -> Option<super::decode::SelectedGpu> {
        match self {
            Self::Ready(selected) => selected,
            Self::H264(worker) => worker.join().ok().and_then(Result::ok),
        }
    }
}

#[cfg(windows)]
pub(super) struct EarlyWindow {
    pub window: window::ViewerWindowHandle,
    pub state: Arc<WindowState>,
    pub epoch: Instant,
    pub tx: mpsc::UnboundedSender<StampedMsg>,
    pub rx: mpsc::UnboundedReceiver<StampedMsg>,
    pub render: super::decode::EarlyRender,
}

#[cfg(unix)]
pub(super) struct UnixEarlyWindow {
    pub window: window::ViewerWindowHandle,
    pub state: Arc<WindowState>,
    pub epoch: Instant,
    pub tx: mpsc::UnboundedSender<StampedMsg>,
    pub rx: mpsc::UnboundedReceiver<StampedMsg>,
}

#[cfg(windows)]
struct EarlyDialDone {
    link: Link,
    lease: crate::lobby::OutboundEndpoint,
    mode: net::SessionRoute,
    init_addrs: Vec<SocketAddr>,
    dial_start: Instant,
    first: net::DialResult,
    funnel: net::DialFunnel,
}

#[cfg(windows)]
struct EarlyDial {
    task: tokio::task::JoinHandle<Result<EarlyDialDone>>,
}

#[cfg(windows)]
impl Drop for EarlyDial {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[cfg(windows)]
pub(super) fn run_windows(a: &ViewArgs, launch: Option<LobbyLaunch>) -> Result<()> {
    let Some(launch) = launch else { return run_core(a, None); };
    let LobbyLaunch { source, plan, click_at, report, register, gpu_cache, target } = launch;
    let id = a.id.to_string();
    // Start endpoint bind + initial QUIC dial concurrently with Win32 window creation.
    let mut early_link = Link::new(a, None, String::new(), true, Some(source.primary_relays()))?;
    early_link.confirmed = source.confirms(&plan)
        && plan.own == early_link.relays.own
        && plan.via == early_link.via
        && plan.public == early_link.relays.public;
    early_link.forward = plan.forward;
    early_link.source = Some(source.clone());
    let mode = early_link.initial_route(a);
    let early_limit = if mode.relay_only && !a.relay_only && !early_link.testing_relay() {
        RELAY_TRY
    } else {
        Duration::from_secs(15)
    };
    let early_dial = EarlyDial {
        task: source.runtime().spawn(crate::session_log::task(async move {
            let bind_start = Instant::now();
            let mut lease = early_link.open(mode).await?;
            log!("viewer startup: endpoint creation {} ms", bind_start.elapsed().as_millis());
            let init_parts = early_link.dial_parts(mode.relay_only);
            log!(
                "initial dial ({}): {} direct addr(s), {} relay(s)",
                if mode.relay_only { "relay-only" } else { "auto" },
                init_parts.0.len(),
                init_parts.1.len()
            );
            let dial_start = Instant::now();
            let (first, funnel) = initial_dial(&mut lease, &mut early_link, mode, early_limit).await;
            Ok(EarlyDialDone {
                link: early_link,
                lease,
                mode,
                init_addrs: init_parts.0,
                dial_start,
                first,
                funnel,
            })
        })),
    };
    let epoch = Instant::now();
    let (tx, rx) = mpsc::unbounded_channel();
    let quality = crate::quality::QualitySession::new(&id, a.fps, a.mbps);
    let state = WindowState::new(CtrlTx::with_scroll(tx.clone(), epoch, quality.invert_scroll_flag()), (0, 0), !a.view_only, a.hook_test);
    let title = a.name.clone().unwrap_or_else(|| a.id.fmt_short().to_string());
    let key = a.key.clone().unwrap_or_else(net::default_key_path);
    let window = window::create_instance_with_target(state.clone(), quality,
        crate::audio::config::AudioSession::new(&id), &title, (960, 540), false, target, || {
            window::init_hotkeys(&key);
            window::set_parent(a.parent.unwrap_or_default());
            if let Some(group) = a.session_group { window::set_session_group_token(group); }
            if let Some(display) = &a.display { window::set_detached(display); }
            let local = local();
            let _ = local.node.set(source.clone());
            let _ = local.report.set(report);
        })?;
    struct OnExit(window::ViewerWindowHandle);
    impl Drop for OnExit { fn drop(&mut self) { self.0.close(); } }
    let _guard = OnExit(window.clone());
    if !register(window.clone()) { return Ok(()); }
    window.with(|| {
        let render = super::decode::EarlyRender::start(window.clone(), a.hevc_caps, gpu_cache)?;
        run_core(a, Some((source, click_at, EarlyWindow { window: window.clone(), state, epoch, tx, rx, render }, early_dial)))
    })
}

#[cfg(unix)]
pub(super) fn run_unix_hosted(a: &ViewArgs, launch: super::UnixHostedLaunch) -> Result<()> {
    let super::UnixHostedLaunch { secret, proof, click_at, target, cmd_as_ctrl, status_sink, register } = launch;
    let id = a.id.to_string();
    let epoch = Instant::now();
    let (tx, rx) = mpsc::unbounded_channel();
    let quality = crate::quality::QualitySession::new_with_default(
        &id,
        a.fps,
        a.mbps,
        !cfg!(target_os = "macos") || cmd_as_ctrl,
    );
    let state = WindowState::new(
        CtrlTx::with_scroll(tx.clone(), epoch, quality.invert_scroll_flag()),
        (0, 0),
        !a.view_only,
        a.hook_test,
    );
    let title = a.name.clone().unwrap_or_else(|| a.id.fmt_short().to_string());
    #[cfg(target_os = "linux")]
    let key = a.key.clone().unwrap_or_else(net::default_key_path);
    let window = window::create_instance_with_target(
        state.clone(),
        quality,
        crate::audio::config::AudioSession::new(&id),
        &title,
        (960, 540),
        true,
        target,
        || {
            #[cfg(target_os = "linux")]
            window::init_hotkeys(&key);
            window::set_parent(a.parent.unwrap_or_default());
            if let Some(display) = &a.display { window::set_detached(display); }
            let _ = local().status_sink.set(status_sink);
        },
    )?;
    struct OnExit(window::ViewerWindowHandle);
    impl Drop for OnExit { fn drop(&mut self) { self.0.close(); } }
    let _guard = OnExit(window.clone());
    if !register(window.clone()) { return Ok(()); }
    window.with(|| {
        run_core(a, Some((secret, proof, click_at, UnixEarlyWindow { window: window.clone(), state, epoch, tx, rx })))
    })
}

pub(super) fn run_inner(a: &ViewArgs) -> Result<()> {
    #[cfg(windows)]
    { run_windows(a, None) }
    #[cfg(unix)]
    { run_core(a, None) }
}

fn run_core(
    a: &ViewArgs,
    #[cfg(windows)] input: Option<(crate::lobby::ViewerSource, Instant, EarlyWindow, EarlyDial)>,
    #[cfg(unix)] hosted: Option<(iroh::SecretKey, String, Instant, UnixEarlyWindow)>,
) -> Result<()> {
    #[cfg(windows)]
    let (rt_source, owned_rt, source, t_start, mut early, early_dial) = match input {
        Some((source, click, early, dial)) => (Some(source.clone()), None, Some(source), click, Some(early), Some(dial)),
        None => (
            None,
            Some(tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?),
            None,
            Instant::now(),
            None,
            None,
        ),
    };
    #[cfg(windows)]
    let rt: &tokio::runtime::Runtime = rt_source.as_ref().map_or_else(|| owned_rt.as_ref().unwrap(), |s| s.runtime());
    #[cfg(unix)]
    let rt: &tokio::runtime::Runtime = {
        static UNIX_RUNTIME: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
        UNIX_RUNTIME.get_or_init(|| tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2).enable_all().build().expect("shared viewer runtime"))
    };
    #[cfg(unix)]
    let (hosted_creds, t_start, early) = match hosted {
        Some((secret, proof, click, early)) => (Some((secret, proof)), click, Some(early)),
        None => (None, Instant::now(), None),
    };
    crate::term::set_session(a.id, &a.name.clone().unwrap_or_else(|| a.id.fmt_short().to_string()));
    emit_event(ViewEvent::Connecting);
    #[cfg(windows)]
    let from_lobby = source.is_some() || a.proof_stdin;
    #[cfg(unix)]
    let from_lobby = hosted_creds.is_some() || a.proof_stdin;
    #[cfg(windows)]
    let in_process = source.is_some();
    #[cfg(unix)]
    let in_process = early.is_some();
    #[cfg(windows)]
    let (secret, proof) = if in_process { (None, String::new()) } else {
        let (key, proof) = session_key(a)?; (Some(key), proof)
    };
    #[cfg(unix)]
    let (secret, proof) = match hosted_creds {
        Some((key, proof)) => (Some(key), proof),
        None => { let (key, proof) = session_key(a)?; (Some(key), proof) }
    };
    #[cfg(windows)]
    let issuer = source.as_ref().map(|s| s.device());
    #[cfg(not(windows))]
    let issuer = None;
    let auth_ready = Instant::now();
    log!("viewer startup: session credentials ready at {} ms", t_start.elapsed().as_millis());
    if a.popout_pipe { crate::popout_link::start_reader()?; }
    window::set_parent(a.parent.unwrap_or(0));
    #[cfg(windows)]
    if let Some(group) = a.session_group { window::set_session_group_token(group); }
    if let Some(display) = a.display.clone() {
        window::set_detached(&display);
    } else {
        let _ = local().spec.set(Arc::new(DetachSpec {
            #[cfg(windows)]
            caps: Default::default(),
            device: a.id.to_string(),
            key: a.key.clone().unwrap_or_else(net::default_key_path),
            addr: a.addr.clone(),
            via: a.via.clone(),
            relay: a.relay.clone(),
            no_public: a.no_public,
            relay_only: a.relay_only,
            read_only: a.view_only,
            lobby_issuer: if issuer.is_some() { issuer } else if from_lobby {
                if proof.is_empty() { bail!("missing lobby session proof") }
                Some(crate::ident::identify(secret.as_ref().unwrap().public(), &proof)?)
            } else { None },
        }));
    }
    // Every window of this device takes the picture the others chose: that
    // choice is the device's line, so each window only watches that file.
    let id = a.id.to_string();
    if !in_process {
        #[cfg(windows)]
        crate::quality::start(&id, a.fps, a.mbps, true);
        if a.display.is_none() { crate::audio::config::start(&id); }
    }
    crate::quality::follow_shared(id.clone());
    let primary = a.display.is_none();
    let hello_quality = crate::quality::choice().quality(crate::quality::screen());
    let hello_display = hello_vdisplay(&id, a.view_only, false);
    let restore = if primary { crate::quality::restore_vdisplays(&id, a.view_only) } else { Vec::new() };
    // Whether HEVC (and its 4:4:4) decodes here, found out while connecting.
    #[cfg(windows)]
    enum HevcStartup {
        Probing(std::thread::JoinHandle<Result<super::decode::SelectedGpu>>, bool),
        Early,
    }
    #[cfg(windows)]
    let hevc = if early.is_some() { HevcStartup::Early } else {
        let limit = a.hevc_caps;
        HevcStartup::Probing(std::thread::spawn(crate::session_log::worker(move || {
            mf::init_thread()?;
            super::decode::select_gpu(limit, None, &[])
        })), limit.is_some_and(|c| normalize_hevc_caps(c) == 0))
    };
    #[cfg(windows)]
    let precompile = early.is_none().then(|| std::thread::spawn(crate::session_log::worker(crate::torgb::precompile)));
    #[cfg(not(windows))]
    let hevc = std::thread::spawn(crate::session_log::worker(|| -> Result<u8> {
        let _ = CAN_HEVC444;
        render::hevc_caps()
    }));
    #[cfg(windows)]
    let (mut link, mut lease, mut mode, init_addrs, dial_start, mut first, mut funnel) = if let Some(mut ed) = early_dial {
        drop(source);
        let done = rt
            .block_on(while_open(None, &mut ed.task))?
            .map_err(|e| anyhow!("initial dial task failed: {e}"))??;
        (done.link, done.lease, done.mode, done.init_addrs, done.dial_start, done.first, done.funnel)
    } else {
        let mut link = Link::new(a, secret, proof, from_lobby, source.as_ref().map(|s| s.primary_relays()))?;
        let mode = link.initial_route(a);
        let relay_only = mode.relay_only;
        let bind_start = Instant::now();
        let mut lease = rt.block_on(while_open(None, crate::session_log::task(link.open(mode))))??;
        log!("viewer startup: setup {} ms, endpoint creation {} ms",
            bind_start.duration_since(auth_ready).as_millis(), bind_start.elapsed().as_millis());
        let first_limit = if relay_only && !a.relay_only && !link.testing_relay() { RELAY_TRY } else { Duration::from_secs(15) };
        let init_parts = link.dial_parts(relay_only);
        log!(
            "initial dial ({}): {} direct addr(s), {} relay(s)",
            if relay_only { "relay-only" } else { "auto" },
            init_parts.0.len(),
            init_parts.1.len()
        );
        let dial_start = Instant::now();
        let (first, funnel) = rt.block_on(while_open(None, initial_dial(&mut lease, &mut link, mode, first_limit)))?;
        (link, lease, mode, init_parts.0, dial_start, first, funnel)
    };
    #[cfg(not(windows))]
    let (mut link, mut lease, mut mode, init_addrs, dial_start, mut first, mut funnel) = {
        let mut link = Link::new(a, secret, proof, from_lobby, None)?;
        let mode = link.initial_route(a);
        let relay_only = mode.relay_only;
        let bind_start = Instant::now();
        let mut lease = rt.block_on(while_open(None, crate::session_log::task(link.open(mode))))??;
        log!("viewer startup: setup {} ms, endpoint creation {} ms",
            bind_start.duration_since(auth_ready).as_millis(), bind_start.elapsed().as_millis());
        let first_limit = if relay_only && !a.relay_only && !link.testing_relay() { RELAY_TRY } else { Duration::from_secs(15) };
        let init_parts = link.dial_parts(relay_only);
        log!(
            "initial dial ({}): {} direct addr(s), {} relay(s)",
            if relay_only { "relay-only" } else { "auto" },
            init_parts.0.len(),
            init_parts.1.len()
        );
        let dial_start = Instant::now();
        let (first, funnel) = rt.block_on(while_open(None, initial_dial(&mut lease, &mut link, mode, first_limit)))?;
        (link, lease, mode, init_parts.0, dial_start, first, funnel)
    };
    let r = (|| -> Result<()> {
    let mut ep = lease.endpoint.clone();
    let mut retried = false;

    if mode.relay_only && !a.relay_only && !link.testing_relay() && !matches!(first, net::DialResult::Connected(_)) {
        log!("no connection through the relay in {} s: 自动 instead", RELAY_TRY.as_secs());
        rt.block_on(lease.close_owned());
        mode.relay_only = false;
        retried = true;
        lease = rt.block_on(while_open(None, link.open(mode)))??;
        (first, funnel) = rt.block_on(while_open(None, initial_dial(&mut lease, &mut link, mode, Duration::from_secs(15))))?;
        ep = lease.endpoint.clone();
    } else if !mode.relay_only && link.from_lobby && !matches!(first, net::DialResult::Connected(_)) {
        // Cold-start recovery: if the first attempt raced relay/QAD startup or
        // hit a stale direct address, refresh candidates from the local node,
        // clear inactive IP paths in memory, and perform one fast retry.
        let tried_addrs = init_addrs;
        retried = true;
        log!("initial dial did not connect; refreshing candidates from local node and retrying once");
        (first, funnel) = rt.block_on(while_open(None, async {
            ep.clear_ip_addrs(link.id).await;
            if refresh_link_from_node(&mut link).await? {
                lease.close_owned().await;
                lease = link.open(mode).await?;
                ep = lease.endpoint.clone();
            }
            let (_, relays) = link.dial_parts(false);
            // Prune stale WAN addresses first so we know what fresh candidates remain.
            // If the node returned the exact same non-LAN addresses that just failed
            // and relays exist, drop those stale WAN addresses on the recovery retry
            // so the handshake succeeds via relay and upgrades via QNT.
            if link.addrs == tried_addrs && !relays.is_empty() {
                link.addrs.retain(|a| net::is_lan(a.ip()));
            } else {
                prune_replaced_wan(&mut link.addrs, &tried_addrs);
            }
            let has_fresh_physical_lan = link.addrs.iter().any(|a| {
                a.port() != 0
                    && !tried_addrs.contains(a)
                    && net::is_physical_on_link(*a)
            });
            if !relays.is_empty() && !has_fresh_physical_lan {
                let _ = tokio::time::timeout(Duration::from_millis(1200), ep.online()).await;
            }
            Ok::<_, anyhow::Error>(dial_link(&ep, &mut link, false, Duration::from_secs(10)).await)
        }))??;
    }
    let conn = match first {
        net::DialResult::Connected(conn) => conn,
        result => {
            let why = match result {
                net::DialResult::Failed(e) if !net::is_connect_timeout(&e) => format!("{}{e:#}", tr("连不上对方：", "Cannot connect: ")),
                _ => {
                    let reply = rt.block_on(while_open(None, local_node_reply(format!("meet-status\t{}", link.id))))?;
                    desktop_timeout(meet_inbound_only(reply.as_deref())).to_owned()
                }
            };
            if link.from_lobby { emit_event(ViewEvent::DesktopDial(Some(why.clone()))); }
            bail!("{why}");
        }
    };
    {
        let connected_at = Instant::now();
        let dial_ms = connected_at.duration_since(dial_start).as_millis() as u64;
        let (init_path, _, init_rtt_ms) = net::selected_path(&conn);
        #[cfg_attr(not(windows), allow(unused_mut))]
        let mut initial_dial = InitialDial {
            dial_at: dial_start, capability_wait: Duration::ZERO, warm_ep: lease.reused,
            t_start,
            dial_ms,
            connected_at,
            init_path,
            init_rtt_ms,
            funnel,
            retried,
        };
        #[cfg(windows)]
        let (hevc_res, initial_gpu) = match hevc {
            HevcStartup::Early => {
                let (caps, waited) = early.as_mut().unwrap().render.caps();
                initial_dial.capability_wait = waited;
                (caps, InitialGpu::Ready(None))
            }
            // Zero is safe on every adapter, even before the render worker opens it.
            HevcStartup::Probing(worker, true) => (Ok(0), InitialGpu::H264(worker)),
            HevcStartup::Probing(worker, false) => {
                let wait_at = Instant::now();
                let waiting = !worker.is_finished();
                let selection = worker.join().unwrap_or_else(|_| Err(anyhow!("HEVC probe panicked")));
                if waiting { initial_dial.capability_wait = wait_at.elapsed(); }
                match selection {
                    Ok(selected) => (Ok(selected.caps), InitialGpu::Ready(Some(selected))),
                    Err(e) => (Err(e), InitialGpu::Ready(None)),
                }
            }
        };
        #[cfg(not(windows))]
        let hevc_res = match hevc.join() {
            Ok(res) => res,
            Err(_) => Ok(0),
        };
        let caps = match hevc_res {
            Ok(caps) => caps,
            Err(e) => {
                log!("no HEVC decoding here ({e:#}); asking for H.264");
                0
            }
        } | crate::proto::CAN_NO_WINDOWS
            | if a.view_only { 0 } else { crate::proto::CAN_RELATIVE_MOUSE | crate::proto::CAN_LOCK_KEYS }
            | if a.display.is_some() {
                crate::proto::CAN_DETACHED_DISPLAY
            } else {
                crate::proto::CAN_PRIVATE_POPOUT | if a.view_only { 0 } else { crate::proto::CAN_VDISPLAY_MEMORY }
            };
        // On Linux, lock-key sync is only available on native X11 with XKB.
        #[cfg(target_os = "linux")]
        let caps = if crate::x11::viewer_lock_keys_supported() != 0 {
            caps
        } else {
            caps & !crate::proto::CAN_LOCK_KEYS
        };
        let (_, mut initial_caps) = watch::channel(caps);
        let hello = desktop_hello(&mut initial_caps, lease.proof.clone(), hello_quality, hello_display, restore);
        let first_stream = rt.block_on(while_open(Some(&conn), super::session::send_hello(&conn, hello, primary)))?;
        log!("viewer startup: QUIC connected in {dial_ms} ms via {} (rtt {}), funnel: [{}]",
            net::path_label(init_path), format_rtt_log(init_path, init_rtt_ms), format_dial_funnel(&initial_dial.funnel, retried));
        run_connected(
            rt,
            a,
            Route { link, ep: ep.clone(), lease: ActiveEndpoint::new(lease.clone()), mode },
            &conn,
            initial_dial,
            first_stream,
            caps,
            early,
            #[cfg(windows)]
            initial_gpu,
            #[cfg(windows)]
            precompile,
        )
    }
    })();
    rt.block_on(lease.close_owned());
    r
}

struct LeaseState {
    active: usize,
    closing: bool,
}

struct FileLeaseInner {
    state: Mutex<LeaseState>,
    idle: tokio::sync::Notify,
}

struct FileEndpointLease(Arc<FileLeaseInner>);

impl Drop for FileEndpointLease {
    fn drop(&mut self) {
        let mut st = self.0.state.lock().unwrap();
        st.active = st.active.saturating_sub(1);
        if st.active == 0 {
            self.0.idle.notify_waiters();
        }
    }
}

/// Active viewer endpoint plus a lightweight lease counter protecting in-flight
/// file transfers when `Route::switch` replaces a non-borrowed endpoint.
#[derive(Clone)]
pub(super) struct ActiveEndpoint {
    pub(super) outbound: crate::lobby::OutboundEndpoint,
    leases: Arc<FileLeaseInner>,
}

impl ActiveEndpoint {
    pub(super) fn new(outbound: crate::lobby::OutboundEndpoint) -> Self {
        Self {
            outbound,
            leases: Arc::new(FileLeaseInner {
                state: Mutex::new(LeaseState { active: 0, closing: false }),
                idle: tokio::sync::Notify::new(),
            }),
        }
    }

    pub(super) fn acquire_file_lease(&self) -> Option<Arc<dyn std::any::Any + Send + Sync>> {
        let mut st = self.leases.state.lock().unwrap();
        if st.closing {
            return None;
        }
        st.active += 1;
        Some(Arc::new(FileEndpointLease(self.leases.clone())))
    }

    async fn wait_idle(leases: &FileLeaseInner) {
        loop {
            let notified = leases.idle.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if leases.state.lock().unwrap().active == 0 {
                return;
            }
            notified.await;
        }
    }

    pub(super) async fn close_sync(&self) {
        if self.outbound.borrowed {
            return;
        }
        self.leases.state.lock().unwrap().closing = true;
        self.outbound.close_owned().await;
    }

    pub(super) async fn close_or_defer(&self) {
        if self.outbound.borrowed {
            return;
        }
        let active = {
            let mut st = self.leases.state.lock().unwrap();
            st.closing = true;
            st.active
        };
        if active == 0 {
            self.outbound.close_owned().await;
            return;
        }
        let outbound = self.outbound.clone();
        let leases = self.leases.clone();
        tokio::spawn(async move {
            Self::wait_idle(&leases).await;
            outbound.close_owned().await;
        });
    }

    pub(super) async fn close_with_grace(&self, grace: Duration) {
        if self.outbound.borrowed {
            return;
        }
        self.leases.state.lock().unwrap().closing = true;
        let _ = tokio::time::timeout(grace, Self::wait_idle(&self.leases)).await;
        self.outbound.close_owned().await;
    }
}

/// The connection's endpoint and 线路, replaced when 线路 changes.
pub(super) struct Route {
    pub(super) link: Link,
    pub(super) ep: Endpoint,
    pub(super) lease: ActiveEndpoint,
    pub(super) mode: net::SessionRoute,
}

impl Route {
    /// Manual CLI and an explicitly relay-only route must not initiate direct probes.
    pub(super) fn public_pause_route(&self, conn: &Connection) -> Option<(Endpoint, Connection)> {
        (self.link.from_lobby && !self.mode.relay_only && self.link.relays.public)
            .then(|| (self.ep.clone(), conn.clone()))
    }

    /// Eligible for seamless physical-LAN hot migration (lobby sessions that allow direct IP).
    pub(super) fn lan_upgrade_route(&self, conn: &Connection) -> Option<(Endpoint, Connection)> {
        (self.link.from_lobby && !self.mode.relay_only)
            .then(|| (self.ep.clone(), conn.clone()))
    }

    /// Over to `relay_only`: the old endpoint goes first, so the relays never
    /// see this session key twice.
    pub(super) async fn switch(&mut self, mode: net::SessionRoute) -> Result<()> {
        if self.link.reuses_secret_key() {
            self.lease.close_sync().await;
        } else {
            self.lease.close_or_defer().await;
        }
        self.lease = ActiveEndpoint::new(self.link.open(mode).await?);
        self.ep = self.lease.outbound.endpoint.clone();
        self.mode = mode;
        Ok(())
    }

    pub(super) async fn dial(&mut self, limit: Duration) -> net::DialResult {
        let (res, _) = dial_link(&self.ep, &mut self.link, self.mode.relay_only, limit).await;
        res
    }

    /// Queries the local node for fresh candidate addresses and relays before
    /// reconnecting. No-op for manual CLI invocations (`!from_lobby`) and
    /// bounded so a stalled/absent pipe never blocks reconnect.
    pub(super) async fn refresh_from_node(&mut self) -> Result<()> {
        let changed = refresh_link_from_node(&mut self.link).await?;
        if changed || self.lease.outbound.borrowed { self.switch(self.mode).await?; }
        Ok(())
    }
}

const MAX_LIVE_WAN_PROBES: usize = 6;

// Only the dedicated local IPC reply is eligible, never the old dial plan or device name.
fn new_live_wan<'a>(reply: &str, seen: &'a mut Vec<SocketAddr>) -> &'a [SocketAddr] {
    let first = seen.len();
    if let Some(csv) = reply.strip_prefix("ok\t").filter(|s| !s.contains('\t')) {
        for addr in csv.trim().split(',').take(MAX_LIVE_WAN_PROBES).filter_map(|s| s.parse::<SocketAddr>().ok()) {
            if seen.len() == MAX_LIVE_WAN_PROBES {
                break;
            }
            if addr.port() != 0 && !seen.contains(&addr) {
                seen.push(addr);
            }
        }
    }
    &seen[first..]
}

/// Per control stream: idle until the host reports public-only, then at most
/// four local lookups and six distinct probes, all on this viewer's own endpoint.
pub(super) async fn watch_public_pause(ep: Endpoint, conn: Connection, mut paused: tokio::sync::watch::Receiver<(bool, u64)>) {
    let id = conn.remote_id();
    let mut next_lookup = tokio::time::Instant::now();
    let mut episode = 0;
    // A rapid resume -> pause can coalesce in a watch channel. Keep an episode ID
    // so the second pause still gets a fresh budget even when we never saw false.
    loop {
        episode = tokio::select! {
            _ = conn.closed() => return,
            state = paused.wait_for(|&(on, n)| on && n != episode) => match state {
                Ok(state) => state.1,
                Err(_) => return,
            },
        };
        let probe = async {
            use futures_util::StreamExt;
            let mut paths = conn.paths_stream();
            let mut seen_wan = Vec::new();
            let mut seen_direct = Vec::new();
            let started = tokio::time::Instant::now();
            for delay in [0, 2, 5, 8] {
                tokio::time::sleep_until(next_lookup.max(started + Duration::from_secs(delay))).await;
                // The host can notice the pause before our selected path catches up.
                // Wait within the episode deadline without spending a lookup slot.
                while net::selected_path_kind_rtt(&conn).0 != net::PathKind::Public {
                    if paths.next().await.is_none() { return; }
                }
                if conn.close_reason().is_some() {
                    return;
                }
                next_lookup = tokio::time::Instant::now() + Duration::from_secs(1);
                // EasyTier can become usable shortly after the host switches to
                // its public relay. Query both direct sources during this pause
                // window so the viewer can resume before the next 10-second LAN
                // watcher tick. Keep the forward synchronized with the node
                // before trying the loopback endpoint.
                if let Some(reply) = local_node_reply(format!("dial-live-direct\t{id}")).await
                    && let Some((lan, forward)) = parse_direct_fields(&reply, net::is_physical_on_link)
                {
                    net::set_viewer_forward(ep.id(), id, forward);
                    for addr in [lan, forward.map(|(addr, _)| addr)].into_iter().flatten() {
                        if conn.close_reason().is_some() { return; }
                        if !seen_direct.contains(&addr) {
                            ep.try_direct_addr(id, addr);
                            seen_direct.push(addr);
                        }
                    }
                }
                let Some(reply) = local_node_reply(format!("dial-live-wan\t{id}")).await else { continue };
                if conn.close_reason().is_some() || net::selected_path_kind_rtt(&conn).0 != net::PathKind::Public {
                    continue;
                }
                for &addr in new_live_wan(&reply, &mut seen_wan) {
                    ep.try_direct_addr(id, addr);
                }
                if seen_wan.len() >= MAX_LIVE_WAN_PROBES {
                    break;
                }
            }
        };
        // A resume, stream abort (sender dropped), or closed connection cancels
        // outstanding work. The control reader never waits for a local IPC reply.
        tokio::select! {
            biased;
            _ = conn.closed() => return,
            changed = paused.wait_for(|&(on, n)| !on || n != episode) => if changed.is_err() { return },
            _ = tokio::time::sleep(Duration::from_secs(10)) => {}
            _ = probe => {}
        }
    }
}

fn parse_forward_field(raw: &str) -> Option<net::Forward> {
    use rc_net::select::EasyTierTransport::*;
    let (raw, transport) = match raw.split_once('@') {
        None => (raw, None),
        Some((a, "udp")) => (a, Some(Udp)),
        Some((a, "tcp")) => (a, Some(Tcp)),
        Some((a, "relay")) => (a, Some(SelfHostedRelay)),
        _ => return None,
    };
    let a = raw.parse::<SocketAddr>().ok()?;
    (a.port() != 0 && a.ip() == std::net::Ipv4Addr::LOCALHOST).then_some((a, transport))
}

fn parse_direct_fields(reply: &str, is_physical: impl FnOnce(SocketAddr) -> bool) -> Option<(Option<SocketAddr>, Option<net::Forward>)> {
    let fields = reply.trim_end_matches(['\r', '\n']).strip_prefix("ok\t")?;
    let (physical, easytier) = fields.split_once('\t')?;
    if easytier.contains('\t') { return None; }
    let addr = |raw: &str| raw.parse::<SocketAddr>().ok().filter(|a| a.port() != 0);
    Some((addr(physical).filter(|a| is_physical(*a)), parse_forward_field(easytier)))
}

#[cfg(test)]
fn parse_live_direct(reply: &str, is_physical: impl FnOnce(SocketAddr) -> bool) -> Option<[Option<SocketAddr>; 2]> {
    parse_direct_fields(reply, is_physical).map(|(lan, room)| [lan, room.map(|(a, _)| a)])
}

fn due_direct_probes(
    [mut physical, mut easytier]: [Option<SocketAddr>; 2],
    open_ips: impl IntoIterator<Item = (SocketAddr, bool)>,
    last: &[Option<(SocketAddr, u64, Instant)>; 2],
    net_gen: u64,
    now: Instant,
) -> [Option<SocketAddr>; 2] {
    const PROBE_COOLDOWN: Duration = Duration::from_secs(60);
    for (open, selected_physical) in open_ips {
        if physical == Some(open) { physical = None; }
        if selected_physical || easytier == Some(open) { easytier = None; }
    }
    let candidates = [physical, easytier];
    std::array::from_fn(|i| candidates[i].filter(|addr| last[i].is_none_or(|(prev, gen_at_probe, at)| {
        prev != *addr || gen_at_probe != net_gen || now.duration_since(at) >= PROBE_COOLDOWN
    })))
}

async fn local_node_reply_or_closed(conn: &Connection, cmd: String) -> Option<String> {
    tokio::select! {
        biased;
        _ = conn.closed() => None,
        r = local_node_reply(cmd) => r,
    }
}

/// Discover fresh physical LAN and EasyTier paths on an active lobby Viewer session.
pub(super) async fn watch_lan_upgrade(ep: Endpoint, conn: Connection) {
    use iroh::Watcher;
    const POLL_INTERVAL: Duration = Duration::from_secs(10);

    let id = conn.remote_id();
    let mut addr_watch = ep.watch_addr();
    let mut net_gen: u64 = 0;
    let mut last_probes = [None; 2];

    loop {
        if conn.close_reason().is_some() {
            return;
        }
        if let Some(reply) = local_node_reply_or_closed(&conn, format!("dial-live-direct\t{id}")).await
            && let Some((lan, forward)) = parse_direct_fields(&reply, net::is_physical_on_link)
        {
            net::set_viewer_forward(ep.id(), id, forward);
            if forward.is_none() { last_probes[1] = None; }
            let candidates = [lan, forward.map(|(a, _)| a)];
            let paths = conn.paths();
            let open_ips = paths.iter().filter_map(|p| match p.remote_addr() {
                iroh::TransportAddr::Ip(a) => Some((*a, p.is_selected() && net::is_physical_on_link(*a))),
                _ => None,
            });
            let probes = due_direct_probes(candidates, open_ips, &last_probes, net_gen, Instant::now());
            for (candidate, last) in probes.into_iter().zip(&mut last_probes) {
                if let Some(addr) = candidate {
                    if conn.close_reason().is_some() { return; }
                    ep.try_direct_addr(id, addr);
                    *last = Some((addr, net_gen, Instant::now()));
                }
            }
        }
        tokio::select! {
            _ = conn.closed() => return,
            r = addr_watch.updated() => {
                if r.is_err() { return; }
                net::invalidate_egress_cache();
                net_gen = net_gen.wrapping_add(1);
            }
            _ = tokio::time::sleep(POLL_INTERVAL) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn easytier_dial_and_live_ipc_agree_on_underlay_and_withdrawal() {
        use rc_net::select::EasyTierTransport::{SelfHostedRelay, Tcp, Udp};
        let addr: SocketAddr = "127.0.0.1:40001".parse().unwrap();
        let lan: SocketAddr = "192.168.1.8:47820".parse().unwrap();
        for transport in [Some(Tcp), Some(SelfHostedRelay), Some(Udp), None] {
            let f = (addr, transport);
            let field = net::forward_field(f);
            let mut link = cli_link(&[]);
            link.merge_dial(DialPlan::from_node(&format!("{lan},{addr}\t\t\t0\tfixture\t{field}")).unwrap());
            assert_eq!(link.forward, Some(f));
            assert_eq!(parse_direct_fields(&format!("ok\t{lan}\t{field}"), |_| true), Some((Some(lan), Some(f))));
            let fallback: SocketAddr = "192.168.1.5:1111".parse().unwrap();
            assert_eq!(link.addrs, [lan, fallback, addr]);
            replace_forward(&mut link.addrs, None);
            assert_eq!(link.addrs, [lan, fallback]);
        }
        assert_eq!(parse_direct_fields("ok\t\t", |_| true), Some((None, None)));
        let relay = net::forward_field((addr, Some(rc_net::select::EasyTierTransport::SelfHostedRelay)));
        assert_eq!(relay, format!("{addr}@relay"));
        assert_eq!(parse_forward_field("127.0.0.1:40001@other"), None);
        assert_eq!(parse_forward_field("192.168.1.8:47820@tcp"), None);
        assert!(DialPlan::from_node(&format!("{lan}\t\t\t0\tfixture\t{addr}@tcp")).unwrap().forward.is_none());
    }

    #[test]
    fn live_direct_reply_preserves_empty_slots_and_requires_exact_framing() {
        let lan: SocketAddr = "192.168.1.8:47820".parse().unwrap();
        let et: SocketAddr = "127.0.0.1:45001".parse().unwrap();
        let parse = |line: &str| parse_live_direct(line, |a| a == lan);
        assert_eq!(parse(&format!("ok\t{lan}\t{et}")), Some([Some(lan), Some(et)]));
        assert_eq!(parse(&format!("ok\t{lan}\t\r\n")), Some([Some(lan), None]));
        assert_eq!(parse(&format!("ok\t\t{et}\n")), Some([None, Some(et)]));
        assert_eq!(parse("ok\t\t"), Some([None, None]));
        for malformed in ["ok", "ok\t", "ok\t192.168.1.8:47820", "err\t\t", "ok\t\t\t", "ok\t\t127.0.0.1:45001\textra"] {
            assert_eq!(parse(malformed), None, "{malformed:?}");
        }
    }

    #[test]
    fn live_direct_discards_only_the_invalid_slot() {
        let lan: SocketAddr = "192.168.1.8:47820".parse().unwrap();
        let et: SocketAddr = "127.0.0.1:45001".parse().unwrap();
        for bad in ["bad", "192.168.1.8:0", "100.64.0.5:47820"] {
            assert_eq!(parse_live_direct(&format!("ok\t{bad}\t{et}"), |a| a.ip() == lan.ip()), Some([None, Some(et)]));
        }
        for bad in ["bad", "127.0.0.1:0", "127.0.0.2:45001", "[::1]:45001", "192.168.1.8:47820"] {
            assert_eq!(parse_live_direct(&format!("ok\t{lan}\t{bad}"), |a| a == lan), Some([Some(lan), None]));
        }
    }

    #[test]
    fn live_direct_cooldowns_are_independent_per_address_and_network_generation() {
        let lan = "192.168.1.8:47820".parse().unwrap();
        let et = "127.0.0.1:45001".parse().unwrap();
        let both = [Some(lan), Some(et)];
        let now = Instant::now();
        assert_eq!(due_direct_probes(both, [], &[None; 2], 7, now), both);
        let last = [Some((lan, 7, now)), Some((et, 7, now + Duration::from_secs(1)))];
        assert_eq!(due_direct_probes(both, [], &last, 7, now + Duration::from_secs(59)), [None, None]);
        assert_eq!(due_direct_probes(both, [], &last, 7, now + Duration::from_secs(60)), [Some(lan), None]);
        assert_eq!(due_direct_probes(both, [], &last, 7, now + Duration::from_secs(61)), both);
        let shortly_after = now + Duration::from_secs(2);
        for slot in 0..2 {
            let mut changed = both;
            let mut addr = changed[slot].unwrap();
            addr.set_port(addr.port() + 1);
            changed[slot] = Some(addr);
            let mut expected = [None; 2];
            expected[slot] = Some(addr);
            assert_eq!(due_direct_probes(changed, [], &last, 7, shortly_after), expected);
        }
        assert_eq!(due_direct_probes(both, [], &last, 8, shortly_after), both);
    }

    #[test]
    fn live_direct_skips_open_backups_and_selected_physical_suppresses_only_easytier() {
        let lan = "192.168.1.8:47820".parse().unwrap();
        let et = "127.0.0.1:45001".parse().unwrap();
        let other_lan = "192.168.1.9:47820".parse().unwrap();
        let both = [Some(lan), Some(et)];
        let now = Instant::now();
        let due = |paths: &[(SocketAddr, bool)]| due_direct_probes(both, paths.iter().copied(), &[None; 2], 1, now);
        assert_eq!(due(&[(lan, false)]), [None, Some(et)]);
        assert_eq!(due(&[(et, false)]), [Some(lan), None]);
        assert_eq!(due(&[(lan, false), (et, false)]), [None, None]);
        assert_eq!(due(&[(lan, true)]), [None, None]);
        assert_eq!(due(&[(other_lan, true)]), [Some(lan), None]);
        assert_eq!(due(&[]), both);
    }

    #[test]
    fn public_pause_only_probes_new_live_wan_candidates_within_budget() {
        let mut seen = Vec::new();
        for raw in ["err\tunknown command", "ok\t", "ok\tbad", "ok\t8.8.8.8:0", "ok\t8.8.8.8:1,8.8.8.8:2\tvia\town\t1\tname"] {
            assert!(new_live_wan(raw, &mut seen).is_empty());
        }
        let a: SocketAddr = "8.8.8.8:1".parse().unwrap();
        let b: SocketAddr = "9.9.9.9:2".parse().unwrap();
        assert_eq!(new_live_wan("ok\t8.8.8.8:1,8.8.8.8:1", &mut seen), &[a]);
        assert_eq!(new_live_wan("ok\t8.8.8.8:1,9.9.9.9:2", &mut seen), &[b]);
        assert!(new_live_wan("ok\t8.8.8.8:1", &mut seen).is_empty());
        assert_eq!(new_live_wan("ok\t8.8.8.8:3,8.8.8.8:4,8.8.8.8:5,8.8.8.8:6,8.8.8.8:7", &mut seen).len(), 4);
        assert!(new_live_wan("ok\t8.8.8.8:8", &mut seen).is_empty());
    }

    #[test]
    fn issue225_meet_status_distinguishes_inbound_online_and_missing() {
        assert_eq!(meet_inbound_only(Some("ok\t1\t1")), Some(true));
        assert_eq!(meet_inbound_only(Some("ok\t1\t0")), Some(false));
        for reply in [None, Some("ok\t0\t0"), Some("err\tstarting up"), Some("ok\t1"), Some("ok\t0\t1")] {
            assert_eq!(meet_inbound_only(reply), None);
        }
        assert_ne!(desktop_timeout(Some(true)), desktop_timeout(Some(false)));
        assert_ne!(desktop_timeout(Some(false)), desktop_timeout(None));
    }

    #[tokio::test]
    async fn issue225_reverse_accept_rejects_wrong_peer_and_allows_viewer_to_open_control() -> Result<()> {
        let alpn = crate::proto::REVERSE_DESKTOP_ALPN;
        let local_ep = |alpns| async move {
            Endpoint::builder(iroh::endpoint::presets::Minimal).relay_mode(iroh::RelayMode::Disabled)
                .clear_ip_transports().bind_addr("127.0.0.1:0")?.alpns(alpns).bind().await.map_err(anyhow::Error::from)
        };
        let viewer = local_ep(vec![alpn.to_vec()]).await?;
        let host = local_ep(Vec::new()).await?;
        let wrong = local_ep(Vec::new()).await?;
        let addr = EndpointAddr::new(viewer.id()).with_ip_addr(viewer.bound_sockets()[0]);
        tokio::time::timeout(Duration::from_secs(5), async {
            let (accepted, dial) = tokio::join!(accept_reverse_peer(&viewer, host.id()), async {
                let other = wrong.connect(addr.clone(), alpn).await?;
                assert!(matches!(other.closed().await, ConnectionError::ApplicationClosed(_)));
                host.connect(addr, alpn).await.map_err(anyhow::Error::from)
            });
            let (accepted, dial) = (accepted?, dial?);
            assert_eq!(accepted.remote_id(), host.id());
            let device = SecretKey::generate();
            let hello = Msg::Hello { caps: 0, proof: crate::ident::issue(&device, viewer.id()), quality: Default::default(), vdisplay: Default::default() };
            let (sent, received) = tokio::join!(async {
                let (mut send, _recv) = accepted.open_bi().await?;
                send.write_all(&hello.encode()).await?;
                send.finish()?;
                Ok::<_, anyhow::Error>(())
            }, async {
                let (_send, mut recv) = dial.accept_bi().await?;
                let Msg::Hello { proof, .. } = read_msg(&mut recv).await? else { bail!("expected desktop Hello") };
                assert_eq!(crate::ident::identify(dial.remote_id(), &proof)?, device.public());
                Ok::<_, anyhow::Error>(())
            });
            sent?;
            received
        }).await??;
        Ok(())
    }

    fn cli_link(flags: &[&str]) -> Link {
        use clap::Parser;
        let id = SecretKey::from_bytes(&[9; 32]).public().to_string();
        let cmd = ["remote-control", "view", &id, "--key", "test-no-public/device.key", "--addr", "192.168.1.5:1111"];
        let cli = crate::Cli::try_parse_from(cmd.into_iter().chain(flags.iter().copied())).unwrap();
        let Some(crate::Cmd::View(args)) = cli.cmd else { unreachable!() };
        Link::new(&args, Some(SecretKey::from_bytes(&[7; 32])), "proof".into(), args.proof_stdin, None).unwrap()
    }

    #[test]
    fn cold_retry_prunes_only_replaced_wan_ports_after_merge() {
        let mut link = cli_link(&["--proof-stdin", "--addr", "8.8.8.8:1111", "--addr", "9.9.9.9:1111"]);
        let tried = link.addrs.clone();
        let [lan, old, other] = tried[..] else { unreachable!() };
        let new = SocketAddr::new(old.ip(), 2222);
        let second = SocketAddr::new(old.ip(), 3333);
        let new_lan = SocketAddr::new(lan.ip(), 2222);
        link.merge_dial(parse_dial_reply(&format!("ok\t{new},{second},{new_lan}\t\t\t0")).unwrap());
        assert_eq!(link.addrs, [new, second, new_lan, lan, old, other]);
        prune_replaced_wan(&mut link.addrs, &tried);
        assert_eq!(link.addrs, [new, second, new_lan, lan, other]);
    }

    #[test]
    fn cold_retry_keeps_reordered_ports_without_a_new_mapping() {
        let first: SocketAddr = "[2001:db8::1]:1234".parse().unwrap();
        let second = SocketAddr::new(first.ip(), 5678);
        let mut merged = vec![second, first];
        prune_replaced_wan(&mut merged, &[first, second]);
        assert_eq!(merged, [second, first]);
    }

    #[test]
    fn no_public_filters_explicit_relays_before_dial_and_bind() {
        let public = net::PUBLIC_RELAYS[0];
        let own = "https://own.example/";
        let peer = "https://peer.example/";
        let own_url: RelayUrl = own.parse().unwrap();
        let peer_url: RelayUrl = peer.parse().unwrap();
        let mixed = cli_link(&["--no-public", "--via", public, "--via", peer, "--relay", public, "--relay", own]);
        assert_eq!(mixed.relays.own, [own_url.clone()]);
        assert_eq!(mixed.relays.theirs, [peer_url.clone()]);

        let fallback = cli_link(&["--no-public", "--via", public, "--relay", own]);
        assert!(fallback.relays.theirs.is_empty());
        assert_eq!(fallback.relays.own, [own_url.clone()]);

        let blocked = cli_link(&["--no-public", "--relay-only", "--via", public, "--relay", public]);
        assert!(blocked.relays.own.is_empty() && blocked.relays.theirs.is_empty());
        assert!(blocked.relays.map().is_none());

        for (link, expected) in [(mixed, vec![peer_url]), (fallback, vec![own_url]), (blocked, vec![])] {
            assert!(!link.relays.public);
            assert_eq!(link.via, expected);
            for relay_only in [false, true] {
                let (ips, via) = link.dial_parts_with_primary(relay_only, &[]);
                assert_eq!(ips.is_empty(), relay_only);
                assert_eq!(via, expected);
                let target = link.dial_target_with_primary(relay_only, &[]);
                assert_eq!(target.relay_urls().cloned().collect::<Vec<_>>(), expected);
            }
        }
    }

    #[test]
    fn explicit_public_relays_are_kept_without_no_public() {
        let public = net::PUBLIC_RELAYS[0];
        let link = cli_link(&["--via", public, "--relay", public]);
        assert!(link.relays.public);
        assert_eq!(link.via, [net::public_relays()[0].clone()]);
        assert_eq!(link.relays.own, link.via);
        assert_eq!(link.relays.theirs, link.via);
    }

    #[cfg(feature = "desktop")]
    #[test]
    fn easytier_fresh_and_stale_local_ports_never_evict_an_existing_vpn() {
        let mut link = cli_link(&["--proof-stdin"]);
        let ordinary: Vec<SocketAddr> = (1..=8).map(|i| format!("100.64.0.{i}:4000").parse().unwrap()).collect();
        link.addrs=ordinary.clone();
        let old: SocketAddr="127.0.0.1:4004".parse().unwrap();
        let new: SocketAddr="127.0.0.1:4005".parse().unwrap();
        link.addrs.push(old);
        let plan = parse_dial_reply(&format!("ok\t{},{new}\t\t\t0",ordinary[0])).unwrap();
        link.merge_dial(plan);
        let mut want=ordinary.clone();
        want.push(new);
        assert_eq!(link.addrs,want);
        link.merge_dial(parse_dial_reply("ok\t\t\t\t0").unwrap());
        assert_eq!(link.addrs,ordinary);
    }

    #[test]
    fn file_route_keeps_direct_independent_of_relay_transport() {
        let primary: RelayUrl = "https://primary.test/".parse().unwrap();
        let other: RelayUrl = "https://other.test/".parse().unwrap();
        let ip: SocketAddr = "127.0.0.1:9999".parse().unwrap();
        for relay_only in [false, true] {
            for relay_tcp in [false, true] {
                let mode = net::SessionRoute { relay_only, relay_tcp };
                let mut selected = mode;
                let mut plan = DialPlan::from_node(&format!("{ip}\t{other},{primary}\t\t1")).unwrap();
                plan.restrict_file_route(std::slice::from_ref(&primary), &mut selected);
                assert_eq!(selected, mode);
                assert_eq!(plan.addrs.is_empty(), relay_only);
                assert_eq!(plan.public, !relay_only);
                assert_eq!(plan.via, if relay_only { vec![primary.clone()] } else { vec![other.clone(), primary.clone()] });
                let map = plan.policy().map_no_learn(selected.relay_tcp).unwrap();
                assert!(map.relays::<Vec<_>>().iter().all(|r| r.prefer_tcp == relay_tcp));
            }
        }
    }

    #[test]
    fn parse_and_merge_dial_reply_respects_policy_and_fallback() {
        let pub_relay = net::public_relays()[0].clone();
        let r1: RelayUrl = "https://203.0.113.10:7843/?rc-cert=aaa".parse().unwrap();
        let r2: RelayUrl = "https://203.0.113.20:7843/?rc-cert=bbb".parse().unwrap();
        let own2: RelayUrl = "https://203.0.113.30:7843/?rc-cert=ccc".parse().unwrap();
        let a_old: SocketAddr = "192.168.1.5:1111".parse().unwrap();
        let a_new: SocketAddr = "192.168.1.5:2222".parse().unwrap();
        let a_vpn: SocketAddr = "10.0.0.5:3333".parse().unwrap();

        // Reject error / malformed replies.
        assert!(parse_dial_reply("err\tbad id").is_none());
        assert!(parse_dial_reply("ok\t192.168.1.5:1111").is_none());

        // Parse 5-field reply (including trailing display name).
        let reply = format!("ok\t{a_new},{a_vpn}\t{pub_relay},{r1},{r2}\t{own2}\t1\tHostPC");
        let plan = parse_dial_reply(&reply).unwrap();
        assert_eq!(plan.addrs, vec![a_new, a_vpn]);
        assert_eq!(plan.via, vec![pub_relay.clone(), r1.clone(), r2.clone()]);
        assert_eq!(plan.own, vec![own2.clone()]);
        assert!(plan.public);

        // 1) no_public=true must NEVER re-enable public relays even when node says public=1.
        let secret = SecretKey::from_bytes(&[7; 32]);
        let peer_id = SecretKey::from_bytes(&[9; 32]).public();
        let mut link = Link {
            id: peer_id,
            secret: Some(secret.clone()), primary: Vec::new(),
            #[cfg(windows)] source: None, #[cfg(windows)] confirmed: false,
            relays: net::Relays { own: vec![], public: false, theirs: vec![r1.clone()], token: Some("proof".into()), keep: false },
            addrs: vec![a_old],
            forward: None,
            via: vec![r1.clone()],
            no_public: true,
            from_lobby: true,
        };
        link.merge_dial(plan.clone());
        assert!(!link.relays.public, "--no-public must never be re-enabled");
        assert!(link.via.iter().all(|u| net::public_index(u).is_none()));
        assert_eq!(link.addrs, vec![a_new, a_vpn, a_old], "fresh addrs come first");
        assert_eq!(link.relays.own, vec![own2.clone()]);
        assert_eq!(link.via, vec![r1.clone(), r2.clone()]);
        assert_eq!(link.relays.theirs, vec![r1.clone(), r2.clone()]);
        // Repeating the same plan is idempotent across addrs and relays.
        let snapshot_relays = link.relays.clone();
        let snapshot_addrs = link.addrs.clone();
        let snapshot_via = link.via.clone();
        link.merge_dial(plan.clone());
        assert_eq!(link.relays, snapshot_relays);
        assert_eq!(link.addrs, snapshot_addrs);
        assert_eq!(link.via, snapshot_via);

        // 2) relay_only=true excludes direct IPs & public relays and honors primary().
        let mut link_ro = Link {
            id: peer_id, secret: Some(secret), primary: Vec::new(),
            #[cfg(windows)] source: None, #[cfg(windows)] confirmed: false,
            relays: net::Relays { own: vec![], public: true, theirs: vec![r1.clone()], token: Some("proof".into()), keep: false },
            addrs: vec![a_old],
            forward: None,
            via: vec![r1.clone()],
            no_public: false,
            from_lobby: true,
        };
        link_ro.merge_dial(plan);
        let t_primary = link_ro.dial_target_with_primary(true, &[r2.clone()]);
        assert_eq!(t_primary.ip_addrs().count(), 0, "relay_only excludes direct IPs");
        let relays_primary: Vec<RelayUrl> = t_primary.relay_urls().cloned().collect();
        assert_eq!(relays_primary, vec![r2.clone()], "primary relay must be honored");

        let t_any = link_ro.dial_target_with_primary(true, &[]);
        assert_eq!(t_any.ip_addrs().count(), 0);
        assert!(t_any.relay_urls().all(|u| net::public_index(u).is_none()));

        // 3) Empty refreshed addrs during host restart keeps existing addrs as fallback.
        let before_addrs = link_ro.addrs.clone();
        let empty_addrs = parse_dial_reply(&format!("ok\t\t{r1}\t\t0")).unwrap();
        link_ro.merge_dial(empty_addrs);
        assert_eq!(link_ro.addrs, before_addrs);
        assert!(!link_ro.relays.public);
        assert!(link_ro.relays.own.is_empty(), "deleted own relay must not survive");
        assert_eq!(link_ro.via, vec![r1.clone()]);

        let public_only = parse_dial_reply(&format!("ok\t\t{pub_relay}\t\t1")).unwrap();
        link_ro.merge_dial(public_only);
        assert_eq!(link_ro.via, [pub_relay]);
        assert_eq!(link_ro.endpoint_relays(false).map().unwrap().len(), net::public_relays().len());
        assert!(link_ro.endpoint_relays(true).map().is_none());

        let lan_only = parse_dial_reply("ok\t192.168.1.5:2222\t\t\t0").unwrap();
        link_ro.merge_dial(lan_only);
        assert!(link_ro.via.is_empty() && link_ro.relays.theirs.is_empty());
        assert!(link_ro.endpoint_relays(false).map().is_none());
    }
}
