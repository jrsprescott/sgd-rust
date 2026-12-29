//! Lo que se le pide al sistema: abrir algo con su programa y saber dónde están los documentos.

use std::ffi::OsStr;
use std::path::PathBuf;

/// Abre un documento, una carpeta o una dirección con el programa que corresponda.
///
/// # Errors
///
/// Si no hay ninguno.
pub fn open(target: &OsStr) -> Result<(), String> {
    let failed = || format!("No hay un programa para abrir «{}».", target.display());
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        /// Hasta este valor es un código de error.
        const LAST_ERROR: isize = 32;
        let target: Vec<u16> = target.encode_wide().chain([0]).collect();
        let null = std::ptr::null();
        // SAFETY: la ruta termina en NUL y vive durante la llamada; lo demás es opcional.
        let result = unsafe { ShellExecuteW(std::ptr::null_mut(), null, target.as_ptr(), null, null, SW_SHOWNORMAL) };
        if result as isize > LAST_ERROR { Ok(()) } else { Err(failed()) }
    }
    #[cfg(not(windows))]
    {
        let status = std::process::Command::new("/usr/bin/open").arg(target).status();
        if status.is_ok_and(|s| s.success()) { Ok(()) } else { Err(failed()) }
    }
}

/// Carpeta de documentos del usuario.
pub fn documents() -> Option<PathBuf> {
    // Para no mezclar las pruebas con los documentos de verdad.
    #[cfg(feature = "pruebas")]
    if let Some(folder) = std::env::var_os("SGD_DOCUMENTOS") {
        return Some(folder.into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt;
        use windows_sys::Win32::System::Com::CoTaskMemFree;
        use windows_sys::Win32::UI::Shell::{FOLDERID_Documents, SHGetKnownFolderPath};
        let mut text = std::ptr::null_mut();
        // SAFETY: `text` recibe una cadena terminada en NUL, que se libera después de copiarla.
        unsafe {
            let code = SHGetKnownFolderPath(&FOLDERID_Documents, 0, std::ptr::null_mut(), &mut text);
            let path = (code == 0 && !text.is_null()).then(|| {
                let length = (0..).take_while(|&i| *text.add(i) != 0).count();
                PathBuf::from(std::ffi::OsString::from_wide(std::slice::from_raw_parts(text, length)))
            });
            CoTaskMemFree(text.cast());
            path
        }
    }
    #[cfg(not(windows))]
    Some(PathBuf::from(std::env::var_os("HOME")?).join("Documents"))
}

/// Nombre de este equipo y del usuario, como los registra el SGD.
pub fn identity() -> (String, String) {
    let variable = |name: &str| std::env::var(name).unwrap_or_default();
    if cfg!(windows) {
        return (variable("COMPUTERNAME"), variable("USERNAME"));
    }
    let output = std::process::Command::new("/bin/hostname").arg("-s").output();
    let name = output.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned()).unwrap_or_default();
    (name, variable("USER"))
}
