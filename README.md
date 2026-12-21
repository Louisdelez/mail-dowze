# Mail Dowze

**Tes mails, comme une messagerie.** Mail Dowze se connecte à tes boîtes mail et les affiche comme WhatsApp, Signal ou iMessage : une personne, une conversation.

**Site : [dmail.dowze.ch](https://dmail.dowze.ch)** · [Read this in English](README.en.md) · [Plan du projet](docs/PLAN.md) · [Architecture](docs/ARCHITECTURE.md) · [Développer](docs/DEVELOPPEMENT.md)

> [!WARNING]
> Projet en cours de construction, pas encore prêt pour un usage quotidien. L'app lit et envoie les mails, mais elle n'a encore été essayée qu'avec des boîtes de test. Les installateurs ne sont pas encore signés : macOS et Windows avertissent à la première ouverture ([docs/INSTALLER.md](docs/INSTALLER.md)).

## L'idée

- **Une conversation par personne ou par entreprise**, même avec plusieurs adresses.
- **Des bulles de texte et des pièces jointes**, sans la mise en page des mails.
- **Aucun dossier spam.** Les inconnus arrivent dans « Demandes », où tu les ajoutes ou les bloques.
- **L'app avertit, tu décides.** Un expéditeur dont l'identité n'est pas prouvée est signalé et gardé à part.
- **Tes mails restent chez toi.** L'app parle directement à ta boîte. Ton compte Mail Dowze garde seulement tes réglages et la liste de tes boîtes, jamais leurs mots de passe ni tes mails ([confidentialité](docs/CONFIDENTIALITE.md)).
- **Ton téléphone, de partout.** Il joint ton ordinateur par ton compte, chiffré de bout en bout.

## Ce qui marche

| | État |
|---|---|
| Lecture de tout l'historique et des nouveaux mails en direct | ✅ |
| Mails des spams du fournisseur, triés dans « Demandes » | ✅ |
| « Lu » synchronisé dans les deux sens | ✅ |
| Contacts à plusieurs adresses, regroupement par entreprise | ✅ |
| Contrôle de l'expéditeur (SPF, DKIM, DMARC), blocage, confiance | ✅ |
| Plusieurs boîtes, ensemble ou séparément | ✅ |
| Base locale chiffrée, mots de passe dans le trousseau du système | ✅ |
| Envoi : texte, photos, fichiers, réponses citées, 5 s pour annuler | ✅ |
| Envoi hors ligne : le message part au retour de la connexion | ✅ |
| Messages vocaux enregistrés dans l'app | ✅ |
| Conversations de groupe | ✅ |
| Archiver et supprimer, aussi dans la boîte d'origine | ✅ |
| Connexion par la page de Google et de Microsoft (Outlook) | ✅ prête, enregistrement chez eux à faire ([docs/OAUTH.md](docs/OAUTH.md)) |
| Notifications, réception fenêtre fermée, une seule app ouverte | ✅ |
| Ouverture au démarrage de l'ordinateur (option, désactivée au départ) | ✅ |
| Annonce des nouvelles versions | ✅ |
| Installateurs Mac, Windows et Linux ([docs/INSTALLER.md](docs/INSTALLER.md)) | ✅ non signés |
| Badge bleu : 116 entreprises dans une liste signée ([docs/BADGE.md](docs/BADGE.md)) | ✅ |
| Compte Mail Dowze : réglages, contacts et boîtes retrouvés sur un nouvel ordinateur | ✅ |
| Accès depuis le téléphone, de partout, chiffré de bout en bout ([docs/TELEPHONE.md](docs/TELEPHONE.md)) | ✅ texte seulement, pas encore essayé sur un vrai téléphone |
| Site [dmail.dowze.ch](https://dmail.dowze.ch) : compte, téléchargements, app web | ✅ ([serveur](apps/serveur)) |

La synchronisation est testée sur un serveur mail local. Les grands services (Gmail, iCloud, Yahoo, Infomaniak, GMX, Bluewin, Proton par Bridge) sont prévus dans l'app, mais leur test complet reste à faire.

## Essayer

Il faut [Rust](https://rustup.rs) stable. Sur Mac :

```bash
scripts/app-mac.sh --release
```

```bash
open "target/release/Mail Dowze.app"
```

Au premier lancement, l'app demande de se connecter à un compte Mail Dowze, ou d'en créer un. Le bouton **Essayer avec de faux messages** montre l'app sans compte ni boîte. Pour Linux, Windows et les tests, voir [Développer](docs/DEVELOPPEMENT.md).

Gmail, iCloud et Yahoo demandent un mot de passe d'application. L'app indique où le créer.

## Participer

Les idées, rapports de bug et corrections sont bienvenus : [CONTRIBUTING.md](CONTRIBUTING.md). Pour une faille de sécurité, suis plutôt [SECURITY.md](SECURITY.md).

## Licence

[MIT](LICENSE). Les noms et logos des services mail appartiennent à leurs propriétaires ; Mail Dowze n'est affilié à aucun d'eux.
