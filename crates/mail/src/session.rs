//! Connexion chiffrée à une boîte IMAP.

use crate::oauth::Secret;
use std::fmt;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use async_imap::error::Error as ImapError;
use async_imap::{Client, Session};
use maildowze_core::{Password, Security, Server};
use rustls_pki_types::{CertificateDer, ServerName, UnixTime};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;
use tokio_rustls::rustls::client::danger::{
    HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier,
};
use tokio_rustls::rustls::crypto::{
    CryptoProvider, verify_tls12_signature, verify_tls13_signature,
};
use tokio_rustls::rustls::{ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme};

pub type Stream = TlsStream<TcpStream>;
pub type Mailbox = Session<Stream>;

#[derive(Debug)]
pub enum Failure {
    /// Adresse ou mot de passe refusé.
    Refused,
    /// Le serveur refuse cette demande précise, mais la connexion reste bonne.
    Declined(String),
    /// Réponse du serveur impossible à comprendre.
    Garbled(String),
    Network(String),
    Local(String),
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused => f.write_str("Mot de passe refusé"),
            Self::Declined(detail)
            | Self::Garbled(detail)
            | Self::Network(detail)
            | Self::Local(detail) => f.write_str(detail),
        }
    }
}

impl From<ImapError> for Failure {
    fn from(error: ImapError) -> Self {
        match error {
            ImapError::No(text) => Self::Declined(text),
            ImapError::Parse(e) => Self::Garbled(e.to_string()),
            // Le lecteur signale aussi une réponse illisible comme une erreur de flux.
            ImapError::Io(e) if e.kind() == std::io::ErrorKind::Other => {
                Self::Garbled(e.to_string())
            }
            e => Self::Network(e.to_string()),
        }
    }
}

impl From<maildowze_storage::Error> for Failure {
    fn from(error: maildowze_storage::Error) -> Self {
        Self::Local(error.to_string())
    }
}

impl From<std::io::Error> for Failure {
    fn from(error: std::io::Error) -> Self {
        Self::Network(error.to_string())
    }
}

/// Ce que parle le serveur : la demande de chiffrement n'est pas la même.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Protocol {
    Imap,
    Smtp,
}

/// Une réponse qui n'arrive jamais ne doit pas bloquer l'app.
pub async fn within<T, E: Into<Failure>>(
    seconds: u64,
    work: impl Future<Output = Result<T, E>>,
) -> Result<T, Failure> {
    match tokio::time::timeout(Duration::from_secs(seconds), work).await {
        Ok(result) => result.map_err(Into::into),
        Err(_) => Err(Failure::Network("Le serveur ne répond pas".into())),
    }
}

/// Ce nom désigne l'ordinateur lui-même : rien ne passe par le réseau.
pub fn is_this_computer(host: &str) -> bool {
    host.parse::<std::net::IpAddr>()
        .is_ok_and(|ip| ip.is_loopback())
}

#[derive(Clone)]
pub struct Connector {
    web: TlsConnector,
    /// Pour les apps du même ordinateur, comme Proton Bridge, qui fabriquent leur certificat.
    local: TlsConnector,
}

impl Connector {
    /// `extra` : autorités acceptées en plus de celles du web, pour les essais.
    pub fn new(extra: Vec<CertificateDer<'static>>) -> Self {
        let mut roots = RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        roots.add_parsable_certificates(extra);
        let provider = Arc::new(tokio_rustls::rustls::crypto::aws_lc_rs::default_provider());
        let builder = || {
            ClientConfig::builder_with_provider(provider.clone())
                .with_safe_default_protocol_versions()
                .expect("versions TLS prises en charge")
        };
        let web = builder()
            .with_root_certificates(roots)
            .with_no_client_auth();
        let local = builder()
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(SameComputer(provider.clone())))
            .with_no_client_auth();
        Self {
            web: TlsConnector::from(Arc::new(web)),
            local: TlsConnector::from(Arc::new(local)),
        }
    }

    /// Ouvre une boîte, sans s'y identifier.
    pub async fn open(&self, server: &Server) -> Result<Client<Stream>, Failure> {
        let stream = self.reach(server, Protocol::Imap).await?;
        let mut client = Client::new(stream);
        if server.security == Security::Tls {
            within(20, client.read_response()).await?;
        }
        Ok(client)
    }

    /// Ouvre une connexion chiffrée, avec un certificat valable pour ce nom.
    pub async fn reach(&self, server: &Server, protocol: Protocol) -> Result<Stream, Failure> {
        let name = ServerName::try_from(server.host.clone())
            .map_err(|_| Failure::Network("Nom de serveur incorrect".into()))?;
        let tls = if is_this_computer(&server.host) {
            &self.local
        } else {
            &self.web
        };
        let addresses = tokio::net::lookup_host((server.host.as_str(), server.port))
            .await
            .map_err(network)?;
        let mut last = Failure::Network("Serveur introuvable".into());
        for address in addresses {
            match within(6, async {
                TcpStream::connect(address).await.map_err(network)
            })
            .await
            {
                Ok(stream) => {
                    return within(20, async {
                        let stream = match (server.security, protocol) {
                            (Security::Tls, _) => stream,
                            (Security::StartTls, Protocol::Imap) => start_tls(stream).await?,
                            (Security::StartTls, Protocol::Smtp) => {
                                crate::smtp::start_tls(stream).await?
                            }
                        };
                        tls.connect(name, stream).await.map_err(network)
                    })
                    .await;
                }
                Err(error) => last = error,
            }
        }
        Err(last)
    }

    pub async fn sign_in(
        &self,
        client: Client<Stream>,
        username: &str,
        password: &Password,
    ) -> Result<Mailbox, Failure> {
        let secret = crate::oauth::secret(self, password).await?;
        within(30, async {
            let signed = match secret {
                Secret::Password(password) => client.login(username, &password.0).await,
                Secret::Token(token) => {
                    let line = Secret::xoauth2(username, &token);
                    client.authenticate("XOAUTH2", XOAuth2(Some(line))).await
                }
            };
            signed.map_err(|(error, _)| match &error {
                // Refus passager, sans rapport avec le mot de passe.
                ImapError::No(text) if is_temporary(text) => Failure::Network(text.clone()),
                ImapError::No(_) | ImapError::Bad(_) | ImapError::Validate(_) => Failure::Refused,
                _ => error.into(),
            })
        })
        .await
    }
}

fn network(error: std::io::Error) -> Failure {
    Failure::Network(error.to_string())
}

/// Présente le jeton une fois. Un refus arrive d'abord comme une question, à laquelle on répond
/// par une ligne vide pour obtenir le refus lui-même.
struct XOAuth2(Option<String>);

impl async_imap::Authenticator for XOAuth2 {
    type Response = String;

    fn process(&mut self, _challenge: &[u8]) -> String {
        self.0.take().unwrap_or_default()
    }
}

/// Demande au serveur de chiffrer la connexion avant d'échanger quoi que ce soit.
async fn start_tls(mut stream: TcpStream) -> Result<TcpStream, Failure> {
    let greeting = read_line(&mut stream).await?;
    if !greeting.to_uppercase().starts_with("* OK") {
        return Err(Failure::Network("Le serveur refuse la connexion".into()));
    }
    stream
        .write_all(b"A1 STARTTLS\r\n")
        .await
        .map_err(network)?;
    loop {
        let line = read_line(&mut stream).await?.to_uppercase();
        if line.starts_with("A1 OK") {
            return Ok(stream);
        }
        if line.starts_with("A1 ") {
            return Err(Failure::Network(
                "Ce serveur ne propose pas de connexion chiffrée".into(),
            ));
        }
    }
}

/// Lit une ligne sans jamais prendre plus : la suite appartient à la connexion chiffrée.
pub async fn read_line(stream: &mut (impl AsyncReadExt + Unpin)) -> Result<String, Failure> {
    let mut line = Vec::new();
    while line.last() != Some(&b'\n') {
        if line.len() > 4096 {
            return Err(Failure::Network("Réponse inattendue du serveur".into()));
        }
        line.push(stream.read_u8().await.map_err(network)?);
    }
    Ok(String::from_utf8_lossy(&line).into_owned())
}

/// Accepte le certificat d'une app du même ordinateur. Les signatures restent vérifiées.
#[derive(Debug)]
struct SameComputer(Arc<CryptoProvider>);

impl ServerCertVerifier for SameComputer {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, tokio_rustls::rustls::Error> {
        if is_this_computer(&name.to_str()) {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(tokio_rustls::rustls::Error::General(
                "certificat local utilisé ailleurs".into(),
            ))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, tokio_rustls::rustls::Error> {
        verify_tls12_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, tokio_rustls::rustls::Error> {
        verify_tls13_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

fn is_temporary(text: &str) -> bool {
    let text = text.to_uppercase();
    ["UNAVAILABLE", "INUSE", "LIMIT", "TOO MANY", "SERVERBUG"]
        .iter()
        .any(|word| text.contains(word))
}
