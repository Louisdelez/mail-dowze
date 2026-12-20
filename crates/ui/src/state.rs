use std::collections::BTreeMap;

use chrono::Utc;
use dioxus::prelude::*;
use maildowze_core::{
    Address, Attachment, Command, ConnectError, ConversationKey, ConversationView, Directory,
    Event, Inbox, Preferences, Status, sample,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Conversations,
    Requests,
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
    Failed(ConnectError),
}

/// Message en cours d'écriture, gardé quand on change de conversation.
#[derive(Clone, Default, PartialEq)]
pub struct Draft {
    pub text: String,
    pub attachments: Vec<Attachment>,
}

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
    pub files: Signal<BTreeMap<FileKey, FileState>>,
    pub notice: Signal<Option<String>>,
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
            files: Signal::new(BTreeMap::new()),
            notice: Signal::new(None),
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
        let has_draft = self
            .drafts
            .peek()
            .get(&key)
            .is_some_and(|d| !d.text.trim().is_empty() || !d.attachments.is_empty());
        let is_empty = self
            .views
            .peek()
            .iter()
            .any(|v| v.key == key && v.last.is_none());
        if is_empty && !has_draft {
            self.inbox.write().leave(&key);
        }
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
        for message in messages.drain(..) {
            let key = inbox.insert(message);
            for_selected |= selected == Some(&key);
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
            Event::Disconnected(address) => {
                self.accounts.write().retain(|(a, _)| *a != address);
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
