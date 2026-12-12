//! Local, one-use desktop grants. A saved device alone never grants a screen.
use std::{
    sync::{Mutex, atomic::{AtomicBool, Ordering}},
    time::Duration,
};

use iroh::endpoint::Connection;
use tokio::sync::oneshot;

pub struct Request {
    pub peer: String,
    pub purpose: &'static str,
    pub reply: oneshot::Sender<bool>,
}

static LOBBY: AtomicBool = AtomicBool::new(false);
static REQUEST: Mutex<Option<Request>> = Mutex::new(None);

pub fn lobby_visible(visible: bool) {
    LOBBY.store(visible, Ordering::Release);
    if !visible {
        REQUEST.lock().unwrap().take();
    }
}

pub fn take_request() -> Option<Request> {
    REQUEST.lock().unwrap().take()
}

async fn ask(peer: &str, purpose: &'static str) -> bool {
    if LOBBY.load(Ordering::Acquire) {
        let (reply, answer) = oneshot::channel();
        {
            let mut pending = REQUEST.lock().unwrap();
            if pending.as_ref().is_some_and(|r| !r.reply.is_closed()) {
                return false;
            }
            *pending = Some(Request { peer: peer.to_owned(), purpose, reply });
        }
        return answer.await.unwrap_or(false);
    }

    // The foreground host has no lobby. Use the installed desktop's question
    // dialog, never a background default. Cancelling the future closes it.
    let text = format!("Device: {peer}\n\n{purpose}");
    let mut prompt = tokio::process::Command::new("zenity");
    prompt.args(["--question", "--no-markup", "--default-cancel", "--title=Remote Control", "--text", &text]);
    let mut child = match prompt.kill_on_drop(true).spawn() {
        Ok(child) => child,
        Err(_) => {
            crate::log!("desktop: local approval requires the lobby or zenity");
            return false;
        }
    };
    child.wait().await.is_ok_and(|status| status.success())
}

pub(super) async fn approved(conn: &Connection, peer: &str, purpose: &'static str) -> bool {
    tokio::select! {
        biased;
        _ = conn.closed() => false,
        a = tokio::time::timeout(Duration::from_secs(30), ask(peer, purpose)) => a.unwrap_or(false),
    }
}
