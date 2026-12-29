//! Diseño de la firma visible: dónde van el logo y cada línea. Las medidas son las del programa en Java, para que
//! los documentos se vean iguales.

use lopdf::{Dictionary, Document, Object, ObjectId, dictionary};

use crate::clock::Moment;
use crate::config::{Config, Emblem, Kind, Style, Texts};
use crate::objects::packed;

/// Imagen de la firma, en RGBA.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Logo(image::RgbaImage);

impl Logo {
    /// # Errors
    ///
    /// Si no es una imagen JPG o PNG, o es demasiado grande.
    pub fn decode(data: &[u8]) -> Result<Self, String> {
        const MAX_SIDE: u32 = 4000;
        let image = image::load_from_memory(data).map_err(|e| format!("No se pudo leer la imagen: {e}"))?;
        if image.width().max(image.height()) > MAX_SIDE {
            return Err(format!("La imagen no puede pasar de {MAX_SIDE} píxeles por lado."));
        }
        Ok(Self(image.into_rgba8()))
    }

    /// El configurado para una firma.
    ///
    /// # Errors
    ///
    /// Si falta el archivo o no es una imagen.
    pub fn of(config: &Config, style: &Style) -> Result<Self, String> {
        if let Some(data) = Emblem::built_in(&style.image) {
            return Self::decode(data);
        }
        let path = config.image_path(style);
        let data = std::fs::read(&path).map_err(|e| format!("Falta el logo «{}»: {e}", path.display()))?;
        Self::decode(&data)
    }

    pub fn image(&self) -> &image::RgbaImage {
        &self.0
    }

    /// Píxeles que debe medir para cada tipo de firma, según la configuración original.
    pub fn expected_size(kind: Kind) -> (u32, u32) {
        if kind == Kind::Reception { (282, 101) } else { (168, 84) }
    }

    fn embed(&self, pdf: &mut Document) -> ObjectId {
        let (w, h) = self.0.dimensions();
        let picture = |space: &str| {
            dictionary! {
                "Type" => "XObject",
                "Subtype" => "Image",
                "Width" => i64::from(w),
                "Height" => i64::from(h),
                "BitsPerComponent" => 8,
                "ColorSpace" => space,
            }
        };
        let mask = pdf.add_object(packed(picture("DeviceGray"), self.0.pixels().map(|p| p.0[3]).collect()));
        let mut color = picture("DeviceRGB");
        color.set("SMask", mask);
        pdf.add_object(packed(color, self.0.pixels().flat_map(|p| [p.0[0], p.0[1], p.0[2]]).collect()))
    }
}

/// Línea de texto, con su origen medido desde abajo a la izquierda.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub x: f64,
    pub y: f64,
    pub size: f64,
    pub bold: bool,
    pub text: String,
}

/// Una firma visible ya colocada, en puntos.
#[derive(Debug, Clone, PartialEq)]
pub struct Stamp {
    pub width: f64,
    pub height: f64,
    /// Logo: izquierda, abajo, ancho y alto.
    pub picture: Option<[f64; 4]>,
    /// Altura de la franja blanca inferior, de la firma numerada.
    pub band: f64,
    pub lines: Vec<Line>,
}

/// Lo que se escribe en la firma.
#[derive(Debug, Clone, Copy)]
pub struct Content<'a> {
    pub signer: &'a str,
    pub reason: &'a str,
    /// Número del documento, solo en la firma numerada.
    pub number: &'a str,
    /// Lugar y fecha del documento, si no son los del momento de firmar.
    pub dated: &'a str,
    pub texts: &'a Texts,
    pub when: Moment,
}

/// Reparte un texto en líneas de menos de `max` letras, sin partir palabras si se puede.
fn split(text: &str, max: usize) -> Vec<String> {
    let mut rest: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    if rest.len() > max {
        while rest.len() >= max {
            let head = &rest[..max - 1];
            // Una palabra más larga que la línea se corta.
            let (end, next) =
                head.iter().rposition(|&c| c == ' ').filter(|&i| i > 0).map_or((max - 1, max - 1), |i| (i, i + 1));
            out.push(rest[..end].iter().collect());
            rest.drain(..next);
        }
    }
    if !rest.is_empty() {
        out.push(rest.into_iter().collect());
    }
    out
}

/// Fecha de la firma numerada, como `Lima, 28 de Diciembre de 2026`, según el idioma.
fn long_date(texts: &Texts, when: Moment) -> String {
    let suffixes = texts.get("SUFIJO_ORDINAL_DIA");
    let suffix = suffixes.split(',').filter_map(|s| s.split_once('#')).find(|(n, _)| n.trim().parse() == Ok(when.day));
    let month = texts.get("MESES").split(',').nth(usize::from(when.month.max(1)) - 1).unwrap_or("");
    let mut out = texts.get("TEXTO_1").to_owned();
    for (part, after) in texts.get("FECHA_NUMERACION").split(',').zip(["TEXTO_2", "TEXTO_3", "TEXTO_4"]) {
        match part.trim() {
            "d" => out.push_str(&format!("{:02}{} ", when.day, suffix.map_or("", |s| s.1))),
            "m" => out.push_str(month),
            "a" => out.push_str(&when.year.to_string()),
            _ => {}
        }
        out.push_str(texts.get(after));
    }
    out
}

impl Stamp {
    pub fn new(style: &Style, logo: Option<&Logo>, content: &Content<'_>) -> Self {
        /// Margen del logo, en píxeles.
        const EDGE: f64 = 3.0;
        let (width, height) = (style.width, style.height);
        // Tamaño de cada píxel del logo, su origen y el de la primera línea.
        let (scale, picture, text) = match style.kind {
            // La altura se decide más abajo: el logo y el texto van centrados entre sí.
            Kind::Standard => (0.36, (0.0, 0.0), (64.0, 0.0)),
            Kind::Approval => (0.45, (EDGE * 0.45, height - 86.0 * 0.45), (2.0, height - 47.0)),
            Kind::Numbered => (0.36, (EDGE * 0.36 + 288.0, EDGE * 0.36 + 93.0), (360.0, height - 10.0)),
            Kind::Reception => (0.3, (EDGE * 0.3, height - 32.0), (2.0, height - 38.0)),
        };
        let picture = logo.map(|l| {
            let (w, h) = l.0.dimensions();
            let (w, h) = (f64::from(w) * scale, f64::from(h) * scale);
            let y = if style.kind == Kind::Standard { ((height - h) / 2.0).max(0.0) } else { picture.1 };
            [picture.0, y, w, h]
        });
        let texts = content.texts;
        let format =
            if style.date_format.is_empty() { texts.get("FORMATO_FECHA_FIRMA") } else { style.date_format.as_str() };
        let mut all = split(&format!("{} {}", texts.get("LABEL_FIRMADO_POR"), content.signer), style.columns);
        all.extend(split(&format!("{}: {}", texts.get("LABEL_MOTIVO"), content.reason), style.columns));
        all.push(format!("{}: {}", texts.get("LABEL_FECHA_FIRMA"), content.when.format(format)));
        let (size, leading) = (style.text_size, style.text_size * 1.1);
        let mut y = text.1;
        if style.kind == Kind::Standard {
            /// Alto de las mayúsculas de Helvetica, respecto al tamaño de letra.
            const CAPITAL: f64 = 0.72;
            let middle = picture.map_or(height / 2.0, |[_, y, _, h]| y + h / 2.0);
            let below = (all.len() - 1) as f64 * leading;
            // Con muchas líneas manda el borde de arriba, para que no se corte el nombre.
            y = (middle + (below - CAPITAL * size) / 2.0).min(height - CAPITAL * size);
        }
        let mut lines = Vec::new();
        for text_line in all {
            lines.push(Line { x: text.0, y, size, bold: false, text: text_line });
            y -= leading;
        }
        if style.kind == Kind::Numbered && !content.dated.is_empty() {
            // Las medidas de FirmaONPE.
            lines.push(Line { x: 1.0, y: 28.0, size: 12.0, bold: false, text: content.dated.into() });
            lines.push(Line { x: 1.0, y: 7.0, size: 13.0, bold: true, text: content.number.into() });
        } else if style.kind == Kind::Numbered && !content.number.is_empty() {
            y -= 65.0;
            lines.push(Line { x: 0.0, y, size: 12.0, bold: false, text: long_date(texts, content.when) });
            y -= leading * 3.0;
            lines.push(Line { x: 0.0, y, size: 15.0, bold: true, text: content.number.into() });
        }
        Self { width, height, picture, band: if style.kind == Kind::Numbered { 40.0 } else { 0.0 }, lines }
    }

    /// Lo añade al documento, girado para que se lea derecho en una página con `turns` cuartos de vuelta.
    pub fn embed(&self, pdf: &mut Document, logo: Option<ObjectId>, turns: i64) -> ObjectId {
        let mut ops = Vec::new();
        if self.band > 0.0 {
            ops.extend(format!("q 1 1 1 rg 0 0 {:.2} {:.2} re f Q\n", self.width, self.band).into_bytes());
        }
        let mut resources = dictionary! {};
        if let (Some([x, y, w, h]), Some(id)) = (self.picture, logo) {
            ops.extend(format!("q {w:.3} 0 0 {h:.3} {x:.3} {y:.3} cm /L Do Q\n").into_bytes());
            resources.set("XObject", dictionary! { "L" => id });
        }
        ops.extend(b"BT 0 0 0 rg\n");
        for line in &self.lines {
            let font = if line.bold { "FB" } else { "FN" };
            ops.extend(format!("/{font} {} Tf 1 0 0 1 {:.3} {:.3} Tm <", line.size, line.x, line.y).into_bytes());
            ops.extend(line.text.chars().flat_map(|c| format!("{:02X}", latin(c)).into_bytes()));
            ops.extend(b"> Tj\n");
        }
        ops.extend(b"ET");
        let font = |name: &str| {
            dictionary! {
                "Type" => "Font", "Subtype" => "Type1", "BaseFont" => name, "Encoding" => "WinAnsiEncoding",
            }
        };
        resources.set("Font", dictionary! { "FN" => font("Helvetica"), "FB" => font("Helvetica-Bold") });
        let matrix = [[1, 0, 0, 1], [0, 1, -1, 0], [-1, 0, 0, -1], [0, -1, 1, 0]][turns.rem_euclid(4) as usize];
        let mut matrix: Vec<Object> = matrix.iter().map(|&n| Object::Integer(n)).collect();
        matrix.extend([0.into(), 0.into()]);
        let dict: Dictionary = dictionary! {
            "Type" => "XObject",
            "Subtype" => "Form",
            "FormType" => 1,
            "BBox" => vec![0.into(), 0.into(), Object::Real(self.width), Object::Real(self.height)],
            "Matrix" => matrix,
            "Resources" => resources,
        };
        pdf.add_object(packed(dict, ops))
    }
}

/// Guarda el logo una vez, para que lo compartan las firmas de todas las páginas.
pub fn embed_logo(pdf: &mut Document, logo: &Logo) -> ObjectId {
    logo.embed(pdf)
}

/// Letra en la codificación de Windows para Europa occidental.
fn latin(c: char) -> u8 {
    match c {
        ' '..='~' | '\u{A0}'..='ÿ' => c as u8,
        '€' => 0x80,
        '‘' => 0x91,
        '’' => 0x92,
        '“' => 0x93,
        '”' => 0x94,
        '–' => 0x96,
        '—' => 0x97,
        'œ' => 0x9C,
        'Œ' => 0x8C,
        _ => b'?',
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_like_the_original() {
        let text = "Firmado digitalmente por PEREZ GARCIA Juan Carlos FAU 20131378972 hard";
        let lines = split(text, 37);
        assert_eq!(lines, ["Firmado digitalmente por PEREZ", "GARCIA Juan Carlos FAU 20131378972", "hard"]);
        assert_eq!(split("corto", 37), ["corto"]);
        assert_eq!(split(&"x".repeat(80), 37).iter().map(String::len).sum::<usize>(), 80);
        assert!(split("", 5).is_empty());
    }

    #[test]
    fn centres_the_text_on_the_logo() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("recursos/FirmaPe");
        let config = Config::load(&root).expect("se lee");
        let when = Moment { year: 2026, month: 12, day: 28, hour: 1, minute: 2, second: 3 };
        for style in config.styles.iter().filter(|s| s.kind == Kind::Standard) {
            let logo = Logo::of(&config, style).expect("se lee");
            for signer in ["PEREZ Ana", "PEREZ GARCIA Juan Carlos FAU 20131378972 hard, con un nombre muy largo"] {
                let content = Content { texts: &config.texts, signer, reason: "Doy fe", when, number: "", dated: "" };
                let stamp = Stamp::new(style, Some(&logo), &content);
                let [x, y, w, h] = stamp.picture.expect("tiene logo");
                let (first, last) = (&stamp.lines[0], &stamp.lines[stamp.lines.len() - 1]);
                let middle = (first.y + 0.72 * first.size + last.y) / 2.0;
                assert!((middle - (y + h / 2.0)).abs() < 0.01, "{}: {middle}", style.name);
                assert!(first.x >= x + w + 3.0, "{}: el logo toca el texto", style.name);
                assert!(last.y >= 0.0 && y >= 0.0 && y + h <= stamp.height, "{}", style.name);
            }
        }
    }

    #[test]
    fn keeps_the_reception_logo_off_the_text() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("recursos/FirmaPe");
        let config = Config::load(&root).expect("se lee");
        let when = Moment { year: 2026, month: 12, day: 28, hour: 1, minute: 2, second: 3 };
        for style in config.styles.iter().filter(|s| s.kind == Kind::Reception) {
            let logo = Logo::of(&config, style).expect("se lee");
            let content =
                Content { texts: &config.texts, signer: "PEREZ Ana", reason: "Doy fe", when, number: "", dated: "" };
            let stamp = Stamp::new(style, Some(&logo), &content);
            let [_, y, _, h] = stamp.picture.expect("tiene logo");
            assert!(y >= stamp.lines[0].y + 0.72 * style.text_size + 2.0, "{}: el logo toca el texto", style.name);
            assert!(y + h <= stamp.height, "{}: el logo se corta, {}", style.name, y + h);
        }
    }

    #[test]
    fn writes_the_long_date() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("recursos/FirmaPe");
        let config = Config::load(&root).expect("se lee");
        let when = Moment { year: 2026, month: 12, day: 28, hour: 1, minute: 2, second: 3 };
        assert_eq!(long_date(&config.texts, when), "Lima, 28 de Diciembre de 2026");
    }

    #[test]
    fn only_the_holder_changes_its_logo() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("recursos/FirmaPe");
        let config = Config::load(&root).expect("se lee");
        for style in &config.styles {
            assert_eq!(style.clone().with_emblem(Emblem::Entity), *style);
            for emblem in [Emblem::CoatOfArms, Emblem::Check] {
                let personal = style.clone().with_emblem(emblem);
                Logo::of(&config, &personal).expect("se lee");
                assert_eq!(personal == *style, style.id != crate::config::HOLDER_ID, "{}", style.name);
            }
        }
    }

    #[test]
    fn every_configured_logo_can_be_read() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("recursos/FirmaPe");
        let config = Config::load(&root).expect("se lee");
        for style in &config.styles {
            Logo::of(&config, style).unwrap_or_else(|e| panic!("{}: {e}", style.name));
        }
    }
}
