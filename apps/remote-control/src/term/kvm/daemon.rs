//! Only the controller dials. A listening host returns its admission slot on
//! disconnect and lets the next connection go through normal admission again.
use super::{
    Config, Network, SessionEnd, arbitration, client,
    protocol::{Open, What},
};
use crate::net;
use anyhow::Result;
use iroh::{EndpointId, endpoint::ConnectionError};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::time::{Instant, sleep, timeout};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum RuntimePhase {
    #[default]
    Stopped,
    Standby,
    Reconnecting,
    DormKvm,
    PausedByDesktop,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum Reason {
    #[default]
    None,
    Route,
    Network,
    Latency,
    LocalDesktop,
    PeerDesktop,
    Peer,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(crate) struct RuntimeSnapshot {
    pub phase: RuntimePhase,
    pub peer: Option<String>,
    pub rtt_us: Option<u64>,
    pub direct_ip: Option<std::net::IpAddr>,
    pub ssids: Vec<String>,
    pub gateways: Vec<String>,
    reason: Reason,
    pub(crate) reciprocal: bool,
    pub(crate) secure_input: bool,
    pub(crate) legacy_inbound: bool,
}

pub(super) const REVERSE: &str = "rcy/kvm/reverse/1 ";

pub(super) fn reciprocal_reason() -> &'static str {
    crate::i18n::tr(
        "双方已配置自动连接，设备 ID 较小的一方控制，反向连接已停用",
        "Both sides auto-connect. The lower device ID controls, reverse connection disabled",
    )
}

impl RuntimeSnapshot {
    fn has_reciprocal_session(&self, id: EndpointId) -> bool {
        self.reciprocal && matches!(self.phase, RuntimePhase::DormKvm | RuntimePhase::PausedByDesktop)
            && self.peer.as_deref().and_then(|s| s.parse::<EndpointId>().ok()) == Some(id)
    }

    pub(crate) fn rank(&self) -> u8 {
        match self.phase {
            RuntimePhase::DormKvm => 4,
            RuntimePhase::PausedByDesktop => 3,
            RuntimePhase::Standby => 2,
            RuntimePhase::Reconnecting => 1,
            RuntimePhase::Stopped => 0,
        }
    }

    pub(crate) fn describe(&self) -> String {
        use crate::i18n::tr;
        let phase = match self.phase {
            RuntimePhase::DormKvm => tr("正在运行", "Active"),
            RuntimePhase::PausedByDesktop => tr("已暂停", "Paused"),
            RuntimePhase::Standby => tr("待机", "Standby"),
            RuntimePhase::Reconnecting if self.reciprocal => tr("等待对端发起连接", "Waiting for peer to connect"),
            RuntimePhase::Reconnecting => tr("等待直连", "Reconnecting"),
            RuntimePhase::Stopped => tr("已停止", "Stopped"),
        };
        let mut fields = vec![format!("KVM · {phase}")];
        if let Some(id) = &self.peer {
            fields.push(id.chars().take(10).collect());
        }
        if let Some(ip) = self.direct_ip {
            fields.push(ip.to_string());
        }
        if let Some(us) = self.rtt_us {
            fields.push(format!("RTT {:.2} ms", us as f64 / 1000.0));
        }
        if !self.ssids.is_empty() {
            fields.push(format!("SSID {}", self.ssids.join(", ")));
        }
        if !self.gateways.is_empty() {
            fields.push(format!("MAC {}", self.gateways.join(", ")));
        }
        if self.legacy_inbound {
            fields.push(tr(
                "旧版对端已接入，已暂停本机向该设备自动连接",
                "Legacy peer connected. Automatic dialing to this device is suspended",
            ).into());
        } else if self.reciprocal {
            fields.push(reciprocal_reason().into());
        }
        if self.secure_input {
            fields.push(tr(
                "安全键盘输入已开启，退出密码输入框或关闭安全键盘输入后恢复 KVM",
                "Secure Keyboard Entry is on. Leave the password field or disable Secure Keyboard Entry to resume KVM",
            ).into());
        }
        if self.reason != Reason::None {
            fields.push(
                match self.reason {
                    Reason::LocalDesktop => tr("本机有远控会话", "Desktop session here"),
                    Reason::PeerDesktop => tr("对端有远控会话", "Desktop session on peer"),
                    Reason::Route => tr("未发现物理局域网直连地址", "No on-link address"),
                    Reason::Network => tr("网络探测失败或白名单未命中", "Network probe or allowlist mismatch"),
                    Reason::Latency => tr("延迟超过阈值", "RTT above threshold"),
                    Reason::Peer => tr("等待对端就绪", "Waiting for peer"),
                    Reason::None => unreachable!(),
                }
                .to_owned(),
            );
        }
        fields.join(" · ")
    }
}

// Each registration owns a distinct Arc even for the same paired device.
static RUNTIMES: Mutex<Vec<(Arc<str>, RuntimeSnapshot)>> = Mutex::new(Vec::new());

pub(crate) fn status_snapshot() -> RuntimeSnapshot {
    RUNTIMES
        .lock()
        .unwrap()
        .iter()
        .max_by_key(|(_, info)| info.rank())
        .map(|(_, info)| info.clone())
        .unwrap_or_default()
}

fn report_scene() {
    // Serialize snapshot + publication so a slower caller can't restore a stale phase.
    static REPORT: Mutex<()> = Mutex::new(());
    let _report = REPORT.lock().unwrap();
    crate::rcy::set_scene(
        crate::rcy::Scene::DormKvm,
        status_snapshot().phase == RuntimePhase::DormKvm,
    );
}

pub(super) struct Runtime {
    pub(super) id: EndpointId,
    peer: Arc<str>,
    phase: RuntimePhase,
    first_heartbeat: Option<Instant>,
    online: Duration,
}

impl Runtime {
    pub(super) fn new(id: EndpointId) -> Self {
        let peer: Arc<str> = id.to_string().into();
        let phase = RuntimePhase::Standby;
        RUNTIMES.lock().unwrap().push((
            peer.clone(),
            RuntimeSnapshot {
                phase,
                peer: Some(id.to_string()),
                ..Default::default()
            },
        ));
        report_scene();
        Self {
            id,
            peer,
            phase,
            first_heartbeat: None,
            online: Duration::ZERO,
        }
    }

    // Dialing, waiting for a lost heartbeat and joining workers are not uptime.
    pub(super) fn heartbeat(&mut self) {
        self.online = self.first_heartbeat.get_or_insert_with(Instant::now).elapsed();
    }

    pub(super) fn legacy_inbound(&self, active: bool) {
        let mut runtimes = RUNTIMES.lock().unwrap();
        if let Some((_, info)) = runtimes.iter_mut().find(|(peer, _)| Arc::ptr_eq(peer, &self.peer))
            && info.legacy_inbound != active
        {
            info.legacy_inbound = active;
            if active {
                info.reason = Reason::None;
                info.reciprocal = false;
            }
            drop(runtimes);
            crate::rcy::scenes::wake();
            crate::rcy::notify();
        }
    }

    pub(super) fn diagnostics(&self, reciprocal: bool, secure_input: bool) {
        let mut runtimes = RUNTIMES.lock().unwrap();
        if let Some((_, info)) = runtimes.iter_mut().find(|(peer, _)| Arc::ptr_eq(peer, &self.peer))
            && (info.reciprocal, info.secure_input) != (reciprocal, secure_input)
        {
            info.reciprocal = reciprocal;
            info.secure_input = secure_input;
            let message = info.describe();
            drop(runtimes);
            crate::log!("{message}");
            crate::rcy::scenes::wake();
            crate::rcy::notify();
        }
    }

    pub(super) fn sample(
        &self,
        direct: Option<std::net::SocketAddr>,
        rtt: Option<f64>,
        network: &Network,
        reason: Reason,
    ) {
        let mut runtimes = RUNTIMES.lock().unwrap();
        if let Some((_, info)) = runtimes.iter_mut().find(|(peer, _)| Arc::ptr_eq(peer, &self.peer)) {
            info.direct_ip = direct.map(|a| a.ip().to_canonical());
            info.rtt_us = rtt.map(|ms| (ms * 1000.).round() as u64);
            info.ssids.clone_from(&network.ssids);
            info.gateways.clone_from(&network.gateways);
            info.reason = reason;
        }
    }

    pub(super) fn set(&mut self, phase: RuntimePhase) {
        if self.phase == phase {
            return;
        }
        self.phase = phase;
        let mut runtimes = RUNTIMES.lock().unwrap();
        if let Some(entry) = runtimes.iter_mut().find(|(peer, _)| Arc::ptr_eq(peer, &self.peer)) {
            entry.1.phase = phase;
            if phase == RuntimePhase::Reconnecting {
                entry.1.rtt_us = None;
                entry.1.direct_ip = None;
                entry.1.ssids.clear();
                entry.1.gateways.clear();
                entry.1.reason = if entry.1.reciprocal { Reason::None } else { Reason::Route };
            }
        }
        drop(runtimes);
        report_scene();
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        RUNTIMES
            .lock()
            .unwrap()
            .retain(|(peer, _)| !Arc::ptr_eq(peer, &self.peer));
        report_scene();
    }
}

#[derive(Default)]
struct Backoff(usize);
impl Backoff {
    fn next_delay(&mut self, online: Duration) -> Duration {
        const SECONDS: [u64; 5] = [1, 2, 5, 10, 30];
        if online > Duration::from_secs(10) {
            self.0 = 0;
        }
        let delay = Duration::from_secs(SECONDS[self.0]);
        self.0 = (self.0 + 1).min(SECONDS.len() - 1);
        delay
    }
}

// CLOSE_DISCONNECTED is also used for a host-side revoke of a live session.
const REFUSALS: [u32; 4] = [net::CLOSE_AUTO_ACCEPT_REQUIRED, net::CLOSE_DENIED, net::CLOSE_NOT_MET, net::CLOSE_DISCONNECTED];

fn refused(err: &anyhow::Error) -> bool {
    // Before READY, term::client maps QUIC close codes to localized text.
    let text = err.root_cause().to_string();
    REFUSALS.iter().any(|&code| text == net::close_text(code))
        || matches!(
            text.as_str(),
            "permission revoked" | "permission denied" | "KVM disabled"
        )
}

fn revoked(reason: Option<ConnectionError>) -> bool {
    matches!(reason, Some(ConnectionError::ApplicationClosed(close))
        if REFUSALS.iter().any(|&code| u64::from(code) == close.error_code.into_inner())
            || close.reason.as_ref() == b"permission revoked")
}

pub(crate) async fn maintain(
    id: EndpointId,
    key: &std::path::Path,
    query: client::NodeQuery,
    cancel: impl std::future::Future<Output = ()>,
) -> Result<()> {
    maintain_mode(id, key, query, true, cancel).await
}

pub(super) async fn maintain_mode(
    id: EndpointId,
    key: &std::path::Path,
    query: client::NodeQuery,
    managed: bool,
    cancel: impl std::future::Future<Output = ()>,
) -> Result<()> {
    let _link = crate::rcy::scenes::Link::start(key);
    let mut runtime = Runtime::new(id);
    let mut backoff = Backoff::default();
    let mut cache = crate::rcy::ConfigCache::default();
    let mut cfg = Config::default();
    tokio::pin!(cancel);
    loop {
        if let Some(latest) = cache.changed(key)? {
            cfg = latest;
        }
        if !cfg.kvm_enabled {
            return Ok(());
        }
        let automatic = managed && cfg.kvm_auto_peer.parse::<EndpointId>().ok() == Some(id);
        if automatic && arbitration::legacy(id) {
            runtime.set(RuntimePhase::Standby);
            runtime.legacy_inbound(true);
            tokio::select! {
                _ = &mut cancel => return Ok(()),
                _ = arbitration::wait_legacy(id, false) => {}
            }
            runtime.legacy_inbound(false);
            backoff = Backoff::default();
            continue;
        }
        let dial = async {
            // The elected direction may be hosted by the background service.
            // Skip even the discovery and dial while that session is active.
            if automatic && crate::rcy::scenes::status().has_reciprocal_session(id) {
                return Ok(None);
            }
            let mut candidates = client::kvm_candidates(query.clone(), id).await?;
            if candidates.is_empty() {
                return Ok(None);
            }
            let Some(network) = Network::refresh(&cfg, None).await else {
                return Ok(None);
            };
            candidates.retain(|addr| network.local(addr.ip()));
            if candidates.is_empty() {
                return Ok(None);
            }
            let capability = if automatic {
                rc_proto::extensions::KVM_BOUNDS_AUTO
            } else {
                rc_proto::extensions::KVM_BOUNDS
            };
            let open = Open::basic(What::KvmInput, std::env::consts::OS.into(), capability.into());
            let lease = automatic.then(|| arbitration::Lease::Automatic(id).register());
            let session = client::kvm_direct(query.clone(), id, open, &candidates).await?;
            Ok::<_, anyhow::Error>(Some((session, lease)))
        };
        let result = tokio::select! {
            biased;
            _ = &mut cancel => return Ok(()),
            _ = arbitration::wait_legacy(id, true), if automatic => continue,
            result = timeout(Duration::from_secs(30), dial) => result,
        };
        match result {
            Ok(Ok(Some((session, lease)))) => {
                runtime.set(RuntimePhase::Standby);
                let running = super::run(
                    &mut runtime,
                    &session.conn,
                    session.send,
                    session.recv,
                    key,
                    if session.kvm_host_mac { crate::proto::PLATFORM_MACOS } else { crate::proto::PLATFORM_PC },
                    false,
                    false,
                    None,
                );
                tokio::pin!(running);
                let end = tokio::select! {
                    biased;
                    _ = &mut cancel => {
                        session.conn.close(0u32.into(), b"KVM stopped");
                        let _ = running.await;
                        client::bye(&session.conn, &session.ep).await;
                        return Ok(());
                    }
                    _ = arbitration::wait_legacy(id, true), if automatic => {
                        session.conn.close(0u32.into(), b"legacy KVM inbound");
                        let _ = running.await;
                        drop(lease);
                        client::bye(&session.conn, &session.ep).await;
                        continue;
                    }
                    end = &mut running => end,
                };
                // A stream read or write may notice the close before closed() wins select.
                drop(lease);
                let denied = revoked(session.conn.close_reason());
                client::bye(&session.conn, &session.ep).await;
                if denied {
                    anyhow::bail!("KVM permission revoked");
                }
                if matches!(end, Ok(SessionEnd::Disabled)) {
                    return Ok(());
                }
                if let Err(err) = end
                    && err.is::<super::InputUnavailable>()
                {
                    return Err(err);
                }
            }
            Ok(Err(err)) if err.to_string().starts_with(REVERSE) => runtime.diagnostics(true, false),
            Ok(Err(err)) if refused(&err) || err.to_string() == "peer does not support Dorm KVM v1" => return Err(err),
            _ => {}
        }
        runtime.set(RuntimePhase::Reconnecting);
        runtime.first_heartbeat = None;
        tokio::select! {
            _ = &mut cancel => return Ok(()),
            _ = arbitration::wait_legacy(id, true), if automatic => {},
            _ = sleep(backoff.next_delay(std::mem::take(&mut runtime.online))) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn legacy_host_suspends_automatic_discovery_but_keeps_manual_dial_available() -> Result<()> {
        let _serial = super::super::TEST_SESSIONS.lock().await;
        let id = iroh::SecretKey::generate().public();
        let dir = std::env::temp_dir().join(format!("rc-kvm-legacy-{id}"));
        let key = dir.join("device.key");
        Config { kvm_enabled: true, kvm_auto_peer: id.to_string(), ..Default::default() }.save(&key)?;
        let probe = |wake: Arc<tokio::sync::Notify>| -> client::NodeQuery {
            Arc::new(move |_| {
                wake.notify_one();
                Ok(String::new())
            })
        };
        let automatic = Arc::new(tokio::sync::Notify::new());
        let manual = Arc::new(tokio::sync::Notify::new());
        let inbound = arbitration::Lease::Incoming(id).register();
        let managed = maintain(id, &key, probe(automatic.clone()), std::future::pending());
        tokio::pin!(managed);
        assert!(timeout(Duration::from_millis(20), &mut managed).await.is_err());
        assert!(status_snapshot().legacy_inbound);
        assert!(timeout(Duration::from_millis(10), automatic.notified()).await.is_err());
        let explicit = maintain_mode(id, &key, probe(manual.clone()), false, manual.notified());
        timeout(Duration::from_secs(3), explicit).await??;
        drop(inbound);
        tokio::select! {
            result = &mut managed => panic!("automatic controller ended: {result:?}"),
            result = timeout(Duration::from_secs(3), automatic.notified()) => result?,
        }
        assert!(!status_snapshot().legacy_inbound);
        let _ = std::fs::remove_dir_all(dir);
        Ok(())
    }

    #[test]
    fn reciprocal_session_suppresses_only_same_peer_auto_dials() {
        let id = iroh::SecretKey::generate().public();
        let mut state = RuntimeSnapshot {
            phase: RuntimePhase::DormKvm,
            peer: Some(id.to_string()),
            ..Default::default()
        };
        assert!(!state.has_reciprocal_session(id));
        state.reciprocal = true;
        assert!(state.has_reciprocal_session(id));
        assert!(state.describe().contains(reciprocal_reason()));
        assert!(!state.has_reciprocal_session(iroh::SecretKey::generate().public()));
        state.phase = RuntimePhase::PausedByDesktop;
        assert!(state.has_reciprocal_session(id));
        state.phase = RuntimePhase::Reconnecting;
        assert!(!state.has_reciprocal_session(id));
    }

    #[test]
    fn kvm_backoff_resets_after_stable_session() {
        let mut backoff = Backoff::default();
        for secs in [1, 2, 5, 10, 30, 30] {
            assert_eq!(backoff.next_delay(Duration::ZERO), Duration::from_secs(secs));
        }
        assert_eq!(backoff.next_delay(Duration::from_secs(10)), Duration::from_secs(30));
        assert_eq!(
            backoff.next_delay(Duration::from_millis(10_001)),
            Duration::from_secs(1)
        );
        assert_eq!(backoff.next_delay(Duration::ZERO), Duration::from_secs(2));
    }

    #[test]
    fn kvm_only_stops_on_explicit_refusal_or_revocation() {
        let closed = |code: u32| {
            Some(ConnectionError::ApplicationClosed(iroh::endpoint::ApplicationClose {
                error_code: code.into(),
                reason: Default::default(),
            }))
        };
        for code in REFUSALS {
            assert!(refused(&anyhow::anyhow!("{}", net::close_text(code))));
            assert!(revoked(closed(code)));
        }
        for code in [
            net::CLOSE_BUSY,
            net::CLOSE_LOCKED,
            net::CLOSE_SHUTDOWN,
            net::CLOSE_STOPPED,
        ] {
            assert!(!refused(&anyhow::anyhow!("{}", net::close_text(code))));
            assert!(!revoked(closed(code)));
        }
        assert!(!refused(&anyhow::anyhow!("KVM heartbeat timeout")));
        assert!(refused(&anyhow::anyhow!("permission revoked")));
        assert!(!revoked(None));
        assert!(!revoked(Some(ConnectionError::TimedOut)));
    }

    #[tokio::test]
    async fn kvm_snapshot_keeps_the_other_session_when_one_stops() {
        let _serial = super::super::TEST_SESSIONS.lock().await;
        use crate::rcy::{Scene, scene_active};
        let id = iroh::SecretKey::generate().public();
        let mut controller = Runtime::new(id);
        controller.set(RuntimePhase::Reconnecting);
        {
            let mut host = Runtime::new(id);
            assert_eq!(status_snapshot().phase, RuntimePhase::Standby);
            assert!(!scene_active(Scene::DormKvm));
            host.set(RuntimePhase::DormKvm);
            assert_eq!(status_snapshot().peer, Some(id.to_string()));
            assert_eq!(status_snapshot().phase, RuntimePhase::DormKvm);
            assert!(scene_active(Scene::DormKvm));
            host.set(RuntimePhase::PausedByDesktop);
            assert_eq!(status_snapshot().phase, RuntimePhase::PausedByDesktop);
            assert!(!scene_active(Scene::DormKvm));
        }
        assert_eq!(status_snapshot().phase, RuntimePhase::Reconnecting);
        assert!(!scene_active(Scene::DormKvm));
        controller.set(RuntimePhase::DormKvm);
        {
            let mut host = Runtime::new(id);
            host.set(RuntimePhase::DormKvm);
        }
        assert!(scene_active(Scene::DormKvm));
        drop(controller);
        assert!(!scene_active(Scene::DormKvm));
        assert_eq!(status_snapshot().phase, RuntimePhase::Stopped);
        assert_eq!(status_snapshot().peer, None);
    }
}
