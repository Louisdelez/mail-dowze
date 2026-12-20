//! Transforme un mail brut en message de conversation : texte simple, liens et fichiers.

mod html;
mod links;
mod plain;
mod tidy;

use chrono::{DateTime, Utc};
use mail_parser::{AddressList, Message, MessageParser, MessagePart, PartKind};
use maildowze_core::{Address, Attachment, Link, MediaKind};

use crate::links::Found;

/// Signe les mails écrits par l'app : leur objet ne fait que répéter les premiers mots.
pub const MAILER: &str = "Mail Dowze";

/// Contenu utile d'un mail.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mail {
    pub from: Option<Address>,
    /// Destinataires visibles, dans l'ordre du mail.
    pub to: Vec<Address>,
    /// Objet à afficher, s'il apporte quelque chose.
    pub subject: Option<String>,
    /// Objet complet.
    pub title: Option<String>,
    pub text: String,
    /// Passage auquel l'auteur répond, quand il l'a choisi dans l'app.
    pub quote: Option<String>,
    /// Les boutons d'abord, puis les liens du texte, enfin les liens de pied de page.
    pub links: Vec<Link>,
    pub files: Vec<File>,
    pub date: Option<DateTime<Utc>>,
    pub message_id: Option<String>,
    /// Un mail qui a voyagé garde la trace des serveurs traversés.
    pub has_travelled: bool,
}

/// Pièce jointe. `part` est sa place parmi les morceaux du mail, la même que côté serveur.
#[derive(Clone, Debug, PartialEq)]
pub struct File {
    pub attachment: Attachment,
    pub mime: String,
    pub part: usize,
}

/// Ce qu'on sait d'un morceau de mail, lu en entier ou seulement décrit par le serveur.
#[derive(Clone, Copy, Debug)]
pub struct PartInfo<'a> {
    pub mime: &'a str,
    pub name: Option<&'a str>,
    pub is_attached: bool,
    pub has_content_id: bool,
    /// Taille encodée, telle qu'elle voyage.
    pub raw_size: usize,
}

/// Une petite image insérée dans la mise en page est un logo ou un pictogramme, pas une photo.
const DECORATION_LIMIT: usize = 30_000;

/// Décrit un morceau comme pièce jointe, ou `None` s'il fait partie du texte ou de l'habillage.
pub fn describe(info: PartInfo<'_>, part: usize, size: u64) -> Option<File> {
    let mime = info.mime.to_ascii_lowercase();
    let is_body = matches!(mime.as_str(), "text/plain" | "text/html")
        && info.name.is_none()
        && !info.is_attached;
    let is_signature = matches!(
        mime.as_str(),
        "application/pgp-signature"
            | "application/pkcs7-signature"
            | "application/x-pkcs7-signature"
    );
    let is_decoration = mime.starts_with("image/")
        && info.has_content_id
        && !info.is_attached
        && info.raw_size < DECORATION_LIMIT;
    if is_body || is_signature || is_decoration {
        return None;
    }
    let name = info
        .name
        .map(tidy::file_name)
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| default_name(&mime));
    Some(File {
        attachment: Attachment {
            name,
            kind: MediaKind::from_mime(&mime),
            size,
            preview: None,
        },
        mime,
        part,
    })
}

fn default_name(mime: &str) -> String {
    match mime {
        "message/rfc822" => "Message transféré.eml".into(),
        "text/calendar" => "Invitation.ics".into(),
        "image/jpeg" => "Photo.jpg".into(),
        _ => match mime.split_once('/') {
            Some(("image", kind)) if kind.chars().all(char::is_alphanumeric) => {
                format!("Photo.{kind}")
            }
            _ => "Fichier".into(),
        },
    }
}

fn mime_of(part: &MessagePart<'_>) -> String {
    match (part.content_type(), part.kind()) {
        (Some(t), _) => t.subtype().map_or_else(
            || t.ctype().to_owned(),
            |subtype| format!("{}/{subtype}", t.ctype()),
        ),
        (None, PartKind::Message(_)) => "message/rfc822".into(),
        (None, _) => "text/plain".into(),
    }
}

/// Morceaux qui ont un contenu, dans l'ordre où le serveur les décrit aussi.
fn leaves<'m>(message: &'m Message<'_>) -> impl Iterator<Item = MessagePart<'m>> {
    message.root().parts().filter(|p| !p.is_multipart())
}

fn addresses(list: Option<AddressList<'_>>) -> Vec<Address> {
    list.into_iter()
        .flat_map(|l| l.mailboxes())
        .filter_map(|m| m.address())
        .filter_map(|a| Address::parse(a).ok())
        .collect()
}

/// Lit un mail, même coupé avant la fin.
pub fn read(raw: &[u8]) -> Option<Mail> {
    let message = MessageParser::new().parse(raw)?;
    let is_reply = message.in_reply_to().is_some() && !is_forward(message.subject());

    let mut text = String::new();
    let mut found = Vec::new();
    for part in message.root().html_body() {
        let Some(content) = part.text() else {
            continue;
        };
        let (block, block_links) = match part.kind() {
            PartKind::Html => html::read(&content, is_reply),
            PartKind::Text => {
                let flowed = part
                    .content_type()
                    .and_then(|t| t.attribute("format"))
                    .is_some_and(|f| f.eq_ignore_ascii_case("flowed"));
                plain::read(&content, is_reply, flowed)
            }
            _ => continue,
        };
        if !block.is_empty() {
            if !text.is_empty() {
                text.push_str("\n\n");
            }
            text.push_str(&block);
        }
        found.extend(block_links);
    }

    let links = links::arrange(found);
    let is_ours = message
        .headers()
        .get("X-Mailer")
        .is_some_and(|header| header.raw_value().trim_ascii() == MAILER.as_bytes());
    let subject = title(message.subject(), is_reply).filter(|_| !is_ours);
    let text = tidy::without_echo(&text, subject.as_deref(), &links);

    let (quote, text) = match text.split_once("\n\n") {
        Some((start, rest)) if is_ours && start.lines().all(|l| l.starts_with("> ")) => (
            Some(start.replace("\n> ", "\n")[2..].to_owned()),
            rest.to_owned(),
        ),
        _ => (None, text),
    };

    let files = leaves(&message)
        .enumerate()
        .filter_map(|(index, part)| {
            let mime = mime_of(&part);
            let info = PartInfo {
                mime: &mime,
                name: part.attachment_name(),
                is_attached: part
                    .content_disposition()
                    .is_some_and(|d| d.is_attachment()),
                has_content_id: part.content_id().is_some(),
                raw_size: part.raw_body().len(),
            };
            describe(info, index, part.decoded_len() as u64)
        })
        .collect();

    let mut to = addresses(message.to());
    to.extend(addresses(message.cc()));
    to.extend(addresses(message.bcc()));

    Some(Mail {
        from: addresses(message.from()).into_iter().next(),
        to,
        subject,
        title: message.subject().map(tidy::line).filter(|t| !t.is_empty()),
        text,
        quote,
        links,
        files,
        date: message
            .date()
            .filter(mail_parser::DateTime::is_valid)
            .and_then(|d| DateTime::from_timestamp(d.to_timestamp(), 0)),
        message_id: message.message_id().map(str::to_owned),
        has_travelled: message.received().is_some(),
    })
}

/// Contenu d'une pièce jointe.
pub fn file(raw: &[u8], part: usize) -> Option<Vec<u8>> {
    let message = MessageParser::new().parse(raw)?;
    let part = leaves(&message).nth(part)?;
    Some(match part.kind() {
        PartKind::Message(nested) => nested.raw().to_vec(),
        _ => part.decoded().into_owned(),
    })
}

/// Décode un texte d'en-tête accentué, comme `=?utf-8?q?R=C3=A9union?=`.
pub fn header_text(value: &str) -> String {
    let line = format!("Subject: {}\r\n\r\n", value.replace(['\r', '\n'], " "));
    MessageParser::new()
        .parse(line.as_bytes())
        .and_then(|m| m.subject().map(str::to_owned))
        .unwrap_or_else(|| value.to_owned())
}

fn starts_with_any(subject: &str, prefixes: &[&str]) -> bool {
    let subject = subject.trim_start().to_lowercase();
    prefixes.iter().any(|prefix| {
        subject
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.trim_start().starts_with(':'))
    })
}

fn is_forward(subject: Option<&str>) -> bool {
    subject.is_some_and(|s| starts_with_any(s, &["fwd", "fw", "tr", "wg", "i"]))
}

/// Le sujet n'est utile que pour ouvrir un échange : « Re: … » ne dit rien de nouveau.
fn title(subject: Option<&str>, is_reply: bool) -> Option<String> {
    let subject = tidy::line(subject?);
    let repeated = is_reply || starts_with_any(&subject, &["re", "aw", "ré", "rép", "antw"]);
    (!subject.is_empty() && !repeated).then_some(subject)
}

pub(crate) type Block = (String, Vec<Found>);

#[cfg(test)]
mod tests {
    use super::*;

    fn mail(headers: &str, body: &str) -> Mail {
        read(
            format!("From: Marie <marie@exemple.ch>\r\nTo: moi@dowze.ch\r\n{headers}\r\n{body}")
                .as_bytes(),
        )
        .unwrap()
    }

    fn html(body: &str) -> Mail {
        mail("Content-Type: text/html; charset=utf-8\r\n", body)
    }

    #[test]
    fn un_mail_commercial_devient_un_court_message() {
        let m = html(
            "<html><head><style>p{color:red}</style><title>x</title></head><body>\
             <div style='display:none;max-height:0'>Aperçu caché&zwnj;&nbsp;</div>\
             <table><tr><td><img src=logo.png width=1></td></tr>\
             <tr><td><h1>Ta commande est en route</h1></td></tr>\
             <tr><td>Commande</td><td><b>4821</b></td></tr>\
             <tr><td>Total</td><td>CHF&nbsp;42.00</td></tr>\
             <tr><td><a href='https://suivi.boutique.ch/4821?x=1'> Suivre le colis </a></td></tr>\
             <tr><td><a href='https://boutique.ch/unsub'>Se désabonner</a> | <a href='https://boutique.ch/cgv'>CGV</a></td></tr>\
             </table></body></html>",
        );
        assert_eq!(
            m.text,
            "Ta commande est en route\n\nCommande 4821\nTotal CHF 42.00"
        );
        let links: Vec<_> = m
            .links
            .iter()
            .map(|l| (l.label.as_str(), l.domain.as_str()))
            .collect();
        assert_eq!(
            links,
            [
                ("Suivre le colis", "suivi.boutique.ch"),
                ("Se désabonner", "boutique.ch"),
                ("CGV", "boutique.ch")
            ]
        );
    }

    #[test]
    fn le_titre_et_les_rangees_de_liens_ne_se_repetent_pas() {
        let body = "<h1>Les nouveautés</h1><p>Voici notre sélection.</p>\
                    <a href='https://a.ch/1'>Lampe</a> <a href='https://a.ch/2'>Table</a>";
        let m = mail(
            "Subject: Les nouveautés\r\nContent-Type: text/html; charset=utf-8\r\n",
            body,
        );
        assert_eq!(m.text, "Voici notre sélection.");
        assert_eq!(m.links.len(), 2);
        let m = mail("Subject: Salut\r\n", "Salut");
        assert_eq!(m.text, "Salut");
    }

    #[test]
    fn un_lien_montre_sa_vraie_destination() {
        let m = html(
            "<p>Va sur <a href='https://facebook.com@voleur.example/a'>facebook.com</a> vite</p>\
             <a href='javascript:alert(1)'>Clique</a><br><a href='https://fаcebook.com/'>Compte</a>",
        );
        assert_eq!(m.text, "Va sur facebook.com vite\n\nClique");
        assert_eq!(m.links[0].domain, "xn--fcebook-2fg.com");
        assert_eq!(m.links[1].domain, "voleur.example");
        assert_eq!(m.links.len(), 2);
    }

    #[test]
    fn une_reponse_ne_repete_pas_la_conversation() {
        let reply = "Subject: Re: Samedi\r\nIn-Reply-To: <a@b>\r\nContent-Type: text/html\r\n";
        let gmail = mail(
            reply,
            "<div dir=ltr>Oui, 9 h !</div><br><div class='gmail_quote gmail_quote_container'>\
             <div class=gmail_attr>Le lun. 3 mai, Moi a écrit :</div><blockquote>Samedi ?</blockquote></div>",
        );
        assert_eq!(
            (gmail.text.as_str(), gmail.subject.as_deref()),
            ("Oui, 9 h !", None)
        );
        let outlook = mail(
            reply,
            "<p>D'accord.</p><div id=appendonsend></div><hr><div>De : Moi</div><div>Samedi ?</div>",
        );
        assert_eq!(outlook.text, "D'accord.");
        let plain = mail(
            "In-Reply-To: <a@b>\r\n",
            "Parfait.\r\n\r\nLe lun. 3 mai 2026 à 10:00,\r\nMoi <moi@dowze.ch> a écrit :\r\n> Samedi ?\r\n>\r\n> Oui\r\n",
        );
        assert_eq!(plain.text, "Parfait.");
    }

    #[test]
    fn un_transfert_garde_tout() {
        let m = mail(
            "Subject: Fwd: Facture\r\nIn-Reply-To: <a@b>\r\nContent-Type: text/html\r\n",
            "<div>Regarde</div><div class=gmail_quote>Montant : 80.00</div>",
        );
        assert_eq!(m.text, "Regarde\nMontant : 80.00");
        assert_eq!(m.subject.as_deref(), Some("Fwd: Facture"));
    }

    #[test]
    fn une_reponse_entierement_citee_reste_lisible() {
        let m = mail("In-Reply-To: <a@b>\r\n", "> tout est ici\r\n");
        assert_eq!(m.text, "> tout est ici");
    }

    #[test]
    fn photos_et_fichiers_sans_les_logos() {
        let m = read(
            b"From: a@b.ch\r\nContent-Type: multipart/mixed; boundary=X\r\n\r\n\
--X\r\nContent-Type: multipart/related; boundary=Y\r\n\r\n\
--Y\r\nContent-Type: text/html\r\n\r\n<p>Voil=C3=A0</p>\r\n\
--Y\r\nContent-Type: image/png\r\nContent-ID: <logo>\r\nContent-Transfer-Encoding: base64\r\n\r\nAAAA\r\n\
--Y--\r\n\
--X\r\nContent-Type: application/pdf; name=\"../../contrat.pdf\"\r\nContent-Disposition: attachment\r\nContent-Transfer-Encoding: base64\r\n\r\nSGVsbG8=\r\n\
--X\r\nContent-Type: image/jpeg\r\nContent-Transfer-Encoding: base64\r\n\r\nAAAA\r\n--X--\r\n" as &[u8],
        )
        .unwrap();
        let files: Vec<_> = m
            .files
            .iter()
            .map(|f| (f.attachment.name.as_str(), f.attachment.kind, f.part))
            .collect();
        assert_eq!(
            files,
            [
                ("contrat.pdf", MediaKind::File, 2),
                ("Photo.jpg", MediaKind::Image, 3)
            ]
        );
        assert_eq!(m.files[0].attachment.size, 5);
    }

    #[test]
    fn contenu_d_une_piece_jointe() {
        let raw = b"From: a@b.ch\r\nContent-Type: multipart/mixed; boundary=X\r\n\r\n\
--X\r\n\r\ntexte\r\n--X\r\nContent-Type: application/pdf\r\nContent-Transfer-Encoding: base64\r\n\r\nSGVsbG8=\r\n--X--";
        assert_eq!(file(raw, 1).as_deref(), Some(b"Hello" as &[u8]));
        assert_eq!(file(raw, 9), None);
    }

    #[test]
    fn accents_emojis_et_caracteres_pieges() {
        let m = mail(
            "Subject: =?utf-8?q?R=C3=A9union?=\r\nContent-Type: text/plain; charset=iso-8859-1\r\nContent-Transfer-Encoding: quoted-printable\r\n",
            "D=E9j=E0 vu\r\n",
        );
        assert_eq!(
            (m.text.as_str(), m.subject.as_deref()),
            ("Déjà vu", Some("Réunion"))
        );
        let m = html("<p>👩‍💻 fac\u{202e}ture\u{200b}s</p>");
        assert_eq!(m.text, "👩‍💻 factures");
    }

    #[test]
    fn un_mail_hostile_ne_fait_rien_tomber() {
        let deep = "<div>".repeat(50_000) + "fin";
        let start = std::time::Instant::now();
        assert_eq!(html(&deep).text, "fin");
        assert!(start.elapsed().as_secs() < 2);
        assert!(read(b"").is_none_or(|m| m.text.is_empty()));
        let _ = read(&[0xff, 0x00, b':', 0x0d, 0x0a, 0x0d, 0x0a, 0xfe]);
    }
}
