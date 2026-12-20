//! Le pont de bout en bout : association, conversations, envoi, et connexion chiffrée.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Arc;

use chrono::Utc;
use maildowze_bridge::{Bridge, Config};
use maildowze_core::{
    Address, AuthStatus, Command, Delivery, Direction, Event, Message, Origin, Preferences,
};
use tokio::sync::mpsc::unbounded_channel;

fn folder(name: &str) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!("pont-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

fn message(id: u64, text: &str) -> Message {
    Message {
        id,
        account: Address::parse("moi@exemple.ch").unwrap(),
        address: Address::parse("marie@exemple.ch").unwrap(),
        others: vec![],
        direction: Direction::Incoming,
        auth: AuthStatus::Verified,
        origin: Origin::Live,
        subject: None,
        text: text.into(),
        quote: None,
        links: vec![],
        attachments: vec![],
        at: Utc::now(),
        read: false,
        delivery: Delivery::Done,
    }
}

/// Demande HTTP simple ; renvoie le code et le corps.
fn ask(address: &str, method: &str, path: &str, token: Option<&str>, body: &str) -> (u16, String) {
    let host = address.trim_start_matches("http://");
    let mut stream = TcpStream::connect(host).unwrap();
    let auth = token.map_or(String::new(), |t| format!("Authorization: Bearer {t}\r\n"));
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: {host}\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut reply = String::new();
    stream.read_to_string(&mut reply).unwrap();
    let code = reply.split_whitespace().nth(1).unwrap().parse().unwrap();
    let body = reply.split_once("\r\n\r\n").unwrap().1.to_owned();
    (code, body)
}

fn json(text: &str) -> serde_json::Value {
    serde_json::from_str(text).unwrap()
}

#[test]
fn un_telephone_associe_lit_et_envoie() {
    let (commands, mut sent) = unbounded_channel();
    let bridge = Bridge::start(
        Config {
            data: folder("essai"),
            listen: ([127, 0, 0, 1], 0).into(),
            plain: true,
        },
        commands,
    )
    .unwrap();
    let address = bridge.status().address;
    bridge.observe(&Event::Ready {
        accounts: vec![Address::parse("moi@exemple.ch").unwrap()],
        preferences: Preferences::default(),
        messages: vec![message(1, "Salut !"), message(2, "Tu viens ?")],
    });

    // Sans association, rien n'est lisible.
    let (code, _) = ask(&address, "GET", "/api/conversations", None, "");
    assert_eq!(code, 401);
    let (code, _) = ask(&address, "GET", "/api/conversations", Some("invente"), "");
    assert_eq!(code, 401);
    let (code, page) = ask(&address, "GET", "/", None, "");
    assert!(code == 200 && page.contains("Mail Dowze"));

    let pairing = bridge.new_code();
    let (code, _) = ask(
        &address,
        "POST",
        "/api/appairer",
        None,
        r#"{"code":"12345678","nom":"x"}"#,
    );
    assert_eq!(code, 403);
    let body = format!(r#"{{"code":"{pairing}","nom":"iPhone de test"}}"#);
    let (code, answer) = ask(&address, "POST", "/api/appairer", None, &body);
    assert_eq!(code, 200, "{answer}");
    let token = json(&answer)["jeton"].as_str().unwrap().to_owned();
    // Le code ne sert qu'une fois.
    assert_eq!(ask(&address, "POST", "/api/appairer", None, &body).0, 403);
    assert_eq!(bridge.status().devices.len(), 1);

    let (_, list) = ask(&address, "GET", "/api/conversations", Some(&token), "");
    let list = json(&list);
    let first = &list["conversations"][0];
    assert_eq!(first["nonLus"], 2);
    let key = first["cle"].as_str().unwrap().to_owned();
    let (_, thread) = ask(
        &address,
        "GET",
        &format!("/api/conversation?cle={key}"),
        Some(&token),
        "",
    );
    assert_eq!(json(&thread)["messages"][1]["texte"], "Tu viens ?");

    let body = format!(r#"{{"cle":"{key}"}}"#);
    assert_eq!(
        ask(&address, "POST", "/api/lire", Some(&token), &body).0,
        200
    );
    assert!(matches!(sent.try_recv(), Ok(Command::MarkRead(ids)) if ids.len() == 2));

    let body = format!(r#"{{"cle":"{key}","texte":"Oui, j'arrive"}}"#);
    assert_eq!(
        ask(&address, "POST", "/api/envoyer", Some(&token), &body).0,
        200
    );
    match sent.try_recv() {
        Ok(Command::Send(outgoing)) => {
            assert_eq!(outgoing.text, "Oui, j'arrive");
            assert_eq!(outgoing.to[0].to_string(), "marie@exemple.ch");
            assert_eq!(outgoing.account.to_string(), "moi@exemple.ch");
        }
        other => panic!("{other:?}"),
    }

    bridge.forget_devices();
    assert_eq!(
        ask(&address, "GET", "/api/conversations", Some(&token), "").0,
        401
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn la_connexion_est_chiffree_avec_le_certificat_affiche() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio_rustls::TlsConnector;
    use tokio_rustls::rustls::pki_types::pem::PemObject;
    use tokio_rustls::rustls::pki_types::{CertificateDer, ServerName};
    use tokio_rustls::rustls::{ClientConfig, RootCertStore};

    let data = folder("tls");
    let (commands, _sent) = unbounded_channel();
    let bridge = Bridge::start(
        Config {
            data: data.clone(),
            listen: ([127, 0, 0, 1], 0).into(),
            plain: false,
        },
        commands,
    )
    .unwrap();
    let status = bridge.status();
    assert!(status.address.starts_with("https://127.0.0.1:"));

    let cert = CertificateDer::from_pem_file(data.join("pont.crt")).unwrap();
    let mut roots = RootCertStore::empty();
    roots.add(cert).unwrap();
    let provider = Arc::new(tokio_rustls::rustls::crypto::aws_lc_rs::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let port: u16 = status.address.rsplit(':').next().unwrap().parse().unwrap();
    let stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    let mut tls = TlsConnector::from(Arc::new(config))
        .connect(ServerName::try_from("127.0.0.1").unwrap(), stream)
        .await
        .unwrap();
    tls.write_all(b"GET / HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
        .await
        .unwrap();
    let mut page = String::new();
    tls.read_to_string(&mut page).await.unwrap();
    assert!(page.starts_with("HTTP/1.1 200") && page.contains("Mail Dowze"));
    assert_eq!(status.fingerprint.split(':').count(), 32);
}
