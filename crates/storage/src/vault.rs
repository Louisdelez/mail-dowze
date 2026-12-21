use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex};

use keyring::Entry;
use maildowze_core::{Address, Password};

/// Garde la clé de la base et les mots de passe, jamais écrits en clair sur le disque.
#[derive(Clone)]
pub enum Vault {
    /// Trousseau du système, sous ce nom.
    System(String),
    /// Oublié à la fermeture : pour les tests.
    Memory(Arc<Mutex<HashMap<String, Vec<u8>>>>),
}

#[derive(Debug)]
pub struct VaultError(String);

impl fmt::Display for VaultError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Le trousseau de l'ordinateur a refusé l'accès ({}).",
            self.0
        )
    }
}

impl std::error::Error for VaultError {}

impl From<keyring::Error> for VaultError {
    fn from(error: keyring::Error) -> Self {
        Self(error.to_string())
    }
}

/// Noms réservés : aucune adresse mail ne peut les porter (elles ont toutes un @).
const DATABASE: &str = "base";
const ACCOUNT: &str = "compte-mail-dowze";

impl Vault {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, VaultError> {
        match self {
            Self::System(service) => match Entry::new(service, name)?.get_secret() {
                Ok(secret) => Ok(Some(secret)),
                Err(keyring::Error::NoEntry) => Ok(None),
                Err(error) => Err(error.into()),
            },
            Self::Memory(items) => Ok(items
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(name)
                .cloned()),
        }
    }

    fn set(&self, name: &str, secret: &[u8]) -> Result<(), VaultError> {
        match self {
            Self::System(service) => Ok(Entry::new(service, name)?.set_secret(secret)?),
            Self::Memory(items) => {
                items
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(name.to_owned(), secret.to_vec());
                Ok(())
            }
        }
    }

    /// Clé de la base, créée au premier lancement.
    ///
    /// `base_exists` évite le pire : fabriquer une nouvelle clé alors que la base en attend une.
    pub fn database_key(&self, base_exists: bool) -> Result<[u8; 32], VaultError> {
        match self.get(DATABASE)? {
            Some(secret) => secret
                .try_into()
                .map_err(|_| VaultError("clé abîmée".into())),
            None if base_exists => Err(VaultError("clé de la base introuvable".into())),
            None => {
                let mut key = [0; 32];
                getrandom::fill(&mut key).map_err(|e| VaultError(e.to_string()))?;
                self.set(DATABASE, &key)?;
                Ok(key)
            }
        }
    }

    pub fn password(&self, address: &Address) -> Result<Option<Password>, VaultError> {
        self.get(&address.to_string())?
            .map(|secret| {
                String::from_utf8(secret)
                    .map(Password)
                    .map_err(|_| VaultError("mot de passe abîmé".into()))
            })
            .transpose()
    }

    pub fn save_password(&self, address: &Address, password: &Password) -> Result<(), VaultError> {
        self.set(&address.to_string(), password.0.as_bytes())
    }

    /// Compte Mail Dowze de cet ordinateur (son jeton compris), en JSON.
    pub fn account(&self) -> Result<Option<String>, VaultError> {
        self.get(ACCOUNT)?
            .map(|secret| String::from_utf8(secret).map_err(|_| VaultError("compte abîmé".into())))
            .transpose()
    }

    pub fn save_account(&self, account: &str) -> Result<(), VaultError> {
        self.set(ACCOUNT, account.as_bytes())
    }

    pub fn forget_account(&self) -> Result<(), VaultError> {
        self.forget(ACCOUNT)
    }

    pub fn forget_password(&self, address: &Address) -> Result<(), VaultError> {
        self.forget(&address.to_string())
    }

    fn forget(&self, name: &str) -> Result<(), VaultError> {
        match self {
            Self::System(service) => match Entry::new(service, name)?.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(error) => Err(error.into()),
            },
            Self::Memory(items) => {
                items.lock().unwrap_or_else(|e| e.into_inner()).remove(name);
                Ok(())
            }
        }
    }
}
