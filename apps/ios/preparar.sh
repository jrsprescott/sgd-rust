#!/usr/bin/env bash
# Compila el núcleo y crea el proyecto de Xcode. En una Mac con Xcode, Rust y XcodeGen. Uso: preparar.sh sim|iphone
set -euo pipefail
cd "$(dirname "$0")"
export IPHONEOS_DEPLOYMENT_TARGET=15.0
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' ../../Cargo.toml | head -1)
COMPILACION=${GITHUB_RUN_NUMBER:-1}
COMPILADO=$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')
export VERSION COMPILACION COMPILADO
if [ "$1" = sim ]; then
    rustup target add aarch64-apple-ios-sim
    cargo build --locked -p sgd-ios --features pruebas --target aarch64-apple-ios-sim
else
    rustup target add aarch64-apple-ios
    cargo build --locked --release -p sgd-ios --target aarch64-apple-ios
fi
xcodegen generate --quiet
if [ "$1" = sim ]; then
    # Solo para las pruebas: deja abrir el SGD simulado de esta máquina, sin cifrar.
    plutil -insert NSAppTransportSecurity -json '{"NSAllowsLocalNetworking":true}' Info.plist
fi
