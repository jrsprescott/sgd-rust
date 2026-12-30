//! Los TramiteDoc abiertos en esta sesión de Windows: uno por cada cuenta con la que se entró al SGD.
//!
//! Cada uno crea avisos (eventos) con su número de proceso. Quien los encuentra abiertos sabe que ahí hay un TramiteDoc
//! y cómo está, y puede pedirle que termine sin cortarle una carga a medias.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::ptr;
use std::time::{Duration, Instant};

use motor::wide;
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, FILETIME, GetLastError, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
    WAIT_TIMEOUT,
};
use windows_sys::Win32::NetworkManagement::IpHelper::{GetExtendedTcpTable, TCP_TABLE_OWNER_PID_CONNECTIONS};
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows_sys::Win32::System::Threading::{
    CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, GetProcessTimes, INFINITE, OpenEventW, OpenProcess,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, ReleaseMutex, ResetEvent, SetEvent,
    TerminateProcess, WaitForMultipleObjects, WaitForSingleObject,
};

/// Cuánto se espera a que se despida el TramiteDoc anterior antes de conectar el nuevo.
const FAREWELL: Duration = Duration::from_secs(5);
/// Nombre del programa original.
const ORIGINAL: &str = "Tramitedoc.exe";
/// Permiso para esperar un evento.
const SYNCHRONIZE: u32 = 0x0010_0000;

/// Objeto de Windows que se cierra solo.
struct Handle(HANDLE);

// SAFETY: es un número del proceso entero; Windows admite usarlo desde cualquier hilo.
unsafe impl Send for Handle {}
// SAFETY: igual que arriba; las funciones que lo reciben se pueden llamar a la vez.
unsafe impl Sync for Handle {}

impl Handle {
    fn new(handle: HANDLE) -> Option<Self> {
        (!handle.is_null() && handle != INVALID_HANDLE_VALUE).then_some(Self(handle))
    }

    /// Si quedó señalado antes de `time`.
    fn wait(&self, time: Duration) -> bool {
        let time = u32::try_from(time.as_millis()).unwrap_or(INFINITE);
        // SAFETY: identificador abierto.
        unsafe { WaitForSingleObject(self.0, time) == WAIT_OBJECT_0 }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: identificador propio, que nadie usa después.
        unsafe { CloseHandle(self.0) };
    }
}

/// Aviso con nombre entre procesos del mismo usuario. Queda señalado hasta que se borra.
pub struct Event(Handle);

impl Event {
    /// Crea el aviso. Nada si ya existía, o si no se puede.
    pub fn create(name: &str) -> Option<Self> {
        let name = wide(&format!("Local\\{name}"));
        // SAFETY: nombre terminado en NUL, vivo durante la llamada; el error se lee justo después.
        let (handle, code) = unsafe { (CreateEventW(ptr::null(), 1, 0, name.as_ptr()), GetLastError()) };
        let event = Handle::new(handle)?;
        (code != ERROR_ALREADY_EXISTS).then_some(Self(event))
    }

    /// El aviso que creó otro proceso.
    pub fn open(name: &str) -> Option<Self> {
        let name = wide(&format!("Local\\{name}"));
        // SAFETY: nombre terminado en NUL, vivo durante la llamada.
        Handle::new(unsafe { OpenEventW(SYNCHRONIZE | EVENT_MODIFY_STATE, 0, name.as_ptr()) }).map(Self)
    }

    pub fn set(&self) {
        // SAFETY: identificador abierto.
        unsafe { SetEvent(self.0.0) };
    }

    pub fn clear(&self) {
        // SAFETY: identificador abierto.
        unsafe { ResetEvent(self.0.0) };
    }

    pub fn is_set(&self) -> bool {
        self.0.wait(Duration::ZERO)
    }

    pub fn wait(&self, time: Duration) -> bool {
        self.0.wait(time)
    }
}

fn close_name(pid: u32) -> String {
    format!("SGD.TramiteDoc.Cerrar.{pid}")
}

fn renew_name(pid: u32) -> String {
    format!("SGD.TramiteDoc.Renovar.{pid}")
}

fn online_name(pid: u32) -> String {
    format!("SGD.TramiteDoc.Conectado.{pid}")
}

fn failing_name(pid: u32) -> String {
    format!("SGD.TramiteDoc.Fallo.{pid}")
}

/// `id` distingue un ingreso al SGD de otro: véase [`sgd_core::Launch::id`].
fn account_name(pid: u32, id: u64) -> String {
    format!("SGD.TramiteDoc.Cuenta.{pid}.{id:016x}")
}

/// Lo que se le pide a un TramiteDoc desde fuera.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    /// Terminar: hay otro más reciente de la misma cuenta.
    Close,
    /// Empezar de nuevo, con el mismo enlace.
    Renew,
}

/// Este proceso, anunciado como el TramiteDoc que atiende a una cuenta del SGD.
pub struct Instance {
    close: Event,
    renew: Event,
    online: Event,
    failing: Event,
    _account: Event,
}

impl Instance {
    /// Se anuncia y pide a los anteriores de la misma cuenta que terminen. Espera un momento a que lo hagan.
    pub fn announce(id: u64) -> Option<Self> {
        let pid = std::process::id();
        let name = wide("Local\\SGD.TramiteDoc.Turno");
        // SAFETY: nombre terminado en NUL, vivo durante la llamada.
        let turn = Handle::new(unsafe { CreateMutexW(ptr::null(), 0, name.as_ptr()) })?;
        // De uno en uno: si dos se abren a la vez, el segundo cierra al primero y no se cierran entre sí.
        turn.wait(FAREWELL);
        let instance = (|| {
            Some(Self {
                close: Event::create(&close_name(pid))?,
                renew: Event::create(&renew_name(pid))?,
                online: Event::create(&online_name(pid))?,
                failing: Event::create(&failing_name(pid))?,
                _account: Event::create(&account_name(pid, id))?,
            })
        })();
        let is_older = |p: &Process| p.pid != pid && Event::open(&account_name(p.pid, id)).is_some();
        let others: Vec<Process> = current().into_iter().filter(is_older).collect();
        others.iter().for_each(Process::ask_close);
        // SAFETY: turno propio; si la espera venció no es nuestro y la llamada solo devuelve un error.
        unsafe { ReleaseMutex(turn.0) };
        let start = Instant::now();
        for other in &others {
            other.handle.wait(FAREWELL.saturating_sub(start.elapsed()));
        }
        instance
    }

    /// Dice si ahora hay conexión con el SGD.
    pub fn set_online(&self, is_online: bool) {
        if is_online { self.online.set() } else { self.online.clear() }
    }

    /// Dice si los documentos no están llegando.
    pub fn set_failing(&self, is_failing: bool) {
        if is_failing { self.failing.set() } else { self.failing.clear() }
    }

    /// Espera hasta que alguien pida algo, como mucho `time`.
    pub fn next_order(&self, time: Duration) -> Option<Order> {
        let time = u32::try_from(time.as_millis()).unwrap_or(INFINITE);
        let events = [self.close.0.0, self.renew.0.0];
        // SAFETY: dos identificadores abiertos mientras viva `self`.
        let which = unsafe { WaitForMultipleObjects(2, events.as_ptr(), 0, time) };
        if which == WAIT_TIMEOUT {
            return None;
        }
        if which == WAIT_OBJECT_0 + 1 {
            self.renew.clear();
            return Some(Order::Renew);
        }
        Some(Order::Close)
    }
}

/// Un programa en marcha.
pub struct Process {
    pid: u32,
    /// El que lo abrió.
    parent: u32,
    /// Cuándo empezó, en unidades de Windows.
    started: u64,
    handle: Handle,
}

impl Process {
    fn open(pid: u32, parent: u32) -> Option<Self> {
        let rights = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE | PROCESS_TERMINATE;
        // SAFETY: sin punteros.
        let handle = Handle::new(unsafe { OpenProcess(rights, 0, pid) })?;
        let mut times = [FILETIME::default(); 4];
        let [created, exited, kernel, user] = &mut times;
        // SAFETY: cuatro estructuras locales que recibe la llamada.
        unsafe { GetProcessTimes(handle.0, created, exited, kernel, user) };
        let started = u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime);
        Some(Self { pid, parent, started, handle })
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    pub fn parent(&self) -> u32 {
        self.parent
    }

    /// Le pide que termine cuando acabe lo que está haciendo.
    pub fn ask_close(&self) {
        if let Some(event) = Event::open(&close_name(self.pid)) {
            event.set();
        }
    }

    /// Le pide que empiece de nuevo.
    pub fn ask_renew(&self) {
        if let Some(event) = Event::open(&renew_name(self.pid)) {
            event.set();
        }
    }

    pub fn is_online(&self) -> bool {
        Event::open(&online_name(self.pid)).is_some_and(|e| e.is_set())
    }

    /// Los documentos no le llegan, aunque parezca conectado.
    pub fn is_failing(&self) -> bool {
        Event::open(&failing_name(self.pid)).is_some_and(|e| e.is_set())
    }

    /// Ya le pidieron terminar.
    pub fn is_closing(&self) -> bool {
        Event::open(&close_name(self.pid)).is_some_and(|e| e.is_set())
    }

    /// Lo termina sin avisar: el programa original no entiende avisos, y uno colgado no los atiende.
    pub fn kill(&self) {
        // SAFETY: identificador abierto con permiso para terminarlo.
        unsafe { TerminateProcess(self.handle.0, 0) };
    }
}

/// Programas de este usuario con ese nombre, del más antiguo al más reciente.
fn running(name: &str) -> Vec<Process> {
    let session = |pid: u32| {
        let mut id = 0;
        // SAFETY: número local que recibe la llamada.
        (unsafe { ProcessIdToSessionId(pid, &mut id) } != 0).then_some(id)
    };
    let own = session(std::process::id());
    let mut found = Vec::new();
    // SAFETY: sin punteros.
    let Some(all) = Handle::new(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else { return found };
    let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    // SAFETY: estructura local con su tamaño declarado.
    let mut is_more = unsafe { Process32FirstW(all.0, &mut entry) } != 0;
    while is_more {
        let end = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
        let file = OsString::from_wide(&entry.szExeFile[..end]);
        if file.eq_ignore_ascii_case(name) && session(entry.th32ProcessID) == own {
            found.extend(Process::open(entry.th32ProcessID, entry.th32ParentProcessID));
        }
        // SAFETY: igual que arriba.
        is_more = unsafe { Process32NextW(all.0, &mut entry) } != 0;
    }
    found.sort_by_key(|p| p.started);
    found
}

/// Los TramiteDoc de este programa.
pub fn current() -> Vec<Process> {
    let program = std::env::current_exe().ok();
    let name = program.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned());
    let all = running(&name.unwrap_or_default());
    all.into_iter().filter(|p| Event::open(&close_name(p.pid)).is_some()).collect()
}

/// Los del programa original.
pub fn original() -> Vec<Process> {
    running(ORIGINAL)
}

/// Procesos con alguna conexión abierta. Nada si Windows no lo dice.
///
/// Es la única forma de saber desde fuera si el TramiteDoc original sigue en verde: cuando pierde la conexión no la
/// recupera, pero sigue abierto.
pub fn connected() -> Option<Vec<u32>> {
    let mut found = connections(u32::from(AF_INET), 6, 0, 5)?;
    // En una red sin IPv6 esta tabla puede faltar.
    found.extend(connections(u32::from(AF_INET6), 14, 12, 13).unwrap_or_default());
    Some(found)
}

/// Lee una tabla de Windows: filas de `width` números, con el estado y el proceso en esas posiciones.
fn connections(family: u32, width: usize, state: usize, pid: usize) -> Option<Vec<u32>> {
    /// Conexión establecida.
    const ESTABLISHED: u32 = 5;
    let mut data = vec![0_u32; 4096];
    // Entre una llamada y otra pueden abrirse más conexiones.
    for _ in 0..4 {
        let mut size = u32::try_from(data.len() * 4).ok()?;
        let (table, kind) = (data.as_mut_ptr().cast(), TCP_TABLE_OWNER_PID_CONNECTIONS);
        // SAFETY: memoria propia, alineada a 4 como piden las tablas, con su tamaño en bytes.
        let code = unsafe { GetExtendedTcpTable(table, &mut size, 0, family, kind, 0) };
        if code == 0 {
            let count = *data.first()? as usize;
            let rows = data[1..].chunks_exact(width).take(count);
            return Some(rows.filter(|r| r[state] == ESTABLISHED).map(|r| r[pid]).collect());
        }
        data.resize(size as usize / 4 + 1024, 0);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_have_one_owner() {
        let name = format!("SGD.Prueba.{}", std::process::id());
        let mine = Event::create(&name).expect("se crea");
        assert!(Event::create(&name).is_none(), "el segundo no es el dueño");
        Event::open(&name).expect("existe").set();
        assert!(mine.is_set());
        mine.clear();
        assert!(!mine.is_set());
        drop(mine);
        assert!(Event::open(&name).is_none(), "desaparece con su dueño");
    }

    #[test]
    fn sees_open_connections() {
        let own = std::process::id();
        for address in ["127.0.0.1:0", "[::1]:0"] {
            let Ok(server) = std::net::TcpListener::bind(address) else { continue };
            let before = connected().expect("hay tabla").iter().filter(|&&p| p == own).count();
            let client = std::net::TcpStream::connect(server.local_addr().expect("dirección")).expect("conecta");
            let after = connected().expect("hay tabla").iter().filter(|&&p| p == own).count();
            assert!(after > before, "{address}");
            drop(client);
        }
    }

    #[test]
    fn finds_programs_by_name() {
        let own = std::env::current_exe().expect("ruta propia");
        let name = own.file_name().expect("tiene nombre").to_string_lossy().to_uppercase();
        assert!(running(&name).iter().any(|p| p.pid == std::process::id() && p.started > 0));
        assert!(running("no-existe.exe").is_empty());
    }
}
