//! Certificados sin depender del sistema. La clave nunca pasa por aquí: firma la tarjeta, el token o el Llavero.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use ring::{digest, signature};
use x509_parser::certificate::X509Certificate;
use x509_parser::extensions::{DistributionPointName, GeneralName, ParsedExtension};
use x509_parser::prelude::FromDer;
use x509_parser::revocation_list::CertificateRevocationList;
use x509_parser::x509::X509Name;

use crate::clock::Moment;
pub use crate::kinds::{KeyPlace, Revocation, Validity, sort};
use crate::sign::SignError;
use crate::{cms, http};

/// Clave privada de un certificado.
pub(crate) trait Key: Send + Sync {
    fn place(&self) -> KeyPlace;

    /// Firma `data` con SHA-256, en el formato que lleva un mensaje CMS.
    fn sign(&self, data: &[u8]) -> Result<Vec<u8>, SignError>;

    fn needs_pin(&self) -> bool {
        false
    }

    fn unlock(&self, _pin: &str) -> Result<(), String> {
        Ok(())
    }
}

/// Clase de clave pública.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyKind {
    Rsa,
    P256,
    P384,
    Other,
}

struct Inner {
    encoded: Vec<u8>,
    /// Nombres del titular y del emisor, codificados: así se comparan.
    subject: Vec<u8>,
    issuer: Vec<u8>,
    name: String,
    issuer_name: String,
    document: String,
    organization: String,
    serial: Vec<u8>,
    from: i64,
    to: i64,
    algorithm: String,
    /// Bits de uso, con el primero en el bit 0.
    usage: u16,
    key_kind: KeyKind,
    public_key: Vec<u8>,
    body: Vec<u8>,
    signature: Vec<u8>,
    revocation_lists: Vec<String>,
    issuer_urls: Vec<String>,
    key: Option<Arc<dyn Key>>,
}

/// Certificado abierto, que se puede compartir entre hilos.
#[derive(Clone)]
pub struct Certificate(Arc<Inner>);

impl fmt::Debug for Certificate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Sin el nombre: es un dato personal.
        f.write_str("Certificate(…)")
    }
}

const SIGNATURE: u16 = 1;
const NON_REPUDIATION: u16 = 1 << 1;
const CIPHERS: u16 = 1 << 2 | 1 << 3;

/// Emisores conocidos: los de la lista oficial de confianza y los descargados.
static KNOWN: RwLock<Vec<Certificate>> = RwLock::new(Vec::new());

/// Recuerda certificados de emisores, para completar las rutas de certificación.
pub fn learn(certs: Vec<Certificate>) {
    // Una lista a medio añadir sigue siendo una lista de certificados válidos.
    let mut known = KNOWN.write().unwrap_or_else(PoisonError::into_inner);
    for cert in certs {
        if !known.iter().any(|k| k.encoded() == cert.encoded()) {
            known.push(cert);
        }
    }
}

/// Certificados con clave privada y propósito de no repudio, los únicos que valen para firmar documentos.
///
/// # Errors
///
/// Si no se pueden leer los del sistema.
pub fn personal() -> Result<Vec<Certificate>, String> {
    let mut list = installed()?;
    for cert in super::token::certificates() {
        // Uno que también está en el Llavero se usa desde allí: el sistema pide el PIN.
        if !list.iter().any(|c| c.encoded() == cert.encoded()) {
            list.push(cert);
        }
    }
    list.retain(|c| c.0.key.is_some() && c.is_non_repudiation());
    sort(&mut list);
    Ok(list)
}

/// Los certificados con clave que guarda el sistema, valgan o no para firmar.
///
/// # Errors
///
/// Si no se pueden leer.
pub fn installed() -> Result<Vec<Certificate>, String> {
    #[cfg(target_os = "macos")]
    let mut list = super::keychain::certificates()?;
    #[cfg(not(target_os = "macos"))]
    let mut list = Vec::new();
    sort(&mut list);
    Ok(list)
}

/// En este sistema los certificados se eliminan desde su propio programa.
///
/// # Errors
///
/// Siempre.
pub fn delete_expired(_: &Certificate) -> Result<(), String> {
    Err("Elimínelo desde «Acceso a Llaveros».".into())
}

/// En este sistema un archivo PFX se instala con doble clic, y después aparece entre los certificados.
///
/// # Errors
///
/// Siempre.
pub fn from_pfx(_: &[u8], _: &str) -> Result<Vec<Certificate>, String> {
    Err("Instale el archivo con doble clic para usarlo.".into())
}

/// Certificados que acompañan a una firma.
pub fn in_message(message: &[u8]) -> Vec<Certificate> {
    cms::certificates(message)
}

fn text(name: &X509Name<'_>, oid: &str) -> String {
    name.iter_attributes()
        .find(|a| a.attr_type().to_id_string() == oid)
        .map(|a| match a.as_str() {
            Ok(text) => text.to_owned(),
            // BMPString: letras de 16 bits.
            Err(_) if a.attr_value().tag().0 == 30 => {
                let units: Vec<u16> = a.as_slice().as_chunks::<2>().0.iter().map(|p| u16::from_be_bytes(*p)).collect();
                String::from_utf16_lossy(&units)
            }
            Err(_) => a.as_slice().iter().map(|&b| char::from(b)).collect(),
        })
        .unwrap_or_default()
}

/// Nombre para mostrar: el común o, si falta, la unidad o la entidad.
fn display(name: &X509Name<'_>) -> String {
    ["2.5.4.3", "2.5.4.11", "2.5.4.10"].iter().map(|oid| text(name, oid)).find(|t| !t.is_empty()).unwrap_or_default()
}

fn web_address(name: &GeneralName<'_>) -> Option<String> {
    match name {
        GeneralName::URI(url) if url.starts_with("http://") || url.starts_with("https://") => Some((*url).to_owned()),
        _ => None,
    }
}

impl Certificate {
    /// Abre un certificado codificado.
    pub fn from_der(data: &[u8]) -> Option<Self> {
        let (rest, cert) = X509Certificate::from_der(data).ok()?;
        let body = &cert.tbs_certificate;
        let algorithm = match cert.signature_algorithm.algorithm.to_id_string().as_str() {
            "1.2.840.113549.1.1.5" => "SHA1withRSA".to_owned(),
            "1.2.840.113549.1.1.11" => "SHA256withRSA".to_owned(),
            "1.2.840.113549.1.1.12" => "SHA384withRSA".to_owned(),
            "1.2.840.113549.1.1.13" => "SHA512withRSA".to_owned(),
            "1.2.840.10045.4.3.2" => "SHA256withECDSA".to_owned(),
            "1.2.840.10045.4.3.3" => "SHA384withECDSA".to_owned(),
            other => other.to_owned(),
        };
        let info = body.public_key();
        let curve = || info.algorithm.parameters.as_ref().and_then(|p| p.as_oid().ok()).map(|o| o.to_id_string());
        let key_kind = match info.algorithm.algorithm.to_id_string().as_str() {
            "1.2.840.113549.1.1.1" => KeyKind::Rsa,
            "1.2.840.10045.2.1" => match curve().as_deref() {
                Some("1.2.840.10045.3.1.7") => KeyKind::P256,
                Some("1.3.132.0.34") => KeyKind::P384,
                _ => KeyKind::Other,
            },
            _ => KeyKind::Other,
        };
        let (mut revocation_lists, mut issuer_urls) = (Vec::new(), Vec::new());
        for extension in body.extensions() {
            match extension.parsed_extension() {
                ParsedExtension::CRLDistributionPoints(points) => {
                    for point in points.iter() {
                        if let Some(DistributionPointName::FullName(names)) = &point.distribution_point {
                            revocation_lists.extend(names.iter().filter_map(web_address));
                        }
                    }
                }
                ParsedExtension::AuthorityInfoAccess(access) => {
                    let issuers =
                        access.accessdescs.iter().filter(|a| a.access_method.to_id_string() == "1.3.6.1.5.5.7.48.2");
                    issuer_urls.extend(issuers.filter_map(|a| web_address(&a.access_location)));
                }
                _ => {}
            }
        }
        Some(Self(Arc::new(Inner {
            encoded: data[..data.len() - rest.len()].to_vec(),
            subject: body.subject().as_raw().to_vec(),
            issuer: body.issuer().as_raw().to_vec(),
            name: display(body.subject()),
            issuer_name: display(body.issuer()),
            document: text(body.subject(), "2.5.4.5"),
            organization: text(body.subject(), "2.5.4.10"),
            serial: body.raw_serial().to_vec(),
            from: body.validity().not_before.timestamp(),
            to: body.validity().not_after.timestamp(),
            algorithm,
            usage: body.key_usage().ok().flatten().map_or(0, |u| u.value.flags),
            key_kind,
            public_key: info.subject_public_key.data.to_vec(),
            body: body.as_ref().to_vec(),
            signature: cert.signature_value.data.to_vec(),
            revocation_lists,
            issuer_urls,
            key: None,
        })))
    }

    /// El mismo certificado, con la clave que firma por él.
    pub(crate) fn with_key(self, key: Arc<dyn Key>) -> Self {
        let inner = Arc::try_unwrap(self.0).unwrap_or_else(|shared| {
            // Alguien más lo tiene abierto: se lee otra vez de sus propios datos, que ya se leyeron bien.
            let copy = Self::from_der(&shared.encoded).map(|c| c.0).and_then(Arc::into_inner);
            copy.expect("un certificado ya leído se vuelve a leer")
        });
        Self(Arc::new(Inner { key: Some(key), ..inner }))
    }

    pub(crate) fn key(&self) -> Option<&dyn Key> {
        self.0.key.as_deref()
    }

    pub(crate) fn key_kind(&self) -> KeyKind {
        self.0.key_kind
    }

    /// Nombre del emisor y número de serie, codificados.
    pub(crate) fn identity(&self) -> (&[u8], &[u8]) {
        (&self.0.issuer, &self.0.serial)
    }

    /// Algoritmo con que el emisor firmó el certificado.
    pub fn algorithm(&self) -> String {
        self.0.algorithm.clone()
    }

    /// Si estaba vigente en una fecha, en segundos desde 1970.
    pub fn is_valid_at(&self, time: i64) -> bool {
        (self.0.from..=self.0.to).contains(&time)
    }

    /// Si hay que darle el PIN antes de firmar.
    pub fn needs_pin(&self) -> bool {
        self.key().is_some_and(Key::needs_pin)
    }

    /// Entrega el PIN a la tarjeta o al token, que queda abierto mientras se use este certificado.
    ///
    /// # Errors
    ///
    /// Si no es correcto, está bloqueado o se retiró la tarjeta.
    pub fn unlock(&self, pin: &str) -> Result<(), String> {
        self.key().map_or(Ok(()), |k| k.unlock(pin))
    }

    /// Nombre de la persona o entidad.
    pub fn name(&self) -> String {
        self.0.name.clone()
    }

    pub fn issuer(&self) -> String {
        self.0.issuer_name.clone()
    }

    pub fn encoded(&self) -> &[u8] {
        &self.0.encoded
    }

    /// Vigencia: desde y hasta.
    pub fn period(&self) -> (String, String) {
        let text = |t| Moment::from_seconds(t).map_or_else(String::new, |m| m.text());
        (text(self.0.from), text(self.0.to))
    }

    /// Segundos que faltan para que caduque; negativo si ya caducó.
    pub fn seconds_left(&self) -> i64 {
        self.0.to - now()
    }

    /// Número de serie en hexadecimal.
    pub fn serial(&self) -> String {
        let bytes = self.0.serial.strip_prefix(&[0]).unwrap_or(&self.0.serial);
        bytes.iter().map(|b| format!("{b:02X}")).collect()
    }

    /// Huella SHA-1, que identifica al certificado.
    pub fn thumbprint(&self) -> String {
        let hash = digest::digest(&digest::SHA1_FOR_LEGACY_USE_ONLY, self.encoded());
        hash.as_ref().iter().map(|b| format!("{b:02X}")).collect()
    }

    pub fn validity(&self) -> Validity {
        match now() {
            n if n < self.0.from => Validity::NotYet,
            n if n > self.0.to => Validity::Expired,
            _ => Validity::Current,
        }
    }

    /// Dónde está la clave.
    pub fn key_place(&self) -> KeyPlace {
        self.key().map_or(KeyPlace::Missing, Key::place)
    }

    /// Para qué se emitió.
    pub fn uses(&self) -> String {
        let names = [(NON_REPUDIATION, "Firma de documentos"), (SIGNATURE, "Autenticación"), (CIPHERS, "Cifrado")];
        let names: Vec<&str> = names.iter().filter(|(bit, _)| self.0.usage & bit != 0).map(|(_, n)| *n).collect();
        if names.is_empty() { "Sin especificar".into() } else { names.join(", ") }
    }

    /// Número de documento del titular.
    pub fn document(&self) -> String {
        self.0.document.clone()
    }

    /// Entidad a la que pertenece el titular.
    pub fn organization(&self) -> String {
        self.0.organization.clone()
    }

    /// Si vale para firmar documentos.
    pub fn is_non_repudiation(&self) -> bool {
        self.0.usage & NON_REPUDIATION != 0
    }

    /// Comprueba una firma hecha con la clave de este certificado. `hash` es la huella que usó.
    pub(crate) fn verifies(&self, hash: Hash, is_pss: bool, data: &[u8], signed: &[u8]) -> bool {
        use signature as s;
        let algorithm: &'static dyn s::VerificationAlgorithm = match (self.0.key_kind, hash, is_pss) {
            (KeyKind::Rsa, Hash::Sha1, false) => &s::RSA_PKCS1_1024_8192_SHA1_FOR_LEGACY_USE_ONLY,
            (KeyKind::Rsa, Hash::Sha256, false) => &s::RSA_PKCS1_1024_8192_SHA256_FOR_LEGACY_USE_ONLY,
            (KeyKind::Rsa, Hash::Sha384, false) => &s::RSA_PKCS1_2048_8192_SHA384,
            (KeyKind::Rsa, Hash::Sha512, false) => &s::RSA_PKCS1_1024_8192_SHA512_FOR_LEGACY_USE_ONLY,
            (KeyKind::Rsa, Hash::Sha256, true) => &s::RSA_PSS_2048_8192_SHA256,
            (KeyKind::Rsa, Hash::Sha384, true) => &s::RSA_PSS_2048_8192_SHA384,
            (KeyKind::Rsa, Hash::Sha512, true) => &s::RSA_PSS_2048_8192_SHA512,
            (KeyKind::P256, Hash::Sha256, _) => &s::ECDSA_P256_SHA256_ASN1,
            (KeyKind::P256, Hash::Sha384, _) => &s::ECDSA_P256_SHA384_ASN1,
            (KeyKind::P384, Hash::Sha256, _) => &s::ECDSA_P384_SHA256_ASN1,
            (KeyKind::P384, Hash::Sha384, _) => &s::ECDSA_P384_SHA384_ASN1,
            _ => return false,
        };
        s::UnparsedPublicKey::new(algorithm, &self.0.public_key).verify(data, signed).is_ok()
    }

    /// Si `issuer` emitió este certificado.
    fn is_issued_by(&self, issuer: &Self) -> bool {
        let Some(hash) = Hash::of_signature(&self.0.algorithm) else { return false };
        self.0.issuer == issuer.0.subject && issuer.verifies(hash, false, &self.0.body, &self.0.signature)
    }

    /// Emisores conocidos, sin la entidad raíz: viajan con la firma para comprobarla en otro equipo.
    pub fn issuers(&self) -> Vec<Self> {
        self.path(&[], Search::Online).into_iter().skip(1).filter(|c| !c.is_root()).collect()
    }

    /// Este certificado y sus emisores, hasta donde se conocen; los que faltan se buscan en `message`.
    pub fn chain(&self, message: &[u8]) -> Vec<Self> {
        self.path(message, Search::Offline)
    }

    fn path(&self, message: &[u8], search: Search) -> Vec<Self> {
        /// Ninguna jerarquía es tan larga; evita dar vueltas entre dos que se firman mutuamente.
        const MAX: usize = 8;
        let extra = in_message(message);
        let mut path = vec![self.clone()];
        while path.len() < MAX {
            let last = &path[path.len() - 1];
            if last.is_root() {
                break;
            }
            let known = || {
                let known = KNOWN.read().unwrap_or_else(PoisonError::into_inner);
                known.iter().find(|c| last.is_issued_by(c)).cloned()
            };
            let found = extra.iter().find(|c| last.is_issued_by(c)).cloned().or_else(known);
            let found = found.or_else(|| if search == Search::Online { last.download_issuer() } else { None });
            let Some(found) = found else { break };
            path.push(found);
        }
        path
    }

    /// Descarga al emisor de donde el propio certificado dice que está.
    fn download_issuer(&self) -> Option<Self> {
        const MAX: usize = 1 << 20;
        let found = self.0.issuer_urls.iter().find_map(|url| {
            let data = http::request(url, "", None, MAX).ok()?;
            // Puede venir solo o dentro de un mensaje con varios.
            let list = Self::from_der(&data).map_or_else(|| in_message(&data), |c| vec![c]);
            list.into_iter().find(|c| self.is_issued_by(c))
        })?;
        learn(vec![found.clone()]);
        Some(found)
    }

    pub fn is_root(&self) -> bool {
        self.0.subject == self.0.issuer
    }

    /// Si el sistema confía en la entidad raíz. Aquí manda solo la lista oficial, que se comprueba aparte.
    pub fn is_trusted(&self, _message: &[u8]) -> bool {
        false
    }

    /// Pregunta por Internet si el certificado, o alguno de sus emisores, fue anulado. Puede tardar varios segundos.
    pub fn revocation(&self) -> Revocation {
        let path = self.path(&[], Search::Online);
        if path.last().is_none_or(|c| !c.is_root()) {
            return Revocation::Unavailable;
        }
        let results: Vec<_> = path.windows(2).map(|pair| pair[0].ask(&pair[1])).collect();
        let has = |r| results.contains(&r);
        if has(Revocation::Revoked) {
            Revocation::Revoked
        } else if has(Revocation::Unavailable) {
            Revocation::Unavailable
        } else {
            Revocation::Good
        }
    }

    /// Como [`Self::revocation`], pero solo de este certificado, que viene en `message`.
    pub fn own_revocation(&self, message: &[u8]) -> Revocation {
        self.path(message, Search::Online).get(1).map_or(Revocation::Unavailable, |issuer| self.ask(issuer))
    }

    /// Busca este certificado en las listas de revocación de su emisor.
    fn ask(&self, issuer: &Self) -> Revocation {
        for url in &self.0.revocation_lists {
            if let Some(is_revoked) = revoked(url, issuer).and_then(|list| list.contains(self)) {
                return if is_revoked { Revocation::Revoked } else { Revocation::Good };
            }
        }
        Revocation::Unavailable
    }
}

/// Si se puede salir a Internet a buscar un emisor que falta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Search {
    Online,
    Offline,
}

/// Huella con que se hizo una firma.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Hash {
    Sha1,
    Sha256,
    Sha384,
    Sha512,
}

impl Hash {
    /// La de un algoritmo como `SHA256withRSA`.
    fn of_signature(name: &str) -> Option<Self> {
        Some(match name.split_once("with")?.0 {
            "SHA1" => Self::Sha1,
            "SHA256" => Self::Sha256,
            "SHA384" => Self::Sha384,
            "SHA512" => Self::Sha512,
            _ => return None,
        })
    }
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// Lista de revocación ya comprobada.
struct RevocationList {
    issuer: Vec<u8>,
    until: i64,
    serials: Vec<Vec<u8>>,
}

impl RevocationList {
    fn open(data: &[u8], issuer: &Certificate) -> Option<Self> {
        let (_, list) = CertificateRevocationList::from_der(data).ok()?;
        let algorithm = match list.signature_algorithm.algorithm.to_id_string().as_str() {
            "1.2.840.113549.1.1.5" => Hash::Sha1,
            "1.2.840.113549.1.1.11" | "1.2.840.10045.4.3.2" => Hash::Sha256,
            "1.2.840.113549.1.1.12" | "1.2.840.10045.4.3.3" => Hash::Sha384,
            "1.2.840.113549.1.1.13" => Hash::Sha512,
            _ => return None,
        };
        let is_genuine = list.issuer().as_raw() == issuer.0.subject
            && issuer.verifies(algorithm, false, list.tbs_cert_list.as_ref(), &list.signature_value.data);
        let until = list.next_update().map_or(i64::MAX, |t| t.timestamp());
        let mut serials: Vec<Vec<u8>> = list.iter_revoked_certificates().map(|r| r.raw_serial().to_vec()).collect();
        serials.sort_unstable();
        (is_genuine && until > now()).then(|| Self { issuer: issuer.0.subject.clone(), until, serials })
    }

    /// `None` si la lista no es del emisor de `cert`.
    fn contains(&self, cert: &Certificate) -> Option<bool> {
        (self.issuer == cert.0.issuer).then(|| self.serials.binary_search(&cert.0.serial).is_ok())
    }
}

/// Descarga una lista de revocación, o usa la que ya se descargó y sigue vigente.
fn revoked(url: &str, issuer: &Certificate) -> Option<Arc<RevocationList>> {
    /// La de una entidad grande pesa varios MB.
    const MAX: usize = 64 << 20;
    static CACHE: Mutex<Option<HashMap<String, Arc<RevocationList>>>> = Mutex::new(None);
    // Un mapa a medio cambiar no puede quedar: cada cambio es una sola inserción.
    let cache = || -> MutexGuard<'_, _> { CACHE.lock().unwrap_or_else(PoisonError::into_inner) };
    let saved = cache().as_ref().and_then(|c| c.get(url).cloned());
    if let Some(list) = saved.filter(|l| l.until > now() && l.issuer == issuer.0.subject) {
        return Some(list);
    }
    let list = Arc::new(RevocationList::open(&http::request(url, "", None, MAX).ok()?, issuer)?);
    cache().get_or_insert_default().insert(url.to_owned(), Arc::clone(&list));
    Some(list)
}

/// Certificado de prueba, con su clave en memoria.
#[cfg(test)]
pub fn test_certificate() -> Certificate {
    use ring::rand::SystemRandom;
    use ring::signature::{RSA_PKCS1_SHA256, RsaKeyPair};

    struct Memory(RsaKeyPair);

    impl Key for Memory {
        fn place(&self) -> KeyPlace {
            KeyPlace::Computer
        }

        fn sign(&self, data: &[u8]) -> Result<Vec<u8>, SignError> {
            let mut out = vec![0; self.0.public().modulus_len()];
            self.0.sign(&RSA_PKCS1_SHA256, &SystemRandom::new(), data, &mut out).expect("firma");
            Ok(out)
        }
    }

    let key = RsaKeyPair::from_pkcs8(include_bytes!("../../tests/fixtures/prueba-clave.der")).expect("se abre");
    let ca = Certificate::from_der(include_bytes!("../../tests/fixtures/prueba-emisor.cer")).expect("se abre");
    learn(vec![ca]);
    let cert = Certificate::from_der(include_bytes!("../../tests/fixtures/prueba.cer")).expect("se abre");
    cert.with_key(Arc::new(Memory(key)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_certificate() {
        let cert = test_certificate();
        assert!(cert.name().contains("Persona") && cert.is_non_repudiation() && !cert.is_root());
        assert_eq!((cert.validity(), cert.key_place()), (Validity::Current, KeyPlace::Computer));
        let old = Certificate::from_der(include_bytes!("../../tests/fixtures/caducado.cer")).expect("se abre");
        assert_eq!((old.validity(), old.key_place()), (Validity::Expired, KeyPlace::Missing));
        assert!(Certificate::from_der(b"nada").is_none());
    }

    #[test]
    fn follows_the_path_to_the_root() {
        let path = test_certificate().chain(&[]);
        assert_eq!(path.len(), 2);
        assert!(path[1].is_root() && path[0].is_issued_by(&path[1]) && !path[1].is_issued_by(&path[0]));
    }

    #[test]
    #[ignore = "usa Internet"]
    fn asks_the_real_authorities() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("recursos/FirmaPe");
        let list = crate::verify::TrustList::load(&root);
        let known = KNOWN.read().expect("sin fallos").clone();
        println!("{} en la lista", list.len());
        for cert in known.iter().filter(|c| c.validity() == Validity::Current && !c.is_root()) {
            let depth = cert.path(&[], Search::Online).len();
            println!("{:?} ruta {depth} listas {} | {}", cert.revocation(), cert.0.revocation_lists.len(), cert.name());
        }
    }

    #[test]
    fn never_says_good_without_an_answer() {
        assert_eq!(test_certificate().revocation(), Revocation::Unavailable);
        assert!(RevocationList::open(b"nada", &test_certificate()).is_none());
    }
}
