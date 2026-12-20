//! Vérifie qu'un mail vient vraiment du domaine qu'il affiche (SPF, DKIM et DMARC).

mod header;

use std::net::IpAddr;

use mail_auth::spf::verify::SpfParameters;
use mail_auth::{AuthenticatedMessage, DkimResult, MessageAuthenticator, SpfResult};
use mail_parser::{MessageParser, MessageRef, Protocol, Received};
use maildowze_core::Address;

use crate::header::Report;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Le domaine de l'expéditeur a signé ou autorisé ce mail.
    Proven,
    /// Le contrôle prévu par ce domaine a échoué : c'est probablement un faux.
    Failed,
    /// Rien ne prouve l'origine, dans un sens ou dans l'autre.
    NoProof,
    /// Contrôle impossible pour l'instant, par exemple sans réponse du réseau.
    Unavailable,
}

/// Nom sous lequel un grand service signe ses propres contrôles. Il retire les imitations.
pub fn service_for(imap_host: &str) -> Option<&'static str> {
    matches!(imap_host, "imap.gmail.com" | "imap.googlemail.com").then_some("mx.google.com")
}

pub struct Checker {
    authenticator: MessageAuthenticator,
}

impl Checker {
    pub fn new() -> Result<Self, String> {
        MessageAuthenticator::new_system_conf()
            .or_else(|_| MessageAuthenticator::new_cloudflare())
            .map(|authenticator| Self { authenticator })
            .map_err(|e| e.to_string())
    }

    /// Contrôle un mail. `complete` : le contenu est là en entier, ses signatures sont vérifiables.
    pub async fn check(&self, raw: &[u8], service: Option<&str>, complete: bool) -> Verdict {
        // Les données lues ne sont pas gardées pendant les questions au réseau.
        let Some(facts) = Facts::read(raw, service) else {
            return Verdict::Failed;
        };
        if let Some(verdict) = facts.report.verdict(&facts.from) {
            return verdict;
        }

        let mut unavailable = false;
        if let Some(hop) = &facts.hop
            && aligned(domain_of(&hop.sender), &facts.from)
        {
            let question = SpfParameters::mail_from(hop.ip, &hop.helo, "localhost", &hop.sender);
            match self.authenticator.verify_spf(question).await.result() {
                SpfResult::Pass => return Verdict::Proven,
                SpfResult::TempError => unavailable = true,
                _ => {}
            }
        }
        if complete && let Some(message) = AuthenticatedMessage::parse(raw) {
            for output in self.authenticator.verify_dkim(&message).await {
                let Some(signature) = output.signature() else {
                    continue;
                };
                // Une signature qui ne couvre qu'un début de mail laisse ajouter n'importe quoi.
                if signature.l != 0 || !aligned(&signature.d, &facts.from) {
                    continue;
                }
                match output.result() {
                    DkimResult::Pass => return Verdict::Proven,
                    DkimResult::TempError(_) => unavailable = true,
                    _ => {}
                }
            }
        }
        if unavailable {
            Verdict::Unavailable
        } else {
            Verdict::NoProof
        }
    }
}

fn domain_of(address: &str) -> &str {
    address
        .rsplit_once('@')
        .map_or(address, |(_, domain)| domain)
}

/// Même organisation : `mail.exemple.ch` peut parler pour `exemple.ch`.
fn aligned(domain: &str, from: &Address) -> bool {
    Address::parse(&format!("x@{}", domain.trim_end_matches('.')))
        .is_ok_and(|a| a.organisation_domain() == from.organisation_domain())
}

/// Arrivée du mail chez le fournisseur, telle que son serveur l'a notée.
#[derive(Debug, PartialEq)]
struct Hop {
    ip: IpAddr,
    helo: String,
    sender: String,
}

struct Facts {
    from: Address,
    report: Report,
    hop: Option<Hop>,
}

impl Facts {
    /// `None` si l'expéditeur affiché est absent ou ambigu.
    fn read(raw: &[u8], service: Option<&str>) -> Option<Self> {
        let parsed = MessageParser::new().parse(raw)?;
        let message = parsed.root();
        let mut authors = message.all_from().flat_map(|list| {
            list.mailboxes()
                .map(|m| m.address().and_then(|a| Address::parse(a).ok()))
        });
        let from = authors.next()??;
        if authors.next().is_some() {
            return None;
        }

        let (arrival, hop_ip) = arrival(message);
        let mut report = Report::default();
        let mut sender = None;
        for header in message.headers().iter() {
            // Plus bas que l'arrivée, tout a pu être écrit par l'expéditeur.
            let is_ours = header.offset_field() < arrival;
            let name = header.raw_name();
            if name.eq_ignore_ascii_case("Authentication-Results") {
                let value = String::from_utf8_lossy(header.raw_value());
                match service {
                    // Le premier contrôle qui porte ce nom est celui du service.
                    Some(service) if report.is_empty() => report.add(&value, Some(service)),
                    Some(_) => {}
                    None if is_ours => report.add(&value, None),
                    None => {}
                }
            } else if name.eq_ignore_ascii_case("Return-Path") && is_ours && sender.is_none() {
                let value = String::from_utf8_lossy(header.raw_value());
                sender = Some(value.trim().trim_matches(['<', '>']).to_owned());
            }
        }
        let hop = hop_ip.zip(sender).and_then(|((ip, helo), sender)| {
            (!sender.is_empty()).then_some(Hop { ip, helo, sender })
        });
        Some(Self { from, report, hop })
    }
}

fn is_private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_private() || ip.is_link_local(),
        IpAddr::V6(ip) => (ip.segments()[0] & 0xfe00) == 0xfc00,
    }
}

/// Place de l'en-tête écrit quand le mail est entré chez le fournisseur, et adresse du serveur
/// qui l'a remis. Les trajets internes, du haut vers cette entrée, sont passés.
fn arrival(message: MessageRef<'_>) -> (u32, Option<(IpAddr, String)>) {
    for header in message.headers().iter() {
        if !header.raw_name().eq_ignore_ascii_case("Received") {
            continue;
        }
        let Some(received) = header.value().as_received() else {
            return (header.offset_field(), None);
        };
        if received.from().is_none() && received.from_ip().is_none() {
            continue;
        }
        match received.from_ip() {
            Some(ip) if ip.is_loopback() => {}
            Some(_) if received.with().is_some_and(is_lmtp) => {}
            // Serveur caché derrière un réseau privé : la vraie adresse est perdue, et rien ne
            // dit si la ligne suivante est de lui ou de l'expéditeur.
            Some(ip) if is_private(ip) => return (header.offset_field(), None),
            Some(ip) => return (header.offset_field(), Some((ip, helo(received)))),
            None if received.with().is_some_and(is_lmtp) => {}
            None => return (header.offset_field(), None),
        }
    }
    (0, None)
}

fn helo(received: Received<'_>) -> String {
    use mail_parser::Host;
    match received.helo().or_else(|| received.from()) {
        Some(Host::Name(name)) => name.to_owned(),
        Some(Host::IpAddr(ip)) => ip.to_string(),
        None => String::new(),
    }
}

fn is_lmtp(protocol: Protocol) -> bool {
    matches!(
        protocol,
        Protocol::LMTP | Protocol::LMTPA | Protocol::LMTPS | Protocol::LMTPSA
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOP: &str = "Received: from mail.exemple.ch (mail.exemple.ch [203.0.113.9]) by mx.dowze.ch with ESMTPS id 1; Sun, 20 Dec 2026 10:00:00 +0100\r\n";

    fn verdict(headers: &str, service: Option<&str>) -> Option<Verdict> {
        let raw = format!("{headers}Subject: x\r\n\r\nbonjour");
        let facts = Facts::read(raw.as_bytes(), service)?;
        facts.report.verdict(&facts.from)
    }

    #[test]
    fn le_controle_du_fournisseur_est_lu_seulement_au_dessus_de_l_arrivee() {
        let pass = "Authentication-Results: mx.dowze.ch; dmarc=pass header.from=banque.ch\r\n";
        let from = "From: info@banque.ch\r\n";
        assert_eq!(
            verdict(&format!("{pass}{HOP}{from}"), None),
            Some(Verdict::Proven)
        );
        assert_eq!(verdict(&format!("{HOP}{pass}{from}"), None), None);
        assert_eq!(verdict(&format!("{pass}{from}"), None), None);
    }

    #[test]
    fn un_trajet_interne_ne_cache_pas_l_arrivee() {
        let raw = format!(
            "Return-Path: <info@exemple.ch>\r\nReceived: from mx.dowze.ch ([10.0.0.2]) by imap.dowze.ch with LMTP id 2; Sun, 20 Dec 2026 10:00:01 +0100\r\n{HOP}Return-Path: <faux@banque.ch>\r\nFrom: info@exemple.ch\r\n\r\nx"
        );
        let hop = Facts::read(raw.as_bytes(), None).unwrap().hop.unwrap();
        assert_eq!(hop.ip, "203.0.113.9".parse::<IpAddr>().unwrap());
        assert_eq!(hop.sender, "info@exemple.ch");
    }

    #[test]
    fn un_serveur_cache_ne_fait_pas_croire_un_faux_trajet() {
        let hidden = "Received: from x (x [172.17.0.1]) by mx.dowze.ch with ESMTP id 1; Sun, 20 Dec 2026 10:00:00 +0100\r\n";
        let fake = "Authentication-Results: mx.dowze.ch; dmarc=pass header.from=banque.ch\r\n";
        let from = "From: info@banque.ch\r\n";
        assert_eq!(verdict(&format!("{hidden}{fake}{HOP}{from}"), None), None);
    }

    #[test]
    fn gmail_est_cru_sur_son_premier_controle() {
        let real = "Authentication-Results: mx.google.com; dkim=pass header.i=@voleur.ru; spf=pass smtp.mailfrom=x@voleur.ru; dmarc=fail (p=REJECT) header.from=banque.ch\r\n";
        let fake = "Authentication-Results: mx.google.com; dmarc=pass header.from=banque.ch\r\n";
        let from = "From: info@banque.ch\r\n";
        let gmail = service_for("imap.gmail.com");
        assert_eq!(
            verdict(&format!("{HOP}{real}{fake}{from}"), gmail),
            Some(Verdict::Failed)
        );
        assert_eq!(
            verdict(&format!("{HOP}{fake}{from}"), gmail),
            Some(Verdict::Proven)
        );
    }

    #[test]
    fn un_expediteur_ambigu_est_refuse() {
        for from in [
            "From: info@banque.ch, x@voleur.ru\r\n",
            "From: info@banque.ch\r\nFrom: x@voleur.ru\r\n",
            "",
        ] {
            assert!(Facts::read(format!("{from}\r\nx").as_bytes(), None).is_none());
        }
    }

    #[test]
    fn un_domaine_voisin_n_est_pas_le_meme() {
        let from = Address::parse("info@news.banque.ch").unwrap();
        assert!(aligned("banque.ch", &from) && aligned("mail.banque.ch.", &from));
        assert!(!aligned("banque.ch.voleur.ru", &from) && !aligned("ch", &from));
    }
}
