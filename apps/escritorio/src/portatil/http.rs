//! Peticiones HTTP: lista de confianza, sellos de tiempo y listas de revocación.

use std::sync::OnceLock;
use std::time::Duration;

fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| sgd_core::agent(Duration::from_secs(15)))
}

/// Pide una dirección, o le envía `body`. `headers` va con cada cabecera terminada en `\r\n`.
///
/// # Errors
///
/// Si no se puede conectar, el servidor responde con un error o la respuesta pasa de `max` bytes.
pub fn request(url: &str, headers: &str, body: Option<&[u8]>, max: usize) -> Result<Vec<u8>, String> {
    let headers = headers.lines().filter_map(|l| l.split_once(": "));
    let answer = match body {
        Some(body) => headers.fold(agent().post(url), |r, (k, v)| r.header(k, v)).send(body),
        None => headers.fold(agent().get(url), |r, (k, v)| r.header(k, v)).call(),
    };
    let mut answer = answer.map_err(|e| match e {
        ureq::Error::StatusCode(code) => format!("El servidor respondió con el código {code}."),
        ureq::Error::BadUri(_) => "La dirección no es válida.".into(),
        _ => "No se pudo conectar. Revisa la conexión a Internet.".to_owned(),
    })?;
    answer.body_mut().with_config().limit(max as u64).read_to_vec().map_err(|e| match e {
        ureq::Error::BodyExceedsLimit(_) => "La respuesta del servidor es demasiado grande.".into(),
        _ => "No se pudo conectar. Revisa la conexión a Internet.".into(),
    })
}
