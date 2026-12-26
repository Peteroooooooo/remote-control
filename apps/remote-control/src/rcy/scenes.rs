//! Process-local activity is published over the node's local IPC only.
//! A report is advisory (display and pausing), never an access grant.
use super::{STATUS, Scene};
use crate::term::kvm::{self, RuntimeSnapshot};
use anyhow::{Result, ensure};
use iroh::EndpointId;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{LazyLock, Mutex, mpsc},
    time::{Duration, Instant},
};

const EXPIRE: Duration = Duration::from_secs(6);
const VIDEO: u8 = 1 << Scene::RemoteDesktop as u8;

#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Report {
    pub mask: u8,
    pub desktops: BTreeSet<EndpointId>,
    // Older reporters did not distinguish inbound from outbound desktops.
    pub hosting: Option<bool>,
    /// Only the node can supply connectivity on a lobby snapshot.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub relay_connected: Option<bool>,
    pub kvm: RuntimeSnapshot,
    pub kvm_links: kvm::arbitration::Links,
}

impl Report {
    fn local() -> Self {
        let (desktops, hosting) = kvm::desktop_peers();
        let mut mask = STATUS.lock().unwrap().mask();
        if !desktops.is_empty() {
            mask |= VIDEO;
        }
        Self {
            mask,
            desktops,
            hosting: Some(hosting),
            relay_connected: None,
            kvm: kvm::status_snapshot(),
            kvm_links: kvm::arbitration::local(),
        }
    }

    fn is_hosting(&self) -> bool {
        // Retain v1's conservative pause only for legacy IPC snapshots.
        self.hosting.unwrap_or(self.mask & VIDEO != 0 || !self.desktops.is_empty())
    }

    fn add(&mut self, other: &Self) {
        self.hosting = Some(self.is_hosting() || other.is_hosting());
        self.mask |= other.mask;
        self.desktops.extend(&other.desktops);
        self.kvm_links.add(&other.kvm_links);
        if other.kvm.rank() > self.kvm.rank() {
            self.kvm.clone_from(&other.kvm);
        }
    }

    fn activity_changed(&self, other: &Self) -> bool {
        self.mask != other.mask
            || self.desktops != other.desktops
            || self.hosting != other.hosting
            || self.kvm.phase != other.kvm.phase
            || self.kvm.peer != other.kvm.peer
            || self.kvm.reciprocal != other.kvm.reciprocal
            || self.kvm.secure_input != other.kvm.secure_input
            || self.kvm.legacy_inbound != other.kvm.legacy_inbound
            || self.kvm_links != other.kvm_links
    }
}

#[derive(Default)]
pub(crate) struct Hub(BTreeMap<u32, (Instant, Report)>);

impl Hub {
    pub(crate) fn snapshot(&mut self, requester: Option<u32>) -> Report {
        let mut report = if requester == Some(std::process::id()) {
            Report::default()
        } else {
            Report::local()
        };
        self.0.retain(|_, (seen, _)| seen.elapsed() < EXPIRE);
        for (&pid, (_, other)) in &self.0 {
            if requester != Some(pid) {
                report.add(other);
            }
        }
        report
    }

    pub(crate) fn exchange(&mut self, pid: u32, data: &str) -> Result<(String, bool)> {
        ensure!(pid > 0 && data.len() <= 16384, crate::i18n::tr("场景报告无效", "Invalid scene report"));
        let mut changed = false;
        self.0.retain(|_, (seen, _)| seen.elapsed() < EXPIRE);
        if pid != std::process::id() {
            if data == "-" {
                changed = self.0.remove(&pid).is_some();
            } else {
                ensure!(
                    self.0.len() < 64 || self.0.contains_key(&pid),
                    "too many scene reporters"
                );
                let report = serde_json::from_str::<Report>(data)?;
                ensure!(report.desktops.len() <= 64 && report.kvm_links.valid() && report.mask <= 15, crate::i18n::tr("场景报告无效", "Invalid scene report"));
                changed = self.0.get(&pid).is_none_or(|(_, old)| old.activity_changed(&report));
                self.0.insert(pid, (Instant::now(), report));
            }
        }
        Ok((serde_json::to_string(&self.snapshot(Some(pid)))?, changed))
    }
}

static REMOTE: LazyLock<Mutex<Report>> = LazyLock::new(Default::default);

pub(crate) fn update(report: Report) {
    let changed = {
        let mut remote = REMOTE.lock().unwrap();
        let changed = remote.activity_changed(&report);
        *remote = report;
        changed
    };
    if changed {
        super::notify();
    }
}

pub(super) fn remote_mask() -> u8 {
    REMOTE.lock().unwrap().mask
}

pub(crate) fn status() -> RuntimeSnapshot {
    let local = kvm::status_snapshot();
    let remote = REMOTE.lock().unwrap();
    if local.rank() < remote.kvm.rank() {
        remote.kvm.clone()
    } else {
        local
    }
}

pub(crate) fn query() -> Result<Report> {
    let response = crate::node::call_here("rcy-status")?;
    let data = response
        .strip_prefix("ok\t")
        .ok_or_else(|| anyhow::anyhow!("rcY status unavailable"))?;
    Ok(serde_json::from_str(data)?)
}

// One worker while this process owns a viewer, KVM or SSH session. Never
// block the input path on a pipe call. A crashed reporter expires at the node.
#[derive(Default)]
struct Worker {
    users: usize,
    wake: Option<mpsc::SyncSender<()>>,
}
static WORKER: Mutex<Worker> = Mutex::new(Worker { users: 0, wake: None });

pub(crate) struct Link;

pub(crate) fn wake() {
    if let Some(tx) = &WORKER.lock().unwrap().wake {
        let _ = tx.try_send(());
    }
}

impl Link {
    pub(crate) fn start(key: &std::path::Path) -> Option<Self> {
        // The public pipe is for the default profile. Custom profile nodes
        // supply their own snapshots and share the in-process VIDEO watch.
        if key != crate::net::default_key_path() {
            return None;
        }
        let mut worker = WORKER.lock().unwrap();
        if worker.wake.is_none() {
            let (tx, rx) = mpsc::sync_channel(1);
            if let Err(e) = std::thread::Builder::new()
                .name("rcy-scene-ipc".into())
                .spawn(move || run(rx))
            {
                crate::log!("rcY: could not publish scenes: {e}");
                return None;
            }
            worker.wake = Some(tx);
        }
        worker.users += 1;
        if let Some(tx) = &worker.wake {
            let _ = tx.try_send(());
        }
        Some(Link)
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        let mut worker = WORKER.lock().unwrap();
        worker.users -= 1;
        if let Some(tx) = &worker.wake {
            let _ = tx.try_send(());
        }
    }
}

fn run(rx: mpsc::Receiver<()>) {
    let pid = std::process::id();
    loop {
        let stopping = WORKER.lock().unwrap().users == 0;
        let payload = if stopping {
            "-".into()
        } else {
            serde_json::to_string(&Report::local()).unwrap_or_default()
        };
        let request = format!("rcy-scenes\t{pid}\t{payload}");
        if let Ok(reply) = crate::node::call_here_with_wait(&request, Duration::from_millis(500))
            && let Some(data) = reply.strip_prefix("ok\t")
            && let Ok(report) = serde_json::from_str::<Report>(data)
        {
            let hosting = report.is_hosting();
            kvm::remote_desktop((report.desktops, hosting));
            kvm::arbitration::remote(report.kvm_links);
        }
        if stopping {
            let mut worker = WORKER.lock().unwrap();
            if worker.users == 0 {
                worker.wake = None;
                kvm::remote_desktop(Default::default());
                kvm::arbitration::remote(Default::default());
                return;
            }
            continue;
        }
        let _ = rx.recv_timeout(Duration::from_secs(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_reports_preserve_host_direction_without_breaking_legacy_json() {
        let legacy = serde_json::from_str::<Report>(&format!(r#"{{"mask":{VIDEO},"desktops":[]}}"#)).unwrap();
        assert!(legacy.is_hosting());
        let viewer = Report { mask: VIDEO, hosting: Some(false), ..Default::default() };
        let mut merged = Report::default();
        merged.add(&viewer);
        assert!(!merged.is_hosting());
        merged.add(&Report { hosting: Some(true), ..Default::default() });
        assert!(merged.is_hosting() && merged.activity_changed(&viewer));
        assert!(serde_json::from_str::<Report>(&serde_json::to_string(&merged).unwrap()).unwrap().is_hosting());
    }

    #[test]
    fn reports_are_local_only_deduplicated_and_expire_after_a_crash() {
        let mut hub = Hub::default();
        let a = std::process::id().wrapping_add(42);
        let b = a.wrapping_add(1);
        let peer = iroh::SecretKey::generate().public();
        let report = Report {
            mask: VIDEO,
            desktops: [peer].into_iter().collect(),
            ..Default::default()
        };
        let json = serde_json::to_string(&report).unwrap();
        assert!(hub.exchange(a, &json).unwrap().1);
        assert!(!hub.exchange(a, &json).unwrap().1);
        assert!(!hub.snapshot(Some(a)).desktops.contains(&peer));
        assert!(hub.snapshot(Some(b)).desktops.contains(&peer));
        hub.0.get_mut(&a).unwrap().0 -= EXPIRE;
        assert!(!hub.snapshot(Some(b)).desktops.contains(&peer));
        assert!(hub.exchange(a, &json).unwrap().1);
        assert!(hub.exchange(a, "-").unwrap().1);
        assert!(!hub.snapshot(Some(b)).desktops.contains(&peer));
        assert!(hub.exchange(0, &json).is_err());
        assert!(hub.exchange(b, &"x".repeat(16385)).is_err());
    }
}
