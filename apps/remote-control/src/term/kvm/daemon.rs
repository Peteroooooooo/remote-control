//! Only the controller dials. A listening host returns its admission slot on
//! disconnect and lets the next connection go through normal admission again.
use super::{
    Config, Network, SessionEnd, client,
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum RuntimePhase {
    #[default]
    Stopped,
    Standby,
    Reconnecting,
    DormKvm,
    PausedByDesktop,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct RuntimeSnapshot {
    pub phase: RuntimePhase,
    #[cfg_attr(not(test), allow(dead_code))]
    pub peer: Option<String>,
}

// A lobby can serve an incoming session while its own controller is asleep.
// Each registration owns a distinct Arc, even for the same paired device.
static RUNTIMES: Mutex<Vec<(Arc<str>, RuntimePhase)>> = Mutex::new(Vec::new());

pub(crate) fn status_snapshot() -> RuntimeSnapshot {
    let runtimes = RUNTIMES.lock().unwrap();
    let current = runtimes.iter().max_by_key(|(_, phase)| match phase {
        RuntimePhase::DormKvm => 4,
        RuntimePhase::PausedByDesktop => 3,
        RuntimePhase::Standby => 2,
        RuntimePhase::Reconnecting => 1,
        RuntimePhase::Stopped => 0,
    });
    current.map_or_else(RuntimeSnapshot::default, |(peer, phase)| RuntimeSnapshot {
        phase: *phase,
        peer: Some(peer.to_string()),
    })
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
        RUNTIMES.lock().unwrap().push((peer.clone(), phase));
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

    pub(super) fn set(&mut self, phase: RuntimePhase) {
        if self.phase == phase {
            return;
        }
        self.phase = phase;
        let mut runtimes = RUNTIMES.lock().unwrap();
        if let Some(entry) = runtimes.iter_mut().find(|(peer, _)| Arc::ptr_eq(peer, &self.peer)) {
            entry.1 = phase;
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
const REFUSALS: [u32; 3] = [net::CLOSE_DENIED, net::CLOSE_NOT_MET, net::CLOSE_DISCONNECTED];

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

pub(super) async fn maintain(id: EndpointId) -> Result<()> {
    let mut runtime = Runtime::new(id);
    let mut backoff = Backoff::default();
    loop {
        let key = net::default_key_path();
        let cfg = Config::load(&key)?;
        if !cfg.kvm_enabled {
            return Ok(());
        }
        let mut candidates = client::kvm_candidates(id).await.unwrap_or_default();
        if !candidates.is_empty() && let Some(network) = Network::refresh(&cfg, None).await {
            candidates.retain(|addr| network.local(addr.ip()));
        } else {
            candidates.clear();
        }
        if !candidates.is_empty() {
            let open = Open::basic(What::KvmInput, std::env::consts::OS.into(), String::new());
            match timeout(Duration::from_secs(30), client::kvm_direct(id, open, &candidates)).await {
                Ok(Ok(session)) => {
                    runtime.set(RuntimePhase::Standby);
                    let end = super::run(
                        &mut runtime,
                        &session.conn,
                        session.send,
                        session.recv,
                        &key,
                        session.kvm_host_mac,
                        false,
                        false,
                    )
                    .await;
                    // A stream read or write may notice the close before closed() wins select.
                    let stop = matches!(end, Ok(SessionEnd::Disabled)) || revoked(session.conn.close_reason());
                    client::bye(&session.conn, &session.ep).await;
                    if stop {
                        return Ok(());
                    }
                    if let Err(err) = end
                        && err.is::<super::InputUnavailable>()
                    {
                        return Err(err);
                    }
                }
                Ok(Err(err)) if refused(&err) => return Ok(()),
                Ok(Err(err)) if err.to_string() == "peer does not support Dorm KVM v1" => return Err(err),
                _ => {}
            }
        }
        runtime.set(RuntimePhase::Reconnecting);
        runtime.first_heartbeat = None;
        sleep(backoff.next_delay(std::mem::take(&mut runtime.online))).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn kvm_snapshot_keeps_the_other_session_when_one_stops() {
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
