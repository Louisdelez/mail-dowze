//! Écrans de Mail Dowze, partagés entre l'app native et la future PWA.

mod accounts;
mod app;
mod backend;
mod chrome;
mod cloud;
mod composer;
mod format;
mod icons;
mod new_message;
mod profile;
mod recorder;
mod sidebar;
mod state;
mod thread;

pub use app::App;
pub use backend::Backend;
pub use chrome::{Notice, PhoneRequest, PhoneState, WindowChrome};

/// Feuille de style unique, à placer dans l'en-tête de la page.
pub const STYLE: &str = include_str!("../assets/style.css");
