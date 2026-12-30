//! Motor de firma: configuración, firma, firma en bloque y verificación de PDF.

//!
//! Los certificados, la firma criptográfica, las tarjetas y la red dependen del sistema: en Windows los atiende
//! Windows; en los demás, el motor de `portatil`. La característica `portatil` usa ese motor también en Windows, para
//! probarlo.

pub mod batch;
#[cfg(not(portatil))]
#[path = "windows/binding.rs"]
pub mod binding;
pub mod clock;
pub mod config;
pub mod der;
pub mod dnie;
pub mod kinds;
mod objects;
pub mod orders;
pub mod pdfium;
pub mod places;
pub mod sign;
pub mod stamp;
pub mod tsa;
pub mod verify;

#[cfg_attr(portatil, path = "portatil/card.rs")]
#[cfg_attr(not(portatil), path = "windows/card.rs")]
pub mod card;
#[cfg_attr(portatil, path = "portatil/cert.rs")]
#[cfg_attr(not(portatil), path = "windows/cert.rs")]
pub mod cert;
#[cfg_attr(portatil, path = "portatil/cms.rs")]
#[cfg_attr(not(portatil), path = "windows/cms.rs")]
pub mod cms;
#[cfg_attr(portatil, path = "portatil/http.rs")]
#[cfg_attr(not(portatil), path = "windows/http.rs")]
pub mod http;
#[cfg(target_os = "macos")]
#[path = "portatil/keychain.rs"]
mod keychain;
#[cfg(portatil)]
#[path = "portatil/token.rs"]
mod token;

/// Cómo se nombra este equipo en los mensajes.
pub const COMPUTER: &str = if cfg!(target_os = "macos") { "esta Mac" } else { "esta PC" };

/// Texto terminado en NUL para las funciones de Windows.
pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Escribe un archivo completo o no deja nada: primero en uno temporal de la misma carpeta.
///
/// # Errors
///
/// Si no hay permiso o espacio en el disco.
pub fn write_file(path: &std::path::Path, data: &[u8]) -> Result<(), String> {
    let mut name = path.file_name().ok_or("La ruta no es válida.")?.to_owned();
    name.push(format!(".{}.tmp", std::process::id()));
    let partial = path.with_file_name(name);
    std::fs::write(&partial, data).and_then(|()| std::fs::rename(&partial, path)).map_err(|e| {
        // Lo que importa es el primer error; el temporal puede no existir.
        let _ = std::fs::remove_file(&partial);
        format!("No se pudo guardar «{}»: {e}", path.display())
    })
}
