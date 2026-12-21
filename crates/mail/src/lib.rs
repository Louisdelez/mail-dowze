//! Relie l'app aux boîtes mail : connexion, synchronisation et pièces jointes.

mod cloud;
mod compose;
mod discover;
mod download;
mod folders;
mod oauth;
mod postman;
#[cfg(test)]
mod server_tests;
mod session;
mod smtp;
mod sync;
mod web;
mod write;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use chrono::Utc;
use futures::future::join_all;
use maildowze_core::provider::PROVIDERS;
use maildowze_core::{
    AccountInfo, Address, Command, ConnectError, Delivery, Directory, Event, OAuth, OutgoingFile,
    Password, Preferences, Provider, RememberedBox, Server, UNDO_SECONDS,
};
use maildowze_storage::{Account, Destination, Storage};
use maildowze_trust::Checker;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::task::{AbortHandle, JoinSet};

pub use cloud::computer_name;
pub use maildowze_storage::Vault;
pub use rustls_pki_types::CertificateDer;

use crate::discover::Found;
use crate::postman::Postman;
use crate::session::{Connector, Failure};
use crate::sync::{Emit, Follower, Job, Shared, lock};
use crate::write::Thread;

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
    links: HashMap<i64, Link>,
    tasks: JoinSet<()>,
    /// Connexion en cours dans le navigateur.
    authorizing: Option<AbortHandle>,
    /// Numéro de la liste des entreprises vérifiées en place.
    brands: u32,
    data: PathBuf,
    /// Compte Mail Dowze de cet ordinateur.
    cloud: Option<AccountInfo>,
    /// Boîtes retenues par le compte, connectées ici ou non.
    remembered: Vec<RememberedBox>,
    cloud_news: UnboundedSender<cloud::News>,
    /// Envoi des réglages au compte, regroupé quelques secondes.
    pushing: Option<AbortHandle>,
}

/// Ce qui tourne pour une boîte : la synchronisation et l'envoi.
struct Link {
    jobs: UnboundedSender<Job>,
    wake: UnboundedSender<()>,
    tasks: [AbortHandle; 2],
}

impl Drop for Link {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

/// Boîte dont le mot de passe vient d'être accepté.
struct Accepted {
    address: Address,
    password: Password,
    server: Server,
    sender: Option<Server>,
}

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
    // Liste des entreprises reçue lors d'un lancement précédent, si elle est plus récente.
    let mut brands = Directory::builtin().version;
    let read = |name: &str| std::fs::read_to_string(config.data.join(name));
    if let (Ok(base), Ok(signature)) = (read("marques.json"), read("marques.sig"))
        && let Ok(saved) = Directory::signed(&base, &signature)
        && saved.version > brands
    {
        brands = saved.version;
        emit(Event::Directory(saved));
    }

    let (cloud_news, mut news) = unbounded_channel::<cloud::News>();
    let mut engine = Engine {
        storage: Arc::new(Mutex::new(storage)),
        vault: config.vault,
        downloads: config.downloads,
        connector: Connector::new(config.extra_authorities),
        checker: Arc::new(Checker::new()?),
        emit,
        links: HashMap::new(),
        authorizing: None,
        brands,
        data: config.data.clone(),
        tasks: JoinSet::new(),
        cloud: None,
        remembered: Vec::new(),
        cloud_news,
        pushing: None,
    };
    engine.wake_cloud();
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
                Some(Command::Connect { address, password, server, sender }) => {
                    engine.try_connect(address, password, server, sender, accepted_sender.clone());
                }
                Some(Command::Authorize(service)) => {
                    engine.authorize(&service, accepted_sender.clone());
                }
                Some(command) => engine.execute(command),
                // L'interface est fermée.
                None => return Ok(()),
            },
            Some(accepted) = accepted.recv() => engine.welcome(accepted),
            Some(news) = news.recv() => engine.cloud(news),
            Some(_) = engine.tasks.join_next() => {}
        }
    }
}

impl Engine {
    fn follow(&mut self, account: Account, password: Password) {
        let (job_sender, jobs) = unbounded_channel();
        let (wake, woken) = unbounded_channel();
        let id = account.id;
        let postman = Postman {
            account: account.clone(),
            password: password.clone(),
            storage: self.storage.clone(),
            connector: self.connector.clone(),
            emit: self.emit.clone(),
            wake: woken,
            follower: job_sender.clone(),
        };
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
            folders: Vec::new(),
            moves_waiting: false,
        };
        // L'ancienne synchronisation s'arrête avant que la nouvelle commence.
        self.links.remove(&id);
        let tasks = [
            self.tasks.spawn(follower.run()),
            self.tasks.spawn(postman.run()),
        ];
        let link = Link {
            jobs: job_sender,
            wake,
            tasks,
        };
        self.links.insert(id, link);
    }

    /// Essaie une nouvelle boîte sans rien enregistrer tant que le mot de passe n'est pas accepté.
    fn try_connect(
        &mut self,
        address: Address,
        password: Password,
        server: Option<Server>,
        sender: Option<Server>,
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
                    let _ = accepted.send(Accepted {
                        address,
                        password,
                        server,
                        sender,
                    });
                }
                Err(error) => emit(Event::ConnectFailed(error)),
            }
        });
    }

    /// Connexion par la page du service, ouverte dans le navigateur.
    fn authorize(&mut self, id: &str, accepted: UnboundedSender<Accepted>) {
        let Some(service) = OAuth::by_id(id) else {
            return;
        };
        let provider = PROVIDERS.iter().find(|p| p.oauth == Some(service));
        let server = provider.and_then(Provider::server);
        let (connector, emit) = (self.connector.clone(), self.emit.clone());
        if let Some(before) = self.authorizing.take() {
            before.abort();
        }
        let task = self.tasks.spawn(async move {
            let show = {
                let emit = emit.clone();
                move |url: String| {
                    // Sans navigateur, l'adresse reste affichée dans l'app pour l'ouvrir ailleurs.
                    let _ = open::that_detached(&url);
                    emit(Event::Authorizing(url));
                }
            };
            let signed = async {
                let (address, password) = oauth::authorize(&connector, service, show)
                    .await
                    .map_err(ConnectError::Other)?;
                let (server, password) = sign_in(&connector, &address, &password, server).await?;
                Ok::<_, ConnectError>((address, server, password))
            };
            match signed.await {
                Ok((address, server, password)) => {
                    let _ = accepted.send(Accepted {
                        address,
                        password,
                        server,
                        sender: None,
                    });
                }
                Err(error) => emit(Event::ConnectFailed(error)),
            }
        });
        self.authorizing = Some(task);
    }

    fn welcome(&mut self, accepted: Accepted) {
        let Accepted {
            address,
            password,
            server,
            sender,
        } = accepted;
        let saved = self
            .vault
            .save_password(&address, &password)
            .map_err(Into::into)
            .and_then(|()| {
                let storage = lock(&self.storage);
                let mut account =
                    storage.save_account(&address, &server, Utc::now().timestamp())?;
                if let Some(sender) = sender {
                    storage.save_sender(account.id, &sender)?;
                    account.sender = Some(sender);
                }
                Ok(account)
            })
            .map_err(|e: Box<dyn std::error::Error>| e.to_string());
        match saved {
            Ok(account) => {
                (self.emit)(Event::Connected(address));
                let entry =
                    cloud::remember(&account.address, &account.server, account.sender.as_ref());
                if cloud::upsert(&mut self.remembered, entry) {
                    self.push_boxes();
                }
                self.follow(account, password);
            }
            Err(reason) => (self.emit)(Event::ConnectFailed(ConnectError::Other(reason))),
        }
    }

    /// Au démarrage : reprend le compte gardé dans le trousseau et relit son profil.
    fn wake_cloud(&mut self) {
        let saved = match self.vault.account() {
            Ok(saved) => saved,
            Err(error) => {
                (self.emit)(Event::Failed(error.to_string()));
                None
            }
        };
        self.cloud = saved.and_then(|text| serde_json::from_str(&text).ok());
        (self.emit)(Event::Account(self.cloud.clone()));
        if let Some(info) = self.cloud.clone() {
            let (connector, news) = (self.connector.clone(), self.cloud_news.clone());
            self.tasks.spawn(async move {
                match cloud::profile(&connector, &info).await {
                    Ok(Some(profile)) => {
                        let _ = news.send(cloud::News::Profile(profile));
                    }
                    Ok(None) => {
                        let _ = news.send(cloud::News::Lost);
                    }
                    // Hors ligne : le compte reste, le profil sera relu au prochain lancement.
                    Err(_) => {}
                }
            });
        }
    }

    fn cloud(&mut self, news: cloud::News) {
        match news {
            cloud::News::SignedIn(info, profile) => {
                let saved = serde_json::to_string(&info)
                    .map_err(|e| e.to_string())
                    .and_then(|text| self.vault.save_account(&text).map_err(|e| e.to_string()));
                if let Err(reason) = saved {
                    (self.emit)(Event::AccountFailed(reason));
                    return;
                }
                self.cloud = Some(info.clone());
                (self.emit)(Event::Account(Some(info.clone())));
                self.merge_boxes(&profile);
                // Un ordinateur neuf reprend les réglages du compte ; sinon, il les y envoie.
                let local = lock(&self.storage).preferences().unwrap_or_default();
                let (connector, news) = (self.connector.clone(), self.cloud_news.clone());
                self.tasks.spawn(async move {
                    match cloud::preferences(&connector, &info).await {
                        Ok(Some(remote)) if local == Preferences::default() => {
                            let _ = news.send(cloud::News::Restore(remote));
                        }
                        Ok(_) => {
                            let _ = cloud::save_preferences(&connector, &info, &local).await;
                        }
                        Err(_) => {}
                    }
                });
            }
            cloud::News::Profile(profile) => self.merge_boxes(&profile),
            cloud::News::Lost => {
                self.forget_cloud();
                (self.emit)(Event::AccountFailed(
                    "Cet ordinateur a été déconnecté de ton compte Mail Dowze. Reconnecte-toi."
                        .into(),
                ));
            }
            cloud::News::Restore(preferences) => {
                if lock(&self.storage).save_preferences(&preferences).is_ok() {
                    (self.emit)(Event::Restored(preferences));
                }
            }
            cloud::News::Failed(reason) => (self.emit)(Event::AccountFailed(reason)),
        }
    }

    fn forget_cloud(&mut self) {
        self.cloud = None;
        self.remembered.clear();
        if let Some(task) = self.pushing.take() {
            task.abort();
        }
        if let Err(error) = self.vault.forget_account() {
            (self.emit)(Event::Failed(error.to_string()));
        }
        (self.emit)(Event::Account(None));
        (self.emit)(Event::Remembered(Vec::new()));
    }

    /// Réunit les boîtes du compte et celles de cet ordinateur.
    fn merge_boxes(&mut self, profile: &serde_json::Value) {
        self.remembered = cloud::boxes(profile);
        let mut changed = false;
        for account in lock(&self.storage).accounts().unwrap_or_default() {
            let entry = cloud::remember(&account.address, &account.server, account.sender.as_ref());
            changed |= cloud::upsert(&mut self.remembered, entry);
        }
        if changed {
            self.push_boxes();
        } else {
            self.show_remembered();
        }
    }

    /// Boîtes du compte qui ne sont pas encore connectées ici.
    fn show_remembered(&self) {
        let here: Vec<Address> = lock(&self.storage)
            .accounts()
            .unwrap_or_default()
            .into_iter()
            .map(|a| a.address)
            .collect();
        let missing = self
            .remembered
            .iter()
            .filter(|b| !here.contains(&b.address))
            .cloned()
            .collect();
        (self.emit)(Event::Remembered(missing));
    }

    fn push_boxes(&mut self) {
        self.show_remembered();
        let Some(info) = self.cloud.clone() else {
            return;
        };
        let (connector, boxes) = (self.connector.clone(), self.remembered.clone());
        self.tasks.spawn(async move {
            let _ = cloud::save_boxes(&connector, &info, &boxes).await;
        });
    }

    fn push_preferences(&mut self, preferences: Preferences) {
        let Some(info) = self.cloud.clone() else {
            return;
        };
        if let Some(task) = self.pushing.take() {
            task.abort();
        }
        let connector = self.connector.clone();
        self.pushing = Some(self.tasks.spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            let _ = cloud::save_preferences(&connector, &info, &preferences).await;
        }));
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
            Command::Connect { .. } | Command::Authorize(_) => {}
            Command::StopAuthorizing => {
                if let Some(task) = self.authorizing.take() {
                    task.abort();
                }
            }
            Command::Disconnect(address) => {
                let accounts = lock(&self.storage).accounts().map_err(text)?;
                let Some(account) = accounts.into_iter().find(|a| a.address == address) else {
                    return Ok(());
                };
                self.links.remove(&account.id);
                let removed = lock(&self.storage)
                    .remove_account(account.id)
                    .map_err(text)?;
                (self.emit)(Event::Removed(removed));
                (self.emit)(Event::Disconnected(address.clone()));
                if let Ok(Some(password)) = self.vault.password(&address) {
                    oauth::forget(&password);
                }
                self.vault
                    .forget_password(&address)
                    .map_err(|e| e.to_string())?;
                // Retirée ici, elle est aussi oubliée par le compte.
                let before = self.remembered.len();
                self.remembered.retain(|b| b.address != address);
                if self.remembered.len() != before {
                    self.push_boxes();
                }
            }
            Command::SignIn {
                server,
                email,
                password,
                name,
                create,
            } => {
                let (connector, news) = (self.connector.clone(), self.cloud_news.clone());
                self.tasks.spawn(async move {
                    let _ = news.send(
                        match cloud::sign_in(&connector, &server, &email, &password, &name, create)
                            .await
                        {
                            Ok((info, profile)) => cloud::News::SignedIn(info, profile),
                            Err(reason) => cloud::News::Failed(reason),
                        },
                    );
                });
            }
            Command::SignOut => {
                if let Some(info) = self.cloud.take() {
                    let connector = self.connector.clone();
                    self.tasks
                        .spawn(async move { cloud::sign_out(&connector, &info).await });
                }
                self.forget_cloud();
            }
            Command::ForgetRemembered(address) => {
                self.remembered.retain(|b| b.address != address);
                self.push_boxes();
            }
            Command::Snapshot => {
                let storage = lock(&self.storage);
                let accounts = storage.accounts().map_err(text)?;
                (self.emit)(Event::Snapshot {
                    accounts: accounts.into_iter().map(|a| a.address).collect(),
                    preferences: storage.preferences().map_err(text)?,
                    messages: storage.messages().map_err(text)?,
                });
            }
            Command::CheckUpdate => {
                let (connector, emit) = (self.connector.clone(), self.emit.clone());
                let (known, saved) = (self.brands, self.data.clone());
                self.tasks.spawn(async move {
                    // Sans réseau, on demandera plus tard : rien à signaler.
                    if let Ok(Some((version, page))) = web::newer_version(&connector).await {
                        emit(Event::Update { version, page });
                    }
                    if let Ok(Some((directory, base, signature))) =
                        web::newer_brands(&connector, known).await
                    {
                        let _ = std::fs::write(saved.join("marques.json"), base);
                        let _ = std::fs::write(saved.join("marques.sig"), signature);
                        emit(Event::Directory(directory));
                    }
                });
            }
            Command::MarkRead(ids) => {
                lock(&self.storage).mark_read(&ids).map_err(text)?;
                self.tell(|| Job::Reads);
            }
            Command::Archive(ids, archived) => {
                let destination = if archived {
                    Destination::Archive
                } else {
                    Destination::Inbox
                };
                lock(&self.storage)
                    .move_to(&ids, destination)
                    .map_err(text)?;
                self.tell(|| Job::Moves);
            }
            Command::Delete(ids) => {
                lock(&self.storage)
                    .move_to(&ids, Destination::Trash)
                    .map_err(text)?;
                (self.emit)(Event::Removed(ids));
                self.tell(|| Job::Moves);
            }
            Command::SetSender(address, sender) => {
                let account = self.account(&address)?;
                lock(&self.storage)
                    .save_sender(account.id, &sender)
                    .map_err(text)?;
                // Le facteur repart avec ce réglage.
                if let Ok(Some(password)) = self.vault.password(&address) {
                    let account = self.account(&address)?;
                    self.follow(account, password);
                }
            }
            Command::Send(outgoing) => {
                let account = self.account(&outgoing.account)?;
                let message = {
                    let mut storage = lock(&self.storage);
                    let name = storage.preferences().map_err(text)?.name;
                    let (mail_id, title) = match outgoing.follows {
                        Some(id) => storage.thread(id).map_err(text)?,
                        None => (None, None),
                    };
                    let now = Utc::now();
                    let raw = write::write(&outgoing, &name, &Thread { mail_id, title }, now)?;
                    let arrival = compose::written(&outgoing, &raw, &account);
                    storage
                        .queue(
                            account.id,
                            arrival,
                            &outgoing.to,
                            &raw,
                            now.timestamp() + UNDO_SECONDS,
                        )
                        .map_err(text)?
                };
                (self.emit)(Event::Messages(vec![message]));
                self.wake(account.id);
            }
            Command::Retry(id) => {
                let now = Utc::now().timestamp();
                if lock(&self.storage).retry(id, now).map_err(text)? {
                    (self.emit)(Event::Delivery(id, Delivery::Waiting));
                }
                for id in self.links.keys() {
                    self.wake(*id);
                }
            }
            Command::Cancel(id) => {
                let back = lock(&self.storage).take_back(id).map_err(text)?;
                let Some((written, raw)) = back else {
                    return Err("Trop tard : ce message est déjà parti.".into());
                };
                let files = maildowze_extract::read(&raw)
                    .unwrap_or_default()
                    .files
                    .into_iter()
                    .filter_map(|file| {
                        Some(OutgoingFile {
                            name: file.attachment.name,
                            mime: file.mime,
                            content: Arc::new(maildowze_extract::file(&raw, file.part)?),
                        })
                    })
                    .collect();
                (self.emit)(Event::Returned {
                    id,
                    text: written,
                    files,
                });
            }
            Command::Save(preferences) => {
                lock(&self.storage)
                    .save_preferences(&preferences)
                    .map_err(text)?;
                self.push_preferences(preferences);
            }
            Command::Load { message, index } => self.file(message, index, false)?,
            Command::Download { message, index } => self.file(message, index, true)?,
        }
        Ok(())
    }

    fn account(&self, address: &Address) -> Result<Account, String> {
        lock(&self.storage)
            .accounts()
            .map_err(|e| e.to_string())?
            .into_iter()
            .find(|a| a.address == *address)
            .ok_or_else(|| "Cette boîte n'est plus connectée.".into())
    }

    /// Prévient toutes les boîtes : chacune ne s'occupe que de ses messages.
    fn tell(&self, job: impl Fn() -> Job) {
        for link in self.links.values() {
            let _ = link.jobs.send(job());
        }
    }

    fn wake(&self, account: i64) {
        if let Some(link) = self.links.get(&account) {
            let _ = link.wake.send(());
        }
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
        // Un fichier qui vient d'être envoyé se lit dans le message en attente.
        let file = file.map(|mut file| {
            if file.content.is_none() {
                let raw = lock(&self.storage).parcel(message).ok().flatten();
                file.content = raw.and_then(|raw| maildowze_extract::file(&raw, file.part));
            }
            file
        });
        if let Some(file) = file.filter(|f| f.content.is_some()) {
            sync::deliver(&self.emit, &self.downloads, message, position, &file, keep);
            return Ok(());
        }
        let jobs = places
            .first()
            .and_then(|place| self.links.get(&place.account))
            .map(|link| &link.jobs);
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
                    Err(Failure::Refused) if oauth::read(&password).is_some() => {
                        Err(ConnectError::Other(
                            "Le service refuse encore l'accès à la boîte. Chez Gmail, vérifie que l'accès IMAP est activé.".into(),
                        ))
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
