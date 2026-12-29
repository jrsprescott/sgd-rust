//! Mensaje criptográfico de la firma (PKCS#7) y su sello de tiempo (RFC 3161).

use std::ffi::c_void;
use std::ptr;

use windows_sys::Win32::Foundation::{ERROR_CANCELLED, GetLastError};
use windows_sys::Win32::Security::Cryptography::{
    CERT_CONTEXT, CMSG_CTRL_ADD_SIGNER_UNAUTH_ATTR, CMSG_CTRL_ADD_SIGNER_UNAUTH_ATTR_PARA, CMSG_ENCODED_MESSAGE,
    CMSG_ENCRYPTED_DIGEST, CMSG_SIGNER_UNAUTH_ATTR_PARAM, CRYPT_ACQUIRE_ALLOW_NCRYPT_KEY_FLAG,
    CRYPT_ACQUIRE_CACHE_FLAG, CRYPT_ACQUIRE_WINDOW_HANDLE_FLAG, CRYPT_ATTRIBUTE, CRYPT_ATTRIBUTES, CRYPT_INTEGER_BLOB,
    CRYPT_SIGN_MESSAGE_PARA, CRYPT_TIMESTAMP_CONTEXT, CRYPT_VERIFY_MESSAGE_PARA, CertCloseStore,
    CertFreeCertificateContext, CryptAcquireCertificatePrivateKey, CryptMemFree, CryptMsgClose, CryptMsgControl,
    CryptMsgGetParam, CryptMsgOpenToDecode, CryptMsgUpdate, CryptSignMessage, CryptVerifyDetachedMessageSignature,
    CryptVerifyTimeStampSignature,
};

use crate::cert::{Certificate, ENCODING, seconds};
use crate::clock::Moment;
use crate::der::{der, sha256};
use crate::sign::SignError;

/// Pide a Windows que firme los trozos. Es cuando se escribe el PIN, sobre la ventana `owner`.
///
/// # Errors
///
/// Si se cancela el PIN o la clave no responde.
pub fn sign(cert: &Certificate, owner: isize, parts: &[&[u8]], room: usize) -> Result<Vec<u8>, SignError> {
    // Identifica el certificado dentro de lo firmado, para que no se pueda cambiar por otro (RFC 5035).
    let mut id = der(0x30, &der(0x30, &der(0x30, &der(0x04, &sha256(&[cert.encoded()])))));
    let mut id = CRYPT_INTEGER_BLOB { cbData: id.len() as u32, pbData: id.as_mut_ptr() };
    let mut time = der(0x17, format!("{}Z", Moment::utc().format("yyMMddHHmmss")).as_bytes());
    let mut time = CRYPT_INTEGER_BLOB { cbData: time.len() as u32, pbData: time.as_mut_ptr() };
    let (mut id_oid, mut time_oid) = (*b"1.2.840.113549.1.9.16.2.47\0", *b"1.2.840.113549.1.9.5\0");
    let mut attributes = [
        CRYPT_ATTRIBUTE { pszObjId: id_oid.as_mut_ptr(), cValue: 1, rgValue: &mut id },
        CRYPT_ATTRIBUTE { pszObjId: time_oid.as_mut_ptr(), cValue: 1, rgValue: &mut time },
    ];
    let mut algorithm = *b"2.16.840.1.101.3.4.2.1\0";
    let issuers = cert.issuers();
    let mut included: Vec<*mut CERT_CONTEXT> =
        std::iter::once(cert).chain(&issuers).map(|c| c.as_ptr().cast_mut()).collect();
    let mut para = CRYPT_SIGN_MESSAGE_PARA {
        cbSize: size_of::<CRYPT_SIGN_MESSAGE_PARA>() as u32,
        dwMsgEncodingType: ENCODING,
        pSigningCert: cert.as_ptr(),
        cMsgCert: included.len() as u32,
        rgpMsgCert: included.as_mut_ptr(),
        cAuthAttr: attributes.len() as u32,
        rgAuthAttr: attributes.as_mut_ptr(),
        ..Default::default()
    };
    para.HashAlgorithm.pszObjId = algorithm.as_mut_ptr();
    let pointers: Vec<*const u8> = parts.iter().map(|p| p.as_ptr()).collect();
    let lengths: Vec<u32> = parts
        .iter()
        .map(|p| u32::try_from(p.len()))
        .collect::<Result<_, _>>()
        .map_err(|_| "El documento es demasiado grande para firmarlo.")?;
    let mut out = vec![0u8; room * 2];
    let mut len = out.len() as u32;
    // SAFETY: todas las estructuras y los trozos viven hasta el final de la llamada, y el búfer declara su tamaño real.
    // La clave queda guardada en el propio certificado, así que en un lote se abre una sola vez.
    let ok = unsafe {
        let owner = owner as *mut c_void;
        let (mut key, mut spec, mut must_free) = (0, 0, 0);
        let flags = CRYPT_ACQUIRE_CACHE_FLAG
            | CRYPT_ACQUIRE_ALLOW_NCRYPT_KEY_FLAG
            | if owner.is_null() { 0 } else { CRYPT_ACQUIRE_WINDOW_HANDLE_FLAG };
        let window = if owner.is_null() { ptr::null() } else { (&raw const owner).cast() };
        CryptAcquireCertificatePrivateKey(cert.as_ptr(), flags, window, &mut key, &mut spec, &mut must_free) != 0
            && CryptSignMessage(
                &para,
                1,
                parts.len() as u32,
                pointers.as_ptr(),
                lengths.as_ptr(),
                out.as_mut_ptr(),
                &mut len,
            ) != 0
    };
    if !ok {
        // SAFETY: lee el error del hilo.
        return Err(SignError::Key(explained(unsafe { GetLastError() })));
    }
    out.truncate(len as usize);
    Ok(out)
}

fn explained(code: u32) -> String {
    /// `ERROR_CANCELLED` como resultado de COM.
    const CANCELLED: u32 = 0x8007_0000 | ERROR_CANCELLED;
    match code {
        ERROR_CANCELLED | CANCELLED | 0x8009_0036 | 0x8010_006E | 0x8010_0002 => "Se canceló el PIN.".into(),
        0x8010_006B => "El PIN no es correcto. Cuidado: tras varios intentos se bloquea.".into(),
        0x8010_006C => "El PIN está bloqueado. Debe desbloquearlo la entidad que emitió el certificado.".into(),
        0x8010_0069 | 0x8010_000C | 0x8010_0017 | 0x8010_002E => {
            "No se encontró la tarjeta. Revisa el lector y que el DNI esté bien insertado.".into()
        }
        0x8009_000D | 0x8009_0016 | 0x8009_200B => {
            "Este certificado no tiene su clave privada disponible en este equipo.".into()
        }
        0x8009_0008 => "El programa de este certificado no admite SHA-256; actualízalo para poder firmar.".into(),
        _ => format!("Windows no pudo firmar (código {code:#010X})."),
    }
}

/// Mensaje abierto por Windows.
struct Message(*mut c_void);

impl Drop for Message {
    fn drop(&mut self) {
        // SAFETY: mensaje propio, que se cierra una vez.
        unsafe { CryptMsgClose(self.0) };
    }
}

impl Message {
    fn open(data: &[u8]) -> Option<Self> {
        // SAFETY: los datos se leen con su tamaño real; el mensaje se cierra al salir.
        unsafe {
            let message = CryptMsgOpenToDecode(ENCODING, 0, 0, 0, ptr::null(), ptr::null());
            if message.is_null() {
                return None;
            }
            let message = Self(message);
            (CryptMsgUpdate(message.0, data.as_ptr(), u32::try_from(data.len()).ok()?, 1) != 0).then_some(message)
        }
    }

    /// Dato del mensaje, alineado para las estructuras de Windows.
    fn param(&self, kind: u32) -> Option<(Vec<u64>, usize)> {
        let mut len = 0;
        // SAFETY: la primera llamada informa el tamaño y la segunda recibe un búfer que lo cubre.
        unsafe {
            if CryptMsgGetParam(self.0, kind, 0, ptr::null_mut(), &mut len) == 0 {
                return None;
            }
            let mut out = vec![0u64; (len as usize).div_ceil(8)];
            (CryptMsgGetParam(self.0, kind, 0, out.as_mut_ptr().cast(), &mut len) != 0).then_some((out, len as usize))
        }
    }

    fn bytes(&self, kind: u32) -> Option<Vec<u8>> {
        let (data, len) = self.param(kind)?;
        Some(data.iter().flat_map(|n| n.to_ne_bytes()).take(len).collect())
    }
}

/// El valor de la firma, que es lo que certifica un sello de tiempo.
pub fn signature(signed: &[u8]) -> Option<Vec<u8>> {
    Message::open(signed)?.bytes(CMSG_ENCRYPTED_DIGEST)
}

/// Añade un atributo sin firmar a un mensaje.
pub fn attach(signed: &[u8], attribute: &[u8]) -> Option<Vec<u8>> {
    let (message, mut attribute) = (Message::open(signed)?, attribute.to_vec());
    let para = CMSG_CTRL_ADD_SIGNER_UNAUTH_ATTR_PARA {
        cbSize: size_of::<CMSG_CTRL_ADD_SIGNER_UNAUTH_ATTR_PARA>() as u32,
        dwSignerIndex: 0,
        blob: CRYPT_INTEGER_BLOB { cbData: attribute.len() as u32, pbData: attribute.as_mut_ptr() },
    };
    // SAFETY: mensaje abierto y atributo vivo durante la llamada.
    let ok = unsafe { CryptMsgControl(message.0, 0, CMSG_CTRL_ADD_SIGNER_UNAUTH_ATTR, (&raw const para).cast()) } != 0;
    ok.then(|| message.bytes(CMSG_ENCODED_MESSAGE)).flatten()
}

/// Comprueba la firma de `parts`. Devuelve quién firmó y si lo firmado no cambió, o `None` si no se puede leer.
pub fn check(signed: &[u8], parts: [&[u8]; 2]) -> Option<(Certificate, bool)> {
    let pointers = parts.map(<[u8]>::as_ptr);
    let lengths = [u32::try_from(parts[0].len()).ok()?, u32::try_from(parts[1].len()).ok()?];
    let para = CRYPT_VERIFY_MESSAGE_PARA {
        cbSize: size_of::<CRYPT_VERIFY_MESSAGE_PARA>() as u32,
        dwMsgAndCertEncodingType: ENCODING,
        ..Default::default()
    };
    let mut cert: *mut CERT_CONTEXT = ptr::null_mut();
    // SAFETY: los punteros y longitudes describen trozos vivos; el certificado devuelto pasa a ser propio.
    unsafe {
        let is_intact = CryptVerifyDetachedMessageSignature(
            &para,
            0,
            signed.as_ptr(),
            u32::try_from(signed.len()).ok()?,
            2,
            pointers.as_ptr(),
            lengths.as_ptr(),
            &mut cert,
        ) != 0;
        (!cert.is_null()).then(|| (Certificate::own(cert), is_intact))
    }
}

/// Comprueba un sello sobre `data`. Devuelve la hora que certifica y el número al azar que contestó.
pub fn check_token(token: &[u8], data: &[u8]) -> Option<(Moment, Vec<u8>)> {
    let mut context: *mut CRYPT_TIMESTAMP_CONTEXT = ptr::null_mut();
    let (mut signer, mut store) = (ptr::null_mut(), ptr::null_mut());
    // SAFETY: datos vivos con su tamaño real; lo que Windows devuelve se libera una vez.
    unsafe {
        let ok = CryptVerifyTimeStampSignature(
            token.as_ptr(),
            u32::try_from(token.len()).ok()?,
            data.as_ptr(),
            u32::try_from(data.len()).ok()?,
            ptr::null_mut(),
            &mut context,
            &mut signer,
            &mut store,
        ) != 0;
        let info = context.as_ref().filter(|_| ok).and_then(|c| c.pTimeStamp.as_ref());
        let result = info.and_then(|i| {
            let nonce = match i.Nonce.cbData {
                0 => Vec::new(),
                n => std::slice::from_raw_parts(i.Nonce.pbData, n as usize).to_vec(),
            };
            // Windows lo guarda del byte menor al mayor.
            let nonce = nonce.into_iter().rev().collect();
            Some((Moment::from_seconds(seconds(&i.ftTime))?, nonce))
        });
        if !context.is_null() {
            CryptMemFree(context.cast());
        }
        if !signer.is_null() {
            CertFreeCertificateContext(signer);
        }
        if !store.is_null() {
            CertCloseStore(store, 0);
        }
        result
    }
}

/// Hora certificada por un servicio de sellos, si la firma lleva uno válido.
pub fn stamped_time(signed: &[u8]) -> Option<Moment> {
    const OID: &[u8] = b"1.2.840.113549.1.9.16.2.14";
    let message = Message::open(signed)?;
    let signature = message.bytes(CMSG_ENCRYPTED_DIGEST)?;
    let (data, _) = message.param(CMSG_SIGNER_UNAUTH_ATTR_PARAM)?;
    // SAFETY: Windows llenó el búfer, alineado, con esta estructura; sus punteros apuntan dentro de él.
    let token = unsafe {
        let list = &*data.as_ptr().cast::<CRYPT_ATTRIBUTES>();
        std::slice::from_raw_parts(list.rgAttr, list.cAttr as usize)
            .iter()
            .find(|a| a.cValue > 0 && std::ffi::CStr::from_ptr(a.pszObjId.cast()).to_bytes() == OID)
            .map(|a| std::slice::from_raw_parts((*a.rgValue).pbData, (*a.rgValue).cbData as usize))?
    };
    Some(check_token(token, &signature)?.0)
}
