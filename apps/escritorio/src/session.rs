//! Sesión de TramiteDoc: sin ventana, atiende lo que pide la web del SGD hasta que se cierra.

use std::ffi::OsString;
use std::path::Path;
use std::process::Command;

use sgd_core::{Computer, Error, Folder, GOVERNMENT, Host, Launch, SCHEME, Session, SignKind, SignRequest};

use crate::system;

/// Pide al programa que firme los documentos siguientes, cada uno como `tipo:ruta`.
pub const SIGN: &str = "--firmar";

/// Carpeta de TramiteDoc, dentro de la de documentos del usuario.
const FOLDER: &str = "TDOCUMENTOS";

/// Si el programa se abrió desde un enlace de la web.
pub fn is_link(text: &str) -> bool {
    text.split_once(':').is_some_and(|(scheme, _)| scheme.eq_ignore_ascii_case(SCHEME))
}

struct Desktop;

/// Solo se abren documentos: un programa descargado por la web no se ejecuta nunca.
fn is_document(path: &Path) -> bool {
    const KNOWN: [&str; 22] = [
        "pdf", "doc", "docx", "odt", "rtf", "txt", "xls", "xlsx", "ods", "csv", "ppt", "pptx", "odp", "jpg", "jpeg",
        "png", "gif", "bmp", "tif", "tiff", "zip", "rar",
    ];
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| KNOWN.iter().any(|k| k.eq_ignore_ascii_case(e)))
}

impl Host for Desktop {
    fn open(&self, path: &Path) -> Result<(), Error> {
        if !is_document(path) {
            return Err(Error::new("Ese tipo de archivo no se abre desde el SGD, por seguridad."));
        }
        system::open(path.as_os_str()).map_err(Error::new)
    }

    fn open_folder(&self, path: &Path) -> Result<(), Error> {
        system::open(path.as_os_str()).map_err(Error::new)
    }

    fn sign(&self, requests: Vec<SignRequest>) -> Result<(), Error> {
        // En otro proceso: la ventana de firma no detiene la sesión.
        let program = std::env::current_exe().map_err(|e| Error::new(format!("No se pudo abrir la firma: {e}")))?;
        let started = Command::new(program).arg(SIGN).args(requests.iter().map(argument)).spawn();
        started.map(drop).map_err(|e| Error::new(format!("No se pudo abrir la firma: {e}")))
    }
}

fn argument(request: &SignRequest) -> OsString {
    let mut text = OsString::from(request.kind.code());
    text.push(":");
    text.push(&request.path);
    text
}

/// Deshace [`argument`].
pub fn request(text: &str) -> Option<SignRequest> {
    let (kind, path) = text.split_once(':')?;
    Some(SignRequest { kind: SignKind::from_code(kind), path: path.into() })
}

/// Atiende el enlace hasta que la web cierra la sesión.
///
/// # Errors
///
/// Si el enlace no es de confianza, no se puede conectar o se corta la conexión.
pub fn run(link: &str) -> Result<(), Error> {
    let launch = Launch::parse(link, &[GOVERNMENT])?;
    let documents = system::documents().ok_or_else(|| Error::new("No se encontró la carpeta de documentos."))?;
    let (name, user) = system::identity();
    Session::new(launch, Folder::open(documents.join(FOLDER))?, Computer { name, user }, Desktop).run()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passes_requests_between_processes() {
        let path = "C:\\Año 2026\\R1.2$OFICIO$9-2026$La Esperanza$2026$10$22$1.pdf";
        for code in ["1", "2", "3", "4", "0"] {
            let original = SignRequest { path: path.into(), kind: SignKind::from_code(code) };
            assert_eq!(request(&argument(&original).to_string_lossy()), Some(original));
        }
    }

    #[test]
    fn never_runs_programs() {
        assert!(is_document(Path::new("a.PDF")) && is_document(Path::new("a.docx")));
        for bad in ["a.exe", "a.pdf.lnk", "a", "a.js", "a.app", "a.docm"] {
            assert!(!is_document(Path::new(bad)), "{bad}");
        }
        assert!(is_link("Tramitedoc:?accion=TraDoc") && !is_link("C:\\a.pdf"));
    }
}
