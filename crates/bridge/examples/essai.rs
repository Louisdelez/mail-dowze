//! Pont du téléphone avec de faux messages, sur cet ordinateur seulement, pour voir l'app web.
//! `cargo run -p maildowze-bridge --example essai`, puis ouvrir l'adresse affichée.
//!
//! Avec `MAIL_DOWZE_RELAIS=<serveur>` et `MAIL_DOWZE_JETON=<jeton d'ordinateur>`, il se connecte aussi
//! au relais de ce serveur et affiche un lien d'association (voir docs/TELEPHONE.md).

use chrono::{Duration, Utc};
use maildowze_bridge::{Bridge, Config};
use maildowze_core::{
    Address, AuthStatus, Delivery, Direction, Event, Message, Origin, Preferences,
};

fn main() {
    let me = Address::parse("moi@exemple.test").unwrap();
    let mut id = 0;
    let mut message = |from: &str, others: &[&str], minutes: i64, text: &str, outgoing: bool| {
        id += 1;
        Message {
            id,
            account: me.clone(),
            address: Address::parse(from).unwrap(),
            others: others.iter().map(|a| Address::parse(a).unwrap()).collect(),
            direction: if outgoing {
                Direction::Outgoing
            } else {
                Direction::Incoming
            },
            auth: AuthStatus::Verified,
            origin: Origin::Live,
            subject: None,
            text: text.into(),
            quote: None,
            links: vec![],
            attachments: vec![],
            at: Utc::now() - Duration::minutes(minutes),
            read: minutes > 30,
            delivery: Delivery::Done,
        }
    };
    let messages = vec![
        message(
            "marie@exemple.test",
            &[],
            300,
            "Salut ! Tu es libre samedi ?",
            false,
        ),
        message("marie@exemple.test", &[], 290, "Oui, avec plaisir", true),
        message(
            "marie@exemple.test",
            &[],
            5,
            "Super, on se retrouve à 14 h devant la gare.",
            false,
        ),
        message(
            "security@facebookmail.com",
            &[],
            120,
            "Nouvelle connexion à ton compte depuis un Mac.",
            false,
        ),
        message(
            "paul@exemple.test",
            &["lea@exemple.test"],
            60,
            "Je réserve la table pour vendredi.",
            false,
        ),
        message(
            "lea@exemple.test",
            &["paul@exemple.test"],
            20,
            "Parfait, je serai là.",
            false,
        ),
        message("inconnu@promo.test", &[], 2000, "Gagne un voyage !", false),
    ];
    let (commands, mut sent) = tokio::sync::mpsc::unbounded_channel();
    let data = std::env::temp_dir().join("mail-dowze-pont-essai");
    std::fs::create_dir_all(&data).unwrap();
    let mut bridge = Bridge::start(
        Config {
            data,
            listen: ([127, 0, 0, 1], 47299).into(),
            plain: true,
        },
        commands,
    )
    .unwrap();
    let preferences = Preferences::default();
    bridge.observe(&Event::Ready {
        accounts: vec![me],
        preferences,
        messages,
    });
    let status = bridge.status();
    println!("{}  code {}", status.address, bridge.new_code());
    if let (Ok(server), Ok(token)) = (
        std::env::var("MAIL_DOWZE_RELAIS"),
        std::env::var("MAIL_DOWZE_JETON"),
    ) {
        bridge
            .start_relay(maildowze_bridge::RelayConfig {
                server,
                token,
                name: "Ordinateur d'essai".into(),
            })
            .unwrap();
        std::thread::sleep(std::time::Duration::from_secs(2));
        bridge.new_relay_link();
        let relay = bridge.status().relay.unwrap_or_default();
        println!("relais : connecté {} {:?}", relay.connected, relay.error);
        println!("lien : {}", relay.link.unwrap_or_default());
    }
    while let Some(command) = sent.blocking_recv() {
        println!("demande : {command:?}");
    }
}
