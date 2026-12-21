use dioxus::prelude::*;

/// Ce que la fenêtre native met à disposition de l'interface. Absent dans un navigateur.
#[derive(Clone, Copy, PartialEq)]
pub struct WindowChrome {
    /// Les boutons de la fenêtre sont posés sur la barre latérale (macOS).
    pub overlay_controls: bool,
    pub drag: Callback<()>,
    pub zoom: Callback<()>,
    /// Montre une notification du système, si la fenêtre ne montre pas déjà ce message.
    pub notify: Callback<Notice>,
    /// Ouverture au démarrage de l'ordinateur : `None` la lit, `Some` la change.
    pub autostart: Callback<Option<bool>, Result<bool, String>>,
    /// Fermer la fenêtre la cache (`true`) ou quitte l'app.
    pub stay_open: Callback<bool>,
    /// Accès depuis le téléphone.
    pub phone: Callback<PhoneRequest, PhoneState>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PhoneRequest {
    Read,
    /// Accès allumé ou non ; `lan` : aussi directement sur le Wi-Fi.
    Enable {
        on: bool,
        lan: bool,
    },
    /// Code d'association pour le Wi-Fi.
    NewCode,
    /// Lien d'association par le compte (QR code).
    NewLink,
    ForgetDevices,
}

/// Ce que montre le réglage « Accès depuis le téléphone ».
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PhoneState {
    pub on: bool,
    /// Accès par le compte : il faut être connecté.
    pub relay: bool,
    pub relay_connected: bool,
    /// Lien d'association par le compte, et son QR code.
    pub link: Option<String>,
    pub link_qr: Option<String>,
    pub relay_error: Option<String>,
    /// Accès direct sur le Wi-Fi.
    pub lan: bool,
    /// Adresse à ouvrir sur le téléphone, sur le Wi-Fi.
    pub address: String,
    pub code: Option<String>,
    /// QR code (SVG) de l'adresse, avec le code quand il y en a un.
    pub qr: Option<String>,
    pub fingerprint: String,
    /// Nom et date d'association de chaque téléphone.
    pub devices: Vec<(String, String)>,
    pub error: Option<String>,
}

/// Nouveau message à signaler.
#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    pub title: String,
    pub body: String,
    /// La conversation est celle ouverte dans la fenêtre.
    pub is_shown: bool,
}

/// Zone vide d'un en-tête : elle déplace la fenêtre, comme une barre de titre.
#[component]
pub fn DragArea() -> Element {
    let Some(chrome) = try_use_context::<WindowChrome>().filter(|c| c.overlay_controls) else {
        return rsx! {};
    };
    rsx! {
        div {
            class: "drag-area",
            "aria-hidden": "true",
            onmousedown: move |_| chrome.drag.call(()),
            ondoubleclick: move |_| chrome.zoom.call(()),
        }
    }
}
