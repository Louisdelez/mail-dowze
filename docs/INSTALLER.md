# Installer Mail Dowze

Les installateurs sont fabriqués par GitHub sur un vrai Mac, un vrai Windows et un vrai Linux (fichier `.github/workflows/paquets.yml`).

| Système | Fichier | Remarque |
|---|---|---|
| macOS 11 et plus, puce Apple (M1, M2…) | `Mail-Dowze-<version>-mac-arm64.dmg` | glisser l'app dans Applications |
| macOS 11 et plus, processeur Intel | `Mail-Dowze-<version>-mac-x86_64.dmg` | glisser l'app dans Applications |
| Windows 10 et 11 | `Mail Dowze_<version>_x64-setup.exe` | installe pour l'utilisateur, sans droits d'administrateur |
| Ubuntu 22.04 et plus, Debian 12 et plus | `mail-dowze_<version>_amd64.deb` | `sudo apt install ./mail-dowze_*.deb` |

## Les paquets ne sont pas signés

Signer coûte de l'argent et demande des comptes au nom du projet :

- **macOS** : compte Apple Developer (99 USD par an), puis signature et « notarisation » par Apple. Sans elle, macOS refuse d'ouvrir l'app la première fois : clic droit sur l'app → **Ouvrir** → **Ouvrir**, ou Réglages Système → Confidentialité et sécurité → **Ouvrir quand même**.
- **Windows** : certificat de signature de code (environ 100 à 400 USD par an, ou Azure Trusted Signing). Sans lui, Windows SmartScreen affiche « Windows a protégé votre ordinateur » : **Informations complémentaires** → **Exécuter quand même**.
- **Linux** : rien à signer pour un `.deb` installé à la main.

Tant que ces comptes n'existent pas, il faut le dire clairement à qui installe l'app.

## Fabriquer les paquets

Sur la machine du système voulu :

```bash
scripts/paquets.sh
```

Les fichiers arrivent dans `target/paquets`. Sous Windows, depuis PowerShell, dans le dossier `apps/desktop` : `cargo packager --release -f nsis`. Sous Linux, installer d'abord les bibliothèques listées dans [DEVELOPPEMENT.md](DEVELOPPEMENT.md).

Sur GitHub : onglet **Actions** → **Paquets** → **Run workflow**. Les trois paquets sont joints à l'exécution.

## Publier une version

1. Changer `version` dans `Cargo.toml` (et rien d'autre).
2. Créer l'étiquette et l'envoyer :

   ```bash
   git tag v0.2.0
   ```

   ```bash
   git push origin v0.2.0
   ```

3. GitHub fabrique les paquets et prépare un **brouillon** de version. Le relire, puis le publier.
4. Les apps déjà installées voient la nouvelle version dans leurs réglages (elles interrogent `releases/latest` une fois par jour, si le réglage est allumé). Elles ne se mettent pas à jour toutes seules : la personne télécharge le nouveau paquet.

## Ce que fait l'app une fois installée

- Fermer la fenêtre laisse l'app recevoir en fond (réglable). Sur Windows et Linux, une icône dans la zone de notification la rouvre ou la quitte ; sur macOS, l'icône du Dock.
- **Démarrage automatique** : réglage éteint par défaut. Allumé, l'app démarre fenêtre cachée à l'ouverture de la session.
- Une seule app à la fois : la relancer montre la fenêtre déjà ouverte.
