//! Petit client HTTPS pour les services web : connexion par la page, nouvelles versions.
//!
//! Il passe par les mêmes connexions chiffrées et autorités que les boîtes mail.

use std::time::Duration;

use maildowze_core::{Directory, Security, Server};
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::session::{Connector, Failure, Protocol};

/// Lit une adresse HTTPS, ou y envoie `body` (type, contenu), et renvoie la réponse JSON.
pub async fn fetch(
    connector: &Connector,
    url: &str,
    body: Option<(&str, &str)>,
) -> Result<(u16, Value), Failure> {
    let (code, content) = fetch_raw(connector, url, body).await?;
    Ok((
        code,
        serde_json::from_slice(&content).unwrap_or(Value::Null),
    ))
}

/// Comme [`fetch`], mais renvoie le contenu tel quel, octet pour octet.
pub async fn fetch_raw(
    connector: &Connector,
    url: &str,
    body: Option<(&str, &str)>,
) -> Result<(u16, Vec<u8>), Failure> {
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
    let path = if path.is_empty() { "/" } else { path };
    // Un nom générique : rien sur l'ordinateur ni sur la personne.
    let mut request = format!(
        "{} {path} HTTP/1.1\r\nHost: {authority}\r\nUser-Agent: Mail-Dowze\r\n\
         Accept: application/json\r\nConnection: close\r\n",
        if body.is_some() { "POST" } else { "GET" }
    );
    match body {
        Some((kind, content)) => request.push_str(&format!(
            "Content-Type: {kind}\r\nContent-Length: {}\r\n\r\n{content}",
            content.len()
        )),
        None => request.push_str("\r\n"),
    }
    let mut reply = Vec::new();
    tokio::time::timeout(Duration::from_secs(30), async {
        stream.write_all(request.as_bytes()).await?;
        // Certains serveurs ferment sans prévenir : ce qui est déjà lu suffit.
        let _ = stream.read_to_end(&mut reply).await;
        Ok::<_, std::io::Error>(())
    })
    .await
    .map_err(|_| Failure::Network("Le service ne répond pas".into()))?
    .map_err(|e| Failure::Network(e.to_string()))?;
    read(&reply)
}

/// Appel au serveur du compte Mail Dowze : méthode, jeton de l'ordinateur et corps JSON.
///
/// En `http://`, seulement vers cet ordinateur (essais) : le jeton ne passe jamais en clair ailleurs.
pub async fn call(
    connector: &Connector,
    method: &str,
    url: &str,
    token: Option<&str>,
    body: Option<&Value>,
) -> Result<(u16, Value), Failure> {
    let wrong = || Failure::Local(format!("Adresse incorrecte : {url}"));
    let (secure, rest) = match (url.strip_prefix("https://"), url.strip_prefix("http://")) {
        (Some(rest), _) => (true, rest),
        (None, Some(rest)) => (false, rest),
        _ => return Err(wrong()),
    };
    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => (host, port.parse().map_err(|_| wrong())?),
        None => (authority, if secure { 443 } else { 80 }),
    };
    let path = if path.is_empty() { "/" } else { path };
    let content = body.map(Value::to_string).unwrap_or_default();
    let mut request = format!(
        "{method} {path} HTTP/1.1\r\nHost: {authority}\r\nUser-Agent: Mail-Dowze\r\n\
         Accept: application/json\r\nConnection: close\r\n"
    );
    if let Some(token) = token {
        request.push_str(&format!("Authorization: Bearer {token}\r\n"));
    }
    if body.is_some() {
        request.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            content.len()
        ));
    }
    request.push_str("\r\n");
    request.push_str(&content);
    let mut reply = Vec::new();
    let exchange = async {
        if secure {
            let server = Server {
                host: host.to_owned(),
                port,
                security: Security::Tls,
                username: None,
            };
            let mut stream = connector.reach(&server, Protocol::Smtp).await?;
            stream
                .write_all(request.as_bytes())
                .await
                .map_err(network)?;
            let _ = stream.read_to_end(&mut reply).await;
        } else {
            if !matches!(host, "localhost" | "127.0.0.1" | "[::1]") {
                return Err(Failure::Local(
                    "Le serveur du compte doit être en https.".into(),
                ));
            }
            let mut stream = tokio::net::TcpStream::connect((host.trim_matches(['[', ']']), port))
                .await
                .map_err(network)?;
            stream
                .write_all(request.as_bytes())
                .await
                .map_err(network)?;
            let _ = stream.read_to_end(&mut reply).await;
        }
        Ok(())
    };
    tokio::time::timeout(Duration::from_secs(30), exchange)
        .await
        .map_err(|_| Failure::Network("Le serveur Mail Dowze ne répond pas".into()))??;
    let (code, content) = read(&reply)?;
    Ok((
        code,
        serde_json::from_slice(&content).unwrap_or(Value::Null),
    ))
}

fn network(error: std::io::Error) -> Failure {
    Failure::Network(error.to_string())
}

fn read(reply: &[u8]) -> Result<(u16, Vec<u8>), Failure> {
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
    Ok((code, body))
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

/// Dernière version publiée.
const RELEASES: &str = "https://api.github.com/repos/Louisdelez/mail-dowze/releases/latest";

/// Numéro et page de la dernière version publiée, si elle est plus récente que celle-ci.
pub async fn newer_version(connector: &Connector) -> Result<Option<(String, String)>, Failure> {
    let (code, release) = fetch(connector, RELEASES, None).await?;
    // Pas encore de version publiée.
    if code != 200 {
        return Ok(None);
    }
    let (Some(tag), Some(page)) = (release["tag_name"].as_str(), release["html_url"].as_str())
    else {
        return Ok(None);
    };
    let version = tag.trim_start_matches('v');
    let current = env!("CARGO_PKG_VERSION");
    Ok(is_newer(version, current).then(|| (version.to_owned(), page.to_owned())))
}

/// Liste des entreprises vérifiées, publiée avec le code.
const BRANDS: &str =
    "https://raw.githubusercontent.com/Louisdelez/mail-dowze/main/crates/core/data/marques";

/// Liste signée plus récente que `known`, avec son texte et sa signature pour la garder.
pub async fn newer_brands(
    connector: &Connector,
    known: u32,
) -> Result<Option<(Directory, String, String)>, Failure> {
    let (code, base) = fetch_raw(connector, &format!("{BRANDS}.json"), None).await?;
    let (signed, signature) = fetch_raw(connector, &format!("{BRANDS}.sig"), None).await?;
    if code != 200 || signed != 200 {
        return Ok(None);
    }
    let base = String::from_utf8_lossy(&base).into_owned();
    let signature = String::from_utf8_lossy(&signature).into_owned();
    // Une liste mal signée est ignorée : l'ancienne reste en place.
    Ok(Directory::signed(&base, &signature)
        .ok()
        .filter(|d| d.version > known)
        .map(|d| (d, base, signature)))
}

fn is_newer(candidate: &str, current: &str) -> bool {
    let numbers = |v: &str| -> Vec<u64> { v.split('.').map(|n| n.parse().unwrap_or(0)).collect() };
    // Une préversion (« 0.3.0-beta ») n'est pas proposée.
    !candidate.contains(['-', '+']) && numbers(candidate) > numbers(current)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn une_reponse_decoupee_se_recolle() {
        let reply = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\n{\"a\"\r\n3\r\n:1}\r\n0\r\n\r\n";
        assert_eq!(read(reply).unwrap(), (200, b"{\"a\":1}".to_vec()));
    }

    #[test]
    fn seule_une_version_plus_recente_est_proposee() {
        assert!(is_newer("0.2.0", "0.1.0"));
        assert!(is_newer("0.10.0", "0.9.3"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("0.2.0-beta", "0.1.0"));
        assert!(!is_newer("0.0.9", "0.1.0"));
    }
}
