//! La ventana pequeña que se abre junto al reloj: el estado de cada cosa, con casillas para elegir qué restablecer.

use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Align2, Button, CentralPanel, Color32, CursorIcon, FontId, Frame, Image, Key, Label, Layout, Margin,
    Response, RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui, vec2,
};
use sgd_core::SITES;

use crate::health::{self, Item, Part};
use crate::instances::Event;
use crate::theme::{self, Tone};
use crate::update::{self, Update};

/// Ancho y alto, en puntos.
pub const SIZE: [f32; 2] = [384.0, 610.0];
/// Lado del logo.
const LOGO: f32 = 76.0;
/// Existe mientras la ventana está abierta; al señalarlo, se cierra.
const EVENT: &str = "SGD.Panel";
/// Cada cuánto se revisa todo mientras está abierta.
const REVIEW: Duration = Duration::from_secs(5);

/// Tiempo desde que se abre en que perder el foco no la cierra.
const SETTLE: Duration = Duration::from_secs(1);

/// Cierra la ventana, si está abierta.
pub fn close() {
    if let Some(event) = Event::open(EVENT) {
        event.set();
    }
}

/// Reserva la única ventana de este tipo. Devuelve `false` si ya hay una.
pub fn claim() -> bool {
    let Some(event) = Event::create(EVENT) else { return false };
    thread::spawn(move || {
        event.wait(Duration::MAX);
        std::process::exit(0);
    });
    true
}

/// Una versión nueva y qué se está haciendo con ella.
enum News {
    Checking(Receiver<Result<Option<Update>, String>>),
    /// Ya es la última.
    Current,
    /// No se pudo saber.
    Unknown,
    Ready(Update),
    Installing(Update, Receiver<Result<(), String>>),
}

/// Lo que se encontró y, si se restableció algo, lo que no se pudo.
type Found = (Vec<Item>, Option<Vec<String>>);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Health,
    Open,
    Computer,
}

pub struct Panel {
    tab: Tab,
    news: News,
    logo: Option<egui::TextureHandle>,
    items: Vec<Item>,
    /// Lo que el usuario desmarcó: al abrir está todo marcado.
    unmarked: Vec<Part>,
    task: Option<Receiver<Found>>,
    is_restoring: bool,
    checked: Instant,
    /// Resultado de lo último que se pidió.
    result: Option<(String, Tone)>,
    has_focus: bool,
    opened: Instant,
}

impl Panel {
    pub fn new(ctx: &egui::Context) -> Self {
        theme::apply(ctx);
        let logo = image::load_from_memory(include_bytes!("../../recursos/iconos/panel.png")).ok().map(|logo| {
            let small = logo.resize(152, 152, image::imageops::FilterType::Lanczos3).into_rgba8();
            let image = egui::ColorImage::from_rgba_unmultiplied([152, 152], &small);
            ctx.load_texture("logo", image, egui::TextureOptions::LINEAR)
        });
        let mut panel = Self {
            tab: Tab::Health,
            news: News::Checking(in_background(ctx, update::check)),
            logo,
            items: Vec::new(),
            unmarked: Vec::new(),
            task: None,
            is_restoring: false,
            checked: Instant::now(),
            result: None,
            has_focus: false,
            opened: Instant::now(),
        };
        #[cfg(feature = "pruebas")]
        match std::env::var("SGD_PESTANA").as_deref() {
            Ok("abrir") => panel.tab = Tab::Open,
            Ok("equipo") => panel.tab = Tab::Computer,
            _ => {}
        }
        panel.start(ctx, None);
        panel
    }

    /// Revisa todo en otro hilo, después de restablecer `parts` si se piden.
    fn start(&mut self, ctx: &egui::Context, parts: Option<Vec<Part>>) {
        self.is_restoring = parts.is_some();
        self.task = Some(in_background(ctx, move || {
            let failed = parts.map(|p| health::restore(&p));
            (health::check(), failed)
        }));
    }

    fn receive(&mut self, ctx: &egui::Context) {
        match self.task.as_ref().map(Receiver::try_recv) {
            Some(Ok((items, failed))) => {
                self.items = items;
                (self.task, self.is_restoring, self.checked) = (None, false, Instant::now());
                if let Some(failed) = failed {
                    self.result = Some(if failed.is_empty() {
                        ("Restablecido. Si el SGD estaba abierto, actualice la página.".into(), Tone::Good)
                    } else {
                        (failed.join("\n"), Tone::Warning)
                    });
                }
            }
            Some(Err(TryRecvError::Disconnected)) => (self.task, self.is_restoring) = (None, false),
            Some(Err(TryRecvError::Empty)) => {}
            None if self.checked.elapsed() >= REVIEW => self.start(ctx, None),
            None => {}
        }
        ctx.request_repaint_after(Duration::from_secs(1));
    }

    /// Aviso de la versión nueva, si la hay, con su botón.
    fn show_news(&mut self, ui: &mut Ui) {
        match &self.news {
            News::Checking(task) => match task.try_recv() {
                Ok(Ok(Some(update))) => self.news = News::Ready(update),
                Ok(Ok(None)) => self.news = News::Current,
                Ok(Err(_)) | Err(TryRecvError::Disconnected) => self.news = News::Unknown,
                Err(TryRecvError::Empty) => {}
            },
            News::Installing(update, task) => match task.try_recv() {
                // El instalador ya está en pantalla y cerrará esta ventana.
                Ok(Ok(())) => self.news = News::Unknown,
                Ok(Err(e)) => {
                    self.result = Some((e, Tone::Warning));
                    self.news = News::Ready(update.clone());
                }
                Err(TryRecvError::Disconnected) => self.news = News::Ready(update.clone()),
                Err(TryRecvError::Empty) => {}
            },
            News::Current | News::Unknown | News::Ready(_) => {}
        }
        let (title, detail, new) = match &self.news {
            News::Ready(new) => (
                format!("Actualizar a la versión {}", new.version),
                "Windows pedirá permiso para instalarla.",
                Some(new),
            ),
            News::Installing(new, _) => (format!("Descargando la versión {}…", new.version), "Puede tardar.", None),
            News::Checking(_) | News::Current | News::Unknown => return,
        };
        ui.add_space(4.0);
        let new = new.cloned();
        if card(ui, "\u{e094}", theme::ACCENT, &title, detail, arrow).clicked()
            && let Some(new) = new
        {
            self.result = None;
            let wanted = new.clone();
            self.news = News::Installing(new, in_background(ui.ctx(), move || update::install(&wanted)));
        }
    }

    /// Logo, nombre y estado general, con el botón de cerrar. Devuelve si se pulsó.
    fn head(&self, ui: &mut Ui) -> bool {
        let mut is_closed = false;
        ui.horizontal(|ui| {
            if let Some(logo) = &self.logo {
                ui.add(Image::new(logo).fit_to_exact_size(vec2(LOGO, LOGO)));
            }
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.add_space(6.0);
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.label(RichText::new(crate::ui::TITLE).font(theme::semibold(17.0)));
                theme::muted(ui, "Sistema de Gestión Documental");
                ui.horizontal(|ui| {
                    let (text, color) = match health::worst(&self.items) {
                        _ if self.items.is_empty() => ("Revisando…", theme::MUTED),
                        Tone::Good => ("Todo en orden para firmar", theme::GREEN),
                        tone => ("Hay algo por restablecer", tone.ink()),
                    };
                    let (dot, _) = ui.allocate_exact_size(vec2(9.0, 9.0), Sense::hover());
                    ui.painter().circle_filled(dot.center(), 4.5, color);
                    ui.label(RichText::new(text).font(theme::semibold(13.0)).color(color));
                });
            });
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                let cross = RichText::new("\u{e4f6}").font(theme::icons(16.0)).color(theme::MUTED);
                is_closed = ui.add(Button::new(cross).frame_when_inactive(false)).on_hover_text("Cerrar").clicked();
            });
        });
        is_closed
    }

    /// Pestañas dentro de una pastilla.
    fn tabs(&mut self, ui: &mut Ui) {
        let all = [(Tab::Health, "Estado"), (Tab::Open, "Abrir"), (Tab::Computer, "Mi equipo")];
        Frame::new().fill(theme::SIDEBAR).corner_radius(9).inner_margin(3).show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            let size = vec2((ui.available_width() - 6.0) / 3.0, 28.0);
            ui.horizontal(|ui| {
                for (tab, text) in all {
                    let is_open = tab == self.tab;
                    let (color, fill) =
                        if is_open { (theme::INK, Color32::WHITE) } else { (theme::MUTED, theme::SIDEBAR) };
                    let text = RichText::new(text).font(theme::semibold(12.5)).color(color);
                    if ui.add_sized(size, Button::new(text).fill(fill).stroke(Stroke::NONE)).clicked() {
                        (self.tab, self.result) = (tab, None);
                    }
                }
            });
        });
    }

    fn show_health(&mut self, ui: &mut Ui) {
        title(ui, "Marque lo que quiere restablecer");
        if self.items.is_empty() {
            theme::muted(ui, "Revisando…");
        }
        for item in &self.items {
            let is_marked = !self.unmarked.contains(&item.part);
            let mut value = is_marked;
            let row = card(ui, glyph(item.part), item.tone.ink(), item.part.title(), &item.detail, |ui| {
                theme::checkbox(ui, &mut value, "");
            });
            let row = row.on_hover_text(hint(item.part));
            // Toda la tarjeta sirve de casilla.
            if value != is_marked || row.clicked() {
                self.unmarked.retain(|p| *p != item.part);
                if is_marked {
                    self.unmarked.push(item.part);
                }
            }
        }
        let marked: Vec<Part> = self.items.iter().map(|i| i.part).filter(|p| !self.unmarked.contains(p)).collect();
        let text = if self.is_restoring { "Restableciendo…" } else { "Restablecer lo marcado" };
        let text = RichText::new(text).font(theme::semibold(13.0)).color(Color32::WHITE);
        let main = Button::new(text).fill(theme::ACCENT).stroke(Stroke::NONE);
        let (wide, is_ready) = (vec2(ui.available_width(), 34.0), !marked.is_empty() && !self.is_restoring);
        if ui.add_enabled_ui(is_ready, |ui| ui.add_sized(wide, main)).inner.clicked() {
            self.result = None;
            let ctx = ui.ctx().clone();
            self.start(&ctx, Some(marked));
        }
    }

    fn show_links(&mut self, ui: &mut Ui) {
        title(ui, "Abrir el SGD en el navegador");
        for site in SITES {
            let name = site.server.split('.').next().unwrap_or(site.server).to_uppercase();
            if card(ui, "\u{e288}", theme::ACCENT, &name, site.server, arrow).clicked() {
                self.open(site.home.as_ref());
            }
        }
    }

    fn show_computer(&mut self, ui: &mut Ui) {
        let (name, user) = crate::system::identity();
        let version = match &self.news {
            News::Checking(_) => concat!(env!("CARGO_PKG_VERSION"), " (buscando actualizaciones…)").into(),
            News::Current => concat!(env!("CARGO_PKG_VERSION"), " (al día)").into(),
            News::Unknown => env!("CARGO_PKG_VERSION").into(),
            News::Ready(new) | News::Installing(new, _) => {
                format!("{} (hay una nueva: {})", env!("CARGO_PKG_VERSION"), new.version)
            }
        };
        let data = [
            ("Equipo", name),
            ("Usuario", user),
            ("IP", address().unwrap_or_else(|| "Sin red".into())),
            ("Versión", version),
        ];
        title(ui, "Si soporte le pide estos datos, díctelos o cópielos");
        Frame::new().fill(theme::CHROME).corner_radius(10).inner_margin(12).show(ui, |ui| {
            ui.set_width(ui.available_width());
            for (label, value) in &data {
                ui.horizontal(|ui| {
                    let (label_at, _) = ui.allocate_exact_size(vec2(74.0, 18.0), Sense::hover());
                    let font = FontId::proportional(13.0);
                    ui.painter().text(label_at.left_center(), Align2::LEFT_CENTER, *label, font, theme::MUTED);
                    theme::strong(ui, value);
                });
            }
        });
        if card(ui, "\u{e1ca}", theme::ACCENT, "Copiar los datos", "Con el estado, para pegarlos en un mensaje.", arrow)
            .clicked()
        {
            let mut lines: Vec<String> = data.iter().map(|(label, value)| format!("{label}: {value}")).collect();
            lines.extend(self.items.iter().map(|i| format!("{}: {}", i.part.title(), i.detail)));
            ui.ctx().copy_text(lines.join("\r\n"));
            self.result = Some(("Datos copiados.".into(), Tone::Good));
        }
        let detail = "Lo que se ha restablecido y cuándo.";
        if let Some(log) = health::log_file().filter(|f| f.is_file())
            && card(ui, "\u{e198}", theme::ACCENT, "Ver el registro", detail, arrow).clicked()
        {
            self.open(log.as_os_str());
        }
    }

    fn open(&mut self, target: &std::ffi::OsStr) {
        if let Err(e) = crate::system::open(target) {
            self.result = Some((e, Tone::Warning));
        }
    }
}

impl eframe::App for Panel {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.show(ui);
    }
}

impl Panel {
    fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.receive(&ctx);
        let foot = Frame::new().fill(Color32::WHITE).inner_margin(Margin::symmetric(16, 8));
        egui::Panel::bottom("pie").frame(foot).show(ui, |ui| {
            let text =
                concat!("Versión ", env!("CARGO_PKG_VERSION"), " · Revisa todo cada 5 segundos y lo restablece solo.");
            ui.label(RichText::new(text).size(11.0).color(theme::MUTED));
        });
        let mut is_closed = false;
        let body = Frame::new().fill(Color32::WHITE).inner_margin(Margin { left: 16, right: 16, top: 14, bottom: 4 });
        CentralPanel::default().frame(body).show(ui, |ui| {
            is_closed = self.head(ui);
            ui.add_space(6.0);
            self.tabs(ui);
            self.show_news(ui);
            ScrollArea::vertical().show(ui, |ui| {
                match self.tab {
                    Tab::Health => self.show_health(ui),
                    Tab::Open => self.show_links(ui),
                    Tab::Computer => self.show_computer(ui),
                }
                if let Some((text, tone)) = &self.result {
                    theme::notice(ui, *tone, text);
                }
            });
        });
        // Como las demás ventanas de la barra de tareas, se quita al pulsar en otro sitio.
        let is_focused = ctx.input(|i| i.viewport().focused).unwrap_or(true);
        let is_left = self.has_focus && !is_focused && !self.is_restoring && !cfg!(feature = "pruebas");
        // El segundo clic de un doble clic devuelve el foco a la barra: no cuenta.
        self.has_focus |= is_focused && self.opened.elapsed() >= SETTLE;
        if is_closed || is_left || ctx.input(|i| i.key_pressed(Key::Escape)) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

/// Hace algo en otro hilo y vuelve a dibujar la ventana al terminar.
fn in_background<T: Send + 'static>(ctx: &egui::Context, work: impl FnOnce() -> T + Send + 'static) -> Receiver<T> {
    let (sender, task) = mpsc::channel();
    let ctx = ctx.clone();
    thread::spawn(move || {
        // Si la ventana ya se cerró, no hay a quién contarlo.
        let _ = sender.send(work());
        ctx.request_repaint();
    });
    task
}

/// Para qué sirve cada cosa, al pasar el ratón.
fn hint(part: Part) -> &'static str {
    match part {
        Part::List => {
            "Lista oficial de INDECOPI con las entidades cuyos certificados son válidos. Se descarga otra vez."
        }
        Part::OnpeList => "La misma lista, para FirmaONPE. Si falta, «Verificación TSL» sale en rojo. Se repone.",
        #[cfg(not(portatil))]
        Part::Token => "Corrige el error «tipo de proveedor no válido». Conecte antes el token. No pide el PIN.",
        Part::Link => "Hace que el SGD abra este programa al ingresar, si otro lo reemplazó.",
        Part::Sessions => "Vuelve a conectar con el SGD las sesiones abiertas, cuando el indicador sale en rojo.",
    }
}

/// Título de un grupo de tarjetas.
fn title(ui: &mut Ui, text: &str) {
    ui.add_space(4.0);
    ui.label(RichText::new(text).font(theme::semibold(12.0)).color(theme::MUTED));
}

/// Dibujo de cada cosa que se vigila.
fn glyph(part: Part) -> &'static str {
    match part {
        Part::List => "\u{e40c}",
        Part::OnpeList => "\u{e606}",
        #[cfg(not(portatil))]
        Part::Token => "\u{e2c8}",
        Part::Link => "\u{e2e2}",
        Part::Sessions => "\u{e710}",
    }
}

/// Indica que la tarjeta abre algo.
fn arrow(ui: &mut Ui) {
    ui.label(RichText::new("\u{e13a}").font(theme::icons(14.0)).color(theme::MUTED));
}

/// Tarjeta con un dibujo en un círculo, un título y un detalle; `end` se pone a la derecha. Se puede pulsar entera.
fn card(ui: &mut Ui, icon: &str, color: Color32, title: &str, detail: &str, end: impl FnOnce(&mut Ui)) -> Response {
    const BADGE: f32 = 30.0;
    let frame = Frame::new().fill(theme::CHROME).stroke(Stroke::new(1.0, theme::LINE)).corner_radius(10);
    let shown = frame.inner_margin(Margin::symmetric(10, 7)).show(ui, |ui| {
        ui.horizontal(|ui| {
            let (badge, _) = ui.allocate_exact_size(vec2(BADGE, BADGE), Sense::hover());
            ui.painter().circle_filled(badge.center(), BADGE / 2.0, color.gamma_multiply(0.13));
            ui.painter().text(badge.center(), Align2::CENTER_CENTER, icon, theme::icons(16.0), color);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                end(ui);
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.add(Label::new(RichText::new(title).font(theme::semibold(13.0))).selectable(false));
                    let detail = RichText::new(detail).size(11.5).color(theme::MUTED);
                    ui.add(Label::new(detail).selectable(false).truncate());
                });
            });
        });
    });
    let response = ui.interact(shown.response.rect, ui.scope_id().with(title), Sense::click());
    if response.hovered() {
        ui.painter().rect_stroke(response.rect, 10.0, Stroke::new(1.0, theme::ACCENT), StrokeKind::Inside);
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// Dirección de este equipo en la red. No envía nada: solo pregunta a Windows por dónde saldría.
fn address() -> Option<String> {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    Some(socket.local_addr().ok()?.ip().to_string())
}

#[cfg(test)]
mod tests {
    use eframe::egui::{Context, Event as Input, Modifiers, PointerButton, Pos2, RawInput, Rect, pos2};

    use super::*;

    /// Dibuja la ventana una vez con lo que haya hecho el ratón.
    fn draw(ctx: &Context, panel: &mut Panel, events: Vec<Input>) {
        let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, SIZE.into()));
        let mut output = ctx.run_ui(RawInput { screen_rect, events, ..RawInput::default() }, |ui| panel.show(ui));
        // Aquí no hay tarjeta gráfica a la que enviar las imágenes.
        output.textures_delta.clear();
    }

    fn click(ctx: &Context, panel: &mut Panel, pos: Pos2) {
        draw(ctx, panel, vec![Input::PointerMoved(pos)]);
        for pressed in [true, false] {
            let (button, modifiers) = (PointerButton::Primary, Modifiers::NONE);
            draw(ctx, panel, vec![Input::PointerButton { pos, button, pressed, modifiers }]);
        }
    }

    #[test]
    fn unmarks_and_marks_each_card() {
        let ctx = Context::default();
        let mut panel = Panel::new(&ctx);
        let item = |part| Item { part, tone: Tone::Good, detail: "Correcta.".into(), is_repairable: true };
        panel.items = vec![item(Part::List), item(Part::OnpeList)];
        // Lo de este equipo no interviene en la prueba.
        (panel.task, panel.news) = (None, News::Unknown);
        draw(&ctx, &mut panel, Vec::new());
        // La casilla y el texto de la primera tarjeta, y la casilla de la segunda.
        let (check, text, second) = (pos2(349.0, 190.0), pos2(150.0, 190.0), pos2(349.0, 243.0));
        for (at, expected) in [
            (check, vec![Part::List]),
            (text, vec![]),
            (text, vec![Part::List]),
            (second, vec![Part::List, Part::OnpeList]),
            (check, vec![Part::OnpeList]),
        ] {
            click(&ctx, &mut panel, at);
            assert!(panel.unmarked == expected, "al pulsar en {at:?} quedan {} sin marcar", panel.unmarked.len());
        }
    }
}
