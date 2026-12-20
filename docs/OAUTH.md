# Connexion par la page de Google et de Microsoft

Gmail et Outlook peuvent se connecter sans donner de mot de passe à Mail Dowze : l'app ouvre la page du service dans le navigateur, la personne s'y connecte, puis le navigateur revient dans l'app avec un accès limité aux mails (OAuth 2 avec PKCE).

Le code est prêt et essayé avec un faux service local (`scripts/faux-oauth.py`). Pour l'utiliser avec les vrais services, **Mail Dowze doit d'abord être enregistré chez chacun d'eux**. Seul le propriétaire du projet peut le faire, avec son propre compte. Sans cet enregistrement, l'app propose le mot de passe d'application pour Gmail et indique qu'Outlook n'est pas encore disponible.

## Google (Gmail)

1. Sur [console.cloud.google.com](https://console.cloud.google.com), créer un projet « Mail Dowze ».
2. Activer l'API Gmail.
3. Écran de consentement : type « Externe », nom « Mail Dowze », adresse de contact, page de confidentialité (voir [CONFIDENTIALITE.md](CONFIDENTIALITE.md)).
4. Ajouter les autorisations `https://mail.google.com/`, `openid` et `email`.
5. Identifiants → Créer un ID client OAuth → type **Application de bureau**.
6. Garder l'ID client et le secret client (pour une app installée, ce secret n'est pas vraiment secret : Google le demande quand même).

Tant que l'app est « en test », seuls les comptes ajoutés comme testeurs (100 au maximum) peuvent se connecter. L'autorisation `https://mail.google.com/` est dite « restreinte » : pour ouvrir l'app à tout le monde, Google demande une vérification, puis un audit de sécurité annuel par un organisme agréé (payant). Voir [PUBLICATION.md](PUBLICATION.md).

## Microsoft (Outlook, Hotmail, Microsoft 365)

1. Sur [entra.microsoft.com](https://entra.microsoft.com) → Inscriptions d'applications → Nouvelle inscription.
2. Nom « Mail Dowze » ; types de comptes : **comptes de n'importe quel annuaire et comptes Microsoft personnels**.
3. URI de redirection : plateforme **Applications mobiles et de bureau**, adresse `http://localhost`.
4. Authentification → autoriser les flux de clients publics : **Oui**.
5. Autorisations d'API → Ajouter → API utilisées par mon organisation → « Office 365 Exchange Online » : `IMAP.AccessAsUser.All` et `SMTP.Send` (délégués), plus `offline_access`, `openid` et `email`.
6. Garder l'ID d'application (client). Il n'y a pas de secret.

Pour les comptes d'entreprise, l'administrateur de l'entreprise peut devoir approuver Mail Dowze, et l'envoi SMTP authentifié doit être permis pour la boîte.

## Construire l'app avec ces identifiants

Les identifiants sont lus à la compilation :

```bash
MAIL_DOWZE_GOOGLE_CLIENT_ID=… MAIL_DOWZE_GOOGLE_CLIENT_SECRET=… MAIL_DOWZE_MICROSOFT_CLIENT_ID=… cargo build --release
```

Les mêmes variables, données au lancement, remplacent celles de la compilation : pratique pour essayer.

## Ce que fait l'app

- Le port de retour est choisi au hasard sur `127.0.0.1`, et un code aléatoire (`state`) empêche une autre page de glisser son propre code.
- Le jeton durable est rangé dans le trousseau du système, comme un mot de passe. Les jetons d'une heure restent en mémoire.
- Si la personne retire l'accès sur la page du service, la boîte passe en « refusée » et l'app propose de repasser par la page.

## Essayer sans compte

`scripts/essai-serveur.sh` lance un faux service de connexion et configure le serveur mail local pour qu'il contrôle les jetons auprès de lui. L'essai `la_connexion_par_la_page_du_service_ouvre_la_boite_et_l_envoi` fait tout le trajet : page, retour du navigateur, jetons, IMAP et SMTP.
