//! Firma en bloque: un documento con error no detiene a los demás, y solo se da por firmado lo que se comprobó.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::cert::{Certificate, Revocation, Validity};
use crate::orders::Order;
use crate::sign::{self, Job, SignError};
use crate::write_file;

/// Resultado de un documento.
#[derive(Debug, Clone)]
pub struct Outcome {
    pub input: PathBuf,
    /// Archivo firmado, o por qué no se firmó.
    pub result: Result<PathBuf, String>,
}

#[derive(Debug, Clone, Default)]
pub struct Summary {
    pub outcomes: Vec<Outcome>,
    pub elapsed: Duration,
    /// Por qué se detuvo antes de terminar.
    pub stopped: Option<String>,
}

impl Summary {
    pub fn signed(&self) -> usize {
        self.outcomes.iter().filter(|o| o.result.is_ok()).count()
    }
}

/// Comprueba que un certificado sirva para firmar. Consulta la revocación por Internet, una vez para todo el lote.
///
/// # Errors
///
/// Si está vencido o revocado, o no se puede comprobar.
pub fn check_certificate(cert: &Certificate) -> Result<(), String> {
    match cert.validity() {
        Validity::Expired => return Err(format!("El certificado venció el {}.", cert.period().1)),
        Validity::NotYet => return Err(format!("El certificado es válido desde el {}.", cert.period().0)),
        Validity::Current => {}
    }
    match cert.revocation() {
        Revocation::Good => Ok(()),
        Revocation::Revoked => Err("El certificado está revocado.".into()),
        Revocation::Unavailable => Err("No se pudo comprobar si el certificado está revocado. Revisa la conexión a \
                                        Internet e inténtalo de nuevo."
            .into()),
    }
}

/// Dónde se guarda cada documento firmado: uno solo queda junto al original; varios, en la carpeta `carpeta[F]`.
fn output_folder(input: &Path, suffix: &str, count: usize) -> PathBuf {
    let folder = input.parent().unwrap_or(Path::new(""));
    if count < 2 {
        return folder.to_owned();
    }
    match folder.file_name() {
        Some(name) => folder.with_file_name(format!("{}{suffix}", name.to_string_lossy())),
        // La raíz de una unidad no tiene carpeta hermana.
        None => folder.join(format!("Firmados{suffix}")),
    }
}

/// Un nombre que no exista todavía: nunca se reemplaza un documento.
fn free_path(folder: &Path, input: &Path, suffix: &str) -> PathBuf {
    let stem = input.file_stem().unwrap_or_default().to_string_lossy();
    let first = folder.join(format!("{stem}{suffix}.pdf"));
    if !first.exists() {
        return first;
    }
    let numbered = (2..).map(|n| folder.join(format!("{stem}{suffix} ({n}).pdf")));
    numbered.into_iter().find(|p| !p.exists()).unwrap_or(first)
}

/// Firma todos los documentos. `report` recibe cada resultado; `cancel` detiene el lote entre un documento y otro.
pub fn run(files: &[PathBuf], job: &Job, cancel: &AtomicBool, report: &dyn Fn(&Outcome)) -> Summary {
    let sign_one = |input: &PathBuf| {
        let signed = sign::sign(&sign::read(input)?, job)?;
        let folder = output_folder(input, &job.style.suffix, files.len());
        std::fs::create_dir_all(&folder).map_err(|e| format!("No se pudo crear la carpeta: {e}"))?;
        let output = free_path(&folder, input, &job.style.suffix);
        write_file(&output, &signed)?;
        Ok(output)
    };
    drive(files, |input| input, sign_one, cancel, report)
}

/// Firma lo que pidió el SGD, cada documento con su propia firma y su nombre de salida.
pub fn run_orders(orders: &[Order], cancel: &AtomicBool, report: &dyn Fn(&Outcome)) -> Summary {
    let sign_one = |order: &Order| {
        let signed = sign::sign(&sign::read(&order.input)?, &order.job)?;
        write_file(&order.output, &signed)?;
        Ok(order.output.clone())
    };
    drive(orders, |order| &order.input, sign_one, cancel, report)
}

fn drive<T>(
    items: &[T],
    input: impl Fn(&T) -> &PathBuf,
    sign_one: impl Fn(&T) -> Result<PathBuf, SignError>,
    cancel: &AtomicBool,
    report: &dyn Fn(&Outcome),
) -> Summary {
    let start = Instant::now();
    let mut summary = Summary::default();
    for item in items {
        if cancel.load(Ordering::Relaxed) {
            summary.stopped = Some("Se canceló la firma.".into());
            break;
        }
        let result = sign_one(item);
        if let Err(SignError::Key(e)) = &result {
            // Seguir pediría el PIN una y otra vez, y la tarjeta se bloquea.
            summary.stopped = Some(e.clone());
        }
        let outcome = Outcome { input: input(item).clone(), result: result.map_err(|e| e.to_string()) };
        report(&outcome);
        summary.outcomes.push(outcome);
        if summary.stopped.is_some() {
            break;
        }
    }
    summary.elapsed = start.elapsed();
    summary
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use std::cell::Cell;
    use std::fs;

    #[test]
    fn one_bad_document_does_not_stop_the_rest() {
        let config = Config::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("recursos/FirmaPe")).expect("se lee");
        let job = Job::new(&config, &config.styles[2], crate::cert::test_certificate()).expect("se prepara");
        let base = std::env::temp_dir().join(format!("firma-lote-{}", std::process::id()));
        let folder = base.join("Año 2026");
        fs::create_dir_all(&folder).expect("se crea");
        let files = ["uno.pdf", "dañado.pdf", "tres.pdf"].map(|n| folder.join(n));
        for f in &files {
            fs::write(f, include_bytes!("../tests/fixtures/basico.pdf")).expect("se escribe");
        }
        fs::write(&files[1], b"%PDF-1.7 no es un documento").expect("se escribe");
        let cancel = AtomicBool::new(false);
        let count = Cell::new(0);
        let summary = run(&files, &job, &cancel, &|_| count.set(count.get() + 1));
        assert_eq!((summary.signed(), summary.outcomes.len(), count.get()), (2, 3, 3));
        assert!(summary.outcomes[1].result.is_err() && summary.stopped.is_none());
        let output = base.join("Año 2026[F]");
        assert_eq!(fs::read_dir(&output).expect("existe").count(), 2, "sin restos ni archivos vacíos");
        assert!(output.join("tres[F].pdf").exists());
        run(&files[..1], &job, &cancel, &|_| {});
        run(&files[..1], &job, &cancel, &|_| {});
        assert!(folder.join("uno[F].pdf").exists() && folder.join("uno[F] (2).pdf").exists(), "no reemplaza");
        cancel.store(true, Ordering::Relaxed);
        let summary = run(&files, &job, &cancel, &|_| {});
        assert!(summary.outcomes.is_empty() && summary.stopped.is_some());
        fs::remove_dir_all(&base).expect("se limpia");
    }

    #[test]
    fn signs_everything_the_sgd_asked_for() {
        use sgd_core::{SignKind, SignRequest};
        let config = Config::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("recursos/FirmaPe")).expect("se lee");
        let folder = std::env::temp_dir().join(format!("firma-sgd-{}", std::process::id()));
        fs::create_dir_all(&folder).expect("se crea");
        let requests = [
            (SignKind::Holder, "R1$OFICIO$1-2026$Trujillo$2026$10$22$1", "[NF]"),
            (SignKind::Holder, "R2$PROVEIDO$2-2026$Trujillo$2026$10$22$N", "[NF]"),
            (SignKind::Approval, "R3$OFICIO$3-2026$Trujillo$2026$10$22$1", "[VF]"),
            (SignKind::Advanced, "R4$OFICIO$4-2026$Trujillo$2026$10$22$1", "[AF]"),
            (SignKind::Reception, "R5$OFICIO$5-2026$Trujillo$2026$10$22$1", "[RF]"),
        ];
        let mut orders = Vec::new();
        for (kind, name, _) in requests {
            let path = folder.join(format!("{name}.pdf"));
            fs::write(&path, include_bytes!("../tests/fixtures/basico.pdf")).expect("se escribe");
            let request = SignRequest { path, kind };
            orders.push(Order::new(&config, crate::cert::test_certificate(), &request).expect("se prepara"));
        }
        let cancel = AtomicBool::new(false);
        // Repetirlo reemplaza lo firmado: el SGD solo conoce un nombre.
        for _ in 0..2 {
            assert_eq!(run_orders(&orders, &cancel, &|_| {}).signed(), requests.len());
        }
        assert_eq!(fs::read_dir(&folder).expect("existe").count(), requests.len() * 2);
        for (_, name, suffix) in requests {
            let data = fs::read(folder.join(format!("{name}{suffix}.pdf"))).expect("está donde lo busca el SGD");
            assert_eq!(crate::verify::signatures(&data).len(), 1);
        }
        fs::remove_dir_all(&folder).expect("se limpia");
    }
}
