//! Choix des dossiers à lire : tout, sauf la corbeille et les brouillons.

use async_imap::types::NameAttribute;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    Inbox,
    /// Dossier qui contient déjà tous les autres (Gmail).
    All,
    Sent,
    Archive,
    Other,
    Junk,
    Trash,
    Drafts,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    pub name: String,
    pub role: Role,
}

/// Rôle d'un dossier que le serveur n'annonce pas. Les noms accentués arrivent codés
/// (`&AMk-l&AOk-ments envoy&AOk-s`), d'où les mots partiels.
fn guess(name: &str, delimiter: Option<&str>) -> Role {
    let name = name.to_lowercase();
    if name == "inbox" {
        return Role::Inbox;
    }
    let leaf = delimiter
        .and_then(|d| name.rsplit(d).next())
        .unwrap_or(&name);
    let is = |words: &[&str]| {
        words
            .iter()
            .any(|w| leaf.starts_with(w) || leaf.contains(&format!(" {w}")))
    };
    if is(&[
        "trash",
        "deleted",
        "corbeille",
        "papierkorb",
        "cestino",
        "supprim",
    ]) {
        Role::Trash
    } else if is(&["draft", "brouillon", "entw&apw-rfe", "bozze"]) {
        Role::Drafts
    } else if is(&["junk", "spam", "pourriel", "ind&aok-sirable"]) {
        Role::Junk
    } else if leaf.starts_with("archiv") {
        Role::Archive
    } else if is(&["sent", "envoy", "gesendet", "inviat"]) {
        Role::Sent
    } else {
        Role::Other
    }
}

pub fn describe(
    name: &str,
    delimiter: Option<&str>,
    attributes: &[NameAttribute<'_>],
) -> Option<Folder> {
    let mut role = guess(name, delimiter);
    for attribute in attributes {
        match attribute {
            NameAttribute::NoSelect => return None,
            NameAttribute::All => role = Role::All,
            NameAttribute::Archive => role = Role::Archive,
            NameAttribute::Drafts => role = Role::Drafts,
            NameAttribute::Junk => role = Role::Junk,
            NameAttribute::Sent => role = Role::Sent,
            NameAttribute::Trash => role = Role::Trash,
            // Vue de messages rangés ailleurs.
            NameAttribute::Flagged => return None,
            NameAttribute::Extension(e) if e.eq_ignore_ascii_case("\\Important") => return None,
            _ => {}
        }
    }
    Some(Folder {
        name: name.to_owned(),
        role,
    })
}

/// Nom d'un dossier qui tient ce rôle, ou celui à créer : certains serveurs rangent tout sous
/// « INBOX. ».
pub fn named(folders: &[Folder], role: Role, usual: &str) -> (String, bool) {
    if let Some(folder) = folders.iter().find(|f| f.role == role) {
        return (folder.name.clone(), true);
    }
    let mut others = folders.iter().filter(|f| f.role != Role::Inbox).peekable();
    let is_nested = others.peek().is_some() && others.all(|f| f.name.starts_with("INBOX."));
    let prefix = if is_nested { "INBOX." } else { "" };
    (format!("{prefix}{usual}"), false)
}

/// Dossiers à synchroniser, la boîte de réception en premier et les spams en dernier.
pub fn choose(mut folders: Vec<Folder>) -> Vec<Folder> {
    let has_all = folders.iter().any(|f| f.role == Role::All);
    folders.retain(|f| match f.role {
        Role::Trash | Role::Drafts => false,
        Role::All | Role::Junk => true,
        _ => !has_all,
    });
    folders.sort_by_key(|f| f.role);
    folders
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[(&str, &[NameAttribute<'static>])]) -> Vec<String> {
        choose(
            list.iter()
                .filter_map(|(name, attributes)| describe(name, Some("/"), attributes))
                .collect(),
        )
        .into_iter()
        .map(|f| f.name)
        .collect()
    }

    #[test]
    fn gmail_se_lit_dans_tous_les_messages_et_les_spams() {
        let list: &[(&str, &[NameAttribute<'static>])] = &[
            ("INBOX", &[]),
            ("Travail", &[]),
            ("[Gmail]", &[NameAttribute::NoSelect]),
            ("[Gmail]/Spam", &[NameAttribute::Junk]),
            ("[Gmail]/Corbeille", &[NameAttribute::Trash]),
            ("[Gmail]/Suivis", &[NameAttribute::Flagged]),
            ("[Gmail]/Tous les messages", &[NameAttribute::All]),
        ];
        assert_eq!(names(list), ["[Gmail]/Tous les messages", "[Gmail]/Spam"]);
    }

    #[test]
    fn un_serveur_muet_est_compris_par_les_noms() {
        let list: &[(&str, &[NameAttribute<'static>])] = &[
            ("Courrier ind&AOk-sirable", &[]),
            ("&AMk-l&AOk-ments supprim&AOk-s", &[]),
            ("&AMk-l&AOk-ments envoy&AOk-s", &[]),
            ("INBOX/Brouillons", &[]),
            ("Absent", &[]),
            ("INBOX", &[]),
        ];
        assert_eq!(
            names(list),
            [
                "INBOX",
                "&AMk-l&AOk-ments envoy&AOk-s",
                "Absent",
                "Courrier ind&AOk-sirable"
            ]
        );
    }
}
