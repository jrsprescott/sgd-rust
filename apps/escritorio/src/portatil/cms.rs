//! Mensaje criptográfico de la firma (PKCS#7), leído y escrito sin depender del sistema.

use ring::digest;

use crate::cert::{Certificate, Hash, KeyKind};
use crate::clock::{self, Moment};
use crate::der::{der, read_der, sha256};
use crate::sign::SignError;

const SEQUENCE: u8 = 0x30;
const SET: u8 = 0x31;
const OID: u8 = 0x06;
const OCTETS: u8 = 0x04;
const INTEGER: u8 = 0x02;

const DATA: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 1, 7, 1];
const SIGNED_DATA: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 1, 7, 2];
const STAMP_INFO: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 1, 9, 16, 1, 4];
const CONTENT_TYPE: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 1, 9, 3];
const MESSAGE_DIGEST: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 1, 9, 4];
const SIGNING_TIME: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 1, 9, 5];
const SIGNING_CERTIFICATE: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 1, 9, 16, 2, 47];
const TIME_STAMP: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 1, 9, 16, 2, 14];
const SHA1: &[u8] = &[0x2B, 0x0E, 3, 2, 26];
const SHA2: &[u8] = &[0x60, 0x86, 0x48, 1, 0x65, 3, 4, 2];
const RSA: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 1, 1, 1];
const RSA_PSS: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 1, 1, 10];
const ECDSA_SHA256: &[u8] = &[0x2A, 0x86, 0x48, 0xCE, 0x3D, 4, 3, 2];

/// Etiqueta, contenido y el elemento entero.
type Item<'a> = (u8, &'a [u8], &'a [u8]);

fn items(mut data: &[u8]) -> Option<Vec<Item<'_>>> {
    let mut out = Vec::new();
    while !data.is_empty() {
        let (tag, content, rest) = read_der(data)?;
        out.push((tag, content, &data[..data.len() - rest.len()]));
        data = rest;
    }
    Some(out)
}

/// Contenido de un único elemento con esa etiqueta.
fn inside(data: &[u8], tag: u8) -> Option<&[u8]> {
    read_der(data).filter(|e| e.0 == tag).map(|e| e.1)
}

/// Identificador y primer valor de cada atributo.
fn attributes(data: &[u8]) -> Option<Vec<(&[u8], &[u8])>> {
    let read = |(_, content, _): (u8, _, _)| match items(content)?[..] {
        [(OID, oid, _), (SET, values, _)] => {
            let (_, _, rest) = read_der(values)?;
            Some((oid, &values[..values.len() - rest.len()]))
        }
        _ => None,
    };
    items(data)?.into_iter().map(read).collect()
}

/// Mensaje firmado, con las partes que hacen falta para comprobarlo.
struct Message<'a> {
    /// Lo que va antes de los firmantes, para volver a escribirlo.
    head: &'a [u8],
    /// Clase y contenido firmado, si va dentro.
    kind: &'a [u8],
    content: Option<&'a [u8]>,
    certificates: &'a [u8],
    signer: Signer<'a>,
}

/// El primer firmante, que en un PDF es el único.
struct Signer<'a> {
    /// Lo que va antes de los atributos sin firmar.
    head: &'a [u8],
    id: (u8, &'a [u8]),
    hash: Option<Hash>,
    signed: Option<&'a [u8]>,
    algorithm: &'a [u8],
    signature: &'a [u8],
    unsigned: &'a [u8],
}

fn hash_of(algorithm: &[u8]) -> Option<Hash> {
    match inside(algorithm, OID)? {
        SHA1 => Some(Hash::Sha1),
        oid => match oid.strip_prefix(SHA2)? {
            [1] => Some(Hash::Sha256),
            [2] => Some(Hash::Sha384),
            [3] => Some(Hash::Sha512),
            _ => None,
        },
    }
}

impl<'a> Message<'a> {
    fn open(data: &'a [u8]) -> Option<Self> {
        let outer = items(inside(data, SEQUENCE)?)?;
        let [(OID, SIGNED_DATA, _), (0xA0, wrapped, _)] = outer[..] else { return None };
        let body = inside(wrapped, SEQUENCE)?;
        let parts = items(body)?;
        let &(SEQUENCE, wrapped, _) = parts.get(2)? else { return None };
        let content = items(wrapped)?;
        let &(OID, kind, _) = content.first()? else { return None };
        let certificates = parts.iter().find(|p| p.0 == 0xA0).map_or(&[][..], |p| p.1);
        let &(SET, signers, whole) = parts.last()? else { return None };
        Some(Self {
            head: &body[..body.len() - whole.len()],
            kind,
            content: content.get(1).and_then(|c| inside(c.1, OCTETS)),
            certificates,
            signer: Signer::open(inside(signers, SEQUENCE)?)?,
        })
    }

    fn certificates(&self) -> Vec<Certificate> {
        let list = items(self.certificates).unwrap_or_default();
        list.into_iter().filter_map(|c| Certificate::from_der(c.2)).collect()
    }

    /// El certificado de quien firmó, entre los que acompañan al mensaje.
    fn author(&self) -> Option<Certificate> {
        let (SEQUENCE, id) = self.signer.id else { return None };
        let (_, serial, _) = read_der(read_der(id)?.2)?;
        let issuer = &id[..id.len() - read_der(id)?.2.len()];
        self.certificates().into_iter().find(|c| c.identity() == (issuer, serial))
    }

    /// Si `author` firmó exactamente `parts`.
    fn is_intact(&self, author: &Certificate, parts: &[&[u8]]) -> bool {
        let signer = &self.signer;
        let Some(hash) = signer.hash else { return false };
        let is_pss = inside(signer.algorithm, OID) == Some(RSA_PSS);
        let Some(signed) = signer.signed else {
            // Sin atributos se firma directamente el contenido.
            return author.verifies(hash, is_pss, &parts.concat(), signer.signature);
        };
        let mut context = digest::Context::new(match hash {
            Hash::Sha1 => &digest::SHA1_FOR_LEGACY_USE_ONLY,
            Hash::Sha256 => &digest::SHA256,
            Hash::Sha384 => &digest::SHA384,
            Hash::Sha512 => &digest::SHA512,
        });
        parts.iter().for_each(|p| context.update(p));
        let expected = context.finish();
        let list = attributes(signed).unwrap_or_default();
        let value = |oid: &[u8]| list.iter().find(|a| a.0 == oid).map(|a| a.1);
        value(MESSAGE_DIGEST).and_then(|v| inside(v, OCTETS)) == Some(expected.as_ref())
            && value(CONTENT_TYPE).and_then(|v| inside(v, OID)) == Some(self.kind)
            && author.verifies(hash, is_pss, &der(SET, signed), signer.signature)
    }
}

impl<'a> Signer<'a> {
    fn open(body: &'a [u8]) -> Option<Self> {
        let parts = items(body)?;
        let mut rest = parts.iter().skip(1).copied().peekable();
        let id = rest.next()?;
        let hash = rest.next()?;
        let signed = rest.next_if(|p| p.0 == 0xA0);
        let algorithm = rest.next()?;
        let signature = rest.next().filter(|p| p.0 == OCTETS)?;
        let unsigned = rest.next().filter(|p| p.0 == 0xA1);
        Some(Self {
            head: &body[..body.len() - unsigned.map_or(0, |u| u.2.len())],
            id: (id.0, id.1),
            hash: hash_of(hash.1),
            signed: signed.map(|s| s.1),
            algorithm: algorithm.1,
            signature: signature.1,
            unsigned: unsigned.map_or(&[], |u| u.1),
        })
    }
}

/// Certificados que acompañan a un mensaje.
pub(crate) fn certificates(message: &[u8]) -> Vec<Certificate> {
    Message::open(message).map(|m| m.certificates()).unwrap_or_default()
}

/// Firma los trozos con la clave del certificado.
///
/// # Errors
///
/// Si falta el PIN o la clave no responde.
pub fn sign(cert: &Certificate, _owner: isize, parts: &[&[u8]], _room: usize) -> Result<Vec<u8>, SignError> {
    let key = cert.key().ok_or_else(|| {
        SignError::Key("Este certificado no tiene su clave privada disponible en este equipo.".into())
    })?;
    let null = [5, 0];
    let sha256_id = der(SEQUENCE, &[&der(OID, &[SHA2, &[1]].concat())[..], &null].concat());
    let algorithm = match cert.key_kind() {
        KeyKind::Rsa => der(SEQUENCE, &[&der(OID, RSA)[..], &null].concat()),
        KeyKind::P256 | KeyKind::P384 => der(SEQUENCE, &der(OID, ECDSA_SHA256)),
        KeyKind::Other => return Err(SignError::Key("La clave de este certificado no se puede usar aquí.".into())),
    };
    let attribute = |oid: &[u8], value: &[u8]| der(SEQUENCE, &[der(OID, oid), der(SET, value)].concat());
    // Identifica el certificado dentro de lo firmado, para que no se pueda cambiar por otro (RFC 5035).
    let own = der(SEQUENCE, &der(SEQUENCE, &der(SEQUENCE, &der(OCTETS, &sha256(&[cert.encoded()])))));
    let time = der(0x17, format!("{}Z", Moment::utc().format("yyMMddHHmmss")).as_bytes());
    let mut attributes = [
        attribute(CONTENT_TYPE, &der(OID, DATA)),
        attribute(SIGNING_TIME, &time),
        attribute(MESSAGE_DIGEST, &der(OCTETS, &sha256(parts))),
        attribute(SIGNING_CERTIFICATE, &own),
    ];
    // Un conjunto DER va ordenado por sus bytes.
    attributes.sort();
    let signed = attributes.concat();
    let signature = key.sign(&der(SET, &signed))?;
    let (issuer, serial) = cert.identity();
    let signer = [
        der(INTEGER, &[1]),
        der(SEQUENCE, &[issuer, &der(INTEGER, serial)].concat()),
        sha256_id.clone(),
        der(0xA0, &signed),
        algorithm,
        der(OCTETS, &signature),
    ];
    let mut included: Vec<Vec<u8>> =
        std::iter::once(cert).chain(&cert.issuers()).map(|c| c.encoded().to_vec()).collect();
    included.sort();
    let body = [
        der(INTEGER, &[1]),
        der(SET, &sha256_id),
        der(SEQUENCE, &der(OID, DATA)),
        der(0xA0, &included.concat()),
        der(SET, &der(SEQUENCE, &signer.concat())),
    ];
    Ok(wrap(&body.concat()))
}

fn wrap(body: &[u8]) -> Vec<u8> {
    der(SEQUENCE, &[der(OID, SIGNED_DATA), der(0xA0, &der(SEQUENCE, body))].concat())
}

/// El valor de la firma, que es lo que certifica un sello de tiempo.
pub fn signature(signed: &[u8]) -> Option<Vec<u8>> {
    Some(Message::open(signed)?.signer.signature.to_vec())
}

/// Añade un atributo sin firmar a un mensaje.
pub fn attach(signed: &[u8], attribute: &[u8]) -> Option<Vec<u8>> {
    let message = Message::open(signed)?;
    let unsigned = der(0xA1, &[message.signer.unsigned, attribute].concat());
    let signer = der(SEQUENCE, &[message.signer.head, &unsigned].concat());
    Some(wrap(&[message.head, &der(SET, &signer)].concat()))
}

/// Comprueba la firma de `parts`. Devuelve quién firmó y si lo firmado no cambió, o `None` si no se puede leer.
pub fn check(signed: &[u8], parts: [&[u8]; 2]) -> Option<(Certificate, bool)> {
    // El hueco reservado en el PDF se rellena con ceros.
    let (_, _, rest) = read_der(signed)?;
    let message = Message::open(&signed[..signed.len() - rest.len()])?;
    let author = message.author()?;
    let is_intact = message.is_intact(&author, &parts);
    Some((author, is_intact))
}

/// Comprueba un sello sobre `data`. Devuelve la hora que certifica y el número al azar que contestó.
pub fn check_token(token: &[u8], data: &[u8]) -> Option<(Moment, Vec<u8>)> {
    let message = Message::open(token).filter(|m| m.kind == STAMP_INFO)?;
    let content = message.content?;
    if !message.is_intact(&message.author()?, &[content]) {
        return None;
    }
    let info = items(inside(content, SEQUENCE)?)?;
    let imprint = items(info.get(2)?.1)?;
    let [(SEQUENCE, algorithm, _), (OCTETS, stamped, _)] = imprint[..] else { return None };
    if hash_of(algorithm)? != Hash::Sha256 || stamped != sha256(&[data]) {
        return None;
    }
    let &(0x18, time, _) = info.get(4)? else { return None };
    let time = std::str::from_utf8(time).ok()?.strip_suffix('Z')?;
    let digits = time.split_once('.').map_or(time, |(whole, _)| whole);
    let nonce = info[5..].iter().find(|i| i.0 == INTEGER).map_or_else(Vec::new, |i| i.1.to_vec());
    Some((Moment::from_seconds(clock::seconds(digits)?)?, nonce))
}

/// Hora certificada por un servicio de sellos, si la firma lleva uno válido.
pub fn stamped_time(signed: &[u8]) -> Option<Moment> {
    let (_, _, rest) = read_der(signed)?;
    let message = Message::open(&signed[..signed.len() - rest.len()])?;
    let token = attributes(message.signer.unsigned)?.into_iter().find(|a| a.0 == TIME_STAMP)?.1;
    Some(check_token(token, message.signer.signature)?.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_and_detects_changes() {
        let cert = crate::cert::test_certificate();
        let signed = sign(&cert, 0, &[b"hola", b" mundo"], 0).expect("firma");
        let (author, is_intact) = check(&signed, [b"hola", b" mundo"]).expect("se lee");
        assert!(is_intact && author.encoded() == cert.encoded());
        assert!(check(&signed, [b"hola", b" Mundo"]).is_some_and(|c| !c.1));
        let padded = [&signed[..], &[0; 40]].concat();
        assert!(check(&padded, [b"hola mundo", b""]).is_some_and(|c| c.1), "con el relleno del PDF");
        assert!(check(&signed[..signed.len() - 1], [b"hola", b" mundo"]).is_none());
        assert_eq!(stamped_time(&signed), None);
    }

    #[test]
    #[ignore = "deja un PDF en SGD_SALIDA para comprobarlo con otro programa"]
    fn leaves_a_signed_pdf() {
        use crate::{config::Config, sign};
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("recursos/FirmaPe");
        let config = Config::load(&root).expect("se lee");
        let job = sign::Job::new(&config, &config.styles[0], crate::cert::test_certificate()).expect("se prepara");
        let signed = sign::sign(include_bytes!("../../tests/fixtures/basico.pdf"), &job).expect("firma");
        std::fs::write(std::env::var_os("SGD_SALIDA").expect("SGD_SALIDA"), signed).expect("se escribe");
    }

    #[test]
    fn attaches_without_breaking_the_signature() {
        let signed = sign(&crate::cert::test_certificate(), 0, &[b"hola"], 0).expect("firma");
        let extra = der(SEQUENCE, &[der(OID, TIME_STAMP), der(SET, &der(SEQUENCE, b""))].concat());
        let longer = attach(&signed, &extra).expect("se añade");
        assert!(longer.len() > signed.len() && check(&longer, [b"hola", b""]).is_some_and(|c| c.1));
        assert_eq!(signature(&longer), signature(&signed));
        assert_eq!(stamped_time(&longer), None, "un sello vacío no vale");
    }
}
