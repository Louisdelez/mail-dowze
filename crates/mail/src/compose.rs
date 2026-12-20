//! Assemble ce que le serveur donne en un message à ranger.

use async_imap::imap_proto::BodyStructure;
use chrono::{DateTime, Duration, Utc};
use maildowze_core::{Address, AuthStatus, Direction, MediaKind, Message, Origin};
use maildowze_extract::{File, Mail, PartInfo};
use maildowze_storage::{Account, Arrival, StoredFile};
use maildowze_trust::Verdict;

use crate::folders::Role;

/// Une image plus lourde est demandée au serveur quand on la regarde.
const KEPT_IMAGE: usize = 1_500_000;

/// Au-delà, les clés de signature ont souvent disparu : on ne peut plus rien conclure.
const CHECKABLE: Duration = Duration::days(60);

/// Un mail tel que le serveur l'a rendu.
pub struct Received {
    pub uid: u32,
    pub raw: Vec<u8>,
    pub complete: bool,
    pub read: bool,
    pub received: DateTime<Utc>,
    pub is_labelled_sent: bool,
    /// Pièces jointes décrites par le serveur, quand le mail n'est pas lu en entier.
    pub files: Option<Vec<File>>,
}

pub struct Letter {
    pub received: Received,
    pub mail: Mail,
    pub outgoing: bool,
}

/// Le mail a-t-il été écrit par l'utilisateur ? Son adresse dans « De » ne suffit pas : les
/// escrocs l'imitent. Un mail envoyé n'a traversé aucun serveur, ou vient du dossier « Envoyés ».
pub fn open(received: Received, role: Role, me: &Address) -> Letter {
    let mail = maildowze_extract::read(&received.raw).unwrap_or_default();
    let is_mine = mail
        .from
        .as_ref()
        .is_some_and(|f| f.canonical() == me.canonical());
    let outgoing =
        role == Role::Sent || received.is_labelled_sent || (is_mine && !mail.has_travelled);
    Letter {
        received,
        mail,
        outgoing,
    }
}

/// Correspondant d'un mail sans adresse lisible. Aucun mail n'est jeté pour autant.
fn nobody() -> Address {
    Address::parse("inconnu@mail.invalid").expect("adresse valide")
}

pub fn finish(letter: Letter, verdict: Verdict, role: Role, account: &Account) -> Arrival {
    let Letter {
        received,
        mail,
        outgoing,
    } = letter;
    let me = account.address.canonical();
    let address = if outgoing {
        mail.to
            .iter()
            .find(|a| a.canonical() != me)
            .or_else(|| mail.to.first())
            .cloned()
    } else {
        mail.from.clone()
    }
    .unwrap_or_else(nobody);

    let origin = if role == Role::Junk {
        Origin::Spam
    } else if received.received.timestamp() < account.connected_at {
        Origin::Archive
    } else {
        Origin::Live
    };
    let auth = match verdict {
        _ if outgoing => AuthStatus::Verified,
        Verdict::Proven => AuthStatus::Verified,
        Verdict::Failed => AuthStatus::Unproven,
        Verdict::NoProof | Verdict::Unavailable => {
            if origin == Origin::Archive && Utc::now() - received.received > CHECKABLE {
                AuthStatus::Unchecked
            } else {
                AuthStatus::Unproven
            }
        }
    };
    // La date du mail est écrite par l'expéditeur : elle ne peut pas être dans le futur.
    let at = mail
        .date
        .filter(|d| *d <= received.received + Duration::days(1))
        .unwrap_or(received.received);

    let files: Vec<StoredFile> = received
        .files
        .unwrap_or(mail.files)
        .into_iter()
        .map(|file| StoredFile {
            content: (received.complete
                && file.attachment.kind == MediaKind::Image
                && file.attachment.size <= KEPT_IMAGE as u64)
                .then(|| maildowze_extract::file(&received.raw, file.part))
                .flatten(),
            attachment: file.attachment,
            mime: file.mime,
            part: file.part,
        })
        .collect();

    Arrival {
        uid: received.uid,
        print: print(
            mail.message_id.as_deref(),
            mail.from.as_ref(),
            at,
            mail.subject.as_deref(),
            received.raw.len(),
        ),
        message: Message {
            id: 0,
            account: account.address.clone(),
            address,
            direction: if outgoing {
                Direction::Outgoing
            } else {
                Direction::Incoming
            },
            auth,
            origin,
            subject: mail.subject,
            text: mail.text,
            links: mail.links,
            attachments: files.iter().map(|f| f.attachment.clone()).collect(),
            at,
            // Ce qu'on a écrit soi-même n'est jamais « non lu ».
            read: received.read || outgoing,
        },
        files,
    }
}

/// Reconnaît le même mail rangé à plusieurs endroits. L'identifiant seul ne suffit pas :
/// un expéditeur pourrait copier celui d'un autre pour faire disparaître un message.
fn print(
    id: Option<&str>,
    from: Option<&Address>,
    at: DateTime<Utc>,
    subject: Option<&str>,
    size: usize,
) -> String {
    let from = from.map(ToString::to_string).unwrap_or_default();
    match id {
        Some(id) => format!("{id}|{from}|{}", at.timestamp()),
        None => format!(
            "|{from}|{}|{size}|{}",
            at.timestamp(),
            subject.unwrap_or_default()
        ),
    }
}

/// Pièces jointes d'un gros mail, d'après la description du serveur.
pub fn files(structure: &BodyStructure<'_>) -> Vec<File> {
    let mut found = Vec::new();
    let mut leaf = 0;
    let mut waiting = vec![structure];
    while let Some(part) = waiting.pop() {
        let (common, other) = match part {
            BodyStructure::Multipart { bodies, .. } => {
                waiting.extend(bodies.iter().rev());
                continue;
            }
            BodyStructure::Basic { common, other, .. }
            | BodyStructure::Text { common, other, .. }
            | BodyStructure::Message { common, other, .. } => (common, other),
        };
        let param =
            |params: &Option<Vec<(std::borrow::Cow<'_, str>, std::borrow::Cow<'_, str>)>>,
             name: &str| {
                params.as_ref().and_then(|list| {
                    list.iter()
                        .find(|(key, _)| key.eq_ignore_ascii_case(name))
                        .map(|(_, value)| decode(value))
                })
            };
        let name = common
            .disposition
            .as_ref()
            .and_then(|d| param(&d.params, "filename"))
            .or_else(|| param(&common.ty.params, "name"));
        let is_base64 = matches!(
            other.transfer_encoding,
            async_imap::imap_proto::ContentEncoding::Base64
        );
        let size = u64::from(other.octets);
        let mime = format!("{}/{}", common.ty.ty, common.ty.subtype);
        let info = PartInfo {
            mime: &mime,
            name: name.as_deref(),
            is_attached: common
                .disposition
                .as_ref()
                .is_some_and(|d| d.ty.eq_ignore_ascii_case("attachment")),
            has_content_id: other.id.is_some(),
            raw_size: other.octets as usize,
        };
        // Le transport en texte grossit les fichiers d'un tiers environ.
        let size = if is_base64 { size * 73 / 100 } else { size };
        found.extend(maildowze_extract::describe(info, leaf, size));
        leaf += 1;
    }
    found
}

/// Décode un nom de fichier accentué (`=?utf-8?q?…?=`).
fn decode(value: &str) -> String {
    maildowze_extract::header_text(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account() -> Account {
        Account {
            id: 1,
            address: Address::parse("moi@dowze.ch").unwrap(),
            server: maildowze_core::Server::secure("imap.dowze.ch"),
            connected_at: Utc::now().timestamp(),
        }
    }

    fn arrival(headers: &str, role: Role, days_ago: i64, verdict: Verdict) -> Message {
        let received = Received {
            uid: 1,
            raw: format!("{headers}\r\nbonjour").into_bytes(),
            complete: true,
            read: false,
            received: Utc::now() - Duration::days(days_ago),
            is_labelled_sent: false,
            files: None,
        };
        let account = account();
        finish(
            open(received, role, &account.address),
            verdict,
            role,
            &account,
        )
        .message
    }

    #[test]
    fn une_imitation_de_moi_reste_un_mail_recu() {
        let forged = "Received: from x by y; Sun, 20 Dec 2026 10:00:00 +0100\r\nFrom: moi@dowze.ch\r\nTo: moi@dowze.ch\r\n";
        let m = arrival(forged, Role::Inbox, 0, Verdict::NoProof);
        assert_eq!(
            (m.direction, m.auth),
            (Direction::Incoming, AuthStatus::Unproven)
        );
        let sent = "From: moi@dowze.ch\r\nTo: moi@dowze.ch, marie@exemple.ch\r\n";
        let m = arrival(sent, Role::Other, 0, Verdict::NoProof);
        assert_eq!(
            (m.direction, m.address.to_string().as_str()),
            (Direction::Outgoing, "marie@exemple.ch")
        );
        assert!(m.read);
    }

    #[test]
    fn un_vieux_mail_incontrolable_n_est_pas_accuse() {
        let from = "From: marie@exemple.ch\r\n";
        let auth = |role, days, verdict| arrival(from, role, days, verdict).auth;
        assert_eq!(
            auth(Role::Inbox, 900, Verdict::NoProof),
            AuthStatus::Unchecked
        );
        assert_eq!(
            auth(Role::Inbox, 900, Verdict::Failed),
            AuthStatus::Unproven
        );
        assert_eq!(
            auth(Role::Junk, 900, Verdict::NoProof),
            AuthStatus::Unproven
        );
        assert_eq!(auth(Role::Inbox, 3, Verdict::NoProof), AuthStatus::Unproven);
    }

    #[test]
    fn une_date_future_est_corrigee_et_rien_n_est_perdu() {
        let m = arrival(
            "Date: Fri, 01 Jan 2100 00:00:00 +0000\r\n",
            Role::Inbox,
            1,
            Verdict::Failed,
        );
        assert!(m.at < Utc::now());
        assert_eq!(m.address, nobody());
        assert_eq!(m.text, "bonjour");
    }
}
