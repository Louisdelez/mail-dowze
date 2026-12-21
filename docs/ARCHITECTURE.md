# Architecture

Mail Dowze est un workspace Cargo. Chaque crate a un seul rôle, et l'interface ne parle jamais directement au réseau.

| Crate | Rôle |
|---|---|
| `crates/core` | Adresses, messages, regroupement en conversations, demandes, blocages. Aucun accès au réseau ni au disque |
| `crates/extract` | Transforme un mail brut en texte, liens et pièces jointes |
| `crates/trust` | Contrôle l'expéditeur : SPF, DKIM, DMARC |
| `crates/storage` | Base SQLite chiffrée, et mots de passe dans le trousseau du système |
| `crates/mail` | Connexion aux boîtes (IMAP), synchronisation, envoi (SMTP) |
| `crates/ui` | Écrans Dioxus |
| `crates/bridge` | Pont du téléphone : app web, relais chiffré de bout en bout par le compte, et accès direct sur le Wi-Fi |
| `apps/desktop` | Fenêtre native, reliée au moteur mail |
| `apps/serveur` | Serveur de dmail.dowze.ch : site, comptes, réglages, relais du téléphone (workspace Cargo à part, PostgreSQL) |

## Le trajet d'un mail

1. `mail` lit le mail sur le serveur, les plus récents d'abord.
2. `trust` vérifie que l'expéditeur est bien celui annoncé.
3. `extract` en tire le texte, les liens et les fichiers.
4. `storage` le range dans la base chiffrée.
5. `core` le place dans une conversation, et `ui` l'affiche.

## Le trajet d'un message envoyé

1. `ui` envoie `Command::Send` ; le message apparaît tout de suite, marqué « Envoi… ».
2. `storage` le garde dans la file `outbox` avec son étape : en attente, en cours, parti, échoué, rangé.
3. Après 5 secondes sans « Annuler », le facteur de la boîte (`mail/src/postman.rs`) l'envoie par SMTP. Sans réseau, il réessaie plus tard, même après un redémarrage.
4. Une fois parti, une copie est rangée dans « Envoyés », sauf si le fournisseur l'a déjà fait. La même empreinte évite tout doublon quand la boîte la relit.

Un message dont on ne sait pas s'il est parti (coupure pendant l'envoi) n'est jamais renvoyé tout seul : l'app le signale et laisse choisir.

## Archiver et supprimer

L'app note d'abord le déplacement dans la base, puis l'applique sur le serveur au début du passage suivant : archives ou corbeille de la boîte (créées si besoin), étiquettes chez Gmail. Un message mis à la corbeille disparaît aussitôt de l'app.

## Interface et moteur

Ils tournent sur deux fils séparés et s'échangent des messages définis dans `core/src/link.rs` :

- `Command` : ce que l'interface demande (connecter une boîte, marquer comme lu, ouvrir un fichier) ;
- `Event` : ce que le moteur annonce (nouveaux messages, état d'une boîte, échec).

## Le compte et le serveur

`apps/serveur` (axum, sqlx, PostgreSQL) sert le site, les comptes et le relais. Il a son propre workspace Cargo : sqlx et rusqlite ne peuvent pas se partager la bibliothèque SQLite.

- **Comptes** : mot de passe haché avec Argon2id ; session par cookie `HttpOnly` pour le navigateur, jeton (dont le serveur ne garde que l'empreinte SHA-256) pour l'ordinateur.
- **Ce que garde le compte** : réglages et contacts (`Preferences` en JSON), et pour chaque boîte son adresse, son service et ses serveurs. Le serveur refuse des réglages qui contiendraient un mot de passe. Le moteur (`crates/mail/src/cloud.rs`) envoie les réglages quelques secondes après un changement ; un ordinateur neuf reprend ceux du compte.
- **Relais** (`/api/relais`, WebSocket) : l'ordinateur s'y connecte avec son jeton, le téléphone avec sa session ; le serveur transmet des messages qu'il ne peut pas lire. Le protocole est décrit dans [TELEPHONE.md](TELEPHONE.md).
- **Mise en ligne** : image Docker (`apps/serveur/Dockerfile`), base PostgreSQL séparée, derrière le proxy HTTPS de l'hébergement.

## Choix importants

- **Les conversations sont calculées, pas enregistrées.** Un message garde toujours son adresse d'origine, donc fusionner ou séparer des adresses est réversible.
- **Un expéditeur non prouvé a sa propre conversation**, même s'il prétend être un contact.
- **Un mail rangé à plusieurs endroits n'apparaît qu'une fois**, grâce à une empreinte faite de son identifiant, de son expéditeur et de sa date.
- **Un mot de passe ne part que sur une connexion chiffrée** dont le certificat est valable pour ce serveur. Seule exception, les apps du même ordinateur comme Proton Bridge, dont le trafic ne passe pas par le réseau.
- **La base évolue par étapes** (`SCHEMA` dans `storage`). On ajoute une étape, on ne modifie jamais une étape publiée.
