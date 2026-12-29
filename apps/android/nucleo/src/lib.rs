//! Funciones que llama `pe.sgd.movil.Core`. Java pone las pantallas; todo lo demás está en `sgd-core`.

use std::fs::{self, File};
use std::io::Read;
use std::panic::{self, AssertUnwindSafe};
use std::path::Path;
use std::sync::Mutex;
use std::{ptr, thread};

use jni::objects::{GlobalRef, JObject, JString, JValue};
use jni::sys::jstring;
use jni::{JNIEnv, JavaVM};
use sgd_core::{Computer, Error, Folder, Host, Launch, SITES, Session, SignRequest, Stopper};

/// Sesión abierta. Solo hay una: al volver a ingresar se cierra la anterior.
static CURRENT: Mutex<Option<Stopper>> = Mutex::new(None);

/// Avisa a la aplicación, que es quien muestra las cosas.
struct App {
    vm: JavaVM,
    listener: GlobalRef,
}

impl App {
    fn call(&self, method: &str, text: Option<&str>) -> Result<(), Error> {
        let failed = |_| Error::new("El celular no pudo completar la acción.");
        let mut env = self.vm.attach_current_thread().map_err(failed)?;
        let text = match text {
            Some(text) => env.new_string(text).map_err(failed)?.into(),
            None => JObject::null(),
        };
        let result = env.call_method(&self.listener, method, "(Ljava/lang/String;)V", &[JValue::Object(&text)]);
        if result.is_err() {
            // Con una excepción pendiente ya no se puede usar Java en este hilo.
            let _ = env.exception_clear();
        }
        result.map(drop).map_err(failed)
    }
}

impl Host for App {
    fn open(&self, path: &Path) -> Result<(), Error> {
        self.call("open", Some(&path.to_string_lossy()))
    }

    fn open_folder(&self, _: &Path) -> Result<(), Error> {
        self.call("openFolder", None)
    }

    fn sign(&self, _: Vec<SignRequest>) -> Result<(), Error> {
        Err(Error::new("En el celular no se puede firmar. Usa tu computadora para la firma digital."))
    }

    fn missing(&self, path: &Path) {
        // Es una ayuda: si no se puede mostrar, la web avisa igual.
        let _ = self.call("missing", Some(&path.to_string_lossy()));
    }

    fn status(&self, text: &str) {
        let _ = self.call("status", Some(text));
    }
}

/// Ejecuta `body` y devuelve a Java su error, o nulo. Un pánico no puede cruzar a Java.
fn guarded<'l>(env: &mut JNIEnv<'l>, body: impl FnOnce(&mut JNIEnv<'l>) -> Result<(), Error>) -> jstring {
    let result = panic::catch_unwind(AssertUnwindSafe(|| body(env)));
    match result.unwrap_or_else(|_| Err(Error::new("Ocurrió un error inesperado."))) {
        Ok(()) => ptr::null_mut(),
        Err(e) => env.new_string(e.to_string()).map_or(ptr::null_mut(), JString::into_raw),
    }
}

fn text(env: &mut JNIEnv<'_>, value: &JString<'_>) -> Result<String, Error> {
    env.get_string(value).map(Into::into).map_err(|_| Error::new("Falta un dato."))
}

/// Direcciones de las páginas de ingreso, una por línea.
#[unsafe(no_mangle)]
pub extern "system" fn Java_pe_sgd_movil_Core_sites(env: JNIEnv<'_>, _: JObject<'_>) -> jstring {
    env.new_string(SITES.map(|s| s.home).join("\n")).map_or(ptr::null_mut(), JString::into_raw)
}

/// Atiende un enlace `Tramitedoc:` en otro hilo. Devuelve por qué no se pudo, o nulo.
#[unsafe(no_mangle)]
pub extern "system" fn Java_pe_sgd_movil_Core_start<'l>(
    mut env: JNIEnv<'l>,
    _: JObject<'l>,
    link: JString<'l>,
    folder: JString<'l>,
    private: JString<'l>,
    device: JString<'l>,
    listener: JObject<'l>,
) -> jstring {
    guarded(&mut env, |env| {
        let launch = Launch::parse(&text(env, &link)?, &SITES.map(|s| s.server))?;
        let folder = Folder::with_private(text(env, &folder)?, text(env, &private)?)?;
        // La web pone el nombre en direcciones: como el de una PC, sin espacios ni símbolos.
        let name = text(env, &device)?.replace(|c: char| !c.is_ascii_alphanumeric(), "-");
        let computer = Computer { name, user: "android".into() };
        let failed = |_| Error::new("No se pudo iniciar TramiteDoc.");
        let app =
            App { vm: env.get_java_vm().map_err(failed)?, listener: env.new_global_ref(&listener).map_err(failed)? };
        let done = App { vm: env.get_java_vm().map_err(failed)?, listener: app.listener.clone() };
        let session = Session::new(launch, folder, computer, app);
        let previous = CURRENT.lock().expect("sin pánicos con el candado tomado").replace(session.stopper());
        if let Some(previous) = previous {
            previous.stop();
        }
        thread::spawn(move || {
            let error = session.run().err().map(|e| e.to_string());
            // La aplicación puede haberse cerrado; no queda nadie a quien avisar.
            let _ = done.call("finished", error.as_deref());
        });
        Ok(())
    })
}

/// Cierra la sesión abierta.
#[unsafe(no_mangle)]
pub extern "system" fn Java_pe_sgd_movil_Core_stop(_: JNIEnv<'_>, _: JObject<'_>) {
    if let Ok(mut current) = CURRENT.lock()
        && let Some(session) = current.take()
    {
        session.stop();
    }
}

/// Guarda como `target` el documento que otra aplicación dejó en `source`, si es del tipo que dice su nombre.
#[unsafe(no_mangle)]
pub extern "system" fn Java_pe_sgd_movil_Core_receive<'l>(
    mut env: JNIEnv<'l>,
    _: JObject<'l>,
    folder: JString<'l>,
    private: JString<'l>,
    source: JString<'l>,
    target: JString<'l>,
) -> jstring {
    guarded(&mut env, |env| {
        let (source, target) = (text(env, &source)?, text(env, &target)?);
        let folder = Folder::with_private(text(env, &folder)?, text(env, &private)?)?;
        receive(&folder, Path::new(&source), Path::new(&target))
    })
}

fn receive(folder: &Folder, source: &Path, target: &Path) -> Result<(), Error> {
    let mut head = Vec::new();
    let read = File::open(source).and_then(|f| f.take(1024).read_to_end(&mut head));
    let is_pdf = target.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
    let is_right = if is_pdf { head.windows(5).any(|w| w == b"%PDF-") } else { head.starts_with(b"PK") };
    let result = match read {
        Err(e) => Err(Error::new(format!("No se pudo leer el documento: {e}"))),
        Ok(_) if is_right => folder.receive(source, target),
        Ok(_) if is_pdf => {
            Err(Error::new("Ese archivo no es un PDF. En Word usa «Guardar como» o «Exportar» y elige PDF."))
        }
        Ok(_) => Err(Error::new("Ese archivo no es un documento de Word.")),
    };
    // Es una copia de paso; si no se pudo borrar, Android limpia esa carpeta.
    let _ = fs::remove_file(source);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_takes_the_right_kind() {
        let folder = std::env::temp_dir().join(format!("sgd-recibe-{}", std::process::id()));
        let documents = Folder::with_private(&folder, folder.join("privada")).expect("se crea");
        let (source, pdf, docx) = (folder.join("x.tmp"), folder.join("a.pdf"), folder.join("a.docx"));
        for (data, target, is_ok) in [
            (&b"%PDF-1.7"[..], &pdf, true),
            (b"PK\x03\x04", &docx, true),
            (b"PK\x03\x04", &pdf, false),
            (b"", &pdf, false),
        ] {
            fs::write(&source, data).expect("se escribe");
            assert_eq!(receive(&documents, &source, target).is_ok(), is_ok, "{data:?}");
            assert!(!source.exists(), "no quedan restos");
        }
        assert_eq!(fs::read(&pdf).expect("sigue"), b"%PDF-1.7", "lo rechazado no reemplaza");
        fs::remove_dir_all(&folder).expect("se limpia");
    }
}
