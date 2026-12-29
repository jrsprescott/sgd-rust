//! Dónde están los archivos que acompañan al programa y los de cada usuario.

use std::env;
use std::path::{Path, PathBuf};

/// Carpeta de este usuario, dentro de la de datos de sus programas.
const OWN: &str = "SGD";

fn program() -> PathBuf {
    env::current_exe().ok().and_then(|p| p.parent().map(Path::to_owned)).unwrap_or_default()
}

/// Recursos que vienen con el programa.
pub fn resources() -> PathBuf {
    // En una Mac el ejecutable está en `SGD.app/Contents/MacOS`.
    if cfg!(target_os = "macos") { program().join("../Resources") } else { program() }
}

/// Biblioteca que dibuja los PDF.
pub fn pdfium() -> PathBuf {
    if cfg!(target_os = "macos") {
        program().join("../Frameworks/libpdfium.dylib")
    } else if cfg!(windows) {
        program().join("pdfium.dll")
    } else {
        program().join("libpdfium.so")
    }
}

/// Datos propios de este usuario. Nada si el sistema no dice dónde van.
pub fn own() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        PathBuf::from(env::var_os("LOCALAPPDATA")?)
    } else {
        PathBuf::from(env::var_os("HOME")?).join("Library/Application Support")
    };
    Some(base.join(OWN))
}
