use dioxus::prelude::*;
use maildowze_core::{Address, ConversationKey, ConversationView, Kind};

use crate::chrome::DragArea;
use crate::format::join;
use crate::icons::{Avatar, Badge, CLOSE, Icon, PLUS, REMOVE};
use crate::state::State;

#[component]
pub fn Profile(view: ConversationView) -> Element {
    let mut state = use_context::<State>();
    let mut confirm_block = use_signal(|| false);
    let mut confirm_clear = use_signal(|| false);
    let is_group = view.kind == Kind::Group;
    let unproven = matches!(view.key, ConversationKey::Unproven(_));

    let mut services: Vec<String> = view
        .addresses
        .iter()
        .map(|a| {
            if view.kind == Kind::Company {
                a.organisation_domain().to_owned()
            } else {
                a.service()
            }
        })
        .collect();
    services.sort();
    services.dedup();
    let services = join(&services);
    let summary = match view.kind {
        Kind::Company => format!("Écrit depuis {services}"),
        Kind::Person => format!("Utilise {services}"),
        Kind::Group => format!("{} participants et toi", view.addresses.len()),
    };
    let (block_key, distrust_key) = (view.key.clone(), view.key.clone());
    let (archive_key, clear_key) = (view.key.clone(), view.key.clone());
    let is_archived = view.is_archived;

    rsx! {
        aside { class: "profile", "aria-label": "Profil",
            header { class: "profile-bar",
                DragArea {}
                button {
                    class: "icon-button",
                    "aria-label": "Fermer le profil",
                    onclick: move |_| state.profile_open.set(false),
                    Icon { path: CLOSE }
                }
            }
            div { class: "profile-head",
                Avatar { id: view.key.clone(), title: view.title.clone(), kind: view.kind }
                h2 {
                    "{view.title}"
                    if view.certification.is_some() {
                        Badge {}
                    }
                }
                p {
                    "{summary}"
                }
            }
            if let Some(certification) = &view.certification {
                section { class: "group",
                    h3 { "Identité vérifiée" }
                    p { "{certification.method}, le {certification.verified_on}" }
                }
            }
            section { class: "group",
                h3 {
                    if is_group {
                        "Participants"
                    } else if view.addresses.len() > 1 {
                        "Adresses"
                    } else {
                        "Adresse"
                    }
                }
                ul { class: "addresses",
                    for address in view.addresses.iter().cloned() {
                        li { key: "{address}",
                            span { title: "{address}", "{address}" }
                            if state.inbox.read().is_linked(&view.key, &address) {
                                button {
                                    class: "icon-button small",
                                    "aria-label": "Retirer {address}",
                                    onclick: {
                                        let (key, address) = (view.key.clone(), address.clone());
                                        move |_| state.inbox.write().unlink_address(&key, &address)
                                    },
                                    Icon { path: REMOVE }
                                }
                            }
                        }
                    }
                }
                if !unproven && !is_group {
                    AddAddress { conversation: view.key.clone() }
                }
            }
            if unproven && !view.is_unknown {
                button {
                    class: "group action",
                    onclick: move |_| {
                        state.inbox.write().distrust(&distrust_key);
                        state.close();
                    },
                    "Ne plus faire confiance"
                }
            }
            button {
                class: "group action",
                onclick: move |_| state.archive(&archive_key, !is_archived),
                if is_archived { "Sortir des archives" } else { "Archiver" }
            }
            button {
                class: "group action block",
                onclick: move |_| {
                    if confirm_clear() {
                        state.clear(&clear_key);
                    } else {
                        confirm_clear.set(true);
                    }
                },
                if confirm_clear() { "Tout mettre à la corbeille" } else { "Supprimer la conversation" }
            }
            button {
                class: "group action block",
                onclick: move |_| {
                    if confirm_block() {
                        state.inbox.write().block(&block_key);
                        state.close();
                    } else {
                        confirm_block.set(true);
                    }
                },
                if confirm_block() { "Confirmer le blocage" } else { "Bloquer {view.title}" }
            }
        }
    }
}

#[component]
fn AddAddress(conversation: ConversationKey) -> Element {
    let mut state = use_context::<State>();
    let mut text = use_signal(String::new);
    let mut error = use_signal(|| None::<String>);
    // Change à chaque ajout pour repartir d'un champ vide.
    let mut added = use_signal(|| 0_u32);
    rsx! {
        form {
            class: "add",
            onsubmit: move |e| {
                e.prevent_default();
                let parsed = Address::parse(&text.read());
                let result = parsed
                    .map_err(|reason| reason.to_string())
                    .and_then(|address| {
                        state
                            .inbox
                            .write()
                            .link_address(&conversation, &address)
                            .map_err(|reason| reason.to_string())
                    });
                match result {
                    Ok(key) => {
                        // La clé change quand le correspondant devient un contact : le brouillon suit.
                        let draft = state.drafts.write().remove(&conversation);
                        if let Some(draft) = draft {
                            state.drafts.write().insert(key.clone(), draft);
                        }
                        state.selected.set(Some(key));
                        text.set(String::new());
                        added += 1;
                    }
                    Err(reason) => error.set(Some(reason)),
                }
            },
            for generation in [added()] {
                input {
                    key: "{generation}",
                    r#type: "text",
                    inputmode: "email",
                    autocapitalize: "off",
                    spellcheck: "false",
                    placeholder: "Autre adresse",
                    "aria-label": "Ajouter une autre adresse",
                    "aria-invalid": error.read().is_some(),
                    oninput: move |e| {
                        text.set(e.value());
                        error.set(None);
                    },
                }
            }
            button {
                class: "icon-button small",
                r#type: "submit",
                "aria-label": "Ajouter cette adresse",
                disabled: text.read().trim().is_empty(),
                Icon { path: PLUS }
            }
            if let Some(reason) = error.read().as_ref() {
                p { class: "error", role: "alert", "{reason}" }
            }
        }
    }
}
