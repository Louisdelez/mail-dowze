use dioxus::prelude::*;
use maildowze_core::provider::{FEATURED, PROVIDERS};
use maildowze_core::{
    Access, Address, Command, ConnectError, OAuth, Password, Provider, RememberedBox, Security,
    Server, Status,
};

use crate::chrome::DragArea;
use crate::chrome::{PhoneRequest, WindowChrome};
use crate::cloud::{CloudSection, server_host};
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
    let mut state = use_context::<State>();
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
            if let Some((version, page)) = state.update.read().clone() {
                p { class: "group update", role: "status",
                    "Mail Dowze {version} est disponible. "
                    a { href: "{page}", "Le télécharger" }
                }
            }
            CloudSection {}
            Settings {}
            label { class: "group field",
                h3 { "Ton nom, tel que les destinataires le voient" }
                input {
                    r#type: "text",
                    placeholder: "Prénom Nom",
                    initial_value: "{state.inbox.peek().preferences().name}",
                    onchange: move |e| state.inbox.write().rename_me(&e.value()),
                }
            }
        }
    }
}

/// Réglages de l'app, à côté des boîtes.
#[component]
fn Settings() -> Element {
    let mut state = use_context::<State>();
    let chrome = try_use_context::<WindowChrome>();
    let settings = state.inbox.read().preferences().settings.clone();
    let mut autostart = use_signal(|| chrome.map(|c| c.autostart.call(None)));
    let mut change = move |apply: fn(&mut maildowze_core::Settings, bool), on: bool| {
        apply(state.inbox.write().settings_mut(), on);
    };
    rsx! {
        section { class: "group settings",
            h3 { "Réglages" }
            Switch {
                label: "Notifications des nouveaux messages",
                on: !settings.quiet,
                toggle: move |on| change(|s, on| s.quiet = !on, on),
            }
            if chrome.is_some() {
                Switch {
                    label: "Recevoir les messages quand la fenêtre est fermée",
                    on: !settings.close_quits,
                    toggle: move |on| change(|s, on| s.close_quits = !on, on),
                }
            }
            if let Some(chrome) = chrome {
                match autostart() {
                    Some(Err(reason)) => rsx! {
                        p { class: "soft", "Ouverture au démarrage indisponible : {reason}" }
                    },
                    Some(Ok(enabled)) => rsx! {
                        Switch {
                            label: "Ouvrir Mail Dowze au démarrage de l'ordinateur",
                            on: enabled,
                            toggle: move |on| autostart.set(Some(chrome.autostart.call(Some(on)))),
                        }
                    },
                    None => rsx! {},
                }
            }
            if let Some(chrome) = chrome {
                Switch {
                    label: "Accès depuis le téléphone",
                    on: settings.phone,
                    toggle: move |on| {
                        change(|s, on| s.phone = on, on);
                        chrome.phone.call(PhoneRequest::Enable { on, lan: settings.phone_lan });
                    },
                }
                if settings.phone {
                    Phone { chrome, lan: settings.phone_lan }
                    Switch {
                        label: "Aussi directement sur le Wi-Fi de la maison",
                        on: settings.phone_lan,
                        toggle: move |lan| {
                            change(|s, lan| s.phone_lan = lan, lan);
                            chrome.phone.call(PhoneRequest::Enable { on: true, lan });
                        },
                    }
                }
            }
            Switch {
                label: "Chercher les nouvelles versions et entreprises vérifiées",
                on: !settings.no_update_check,
                toggle: move |on| change(|s, on| s.no_update_check = !on, on),
            }
        }
    }
}

/// Associer un téléphone : par le compte, de partout, et en option sur le Wi-Fi.
#[component]
fn Phone(chrome: WindowChrome, lan: bool) -> Element {
    let state = use_context::<State>();
    let mut phone = use_signal(|| chrome.phone.call(PhoneRequest::Read));
    let mut copied = use_signal(|| false);
    // Le pont démarre et se connecte au relais un instant après : on relit son état.
    use_future(move || async move {
        loop {
            let pause =
                document::eval("await new Promise((r) => setTimeout(r, 1000)); return true");
            if pause.join::<bool>().await.is_err() {
                return;
            }
            let fresh = chrome.phone.call(PhoneRequest::Read);
            if *phone.peek() != fresh {
                phone.set(fresh);
            }
        }
    });
    let current = phone.read().clone();
    let signed_in = state.cloud.read().info.is_some();
    let short_print: String = current.fingerprint.chars().take(11).collect();
    let host = server_host();
    rsx! {
        div { class: "phone",
            if let Some(error) = &current.error {
                p { class: "error", role: "alert", "{error}" }
            }
            if !signed_in {
                p { class: "soft", "Connecte-toi à ton compte Mail Dowze pour ouvrir tes mails sur ton téléphone, de partout." }
            } else if !current.on {
                p { class: "soft", "Démarrage…" }
            } else {
                p { class: "soft",
                    if current.relay_connected {
                        "Ton téléphone joint cet ordinateur par ton compte, de partout. La connexion est chiffrée de bout en bout : {host} ne peut pas lire tes messages."
                    } else if let Some(error) = &current.relay_error {
                        "Connexion au compte impossible pour l'instant ({error}). Nouvel essai automatique."
                    } else {
                        "Connexion à {host}…"
                    }
                }
                if let (Some(link), Some(qr)) = (&current.link, &current.link_qr) {
                    div { class: "qr", dangerous_inner_html: "{qr}" }
                    p { class: "soft",
                        "Scanne ce code avec l'appareil photo du téléphone, puis connecte-toi avec ton compte. Valable 10 minutes, pour un seul appareil."
                    }
                    button {
                        class: "plain",
                        onclick: {
                            let link = link.clone();
                            move |_| {
                                let link = link.clone();
                                async move {
                                    let text = serde_json::to_string(&link).unwrap_or_default();
                                    let copy = document::eval(&format!(
                                        "await navigator.clipboard.writeText({text}); return true"
                                    ));
                                    copied.set(copy.join::<bool>().await.is_ok());
                                }
                            }
                        },
                        if copied() { "Lien copié" } else { "Copier le lien, pour un autre ordinateur" }
                    }
                } else {
                    button {
                        class: "capsule prominent",
                        disabled: !current.relay_connected,
                        onclick: move |_| {
                            chrome.phone.call(PhoneRequest::NewLink);
                            copied.set(false);
                            phone.set(chrome.phone.call(PhoneRequest::Read));
                        },
                        "Associer un téléphone"
                    }
                }
            }
            if lan && current.lan {
                p { class: "soft",
                    "Sur le même Wi-Fi, ton téléphone peut aussi ouvrir "
                    strong { "{current.address}" }
                    if let Some(code) = &current.code {
                        " avec le code "
                        strong { class: "pairing-code-inline", "{code}" }
                    }
                    ". Il avertira que la connexion n'est pas reconnue : vérifie que l'empreinte commence par "
                    strong { "{short_print}" }
                    "."
                }
                if current.code.is_none() {
                    button {
                        class: "plain",
                        onclick: move |_| {
                            chrome.phone.call(PhoneRequest::NewCode);
                            phone.set(chrome.phone.call(PhoneRequest::Read));
                        },
                        "Code pour le Wi-Fi"
                    }
                }
            }
            if !current.devices.is_empty() {
                ul { class: "devices",
                    for (name , since) in current.devices.iter() {
                        li { "{name} " small { "depuis le {since}" } }
                    }
                }
                button {
                    class: "plain destructive-text",
                    onclick: move |_| {
                        chrome.phone.call(PhoneRequest::ForgetDevices);
                        phone.set(chrome.phone.call(PhoneRequest::Read));
                    },
                    "Retirer l'accès à tous les téléphones"
                }
            }
        }
    }
}

#[component]
fn Switch(label: &'static str, on: bool, toggle: Callback<bool>) -> Element {
    rsx! {
        label { class: "switch-row",
            span { "{label}" }
            input {
                r#type: "checkbox",
                role: "switch",
                checked: on,
                onchange: move |e| toggle.call(e.checked()),
            }
        }
    }
}

#[component]
fn Account(address: Address, status: Status) -> Element {
    let state = use_context::<State>();
    let mut confirm = use_signal(|| false);
    let mut sender_open = use_signal(|| false);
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
            if sender_open() {
                SenderForm { address: address.clone(), done: move |()| sender_open.set(false) }
            } else {
                button { class: "plain", onclick: move |_| sender_open.set(true), "Régler le serveur d'envoi" }
            }
            if status == Status::Refused {
                match Provider::of(&address) {
                    // Accès retiré sur la page du service : on y repasse.
                    Some(provider @ Provider { oauth: Some(oauth), .. }) if oauth.is_ready() => rsx! {
                        PageSignIn { provider, oauth }
                    },
                    provider => rsx! {
                        ConnectForm { provider, known: address }
                    },
                }
            }
        }
    }
}

/// Réglage manuel d'un serveur.
#[derive(Clone, Copy, PartialEq)]
struct ServerInput {
    host: Signal<String>,
    port: Signal<String>,
    security: Signal<Security>,
    is_sender: bool,
}

fn use_server_input(is_sender: bool) -> ServerInput {
    ServerInput {
        host: use_signal(String::new),
        port: use_signal(|| usual_port(is_sender, Security::Tls)),
        security: use_signal(|| Security::Tls),
        is_sender,
    }
}

fn usual_port(is_sender: bool, security: Security) -> String {
    if is_sender {
        security.usual_sender_port()
    } else {
        security.usual_port()
    }
    .to_string()
}

impl ServerInput {
    fn fill(mut self, server: &Server) {
        self.host.set(server.host.clone());
        self.port.set(server.port.to_string());
        self.security.set(server.security);
    }

    fn read(self) -> Option<Server> {
        let host = self.host.peek().trim().to_lowercase();
        let port = self.port.peek().trim().parse().ok()?;
        (!host.is_empty()).then(|| Server {
            host,
            port,
            security: *self.security.peek(),
            username: None,
        })
    }
}

#[component]
fn ServerFields(input: ServerInput, label: &'static str, example: &'static str) -> Element {
    let ServerInput {
        mut host,
        mut port,
        mut security,
        is_sender,
    } = input;
    rsx! {
        input {
            r#type: "text",
            autocapitalize: "off",
            spellcheck: "false",
            placeholder: "{example}",
            "aria-label": "{label}",
            value: "{host}",
            oninput: move |e| host.set(e.value()),
        }
        div { class: "connect-server",
            select {
                "aria-label": "Chiffrement du {label}",
                onchange: move |e| {
                    let next = if e.value() == "starttls" { Security::StartTls } else { Security::Tls };
                    if *port.peek() == usual_port(is_sender, *security.peek()) {
                        port.set(usual_port(is_sender, next));
                    }
                    security.set(next);
                },
                option { value: "tls", selected: security() == Security::Tls, "SSL/TLS" }
                option { value: "starttls", selected: security() == Security::StartTls, "STARTTLS" }
            }
            input {
                r#type: "text",
                inputmode: "numeric",
                "aria-label": "Port du {label}",
                value: "{port}",
                oninput: move |e| port.set(e.value()),
            }
        }
    }
}

/// Change le serveur d'envoi d'une boîte déjà connectée.
#[component]
fn SenderForm(address: Address, done: Callback) -> Element {
    let state = use_context::<State>();
    let input = use_server_input(true);
    rsx! {
        form {
            class: "connect",
            onsubmit: move |e| {
                e.prevent_default();
                if let Some(server) = input.read() {
                    state.send(Command::SetSender(address.clone(), server));
                    done.call(());
                }
            },
            ServerFields { input, label: "Serveur SMTP", example: "Serveur SMTP, par exemple smtp.entreprise.ch" }
            button { class: "capsule prominent", r#type: "submit", "Utiliser ce serveur" }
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
    // Boîte retenue par le compte, à reconnecter : ses réglages sont repris.
    let mut preset = use_signal(|| None::<RememberedBox>);

    let Some(service) = chosen() else {
        let remembered = state.remembered.read().clone();
        return rsx! {
            if !remembered.is_empty() {
                section { class: "group remembered",
                    h3 { "Boîtes de ton compte à reconnecter" }
                    p { class: "soft", "Leurs mots de passe ne sont jamais gardés par ton compte : écris-les une fois sur cet ordinateur." }
                    for entry in remembered {
                        div { key: "{entry.address}", class: "remembered-row",
                            span { class: "grow", "{entry.address}" }
                            button {
                                class: "capsule",
                                onclick: {
                                    let entry = entry.clone();
                                    move |_| {
                                        let provider = PROVIDERS.iter().find(|p| p.id == entry.service);
                                        chosen.set(Some(provider.map_or(Service::Other, Service::Known)));
                                        preset.set(Some(entry.clone()));
                                    }
                                },
                                "Reconnecter"
                            }
                            button {
                                class: "plain destructive-text",
                                "aria-label": "Oublier {entry.address}",
                                onclick: {
                                    let address = entry.address.clone();
                                    move |_| state.send(Command::ForgetRemembered(address.clone()))
                                },
                                "Oublier"
                            }
                        }
                    }
                }
            }
            div { class: "services",
                for provider in &PROVIDERS[..FEATURED] {
                    button {
                        key: "{provider.id}",
                        class: "service",
                        onclick: move |_| chosen.set(Some(Service::Known(provider))),
                        ProviderMark { provider }
                        span { "{provider.name}" }
                        if matches!(provider.access, Access::OwnPage(_))
                            && !provider.oauth.is_some_and(OAuth::is_ready)
                        {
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
                        preset.set(None);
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
            match provider {
                Some(provider @ Provider { oauth: Some(oauth), .. }) if oauth.is_ready() => rsx! {
                    PageSignIn { provider, oauth }
                },
                Some(Provider { access: Access::OwnPage(_), .. }) => rsx! {
                    p { class: "soft",
                        "Outlook, Hotmail et Microsoft 365 se connectent par la page de Microsoft. Cette version de Mail Dowze n'y est pas encore enregistrée."
                    }
                },
                _ => rsx! {
                    ConnectForm { provider, preset: preset() }
                },
            }
        }
    }
}

/// Connexion par la page du service : l'app ne voit jamais le mot de passe du compte.
#[component]
fn PageSignIn(provider: &'static Provider, oauth: &'static OAuth) -> Element {
    let mut state = use_context::<State>();
    let mut with_password = use_signal(|| false);
    use_drop(move || {
        if matches!(
            *state.attempt.peek(),
            Attempt::InBrowser(_) | Attempt::Running
        ) {
            state.send(Command::StopAuthorizing);
        }
        state.attempt.set(Attempt::Idle);
    });
    if with_password() {
        return rsx! {
            ConnectForm { provider: Some(provider) }
        };
    }
    let attempt = state.attempt.read().clone();
    let start = move |_| {
        state.attempt.set(Attempt::Running);
        state.send(Command::Authorize(oauth.id.to_owned()));
    };
    rsx! {
        div { class: "connect",
            match attempt {
                Attempt::InBrowser(url) => rsx! {
                    p { class: "soft", role: "status",
                        "Termine la connexion dans ton navigateur. Mail Dowze reçoit seulement l'accès à tes mails, jamais ton mot de passe."
                    }
                    a { class: "capsule", href: "{url}", "Rouvrir la page de {oauth.name}" }
                    button {
                        class: "plain",
                        r#type: "button",
                        onclick: move |_| {
                            state.send(Command::StopAuthorizing);
                            state.attempt.set(Attempt::Idle);
                        },
                        "Annuler"
                    }
                },
                _ => rsx! {
                    p { class: "soft",
                        "La page de {oauth.name} s'ouvre dans ton navigateur. Tu t'y connectes comme d'habitude, puis tu reviens ici."
                    }
                    button {
                        class: "capsule prominent",
                        r#type: "button",
                        disabled: attempt == Attempt::Running,
                        onclick: start,
                        if attempt == Attempt::Running { "Ouverture…" } else { "Continuer avec {oauth.name}" }
                    }
                    if let Attempt::Failed(error) = &attempt {
                        p { class: "error", role: "alert",
                            match error {
                                ConnectError::Other(reason) => reason.clone(),
                                _ => "La connexion n'a pas abouti.".to_owned(),
                            }
                        }
                    }
                    if matches!(provider.access, Access::Password(..)) {
                        button {
                            class: "plain",
                            r#type: "button",
                            onclick: move |_| {
                                state.attempt.set(Attempt::Idle);
                                with_password.set(true);
                            },
                            "Utiliser plutôt un mot de passe d'application"
                        }
                    }
                },
            }
        }
    }
}

/// Adresse et mot de passe. Pour une autre boîte, le serveur se trouve seul ou se règle à la main.
#[component]
fn ConnectForm(
    known: Option<Address>,
    provider: Option<&'static Provider>,
    preset: Option<RememberedBox>,
) -> Element {
    let mut state = use_context::<State>();
    let mut address = use_signal(|| {
        known
            .as_ref()
            .or(preset.as_ref().map(|p| &p.address))
            .map(ToString::to_string)
            .unwrap_or_default()
    });
    let mut password = use_signal(String::new);
    let receiver = use_server_input(false);
    let sender = use_server_input(true);
    let mut username = use_signal(String::new);
    let mut manual = use_signal(|| false);
    let mut mistake = use_signal(|| None::<String>);

    use_drop(move || state.attempt.set(Attempt::Idle));
    // Boîte reprise du compte : ses serveurs réglés à la main reviennent.
    let restored = preset.clone();
    use_hook(move || {
        if provider.is_none()
            && let Some(entry) = restored
            && let Some(server) = &entry.server
        {
            receiver.fill(server);
            if let Some(out) = &entry.sender {
                sender.fill(out);
            }
            if let Some(login) = &server.username {
                username.set(login.clone());
            }
            manual.set(true);
        }
    });
    use_effect(move || {
        if let Attempt::Failed(ConnectError::ServerNeeded(found)) = &*state.attempt.read() {
            if let Some(server) = found {
                receiver.fill(server);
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
            let login = username.read().trim().to_owned();
            match receiver.read() {
                Some(server) => Some(Server {
                    username: Some(login).filter(|l| !l.is_empty()),
                    ..server
                }),
                None => return mistake.set(Some("Écris le serveur et son port.".into())),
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
            sender: sender.read().filter(|_| manual()),
        });
    };

    rsx! {
        form { class: "connect", onsubmit: submit,
            if !is_known {
                input {
                    r#type: "text",
                    initial_value: "{address.peek()}",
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
                ServerFields {
                    input: receiver,
                    label: "Serveur IMAP",
                    example: "Serveur IMAP, par exemple imap.entreprise.ch",
                }
                ServerFields {
                    input: sender,
                    label: "Serveur SMTP",
                    example: "Serveur SMTP, trouvé tout seul si tu laisses vide",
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
