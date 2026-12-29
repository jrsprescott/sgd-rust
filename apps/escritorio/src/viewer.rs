//! Hilo que abre, dibuja, busca e imprime el documento: la ventana nunca espera por él.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use eframe::egui::Context;
use motor::pdfium::{Document, Library, OpenError, Picture, Purpose};

use crate::print::Printer;

/// Página dibujada a un tamaño en píxeles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shot {
    pub page: usize,
    pub width: i32,
    pub height: i32,
}

pub enum Ask {
    Open { path: PathBuf, password: String },
    Render(Shot),
    Find(String),
    Print { printer: Printer, pages: Vec<usize> },
}

pub enum Answer {
    Opened {
        path: PathBuf,
        sizes: Vec<(f32, f32)>,
    },
    Locked(PathBuf),
    Failed {
        path: PathBuf,
        error: String,
    },
    Drawn(Shot, Picture),
    /// Página y zona de cada resultado.
    Found(Vec<(usize, [f32; 4])>),
    Printed(Result<(), String>),
}

pub struct Viewer {
    asks: Sender<Ask>,
    pub answers: Receiver<Answer>,
}

impl Viewer {
    pub fn start(ctx: Context) -> Self {
        let (asks, inbox) = mpsc::channel();
        let (outbox, answers) = mpsc::channel();
        thread::spawn(move || work(&inbox, &outbox, &ctx));
        Self { asks, answers }
    }

    pub fn ask(&self, ask: Ask) {
        // Solo falla si el hilo terminó, y entonces el programa se está cerrando.
        let _ = self.asks.send(ask);
    }
}

fn work(inbox: &Receiver<Ask>, outbox: &Sender<Answer>, ctx: &Context) {
    let library = Library::load(&motor::places::pdfium());
    let mut doc: Option<Document> = None;
    while let Ok(mut ask) = inbox.recv() {
        // Al mover el tamaño de la ventana se piden muchos dibujos: solo interesa el último.
        let mut next = None;
        while matches!(ask, Ask::Render(_)) {
            match inbox.try_recv() {
                Ok(newer @ Ask::Render(_)) => ask = newer,
                Ok(other) => {
                    next = Some(other);
                    break;
                }
                Err(_) => break,
            }
        }
        for ask in std::iter::once(ask).chain(next) {
            if let Some(answer) = answer(ask, &library, &mut doc) {
                if outbox.send(answer).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        }
    }
}

fn answer(ask: Ask, library: &Result<Library, String>, doc: &mut Option<Document>) -> Option<Answer> {
    match ask {
        Ask::Open { path, password } => {
            *doc = None;
            let library = match library {
                Ok(library) => library,
                Err(e) => return Some(Answer::Failed { path, error: e.clone() }),
            };
            let data = match motor::sign::read(&path) {
                Ok(data) => data,
                Err(error) => return Some(Answer::Failed { path, error }),
            };
            match library.open(data, &password) {
                Ok(opened) => {
                    let sizes = opened.page_sizes();
                    *doc = Some(opened);
                    Some(Answer::Opened { path, sizes })
                }
                Err(OpenError::Password) => Some(Answer::Locked(path)),
                Err(OpenError::Invalid) => {
                    Some(Answer::Failed { path, error: "El archivo está dañado o no es un PDF.".into() })
                }
            }
        }
        Ask::Render(shot) => {
            let picture = doc.as_ref()?.render(shot.page, shot.width, shot.height, Purpose::Screen).ok()?;
            Some(Answer::Drawn(shot, picture))
        }
        Ask::Find(text) => {
            let doc = doc.as_ref()?;
            let pages = 0..doc.page_sizes().len();
            Some(Answer::Found(pages.flat_map(|p| doc.find(p, &text).into_iter().map(move |r| (p, r))).collect()))
        }
        Ask::Print { printer, pages } => {
            let doc = doc.as_ref()?;
            let sizes = doc.page_sizes();
            let result = pages
                .iter()
                .filter_map(|&p| Some((p, *sizes.get(p)?)))
                .try_for_each(|(p, size)| printer.page(doc, p, size))
                .and_then(|()| printer.finish());
            Some(Answer::Printed(result))
        }
    }
}
