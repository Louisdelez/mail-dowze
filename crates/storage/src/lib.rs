//! Base locale chiffrée : messages, pièces jointes déjà vues, décisions de l'utilisateur.

mod vault;

use std::collections::{HashMap, HashSet};
use std::path::Path;

use chrono::DateTime;
use maildowze_core::{
    Address, Attachment, AuthStatus, Delivery, Direction, Message, Origin, Preferences, Security,
    Server,
};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

pub use rusqlite::Error;
pub use vault::{Vault, VaultError};

pub type Result<T> = std::result::Result<T, Error>;

/// À augmenter avec chaque changement de tables, en ajoutant l'étape correspondante.
const SCHEMA: &[&str] = &[
    "
CREATE TABLE accounts (
    id INTEGER PRIMARY KEY,
    address TEXT NOT NULL UNIQUE,
    host TEXT NOT NULL,
    port INTEGER NOT NULL,
    connected_at INTEGER NOT NULL
);
CREATE TABLE messages (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    account INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    -- Empreinte du mail : le même mail rangé dans deux dossiers n'apparaît qu'une fois.
    print TEXT NOT NULL,
    address TEXT NOT NULL,
    outgoing INTEGER NOT NULL,
    auth INTEGER NOT NULL,
    origin INTEGER NOT NULL,
    subject TEXT,
    text TEXT NOT NULL,
    links TEXT NOT NULL,
    at INTEGER NOT NULL,
    read INTEGER NOT NULL,
    -- Lu ici, mais pas encore annoncé au serveur.
    unsent_read INTEGER NOT NULL DEFAULT 0,
    UNIQUE (account, print)
);
CREATE TABLE attachments (
    message INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    part INTEGER NOT NULL,
    mime TEXT NOT NULL,
    details TEXT NOT NULL,
    content BLOB,
    PRIMARY KEY (message, position)
) WITHOUT ROWID;
CREATE TABLE folders (
    id INTEGER PRIMARY KEY,
    account INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    validity INTEGER NOT NULL,
    UNIQUE (account, name)
);
CREATE TABLE places (
    folder INTEGER NOT NULL REFERENCES folders(id) ON DELETE CASCADE,
    uid INTEGER NOT NULL,
    message INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    PRIMARY KEY (folder, uid)
) WITHOUT ROWID;
CREATE INDEX places_by_message ON places(message);
CREATE TABLE settings (name TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;
",
    "
ALTER TABLE accounts ADD COLUMN starttls INTEGER NOT NULL DEFAULT 0;
ALTER TABLE accounts ADD COLUMN username TEXT;
",
    "
ALTER TABLE accounts ADD COLUMN sender TEXT;
ALTER TABLE messages ADD COLUMN mail_id TEXT;
ALTER TABLE messages ADD COLUMN title TEXT;
-- Autres participants. Absent pour un mail rangé avant que l'app les retienne.
ALTER TABLE messages ADD COLUMN others TEXT;
ALTER TABLE messages ADD COLUMN quote TEXT;
-- Déplacement demandé ici, que le serveur ne connaît pas encore.
ALTER TABLE messages ADD COLUMN moving INTEGER;
CREATE TABLE outbox (
    message INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
    stage INTEGER NOT NULL,
    due INTEGER NOT NULL,
    tries INTEGER NOT NULL DEFAULT 0,
    failure TEXT,
    recipients TEXT NOT NULL,
    raw BLOB NOT NULL
);
-- Les mails seront relus une fois, pour connaître leurs participants.
DELETE FROM places;
",
];

/// Étapes d'un message qui part.
mod stage {
    pub const WAITING: u8 = 0;
    /// En cours de remise : s'il reste là, personne ne sait s'il est parti.
    pub const LEAVING: u8 = 1;
    /// Parti, mais pas encore rangé dans les messages envoyés de la boîte.
    pub const SENT: u8 = 2;
    pub const FAILED: u8 = 3;
    /// Rangé : attend d'être revu sur le serveur.
    pub const FILED: u8 = 4;
}

/// Un message resté sans réponse du serveur ne doit pas partir deux fois.
pub const UNSURE: &str = "La connexion a coupé pendant l'envoi. Il est peut-être déjà parti : vérifie avant de réessayer.";

/// Temps laissé à un message envoyé pour apparaître sur le serveur.
const SETTLING: i64 = 24 * 3600;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub id: i64,
    pub address: Address,
    pub server: Server,
    /// Serveur d'envoi, une fois connu.
    pub sender: Option<Server>,
    /// Moment de la première connexion : ce qui est plus ancien fait partie de l'historique.
    pub connected_at: i64,
}

/// Pièce jointe à conserver. `content` n'est gardé que pour un aperçu immédiat.
#[derive(Clone, Debug)]
pub struct StoredFile {
    pub attachment: Attachment,
    pub mime: String,
    pub part: usize,
    pub content: Option<Vec<u8>>,
}

/// Mail lu sur le serveur, prêt à être rangé.
#[derive(Clone, Debug)]
pub struct Arrival {
    pub uid: u32,
    pub print: String,
    pub mail_id: Option<String>,
    /// Objet complet, pour y répondre sous le même titre.
    pub title: Option<String>,
    pub message: Message,
    pub files: Vec<StoredFile>,
}

/// Message prêt à partir.
#[derive(Clone, Debug)]
pub struct Parcel {
    pub message: u64,
    pub recipients: Vec<Address>,
    pub raw: Vec<u8>,
    /// Moment du départ, en secondes.
    pub due: i64,
    /// Refus passagers du serveur.
    pub tries: u32,
}

/// Où retrouver un mail sur le serveur.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub account: i64,
    pub folder: String,
    pub uid: u32,
    /// Numérotation du dossier quand ce repère a été pris.
    pub validity: u32,
}

/// Pièce jointe connue, avec son contenu s'il est déjà sur l'ordinateur.
#[derive(Clone, Debug)]
pub struct KnownFile {
    pub name: String,
    pub mime: String,
    pub part: usize,
    pub content: Option<Vec<u8>>,
}

pub struct Storage {
    db: Connection,
}

impl Storage {
    /// Ouvre la base, ou la crée. Une mauvaise clé donne une erreur, jamais une base vide.
    pub fn open(path: &Path, key: &[u8; 32]) -> Result<Self> {
        let db = Connection::open(path)?;
        let hex: String = key.iter().map(|b| format!("{b:02x}")).collect();
        db.pragma_update(None, "key", format!("x'{hex}'"))?;
        db.query_row("SELECT count(*) FROM sqlite_master", [], |_| Ok(()))?;
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.pragma_update(None, "synchronous", "NORMAL")?;
        db.pragma_update(None, "foreign_keys", true)?;
        let mut storage = Self { db };
        storage.upgrade()?;
        storage.db.execute(
            "UPDATE outbox SET stage = ?1, failure = ?2 WHERE stage = ?3",
            params![stage::FAILED, UNSURE, stage::LEAVING],
        )?;
        Ok(storage)
    }

    fn upgrade(&mut self) -> Result<()> {
        let version: usize = self
            .db
            .pragma_query_value(None, "user_version", |r| r.get(0))?;
        for (index, step) in SCHEMA.iter().enumerate().skip(version) {
            let tx = self.db.transaction()?;
            tx.execute_batch(step)?;
            tx.pragma_update(None, "user_version", index + 1)?;
            tx.commit()?;
        }
        Ok(())
    }

    // Comptes

    pub fn accounts(&self) -> Result<Vec<Account>> {
        let mut query = self.db.prepare(
            "SELECT id, address, host, port, connected_at, starttls, username, sender
             FROM accounts ORDER BY id",
        )?;
        let rows = query.query_map([], |r| {
            Ok(Account {
                id: r.get(0)?,
                address: address(r, 1)?,
                server: Server {
                    host: r.get(2)?,
                    port: r.get(3)?,
                    security: if r.get(5)? {
                        Security::StartTls
                    } else {
                        Security::Tls
                    },
                    username: r.get(6)?,
                },
                sender: r
                    .get::<_, Option<String>>(7)?
                    .and_then(|text| serde_json::from_str(&text).ok()),
                connected_at: r.get(4)?,
            })
        })?;
        rows.collect()
    }

    /// Ajoute un compte, ou met à jour son serveur s'il est déjà connecté.
    pub fn save_account(&self, address: &Address, server: &Server, now: i64) -> Result<Account> {
        self.db.execute(
            "INSERT INTO accounts (address, host, port, connected_at, starttls, username)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (address) DO UPDATE
             SET host = ?2, port = ?3, starttls = ?5, username = ?6",
            params![
                address.to_string(),
                server.host,
                server.port,
                now,
                server.security == Security::StartTls,
                server.username
            ],
        )?;
        self.accounts()?
            .into_iter()
            .find(|a| a.address == *address)
            .ok_or(Error::QueryReturnedNoRows)
    }

    pub fn save_sender(&self, account: i64, sender: &Server) -> Result<()> {
        self.db.execute(
            "UPDATE accounts SET sender = ?2 WHERE id = ?1",
            params![account, to_json(sender)?],
        )?;
        Ok(())
    }

    /// Retire un compte et ses messages de cet ordinateur. La boîte d'origine n'est pas touchée.
    pub fn remove_account(&self, id: i64) -> Result<Vec<u64>> {
        let ids = self.ids("SELECT id FROM messages WHERE account = ?1", id)?;
        self.db
            .execute("DELETE FROM accounts WHERE id = ?1", [id])?;
        Ok(ids)
    }

    fn ids(&self, sql: &str, param: i64) -> Result<Vec<u64>> {
        let mut query = self.db.prepare_cached(sql)?;
        query.query_map([param], |r| r.get(0))?.collect()
    }

    // Décisions de l'utilisateur

    pub fn preferences(&self) -> Result<Preferences> {
        let saved: Option<String> = self
            .db
            .query_row(
                "SELECT value FROM settings WHERE name = 'preferences'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        saved.map_or_else(
            || Ok(Preferences::default()),
            |text| serde_json::from_str(&text).map_err(|e| broken(0, e)),
        )
    }

    pub fn save_preferences(&self, preferences: &Preferences) -> Result<()> {
        let text = to_json(preferences)?;
        self.db.execute(
            "INSERT OR REPLACE INTO settings (name, value) VALUES ('preferences', ?1)",
            [text],
        )?;
        Ok(())
    }

    // Messages

    pub fn messages(&self) -> Result<Vec<Message>> {
        let mut attachments: HashMap<u64, Vec<Attachment>> = HashMap::new();
        let mut query = self
            .db
            .prepare("SELECT message, details FROM attachments ORDER BY message, position")?;
        let mut rows = query.query([])?;
        while let Some(row) = rows.next()? {
            attachments
                .entry(row.get(0)?)
                .or_default()
                .push(json(row, 1)?);
        }

        let mut query = self.db.prepare(
            "SELECT messages.id, messages.address, outgoing, auth, origin, subject, text, links, at, read,
                    accounts.address, others, quote, stage, failure
             FROM messages JOIN accounts ON accounts.id = messages.account
             LEFT JOIN outbox ON message = messages.id
             WHERE moving IS NOT ?1",
        )?;
        let rows = query.query_map([Destination::Trash as u8], |r| {
            let id = r.get(0)?;
            Ok(Message {
                id,
                account: address(r, 10)?,
                address: address(r, 1)?,
                others: match r.get_ref(11)? {
                    rusqlite::types::ValueRef::Null => Vec::new(),
                    _ => json(r, 11)?,
                },
                direction: if r.get(2)? {
                    Direction::Outgoing
                } else {
                    Direction::Incoming
                },
                auth: match r.get(3)? {
                    0 => AuthStatus::Verified,
                    1 => AuthStatus::Unchecked,
                    _ => AuthStatus::Unproven,
                },
                origin: match r.get(4)? {
                    0 => Origin::Archive,
                    1 => Origin::Live,
                    _ => Origin::Spam,
                },
                subject: r.get(5)?,
                text: r.get(6)?,
                quote: r.get(12)?,
                links: json(r, 7)?,
                attachments: attachments.remove(&id).unwrap_or_default(),
                at: DateTime::from_timestamp(r.get(8)?, 0).unwrap_or_default(),
                read: r.get(9)?,
                delivery: match r.get::<_, Option<u8>>(13)? {
                    Some(stage::WAITING | stage::LEAVING) => Delivery::Waiting,
                    Some(stage::FAILED) => {
                        Delivery::Failed(r.get::<_, Option<String>>(14)?.unwrap_or_default())
                    }
                    _ => Delivery::Done,
                },
            })
        })?;
        rows.collect()
    }

    /// Dossier du serveur. Si sa numérotation a changé, ses anciens repères ne valent plus rien.
    pub fn folder(&self, account: i64, name: &str, validity: u32) -> Result<i64> {
        self.db.execute(
            "DELETE FROM places WHERE folder IN
             (SELECT id FROM folders WHERE account = ?1 AND name = ?2 AND validity <> ?3)",
            params![account, name, validity],
        )?;
        self.db.query_row(
            "INSERT INTO folders (account, name, validity) VALUES (?1, ?2, ?3)
             ON CONFLICT (account, name) DO UPDATE SET validity = ?3 RETURNING id",
            params![account, name, validity],
            |r| r.get(0),
        )
    }

    /// Mails déjà connus dans un dossier, par place. L'état « lu » est absent quand il vient
    /// d'être changé ici : le serveur ne le connaît pas encore.
    pub fn known(&self, folder: i64) -> Result<HashMap<u32, (u64, Option<bool>)>> {
        let mut query = self.db.prepare_cached(
            "SELECT uid, message, CASE WHEN unsent_read THEN NULL ELSE read END FROM places JOIN messages ON id = message WHERE folder = ?1",
        )?;
        query
            .query_map([folder], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?
            .collect()
    }

    /// Range un lot de mails d'un seul coup. Renvoie les messages nouveaux ou modifiés.
    pub fn store(
        &mut self,
        account: i64,
        folder: i64,
        batch: Vec<Arrival>,
    ) -> Result<Vec<Message>> {
        let tx = self.db.transaction()?;
        let mut changed = Vec::new();
        for arrival in batch {
            if let Some(message) = insert(&tx, account, Some(folder), arrival)? {
                changed.push(message);
            }
        }
        tx.commit()?;
        Ok(changed)
    }

    /// Oublie les mails qui ne sont plus dans un dossier du serveur.
    pub fn forget(&mut self, folder: i64, uids: &[u32]) -> Result<()> {
        let tx = self.db.transaction()?;
        {
            let mut query =
                tx.prepare_cached("DELETE FROM places WHERE folder = ?1 AND uid = ?2")?;
            for uid in uids {
                query.execute(params![folder, uid])?;
            }
        }
        tx.commit()
    }

    /// Oublie les dossiers qui n'existent plus sur le serveur.
    pub fn keep_folders(&self, account: i64, names: &HashSet<String>) -> Result<()> {
        let mut query = self
            .db
            .prepare("SELECT id, name FROM folders WHERE account = ?1")?;
        let folders: Vec<(i64, String)> = query
            .query_map([account], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_>>()?;
        for (id, name) in folders {
            if !names.contains(&name) {
                self.db.execute("DELETE FROM folders WHERE id = ?1", [id])?;
            }
        }
        Ok(())
    }

    /// Retire les messages qui ne sont plus nulle part sur le serveur.
    ///
    /// Un message qui attend son départ, ou qui vient de partir, n'y est pas encore.
    pub fn sweep(&self, account: i64, now: i64) -> Result<Vec<u64>> {
        self.db.execute(
            "DELETE FROM outbox WHERE stage IN (?1, ?2)
             AND (due < ?3 OR message IN (SELECT message FROM places))",
            params![stage::SENT, stage::FILED, now - SETTLING],
        )?;
        const GONE: &str = "account = ?1 AND id NOT IN (SELECT message FROM places)
             AND id NOT IN (SELECT message FROM outbox)";
        let ids = self.ids(&format!("SELECT id FROM messages WHERE {GONE}"), account)?;
        if !ids.is_empty() {
            self.db
                .execute(&format!("DELETE FROM messages WHERE {GONE}"), [account])?;
        }
        Ok(ids)
    }

    // Archives et corbeille

    /// Retient un déplacement à faire dans la boîte. Un message qui n'est pas encore parti est
    /// simplement effacé.
    pub fn move_to(&mut self, ids: &[u64], destination: Destination) -> Result<()> {
        let tx = self.db.transaction()?;
        for id in ids {
            let unsent = destination == Destination::Trash
                && tx
                    .prepare_cached(
                        "DELETE FROM messages WHERE id = ?1 AND id IN
                         (SELECT message FROM outbox WHERE stage IN (?2, ?3))",
                    )?
                    .execute(params![id, stage::WAITING, stage::FAILED])?
                    > 0;
            if !unsent {
                tx.prepare_cached("UPDATE messages SET moving = ?2 WHERE id = ?1")?
                    .execute(params![id, destination as u8])?;
            }
        }
        tx.commit()
    }

    /// Déplacements que la boîte ne connaît pas encore, avec les endroits où sont ces messages.
    pub fn moves(&self, account: i64) -> Result<Vec<(u64, Destination, Vec<Place>)>> {
        let mut query = self.db.prepare_cached(
            "SELECT id, moving FROM messages WHERE account = ?1 AND moving IS NOT NULL
             AND id IN (SELECT message FROM places)",
        )?;
        let waiting: Vec<(u64, u8)> = query
            .query_map([account], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_>>()?;
        waiting
            .into_iter()
            .map(|(id, moving)| {
                let destination = match moving {
                    1 => Destination::Archive,
                    2 => Destination::Trash,
                    _ => Destination::Inbox,
                };
                let mut places = self.places(id)?;
                places.retain(|p| p.account == account);
                Ok((id, destination, places))
            })
            .collect()
    }

    /// Un message vient de quitter cet endroit du serveur.
    pub fn left(&self, message: u64, place: &Place) -> Result<()> {
        self.db.execute(
            "DELETE FROM places WHERE message = ?1 AND uid = ?2 AND folder IN
             (SELECT id FROM folders WHERE account = ?3 AND name = ?4)",
            params![message, place.uid, place.account, place.folder],
        )?;
        Ok(())
    }

    /// Le déplacement est fait. Un message jeté reste caché jusqu'à ce qu'il soit oublié.
    pub fn moved(&self, message: u64) -> Result<()> {
        self.db.execute(
            "UPDATE messages SET moving = NULL WHERE id = ?1 AND moving <> ?2",
            params![message, Destination::Trash as u8],
        )?;
        Ok(())
    }

    // Envoi

    /// Met un message en attente de départ.
    pub fn queue(
        &mut self,
        account: i64,
        arrival: Arrival,
        recipients: &[Address],
        raw: &[u8],
        due: i64,
    ) -> Result<Message> {
        let tx = self.db.transaction()?;
        let mut message = insert(&tx, account, None, arrival)?.ok_or(Error::QueryReturnedNoRows)?;
        tx.execute(
            "INSERT INTO outbox (message, stage, due, recipients, raw) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![message.id, stage::WAITING, due, to_json(&recipients)?, raw],
        )?;
        tx.commit()?;
        message.delivery = Delivery::Waiting;
        Ok(message)
    }

    /// Prochain message à envoyer depuis ce compte, même si son heure n'est pas venue.
    pub fn next_parcel(&self, account: i64) -> Result<Option<Parcel>> {
        self.db
            .query_row(
                "SELECT message, recipients, raw, due, tries FROM outbox
                 JOIN messages ON id = message
                 WHERE account = ?1 AND stage = ?2 ORDER BY due, message LIMIT 1",
                params![account, stage::WAITING],
                |r| {
                    Ok(Parcel {
                        message: r.get(0)?,
                        recipients: json(r, 1)?,
                        raw: r.get(2)?,
                        due: r.get(3)?,
                        tries: r.get(4)?,
                    })
                },
            )
            .optional()
    }

    fn set_stage(&self, message: u64, from: &[u8], to: u8, due: i64) -> Result<bool> {
        let from = from.iter().map(u8::to_string).collect::<Vec<_>>().join(",");
        let changed = self.db.execute(
            &format!("UPDATE outbox SET stage = ?2, due = ?3, failure = NULL WHERE message = ?1 AND stage IN ({from})"),
            params![message, to, due],
        )?;
        Ok(changed > 0)
    }

    /// Annonce un départ. Rend `false` si l'utilisateur vient de reprendre le message.
    pub fn leaving(&self, message: u64, now: i64) -> Result<bool> {
        self.set_stage(message, &[stage::WAITING], stage::LEAVING, now)
    }

    pub fn sent(&self, message: u64, now: i64) -> Result<()> {
        self.set_stage(message, &[stage::LEAVING], stage::SENT, now)?;
        Ok(())
    }

    /// Remet un message en attente jusqu'à cette heure.
    pub fn postpone(&self, message: u64, due: i64, refused: bool) -> Result<()> {
        self.set_stage(message, &[stage::LEAVING], stage::WAITING, due)?;
        if refused {
            self.db.execute(
                "UPDATE outbox SET tries = tries + 1 WHERE message = ?1",
                [message],
            )?;
        }
        Ok(())
    }

    pub fn failed(&self, message: u64, reason: &str) -> Result<()> {
        self.db.execute(
            "UPDATE outbox SET stage = ?2, failure = ?3 WHERE message = ?1",
            params![message, stage::FAILED, reason],
        )?;
        Ok(())
    }

    pub fn retry(&self, message: u64, now: i64) -> Result<bool> {
        self.db
            .execute("UPDATE outbox SET tries = 0 WHERE message = ?1", [message])?;
        self.set_stage(message, &[stage::FAILED], stage::WAITING, now)
    }

    /// Reprend un message qui n'est pas parti. `None` s'il est trop tard.
    pub fn take_back(&mut self, message: u64) -> Result<Option<(String, Vec<u8>)>> {
        let tx = self.db.transaction()?;
        let found = tx
            .query_row(
                "SELECT text, raw FROM outbox JOIN messages ON id = message
                 WHERE message = ?1 AND stage IN (?2, ?3)",
                params![message, stage::WAITING, stage::FAILED],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if found.is_some() {
            tx.execute("DELETE FROM messages WHERE id = ?1", [message])?;
        }
        tx.commit()?;
        Ok(found)
    }

    /// Messages partis, à ranger dans les messages envoyés : identifiant, mail et heure.
    pub fn to_file(&self, account: i64) -> Result<Vec<(u64, String, Vec<u8>)>> {
        let mut query = self.db.prepare_cached(
            "SELECT message, mail_id, raw FROM outbox JOIN messages ON id = message
             WHERE account = ?1 AND stage = ?2 AND message NOT IN (SELECT message FROM places)",
        )?;
        query
            .query_map(params![account, stage::SENT], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?
            .collect()
    }

    pub fn filed(&self, message: u64, now: i64) -> Result<()> {
        self.set_stage(message, &[stage::SENT], stage::FILED, now)?;
        Ok(())
    }

    /// Mail d'un message écrit ici, tant que la boîte n'en a pas de copie.
    pub fn parcel(&self, message: u64) -> Result<Option<Vec<u8>>> {
        self.db
            .query_row(
                "SELECT raw FROM outbox WHERE message = ?1",
                [message],
                |r| r.get(0),
            )
            .optional()
    }

    /// Identifiant et objet d'un mail, pour y répondre.
    pub fn thread(&self, message: u64) -> Result<(Option<String>, Option<String>)> {
        let found = self
            .db
            .query_row(
                "SELECT mail_id, title FROM messages WHERE id = ?1",
                [message],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        Ok(found.unwrap_or_default())
    }

    pub fn count(&self, account: i64) -> Result<usize> {
        self.db.query_row(
            "SELECT count(*) FROM messages WHERE account = ?1",
            [account],
            |r| r.get(0),
        )
    }

    /// Reprend les lectures faites ailleurs et rend celles qui changent quelque chose.
    ///
    /// Un mail rangé à deux endroits est lu dès qu'il l'est à l'un des deux.
    pub fn set_read(&mut self, ids: Vec<(u64, bool)>) -> Result<Vec<(u64, bool)>> {
        let tx = self.db.transaction()?;
        let mut changed = Vec::new();
        {
            let mut query = tx.prepare_cached(
                "UPDATE messages SET read = ?2 WHERE id = ?1 AND read <> ?2
                 AND (?2 OR (SELECT COUNT(*) FROM places WHERE message = ?1) = 1)",
            )?;
            for (id, read) in ids {
                if query.execute(params![id, read])? > 0 {
                    changed.push((id, read));
                }
            }
        }
        tx.commit()?;
        Ok(changed)
    }

    /// Marque comme lus sur cet ordinateur, en attendant de le dire au serveur.
    pub fn mark_read(&mut self, ids: &[u64]) -> Result<()> {
        let tx = self.db.transaction()?;
        {
            let mut query = tx.prepare_cached(
                "UPDATE messages SET read = 1, unsent_read = 1 WHERE id = ?1 AND read = 0",
            )?;
            for id in ids {
                query.execute([id])?;
            }
        }
        tx.commit()
    }

    /// Lectures à annoncer au serveur, par dossier.
    pub fn unsent_reads(&self, account: i64) -> Result<HashMap<String, Vec<(u32, u64)>>> {
        let mut query = self.db.prepare_cached(
            "SELECT name, uid, message FROM messages
             JOIN places ON message = messages.id JOIN folders ON folders.id = folder
             WHERE messages.account = ?1 AND unsent_read",
        )?;
        let mut rows = query.query([account])?;
        let mut found: HashMap<String, Vec<(u32, u64)>> = HashMap::new();
        while let Some(row) = rows.next()? {
            found
                .entry(row.get(0)?)
                .or_default()
                .push((row.get(1)?, row.get(2)?));
        }
        Ok(found)
    }

    pub fn reads_sent(&mut self, ids: &[u64]) -> Result<()> {
        let tx = self.db.transaction()?;
        {
            let mut query =
                tx.prepare_cached("UPDATE messages SET unsent_read = 0 WHERE id = ?1")?;
            for id in ids {
                query.execute([id])?;
            }
        }
        tx.commit()
    }

    /// Tous les endroits où se trouve un message sur le serveur.
    pub fn places(&self, message: u64) -> Result<Vec<Place>> {
        let mut query = self.db.prepare_cached(
            "SELECT account, name, uid, validity FROM places
             JOIN folders ON id = folder WHERE message = ?1",
        )?;
        query
            .query_map([message], |r| {
                Ok(Place {
                    account: r.get(0)?,
                    folder: r.get(1)?,
                    uid: r.get(2)?,
                    validity: r.get(3)?,
                })
            })?
            .collect()
    }

    pub fn file(&self, message: u64, position: usize) -> Result<Option<KnownFile>> {
        self.db
            .query_row(
                "SELECT details, mime, part, content FROM attachments
                 WHERE message = ?1 AND position = ?2",
                params![message, position],
                |r| {
                    let details: Attachment = json(r, 0)?;
                    Ok(KnownFile {
                        name: details.name,
                        mime: r.get(1)?,
                        part: r.get(2)?,
                        content: r.get(3)?,
                    })
                },
            )
            .optional()
    }

    pub fn keep_file(&self, message: u64, position: usize, content: &[u8]) -> Result<()> {
        self.db.execute(
            "UPDATE attachments SET content = ?3 WHERE message = ?1 AND position = ?2",
            params![message, position, content],
        )?;
        Ok(())
    }
}

/// Où l'utilisateur envoie un message rangé ailleurs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Destination {
    Archive = 1,
    Trash = 2,
    Inbox = 3,
}

fn insert(
    tx: &Transaction<'_>,
    account: i64,
    folder: Option<i64>,
    arrival: Arrival,
) -> Result<Option<Message>> {
    let Arrival {
        uid,
        print,
        mail_id,
        title,
        mut message,
        files,
    } = arrival;
    let others = to_json(&message.others)?;
    let outgoing = message.direction == Direction::Outgoing;
    let mut known: Option<(u64, bool, bool, bool, bool)> = tx
        .prepare_cached(
            "SELECT id, outgoing, origin = 2, read, others IS NULL
             FROM messages WHERE account = ?1 AND print = ?2",
        )?
        .query_row(params![account, print], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })
        .optional()?;
    if known.is_none() && outgoing && folder.is_some() {
        // Certains services changent l'identifiant d'un mail en l'envoyant.
        let twin: Option<u64> = tx
            .prepare_cached(
                "SELECT id FROM messages JOIN outbox ON message = id
                 WHERE account = ?1 AND stage IN (?2, ?3) AND address = ?4 AND title IS ?5
                 AND abs(at - ?6) < 300 AND id NOT IN (SELECT message FROM places)
                 ORDER BY id LIMIT 1",
            )?
            .query_row(
                params![
                    account,
                    stage::SENT,
                    stage::FILED,
                    message.address.to_string(),
                    title,
                    message.at.timestamp()
                ],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = twin {
            tx.execute(
                "UPDATE messages SET print = ?2, mail_id = ?3 WHERE id = ?1",
                params![id, print, mail_id],
            )?;
            known = Some((id, true, false, true, false));
        }
    }
    let place = |id: u64| {
        let Some(folder) = folder else {
            return Ok(0);
        };
        tx.prepare_cached(
            "INSERT OR REPLACE INTO places (folder, uid, message) VALUES (?1, ?2, ?3)",
        )?
        .execute(params![folder, uid, id])
    };
    if let Some((id, known_outgoing, known_spam, known_read, incomplete)) = known {
        place(id)?;
        if incomplete {
            tx.execute(
                "UPDATE messages SET others = ?2, mail_id = ?3, title = ?4 WHERE id = ?1",
                params![id, others, mail_id, title],
            )?;
        }
        let now_shared = incomplete && !message.others.is_empty();
        let rescued = known_spam && message.origin != Origin::Spam;
        // Un mail envoyé à soi-même existe deux fois : la copie envoyée l'emporte. De même, un
        // mail sorti des spams par l'utilisateur n'en est plus un.
        let newly_read = message.read && !known_read;
        message.read |= known_read;
        if !(rescued || newly_read || now_shared || outgoing && !known_outgoing) {
            return Ok(None);
        }
        tx.execute("DELETE FROM attachments WHERE message = ?1", [id])?;
        message.id = id;
    }

    let links = to_json(&message.links)?;
    tx.prepare_cached(
        "INSERT INTO messages
         (id, account, print, address, outgoing, auth, origin, subject, text, links, at, read,
          others, mail_id, title, quote)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
         ON CONFLICT (id) DO UPDATE SET address = ?4, outgoing = ?5, auth = ?6, origin = ?7,
         read = ?12",
    )?
    .execute(params![
        known.map(|(id, ..)| id),
        account,
        print,
        message.address.to_string(),
        outgoing,
        match message.auth {
            AuthStatus::Verified => 0,
            AuthStatus::Unchecked => 1,
            AuthStatus::Unproven => 2,
        },
        match message.origin {
            Origin::Archive => 0,
            Origin::Live => 1,
            Origin::Spam => 2,
        },
        message.subject,
        message.text,
        links,
        message.at.timestamp(),
        message.read,
        others,
        mail_id,
        title,
        message.quote,
    ])?;
    if known.is_none() {
        message.id = tx.last_insert_rowid() as u64;
        place(message.id)?;
    }
    for (position, file) in files.iter().enumerate() {
        let details = to_json(&file.attachment)?;
        tx.prepare_cached(
            "INSERT INTO attachments (message, position, part, mime, details, content)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )?
        .execute(params![
            message.id,
            position,
            file.part,
            file.mime,
            details,
            file.content
        ])?;
    }
    Ok(Some(message))
}

fn broken(column: usize, error: impl std::error::Error + Send + Sync + 'static) -> Error {
    Error::FromSqlConversionFailure(column, rusqlite::types::Type::Text, Box::new(error))
}

fn address(row: &Row<'_>, column: usize) -> Result<Address> {
    Address::parse(&row.get::<_, String>(column)?).map_err(|e| broken(column, e))
}

fn to_json(value: &impl serde::Serialize) -> Result<String> {
    serde_json::to_string(value).map_err(|e| Error::ToSqlConversionFailure(e.into()))
}

fn json<T: serde::de::DeserializeOwned>(row: &Row<'_>, column: usize) -> Result<T> {
    serde_json::from_str(&row.get::<_, String>(column)?).map_err(|e| broken(column, e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use maildowze_core::{Link, MediaKind};

    struct Folder(std::path::PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("maildowze-{}-{name}", std::process::id()));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn arrival(uid: u32, print: &str) -> Arrival {
        Arrival {
            uid,
            print: print.into(),
            mail_id: Some(format!("{print}@exemple.ch")),
            title: Some("Contrat".into()),
            message: Message {
                id: 0,
                account: Address::parse("moi@dowze.ch").unwrap(),
                address: Address::parse("marie@exemple.ch").unwrap(),
                others: vec![Address::parse("paul@exemple.ch").unwrap()],
                direction: Direction::Incoming,
                auth: AuthStatus::Unchecked,
                origin: Origin::Archive,
                subject: Some("Contrat".into()),
                text: "SECRET-TRES-RECONNAISSABLE".into(),
                quote: None,
                links: vec![Link {
                    label: "Voir".into(),
                    domain: "exemple.ch".into(),
                    url: Some("https://exemple.ch/".into()),
                }],
                attachments: vec![Attachment {
                    name: "a.pdf".into(),
                    kind: MediaKind::File,
                    size: 3,
                    preview: None,
                }],
                at: DateTime::from_timestamp(1_000, 0).unwrap(),
                read: false,
                delivery: Delivery::Done,
            },
            files: vec![StoredFile {
                attachment: Attachment {
                    name: "a.pdf".into(),
                    kind: MediaKind::File,
                    size: 3,
                    preview: None,
                },
                mime: "application/pdf".into(),
                part: 1,
                content: None,
            }],
        }
    }

    fn opened(folder: &Folder) -> (Storage, Account, i64) {
        let storage = Storage::open(&folder.0.join("base"), &[7; 32]).unwrap();
        let me = Address::parse("moi@dowze.ch").unwrap();
        let account = storage
            .save_account(&me, &Server::secure("mx.dowze.ch"), 5)
            .unwrap();
        let inbox = storage.folder(account.id, "INBOX", 1).unwrap();
        (storage, account, inbox)
    }

    #[test]
    fn une_base_de_la_premiere_version_est_reprise_sans_perte() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(SCHEMA[0]).unwrap();
        db.pragma_update(None, "user_version", 1).unwrap();
        db.execute_batch(
            "INSERT INTO accounts VALUES (4, 'moi@dowze.ch', 'mx.dowze.ch', 993, 5);
             INSERT INTO messages VALUES
             (9, 4, 'p', 'marie@exemple.ch', 0, 1, 0, 'Contrat', 'Bonjour', '[]', 1000, 1, 0);",
        )
        .unwrap();
        let mut storage = Storage { db };
        storage.upgrade().unwrap();
        let account = &storage.accounts().unwrap()[0];
        assert_eq!(account.server, Server::secure("mx.dowze.ch"));
        let messages = storage.messages().unwrap();
        assert_eq!((messages[0].id, messages[0].text.as_str()), (9, "Bonjour"));
        assert_eq!(messages[0].account, account.address);

        let manual = Server {
            host: "mail.entreprise.ch".into(),
            port: 143,
            security: Security::StartTls,
            username: Some("ENTREPRISE\\\\moi".into()),
        };
        let updated = storage.save_account(&account.address, &manual, 50).unwrap();
        assert_eq!((updated.id, updated.connected_at), (4, 5));
        assert_eq!(updated.server, manual);
    }

    #[test]
    fn la_base_est_illisible_sans_la_cle() {
        let folder = Folder::new("cle");
        let path = folder.0.join("base");
        {
            let (mut storage, account, inbox) = opened(&folder);
            storage
                .store(account.id, inbox, vec![arrival(1, "a")])
                .unwrap();
        }
        for entry in std::fs::read_dir(&folder.0).unwrap() {
            let bytes = std::fs::read(entry.unwrap().path()).unwrap();
            assert!(!bytes.starts_with(b"SQLite format"));
            assert!(!bytes.windows(13).any(|w| w == b"SECRET-TRES-R"));
        }
        assert!(Storage::open(&path, &[8; 32]).is_err());
        assert!(Storage::open(&path, &[7; 32]).is_ok());
    }

    #[test]
    fn un_message_revient_identique() {
        let folder = Folder::new("retour");
        let (mut storage, account, inbox) = opened(&folder);
        let stored = storage
            .store(account.id, inbox, vec![arrival(1, "a")])
            .unwrap();
        assert_eq!(storage.messages().unwrap(), stored);
        assert_eq!(storage.file(stored[0].id, 0).unwrap().unwrap().part, 1);
    }

    #[test]
    fn un_mail_deplace_n_apparait_qu_une_fois() {
        let folder = Folder::new("deplace");
        let (mut storage, account, inbox) = opened(&folder);
        let archive = storage.folder(account.id, "Archive", 1).unwrap();
        let first = storage
            .store(account.id, inbox, vec![arrival(1, "a"), arrival(2, "b")])
            .unwrap();
        let again = storage
            .store(account.id, archive, vec![arrival(9, "a")])
            .unwrap();
        assert_eq!((first.len(), again.len()), (2, 0));

        storage.forget(inbox, &[1, 2]).unwrap();
        assert_eq!(storage.sweep(account.id, 0).unwrap(), [first[1].id]);
        assert_eq!(storage.places(first[0].id).unwrap()[0].folder, "Archive");
        assert_eq!(storage.count(account.id).unwrap(), 1);
    }

    #[test]
    fn une_nouvelle_numerotation_ne_cree_pas_de_doublon() {
        let folder = Folder::new("numeros");
        let (mut storage, account, inbox) = opened(&folder);
        storage
            .store(account.id, inbox, vec![arrival(1, "a")])
            .unwrap();
        let inbox = storage.folder(account.id, "INBOX", 2).unwrap();
        assert!(storage.known(inbox).unwrap().is_empty());
        let again = storage
            .store(account.id, inbox, vec![arrival(50, "a")])
            .unwrap();
        assert!(again.is_empty() && storage.sweep(account.id, 0).unwrap().is_empty());
    }

    #[test]
    fn la_copie_envoyee_l_emporte() {
        let folder = Folder::new("copie");
        let (mut storage, account, inbox) = opened(&folder);
        let sent = storage.folder(account.id, "Sent", 1).unwrap();
        let first = storage
            .store(account.id, inbox, vec![arrival(1, "a")])
            .unwrap();
        let mut copy = arrival(1, "a");
        copy.message.direction = Direction::Outgoing;
        let changed = storage.store(account.id, sent, vec![copy]).unwrap();
        assert_eq!(changed[0].id, first[0].id);
        assert_eq!(
            storage.messages().unwrap()[0].direction,
            Direction::Outgoing
        );
    }

    #[test]
    fn un_mail_sorti_des_spams_redevient_normal() {
        let folder = Folder::new("spam");
        let (mut storage, account, inbox) = opened(&folder);
        let junk = storage.folder(account.id, "Junk", 1).unwrap();
        let mut spam = arrival(1, "a");
        spam.message.origin = Origin::Spam;
        storage.store(account.id, junk, vec![spam]).unwrap();
        let changed = storage
            .store(account.id, inbox, vec![arrival(4, "a")])
            .unwrap();
        assert_eq!(changed[0].origin, Origin::Archive);
        assert_eq!(storage.messages().unwrap(), changed);
    }

    #[test]
    fn une_lecture_attend_d_etre_annoncee() {
        let folder = Folder::new("lecture");
        let (mut storage, account, inbox) = opened(&folder);
        let id = storage
            .store(account.id, inbox, vec![arrival(3, "a")])
            .unwrap()[0]
            .id;
        assert_eq!(storage.known(inbox).unwrap()[&3], (id, Some(false)));
        storage.mark_read(&[id]).unwrap();
        assert_eq!(storage.known(inbox).unwrap()[&3], (id, None));
        assert_eq!(
            storage.unsent_reads(account.id).unwrap()["INBOX"],
            [(3, id)]
        );
        storage.reads_sent(&[id]).unwrap();
        assert!(storage.unsent_reads(account.id).unwrap().is_empty());
        assert_eq!(storage.known(inbox).unwrap()[&3], (id, Some(true)));
    }

    fn outgoing(print: &str) -> Arrival {
        let mut arrival = arrival(0, print);
        arrival.message.direction = Direction::Outgoing;
        arrival.message.quote = Some("Samedi ?".into());
        arrival
    }

    #[test]
    fn un_message_attend_part_puis_se_range() {
        let folder = Folder::new("envoi");
        let (mut storage, account, _) = opened(&folder);
        let to = [Address::parse("marie@exemple.ch").unwrap()];
        let queued = storage
            .queue(account.id, outgoing("a"), &to, b"mail", 10)
            .unwrap();
        assert_eq!(queued.delivery, Delivery::Waiting);
        assert_eq!(storage.messages().unwrap(), std::slice::from_ref(&queued));
        let parcel = storage.next_parcel(account.id).unwrap().unwrap();
        assert_eq!(
            (parcel.recipients, parcel.raw),
            (to.to_vec(), b"mail".to_vec())
        );

        assert!(storage.leaving(queued.id, 10).unwrap());
        // Trop tard pour le reprendre.
        assert!(storage.take_back(queued.id).unwrap().is_none());
        storage.postpone(queued.id, 70, true).unwrap();
        assert_eq!(storage.next_parcel(account.id).unwrap().unwrap().tries, 1);
        assert!(storage.leaving(queued.id, 70).unwrap());
        storage.sent(queued.id, 70).unwrap();
        assert_eq!(storage.messages().unwrap()[0].delivery, Delivery::Done);
        assert!(storage.next_parcel(account.id).unwrap().is_none());
        assert_eq!(storage.to_file(account.id).unwrap().len(), 1);
        storage.filed(queued.id, 70).unwrap();

        // Pas encore revu sur le serveur : il reste affiché. Revu : aucun doublon.
        assert!(storage.sweep(account.id, 100).unwrap().is_empty());
        let sent = storage.folder(account.id, "Sent", 1).unwrap();
        let mut copy = outgoing("identifiant changé");
        copy.uid = 3;
        assert!(
            storage
                .store(account.id, sent, vec![copy])
                .unwrap()
                .is_empty()
        );
        assert!(storage.sweep(account.id, 100).unwrap().is_empty());
        assert!(storage.parcel(queued.id).unwrap().is_none());
        assert_eq!(storage.count(account.id).unwrap(), 1);
    }

    #[test]
    fn un_message_se_reprend_tant_qu_il_n_est_pas_parti() {
        let folder = Folder::new("reprendre");
        let (mut storage, account, _) = opened(&folder);
        let first = storage
            .queue(account.id, outgoing("a"), &[], b"un", 10)
            .unwrap();
        let (text, raw) = storage.take_back(first.id).unwrap().unwrap();
        assert_eq!(
            (text.as_str(), raw),
            ("SECRET-TRES-RECONNAISSABLE", b"un".to_vec())
        );
        assert_eq!(storage.count(account.id).unwrap(), 0);

        // Coupure pendant la remise : l'app ne l'envoie pas deux fois d'elle-même.
        let second = storage
            .queue(account.id, outgoing("b"), &[], b"deux", 10)
            .unwrap();
        storage.leaving(second.id, 10).unwrap();
        drop(storage);
        let storage = Storage::open(&folder.0.join("base"), &[7; 32]).unwrap();
        assert!(storage.next_parcel(account.id).unwrap().is_none());
        assert_eq!(
            storage.messages().unwrap()[0].delivery,
            Delivery::Failed(UNSURE.into())
        );
        assert!(storage.retry(second.id, 20).unwrap());
        assert!(storage.next_parcel(account.id).unwrap().is_some());
    }

    #[test]
    fn un_message_jete_disparait_avant_meme_de_le_dire_au_serveur() {
        let folder = Folder::new("corbeille");
        let (mut storage, account, inbox) = opened(&folder);
        let stored = storage
            .store(account.id, inbox, vec![arrival(1, "a"), arrival(2, "b")])
            .unwrap();
        let waiting = storage
            .queue(account.id, outgoing("c"), &[], b"c", 9)
            .unwrap();
        let (a, b) = (stored[0].id, stored[1].id);
        storage
            .move_to(&[a, waiting.id], Destination::Trash)
            .unwrap();
        storage.move_to(&[b], Destination::Archive).unwrap();
        assert!(storage.next_parcel(account.id).unwrap().is_none());
        let left: Vec<u64> = storage.messages().unwrap().iter().map(|m| m.id).collect();
        assert_eq!(left, [b]);
        let moves = storage.moves(account.id).unwrap();
        assert_eq!((moves.len(), moves[0].1), (2, Destination::Trash));
        for (id, _, places) in moves {
            storage.left(id, &places[0]).unwrap();
            storage.moved(id).unwrap();
        }
        assert!(storage.moves(account.id).unwrap().is_empty());
        let archive = storage.folder(account.id, "Archive", 1).unwrap();
        storage
            .store(account.id, archive, vec![arrival(7, "b")])
            .unwrap();
        assert_eq!(storage.sweep(account.id, 0).unwrap(), [a]);
        assert_eq!(storage.messages().unwrap().len(), 1);
    }

    #[test]
    fn un_ancien_message_retrouve_ses_participants() {
        let folder = Folder::new("participants");
        let (mut storage, account, inbox) = opened(&folder);
        let stored = storage
            .store(account.id, inbox, vec![arrival(1, "a")])
            .unwrap();
        storage
            .db
            .execute_batch("UPDATE messages SET others = NULL; DELETE FROM places;")
            .unwrap();
        assert!(storage.messages().unwrap()[0].others.is_empty());
        let again = storage
            .store(account.id, inbox, vec![arrival(1, "a")])
            .unwrap();
        assert_eq!(again, stored);
        assert_eq!(storage.messages().unwrap(), stored);
    }

    #[test]
    fn retirer_un_compte_efface_tout() {
        let folder = Folder::new("retrait");
        let (mut storage, account, inbox) = opened(&folder);
        let ids: Vec<_> = storage
            .store(account.id, inbox, vec![arrival(1, "a")])
            .unwrap()
            .iter()
            .map(|m| m.id)
            .collect();
        assert_eq!(storage.remove_account(account.id).unwrap(), ids);
        assert!(storage.messages().unwrap().is_empty());
        assert!(storage.file(ids[0], 0).unwrap().is_none());
    }
}
