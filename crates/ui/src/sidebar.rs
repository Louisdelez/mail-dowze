use chrono::Utc;
use dioxus::prelude::*;
use maildowze_core::{ConversationKey, ConversationView, Kind, Status};

use crate::accounts::{AccountButton, describe};
use crate::chrome::DragArea;
use crate::format::{list_time, preview};
use crate::icons::{Avatar, BACK, Badge, CLOSE, COMPOSE, FORWARD, Icon, SEARCH};
use crate::state::{Pane, Section, State};

/// Lignes affichées d'abord ; la suite vient en descendant dans la liste.
const PAGE: usize = 150;

fn matches(view: &ConversationView, query: &str) -> bool {
    view.title.to_lowercase().contains(query)
        || view.addresses.iter().any(|a| a.to_string().contains(query))
}

#[component]
pub fn Sidebar() -> Element {
    let mut state = use_context::<State>();
    let mut query = use_signal(String::new);
    let composing = *state.pane.read() == Pane::NewMessage;

    let section = *state.section.read();

    let mut limit = use_signal(|| PAGE);

    let shown = use_memo(move || {
        let section = *state.section.read();
        let query = query.read().trim().to_lowercase();
        let found = (!query.is_empty()).then(|| state.inbox.read().search(&query));
        state
            .views
            .read()
            .iter()
            .filter(|view| Section::of(view) == section)
            .filter(|view| {
                found
                    .as_ref()
                    .is_none_or(|found| matches(view, &query) || found.contains(&view.key))
            })
            .cloned()
            .collect::<Vec<_>>()
    });
    let count = |section| {
        let views = state.views.read();
        views.iter().filter(|v| Section::of(v) == section).count()
    };
    let others = [
        ("Demandes", Section::Requests, count(Section::Requests)),
        ("Archivées", Section::Archived, count(Section::Archived)),
    ];
    let at_home = section == Section::Conversations;
    let shown = shown.read();

    rsx! {
        nav { class: "sidebar", "aria-label": "Conversations",
            header { class: "sidebar-head",
                DragArea {}
                if !at_home {
                    button {
                        class: "icon-button leading",
                        "aria-label": "Retour aux conversations",
                        onclick: move |_| {
                            state.close();
                            state.section.set(Section::Conversations);
                        },
                        Icon { path: BACK }
                    }
                } else {
                    AccountButton {}
                    button {
                        class: "icon-button",
                        "aria-label": "Nouveau message",
                        "aria-pressed": composing,
                        onclick: move |_| state.show_pane(Pane::NewMessage),
                        Icon { path: COMPOSE }
                    }
                }
            }
            h1 {
                match section {
                    Section::Conversations => "Messages",
                    Section::Requests => "Demandes",
                    Section::Archived => "Archivées",
                }
            }
            label { class: "search",
                Icon { path: SEARCH }
                input {
                    r#type: "search",
                    placeholder: "Rechercher",
                    "aria-label": "Rechercher",
                    oninput: move |e| {
                        query.set(e.value());
                        limit.set(PAGE);
                    },
                }
            }
            SyncLine {}
            for (name , target , number) in others.into_iter().filter(|(.., number)| at_home && *number > 0 && query.read().trim().is_empty()) {
                button {
                    key: "{name}",
                    class: "requests-link",
                    onclick: move |_| {
                        state.close();
                        state.pane.set(Pane::Thread);
                        limit.set(PAGE);
                        state.section.set(target);
                    },
                    span { "{name}" }
                    span { class: "requests-count", "{number}" }
                    Icon { path: FORWARD }
                }
            }
            ul { class: "list",
                // Comme dans Messages, le message en préparation a déjà sa ligne.
                if composing && at_home {
                    li {
                        div { class: "row", "aria-current": "true",
                            span { class: "dot" }
                            span { class: "avatar", "data-tone": "5", Icon { path: COMPOSE } }
                            span { class: "row-text",
                                span { class: "name", "Nouveau message" }
                            }
                            button {
                                class: "icon-button small",
                                "aria-label": "Annuler le nouveau message",
                                onclick: move |_| state.pane.set(Pane::Thread),
                                Icon { path: CLOSE }
                            }
                        }
                    }
                }
                for view in shown.iter().take(limit()).cloned() {
                    li { key: "{view.key:?}", Row { view } }
                }
                if shown.len() > limit() {
                    li {
                        key: "suite-{limit}",
                        class: "more",
                        onvisible: move |e| {
                            if e.is_intersecting().unwrap_or(false) {
                                limit += PAGE;
                            }
                        },
                    }
                }
            }
            if shown.is_empty() && !composing {
                p { class: "hint",
                    if !query.read().trim().is_empty() {
                        "Aucun résultat."
                    } else {
                        match section {
                            Section::Conversations => "Aucune conversation.",
                            Section::Requests => "Aucune demande en attente.",
                            Section::Archived => "Aucune conversation archivée.",
                        }
                    }
                }
            }
        }
    }
}

/// Ce qui se passe avec les boîtes, quand il y a quelque chose à savoir.
#[component]
fn SyncLine() -> Element {
    let state = use_context::<State>();
    if state.is_demo() {
        return rsx! {
            button { class: "sync", onclick: move |_| state.show_pane(Pane::AddAccount),
                "Faux messages. "
                strong { "Connecter ma boîte" }
            }
        };
    }
    let accounts = state.accounts.read();
    let Some((address, status)) = accounts
        .iter()
        .find(|(_, s)| *s == Status::Refused)
        .or_else(|| accounts.iter().find(|(_, s)| *s != Status::UpToDate))
    else {
        return rsx! {};
    };
    rsx! {
        button {
            class: "sync",
            title: "{address}",
            "data-problem": *status == Status::Refused,
            onclick: move |_| state.show_pane(Pane::Accounts),
            span { role: "status", "{describe(status)}" }
            if let Status::Importing { done, total } = status {
                progress { max: "{total}", value: "{done}", "aria-label": "Récupération des mails" }
            }
        }
    }
}

#[component]
fn Row(view: ConversationView) -> Element {
    let state = use_context::<State>();
    let active = state.selected.read().as_ref() == Some(&view.key);
    let last = view
        .last
        .as_deref()
        .map(|message| {
            let author =
                (view.kind == Kind::Group).then(|| state.inbox.peek().name_of(&message.address));
            preview(message, author.as_deref())
        })
        .unwrap_or_default();
    let time = view
        .last
        .as_ref()
        .map(|message| list_time(message.at, Utc::now()))
        .unwrap_or_default();
    let key = view.key.clone();
    rsx! {
        button {
            class: "row",
            "aria-current": active,
            "data-unread": view.unread > 0,
            onclick: move |_| state.open(key.clone()),
            span {
                class: "dot",
                role: if view.unread > 0 { "img" },
                "aria-label": if view.unread > 0 { "{view.unread} non lus" },
            }
            Avatar { id: view.key.clone(), title: view.title.clone(), kind: view.kind }
            span { class: "row-text",
                span { class: "row-top",
                    span { class: "name", "{view.title}" }
                    if view.certification.is_some() {
                        Badge {}
                    }
                    if matches!(view.key, ConversationKey::Unproven(_)) {
                        span {
                            class: if view.is_unknown { "distinction unproven" } else { "distinction" },
                            "Non prouvé"
                        }
                    } else if let Some(service) = &view.distinction {
                        span { class: "distinction", "{service}" }
                    }
                    time { "{time}" }
                }
                span { class: "preview", "{last}" }
            }
        }
    }
}
