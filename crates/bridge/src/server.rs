//! Serveur HTTPS : certificat fabriqué sur ce PC, une connexion par téléphone.

use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::path::Path;
use std::sync::Arc;

use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use sha2::{Digest, Sha256};
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::rustls::pki_types::pem::PemObject;
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer};

use crate::{Config, Shared};

/// Port proposé d'abord, pour que l'adresse du téléphone reste la même.
const USUAL_PORT: u16 = 47210;

pub async fn serve(
    config: Config,
    shared: Arc<Shared>,
    ready: std::sync::mpsc::Sender<Result<(String, String), String>>,
    stopped: oneshot::Receiver<()>,
) {
    let started = async {
        let listener = match config.listen.port() {
            0 => match TcpListener::bind((config.listen.ip(), USUAL_PORT)).await {
                Ok(listener) => listener,
                Err(_) => TcpListener::bind(config.listen).await?,
            },
            _ => TcpListener::bind(config.listen).await?,
        };
        let port = listener.local_addr()?.port();
        let host = if config.listen.ip().is_unspecified() {
            local_ip().map_or("localhost".to_owned(), |ip| ip.to_string())
        } else {
            config.listen.ip().to_string()
        };
        let (acceptor, fingerprint) = if config.plain {
            (None, String::new())
        } else {
            let (acceptor, fingerprint) = tls(&config.data, &host)?;
            (Some(acceptor), fingerprint)
        };
        let scheme = if config.plain { "http" } else { "https" };
        Ok::<_, std::io::Error>((
            listener,
            acceptor,
            format!("{scheme}://{host}:{port}"),
            fingerprint,
        ))
    };
    let (listener, acceptor, address, fingerprint) = match started.await {
        Ok(started) => started,
        Err(error) => {
            let _ = ready.send(Err(format!("Le pont ne peut pas démarrer : {error}")));
            return;
        }
    };
    let _ = ready.send(Ok((address, fingerprint)));

    let accepting = async {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                continue;
            };
            let (shared, acceptor) = (shared.clone(), acceptor.clone());
            tokio::spawn(async move {
                let service =
                    service_fn(move |request| crate::api::handle(shared.clone(), request));
                let builder = http1::Builder::new();
                let _ = match acceptor {
                    Some(acceptor) => match acceptor.accept(stream).await {
                        Ok(stream) => {
                            builder
                                .serve_connection(TokioIo::new(stream), service)
                                .await
                        }
                        Err(_) => return,
                    },
                    None => {
                        builder
                            .serve_connection(TokioIo::new(stream), service)
                            .await
                    }
                };
            });
        }
    };
    tokio::select! {
        () = accepting => {}
        _ = stopped => {}
    }
}

/// Certificat gardé d'une fois à l'autre : son empreinte ne change pas.
fn tls(data: &Path, host: &str) -> std::io::Result<(TlsAcceptor, String)> {
    let invalid = |e: String| std::io::Error::other(e);
    let (cert_file, key_file) = (data.join("pont.crt"), data.join("pont.key"));
    if !cert_file.exists() || !key_file.exists() {
        let mut names = vec!["localhost".to_owned(), "127.0.0.1".to_owned()];
        if host != "localhost" {
            names.push(host.to_owned());
        }
        let made = rcgen::generate_simple_self_signed(names).map_err(|e| invalid(e.to_string()))?;
        std::fs::create_dir_all(data)?;
        std::fs::write(&cert_file, made.cert.pem())?;
        std::fs::write(&key_file, made.key_pair.serialize_pem())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&key_file, std::fs::Permissions::from_mode(0o600))?;
        }
    }
    let cert = CertificateDer::from_pem_file(&cert_file).map_err(|e| invalid(e.to_string()))?;
    let key = PrivateKeyDer::from_pem_file(&key_file).map_err(|e| invalid(e.to_string()))?;
    let fingerprint = Sha256::digest(&cert)
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(":");
    let provider = Arc::new(tokio_rustls::rustls::crypto::aws_lc_rs::default_provider());
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| invalid(e.to_string()))?
        .with_no_client_auth()
        .with_single_cert(vec![cert], key)
        .map_err(|e| invalid(e.to_string()))?;
    Ok((TlsAcceptor::from(Arc::new(config)), fingerprint))
}

/// Adresse de ce PC sur le réseau local. Aucun paquet ne part : on demande seulement au
/// système par où il passerait.
fn local_ip() -> Option<IpAddr> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect(SocketAddr::from(([192, 0, 2, 1], 9))).ok()?;
    Some(socket.local_addr().ok()?.ip()).filter(|ip| !ip.is_unspecified())
}
