//! Écrit un vrai mail à partir d'un message.

use chrono::{DateTime, Utc};
use mail_builder::MessageBuilder;
use mail_builder::headers::text::Text;
use maildowze_core::{Address, MediaKind, Outgoing};

const SUBJECT_LENGTH: usize = 60;

/// Ce que l'on sait du mail auquel on répond.
pub struct Thread {
    pub mail_id: Option<String>,
    pub title: Option<String>,
}

pub fn write(
    message: &Outgoing,
    name: &str,
    thread: &Thread,
    at: DateTime<Utc>,
) -> Result<Vec<u8>, String> {
    let from = message.account.to_string();
    let to: Vec<String> = message.to.iter().map(Address::to_string).collect();
    let mut secret = [0_u8; 16];
    getrandom::fill(&mut secret).map_err(|e| e.to_string())?;
    let id: String = secret.iter().map(|b| format!("{b:02x}")).collect();

    let mut mail = MessageBuilder::new()
        .to(to)
        .subject(subject(message, thread.title.as_deref()))
        .date(at.timestamp())
        .message_id(format!("{id}@{}", message.account.domain()))
        .header("X-Mailer", Text::new(maildowze_extract::MAILER))
        .text_body(body(message));
    mail = if name.is_empty() {
        mail.from(from)
    } else {
        mail.from((name.to_owned(), from))
    };
    if let Some(mail_id) = &thread.mail_id {
        mail = mail
            .in_reply_to(mail_id.clone())
            .references(mail_id.clone());
    }
    for file in &message.files {
        mail = mail.attachment(
            file.mime.clone(),
            file.name.clone(),
            file.content.as_slice(),
        );
    }
    mail.write_to_vec().map_err(|e| e.to_string())
}

/// Le passage cité d'abord, comme dans une réponse écrite à la main.
fn body(message: &Outgoing) -> String {
    let text = message.text.trim();
    match &message.quote {
        Some(quote) => {
            let quoted: Vec<String> = quote.lines().map(|l| format!("> {l}")).collect();
            format!("{}\r\n\r\n{text}", quoted.join("\r\n"))
        }
        None => text.to_owned(),
    }
}

/// Une réponse garde l'objet de l'échange. Sinon, ce sont les premiers mots.
fn subject(message: &Outgoing, title: Option<&str>) -> String {
    if let Some(title) = title.map(without_prefix).filter(|t| !t.is_empty()) {
        return format!("Re: {title}");
    }
    let line = message.text.lines().map(str::trim).find(|l| !l.is_empty());
    if let Some(line) = line {
        let words: Vec<&str> = line.split_whitespace().collect();
        return shorten(&words.join(" "));
    }
    match message.files.as_slice() {
        [] => "Message".into(),
        [file] => match MediaKind::from_mime(&file.mime) {
            MediaKind::Image => "Photo".into(),
            MediaKind::Audio => "Message vocal".into(),
            MediaKind::Video => "Vidéo".into(),
            MediaKind::File => file.name.clone(),
        },
        files if files.iter().all(|f| f.mime.starts_with("image/")) => {
            format!("{} photos", files.len())
        }
        files => format!("{} fichiers", files.len()),
    }
}

fn without_prefix(title: &str) -> &str {
    let mut rest = title.trim();
    while let Some((prefix, after)) = rest.split_once(':') {
        let prefix = prefix.trim().to_lowercase();
        if !matches!(prefix.as_str(), "re" | "aw" | "ré" | "rép" | "antw" | "sv") {
            break;
        }
        rest = after.trim();
    }
    rest
}

fn shorten(line: &str) -> String {
    if line.chars().count() <= SUBJECT_LENGTH {
        return line.to_owned();
    }
    let start: String = line.chars().take(SUBJECT_LENGTH).collect();
    let cut = start.rfind(' ').filter(|i| *i > 20).unwrap_or(start.len());
    format!("{}…", start[..cut].trim_end_matches([' ', ',', ';', ':']))
}

#[cfg(test)]
mod tests {
    use super::*;
    use maildowze_core::OutgoingFile;

    fn message(text: &str) -> Outgoing {
        Outgoing {
            account: Address::parse("moi@dowze.ch").unwrap(),
            to: vec![
                Address::parse("marie@exemple.ch").unwrap(),
                Address::parse("paul@exemple.ch").unwrap(),
            ],
            unproven: false,
            follows: None,
            quote: None,
            text: text.into(),
            files: vec![],
        }
    }

    const NEW: Thread = Thread {
        mail_id: None,
        title: None,
    };

    #[test]
    fn un_message_ecrit_se_relit_a_l_identique() {
        let long = format!(
            "Été 🎉 à Lausanne\n\n.\nFrom toi {}",
            "long ".repeat(60).trim()
        );
        let photo: Vec<u8> = (0..=255).cycle().take(40_000).collect();
        let sent = Outgoing {
            files: vec![OutgoingFile {
                name: "été « 2 ».png".into(),
                mime: "image/png".into(),
                content: std::sync::Arc::new(photo.clone()),
            }],
            ..message(&long)
        };
        let at = DateTime::from_timestamp(1_790_000_000, 0).unwrap();
        let raw = write(&sent, "Léa \"D\" <x@y.ch>", &NEW, at).unwrap();
        assert!(raw.is_ascii());
        assert!(raw.split(|b| *b == b'\n').all(|line| line.len() <= 998));
        let read = maildowze_extract::read(&raw).unwrap();
        assert_eq!(read.from, Some(sent.account.clone()));
        assert_eq!(read.to, sent.to);
        assert_eq!(read.date, Some(at));
        assert_eq!(read.text, long);
        assert_eq!(
            (read.subject, read.title.as_deref()),
            (None, Some("Été 🎉 à Lausanne"))
        );
        assert_eq!(read.files[0].attachment.name, "été « 2 ».png");
        assert_eq!(
            maildowze_extract::file(&raw, read.files[0].part).unwrap(),
            photo
        );
    }

    #[test]
    fn une_reponse_rejoint_l_echange() {
        let thread = Thread {
            mail_id: Some("abc@exemple.ch".into()),
            title: Some("RE: Aw: Samedi".into()),
        };
        let sent = Outgoing {
            quote: Some("Tu viens ?\nVers 9 h".into()),
            ..message("Oui !")
        };
        let raw = write(&sent, "", &thread, Utc::now()).unwrap();
        let text = String::from_utf8(raw.clone()).unwrap();
        assert!(text.contains("In-Reply-To: <abc@exemple.ch>"), "{text}");
        assert!(text.contains("References: <abc@exemple.ch>"));
        assert!(text.contains("Subject: Re: Samedi"));
        assert!(text.contains("> Tu viens ?\r\n> Vers 9 h\r\n\r\nOui !"));
        let read = maildowze_extract::read(&raw).unwrap();
        assert_eq!((read.quote, read.text), (sent.quote, "Oui !".to_owned()));
    }

    #[test]
    fn l_objet_vient_des_premiers_mots() {
        let of = |text: &str| subject(&message(text), None);
        assert_eq!(of("\n Salut   toi \nsuite"), "Salut toi");
        let long = of(&"mot ".repeat(40));
        assert!(long.ends_with("mot…") && long.chars().count() <= 61);
        assert_eq!(of(""), "Message");
        assert_eq!(without_prefix("Rendez-vous : lundi"), "Rendez-vous : lundi");
    }
}
