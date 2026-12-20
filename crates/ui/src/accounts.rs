use dioxus::prelude::*;
use maildowze_core::provider::{FEATURED, PROVIDERS};
use maildowze_core::{
    Access, Address, Command, ConnectError, Password, Provider, Security, Server, Status,
};

use crate::chrome::DragArea;
use crate::format::number;
use crate::icons::{BACK, BUBBLES, CHECK, CHEVRON, FORWARD, GEAR, Icon, PLUS, ProviderMark, TRAY};
use crate::state::{Attempt, Pane, State};

/// Premier écran : connecter une boîte, ou regarder l'app avec de faux messages.
#[component]
pub fn Welcome() -> Element {
    let state = use_context::<State>();
    rsx! {
        main { class: "solo", lang: "fr",
            DragArea {}
            div { class: "solo-content",
                Icon { path: BUBBLES }
                h1 { "Connecte ta boîte mail" }
                p { class: "soft", "Tous tes mails, anciens et nouveaux, deviennent des conversations." }
                ServiceChoice {}
                button { class: "plain", onclick: move |_| state.start_demo(), "Essayer avec de faux messages" }
            }
        }
    }
}

/// État d'une boîte en quelques mots.
pub fn describe(status: &Status) -> String {
    match status {
        Status::Connecting => "Connexion…".into(),
        Status::Importing { done, total } => {
            format!("Récupération : {} sur {}", number(*done), number(*total))
        }
        Status::UpToDate => "À jour".into(),
        Status::Offline(_) => "Hors ligne, nouvel essai automatique".into(),
        Status::Refused => "Mot de passe refusé".into(),
    }
}

/// Boîte affichée, en haut à gauche. Un clic ouvre la liste des boîtes.
#[component]
pub fn AccountButton() -> Element {
    let mut state = use_context::<State>();
    let shown = state.shown_account();
    let label = shown
        .as_ref()
        .map_or_else(|| "Toutes les boîtes".to_owned(), ToString::to_string);
    rsx! {
        button {
            class: "account-button",
            title: "{label}",
            "aria-label": "Changer de boîte, {label} affichée",
            "aria-expanded": *state.menu_open.read(),
            onclick: move |_| state.menu_open.toggle(),
            if let Some(address) = shown {
                ProviderMark { address }
            } else {
                span { class: "mark plain-mark", Icon { path: TRAY } }
            }
            span { class: "account-label", "{label}" }
            Icon { path: CHEVRON }
        }
    }
}

/// Liste des boîtes, puis l'ajout d'une nouvelle adresse tout en bas.
#[component]
pub fn AccountMenu() -> Element {
    let mut state = use_context::<State>();
    if !*state.menu_open.read() {
        return rsx! {};
    }
    let accounts = state.accounts.read();
    let shown = state.shown_account();
    rsx! {
        div { class: "menu-backdrop", "aria-hidden": "true", onclick: move |_| state.menu_open.set(false) }
        div {
            class: "menu",
            role: "group",
            "aria-label": "Boîtes mail",
            tabindex: "-1",
            onmounted: move |e| async move {
                let _ = e.set_focus(true).await;
            },
            onkeydown: move |e| {
                if e.key() == Key::Escape {
                    state.menu_open.set(false);
                }
            },
            if accounts.len() > 1 {
                button {
                    class: "menu-item",
                    "aria-pressed": shown.is_none(),
                    onclick: move |_| state.show_account(None),
                    span { class: "mark plain-mark", Icon { path: TRAY } }
                    span { class: "menu-text", strong { "Toutes les boîtes" } }
                    if shown.is_none() {
                        Icon { path: CHECK }
                    }
                }
            }
            for (address, status) in accounts.iter().cloned() {
                button {
                    key: "{address}",
                    class: "menu-item",
                    "aria-pressed": shown.as_ref() == Some(&address),
                    onclick: {
                        let address = address.clone();
                        move |_| state.show_account(Some(address.clone()))
                    },
                    ProviderMark { address: address.clone() }
                    span { class: "menu-text",
                        strong { "{address}" }
                        if status != Status::UpToDate {
                            small { "data-problem": status == Status::Refused, "{describe(&status)}" }
                        }
                    }
                    if shown.as_ref() == Some(&address) {
                        Icon { path: CHECK }
                    }
                }
            }
            hr {}
            if !state.is_demo() {
                button {
                    class: "menu-item",
                    onclick: move |_| state.show_pane(Pane::Accounts),
                    span { class: "mark plain-mark", Icon { path: GEAR } }
                    span { class: "menu-text", "Gérer les boîtes" }
                }
            }
            button {
                class: "menu-item",
                onclick: move |_| state.show_pane(Pane::AddAccount),
                span { class: "mark plain-mark", Icon { path: PLUS } }
                span { class: "menu-text", "Ajouter une adresse mail" }
            }
        }
    }
}

#[component]
fn PanelHead(title: &'static str, children: Element) -> Element {
    let mut state = use_context::<State>();
    rsx! {
        main { class: "accounts",
            DragArea {}
            button {
                class: "icon-button back",
                "aria-label": "Retour à la liste",
                onclick: move |_| state.pane.set(Pane::Thread),
                Icon { path: BACK }
            }
            div { class: "accounts-content",
                h2 { "{title}" }
                {children}
            }
        }
    }
}

#[component]
pub fn AddAccount() -> Element {
    rsx! {
        PanelHead { title: "Ajouter une adresse mail", ServiceChoice {} }
    }
}

#[component]
pub fn Accounts() -> Element {
    let state = use_context::<State>();
    rsx! {
        PanelHead { title: "Boîtes mail",
            for (address, status) in state.accounts.read().iter().cloned() {
                Account { key: "{address}", address, status }
            }
            button {
                class: "group action",
                onclick: move |_| state.show_pane(Pane::AddAccount),
                "Ajouter une adresse mail"
            }
        }
    }
}

#[component]
fn Account(address: Address, status: Status) -> Element {
    let state = use_context::<State>();
    let mut confirm = use_signal(|| false);
    let removed = address.clone();
    rsx! {
        section { class: "group account",
            ProviderMark { address: address.clone() }
            div { class: "account-text",
                strong { "{address}" }
                small {
                    "data-problem": matches!(status, Status::Offline(_) | Status::Refused),
                    "{describe(&status)}"
                }
            }
            button {
                class: "capsule destructive",
                onclick: move |_| {
                    if confirm() {
                        state.send(Command::Disconnect(removed.clone()));
                    } else {
                        confirm.set(true);
                    }
                },
                if confirm() { "Confirmer" } else { "Retirer" }
            }
            if confirm() {
                p { "Ses messages quittent cet ordinateur. La boîte d'origine ne change pas." }
            }
            if let Status::Offline(reason) = &status {
                p { "{reason}" }
            }
            if status == Status::Refused {
                ConnectForm { provider: Provider::of(&address), known: address }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Service {
    Known(&'static Provider),
    /// Boîte d'entreprise, domaine personnel ou service moins courant.
    Other,
}

/// Choix du service, puis connexion.
#[component]
fn ServiceChoice() -> Element {
    let mut state = use_context::<State>();
    let mut chosen = use_signal(|| None::<Service>);

    let Some(service) = chosen() else {
        return rsx! {
            div { class: "services",
                for provider in &PROVIDERS[..FEATURED] {
                    button {
                        key: "{provider.id}",
                        class: "service",
                        onclick: move |_| chosen.set(Some(Service::Known(provider))),
                        ProviderMark { provider }
                        span { "{provider.name}" }
                        if provider.access == Access::OwnPage {
                            small { "Bientôt" }
                        }
                    }
                }
                button {
                    class: "service other",
                    onclick: move |_| chosen.set(Some(Service::Other)),
                    span { class: "mark plain-mark", Icon { path: TRAY } }
                    span { class: "menu-text",
                        strong { "Autre boîte" }
                        small { "Entreprise, nom de domaine, autre service" }
                    }
                    Icon { path: FORWARD }
                }
            }
        };
    };

    let provider = match service {
        Service::Known(provider) => Some(provider),
        Service::Other => None,
    };
    rsx! {
        section { class: "group service-form",
            header {
                button {
                    class: "icon-button small",
                    "aria-label": "Choisir un autre service",
                    onclick: move |_| {
                        state.attempt.set(Attempt::Idle);
                        chosen.set(None);
                    },
                    Icon { path: BACK }
                }
                if let Some(provider) = provider {
                    ProviderMark { provider }
                    h3 { "{provider.name}" }
                } else {
                    span { class: "mark plain-mark", Icon { path: TRAY } }
                    h3 { "Autre boîte" }
                }
            }
            if provider.is_some_and(|p| p.access == Access::OwnPage) {
                p { class: "soft",
                    "Outlook, Hotmail et Microsoft 365 se connectent par la page de Microsoft. Cette connexion n'est pas encore prête."
                }
            } else {
                ConnectForm { provider }
            }
        }
    }
}

/// Adresse et mot de passe. Pour une autre boîte, le serveur se trouve seul ou se règle à la main.
#[component]
fn ConnectForm(known: Option<Address>, provider: Option<&'static Provider>) -> Element {
    let mut state = use_context::<State>();
    let mut address = use_signal(|| known.as_ref().map(ToString::to_string).unwrap_or_default());
    let mut password = use_signal(String::new);
    let mut host = use_signal(String::new);
    let mut port = use_signal(|| Security::Tls.usual_port().to_string());
    let mut security = use_signal(|| Security::Tls);
    let mut username = use_signal(String::new);
    let mut manual = use_signal(|| false);
    let mut mistake = use_signal(|| None::<String>);

    use_drop(move || state.attempt.set(Attempt::Idle));
    use_effect(move || {
        if let Attempt::Failed(ConnectError::ServerNeeded(found)) = &*state.attempt.read() {
            if let Some(server) = found {
                host.set(server.host.clone());
                port.set(server.port.to_string());
                security.set(server.security);
            }
            manual.set(true);
        }
    });

    let running = *state.attempt.read() == Attempt::Running;
    let is_known = known.is_some();
    let failure = match &*state.attempt.read() {
        Attempt::Failed(error) => Some(error.clone()),
        _ => None,
    };
    let refused = matches!(failure, Some(ConnectError::Refused { .. }));
    let example = provider
        .and_then(|p| p.domains.first())
        .map_or("nom@entreprise.ch".to_owned(), |d| format!("nom@{d}"));
    let secret = match provider {
        Some(p) if p.access == Access::Bridge => "Mot de passe affiché par Bridge",
        Some(p) if p.page.is_some() => "Mot de passe d'application",
        _ => "Mot de passe",
    };

    let submit = move |e: FormEvent| {
        e.prevent_default();
        if running {
            return;
        }
        let parsed = match Address::parse(&address.read()) {
            Ok(parsed) => parsed,
            Err(reason) => return mistake.set(Some(reason.to_string())),
        };
        if password.read().is_empty() {
            return mistake.set(Some("Écris le mot de passe.".into()));
        }
        let server = if manual() {
            let name = host.read().trim().to_lowercase();
            let login = username.read().trim().to_owned();
            match port.read().trim().parse() {
                Ok(port) if !name.is_empty() => Some(Server {
                    host: name,
                    port,
                    security: security(),
                    username: Some(login).filter(|l| !l.is_empty()),
                }),
                _ => return mistake.set(Some("Écris le serveur et son port.".into())),
            }
        } else if let Some(provider) = provider.filter(|p| !is_known && !p.owns(&parsed)) {
            // Un mot de passe ne part jamais chez un autre service que le sien.
            if let Some(other) = Provider::of(&parsed) {
                return mistake.set(Some(format!(
                    "C'est une adresse {}. Reviens en arrière pour choisir ce service.",
                    other.name
                )));
            }
            provider.server()
        } else {
            None
        };
        mistake.set(None);
        state.attempt.set(Attempt::Running);
        state.send(Command::Connect {
            address: parsed,
            password: Password(password.read().clone()),
            server,
        });
    };

    rsx! {
        form { class: "connect", onsubmit: submit,
            if !is_known {
                input {
                    r#type: "text",
                    inputmode: "email",
                    autocapitalize: "off",
                    autocomplete: "off",
                    spellcheck: "false",
                    placeholder: "{example}",
                    "aria-label": "Adresse mail",
                    onmounted: move |e| async move {
                        let _ = e.set_focus(true).await;
                    },
                    oninput: move |e| {
                        address.set(e.value());
                        mistake.set(None);
                    },
                }
            }
            input {
                r#type: "password",
                autocomplete: "off",
                placeholder: "{secret}",
                "aria-label": "{secret}",
                oninput: move |e| {
                    password.set(e.value());
                    mistake.set(None);
                },
            }
            if let Some(provider) = provider.filter(|_| !refused)
                && let Some(advice) = provider.advice
            {
                p { class: "soft",
                    "{advice} "
                    if let Some(page) = provider.page {
                        a { href: "{page}",
                            if provider.access == Access::Bridge { "Obtenir Bridge" } else { "Le créer" }
                        }
                    }
                }
            }
            if manual() {
                if let Some(ConnectError::ServerNeeded(found)) = &failure {
                    p { class: "soft",
                        if found.is_some() {
                            "Ton domaine annonce ce serveur. Vérifie qu'il est bien celui de ton fournisseur."
                        } else {
                            "Serveur introuvable. Copie ces réglages depuis l'aide de ton fournisseur ou demande-les à ton entreprise."
                        }
                    }
                }
                input {
                    r#type: "text",
                    autocapitalize: "off",
                    spellcheck: "false",
                    placeholder: "Serveur IMAP, par exemple imap.entreprise.ch",
                    "aria-label": "Serveur IMAP",
                    value: "{host}",
                    oninput: move |e| host.set(e.value()),
                }
                div { class: "connect-server",
                    select {
                        "aria-label": "Chiffrement",
                        onchange: move |e| {
                            let next = if e.value() == "starttls" { Security::StartTls } else { Security::Tls };
                            if *port.peek() == security.peek().usual_port().to_string() {
                                port.set(next.usual_port().to_string());
                            }
                            security.set(next);
                        },
                        option { value: "tls", selected: security() == Security::Tls, "SSL/TLS" }
                        option { value: "starttls", selected: security() == Security::StartTls, "STARTTLS" }
                    }
                    input {
                        r#type: "text",
                        inputmode: "numeric",
                        "aria-label": "Port",
                        value: "{port}",
                        oninput: move |e| port.set(e.value()),
                    }
                }
                input {
                    r#type: "text",
                    autocapitalize: "off",
                    spellcheck: "false",
                    placeholder: "Nom d'utilisateur, si ce n'est pas l'adresse",
                    "aria-label": "Nom d'utilisateur, si ce n'est pas l'adresse",
                    oninput: move |e| username.set(e.value()),
                }
            }
            button { class: "capsule prominent", r#type: "submit", disabled: running,
                if running { "Connexion…" } else { "Connecter" }
            }
            if provider.is_none() && !is_known && !manual() {
                button { class: "plain", r#type: "button", onclick: move |_| manual.set(true),
                    "Régler le serveur à la main"
                }
            }
            if let Some(text) = mistake.read().as_ref() {
                p { class: "error", role: "alert", "{text}" }
            } else {
                match failure {
                    Some(ConnectError::Refused { advice, page }) => rsx! {
                        p { class: "error", role: "alert",
                            "{advice} "
                            if let Some(page) = page {
                                a { href: "{page}", "Ouvrir la page" }
                            }
                        }
                    },
                    Some(ConnectError::Other(reason)) => rsx! {
                        p { class: "error", role: "alert", "{reason}" }
                    },
                    Some(ConnectError::ServerNeeded(_)) | None => rsx! {},
                }
            }
        }
    }
}
