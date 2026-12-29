use std::io::Read;
use std::path::{Path, PathBuf};
use std::{fs, io, process};

use crate::Error;

/// Carpeta principal de documentos. Todo lo que pide la web se queda dentro.
#[derive(Debug, Clone)]
pub struct Folder {
    root: PathBuf,
    /// Donde va lo que no debe quedar a la vista, si es otro sitio.
    private: Option<PathBuf>,
}

impl Folder {
    /// Abre la carpeta, y la crea si no existe.
    ///
    /// # Errors
    ///
    /// Si no hay permiso para crearla.
    pub fn open(root: impl Into<PathBuf>) -> Result<Self, Error> {
        let root = root.into();
        fs::create_dir_all(root.join("TEMP"))
            .map_err(|e| Error::new(format!("No se pudo crear la carpeta de documentos: {e}")))?;
        Ok(Self { root, private: None })
    }

    /// Como [`Folder::open`], con lo que se baja solo para verlo en `private`.
    ///
    /// En Android la carpeta principal está en Descargas, a la vista de otras aplicaciones, y allí no se puede leer lo
    /// que guardó otra: la copia que entrega el usuario también va a `private`.
    ///
    /// # Errors
    ///
    /// Si no hay permiso para crear alguna de las dos.
    pub fn with_private(root: impl Into<PathBuf>, private: impl Into<PathBuf>) -> Result<Self, Error> {
        let (root, private) = (root.into(), private.into());
        fs::create_dir_all(&root)
            .and_then(|()| fs::create_dir_all(private.join("TEMP")))
            .map_err(|e| Error::new(format!("No se pudo crear la carpeta de documentos: {e}")))?;
        Ok(Self { root, private: Some(private) })
    }

    pub fn path(&self) -> &Path {
        &self.root
    }

    /// Ubicación de `2026|OFICIO.docx`. La web separa las carpetas con «|».
    ///
    /// # Errors
    ///
    /// Si el nombre no es válido o se sale de la carpeta.
    pub fn resolve(&self, name: &str) -> Result<PathBuf, Error> {
        let name = name.replace("%7C", "|").replace("%7c", "|");
        let mut path = PathBuf::new();
        for part in name.split(['|', '/', '\\']) {
            // Windows ignora los puntos y espacios del final: «.. » también sube de carpeta.
            let is_bad = part.trim_end_matches(['.', ' ']).is_empty()
                || part.chars().any(|c| c.is_control() || matches!(c, ':' | '*' | '?' | '"' | '<' | '>'));
            if is_bad {
                return Err(Error::new("El SGD envió un nombre de archivo que no es válido."));
            }
            path.push(part);
        }
        Ok(self.place(&path))
    }

    /// Dónde está, o debe guardarse, el documento `name`, relativo a la carpeta.
    fn place(&self, name: &Path) -> PathBuf {
        let public = self.root.join(name);
        let Some(private) = &self.private else { return public };
        let copy = private.join(name);
        if name.iter().next().is_some_and(|first| first.eq_ignore_ascii_case("TEMP")) {
            return copy;
        }
        match fs::File::open(&public) {
            Ok(_) => public,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                if copy.exists() {
                    copy
                } else {
                    public
                }
            }
            // Es de otra aplicación. Si es más nuevo que la copia, cargar la copia sería cargar una versión anterior.
            Err(_) => {
                let modified = |path: &Path| fs::metadata(path).and_then(|m| m.modified()).ok();
                if modified(&public) > modified(&copy) {
                    // Puede no existir: da igual.
                    let _ = fs::remove_file(&copy);
                }
                copy
            }
        }
    }

    /// Guarda en `target`, que está en esta carpeta, el documento `source` que entregó el usuario, y borra `source`.
    ///
    /// # Errors
    ///
    /// Si no es del tipo que dice el nombre de `target`, si `target` es de otro sitio o si no se puede escribir.
    pub fn receive(&self, source: &Path, target: &Path) -> Result<(), Error> {
        let result = check_kind(source, target).and_then(|()| self.copy(source, target));
        // Es una copia de paso; si no se pudo borrar, el sistema limpia esa carpeta.
        let _ = fs::remove_file(source);
        result
    }

    fn copy(&self, source: &Path, target: &Path) -> Result<(), Error> {
        let roots = [Some(&self.root), self.private.as_ref()];
        let name = roots.into_iter().flatten().find_map(|root| target.strip_prefix(root).ok());
        let name = name.ok_or_else(|| Error::new("Ese documento no es del SGD."))?;
        self.write(&self.place(name), |file| {
            let mut source = fs::File::open(source).map_err(|e| Error::new(format!("No se pudo leer: {e}")))?;
            io::copy(&mut source, file)
                .and_then(|_| file.sync_all())
                .map_err(|e| Error::new(format!("No se pudo guardar el documento: {e}")))
        })
    }

    /// Escribe el archivo completo o no deja nada: primero en uno temporal de la misma carpeta.
    pub(crate) fn write(
        &self,
        path: &Path,
        fill: impl FnOnce(&mut fs::File) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let failed = |e: io::Error| Error::new(format!("No se pudo guardar «{}»: {e}", file_name(path)));
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(failed)?;
        }
        let partial = path.with_file_name(format!("{}.{}.tmp", file_name(path), process::id()));
        let written = fs::File::create(&partial).map_err(failed).and_then(|mut file| fill(&mut file));
        let result = written.and_then(|()| fs::rename(&partial, path).map_err(failed));
        if result.is_err() {
            // Lo que importa es el primer error; el temporal puede no existir.
            let _ = fs::remove_file(&partial);
        }
        result
    }
}

/// Comprueba que `source` sea un PDF o un documento de Word, según el nombre de `target`.
fn check_kind(source: &Path, target: &Path) -> Result<(), Error> {
    let mut head = Vec::new();
    fs::File::open(source)
        .and_then(|f| f.take(1024).read_to_end(&mut head))
        .map_err(|e| Error::new(format!("No se pudo leer el documento: {e}")))?;
    let is_pdf = target.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
    if is_pdf && !head.windows(5).any(|w| w == b"%PDF-") {
        return Err(Error::new("Ese archivo no es un PDF. En Word usa «Guardar como» o «Exportar» y elige PDF."));
    }
    if !is_pdf && !head.starts_with(b"PK") {
        return Err(Error::new("Ese archivo no es un documento de Word."));
    }
    Ok(())
}

/// Nombre del archivo, para los mensajes.
pub(crate) fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_inside() {
        let folder = Folder { root: "docs".into(), private: None };
        assert_eq!(folder.resolve("2026|A B.docx").expect("válido"), Path::new("docs").join("2026").join("A B.docx"));
        assert_eq!(folder.resolve("TEMP%7CX$N[NF].pdf").expect("válido"), Path::new("docs/TEMP").join("X$N[NF].pdf"));
        for bad in ["", "..|x", "a|..|..|x", "/etc/x", "C:|x", "a|.. |x", "a||b", "x\n.pdf", "../x", "a\\..\\x"] {
            assert!(folder.resolve(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn keeps_what_is_only_read_out_of_sight() {
        let base = std::env::temp_dir().join(format!("sgd-privada-{}", process::id()));
        let (root, private) = (base.join("publica"), base.join("privada"));
        let folder = Folder::with_private(&root, &private).expect("se crean");
        assert_eq!(folder.resolve("temp|X.pdf").expect("válido"), private.join("temp").join("X.pdf"));
        let target = root.join("2026").join("A.pdf");
        assert_eq!(folder.resolve("2026|A.pdf").expect("válido"), target);

        // Lo que ya estaba en la carpeta privada, de la versión anterior, se sigue encontrando.
        let copy = private.join("2026").join("A.pdf");
        fs::create_dir_all(private.join("2026")).expect("se crea");
        fs::write(&copy, "antes").expect("se escribe");
        assert_eq!(folder.resolve("2026|A.pdf").expect("válido"), copy);
        fs::remove_file(&copy).expect("se borra");

        let source = base.join("recibido");
        let docx = target.with_extension("docx");
        let other = base.join("otro.pdf");
        for (data, target, is_ok) in [
            ("%PDF-1.7", &target, true),
            ("PK\x03\x04", &docx, true),
            ("PK\x03\x04", &target, false),
            ("", &target, false),
            ("%PDF-1.7", &other, false),
        ] {
            fs::write(&source, data).expect("se escribe");
            assert_eq!(folder.receive(&source, target).is_ok(), is_ok, "{data:?} en {target:?}");
            assert!(!source.exists(), "no quedan restos");
        }
        assert_eq!(fs::read(&target).expect("sigue"), b"%PDF-1.7", "lo rechazado no reemplaza");
        fs::remove_dir_all(&base).expect("se limpia");
    }
}
