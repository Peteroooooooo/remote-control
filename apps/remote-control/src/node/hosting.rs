use super::*;

pub(super) const LINGER: Duration = Duration::from_secs(60);

#[cfg(feature = "desktop")]
/// A desktop session request: who it is (its proof), whether it may, then the session.
pub(super) async fn serve_desktop(sh: Arc<Shared>, conn: Connection, floor: crate::cc::Floor) {
    let remote = conn.remote_id();
    let streams = tokio::time::timeout(Duration::from_secs(5), conn.accept_bi()).await;
    let Ok(Ok((mut send, mut recv))) = streams else {
        return log!("desktop connection from {}: no control stream", remote.fmt_short());
    };
    let hello = match tokio::time::timeout(Duration::from_secs(5), read_msg(&mut recv)).await {
        Ok(Ok(Msg::Hello { caps, proof, quality, vdisplay })) =>
            (host::Hello { caps, quality, vdisplay, restore_vdisplays: Vec::new(), private_grant: None }, proof),
        Ok(Ok(Msg::HelloWithVdisplayMemory { caps, proof, quality, vdisplay, restore_vdisplays })) =>
            (host::Hello { caps, quality, vdisplay, restore_vdisplays, private_grant: None }, proof),
        Ok(Ok(Msg::PrivateHello { caps, proof, quality, vdisplay, grant })) if caps & proto::CAN_DETACHED_DISPLAY != 0 =>
            (host::Hello { caps, quality, vdisplay, restore_vdisplays: Vec::new(), private_grant: Some(grant) }, proof),
        _ => {
            conn.close(net::CLOSE_NOT_MET.into(), b"expected hello");
            return;
        }
    };
    let device = match ident::identify(remote, &hello.1) {
        Ok(d) => d,
        Err(e) => {
            log!("desktop connection from {}: {e:#}", remote.fmt_short());
            conn.close(net::CLOSE_NOT_MET.into(), b"bad proof");
            return;
        }
    };
    let admission = match admit_inner(&sh, device, &conn, &mut send, &Msg::Waiting.encode(), Access::Desktop).await {
        Ok(a) => a,
        Err(code) => {
            log!("refused a session from {} (close code {code})", device.fmt_short());
            conn.close(code.into(), b"refused");
            return;
        }
    };
    let name = admission.name;
    log!("desktop request from {name} ({})", device.fmt_short());
    sh.changed();
    #[cfg(linux_desktop)]
    let paired = sh.st.lock().unwrap().store.get(&device).is_some();
    #[cfg(linux_desktop)]
    let r = host::session(
        conn.clone(), send, recv, hello.0, format!("{name} ({device})"), paired, floor,
    ).await;
    #[cfg(win_mac_desktop)]
    let r = host::session(
        conn.clone(),
        send,
        recv,
        hello.0,
        sh.opts.pipe,
        sh.opts.service,
        device.to_string(),
        name.clone(),
        sh.vdisplay.clone(),
        sh.privacy.clone(),
        admission.auto_accept,
        floor,
    )
    .await;
    match r {
        Ok(()) => log!("{name} left"),
        Err(e) => log!("session with {name} ended: {e:#}"),
    }
    // Lost on the way (no close from either side): the viewer comes back
    // with the same session for a while, and is let in again without asking.
    let lost = transport_lost(conn.close_reason().as_ref());
    if lost {
        log!("the connection to {name} was lost: reserving its slot for {} s", LINGER.as_secs());
    }
    end_use(&mut sh.st.lock().unwrap(), lost);
    sh.changed();
}

/// Whether a session's connection ended without a close from either side
/// (no packets for the idle timeout, or a stateless reset after the other
/// side's endpoint went away): not the viewer leaving, nor this computer
/// ending it (【断开】, stopping, a refusal).
#[cfg(any(test, feature = "desktop"))]
pub(super) fn transport_lost(reason: Option<&iroh::endpoint::ConnectionError>) -> bool {
    use iroh::endpoint::ConnectionError;
    matches!(reason, Some(ConnectionError::TimedOut | ConnectionError::Reset))
}

/// Local loopback proxy loop for pooled CLI `exec`/`cp` streams.
pub(super) async fn term_proxy_loop(sh: Arc<Shared>, listener: tokio::net::TcpListener, token: [u8; 32]) {
    loop {
        if sh.is_stopped() {
            return;
        }
        let Ok((stream, _)) = listener.accept().await else {
            return;
        };
        let sh = sh.clone();
        tokio::spawn(async move {
            let _ = handle_term_proxy_conn(sh, stream, token).await;
        });
    }
}

/// Dials a fresh `term::ALPN` QUIC connection using this node's already-warm endpoint.
async fn dial_term_fresh(sh: &Arc<Shared>, target: EndpointId) -> Result<Connection> {
    let (addrs, relays) = {
        let st = sh.st.lock().unwrap();
        let (mut addrs, mut relays) = sh.dial_plan(&st, &target, 0);
        let live = st
            .peers
            .get(&target)
            .and_then(|p| p.conn.as_ref())
            .filter(|c| c.close_reason().is_none())
            .and_then(net::direct_addr);
        let lan = st.peers.get(&target).and_then(|p| p.lan.filter(|_| p.on_lan()).map(|(a, _)| a));
        if live.is_some() || lan.is_some() {
            addrs = net::merge_live_addrs(live, lan, &addrs);
        }
        let home = st.peers.get(&target).map(|p| p.home.clone()).filter(|h| !h.is_empty());
        let home = home.or_else(|| st.store.get(&target).map(|d| d.relays.clone())).unwrap_or_default();
        if home.iter().any(|r| net::public_index(r).is_none()) {
            relays.retain(|r| net::public_index(r).is_none());
        } else if st.settings.public_relays {
            for u in net::public_relays() {
                if !relays.iter().any(|r| rc_net::select::same_relay(r, &u)) {
                    relays.push(u);
                }
            }
        }
        if relays.is_empty() {
            relays = own_map(&st.settings.relays, &st.relay_active).unwrap_or_default();
            if st.settings.public_relays && relays.is_empty() {
                relays.extend(net::public_relays());
            }
        }
        (addrs, relays)
    };
    rc_relay::tls::learn_all(&relays);
    let ep = sh.ep();
    let outcome = net::connect_with_fallback(&ep, target, &addrs, &relays, &[], term::ALPN, Duration::from_secs(15), || None).await;
    if outcome.poisoned_addrs {
        let mut st = sh.st.lock().unwrap();
        if let Some(d) = st.store.get_mut(&target) {
            d.addrs.clear();
            let _ = st.store.save();
        }
    }
    match outcome.result {
        net::DialResult::Connected(c) => Ok(c),
        net::DialResult::Failed(e) if format!("{e:#}").contains("no application protocol") || format!("{e:#}").contains("ALPN") => {
            bail!(
                "{}",
                crate::i18n::tr(
                    "对方的 remote-control 版本太旧，没有终端功能，请对方更新",
                    "The remote peer's remote-control version is too old and lacks terminal support; ask them to update",
                )
            )
        }
        net::DialResult::Failed(e) if !format!("{e:#}").contains("timed out") => {
            bail!("{}{e:#}", crate::i18n::tr("连不上对方：", "Could not connect to peer: "))
        }
        _ => bail!(
            "{}",
            crate::i18n::tr(
                "连不上对方：没有回应（对方没开机、没联网、睡着了，或者找不到通路）",
                "Could not connect to peer: no response (device may be powered off, offline, asleep, or unreachable)",
            )
        ),
    }
}

/// Acquires a pooled `term::ALPN` connection to `target` and opens a bi-stream; if the
/// cached connection was closed (e.g. older v1 host that closes after 1 stream), redials once.
async fn open_pooled_term_stream(
    sh: &Arc<Shared>,
    target: EndpointId,
) -> Result<(Connection, iroh::endpoint::SendStream, iroh::endpoint::RecvStream)> {
    let cached = {
        let mut pool = sh.term_pool.lock().await;
        pool.get_mut(&target).and_then(|(c, last)| {
            if c.close_reason().is_none() {
                *last = Instant::now();
                Some(c.clone())
            } else {
                None
            }
        })
    };
    if let Some(conn) = cached {
        if let Ok((send, recv)) = conn.open_bi().await {
            return Ok((conn, send, recv));
        }
        let mut pool = sh.term_pool.lock().await;
        pool.remove(&target);
    }
    let conn = dial_term_fresh(sh, target).await?;
    let (send, recv) = conn.open_bi().await.context("open pooled term stream")?;
    {
        let mut pool = sh.term_pool.lock().await;
        pool.insert(target, (conn.clone(), Instant::now()));
    }
    Ok((conn, send, recv))
}

async fn handle_term_proxy_conn(sh: Arc<Shared>, stream: tokio::net::TcpStream, expected_token: [u8; 32]) -> Result<()> {
    use tokio::io::AsyncReadExt;
    let _ = stream.set_nodelay(true);
    let (mut tcp_r, mut tcp_w) = stream.into_split();
    let mut tok = [0u8; 32];
    tcp_r.read_exact(&mut tok).await?;
    if tok != expected_token {
        return Ok(());
    }
    let mut id_bytes = [0u8; 32];
    tcp_r.read_exact(&mut id_bytes).await?;
    let target = EndpointId::from_bytes(&id_bytes)?;
    let Some((term::OPEN, open_payload)) = term::read_frame_io(&mut tcp_r).await? else {
        return Ok(());
    };
    let mut open = match term::Open::decode(&open_payload) {
        Ok(o) => o,
        Err(e) => {
            let _ = term::write_frame_io(&mut tcp_w, term::ERROR, format!("{e:#}").as_bytes()).await;
            return Ok(());
        }
    };
    // Connected from this node's own device key: empty proof authenticates directly as `sh.me`.
    open.proof.clear();

    let (conn, mut q_send, mut q_recv) = match open_pooled_term_stream(&sh, target).await {
        Ok(x) => x,
        Err(e) => {
            let _ = term::write_frame_io(&mut tcp_w, term::ERROR, format!("{e:#}").as_bytes()).await;
            return Ok(());
        }
    };
    if let Err(e) = term::write_frame(&mut q_send, term::OPEN, &open.encode()).await {
        // Stale pooled connection: evict and retry once on a fresh connection.
        sh.term_pool.lock().await.remove(&target);
        match open_pooled_term_stream(&sh, target).await {
            Ok((c2, mut s2, r2)) => {
                if let Err(e2) = term::write_frame(&mut s2, term::OPEN, &open.encode()).await {
                    let _ = term::write_frame_io(&mut tcp_w, term::ERROR, format!("{e2:#}").as_bytes()).await;
                    return Ok(());
                }
                q_send = s2;
                q_recv = r2;
                let _ = c2;
            }
            Err(_) => {
                let _ = term::write_frame_io(&mut tcp_w, term::ERROR, format!("{e:#}").as_bytes()).await;
                return Ok(());
            }
        }
    }

    // Pump frames bidirectionally between local CLI TCP and remote QUIC bi-stream.
    let up = tokio::spawn(async move {
        while let Ok(Some((k, p))) = term::read_frame_io(&mut tcp_r).await {
            if term::write_frame(&mut q_send, k, &p).await.is_err() {
                break;
            }
        }
        let _ = q_send.finish();
    });
    let down = tokio::spawn(async move {
        while let Ok(Some((k, p))) = term::read_frame(&mut q_recv).await {
            if term::write_frame_io(&mut tcp_w, k, &p).await.is_err() {
                break;
            }
        }
    });
    let _ = down.await;
    up.abort();
    // Refresh last-used timestamp if still alive.
    if conn.close_reason().is_none() {
        let mut pool = sh.term_pool.lock().await;
        if let Some((_, last)) = pool.get_mut(&target) {
            *last = Instant::now();
        }
    } else {
        sh.term_pool.lock().await.remove(&target);
    }
    Ok(())
}

/// Appends one compact JSONL audit record to `agent-audit.jsonl` next to `device.key`.
fn append_agent_audit(
    key_path: &Path,
    device: EndpointId,
    name: &str,
    open: &term::Open,
    outcome: &Result<term::ServeOutcome>,
    duration_ms: u64,
) {
    use std::io::Write;
    let path = key_path.with_file_name("agent-audit.jsonl");
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let summary: String = open.text.chars().take(160).collect();
    let (exit_code, timed_out, err_str) = match outcome {
        Ok(o) => (o.exit_code, o.timed_out, None),
        Err(e) => (None, false, Some(format!("{e:#}"))),
    };
    let rec = serde_json::json!({
        "ts": ts,
        "peer_id": device.fmt_short().to_string(),
        "peer_name": name,
        "what": format!("{:?}", open.what),
        "shell": open.shell.as_str(),
        "elevated": open.is_elevated(),
        "detach": open.is_detach(),
        "cwd": open.cwd,
        "summary": summary,
        "exit_code": exit_code,
        "timed_out": timed_out,
        "error": err_str,
        "duration_ms": duration_ms,
    });
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "{rec}");
    }
}

/// A shell, command or copy (`term`): supports both single-stream v1 clients and
/// pooled multi-stream v2 clients reusing one QUIC connection.
pub(super) async fn serve_term(sh: Arc<Shared>, conn: Connection) {
    let remote = conn.remote_id();
    let Ok(Ok((mut send, mut recv))) = tokio::time::timeout(Duration::from_secs(5), conn.accept_bi()).await else {
        return log!("terminal connection from {}: no stream", remote.fmt_short());
    };
    let open = match tokio::time::timeout(Duration::from_secs(5), term::read_frame(&mut recv)).await {
        Ok(Ok(Some((term::OPEN, b)))) => term::Open::decode(&b).ok(),
        _ => None,
    };
    let Some(open) = open else {
        return conn.close(net::CLOSE_NOT_MET.into(), b"expected open");
    };
    let device = match ident::identify(remote, &open.proof) {
        Ok(d) => d,
        Err(e) => {
            log!("terminal connection from {}: {e:#}", remote.fmt_short());
            return conn.close(net::CLOSE_NOT_MET.into(), b"bad proof");
        }
    };
    let access = Access::terminal(open.what);
    let Admitted { name, auto_accept } =
        match admit_inner(&sh, device, &conn, &mut send, &term::frame(term::WAITING, &[]), access).await {
            Ok(a) => a,
            Err(code) => {
                log!("refused a terminal request from {} (close code {code})", device.fmt_short());
                return conn.close(code.into(), b"refused");
            }
        };

    // Release the hosting slot back to LINGER once each stream finishes so an
    // idle pooled CLI connection (up to 180 s) does not lock out other
    // auto-accept devices with CLOSE_BUSY.
    struct HostingUseGuard {
        sh: Arc<Shared>,
        linger: bool,
    }
    impl Drop for HostingUseGuard {
        fn drop(&mut self) {
            end_use(&mut self.sh.st.lock().unwrap(), self.linger);
            self.sh.changed();
        }
    }

    let active = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let spawn_stream = |sh: Arc<Shared>,
                        conn: Connection,
                        open: term::Open,
                        send: iroh::endpoint::SendStream,
                        recv: iroh::endpoint::RecvStream,
                        name: String,
                        active: Arc<std::sync::atomic::AtomicUsize>| {
        active.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let guard = HostingUseGuard { sh: sh.clone(), linger: open.what != term::What::Shell };
        tokio::spawn(async move {
            let _hosting_guard = guard;
            let started = Instant::now();
            let what = open.what;
            let ai_admin = sh.st.lock().unwrap().settings.ai_admin;
            log!(
                "{name} ({}): {what:?}{}",
                device.fmt_short(),
                if what == term::What::Exec { format!(" {:?}", open.text) } else { String::new() }
            );
            sh.changed();
            host::track(&conn);
            let r = term::serve(
                open.clone(), conn.clone(), send, recv, sh.opts.service, ai_admin,
                #[cfg(win_mac_desktop)]
                sh.vdisplay.clone(),
            ).await;
            #[cfg(win_mac_desktop)]
            host::untrack(&conn, &sh.privacy).await;
            #[cfg(not(win_mac_desktop))]
            host::remove(&conn);
            if let Err(e) = &r {
                log!("{what:?} for {name}: {e:#}");
            }
            append_agent_audit(&sh.opts.key, device, &name, &open, &r, started.elapsed().as_millis() as u64);
            active.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        });
    };

    // `admit_inner` already acquired the first hosting use for `open`.
    spawn_stream(sh.clone(), conn.clone(), open, send, recv, name.clone(), active.clone());

    // Keep accepting additional bi-streams on this admitted connection (pooled CLI reuse).
    // Old v1 clients close `conn` immediately after 1 stream, which terminates this loop at once.
    loop {
        let wait = if active.load(std::sync::atomic::Ordering::SeqCst) == 0 {
            Duration::from_secs(180)
        } else {
            Duration::from_secs(3600)
        };
        tokio::select! {
            _ = conn.closed() => break,
            res = tokio::time::timeout(wait, conn.accept_bi()) => {
                match res {
                    Ok(Ok((s2, mut r2))) => {
                        let open2 = match tokio::time::timeout(Duration::from_secs(5), term::read_frame(&mut r2)).await {
                            Ok(Ok(Some((term::OPEN, b)))) => term::Open::decode(&b).ok(),
                            _ => None,
                        };
                        if let Some(open2) = open2 {
                            let re_admitted = {
                                let mut st = sh.st.lock().unwrap();
                                #[cfg(target_os = "linux")]
                                if let Err(code) = linux_access(&st, &device, Access::terminal(open2.what)) {
                                    conn.close(code.into(), b"terminal no longer authorized");
                                    break;
                                }
                                hosting_over(&mut st);
                                match &st.hosting {
                                    Some(h) if h.id == device => {
                                        start_hosting(&sh, &mut st, device, &name);
                                        true
                                    }
                                    Some(h) if can_yield_idle_hosting(h.id, h.uses, device, auto_accept) => {
                                        st.hosting = None;
                                        start_hosting(&sh, &mut st, device, &name);
                                        true
                                    }
                                    None if auto_accept => {
                                        start_hosting(&sh, &mut st, device, &name);
                                        true
                                    }
                                    _ => false,
                                }
                            };
                            if !re_admitted {
                                conn.close(net::CLOSE_BUSY.into(), b"hosting ended");
                                break;
                            }
                            spawn_stream(sh.clone(), conn.clone(), open2, s2, r2, name.clone(), active.clone());
                        }
                    }
                    Ok(Err(_)) => break,
                    Err(_) => {
                        if active.load(std::sync::atomic::Ordering::SeqCst) == 0 {
                            conn.close(0u32.into(), b"idle");
                            break;
                        }
                    }
                }
            }
        }
    }
    sh.changed();
}

struct Admitted {
    name: String,
    /// True only when the peer is saved as an auto-accept ("my computer") device.
    auto_accept: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Access {
    #[cfg(feature = "desktop")]
    Desktop,
    Shell,
    Command,
}

impl Access {
    fn terminal(what: term::What) -> Self {
        if what == term::What::Shell { Self::Shell } else { Self::Command }
    }
}

// Check each request before considering an existing hosting slot or handoff.
// A paired desktop peer can only proceed to host::session, which separately
// requires an unlocked login and local approval, even for auto-accept devices.
// Pairing or desktop approval never authorizes shell, command or file access.
#[cfg(target_os = "linux")]
pub(super) fn linux_access(st: &St, device: &EndpointId, access: Access) -> Result<(), u32> {
    let saved = st.store.get(device).ok_or(net::CLOSE_NOT_MET)?;
    match access {
        #[cfg(linux_desktop)]
        Access::Desktop => Ok(()),
        Access::Command if saved.auto_accept => Ok(()),
        Access::Shell if saved.auto_accept && st.settings.lock_control => Ok(()),
        _ => Err(net::CLOSE_LOCKED),
    }
}

async fn admit_inner(
    sh: &Arc<Shared>,
    device: EndpointId,
    conn: &Connection,
    send: &mut iroh::endpoint::SendStream,
    waiting: &[u8],
    access: Access,
) -> Result<Admitted, u32> {
    #[cfg(win_mac_desktop)]
    let prompt;
    {
        #[cfg(win_mac_desktop)]
        let desktop_shown = desktop::user_desktop_shown;
        let mut st = sh.st.lock().unwrap();
        if device == sh.me {
            return Err(net::CLOSE_NOT_MET);
        }
        #[cfg(target_os = "linux")]
        linux_access(&st, &device, access)?;
        let name = sh.shown_name(&st, &device);
        let listed = st.store.get(&device).cloned();
        let auto_accept = listed.as_ref().is_some_and(|d| d.auto_accept);
        hosting_over(&mut st);
        match &st.hosting {
            Some(h) if h.id != device => {
                if !can_yield_idle_hosting(h.id, h.uses, device, auto_accept) {
                    return Err(net::CLOSE_BUSY);
                }
                #[cfg(win_mac_desktop)]
                if !(access == Access::Command && auto_accept) && !st.settings.lock_control && !desktop_shown() {
                    return Err(net::CLOSE_LOCKED);
                }
                log!(
                    "yielding idle LINGER for {} to auto-accept device {name} ({})",
                    h.name,
                    device.fmt_short()
                );
                st.hosting = None;
                start_hosting(sh, &mut st, device, &name);
                return Ok(Admitted { name, auto_accept });
            }
            // Already let in: one more window, shell or command.
            Some(_) => {
                start_hosting(sh, &mut st, device, &name);
                return Ok(Admitted { name, auto_accept });
            }
            None => {}
        }
        #[cfg(win_mac_desktop)]
        if !(access == Access::Command && auto_accept) && !st.settings.lock_control && !desktop_shown() {
            return Err(net::CLOSE_LOCKED);
        }
        if st.handoff_host.as_ref().is_some_and(|(hid, _, deadline)| *hid == device && Instant::now() < *deadline) {
            let (_, hname, _) = st.handoff_host.take().unwrap();
            let shown = if hname.is_empty() { name } else { hname };
            start_hosting(sh, &mut st, device, &shown);
            log!("resumed hosting {shown} ({}) after service handoff", device.fmt_short());
            return Ok(Admitted { name: shown, auto_accept });
        }
        if auto_accept {
            start_hosting(sh, &mut st, device, &name);
            return Ok(Admitted { name, auto_accept: true });
        }
        // Linux paired devices reach the local approval UI, not an implicit
        // grant. This branch is unreachable for a non-auto terminal.
        #[cfg(not(win_mac_desktop))]
        {
            let _ = (conn, send, waiting);
            #[cfg(linux_desktop)]
            if access == Access::Desktop && listed.is_some() {
                start_hosting(sh, &mut st, device, &name);
                return Ok(Admitted { name, auto_accept });
            }
            return Err(net::CLOSE_LOCKED);
        }
        #[cfg(win_mac_desktop)]
        {
            if !desktop_shown() {
                return Err(net::CLOSE_LOCKED);
            }
            let met = st.peers.get(&device).and_then(|p| p.met).filter(|m| match m {
                Met::Lan => sh.lan_open(&st),
                Met::Code => sh.lobby_open(&st),
            });
            // A device asking from the LAN is met on the LAN, as its hello would
            // be (`on_hi`), even if its lobby connection just went away.
            let met = met.or_else(|| {
                let on_lan = st.peers.get(&device).is_some_and(|p| p.on_lan()) || net::lan_addr(conn).is_some();
                (on_lan && st.settings.lan_visible && !st.store.is_forgotten(&device)).then(|| {
                    st.peers.entry(device).or_insert_with(Peer::new).met = Some(Met::Lan);
                    Met::Lan
                })
            });
            let kind = match (&listed, met) {
                (Some(_), _) => Kind::Trusted,
                (None, Some(m)) => Kind::New { via_code: m == Met::Code },
                (None, None) => return Err(net::CLOSE_NOT_MET),
            };
            if st.asking.is_some() {
                return Err(net::CLOSE_BUSY);
            }
            st.asking = Some(name.clone());
            let visibility = (kind == Kind::New { via_code: false }).then(|| sh.lan_visibility.subscribe());
            prompt = (kind, name, visibility);
        }
    }
    #[cfg(win_mac_desktop)]
    {
        let (kind, name, mut visibility) = prompt;
        sh.changed();
        let _ = send.write_all(waiting).await;
        log!("asking whether {name} ({}) may control this computer", device.fmt_short());
        let mut asking = consent::ask(&name, kind, ASK_WAIT);
        let answer = tokio::select! {
            a = &mut asking.rx => a.unwrap_or(Answer::Cancelled),
            _ = lan_visibility_changed(&mut visibility) => {
                asking.cancel();
                Answer::Cancelled
            }
            _ = conn.closed() => {
                asking.cancel();
                Answer::Cancelled
            }
            _ = tokio::time::sleep(ASK_WAIT + Duration::from_secs(2)) => {
                asking.cancel();
                Answer::NoAnswer
            }
        };
        log!("answer for {name}: {answer:?}");
        let mut st = sh.st.lock().unwrap();
        st.asking = None;
        match answer {
            Answer::Deny => return Err(net::CLOSE_DENIED),
            Answer::NoAnswer | Answer::Cancelled => return Err(net::CLOSE_NO_ANSWER),
            Answer::Allow => {}
            Answer::AllowAlways => {
                // As if the user had made it "my device" in the lobby.
                if let Some(d) = st.store.get_mut(&device).filter(|d| !d.auto_accept) {
                    d.auto_accept = true;
                    sh.save(&mut st);
                    log!("{name} ({}) is now allowed without asking", device.fmt_short());
                    sh.ensure(&mut st, device);
                }
            }
        }
        if conn.close_reason().is_some() || lan_consent_expired(st.settings.lan_visible, visibility.as_ref()) {
            return Err(net::CLOSE_NO_ANSWER);
        }
        if st.hosting.as_ref().is_some_and(|h| h.id != device) {
            return Err(net::CLOSE_BUSY);
        }
        let auto_accept = st.store.get(&device).is_some_and(|d| d.auto_accept);
        start_hosting(sh, &mut st, device, &name);
        Ok(Admitted { name, auto_accept })
    }
}

#[cfg(win_mac_desktop)]
pub(super) async fn lan_visibility_changed(visibility: &mut Option<watch::Receiver<bool>>) {
    if let Some(visibility) = visibility {
        let _ = visibility.changed().await;
    } else {
        std::future::pending::<()>().await;
    }
}

#[cfg(any(test, win_mac_desktop))]
pub(super) fn lan_consent_expired(visible: bool, visibility: Option<&watch::Receiver<bool>>) -> bool {
    visibility.is_some_and(|v| !visible || v.has_changed().unwrap_or(true))
}

/// Whether an incoming `remember` request (`meet::EVENT_ASK`) should pop up a
/// native desktop consent dialog instead of waiting silently for a closed lobby.
#[cfg(any(test, win_mac_desktop))]
pub(super) fn should_prompt_remember_popup(lobby_ui_visible: bool, asking_busy: bool, user_desktop: bool) -> bool {
    !lobby_ui_visible && !asking_busy && user_desktop
}

/// An idle hosting slot (`uses == 0`, only keeping `LINGER` alive after an
/// `exec`/copy or dropped session) yields immediately when another saved
/// "my computer" (`auto_accept`) connects instead of returning `CLOSE_BUSY`.
pub(super) fn can_yield_idle_hosting(host_id: EndpointId, uses: u32, incoming: EndpointId, auto_accept: bool) -> bool {
    host_id != incoming && uses == 0 && auto_accept
}

fn start_hosting(_sh: &Arc<Shared>, st: &mut St, id: EndpointId, name: &str) {
    if let Some(h) = st.hosting.as_mut().filter(|h| h.id == id) {
        h.uses += 1;
        h.idle_since = None;
        return;
    }
    #[cfg(win_mac_desktop)]
    crate::power::wake_screen();
    let cut = Arc::new(std::sync::atomic::AtomicBool::new(false));
    #[cfg(win_mac_desktop)]
    let bar = {
        let cut = cut.clone();
        let privacy = _sh.privacy.clone();
        ctlbar::show(name, move || {
            cut.store(true, std::sync::atomic::Ordering::SeqCst);
            host::close_sessions(net::CLOSE_DISCONNECTED);
            if privacy.is_active() {
                let p = privacy.clone();
                let _ = std::thread::Builder::new()
                    .name("privacy-ctlbar-disconnect".into())
                    .spawn(move || p.on_host_disconnect());
            }
        })
    };
    st.hosting = Some(Hosting {
        id, name: name.to_string(), uses: 1, idle_since: None, cut,
        #[cfg(win_mac_desktop)]
        _bar: bar,
    });
}

/// One use of the hosting ended. `linger`: it was a command or a copy, or a
/// desktop session whose connection was lost (`transport_lost`), so the
/// permission stays `LINGER` for the next one (the viewer reconnects with
/// the same session for up to 45 s). 【断开】 ends it anyway.
fn end_use(st: &mut St, linger: bool) {
    let Some(h) = st.hosting.as_mut() else { return };
    h.uses = h.uses.saturating_sub(1);
    if h.uses > 0 {
        return;
    }
    if linger && !h.cut.load(std::sync::atomic::Ordering::SeqCst) {
        h.idle_since = Some(Instant::now());
    } else {
        st.hosting = None;
    }
}

/// Clears a hosting nothing uses any more (`LINGER` over, or 【断开】).
pub(super) fn hosting_over(st: &mut St) -> bool {
    let over = st.hosting.as_ref().is_some_and(|h| {
        h.uses == 0 && (h.cut.load(std::sync::atomic::Ordering::SeqCst) || h.idle_since.is_none_or(|t| t.elapsed() > LINGER))
    });
    if over {
        st.hosting = None;
    }
    over
}
