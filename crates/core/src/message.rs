use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::address::Address;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Incoming,
    Outgoing,
}

/// Résultat des contrôles SPF, DKIM et DMARC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthStatus {
    Verified,
    /// Ancien mail que plus rien ne permet de contrôler : les clés de l'époque ont disparu.
    Unchecked,
    Unproven,
}

/// D'où vient un message, pour distinguer un correspondant connu d'un inconnu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// Déjà dans la boîte quand elle a été connectée.
    Archive,
    Live,
    /// Classé en spam par le fournisseur.
    Spam,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MediaKind {
    Image,
    Audio,
    Video,
    File,
}

impl MediaKind {
    pub fn from_mime(mime: &str) -> Self {
        match mime.split('/').next() {
            Some("image") => Self::Image,
            Some("audio") => Self::Audio,
            Some("video") => Self::Video,
            _ => Self::File,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    pub name: String,
    pub kind: MediaKind,
    pub size: u64,
    /// Adresse affichable (`data:`) quand un aperçu est disponible.
    #[serde(skip)]
    pub preview: Option<String>,
}

/// Bouton ou lien d'un mail. `domain` est la vraie destination.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    pub label: String,
    pub domain: String,
    /// Adresse complète. Absente dans la maquette.
    pub url: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub id: u64,
    /// Boîte de l'utilisateur où se trouve ce message.
    pub account: Address,
    /// Adresse du correspondant, dans les deux sens.
    pub address: Address,
    pub direction: Direction,
    pub auth: AuthStatus,
    pub origin: Origin,
    pub subject: Option<String>,
    pub text: String,
    pub links: Vec<Link>,
    pub attachments: Vec<Attachment>,
    pub at: DateTime<Utc>,
    pub read: bool,
}
