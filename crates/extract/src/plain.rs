use crate::links::{self, Found, Place};
use crate::{Block, tidy};

/// Dernière ligne d'une annonce de citation : « Le 3 mai, Marie a écrit : ».
fn announces_quote(line: &str) -> bool {
    let line = line.trim().to_lowercase();
    line.ends_with(':')
        && ["écrit", "wrote", "schrieb", "scritto", "escribió"]
            .iter()
            .any(|word| line.contains(word))
}

fn is_separator(line: &str) -> bool {
    let words = line.trim().trim_matches(['-', '_', ' ']).to_lowercase();
    line.trim_start().starts_with("--")
        && [
            "original message",
            "message d'origine",
            "message original",
            "ursprüngliche nachricht",
        ]
        .contains(&words.as_str())
}

/// Nombre de lignes à garder avant l'échange précédent, recopié en fin de réponse.
fn before_quote(lines: &[&str]) -> usize {
    if let Some(index) = lines.iter().position(|l| is_separator(l)) {
        return index;
    }
    let is_filler = |l: &&&str| l.trim().is_empty() || l.trim_start().starts_with('>');
    let quoted = lines.iter().rev().take_while(is_filler).count();
    let mut end = lines.len() - quoted;
    if !lines[end..].iter().any(|l| l.trim_start().starts_with('>')) {
        return lines.len();
    }
    if end > 0 && announces_quote(lines[end - 1]) {
        end -= 1;
        // L'annonce peut être coupée en deux lignes.
        if end > 0
            && ["le ", "on ", "am "]
                .iter()
                .any(|s| lines[end - 1].to_lowercase().starts_with(s))
        {
            end -= 1;
        }
    }
    end
}

pub fn read(input: &str, is_reply: bool, flowed: bool) -> Block {
    let mut clean = tidy::visible(&input.replace("\r\n", "\n").replace('\u{a0}', " "));
    if flowed {
        clean = clean.replace(" \n", " ");
    }
    let lines: Vec<&str> = clean.lines().collect();
    let kept = if is_reply {
        before_quote(&lines)
    } else {
        lines.len()
    };
    let mut text = tidy::join(lines[..kept].iter().copied());
    if text.is_empty() {
        text = tidy::join(lines.iter().copied());
    }
    let links = in_text(&text);
    (text, links)
}

/// Adresses web écrites en toutes lettres.
pub fn in_text(text: &str) -> Vec<Found> {
    text.split(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '[' | ']'))
        .filter_map(|word| {
            let start = word.find("https://").or_else(|| word.find("http://"))?;
            let word = word[start..].trim_end_matches(['.', ',', ';', ':', '!', '?', ')', '\'']);
            links::web(word).map(|url| links::found("", url, Place::Text))
        })
        .collect()
}
