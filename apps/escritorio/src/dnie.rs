//! Versiones del DNI electrónico y lo que se leyó de una tarjeta.

use crate::COMPUTER;
use crate::cert::Certificate;

/// Página de RENIEC con los controladores.
pub const DRIVERS: &str = "https://identidad.reniec.gob.pe/dni-electronico";

/// Versión del DNI electrónico.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dnie {
    V1,
    V2,
    V3,
}

impl Dnie {
    /// Reconoce la tarjeta por su identificación, con las máscaras que registran los controladores de RENIEC.
    #[must_use]
    pub fn from_atr(atr: &[u8]) -> Option<Self> {
        const ANY: u16 = 0x100;
        const V1: [u16; 22] = [
            0x3B, ANY, ANY, 0x00, 0x81, 0x31, 0xFE, 0x45, 0x80, 0xF9, 0xA0, 0x00, 0x00, 0x00, 0x77, 0x01, 0x00, 0x70,
            0x0A, 0x90, 0x00, ANY,
        ];
        // El controlador de esta admite más tarjetas del mismo fabricante; aquí solo interesa la del DNI.
        const V2: [u16; 22] = [
            0x3B, 0xDC, ANY, 0xFF, 0x81, 0x91, 0xFE, 0x1F, 0xC3, 0x80, 0x73, 0xC8, 0x21, 0x13, 0x66, 0x05, 0x03, 0x63,
            0x51, 0x00, 0x02, 0x50,
        ];
        const V3: [u16; 24] = [
            0x3B, 0xDF, 0x96, ANY, 0x81, 0x31, 0xFE, 0x45, 0x80, 0x73, 0x84, 0x21, 0xE0, 0x55, 0x69, 0x78, 0x54, 0x00,
            0x01, 0x83, ANY, 0x90, 0x00, ANY,
        ];
        const V3_CONTACTLESS: [u16; 20] = [
            0x3B, 0x8F, 0x80, 0x01, 0x80, 0x73, 0x84, 0x21, 0xE0, 0x55, 0x69, 0x78, 0x54, 0x00, 0x01, 0x83, 0x0F, 0x90,
            0x00, ANY,
        ];
        let is = |pattern: &[u16]| {
            pattern.len() == atr.len() && pattern.iter().zip(atr).all(|(&p, &b)| p == ANY || p == u16::from(b))
        };
        match () {
            () if is(&V1) => Some(Self::V1),
            () if is(&V2) => Some(Self::V2),
            () if is(&V3) || is(&V3_CONTACTLESS) => Some(Self::V3),
            () => None,
        }
    }

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::V1 => "DNI electrónico versión 1",
            Self::V2 => "DNI electrónico versión 2",
            Self::V3 => "DNI electrónico versión 3",
        }
    }

    /// Cómo se llama su controlador en la página de RENIEC.
    #[must_use]
    pub fn driver(self) -> &'static str {
        match self {
            Self::V1 | Self::V2 => "el controlador para las versiones 1.0 y 2.0 (RENIEC-DNIe.exe)",
            Self::V3 => "el controlador para la versión 3.0 de 64 bits (IDplug Classic)",
        }
    }
}

/// Una tarjeta insertada y lo que se pudo leer de ella.
#[derive(Debug)]
pub struct Card {
    pub reader: String,
    /// Versión, si es un DNI electrónico conocido.
    pub dnie: Option<Dnie>,
    /// Si el sistema tiene registrado un controlador para ella.
    pub has_driver: bool,
    pub certificates: Vec<Certificate>,
}

impl Card {
    /// Por qué no se leyó ningún certificado y qué se puede hacer.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        if !self.certificates.is_empty() {
            return None;
        }
        Some(match (self.dnie, self.has_driver) {
            (Some(dnie), false) => {
                format!(
                    "Es un {}, pero en {COMPUTER} falta {}. Instálelo desde la página de RENIEC.",
                    dnie.name(),
                    dnie.driver()
                )
            }
            (Some(Dnie::V3), true) => "Es un DNI electrónico versión 3, pero no se leyeron sus certificados. Pulse \
                 «Actualizar» y escriba el número CAN, que está impreso en el DNI."
                .into(),
            (Some(dnie), true) => format!(
                "Es un {}, pero no se leyeron sus certificados. Retírelo, vuelva a insertarlo y pulse «Actualizar».",
                dnie.name()
            ),
            (None, false) => format!(
                "No se reconoce la tarjeta y en {COMPUTER} no hay un controlador para ella. Compruebe que el chip esté \
                 bien colocado."
            ),
            (None, true) => "No se encontraron certificados en la tarjeta.".into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_each_dni() {
        let v1 = b"\x3B\xDD\x18\x00\x81\x31\xFE\x45\x80\xF9\xA0\x00\x00\x00\x77\x01\x00\x70\x0A\x90\x00\x8B";
        let v2 = b"\x3B\xDC\x18\xFF\x81\x91\xFE\x1F\xC3\x80\x73\xC8\x21\x13\x66\x05\x03\x63\x51\x00\x02\x50";
        let v3 = b"\x3B\xDF\x96\x00\x81\x31\xFE\x45\x80\x73\x84\x21\xE0\x55\x69\x78\x54\x00\x01\x83\x00\x90\x00\x00";
        assert_eq!(Dnie::from_atr(v1), Some(Dnie::V1));
        assert_eq!(Dnie::from_atr(v2), Some(Dnie::V2));
        assert_eq!(Dnie::from_atr(v3), Some(Dnie::V3));
        assert_eq!(Dnie::from_atr(&v3[..20]), None);
        assert_eq!(Dnie::from_atr(&[]), None);
    }

    #[test]
    fn names_the_missing_driver() {
        let card = |dnie, has_driver| Card { reader: String::new(), dnie, has_driver, certificates: Vec::new() };
        assert!(card(Some(Dnie::V2), false).problem().is_some_and(|t| t.contains("RENIEC-DNIe.exe")));
        assert!(card(Some(Dnie::V3), false).problem().is_some_and(|t| t.contains("IDplug")));
        assert!(card(Some(Dnie::V3), true).problem().is_some_and(|t| t.contains("CAN")));
    }
}
