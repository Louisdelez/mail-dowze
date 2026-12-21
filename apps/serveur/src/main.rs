//! Serveur de dmail.dowze.ch : site vitrine, comptes Mail Dowze et relais chiffré.

mod comptes;
mod config;
mod donnees;
mod error;
mod limite;
mod relais;
mod versions;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use axum::Router;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Redirect;
use axum::routing::{delete, get, get_service, post};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use tower_http::services::{ServeDir, ServeFile};
use tower_http::set_header::SetResponseHeaderLayer;

#[derive(Clone)]
pub struct AppState {
    pub db: PgPool,
    pub cfg: Arc<config::Config>,
    pub limiter: Arc<limite::Limiter>,
    pub hub: Arc<relais::Hub>,
    pub versions: Arc<versions::Versions>,
}

const CSP: &str = "default-src 'self'; img-src 'self' data:; style-src 'self'; script-src 'self'; \
                   connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'";

async fn healthz(State(state): State<AppState>) -> (StatusCode, &'static str) {
    match sqlx::query("SELECT 1").execute(&state.db).await {
        Ok(_) => (StatusCode::OK, "ok"),
        Err(_) => (StatusCode::SERVICE_UNAVAILABLE, "base injoignable"),
    }
}

pub fn router(state: AppState) -> Router {
    let site = state.cfg.site_dir.clone();
    let page = |file: &str| get_service(ServeFile::new(site.join(file)));
    let api = Router::new()
        .route("/inscription", post(comptes::sign_up))
        .route("/connexion", post(comptes::sign_in))
        .route("/deconnexion", post(comptes::sign_out))
        .route("/compte", get(comptes::me))
        .route("/compte/mot-de-passe", post(comptes::change_password))
        .route("/compte/supprimer", post(comptes::delete_account))
        .route("/sessions/{id}", delete(comptes::revoke))
        .route(
            "/preferences",
            get(donnees::read_preferences).put(donnees::write_preferences),
        )
        .route("/boites", axum::routing::put(donnees::write_mailboxes))
        .route("/relais", get(relais::connect))
        .route("/versions", get(versions::latest))
        .layer(SetResponseHeaderLayer::overriding(
            header::CACHE_CONTROL,
            HeaderValue::from_static("no-store"),
        ));
    Router::new()
        .nest("/api", api)
        .route("/healthz", get(healthz))
        .route("/", page("index.html"))
        .route("/compte", get(|| async { Redirect::permanent("/compte/") }))
        .route("/compte/", page("compte.html"))
        .route("/telecharger", page("telecharger.html"))
        .route("/confidentialite", page("confidentialite.html"))
        .route("/app", get(|| async { Redirect::permanent("/app/") }))
        .nest_service("/app/", ServeDir::new(&state.cfg.app_dir))
        .fallback_service(ServeDir::new(&site))
        // Les préférences d'un gros carnet d'adresses tiennent dans 1 Mo.
        .layer(DefaultBodyLimit::max(1536 * 1024))
        .layer(SetResponseHeaderLayer::if_not_present(
            header::CACHE_CONTROL,
            HeaderValue::from_static("no-cache"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::REFERRER_POLICY,
            HeaderValue::from_static("no-referrer"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(CSP),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::STRICT_TRANSPORT_SECURITY,
            HeaderValue::from_static("max-age=31536000"),
        ))
        .with_state(state)
}

/// Ménage horaire : sessions expirées.
fn spawn_cleanup(db: PgPool) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(3600));
        loop {
            tick.tick().await;
            if let Err(e) = sqlx::query("DELETE FROM sessions WHERE expire_le < now()")
                .execute(&db)
                .await
            {
                tracing::warn!("ménage des sessions : {e}");
            }
        }
    });
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "mail_dowze_serveur=info".into()),
        )
        .init();
    let cfg = config::Config::from_env()?;
    let db = PgPoolOptions::new()
        .max_connections(10)
        .acquire_timeout(Duration::from_secs(10))
        .connect(&cfg.database_url)
        .await
        .context("connexion à PostgreSQL impossible")?;
    sqlx::migrate!().run(&db).await.context("migrations")?;
    spawn_cleanup(db.clone());
    let bind = cfg.bind;
    tracing::info!("Mail Dowze écoute sur {bind} ({})", cfg.public_url);
    let state = AppState {
        db,
        cfg: Arc::new(cfg),
        limiter: Arc::default(),
        hub: Arc::default(),
        versions: Arc::default(),
    };
    let listener = tokio::net::TcpListener::bind(bind).await?;
    axum::serve(
        listener,
        router(state).into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async {
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("signal");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = term.recv() => {}
        }
    })
    .await?;
    Ok(())
}
