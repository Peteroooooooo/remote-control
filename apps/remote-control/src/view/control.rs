use super::*;
use super::connection::watch_public_pause;
use super::stats::hint_text;
pub(super) use rc_viewer::control::{encode_next_chunk, encode_stamped_batch};

/// Whether the display a window was pinned to is still one of the host's.
fn still_there(list: &[crate::proto::MonitorDesc], pinned: &str) -> bool {
    list.iter().any(|m| m.id == pinned)
}

// Monitors may arrive before this attempt is selected as the control writer.
pub(super) struct DpiRestore {
    device: Option<String>,
    seen: HashSet<String>,
    early: Option<Vec<MonitorDesc>>,
}

impl DpiRestore {
    fn unseen_reports<'a>(&mut self, list: &'a [MonitorDesc]) -> Vec<&'a MonitorDesc> {
        if self.device.is_none() { return Vec::new(); }
        if let Some(early) = &mut self.early {
            list.clone_into(early);
            return Vec::new();
        }
        let mut batch_seen = HashSet::new();
        list.iter()
            .filter(|m| {
                m.dpi_percent != 0
                    && !m.id.is_empty()
                    && !self.seen.contains(&m.id)
                    && batch_seen.insert(m.id.as_str())
            })
            .collect()
    }

    fn observe_with(
        &mut self,
        list: &[MonitorDesc],
        ctrl: &CtrlTx,
        load_pref: impl FnOnce(&str) -> Result<crate::quality::VdisplayPref, ()>,
    ) {
        let new = self.unseen_reports(list);
        if new.is_empty() { return; }
        // Another window can change or clear a preference before this screen appears.
        let Ok(pref) = load_pref(self.device.as_deref().unwrap()) else {
            return;
        };
        for m in new {
            self.seen.insert(m.id.clone());
            if pref.remember_monitor_dpi
                && let Some(&dpi) = pref.monitor_dpi.get(&m.id)
                && dpi != m.dpi_percent
                && window::supports_dpi(m, dpi)
            {
                let _ = ctrl.send(Msg::SetMonitorDpi { monitor_id: m.id.clone(), dpi_percent: dpi });
            }
        }
    }

    fn observe(&mut self, list: &[MonitorDesc], ctrl: &CtrlTx) {
        self.observe_with(list, ctrl, crate::quality::vdisp_pref_or_last_good);
    }

    pub(super) fn connected(&mut self, ctrl: &CtrlTx) {
        if let Some(early) = self.early.take() { self.observe(&early, ctrl); }
    }
}

/// When a connection's one auto-unlock try is due: the decision part of [`AutoUnlock`].
///
/// The try is only for a Mac that is locked when the connection starts. Once
/// the host is seen unlocked after connecting, a later lock is the user's own.
#[derive(Debug, Default)]
struct UnlockArm {
    /// The host's lock state as last reported on this connection (`None`: not yet).
    locked: Option<bool>,
    /// This connection's control stream is installed in the writer.
    connected: bool,
    /// The try was made, or the host was seen unlocked after connecting.
    spent: bool,
}

impl UnlockArm {
    /// `HINT_LOCKED` (`true`), or `HINT_NONE`: the picture is back (`false`).
    fn hint(&mut self, locked: bool) {
        self.locked = Some(locked);
    }

    /// A real picture's `Info` before any hint: the host was not locked when it
    /// started. A Mac locked at connect sends a placeholder `Info` (no encoder)
    /// with `HINT_LOCKED` right behind it, which may come after `on_connected`.
    fn picture(&mut self) {
        self.locked.get_or_insert(false);
    }

    /// Whether to try now; `ready`: the host can be unlocked from here.
    fn due(&mut self, ready: bool) -> bool {
        if self.spent || !self.connected {
            return false;
        }
        match self.locked {
            Some(false) => {
                self.spent = true;
                false
            }
            Some(true) if ready => {
                self.spent = true;
                true
            }
            _ => false,
        }
    }
}

/// Per-connection Mac auto-unlock: at most one try per connect/reconnect, to
/// prevent login-lockout loops, and only for a Mac locked at connect.
///
/// `Msg::Info` and `Msg::Hint` may arrive before this connection attempt is
/// selected as the active control writer, so the try waits for `on_connected`
/// just like `DpiRestore`. The saved password is read on a blocking thread,
/// never under `SESSION_STATE_LOCK` (which the control reader holds here).
pub(super) struct AutoUnlock {
    device: Option<String>,
    epoch: u64,
    sh: Arc<Shared>,
    rt: tokio::runtime::Handle,
    arm: UnlockArm,
}

impl AutoUnlock {
    fn new(device: Option<String>, epoch: u64, sh: Arc<Shared>, rt: tokio::runtime::Handle) -> Self {
        Self { device, epoch, sh, rt, arm: UnlockArm::default() }
    }

    /// This connection's control stream is installed in the writer: a message
    /// queued from now on goes out on it.
    pub(super) fn on_connected(&mut self) {
        self.arm.connected = true;
        self.poll();
    }

    /// `Msg::Info`: `picture` unless it is a Mac's placeholder (no encoder). It
    /// also tells `can_unlock`, which a `HINT_LOCKED` may have come before.
    fn on_info(&mut self, picture: bool) {
        if picture {
            self.arm.picture();
        }
        self.poll();
    }

    /// `HINT_LOCKED` (`true`) or `HINT_NONE` (`false`).
    fn on_lock_hint(&mut self, locked: bool) {
        self.arm.hint(locked);
        self.poll();
    }

    fn poll(&mut self) {
        let Some(peer_id) = &self.device else { return };
        if !self.arm.due(crate::quality::host_mac() && crate::quality::can_unlock()) {
            return;
        }
        let (epoch, peer_id, sh) = (self.epoch, peer_id.clone(), self.sh.clone());
        // Keychain/DPAPI can block (or prompt), so it is read off this thread.
        self.rt.spawn_blocking(move || send_saved_password(epoch, &peer_id, &sh));
    }
}

/// Maps a `Msg::Hint` code to a lock-state update: `Some(true)` for locked,
/// `Some(false)` for clear (`0`), and `None` for unrelated hints (no display,
/// no permission, etc.) that do not tell whether the host is locked.
fn lock_hint(what: u8) -> Option<bool> {
    match what {
        crate::proto::HINT_LOCKED => Some(true),
        0 => Some(false),
        _ => None,
    }
}

/// The auto-unlock try, on a blocking thread outside `SESSION_STATE_LOCK`: reads
/// the preference and the saved password, then queues the password only if the
/// connection of `epoch` is still current and the Mac still locked. A password
/// not sent is wiped when dropped (`Zeroizing`, or `StampedMsg` once queued).
fn send_saved_password(epoch: u64, peer_id: &str, sh: &Shared) {
    let saved = if crate::quality::auto_unlock() {
        crate::vault::get_password(peer_id)
    } else {
        Ok(None)
    };
    if let Err(e) = &saved {
        log!("mac auto-unlock: failed to read saved password: {e:#}");
    }
    let still_enabled = crate::quality::auto_unlock();
    let current = crate::view::with_session_epoch(epoch, || {
        if !still_enabled
            || crate::quality::is_auto_unlock_session_disabled(peer_id)
            || sh.quit.load(Ordering::Acquire)
            || window::is_closed()
            || !host_locked()
            || !crate::quality::host_mac()
            || !crate::quality::can_unlock()
        {
            return;
        }
        match saved {
            Ok(Some(mut password)) => {
                // Never log plaintext password or its length.
                log!("mac auto-unlock: sending saved unlock password");
                crate::quality::set_unlock_status_text(Some(
                    tr("正在自动解锁 Mac…", "Unlocking Mac automatically…").into(),
                ));
                // Moved, not copied: `StampedMsg` wipes it once written or dropped.
                let password = std::mem::take(&mut *password);
                if sh.ctrl.send(Msg::UnlockMac { password }).is_err() {
                    crate::quality::set_unlock_status_text(None);
                }
            }
            Ok(None) => {}
            Err(_) => crate::quality::set_unlock_status_text(Some(
                tr(
                    "无法读取保存的 Mac 锁屏密码，请在 Mac 上解锁",
                    "Could not read the saved Mac password; unlock it on the Mac",
                )
                .into(),
            )),
        }
    });
    if current.is_none() {
        log!("mac auto-unlock: the session changed meanwhile; nothing sent");
    }
}

pub(super) fn handle_unlock_result(peer_id: Option<&str>, status: u8, retry_after_secs: u16) {
    use crate::proto::{
        UNLOCK_ALREADY_UNLOCKED, UNLOCK_FAILED, UNLOCK_NO_PERMISSION, UNLOCK_NOT_ALLOWED,
        UNLOCK_OK, UNLOCK_RATE_LIMITED, UNLOCK_UNSUPPORTED_CHAR,
    };
    match status {
        UNLOCK_OK => {
            crate::quality::set_unlock_status_text(Some(
                tr("Mac 解锁已提交，等待画面恢复…", "Mac unlock submitted, waiting for display…").into(),
            ));
        }
        UNLOCK_ALREADY_UNLOCKED => {
            crate::quality::set_unlock_status_text(None);
        }
        UNLOCK_FAILED => {
            let saved = if let Some(id) = peer_id {
                crate::quality::disable_auto_unlock_for_session(id);
                crate::quality::set_auto_unlock_for(id, false)
            } else {
                true
            };
            let msg = if saved {
                tr(
                    "Mac 自动解锁失败（密码可能不正确或被系统拦截），已关闭自动解锁，请重新核对密码",
                    "Auto-unlock failed (wrong password or blocked by macOS). Auto-unlock disabled; please check the saved password.",
                )
            } else {
                tr(
                    "Mac 自动解锁失败（密码可能不正确或被系统拦截），本次会话已停用自动解锁（保存设置失败）",
                    "Auto-unlock failed (wrong password or blocked by macOS). Auto-unlock disabled for this session (failed to save setting).",
                )
            };
            crate::quality::set_unlock_status_text(Some(msg.into()));
        }
        UNLOCK_NO_PERMISSION => {
            crate::quality::set_unlock_status_text(Some(
                tr(
                    "Mac 未授予辅助功能权限，无法远程解锁",
                    "Remote Mac lacks Accessibility permission to unlock remotely",
                )
                .into(),
            ));
        }
        UNLOCK_NOT_ALLOWED => {
            crate::quality::set_unlock_status_text(Some(
                tr(
                    "对方 Mac 未开启锁屏控制或不在「我的设备」中",
                    "Remote Mac does not allow lock-screen control or is not in My Devices",
                )
                .into(),
            ));
        }
        UNLOCK_RATE_LIMITED => {
            let msg = if is_en() {
                format!("Mac unlock is rate limited; try again in {retry_after_secs}s")
            } else {
                format!("Mac 解锁过于频繁，请 {retry_after_secs} 秒后再试")
            };
            crate::quality::set_unlock_status_text(Some(msg));
        }
        UNLOCK_UNSUPPORTED_CHAR => {
            crate::quality::set_unlock_status_text(Some(
                tr(
                    "Mac 远程解锁仅支持 ASCII 密码，请重新设置",
                    "Mac remote unlock only supports ASCII passwords; please update it",
                )
                .into(),
            ));
        }
        _ => {
            crate::quality::set_unlock_status_text(Some(
                tr("Mac 解锁失败", "Mac unlock failed").into(),
            ));
        }
    }
}

pub(super) fn spawn_ctrl_read(
    rt: &tokio::runtime::Handle,
    sh: Arc<Shared>,
    mut recv: RecvStream,
    clip: Option<Arc<ClipSync>>,
    info_tx: mpsc::UnboundedSender<(u32, u32, String)>,
    pause_route: Option<(Endpoint, Connection)>,
    input: bool,
    epoch: u64,
) -> (AbortHandle, Arc<AtomicBool>, Arc<Mutex<DpiRestore>>, Arc<Mutex<AutoUnlock>>) {
    let device = input.then(crate::quality::current_device_id).flatten();
    let unlock_device = (!window::detached()).then(|| device.clone()).flatten();
    let dpi = Arc::new(Mutex::new(DpiRestore { device, seen: HashSet::new(), early: Some(Vec::new()) }));
    let reader_dpi = dpi.clone();
    let auto_unlock = Arc::new(Mutex::new(AutoUnlock::new(unlock_device, epoch, sh.clone(), rt.clone())));
    let reader_unlock = auto_unlock.clone();
    // The ack must belong to this exact reader, never a failed/replaced attempt.
    let lock_keys = Arc::new(AtomicBool::new(false));
    let ack = lock_keys.clone();
    let mouse_stream = window::game_mouse::begin_hint_stream();
    let reader = sh.paused.begin_reader();
    let notify_pause = pause_route.map(|(ep, conn)| {
        let (tx, rx) = tokio::sync::watch::channel((false, 0));
        rt.spawn(watch_public_pause(ep, conn, rx));
        tx
    });
    let task = rt.spawn(async move {
        let mut missing_pin = None;
        while let Ok(m) = read_msg(&mut recv).await {
            let applied = crate::view::with_session_epoch(epoch, || {
                *sh.last_heard.lock().unwrap() = Instant::now();
                // A reopened capture can have the same size on another desktop.
                // Only visible host-local positions are moves; hiding the overlay
                // in response to our own input must not defeat click deduplication.
                #[cfg(windows)]
                if matches!(m, Msg::Info { .. } | Msg::Desktop { .. } | Msg::CursorPos { visible: true, .. }) {
                    window::invalidate_absolute_position();
                }
                match m {
                    Msg::LockKeysReady => ack.store(true, Ordering::Release),
                    Msg::Info { width, height, encoder, streaming: s } => {
                        HOST_POPOUTS.store(s.detached_display_supported, Ordering::Release);
                        HOST_PRIVATE_SWITCH.store(s.private_primary_switch, Ordering::Release);
                        log!(
                            "host streams {width}x{height} at up to {} fps and {:.1} Mbps, {}",
                            s.fps,
                            s.max_kbps as f64 / 1000.0,
                            if s.yuv444 { "4:4:4" } else if s.can444 { "4:2:0 (4:4:4 on offer)" } else { "4:2:0" }
                        );
                        crate::quality::set_streaming((width as u32, height as u32), s);
                        crate::quality::set_can_unlock(s.can_unlock);
                        // Before `info_tx`: `on_connected` must find what this `Info` told.
                        reader_unlock.lock().unwrap().on_info(!encoder.is_empty());
                        let _ = info_tx.send((width as u32, height as u32, encoder));
                    }
                    Msg::Stats(s) => *sh.host.lock().unwrap() = Some(s),
                    Msg::Waiting => {
                        sh.waiting.store(true, Ordering::SeqCst);
                        log!("the host asks its user");
                        status("waiting");
                    }
                    Msg::Paused { on } => {
                        if let Some(tx) = &notify_pause {
                            tx.send_if_modified(|(old, n)| {
                                if *old == on { return false; }
                                *old = on;
                                if on { *n = n.wrapping_add(1); }
                                true
                            });
                        }
                        sh.paused.set(reader, on, |line| {
                            log!("picture {}", if on { "paused by the host: only a public relay between us" } else { "goes on" });
                            status(line);
                        });
                    }
                    Msg::Hint { what } if what == crate::proto::HINT_NO_SAS => {
                        log!("the host could not press Ctrl+Alt+Del (no service there)");
                        *sh.no_sas.lock().unwrap() = Some(Instant::now());
                        crate::quality::set_unlock_status_text(None);
                    }
                    Msg::Hint { what } => {
                        log!("host hint: {}", hint_text(what).map_or_else(|| "picture back".into(), |t| t.0));
                        sh.hint.store(what, Ordering::SeqCst);
                        set_host_locked(what == crate::proto::HINT_LOCKED);
                        window::set_no_display(what == crate::proto::HINT_NO_DISPLAY);
                        if what != crate::proto::HINT_LOCKED {
                            crate::quality::set_unlock_status_text(None);
                        }
                        // Other hints (no display, no permission...) hide whether it is locked.
                        if let Some(locked) = lock_hint(what) {
                            reader_unlock.lock().unwrap().on_lock_hint(locked);
                        }
                    }
                    Msg::UnlockMacResult { status, retry_after_secs } => {
                        if sh.quit.load(Ordering::Acquire)
                            || sh.reconnecting.load(Ordering::Acquire)
                            || !host_locked()
                            || !crate::quality::host_mac()
                            || !crate::quality::can_unlock()
                        {
                            log!("mac unlock result ignored (stale session state): status={status}");
                            return;
                        }
                        log!("mac unlock result: status={status} retry_after_secs={retry_after_secs}");
                        handle_unlock_result(
                            crate::quality::current_device_id().as_deref(),
                            status,
                            retry_after_secs,
                        );
                    }
                    Msg::Pong { t_us } => {
                        sh.input_rtt.lock().unwrap().push(now_us().saturating_sub(t_us) as f64 / 1000.0)
                    }
                    Msg::ProbeReply { x, y } => sh.probe.lock().unwrap().push((x, y)),
                    Msg::Desktop { name } => log!("host desktop: {name}"),
                    Msg::Monitors { list, current } => {
                        // Legacy hosts can still send a transitional roster. Ignore it
                        // before changing the menu, saving preferences, or closing a pop-out.
                        // A Mac's privacy screen covers its real displays, so its list stays real.
                        if !crate::monitors::roster_allowed(window::privacy_screen() && !crate::quality::host_mac(), &list) { return; }
                        let names: Vec<String> = list
                            .iter()
                            .map(|m| format!("{} {}x{} at ({}, {})", m.name, m.width, m.height, m.x, m.y))
                            .collect();
                        log!("host displays: {} (streaming {})", names.join("; "), current as u32 + 1);
                        match window::pinned_display() {
                            Some(pin) if !still_there(&list, &pin) => {
                                #[cfg(windows)]
                                window::invalidate_absolute_position();
                                // Only the host can distinguish a temporary topology change from deletion.
                                if missing_pin.is_none() && POPOUT_PICTURE_EPOCH.load(Ordering::Acquire) & 1 == 0 {
                                    popout_picture_wait(true);
                                    missing_pin = Some(POPOUT_PICTURE_EPOCH.load(Ordering::Acquire));
                                }
                                log!("display {pin} is unavailable; waiting for the host to rebind or close");
                                toolbar::update(toolbar::Tone::Fair,
                                    tr("窗口已暂停，等待此屏可用", "Window paused until this display is available").into(), vec![], true);
                            }
                            pin => {
                                if pin.as_deref().is_some_and(|id| list.get(current as usize).is_some_and(|m| m.id == id))
                                    && !sh.reconnecting.load(Ordering::Acquire)
                                    && missing_pin.take() == Some(POPOUT_PICTURE_EPOCH.load(Ordering::Acquire))
                                {
                                    #[cfg(windows)]
                                    window::invalidate_absolute_position();
                                    popout_picture_wait(false);
                                }
                                reader_dpi.lock().unwrap().observe(&list, &sh.ctrl);
                                window::set_monitors(current as usize, &list);
                            }
                        }
                        publish_popout_scope(false);
                    }
                    m @ (Msg::CursorShape { .. } | Msg::CursorUse { .. } | Msg::CursorHidden) => window::remote_cursor(m),
                    Msg::CursorPos { visible, x, y } => {
                        window::set_host_cursor(if visible { Some((x, y)) } else { None });
                    }
                    Msg::RelativeMouse { active } => {
                        window::game_mouse::remote_hint(mouse_stream, active);
                    }
                    Msg::VirtualDisplayDriverStatus { status, error } => {
                        window::set_vdriver_status(status, error);
                    }
                    Msg::GamepadRumble { slot, large_motor, small_motor } => {
                        if let Some(gp) = sh.gamepad.lock().unwrap().as_ref() {
                            gp.rumble(slot, large_motor, small_motor);
                        }
                    }
                    Msg::GamepadDriverStatus { status, error } => {
                        sh.gamepad_ready.store(true, Ordering::Release);
                        match status {
                            crate::proto::GDRIVER_NOT_INSTALLED => {
                                log!("gamepad: host ViGEmBus driver not installed ({error})");
                            }
                            crate::proto::GDRIVER_INSTALLING => {
                                log!("gamepad: host is installing ViGEmBus driver");
                            }
                            crate::proto::GDRIVER_INSTALLED => {
                                log!("gamepad: host ViGEmBus driver installed and ready");
                            }
                            crate::proto::GDRIVER_FAILED => {
                                log!("gamepad: host ViGEmBus driver install failed: {error}");
                            }
                            other => {
                                log!("gamepad: host driver status {other}: {error}");
                            }
                        }
                    }
                    Msg::VirtualDisplayError { message } => {
                        log!("virtual display error: {message}");
                        window::set_vdisplay_error(message);
                    }
                    Msg::VdisplayMemory(event) if !window::detached() => {
                        window::on_vdisplay_memory(event);
                    }
                    Msg::PrivatePopout { grant, primary } if !window::detached() && window::privacy_screen() => {
                        *PARENT_GRANT.lock().unwrap() = Some((grant, primary));
                        publish_popout_scope(true);
                        toolbar::refresh();
                    }
                    Msg::PrivacyScreenState { on, error, allowed } => {
                        if !on { clear_private_popout(); }
                        if !error.is_empty() {
                            log!("privacy screen error: {error}");
                        } else {
                            log!("privacy screen: {} (allowed={allowed})", if on { "on" } else { "off" });
                        }
                        window::set_privacy_screen(on, error, allowed);
                        publish_popout_scope(true);
                        if allowed && !window::detached()
                            && let Some(lock_on_disconnect) = crate::quality::lock_on_disconnect_or_last_good()
                        {
                            let _ = sh.ctrl.send(Msg::SetLockOnDisconnect { on: lock_on_disconnect });
                        }
                    }
                    Msg::ClipOffer { seq, .. } => {
                        if let Some(c) = &clip {
                            c.on_offer(seq);
                        }
                    }
                    Msg::HostAudioState { volume, muted } if !window::detached() => {
                        crate::audio::config::on_host_audio_state(volume, muted);
                    }
                    Msg::Windows { list } => {
                        window::set_remote_windows(list);
                    }
                    _ => {}
                }
            });
            if applied.is_none() {
                break;
            }
        }
    })
    .abort_handle();
    (task, lock_keys, dpi, auto_unlock)
}

pub(super) fn spawn_watchdog(
    rt: &tokio::runtime::Handle, sh: Arc<Shared>, conn: Connection, mut first: rc_viewer::session::FirstVideo,
) -> AbortHandle {
    rt.spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_millis(250));
        loop {
            tick.tick().await;
            if conn.close_reason().is_some() || sh.quit.load(Ordering::Relaxed) { break; }
            let quiet = sh.last_heard.lock().unwrap().elapsed();
            if quiet >= HOST_SILENT {
                log!("nothing from the host for {:.1} s: closing", quiet.as_secs_f64());
                sh.silent.store(true, Ordering::SeqCst);
                conn.close(0u32.into(), b"host silent");
                break;
            }
            let now = tokio::time::Instant::now();
            // This watchdog starts only after admission; Waiting can precede a late Info.
            let paused = sh.paused.load(Ordering::SeqCst) || POPOUT_PICTURE_EPOCH.load(Ordering::Acquire) & 1 != 0;
            if first.deadline(paused, sh.hint.load(Ordering::SeqCst), now).is_some_and(|due| now >= due) {
                let why = tr("已连接，但 18 秒内未收到完整视频帧", "Connected, but no complete video frame arrived in 18s");
                conn.close(0u32.into(), b"no first video frame");
                status(&format!("closed\t{why}"));
                crate::toolbar::closed(why);
                tokio::time::sleep(CLOSED_NOTICE).await;
                window::close();
                break;
            }
        }
    })
    .abort_handle()
}

/// The host answers the pings every 200 ms; this long without a word, it is
/// gone. Home WiFi stalls for up to about 1 s (phase 0, P1-1), so 6 s is
/// several stalls back to back. QUIC's idle timeout is longer
/// (`net::IDLE_TIMEOUT`) and comes later still for a killed host: noq restarts
/// the idle timer when a packet goes out on a path that heard something since
/// its last send, and iroh keeps trying paths.
const HOST_SILENT: Duration = Duration::from_secs(6);

/// Coalesces consecutive `Msg::MouseMove` entries in a queued control batch to
/// the latest pointer coordinate (and its enqueue timestamp) while preserving
/// strict ordering around clicks, keys, wheels, and every other control message.
pub(super) fn coalesce_ctrl(batch: &mut Vec<StampedMsg>) {
    if batch.len() <= 1 {
        return;
    }
    let mut write = 0usize;
    for read in 0..batch.len() {
        let is_move = matches!(batch[read].msg, Msg::MouseMove { .. });
        if is_move && write > 0 && matches!(batch[write - 1].msg, Msg::MouseMove { .. }) {
            batch.swap(write - 1, read);
        } else {
            if write != read {
                batch.swap(write, read);
            }
            write += 1;
        }
    }
    batch.truncate(write);
}

/// Drains `ctrl_rx` on stream reconnect, dropping any stale queued input events
/// while keeping non-input control messages in order.
pub(super) fn drain_stale_inputs_for_reconnect(
    ctrl_rx: &mut mpsc::UnboundedReceiver<StampedMsg>,
    kept: &mut Vec<StampedMsg>,
) {
    use zeroize::Zeroize;
    kept.clear();
    while let Ok(mut item) = ctrl_rx.try_recv() {
        if let Msg::UnlockMac { password } = &mut item.msg {
            password.zeroize();
            continue;
        }
        if matches!(item.msg, Msg::WakeDisplay | Msg::SetPrivacyScreen { .. }) {
            continue;
        }
        if item.tick_ms.is_none() && !is_input_msg(&item.msg) {
            kept.push(item);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode_wire(mut buf: &[u8]) -> Vec<Msg> {
        let mut out = Vec::new();
        while !buf.is_empty() {
            let len = u32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
            out.push(Msg::decode(&buf[4..4 + len]).unwrap());
            buf = &buf[4 + len..];
        }
        out
    }

    #[test]
    fn monitor_dpi_applies_once_after_writer_selection_and_on_hotplug() {
        let mut restore = DpiRestore { device: Some("host".into()), seen: HashSet::new(), early: Some(Vec::new()) };
        let mon = |id: &str, dpi| MonitorDesc {
            id: id.into(), dpi_percent: dpi, dpi_min_percent: 100, dpi_max_percent: 300, ..Default::default()
        };
        let (tx, mut rx) = mpsc::unbounded_channel();
        let ctrl = CtrlTx::new(tx, Instant::now());
        let pref = || Ok(crate::quality::VdisplayPref {
            remember_monitor_dpi: true,
            monitor_dpi: std::collections::BTreeMap::from([("a".into(), 200), ("b".into(), 175)]),
            ..Default::default()
        });
        assert!(restore.unseen_reports(&[mon("a", 150)]).is_empty());
        let early = restore.early.take().unwrap();
        restore.observe_with(&early, &ctrl, |_| pref());
        assert_eq!(rx.try_recv().unwrap().msg, Msg::SetMonitorDpi { monitor_id: "a".into(), dpi_percent: 200 });
        assert!(rx.try_recv().is_err());

        restore.observe_with(&[mon("a", 125), mon("b", 0)], &ctrl, |_| pref());
        assert!(rx.try_recv().is_err());

        restore.observe_with(&[mon("a", 150), mon("b", 100)], &ctrl, |_| pref());
        assert_eq!(rx.try_recv().unwrap().msg, Msg::SetMonitorDpi { monitor_id: "b".into(), dpi_percent: 175 });
        assert!(rx.try_recv().is_err());

        restore.device = None;
        assert!(restore.unseen_reports(&[mon("c", 100)]).is_empty());
    }

    #[test]
    fn dpi_restore_read_error_does_not_mark_monitors_seen() {
        let mut restore = DpiRestore { device: Some("host".into()), seen: HashSet::new(), early: None };
        let mon = MonitorDesc {
            id: "a".into(), dpi_percent: 150, dpi_min_percent: 100, dpi_max_percent: 300, ..Default::default()
        };
        let (tx, mut rx) = mpsc::unbounded_channel();
        let ctrl = CtrlTx::new(tx, Instant::now());

        // Transient disk read error must neither send DPI nor mark monitor as seen.
        restore.observe_with(std::slice::from_ref(&mon), &ctrl, |_| Err(()));
        assert!(restore.seen.is_empty());
        assert!(rx.try_recv().is_err());

        // Subsequent successful read restores DPI and marks monitor as seen.
        let pref = crate::quality::VdisplayPref {
            remember_monitor_dpi: true,
            monitor_dpi: std::collections::BTreeMap::from([("a".into(), 200)]),
            ..Default::default()
        };
        restore.observe_with(std::slice::from_ref(&mon), &ctrl, |_| Ok(pref.clone()));
        assert!(restore.seen.contains("a"));
        assert_eq!(rx.try_recv().unwrap().msg, Msg::SetMonitorDpi { monitor_id: "a".into(), dpi_percent: 200 });

        // Once seen, repeated reports do not resend DPI.
        restore.observe_with(std::slice::from_ref(&mon), &ctrl, |_| Ok(pref));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn auto_unlock_tries_once_and_only_for_a_mac_locked_at_connect() {
        let connected = |arm: &mut UnlockArm| arm.connected = true;

        // Placeholder `Info`, then `HINT_LOCKED` read before the writer took the stream.
        let mut arm = UnlockArm::default();
        arm.hint(true);
        assert!(!arm.due(true), "not before this connection is the writer");
        connected(&mut arm);
        assert!(arm.due(true));
        assert!(!arm.due(true), "one try only");
        arm.hint(false);
        arm.hint(true);
        assert!(!arm.due(true), "a later lock is the user's own");

        // `on_connected` between the placeholder `Info` and its `HINT_LOCKED`.
        let mut arm = UnlockArm::default();
        connected(&mut arm);
        assert!(!arm.due(true));
        arm.hint(true);
        assert!(arm.due(true));

        // Unlocked at connect (a real picture), locked by hand later.
        let mut arm = UnlockArm::default();
        arm.picture();
        connected(&mut arm);
        assert!(!arm.due(true));
        arm.hint(true);
        assert!(!arm.due(true));

        // Locked again before connecting still counts as locked at connect; a
        // picture does not override a lock hint.
        let mut arm = UnlockArm::default();
        arm.picture();
        arm.hint(true);
        arm.picture();
        connected(&mut arm);
        assert!(arm.due(true));

        // Unlocked on the Mac before connecting.
        let mut arm = UnlockArm::default();
        arm.hint(true);
        arm.hint(false);
        connected(&mut arm);
        assert!(!arm.due(true));
        arm.hint(true);
        assert!(!arm.due(true));

        // Not ready (no `can_unlock` yet) keeps the try for when it is.
        let mut arm = UnlockArm::default();
        arm.hint(true);
        connected(&mut arm);
        assert!(!arm.due(false));
        assert!(arm.due(true));
    }

    #[test]
    fn lock_hint_ignores_non_lock_hints() {
        assert_eq!(lock_hint(crate::proto::HINT_LOCKED), Some(true));
        assert_eq!(lock_hint(0), Some(false));
        assert_eq!(lock_hint(crate::proto::HINT_NO_DISPLAY), None);
        assert_eq!(lock_hint(crate::proto::HINT_MAC_PERMISSION), None);
        assert_eq!(lock_hint(crate::proto::HINT_NO_SAS), None);
    }

    #[test]
    fn a_pinned_window_closes_only_when_its_display_is_gone() {
        let mon = |id: &str| crate::proto::MonitorDesc {
            name: id.into(),
            id: id.into(),
            width: 1920,
            height: 1080,
            hz: 60,
            is_virtual: true,
            slot: 1,
            ..Default::default()
        };
        assert!(still_there(&[mon("\\.\\DISPLAY1"), mon("virt-1")], "virt-1"));
        assert!(!still_there(&[mon("\\.\\DISPLAY1")], "virt-1"));
        assert!(!still_there(&[], "virt-1"));
    }

    #[test]
    fn coalesce_ctrl_merges_adjacent_mouse_moves_and_keeps_latest_tick() {
        let mut batch = vec![
            StampedMsg { msg: Msg::MouseMove { x: 10, y: 10 }, tick_ms: Some(100) },
            StampedMsg { msg: Msg::MouseMove { x: 20, y: 20 }, tick_ms: Some(105) },
            StampedMsg { msg: Msg::MouseMove { x: 30, y: 30 }, tick_ms: Some(112) },
            StampedMsg { msg: Msg::MouseButton { button: 0, down: true }, tick_ms: Some(115) },
            StampedMsg { msg: Msg::MouseMove { x: 40, y: 40 }, tick_ms: Some(200) },
            StampedMsg { msg: Msg::MouseMove { x: 50, y: 50 }, tick_ms: Some(240) },
            StampedMsg { msg: Msg::MouseButton { button: 0, down: false }, tick_ms: Some(245) },
            StampedMsg { msg: Msg::MouseMove { x: 60, y: 60 }, tick_ms: Some(300) },
        ];
        coalesce_ctrl(&mut batch);
        assert_eq!(batch.len(), 5);
        assert!(matches!(batch[0].msg, Msg::MouseMove { x: 30, y: 30 }));
        assert_eq!(batch[0].tick_ms, Some(112));
        assert!(matches!(batch[1].msg, Msg::MouseButton { button: 0, down: true }));
        assert_eq!(batch[1].tick_ms, Some(115));
        assert!(matches!(batch[2].msg, Msg::MouseMove { x: 50, y: 50 }));
        assert_eq!(batch[2].tick_ms, Some(240));
        assert!(matches!(batch[3].msg, Msg::MouseButton { button: 0, down: false }));
        assert_eq!(batch[3].tick_ms, Some(245));
        assert!(matches!(batch[4].msg, Msg::MouseMove { x: 60, y: 60 }));
        assert_eq!(batch[4].tick_ms, Some(300));
    }

    #[test]
    fn stamped_mouse_frames_match_wire_golden_and_owned_encoding() {
        for (ms, x, y) in [(0, 0, u16::MAX), (u32::MAX, u16::MAX, 0), (0x1020_3040, 0x1234, 0xabcd)] {
            let mut wire = vec![0xfe, 0xed]; // Existing bytes must not be overwritten by a length prefix.
            encode_stamped_batch(&mut wire, [
                StampedMsg { msg: Msg::MouseMove { x, y }, tick_ms: Some(ms) },
                StampedMsg { msg: Msg::MouseButton { button: 1, down: false }, tick_ms: Some(ms) },
            ]);
            let [a, b, c, d] = ms.to_be_bytes();
            let [e, f] = x.to_be_bytes();
            let [g, h] = y.to_be_bytes();
            assert_eq!(wire, [0xfe, 0xed, 0, 0, 0, 5, 18, a, b, c, d,
                              0, 0, 0, 5, 2, e, f, g, h, 0, 0, 0, 3, 3, 1, 0]);
            let mut owned = vec![0xfe, 0xed];
            for msg in [Msg::InputTick { ms }, Msg::MouseMove { x, y }, Msg::MouseButton { button: 1, down: false }] {
                owned.extend_from_slice(&msg.encode());
            }
            assert_eq!(wire, owned);
        }
    }

    #[test]
    fn encode_stamped_batch_emits_ticks_on_change_and_throttle_only() {
        // Mixed-timestamp batch emits two InputTicks (one per distinct tick).
        let mut wire = Vec::new();
        encode_stamped_batch(
            &mut wire,
            vec![
                StampedMsg { msg: Msg::Key { scan: 0x1E, down: true }, tick_ms: Some(1000) },
                StampedMsg { msg: Msg::Key { scan: 0x30, down: true }, tick_ms: Some(3950) },
            ],
        );
        assert_eq!(
            decode_wire(&wire),
            vec![
                Msg::InputTick { ms: 1000 },
                Msg::Key { scan: 0x1E, down: true },
                Msg::InputTick { ms: 3950 },
                Msg::Key { scan: 0x30, down: true },
            ]
        );

        // Same-timestamp consecutive inputs emit only one InputTick.
        wire.clear();
        encode_stamped_batch(
            &mut wire,
            vec![
                StampedMsg { msg: Msg::Key { scan: 0x1E, down: true }, tick_ms: Some(1000) },
                StampedMsg { msg: Msg::Key { scan: 0x30, down: true }, tick_ms: Some(1000) },
            ],
        );
        assert_eq!(
            decode_wire(&wire),
            vec![
                Msg::InputTick { ms: 1000 },
                Msg::Key { scan: 0x1E, down: true },
                Msg::Key { scan: 0x30, down: true },
            ]
        );

        // Throttle resets InputTick tracking so a following input re-emits its tick.
        wire.clear();
        encode_stamped_batch(
            &mut wire,
            vec![
                StampedMsg { msg: Msg::Key { scan: 0x1E, down: true }, tick_ms: Some(1000) },
                StampedMsg::plain(Msg::Throttle { fps: 0 }),
                StampedMsg { msg: Msg::Key { scan: 0x30, down: true }, tick_ms: Some(1000) },
            ],
        );
        assert_eq!(
            decode_wire(&wire),
            vec![
                Msg::InputTick { ms: 1000 },
                Msg::Key { scan: 0x1E, down: true },
                Msg::Throttle { fps: 0 },
                Msg::InputTick { ms: 1000 },
                Msg::Key { scan: 0x30, down: true },
            ]
        );

        // Non-input batch emits no InputTick.
        wire.clear();
        encode_stamped_batch(
            &mut wire,
            vec![
                StampedMsg::plain(Msg::Ping { t_us: 42 }),
                StampedMsg::plain(Msg::RequestKeyframe),
            ],
        );
        assert_eq!(decode_wire(&wire), vec![Msg::Ping { t_us: 42 }, Msg::RequestKeyframe]);
    }

    #[test]
    fn ctrl_tx_stamps_only_input_and_reconnect_drain_drops_stale_inputs() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let ctrl = CtrlTx::new(tx, Instant::now());
        ctrl.send(Msg::MouseMove { x: 1, y: 2 }).unwrap();
        ctrl.send(Msg::Throttle { fps: 5 }).unwrap();
        ctrl.send(Msg::MouseButton { button: 0, down: true }).unwrap();
        ctrl.send(Msg::Key { scan: 0x1E, down: true }).unwrap();
        ctrl.send(Msg::LockKeys { mask: 2 }).unwrap();
        ctrl.send(Msg::RequestKeyframe).unwrap();
        ctrl.send(Msg::WakeDisplay).unwrap();
        ctrl.send(Msg::SetPrivacyScreen { on: true }).unwrap();
        ctrl.send(Msg::UnlockMac { password: "secret".into() }).unwrap();
        ctrl.send(Msg::Wheel { delta: 120, horizontal: false }).unwrap();
        ctrl.send(Msg::ReleaseAll).unwrap();

        let mut kept = Vec::new();
        drain_stale_inputs_for_reconnect(&mut rx, &mut kept);
        let msgs: Vec<Msg> = kept.iter().map(|s| {
            assert_eq!(s.tick_ms, None);
            s.msg.clone()
        }).collect();
        assert_eq!(msgs, vec![Msg::Throttle { fps: 5 }, Msg::RequestKeyframe, Msg::ReleaseAll]);

        // Verify stamping directly on a fresh send.
        ctrl.send(Msg::Key { scan: 0x20, down: false }).unwrap();
        let item = rx.try_recv().unwrap();
        assert!(item.tick_ms.is_some());
        assert_eq!(item.msg, Msg::Key { scan: 0x20, down: false });
    }
}
