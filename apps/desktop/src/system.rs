//! Ce que l'app fait avec le système : notifications, icône de la barre, ouverture au démarrage,
//! et une seule app ouverte à la fois.

use std::fs::{File, TryLockError};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::time::Duration;

use dioxus::desktop::window;
use dioxus::prelude::*;
use maildowze_bridge::Bridge;
use maildowze_core::{Command, Event};
use maildowze_ui::{Notice, PhoneRequest, PhoneState};
use tokio::sync::mpsc::UnboundedSender;

/// L'app ouverte sur cet ordinateur. Un second lancement lui demande de se montrer.
#[derive(Clone)]
pub struct Instance {
    listener: std::sync::Arc<TcpListener>,
    /// Verrou gardé tant que l'app tourne.
    _lock: std::sync::Arc<File>,
}

/// Ce qu'un second lancement envoie : rien de plus qu'une demande d'affichage.
const SHOW: &[u8] = b"montrer";

impl Instance {
    /// Prend la place de l'app ouverte, ou lui demande de se montrer et renvoie `None`.
    pub fn claim(data: &Path) -> Option<Self> {
        let _ = std::fs::create_dir_all(data);
        let opened = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(data.join("ouverte.lock"));
        let Ok(lock) = opened else {
            // Sans dossier de données, l'app dira elle-même ce qui ne va pas.
            return Some(Self::alone(None));
        };
        match lock.try_lock() {
            Ok(()) => Some(Self::alone(Some((lock, data)))),
            Err(TryLockError::WouldBlock) => {
                let port = std::fs::read_to_string(data.join("ouverte.port")).unwrap_or_default();
                if let Ok(port) = port.trim().parse::<u16>()
                    && let Ok(mut other) = TcpStream::connect_timeout(
                        &([127, 0, 0, 1], port).into(),
                        Duration::from_secs(2),
                    )
                {
                    let _ = other.write_all(SHOW);
                }
                None
            }
            Err(TryLockError::Error(_)) => Some(Self::alone(None)),
        }
    }

    fn alone(held: Option<(File, &Path)>) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("port local");
        let lock = match held {
            Some((mut lock, data)) => {
                if let Ok(address) = listener.local_addr() {
                    let _ = std::fs::write(data.join("ouverte.port"), address.port().to_string());
                }
                let _ = lock.flush();
                lock
            }
            None => tempfile_lock(),
        };
        Self {
            listener: std::sync::Arc::new(listener),
            _lock: std::sync::Arc::new(lock),
        }
    }
}

fn tempfile_lock() -> File {
    File::open(std::env::current_exe().unwrap_or_default()).unwrap_or_else(|_| {
        File::open(if cfg!(windows) { "NUL" } else { "/dev/null" }).expect("fichier vide")
    })
}

/// Montre la fenêtre quand l'app est relancée, ou quand on clique sur son icône du Dock.
pub fn use_show_requests() {
    let instance = use_context::<Instance>();
    use_hook(move || {
        let (sender, mut requests) = futures_channel::mpsc::unbounded::<()>();
        let listener = instance.listener.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut stream = stream;
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let mut asked = [0; SHOW.len()];
                if stream.read_exact(&mut asked).is_ok() && asked == SHOW {
                    let _ = sender.unbounded_send(());
                }
            }
        });
        spawn(async move {
            use futures_util::StreamExt;
            while requests.next().await.is_some() {
                show();
            }
        });
    });
    #[cfg(target_os = "macos")]
    dioxus::desktop::use_wry_event_handler(|event, _| {
        if let dioxus::desktop::tao::event::Event::Reopen { .. } = event {
            show();
        }
    });
}

pub fn show() {
    let window = window();
    window.set_visible(true);
    window.set_minimized(false);
    window.set_focus();
}

/// Icône dans la barre des tâches (Windows) ou la zone de notification (Linux), avec « Ouvrir »
/// et « Quitter ». Sur Mac, le Dock fait déjà ce travail. Renvoie `false` si elle manque.
pub fn use_tray() -> bool {
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    {
        use dioxus::desktop::trayicon::menu::{Menu, MenuEvent, MenuItem};
        use dioxus::desktop::trayicon::{TrayIconBuilder, TrayIconEvent};
        let tray = use_hook(|| {
            let open = MenuItem::with_id("ouvrir", "Ouvrir Mail Dowze", true, None);
            let quit = MenuItem::with_id("quitter", "Quitter", true, None);
            let menu = Menu::new();
            menu.append_items(&[&open, &quit]).ok()?;
            let icon = dioxus::desktop::trayicon::Icon::from_rgba(icon_pixels(), 32, 32).ok()?;
            // Sans zone de notification (certains bureaux Linux), l'app se ferme normalement.
            let built = TrayIconBuilder::new()
                .with_menu(Box::new(menu))
                .with_tooltip("Mail Dowze")
                .with_icon(icon)
                .build()
                .ok()?;
            Some(std::rc::Rc::new(built))
        });
        dioxus::desktop::use_tray_menu_event_handler(|event: &MenuEvent| {
            match event.id().0.as_str() {
                "ouvrir" => show(),
                "quitter" => std::process::exit(0),
                _ => {}
            }
        });
        dioxus::desktop::use_tray_icon_event_handler(|event: &TrayIconEvent| {
            if let TrayIconEvent::DoubleClick { .. } = event {
                show();
            }
        });
        tray.is_some()
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    false
}

/// Bulle bleue, dessinée ici pour ne dépendre d'aucun fichier.
#[cfg(any(target_os = "windows", target_os = "linux"))]
fn icon_pixels() -> Vec<u8> {
    let mut pixels = Vec::with_capacity(32 * 32 * 4);
    for y in 0..32 {
        for x in 0..32 {
            let (dx, dy) = (x as f32 - 15.5, y as f32 - 14.5);
            let inside = dx * dx / 196.0 + dy * dy / 156.0 <= 1.0
                || (x < 10 && y > 20 && y < 29 && x + y > 26);
            pixels.extend_from_slice(if inside {
                &[10, 132, 255, 255]
            } else {
                &[0, 0, 0, 0]
            });
        }
    }
    pixels
}

/// Notification du système pour un nouveau message, sauf s'il est déjà sous les yeux.
pub fn notify(notice: Notice) {
    let window = window();
    if notice.is_shown && window.is_visible() && window.is_focused() {
        return;
    }
    // L'envoi peut attendre le système : jamais sur le fil de l'interface.
    std::thread::spawn(move || {
        #[cfg(target_os = "macos")]
        {
            static IDENTITY: std::sync::Once = std::sync::Once::new();
            IDENTITY.call_once(|| {
                let _ = notify_rust::set_application(bundle_identifier());
            });
        }
        let _ = notify_rust::Notification::new()
            .appname("Mail Dowze")
            .summary(&notice.title)
            .body(&notice.body)
            .show();
    });
}

#[cfg(target_os = "macos")]
fn bundle_identifier() -> &'static str {
    // L'app d'essai a son identité à elle, pour ne pas se mélanger avec la vraie.
    if cfg!(debug_assertions) && std::env::var_os("MAIL_DOWZE_DATA").is_some() {
        "ch.dowze.mail.essai"
    } else {
        "ch.dowze.mail"
    }
}

/// Ouverture au démarrage de l'ordinateur, en fond. `None` lit l'état, `Some` le change.
pub fn autostart(wanted: Option<bool>) -> Result<bool, String> {
    let path = std::env::current_exe().map_err(|e| e.to_string())?;
    let launcher = auto_launch::AutoLaunchBuilder::new()
        .set_app_name(if cfg!(debug_assertions) {
            "Mail Dowze essai"
        } else {
            "Mail Dowze"
        })
        .set_app_path(&path.to_string_lossy())
        .set_args(&[crate::IN_BACKGROUND])
        .build()
        .map_err(|e| e.to_string())?;
    match wanted {
        Some(true) => launcher.enable().map_err(|e| e.to_string())?,
        Some(false) => launcher.disable().map_err(|e| e.to_string())?,
        None => {}
    }
    launcher.is_enabled().map_err(|e| e.to_string())
}

/// Pont du téléphone, quand il est allumé.
static BRIDGE: std::sync::Mutex<Option<Bridge>> = std::sync::Mutex::new(None);
static COMMANDS: std::sync::OnceLock<UnboundedSender<Command>> = std::sync::OnceLock::new();

fn bridge() -> std::sync::MutexGuard<'static, Option<Bridge>> {
    BRIDGE.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn remember_commands(commands: UnboundedSender<Command>) {
    let _ = COMMANDS.set(commands);
}

/// Compte de cet ordinateur, pour le relais du téléphone.
static ACCOUNT: std::sync::Mutex<Option<maildowze_core::AccountInfo>> = std::sync::Mutex::new(None);

/// Le pont suit ce que le moteur annonce.
pub fn observe(event: &Event) {
    if let Event::Account(info) = event {
        *ACCOUNT.lock().unwrap_or_else(|e| e.into_inner()) = info.clone();
        if let Some(bridge) = bridge().as_mut() {
            follow_account(bridge);
        }
    }
    if let Some(bridge) = bridge().as_ref() {
        bridge.observe(event);
    }
}

/// … et ce que l'interface décide.
pub fn observe_command(command: &Command) {
    if let Some(bridge) = bridge().as_ref() {
        bridge.observe_command(command);
    }
}

/// Relais allumé avec le compte, éteint sans compte.
fn follow_account(bridge: &mut Bridge) {
    let account = ACCOUNT.lock().unwrap_or_else(|e| e.into_inner()).clone();
    match account {
        Some(info) => {
            let config = maildowze_bridge::RelayConfig {
                server: info.server,
                token: info.token,
                name: maildowze_mail::computer_name(),
            };
            if let Err(reason) = bridge.start_relay(config) {
                eprintln!("Relais du téléphone : {reason}");
            }
        }
        None => bridge.stop_relay(),
    }
}

pub fn phone(request: PhoneRequest) -> PhoneState {
    let mut error = None;
    match request {
        PhoneRequest::Read => {}
        PhoneRequest::Enable { on: false, .. } => *bridge() = None,
        PhoneRequest::Enable { on: true, lan } => {
            let mut guard = bridge();
            if guard.is_none() {
                let Some(commands) = COMMANDS.get().cloned() else {
                    return PhoneState::default();
                };
                match Bridge::new(crate::config().data.join("telephone"), commands.clone()) {
                    Ok(started) => {
                        *guard = Some(started);
                        // Le pont reçoit tout le contenu une première fois.
                        let _ = commands.send(Command::Snapshot);
                    }
                    Err(reason) => error = Some(reason),
                }
            }
            if let Some(bridge) = guard.as_mut() {
                follow_account(bridge);
                if lan && !bridge.has_lan() {
                    let config = maildowze_bridge::Config {
                        data: crate::config().data.join("telephone"),
                        listen: ([0, 0, 0, 0], 0).into(),
                        plain: false,
                    };
                    if let Err(reason) = bridge.start_lan(config) {
                        error = Some(reason);
                    }
                } else if !lan {
                    bridge.stop_lan();
                }
            }
        }
        PhoneRequest::NewCode => {
            if let Some(bridge) = bridge().as_ref() {
                bridge.new_code();
            }
        }
        PhoneRequest::NewLink => {
            if let Some(bridge) = bridge().as_ref() {
                bridge.new_relay_link();
            }
        }
        PhoneRequest::ForgetDevices => {
            if let Some(bridge) = bridge().as_ref() {
                bridge.forget_devices();
            }
        }
    }
    let guard = bridge();
    let Some(bridge) = guard.as_ref() else {
        return PhoneState {
            error,
            ..PhoneState::default()
        };
    };
    let status = bridge.status();
    let relay = status.relay.clone().unwrap_or_default();
    let mut devices: Vec<(String, String)> = status
        .devices
        .into_iter()
        .map(|d| (d.name, d.since))
        .collect();
    devices.extend(
        relay
            .devices
            .iter()
            .map(|d| (d.nom.clone(), d.depuis.clone())),
    );
    PhoneState {
        on: true,
        relay: status.relay.is_some(),
        relay_connected: relay.connected,
        link_qr: relay.link.as_deref().and_then(maildowze_bridge::qr_svg),
        link: relay.link,
        relay_error: relay.error,
        lan: bridge.has_lan(),
        address: status.address,
        code: status.code,
        // Sur le Wi-Fi, le code se tape : le QR code reste celui du compte.
        qr: None,
        fingerprint: status.fingerprint,
        devices,
        error,
    }
}
