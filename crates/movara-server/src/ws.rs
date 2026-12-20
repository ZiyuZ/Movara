//! Each socket has one bounded output queue. Reads continue during network backpressure.
use crate::{
    protocol::ClientRole,
    runtime::{Action, Handle},
};
use axum::extract::ws::{Message, WebSocket};
use futures_util::{SinkExt, StreamExt};
use tokio::sync::mpsc;
use uuid::Uuid;

pub(crate) async fn serve(socket: WebSocket, handle: Handle, role: ClientRole) {
    let id = Uuid::new_v4();
    let (output, mut frames) = mpsc::channel(32);
    if handle
        .tx
        .send(Action::Join { id, role, output })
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
    let (mut writer, mut reader) = socket.split();
    let receive = async {
        while let Some(Ok(message)) = reader.next().await {
            let message = match message {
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
        while let Some(frame) = frames.recv().await {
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
