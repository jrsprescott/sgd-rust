//! Con qué controlador enlaza Windows el certificado de un token o de un DNI electrónico.
//!
//! Desde las actualizaciones de octubre de 2025, Windows enlaza estos certificados con su controlador nuevo (KSP) cada
//! vez que se conecta el token. FirmaONPE solo entiende el anterior (CSP) y responde «Se ha especificado un tipo de
//! proveedor no válido». Este programa firma con los dos. Ver el artículo KB5073121 de Microsoft.
//!
//! Aquí solo se corrige el enlace: no se usa la clave ni se pide el PIN.

use std::ptr;

use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::Security::Cryptography::{
    AT_KEYEXCHANGE, AT_SIGNATURE, CERT_CONTEXT, CERT_KEY_PROV_INFO_PROP_ID, CERT_PUBLIC_KEY_INFO, CRYPT_KEY_PROV_INFO,
    CRYPT_SILENT, CertCloseStore, CertComparePublicKeyInfo, CertEnumCertificatesInStore,
    CertGetCertificateContextProperty, CertOpenSystemStoreW, CertSetCertificateContextProperty, CertVerifyTimeValidity,
    CryptAcquireContextW, CryptExportPublicKeyInfo, HCERTSTORE, MS_SCARD_PROV_W, PROV_RSA_FULL,
};

use crate::card::{Provider, container_names};
use crate::cert::ENCODING;
use crate::wide;

/// El controlador nuevo, que FirmaONPE no admite.
const MODERN: &str = "Microsoft Smart Card Key Storage Provider";

/// Cómo están los certificados de token de este usuario.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Binding {
    /// Todos sirven también para FirmaONPE.
    Good,
    /// Hay uno mal enlazado, pero su token no está conectado.
    Waiting,
    /// Hay uno mal enlazado y se puede corregir ahora.
    Wrong,
}

struct Store(HCERTSTORE);

impl Drop for Store {
    fn drop(&mut self) {
        // SAFETY: almacén propio, que se cierra una vez.
        unsafe { CertCloseStore(self.0, 0) };
    }
}

/// Llama a `visit` con cada certificado personal vigente y el enlace de su clave.
fn each(mut visit: impl FnMut(*const CERT_CONTEXT, &Key)) {
    // SAFETY: nombre terminado en NUL, vivo durante la llamada.
    let store = Store(unsafe { CertOpenSystemStoreW(0, wide("MY").as_ptr()) });
    if store.0.is_null() {
        return;
    }
    let mut cert: *const CERT_CONTEXT = ptr::null();
    loop {
        // SAFETY: almacén abierto; la llamada libera el certificado anterior y devuelve el siguiente o nulo.
        cert = unsafe { CertEnumCertificatesInStore(store.0, cert) };
        if cert.is_null() {
            return;
        }
        // SAFETY: certificado vivo hasta la vuelta siguiente; con hora nula se usa la actual.
        let is_current = unsafe { CertVerifyTimeValidity(ptr::null(), (*cert).pCertInfo) } == 0;
        if let Some(key) = Key::of(cert).filter(|_| is_current) {
            visit(cert, &key);
        }
    }
}

/// Dónde dice el certificado que está su clave.
struct Key {
    container: Vec<u16>,
    provider: String,
}

impl Key {
    fn of(cert: *const CERT_CONTEXT) -> Option<Self> {
        let mut len = 0;
        // SAFETY: certificado vivo; con el búfer nulo solo se consulta el tamaño.
        unsafe { CertGetCertificateContextProperty(cert, CERT_KEY_PROV_INFO_PROP_ID, ptr::null_mut(), &mut len) };
        if len < size_of::<CRYPT_KEY_PROV_INFO>() as u32 {
            return None;
        }
        // Enteros de 64 bits: la estructura que se recibe necesita esa alineación.
        let mut buf = vec![0_u64; (len as usize).div_ceil(8)];
        let data = buf.as_mut_ptr();
        // SAFETY: búfer alineado y con su tamaño real; los nombres apuntan dentro de él y terminan en NUL.
        unsafe {
            if CertGetCertificateContextProperty(cert, CERT_KEY_PROV_INFO_PROP_ID, data.cast(), &mut len) == 0 {
                return None;
            }
            let info = &*data.cast::<CRYPT_KEY_PROV_INFO>();
            let text = |name: *const u16| {
                if name.is_null() {
                    return Vec::new();
                }
                let end = (0..).take_while(|&i| *name.add(i) != 0).count();
                std::slice::from_raw_parts(name, end).to_vec()
            };
            let container = text(info.pwszContainerName).into_iter().chain([0]).collect();
            Some(Self { container, provider: String::from_utf16_lossy(&text(info.pwszProvName)) })
        }
    }

    fn is_modern(&self) -> bool {
        self.provider == MODERN
    }

    fn is_device(&self) -> bool {
        self.is_modern() || self.provider.contains("Smart Card") || !self.provider.starts_with("Microsoft")
    }
}

fn open(container: *const u16) -> Option<Provider> {
    let mut handle = 0;
    // Callado: si el token no está, falla en lugar de pedirlo en pantalla.
    // SAFETY: nombres terminados en NUL, vivos durante la llamada, o nulo para el token que haya.
    let ok = unsafe { CryptAcquireContextW(&mut handle, container, MS_SCARD_PROV_W, PROV_RSA_FULL, CRYPT_SILENT) };
    (ok != 0).then(|| Provider(handle))
}

/// Qué clave del contenedor es la del certificado.
fn matching(container: &[u16], cert: *const CERT_CONTEXT) -> Option<u32> {
    let provider = open(container.as_ptr())?;
    [AT_SIGNATURE, AT_KEYEXCHANGE].into_iter().find(|&spec| {
        let mut len = 0;
        // SAFETY: con el búfer nulo se consulta el tamaño; después se usa uno alineado de ese tamaño. El certificado
        // está vivo durante la llamada.
        unsafe {
            if CryptExportPublicKeyInfo(provider.0, spec, ENCODING, ptr::null_mut(), &mut len) == 0 {
                return false;
            }
            let mut buf = vec![0_u64; (len as usize).div_ceil(8)];
            let key: *mut CERT_PUBLIC_KEY_INFO = buf.as_mut_ptr().cast();
            CryptExportPublicKeyInfo(provider.0, spec, ENCODING, key, &mut len) != 0
                && CertComparePublicKeyInfo(ENCODING, key, &(*(*cert).pCertInfo).SubjectPublicKeyInfo) != 0
        }
    })
}

/// El mismo certificado visto con el controlador anterior: su contenedor y su clave. Nada si no está el token.
fn legacy(cert: *const CERT_CONTEXT, key: &Key) -> Option<(Vec<u16>, u32)> {
    if let Some(spec) = matching(&key.container, cert) {
        return Some((key.container.clone(), spec));
    }
    // Un controlador puede nombrarlo de otra manera: se reconoce por su clave pública.
    let names = container_names(&open(ptr::null())?);
    names.into_iter().find_map(|name| matching(&name, cert).map(|spec| (name, spec)))
}

/// Revisa los certificados de token. Nada si este usuario no tiene.
pub fn check() -> Option<Binding> {
    let mut worst = None;
    each(|cert, key| {
        if !key.is_device() {
            return;
        }
        let state = match key.is_modern() {
            false => Binding::Good,
            true if legacy(cert, key).is_some() => Binding::Wrong,
            true => Binding::Waiting,
        };
        let rank = |b: Binding| b as u8;
        worst = worst.filter(|&w| rank(w) > rank(state)).or(Some(state));
    });
    worst
}

/// Anota en el certificado que su clave está en ese contenedor del controlador anterior.
fn assign(cert: *const CERT_CONTEXT, container: &mut [u16], spec: u32) -> Result<(), String> {
    let info = CRYPT_KEY_PROV_INFO {
        pwszContainerName: container.as_mut_ptr(),
        pwszProvName: MS_SCARD_PROV_W.cast_mut(),
        dwProvType: PROV_RSA_FULL,
        dwKeySpec: spec,
        ..Default::default()
    };
    // SAFETY: certificado vivo y estructura completa; Windows copia los nombres y no los cambia.
    unsafe {
        if CertSetCertificateContextProperty(cert, CERT_KEY_PROV_INFO_PROP_ID, 0, (&raw const info).cast()) == 0 {
            return Err(format!("Windows no dejó corregir el certificado (código {:#010X}).", GetLastError()));
        }
    }
    Ok(())
}

/// Enlaza con el controlador anterior los certificados cuyo token está conectado.
///
/// # Errors
///
/// Si Windows no deja guardar el cambio.
pub fn repair() -> Result<(), String> {
    let mut result = Ok(());
    each(|cert, key| {
        let Some((mut container, spec)) = legacy(cert, key).filter(|_| key.is_modern()) else { return };
        if let Err(e) = assign(cert, &mut container, spec) {
            result = Err(e);
        }
    });
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_which_providers_are_devices() {
        let is_device = |name: &str| Key { container: vec![0], provider: name.into() }.is_device();
        assert!(is_device(MODERN) && is_device("Microsoft Base Smart Card Crypto Provider"));
        assert!(is_device("mToken CryptoID CSP"));
        assert!(!is_device("Microsoft Software Key Storage Provider"));
        assert!(!is_device("Microsoft Platform Crypto Provider"));
    }

    #[test]
    fn assigns_the_old_provider() {
        // Un certificado cualquiera de la lista oficial, solo en memoria.
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/recursos/FirmaPe/cache/tsl.xml");
        let text = std::fs::read_to_string(file).expect("viene con el programa");
        let start = text.find("X509Certificate>").expect("hay certificados") + "X509Certificate>".len();
        let data = text[start..].split('<').next().and_then(crate::der::from_base64).expect("es base64");
        let cert = crate::cert::Certificate::from_der(&data).expect("se lee");
        assert!(Key::of(cert.as_ptr()).is_none());
        assign(cert.as_ptr(), &mut wide("contenedor"), AT_SIGNATURE).expect("se anota");
        let key = Key::of(cert.as_ptr()).expect("quedó anotado");
        assert_eq!(key.provider, "Microsoft Base Smart Card Crypto Provider");
        assert_eq!(key.container, wide("contenedor"));
        assert!(key.is_device() && !key.is_modern());
    }

    #[test]
    fn never_waits_for_a_token() {
        // Con los certificados de este equipo, sin cambiarlos: no puede quedarse esperando a que alguien conecte algo.
        let start = std::time::Instant::now();
        let state = check();
        assert!(start.elapsed().as_secs() < 10, "{state:?} en {:?}", start.elapsed());
    }
}
