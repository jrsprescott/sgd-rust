//! PDFium, solo para mostrar, buscar e imprimir páginas. No admite uso concurrente: lo usa un único hilo.

use std::ffi::{CString, c_char, c_int, c_ulong, c_void};
use std::path::Path;
use std::ptr;
use std::rc::Rc;

use crate::wide;

type Handle = *mut c_void;

const BITMAP_BGRX: c_int = 3;
const RENDER_ANNOTATIONS: c_int = 0x01;
const RENDER_PRINTING: c_int = 0x800;
const ERROR_PASSWORD: c_ulong = 4;
/// Píxeles de un dibujo: unos 400 MB.
const MAX_PIXELS: i64 = 100_000_000;
/// Resolución con la que se normalizan coordenadas de página a 0..1.
const SPAN: c_int = 1 << 20;
const NO_LIBRARY: &str = "No se pudo cargar el visor de PDF. Vuelve a instalar el programa.";

/// Carga una biblioteca desde una ruta absoluta, sin buscarla en otras carpetas. No se descarga nunca.
#[cfg(windows)]
fn load(path: &Path) -> Option<*mut c_void> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::LibraryLoader::{
        LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
    };
    let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: ruta terminada en NUL.
    let module = unsafe {
        LoadLibraryExW(path.as_ptr(), ptr::null_mut(), LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32)
    };
    (!module.is_null()).then_some(module)
}

#[cfg(not(windows))]
fn load(path: &Path) -> Option<*mut c_void> {
    // SAFETY: es la biblioteca que acompaña al programa; iniciarla no tiene otros requisitos.
    let library = unsafe { libloading::os::unix::Library::new(path) }.ok()?;
    Some(library.into_raw())
}

/// Dirección de una función de la biblioteca. `name` termina en NUL.
///
/// # Safety
/// `module` debe venir de [`load`].
unsafe fn symbol(module: *mut c_void, name: &str) -> Option<*const c_void> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
        // SAFETY: lo garantiza quien llama.
        unsafe { GetProcAddress(module, name.as_ptr()) }.map(|f| f as *const c_void)
    }
    #[cfg(not(windows))]
    {
        // SAFETY: `module` sigue cargado; al soltarlo con `into_raw` no se descarga.
        let library = unsafe { libloading::os::unix::Library::from_raw(module) };
        // SAFETY: solo se toma la dirección.
        let found = unsafe { library.get::<*const c_void>(name.as_bytes()) }.ok().map(|s| s.into_raw().cast_const());
        let _ = library.into_raw();
        found.map(<*const c_void>::cast)
    }
}

#[repr(C)]
#[derive(Default)]
struct SizeF {
    width: f32,
    height: f32,
}

/// Interfaz que PDFium exige para dibujar los campos de formulario.
///
/// Solo se dibuja: no se envían eventos, así que las funciones no hacen nada, pero deben existir
/// porque PDFium no comprueba si son nulas.
#[repr(C)]
struct FormInfo {
    version: c_int,
    release: Option<unsafe extern "C" fn(*mut FormInfo)>,
    invalidate: unsafe extern "C" fn(*mut FormInfo, Handle, f64, f64, f64, f64),
    output_selected_rect: unsafe extern "C" fn(*mut FormInfo, Handle, f64, f64, f64, f64),
    set_cursor: unsafe extern "C" fn(*mut FormInfo, c_int),
    set_timer: unsafe extern "C" fn(*mut FormInfo, c_int, *mut c_void) -> c_int,
    kill_timer: unsafe extern "C" fn(*mut FormInfo, c_int),
    local_time: unsafe extern "C" fn(*mut FormInfo) -> SystemTime,
    on_change: unsafe extern "C" fn(*mut FormInfo),
    page: unsafe extern "C" fn(*mut FormInfo, Handle, c_int) -> Handle,
    current_page: unsafe extern "C" fn(*mut FormInfo, Handle) -> Handle,
    rotation: unsafe extern "C" fn(*mut FormInfo, Handle) -> c_int,
    named_action: unsafe extern "C" fn(*mut FormInfo, *const c_char),
    text_focus: unsafe extern "C" fn(*mut FormInfo, *const u16, u32, c_int),
    uri_action: unsafe extern "C" fn(*mut FormInfo, *const c_char),
    goto_action: unsafe extern "C" fn(*mut FormInfo, c_int, c_int, *mut f32, c_int),
    js_platform: *mut c_void,
    xfa_disabled: c_int,
    /// Campos de la versión 2, que la versión 1 no lee; se reservan por prudencia.
    version_2: [*mut c_void; 20],
}

#[repr(C)]
#[derive(Default)]
struct SystemTime([u16; 8]);

impl FormInfo {
    fn read_only() -> Self {
        unsafe extern "C" fn rect(_: *mut FormInfo, _: Handle, _: f64, _: f64, _: f64, _: f64) {}
        unsafe extern "C" fn number(_: *mut FormInfo, _: c_int) {}
        unsafe extern "C" fn timer(_: *mut FormInfo, _: c_int, _: *mut c_void) -> c_int {
            0
        }
        unsafe extern "C" fn time(_: *mut FormInfo) -> SystemTime {
            SystemTime::default()
        }
        unsafe extern "C" fn change(_: *mut FormInfo) {}
        unsafe extern "C" fn page(_: *mut FormInfo, _: Handle, _: c_int) -> Handle {
            ptr::null_mut()
        }
        unsafe extern "C" fn current(_: *mut FormInfo, _: Handle) -> Handle {
            ptr::null_mut()
        }
        unsafe extern "C" fn rotation(_: *mut FormInfo, _: Handle) -> c_int {
            0
        }
        unsafe extern "C" fn text(_: *mut FormInfo, _: *const c_char) {}
        unsafe extern "C" fn focus(_: *mut FormInfo, _: *const u16, _: u32, _: c_int) {}
        unsafe extern "C" fn goto(_: *mut FormInfo, _: c_int, _: c_int, _: *mut f32, _: c_int) {}
        Self {
            version: 1,
            release: None,
            invalidate: rect,
            output_selected_rect: rect,
            set_cursor: number,
            set_timer: timer,
            kill_timer: number,
            local_time: time,
            on_change: change,
            page,
            current_page: current,
            rotation,
            named_action: text,
            text_focus: focus,
            uri_action: text,
            goto_action: goto,
            js_platform: ptr::null_mut(),
            xfa_disabled: 1,
            version_2: [ptr::null_mut(); 20],
        }
    }
}

macro_rules! pdfium_api {
    ($($name:ident: $symbol:ident($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        struct Api { $($name: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)* }

        impl Api {
            /// # Safety
            /// `module` debe ser la biblioteca PDFium cargada, con las firmas declaradas aquí.
            unsafe fn resolve(module: *mut c_void) -> Result<Self, String> {
                $(
                    // SAFETY: `module` es válido y el nombre termina en NUL.
                    let $name = unsafe { symbol(module, concat!(stringify!($symbol), "\0")) }.ok_or(NO_LIBRARY)?;
                )*
                // SAFETY: las firmas son las de las cabeceras públicas de PDFium.
                Ok(unsafe { Self { $($name: std::mem::transmute::<
                    *const c_void,
                    unsafe extern "C" fn($($arg),*) $(-> $ret)?,
                >($name),)* } })
            }
        }
    };
}

pdfium_api! {
    init: FPDF_InitLibrary();
    load_memory: FPDF_LoadMemDocument64(*const c_void, usize, *const c_char) -> Handle;
    last_error: FPDF_GetLastError() -> c_ulong;
    close_document: FPDF_CloseDocument(Handle);
    page_count: FPDF_GetPageCount(Handle) -> c_int;
    page_size: FPDF_GetPageSizeByIndexF(Handle, c_int, *mut SizeF) -> c_int;
    load_page: FPDF_LoadPage(Handle, c_int) -> Handle;
    close_page: FPDF_ClosePage(Handle);
    bitmap_create: FPDFBitmap_CreateEx(c_int, c_int, c_int, *mut c_void, c_int) -> Handle;
    bitmap_destroy: FPDFBitmap_Destroy(Handle);
    render: FPDF_RenderPageBitmap(Handle, Handle, c_int, c_int, c_int, c_int, c_int, c_int);
    form_init: FPDFDOC_InitFormFillEnvironment(Handle, *mut FormInfo) -> Handle;
    form_exit: FPDFDOC_ExitFormFillEnvironment(Handle);
    form_page_loaded: FORM_OnAfterLoadPage(Handle, Handle);
    form_page_closing: FORM_OnBeforeClosePage(Handle, Handle);
    form_highlight: FPDF_SetFormFieldHighlightAlpha(Handle, u8);
    form_draw: FPDF_FFLDraw(Handle, Handle, Handle, c_int, c_int, c_int, c_int, c_int, c_int);
    to_device: FPDF_PageToDevice(Handle, c_int, c_int, c_int, c_int, c_int, f64, f64, *mut c_int, *mut c_int) -> c_int;
    text_load: FPDFText_LoadPage(Handle) -> Handle;
    text_close: FPDFText_ClosePage(Handle);
    find_start: FPDFText_FindStart(Handle, *const u16, c_ulong, c_int) -> Handle;
    find_next: FPDFText_FindNext(Handle) -> c_int;
    find_index: FPDFText_GetSchResultIndex(Handle) -> c_int;
    find_count: FPDFText_GetSchCount(Handle) -> c_int;
    find_close: FPDFText_FindClose(Handle);
    rect_count: FPDFText_CountRects(Handle, c_int, c_int) -> c_int;
    rect_at: FPDFText_GetRect(Handle, c_int, *mut f64, *mut f64, *mut f64, *mut f64) -> c_int;
}

/// Para qué se dibuja una página.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    Screen,
    Print,
}

/// Página dibujada: píxeles BGRX de arriba abajo.
#[derive(Debug, Clone)]
pub struct Picture {
    pub width: i32,
    pub height: i32,
    pub pixels: Vec<u32>,
}

/// Por qué no se abrió un documento.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenError {
    Password,
    Invalid,
}

/// Biblioteca cargada. Permanece en memoria hasta que termina el proceso.
#[derive(Clone)]
pub struct Library(Rc<Api>);

impl std::fmt::Debug for Library {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Library")
    }
}

impl Library {
    /// Carga la biblioteca desde una ruta absoluta, sin buscar en otras carpetas.
    ///
    /// # Errors
    ///
    /// Si no existe o no es la esperada.
    pub fn load(dll: &Path) -> Result<Self, String> {
        let module = load(dll).ok_or(NO_LIBRARY)?;
        // SAFETY: es la biblioteca que acompaña al programa, y se inicia antes de usarla.
        unsafe {
            let api = Api::resolve(module)?;
            (api.init)();
            Ok(Self(Rc::new(api)))
        }
    }

    /// Abre un documento que ya está en memoria.
    ///
    /// # Errors
    ///
    /// Si pide contraseña o está dañado.
    pub fn open(&self, data: Vec<u8>, password: &str) -> Result<Document, OpenError> {
        let password = CString::new(password).map_err(|_| OpenError::Password)?;
        let api = Rc::clone(&self.0);
        // SAFETY: los datos se guardan en el documento (mover el `Vec` no mueve su contenido) y el formulario se
        // libera antes que ellos.
        unsafe {
            let handle = (api.load_memory)(data.as_ptr().cast(), data.len(), password.as_ptr());
            if handle.is_null() {
                let is_locked = (api.last_error)() == ERROR_PASSWORD;
                return Err(if is_locked { OpenError::Password } else { OpenError::Invalid });
            }
            let info = Box::into_raw(Box::new(FormInfo::read_only()));
            let form = (api.form_init)(handle, info);
            if !form.is_null() {
                // Sin el fondo de color de los campos.
                (api.form_highlight)(form, 0);
            }
            Ok(Document { api, handle, form, info, _data: data })
        }
    }
}

pub struct Document {
    api: Rc<Api>,
    handle: Handle,
    form: Handle,
    info: *mut FormInfo,
    _data: Vec<u8>,
}

impl std::fmt::Debug for Document {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Document")
    }
}

impl Drop for Document {
    fn drop(&mut self) {
        // SAFETY: todo es propio y se libera una vez, primero el formulario.
        unsafe {
            if !self.form.is_null() {
                (self.api.form_exit)(self.form);
            }
            (self.api.close_document)(self.handle);
            drop(Box::from_raw(self.info));
        }
    }
}

/// Página abierta, que se cierra al soltarla.
struct Page<'d> {
    doc: &'d Document,
    handle: Handle,
}

impl Drop for Page<'_> {
    fn drop(&mut self) {
        // SAFETY: página propia de un documento abierto.
        unsafe {
            if !self.doc.form.is_null() {
                (self.doc.api.form_page_closing)(self.handle, self.doc.form);
            }
            (self.doc.api.close_page)(self.handle);
        }
    }
}

impl Document {
    fn page(&self, index: usize) -> Result<Page<'_>, String> {
        let error = || format!("No se pudo leer la página {}.", index + 1);
        let at = c_int::try_from(index).map_err(|_| error())?;
        // SAFETY: documento abierto; PDFium valida el índice.
        unsafe {
            let handle = (self.api.load_page)(self.handle, at);
            if handle.is_null() {
                return Err(error());
            }
            if !self.form.is_null() {
                (self.api.form_page_loaded)(handle, self.form);
            }
            Ok(Page { doc: self, handle })
        }
    }

    /// Tamaño de cada página en puntos, como se ve.
    pub fn page_sizes(&self) -> Vec<(f32, f32)> {
        // SAFETY: documento abierto y estructura local.
        unsafe {
            (0..(self.api.page_count)(self.handle).max(0))
                .map(|i| {
                    let mut s = SizeF::default();
                    let ok = (self.api.page_size)(self.handle, i, &mut s) != 0 && s.width >= 1.0 && s.height >= 1.0;
                    // Una página dañada recibe tamaño A4 para no descuadrar el resto.
                    if ok { (s.width, s.height) } else { (595.0, 842.0) }
                })
                .collect()
        }
    }

    /// Dibuja una página completa, con sus firmas, sobre fondo blanco.
    ///
    /// # Errors
    ///
    /// Si la página está dañada o el tamaño pedido es excesivo.
    pub fn render(&self, index: usize, width: i32, height: i32, purpose: Purpose) -> Result<Picture, String> {
        let error = || format!("No se pudo dibujar la página {}.", index + 1);
        let count = i64::from(width.max(0)) * i64::from(height.max(0));
        if count == 0 || count > MAX_PIXELS {
            return Err(error());
        }
        let page = self.page(index)?;
        let mut pixels = vec![0xFFFF_FFFFu32; count as usize];
        let flags = RENDER_ANNOTATIONS | if purpose == Purpose::Print { RENDER_PRINTING } else { 0 };
        // SAFETY: el bitmap usa `pixels` (filas de `width` * 4 bytes) y se destruye antes de devolverlo.
        unsafe {
            let bitmap = (self.api.bitmap_create)(width, height, BITMAP_BGRX, pixels.as_mut_ptr().cast(), width * 4);
            if bitmap.is_null() {
                return Err(error());
            }
            (self.api.render)(bitmap, page.handle, 0, 0, width, height, 0, flags);
            if !self.form.is_null() {
                (self.api.form_draw)(self.form, bitmap, page.handle, 0, 0, width, height, 0, flags);
            }
            (self.api.bitmap_destroy)(bitmap);
        }
        Ok(Picture { width, height, pixels })
    }

    /// Zonas donde aparece un texto: izquierda, arriba, derecha y abajo, de 0 a 1 de la página.
    pub fn find(&self, index: usize, text: &str) -> Vec<[f32; 4]> {
        /// Un documento malicioso podría tener millones.
        const MAX: usize = 5000;
        let Ok(page) = self.page(index) else { return Vec::new() };
        let (text, mut out) = (wide(text), Vec::new());
        // SAFETY: página abierta; la búsqueda y el texto se cierran en orden, y las salidas son locales.
        unsafe {
            let layer = (self.api.text_load)(page.handle);
            if layer.is_null() {
                return out;
            }
            let search = (self.api.find_start)(layer, text.as_ptr(), 0, 0);
            while !search.is_null() && out.len() < MAX && (self.api.find_next)(search) != 0 {
                let (at, count) = ((self.api.find_index)(search), (self.api.find_count)(search));
                for i in 0..(self.api.rect_count)(layer, at, count) {
                    let (mut l, mut t, mut r, mut b) = (0.0, 0.0, 0.0, 0.0);
                    (self.api.rect_at)(layer, i, &mut l, &mut t, &mut r, &mut b);
                    let point = |x, y| {
                        let (mut dx, mut dy) = (0, 0);
                        (self.api.to_device)(page.handle, 0, 0, SPAN, SPAN, 0, x, y, &mut dx, &mut dy);
                        (dx as f32 / SPAN as f32, dy as f32 / SPAN as f32)
                    };
                    let ((ax, ay), (bx, by)) = (point(l, t), point(r, b));
                    out.push([ax.min(bx), ay.min(by), ax.max(bx), ay.max(by)]);
                }
            }
            if !search.is_null() {
                (self.api.find_close)(search);
            }
            (self.api.text_close)(layer);
        }
        out
    }
}

// El repositorio solo trae la biblioteca de Windows.
#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn opens_draws_and_finds() {
        let dll = Path::new(env!("CARGO_MANIFEST_DIR")).join("vendor/pdfium.dll");
        let library = Library::load(&dll).expect("carga");
        let doc = library.open(include_bytes!("../tests/fixtures/basico.pdf").to_vec(), "").expect("abre");
        assert!(!doc.page_sizes().is_empty());
        let picture = doc.render(0, 200, 280, Purpose::Screen).expect("dibuja");
        assert!(picture.pixels.iter().any(|&p| p & 0xFF_FFFF != 0xFF_FFFF), "no está en blanco");
        assert!(
            doc.render(0, 100_000, 100_000, Purpose::Screen).is_err()
                && doc.render(9999, 10, 10, Purpose::Screen).is_err()
        );
        assert!(doc.find(0, "zzzzqqq").is_empty());
        assert_eq!(library.open(b"nada".to_vec(), "").err(), Some(OpenError::Invalid));
    }
}
