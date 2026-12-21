# Politique de confidentialité de Mail Dowze

*Version du 21 décembre 2026. Ce texte est un modèle à faire relire par une personne compétente en droit (Suisse : nLPD ; Union européenne : RGPD) avant l'ouverture au public.*

## En bref

Mail Dowze est une app installée sur ton ordinateur. **Tes mails et les mots de passe de tes boîtes restent sur ton ordinateur.** Ton compte Mail Dowze, sur dmail.dowze.ch, garde seulement tes réglages et la liste de tes boîtes, et relaie ton téléphone vers ton ordinateur sans pouvoir lire ce qui passe.

## Ce que l'app garde sur ton ordinateur

| Donnée | Protection |
|---|---|
| Mails, pièces jointes, contacts, décisions (bloqué, accepté, archivé) | Base chiffrée (SQLCipher), clé dans le trousseau du système |
| Mots de passe et autorisations Google ou Microsoft | Trousseau du système (macOS Trousseau, Windows Gestionnaire d'identification, Linux Secret Service) |
| Clé de chiffrement du relais, téléphones associés | Dossier de l'app (la clé privée n'en sort jamais) |

## Ce que ton compte Mail Dowze garde sur dmail.dowze.ch

Le serveur tourne sur une machine gérée par le projet Mail Dowze.

| Donnée | Pourquoi |
|---|---|
| Ton adresse e-mail et ton nom | Te connecter |
| Une empreinte de ton mot de passe (Argon2id), jamais le mot de passe | Vérifier ta connexion |
| Tes réglages, tes contacts et tes décisions (bloqué, accepté, archivé) | Les retrouver sur un nouvel ordinateur |
| L'adresse, le service et les réglages de serveur de chaque boîte ajoutée, **jamais son mot de passe** | Retrouver tes boîtes prêtes à reconnecter |
| Tes ordinateurs et navigateurs connectés (nom, dernière visite, clé publique de l'ordinateur) | Les montrer et te permettre de les déconnecter |

Le serveur ne reçoit **aucun mail**. Il refuse les réglages de boîte qui contiendraient un mot de passe.

## Le relais du téléphone

Ton téléphone joint ton ordinateur par dmail.dowze.ch. Le contenu est **chiffré de bout en bout** (P-256, AES-256-GCM) entre le téléphone et l'ordinateur : le serveur transmet sans pouvoir lire. Le téléphone ne fait confiance qu'à la clé de l'ordinateur lue dans son QR code, jamais à une clé donnée par le serveur. Rien de ce qui passe par le relais n'est enregistré.

## Avec qui l'app communique

- **Tes services mail** (Gmail, Outlook, iCloud, etc.) : directement, connexion chiffrée.
- **Google ou Microsoft**, si tu choisis leur page de connexion.
- **dmail.dowze.ch** : ton compte et le relais du téléphone.
- **GitHub**, une fois par jour si le réglage est allumé : nouvelle version et liste des entreprises vérifiées.

L'app et le site ne contiennent **aucune mesure d'audience, publicité ni rapport d'erreur automatique**. Le site n'utilise qu'un cookie, celui de ta session.

## Données Google

L'utilisation et le transfert, par Mail Dowze, d'informations reçues des API Google respectent la [Règle relative aux données des utilisateurs des services d'API Google](https://developers.google.com/terms/api-services-user-data-policy), y compris ses exigences d'utilisation limitée (*Limited Use*). Concrètement :

- les mails Gmail servent uniquement à les afficher et à y répondre dans l'app, sur ton ordinateur ;
- ils ne sont transmis à personne, ni utilisés pour de la publicité, ni pour entraîner un modèle d'intelligence artificielle ;
- personne ne les lit, ni chez Mail Dowze ni ailleurs.

## Tes droits

Tes mails sont sur ton ordinateur : tu les gères dans l'app. Ce que garde ton compte se voit sur [dmail.dowze.ch/compte](https://dmail.dowze.ch/compte/), où **Supprimer mon compte** efface tout aussitôt. Les sauvegardes du serveur sont effacées au fil de leur rotation. Pour retirer l'accès de Mail Dowze à ton compte : [Google](https://myaccount.google.com/permissions), [Microsoft](https://account.live.com/consent/Manage).

## Contact

Questions : [issues du projet](https://github.com/Louisdelez/mail-dowze/issues). Failles de sécurité : voir [SECURITY.md](../SECURITY.md).
