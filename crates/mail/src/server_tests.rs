//! Essais sur un vrai serveur IMAP local. À lancer avec `scripts/essai-serveur.sh`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use maildowze_core::{
    Address, Command, ConnectError, Delivery, Direction, Event, MediaKind, Message, Origin,
    Outgoing, OutgoingFile, Password, Security, Server, Status,
};
use tokio::sync::mpsc::UnboundedSender;

use crate::session::Mailbox;
use crate::{CertificateDer, Config, Connector, Vault, start};

const OLD: &str = "\"10-Mar-2024 10:00:00 +0000\"";

fn setting(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} manque : voir scripts/essai-serveur.sh"))
}

fn authorities() -> Vec<CertificateDer<'static>> {
    crate::read_authorities(setting("MAIL_DOWZE_EXTRA_CA").as_ref())
}

fn server() -> Server {
    Server {
        port: setting("MAIL_DOWZE_TEST_PORT").parse().unwrap(),
        ..Server::secure("localhost")
    }
}

fn sender() -> Server {
    Server {
        port: setting("MAIL_DOWZE_TEST_SENDER_PORT").parse().unwrap(),
        ..server()
    }
}

fn password() -> Password {
    Password(setting("MAIL_DOWZE_TEST_PASSWORD"))
}

/// Chaque essai a sa propre boîte, vide au départ.
fn new_address(name: &str) -> Address {
    let moment = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis();
    let process = std::process::id();
    Address::parse(&format!("{name}-{process}-{moment}@dowze.test")).unwrap()
}

/// Le serveur vu directement, pour y déposer des mails et vérifier son état.
async fn remote(address: &Address) -> Mailbox {
    let connector = Connector::new(authorities());
    let stream = connector.open(&server()).await.unwrap();
    let mut session = connector
        .sign_in(stream, &address.to_string(), &password())
        .await
        .unwrap();
    for folder in ["Sent", "Junk", "Trash", "Drafts", "Archive"] {
        let _ = session.create(folder).await;
    }
    session
}

fn mail(from: &str, number: u32) -> String {
    format!(
        "From: {from}\r\nTo: moi@dowze.test\r\nSubject: Sujet {number}\r\n\
         Message-ID: <{number}@{from}>\r\nDate: Sun, 10 Mar 2024 10:00:00 +0000\r\n\r\n\
         Message {number} de {from}\r\n"
    )
}

struct App {
    commands: UnboundedSender<Command>,
    events: Receiver<Event>,
    messages: HashMap<u64, Message>,
    data: PathBuf,
}

impl App {
    fn open(data: PathBuf, vault: Vault) -> Self {
        let (sender, events) = channel();
        let config = Config {
            downloads: data.join("telechargements"),
            data: data.clone(),
            vault,
            extra_authorities: authorities(),
        };
        let commands = start(config, move |event| {
            let _ = sender.send(event);
        });
        Self {
            commands,
            events,
            messages: HashMap::new(),
            data,
        }
    }

    fn new(address: &Address) -> Self {
        let app = Self::open(
            std::env::temp_dir().join(format!("maildowze-{address}")),
            Vault::Memory(Default::default()),
        );
        app.connect(address, password());
        app
    }

    fn connect(&self, address: &Address, password: Password) {
        self.send(Command::Connect {
            address: address.clone(),
            password,
            server: Some(server()),
            sender: Some(sender()),
        });
    }

    fn send(&self, command: Command) {
        self.commands.send(command).unwrap();
    }

    /// Suit les nouvelles comme le fait l'interface, jusqu'à celle attendue.
    fn until(&mut self, what: &str, mut found: impl FnMut(&Self, &Event) -> bool) -> Event {
        let end = Instant::now() + Duration::from_secs(60);
        loop {
            let left = end.saturating_duration_since(Instant::now());
            let event = self
                .events
                .recv_timeout(left)
                .unwrap_or_else(|_| panic!("jamais arrivé : {what}"));
            match &event {
                Event::Ready { messages, .. } | Event::Messages(messages) => {
                    for message in messages {
                        self.messages.insert(message.id, message.clone());
                    }
                }
                Event::Removed(ids) => {
                    for id in ids {
                        self.messages.remove(id);
                    }
                }
                Event::Read(changes) => {
                    for (id, read) in changes {
                        self.messages.get_mut(id).unwrap().read = *read;
                    }
                }
                Event::Delivery(id, state) => {
                    self.messages.get_mut(id).unwrap().delivery = state.clone();
                }
                Event::Returned { id, .. } => {
                    self.messages.remove(id);
                }
                Event::Broken(reason) | Event::Failed(reason) => panic!("{reason}"),
                _ => {}
            }
            if found(self, &event) {
                return event;
            }
        }
    }

    fn until_up_to_date(&mut self) {
        self.until("boîte à jour", |_, e| {
            matches!(e, Event::Status(_, Status::UpToDate))
        });
    }

    fn close(mut self, keep: bool) {
        drop(self.commands);
        while let Ok(event) = self.events.recv_timeout(Duration::from_secs(20)) {
            drop(event);
        }
        self.messages.clear();
        if !keep {
            std::fs::remove_dir_all(&self.data).unwrap();
        }
    }

    fn texts(&self) -> Vec<&str> {
        let mut texts: Vec<&str> = self.messages.values().map(|m| m.text.as_str()).collect();
        texts.sort_unstable();
        texts
    }
}

#[tokio::test]
#[ignore = "demande un serveur local"]
async fn tout_l_historique_arrive_avec_les_spams() {
    let address = new_address("historique");
    let mut box_ = remote(&address).await;
    for n in 0..130 {
        let content = mail("marie@exemple.test", n);
        box_.append("INBOX", Some("(\\Seen)"), Some(OLD), content)
            .await
            .unwrap();
    }
    for n in 0..10 {
        box_.append("Junk", None, Some(OLD), mail("loterie@spam.test", n))
            .await
            .unwrap();
    }
    for n in 0..5 {
        let content = format!(
            "From: {address}\r\nTo: marie@exemple.test\r\nMessage-ID: <s{n}@moi>\r\n\r\nEnvoi {n}"
        );
        box_.append("Sent", None, Some(OLD), content).await.unwrap();
    }
    box_.append("Trash", None, Some(OLD), mail("jete@exemple.test", 1))
        .await
        .unwrap();
    box_.append("Drafts", None, Some(OLD), mail("moi@dowze.test", 2))
        .await
        .unwrap();
    // Le même mail rangé dans deux dossiers.
    box_.append("Archive", None, Some(OLD), mail("marie@exemple.test", 1))
        .await
        .unwrap();

    let mut app = App::new(&address);
    app.until("connexion", |_, e| matches!(e, Event::Connected(_)));
    app.until_up_to_date();

    assert_eq!(app.messages.len(), 145);
    let count = |test: fn(&Message) -> bool| app.messages.values().filter(|m| test(m)).count();
    assert_eq!(count(|m| m.origin == Origin::Spam), 10);
    assert_eq!(count(|m| m.direction == Direction::Outgoing), 5);
    assert_eq!(count(|m| !m.read), 10);
    assert!(app.texts().iter().all(|t| !t.contains("jete")));
    app.close(false);
}

#[tokio::test]
#[ignore = "demande un serveur local"]
async fn la_boite_se_suit_en_direct() {
    let address = new_address("direct");
    let mut box_ = remote(&address).await;
    for n in 0..3 {
        box_.append("INBOX", None, Some(OLD), mail("marie@exemple.test", n))
            .await
            .unwrap();
    }
    let mut app = App::new(&address);
    app.until_up_to_date();
    assert_eq!(app.messages.len(), 3);

    // Nouveau mail.
    let sent = Instant::now();
    box_.append("INBOX", None, None, mail("paul@exemple.test", 10))
        .await
        .unwrap();
    app.until("nouveau mail", |a, _| a.messages.len() == 4);
    assert!(
        sent.elapsed() < Duration::from_secs(5),
        "{:?}",
        sent.elapsed()
    );
    let paul = app
        .messages
        .values()
        .find(|m| m.address.domain() == "exemple.test" && m.text.contains("paul"))
        .unwrap()
        .clone();
    assert_eq!(paul.origin, Origin::Live);
    app.until_up_to_date();

    // Lu ailleurs.
    box_.select("INBOX").await.unwrap();
    let mark = async |session: &mut Mailbox, set: &str, flags: &str| {
        use futures::TryStreamExt;
        let updates = session.uid_store(set, flags).await.unwrap();
        updates.try_collect::<Vec<_>>().await.unwrap();
    };
    mark(&mut box_, "4", "+FLAGS (\\Seen)").await;
    app.until("lu ailleurs", |a, _| a.messages[&paul.id].read);
    app.until_up_to_date();

    // Lu ici.
    let first = app
        .messages
        .values()
        .find(|m| m.text.starts_with("Message 0"))
        .unwrap()
        .id;
    app.send(Command::MarkRead(vec![first]));
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        box_.noop().await.unwrap();
        if box_.uid_search("SEEN").await.unwrap().contains(&1) {
            break;
        }
        assert!(Instant::now() < end, "lecture jamais annoncée au serveur");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    app.until_up_to_date();

    // Déplacé : même message, sans doublon. Supprimé : il disparaît aussi ici.
    box_.uid_mv("4", "Archive").await.unwrap();
    app.until_up_to_date();
    assert!(app.messages.contains_key(&paul.id) && app.messages.len() == 4);
    mark(&mut box_, "2", "+FLAGS (\\Deleted)").await;
    {
        use futures::TryStreamExt;
        let gone = box_.expunge().await.unwrap();
        gone.try_collect::<Vec<_>>().await.unwrap();
    }
    app.until("suppression", |a, _| a.messages.len() == 3);
    app.close(false);
}

#[tokio::test]
#[ignore = "demande un serveur local"]
async fn une_recuperation_interrompue_reprend_sans_doublon() {
    let address = new_address("reprise");
    let mut box_ = remote(&address).await;
    for n in 0..400 {
        box_.append("INBOX", None, Some(OLD), mail("marie@exemple.test", n))
            .await
            .unwrap();
    }
    let vault = Vault::Memory(Default::default());
    let data = std::env::temp_dir().join(format!("maildowze-{address}"));
    let mut app = App::open(data.clone(), vault.clone());
    app.connect(&address, password());
    app.until("premiers mails", |a, _| !a.messages.is_empty());
    let before = app.messages.len();
    assert!(before < 400);
    app.close(true);

    let mut app = App::open(data, vault);
    app.until("base relue", |_, e| matches!(e, Event::Ready { .. }));
    assert!(app.messages.len() >= before);
    app.until_up_to_date();
    assert_eq!(app.messages.len(), 400);
    let mut texts = app.texts();
    texts.dedup();
    assert_eq!(texts.len(), 400);

    // Retirer la boîte efface tout ici, et rien sur le serveur.
    app.send(Command::Disconnect(address.clone()));
    app.until("retrait", |_, e| matches!(e, Event::Disconnected(_)));
    assert!(app.messages.is_empty());
    app.close(false);
    assert_eq!(box_.select("INBOX").await.unwrap().exists, 400);
}

#[tokio::test]
#[ignore = "demande un serveur local"]
async fn un_gros_mail_donne_ses_pieces_jointes_a_la_demande() {
    let address = new_address("gros");
    let mut box_ = remote(&address).await;
    let part = |mime: &str, name: &str, size: usize, byte: u8| {
        use base64::Engine as _;
        let data = base64::engine::general_purpose::STANDARD.encode(vec![byte; size]);
        let lines: Vec<&str> = data
            .as_bytes()
            .chunks(76)
            .map(|c| std::str::from_utf8(c).unwrap())
            .collect();
        format!(
            "--x\r\nContent-Type: {mime}; name=\"{name}\"\r\nContent-Transfer-Encoding: base64\r\n\
             Content-Disposition: attachment; filename=\"{name}\"\r\n\r\n{}\r\n",
            lines.join("\r\n")
        )
    };
    let content = format!(
        "From: marie@exemple.test\r\nTo: {address}\r\nSubject: Photos\r\nMIME-Version: 1.0\r\n\
         Content-Type: multipart/mixed; boundary=x\r\n\r\n--x\r\nContent-Type: text/plain\r\n\r\n\
         Voici les fichiers\r\n{}{}--x--\r\n",
        part("image/png", "=?utf-8?q?=C3=A9t=C3=A9.png?=", 40_000, 1),
        part("application/pdf", "plan.pdf", 3_000_000, 2),
    );
    box_.append("INBOX", None, Some(OLD), content)
        .await
        .unwrap();

    let mut app = App::new(&address);
    app.until_up_to_date();
    let message = app.messages.values().next().unwrap().clone();
    assert_eq!(message.text, "Voici les fichiers");
    let names: Vec<(&str, MediaKind)> = message
        .attachments
        .iter()
        .map(|a| (a.name.as_str(), a.kind))
        .collect();
    assert_eq!(
        names,
        [("été.png", MediaKind::Image), ("plan.pdf", MediaKind::File)]
    );
    let size = message.attachments[1].size;
    assert!((2_900_000..3_100_000).contains(&size), "{size}");

    app.send(Command::Load {
        message: message.id,
        index: 0,
    });
    let event = app.until("aperçu", |_, e| matches!(e, Event::Preview { .. }));
    assert!(
        matches!(event, Event::Preview { data, .. } if data.starts_with("data:image/png;base64,AQEB"))
    );
    app.send(Command::Download {
        message: message.id,
        index: 1,
    });
    app.until("téléchargement", |_, e| {
        matches!(e, Event::Downloaded { index: 1, .. })
    });
    let saved = std::fs::read(app.data.join("telechargements/plan.pdf")).unwrap();
    assert_eq!(saved, vec![2; 3_000_000]);
    app.close(false);
}

#[tokio::test]
#[ignore = "demande un serveur local"]
async fn un_serveur_regle_a_la_main_fonctionne() {
    let login = new_address("entreprise");
    let mut box_ = remote(&login).await;
    box_.append("INBOX", None, Some(OLD), mail("marie@exemple.test", 1))
        .await
        .unwrap();
    let start_tls = |host: &str| Server {
        host: host.into(),
        port: setting("MAIL_DOWZE_TEST_STARTTLS_PORT").parse().unwrap(),
        security: Security::StartTls,
        // Le nom de connexion n'a rien à voir avec l'adresse, comme souvent en entreprise.
        username: Some(login.to_string()),
    };
    let address = Address::parse("prenom.nom@entreprise.test").unwrap();
    let start_tls_sender = Server {
        port: setting("MAIL_DOWZE_TEST_SENDER_STARTTLS_PORT")
            .parse()
            .unwrap(),
        username: None,
        ..start_tls("localhost")
    };
    let data = std::env::temp_dir().join(format!("maildowze-{login}"));
    let mut app = App::open(data, Vault::Memory(Default::default()));
    app.send(Command::Connect {
        address: address.clone(),
        password: password(),
        server: Some(start_tls("localhost")),
        sender: Some(start_tls_sender.clone()),
    });
    app.until("connexion", |_, e| matches!(e, Event::Connected(_)));
    app.until_up_to_date();
    assert_eq!(app.messages.values().next().unwrap().account, address);

    // Nouveau mot de passe sans redonner le serveur : il est retrouvé.
    app.send(Command::Connect {
        address: address.clone(),
        password: password(),
        server: None,
        sender: None,
    });
    app.until("reconnexion", |_, e| matches!(e, Event::Connected(_)));
    app.until_up_to_date();

    // L'envoi utilise le même nom de connexion, et garde son réglage.
    app.send(Command::Send(outgoing(&address, &[&login], "Bonjour")));
    app.until("parti", |_, e| {
        matches!(e, Event::Delivery(_, Delivery::Done))
    });
    app.close(false);

    // Une app du même ordinateur, comme Proton Bridge, peut fabriquer son certificat. Pas un
    // serveur désigné par un nom.
    let connector = Connector::new(Vec::new());
    assert!(connector.open(&start_tls("127.0.0.1")).await.is_ok());
    assert!(connector.open(&start_tls("localhost")).await.is_err());
}

#[tokio::test]
#[ignore = "demande un serveur local"]
async fn une_mauvaise_connexion_est_expliquee() {
    let address = new_address("refus");
    let mut app = App::open(
        std::env::temp_dir().join(format!("maildowze-{address}")),
        Vault::Memory(Default::default()),
    );
    app.connect(&address, Password("faux".into()));
    let event = app.until("refus", |_, e| matches!(e, Event::ConnectFailed(_)));
    assert!(matches!(
        event,
        Event::ConnectFailed(ConnectError::Refused { .. })
    ));
    app.close(false);

    // Un serveur au certificat inconnu ne reçoit jamais le mot de passe.
    let untrusted = Connector::new(Vec::new()).open(&server()).await;
    assert!(untrusted.is_err());
}

fn outgoing(from: &Address, to: &[&Address], text: &str) -> Outgoing {
    Outgoing {
        account: from.clone(),
        to: to.iter().map(|a| (*a).clone()).collect(),
        unproven: false,
        follows: None,
        quote: None,
        text: text.into(),
        files: vec![],
    }
}

#[tokio::test]
#[ignore = "demande un serveur local"]
async fn un_message_part_arrive_et_se_range_une_seule_fois() {
    let (me, marie, paul) = (
        new_address("moi"),
        new_address("marie"),
        new_address("paul"),
    );
    let mut my_box = remote(&me).await;
    let mut marie_box = remote(&marie).await;
    let mut paul_box = remote(&paul).await;
    let question = format!(
        "From: {marie}\r\nTo: {me}, {paul}\r\nSubject: Samedi\r\nMessage-ID: <q@exemple.test>\r\n\r\nTu viens ?"
    );
    my_box.append("INBOX", None, None, question).await.unwrap();

    let mut app = App::new(&me);
    app.until_up_to_date();
    let question = app.messages.values().next().unwrap().clone();
    assert_eq!(question.others, std::slice::from_ref(&paul));

    let photo = vec![7_u8; 300_000];
    app.send(Command::Send(Outgoing {
        follows: Some(question.id),
        quote: Some("Tu viens ?".into()),
        files: vec![OutgoingFile {
            name: "été.pdf".into(),
            mime: "application/pdf".into(),
            content: std::sync::Arc::new(photo.clone()),
        }],
        ..outgoing(&me, &[&marie, &paul], "Oui, à 9 h 🎉")
    }));
    app.until("en attente", |a, _| a.messages.len() == 2);
    let mine = app
        .messages
        .values()
        .find(|m| m.direction == Direction::Outgoing)
        .unwrap()
        .clone();
    assert_eq!(mine.delivery, Delivery::Waiting);
    assert_eq!(mine.quote.as_deref(), Some("Tu viens ?"));

    // Le fichier s'ouvre avant même d'être parti.
    app.send(Command::Download {
        message: mine.id,
        index: 0,
    });
    app.until("fichier", |_, e| matches!(e, Event::Downloaded { .. }));
    let saved = std::fs::read(app.data.join("telechargements/été.pdf")).unwrap();
    assert_eq!(saved, photo);

    app.until("parti", |a, _| {
        a.messages[&mine.id].delivery == Delivery::Done
    });
    let mut filed = 0;
    for _ in 0..3 {
        app.until_up_to_date();
        my_box.noop().await.unwrap();
        filed = my_box.examine("Sent").await.unwrap().exists;
        if filed > 0 {
            break;
        }
    }
    assert_eq!(filed, 1);

    for box_ in [&mut marie_box, &mut paul_box] {
        use futures::TryStreamExt;
        assert_eq!(box_.examine("INBOX").await.unwrap().exists, 1);
        let mails: Vec<_> = box_
            .fetch("1", "BODY.PEEK[]")
            .await
            .unwrap()
            .try_collect()
            .await
            .unwrap();
        let raw = mails[0].body().unwrap();
        let read = maildowze_extract::read(raw).unwrap();
        assert_eq!(read.title.as_deref(), Some("Re: Samedi"));
        assert_eq!(read.to, [marie.clone(), paul.clone()]);
        assert_eq!(
            maildowze_extract::file(raw, read.files[0].part).unwrap(),
            photo
        );
        let text = String::from_utf8_lossy(raw).into_owned();
        assert!(text.contains("In-Reply-To: <q@exemple.test>"));
    }

    // Fermée puis rouverte, l'app retrouve un seul exemplaire.
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(app.messages.len(), 2);
    app.close(false);
    let mut app = App::new(&me);
    app.until_up_to_date();
    assert_eq!(app.messages.len(), 2);
    app.close(false);
}

#[tokio::test]
#[ignore = "demande un serveur local"]
async fn un_envoi_impossible_le_dit_et_se_reprend() {
    let me = new_address("pannes");
    let _box = remote(&me).await;
    let mut app = App::new(&me);
    app.until_up_to_date();
    let failure = |app: &mut App, message: Outgoing| -> (u64, String) {
        app.send(Command::Send(message));
        let event = app.until("échec", |_, e| {
            matches!(e, Event::Delivery(_, Delivery::Failed(_)))
        });
        let Event::Delivery(id, Delivery::Failed(reason)) = event else {
            unreachable!()
        };
        (id, reason)
    };

    let unknown = new_address("refuse-x");
    let (id, reason) = failure(&mut app, outgoing(&me, &[&unknown], "Bonjour"));
    assert!(reason.contains(&unknown.to_string()), "{reason}");
    app.send(Command::Retry(id));
    app.until("nouvel échec", |_, e| {
        matches!(e, Event::Delivery(_, Delivery::Failed(_)))
    });

    let file = OutgoingFile {
        name: "film.mp4".into(),
        mime: "video/mp4".into(),
        content: std::sync::Arc::new(vec![1; 3_500_000]),
    };
    let heavy = Outgoing {
        files: vec![file.clone()],
        ..outgoing(&me, &[&me], "Regarde")
    };
    let (id, reason) = failure(&mut app, heavy);
    assert!(reason.starts_with("Trop lourd"), "{reason}");
    app.send(Command::Cancel(id));
    let back = app.until("repris", |_, e| matches!(e, Event::Returned { .. }));
    assert!(
        matches!(back, Event::Returned { text, files, .. } if text == "Regarde" && files == [file])
    );

    // La connexion coupe après la remise : l'app ne renvoie pas d'elle-même.
    let cut = new_address("coupe-x");
    let mut cut_box = remote(&cut).await;
    let (_, reason) = failure(&mut app, outgoing(&me, &[&cut], "Une seule fois"));
    assert_eq!(reason, maildowze_storage::UNSURE);
    assert_eq!(cut_box.examine("INBOX").await.unwrap().exists, 1);

    // Refus passager : le message attend, et peut encore être repris.
    app.send(Command::Send(outgoing(
        &me,
        &[&new_address("occupe-x")],
        "Plus tard",
    )));
    let event = app.until("en attente", |_, e| matches!(e, Event::Messages(_)));
    let Event::Messages(messages) = event else {
        unreachable!()
    };
    tokio::time::sleep(Duration::from_secs(7)).await;
    app.send(Command::Cancel(messages[0].id));
    app.until("repris", |_, e| matches!(e, Event::Returned { .. }));
    app.close(false);
}

#[tokio::test]
#[ignore = "demande un serveur local"]
async fn archiver_et_jeter_se_voient_dans_la_boite() {
    let address = new_address("rangement");
    let connector = Connector::new(authorities());
    let client = connector.open(&server()).await.unwrap();
    // Aucun dossier d'archives ni de corbeille au départ : l'app les crée.
    let mut box_ = connector
        .sign_in(client, &address.to_string(), &password())
        .await
        .unwrap();
    for n in 0..4 {
        box_.append("INBOX", None, Some(OLD), mail("marie@exemple.test", n))
            .await
            .unwrap();
    }
    let mut app = App::new(&address);
    app.until_up_to_date();
    let id = |app: &App, n: u32| {
        let start = format!("Message {n} ");
        let mut found = app.messages.values().filter(|m| m.text.starts_with(&start));
        found.next().unwrap().id
    };
    let (archived, deleted) = (id(&app, 0), id(&app, 1));
    app.send(Command::Archive(vec![archived], true));
    app.send(Command::Delete(vec![deleted]));
    app.until("suppression", |a, _| a.messages.len() == 3);

    let count = async |box_: &mut Mailbox, folder: &str| {
        box_.examine(folder).await.map_or(0, |folder| folder.exists)
    };
    let end = Instant::now() + Duration::from_secs(15);
    while count(&mut box_, "Archive").await != 1
        || count(&mut box_, "Trash").await != 1
        || count(&mut box_, "INBOX").await != 2
    {
        assert!(Instant::now() < end, "déplacement jamais fait");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    app.until_up_to_date();
    assert!(app.messages.contains_key(&archived) && app.messages.len() == 3);

    app.send(Command::Archive(vec![archived], false));
    let end = Instant::now() + Duration::from_secs(15);
    while count(&mut box_, "INBOX").await != 3 {
        assert!(Instant::now() < end, "retour jamais fait");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    app.until_up_to_date();
    assert!(app.messages.contains_key(&archived) && app.messages.len() == 3);
    app.close(false);
}

/// Fait ce que ferait le navigateur : ouvre la page du faux service, qui renvoie aussitôt à l'app.
fn browser(address: &Address) -> impl Fn(String) + use<> {
    let address = address.to_string();
    move |url: String| {
        let page = format!("{url}&essai_adresse={address}");
        std::thread::spawn(move || {
            let done = std::process::Command::new("curl")
                .args(["-sSL", "--max-time", "20", "--cacert"])
                .arg(setting("MAIL_DOWZE_EXTRA_CA"))
                .arg(page)
                .output()
                .unwrap();
            assert!(
                done.status.success(),
                "{}",
                String::from_utf8_lossy(&done.stderr)
            );
        });
    }
}

#[tokio::test]
#[ignore = "demande un serveur local"]
async fn la_connexion_par_la_page_du_service_ouvre_la_boite_et_l_envoi() {
    use maildowze_core::provider::GOOGLE;

    let address = new_address("page");
    let connector = Connector::new(authorities());
    let (found, kept) = crate::oauth::authorize(&connector, &GOOGLE, browser(&address))
        .await
        .unwrap();
    assert_eq!(found, address);
    assert!(crate::oauth::read(&kept).is_some());

    let client = connector.open(&server()).await.unwrap();
    let mut session = connector
        .sign_in(client, &address.to_string(), &kept)
        .await
        .unwrap();
    session.select("INBOX").await.unwrap();
    // Un nouveau jeton d'une heure se demande avec le jeton durable.
    crate::oauth::forget(&kept);
    let post = crate::smtp::Post::open(&connector, &sender(), &address.to_string(), &kept)
        .await
        .unwrap();
    post.close().await;

    let revoked = crate::oauth::keep(&GOOGLE, "revoque");
    let client = connector.open(&server()).await.unwrap();
    let refused = connector
        .sign_in(client, &address.to_string(), &revoked)
        .await;
    assert!(matches!(refused, Err(crate::session::Failure::Refused)));
    let stolen = Password(format!("{}x", kept.0));
    let client = connector.open(&server()).await.unwrap();
    assert!(
        connector
            .sign_in(client, &address.to_string(), &stolen)
            .await
            .is_err()
    );
}
