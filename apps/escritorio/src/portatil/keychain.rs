//! Certificados del Llavero de macOS y de las tarjetas que el propio sistema reconoce.

use std::sync::Arc;

use security_framework::item::{ItemClass, ItemSearchOptions, Limit, Reference, SearchResult};
use security_framework::key::{Algorithm, SecKey};

use crate::cert::{Certificate, Key, KeyKind, KeyPlace};
use crate::sign::SignError;

/// macOS no encontró nada: no es un error.
const NOT_FOUND: i32 = -25300;

struct KeychainKey {
    key: SecKey,
    kind: KeyKind,
}

impl Key for KeychainKey {
    fn place(&self) -> KeyPlace {
        KeyPlace::Computer
    }

    fn sign(&self, data: &[u8]) -> Result<Vec<u8>, SignError> {
        let algorithm = match self.kind {
            KeyKind::Rsa => Algorithm::RSASignatureMessagePKCS1v15SHA256,
            _ => Algorithm::ECDSASignatureMessageX962SHA256,
        };
        // Aquí es cuando macOS pide el PIN o la contraseña del Llavero.
        self.key.create_signature(algorithm, data).map_err(|e| match e.code() {
            -128 | -2 => SignError::Key("Se canceló el PIN.".into()),
            code => SignError::Key(format!("macOS no pudo firmar (código {code}).")),
        })
    }
}

/// Certificados con clave privada.
///
/// # Errors
///
/// Si macOS no deja leer el Llavero.
pub fn certificates() -> Result<Vec<Certificate>, String> {
    let found = ItemSearchOptions::new().class(ItemClass::identity()).load_refs(true).limit(Limit::All).search();
    let found = match found {
        Ok(found) => found,
        Err(e) if e.code() == NOT_FOUND => return Ok(Vec::new()),
        Err(e) => return Err(format!("macOS no dejó leer el Llavero (código {}).", e.code())),
    };
    let read = |item| {
        let SearchResult::Ref(Reference::Identity(identity)) = item else { return None };
        let cert = Certificate::from_der(&identity.certificate().ok()?.to_der())?;
        let kind = cert.key_kind();
        Some(cert.with_key(Arc::new(KeychainKey { key: identity.private_key().ok()?, kind })))
    };
    Ok(found.into_iter().filter_map(read).collect())
}
