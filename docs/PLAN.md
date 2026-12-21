# Mail Dowze : plan complet

Ce document décrit le but du projet, y compris ce qui n'est pas encore construit. L'état réel est en section 11.

Version 2, 20 décembre 2026.

**Direction :** une application native pour Mac, Windows et Linux, qui se connecte directement aux boîtes mail. Ensuite, ce même PC peut servir de serveur personnel pour ouvrir Mail Dowze en PWA sur iPhone, Android ou un autre PC.

**État :** l'app tourne sur Mac et synchronise les boîtes mail, en lecture seule. Le détail est en section 11. Pour l'ouvrir : `scripts/app-mac.sh`, puis `target/debug/Mail Dowze.app`.

## 1. L'idée

Mail Dowze connecte n'importe quelle boîte mail et l'affiche comme une messagerie instantanée. Une personne correspond à une conversation, une entreprise aussi. Les mails deviennent des bulles de texte, avec les photos, vidéos, sons et fichiers à côté.

Cinq règles guident tous les choix :

1. **Une identité, une conversation**, quel que soit le nombre d'adresses derrière.
2. **Du texte et des médias, jamais de mise en page.**
3. **Rien d'inutile à l'écran.** Les détails techniques sont dans le profil.
4. **On n'affiche une identité que si elle est prouvée.** Un mail douteux n'entre jamais dans la conversation de quelqu'un.
5. **L'app avertit, l'utilisateur décide.** Aucune alerte n'est une impasse : un bouton permet toujours de passer outre.

## 2. Contraintes qui façonnent le projet

| Sujet | Ce qui est vrai | Conséquence |
|---|---|---|
| App native | Elle peut parler directement aux boîtes mail, comme Thunderbird | Aucun serveur nécessaire pour l'utiliser sur son PC |
| Gmail, en test | 100 utilisateurs de test au maximum, reconnexion tous les 7 jours [1][2] | Convient à un petit groupe de testeurs |
| Gmail, usage personnel | Un projet Google de type « Personal » n'a ni vérification ni limite de 7 jours, mais il est réservé à son propriétaire et ce choix est définitif [2] | Idéal pour toi pendant le développement, dans un projet Google séparé |
| Gmail, ouvert au public | Vérification par Google. L'évaluation de sécurité annuelle vise les apps qui font passer les données par un serveur [3] | Garder les mails sur le PC devrait l'éviter, à confirmer avec Google, aussi pour l'accès à distance |
| Outlook.com | Connexion OAuth2 demandée, comptes personnels acceptés ; IMAP est désactivé par défaut [4][5] | L'écran de connexion guide l'utilisateur pour activer IMAP |
| Proton | Passe par Proton Bridge : abonnement payant et programme installé sur l'ordinateur [6] | Simple en natif : Mail Dowze parle à Bridge sur le même PC |
| PWA servie par le PC | Elle exige HTTPS ; une adresse locale du type `http://192.168.x.x` ne suffit pas [10][11] | Il faut une adresse HTTPS et un pont entre le téléphone et le PC |
| iPhone | Notifications seulement si la PWA est ajoutée à l'écran d'accueil et après un appui de l'utilisateur [7] | L'installation est une étape guidée |

## 3. Conversations, contacts et entreprises

### Un seul modèle : le correspondant

Un **correspondant** est une personne ou une entreprise. Il possède une ou plusieurs adresses et une seule conversation.

**Personne**
- Une adresse inconnue crée un nouveau correspondant.
- Dans ses contacts, l'utilisateur ajoute autant d'adresses qu'il veut à une personne. Les conversations fusionnent, par ordre chronologique.
- La fusion est réversible : retirer une adresse ressort ses messages.
- L'app peut proposer une fusion, mais ne fusionne jamais deux personnes toute seule. Un même nom ne prouve rien.

**Entreprise (exemple : Facebook)**
- Toutes les adresses d'une entreprise arrivent dans une seule conversation : sécurité, notifications, support, newsletters.
- Le regroupement se fait par **domaine authentifié**, jamais par le nom affiché. Un mail nommé « Facebook » envoyé depuis un autre domaine n'entre pas dans la conversation Facebook.
- Un **annuaire des entreprises** relie plusieurs domaines à une marque, par exemple `facebook.com` et `facebookmail.com` pour Facebook. Chaque domaine est vérifié avant d'y entrer, selon les règles de la section 5.
- Une entreprise absente de l'annuaire est regroupée automatiquement par son nom de domaine principal.
- L'utilisateur peut ajouter ou séparer une adresse à la main, comme pour une personne.

**Cas à ne pas confondre**

| Cas | Comportement |
|---|---|
| `jean@entreprise.ch`, un employé | Conversation « Jean » séparée. Le profil indique l'entreprise |
| `info@`, `support@`, `noreply@entreprise.ch` | Conversation de l'entreprise |
| Domaines grand public (Gmail, Outlook, Proton…) | Jamais regroupés : chaque adresse est une personne |
| Plateformes d'envoi partagées (Mailchimp…) | Jamais regroupées sous le nom de la plateforme |
| Marques d'un même groupe (Facebook, Instagram) | Une conversation par marque |
| Mail à plusieurs destinataires | Conversation de groupe, avec ses participants visibles |
| Liste de diffusion | Une conversation par liste |

### Nom affiché

1. Le nom donné par l'utilisateur dans ses contacts.
2. Sinon, pour une entreprise, le nom de la marque ou du domaine.
3. Sinon, ce qui est avant l'arobase : `louis@gmail.com` devient **Louis**.

Le profil indique « Utilise Gmail » ou le nom de domaine personnel, avec la liste des adresses.

**Une exception proposée :** si deux correspondants portent le même nom, le service s'affiche en petit (« Louis · Gmail », « Louis · exemple.com »). Sans cela, un escroc avec `louis@nimporte-quoi.com` serait identique au vrai Louis.

### Répondre à la bonne adresse

La réponse part vers la dernière adresse utilisée par la personne, depuis la boîte qui a reçu le message. Un appui sur le nom permet d'en choisir une autre. Pour une adresse `noreply`, la zone d'écriture est remplacée par « Cette adresse ne reçoit pas de réponse ».

### Même mécanique que WhatsApp, Signal ou iMessage

C'est la règle d'arbitrage du projet : en cas de doute, l'app se comporte comme une messagerie, pas comme un logiciel de mail.

| Geste de messagerie | Dans Mail Dowze |
|---|---|
| Écrire, envoyer avec Entrée, joindre, enregistrer un vocal | Identique, le destinataire reçoit un mail normal |
| Répondre à un message précis | Citation courte dans la bulle, reliée au bon mail |
| Épingler, archiver, mettre en sourdine, marquer non lu | Identique |
| Groupes | Un mail à plusieurs personnes, participants visibles |
| Inconnu | **Demandes** : ajouter, bloquer ou répondre. Pour une identité non prouvée : faire confiance ou bloquer |
| Bloquer | La personne disparaît, ses prochains mails aussi |
| Rechercher | Dans tout l'historique |
| Supprimer un message | Pour soi seulement : un mail envoyé ne peut pas être repris |
| « Vu », « en ligne », « en train d'écrire » | Impossible avec le mail. Envisageable plus tard entre deux utilisateurs de Mail Dowze |

On ne verra jamais : dossiers, libellés, Cc, Cci, « Répondre à tous », « Transférer en pièce jointe », signature.

## 4. Sécurité contre les arnaques

Séparer les conversations par adresse ne suffit pas : **l'adresse d'expéditeur d'un mail peut être falsifiée**. Chaque message est donc contrôlé avant d'être rangé.

| Résultat du contrôle | Ce que voit l'utilisateur |
|---|---|
| Expéditeur authentifié et connu | Le message arrive dans la conversation |
| Expéditeur authentifié mais inconnu | Le message arrive dans **Demandes** : ajouter, bloquer ou répondre directement |
| Expéditeur non authentifié | Le message arrive dans **Demandes**, marqué « Identité non prouvée », même s'il prétend venir d'un contact. Deux boutons : **Bloquer** ou **Faire confiance** |
| Imitation détectée (nom d'un contact, domaine ressemblant) | Alerte rouge avec l'adresse complète |

- **Contrôles :** SPF, DKIM et DMARC. On lit le résultat ajouté par le fournisseur de la boîte, en ignorant tout résultat glissé par l'expéditeur, et on revérifie la signature DKIM nous-mêmes.
- **Au premier lancement**, les personnes à qui l'utilisateur a déjà écrit sont acceptées d'office.
- **Aucun dossier spam.** Mail Dowze récupère aussi les mails que Gmail ou Outlook ont classés en indésirables, et applique ses propres règles. Un contact mis en spam par erreur retrouve sa conversation ; un inconnu arrive dans **Demandes**.
- **Faire confiance** rend la conversation normale : elle rejoint la liste et on peut répondre. Elle garde une mention discrète « Non prouvé » et reste séparée du vrai contact, pour que le prochain faux message n'arrive pas chez lui. Ce choix s'annule dans le profil.
- **Demandes** fonctionne comme sur WhatsApp, avec un compteur. Rien n'est supprimé automatiquement : c'est l'utilisateur qui décide.
- **Demandes ne sonne pas**, pour que les spams ne dérangent jamais.
- **Liens :** le vrai domaine est affiché. Un texte qui annonce un site et mène ailleurs déclenche une alerte.
- **Bloquer** et **Se désabonner** sont accessibles en un geste, avec le désabonnement standard des newsletters quand il existe. Bloquer une entreprise bloque toutes ses adresses. La liste des bloqués est dans les réglages, pour revenir en arrière.

**Limite à connaître :** si le compte de quelqu'un est piraté, le mail vient réellement de son adresse et passera les contrôles. L'app réduit fortement les arnaques, elle ne les supprime pas.

## 5. Badge bleu certifié

Le badge est une pastille bleue avec une coche. Il signifie **« cette identité a été vérifiée »**, pas « cet expéditeur est honnête », ni simplement « ce mail est authentique ».

### La base d'entreprises vérifiées

Il n'existe pas de base unique et complète à récupérer. Mail Dowze combine donc deux sources.

| Source | Ce qu'elle apporte | Mise à jour |
|---|---|---|
| **Certificats de marque officiels (VMC)** | Nom légal, logo et domaines, vérifiés par un organisme agréé. C'est le critère de Gmail pour sa propre coche [8] | Automatique, lue dans les enregistrements publics du domaine |
| **Base Mail Dowze** | Les entreprises sans certificat, et le lien entre plusieurs domaines d'une même marque | Par nous, sous forme de fichier signé |

Relevé du 20 décembre 2026 sur les enregistrements publics :

| Entreprise | Certificat de marque | Protection contre la falsification (DMARC) |
|---|---|---|
| Apple, UBS, Digitec | Oui, lu avec succès | Oui |
| PayPal, Amazon, LinkedIn | Annoncé, contenu non contrôlé | Oui |
| Facebook, Meta, Instagram, PostFinance | Non trouvé | Oui |

Facebook a donc besoin de notre base pour obtenir son badge.

### Quand le badge s'affiche

Les deux réponses doivent être oui, pour chaque message :

1. **Le mail vient-il vraiment de ce domaine ?** Contrôle DMARC réussi, sur le domaine de l'adresse affichée.
2. **Ce domaine appartient-il à une entreprise vérifiée ?** Certificat de marque valide, ou entrée valide dans notre base.

On vérifie **le domaine**, pas chaque adresse : les futures adresses d'une entreprise sont reconnues toutes seules. Les domaines ouverts à tous (Gmail, Outlook, Proton…) et les plateformes d'envoi partagées ne peuvent jamais être certifiés.

Pour un certificat, l'app contrôle l'organisme qui l'a signé, les dates, les domaines inscrits et le logo. Un enregistrement incomplet ou illisible ne donne aucun badge.

### Entrer dans la base

Chaque entrée contient : marque, nom légal, pays, domaines, preuves, date de vérification et date d'expiration.

- **Deux preuves indépendantes** pour chaque domaine. Par exemple : le site officiel de l'entreprise qui cite ce domaine, un registre du commerce, ou un enregistrement DNS ajouté à notre demande.
- **Le domaine doit être protégé** contre la falsification. Sinon, pas de badge.
- **Un nouveau contrôle au moins une fois par an**, et immédiat si le domaine change de propriétaire ou perd sa protection.
- **En cas de doute, pas de badge.** Une pastille manquante gêne peu ; une pastille donnée à tort trompe tout le monde.
- Une entreprise peut demander son inscription ou une correction. Le badge n'est jamais à vendre.

**Liste de départ :** environ 100 entreprises parmi les plus présentes dans les boîtes mail. Banques et paiements, livraison, réseaux sociaux, boutiques, télécoms, transports, assurances et administrations suisses. Les plus imitées par les escrocs passent en premier.

### Comment le badge reste fiable

- Chaque certification peut être mise à jour, suspendue ou révoquée, avec un historique.
- Le fichier de la base est signé et numéroté. L'app refuse une version modifiée ou plus ancienne, et le télécharge en entier, sans jamais envoyer la liste de ses contacts.
- La clé de signature est conservée hors ligne. Une console, réservée à Mail Dowze, gère les demandes et les publications.
- Sans connexion, la dernière base reste utilisable jusqu'à l'expiration de chaque entrée.
- Les coches et symboles imitant le badge sont retirés des noms d'expéditeur.
- Un appui sur le badge explique qui a été vérifié, quand et comment.

**Limite à connaître :** un escroc peut parfois utiliser le vrai service d'une entreprise, par exemple une fausse facture envoyée à travers PayPal. Le mail vient alors réellement de PayPal. Le badge prouve l'expéditeur, pas le contenu ; les alertes sur les liens et les demandes d'argent restent donc actives.

Les entreprises passent en premier. La certification de particuliers, plus sensible car elle touche à des pièces d'identité, vient ensuite.

## 6. Transformer un mail en message

1. **Décoder** le mail : textes, HTML, images intégrées, pièces jointes.
2. **Nettoyer :** mise en page, textes cachés, pixels espions, styles et scripts disparaissent.
3. **Retirer le superflu :** historique cité, signature répétée, mentions légales, pied de page commercial.
4. **Garder le sens :** paragraphes, listes, tableaux simples transformés en lignes « Total : 42 CHF ».
5. **Convertir les boutons** en liens courts, avec leur vrai domaine.
6. **Trier les images :** logos et décorations supprimés, vraies photos affichées comme médias.
7. **Replier** les longs messages derrière « Lire la suite ».

**Objet du mail :** affiché en petite ligne grasse seulement quand il apporte une information nouvelle. À l'envoi, il est créé à partir des premiers mots, et reste modifiable.

**Images distantes :** les charger peut prévenir l'expéditeur que le mail est ouvert. Elles ne sont chargées que pour un correspondant accepté.

**Filet de sécurité :** aucune extraction n'est parfaite. « Voir l'original » reste disponible dans le menu du message, jamais dans l'interface principale. En cas de doute, l'app garde le texte plutôt que de le supprimer.

**Sans IA en version 1 :** des règles fixes sont prévisibles, testables, et n'envoient aucun mail à un tiers.

## 7. Envoyer

- Texte, photos, vidéos, fichiers et messages vocaux enregistrés dans l'app.
- Le destinataire reçoit un mail normal et propre dans n'importe quelle messagerie, sans avoir Mail Dowze.
- Photos et vidéos sont compressées selon la limite de taille du fournisseur. Un fichier trop lourd est signalé avant l'envoi.
- Annulation possible pendant quelques secondes.
- États : en attente, envoyé, échec avec « Réessayer ». Une adresse refusée s'affiche sur le message concerné.
- **Pas de « lu » :** le mail ne permet pas de le savoir de façon fiable sans pistage.
- Hors connexion, le message est mis en file et part au retour du réseau.

## 8. Synchronisation complète, passé et futur

Tous les mails de chaque boîte connectée sont dans l'app : **tout l'historique**, puis chaque nouveau mail dès son arrivée.

**Le passé**
- L'import commence par les mails récents, pour que l'app soit utilisable tout de suite, puis remonte jusqu'au premier mail de la boîte.
- Il se fait en arrière-plan, avec une progression visible. Après une coupure ou un redémarrage, il reprend où il en était.
- Les mails reçus, envoyés et archivés sont importés. Un même mail présent dans plusieurs dossiers ou libellés Gmail n'apparaît qu'une fois.
- Les spams sont importés comme les autres mails. Seule la corbeille est laissée de côté, car ce sont des mails que l'utilisateur a supprimés.
- L'historique ne déclenche aucune notification. Les anciens expéditeurs deviennent des conversations normales ; ceux qui n'existent que dans les spams vont dans **Demandes**.

**Le futur**
- L'app reste connectée à la boîte et reçoit les nouveaux mails en continu. Fermer la fenêtre la laisse active près de l'horloge ; elle peut se lancer avec l'ordinateur.
- Si le PC était éteint, tout ce qui est arrivé entre-temps est rattrapé au démarrage.

**Dans les deux sens**
- Lu, archivé, supprimé ou envoyé dans Mail Dowze : le changement apparaît aussi dans Gmail, Outlook ou la boîte d'origine, et inversement.
- Supprimer met le mail à la corbeille de la boîte d'origine, jamais en suppression définitive.

**Où sont les données**
- Le PC garde le texte de tous les messages, et la recherche porte sur tout l'historique, même hors connexion.
- Les photos, vidéos et fichiers anciens sont repris dans la boîte d'origine quand on les ouvre.
- Le téléphone garde les conversations récentes hors ligne et charge le reste en remontant.

**Ce qui marche déjà (étape 2)**
- Historique complet, spams compris, reprise après coupure, nouveaux mails en direct. Les dossiers autres que la réception sont relus toutes les quatre minutes.
- « Lu » passe dans les deux sens. Déplacer ou supprimer un mail ailleurs se voit ici.
- L'app n'écrit rien d'autre dans la boîte d'origine que « lu ». Archiver et supprimer depuis Mail Dowze restent à faire.
- La synchronisation tourne tant que l'app est ouverte. L'arrière-plan arrive à l'étape 8.
- Un mot de passe n'est jamais envoyé sans connexion chiffrée au certificat valable. Si le domaine annonce un serveur situé ailleurs, l'app demande confirmation.

**Limites :** les fournisseurs restreignent le volume téléchargé, donc une très grosse boîte peut demander plusieurs passages. Pour Proton, Bridge doit être ouvert.

## 9. Écrans

| Écran | Contenu |
|---|---|
| Conversations | Recherche, liste (photo, nom, badge, dernier message, heure, non lus), bouton nouveau message |
| Conversation | Nom et badge, bulles, médias, zone d'écriture avec pièce jointe et micro |
| Profil | Service utilisé, adresses, badge, médias partagés, fusionner, bloquer |
| Demandes | Nouveaux expéditeurs, spams compris : ajouter, bloquer, répondre |
| Contacts | Personnes et entreprises, ajout, plusieurs adresses |
| Ajouter une boîte | Saisie de l'adresse, fournisseur détecté, connexion guidée |
| Réglages | Boîtes connectées, notifications, apparence, sécurité, appareils reliés |

- **PC :** liste à gauche, conversation à droite, raccourcis clavier. **Fenêtre étroite et téléphone :** un écran à la fois, avec la même interface.
- **Plusieurs boîtes :** tout est réuni par défaut, avec un filtre par boîte.
- **Style :** celui des apps Apple. Police et couleurs du système, barre latérale flottante, bulles façon iMessage avec l'heure au centre, point bleu pour les non lus, profil en cartes comme Contacts. Rond pour une personne, carré arrondi pour une entreprise. Thèmes clair et sombre automatiques. Contrastes, lecteurs d'écran et réduction des animations pris en compte.
- **Langues :** français d'abord, textes prêts pour la traduction.

**Boîtes et nouveau message**
- En haut à gauche, la boîte affichée ouvre un menu : toutes les boîtes ensemble, chaque adresse, puis l'ajout d'une adresse tout en bas.
- Une conversation montre les messages de la boîte choisie. Les contacts, les demandes acceptées et les blocages valent pour toutes les boîtes.
- L'ajout propose les services courants. « Autre boîte » cherche le serveur toute seule, ou se règle à la main : serveur, port, chiffrement, nom d'utilisateur.
- Le bouton de nouveau message ouvre une conversation vide avec le champ « À : », qui accepte un contact ou une adresse. Quittée sans rien écrire, elle disparaît.

## 10. Architecture

```text
 ┌───────────── Ton PC (Mac, Windows, Linux) ─────────────┐
 │  Mail Dowze, application native Rust                   │        Boîtes mail
 │  ┌──────────────┐   ┌───────────────────────────────┐  │  IMAP  ┌────────────┐
 │  │ Interface    │◄─►│ Synchronisation               │◄─┼───────►│ Mail perso │
 │  │ Dioxus       │   │ Contrôle des expéditeurs      │  │  SMTP  │ Gmail      │
 │  └──────────────┘   │ Mail → message                │  │ OAuth2 │ Outlook    │
 │                     │ Base chiffrée locale          │  │        └────────────┘
 │  ┌──────────────┐   └───────────────▲───────────────┘  │
 │  │ Proton Bridge│◄──────────────────┤                  │
 │  └──────────────┘   ┌───────────────┴───────────────┐  │
 │                     │ Mode serveur (optionnel)      │  │
 └─────────────────────┴───────────────┬───────────────┴──┘
                                       │ chiffré de bout en bout
                                ┌──────┴───────┐
                                │ Pont HTTPS   │  ne peut pas lire les messages
                                └──────┬───────┘
                          PWA : iPhone, Android, autre PC
```

### L'app native

| Besoin | Choix |
|---|---|
| Interface | Dioxus 0.7, même code Rust pour l'app native et la future PWA |
| Base locale | SQLite, intégrée à l'app et chiffrée |
| Mots de passe et accès | Trousseau du système (Mac, Windows, Linux) |
| Réception et envoi | async-imap, puis mail-send |
| Lecture et contrôle des mails | mail-parser, mail-auth |

**Pourquoi Dioxus :** le code Rust s'exécute en natif, et l'affichage utilise le moteur web déjà présent dans le système [12]. Cela apporte les emojis, la sélection de texte, l'audio, la vidéo et les lecteurs d'écran, et permet de réutiliser les écrans pour la PWA. Une interface dessinée entièrement en Rust (Slint, GPUI) obligerait à en écrire une seconde pour le téléphone.

### Le PC comme serveur

Construit dans `crates/bridge` (voir [TELEPHONE.md](TELEPHONE.md)) :

1. L'app demande un **compte Mail Dowze** (site [dmail.dowze.ch](https://dmail.dowze.ch), serveur `apps/serveur`). Le compte garde les réglages et la liste des boîtes, jamais leurs mots de passe ni les mails.
2. Dans les réglages, l'utilisateur active **Accès depuis le téléphone**. Éteint par défaut.
3. Le PC se connecte au relais de dmail.dowze.ch et affiche un QR code avec sa clé publique et un secret à usage unique. Le téléphone ouvre l'app web (PWA installable), se connecte au même compte et s'associe.
4. Les échanges sont chiffrés de bout en bout entre le téléphone et le PC : le relais ne peut pas les lire.
5. Le téléphone affiche les conversations et envoie par le PC, de partout. Il est prévenu de chaque nouveauté.
6. En option, le PC sert aussi l'app directement sur le Wi-Fi de la maison.
7. **Retirer l'accès à tous les téléphones** les coupe aussitôt.

**Le PC doit être allumé, avec Mail Dowze ouvert (même fenêtre fermée).**

Pas encore fait : photos, fichiers et vocaux depuis le téléphone, notifications sur le téléphone, essai sur un vrai iPhone et un vrai Android.

### Organisation du workspace Cargo

```text
Mail Dowze/
├── Cargo.toml
├── apps/
│   ├── desktop/      app native Mac, Windows, Linux
│   └── serveur/      site dmail.dowze.ch, comptes, relais (workspace à part)
└── crates/
    ├── core/         correspondants, regroupement, règles
    ├── ui/           écrans de l'app native
    ├── mail/         IMAP, SMTP, OAuth2, compte Mail Dowze
    ├── extract/      mail vers message
    ├── trust/        authentification des expéditeurs
    ├── storage/      base locale chiffrée, secrets dans le trousseau
    └── bridge/       app web du téléphone, relais chiffré, pont Wi-Fi
```

### Protection des données

- Les mails restent sur le PC et dans la boîte d'origine. Le serveur de Mail Dowze ne les reçoit jamais : il garde seulement le compte, les réglages et la liste des boîtes (sans mot de passe), et relaie le téléphone sans pouvoir lire.
- La base est chiffrée, avec une clé conservée dans le trousseau du système.
- La boîte d'origine reste la référence : perdre le PC ne fait perdre aucun mail. Les contacts et regroupements pourront être exportés.

## 11. Étapes

**Où on en est, le 21 décembre 2026 :** comptes Mail Dowze et relais chiffré du téléphone ajoutés, site sur dmail.dowze.ch.  toutes les étapes ont leur code, testé sur un serveur mail local (`scripts/essai-serveur.sh`) et par les contrôles automatiques sur macOS, Windows et Linux. Rien n'a encore été essayé avec une vraie boîte Gmail, Outlook, iCloud ou Proton, ni sur un vrai Windows, un vrai Linux ou un vrai téléphone. Ce qui reste demande des comptes ou des paiements : enregistrer Mail Dowze chez Google et Microsoft ([OAUTH.md](OAUTH.md)), signer les installateurs ([INSTALLER.md](INSTALLER.md)), audit et textes légaux ([PUBLICATION.md](PUBLICATION.md)).

| Étape | Contenu | Terminé quand | État |
|---|---|---|---|
| 0. Fondations | Workspace Rust, règles de regroupement testées | Tout compile et les tests passent | ✅ |
| 1. Maquette native | Écrans principaux avec de faux messages | Tu valides le design sur ton Mac | ✅ |
| 2. Synchronisation | Boîte IMAP, base locale, historique complet, nouveaux mails, deux sens | Le nombre de mails correspond à la boîte d'origine, sans doublon | ✅ serveur d'essai |
| 3. Extraction | Mail vers message, corpus de test | Aucun montant, date, code ou lien important perdu sur le corpus | ✅ corpus d'essai |
| 4. Envoi | Texte, médias, vocal, groupes, file hors ligne | Réponses correctes dans Gmail, Outlook et Apple Mail | ✅ serveur d'essai ; vocal sans vrai micro |
| 5. Contacts et entreprises | Plusieurs adresses, fusion, annuaire | Facebook et une personne à trois adresses ont chacun une conversation | ✅ |
| 6. Confiance | Authentification, demandes, alertes, blocage | Les mails falsifiés de test n'entrent jamais dans la conversation du vrai contact | ✅ |
| 7. Gmail, Outlook, Proton | Connexions OAuth2, Proton par Bridge | Tous les mails passés sont présents et les nouveaux arrivent seuls | 🟡 code prêt, inscription chez Google et Microsoft à faire |
| 8. Vraie app | Notifications, icône près de l'horloge, démarrage automatique, installateurs et mises à jour | Installée et utilisée sur un Mac, un Windows et un Linux | 🟡 installateurs non signés, essayés seulement sur Mac |
| 9. Badge bleu | Certificats de marque, base signée, console, liste de départ d'environ 100 entreprises | Apple reçoit son badge par certificat et Facebook par notre base ; mise à jour et révocation visibles dans l'app | 🟡 base signée de 116 entreprises ; certificats de marque (BIMI) pas encore lus |
| 10. PC serveur et PWA | Compte, relais chiffré de bout en bout, QR code, PWA, notifications | Validé sur un vrai iPhone, un Android et un autre PC, hors de la maison | 🟡 de partout par le compte, texte seulement ; pas encore essayé sur un vrai téléphone |
| 11. Ouverture | Audit, vérification Google, textes légaux | Des utilisateurs extérieurs peuvent l'installer | ⬜ voir PUBLICATION.md |

**Première version pour toi : étapes 0 à 8.** Tant que l'étape 6 n'est pas faite, l'app reste réservée aux essais.

Les installateurs Mac et Windows devront être signés pour s'ouvrir sans avertissement, ce qui demande des comptes développeur payants.

Pour l'ouverture publique, le connecteur Gmail devra probablement passer d'IMAP à l'API Gmail : Google réserve l'accès IMAP complet aux apps qui ont besoin de la suppression définitive [9].

## 12. Risques

| Risque | Réponse |
|---|---|
| PC éteint, donc téléphone sans nouveaux mails | L'expliquer dès l'activation, garder un cache, proposer une machine toujours allumée |
| Vérification Google longue ou refusée | La lancer tôt. Les autres boîtes n'en dépendent pas |
| Extraction qui supprime une information utile | Corpus de test, garder en cas de doute, « Voir l'original » |
| Mauvais regroupement d'entreprise | Domaines vérifiés, séparation manuelle, aucun domaine partagé |
| Beaucoup de spams dans Demandes, avec des adresses qui changent sans cesse | Aucune notification, « Tout bloquer », blocage d'un domaine entier |
| Mail légitime mal authentifié | Classé dans Demandes avec compteur, jamais supprimé |
| Badge donné à tort ou base piratée | Deux preuves par domaine, clé hors ligne, révocation, aucun badge en cas de doute |
| Base d'entreprises qui vieillit | Expiration de chaque entrée, contrôle automatique régulier des domaines |
| Import interrompu ou limité par le fournisseur | Reprise automatique, rythme adapté, comptage comparé à la boîte |
| Différences d'affichage entre systèmes | Essais sur les trois systèmes à chaque étape |
| Accès à distance détourné | Clés par appareil, chiffrement de bout en bout, retrait immédiat, audit avant ouverture |

## 13. Décisions à prendre

| # | Question | Ma recommandation |
|---|---|---|
| 1 | Pour toi seul d'abord, ou public dès le départ ? | Toi et quelques testeurs |
| 2 | Afficher le service si deux personnes ont le même nom ? | Oui, seulement dans ce cas |
| 3 | Garder « Voir l'original » dans le menu ? | Oui, pour les factures et documents officiels |
| 4 | Badge pour qui en premier ? | Les entreprises, les particuliers ensuite |
| 5 | Quel nom de domaine pour le site et la vérification Google ? | `dowze.ch`, à choisir avant l'étape 11 |

La maquette applique ces recommandations. Aucune n'empêche d'avancer.

## Sources

Consultées le 20 décembre 2026. Les versions des bibliothèques viennent de crates.io.

1. [Google, OAuth 2.0](https://developers.google.com/identity/protocols/oauth2)
2. [Google, audience des applications](https://support.google.com/cloud/answer/15549945)
3. [Google, vérification des accès restreints](https://developers.google.com/identity/protocols/oauth2/production-readiness/restricted-scope-verification)
4. [Microsoft, réglages Outlook.com](https://support.microsoft.com/en-us/office/pop-imap-and-smtp-settings-for-outlook-com-d088b986-291d-42b8-9564-9c414e2aa040)
5. [Microsoft, OAuth pour IMAP et SMTP](https://learn.microsoft.com/en-us/exchange/client-developer/legacy-protocols/how-to-authenticate-an-imap-pop-smtp-application-by-using-oauth)
6. [Proton Mail Bridge](https://proton.me/mail/bridge)
7. [WebKit, notifications sur iPhone](https://webkit.org/blog/13878/web-push-for-web-apps-on-ios-and-ipados/)
8. [Google, BIMI et certificats de marque](https://knowledge.workspace.google.com/admin/security/set-up-bimi)
9. [Google, questions sur la vérification](https://support.google.com/cloud/answer/13463817)
10. [MDN, rendre une PWA installable](https://developer.mozilla.org/en-US/docs/Web/Progressive_web_apps/Guides/Making_PWAs_installable)
11. [MDN, contextes sécurisés](https://developer.mozilla.org/en-US/docs/Web/Security/Secure_Contexts)
12. [Dioxus, applications de bureau](https://dioxuslabs.com/learn/0.7/guides/platforms/desktop)
