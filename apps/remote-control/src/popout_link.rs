//! Private parent → child continuation, carried only by the child's inherited stdin.
//! Local hints choose what to ask for. Authentication and output validation stay on the host.
use std::{io::{BufRead, Read, Write}, process::ChildStdin, sync::{Arc, LazyLock, Mutex, Weak, mpsc}};
use anyhow::Result;
use serde::{Deserialize, Serialize};

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Mode {
    #[default] Waiting,
    Ordinary,
    Private(String),
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Scope {
    pub mode: Mode,
    pub targets: Vec<String>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Update { revision: u64, scope: Scope }
const MAX_RECORD: usize = 64 * 1024;

#[derive(Default)]
struct Parent { last: Update, pipes: Vec<Weak<mpsc::Sender<Update>>> }
static PARENT: LazyLock<Mutex<Parent>> = LazyLock::new(Default::default);
static CHILD: LazyLock<Mutex<Option<Update>>> = LazyLock::new(Default::default);
static CHILD_ENDED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub(crate) fn ended() -> bool { CHILD_ENDED.load(std::sync::atomic::Ordering::Acquire) }

// Keep the pipe alive exactly as long as the tracked child. The UI never writes/block-waits on a pipe.
pub(crate) struct Pipe(#[allow(dead_code)] Arc<mpsc::Sender<Update>>);
pub(crate) fn writer(mut stdin: ChildStdin) -> Result<Pipe> {
    let (tx, rx) = mpsc::channel::<Update>();
    std::thread::Builder::new().name("popout-state-writer".into()).spawn(move || {
        for update in rx {
            let Ok(record) = serde_json::to_vec(&update) else { break };
            if record.len() >= MAX_RECORD || stdin.write_all(&record).and_then(|()| stdin.write_all(b"\n")).is_err() { break; }
        }
    })?;
    let tx = Arc::new(tx);
    let mut p = PARENT.lock().unwrap();
    let _ = tx.send(p.last.clone());
    p.pipes.push(Arc::downgrade(&tx));
    Ok(Pipe(tx))
}

pub(crate) fn publish(scope: Scope, confirmation: bool) {
    let mut p = PARENT.lock().unwrap();
    if !confirmation && p.last.scope == scope { return; }
    p.last.revision += 1;
    p.last.scope = scope;
    let update = p.last.clone();
    p.pipes.retain(|w| w.upgrade().is_some_and(|tx| tx.send(update.clone()).is_ok()));
}

pub(crate) fn start_reader() -> Result<()> {
    std::thread::Builder::new().name("popout-state-reader".into()).spawn(|| {
        let mut input = std::io::stdin().lock();
        let mut record = Vec::new();
        loop {
            record.clear();
            if !matches!(input.by_ref().take(MAX_RECORD as u64).read_until(b'\n', &mut record), Ok(n) if n > 0 && n < MAX_RECORD && record.last() == Some(&b'\n')) { break; }
            let Ok(update) = serde_json::from_slice::<Update>(&record) else { break };
            if matches!(&update.scope.mode, Mode::Private(g) if g.parse::<iroh::EndpointId>().is_err()) { break; }
            let mut latest = CHILD.lock().unwrap();
            if latest.as_ref().is_some_and(|p| p.revision >= update.revision) { continue; }
            *latest = Some(update);
        }
        // Never interpret a broken parent pipe as permission to use an ordinary session.
        *CHILD.lock().unwrap() = None;
        CHILD_ENDED.store(true, std::sync::atomic::Ordering::Release);
    })?;
    Ok(())
}

pub(crate) fn revision() -> u64 { CHILD.lock().unwrap().as_ref().map_or(0, |u| u.revision) }

fn next_for(u: &Update, after: u64, target: &str) -> Option<(u64, Option<String>)> {
    if u.revision <= after || target.is_empty() || !u.scope.targets.iter().any(|id| id == target) { return None }
    match &u.scope.mode {
        Mode::Waiting => None,
        Mode::Ordinary => Some((u.revision, None)),
        Mode::Private(g) => Some((u.revision, Some(g.clone()))),
    }
}
pub(crate) fn next(after: u64, target: &str) -> Option<(u64, Option<String>)> {
    CHILD.lock().unwrap().as_ref().and_then(|u| next_for(u, after, target))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn popout_one_child_receives_private_and_ordinary_authorizations_on_the_same_pipe() {
        const NAME: &str = "popout_link::tests::popout_one_child_receives_private_and_ordinary_authorizations_on_the_same_pipe";
        const CHILD_TEST: &str = "RC_TEST_POPOUT_PIPE_CHILD";
        if std::env::var_os(CHILD_TEST).is_some() {
            start_reader().unwrap();
            let mut rev = 0;
            for private in [true, false] {
                let start = std::time::Instant::now();
                let (n, grant) = loop {
                    if let Some(result) = next(rev, "v2") { break result; }
                    assert!(start.elapsed().as_secs() < 8, "scope was not received");
                    std::thread::sleep(std::time::Duration::from_millis(10));
                };
                assert_eq!(grant.is_some(), private);
                println!("POPOUT_ACK:{}", std::process::id());
                std::io::stdout().flush().unwrap();
                rev = n;
            }
            return;
        }
        use std::process::{Command, Stdio};
        let mut child = Command::new(std::env::current_exe().unwrap()).args(["--exact", NAME, "--nocapture"])
            .env(CHILD_TEST, "1").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let pipe = writer(child.stdin.take().unwrap()).unwrap();
        let stdout = child.stdout.take().unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for l in std::io::BufReader::new(stdout).lines().map_while(std::result::Result::ok) {
                if let Some((_, pid)) = l.split_once("POPOUT_ACK:") { let _ = tx.send(pid.to_owned()); }
            }
        });
        let ticket = iroh::SecretKey::generate().public().to_string();
        for mode in [Mode::Private(ticket), Mode::Ordinary] {
            publish(Scope { mode, targets: vec!["v2".into()] }, true);
            assert_eq!(rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap(), child.id().to_string());
        }
        drop(pipe);
        assert!(child.wait().unwrap().success());
    }

    #[test]
    fn popout_scope_never_unparks_a_removed_or_unauthorized_target() {
        let u = |revision, mode, ids: &[&str]| Update { revision, scope: Scope {
            mode, targets: ids.iter().map(|x| (*x).into()).collect()
        }};
        let on = u(2, Mode::Private("ticket".into()), &["virt"]);
        assert_eq!(next_for(&on, 1, "virt"), Some((2,Some("ticket".into()))));
        assert_eq!(next_for(&on, 1, "physical"), None);
        assert_eq!(next_for(&on, 2, "virt"), None);
        assert_eq!(next_for(&u(3, Mode::Waiting, &["virt"]), 2, "virt"), None);
        let off = u(4, Mode::Ordinary, &["physical", "virt"]);
        assert_eq!(next_for(&off, 2, "physical"), Some((4,None)));
        assert_eq!(next_for(&off, 2, "removed"), None);
    }
}
