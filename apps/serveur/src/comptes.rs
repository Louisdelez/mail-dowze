//! Comptes Mail Dowze : inscription, connexion, sessions du navigateur et des ordinateurs.

use std::net::SocketAddr;
use std::sync::LazyLock;

use argon2::Argon2;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use axum::Json;
use axum::extract::{ConnectInfo, FromRef, FromRequestParts, Path, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, Method, header};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::AppState;
use crate::error::{AppError, AppResult};

pub const COOKIE: &str = "md_session";
/// Durée d'une session. Elle se prolonge à chaque usage.
const DAYS: i32 = 180;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Browser,
    Computer,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Browser => "navigateur",
            Self::Computer => "ordinateur",
        }
    }
}

/// Session de la demande : par cookie (navigateur) ou par jeton (app de l'ordinateur).
#[derive(Clone, Debug)]
pub struct Session {
    pub id: Uuid,
    pub account: Uuid,
    pub kind: Kind,
}

pub fn new_token() -> String {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).expect("hasard du système");
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn digest(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

fn bearer(headers: &HeaderMap) -> Option<String> {
    headers
        .get(header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
        .map(str::to_owned)
}

fn cookie(headers: &HeaderMap) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(name, _)| *name == COOKIE)
        .map(|(_, value)| value.to_owned())
}

/// Une demande du navigateur qui change quelque chose doit venir du site lui-même.
pub fn same_origin(headers: &HeaderMap, public_url: &str) -> bool {
    match headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        Some(origin) => origin == public_url,
        None => false,
    }
}

impl<S> FromRequestParts<S> for Session
where
    AppState: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let state = AppState::from_ref(state);
        let (token, from_cookie) = match bearer(&parts.headers) {
            Some(token) => (token, false),
            None => (cookie(&parts.headers).ok_or(AppError::Unauthorized)?, true),
        };
        if from_cookie
            && parts.method != Method::GET
            && !same_origin(&parts.headers, &state.cfg.public_url)
        {
            return Err(AppError::Forbidden);
        }
        let row: Option<(Uuid, Uuid, String)> = sqlx::query_as(
            "UPDATE sessions SET vu_le = now(), expire_le = now() + make_interval(days => $2)
             WHERE jeton = $1 AND expire_le > now() RETURNING id, compte, genre",
        )
        .bind(digest(&token))
        .bind(DAYS)
        .fetch_optional(&state.db)
        .await?;
        let (id, account, kind) = row.ok_or(AppError::Unauthorized)?;
        let kind = if kind == "ordinateur" {
            Kind::Computer
        } else {
            Kind::Browser
        };
        // Le cookie ne vaut que pour le navigateur, le jeton que pour l'app.
        if from_cookie != (kind == Kind::Browser) {
            return Err(AppError::Unauthorized);
        }
        Ok(Session { id, account, kind })
    }
}

async fn hash(password: String) -> AppResult<String> {
    tokio::task::spawn_blocking(move || {
        let salt = SaltString::encode_b64(&{
            let mut bytes = [0; 16];
            getrandom::fill(&mut bytes).expect("hasard du système");
            bytes
        })
        .map_err(|e| anyhow::anyhow!("sel : {e}"))?;
        Argon2::default()
            .hash_password(password.as_bytes(), &salt)
            .map(|h| h.to_string())
            .map_err(|e| anyhow::anyhow!("empreinte : {e}"))
    })
    .await
    .map_err(|e| AppError::Internal(e.into()))?
    .map_err(AppError::Internal)
}

/// Empreinte d'un mot de passe inventé : une adresse inconnue prend autant de temps qu'une connue.
static DECOY: LazyLock<String> = LazyLock::new(|| {
    let salt = SaltString::encode_b64(b"mail-dowze-leurre").expect("sel");
    Argon2::default()
        .hash_password(b"mot de passe leurre", &salt)
        .expect("empreinte")
        .to_string()
});

async fn verify(password: String, stored: String) -> bool {
    tokio::task::spawn_blocking(move || {
        PasswordHash::new(&stored)
            .map(|parsed| {
                Argon2::default()
                    .verify_password(password.as_bytes(), &parsed)
                    .is_ok()
            })
            .unwrap_or(false)
    })
    .await
    .unwrap_or(false)
}

fn client_ip(state: &AppState, headers: &HeaderMap, address: SocketAddr) -> String {
    if state.cfg.trust_proxy
        && let Some(forwarded) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok())
        && let Some(first) = forwarded.split(',').next()
    {
        return first.trim().to_owned();
    }
    address.ip().to_string()
}

fn clean_email(email: &str) -> AppResult<String> {
    let email = email.trim().to_lowercase();
    let valid = email.len() <= 254
        && email.split_once('@').is_some_and(|(local, domain)| {
            !local.is_empty() && domain.contains('.') && !domain.starts_with('.')
        })
        && !email.contains(char::is_whitespace);
    if valid {
        Ok(email)
    } else {
        Err(AppError::bad("Cette adresse e-mail n'est pas valable."))
    }
}

fn check_password(password: &str) -> AppResult<()> {
    let length = password.chars().count();
    if length < 10 {
        return Err(AppError::bad(
            "Le mot de passe doit avoir au moins 10 caractères.",
        ));
    }
    if length > 200 {
        return Err(AppError::bad("Le mot de passe est trop long."));
    }
    Ok(())
}

fn clean_name(name: &str, max: usize) -> String {
    name.trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(max)
        .collect()
}

/// Appareil qui se connecte. Absent : un navigateur, qui reçoit un cookie.
#[derive(Deserialize)]
pub struct Device {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    nom: String,
}

#[derive(Deserialize)]
pub struct SignUp {
    email: String,
    #[serde(rename = "motDePasse")]
    password: String,
    #[serde(default)]
    nom: String,
    appareil: Option<Device>,
}

#[derive(Deserialize)]
pub struct SignIn {
    email: String,
    #[serde(rename = "motDePasse")]
    password: String,
    appareil: Option<Device>,
}

async fn open_session(
    state: &AppState,
    account: Uuid,
    device: Option<Device>,
) -> AppResult<Response> {
    let kind = match &device {
        Some(device) if device.kind == "ordinateur" => Kind::Computer,
        Some(_) => return Err(AppError::bad("Appareil inconnu.")),
        None => Kind::Browser,
    };
    let name = device.map(|d| clean_name(&d.nom, 60)).unwrap_or_default();
    let token = new_token();
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO sessions (jeton, compte, genre, nom, expire_le)
         VALUES ($1, $2, $3, $4, now() + make_interval(days => $5)) RETURNING id",
    )
    .bind(digest(&token))
    .bind(account)
    .bind(kind.as_str())
    .bind(&name)
    .bind(DAYS)
    .fetch_one(&state.db)
    .await?;
    let profile = profile(state, account).await?;
    Ok(match kind {
        Kind::Computer => {
            Json(json!({ "jeton": token, "ordinateur": id, "compte": profile })).into_response()
        }
        Kind::Browser => {
            let mut response = Json(json!({ "compte": profile })).into_response();
            response.headers_mut().insert(
                header::SET_COOKIE,
                session_cookie(state, &token, DAYS as i64 * 86_400),
            );
            response
        }
    })
}

fn session_cookie(state: &AppState, token: &str, max_age: i64) -> HeaderValue {
    let secure = if state.cfg.secure_cookies {
        "; Secure"
    } else {
        ""
    };
    HeaderValue::from_str(&format!(
        "{COOKIE}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age}{secure}"
    ))
    .expect("cookie valable")
}

pub async fn sign_up(
    State(state): State<AppState>,
    ConnectInfo(address): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(asked): Json<SignUp>,
) -> AppResult<Response> {
    if asked.appareil.is_none() && !same_origin(&headers, &state.cfg.public_url) {
        return Err(AppError::Forbidden);
    }
    if !state.limiter.allow(
        &format!("inscription:{}", client_ip(&state, &headers, address)),
        10,
    ) {
        return Err(AppError::TooManyRequests);
    }
    let email = clean_email(&asked.email)?;
    check_password(&asked.password)?;
    let hashed = hash(asked.password).await?;
    let account: Option<Uuid> = sqlx::query_scalar(
        "INSERT INTO comptes (email, mot_de_passe, nom) VALUES ($1, $2, $3)
         ON CONFLICT (email) DO NOTHING RETURNING id",
    )
    .bind(&email)
    .bind(hashed)
    .bind(clean_name(&asked.nom, 60))
    .fetch_optional(&state.db)
    .await?;
    let account = account.ok_or_else(|| {
        AppError::Conflict("Un compte existe déjà avec cette adresse. Connecte-toi plutôt.".into())
    })?;
    tracing::info!("nouveau compte");
    open_session(&state, account, asked.appareil).await
}

pub async fn sign_in(
    State(state): State<AppState>,
    ConnectInfo(address): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(asked): Json<SignIn>,
) -> AppResult<Response> {
    if asked.appareil.is_none() && !same_origin(&headers, &state.cfg.public_url) {
        return Err(AppError::Forbidden);
    }
    let email = clean_email(&asked.email).unwrap_or_default();
    let ip_key = format!("connexion:{}", client_ip(&state, &headers, address));
    let email_key = format!("adresse:{email}");
    if !state.limiter.allow(&ip_key, 30) || !state.limiter.allow(&email_key, 10) {
        return Err(AppError::TooManyRequests);
    }
    let row: Option<(Uuid, String)> =
        sqlx::query_as("SELECT id, mot_de_passe FROM comptes WHERE email = $1")
            .bind(&email)
            .fetch_optional(&state.db)
            .await?;
    let stored = row
        .as_ref()
        .map_or_else(|| DECOY.clone(), |(_, hash)| hash.clone());
    let matches = verify(asked.password, stored).await;
    let Some((account, _)) = row.filter(|_| matches) else {
        return Err(AppError::bad("Adresse ou mot de passe incorrect."));
    };
    state.limiter.forget(&email_key);
    open_session(&state, account, asked.appareil).await
}

pub async fn sign_out(State(state): State<AppState>, session: Session) -> AppResult<Response> {
    sqlx::query("DELETE FROM sessions WHERE id = $1")
        .bind(session.id)
        .execute(&state.db)
        .await?;
    state.hub.drop_computer(session.id);
    let mut response = Json(json!({})).into_response();
    response
        .headers_mut()
        .insert(header::SET_COOKIE, session_cookie(&state, "", 0));
    Ok(response)
}

/// Session telle que la lit la page du compte : id, genre, nom, dernière visite, clé publique.
type SessionRow = (
    Uuid,
    String,
    String,
    chrono::DateTime<chrono::Utc>,
    Option<String>,
);

/// Ce que montre la page du compte.
pub async fn profile(state: &AppState, account: Uuid) -> AppResult<Value> {
    let (email, name, created): (String, String, chrono::DateTime<chrono::Utc>) =
        sqlx::query_as("SELECT email, nom, cree_le FROM comptes WHERE id = $1")
            .bind(account)
            .fetch_one(&state.db)
            .await?;
    let sessions: Vec<SessionRow> = sqlx::query_as(
        "SELECT id, genre, nom, vu_le, cle_publique FROM sessions
         WHERE compte = $1 AND expire_le > now() ORDER BY vu_le DESC",
    )
    .bind(account)
    .fetch_all(&state.db)
    .await?;
    let boxes: Vec<(String, String, String, Value)> = sqlx::query_as(
        "SELECT adresse, service, nom, reglages FROM boites WHERE compte = $1 ORDER BY position, adresse",
    )
    .bind(account)
    .fetch_all(&state.db)
    .await?;
    let saved: Option<chrono::DateTime<chrono::Utc>> =
        sqlx::query_scalar("SELECT modifie_le FROM preferences WHERE compte = $1")
            .bind(account)
            .fetch_optional(&state.db)
            .await?;
    let computers: Vec<Value> = sessions
        .iter()
        .filter(|(_, kind, ..)| kind == "ordinateur")
        .map(|(id, _, name, seen, key)| {
            json!({
                "id": id, "nom": name, "vuLe": seen,
                "enLigne": state.hub.is_online(*id), "pret": key.is_some(),
            })
        })
        .collect();
    let browsers: Vec<Value> = sessions
        .iter()
        .filter(|(_, kind, ..)| kind == "navigateur")
        .map(|(id, _, _, seen, _)| json!({ "id": id, "vuLe": seen }))
        .collect();
    Ok(json!({
        "email": email,
        "nom": name,
        "creeLe": created,
        "ordinateurs": computers,
        "navigateurs": browsers,
        "boites": boxes.into_iter().map(|(address, service, name, settings)| json!({
            "adresse": address, "service": service, "nom": name, "reglages": settings,
        })).collect::<Vec<_>>(),
        "preferencesLe": saved,
    }))
}

pub async fn me(State(state): State<AppState>, session: Session) -> AppResult<Json<Value>> {
    let mut profile = profile(&state, session.account).await?;
    profile["session"] = json!(session.id);
    Ok(Json(profile))
}

/// Déconnecte un navigateur ou un ordinateur du compte.
pub async fn revoke(
    State(state): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
) -> AppResult<Json<Value>> {
    let done = sqlx::query("DELETE FROM sessions WHERE id = $1 AND compte = $2")
        .bind(id)
        .bind(session.account)
        .execute(&state.db)
        .await?;
    if done.rows_affected() == 0 {
        return Err(AppError::NotFound);
    }
    state.hub.drop_computer(id);
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
pub struct NewPassword {
    #[serde(rename = "ancien")]
    old: String,
    #[serde(rename = "nouveau")]
    new: String,
}

pub async fn change_password(
    State(state): State<AppState>,
    session: Session,
    Json(asked): Json<NewPassword>,
) -> AppResult<Json<Value>> {
    if !state
        .limiter
        .allow(&format!("mot-de-passe:{}", session.account), 10)
    {
        return Err(AppError::TooManyRequests);
    }
    check_password(&asked.new)?;
    let stored: String = sqlx::query_scalar("SELECT mot_de_passe FROM comptes WHERE id = $1")
        .bind(session.account)
        .fetch_one(&state.db)
        .await?;
    if !verify(asked.old, stored).await {
        return Err(AppError::bad("L'ancien mot de passe est incorrect."));
    }
    let hashed = hash(asked.new).await?;
    sqlx::query("UPDATE comptes SET mot_de_passe = $1 WHERE id = $2")
        .bind(hashed)
        .bind(session.account)
        .execute(&state.db)
        .await?;
    // Les autres navigateurs doivent se reconnecter ; les ordinateurs restent connectés.
    sqlx::query("DELETE FROM sessions WHERE compte = $1 AND genre = 'navigateur' AND id <> $2")
        .bind(session.account)
        .bind(session.id)
        .execute(&state.db)
        .await?;
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
pub struct Removal {
    #[serde(rename = "motDePasse")]
    password: String,
}

/// Supprime le compte et tout ce qu'il garde.
pub async fn delete_account(
    State(state): State<AppState>,
    session: Session,
    Json(asked): Json<Removal>,
) -> AppResult<Response> {
    if !state
        .limiter
        .allow(&format!("suppression:{}", session.account), 10)
    {
        return Err(AppError::TooManyRequests);
    }
    let stored: String = sqlx::query_scalar("SELECT mot_de_passe FROM comptes WHERE id = $1")
        .bind(session.account)
        .fetch_one(&state.db)
        .await?;
    if !verify(asked.password, stored).await {
        return Err(AppError::bad("Mot de passe incorrect."));
    }
    let computers: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM sessions WHERE compte = $1")
        .bind(session.account)
        .fetch_all(&state.db)
        .await?;
    sqlx::query("DELETE FROM comptes WHERE id = $1")
        .bind(session.account)
        .execute(&state.db)
        .await?;
    for id in computers {
        state.hub.drop_computer(id);
    }
    tracing::info!("compte supprimé");
    let mut response = Json(json!({})).into_response();
    response
        .headers_mut()
        .insert(header::SET_COOKIE, session_cookie(&state, "", 0));
    Ok(response)
}
