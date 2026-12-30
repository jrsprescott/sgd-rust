//! Un SGD simulado: servidor de documentos y socket, con el formato de los mensajes reales.

use std::cell::RefCell;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::thread;

use serde_json::{Value, json};
use tungstenite::handshake::server::{Request, Response};

use super::*;

#[derive(Default)]
struct Fake {
    opened: RefCell<Vec<PathBuf>>,
    signed: RefCell<Vec<SignRequest>>,
    missing: RefCell<Vec<PathBuf>>,
    transfers: RefCell<Vec<bool>>,
}

impl Host for &Fake {
    fn open(&self, path: &Path) -> Result<(), Error> {
        self.opened.borrow_mut().push(path.into());
        Ok(())
    }

    fn open_folder(&self, _: &Path) -> Result<(), Error> {
        Ok(())
    }

    fn sign(&self, requests: Vec<SignRequest>) -> Result<(), Error> {
        self.signed.borrow_mut().extend(requests);
        Ok(())
    }

    fn missing(&self, path: &Path) {
        self.missing.borrow_mut().push(path.into());
    }

    fn transferred(&self, is_ok: bool) {
        self.transfers.borrow_mut().push(is_ok);
    }
}

/// Peticiones de carga que recibió el servidor: cabecera `filename` y contenido.
type Uploads = mpsc::Receiver<(String, Vec<u8>)>;

fn documents() -> (String, Uploads) {
    let server = TcpListener::bind("127.0.0.1:0").expect("puerto libre");
    let base = format!("http://{}/sgd/", server.local_addr().expect("dirección"));
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for stream in server.incoming() {
            let mut stream = BufReader::new(stream.expect("conexión"));
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                if stream.read_until(b'\n', &mut head).unwrap_or(0) == 0 {
                    break;
                }
            }
            let head: String = head.iter().map(|&b| char::from(b)).collect();
            let header = |name: &str| {
                head.lines()
                    .find_map(|l| l.split_once(": ").filter(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v))
            };
            let (kind, body) = if head.starts_with("POST") {
                let len = header("content-length").and_then(|l| l.parse().ok()).expect("con tamaño");
                let mut data = vec![0; len];
                stream.read_exact(&mut data).expect("completo");
                let _ = tx.send((header("filename").unwrap_or_default().into(), data));
                ("text/plain", "OK-CARGADO\r\notra")
            } else if head.contains("falla") {
                ("application/std", "No tiene permiso")
            } else {
                ("application/pdf", "%PDF-1.7 prueba")
            };
            let _ = write!(
                stream.get_mut(),
                "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    (base, rx)
}

/// Envía las órdenes una a una y devuelve lo que contesta el programa a cada una.
fn talk(base: &str, folder: &Folder, fake: &Fake, orders: Vec<Value>) -> Vec<Value> {
    let server = TcpListener::bind("127.0.0.1:0").expect("puerto libre");
    let url = format!("ws://{}/chat/1/", server.local_addr().expect("dirección"));
    let web = thread::spawn(move || {
        let (stream, _) = server.accept().expect("conexión");
        let mut path = String::new();
        let mut socket = tungstenite::accept_hdr(stream, |request: &Request, response: Response| {
            path = request.uri().path().to_owned();
            Ok(response)
        })
        .expect("saludo");
        assert_eq!(path, "/chat/1/APPCLIENT", "se presenta como programa");
        let mut answers = Vec::new();
        for order in orders {
            socket.send(Frame::text(order.to_string())).expect("envío");
            let text = socket.read().expect("respuesta").into_text().expect("texto");
            answers.push(serde_json::from_str(&text).expect("JSON"));
        }
        socket.send(Frame::text(order("TERMINATE_APP", Value::Null).to_string())).expect("envío");
        assert!(matches!(socket.read(), Ok(Frame::Close(_)) | Err(_)), "termina cuando la web lo pide");
        answers
    });
    let computer = Computer { name: "EQUIPO".into(), user: "usuario".into() };
    Session::new(Launch::unchecked(base, &url), folder.clone(), computer, fake).run().expect("termina bien");
    web.join().expect("la web no falla")
}

fn order(action: &str, message: Value) -> Value {
    let message = if message.is_null() { message } else { message.to_string().into() };
    json!({"message": message, "sender": "", "destination": "APPCLIENT", "accion": action, "nrOperacion": "7198500"})
}

fn temporary(name: &str) -> Folder {
    let path = std::env::temp_dir().join(format!("sgd-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&path);
    Folder::open(path).expect("se crea")
}

#[test]
fn follows_a_document_from_draft_to_upload() {
    let (base, uploads) = documents();
    let (folder, fake) = (temporary("carga"), Fake::default());
    let docx = json!({"urlDoc": "documento?accion=creaDocx&nuAnn=2026", "rutaDoc": "2026|OFICIO AÑO.docx", "remplazaArchivo": false});
    let pdf = json!({"urlDoc": "documento?accion=cargaDoc", "rutaDoc": "2026|OFICIO AÑO.pdf", "verBloqueo": false});
    let answers = talk(
        &base,
        &folder,
        &fake,
        vec![
            order("CONEXION", Value::Null),
            order("GENERAR_DOCUMENTO", docx),
            order("VERIFICAR_EXISTE_DOC", pdf.clone()),
            order("CARGAR_DOCUMENTO", pdf.clone()),
        ],
    );
    assert_eq!(answers[0]["destination"], "BROWSER");
    assert_eq!(answers[0]["sender"], "CSHARP");
    assert_eq!(answers[0]["nrOperacion"], "7198500");
    assert!(answers[0].as_object().expect("objeto").contains_key("messageFM"), "los campos vacíos también van");
    let info: Value =
        serde_json::from_str(answers[0]["message"].as_str().expect("texto")).expect("JSON dentro del JSON");
    assert_eq!(
        (&info["nombrePC"], &info["swFirma"], &info["ipPC"]),
        (&json!("EQUIPO"), &json!("O"), &json!("127.0.0.1"))
    );
    assert_eq!((&answers[1]["error"], &answers[1]["message"]), (&json!("0"), &json!("OK")));
    assert_eq!(answers[2]["message"], "NO");
    assert_eq!(answers[3]["error"], "1");
    let expected = folder.path().join("2026").join("OFICIO AÑO.pdf");
    assert_eq!(*fake.missing.borrow(), [expected.clone(), expected.clone()], "al verificar y al cargar");

    fs::write(&expected, b"%PDF-1.7 listo").expect("se escribe");
    let answers =
        talk(&base, &folder, &fake, vec![order("VERIFICAR_EXISTE_DOC", pdf.clone()), order("CARGAR_DOCUMENTO", pdf)]);
    assert_eq!(answers[0]["message"], "SI");
    assert_eq!((&answers[1]["error"], &answers[1]["message"]), (&json!("0"), &json!("OK-CARGADO")));
    let (name, data) = uploads.recv().expect("llegó");
    assert!(name.contains("OFICIO AÑO_") && name.ends_with(".pdf"), "{name}");
    assert_eq!(data, b"%PDF-1.7 listo");
    fs::remove_dir_all(folder.path()).expect("se limpia");
}

#[test]
fn keeps_a_draft_unless_asked() {
    let (base, _uploads) = documents();
    let (folder, fake) = (temporary("borrador"), Fake::default());
    let path = folder.path().join("2026").join("A.docx");
    fs::create_dir_all(path.parent().expect("carpeta")).expect("se crea");
    fs::write(&path, b"trabajo del usuario").expect("se escribe");
    let ask = |replace: bool| {
        order("GENERAR_DOCUMENTO", json!({"urlDoc": "x", "rutaDoc": "2026|A.docx", "remplazaArchivo": replace}))
    };
    talk(&base, &folder, &fake, vec![ask(false)]);
    assert_eq!(fs::read(&path).expect("existe"), b"trabajo del usuario");
    talk(&base, &folder, &fake, vec![ask(true)]);
    assert_eq!(fs::read(&path).expect("existe"), b"%PDF-1.7 prueba");
    fs::remove_dir_all(folder.path()).expect("se limpia");
}

#[test]
fn prepares_signatures_with_the_expected_name() {
    let (base, _uploads) = documents();
    let (folder, fake) = (temporary("firma"), Fake::default());
    let name = "TEMP|R1.2$PROVEIDO$9-2026-GRS$Trujillo$2026$10$22$N.pdf";
    let old = folder.path().join("TEMP").join("R1.2$PROVEIDO$9-2026-GRS$Trujillo$2026$10$22$N[NF].pdf");
    fs::write(&old, b"de otra vez").expect("se escribe");
    let answers = talk(
        &base,
        &folder,
        &fake,
        vec![order("EJECUTAR_FIRMA", json!({"urlDoc": "reporte?coReporte=1.pdf", "rutaDoc": name, "tipoFirma": "1"}))],
    );
    assert_eq!(answers[0]["message"], "OK");
    let signed = fake.signed.borrow();
    assert_eq!((signed.len(), signed[0].kind), (1, SignKind::Holder));
    assert_eq!(signed[0].output(), old);
    assert!(signed[0].path.is_file() && !old.exists(), "lo firmado antes no cuenta");
    fs::remove_dir_all(folder.path()).expect("se limpia");
}

#[test]
fn reports_what_the_server_says() {
    let (base, _uploads) = documents();
    let (folder, fake) = (temporary("errores"), Fake::default());
    let view = |url: &str, name: &str| order("VER_DOCUMENTO", json!({"urlDoc": url, "rutaDoc": name}));
    let answers = talk(
        &base,
        &folder,
        &fake,
        vec![view("falla", "TEMP|a.pdf"), view("x", "..|..|a.pdf"), view("x", "TEMP|b.pdf")],
    );
    assert_eq!((&answers[0]["error"], &answers[0]["message"]), (&json!("1"), &json!("No tiene permiso")));
    assert_eq!(answers[1]["error"], "1");
    assert_eq!(answers[2]["error"], "0");
    assert_eq!(*fake.opened.borrow(), [folder.path().join("TEMP").join("b.pdf")]);
    assert_eq!(*fake.transfers.borrow(), [true], "que el SGD niegue un documento no es culpa de la conexión");
    // Un puerto que se acaba de cerrar: nadie contesta.
    let closed = TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()).expect("dirección");
    talk(&format!("http://{closed}/"), &folder, &fake, vec![view("x", "TEMP|c.pdf")]);
    assert_eq!(*fake.transfers.borrow(), [true, false]);
    fs::remove_dir_all(folder.path()).expect("se limpia");
}

#[test]
fn notices_a_connection_that_went_silent() {
    let server = TcpListener::bind("127.0.0.1:0").expect("puerto libre");
    let address = server.local_addr().expect("dirección");
    let silent = thread::spawn(move || {
        let mut socket = tungstenite::accept(server.accept().expect("conexión").0).expect("saludo");
        while !matches!(socket.read().expect("aviso de vida"), Frame::Ping(_)) {}
        socket.flush().expect("respuesta");
        // Sigue abierta, pero ya no contesta: como al cambiar de wifi a datos.
        socket
    });
    let url = format!("ws://{address}/chat/1/");
    let launch = Launch::unchecked("", &url);
    let computer = Computer { name: "PC".into(), user: "yo".into() };
    let fake = Fake::default();
    let folder = temporary("silencio");
    let error = Session::new(launch, folder, computer, &fake).run().expect_err("se nota el corte");
    assert!(error.to_string().contains("Se cortó"), "{error}");
    drop(silent.join());
}
