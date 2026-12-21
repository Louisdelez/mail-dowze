use std::{env, net::SocketAddr, path::PathBuf};

use anyhow::{Context, Result};

/// Configuration lue dans l'environnement.
#[derive(Debug, Clone)]
pub struct Config {
    pub database_url: String,
    pub bind: SocketAddr,
    /// Adresse publique, sans `/` final (`https://dmail.dowze.ch`).
    pub public_url: String,
    /// Site vitrine et pages du compte.
    pub site_dir: PathBuf,
    /// App web du téléphone (la même que celle servie par l'ordinateur).
    pub app_dir: PathBuf,
    /// Cookies `Secure` dès que l'adresse publique est en HTTPS.
    pub secure_cookies: bool,
    /// Lire l'adresse du client dans `X-Forwarded-For` (derrière edge-01).
    pub trust_proxy: bool,
}

impl Config {
    pub fn from_env() -> Result<Self> {
        let database_url = match env::var("DATABASE_URL_FILE") {
            Ok(path) => std::fs::read_to_string(&path)
                .with_context(|| format!("lecture de DATABASE_URL_FILE ({path})"))?
                .trim()
                .to_owned(),
            Err(_) => {
                env::var("DATABASE_URL").context("DATABASE_URL ou DATABASE_URL_FILE manquant")?
            }
        };
        let public_url = env::var("PUBLIC_URL")
            .unwrap_or_else(|_| "http://localhost:8080".into())
            .trim_end_matches('/')
            .to_owned();
        Ok(Self {
            database_url,
            bind: env::var("BIND")
                .unwrap_or_else(|_| "0.0.0.0:8080".into())
                .parse()
                .context("BIND invalide (ex. 0.0.0.0:8080)")?,
            secure_cookies: public_url.starts_with("https://"),
            public_url,
            site_dir: env::var("SITE_DIR")
                .unwrap_or_else(|_| "apps/serveur/site".into())
                .into(),
            app_dir: env::var("APP_DIR")
                .unwrap_or_else(|_| "crates/bridge/src/web".into())
                .into(),
            trust_proxy: matches!(env::var("TRUST_PROXY").as_deref(), Ok("1" | "true")),
        })
    }
}
