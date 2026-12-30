//! SGD simulado para probar las aplicaciones sin tocar el sistema real.
//!
//! `cargo run -p sgd-core --features pruebas --example sgd_simulado -- <PDF> [equipo]`, y abrir `http://<equipo>:8281/`.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use std::{env, fs, thread};

use serde_json::json;
use tungstenite::Message;
use tungstenite::handshake::server::{ErrorResponse, Request, Response};

/// Por dónde se le envían órdenes a cada programa conectado, con la dirección de su cuenta.
type Queue = Arc<Mutex<Vec<(String, Sender<String>)>>>;

const PAGE: &str = r#"<!doctype html><meta charset="utf-8"><title>SGD simulado</title>
<style>body{font:18px sans-serif;margin:24px}button,a{display:inline-block;font-size:18px;padding:12px;margin:6px}</style>
<h1>SGD simulado</h1><a id="abrir" href="ENLACE">1. Conectar TramiteDoc</a><br>
<button onclick="p('VER_DOCUMENTO','doc.pdf','TEMP|OFICIO-000347-2026.pdf')">2. Ver PDF</button>
<button onclick="p('GENERAR_DOCUMENTO','doc.docx','2026|OFICIO-R1752-2026.docx')">3. Generar documento</button>
<button onclick="p('VERIFICAR_EXISTE_DOC','x','2026|OFICIO-R1752-2026.pdf')">4. Verificar PDF</button>
<button onclick="p('CARGAR_DOCUMENTO','cargar','2026|OFICIO-R1752-2026.pdf')">5. Cargar PDF</button>
<button onclick="p('EJECUTAR_FIRMA','doc.pdf','TEMP|R1.2$PROVEIDO$9-2026-GRS$Trujillo$2026$10$22$N.pdf')">6. Firmar</button>
<button onclick="p('CARGAR_DOCUMENTO','cargar','TEMP|R1.2$PROVEIDO$9-2026-GRS$Trujillo$2026$10$22$N[NF].pdf')">7. Cargar firmado</button>
<p>Anexo: <input type="file" id="anexo" onchange="r.textContent='Anexo: '+this.files[0].name"></p><pre id="r">Sin conexión</pre>
<script>const r=document.getElementById('r');
function p(a,u,d){r.textContent='…';fetch('/orden?'+[a,u,d].map(encodeURIComponent).join('&')).then(x=>x.text()).then(t=>r.textContent=t)}</script>"#;

fn main() {
    let mut args = env::args().skip(1);
    let pdf = fs::read(args.next().expect("falta el PDF de muestra")).expect("se lee el PDF");
    let host = args.next().unwrap_or_else(|| "127.0.0.1".into());
    let link = format!("Tramitedoc:?accion=TraDoc?urlBase=http://{host}:8281/?rutaPri=?ws=ws://{host}:8282/chat/1/");
    let page: Arc<str> = PAGE.replace("ENLACE", &link).into();
    let pdf = Arc::new(pdf);
    let queue = Queue::default();
    let (answered, answers) = mpsc::channel();
    let answers = Arc::new(Mutex::new(answers));
    let sockets = TcpListener::bind("0.0.0.0:8282").expect("puerto 8282 libre");
    {
        let queue = Arc::clone(&queue);
        thread::spawn(move || {
            for stream in sockets.incoming().flatten() {
                let (tx, rx) = mpsc::channel();
                let (queue, answered) = (Arc::clone(&queue), answered.clone());
                thread::spawn(move || talk(stream, &queue, tx, &rx, &answered));
            }
        });
    }
    println!("Listo en http://{host}:8281/  Enlace: {link}");
    for stream in TcpListener::bind("0.0.0.0:8281").expect("puerto 8281 libre").incoming().flatten() {
        // El navegador abre conexiones por adelantado, que se quedan esperando.
        let (page, pdf, queue, answers) =
            (Arc::clone(&page), Arc::clone(&pdf), Arc::clone(&queue), Arc::clone(&answers));
        thread::spawn(move || serve(stream, &page, &pdf, &queue, &answers));
    }
}

fn talk(stream: TcpStream, queue: &Queue, own: Sender<String>, orders: &Receiver<String>, answered: &Sender<String>) {
    // Como el SGD real, solo reconoce al programa si la dirección termina así.
    let mut account = String::new();
    let accepted = tungstenite::accept_hdr(stream, |request: &Request, response: Response| {
        if let Some(path) = request.uri().path().strip_suffix("/APPCLIENT").filter(|p| p.starts_with("/chat/")) {
            path.clone_into(&mut account);
            return Ok(response);
        }
        let mut refused = ErrorResponse::new(None);
        *refused.status_mut() = tungstenite::http::StatusCode::NOT_FOUND;
        Err(refused)
    });
    let Ok(mut socket) = accepted else { return println!("conexión rechazada") };
    let hello =
        json!({"message": null, "sender": "", "destination": "APPCLIENT", "accion": "CONEXION", "nrOperacion": "1"});
    socket.send(Message::text(hello.to_string())).expect("envío");
    println!("<- {}", next_text(&mut socket).expect("respuesta"));
    queue.lock().expect("sin fallos").push((account, own));
    for order in orders {
        if socket.send(Message::text(order)).is_err() {
            return;
        }
        let Some(answer) = next_text(&mut socket) else { return };
        println!("<- {answer}");
        let _ = answered.send(answer.to_string());
    }
}

/// Siguiente respuesta, sin contar los avisos de que la red sigue viva.
fn next_text(socket: &mut tungstenite::WebSocket<TcpStream>) -> Option<Message> {
    loop {
        match socket.read() {
            Ok(message) if message.is_text() => return Some(message),
            Ok(_) => {}
            Err(_) => return None,
        }
    }
}

fn serve(stream: TcpStream, page: &str, pdf: &[u8], queue: &Queue, answers: &Mutex<Receiver<String>>) {
    let mut stream = BufReader::new(stream);
    let (mut head, mut length) = (String::new(), 0);
    loop {
        let mut line = Vec::new();
        if stream.read_until(b'\n', &mut line).unwrap_or(0) <= 2 {
            break;
        }
        let line: String = line.iter().map(|&b| char::from(b)).collect();
        if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = n.trim().parse().unwrap_or(0);
        }
        head.push_str(&line);
    }
    let target = head.split(' ').nth(1).unwrap_or_default();
    println!("-> {}", head.lines().next().unwrap_or_default());
    if target.starts_with("/cuelga") {
        // Empieza a entregar el documento y se detiene.
        let _ = write!(stream.get_mut(), "HTTP/1.1 200 OK\r\nContent-Length: 1000000\r\n\r\n%PDF-1.7");
        return thread::sleep(Duration::from_secs(600));
    }
    if target.starts_with("/error") {
        let _ = stream.read_exact(&mut vec![0; length]);
        let _ = write!(stream.get_mut(), "HTTP/1.1 503 Ocupado\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return;
    }
    let (kind, body) = if target.starts_with("/cargar") {
        let mut data = vec![0; length];
        let _ = stream.read_exact(&mut data);
        let name = head.lines().find(|l| l.to_ascii_lowercase().starts_with("filename:")).unwrap_or_default();
        println!("   carga de {length} bytes, {name}");
        ("text/plain", format!("CARGADO {length} bytes").into_bytes())
    } else if target.starts_with("/doc.pdf") {
        ("application/pdf", pdf.to_vec())
    } else if target.starts_with("/doc.docx") {
        ("application/octet-stream", b"PK documento de prueba".to_vec())
    } else if let Some(query) = target.strip_prefix("/orden?") {
        ("text/plain;charset=utf-8", ask(query, queue, answers).into_bytes())
    } else {
        ("text/html;charset=utf-8", page.as_bytes().to_vec())
    };
    let _ = write!(
        stream.get_mut(),
        "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.get_mut().write_all(&body);
}

fn ask(query: &str, queue: &Queue, answers: &Mutex<Receiver<String>>) -> String {
    let parts: Vec<String> = query.split('&').map(decode).collect();
    let (action, url, path, account) = match parts.as_slice() {
        [action, url, path] => (action, url, path, ""),
        [action, url, path, account] => (action, url, path, account.as_str()),
        _ => return "orden incompleta".into(),
    };
    let document =
        json!({"urlDoc": url, "rutaDoc": path, "tipoFirma": "1", "remplazaArchivo": false, "verBloqueo": false});
    let order = json!({"message": document.to_string(), "sender": "", "destination": "APPCLIENT", "accion": action, "nrOperacion": "7"});
    // La última conexión de esa cuenta; sin cuenta, la última de todas.
    let queue = queue.lock().expect("sin fallos");
    let last = queue.iter().rev().find(|(path, _)| path.ends_with(account)).map(|(_, tx)| tx.clone());
    drop(queue);
    let sent = last.is_some_and(|q| q.send(order.to_string()).is_ok());
    if !sent {
        return "TramiteDoc no está conectado".into();
    }
    answers.lock().expect("sin fallos").recv_timeout(Duration::from_secs(20)).unwrap_or_else(|_| "sin respuesta".into())
}

fn decode(text: &str) -> String {
    let mut out = Vec::new();
    let mut bytes = text.bytes();
    while let Some(b) = bytes.next() {
        if b == b'%' {
            let code: String = bytes.by_ref().take(2).map(char::from).collect();
            out.push(u8::from_str_radix(&code, 16).unwrap_or(b'?'));
        } else {
            out.push(b);
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}
