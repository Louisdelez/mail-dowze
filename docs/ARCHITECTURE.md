# Architecture

Mail Dowze est un workspace Cargo. Chaque crate a un seul rôle, et l'interface ne parle jamais directement au réseau.

| Crate | Rôle |
|---|---|
| `crates/core` | Adresses, messages, regroupement en conversations, demandes, blocages. Aucun accès au réseau ni au disque |
| `crates/extract` | Transforme un mail brut en texte, liens et pièces jointes |
| `crates/trust` | Contrôle l'expéditeur : SPF, DKIM, DMARC |
| `crates/storage` | Base SQLite chiffrée, et mots de passe dans le trousseau du système |
| `crates/mail` | Connexion aux boîtes et synchronisation |
| `crates/ui` | Écrans Dioxus |
| `apps/desktop` | Fenêtre native, reliée au moteur mail |

## Le trajet d'un mail

1. `mail` lit le mail sur le serveur, les plus récents d'abord.
2. `trust` vérifie que l'expéditeur est bien celui annoncé.
3. `extract` en tire le texte, les liens et les fichiers.
4. `storage` le range dans la base chiffrée.
5. `core` le place dans une conversation, et `ui` l'affiche.

## Interface et moteur

Ils tournent sur deux fils séparés et s'échangent des messages définis dans `core/src/link.rs` :

- `Command` : ce que l'interface demande (connecter une boîte, marquer comme lu, ouvrir un fichier) ;
- `Event` : ce que le moteur annonce (nouveaux messages, état d'une boîte, échec).

## Choix importants

- **Les conversations sont calculées, pas enregistrées.** Un message garde toujours son adresse d'origine, donc fusionner ou séparer des adresses est réversible.
- **Un expéditeur non prouvé a sa propre conversation**, même s'il prétend être un contact.
- **Un mail rangé à plusieurs endroits n'apparaît qu'une fois**, grâce à une empreinte faite de son identifiant, de son expéditeur et de sa date.
- **Un mot de passe ne part que sur une connexion chiffrée** dont le certificat est valable pour ce serveur. Seule exception, les apps du même ordinateur comme Proton Bridge, dont le trafic ne passe pas par le réseau.
- **La base évolue par étapes** (`SCHEMA` dans `storage`). On ajoute une étape, on ne modifie jamais une étape publiée.
