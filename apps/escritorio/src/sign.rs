//! Firma de un PDF: una sola firma, visible en una o varias páginas, añadida al final del archivo sin tocar lo anterior.

use std::{fmt, fs};

use lopdf::{Dictionary, Document, IncrementalDocument, Object, ObjectId, StringFormat, dictionary, text_string};

use crate::cert::Certificate;
use crate::clock::{self, Moment};
use crate::config::{Config, Kind, Style, Texts, Tsa};
use crate::objects::{self, dict_entry, entry, follow};
use crate::stamp::{self, Content, Logo, Stamp};
use crate::{cms, tsa, verify};

/// Bytes reservados para la firma, los mismos que el programa en Java.
const ROOM: usize = 9472 * 3;

/// Por qué no se pudo firmar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignError {
    /// Es de este documento; los demás se pueden seguir firmando.
    Document(String),
    /// La clave o el PIN no respondieron: insistir puede bloquear la tarjeta.
    Key(String),
}

impl fmt::Display for SignError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Document(e) | Self::Key(e) => f.write_str(e),
        }
    }
}

impl std::error::Error for SignError {}

impl From<String> for SignError {
    fn from(e: String) -> Self {
        Self::Document(e)
    }
}

impl From<&str> for SignError {
    fn from(e: &str) -> Self {
        Self::Document(e.into())
    }
}

/// Dónde se coloca la firma visible.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Position {
    /// La de la configuración.
    Configured,
    /// Esquina superior izquierda, de 0 a 1 del ancho y el alto de cada página.
    Fraction { x: f64, y: f64 },
}

/// Páginas donde se ve la firma.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pages {
    All,
    /// Números desde 1. Si al documento le falta alguna, no se firma.
    Only(Vec<usize>),
}

impl Pages {
    /// Interpreta `1,3,5-12`. Vacío son todas.
    ///
    /// # Errors
    ///
    /// Si hay algo que no es un número de página.
    pub fn parse(text: &str) -> Result<Self, String> {
        /// Un rango mayor es un error al escribir.
        const MAX: usize = 100_000;
        if text.trim().is_empty() {
            return Ok(Self::All);
        }
        let mut list = Vec::new();
        for part in text.split(',').map(str::trim) {
            let number = |t: &str| {
                let n = t.trim().parse::<usize>().ok().filter(|n| (1..=MAX).contains(n));
                n.ok_or_else(|| format!("«{part}» no es una página. Escribe, por ejemplo: 1,3,5-12"))
            };
            let (a, b) = part.split_once('-').unwrap_or((part, part));
            let (a, b) = (number(a)?, number(b)?);
            list.extend(a.min(b)..=a.max(b));
        }
        list.sort_unstable();
        list.dedup();
        Ok(Self::Only(list))
    }
}

/// Todo lo necesario para firmar un documento o muchos.
#[derive(Debug, Clone)]
pub struct Job {
    pub certificate: Certificate,
    /// Ventana sobre la que se pide el PIN.
    pub owner: isize,
    pub style: Style,
    pub reason: String,
    pub place: String,
    /// Número del documento, para la firma numerada.
    pub number: String,
    /// Lugar y fecha ya escritos, para la firma numerada. Vacío es el momento de firmar.
    pub dated: String,
    pub position: Position,
    pub pages: Pages,
    logo: Logo,
    /// Diseño de las páginas siguientes a la primera en la firma numerada.
    rest: Option<(Style, Logo)>,
    texts: Texts,
    tsa: Vec<Tsa>,
}

impl Job {
    /// Prepara la firma `style` con lo que dice la configuración, en la primera página.
    ///
    /// # Errors
    ///
    /// Si falta el logo.
    pub fn new(config: &Config, style: &Style, certificate: Certificate) -> Result<Self, String> {
        let rest = match style.kind {
            Kind::Numbered => config.styles.iter().find(|s| s.name == "FIRMA_TITULAR"),
            _ => None,
        };
        Ok(Self {
            certificate,
            owner: 0,
            style: style.clone(),
            reason: config.reason(style),
            place: "Lima, Perú".into(),
            number: String::new(),
            dated: String::new(),
            position: Position::Configured,
            pages: Pages::Only(vec![1]),
            logo: Logo::of(config, style)?,
            rest: rest.map(|s| Ok::<_, String>((s.clone(), Logo::of(config, s)?))).transpose()?,
            texts: config.texts.clone(),
            tsa: config.tsa.iter().filter(|t| !t.url.is_empty()).cloned().collect(),
        })
    }
}

/// Firma el documento y devuelve la copia firmada, ya comprobada.
///
/// # Errors
///
/// Si el PDF no lo admite, alguna firma anterior no es válida, se cancela el PIN o la clave no responde.
pub fn sign(data: &[u8], job: &Job) -> Result<Vec<u8>, SignError> {
    let error = |e: lopdf::Error| e.to_string();
    let mut pdf = objects::load(data)?;
    let is_signed = pdf.objects.values().any(|o| o.as_dict().is_ok_and(|d| d.has(b"ByteRange")));
    let before = verify::signatures(data).len();
    if is_signed {
        check_earlier(&pdf, data)?;
    }
    // Sin un índice localizable no se puede escribir a continuación: se rehace, si no había nada firmado.
    let is_update = is_signed || pdf.xref_start != 0 && data.starts_with(b"%PDF-");
    let (known, mut changed) = (pdf.max_id, Vec::new());
    let pages = objects::pages(&pdf);
    if pages.is_empty() {
        return Err("El documento no tiene páginas.".into());
    }
    let chosen: Vec<usize> = match &job.pages {
        Pages::All => (0..pages.len()).collect(),
        Pages::Only(list) => list.iter().map(|n| n - 1).collect(),
    };
    if let Some(missing) = chosen.iter().find(|&&i| i >= pages.len()) {
        return Err(format!("No tiene la página {}: solo hay {}.", missing + 1, pages.len()).into());
    }

    let signer = job.certificate.name();
    let mut value = dictionary! {
        "Type" => "Sig",
        "Filter" => "Adobe.PPKLite",
        "SubFilter" => "adbe.pkcs7.detached",
        "ByteRange" => vec![0.into(), HOLE.into(), HOLE.into(), HOLE.into()],
        "Contents" => Object::String(vec![0; ROOM], StringFormat::Hexadecimal),
        "Name" => text_string(&signer),
        "M" => text_string(&clock::pdf_date()),
    };
    for (key, text) in [("Reason", &job.reason), ("Location", &job.place)] {
        if !text.is_empty() {
            value.set(key, text_string(text));
        }
    }
    let value = pdf.add_object(value);
    let base = if job.style.kind == Kind::Approval { APPROVAL_FIELD } else { "FirmaDigital" };
    let name = text_string(&free_name(&pdf, base));

    let widgets = if job.style.visible {
        place(&mut pdf, &pages, &chosen, job, &signer)?
    } else {
        vec![(pages[0], dictionary! { "Rect" => vec![0.into(), 0.into(), 0.into(), 0.into()] })]
    };
    let field = |mut dict: Dictionary| {
        dict.set("FT", "Sig");
        dict.set("T", name.clone());
        dict.set("V", value);
        dict
    };
    // Con varias páginas, el campo agrupa una vista por página; con una, son el mismo objeto.
    let parent = (widgets.len() > 1).then(|| pdf.add_object(field(dictionary! {})));
    let mut ids = Vec::new();
    for (page, mut widget) in widgets {
        widget.set("Type", "Annot");
        widget.set("Subtype", "Widget");
        widget.set("P", page);
        // Se imprime y no se puede mover.
        widget.set("F", 132);
        match parent {
            Some(parent) => widget.set("Parent", parent),
            None => widget = field(widget),
        }
        let id = pdf.add_object(widget);
        ids.push(id);
        let dict = pdf.get_dictionary(page).map_err(error)?;
        let mut annots = entry(&pdf, dict, b"Annots").and_then(|o| o.as_array().ok()).cloned().unwrap_or_default();
        annots.push(id.into());
        // Una lista guardada aparte se cambia en su sitio: así lo demás no se toca.
        if let Some(list) = own_id(&pdf, dict, b"Annots") {
            pdf.objects.insert(list, annots.into());
            changed.push(list);
        } else {
            pdf.get_dictionary_mut(page).map_err(error)?.set("Annots", annots);
            changed.push(page);
        }
    }
    if let Some(parent) = parent {
        let kids: Vec<Object> = ids.iter().map(|&id| id.into()).collect();
        pdf.get_dictionary_mut(parent).map_err(error)?.set("Kids", kids);
    }
    changed.extend(add_field(&mut pdf, parent.unwrap_or(ids[0]), is_signed)?);

    let unwritten = |e: String| format!("No se pudo escribir el PDF: {e}");
    let mut file = Vec::new();
    if is_update {
        changed.extend(pdf.objects.keys().filter(|id| id.0 > known));
        changed.sort_unstable();
        changed.dedup();
        let mut update = IncrementalDocument::create_from(data.to_vec(), pdf);
        for id in changed {
            update.opt_clone_object_to_new_document(id).map_err(error)?;
        }
        update.save_to(&mut file).map_err(|e| unwritten(e.to_string()))?;
    } else {
        // Sin agrupar objetos: la firma tiene que quedar a la vista en el archivo.
        pdf.save_to(&mut file).map_err(|e| unwritten(e.to_string()))?;
    }
    let added = if is_update { data.len() } else { 0 };
    let (start, end) = seal_range(&mut file, added)?;
    let mut message = cms::sign(&job.certificate, job.owner, &[&file[..start], &file[end..]], ROOM)?;
    if !job.tsa.is_empty() {
        message = stamp_time(&message, &job.tsa)?;
    }
    if message.len() > ROOM {
        return Err("El certificado es demasiado grande para guardarlo en el PDF.".into());
    }
    for (pair, byte) in file[start + 1..end - 1].as_chunks_mut::<2>().0.iter_mut().zip(&message) {
        const HEX: &[u8; 16] = b"0123456789ABCDEF";
        pair.copy_from_slice(&[HEX[usize::from(byte >> 4)], HEX[usize::from(byte & 15)]]);
    }
    // Se comprueba como lo haría quien lo reciba, antes de escribir nada.
    let found = verify::signatures(&file);
    let is_good = file.starts_with(&data[..added])
        && found.len() == before + 1
        && found.iter().all(|s| s.check(&file).is_some_and(|c| c.is_intact))
        && found.iter().any(|s| s.end() == file.len())
        && objects::load(&file).is_ok_and(|d| objects::pages(&d).len() == pages.len());
    if !is_good {
        return Err("La firma no superó la comprobación; no se creó ningún archivo.".into());
    }
    Ok(file)
}

/// Pide el sello de tiempo al primer servicio que responda.
fn stamp_time(message: &[u8], services: &[Tsa]) -> Result<Vec<u8>, String> {
    let mut last = String::new();
    for service in services {
        match tsa::stamp_time(message, service) {
            Ok(stamped) => return Ok(stamped),
            Err(e) => last = e,
        }
    }
    Err(format!("No se pudo poner el sello de tiempo: {last}"))
}

/// Mira si un documento con firmas admite otra.
fn check_earlier(pdf: &Document, data: &[u8]) -> Result<(), SignError> {
    let earlier = verify::signatures(data);
    if earlier.is_empty() || earlier.iter().any(|s| s.check(data).is_none_or(|c| !c.is_intact)) {
        return Err("Una firma anterior no es válida; no conviene firmar encima.".into());
    }
    if certified_level(pdf) == Some(1) {
        return Err("Quien certificó el documento no permite añadir más firmas.".into());
    }
    if pdf.xref_start == 0 || !data.starts_with(b"%PDF-") {
        return Err("El documento está dañado y no se le puede añadir otra firma.".into());
    }
    Ok(())
}

/// Qué cambios permite quien certificó el documento, si alguien lo hizo: 1 es ninguno.
fn certified_level(pdf: &Document) -> Option<i64> {
    let permits = dict_entry(pdf, pdf.catalog().ok()?, b"Perms")?;
    let value = dict_entry(pdf, permits, b"DocMDP")?;
    let list = entry(pdf, value, b"Reference")?.as_array().ok()?;
    list.iter().find_map(|o| {
        let rule = follow(pdf, o)?.as_dict().ok()?;
        if rule.get(b"TransformMethod").and_then(Object::as_name).ok()? != b"DocMDP" {
            return None;
        }
        // Sin nivel escrito vale el 2, que admite firmas.
        let level = dict_entry(pdf, rule, b"TransformParams").and_then(|p| entry(pdf, p, b"P")?.as_i64().ok());
        Some(level.unwrap_or(2))
    })
}

/// Objeto propio de una entrada, si no está escrita dentro del diccionario.
fn own_id(pdf: &Document, dict: &Dictionary, key: &[u8]) -> Option<ObjectId> {
    pdf.dereference(dict.get(key).ok()?).ok()?.0
}

/// Añade el campo al formulario del documento. Devuelve los objetos que cambiaron.
fn add_field(pdf: &mut Document, field: ObjectId, is_signed: bool) -> Result<Vec<ObjectId>, String> {
    let error = |e: lopdf::Error| e.to_string();
    let mut changed = Vec::new();
    let root = pdf.trailer.get(b"Root").and_then(Object::as_reference).map_err(error)?;
    let catalog = pdf.get_dictionary(root).map_err(error)?;
    let form_id = own_id(pdf, catalog, b"AcroForm");
    let mut form = dict_entry(pdf, catalog, b"AcroForm").cloned().unwrap_or_default();
    let mut fields = entry(pdf, &form, b"Fields").and_then(|o| o.as_array().ok()).cloned().unwrap_or_default();
    fields.push(field.into());
    if let Some(id) = own_id(pdf, &form, b"Fields") {
        pdf.objects.insert(id, fields.into());
        changed.push(id);
    } else {
        form.set("Fields", fields);
    }
    // Hay firmas, y el archivo solo debe crecer por el final.
    form.set("SigFlags", 3);
    if !is_signed {
        // Pediría rehacer los campos, y con ello cambiar lo firmado.
        form.remove(b"NeedAppearances");
    }
    if let Some(id) = form_id {
        pdf.objects.insert(id, form.into());
        changed.push(id);
    } else {
        pdf.catalog_mut().map_err(error)?.set("AcroForm", form);
        changed.push(root);
    }
    Ok(changed)
}

/// Ocupa el sitio de los números del tramo firmado hasta conocerlos.
const HOLE: i64 = 9_999_999_999;

/// Rellena el tramo firmado. Devuelve dónde empieza y acaba el hueco de la firma, con sus `<` y `>`.
///
/// Busca a partir de `added`: las firmas anteriores también tienen huecos sin usar.
fn seal_range(file: &mut [u8], added: usize) -> Result<(usize, usize), String> {
    const LOST: &str = "No se encontró el sitio de la firma en el archivo.";
    let mark = HOLE.to_string();
    let first = memchr::memmem::rfind(file, format!("{mark} {mark} {mark}").as_bytes()).ok_or(LOST)?;
    let zeros = vec![b'0'; ROOM * 2];
    let start = memchr::memmem::find(&file[added..], &zeros).map(|i| i + added);
    let start = start.filter(|&i| i > 0 && file[i - 1] == b'<').ok_or(LOST)? - 1;
    let end = start + ROOM * 2 + 2;
    if file.get(end - 1) != Some(&b'>') {
        return Err(LOST.into());
    }
    let width = mark.len();
    let text = format!("{start:<width$} {end:<width$} {:<width$}", file.len() - end);
    file[first..first + text.len()].copy_from_slice(text.as_bytes());
    Ok((start, end))
}

/// Nombre de los campos de visto bueno; el programa en Java los cuenta así para apilarlos.
const APPROVAL_FIELD: &str = "VistoDigital";

fn field_names(pdf: &Document) -> Vec<String> {
    let names = pdf.objects.values().filter_map(|o| o.as_dict().ok()?.get(b"T").ok());
    names.filter_map(|t| lopdf::decode_text_string(follow(pdf, t)?).ok()).collect()
}

/// Un nombre de campo que el documento no use.
fn free_name(pdf: &Document, base: &str) -> String {
    let used = field_names(pdf);
    (1..).map(|n| format!("{base}{n}")).find(|n| !used.contains(n)).unwrap_or_default()
}

/// Esquina de la firma según la configuración, en puntos desde arriba a la izquierda.
///
/// `approvals` son los vistos buenos que ya hay: cada uno nuevo va encima del anterior.
fn configured_corner(style: &Style, (w, h): (f64, f64), approvals: usize) -> (f64, f64) {
    /// Separación entre vistos y margen que se deja en la columna.
    const GAP: f64 = 5.0;
    const MARGIN: f64 = 150.0;
    match style.name.as_str() {
        // Se miden desde el borde derecho.
        "FIRMA_TITULAR" | "FIRMA_POR_ENCARGO" => (w - style.x, style.y),
        "VISTO_BUENO" => {
            let per_column = (((h - MARGIN) / (style.height + GAP)) as usize).max(1);
            let (column, row) = (approvals / per_column, approvals % per_column);
            (style.x + column as f64 * (style.width + GAP), h - style.y - row as f64 * (style.height + GAP))
        }
        _ => (style.x, style.y),
    }
}

/// Dibuja la firma en cada página elegida. Devuelve la página y la vista de cada una.
fn place(
    pdf: &mut Document,
    pages: &[ObjectId],
    chosen: &[usize],
    job: &Job,
    signer: &str,
) -> Result<Vec<(ObjectId, Dictionary)>, String> {
    let content = Content {
        signer,
        reason: &job.reason,
        number: &job.number,
        dated: &job.dated,
        texts: &job.texts,
        when: Moment::now(),
    };
    let approvals = field_names(pdf).iter().filter(|n| n.contains(APPROVAL_FIELD)).count();
    let first = (&job.style, Stamp::new(&job.style, Some(&job.logo), &content), stamp::embed_logo(pdf, &job.logo));
    let mut rest = None;
    if let Some((style, logo)) = job.rest.as_ref().filter(|_| chosen.iter().any(|&i| i > 0)) {
        rest = Some((style, Stamp::new(style, Some(logo), &content), stamp::embed_logo(pdf, logo)));
    }
    // Un dibujo por diseño y giro: un documento largo no lo repite en cada página.
    let mut forms: Vec<((bool, i64), ObjectId)> = Vec::new();
    let mut out = Vec::new();
    for &index in chosen {
        let page = pages[index];
        let is_rest = index > 0 && rest.is_some();
        let (style, design, logo) = rest.as_ref().filter(|_| is_rest).unwrap_or(&first);
        let whole = objects::visible(pdf, page).ok_or("Una página no tiene tamaño.")?;
        let turns = objects::turns(pdf, page);
        let (mut w, mut h) = (whole[2] - whole[0], whole[3] - whole[1]);
        if turns % 2 == 1 {
            std::mem::swap(&mut w, &mut h);
        }
        let (x, y) = match job.position {
            Position::Configured => configured_corner(style, (w, h), approvals),
            Position::Fraction { x, y } => (x * w, y * h),
        };
        // Una hoja más pequeña encoge la firma, y nunca queda fuera.
        let k = (w / design.width).min(h / design.height).min(1.0);
        let (sw, sh) = (design.width * k, design.height * k);
        let (x, y) = (x.clamp(0.0, w - sw), y.clamp(0.0, h - sh));
        let area = objects::from_view(pdf, page, [x / w, y / h, (x + sw) / w, (y + sh) / h]);
        let area = area.ok_or("Una página no tiene tamaño.")?;
        let key = (is_rest, turns);
        let form = match forms.iter().find(|f| f.0 == key) {
            Some(f) => f.1,
            None => {
                let id = design.embed(pdf, Some(*logo), turns);
                forms.push((key, id));
                id
            }
        };
        out.push((
            page,
            dictionary! { "Rect" => area.map(Object::Real).to_vec(), "AP" => dictionary! { "N" => form } },
        ));
    }
    Ok(out)
}

/// Lee un PDF para firmarlo.
///
/// # Errors
///
/// Si no se puede leer o es demasiado grande.
pub fn read(path: &std::path::Path) -> Result<Vec<u8>, String> {
    /// Los números de un PDF firmado y las funciones de Windows no pasan de aquí.
    const MAX: u64 = 2 << 30;
    let size = fs::metadata(path).map_err(|e| format!("No se pudo leer el archivo: {e}"))?.len();
    if size > MAX {
        return Err("El archivo pasa de 2 GB.".into());
    }
    fs::read(path).map_err(|e| format!("No se pudo leer el archivo: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn config() -> Config {
        Config::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("recursos/FirmaPe")).expect("se lee")
    }

    /// Documento con páginas de varios tamaños y giros.
    pub fn sample(pages: &[(i64, i64, i64)]) -> Vec<u8> {
        let mut pdf = Document::with_version("1.7");
        let tree = pdf.new_object_id();
        let kids: Vec<Object> = pages
            .iter()
            .map(|&(w, h, turn)| {
                let page = dictionary! {
                    "Type" => "Page", "Parent" => tree, "Rotate" => turn,
                    "MediaBox" => vec![0.into(), 0.into(), w.into(), h.into()],
                };
                pdf.add_object(page).into()
            })
            .collect();
        pdf.objects
            .insert(tree, dictionary! { "Type" => "Pages", "Count" => kids.len() as i64, "Kids" => kids }.into());
        let root = pdf.add_object(dictionary! { "Type" => "Catalog", "Pages" => tree });
        pdf.trailer.set("Root", root);
        let mut out = Vec::new();
        pdf.save_to(&mut out).expect("se escribe");
        out
    }

    fn rects(file: &[u8]) -> Vec<Vec<f64>> {
        let pdf = objects::load(file).expect("se lee");
        let mut out = Vec::new();
        for page in objects::pages(&pdf) {
            let dict = pdf.get_dictionary(page).expect("página");
            for a in entry(&pdf, dict, b"Annots").and_then(|o| o.as_array().ok()).into_iter().flatten() {
                let a = follow(&pdf, a).expect("existe").as_dict().expect("diccionario");
                out.push(
                    objects::numbers(&pdf, entry(&pdf, a, b"Rect").expect("rect")).iter().map(|n| n.round()).collect(),
                );
            }
        }
        out
    }

    #[test]
    fn parses_pages() {
        assert_eq!(Pages::parse(" "), Ok(Pages::All));
        assert_eq!(Pages::parse("7-5, 1,3 ,5"), Ok(Pages::Only(vec![1, 3, 5, 6, 7])));
        for bad in ["0", "a", "1,,2", "1-", "1-2-3", "1-9999999"] {
            assert!(Pages::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn every_kind_signs_on_top_of_the_previous_ones() {
        let config = config();
        let original = include_bytes!("../tests/fixtures/basico.pdf").to_vec();
        let mut file = original.clone();
        for (i, style) in config.styles.iter().enumerate() {
            let job = Job::new(&config, style, crate::cert::test_certificate()).expect("se prepara");
            let next = sign(&file, &job).unwrap_or_else(|e| panic!("{}: {e}", style.name));
            assert!(next.starts_with(&file), "no toca lo anterior");
            file = next;
            let found = verify::signatures(&file);
            assert_eq!(found.len(), i + 1);
        }
        let place = memchr::memmem::find(&file, b"adbe.pkcs7").expect("hay firma");
        file[place] = b'x';
        let job = Job::new(&config, &config.styles[0], crate::cert::test_certificate()).expect("se prepara");
        assert!(matches!(sign(&file, &job), Err(SignError::Document(_))), "no firma sobre algo alterado");
    }

    #[test]
    fn places_one_signature_on_many_pages() {
        let config = config();
        let mut job = Job::new(&config, &config.styles[0], crate::cert::test_certificate()).expect("se prepara");
        job.pages = Pages::All;
        let data = sample(&[(595, 842, 0), (842, 595, 90), (595, 842, 180), (842, 595, 270), (612, 792, 0)]);
        let file = sign(&data, &job).expect("firma");
        assert_eq!(verify::signatures(&file).len(), 1);
        assert_eq!(
            rects(&file),
            [
                [415.0, 790.0, 590.0, 830.0],
                [12.0, 415.0, 52.0, 590.0],
                [5.0, 12.0, 180.0, 52.0],
                [790.0, 5.0, 830.0, 180.0],
                [432.0, 740.0, 607.0, 780.0],
            ]
        );
        job.pages = Pages::Only(vec![2, 6]);
        assert!(sign(&data, &job).is_err(), "falta la página 6");
        job.pages = Pages::Only(vec![5]);
        job.position = Position::Fraction { x: 0.99, y: 0.5 };
        assert_eq!(rects(&sign(&data, &job).expect("firma")), [[437.0, 356.0, 612.0, 396.0]], "no se sale");
    }

    #[test]
    fn stacks_approvals() {
        let config = config();
        let job = Job::new(&config, &config.styles[2], crate::cert::test_certificate()).expect("se prepara");
        let mut file = sample(&[(595, 842, 0)]);
        for _ in 0..8 {
            file = sign(&file, &job).expect("firma");
        }
        let all = rects(&file);
        assert_eq!(all[0], [1.0, 25.0, 91.0, 115.0]);
        assert_eq!(all[1], [1.0, 120.0, 91.0, 210.0]);
        assert_eq!(all[7], [96.0, 25.0, 186.0, 115.0]);
    }

    #[test]
    fn invisible_signatures_are_not_drawn() {
        let config = config();
        let mut job = Job::new(&config, &config.styles[0], crate::cert::test_certificate()).expect("se prepara");
        job.style.visible = false;
        assert_eq!(rects(&sign(&sample(&[(595, 842, 0)]), &job).expect("firma")), [[0.0; 4]]);
    }
}
