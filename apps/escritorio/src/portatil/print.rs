//! Impresión fuera de Windows: el documento se abre en el programa del sistema, que ya sabe imprimir.

use motor::pdfium::Document;

/// Documento abierto en una impresora. Aquí nunca llega a crearse.
#[derive(Debug)]
pub enum Printer {}

impl Printer {
    /// # Errors
    ///
    /// Siempre: explica cómo imprimir en este sistema.
    pub fn choose(_owner: isize, _count: usize, _title: &str) -> Result<Option<(Self, Vec<usize>)>, String> {
        Err("Para imprimir, abra el documento en Vista Previa y elija Archivo › Imprimir.".into())
    }

    pub fn page(&self, _doc: &Document, _page: usize, _size: (f32, f32)) -> Result<(), String> {
        match *self {}
    }

    pub fn finish(&self) -> Result<(), String> {
        match *self {}
    }
}
