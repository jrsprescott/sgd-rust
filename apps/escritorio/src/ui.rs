//! Ventana principal, con los mismos menús, botones y orden que el programa en Java.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, atomic::Ordering};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Align2, Button, CentralPanel, Color32, ColorImage, ComboBox, CornerRadius, FontId, Id, Image, Key,
    KeyboardShortcut, Layout, Modifiers, Panel, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind,
    TextureHandle, TextureOptions, Ui, Vec2, pos2, vec2,
};
use motor::batch::{self, Outcome, Summary};
use motor::cert::Certificate;
use motor::clock::Moment;
use motor::config::{Config, Emblem, HOLDER_ID, Kind, Style};
use motor::orders::Order;
use motor::sign::{Job, Pages, Position};
use motor::stamp::{Content, Logo, Stamp};
use motor::verify::{Lookup, Report, TrustList};
use sgd_core::SignRequest;

use crate::dialogs::{self, Dialog};
use crate::health::{self, Item};
use crate::manager::{Manager, Source};
use crate::print::Printer;
use crate::theme::{self, GREEN, INK, MUTED, RED};
use crate::viewer::{Answer, Ask, Shot, Viewer};
use crate::window;

pub const TITLE: &str = "SGD Firma";

/// Un PDF de la lista.
#[derive(Debug, Clone)]
pub struct Entry {
    pub path: PathBuf,
    name: String,
    date: String,
    size: String,
    /// Marcado para firmar.
    pub is_chosen: bool,
}

impl Entry {
    fn new(path: PathBuf) -> Self {
        let meta = std::fs::metadata(&path).ok();
        let date = meta.as_ref().and_then(|m| {
            let age = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
            Moment::from_seconds(i64::try_from(age.as_secs()).ok()?)
        });
        Self {
            name: path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            date: date.map_or_else(String::new, |d| d.format("dd/MM/yyyy HH:mm")),
            size: format!("{} KB", meta.map_or(0, |m| m.len().div_ceil(1024))),
            is_chosen: true,
            path,
        }
    }
}

/// Documento que se está viendo.
struct Shown {
    path: PathBuf,
    sizes: Vec<(f32, f32)>,
    page: usize,
    picture: Option<(Shot, TextureHandle)>,
    asked: Option<Shot>,
    found: Vec<(usize, [f32; 4])>,
    found_at: usize,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Scale {
    Page,
    Height,
    Width,
    Percent(u32),
}

impl Scale {
    const ALL: [Self; 14] = [
        Self::Page,
        Self::Height,
        Self::Width,
        Self::Percent(25),
        Self::Percent(50),
        Self::Percent(75),
        Self::Percent(100),
        Self::Percent(125),
        Self::Percent(150),
        Self::Percent(200),
        Self::Percent(250),
        Self::Percent(300),
        Self::Percent(400),
        Self::Percent(500),
    ];

    fn label(self) -> String {
        match self {
            Self::Page => "Ajustar página".into(),
            Self::Height => "Ajustar alto".into(),
            Self::Width => "Ajustar ancho".into(),
            Self::Percent(n) => format!("{n} %"),
        }
    }
}

/// Selección de la posición de la firma sobre la página.
struct Placing {
    style: Style,
    logo: Option<Logo>,
    texture: Option<TextureHandle>,
    /// Esquina superior izquierda, de 0 a 1 de la página.
    at: (f64, f64),
    /// Páginas ya elegidas en la ventana de varios documentos, a la que se vuelve al aceptar.
    pages: Option<(String, bool)>,
}

/// Lo que se decide al colocar una firma.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Choice {
    Accept,
    Cancel,
}

/// Qué se va a firmar, a falta del certificado.
#[derive(Debug, Clone)]
pub struct Request {
    pub style: Style,
    pub position: Position,
    /// `None`: se eligen con la casilla «Todas las páginas».
    pub pages: Option<Pages>,
}

/// Para qué se elige el certificado.
#[derive(Debug, Clone)]
pub enum Purpose {
    Style(Box<Request>),
    /// Lo que pidió el SGD: cada documento lleva su propia firma.
    Sgd,
}

enum Progress {
    Note(String),
    Done(Outcome),
    Finished(Result<Summary, String>),
}

/// Firma en curso.
pub struct Running {
    events: Receiver<Progress>,
    cancel: Arc<AtomicBool>,
    pub note: String,
    pub done: usize,
    pub failed: usize,
    pub total: usize,
}

impl Running {
    pub fn cancel(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.note = "Cancelando al terminar este documento…".into();
    }
}

/// Para qué se abrió la ventana.
pub enum Work {
    Files(Vec<PathBuf>),
    /// Documentos que la web del SGD pidió firmar.
    Sgd(Vec<SignRequest>),
}

type Task<T> = Receiver<T>;

pub struct App {
    pub ctx: egui::Context,
    pub window: isize,
    pub config: Result<Config, String>,
    pub entries: Vec<Entry>,
    /// Lo que pidió firmar el SGD. Vacío si la ventana se abrió para otra cosa.
    orders: Vec<SignRequest>,
    /// La ventana sigue encima de las demás, como se abrió.
    is_on_top: bool,
    current: Option<usize>,
    shown: Option<Shown>,
    viewer: Viewer,
    scale: Scale,
    pub all_pages: bool,
    /// Logo de la firma titular. Al abrir el programa siempre es el de la entidad.
    emblem: Emblem,
    placing: Option<Placing>,
    pub dialog: Dialog,
    pub running: Option<Running>,
    pub trust: Arc<TrustList>,
    trust_task: Option<Task<TrustList>>,
    /// Última revisión de lo que hace falta para firmar.
    pub health: Vec<Item>,
    health_task: Option<Task<(Vec<Item>, Vec<String>)>>,
    health_time: Instant,
    pub report_task: Option<Task<Result<Report, String>>>,
    /// Firmas del documento a la vista, sin consultar por Internet.
    glance: Option<Report>,
    glance_task: Option<Task<Report>>,
    search: Option<String>,
    status: String,
    icons: HashMap<&'static str, TextureHandle>,
    scale_factor: f32,
}

macro_rules! icons {
    ($($name:literal),*) => { [$(($name, include_bytes!(concat!("../recursos/iconos/", $name, ".png")).as_slice())),*] };
}

/// Muestra de un logo para el menú, al doble de como se ve: sin márgenes vacíos y centrada en una medida común.
fn preview(logo: &image::RgbaImage) -> image::RgbaImage {
    const SIZE: (u32, u32) = (144, 72);
    let seen = || logo.enumerate_pixels().filter(|(_, _, p)| p.0[3] > 0).map(|(x, y, _)| (x, y));
    let (left, right) = (seen().map(|p| p.0).min().unwrap_or(0), seen().map(|p| p.0).max().unwrap_or(0));
    let (top, bottom) = (seen().map(|p| p.1).min().unwrap_or(0), seen().map(|p| p.1).max().unwrap_or(0));
    let logo = image::imageops::crop_imm(logo, left, top, right - left + 1, bottom - top + 1).to_image();
    let filter = image::imageops::FilterType::Lanczos3;
    let logo = image::DynamicImage::from(logo).resize(SIZE.0, SIZE.1, filter).into_rgba8();
    let mut out = image::RgbaImage::new(SIZE.0, SIZE.1);
    let at = ((SIZE.0 - logo.width()) / 2, (SIZE.1 - logo.height()) / 2);
    image::imageops::overlay(&mut out, &logo, at.0.into(), at.1.into());
    out
}

fn texture(ctx: &egui::Context, name: &str, image: &image::RgbaImage) -> TextureHandle {
    let size = [image.width() as usize, image.height() as usize];
    ctx.load_texture(name, ColorImage::from_rgba_unmultiplied(size, image), TextureOptions::LINEAR)
}

/// Cada cuánto se revisa el estado con la ventana abierta.
const HEALTH: Duration = Duration::from_secs(60);

/// Qué se hace con el estado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Care {
    Check,
    /// Restablecer la lista, el enlace y TramiteDoc, y revisar.
    Reset,
}

const OPEN: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::O);
const FOLDER: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::N);
const SAVE: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::S);
const FIND: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::F);
const PRINT: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::P);
const QUIT: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Q);

impl App {
    pub fn new(ctx: &egui::Context, window: isize, work: Work) -> Self {
        let (files, orders) = match work {
            Work::Files(files) => (files, Vec::new()),
            Work::Sgd(orders) => (orders.iter().map(|o| o.path.clone()).collect(), orders),
        };
        theme::apply(ctx);
        let icons = icons!("firmatitular", "vistobueno", "icon");
        let mut icons: HashMap<&'static str, TextureHandle> = icons
            .into_iter()
            .filter_map(|(name, data)| {
                Some((name, texture(ctx, name, &image::load_from_memory(data).ok()?.into_rgba8())))
            })
            .collect();
        // El logo de la cabecera se reduce aquí: hacerlo la tarjeta gráfica lo deja dentado.
        if let Ok(logo) = image::load_from_memory(include_bytes!("../recursos/iconos/icon.png")) {
            let small = logo.resize(52, 52, image::imageops::FilterType::Lanczos3).into_rgba8();
            icons.insert("brand", texture(ctx, "brand", &small));
        }
        for (name, data) in icons!("escudo", "visto") {
            let Ok(logo) = image::load_from_memory(data) else { continue };
            // Sin el margen que llevan para la firma.
            let width = if name == "escudo" { 104 } else { 74 };
            let small = logo.crop_imm(164 - width, 5, width, 74).resize(200, 27, image::imageops::FilterType::Lanczos3);
            icons.insert(name, texture(ctx, name, &small.into_rgba8()));
        }
        let config = Config::load(&Config::default_root());
        if let Ok(config) = &config
            && let Some(holder) = config.styles.iter().find(|s| s.id == HOLDER_ID)
        {
            for emblem in Emblem::ALL {
                // Sin su logo queda solo el nombre; al firmar se avisa de que falta.
                let Ok(logo) = Logo::of(config, &holder.clone().with_emblem(emblem)) else { continue };
                icons.insert(emblem.label(), texture(ctx, emblem.label(), &preview(logo.image())));
            }
        }
        let (trust, trust_task) = match &config {
            Ok(c) => {
                let (sender, task) = mpsc::channel();
                let (root, url, ctx) = (c.root.clone(), c.tsl_url.clone(), ctx.clone());
                thread::spawn(move || {
                    // Sin conexión se sigue con la lista guardada.
                    if let Ok(list) = TrustList::update(&root, &url) {
                        let _ = sender.send(list);
                        ctx.request_repaint();
                    }
                });
                (TrustList::load(&c.root), Some(task))
            }
            Err(_) => (TrustList::default(), None),
        };
        let mut app = Self {
            viewer: Viewer::start(ctx.clone()),
            ctx: ctx.clone(),
            window,
            dialog: config.as_ref().err().map_or(Dialog::None, |e| Dialog::Message(e.clone())),
            config,
            entries: Vec::new(),
            is_on_top: !orders.is_empty(),
            orders,
            current: None,
            shown: None,
            scale: Scale::Page,
            all_pages: false,
            emblem: Emblem::Entity,
            placing: None,
            running: None,
            trust: Arc::new(trust),
            trust_task,
            health: Vec::new(),
            health_task: None,
            health_time: Instant::now(),
            report_task: None,
            glance: None,
            glance_task: None,
            search: None,
            status: String::new(),
            icons,
            scale_factor: 0.0,
        };
        app.check_health(Care::Check);
        app.open(files);
        if app.is_order() && !app.dialog.is_open() {
            app.ask_certificate(Purpose::Sgd);
        }
        app
    }

    /// Revisa lo que hace falta para firmar, sin detener la ventana.
    pub fn check_health(&mut self, care: Care) {
        let (sender, task) = mpsc::channel();
        let ctx = self.ctx.clone();
        thread::spawn(move || {
            let failed = if care == Care::Reset { health::reset() } else { Vec::new() };
            let _ = sender.send((health::check(), failed));
            ctx.request_repaint();
        });
        self.health_task = Some(task);
        self.health_time = Instant::now();
    }

    /// Si se está revisando o restableciendo ahora.
    pub fn is_checking(&self) -> bool {
        self.health_task.is_some()
    }

    /// Muestra el estado.
    fn show_health(&mut self) {
        self.check_health(Care::Check);
        self.dialog = Dialog::Health { failed: Vec::new(), is_reset: false };
    }

    /// Botón «Estado», a la derecha de la cabecera.
    fn health_button(&mut self, ui: &mut Ui) {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let (mark, color) = match health::worst(&self.health) {
                _ if self.health.is_empty() => ("…", MUTED),
                theme::Tone::Good => ("✔", GREEN),
                theme::Tone::Warning => ("⚠", theme::AMBER),
                theme::Tone::Bad => ("⚠", RED),
            };
            let button = Button::new((RichText::new(mark).color(color), RichText::new("Estado").color(color)));
            if ui.add(button.frame_when_inactive(false)).on_hover_text("Si todo está listo para firmar").clicked() {
                self.show_health();
            }
        });
    }

    /// Si se abrió para firmar lo que pidió el SGD.
    pub fn is_order(&self) -> bool {
        !self.orders.is_empty()
    }

    /// Firmas pedidas por el SGD para los documentos marcados.
    pub fn orders(&self) -> Vec<SignRequest> {
        let chosen = self.chosen();
        let is_chosen = |o: &&SignRequest| std::path::absolute(&o.path).is_ok_and(|p| chosen.contains(&p));
        self.orders.iter().filter(is_chosen).cloned().collect()
    }

    pub fn say(&mut self, text: impl Into<String>) {
        self.dialog = Dialog::Message(text.into());
    }

    pub fn icon(&self, name: &str) -> Option<&TextureHandle> {
        self.icons.get(name)
    }

    /// Reemplaza la lista por estos PDF, o los de estas carpetas, y muestra el primero.
    pub fn open(&mut self, paths: Vec<PathBuf>) {
        let is_pdf = |p: &Path| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
        let mut files = Vec::new();
        let is_empty = paths.is_empty();
        for path in paths {
            let path = std::path::absolute(&path).unwrap_or(path);
            if path.is_dir() {
                let list = std::fs::read_dir(&path).into_iter().flatten().flatten().map(|e| e.path());
                let mut list: Vec<PathBuf> = list.filter(|p| is_pdf(p) && p.is_file()).collect();
                list.sort_by_key(|p| p.to_string_lossy().to_lowercase());
                files.extend(list);
            } else if is_pdf(&path) {
                files.push(path);
            }
        }
        if files.is_empty() {
            if !is_empty {
                self.say("No hay documentos PDF para abrir.");
            }
            return;
        }
        self.entries = files.into_iter().map(Entry::new).collect();
        self.show(0);
    }

    fn show(&mut self, index: usize) {
        let Some(entry) = self.entries.get(index) else { return };
        self.viewer.ask(Ask::Open { path: entry.path.clone(), password: String::new() });
        (self.current, self.shown, self.glance, self.glance_task) = (Some(index), None, None, None);
        self.status = format!("Abriendo «{}»…", entry.name);
    }

    pub fn unlock(&self, path: PathBuf, password: String) {
        self.viewer.ask(Ask::Open { path, password });
    }

    fn close(&mut self) {
        self.entries.clear();
        (self.current, self.shown, self.placing, self.glance) = (None, None, None, None);
        self.status.clear();
    }

    /// Documentos marcados. Con uno solo abierto, es ese.
    pub fn chosen(&self) -> Vec<PathBuf> {
        if self.entries.len() == 1 {
            return vec![self.entries[0].path.clone()];
        }
        self.entries.iter().filter(|e| e.is_chosen).map(|e| e.path.clone()).collect()
    }

    fn pick_files(&mut self) {
        let dialog = rfd::FileDialog::new().set_title("Abrir archivo PDF").add_filter("PDF", &["pdf"]);
        if let Some(files) = dialog.pick_files() {
            self.open(files);
        }
    }

    fn pick_folder(&mut self) {
        if let Some(folder) = rfd::FileDialog::new().set_title("Abrir carpeta").pick_folder() {
            self.open(vec![folder]);
        }
    }

    fn save_as(&mut self) {
        let Some(shown) = &self.shown else { return self.say("Debe abrir un documento PDF.") };
        let name = shown.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let target = rfd::FileDialog::new().set_title("Guardar como").set_file_name(name).add_filter("PDF", &["pdf"]);
        let Some(target) = target.save_file() else { return };
        let result = std::fs::read(&shown.path)
            .map_err(|e| format!("No se pudo leer el documento: {e}"))
            .and_then(|data| motor::write_file(&target, &data));
        self.status = match result {
            Ok(()) => format!("Se guardó «{}».", target.display()),
            Err(e) => return self.say(e),
        };
    }

    fn print(&mut self) {
        let Some(shown) = &self.shown else { return self.say("Debe abrir un documento PDF.") };
        let title = shown.path.file_name().unwrap_or_default().to_string_lossy();
        match Printer::choose(self.window, shown.sizes.len(), &title) {
            Ok(None) => {}
            Ok(Some((printer, pages))) => {
                self.viewer.ask(Ask::Print { printer, pages });
                self.status = "Imprimiendo…".into();
            }
            Err(e) => self.say(e),
        }
    }

    /// Empieza a firmar como dice un botón o menú. `placed`: con posición.
    fn start(&mut self, id: &str, placed: bool) {
        let Ok(config) = &self.config else { return };
        let Some(style) = config.styles.iter().find(|s| s.id == id).cloned() else {
            return self.say("Esa firma no está en la configuración.");
        };
        let style = style.with_emblem(self.emblem);
        let count = self.chosen().len();
        if count == 0 {
            return self.say(if self.entries.is_empty() {
                "Debe abrir un documento PDF."
            } else {
                "Debe marcar al menos un documento de la lista."
            });
        }
        if !placed {
            let request = Request { style, position: Position::Configured, pages: None };
            return self.ask_certificate(Purpose::Style(Box::new(request)));
        }
        if count > 1 {
            self.dialog = Dialog::Mass(dialogs::Mass::new(style));
        } else {
            self.place(style, None);
        }
    }

    pub fn ask_certificate(&mut self, purpose: Purpose) {
        self.dialog = match dialogs::Certificates::new(purpose) {
            Ok(d) => Dialog::Certificates(d),
            Err(e) => Dialog::Message(e),
        };
    }

    /// Pasa a elegir la posición sobre la página que se está viendo.
    pub fn place(&mut self, style: Style, pages: Option<(String, bool)>) {
        let Ok(config) = &self.config else { return };
        let logo = Logo::of(config, &style).ok();
        let at = match style.kind {
            Kind::Standard => (0.70, 0.05),
            Kind::Approval => (0.03, 0.80),
            Kind::Reception => (0.03, 0.07),
            Kind::Numbered => (0.10, 0.10),
        };
        let texture = logo.as_ref().map(|l| texture(&self.ctx, "logo", l.image()));
        self.placing = Some(Placing { style, logo, texture, at, pages });
    }

    /// Entrada de la lista que se está viendo.
    pub fn current(&self) -> Option<usize> {
        self.current
    }

    pub fn select(&mut self, index: usize) {
        if self.current != Some(index) {
            self.show(index);
        }
    }

    pub fn name(&self, index: usize) -> &str {
        self.entries.get(index).map_or("", |e| &e.name)
    }

    /// Firma los documentos marcados.
    pub fn sign(&mut self, mut job: Job) {
        let files = self.chosen();
        job.owner = self.window;
        self.run(files.len(), job.certificate.clone(), move |cancel, report| batch::run(&files, &job, cancel, report));
    }

    /// Firma lo que pidió el SGD.
    pub fn sign_orders(&mut self, mut orders: Vec<Order>) {
        let Some(certificate) = orders.first().map(|o| o.job.certificate.clone()) else { return };
        for order in &mut orders {
            order.job.owner = self.window;
        }
        self.run(orders.len(), certificate, move |cancel, report| batch::run_orders(&orders, cancel, report));
    }

    /// Comprueba el certificado y hace el trabajo en otro hilo.
    fn run(
        &mut self,
        total: usize,
        certificate: Certificate,
        work: impl FnOnce(&AtomicBool, &dyn Fn(&Outcome)) -> Summary + Send + 'static,
    ) {
        let (sender, events) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        self.running = Some(Running {
            events,
            cancel: Arc::clone(&cancel),
            note: "Comprobando el certificado…".into(),
            done: 0,
            failed: 0,
            total,
        });
        self.dialog = Dialog::Progress;
        let ctx = self.ctx.clone();
        thread::spawn(move || {
            // Si la ventana ya no está, nadie espera el resultado.
            let tell = |p: Progress| {
                let _ = sender.send(p);
                ctx.request_repaint();
            };
            let result = dialogs::check(&certificate).map(|()| {
                tell(Progress::Note("Firmando… Si el sistema le pide su PIN, escríbalo.".into()));
                work(&cancel, &|o| tell(Progress::Done(o.clone())))
            });
            tell(Progress::Finished(result));
        });
    }

    /// Verifica el documento que se está viendo.
    fn verify(&mut self) {
        let Some(entry) = self.current.and_then(|i| self.entries.get(i)) else {
            return self.say("Debe abrir un documento PDF.");
        };
        let (path, trust, ctx) = (entry.path.clone(), Arc::clone(&self.trust), self.ctx.clone());
        let (sender, task) = mpsc::channel();
        self.report_task = Some(task);
        self.dialog = Dialog::Verify(dialogs::Verify::new(entry.name.clone()));
        thread::spawn(move || {
            let report = motor::sign::read(&path).map(|data| Report::new(&data, &trust, Lookup::Online));
            let _ = sender.send(report);
            ctx.request_repaint();
        });
    }

    fn glance(&mut self, path: PathBuf) {
        let (trust, ctx) = (Arc::clone(&self.trust), self.ctx.clone());
        let (sender, task) = mpsc::channel();
        self.glance_task = Some(task);
        thread::spawn(move || {
            if let Ok(data) = motor::sign::read(&path) {
                let _ = sender.send(Report::new(&data, &trust, Lookup::Offline));
                ctx.request_repaint();
            }
        });
    }

    /// Recoge lo que terminaron los otros hilos.
    fn receive(&mut self) {
        while let Ok(answer) = self.viewer.answers.try_recv() {
            let wanted = self.current.and_then(|i| self.entries.get(i)).map(|e| e.path.clone());
            match answer {
                Answer::Opened { path, sizes } if wanted.as_ref() == Some(&path) => {
                    self.status.clear();
                    self.glance(path.clone());
                    self.shown = Some(Shown {
                        path,
                        sizes,
                        page: 0,
                        picture: None,
                        asked: None,
                        found: Vec::new(),
                        found_at: 0,
                    });
                }
                Answer::Locked(path) if wanted.as_ref() == Some(&path) => {
                    self.dialog = Dialog::Password { path, text: String::new() };
                }
                Answer::Failed { path, error } if wanted.as_ref() == Some(&path) => {
                    self.status.clear();
                    self.say(error);
                }
                Answer::Drawn(shot, picture) => {
                    if let Some(shown) = self.shown.as_mut().filter(|s| s.asked == Some(shot)) {
                        let color = |p: &u32| Color32::from_rgb((p >> 16) as u8, (p >> 8) as u8, *p as u8);
                        let size = [picture.width as usize, picture.height as usize];
                        let image = ColorImage::new(size, picture.pixels.iter().map(color).collect());
                        shown.picture = Some((shot, self.ctx.load_texture("pagina", image, TextureOptions::LINEAR)));
                    }
                }
                Answer::Found(found) => {
                    if let Some(shown) = &mut self.shown {
                        self.status = match found.len() {
                            0 => "No se encontró el texto.".into(),
                            n => format!("{n} resultados."),
                        };
                        if let Some((page, _)) = found.first() {
                            shown.page = *page;
                        }
                        (shown.found, shown.found_at) = (found, 0);
                    }
                }
                Answer::Printed(Ok(())) => self.status = "Se envió a la impresora.".into(),
                Answer::Printed(Err(e)) => self.say(e),
                Answer::Opened { .. } | Answer::Locked(_) | Answer::Failed { .. } => {}
            }
        }
        if let Some((items, problems)) = self.health_task.as_ref().and_then(|t| t.try_recv().ok()) {
            self.health = items;
            self.health_task = None;
            if let Dialog::Health { failed, .. } = &mut self.dialog {
                *failed = problems;
            }
        } else if self.health_time.elapsed() >= HEALTH && !self.is_checking() {
            self.check_health(Care::Check);
        }
        self.ctx.request_repaint_after(HEALTH);
        if let Some(list) = self.trust_task.as_ref().and_then(|t| t.try_recv().ok()) {
            self.trust = Arc::new(list);
            self.check_health(Care::Check);
        }
        if let Some(report) = self.glance_task.as_ref().and_then(|t| t.try_recv().ok()) {
            self.glance = Some(report);
        }
        let mut finished = None;
        if let Some(running) = &mut self.running {
            while let Ok(event) = running.events.try_recv() {
                match event {
                    Progress::Note(note) => running.note = note,
                    Progress::Done(outcome) => {
                        running.done += 1;
                        running.failed += usize::from(outcome.result.is_err());
                    }
                    Progress::Finished(result) => finished = Some((result, running.total)),
                }
            }
        }
        if let Some((result, total)) = finished {
            self.running = None;
            self.finish(result, total);
        }
    }

    fn finish(&mut self, result: Result<Summary, String>, total: usize) {
        let summary = match result {
            Ok(summary) => summary,
            Err(e) => return self.say(e),
        };
        if self.is_order() && summary.signed() == total {
            let text = if total == 1 { "El documento ha sido firmado" } else { "Los documentos han sido firmados" };
            self.dialog = Dialog::Signed(format!("{text} correctamente.\n\nYa puede volver al SGD para cargarlo."));
            self.entries = summary.outcomes.into_iter().filter_map(|o| o.result.ok()).map(Entry::new).collect();
            self.show(0);
            return;
        }
        if total > 1 {
            self.dialog = Dialog::Results { summary, total };
            return;
        }
        match summary.outcomes.into_iter().next().map(|o| o.result) {
            Some(Ok(path)) => {
                // Queda a la vista el documento firmado.
                self.say(format!("El documento ha sido firmado correctamente.\n\n{}", path.display()));
                self.entries = vec![Entry::new(path)];
                self.show(0);
            }
            Some(Err(e)) => self.say(format!("No se firmó el documento.\n\n{e}")),
            None => self.say("Se canceló la firma."),
        }
    }

    fn go(&mut self, page: usize) {
        if let Some(shown) = &mut self.shown {
            shown.page = page.min(shown.sizes.len().saturating_sub(1));
        }
    }

    pub fn go_to(&mut self, page: usize) {
        self.go(page);
    }

    fn page(&self) -> usize {
        self.shown.as_ref().map_or(0, |s| s.page)
    }

    fn menus(&mut self, ui: &mut Ui) {
        fn item(ui: &mut Ui, icon: &str, text: &str, key: Option<&KeyboardShortcut>) -> bool {
            let mut button = Button::new(theme::menu_label(icon, text)).wrap_mode(egui::TextWrapMode::Extend);
            if let Some(key) = key {
                button = button.shortcut_text(ui.ctx().format_shortcut(key));
            }
            ui.add(button).clicked()
        }
        /// Elección del logo de la firma titular, para firmar con ella con o sin posición.
        fn emblems(ui: &mut Ui, current: &mut Emblem, pictures: &HashMap<&'static str, TextureHandle>) {
            ui.separator();
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                theme::muted(ui, "Logo de la firma titular");
            });
            for emblem in Emblem::ALL {
                let icon = if emblem == *current { "chosen" } else { "other" };
                let (mark, name) = theme::menu_label(icon, emblem.label());
                let button = match pictures.get(emblem.label()) {
                    Some(t) => Button::new((mark, Image::new(t).fit_to_exact_size(t.size_vec2() / 2.0), name)),
                    None => Button::new((mark, name)),
                };
                if ui.add(button.wrap_mode(egui::TextWrapMode::Extend)).clicked() {
                    *current = emblem;
                }
            }
        }
        egui::MenuBar::new().style(theme::menu_bar).ui(ui, |ui| {
            theme::brand(ui, self.icon("brand"));
            theme::main_menu(ui, "Archivo", |ui| {
                if item(ui, "pdf", "Abrir PDF", Some(&OPEN)) {
                    self.pick_files();
                }
                if item(ui, "open", "Abrir carpeta", Some(&FOLDER)) {
                    self.pick_folder();
                }
                ui.separator();
                if item(ui, "save", "Guardar como", Some(&SAVE)) {
                    self.save_as();
                }
                if item(ui, "find", "Buscar", Some(&FIND)) {
                    self.search = Some(String::new());
                }
                if item(ui, "printing", "Imprimir", Some(&PRINT)) {
                    self.print();
                }
                if item(ui, "close", "Cerrar PDF", None) {
                    self.close();
                }
                ui.separator();
                if item(ui, "quit", "Salir", Some(&QUIT)) {
                    self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            theme::main_menu(ui, "Ver", |ui| {
                ui.menu_button(theme::menu_label("goto", "Ir a..."), |ui| {
                    theme::menu(ui);
                    let page = self.page();
                    for (icon, text, target) in [
                        ("start", "Primera página", 0),
                        ("back", "Página previa", page.saturating_sub(1)),
                        ("forward", "Página siguiente", page + 1),
                        ("end", "Última página", usize::MAX),
                    ] {
                        if item(ui, icon, text, None) {
                            self.go(target);
                        }
                    }
                    ui.separator();
                    if item(ui, "number", "Página", None) {
                        self.dialog = Dialog::GoTo(String::new());
                    }
                });
                ui.separator();
                for (icon, scale) in [("page", Scale::Page), ("height", Scale::Height), ("width", Scale::Width)] {
                    if item(ui, icon, &scale.label(), None) {
                        self.scale = scale;
                    }
                }
                ui.separator();
                if item(ui, "full", "Pantalla completa", None) {
                    let is_full = self.ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
                    self.ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!is_full));
                }
            });
            let styles = self.config.as_ref().map(|c| c.styles.clone()).unwrap_or_default();
            let custom: Vec<&Style> = styles.iter().filter(|s| s.is_custom()).collect();
            theme::main_menu(ui, "Firmas", |ui| {
                let fixed = [
                    ("001", "Firma titular"),
                    ("002", "Firma por encargo"),
                    ("003", "Visto bueno"),
                    ("005", "Firma recepción"),
                    ("006", "Firma de notificación"),
                ];
                for (id, text) in fixed {
                    if item(ui, id, text, None) {
                        self.start(id, false);
                    }
                }
                if !custom.is_empty() {
                    ui.separator();
                }
                for s in &custom {
                    if item(ui, &s.id, &s.title(), None) {
                        self.start(&s.id, false);
                    }
                }
                emblems(ui, &mut self.emblem, &self.icons);
            });
            theme::main_menu(ui, "Más firmas", |ui| {
                let fixed = [
                    ("001", "Firma titular con posición"),
                    ("003", "Visto bueno con posición"),
                    ("005", "Firma recepción con posición"),
                    ("006", "Firma de notificación con posición"),
                ];
                for (id, text) in fixed {
                    if item(ui, id, text, None) {
                        self.start(id, true);
                    }
                }
                if custom.iter().any(|s| s.visible) {
                    ui.separator();
                }
                for s in custom.iter().filter(|s| s.visible) {
                    if item(ui, &s.id, &format!("{} con posición", s.title()), None) {
                        self.start(&s.id, true);
                    }
                }
                emblems(ui, &mut self.emblem, &self.icons);
            });
            theme::main_menu(ui, "Certificados", |ui| {
                if item(ui, "certificates", "Mostrar certificados", None) {
                    self.dialog = Dialog::Manager(Manager::new(Source::Computer, &self.ctx, self.window));
                }
                if item(ui, "card", "Leer del DNI electrónico", None) {
                    self.dialog = Dialog::Manager(Manager::new(Source::Card, &self.ctx, self.window));
                }
                ui.separator();
                if item(ui, "clean", "Eliminar caducados", None) {
                    self.dialog = Dialog::Manager(Manager::cleaning(&self.ctx, self.window));
                }
            });
            theme::main_menu(ui, "Configuración", |ui| {
                if item(ui, "settings", "Firmas", None)
                    && let Ok(config) = &self.config
                {
                    self.dialog = Dialog::Settings(Box::new(dialogs::Settings::new(config)));
                }
                if item(ui, "languages", "Idiomas", None)
                    && let Ok(config) = &self.config
                {
                    let active = config.languages.iter().find(|l| l.active).map(|l| l.name.clone());
                    self.dialog = Dialog::Languages(active.unwrap_or_default());
                }
            });
            self.health_button(ui);
        });
    }

    /// Cabecera de lo que pidió el SGD: solo queda firmar.
    fn order_bar(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            theme::brand(ui, self.icon("brand"));
            let count = self.orders.len();
            let text =
                if count == 1 { "1 documento por firmar".into() } else { format!("{count} documentos por firmar") };
            theme::strong(ui, text);
            if theme::choice(ui, "Firmar", "Salir").is_some_and(|accepted| {
                if accepted {
                    self.ask_certificate(Purpose::Sgd);
                }
                !accepted
            }) {
                self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });
    }

    fn button(&self, ui: &mut Ui, icon: &str, tip: &str) -> bool {
        // Las flechas de abajo, más pequeñas.
        let side = if icon.starts_with("start") || icon.ends_with("back") || icon.ends_with("forward") || icon == "end"
        {
            18.0
        } else {
            24.0
        };
        if let Some(response) = theme::icon_button(ui, icon, tip, side) {
            return response.on_hover_text(tip).clicked();
        }
        let response = match self.icons.get(icon) {
            Some(t) => ui.add(Button::image(Image::new(t).fit_to_exact_size(t.size_vec2())).frame_when_inactive(false)),
            None => ui.button(tip),
        };
        response.on_hover_text(tip).clicked()
    }

    fn toolbar(&mut self, ui: &mut Ui) {
        // Si no caben, los botones pasan a otra fila en vez de quedar fuera.
        ui.horizontal_wrapped(|ui| {
            if self.button(ui, "pdf", "Abrir PDF") {
                self.pick_files();
            }
            if self.button(ui, "open", "Abrir carpeta") {
                self.pick_folder();
            }
            ui.separator();
            let (icon, tip) = match self.emblem {
                Emblem::Entity => ("firmatitular", "Firma titular"),
                Emblem::CoatOfArms => ("escudo", "Firma titular con el escudo del Perú"),
                Emblem::Check => ("visto", "Firma titular con el visto"),
            };
            if self.button(ui, icon, tip) {
                self.start("001", false);
            }
            if self.button(ui, "vistobueno", "Visto bueno") {
                self.start("003", false);
            }
            theme::checkbox(ui, &mut self.all_pages, "Todas las páginas");
            ui.separator();
            if self.button(ui, "printing", "Imprimir el archivo PDF actual") {
                self.print();
            }
            if self.button(ui, "find", "Buscar") {
                self.search = Some(String::new());
            }
            ui.separator();
            ui.label("Escala");
            ComboBox::from_id_salt("escala").selected_text(self.scale.label()).width(110.0).show_ui(ui, |ui| {
                for scale in Scale::ALL {
                    ui.selectable_value(&mut self.scale, scale, scale.label());
                }
            });
            ui.separator();
            if self.button(ui, "help", "Ayuda") {
                self.dialog = Dialog::Help;
            }
            if self.button(ui, "verificar2", "Verificar firmas del documento")
                || ui.add(egui::Label::new("Verificador de firmas").extend().sense(Sense::click())).clicked()
            {
                self.verify();
            }
        });
    }

    fn list(&mut self, ui: &mut Ui) {
        ui.add_space(4.0);
        let chosen = self.entries.iter().filter(|e| e.is_chosen).count();
        ui.horizontal(|ui| {
            theme::strong(ui, "Documentos");
            if self.entries.len() > 1 {
                theme::muted(ui, format!("{chosen} de {} marcados", self.entries.len()));
            }
        });
        if self.entries.len() > 1 {
            let mut all = chosen == self.entries.len();
            if theme::checkbox(ui, &mut all, "Marcar todos").changed() {
                self.entries.iter_mut().for_each(|e| e.is_chosen = all);
            }
        }
        ui.separator();
        let has_signatures = self.glance.as_ref().is_some_and(|r| !r.signatures.is_empty());
        let height = ui.available_height() * if has_signatures { 0.6 } else { 1.0 };
        let mut clicked = None;
        let row = 44.0;
        ScrollArea::vertical().id_salt("lista").max_height(height).auto_shrink([false, has_signatures]).show_rows(
            ui,
            row,
            self.entries.len(),
            |ui, range| {
                let is_many = self.entries.len() > 1;
                for i in range {
                    let entry = &mut self.entries[i];
                    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), row), Sense::click());
                    if self.current == Some(i) {
                        ui.painter().rect_filled(rect, 7.0, ui.visuals().selection.bg_fill);
                    } else if response.hovered() {
                        ui.painter().rect_filled(rect, 7.0, Color32::from_rgb(0xE4, 0xE4, 0xEA));
                    }
                    let mut left = rect.left() + 8.0;
                    if is_many {
                        let check = Rect::from_min_size(pos2(left, rect.top() + 13.0), vec2(18.0, 18.0));
                        // Aparte, para que no mueva la fila siguiente.
                        let mut cell = ui.new_child(egui::UiBuilder::new().max_rect(check));
                        theme::checkbox(&mut cell, &mut entry.is_chosen, "");
                        left += 24.0;
                    }
                    let text = Rect::from_min_max(pos2(left, rect.top()), rect.max);
                    let painter = ui.painter_at(text);
                    let at = |dy| pos2(left, rect.top() + dy);
                    painter.text(at(6.0), Align2::LEFT_TOP, &entry.name, FontId::proportional(13.0), INK);
                    let detail = format!("{}   {}", entry.date, entry.size);
                    painter.text(at(24.0), Align2::LEFT_TOP, detail, FontId::proportional(11.0), MUTED);
                    if response.on_hover_text(entry.path.display().to_string()).clicked() {
                        clicked = Some(i);
                    }
                }
            },
        );
        if let Some(report) = self.glance.as_ref().filter(|_| has_signatures) {
            ui.separator();
            theme::strong(ui, format!("Firmas: {}", report.signatures.len()));
            ScrollArea::vertical().id_salt("firmas").auto_shrink([false, false]).show(ui, |ui| {
                for s in &report.signatures {
                    let (mark, color) = if s.is_valid() { ("✔", GREEN) } else { ("✖", RED) };
                    ui.horizontal_top(|ui| {
                        ui.colored_label(color, mark);
                        ui.vertical(|ui| {
                            ui.label(&s.signer);
                            ui.label(RichText::new(format!("{}\n{}", s.reason, s.date)).small().color(MUTED));
                        });
                    });
                }
            });
        }
        if let Some(i) = clicked {
            self.select(i);
        }
    }

    fn navigation(&mut self, ui: &mut Ui) {
        let (page, count) = self.shown.as_ref().map_or((0, 0), |s| (s.page, s.sizes.len()));
        let mut target = None;
        ui.horizontal(|ui| {
            // Centrado: medio ancho menos medio ancho de los botones.
            ui.add_space((ui.available_width() / 2.0 - 175.0).max(0.0));
            for (icon, tip, to) in [
                ("start", "Primera página", 0),
                ("fback", "Retroceder 10 páginas", page.saturating_sub(10)),
                ("back", "Página previa", page.saturating_sub(1)),
            ] {
                if self.button(ui, icon, tip) {
                    target = Some(to);
                }
            }
            ui.label("Página");
            let mut number = if count > 0 { page + 1 } else { 0 };
            let field = egui::DragValue::new(&mut number).range(count.min(1)..=count).speed(0.05);
            if ui.add_enabled(count > 0, field).changed() {
                target = Some(number.saturating_sub(1));
            }
            ui.label(format!("de {count}"));
            for (icon, tip, to) in [
                ("forward", "Página siguiente", page + 1),
                ("fforward", "Avanzar 10 páginas", page + 10),
                ("end", "Última página", usize::MAX),
            ] {
                if self.button(ui, icon, tip) {
                    target = Some(to);
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add(egui::Label::new(&self.status).truncate())
            });
        });
        if let Some(to) = target {
            self.go(to);
        }
    }

    fn search_bar(&mut self, ui: &mut Ui) {
        let Some(mut text) = self.search.take() else { return };
        let mut is_open = true;
        ui.horizontal(|ui| {
            ui.label("Buscar:");
            let field = ui.add(egui::TextEdit::singleline(&mut text).desired_width(260.0));
            if text.is_empty() && !field.has_focus() {
                field.request_focus();
            }
            let entered = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if (ui.button("Buscar").clicked() || entered) && !text.trim().is_empty() {
                self.viewer.ask(Ask::Find(text.trim().to_owned()));
                self.status = "Buscando…".into();
            }
            if let Some(shown) = self.shown.as_mut().filter(|s| s.found.len() > 1) {
                let count = shown.found.len();
                let previous = ui.button("Anterior").clicked();
                let next = ui.button("Siguiente").clicked();
                if previous || next {
                    shown.found_at = (shown.found_at + if next { 1 } else { count - 1 }) % count;
                    shown.page = shown.found[shown.found_at].0;
                }
                ui.label(format!("{} de {count}", shown.found_at + 1));
            }
            is_open = !ui.button("Cerrar").clicked() && !ui.input(|i| i.key_pressed(Key::Escape));
        });
        if is_open {
            self.search = Some(text);
        } else if let Some(shown) = &mut self.shown {
            shown.found.clear();
        }
    }

    /// Termina de colocar la firma: sigue con el certificado o vuelve a la ventana de varios documentos.
    fn finish_placing(&mut self, choice: Choice) {
        let accepted = choice == Choice::Accept;
        let Some(placing) = self.placing.take() else { return };
        let position = Position::Fraction { x: placing.at.0, y: placing.at.1 };
        match placing.pages {
            Some((pages, all)) => {
                let mut mass = dialogs::Mass::new(placing.style);
                (mass.pages, mass.is_all) = (pages, all);
                mass.position = accepted.then_some(position);
                self.dialog = Dialog::Mass(mass);
            }
            None if accepted => {
                // Con posición se firma la página que se ve, o las que diga la casilla.
                let pages = (!self.all_pages).then(|| Pages::Only(vec![self.page() + 1]));
                self.ask_certificate(Purpose::Style(Box::new(Request { style: placing.style, position, pages })));
            }
            None => {}
        }
    }

    fn document(&mut self, ui: &mut Ui) {
        /// Aire alrededor de la página.
        const EDGE: f32 = 14.0;
        /// Más grande no cabe en la memoria de algunas tarjetas gráficas.
        const MAX_SIDE: f32 = 8000.0;
        let space = ui.available_size();
        let Some(shown) = &mut self.shown else {
            if self.entries.is_empty() {
                match theme::welcome(ui) {
                    Some("Abrir PDF") => self.pick_files(),
                    Some(_) => self.pick_folder(),
                    None => {}
                }
            }
            return;
        };
        let Some(&(pw, ph)) = shown.sizes.get(shown.page) else { return };
        let fit = vec2((space.x - EDGE * 2.0) / pw, (space.y - EDGE * 2.0) / ph).max(Vec2::splat(0.02));
        let k = match self.scale {
            Scale::Page => fit.x.min(fit.y),
            Scale::Height => fit.y,
            // Con la barra de desplazamiento a la vista.
            Scale::Width => fit.x - 14.0 / pw,
            Scale::Percent(n) => n as f32 / 100.0 * 96.0 / 72.0,
        };
        let size = vec2(pw, ph) * k;
        let pixels = size * ui.ctx().pixels_per_point();
        let pixels = pixels * (MAX_SIDE / pixels.max_elem()).min(1.0);
        let shot = Shot {
            page: shown.page,
            width: pixels.x.round().max(1.0) as i32,
            height: pixels.y.round().max(1.0) as i32,
        };
        if shown.asked != Some(shot) {
            shown.asked = Some(shot);
            self.viewer.ask(Ask::Render(shot));
        }
        let placing = &mut self.placing;
        let mut choice = None;
        // En cada página se empieza desde arriba.
        ScrollArea::both().id_salt(("hoja", shown.page)).auto_shrink([false, false]).show(ui, |ui| {
            let area = (size + Vec2::splat(EDGE * 2.0)).max(ui.available_size());
            let (rect, _) = ui.allocate_exact_size(area, Sense::hover());
            let page = Rect::from_center_size(rect.center(), size);
            let painter = ui.painter().clone();
            let shadow = egui::Shadow { offset: [0, 3], blur: 14, spread: 0, color: Color32::from_black_alpha(60) };
            painter.add(shadow.as_shape(page, CornerRadius::ZERO));
            painter.rect_filled(page, 0.0, Color32::WHITE);
            if let Some((drawn, texture)) = shown.picture.as_ref().filter(|p| p.0.page == shown.page) {
                let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
                painter.image(texture.id(), page, uv, Color32::WHITE);
                debug_assert!(drawn.width > 0);
            }
            for (i, (at, [l, t, r, b])) in shown.found.iter().enumerate() {
                if *at == shown.page {
                    let point = |x: f32, y: f32| page.min + vec2(x * size.x, y * size.y);
                    let alpha = if i == shown.found_at { 130 } else { 60 };
                    let color = Color32::from_rgba_unmultiplied(255, 170, 0, alpha);
                    painter.rect_filled(Rect::from_min_max(point(*l, *t), point(*r, *b)), 0.0, color);
                }
            }
            if let (Some(placing), Ok(config)) = (placing.as_mut(), &self.config) {
                let stamp = placing.show(ui, page, k, config);
                choice = placing.buttons(ui, stamp);
            }
        });
        if let Some(choice) = choice {
            self.finish_placing(choice);
        }
    }

    fn keys(&mut self, ctx: &egui::Context) {
        if self.dialog.is_open() {
            return;
        }
        let pressed = |key: &KeyboardShortcut| ctx.input_mut(|i| i.consume_shortcut(key));
        if pressed(&OPEN) && !self.is_order() {
            self.pick_files();
        }
        if pressed(&FOLDER) && !self.is_order() {
            self.pick_folder();
        }
        if pressed(&SAVE) {
            self.save_as();
        }
        if pressed(&FIND) {
            self.search = Some(String::new());
        }
        if pressed(&PRINT) {
            self.print();
        }
        if pressed(&QUIT) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let page = self.page();
        for (key, target) in
            [(Key::PageDown, page + 1), (Key::PageUp, page.saturating_sub(1)), (Key::Home, 0), (Key::End, usize::MAX)]
        {
            if ctx.input(|i| i.key_pressed(key)) {
                self.go(target);
            }
        }
        if self.placing.is_some() && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.finish_placing(Choice::Cancel);
        }
    }

    /// Adapta todo al monitor y al tamaño de la ventana.
    fn adapt(&mut self, ctx: &egui::Context) {
        let native = ctx.native_pixels_per_point().unwrap_or(1.0);
        if native != self.scale_factor {
            // Al abrir y al pasar a un monitor con otra escala.
            window::refit(self.window);
            self.scale_factor = native;
        }
        let size = ctx.input(|i| i.viewport_rect().size()) * ctx.zoom_factor();
        let zoom = window::zoom((size.x, size.y));
        if (zoom - ctx.zoom_factor()).abs() > 0.001 {
            ctx.set_zoom_factor(zoom);
        }
    }
}

impl Placing {
    /// Botones junto al recuadro de la firma, siempre dentro de lo que se ve de la hoja.
    fn buttons(&self, ui: &Ui, stamp: Rect) -> Option<Choice> {
        /// Separación con el recuadro y con los bordes.
        const GAP: f32 = 8.0;
        let id = Id::unique("botones de posición");
        let view = ui.clip_rect().shrink(GAP);
        // La primera vez aún no se conoce su tamaño.
        let size = ui.ctx().memory(|m| m.area_rect(id)).map_or(vec2(240.0, 48.0), |r| r.size());
        let below = stamp.bottom() + GAP;
        let y = if below + size.y <= view.bottom() { below } else { stamp.top() - GAP - size.y };
        let last = (view.max - size).max(view.min);
        let at = pos2(stamp.center().x - size.x / 2.0, y).clamp(view.min, last);
        let accept = if self.pages.is_some() { "Usar esta posición" } else { "Firmar aquí" };
        egui::Area::new(id)
            .order(egui::Order::Middle)
            .fixed_pos(at)
            .constrain(false)
            .show(ui.ctx(), |ui| theme::choice(ui, accept, "Cancelar"))
            .inner
            .map(|is_accepted| if is_accepted { Choice::Accept } else { Choice::Cancel })
    }

    /// Dibuja la firma tal como quedará, y la mueve con el ratón. `k`: tamaño de un punto en la pantalla.
    fn show(&mut self, ui: &Ui, page: Rect, k: f32, config: &Config) -> Rect {
        let content = Content {
            signer: "NOMBRE DEL FIRMANTE",
            reason: &config.reason(&self.style),
            number: "",
            dated: "",
            texts: &config.texts,
            when: Moment::now(),
        };
        let stamp = Stamp::new(&self.style, self.logo.as_ref(), &content);
        // Igual que al firmar: si no cabe se encoge, y no se sale de la página.
        let size = vec2(stamp.width as f32, stamp.height as f32) * k;
        let shrink = (page.width() / size.x).min(page.height() / size.y).min(1.0);
        let (size, k) = (size * shrink, k * shrink);
        let limit = (page.size() - size).max(Vec2::ZERO);
        let response = ui.interact(page, Id::unique("posicion"), Sense::click_and_drag());
        let offset = vec2(self.at.0 as f32 * page.width(), self.at.1 as f32 * page.height());
        let mut offset = offset.min(limit);
        if response.clicked()
            && let Some(p) = response.interact_pointer_pos()
        {
            offset = p - page.min - size / 2.0;
        }
        offset = (offset + response.drag_delta()).max(Vec2::ZERO).min(limit);
        self.at = (f64::from(offset.x / page.width()), f64::from(offset.y / page.height()));
        response.on_hover_cursor(egui::CursorIcon::Move);
        let rect = Rect::from_min_size(page.min + offset, size);
        let painter = ui.painter_at(page);
        painter.rect_filled(rect, 0.0, Color32::from_rgba_unmultiplied(255, 255, 255, 200));
        if let (Some([x, y, w, h]), Some(texture)) = (stamp.picture, &self.texture) {
            let (x, y, w, h) = (x as f32 * k, y as f32 * k, w as f32 * k, h as f32 * k);
            let at = Rect::from_min_size(pos2(rect.left() + x, rect.bottom() - y - h), vec2(w, h));
            painter.image(texture.id(), at, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
        }
        for line in &stamp.lines {
            let at = pos2(rect.left() + line.x as f32 * k, rect.bottom() - line.y as f32 * k);
            let font = theme::stamp_font((line.size as f32 * k).max(1.0));
            painter.text(at, Align2::LEFT_BOTTOM, &line.text, font, Color32::BLACK);
        }
        painter.rect_stroke(rect, CornerRadius::ZERO, Stroke::new(1.5, theme::ACCENT), StrokeKind::Outside);
        rect
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.adapt(&ctx);
        if std::mem::take(&mut self.is_on_top) {
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(egui::WindowLevel::Normal));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        self.receive();
        self.keys(&ctx);
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_owned()).collect());
        if !dropped.is_empty() && !self.dialog.is_open() && !self.is_order() {
            self.open(dropped);
        }
        let bar = theme::bar(theme::CHROME);
        if self.is_order() {
            Panel::top("orden").frame(theme::header()).show(ui, |ui| self.order_bar(ui));
        } else {
            Panel::top("menu").frame(theme::header()).show(ui, |ui| self.menus(ui));
            Panel::top("barra").frame(theme::tools()).show(ui, |ui| self.toolbar(ui));
        }
        if self.search.is_some() {
            Panel::top("buscar").frame(bar).show(ui, |ui| self.search_bar(ui));
        }
        Panel::bottom("paginas").frame(bar).show(ui, |ui| self.navigation(ui));
        if !self.entries.is_empty() {
            let limit = (ui.available_width() * 0.45).max(160.0);
            Panel::left("documentos")
                .resizable(true)
                .default_size(250.0_f32.min(limit))
                .size_range(150.0..=limit)
                .frame(theme::bar(theme::SIDEBAR))
                .show(ui, |ui| self.list(ui));
        }
        let back = egui::Frame::new().fill(theme::DESK);
        CentralPanel::default().frame(back).show(ui, |ui| self.document(ui));
        dialogs::show(self, &ctx);
    }
}
