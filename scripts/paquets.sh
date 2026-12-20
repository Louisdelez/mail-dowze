#!/bin/sh
# Fabrique les paquets d'installation du système où il tourne, dans target/paquets.
#   macOS   : Mail Dowze.app et Mail-Dowze-<version>-mac-<arch>.dmg
#   Linux   : .deb
#   Windows : installateur .exe (NSIS). Depuis PowerShell plutôt : dans apps/desktop,
#             `cargo packager --release -f nsis` (le Perl de Git Bash ne compile pas OpenSSL).
# Les paquets ne sont pas signés : voir docs/INSTALLER.md.
set -eu
cd "$(dirname "$0")/.."
command -v cargo-packager >/dev/null || cargo install cargo-packager --locked
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
out=target/paquets
rm -rf "$out"
case "$(uname -s)" in
    Darwin)
        (cd apps/desktop && cargo packager --release -f app)
        arch=$(uname -m)
        staging=$(mktemp -d)
        cp -R "$out/Mail Dowze.app" "$staging/"
        ln -s /Applications "$staging/Applications"
        hdiutil create -quiet -volname "Mail Dowze" -srcfolder "$staging" -ov -format UDZO \
            "$out/Mail-Dowze-$version-mac-$arch.dmg"
        rm -rf "$staging"
        ;;
    Linux) (cd apps/desktop && cargo packager --release -f deb) ;;
    MINGW* | MSYS* | CYGWIN*) (cd apps/desktop && cargo packager --release -f nsis) ;;
    *) echo "Système inconnu : $(uname -s)" >&2; exit 1 ;;
esac
find "$out" -maxdepth 1 -type f \( -name '*.dmg' -o -name '*.deb' -o -name '*.exe' \) -print
