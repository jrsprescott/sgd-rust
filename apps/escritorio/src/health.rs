//! Lo que tiene que estar bien para poder firmar, y cómo se restablece sin llamar a soporte.

use std::path::{Path, PathBuf};
use std::{env, fs};

#[cfg(not(portatil))]
use motor::binding::{self, Binding};
use motor::clock::Moment;
use motor::config::Config;
use motor::places;
use motor::verify::TrustList;

#[cfg(windows)]
use crate::instances;
#[cfg(windows)]
use crate::link;
use crate::theme::Tone;

/// Cada cosa que se vigila.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// La lista de confianza de este programa.
    List,
    /// La del FirmaONPE original, si se ha usado en este equipo.
    OnpeList,
    /// Con qué controlador enlazó Windows el certificado del token.
    #[cfg(not(portatil))]
    Token,
    #[cfg(windows)]
    Link,
    #[cfg(windows)]
    Sessions,
}

impl Part {
    pub fn title(self) -> &'static str {
        match self {
            Self::List => "Lista de confianza (TSL)",
            Self::OnpeList => "TSL de FirmaONPE",
            #[cfg(not(portatil))]
            Self::Token => "Token o DNI electrónico",
            #[cfg(windows)]
            Self::Link => "Enlace con la web del SGD",
            #[cfg(windows)]
            Self::Sessions => "TramiteDoc",
        }
    }
}

/// Cómo está una de ellas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub part: Part,
    pub tone: Tone,
    pub detail: String,
    /// Si [`repair`] puede hacer algo.
    pub is_repairable: bool,
}

impl Item {
    fn good(part: Part, detail: impl Into<String>) -> Self {
        Self { part, tone: Tone::Good, detail: detail.into(), is_repairable: false }
    }

    fn broken(part: Part, tone: Tone, detail: impl Into<String>) -> Self {
        Self { part, tone, detail: detail.into(), is_repairable: true }
    }
}

/// Lo peor de una revisión, que decide el color general.
pub fn worst(items: &[Item]) -> Tone {
    let has = |tone| items.iter().any(|i| i.tone == tone);
    if has(Tone::Bad) {
        Tone::Bad
    } else if has(Tone::Warning) {
        Tone::Warning
    } else {
        Tone::Good
    }
}

/// Dónde guarda su lista el FirmaONPE original. Nada si no se ha usado en este equipo.
fn onpe_list() -> Option<PathBuf> {
    let home = PathBuf::from(env::var_os("USERPROFILE")?).join(".FirmaONPE");
    home.is_dir().then(|| home.join("cache").join("iofe.indecopi.gob.pe_TSL_tsl-pe.xml"))
}

fn list_item(part: Part, list: Option<TrustList>) -> Item {
    let Some(list) = list.filter(|l| !l.is_empty()) else {
        return Item::broken(part, Tone::Bad, "Falta la lista o está dañada.");
    };
    let until = list.until().unwrap_or_else(|| "sin fecha".into());
    if list.is_expired() {
        return Item::broken(part, Tone::Warning, format!("La lista venció el {until}."));
    }
    Item::good(part, format!("Vigente hasta el {until}, con {} certificados.", list.len()))
}

/// Si depende solo de archivos.
#[cfg(windows)]
pub fn is_file(part: Part) -> bool {
    matches!(part, Part::List | Part::OnpeList)
}

/// Archivos que, si cambian, obligan a volver a revisarlos.
#[cfg(windows)]
pub fn files() -> Vec<PathBuf> {
    let root = Config::default_root();
    let mut files = vec![root.join("cache").join("tsl.xml")];
    files.extend(onpe_list());
    files
}

/// Revisa las listas.
pub fn check_files() -> Vec<Item> {
    let root = Config::default_root();
    let mut items = vec![list_item(Part::List, TrustList::read(&root.join("cache").join("tsl.xml")))];
    if let Some(file) = onpe_list() {
        items.push(list_item(Part::OnpeList, TrustList::read(&file)));
    }
    items
}

/// Revisa el enlace y los TramiteDoc abiertos.
#[cfg(windows)]
pub fn check_programs() -> Vec<Item> {
    let items = [token_item(), Some(link_item()), Some(sessions_item())];
    items.into_iter().flatten().collect()
}

#[cfg(not(windows))]
pub fn check_programs() -> Vec<Item> {
    Vec::new()
}

/// Revisa todo.
pub fn check() -> Vec<Item> {
    let mut items = check_files();
    items.extend(check_programs());
    items
}

#[cfg(all(windows, portatil))]
fn token_item() -> Option<Item> {
    None
}

/// Nada si este usuario no firma con token.
#[cfg(not(portatil))]
fn token_item() -> Option<Item> {
    const WRONG: &str = "Windows enlazó el certificado con un controlador que FirmaONPE no admite.";
    Some(match binding::check()? {
        Binding::Good => Item::good(Part::Token, "Certificado bien enlazado."),
        Binding::Waiting => Item::good(Part::Token, "Se revisará al conectar el token."),
        Binding::Wrong => Item::broken(Part::Token, Tone::Warning, WRONG),
    })
}

#[cfg(windows)]
fn link_item() -> Item {
    if link::is_own() {
        return Item::good(Part::Link, "Lo atiende este programa.");
    }
    let is_repairable = link::is_installed();
    let target = link::target().filter(|t| t.is_file());
    match target {
        // En una copia portátil es lo normal: el equipo sigue usando su TramiteDoc.
        Some(other) if !is_repairable => Item::good(Part::Link, format!("Lo atiende «{}».", other.display())),
        Some(other) => {
            Item::broken(Part::Link, Tone::Warning, format!("Lo tomó otro programa: «{}».", other.display()))
        }
        None => Item {
            is_repairable,
            ..Item::broken(Part::Link, Tone::Bad, "Ningún programa atiende a la web: TramiteDoc no se abrirá.")
        },
    }
}

/// De reparar los TramiteDoc se encarga [`crate::patrol`], que sabe cuánto lleva mal cada uno.
#[cfg(windows)]
fn sessions_item() -> Item {
    let (own, original) = (instances::current(), instances::original());
    let connected = if original.is_empty() { None } else { instances::connected() };
    let own: Vec<_> = own.iter().filter(|p| !p.is_closing()).collect();
    let count = own.len() + original.len();
    let offline = own.iter().filter(|p| !p.is_online()).count()
        + original.iter().filter(|p| connected.as_ref().is_some_and(|c| !c.contains(&p.pid()))).count();
    let is_failing = own.iter().any(|p| p.is_failing());
    let warning = |detail| Item { is_repairable: false, ..Item::broken(Part::Sessions, Tone::Warning, detail) };
    match (count, offline) {
        (0, _) => Item::good(Part::Sessions, "Listo: se activa solo al entrar al SGD."),
        (_, 0) if is_failing => warning("Los documentos no cargan: se está restableciendo…".into()),
        (1, 0) => Item::good(Part::Sessions, "Conectado con el SGD."),
        (_, 0) => Item::good(Part::Sessions, format!("Conectado con el SGD en {count} sesiones.")),
        (1, _) => warning("Recuperando la conexión con el SGD…".into()),
        _ => warning(format!("{offline} de {count} sesiones sin conexión: se está recuperando…")),
    }
}

/// Empieza de nuevo todos los TramiteDoc, cada uno con su cuenta. De los originales se cierran los que perdieron la
/// conexión: los demás siguen trabajando.
#[cfg(windows)]
fn restart_sessions() {
    instances::current().iter().filter(|p| !p.is_closing()).for_each(instances::Process::ask_renew);
    if let Some(connected) = instances::connected() {
        instances::original().iter().filter(|p| !connected.contains(&p.pid())).for_each(instances::Process::kill);
    }
}

/// Descarga la lista vigente, aunque la guardada todavía sirva.
///
/// # Errors
///
/// Si no hay conexión.
#[cfg(windows)]
pub fn download_list() -> Result<(), String> {
    let root = Config::default_root();
    TrustList::update(&root, &Config::load(&root)?.tsl_url).map(drop)
}

/// Descarga la lista vigente; sin conexión, repone la mejor que haya en el equipo.
fn renew_list(root: &Path) -> Result<(), String> {
    let config = Config::load(root)?;
    let Err(offline) = TrustList::update(root, &config.tsl_url) else { return Ok(()) };
    let list = TrustList::restore(root, &Config::shipped_root())?;
    // La lista vencida que se repuso sigue sirviendo, pero hay que intentarlo otra vez.
    if list.is_expired() { Err(offline) } else { Ok(()) }
}

/// Le da a FirmaONPE la lista de este programa. Es el mismo archivo de INDECOPI que él descargaría.
fn renew_onpe_list(root: &Path) -> Result<(), String> {
    let Some(file) = onpe_list() else { return Ok(()) };
    let own = root.join("cache").join("tsl.xml");
    if TrustList::read(&own).is_none_or(|l| l.is_expired()) {
        renew_list(root)?;
    }
    let data = fs::read(&own).map_err(|e| format!("No se pudo leer «{}»: {e}", own.display()))?;
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder).map_err(|e| format!("No se pudo crear «{}»: {e}", folder.display()))?;
    }
    // Se conserva la que había, si había.
    let _ = fs::rename(&file, file.with_extension("anterior"));
    motor::write_file(&file, &data)
}

/// Restablece una de las cosas que se vigilan.
///
/// # Errors
///
/// Si no se pudo, con el motivo.
pub fn repair(part: Part) -> Result<(), String> {
    let root = Config::default_root();
    match part {
        Part::List => renew_list(&root),
        Part::OnpeList => renew_onpe_list(&root),
        #[cfg(not(portatil))]
        Part::Token => binding::repair(),
        #[cfg(windows)]
        Part::Link => link::claim(),
        #[cfg(windows)]
        Part::Sessions => {
            restart_sessions();
            Ok(())
        }
    }
}

/// Restablece todo, esté bien o mal: es lo que se pide cuando algo no funciona. Devuelve lo que no se pudo.
pub fn reset() -> Vec<String> {
    let parts: Vec<Part> = check().iter().map(|i| i.part).collect();
    restore(&parts)
}

/// Restablece solo esas partes. Devuelve lo que no se pudo.
pub fn restore(parts: &[Part]) -> Vec<String> {
    let mut failed = Vec::new();
    for item in check().into_iter().filter(|i| parts.contains(&i.part)) {
        // La lista propia se descarga siempre; lo demás, solo si hace falta.
        let is_needed = item.tone != Tone::Good && item.is_repairable;
        if (is_needed || item.part == Part::List)
            && let Err(e) = repair(item.part)
            // Sin Internet, una lista vigente sigue sirviendo.
            && item.tone != Tone::Good
        {
            failed.push(format!("{}: {e}", item.part.title()));
        }
    }
    #[cfg(windows)]
    if parts.contains(&Part::Sessions) {
        restart_sessions();
    }
    let names: Vec<&str> = parts.iter().map(|p| p.title()).collect();
    log(&format!("Restablecido a petición del usuario: {}.", names.join(", ")));
    failed.iter().for_each(|f| log(f));
    failed
}

/// Registro de lo que se ha reparado, para soporte.
pub fn log_file() -> Option<PathBuf> {
    Some(places::own()?.join("vigilante.log"))
}

/// Anota algo en el registro. No lleva datos de los documentos.
pub fn log(text: &str) {
    use std::io::Write as _;
    /// A partir de aquí se empieza otro y se guarda el anterior.
    const MAX: u64 = 200_000;
    let Some(file) = log_file() else { return };
    // Si no se puede escribir, el programa sigue: el registro solo ayuda.
    let _ = file.parent().map(fs::create_dir_all);
    if fs::metadata(&file).is_ok_and(|m| m.len() > MAX) {
        let _ = fs::rename(&file, file.with_extension("anterior.log"));
    }
    if let Ok(mut out) = fs::OpenOptions::new().create(true).append(true).open(&file) {
        let _ = writeln!(out, "{}  {text}", Moment::now().text());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHIPPED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/recursos/FirmaPe");

    fn folder(name: &str) -> PathBuf {
        let path = env::temp_dir().join(format!("sgd-salud-{name}-{}", std::process::id()));
        fs::create_dir_all(path.join("cache")).expect("se crea");
        path
    }

    #[test]
    fn restores_a_damaged_list() {
        let root = folder("lista");
        let file = root.join("cache").join("tsl.xml");
        fs::write(&file, "<html>Error 503</html>").expect("se escribe");
        assert_eq!(list_item(Part::List, TrustList::read(&file)).tone, Tone::Bad);
        let restored = TrustList::restore(&root, Path::new(SHIPPED));
        let item = list_item(Part::List, TrustList::read(&file));
        fs::remove_dir_all(&root).expect("se borra");
        assert!(restored.is_ok_and(|l| l.len() > 5 && l.until().is_some()));
        // Cuando la lista incluida venza será un aviso, nunca un error.
        assert_ne!(item.tone, Tone::Bad, "{item:?}");
    }

    #[test]
    fn warns_about_an_expired_list() {
        let root = folder("vencida");
        let file = root.join("cache").join("tsl.xml");
        let text = fs::read_to_string(Path::new(SHIPPED).join("cache/tsl.xml")).expect("viene con el programa");
        let start = text.find("NextUpdate>").expect("tiene vigencia");
        let old = format!("{}{}", &text[..start], text[start..].replacen("2027-", "2020-", 1));
        assert_ne!(old, text, "cambió la fecha de la lista incluida: actualiza esta prueba");
        fs::write(&file, old).expect("se escribe");
        let item = list_item(Part::List, TrustList::read(&file));
        // Restablecer elige la más reciente, no la primera que se pueda leer.
        let restored = TrustList::restore(&root, Path::new(SHIPPED)).map(|l| l.until());
        fs::remove_dir_all(&root).expect("se borra");
        assert_eq!(item.tone, Tone::Warning);
        assert_eq!(restored, Ok(Some("30/05/2027".into())));
    }

    #[test]
    fn the_worst_decides() {
        let good = Item::good(Part::List, "");
        let warning = Item::broken(Part::List, Tone::Warning, "");
        let bad = Item::broken(Part::List, Tone::Bad, "");
        assert_eq!(worst(&[]), Tone::Good);
        assert_eq!(worst(&[good.clone(), warning.clone()]), Tone::Warning);
        assert_eq!(worst(&[bad, good, warning]), Tone::Bad);
    }
}
