//! Fecha y hora del equipo, con los formatos de la configuración (los de `SimpleDateFormat` de Java).

use chrono::{DateTime, Datelike, Local, NaiveDateTime, Timelike, Utc};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moment {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
}

impl<T: Datelike + Timelike> From<T> for Moment {
    fn from(t: T) -> Self {
        // El calendario da números pequeños, y el año de un documento cabe de sobra.
        let small = |n: u32| n as u16;
        Self {
            year: u16::try_from(t.year()).unwrap_or(0),
            month: small(t.month()),
            day: small(t.day()),
            hour: small(t.hour()),
            minute: small(t.minute()),
            second: small(t.second()),
        }
    }
}

/// Segundos desde 1970 de una fecha escrita como `20261228190500`, en la hora universal.
pub fn seconds(digits: &str) -> Option<i64> {
    Some(NaiveDateTime::parse_from_str(digits, "%Y%m%d%H%M%S").ok()?.and_utc().timestamp())
}

/// Segundos desde 1970 de una fecha universal escrita como `2027-05-30T16:10:17.053Z`.
pub fn iso_seconds(text: &str) -> Option<i64> {
    Some(DateTime::parse_from_rfc3339(text.trim()).ok()?.timestamp())
}

impl Moment {
    pub fn now() -> Self {
        Local::now().into()
    }

    pub fn utc() -> Self {
        Utc::now().into()
    }

    /// Hora local de unos segundos desde 1970.
    pub fn from_seconds(seconds: i64) -> Option<Self> {
        Some(DateTime::from_timestamp(seconds, 0)?.with_timezone(&Local).into())
    }

    /// `28/12/2026 14:05:09`.
    pub fn text(&self) -> String {
        self.format("dd/MM/yyyy HH:mm:ss")
    }

    /// Aplica un formato de Java como `dd-MM-yyyy HH:mm:ss -05:00`.
    pub fn format(&self, pattern: &str) -> String {
        let chars: Vec<char> = pattern.chars().collect();
        let (mut out, mut i, mut quoted) = (String::new(), 0, false);
        while i < chars.len() {
            let c = chars[i];
            let run = chars[i..].iter().take_while(|&&x| x == c).count();
            if c == '\'' {
                quoted = !quoted;
                i += 1;
                continue;
            }
            let twelve = if self.hour.is_multiple_of(12) { 12 } else { self.hour % 12 };
            let value = match c {
                _ if quoted => None,
                'd' => Some(self.day),
                'M' => Some(self.month),
                'y' if run == 2 => Some(self.year % 100),
                'y' => Some(self.year),
                'H' => Some(self.hour),
                'h' => Some(twelve),
                'm' => Some(self.minute),
                's' => Some(self.second),
                _ => None,
            };
            match value {
                Some(v) => out.push_str(&format!("{v:0run$}")),
                None if c == 'a' && !quoted => out.push_str(if self.hour < 12 { "AM" } else { "PM" }),
                None => out.extend(std::iter::repeat_n(c, run)),
            }
            i += run;
        }
        out
    }
}

/// Fecha con su huso, como la guardan los PDF: `D:20261228140500-05'00'`.
pub fn pdf_date() -> String {
    let now = Local::now();
    let offset = now.offset().local_minus_utc() / 60;
    let sign = if offset < 0 { '-' } else { '+' };
    let (hours, minutes) = (offset.abs() / 60, offset.abs() % 60);
    format!("D:{}{sign}{hours:02}'{minutes:02}'", Moment::from(now).format("yyyyMMddHHmmss"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_like_java() {
        let t = Moment { year: 2026, month: 3, day: 7, hour: 14, minute: 5, second: 9 };
        assert_eq!(t.format("dd-MM-yyyy HH:mm:ss -05:00"), "07-03-2026 14:05:09 -05:00");
        assert_eq!(t.format("d/M/yy hh:mm a 'de' yyyy"), "7/3/26 02:05 PM de 2026");
    }
}
