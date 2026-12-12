//! An optional, one-shot transfer requires both a live backend grant and
//! approval by the local user. No automatic clipboard monitoring or pasting.
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU8, Ordering},
    },
    thread::JoinHandle,
    time::Duration,
};

use anyhow::{Result, ensure};
use iroh::endpoint::{Connection, RecvStream};
use rc_proto::clipboard::{ClipOrder, encode_stream_header};
use tokio::{
    sync::{mpsc, oneshot, watch},
    time::timeout,
};

use super::{Channels, Input, ReadSelection, consent::approved};
use crate::proto::{AudioCfg, Msg, STREAM_CLIPBOARD};

async fn pause(input: &mpsc::Sender<Input>) -> Result<()> {
    let (reply, released) = oneshot::channel();
    input.send(Input::Pause(reply)).await?;
    released.await?;
    Ok(())
}

impl Channels {
    /// Stop admitting input before sending the barrier. The backend must
    /// release all held keys/buttons and confirm the release before the
    /// approval dialog can appear. A failed barrier ends the session.
    async fn confirm(&self, conn: &Connection, peer: &str, purpose: &'static str) -> Result<bool> {
        let _one_prompt = self.prompt.lock().await;
        self.output.block();
        if self.gate.enabled() {
            // A full queue is transient. The deadline covers both admission
            // and the backend's confirmation; on failure leave the gate shut.
            timeout(Duration::from_secs(2), pause(&self.input)).await??;
        }
        let grant = crate::wayland::unlocked().await? && approved(conn, peer, purpose).await;
        // Leave the gate closed while the window manager dismisses the dialog.
        tokio::time::sleep(Duration::from_millis(250)).await;
        ensure!(
            conn.close_reason().is_none() && crate::wayland::unlocked().await?,
            "desktop session ended"
        );
        self.key.store(true, Ordering::Release);
        self.output.resume();
        Ok(grant)
    }
}

struct Local {
    click: mpsc::Sender<()>,
    backend: mpsc::Sender<ReadSelection>,
    ready: Arc<AtomicBool>,
    gate: super::InputGate,
}

static LOCAL: Mutex<Option<Local>> = Mutex::new(None);

pub fn can_share_text() -> bool {
    LOCAL.lock().unwrap().as_ref().is_some_and(|s| {
        s.gate.enabled() && s.ready.load(Ordering::Acquire) && !s.backend.is_closed()
    })
}

pub fn share_text_once() -> bool {
    LOCAL.lock().unwrap().as_ref().is_some_and(|s| {
        s.gate.enabled()
            && s.ready.load(Ordering::Acquire)
            && !s.backend.is_closed()
            && s.click.try_send(()).is_ok()
    })
}

struct Registration;
impl Drop for Registration {
    fn drop(&mut self) {
        LOCAL.lock().unwrap().take();
    }
}

pub(super) type Offer = (u32, u32, u8, usize);

pub(super) fn supported(offer: Offer) -> bool {
    offer.0 != 0 && offer.2 == rc_viewer::clipboard::FORMAT_TEXT && (1..=65536).contains(&offer.3)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Decision {
    pub offer: Offer,
    pub allowed: bool,
    pub generation: u64,
}

pub(super) struct Transfer {
    decision: Decision,
    text: String,
}

/// QUIC delivers the offer and the uni stream independently. Never pair them
/// by arrival order. A rejected or superseded copy cannot authorize a body.
async fn permission(
    mut decisions: watch::Receiver<Option<Decision>>,
    offer: Offer,
) -> Option<Decision> {
    if !supported(offer) {
        return None;
    }
    loop {
        let current = *decisions.borrow_and_update();
        if let Some(d) = current
            && d.offer.0 >= offer.0
        {
            return (d.allowed && d.offer == offer).then_some(d);
        }
        decisions.changed().await.ok()?;
    }
}

async fn read_clip(
    stream: &mut RecvStream,
    mut decisions: watch::Receiver<Option<Decision>>,
) -> Option<Transfer> {
    let mut kind = [0];
    stream.read_exact(&mut kind).await.ok()?;
    // Audio/video are outbound at this endpoint. Reject an unsupported kind
    // without reading it as either a clipboard header or a clipboard payload.
    if kind[0] != STREAM_CLIPBOARD {
        return None;
    }
    let mut header = [0; 13];
    stream.read_exact(&mut header).await.ok()?;
    let offer = rc_proto::clipboard::decode_stream_header(&header);
    let decision = permission(decisions.clone(), offer).await?;
    if *decisions.borrow_and_update() != Some(decision) {
        return None;
    }
    let bytes = tokio::select! {
        biased;
        _ = decisions.changed() => return None,
        result = stream.read_to_end(offer.3) => result.ok()?,
    };
    if bytes.len() != offer.3 || bytes.contains(&0) || *decisions.borrow() != Some(decision) {
        return None;
    }
    Some(Transfer {
        decision,
        text: String::from_utf8(bytes).ok()?,
    })
}

/// The accept loop remains live during local consent, even with clipboard
/// disabled. Bounded readers, per-stream deadlines and a single completed
/// transfer keep the memory budget independent of the number of offers.
pub(super) async fn incoming(
    conn: &Connection,
    decisions: watch::Receiver<Option<Decision>>,
    sink: mpsc::Sender<Transfer>,
    enabled: bool,
    gate: &super::InputGate,
) -> Result<()> {
    let mut readers = tokio::task::JoinSet::new();
    loop {
        tokio::select! {
            biased;
            Some(done) = readers.join_next(), if !readers.is_empty() => { done?; }
            next = conn.accept_uni(), if readers.len() < 4 => {
                let mut stream=next?;
                if !enabled || !gate.enabled() {
                    let _=stream.stop(0u32.into());
                    continue;
                }
                let decisions=decisions.clone();
                let tx = sink.clone();
                let report = gate.clone();
                readers.spawn(async move {
                    match timeout(Duration::from_secs(5), read_clip(&mut stream, decisions)).await {
                        Ok(Some(copy)) => {
                            if tx.try_send(copy).is_err() {
                                report.reject("Clipboard busy. Please retry this transfer.".into());
                            }
                        }
                        _ => { let _ = stream.stop(0u32.into()); }
                    }
                });
            }
        }
    }
}

async fn send_once(
    conn: &Connection,
    ch: &Channels,
    backend: &mpsc::Sender<ReadSelection>,
    order: &mut ClipOrder,
) -> Result<()> {
    let (request, answer) = oneshot::channel();
    backend.try_send(request)?;
    let text = answer.await??;
    ensure!(
        (1..=65536).contains(&text.len()) && !text.contains('\0'),
        "expected 1-65536 bytes of UTF-8 text"
    );
    ensure!(
        crate::wayland::unlocked().await? && !backend.is_closed(),
        "clipboard permission ended"
    );
    let (seq, seen) = order.local_copy();
    let bytes = text.len() as u32;
    let format = rc_viewer::clipboard::FORMAT_TEXT;
    let mut stream = conn.open_uni().await?;
    ch.response
        .send(Msg::ClipOffer {
            seq,
            seen,
            format,
            bytes,
        })
        .await?;
    stream
        .write_all(&encode_stream_header(seq, seen, format, bytes))
        .await?;
    stream.write_all(text.as_bytes()).await?;
    stream.finish()?;
    Ok(())
}

pub(super) async fn clipboard(
    conn: &Connection,
    peer: &str,
    ch: &Channels,
    mut transfers: mpsc::Receiver<Transfer>,
    output: mpsc::Sender<String>,
    backend: mpsc::Sender<ReadSelection>,
) -> Result<()> {
    let (click, mut actions) = mpsc::channel(1);
    *LOCAL.lock().unwrap() = Some(Local {
        click,
        backend: backend.clone(),
        ready: ch.ready.clone(),
        gate: ch.gate.clone(),
    });
    let _registration = Registration;
    let mut order = ClipOrder::new(true);
    loop {
        tokio::select! {
            Some(()) = actions.recv() => {
                if !ch.gate.enabled() || backend.is_closed() || !ch.confirm(conn, peer, "Send the current text on your clipboard to this device once?").await? {
                    continue;
                }
                let result = timeout(Duration::from_secs(6), send_once(conn, ch, &backend, &mut order)).await;
                if !matches!(result, Ok(Ok(()))) {
                    crate::log!("clipboard transfer rejected, unavailable or timed out");
                }
            }
            Some(Transfer{decision,text}) = transfers.recv() => {
                let offer=decision.offer;
                if ch.permitted(decision.generation) && *ch.clips.borrow()==Some(decision)
                    && !output.is_closed() && order.apply(offer.0, offer.1)
                    && ch.confirm(conn, peer, "Replace your clipboard with the text offered by this device?").await?
                    && ch.gate.enabled() && output.try_send(text).is_ok()
                {
                    continue;
                }
                ch.response.send(Msg::VirtualDisplayError {
                    message: "Clipboard access was denied or the text could not be transferred.".into(),
                }).await?;
            }
        }
    }
}

/// Signal shutdown on every path, including cancellation of the surrounding
/// select. The playback/capture worker never blocks the async session thread.
struct AudioStop {
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Drop for AudioStop {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            tokio::task::spawn_blocking(move || {
                let _ = worker.join();
            });
        }
    }
}

pub(super) async fn audio(
    conn: &Connection,
    peer: &str,
    ch: &Channels,
    mut enabled: watch::Receiver<bool>,
    red: Arc<AtomicU8>,
) -> Result<()> {
    loop {
        enabled.wait_for(|on| *on).await?;
        while !ch.ready.load(Ordering::Acquire) && *enabled.borrow() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        if *enabled.borrow_and_update()
            && ch
                .confirm(
                    conn,
                    peer,
                    "Share the sound playing on this computer for this session?",
                )
                .await?
            && *enabled.borrow_and_update()
        {
            let mut audio = AudioStop {
                stop: Arc::default(),
                worker: None,
            };
            match crate::sound::capture(conn.clone(), audio.stop.clone(), red.clone()) {
                Ok(worker) => {
                    audio.worker = Some(worker);
                    loop {
                        tokio::select! {
                            result=enabled.wait_for(|on| !*on)=>{result?;break;}
                            _=tokio::time::sleep(Duration::from_millis(100))=>{
                                if audio.worker.as_ref().is_none_or(|w|w.is_finished()){break;}
                            }
                        }
                    }
                }
                Err(e) => crate::log!("system audio unavailable: {e:#}"),
            }
        }
        if *enabled.borrow_and_update() {
            // Reset the request as well as the viewer switch so retrying
            // always requires another explicit local grant.
            ch.audio.send_replace(false);
            ch.response
                .send(Msg::Audio(AudioCfg {
                    enabled: false,
                    ..Default::default()
                }))
                .await?;
            ch.gate
                .reject("Audio sharing was declined or the system monitor is unavailable.".into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn rejection_does_not_shift_the_next_transfer() {
        let (tx, rx) = watch::channel(None);
        let rejected = Decision {
            offer: (1, 0, 1, 64),
            allowed: false,
            generation: 0,
        };
        let accepted = Decision {
            offer: (2, 0, 1, 32),
            allowed: true,
            generation: 2,
        };
        tx.send_replace(Some(rejected));
        assert_eq!(permission(rx.clone(), rejected.offer).await, None);
        // The next data stream can arrive before its own control stream.
        let waiting = permission(rx.clone(), accepted.offer);
        tokio::pin!(waiting);
        tokio::select! {
            biased;
            _=&mut waiting=>panic!("authorized too early"),
            _=tokio::task::yield_now()=>{}
        }
        tx.send_replace(Some(accepted));
        assert_eq!(waiting.await, Some(accepted));
        for other in [
            rejected.offer,
            (2, 1, 1, 32),
            (2, 0, 1, 33),
            (2, 0, 2, 32),
            (2, 0, 1, 0),
            (2, 0, 1, 65537),
        ] {
            assert_eq!(permission(rx.clone(), other).await, None);
        }
        assert_eq!(permission(rx, accepted.offer).await, Some(accepted));
    }

    #[tokio::test]
    async fn pause_waits_for_both_queue_space_and_backend_release() {
        let (tx, mut rx) = mpsc::channel(1);
        assert!(tx.try_send(Input::Event(Msg::ReleaseAll)).is_ok());
        let barrier = pause(&tx);
        tokio::pin!(barrier);
        tokio::select! {
            biased;
            _=&mut barrier=>panic!("a full queue must not cancel a grant"),
            _=tokio::task::yield_now()=>{}
        }
        let _ = rx.recv().await;
        let ack = tokio::select! {
            _=&mut barrier=>panic!("must wait for release"),
            event=rx.recv()=>match event{Some(Input::Pause(ack))=>ack,_=>panic!("missing barrier")}
        };
        ack.send(()).unwrap();
        barrier.await.unwrap();
        drop(rx);
        assert!(pause(&tx).await.is_err());
    }
}
