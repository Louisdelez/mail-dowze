//! Trouve le serveur d'une boîte à partir de son adresse.

use hickory_resolver::TokioResolver;
use hickory_resolver::proto::rr::RData;
use maildowze_core::{Address, ConnectError, Password, Provider, Security, Server};

use crate::session;

pub enum Found {
    /// À essayer dans l'ordre, sans danger : le domaine de l'utilisateur ou un service connu.
    Servers(Vec<Server>),
    /// Ce service demande une connexion que l'app ne sait pas encore faire.
    Unsupported(&'static str),
    /// Annoncé par le domaine, mais situé ailleurs : à confirmer avant d'y envoyer un mot de passe.
    Elsewhere(Server),
}

const GMAIL: &str = "imap.gmail.com";
const MICROSOFT: &str = "Outlook et Microsoft 365 demandent une connexion par leur propre page. Elle arrive à une prochaine étape.";

/// Serveurs des hébergeurs courants, reconnus à celui qui reçoit le mail du domaine.
const HOSTS: &[(&str, &str)] = &[
    ("google.com", GMAIL),
    ("googlemail.com", GMAIL),
    ("icloud.com", "imap.mail.me.com"),
    ("infomaniak.ch", "mail.infomaniak.com"),
    ("hostpoint.ch", "imap.mail.hostpoint.ch"),
    ("ovh.net", "ssl0.ovh.net"),
    ("gandi.net", "mail.gandi.net"),
    ("messagingengine.com", "imap.fastmail.com"),
];

/// Serveurs d'envoi qui ne portent pas le nom attendu.
const SENDERS: &[(&str, &str)] = &[
    ("imap.mail.hostpoint.ch", "asmtp.mail.hostpoint.ch"),
    ("ssl0.ovh.net", "ssl0.ovh.net"),
    ("mail.gandi.net", "mail.gandi.net"),
    ("imap.fastmail.com", "smtp.fastmail.com"),
];

/// Ces services rangent eux-mêmes une copie de ce qui part.
pub fn keeps_sent(host: &str) -> bool {
    host == GMAIL || is_under(host, "office365.com") || session::is_this_computer(host)
}

/// Serveurs d'envoi à essayer, du plus sûr au moins sûr. Le mot de passe y passera : ils sont
/// soit connus, soit chez le même fournisseur que la réception.
pub async fn senders(address: &Address, receiver: &Server) -> Vec<Server> {
    if let Some(known) = provider(&receiver.host).and_then(Provider::sender) {
        return vec![known];
    }
    if let Some((_, host)) = SENDERS.iter().find(|(host, _)| *host == receiver.host) {
        return vec![Server::sender(host, Security::Tls)];
    }
    let mut hosts = Vec::new();
    if let Some(rest) = receiver.host.strip_prefix("imap") {
        hosts.push(format!("smtp{rest}"));
    }
    hosts.push(receiver.host.clone());
    let mut servers: Vec<Server> = hosts
        .iter()
        .flat_map(|host| {
            [Security::Tls, Security::StartTls].map(|security| Server::sender(host, security))
        })
        .collect();

    let house = Address::parse(&format!("x@{}", receiver.host))
        .map(|a| a.organisation_domain().to_owned())
        .unwrap_or_default();
    let resolver = TokioResolver::builder_tokio()
        .ok()
        .and_then(|b| b.build().ok());
    if let Some(resolver) = resolver {
        let name = |service: &str| format!("_{service}._tcp.{}.", address.domain());
        let (tls, start_tls) = tokio::join!(
            resolver.srv_lookup(name("submissions")),
            resolver.srv_lookup(name("submission")),
        );
        for (lookup, security) in [(tls, Security::Tls), (start_tls, Security::StartTls)] {
            for record in lookup.iter().flat_map(|l| l.answers()) {
                if let RData::SRV(srv) = &record.data {
                    let host = host_name(&srv.target.to_utf8());
                    let is_trusted = !house.is_empty() && is_under(&host, &house)
                        || is_under(&host, address.organisation_domain());
                    if is_trusted {
                        servers.push(Server {
                            port: srv.port,
                            ..Server::sender(&host, security)
                        });
                    }
                }
            }
        }
    }
    servers
}

fn is_under(host: &str, domain: &str) -> bool {
    host == domain
        || host
            .strip_suffix(domain)
            .is_some_and(|rest| rest.ends_with('.'))
}

/// Façon de se connecter à un service connu.
fn through(provider: &Provider) -> Found {
    provider
        .server()
        .map_or(Found::Unsupported(MICROSOFT), |s| Found::Servers(vec![s]))
}

/// Services reconnus sans question au réseau.
fn known(address: &Address) -> Option<Found> {
    if address.service() == "Outlook" {
        return Some(Found::Unsupported(MICROSOFT));
    }
    Provider::of(address).map(through)
}

/// Reconnaît l'hébergeur au serveur qui reçoit le mail.
fn by_exchange(exchange: &str) -> Option<Found> {
    let id = if is_under(exchange, "outlook.com") {
        "outlook"
    } else if is_under(exchange, "protonmail.ch") {
        "proton"
    } else {
        return HOSTS
            .iter()
            .find(|(domain, _)| is_under(exchange, domain))
            .map(|(_, host)| Found::Servers(vec![Server::secure(host)]));
    };
    Provider::by_id(id).map(through)
}

pub async fn find(address: &Address) -> Found {
    if let Some(found) = known(address) {
        return found;
    }
    let domain = address.domain();
    let mut servers = Vec::new();
    let mut elsewhere = None;

    if let Some(resolver) = TokioResolver::builder_tokio()
        .ok()
        .and_then(|b| b.build().ok())
    {
        let (exchange, service) = tokio::join!(
            resolver.mx_lookup(format!("{domain}.")),
            resolver.srv_lookup(format!("_imaps._tcp.{domain}.")),
        );
        let mut exchanges: Vec<(u16, String)> = exchange
            .iter()
            .flat_map(|lookup| lookup.answers())
            .filter_map(|record| match &record.data {
                RData::MX(mx) => Some((mx.preference, host_name(&mx.exchange.to_utf8()))),
                _ => None,
            })
            .collect();
        exchanges.sort();
        if let Some(found) = exchanges.iter().find_map(|(_, host)| by_exchange(host)) {
            return found;
        }
        for record in service.iter().flat_map(|lookup| lookup.answers()) {
            if let RData::SRV(srv) = &record.data {
                let host = host_name(&srv.target.to_utf8());
                if host.is_empty() {
                    continue;
                }
                let server = Server {
                    port: srv.port,
                    ..Server::secure(&host)
                };
                if is_under(&server.host, address.organisation_domain()) {
                    servers.push(server);
                } else {
                    elsewhere = Some(server);
                }
            }
        }
        servers.extend(["imap", "mail"].map(|name| Server::secure(&format!("{name}.{domain}"))));
        for (_, host) in exchanges {
            if is_under(&host, address.organisation_domain()) {
                servers.push(Server::secure(&host));
            } else if elsewhere.is_none() {
                elsewhere = Some(Server::secure(&host));
            }
        }
    } else {
        servers.extend(["imap", "mail"].map(|name| Server::secure(&format!("{name}.{domain}"))));
    }

    match elsewhere {
        Some(server) if servers.is_empty() => Found::Elsewhere(server),
        _ => Found::Servers(servers),
    }
}

/// Serveur annoncé hors du domaine, quand aucun autre n'a répondu.
pub async fn suggestion(address: &Address) -> Option<Server> {
    let resolver = TokioResolver::builder_tokio().ok()?.build().ok()?;
    let lookup = resolver
        .srv_lookup(format!("_imaps._tcp.{}.", address.domain()))
        .await
        .ok()?;
    lookup
        .answers()
        .iter()
        .find_map(|record| match &record.data {
            RData::SRV(srv) => Some(Server {
                port: srv.port,
                ..Server::secure(&host_name(&srv.target.to_utf8()))
            })
            .filter(|s| !s.host.is_empty()),
            _ => None,
        })
}

fn host_name(name: &str) -> String {
    name.trim_end_matches('.').to_lowercase()
}

/// Service derrière ce serveur, y compris l'app Bridge de Proton.
fn provider(host: &str) -> Option<&'static Provider> {
    if session::is_this_computer(host) {
        Provider::by_id("proton")
    } else {
        Provider::by_host(host)
    }
}

/// Explique un mot de passe refusé, avec un conseil adapté au service.
pub fn refusal(host: &str) -> ConnectError {
    let provider = provider(host);
    let advice = match provider.and_then(|p| p.advice) {
        Some(advice) => format!("Mot de passe refusé. {advice}"),
        None => "Adresse ou mot de passe refusé.".to_owned(),
    };
    ConnectError::Refused {
        advice,
        page: provider.and_then(|p| p.page).map(str::to_owned),
    }
}

/// Google affiche ses mots de passe d'application par groupes de quatre lettres.
pub fn tidy_password(host: &str, password: Password) -> Password {
    if host == GMAIL {
        Password(password.0.split_whitespace().collect())
    } else {
        password
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn les_services_courants_sont_reconnus() {
        let of = |a: &str| known(&Address::parse(a).unwrap());
        assert!(
            matches!(of("a@gmail.com"), Some(Found::Servers(s)) if s[0].host == "imap.gmail.com")
        );
        assert!(matches!(of("a@outlook.com"), Some(Found::Unsupported(_))));
        assert!(matches!(of("a@proton.me"), Some(Found::Servers(s)) if s[0].host == "127.0.0.1"));
        assert!(of("a@dowze.ch").is_none());
    }

    #[test]
    fn un_faux_hebergeur_n_est_pas_reconnu() {
        assert!(matches!(
            by_exchange("aspmx.l.google.com"),
            Some(Found::Servers(_))
        ));
        assert!(by_exchange("aspmx.l.google.com.voleur.ru").is_none());
        assert!(by_exchange("fauxgoogle.com").is_none());
    }
}
