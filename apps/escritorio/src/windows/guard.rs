//! El vigilante: un icono junto al reloj que revisa cada poco lo que hace falta para firmar y lo restablece solo.

use std::cell::RefCell;
use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};
use std::{fs, ptr, thread};

use motor::wide;
use sgd_core::SITES;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_INFO, NIIF_WARNING, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconFromResourceEx, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu,
    DispatchMessageW, GetCursorPos, GetMessageW, GetSystemMetrics, HICON, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING,
    MSG, PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SM_CXSMICON, SetForegroundWindow,
    TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, WM_APP, WM_CLOSE, WM_DESTROY, WM_ENDSESSION,
    WM_LBUTTONUP, WM_RBUTTONUP, WNDCLASSW,
};

use crate::health::{self, Item, Part};
use crate::instances::Event;
use crate::patrol::Patrol;
use crate::theme::Tone;
use crate::{STATUS, link, update};

/// Pone en marcha el vigilante.
pub const WATCH: &str = "--vigilante";
/// Termina el vigilante y los TramiteDoc, para poder actualizar o desinstalar.
pub const CLOSE: &str = "--cerrar";

/// Existe mientras hay un vigilante; al señalarlo, termina.
const EVENT: &str = "SGD.Vigilante";
/// Cada cuánto se miran los programas abiertos y si cambió algún archivo.
const TICK: Duration = Duration::from_secs(5);
/// Cada cuánto se leen los archivos aunque no hayan cambiado: una lista también vence.
const REVIEW: Duration = Duration::from_secs(3600);
/// Cada cuánto se descarga la lista vigente.
const REFRESH: Duration = Duration::from_secs(12 * 3600);
/// Cuánto se espera para volver a intentar lo que no se pudo restablecer.
const RETRY: Duration = Duration::from_secs(300);

/// Mensaje del icono.
const ICON: u32 = WM_APP + 1;
/// Hay algo nuevo que mostrar.
const NEWS: u32 = WM_APP + 2;

const MENU_STATUS: usize = 1;
const MENU_RESET: usize = 2;
const MENU_OPEN: usize = 3;
/// A partir de aquí, cada una de las direcciones del SGD.
const MENU_SITES: usize = 100;

/// Abre el vigilante en otro proceso. Si ya hay uno, el nuevo termina solo.
pub fn start() {
    launch(&[WATCH]);
}

fn launch(args: &[&str]) {
    // Si el programa no se puede abrir a sí mismo no hay a quién avisar.
    let _ = std::env::current_exe().and_then(|exe| Command::new(exe).args(args).spawn());
}

/// Termina el vigilante y los TramiteDoc abiertos.
pub fn close() {
    crate::panel::close();
    if let Some(event) = Event::open(EVENT) {
        event.set();
    }
    crate::instances::current().iter().for_each(crate::instances::Process::ask_close);
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(8)
        && (Event::open(EVENT).is_some() || !crate::instances::current().is_empty())
    {
        thread::sleep(Duration::from_millis(100));
    }
}

/// Lo que muestra el icono.
#[derive(Default)]
struct News {
    items: Vec<Item>,
    /// Aviso pendiente de mostrar, y si es de algo que sigue mal.
    notice: Option<(String, Tone)>,
}

struct Tray {
    window: HWND,
    icon: HICON,
    tone: Option<Tone>,
    /// Mensaje con el que Windows avisa de que la barra de tareas empezó de nuevo.
    restarted: u32,
    news: Arc<Mutex<News>>,
    orders: Sender<()>,
}

thread_local! {
    /// El icono pertenece al hilo de su ventana.
    static TRAY: RefCell<Option<Tray>> = const { RefCell::new(None) };
}

/// Atiende el icono hasta que se pide terminar. No hace nada si ya hay otro vigilante.
pub fn run() {
    let Some(event) = Event::create(EVENT) else { return };
    let class = wide("SGD.Vigilante");
    // SAFETY: cadenas terminadas en NUL, vivas durante las llamadas; la clase usa una función de este módulo.
    let window = unsafe {
        let module = GetModuleHandleW(ptr::null());
        let definition = WNDCLASSW {
            lpfnWndProc: Some(on_message),
            hInstance: module,
            lpszClassName: class.as_ptr(),
            ..Default::default()
        };
        RegisterClassW(&definition);
        let (title, none) = (wide("Vigilante del SGD"), ptr::null_mut());
        CreateWindowExW(0, class.as_ptr(), title.as_ptr(), 0, 0, 0, 0, 0, none, none, module, ptr::null())
    };
    if window.is_null() {
        return health::log("No se pudo abrir el vigilante.");
    }
    let news = Arc::new(Mutex::new(News::default()));
    let (orders, received) = mpsc::channel();
    // SAFETY: cadena terminada en NUL.
    let restarted = unsafe { RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()) };
    let tray = Tray { window, icon: ptr::null_mut(), tone: None, restarted, news: Arc::clone(&news), orders };
    TRAY.set(Some(tray));
    let address = window as usize;
    thread::spawn(move || {
        event.wait(Duration::MAX);
        // SAFETY: si la ventana ya no existe, la llamada solo devuelve un error.
        unsafe { PostMessageW(address as HWND, WM_CLOSE, 0, 0) };
        // El aviso existe hasta el final: así, quien pidió cerrar sabe cuándo terminó.
        thread::sleep(Duration::MAX);
    });
    thread::spawn(move || watch(address, &news, &received));
    let mut message = MSG::default();
    // SAFETY: mensajes de este hilo, en una estructura local.
    unsafe {
        while GetMessageW(&mut message, ptr::null_mut(), 0, 0) > 0 {
            DispatchMessageW(&message);
        }
    }
}

/// Lo que cambió desde la última vez se nota en la fecha y el tamaño de los archivos.
fn stamps() -> Vec<(PathBuf, Option<(SystemTime, u64)>)> {
    let stamp = |file: &PathBuf| fs::metadata(file).ok().and_then(|m| Some((m.modified().ok()?, m.len())));
    health::files().into_iter().map(|f| (f.clone(), stamp(&f))).collect()
}

/// Revisa y restablece, sin parar.
fn watch(window: usize, news: &Mutex<News>, orders: &mpsc::Receiver<()>) {
    let mut files = Vec::new();
    let mut seen = None;
    let mut reviewed = Instant::now();
    let mut refresh_at = Instant::now();
    // Lo que no se pudo restablecer y cuándo se intentó.
    let mut failed: Vec<(Part, Instant)> = Vec::new();
    let mut patrol = Patrol::default();
    // La versión nueva de la que ya se avisó.
    let mut announced = None;
    loop {
        let now = stamps();
        if seen.as_ref() != Some(&now) || reviewed.elapsed() >= REVIEW {
            files = health::check_files();
            (seen, reviewed) = (Some(now), Instant::now());
        }
        let mut items = files.clone();
        items.extend(health::check_programs());
        let mut notice = patrol.round();
        failed.retain(|(_, at)| at.elapsed() < RETRY);
        let broken: Vec<Item> = items.iter().filter(|i| i.tone != Tone::Good && i.is_repairable).cloned().collect();
        for item in broken {
            if failed.iter().any(|(part, _)| *part == item.part) {
                continue;
            }
            let title = item.part.title();
            match health::repair(item.part) {
                Ok(()) => {
                    health::log(&format!("{title}: {} Restablecido.", item.detail));
                    notice = Some((format!("{title}: se restableció solo."), Tone::Good));
                }
                Err(e) => {
                    health::log(&format!("{title}: {} No se pudo restablecer: {e}", item.detail));
                    notice = Some((format!("{title}: {} {e}", item.detail), Tone::Warning));
                    failed.push((item.part, Instant::now()));
                }
            }
        }
        if notice.is_some() {
            // Antes de leerlos: si un archivo cambia mientras tanto, se vuelve a revisar en la vuelta siguiente.
            seen = Some(stamps());
            items = health::check();
            files = items.iter().filter(|i| health::is_file(i.part)).cloned().collect();
        }
        publish(window, news, items, notice);
        if Instant::now() >= refresh_at {
            // Sin conexión se sigue con la guardada. Al encender la PC la red puede tardar: se intenta otra vez pronto.
            let wait = if health::download_list().is_ok() { REFRESH } else { RETRY };
            refresh_at = Instant::now() + wait;
            // Sin conexión, o si no hay ninguna publicada, no hay nada que contar.
            if let Ok(Some(new)) = update::check()
                && announced.as_ref() != Some(&new)
            {
                let text = format!("Hay una versión nueva ({}). Haz clic en el icono para actualizar.", new.version);
                publish(window, news, health::check(), Some((text, Tone::Good)));
                announced = Some(new);
            }
        }
        match orders.recv_timeout(TICK) {
            Ok(()) => {
                let problems = health::reset();
                let notice = if problems.is_empty() {
                    ("Todo quedó restablecido. Si el SGD estaba abierto, actualiza la página.".into(), Tone::Good)
                } else {
                    (problems.join("\n"), Tone::Warning)
                };
                failed.clear();
                seen = None;
                publish(window, news, health::check(), Some(notice));
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

fn publish(window: usize, news: &Mutex<News>, items: Vec<Item>, notice: Option<(String, Tone)>) {
    {
        let mut news = news.lock().expect("ningún hilo falla con las novedades en la mano");
        news.items = items;
        // Un aviso que no se llegó a mostrar no se pierde.
        news.notice = notice.or(news.notice.take());
    }
    // SAFETY: si la ventana ya no existe, la llamada solo devuelve un error.
    unsafe { PostMessageW(window as HWND, NEWS, 0, 0) };
}

/// Copia un texto en un campo de tamaño fijo, terminado en NUL.
fn put(field: &mut [u16], text: &str) {
    let text: Vec<u16> = text.encode_utf16().take(field.len() - 1).collect();
    field.fill(0);
    field[..text.len()].copy_from_slice(&text);
}

impl Tray {
    fn data(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.window,
            uID: 1,
            uCallbackMessage: ICON,
            hIcon: self.icon,
            ..Default::default()
        }
    }

    /// Actualiza el icono y muestra el aviso pendiente.
    fn refresh(&mut self) {
        let (items, notice) = {
            let mut news = self.news.lock().expect("ningún hilo falla con las novedades en la mano");
            (news.items.clone(), news.notice.take())
        };
        let tone = health::worst(&items);
        if self.tone != Some(tone) {
            let old = std::mem::replace(&mut self.icon, draw(tone));
            let mut data = self.data();
            data.uFlags = NIF_ICON | NIF_MESSAGE;
            // SAFETY: estructura local con su tamaño declarado; el icono anterior es propio y ya no se muestra.
            unsafe {
                // Al arrancar Windows, la barra puede no estar lista: se intenta otra vez en la próxima revisión.
                let is_shown = Shell_NotifyIconW(NIM_MODIFY, &data) != 0 || Shell_NotifyIconW(NIM_ADD, &data) != 0;
                self.tone = is_shown.then_some(tone);
                if !old.is_null() {
                    DestroyIcon(old);
                }
            }
        }
        let problem = items.iter().find(|i| i.tone == tone && tone != Tone::Good);
        let mut data = self.data();
        data.uFlags = NIF_TIP | NIF_SHOWTIP;
        match problem {
            Some(item) => put(&mut data.szTip, &format!("SGD Firma\n{}: {}", item.part.title(), item.detail)),
            None => put(&mut data.szTip, "SGD Firma\nTodo en orden para firmar"),
        }
        if let Some((text, tone)) = notice {
            data.uFlags |= NIF_INFO;
            data.dwInfoFlags = if tone == Tone::Good { NIIF_INFO } else { NIIF_WARNING };
            put(&mut data.szInfoTitle, "SGD Firma");
            put(&mut data.szInfo, &text);
        }
        // SAFETY: estructura local con su tamaño declarado.
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
    }

    fn remove(&self) {
        // SAFETY: estructura local con su tamaño declarado.
        unsafe { Shell_NotifyIconW(NIM_DELETE, &self.data()) };
    }
}

/// Muestra el menú junto al ratón y devuelve lo elegido.
fn menu(window: HWND, status: &str) -> usize {
    // SAFETY: menú propio, que se destruye al terminar; cadenas vivas durante cada llamada.
    unsafe {
        let menu = CreatePopupMenu();
        let add = |flags, id, text: &str| AppendMenuW(menu, flags, id, wide(text).as_ptr());
        add(MF_STRING | MF_GRAYED, 0, status);
        AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
        // Se destruye con el menú del que cuelga.
        let sites = CreatePopupMenu();
        for (i, site) in SITES.iter().enumerate() {
            AppendMenuW(sites, MF_STRING, MENU_SITES + i, wide(site.server).as_ptr());
        }
        add(MF_POPUP, sites as usize, "Abrir el SGD");
        add(MF_STRING, MENU_OPEN, "Abrir SGD Firma");
        AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
        add(MF_STRING, MENU_STATUS, "Ver estado y restablecer…");
        add(MF_STRING, MENU_RESET, "Restablecer todo (TSL y TramiteDoc)");
        let mut point = POINT::default();
        GetCursorPos(&mut point);
        // Sin esto el menú no se cierra al pulsar fuera.
        SetForegroundWindow(window);
        let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
        let chosen = TrackPopupMenu(menu, flags, point.x, point.y, 0, window, ptr::null());
        DestroyMenu(menu);
        usize::try_from(chosen).unwrap_or(0)
    }
}

unsafe extern "system" fn on_message(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // Mientras el menú está abierto llegan otros mensajes: nada queda prestado al mostrarlo.
    let with = |f: &mut dyn FnMut(&mut Tray)| {
        TRAY.with(|t| {
            if let Ok(mut tray) = t.try_borrow_mut()
                && let Some(tray) = tray.as_mut()
            {
                f(tray);
            }
        });
    };
    match message {
        NEWS => with(&mut |t| t.refresh()),
        // Con uno o dos clics: si ya está abierta, la segunda termina sola.
        ICON if lparam as u32 == WM_LBUTTONUP => launch(&[STATUS]),
        ICON if lparam as u32 == WM_RBUTTONUP => {
            let mut status = "Revisando…";
            with(&mut |t| {
                status = match t.tone {
                    Some(Tone::Good) => "Todo en orden para firmar",
                    Some(_) => "Hay algo por restablecer",
                    None => "Revisando…",
                }
            });
            match menu(window, status) {
                MENU_STATUS => launch(&[STATUS]),
                MENU_OPEN => launch(&[]),
                MENU_RESET => with(&mut |t| {
                    // El hilo que revisa dura tanto como el programa.
                    let _ = t.orders.send(());
                }),
                chosen => {
                    // Con el navegador predeterminado de Windows.
                    if let Some(site) = chosen.checked_sub(MENU_SITES).and_then(|i| SITES.get(i))
                        && let Err(e) = crate::system::open(site.home.as_ref())
                    {
                        health::log(&e);
                    }
                }
            }
        }
        WM_DESTROY => {
            with(&mut |t| t.remove());
            // SAFETY: sin punteros.
            unsafe { PostQuitMessage(0) };
        }
        // Windows se apaga, o el instalador necesita los archivos.
        WM_ENDSESSION if wparam != 0 => {
            with(&mut |t| t.remove());
            std::process::exit(0);
        }
        _ => {
            let mut is_restarted = false;
            with(&mut |t| {
                is_restarted = message == t.restarted;
                if is_restarted {
                    t.tone = None;
                    t.refresh();
                }
            });
            if !is_restarted {
                // SAFETY: los mismos argumentos que dio Windows.
                return unsafe { DefWindowProcW(window, message, wparam, lparam) };
            }
        }
    }
    0
}

/// Trazos de la marca de cada estado, en una cuadrícula de lado 1.
fn strokes(tone: Tone) -> &'static [[f32; 4]] {
    match tone {
        Tone::Good => &[[0.27, 0.53, 0.43, 0.69], [0.43, 0.69, 0.74, 0.34]],
        Tone::Warning => &[[0.5, 0.22, 0.5, 0.55], [0.5, 0.76, 0.5, 0.77]],
        Tone::Bad => &[[0.31, 0.31, 0.69, 0.69], [0.69, 0.31, 0.31, 0.69]],
    }
}

/// El logo del SGD con el estado en un círculo, del tamaño que usa la barra de tareas.
fn picture(tone: Tone, side: u32) -> image::RgbaImage {
    /// Diámetro del círculo de estado, abajo a la derecha: tapa el escudo del logo, que en pequeño no se distingue.
    const BADGE: f32 = 0.6;
    /// Borde blanco que lo separa del logo, y mitad del grosor de los trazos; ambos, respecto al círculo.
    const BORDER: f32 = 0.075;
    const HALF: f32 = 0.075;
    let color: [u8; 3] = match tone {
        Tone::Good => [0x1E, 0x9E, 0x4F],
        Tone::Warning => [0xE0, 0x7B, 0x00],
        Tone::Bad => [0xC0, 0x15, 0x2B],
    };
    let logo = image::load_from_memory(include_bytes!("../../recursos/iconos/bandeja.png"));
    let logo = logo.expect("el logo viene dentro del programa y una prueba lo abre");
    let mut picture = logo.resize_exact(side, side, image::imageops::FilterType::Lanczos3).into_rgba8();
    let size = side as f32 * BADGE;
    let start = side as f32 - size;
    // Cuánto de un punto cubre una forma, según lo que le falta para su borde.
    let cover = |distance: f32| (0.5 - distance * size).clamp(0.0, 1.0);
    for (x, y, pixel) in picture.enumerate_pixels_mut() {
        let (px, py) = ((x as f32 + 0.5 - start) / size, (y as f32 + 0.5 - start) / size);
        let mark = strokes(tone).iter().map(|&[ax, ay, bx, by]| {
            let (dx, dy) = (bx - ax, by - ay);
            let t = (((px - ax) * dx + (py - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
            (px - ax - t * dx).hypot(py - ay - t * dy) - HALF
        });
        let center = (px - 0.5).hypot(py - 0.5);
        let badge = cover(center - 0.5);
        let tint = cover(center - 0.5 + BORDER) * (1.0 - cover(mark.fold(f32::MAX, f32::min)));
        let under = f32::from(pixel[3]) / 255.0 * (1.0 - badge);
        let alpha = badge + under;
        if alpha <= 0.0 {
            continue;
        }
        for (channel, color) in pixel.0.iter_mut().zip(color) {
            let over = 255.0 + (f32::from(color) - 255.0) * tint;
            *channel = ((over * badge + f32::from(*channel) * under) / alpha).round() as u8;
        }
        pixel[3] = (alpha * 255.0).round() as u8;
    }
    picture
}

/// Nulo si no se pudo: el icono queda en blanco, con su texto y su menú.
fn draw(tone: Tone) -> HICON {
    /// Versión del formato de los iconos, la única que existe.
    const VERSION: u32 = 0x0003_0000;
    // SAFETY: sin punteros.
    let side = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16);
    let mut data = std::io::Cursor::new(Vec::new());
    if picture(tone, side as u32).write_to(&mut data, image::ImageFormat::Png).is_err() {
        return ptr::null_mut();
    }
    let data = data.into_inner();
    // SAFETY: imagen completa con su longitud; Windows la copia.
    unsafe { CreateIconFromResourceEx(data.as_ptr(), data.len() as u32, 1, VERSION, side, side, 0) }
}

/// Lo que se hace al abrir cualquier parte del programa instalado: que haya un vigilante.
pub fn ensure() {
    if link::is_installed() && Event::open(EVENT).is_none() {
        start();
    }
}

#[cfg(test)]
mod tests {
    use image::GenericImageView as _;

    use super::*;

    #[test]
    fn draws_every_state() {
        for tone in [Tone::Good, Tone::Warning, Tone::Bad] {
            for side in [16, 20, 24, 32] {
                let image = picture(tone, side);
                assert!(image.get_pixel(0, 0)[3] < 40, "la esquina es transparente");
                let center = (side as f32 * 0.7) as u32;
                let badge = image.view(center - 3, center - 3, 6, 6).to_image();
                assert!(badge.pixels().any(|p| p.0[..3].iter().all(|&c| c > 150)), "{tone:?} de {side} tiene su marca");
                if let Some(folder) = std::env::var_os("SGD_ICONOS") {
                    let file = PathBuf::from(folder).join(format!("{tone:?}-{side}.png"));
                    image.save(file).expect("se guarda");
                }
            }
            let icon = draw(tone);
            assert!(!icon.is_null());
            // SAFETY: icono propio.
            unsafe { DestroyIcon(icon) };
        }
    }

    #[test]
    fn cuts_long_texts() {
        let mut field = [7_u16; 8];
        put(&mut field, "Restablecer");
        assert_eq!(String::from_utf16_lossy(&field), "Restabl\0");
    }
}
