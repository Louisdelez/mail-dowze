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
