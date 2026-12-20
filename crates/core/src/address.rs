use std::fmt;

use serde::{Deserialize, Serialize};

/// Adresse mail validée, en minuscules.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(into = "String", try_from = "String")]
pub struct Address {
    local: String,
    domain: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AddressError;

impl fmt::Display for AddressError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Cette adresse n'est pas valide.")
    }
}

impl std::error::Error for AddressError {}

impl From<Address> for String {
    fn from(address: Address) -> Self {
        address.to_string()
    }
}

impl TryFrom<String> for Address {
    type Error = AddressError;

    fn try_from(text: String) -> Result<Self, AddressError> {
        Self::parse(&text)
    }
}

/// Domaines ouverts à tout le monde : deux adresses n'y ont aucun lien entre elles.
const PUBLIC_PROVIDERS: &[(&str, &str)] = &[
    ("gmail.com", "Gmail"),
    ("googlemail.com", "Gmail"),
    ("outlook.com", "Outlook"),
    ("outlook.fr", "Outlook"),
    ("hotmail.com", "Outlook"),
    ("hotmail.fr", "Outlook"),
    ("hotmail.ch", "Outlook"),
    ("live.com", "Outlook"),
    ("live.fr", "Outlook"),
    ("msn.com", "Outlook"),
    ("proton.me", "Proton"),
    ("protonmail.com", "Proton"),
    ("pm.me", "Proton"),
    ("icloud.com", "iCloud"),
    ("me.com", "iCloud"),
    ("mac.com", "iCloud"),
    ("yahoo.com", "Yahoo"),
    ("yahoo.fr", "Yahoo"),
    ("gmx.ch", "GMX"),
    ("gmx.net", "GMX"),
    ("gmx.de", "GMX"),
    ("gmx.com", "GMX"),
    ("bluewin.ch", "Bluewin"),
    ("orange.fr", "Orange"),
    ("wanadoo.fr", "Orange"),
    ("free.fr", "Free"),
    ("sfr.fr", "SFR"),
    ("laposte.net", "La Poste"),
];

/// Adresses de service : elles parlent au nom de l'organisation, pas d'une personne.
const ROLE_NAMES: &[&str] = &[
    "account",
    "accounts",
    "admin",
    "alert",
    "alerts",
    "billing",
    "bonjour",
    "commande",
    "commandes",
    "contact",
    "facture",
    "factures",
    "hello",
    "help",
    "info",
    "infos",
    "mail",
    "marketing",
    "news",
    "newsletter",
    "newsletters",
    "notification",
    "notifications",
    "notify",
    "office",
    "order",
    "orders",
    "postmaster",
    "sales",
    "security",
    "service",
    "services",
    "shop",
    "support",
    "team",
    "update",
    "updates",
];

impl Address {
    pub fn parse(input: &str) -> Result<Self, AddressError> {
        let input = input.trim().to_lowercase();
        let (local, domain) = input.split_once('@').ok_or(AddressError)?;
        let forbidden =
            |c: char| c.is_whitespace() || c.is_control() || "<>()[]\\,;:\"@".contains(c);
        let labels_ok = domain.split('.').all(|label| {
            !label.is_empty()
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.chars().all(|c| c.is_alphanumeric() || c == '-')
        });
        if local.is_empty() || local.chars().any(forbidden) || !domain.contains('.') || !labels_ok {
            return Err(AddressError);
        }
        Ok(Self {
            local: local.to_owned(),
            domain: domain.to_owned(),
        })
    }

    pub fn domain(&self) -> &str {
        &self.domain
    }

    /// Forme qui identifie réellement la boîte. Gmail ignore les points et ce qui suit « + »,
    /// on ne l'applique qu'à Gmail : ailleurs, ce sont peut-être deux personnes.
    pub fn canonical(&self) -> Self {
        if !matches!(self.domain.as_str(), "gmail.com" | "googlemail.com") {
            return self.clone();
        }
        let base = self.local.split('+').next().unwrap_or(&self.local);
        Self {
            local: base.replace('.', ""),
            domain: "gmail.com".to_owned(),
        }
    }

    /// `louis@gmail.com` → « Louis », `marie.favre@…` → « Marie Favre ».
    pub fn short_name(&self) -> String {
        let base = self.local.split('+').next().unwrap_or(&self.local);
        let name = title_case(base);
        if name.is_empty() {
            self.local.clone()
        } else {
            name
        }
    }

    /// « Gmail », « Outlook »… ou le domaine personnel.
    pub fn service(&self) -> String {
        PUBLIC_PROVIDERS
            .iter()
            .find(|(domain, _)| *domain == self.domain)
            .map_or_else(|| self.domain.clone(), |(_, name)| (*name).to_owned())
    }

    pub fn is_public_provider(&self) -> bool {
        PUBLIC_PROVIDERS
            .iter()
            .any(|(domain, _)| *domain == self.domain)
    }

    /// Domaine réellement acheté : `mail.exemple.co.uk` → `exemple.co.uk`.
    pub fn organisation_domain(&self) -> &str {
        psl::domain_str(&self.domain).unwrap_or(&self.domain)
    }

    pub fn is_no_reply(&self) -> bool {
        let compact: String = self.local.chars().filter(|c| c.is_alphanumeric()).collect();
        compact.contains("noreply") || compact.contains("donotreply")
    }

    pub fn is_role(&self) -> bool {
        let base = self.local.split('+').next().unwrap_or(&self.local);
        self.is_no_reply() || ROLE_NAMES.contains(&base)
    }
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}@{}", self.local, self.domain)
    }
}

pub(crate) fn title_case(input: &str) -> String {
    input
        .split(['.', '_', '-'])
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            chars.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(chars).collect()
            })
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(s: &str) -> Address {
        Address::parse(s).unwrap()
    }

    #[test]
    fn affiche_ce_qui_est_avant_l_arobase() {
        assert_eq!(a("louis@gmail.com").short_name(), "Louis");
        assert_eq!(a("Marie.Favre@proton.me").short_name(), "Marie Favre");
        assert_eq!(a("louis+banque@exemple.ch").short_name(), "Louis");
    }

    #[test]
    fn le_profil_nomme_le_service_ou_le_domaine() {
        assert_eq!(a("louis@gmail.com").service(), "Gmail");
        assert_eq!(a("louis@mondomaine.ch").service(), "mondomaine.ch");
    }

    #[test]
    fn refuse_les_adresses_invalides() {
        for bad in [
            "",
            "louis",
            "@gmail.com",
            "a@b",
            "a b@c.ch",
            "a@b@c.ch",
            "a@.ch",
            "a@b..ch",
            "<a@b.ch>",
            "a@-b.ch",
        ] {
            assert_eq!(Address::parse(bad), Err(AddressError), "{bad}");
        }
    }

    #[test]
    fn gmail_ignore_points_et_suffixes_mais_pas_les_autres() {
        assert_eq!(
            a("lou.is+x@googlemail.com").canonical(),
            a("louis@gmail.com")
        );
        assert_ne!(
            a("lou.is@exemple.ch").canonical(),
            a("louis@exemple.ch").canonical()
        );
    }

    #[test]
    fn reconnait_le_domaine_achete() {
        assert_eq!(
            a("x@mail.exemple.co.uk").organisation_domain(),
            "exemple.co.uk"
        );
        assert_eq!(a("x@exemple.ch").organisation_domain(), "exemple.ch");
    }

    #[test]
    fn distingue_service_et_personne() {
        assert!(a("no-reply@x.ch").is_role());
        assert!(a("support@x.ch").is_role());
        assert!(!a("support@x.ch").is_no_reply());
        assert!(!a("jean@x.ch").is_role());
    }
}
