//! Local request/response between the lobby, the CLI and the node, as the
//! Windows named pipes do it: one request, one answer per connection. On the
//! Mac a Unix domain socket in the user's own temporary folder (only the
//! user can open it), named after the pipe's last path part.

use std::{
    io::{Read, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::PathBuf,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow};

#[derive(Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum Access {
    Admins,
    SessionUser,
    Owner,
}

const MAX_REQ_BYTES: usize = 4 * 1024 * 1024;

/// `\\.\pipe\remote-control-node` -> `$TMPDIR/remote-control-node.sock`.
fn socket_path(name: &str) -> PathBuf {
    let base = name.rsplit(['\\', '/']).next().unwrap_or(name);
    // `$TMPDIR` is per user (`/var/folders/…/T/`); sun_path holds 104 bytes.
    let dir = std::env::temp_dir();
    let p = dir.join(format!("{base}.sock"));
    if p.as_os_str().len() < 100 {
        p
    } else {
        PathBuf::from(format!("/tmp/{base}-{}.sock", unsafe { libc::getuid() }))
    }
}

/// Serves requests forever, each connection on a thread of its own.
pub fn serve(name: &str, _access: Access, handler: impl Fn(&str) -> String + Send + Sync + 'static) -> Result<()> {
    let path = socket_path(name);
    // A socket left by a process that ended: nobody answers on it.
    if path.exists() && UnixStream::connect(&path).is_err() {
        let _ = std::fs::remove_file(&path);
    }
    let listener = UnixListener::bind(&path).with_context(|| format!("bind {}", path.display()))?;
    unsafe {
        let c = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).unwrap_or_default();
        libc::chmod(c.as_ptr(), 0o600);
    }
    let handler = std::sync::Arc::new(handler);
    for conn in listener.incoming() {
        let Ok(mut s) = conn else { continue };
        let handler = handler.clone();
        let _ = std::thread::Builder::new().name("pipe-client".into()).spawn(move || {
            let _ = s.set_read_timeout(Some(Duration::from_secs(30)));
            let mut req = Vec::new();
            let mut buf = [0u8; 64 * 1024];
            // The client half-closes after its request.
            loop {
                match s.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        req.extend_from_slice(&buf[..n]);
                        if req.len() > MAX_REQ_BYTES {
                            return;
                        }
                    }
                    Err(_) => return,
                }
            }
            let resp = handler(String::from_utf8_lossy(&req).trim());
            let _ = s.write_all(resp.as_bytes());
            let _ = s.flush();
        });
    }
    Ok(())
}

/// Sends one request and returns the reply. Waits up to `wait` for the server.
pub fn call(name: &str, msg: &str, wait: Duration) -> Result<String> {
    let path = socket_path(name);
    let until = Instant::now() + wait;
    let mut s = loop {
        match UnixStream::connect(&path) {
            Ok(s) => break s,
            Err(e)
                if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted)
                    && Instant::now() < until =>
            {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) => return Err(anyhow!("{name}: {e}")),
        }
    };
    s.write_all(msg.as_bytes())?;
    s.shutdown(std::net::Shutdown::Write)?;
    let mut out = Vec::new();
    s.read_to_end(&mut out)?;
    if out.is_empty() {
        return Err(anyhow!("{name}: empty reply (connection closed)"));
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}
