# Développer

## Préparer l'ordinateur

Il faut [Rust](https://rustup.rs) stable, puis selon le système :

- **Mac :** les outils de ligne de commande Xcode.
- **Windows :** les outils de compilation C++ de Visual Studio, [Strawberry Perl](https://strawberryperl.com) et [NASM](https://www.nasm.us).
- **Linux (Debian, Ubuntu) :**

```bash
sudo apt install build-essential perl libwebkit2gtk-4.1-dev libxdo-dev libayatana-appindicator3-dev librsvg2-dev
```

## Lancer l'app

```bash
cargo run -p maildowze-desktop
```

Sur Mac, `scripts/app-mac.sh` crée une vraie app, non signée. macOS redemande l'accès au trousseau après chaque nouvelle compilation, car la signature change.

En version de développement, ces variables séparent les essais de tes vraies données :

| Variable | Effet |
|---|---|
| `MAIL_DOWZE_DATA` | Dossier de données à part, avec sa propre entrée dans le trousseau |
| `MAIL_DOWZE_CONNECT` | Fichier de fausses boîtes à connecter au démarrage, sans utiliser le trousseau |
| `MAIL_DOWZE_EXTRA_CA` | Autorité de certification supplémentaire, pour un serveur de test |
| `MAIL_DOWZE_THEME` | `light` ou `dark` |

Elles n'existent pas dans la version `--release`.

## Tester

```bash
cargo test --workspace
```

```bash
cargo clippy --workspace --all-targets -- -D warnings
```

Les essais de synchronisation demandent Docker. Ce script lance un serveur Dovecot jetable, puis l'efface :

```bash
scripts/essai-serveur.sh
```

N'utilise jamais une vraie boîte mail ni un vrai mail dans un test.
