//! Ce que le compte garde pour l'app : préférences et boîtes mail ajoutées (sans mot de passe).

use axum::Json;
use axum::extract::State;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::AppState;
use crate::comptes::Session;
use crate::error::{AppError, AppResult};

/// Au-delà, les préférences sont refusées : elles ne contiennent que des réglages et des adresses.
const PREFERENCES_MAX: usize = 1024 * 1024;
const BOXES_MAX: usize = 50;

pub async fn read_preferences(
    State(state): State<AppState>,
    session: Session,
) -> AppResult<Json<Value>> {
    let row: Option<(Value, chrono::DateTime<chrono::Utc>)> =
        sqlx::query_as("SELECT donnees, modifie_le FROM preferences WHERE compte = $1")
            .bind(session.account)
            .fetch_optional(&state.db)
            .await?;
    Ok(Json(match row {
        Some((data, at)) => json!({ "preferences": data, "modifieLe": at }),
        None => json!({ "preferences": null }),
    }))
}

#[derive(Deserialize)]
pub struct Preferences {
    preferences: Value,
}

pub async fn write_preferences(
    State(state): State<AppState>,
    session: Session,
    Json(asked): Json<Preferences>,
) -> AppResult<Json<Value>> {
    if !asked.preferences.is_object() {
        return Err(AppError::bad("Préférences illisibles."));
    }
    if asked.preferences.to_string().len() > PREFERENCES_MAX {
        return Err(AppError::bad("Préférences trop lourdes."));
    }
    sqlx::query(
        "INSERT INTO preferences (compte, donnees) VALUES ($1, $2)
         ON CONFLICT (compte) DO UPDATE SET donnees = EXCLUDED.donnees, modifie_le = now()",
    )
    .bind(session.account)
    .bind(&asked.preferences)
    .execute(&state.db)
    .await?;
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
pub struct Mailbox {
    adresse: String,
    #[serde(default)]
    service: String,
    #[serde(default)]
    nom: String,
    #[serde(default)]
    reglages: Value,
}

#[derive(Deserialize)]
pub struct Mailboxes {
    boites: Vec<Mailbox>,
}

/// Mots que les réglages d'une boîte ne doivent jamais contenir : ce serait un secret.
const FORBIDDEN: &[&str] = &[
    "password",
    "motdepasse",
    "mot_de_passe",
    "secret",
    "token",
    "jeton",
];

fn has_secret(value: &Value) -> bool {
    match value {
        Value::Object(map) => map.iter().any(|(key, value)| {
            let key = key.to_lowercase().replace(['-', ' '], "");
            FORBIDDEN.iter().any(|word| key.contains(word)) || has_secret(value)
        }),
        Value::Array(items) => items.iter().any(has_secret),
        _ => false,
    }
}

pub async fn write_mailboxes(
    State(state): State<AppState>,
    session: Session,
    Json(asked): Json<Mailboxes>,
) -> AppResult<Json<Value>> {
    if asked.boites.len() > BOXES_MAX {
        return Err(AppError::bad("Trop de boîtes."));
    }
    let mut transaction = state.db.begin().await?;
    sqlx::query("DELETE FROM boites WHERE compte = $1")
        .bind(session.account)
        .execute(&mut *transaction)
        .await?;
    for (position, mailbox) in asked.boites.iter().enumerate() {
        let address = mailbox.adresse.trim().to_lowercase();
        if address.len() > 254 || !address.contains('@') {
            return Err(AppError::bad("Adresse de boîte illisible."));
        }
        let settings = if mailbox.reglages.is_null() {
            json!({})
        } else {
            mailbox.reglages.clone()
        };
        if has_secret(&settings) || settings.to_string().len() > 4096 {
            return Err(AppError::bad(
                "Les réglages d'une boîte ne doivent contenir aucun mot de passe.",
            ));
        }
        sqlx::query(
            "INSERT INTO boites (compte, adresse, service, nom, reglages, position)
             VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT DO NOTHING",
        )
        .bind(session.account)
        .bind(address)
        .bind(mailbox.service.chars().take(60).collect::<String>())
        .bind(mailbox.nom.chars().take(60).collect::<String>())
        .bind(settings)
        .bind(position as i32)
        .execute(&mut *transaction)
        .await?;
    }
    transaction.commit().await?;
    Ok(Json(json!({})))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_mot_de_passe_dans_les_reglages_est_repere() {
        assert!(has_secret(&json!({ "imap": { "motDePasse": "x" } })));
        assert!(has_secret(&json!({ "OAuth-Token": "x" })));
        assert!(!has_secret(
            &json!({ "imap": { "hote": "imap.exemple.ch", "port": 993 } })
        ));
    }
}
