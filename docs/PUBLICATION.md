# Ouvrir Mail Dowze au public

Ce qu'il reste à faire pour que des personnes extérieures installent Mail Dowze sans risque. Ces étapes demandent des comptes, des paiements ou des engagements au nom du projet : **c'est à la personne responsable du projet de les faire**, pas au code.

## 1. Avant tout : un audit de sécurité

L'app manipule des boîtes mail entières. Avant toute ouverture :

- [ ] Relecture du code par une personne extérieure, en priorité : `crates/mail` (connexions, OAuth, envoi), `crates/storage` (chiffrement), `crates/bridge` (accès du téléphone), `crates/trust` (alertes).
- [ ] Essais sur de vraies boîtes Gmail, Outlook, iCloud, Proton et une boîte d'entreprise, sur les trois systèmes.
- [ ] Essais du pont du téléphone sur un vrai iPhone et un vrai Android.
- [ ] `cargo audit` sans alerte ouverte (dépendances connues pour une faille).
- [ ] Procédure de réponse aux failles active (adresse de contact dans [SECURITY.md](../SECURITY.md)).

## 2. Signer les installateurs

Voir [INSTALLER.md](INSTALLER.md).

- [ ] Compte Apple Developer (99 USD par an), signature et notarisation dans le workflow `paquets.yml`.
- [ ] Certificat de signature Windows ou Azure Trusted Signing.

## 3. Google (Gmail)

L'accès complet à Gmail (`https://mail.google.com/`) est une autorisation **restreinte**.

- [ ] Un nom de domaine au projet (par exemple `dowze.ch`), vérifié dans la Google Search Console.
- [ ] Une page d'accueil et la [politique de confidentialité](CONFIDENTIALITE.md) publiées sur ce domaine.
- [ ] Écran de consentement complet, application passée « en production ».
- [ ] Demande de vérification : justification de l'accès, vidéo montrant la connexion et l'usage des mails.
- [ ] Évaluation de sécurité annuelle (CASA) par un organisme agréé par Google, payante, à renouveler chaque année.

Tant que ce n'est pas fait : 100 testeurs au maximum, ajoutés à la main, et la connexion par mot de passe d'application reste possible pour chacun.

## 4. Microsoft (Outlook)

- [ ] Vérification de l'éditeur (compte Microsoft Cloud Partner Program), sinon l'écran de connexion affiche « non vérifié ».
- [ ] Page de confidentialité et conditions d'utilisation renseignées dans l'inscription de l'app.

## 5. Textes légaux

- [ ] [Politique de confidentialité](CONFIDENTIALITE.md), relue par une personne compétente (nLPD suisse, RGPD).
- [ ] Conditions d'utilisation (logiciel fourni sans garantie, comme le prévoit la licence MIT).
- [ ] Mentions légales sur le site (éditeur, contact).

## 6. Badge bleu

- [ ] Garder la clé de signature hors ligne, avec une copie de secours en lieu sûr ([BADGE.md](BADGE.md)).
- [ ] Procédure publique pour demander, contester ou retirer un badge.
- [ ] Contrôle régulier des 165 domaines de la liste (rachat, abandon).

## 7. Mises à jour

- [ ] Publier les versions par étiquette `vX.Y.Z` (voir [INSTALLER.md](INSTALLER.md)).
- [ ] Plus tard : mise à jour automatique signée, plutôt qu'un simple avis.
