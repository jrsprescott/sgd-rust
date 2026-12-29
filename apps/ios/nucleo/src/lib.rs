//! Funciones en C que llama la aplicación de iPhone (`sgd.h`). Swift pone las pantallas; lo demás está en `sgd-core`.

use std::ffi::{CStr, CString, c_char};
use std::panic::{self, AssertUnwindSafe};
use std::path::Path;
use std::sync::Mutex;
use std::{ptr, thread};

use sgd_core::{Computer, Error, Folder, Host, Launch, SITES, Session, SignRequest, Stopper};

/// Sesión abierta. Solo hay una: al volver a ingresar se cierra la anterior.
static CURRENT: Mutex<Option<Stopper>> = Mutex::new(None);

/// Función de la aplicación que recibe los avisos.
pub type Event = extern "C" fn(session: u64, kind: i32, text: *const c_char);

/// Avisos, con los mismos números que en `sgd.h`.
#[derive(Clone, Copy)]
enum Kind {
    Open = 0,
    OpenFolder = 1,
    Missing = 2,
    Status = 3,
    Finished = 4,
}

/// Avisa a la aplicación, que es quien muestra las cosas.
#[derive(Clone, Copy)]
struct App {
    session: u64,
    event: Event,
}

impl App {
    fn tell(self, kind: Kind, text: Option<&str>) {
        let text = text.map(c_text);
        (self.event)(self.session, kind as i32, text.as_ref().map_or(ptr::null(), |t| t.as_ptr()));
    }
}

impl Host for App {
    fn open(&self, path: &Path) -> Result<(), Error> {
        self.tell(Kind::Open, Some(&path.to_string_lossy()));
        Ok(())
    }

    fn open_folder(&self, _: &Path) -> Result<(), Error> {
        self.tell(Kind::OpenFolder, None);
        Ok(())
    }

    fn sign(&self, _: Vec<SignRequest>) -> Result<(), Error> {
        Err(Error::new("En el celular no se puede firmar. Usa tu computadora para la firma digital."))
    }

    fn missing(&self, path: &Path) {
        self.tell(Kind::Missing, Some(&path.to_string_lossy()));
    }

    fn status(&self, text: &str) {
        self.tell(Kind::Status, Some(text));
    }
}

/// Un texto con un cero en medio no cabe en C: se corta ahí.
fn c_text(text: &str) -> CString {
    CString::new(text.split('\0').next().unwrap_or_default()).unwrap_or_default()
}

/// Ejecuta `body` y devuelve su error, o nulo. Un pánico no puede cruzar a Swift.
fn guarded(body: impl FnOnce() -> Result<(), Error>) -> *mut c_char {
    let result = panic::catch_unwind(AssertUnwindSafe(body));
    match result.unwrap_or_else(|_| Err(Error::new("Ocurrió un error inesperado."))) {
        Ok(()) => ptr::null_mut(),
        Err(e) => c_text(&e.to_string()).into_raw(),
    }
}

/// # Safety
///
/// `value` es nulo o un texto de C que vive durante la llamada.
unsafe fn text<'a>(value: *const c_char) -> Result<&'a str, Error> {
    let missing = || Error::new("Falta un dato.");
    if value.is_null() {
        return Err(missing());
    }
    // SAFETY: no es nulo, y quien llama asegura que es un texto de C vigente.
    unsafe { CStr::from_ptr(value) }.to_str().map_err(|_| missing())
}

/// Direcciones de las páginas de ingreso, una por línea.
#[unsafe(no_mangle)]
pub extern "C" fn sgd_sites() -> *mut c_char {
    c_text(&SITES.map(|s| s.home).join("\n")).into_raw()
}

/// Atiende un enlace `Tramitedoc:` en otro hilo. Devuelve por qué no se pudo, o nulo.
///
/// # Safety
///
/// Los textos son nulos o textos de C que viven durante la llamada. `event` se puede llamar desde cualquier hilo.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sgd_start(
    session: u64,
    link: *const c_char,
    folder: *const c_char,
    hidden: *const c_char,
    device: *const c_char,
    event: Event,
) -> *mut c_char {
    guarded(|| {
        // SAFETY: lo asegura quien llama.
        let (link, folder, hidden, device) = unsafe { (text(link)?, text(folder)?, text(hidden)?, text(device)?) };
        let launch = Launch::parse(link, &SITES.map(|s| s.server))?;
        let folder = Folder::with_private(folder, hidden)?;
        // La web pone el nombre en direcciones: como el de una PC, sin espacios ni símbolos.
        let name = device.replace(|c: char| !c.is_ascii_alphanumeric(), "-");
        let app = App { session, event };
        let session = Session::new(launch, folder, Computer { name, user: "iphone".into() }, app);
        let previous = CURRENT.lock().expect("sin pánicos con el candado tomado").replace(session.stopper());
        if let Some(previous) = previous {
            previous.stop();
        }
        thread::spawn(move || {
            let error = session.run().err().map(|e| e.to_string());
            app.tell(Kind::Finished, error.as_deref());
        });
        Ok(())
    })
}

/// Guarda como `target` el documento que otra aplicación dejó en `source`, si es del tipo que dice su nombre.
///
/// # Safety
///
/// Los textos son nulos o textos de C que viven durante la llamada.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sgd_receive(
    folder: *const c_char,
    hidden: *const c_char,
    source: *const c_char,
    target: *const c_char,
) -> *mut c_char {
    guarded(|| {
        // SAFETY: lo asegura quien llama.
        let (folder, hidden, source, target) = unsafe { (text(folder)?, text(hidden)?, text(source)?, text(target)?) };
        Folder::with_private(folder, hidden)?.receive(Path::new(source), Path::new(target))
    })
}

/// Cierra la sesión abierta.
#[unsafe(no_mangle)]
pub extern "C" fn sgd_stop() {
    if let Ok(mut current) = CURRENT.lock()
        && let Some(session) = current.take()
    {
        session.stop();
    }
}

/// Libera un texto que devolvieron las otras funciones.
///
/// # Safety
///
/// `text` es nulo o vino de una de ellas, y no se vuelve a usar.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sgd_free(text: *mut c_char) {
    if !text.is_null() {
        // SAFETY: salió de `CString::into_raw` y quien llama asegura que solo se libera una vez.
        drop(unsafe { CString::from_raw(text) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    extern "C" fn ignore(_: u64, _: i32, _: *const c_char) {}

    fn taken(text: *mut c_char) -> String {
        assert!(!text.is_null(), "tenía que devolver un texto");
        // SAFETY: viene de estas funciones y se libera una sola vez.
        unsafe {
            let copy = CStr::from_ptr(text).to_str().expect("UTF-8").to_owned();
            sgd_free(text);
            copy
        }
    }

    #[test]
    fn answers_with_text_instead_of_failing() {
        assert_eq!(taken(sgd_sites()).lines().count(), SITES.len());
        let link = c"Tramitedoc:?accion=TraDoc?urlBase=https://otro.example/?rutaPri=?ws=wss://otro.example/chat/1/";
        let text = c"x".as_ptr();
        // SAFETY: textos de C constantes, o nulos.
        let (untrusted, missing) = unsafe {
            (sgd_start(1, link.as_ptr(), text, text, text, ignore), sgd_start(1, ptr::null(), text, text, text, ignore))
        };
        assert!(!taken(untrusted).is_empty());
        assert_eq!(taken(missing), "Falta un dato.");
        // SAFETY: nulo está permitido.
        unsafe { sgd_free(ptr::null_mut()) };
    }
}
