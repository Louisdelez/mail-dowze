//! Côté ordinateur du relais de dmail.dowze.ch : le téléphone joint l'ordinateur de partout,
//! à travers le compte, avec un chiffrement de bout en bout (voir `chiffre.rs`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use p256::SecretKey;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::oneshot;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;

use crate::Shared;
use crate::chiffre::{self, Exchange, b64, unb64};

/// Accès au relais, donné par le compte Mail Dowze de l'ordinateur.
#[derive(Clone, Debug, PartialEq)]
pub struct RelayConfig {
    /// `https://dmail.dowze.ch` (ou `http://localhost:…` pour les essais).
    pub server: String,
    /// Jeton de l'ordinateur auprès du compte.
    pub token: String,
    /// Nom montré dans le compte.
    pub name: String,
}

/// Ce que montrent les réglages.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RelayStatus {
    pub connected: bool,
    /// Lien d'association en cours (pour le QR code).
    pub link: Option<String>,
    pub devices: Vec<RelayDevice>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RelayDevice {
    pub nom: String,
    pub depuis: String,
    cle: String,
}

/// Un lien d'association vaut 10 minutes et une seule fois.
const VALIDITY: Duration = Duration::from_secs(600);

pub(crate) struct Relay {
    key: SecretKey,
    public: Vec<u8>,
    devices_file: PathBuf,
    devices: Mutex<Vec<RelayDevice>>,
    pairing: Mutex<Option<([u8; 16], Instant)>>,
    state: Mutex<(bool, Option<String>, Option<String>)>, // connecté, ordinateur, erreur
    server: Mutex<String>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

impl Relay {
    pub fn load(data: &Path) -> Result<Self, String> {
        std::fs::create_dir_all(data).map_err(|e| e.to_string())?;
        let key_file = data.join("relais.cle");
        let key = match std::fs::read(&key_file)
            .ok()
            .and_then(|b| SecretKey::from_slice(&b).ok())
        {
            Some(key) => key,
            None => {
                let key = chiffre::new_secret();
                std::fs::write(&key_file, key.to_bytes()).map_err(|e| e.to_string())?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ =
                        std::fs::set_permissions(&key_file, std::fs::Permissions::from_mode(0o600));
                }
                key
            }
        };
        let devices_file = data.join("appareils-relais.json");
        let devices = std::fs::read(&devices_file)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Ok(Self {
            public: chiffre::public_bytes(&key),
            key,
            devices_file,
            devices: Mutex::new(devices),
            pairing: Mutex::new(None),
            state: Mutex::new((false, None, None)),
            server: Mutex::new(String::new()),
        })
    }

    pub fn status(&self) -> RelayStatus {
        let (connected, computer, error) = lock(&self.state).clone();
        let link = lock(&self.pairing)
            .filter(|(_, at)| at.elapsed() < VALIDITY)
            .zip(computer)
            .map(|((secret, _), computer)| {
                format!(
                    "{}/app/#associer={computer}.{}.{}",
                    lock(&self.server),
                    b64(&secret),
                    b64(&self.public)
                )
            });
        RelayStatus {
            connected,
            link,
            devices: lock(&self.devices).clone(),
            error,
        }
    }

    pub fn new_link(&self) {
        *lock(&self.pairing) = Some((chiffre::random(), Instant::now()));
    }

    pub fn forget_devices(&self) {
        lock(&self.devices).clear();
        *lock(&self.pairing) = None;
        self.save();
    }

    fn save(&self) {
        if let Ok(json) = serde_json::to_vec_pretty(&*lock(&self.devices)) {
            let _ = std::fs::write(&self.devices_file, json);
        }
    }

    fn knows(&self, device: &[u8]) -> bool {
        let key = b64(device);
        lock(&self.devices).iter().any(|d| d.cle == key)
    }

    /// Association : le téléphone prouve qu'il a lu le QR code en cours.
    fn pair(&self, asked: &Value) -> Value {
        let device = asked["cle"]
            .as_str()
            .and_then(unb64)
            .filter(|k| chiffre::parse_public(k).is_some());
        let given = asked["preuve"].as_str().and_then(unb64);
        let mut pairing = lock(&self.pairing);
        let Some((secret, at)) = *pairing else {
            return json!({ "t": "refuse", "raison": "Ce QR code a déjà servi ou a expiré. Affiches-en un nouveau sur l'ordinateur." });
        };
        let (Some(device), Some(given)) = (device, given) else {
            return json!({ "t": "refuse", "raison": "Demande illisible." });
        };
        if at.elapsed() >= VALIDITY
            || !chiffre::proof_matches(&secret, "associer", &device, &self.public, &given)
        {
            return json!({ "t": "refuse", "raison": "Ce QR code a déjà servi ou a expiré. Affiches-en un nouveau sur l'ordinateur." });
        }
        *pairing = None;
        drop(pairing);
        if !self.knows(&device) {
            let name: String = asked["nom"]
                .as_str()
                .unwrap_or("Téléphone")
                .trim()
                .chars()
                .take(40)
                .collect();
            lock(&self.devices).push(RelayDevice {
                nom: if name.is_empty() {
                    "Téléphone".into()
                } else {
                    name
                },
                depuis: chrono::Utc::now().format("%Y-%m-%d").to_string(),
                cle: b64(&device),
            });
            self.save();
        }
        json!({ "t": "associe", "preuve": b64(&chiffre::proof(&secret, "associe", &device, &self.public)) })
    }
}

enum Channel {
    Waiting,
    Open(Box<chiffre::Session>),
}

enum End {
    /// À réessayer plus tard (réseau, serveur redémarré).
    Retry(String),
    /// Le compte a retiré cet ordinateur : inutile d'insister.
    Refused(String),
}

pub(crate) async fn run(
    shared: Arc<Shared>,
    relay: Arc<Relay>,
    config: RelayConfig,
    mut stop: oneshot::Receiver<()>,
) {
    *lock(&relay.server) = config.server.trim_end_matches('/').to_owned();
    let mut delay = Duration::from_secs(1);
    loop {
        let started = Instant::now();
        let end = tokio::select! {
            end = session(&shared, &relay, &config) => end,
            _ = &mut stop => return,
        };
        let refused = {
            let mut state = lock(&relay.state);
            state.0 = false;
            let (reason, refused) = match end {
                End::Refused(reason) => (reason, true),
                End::Retry(reason) => (reason, false),
            };
            state.2 = Some(reason);
            refused
        };
        if refused {
            let _ = stop.await;
            return;
        }
        if started.elapsed() > Duration::from_secs(60) {
            delay = Duration::from_secs(1);
        }
        tokio::select! {
            () = tokio::time::sleep(delay) => {}
            _ = &mut stop => return,
        }
        delay = (delay * 2).min(Duration::from_secs(60));
    }
}

fn tls() -> Arc<tokio_rustls::rustls::ClientConfig> {
    let mut roots = tokio_rustls::rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let provider = Arc::new(tokio_rustls::rustls::crypto::aws_lc_rs::default_provider());
    Arc::new(
        tokio_rustls::rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("versions TLS")
            .with_root_certificates(roots)
            .with_no_client_auth(),
    )
}

async fn session(shared: &Shared, relay: &Relay, config: &RelayConfig) -> End {
    let server = config.server.trim_end_matches('/');
    let address = match server.split_once("://") {
        Some(("https", rest)) => format!("wss://{rest}/api/relais"),
        Some(("http", rest)) if rest.starts_with("localhost") || rest.starts_with("127.0.0.1") => {
            format!("ws://{rest}/api/relais")
        }
        _ => return End::Refused(format!("Adresse du serveur refusée : {server}")),
    };
    let Ok(mut request) = address.into_client_request() else {
        return End::Refused("Adresse du serveur illisible.".into());
    };
    let Ok(bearer) = HeaderValue::from_str(&format!("Bearer {}", config.token)) else {
        return End::Refused("Jeton illisible.".into());
    };
    request.headers_mut().insert("authorization", bearer);
    request
        .headers_mut()
        .insert("user-agent", HeaderValue::from_static("Mail-Dowze"));
    let connector = tokio_tungstenite::Connector::Rustls(tls());
    let connected = tokio::time::timeout(
        Duration::from_secs(20),
        tokio_tungstenite::connect_async_tls_with_config(request, None, true, Some(connector)),
    )
    .await;
    let mut socket = match connected {
        Err(_) => return End::Retry("Le serveur Mail Dowze ne répond pas.".into()),
        Ok(Err(tokio_tungstenite::tungstenite::Error::Http(response)))
            if response.status() == 401 =>
        {
            return End::Refused(
                "Cet ordinateur n'est plus connecté à ton compte Mail Dowze.".into(),
            );
        }
        Ok(Err(e)) => return End::Retry(format!("Relais injoignable : {e}")),
        Ok(Ok((socket, _))) => socket,
    };
    let hello = json!({ "type": "ordinateur", "nom": config.name, "cle": b64(&relay.public) });
    if socket
        .send(Message::Text(hello.to_string().into()))
        .await
        .is_err()
    {
        return End::Retry("Relais coupé.".into());
    }

    let mut changes = shared.changes.subscribe();
    let mut channels: HashMap<u64, Channel> = HashMap::new();
    loop {
        tokio::select! {
            change = changes.recv() => {
                if matches!(change, Err(tokio::sync::broadcast::error::RecvError::Closed)) {
                    return End::Retry("Pont arrêté.".into());
                }
                let event = json!({ "evenement": "nouveau" }).to_string();
                for (channel, state) in channels.iter_mut() {
                    if let Channel::Open(session) = state {
                        let sealed = b64(&session.seal(event.as_bytes()));
                        let frame = json!({ "type": "message", "canal": channel, "donnees": json!({ "t": "c", "d": sealed }).to_string() });
                        if socket.send(Message::Text(frame.to_string().into())).await.is_err() {
                            return End::Retry("Relais coupé.".into());
                        }
                    }
                }
            }
            next = socket.next() => {
                let message = match next {
                    Some(Ok(Message::Text(text))) => text,
                    Some(Ok(Message::Close(_))) | None => return End::Retry("Relais fermé.".into()),
                    Some(Ok(_)) => continue,
                    Some(Err(e)) => return End::Retry(format!("Relais coupé : {e}")),
                };
                let message: Value = serde_json::from_str(&message).unwrap_or_default();
                let channel = message["canal"].as_u64();
                match (message["type"].as_str(), channel) {
                    (Some("bienvenue"), _) => {
                        *lock(&relay.state) = (true, message["ordinateur"].as_str().map(str::to_owned), None);
                    }
                    (Some("ouvert"), Some(channel)) => { channels.insert(channel, Channel::Waiting); }
                    (Some("ferme"), Some(channel)) => { channels.remove(&channel); }
                    (Some("message"), Some(channel)) => {
                        let data = message["donnees"].as_str().unwrap_or_default();
                        let reply = handle(shared, relay, channels.entry(channel).or_insert(Channel::Waiting), data);
                        let frame = match reply {
                            Some(reply) => json!({ "type": "message", "canal": channel, "donnees": reply }),
                            None => {
                                channels.remove(&channel);
                                json!({ "type": "fermer", "canal": channel })
                            }
                        };
                        if socket.send(Message::Text(frame.to_string().into())).await.is_err() {
                            return End::Retry("Relais coupé.".into());
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

/// Réponse à un message d'un téléphone. `None` : le canal est fermé (message falsifié).
fn handle(shared: &Shared, relay: &Relay, channel: &mut Channel, data: &str) -> Option<String> {
    let asked: Value = serde_json::from_str(data).ok()?;
    match (asked["t"].as_str()?, channel) {
        ("associer", _) => Some(relay.pair(&asked).to_string()),
        ("bonjour", channel) => {
            let device = asked["cle"].as_str().and_then(unb64)?;
            if !relay.knows(&device) {
                return Some(json!({ "t": "inconnu" }).to_string());
            }
            let device_ephemeral = asked["eph"].as_str().and_then(unb64)?;
            let device_nonce = asked["n"]
                .as_str()
                .and_then(unb64)
                .filter(|n| n.len() == 16)?;
            let ephemeral = chiffre::new_secret();
            let computer_ephemeral = chiffre::public_bytes(&ephemeral);
            let computer_nonce = chiffre::random::<16>();
            let exchange = Exchange {
                device_key: &device,
                computer_key: &relay.public,
                device_ephemeral: &device_ephemeral,
                computer_ephemeral: &computer_ephemeral,
                device_nonce: &device_nonce,
                computer_nonce: &computer_nonce,
            };
            let mut session = chiffre::computer_side(&exchange, &relay.key, &ephemeral)?;
            let proof = b64(&session.seal(b"pret"));
            *channel = Channel::Open(Box::new(session));
            Some(
                json!({ "t": "bonjour", "eph": b64(&computer_ephemeral), "n": b64(&computer_nonce), "preuve": proof })
                    .to_string(),
            )
        }
        ("c", Channel::Open(session)) => {
            let plain = session.open(&asked["d"].as_str().and_then(unb64)?)?;
            let request: Value = serde_json::from_slice(&plain).ok()?;
            let full = request["p"].as_str().unwrap_or_default();
            let (path, query) = full.split_once('?').unwrap_or((full, ""));
            let (status, body) = crate::api::answer(
                shared,
                request["m"].as_str().unwrap_or("GET"),
                path,
                query,
                request["b"].clone(),
            );
            let reply = json!({ "id": request["id"], "s": status, "b": body }).to_string();
            Some(json!({ "t": "c", "d": b64(&session.seal(reply.as_bytes())) }).to_string())
        }
        _ => None,
    }
}

/// Essai de bout en bout avec le vrai serveur : `scripts/essai-relais.sh`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Bridge, chiffre::device_side};
    use maildowze_core::{
        Address, AuthStatus, Delivery, Direction, Event, Message as Mail, Origin, Preferences,
    };
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn env(name: &str) -> String {
        std::env::var(name)
            .unwrap_or_else(|_| panic!("{name} manquant : lancer scripts/essai-relais.sh"))
    }

    /// Connexion du navigateur du téléphone : renvoie le cookie de session.
    async fn browser_cookie(server: &str, email: &str, password: &str) -> String {
        let host = server.trim_start_matches("http://");
        let body = json!({ "email": email, "motDePasse": password }).to_string();
        let mut stream = tokio::net::TcpStream::connect(host).await.unwrap();
        let request = format!(
            "POST /api/connexion HTTP/1.1\r\nHost: {host}\r\nOrigin: {server}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut reply = String::new();
        stream.read_to_string(&mut reply).await.unwrap();
        let line = reply
            .lines()
            .find(|l| l.to_lowercase().starts_with("set-cookie:"))
            .expect(&reply);
        line.split_once(':')
            .unwrap()
            .1
            .trim()
            .split(';')
            .next()
            .unwrap()
            .to_owned()
    }

    async fn phone(
        server: &str,
        computer: &str,
        cookie: &str,
    ) -> tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>
    {
        let url = format!(
            "{}/api/relais?ordinateur={computer}",
            server.replace("http://", "ws://")
        );
        let mut request = url.into_client_request().unwrap();
        request
            .headers_mut()
            .insert("cookie", HeaderValue::from_str(cookie).unwrap());
        request
            .headers_mut()
            .insert("origin", HeaderValue::from_str(server).unwrap());
        tokio_tungstenite::connect_async(request).await.unwrap().0
    }

    type Socket = tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >;

    async fn receive(socket: &mut Socket) -> Value {
        loop {
            let next = tokio::time::timeout(Duration::from_secs(10), socket.next())
                .await
                .expect("réponse du relais");
            if let Some(Ok(Message::Text(text))) = next {
                let frame: Value = serde_json::from_str(&text).unwrap();
                if frame["type"] == "message" {
                    return serde_json::from_str(frame["donnees"].as_str().unwrap()).unwrap();
                }
            }
        }
    }

    async fn send(socket: &mut Socket, data: Value) {
        let frame = json!({ "donnees": data.to_string() });
        socket
            .send(Message::Text(frame.to_string().into()))
            .await
            .unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "demande le serveur : scripts/essai-relais.sh"]
    async fn un_telephone_associe_lit_ses_conversations_a_travers_le_relais() {
        let server = env("MAIL_DOWZE_TEST_SERVEUR");
        let data = std::env::temp_dir().join(format!("relais-essai-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let (commands, mut sent) = tokio::sync::mpsc::unbounded_channel();
        let mut bridge = Bridge::new(data.clone(), commands).unwrap();
        let me = Address::parse("moi@exemple.test").unwrap();
        bridge.observe(&Event::Ready {
            accounts: vec![me.clone()],
            preferences: Preferences::default(),
            messages: vec![Mail {
                id: 1,
                account: me,
                address: Address::parse("marie@exemple.test").unwrap(),
                others: vec![],
                direction: Direction::Incoming,
                auth: AuthStatus::Verified,
                origin: Origin::Live,
                subject: None,
                text: "Salut depuis le relais".into(),
                quote: None,
                links: vec![],
                attachments: vec![],
                at: chrono::Utc::now(),
                read: false,
                delivery: Delivery::Done,
            }],
        });
        bridge
            .start_relay(RelayConfig {
                server: server.clone(),
                token: env("MAIL_DOWZE_TEST_JETON"),
                name: "Mac d'essai".into(),
            })
            .unwrap();
        for _ in 0..100 {
            if bridge.status().relay.unwrap().connected {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(
            bridge.status().relay.unwrap().connected,
            "{:?}",
            bridge.status().relay
        );
        bridge.new_relay_link();
        let link = bridge.status().relay.unwrap().link.unwrap();
        let pairing = link.split_once("#associer=").unwrap().1.to_owned();
        let parts: Vec<&str> = pairing.split('.').collect();
        let (computer, secret, computer_key) =
            (parts[0], unb64(parts[1]).unwrap(), unb64(parts[2]).unwrap());

        let cookie = browser_cookie(
            &server,
            &env("MAIL_DOWZE_TEST_EMAIL"),
            &env("MAIL_DOWZE_TEST_MOT_DE_PASSE"),
        )
        .await;
        let mut socket = phone(&server, computer, &cookie).await;

        // Un téléphone jamais associé est refusé.
        let stranger = chiffre::new_secret();
        send(&mut socket, json!({ "t": "bonjour", "cle": b64(&chiffre::public_bytes(&stranger)), "eph": b64(&chiffre::public_bytes(&chiffre::new_secret())), "n": b64(&chiffre::random::<16>()) })).await;
        assert_eq!(receive(&mut socket).await["t"], "inconnu");

        // Un faux code est refusé.
        let device = chiffre::new_secret();
        let device_key = chiffre::public_bytes(&device);
        let wrong = chiffre::proof(
            &chiffre::random::<16>(),
            "associer",
            &device_key,
            &computer_key,
        );
        send(&mut socket, json!({ "t": "associer", "cle": b64(&device_key), "nom": "iPhone", "preuve": b64(&wrong) })).await;
        assert_eq!(receive(&mut socket).await["t"], "refuse");

        // Association avec le QR code.
        let proof = chiffre::proof(&secret, "associer", &device_key, &computer_key);
        send(&mut socket, json!({ "t": "associer", "cle": b64(&device_key), "nom": "iPhone", "preuve": b64(&proof) })).await;
        let answer = receive(&mut socket).await;
        assert_eq!(answer["t"], "associe");
        let back = unb64(answer["preuve"].as_str().unwrap()).unwrap();
        assert!(chiffre::proof_matches(
            &secret,
            "associe",
            &device_key,
            &computer_key,
            &back
        ));
        assert_eq!(bridge.status().relay.unwrap().devices.len(), 1);
        // Le QR code ne sert qu'une fois.
        assert!(bridge.status().relay.unwrap().link.is_none());

        // Ouverture chiffrée.
        let ephemeral = chiffre::new_secret();
        let device_ephemeral = chiffre::public_bytes(&ephemeral);
        let device_nonce = chiffre::random::<16>();
        send(&mut socket, json!({ "t": "bonjour", "cle": b64(&device_key), "eph": b64(&device_ephemeral), "n": b64(&device_nonce) })).await;
        let hello = receive(&mut socket).await;
        assert_eq!(hello["t"], "bonjour");
        let computer_ephemeral = unb64(hello["eph"].as_str().unwrap()).unwrap();
        let computer_nonce = unb64(hello["n"].as_str().unwrap()).unwrap();
        let exchange = Exchange {
            device_key: &device_key,
            computer_key: &computer_key,
            device_ephemeral: &device_ephemeral,
            computer_ephemeral: &computer_ephemeral,
            device_nonce: &device_nonce,
            computer_nonce: &computer_nonce,
        };
        let mut session = device_side(&exchange, &device, &ephemeral).unwrap();
        assert_eq!(
            session
                .open(&unb64(hello["preuve"].as_str().unwrap()).unwrap())
                .unwrap(),
            b"pret"
        );

        let request = json!({ "id": 1, "m": "GET", "p": "/api/conversations" }).to_string();
        send(
            &mut socket,
            json!({ "t": "c", "d": b64(&session.seal(request.as_bytes())) }),
        )
        .await;
        let reply = receive(&mut socket).await;
        let plain: Value = serde_json::from_slice(
            &session
                .open(&unb64(reply["d"].as_str().unwrap()).unwrap())
                .unwrap(),
        )
        .unwrap();
        assert_eq!(plain["id"], 1);
        assert_eq!(plain["s"], 200);
        let first = &plain["b"]["conversations"][0];
        assert!(
            first["apercu"]
                .as_str()
                .unwrap()
                .contains("Salut depuis le relais")
        );

        // Envoi d'une réponse : elle arrive au moteur de l'ordinateur.
        let key = first["cle"].as_str().unwrap();
        let request = json!({ "id": 2, "m": "POST", "p": "/api/envoyer", "b": { "cle": key, "texte": "Réponse du téléphone" } }).to_string();
        send(
            &mut socket,
            json!({ "t": "c", "d": b64(&session.seal(request.as_bytes())) }),
        )
        .await;
        let reply = receive(&mut socket).await;
        let plain: Value = serde_json::from_slice(
            &session
                .open(&unb64(reply["d"].as_str().unwrap()).unwrap())
                .unwrap(),
        )
        .unwrap();
        assert_eq!(plain["s"], 200, "{plain}");
        match sent.try_recv() {
            Ok(maildowze_core::Command::Send(outgoing)) => {
                assert_eq!(outgoing.text, "Réponse du téléphone")
            }
            other => panic!("{other:?}"),
        }

        // Un message rejoué ou falsifié ferme le canal.
        let mut forged = session.seal(b"{}");
        forged[0] ^= 1;
        send(&mut socket, json!({ "t": "c", "d": b64(&forged) })).await;
        let closed = tokio::time::timeout(Duration::from_secs(5), async {
            while let Some(Ok(message)) = socket.next().await {
                if matches!(message, Message::Close(_)) {
                    return true;
                }
            }
            true
        })
        .await;
        assert_eq!(closed, Ok(true));

        bridge.forget_devices();
        drop(bridge);
        let _ = std::fs::remove_dir_all(data);
    }
}
