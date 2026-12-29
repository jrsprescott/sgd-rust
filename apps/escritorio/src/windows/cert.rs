//! Certificados de Windows, sean de archivo o de tarjeta como el DNIe.
//!
//! La clave nunca pasa por aquí: la usa Windows, que pide el PIN cuando hace falta.

use std::time::{SystemTime, UNIX_EPOCH};
use std::{fmt, ptr};

use windows_sys::Win32::Foundation::FILETIME;
use windows_sys::Win32::Security::Cryptography::{
    CERT_CHAIN_CACHE_ONLY_URL_RETRIEVAL, CERT_CHAIN_CONTEXT, CERT_CHAIN_PARA,
    CERT_CHAIN_REVOCATION_ACCUMULATIVE_TIMEOUT, CERT_CHAIN_REVOCATION_CHECK_CHAIN_EXCLUDE_ROOT,
    CERT_CHAIN_REVOCATION_CHECK_END_CERT, CERT_CONTEXT, CERT_DATA_ENCIPHERMENT_KEY_USAGE,
    CERT_DIGITAL_SIGNATURE_KEY_USAGE, CERT_FIND_EXISTING, CERT_KEY_CONTEXT_PROP_ID, CERT_KEY_ENCIPHERMENT_KEY_USAGE,
    CERT_KEY_PROV_INFO_PROP_ID, CERT_NAME_ATTR_TYPE, CERT_NAME_ISSUER_FLAG, CERT_NAME_SIMPLE_DISPLAY_TYPE,
    CERT_NCRYPT_KEY_HANDLE_PROP_ID, CERT_NON_REPUDIATION_KEY_USAGE, CERT_SHA1_HASH_PROP_ID,
    CERT_TRUST_IS_OFFLINE_REVOCATION, CERT_TRUST_IS_PARTIAL_CHAIN, CERT_TRUST_IS_REVOKED, CERT_TRUST_IS_UNTRUSTED_ROOT,
    CERT_TRUST_REVOCATION_STATUS_UNKNOWN, CRYPT_INTEGER_BLOB, CRYPT_KEY_PROV_INFO, CertCloseStore,
    CertCreateCertificateContext, CertDeleteCertificateFromStore, CertDuplicateCertificateContext,
    CertEnumCertificatesInStore, CertFindCertificateInStore, CertFreeCertificateChain, CertFreeCertificateContext,
    CertGetCertificateChain, CertGetCertificateContextProperty, CertGetIntendedKeyUsage, CertGetNameStringW,
    CertOpenSystemStoreW, CertVerifyTimeValidity, CryptGetMessageCertificates, HCERTSTORE, PFXImportCertStore,
    PKCS_7_ASN_ENCODING, PKCS12_ALWAYS_CNG_KSP, PKCS12_NO_PERSIST_KEY, X509_ASN_ENCODING,
};

use crate::clock::Moment;
pub use crate::kinds::{KeyPlace, Revocation, Validity, sort};
use crate::wide;

/// Segundos desde 1970 de una fecha de Windows, que cuenta desde 1601.
pub fn seconds(time: &FILETIME) -> i64 {
    const EPOCH: i64 = 11_644_473_600;
    (i64::from(time.dwHighDateTime) << 32 | i64::from(time.dwLowDateTime)) / 10_000_000 - EPOCH
}

/// Emisores de la lista oficial. Windows ya sabe buscarlos por su cuenta.
pub fn learn(_: Vec<Certificate>) {}

pub const ENCODING: u32 = X509_ASN_ENCODING | PKCS_7_ASN_ENCODING;

/// Certificado abierto. Windows cuenta sus usos, así que se puede compartir entre hilos.
pub struct Certificate(*const CERT_CONTEXT);

// SAFETY: un contexto de certificado es inmutable y su contador de usos es atómico.
unsafe impl Send for Certificate {}
// SAFETY: igual que arriba.
unsafe impl Sync for Certificate {}

impl Clone for Certificate {
    fn clone(&self) -> Self {
        // SAFETY: certificado vivo; cada copia se libera una vez.
        Self(unsafe { CertDuplicateCertificateContext(self.0) })
    }
}

impl Drop for Certificate {
    fn drop(&mut self) {
        // SAFETY: certificado propio, que se libera una vez.
        unsafe { CertFreeCertificateContext(self.0) };
    }
}

impl fmt::Debug for Certificate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Sin el nombre: es un dato personal.
        f.write_str("Certificate(…)")
    }
}

/// Almacén de certificados abierto.
pub(crate) struct Store(HCERTSTORE);

impl Drop for Store {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: almacén propio; los certificados copiados de él siguen vivos.
            unsafe { CertCloseStore(self.0, 0) };
        }
    }
}

impl Store {
    /// Toma posesión de un almacén, o de ninguno si es nulo.
    ///
    /// # Safety
    /// Debe estar abierto y nadie más debe cerrarlo.
    pub(crate) unsafe fn own(store: HCERTSTORE) -> Self {
        Self(store)
    }

    /// Los certificados de la cuenta del usuario.
    fn personal() -> Result<Self, String> {
        // SAFETY: nombre terminado en NUL; se comprueba el resultado.
        let store = Self(unsafe { CertOpenSystemStoreW(0, wide("MY").as_ptr()) });
        if store.0.is_null() { Err("Windows no pudo abrir los certificados.".into()) } else { Ok(store) }
    }

    /// El mismo certificado, tal como está guardado aquí.
    fn find(&self, cert: &Certificate) -> Option<Certificate> {
        // SAFETY: almacén y certificado vivos; el resultado es propio.
        let found =
            unsafe { CertFindCertificateInStore(self.0, ENCODING, 0, CERT_FIND_EXISTING, cert.0.cast(), ptr::null()) };
        (!found.is_null()).then_some(Certificate(found))
    }

    /// Quita un certificado, solo si ya caducó.
    fn delete_expired(&self, cert: &Certificate) -> Result<(), String> {
        let found = self.find(cert).ok_or("Ese certificado ya no está instalado.")?;
        // Se mira el guardado, no el que se mostró: es el que se va a borrar.
        if found.validity() != Validity::Expired {
            return Err("Solo se pueden eliminar certificados caducados.".into());
        }
        // SAFETY: certificado de este almacén; la función libera una copia, por eso se le da una suya.
        let ok = unsafe { CertDeleteCertificateFromStore(CertDuplicateCertificateContext(found.0)) } != 0;
        if ok { Ok(()) } else { Err(format!("Windows no permitió eliminarlo: {}", std::io::Error::last_os_error())) }
    }

    pub(crate) fn certificates(&self) -> Vec<Certificate> {
        let mut out = Vec::new();
        if self.0.is_null() {
            return out;
        }
        let mut cert: *mut CERT_CONTEXT = ptr::null_mut();
        loop {
            // SAFETY: almacén abierto; la enumeración libera el anterior, así que se guarda una copia.
            cert = unsafe { CertEnumCertificatesInStore(self.0, cert) };
            if cert.is_null() {
                return out;
            }
            // SAFETY: certificado vivo.
            out.push(unsafe { Certificate::copy(cert) });
        }
    }
}

/// Certificados personales con clave privada y propósito de no repudio, los únicos que valen para firmar documentos.
///
/// # Errors
///
/// Si Windows no puede abrir el almacén.
pub fn personal() -> Result<Vec<Certificate>, String> {
    let store = Store::personal()?;
    let mut list = store.certificates();
    list.retain(|c| c.has_key() && c.is_non_repudiation());
    sort(&mut list);
    Ok(list)
}

/// Todos los certificados instalados en la cuenta del usuario, valgan o no para firmar.
///
/// # Errors
///
/// Si Windows no puede abrir el almacén.
pub fn installed() -> Result<Vec<Certificate>, String> {
    let mut list = Store::personal()?.certificates();
    sort(&mut list);
    Ok(list)
}

/// Elimina de la cuenta del usuario un certificado caducado. No toca la tarjeta ni la clave.
///
/// # Errors
///
/// Si no ha caducado, ya no está o Windows no lo permite.
pub fn delete_expired(cert: &Certificate) -> Result<(), String> {
    Store::personal()?.delete_expired(cert)
}

/// Certificados de un archivo PFX. Se abren solo en memoria: no se instalan en el equipo.
///
/// # Errors
///
/// Si el archivo está dañado o la contraseña no es correcta.
pub fn from_pfx(data: &[u8], password: &str) -> Result<Vec<Certificate>, String> {
    let mut data = data.to_vec();
    let len = u32::try_from(data.len()).map_err(|_| "El certificado es demasiado grande.")?;
    let blob = CRYPT_INTEGER_BLOB { cbData: len, pbData: data.as_mut_ptr() };
    // SAFETY: datos y contraseña vivos durante la llamada.
    let store = Store(unsafe {
        PFXImportCertStore(&blob, wide(password).as_ptr(), PKCS12_NO_PERSIST_KEY | PKCS12_ALWAYS_CNG_KSP)
    });
    if store.0.is_null() {
        return Err("El archivo PFX está dañado o su contraseña no es correcta.".into());
    }
    // El archivo suele traer también los de sus emisores, que no firman.
    let mut list = store.certificates();
    list.retain(Certificate::has_key);
    sort(&mut list);
    Ok(list)
}

/// Certificados que acompañan a una firma.
pub fn in_message(message: &[u8]) -> Vec<Certificate> {
    message_store(message).certificates()
}

fn message_store(message: &[u8]) -> Store {
    if message.is_empty() {
        return Store(ptr::null_mut());
    }
    // SAFETY: mensaje vivo con su tamaño real.
    Store(unsafe { CryptGetMessageCertificates(ENCODING, 0, 0, message.as_ptr(), message.len() as u32) })
}

impl Certificate {
    /// # Safety
    /// `cert` debe ser un certificado abierto.
    pub unsafe fn copy(cert: *const CERT_CONTEXT) -> Self {
        // SAFETY: lo garantiza quien llama.
        Self(unsafe { CertDuplicateCertificateContext(cert) })
    }

    /// Abre un certificado codificado.
    pub fn from_der(data: &[u8]) -> Option<Self> {
        // SAFETY: datos vivos con su tamaño real; Windows guarda su propia copia.
        let cert = unsafe { CertCreateCertificateContext(ENCODING, data.as_ptr(), u32::try_from(data.len()).ok()?) };
        (!cert.is_null()).then_some(Self(cert))
    }

    /// Toma posesión de un certificado que Windows acaba de entregar.
    ///
    /// # Safety
    /// `cert` debe estar abierto y nadie más debe liberarlo.
    pub unsafe fn own(cert: *const CERT_CONTEXT) -> Self {
        Self(cert)
    }

    /// Algoritmo con que el emisor firmó el certificado.
    pub fn algorithm(&self) -> String {
        // SAFETY: certificado vivo; el identificador termina en NUL y vive con él.
        let oid = unsafe { std::ffi::CStr::from_ptr((*(*self.0).pCertInfo).SignatureAlgorithm.pszObjId.cast()) };
        let oid = oid.to_string_lossy();
        let name = match &*oid {
            "1.2.840.113549.1.1.5" => "SHA1withRSA",
            "1.2.840.113549.1.1.11" => "SHA256withRSA",
            "1.2.840.113549.1.1.12" => "SHA384withRSA",
            "1.2.840.113549.1.1.13" => "SHA512withRSA",
            "1.2.840.10045.4.3.2" => "SHA256withECDSA",
            "1.2.840.10045.4.3.3" => "SHA384withECDSA",
            other => other,
        };
        name.to_owned()
    }

    /// Si estaba vigente en una fecha.
    pub fn is_valid_at(&self, time: i64) -> bool {
        // SAFETY: certificado vivo.
        let info = unsafe { &*(*self.0).pCertInfo };
        (seconds(&info.NotBefore)..=seconds(&info.NotAfter)).contains(&time)
    }

    /// Si hay que darle el PIN antes de firmar. Windows lo pide por su cuenta.
    pub fn needs_pin(&self) -> bool {
        false
    }

    /// Entrega el PIN. Aquí no hace nada: véase [`Self::needs_pin`].
    ///
    /// # Errors
    ///
    /// Nunca en Windows.
    pub fn unlock(&self, _: &str) -> Result<(), String> {
        Ok(())
    }

    pub fn as_ptr(&self) -> *const CERT_CONTEXT {
        self.0
    }

    fn name_of(&self, flags: u32) -> String {
        let mut buf = [0u16; 512];
        // SAFETY: certificado vivo y búfer con su tamaño real.
        let len = unsafe {
            let size = buf.len() as u32;
            CertGetNameStringW(self.0, CERT_NAME_SIMPLE_DISPLAY_TYPE, flags, ptr::null(), buf.as_mut_ptr(), size)
        };
        String::from_utf16_lossy(&buf[..(len as usize).saturating_sub(1)])
    }

    /// Nombre de la persona o entidad.
    pub fn name(&self) -> String {
        self.name_of(0)
    }

    pub fn issuer(&self) -> String {
        self.name_of(CERT_NAME_ISSUER_FLAG)
    }

    pub fn encoded(&self) -> &[u8] {
        // SAFETY: Windows mantiene el certificado codificado mientras el contexto vive.
        unsafe { std::slice::from_raw_parts((*self.0).pbCertEncoded, (*self.0).cbCertEncoded as usize) }
    }

    /// Vigencia: desde y hasta.
    pub fn period(&self) -> (String, String) {
        // SAFETY: certificado vivo.
        let info = unsafe { &*(*self.0).pCertInfo };
        let text = |t: &FILETIME| Moment::from_seconds(seconds(t)).map_or_else(String::new, |m| m.text());
        (text(&info.NotBefore), text(&info.NotAfter))
    }

    /// Segundos que faltan para que caduque; negativo si ya caducó.
    pub fn seconds_left(&self) -> i64 {
        // SAFETY: certificado vivo.
        let end = unsafe { seconds(&(*(*self.0).pCertInfo).NotAfter) };
        end - SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
    }

    /// Número de serie en hexadecimal.
    pub fn serial(&self) -> String {
        // SAFETY: certificado vivo; Windows guarda el número del byte menor al mayor.
        let bytes = unsafe {
            let serial = &(*(*self.0).pCertInfo).SerialNumber;
            std::slice::from_raw_parts(serial.pbData, serial.cbData as usize)
        };
        bytes.iter().rev().map(|b| format!("{b:02X}")).collect()
    }

    /// Huella SHA-1, que identifica al certificado en este equipo.
    pub fn thumbprint(&self) -> String {
        let (mut hash, mut len) = ([0u8; 20], 20);
        // SAFETY: certificado vivo y búfer con su tamaño real.
        let ok = unsafe {
            CertGetCertificateContextProperty(self.0, CERT_SHA1_HASH_PROP_ID, hash.as_mut_ptr().cast(), &mut len)
        } != 0;
        if ok { hash.iter().map(|b| format!("{b:02X}")).collect() } else { String::new() }
    }

    pub fn validity(&self) -> Validity {
        // SAFETY: certificado vivo; con hora nula se usa la actual.
        match unsafe { CertVerifyTimeValidity(ptr::null(), (*self.0).pCertInfo) } {
            0 => Validity::Current,
            n if n < 0 => Validity::NotYet,
            _ => Validity::Expired,
        }
    }

    fn has_key(&self) -> bool {
        // Guardada en el equipo o la tarjeta, o abierta en memoria desde un archivo.
        [CERT_KEY_PROV_INFO_PROP_ID, CERT_KEY_CONTEXT_PROP_ID, CERT_NCRYPT_KEY_HANDLE_PROP_ID].iter().any(|&id| {
            let mut len = 0;
            // SAFETY: certificado vivo; con el búfer nulo solo se consulta el tamaño.
            unsafe { CertGetCertificateContextProperty(self.0, id, ptr::null_mut(), &mut len) != 0 }
        })
    }

    /// Dónde está la clave, según el programa que la guarda. No abre la clave ni pide el PIN.
    pub fn key_place(&self) -> KeyPlace {
        if !self.has_key() {
            return KeyPlace::Missing;
        }
        let mut len = 0;
        // SAFETY: certificado vivo; con el búfer nulo solo se consulta el tamaño.
        unsafe { CertGetCertificateContextProperty(self.0, CERT_KEY_PROV_INFO_PROP_ID, ptr::null_mut(), &mut len) };
        // Enteros de 64 bits: la estructura que se recibe necesita esa alineación.
        let mut buf = vec![0u64; (len as usize).div_ceil(8)];
        if len < size_of::<CRYPT_KEY_PROV_INFO>() as u32 {
            return KeyPlace::Computer;
        }
        // SAFETY: búfer alineado y con su tamaño real; el nombre apunta dentro de él y termina en NUL.
        let name = unsafe {
            let data = buf.as_mut_ptr().cast();
            if CertGetCertificateContextProperty(self.0, CERT_KEY_PROV_INFO_PROP_ID, data, &mut len) == 0 {
                return KeyPlace::Computer;
            }
            let name = (*data.cast::<CRYPT_KEY_PROV_INFO>()).pwszProvName;
            if name.is_null() {
                return KeyPlace::Computer;
            }
            let end = (0..).take_while(|&i| *name.add(i) != 0).count();
            String::from_utf16_lossy(std::slice::from_raw_parts(name, end))
        };
        let is_computer = name.is_empty() || name.starts_with("Microsoft") && !name.contains("Smart Card");
        if is_computer { KeyPlace::Computer } else { KeyPlace::Device }
    }

    /// Para qué se emitió.
    pub fn uses(&self) -> String {
        let usage = self.usage();
        let ciphers = CERT_KEY_ENCIPHERMENT_KEY_USAGE | CERT_DATA_ENCIPHERMENT_KEY_USAGE;
        let names = [
            (CERT_NON_REPUDIATION_KEY_USAGE, "Firma de documentos"),
            (CERT_DIGITAL_SIGNATURE_KEY_USAGE, "Autenticación"),
            (ciphers, "Cifrado"),
        ];
        let names: Vec<&str> = names.iter().filter(|(bit, _)| usage & bit != 0).map(|(_, name)| *name).collect();
        if names.is_empty() { "Sin especificar".into() } else { names.join(", ") }
    }

    /// Un dato del titular, por su identificador; vacío si no lo lleva.
    fn subject(&self, oid: &std::ffi::CStr) -> String {
        let mut buf = [0u16; 512];
        // SAFETY: certificado e identificador vivos, y búfer con su tamaño real.
        let len = unsafe {
            let size = buf.len() as u32;
            CertGetNameStringW(self.0, CERT_NAME_ATTR_TYPE, 0, oid.as_ptr().cast(), buf.as_mut_ptr(), size)
        };
        String::from_utf16_lossy(&buf[..(len as usize).saturating_sub(1)])
    }

    /// Número de documento del titular.
    pub fn document(&self) -> String {
        self.subject(c"2.5.4.5")
    }

    /// Entidad a la que pertenece el titular.
    pub fn organization(&self) -> String {
        self.subject(c"2.5.4.10")
    }

    fn usage(&self) -> u32 {
        let mut usage = 0u8;
        // SAFETY: certificado vivo; se pide un solo byte.
        let ok = unsafe { CertGetIntendedKeyUsage(X509_ASN_ENCODING, (*self.0).pCertInfo, &mut usage, 1) } != 0;
        if ok { u32::from(usage) } else { 0 }
    }

    /// Si vale para firmar documentos.
    pub fn is_non_repudiation(&self) -> bool {
        self.usage() & CERT_NON_REPUDIATION_KEY_USAGE != 0
    }

    /// Usa la cadena de confianza, que solo vale durante `f`.
    fn with_chain<R>(&self, message: &[u8], flags: u32, f: impl FnOnce(&CERT_CHAIN_CONTEXT) -> R) -> Option<R> {
        /// Tiempo máximo para todas las consultas, en milisegundos.
        const TIMEOUT: u32 = 20_000;
        let para = CERT_CHAIN_PARA {
            cbSize: size_of::<CERT_CHAIN_PARA>() as u32,
            dwUrlRetrievalTimeout: TIMEOUT,
            ..Default::default()
        };
        let store = message_store(message);
        let mut chain: *mut CERT_CHAIN_CONTEXT = ptr::null_mut();
        // SAFETY: certificado vivo y estructuras locales; la cadena se libera una vez, después de usarla.
        unsafe {
            let found = CertGetCertificateChain(
                ptr::null_mut(),
                self.0,
                ptr::null(),
                store.0,
                &para,
                flags,
                ptr::null(),
                &mut chain,
            ) != 0;
            let result = chain.as_ref().filter(|_| found).map(f);
            if !chain.is_null() {
                CertFreeCertificateChain(chain);
            }
            result
        }
    }

    /// Emisores que Windows conoce, sin la entidad raíz: viajan con la firma para comprobarla en otro equipo.
    pub fn issuers(&self) -> Vec<Self> {
        self.chain(&[]).into_iter().skip(1).filter(|c| !c.is_root()).collect()
    }

    /// Este certificado y sus emisores, hasta donde se conocen; los que faltan se buscan en `message`.
    pub fn chain(&self, message: &[u8]) -> Vec<Self> {
        self.with_chain(message, CERT_CHAIN_CACHE_ONLY_URL_RETRIEVAL, |chain| {
            // SAFETY: Windows garantiza los contadores y sus listas mientras la cadena vive.
            unsafe {
                let Some(simple) = chain.rgpChain.as_ref().and_then(|c| c.as_ref()) else { return Vec::new() };
                std::slice::from_raw_parts(simple.rgpElement, simple.cElement as usize)
                    .iter()
                    .filter_map(|e| e.as_ref())
                    .map(|e| Self::copy(e.pCertContext))
                    .collect()
            }
        })
        .filter(|list| !list.is_empty())
        .unwrap_or_else(|| vec![self.clone()])
    }

    pub fn is_root(&self) -> bool {
        // SAFETY: certificado vivo; los nombres codificados siguen vivos con él.
        unsafe {
            let info = &*(*self.0).pCertInfo;
            let bytes = |b: &CRYPT_INTEGER_BLOB| std::slice::from_raw_parts(b.pbData, b.cbData as usize);
            bytes(&info.Subject) == bytes(&info.Issuer)
        }
    }

    /// Si Windows confía en la entidad raíz de la cadena.
    pub fn is_trusted(&self, message: &[u8]) -> bool {
        self.with_chain(message, CERT_CHAIN_CACHE_ONLY_URL_RETRIEVAL, |chain| {
            chain.TrustStatus.dwErrorStatus & (CERT_TRUST_IS_UNTRUSTED_ROOT | CERT_TRUST_IS_PARTIAL_CHAIN) == 0
        })
        .unwrap_or(false)
    }

    /// Pregunta por Internet si el certificado, o alguno de sus emisores, fue anulado. Puede tardar varios segundos.
    pub fn revocation(&self) -> Revocation {
        self.ask_revocation(&[], CERT_CHAIN_REVOCATION_CHECK_CHAIN_EXCLUDE_ROOT)
    }

    /// Como [`Self::revocation`], pero solo de este certificado, que viene en `message`.
    pub fn own_revocation(&self, message: &[u8]) -> Revocation {
        self.ask_revocation(message, CERT_CHAIN_REVOCATION_CHECK_END_CERT)
    }

    fn ask_revocation(&self, message: &[u8], scope: u32) -> Revocation {
        self.with_chain(message, scope | CERT_CHAIN_REVOCATION_ACCUMULATIVE_TIMEOUT, |chain| {
            let status = chain.TrustStatus.dwErrorStatus;
            if status & CERT_TRUST_IS_REVOKED != 0 {
                Revocation::Revoked
            } else if status & (CERT_TRUST_REVOCATION_STATUS_UNKNOWN | CERT_TRUST_IS_OFFLINE_REVOCATION) != 0 {
                Revocation::Unavailable
            } else {
                Revocation::Good
            }
        })
        .unwrap_or(Revocation::Unavailable)
    }
}

/// Certificado de prueba, que se abre solo en memoria.
#[cfg(test)]
pub fn test_certificate() -> Certificate {
    let list = from_pfx(include_bytes!("../../tests/fixtures/firma-prueba.pfx"), "prueba").expect("se abre");
    list.into_iter().find(|c| c.name().contains("Persona")).expect("está la persona de prueba")
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Security::Cryptography::{
        CERT_STORE_ADD_ALWAYS, CERT_STORE_PROV_MEMORY, CertAddCertificateContextToStore, CertOpenStore,
    };

    #[test]
    fn deletes_only_expired_certificates() {
        // Un almacén en memoria: la prueba no toca los certificados del equipo.
        // SAFETY: almacén propio, que se cierra una vez.
        let store = Store(unsafe { CertOpenStore(CERT_STORE_PROV_MEMORY, 0, 0, 0, ptr::null()) });
        let old = Certificate::from_der(include_bytes!("../../tests/fixtures/caducado.cer")).expect("se abre");
        let current = test_certificate();
        for cert in [&old, &current] {
            // SAFETY: almacén y certificado vivos.
            let ok =
                unsafe { CertAddCertificateContextToStore(store.0, cert.0, CERT_STORE_ADD_ALWAYS, ptr::null_mut()) };
            assert_ne!(ok, 0, "se añade");
        }
        assert_eq!(old.validity(), Validity::Expired);
        assert!(store.delete_expired(&current).is_err(), "el vigente no se elimina");
        assert_eq!(store.certificates().len(), 2);
        store.delete_expired(&old).expect("el caducado se elimina");
        let left = store.certificates();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].encoded(), current.encoded());
        assert!(store.delete_expired(&old).is_err(), "ya no está");
    }

    #[test]
    fn counts_the_time_left() {
        // El de prueba caduca en diciembre de 2126.
        let cert = test_certificate();
        assert_eq!(cert.validity(), Validity::Current);
        let end = 2126 - i64::from(Moment::now().year);
        let years = cert.seconds_left() / (365 * 86_400);
        assert!((end - 1..=end + 1).contains(&years), "quedan {years} años y se esperaban {end}");
    }
}
