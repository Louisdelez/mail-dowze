//! Recopie une boîte sur l'ordinateur, puis la suit en continu.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use async_imap::types::{Capability, Fetch, Flag};
use chrono::Utc;
use futures::{StreamExt, TryStreamExt};
use maildowze_core::{Address, Event, MediaKind, Password, Server, Status};
use maildowze_storage::{Account, Arrival, Destination, KnownFile, Place, Storage};
use maildowze_trust::{Checker, Verdict};
use tokio::sync::mpsc::UnboundedReceiver;

use crate::compose::{self, Letter, Received};
use crate::discover;
use crate::folders::{self, Folder, Role};
use crate::session::{Connector, Failure, Mailbox, within};
use crate::{download, preview};

/// Au-delà, seul le début est lu : les fichiers restent dans la boîte jusqu'à leur ouverture.
const WHOLE: u32 = 1_000_000;
const START_OF_LARGE: u32 = 512_000;
/// Plus gros mail relu en entier pour vérifier sa signature.
const CHECKED_WHOLE: u32 = 25_000_000;
const BATCH: usize = 50;
const BATCH_BYTES: u32 = 8_000_000;
/// Les autres dossiers n'annoncent pas leurs changements : on y passe à cet intervalle.
const ROUND: Duration = Duration::from_secs(4 * 60);
const ROUND_WITHOUT_PUSH: Duration = Duration::from_secs(60);
/// Plus gros fichier gardé sur l'ordinateur après ouverture.
const KEPT_FILE: usize = 20_000_000;

pub type Shared = Arc<Mutex<Storage>>;
pub type Emit = Arc<dyn Fn(Event) + Send + Sync>;

pub fn lock(storage: &Shared) -> MutexGuard<'_, Storage> {
    storage.lock().unwrap_or_else(|e| e.into_inner())
}

/// Demandes de l'interface qui passent par la connexion à la boîte.
pub enum Job {
    /// Des lectures attendent d'être annoncées au serveur.
    Reads,
    /// Des messages changent de dossier.
    Moves,
    /// Des messages viennent de partir : leur copie va dans les messages envoyés.
    Sent,
    File {
        message: u64,
        position: usize,
        /// Enregistrer dans les téléchargements, au lieu d'afficher.
        keep: bool,
    },
}

/// État d'un dossier à la fin du dernier passage, pour sauter ceux qui n'ont pas bougé.
type Snapshot = (Option<u32>, Option<u32>, u32, Option<u32>);

pub struct Follower {
    pub account: Account,
    pub password: Password,
    pub storage: Shared,
    pub connector: Connector,
    pub checker: Arc<Checker>,
    pub downloads: PathBuf,
    pub emit: Emit,
    pub jobs: UnboundedReceiver<Job>,
    /// Mails que le serveur ou le contrôle n'ont pas su traiter, avec le nombre d'essais.
    pub attempts: HashMap<(String, u32), u8>,
    /// Dossiers de la boîte au dernier passage.
    pub folders: Vec<Folder>,
    /// Un déplacement a été demandé depuis le dernier passage.
    pub moves_waiting: bool,
}

/// Ce qui reste à lire dans un dossier.
struct Work {
    folder: Folder,
    id: i64,
    /// Du plus ancien au plus récent : on prend par la fin.
    missing: Vec<u32>,
    gone: Vec<u32>,
    total: usize,
    snapshot: Snapshot,
    settled: bool,
}

struct Traits {
    gmail: bool,
    idle: bool,
    moves: bool,
    /// Le serveur sait effacer un mail précis.
    precise: bool,
}

impl Follower {
    fn say(&self, status: Status) {
        (self.emit)(Event::Status(self.account.address.clone(), status));
    }

    /// Reste connecté tant que l'app tourne. Ne rend la main que si le mot de passe est refusé.
    pub async fn run(mut self) {
        let mut pause = 5;
        loop {
            self.say(Status::Connecting);
            let failure = match self.connect().await {
                Ok(session) => {
                    pause = 5;
                    match self.follow(session).await {
                        Ok(never) => match never {},
                        Err(failure) => failure,
                    }
                }
                Err(failure) => failure,
            };
            if matches!(failure, Failure::Refused) {
                self.say(Status::Refused);
                while let Some(job) = self.jobs.recv().await {
                    self.decline(job);
                }
                return;
            }
            self.say(Status::Offline(failure.to_string()));
            self.rest(Duration::from_secs(pause)).await;
            pause = (pause * 2).min(120);
        }
    }

    /// Attend avant de réessayer. Ouvrir un fichier demande la boîte : on le dit tout de suite.
    async fn rest(&mut self, duration: Duration) {
        let mut end = std::pin::pin!(pause(duration));
        loop {
            tokio::select! {
                _ = &mut end => return,
                Some(job) = self.jobs.recv() => self.decline(job),
            }
        }
    }

    fn decline(&self, job: Job) {
        if let Job::File { .. } = job {
            (self.emit)(Event::Failed(
                "Cette pièce jointe s'ouvrira quand la boîte sera de nouveau joignable.".into(),
            ));
        }
    }

    async fn connect(&self) -> Result<Mailbox, Failure> {
        let server = &self.account.server;
        let client = self.connector.open(server).await?;
        let username = login_name(server, &self.account.address);
        self.connector
            .sign_in(client, &username, &self.password)
            .await
    }

    async fn follow(&mut self, mut session: Mailbox) -> Result<std::convert::Infallible, Failure> {
        let traits = {
            let list = within(30, session.capabilities()).await?;
            let has = |name: &str| list.has(&Capability::Atom(name.into()));
            Traits {
                gmail: has("X-GM-EXT-1"),
                idle: has("IDLE"),
                moves: has("MOVE"),
                precise: has("UIDPLUS"),
            }
        };
        let mut snapshots = HashMap::new();
        loop {
            self.serve(&mut session).await?;
            self.apply_moves(&mut session, &traits).await?;
            let before = state(&mut session, "INBOX").await?;
            self.pass(&mut session, &traits, &mut snapshots).await?;
            self.say(Status::UpToDate);
            // Le serveur n'annonce que ce qui suit cette ouverture, et sans elle il pourrait
            // répondre d'après une vue dépassée. Ce qui a changé avant demande un autre passage.
            within(30, session.examine("INBOX")).await?;
            match state(&mut session, "INBOX").await {
                Ok(now) if now != before => continue,
                // Demandé pendant le passage : le suivant s'en charge.
                _ if self.moves_waiting => continue,
                Ok(_) | Err(Failure::Declined(_)) => {}
                Err(failure) => return Err(failure),
            }
            session = self.wait(session, &traits).await?;
        }
    }

    /// Attend un changement de la boîte de réception ouverte : annonce du serveur, demande de l'interface ou fin du délai.
    async fn wait(&mut self, mut session: Mailbox, traits: &Traits) -> Result<Mailbox, Failure> {
        if !traits.idle {
            if let Ok(Some(job)) = tokio::time::timeout(ROUND_WITHOUT_PUSH, self.jobs.recv()).await
            {
                self.handle(&mut session, job).await?;
            }
            return Ok(session);
        }
        let mut idle = session.idle();
        within(30, idle.init()).await?;
        let mut waiting = None;
        {
            let (news, stop) = idle.wait_with_timeout(ROUND);
            let mut news = std::pin::pin!(news);
            tokio::select! {
                result = &mut news => { result.map_err(Failure::from)?; }
                job = self.jobs.recv() => {
                    waiting = job;
                    drop(stop);
                    let _ = news.await;
                }
                // Le délai du serveur repart à chaque message de maintien : celui-ci, non.
                awake = pause(ROUND) => {
                    if !awake {
                        return Err(Failure::Network("L'ordinateur sort de veille".into()));
                    }
                }
            }
        }
        let mut session = within(30, idle.done()).await?;
        if let Some(job) = waiting {
            self.handle(&mut session, job).await?;
        }
        Ok(session)
    }

    /// Traite tout ce que l'interface a demandé entre-temps.
    async fn serve(&mut self, session: &mut Mailbox) -> Result<(), Failure> {
        while let Ok(job) = self.jobs.try_recv() {
            self.handle(session, job).await?;
        }
        self.file_sent(session).await?;
        self.announce_reads(session).await
    }

    async fn handle(&mut self, session: &mut Mailbox, job: Job) -> Result<(), Failure> {
        match job {
            Job::Reads => self.announce_reads(session).await,
            Job::Sent => self.file_sent(session).await,
            // Fait au début du prochain passage, qui retrouve ensuite les messages déplacés.
            Job::Moves => {
                self.moves_waiting = true;
                Ok(())
            }
            Job::File {
                message,
                position,
                keep,
            } => self.fetch_file(session, message, position, keep).await,
        }
    }

    /// Range une copie de ce qui est parti, sauf si le serveur l'a déjà fait.
    async fn file_sent(&mut self, session: &mut Mailbox) -> Result<(), Failure> {
        let waiting = lock(&self.storage).to_file(self.account.id)?;
        if waiting.is_empty() {
            return Ok(());
        }
        let is_automatic = discover::keeps_sent(&self.account.server.host);
        if !is_automatic && self.folders.is_empty() {
            self.folders = self.list(session).await?;
        }
        let (folder, exists) = folders::named(&self.folders, Role::Sent, "Sent");
        if !is_automatic && !exists {
            within(30, session.create(&folder)).await?;
        }
        for (message, mail_id, raw) in waiting {
            if !is_automatic {
                within(30, session.examine(&folder)).await?;
                let query = format!("HEADER Message-ID \"{mail_id}\"");
                if within(60, session.uid_search(query)).await?.is_empty() {
                    within(600, session.append(&folder, Some("(\\Seen)"), None, raw)).await?;
                }
            }
            lock(&self.storage).filed(message, Utc::now().timestamp())?;
        }
        Ok(())
    }

    /// Archive, jette ou remet à la réception ce que l'utilisateur a déplacé ici.
    async fn apply_moves(&mut self, session: &mut Mailbox, traits: &Traits) -> Result<(), Failure> {
        self.moves_waiting = false;
        let waiting = lock(&self.storage).moves(self.account.id)?;
        if waiting.is_empty() {
            return Ok(());
        }
        self.folders = self.list(session).await?;
        let archives = folders::named(&self.folders, Role::Archive, "Archive");
        let trash = folders::named(&self.folders, Role::Trash, "Trash");

        // Regroupés par dossier de départ et destination : une seule demande pour beaucoup de mails.
        let mut groups: HashMap<(String, u32, Destination), Vec<(u64, Place)>> = HashMap::new();
        for (message, destination, places) in &waiting {
            for place in places {
                let is_concerned = match destination {
                    Destination::Trash => place.folder != trash.0,
                    Destination::Archive => traits.gmail || place.folder == "INBOX",
                    Destination::Inbox => traits.gmail || place.folder == archives.0,
                };
                if is_concerned {
                    let key = (place.folder.clone(), place.validity, *destination);
                    groups
                        .entry(key)
                        .or_default()
                        .push((*message, place.clone()));
                }
            }
        }
        for ((folder, validity, destination), members) in groups {
            match within(30, session.select(&folder)).await {
                // Une autre numérotation : ces repères désignent peut-être d'autres mails.
                Ok(opened) if opened.uid_validity.unwrap_or(0) != validity => continue,
                Ok(_) => {}
                Err(Failure::Declined(_)) => continue,
                Err(failure) => return Err(failure),
            }
            for chunk in members.chunks(200) {
                let uids = set(chunk.iter().map(|(_, place)| place.uid));
                // Chez Gmail, la réception n'est qu'une étiquette.
                let label = match destination {
                    Destination::Archive => Some("-X-GM-LABELS (\\Inbox)"),
                    Destination::Inbox => Some("+X-GM-LABELS (\\Inbox)"),
                    Destination::Trash => None,
                };
                if let Some(label) = label.filter(|_| traits.gmail) {
                    store(session, &uids, label).await?;
                    continue;
                }
                let target = match destination {
                    Destination::Archive => &archives,
                    Destination::Trash => &trash,
                    Destination::Inbox => &("INBOX".to_owned(), true),
                };
                if !target.1 {
                    // Déjà créé par un lot précédent : sans importance.
                    let _ = within(30, session.create(&target.0)).await;
                }
                if traits.moves {
                    within(120, session.uid_mv(&uids, &target.0)).await?;
                } else {
                    within(120, session.uid_copy(&uids, &target.0)).await?;
                    store(session, &uids, "+FLAGS.SILENT (\\Deleted)").await?;
                    if traits.precise {
                        within(60, async {
                            let gone = session.uid_expunge(&uids).await?;
                            gone.try_collect::<Vec<_>>().await
                        })
                        .await?;
                    }
                }
                let storage = lock(&self.storage);
                for (message, place) in chunk {
                    storage.left(*message, place)?;
                }
            }
        }
        let storage = lock(&self.storage);
        for (message, ..) in waiting {
            storage.moved(message)?;
        }
        Ok(())
    }

    async fn announce_reads(&self, session: &mut Mailbox) -> Result<(), Failure> {
        let waiting = lock(&self.storage).unsent_reads(self.account.id)?;
        for (folder, entries) in waiting {
            // Un dossier disparu ou en lecture seule ne doit pas arrêter la synchronisation.
            let selected = within(30, session.select(&folder)).await;
            match selected {
                Ok(_) => {}
                Err(Failure::Declined(_)) => continue,
                Err(failure) => return Err(failure),
            }
            for chunk in entries.chunks(200) {
                let uids = set(chunk.iter().map(|(uid, _)| *uid));
                store(session, &uids, "+FLAGS.SILENT (\\Seen)").await?;
            }
            let ids: Vec<u64> = entries.iter().map(|(_, id)| *id).collect();
            lock(&self.storage).reads_sent(&ids)?;
        }
        Ok(())
    }

    async fn list(&self, session: &mut Mailbox) -> Result<Vec<Folder>, Failure> {
        within(60, async {
            let names = session.list(Some(""), Some("*")).await?;
            names
                .try_filter_map(|name| async move {
                    Ok(folders::describe(
                        name.name(),
                        name.delimiter(),
                        name.attributes(),
                    ))
                })
                .try_collect()
                .await
        })
        .await
    }

    /// Un passage complet : nouveaux mails, lectures faites ailleurs, mails supprimés.
    async fn pass(
        &mut self,
        session: &mut Mailbox,
        traits: &Traits,
        snapshots: &mut HashMap<String, Snapshot>,
    ) -> Result<(), Failure> {
        self.folders = self.list(session).await?;
        let chosen = folders::choose(self.folders.clone());
        let names: HashSet<String> = chosen.iter().map(|f| f.name.clone()).collect();
        let mut works = Vec::new();
        for folder in chosen {
            let name = folder.name.clone();
            match self.survey(session, folder, snapshots).await {
                Ok(work) => works.extend(work),
                // Un dossier interdit ne prive pas des autres.
                Err(Failure::Declined(reason)) => {
                    eprintln!("Dossier {name} laissé de côté : {reason}");
                }
                Err(failure) => return Err(failure),
            }
        }

        // Un lot par dossier à tour de rôle : les mails récents arrivent tous en premier.
        let total: usize = works.iter().map(|w| w.total).sum();
        let mut importing = works.iter().any(|w| w.missing.len() > BATCH);
        loop {
            let mut idle = true;
            for work in &mut works {
                if work.missing.is_empty() {
                    continue;
                }
                idle = false;
                self.read_batch(session, traits, work).await?;
                self.serve(session).await?;
            }
            if idle {
                break;
            }
            if importing {
                let left: usize = works.iter().map(|w| w.missing.len()).sum();
                self.say(Status::Importing {
                    done: total - left,
                    total,
                });
                importing = left > 0;
            }
        }

        // Les disparitions viennent après les arrivées : un mail déplacé garde ainsi son identité.
        let removed = {
            let mut storage = lock(&self.storage);
            for work in &works {
                storage.forget(work.id, &work.gone)?;
            }
            storage.keep_folders(self.account.id, &names)?;
            storage.sweep(self.account.id, Utc::now().timestamp())?
        };
        if !removed.is_empty() {
            (self.emit)(Event::Removed(removed));
        }
        for work in works {
            if work.settled {
                snapshots.insert(work.folder.name, work.snapshot);
            }
        }
        Ok(())
    }

    /// Compare un dossier avec ce qui est déjà sur l'ordinateur. `None` si rien n'a bougé.
    async fn survey(
        &self,
        session: &mut Mailbox,
        folder: Folder,
        snapshots: &HashMap<String, Snapshot>,
    ) -> Result<Option<Work>, Failure> {
        let snapshot = state(session, &folder.name).await?;
        if snapshots.get(&folder.name) == Some(&snapshot) {
            return Ok(None);
        }
        let opened = within(60, session.examine(&folder.name)).await?;
        let on_server = within(120, session.uid_search("UNDELETED")).await?;
        let unseen = within(120, session.uid_search("UNSEEN")).await?;

        let (id, known) = {
            let storage = lock(&self.storage);
            let id = storage.folder(
                self.account.id,
                &folder.name,
                opened.uid_validity.unwrap_or(0),
            )?;
            (id, storage.known(id)?)
        };
        let mut missing: Vec<u32> = on_server
            .iter()
            .copied()
            .filter(|uid| !known.contains_key(uid))
            .collect();
        missing.sort_unstable();
        let gone = known
            .keys()
            .copied()
            .filter(|uid| !on_server.contains(uid))
            .collect();
        let reads: Vec<(u64, bool)> = known
            .iter()
            .filter(|(uid, _)| on_server.contains(uid))
            .filter_map(|(uid, (message, read))| {
                let now = !unseen.contains(uid);
                (*read)
                    .filter(|read| *read != now && folder.role != Role::Sent)
                    .map(|_| (*message, now))
            })
            .collect();
        let reads = lock(&self.storage).set_read(reads)?;
        if !reads.is_empty() {
            (self.emit)(Event::Read(reads));
        }
        Ok(Some(Work {
            folder,
            id,
            total: on_server.len(),
            missing,
            gone,
            snapshot,
            settled: true,
        }))
    }

    fn tries(&self, folder: &str, uid: u32) -> u8 {
        self.attempts
            .get(&(folder.to_owned(), uid))
            .copied()
            .unwrap_or(0)
    }

    fn failed(&mut self, folder: &str, uids: &[u32]) {
        for uid in uids {
            *self.attempts.entry((folder.to_owned(), *uid)).or_default() += 1;
        }
    }

    /// Lit les mails manquants les plus récents d'un dossier.
    async fn read_batch(
        &mut self,
        session: &mut Mailbox,
        traits: &Traits,
        work: &mut Work,
    ) -> Result<(), Failure> {
        let name = work.folder.name.clone();
        within(60, session.examine(&name)).await?;

        let start = work.missing.len().saturating_sub(BATCH);
        let candidates = work.missing[start..].to_vec();
        let sizes = sizes(session, &candidates).await?;

        // Un mail qui a déjà fait échouer un lot est relu seul, puis laissé de côté.
        let (mut small, mut single, mut bytes, mut taken) = (Vec::new(), Vec::new(), 0_u32, 0);
        for uid in candidates.iter().rev() {
            let size = sizes.get(uid).copied();
            if taken > 0 && bytes.saturating_add(size.unwrap_or(0).min(WHOLE)) > BATCH_BYTES {
                break;
            }
            taken += 1;
            match (size, self.tries(&name, *uid)) {
                // Supprimé entre-temps.
                (None, _) => {}
                (Some(_), 3..) => {
                    eprintln!("Mail illisible laissé sur le serveur : {name}, n° {uid}");
                }
                (Some(size), 0) if size <= WHOLE => {
                    bytes += size;
                    small.push(*uid);
                }
                (Some(size), _) => {
                    bytes += size.min(START_OF_LARGE);
                    single.push((*uid, size));
                }
            }
        }
        work.missing.truncate(work.missing.len() - taken);

        let labels = if traits.gmail { " X-GM-LABELS" } else { "" };
        let mut received = Vec::new();
        if !small.is_empty() {
            let query = format!("(UID FLAGS INTERNALDATE{labels} BODY.PEEK[])");
            match fetch(session, &set(small.iter().copied()), &query).await {
                Ok(list) => received.extend(list.iter().filter_map(|f| accept(f, true))),
                Err(failure) => {
                    if matches!(failure, Failure::Garbled(_)) {
                        self.failed(&name, &small);
                    }
                    return Err(failure);
                }
            }
        }
        for (uid, size) in single {
            let complete = size <= WHOLE;
            let structure = if self.tries(&name, uid) == 0 {
                " BODYSTRUCTURE"
            } else {
                ""
            };
            let body = if complete {
                "BODY.PEEK[]".to_owned()
            } else {
                format!("BODY.PEEK[]<0.{START_OF_LARGE}>")
            };
            let query = format!("(UID FLAGS INTERNALDATE{labels}{structure} {body})");
            match fetch(session, &uid.to_string(), &query).await {
                Ok(list) => received.extend(list.iter().filter_map(|f| accept(f, complete))),
                Err(failure) => {
                    if matches!(failure, Failure::Garbled(_)) {
                        self.failed(&name, &[uid]);
                    }
                    return Err(failure);
                }
            }
        }
        // Une réponse incomplète ne doit pas passer pour un mail absent.
        let lost: Vec<u32> = candidates[candidates.len() - taken..]
            .iter()
            .copied()
            .filter(|uid| sizes.contains_key(uid) && self.tries(&name, *uid) < 3)
            .filter(|uid| !received.iter().any(|r| r.uid == *uid))
            .collect();
        if !lost.is_empty() {
            self.failed(&name, &lost);
            work.settled = false;
        }
        self.keep(session, work, received, &sizes).await
    }

    /// Contrôle l'origine des mails lus, puis les range.
    async fn keep(
        &mut self,
        session: &mut Mailbox,
        work: &mut Work,
        received: Vec<Received>,
        sizes: &HashMap<u32, u32>,
    ) -> Result<(), Failure> {
        let role = work.folder.role;
        let name = work.folder.name.clone();
        let service = maildowze_trust::service_for(&self.account.server.host);
        let letters: Vec<Letter> = received
            .into_iter()
            .map(|r| compose::open(r, role, &self.account.address))
            .collect();

        let checker = self.checker.clone();
        let checked: Vec<(Letter, Verdict)> = futures::stream::iter(letters)
            .map(|letter| {
                let checker = checker.clone();
                async move {
                    let verdict = if letter.outgoing {
                        Verdict::Proven
                    } else {
                        let raw = &letter.received.raw;
                        checker.check(raw, service, letter.received.complete).await
                    };
                    (letter, verdict)
                }
            })
            .buffered(16)
            .collect()
            .await;

        let mut batch: Vec<Arrival> = Vec::new();
        for (letter, mut verdict) in checked {
            let uid = letter.received.uid;
            let size = sizes.get(&uid).copied().unwrap_or(u32::MAX);
            // La signature couvre tout le mail : il faut l'avoir en entier pour la vérifier.
            if verdict == Verdict::NoProof && !letter.received.complete && size <= CHECKED_WHOLE {
                let whole = fetch(session, &uid.to_string(), "(UID BODY.PEEK[])").await?;
                if let Some(raw) = whole.iter().find_map(|f| f.body()) {
                    verdict = self.checker.check(raw, service, true).await;
                }
            }
            if verdict == Verdict::Unavailable && self.tries(&name, uid) < 2 {
                self.failed(&name, &[uid]);
                work.settled = false;
                continue;
            }
            batch.push(compose::finish(letter, verdict, role, &self.account));
        }
        let changed = lock(&self.storage).store(self.account.id, work.id, batch)?;
        if !changed.is_empty() {
            (self.emit)(Event::Messages(changed));
        }
        Ok(())
    }

    /// Va chercher une pièce jointe dans la boîte d'origine.
    async fn fetch_file(
        &self,
        session: &mut Mailbox,
        message: u64,
        position: usize,
        keep: bool,
    ) -> Result<(), Failure> {
        let (file, places) = {
            let storage = lock(&self.storage);
            (storage.file(message, position)?, storage.places(message)?)
        };
        let Some(mut file) = file else {
            return Ok(());
        };
        if file.content.is_none() {
            for place in places.iter().filter(|p| p.account == self.account.id) {
                within(60, session.examine(&place.folder)).await?;
                let whole = fetch(session, &place.uid.to_string(), "(UID BODY.PEEK[])").await?;
                file.content = whole
                    .iter()
                    .find_map(|f| f.body())
                    .and_then(|raw| maildowze_extract::file(raw, file.part));
                if file.content.is_some() {
                    break;
                }
            }
            if let Some(content) = &file.content
                && MediaKind::from_mime(&file.mime) != MediaKind::File
                && content.len() <= KEPT_FILE
            {
                lock(&self.storage).keep_file(message, position, content)?;
            }
        }
        deliver(&self.emit, &self.downloads, message, position, &file, keep);
        Ok(())
    }
}

/// Nom de connexion : l'adresse mail, sauf réglage contraire.
pub fn login_name(server: &Server, address: &Address) -> String {
    server
        .username
        .clone()
        .unwrap_or_else(|| address.to_string())
}

/// Remet une pièce jointe à l'interface, ou l'enregistre.
pub fn deliver(
    emit: &Emit,
    downloads: &std::path::Path,
    message: u64,
    index: usize,
    file: &KnownFile,
    keep: bool,
) {
    let event = match &file.content {
        None => Event::Failed("Cette pièce jointe n'est plus dans la boîte d'origine.".into()),
        Some(content) if keep => match download::save(downloads, &file.name, content) {
            Ok(()) => Event::Downloaded { message, index },
            Err(error) => Event::Failed(format!("Enregistrement impossible : {error}")),
        },
        Some(content) => Event::Preview {
            message,
            index,
            data: preview(&file.mime, content),
        },
    };
    emit(event);
}

async fn state(session: &mut Mailbox, folder: &str) -> Result<Snapshot, Failure> {
    let query = "(MESSAGES UIDNEXT UIDVALIDITY UNSEEN)";
    let status = within(60, session.status(folder, query)).await?;
    Ok((
        status.uid_validity,
        status.uid_next,
        status.exists,
        status.unseen,
    ))
}

/// Attend cette durée. Rend `false` dès que l'ordinateur sort de veille : les connexions
/// ouvertes avant sont alors presque toujours mortes.
async fn pause(duration: Duration) -> bool {
    let step = Duration::from_secs(10);
    let end = Instant::now() + duration;
    while let Some(left) = end.checked_duration_since(Instant::now()) {
        let before = SystemTime::now();
        tokio::time::sleep(left.min(step)).await;
        if before.elapsed().is_ok_and(|e| e > step * 3) {
            return false;
        }
    }
    true
}

fn set(uids: impl Iterator<Item = u32>) -> String {
    uids.map(|uid| uid.to_string())
        .collect::<Vec<_>>()
        .join(",")
}

async fn fetch(session: &mut Mailbox, uids: &str, query: &str) -> Result<Vec<Fetch>, Failure> {
    within(300, async {
        session.uid_fetch(uids, query).await?.try_collect().await
    })
    .await
}

async fn store(session: &mut Mailbox, uids: &str, change: &str) -> Result<(), Failure> {
    within(60, async {
        let updates = session.uid_store(uids, change).await?;
        updates.try_collect::<Vec<_>>().await
    })
    .await?;
    Ok(())
}

async fn sizes(session: &mut Mailbox, uids: &[u32]) -> Result<HashMap<u32, u32>, Failure> {
    let list = fetch(session, &set(uids.iter().copied()), "(UID RFC822.SIZE)").await?;
    Ok(list
        .iter()
        .filter_map(|f| Some((f.uid?, f.size?)))
        .collect())
}

fn accept(fetch: &Fetch, complete: bool) -> Option<Received> {
    Some(Received {
        uid: fetch.uid?,
        raw: fetch.body()?.to_vec(),
        complete,
        read: fetch.flags().any(|f| f == Flag::Seen),
        received: fetch
            .internal_date()
            .map_or_else(Utc::now, |d| d.with_timezone(&Utc)),
        is_labelled_sent: fetch
            .gmail_labels()
            .is_some_and(|labels| labels.iter().any(|l| l.ends_with("\\Sent"))),
        files: fetch
            .bodystructure()
            .filter(|_| !complete)
            .map(compose::files),
    })
}
