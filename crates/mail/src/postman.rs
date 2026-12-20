//! Fait partir les messages écrits dans l'app, dès que le réseau le permet.

use std::time::Duration;

use chrono::Utc;
use futures::future::select_ok;
use maildowze_core::{Address, Delivery, Event, Password, Server};
use maildowze_storage::{Account, Parcel, UNSURE};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

use crate::discover;
use crate::session::{Connector, Protocol};
use crate::smtp::{Post, Refusal};
use crate::sync::{Emit, Job, Shared, lock, login_name};

/// Attente avant de réessayer sans réseau.
const RETRY: i64 = 20;
/// Un serveur qui refuse « pour l'instant » pendant une demi-journée ne changera plus d'avis.
const TRIES: u32 = 14;

pub struct Postman {
    pub account: Account,
    pub password: Password,
    pub storage: Shared,
    pub connector: Connector,
    pub emit: Emit,
    /// Réveille le facteur : un message attend.
    pub wake: UnboundedReceiver<()>,
    pub follower: UnboundedSender<Job>,
}

impl Postman {
    pub async fn run(mut self) {
        // Un départ a pu s'interrompre avant que la copie soit rangée.
        let _ = self.follower.send(Job::Sent);
        loop {
            let next = lock(&self.storage).next_parcel(self.account.id);
            let parcel = match next {
                Ok(parcel) => parcel,
                Err(error) => {
                    (self.emit)(Event::Failed(error.to_string()));
                    None
                }
            };
            let wait = match &parcel {
                None => None,
                Some(parcel) => Some(parcel.due - Utc::now().timestamp()),
            };
            match (parcel, wait) {
                (Some(parcel), Some(..=0)) => {
                    if let Err(error) = self.deliver(parcel).await {
                        // La base ne répond plus : inutile d'insister en boucle.
                        (self.emit)(Event::Failed(error.to_string()));
                        tokio::time::sleep(Duration::from_secs(RETRY as u64)).await;
                    }
                }
                (_, Some(seconds)) => {
                    // Par petits pas : l'heure de l'ordinateur avance pendant sa veille.
                    let step = Duration::from_secs(seconds.clamp(1, 30) as u64);
                    if let Ok(None) = tokio::time::timeout(step, self.wake.recv()).await {
                        return;
                    }
                }
                (_, None) => {
                    if self.wake.recv().await.is_none() {
                        return;
                    }
                }
            }
        }
    }

    async fn deliver(&mut self, parcel: Parcel) -> Result<(), maildowze_storage::Error> {
        let id = parcel.message;
        let post = self.open().await;
        let now = Utc::now().timestamp();
        // À partir d'ici, l'utilisateur ne peut plus le reprendre.
        if !lock(&self.storage).leaving(id, now)? {
            if let Ok(post) = post {
                post.close().await;
            }
            return Ok(());
        }
        let outcome = match post {
            Ok(mut post) => {
                let from = &self.account.address;
                let outcome = post.deliver(from, &parcel.recipients, &parcel.raw).await;
                post.close().await;
                outcome
            }
            Err(refusal) => Err(refusal),
        };
        let now = Utc::now().timestamp();
        let storage = lock(&self.storage);
        let failure = match outcome {
            Ok(()) => {
                storage.sent(id, now)?;
                (self.emit)(Event::Delivery(id, Delivery::Done));
                let _ = self.follower.send(Job::Sent);
                return Ok(());
            }
            Err(Refusal::Unreachable) => {
                storage.postpone(id, now + RETRY, false)?;
                return Ok(());
            }
            Err(Refusal::Later(_)) if parcel.tries < TRIES => {
                let minutes = 1_i64 << parcel.tries.min(6);
                storage.postpone(id, now + minutes * 60, true)?;
                return Ok(());
            }
            Err(Refusal::Later(reason) | Refusal::Never(reason)) => reason,
            Err(Refusal::Unsure) => UNSURE.to_owned(),
        };
        storage.failed(id, &failure)?;
        (self.emit)(Event::Delivery(id, Delivery::Failed(failure)));
        Ok(())
    }

    async fn open(&mut self) -> Result<Post, Refusal> {
        let is_known = self.account.sender.is_some();
        let server = match self.account.sender.clone() {
            Some(server) => server,
            None => find(&self.connector, &self.account.address, &self.account.server).await?,
        };
        let username = match &server.username {
            Some(name) => name.clone(),
            None => login_name(&self.account.server, &self.account.address),
        };
        let post = Post::open(&self.connector, &server, &username, &self.password).await?;
        if !is_known
            && lock(&self.storage)
                .save_sender(self.account.id, &server)
                .is_ok()
        {
            self.account.sender = Some(server);
        }
        Ok(post)
    }
}

/// Cherche le serveur d'envoi qui va avec le serveur de réception.
async fn find(
    connector: &Connector,
    address: &Address,
    receiver: &Server,
) -> Result<Server, Refusal> {
    let candidates = discover::senders(address, receiver).await;
    if let [only] = candidates.as_slice() {
        return Ok(only.clone());
    }
    let attempts = candidates.into_iter().map(|server| {
        Box::pin(async move {
            connector
                .reach(&server, Protocol::Smtp)
                .await
                .map(|_| server)
        })
    });
    match select_ok(attempts).await {
        Ok((server, _)) => Ok(server),
        // Sans réseau, rien ne répond : ce n'est pas un mauvais réglage.
        Err(_) if connector.open(receiver).await.is_err() => Err(Refusal::Unreachable),
        Err(_) => Err(Refusal::Never(
            "Serveur d'envoi introuvable. Règle-le dans « Gérer les boîtes ».".into(),
        )),
    }
}
