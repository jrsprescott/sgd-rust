//! Sellos de tiempo (RFC 3161).

use ring::rand::{SecureRandom, SystemRandom};

use crate::config::Tsa;
use crate::der::{base64, der, read_der, sha256};
use crate::{cms, http};

/// Añade un sello de tiempo a un mensaje firmado. Al servicio solo se le envía una huella, nunca el documento.
///
/// # Errors
///
/// Si el servicio no responde o su sello no corresponde a esta firma.
pub fn stamp_time(signed: &[u8], tsa: &Tsa) -> Result<Vec<u8>, String> {
    const MAX: usize = 1 << 20;
    const BAD: &str = "El servicio de sellos de tiempo dio una respuesta que no es válida.";
    if !matches!(tsa.algorithm.as_str(), "" | "SHA-256") {
        return Err("El servicio de sellos de tiempo debe usar SHA-256.".into());
    }
    let signature = cms::signature(signed).ok_or("La firma no se pudo leer.")?;
    let mut nonce = [0u8; 8];
    SystemRandom::new().fill(&mut nonce).map_err(|_| "No se pudo generar un número al azar.")?;
    // Positivo y sin ceros al principio.
    nonce[0] = nonce[0] & 0x7F | 0x40;
    let sha = [0x30, 13, 6, 9, 0x60, 0x86, 0x48, 1, 0x65, 3, 4, 2, 1, 5, 0];
    let imprint = der(0x30, &[&sha[..], &der(4, &sha256(&[&signature]))].concat());
    let query = der(0x30, &[&[2, 1, 1][..], &imprint, &der(2, &nonce), &[1, 1, 0xFF]].concat());
    let mut headers = String::from("Content-Type: application/timestamp-query\r\n");
    if !tsa.user.is_empty() {
        let login = base64(format!("{}:{}", tsa.user, tsa.password).as_bytes());
        headers.push_str(&format!("Authorization: Basic {login}\r\n"));
    }
    let answer = http::request(&tsa.url, &headers, Some(&query), MAX)?;
    let token = read_der(&answer).filter(|a| a.0 == 0x30).and_then(|(_, body, _)| {
        let (_, status, token) = read_der(body)?;
        let (_, code, _) = read_der(status)?;
        (matches!(code, [0 | 1]) && !token.is_empty()).then_some(token)
    });
    let token = token.ok_or("El servicio de sellos de tiempo rechazó la petición.")?;
    let (_, answered) = cms::check_token(token, &signature).ok_or(BAD)?;
    if answered.strip_prefix(&[0]).unwrap_or(&answered) != nonce {
        return Err(BAD.into());
    }
    let oid = [6, 11, 0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 1, 9, 16, 2, 14];
    let attribute = der(0x30, &[&oid[..], &der(0x31, token)].concat());
    cms::attach(signed, &attribute).ok_or("No se pudo añadir el sello de tiempo.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::Moment;

    #[test]
    #[ignore = "usa Internet"]
    fn adds_a_time_stamp() {
        let cert = crate::cert::test_certificate();
        let signed = cms::sign(&cert, 0, &[b"hola", b" mundo"], 32 << 10).expect("firma");
        assert_eq!(cms::stamped_time(&signed), None);
        let tsa = Tsa { url: "http://timestamp.digicert.com".into(), ..Tsa::default() };
        let stamped = stamp_time(&signed, &tsa).expect("sella");
        let time = cms::stamped_time(&stamped).expect("lleva sello");
        assert_eq!(time.format("yyyyMMdd"), Moment::now().format("yyyyMMdd"));
        println!("{} bytes", stamped.len());
    }
}
