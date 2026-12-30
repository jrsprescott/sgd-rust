//! Complementos del SGD en un solo programa.
//!
//! Sin argumentos, o con documentos, es la ventana de firma. Con un enlace `Tramitedoc:` atiende a la web sin ventana,
//! y cuando esta pide una firma se abre otra vez con [`session::SIGN`].
#![cfg_attr(windows, windows_subsystem = "windows")]

mod dialogs;
#[cfg(windows)]
#[path = "windows/guard.rs"]
mod guard;
mod health;
#[cfg(windows)]
#[path = "windows/instances.rs"]
mod instances;
#[cfg(windows)]
#[path = "windows/link.rs"]
mod link;
#[cfg(target_os = "macos")]
#[path = "portatil/links.rs"]
mod links;
mod manager;
#[cfg(windows)]
#[path = "windows/panel.rs"]
mod panel;
#[cfg(windows)]
#[path = "windows/patrol.rs"]
mod patrol;
#[cfg_attr(windows, path = "windows/print.rs")]
#[cfg_attr(not(windows), path = "portatil/print.rs")]
mod print;
mod session;
mod system;
mod theme;
mod ui;
#[cfg(windows)]
#[path = "windows/update.rs"]
mod update;
mod viewer;
mod window;

use eframe::{NativeOptions, Renderer, egui};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// Pide dibujar con OpenGL, cuando DirectX no se pudo iniciar.
const OPENGL: &str = "--opengl";
/// Abre junto al reloj la ventana con el estado.
#[cfg(windows)]
const STATUS: &str = "--estado";

fn main() {
    #[cfg(windows)]
    match std::env::args().nth(1).as_deref() {
        Some(guard::WATCH) => return guard::run(),
        Some(guard::CLOSE) => return guard::close(),
        _ => guard::ensure(),
    }
    if let Some(link) = std::env::args().nth(1).filter(|a| session::is_link(a)) {
        if let Err(e) = session::run(&link) {
            dialogs::alert(&e.to_string());
        }
        return;
    }
    #[cfg(target_os = "macos")]
    let _links = links::listen();
    let (flags, files): (Vec<String>, Vec<String>) = std::env::args().skip(1).partition(|a| a.starts_with("--"));
    let is_opengl = flags.iter().any(|a| a == OPENGL);
    let is_order = flags.iter().any(|a| a == session::SIGN);
    #[cfg(windows)]
    let is_panel = flags.iter().any(|a| a == STATUS);
    #[cfg(not(windows))]
    let is_panel = false;
    #[cfg(windows)]
    if is_panel && !panel::claim() {
        return;
    }
    let work = if is_order {
        ui::Work::Sgd(files.iter().filter_map(|f| session::request(f)).collect())
    } else {
        ui::Work::Files(files.into_iter().map(Into::into).collect())
    };
    let icon = image::load_from_memory(include_bytes!("../recursos/iconos/icon.png")).map(|i| i.into_rgba8());
    let mut viewport = egui::ViewportBuilder::default().with_title(ui::TITLE).with_min_inner_size([480.0, 320.0]);
    if let Ok(icon) = icon {
        let (width, height) = icon.dimensions();
        viewport = viewport.with_icon(egui::IconData { rgba: icon.into_raw(), width, height });
    }
    if is_order {
        // El navegador está delante; la ventana sale encima y luego se comporta como las demás.
        viewport = viewport.with_always_on_top();
    }
    #[cfg(windows)]
    if is_panel {
        // Se muestra cuando ya está en su sitio.
        viewport = viewport.with_min_inner_size([200.0, 200.0]).with_inner_size(panel::SIZE).with_decorations(false);
        viewport = viewport.with_resizable(false).with_always_on_top().with_taskbar(false);
    }
    let at = test_position();
    if at.is_some() {
        viewport = viewport.with_active(false);
    }
    let options = NativeOptions {
        viewport,
        renderer: if is_opengl { Renderer::Glow } else { Renderer::Wgpu },
        ..Default::default()
    };
    let result = eframe::run_native(
        "SGD",
        options,
        Box::new(move |cc| {
            let window = match cc.window_handle().map(|h| h.as_raw()) {
                Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
                _ => 0,
            };
            #[cfg(windows)]
            if is_panel {
                window::dock(window, panel::SIZE[0], panel::SIZE[1]);
                return Ok(Box::new(panel::Panel::new(&cc.egui_ctx)));
            }
            window::open(window, at);
            Ok(Box::new(ui::App::new(&cc.egui_ctx, window, work)))
        }),
    );
    if let Err(e) = result {
        // La ventana no se puede volver a crear en el mismo proceso.
        let retried = !is_opengl
            && std::env::current_exe()
                .and_then(|exe| std::process::Command::new(exe).args(std::env::args().skip(1)).arg(OPENGL).spawn())
                .is_ok();
        if !retried {
            dialogs::alert(&format!("No se pudo abrir la ventana en este equipo: {e}"));
        }
    }
}

/// Monitor para las pruebas visuales, como `x,y`. No existe en la versión entregada.
fn test_position() -> Option<(i32, i32)> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let text = std::env::var("FIRMAPERU_MONITOR").ok()?;
    let (x, y) = text.split_once(',')?;
    Some((x.parse().ok()?, y.parse().ok()?))
}
