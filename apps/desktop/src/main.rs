#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod system;

use dioxus::desktop::{Config, LogicalSize, WindowBuilder, WindowCloseBehaviour, window};
use dioxus::prelude::*;
use maildowze_mail::Vault;
use maildowze_ui::{Backend, WindowChrome};

/// Argument donné au lancement automatique : l'app démarre en fond, sans fenêtre.
pub const IN_BACKGROUND: &str = "--en-fond";

fn main() {
    let data = config().data;
    // Déjà ouverte : elle montre sa fenêtre, et ce lancement s'arrête là.
    let Some(instance) = system::Instance::claim(&data) else {
        return;
    };
    let hidden = std::env::args().any(|a| a == IN_BACKGROUND);
    let config = Config::new()
        .with_window(window_builder().with_visible(!hidden))
        .with_close_behaviour(WindowCloseBehaviour::WindowHides)
        .with_custom_head(format!("<style>{}</style>", maildowze_ui::STYLE));

    LaunchBuilder::desktop()
        .with_cfg(config)
        .with_context(instance)
        .launch(Root);
}

#[component]
fn Root() -> Element {
    let tray = system::use_tray();
    use_context_provider(|| WindowChrome {
        overlay_controls: cfg!(target_os = "macos"),
        drag: Callback::new(|()| window().drag()),
        zoom: Callback::new(|()| window().toggle_maximized()),
        notify: Callback::new(system::notify),
        autostart: Callback::new(system::autostart),
        phone: Callback::new(system::phone),
        stay_open: Callback::new(move |stay: bool| {
            // Sans icône dans la barre, une fenêtre cachée ne se retrouverait plus.
            let hides = stay && (cfg!(target_os = "macos") || tray);
            window().set_close_behavior(if hides {
                WindowCloseBehaviour::WindowHides
            } else {
                WindowCloseBehaviour::WindowCloses
            });
        }),
    });
    system::use_show_requests();
    use_context_provider(connect_backend);
    #[cfg(target_os = "macos")]
    use_hook(center_window_controls);

    rsx! {
        maildowze_ui::App {}
    }
}

/// Démarre le travail de fond et le relie à l'interface.
fn connect_backend() -> Backend {
    let (sender, events) = futures_channel::mpsc::unbounded();
    let commands = maildowze_mail::start(config(), move |event| {
        system::observe(&event);
        // L'interface est fermée : plus personne à prévenir.
        let _ = sender.unbounded_send(event);
    });
    system::remember_commands(commands.clone());
    #[cfg(debug_assertions)]
    trial::connect(&commands);
    let send = Callback::new(move |command| {
        system::observe_command(&command);
        let _ = commands.send(command);
    });
    Backend::new(send, events)
}

const NAME: &str = "Mail Dowze";

fn config() -> maildowze_mail::Config {
    let home = dirs::home_dir().unwrap_or_default();
    let config = maildowze_mail::Config {
        data: dirs::data_dir().unwrap_or_else(|| home.clone()).join(NAME),
        downloads: dirs::download_dir().unwrap_or_else(|| home.join("Downloads")),
        vault: Vault::System(NAME.into()),
        extra_authorities: Vec::new(),
    };
    // Pour les essais : données à part et serveur local, sans toucher à la vraie boîte.
    #[cfg(debug_assertions)]
    let config = match std::env::var_os("MAIL_DOWZE_DATA") {
        Some(data) => maildowze_mail::Config {
            data: data.clone().into(),
            downloads: std::path::Path::new(&data).join("telechargements"),
            vault: match trial::accounts() {
                Some(_) => Vault::Memory(Default::default()),
                None => Vault::System(format!("{NAME} essai")),
            },
            extra_authorities: std::env::var_os("MAIL_DOWZE_EXTRA_CA")
                .map(|path| maildowze_mail::read_authorities(path.as_ref()))
                .unwrap_or_default(),
        },
        None => config,
    };
    config
}

/// Essais avec de fausses boîtes, connectées au démarrage. Absent de la version finale.
#[cfg(debug_assertions)]
mod trial {
    use maildowze_core::{Address, Command, Password, Security, Server};
    use tokio::sync::mpsc::UnboundedSender;

    /// Fichier de lignes « adresse mot-de-passe serveur port tls|starttls port-envoi [nom] ».
    pub fn accounts() -> Option<String> {
        std::env::var_os("MAIL_DOWZE_DATA")?;
        std::fs::read_to_string(std::env::var_os("MAIL_DOWZE_CONNECT")?).ok()
    }

    pub fn connect(commands: &UnboundedSender<Command>) {
        for line in accounts().unwrap_or_default().lines() {
            let fields: Vec<&str> = line.split_whitespace().collect();
            let [
                address,
                password,
                host,
                port,
                security,
                sender,
                username @ ..,
            ] = fields.as_slice()
            else {
                continue;
            };
            let (Ok(address), Ok(port), Ok(sender)) =
                (Address::parse(address), port.parse(), sender.parse())
            else {
                continue;
            };
            let _ = commands.send(Command::Connect {
                address,
                password: Password((*password).to_owned()),
                server: Some(Server {
                    host: (*host).to_owned(),
                    port,
                    security: if *security == "starttls" {
                        Security::StartTls
                    } else {
                        Security::Tls
                    },
                    username: username.first().map(|name| (*name).to_owned()),
                }),
                sender: Some(Server {
                    port: sender,
                    ..Server::secure(host)
                }),
            });
        }
    }
}

/// Place les boutons de la fenêtre dans l'en-tête de la barre latérale.
#[cfg(target_os = "macos")]
fn center_window_controls() {
    use dioxus::desktop::LogicalPosition;
    use dioxus::desktop::wry::WebViewExtMacOS;
    // Sans effet sur le reste de l'app : au pire, les boutons restent à leur place habituelle.
    let _ = window()
        .webview
        .set_traffic_light_inset(LogicalPosition::new(22.0, 32.0));
}

fn window_builder() -> WindowBuilder {
    let window = WindowBuilder::new()
        .with_title("Mail Dowze")
        .with_inner_size(LogicalSize::new(1120.0, 740.0))
        .with_min_inner_size(LogicalSize::new(360.0, 520.0));

    // Pour vérifier les deux apparences sans changer celle du système.
    #[cfg(debug_assertions)]
    let window = {
        use dioxus::desktop::tao::window::Theme;
        match std::env::var("MAIL_DOWZE_THEME").as_deref() {
            Ok("light") => window.with_theme(Some(Theme::Light)),
            Ok("dark") => window.with_theme(Some(Theme::Dark)),
            _ => window,
        }
    };

    // Comme les apps Apple : le contenu occupe toute la fenêtre, sans barre de titre.
    #[cfg(target_os = "macos")]
    let window = {
        use dioxus::desktop::tao::platform::macos::WindowBuilderExtMacOS;
        window
            .with_titlebar_transparent(true)
            .with_title_hidden(true)
            .with_fullsize_content_view(true)
    };

    window
}
