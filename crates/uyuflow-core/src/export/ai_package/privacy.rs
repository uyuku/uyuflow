//! Removes folder names and access keys from everything that leaves the computer.

use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

/// Words that announce a secret when `=` or `:` follows.
const SECRET_WORDS: [&str; 12] = [
    "api_key",
    "apikey",
    "api-key",
    "access_token",
    "token",
    "password",
    "passwd",
    "secret",
    "bearer",
    "authorization",
    "sifre",
    "şifre",
];
/// First folders of absolute paths on Unix systems.
const ROOTS: [&str; 12] =
    ["users", "home", "root", "var", "tmp", "opt", "mnt", "media", "volumes", "private", "etc", "usr"];
const MASK: &str = "[removed]";

/// Counts what was taken out, for the notes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct Removed {
    pub folders: usize,
    pub secrets: usize,
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn starts_with_ignore_case(text: &str, word: &str) -> bool {
    let mut chars = text.chars().flat_map(char::to_lowercase);
    word.chars().all(|w| chars.next() == Some(w))
}

/// Whether an absolute path begins here.
fn path_starts(rest: &str) -> bool {
    let b = rest.as_bytes();
    let separator = |c: Option<&u8>| matches!(c, Some(b'\\' | b'/'));
    let drive = b.first().is_some_and(u8::is_ascii_alphabetic) && b.get(1) == Some(&b':') && separator(b.get(2));
    let share = rest.starts_with("\\\\") && b[2..].iter().find(|c| **c != b'\\').is_some_and(u8::is_ascii_alphanumeric);
    let unix = rest.starts_with("~/")
        || rest.strip_prefix('/').is_some_and(|r| {
            ROOTS.iter().any(|w| starts_with_ignore_case(r, w) && r.as_bytes().get(w.len()) == Some(&b'/'))
        });
    drive || share || unix || starts_with_ignore_case(rest, "file://")
}

/// Length of a credential that is recognisable by its own form: Google, OpenAI-like and Mapbox keys.
fn token_length(rest: &str) -> Option<usize> {
    let (_, least) = [("AIza", 30), ("sk-", 20), ("pk.", 50), ("sk.", 50), ("eyJ", 50)]
        .into_iter()
        .find(|(p, _)| rest.starts_with(p))?;
    let n = rest.bytes().take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.')).count();
    // Encoded JSON of any kind starts with "eyJ"; a web token has three parts.
    (n >= least && (!rest.starts_with("eyJ") || rest[..n].matches('.').count() == 2)).then_some(n)
}

/// Start and end of the value of a secret that is announced here.
fn secret_value(rest: &str, before: Option<char>) -> Option<(usize, usize)> {
    let query = matches!(before, Some('?' | '&')) && starts_with_ignore_case(rest, "key=");
    let word = SECRET_WORDS.iter().copied().find(|w| starts_with_ignore_case(rest, w)).or(query.then_some("key"))?;
    let mut at = word.len();
    let skip = |at: usize, set: &[char]| at + rest.get(at..).map_or(0, |r| r.len() - r.trim_start_matches(set).len());
    let sign = skip(at, &['"', '\'', ' ']);
    if !matches!(rest.as_bytes().get(sign), Some(b'=' | b':')) && word != "bearer" {
        return None;
    }
    at = skip(at, &['"', '\'', ' ', '=', ':']);
    // "Authorization: Bearer x" and "Basic x".
    for scheme in ["bearer ", "basic "] {
        if rest.get(at..).is_some_and(|r| starts_with_ignore_case(r, scheme)) {
            at += scheme.len();
        }
    }
    let value = rest.get(at..)?;
    let n = value.find([' ', '\t', '\r', '\n', '"', '\'', '&', ',', ';']).unwrap_or(value.len());
    (n > 0 && !value.starts_with(MASK)).then_some((at, at + n))
}

/// Replaces absolute paths by the bare file name and masks credentials.
pub(super) fn scrub(text: &str, removed: &mut Removed) -> String {
    let mut out = String::with_capacity(text.len());
    let (mut i, mut before) = (0, None);
    while let Some(c) = text[i..].chars().next() {
        let rest = &text[i..];
        if !before.is_some_and(is_word) {
            if let Some(n) = token_length(rest) {
                out.push_str(MASK);
                removed.secrets += 1;
                (i, before) = (i + n, Some(']'));
                continue;
            }
            if let Some((from, to)) = secret_value(rest, before) {
                out.push_str(&rest[..from]);
                out.push_str(MASK);
                removed.secrets += 1;
                (i, before) = (i + to, Some(']'));
                continue;
            }
            if path_starts(rest) {
                // Folder names may contain blanks, so everything up to the last separator goes. It ends
                // at a sign that no path can contain.
                let scheme = if starts_with_ignore_case(rest, "file:") { 5 } else { 2 };
                let end = rest[scheme..]
                    .find(['"', '<', '>', '|', '*', '?', ':', '\n', '\r', '\t'])
                    .map_or(rest.len(), |n| n + scheme);
                // In a "file:///C:/..." address the colon of the drive is part of the path.
                let end = match rest[..end].rfind(['/', '\\']) {
                    Some(s) if scheme == 5 && end - s == 2 => rest[end + 1..]
                        .find(['"', '<', '>', '|', '*', '?', ':', '\n', '\r', '\t'])
                        .map_or(rest.len(), |n| n + end + 1),
                    _ => end,
                };
                if let Some(s) = rest[..end].rfind(['/', '\\']) {
                    if rest[s + 1..end].trim().is_empty() {
                        out.push_str("(folder)");
                    }
                    removed.folders += 1;
                    (i, before) = (i + s + 1, Some('/'));
                    continue;
                }
            }
        }
        out.push(c);
        (i, before) = (i + c.len_utf8(), Some(c));
    }
    out
}

fn scrub_value(v: &mut Value, removed: &mut Removed) {
    match v {
        Value::String(s) => *s = scrub(s, removed),
        Value::Array(a) => a.iter_mut().for_each(|v| scrub_value(v, removed)),
        Value::Object(o) => o.values_mut().for_each(|v| scrub_value(v, removed)),
        _ => {}
    }
}

/// [`scrub`] for an input file whose model is already clean: the encoded records stay as they are.
pub(super) fn scrub_input_file(text: &str, removed: &mut Removed) -> String {
    text.split_inclusive('\n')
        .map(|l| if l.starts_with(";;@UYU_") { l.to_owned() } else { scrub(l, removed) })
        .collect()
}

/// Copy of a model without folder names and keys. Project settings are stored encoded in the
/// input file, where a search in its text would not find them.
pub(super) fn scrub_model<M: Serialize + DeserializeOwned>(
    m: &M,
    removed: &mut Removed,
) -> Result<M, serde_json::Error> {
    let mut v = serde_json::to_value(m)?;
    scrub_value(&mut v, removed);
    serde_json::from_value(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clean(text: &str) -> String {
        scrub(text, &mut Removed::default())
    }

    #[test]
    fn paths_keep_only_the_file_name() {
        for (text, wanted) in [
            (r"FILE C:\Users\Ali Veli\Yağmur verisi\rain.dat STA01 MM", "FILE rain.dat STA01 MM"),
            (r#"FILE "D:/projeler/x/rain 1.dat" STA01"#, r#"FILE "rain 1.dat" STA01"#),
            (r"\\sunucu\ortak\ali\net.inp", "net.inp"),
            (r#"{"a":"C:\\Users\\Ali\\b.csv"}"#, r#"{"a":"b.csv"}"#),
            ("see /home/ali/net.inp", "see net.inp"),
            ("~/Belgeler/a.inp", "a.inp"),
            ("file:///C:/Users/ali/a.png", "a.png"),
            (r"C:\Users\ali\", "(folder)"),
            (r"C:\a b\c.txt, D:\x y\z.inp", "c.txt, z.inp"),
        ] {
            assert_eq!(clean(text), wanted, "{text}");
        }
    }

    #[test]
    fn keys_are_masked() {
        let google = format!("AIza{}", "B".repeat(35));
        for text in [
            google.clone(),
            format!("https://x.org/dem?lat=1&key={google}&z=2"),
            "https://x.org/?key=abc123&z=2".into(),
            r#"{"api_key": "abc123"}"#.into(),
            "Authorization: Bearer abc123".into(),
            "password=abc123".into(),
            "Şifre: abc123".into(),
        ] {
            let out = clean(&text);
            assert!(out.contains(MASK) && !out.contains("abc123") && !out.contains("BBBB"), "{text} -> {out}");
        }
        assert_eq!(clean("https://x.org/?key=abc&z=2"), "https://x.org/?key=[removed]&z=2");
    }

    #[test]
    fn ordinary_text_is_untouched() {
        for text in [
            "https://www.epa.gov/water-research/epanet",
            "m/s and L/s, 1/100",
            "08:15:00 01/02/2026",
            "Key: a/b",
            "J-1/2",
            "tokens used",
            ";;@UYU_SETTINGS eyJhIjoxfQ==",
            "IF TANK 23 LEVEL ABOVE 20",
            "/ and \\ alone",
            "Ağaç: 5",
        ] {
            assert_eq!(clean(text), text);
        }
        let twice = clean(&clean(r"C:\u\a.inp key ?key=1"));
        assert_eq!(twice, clean(r"C:\u\a.inp key ?key=1"));
    }
}
