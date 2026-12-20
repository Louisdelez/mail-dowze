//! Relie l'app aux boîtes mail : connexion, synchronisation et pièces jointes.

mod compose;
mod discover;
mod download;
mod folders;
#[cfg(test)]
mod server_tests;
mod session;
mod sync;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use chrono::Utc;
use futures::future::join_all;
use maildowze_core::{Address, Command, ConnectError, Event, Password, Server};
use maildowze_storage::{Account, Storage};
use maildowze_trust::Checker;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::task::{AbortHandle, JoinSet};

pub use maildowze_storage::Vault;
pub use rustls_pki_types::CertificateDer;

use crate::discover::Found;
use crate::session::{Connector, Failure};
use crate::sync::{Emit, Follower, Job, Shared, lock};

pub struct Config {
    /// Dossier de la base chiffrée.
    pub data: PathBuf,
    pub downloads: PathBuf,
    pub vault: Vault,
    /// Autorités acceptées en plus de celles du web, pour les essais sur un serveur local.
    pub extra_authorities: Vec<CertificateDer<'static>>,
}

/// Lit un fichier d'autorités (PEM), pour les essais.
pub fn read_authorities(path: &std::path::Path) -> Vec<CertificateDer<'static>> {
    use rustls_pki_types::pem::PemObject;
    CertificateDer::pem_file_iter(path)
        .map(|list| list.flatten().collect())
        .unwrap_or_default()
}

/// Démarre le travail de fond. Les commandes passent par la valeur rendue, les nouvelles par `emit`.
pub fn start(
    config: Config,
    emit: impl Fn(Event) + Send + Sync + 'static,
) -> UnboundedSender<Command> {
    let (sender, commands) = unbounded_channel();
    let emit: Emit = Arc::new(emit);
    let spawned = std::thread::Builder::new()
        .name("boites-mail".into())
        .spawn({
            let emit = emit.clone();
            move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build();
                let result = runtime
                    .map_err(|e| e.to_string())
                    .and_then(|runtime| runtime.block_on(run(config, emit.clone(), commands)));
                if let Err(reason) = result {
                    emit(Event::Broken(reason));
                }
            }
        });
    if let Err(error) = spawned {
        emit(Event::Broken(error.to_string()));
    }
    sender
}

struct Engine {
    storage: Shared,
    vault: Vault,
    downloads: PathBuf,
    connector: Connector,
    checker: Arc<Checker>,
    emit: Emit,
    followers: HashMap<i64, (UnboundedSender<Job>, AbortHandle)>,
    tasks: JoinSet<()>,
}

/// Boîte dont le mot de passe vient d'être accepté.
type Accepted = (Address, Password, Server);

async fn run(
    config: Config,
    emit: Emit,
    mut commands: UnboundedReceiver<Command>,
) -> Result<(), String> {
    std::fs::create_dir_all(&config.data).map_err(|e| e.to_string())?;
    let path = config.data.join("mail.db");
    let key = config
        .vault
        .database_key(path.exists())
        .map_err(|e| e.to_string())?;
    let storage = Storage::open(&path, &key)
        .map_err(|e| format!("La base de messages ne s'ouvre pas ({e})."))?;
    let load = || {
        Ok((
            storage.accounts()?,
            storage.preferences()?,
            storage.messages()?,
        ))
    };
    let (accounts, preferences, messages) =
        load().map_err(|e: maildowze_storage::Error| e.to_string())?;
    emit(Event::Ready {
        accounts: accounts.iter().map(|a| a.address.clone()).collect(),
        preferences,
        messages,
    });

    let mut engine = Engine {
        storage: Arc::new(Mutex::new(storage)),
        vault: config.vault,
        downloads: config.downloads,
        connector: Connector::new(config.extra_authorities),
        checker: Arc::new(Checker::new()?),
        emit,
        followers: HashMap::new(),
        tasks: JoinSet::new(),
    };
    for account in accounts {
        match engine.vault.password(&account.address) {
            Ok(Some(password)) => engine.follow(account, password),
            Ok(None) => (engine.emit)(Event::Status(
                account.address,
                maildowze_core::Status::Refused,
            )),
            Err(error) => (engine.emit)(Event::Failed(error.to_string())),
        }
    }

    let (accepted_sender, mut accepted) = unbounded_channel::<Accepted>();
    loop {
        tokio::select! {
            command = commands.recv() => match command {
                Some(Command::Connect { address, password, server }) => {
                    engine.try_connect(address, password, server, accepted_sender.clone());
                }
                Some(command) => engine.execute(command),
                // L'interface est fermée.
                None => return Ok(()),
            },
            Some((address, password, server)) = accepted.recv() => {
                engine.welcome(address, password, server);
            }
            Some(_) = engine.tasks.join_next() => {}
        }
    }
}

impl Engine {
    fn follow(&mut self, account: Account, password: Password) {
        let (sender, jobs) = unbounded_channel();
        let id = account.id;
        let follower = Follower {
            account,
            password,
            storage: self.storage.clone(),
            connector: self.connector.clone(),
            checker: self.checker.clone(),
            downloads: self.downloads.clone(),
            emit: self.emit.clone(),
            jobs,
            attempts: HashMap::new(),
        };
        let handle = self.tasks.spawn(follower.run());
        if let Some((_, previous)) = self.followers.insert(id, (sender, handle)) {
            previous.abort();
        }
    }

    /// Essaie une nouvelle boîte sans rien enregistrer tant que le mot de passe n'est pas accepté.
    fn try_connect(
        &mut self,
        address: Address,
        password: Password,
        server: Option<Server>,
        accepted: UnboundedSender<Accepted>,
    ) {
        // Nouveau mot de passe d'une boîte déjà connue : son serveur ne change pas.
        let server = server.or_else(|| {
            let accounts = lock(&self.storage).accounts().ok()?;
            let known = accounts.into_iter().find(|a| a.address == address)?;
            Some(known.server)
        });
        let (connector, emit) = (self.connector.clone(), self.emit.clone());
        self.tasks.spawn(async move {
            match sign_in(&connector, &address, &password, server).await {
                Ok((server, password)) => {
                    let _ = accepted.send((address, password, server));
                }
                Err(error) => emit(Event::ConnectFailed(error)),
            }
        });
    }

    fn welcome(&mut self, address: Address, password: Password, server: Server) {
        let saved = self
            .vault
            .save_password(&address, &password)
            .map_err(|e| e.to_string())
            .and_then(|()| {
                lock(&self.storage)
                    .save_account(&address, &server, Utc::now().timestamp())
                    .map_err(|e| e.to_string())
            });
        match saved {
            Ok(account) => {
                (self.emit)(Event::Connected(address));
                self.follow(account, password);
            }
            Err(reason) => (self.emit)(Event::ConnectFailed(ConnectError::Other(reason))),
        }
    }

    fn execute(&mut self, command: Command) {
        if let Err(reason) = self.try_execute(command) {
            (self.emit)(Event::Failed(reason));
        }
    }

    fn try_execute(&mut self, command: Command) -> Result<(), String> {
        let text = |e: maildowze_storage::Error| e.to_string();
        match command {
            // Traité à part, car il attend le réseau.
            Command::Connect { .. } => {}
            Command::Disconnect(address) => {
                let accounts = lock(&self.storage).accounts().map_err(text)?;
                let Some(account) = accounts.into_iter().find(|a| a.address == address) else {
                    return Ok(());
                };
                if let Some((_, handle)) = self.followers.remove(&account.id) {
                    handle.abort();
                }
                let removed = lock(&self.storage)
                    .remove_account(account.id)
                    .map_err(text)?;
                (self.emit)(Event::Removed(removed));
                (self.emit)(Event::Disconnected(address.clone()));
                self.vault
                    .forget_password(&address)
                    .map_err(|e| e.to_string())?;
            }
            Command::MarkRead(ids) => {
                lock(&self.storage).mark_read(&ids).map_err(text)?;
                for (jobs, _) in self.followers.values() {
                    let _ = jobs.send(Job::Reads);
                }
            }
            Command::Save(preferences) => lock(&self.storage)
                .save_preferences(&preferences)
                .map_err(text)?,
            Command::Load { message, index } => self.file(message, index, false)?,
            Command::Download { message, index } => self.file(message, index, true)?,
        }
        Ok(())
    }

    fn file(&self, message: u64, position: usize, keep: bool) -> Result<(), String> {
        let text = |e: maildowze_storage::Error| e.to_string();
        let (file, places) = {
            let storage = lock(&self.storage);
            (
                storage.file(message, position).map_err(text)?,
                storage.places(message).map_err(text)?,
            )
        };
        if let Some(file) = file.filter(|f| f.content.is_some()) {
            sync::deliver(&self.emit, &self.downloads, message, position, &file, keep);
            return Ok(());
        }
        let jobs = places
            .first()
            .and_then(|place| self.followers.get(&place.account))
            .map(|(jobs, _)| jobs);
        let sent = jobs.is_some_and(|jobs| {
            jobs.send(Job::File {
                message,
                position,
                keep,
            })
            .is_ok()
        });
        if sent {
            Ok(())
        } else {
            Err("Cette pièce jointe n'est plus dans la boîte d'origine.".into())
        }
    }
}

/// Trouve le serveur et vérifie le mot de passe.
async fn sign_in(
    connector: &Connector,
    address: &Address,
    password: &Password,
    chosen: Option<Server>,
) -> Result<(Server, Password), ConnectError> {
    let is_chosen = chosen.is_some();
    let mut is_local = false;
    let servers = match chosen {
        Some(server) => vec![server],
        None => match discover::find(address).await {
            Found::Servers(servers) => servers,
            Found::Unsupported(reason) => return Err(ConnectError::Other(reason.into())),
            Found::Elsewhere(server) => return Err(ConnectError::ServerNeeded(Some(server))),
        },
    };
    let attempts = join_all(servers.iter().map(|server| connector.open(server))).await;
    let mut reason = None;
    for (server, attempt) in servers.into_iter().zip(attempts) {
        is_local |= session::is_this_computer(&server.host);
        match attempt {
            Ok(client) => {
                let username = sync::login_name(&server, address);
                let password = discover::tidy_password(&server.host, password.clone());
                return match connector.sign_in(client, &username, &password).await {
                    Ok(mut session) => {
                        let _ = session::within(5, session.logout()).await;
                        Ok((server, password))
                    }
                    Err(Failure::Refused) => Err(discover::refusal(&server.host)),
                    Err(failure) => Err(ConnectError::Other(failure.to_string())),
                };
            }
            Err(failure) => reason = Some(failure.to_string()),
        }
    }
    if is_local {
        return Err(ConnectError::Other(
            "Proton Mail Bridge ne répond pas. Ouvre-le sur cet ordinateur, puis réessaie.".into(),
        ));
    }
    if is_chosen {
        let reason = reason.unwrap_or_default();
        return Err(ConnectError::Other(format!(
            "Connexion sécurisée impossible avec ce serveur ({reason})."
        )));
    }
    Err(ConnectError::ServerNeeded(
        discover::suggestion(address).await,
    ))
}

/// Contenu affichable directement dans l'interface.
fn preview(mime: &str, content: &[u8]) -> String {
    let is_media = maildowze_core::MediaKind::from_mime(mime) != maildowze_core::MediaKind::File
        && mime
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "/+-.".contains(c));
    let mime = if is_media {
        mime
    } else {
        "application/octet-stream"
    };
    format!("data:{mime};base64,{}", STANDARD.encode(content))
}
