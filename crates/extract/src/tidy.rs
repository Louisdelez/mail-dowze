//! Nettoyage du texte : ni caractères invisibles, ni blancs inutiles.

use maildowze_core::Link;

/// Caractères qui ne se voient pas mais changent l'affichage ou trompent le lecteur.
fn is_invisible(c: char) -> bool {
    matches!(c,
        '\u{00ad}' | '\u{034f}' | '\u{061c}' | '\u{180e}' | '\u{200b}' | '\u{200c}'
        | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}'
        | '\u{feff}' | '\u{e000}'..='\u{f8ff}')
        || (c.is_control() && c != '\n' && c != '\t')
}

/// Retire les caractères invisibles. Les emojis composés gardent leur liaison.
pub fn visible(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for c in input.chars() {
        if is_invisible(c)
            || (c == '\u{200d}'
                && out
                    .chars()
                    .last()
                    .is_none_or(|p| p.is_ascii() || p.is_whitespace()))
        {
            continue;
        }
        out.push(c);
    }
    out
}

/// Retire ce qui est déjà visible ailleurs : le titre répété et les rangées de liens.
pub fn without_echo(text: &str, subject: Option<&str>, links: &[Link]) -> String {
    let is_title = |line: &str| subject.is_some_and(|s| line.trim().eq_ignore_ascii_case(s.trim()));
    let mut labels: Vec<&str> = links.iter().map(|l| l.label.as_str()).collect();
    labels.sort_by_key(|label| std::cmp::Reverse(label.len()));
    let is_menu = |line: &str| {
        if line.trim().is_empty() || line.len() > 600 {
            return false;
        }
        let mut rest = line.to_owned();
        let mut count = 0;
        for label in labels.iter().filter(|l| !l.is_empty()) {
            if rest.contains(label) {
                rest = rest.replacen(label, " ", 1);
                count += 1;
            }
        }
        count > 1 && !rest.contains(char::is_alphanumeric)
    };
    let mut lines = text.lines();
    if lines.clone().count() > 1 && text.lines().next().is_some_and(is_title) {
        lines.next();
    }
    join(lines.filter(|line| !is_menu(line)))
}

/// Une seule ligne, sans blancs répétés.
pub fn line(input: &str) -> String {
    visible(input)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Lignes nettoyées, séparées par une ligne vide au plus.
pub fn join<'a>(lines: impl Iterator<Item = &'a str>) -> String {
    let mut out = String::new();
    let mut gap = false;
    for line in lines {
        if line.trim().is_empty() {
            gap = !out.is_empty();
            continue;
        }
        if !out.is_empty() {
            out.push_str(if gap { "\n\n" } else { "\n" });
        }
        out.push_str(line.trim_end());
        gap = false;
    }
    out
}

/// Nom de fichier sans chemin : un mail ne choisit pas où l'on enregistre.
pub fn file_name(input: &str) -> String {
    let name = line(input);
    name.rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .trim_start_matches('.')
        .chars()
        .filter(|c| !matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        .take(150)
        .collect::<String>()
        .trim()
        .to_owned()
}
