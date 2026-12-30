//! El enlace `Tramitedoc:` de Windows: qué programa abre la web del SGD.

use std::path::{Path, PathBuf};
use std::ptr;

use motor::wide;
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, REG_SZ, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ,
    RegGetValueW, RegSetKeyValueW,
};

const COMMAND: &str = "Tramitedoc\\shell\\open\\command";
/// Lo que registra cada usuario va por delante de lo que registra un instalador, y no necesita permisos.
const OWN: &str = "Software\\Classes\\Tramitedoc";

/// Un texto del registro. El nombre vacío es el valor predeterminado.
fn read(root: HKEY, key: &str, name: &str) -> Option<String> {
    let mut text = [0_u16; 2048];
    let mut size = size_of_val(&text) as u32;
    let flags = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ;
    // SAFETY: cadenas terminadas en NUL, vivas durante la llamada, y un destino con su tamaño en bytes.
    let code = unsafe {
        let (key, name) = (wide(key), wide(name));
        RegGetValueW(root, key.as_ptr(), name.as_ptr(), flags, ptr::null_mut(), text.as_mut_ptr().cast(), &mut size)
    };
    let end = text.iter().position(|&c| c == 0)?;
    (code == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&text[..end]))
}

fn write(key: &str, name: &str, text: &str) -> Result<(), String> {
    let (key, name, text) = (wide(key), wide(name), wide(text));
    let size = size_of_val(text.as_slice()) as u32;
    // SAFETY: cadenas terminadas en NUL, vivas durante la llamada; el tamaño va en bytes.
    let code =
        unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_SZ, text.as_ptr().cast(), size) };
    if code == ERROR_SUCCESS { Ok(()) } else { Err(format!("Windows no dejó cambiar el registro (código {code}).")) }
}

/// El programa de una orden como `"C:\...\SGD.exe" "%1"`.
fn program(command: &str) -> PathBuf {
    let command = command.trim();
    let path = match command.strip_prefix('"') {
        Some(rest) => rest.split('"').next().unwrap_or_default(),
        None => command.split(" \"%1").next().unwrap_or_default().trim_end_matches(" %1"),
    };
    PathBuf::from(path)
}

fn same(a: &Path, b: &Path) -> bool {
    a.as_os_str().eq_ignore_ascii_case(b.as_os_str())
}

/// Si este programa es el que instaló el MSI. Una copia portátil no toca el enlace.
pub fn is_installed() -> bool {
    let folder = read(HKEY_LOCAL_MACHINE, "SOFTWARE\\SGD Firma", "Carpeta");
    let own = std::env::current_exe().ok();
    folder.zip(own).is_some_and(|(folder, exe)| {
        exe.parent().is_some_and(|parent| same(parent, Path::new(folder.trim_end_matches('\\'))))
    })
}

/// Quién atiende el enlace ahora.
pub fn target() -> Option<PathBuf> {
    read(HKEY_CLASSES_ROOT, COMMAND, "").map(|c| program(&c))
}

/// Si lo atiende este programa.
pub fn is_own() -> bool {
    target().zip(std::env::current_exe().ok()).is_some_and(|(target, exe)| same(&target, &exe))
}

/// Hace que lo atienda este programa, para este usuario.
///
/// # Errors
///
/// Si no es el programa instalado o Windows no deja escribir.
pub fn claim() -> Result<(), String> {
    if !is_installed() {
        return Err("Esta copia no está instalada: el enlace lo pone el instalador.".into());
    }
    let exe = std::env::current_exe().map_err(|e| format!("No se encontró el programa: {e}"))?;
    register(OWN, &exe)
}

fn register(key: &str, exe: &Path) -> Result<(), String> {
    write(key, "", "URL:TramiteDoc")?;
    write(key, "URL Protocol", "")?;
    write(&format!("{key}\\shell\\open\\command"), "", &format!("\"{}\" \"%1\"", exe.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_program_of_a_command() {
        let original = Path::new("C:\\Tramitedoc\\Tramitedoc.exe");
        for command in [
            "\"C:\\Tramitedoc\\Tramitedoc.exe\" \"%1\"",
            "C:\\Tramitedoc\\Tramitedoc.exe \"%1\"",
            "C:\\Tramitedoc\\Tramitedoc.exe %1",
            "C:\\Tramitedoc\\Tramitedoc.exe",
        ] {
            assert_eq!(program(command), original, "{command}");
        }
        assert!(same(Path::new("c:\\TRAMITEDOC\\tramitedoc.exe"), original));
    }

    #[test]
    fn registers_a_link() {
        use windows_sys::Win32::System::Registry::RegDeleteTreeW;
        // Una clave de prueba: la de verdad no se toca.
        let key = format!("Software\\SGD Firma Pruebas {}", std::process::id());
        let exe = Path::new("C:\\Program Files\\SGD Firma\\SGD.exe");
        let result = register(&key, exe);
        let command = read(HKEY_CURRENT_USER, &format!("{key}\\shell\\open\\command"), "");
        let protocol = read(HKEY_CURRENT_USER, &key, "URL Protocol");
        // SAFETY: nombre terminado en NUL, vivo durante la llamada; la clave la creó esta prueba.
        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(&key).as_ptr()) };
        assert_eq!(result, Ok(()));
        assert_eq!(program(&command.expect("se escribió")), exe);
        assert_eq!(protocol.as_deref(), Some(""));
        assert!(!is_installed(), "una prueba nunca es el programa instalado");
        assert!(claim().is_err());
    }
}
