//! Certificados del DNI electrónico o de un token, leídos con el controlador de su fabricante.

use super::token;
pub use crate::dnie::{Card, DRIVERS, Dnie};

/// Lee los certificados de las tarjetas y tokens conectados. Puede tardar varios segundos.
///
/// # Errors
///
/// Si no hay controlador o no hay nada conectado.
pub fn read(_owner: isize) -> Result<Vec<Card>, String> {
    let cards: Vec<Card> = token::tokens()
        .into_iter()
        .map(|t| {
            let mut certificates = t.certificates;
            crate::cert::sort(&mut certificates);
            Card { reader: t.reader, dnie: None, has_driver: true, certificates }
        })
        .collect();
    if !cards.is_empty() {
        return Ok(cards);
    }
    Err(if token::has_driver() {
        "No hay ninguna tarjeta ni token conectado. Conéctelo y pulse «Actualizar».".into()
    } else {
        "No se encontró el controlador del DNI electrónico o del token. Instale el de su fabricante para este sistema \
         y pulse «Actualizar»."
            .into()
    })
}
