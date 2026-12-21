//! Le compte Mail Dowze vu par le moteur, contre un vrai serveur (`apps/serveur`) sur cet ordinateur.
//!
//! `MAIL_DOWZE_TEST_SERVEUR=http://localhost:8088 cargo test -p maildowze-mail --test compte -- --ignored`

use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use maildowze_core::{Command, Event, Preferences};
use maildowze_mail::{Config, Vault, start};

struct Engine {
    commands: tokio::sync::mpsc::UnboundedSender<Command>,
    events: Receiver<Event>,
    _data: std::path::PathBuf,
}

fn engine(name: &str) -> Engine {
    let data =
        std::env::temp_dir().join(format!("mail-dowze-compte-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    let (sender, events) = channel();
    let commands = start(
        Config {
            data: data.clone(),
            downloads: data.join("telechargements"),
            vault: Vault::Memory(Default::default()),
            extra_authorities: Vec::new(),
        },
        move |event| {
            let _ = sender.send(event);
        },
    );
    Engine {
        commands,
        events,
        _data: data,
    }
}

/// Attend la première nouvelle qui convient.
fn wait<T>(events: &Receiver<Event>, mut pick: impl FnMut(Event) -> Option<T>) -> T {
    loop {
        let event = events
            .recv_timeout(Duration::from_secs(20))
            .expect("le moteur ne répond pas");
        if let Event::AccountFailed(reason) = &event {
            panic!("compte refusé : {reason}");
        }
        if let Some(found) = pick(event) {
            return found;
        }
    }
}

#[test]
#[ignore = "demande un serveur Mail Dowze local"]
fn un_nouvel_ordinateur_retrouve_les_reglages_du_compte() {
    let server = std::env::var("MAIL_DOWZE_TEST_SERVEUR").expect("MAIL_DOWZE_TEST_SERVEUR");
    let email = format!("moteur-{}@exemple.test", std::process::id());
    let password = "un mot de passe de moteur".to_owned();

    // Premier ordinateur : pas de compte, puis inscription.
    let first = engine("premier");
    assert_eq!(
        wait(&first.events, |e| match e {
            Event::Account(info) => Some(info),
            _ => None,
        }),
        None
    );
    first
        .commands
        .send(Command::SignIn {
            server: server.clone(),
            email: email.clone(),
            password: password.clone(),
            name: "Essai Moteur".into(),
            create: true,
        })
        .unwrap();
    let info = wait(&first.events, |e| match e {
        Event::Account(Some(info)) => Some(info),
        _ => None,
    });
    assert_eq!(info.email, email);
    assert!(!info.token.is_empty());

    // Un réglage change : il part au compte quelques secondes plus tard.
    let mut preferences = Preferences::default();
    preferences.name = "Prénom Essai".into();
    preferences.settings.phone = true;
    first
        .commands
        .send(Command::Save(preferences.clone()))
        .unwrap();
    std::thread::sleep(Duration::from_secs(6));

    // Second ordinateur, neuf : il reprend les réglages du compte.
    let second = engine("second");
    wait(&second.events, |e| {
        matches!(e, Event::Account(None)).then_some(())
    });
    second
        .commands
        .send(Command::SignIn {
            server: server.clone(),
            email: email.clone(),
            password: password.clone(),
            name: String::new(),
            create: false,
        })
        .unwrap();
    let restored = wait(&second.events, |e| match e {
        Event::Restored(preferences) => Some(preferences),
        _ => None,
    });
    assert_eq!(restored, preferences);

    // Un mauvais mot de passe est refusé, avec un message lisible.
    let third = engine("troisieme");
    wait(&third.events, |e| {
        matches!(e, Event::Account(None)).then_some(())
    });
    third
        .commands
        .send(Command::SignIn {
            server: server.clone(),
            email: email.clone(),
            password: "pas le bon mot de passe".into(),
            name: String::new(),
            create: false,
        })
        .unwrap();
    let refused = loop {
        match third.events.recv_timeout(Duration::from_secs(20)).unwrap() {
            Event::AccountFailed(reason) => break reason,
            Event::Account(Some(_)) => panic!("mauvais mot de passe accepté"),
            _ => {}
        }
    };
    assert!(!refused.is_empty());

    // Déconnexion : le jeton du second ordinateur ne vaut plus rien.
    second.commands.send(Command::SignOut).unwrap();
    wait(&second.events, |e| {
        matches!(e, Event::Account(None)).then_some(())
    });
}
