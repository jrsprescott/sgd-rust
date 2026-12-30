//! Ventanas de la aplicación: certificados, posición, avance, resultados, configuración, idiomas y verificador.

use std::path::PathBuf;

use eframe::egui::{
    self, Align, Button, Color32, ComboBox, Grid, Id, Image, Key, Layout, Modal, ProgressBar, RichText, ScrollArea,
    TextEdit, Ui, vec2,
};
use motor::batch::Summary;
use motor::cert::{self, Certificate, Validity};
use motor::config::{Config, Kind, Style};
use motor::orders::Order;
use motor::sign::{Job, Pages, Position};
use motor::stamp::Logo;
use motor::verify::{Report, Signature};

use crate::manager::Manager;
use crate::theme::{self, Action, Tone};
use crate::ui::{App, Care, Purpose, Request, TITLE};

/// Aviso del sistema, para cuando no hay ventana.
pub fn alert(text: &str) {
    #[cfg(windows)]
    {
        use motor::wide;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            MB_ICONWARNING, MB_OK, MB_SETFOREGROUND, MB_TOPMOST, MessageBoxW,
        };
        let style = MB_OK | MB_ICONWARNING | MB_SETFOREGROUND | MB_TOPMOST;
        // SAFETY: cadenas terminadas en NUL, vivas durante la llamada.
        unsafe { MessageBoxW(std::ptr::null_mut(), wide(text).as_ptr(), wide(TITLE).as_ptr(), style) };
    }
    #[cfg(target_os = "macos")]
    {
        // Lo muestra el sistema: así sirve en cualquier hilo y sin ventana. El texto va como argumento, no como código.
        const SCRIPT: &str = "on run a\ndisplay alert (item 1 of a) message (item 2 of a)\nend run";
        // Si no se puede avisar no queda nada más que hacer.
        let _ = std::process::Command::new("/usr/bin/osascript").args(["-e", SCRIPT, TITLE, text]).status();
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    eprintln!("{TITLE}: {text}");
}

#[derive(Default)]
pub enum Dialog {
    #[default]
    None,
    Message(String),
    /// Terminó lo que pidió el SGD: al aceptar se cierra el programa.
    Signed(String),
    Certificates(Certificates),
    /// Certificados instalados y del DNI.
    Manager(Manager),
    Mass(Mass),
    Progress,
    Results {
        summary: Summary,
        total: usize,
    },
    Settings(Box<Settings>),
    /// Idioma elegido.
    Languages(String),
    Verify(Verify),
    GoTo(String),
    /// Lo que hace falta para firmar, y lo que no se pudo restablecer.
    Health {
        failed: Vec<String>,
        is_reset: bool,
    },
    Password {
        path: PathBuf,
        text: String,
    },
    Help,
}

impl Dialog {
    pub fn is_open(&self) -> bool {
        !matches!(self, Self::None)
    }
}

/// Certificado de prueba, que no se instala en el equipo. No existe en la versión entregada.
pub fn test_certificates() -> Option<Vec<Certificate>> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let files = std::env::var("FIRMAPERU_PFX").ok()?;
    let mut list = Vec::new();
    for file in files.split(';') {
        list.extend(cert::from_pfx(&std::fs::read(file).ok()?, "prueba").ok()?);
    }
    cert::sort(&mut list);
    Some(list)
}

fn available() -> Result<Vec<Certificate>, String> {
    test_certificates().map_or_else(cert::personal, Ok)
}

/// Comprueba el certificado, salvo el de prueba: nadie publica si está revocado.
pub fn check(certificate: &Certificate) -> Result<(), String> {
    if test_certificates().is_some() { Ok(()) } else { motor::batch::check_certificate(certificate) }
}

/// Un certificado y lo que se muestra de él.
pub struct Row {
    pub certificate: Certificate,
    pub name: String,
    pub issuer: String,
    pub until: String,
    pub since: String,
    days: i64,
    pub validity: Validity,
}

impl Row {
    pub fn new(certificate: Certificate) -> Self {
        let (since, until) = certificate.period();
        Self {
            name: certificate.name(),
            issuer: certificate.issuer(),
            until,
            since,
            days: certificate.seconds_left() / 86_400,
            validity: certificate.validity(),
            certificate,
        }
    }

    /// Estado y su color, lo que dicen las fechas y lo que falta para que caduque.
    pub fn state(&self) -> (&'static str, Tone, String, String) {
        /// Con menos días conviene avisar para renovarlo.
        const SOON: i64 = 30;
        let left = match self.days {
            0 => "Caduca hoy".to_owned(),
            1 => "Falta 1 día".to_owned(),
            n => format!("Faltan {n} días"),
        };
        let until = format!("Vigente hasta: {}", self.until);
        match self.validity {
            Validity::Current if self.days <= SOON => ("Activo, por caducar", Tone::Warning, until, left),
            Validity::Current => ("Activo", Tone::Good, until, left),
            Validity::Expired => ("Caducado", Tone::Bad, format!("Caducó el: {}", self.until), String::new()),
            Validity::NotYet => {
                ("Aún no vigente", Tone::Warning, format!("Vigente desde: {}", self.since), String::new())
            }
        }
    }
}

/// Lista de certificados para firmar.
pub struct Certificates {
    purpose: Purpose,
    rows: Vec<Row>,
    chosen: Option<usize>,
    pages: String,
    number: String,
    pin: String,
    error: String,
}

impl Certificates {
    pub fn new(purpose: Purpose) -> Result<Self, String> {
        let rows: Vec<Row> = available()?.into_iter().map(Row::new).collect();
        // Con uno solo vigente no hay nada que elegir.
        let mut current = rows.iter().enumerate().filter(|(_, r)| r.validity == Validity::Current).map(|(i, _)| i);
        let chosen = current.next().filter(|_| current.next().is_none());
        let (pages, number, pin, error) = (String::new(), String::new(), String::new(), String::new());
        Ok(Self { purpose, rows, chosen, pages, number, pin, error })
    }

    /// Devuelve `false` al cerrarse.
    fn show(&mut self, app: &mut App, ui: &mut Ui) -> bool {
        let count = app.chosen().len();
        let what = match &self.purpose {
            Purpose::Style(request) => request.style.title(),
            Purpose::Sgd => "Firma pedida por el SGD".into(),
        };
        let detail = if count == 1 { format!("{what}: 1 documento") } else { format!("{what}: {count} documentos") };
        theme::heading(ui, "Lista de certificados", &detail);
        if self.rows.is_empty() {
            theme::notice(
                ui,
                Tone::Warning,
                "No hay certificados para firmar en este equipo.\nInserte su DNI electrónico o token en el lector y \
                 pulse «Actualizar».",
            );
        }
        let height = list_height(ui, 430.0);
        ScrollArea::vertical().max_height(height).show(ui, |ui| {
            let mut group = None;
            for (i, row) in self.rows.iter().enumerate() {
                let is_usable = row.validity == Validity::Current;
                if group != Some(is_usable) {
                    group = Some(is_usable);
                    theme::section(ui, if is_usable { "Disponibles para firmar" } else { "No se pueden usar" });
                }
                let (state, tone, dates, note) = row.state();
                let line = theme::Row {
                    title: &row.name,
                    lines: &[format!("Emisor: {}", row.issuer), dates.clone()],
                    state: Some((state, tone)),
                    note: &note,
                    is_chosen: self.chosen == Some(i),
                    is_usable,
                };
                if line.show(ui).clicked() {
                    // Uno caducado se puede ver, pero no elegir.
                    if is_usable {
                        (self.chosen, self.error, self.pin) = (Some(i), String::new(), String::new());
                    } else {
                        self.error = format!("No se puede firmar con ese certificado. {dates}.");
                    }
                }
            }
        });
        let asks_pages = matches!(&self.purpose, Purpose::Style(r) if r.pages.is_none()) && app.all_pages;
        if asks_pages {
            ui.add_space(4.0);
            ui.label("Opcional: seleccione las páginas a firmar/visar digitalmente (por ejemplo: 1,3,5-12):");
            ui.add(TextEdit::singleline(&mut self.pages).desired_width(220.0).hint_text("Todas"));
        }
        if matches!(&self.purpose, Purpose::Style(r) if r.style.kind == Kind::Numbered) {
            ui.horizontal(|ui| {
                ui.label("Número del documento:");
                ui.add(TextEdit::singleline(&mut self.number).desired_width(220.0));
            });
        }
        // En Windows y con el Llavero lo pide el propio sistema.
        if self.chosen.and_then(|i| self.rows.get(i)).is_some_and(|r| r.certificate.needs_pin()) {
            ui.horizontal(|ui| {
                ui.label("PIN del DNI o token:");
                ui.add(TextEdit::singleline(&mut self.pin).password(true).desired_width(160.0));
            });
        }
        if !self.error.is_empty() {
            theme::notice(ui, Tone::Bad, &self.error);
        }
        let cancel = [Action::new("Cancelar")];
        match theme::footer(ui, &[Action::new("Actualizar")], &cancel, Some(Action::new("Aceptar"))) {
            Some("Aceptar") => match self.accept(app, asks_pages) {
                Ok(()) => return false,
                Err(e) => self.error = e,
            },
            Some("Actualizar") => match Self::new(self.purpose.clone()) {
                Ok(new) => *self = new,
                Err(e) => self.error = e,
            },
            Some(_) => return false,
            None => {}
        }
        true
    }

    /// Prepara las firmas, entrega el PIN si hace falta y empieza.
    fn accept(&mut self, app: &mut App, asks_pages: bool) -> Result<(), String> {
        let row = self.chosen.and_then(|i| self.rows.get(i)).ok_or("Debe seleccionar un certificado digital.")?;
        let certificate = row.certificate.clone();
        let config = app.config.as_ref().map_err(Clone::clone)?;
        // El PIN va al final: equivocarse en otra cosa no gasta intentos.
        match &self.purpose {
            Purpose::Sgd => {
                let orders = app.orders();
                if orders.is_empty() {
                    return Err("Debe marcar al menos un documento de la lista.".into());
                }
                let orders = orders.iter().map(|o| Order::new(config, certificate.clone(), o));
                let orders = orders.collect::<Result<Vec<_>, _>>()?;
                self.unlock(&certificate)?;
                app.sign_orders(orders);
            }
            Purpose::Style(request) => {
                let mut job = Job::new(config, &request.style, certificate.clone())?;
                job.position = request.position;
                job.number = self.number.trim().to_owned();
                job.pages = match &request.pages {
                    Some(pages) => pages.clone(),
                    None if asks_pages => Pages::parse(&self.pages)?,
                    None => Pages::Only(vec![1]),
                };
                self.unlock(&certificate)?;
                app.sign(job);
            }
        }
        Ok(())
    }

    /// Un PIN equivocado no se vuelve a enviar: la tarjeta se bloquea tras pocos intentos.
    fn unlock(&mut self, certificate: &Certificate) -> Result<(), String> {
        if !certificate.needs_pin() {
            return Ok(());
        }
        let pin = std::mem::take(&mut self.pin);
        if pin.is_empty() {
            return Err("Escriba el PIN de su DNI o token.".into());
        }
        certificate.unlock(&pin)
    }
}

/// Firma con posición para varios documentos.
pub struct Mass {
    style: Style,
    pub position: Option<Position>,
    pub pages: String,
    pub is_all: bool,
    error: String,
}

impl Mass {
    pub fn new(style: Style) -> Self {
        Self { style, position: None, pages: "1".into(), is_all: false, error: String::new() }
    }

    fn show(&mut self, app: &mut App, ui: &mut Ui) -> bool {
        let detail = format!("{}: {} documentos marcados.", self.style.title(), app.chosen().len());
        theme::heading(ui, "Firmar con posición para múltiples documentos", &detail);
        let mut is_open = true;
        ui.horizontal_wrapped(|ui| {
            ui.label("Documento base:");
            let current = app.current().unwrap_or(0);
            let mut chosen = current;
            ComboBox::from_id_salt("base").selected_text(app.name(current)).width(260.0).show_ui(ui, |ui| {
                for i in 0..app.entries.len() {
                    ui.selectable_value(&mut chosen, i, app.name(i));
                }
            });
            app.select(chosen);
            if ui.button("Seleccionar Posición").clicked() {
                app.place(self.style.clone(), Some((self.pages.clone(), self.is_all)));
                is_open = false;
            }
        });
        if let Some(Position::Fraction { x, y }) = self.position {
            ui.label(format!(
                "Posición elegida: {:.0} % desde la izquierda, {:.0} % desde arriba.",
                x * 100.0,
                y * 100.0
            ));
        }
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label("Páginas donde aparecerá la firma:");
            ui.add_enabled(!self.is_all, TextEdit::singleline(&mut self.pages).desired_width(120.0));
            theme::checkbox(ui, &mut self.is_all, "Firmar en todas las páginas.");
        });
        theme::muted(
            ui,
            "Nota importante: si el documento no cuenta con el rango de página seleccionado, no se firmará. Por \
             ejemplo: 1,3,5-12.",
        );
        if !self.error.is_empty() {
            theme::notice(ui, Tone::Bad, &self.error);
        }
        match theme::footer(ui, &[], &[Action::new("Cerrar")], Some(Action::new("Empezar"))) {
            Some("Empezar") => {
                let pages = match (self.is_all, self.pages.trim().is_empty()) {
                    (true, _) => Ok(Pages::All),
                    (false, true) => Err("Escriba las páginas donde aparecerá la firma.".into()),
                    (false, false) => Pages::parse(&self.pages),
                };
                match (self.position, pages) {
                    (None, _) => self.error = "Debe seleccionar una posición para la firma digital.".into(),
                    (_, Err(e)) => self.error = e,
                    (Some(position), Ok(pages)) => {
                        let request = Request { style: self.style.clone(), position, pages: Some(pages) };
                        app.ask_certificate(Purpose::Style(Box::new(request)));
                        is_open = false;
                    }
                }
            }
            Some(_) => is_open = false,
            None => {}
        }
        is_open
    }
}

/// Configuración de firmas.
pub struct Settings {
    draft: Style,
    reason: String,
    image: Option<PathBuf>,
    preview: Option<(PathBuf, egui::TextureHandle)>,
    note: Result<String, String>,
}

impl Settings {
    pub fn new(config: &Config) -> Self {
        let draft = config.styles.first().cloned().unwrap_or_else(|| Style::template(Kind::Standard, config.next_id()));
        Self { reason: config.reason(&draft), draft, image: None, preview: None, note: Ok(String::new()) }
    }

    fn load(&mut self, config: &Config, style: Style) {
        self.reason = config.reason(&style);
        (self.draft, self.image, self.preview, self.note) = (style, None, None, Ok(String::new()));
    }

    fn show(&mut self, app: &mut App, ui: &mut Ui) -> bool {
        theme::heading(ui, "Configuración de firmas", "");
        let Ok(config) = app.config.as_mut() else { return false };
        let height = list_height(ui, 430.0);

        // Con la altura fijada: la línea vertical ocupa toda la que se le ofrezca.
        let area = vec2(ui.available_width(), height);
        ui.allocate_ui_with_layout(area, Layout::left_to_right(Align::Min), |ui| {
            ui.vertical(|ui| {
                ui.set_width(215.0);
                theme::section(ui, "Firmas");
                let styles = config.styles.clone();
                ScrollArea::vertical().id_salt("tipos").max_height(height - 30.0).show(ui, |ui| {
                    for style in styles {
                        let text = format!("{}  {}", style.id, style.title());
                        let is_chosen = style.id == self.draft.id;
                        let button =
                            Button::selectable(is_chosen, text).right_text("").wrap_mode(egui::TextWrapMode::Truncate);
                        if ui.add(button.min_size(vec2(ui.available_width(), 0.0))).clicked() {
                            self.load(config, style);
                        }
                    }
                });
            });
            ui.separator();
            ui.vertical(|ui| {
                ScrollArea::vertical().id_salt("datos").max_height(height).show(ui, |ui| {
                    theme::card(ui, |ui| self.form(config, ui));
                });
            });
        });
        match &self.note {
            Ok(text) if text.is_empty() => {}
            Ok(text) => theme::notice(ui, Tone::Good, text),
            Err(text) => theme::notice(ui, Tone::Bad, text),
        }
        let is_custom = self.draft.is_custom();
        let exists = config.styles.iter().any(|s| s.id == self.draft.id);
        let why = "Las firmas que vienen con el programa no se pueden cambiar.";
        let left = [Action::new("Nuevo"), Action { is_enabled: is_custom && exists, why, ..Action::new("Eliminar") }];
        let save = Action { is_enabled: is_custom, why, ..Action::new("Guardar") };
        match theme::footer(ui, &left, &[Action::new("Cerrar")], Some(save)) {
            Some("Nuevo") => {
                let style = Style::template(Kind::Standard, config.next_id());
                self.load(config, style);
            }
            Some("Guardar") => {
                let id = self.draft.id.clone();
                match config.save_style(self.draft.clone(), &self.reason, self.image.as_deref()) {
                    Ok(()) => {
                        if let Some(saved) = config.styles.iter().find(|s| s.id == id).cloned() {
                            self.load(config, saved);
                        }
                        self.note = Ok("Firma guardada correctamente.".into());
                    }
                    Err(e) => self.note = Err(e),
                }
            }
            Some("Eliminar") => {
                let result = config.remove_style(&self.draft.id);
                if result.is_ok()
                    && let Some(first) = config.styles.first().cloned()
                {
                    self.load(config, first);
                }
                self.note = result.map(|()| "Firma eliminada correctamente.".into());
            }
            Some(_) => return false,
            None => {}
        }
        true
    }

    fn form(&mut self, config: &Config, ui: &mut Ui) {
        let is_custom = self.draft.is_custom();
        let draft = &mut self.draft;
        ui.add_enabled_ui(is_custom, |ui| {
            Grid::new("firma").num_columns(2).spacing([10.0, 5.0]).show(ui, |ui| {
                ui.label("Id firma:");
                ui.label(&draft.id);
                ui.end_row();
                ui.label("Tipo de firma:");
                let before = draft.kind;
                ComboBox::from_id_salt("tipo").selected_text(draft.kind.code()).show_ui(ui, |ui| {
                    for kind in Kind::ALL {
                        ui.selectable_value(&mut draft.kind, kind, kind.code());
                    }
                });
                if draft.kind != before {
                    // Cada tipo trae sus medidas; lo ya escrito se conserva.
                    let base = Style::template(draft.kind, 0);
                    (draft.x, draft.y, draft.width, draft.height, draft.columns) =
                        (base.x, base.y, base.width, base.height, base.columns);
                }
                ui.end_row();
                ui.label("Nombre de firma:");
                ui.add(TextEdit::singleline(&mut draft.name).desired_width(250.0));
                ui.end_row();
                ui.label("Motivo:");
                ui.add(TextEdit::singleline(&mut self.reason).desired_width(250.0));
                ui.end_row();
                let pair = |ui: &mut Ui, name: &str, a: &mut f64, other: &str, b: &mut f64, min: f64| {
                    ui.label(name);
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(a).range(min..=5000.0));
                        ui.label(other);
                        ui.add(egui::DragValue::new(b).range(min..=5000.0));
                    });
                    ui.end_row();
                };
                pair(ui, "PosX:", &mut draft.x, "PosY:", &mut draft.y, 0.0);
                pair(ui, "Ancho:", &mut draft.width, "Alto:", &mut draft.height, 1.0);
                ui.label("Cantidad caracteres:");
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut draft.columns).range(2..=1000));
                    ui.label("Tamaño texto:");
                    ui.add(egui::DragValue::new(&mut draft.text_size).range(1.0..=200.0).fixed_decimals(0));
                });
                ui.end_row();
                ui.label("Formato fecha:");
                ui.add(TextEdit::singleline(&mut draft.date_format).desired_width(250.0));
                ui.end_row();
                ui.label("Sufijo del firmado:");
                ui.add(TextEdit::singleline(&mut draft.suffix).desired_width(80.0));
                ui.end_row();
                ui.label("");
                theme::checkbox(ui, &mut draft.visible, "Firma visible");
                ui.end_row();
                ui.label("Imagen:");
                ui.vertical(|ui| {
                    let (w, h) = Logo::expected_size(draft.kind);
                    ui.label(format!("Dimensiones: {w} x {h}"));
                    if ui.button("Cargar imagen").clicked() {
                        let dialog = rfd::FileDialog::new().set_title("Buscar Imagen");
                        if let Some(path) = dialog.add_filter("Imágenes", &["jpg", "jpeg", "png"]).pick_file() {
                            self.image = Some(path);
                            self.preview = None;
                        }
                    }
                });
                ui.end_row();
            });
        });
        let path = match &self.image {
            Some(path) => path.clone(),
            None if draft.image.is_empty() => return,
            None => config.image_path(draft),
        };
        if self.preview.as_ref().is_none_or(|p| p.0 != path) {
            match std::fs::read(&path)
                .map_err(|e| format!("No se pudo leer la imagen: {e}"))
                .and_then(|d| Logo::decode(&d))
            {
                Ok(logo) => {
                    let size = [logo.image().width() as usize, logo.image().height() as usize];
                    let picture = egui::ColorImage::from_rgba_unmultiplied(size, logo.image());
                    self.preview = Some((path, ui.ctx().load_texture("vista", picture, egui::TextureOptions::LINEAR)));
                }
                Err(e) => {
                    (self.image, self.note) = (None, Err(e));
                    return;
                }
            }
        }
        if let Some((_, texture)) = &self.preview {
            ui.add(Image::new(texture).max_size(vec2(282.0, 101.0)));
        }
    }
}

/// Verificador de firmas.
pub struct Verify {
    name: String,
    report: Option<Report>,
    chosen: usize,
    note: String,
}

impl Verify {
    pub fn new(name: String) -> Self {
        Self { name, report: None, chosen: 0, note: String::new() }
    }

    fn show(&mut self, app: &mut App, ui: &mut Ui) -> bool {
        theme::heading(ui, "Verificación de firmas digitales", &self.name);
        if let Some(result) = app.report_task.as_ref().and_then(|t| t.try_recv().ok()) {
            app.report_task = None;
            match result {
                Ok(report) => self.report = Some(report),
                Err(e) => self.note = e,
            }
        }
        let height = list_height(ui, 440.0);
        if let Some(report) = &self.report {
            ScrollArea::vertical().max_height(height).show(ui, |ui| {
                let count = report.signatures.len();
                let tone = match report.valid_count() {
                    n if n < count => Tone::Bad,
                    _ if count == 0 || report.signatures.iter().any(|s| !s.warnings().is_empty()) => Tone::Warning,
                    _ => Tone::Good,
                };
                theme::notice(ui, tone, report.verdict());
                theme::card(ui, |ui| {
                    Grid::new("resumen").num_columns(2).spacing([24.0, 5.0]).show(ui, |ui| {
                        for (name, value) in [
                            ("Número de firmas", count.to_string()),
                            ("Número de firmas válidas", report.valid_count().to_string()),
                            ("Fecha de verificación", report.date.clone()),
                        ] {
                            theme::muted(ui, name);
                            ui.label(value);
                            ui.end_row();
                        }
                    });
                });
                if report.signatures.is_empty() {
                    return;
                }
                theme::section(ui, "Firmas digitales del documento");
                for (i, s) in report.signatures.iter().enumerate() {
                    let state = if s.is_valid() { ("Válido", Tone::Good) } else { ("No válido", Tone::Bad) };
                    let line = theme::Row {
                        title: &format!("{}. {}", i + 1, s.signer),
                        lines: std::slice::from_ref(&s.date),
                        state: Some(state),
                        note: "",
                        is_chosen: self.chosen == i,
                        is_usable: true,
                    };
                    if line.show(ui).clicked() {
                        self.chosen = i;
                    }
                }
                if let Some(s) = report.signatures.get(self.chosen) {
                    details(ui, s);
                }
            });
        } else if self.note.is_empty() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Generando reporte de verificación, espere un momento por favor...");
            });
        }
        if !self.note.is_empty() {
            ui.label(&self.note);
        }
        let report = Action { is_enabled: self.report.is_some(), ..Action::new("Informe") };
        match theme::footer(ui, &[report], &[], Some(Action::new("Cerrar"))) {
            Some("Informe") => {
                let Some(report) = &self.report else { return true };
                let dialog = rfd::FileDialog::new().set_title("Guardar informe").add_filter("Página web", &["html"]);
                if let Some(path) = dialog.set_file_name(format!("Informe de {}.html", self.name)).save_file() {
                    self.note = match motor::write_file(&path, report.html(&self.name).as_bytes()) {
                        Ok(()) => format!("Se guardó «{}».", path.display()),
                        Err(e) => e,
                    };
                }
                true
            }
            Some(_) => false,
            None => true,
        }
    }
}

/// Datos en dos columnas: nombre y valor.
pub fn table(ui: &mut Ui, id: &str, rows: &[(&str, &str)]) {
    Grid::new(id).num_columns(2).spacing([24.0, 5.0]).show(ui, |ui| {
        for (name, value) in rows {
            theme::muted(ui, *name);
            ui.add(egui::Label::new(*value).wrap());
            ui.end_row();
        }
    });
}

fn details(ui: &mut Ui, s: &Signature) {
    theme::section(ui, "Detalle de la firma digital");
    let warnings = s.warnings();
    if !warnings.is_empty() {
        let text: Vec<String> = warnings.iter().map(ToString::to_string).collect();
        theme::notice(ui, if s.is_valid() { Tone::Warning } else { Tone::Bad }, &text.join("\n"));
    }
    let date = format!("{} ({})", s.date, s.clock());
    theme::card(ui, |ui| {
        let rows = [
            ("Firmante", &*s.signer),
            ("Algoritmo", &*s.algorithm),
            ("Fecha", &*date),
            ("Motivo", &*s.reason),
            ("Lugar", &*s.place),
        ];
        table(ui, "detalle", &rows);
    });
    theme::section(ui, "Ruta de certificación");
    for (i, link) in s.path.iter().enumerate() {
        theme::card(ui, |ui| {
            theme::strong(ui, &link.subject);
            let period = format!("{} a {}", link.from, link.to);
            let listed = if link.in_trust_list { "Sí" } else { "No" };
            let revoked = link.revoked().to_string();
            let rows = [
                ("Emisor", &*link.issuer),
                ("Serie", &*link.serial),
                ("Vigencia", &*period),
                ("En la lista oficial (TSL)", listed),
                ("Revocado", &*revoked),
            ];
            table(ui, &format!("ruta{i}"), &rows);
        });
    }
}

/// Alto de una lista: `wanted`, o menos si la ventana es baja, para que los botones queden siempre a la vista.
pub fn list_height(ui: &Ui, wanted: f32) -> f32 {
    /// Título, márgenes, avisos y botones.
    const REST: f32 = 250.0;
    wanted.min(ui.ctx().content_rect().height() - REST).max(80.0)
}

/// Muestra la ventana abierta, si hay alguna.
pub fn show(app: &mut App, ctx: &egui::Context) {
    let mut dialog = std::mem::take(&mut app.dialog);
    if !dialog.is_open() {
        return;
    }
    let wide = match dialog {
        Dialog::Manager(_) | Dialog::Settings(_) | Dialog::Verify(_) | Dialog::Results { .. } => 680.0,
        Dialog::Mass(_) | Dialog::Certificates(_) | Dialog::Health { .. } => 560.0,
        _ => 420.0,
    };
    let screen = ctx.content_rect();
    let mut is_open = true;
    let modal = Modal::new(Id::unique("ventana")).frame(theme::window(ctx));
    let response = modal.backdrop_color(Color32::from_black_alpha(70)).show(ctx, |ui| {
        ui.set_width(f32::min(wide, screen.width() - 40.0));
        // Si aun así no cabe, se desplaza: los botones nunca quedan fuera de la pantalla.
        let height = screen.height() - 60.0;
        ui.set_max_height(height);
        ScrollArea::vertical().id_salt("todo").max_height(height).show(ui, |ui| {
            is_open = body(app, ui, &mut dialog);
        });
    });
    // La firma en curso solo se detiene con su botón.
    let is_escaped = response.should_close() && ctx.input(|i| i.key_pressed(Key::Escape));
    if is_escaped && !matches!(dialog, Dialog::Progress) {
        is_open = false;
    }
    // Una ventana puede haber abierto otra.
    if is_open && !app.dialog.is_open() {
        app.dialog = dialog;
    }
}

/// El estado de todo, con el botón para restablecerlo.
fn show_health(app: &mut App, ui: &mut Ui, failed: &[String], is_reset: &mut bool) -> bool {
    const RESET: &str = "Restablecer todo";
    const LOG: &str = "Ver registro";
    theme::heading(ui, "Estado", "Lo que hace falta para firmar desde el SGD.");
    for item in &app.health {
        ui.horizontal_top(|ui| {
            let mark = if item.tone == Tone::Good { "✔" } else { "⚠" };
            ui.colored_label(item.tone.ink(), mark);
            ui.vertical(|ui| {
                theme::strong(ui, item.part.title());
                theme::muted(ui, &*item.detail);
            });
        });
        ui.add_space(6.0);
    }
    let is_busy = app.is_checking();
    if is_busy {
        theme::muted(ui, if *is_reset { "Restableciendo…" } else { "Revisando…" });
    } else if *is_reset && failed.is_empty() {
        theme::notice(ui, Tone::Good, "Todo quedó restablecido. Si el SGD estaba abierto, actualiza la página.");
    }
    for problem in failed {
        theme::notice(ui, Tone::Warning, problem);
    }
    let reset = Action { is_enabled: !is_busy, ..Action::new(RESET) };
    let log = crate::health::log_file().filter(|f| f.is_file());
    let left: Vec<Action> = log.iter().map(|_| Action::new(LOG)).collect();
    match theme::footer(ui, &left, &[Action::new("Cerrar")], Some(reset)) {
        Some(RESET) => {
            *is_reset = true;
            app.check_health(Care::Reset);
            true
        }
        Some(LOG) => {
            if let Some(Err(e)) = log.map(|f| crate::system::open(f.as_os_str())) {
                app.dialog = Dialog::Message(e);
            }
            true
        }
        Some(_) => false,
        None => true,
    }
}

fn body(app: &mut App, ui: &mut Ui, dialog: &mut Dialog) -> bool {
    let entered = ui.input(|i| i.key_pressed(Key::Enter));
    let cancel = [Action::new("Cancelar")];
    match dialog {
        Dialog::None => false,
        Dialog::Message(text) => {
            theme::heading(ui, TITLE, "");
            ScrollArea::vertical().max_height(list_height(ui, 260.0)).show(ui, |ui| ui.label(&*text));
            theme::footer(ui, &[], &[], Some(Action::new("Aceptar"))).is_none() && !entered
        }
        Dialog::Signed(text) => {
            theme::heading(ui, TITLE, "");
            theme::notice(ui, Tone::Good, text);
            let is_open = theme::footer(ui, &[], &[], Some(Action::new("Aceptar"))).is_none() && !entered;
            if !is_open {
                app.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            is_open
        }
        Dialog::Certificates(d) => d.show(app, ui),
        Dialog::Manager(d) => d.show(ui),
        Dialog::Mass(d) => d.show(app, ui),
        Dialog::Settings(d) => d.show(app, ui),
        Dialog::Verify(d) => d.show(app, ui),
        Dialog::Progress => {
            let Some(running) = &mut app.running else { return false };
            theme::heading(ui, "Firmando documentos", &running.note);
            let part = running.done as f32 / running.total.max(1) as f32;
            ui.add(ProgressBar::new(part).desired_height(8.0).fill(theme::ACCENT));
            ui.horizontal(|ui| {
                theme::muted(ui, format!("Procesados: {:02} de {:02} documentos.", running.done, running.total));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    theme::strong(ui, format!("{:.0} %", part * 100.0));
                });
            });
            if running.failed > 0 {
                theme::notice(ui, Tone::Bad, &format!("No firmados: {}", running.failed));
            }
            if theme::footer(ui, &[], &cancel, None).is_some() {
                running.cancel();
            }
            true
        }
        Dialog::Results { summary, total } => results(ui, summary, *total),
        Dialog::Health { failed, is_reset } => show_health(app, ui, failed, is_reset),
        Dialog::Languages(chosen) => {
            theme::heading(ui, "Lista de idiomas", "");
            let Ok(config) = app.config.as_mut() else { return false };
            for l in &config.languages {
                let line = theme::Row {
                    title: &l.name,
                    lines: &[],
                    state: l.active.then_some(("Activo", Tone::Good)),
                    note: "",
                    is_chosen: *chosen == l.name,
                    is_usable: true,
                };
                if line.show(ui).clicked() {
                    chosen.clone_from(&l.name);
                }
            }
            let pressed = theme::footer(ui, &[], &cancel, Some(Action::new("Guardar")));
            if pressed == Some("Guardar")
                && let Err(e) = config.set_language(chosen)
            {
                app.say(e);
            }
            pressed.is_none()
        }
        Dialog::GoTo(text) => {
            theme::heading(ui, "Ir a la página", "");
            ui.add(TextEdit::singleline(text).desired_width(120.0)).request_focus();
            let pressed = theme::footer(ui, &[], &cancel, Some(Action::new("Ir")));
            if (pressed == Some("Ir") || entered)
                && let Ok(page) = text.trim().parse::<usize>()
            {
                app.go_to(page.saturating_sub(1));
                return false;
            }
            pressed != Some("Cancelar")
        }
        Dialog::Password { path, text } => {
            theme::heading(ui, "Introduzca la contraseña", "El PDF está protegido. Se puede ver, pero no firmar.");
            ui.add(TextEdit::singleline(text).password(true).desired_width(f32::INFINITY)).request_focus();
            let pressed = theme::footer(ui, &[], &cancel, Some(Action::new("Aceptar")));
            if pressed == Some("Aceptar") || entered {
                app.unlock(path.clone(), std::mem::take(text));
                return false;
            }
            pressed.is_none()
        }
        Dialog::Help => {
            let version = format!("Versión {} en Rust", env!("CARGO_PKG_VERSION"));
            ui.horizontal(|ui| {
                if let Some(icon) = app.icon("icon") {
                    ui.add(Image::new(icon).max_height(52.0));
                }
                ui.vertical(|ui| theme::heading(ui, TITLE, &version));
            });
            theme::section(ui, "Ayuda");
            theme::card(ui, |ui| {
                ui.label(
                    "1. Abra un PDF, o una carpeta para firmar todos sus documentos.\n\
                     2. En la lista, deje marcados los que quiere firmar.\n\
                     3. Elija la firma en los botones o en el menú «Firmas». Con «Más firmas» usted decide la \
                     posición.\n\
                     4. Elija su certificado y escriba su PIN.\n\n\
                     Un documento firmado se guarda junto al original con [F] en el nombre. Si son varios, en una \
                     carpeta nueva con [F].",
                );
            });
            ui.add_space(4.0);
            let origin = "Adaptación interna de TramiteDoc, FirmaONPE y Firma Perú. No es una versión oficial de esas \
                          entidades.";
            ui.label(RichText::new(origin).small().color(theme::MUTED));
            theme::footer(ui, &[], &[], Some(Action::new("Cerrar"))).is_none()
        }
    }
}

fn results(ui: &mut Ui, summary: &Summary, total: usize) -> bool {
    let signed = summary.signed();
    theme::heading(ui, "Resultado", "");
    let tone = if signed == total { Tone::Good } else { Tone::Warning };
    let time = summary.elapsed.as_secs_f64();
    theme::notice(ui, tone, &format!("Se firmaron {signed} de {total} documentos en {time:.1} segundos."));
    if let Some(why) = &summary.stopped {
        theme::notice(ui, Tone::Bad, &format!("Se detuvo antes de terminar: {why}"));
    }
    let failed: Vec<_> = summary.outcomes.iter().filter_map(|o| Some((&o.input, o.result.as_ref().err()?))).collect();
    if !failed.is_empty() {
        theme::section(ui, "Documentos no firmados");
        theme::card(ui, |ui| {
            ScrollArea::vertical().max_height(list_height(ui, 240.0)).auto_shrink([false, true]).show(ui, |ui| {
                for (path, error) in failed {
                    theme::strong(ui, path.file_name().unwrap_or_default().to_string_lossy());
                    ui.label(RichText::new(error).small().color(theme::RED));
                }
            });
        });
    }
    let folder = summary.outcomes.iter().find_map(|o| o.result.as_ref().ok()?.parent());
    if let Some(folder) = folder {
        theme::section(ui, "Carpeta de salida");
        ui.label(folder.display().to_string());
    }
    let open = [Action::new("Abrir carpeta de salida")];
    let left = if folder.is_some() { &open[..] } else { &[] };
    match (theme::footer(ui, left, &[], Some(Action::new("Aceptar"))), folder) {
        (Some("Aceptar"), _) => false,
        (Some(_), Some(folder)) => {
            // Si el Explorador no abre, la ruta ya está a la vista.
            let _ = crate::system::open(folder.as_os_str());
            true
        }
        _ => true,
    }
}
