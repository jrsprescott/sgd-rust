use std::fmt;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};

use crate::Error;

/// Esquema del enlace con el que la web abre el complemento.
pub const SCHEME: &str = "tramitedoc";

/// Un SGD al que entra el personal de la región.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Site {
    pub server: &'static str,
    /// Página de ingreso.
    pub home: &'static str,
}

/// Los SGD de La Libertad.
pub const SITES: [Site; 3] = [
    Site {
        server: "sgdgeresa.regionlalibertad.gob.pe",
        home: "https://sgdgeresa.regionlalibertad.gob.pe:8181/sgd/login.do",
    },
    Site {
        server: "sgdgrll.regionlalibertad.gob.pe",
        home: "https://sgdgrll.regionlalibertad.gob.pe:8181/sgd/login.do",
    },
    Site { server: "sgd.regionlalibertad.gob.pe", home: "https://sgd.regionlalibertad.gob.pe:8181/sgd/login.do" },
];

/// Cualquier servidor del Estado peruano, para el programa de escritorio.
///
/// Los usuarios de la región también entran al SGD del Gobierno Regional y al de otras entidades.
pub const GOVERNMENT: &str = ".gob.pe";

/// Con esto al final de la dirección, el servidor sabe que se conecta el programa y no la página.
const CLIENT: &str = "APPCLIENT";

/// Equipos del SGD simulado: este mismo y el que ve el emulador de Android.
#[cfg(feature = "pruebas")]
const SIMULATED: [&str; 3] = ["127.0.0.1", "localhost", "10.0.2.2"];

/// Datos del enlace `Tramitedoc:`, ya comprobados.
#[derive(Clone, PartialEq, Eq)]
pub struct Launch {
    base: String,
    socket: String,
    root: String,
}

impl fmt::Debug for Launch {
    /// La dirección del socket identifica la sesión del usuario: no se escribe en ningún registro.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Launch").field("base", &self.base).field("root", &self.root).finish_non_exhaustive()
    }
}

impl Launch {
    /// Interpreta el enlace, y solo lo acepta si lleva por conexión cifrada a uno de los servidores `trusted`.
    /// Los que empiezan por punto valen para todo el dominio.
    ///
    /// Cualquier página puede abrir un enlace `Tramitedoc:`; sin esta comprobación podría leer y cargar documentos.
    ///
    /// # Errors
    ///
    /// Si el enlace no es de trámite, está incompleto o lleva a otro servidor.
    pub fn parse(link: &str, trusted: &[&str]) -> Result<Self, Error> {
        let (scheme, rest) = link.trim().split_once(':').ok_or_else(|| Error::new("El enlace no es válido."))?;
        if !scheme.eq_ignore_ascii_case(SCHEME) {
            return Err(Error::new("El enlace no es del SGD."));
        }
        let (mut action, mut base, mut socket, mut root) = (None, None, None, None);
        // Como el programa original: los datos van separados por «?», con «&» por si el navegador lo normaliza.
        for part in rest.split(['?', '&']) {
            let Some((key, value)) = part.split_once('=') else { continue };
            let slot = match key.trim_matches('/').trim() {
                "accion" => &mut action,
                "urlBase" => &mut base,
                "ws" => &mut socket,
                "rutaPri" => &mut root,
                _ => continue,
            };
            *slot = Some(decode(value.trim()));
        }
        // «VerifConf» solo comprueba que el programa está instalado: no lleva dirección de documentos.
        let is_check = match action.as_deref() {
            Some("TraDoc") => false,
            Some("VerifConf") => true,
            _ => return Err(Error::new("El SGD pidió una acción que este programa no conoce.")),
        };
        let missing = || Error::new("Al enlace del SGD le faltan datos. Vuelve a ingresar al sistema.");
        let base = if is_check { None } else { Some(base.filter(|b| !b.is_empty()).ok_or_else(missing)?) };
        let socket = socket.filter(|s| !s.is_empty()).ok_or_else(missing)?;
        for (url, scheme) in base.iter().map(|b| (b, "https://")).chain([(&socket, "wss://")]) {
            #[cfg(feature = "pruebas")]
            if host(url, &scheme.replace("s://", "://")).is_some_and(|h| SIMULATED.contains(&h)) {
                continue;
            }
            let host = host(url, scheme).ok_or_else(|| Error::new("El SGD debe usar una conexión segura."))?;
            if !trusted.iter().any(|t| is_trusted(host, t)) {
                return Err(Error::new(format!("«{host}» no es un servidor del SGD conocido.")));
            }
        }
        Ok(Self { base: base.unwrap_or_default(), socket, root: root.unwrap_or_default() })
    }

    /// Dirección a la que se añaden las de los documentos.
    pub fn base(&self) -> &str {
        &self.base
    }

    /// Dirección del socket para el programa.
    pub(crate) fn socket(&self) -> String {
        format!("{}{CLIENT}", self.socket)
    }

    /// Distingue un ingreso al SGD de otro sin revelar su dirección. Dos cuentas abiertas a la vez dan números
    /// distintos; la misma página, recargada, da el mismo.
    pub fn id(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        self.socket.hash(&mut hasher);
        hasher.finish()
    }

    /// Carpeta principal que tiene guardada el SGD, si el usuario eligió una.
    pub fn root(&self) -> &str {
        &self.root
    }

    #[cfg(test)]
    pub(crate) fn unchecked(base: &str, socket: &str) -> Self {
        Self { base: base.into(), socket: socket.into(), root: String::new() }
    }
}

fn is_trusted(host: &str, trusted: &str) -> bool {
    if !trusted.starts_with('.') {
        return host.eq_ignore_ascii_case(trusted);
    }
    let split = host.len().checked_sub(trusted.len()).filter(|&at| at > 0);
    split.and_then(|at| host.get(at..)).is_some_and(|end| end.eq_ignore_ascii_case(trusted))
}

/// Servidor de una dirección, sin puerto. Nada si no usa `scheme` o esconde el servidor tras un usuario.
fn host<'a>(url: &'a str, scheme: &str) -> Option<&'a str> {
    let head = url.get(..scheme.len())?;
    let rest = url.get(scheme.len()..).filter(|_| head.eq_ignore_ascii_case(scheme))?;
    let server = rest.split(['/', '?', '#', '\\']).next()?;
    let host = server.split(':').next()?;
    (!host.is_empty() && !server.contains('@')).then_some(host)
}

/// Deshace los `%XX`. Lo que no sea un código válido se deja como está.
fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&byte) = bytes.get(i) {
        let code = (byte == b'%').then(|| text.get(i + 1..i + 3)).flatten();
        match code.and_then(|c| u8::from_str_radix(c, 16).ok()) {
            Some(value) => {
                out.push(value);
                i += 3;
            }
            None => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const TRUSTED: &[&str] = &["sgd.example.pe"];

    #[test]
    fn reads_a_link() {
        let link = "Tramitedoc:?accion=TraDoc?urlBase=https://sgd.example.pe:8181/sgd/?rutaPri=C:%7Cdocs?ws=wss://sgd.example.pe:8181/ws/chat/12/";
        let launch = Launch::parse(link, TRUSTED).expect("es válido");
        assert_eq!(launch.base(), "https://sgd.example.pe:8181/sgd/");
        assert_eq!(launch.socket(), "wss://sgd.example.pe:8181/ws/chat/12/APPCLIENT");
        assert_eq!(launch.root(), "C:|docs");
        assert!(!format!("{launch:?}").contains("chat/12"), "la sesión no se registra");
        let encoded =
            "tramitedoc://accion=TraDoc&urlBase=https%3A%2F%2Fsgd.example.pe%2F&ws=wss%3A%2F%2Fsgd.example.pe%2Fa";
        assert!(Launch::parse(encoded, TRUSTED).is_ok());
        let other = Launch::parse(&link.replace("chat/12", "chat/13"), TRUSTED).expect("es válido");
        assert_ne!(launch.id(), other.id(), "otra cuenta");
        assert_eq!(Launch::parse(link, TRUSTED).map(|l| l.id()), Ok(launch.id()), "la misma página");
        let check = |server: &str| format!("Tramitedoc:?accion=VerifConf?browser=chrome?ws=wss://{server}/ws/");
        assert!(Launch::parse(&check("sgd.example.pe"), TRUSTED).is_ok());
        assert!(Launch::parse(&check("otro.pe"), TRUSTED).is_err());
    }

    #[test]
    fn knows_the_sites_of_the_region() {
        let servers = SITES.map(|s| s.server);
        for site in SITES {
            assert_eq!(host(site.home, "https://"), Some(site.server));
            let link = format!(
                "Tramitedoc:?accion=TraDoc?urlBase=https://{0}:8181/sgd/?rutaPri=?ws=wss://{0}:8181/sgdwsserver/chat/1/",
                site.server
            );
            assert!(Launch::parse(&link, &servers).is_ok(), "{}", site.server);
        }
    }

    #[test]
    fn rejects_other_servers() {
        let link = |base: &str, ws: &str| format!("tramitedoc:accion=TraDoc?urlBase={base}?ws={ws}");
        let good = ("https://sgd.example.pe/", "wss://sgd.example.pe/a");
        assert!(Launch::parse(&link(good.0, good.1), TRUSTED).is_ok());
        for bad in [
            "https://otro.pe/",
            "http://sgd.example.pe/",
            "https://sgd.example.pe@otro.pe/",
            "https://otro.pe\\.sgd.example.pe/",
            "",
        ] {
            assert!(Launch::parse(&link(bad, good.1), TRUSTED).is_err(), "{bad}");
        }
        for bad in ["wss://otro.pe/a", "ws://sgd.example.pe/a", "wss://sgd.example.pe.otro.pe/a"] {
            assert!(Launch::parse(&link(good.0, bad), TRUSTED).is_err(), "{bad}");
        }
        assert!(Launch::parse("http://sgd.example.pe", TRUSTED).is_err());
    }

    #[test]
    fn trusts_a_whole_domain() {
        for (host, expected) in [
            ("sgdgeresa.regionlalibertad.gob.pe", true),
            ("SGD.INS.GOB.PE", true),
            (".gob.pe", false),
            ("gob.pe", false),
            ("sgdgob.pe", false),
            ("sgd.gob.pe.otro.com", false),
        ] {
            assert_eq!(is_trusted(host, GOVERNMENT), expected, "{host}");
        }
    }
}
