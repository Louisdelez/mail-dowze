# Politique de confidentialité de Mail Dowze

*Version du 20 décembre 2026. Ce texte est un modèle à faire relire par une personne compétente en droit (Suisse : nLPD ; Union européenne : RGPD) avant l'ouverture au public.*

## En bref

Mail Dowze est une app installée sur ton ordinateur. **Il n'y a pas de serveur Mail Dowze** : tes mails, tes contacts et tes mots de passe restent sur ton ordinateur. Personne d'autre, ni le projet Mail Dowze, n'y a accès.

## Ce que l'app garde, et où

| Donnée | Où | Protection |
|---|---|---|
| Mails, pièces jointes, contacts, décisions (bloqué, accepté, archivé) | Base sur ton ordinateur | Chiffrée (SQLCipher), clé dans le trousseau du système |
| Mots de passe et autorisations Google ou Microsoft | Trousseau du système (macOS Trousseau, Windows Gestionnaire d'identification, Linux Secret Service) | Celle du système |
| Téléphones associés | Dossier de l'app | Seule une empreinte de leur jeton est gardée |

Supprimer une boîte dans l'app efface ses mails et son mot de passe de l'ordinateur. Désinstaller l'app et supprimer son dossier de données efface tout.

## Avec qui l'app communique

- **Tes services mail** (Gmail, Outlook, iCloud, etc.) : directement, connexion chiffrée, pour lire et envoyer tes mails. Rien ne passe par un intermédiaire.
- **Google ou Microsoft**, si tu choisis « Continuer avec Google » ou « Continuer avec Microsoft » : leur page de connexion s'ouvre dans ton navigateur ; l'app reçoit une autorisation qu'elle garde dans le trousseau. Elle ne voit jamais ton mot de passe.
- **GitHub**, une fois par jour, si le réglage « Chercher les nouvelles versions et entreprises vérifiées » est allumé : l'app demande s'il existe une nouvelle version et une nouvelle liste d'entreprises vérifiées. GitHub voit ton adresse IP, comme pour toute page web. Aucune donnée de mail n'est envoyée.
- **Ton téléphone**, si tu actives « Accès depuis le téléphone » : sur ton réseau local, en connexion chiffrée, seulement après association par code.

L'app ne contient **aucune mesure d'audience, publicité ni rapport d'erreur automatique**.

## Données Google

L'utilisation et le transfert, par Mail Dowze, d'informations reçues des API Google respectent la [Règle relative aux données des utilisateurs des services d'API Google](https://developers.google.com/terms/api-services-user-data-policy), y compris ses exigences d'utilisation limitée (*Limited Use*). Concrètement :

- les mails Gmail servent uniquement à les afficher et à y répondre dans l'app, sur ton ordinateur ;
- ils ne sont transmis à personne, ni utilisés pour de la publicité, ni pour entraîner un modèle d'intelligence artificielle ;
- personne ne les lit, ni chez Mail Dowze ni ailleurs.

## Tes droits

Comme toutes tes données sont sur ton ordinateur, tu les consultes, corriges et effaces toi-même dans l'app. Pour retirer l'accès de Mail Dowze à ton compte : [Google](https://myaccount.google.com/permissions), [Microsoft](https://account.live.com/consent/Manage).

## Contact

Questions : [issues du projet](https://github.com/Louisdelez/mail-dowze/issues). Failles de sécurité : voir [SECURITY.md](../SECURITY.md).
