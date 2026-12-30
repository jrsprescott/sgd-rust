use std::fmt;

/// Por qué no se pudo cumplir una orden. El texto se le muestra al usuario y se le envía a la web.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    text: String,
    is_network: bool,
}

impl Error {
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into(), is_network: false }
    }

    /// Un documento que no llegó por culpa de la conexión, no del documento.
    pub(crate) fn network(text: impl Into<String>) -> Self {
        Self { text: text.into(), is_network: true }
    }

    pub(crate) fn is_network(&self) -> bool {
        self.is_network
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl std::error::Error for Error {}
