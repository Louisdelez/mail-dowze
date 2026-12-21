//! Relais entre le téléphone (app web) et l'ordinateur de la même personne.
//!
//! Le serveur ne fait que transmettre : le contenu est chiffré de bout en bout entre le téléphone et
//! l'ordinateur (clés P-256 échangées par le QR code de l'ordinateur), il ne peut pas le lire.
//!
//! Messages (texte JSON) :
//! - ordinateur → serveur : `{"type":"ordinateur","nom","cle"}` d'abord, puis
//!   `{"type":"message","canal","donnees"}` et `{"type":"fermer","canal"}` ;
//! - serveur → ordinateur : `{"type":"bienvenue","ordinateur"}`, `{"type":"ouvert","canal"}`,
//!   `{"type":"message","canal","donnees"}`, `{"type":"ferme","canal"}` ;
//! - téléphone → serveur : `{"donnees"}` ;
//! - serveur → téléphone : `{"type":"etat","present"}`, `{"type":"message","donnees"}`.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::response::Response;
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use uuid::Uuid;

use crate::AppState;
use crate::comptes::{Kind, Session, same_origin};
use crate::error::{AppError, AppResult};

/// Un message chiffré : assez pour du texte et des aperçus, pas pour une boîte entière.
const MESSAGE_MAX: usize = 4 * 1024 * 1024;
/// Téléphones ouverts en même temps sur un ordinateur.
const DEVICES_MAX: usize = 12;
const PING: Duration = Duration::from_secs(25);

enum Out {
    Text(String),
    Close,
}

type Sender = UnboundedSender<Out>;

#[derive(Default)]
struct Slot {
    computer: Option<(u64, Sender)>,
    devices: HashMap<u64, Sender>,
}

#[derive(Default)]
pub struct Hub {
    slots: Mutex<HashMap<Uuid, Slot>>,
    next: AtomicU64,
}

fn text(value: Value) -> Out {
    Out::Text(value.to_string())
}

impl Hub {
    fn slots(&self) -> std::sync::MutexGuard<'_, HashMap<Uuid, Slot>> {
        self.slots.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn id(&self) -> u64 {
        self.next.fetch_add(1, Ordering::Relaxed) + 1
    }

    pub fn is_online(&self, computer: Uuid) -> bool {
        self.slots()
            .get(&computer)
            .is_some_and(|s| s.computer.is_some())
    }

    /// Coupe un ordinateur déconnecté du compte, et les téléphones ouverts sur lui.
    pub fn drop_computer(&self, computer: Uuid) {
        if let Some(slot) = self.slots().remove(&computer) {
            if let Some((_, sender)) = slot.computer {
                let _ = sender.send(Out::Close);
            }
            for sender in slot.devices.values() {
                let _ = sender.send(Out::Close);
            }
        }
    }

    fn attach_computer(&self, computer: Uuid, connection: u64, sender: Sender) {
        let mut slots = self.slots();
        let slot = slots.entry(computer).or_default();
        if let Some((_, old)) = slot.computer.replace((connection, sender.clone())) {
            let _ = old.send(Out::Close);
        }
        for (channel, device) in &slot.devices {
            let _ = sender.send(text(json!({ "type": "ouvert", "canal": channel })));
            let _ = device.send(text(json!({ "type": "etat", "present": true })));
        }
    }

    fn detach_computer(&self, computer: Uuid, connection: u64) {
        let mut slots = self.slots();
        let Some(slot) = slots.get_mut(&computer) else {
            return;
        };
        if slot
            .computer
            .as_ref()
            .is_some_and(|(c, _)| *c == connection)
        {
            slot.computer = None;
            for device in slot.devices.values() {
                let _ = device.send(text(json!({ "type": "etat", "present": false })));
            }
            if slot.devices.is_empty() {
                slots.remove(&computer);
            }
        }
    }

    fn attach_device(&self, computer: Uuid, channel: u64, sender: Sender) -> bool {
        let mut slots = self.slots();
        let slot = slots.entry(computer).or_default();
        if slot.devices.len() >= DEVICES_MAX {
            return false;
        }
        let present = slot.computer.is_some();
        if let Some((_, pc)) = &slot.computer {
            let _ = pc.send(text(json!({ "type": "ouvert", "canal": channel })));
        }
        let _ = sender.send(text(json!({ "type": "etat", "present": present })));
        slot.devices.insert(channel, sender);
        true
    }

    fn detach_device(&self, computer: Uuid, channel: u64) {
        let mut slots = self.slots();
        let Some(slot) = slots.get_mut(&computer) else {
            return;
        };
        slot.devices.remove(&channel);
        if let Some((_, pc)) = &slot.computer {
            let _ = pc.send(text(json!({ "type": "ferme", "canal": channel })));
        } else if slot.devices.is_empty() {
            slots.remove(&computer);
        }
    }

    fn to_computer(&self, computer: Uuid, channel: u64, data: Value) -> bool {
        let slots = self.slots();
        match slots.get(&computer).and_then(|s| s.computer.as_ref()) {
            Some((_, pc)) => pc
                .send(text(
                    json!({ "type": "message", "canal": channel, "donnees": data }),
                ))
                .is_ok(),
            None => false,
        }
    }

    fn to_device(&self, computer: Uuid, channel: u64, message: Out) {
        if let Some(device) = self
            .slots()
            .get(&computer)
            .and_then(|s| s.devices.get(&channel))
        {
            let _ = device.send(message);
        }
    }
}

#[derive(Deserialize)]
pub struct Asked {
    /// Pour un téléphone : l'ordinateur à joindre.
    ordinateur: Option<Uuid>,
}

pub async fn connect(
    State(state): State<AppState>,
    session: Session,
    headers: HeaderMap,
    Query(asked): Query<Asked>,
    upgrade: WebSocketUpgrade,
) -> AppResult<Response> {
    let upgrade = upgrade
        .max_message_size(MESSAGE_MAX)
        .max_frame_size(MESSAGE_MAX);
    match session.kind {
        Kind::Computer => Ok(upgrade.on_upgrade(move |socket| computer(socket, state, session.id))),
        Kind::Browser => {
            if !same_origin(&headers, &state.cfg.public_url) {
                return Err(AppError::Forbidden);
            }
            let target = asked
                .ordinateur
                .ok_or_else(|| AppError::bad("Ordinateur manquant."))?;
            let mine: Option<Uuid> = sqlx::query_scalar(
                "SELECT id FROM sessions WHERE id = $1 AND compte = $2 AND genre = 'ordinateur' AND expire_le > now()",
            )
            .bind(target)
            .bind(session.account)
            .fetch_optional(&state.db)
            .await?;
            mine.ok_or(AppError::NotFound)?;
            Ok(upgrade.on_upgrade(move |socket| device(socket, state, target)))
        }
    }
}

/// Envoie au socket ce que les autres connexions lui adressent, et le maintient ouvert.
async fn pump(
    mut sink: futures_util::stream::SplitSink<WebSocket, Message>,
    mut outbox: UnboundedReceiver<Out>,
) {
    let mut ping = tokio::time::interval(PING);
    loop {
        tokio::select! {
            next = outbox.recv() => match next {
                Some(Out::Text(text)) => if sink.send(Message::Text(text.into())).await.is_err() { break },
                Some(Out::Close) | None => { let _ = sink.send(Message::Close(None)).await; break }
            },
            _ = ping.tick() => if sink.send(Message::Ping(Vec::new().into())).await.is_err() { break },
        }
    }
}

async fn computer(socket: WebSocket, state: AppState, computer: Uuid) {
    let (sink, mut stream) = socket.split();
    let (sender, outbox) = unbounded_channel();
    let pump = tokio::spawn(pump(sink, outbox));

    // L'ordinateur se présente avec sa clé publique.
    let hello = tokio::time::timeout(Duration::from_secs(15), stream.next()).await;
    let Ok(Some(Ok(Message::Text(hello)))) = hello else {
        pump.abort();
        return;
    };
    let hello: Value = serde_json::from_str(&hello).unwrap_or_default();
    let key = hello["cle"].as_str().unwrap_or_default();
    if hello["type"] != "ordinateur" || key.is_empty() || key.len() > 200 {
        pump.abort();
        return;
    }
    let name: String = hello["nom"]
        .as_str()
        .unwrap_or_default()
        .chars()
        .take(60)
        .collect();
    let saved = sqlx::query("UPDATE sessions SET cle_publique = $1, nom = CASE WHEN $2 = '' THEN nom ELSE $2 END WHERE id = $3")
        .bind(key)
        .bind(&name)
        .bind(computer)
        .execute(&state.db)
        .await;
    if saved.is_err() {
        pump.abort();
        return;
    }

    let connection = state.hub.id();
    let _ = sender.send(text(json!({ "type": "bienvenue", "ordinateur": computer })));
    state.hub.attach_computer(computer, connection, sender);
    while let Some(Ok(message)) = stream.next().await {
        let Message::Text(message) = message else {
            if matches!(message, Message::Close(_)) {
                break;
            }
            continue;
        };
        let message: Value = serde_json::from_str(&message).unwrap_or_default();
        let Some(channel) = message["canal"].as_u64() else {
            continue;
        };
        match message["type"].as_str() {
            Some("message") => state.hub.to_device(
                computer,
                channel,
                text(json!({ "type": "message", "donnees": message["donnees"] })),
            ),
            Some("fermer") => state.hub.to_device(computer, channel, Out::Close),
            _ => {}
        }
    }
    state.hub.detach_computer(computer, connection);
    pump.abort();
}

async fn device(socket: WebSocket, state: AppState, computer: Uuid) {
    let (sink, mut stream) = socket.split();
    let (sender, outbox) = unbounded_channel();
    let pump = tokio::spawn(pump(sink, outbox));
    let channel = state.hub.id();
    if !state.hub.attach_device(computer, channel, sender.clone()) {
        let _ = sender.send(Out::Close);
        let _ = pump.await;
        return;
    }
    while let Some(Ok(message)) = stream.next().await {
        let Message::Text(message) = message else {
            if matches!(message, Message::Close(_)) {
                break;
            }
            continue;
        };
        let message: Value = serde_json::from_str(&message).unwrap_or_default();
        if !state
            .hub
            .to_computer(computer, channel, message["donnees"].clone())
        {
            let _ = sender.send(text(json!({ "type": "etat", "present": false })));
        }
    }
    state.hub.detach_device(computer, channel);
    pump.abort();
}
