//! Compte Mail Dowze : écran de connexion et section des réglages.

use dioxus::prelude::*;
use maildowze_core::Command;

use crate::chrome::DragArea;
use crate::icons::{BUBBLES, Icon};
use crate::state::{State, cloud_server};

/// Avant tout : se connecter ou créer son compte.
#[component]
pub fn SignIn() -> Element {
    let state = use_context::<State>();
    let mut creating = use_signal(|| false);
    let mut email = use_signal(String::new);
    let mut password = use_signal(String::new);
    let mut name = use_signal(String::new);
    let mut mistake = use_signal(|| None::<String>);
    let cloud = state.cloud.read().clone();
    let create = creating();

    let submit = move |e: FormEvent| {
        e.prevent_default();
        if state.cloud.peek().busy {
            return;
        }
        let address = email.read().trim().to_owned();
        if !address.contains('@') {
            return mistake.set(Some("Écris ton adresse e-mail.".into()));
        }
        let secret = password.read().clone();
        if create && secret.chars().count() < 10 {
            return mistake.set(Some(
                "Choisis un mot de passe d'au moins 10 caractères.".into(),
            ));
        }
        if secret.is_empty() {
            return mistake.set(Some("Écris ton mot de passe.".into()));
        }
        mistake.set(None);
        state.sign_in(address, secret, name.read().trim().to_owned(), create);
    };
    let problem = mistake.read().clone().or(cloud.error.clone());

    rsx! {
        main { class: "solo", lang: "fr",
            DragArea {}
            div { class: "solo-content",
                Icon { path: BUBBLES }
                h1 {
                    if create { "Crée ton compte Mail Dowze" } else { "Connecte-toi à Mail Dowze" }
                }
                p { class: "soft",
                    "Ton compte garde tes réglages et la liste de tes boîtes, et ouvre tes mails sur ton téléphone. Les mots de passe de tes boîtes restent sur cet ordinateur."
                }
                form { class: "connect", onsubmit: submit,
                    if create {
                        input {
                            r#type: "text",
                            autocomplete: "name",
                            placeholder: "Ton nom",
                            "aria-label": "Ton nom",
                            oninput: move |e| name.set(e.value()),
                        }
                    }
                    input {
                        r#type: "email",
                        autocapitalize: "off",
                        autocomplete: "username",
                        spellcheck: "false",
                        placeholder: "Adresse e-mail",
                        "aria-label": "Adresse e-mail",
                        onmounted: move |e| async move {
                            let _ = e.set_focus(true).await;
                        },
                        oninput: move |e| {
                            email.set(e.value());
                            mistake.set(None);
                        },
                    }
                    input {
                        r#type: "password",
                        autocomplete: if create { "new-password" } else { "current-password" },
                        placeholder: if create { "Mot de passe (10 caractères au moins)" } else { "Mot de passe" },
                        "aria-label": "Mot de passe",
                        oninput: move |e| {
                            password.set(e.value());
                            mistake.set(None);
                        },
                    }
                    button {
                        class: "capsule prominent",
                        r#type: "submit",
                        disabled: cloud.busy,
                        if cloud.busy {
                            "Connexion…"
                        } else if create {
                            "Créer mon compte"
                        } else {
                            "Se connecter"
                        }
                    }
                    if let Some(problem) = problem {
                        p { class: "error", role: "alert", "{problem}" }
                    }
                    button {
                        class: "plain",
                        r#type: "button",
                        onclick: move |_| {
                            mistake.set(None);
                            creating.toggle();
                        },
                        if create { "J'ai déjà un compte" } else { "Créer un compte" }
                    }
                }
                button { class: "plain", onclick: move |_| state.start_demo(), "Essayer avec de faux messages" }
            }
        }
    }
}

/// Section « Compte Mail Dowze » des réglages.
#[component]
pub fn CloudSection() -> Element {
    let state = use_context::<State>();
    let mut confirm = use_signal(|| false);
    let Some(info) = state.cloud.read().info.clone() else {
        return rsx! {};
    };
    let page = format!("{}/compte/", info.server);
    rsx! {
        section { class: "group cloud",
            h3 { "Compte Mail Dowze" }
            p {
                strong { "{info.email}" }
            }
            p { class: "soft",
                "Tes réglages, contacts et boîtes sont enregistrés dans ton compte, jamais les mots de passe de tes boîtes ni tes mails."
            }
            div { class: "cloud-actions",
                a { class: "capsule", href: "{page}", "Gérer mon compte" }
                if confirm() {
                    button {
                        class: "capsule destructive",
                        onclick: move |_| {
                            confirm.set(false);
                            state.send(Command::SignOut);
                        },
                        "Confirmer la déconnexion"
                    }
                    button { class: "plain", onclick: move |_| confirm.set(false), "Annuler" }
                } else {
                    button { class: "capsule", onclick: move |_| confirm.set(true), "Se déconnecter" }
                }
            }
            if confirm() {
                p { class: "soft",
                    "Tes mails restent sur cet ordinateur, mais Mail Dowze demandera de te reconnecter et ton téléphone n'y aura plus accès."
                }
            }
        }
    }
}

/// Adresse du serveur, pour le texte des réglages du téléphone.
pub fn server_host() -> String {
    let server = cloud_server();
    server
        .split("://")
        .nth(1)
        .unwrap_or(&server)
        .trim_end_matches('/')
        .to_owned()
}
