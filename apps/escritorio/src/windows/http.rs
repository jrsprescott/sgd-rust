//! Peticiones HTTP con el proxy configurado en Windows: lista de confianza y sellos de tiempo.

use std::ffi::c_void;
use std::ptr;

use windows_sys::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData,
    WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts,
};

use crate::wide;

const TIMEOUT_MS: i32 = 15_000;

struct Handle(*mut c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: identificador propio; `check` no deja crear uno nulo.
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn check(handle: *mut c_void) -> Result<Handle, String> {
    if handle.is_null() { Err(offline()) } else { Ok(Handle(handle)) }
}

fn offline() -> String {
    "No se pudo conectar. Revisa la conexión a Internet.".into()
}

/// Servidor, puerto, ruta y si va cifrada.
fn split(url: &str) -> Option<(&str, u16, String, bool)> {
    let (scheme, rest) = url.trim().split_once("://")?;
    let is_secure = scheme.eq_ignore_ascii_case("https");
    if !is_secure && !scheme.eq_ignore_ascii_case("http") {
        return None;
    }
    let (server, path) = rest.split_once('/').unwrap_or((rest, ""));
    let (host, port) = match server.split_once(':') {
        Some((host, port)) => (host, port.parse().ok()?),
        None => (server, if is_secure { 443 } else { 80 }),
    };
    (!host.is_empty() && !host.contains('@')).then(|| (host, port, format!("/{path}"), is_secure))
}

/// Pide una dirección, o le envía `body`. `headers` va con cada cabecera terminada en `\r\n`.
///
/// # Errors
///
/// Si no se puede conectar, el servidor responde con un error o la respuesta pasa de `max` bytes.
pub fn request(url: &str, headers: &str, body: Option<&[u8]>, max: usize) -> Result<Vec<u8>, String> {
    let (host, port, path, is_secure) = split(url).ok_or("La dirección no es válida.")?;
    let (agent, host, path) = (wide("FirmaPeru"), wide(host), wide(&path));
    let verb = wide(if body.is_some() { "POST" } else { "GET" });
    let headers: Vec<u16> = headers.encode_utf16().collect();
    let headers_at = if headers.is_empty() { ptr::null() } else { headers.as_ptr() };
    let body = body.unwrap_or_default();
    let len = u32::try_from(body.len()).map_err(|_| "La petición es demasiado grande.")?;
    // SAFETY: cadenas terminadas en NUL o con su longitud, vivas durante la llamada; los identificadores se cierran en
    // orden inverso al salir.
    unsafe {
        let session =
            check(WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, ptr::null(), ptr::null(), 0))?;
        WinHttpSetTimeouts(session.0, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS);
        let connection = check(WinHttpConnect(session.0, host.as_ptr(), port, 0))?;
        let request = check(WinHttpOpenRequest(
            connection.0,
            verb.as_ptr(),
            path.as_ptr(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            if is_secure { WINHTTP_FLAG_SECURE } else { 0 },
        ))?;
        if WinHttpSendRequest(request.0, headers_at, headers.len() as u32, body.as_ptr().cast(), len, len, 0) == 0
            || WinHttpReceiveResponse(request.0, ptr::null_mut()) == 0
        {
            return Err(offline());
        }
        let (mut status, mut size) = (0u32, 4u32);
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            ptr::null(),
            (&raw mut status).cast(),
            &mut size,
            ptr::null_mut(),
        );
        if status != 200 {
            return Err(format!("El servidor respondió con el código {status}."));
        }
        let (mut out, mut chunk) = (Vec::new(), vec![0u8; 64 << 10]);
        loop {
            let mut read = 0;
            if WinHttpReadData(request.0, chunk.as_mut_ptr().cast(), chunk.len() as u32, &mut read) == 0 {
                return Err(offline());
            }
            if read == 0 {
                return Ok(out);
            }
            out.extend_from_slice(&chunk[..read as usize]);
            if out.len() > max {
                return Err("La respuesta del servidor es demasiado grande.".into());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_addresses() {
        assert_eq!(split("https://a.pe/x/y?z=1"), Some(("a.pe", 443, "/x/y?z=1".into(), true)));
        assert_eq!(split("http://a.pe:8080"), Some(("a.pe", 8080, "/".into(), false)));
        assert_eq!(split("file:///c:/x"), None);
    }
}
