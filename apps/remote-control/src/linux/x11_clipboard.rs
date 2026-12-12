//! CLIPBOARD only. No PRIMARY selection, polling of clipboard contents, or
//! implicit transfer: each message comes from a separate, local approval.
use std::time::{Duration, Instant};

use anyhow::{Result, bail, ensure};
use tokio::sync::mpsc::Receiver;
use x11rb::{
    connection::Connection,
    protocol::{
        Event,
        xproto::{ConnectionExt as _, CreateWindowAux, WindowClass},
    },
    rust_connection::RustConnection,
};

use crate::host::ReadSelection;

const LIMIT: usize = 64 * 1024;

pub(super) struct Clipboard {
    incoming: Receiver<String>,
    outgoing: Receiver<ReadSelection>,
    // The selection owner must stay alive while local applications paste.
    owner: Option<arboard::Clipboard>,
}

impl Clipboard {
    pub fn new(incoming: Receiver<String>, outgoing: Receiver<ReadSelection>) -> Self {
        Self { incoming, outgoing, owner: None }
    }

    pub fn service(&mut self, allowed: impl Fn() -> Result<()>) -> Result<()> {
        if let Ok(text) = self.incoming.try_recv() {
            ensure!((1..=LIMIT).contains(&text.len()) && !text.contains('\0'), "invalid clipboard text");
            allowed()?;
            if self.owner.is_none() {
                self.owner = Some(arboard::Clipboard::new()?);
            }
            allowed()?;
            if let Some(owner) = &mut self.owner {
                owner.set_text(text)?;
            }
        }
        if let Ok(reply) = self.outgoing.try_recv() && !reply.is_closed() {
            allowed()?;
            let text = read_text(|| {
                ensure!(!reply.is_closed(), "clipboard request cancelled");
                allowed()
            });
            allowed()?;
            let _ = reply.send(text);
        }
        Ok(())
    }
}

// Ask for at most one bounded UTF8_STRING. A private requestor window and
// connection make cancellation close the transfer, including INCR offers.
fn read_text(allowed: impl Fn() -> Result<()>) -> Result<String> {
    let (conn, screen) = RustConnection::connect(None)?;
    let root = conn.setup().roots[screen].root;
    let clipboard = conn.intern_atom(false, b"CLIPBOARD")?.reply()?.atom;
    let utf8 = conn.intern_atom(false, b"UTF8_STRING")?.reply()?.atom;
    let property = conn.intern_atom(false, b"RC_REQUESTED_TEXT")?.reply()?.atom;
    let owner = conn.get_selection_owner(clipboard)?.reply()?.owner;
    ensure!(owner != 0, "no X11 clipboard owner");
    let window = conn.generate_id()?;
    conn.create_window(0, window, root, 0, 0, 1, 1, 0, WindowClass::INPUT_ONLY, 0, &CreateWindowAux::new())?.check()?;
    allowed()?;
    conn.convert_selection(window, clipboard, utf8, property, x11rb::CURRENT_TIME)?.check()?;
    let deadline = Instant::now() + Duration::from_millis(500);
    while Instant::now() < deadline {
        allowed()?;
        match conn.poll_for_event()? {
            Some(Event::SelectionNotify(event))
                if event.requestor == window && event.selection == clipboard && event.target == utf8 => {
                ensure!(event.property == property, "no UTF-8 clipboard text");
                let data = conn.get_property(true, window, property, utf8, 0, (LIMIT / 4) as u32)?.reply()?;
                ensure!(data.type_ == utf8 && data.format == 8 && data.bytes_after == 0
                    && (1..=LIMIT).contains(&data.value.len()) && !data.value.contains(&0),
                    "invalid or oversized X11 clipboard text");
                ensure!(conn.get_selection_owner(clipboard)?.reply()?.owner == owner, "clipboard owner changed");
                return String::from_utf8(data.value).map_err(|_| anyhow::anyhow!("invalid UTF-8 clipboard text"));
            }
            None => std::thread::sleep(Duration::from_millis(2)),
            _ => {}
        }
    }
    bail!("X11 clipboard request timed out")
}
