//! Services de messagerie courants : où se connecter, et avec quel mot de passe.

use crate::address::Address;
use crate::link::{Security, Server};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Adresse et mot de passe, sur ces serveurs de réception et d'envoi.
    Password(&'static str, &'static str),
    /// Application à installer sur le même ordinateur, qui ouvre la boîte aux autres apps.
    Bridge,
    /// Seulement par la page du service ([`Provider::oauth`]), sur ce serveur de réception.
    OwnPage(&'static str),
}

#[derive(Debug, PartialEq, Eq)]
pub struct Provider {
    pub id: &'static str,
    pub name: &'static str,
    /// Domaines des adresses du service, le plus courant en premier.
    pub domains: &'static [&'static str],
    pub access: Access,
    /// Quel mot de passe écrire, si ce n'est pas celui du compte.
    pub advice: Option<&'static str>,
    /// Page où l'obtenir.
    pub page: Option<&'static str>,
    /// Connexion par la page du service, sans donner de mot de passe à l'app.
    pub oauth: Option<&'static OAuth>,
}

/// Connexion par la page d'un service (OAuth 2, avec PKCE et retour sur cet ordinateur).
#[derive(Debug, PartialEq, Eq)]
pub struct OAuth {
    pub id: &'static str,
    /// Nom affiché : « Continuer avec Google ».
    pub name: &'static str,
    pub authorize: &'static str,
    pub token: &'static str,
    pub scopes: &'static str,
    /// Réglages en plus, propres à ce service.
    pub extra: &'static [(&'static str, &'static str)],
    /// Adresse de retour acceptée par le service : son port est choisi à chaque fois.
    pub loopback: &'static str,
    /// Identifiant de Mail Dowze chez ce service, donné à la compilation.
    built_client: Option<&'static str>,
    /// Pour une app installée, ce « secret » n'en est pas un : Google le demande quand même.
    built_secret: Option<&'static str>,
}

impl OAuth {
    /// Identifiant et secret de l'app chez ce service. Sans eux, cette connexion n'est pas
    /// proposée : l'app doit d'abord être enregistrée chez le service.
    pub fn client(&self) -> Option<(String, Option<String>)> {
        let variable = |part: &str| {
            let name = format!("MAIL_DOWZE_{}_{part}", self.id.to_uppercase());
            std::env::var(name).ok().filter(|v| !v.is_empty())
        };
        let id = variable("CLIENT_ID").or(self.built_client.map(str::to_owned))?;
        let secret = variable("CLIENT_SECRET").or(self.built_secret.map(str::to_owned));
        Some((id, secret))
    }

    pub fn is_ready(&self) -> bool {
        self.client().is_some()
    }

    pub fn by_id(id: &str) -> Option<&'static Self> {
        [&GOOGLE, &MICROSOFT].into_iter().find(|o| o.id == id)
    }
}

pub static GOOGLE: OAuth = OAuth {
    id: "google",
    name: "Google",
    authorize: "https://accounts.google.com/o/oauth2/v2/auth",
    token: "https://oauth2.googleapis.com/token",
    scopes: "https://mail.google.com/ openid email",
    // Sans ces deux réglages, Google ne donne pas de quoi rester connecté.
    extra: &[("access_type", "offline"), ("prompt", "consent")],
    loopback: "127.0.0.1",
    built_client: option_env!("MAIL_DOWZE_GOOGLE_CLIENT_ID"),
    built_secret: option_env!("MAIL_DOWZE_GOOGLE_CLIENT_SECRET"),
};

pub static MICROSOFT: OAuth = OAuth {
    id: "microsoft",
    name: "Microsoft",
    authorize: "https://login.microsoftonline.com/common/oauth2/v2.0/authorize",
    token: "https://login.microsoftonline.com/common/oauth2/v2.0/token",
    scopes: "https://outlook.office.com/IMAP.AccessAsUser.All https://outlook.office.com/SMTP.Send offline_access openid email",
    extra: &[("prompt", "select_account")],
    loopback: "localhost",
    built_client: option_env!("MAIL_DOWZE_MICROSOFT_CLIENT_ID"),
    built_secret: None,
};

impl Provider {
    /// Serveur à utiliser, y compris pour un domaine personnel hébergé par ce service.
    pub fn server(&self) -> Option<Server> {
        match self.access {
            Access::Password(host, _) => Some(Server::secure(host)),
            Access::Bridge => Some(Server {
                host: "127.0.0.1".into(),
                port: 1143,
                security: Security::StartTls,
                username: None,
            }),
            Access::OwnPage(host) => Some(Server::secure(host)),
        }
    }

    /// Serveur d'envoi de ce service.
    pub fn sender(&self) -> Option<Server> {
        match self.access {
            // Apple n'accepte l'envoi que sur le port 587.
            Access::Password(_, host @ "smtp.mail.me.com") => {
                Some(Server::sender(host, Security::StartTls))
            }
            Access::Password(_, host) => Some(Server::sender(host, Security::Tls)),
            Access::Bridge => Some(Server {
                port: 1025,
                ..Server::sender("127.0.0.1", Security::StartTls)
            }),
            Access::OwnPage(_) => Some(Server::sender("smtp-mail.outlook.com", Security::StartTls)),
        }
    }

    pub fn owns(&self, address: &Address) -> bool {
        self.domains.contains(&address.domain())
    }

    pub fn by_id(id: &str) -> Option<&'static Self> {
        PROVIDERS.iter().find(|p| p.id == id)
    }

    pub fn of(address: &Address) -> Option<&'static Self> {
        PROVIDERS.iter().find(|p| p.owns(address))
    }

    pub fn by_host(host: &str) -> Option<&'static Self> {
        PROVIDERS
            .iter()
            .find(|p| matches!(p.access, Access::Password(known, _) | Access::OwnPage(known) if known == host))
    }
}

/// Services proposés à l'ajout d'une boîte. Les suivants sont reconnus à l'adresse.
pub const FEATURED: usize = 8;

pub const PROVIDERS: &[Provider] = &[
    Provider {
        id: "gmail",
        name: "Gmail",
        domains: &["gmail.com", "googlemail.com"],
        access: Access::Password("imap.gmail.com", "smtp.gmail.com"),
        advice: Some("Google demande un mot de passe d'application."),
        page: Some("https://myaccount.google.com/apppasswords"),
        oauth: Some(&GOOGLE),
    },
    Provider {
        id: "outlook",
        name: "Outlook",
        domains: &[
            "outlook.com",
            "hotmail.com",
            "live.com",
            "msn.com",
            "outlook.fr",
            "hotmail.fr",
            "live.fr",
            "hotmail.ch",
        ],
        access: Access::OwnPage("outlook.office365.com"),
        advice: None,
        page: None,
        oauth: Some(&MICROSOFT),
    },
    Provider {
        id: "icloud",
        name: "iCloud",
        domains: &["icloud.com", "me.com", "mac.com"],
        access: Access::Password("imap.mail.me.com", "smtp.mail.me.com"),
        advice: Some("Apple demande un mot de passe pour application."),
        page: Some("https://account.apple.com"),
        oauth: None,
    },
    Provider {
        id: "yahoo",
        name: "Yahoo",
        domains: &["yahoo.com", "yahoo.fr", "ymail.com"],
        access: Access::Password("imap.mail.yahoo.com", "smtp.mail.yahoo.com"),
        advice: Some("Yahoo demande un mot de passe d'application."),
        page: Some("https://login.yahoo.com/account/security"),
        oauth: None,
    },
    Provider {
        id: "proton",
        name: "Proton",
        domains: &["proton.me", "protonmail.com", "protonmail.ch", "pm.me"],
        access: Access::Bridge,
        advice: Some("Ouvre Proton Mail Bridge, puis copie le mot de passe qu'il affiche."),
        page: Some("https://proton.me/mail/bridge"),
        oauth: None,
    },
    Provider {
        id: "infomaniak",
        name: "Infomaniak",
        domains: &["ik.me", "ikmail.com", "etik.com"],
        access: Access::Password("mail.infomaniak.com", "mail.infomaniak.com"),
        advice: None,
        page: None,
        oauth: None,
    },
    Provider {
        id: "gmx",
        name: "GMX",
        domains: &["gmx.ch", "gmx.net", "gmx.de", "gmx.at"],
        access: Access::Password("imap.gmx.net", "mail.gmx.net"),
        advice: Some("Active d'abord l'accès IMAP dans les réglages de GMX."),
        page: None,
        oauth: None,
    },
    Provider {
        id: "bluewin",
        name: "Bluewin",
        domains: &["bluewin.ch"],
        access: Access::Password("imaps.bluewin.ch", "smtpauths.bluewin.ch"),
        advice: None,
        page: None,
        oauth: None,
    },
    Provider {
        id: "gmx-com",
        name: "GMX",
        domains: &["gmx.com"],
        access: Access::Password("imap.gmx.com", "mail.gmx.com"),
        advice: Some("Active d'abord l'accès IMAP dans les réglages de GMX."),
        page: None,
        oauth: None,
    },
    Provider {
        id: "orange",
        name: "Orange",
        domains: &["orange.fr", "wanadoo.fr"],
        access: Access::Password("imap.orange.fr", "smtp.orange.fr"),
        advice: None,
        page: None,
        oauth: None,
    },
    Provider {
        id: "free",
        name: "Free",
        domains: &["free.fr"],
        access: Access::Password("imap.free.fr", "smtp.free.fr"),
        advice: None,
        page: None,
        oauth: None,
    },
    Provider {
        id: "sfr",
        name: "SFR",
        domains: &["sfr.fr"],
        access: Access::Password("imap.sfr.fr", "smtp.sfr.fr"),
        advice: None,
        page: None,
        oauth: None,
    },
    Provider {
        id: "laposte",
        name: "La Poste",
        domains: &["laposte.net"],
        access: Access::Password("imap.laposte.net", "smtp.laposte.net"),
        advice: None,
        page: None,
        oauth: None,
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_service_se_reconnait_a_l_adresse_ou_au_serveur() {
        let of = |a: &str| Provider::of(&Address::parse(a).unwrap()).map(|p| p.id);
        assert_eq!(of("a@hotmail.com"), Some("outlook"));
        assert_eq!(of("a@dowze.ch"), None);
        assert_eq!(Provider::by_host("imap.gmail.com").unwrap().id, "gmail");
        assert!(Provider::by_host("imap.exemple.ch").is_none());
        assert!(Provider::by_host("").is_none());
    }
}
