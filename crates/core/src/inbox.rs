use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::address::{Address, title_case};
use crate::directory::{Certification, Directory};
use crate::message::{Attachment, AuthStatus, Delivery, Direction, Message, Origin};

/// Ce qui identifie une conversation.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ConversationKey {
    Contact(u32),
    Brand(String),
    Organisation(String),
    Person(Address),
    /// Expéditeur non prouvé : toujours à part, même s'il prétend être un contact.
    /// L'utilisateur peut lui faire confiance, sans ouvrir la conversation du vrai contact.
    Unproven(Address),
    /// Plusieurs personnes dans le même échange, sans l'utilisateur.
    Group(BTreeSet<Address>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Person,
    Company,
    Group,
}

/// Contact de l'utilisateur. `keys` rattache des identités entières : une personne,
/// ou une entreprise avec toutes ses adresses.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Contact {
    pub id: u32,
    pub name: String,
    pub kind: Kind,
    pub keys: BTreeSet<ConversationKey>,
    pub addresses: BTreeSet<Address>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Decision {
    Accepted,
    Blocked,
}

/// Tout ce que l'utilisateur a décidé : à conserver, car rien ne permet de le recalculer.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preferences {
    contacts: Vec<Contact>,
    #[serde(with = "pairs")]
    decisions: BTreeMap<ConversationKey, Decision>,
    started: BTreeSet<Address>,
    /// Groupes créés ici, même sans message.
    #[serde(default)]
    groups: BTreeSet<BTreeSet<Address>>,
    next_contact: u32,
    /// Conversations rangées à part. Un nouveau message ne les en sort pas.
    #[serde(default)]
    archived: BTreeSet<ConversationKey>,
    /// Boîte affichée. `None` : toutes ensemble.
    #[serde(default)]
    shown: Option<Address>,
    /// Nom que voient les destinataires.
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub settings: Settings,
}

/// Réglages de l'app. Les valeurs par défaut sont celles d'une messagerie : notifications,
/// et l'app reste ouverte en fond quand on ferme sa fenêtre.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    /// Pas de notification de nouveau message.
    #[serde(default)]
    pub quiet: bool,
    /// Fermer la fenêtre quitte l'app, qui ne reçoit plus rien.
    #[serde(default)]
    pub close_quits: bool,
    /// Ne pas demander à GitHub si une nouvelle version existe.
    #[serde(default)]
    pub no_update_check: bool,
    /// Le téléphone accède à ce PC (par le compte, de partout).
    #[serde(default)]
    pub phone: bool,
    /// … et aussi directement sur le Wi-Fi de la maison.
    #[serde(default)]
    pub phone_lan: bool,
}

/// Une clé de conversation n'est pas un texte : la table s'écrit comme une liste de paires.
mod pairs {
    use super::{BTreeMap, ConversationKey, Decision, Deserialize};
    use serde::{Deserializer, Serializer};

    pub fn serialize<S: Serializer>(
        map: &BTreeMap<ConversationKey, Decision>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(map)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<BTreeMap<ConversationKey, Decision>, D::Error> {
        Ok(Vec::deserialize(deserializer)?.into_iter().collect())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkError {
    UnknownConversation,
    AlreadyLinked(String),
}

impl fmt::Display for LinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownConversation => f.write_str("Cette conversation n'existe plus."),
            Self::AlreadyLinked(name) => write!(f, "Cette adresse appartient déjà à {name}."),
        }
    }
}

impl std::error::Error for LinkError {}

/// Résumé d'une conversation, prêt à afficher. Les messages se lisent avec [`Inbox::messages`].
#[derive(Clone, Debug, PartialEq)]
pub struct ConversationView {
    pub key: ConversationKey,
    pub title: String,
    /// Service affiché seulement si deux conversations portent le même nom.
    pub distinction: Option<String>,
    pub kind: Kind,
    pub certification: Option<Certification>,
    pub addresses: Vec<Address>,
    pub last: Option<Arc<Message>>,
    pub unread: usize,
    /// Ni accepté, ni déjà contacté : on propose de l'ajouter ou de le bloquer.
    pub is_unknown: bool,
    pub is_archived: bool,
    /// Adresses auxquelles partira la réponse. Vide : l'expéditeur n'en accepte pas.
    pub recipients: Vec<Address>,
}

/// Une adresse, séparée selon la boîte qui a reçu ses messages et selon que son identité est
/// prouvée ou non.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct Sender {
    address: Address,
    /// Participants du groupe, triés. Vide pour un échange à deux.
    members: Vec<Address>,
    unproven: bool,
    account: Address,
}

/// Messages d'un expéditeur, du plus ancien au plus récent, avec leurs totaux tenus à jour :
/// la liste s'affiche ainsi sans relire toute la boîte.
#[derive(Clone, Debug, PartialEq)]
struct Bucket {
    key: ConversationKey,
    messages: Vec<Arc<Message>>,
    unread: usize,
    sent: usize,
    archived: usize,
    verified: usize,
}

impl Bucket {
    fn new(key: ConversationKey) -> Self {
        Self {
            key,
            messages: Vec::new(),
            unread: 0,
            sent: 0,
            archived: 0,
            verified: 0,
        }
    }

    fn count(&mut self, message: &Message, add: bool) {
        let incoming = message.direction == Direction::Incoming;
        for (total, concerned) in [
            (&mut self.unread, !message.read),
            (&mut self.sent, !incoming),
            (&mut self.archived, message.origin == Origin::Archive),
            (
                &mut self.verified,
                incoming && message.auth == AuthStatus::Verified,
            ),
        ] {
            if concerned {
                *total = if add { *total + 1 } else { *total - 1 };
            }
        }
    }

    fn position(&self, at: DateTime<Utc>, id: u64) -> Result<usize, usize> {
        self.messages
            .binary_search_by_key(&(at, id), |m| (m.at, m.id))
    }

    fn insert(&mut self, message: Arc<Message>) {
        if let Err(index) = self.position(message.at, message.id) {
            self.count(&message, true);
            self.messages.insert(index, message);
        }
    }

    fn remove(&mut self, at: DateTime<Utc>, id: u64) -> Option<Arc<Message>> {
        let index = self.position(at, id).ok()?;
        let message = self.messages.remove(index);
        self.count(&message, false);
        Some(message)
    }
}

/// Les messages gardent leur adresse d'origine ; les conversations en sont déduites.
/// Fusionner ou séparer des adresses est donc toujours réversible.
#[derive(Clone, Debug, Default)]
pub struct Inbox {
    directory: Directory,
    /// Boîtes de l'utilisateur : il ne compte pas parmi les participants d'un groupe.
    mine: BTreeSet<Address>,
    preferences: Preferences,
    senders: BTreeMap<Sender, Bucket>,
    index: HashMap<u64, (Sender, DateTime<Utc>)>,
    next_message: u64,
    /// Conversation ouverte sans message dans la boîte affichée : elle reste visible.
    held: Option<ConversationKey>,
}

/// Ce que valent les auteurs d'un groupe.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Standing {
    Known,
    Unknown,
    Blocked,
}

/// Messages d'une conversation, chacun dans la boîte affichée ou non, et ses adresses.
type Group<'a> = (Vec<(&'a Bucket, bool)>, BTreeSet<Address>);

impl Inbox {
    pub fn new(directory: Directory) -> Self {
        Self {
            directory,
            ..Self::default()
        }
    }

    pub fn preferences(&self) -> &Preferences {
        &self.preferences
    }

    /// Nouvelle liste des entreprises vérifiées.
    pub fn set_directory(&mut self, directory: Directory) {
        self.directory = directory;
        self.regroup();
    }

    pub fn directory(&self) -> &Directory {
        &self.directory
    }

    pub fn settings_mut(&mut self) -> &mut Settings {
        &mut self.preferences.settings
    }

    /// Ce message est déjà là.
    pub fn has(&self, id: u64) -> bool {
        self.index.contains_key(&id)
    }

    /// Change le nom que voient les destinataires.
    pub fn rename_me(&mut self, name: &str) {
        self.preferences.name = name.trim().to_owned();
    }

    pub fn restore(&mut self, preferences: Preferences) {
        self.preferences = preferences;
        self.regroup();
    }

    /// Indique les boîtes de l'utilisateur, et reclasse les groupes si elles ont changé.
    pub fn own(&mut self, accounts: impl IntoIterator<Item = Address>) {
        let mine: BTreeSet<Address> = accounts.into_iter().map(|a| a.canonical()).collect();
        if mine == self.mine {
            return;
        }
        self.mine = mine;
        self.index.clear();
        for bucket in std::mem::take(&mut self.senders).into_values() {
            for message in bucket.messages {
                self.place(message);
            }
        }
    }

    /// Boîte affichée, ou toutes.
    pub fn shown(&self) -> Option<&Address> {
        self.preferences.shown.as_ref()
    }

    pub fn show(&mut self, account: Option<Address>) {
        self.preferences.shown = account;
        self.held = None;
    }

    fn is_shown(&self, sender: &Sender) -> bool {
        self.shown()
            .is_none_or(|account| sender.account == *account)
    }

    fn base_key(&self, address: &Address) -> ConversationKey {
        if let Some(brand) = self.directory.brand_for(address) {
            return ConversationKey::Brand(brand.id.clone());
        }
        if address.is_role() && !address.is_public_provider() {
            return ConversationKey::Organisation(address.organisation_domain().to_owned());
        }
        ConversationKey::Person(address.canonical())
    }

    /// Conversation d'une adresse dont l'identité est prouvée.
    pub fn key_for(&self, address: &Address) -> ConversationKey {
        let canonical = address.canonical();
        let base = self.base_key(address);
        let contacts = &self.preferences.contacts;
        contacts
            .iter()
            .find(|c| c.addresses.contains(&canonical))
            .or_else(|| contacts.iter().find(|c| c.keys.contains(&base)))
            .map_or(base, |c| ConversationKey::Contact(c.id))
    }

    /// Participants d'un échange à plusieurs, triés. Un mail envoyé en nombre par une entreprise
    /// reste dans la conversation de cette entreprise.
    fn members(&self, message: &Message) -> Vec<Address> {
        let is_mailing = message.direction == Direction::Incoming
            && (message.address.is_role() || self.directory.brand_for(&message.address).is_some());
        if message.others.is_empty() || message.auth == AuthStatus::Unproven || is_mailing {
            return Vec::new();
        }
        let members: BTreeSet<Address> = std::iter::once(&message.address)
            .chain(&message.others)
            .map(Address::canonical)
            .filter(|a| !self.mine.contains(a))
            .collect();
        if members.len() < 2 {
            return Vec::new();
        }
        members.into_iter().collect()
    }

    fn sender_key(&self, sender: &Sender) -> ConversationKey {
        if sender.unproven {
            ConversationKey::Unproven(sender.address.clone())
        } else if !sender.members.is_empty() {
            ConversationKey::Group(sender.members.iter().cloned().collect())
        } else {
            self.key_for(&sender.address)
        }
    }

    /// Recalcule la conversation de chaque expéditeur après un changement de contact.
    fn regroup(&mut self) {
        let keys: Vec<_> = self.senders.keys().map(|s| self.sender_key(s)).collect();
        for (bucket, key) in self.senders.values_mut().zip(keys) {
            bucket.key = key;
        }
    }

    /// Range un nouveau message, dont l'identifiant est attribué ici.
    pub fn add(&mut self, message: Message) -> ConversationKey {
        self.insert(Message {
            id: self.next_message + 1,
            ..message
        })
    }

    /// Range un message déjà identifié, ou remplace sa version précédente.
    pub fn insert(&mut self, message: Message) -> ConversationKey {
        self.remove(message.id);
        self.place(Arc::new(message))
    }

    fn place(&mut self, message: Arc<Message>) -> ConversationKey {
        self.next_message = self.next_message.max(message.id);
        let sender = Sender {
            address: message.address.canonical(),
            members: self.members(&message),
            unproven: message.auth == AuthStatus::Unproven,
            account: message.account.clone(),
        };
        self.index.insert(message.id, (sender.clone(), message.at));
        if !self.senders.contains_key(&sender) {
            let key = self.sender_key(&sender);
            self.senders.insert(sender.clone(), Bucket::new(key));
        }
        let bucket = self.senders.get_mut(&sender).expect("créé juste avant");
        bucket.insert(message);
        bucket.key.clone()
    }

    pub fn remove(&mut self, id: u64) -> Option<Arc<Message>> {
        let (sender, at) = self.index.remove(&id)?;
        let bucket = self.senders.get_mut(&sender)?;
        let message = bucket.remove(at, id);
        if bucket.messages.is_empty() {
            self.senders.remove(&sender);
        }
        message
    }

    /// Conversation où se trouve ce message.
    pub fn key_of(&self, id: u64) -> Option<ConversationKey> {
        let (sender, _) = self.index.get(&id)?;
        self.senders.get(sender).map(|bucket| bucket.key.clone())
    }

    /// Modifie un message en place, sans le changer de conversation.
    pub fn update(&mut self, id: u64, change: impl FnOnce(&mut Message)) {
        let Some((sender, at)) = self.index.get(&id) else {
            return;
        };
        let Some(bucket) = self.senders.get_mut(sender) else {
            return;
        };
        if let Some(mut message) = bucket.remove(*at, id) {
            change(Arc::make_mut(&mut message));
            bucket.insert(message);
        }
    }

    /// Ouvre une conversation avec une adresse, même sans message.
    pub fn start(&mut self, address: &Address) -> ConversationKey {
        let key = self.key_for(address);
        self.preferences.started.insert(address.canonical());
        self.accept(&key);
        self.hold(key.clone());
        key
    }

    /// Ouvre une conversation avec plusieurs personnes.
    pub fn start_group(&mut self, addresses: &[Address]) -> ConversationKey {
        let members: BTreeSet<Address> = addresses
            .iter()
            .map(Address::canonical)
            .filter(|a| !self.mine.contains(a))
            .collect();
        match members.first() {
            Some(only) if members.len() == 1 => return self.start(&only.clone()),
            _ => {}
        }
        let key = ConversationKey::Group(members.clone());
        self.preferences.groups.insert(members);
        self.accept(&key);
        self.hold(key.clone());
        key
    }

    /// Garde visible une conversation ouverte, même vide dans la boîte affichée.
    pub fn hold(&mut self, key: ConversationKey) {
        self.held = Some(key);
    }

    /// Referme une conversation. Commencée sans rien y écrire, elle ne laisse pas de trace.
    pub fn leave(&mut self, key: &ConversationKey) {
        if self.held.as_ref() == Some(key) {
            self.held = None;
        }
        if matches!(key, ConversationKey::Contact(_))
            || self.senders.values().any(|b| b.key == *key)
        {
            return;
        }
        if let ConversationKey::Group(members) = key {
            if self.preferences.groups.remove(members) {
                self.preferences.decisions.remove(key);
            }
            return;
        }
        let started: BTreeSet<Address> = self
            .preferences
            .started
            .iter()
            .filter(|a| self.key_for(a) != *key)
            .cloned()
            .collect();
        if started.len() < self.preferences.started.len() {
            self.preferences.started = started;
            self.preferences.decisions.remove(key);
        }
    }

    pub fn accept(&mut self, key: &ConversationKey) {
        self.preferences
            .decisions
            .insert(key.clone(), Decision::Accepted);
    }

    /// Revient sur une confiance accordée : la conversation retourne dans les demandes.
    pub fn distrust(&mut self, key: &ConversationKey) {
        self.preferences.decisions.remove(key);
    }

    pub fn block(&mut self, key: &ConversationKey) {
        self.preferences
            .decisions
            .insert(key.clone(), Decision::Blocked);
    }

    /// Range la conversation à part, ou l'en sort. Renvoie tous ses messages.
    pub fn archive(&mut self, key: &ConversationKey, archived: bool) -> Vec<u64> {
        if archived {
            self.preferences.archived.insert(key.clone());
            self.held = None;
        } else {
            self.preferences.archived.remove(key);
        }
        self.ids(key)
    }

    /// Efface la conversation dans la boîte affichée. Renvoie les messages retirés.
    ///
    /// Les contacts et les décisions restent : un prochain message arrivera au même endroit.
    pub fn clear(&mut self, key: &ConversationKey) -> Vec<u64> {
        let ids = self.ids(key);
        for id in &ids {
            self.remove(*id);
        }
        self.held = None;
        let started = self.preferences.started.clone();
        self.preferences.started = started
            .into_iter()
            .filter(|a| self.key_for(a) != *key)
            .collect();
        if let ConversationKey::Group(members) = key {
            self.preferences.groups.remove(members);
        }
        ids
    }

    fn ids(&self, key: &ConversationKey) -> Vec<u64> {
        self.buckets(key)
            .flat_map(|b| &b.messages)
            .map(|m| m.id)
            .collect()
    }

    /// Marque la conversation comme lue et renvoie les messages qui ne l'étaient pas.
    pub fn mark_read(&mut self, key: &ConversationKey) -> Vec<u64> {
        let ids: Vec<u64> = self
            .buckets(key)
            .filter(|b| b.unread > 0)
            .flat_map(|b| &b.messages)
            .filter(|m| !m.read)
            .map(|m| m.id)
            .collect();
        for id in &ids {
            self.update(*id, |m| m.read = true);
        }
        ids
    }

    /// Range un message envoyé depuis cette boîte. Renvoie `false` si la conversation n'en accepte pas.
    pub fn send(
        &mut self,
        key: &ConversationKey,
        account: Address,
        text: &str,
        quote: Option<String>,
        attachments: Vec<Attachment>,
        at: DateTime<Utc>,
    ) -> bool {
        let text = text.trim();
        if text.is_empty() && attachments.is_empty() {
            return false;
        }
        let mut recipients = self
            .conversation(key)
            .map_or_else(Vec::new, |c| c.recipients)
            .into_iter();
        let Some(address) = recipients.next() else {
            return false;
        };
        // La réponse reste dans la conversation d'où elle part.
        let auth = if matches!(key, ConversationKey::Unproven(_)) {
            AuthStatus::Unproven
        } else {
            AuthStatus::Verified
        };
        self.add(Message {
            id: 0,
            account,
            address,
            others: recipients.collect(),
            direction: Direction::Outgoing,
            auth,
            origin: Origin::Live,
            subject: None,
            text: text.to_owned(),
            quote,
            links: Vec::new(),
            attachments,
            at,
            read: true,
            delivery: Delivery::Done,
        });
        true
    }

    /// Ajoute une adresse à un correspondant. Ses messages rejoignent la conversation.
    pub fn link_address(
        &mut self,
        key: &ConversationKey,
        address: &Address,
    ) -> Result<ConversationKey, LinkError> {
        let view = self
            .conversation(key)
            .ok_or(LinkError::UnknownConversation)?;
        if matches!(
            key,
            ConversationKey::Unproven(_) | ConversationKey::Group(_)
        ) {
            return Err(LinkError::UnknownConversation);
        }
        let canonical = address.canonical();
        if let ConversationKey::Contact(other) = self.key_for(address)
            && ConversationKey::Contact(other) != *key
        {
            let name = self
                .contact(other)
                .map_or_else(String::new, |c| c.name.clone());
            return Err(LinkError::AlreadyLinked(name));
        }
        let preferences = &mut self.preferences;
        let id = if let ConversationKey::Contact(id) = key {
            *id
        } else {
            preferences.next_contact += 1;
            let id = preferences.next_contact;
            preferences.contacts.push(Contact {
                id,
                name: view.title,
                kind: view.kind,
                keys: BTreeSet::from([key.clone()]),
                addresses: BTreeSet::new(),
            });
            id
        };
        if let Some(contact) = preferences.contacts.iter_mut().find(|c| c.id == id) {
            contact.addresses.insert(canonical.clone());
        }
        preferences.started.insert(canonical);
        self.regroup();
        let new_key = ConversationKey::Contact(id);
        self.accept(&new_key);
        Ok(new_key)
    }

    /// Retire une adresse ajoutée à la main. Ses messages retrouvent leur conversation.
    pub fn unlink_address(&mut self, key: &ConversationKey, address: &Address) {
        let ConversationKey::Contact(id) = key else {
            return;
        };
        let canonical = address.canonical();
        let contact = self.preferences.contacts.iter_mut().find(|c| c.id == *id);
        if contact.is_some_and(|c| c.addresses.remove(&canonical)) {
            self.regroup();
            let separate = self.key_for(&canonical);
            self.accept(&separate);
        }
    }

    /// Vrai si l'adresse a été ajoutée à la main, donc peut être retirée.
    pub fn is_linked(&self, key: &ConversationKey, address: &Address) -> bool {
        matches!(key, ConversationKey::Contact(id)
            if self.contact(*id).is_some_and(|c| c.addresses.contains(&address.canonical())))
    }

    fn contact(&self, id: u32) -> Option<&Contact> {
        self.preferences.contacts.iter().find(|c| c.id == id)
    }

    /// Nom d'un contact qui utilise réellement cette adresse, pour signaler une imitation.
    pub fn impersonated(&self, key: &ConversationKey) -> Option<String> {
        let ConversationKey::Unproven(address) = key else {
            return None;
        };
        let real = self.key_for(address);
        self.views_of(None)
            .into_iter()
            .find(|c| c.key == real && !c.is_unknown)
            .map(|c| c.title)
    }

    /// Messages de cette conversation dans la boîte affichée.
    fn buckets<'a>(&'a self, key: &'a ConversationKey) -> impl Iterator<Item = &'a Bucket> {
        self.senders
            .iter()
            .filter(move |(sender, bucket)| bucket.key == *key && self.is_shown(sender))
            .map(|(_, bucket)| bucket)
    }

    /// Messages d'une conversation, du plus ancien au plus récent.
    pub fn messages(&self, key: &ConversationKey) -> Vec<Arc<Message>> {
        let mut messages: Vec<_> = self
            .buckets(key)
            .flat_map(|b| b.messages.iter().cloned())
            .collect();
        messages.sort_by_key(|m| (m.at, m.id));
        messages
    }

    pub fn conversation(&self, key: &ConversationKey) -> Option<ConversationView> {
        self.views().into_iter().find(|c| c.key == *key)
    }

    /// Conversations avec des gens connus, la plus récente en premier.
    pub fn conversations(&self) -> Vec<ConversationView> {
        self.views().into_iter().filter(|c| !c.is_unknown).collect()
    }

    /// Expéditeurs inconnus, à ajouter ou bloquer. Rien n'est jeté : les mails classés en spam
    /// par le fournisseur y arrivent aussi.
    pub fn requests(&self) -> Vec<ConversationView> {
        self.views().into_iter().filter(|c| c.is_unknown).collect()
    }

    /// Conversations dont un message contient ce texte.
    pub fn search(&self, query: &str) -> BTreeSet<ConversationKey> {
        let query = query.to_lowercase();
        let found = |text: &str| text.to_lowercase().contains(&query);
        self.senders
            .iter()
            .filter(|(sender, _)| self.is_shown(sender))
            .map(|(_, bucket)| bucket)
            .filter(|b| {
                b.messages
                    .iter()
                    .any(|m| found(&m.text) || m.subject.as_deref().is_some_and(found))
            })
            .map(|b| b.key.clone())
            .collect()
    }

    /// Conversations non bloquées de la boîte affichée, la plus récente en premier.
    pub fn views(&self) -> Vec<ConversationView> {
        self.views_of(self.shown())
    }

    /// Correspondants connus, toutes boîtes confondues, pour choisir à qui écrire.
    pub fn contacts(&self) -> Vec<ConversationView> {
        self.views_of(None)
            .into_iter()
            .filter(|c| !c.is_unknown && !c.recipients.is_empty())
            .filter(|c| !matches!(c.key, ConversationKey::Unproven(_)))
            .collect()
    }

    fn views_of(&self, account: Option<&Address>) -> Vec<ConversationView> {
        let mut groups: BTreeMap<ConversationKey, Group<'_>> = BTreeMap::new();
        for (sender, bucket) in &self.senders {
            let is_shown = account.is_none_or(|a| sender.account == *a);
            let group = groups.entry(bucket.key.clone()).or_default();
            group.0.push((bucket, is_shown));
            if sender.members.is_empty() {
                group.1.insert(sender.address.clone());
            } else {
                group.1.extend(sender.members.iter().cloned());
            }
        }
        for members in &self.preferences.groups {
            let key = ConversationKey::Group(members.clone());
            groups.entry(key).or_default().1.extend(members.clone());
        }
        for address in &self.preferences.started {
            let group = groups.entry(self.key_for(address)).or_default();
            group.1.insert(address.clone());
        }
        // Un groupe ne vaut que par ceux qui y écrivent : connus, inconnus ou tous bloqués.
        let standing: HashMap<ConversationKey, Standing> = groups
            .keys()
            .filter(|key| matches!(key, ConversationKey::Group(_)))
            .map(|key| (key.clone(), self.standing(key)))
            .collect();
        groups.retain(|key, _| standing.get(key) != Some(&Standing::Blocked));
        let mut views: Vec<_> = groups
            .into_iter()
            .filter(|(key, _)| self.preferences.decisions.get(key) != Some(&Decision::Blocked))
            .filter(|(key, (buckets, _))| {
                buckets.is_empty()
                    || buckets.iter().any(|(_, is_shown)| *is_shown)
                    || self.held.as_ref() == Some(key)
            })
            .map(|(key, (buckets, addresses))| {
                let is_vouched = standing.get(&key) == Some(&Standing::Known);
                let mut view = self.view(key, &buckets, addresses);
                view.is_unknown &= !is_vouched;
                view
            })
            .collect();

        let mut titles: HashMap<String, usize> = HashMap::new();
        for view in &views {
            *titles.entry(view.title.to_lowercase()).or_default() += 1;
        }
        for view in &mut views {
            if titles[&view.title.to_lowercase()] > 1 {
                view.distinction = view.addresses.first().map(Address::service);
            }
        }
        // Une conversation encore vide vient d'être commencée : elle passe devant.
        views.sort_by_key(|view| {
            let last = view.last.as_ref().map(|m| (m.at, m.id));
            (last.is_some(), std::cmp::Reverse(last))
        });
        views
    }

    fn standing(&self, group: &ConversationKey) -> Standing {
        let mut all_blocked = true;
        let mut writers = 0;
        for (sender, bucket) in self.senders.iter().filter(|(_, b)| b.key == *group) {
            if bucket.sent == bucket.messages.len() {
                all_blocked = false;
                continue;
            }
            writers += 1;
            let key = self.key_for(&sender.address);
            let decision = self.preferences.decisions.get(&key);
            all_blocked &= decision == Some(&Decision::Blocked);
            let is_familiar = || {
                self.senders
                    .values()
                    .any(|b| b.key == key && (b.sent > 0 || b.archived > 0))
            };
            if decision == Some(&Decision::Accepted) || decision.is_none() && is_familiar() {
                return Standing::Known;
            }
        }
        if all_blocked && writers > 0 {
            Standing::Blocked
        } else {
            Standing::Unknown
        }
    }

    /// Nom sous lequel l'utilisateur connaît cette adresse.
    pub fn name_of(&self, address: &Address) -> String {
        match self.key_for(address) {
            ConversationKey::Contact(id) => self.contact(id).map(|c| c.name.clone()),
            ConversationKey::Brand(id) => self.directory.brand(&id).map(|b| b.name.clone()),
            _ => None,
        }
        .unwrap_or_else(|| address.short_name())
    }

    fn group_title(&self, members: &BTreeSet<Address>) -> String {
        const NAMED: usize = 3;
        let mut names: Vec<String> = members.iter().map(|a| self.name_of(a)).collect();
        if names.len() > NAMED + 1 {
            let more = names.len() - NAMED;
            names.truncate(NAMED);
            names.push(format!("{more} autres"));
        }
        let last = names.pop().unwrap_or_default();
        if names.is_empty() {
            last
        } else {
            format!("{} et {last}", names.join(", "))
        }
    }

    fn view(
        &self,
        key: ConversationKey,
        buckets: &[(&Bucket, bool)],
        addresses: BTreeSet<Address>,
    ) -> ConversationView {
        // Le contenu vient de la boîte affichée ; la confiance vaut pour toutes les boîtes.
        let shown = || buckets.iter().filter(|(_, shown)| *shown).map(|(b, _)| *b);
        let last = shown()
            .filter_map(|b| b.messages.last())
            .max_by_key(|m| (m.at, m.id))
            .cloned();

        let (title, kind) = match &key {
            ConversationKey::Contact(id) => self.contact(*id).map_or_else(
                || (String::new(), Kind::Person),
                |c| (c.name.clone(), c.kind),
            ),
            ConversationKey::Brand(id) => (
                self.directory
                    .brand(id)
                    .map_or_else(|| id.clone(), |b| b.name.clone()),
                Kind::Company,
            ),
            ConversationKey::Organisation(domain) => (
                title_case(domain.split('.').next().unwrap_or(domain)),
                Kind::Company,
            ),
            ConversationKey::Person(address) | ConversationKey::Unproven(address) => {
                (address.short_name(), Kind::Person)
            }
            ConversationKey::Group(members) => (self.group_title(members), Kind::Group),
        };

        // Le badge suit la marque certifiée, y compris rangée dans un contact. Il demande au
        // moins un message dont l'origine a été vérifiée.
        let certification = match &key {
            ConversationKey::Brand(id) => Some(id),
            ConversationKey::Contact(id) => self.contact(*id).and_then(|c| {
                c.keys.iter().find_map(|k| match k {
                    ConversationKey::Brand(id) => Some(id),
                    _ => None,
                })
            }),
            _ => None,
        }
        .filter(|_| buckets.iter().any(|(b, _)| b.verified > 0))
        .and_then(|id| self.directory.brand(id))
        .and_then(|b| b.certification.clone());

        let unproven = matches!(key, ConversationKey::Unproven(_));
        let trusted = self.preferences.decisions.get(&key) == Some(&Decision::Accepted);
        let familiar = buckets.iter().any(|(b, _)| b.sent > 0 || b.archived > 0);
        let recipients: Vec<Address> = if unproven && !trusted {
            Vec::new()
        } else if kind == Kind::Group {
            // Les adresses du dernier message, telles qu'elles sont écrites.
            last.as_ref()
                .map(|m| {
                    std::iter::once(&m.address)
                        .chain(&m.others)
                        .filter(|a| !self.mine.contains(&a.canonical()))
                        .cloned()
                        .collect()
                })
                .unwrap_or_else(|| addresses.iter().cloned().collect::<Vec<_>>())
                .into_iter()
                .filter(|a| !a.is_no_reply())
                .collect()
        } else {
            last.as_ref()
                .map(|m| m.address.clone())
                .or_else(|| addresses.first().cloned())
                .filter(|a| !a.is_no_reply())
                .into_iter()
                .collect()
        };

        ConversationView {
            title,
            distinction: None,
            kind,
            certification,
            addresses: addresses.into_iter().collect(),
            last,
            unread: shown().map(|b| b.unread).sum(),
            is_unknown: !(trusted || (familiar && !unproven)),
            recipients,
            is_archived: self.preferences.archived.contains(&key),
            key,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::directory::{Brand, BrandDomain};

    fn a(s: &str) -> Address {
        Address::parse(s).unwrap()
    }

    fn mail(from: &str, minute: i64) -> Message {
        Message {
            id: 0,
            account: a("moi@dowze.ch"),
            address: a(from),
            others: vec![],
            direction: Direction::Incoming,
            auth: AuthStatus::Verified,
            origin: Origin::Live,
            subject: None,
            text: format!("de {from}"),
            quote: None,
            links: vec![],
            attachments: vec![],
            at: DateTime::from_timestamp(minute * 60, 0).unwrap(),
            read: false,
            delivery: Delivery::Done,
        }
    }

    fn inbox() -> Inbox {
        Inbox::new(Directory::new(vec![Brand {
            id: "facebook".into(),
            name: "Facebook".into(),
            domains: vec![
                BrandDomain {
                    domain: "facebook.com".into(),
                    automated_only: false,
                },
                BrandDomain {
                    domain: "facebookmail.com".into(),
                    automated_only: true,
                },
            ],
            certification: Some(Certification {
                verified_on: "1er décembre 2026".into(),
                method: "test".into(),
            }),
        }]))
    }

    #[test]
    fn chaque_boite_montre_ses_messages_et_partage_les_contacts() {
        let mut i = inbox();
        let work = a("moi@travail.ch");
        let paul = i.add(Message {
            origin: Origin::Archive,
            text: "perso".into(),
            ..mail("paul@exemple.ch", 1)
        });
        i.add(Message {
            account: work.clone(),
            text: "travail".into(),
            ..mail("paul@exemple.ch", 2)
        });
        i.add(Message {
            origin: Origin::Archive,
            ..mail("lea@exemple.ch", 3)
        });
        assert_eq!(i.messages(&paul).len(), 2);

        i.show(Some(work));
        let views = i.views();
        assert_eq!(views.len(), 1);
        assert_eq!(views[0].last.as_ref().unwrap().text, "travail");
        assert_eq!(views[0].unread, 1);
        // Connu dans une boîte, connu partout.
        assert!(!views[0].is_unknown);
        assert_eq!(i.contacts().len(), 2);
        assert_eq!(i.mark_read(&paul).len(), 1);
        assert!(i.search("perso").is_empty());

        // Léa n'a rien écrit dans cette boîte : sa conversation s'ouvre vide.
        let lea = i.start(&a("lea@exemple.ch"));
        assert_eq!(i.conversation(&lea).unwrap().last, None);
        assert_eq!(i.views()[0].key, lea);
        i.leave(&lea);
        assert!(i.conversation(&lea).is_none());

        i.show(None);
        assert_eq!(i.views().len(), 2);
    }

    #[test]
    fn une_conversation_abandonnee_ne_laisse_pas_de_trace() {
        let mut i = inbox();
        let before = i.preferences().clone();
        let key = i.start(&a("nouveau@exemple.ch"));
        assert!(i.conversation(&key).is_some());
        i.leave(&key);
        assert!(i.views().is_empty());
        assert_eq!(*i.preferences(), before);
    }

    #[test]
    fn les_anciennes_preferences_restent_lisibles() {
        let old =
            r#"{"contacts":[],"decisions":[],"started":["paul@exemple.ch"],"next_contact":3}"#;
        let preferences: Preferences = serde_json::from_str(old).unwrap();
        assert_eq!(preferences.next_contact, 3);
        assert_eq!(preferences.shown, None);
    }

    #[test]
    fn une_adresse_une_conversation() {
        let mut i = inbox();
        let first = i.add(mail("louis@gmail.com", 1));
        assert_eq!(first, i.add(mail("louis@gmail.com", 2)));
        assert_ne!(first, i.add(mail("louis@outlook.com", 3)));
    }

    #[test]
    fn facebook_tient_dans_une_seule_conversation_certifiee() {
        let mut i = inbox();
        let key = i.add(mail("security@facebookmail.com", 1));
        assert_eq!(key, i.add(mail("friendupdates@facebookmail.com", 2)));
        assert_eq!(key, i.add(mail("support@facebook.com", 3)));
        let view = i.conversation(&key).unwrap();
        assert_eq!(
            (view.title.as_str(), i.messages(&key).len()),
            ("Facebook", 3)
        );
        assert!(view.certification.is_some());
    }

    #[test]
    fn un_faux_facebook_reste_dehors() {
        let mut i = inbox();
        let real = i.add(mail("security@facebookmail.com", 1));
        for fake in [
            "security@facebookmail.com.exemple.ru",
            "facebook@gmail.com",
            "info@faceb00k.com",
        ] {
            let key = i.add(mail(fake, 2));
            assert_ne!(key, real, "{fake}");
            assert!(
                i.conversation(&key).unwrap().certification.is_none(),
                "{fake}"
            );
        }
    }

    #[test]
    fn un_employe_ne_parle_pas_pour_l_entreprise() {
        let mut i = inbox();
        let company = i.add(mail("info@atelier-nord.ch", 1));
        assert_eq!(company, i.add(mail("no-reply@news.atelier-nord.ch", 2)));
        assert_ne!(company, i.add(mail("jean@atelier-nord.ch", 3)));
        assert_ne!(
            i.add(mail("jean@facebook.com", 4)),
            ConversationKey::Brand("facebook".into())
        );
        assert_eq!(i.conversation(&company).unwrap().title, "Atelier Nord");
    }

    #[test]
    fn un_mail_falsifie_n_entre_jamais_chez_le_contact() {
        let mut i = inbox();
        let key = i.add(mail("louis@gmail.com", 1));
        i.accept(&key);
        let fake = i.add(Message {
            auth: AuthStatus::Unproven,
            ..mail("louis@gmail.com", 2)
        });
        assert_ne!(fake, key);
        assert_eq!(i.messages(&key).len(), 1);
        let view = i.conversation(&fake).unwrap();
        assert!(view.is_unknown && view.recipients.is_empty() && view.certification.is_none());
        assert_eq!(i.impersonated(&fake).as_deref(), Some("Louis"));
        assert!(i.link_address(&fake, &a("x@y.ch")).is_err());
    }

    #[test]
    fn faire_confiance_permet_de_repondre_sans_toucher_au_vrai_contact() {
        let mut i = inbox();
        let now = DateTime::from_timestamp(999_999, 0).unwrap();
        let real = i.add(mail("louis@gmail.com", 1));
        i.accept(&real);
        let unproven = |minute| Message {
            auth: AuthStatus::Unproven,
            ..mail("louis@gmail.com", minute)
        };
        let key = i.add(unproven(2));
        assert!(!i.send(&key, a("moi@dowze.ch"), "Salut", None, vec![], now));

        i.accept(&key);
        assert!(i.send(&key, a("moi@dowze.ch"), "Salut", None, vec![], now));
        assert_eq!(i.add(unproven(3)), key);
        assert_eq!(i.messages(&key).len(), 3);
        assert_eq!(i.messages(&real).len(), 1);
        assert_eq!((i.conversations().len(), i.requests().len()), (2, 0));

        i.distrust(&key);
        assert_eq!((i.conversations().len(), i.requests().len()), (1, 1));
        assert!(!i.send(&key, a("moi@dowze.ch"), "Encore", None, vec![], now));
    }

    #[test]
    fn ajouter_puis_retirer_une_adresse_est_reversible() {
        let mut i = inbox();
        let gmail = i.add(mail("louis@gmail.com", 1));
        let work = i.add(mail("l.martin@atelier-nord.ch", 2));
        i.accept(&gmail);
        let merged = i
            .link_address(&gmail, &a("l.martin@atelier-nord.ch"))
            .unwrap();
        let view = i.conversation(&merged).unwrap();
        assert_eq!(
            (view.title.as_str(), i.messages(&merged).len()),
            ("Louis", 2)
        );
        assert_eq!(view.recipients, [a("l.martin@atelier-nord.ch")]);
        assert!(i.conversation(&work).is_none());

        i.unlink_address(&merged, &a("l.martin@atelier-nord.ch"));
        assert_eq!(i.messages(&merged).len(), 1);
        assert_eq!(i.messages(&work).len(), 1);
    }

    #[test]
    fn une_adresse_n_appartient_qu_a_un_contact() {
        let mut i = inbox();
        let louis = i.add(mail("louis@gmail.com", 1));
        let marie = i.add(mail("marie@proton.me", 2));
        i.link_address(&louis, &a("perso@exemple.ch")).unwrap();
        assert_eq!(
            i.link_address(&marie, &a("perso@exemple.ch")),
            Err(LinkError::AlreadyLinked("Louis".into()))
        );
    }

    #[test]
    fn une_entreprise_liee_garde_son_badge_et_ses_futures_adresses() {
        let mut i = inbox();
        let key = i.add(mail("security@facebookmail.com", 1));
        let linked = i.link_address(&key, &a("pub@agence-exemple.ch")).unwrap();
        assert_eq!(i.add(mail("nouveau@facebookmail.com", 2)), linked);
        let view = i.conversation(&linked).unwrap();
        assert!(view.certification.is_some());
        assert_eq!(view.kind, Kind::Company);
    }

    #[test]
    fn un_inconnu_est_visible_puis_ajoute_ou_bloque() {
        let mut i = inbox();
        let key = i.add(mail("nina@proton.me", 1));
        assert_eq!((i.conversations().len(), i.requests().len()), (0, 1));
        i.accept(&key);
        assert_eq!((i.conversations().len(), i.requests().len()), (1, 0));
        i.block(&key);
        i.add(mail("nina@proton.me", 2));
        assert_eq!((i.conversations().len(), i.requests().len()), (0, 0));
    }

    #[test]
    fn repondre_a_un_inconnu_suffit_a_l_ajouter() {
        let mut i = inbox();
        let key = i.add(mail("nina@proton.me", 1));
        assert!(i.send(
            &key,
            a("moi@dowze.ch"),
            "Bonjour",
            None,
            vec![],
            DateTime::from_timestamp(999, 0).unwrap()
        ));
        assert!(!i.conversation(&key).unwrap().is_unknown);
    }

    #[test]
    fn deux_louis_sont_distingues() {
        let mut i = inbox();
        i.add(mail("louis@gmail.com", 1));
        i.add(mail("marie@proton.me", 2));
        assert!(i.requests().iter().all(|c| c.distinction.is_none()));
        i.add(mail("louis@mondomaine.ch", 3));
        let shown: Vec<_> = i.requests().into_iter().map(|c| c.distinction).collect();
        assert_eq!(
            shown,
            [Some("mondomaine.ch".into()), None, Some("Gmail".into())]
        );
    }

    #[test]
    fn envoyer_part_vers_la_derniere_adresse_sauf_noreply() {
        let mut i = inbox();
        let now = DateTime::from_timestamp(999_999, 0).unwrap();
        let louis = i.add(mail("louis@gmail.com", 1));
        assert!(!i.send(&louis, a("moi@dowze.ch"), "   ", None, vec![], now));
        assert!(i.send(&louis, a("moi@dowze.ch"), " Salut ", None, vec![], now));
        let last = i.messages(&louis).pop().unwrap();
        assert_eq!(
            (last.text.as_str(), last.address.clone()),
            ("Salut", a("louis@gmail.com"))
        );
        let shop = i.add(mail("no-reply@boutique.ch", 2));
        assert!(!i.send(&shop, a("moi@dowze.ch"), "Bonjour", None, vec![], now));
    }

    #[test]
    fn lire_ne_touche_que_la_conversation() {
        let mut i = inbox();
        let louis = i.add(mail("louis@gmail.com", 1));
        let marie = i.add(mail("marie@proton.me", 2));
        i.mark_read(&louis);
        assert_eq!(i.conversation(&louis).unwrap().unread, 0);
        assert_eq!(i.conversation(&marie).unwrap().unread, 1);
    }

    #[test]
    fn l_historique_est_connu_mais_pas_les_spams() {
        let mut i = inbox();
        let from = |address, origin, auth| Message {
            origin,
            auth,
            ..mail(address, 1)
        };
        i.add(from(
            "marie@proton.me",
            Origin::Archive,
            AuthStatus::Unchecked,
        ));
        i.add(from("spam@exemple.ru", Origin::Spam, AuthStatus::Verified));
        i.add(from(
            "faux@gmail.com",
            Origin::Archive,
            AuthStatus::Unproven,
        ));
        let titles = |views: Vec<ConversationView>| -> Vec<String> {
            views.into_iter().map(|v| v.title).collect()
        };
        assert_eq!(titles(i.conversations()), ["Marie"]);
        assert_eq!(i.requests().len(), 2);
    }

    #[test]
    fn remplacer_ou_retirer_un_message_garde_des_totaux_justes() {
        let mut i = inbox();
        let key = i.insert(Message {
            id: 7,
            ..mail("marie@proton.me", 1)
        });
        i.insert(Message {
            id: 7,
            ..mail("marie@proton.me", 3)
        });
        assert_eq!((i.messages(&key).len(), i.views()[0].unread), (1, 1));
        assert_eq!(i.mark_read(&key), [7]);
        assert_eq!(i.views()[0].unread, 0);
        assert!(i.mark_read(&key).is_empty());
        assert_eq!(i.add(mail("marie@proton.me", 2)), key);
        assert_eq!(i.messages(&key)[0].id, 8);
        i.remove(7);
        i.remove(8);
        assert!(i.views().is_empty());
    }

    #[test]
    fn les_decisions_survivent_a_un_redemarrage() {
        let mut i = inbox();
        let louis = i.add(mail("louis@gmail.com", 1));
        let merged = i.link_address(&louis, &a("louis@atelier.ch")).unwrap();
        let nina = i.add(mail("nina@proton.me", 1));
        i.block(&nina);
        let saved = serde_json::to_string(i.preferences()).unwrap();

        let mut again = inbox();
        again.add(mail("louis@gmail.com", 1));
        again.add(mail("nina@proton.me", 1));
        again.restore(serde_json::from_str(&saved).unwrap());
        assert_eq!(again.add(mail("louis@atelier.ch", 2)), merged);
        assert_eq!(again.views().len(), 1);
        assert_eq!(again.messages(&merged).len(), 2);
    }

    #[test]
    fn un_echange_a_plusieurs_forme_un_groupe() {
        let mut i = inbox();
        i.own([a("moi@dowze.ch"), a("moi@travail.ch")]);
        let to_all = |from: &str, others: &[&str], minute| Message {
            others: others.iter().map(|o| a(o)).collect(),
            ..mail(from, minute)
        };
        let key = i.add(to_all("marie@proton.me", &["paul@exemple.ch"], 1));
        // Mon autre boîte n'est pas un participant de plus.
        assert_eq!(
            key,
            i.add(to_all(
                "paul@exemple.ch",
                &["moi@travail.ch", "marie@proton.me"],
                2
            ))
        );
        let alone = i.add(to_all("marie@proton.me", &["moi@travail.ch"], 3));
        assert_eq!(alone, ConversationKey::Person(a("marie@proton.me")));

        let view = i.conversation(&key).unwrap();
        assert_eq!(
            (view.title.as_str(), view.kind),
            ("Marie et Paul", Kind::Group)
        );
        assert_eq!(view.recipients.len(), 2);
        assert!(view.is_unknown);
        i.accept(&alone);
        assert!(!i.conversation(&key).unwrap().is_unknown);

        let now = DateTime::from_timestamp(999_999, 0).unwrap();
        assert!(i.send(&key, a("moi@dowze.ch"), "Salut", None, vec![], now));
        assert_eq!(i.messages(&key).len(), 3);
        assert_eq!(
            i.start_group(&[a("paul@exemple.ch"), a("marie@proton.me")]),
            key
        );

        // Une entreprise qui écrit à beaucoup de monde garde sa propre conversation.
        let news = i.add(to_all("info@boutique.ch", &["x@exemple.ch"], 5));
        assert!(matches!(news, ConversationKey::Organisation(_)));
        // Un faux membre n'entre pas dans le groupe.
        let fake = i.add(Message {
            auth: AuthStatus::Unproven,
            ..to_all("marie@proton.me", &["paul@exemple.ch"], 6)
        });
        assert!(matches!(fake, ConversationKey::Unproven(_)));
    }

    #[test]
    fn un_groupe_tenu_par_des_bloques_disparait() {
        let mut i = inbox();
        let alone = i.add(mail("pub@exemple.ru", 1));
        let group = i.add(Message {
            others: vec![a("x@exemple.ru")],
            ..mail("pub@exemple.ru", 2)
        });
        assert!(i.conversation(&group).is_some());
        i.block(&alone);
        assert!(i.conversation(&group).is_none());
    }

    #[test]
    fn archiver_range_a_part_et_effacer_garde_le_contact() {
        let mut i = inbox();
        let key = i.add(mail("marie@proton.me", 1));
        i.accept(&key);
        assert_eq!(i.archive(&key, true), [1]);
        i.add(mail("marie@proton.me", 2));
        assert!(i.conversation(&key).unwrap().is_archived);
        assert_eq!(i.archive(&key, false), [1, 2]);
        assert!(!i.conversation(&key).unwrap().is_archived);

        assert_eq!(i.clear(&key), [1, 2]);
        assert!(i.views().is_empty());
        i.add(mail("marie@proton.me", 3));
        assert!(!i.conversation(&key).unwrap().is_unknown);
    }

    #[test]
    fn une_tres_grosse_boite_reste_rapide() {
        let mut i = inbox();
        for n in 0..100_000_i64 {
            i.insert(Message {
                id: n as u64 + 1,
                ..mail(&format!("p{}@exemple{}.ch", n % 3_000, n % 50), 200_000 - n)
            });
        }
        let start = std::time::Instant::now();
        assert_eq!(i.views().len(), 3_000);
        assert!(start.elapsed().as_millis() < 1_000);
    }
}
