//! Verificación de las firmas de un PDF: integridad, vigencia, emisor, revocación y lista oficial de confianza.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use lopdf::Object;

use crate::cert::{self, Certificate, Revocation};
use crate::clock::{self, Moment};
use crate::der::from_base64;
use crate::objects::{self, entry};
use crate::{cms, http, write_file};

/// Una firma tal como está en el archivo.
#[derive(Debug, Clone)]
pub struct RawSignature {
    pub contents: Vec<u8>,
    /// Los dos tramos firmados: inicio y longitud.
    pub range: [(usize, usize); 2],
}

/// Resultado de comprobar una firma contra el archivo.
#[derive(Debug, Clone)]
pub struct Check {
    pub certificate: Certificate,
    /// Lo firmado no cambió.
    pub is_intact: bool,
}

impl RawSignature {
    /// Posición donde acaba lo firmado.
    pub fn end(&self) -> usize {
        self.range[1].0 + self.range[1].1
    }

    /// Comprueba la firma. `None` si no se puede leer.
    pub fn check(&self, file: &[u8]) -> Option<Check> {
        let part = |(at, len): (usize, usize)| file.get(at..at.checked_add(len)?);
        let parts = [part(self.range[0])?, part(self.range[1])?];
        let (certificate, is_intact) = cms::check(&self.contents, parts)?;
        Some(Check { certificate, is_intact })
    }
}

/// Firmas presentes en un archivo, en el orden en que se hicieron.
///
/// Solo cuentan las que encajan con el propio archivo: el tramo sin firmar es exactamente el que ocupa la firma.
pub fn signatures(file: &[u8]) -> Vec<RawSignature> {
    const KEY: &[u8] = b"/ByteRange";
    let parse = |at: usize| {
        let text = file.get(at + KEY.len()..)?;
        let text = &text[..text.len().min(120)];
        let open = text.iter().position(|b| !b.is_ascii_whitespace()).filter(|&i| text[i] == b'[')?;
        let close = text.iter().position(|&b| b == b']')?;
        let numbers = std::str::from_utf8(text.get(open + 1..close)?).ok()?;
        let numbers: Vec<usize> = numbers.split_ascii_whitespace().map(str::parse).collect::<Result<_, _>>().ok()?;
        let [0, a, b, tail] = numbers[..] else { return None };
        let gap = file.get(a..b)?.strip_prefix(b"<")?.strip_suffix(b">")?;
        if b.checked_add(tail)? > file.len() {
            return None;
        }
        let digit = |c: &u8| char::from(*c).to_digit(16).map(|d| d as u8);
        let digits = gap.iter().map(digit).collect::<Option<Vec<u8>>>()?;
        let contents: Vec<u8> = digits.as_chunks::<2>().0.iter().map(|d| d[0] << 4 | d[1]).collect();
        contents.iter().any(|&b| b != 0).then_some(RawSignature { contents, range: [(0, a), (b, tail)] })
    };
    let mut found: Vec<RawSignature> = memchr::memmem::find_iter(file, KEY).filter_map(parse).collect();
    found.sort_by_key(RawSignature::end);
    found
}

/// Certificados acreditados por INDECOPI, según la lista oficial descargada.
#[derive(Debug, Clone, Default)]
pub struct TrustList {
    thumbprints: HashSet<String>,
    /// Hasta cuándo vale, en segundos desde 1970.
    until: Option<i64>,
}

impl TrustList {
    /// Lee la lista guardada en `cache`, o su copia.
    pub fn load(root: &Path) -> Self {
        let read = |name: &str| Self::read(&root.join("cache").join(name));
        read("tsl.xml").or_else(|| read("tsl_backup.xml")).unwrap_or_default()
    }

    fn parse(text: &str) -> Option<Self> {
        let xml = roxmltree::Document::parse(text).ok()?;
        let certs = xml.descendants().filter(|n| n.tag_name().name() == "X509Certificate").filter_map(|n| n.text());
        let certs: Vec<Certificate> = certs.filter_map(|t| Certificate::from_der(&from_base64(t)?)).collect();
        let list: HashSet<String> = certs.iter().map(Certificate::thumbprint).collect();
        cert::learn(certs);
        let next = xml.descendants().find(|n| n.tag_name().name() == "NextUpdate");
        let until = next.and_then(|n| n.descendants().find_map(|d| clock::iso_seconds(d.text()?)));
        (!list.is_empty()).then_some(Self { thumbprints: list, until })
    }

    /// Lee la lista de un archivo. Nada si falta o está dañada.
    pub fn read(file: &Path) -> Option<Self> {
        Self::parse(&fs::read_to_string(file).ok()?)
    }

    /// Último día en que vale, como `30/05/2027`.
    pub fn until(&self) -> Option<String> {
        Some(Moment::from_seconds(self.until?)?.format("dd/MM/yyyy"))
    }

    /// Si INDECOPI ya debería haber publicado otra.
    pub fn is_expired(&self) -> bool {
        self.until.is_some_and(|t| t < chrono::Utc::now().timestamp())
    }

    /// Repone la lista de `root` con la mejor de las guardadas en este equipo: la copia o la que vino con el programa.
    ///
    /// # Errors
    ///
    /// Si ninguna sirve o no se puede escribir.
    pub fn restore(root: &Path, shipped: &Path) -> Result<Self, String> {
        let folder = root.join("cache");
        let candidates = [folder.join("tsl.xml"), folder.join("tsl_backup.xml"), shipped.join("cache/tsl.xml")];
        let best = candidates.iter().filter_map(|f| Some((Self::read(f)?, f))).max_by_key(|(list, _)| list.until);
        let (list, file) = best.ok_or("No queda ninguna lista de confianza que sirva en este equipo.")?;
        let data = fs::read(file).map_err(|e| format!("No se pudo leer «{}»: {e}", file.display()))?;
        list.save(root, &data)?;
        Ok(list)
    }

    fn save(&self, root: &Path, data: &[u8]) -> Result<(), String> {
        let folder = root.join("cache");
        fs::create_dir_all(&folder).map_err(|e| format!("No se pudo crear la carpeta «cache»: {e}"))?;
        write_file(&folder.join("tsl.xml"), data)?;
        write_file(&folder.join("tsl_backup.xml"), data)
    }

    /// Descarga la lista vigente. La anterior solo se reemplaza por otra que se pueda leer.
    ///
    /// # Errors
    ///
    /// Si no hay conexión o lo descargado no es una lista.
    pub fn update(root: &Path, url: &str) -> Result<Self, String> {
        const MAX: usize = 20 << 20;
        let data = http::request(url, "", None, MAX)?;
        let list = std::str::from_utf8(&data).ok().and_then(Self::parse);
        let list = list.ok_or("La lista de confianza descargada no es válida.")?;
        list.save(root, &data)?;
        Ok(list)
    }

    pub fn len(&self) -> usize {
        self.thumbprints.len()
    }

    pub fn is_empty(&self) -> bool {
        self.thumbprints.is_empty()
    }

    fn contains(&self, cert: &Certificate) -> bool {
        self.thumbprints.contains(&cert.thumbprint())
    }
}

/// Si se consulta por Internet la revocación de cada certificado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lookup {
    Online,
    Offline,
}

/// Un certificado de la ruta de certificación.
#[derive(Debug, Clone)]
pub struct Link {
    pub subject: String,
    pub issuer: String,
    pub serial: String,
    pub from: String,
    pub to: String,
    pub in_trust_list: bool,
    pub revocation: Revocation,
}

/// Datos de una firma, listos para mostrar.
#[derive(Debug, Clone)]
pub struct Signature {
    pub signer: String,
    pub algorithm: String,
    pub date: String,
    /// La hora la certifica un servicio de sellos, no el equipo.
    pub is_time_stamped: bool,
    pub reason: String,
    pub place: String,
    pub is_intact: bool,
    /// El certificado estaba vigente al firmar.
    pub was_current: bool,
    /// Windows reconoce la entidad raíz, o la ruta está en la lista oficial.
    pub is_trusted: bool,
    pub path: Vec<Link>,
}

impl Signature {
    pub fn is_valid(&self) -> bool {
        self.is_intact && self.was_current
    }

    /// Lo que hay que saber además de si es válida.
    pub fn warnings(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if !self.is_intact {
            out.push("El documento cambió después de esta firma, o la firma está dañada.");
        }
        if !self.was_current {
            out.push("El certificado no estaba vigente al firmar.");
        }
        if self.path.iter().any(|l| l.revocation == Revocation::Revoked) {
            out.push("Un certificado está revocado.");
        } else if self.path.first().is_some_and(|l| l.revocation == Revocation::Unavailable) {
            out.push("No se pudo comprobar si el certificado está revocado.");
        }
        if !self.is_trusted {
            out.push("No se reconoce a la entidad que emitió el certificado.");
        }
        out
    }
}

/// Informe de un documento.
#[derive(Debug, Clone)]
pub struct Report {
    pub date: String,
    pub signatures: Vec<Signature>,
    /// Hay contenido añadido después de la última firma.
    pub has_unsigned_changes: bool,
}

impl Report {
    /// Comprueba todas las firmas de un archivo.
    pub fn new(file: &[u8], trust: &TrustList, lookup: Lookup) -> Self {
        let raw = signatures(file);
        let details = details(file);
        let end = raw.last().map_or(file.len(), RawSignature::end);
        Self {
            date: Moment::now().text(),
            has_unsigned_changes: file[end..].iter().any(|b| !b.is_ascii_whitespace()),
            signatures: raw.iter().map(|s| describe(s, file, &details, trust, lookup)).collect(),
        }
    }

    pub fn valid_count(&self) -> usize {
        self.signatures.iter().filter(|s| s.is_valid()).count()
    }

    pub fn verdict(&self) -> &'static str {
        if self.signatures.is_empty() {
            "El documento no tiene firmas."
        } else if self.valid_count() < self.signatures.len() {
            "No todas las firmas son válidas."
        } else if self.has_unsigned_changes {
            "El documento tiene cambios que no han sido firmados."
        } else if self.signatures.iter().any(|s| !s.warnings().is_empty()) {
            "Las firmas son válidas, con observaciones."
        } else {
            "Todas las firmas son válidas."
        }
    }

    /// Informe para guardar o imprimir.
    pub fn html(&self, file_name: &str) -> String {
        let safe = |t: &str| t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        let mut out = format!(
            "<!DOCTYPE html><html lang=\"es\"><meta charset=\"utf-8\"><title>Informe de verificación</title><style>\
             body{{font:14px 'Segoe UI',sans-serif;margin:32px;color:#222}}h1{{color:#a01c22;font-size:22px}}\
             h2{{font-size:16px;margin-top:28px;border-bottom:2px solid #a01c22;padding-bottom:4px}}\
             table{{border-collapse:collapse;width:100%}}td,th{{border:1px solid #ccc;padding:5px 8px;text-align:left}}\
             th{{background:#f3f3f3}}.no{{color:#b00020}}</style><h1>Informe de verificación de firmas</h1><table>\
             <tr><th>Documento</th><td>{}</td></tr><tr><th>Fecha de verificación</th><td>{}</td></tr>\
             <tr><th>Número de firmas</th><td>{}</td></tr><tr><th>Firmas válidas</th><td>{}</td></tr>\
             <tr><th>Resultado</th><td><b>{}</b></td></tr></table>",
            safe(file_name),
            self.date,
            self.signatures.len(),
            self.valid_count(),
            self.verdict()
        );
        for (i, s) in self.signatures.iter().enumerate() {
            let _ = write!(
                out,
                "<h2>Firma {}: {}</h2><p>{}</p><table><tr><th>Firmante</th><td>{}</td></tr>\
                 <tr><th>Algoritmo</th><td>{}</td></tr><tr><th>Fecha</th><td>{} ({})</td></tr>\
                 <tr><th>Motivo</th><td>{}</td></tr><tr><th>Lugar</th><td>{}</td></tr></table>",
                i + 1,
                if s.is_valid() { "válida" } else { "<span class=no>no válida</span>" },
                s.warnings().join("<br>"),
                safe(&s.signer),
                safe(&s.algorithm),
                s.date,
                s.clock(),
                safe(&s.reason),
                safe(&s.place)
            );
            out.push_str(
                "<p>Ruta de certificación</p><table><tr><th>Titular<th>Emisor<th>Serie<th>Vigencia<th>En TSL<th>Revocado</tr>",
            );
            for l in &s.path {
                let _ = write!(
                    out,
                    "<tr><td>{}<td>{}<td>{}<td>{} a {}<td>{}<td>{}</tr>",
                    safe(&l.subject),
                    safe(&l.issuer),
                    l.serial,
                    l.from,
                    l.to,
                    if l.in_trust_list { "Sí" } else { "No" },
                    l.revoked()
                );
            }
            out.push_str("</table>");
        }
        out + "</html>"
    }
}

impl Signature {
    /// De dónde procede la hora.
    pub fn clock(&self) -> &'static str {
        if self.is_time_stamped {
            "la hora procede de un servicio de sello de tiempo"
        } else {
            "la hora procede del reloj del equipo firmante"
        }
    }
}

impl Link {
    pub fn revoked(&self) -> &'static str {
        match self.revocation {
            Revocation::Good => "No",
            Revocation::Revoked => "Sí",
            Revocation::Unavailable => "Desconocido",
        }
    }
}

/// Motivo, lugar y fecha declarada de cada firma, según dónde acaba su tramo.
struct Details {
    end: usize,
    reason: String,
    place: String,
    date: String,
}

fn details(file: &[u8]) -> Vec<Details> {
    let Ok(pdf) = objects::load(file) else { return Vec::new() };
    let read = |o: &Object| {
        let dict = o.as_dict().ok()?;
        let range = objects::numbers(&pdf, entry(&pdf, dict, b"ByteRange")?);
        let text =
            |key: &[u8]| entry(&pdf, dict, key).and_then(|o| lopdf::decode_text_string(o).ok()).unwrap_or_default();
        let [_, _, at, len] = range[..] else { return None };
        Some(Details { end: (at + len) as usize, reason: text(b"Reason"), place: text(b"Location"), date: text(b"M") })
    };
    pdf.objects.values().filter_map(read).collect()
}

fn describe(raw: &RawSignature, file: &[u8], details: &[Details], trust: &TrustList, lookup: Lookup) -> Signature {
    let detail = details.iter().find(|d| d.end == raw.end());
    let text = |f: fn(&Details) -> &String| detail.map_or_else(String::new, |d| f(d).clone());
    let declared = detail.and_then(|d| parse_date(&d.date));
    let mut out = Signature {
        signer: "No se pudo leer".into(),
        algorithm: String::new(),
        date: declared.and_then(Moment::from_seconds).map_or_else(String::new, |m| m.text()),
        is_time_stamped: false,
        reason: text(|d| &d.reason),
        place: text(|d| &d.place),
        is_intact: false,
        was_current: false,
        is_trusted: false,
        path: Vec::new(),
    };
    let Some(Check { certificate, is_intact }) = raw.check(file) else { return out };
    if let Some(time) = cms::stamped_time(&raw.contents) {
        out.is_time_stamped = true;
        out.date = time.text();
    }
    out.is_intact = is_intact;
    out.signer = certificate.name();
    out.algorithm = certificate.algorithm();
    out.was_current = declared.is_some_and(|t| certificate.is_valid_at(t));
    let path = certificate.chain(&raw.contents);
    out.is_trusted = certificate.is_trusted(&raw.contents) || path.iter().any(|c| trust.contains(c));
    let ask = |cert: &Certificate| match lookup {
        // Preguntar por un emisor desconocido sería conectarse a donde diga el documento.
        Lookup::Online if out.is_trusted && !cert.is_root() => cert.own_revocation(&raw.contents),
        _ if cert.is_root() => Revocation::Good,
        _ => Revocation::Unavailable,
    };
    out.path = path
        .iter()
        .map(|c| {
            let (from, to) = c.period();
            Link {
                subject: c.name(),
                issuer: c.issuer(),
                serial: c.serial(),
                from,
                to,
                in_trust_list: trust.contains(c),
                revocation: ask(c),
            }
        })
        .collect();
    out
}

/// Fecha de un PDF como `D:20261022113408-05'00'`.
fn parse_date(date: &str) -> Option<i64> {
    let text = date.strip_prefix("D:").unwrap_or(date);
    let part = |a: usize, b: usize| text.get(a..b).filter(|t| t.bytes().all(|c| c.is_ascii_digit()));
    let digits: String =
        [part(0, 8)?].into_iter().chain((8..14).step_by(2).map(|i| part(i, i + 2).unwrap_or("00"))).collect();
    let sign = match text.as_bytes().get(14) {
        Some(b'+') => -1,
        Some(b'-') => 1,
        _ => 0,
    };
    let number = |a, b| part(a, b).and_then(|t| t.parse::<i64>().ok()).unwrap_or(0);
    Some(clock::seconds(&digits)? + sign * (number(15, 17) * 60 + number(18, 20)) * 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::sign::{Job, sign};

    fn root() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("recursos/FirmaPe")
    }

    #[test]
    fn detects_changes() {
        let config = Config::load(&root()).expect("se lee");
        let original = include_bytes!("../tests/fixtures/basico.pdf");
        let trust = TrustList::default();
        let report = |f: &[u8]| Report::new(f, &trust, Lookup::Offline);
        assert_eq!(report(original).verdict(), "El documento no tiene firmas.");
        let job = Job::new(&config, &config.styles[0], crate::cert::test_certificate()).expect("se prepara");
        let signed = sign(original, &job).expect("firma");
        let good = report(&signed);
        assert_eq!((good.signatures.len(), good.valid_count()), (1, 1));
        let first = &good.signatures[0];
        assert_eq!((first.reason.as_str(), first.place.as_str()), ("Soy el autor del documento", "Lima, Perú"));
        assert!(!first.is_time_stamped && !first.is_trusted && first.date.len() == 19, "{first:?}");
        assert!(good.html("<x>.pdf").contains("&lt;x&gt;.pdf"));
        let added = [&signed[..], b"\n% algo mas\n"].concat();
        assert_eq!(report(&added).verdict(), "El documento tiene cambios que no han sido firmados.");
        let mut altered = signed;
        altered[20] ^= 1;
        assert_eq!(report(&altered).verdict(), "No todas las firmas son válidas.");
    }

    #[test]
    fn reads_dates_with_their_zone() {
        let a = parse_date("D:20261228140500-05'00'").expect("válida");
        let b = parse_date("D:20261228190500Z").expect("válida");
        assert_eq!(a, b);
        assert!(parse_date("D:20261328").is_none() && parse_date("ayer").is_none());
    }
}
