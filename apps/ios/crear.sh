#!/usr/bin/env bash
# Crea en dist/ la aplicación de iPhone sin firmar (.ipa). Cada quien la firma al instalarla, con Sideloadly o AltStore.
set -euo pipefail
cd "$(dirname "$0")"
./preparar.sh iphone
version=$(sed -n 's/^version = "\(.*\)"/\1/p' ../../Cargo.toml | head -1)
obj=$(mktemp -d); trap 'rm -rf "$obj"' EXIT
xcodebuild -quiet -project SGD.xcodeproj -scheme SGD -configuration Release -sdk iphoneos \
    -destination 'generic/platform=iOS' -derivedDataPath "$obj/x" CODE_SIGNING_ALLOWED=NO build
mkdir -p "$obj/Payload" ../../dist
cp -R "$obj/x/Build/Products/Release-iphoneos/SGD.app" "$obj/Payload/"
# La versión entregada no puede aceptar servidores sin cifrar ni el SGD simulado.
if /usr/libexec/PlistBuddy -c 'Print :NSAppTransportSecurity' "$obj/Payload/SGD.app/Info.plist" 2>/dev/null; then exit 1; fi
if grep -aq SGD_PRUEBA "$obj/Payload/SGD.app/SGD"; then echo "Lleva partes de prueba"; exit 1; fi
salida=$(cd ../../dist && pwd)/SGD-Movil-$version.ipa
rm -f "$salida"; (cd "$obj" && zip -qry "$salida" Payload)
ls -la "$salida"
