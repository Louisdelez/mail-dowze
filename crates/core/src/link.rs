//! Échanges entre l'interface et ce qui gère les boîtes mail. L'app native les relie dans le
//! même programme ; la PWA passera par le PC avec les mêmes messages.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::address::Address;
use crate::inbox::Preferences;
use crate::message::{Attachment, Delivery, MediaKind, Message};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Security {
    /// Chiffré dès la connexion, en général sur le port 993.
    Tls,
    /// Chiffré avant tout échange, en général sur le port 143.
    StartTls,
}

/// Temps laissé pour reprendre un message avant son départ.
pub const UNDO_SECONDS: i64 = 5;

impl Security {
    pub fn usual_port(self) -> u16 {
        match self {
            Self::Tls => 993,
            Self::StartTls => 143,
        }
    }

    /// Port habituel d'un serveur d'envoi.
    pub fn usual_sender_port(self) -> u16 {
        match self {
            Self::Tls => 465,
            Self::StartTls => 587,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Server {
    pub host: String,
    pub port: u16,
    pub security: Security,
    /// Nom de connexion, quand ce n'est pas l'adresse mail.
    pub username: Option<String>,
}

impl Server {
    pub fn secure(host: &str) -> Self {
        Self {
            host: host.to_owned(),
            port: Security::Tls.usual_port(),
            security: Security::Tls,
            username: None,
        }
    }

    /// Serveur d'envoi sur son port habituel.
    pub fn sender(host: &str, security: Security) -> Self {
        Self {
            host: host.to_owned(),
            port: security.usual_sender_port(),
            security,
            username: None,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Password(pub String);

/// Un mot de passe ne doit jamais apparaître dans un journal.
impl std::fmt::Debug for Password {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("•••")
    }
}

/// Fichier joint à un message en préparation.
#[derive(Clone, PartialEq, Eq)]
pub struct OutgoingFile {
    pub name: String,
    pub mime: String,
    pub content: Arc<Vec<u8>>,
}

impl OutgoingFile {
    pub fn describe(&self) -> Attachment {
        Attachment {
            name: self.name.clone(),
            kind: MediaKind::from_mime(&self.mime),
            size: self.content.len() as u64,
            preview: None,
        }
    }
}

impl std::fmt::Debug for OutgoingFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({} octets)", self.name, self.content.len())
    }
}

/// Message que l'utilisateur envoie.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outgoing {
    pub account: Address,
    /// Un destinataire, ou tous ceux d'un groupe.
    pub to: Vec<Address>,
    /// La conversation d'où part la réponse est celle d'une identité non prouvée.
    pub unproven: bool,
    /// Message auquel celui-ci fait suite, pour que les autres logiciels les relient.
    pub follows: Option<u64>,
    /// Passage cité, quand l'utilisateur répond à un message précis.
    pub quote: Option<String>,
    pub text: String,
    pub files: Vec<OutgoingFile>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Connect {
        address: Address,
        password: Password,
        /// Sans serveur indiqué, c'est celui déjà connu pour cette boîte, ou il est cherché
        /// d'après l'adresse.
        server: Option<Server>,
        /// Serveur d'envoi, quand l'utilisateur le règle lui-même.
        sender: Option<Server>,
    },
    /// Connexion par la page de ce service ([`crate::OAuth::id`]), ouverte dans le navigateur.
    Authorize(String),
    /// L'utilisateur renonce à la connexion en cours dans le navigateur.
    StopAuthorizing,
    Disconnect(Address),
    /// Change le serveur d'envoi d'une boîte déjà connectée.
    SetSender(Address, Server),
    Send(Outgoing),
    /// Essaie à nouveau un envoi qui a échoué.
    Retry(u64),
    /// Reprend un message qui n'est pas encore parti.
    Cancel(u64),
    MarkRead(Vec<u64>),
    /// Demande à GitHub si une version plus récente existe.
    CheckUpdate,
    /// Redonne tout le contenu, pour le pont du téléphone qui démarre (voir [`Event::Snapshot`]).
    Snapshot,
    /// Connexion au compte Mail Dowze (`create` : inscription).
    SignIn {
        server: String,
        email: String,
        password: String,
        name: String,
        create: bool,
    },
    /// Déconnecte cet ordinateur du compte Mail Dowze.
    SignOut,
    /// Oublie une boîte retenue par le compte, sans la reconnecter.
    ForgetRemembered(Address),
    /// Range ces messages dans les archives de la boîte, ou les remet à la réception.
    Archive(Vec<u64>, bool),
    /// Met ces messages à la corbeille de la boîte.
    Delete(Vec<u64>),
    Save(Preferences),
    /// Récupère une pièce jointe pour l'afficher dans la conversation.
    Load {
        message: u64,
        index: usize,
    },
    /// Enregistre une pièce jointe dans les téléchargements.
    Download {
        message: u64,
        index: usize,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Connecting,
    /// Import de l'historique : mails déjà là, sur le total de la boîte.
    Importing {
        done: usize,
        total: usize,
    },
    UpToDate,
    Offline(String),
    /// Le serveur a refusé le mot de passe : inutile de réessayer sans l'utilisateur.
    Refused,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Contenu déjà présent sur l'ordinateur, au démarrage.
    Ready {
        accounts: Vec<Address>,
        preferences: Preferences,
        messages: Vec<Message>,
    },
    /// Compte Mail Dowze de cet ordinateur, au démarrage et à chaque changement.
    Account(Option<AccountInfo>),
    /// Connexion au compte refusée, ou compte déconnecté de cet ordinateur.
    AccountFailed(String),
    /// Boîtes retenues par le compte mais pas encore connectées sur cet ordinateur.
    Remembered(Vec<RememberedBox>),
    /// Préférences retrouvées dans le compte, sur un ordinateur qui n'en avait pas.
    Restored(Preferences),
    /// Réponse à [`Command::Snapshot`] : comme `Ready`, pour le pont du téléphone seulement.
    Snapshot {
        accounts: Vec<Address>,
        preferences: Preferences,
        messages: Vec<Message>,
    },
    /// Réponse à [`Command::Connect`].
    Connected(Address),
    ConnectFailed(ConnectError),
    /// La page de connexion du service est ouverte dans le navigateur, à cette adresse.
    Authorizing(String),
    Disconnected(Address),
    Status(Address, Status),
    Messages(Vec<Message>),
    Removed(Vec<u64>),
    /// Réponse à [`Command::Cancel`] : le message retourne dans la zone d'écriture.
    Returned {
        id: u64,
        text: String,
        files: Vec<OutgoingFile>,
    },
    Read(Vec<(u64, bool)>),
    Delivery(u64, Delivery),
    Preview {
        message: u64,
        index: usize,
        data: String,
    },
    Downloaded {
        message: u64,
        index: usize,
    },
    /// Liste des entreprises vérifiées plus récente que celle livrée avec l'app.
    Directory(crate::Directory),
    /// Une version plus récente est publiée : son numéro et la page où la télécharger.
    Update {
        version: String,
        page: String,
    },
    /// Une action demandée n'a pas abouti.
    Failed(String),
    /// L'app ne peut pas démarrer, par exemple sans accès à sa base.
    Broken(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConnectError {
    /// Mot de passe refusé, avec un conseil adapté au service et la page où l'appliquer.
    Refused {
        advice: String,
        page: Option<String>,
    },
    /// Serveur introuvable, ou trouvé ailleurs que chez le fournisseur : à confirmer.
    ServerNeeded(Option<Server>),
    Other(String),
}

/// Compte Mail Dowze de cet ordinateur.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountInfo {
    /// `https://dmail.dowze.ch`.
    pub server: String,
    pub email: String,
    pub name: String,
    /// Jeton de cet ordinateur : il ne sert qu'au relais du téléphone, dans cette app.
    pub token: String,
    /// Identifiant de cet ordinateur dans le compte.
    pub computer: String,
}

/// Boîte gardée par le compte : de quoi la reconnecter, jamais son mot de passe.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RememberedBox {
    pub address: Address,
    /// Identifiant du service (`gmail`, `outlook`…) ; vide pour une boîte réglée à la main.
    pub service: String,
    pub name: String,
    pub server: Option<Server>,
    pub sender: Option<Server>,
}
