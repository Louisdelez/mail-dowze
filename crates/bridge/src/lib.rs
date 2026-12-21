//! Accès depuis un téléphone : le PC sert une petite app web (PWA) sur le réseau local.
//!
//! - Désactivé tant que la personne ne l'allume pas dans les réglages.
//! - Connexion chiffrée (TLS) avec un certificat fabriqué sur ce PC, dont l'empreinte s'affiche
//!   pour la comparer sur le téléphone.
//! - Un téléphone s'associe avec un code à usage unique, valable 10 minutes ; il reçoit ensuite
//!   un jeton dont le PC ne garde que l'empreinte.
//! - Le pont tient sa propre copie des conversations, nourrie par les mêmes événements que
//!   l'interface, et envoie ses demandes au moteur comme elle.

mod api;
mod chiffre;
mod pairing;
mod relais;
mod server;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use maildowze_core::{Address, Command, Directory, Event, Inbox};
use tokio::sync::{broadcast, mpsc::UnboundedSender, oneshot};

pub use pairing::Device;
pub use relais::{RelayConfig, RelayDevice, RelayStatus};

/// Réglages du pont.
pub struct Config {
    /// Dossier où ranger le certificat et les téléphones associés.
    pub data: PathBuf,
    /// Où écouter. Port 0 : le dernier utilisé, sinon un port libre.
    pub listen: SocketAddr,
    /// Sans chiffrement : seulement pour les essais, ou derrière un relais HTTPS sur ce même PC.
    pub plain: bool,
}

/// État affiché dans les réglages de l'app.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    /// Adresse à ouvrir sur le téléphone.
    pub address: String,
    /// Code d'association en cours, s'il y en a un.
    pub code: Option<String>,
    /// Empreinte du certificat, pour la comparer sur le téléphone.
    pub fingerprint: String,
    pub devices: Vec<Device>,
    /// Accès par le relais de dmail.dowze.ch.
    pub relay: Option<RelayStatus>,
}

pub(crate) struct Shared {
    inbox: Mutex<Inbox>,
    accounts: Mutex<Vec<Address>>,
    commands: UnboundedSender<Command>,
    pairing: Mutex<pairing::Pairing>,
    /// Prévient les téléphones qu'il y a du nouveau.
    changes: broadcast::Sender<()>,
}

impl Shared {
    fn inbox(&self) -> MutexGuard<'_, Inbox> {
        self.inbox.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn accounts(&self) -> MutexGuard<'_, Vec<Address>> {
        self.accounts.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn pairing(&self) -> MutexGuard<'_, pairing::Pairing> {
        self.pairing.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn changed(&self) {
        let _ = self.changes.send(());
    }
}

/// Serveur du Wi-Fi en marche.
struct Lan {
    address: String,
    fingerprint: String,
    stop: Option<oneshot::Sender<()>>,
}

impl Drop for Lan {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
    }
}

/// Pont du téléphone : sur le Wi-Fi, par le relais de dmail.dowze.ch, ou les deux.
pub struct Bridge {
    shared: Arc<Shared>,
    data: PathBuf,
    runtime: Option<tokio::runtime::Runtime>,
    lan: Option<Lan>,
    relay: Option<(Arc<relais::Relay>, RelayConfig, oneshot::Sender<()>)>,
}

impl Bridge {
    /// Prépare le pont, sans rien ouvrir.
    pub fn new(data: PathBuf, commands: UnboundedSender<Command>) -> Result<Self, String> {
        let (changes, _) = broadcast::channel(64);
        let shared = Arc::new(Shared {
            inbox: Mutex::new(Inbox::new(Directory::builtin())),
            accounts: Mutex::new(Vec::new()),
            commands,
            pairing: Mutex::new(pairing::Pairing::load(&data)),
            changes,
        });
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("pont-telephone")
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self {
            shared,
            data,
            runtime: Some(runtime),
            lan: None,
            relay: None,
        })
    }

    /// Démarre le pont avec le serveur du Wi-Fi.
    pub fn start(config: Config, commands: UnboundedSender<Command>) -> Result<Self, String> {
        let mut bridge = Self::new(config.data.clone(), commands)?;
        bridge.start_lan(config)?;
        Ok(bridge)
    }

    fn runtime(&self) -> &tokio::runtime::Runtime {
        self.runtime.as_ref().expect("pont en marche")
    }

    /// Ouvre le serveur du Wi-Fi.
    pub fn start_lan(&mut self, config: Config) -> Result<(), String> {
        if self.lan.is_some() {
            return Ok(());
        }
        let (stop, stopped) = oneshot::channel();
        let (ready, started) = std::sync::mpsc::channel();
        self.runtime()
            .spawn(server::serve(config, self.shared.clone(), ready, stopped));
        let (address, fingerprint) = started.recv().map_err(|e| e.to_string())??;
        self.lan = Some(Lan {
            address,
            fingerprint,
            stop: Some(stop),
        });
        Ok(())
    }

    pub fn stop_lan(&mut self) {
        self.lan = None;
    }

    pub fn has_lan(&self) -> bool {
        self.lan.is_some()
    }

    /// Se connecte au relais avec le compte de l'ordinateur. Rien ne change si c'est déjà le cas.
    pub fn start_relay(&mut self, config: RelayConfig) -> Result<(), String> {
        if self
            .relay
            .as_ref()
            .is_some_and(|(_, current, _)| *current == config)
        {
            return Ok(());
        }
        self.stop_relay();
        let relay = Arc::new(relais::Relay::load(&self.data)?);
        let (stop, stopped) = oneshot::channel();
        self.runtime().spawn(relais::run(
            self.shared.clone(),
            relay.clone(),
            config.clone(),
            stopped,
        ));
        self.relay = Some((relay, config, stop));
        Ok(())
    }

    pub fn stop_relay(&mut self) {
        if let Some((_, _, stop)) = self.relay.take() {
            let _ = stop.send(());
        }
    }

    pub fn has_relay(&self) -> bool {
        self.relay.is_some()
    }

    /// Nouveau lien d'association par le relais (QR code), valable 10 minutes.
    pub fn new_relay_link(&self) {
        if let Some((relay, ..)) = &self.relay {
            relay.new_link();
        }
    }

    /// Suit ce que le moteur annonce, comme l'interface.
    pub fn observe(&self, event: &Event) {
        let shared = &self.shared;
        match event {
            Event::Ready {
                accounts,
                preferences,
                messages,
            }
            | Event::Snapshot {
                accounts,
                preferences,
                messages,
            } => {
                let mut inbox = Inbox::new(shared.inbox().directory().clone());
                inbox.own(accounts.iter().cloned());
                inbox.restore(preferences.clone());
                for message in messages {
                    inbox.insert(message.clone());
                }
                *shared.inbox() = inbox;
                *shared.accounts() = accounts.clone();
            }
            Event::Connected(address) => {
                let mut accounts = shared.accounts();
                if !accounts.contains(address) {
                    accounts.push(address.clone());
                }
                shared.inbox().own(accounts.iter().cloned());
            }
            Event::Disconnected(address) => {
                let mut accounts = shared.accounts();
                accounts.retain(|a| a != address);
                shared.inbox().own(accounts.iter().cloned());
            }
            Event::Messages(messages) => {
                let mut inbox = shared.inbox();
                for message in messages {
                    inbox.insert(message.clone());
                }
            }
            Event::Removed(ids) => {
                let mut inbox = shared.inbox();
                for id in ids {
                    inbox.remove(*id);
                }
            }
            Event::Returned { id, .. } => {
                shared.inbox().remove(*id);
            }
            Event::Read(changes) => {
                let mut inbox = shared.inbox();
                for (id, read) in changes {
                    inbox.update(*id, |m| m.read = *read);
                }
            }
            Event::Delivery(id, delivery) => {
                shared
                    .inbox()
                    .update(*id, |m| m.delivery = delivery.clone());
            }
            Event::Directory(directory) => shared.inbox().set_directory(directory.clone()),
            _ => return,
        }
        shared.changed();
    }

    /// Suit ce que l'interface demande : les décisions et contacts changés sur le PC.
    pub fn observe_command(&self, command: &Command) {
        if let Command::Save(preferences) = command {
            self.shared.inbox().restore(preferences.clone());
            self.shared.changed();
        }
    }

    /// Nouveau code d'association, valable 10 minutes.
    pub fn new_code(&self) -> String {
        self.shared.pairing().new_code()
    }

    /// Retire l'accès à tous les téléphones associés.
    pub fn forget_devices(&self) {
        self.shared.pairing().forget_devices();
        if let Some((relay, ..)) = &self.relay {
            relay.forget_devices();
        }
    }

    pub fn status(&self) -> Status {
        let pairing = self.shared.pairing();
        Status {
            address: self
                .lan
                .as_ref()
                .map(|l| l.address.clone())
                .unwrap_or_default(),
            code: self.lan.as_ref().and(pairing.code()),
            fingerprint: self
                .lan
                .as_ref()
                .map(|l| l.fingerprint.clone())
                .unwrap_or_default(),
            devices: pairing.devices().to_vec(),
            relay: self.relay.as_ref().map(|(relay, ..)| relay.status()),
        }
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.lan = None;
        self.stop_relay();
        // Peut arriver depuis une tâche asynchrone (essais) : sans attendre.
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

/// QR code d'une adresse, en SVG, pour l'ouvrir avec l'appareil photo du téléphone.
pub fn qr_svg(text: &str) -> Option<String> {
    let code = qrcode::QrCode::new(text.as_bytes()).ok()?;
    Some(
        code.render::<qrcode::render::svg::Color>()
            .min_dimensions(180, 180)
            .quiet_zone(true)
            .build(),
    )
}
