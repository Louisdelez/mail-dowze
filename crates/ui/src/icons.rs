use std::hash::{DefaultHasher, Hash, Hasher};

use dioxus::prelude::*;
use maildowze_core::{Address, ConversationKey, Kind, Provider};

#[component]
pub fn Icon(path: &'static str) -> Element {
    rsx! {
        svg {
            class: "icon",
            view_box: "0 0 24 24",
            fill: "none",
            stroke: "currentColor",
            stroke_width: "1.7",
            stroke_linecap: "round",
            stroke_linejoin: "round",
            "aria-hidden": "true",
            path { d: path }
        }
    }
}

pub const PLUS: &str = "M12 5v14M5 12h14";
pub const COMPOSE: &str = "M12.5 4.5H7.8A3.3 3.3 0 0 0 4.5 7.8v8.4a3.3 3.3 0 0 0 3.3 3.3h8.4a3.3 3.3 0 0 0 3.3-3.3v-4.7M18.3 3.8a1.35 1.35 0 0 1 1.9 1.9l-7.9 7.9-2.6.7.7-2.6z";
pub const CHEVRON: &str = "M7 10l5 5 5-5";
pub const CHECK: &str = "M5.5 12.5l4.2 4.2 8.8-9.4";
pub const TRAY: &str = "M4.5 13.5l2.2-7a2 2 0 0 1 1.9-1.4h6.8a2 2 0 0 1 1.9 1.4l2.2 7v3.4a2 2 0 0 1-2 2H6.5a2 2 0 0 1-2-2zM4.5 13.5h4.2l1.2 2.2h4.2l1.2-2.2h4.2";
pub const GEAR: &str = "M4.5 8h8.5M17 8h2.5M4.5 16H7M11 16h8.5M15 10a2 2 0 1 0 0-4 2 2 0 0 0 0 4zM9 18a2 2 0 1 0 0-4 2 2 0 0 0 0 4z";
pub const SEARCH: &str = "M10.5 17a6.5 6.5 0 1 0 0-13 6.5 6.5 0 0 0 0 13zM15.3 15.3L20 20";
pub const BACK: &str = "M14.5 5l-7 7 7 7";
pub const FORWARD: &str = "M9.5 5l7 7-7 7";
pub const CLOSE: &str = "M6.5 6.5l11 11M17.5 6.5l-11 11";
pub const REMOVE: &str = "M6 12h12";
pub const SEND: &str = "M12 18.5v-13M6.5 11L12 5.5l5.5 5.5";
pub const TRASH: &str = "M5 7h14M10 7V5.2a1.2 1.2 0 0 1 1.2-1.2h1.6A1.2 1.2 0 0 1 14 5.2V7M6.8 7l.8 11a2 2 0 0 0 2 1.8h4.8a2 2 0 0 0 2-1.8l.8-11M10.3 11v5M13.7 11v5";
pub const MIC: &str =
    "M12 14.5a3 3 0 0 0 3-3v-5a3 3 0 1 0-6 0v5a3 3 0 0 0 3 3zM6 11.5a6 6 0 0 0 12 0M12 17.5v3";
pub const REPLY: &str = "M10 6L4.5 11.5 10 17M5 11.5h8.5a6 6 0 0 1 6 6v.5";
pub const PEOPLE: &str = "M9 11.5a3.2 3.2 0 1 0 0-6.4 3.2 3.2 0 0 0 0 6.4zM3.5 19c.3-3.2 2.5-5 5.500-5s5.2 1.800 5.500 5M15.500 11.300a2.800 2.800 0 1 0-1-5.400M16.500 14.200c2.300.300 3.800 2 4 4.800";
pub const FILE: &str = "M13.5 3.5H7.8a2.3 2.3 0 0 0-2.3 2.3v12.4a2.3 2.3 0 0 0 2.3 2.3h8.4a2.3 2.3 0 0 0 2.3-2.3V8.5zM13.5 3.5v5h5";
pub const SHIELD: &str =
    "M12 3.5l7 2.6v5.2c0 4.3-2.9 7.6-7 9.2-4.1-1.6-7-4.9-7-9.2V6.1zM12 8.5v4M12 15.4v.1";
pub const BUBBLES: &str = "M10 4c4 0 7 2.5 7 5.8s-3 5.8-7 5.8c-.8 0-1.5-.1-2.2-.3L4.5 17l.8-3.1C3.9 12.9 3 11.4 3 9.8 3 6.5 6 4 10 4zM18.7 10.5c1.4.9 2.3 2.3 2.3 3.9 0 1.3-.7 2.5-1.7 3.4l.6 2.2-2.6-1.2c-2.4.6-4.9-.1-6.3-1.5";

/// Pastille bleue des comptes certifiés.
#[component]
pub fn Badge() -> Element {
    rsx! {
        svg {
            class: "badge",
            view_box: "0 0 24 24",
            role: "img",
            "aria-label": "Compte certifié",
            path {
                fill: "var(--badge)",
                d: "M12 1.2l2.8 2 3.4-.1 1 3.3 2.8 1.9-1.1 3.2 1.1 3.3-2.8 1.9-1 3.3-3.4-.1-2.8 2-2.8-2-3.4.1-1-3.3L2 14.8l1.1-3.3L2 8.3l2.8-1.9 1-3.3 3.4.1z",
            }
            path {
                fill: "none",
                stroke: "var(--badge-check, #fff)",
                stroke_width: "2.2",
                stroke_linecap: "round",
                stroke_linejoin: "round",
                d: "M7.8 11.8l2.9 2.9 5.5-5.8",
            }
        }
    }
}

/// Rond pour une personne, carré arrondi pour une entreprise.
#[component]
pub fn Avatar(id: ConversationKey, title: String, kind: Kind) -> Element {
    let mut hasher = DefaultHasher::new();
    id.hash(&mut hasher);
    let tone = hasher.finish() % 6;
    let initial: String = title.chars().take(1).collect();
    rsx! {
        span {
            class: "avatar",
            "data-tone": "{tone}",
            "data-company": kind == Kind::Company,
            "aria-hidden": "true",
            if kind == Kind::Group {
                Icon { path: PEOPLE }
            } else {
                "{initial}"
            }
        }
    }
}

/// Logo du service d'une boîte, ou l'initiale de son domaine.
#[component]
pub fn ProviderMark(address: Option<Address>, provider: Option<&'static Provider>) -> Element {
    let provider = provider.or_else(|| address.as_ref().and_then(Provider::of));
    let letter = |text: String, fill: &'static str, size: &'static str| {
        rsx! {
            rect { width: "48", height: "48", fill }
            text {
                x: "24",
                y: "25",
                fill: "#fff",
                text_anchor: "middle",
                dominant_baseline: "central",
                font_weight: "700",
                font_size: size,
                "{text}"
            }
        }
    };
    let drawing = match provider.map(|p| p.id) {
        Some("gmail") => rsx! {
            rect { width: "48", height: "48", fill: "#fff" }
            g { transform: "translate(6 6) scale(.75)",
                path { fill: "#ffc107", d: "M43.611 20.083H42V20H24v8h11.303c-1.649 4.657-6.08 8-11.303 8-6.627 0-12-5.373-12-12s5.373-12 12-12c3.059 0 5.842 1.154 7.961 3.039l5.657-5.657C34.046 6.053 29.268 4 24 4 12.955 4 4 12.955 4 24s8.955 20 20 20 20-8.955 20-20c0-1.341-.138-2.65-.389-3.917z" }
                path { fill: "#ff3d00", d: "M6.306 14.691l6.571 4.819C14.655 15.108 18.961 12 24 12c3.059 0 5.842 1.154 7.961 3.039l5.657-5.657C34.046 6.053 29.268 4 24 4 16.318 4 9.656 8.337 6.306 14.691z" }
                path { fill: "#4caf50", d: "M24 44c5.166 0 9.86-1.977 13.409-5.192l-6.19-5.238C29.211 35.091 26.715 36 24 36c-5.202 0-9.619-3.317-11.283-7.946l-6.522 5.025C9.505 39.556 16.227 44 24 44z" }
                path { fill: "#1976d2", d: "M43.611 20.083H42V20H24v8h11.303c-.792 2.237-2.231 4.166-4.087 5.571l6.19 5.238C36.971 39.205 44 34 44 24c0-1.341-.138-2.65-.389-3.917z" }
            }
        },
        Some("outlook") => rsx! {
            rect { width: "48", height: "48", fill: "#fff" }
            path { fill: "#f25022", d: "M12 12h11v11H12z" }
            path { fill: "#7fba00", d: "M25 12h11v11H25z" }
            path { fill: "#00a4ef", d: "M12 25h11v11H12z" }
            path { fill: "#ffb900", d: "M25 25h11v11H25z" }
        },
        Some("icloud") => rsx! {
            rect { width: "48", height: "48", fill: "#fff" }
            path { fill: "#2f8ff7", d: "M15 34.5a7.2 7.2 0 0 1-.8-14.3A10.2 10.2 0 0 1 33.6 18 8.4 8.4 0 0 1 33 34.5z" }
        },
        Some("yahoo") => letter("Y!".into(), "#6001d2", "24"),
        Some("proton") => letter("P".into(), "#6d4aff", "27"),
        Some("infomaniak") => letter("i".into(), "#0098ff", "30"),
        Some("gmx" | "gmx-com") => letter("GMX".into(), "#1c449b", "17"),
        Some("bluewin") => letter("b".into(), "#0b4fc4", "30"),
        Some("orange") => letter("O".into(), "#f16e00", "27"),
        _ => {
            let initial = address
                .as_ref()
                .and_then(|a| a.domain().chars().next())
                .map(|c| c.to_uppercase().to_string())
                .unwrap_or_default();
            letter(initial, "#6f7887", "27")
        }
    };
    rsx! {
        svg { class: "mark", view_box: "0 0 48 48", "aria-hidden": "true", {drawing} }
    }
}
