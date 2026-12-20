use ego_tree::iter::Edge;
use scraper::node::Element;
use scraper::{CaseSensitivity, Html, Node};

use crate::links::{self, Found, Place};
use crate::{Block, plain, tidy};

/// Repères posés autour des liens pendant la lecture. `tidy` les retire de tout texte reçu.
const OPEN: char = '\u{e000}';
const CLOSE: char = '\u{e001}';

/// Un bouton est court. Au-delà, c'est un article entier rendu cliquable : son texte reste.
const BUTTON_LIMIT: usize = 60;

fn is_hidden(element: &Element) -> bool {
    if matches!(
        element.name(),
        "head"
            | "style"
            | "script"
            | "title"
            | "template"
            | "noscript"
            | "svg"
            | "object"
            | "select"
            | "textarea"
    ) || element.attr("hidden").is_some()
    {
        return true;
    }
    element.attr("style").is_some_and(|style| {
        let style: String = style
            .to_lowercase()
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        style.split(';').any(|rule| {
            matches!(
                rule.trim_end_matches("!important"),
                "display:none"
                    | "visibility:hidden"
                    | "max-height:0"
                    | "max-height:0px"
                    | "opacity:0"
            )
        })
    })
}

/// Échange précédent recopié par l'application de l'expéditeur.
fn is_quote(element: &Element) -> bool {
    let has_class = |name| element.has_class(name, CaseSensitivity::CaseSensitive);
    [
        "gmail_quote",
        "protonmail_quote",
        "yahoo_quoted",
        "moz-cite-prefix",
    ]
    .into_iter()
    .any(has_class)
        || (element.name() == "blockquote" && element.attr("type") == Some("cite"))
}

/// Outlook ne fait qu'annoncer la citation : tout ce qui suit en fait partie.
fn starts_quote(element: &Element) -> bool {
    matches!(element.attr("id"), Some("appendonsend" | "divRplyFwdMsg"))
}

#[derive(Default)]
struct Writer {
    out: String,
    links: Vec<(String, url::Url)>,
}

impl Writer {
    /// Dernier caractère visible écrit.
    fn last(&self) -> Option<char> {
        self.out.chars().rev().find(|c| !matches!(*c, OPEN | CLOSE))
    }

    fn text(&mut self, input: &str, keep_lines: bool) {
        for c in tidy::visible(input).chars() {
            if keep_lines && c == '\n' {
                self.out.push('\n');
            } else if c.is_whitespace() {
                self.space();
            } else {
                self.out.push(c);
            }
        }
    }

    fn space(&mut self) {
        if self.last().is_some_and(|c| !c.is_whitespace()) {
            self.out.push(' ');
        }
    }

    fn new_line(&mut self) {
        if self.last().is_some_and(|c| c != '\n') {
            self.out.push('\n');
        }
    }

    fn new_paragraph(&mut self) {
        self.new_line();
        if !self.out.is_empty() && !self.out.ends_with("\n\n") {
            self.out.push('\n');
        }
    }

    fn boundary(&mut self, name: &str) {
        match name {
            "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "ul" | "ol" | "blockquote" | "pre"
            | "hr" => self.new_paragraph(),
            "div" | "tr" | "table" | "li" | "section" | "article" | "header" | "footer"
            | "main" | "address" | "center" | "dt" | "dd" | "dl" | "form" | "figure" | "body" => {
                self.new_line()
            }
            "td" | "th" => self.space(),
            _ => {}
        }
    }
}

/// Éléments sans contenu, ou refermés d'eux-mêmes par le suivant.
const NEVER_NESTED: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track",
    "wbr", "p", "li", "td", "th", "tr", "dt", "dd", "option", "tbody", "thead", "tfoot", "html",
    "head", "body",
];

/// Aucun vrai mail n'atteint cette profondeur. Au-delà, l'analyse deviendrait interminable.
const DEPTH_LIMIT: usize = 2_000;

/// Découpe grossièrement les balises : nom et sens (ouvrante ou non).
fn tags(input: &str) -> impl Iterator<Item = (&str, bool)> {
    input.split('<').skip(1).filter_map(|rest| {
        let (rest, opens) = rest.strip_prefix('/').map_or((rest, true), |r| (r, false));
        let end = rest
            .find(|c: char| !c.is_ascii_alphanumeric())
            .unwrap_or(rest.len());
        (end > 0).then(|| (&rest[..end], opens))
    })
}

fn is_too_deep(input: &str) -> bool {
    let mut depth = 0_usize;
    tags(input).any(|(name, opens)| {
        if NEVER_NESTED.iter().any(|n| n.eq_ignore_ascii_case(name)) {
            return false;
        }
        depth = if opens {
            depth + 1
        } else {
            depth.saturating_sub(1)
        };
        depth > DEPTH_LIMIT
    })
}

/// Texte d'un mail trop tordu pour être analysé : tout ce qui est hors des balises.
fn strip(input: &str) -> String {
    let mut text = String::new();
    let mut inside = false;
    for c in tidy::visible(input).chars() {
        match c {
            '<' => inside = true,
            '>' if inside => {
                inside = false;
                text.push(' ');
            }
            _ if !inside => text.push(c),
            _ => {}
        }
    }
    tidy::line(&text)
}

pub fn read(input: &str, is_reply: bool) -> Block {
    if is_too_deep(input) {
        let text = strip(input);
        let links = plain::in_text(&text);
        return (text, links);
    }
    let document = Html::parse_document(input);
    let block = convert(&document, is_reply);
    // Une réponse qui ne contient que la citation reste affichée en entier.
    if block.0.is_empty() && is_reply {
        return convert(&document, false);
    }
    block
}

fn convert(document: &Html, skip_quotes: bool) -> Block {
    let mut w = Writer::default();
    let mut skipped = None;
    let mut preformatted = 0_usize;
    let mut anchor: Option<(usize, url::Url)> = None;

    // Parcours sans appel récursif : un mail piégé peut imbriquer des milliers d'éléments.
    for edge in document.tree.root().traverse() {
        match edge {
            Edge::Open(node) if skipped.is_none() => match node.value() {
                Node::Text(text) => w.text(text, preformatted > 0),
                Node::Element(element) => {
                    if skip_quotes && starts_quote(element) {
                        break;
                    }
                    if is_hidden(element) || (skip_quotes && is_quote(element)) {
                        skipped = Some(node.id());
                        continue;
                    }
                    w.boundary(element.name());
                    match element.name() {
                        "br" => w.out.push('\n'),
                        "li" => w.out.push_str("• "),
                        "pre" => preformatted += 1,
                        "a" if anchor.is_none() => {
                            anchor = element
                                .attr("href")
                                .and_then(links::web)
                                .map(|url| (w.out.len(), url));
                            if anchor.is_some() {
                                w.out.push(OPEN);
                            }
                        }
                        // Le texte d'un bouton dessiné n'existe que dans sa description.
                        "img" if anchor.is_some() => {
                            if let Some(alt) = element.attr("alt") {
                                w.space();
                                w.text(alt, false);
                            }
                        }
                        _ => {}
                    }
                }
                _ => {}
            },
            Edge::Close(node) if skipped.is_some() => {
                if skipped == Some(node.id()) {
                    skipped = None;
                }
            }
            Edge::Close(node) => {
                if let Node::Element(element) = node.value() {
                    match element.name() {
                        "pre" => preformatted = preformatted.saturating_sub(1),
                        "a" => {
                            if let Some((start, url)) = anchor.take() {
                                let label = w.out[start + OPEN.len_utf8()..].to_owned();
                                w.out.push(CLOSE);
                                w.links.push((label, url));
                            }
                        }
                        _ => {}
                    }
                    w.boundary(element.name());
                }
            }
            Edge::Open(_) => {}
        }
    }
    finish(w)
}

/// Sépare les boutons du texte : une ligne faite seulement de liens devient des boutons.
fn finish(w: Writer) -> Block {
    // Un lien peut entourer plusieurs lignes : ses repères sont ramenés autour de chacune.
    let mut lines: Vec<(String, Vec<usize>, bool)> = Vec::new();
    let (mut next, mut inside) = (0, false);
    for raw in w.out.split('\n') {
        let (mut line, mut ids, mut outside) = (String::new(), Vec::new(), false);
        if inside {
            ids.push(next - 1);
        }
        for c in raw.chars() {
            match c {
                OPEN => {
                    ids.push(next);
                    next += 1;
                    inside = true;
                }
                CLOSE => inside = false,
                _ => {
                    outside |= !inside && c.is_alphanumeric();
                    line.push(c);
                }
            }
        }
        lines.push((line.trim().to_owned(), ids, outside));
    }

    let mut is_button = vec![true; w.links.len()];
    let mut kept = Vec::new();
    for (line, ids, outside) in &lines {
        if ids.is_empty() || *outside || line.chars().count() > BUTTON_LIMIT {
            for id in ids {
                if let Some(button) = is_button.get_mut(*id) {
                    *button = false;
                }
            }
            kept.push(line.as_str());
        }
    }
    let text = tidy::join(kept.into_iter().filter(|l| *l != "•"));
    let mut found: Vec<Found> = w
        .links
        .into_iter()
        .zip(is_button)
        .filter(|((label, _), _)| !tidy::line(label).is_empty())
        .map(|((label, url), button)| {
            links::found(
                &label,
                url,
                if button { Place::Button } else { Place::Text },
            )
        })
        .collect();
    found.extend(plain::in_text(&text));
    (text, found)
}
