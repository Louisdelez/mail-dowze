use std::collections::HashSet;

use maildowze_core::Link;
use url::Url;

use crate::tidy;

/// Importance d'un lien dans le mail.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Place {
    /// Seul sur sa ligne : un bouton.
    Button,
    Text,
    Footer,
}

#[derive(Clone, Debug)]
pub struct Found {
    pub place: Place,
    pub label: String,
    pub url: Url,
}

/// Mots des liens de pied de page, jamais utiles en premier.
const FOOTER: &[&str] = &[
    "abonn",
    "désinscri",
    "unsubscribe",
    "abmelden",
    "confidentialité",
    "privacy",
    "datenschutz",
    "navigateur",
    "browser",
    "préférences",
    "preferences",
    "conditions",
    "terms",
    "mentions légales",
    "cookies",
    "cgv",
    "cgu",
];

/// Adresse web d'un lien. Les autres sortes (`javascript:`, `mailto:`…) ne sont pas proposées.
pub fn web(href: &str) -> Option<Url> {
    Url::parse(href.trim())
        .ok()
        .filter(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some())
}

pub fn found(label: &str, url: Url, place: Place) -> Found {
    let label = tidy::line(label);
    let lower = label.to_lowercase();
    let place = if FOOTER.iter().any(|word| lower.contains(word)) {
        Place::Footer
    } else {
        place
    };
    Found { place, label, url }
}

/// Liens uniques, les plus utiles en premier.
pub fn arrange(mut links: Vec<Found>) -> Vec<Link> {
    links.sort_by_key(|l| l.place);
    let mut seen = HashSet::new();
    links
        .into_iter()
        .filter(|l| seen.insert(l.url.clone()))
        .map(|l| {
            let domain = l.url.host_str().unwrap_or_default();
            let domain = domain.strip_prefix("www.").unwrap_or(domain).to_owned();
            let is_address = l.label.is_empty() || web(&l.label).is_some();
            Link {
                label: if is_address {
                    "Ouvrir le lien".into()
                } else {
                    l.label
                },
                domain,
                url: Some(l.url.into()),
            }
        })
        .collect()
}
