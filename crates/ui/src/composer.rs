use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use chrono::Utc;
use dioxus::html::FileData;
use dioxus::prelude::*;
use maildowze_core::{Attachment, ConversationKey, ConversationView, MediaKind};

use crate::format::size;
use crate::icons::{CLOSE, Icon, PLUS, SEND};
use crate::state::{Section, State};

/// Au-delà, le fichier est joint sans aperçu.
const PREVIEW_LIMIT: u64 = 20_000_000;

fn media_type(name: &str) -> (MediaKind, &'static str) {
    let extension = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_lowercase())
        .unwrap_or_default();
    match extension.as_str() {
        "jpg" | "jpeg" => (MediaKind::Image, "image/jpeg"),
        "png" => (MediaKind::Image, "image/png"),
        "gif" => (MediaKind::Image, "image/gif"),
        "webp" => (MediaKind::Image, "image/webp"),
        "heic" => (MediaKind::Image, "image/heic"),
        "mp3" => (MediaKind::Audio, "audio/mpeg"),
        "m4a" => (MediaKind::Audio, "audio/mp4"),
        "wav" => (MediaKind::Audio, "audio/wav"),
        "ogg" => (MediaKind::Audio, "audio/ogg"),
        "mp4" => (MediaKind::Video, "video/mp4"),
        "mov" => (MediaKind::Video, "video/quicktime"),
        "webm" => (MediaKind::Video, "video/webm"),
        _ => (MediaKind::File, "application/octet-stream"),
    }
}

async fn load(file: FileData) -> Attachment {
    let name = file.name();
    let size = file.size();
    let (kind, mime) = media_type(&name);
    let preview = if kind != MediaKind::File && size <= PREVIEW_LIMIT {
        file.read_bytes()
            .await
            .ok()
            .map(|bytes| format!("data:{mime};base64,{}", STANDARD.encode(&bytes)))
    } else {
        None
    };
    Attachment {
        name,
        kind,
        size,
        preview,
    }
}

#[component]
pub fn Composer(view: ConversationView) -> Element {
    let mut state = use_context::<State>();
    let key = view.key.clone();

    // Identité non prouvée : l'avertissement de la conversation explique déjà la situation.
    if view.is_unknown && matches!(key, ConversationKey::Unproven(_)) {
        return rsx! {};
    }
    // Ne jamais laisser croire qu'un message est parti.
    if !state.is_demo() {
        return rsx! {
            footer { class: "no-reply", "Lecture seule : l'envoi arrive à la prochaine étape" }
        };
    }
    if view.reply_to.is_none() {
        return rsx! {
            footer { class: "no-reply", "Cette adresse ne reçoit pas de réponse" }
        };
    }

    let draft = state.drafts.read().get(&key).cloned().unwrap_or_default();
    let ready = !draft.text.trim().is_empty() || !draft.attachments.is_empty();
    let sender = state.sender(&view);
    let send = {
        let key = key.clone();
        move || {
            let draft = state.drafts.write().remove(&key).unwrap_or_default();
            let sent = sender.clone().is_some_and(|account| {
                state.inbox.write().send(
                    &key,
                    account,
                    &draft.text,
                    draft.attachments.clone(),
                    Utc::now(),
                )
            });
            if sent {
                document::eval("document.getElementById('message-field').value = ''");
                // Répondre à une demande l'accepte : on la retrouve dans les conversations.
                state.section.set(Section::Conversations);
            } else {
                state.drafts.write().insert(key.clone(), draft);
            }
        }
    };
    let field_id = format!("{key:?}");
    let (send_key, mut send_click) = (send.clone(), send);
    let (input_key, file_key) = (key.clone(), key.clone());

    rsx! {
        footer { class: "composer",
            if !draft.attachments.is_empty() {
                ul { class: "pending",
                    for (index , attachment) in draft.attachments.iter().enumerate() {
                        li { key: "{index}-{attachment.name}",
                            span { class: "pending-name", "{attachment.name}" }
                            small { "{size(attachment.size)}" }
                            button {
                                class: "icon-button small",
                                "aria-label": "Retirer {attachment.name}",
                                onclick: {
                                    let key = key.clone();
                                    move |_| {
                                        if let Some(draft) = state.drafts.write().get_mut(&key)
                                            && index < draft.attachments.len()
                                        {
                                            draft.attachments.remove(index);
                                        }
                                    }
                                },
                                Icon { path: CLOSE }
                            }
                        }
                    }
                }
            }
            div { class: "composer-line",
                label { class: "icon-button filled",
                    input {
                        class: "hidden-input",
                        r#type: "file",
                        multiple: true,
                        "aria-label": "Joindre une photo, une vidéo, un son ou un fichier",
                        onchange: move |e| {
                            let key = file_key.clone();
                            async move {
                                for file in e.files() {
                                    let attachment = load(file).await;
                                    state.drafts.write().entry(key.clone()).or_default().attachments.push(attachment);
                                }
                            }
                        },
                    }
                    Icon { path: PLUS }
                }
                div { class: "message-pill",
                // Le champ garde lui-même son texte : le réécrire à chaque lettre en ferait perdre
                // quand on tape vite. La clé le recrée, avec son brouillon, à chaque conversation.
                for _ in [()] {
                    textarea {
                        key: "{field_id}",
                        id: "message-field",
                        rows: "1",
                        placeholder: "Message",
                        "aria-label": "Message à {view.title}",
                        initial_value: "{draft.text}",
                        onmounted: move |e| async move {
                            let _ = e.set_focus(true).await;
                        },
                        oninput: {
                            let key = input_key.clone();
                            move |e: FormEvent| {
                                state.drafts.write().entry(key.clone()).or_default().text = e.value();
                            }
                        },
                        onkeydown: {
                            let mut send = send_key.clone();
                            move |e: KeyboardEvent| {
                                if e.key() == Key::Enter && !e.modifiers().shift() && !e.is_composing() {
                                    e.prevent_default();
                                    send();
                                }
                            }
                        },
                    }
                }
                button {
                    class: "send",
                    "aria-label": "Envoyer",
                    disabled: !ready,
                    onclick: move |_| send_click(),
                    Icon { path: SEND }
                }
                }
            }
        }
    }
}
