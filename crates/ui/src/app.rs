use dioxus::prelude::*;
use futures_util::StreamExt;

use crate::accounts::{AccountMenu, Accounts, AddAccount, Welcome};
use crate::backend::Backend;
use crate::chrome::{DragArea, PhoneRequest, WindowChrome};
use crate::cloud::SignIn;
use crate::icons::{BUBBLES, CLOSE, Icon, SHIELD};
use crate::new_message::NewMessage;
use crate::profile::Profile;
use crate::sidebar::Sidebar;
use crate::state::{Pane, Phase, State};
use crate::thread::Thread;

#[component]
pub fn App() -> Element {
    let backend = use_context::<Backend>();
    let state = use_context_provider(|| State::new(backend.commands));

    use_future(move || {
        let events = backend.take_events();
        async move {
            let Some(mut events) = events else { return };
            while let Some(first) = events.next().await {
                let mut batch = vec![first];
                while let Ok(event) = events.try_recv() {
                    batch.push(event);
                }
                // Comme sur WhatsApp : un message est lu s'il arrive sous les yeux.
                if state.receive(batch) && has_focus().await {
                    state.read_selected();
                }
            }
        }
    });
    use_future(move || async move {
        let mut focus = document::eval(
            "window.addEventListener('focus', () => dioxus.send(true)); await new Promise(() => {});",
        );
        while focus.recv::<bool>().await.is_ok() {
            state.read_selected();
        }
    });
    use_effect(move || state.save_preferences());
    // La fenêtre fermée reste en fond, sauf si la personne préfère quitter.
    use_effect(move || {
        let stays = !state.inbox.read().preferences().settings.close_quits;
        if let Some(chrome) = try_use_context::<WindowChrome>() {
            chrome.stay_open.call(stays);
        }
    });
    // Le pont du téléphone suit le réglage, une fois les boîtes ouvertes.
    use_effect(move || {
        let settings = state.inbox.read().preferences().settings.clone();
        if *state.phase.read() == Phase::Mail
            && let Some(chrome) = try_use_context::<WindowChrome>()
        {
            let now = chrome.phone.call(PhoneRequest::Read);
            if now.on != settings.phone || (settings.phone && now.lan != settings.phone_lan) {
                chrome.phone.call(PhoneRequest::Enable {
                    on: settings.phone,
                    lan: settings.phone_lan,
                });
            }
        }
    });
    // Une fois au démarrage, puis chaque jour.
    use_future(move || async move {
        loop {
            let allowed = !state.inbox.peek().preferences().settings.no_update_check;
            if *state.phase.peek() == Phase::Mail && allowed {
                state.send(maildowze_core::Command::CheckUpdate);
            }
            let wait = if *state.phase.peek() == Phase::Mail {
                86_400_000
            } else {
                60_000
            };
            let pause = document::eval(&format!(
                "await new Promise((r) => setTimeout(r, {wait})); return true"
            ));
            if pause.join::<bool>().await.is_err() {
                return;
            }
        }
    });

    let overlay = try_use_context::<WindowChrome>().is_some_and(|c| c.overlay_controls);
    let phase = state.phase.read().clone();
    // Sans compte, rien d'autre que l'écran de connexion (les faux messages restent possibles).
    let signed_out = {
        let cloud = state.cloud.read();
        cloud.known && cloud.info.is_none()
    };
    let gate = signed_out && matches!(phase, Phase::Welcome | Phase::Mail);

    rsx! {
        match phase {
            Phase::Opening => rsx! {
                main { class: "solo", DragArea {} p { class: "soft", "Ouverture…" } }
            },
            Phase::Broken(reason) => rsx! {
                main { class: "solo",
                    DragArea {}
                    div { class: "solo-content",
                        Icon { path: SHIELD }
                        h1 { "Mail Dowze ne peut pas s'ouvrir" }
                        p { role: "alert", "{reason}" }
                        p { class: "soft", "Tes messages restent dans ta boîte d'origine. Ferme l'app, puis rouvre-la." }
                    }
                }
            },
            _ if gate => rsx! { SignIn {} },
            Phase::Welcome => rsx! { Welcome {} },
            Phase::Demo | Phase::Mail => rsx! { Messages { overlay } },
        }
        Notice {}
    }
}

async fn has_focus() -> bool {
    document::eval("return document.hasFocus()")
        .join::<bool>()
        .await
        .unwrap_or(false)
}

#[component]
fn Messages(overlay: bool) -> Element {
    let state = use_context::<State>();
    let pane = *state.pane.read();
    let current = state
        .selected
        .read()
        .as_ref()
        .filter(|_| pane == Pane::Thread)
        .and_then(|key| state.views.read().iter().find(|v| v.key == *key).cloned());
    let open = current.is_some() || pane != Pane::Thread;
    let profile_open = *state.profile_open.read() && current.is_some();

    rsx! {
        div {
            class: "app",
            "data-overlay": overlay,
            lang: "fr",
            "data-open": open,
            "data-profile": profile_open,
            Sidebar {}
            if pane == Pane::NewMessage {
                NewMessage {}
            } else if pane == Pane::Accounts {
                Accounts {}
            } else if pane == Pane::AddAccount {
                AddAccount {}
            } else if let Some(view) = current {
                Thread { key: "{view.key:?}", view: view.clone() }
                if profile_open {
                    Profile { view }
                }
            } else {
                main { class: "empty",
                    DragArea {}
                    Icon { path: BUBBLES }
                    p { "Choisis une conversation" }
                }
            }
            AccountMenu {}
        }
    }
}

/// Message bref quand une action n'aboutit pas.
#[component]
fn Notice() -> Element {
    let mut state = use_context::<State>();
    let Some(text) = state.notice.read().clone() else {
        return rsx! {};
    };
    rsx! {
        div { class: "toast", role: "alert",
            span { "{text}" }
            button {
                class: "icon-button small",
                "aria-label": "Fermer",
                onclick: move |_| state.notice.set(None),
                Icon { path: CLOSE }
            }
        }
    }
}
