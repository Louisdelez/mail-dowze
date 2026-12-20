use chrono::{DateTime, Datelike, Local, NaiveDate, TimeZone, Utc};
use maildowze_core::{Attachment, Direction, MediaKind, Message};

const WEEKDAYS: [&str; 7] = [
    "Lundi", "Mardi", "Mercredi", "Jeudi", "Vendredi", "Samedi", "Dimanche",
];
const MONTHS: [&str; 12] = [
    "janvier",
    "février",
    "mars",
    "avril",
    "mai",
    "juin",
    "juillet",
    "août",
    "septembre",
    "octobre",
    "novembre",
    "décembre",
];

pub fn local_day(at: DateTime<Utc>) -> NaiveDate {
    at.with_timezone(&Local).date_naive()
}

pub fn clock(at: DateTime<Utc>) -> String {
    Local
        .from_utc_datetime(&at.naive_utc())
        .format("%H:%M")
        .to_string()
}

fn relative_day(day: NaiveDate, today: NaiveDate) -> Option<&'static str> {
    match (today - day).num_days() {
        0 => Some("Aujourd'hui"),
        1 => Some("Hier"),
        2..=6 => Some(WEEKDAYS[day.weekday().num_days_from_monday() as usize]),
        _ => None,
    }
}

/// Séparateur de jour dans une conversation.
pub fn day_label(day: NaiveDate, today: NaiveDate) -> String {
    relative_day(day, today).map_or_else(
        || {
            let number = if day.day() == 1 {
                "1er".to_owned()
            } else {
                day.day().to_string()
            };
            format!("{number} {} {}", MONTHS[day.month0() as usize], day.year())
        },
        str::to_owned,
    )
}

/// Heure courte de la liste : l'heure aujourd'hui, sinon le jour.
pub fn list_time(at: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let (day, today) = (local_day(at), local_day(now));
    if day == today {
        return clock(at);
    }
    relative_day(day, today).map_or_else(|| day.format("%d.%m.%y").to_string(), str::to_owned)
}

pub fn size(bytes: u64) -> String {
    match bytes {
        0..1_000 => format!("{bytes} o"),
        1_000..1_000_000 => format!("{} Ko", bytes.div_ceil(1_000)),
        _ => format!("{:.1} Mo", bytes as f64 / 1_000_000.0).replace('.', ","),
    }
}

/// « 12 480 », avec une espace insécable.
pub fn number(value: usize) -> String {
    let digits = value.to_string();
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push('\u{202f}');
        }
        text.push(digit);
    }
    text
}

/// Début d'un très long texte, ou `None` s'il peut s'afficher en entier.
pub fn shorten(text: &str) -> Option<&str> {
    const CHARACTERS: usize = 900;
    const LINES: usize = 18;
    let by_length = text
        .char_indices()
        .nth(CHARACTERS)
        .map_or(text.len(), |(i, _)| i);
    let by_lines = text
        .match_indices('\n')
        .nth(LINES - 1)
        .map_or(text.len(), |(i, _)| i);
    let end = by_length.min(by_lines);
    // Inutile de cacher seulement quelques mots.
    if text.len() <= end + end / 3 {
        return None;
    }
    let start = &text[..end];
    let cut = if text[end..].starts_with(char::is_whitespace) {
        end
    } else {
        start
            .rfind(char::is_whitespace)
            .filter(|i| *i > end / 2)
            .unwrap_or(end)
    };
    Some(start[..cut].trim_end())
}

pub fn kind_name(attachment: &Attachment) -> &str {
    match attachment.kind {
        MediaKind::Image => "Photo",
        MediaKind::Audio => "Message vocal",
        MediaKind::Video => "Vidéo",
        MediaKind::File => &attachment.name,
    }
}

/// Ligne d'aperçu sous le nom. `author` : qui a écrit, dans un groupe.
pub fn preview(message: &Message, author: Option<&str>) -> String {
    let body = message
        .subject
        .as_deref()
        .or_else(|| message.text.lines().find(|l| !l.trim().is_empty()))
        .map(str::to_owned)
        .or_else(|| message.attachments.first().map(|a| kind_name(a).to_owned()))
        .unwrap_or_default();
    match message.direction {
        Direction::Outgoing => format!("Toi : {body}"),
        Direction::Incoming => match author {
            Some(author) => format!("{author} : {body}"),
            None => body,
        },
    }
}

/// « Gmail », « Gmail et Proton », « Gmail, Proton et exemple.ch ».
pub fn join(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [start @ .., last] => format!("{} et {last}", start.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    #[test]
    fn jours_lisibles() {
        let today = day(2026, 12, 20);
        assert_eq!(day_label(today, today), "Aujourd'hui");
        assert_eq!(day_label(day(2026, 12, 19), today), "Hier");
        assert_eq!(day_label(day(2026, 12, 16), today), "Mercredi");
        assert_eq!(day_label(day(2026, 12, 13), today), "13 décembre 2026");
        assert_eq!(day_label(day(2026, 8, 1), today), "1er août 2026");
    }

    #[test]
    fn nombres_lisibles() {
        assert_eq!(number(7), "7");
        assert_eq!(number(1_234_567), "1\u{202f}234\u{202f}567");
    }

    #[test]
    fn un_long_texte_se_replie_sans_couper_un_mot() {
        assert_eq!(shorten("court"), None);
        assert_eq!(shorten(&"é".repeat(1000)), None);
        let long = "été ".repeat(600);
        let start = shorten(&long).unwrap();
        assert!(start.ends_with("été") && start.chars().count() <= 900);
        let lines = "a\n".repeat(60);
        assert_eq!(shorten(&lines).unwrap().lines().count(), 18);
    }

    #[test]
    fn tailles_lisibles() {
        assert_eq!(size(12), "12 o");
        assert_eq!(size(348_000), "348 Ko");
        assert_eq!(size(2_480_000), "2,5 Mo");
    }

    #[test]
    fn liste_en_francais() {
        let s = |v: &[&str]| v.iter().map(|x| (*x).to_owned()).collect::<Vec<_>>();
        assert_eq!(join(&s(&["Gmail"])), "Gmail");
        assert_eq!(
            join(&s(&["Gmail", "Proton", "exemple.ch"])),
            "Gmail, Proton et exemple.ch"
        );
    }
}
