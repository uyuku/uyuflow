//! Memory and disk cache of fetched elevations, keyed by source and coordinate.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use super::crs::GeoCoord;
use crate::util::{fmt_num, parse_num, read_text_file, write_atomic};

const HEADER: &str = "uyuflow-elevations 1";
/// About 20 MB on disk; the oldest entries are dropped beyond this.
const MAX_ENTRIES: usize = 500_000;

/// Coordinate in units of 1e-5 degree, about one metre: far below the resolution of any web source.
pub(super) type CellKey = (i32, i32);

pub(super) fn cell_key(c: GeoCoord) -> CellKey {
    ((c.lat * 1e5).round() as i32, (c.lon * 1e5).round() as i32)
}

/// (metres, day of the fetch as days since 1970)
type Entries = HashMap<String, HashMap<CellKey, (f64, u32)>>;

#[derive(Debug, Default)]
struct State {
    entries: Entries,
    changed: bool,
}

/// Shared by all fetches of the application.
#[derive(Debug, Default)]
pub struct ElevationCache {
    path: Option<PathBuf>,
    state: Mutex<State>,
}

fn today() -> u32 {
    (time::OffsetDateTime::now_utc().unix_timestamp() / 86_400) as u32
}

fn parse_line(line: &str) -> Option<(&str, CellKey, (f64, u32))> {
    let mut f = line.split('\t');
    let (source, lat, lon, v, day) = (f.next()?, f.next()?, f.next()?, f.next()?, f.next()?);
    Some((source, (lat.parse().ok()?, lon.parse().ok()?), (parse_num(v)?, day.parse().ok()?)))
}

impl ElevationCache {
    pub fn in_memory() -> Self {
        Self::default()
    }

    /// Opens or prepares a cache file. A missing, foreign or damaged file only costs new requests;
    /// readable lines of a damaged one are kept.
    pub fn open(path: &Path) -> Self {
        let mut entries = Entries::new();
        if let Ok(text) = read_text_file(path) {
            let mut lines = text.lines();
            if lines.next() == Some(HEADER) {
                for (source, key, value) in lines.filter_map(parse_line) {
                    match entries.get_mut(source) {
                        Some(m) => _ = m.insert(key, value),
                        None => _ = entries.insert(source.to_owned(), HashMap::from([(key, value)])),
                    }
                }
            }
        }
        Self { path: Some(path.to_owned()), state: Mutex::new(State { entries, changed: false }) }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Elevation in metres.
    pub fn get(&self, source: &str, at: GeoCoord) -> Option<f64> {
        self.lock().entries.get(source)?.get(&cell_key(at)).map(|v| v.0)
    }

    pub fn put(&self, source: &str, at: GeoCoord, metres: f64) {
        let mut s = self.lock();
        s.entries.entry(source.to_owned()).or_default().insert(cell_key(at), (metres, today()));
        s.changed = true;
    }

    pub fn len(&self) -> usize {
        self.lock().entries.values().map(HashMap::len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn clear(&self) {
        *self.lock() = State { entries: Entries::new(), changed: true };
    }

    /// Writes new entries to disk, except for sources named in `memory_only`.
    pub(super) fn save_except(&self, memory_only: &[&str]) -> io::Result<()> {
        let mut s = self.lock();
        let Some(path) = self.path.as_ref().filter(|_| s.changed) else { return Ok(()) };
        let mut rows: Vec<(&str, CellKey, (f64, u32))> = s
            .entries
            .iter()
            .filter(|(source, _)| !memory_only.contains(&source.as_str()))
            .flat_map(|(source, m)| m.iter().map(move |(k, v)| (source.as_str(), *k, *v)))
            .collect();
        rows.sort_unstable_by_key(|r| (std::cmp::Reverse(r.2.1), r.0, r.1));
        rows.truncate(MAX_ENTRIES);
        let mut text = format!("{HEADER}\n");
        for (source, (lat, lon), (v, day)) in rows {
            text.push_str(&format!("{source}\t{lat}\t{lon}\t{}\t{day}\n", fmt_num(v)));
        }
        write_atomic(path, text.as_bytes())?;
        s.changed = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn survives_a_restart_and_damaged_lines() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("yükseklik.tsv");
        let (a, b) = (GeoCoord::new(39.92001, 32.85002), GeoCoord::new(-33.0, 151.0));
        let c = ElevationCache::open(&path);
        c.put("dem", a, 938.25);
        c.put("dem", b, -0.5);
        c.put("secret", a, 1.0);
        c.save_except(&["secret"]).unwrap();
        assert_eq!(c.get("secret", a), Some(1.0));

        let text = std::fs::read_to_string(&path).unwrap() + "dem\t12\tbroken\n\u{0}\n";
        std::fs::write(&path, text).unwrap();
        let c = ElevationCache::open(&path);
        assert_eq!(
            (c.get("dem", a), c.get("dem", b), c.get("secret", a), c.len()),
            (Some(938.25), Some(-0.5), None, 2)
        );
        // The same metre is the same entry, the next one is not.
        assert_eq!(c.get("dem", GeoCoord::new(39.920_012, 32.850_018)), Some(938.25));
        assert_eq!(c.get("dem", GeoCoord::new(39.92003, 32.85002)), None);

        std::fs::write(&path, b"\xff\xfe\x00garbage").unwrap();
        assert!(ElevationCache::open(&path).is_empty());
    }
}
