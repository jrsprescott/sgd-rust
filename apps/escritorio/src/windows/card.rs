//! Certificados guardados en el DNI electrónico o en un token, leídos de la propia tarjeta.
//!
//! Solo se leen: no se instalan en el equipo ni se cambia nada de la tarjeta.
//!
//! Cada versión del DNI electrónico necesita su controlador de RENIEC, y todos se usan a través del programa de
//! tarjetas de Windows («Microsoft Base Smart Card Crypto Provider»):
//!
//! | DNIe | Instalador de RENIEC        | Biblioteca que atiende la tarjeta |
//! |------|-----------------------------|-----------------------------------|
//! | 1.0  | `RENIEC-DNIe.exe`           | `AuthentICV3Minidriver64.dll`     |
//! | 2.0  | `RENIEC-DNIe.exe`           | `CiaMD.dll` (IDProtect)           |
//! | 3.0  | IDplug Classic, de 64 bits  | `PeruMinidriver64.dll`            |

use std::ptr;

use windows_sys::Win32::Foundation::{GetLastError, SCARD_W_CANCELLED_BY_USER};
use windows_sys::Win32::Security::Credentials::{
    SCARD_PROVIDER_CSP, SCARD_READERSTATEW, SCARD_SCOPE_USER, SCARD_STATE_MUTE, SCARD_STATE_PRESENT,
    SCardEstablishContext, SCardGetCardTypeProviderNameW, SCardGetStatusChangeW, SCardListCardsW, SCardListReadersW,
    SCardReleaseContext,
};
use windows_sys::Win32::Security::Cryptography::{
    AT_KEYEXCHANGE, AT_SIGNATURE, CRYPT_FIRST, CRYPT_NEXT, CRYPT_SILENT, CryptAcquireContextW, CryptDestroyKey,
    CryptGetKeyParam, CryptGetProvParam, CryptGetUserKey, CryptReleaseContext, CryptSetProvParam, HCERTSTORE,
    KP_CERTIFICATE, MS_SCARD_PROV_W, MS_SMART_CARD_KEY_STORAGE_PROVIDER, NCRYPT_READER_PROPERTY, NCRYPT_SILENT_FLAG,
    NCRYPT_USER_CERTSTORE_PROPERTY, NCryptFreeObject, NCryptGetProperty, NCryptOpenStorageProvider, NCryptSetProperty,
    PP_CLIENT_HWND, PP_ENUMCONTAINERS, PP_USER_CERTSTORE, PROV_RSA_FULL,
};

use crate::cert::{self, Certificate, Store};
pub use crate::dnie::{Card, DRIVERS, Dnie};
use crate::wide;

/// Sesión con el servicio de tarjetas de Windows.
struct Session(usize);

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: sesión propia, que se cierra una vez.
        unsafe { SCardReleaseContext(self.0) };
    }
}

/// Programa de la tarjeta, abierto para leer.
pub(crate) struct Provider(pub(crate) usize);

impl Drop for Provider {
    fn drop(&mut self) {
        // SAFETY: identificador propio, que se cierra una vez.
        unsafe { CryptReleaseContext(self.0, 0) };
    }
}

/// Lee los certificados de las tarjetas insertadas. Puede tardar varios segundos.
///
/// El controlador del DNI versión 3 pide el número CAN en una ventana propia, que sale delante de `owner`.
///
/// # Errors
///
/// Si no hay lector o no hay ninguna tarjeta en él.
pub fn read(owner: isize) -> Result<Vec<Card>, String> {
    const NO_READER: &str = "No se encontró ningún lector de DNI electrónico. Conéctelo y pulse «Actualizar».";
    let mut handle = 0;
    // SAFETY: salida local; se comprueba el resultado.
    if unsafe { SCardEstablishContext(SCARD_SCOPE_USER, ptr::null(), ptr::null(), &mut handle) } != 0 {
        // Windows detiene el servicio de tarjetas cuando no hay lectores.
        return Err(NO_READER.into());
    }
    let session = Session(handle);
    let readers = split(&text(|buf, len| {
        // SAFETY: búfer con su tamaño real, o nulo para consultarlo.
        unsafe { SCardListReadersW(session.0, ptr::null(), buf, len) == 0 }
    }));
    if readers.is_empty() {
        return Err(NO_READER.into());
    }
    let cards: Vec<Card> = readers
        .into_iter()
        .filter_map(|reader| {
            let atr = inserted(&session, &reader)?;
            let dnie = Dnie::from_atr(&atr);
            let provider = provider_name(&session, &atr);
            let mut certificates = certificates(&reader, provider.as_deref(), dnie, owner);
            cert::sort(&mut certificates);
            Some(Card { reader, dnie, has_driver: provider.is_some(), certificates })
        })
        .collect();
    if cards.is_empty() {
        return Err("El lector está vacío. Inserte su DNI electrónico y pulse «Actualizar».".into());
    }
    Ok(cards)
}

/// Pide un texto a Windows: primero su tamaño y después el contenido.
fn text(mut ask: impl FnMut(*mut u16, &mut u32) -> bool) -> Vec<u16> {
    let mut len = 0;
    if !ask(ptr::null_mut(), &mut len) || len == 0 {
        return Vec::new();
    }
    let mut buf = vec![0u16; len as usize];
    if !ask(buf.as_mut_ptr(), &mut len) {
        return Vec::new();
    }
    buf.truncate(len as usize);
    buf
}

/// Separa una lista de textos terminados en NUL.
fn split(list: &[u16]) -> Vec<String> {
    list.split(|&c| c == 0).filter(|s| !s.is_empty()).map(String::from_utf16_lossy).collect()
}

/// Identificación de la tarjeta que hay en un lector, si hay una que responda.
fn inserted(session: &Session, reader: &str) -> Option<Vec<u8>> {
    let name = wide(reader);
    let mut state = SCARD_READERSTATEW { szReader: name.as_ptr(), ..Default::default() };
    // SAFETY: un solo lector, con su nombre vivo; sin espera.
    let ok = unsafe { SCardGetStatusChangeW(session.0, 0, &mut state, 1) } == 0;
    let is_ready = state.dwEventState & SCARD_STATE_PRESENT != 0 && state.dwEventState & SCARD_STATE_MUTE == 0;
    (ok && is_ready).then(|| state.rgbAtr[..(state.cbAtr as usize).min(state.rgbAtr.len())].to_vec())
}

/// Programa que el fabricante registró en Windows para esa tarjeta.
fn provider_name(session: &Session, atr: &[u8]) -> Option<String> {
    let cards = split(&text(|buf, len| {
        // SAFETY: identificación completa de la tarjeta y búfer con su tamaño real.
        unsafe { SCardListCardsW(session.0, atr.as_ptr(), ptr::null(), 0, buf, len) == 0 }
    }));
    cards.iter().find_map(|card| {
        let card = wide(card);
        let name = text(|buf, len| {
            // SAFETY: nombre vivo y búfer con su tamaño real.
            unsafe { SCardGetCardTypeProviderNameW(session.0, card.as_ptr(), SCARD_PROVIDER_CSP, buf, len) == 0 }
        });
        split(&name).into_iter().next()
    })
}

/// Prueba las formas de leer una tarjeta, de la más directa a la más antigua, hasta que una encuentre certificados.
fn certificates(reader: &str, provider: Option<&str>, dnie: Option<Dnie>, owner: isize) -> Vec<Certificate> {
    let container = wide(&format!(r"\\.\{reader}\"));
    let provider = provider.map(wide);
    // SAFETY: nombres terminados en NUL y vivos.
    let open = |name, flags| {
        let mut handle = 0;
        let ok = unsafe { CryptAcquireContextW(&mut handle, container.as_ptr(), name, PROV_RSA_FULL, flags) };
        (ok != 0).then_some(Provider(handle))
    };
    let read = |name, flags| open(name, flags).map(|p| from_provider(&p, flags)).unwrap_or_default();
    let own = provider.as_ref().map_or(MS_SCARD_PROV_W, |p| p.as_ptr());
    if dnie == Some(Dnie::V3) && provider.is_some() {
        // Su controlador falla si no se le deja pedir el CAN. Un solo intento: si se cancela, no se insiste.
        // SAFETY: se copia el identificador de una ventana de este programa.
        unsafe { CryptSetProvParam(0, PP_CLIENT_HWND, (&raw const owner).cast(), 0) };
        return read(own, 0);
    }
    let found = read(own, CRYPT_SILENT);
    if !found.is_empty() {
        return found;
    }
    let found = read(MS_SCARD_PROV_W, CRYPT_SILENT);
    if found.is_empty() { from_key_storage(reader) } else { found }
}

/// Copia los certificados: así no dependen de que la tarjeta siga puesta.
fn detach(store: &Store) -> Vec<Certificate> {
    store.certificates().iter().filter_map(|c| Certificate::from_der(c.encoded())).collect()
}

fn from_provider(provider: &Provider, flags: u32) -> Vec<Certificate> {
    let mut store: HCERTSTORE = ptr::null_mut();
    let mut len = size_of::<HCERTSTORE>() as u32;
    // SAFETY: se pide un identificador de almacén en una variable de ese tamaño; `Store` lo cierra.
    let (store, was_cancelled) = unsafe {
        let ok = CryptGetProvParam(provider.0, PP_USER_CERTSTORE, (&raw mut store).cast(), &mut len, 0) != 0;
        let was_cancelled = !ok && GetLastError() == SCARD_W_CANCELLED_BY_USER as u32;
        (Store::own(if ok { store } else { ptr::null_mut() }), was_cancelled)
    };
    let found = detach(&store);
    if found.is_empty() && !was_cancelled { from_containers(provider, flags) } else { found }
}

/// Recorre las claves de la tarjeta, para programas que no ofrecen la lista de certificados.
fn from_containers(provider: &Provider, flags: u32) -> Vec<Certificate> {
    let program = provider_of(provider);
    let mut found: Vec<Certificate> = Vec::new();
    for name in container_names(provider) {
        let mut handle = 0;
        // SAFETY: nombres terminados en NUL y vivos.
        let ok = unsafe { CryptAcquireContextW(&mut handle, name.as_ptr(), program.as_ptr(), PROV_RSA_FULL, flags) };
        if ok == 0 {
            continue;
        }
        let key_set = Provider(handle);
        for spec in [AT_SIGNATURE, AT_KEYEXCHANGE] {
            let Some(cert) = key_certificate(&key_set, spec) else { continue };
            if !found.iter().any(|c| c.encoded() == cert.encoded()) {
                found.push(cert);
            }
        }
    }
    found
}

/// Contenedores de claves de la tarjeta, terminados en NUL.
pub(crate) fn container_names(provider: &Provider) -> Vec<Vec<u16>> {
    /// Ninguna tarjeta tiene tantas; evita un bucle sin fin con un programa defectuoso.
    const MAX: usize = 32;
    let mut names: Vec<Vec<u8>> = Vec::new();
    while names.len() < MAX {
        let (mut name, mut len) = (vec![0u8; 1024], 1024);
        let step = if names.is_empty() { CRYPT_FIRST } else { CRYPT_NEXT };
        // SAFETY: búfer con su tamaño real.
        if unsafe { CryptGetProvParam(provider.0, PP_ENUMCONTAINERS, name.as_mut_ptr(), &mut len, step) } == 0 {
            break;
        }
        name.truncate(name.iter().position(|&b| b == 0).unwrap_or(name.len()));
        names.push(name);
    }
    names.iter().map(|name| wide(&String::from_utf8_lossy(name))).collect()
}

/// Nombre del programa con que se abrió `provider`.
fn provider_of(provider: &Provider) -> Vec<u16> {
    use windows_sys::Win32::Security::Cryptography::PP_NAME;
    let (mut name, mut len) = (vec![0u8; 512], 512);
    // SAFETY: búfer con su tamaño real.
    let ok = unsafe { CryptGetProvParam(provider.0, PP_NAME, name.as_mut_ptr(), &mut len, 0) } != 0;
    let end = name.iter().position(|&b| b == 0).filter(|_| ok).unwrap_or(0);
    wide(&String::from_utf8_lossy(&name[..end]))
}

fn key_certificate(provider: &Provider, spec: u32) -> Option<Certificate> {
    let mut key = 0;
    // SAFETY: salida local; la clave se cierra una vez.
    if unsafe { CryptGetUserKey(provider.0, spec, &mut key) } == 0 {
        return None;
    }
    let mut len = 0;
    // SAFETY: con el búfer nulo se consulta el tamaño; después se usa uno de ese tamaño.
    let data = unsafe {
        let mut data = Vec::new();
        if CryptGetKeyParam(key, KP_CERTIFICATE, ptr::null_mut(), &mut len, 0) != 0 {
            data = vec![0u8; len as usize];
            if CryptGetKeyParam(key, KP_CERTIFICATE, data.as_mut_ptr(), &mut len, 0) == 0 {
                data.clear();
            }
        }
        CryptDestroyKey(key);
        data
    };
    Certificate::from_der(&data)
}

/// Lee con el sistema de claves moderno de Windows.
fn from_key_storage(reader: &str) -> Vec<Certificate> {
    let reader = wide(reader);
    let mut provider = 0;
    let mut store: HCERTSTORE = ptr::null_mut();
    let mut len = 0;
    // SAFETY: nombres vivos y tamaños reales; el proveedor se cierra al final y `Store` cierra el almacén.
    unsafe {
        if NCryptOpenStorageProvider(&mut provider, MS_SMART_CARD_KEY_STORAGE_PROVIDER, 0) != 0 {
            return Vec::new();
        }
        let size = (reader.len() * 2) as u32;
        let ok = NCryptSetProperty(provider, NCRYPT_READER_PROPERTY, reader.as_ptr().cast(), size, 0) == 0
            && NCryptGetProperty(
                provider,
                NCRYPT_USER_CERTSTORE_PROPERTY,
                (&raw mut store).cast(),
                size_of::<HCERTSTORE>() as u32,
                &mut len,
                NCRYPT_SILENT_FLAG,
            ) == 0;
        let found = detach(&Store::own(if ok { store } else { ptr::null_mut() }));
        NCryptFreeObject(provider);
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_the_reader_list() {
        let list: Vec<u16> = "Lector A\0Lector B\0\0".encode_utf16().collect();
        assert_eq!(split(&list), ["Lector A", "Lector B"]);
        assert!(split(&[]).is_empty());
    }
}
