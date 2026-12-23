//! Parts of a SWMM project that the model keeps as text: tags, dry weather inflows, time patterns and the names of
//! transects, streets and pollutants. Lines that are not edited stay as they are.

use std::ops::Range;

use uyuflow_core::swmm::model::SwmmModel;
use uyuflow_core::util::{fmt_num, parse_num};

/// Positions of the words of a line, without comments. Quotation marks hold a word together and may be empty.
pub fn words(line: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut chars = line.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        match c {
            ';' => break,
            '"' => {
                let end = line[at + 1..].find('"').map_or(line.len(), |n| at + 1 + n);
                out.push(at + 1..end);
                while chars.next_if(|(i, _)| *i <= end).is_some() {}
            }
            c if c.is_whitespace() => {}
            _ => {
                let end = line[at..].find(|c: char| c.is_whitespace() || c == ';').map_or(line.len(), |n| at + n);
                out.push(at..end);
                while chars.next_if(|(i, _)| *i < end).is_some() {}
            }
        }
    }
    out
}

pub fn split(line: &str) -> Vec<&str> {
    words(line).into_iter().map(|r| &line[r]).collect()
}

/// Lines of a section that are neither empty nor a comment.
pub fn lines<'a>(m: &'a SwmmModel, section: &str) -> impl Iterator<Item = &'a str> {
    let found = m.extra_sections.iter().find(|(name, _)| name == section);
    found.into_iter().flat_map(|(_, lines)| lines).map(|l| l.as_str()).filter(|l| !words(l).is_empty())
}

pub fn section_mut<'a>(m: &'a mut SwmmModel, section: &str) -> &'a mut Vec<String> {
    let at = m.extra_sections.iter().position(|(name, _)| name == section).unwrap_or_else(|| {
        m.extra_sections.push((section.to_owned(), Vec::new()));
        m.extra_sections.len() - 1
    });
    &mut m.extra_sections[at].1
}

/// Replaces the lines accepted by `hit` with `new`, at the place of the first one.
fn replace_lines(m: &mut SwmmModel, section: &str, hit: impl Fn(&[&str]) -> bool, new: Vec<String>) {
    let lines = section_mut(m, section);
    let at = lines.iter().position(|l| hit(&split(l))).unwrap_or(lines.len());
    lines.retain(|l| !hit(&split(l)));
    lines.splice(at..at, new);
    if lines.iter().all(|l| words(l).is_empty()) {
        m.extra_sections.retain(|(name, _)| name != section);
    }
}

fn unique(names: impl Iterator<Item = String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    names.for_each(|n| {
        if !out.iter().any(|o| o.eq_ignore_ascii_case(&n)) {
            out.push(n);
        }
    });
    out
}

/// Objects a section defines, in file order.
pub fn names(m: &SwmmModel, section: &str) -> Vec<String> {
    let first = |l: &str| split(l).first().map(|t| (*t).to_owned());
    unique(match section {
        "TRANSECTS" => lines(m, section)
            .filter_map(|l| {
                let t = split(l);
                (t.len() > 1 && t[0].eq_ignore_ascii_case("X1")).then(|| t[1].to_owned())
            })
            .collect::<Vec<_>>()
            .into_iter(),
        _ => lines(m, section).filter_map(first).collect::<Vec<_>>().into_iter(),
    })
}

// --- Tags ----------------------------------------------------------------------------------

/// `word` is the kind as the section spells it: `Node`, `Link`, `Subcatch` or `Gage`.
pub fn tag(m: &SwmmModel, word: &str, id: &str) -> String {
    lines(m, "TAGS")
        .map(split)
        .find(|t| t.len() > 2 && t[0].eq_ignore_ascii_case(word) && t[1].eq_ignore_ascii_case(id))
        .map(|t| t[2..].join(" "))
        .unwrap_or_default()
}

pub fn set_tag(m: &mut SwmmModel, word: &str, id: &str, tag: &str) {
    let new = (!tag.trim().is_empty()).then(|| format!("{word}\t{id}\t{}", tag.trim()));
    let hit = |t: &[&str]| t.len() > 1 && t[0].eq_ignore_ascii_case(word) && t[1].eq_ignore_ascii_case(id);
    replace_lines(m, "TAGS", hit, new.into_iter().collect());
}

// --- Dry weather inflow --------------------------------------------------------------------

/// One line of `[DWF]`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DryInflow {
    /// `FLOW` or a pollutant.
    pub constituent: String,
    pub average: f64,
    pub patterns: [String; 4],
}

/// `Err` holds a line that cannot be read, so that nobody edits only the readable part.
pub fn dry_inflows(m: &SwmmModel, node: &str) -> Result<Vec<DryInflow>, String> {
    let own = lines(m, "DWF").map(|l| (l, split(l))).filter(|(_, t)| t[0].eq_ignore_ascii_case(node));
    own.map(|(line, t)| {
        let average = t.get(2).and_then(|v| parse_num(v)).ok_or_else(|| line.to_owned())?;
        let pattern = |i: usize| t.get(i + 3).filter(|p| **p != "*").map_or_else(String::new, |p| (*p).to_owned());
        Ok(DryInflow { constituent: t[1].to_owned(), average, patterns: std::array::from_fn(pattern) })
    })
    .collect()
}

pub fn set_dry_inflows(m: &mut SwmmModel, node: &str, rows: &[DryInflow]) {
    let line = |d: &DryInflow| {
        let used = d.patterns.iter().rposition(|p| !p.is_empty()).map_or(0, |i| i + 1);
        let patterns = d.patterns[..used].iter().map(|p| if p.is_empty() { "\t\"\"".to_owned() } else { format!("\t{p}") });
        format!("{node}\t{}\t{}{}", d.constituent, fmt_num(d.average), patterns.collect::<String>())
    };
    replace_lines(m, "DWF", |t| t.first().is_some_and(|t| t.eq_ignore_ascii_case(node)), rows.iter().map(line).collect());
}

// --- Time patterns -------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatternKind {
    Monthly,
    Daily,
    Hourly,
    Weekend,
}

impl PatternKind {
    pub const ALL: [Self; 4] = [Self::Monthly, Self::Daily, Self::Hourly, Self::Weekend];

    pub const fn keyword(self) -> &'static str {
        match self {
            Self::Monthly => "MONTHLY",
            Self::Daily => "DAILY",
            Self::Hourly => "HOURLY",
            Self::Weekend => "WEEKEND",
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Monthly => "Months of the year",
            Self::Daily => "Days of the week",
            Self::Hourly => "Hours of every day",
            Self::Weekend => "Hours of weekend days",
        }
    }

    /// Number of factors.
    pub const fn len(self) -> usize {
        match self {
            Self::Monthly => 12,
            Self::Daily => 7,
            Self::Hourly | Self::Weekend => 24,
        }
    }

    fn parse(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.keyword().eq_ignore_ascii_case(word))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SwmmPattern {
    pub id: String,
    pub kind: PatternKind,
    pub factors: Vec<f64>,
}

/// All patterns; a line that cannot be read is an error.
pub fn patterns(m: &SwmmModel) -> Result<Vec<SwmmPattern>, String> {
    let mut out: Vec<SwmmPattern> = Vec::new();
    for line in lines(m, "PATTERNS") {
        let t = split(line);
        let bad = || line.to_owned();
        let at = out.iter().position(|p| p.id.eq_ignore_ascii_case(t[0]));
        let kind = t.get(1).and_then(|w| PatternKind::parse(w));
        let values = &t[if kind.is_some() { 2 } else { 1 }..];
        let values: Vec<f64> = values.iter().map(|v| parse_num(v)).collect::<Option<_>>().ok_or_else(bad)?;
        let at = match at {
            Some(i) => i,
            None => {
                out.push(SwmmPattern { id: t[0].to_owned(), kind: kind.ok_or_else(bad)?, factors: Vec::new() });
                out.len() - 1
            }
        };
        out[at].factors.extend(values);
    }
    // The engine takes 1 for factors that are not given and ignores more than it needs.
    out.iter_mut().for_each(|p| p.factors.resize(p.kind.len(), 1.0));
    Ok(out)
}

pub fn set_patterns(m: &mut SwmmModel, patterns: &[SwmmPattern]) {
    let mut new = Vec::new();
    for p in patterns {
        for (i, part) in p.factors.chunks(6).enumerate() {
            let values: String = part.iter().map(|v| format!("\t{}", fmt_num(*v))).collect();
            new.push(format!("{}\t{}{values}", p.id, if i == 0 { p.kind.keyword() } else { "" }));
        }
    }
    replace_lines(m, "PATTERNS", |t| !t.is_empty(), new);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_keep_quotes_together_and_stop_at_comments() {
        assert_eq!(split("MH-1\tFLOW 1.5 \"\" \"a b\" x ; note"), ["MH-1", "FLOW", "1.5", "", "a b", "x"]);
        assert_eq!(split(";;Node Type"), Vec::<&str>::new());
        assert_eq!(split("  Şişli ğ;ı"), ["Şişli", "ğ"]);
        assert_eq!(split("\"open"), ["open"]);
    }

    #[test]
    fn tags_are_replaced_and_others_kept() {
        let mut m = SwmmModel::default();
        m.extra_sections.push(("TAGS".into(), vec![";;note".into(), "Node A old".into(), "Link A pipe".into()]));
        assert_eq!(tag(&m, "Node", "a"), "old");
        set_tag(&mut m, "Node", "A", "new");
        assert_eq!(m.extra_sections[0].1, [";;note", "Node\tA\tnew", "Link A pipe"]);
        set_tag(&mut m, "Node", "A", "");
        set_tag(&mut m, "Link", "A", " ");
        assert!(m.extra_sections.is_empty());
        set_tag(&mut m, "Gage", "G", "x");
        assert_eq!(tag(&m, "Gage", "G"), "x");
    }

    #[test]
    fn dry_inflows_survive_a_round_trip() {
        let mut m = SwmmModel::default();
        let old = vec!["A FLOW 1.5 \"\" DAY".into(), "B FLOW 2".into(), "A TSS 10".into()];
        m.extra_sections = vec![("DWF".into(), old)];
        let mut rows = dry_inflows(&m, "A").unwrap();
        assert_eq!(rows[0].patterns, [String::new(), "DAY".into(), String::new(), String::new()]);
        assert_eq!((rows.len(), rows[1].average), (2, 10.0));
        rows[0].average = 3.0;
        set_dry_inflows(&mut m, "A", &rows);
        assert_eq!(m.extra_sections[0].1, ["A\tFLOW\t3\t\"\"\tDAY", "A\tTSS\t10", "B FLOW 2"]);
        assert_eq!(dry_inflows(&m, "A").unwrap(), rows);
        section_mut(&mut m, "DWF").push("A FLOW much".into());
        assert!(dry_inflows(&m, "A").is_err());
    }

    #[test]
    fn patterns_survive_a_round_trip() {
        let mut m = SwmmModel::default();
        let old = ["; daily use", "P1 DAILY 1 1.1 0.9", "P1 1 1 0.5 0.5", "W WEEKEND 2"];
        m.extra_sections = vec![("PATTERNS".into(), old.map(String::from).to_vec())];
        let all = patterns(&m).unwrap();
        assert_eq!(all[0].factors, [1.0, 1.1, 0.9, 1.0, 1.0, 0.5, 0.5]);
        assert_eq!((all[1].factors.len(), all[1].factors[0], all[1].factors[1]), (24, 2.0, 1.0));
        set_patterns(&mut m, &all);
        assert_eq!(patterns(&m).unwrap(), all);
        assert_eq!(m.extra_sections[0].1[0], "; daily use");
        section_mut(&mut m, "PATTERNS").push("X 1 2 3".into());
        assert_eq!(patterns(&m), Err("X 1 2 3".into()));
    }
}
