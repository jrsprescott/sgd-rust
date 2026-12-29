use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::Duration;

use rustls::crypto::CryptoProvider;
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use tungstenite::WebSocket;
use tungstenite::client::IntoClientRequest;

use crate::Error;

const CONNECT: Duration = Duration::from_secs(15);
const HANDSHAKE: Duration = Duration::from_secs(60);

pub(crate) type Socket = WebSocket<Stream>;

#[derive(Debug)]
pub(crate) enum Stream {
    /// Solo para las pruebas: [`crate::Launch::parse`] exige conexión cifrada.
    Plain(TcpStream),
    Secure(Box<StreamOwned<ClientConnection, TcpStream>>),
}

impl Stream {
    fn tcp(&self) -> &TcpStream {
        match self {
            Self::Plain(s) => s,
            Self::Secure(s) => &s.sock,
        }
    }
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Plain(s) => s.read(buf),
            Self::Secure(s) => s.read(buf),
        }
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Self::Plain(s) => s.write(buf),
            Self::Secure(s) => s.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Plain(s) => s.flush(),
            Self::Secure(s) => s.flush(),
        }
    }
}

/// Se conecta y devuelve también la dirección de este equipo. Las lecturas esperan como mucho `tick`.
pub(crate) fn connect(url: &str, tick: Duration) -> Result<(Socket, String), Error> {
    let offline = |_| Error::new("No se pudo conectar con el SGD. Revisa el Internet y vuelve a ingresar.");
    let bad = || Error::new("La dirección del SGD no es válida.");
    let request = url.into_client_request().map_err(|_| bad())?;
    let uri = request.uri();
    let host = uri.host().ok_or_else(bad)?.to_owned();
    let is_secure = uri.scheme_str() == Some("wss");
    let port = uri.port_u16().unwrap_or(if is_secure { 443 } else { 80 });
    let addresses = (host.as_str(), port).to_socket_addrs().map_err(offline)?;
    let tcp = addresses
        .map(|a| TcpStream::connect_timeout(&a, CONNECT))
        .reduce(|found, next| found.or(next))
        .ok_or_else(bad)?
        .map_err(offline)?;
    tcp.set_read_timeout(Some(HANDSHAKE)).map_err(offline)?;
    tcp.set_write_timeout(Some(HANDSHAKE)).map_err(offline)?;
    let address = tcp.local_addr().map_or_else(|_| "NO_OK".into(), |a| a.ip().to_string());
    let stream = if is_secure {
        let name = ServerName::try_from(host).map_err(|_| bad())?;
        let client = ClientConnection::new(Arc::new(tls()?), name).map_err(|_| bad())?;
        Stream::Secure(Box::new(StreamOwned::new(client, tcp)))
    } else {
        Stream::Plain(tcp)
    };
    let (socket, _) = tungstenite::client(request, stream)
        .map_err(|_| Error::new("El SGD no aceptó la conexión. Vuelve a ingresar al sistema."))?;
    // En el propio socket: en Windows el límite puesto en una copia no vale para el original.
    socket.get_ref().tcp().set_read_timeout(Some(tick)).map_err(offline)?;
    Ok((socket, address))
}

/// Cifrado de todas las conexiones.
pub(crate) fn crypto() -> Arc<CryptoProvider> {
    #[expect(deprecated, reason = "aws-lc complica compilar para Android; ring basta para TLS 1.2, el del SGD")]
    let provider = rustls::crypto::ring::default_provider();
    Arc::new(provider)
}

fn tls() -> Result<ClientConfig, Error> {
    let roots = RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
    let config = ClientConfig::builder_with_provider(crypto())
        .with_safe_default_protocol_versions()
        .map_err(|e| Error::new(format!("No se pudo preparar la conexión segura: {e}")))?;
    Ok(config.with_root_certificates(roots).with_no_client_auth())
}
