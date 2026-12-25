//! The lobby owns exactly one controller and one local SSH listener.
//! The default node and a custom-key lobby must never share a dial plan.
use super::{Config, ConfigCache, Scene};
use crate::{
    i18n::tr,
    term::{
        client::{self, NodeQuery},
        kvm, wsl,
    },
};
use anyhow::Result;
use iroh::EndpointId;
use std::{
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::{mpsc, oneshot};

#[derive(Default, Clone)]
pub(crate) struct Controls {
    pub kvm: bool,
    pub wsl: bool,
    pub has_wsl_peer: bool,
    // One per job, plus settings errors independent of their lifetimes.
    pub errors: [String; 3],
}

impl Controls {
    pub(crate) fn kvm_action(&self) -> &'static str {
        if self.kvm { tr("停用宿舍 KVM", "Disable Dorm KVM") } else { tr("启用宿舍 KVM", "Enable Dorm KVM") }
    }

    pub(crate) fn ssh_action(&self) -> &'static str {
        if !self.has_wsl_peer { tr("请先选择 WSL 设备", "Select a WSL peer first") }
        else if self.wsl { tr("停止 WSL 隧道", "Stop WSL tunnel") }
        else { tr("启动 WSL 隧道", "Start WSL tunnel") }
    }
}

static CONTROLS: Mutex<Option<Controls>> = Mutex::new(None);
static COMMANDS: Mutex<Option<mpsc::UnboundedSender<Command>>> = Mutex::new(None);

pub(crate) fn controls() -> Controls {
    CONTROLS.lock().unwrap().clone().unwrap_or_default()
}

enum Command {
    Toggle(Scene),
    Reload,
    Stop,
}

pub(crate) fn toggle(scene: Scene) {
    if let Some(tx) = COMMANDS.lock().unwrap().as_ref() {
        let _ = tx.send(Command::Toggle(scene));
    }
}

pub(crate) fn reload() {
    if let Some(tx) = COMMANDS.lock().unwrap().as_ref() {
        let _ = tx.send(Command::Reload);
    }
}

fn error(index: usize, message: String) {
    let mut guard = CONTROLS.lock().unwrap();
    let state = guard.get_or_insert_with(Default::default);
    if state.errors[index] == message {
        return;
    }
    if !message.is_empty() {
        crate::log!("rcY: {message}");
    }
    state.errors[index] = message;
    drop(guard);
    super::notify();
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Launch {
    Kvm(EndpointId),
    Ssh(EndpointId, SocketAddr),
}

impl Launch {
    fn plans(cfg: &Config) -> [Option<Self>; 2] {
        [
            cfg.kvm_auto_peer
                .parse()
                .ok()
                .filter(|_| cfg.kvm_enabled)
                .map(Self::Kvm),
            cfg.wsl_tunnel_peer
                .parse()
                .ok()
                .filter(|_| cfg.wsl_tunnel_enabled)
                .map(|id| Self::Ssh(id, cfg.wsl_listen)),
        ]
    }

    async fn run(self, key: PathBuf, query: NodeQuery, mut cancel: oneshot::Receiver<()>) -> Result<()> {
        let id = match self {
            Self::Kvm(id) | Self::Ssh(id, _) => id,
        };
        let index = usize::from(matches!(self, Self::Ssh(..)));
        // A node may take arbitrarily long to start after a service handoff.
        // Wait for this exact saved peer. A name must never select a replacement.
        loop {
            let found = tokio::select! {
                _ = &mut cancel => return Ok(()),
                ready = client::paired(query.clone(), id) => ready,
            };
            if found {
                break;
            }
            error(
                index,
                tr("等待本机节点或配对设备", "Waiting for node or paired device").into(),
            );
            tokio::select! {
                _ = &mut cancel => return Ok(()),
                _ = tokio::time::sleep(Duration::from_secs(2)) => {}
            }
        }
        error(index, String::new());
        match self {
            Self::Kvm(_) => {
                kvm::maintain(id, &key, query, async {
                    let _ = cancel.await;
                })
                .await
            }
            Self::Ssh(_, addr) => {
                let _link = super::scenes::Link::start(&key);
                tokio::select! {
                    _ = &mut cancel => Ok(()),
                    result = wsl::listener(id, addr, Some(query)) => result,
                }
            }
        }
    }
}

struct Job {
    plan: Launch,
    cancel: oneshot::Sender<()>,
    task: tokio::task::JoinHandle<()>,
}

impl Job {
    fn start(plan: Launch, index: usize, key: &Path, query: NodeQuery) -> Self {
        let (cancel, rx) = oneshot::channel();
        let key = key.to_owned();
        let task = tokio::task::spawn_local(async move {
            if let Err(e) = plan.run(key, query, rx).await {
                error(index, format!("{e:#}"));
            }
        });
        Self { plan, cancel, task }
    }

    async fn stop(self) {
        let _ = self.cancel.send(());
        if let Err(e) = self.task.await {
            crate::log!("rcY: scene worker: {e}");
        }
    }
}

pub(crate) struct SceneManager {
    commands: mpsc::UnboundedSender<Command>,
    worker: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl SceneManager {
    pub(crate) fn start(key: PathBuf, query: NodeQuery) -> Result<Arc<Self>> {
        let (commands, rx) = mpsc::unbounded_channel();
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
        let worker = std::thread::Builder::new().name("rcy-scenes".into()).spawn(move || {
            tokio::task::LocalSet::new().block_on(&rt, supervise(&key, query, rx));
            rt.shutdown_timeout(Duration::from_secs(2));
        })?;
        *COMMANDS.lock().unwrap() = Some(commands.clone());
        Ok(Arc::new(Self {
            commands,
            worker: Mutex::new(Some(worker)),
        }))
    }

    pub(crate) fn stop(&self) {
        let mut worker = self.worker.lock().unwrap();
        if let Some(handle) = worker.take() {
            *COMMANDS.lock().unwrap() = None;
            let _ = self.commands.send(Command::Stop);
            if handle.join().is_err() {
                crate::log!("rcY: scene manager panicked");
            }
        }
    }
}

impl Drop for SceneManager {
    fn drop(&mut self) {
        self.stop();
    }
}

async fn supervise(key: &Path, query: NodeQuery, mut commands: mpsc::UnboundedReceiver<Command>) {
    let mut jobs: [Option<Job>; 2] = [None, None];
    let mut cache = ConfigCache::default();
    let mut timer = tokio::time::interval(Duration::from_secs(1));
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        let command = tokio::select! {
            command = commands.recv() => command.unwrap_or(Command::Stop),
            _ = timer.tick() => Command::Reload,
        };
        let next = match command {
            Command::Stop => break,
            Command::Toggle(scene) => Config::update(key, |cfg| match scene {
                Scene::DormKvm => cfg.kvm_enabled = !cfg.kvm_enabled,
                Scene::WslSsh => cfg.wsl_tunnel_enabled = !cfg.wsl_tunnel_enabled,
                _ => {}
            })
            .map(Some),
            Command::Reload => cache.changed(key),
        };
        let (cfg, failure) = match next {
            Ok(None) => continue,
            Ok(Some(cfg)) => (cfg, None),
            Err(e) => {
                cache = ConfigCache::default();
                (Config::default(), Some(format!("{e:#}")))
            }
        };
        for (i, plan) in Launch::plans(&cfg).into_iter().enumerate() {
            // A permission refusal is terminal. Never re-arm a finished job
            // due to an unrelated edit or the next file metadata check.
            if jobs[i].as_ref().map(|job| job.plan) == plan {
                continue;
            }
            if let Some(old) = jobs[i].take() {
                old.stop().await;
            }
            error(i, String::new());
            if let Some(plan) = plan {
                jobs[i] = Some(Job::start(plan, i, key, query.clone()));
            }
        }
        let mut state = CONTROLS.lock().unwrap();
        let ctrl = state.get_or_insert_with(Default::default);
        ctrl.kvm = cfg.kvm_enabled;
        ctrl.has_wsl_peer = !cfg.wsl_tunnel_peer.is_empty();
        ctrl.wsl = ctrl.has_wsl_peer && cfg.wsl_tunnel_enabled;
        drop(state);
        error(2, failure.unwrap_or_default());
        super::notify();
    }
    for job in jobs.into_iter().flatten() {
        job.stop().await;
    }
    *CONTROLS.lock().unwrap() = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn cancellation_interrupts_discovery_and_a_phone_is_not_a_target() {
        let id = iroh::SecretKey::generate().public();
        let query: NodeQuery = Arc::new(move |_| Ok(format!("dev\t{id}\t1\t1\t-\tonline\t0\t0\t1\tphone\t-\t1\n")));
        assert!(!client::paired(query.clone(), id).await);
        let (stop, cancelled) = oneshot::channel();
        let worker = Launch::Kvm(id).run("custom/device.key".into(), query, cancelled);
        tokio::pin!(worker);
        assert!(tokio::time::timeout(Duration::from_millis(30), &mut worker).await.is_err());
        stop.send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(1), worker).await.unwrap().unwrap();
    }

    #[test]
    fn changes_only_restart_the_affected_scene() {
        let id = iroh::SecretKey::generate().public();
        let mut cfg = Config {
            kvm_enabled: true,
            kvm_auto_peer: id.to_string(),
            wsl_tunnel_peer: id.to_string(),
            ..Default::default()
        };
        let before = Launch::plans(&cfg);
        assert_eq!(before, [Some(Launch::Kvm(id)), Some(Launch::Ssh(id, cfg.wsl_listen))]);
        cfg.kvm_edge = super::super::Edge::Top;
        cfg.clipboard_mib = 128;
        assert_eq!(before, Launch::plans(&cfg));
        cfg.wsl_listen.set_port(2224);
        let after = Launch::plans(&cfg);
        assert_eq!(before[0], after[0]);
        assert_ne!(before[1], after[1]);
        cfg.wsl_tunnel_enabled = false;
        cfg.kvm_enabled = false;
        assert_eq!(Launch::plans(&cfg), [None, None]);
    }
}
