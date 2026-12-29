//! Ventana de certificados: los instalados en la cuenta del usuario y los del DNI electrónico.
//!
//! Solo permite eliminar certificados instalados que ya caducaron.

use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;

use eframe::egui::{self, ScrollArea, Spinner, Ui};
use motor::card::{self, Card, Dnie};
use motor::cert::{self, KeyPlace, Validity};

use crate::dialogs::{Row, list_height, table, test_certificates};
use crate::theme::{self, Action, Tone};

const HERE: &str = if cfg!(target_os = "macos") { "En esta Mac" } else { "En esta PC" };

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Computer,
    Card,
}

enum View {
    List,
    Details,
    /// Pide confirmar que se eliminan estas filas.
    Confirm(Vec<usize>),
}

pub struct Manager {
    source: Source,
    view: View,
    rows: Vec<Row>,
    chosen: Option<usize>,
    note: Option<(Tone, String)>,
    /// Tarjeta que se leyó.
    card: Option<String>,
    /// Falta el controlador de RENIEC: se ofrece su página.
    needs_driver: bool,
    /// Ventana del programa, para que la del CAN salga delante.
    window: isize,
    /// Lectura de la tarjeta en curso.
    reading: Option<Receiver<Result<Vec<Card>, String>>>,
}

impl Manager {
    pub fn new(source: Source, ctx: &egui::Context, window: isize) -> Self {
        let mut manager = Self {
            source,
            view: View::List,
            rows: Vec::new(),
            chosen: None,
            note: None,
            card: None,
            needs_driver: false,
            window,
            reading: None,
        };
        manager.load(ctx);
        manager
    }

    /// Abre la lista y pide confirmar la limpieza, si hay algo que limpiar.
    pub fn cleaning(ctx: &egui::Context, window: isize) -> Self {
        let mut manager = Self::new(Source::Computer, ctx, window);
        let expired = manager.expired();
        if !expired.is_empty() {
            manager.view = View::Confirm(expired);
        } else if manager.note.is_none() {
            manager.note = Some((Tone::Good, "No hay certificados caducados que eliminar.".into()));
        }
        manager
    }

    fn load(&mut self, ctx: &egui::Context) {
        (self.rows, self.chosen, self.note, self.reading) = (Vec::new(), None, None, None);
        (self.view, self.card, self.needs_driver) = (View::List, None, false);
        match self.source {
            Source::Computer => match test_certificates().map_or_else(cert::installed, Ok) {
                Ok(list) => self.rows = list.into_iter().map(Row::new).collect(),
                Err(e) => self.note = Some((Tone::Bad, e)),
            },
            Source::Card => {
                let (sender, receiver) = mpsc::channel();
                let (ctx, window) = (ctx.clone(), self.window);
                // Una tarjeta tarda, y la ventana no debe quedarse congelada.
                thread::spawn(move || {
                    let cards = test_card().map_or_else(|| card::read(window), |card| Ok(vec![card]));
                    // Si la ventana ya se cerró, el resultado no hace falta.
                    let _ = sender.send(cards);
                    ctx.request_repaint();
                });
                self.reading = Some(receiver);
            }
        }
    }

    fn receive(&mut self) {
        let Some(reading) = &self.reading else { return };
        let cards = match reading.try_recv() {
            Ok(cards) => cards,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("No se pudo leer la tarjeta.".into()),
        };
        self.reading = None;
        match cards {
            Ok(cards) => {
                let names: Vec<_> = cards.iter().map(|c| c.dnie.map_or(&*c.reader, |d| d.name())).collect();
                self.card = Some(names.join("   ·   "));
                self.needs_driver = cards.iter().any(|c| c.dnie.is_some() && !c.has_driver);
                let problems: Vec<_> = cards.iter().filter_map(Card::problem).collect();
                if !problems.is_empty() {
                    self.note = Some((Tone::Warning, problems.join("\n")));
                }
                self.rows = cards.into_iter().flat_map(|c| c.certificates).map(Row::new).collect();
            }
            Err(e) => self.note = Some((Tone::Warning, e)),
        }
    }

    fn expired(&self) -> Vec<usize> {
        if self.source == Source::Card {
            return Vec::new();
        }
        (0..self.rows.len()).filter(|&i| self.rows[i].validity == Validity::Expired).collect()
    }

    /// Devuelve `false` al cerrarse.
    pub fn show(&mut self, ui: &mut Ui) -> bool {
        self.receive();
        match std::mem::replace(&mut self.view, View::List) {
            View::List => return self.list(ui),
            View::Details => self.details(ui),
            View::Confirm(rows) => self.confirm(ui, rows),
        }
        true
    }

    fn list(&mut self, ui: &mut Ui) -> bool {
        theme::heading(ui, "Certificados", "Vea sus certificados y elimine los que ya caducaron.");
        let tabs = [(Source::Computer, HERE), (Source::Card, "En el DNI o token")];
        if let Some(source) = theme::tabs(ui, self.source, &tabs) {
            self.source = source;
            self.load(ui.ctx());
        }
        if self.reading.is_some() {
            ui.add_space(18.0);
            ui.horizontal(|ui| {
                ui.add(Spinner::new().size(18.0));
                ui.label("Leyendo la tarjeta, no la retire del lector…");
            });
            ui.add_space(4.0);
            theme::muted(
                ui,
                "Si es un DNI versión 3, escriba en la ventana que saldrá el número CAN impreso en el DNI.",
            );
            ui.add_space(12.0);
        } else if self.rows.is_empty() && self.note.is_none() {
            theme::notice(ui, Tone::Warning, "No hay certificados instalados en su cuenta.");
        }
        if let Some(card) = &self.card {
            theme::muted(ui, format!("Tarjeta: {card}"));
        }
        let expired = self.expired();
        ScrollArea::vertical().max_height(list_height(ui, 400.0)).show(ui, |ui| {
            let mut group = None;
            for (i, row) in self.rows.iter().enumerate() {
                let is_current = row.validity == Validity::Current;
                if group != Some(is_current) {
                    group = Some(is_current);
                    theme::section(ui, if is_current { "Vigentes" } else { "Caducados o aún no vigentes" });
                }
                let (state, tone, dates, note) = row.state();
                let line = theme::Row {
                    title: &row.name,
                    lines: &[format!("Emisor: {}", row.issuer), format!("Uso: {}", row.certificate.uses()), dates],
                    state: Some((state, tone)),
                    note: &note,
                    is_chosen: self.chosen == Some(i),
                    is_usable: true,
                };
                if line.show(ui).clicked() {
                    self.chosen = Some(i);
                }
            }
        });
        if let Some((tone, text)) = &self.note {
            theme::notice(ui, *tone, text);
        }
        const CHOOSE: &str = "Elija un certificado de la lista.";
        let is_expired = self.chosen.is_some_and(|i| expired.contains(&i));
        let why = match (self.source, self.chosen) {
            (Source::Card, _) => "Los certificados del DNI o token no se pueden eliminar desde aquí.",
            (_, None) => CHOOSE,
            _ => "Solo se pueden eliminar los caducados.",
        };
        let all = format!("Eliminar caducados ({})", expired.len());
        let mut left = vec![
            Action::new("Actualizar"),
            Action { is_enabled: self.chosen.is_some(), why: CHOOSE, ..Action::new("Ver") },
            Action { is_enabled: is_expired, why, ..Action::new("Eliminar") },
        ];
        if !expired.is_empty() {
            left.push(Action::new(&all));
        }
        if self.needs_driver {
            left.push(Action::new("Descargar controlador"));
        }
        match theme::footer(ui, &left, &[], Some(Action::new("Cerrar"))) {
            Some("Cerrar") => return false,
            Some("Actualizar") => self.load(ui.ctx()),
            Some("Descargar controlador") => {
                // Abre el navegador; si falla, la dirección no aporta nada más al aviso ya mostrado.
                let _ = crate::system::open(card::DRIVERS.as_ref());
            }
            Some("Ver") => self.view = View::Details,
            Some("Eliminar") => self.view = View::Confirm(self.chosen.into_iter().collect()),
            Some(_) => self.view = View::Confirm(expired),
            None => {}
        }
        true
    }

    fn details(&mut self, ui: &mut Ui) {
        let Some(row) = self.chosen.and_then(|i| self.rows.get(i)) else { return };
        let cert = &row.certificate;
        let (state, tone, dates, note) = row.state();
        theme::heading(ui, "Detalle del certificado", &row.name);
        let text = if note.is_empty() { format!("{state}. {dates}") } else { format!("{state}. {note}.") };
        theme::notice(ui, tone, &text);
        ui.add_space(6.0);
        let (document, organization, uses) = (cert.document(), cert.organization(), cert.uses());
        let (serial, algorithm, thumbprint) = (cert.serial(), cert.algorithm(), cert.thumbprint());
        let place = match (self.source, cert.key_place()) {
            (Source::Card, _) => "En la tarjeta",
            (_, KeyPlace::Computer) => HERE,
            (_, KeyPlace::Device) => "En el DNI o token",
            (_, KeyPlace::Missing) => "No está: con este certificado no se puede firmar",
        };
        let mut lines = vec![("Titular", &*row.name)];
        // No todos los llevan.
        lines.extend([("Documento", &*document), ("Entidad", &*organization)].iter().filter(|(_, v)| !v.is_empty()));
        lines.extend([
            ("Emisor", &*row.issuer),
            ("Vigente desde", &*row.since),
            ("Vigente hasta", &*row.until),
            ("Uso", &*uses),
            ("Clave privada", place),
            ("Serie", &*serial),
            ("Algoritmo", &*algorithm),
            ("Huella", &*thumbprint),
        ]);
        ScrollArea::vertical().max_height(list_height(ui, 400.0)).show(ui, |ui| {
            theme::card(ui, |ui| table(ui, "certificado", &lines));
        });
        if theme::footer(ui, &[], &[], Some(Action::new("Volver"))).is_none() {
            self.view = View::Details;
        }
    }

    fn confirm(&mut self, ui: &mut Ui, rows: Vec<usize>) {
        let title = match rows.len() {
            1 => "¿Eliminar este certificado caducado?".to_owned(),
            n => format!("¿Eliminar estos {n} certificados caducados?"),
        };
        theme::heading(ui, &title, "Se quitarán de su cuenta en este equipo.");
        ScrollArea::vertical().max_height(list_height(ui, 300.0)).show(ui, |ui| {
            for row in rows.iter().filter_map(|&i| self.rows.get(i)) {
                theme::card(ui, |ui| {
                    theme::strong(ui, &row.name);
                    theme::muted(ui, format!("Emisor: {}", row.issuer));
                    theme::muted(ui, format!("Uso: {}   ·   Caducó el: {}", row.certificate.uses(), row.until));
                });
            }
        });
        theme::notice(
            ui,
            Tone::Warning,
            "No se puede deshacer. Los documentos que ya firmó no cambian y su DNI electrónico no se toca. Si usó \
             alguno para cifrar archivos o correos, consérvelo: podría necesitarlo para abrirlos.",
        );
        let remove = Action { is_danger: true, ..Action::new("Eliminar") };
        match theme::footer(ui, &[], &[Action::new("Cancelar")], Some(remove)) {
            Some("Eliminar") => self.delete(&rows, ui.ctx()),
            Some(_) => {}
            None => self.view = View::Confirm(rows),
        }
    }

    fn delete(&mut self, rows: &[usize], ctx: &egui::Context) {
        // Los de prueba solo están en memoria: no hay nada que quitar de Windows.
        let is_test = test_certificates().is_some();
        let (mut done, mut errors) = (Vec::new(), Vec::new());
        for &i in rows {
            let Some(row) = self.rows.get(i) else { continue };
            match if is_test { Ok(()) } else { cert::delete_expired(&row.certificate) } {
                Ok(()) => done.push(i),
                Err(e) => errors.push(format!("{}: {e}", row.name)),
            }
        }
        if is_test {
            let mut index = 0..;
            self.rows.retain(|_| index.next().is_none_or(|i| !done.contains(&i)));
            self.chosen = None;
        } else {
            self.load(ctx);
        }
        self.note = Some(if errors.is_empty() {
            let text = match done.len() {
                1 => "Se eliminó 1 certificado caducado.".to_owned(),
                n => format!("Se eliminaron {n} certificados caducados."),
            };
            (Tone::Good, text)
        } else {
            (Tone::Bad, format!("Se eliminaron {}. No se pudo con:\n{}", done.len(), errors.join("\n")))
        });
    }
}

/// Tarjeta de prueba, con los certificados de prueba o sin controlador. No existe en la versión entregada.
fn test_card() -> Option<Card> {
    let certificates = test_certificates()?;
    let has_driver = std::env::var_os("FIRMAPERU_SIN_CONTROLADOR").is_none();
    let certificates = if has_driver { certificates } else { Vec::new() };
    Some(Card { reader: "Lector de prueba".into(), dnie: Some(Dnie::V3), has_driver, certificates })
}
