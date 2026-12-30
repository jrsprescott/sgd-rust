//! Sesión de TramiteDoc: sin ventana, atiende lo que pide la web del SGD hasta que se cierra.

use std::ffi::OsString;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use sgd_core::{Computer, Error, Folder, GOVERNMENT, Host, Launch, SCHEME, Session, SignKind, SignRequest};

#[cfg(windows)]
use crate::instances::{Instance, Order};
use crate::system;

/// Pide al programa que firme los documentos siguientes, cada uno como `tipo:ruta`.
pub const SIGN: &str = "--firmar";

/// Carpeta de TramiteDoc, dentro de la de documentos del usuario.
const FOLDER: &str = "TDOCUMENTOS";

/// Si el programa se abrió desde un enlace de la web.
pub fn is_link(text: &str) -> bool {
    text.split_once(':').is_some_and(|(scheme, _)| scheme.eq_ignore_ascii_case(SCHEME))
}

/// Cuánto se intenta recuperar una conexión que ya funcionó: lo que tarda en volver la red o en despertar la PC.
const RECOVERY: Duration = Duration::from_secs(600);
/// Intentos cuando nunca llegó a conectar.
const FIRST_TRIES: u32 = 3;
/// Tiempo para acabar una carga cuando ya hay otro TramiteDoc.
#[cfg(windows)]
const LAST_WORK: Duration = Duration::from_secs(60);
/// Documentos seguidos que no llegan para darlo por averiado. Uno suelto puede ser un tropiezo de la red.
#[cfg(windows)]
const FAILURES: u32 = 2;
/// Cuánto puede estar un documento sin avanzar. El SGD tarda hasta dos minutos en generar algunos.
#[cfg(windows)]
const STUCK: Duration = Duration::from_secs(if cfg!(feature = "pruebas") { 10 } else { 150 });
/// Está puesta en el proceso que releva a otro averiado: la conexión ya funcionó antes y merece más intentos.
const RELIEF: &str = "SGD_RELEVO";

/// Lo que pasa con esta sesión, compartido entre sus hilos.
#[derive(Default)]
struct State {
    /// Llegó a conectar desde el último intento.
    was_online: AtomicBool,
    /// Le pidieron terminar.
    is_closing: AtomicBool,
    /// Ya no atiende al SGD: como mucho está mostrando un aviso.
    is_over: AtomicBool,
    /// Documentos seguidos que no llegaron.
    failures: AtomicU32,
    #[cfg(windows)]
    instance: Option<Instance>,
}

impl State {
    fn set_online(&self, is_online: bool) {
        self.was_online.store(is_online, Ordering::Relaxed);
        #[cfg(windows)]
        if let Some(instance) = &self.instance {
            instance.set_online(is_online);
        }
    }

    /// Espera, salvo que pidan terminar. Devuelve si hay que seguir.
    fn pause(&self, time: Duration) -> bool {
        let start = Instant::now();
        while start.elapsed() < time && !self.is_closing.load(Ordering::Relaxed) {
            thread::sleep(Duration::from_millis(200));
        }
        !self.is_closing.load(Ordering::Relaxed)
    }
}

struct Desktop(Arc<State>);

/// Solo se abren documentos: un programa descargado por la web no se ejecuta nunca.
fn is_document(path: &Path) -> bool {
    const KNOWN: [&str; 22] = [
        "pdf", "doc", "docx", "odt", "rtf", "txt", "xls", "xlsx", "ods", "csv", "ppt", "pptx", "odp", "jpg", "jpeg",
        "png", "gif", "bmp", "tif", "tiff", "zip", "rar",
    ];
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| KNOWN.iter().any(|k| k.eq_ignore_ascii_case(e)))
}

impl Host for Desktop {
    fn connected(&self) {
        self.0.set_online(true);
    }

    fn transferred(&self, is_ok: bool) {
        let failures = if is_ok { 0 } else { self.0.failures.load(Ordering::Relaxed).saturating_add(1) };
        self.0.failures.store(failures, Ordering::Relaxed);
        #[cfg(windows)]
        if let Some(instance) = &self.0.instance {
            instance.set_failing(failures >= FAILURES);
        }
    }

    fn open(&self, path: &Path) -> Result<(), Error> {
        if !is_document(path) {
            return Err(Error::new("Ese tipo de archivo no se abre desde el SGD, por seguridad."));
        }
        system::open(path.as_os_str()).map_err(Error::new)
    }

    fn open_folder(&self, path: &Path) -> Result<(), Error> {
        system::open(path.as_os_str()).map_err(Error::new)
    }

    fn sign(&self, requests: Vec<SignRequest>) -> Result<(), Error> {
        // En otro proceso: la ventana de firma no detiene la sesión.
        let program = std::env::current_exe().map_err(|e| Error::new(format!("No se pudo abrir la firma: {e}")))?;
        let started = Command::new(program).arg(SIGN).args(requests.iter().map(argument)).spawn();
        started.map(drop).map_err(|e| Error::new(format!("No se pudo abrir la firma: {e}")))
    }
}

fn argument(request: &SignRequest) -> OsString {
    let mut text = OsString::from(request.kind.code());
    text.push(":");
    text.push(&request.path);
    text
}

/// Deshace [`argument`].
pub fn request(text: &str) -> Option<SignRequest> {
    let (kind, path) = text.split_once(':')?;
    Some(SignRequest { kind: SignKind::from_code(kind), path: path.into() })
}

/// Atiende el enlace hasta que la web cierra la sesión.
///
/// # Errors
///
/// Si el enlace no es de confianza, no se puede conectar o se corta la conexión.
pub fn run(link: &str) -> Result<(), Error> {
    let launch = Launch::parse(link, &[GOVERNMENT])?;
    let documents = system::documents().ok_or_else(|| Error::new("No se encontró la carpeta de documentos."))?;
    let (name, user) = system::identity();
    let folder = Folder::open(documents.join(FOLDER))?;
    #[cfg(windows)]
    let state = Arc::new(State { instance: Instance::announce(launch.id()), ..State::default() });
    #[cfg(not(windows))]
    let state = Arc::new(State::default());
    let session = Session::new(launch, folder, Computer { name, user }, Desktop(Arc::clone(&state)));
    #[cfg(windows)]
    {
        let (state, link) = (Arc::clone(&state), link.to_owned());
        let (stopper, activity) = (session.stopper(), session.activity());
        thread::spawn(move || attend(&state, &stopper, &activity, &link));
    }
    let is_relief = std::env::var_os(RELIEF).is_some();
    let result = keep(&state, is_relief, || session.run());
    state.is_over.store(true, Ordering::Relaxed);
    if state.is_closing.load(Ordering::Relaxed) {
        return Ok(());
    }
    if let (true, Err(e)) = (is_relief, &result) {
        // Nadie está esperando este aviso: el usuario ya cerró el SGD o volverá a entrar.
        crate::health::log(&format!("TramiteDoc: no se recuperó la conexión. {e}"));
        return Ok(());
    }
    result
}

/// Atiende al SGD y, si la conexión se cae, la recupera. `has_worked` dice si ya funcionó en otro proceso.
fn keep(state: &State, mut has_worked: bool, mut run: impl FnMut() -> Result<(), Error>) -> Result<(), Error> {
    let (mut tries, mut lost) = (0_u32, Instant::now());
    loop {
        let result = run();
        if state.was_online.load(Ordering::Relaxed) {
            (tries, has_worked, lost) = (0, true, Instant::now());
        }
        state.set_online(false);
        let Err(e) = result else { return Ok(()) };
        tries += 1;
        let is_done = if has_worked { lost.elapsed() >= RECOVERY } else { tries >= FIRST_TRIES };
        if is_done {
            return Err(e);
        }
        // 1, 2, 4, 8 y luego cada 15 segundos.
        let wait = Duration::from_secs(1 << (tries - 1).min(4)).min(Duration::from_secs(15));
        if !state.pause(wait) {
            return Ok(());
        }
    }
}

/// Obedece a otro TramiteDoc de la misma cuenta o al vigilante, y le avisa si un documento se queda a medias.
#[cfg(windows)]
fn attend(state: &State, stopper: &sgd_core::Stopper, activity: &sgd_core::Activity, link: &str) {
    let Some(instance) = &state.instance else { return };
    loop {
        match instance.next_order(Duration::from_secs(5)) {
            Some(Order::Close) => break,
            // El nuevo, al anunciarse, cierra este.
            Some(Order::Renew) => {
                let _ = std::env::current_exe().and_then(|exe| Command::new(exe).arg(link).env(RELIEF, "1").spawn());
            }
            None if activity.is_stuck(STUCK) => instance.set_failing(true),
            None => {}
        }
    }
    state.is_closing.store(true, Ordering::Relaxed);
    stopper.stop();
    // Si solo queda un aviso en pantalla, ya no interesa; si hay una carga a medias, se le da tiempo.
    let start = Instant::now();
    while start.elapsed() < LAST_WORK && !state.is_over.load(Ordering::Relaxed) {
        thread::sleep(Duration::from_millis(50));
    }
    std::process::exit(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passes_requests_between_processes() {
        let path = "C:\\Año 2026\\R1.2$OFICIO$9-2026$La Esperanza$2026$10$22$1.pdf";
        for code in ["1", "2", "3", "4", "0"] {
            let original = SignRequest { path: path.into(), kind: SignKind::from_code(code) };
            assert_eq!(request(&argument(&original).to_string_lossy()), Some(original));
        }
    }

    #[test]
    fn recovers_a_lost_connection() {
        let state = State::default();
        let mut results = vec![Ok(()), Err(Error::new("caída")), Err(Error::new("caída"))];
        let result = keep(&state, false, || {
            // La primera vez conecta; la segunda, todavía no hay red.
            state.set_online(results.len() != 2);
            results.pop().expect("no se intenta más de la cuenta")
        });
        assert!(result.is_ok() && results.is_empty());
        assert!(!state.was_online.load(Ordering::Relaxed));
    }

    #[test]
    fn gives_up_when_it_never_connected() {
        let mut tries = 0;
        let result = keep(&State::default(), false, || {
            tries += 1;
            Err(Error::new("sin red"))
        });
        assert!(result.is_err());
        assert_eq!(tries, FIRST_TRIES);
    }

    #[test]
    fn stops_waiting_when_asked() {
        let state = State { is_closing: true.into(), ..State::default() };
        assert!(keep(&state, false, || Err(Error::new("sin red"))).is_ok());
    }

    #[test]
    fn never_runs_programs() {
        assert!(is_document(Path::new("a.PDF")) && is_document(Path::new("a.docx")));
        for bad in ["a.exe", "a.pdf.lnk", "a", "a.js", "a.app", "a.docm"] {
            assert!(!is_document(Path::new(bad)), "{bad}");
        }
        assert!(is_link("Tramitedoc:?accion=TraDoc") && !is_link("C:\\a.pdf"));
    }
}
