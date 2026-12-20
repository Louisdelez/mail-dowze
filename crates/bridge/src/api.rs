//! Pages et demandes du téléphone.

use std::convert::Infallible;
use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use bytes::Bytes;
use futures_util::StreamExt;
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Full, Limited, StreamBody};
use hyper::body::{Frame, Incoming};
use hyper::header::{self, HeaderValue};
use hyper::{Method, Request, Response, StatusCode};
use maildowze_core::{
    Command, ConversationKey, ConversationView, Delivery, Direction, Inbox, Kind, MediaKind,
    Message, Outgoing,
};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio_stream::wrappers::BroadcastStream;

use crate::Shared;

type Body = BoxBody<Bytes, Infallible>;

/// Les pages de l'app web, livrées avec Mail Dowze.
const FILES: &[(&str, &str, &str)] = &[
    (
        "/",
        "text/html; charset=utf-8",
        include_str!("web/index.html"),
    ),
    (
        "/app.js",
        "text/javascript; charset=utf-8",
        include_str!("web/app.js"),
    ),
    (
        "/style.css",
        "text/css; charset=utf-8",
        include_str!("web/style.css"),
    ),
    (
        "/sw.js",
        "text/javascript; charset=utf-8",
        include_str!("web/sw.js"),
    ),
    (
        "/manifest.webmanifest",
        "application/manifest+json",
        include_str!("web/manifest.webmanifest"),
    ),
    ("/icon.svg", "image/svg+xml", include_str!("web/icon.svg")),
];

/// Au-delà, une demande est refusée sans être lue.
const LIMIT: usize = 256 * 1024;

pub async fn handle(
    shared: Arc<Shared>,
    request: Request<Incoming>,
) -> Result<Response<Body>, Infallible> {
    let path = request.uri().path().to_owned();
    let method = request.method().clone();
    let mut response = match (&method, path.as_str()) {
        (&Method::GET, _) if FILES.iter().any(|(p, ..)| *p == path) => {
            let (_, kind, content) = FILES.iter().find(|(p, ..)| *p == path).unwrap();
            reply(StatusCode::OK, kind, Bytes::from_static(content.as_bytes()))
        }
        (&Method::POST, "/api/appairer") => pair(&shared, request).await,
        (_, p) if p.starts_with("/api/") => {
            if !is_allowed(&shared, &request) {
                error(StatusCode::UNAUTHORIZED, "Ce téléphone n'est pas associé.")
            } else {
                api(&shared, method, &path, request).await
            }
        }
        _ => error(StatusCode::NOT_FOUND, "Page inconnue."),
    };
    let headers = response.headers_mut();
    for (name, value) in [
        (
            "content-security-policy",
            "default-src 'self'; img-src 'self' data:; style-src 'self'; frame-ancestors 'none'",
        ),
        ("x-content-type-options", "nosniff"),
        ("referrer-policy", "no-referrer"),
        ("cache-control", "no-store"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    Ok(response)
}

fn is_allowed(shared: &Shared, request: &Request<Incoming>) -> bool {
    let from_header = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::to_owned);
    // Le flux d'événements ne peut pas porter d'en-tête : le jeton vient alors dans l'adresse.
    let from_query = request.uri().query().and_then(|q| {
        q.split('&')
            .find_map(|pair| pair.strip_prefix("jeton="))
            .map(str::to_owned)
    });
    from_header
        .or(from_query)
        .is_some_and(|token| shared.pairing().knows(&token))
}

async fn read<T: for<'de> Deserialize<'de>>(request: Request<Incoming>) -> Option<T> {
    let body = Limited::new(request.into_body(), LIMIT)
        .collect()
        .await
        .ok()?;
    serde_json::from_slice(&body.to_bytes()).ok()
}

async fn pair(shared: &Shared, request: Request<Incoming>) -> Response<Body> {
    #[derive(Deserialize)]
    struct Asked {
        code: String,
        nom: String,
    }
    let Some(asked) = read::<Asked>(request).await else {
        return error(StatusCode::BAD_REQUEST, "Demande illisible.");
    };
    match shared.pairing().pair(&asked.code, &asked.nom) {
        Some(token) => json_reply(json!({ "jeton": token })),
        None => error(
            StatusCode::FORBIDDEN,
            "Code refusé. Demande un nouveau code dans Mail Dowze sur ton ordinateur.",
        ),
    }
}

async fn api(
    shared: &Arc<Shared>,
    method: Method,
    path: &str,
    request: Request<Incoming>,
) -> Response<Body> {
    match (method, path) {
        (Method::GET, "/api/conversations") => json_reply(conversations(&shared.inbox())),
        (Method::GET, "/api/conversation") => {
            let key = request.uri().query().and_then(|q| {
                q.split('&')
                    .find_map(|p| p.strip_prefix("cle="))
                    .and_then(decode_key)
            });
            let inbox = shared.inbox();
            match key.and_then(|key| inbox.conversation(&key).map(|v| (key, v))) {
                Some((key, view)) => json_reply(conversation(&inbox, &key, &view)),
                None => error(StatusCode::NOT_FOUND, "Conversation introuvable."),
            }
        }
        (Method::POST, "/api/lire") => {
            #[derive(Deserialize)]
            struct Asked {
                cle: String,
            }
            let Some(key) = read::<Asked>(request)
                .await
                .and_then(|a| decode_key(&a.cle))
            else {
                return error(StatusCode::BAD_REQUEST, "Demande illisible.");
            };
            let read = shared.inbox().mark_read(&key);
            if !read.is_empty() {
                let _ = shared.commands.send(Command::MarkRead(read));
                shared.changed();
            }
            json_reply(json!({}))
        }
        (Method::POST, "/api/envoyer") => {
            #[derive(Deserialize)]
            struct Asked {
                cle: String,
                texte: String,
            }
            let Some(asked) = read::<Asked>(request).await else {
                return error(StatusCode::BAD_REQUEST, "Demande illisible.");
            };
            let text = asked.texte.trim().to_owned();
            let key = decode_key(&asked.cle);
            let outgoing = key.and_then(|key| {
                let inbox = shared.inbox();
                let view = inbox.conversation(&key)?;
                let account = view
                    .last
                    .as_ref()
                    .map(|m| m.account.clone())
                    .or_else(|| shared.accounts().first().cloned())?;
                (!view.recipients.is_empty() && !text.is_empty()).then(|| Outgoing {
                    account,
                    to: view.recipients.clone(),
                    unproven: matches!(key, ConversationKey::Unproven(_)),
                    follows: view.last.as_ref().map(|m| m.id),
                    quote: None,
                    text,
                    files: Vec::new(),
                })
            });
            match outgoing {
                Some(outgoing) => {
                    let _ = shared.commands.send(Command::Send(outgoing));
                    json_reply(json!({}))
                }
                None => error(StatusCode::BAD_REQUEST, "Ce message ne peut pas partir."),
            }
        }
        (Method::GET, "/api/evenements") => {
            // Le téléphone relit les conversations à chaque signal.
            let changes = BroadcastStream::new(shared.changes.subscribe()).map(|_| {
                Ok::<_, Infallible>(Frame::data(Bytes::from_static(b"data: nouveau\n\n")))
            });
            let opening = futures_util::stream::once(async {
                Ok::<_, Infallible>(Frame::data(Bytes::from_static(b": ouvert\n\n")))
            });
            let body = BodyExt::boxed(StreamBody::new(opening.chain(changes)));
            let mut response = Response::new(body);
            response.headers_mut().insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/event-stream"),
            );
            response
        }
        _ => error(StatusCode::NOT_FOUND, "Demande inconnue."),
    }
}

/// Une clé de conversation, lisible dans une adresse.
fn encode_key(key: &ConversationKey) -> String {
    URL_SAFE_NO_PAD.encode(serde_json::to_vec(key).unwrap_or_default())
}

fn decode_key(text: &str) -> Option<ConversationKey> {
    serde_json::from_slice(&URL_SAFE_NO_PAD.decode(text).ok()?).ok()
}

fn kind(kind: Kind) -> &'static str {
    match kind {
        Kind::Person => "personne",
        Kind::Company => "entreprise",
        Kind::Group => "groupe",
    }
}

fn preview(message: &Message) -> String {
    let body = match message.text.lines().find(|l| !l.trim().is_empty()) {
        Some(line) => line.trim().to_owned(),
        None => match message.attachments.first().map(|a| a.kind) {
            Some(MediaKind::Image) => "Photo".into(),
            Some(MediaKind::Audio) => "Message vocal".into(),
            Some(MediaKind::Video) => "Vidéo".into(),
            Some(_) => "Fichier".into(),
            None => message.subject.clone().unwrap_or_default(),
        },
    };
    match message.direction {
        Direction::Outgoing => format!("Toi : {body}"),
        Direction::Incoming => body,
    }
}

fn conversations(inbox: &Inbox) -> Value {
    let list: Vec<Value> = inbox
        .views()
        .into_iter()
        .map(|view| {
            json!({
                "cle": encode_key(&view.key),
                "titre": view.title,
                "genre": kind(view.kind),
                "badge": view.certification.is_some(),
                "nonLus": view.unread,
                "demande": view.is_unknown,
                "archivee": view.is_archived,
                "quand": view.last.as_ref().map(|m| m.at.to_rfc3339()),
                "apercu": view.last.as_deref().map(preview).unwrap_or_default(),
            })
        })
        .collect();
    json!({ "conversations": list })
}

/// Les plus récents seulement : le téléphone affiche une conversation, pas une archive.
const RECENT: usize = 150;

fn conversation(inbox: &Inbox, key: &ConversationKey, view: &ConversationView) -> Value {
    let messages = inbox.messages(key);
    let start = messages.len().saturating_sub(RECENT);
    let list: Vec<Value> = messages[start..]
        .iter()
        .map(|m| {
            let (state, failure) = match &m.delivery {
                Delivery::Done => ("parti", None),
                Delivery::Waiting => ("en-attente", None),
                Delivery::Failed(reason) => ("echec", Some(reason.clone())),
            };
            json!({
                "id": m.id,
                "moi": m.direction == Direction::Outgoing,
                "auteur": (view.kind == Kind::Group && m.direction == Direction::Incoming)
                    .then(|| inbox.name_of(&m.address)),
                "sujet": m.subject,
                "texte": m.text,
                "citation": m.quote,
                "quand": m.at.to_rfc3339(),
                "fichiers": m.attachments.iter().map(|a| json!({ "nom": a.name, "taille": a.size })).collect::<Vec<_>>(),
                "etat": state,
                "echec": failure,
            })
        })
        .collect();
    json!({
        "titre": view.title,
        "badge": view.certification.is_some(),
        "peutRepondre": !view.recipients.is_empty(),
        "demande": view.is_unknown,
        "messages": list,
    })
}

fn reply(status: StatusCode, kind: &'static str, content: Bytes) -> Response<Body> {
    let mut response = Response::new(Full::new(content).boxed());
    *response.status_mut() = status;
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
    response
}

fn json_reply(value: Value) -> Response<Body> {
    reply(
        StatusCode::OK,
        "application/json",
        Bytes::from(value.to_string()),
    )
}

fn error(status: StatusCode, text: &str) -> Response<Body> {
    let body = json!({ "erreur": text }).to_string();
    reply(status, "application/json", Bytes::from(body))
}

#[cfg(test)]
mod tests {
    use super::*;
    use maildowze_core::Address;

    #[test]
    fn une_cle_de_conversation_fait_l_aller_retour() {
        let key = ConversationKey::Person(Address::parse("marie@exemple.ch").unwrap());
        let text = encode_key(&key);
        assert!(!text.contains(['/', '+', '=', '&']));
        assert_eq!(decode_key(&text), Some(key));
        assert_eq!(decode_key("n'importe quoi"), None);
    }
}
