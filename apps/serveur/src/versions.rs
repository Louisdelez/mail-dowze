//! Dernière version publiée sur GitHub, pour les liens directs de la page Télécharger.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::State;
use serde_json::{Value, json};

use crate::AppState;

const RELEASES: &str = "https://api.github.com/repos/Louisdelez/mail-dowze/releases/latest";
const KEEP: Duration = Duration::from_secs(30 * 60);

#[derive(Default)]
pub struct Versions {
    cache: Mutex<Option<(Instant, Value)>>,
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

pub async fn latest(State(state): State<AppState>) -> Json<Value> {
    if let Some((at, value)) = state
        .versions
        .cache
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        && at.elapsed() < KEEP
    {
        return Json(value.clone());
    }
    let fetched = async {
        let client = reqwest::Client::builder()
            .user_agent("Mail-Dowze-Site")
            .timeout(Duration::from_secs(10))
            .build()?;
        let response = client.get(RELEASES).send().await?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(json!({ "version": null }));
        }
        Ok::<_, reqwest::Error>(pick(&response.error_for_status()?.json::<Value>().await?))
    }
    .await;
    let value = match fetched {
        Ok(value) => value,
        Err(e) => {
            tracing::warn!("versions GitHub : {e}");
            json!({ "version": null })
        }
    };
    *state
        .versions
        .cache
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), value.clone()));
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
}
