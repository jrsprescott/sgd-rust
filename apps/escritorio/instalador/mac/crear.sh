#!/usr/bin/env bash
# Crea en dist/ «SGD Firma.app» y su .dmg, para Mac con Intel y con Apple Silicon. Se ejecuta en una Mac con Xcode y Rust.
# IDENTIDAD="Developer ID Application: …" la firma para repartirla; sin ella solo queda firmada para uso local.
set -euo pipefail
cd "$(dirname "$0")/../.."
PDFIUM=https://github.com/bblanchon/pdfium-binaries/releases/download/chromium%2F8230/pdfium-mac-univ.tgz
SUMA=e22a14f8bc8e4f735d1884f003d080da5bb61a1af7d23b6a899f9951a6a8dec0
export MACOSX_DEPLOYMENT_TARGET=11.0
version=$(sed -n 's/^version = "\(.*\)"/\1/p' ../../Cargo.toml | head -1)
salida=$(cd ../.. && pwd)/dist
obj=$(mktemp -d); trap 'rm -rf "$obj"' EXIT

curl -fsSL -o "$obj/pdfium.tgz" "$PDFIUM"
echo "$SUMA  $obj/pdfium.tgz" | shasum -a 256 -c -
mkdir "$obj/pdfium"; tar -xzf "$obj/pdfium.tgz" -C "$obj/pdfium"

export RUSTFLAGS="--remap-path-prefix=$HOME/.cargo=cargo --remap-path-prefix=$HOME/.rustup=rustup"
for destino in aarch64-apple-darwin x86_64-apple-darwin; do
    rustup target add "$destino"
    cargo build --release --locked -p sgd-escritorio --bin SGD --target "$destino"
done
compilado=$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')

app="$obj/imagen/SGD Firma.app"; dentro="$app/Contents"
mkdir -p "$dentro/MacOS" "$dentro/Frameworks" "$dentro/Resources"
lipo -create -output "$dentro/MacOS/SGD" "$compilado"/{aarch64,x86_64}-apple-darwin/release/SGD
cp "$obj/pdfium/lib/libpdfium.dylib" "$dentro/Frameworks/"
cp -R recursos/FirmaPe "$dentro/Resources/"
python3 instalador/licencias.py "$dentro/Resources/licencias.txt" aarch64-apple-darwin
sed "s/@VERSION@/$version/g" instalador/mac/Info.plist > "$dentro/Info.plist"
plutil -lint "$dentro/Info.plist"
mkdir "$obj/SGD.iconset"
for lado in 16 32 128 256 512; do
    sips -z $lado $lado recursos/icon.png --out "$obj/SGD.iconset/icon_${lado}x$lado.png" > /dev/null
    sips -z $((lado * 2)) $((lado * 2)) recursos/icon.png --out "$obj/SGD.iconset/icon_${lado}x$lado@2x.png" > /dev/null
done
iconutil -c icns -o "$dentro/Resources/SGD.icns" "$obj/SGD.iconset"

# De dentro afuera: la firma del programa cubre la de sus bibliotecas.
opciones=(--force --sign "${IDENTIDAD:--}")
[ -n "${IDENTIDAD:-}" ] && opciones+=(--options runtime --timestamp)
codesign "${opciones[@]}" "$dentro/Frameworks/libpdfium.dylib"
codesign "${opciones[@]}" --entitlements instalador/mac/permisos.plist "$app"
codesign --verify --deep --strict --verbose=2 "$app"

ln -s /Applications "$obj/imagen/Aplicaciones"
mkdir -p "$salida"
hdiutil create -quiet -ov -format UDZO -volname "SGD Firma" -srcfolder "$obj/imagen" "$salida/SGD-Firma-$version.dmg"
ls -la "$salida/SGD-Firma-$version.dmg"
