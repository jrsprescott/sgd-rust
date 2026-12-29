//! Impresión: cada página se dibuja como imagen y se ajusta al papel.

use std::ptr;

use motor::pdfium::{Document, Purpose};
use motor::wide;
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteDC, GetDeviceCaps, HALFTONE, HDC, HORZRES, LOGPIXELSX,
    LOGPIXELSY, SRCCOPY, SetStretchBltMode, StretchDIBits, VERTRES,
};
use windows_sys::Win32::Storage::Xps::{DOCINFOW, EndDoc, EndPage, StartDocW, StartPage};
use windows_sys::Win32::UI::Controls::Dialogs::{
    PD_NOSELECTION, PD_PAGENUMS, PD_RETURNDC, PD_USEDEVMODECOPIESANDCOLLATE, PRINTDLGW, PrintDlgW,
};

/// Documento abierto en una impresora. Si no se termina, se descarta.
#[derive(Debug)]
pub struct Printer(HDC);

// SAFETY: un contexto de impresora no está ligado a un hilo, y al no poder copiarse solo lo usa uno a la vez.
unsafe impl Send for Printer {}

impl Drop for Printer {
    fn drop(&mut self) {
        // SAFETY: es el único propietario del contexto.
        unsafe { DeleteDC(self.0) };
    }
}

impl Printer {
    /// Muestra el diálogo de Windows. Devuelve la impresora y las páginas elegidas, o `None` si se cancela.
    ///
    /// # Errors
    ///
    /// Si la impresora no acepta el documento.
    pub fn choose(owner: isize, count: usize, title: &str) -> Result<Option<(Self, Vec<usize>)>, String> {
        let last = u16::try_from(count).unwrap_or(u16::MAX);
        let mut dialog = PRINTDLGW {
            lStructSize: size_of::<PRINTDLGW>() as u32,
            hwndOwner: owner as _,
            Flags: PD_RETURNDC | PD_NOSELECTION | PD_USEDEVMODECOPIESANDCOLLATE,
            nFromPage: 1,
            nToPage: last,
            nMinPage: 1,
            nMaxPage: last,
            nCopies: 1,
            ..Default::default()
        };
        // SAFETY: estructura local completa.
        if unsafe { PrintDlgW(&mut dialog) } == 0 || dialog.hDC.is_null() {
            return Ok(None);
        }
        let printer = Self(dialog.hDC);
        let title = wide(title);
        let info = DOCINFOW {
            cbSize: size_of::<DOCINFOW>() as i32,
            lpszDocName: title.as_ptr(),
            lpszOutput: ptr::null(),
            lpszDatatype: ptr::null(),
            fwType: 0,
        };
        // SAFETY: contexto válido y cadenas vivas durante la llamada.
        if unsafe { StartDocW(printer.0, &info) } <= 0 {
            return Err("La impresora no aceptó el documento.".into());
        }
        let pages = if dialog.Flags & PD_PAGENUMS != 0 {
            usize::from(dialog.nFromPage.max(1)) - 1..usize::from(dialog.nToPage).min(count)
        } else {
            0..count
        };
        Ok(Some((printer, pages.collect())))
    }

    /// Imprime una página de `size` puntos a tamaño real, o menor si no cabe.
    pub fn page(&self, doc: &Document, page: usize, size: (f32, f32)) -> Result<(), String> {
        /// Más resolución apenas se nota en papel y multiplica la memoria.
        const MAX_DPI: f64 = 300.0;
        let hdc = self.0;
        // SAFETY: contexto válido.
        let caps = |index: u32| f64::from(unsafe { GetDeviceCaps(hdc, index as i32) });
        let (paper_w, paper_h) = (caps(HORZRES), caps(VERTRES));
        let (dpi_x, dpi_y) = (caps(LOGPIXELSX).max(1.0), caps(LOGPIXELSY).max(1.0));
        let (w, h) = (f64::from(size.0) / 72.0, f64::from(size.1) / 72.0);
        let paper = (paper_w / dpi_x, paper_h / dpi_y);
        // Una hoja apaisada se gira para aprovechar el papel.
        let turn = (w > h) != (paper.0 > paper.1);
        let (across, down) = if turn { (h, w) } else { (w, h) };
        let scale = (paper.0 / across).min(paper.1 / down).min(1.0);
        let dpi = dpi_x.min(dpi_y).min(MAX_DPI) * scale;
        let (pw, ph) = (((w * dpi) as i32).max(1), ((h * dpi) as i32).max(1));
        let mut picture = doc.render(page, pw, ph, Purpose::Print)?;
        if turn {
            let (w, h) = (pw as usize, ph as usize);
            let turned = (0..w * h).map(|i| picture.pixels[(h - 1 - i % h) * w + i / h]).collect();
            picture.pixels = turned;
            (picture.width, picture.height) = (ph, pw);
        }
        let (dest_w, dest_h) = ((across * scale * dpi_x) as i32, (down * scale * dpi_y) as i32);
        let (x, y) = ((paper_w as i32 - dest_w) / 2, (paper_h as i32 - dest_h) / 2);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: picture.width,
                // Negativo: filas de arriba abajo.
                biHeight: -picture.height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: `pixels` tiene ancho por alto píxeles de 32 bits, como describe `info`.
        let ok = unsafe {
            StartPage(hdc) > 0 && {
                SetStretchBltMode(hdc, HALFTONE);
                let lines = StretchDIBits(
                    hdc,
                    x,
                    y,
                    dest_w,
                    dest_h,
                    0,
                    0,
                    picture.width,
                    picture.height,
                    picture.pixels.as_ptr().cast(),
                    &info,
                    DIB_RGB_COLORS,
                    SRCCOPY,
                );
                EndPage(hdc) > 0 && lines > 0
            }
        };
        if ok { Ok(()) } else { Err(format!("Falló la impresión de la página {}.", page + 1)) }
    }

    pub fn finish(&self) -> Result<(), String> {
        // SAFETY: contexto válido con un documento iniciado.
        if unsafe { EndDoc(self.0) } > 0 { Ok(()) } else { Err("No se pudo completar la impresión.".into()) }
    }
}
