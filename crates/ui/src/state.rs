use std::collections::BTreeMap;

use chrono::{Duration, Utc};
use dioxus::prelude::*;
use maildowze_core::{
    AccountInfo, Address, Attachment, Command, ConnectError, ConversationKey, ConversationView,
    Direction, Directory, Event, Inbox, Kind, Message, Origin, Outgoing, OutgoingFile, Preferences,
    RememberedBox, Status, sample,
};

use crate::chrome::{Notice, WindowChrome};
use crate::composer::{data_url, excerpt};
use crate::format::preview;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Conversations,
    Requests,
    Archived,
}

impl Section {
    pub fn of(view: &ConversationView) -> Self {
        if view.is_archived {
            Self::Archived
        } else if view.is_unknown {
            Self::Requests
        } else {
            Self::Conversations
        }
    }
}

/// Ce qu'affiche la partie droite.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Pane {
    Thread,
    NewMessage,
    Accounts,
    AddAccount,
}

#[derive(Clone, PartialEq, Eq)]
pub enum Phase {
    /// La base se déverrouille.
    Opening,
    Broken(String),
    /// Aucune boîte connectée.
    Welcome,
    /// Faux messages : rien n'est enregistré ni envoyé.
    Demo,
    Mail,
}

/// Connexion d'une boîte en cours.
#[derive(Clone, PartialEq, Eq)]
pub enum Attempt {
    Idle,
    Running,
    /// La page du service est ouverte dans le navigateur, à cette adresse.
    InBrowser(String),
    Failed(ConnectError),
}

/// Compte Mail Dowze de cet ordinateur.
#[derive(Clone, Default, PartialEq)]
pub struct Cloud {
    /// Le moteur a dit s'il y a un compte.
    pub known: bool,
    pub info: Option<AccountInfo>,
    /// Connexion en cours.
    pub busy: bool,
    pub error: Option<String>,
}

/// Serveur du compte. `MAIL_DOWZE_SERVEUR` le change, pour les essais.
pub fn cloud_server() -> String {
    std::env::var("MAIL_DOWZE_SERVEUR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "https://dmail.dowze.ch".into())
}

/// Message en cours d'écriture, gardé quand on change de conversation.
#[derive(Clone, Default, PartialEq)]
pub struct Draft {
    pub text: String,
    pub files: Vec<OutgoingFile>,
    pub quote: Option<Quote>,
}

impl Draft {
    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty() && self.files.is_empty()
    }
}

/// Message auquel l'utilisateur a choisi de répondre.
#[derive(Clone, PartialEq)]
pub struct Quote {
    pub message: u64,
    pub text: String,
}

/// Au-delà, un message ouvre un nouvel échange au lieu de répondre au précédent.
const SAME_EXCHANGE: Duration = Duration::days(7);

/// Pièce jointe demandée à la boîte d'origine : message, puis position.
pub type FileKey = (u64, usize);

#[derive(Clone, PartialEq)]
pub enum FileState {
    Waiting,
    Saved,
    Shown(String),
}

#[derive(Clone, Copy, PartialEq)]
pub struct State {
    commands: Callback<Command>,
    pub phase: Signal<Phase>,
    pub inbox: Signal<Inbox>,
    pub views: Memo<Vec<ConversationView>>,
    pub accounts: Signal<Vec<(Address, Status)>>,
    pub attempt: Signal<Attempt>,
    pub pane: Signal<Pane>,
    pub menu_open: Signal<bool>,
    pub section: Signal<Section>,
    pub selected: Signal<Option<ConversationKey>>,
    pub profile_open: Signal<bool>,
    pub drafts: Signal<BTreeMap<ConversationKey, Draft>>,
    /// Change quand l'app remplace elle-même le texte en préparation.
    pub draft_turn: Signal<u32>,
    /// Nouvelle version publiée : numéro et page.
    pub update: Signal<Option<(String, String)>>,
    pub files: Signal<BTreeMap<FileKey, FileState>>,
    pub notice: Signal<Option<String>>,
    pub cloud: Signal<Cloud>,
    /// Boîtes du compte pas encore connectées sur cet ordinateur.
    pub remembered: Signal<Vec<RememberedBox>>,
    /// Dernières préférences enregistrées sur l'ordinateur.
    saved: Signal<Preferences>,
}

fn empty_inbox() -> Inbox {
    Inbox::new(Directory::builtin())
}

impl State {
    /// À appeler une seule fois, depuis l'app.
    pub fn new(commands: Callback<Command>) -> Self {
        let inbox = Signal::new(empty_inbox());
        Self {
            commands,
            phase: Signal::new(Phase::Opening),
            inbox,
            views: Memo::new(move || inbox.read().views()),
            accounts: Signal::new(Vec::new()),
            attempt: Signal::new(Attempt::Idle),
            pane: Signal::new(Pane::Thread),
            menu_open: Signal::new(false),
            section: Signal::new(Section::Conversations),
            selected: Signal::new(None),
            profile_open: Signal::new(false),
            drafts: Signal::new(BTreeMap::new()),
            draft_turn: Signal::new(0),
            update: Signal::new(None),
            files: Signal::new(BTreeMap::new()),
            notice: Signal::new(None),
            cloud: Signal::new(Cloud::default()),
            remembered: Signal::new(Vec::new()),
            saved: Signal::new(Preferences::default()),
        }
    }

    pub fn is_demo(&self) -> bool {
        *self.phase.read() == Phase::Demo
    }

    pub fn send(&self, command: Command) {
        self.commands.call(command);
    }

    /// Boîte affichée. `None` : toutes ensemble.
    pub fn shown_account(&self) -> Option<Address> {
        let accounts = self.accounts.read();
        match accounts.as_slice() {
            [(only, _)] => Some(only.clone()),
            _ => self.inbox.read().shown().cloned(),
        }
    }

    pub fn show_account(mut self, account: Option<Address>) {
        self.menu_open.set(false);
        self.pane.set(Pane::Thread);
        if self.inbox.peek().shown() != account.as_ref() {
            self.close();
            self.section.set(Section::Conversations);
            self.inbox.write().show(account);
        }
    }

    pub fn show_pane(mut self, pane: Pane) {
        self.menu_open.set(false);
        self.close();
        self.pane.set(pane);
    }

    /// Boîte d'où part un message : celle affichée, sinon celle qui a reçu le dernier.
    pub fn sender(&self, view: &ConversationView) -> Option<Address> {
        self.inbox
            .peek()
            .shown()
            .cloned()
            .or_else(|| view.last.as_ref().map(|m| m.account.clone()))
            .or_else(|| self.accounts.peek().first().map(|(a, _)| a.clone()))
    }

    pub fn open(mut self, key: ConversationKey) {
        if self.selected.peek().as_ref() != Some(&key) {
            self.leave();
        }
        let is_listed = self.views.peek().iter().any(|v| v.key == key);
        if !is_listed {
            self.inbox.write().hold(key.clone());
        }
        // Les aperçus pèsent lourd : seuls ceux de la conversation ouverte restent en mémoire.
        self.files
            .write()
            .retain(|_, state| !matches!(state, FileState::Shown(_)));
        self.pane.set(Pane::Thread);
        self.profile_open.set(false);
        self.selected.set(Some(key));
        self.read_selected();
    }

    pub fn close(mut self) {
        self.leave();
        self.profile_open.set(false);
        self.selected.set(None);
    }

    /// Une conversation ouverte puis quittée sans rien y écrire disparaît.
    fn leave(&mut self) {
        let Some(key) = self.selected.peek().clone() else {
            return;
        };
        let has_draft = self.drafts.peek().get(&key).is_some_and(|d| !d.is_empty());
        let is_empty = self
            .views
            .peek()
            .iter()
            .any(|v| v.key == key && v.last.is_none());
        if is_empty && !has_draft {
            self.inbox.write().leave(&key);
        }
    }

    /// Envoie le message en préparation dans cette conversation.
    pub fn send_draft(mut self, view: &ConversationView) {
        let draft = self.drafts.peek().get(&view.key).cloned();
        let Some(draft) = draft.filter(|d| !d.is_empty()) else {
            return;
        };
        if self.deliver(view, draft) {
            self.drafts.write().remove(&view.key);
            self.draft_turn += 1;
        }
    }

    /// Envoie des fichiers tout de suite, sans toucher au message en préparation.
    pub fn send_files(mut self, view: &ConversationView, files: Vec<OutgoingFile>) {
        self.deliver(
            view,
            Draft {
                files,
                ..Draft::default()
            },
        );
    }

    fn deliver(&mut self, view: &ConversationView, draft: Draft) -> bool {
        let Some(account) = self.sender(view) else {
            return false;
        };
        if self.is_demo() {
            let attachments = draft
                .files
                .iter()
                .map(|file| Attachment {
                    preview: data_url(file),
                    ..file.describe()
                })
                .collect();
            let quote = draft.quote.map(|q| q.text);
            let now = Utc::now();
            if !self
                .inbox
                .write()
                .send(&view.key, account, &draft.text, quote, attachments, now)
            {
                return false;
            }
        } else {
            let follows = match &draft.quote {
                Some(quote) => Some(quote.message),
                None => view
                    .last
                    .as_ref()
                    .filter(|m| Utc::now() - m.at < SAME_EXCHANGE)
                    .map(|m| m.id),
            };
            self.send(Command::Send(Outgoing {
                account,
                to: view.recipients.clone(),
                unproven: matches!(view.key, ConversationKey::Unproven(_)),
                follows,
                quote: draft.quote.map(|q| q.text),
                text: draft.text,
                files: draft.files,
            }));
        }
        // Répondre à une demande l'accepte : on la retrouve dans les conversations.
        if *self.section.peek() == Section::Requests {
            self.section.set(Section::Conversations);
        }
        true
    }

    /// Cite ce message dans la réponse en préparation.
    pub fn answer(mut self, message: &Message) {
        let Some(key) = self.selected.peek().clone() else {
            return;
        };
        self.drafts.write().entry(key).or_default().quote = Some(Quote {
            message: message.id,
            text: excerpt(message),
        });
        document::eval("document.getElementById('message-field')?.focus()");
    }

    /// Met un message à la corbeille.
    pub fn delete(mut self, id: u64) {
        self.inbox.write().remove(id);
        if !self.is_demo() {
            self.send(Command::Delete(vec![id]));
        }
    }

    /// Met toute la conversation à la corbeille.
    pub fn clear(mut self, key: &ConversationKey) {
        self.close();
        let ids = self.inbox.write().clear(key);
        self.drafts.write().remove(key);
        if !self.is_demo() && !ids.is_empty() {
            self.send(Command::Delete(ids));
        }
    }

    pub fn archive(mut self, key: &ConversationKey, archived: bool) {
        if archived {
            self.close();
        }
        let ids = self.inbox.write().archive(key, archived);
        if !self.is_demo() && !ids.is_empty() {
            self.send(Command::Archive(ids, archived));
        }
        if !archived {
            self.section.set(Section::Conversations);
        }
    }

    /// Notifications des nouveaux messages, comme une messagerie : pas pour les demandes ni les
    /// conversations archivées.
    fn announce(
        inbox: &Inbox,
        fresh: Vec<(ConversationKey, Message)>,
        selected: Option<&ConversationKey>,
    ) {
        let Some(chrome) = try_consume_context::<WindowChrome>() else {
            return;
        };
        let notices: Vec<Notice> = fresh
            .into_iter()
            .filter_map(|(key, message)| {
                let view = inbox.conversation(&key)?;
                if view.is_unknown || view.is_archived {
                    return None;
                }
                let author = (view.kind == Kind::Group).then(|| inbox.name_of(&message.address));
                Some(Notice {
                    title: view.title.clone(),
                    body: preview(&message, author.as_deref()),
                    is_shown: selected == Some(&key),
                })
            })
            .collect();
        // Beaucoup d'un coup, par exemple au retour du réseau : une seule notification.
        if notices.len() > 3 {
            chrome.notify.call(Notice {
                title: "Mail Dowze".into(),
                body: format!("{} nouveaux messages", notices.len()),
                is_shown: false,
            });
        } else {
            for notice in notices {
                chrome.notify.call(notice);
            }
        }
    }

    fn own_accounts(&mut self) {
        let accounts: Vec<Address> = self
            .accounts
            .peek()
            .iter()
            .map(|(a, _)| a.clone())
            .collect();
        self.inbox.write().own(accounts);
    }

    /// Marque comme lue la conversation affichée, ici et dans la boîte d'origine.
    pub fn read_selected(mut self) {
        let Some(key) = self.selected.peek().clone() else {
            return;
        };
        if *self.pane.peek() != Pane::Thread {
            return;
        }
        let is_unread = self
            .inbox
            .peek()
            .messages(&key)
            .iter()
            .any(|message| !message.read);
        if !is_unread {
            return;
        }
        let read = self.inbox.write().mark_read(&key);
        if *self.phase.peek() == Phase::Mail {
            self.send(Command::MarkRead(read));
        }
    }

    /// Connexion (ou inscription) au compte Mail Dowze.
    pub fn sign_in(mut self, email: String, password: String, name: String, create: bool) {
        {
            let mut cloud = self.cloud.write();
            cloud.busy = true;
            cloud.error = None;
        }
        self.send(Command::SignIn {
            server: cloud_server(),
            email,
            password,
            name,
            create,
        });
    }

    pub fn start_demo(mut self) {
        self.reset(sample::inbox(Utc::now()));
        self.accounts.set(
            sample::accounts()
                .map(|address| (address, Status::UpToDate))
                .to_vec(),
        );
        self.phase.set(Phase::Demo);
    }

    /// Repart d'une app vide, avec les préférences enregistrées.
    fn reset(&mut self, inbox: Inbox) {
        self.close();
        self.pane.set(Pane::Thread);
        self.menu_open.set(false);
        self.section.set(Section::Conversations);
        self.drafts.write().clear();
        self.files.write().clear();
        self.inbox.set(inbox);
    }

    /// Enregistre les décisions de l'utilisateur dès qu'elles changent.
    pub fn save_preferences(mut self) {
        let preferences = self.inbox.read().preferences().clone();
        let is_real = matches!(*self.phase.read(), Phase::Mail | Phase::Welcome);
        if is_real && preferences != *self.saved.peek() {
            self.saved.set(preferences.clone());
            self.send(Command::Save(preferences));
        }
    }

    /// Applique des nouvelles des boîtes mail. Rend `true` si la conversation affichée en reçoit.
    pub fn receive(mut self, events: Vec<Event>) -> bool {
        let selected = self.selected.peek().clone();
        let mut for_selected = false;
        // Un seul changement d'écran pour toutes les nouvelles arrivées ensemble.
        let mut messages = Vec::new();
        for event in events {
            match event {
                Event::Messages(new) => {
                    messages.extend(new);
                    continue;
                }
                _ => for_selected |= self.add(&mut messages, selected.as_ref()),
            }
            self.receive_one(event);
        }
        for_selected | self.add(&mut messages, selected.as_ref())
    }

    fn add(
        &mut self,
        messages: &mut Vec<maildowze_core::Message>,
        selected: Option<&ConversationKey>,
    ) -> bool {
        if messages.is_empty() {
            return false;
        }
        let mut inbox = self.inbox.write();
        let mut for_selected = false;
        let mut fresh = Vec::new();
        for message in messages.drain(..) {
            // Seulement ce qui arrive pendant que l'app tourne, pas l'historique.
            let is_fresh = message.direction == Direction::Incoming
                && message.origin == Origin::Live
                && !message.read
                && !inbox.has(message.id);
            let key = inbox.insert(message.clone());
            for_selected |= selected == Some(&key);
            if is_fresh {
                fresh.push((key, message));
            }
        }
        if !inbox.preferences().settings.quiet && *self.phase.peek() == Phase::Mail {
            Self::announce(&inbox, fresh, selected);
        }
        for_selected
    }

    fn receive_one(&mut self, event: Event) {
        match event {
            Event::Ready {
                accounts,
                preferences,
                messages,
            } => {
                let mut inbox = empty_inbox();
                inbox.own(accounts.iter().cloned());
                inbox.restore(preferences.clone());
                for message in messages {
                    inbox.insert(message);
                }
                if inbox.shown().is_some_and(|a| !accounts.contains(a)) {
                    inbox.show(None);
                }
                self.saved.set(preferences);
                self.inbox.set(inbox);
                self.phase.set(if accounts.is_empty() {
                    Phase::Welcome
                } else {
                    Phase::Mail
                });
                self.accounts.set(
                    accounts
                        .into_iter()
                        .map(|address| (address, Status::Connecting))
                        .collect(),
                );
            }
            Event::Connected(address) => {
                if *self.phase.peek() == Phase::Demo {
                    let mut inbox = empty_inbox();
                    inbox.restore(self.saved.peek().clone());
                    self.reset(inbox);
                    self.accounts.write().clear();
                }
                self.attempt.set(Attempt::Idle);
                let is_new = self.accounts.peek().iter().all(|(a, _)| *a != address);
                self.set_status(address.clone(), Status::Connecting);
                self.own_accounts();
                // La boîte ajoutée s'affiche aussitôt ; une boîte reconnectée ne change rien.
                if is_new {
                    self.show_account(if self.accounts.peek().len() > 1 {
                        Some(address)
                    } else {
                        None
                    });
                }
                self.phase.set(Phase::Mail);
            }
            Event::ConnectFailed(error) => self.attempt.set(Attempt::Failed(error)),
            Event::Authorizing(url) => {
                if *self.attempt.peek() != Attempt::Idle {
                    self.attempt.set(Attempt::InBrowser(url));
                }
            }
            Event::Disconnected(address) => {
                self.accounts.write().retain(|(a, _)| *a != address);
                self.own_accounts();
                if self.inbox.peek().shown() == Some(&address) {
                    self.inbox.write().show(None);
                }
                if self.accounts.peek().is_empty() {
                    self.close();
                    self.pane.set(Pane::Thread);
                    self.phase.set(Phase::Welcome);
                }
            }
            Event::Status(address, status) => self.set_status(address, status),
            Event::Messages(_) => unreachable!("traité avec les autres messages"),
            Event::Removed(ids) => {
                let mut inbox = self.inbox.write();
                for id in ids {
                    inbox.remove(id);
                }
            }
            Event::Update { version, page } => self.update.set(Some((version, page))),
            // Pour le pont du téléphone seulement.
            Event::Snapshot { .. } => {}
            Event::Directory(directory) => {
                if directory.version > self.inbox.peek().directory().version {
                    self.inbox.write().set_directory(directory);
                }
            }
            Event::Delivery(id, delivery) => {
                self.inbox
                    .write()
                    .update(id, |message| message.delivery = delivery);
            }
            Event::Returned { id, text, files } => {
                let Some(key) = self.inbox.peek().key_of(id) else {
                    return;
                };
                // Le message repris était le seul : la conversation ouverte reste affichée.
                if self.selected.peek().as_ref() == Some(&key) {
                    self.inbox.write().hold(key.clone());
                }
                let quote = self.inbox.write().remove(id).and_then(|m| m.quote.clone());
                let mut drafts = self.drafts.write();
                let draft = drafts.entry(key).or_default();
                draft.text = match draft.text.trim() {
                    "" => text,
                    written => format!("{text}\n{written}"),
                };
                draft.files.splice(0..0, files);
                if draft.quote.is_none() {
                    draft.quote = quote.map(|text| Quote { message: id, text });
                }
                drop(drafts);
                self.draft_turn += 1;
            }
            Event::Read(changes) => {
                let mut inbox = self.inbox.write();
                for (id, read) in changes {
                    inbox.update(id, |message| message.read = read);
                }
            }
            Event::Preview {
                message,
                index,
                data,
            } => {
                self.files
                    .write()
                    .insert((message, index), FileState::Shown(data));
            }
            Event::Downloaded { message, index } => {
                self.files
                    .write()
                    .insert((message, index), FileState::Saved);
            }
            Event::Failed(reason) => {
                self.files
                    .write()
                    .retain(|_, state| *state != FileState::Waiting);
                self.notice.set(Some(reason));
            }
            Event::Broken(reason) => self.phase.set(Phase::Broken(reason)),
            Event::Account(info) => {
                let mut cloud = self.cloud.write();
                cloud.known = true;
                cloud.busy = false;
                if info.is_some() {
                    cloud.error = None;
                }
                cloud.info = info;
            }
            Event::AccountFailed(reason) => {
                let mut cloud = self.cloud.write();
                cloud.busy = false;
                cloud.error = Some(reason);
            }
            Event::Remembered(boxes) => self.remembered.set(boxes),
            Event::Restored(preferences) => {
                // Réglages repris du compte, sur un ordinateur neuf.
                self.saved.set(preferences.clone());
                self.inbox.write().restore(preferences);
            }
        }
    }

    fn set_status(&mut self, address: Address, status: Status) {
        let mut accounts = self.accounts.write();
        match accounts.iter_mut().find(|(a, _)| *a == address) {
            Some((_, current)) => *current = status,
            None => accounts.push((address, status)),
        }
    }

    /// Demande une pièce jointe, pour la montrer ou l'enregistrer.
    pub fn ask_file(mut self, (message, index): FileKey, keep: bool) {
        if self.files.peek().get(&(message, index)) == Some(&FileState::Waiting) {
            return;
        }
        self.files
            .write()
            .insert((message, index), FileState::Waiting);
        self.send(if keep {
            Command::Download { message, index }
        } else {
            Command::Load { message, index }
        });
    }
}
