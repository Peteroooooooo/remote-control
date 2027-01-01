//! Wayland worker. A trusted connection and local consent are prerequisites,
//! not substitutes for an active login session and a live desktop portal grant.
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use futures_util::StreamExt;
use tokio::time::{sleep, timeout};

#[cfg(feature = "wayland-host")]
use std::sync::{Arc, atomic::{AtomicBool, AtomicU32, Ordering}};
#[cfg(feature = "wayland-host")]
use tokio::sync::mpsc;
#[cfg(feature = "wayland-host")]
use crate::host::{CaptureSink, ClipboardWrite, Input, InputGate, InputReceiver, LocalClip};

#[cfg(feature = "wayland-host")]
#[path = "capture.rs"]
mod capture;
#[cfg(feature = "wayland-host")]
#[path = "eis.rs"]
mod eis;
#[cfg(feature = "wayland-host")]
#[path = "portal.rs"]
pub(crate) mod portal;
#[cfg(feature = "wayland-host")]
#[path = "portal_clipboard.rs"]
mod clipboard;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SessionState {
    Unlocked,
    Blanked,
    Locked,
    Inactive,
}

#[derive(Debug)]
pub(crate) struct Locked(pub &'static str);

impl std::fmt::Display for Locked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for Locked {}

pub(crate) struct Login {
    session: zbus::Proxy<'static>,
    probe: zbus::Proxy<'static>,
    #[cfg(feature = "wayland-host")]
    session_bus: Option<zbus::Connection>,
    screensaver: Option<zbus::Proxy<'static>>,
    display_config: Option<zbus::Proxy<'static>>,
}

pub(crate) fn desktop_is(name: &str) -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default().split(':')
        .any(|part| part.eq_ignore_ascii_case(name))
}

/// wlroots and unknown desktops are deliberately view-only. Even on the
/// supported desktops, the actual grants are checked again after Start.
/// Probes RemoteDesktop control and Clipboard availability on one session bus.
#[cfg(feature = "wayland-host")]
pub(crate) async fn probe_portal_caps() -> (bool, bool) {
    use ashpd::desktop::remote_desktop::{DeviceType, RemoteDesktop};
    if !desktop_is("GNOME") && !desktop_is("KDE") {
        return (false, false);
    }
    let bus = match timeout(Duration::from_secs(5), zbus::Connection::session()).await {
        Ok(Ok(bus)) => bus,
        Ok(Err(e)) => {
            crate::log!("Wayland session bus probe failed: {e:#}");
            return (false, false);
        }
        Err(_) => {
            crate::log!("Wayland session bus probe timed out");
            return (false, false);
        }
    };
    let control_fut = async {
        match timeout(Duration::from_secs(5), async {
            let api = RemoteDesktop::with_connection(bus.clone()).await?;
            let supported = api.available_device_types().await?;
            Ok::<_, anyhow::Error>(supported.contains(DeviceType::KEYBOARD | DeviceType::POINTER))
        })
        .await
        {
            Ok(Ok(yes)) => yes,
            Ok(Err(e)) => {
                crate::log!("Wayland RemoteDesktop probe failed: {e:#}");
                false
            }
            Err(_) => {
                crate::log!("Wayland RemoteDesktop probe timed out");
                false
            }
        }
    };
    let clip_fut = async {
        matches!(
            timeout(Duration::from_secs(2), async {
                let portal = ashpd::desktop::clipboard::Clipboard::with_connection(bus.clone()).await.ok()?;
                Some(portal.version() >= 1)
            })
            .await,
            Ok(Some(true))
        )
    };
    tokio::join!(control_fut, clip_fut)
}

#[cfg(not(feature = "wayland-host"))]
pub(crate) async fn probe_portal_caps() -> (bool, bool) { (false, false) }

const LOGIN_SERVICE: &str = "org.freedesktop.login1";
const LOGIN_SESSION: &str = "org.freedesktop.login1.Session";

fn is_no_session_for_pid(error: &zbus::Error) -> bool {
    matches!(error, zbus::Error::MethodError(name, _, _) if name.as_str() == "org.freedesktop.login1.NoSessionForPID")
}

fn explicit_session_id(raw: &std::ffi::OsStr) -> Result<&str> {
    let id = raw.to_str().context("XDG_SESSION_ID is not UTF-8")?;
    ensure!(!matches!(id, "" | "auto" | "self"), "invalid explicit login session ID");
    Ok(id)
}

pub(crate) async fn local_session_probe(
    bus: &zbus::Connection, path: zbus::wire::OwnedObjectPath, euid: u32, declared: Option<&str>,
) -> Result<Option<zbus::Proxy<'static>>> {
    let probe: zbus::Proxy<'static> = zbus::proxy::Builder::new(bus)
        .destination(LOGIN_SERVICE).path(path).interface(LOGIN_SESSION)
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build().await?;
    let ((uid, _), kind, remote): ((u32, zbus::wire::OwnedObjectPath), String, bool) = tokio::try_join!(
        probe.get_property("User"),
        probe.get_property("Type"),
        probe.get_property("Remote"),
    )?;
    let local = uid == euid && !remote && matches!(kind.as_str(), "x11" | "wayland")
        && declared.is_none_or(|ty| ty.eq_ignore_ascii_case(&kind));
    Ok(local.then_some(probe))
}

async fn resolve_session(bus: &zbus::Connection) -> Result<zbus::Proxy<'static>> {
    let manager = zbus::Proxy::new(bus, LOGIN_SERVICE, "/org/freedesktop/login1", "org.freedesktop.login1.Manager").await?;
    let path = match manager.call("GetSessionByPID", &(std::process::id(),)).await {
        Ok(path) => Some(path),
        Err(e) if is_no_session_for_pid(&e) => match std::env::var_os("XDG_SESSION_ID") {
            Some(raw) => Some(manager.call("GetSession", &(explicit_session_id(&raw)?,)).await.context("GetSession")?),
            None => None,
        },
        Err(e) => return Err(e).context("GetSessionByPID"),
    };
    let euid = unsafe { libc::geteuid() };
    let declared = std::env::var_os("XDG_SESSION_TYPE")
        .map(|raw| raw.into_string().map_err(|_| anyhow::anyhow!("XDG_SESSION_TYPE is not UTF-8")))
        .transpose()?;
    if let Some(path) = path {
        return local_session_probe(bus, path, euid, declared.as_deref()).await?
            .context("sharing requires this user's matching local graphical login");
    }

    // A user service may have neither a PID-bound session nor an inherited ID.
    // Establish identity before checking lock state; never prefer the unlocked session.
    let rows: Vec<(String, u32, String, String, zbus::wire::OwnedObjectPath)> =
        manager.call("ListSessions", &()).await.context("ListSessions")?;
    let mut candidate = None;
    for (_, row_uid, _, _, path) in rows {
        if row_uid != euid { continue; }
        if let Some(probe) = local_session_probe(bus, path, euid, declared.as_deref()).await? {
            ensure!(candidate.is_none(), "multiple local graphical login sessions");
            candidate = Some(probe);
        }
    }
    candidate.context("no graphical login session")
}

// org.gnome.Mutter.DisplayConfig.GetCurrentState returns structs, not variants.
type DisplayProperties = std::collections::HashMap<String, zbus::OwnedVariant>;
type MonitorSpec = (String, String, String, String);
type MonitorMode = (String, i32, i32, f64, f64, Vec<f64>, DisplayProperties);
type PhysicalMonitor = (MonitorSpec, Vec<MonitorMode>, DisplayProperties);
type LogicalMonitor = (i32, i32, f64, u32, bool, Vec<MonitorSpec>, DisplayProperties);
type DisplayState = (u32, Vec<PhysicalMonitor>, Vec<LogicalMonitor>, DisplayProperties);

impl Login {
    #[cfg(feature = "wayland-host")]
    pub(crate) fn session_bus(&self) -> Option<&zbus::Connection> {
        self.session_bus.as_ref()
    }

    pub(crate) async fn connect() -> Result<Self> {
        let is_gnome = desktop_is("GNOME");
        let screen = if is_gnome {
            Some(("org.gnome.ScreenSaver", "/org/gnome/ScreenSaver"))
        } else if desktop_is("KDE") {
            Some(("org.freedesktop.ScreenSaver", "/org/freedesktop/ScreenSaver"))
        } else { None };
        let sys_fut = async {
            let bus = zbus::Connection::system().await?;
            let probe = resolve_session(&bus).await?;
            // Watch changes on a cached proxy; active() uses the uncached identity probe.
            let session = zbus::Proxy::new(&bus, LOGIN_SERVICE, probe.path().clone(), LOGIN_SESSION).await?;
            Ok::<_, anyhow::Error>((session, probe))
        };
        let sess_fut = async {
            if let Some((service, path)) = screen {
                let client = zbus::Connection::session().await?;
                let saver_fut = zbus::proxy::Builder::new(&client)
                    .destination(service)
                    .path(path)
                    .interface(service)
                    .cache_properties(zbus::proxy::CacheProperties::No)
                    .build();
                let dc_fut = async {
                    if is_gnome {
                        zbus::proxy::Builder::new(&client)
                            .destination("org.gnome.Mutter.DisplayConfig")
                            .path("/org/gnome/Mutter/DisplayConfig")
                            .interface("org.gnome.Mutter.DisplayConfig")
                            .cache_properties(zbus::proxy::CacheProperties::No)
                            .build()
                            .await
                            .ok()
                    } else {
                        None
                    }
                };
                let (saver, dc) = tokio::join!(saver_fut, dc_fut);
                Ok::<_, anyhow::Error>((Some(client), Some(saver?), dc))
            } else {
                Ok((None, None, None))
            }
        };
        let ((session, probe), (session_bus, screensaver, display_config)) = tokio::try_join!(sys_fut, sess_fut)?;
        #[cfg(not(feature = "wayland-host"))]
        let _ = session_bus;
        Ok(Self {
            session,
            probe,
            #[cfg(feature = "wayland-host")]
            session_bus,
            screensaver,
            display_config,
        })
    }

    pub(crate) async fn state(&self) -> Result<SessionState> {
        let active_fut = self.probe.get_property::<bool>("Active");
        let locked_fut = self.probe.get_property::<bool>("LockedHint");
        let saved_fut = async {
            match &self.screensaver {
                Some(saver) => saver.call::<_, _, bool>("GetActive", &()).await,
                None => Ok(false),
            }
        };
        let dpms_fut = async {
            match &self.display_config {
                Some(dc) => dc.get_property::<i32>("PowerSaveMode").await.map(|m| m != 0).unwrap_or(false),
                None => false,
            }
        };
        let (active, locked, saved, dpms_off) = tokio::join!(active_fut, locked_fut, saved_fut, dpms_fut);
        if !active? {
            return Ok(SessionState::Inactive);
        }
        if locked? {
            return Ok(SessionState::Locked);
        }
        // Unknown is neither Blanked (wake permitted) nor Locked (unlock UI permitted).
        Ok(if saved? || dpms_off { SessionState::Blanked } else { SessionState::Unlocked })
    }

    pub(crate) async fn active(&self) -> Result<bool> {
        Ok(self.state().await? == SessionState::Unlocked)
    }

    pub(crate) async fn set_brightness(&self, subsystem: &str, name: &str, brightness: u32) -> Result<()> {
        self.session
            .call::<_, _, ()>("SetBrightness", &(subsystem, name, brightness))
            .await
            .context("login1 Session.SetBrightness")
    }

    /// Wait until the compositor finishes mounting logical displays after unlock
    /// before calling Portal `Start(restore_token)`.
    pub(crate) async fn wait_display_ready(&self) {
        if let Some(dc) = &self.display_config {
            let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
            let mut stable_serial = None;
            while tokio::time::Instant::now() < deadline {
                let power_on = dc
                    .get_property::<i32>("PowerSaveMode")
                    .await
                    .map(|m| m == 0)
                    .unwrap_or(true);
                if power_on
                    && let Ok((serial, _, logical, _)) = dc.call::<_, _, DisplayState>("GetCurrentState", &()).await
                    && !logical.is_empty()
                {
                    if stable_serial == Some(serial) {
                        return;
                    }
                    stable_serial = Some(serial);
                } else {
                    stable_serial = None;
                }
                sleep(Duration::from_millis(100)).await;
            }
        }
        sleep(Duration::from_millis(150)).await;
    }

    // Never resume an old permission after a lock/unlock cycle. Watch signals
    // before checking the initial state; loss of a monitor also ends the grant.
    pub(crate) async fn revoked(&self) -> Result<()> {
        let mut owner = self.session.receive_owner_changed().await?;
        let mut locks = self.session.receive_signal("Lock").await?;
        let mut active = self.session.receive_property_changed::<bool>("Active").await;
        let mut locked = self.session.receive_property_changed::<bool>("LockedHint").await;
        let mut saver = match &self.screensaver {
            Some(proxy) => Some(proxy.receive_signal("ActiveChanged").await?),
            None => None,
        };
        let health = async {
            let mut failures = 0u8;
            loop {
                match timeout(Duration::from_secs(5), self.active()).await {
                    Ok(Ok(true)) => failures = 0,
                    Ok(Ok(false)) => bail!(Locked("desktop locked or inactive")),
                    Ok(Err(e)) => {
                        failures += 1;
                        crate::log!("login1 active check error ({failures}/3): {e:#}");
                        ensure!(failures < 3, "login1 active check failed: {e:#}");
                    }
                    Err(_) => {
                        failures += 1;
                        crate::log!("login1 active check timed out ({failures}/3)");
                        ensure!(failures < 3, "login1 active check timed out");
                    }
                }
                sleep(Duration::from_secs(3)).await;
            }
        };
        tokio::pin!(health);
        loop {
            tokio::select! {
                biased;
                _ = owner.next() => bail!("login monitor disconnected"),
                msg = locks.next() => {
                    msg.context("login lock monitor disconnected")?;
                    bail!(Locked("login locked"));
                }
                msg = active.next() => ensure!(msg.context("login monitor closed")?.get().await?, Locked("login inactive")),
                msg = locked.next() => ensure!(!msg.context("lock monitor closed")?.get().await?, Locked("login locked")),
                msg = async { saver.as_mut().unwrap().next().await }, if saver.is_some() => {
                    let changed = msg.context("screen saver monitor disconnected")?;
                    let on: bool = changed.body().deserialize()?;
                    ensure!(!on, Locked("screen saver active"));
                }
                result = &mut health => return result,
            }
        }
    }
}

#[cfg(test)]
mod login_tests {
    use super::*;
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

    #[test]
    fn mutter_display_state_matches_wire_signature() {
        use zbus::Type;
        assert_eq!(DisplayState::SIGNATURE.to_string(), "(ua((ssss)a(siiddada{sv})a{sv})a(iiduba(ssss)a{sv})a{sv})");
        let spec = ("DP-1".into(), "Vendor".into(), "Panel".into(), "123".into());
        let mode = ("native".into(), 1920, 1080, 60.0, 1.0, vec![1.0], DisplayProperties::new());
        let logical = (0, 0, 1.0, 0, true, vec![spec.clone()], DisplayProperties::new());
        let state: DisplayState = (17, vec![(spec, vec![mode], DisplayProperties::new())], vec![logical], DisplayProperties::new());
        let msg = zbus::Message::method_call("/", "GetCurrentState").build(&state).unwrap();
        let (serial, _, logical, _): DisplayState = msg.body().deserialize().unwrap();
        assert_eq!((serial, logical.len()), (17, 1));
    }

    #[test]
    fn only_no_session_for_pid_allows_fallback() {
        let call = zbus::Message::method_call("/org/freedesktop/login1", "GetSessionByPID")
            .build(&(123u32,)).unwrap();
        let error = |name: &str| zbus::Error::from(zbus::Message::error(&call.header(), name)
            .build(&"org.freedesktop.login1.NoSessionForPID").unwrap());
        assert!(is_no_session_for_pid(&error("org.freedesktop.login1.NoSessionForPID")));
        for name in ["org.freedesktop.login1.NoSuchSession", "org.freedesktop.DBus.Error.AccessDenied",
                     "org.freedesktop.DBus.Error.NoReply", "org.freedesktop.DBus.Error.ServiceUnknown"] {
            assert!(!is_no_session_for_pid(&error(name)), "{name}");
        }
        assert!(!is_no_session_for_pid(&zbus::Error::InvalidReply));
    }

    #[test]
    fn explicit_id_must_be_literal_and_utf8() {
        for id in ["2", "c1"] { assert_eq!(explicit_session_id(OsStr::new(id)).unwrap(), id); }
        for id in ["", "auto", "self"] { assert!(explicit_session_id(OsStr::new(id)).is_err()); }
        assert!(explicit_session_id(OsStr::from_bytes(&[0xff])).is_err());
    }

    #[tokio::test]
    #[ignore = "requires a private login1 D-Bus fixture"]
    async fn private_dbus_login_probe() -> Result<()> {
        let result = timeout(Duration::from_secs(5), async {
            let login = Login::connect().await?;
            Ok::<_, anyhow::Error>((login.active().await?, login))
        }).await?;
        let state = match &result {
            Ok((true, _)) => "unlocked",
            Ok((false, _)) => "locked",
            Err(e) => { eprintln!("login probe: {e:#}"); "err" }
        };
        println!("PROBE_RESULT={state}");
        if let Some(expect) = std::env::var_os("RC_TEST_EXPECT") {
            assert_eq!(expect, OsStr::new(state));
        }
        if std::env::var_os("RC_TEST_REVOKE").is_some() {
            let (active, login) = result?;
            ensure!(active, "revocation test must start unlocked");
            let err = timeout(Duration::from_secs(10), login.revoked()).await?.unwrap_err();
            ensure!(err.is::<Locked>(), "unexpected revocation reason: {err:#}");
        }
        Ok(())
    }
}

/// The host checks the session before presenting a local consent dialog.
pub(crate) async fn unlocked() -> Result<bool> {
    Ok(session_state().await? == SessionState::Unlocked)
}

pub(crate) async fn session_state() -> Result<SessionState> {
    timeout(Duration::from_secs(5), async { Login::connect().await?.state().await }).await?
}

/// Keep the exact, uncached session proxy so boot lock can verify the request took effect.
pub(crate) async fn lock_session() -> Result<zbus::Proxy<'static>> {
    timeout(Duration::from_secs(5), async {
        let session = resolve_session(&zbus::Connection::system().await?).await?;
        session.call::<_, _, ()>("Lock", &()).await.context("login1 Session.Lock")?;
        Ok(session)
    }).await?
}

async fn boot_lock() -> Result<()> {
    timeout(Duration::from_secs(10), async {
        loop {
            if let Ok(session) = lock_session().await
                && matches!(session.get_property::<bool>("LockedHint").await, Ok(true))
            {
                return;
            }
            sleep(Duration::from_millis(500)).await;
        }
    }).await.context("logind did not confirm boot lock within 10s")
}

pub(crate) fn spawn_boot_lock() {
    let worker = std::thread::Builder::new().name("boot-lock".into()).spawn(|| {
        let result = tokio::runtime::Builder::new_current_thread().enable_all().build()
            .context("create boot lock runtime").and_then(|rt| rt.block_on(boot_lock()));
        if let Err(e) = result { crate::log!("boot lock: {e:#}"); }
    });
    if let Err(e) = worker { crate::log!("boot lock worker: {e}"); }
}

pub(crate) async fn set_backlight(name: &str, brightness: u32) -> Result<()> {
    timeout(Duration::from_secs(5), async {
        Login::connect().await?.set_brightness("backlight", name, brightness).await
    })
    .await?
}

#[cfg(feature = "wayland-host")]
struct Job {
    gate: InputGate,
    frames: std::rc::Rc<CaptureSink>,
    input: InputReceiver,
    clipboard: Option<mpsc::Receiver<ClipboardWrite>>,
    outbound: Option<mpsc::Sender<LocalClip>>,
    stopped: Arc<AtomicBool>,
    cursor_sync: tokio::sync::watch::Sender<crate::host::CursorSync>,
    target_fps: Arc<AtomicU32>,
    key: Arc<AtomicBool>,
}

#[cfg(feature = "wayland-host")]
impl Job {
    // Called before the first frame and before constructing any input controller.
    // No key can be held yet. Block the producer first, then drain stale events.
    fn view_only(&mut self) {
        self.gate.view_only();
        self.clipboard.take();
        self.outbound.take();
        while let Ok(item) = self.input.try_recv() {
            if let Input::Pause(ack) = item { let _ = ack.send(()); }
        }
    }

    fn revoke(&mut self) {
        self.stopped.store(true, Ordering::Release);
        self.input.close_attempt();
        while self.input.try_recv().is_ok() {}
        self.clipboard.take();
        self.outbound.take();
    }
}

#[cfg(feature = "wayland-host")]
#[allow(clippy::too_many_arguments)]
pub(crate) fn run(
    control: bool,
    frames: CaptureSink,
    input: InputReceiver,
    stopped: Arc<AtomicBool>,
    clipboard: Option<mpsc::Receiver<ClipboardWrite>>,
    local_clip_tx: mpsc::Sender<LocalClip>,
    gate: InputGate,
    cursor_sync: tokio::sync::watch::Sender<crate::host::CursorSync>,
    target_fps: Arc<AtomicU32>,
    key: Arc<AtomicBool>,
    _portal_lease: Option<Arc<portal::ViewerLease>>,
    prechecked_login: Option<Login>,
) -> Result<()> {
    let outbound = clipboard.is_some().then_some(local_clip_tx);
    let mut job = Job {
        gate,
        frames: std::rc::Rc::new(frames),
        input,
        clipboard,
        outbound,
        stopped,
        cursor_sync,
        target_fps,
        key,
    };
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    let result = rt.block_on(async {
        ensure!(!control || desktop_is("GNOME") || desktop_is("KDE"), "this Wayland desktop supports view-only sharing");
        ensure!(control || job.clipboard.is_none(), "clipboard requires explicit control permission");
        let login = match prechecked_login {
            Some(login) => login,
            None => {
                let login = timeout(Duration::from_secs(5), Login::connect()).await??;
                ensure!(timeout(Duration::from_secs(5), login.active()).await??, Locked("desktop locked or inactive"));
                login
            }
        };
        portal::share(&mut job, control, &login).await
    });
    job.revoke();
    result
}

#[cfg(all(test, feature = "wayland-host"))]
mod tests {
    use super::*;

    #[test]
    fn revocation_discards_pending_input_and_clipboard_requests() {
        let (sender, _) = mpsc::channel(1);
        let frames = std::rc::Rc::new(CaptureSink::new(sender, || false).0);
        let (tx, input) = crate::host::input_channel(1);
        let (clipboard, rx) = mpsc::channel(1);
        let (outbound, mut requests) = mpsc::channel(1);
        let (response, _) = mpsc::channel(1);
        let (cursor_sync, _) = tokio::sync::watch::channel(Default::default());
        let gate = InputGate::new(true, response);
        let mut job = Job {
            gate,
            frames,
            input,
            stopped: Arc::default(),
            clipboard: Some(rx),
            outbound: Some(outbound),
            cursor_sync,
            target_fps: Arc::new(AtomicU32::new(60)),
            key: Arc::new(AtomicBool::new(false)),
        };
        let (pause, mut ack) = tokio::sync::oneshot::channel();
        let (applied, mut reply) = tokio::sync::oneshot::channel();
        assert!(tx.try_send_pause(pause).is_ok());
        assert!(clipboard.try_send(ClipboardWrite { content: crate::host::IncomingClip::Text("pending".into()), applied }).is_ok());
        assert!(job.outbound.as_ref().unwrap().try_send(LocalClip::Text("pending".into())).is_ok());
        job.revoke();
        assert!(job.stopped.load(Ordering::Acquire));
        assert!(tx.is_closed() && clipboard.is_closed() && requests.is_closed());
        assert!(matches!(requests.try_recv().unwrap(), LocalClip::Text(s) if s == "pending"));
        assert!(job.input.is_empty());
        use tokio::sync::oneshot::error::TryRecvError;
        assert_eq!(ack.try_recv(), Err(TryRecvError::Closed));
        assert!(matches!(reply.try_recv(), Err(TryRecvError::Closed)));
    }
}
