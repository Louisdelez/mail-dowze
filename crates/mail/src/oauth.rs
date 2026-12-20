//! Connexion par la page du service (OAuth 2) : l'app ne voit jamais le mot de passe du compte.
//!
//! La page s'ouvre dans le navigateur, qui revient sur un port de cet ordinateur avec un code.
//! Ce code, avec la preuve PKCE, donne un jeton durable gardé dans le trousseau, puis des jetons
//! d'une heure présentés aux serveurs (XOAUTH2).

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use chrono::Utc;
use maildowze_core::{Address, OAuth, Password, Security, Server};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use crate::session::{Connector, Failure, Protocol};

/// Début d'un jeton durable rangé à la place d'un mot de passe. Aucun mot de passe tapé ne
/// commence par ce caractère invisible.
const MARK: &str = "\u{1}oauth\u{1}";

/// Le navigateur doit revenir dans ce délai.
const PATIENCE: Duration = Duration::from_secs(600);

/// Jetons d'une heure déjà obtenus, par jeton durable.
static FRESH: LazyLock<Mutex<HashMap<String, (String, i64)>>> = LazyLock::new(Default::default);

/// Jeton durable de ce service, rangé comme un mot de passe.
pub fn keep(service: &OAuth, refresh: &str) -> Password {
    Password(format!("{MARK}{}\u{1}{refresh}", service.id))
}

/// Le service et son jeton durable, si ce « mot de passe » en est un.
pub fn read(password: &Password) -> Option<(&'static OAuth, &str)> {
    let rest = password.0.strip_prefix(MARK)?;
    let (id, refresh) = rest.split_once('\u{1}')?;
    Some((OAuth::by_id(id)?, refresh))
}

/// Ce que l'app présente au serveur : le mot de passe, ou un jeton XOAUTH2.
pub enum Secret {
    Password(Password),
    Token(String),
}

impl Secret {
    /// Réponse XOAUTH2, avant l'encodage base64 du protocole.
    pub fn xoauth2(username: &str, token: &str) -> String {
        format!("user={username}\u{1}auth=Bearer {token}\u{1}\u{1}")
    }
}

/// Mot de passe à présenter, avec un jeton frais pour une boîte connectée par sa page.
pub async fn secret(connector: &Connector, password: &Password) -> Result<Secret, Failure> {
    let Some((service, refresh)) = read(password) else {
        return Ok(Secret::Password(password.clone()));
    };
    let now = Utc::now().timestamp();
    let known = lock().get(refresh).cloned();
    if let Some((token, _)) = known.filter(|(_, until)| *until > now + 60) {
        return Ok(Secret::Token(token));
    }
    let (client, client_secret) = service
        .client()
        .ok_or_else(|| Failure::Local(format!("Connexion par {} indisponible", service.name)))?;
    let mut form = vec![
        ("grant_type", "refresh_token".to_owned()),
        ("refresh_token", refresh.to_owned()),
        ("client_id", client),
    ];
    if let Some(client_secret) = client_secret {
        form.push(("client_secret", client_secret));
    }
    let (code, answer) = post(connector, &endpoint(service.token), &form).await?;
    match answer["access_token"].as_str() {
        Some(token) if code == 200 => {
            remember(refresh, token, &answer);
            Ok(Secret::Token(token.to_owned()))
        }
        // Accès retiré par l'utilisateur, ou jeton expiré : il faut repasser par la page.
        _ if answer["error"] == "invalid_grant" => Err(Failure::Refused),
        _ => Err(Failure::Network(format!(
            "{} ne répond pas comme prévu ({code})",
            service.name
        ))),
    }
}

/// Oublie le jeton d'une heure, refusé par le serveur.
pub fn forget(password: &Password) {
    if let Some((_, refresh)) = read(password) {
        lock().remove(refresh);
    }
}

fn lock() -> std::sync::MutexGuard<'static, HashMap<String, (String, i64)>> {
    FRESH.lock().unwrap_or_else(|e| e.into_inner())
}

fn remember(refresh: &str, token: &str, answer: &Value) {
    let lasts = answer["expires_in"].as_i64().unwrap_or(3600);
    let until = Utc::now().timestamp() + lasts;
    lock().insert(refresh.to_owned(), (token.to_owned(), until));
}

/// Pour les essais seulement : un faux service à la place du vrai.
fn endpoint(url: &str) -> String {
    #[cfg(debug_assertions)]
    if let Ok(base) = std::env::var("MAIL_DOWZE_TEST_OAUTH") {
        let path = url.split_once("://").map_or(url, |(_, rest)| rest);
        let path = path.find('/').map_or("", |i| &path[i..]);
        return format!("{base}{path}");
    }
    url.to_owned()
}

/// Ouvre la page du service et attend le retour du navigateur.
///
/// `show` reçoit l'adresse de la page, à ouvrir dans le navigateur.
pub async fn authorize(
    connector: &Connector,
    service: &'static OAuth,
    show: impl Fn(String),
) -> Result<(Address, Password), String> {
    let (client, client_secret) = service.client().ok_or_else(|| {
        format!(
            "La connexion par {} n'est pas encore disponible dans cette version.",
            service.name
        )
    })?;
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    // Certains navigateurs essaient d'abord l'adresse IPv6 de « localhost ».
    let listener6 = TcpListener::bind(("::1", port)).await.ok();
    let redirect = format!("http://{}:{port}", service.loopback);
    let verifier = random();
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let state = random();
    let mut query = vec![
        ("client_id", client.as_str()),
        ("redirect_uri", &redirect),
        ("response_type", "code"),
        ("scope", service.scopes),
        ("code_challenge", &challenge),
        ("code_challenge_method", "S256"),
        ("state", &state),
    ];
    query.extend(service.extra.iter().copied());
    show(format!(
        "{}?{}",
        endpoint(service.authorize),
        encode(&query)
    ));

    let code = tokio::time::timeout(PATIENCE, async {
        loop {
            let accepted = match &listener6 {
                Some(listener6) => tokio::select! {
                    a = listener.accept() => a,
                    a = listener6.accept() => a,
                },
                None => listener.accept().await,
            };
            let Ok((mut stream, _)) = accepted else {
                continue;
            };
            let Some(query) = request(&mut stream).await else {
                continue;
            };
            let field = |name: &str| {
                query
                    .split('&')
                    .filter_map(|pair| pair.split_once('='))
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| decode(value))
            };
            // Une autre page de cet ordinateur ne peut pas glisser son propre code.
            if field("state").as_deref() != Some(state.as_str()) {
                answer(&mut stream, 400, "Cette page ne vient pas de Mail Dowze.").await;
                continue;
            }
            if let Some(code) = field("code") {
                answer(
                    &mut stream,
                    200,
                    "C'est fait. Tu peux revenir dans Mail Dowze.",
                )
                .await;
                return Ok(code);
            }
            answer(
                &mut stream,
                200,
                "Connexion annulée. Tu peux revenir dans Mail Dowze.",
            )
            .await;
            return Err(match field("error").as_deref() {
                Some("access_denied") => "Connexion refusée sur la page du service.".to_owned(),
                _ => "La page du service n'a pas abouti.".to_owned(),
            });
        }
    })
    .await
    .map_err(|_| "La page de connexion n'a pas répondu à temps.".to_owned())??;

    let mut form = vec![
        ("grant_type", "authorization_code".to_owned()),
        ("code", code),
        ("redirect_uri", redirect),
        ("client_id", client),
        ("code_verifier", verifier),
    ];
    if let Some(client_secret) = client_secret {
        form.push(("client_secret", client_secret));
    }
    let (status, answer) = post(connector, &endpoint(service.token), &form)
        .await
        .map_err(|e| e.to_string())?;
    let (Some(token), Some(refresh)) = (
        answer["access_token"].as_str(),
        answer["refresh_token"].as_str(),
    ) else {
        return Err(format!(
            "{} a refusé la connexion ({status}).",
            service.name
        ));
    };
    // Reçu directement du service, sur une connexion chiffrée : pas besoin d'en vérifier la
    // signature pour lire l'adresse.
    let address = answer["id_token"]
        .as_str()
        .and_then(claims)
        .and_then(|c| {
            ["email", "preferred_username"]
                .iter()
                .find_map(|name| c[*name].as_str().map(str::to_owned))
        })
        .and_then(|a| Address::parse(&a).ok())
        .ok_or_else(|| format!("{} n'a pas donné l'adresse de la boîte.", service.name))?;
    remember(refresh, token, &answer);
    Ok((address, keep(service, refresh)))
}

fn claims(id_token: &str) -> Option<Value> {
    let payload = id_token.split('.').nth(1)?;
    let bytes = URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn random() -> String {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).expect("hasard du système");
    URL_SAFE_NO_PAD.encode(bytes)
}

fn encode(pairs: &[(&str, &str)]) -> String {
    let escape = |text: &str| {
        text.bytes()
            .map(|b| match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                    (b as char).to_string()
                }
                _ => format!("%{b:02X}"),
            })
            .collect::<String>()
    };
    pairs
        .iter()
        .map(|(k, v)| format!("{}={}", escape(k), escape(v)))
        .collect::<Vec<_>>()
        .join("&")
}

fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => {
                match std::str::from_utf8(&bytes[i + 1..i + 3])
                    .ok()
                    .and_then(|hex| u8::from_str_radix(hex, 16).ok())
                {
                    Some(b) => {
                        out.push(b);
                        i += 2;
                    }
                    None => out.push(b'%'),
                }
            }
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Lit la demande du navigateur et renvoie ce qui suit « ? ».
async fn request(stream: &mut tokio::net::TcpStream) -> Option<String> {
    let mut head = Vec::new();
    let mut buffer = [0; 2048];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        let read = tokio::time::timeout(Duration::from_secs(10), stream.read(&mut buffer))
            .await
            .ok()?
            .ok()?;
        if read == 0 || head.len() > 16_384 {
            return None;
        }
        head.extend_from_slice(&buffer[..read]);
    }
    let head = String::from_utf8_lossy(&head);
    let target = head
        .lines()
        .next()?
        .strip_prefix("GET ")?
        .split(' ')
        .next()?;
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    (path == "/").then(|| query.to_owned())
}

async fn answer(stream: &mut tokio::net::TcpStream, code: u16, text: &str) {
    let page = format!(
        "<!doctype html><meta charset=utf-8><title>Mail Dowze</title>\
         <body style=\"font:17px -apple-system,system-ui,sans-serif;text-align:center;padding-top:20vh\">\
         <p>{text}</p>"
    );
    let reply = format!(
        "HTTP/1.1 {code} OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
        page.len()
    );
    let _ = stream.write_all(reply.as_bytes()).await;
    let _ = stream.shutdown().await;
}

/// Envoie un formulaire en HTTPS et lit la réponse JSON.
async fn post(
    connector: &Connector,
    url: &str,
    form: &[(&str, String)],
) -> Result<(u16, Value), Failure> {
    let wrong = || Failure::Local(format!("Adresse incorrecte : {url}"));
    let rest = url.strip_prefix("https://").ok_or_else(wrong)?;
    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => (host, port.parse().map_err(|_| wrong())?),
        None => (authority, 443),
    };
    let server = Server {
        host: host.to_owned(),
        port,
        security: Security::Tls,
        username: None,
    };
    let mut stream = connector.reach(&server, Protocol::Smtp).await?;
    let pairs: Vec<(&str, &str)> = form.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let body = encode(&pairs);
    let path = if path.is_empty() { "/" } else { path };
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: {authority}\r\nContent-Type: application/x-www-form-urlencoded\r\n\
         Accept: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let network = |e: std::io::Error| Failure::Network(e.to_string());
    let mut reply = Vec::new();
    tokio::time::timeout(Duration::from_secs(30), async {
        stream.write_all(request.as_bytes()).await?;
        // Certains serveurs ferment sans prévenir : ce qui est déjà lu suffit.
        let _ = stream.read_to_end(&mut reply).await;
        Ok::<_, std::io::Error>(())
    })
    .await
    .map_err(|_| Failure::Network("Le service ne répond pas".into()))?
    .map_err(network)?;
    let garbled = || Failure::Garbled("Réponse illisible du service".into());
    let split = reply
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(garbled)?;
    let head = String::from_utf8_lossy(&reply[..split]).to_lowercase();
    let code = head
        .split_whitespace()
        .nth(1)
        .and_then(|c| c.parse().ok())
        .ok_or_else(garbled)?;
    let mut body = reply[split + 4..].to_vec();
    if head.contains("transfer-encoding: chunked") {
        body = unchunk(&body).ok_or_else(garbled)?;
    }
    let value = serde_json::from_slice(&body).map_err(|_| garbled())?;
    Ok((code, value))
}

fn unchunk(mut data: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let end = data.windows(2).position(|w| w == b"\r\n")?;
        let size = std::str::from_utf8(&data[..end]).ok()?;
        let size = usize::from_str_radix(size.split(';').next()?.trim(), 16).ok()?;
        data = &data[end + 2..];
        if size == 0 {
            return Some(out);
        }
        out.extend_from_slice(data.get(..size)?);
        data = data.get(size + 2..)?;
    }
}

/// Réponse XOAUTH2 en base64, pour SMTP.
pub fn smtp_line(username: &str, token: &str) -> String {
    STANDARD.encode(Secret::xoauth2(username, token))
}

#[cfg(test)]
mod tests {
    use super::*;
    use maildowze_core::provider::GOOGLE;

    #[test]
    fn un_jeton_se_range_comme_un_mot_de_passe() {
        let kept = keep(&GOOGLE, "1//abc/def");
        let (service, refresh) = read(&kept).unwrap();
        assert_eq!((service.id, refresh), ("google", "1//abc/def"));
        assert!(read(&Password("1//abc".into())).is_none());
    }

    #[test]
    fn la_reponse_du_navigateur_se_lit() {
        assert_eq!(decode("a%2Fb+c%3D%3D"), "a/b c==");
        assert_eq!(decode("100%"), "100%");
        let pairs = [("redirect_uri", "http://127.0.0.1:5/"), ("scope", "a b")];
        assert_eq!(
            encode(&pairs),
            "redirect_uri=http%3A%2F%2F127.0.0.1%3A5%2F&scope=a%20b"
        );
        assert_eq!(
            unchunk(b"4\r\n{\"a\"\r\n3\r\n:1}\r\n0\r\n\r\n").unwrap(),
            b"{\"a\":1}"
        );
    }

    #[test]
    fn l_adresse_se_lit_dans_le_jeton_d_identite() {
        let payload = URL_SAFE_NO_PAD.encode(r#"{"email":"marie@gmail.com"}"#);
        let claims = claims(&format!("x.{payload}.y")).unwrap();
        assert_eq!(claims["email"], "marie@gmail.com");
        assert_eq!(
            Secret::xoauth2("a@b.c", "t"),
            "user=a@b.c\u{1}auth=Bearer t\u{1}\u{1}"
        );
    }
}
