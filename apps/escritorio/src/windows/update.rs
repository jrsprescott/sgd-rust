//! Versiones nuevas del programa, publicadas en GitHub.
//!
//! El aviso de cada versión va firmado con una llave que no está en el repositorio, y lleva la huella del instalador:
//! ni quien controle la red ni quien entre en la cuenta de GitHub puede hacer instalar otra cosa.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use motor::{http, places, write_file};
use ring::digest::{SHA256, digest};
use ring::signature::{ED25519, UnparsedPublicKey};

use crate::link;

const RELEASES: &str = "https://github.com/jrsprescott/sgd-rust/releases";
/// Aviso de la última versión, junto a su instalador.
const NOTICE: &str = "actualizacion.txt";
/// Mitad pública de `llaves/actualizacion.pk8`.
const KEY: &[u8; 32] = include_bytes!("../../recursos/actualizacion.pub");
const MAX_NOTICE: usize = 4 << 10;
const MAX_INSTALLER: usize = 200 << 20;

/// Una versión posterior a esta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Update {
    pub version: String,
    /// Huella SHA-256 del instalador, en hexadecimal.
    hash: String,
}

/// Pregunta si hay una versión posterior.
///
/// # Errors
///
/// Si no hay conexión, el aviso no lleva la firma correcta o es una copia portátil, que no se actualiza sola.
pub fn check() -> Result<Option<Update>, String> {
    if !link::is_installed() {
        return Err("Solo se actualiza el programa instalado.".into());
    }
    let update = latest()?;
    Ok((number(&update.version) > number(env!("CARGO_PKG_VERSION"))).then_some(update))
}

/// La última versión publicada, sea o no posterior a esta.
fn latest() -> Result<Update, String> {
    read(&http::request(&format!("{RELEASES}/latest/download/{NOTICE}"), "", None, MAX_NOTICE)?, KEY)
}

/// Descarga el instalador, comprueba que es el anunciado y lo abre. Windows pide permiso de administrador.
///
/// # Errors
///
/// Si no se pudo descargar, no es el anunciado o no se pudo abrir.
pub fn install(update: &Update) -> Result<(), String> {
    let folder = places::own().ok_or("Windows no indica dónde guardar la actualización.")?.join("actualizacion");
    let file = download(update, &folder)?;
    let started = Command::new("msiexec.exe").arg("/i").arg(&file).arg("/passive").spawn();
    started.map(drop).map_err(|e| format!("No se pudo abrir el instalador: {e}"))
}

fn download(update: &Update, folder: &Path) -> Result<PathBuf, String> {
    let version = &update.version;
    let name = format!("SGD-Firma-{version}-x64.msi");
    let data = http::request(&format!("{RELEASES}/download/v{version}/{name}"), "", None, MAX_INSTALLER)?;
    save(&data, update, folder, &name)
}

/// Guarda el instalador si es el anunciado. Los de versiones anteriores se borran.
fn save(data: &[u8], update: &Update, folder: &Path, name: &str) -> Result<PathBuf, String> {
    if hex(digest(&SHA256, data).as_ref()) != update.hash {
        return Err("El instalador descargado no es el original. No se instaló.".into());
    }
    // Puede no existir todavía.
    let _ = fs::remove_dir_all(folder);
    fs::create_dir_all(folder).map_err(|e| format!("No se pudo crear «{}»: {e}", folder.display()))?;
    let file = folder.join(name);
    write_file(&file, data)?;
    Ok(file)
}

/// Lee un aviso: la firma en la primera línea y, después, lo firmado: la versión y la huella, una por línea.
fn read(data: &[u8], key: &[u8]) -> Result<Update, String> {
    let bad = || "El aviso de la versión nueva no es auténtico.".to_owned();
    let end = data.iter().position(|&b| b == b'\n').ok_or_else(bad)?;
    let (signature, signed) = (&data[..end], &data[end + 1..]);
    let signature = std::str::from_utf8(signature).ok().and_then(unhex).ok_or_else(bad)?;
    UnparsedPublicKey::new(&ED25519, key).verify(signed, &signature).map_err(|_| bad())?;
    let mut lines = std::str::from_utf8(signed).map_err(|_| bad())?.lines();
    let (Some(version), Some(hash)) = (lines.next(), lines.next()) else { return Err(bad()) };
    // Va en una dirección y en un nombre de archivo.
    number(version).ok_or_else(bad)?;
    Ok(Update { version: version.into(), hash: hash.into() })
}

/// Las tres partes de una versión, para compararlas.
fn number(version: &str) -> Option<[u32; 3]> {
    let is_plain = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
    let parts: Option<Vec<u32>> = version.split('.').map(|p| p.parse().ok().filter(|_| is_plain(p))).collect();
    parts?.try_into().ok()
}

fn hex(data: &[u8]) -> String {
    data.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    let text = text.trim();
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok()).collect()
}

#[cfg(test)]
mod tests {
    use ring::signature::{Ed25519KeyPair, KeyPair as _};

    use super::*;

    fn signed(key: &Ed25519KeyPair, text: &str) -> Vec<u8> {
        format!("{}\n{text}", hex(key.sign(text.as_bytes()).as_ref())).into_bytes()
    }

    #[test]
    fn accepts_only_signed_notices() {
        let key = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).expect("semilla de 32 bytes");
        let public = key.public_key().as_ref();
        let good = signed(&key, "0.2.0\nabcd\n");
        assert_eq!(read(&good, public), Ok(Update { version: "0.2.0".into(), hash: "abcd".into() }));
        assert!(read(&good, KEY).is_err(), "otra llave");
        let changed = String::from_utf8(good.clone()).expect("texto").replace("0.2.0", "9.2.0");
        assert!(read(changed.as_bytes(), public).is_err(), "cambiado después de firmar");
        for bad in ["", "\n", "zz\n0.2.0\nabcd", "0.2.0\nabcd"] {
            assert!(read(bad.as_bytes(), public).is_err(), "{bad:?}");
        }
        for version in ["../0.2", "0.2", "0.2.0-x", "+1.2.0", ""] {
            assert!(read(&signed(&key, &format!("{version}\nabcd\n")), public).is_err(), "{version}");
        }
    }

    /// Descarga de verdad lo publicado, sin instalarlo. Para después de publicar una versión.
    #[test]
    #[ignore = "necesita Internet y una versión publicada"]
    fn downloads_the_published_version() {
        let folder = std::env::temp_dir().join(format!("sgd-publicada-{}", std::process::id()));
        let update = latest().expect("el aviso publicado lleva la firma correcta");
        let file = download(&update, &folder).expect("el instalador es el anunciado");
        let size = fs::metadata(&file).map(|m| m.len());
        fs::remove_dir_all(&folder).expect("se borra");
        println!("versión {}: {size:?} bytes", update.version);
        assert!(size.is_ok_and(|s| s > 1 << 20));
    }

    #[test]
    fn compares_versions_as_numbers() {
        assert!(number("0.1.10") > number("0.1.9"));
        assert!(number("1.0.0") > number("0.9.9"));
        assert!(number(env!("CARGO_PKG_VERSION")).is_some());
    }

    #[test]
    fn keeps_only_the_announced_installer() {
        let folder = std::env::temp_dir().join(format!("sgd-actualizacion-{}", std::process::id()));
        let update = Update { version: "0.2.0".into(), hash: hex(digest(&SHA256, b"instalador").as_ref()) };
        assert!(save(b"otro", &update, &folder, "a.msi").is_err());
        assert!(!folder.exists(), "no queda nada en el disco");
        let file = save(b"instalador", &update, &folder, "a.msi").expect("es el anunciado");
        let data = fs::read(&file);
        fs::remove_dir_all(&folder).expect("se borra");
        assert_eq!(data.ok().as_deref(), Some(b"instalador".as_slice()));
    }
}
