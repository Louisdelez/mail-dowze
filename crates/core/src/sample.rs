//! Fausse boîte mail pour la maquette. Aucun de ces messages n'est réel.

use chrono::{DateTime, Duration, Utc};

use crate::address::Address;
use crate::directory::{Brand, BrandDomain, Certification, Directory};
use crate::inbox::Inbox;
use crate::message::{
    Attachment, AuthStatus, Delivery, Direction, Link, MediaKind, Message, Origin,
};

fn landscape() -> String {
    let svg = "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 480 320'>\
<defs><linearGradient id='s' x2='0' y2='1'><stop stop-color='%23f7b267'/><stop offset='1' stop-color='%23fbe3c0'/></linearGradient></defs>\
<rect width='480' height='320' fill='url(%23s)'/><circle cx='350' cy='92' r='34' fill='%23fff4d6'/>\
<path d='M0 210 110 110l80 76 84-104 206 150v88H0z' fill='%235d6d8c'/>\
<path d='M0 250 140 180l120 60 110-46 110 50v76H0z' fill='%232f3e5c'/></svg>";
    format!("data:image/svg+xml;utf8,{svg}")
}

/// Les deux boîtes de la démonstration.
pub fn accounts() -> [Address; 2] {
    ["toi@gmail.com", "toi@atelier.example"]
        .map(|a| Address::parse(a).expect("adresse d'exemple valide"))
}

pub fn inbox(now: DateTime<Utc>) -> Inbox {
    let mut inbox = Inbox::new(Directory::new(vec![Brand {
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
            method: "Certificat de marque (exemple)".into(),
        }),
    }]));

    let [home, work] = accounts();
    inbox.own([home.clone(), work.clone()]);
    let message = |from: &str, minutes_ago: i64, text: &str| Message {
        id: 0,
        account: home.clone(),
        address: Address::parse(from).expect("adresse d'exemple valide"),
        others: vec![],
        direction: Direction::Incoming,
        auth: AuthStatus::Verified,
        origin: Origin::Live,
        subject: None,
        text: text.into(),
        quote: None,
        links: vec![],
        attachments: vec![],
        at: now - Duration::minutes(minutes_ago),
        read: true,
        delivery: Delivery::Done,
    };
    let sent = |to: &str, minutes_ago: i64, text: &str| Message {
        direction: Direction::Outgoing,
        ..message(to, minutes_ago, text)
    };
    const DAY: i64 = 24 * 60;

    // Louis : deux adresses, une seule conversation.
    inbox.add(message(
        "louis@gmail.com",
        DAY + 130,
        "Salut ! Tu viens toujours samedi ?",
    ));
    inbox.add(sent(
        "louis@gmail.com",
        DAY + 118,
        "Oui, je prends le train de 9 h. On se retrouve à la gare ?",
    ));
    inbox.add(Message {
        account: work.clone(),
        ..message(
            "louis@atelier-nord.ch",
            64,
            "Parfait. Je t'écris du bureau, garde aussi cette adresse.",
        )
    });
    inbox.add(Message {
        account: work.clone(),
        attachments: vec![Attachment {
            name: "refuge.jpg".into(),
            kind: MediaKind::Image,
            size: 2_480_000,
            preview: Some(landscape()),
        }],
        ..message(
            "louis@atelier-nord.ch",
            62,
            "La vue depuis le refuge, la semaine passée.",
        )
    });
    let louis = inbox.start(&Address::parse("louis@gmail.com").expect("adresse valide"));
    let _ = inbox.link_address(
        &louis,
        &Address::parse("louis@atelier-nord.ch").expect("adresse valide"),
    );

    // Facebook : trois adresses, deux domaines.
    inbox.add(message(
        "friendupdates@facebookmail.com",
        3 * DAY,
        "Marie Favre a accepté ton invitation.",
    ));
    inbox.add(message(
        "support@facebook.com",
        2 * DAY,
        "Ta demande a été traitée. Le nom de ta page est à jour.",
    ));
    let facebook = inbox.add(Message {
        subject: Some("Nouvelle connexion à ton compte".into()),
        links: vec![Link {
            label: "Vérifier la connexion".into(),
            domain: "facebook.com".into(),
            url: None,
        }],
        read: false,
        ..message(
            "security@facebookmail.com",
            18,
            "Connexion depuis un Mac, à Lausanne.\nSi c'était toi, tu n'as rien à faire.",
        )
    });
    inbox.accept(&facebook);

    // Marie : fichier joint.
    inbox.add(sent(
        "marie.favre@proton.me",
        5 * 60 + 20,
        "Tu as pu relire le contrat ?",
    ));
    inbox.add(Message {
        attachments: vec![Attachment {
            name: "Contrat relu.pdf".into(),
            kind: MediaKind::File,
            size: 348_000,
            preview: None,
        }],
        read: false,
        ..message(
            "marie.favre@proton.me",
            5 * 60,
            "Oui, tout est bon pour moi. J'ai juste corrigé la date en page 2.",
        )
    });

    // Boutique : mail commercial réduit à son contenu.
    let shop = inbox.add(Message {
        subject: Some("Ta commande est en route".into()),
        links: vec![Link {
            label: "Suivre le colis".into(),
            domain: "boulangerie-morel.ch".into(),
            url: None,
        }],
        ..message(
            "no-reply@boulangerie-morel.ch",
            DAY + 400,
            "Commande : 4821\nLivraison : mardi, entre 8 h et 10 h\nTotal : CHF 42.00",
        )
    });
    inbox.accept(&shop);

    // Un second Louis, sans rapport avec le premier.
    let other = inbox.add(Message {
        account: work.clone(),
        ..message(
            "louis@studio-lac.ch",
            4 * DAY,
            "Bonjour, le devis est prêt. Je peux passer jeudi ?",
        )
    });
    inbox.accept(&other);

    // Expéditeurs inconnus, dont une imitation de Louis.
    inbox.add(Message { read: false, ..message("nina.rochat@outlook.com", 95, "Bonjour, j'ai eu ton adresse par Marie. Tu cherches encore quelqu'un pour les photos ?") });
    inbox.add(Message {
        auth: AuthStatus::Unproven,
        links: vec![Link {
            label: "Payer maintenant".into(),
            domain: "paiement-urgent.example".into(),
            url: None,
        }],
        read: false,
        ..message(
            "louis@gmail.com",
            240,
            "C'est Louis, j'ai un problème. Tu peux me payer ça vite ? Je te rembourse demain.",
        )
    });
    inbox
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_maquette_montre_les_cas_importants() {
        let inbox = inbox(Utc::now());
        let names: Vec<_> = inbox.conversations().into_iter().map(|c| c.title).collect();
        assert_eq!(
            names,
            [
                "Facebook",
                "Louis",
                "Marie Favre",
                "Boulangerie Morel",
                "Louis"
            ]
        );
        assert_eq!(inbox.requests().len(), 2);
    }
}
