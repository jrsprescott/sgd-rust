//! Tarjetas y tokens por PKCS#11, la interfaz que ofrecen los fabricantes en todos los sistemas.
//!
//! No hay una ruta común para los controladores, así que se buscan por su nombre donde los dejan los instaladores.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use cryptoki::context::{CInitializeArgs, CInitializeFlags, Pkcs11};
use cryptoki::error::{Error, RvError};
use cryptoki::mechanism::Mechanism;
use cryptoki::object::{Attribute, AttributeType, CertificateType, ObjectClass, ObjectHandle};
use cryptoki::session::{Session, UserType};
use cryptoki::slot::Slot;
use cryptoki::types::AuthPin;

use crate::cert::{Certificate, Key, KeyKind, KeyPlace};
use crate::der::{der, sha256};
use crate::sign::SignError;

/// Una tarjeta o token conectado.
pub struct Token {
    pub reader: String,
    pub certificates: Vec<Certificate>,
}

/// Controladores ya cargados. No se descargan: algunos fallan si se inician dos veces.
static DRIVERS: Mutex<Vec<(PathBuf, Pkcs11)>> = Mutex::new(Vec::new());

/// Dónde instalan sus controladores los fabricantes en macOS.
const FOLDERS: [&str; 5] = ["/usr/local/lib", "/Library", "/Applications", "/opt", "/usr/lib"];

/// Si el archivo parece un controlador PKCS#11.
fn is_driver(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let is_library = [".dylib", ".so"].iter().any(|e| name.ends_with(e));
    // `cryptoid` es el de los tokens Longmai; `idplug` y `idprotect`, los del DNI electrónico.
    is_library && ["pkcs11", "p11", "cryptoki", "cryptoid", "idplug", "idprotect"].iter().any(|w| name.contains(w))
}

fn search(folder: &Path, depth: usize, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        // El tipo no sigue los enlaces: así no se dan vueltas ni se carga dos veces lo mismo.
        let Ok(kind) = entry.file_type() else { continue };
        let path = entry.path();
        if kind.is_dir() && depth > 0 {
            search(&path, depth - 1, found);
        } else if kind.is_file() && is_driver(&path) {
            found.push(path);
        }
    }
}

/// Controladores instalados. `SGD_PKCS11` indica uno que esté en otro sitio.
fn installed() -> Vec<PathBuf> {
    /// Los que van dentro de una aplicación están en `App.app/Contents/Frameworks` o similar.
    const DEPTH: usize = 4;
    if let Some(path) = std::env::var_os("SGD_PKCS11") {
        return vec![path.into()];
    }
    let mut found = Vec::new();
    if cfg!(target_os = "macos") {
        FOLDERS.iter().for_each(|f| search(Path::new(f), DEPTH, &mut found));
    }
    found
}

fn drivers() -> MutexGuard<'static, Vec<(PathBuf, Pkcs11)>> {
    let mut drivers = DRIVERS.lock().unwrap_or_else(PoisonError::into_inner);
    for path in installed() {
        if drivers.iter().any(|(p, _)| *p == path) {
            continue;
        }
        // Uno para otro procesador, u otro programa con un nombre parecido, simplemente no se usa.
        let Ok(driver) = Pkcs11::new(&path) else { continue };
        match driver.initialize(CInitializeArgs::new(CInitializeFlags::OS_LOCKING_OK)) {
            Ok(()) | Err(Error::Pkcs11(RvError::CryptokiAlreadyInitialized, _)) => drivers.push((path, driver)),
            Err(_) => {}
        }
    }
    drivers
}

/// Si hay algún controlador que se pueda usar.
pub fn has_driver() -> bool {
    !drivers().is_empty()
}

/// Tarjetas y tokens conectados, con los certificados que dejan ver sin PIN.
pub fn tokens() -> Vec<Token> {
    let mut out = Vec::new();
    for (_, driver) in drivers().iter() {
        for slot in driver.get_slots_with_initialized_token().unwrap_or_default() {
            let info = driver.get_token_info(slot);
            let reader = info.map_or_else(|_| "Token".into(), |i| i.label().trim().to_owned());
            out.push(Token { reader, certificates: read(driver, slot).unwrap_or_default() });
        }
    }
    out
}

pub fn certificates() -> Vec<Certificate> {
    tokens().into_iter().flat_map(|t| t.certificates).collect()
}

fn read(driver: &Pkcs11, slot: Slot) -> Result<Vec<Certificate>, Error> {
    let session = driver.open_ro_session(slot)?;
    let wanted = [Attribute::Class(ObjectClass::CERTIFICATE), Attribute::CertificateType(CertificateType::X_509)];
    let mut out = Vec::new();
    for object in session.find_objects(&wanted)? {
        let (mut value, mut id) = (Vec::new(), Vec::new());
        for attribute in session.get_attributes(object, &[AttributeType::Value, AttributeType::Id])? {
            match attribute {
                Attribute::Value(v) => value = v,
                Attribute::Id(v) => id = v,
                _ => {}
            }
        }
        let Some(cert) = Certificate::from_der(&value) else { continue };
        // Los de los emisores también están en la tarjeta, pero no firman.
        if !cert.is_non_repudiation() && cert.uses() == "Sin especificar" {
            continue;
        }
        let key = TokenKey { driver: driver.clone(), slot, id, kind: cert.key_kind(), open: Mutex::new(None) };
        out.push(cert.with_key(Arc::new(key)));
    }
    Ok(out)
}

/// Clave guardada en la tarjeta. El PIN se conserva solo mientras se usa el certificado, para firmar varios documentos.
struct TokenKey {
    driver: Pkcs11,
    slot: Slot,
    id: Vec<u8>,
    kind: KeyKind,
    open: Mutex<Option<(Session, AuthPin)>>,
}

impl TokenKey {
    fn opened(&self) -> MutexGuard<'_, Option<(Session, AuthPin)>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn find(&self, session: &Session) -> Result<ObjectHandle, Error> {
        let wanted = [Attribute::Class(ObjectClass::PRIVATE_KEY), Attribute::Id(self.id.clone())];
        session.find_objects(&wanted)?.first().copied().ok_or(Error::InvalidValue)
    }

    fn try_sign(&self, session: &Session, pin: &AuthPin, data: &[u8]) -> Result<Vec<u8>, Error> {
        let key = self.find(session)?;
        let asks_always = session.get_attributes(key, &[AttributeType::AlwaysAuthenticate]).unwrap_or_default();
        if asks_always.contains(&Attribute::AlwaysAuthenticate(true)) {
            // El DNI pide el PIN en cada firma: hay que darlo entre el inicio y los datos.
            let mechanism = if self.kind == KeyKind::Rsa { Mechanism::Sha256RsaPkcs } else { Mechanism::EcdsaSha256 };
            session.sign_init(&mechanism, key)?;
            session.login(UserType::ContextSpecific, Some(pin))?;
            session.sign_update(data)?;
            return session.sign_final();
        }
        let hash = sha256(&[data]);
        if self.kind != KeyKind::Rsa {
            return session.sign(&Mechanism::Ecdsa, key, &hash);
        }
        // Con la huella ya hecha funciona hasta en los tokens antiguos.
        const PREFIX: [u8; 19] = [0x30, 0x31, 0x30, 13, 6, 9, 0x60, 0x86, 0x48, 1, 0x65, 3, 4, 2, 1, 5, 0, 4, 32];
        session.sign(&Mechanism::RsaPkcs, key, &[&PREFIX[..], &hash].concat())
    }
}

impl Key for TokenKey {
    fn place(&self) -> KeyPlace {
        KeyPlace::Device
    }

    fn needs_pin(&self) -> bool {
        self.opened().is_none()
    }

    fn unlock(&self, pin: &str) -> Result<(), String> {
        let pin = AuthPin::new(pin.into());
        let session = self.driver.open_ro_session(self.slot).map_err(|e| explained(&e))?;
        match session.login(UserType::User, Some(&pin)) {
            Ok(()) | Err(Error::Pkcs11(RvError::UserAlreadyLoggedIn, _)) => {}
            Err(e) => return Err(explained(&e)),
        }
        *self.opened() = Some((session, pin));
        Ok(())
    }

    fn sign(&self, data: &[u8]) -> Result<Vec<u8>, SignError> {
        let mut open = self.opened();
        let (session, pin) = open.as_ref().ok_or_else(|| SignError::Key("Falta escribir el PIN.".into()))?;
        match self.try_sign(session, pin, data) {
            Ok(signature) if self.kind == KeyKind::Rsa => Ok(signature),
            Ok(signature) => Ok(pair(&signature)),
            Err(e) => {
                // La siguiente vez se vuelve a pedir el PIN: reintentar con uno malo bloquea la tarjeta.
                *open = None;
                Err(SignError::Key(explained(&e)))
            }
        }
    }
}

/// Escribe en DER los dos números de una firma de curva elíptica, que la tarjeta entrega seguidos.
fn pair(signature: &[u8]) -> Vec<u8> {
    let number = |half: &[u8]| {
        let start = half.iter().position(|&b| b != 0).unwrap_or(half.len().saturating_sub(1));
        let half = &half[start..];
        // Sin este cero sería negativo.
        let sign: &[u8] = if half.first().is_some_and(|&b| b > 127) { &[0] } else { &[] };
        der(2, &[sign, half].concat())
    };
    let (r, s) = signature.split_at(signature.len() / 2);
    der(0x30, &[number(r), number(s)].concat())
}

fn explained(error: &Error) -> String {
    let Error::Pkcs11(code, _) = error else { return "La tarjeta o el token no respondió.".into() };
    match code {
        RvError::PinIncorrect | RvError::PinInvalid | RvError::PinLenRange => {
            "El PIN no es correcto. Cuidado: tras varios intentos se bloquea.".into()
        }
        RvError::PinLocked => "El PIN está bloqueado. Debe desbloquearlo la entidad que emitió el certificado.".into(),
        RvError::TokenNotPresent | RvError::DeviceRemoved | RvError::SessionHandleInvalid => {
            "No se encontró la tarjeta. Revisa que el DNI o el token esté bien conectado.".into()
        }
        RvError::FunctionCanceled => "Se canceló el PIN.".into(),
        other => format!("La tarjeta o el token no pudo firmar ({other:?})."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_drivers_by_name() {
        for name in ["libcryptoide_pkcs11.dylib", "opensc-pkcs11.so", "libIDPlugPKCS11.dylib"] {
            assert!(is_driver(Path::new(name)), "{name}");
        }
        assert!(!is_driver(Path::new("libssl.dylib")) && !is_driver(Path::new("pkcs11.txt")));
    }

    #[test]
    #[ignore = "necesita SGD_PKCS11 con un controlador"]
    fn loads_a_real_driver() {
        assert!(has_driver(), "el controlador carga");
        for (_, driver) in drivers().iter() {
            let info = driver.get_library_info().expect("se identifica");
            println!("{} | {}", info.manufacturer_id(), info.library_description());
        }
        // Sin nombres: solo cuántos hay.
        println!("{:?}", tokens().iter().map(|t| t.certificates.len()).collect::<Vec<_>>());
    }

    #[test]
    fn writes_elliptic_signatures() {
        assert_eq!(pair(&[0, 0x80, 0, 5]), [0x30, 7, 2, 2, 0, 0x80, 2, 1, 5]);
        assert_eq!(pair(&[0, 0, 0, 1]), [0x30, 6, 2, 1, 0, 2, 1, 1]);
    }
}
