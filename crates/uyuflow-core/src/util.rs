//! Small helpers shared by the codecs and exporters.

use std::io;
use std::path::Path;

/// Declares a fieldless enum whose variants map one-to-one to a canonical string.
///
/// Generates `ALL`, `as_str()`, `parse()` (ASCII case-insensitive), `Display` and serde
/// support that stores the canonical string.
#[macro_export]
macro_rules! string_enum {
    ($(#[$meta:meta])* $vis:vis enum $name:ident { $($(#[$vmeta:meta])* $variant:ident = $text:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
        $vis enum $name { $($(#[$vmeta])* #[serde(rename = $text)] $variant),+ }

        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$variant),+];

            pub const fn as_str(self) -> &'static str {
                match self { $($name::$variant => $text),+ }
            }

            /// Case-insensitive lookup of the canonical spelling. `None` when unknown:
            /// callers decide how to report it, nothing is silently defaulted here.
            pub fn parse(text: &str) -> Option<Self> {
                let text = text.trim();
                Self::ALL.iter().copied().find(|v| v.as_str().eq_ignore_ascii_case(text))
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.pad(self.as_str())
            }
        }
    };
}

/// Decodes text exported by Windows tools: UTF-8 (with or without BOM), UTF-16 with BOM,
/// otherwise Windows-1254 (Turkish), which agrees with Windows-1252/Latin-1 except for the
/// six Turkish letters `Ğ İ Ş ğ ı ş`.
pub fn decode_text(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    let utf16 = |rest: &[u8], big: bool| {
        let units = rest.as_chunks::<2>().0.iter().map(|c| if big { u16::from_be_bytes(*c) } else { u16::from_le_bytes(*c) });
        char::decode_utf16(units).map(|r| r.unwrap_or('\u{FFFD}')).collect::<String>()
    };
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return utf16(rest, false);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return utf16(rest, true);
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_owned(),
        Err(_) => bytes.iter().map(|&b| decode_cp1254(b)).collect(),
    }
}

fn decode_cp1254(b: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8D}', '\u{8E}',
        '\u{8F}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9D}',
        '\u{9E}', 'Ÿ',
    ];
    match b {
        0x80..=0x9F => HIGH[usize::from(b - 0x80)],
        0xD0 => 'Ğ',
        0xDD => 'İ',
        0xDE => 'Ş',
        0xF0 => 'ğ',
        0xFD => 'ı',
        0xFE => 'ş',
        _ => char::from(b),
    }
}

/// Reads a text file with [`decode_text`] and normalises CRLF / CR line endings to LF.
pub fn read_text_file(path: &Path) -> io::Result<String> {
    let text = decode_text(&std::fs::read(path)?);
    Ok(if text.contains('\r') { text.replace("\r\n", "\n").replace('\r', "\n") } else { text })
}

/// Writes a file through a temporary sibling and rename, so a crash or a full disk never
/// leaves the user with a truncated model.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write;
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut tmp = tempfile::Builder::new().prefix(".uyuflow-").tempfile_in(dir)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

/// Shortest decimal text that parses back to exactly `v`, never in exponent form for
/// magnitudes the engines accept. Non-finite values become `0` (neither engine reads them).
pub fn fmt_num(v: f64) -> String {
    if !v.is_finite() || v == 0.0 {
        return "0".to_owned();
    }
    let a = v.abs();
    if (1e-9..1e15).contains(&a) { format!("{v}") } else { format!("{v:e}") }
}

/// Fixed-precision number without trailing zeros, for labels and reports.
pub fn fmt_trim(v: f64, decimals: usize) -> String {
    if !v.is_finite() {
        return "–".to_owned();
    }
    let s = format!("{v:.decimals$}");
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.') } else { &s };
    if s == "-0" { "0".to_owned() } else { s.to_owned() }
}

/// Parses a finite number the way the engines do; rejects `NaN`/`inf` spellings.
pub fn parse_num(s: &str) -> Option<f64> {
    s.trim().parse::<f64>().ok().filter(|v| v.is_finite())
}

/// Quotes a CSV field when required (RFC 4180) and neutralises spreadsheet formulas in
/// free text such as node names.
pub fn csv_field(s: &str) -> String {
    let needs_guard = s.starts_with(['=', '+', '@', '\t', '\r'])
        || (s.starts_with('-') && parse_num(s).is_none());
    let s = if needs_guard { format!("'{s}") } else { s.to_owned() };
    if s.contains([',', '"', '\n', '\r', ';']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s }
}

/// Current UTC time as `YYYY-MM-DDTHH:MM:SSZ`.
pub fn now_iso8601() -> String {
    use time::macros::format_description;
    time::OffsetDateTime::now_utc()
        .format(format_description!("[year]-[month]-[day]T[hour]:[minute]:[second]Z"))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_round_trip_exactly() {
        for v in [0.1, 1.0 / 3.0, 123456789.123456, 1e-7, -2.5e-12, 4.2e17, 100.0, f64::MIN_POSITIVE] {
            assert_eq!(fmt_num(v).parse::<f64>().unwrap(), v, "{v}");
        }
        assert_eq!(fmt_num(f64::NAN), "0");
        assert_eq!(fmt_trim(-0.0001, 2), "0");
        assert_eq!(fmt_trim(1200.0, 2), "1200");
    }

    #[test]
    fn decodes_turkish_ansi_and_utf16() {
        assert_eq!(decode_text(b"\xDEebeke \xDDstanbul"), "Şebeke İstanbul");
        assert_eq!(decode_text("Şebeke".as_bytes()), "Şebeke");
        assert_eq!(decode_text(&[0xFF, 0xFE, 0x5E, 0x01]), "Ş");
    }

    #[test]
    fn csv_fields_are_safe() {
        assert_eq!(csv_field("-12.5"), "-12.5");
        assert_eq!(csv_field("=1+1"), "'=1+1");
        assert_eq!(csv_field("a,\"b\""), "\"a,\"\"b\"\"\"");
    }
}
