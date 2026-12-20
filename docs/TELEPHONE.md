# Mail Dowze sur le téléphone

Le téléphone n'a pas besoin de sa propre app : Mail Dowze, ouvert sur l'ordinateur, lui sert une petite app web. Le téléphone ne se connecte jamais aux boîtes mail : il passe par l'ordinateur, qui garde les mots de passe.

## L'activer

1. Sur l'ordinateur : **Gérer les boîtes → Réglages → Accès depuis le téléphone**.
2. La première fois, macOS ou Windows demande d'autoriser Mail Dowze à recevoir des connexions du réseau : il faut accepter.
3. **Associer un téléphone** affiche un QR code et un code de 8 chiffres, valable 10 minutes pour un seul téléphone.
4. Sur le téléphone, connecté au **même Wi-Fi**, scanner le QR code avec l'appareil photo.
5. Le navigateur avertit que la connexion n'est pas reconnue : le certificat est fabriqué par l'ordinateur, pas par une autorité. La connexion reste chiffrée. Comparer le début de l'empreinte affichée par le navigateur avec celle montrée dans Mail Dowze, puis continuer.

Le téléphone affiche les conversations, les demandes et les archives, et envoie des messages par l'ordinateur. Il se met à jour tout seul quand un message arrive.

**Retirer l'accès à tous les téléphones** dans le même réglage les déconnecte aussitôt.

## Sécurité

- Désactivé tant que la personne ne l'allume pas.
- Connexion TLS. Le certificat et sa clé restent dans le dossier de données de Mail Dowze.
- Code à usage unique de 8 chiffres, jeté après 5 essais faux ou 10 minutes.
- Le téléphone reçoit un jeton aléatoire de 256 bits ; l'ordinateur ne garde que son empreinte (SHA-256).
- Les pages imposent une politique de contenu stricte (pas de script venu d'ailleurs, pas d'intégration dans une autre page).

## Limites actuelles

- Le téléphone et l'ordinateur doivent être sur le même réseau, et l'ordinateur allumé avec Mail Dowze ouvert (il peut rester en fond, fenêtre fermée).
- Avec un certificat fabriqué par l'ordinateur, le navigateur n'installe pas l'app sur l'écran d'accueil comme une vraie app (PWA) et ne garde pas l'écran hors ligne. La page fonctionne quand même.
- Pas encore de photos, de pièces jointes ni de messages vocaux depuis le téléphone : texte seulement.
- Accepter ou bloquer une demande, archiver, supprimer et gérer les contacts se font sur l'ordinateur.
- Pas de notifications sur le téléphone.

## Hors de la maison, avec une vraie adresse HTTPS

Pour y accéder partout et installer l'app sur l'écran d'accueil, il faut une adresse HTTPS reconnue. La plus simple : [Tailscale](https://tailscale.com), gratuit pour un usage personnel, installé sur l'ordinateur et le téléphone. Sur l'ordinateur :

```bash
tailscale serve --bg https+insecure://localhost:47210
```

Le téléphone ouvre ensuite l'adresse `https://<nom-de-l-ordinateur>.<réseau>.ts.net` donnée par Tailscale, avec un vrai certificat. Rien n'est ouvert sur Internet : seuls les appareils du compte Tailscale y ont accès. Ce relais est à mettre en place par la personne elle-même ; Mail Dowze ne publie rien sur Internet.

## Essais

`cargo run -p maildowze-bridge --example essai` démarre le pont avec de faux messages sur cet ordinateur seulement (`http://127.0.0.1:47299`), et affiche un code d'association.


`cargo test -p maildowze-bridge` démarre le pont, vérifie qu'un téléphone non associé ne lit rien, associe un faux téléphone, lit une conversation, marque comme lu, envoie un message, retire l'accès, et contrôle la connexion chiffrée.
