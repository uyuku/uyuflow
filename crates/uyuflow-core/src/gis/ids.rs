//! Valid and unique element IDs for imported features.

use std::collections::{HashMap, HashSet};

use super::ImportReport;

/// Hands out valid, unused IDs.
pub(super) struct Ids {
    used: HashSet<String>,
    next: HashMap<String, u64>,
    max_len: usize,
    fold_case: bool,
    changed: Vec<String>,
}

impl Ids {
    pub fn new<'a>(existing: impl Iterator<Item = &'a str>, max_len: usize, fold_case: bool) -> Self {
        let mut ids = Self { used: HashSet::new(), next: HashMap::new(), max_len, fold_case, changed: Vec::new() };
        ids.used = existing.map(|s| ids.key(s)).collect();
        ids
    }

    fn key(&self, s: &str) -> String {
        if self.fold_case { s.to_ascii_uppercase() } else { s.to_owned() }
    }

    fn clip(s: &str, max: usize) -> &str {
        &s[..s.floor_char_boundary(max)]
    }

    /// The wanted name made valid and unique, or the next free `prefix` number when it is empty.
    pub fn take(&mut self, wanted: &str, prefix: &str) -> String {
        let clean: String = wanted
            .trim()
            .chars()
            .map(|c| if c.is_whitespace() || c.is_control() || matches!(c, ';' | '"') { '_' } else { c })
            .collect();
        let clean = Self::clip(clean.trim_start_matches('['), self.max_len);
        if clean.is_empty() {
            let mut n = self.next.get(prefix).copied().unwrap_or(1);
            let id = loop {
                let id = format!("{prefix}{n}");
                n += 1;
                if self.used.insert(self.key(&id)) {
                    break id;
                }
            };
            self.next.insert(prefix.to_owned(), n);
            return id;
        }
        let mut id = clean.to_owned();
        if !self.used.insert(self.key(&id)) {
            let counter = format!("{}\u{0}", self.key(clean));
            let mut n = self.next.get(&counter).copied().unwrap_or(2);
            id = loop {
                let tail = format!("_{n}");
                let id = format!("{}{tail}", Self::clip(clean, self.max_len - tail.len()));
                n += 1;
                if self.used.insert(self.key(&id)) {
                    break id;
                }
            };
            self.next.insert(counter, n);
        }
        if id != wanted.trim() {
            self.changed.push(format!("{} to {id}", wanted.trim()));
        }
        id
    }

    pub fn report(self, what: &str, rep: &mut ImportReport) {
        rep.warn_ids(
            &self.changed,
            &format!("({what} names changed because they were taken, too long or contained spaces)"),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_valid_unique_and_within_the_byte_limit() {
        let mut ids = Ids::new(["J1", "ankara"].into_iter(), 31, false);
        assert_eq!(ids.take("", "J"), "J2");
        assert_eq!(ids.take(" su deposu;1 ", "J"), "su_deposu_1");
        assert_eq!(
            (ids.take("Ankara", "J"), ids.take("ankara", "J"), ids.take("ankara", "J")),
            ("Ankara".into(), "ankara_2".into(), "ankara_3".into())
        );
        // 20 two-byte letters: cut at a character, never inside one.
        let long = "ş".repeat(20);
        let (a, b) = (ids.take(&long, "J"), ids.take(&long, "J"));
        assert_eq!((a.len(), b.len(), b.ends_with("_2")), (30, 30, true));
        assert_eq!(ids.changed.len(), 5);
        let mut swmm = Ids::new(["mh-1"].into_iter(), 63, true);
        assert_eq!((swmm.take("MH-1", "MH-"), swmm.take("", "MH-")), ("MH-1_2".into(), "MH-2".into()));
    }
}
