//! Reliable messages take precedence over replaceable snapshots.
use crate::{
    protocol::ClientRole,
    runtime::{Action, Handle},
};
use axum::extract::ws::{Message, Utf8Bytes, WebSocket};
use futures_util::{SinkExt, StreamExt};
use tokio::sync::{Notify, mpsc, watch};
use uuid::Uuid;

/// Optional browser transport. One 'ready' admits the latest replaceable
/// snapshot. The first snapshot, command receipts, barriers, events and every
/// lockstep step use the reliable channel and never wait for a render.
pub(crate) const VIEWPORT_PROTOCOL: &str = "movara.viewport.v1";
/// A read-only display may also coalesce ordinary lockstep positions. The
/// controller, unsampled observers and recorded traffic still see each step.
pub(crate) const LATEST_VIEWPORT_PROTOCOL: &str = "movara.viewport.latest.v1";

pub(crate) struct Output {
    receipts: mpsc::Sender<Utf8Bytes>,
    slot: watch::Sender<Option<Utf8Bytes>>,
    pub sample_lockstep: bool,
}

impl Output {
    pub fn reliable(&self, bytes: Utf8Bytes) -> bool {
        // Invalidate any older ordinary frame before publishing the barrier.
        // This also prevents a stale frame from crossing Reset or Faulted.
        self.slot.send_replace(None);
        self.receipt(bytes)
    }

    pub fn receipt(&self, bytes: Utf8Bytes) -> bool {
        if let Err(error) = self.receipts.try_send(bytes) {
            eprintln!("Closing WebSocket output: {error}");
            return false;
        }
        true
    }

    pub fn latest(&self, bytes: Utf8Bytes) -> bool {
        self.slot.send(Some(bytes)).is_ok()
    }
}

pub(crate) async fn serve(
    socket: WebSocket,
    handle: Handle,
    role: ClientRole,
    ego_radius_m: Option<std::num::NonZeroU32>,
) {
    let id = Uuid::new_v4();
    let (receipts, mut frames) = mpsc::channel(128);
    let (slot, mut latest) = watch::channel(None);
    let sample_lockstep = socket
        .protocol()
        .is_some_and(|p| p == LATEST_VIEWPORT_PROTOCOL);
    let output = Output {
        receipts,
        slot,
        sample_lockstep,
    };
    if handle
        .tx
        .send(Action::Join {
            id,
            role,
            ego_radius_m,
            output,
        })
        .await
        .is_err()
    {
        return;
    }
    // Wait until the actor has registered the client. A close immediately
    // after upgrade must never overtake its Join on the priority channel.
    let Some(first) = frames.recv().await else {
        return;
    };
    // A socket may appear writable long after the browser main thread has
    // fallen behind. Keep just one credit, even across bursts of receipts.
    let viewport = sample_lockstep || socket.protocol().is_some_and(|p| p == VIEWPORT_PROTOCOL);
    let ready = Notify::new();
    let (mut writer, mut reader) = socket.split();
    let receive = async {
        while let Some(Ok(message)) = reader.next().await {
            let message = match message {
                Message::Text(text) if viewport && text.as_str() == "ready" => {
                    ready.notify_one();
                    continue;
                }
                Message::Text(text) => serde_json::from_str(&text).map_err(|e| e.to_string()),
                Message::Binary(_) => Err("Expected a JSON text frame".into()),
                Message::Close(_) => break,
                Message::Ping(_) | Message::Pong(_) => continue,
            };
            if handle.tx.send(Action::Input { id, message }).await.is_err() {
                break;
            }
        }
    };
    let send = async {
        if writer.send(Message::Text(first)).await.is_err() {
            return;
        }
        let mut pending = None;
        loop {
            // Re-check the priority queue after observing a slot update. A receipt
            // may have arrived between polling the two receivers.
            let frame = tokio::select! {
                biased;
                receipt = frames.recv() => match receipt {
                    Some(bytes) => bytes,
                    None => break,
                },
                changed = latest.changed() => {
                    if changed.is_err() { break; }
                    pending = latest.borrow_and_update().clone();
                    continue;
                }
                () = async { if viewport { ready.notified().await } }, if pending.is_some() => {
                    pending.take().unwrap()
                }
            };
            if writer.send(Message::Text(frame)).await.is_err() {
                break;
            }
        }
    };
    tokio::select! {
        _ = receive => (),
        _ = send => (),
        _ = handle.tx.closed() => (),
    }
    let _ = handle.departures.send(id);
}
