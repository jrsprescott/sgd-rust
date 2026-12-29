//! Firmas que pide el SGD. El nombre de cada documento dice si hay que estampar su número, y dónde.

use std::path::PathBuf;

use sgd_core::{DocumentName, SignKind, SignRequest};

use crate::cert::Certificate;
use crate::config::Config;
use crate::sign::Job;

/// Un documento con su firma ya preparada.
#[derive(Debug, Clone)]
pub struct Order {
    pub input: PathBuf,
    /// Donde el SGD buscará el documento firmado: con otro nombre no lo encuentra.
    pub output: PathBuf,
    pub job: Job,
}

impl Order {
    /// Prepara la firma que pidió el SGD, como lo hace FirmaONPE.
    ///
    /// # Errors
    ///
    /// Si la configuración no tiene esa firma o falta su logo.
    pub fn new(config: &Config, certificate: Certificate, request: &SignRequest) -> Result<Self, String> {
        let name = DocumentName::parse(&request.path);
        // Solo la firma del titular numera el documento.
        let numbering = name.numbering.filter(|_| request.kind == SignKind::Holder);
        let wanted = match request.kind {
            SignKind::Approval => "VISTO_BUENO",
            SignKind::Reception => "FIRMA_RECEPCION",
            _ if numbering.is_some() => "FIRMA_NUMERADA",
            SignKind::Holder | SignKind::Advanced | SignKind::Other => "FIRMA_TITULAR",
        };
        let style = config.styles.iter().find(|s| s.name == wanted);
        let mut style = style.ok_or_else(|| format!("Falta la firma {wanted} en la configuración."))?.clone();
        if matches!(wanted, "FIRMA_TITULAR" | "FIRMA_NUMERADA") {
            // Lo que pide el SGD para no tapar el membrete.
            style.y += f64::from(name.margin);
        }
        let mut job = Job::new(config, &style, certificate)?;
        if let Some(numbering) = numbering {
            (job.number, job.dated, job.place) = (numbering.title, numbering.date, numbering.place);
        }
        Ok(Self { input: request.path.clone(), output: request.output(), job })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Kind;

    #[test]
    fn follows_what_the_sgd_asks() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("recursos/FirmaPe");
        let config = Config::load(&root).expect("se lee");
        let order = |kind, name: &str| {
            let request = SignRequest { path: name.into(), kind };
            Order::new(&config, crate::cert::test_certificate(), &request).expect("se prepara")
        };
        let numbered = order(SignKind::Holder, "R1.2$MEMORANDO$15-2026-AREA$Trujillo$2026$10$22$110.pdf");
        assert_eq!((numbered.job.style.kind, numbered.job.style.y), (Kind::Numbered, 22.0));
        assert_eq!(numbered.job.number, "MEMORANDO N° 15-2026-AREA");
        assert_eq!(numbered.job.dated, "Trujillo, 22 de Octubre del 2026");
        assert!(numbered.output.to_string_lossy().ends_with("$110[NF].pdf"));
        let plain = order(SignKind::Holder, "R1.2$PROVEIDO$9-2026-AREA$Trujillo$2026$10$22$N.pdf");
        assert_eq!((plain.job.style.name.as_str(), plain.job.number.as_str()), ("FIRMA_TITULAR", ""));
        let approval = order(SignKind::Approval, "R1.2$MEMORANDO$15-2026-AREA$Trujillo$2026$10$22$1.pdf");
        assert_eq!((approval.job.style.kind, approval.job.number.as_str()), (Kind::Approval, ""));
        assert!(approval.output.to_string_lossy().ends_with("[VF].pdf"));
    }
}
