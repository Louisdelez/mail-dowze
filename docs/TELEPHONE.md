# Mail Dowze sur le téléphone

Le téléphone n'a pas besoin de sa propre app : il ouvre l'app web de [dmail.dowze.ch/app](https://dmail.dowze.ch/app/), qui joint ton ordinateur par ton compte Mail Dowze. Le téléphone ne se connecte jamais aux boîtes mail : il passe par l'ordinateur, qui garde les mots de passe et les mails.

## L'activer

1. Sur l'ordinateur, connecté à ton compte Mail Dowze : **Gérer les boîtes → Réglages → Accès depuis le téléphone**.
2. **Associer un téléphone** affiche un QR code, valable 10 minutes pour un seul appareil.
3. Sur le téléphone, scanner le QR code avec l'appareil photo. L'app web s'ouvre.
4. Se connecter avec le même compte Mail Dowze. Le téléphone est associé.
5. Pour l'installer comme une app : sur iPhone, **Partager → Sur l'écran d'accueil** dans Safari ; sur Android, **⋮ → Installer l'application** dans Chrome. La page [dmail.dowze.ch/telecharger](https://dmail.dowze.ch/telecharger) montre les étapes.

Sur un autre ordinateur, **Copier le lien** sous le QR code, puis coller ce lien dans l'app web.

Le téléphone affiche les conversations, les demandes et les archives, et envoie des messages par l'ordinateur. Il se met à jour tout seul quand un message arrive, de partout : il n'a pas besoin d'être sur le même Wi-Fi.

**Retirer l'accès à tous les téléphones** dans le même réglage les déconnecte aussitôt.

## Comment c'est protégé

Le serveur de dmail.dowze.ch relaie les échanges, mais **ne peut pas les lire** : ils sont chiffrés de bout en bout entre le téléphone et l'ordinateur.

- **Clé de l'ordinateur dans le QR code.** L'ordinateur a une paire de clés P-256, gardée dans son dossier de données. Sa clé publique est dans le QR code : le téléphone ne fait confiance qu'à elle, jamais à une clé donnée par le serveur.
- **Clé du téléphone qui ne sort pas.** Le téléphone crée sa propre paire de clés dans le navigateur (WebCrypto) ; sa clé privée n'est pas exportable.
- **Association.** Le QR code contient aussi un secret à usage unique (16 octets, 10 minutes). Le téléphone prouve qu'il le connaît (HMAC-SHA256) ; l'ordinateur répond par une preuve à son tour, puis retient la clé du téléphone. Un appareil inconnu est refusé.
- **Chaque connexion.** Les deux côtés échangent des clés éphémères ; la clé de session vient de deux échanges ECDH (éphémères et permanents) passés dans HKDF-SHA256, une clé par sens. Les messages sont chiffrés en AES-256-GCM avec un compteur : un message rejoué, modifié ou inventé coupe la connexion.
- **Le compte contrôle l'accès au relais.** Seuls un ordinateur et des navigateurs connectés au même compte se rejoignent. Le relais ne garde rien de ce qui passe.

Le protocole est écrit deux fois, à l'identique : `crates/bridge/src/chiffre.rs` et `crates/bridge/src/relais.rs` pour l'ordinateur, `crates/bridge/src/web/relais.js` pour le téléphone.

## Sur le Wi-Fi de la maison, sans passer par Internet

L'option **Aussi directement sur le Wi-Fi de la maison** ouvre en plus le pont local de l'ordinateur (HTTPS, certificat fabriqué par l'ordinateur, code de 8 chiffres). Le navigateur avertit que le certificat n'est pas reconnu : comparer le début de son empreinte avec celle affichée par Mail Dowze. La première fois, macOS ou Windows demande d'autoriser Mail Dowze à recevoir des connexions du réseau.

## Limites actuelles

- L'ordinateur doit être allumé, avec Mail Dowze ouvert (il peut rester en fond, fenêtre fermée).
- Pas encore de photos, de pièces jointes ni de messages vocaux depuis le téléphone : texte seulement.
- Accepter ou bloquer une demande, archiver, supprimer et gérer les contacts se font sur l'ordinateur.
- Pas de notifications sur le téléphone.
- L'app web n'a été essayée que dans un navigateur d'ordinateur à la taille d'un téléphone, pas encore sur un vrai iPhone ni un vrai Android.

## Essais

- `cargo test -p maildowze-bridge` : le pont local (association, lecture, envoi, accès retiré, connexion chiffrée).
- `scripts/essai-relais.sh` : démarre une base PostgreSQL dans Docker et le serveur sur cet ordinateur, puis vérifie le relais de bout en bout : appareil inconnu refusé, mauvaise preuve refusée, association, lien à usage unique, lecture et envoi chiffrés, message falsifié qui coupe la connexion.
- `cargo run -p maildowze-bridge --example essai` : le pont local avec de faux messages sur `http://127.0.0.1:47299`.
