//! Compte Mail Dowze : connexion de l'ordinateur, réglages et boîtes retenues.
//!
//! Le compte ne reçoit jamais un mot de passe de boîte ni un mail : seulement les réglages
//! (contacts, décisions) et, pour chaque boîte, son adresse, son service et ses serveurs.

use maildowze_core::{AccountInfo, Address, Preferences, Provider, RememberedBox, Server};
use serde_json::{Value, json};

use crate::session::Connector;
use crate::web::call;

/// Ce que les échanges avec le compte rapportent au moteur.
pub enum News {
    /// Connexion acceptée, avec le profil du compte.
    SignedIn(AccountInfo, Value),
    /// Profil relu au démarrage.
    Profile(Value),
    /// Le jeton n'est plus accepté : cet ordinateur a été déconnecté du compte.
    Lost,
    /// Réglages du compte à reprendre sur cet ordinateur, qui n'en avait pas.
    Restore(Preferences),
    Failed(String),
}

/// Nom de cet ordinateur, tel que le montre la page du compte.
pub fn computer_name() -> String {
    let name = gethostname::gethostname().to_string_lossy().into_owned();
    let name = name.trim_end_matches(".local").trim();
    if name.is_empty() {
        "Ordinateur".into()
    } else {
        name.chars().take(60).collect()
    }
}

fn problem(code: u16, answer: &Value) -> String {
    answer["erreur"]
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| format!("Le serveur Mail Dowze a répondu {code}."))
}

pub async fn sign_in(
    connector: &Connector,
    server: &str,
    email: &str,
    password: &str,
    name: &str,
    create: bool,
) -> Result<(AccountInfo, Value), String> {
    let path = if create {
        "/api/inscription"
    } else {
        "/api/connexion"
    };
    let body = json!({
        "email": email,
        "motDePasse": password,
        "nom": name,
        "appareil": { "type": "ordinateur", "nom": computer_name() },
    });
    let url = format!("{}{path}", server.trim_end_matches('/'));
    let (code, answer) = call(connector, "POST", &url, None, Some(&body))
        .await
        .map_err(|e| format!("Le serveur Mail Dowze ne répond pas ({e})."))?;
    if !(200..300).contains(&code) {
        return Err(problem(code, &answer));
    }
    let (Some(token), Some(computer)) = (answer["jeton"].as_str(), answer["ordinateur"].as_str())
    else {
        return Err("Réponse inattendue du serveur Mail Dowze.".into());
    };
    let profile = answer["compte"].clone();
    let info = AccountInfo {
        server: server.trim_end_matches('/').to_owned(),
        email: profile["email"].as_str().unwrap_or(email).to_owned(),
        name: profile["nom"].as_str().unwrap_or(name).to_owned(),
        token: token.to_owned(),
        computer: computer.to_owned(),
    };
    Ok((info, profile))
}

/// Profil du compte. `None` : le jeton n'est plus accepté.
pub async fn profile(connector: &Connector, info: &AccountInfo) -> Result<Option<Value>, String> {
    let url = format!("{}/api/compte", info.server);
    let (code, answer) = call(connector, "GET", &url, Some(&info.token), None)
        .await
        .map_err(|e| e.to_string())?;
    match code {
        200 => Ok(Some(answer)),
        401 => Ok(None),
        _ => Err(problem(code, &answer)),
    }
}

pub async fn sign_out(connector: &Connector, info: &AccountInfo) {
    let url = format!("{}/api/deconnexion", info.server);
    let _ = call(connector, "POST", &url, Some(&info.token), Some(&json!({}))).await;
}

/// Réglages gardés par le compte, s'il y en a.
pub async fn preferences(
    connector: &Connector,
    info: &AccountInfo,
) -> Result<Option<Preferences>, String> {
    let url = format!("{}/api/preferences", info.server);
    let (code, answer) = call(connector, "GET", &url, Some(&info.token), None)
        .await
        .map_err(|e| e.to_string())?;
    if code != 200 {
        return Err(problem(code, &answer));
    }
    if answer["preferences"].is_null() {
        return Ok(None);
    }
    // Des réglages d'une version plus récente, illisibles ici, ne remplacent rien.
    Ok(serde_json::from_value(answer["preferences"].clone()).ok())
}

pub async fn save_preferences(
    connector: &Connector,
    info: &AccountInfo,
    preferences: &Preferences,
) -> Result<(), String> {
    let url = format!("{}/api/preferences", info.server);
    let body = json!({ "preferences": preferences });
    let (code, answer) = call(connector, "PUT", &url, Some(&info.token), Some(&body))
        .await
        .map_err(|e| e.to_string())?;
    if (200..300).contains(&code) {
        Ok(())
    } else {
        Err(problem(code, &answer))
    }
}

pub async fn save_boxes(
    connector: &Connector,
    info: &AccountInfo,
    boxes: &[RememberedBox],
) -> Result<(), String> {
    let url = format!("{}/api/boites", info.server);
    let list: Vec<Value> = boxes
        .iter()
        .map(|b| {
            json!({
                "adresse": b.address.to_string(),
                "service": b.service,
                "nom": b.name,
                "reglages": { "serveur": b.server, "envoi": b.sender },
            })
        })
        .collect();
    let body = json!({ "boites": list });
    let (code, answer) = call(connector, "PUT", &url, Some(&info.token), Some(&body))
        .await
        .map_err(|e| e.to_string())?;
    if (200..300).contains(&code) {
        Ok(())
    } else {
        Err(problem(code, &answer))
    }
}

/// Boîtes que montre le profil du compte.
pub fn boxes(profile: &Value) -> Vec<RememberedBox> {
    let list = profile["boites"].as_array().cloned().unwrap_or_default();
    list.iter()
        .filter_map(|b| {
            let address = Address::try_from(b["adresse"].as_str()?.to_owned()).ok()?;
            let server =
                |key: &str| serde_json::from_value::<Server>(b["reglages"][key].clone()).ok();
            Some(RememberedBox {
                address,
                service: b["service"].as_str().unwrap_or_default().to_owned(),
                name: b["nom"].as_str().unwrap_or_default().to_owned(),
                server: server("serveur"),
                sender: server("envoi"),
            })
        })
        .collect()
}

/// Ce que le compte doit retenir d'une boîte connectée ici.
pub fn remember(address: &Address, server: &Server, sender: Option<&Server>) -> RememberedBox {
    RememberedBox {
        address: address.clone(),
        service: Provider::of(address)
            .map(|p| p.id.to_owned())
            .unwrap_or_default(),
        name: String::new(),
        server: Some(server.clone()),
        sender: sender.cloned(),
    }
}

/// Ajoute ou met à jour une boîte dans la liste ; `true` si la liste a changé.
pub fn upsert(list: &mut Vec<RememberedBox>, entry: RememberedBox) -> bool {
    match list.iter_mut().find(|b| b.address == entry.address) {
        Some(known) if *known == entry => false,
        Some(known) => {
            *known = entry;
            true
        }
        None => {
            list.push(entry);
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use maildowze_core::Security;

    fn server() -> Server {
        Server {
            host: "imap.exemple.test".into(),
            port: 993,
            security: Security::Tls,
            username: None,
        }
    }

    #[test]
    fn les_boites_font_l_aller_retour_sans_mot_de_passe() {
        let address = Address::try_from("marie@exemple.test".to_owned()).unwrap();
        let entry = remember(&address, &server(), None);
        let mut list = Vec::new();
        assert!(upsert(&mut list, entry.clone()));
        assert!(!upsert(&mut list, entry.clone()));
        let profile = json!({ "boites": [{
            "adresse": "marie@exemple.test", "service": "", "nom": "",
            "reglages": { "serveur": server(), "envoi": null },
        }] });
        assert_eq!(boxes(&profile), list);
        let sent = json!({ "reglages": { "serveur": server(), "envoi": Value::Null } }).to_string();
        assert!(!sent.to_lowercase().contains("pass"));
    }
}
