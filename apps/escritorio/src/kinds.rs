//! Lo que se sabe de un certificado, igual en todos los sistemas.

use std::cmp::Reverse;

use crate::cert::Certificate;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Validity {
    Current,
    Expired,
    NotYet,
}

/// Resultado de preguntar a la entidad emisora si anuló el certificado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Revocation {
    Good,
    Revoked,
    /// Sin conexión o la entidad no respondió: no significa que sea válido.
    Unavailable,
}

/// Dónde está la clave privada de un certificado instalado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyPlace {
    Computer,
    /// Tarjeta o token de un fabricante.
    Device,
    Missing,
}

/// Primero los vigentes y, entre los de una persona, el que caduca más tarde.
pub fn sort(list: &mut [Certificate]) {
    list.sort_by_cached_key(|c| (c.validity() != Validity::Current, c.name(), Reverse(c.seconds_left())));
}
