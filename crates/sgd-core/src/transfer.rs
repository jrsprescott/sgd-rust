use std::fs;
use std::io::{self, BufRead, BufReader, Read};
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ureq::Agent;
use ureq::http::HeaderValue;
use ureq::tls::TlsConfig;

use crate::Error;
use crate::folder::{Folder, file_name};
use crate::socket::crypto;

/// Un expediente escaneado puede pesar mucho; más que esto es un error.
const MAX_FILE: u64 = 1 << 30;
/// El servidor a veces tarda en generar el documento.
const FIRST_ANSWER: Duration = Duration::from_secs(120);

/// Cliente HTTP que comprueba siempre el certificado del servidor. `patience` es cuánto espera a que responda.
pub fn agent(patience: Duration) -> Agent {
    Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(patience))
        .http_status_as_error(true)
        .tls_config(TlsConfig::builder().unversioned_rustls_crypto_provider(crypto()).build())
        .build()
        .into()
}

/// Cuándo avanzó por última vez la descarga o la carga en curso.
#[derive(Debug, Clone, Default)]
pub struct Activity(Arc<Mutex<Option<Instant>>>);

impl Activity {
    fn set(&self, moment: Option<Instant>) {
        *self.0.lock().expect("ningún hilo falla con este dato en la mano") = moment;
    }

    /// Si hay un documento a medias que lleva `time` sin avanzar.
    pub fn is_stuck(&self, time: Duration) -> bool {
        self.0.lock().expect("ningún hilo falla con este dato en la mano").is_some_and(|m| m.elapsed() >= time)
    }
}

/// Deja de contar al terminar, salga como salga.
struct Working<'a>(&'a Activity);

impl<'a> Working<'a> {
    fn new(activity: &'a Activity) -> Self {
        activity.set(Some(Instant::now()));
        Self(activity)
    }
}

impl Drop for Working<'_> {
    fn drop(&mut self) {
        self.0.set(None);
    }
}

/// Anota cada avance de lo que se lee.
struct Watched<R> {
    inner: R,
    activity: Activity,
}

impl<R: Read> Read for Watched<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let size = self.inner.read(buffer)?;
        self.activity.set(Some(Instant::now()));
        Ok(size)
    }
}

/// Descargas y cargas. El certificado del servidor siempre se comprueba.
#[derive(Debug, Clone)]
pub(crate) struct Transfer {
    agent: Agent,
    base: String,
    activity: Activity,
}

impl Transfer {
    pub fn new(base: &str) -> Self {
        Self { agent: agent(FIRST_ANSWER), base: base.into(), activity: Activity::default() }
    }

    pub fn activity(&self) -> &Activity {
        &self.activity
    }

    fn url(&self, document: &str) -> String {
        format!("{}{}", self.base, document.trim_start_matches('/')).replace(' ', "%20")
    }

    /// Descarga un documento. El SGD avisa de sus errores con el tipo `application/std` y el texto en el contenido.
    pub fn download(&self, document: &str, folder: &Folder, path: &Path) -> Result<(), Error> {
        let _working = Working::new(&self.activity);
        let answer = self.agent.get(self.url(document)).header("Cache-Control", "no-cache").call();
        let mut answer = answer.map_err(|e| failed("descargar", &e))?;
        let kind = answer.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or_default();
        if kind.contains("application/std") {
            let text = answer.body_mut().with_config().limit(64 << 10).read_to_string().unwrap_or_default();
            let text = text.trim();
            return Err(Error::new(if text.is_empty() { "El SGD no pudo entregar el documento." } else { text }));
        }
        let body = answer.body_mut().with_config().limit(MAX_FILE).reader();
        let mut body = Watched { inner: body, activity: self.activity.clone() };
        folder.write(path, |file| {
            let size = io::copy(&mut body, file);
            match size {
                Ok(0) => Err(Error::new("El SGD entregó un documento vacío.")),
                Ok(_) => Ok(()),
                Err(e) => Err(Error::network(format!("La descarga se interrumpió: {e}"))),
            }
        })
    }

    /// Carga un documento y devuelve lo que contesta el SGD.
    pub fn upload(&self, document: &str, path: &Path) -> Result<String, Error> {
        let _working = Working::new(&self.activity);
        let file = fs::File::open(path).map_err(|e| match e.kind() {
            io::ErrorKind::NotFound => Error::new(format!("No existe archivo: {}", file_name(path))),
            _ => Error::new(format!("No se puede acceder al archivo: {}", file_name(path))),
        })?;
        let answer = self
            .agent
            .post(self.url(document))
            .header("Cache-Control", "no-cache")
            .header("Content-Type", "application/octet-stream")
            .header("filename", upload_name(path))
            .header("Content-Length", file.metadata().map(|m| m.len()).unwrap_or_default())
            .send(ureq::SendBody::from_owned_reader(Watched { inner: file, activity: self.activity.clone() }));
        let answer = answer.map_err(|e| failed("cargar", &e))?;
        let mut line = String::new();
        BufReader::new(answer.into_body().into_reader().take(64 << 10))
            .read_line(&mut line)
            .map_err(|e| Error::network(format!("El SGD no confirmó la carga: {e}")))?;
        Ok(line.trim_end().into())
    }
}

/// Nombre que recibe el servidor. Es una ruta de Windows con un número al azar en cualquier sistema, porque es lo que
/// siempre le envió el programa original.
fn upload_name(path: &Path) -> HeaderValue {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
    let number = now.wrapping_add(COUNT.fetch_add(7919, Ordering::Relaxed)) % 100_000_000;
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let extension = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let full = format!("C:\\TDOCUMENTOS\\TEMP\\{stem}_{number:08}{extension}");
    // Latin-1, como .NET.
    let bytes: Vec<u8> =
        full.chars().map(|c| u8::try_from(c).ok().filter(|b| *b >= 32 && *b != 127).unwrap_or(b'_')).collect();
    HeaderValue::from_bytes(&bytes).unwrap_or(HeaderValue::from_static("documento.pdf"))
}

/// Explica un error de red sin mostrar la dirección, que lleva datos del usuario.
fn failed(what: &str, error: &ureq::Error) -> Error {
    let reason = match error {
        ureq::Error::StatusCode(code) => format!("el SGD respondió con el código {code}"),
        ureq::Error::Timeout(_) => "el SGD no respondió a tiempo".into(),
        ureq::Error::Rustls(_) => "la conexión con el SGD no es segura".into(),
        ureq::Error::HostNotFound | ureq::Error::ConnectionFailed | ureq::Error::Io(_) => {
            "no hay conexión con el SGD. Revisa el Internet".into()
        }
        _ => "la conexión falló".into(),
    };
    Error::network(format!("No se pudo {what} el documento: {reason}."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notices_a_stuck_transfer() {
        let activity = Activity::default();
        assert!(!activity.is_stuck(Duration::ZERO), "no hay nada en curso");
        {
            let _working = Working::new(&activity);
            assert!(activity.is_stuck(Duration::ZERO) && !activity.is_stuck(Duration::from_secs(60)));
        }
        assert!(!activity.is_stuck(Duration::ZERO), "ya terminó");
    }

    #[test]
    fn names_uploads_like_the_original() {
        let name = upload_name(Path::new("docs/2026/AÑO 1–2[NF].pdf"));
        let text: String = name.as_bytes().iter().map(|&b| char::from(b)).collect();
        assert!(text.starts_with("C:\\TDOCUMENTOS\\TEMP\\AÑO 1_2[NF]_") && text.ends_with(".pdf"), "{text}");
    }
}
