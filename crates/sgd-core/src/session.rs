use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use tungstenite::Message as Frame;

use crate::folder::{Folder, file_name};
use crate::message::{ComputerInfo, Document, Message, SignKind, UploadResult};
use crate::socket::{self, Socket};
use crate::transfer::{Activity, Transfer};
use crate::{Error, Launch};

/// Cada cuánto se le pregunta a la web si la sesión sigue abierta, como el programa original.
const KEEP_ALIVE: Duration = Duration::from_secs(600);
/// Cada cuánto se comprueba que la red sigue viva y cuánto se espera la respuesta. Un celular que cambia de wifi a
/// datos no se entera de otro modo de que su conexión ya no sirve.
const PULSE: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 20 });
/// Cada cuánto se mira si hay que terminar.
const TICK: Duration = Duration::from_millis(500);

/// Lo que cada sistema hace a su manera.
pub trait Host {
    /// Abre un documento ya descargado para verlo o editarlo.
    ///
    /// # Errors
    ///
    /// Si no hay ningún programa que lo abra.
    fn open(&self, path: &Path) -> Result<(), Error>;

    /// Abre la carpeta principal.
    ///
    /// # Errors
    ///
    /// Si el sistema no puede mostrarla.
    fn open_folder(&self, path: &Path) -> Result<(), Error>;

    /// Empieza a firmar. No espera a que termine: la web pregunta después si existe el documento firmado.
    ///
    /// # Errors
    ///
    /// Si este equipo no puede firmar.
    fn sign(&self, requests: Vec<SignRequest>) -> Result<(), Error>;

    /// La web buscó un documento que no está. En el celular es el momento de pedir el PDF.
    fn missing(&self, _path: &Path) {}

    /// Hay conexión con el SGD.
    fn connected(&self) {}

    /// Un documento se descargó o se cargó, o no se pudo por culpa de la conexión.
    fn transferred(&self, _is_ok: bool) {}

    /// Lo que está pasando, para mostrarlo.
    fn status(&self, _text: &str) {}
}

/// Documento que el SGD pide firmar, ya descargado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignRequest {
    pub path: PathBuf,
    pub kind: SignKind,
}

impl SignRequest {
    /// Dónde buscará el SGD el documento firmado.
    pub fn output(&self) -> PathBuf {
        let stem = self.path.file_stem().unwrap_or_default().to_string_lossy();
        self.path.with_file_name(format!("{stem}{}.pdf", self.kind.suffix()))
    }
}

/// Datos de este equipo que la web muestra y registra.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Computer {
    pub name: String,
    pub user: String,
}

/// Termina una [`Session`] desde otro hilo.
#[derive(Debug, Clone, Default)]
pub struct Stopper(Arc<AtomicBool>);

impl Stopper {
    pub fn stop(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    fn is_stopped(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// Conexión con el SGD.
#[derive(Debug)]
pub struct Session<H> {
    host: H,
    folder: Folder,
    transfer: Transfer,
    computer: Computer,
    launch: Launch,
    stopper: Stopper,
}

enum Reply {
    Send(Box<Message>),
    Silent,
    Alive,
    Close,
}

impl<H: Host> Session<H> {
    pub fn new(launch: Launch, folder: Folder, computer: Computer, host: H) -> Self {
        let transfer = Transfer::new(launch.base());
        Self { host, folder, transfer, computer, launch, stopper: Stopper::default() }
    }

    pub fn stopper(&self) -> Stopper {
        self.stopper.clone()
    }

    /// Para saber desde otro hilo si un documento se quedó a medias.
    pub fn activity(&self) -> Activity {
        self.transfer.activity().clone()
    }

    /// Avisa de cómo le fue a la conexión. Que el documento no exista o el SGD lo niegue no es culpa suya.
    fn noted<T>(&self, result: Result<T, Error>) -> Result<T, Error> {
        match &result {
            Ok(_) => self.host.transferred(true),
            Err(e) if e.is_network() => self.host.transferred(false),
            Err(_) => {}
        }
        result
    }

    /// Atiende las órdenes hasta que la web cierra la sesión.
    ///
    /// # Errors
    ///
    /// Si no se puede conectar o la conexión se corta.
    pub fn run(&self) -> Result<(), Error> {
        let (mut socket, address) = socket::connect(&self.launch.socket(), TICK)?;
        self.host.connected();
        self.host.status("Conectado con el SGD.");
        let (mut asked, mut is_waiting) = (Instant::now(), false);
        let (mut pinged, mut is_pending, mut has_pulse) = (Instant::now(), false, false);
        loop {
            if self.stopper.is_stopped() {
                return close(&mut socket);
            }
            if asked.elapsed() >= KEEP_ALIVE {
                if is_waiting {
                    // Nadie contestó a la pregunta anterior: el usuario ya no está en el SGD.
                    return close(&mut socket);
                }
                send(&mut socket, &reply("TERMINATE_APP", "TERMINATE_APP", Ok("OK".into())))?;
                (asked, is_waiting) = (Instant::now(), true);
            }
            let text = match socket.read() {
                Ok(Frame::Text(text)) => text,
                Ok(Frame::Close(_)) => return Ok(()),
                Ok(Frame::Pong(_)) => {
                    (is_pending, has_pulse) = (false, true);
                    continue;
                }
                Ok(_) => continue,
                Err(tungstenite::Error::Io(e))
                    if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) =>
                {
                    // Lo pendiente de enviar, como la respuesta a un «ping».
                    let _ = socket.flush();
                    if pinged.elapsed() >= PULSE {
                        // Solo se exige respuesta a un servidor que ya contestó alguna vez.
                        if is_pending && has_pulse {
                            return Err(Error::new("Se cortó la conexión con el SGD."));
                        }
                        let ping = Frame::Ping(Vec::new().into());
                        socket.send(ping).map_err(|_| Error::new("Se cortó la conexión con el SGD."))?;
                        (pinged, is_pending) = (Instant::now(), true);
                    }
                    continue;
                }
                Err(tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed) => return Ok(()),
                Err(_) => return Err(Error::new("Se cortó la conexión con el SGD.")),
            };
            let Ok(order) = serde_json::from_str::<Message>(&text) else {
                self.host.status("El SGD envió una orden que no se entiende.");
                continue;
            };
            match self.obey(&order, &address) {
                Reply::Send(message) => send(&mut socket, &message)?,
                Reply::Silent => {}
                Reply::Alive => is_waiting = false,
                Reply::Close => return close(&mut socket),
            }
        }
    }

    fn obey(&self, order: &Message, address: &str) -> Reply {
        let action = order.accion.as_deref().unwrap_or_default();
        let number = order.nr_operacion.as_deref().unwrap_or_default();
        let result = match action {
            "CONEXION" => Ok(self.introduce(address)),
            // La página de requisitos pregunta si el programa está instalado.
            "APP_INSTALL" => Ok("OK".into()),
            "CONTINUE_APP" => return Reply::Alive,
            "TERMINATE_APP" => return Reply::Close,
            "VER_RUTA_PRINCIPAL" => {
                if let Err(e) = self.host.open_folder(self.folder.path()) {
                    self.host.status(&e.to_string());
                }
                return Reply::Silent;
            }
            // El original tampoco contesta: la web no lo usa.
            "SELECCIONAR_DIRECTORIO" => return Reply::Silent,
            "VER_DOCUMENTO" => document(order).and_then(|d| self.view(&d)),
            "ABRIR_DOCUMENTO_PC" => document(order).and_then(|d| self.open_existing(&d)),
            "GENERAR_DOCUMENTO" => document(order).and_then(|d| self.generate(&d)),
            "CARGAR_DOCUMENTO" => document(order).and_then(|d| self.upload(&d)),
            "CARGAR_DOCUMENTO_MASIVO" => return self.upload_all(order, number),
            "VERIFICAR_EXISTE_DOC" => document(order).and_then(|d| self.check(&d)).map(Into::into),
            "VERIFICAR_EXISTE_DOC_MASIVO" => self.check_all(order).map(Into::into),
            "VERIFICAR_DIRECTORIO" => Ok("SI".into()),
            "EJECUTAR_FIRMA" => document(order).and_then(|d| self.sign(vec![d])),
            "EJECUTAR_FIRMA_MASIVA" => sign_list(order).and_then(|list| self.sign(list)),
            _ => {
                self.host.status(&format!("El SGD pidió algo que este programa no conoce: {action}"));
                return Reply::Close;
            }
        };
        if let Err(e) = &result {
            self.host.status(&e.to_string());
        }
        Reply::Send(Box::new(reply(action, number, result)))
    }

    fn introduce(&self, address: &str) -> String {
        let root = self.folder.path().to_string_lossy();
        let info =
            ComputerInfo { name: &self.computer.name, user: &self.computer.user, address, signer: "O", root: &root };
        serde_json::to_string(&info).unwrap_or_default()
    }

    fn view(&self, document: &Document) -> Result<String, Error> {
        let path = self.folder.resolve(&document.ruta_doc)?;
        self.fetch(document, &path)?;
        self.host.open(&path)?;
        Ok("OK".into())
    }

    fn fetch(&self, document: &Document, path: &Path) -> Result<(), Error> {
        self.host.status(&format!("Descargando {}…", file_name(path)));
        self.noted(self.transfer.download(&document.url_doc, &self.folder, path))
    }

    fn open_existing(&self, document: &Document) -> Result<String, Error> {
        let path = self.folder.resolve(&document.ruta_doc)?;
        if !path.is_file() {
            return Err(Error::new(format!("El archivo {} No Existe", file_name(&path))));
        }
        self.host.open(&path)?;
        Ok("OK".into())
    }

    /// Un documento ya empezado no se pierde: solo se vuelve a descargar si la web lo dice.
    fn generate(&self, document: &Document) -> Result<String, Error> {
        let path = self.folder.resolve(&document.ruta_doc)?;
        if document.remplaza_archivo || !path.is_file() {
            self.fetch(document, &path)?;
        }
        self.host.open(&path)?;
        Ok("OK".into())
    }

    fn upload(&self, document: &Document) -> Result<String, Error> {
        let path = self.folder.resolve(&document.ruta_doc)?;
        if !path.is_file() {
            self.host.missing(&path);
        }
        self.host.status(&format!("Cargando {}…", file_name(&path)));
        let answer = self.noted(self.transfer.upload(&document.url_doc, &path))?;
        self.host.status(&format!("Se cargó {}.", file_name(&path)));
        Ok(answer)
    }

    fn upload_all(&self, order: &Message, number: &str) -> Reply {
        let mut code = "O";
        let mut results = Vec::new();
        for document in order.upload.iter().flatten() {
            let result = self.upload(document);
            if let Err(e) = &result {
                self.host.status(&e.to_string());
            }
            // El código es el del último documento, como en el original.
            code = if result.is_ok() { "0" } else { "1" };
            results.push(UploadResult { message: result.unwrap_or_else(|e| e.to_string()) });
        }
        let mut message = reply("CARGAR_DOCUMENTO_MASIVO", number, Ok(String::new()));
        message.error = Some(code.into());
        message.results = Some(results);
        Reply::Send(Box::new(message))
    }

    fn check(&self, document: &Document) -> Result<&'static str, Error> {
        let path = self.folder.resolve(&document.ruta_doc)?;
        if !path.is_file() {
            self.host.missing(&path);
            return Ok("NO");
        }
        Ok(match document.ver_bloqueo {
            false => "SI",
            true if std::fs::OpenOptions::new().append(true).open(&path).is_ok() => "BNO",
            true => "BSI",
        })
    }

    fn check_all(&self, order: &Message) -> Result<&'static str, Error> {
        let mut answer = "SI";
        for document in order.check.iter().flatten() {
            let one = self.check(document)?;
            if one != "SI" {
                answer = one;
            }
        }
        Ok(answer)
    }

    fn sign(&self, documents: Vec<Document>) -> Result<String, Error> {
        let mut requests = Vec::new();
        for document in documents {
            let path = self.folder.resolve(&document.ruta_doc)?;
            self.fetch(&document, &path)?;
            let request = SignRequest { path, kind: SignKind::from_code(&document.tipo_firma) };
            // Uno firmado antes haría creer a la web que este ya está firmado.
            match std::fs::remove_file(request.output()) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => {
                    return Err(Error::new("El documento firmado anterior está abierto en otro programa. Ciérralo."));
                }
                _ => requests.push(request),
            }
        }
        if requests.is_empty() {
            return Err(Error::new("El SGD no envió documentos para firmar."));
        }
        self.host.sign(requests)?;
        Ok("OK".into())
    }
}

/// Documento de una orden, que llega como texto JSON dentro del JSON.
fn document(order: &Message) -> Result<Document, Error> {
    let text = order.message.as_deref().unwrap_or_default();
    serde_json::from_str(text).map_err(|_| Error::new("El SGD envió una orden incompleta."))
}

/// Documentos de la firma en bloque: cada uno viene como objeto o como texto JSON.
fn sign_list(order: &Message) -> Result<Vec<Document>, Error> {
    let list = order.sign.iter().flatten().map(|value| match value.as_str() {
        Some(text) => serde_json::from_str(text),
        None => serde_json::from_value(value.clone()),
    });
    list.collect::<Result<_, _>>().map_err(|_| Error::new("El SGD envió una orden incompleta."))
}

fn reply(action: &str, number: &str, result: Result<String, Error>) -> Message {
    let (code, text) = match result {
        Ok(text) => ("0", text),
        Err(e) => ("1", e.to_string()),
    };
    Message {
        message: Some(text),
        sender: Some("CSHARP".into()),
        destination: Some("BROWSER".into()),
        accion: Some(action.into()),
        error: Some(code.into()),
        nr_operacion: Some(number.into()),
        ..Message::default()
    }
}

fn send(socket: &mut Socket, message: &Message) -> Result<(), Error> {
    let text = serde_json::to_string(message).map_err(|e| Error::new(e.to_string()))?;
    socket.send(Frame::text(text)).map_err(|_| Error::new("Se cortó la conexión con el SGD."))
}

fn close(socket: &mut Socket) -> Result<(), Error> {
    // El servidor puede haber cerrado antes; ya no importa.
    let _ = socket.close(None);
    let _ = socket.flush();
    Ok(())
}

#[cfg(test)]
mod tests;
