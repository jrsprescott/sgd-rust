use std::path::Path;

/// Lo que el SGD escribe en el nombre de un documento para que la firma lo estampe.
///
/// El nombre es `R1.2$MEMORANDO$15-2026-AREA$Trujillo$2026$10$22$1.pdf`: número interno, tipo, número, lugar, año,
/// mes, día y cómo se numera. `N` al final es que no se numera.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Numbering {
    /// Como `MEMORANDO N° 15-2026-AREA`.
    pub title: String,
    pub place: String,
    /// Como `Trujillo, 22 de Octubre del 2026`.
    pub date: String,
}

/// Datos del nombre de un documento del SGD.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DocumentName {
    /// `None` si no hay que numerarlo.
    pub numbering: Option<Numbering>,
    /// Puntos que baja la firma, para no tapar el membrete.
    pub margin: u16,
}

impl DocumentName {
    /// Interpreta el nombre. Uno con otra forma no se numera, como hace el programa original.
    pub fn parse(path: &Path) -> Self {
        const MONTHS: [&str; 12] = [
            "Enero",
            "Febrero",
            "Marzo",
            "Abril",
            "Mayo",
            "Junio",
            "Julio",
            "Agosto",
            "Septiembre",
            "Octubre",
            "Noviembre",
            "Diciembre",
        ];
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let parts: Vec<&str> = stem.split('$').collect();
        let [_, kind, number, place, year, month, day, mode] = parts[..] else { return Self::default() };
        let mut rest = mode.chars();
        let first = rest.next();
        let margin = rest.as_str().parse().unwrap_or(0);
        let month = month.parse::<usize>().ok().and_then(|m| MONTHS.get(m.checked_sub(1)?));
        let numbering = match (first, month) {
            (None | Some('N'), _) | (_, None) => None,
            (Some(mode), Some(month)) => Some(Numbering {
                title: if mode == 'R' { format!("N° {number}") } else { format!("{kind} N° {number}") },
                place: place.into(),
                date: format!("{place}, {day} de {month} del {year}"),
            }),
        };
        Self { numbering, margin }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(name: &str) -> DocumentName {
        DocumentName::parse(Path::new(name))
    }

    #[test]
    fn reads_what_must_be_stamped() {
        let name = parse("2026/R72.4$HOJA DE ENVIO$15-2026-GR.LL$Trujillo$2026$10$22$1.pdf");
        let numbering = name.numbering.expect("se numera");
        assert_eq!(numbering.title, "HOJA DE ENVIO N° 15-2026-GR.LL");
        assert_eq!((numbering.date.as_str(), name.margin), ("Trujillo, 22 de Octubre del 2026", 0));
        assert_eq!(parse("a$OFICIO$9$Lima$2026$1$2$R30.pdf").numbering.map(|n| n.title), Some("N° 9".into()));
        assert_eq!(parse("a$OFICIO$9$Lima$2026$1$2$R30.pdf").margin, 30);
    }

    #[test]
    fn leaves_the_others_without_number() {
        assert_eq!(parse("a$PROVEIDO$9$Lima$2026$1$2$N.pdf"), DocumentName::default());
        assert_eq!(parse("a$PROVEIDO$9$Lima$2026$1$2$N12.pdf"), DocumentName { numbering: None, margin: 12 });
        assert_eq!(parse("cualquiera.pdf"), DocumentName::default());
        assert_eq!(parse("a$OFICIO$9$Lima$2026$13$2$1.pdf").numbering, None);
    }
}
