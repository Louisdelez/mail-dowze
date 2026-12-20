use std::sync::Arc;

use dioxus::html::FileData;
use dioxus::prelude::*;
use maildowze_core::{ConversationKey, ConversationView, MediaKind, OutgoingFile};

use crate::format::size;
use crate::icons::{CLOSE, Icon, MIC, PLUS, SEND};
use crate::recorder::Recorder;
use crate::state::State;

/// La plupart des boîtes refusent les mails plus lourds, pièces jointes encodées comprises.
const LIMIT: u64 = 18_000_000;

fn media_type(name: &str) -> &'static str {
    let extension = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_lowercase())
        .unwrap_or_default();
    match extension.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "heic" => "image/heic",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "pdf" => "application/pdf",
        "txt" => "text/plain",
        "csv" => "text/csv",
        "zip" => "application/zip",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        _ => "application/octet-stream",
    }
}

async fn load(file: FileData) -> Result<OutgoingFile, String> {
    let name = file.name();
    let too_big = || {
        format!(
            "{name} est trop lourd : un mail transporte environ {} au maximum.",
            size(LIMIT)
        )
    };
    if file.size() > LIMIT {
        return Err(too_big());
    }
    let content = file
        .read_bytes()
        .await
        .map_err(|_| format!("{name} ne s'ouvre pas."))?;
    Ok(OutgoingFile {
        mime: media_type(&name).into(),
        content: Arc::new(content.to_vec()),
        name,
    })
}

#[component]
pub fn Composer(view: ConversationView) -> Element {
    let mut state = use_context::<State>();
    let mut recording = use_signal(|| false);
    let key = view.key.clone();

    // Identité non prouvée : l'avertissement de la conversation explique déjà la situation.
    if view.is_unknown && matches!(key, ConversationKey::Unproven(_)) {
        return rsx! {};
    }
    if view.recipients.is_empty() {
        return rsx! {
            footer { class: "no-reply", "Cette adresse ne reçoit pas de réponse" }
        };
    }

    let draft = state.drafts.read().get(&key).cloned().unwrap_or_default();
    let ready = !draft.is_empty();
    let send = {
        let view = view.clone();
        move || state.send_draft(&view)
    };
    let field_id = format!("{key:?}-{}", *state.draft_turn.read());
    let (send_key, send_click) = (send.clone(), send);
    let (input_key, file_key, quote_key) = (key.clone(), key.clone(), key.clone());

    rsx! {
        footer { class: "composer",
            if let Some(quote) = &draft.quote {
                div { class: "answering",
                    span { class: "menu-text",
                        small { "Réponse" }
                        span { "{quote.text}" }
                    }
                    button {
                        class: "icon-button small",
                        "aria-label": "Ne plus citer ce message",
                        onclick: move |_| {
                            if let Some(draft) = state.drafts.write().get_mut(&quote_key) {
                                draft.quote = None;
                            }
                        },
                        Icon { path: CLOSE }
                    }
                }
            }
            if !draft.files.is_empty() {
                ul { class: "pending",
                    for (index , file) in draft.files.iter().enumerate() {
                        li { key: "{index}-{file.name}",
                            span { class: "pending-name", "{file.name}" }
                            small { "{size(file.content.len() as u64)}" }
                            button {
                                class: "icon-button small",
                                "aria-label": "Retirer {file.name}",
                                onclick: {
                                    let key = key.clone();
                                    move |_| {
                                        if let Some(draft) = state.drafts.write().get_mut(&key)
                                            && index < draft.files.len()
                                        {
                                            draft.files.remove(index);
                                        }
                                    }
                                },
                                Icon { path: CLOSE }
                            }
                        }
                    }
                }
            }
            if recording() {
                Recorder {
                    done: move |file: Option<OutgoingFile>| {
                        recording.set(false);
                        if let Some(file) = file {
                            state.send_files(&view, vec![file]);
                        }
                    },
                }
            } else {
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
                                        match load(file).await {
                                            Ok(file) => {
                                                let mut drafts = state.drafts.write();
                                                let draft = drafts.entry(key.clone()).or_default();
                                                let total: usize = draft.files.iter().map(|f| f.content.len()).sum();
                                                if (total + file.content.len()) as u64 > LIMIT {
                                                    state.notice.set(Some("Ces fichiers sont trop lourds ensemble. Envoie-les en plusieurs messages.".into()));
                                                } else {
                                                    draft.files.push(file);
                                                }
                                            }
                                            Err(reason) => state.notice.set(Some(reason)),
                                        }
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
                                    let send = send_key.clone();
                                    move |e: KeyboardEvent| {
                                        if e.key() == Key::Enter && !e.modifiers().shift() && !e.is_composing() {
                                            e.prevent_default();
                                            send();
                                        }
                                    }
                                },
                            }
                        }
                        if ready {
                            button {
                                class: "send",
                                "aria-label": "Envoyer",
                                disabled: !ready,
                                onclick: {
                                    let send = send_click.clone();
                                    move |_| send()
                                },
                                Icon { path: SEND }
                            }
                        } else {
                            button {
                                class: "send mic",
                                "aria-label": "Enregistrer un message vocal",
                                onclick: move |_| recording.set(true),
                                Icon { path: MIC }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Passage d'un message auquel on répond.
pub fn excerpt(message: &maildowze_core::Message) -> String {
    const LENGTH: usize = 160;
    let text = message
        .text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let text = if text.is_empty() {
        message
            .subject
            .clone()
            .or_else(|| {
                message
                    .attachments
                    .first()
                    .map(|a| crate::format::kind_name(a).to_owned())
            })
            .unwrap_or_default()
    } else {
        text
    };
    if text.chars().count() <= LENGTH {
        return text;
    }
    let start: String = text.chars().take(LENGTH).collect();
    format!("{}…", start.trim_end())
}

/// Aperçu d'un fichier pour la démonstration, qui n'a pas de boîte où le relire.
pub fn data_url(file: &OutgoingFile) -> Option<String> {
    use base64::Engine;
    (MediaKind::from_mime(&file.mime) != MediaKind::File).then(|| {
        let content = base64::engine::general_purpose::STANDARD.encode(file.content.as_slice());
        format!("data:{};base64,{content}", file.mime)
    })
}
