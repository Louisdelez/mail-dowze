//! Dernière version publiée sur GitHub, pour les liens directs de la page Télécharger.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::State;
use serde_json::{Value, json};

use crate::AppState;

const RELEASES: &str = "https://api.github.com/repos/Louisdelez/mail-dowze/releases/latest";
const PROJECT: &str = "https://github.com/Louisdelez/mail-dowze";
const KEEP: Duration = Duration::from_secs(30 * 60);
/// Après un refus de GitHub (limite de requêtes de l'API, partagée par l'adresse du serveur) : réessayer vite.
const RETRY: Duration = Duration::from_secs(2 * 60);

#[derive(Default)]
pub struct Versions {
    /// Dernière réponse, quand, et si elle est sûre (sinon on réessaie après `RETRY`).
    cache: Mutex<Option<(Instant, Value, bool)>>,
}

fn pick(release: &Value) -> Value {
    let assets = release["assets"].as_array().cloned().unwrap_or_default();
    let find = |test: &dyn Fn(&str) -> bool| {
        assets
            .iter()
            .find(|a| a["name"].as_str().is_some_and(test))
            .and_then(|a| a["browser_download_url"].as_str())
            .filter(|url| url.starts_with("https://github.com/Louisdelez/mail-dowze/"))
            .map(str::to_owned)
    };
    json!({
        "version": release["tag_name"],
        "page": release["html_url"],
        "mac": find(&|n| n.ends_with(".dmg") && !n.contains("x86_64")),
        "mac_intel": find(&|n| n.ends_with("-x86_64.dmg")),
        "windows": find(&|n| n.ends_with(".exe")),
        "linux": find(&|n| n.ends_with(".deb")),
    })
}

/// Les fichiers attendus d'une version, nommés comme les fabrique `.github/workflows/paquets.yml`.
fn expected(tag: &str) -> [(&'static str, String); 4] {
    let v = tag.trim_start_matches('v');
    [
        ("mac", format!("Mail-Dowze-{v}-mac-arm64.dmg")),
        ("mac_intel", format!("Mail-Dowze-{v}-mac-x86_64.dmg")),
        ("windows", format!("mail-dowze_{v}_x64-setup.exe")),
        ("linux", format!("mail-dowze_{v}_amd64.deb")),
    ]
}

fn valid_tag(tag: &str) -> bool {
    tag.starts_with('v')
        && tag.len() <= 40
        && tag[1..]
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
}

/// Sans l'API : la page « dernière version » de GitHub redirige vers son étiquette,
/// puis on vérifie que chaque fichier attendu existe.
async fn from_page(client: &reqwest::Client) -> Result<Value, String> {
    let response = client
        .get(format!("{PROJECT}/releases/latest"))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let location = response
        .headers()
        .get(reqwest::header::LOCATION)
        .and_then(|l| l.to_str().ok())
        .unwrap_or_default();
    let Some(tag) = location
        .strip_prefix(&format!("{PROJECT}/releases/tag/"))
        .filter(|t| valid_tag(t))
    else {
        return Err(format!("pas d'étiquette ({})", response.status()));
    };
    let mut found = json!({
        "version": tag,
        "page": format!("{PROJECT}/releases/tag/{tag}"),
    });
    for (key, name) in expected(tag) {
        let url = format!("{PROJECT}/releases/download/{tag}/{name}");
        let status = client
            .head(&url)
            .send()
            .await
            .map_err(|e| e.to_string())?
            .status();
        found[key] = if status.is_redirection() || status.is_success() {
            json!(url)
        } else {
            Value::Null
        };
    }
    Ok(found)
}

async fn fetch() -> Result<Value, String> {
    let client = reqwest::Client::builder()
        .user_agent("Mail-Dowze-Site")
        .timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| e.to_string())?;
    let api = async {
        let response = client.get(RELEASES).send().await?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(json!({ "version": null }));
        }
        Ok::<_, reqwest::Error>(pick(&response.error_for_status()?.json::<Value>().await?))
    }
    .await;
    match api {
        Ok(value) => Ok(value),
        Err(e) => {
            tracing::info!("versions par l'API GitHub : {e} ; essai par la page des versions");
            from_page(&client).await
        }
    }
}

pub async fn latest(State(state): State<AppState>) -> Json<Value> {
    let previous = state
        .versions
        .cache
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    if let Some((at, value, sure)) = &previous
        && at.elapsed() < if *sure { KEEP } else { RETRY }
    {
        return Json(value.clone());
    }
    let (value, sure) = match fetch().await {
        Ok(value) => (value, true),
        Err(e) => {
            tracing::warn!("versions GitHub : {e}");
            // Garder la dernière version connue plutôt que d'annoncer « aucune version ».
            let known = previous
                .map(|(_, value, _)| value)
                .filter(|v| !v["version"].is_null());
            (known.unwrap_or_else(|| json!({ "version": null })), false)
        }
    };
    *state
        .versions
        .cache
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), value.clone(), sure));
    Json(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn les_liens_viennent_seulement_du_projet() {
        let release = json!({
            "tag_name": "v0.2.0",
            "html_url": "https://github.com/Louisdelez/mail-dowze/releases/tag/v0.2.0",
            "assets": [
                { "name": "Mail-Dowze-0.2.0-mac-arm64.dmg", "browser_download_url": "https://github.com/Louisdelez/mail-dowze/releases/download/v0.2.0/Mail-Dowze-0.2.0-mac-arm64.dmg" },
                { "name": "Mail-Dowze-0.2.0-mac-x86_64.dmg", "browser_download_url": "https://github.com/Louisdelez/mail-dowze/releases/download/v0.2.0/Mail-Dowze-0.2.0-mac-x86_64.dmg" },
                { "name": "Mail Dowze_0.2.0_x64-setup.exe", "browser_download_url": "https://ailleurs.example/piege.exe" },
            ],
        });
        let picked = pick(&release);
        assert_eq!(picked["version"], "v0.2.0");
        assert!(picked["mac"].as_str().unwrap().ends_with("-arm64.dmg"));
        assert!(
            picked["mac_intel"]
                .as_str()
                .unwrap()
                .ends_with("-x86_64.dmg")
        );
        assert!(picked["windows"].is_null());
        assert!(picked["linux"].is_null());
    }

    #[test]
    fn les_noms_attendus_suivent_les_paquets() {
        let names: Vec<String> = expected("v0.1.0").into_iter().map(|(_, n)| n).collect();
        assert_eq!(
            names,
            [
                "Mail-Dowze-0.1.0-mac-arm64.dmg",
                "Mail-Dowze-0.1.0-mac-x86_64.dmg",
                "mail-dowze_0.1.0_x64-setup.exe",
                "mail-dowze_0.1.0_amd64.deb"
            ]
        );
        assert!(valid_tag("v0.1.0"));
        assert!(!valid_tag("v0.1.0/../../x"));
        assert!(!valid_tag("0.1.0"));
    }

    /// Contre le vrai GitHub : `cargo test -- --ignored page_des_versions`.
    #[tokio::test]
    #[ignore]
    async fn page_des_versions() {
        let client = reqwest::Client::builder()
            .user_agent("Mail-Dowze-Site")
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        let found = from_page(&client).await.unwrap();
        println!("{found:#}");
        assert!(found["version"].as_str().unwrap().starts_with('v'));
        assert!(found["mac"].is_string());
    }
}
