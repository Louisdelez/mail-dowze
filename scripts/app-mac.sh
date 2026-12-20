#!/bin/sh
# Compile l'app et l'assemble en « Mail Dowze.app » (non signée, pour les essais sur ce Mac).
# Usage : scripts/app-mac.sh [--release] [--essai]
# --essai : une seconde app, à ouvrir à côté de la vraie.
set -eu
cd "$(dirname "$0")/.."
profile=debug; name="Mail Dowze"; id=ch.dowze.mail; flag=
for option in "$@"; do
    case "$option" in
        --release) profile=release; flag=--release ;;
        --essai) name="Mail Dowze Essai"; id=ch.dowze.mail.essai ;;
        *) echo "Option inconnue : $option" >&2; exit 1 ;;
    esac
done
cargo build -p maildowze-desktop $flag
app="target/$profile/$name.app"
mkdir -p "$app/Contents/MacOS"
# Remplacé d'un coup : une app déjà ouverte continue avec son ancienne version.
cp "target/$profile/mail-dowze" "$app/Contents/MacOS/mail-dowze.new"
mv -f "$app/Contents/MacOS/mail-dowze.new" "$app/Contents/MacOS/mail-dowze"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>$name</string>
<key>CFBundleDisplayName</key><string>$name</string>
<key>CFBundleIdentifier</key><string>$id</string>
<key>CFBundleExecutable</key><string>mail-dowze</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>0.1.0</string>
<key>CFBundleVersion</key><string>1</string>
<key>CFBundleDevelopmentRegion</key><string>fr</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSMicrophoneUsageDescription</key><string>Pour enregistrer tes messages vocaux.</string>
<key>NSLocalNetworkUsageDescription</key><string>Pour que ton téléphone ouvre Mail Dowze par cet ordinateur.</string>
</dict></plist>
PLIST
echo "$app"
