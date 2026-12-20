use dioxus::prelude::*;
use maildowze_core::{Address, ConversationKey, ConversationView, Kind};

use crate::chrome::DragArea;
use crate::icons::{Avatar, BACK, CLOSE, Icon, PEOPLE, PLUS};
use crate::state::{Pane, State};

const SUGGESTIONS: usize = 8;

/// Destinataire proposé : un contact, ou l'adresse écrite.
#[derive(Clone, PartialEq)]
enum Recipient {
    Contact(Box<ConversationView>),
    New(Address),
}

fn suggest(contacts: &[ConversationView], query: &str) -> Vec<Recipient> {
    let query = query.trim().to_lowercase();
    let mut found: Vec<Recipient> = Vec::new();
    if let Ok(address) = Address::parse(&query) {
        let canonical = address.canonical();
        let is_contact =
            |view: &ConversationView| view.addresses.iter().any(|a| a.canonical() == canonical);
        if !contacts.iter().any(is_contact) {
            found.push(Recipient::New(address));
        }
    }
    found.extend(
        contacts
            .iter()
            .filter(|view| {
                view.title.to_lowercase().contains(&query)
                    || view
                        .addresses
                        .iter()
                        .any(|a| a.to_string().contains(&query))
            })
            .take(SUGGESTIONS)
            .map(|view| Recipient::Contact(Box::new(view.clone()))),
    );
    found
}

/// Conversation vide avec le champ « À », comme dans Messages.
#[component]
pub fn NewMessage() -> Element {
    let mut state = use_context::<State>();
    let mut query = use_signal(String::new);
    let mut active = use_signal(|| 0_usize);
    // Groupe en préparation : nom affiché et adresse de chaque participant.
    let mut group = use_signal(|| None::<Vec<(String, Address)>>);
    // Change à chaque ajout pour repartir d'un champ vide.
    let mut added = use_signal(|| 0_u32);
    let contacts = use_memo(move || state.inbox.read().contacts());
    let found = use_memo(move || {
        let mut found = suggest(&contacts.read(), &query.read());
        if let Some(members) = &*group.read() {
            let is_member =
                |a: &Address| members.iter().any(|(_, m)| m.canonical() == a.canonical());
            found.retain(|recipient| match recipient {
                Recipient::Contact(view) => {
                    view.kind != Kind::Group && !view.recipients.iter().any(is_member)
                }
                Recipient::New(address) => !is_member(address),
            });
        }
        found
    });

    let mut choose = move |recipient: Recipient| {
        if let Some(members) = &mut *group.write() {
            members.extend(match recipient {
                Recipient::Contact(view) => view
                    .recipients
                    .first()
                    .map(|a| (view.title.clone(), a.clone())),
                Recipient::New(address) => Some((address.short_name(), address)),
            });
            query.set(String::new());
            active.set(0);
            added += 1;
            return;
        }
        match recipient {
            Recipient::Contact(view) => state.open(view.key),
            Recipient::New(address) => {
                let key = state.inbox.write().start(&address);
                state.open(key);
            }
        }
    };
    let mut start_group = move || {
        let members: Vec<Address> = group
            .peek()
            .iter()
            .flatten()
            .map(|(_, address)| address.clone())
            .collect();
        if !members.is_empty() {
            let key = state.inbox.write().start_group(&members);
            state.open(key);
        }
    };
    let unfinished = !query.read().trim().is_empty() && found.read().is_empty();

    rsx! {
        main { class: "thread",
            header { class: "to-line",
                DragArea {}
                button {
                    class: "icon-button back",
                    "aria-label": "Annuler",
                    onclick: move |_| state.pane.set(Pane::Thread),
                    Icon { path: BACK }
                }
                label { class: "to-field",
                    span { "À :" }
                    for (index , (name , address)) in group.read().iter().flatten().cloned().enumerate() {
                        button {
                            key: "{address}",
                            class: "chip",
                            title: "{address}",
                            "aria-label": "Retirer {name}",
                            onclick: move |e| {
                                e.prevent_default();
                                if let Some(members) = &mut *group.write() {
                                    members.remove(index);
                                }
                            },
                            "{name}"
                            Icon { path: CLOSE }
                        }
                    }
                    for turn in [added()] {
                    input {
                        key: "{turn}",
                        r#type: "text",
                        inputmode: "email",
                        autocapitalize: "off",
                        autocomplete: "off",
                        spellcheck: "false",
                        role: "combobox",
                        "aria-label": "Contact ou adresse mail",
                        "aria-expanded": !found.read().is_empty(),
                        "aria-controls": "recipients",
                        placeholder: "Contact ou adresse mail",
                        onmounted: move |e| async move {
                            let _ = e.set_focus(true).await;
                        },
                        oninput: move |e| {
                            query.set(e.value());
                            active.set(0);
                        },
                        onkeydown: move |e| {
                            let count = found.read().len();
                            match e.key() {
                                Key::ArrowDown if count > 0 => {
                                    e.prevent_default();
                                    active.set((active() + 1) % count);
                                }
                                Key::ArrowUp if count > 0 => {
                                    e.prevent_default();
                                    active.set((active() + count - 1) % count);
                                }
                                Key::Enter if !e.is_composing() => {
                                    e.prevent_default();
                                    // Sans rien écrire, Entrée n'ouvre pas le premier contact venu.
                                    let picked = found.read().get(active()).cloned();
                                    if let Some(recipient) = picked.filter(|_| !query.read().trim().is_empty()) {
                                        choose(recipient);
                                    }
                                }
                                Key::Backspace if query.read().is_empty() => {
                                    if let Some(members) = &mut *group.write() {
                                        members.pop();
                                    }
                                }
                                Key::Escape => state.pane.set(Pane::Thread),
                                _ => {}
                            }
                        },
                    }
                    }
                }
                if group.read().is_some() {
                    button {
                        class: "capsule prominent",
                        disabled: group.read().as_ref().is_none_or(|m| m.len() < 2),
                        onclick: move |_| start_group(),
                        "Créer"
                    }
                }
            }
            ul { id: "recipients", class: "recipients", role: "listbox", "aria-label": "Destinataires proposés",
                if group.read().is_none() && query.read().trim().is_empty() {
                    li { role: "option", "aria-selected": "false",
                        button { class: "recipient", onclick: move |_| group.set(Some(Vec::new())),
                            span { class: "avatar", "data-tone": "5", Icon { path: PEOPLE } }
                            span { class: "menu-text",
                                strong { "Nouveau groupe" }
                                small { "Écrire à plusieurs personnes ensemble" }
                            }
                        }
                    }
                }
                for (index , recipient) in found.read().iter().cloned().enumerate() {
                    li { key: "{index}", role: "option", "aria-selected": index == active(),
                        button {
                            class: "recipient",
                            "data-active": index == active() && !query.read().trim().is_empty(),
                            onclick: {
                                let recipient = recipient.clone();
                                move |_| choose(recipient.clone())
                            },
                            match &recipient {
                                Recipient::Contact(view) => rsx! {
                                    Avatar { id: view.key.clone(), title: view.title.clone(), kind: view.kind }
                                    span { class: "menu-text",
                                        strong { "{view.title}" }
                                        small { "{address_line(view)}" }
                                    }
                                },
                                Recipient::New(address) => rsx! {
                                    span { class: "avatar", "data-tone": "5", Icon { path: PLUS } }
                                    span { class: "menu-text",
                                        strong { "{address}" }
                                        small { "Nouvelle conversation" }
                                    }
                                },
                            }
                        }
                    }
                }
            }
            if unfinished {
                p { class: "recipients-hint", "Aucun contact de ce nom. Écris une adresse mail complète." }
            }
        }
    }
}

fn address_line(view: &ConversationView) -> String {
    match (&view.key, view.addresses.as_slice()) {
        (ConversationKey::Brand(_) | ConversationKey::Organisation(_), [first, ..]) => {
            first.organisation_domain().to_owned()
        }
        (_, [one]) => one.to_string(),
        (_, [first, rest @ ..]) => format!(
            "{first} et {} autre{}",
            rest.len(),
            if rest.len() > 1 { "s" } else { "" }
        ),
        (_, []) => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_contact_connu_passe_avant_une_nouvelle_adresse() {
        let contacts = maildowze_core::sample::inbox(chrono::Utc::now()).contacts();
        let is_new = |query: &str| matches!(suggest(&contacts, query)[0], Recipient::New(_));
        assert!(!is_new("marie"));
        // Même boîte Gmail, écrite autrement.
        assert!(suggest(&contacts, "lou.is@gmail.com").is_empty());
        assert!(!is_new("louis@gmail.com"));
        assert!(is_new("inconnu@exemple.ch"));
        assert!(suggest(&contacts, "zzz").is_empty());
    }
}
