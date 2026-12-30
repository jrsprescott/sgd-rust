//! Lectura y edición de `CONFIG_FIRMA_PERU.xml`, `CONFIG_IDIOMA.xml` y los textos de `idiomas`.
//!
//! El formato es el del programa en Java, que puede seguir usando los mismos archivos.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use crate::{places, write_file};

/// Desde este número las firmas las crea la entidad y se pueden cambiar o eliminar.
pub const FIRST_CUSTOM_ID: u32 = 101;

/// Firma titular, la única que puede cambiar de logo al firmar.
pub const HOLDER_ID: &str = "001";

/// Logo con que sale la firma titular. Los personales son los de ReFirma y van dentro del programa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Emblem {
    /// El de la configuración.
    Entity,
    CoatOfArms,
    Check,
}

impl Emblem {
    pub const ALL: [Self; 3] = [Self::Entity, Self::CoatOfArms, Self::Check];

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Entity => "Gobierno Regional",
            Self::CoatOfArms => "Escudo del Perú",
            Self::Check => "Visto",
        }
    }

    /// Nombre reservado, que no puede ser el de un archivo.
    fn image(self) -> Option<&'static str> {
        match self {
            Self::Entity => None,
            Self::CoatOfArms => Some("<escudo>"),
            Self::Check => Some("<visto>"),
        }
    }

    /// Imagen incluida en el programa que corresponde al logo de una firma.
    #[must_use]
    pub fn built_in(image: &str) -> Option<&'static [u8]> {
        match image {
            "<escudo>" => Some(include_bytes!("../recursos/iconos/escudo.png")),
            "<visto>" => Some(include_bytes!("../recursos/iconos/visto.png")),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Standard,
    Approval,
    Numbered,
    Reception,
}

impl Kind {
    pub const ALL: [Self; 4] = [Self::Standard, Self::Approval, Self::Numbered, Self::Reception];

    /// Como se escribe en la configuración.
    pub fn code(self) -> &'static str {
        match self {
            Self::Standard => "ESTANDAR",
            Self::Approval => "VISTO",
            Self::Numbered => "NUMERADA",
            Self::Reception => "RECEPCION",
        }
    }

    fn parse(text: &str) -> Self {
        Self::ALL.into_iter().find(|k| k.code() == text).unwrap_or(Self::Standard)
    }
}

/// Un tipo de firma configurado.
#[derive(Debug, Clone, PartialEq)]
pub struct Style {
    pub id: String,
    pub kind: Kind,
    pub name: String,
    /// Clave del motivo en los textos de cada idioma.
    pub reason_key: String,
    pub image: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub text_size: f64,
    /// Letras por línea.
    pub columns: usize,
    pub date_format: String,
    pub suffix: String,
    pub visible: bool,
}

impl Style {
    /// Nombre para mostrar: `FIRMA_POR_ENCARGO` es «Firma por encargo».
    ///
    /// Uno que ya tiene minúsculas se deja como lo escribió el usuario.
    pub fn title(&self) -> String {
        if self.name.chars().any(char::is_lowercase) {
            return self.name.replace('_', " ");
        }
        let text = self.name.replace('_', " ").to_lowercase();
        let mut chars = text.chars();
        let text: String = chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default();
        text.replace("recepcion", "recepción").replace("notificacion", "notificación")
    }

    /// La misma firma titular con otro logo. Las demás firmas no cambian.
    #[must_use]
    pub fn with_emblem(mut self, emblem: Emblem) -> Self {
        if let Some(name) = emblem.image().filter(|_| self.id == HOLDER_ID) {
            self.image = name.into();
        }
        self
    }

    pub fn is_custom(&self) -> bool {
        self.id.parse::<u32>().is_ok_and(|n| n >= FIRST_CUSTOM_ID)
    }

    /// Valores de partida de una firma nueva, los mismos que propone el programa en Java.
    pub fn template(kind: Kind, id: u32) -> Self {
        let (x, y, width, height, columns) = match kind {
            Kind::Standard => (415.0, 12.0, 158.0, 35.0, 39),
            Kind::Approval => (5.0, 716.0, 85.0, 75.0, 34),
            Kind::Numbered => (85.0, 12.0, 483.0, 128.0, 36),
            Kind::Reception => (4.0, 4.0, 182.0, 70.0, 35),
        };
        Self {
            id: id.to_string(),
            kind,
            name: String::new(),
            reason_key: String::new(),
            image: String::new(),
            x,
            y,
            width,
            height,
            text_size: 5.0,
            columns,
            date_format: "dd-MM-yyyy HH:mm:ss -05:00".into(),
            suffix: "[F]".into(),
            visible: true,
        }
    }
}

/// Servicio de sellos de tiempo.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Tsa {
    pub id: String,
    pub url: String,
    pub user: String,
    pub password: String,
    pub algorithm: String,
}

impl std::fmt::Debug for Tsa {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Sin usuario ni contraseña.
        f.debug_struct("Tsa").field("url", &self.url).finish_non_exhaustive()
    }
}

/// Textos de un idioma.
#[derive(Debug, Clone, Default)]
pub struct Texts(BTreeMap<String, String>);

impl Texts {
    fn parse(text: &str) -> Self {
        // Los espacios finales cuentan: separan las palabras de la fecha.
        Self(text.lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k.trim().into(), v.into())).collect())
    }

    pub fn get(&self, key: &str) -> &str {
        self.0.get(key).map_or("", String::as_str)
    }
}

#[derive(Debug, Clone)]
pub struct Language {
    id: String,
    pub name: String,
    file: String,
    path: String,
    pub active: bool,
}

#[derive(Debug, Clone)]
pub struct Config {
    /// Carpeta `FirmaPe`.
    pub root: PathBuf,
    pub styles: Vec<Style>,
    pub languages: Vec<Language>,
    pub tsa: Vec<Tsa>,
    pub tsl_url: String,
    pub texts: Texts,
    install_path: String,
    tsa_active: String,
}

fn read_text(path: &Path) -> Result<String, String> {
    let data = fs::read(path).map_err(|e| format!("No se pudo leer «{}»: {e}", path.display()))?;
    let data = data.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&data);
    // Un archivo editado con un programa antiguo puede no ser UTF-8.
    Ok(std::str::from_utf8(data).map_or_else(|_| data.iter().map(|&b| char::from(b)).collect(), str::to_owned))
}

/// Copia los archivos que falten en el destino.
fn copy_missing(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_missing(&entry.path(), &target)?;
        } else if !target.exists() {
            fs::write(&target, fs::read(entry.path())?)?;
        }
    }
    Ok(())
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn child<'a>(node: roxmltree::Node<'a, '_>, tag: &str) -> &'a str {
    node.children().find(|n| n.has_tag_name(tag)).and_then(|n| n.text()).unwrap_or("").trim()
}

impl Config {
    /// La carpeta `FirmaPe` original, que viene con el programa.
    pub fn shipped_root() -> PathBuf {
        places::resources().join("FirmaPe")
    }

    /// Carpeta `FirmaPe` con la configuración.
    ///
    /// Es la que acompaña al ejecutable si se puede escribir en ella (versión portable). Instalado en Archivos de
    /// programa no se puede, así que cada usuario trabaja con su copia.
    pub fn default_root() -> PathBuf {
        let shipped = Self::shipped_root();
        let probe = shipped.join(format!(".prueba-{}", std::process::id()));
        // En una Mac, cambiar algo dentro del programa invalidaría su firma.
        if !cfg!(target_os = "macos") && fs::write(&probe, b"").is_ok() {
            // Si no se pudiera borrar, es un archivo vacío que no estorba.
            let _ = fs::remove_file(&probe);
            return shipped;
        }
        let Some(own) = places::own().map(|p| p.join("FirmaPe")) else { return shipped };
        // Lo que ya exista es del usuario y no se toca.
        if copy_missing(&shipped, &own).is_ok() { own } else { shipped }
    }

    /// # Errors
    ///
    /// Si falta un archivo de configuración o está dañado.
    pub fn load(root: &Path) -> Result<Self, String> {
        let file = root.join("CONFIG_FIRMA_PERU.xml");
        let bad = |e: &dyn std::fmt::Display| format!("La configuración «{}» está dañada: {e}", file.display());
        let text = read_text(&file)?;
        let xml = roxmltree::Document::parse(&text).map_err(|e| bad(&e))?;
        let mut styles = Vec::new();
        for node in xml.descendants().filter(|n| n.has_tag_name("FIRMA")) {
            let id = child(node, "id").to_owned();
            let number = |tag: &str| {
                let value: Result<f64, _> = child(node, tag).parse();
                value.ok().filter(|v| v.is_finite()).ok_or_else(|| bad(&format!("{tag} de la firma {id}")))
            };
            styles.push(Style {
                kind: Kind::parse(child(node, "tipo_firma")),
                name: child(node, "name").into(),
                reason_key: child(node, "motivo").into(),
                image: child(node, "imagen").into(),
                x: number("pos_firma_x")?,
                y: number("pos_firma_y")?,
                width: number("ancho_firma")?.clamp(1.0, 5000.0),
                height: number("alto_firma")?.clamp(1.0, 5000.0),
                text_size: number("tamano_texto")?.clamp(1.0, 200.0),
                columns: number("numero_letras")?.clamp(2.0, 1000.0) as usize,
                date_format: child(node, "formato_fecha").into(),
                suffix: child(node, "sufijo_doc_firmado").into(),
                visible: child(node, "firma_visible") != "false",
                id: id.clone(),
            });
        }
        styles.sort_by_key(|s| s.id.parse::<u32>().unwrap_or(u32::MAX));
        let first = |tag: &str| {
            let node = xml.descendants().find(|n| n.has_tag_name(tag));
            node.and_then(|n| n.text()).unwrap_or("").trim().to_owned()
        };
        let tsa = xml.descendants().filter(|n| n.has_tag_name("TSA")).map(|n| Tsa {
            id: n.attribute("id").unwrap_or("1").into(),
            url: child(n, "URL_TSA").into(),
            user: child(n, "USER").into(),
            password: child(n, "PASSWORD").into(),
            algorithm: child(n, "ALGORITMO").into(),
        });
        let mut config = Self {
            root: root.to_owned(),
            styles,
            languages: Vec::new(),
            tsa: tsa.collect(),
            tsl_url: first("URL_TSL"),
            texts: Texts::default(),
            install_path: first("RUTA_INSTALACION"),
            tsa_active: first("TSA_ACTIVO"),
        };
        config.load_languages()?;
        Ok(config)
    }

    fn load_languages(&mut self) -> Result<(), String> {
        let file = self.root.join("CONFIG_IDIOMA.xml");
        let text = read_text(&file)?;
        let xml = roxmltree::Document::parse(&text)
            .map_err(|e| format!("La configuración «{}» está dañada: {e}", file.display()))?;
        let list = xml.descendants().filter(|n| n.has_tag_name("IDIOMA")).map(|n| Language {
            id: n.attribute("id").unwrap_or("").into(),
            name: child(n, "nombre").into(),
            file: child(n, "nombre_plantilla").into(),
            path: child(n, "ruta_plantilla").into(),
            active: child(n, "estado") == "Activo",
        });
        self.languages = list.collect();
        let active = self.languages.iter().find(|l| l.active).map_or("ESPANOL.txt", |l| l.file.as_str());
        self.texts = Texts::parse(&read_text(&self.texts_folder().join(active))?);
        Ok(())
    }

    fn texts_folder(&self) -> PathBuf {
        self.root.join("idiomas")
    }

    pub fn image_path(&self, style: &Style) -> PathBuf {
        self.root.join("images").join(&style.image)
    }

    /// Motivo de una firma en el idioma activo.
    pub fn reason(&self, style: &Style) -> String {
        self.texts.get(&style.reason_key).trim().to_owned()
    }

    pub fn next_id(&self) -> u32 {
        let last = self.styles.iter().filter_map(|s| s.id.parse::<u32>().ok()).max().unwrap_or(0);
        FIRST_CUSTOM_ID.max(last + 1)
    }

    /// Cambia el idioma de los textos de la firma.
    ///
    /// # Errors
    ///
    /// Si no se puede guardar.
    pub fn set_language(&mut self, name: &str) -> Result<(), String> {
        let mut out = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"no\"?><CONFIG_IDIOMA>\r\n  <IDIOMAS>\r\n",
        );
        for l in &self.languages {
            let state = if l.name == name { "Activo" } else { "Inactivo" };
            let id = escape(&l.id);
            let _ = write!(
                out,
                "    <IDIOMA id=\"{id}\">\r\n      <id>{id}</id>\r\n      <nombre>{}</nombre>\r\n      \
                 <nombre_plantilla>{}</nombre_plantilla>\r\n      <ruta_plantilla>{}</ruta_plantilla>\r\n      \
                 <estado>{state}</estado>\r\n    </IDIOMA>\r\n",
                escape(&l.name),
                escape(&l.file),
                escape(&l.path)
            );
        }
        out.push_str("  </IDIOMAS>\r\n</CONFIG_IDIOMA>\r\n");
        write_file(&self.root.join("CONFIG_IDIOMA.xml"), out.as_bytes())?;
        self.load_languages()
    }

    /// Crea o cambia una firma propia. `image` es el logo nuevo, si se eligió uno.
    ///
    /// # Errors
    ///
    /// Si algún dato no es válido o no se puede guardar.
    pub fn save_style(&mut self, mut style: Style, reason: &str, image: Option<&Path>) -> Result<(), String> {
        if !style.is_custom() {
            return Err("No es posible actualizar esta firma: viene con el programa.".into());
        }
        style.name = style.name.trim().to_uppercase().replace(char::is_whitespace, "_");
        let is_safe = |c: char| c.is_alphanumeric() || c == '_';
        if style.name.chars().count() < 3 || !style.name.chars().all(is_safe) {
            return Err("El nombre debe tener al menos 3 letras, sin signos.".into());
        }
        if self.styles.iter().any(|s| s.name == style.name && s.id != style.id) {
            return Err("Ya hay otra firma con ese nombre.".into());
        }
        let reason = reason.trim();
        if reason.chars().count() < 3 || reason.contains(['\r', '\n']) {
            return Err("El motivo debe tener al menos 3 letras, en una sola línea.".into());
        }
        if let Some(path) = image {
            let is_png = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("png"));
            let data = fs::read(path).map_err(|e| format!("No se pudo leer la imagen: {e}"))?;
            crate::stamp::Logo::decode(&data)?;
            style.image = format!("{}.{}", style.id, if is_png { "png" } else { "jpg" });
            write_file(&self.image_path(&style), &data)?;
        }
        if style.image.is_empty() {
            return Err("Hace falta una imagen para el logo de la firma.".into());
        }
        style.reason_key = format!("MOTIVO_{}", style.name);
        // Con el idioma primero: una firma guardada siempre tiene su motivo.
        self.set_text(&style.reason_key, reason)?;
        match self.styles.iter_mut().find(|s| s.id == style.id) {
            Some(old) => *old = style,
            None => self.styles.push(style),
        }
        self.save()
    }

    /// # Errors
    ///
    /// Si la firma viene con el programa o no se puede guardar.
    pub fn remove_style(&mut self, id: &str) -> Result<(), String> {
        if !self.styles.iter().any(|s| s.id == id && s.is_custom()) {
            return Err("No es posible eliminar esta firma: viene con el programa.".into());
        }
        self.styles.retain(|s| s.id != id);
        self.save()
    }

    /// Cambia un texto en todos los idiomas, como hace el programa en Java.
    fn set_text(&mut self, key: &str, value: &str) -> Result<(), String> {
        for l in &self.languages {
            let path = self.texts_folder().join(&l.file);
            let old = read_text(&path)?;
            let is_key = |line: &str| line.split_once('=').is_some_and(|(k, _)| k.trim() == key);
            let mut lines: Vec<String> = old.lines().filter(|l| !l.is_empty()).map(str::to_owned).collect();
            let new = format!("{key}={value}");
            match lines.iter_mut().find(|l| is_key(l)) {
                Some(line) => *line = new,
                None => lines.push(new),
            }
            write_file(&path, (lines.join("\r\n") + "\r\n").as_bytes())?;
        }
        self.load_languages()
    }

    fn save(&self) -> Result<(), String> {
        let mut out = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"no\"?><CONFIG_FIRMA_PERU>\r\n  <FIRMAS>\r\n",
        );
        for s in &self.styles {
            let fields = [
                ("id", s.id.clone()),
                ("tipo_firma", s.kind.code().into()),
                ("name", s.name.clone()),
                ("motivo", s.reason_key.clone()),
                ("imagen", s.image.clone()),
                ("pos_firma_x", s.x.to_string()),
                ("pos_firma_y", s.y.to_string()),
                ("ancho_firma", s.width.to_string()),
                ("alto_firma", s.height.to_string()),
                // El programa en Java solo admite enteros aquí.
                ("tamano_texto", (s.text_size.round() as i64).to_string()),
                ("numero_letras", s.columns.to_string()),
                ("formato_fecha", s.date_format.clone()),
                ("sufijo_doc_firmado", s.suffix.clone()),
                ("firma_visible", s.visible.to_string()),
            ];
            let _ = write!(out, "    <FIRMA id=\"{}\">\r\n", escape(&s.id));
            for (tag, value) in fields {
                let _ = write!(out, "      <{tag}>{}</{tag}>\r\n", escape(&value));
            }
            out.push_str("    </FIRMA>\r\n");
        }
        let _ = write!(
            out,
            "  </FIRMAS>\r\n  <INSTALACION>\r\n    <RUTA_INSTALACION>{}</RUTA_INSTALACION>\r\n  </INSTALACION>\r\n  \
             <SERVICIOS_TSA>\r\n",
            escape(&self.install_path)
        );
        for t in &self.tsa {
            let _ = write!(
                out,
                "    <TSA id=\"{0}\">\r\n      <ID>{0}</ID>\r\n      <URL_TSA>{1}</URL_TSA>\r\n      \
                 <USER>{2}</USER>\r\n      <PASSWORD>{3}</PASSWORD>\r\n      <ALGORITMO>{4}</ALGORITMO>\r\n    </TSA>\r\n",
                escape(&t.id),
                escape(&t.url),
                escape(&t.user),
                escape(&t.password),
                escape(&t.algorithm)
            );
        }
        let _ = write!(
            out,
            "  </SERVICIOS_TSA>\r\n  <TSA_ACTIVO>{}</TSA_ACTIVO>\r\n  <URL_TSL>{}</URL_TSL>\r\n</CONFIG_FIRMA_PERU>\r\n",
            escape(&self.tsa_active),
            escape(&self.tsl_url)
        );
        write_file(&self.root.join("CONFIG_FIRMA_PERU.xml"), out.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_look_alike() {
        for (name, title) in [
            ("FEDATEO", "Fedateo"),
            ("FIRMA_POR_ENCARGO", "Firma por encargo"),
            ("FIRMA_RECEPCION", "Firma recepción"),
            ("Firma de la DIRESA", "Firma de la DIRESA"),
        ] {
            let style = Style { name: name.into(), ..Style::template(Kind::Standard, 101) };
            assert_eq!(style.title(), title);
        }
    }

    #[test]
    fn edits_keep_everything_else() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("recursos/FirmaPe");
        let root = std::env::temp_dir().join(format!("firma-config-{}", std::process::id()));
        for folder in ["images", "idiomas"] {
            fs::create_dir_all(root.join(folder)).expect("se crea");
        }
        for entry in ["CONFIG_FIRMA_PERU.xml", "CONFIG_IDIOMA.xml"] {
            fs::copy(source.join(entry), root.join(entry)).expect("se copia");
        }
        for entry in fs::read_dir(source.join("idiomas")).expect("hay idiomas").flatten() {
            fs::copy(entry.path(), root.join("idiomas").join(entry.file_name())).expect("se copia");
        }
        let mut config = Config::load(&root).expect("se lee");
        assert_eq!(config.styles.len(), 7);
        assert_eq!(config.reason(&config.styles[0]), "Soy el autor del documento");
        assert_eq!(config.texts.get("TEXTO_2"), "de ", "conserva el espacio final");
        let before = config.styles.clone();
        let mut new = Style::template(Kind::Approval, config.next_id());
        new.name = "visto legal".into();
        assert!(config.save_style(new.clone(), "Revisado & conforme", None).is_err(), "falta el logo");
        config.save_style(new, "Revisado & conforme", Some(&source.join("images/3.png"))).expect("se guarda");
        config.set_language("INGLES").expect("cambia");
        let read = Config::load(&root).expect("se vuelve a leer");
        assert_eq!(read.styles[..7], before[..]);
        let added = &read.styles[7];
        assert_eq!((added.id.as_str(), added.name.as_str(), added.image.as_str()), ("102", "VISTO_LEGAL", "102.png"));
        assert_eq!(read.reason(added), "Revisado & conforme");
        assert_eq!(read.reason(&read.styles[0]), "I am the author of the document");
        assert!(read.tsl_url.ends_with("tsl-pe.xml") && !read.install_path.is_empty());
        config.remove_style("102").expect("se elimina");
        assert!(config.remove_style("001").is_err());
        fs::remove_dir_all(&root).expect("se limpia");
    }
}
