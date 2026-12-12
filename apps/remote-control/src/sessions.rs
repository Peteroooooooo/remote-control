//! Connections shared by desktop, terminal and file sessions. A host stop
//! or permission revocation must close all of them, even without a UI.
use crate::net;
use iroh::endpoint::Connection;

pub(crate) static SESSIONS: std::sync::Mutex<Vec<Connection>> = std::sync::Mutex::new(Vec::new());

/// Closes every session with `code` (`net::CLOSE_*`), so viewers
/// learn why at once instead of at the idle timeout.
pub fn close_sessions(code: u32) {
    let reason: &[u8] = match code {
        net::CLOSE_SHUTDOWN => b"restarting or shutting down",
        net::CLOSE_DISCONNECTED => b"disconnected on the host",
        _ => b"host stopped",
    };
    for c in SESSIONS.lock().unwrap().drain(..) {
        c.close(code.into(), reason);
    }
}

pub fn session_count() -> usize {
    SESSIONS.lock().unwrap().len()
}

/// A shell, command or copy (`term`) counts as a session: 【断开】 and going away end it too.
pub fn track(conn: &Connection) {
    SESSIONS.lock().unwrap().push(conn.clone());
}

pub fn remove(conn: &Connection) -> bool {
    let mut sessions = SESSIONS.lock().unwrap();
    // A pooled connection may serve multiple streams. Only this use ended.
    if let Some(index) = sessions.iter().position(|c| c.stable_id() == conn.stable_id()) {
        sessions.swap_remove(index);
    }
    sessions.is_empty()
}
