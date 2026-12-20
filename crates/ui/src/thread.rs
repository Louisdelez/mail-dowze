use std::sync::Arc;

use chrono::{Duration, Utc};
use dioxus::prelude::*;
use maildowze_core::{
    Attachment, ConversationKey, ConversationView, Direction, Link, MediaKind, Message,
};

use crate::chrome::DragArea;
use crate::composer::Composer;
use crate::format::{clock, day_label, local_day, shorten, size};
use crate::icons::{Avatar, BACK, Badge, FILE, FORWARD, Icon, SHIELD};
use crate::state::{FileState, Section, State};

/// Une nouvelle heure s'affiche après un silence plus long que ceci.
const STAMP_GAP: Duration = Duration::hours(1);

/// Messages affichés d'abord ; les plus anciens viennent en remontant.
const PAGE: usize = 60;

/// Un mail commercial contient souvent des dizaines de liens.
const LINKS: usize = 3;

/// Une image plus lourde attend qu'on la demande.
const AUTOMATIC_IMAGE: u64 = 10_000_000;

/// Message accompagné de sa place dans la suite de bulles.
struct Item {
    message: Arc<Message>,
    stamp: Option<(String, String)>,
    ends_run: bool,
    is_last: bool,
}

fn arrange(messages: &[Arc<Message>]) -> Vec<Item> {
    let today = local_day(Utc::now());
    let needs_stamp = |index: usize| {
        index == 0 || {
            let (before, at) = (messages[index - 1].at, messages[index].at);
            local_day(before) != local_day(at) || at - before > STAMP_GAP
        }
    };
    messages
        .iter()
        .enumerate()
        .map(|(index, message)| Item {
            message: message.clone(),
            stamp: needs_stamp(index)
                .then(|| (day_label(local_day(message.at), today), clock(message.at))),
            ends_run: messages
                .get(index + 1)
                .is_none_or(|next| next.direction != message.direction || needs_stamp(index + 1)),
            is_last: index + 1 == messages.len(),
        })
        .collect()
}

#[component]
pub fn Thread(view: ConversationView) -> Element {
    let mut state = use_context::<State>();
    let unproven = matches!(view.key, ConversationKey::Unproven(_));
    let mut limit = use_signal(|| PAGE);
    let messages = state.inbox.read().messages(&view.key);
    let hidden = messages.len().saturating_sub(limit());

    rsx! {
        main { class: "thread",
            header { class: "thread-head",
                DragArea {}
                button {
                    class: "icon-button back",
                    "aria-label": "Retour à la liste",
                    onclick: move |_| state.close(),
                    Icon { path: BACK }
                }
                button {
                    class: "identity",
                    "aria-label": "Profil de {view.title}",
                    "aria-expanded": *state.profile_open.read(),
                    onclick: move |_| state.profile_open.toggle(),
                    Avatar { id: view.key.clone(), title: view.title.clone(), kind: view.kind }
                    span { class: "identity-name",
                        span { class: "name", "{view.title}" }
                        if view.certification.is_some() {
                            Badge {}
                        }
                        if unproven {
                            span { class: "distinction", "Non prouvé" }
                        } else if let Some(service) = &view.distinction {
                            span { class: "distinction", "{service}" }
                        }
                        Icon { path: FORWARD }
                    }
                }
            }
            div { class: "scroll",
                ol { class: "messages",
                    if hidden > 0 {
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
                    for item in arrange(&messages[hidden..]) {
                        Fragment { key: "{item.message.id}",
                            if let Some((day, time)) = item.stamp {
                                li { class: "stamp",
                                    strong { "{day}" }
                                    " {time}"
                                }
                            }
                            MessageRow { message: item.message, ends_run: item.ends_run, is_last: item.is_last }
                        }
                    }
                }
            }
            if view.is_unknown {
                UnknownSender { view: view.clone(), unproven }
            }
            Composer { view: view.clone() }
        }
    }
}

/// Comme sur WhatsApp : un inconnu peut être bloqué ou ajouté, et on peut lui répondre directement.
#[component]
fn UnknownSender(view: ConversationView, unproven: bool) -> Element {
    let mut state = use_context::<State>();
    let impersonated = state.inbox.read().impersonated(&view.key);
    let (accept, block) = (view.key.clone(), view.key.clone());
    rsx! {
        section { class: "notice", "data-danger": unproven, role: if unproven { "alert" },
            if unproven {
                Icon { path: SHIELD }
            }
            div { class: "notice-text",
                if unproven {
                    strong { "Identité non prouvée" }
                    p {
                        if let Some(name) = impersonated {
                            "Ce message n'a pas pu être vérifié. Ce n'est peut-être pas {name}."
                        } else {
                            "Ce message n'a pas pu être vérifié. Il ne vient peut-être pas de {view.addresses[0]}."
                        }
                    }
                } else {
                    p { "{view.title} n'est pas dans tes contacts." }
                }
            }
            div { class: "notice-actions",
                button {
                    class: "capsule destructive",
                    onclick: move |_| {
                        state.inbox.write().block(&block);
                        state.close();
                    },
                    "Bloquer"
                }
                button {
                    class: if unproven { "capsule" } else { "capsule prominent" },
                    onclick: move |_| {
                        state.inbox.write().accept(&accept);
                        state.section.set(Section::Conversations);
                    },
                    if unproven { "Faire confiance" } else { "Ajouter" }
                }
            }
        }
    }
}

#[component]
fn MessageRow(message: Arc<Message>, ends_run: bool, is_last: bool) -> Element {
    let mine = message.direction == Direction::Outgoing;
    let fresh = mine && Utc::now() - message.at < Duration::seconds(2);
    let has_bubble = message.subject.is_some() || !message.text.is_empty();
    rsx! {
        li {
            class: "message",
            "data-mine": mine,
            "data-ends": ends_run,
            "data-fresh": fresh,
            title: "{clock(message.at)}",
            for (index , attachment) in message.attachments.iter().cloned().enumerate() {
                Media { file: (message.id, index), attachment }
            }
            if has_bubble {
                div { class: "bubble", "data-tail": ends_run && message.links.is_empty(),
                    if let Some(subject) = &message.subject {
                        strong { "{subject}" }
                    }
                    if !message.text.is_empty() {
                        Body { text: message.text.clone() }
                    }
                }
            }
            if !message.links.is_empty() {
                Links { links: message.links.clone() }
            }
            if mine && is_last {
                small { class: "status", "Envoyé" }
            }
        }
    }
}

/// Texte d'un message. Un très long mail se déplie à la demande.
#[component]
fn Body(text: String) -> Element {
    let mut whole = use_signal(|| false);
    match shorten(&text).filter(|_| !whole()) {
        Some(start) => rsx! {
            p { "{start}…" }
            button { class: "unfold", onclick: move |_| whole.set(true), "Lire la suite" }
        },
        None => rsx! {
            p { "{text}" }
        },
    }
}

#[component]
fn Links(links: Vec<Link>) -> Element {
    let mut all = use_signal(|| false);
    let shown = if all() { links.len() } else { LINKS };
    rsx! {
        for link in links.iter().take(shown) {
            // La vraie destination est toujours écrite sous le texte du lien.
            a { class: "card", href: link.url.clone(), title: link.url.clone(),
                span { class: "card-text",
                    strong { "{link.label}" }
                    small { "{link.domain}" }
                }
                Icon { path: FORWARD }
            }
        }
        if links.len() > shown {
            button { class: "plain", onclick: move |_| all.set(true),
                "{links.len() - shown} autres liens"
            }
        }
    }
}

#[component]
fn Media(file: (u64, usize), attachment: Attachment) -> Element {
    let state = use_context::<State>();
    let progress = use_memo(use_reactive!(|file| {
        state.files.read().get(&file).cloned()
    }));
    let progress = progress.read().clone();
    let source = match &progress {
        Some(FileState::Shown(data)) => Some(data.clone()),
        _ => attachment.preview.clone(),
    };
    match (attachment.kind, source) {
        (MediaKind::Image, Some(src)) => rsx! {
            img { class: "photo", src, alt: "{attachment.name}" }
        },
        (MediaKind::Audio, Some(src)) => rsx! {
            audio { controls: true, src }
        },
        (MediaKind::Video, Some(src)) => rsx! {
            video { class: "photo", controls: true, src }
        },
        (kind, _) => {
            let is_automatic = kind == MediaKind::Image && attachment.size <= AUTOMATIC_IMAGE;
            let detail = match progress {
                Some(FileState::Waiting) => "Téléchargement…".to_owned(),
                Some(FileState::Saved) => "Dans tes téléchargements".to_owned(),
                _ => size(attachment.size),
            };
            rsx! {
                button {
                    class: "card",
                    disabled: state.is_demo(),
                    onclick: move |_| state.ask_file(file, kind == MediaKind::File),
                    onvisible: move |e| {
                        let is_new = !state.files.peek().contains_key(&file);
                        if is_automatic && is_new && !state.is_demo() && e.is_intersecting().unwrap_or(false) {
                            state.ask_file(file, false);
                        }
                    },
                    Icon { path: FILE }
                    span { class: "card-text",
                        strong { "{attachment.name}" }
                        small { "{detail}" }
                    }
                }
            }
        }
    }
}
