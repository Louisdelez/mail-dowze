use dioxus::prelude::*;

/// Ce que la fenêtre native met à disposition de l'interface. Absent dans un navigateur.
#[derive(Clone, Copy, PartialEq)]
pub struct WindowChrome {
    /// Les boutons de la fenêtre sont posés sur la barre latérale (macOS).
    pub overlay_controls: bool,
    pub drag: Callback<()>,
    pub zoom: Callback<()>,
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
