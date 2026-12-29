#!/usr/bin/env bash
# Crea en dist/ la carpeta portátil y el MSI de Windows. Uso: [WIX=<carpeta de WiX 3.14>] instalador/crear.sh
set -euo pipefail
cd "$(dirname "$0")/.."
export PYTHONUTF8=1
wix=${WIX:-$LOCALAPPDATA/Programs/WiX}
[ -d "$wix/bin" ] && wix=$wix/bin
version=$(sed -n 's/^version = "\(.*\)"/\1/p' ../../Cargo.toml | head -1)
salida=$(cd ../.. && pwd)/dist
# Sin las rutas de quien compila; al definir RUSTFLAGS hay que repetir lo de .cargo/config.toml.
casa=$(cygpath -w "$HOME")
export RUSTFLAGS="-C target-feature=+crt-static --remap-path-prefix=$casa\\.cargo=cargo --remap-path-prefix=$casa\\.rustup=rustup"
cargo build --release --locked -p sgd-escritorio --bin SGD
compilado=$(cargo metadata --format-version 1 --no-deps | python -c 'import json,sys; print(json.load(sys.stdin)["target_directory"].replace("\\", "/"))')
portatil=$salida/SGD-Firma-$version
rm -rf "$portatil"; mkdir -p "$portatil"
cp "$compilado/release/SGD.exe" vendor/pdfium.dll "$portatil/"
cp -r recursos/FirmaPe "$portatil/"
if grep -aqF "$casa" "$portatil"/*.{exe,dll}; then echo "Hay rutas personales en la entrega"; exit 1; fi
# La versión entregada no puede aceptar servidores sin cifrar ni certificados de prueba.
if grep -aqE "SGD_DOCUMENTOS|FIRMAPERU_PFX" "$portatil/SGD.exe"; then echo "Lleva partes de prueba"; exit 1; fi
# Nada de lo que se entrega puede depender de algo que falte en una PC recién instalada.
python instalador/dependencias.py "$portatil"
python instalador/licencias.py "$portatil/licencias.txt" x86_64-pc-windows-msvc
obj=$(mktemp -d); trap 'rm -rf "$obj"' EXIT
w=$(cygpath -w "$obj"); raiz=$(cygpath -w "$PWD")
python instalador/archivos.py "$portatil" "$w\\archivos.wxs"
"$wix/candle.exe" -nologo -arch x64 "-dVersion=$version" "-dRaiz=$raiz" "-dDist=$(cygpath -w "$portatil")" \
    -out "$w\\" instalador/sgd.wxs "$w\\archivos.wxs"
"$wix/light.exe" -nologo -ext WixUIExtension -cultures:es-es -spdb \
    -out "$(cygpath -w "$salida")\\SGD-Firma-$version-x64.msi" "$w\\sgd.wixobj" "$w\\archivos.wixobj"
ls -la "$portatil" "$salida/SGD-Firma-$version-x64.msi"
