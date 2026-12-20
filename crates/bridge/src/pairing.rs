//! Association des téléphones : code à usage unique, puis jeton dont seule l'empreinte est gardée.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const VALIDITY: Duration = Duration::from_secs(600);
/// Au-delà, le code est jeté : deviner 8 chiffres en 5 essais est hors de portée.
const TRIES: u8 = 5;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    pub name: String,
    /// Date d'association (AAAA-MM-JJ).
    pub since: String,
    fingerprint: String,
}

pub struct Pairing {
    file: PathBuf,
    code: Option<(String, Instant, u8)>,
    devices: Vec<Device>,
}

impl Pairing {
    pub fn load(data: &Path) -> Self {
        let file = data.join("telephones.json");
        let devices = std::fs::read(&file)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self {
            file,
            code: None,
            devices,
        }
    }

    pub fn new_code(&mut self) -> String {
        let mut bytes = [0; 8];
        getrandom::fill(&mut bytes).expect("hasard du système");
        let number = u64::from_le_bytes(bytes) % 100_000_000;
        let code = format!("{number:08}");
        self.code = Some((code.clone(), Instant::now(), 0));
        code
    }

    pub fn code(&self) -> Option<String> {
        self.code
            .as_ref()
            .filter(|(_, at, _)| at.elapsed() < VALIDITY)
            .map(|(code, ..)| code.clone())
    }

    /// Échange un code contre un jeton. Le code ne sert qu'une fois.
    pub fn pair(&mut self, code: &str, name: &str) -> Option<String> {
        let (expected, at, tries) = self.code.as_mut()?;
        if at.elapsed() >= VALIDITY || *tries >= TRIES {
            self.code = None;
            return None;
        }
        if code.trim() != expected {
            *tries += 1;
            return None;
        }
        self.code = None;
        let mut secret = [0; 32];
        getrandom::fill(&mut secret).expect("hasard du système");
        let token = URL_SAFE_NO_PAD.encode(secret);
        let name: String = name.trim().chars().take(40).collect();
        self.devices.push(Device {
            name: if name.is_empty() {
                "Téléphone".into()
            } else {
                name
            },
            since: chrono::Utc::now().format("%Y-%m-%d").to_string(),
            fingerprint: fingerprint(&token),
        });
        self.save();
        Some(token)
    }

    pub fn knows(&self, token: &str) -> bool {
        let print = fingerprint(token);
        self.devices.iter().any(|d| d.fingerprint == print)
    }

    pub fn devices(&self) -> &[Device] {
        &self.devices
    }

    pub fn forget_devices(&mut self) {
        self.devices.clear();
        self.code = None;
        self.save();
    }

    fn save(&self) {
        if let Ok(json) = serde_json::to_vec_pretty(&self.devices) {
            let _ = std::fs::write(&self.file, json);
        }
    }
}

fn fingerprint(token: &str) -> String {
    Sha256::digest(token.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_code_ne_sert_qu_une_fois_et_resiste_aux_essais() {
        let folder = std::env::temp_dir().join(format!("pont-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let mut pairing = Pairing::load(&folder);
        let code = pairing.new_code();
        assert_eq!(code.len(), 8);
        let token = pairing.pair(&code, "iPhone").unwrap();
        assert!(pairing.knows(&token) && !pairing.knows("autre"));
        assert!(pairing.pair(&code, "encore").is_none());

        let code = pairing.new_code();
        for _ in 0..TRIES {
            assert!(pairing.pair("00000000x", "x").is_none());
        }
        assert!(pairing.pair(&code, "trop tard").is_none());
        // Gardé sur le disque, sans le jeton lui-même.
        let saved = std::fs::read_to_string(folder.join("telephones.json")).unwrap();
        assert!(!saved.contains(&token));
        assert!(Pairing::load(&folder).knows(&token));
        pairing.forget_devices();
        assert!(!Pairing::load(&folder).knows(&token));
        let _ = std::fs::remove_dir_all(folder);
    }
}
