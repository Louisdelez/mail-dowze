//! Échanges entre l'interface et ce qui gère les boîtes mail. L'app native les relie dans le
//! même programme ; la PWA passera par le PC avec les mêmes messages.

use crate::address::Address;
use crate::inbox::Preferences;
use crate::message::Message;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Security {
    /// Chiffré dès la connexion, en général sur le port 993.
    Tls,
    /// Chiffré avant tout échange, en général sur le port 143.
    StartTls,
}

impl Security {
    pub fn usual_port(self) -> u16 {
        match self {
            Self::Tls => 993,
            Self::StartTls => 143,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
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
}

#[derive(Clone, PartialEq, Eq)]
pub struct Password(pub String);

/// Un mot de passe ne doit jamais apparaître dans un journal.
impl std::fmt::Debug for Password {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("•••")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Connect {
        address: Address,
        password: Password,
        /// Sans serveur indiqué, c'est celui déjà connu pour cette boîte, ou il est cherché
        /// d'après l'adresse.
        server: Option<Server>,
    },
    Disconnect(Address),
    MarkRead(Vec<u64>),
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
    /// Réponse à [`Command::Connect`].
    Connected(Address),
    ConnectFailed(ConnectError),
    Disconnected(Address),
    Status(Address, Status),
    Messages(Vec<Message>),
    Removed(Vec<u64>),
    Read(Vec<(u64, bool)>),
    Preview {
        message: u64,
        index: usize,
        data: String,
    },
    Downloaded {
        message: u64,
        index: usize,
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
