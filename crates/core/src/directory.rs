//! Annuaire des entreprises vérifiées, à l'origine du badge bleu.
//!
//! La liste est signée : l'app n'accepte que celle signée par la clé de Mail Dowze, aussi quand
//! elle arrive par le réseau. Le badge demande en plus, pour chaque mail, une preuve que le
//! domaine l'a bien envoyé (DKIM ou SPF).

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ed25519_dalek::{Signature, VerifyingKey};
use serde::Deserialize;

use crate::address::Address;

/// Clé publique de Mail Dowze pour la liste des entreprises. La clé privée n'est pas dans le
/// projet : voir `docs/BADGE.md`.
pub const PUBLIC_KEY: [u8; 32] = include!("../data/marques.cle");

/// Liste livrée avec l'app.
const BUILTIN: &str = include_str!("../data/marques.json");
const BUILTIN_SIGNATURE: &str = include_str!("../data/marques.sig");

#[derive(Deserialize)]
struct Base {
    version: u32,
    verified_on: String,
    brands: Vec<BaseBrand>,
}

#[derive(Deserialize)]
struct BaseBrand {
    id: String,
    name: String,
    domains: Vec<BaseDomain>,
}

#[derive(Deserialize)]
struct BaseDomain {
    domain: String,
    automated_only: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DirectoryError {
    /// La signature ne correspond pas : liste modifiée ou d'une autre origine.
    Forged,
    Unreadable(String),
}

/// Domaine d'une marque. `automated_only` : tout ce qui en part est envoyé par l'entreprise,
/// jamais par un employé.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrandDomain {
    pub domain: String,
    pub automated_only: bool,
}

/// Identité vérifiée par Mail Dowze, à l'origine du badge bleu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Certification {
    pub verified_on: String,
    pub method: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Brand {
    pub id: String,
    pub name: String,
    pub domains: Vec<BrandDomain>,
    pub certification: Option<Certification>,
}

/// Annuaire des entreprises : relie plusieurs domaines à une seule marque.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Directory {
    brands: Vec<Brand>,
    /// Numéro de la liste signée. Une liste plus ancienne n'en remplace jamais une récente.
    pub version: u32,
}

impl Directory {
    pub fn new(brands: Vec<Brand>) -> Self {
        Self { brands, version: 0 }
    }

    pub fn len(&self) -> usize {
        self.brands.len()
    }

    pub fn is_empty(&self) -> bool {
        self.brands.is_empty()
    }

    /// Liste signée livrée avec l'app.
    pub fn builtin() -> Self {
        Self::signed(BUILTIN, BUILTIN_SIGNATURE.trim()).unwrap_or_default()
    }

    /// Lit une liste et vérifie sa signature (base64).
    pub fn signed(base: &str, signature: &str) -> Result<Self, DirectoryError> {
        let key = VerifyingKey::from_bytes(&PUBLIC_KEY).map_err(|_| DirectoryError::Forged)?;
        let signature = STANDARD
            .decode(signature.trim())
            .ok()
            .and_then(|bytes| Signature::from_slice(&bytes).ok())
            .ok_or(DirectoryError::Forged)?;
        key.verify_strict(base.as_bytes(), &signature)
            .map_err(|_| DirectoryError::Forged)?;
        let base: Base =
            serde_json::from_str(base).map_err(|e| DirectoryError::Unreadable(e.to_string()))?;
        let brands = base
            .brands
            .into_iter()
            .map(|brand| Brand {
                id: brand.id,
                name: brand.name,
                domains: brand
                    .domains
                    .into_iter()
                    .map(|d| BrandDomain {
                        domain: d.domain.to_lowercase(),
                        automated_only: d.automated_only,
                    })
                    .collect(),
                certification: Some(Certification {
                    verified_on: base.verified_on.clone(),
                    method: "Domaines officiels vérifiés par Mail Dowze".into(),
                }),
            })
            .collect();
        Ok(Self {
            brands,
            version: base.version,
        })
    }

    pub fn brand(&self, id: &str) -> Option<&Brand> {
        self.brands.iter().find(|brand| brand.id == id)
    }

    /// Marque au nom de laquelle cette adresse écrit. Seul le domaine compte :
    /// le nom affiché dans un mail peut être inventé.
    pub fn brand_for(&self, address: &Address) -> Option<&Brand> {
        let domain = address.organisation_domain();
        self.brands.iter().find(|brand| {
            brand
                .domains
                .iter()
                .any(|d| d.domain == domain && (d.automated_only || address.is_role()))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_liste_livree_est_signee_et_complete() {
        let directory = Directory::builtin();
        assert!(directory.len() >= 100, "{}", directory.len());
        let facebook = Address::parse("security@facebookmail.com").unwrap();
        assert_eq!(directory.brand_for(&facebook).unwrap().id, "facebook");
        // Une personne de l'entreprise n'écrit pas au nom de la marque.
        let employee = Address::parse("marie.dupont@google.com").unwrap();
        assert!(directory.brand_for(&employee).is_none());
        let robot = Address::parse("no-reply@accounts.google.com").unwrap();
        assert_eq!(directory.brand_for(&robot).unwrap().name, "Google");
    }

    #[test]
    fn une_liste_modifiee_est_refusee() {
        let changed = BUILTIN.replacen("facebookmail.com", "faceb00kmail.com", 1);
        assert_eq!(
            Directory::signed(&changed, BUILTIN_SIGNATURE),
            Err(DirectoryError::Forged)
        );
        assert_eq!(
            Directory::signed(BUILTIN, "pas une signature"),
            Err(DirectoryError::Forged)
        );
    }
}
