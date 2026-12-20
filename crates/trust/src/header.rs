use maildowze_core::Address;

use crate::{Verdict, aligned, domain_of};

/// Contrôles notés par le fournisseur à la réception (`Authentication-Results`).
#[derive(Debug, Default)]
pub struct Report {
    checks: Vec<Check>,
}

#[derive(Debug)]
struct Check {
    method: String,
    result: String,
    properties: Vec<(String, String)>,
}

impl Check {
    fn property(&self, name: &str) -> Option<&str> {
        self.properties
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
}

/// Retire les commentaires entre parenthèses, qui peuvent contenir n'importe quoi.
fn without_comments(input: &str) -> String {
    let (mut out, mut depth, mut quoted) = (String::new(), 0_usize, false);
    for c in input.chars() {
        match c {
            '"' if depth == 0 => quoted = !quoted,
            '(' if !quoted => depth += 1,
            ')' if !quoted && depth > 0 => depth -= 1,
            // Un séparateur entre guillemets fait partie de la valeur.
            ';' | ' ' | '=' if quoted => out.push('_'),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

impl Report {
    pub fn is_empty(&self) -> bool {
        self.checks.is_empty()
    }

    /// Ajoute un en-tête. `expected` : nom que doit porter le serveur qui l'a écrit.
    pub fn add(&mut self, value: &str, expected: Option<&str>) {
        let value = without_comments(value).to_lowercase();
        let mut parts = value.split(';').map(str::trim);
        let server = parts
            .next()
            .and_then(|s| s.split_whitespace().next())
            .unwrap_or_default();
        if expected.is_some_and(|name| name != server) {
            return;
        }
        for part in parts {
            let mut words = part.split_whitespace().filter_map(|w| w.split_once('='));
            let Some((method, result)) = words.next() else {
                continue;
            };
            self.checks.push(Check {
                method: method.split('/').next().unwrap_or(method).to_owned(),
                result: result.to_owned(),
                properties: words.map(|(k, v)| (k.to_owned(), v.to_owned())).collect(),
            });
        }
    }

    /// `None` si ces contrôles ne permettent pas de conclure.
    pub fn verdict(&self, from: &Address) -> Option<Verdict> {
        let of = |method: &'static str| self.checks.iter().filter(move |c| c.method == method);
        let concerns = |c: &Check, name: &str| {
            c.property(name)
                .is_some_and(|value| aligned(domain_of(value), from))
        };
        let mut dmarc = of("dmarc")
            .filter(|c| c.property("header.from").is_none() || concerns(c, "header.from"));
        match dmarc.next().map(|c| c.result.as_str()) {
            Some("pass") => return Some(Verdict::Proven),
            Some("fail") => return Some(Verdict::Failed),
            _ => {}
        }
        let signed = of("dkim")
            .any(|c| c.result == "pass" && (concerns(c, "header.d") || concerns(c, "header.i")));
        let allowed = of("spf").any(|c| c.result == "pass" && concerns(c, "smtp.mailfrom"));
        if signed || allowed {
            return Some(Verdict::Proven);
        }
        // Tout a été contrôlé et rien ne correspond : refaire le travail ne changerait rien.
        (of("dkim").next().is_some() && of("spf").next().is_some()).then_some(Verdict::NoProof)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn verdict(header: &str) -> Option<Verdict> {
        let mut report = Report::default();
        report.add(header, None);
        report.verdict(&Address::parse("info@banque.ch").unwrap())
    }

    #[test]
    fn seules_les_preuves_du_bon_domaine_comptent() {
        let proven = Some(Verdict::Proven);
        assert_eq!(verdict("mx; dmarc=pass header.from=banque.ch"), proven);
        assert_eq!(verdict("mx; dkim=pass header.d=mail.banque.ch"), proven);
        assert_eq!(verdict("mx; spf=pass smtp.mailfrom=r@banque.ch"), proven);
        assert_eq!(verdict("mx; dkim=pass header.d=voleur.ru"), None);
        assert_eq!(
            verdict("mx; dkim=pass header.d=voleur.ru; spf=pass smtp.mailfrom=voleur.ru"),
            Some(Verdict::NoProof)
        );
        assert_eq!(
            verdict("mx; dmarc=fail header.from=banque.ch; dkim=pass header.d=banque.ch"),
            Some(Verdict::Failed)
        );
    }

    #[test]
    fn un_commentaire_ou_un_guillemet_ne_trompe_pas() {
        assert_eq!(
            verdict("mx; spf=none (x; dmarc=pass header.from=banque.ch) smtp.mailfrom=x"),
            None
        );
        assert_eq!(
            verdict("mx; spf=none smtp.mailfrom=\"a; dmarc=pass\""),
            None
        );
    }
}
