#!/usr/bin/env bash
# Crea dist/SGD-Movil-<versión>.apk. Necesita el NDK, cargo-ndk y la llave de llaves/ (guarda una copia: sin ella no se
# puede actualizar la aplicación ya instalada).
set -euo pipefail
cd "$(dirname "$0")/../.."
: "${ANDROID_HOME:?indica la carpeta del SDK de Android}"
export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-$(ls -d "$ANDROID_HOME"/ndk/* | sort -V | tail -1)}"
export SGD_KEYSTORE="${SGD_KEYSTORE:-$PWD/llaves/sgd-android.jks}"
command -v cygpath > /dev/null && SGD_KEYSTORE="$(cygpath -m "$SGD_KEYSTORE")"
SGD_KEYSTORE_CLAVE="$(cat llaves/clave.txt)"; export SGD_KEYSTORE_CLAVE
rm -rf apps/android/app/src/release/jniLibs
cargo ndk -t arm64-v8a -t armeabi-v7a -P 26 -o apps/android/app/src/release/jniLibs build --release -p sgd-android
version="$(sed -n "s/.*versionName '\(.*\)'/\1/p" apps/android/app/build.gradle)"
gradle="$(command -v gradle || ls -d ~/.gradle/wrapper/dists/gradle-*/*/gradle-*/bin/gradle | sort -V | tail -1)"
"$gradle" -q -p apps/android :app:assembleRelease
mkdir -p dist
cp apps/android/app/build/outputs/apk/release/app-release.apk "dist/SGD-Movil-$version.apk"
echo "dist/SGD-Movil-$version.apk"
