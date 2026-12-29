//! Firma y verificación desde la línea de comandos.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;

use motor::cert::{self, Validity};
use motor::config::{Config, Emblem};
use motor::sign::{Job, Pages, Position};
use motor::verify::{Lookup, Report, TrustList};
use motor::{batch, sign};

const HELP: &str = "\
Uso:
  firma-cli certificados
  firma-cli tarjeta
  firma-cli firmar [opciones] <PDF o carpeta>...
  firma-cli verificar [--informe archivo.html] <PDF>

Opciones de firmar:
  --firma ID          Tipo de firma de la configuración (001 si no se indica)
  --certificado HUELLA  Huella del certificado, como la muestra «certificados»
  --pfx ARCHIVO       Certificado de un archivo; su contraseña se lee de FIRMA_PFX_CLAVE
  --paginas LISTA     Por ejemplo 1,3,5-12, o todas (la primera si no se indica)
  --posicion X,Y      Esquina superior izquierda, en % de la página
  --numero TEXTO      Número del documento, para la firma numerada
  --logo NOMBRE       Logo de la firma titular: entidad, escudo o visto
  --sin-revocacion    No consulta si el certificado está revocado
  --config CARPETA    Carpeta FirmaPe (la que está junto al programa si no se indica)";

fn main() -> ExitCode {
    match run(std::env::args().skip(1).collect()) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::from(2)
        }
    }
}

fn run(args: Vec<String>) -> Result<ExitCode, String> {
    let Some((command, args)) = args.split_first() else {
        println!("{HELP}");
        return Ok(ExitCode::SUCCESS);
    };
    match command.as_str() {
        "certificados" => {
            for c in cert::personal()? {
                let state = match c.validity() {
                    Validity::Current => "ACTIVO",
                    Validity::Expired => "CADUCADO",
                    Validity::NotYet => "AÚN NO VIGENTE",
                };
                println!("{}  {state} | {} | {} | hasta {}", c.thumbprint(), c.name(), c.issuer(), c.period().1);
            }
            Ok(ExitCode::SUCCESS)
        }
        "tarjeta" => {
            for card in motor::card::read(0)? {
                let kind = card.dnie.map_or("Tarjeta", |d| d.name());
                println!("{}: {kind}, {} certificados", card.reader, card.certificates.len());
                if let Some(problem) = card.problem() {
                    println!("  {problem}");
                }
                for c in &card.certificates {
                    println!("  {} | {} | {} | hasta {}", c.name(), c.issuer(), c.uses(), c.period().1);
                }
            }
            Ok(ExitCode::SUCCESS)
        }
        "firmar" => sign_all(args),
        "verificar" => check(args),
        _ => Err(format!("No se reconoce «{command}».\n{HELP}")),
    }
}

/// PDF de una carpeta, por nombre.
fn expand(path: &Path) -> Result<Vec<PathBuf>, String> {
    if !path.is_dir() {
        return Ok(vec![path.to_owned()]);
    }
    let entries = std::fs::read_dir(path).map_err(|e| format!("No se pudo abrir la carpeta: {e}"))?;
    let is_pdf = |p: &PathBuf| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
    let mut list: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(is_pdf).collect();
    list.sort();
    Ok(list)
}

fn sign_all(args: &[String]) -> Result<ExitCode, String> {
    let (mut id, mut thumbprint, mut pfx) = ("001".to_owned(), None, None);
    let (mut pages, mut position, mut number) = (Pages::Only(vec![1]), Position::Configured, String::new());
    let (mut skips_revocation, mut root, mut files) = (false, Config::default_root(), Vec::new());
    let mut emblem = Emblem::Entity;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = || args.next().cloned().ok_or(format!("Falta el valor de {arg}."));
        match arg.as_str() {
            "--firma" => id = value()?,
            "--certificado" => thumbprint = Some(value()?.to_uppercase()),
            "--pfx" => pfx = Some(value()?),
            "--paginas" => {
                let text = value()?;
                pages = if text == "todas" { Pages::All } else { Pages::parse(&text)? };
            }
            "--posicion" => {
                let text = value()?;
                let percent = |t: &str| t.trim().parse::<f64>().ok().filter(|v| (0.0..=100.0).contains(v));
                let pair = text.split_once(',').and_then(|(x, y)| Some((percent(x)?, percent(y)?)));
                let (x, y) = pair.ok_or("La posición debe ser como 70,5")?;
                position = Position::Fraction { x: x / 100.0, y: y / 100.0 };
            }
            "--numero" => number = value()?,
            "--logo" => {
                emblem = match value()?.as_str() {
                    "entidad" => Emblem::Entity,
                    "escudo" => Emblem::CoatOfArms,
                    "visto" => Emblem::Check,
                    other => return Err(format!("No hay ningún logo «{other}».")),
                }
            }
            "--sin-revocacion" => skips_revocation = true,
            "--config" => root = value()?.into(),
            other if other.starts_with("--") => return Err(format!("No se reconoce la opción {other}.")),
            path => files.extend(expand(Path::new(path))?),
        }
    }
    if files.is_empty() {
        return Err("No hay ningún PDF para firmar.".into());
    }
    let list = match pfx {
        Some(path) => {
            let data = std::fs::read(&path).map_err(|e| format!("No se pudo leer «{path}»: {e}"))?;
            cert::from_pfx(&data, &std::env::var("FIRMA_PFX_CLAVE").unwrap_or_default())?
        }
        None => cert::personal()?,
    };
    let mut list: Vec<_> =
        list.into_iter().filter(|c| thumbprint.as_ref().is_none_or(|t| c.thumbprint() == *t)).collect();
    if list.len() > 1 && thumbprint.is_none() {
        return Err("Hay varios certificados: indica uno con --certificado.".into());
    }
    let certificate = list.pop().ok_or("No se encontró el certificado.")?;
    if !skips_revocation {
        batch::check_certificate(&certificate)?;
    }
    let config = Config::load(&root)?;
    let style = config.styles.iter().find(|s| s.id == id).ok_or(format!("No hay ninguna firma con ID {id}."))?;
    let mut job = Job::new(&config, &style.clone().with_emblem(emblem), certificate)?;
    (job.pages, job.position, job.number) = (pages, position, number);
    let summary = batch::run(&files, &job, &AtomicBool::new(false), &|o| match &o.result {
        Ok(path) => println!("Firmado: {}", path.display()),
        Err(e) => println!("NO firmado: {} — {e}", o.input.display()),
    });
    if let Some(why) = &summary.stopped {
        println!("Se detuvo: {why}");
    }
    println!("Firmados {} de {} en {:.1} s", summary.signed(), files.len(), summary.elapsed.as_secs_f64());
    Ok(if summary.signed() == files.len() { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}

fn check(args: &[String]) -> Result<ExitCode, String> {
    let (html, path) = match args {
        [path] => (None, path),
        [option, html, path] if option == "--informe" => (Some(html), path),
        _ => return Err(HELP.into()),
    };
    let data = sign::read(Path::new(path))?;
    let report = Report::new(&data, &TrustList::load(&Config::default_root()), Lookup::Online);
    println!("{}\nFirmas: {}; válidas: {}", report.verdict(), report.signatures.len(), report.valid_count());
    for s in &report.signatures {
        println!("- {} | {} ({}) | {}", s.signer, s.date, s.clock(), s.reason);
        s.warnings().iter().for_each(|w| println!("    {w}"));
    }
    if let Some(html) = html {
        motor::write_file(Path::new(html), report.html(path).as_bytes())?;
    }
    let is_good = !report.signatures.is_empty() && report.valid_count() == report.signatures.len();
    Ok(if is_good && !report.has_unsigned_changes { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}
