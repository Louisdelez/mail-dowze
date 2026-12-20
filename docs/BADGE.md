# Badge bleu des entreprises vérifiées

Le badge bleu dit : « ce mail vient vraiment de cette entreprise ». Il demande deux choses à la fois.

1. **Le domaine est dans la liste des entreprises vérifiées** (`crates/core/data/marques.json`), qui relie chaque entreprise à ses domaines officiels : par exemple `facebook.com` et `facebookmail.com` pour Facebook.
2. **Le mail prouve qu'il vient de ce domaine** : signature DKIM ou autorisation SPF alignée sur l'adresse affichée, contrôlées par l'app (`crates/trust`). Un mail qui imite l'adresse n'a pas cette preuve, donc pas de badge.

Sur un domaine où écrivent aussi les employés (`google.com`), seules les adresses de service (`no-reply@`, `security@`…) reçoivent le badge : un employé n'écrit pas au nom de la marque. Les domaines marqués `automated_only` n'envoient que des mails de l'entreprise.

## Une liste signée

La liste contient 116 entreprises et 165 domaines, vérifiés dans le DNS public le 20 décembre 2026. Elle est **signée avec une clé Ed25519** :

- la clé publique est dans l'app (`crates/core/data/marques.cle`) ;
- la signature est dans `crates/core/data/marques.sig` ;
- la clé privée n'est **pas** dans le projet. Elle est gardée par le propriétaire du projet, hors du dépôt (`~/.config/mail-dowze/cle-marques` sur sa machine).

Une liste modifiée, même d'un seul caractère, est refusée. Si la personne a laissé « Chercher les nouvelles versions et entreprises vérifiées » activé, l'app télécharge une fois par jour la liste publiée sur GitHub, vérifie sa signature et ne la garde que si son numéro (`version`) est plus grand que celui de la liste en place.

## Ajouter une entreprise

1. Ajouter l'entreprise et ses domaines dans `marques.json`, puis augmenter `version` et mettre à jour `verified_on`.
2. Vérifier chaque domaine : il doit appartenir à l'entreprise (page officielle, registre). Ne jamais ajouter un domaine de service d'envoi partagé (SendGrid, Mailchimp, Amazon SES…) : il enverrait aussi pour d'autres.
3. Signer :

```bash
cargo run -p maildowze-core --example signer-marques -- ~/.config/mail-dowze/cle-marques
```

4. Faire passer les essais, puis publier : les apps installées reçoivent la nouvelle liste dans la journée.

## Si la clé est perdue ou volée

Créer une nouvelle clé avec `--nouvelle-cle` : l'outil écrit la nouvelle clé publique dans `marques.cle`. Les apps déjà installées n'accepteront les listes signées avec la nouvelle clé qu'après une mise à jour de l'app elle-même.

## Et BIMI ?

Certaines grandes entreprises publient leur logo vérifié par un certificat (BIMI avec VMC). C'est une piste pour compléter la liste automatiquement, pas encore utilisée : la liste signée reste la source du badge.
