//! EPANET 2.2 / 2.3 `.inp` reader and writer.
//!
//! The reader follows the engine's own rules (keyword prefixes, ID ranges, time formats, the
//! engine's defaults for absent options) and reports every line it cannot use instead of
//! substituting a value.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::io;
use std::path::Path;

use super::model::*;
use crate::geo::elevation::comments::{self, Collector};
use crate::project;
use crate::geometry::{BBox, Point2};
use crate::units::{FlowUnit, PressureUnit};
use crate::util::{fmt_num, parse_num, read_text_file, write_atomic};

/// A line that could not be used, or was interpreted with a caveat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseIssue {
    /// 1-based line number, 0 when the issue concerns the file as a whole.
    pub line: usize,
    pub message: String,
}

impl std::fmt::Display for ParseIssue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.line == 0 { f.write_str(&self.message) } else { write!(f, "Line {}: {}", self.line, self.message) }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Parsed<M> {
    pub model: M,
    pub issues: Vec<ParseIssue>,
}

/// Splits a line into code and comment, honouring quotes.
pub(crate) fn split_comment(line: &str) -> (&str, &str) {
    let mut quoted = false;
    for (i, c) in line.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ';' if !quoted => return (&line[..i], line[i + 1..].trim()),
            _ => {}
        }
    }
    (line, "")
}

/// Tokens separated by white space; quoted tokens may contain separators.
/// The remark of a line without its signs, for lines that keep their remarks.
fn remark_of(comment: &str) -> &str {
    comment.trim_start_matches(';').trim()
}

/// A simple control with single spaces, the remark kept.
pub fn control_line(raw: &str) -> String {
    let (code, remark) = split_comment(raw);
    let (code, remark) = (code.split_whitespace().collect::<Vec<_>>().join(" "), remark_of(remark));
    match (code.is_empty(), remark.is_empty()) {
        (_, true) => code,
        (true, false) => format!("; {remark}"),
        _ => format!("{code} ; {remark}"),
    }
}

/// Takes the lines of rules apart. A remark on a line of its own stays above the clause it stood above. Directly above a
/// RULE line it becomes the first line of that rule; with an empty line between them it stays with the rule before.
/// Also returns the positions of clauses before the first rule.
pub fn read_rules<'a>(lines: impl Iterator<Item = &'a str>) -> (Vec<Rule>, Vec<usize>) {
    let (mut rules, mut early): (Vec<Rule>, Vec<usize>) = Default::default();
    let mut remarks: Vec<String> = Vec::new();
    for (i, line) in lines.enumerate() {
        let (code, remark) = split_comment(line);
        let (toks, remark) = (tokenize(code), remark_of(remark));
        match (toks.first(), rules.last_mut()) {
            (None, Some(rule)) if remark.is_empty() => rule.lines.append(&mut remarks),
            (None, None) if remark.is_empty() => {}
            (None, _) => remarks.push(format!("; {remark}")),
            (Some(w), _) if w.eq_ignore_ascii_case("RULE") => {
                if !remark.is_empty() {
                    remarks.push(format!("; {remark}"));
                }
                rules.push(Rule { name: toks[1..].join(" "), lines: std::mem::take(&mut remarks) });
            }
            (Some(_), Some(rule)) => {
                rule.lines.append(&mut remarks);
                rule.lines.push(line.trim().to_owned());
            }
            (Some(_), None) => early.push(i),
        }
    }
    if let Some(rule) = rules.last_mut() {
        rule.lines.append(&mut remarks);
    }
    (rules, early)
}

pub(crate) fn tokenize(code: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = code.trim_start_matches(is_separator);
    while !rest.is_empty() {
        if let Some(q) = rest.strip_prefix('"') {
            let end = q.find('"').unwrap_or(q.len());
            out.push(q[..end].to_owned());
            rest = q.get(end + 1..).unwrap_or("");
        } else {
            let end = rest.find(is_separator).unwrap_or(rest.len());
            // Older files put commas after values; inside a name a comma is an ordinary character.
            let token = rest[..end].trim_end_matches(',');
            if !token.is_empty() {
                out.push(token.to_owned());
            }
            rest = &rest[end..];
        }
        rest = rest.trim_start_matches(is_separator);
    }
    out
}

fn is_separator(c: char) -> bool {
    c.is_ascii_whitespace()
}

/// Case-insensitive prefix test, the engine's `match()`.
pub(crate) fn kw(token: &str, keyword: &str) -> bool {
    token.len() >= keyword.len() && token.as_bytes()[..keyword.len()].eq_ignore_ascii_case(keyword.as_bytes())
}

/// Hours, `h:mm[:ss]`, optionally with a unit or AM/PM, to seconds.
pub fn parse_time(value: &str, unit: &str) -> Option<i64> {
    let parts: Vec<f64> = value.split(':').map(parse_num).collect::<Option<_>>()?;
    let hours = match parts[..] {
        [h] => {
            let scale = match unit {
                "" => 1.0,
                u if kw(u, "SEC") => 1.0 / 3600.0,
                u if kw(u, "MIN") => 1.0 / 60.0,
                u if kw(u, "HOU") => 1.0,
                u if kw(u, "DAY") => 24.0,
                u if kw(u, "AM") || kw(u, "PM") => 1.0,
                _ => return None,
            };
            h * scale
        }
        [h, m] => h + m / 60.0,
        [h, m, s] => h + m / 60.0 + s / 3600.0,
        _ => return None,
    };
    let hours = if kw(unit, "AM") || kw(unit, "PM") {
        if hours >= 13.0 {
            return None;
        }
        (if hours >= 12.0 { hours - 12.0 } else { hours }) + if kw(unit, "PM") { 12.0 } else { 0.0 }
    } else {
        hours
    };
    (0.0..5e5).contains(&hours).then_some((hours * 3600.0 + 0.5) as i64)
}

/// `h:mm` or `h:mm:ss`, the form EPANET itself writes.
pub fn format_time(seconds: i64) -> String {
    let (h, m, s) = (seconds / 3600, seconds % 3600 / 60, seconds % 60);
    if s == 0 { format!("{h}:{m:02}") } else { format!("{h}:{m:02}:{s:02}") }
}

pub fn read(path: &Path) -> io::Result<Parsed<EpanetModel>> {
    let text = read_text_file(path)?;
    let parsed = parse(&text);
    if parsed.model.is_empty() && !looks_like_inp(&text) {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "this is not an EPANET input file"));
    }
    Ok(parsed)
}

/// Drops the blank lines that separate sections, so that saving repeatedly adds none.
pub(crate) fn trim_sections(sections: &mut Vec<(String, Vec<String>)>) {
    for (_, lines) in sections.iter_mut() {
        let blank = |l: &String| l.trim().is_empty();
        lines.drain(..lines.iter().take_while(|l| blank(l)).count());
        lines.truncate(lines.iter().rposition(|l| !blank(l)).map_or(0, |i| i + 1));
    }
    sections.retain(|(_, l)| !l.is_empty());
}

/// Whether the text has at least one section header.
pub fn looks_like_inp(text: &str) -> bool {
    text.lines().any(|l| {
        let l = l.trim();
        l.starts_with('[') && l.contains(']')
    })
}

pub fn save(model: &EpanetModel, path: &Path) -> io::Result<()> {
    write_atomic(path, write(model).as_bytes())
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Section {
    None, Title, Junctions, Reservoirs, Tanks, Pipes, Pumps, Valves, Tags, Demands, Status, Patterns, Curves,
    Controls, Rules, Energy, Emitters, Leakage, Quality, Sources, Reactions, Mixing, Times, Report, Options,
    Coordinates, Vertices, Labels, Backdrop, End,
    /// Index into `extra_sections`.
    Extra(usize),
}

/// Section names as the engine matches them: by prefix, in this order.
const SECTIONS: [(&str, Section); 30] = [
    ("TITL", Section::Title), ("JUNC", Section::Junctions), ("RESE", Section::Reservoirs), ("TANK", Section::Tanks),
    ("PIPE", Section::Pipes), ("PUMP", Section::Pumps), ("VALV", Section::Valves), ("CONT", Section::Controls),
    ("RULE", Section::Rules), ("DEMA", Section::Demands), ("SOUR", Section::Sources), ("EMIT", Section::Emitters),
    ("PATT", Section::Patterns), ("CURV", Section::Curves), ("QUAL", Section::Quality), ("STAT", Section::Status),
    ("ROUG", Section::None), ("ENER", Section::Energy), ("REAC", Section::Reactions), ("MIXI", Section::Mixing),
    ("REPO", Section::Report), ("TIME", Section::Times), ("OPTI", Section::Options), ("COOR", Section::Coordinates),
    ("VERT", Section::Vertices), ("LABE", Section::Labels), ("BACK", Section::Backdrop), ("TAGS", Section::Tags),
    ("LEAK", Section::Leakage), ("END", Section::End),
];

#[derive(Clone, Copy)]
enum NodeAt { J(usize), R(usize), T(usize) }
#[derive(Clone, Copy)]
enum LinkAt { P(usize), U(usize), V(usize) }

struct Reader {
    m: EpanetModel,
    issues: Vec<ParseIssue>,
    line: usize,
    nodes: HashMap<String, NodeAt>,
    links: HashMap<String, LinkAt>,
    patterns: HashMap<String, usize>,
    curves: HashMap<String, usize>,
    /// Junctions whose `[JUNCTIONS]` demand has been superseded by `[DEMANDS]`.
    demand_replaced: std::collections::HashSet<usize>,
    /// Records naming objects that may be defined further down.
    deferred: Vec<(usize, Section, Vec<String>, String)>,
    report_step: Option<i64>,
    pending_comment: String,
}

/// Tokens of one record with typed accessors.
struct Rec<'a>(&'a [String]);

impl Rec<'_> {
    fn s(&self, i: usize) -> &str {
        self.0.get(i).map_or("", String::as_str)
    }

    /// `*` stands for "none" in optional ID columns.
    fn id(&self, i: usize) -> String {
        match self.s(i) { "*" => String::new(), s => s.to_owned() }
    }

    fn n(&self, i: usize) -> Result<f64, String> {
        match self.0.get(i) {
            None => Err(format!("value {} is missing", i + 1)),
            Some(s) => parse_num(s).ok_or_else(|| format!("\"{s}\" is not a number")),
        }
    }

    fn n_or(&self, i: usize, default: f64) -> Result<f64, String> {
        if i < self.0.len() { self.n(i) } else { Ok(default) }
    }

    fn last(&self) -> Result<f64, String> {
        self.n(self.0.len() - 1)
    }

    fn at_least(&self, n: usize) -> Result<(), String> {
        if self.0.len() < n { Err(format!("expected at least {n} values, found {}", self.0.len())) } else { Ok(()) }
    }
}

fn atol(s: &str) -> i64 {
    let s = s.trim_start();
    let end = s.char_indices().find(|(i, c)| !(c.is_ascii_digit() || (*i == 0 && (*c == '-' || *c == '+')))).map_or(s.len(), |(i, _)| i);
    s[..end].parse().unwrap_or(0)
}

/// The engine's `ID1 ID2` range test: numeric when both ends start with a positive number.
fn in_range(id: &str, from: &str, to: &str) -> bool {
    let (a, b) = (atol(from), atol(to));
    if a > 0 && b > 0 { (a..=b).contains(&atol(id)) } else { from <= id && id <= to }
}

pub fn parse(text: &str) -> Parsed<EpanetModel> {
    // Engine defaults for options a file leaves out; `EpanetModel::default()` holds the
    // friendlier defaults for new projects.
    let mut m = EpanetModel::default();
    m.hydraulics.unbalanced = Unbalanced::Stop;
    m.hydraulics.unbalanced_trials = 0;
    m.report.status = "NO".into();
    let mut r = Reader {
        m,
        issues: Vec::new(),
        line: 0,
        nodes: HashMap::new(),
        links: HashMap::new(),
        patterns: HashMap::new(),
        curves: HashMap::new(),
        demand_replaced: std::collections::HashSet::new(),
        deferred: Vec::new(),
        report_step: None,
        pending_comment: String::new(),
    };
    let (mut meta, mut prov, mut settings) = (Collector::default(), Collector::default(), Collector::default());
    let mut section = Section::None;
    let mut rules: Vec<(usize, &str)> = Vec::new();

    for (i, raw) in text.trim_start_matches('\u{FEFF}').lines().enumerate() {
        r.line = i + 1;
        let line = raw.trim();
        if let Some(name) = line.strip_prefix('[') {
            r.pending_comment.clear();
            let name = name.split(']').next().unwrap_or("").trim().to_ascii_uppercase();
            section = match SECTIONS.iter().find(|(p, _)| name.starts_with(p)) {
                Some((_, s)) => *s,
                None => {
                    r.issue(format!("Section [{name}] is unknown to EPANET. It is kept in the file but has no effect"));
                    let at = r.m.extra_sections.iter().position(|(n, _)| *n == name).unwrap_or_else(|| {
                        r.m.extra_sections.push((name, Vec::new()));
                        r.m.extra_sections.len() - 1
                    });
                    Section::Extra(at)
                }
            };
            if section == Section::End {
                break;
            }
            continue;
        }
        if meta.take(comments::META, line)
            || prov.take(comments::PROVENANCE, line)
            || settings.take(project::COMMENT_PREFIX, line)
        {
            continue;
        }
        match section {
            Section::Title => {
                if !line.is_empty() {
                    r.m.title.push(line.to_owned());
                }
                continue;
            }
            Section::Extra(at) => {
                r.m.extra_sections[at].1.push(raw.trim_end().to_owned());
                continue;
            }
            _ => {}
        }
        if let Section::Rules = section {
            rules.push((r.line, line));
            continue;
        }
        if line.is_empty() {
            continue;
        }
        if let Section::Controls = section {
            let line = control_line(line);
            if !line.is_empty() {
                r.m.controls.push(line);
            }
            continue;
        }
        if let Some(c) = line.strip_prefix(';') {
            // Column headings are conventionally doubled (";;ID") or start with a known word.
            let c = c.trim();
            let heading = c.starts_with(';')
                || ["ID", "NODE", "LINK", "JUNCTION", "X-COORD", "TYPE", "TANK"]
                    .iter()
                    .any(|h| c.split_whitespace().next().is_some_and(|w| w.eq_ignore_ascii_case(h)));
            r.pending_comment = if heading { String::new() } else { c.to_owned() };
            continue;
        }
        let (code, comment) = split_comment(raw);
        let toks = tokenize(code);
        if toks.is_empty() {
            continue;
        }
        match section {
            Section::Report => r.report_line(&toks, code.trim()),
            Section::None | Section::Controls | Section::Rules => {}
            Section::Junctions | Section::Reservoirs | Section::Tanks | Section::Pipes | Section::Pumps
            | Section::Valves | Section::Patterns | Section::Curves | Section::Labels | Section::Backdrop
            | Section::Times | Section::Options => {
                if let Err(e) = r.record(section, &toks, code, comment) {
                    r.issue(e);
                }
            }
            _ => r.deferred.push((r.line, section, toks, comment.to_owned())),
        }
    }
    let (found, early) = read_rules(rules.iter().map(|l| l.1));
    r.m.rules = found;
    for i in early {
        r.line = rules[i].0;
        r.issue("this line comes before any RULE header and was ignored");
    }

    for (line, section, toks, comment) in std::mem::take(&mut r.deferred) {
        r.line = line;
        if let Err(e) = r.reference(section, &toks, &comment) {
            r.issue(e);
        }
    }
    r.line = 0;
    r.finish(&meta, &prov, &settings);
    Parsed { model: r.m, issues: r.issues }
}

impl Reader {
    fn issue(&mut self, message: impl Into<String>) {
        self.issues.push(ParseIssue { line: self.line, message: message.into() });
    }

    fn check_id(&mut self, id: &str) -> Result<(), String> {
        if id.is_empty() {
            return Err("the ID is empty".into());
        }
        if id.len() > EpanetModel::MAX_ID {
            return Err(format!("the ID \"{id}\" is longer than {} bytes", EpanetModel::MAX_ID));
        }
        Ok(())
    }

    fn add_node(&mut self, id: &str, at: NodeAt) -> Result<(), String> {
        self.check_id(id)?;
        match self.nodes.insert(id.to_owned(), at) {
            None => Ok(()),
            Some(old) => {
                self.nodes.insert(id.to_owned(), old);
                Err(format!("node \"{id}\" is defined twice; the second definition was ignored"))
            }
        }
    }

    fn add_link(&mut self, id: &str, at: LinkAt) -> Result<(), String> {
        self.check_id(id)?;
        match self.links.insert(id.to_owned(), at) {
            None => Ok(()),
            Some(old) => {
                self.links.insert(id.to_owned(), old);
                Err(format!("link \"{id}\" is defined twice; the second definition was ignored"))
            }
        }
    }

    /// Records that define objects or project settings.
    fn record(&mut self, section: Section, toks: &[String], code: &str, comment: &str) -> Result<(), String> {
        let t = Rec(toks);
        let id = t.s(0).to_owned();
        let description = comment.trim_start_matches(';').trim().to_owned();
        match section {
            Section::Junctions => {
                let mut j = Junction { id: id.clone(), description, ..Junction::default() };
                j.elevation = t.n_or(1, 0.0)?;
                let (base, pattern) = (t.n_or(2, 0.0)?, t.id(3));
                if base != 0.0 || !pattern.is_empty() {
                    j.demands.push(Demand { base, pattern, category: String::new() });
                }
                self.add_node(&id, NodeAt::J(self.m.junctions.len()))?;
                self.m.junctions.push(j);
            }
            // The engine reads both sections with one routine: up to three values, or a zero
            // diameter, make a reservoir.
            Section::Reservoirs | Section::Tanks => {
                t.at_least(2)?;
                let tank = toks.len() > 3 && t.n_or(5, 0.0)? > 0.0;
                if !tank {
                    let r = Reservoir {
                        id: id.clone(),
                        description,
                        head: t.n(1)?,
                        head_pattern: if toks.len() == 3 { t.id(2) } else { String::new() },
                        ..Reservoir::default()
                    };
                    self.add_node(&id, NodeAt::R(self.m.reservoirs.len()))?;
                    self.m.reservoirs.push(r);
                    return Ok(());
                }
                let yes_no = |s: &str| if kw(s, "YES") { Some(true) } else if kw(s, "NO") { Some(false) } else { None };
                let mut volume_curve = t.id(7);
                let mut can_overflow = false;
                if toks.len() > 8 {
                    can_overflow = yes_no(t.s(8)).ok_or_else(|| format!("\"{}\" is neither YES nor NO", t.s(8)))?;
                } else if volume_curve.eq_ignore_ascii_case("YES") {
                    // Overflow flag written without the `*` curve placeholder.
                    (volume_curve, can_overflow) = (String::new(), true);
                }
                let tank = Tank {
                    id: id.clone(),
                    description,
                    elevation: t.n(1)?,
                    init_level: t.n(2)?,
                    min_level: t.n(3)?,
                    max_level: t.n(4)?,
                    diameter: t.n(5)?,
                    min_volume: t.n_or(6, 0.0)?,
                    volume_curve,
                    can_overflow,
                    ..Tank::default()
                };
                self.add_node(&id, NodeAt::T(self.m.tanks.len()))?;
                self.m.tanks.push(tank);
            }
            Section::Pipes => {
                t.at_least(6)?;
                let mut p = Pipe {
                    id: id.clone(),
                    start: t.s(1).into(),
                    end: t.s(2).into(),
                    description,
                    length: t.n(3)?,
                    diameter: t.n(4)?,
                    roughness: t.n(5)?,
                    ..Pipe::default()
                };
                let status = |s: &str| {
                    if kw(s, "CV") { Some(PipeStatus::CheckValve) }
                    else if kw(s, "CLOSED") { Some(PipeStatus::Closed) }
                    else if kw(s, "OPEN") { Some(PipeStatus::Open) }
                    else { None }
                };
                // Seventh value: minor loss, or a status in files that omit it.
                match (toks.get(6), toks.get(7)) {
                    (Some(a), None) => match status(a) {
                        Some(s) => p.status = s,
                        None => p.minor_loss = t.n(6)?,
                    },
                    (Some(_), Some(b)) => {
                        p.minor_loss = t.n(6)?;
                        p.status = status(b).ok_or_else(|| format!("\"{b}\" is not a pipe status"))?;
                    }
                    _ => {}
                }
                self.add_link(&id, LinkAt::P(self.m.pipes.len()))?;
                self.m.pipes.push(p);
            }
            Section::Pumps => {
                t.at_least(3)?;
                let mut p = Pump { id: id.clone(), start: t.s(1).into(), end: t.s(2).into(), description, ..Pump::default() };
                let mut k = 3;
                while k + 1 < toks.len() {
                    match t.s(k) {
                        w if kw(w, "POWER") => p.power = Some(t.n(k + 1)?),
                        w if kw(w, "HEAD") => p.head_curve = t.s(k + 1).into(),
                        w if kw(w, "PATT") => p.speed_pattern = t.s(k + 1).into(),
                        w if kw(w, "SPEED") => p.speed = Some(t.n(k + 1)?),
                        w => return Err(format!("\"{w}\" is not a pump property")),
                    }
                    k += 2;
                }
                self.add_link(&id, LinkAt::U(self.m.pumps.len()))?;
                self.m.pumps.push(p);
            }
            Section::Valves => {
                t.at_least(5)?;
                let kind = ValveType::parse(t.s(4)).ok_or_else(|| format!("\"{}\" is not a valve type", t.s(4)))?;
                let mut v = Valve {
                    id: id.clone(),
                    start: t.s(1).into(),
                    end: t.s(2).into(),
                    description,
                    diameter: t.n(3)?,
                    kind,
                    minor_loss: t.n_or(6, 0.0)?,
                    ..Valve::default()
                };
                if kind == ValveType::Gpv {
                    v.curve = t.id(5);
                } else {
                    v.setting = t.n_or(5, 0.0)?;
                    if kind == ValveType::Pcv {
                        v.curve = t.id(7);
                    }
                }
                self.add_link(&id, LinkAt::V(self.m.valves.len()))?;
                self.m.valves.push(v);
            }
            Section::Patterns => {
                let values: Vec<f64> = (1..toks.len()).map(|k| t.n(k)).collect::<Result<_, _>>()?;
                let at = *self.patterns.entry(id.clone()).or_insert_with(|| {
                    let comment = std::mem::take(&mut self.pending_comment);
                    self.m.patterns.push(Pattern { id, comment, multipliers: Vec::new() });
                    self.m.patterns.len() - 1
                });
                self.m.patterns[at].multipliers.extend(values);
            }
            Section::Curves => {
                let point = Point2::new(t.n(1)?, t.n(2)?);
                let at = *self.curves.entry(id.clone()).or_insert_with(|| {
                    let text = std::mem::take(&mut self.pending_comment);
                    let mut curve = Curve { id, kind: CurveType::Generic, comment: text.clone(), points: Vec::new() };
                    // The EPANET editor stores the type as ";PUMP: description".
                    if let Some((word, rest)) = text.split_once(':')
                        && let Some(kind) = CurveType::parse(word)
                    {
                        curve.kind = kind;
                        curve.comment = rest.trim().to_owned();
                    }
                    self.m.curves.push(curve);
                    self.m.curves.len() - 1
                });
                self.m.curves[at].points.push(point);
                // EPANET 2.3 may name the type as a fourth value.
                if let Some(kind) = toks.get(3).and_then(|w| CurveType::ALL.iter().copied().find(|k| kw(k.as_str(), &w[..w.len().min(4)]))) {
                    self.m.curves[at].kind = kind;
                }
            }
            Section::Labels => {
                t.at_least(3)?;
                let at = Point2::new(t.n(0)?, t.n(1)?);
                // Old files leave multi-word labels unquoted.
                let quoted = code.contains('"');
                let (text, anchor) = if quoted { (t.s(2).to_owned(), t.id(3)) } else { (toks[2..].join(" "), String::new()) };
                self.m.add_label(at, text);
                self.m.labels.last_mut().expect("just added").anchor_node = anchor;
            }
            Section::Backdrop => {
                let b = &mut self.m.backdrop;
                match t.s(0) {
                    w if kw(w, "DIME") => {
                        let (x1, y1, x2, y2) = (t.n(1)?, t.n(2)?, t.n(3)?, t.n(4)?);
                        b.dimensions = Some(BBox::new(x1.min(x2), y1.min(y2), x1.max(x2), y1.max(y2)));
                    }
                    w if kw(w, "UNIT") => {
                        b.units = if toks.len() < 2 { MapUnits::None } else {
                            MapUnits::parse(t.s(1)).ok_or_else(|| format!("\"{}\" is not a map unit", t.s(1)))?
                        };
                    }
                    w if kw(w, "FILE") => {
                        b.file = code.trim()[w.len()..].trim().trim_matches('"').to_owned();
                    }
                    w if kw(w, "OFFS") => b.offset = Point2::new(t.n(1)?, t.n(2)?),
                    w => return Err(format!("\"{w}\" is not a backdrop setting")),
                }
            }
            Section::Times => self.time_line(&t)?,
            Section::Options => self.option_line(&t, code.trim())?,
            _ => unreachable!("handled elsewhere"),
        }
        Ok(())
    }

    fn time_line(&mut self, t: &Rec<'_>) -> Result<(), String> {
        t.at_least(2)?;
        let n = t.0.len() - 1;
        let times = &mut self.m.times;
        if kw(t.s(0), "STAT") {
            times.statistic = ReportStatistic::ALL
                .iter()
                .copied()
                .find(|s| kw(t.s(n), &s.as_str()[..3.min(s.as_str().len())]))
                .or(kw(t.s(n), "NO").then_some(ReportStatistic::None))
                .ok_or_else(|| format!("\"{}\" is not a statistic", t.s(n)))?;
            return Ok(());
        }
        let v = parse_time(t.s(n), "")
            .or_else(|| parse_time(t.s(n - 1), t.s(n)))
            .ok_or_else(|| format!("\"{} {}\" is not a time", t.s(n - 1), t.s(n)))?;
        let step = |v: i64| if v > 0 { Some(v) } else { None };
        match (t.s(0), t.s(1)) {
            (a, _) if kw(a, "DURA") => times.duration = v,
            (a, _) if kw(a, "HYDR") => times.hydraulic_step = step(v).unwrap_or(3600),
            (a, _) if kw(a, "QUAL") => times.quality_step = step(v),
            (a, _) if kw(a, "RULE") => times.rule_step = step(v),
            (a, _) if kw(a, "MINI") => {}
            (a, b) if kw(a, "PATT") && kw(b, "TIME") => times.pattern_step = step(v).unwrap_or(3600),
            (a, b) if kw(a, "PATT") && kw(b, "STAR") => times.pattern_start = v,
            (a, b) if kw(a, "REPO") && kw(b, "TIME") => self.report_step = step(v),
            (a, b) if kw(a, "REPO") && kw(b, "STAR") => times.report_start = v,
            (a, _) if kw(a, "STAR") => times.start_clock = v % 86_400,
            (a, b) => return Err(format!("\"{a} {b}\" is not a time setting")),
        }
        Ok(())
    }

    fn option_line(&mut self, t: &Rec<'_>, code: &str) -> Result<(), String> {
        let k = t.s(0);
        let h = &mut self.m.hydraulics;
        // Keywords whose value is the third token.
        let int = |v: f64| v.clamp(0.0, 1e9) as u32;
        match k {
            _ if kw(k, "UNIT") => {
                h.flow_units = match t.s(1) {
                    // `SI` was EPANET 1.x for litres per second.
                    "SI" | "si" => FlowUnit::Lps,
                    u => FlowUnit::parse(u).ok_or_else(|| format!("\"{u}\" is not a flow unit"))?,
                };
            }
            _ if kw(k, "PRESSURE") && kw(t.s(1), "EXP") => h.pressure_exponent = t.n(2)?,
            _ if kw(k, "PRESSURE") => {
                let u = t.s(1);
                h.pressure_units = Some(match u {
                    _ if kw(u, "PSI") => PressureUnit::Psi,
                    _ if kw(u, "KPA") => PressureUnit::Kpa,
                    _ if kw(u, "METERS") || u.eq_ignore_ascii_case("M") => PressureUnit::Meters,
                    _ if kw(u, "BAR") => PressureUnit::Bar,
                    _ if kw(u, "FEET") => PressureUnit::Feet,
                    _ => return Err(format!("\"{u}\" is not a pressure unit")),
                });
            }
            _ if kw(k, "HEADL") => {
                h.headloss = HeadlossFormula::ALL
                    .iter()
                    .copied()
                    .find(|f| kw(t.s(1), f.as_str()))
                    .ok_or_else(|| format!("\"{}\" is not a head loss formula", t.s(1)))?;
            }
            _ if kw(k, "QUAL") => {
                let q = &mut self.m.quality;
                match t.s(1) {
                    w if kw(w, "NONE") => q.analysis = QualityAnalysis::None,
                    w if kw(w, "AGE") => q.analysis = QualityAnalysis::Age,
                    w if kw(w, "TRACE") => {
                        t.at_least(3)?;
                        q.analysis = QualityAnalysis::Trace;
                        q.trace_node = t.s(2).into();
                    }
                    w => {
                        t.at_least(2)?;
                        q.analysis = QualityAnalysis::Chemical;
                        q.chemical_name = w.into();
                        if t.0.len() > 2 {
                            q.chemical_units = t.s(2).into();
                        }
                    }
                }
            }
            _ if kw(k, "UNBA") => {
                if kw(t.s(1), "STOP") {
                    (h.unbalanced, h.unbalanced_trials) = (Unbalanced::Stop, 0);
                } else if kw(t.s(1), "CONT") {
                    (h.unbalanced, h.unbalanced_trials) = (Unbalanced::Continue, int(t.n_or(2, 0.0)?));
                } else {
                    return Err(format!("\"{}\" is neither STOP nor CONTINUE", t.s(1)));
                }
            }
            _ if kw(k, "PATT") => h.default_pattern = t.id(1),
            _ if kw(k, "DEMAND") && kw(t.s(1), "MODEL") => {
                h.demand_model = DemandModel::parse(t.s(2)).ok_or_else(|| format!("\"{}\" is not a demand model", t.s(2)))?;
            }
            _ if kw(k, "DEMAND") => h.demand_multiplier = t.n(2)?,
            _ if kw(k, "BACK") => h.emitter_backflow = !kw(t.s(2), "NO"),
            _ if kw(k, "SPEC") => h.specific_gravity = t.n(2)?,
            _ if kw(k, "EMIT") => h.emitter_exponent = t.n(2)?,
            _ if kw(k, "MINI") => h.minimum_pressure = t.n(2)?,
            _ if kw(k, "REQ") => h.required_pressure = t.n(2)?,
            _ if kw(k, "VISC") => h.viscosity = t.n(1)?,
            _ if kw(k, "TRIAL") => h.trials = int(t.n(1)?),
            _ if kw(k, "ACCU") => h.accuracy = t.n(1)?,
            _ if kw(k, "CHECKFREQ") => h.check_freq = int(t.n(1)?),
            _ if kw(k, "MAXCHECK") => h.max_check = int(t.n(1)?),
            _ if kw(k, "DAMPLIMIT") => h.damp_limit = t.n(1)?,
            _ if kw(k, "HEADERROR") => h.head_error = t.n(1)?,
            _ if kw(k, "FLOWCHANGE") => h.flow_change = t.n(1)?,
            _ if kw(k, "DIFF") => self.m.quality.diffusivity = t.n(1)?,
            _ if kw(k, "TOLER") => self.m.quality.tolerance = t.n(1)?,
            _ => h.extra.push(code.to_owned()),
        }
        Ok(())
    }

    fn report_line(&mut self, toks: &[String], code: &str) {
        let t = Rec(toks);
        let r = &mut self.m.report;
        match t.s(0) {
            w if kw(w, "STATUS") && toks.len() == 2 => r.status = t.s(1).to_ascii_uppercase(),
            w if kw(w, "SUMM") && toks.len() == 2 => r.summary = kw(t.s(1), "YES"),
            w if kw(w, "ENER") && toks.len() == 2 => r.energy = kw(t.s(1), "YES"),
            w if kw(w, "PAGE") && toks.len() == 2 => r.page = parse_num(t.s(1)).unwrap_or(0.0).max(0.0) as u32,
            _ => r.extra.push(code.to_owned()),
        }
    }

    fn node(&self, id: &str) -> Result<NodeAt, String> {
        self.nodes.get(id).copied().ok_or_else(|| format!("node \"{id}\" does not exist"))
    }

    fn link(&self, id: &str) -> Result<LinkAt, String> {
        self.links.get(id).copied().ok_or_else(|| format!("link \"{id}\" does not exist"))
    }

    fn set_status(&mut self, at: LinkAt, status: &str) -> Result<(), String> {
        let open = kw(status, "OPEN");
        let closed = kw(status, "CLOSED");
        let number = if open || closed { None } else {
            Some(parse_num(status).filter(|v| *v >= 0.0).ok_or_else(|| format!("\"{status}\" is not a status or setting"))?)
        };
        match at {
            LinkAt::P(i) => {
                let p = &mut self.m.pipes[i];
                if p.status == PipeStatus::CheckValve {
                    return Err(format!("the status of check valve \"{}\" cannot be set", p.id));
                }
                // The engine treats a pipe setting of 0 as closed and anything else as open.
                p.status = if closed || number == Some(0.0) { PipeStatus::Closed } else { PipeStatus::Open };
            }
            LinkAt::U(i) => {
                self.m.pumps[i].status = match number {
                    Some(v) => PumpStatus::Speed(v),
                    None if closed => PumpStatus::Closed,
                    None => PumpStatus::Open,
                };
            }
            LinkAt::V(i) => {
                let v = &mut self.m.valves[i];
                match number {
                    Some(_) if v.kind == ValveType::Gpv => return Err(format!("GPV \"{}\" has no setting", v.id)),
                    Some(x) => (v.setting, v.status) = (x, ValveStatus::None),
                    None => v.status = if closed { ValveStatus::Closed } else { ValveStatus::Open },
                }
            }
        }
        Ok(())
    }

    fn set_quality(&mut self, at: NodeAt, q: f64) {
        match at {
            NodeAt::J(i) => self.m.junctions[i].initial_quality = q,
            NodeAt::R(i) => self.m.reservoirs[i].initial_quality = q,
            NodeAt::T(i) => self.m.tanks[i].initial_quality = q,
        }
    }

    /// Records that refer to objects by ID.
    fn reference(&mut self, section: Section, toks: &[String], comment: &str) -> Result<(), String> {
        let t = Rec(toks);
        match section {
            Section::Tags => {
                t.at_least(3)?;
                let tag = toks[2..].join(" ");
                if kw(t.s(0), "NODE") {
                    match self.node(t.s(1))? {
                        NodeAt::J(i) => self.m.junctions[i].tag = tag,
                        NodeAt::R(i) => self.m.reservoirs[i].tag = tag,
                        NodeAt::T(i) => self.m.tanks[i].tag = tag,
                    }
                } else {
                    match self.link(t.s(1))? {
                        LinkAt::P(i) => self.m.pipes[i].tag = tag,
                        LinkAt::U(i) => self.m.pumps[i].tag = tag,
                        LinkAt::V(i) => self.m.valves[i].tag = tag,
                    }
                }
            }
            Section::Demands => {
                t.at_least(2)?;
                // A global multiplier, EPANET 1.x: "MULTIPLY 1.5".
                if kw(t.s(0), "MULT") && !self.nodes.contains_key(t.s(0)) {
                    self.m.hydraulics.demand_multiplier = t.n(1)?;
                    return Ok(());
                }
                let d = Demand { base: t.n(1)?, pattern: t.id(2), category: comment.trim_start_matches(';').trim().into() };
                // The engine ignores demands of tanks and reservoirs.
                if let NodeAt::J(i) = self.node(t.s(0))? {
                    let j = &mut self.m.junctions[i];
                    // The first entry replaces the value given in [JUNCTIONS].
                    if self.demand_replaced.insert(i) {
                        j.demands.clear();
                    }
                    j.demands.push(d);
                }
            }
            Section::Status => {
                t.at_least(2)?;
                let status = t.s(toks.len() - 1).to_owned();
                if toks.len() == 2 {
                    let at = self.link(t.s(0))?;
                    self.set_status(at, &status)?;
                } else {
                    let (a, b) = (t.s(0).to_owned(), t.s(1).to_owned());
                    let hits: Vec<LinkAt> = self.links.iter().filter(|(id, _)| in_range(id, &a, &b)).map(|(_, l)| *l).collect();
                    for at in hits {
                        // The engine skips links the setting does not apply to.
                        let _ = self.set_status(at, &status);
                    }
                }
            }
            Section::Energy => {
                t.at_least(3)?;
                let n = toks.len();
                let what = t.s(n - 2);
                if kw(t.s(0), "DEMAN") {
                    self.m.energy.demand_charge = t.n(2)?;
                } else if kw(t.s(0), "GLOB") {
                    match what {
                        w if kw(w, "PRICE") => self.m.energy.global_price = t.last()?,
                        w if kw(w, "PATT") => self.m.energy.price_pattern = t.id(n - 1),
                        w if kw(w, "EFFI") => self.m.energy.global_efficiency = t.last()?,
                        w => return Err(format!("\"{w}\" is not an energy setting")),
                    }
                } else if kw(t.s(0), "PUMP") {
                    let LinkAt::U(i) = self.link(t.s(1))? else { return Err(format!("\"{}\" is not a pump", t.s(1))) };
                    let p = &mut self.m.pumps[i];
                    match what {
                        w if kw(w, "PRICE") => p.energy_price = Some(t.last()?),
                        w if kw(w, "PATT") => p.price_pattern = t.id(n - 1),
                        w if kw(w, "EFFI") => p.efficiency_curve = t.id(n - 1),
                        w => return Err(format!("\"{w}\" is not a pump energy setting")),
                    }
                } else {
                    return Err(format!("\"{}\" is not an energy setting", t.s(0)));
                }
            }
            Section::Emitters => {
                let c = t.n(1)?;
                match self.node(t.s(0))? {
                    NodeAt::J(i) => self.m.junctions[i].emitter = (c != 0.0).then_some(c),
                    _ => return Err(format!("\"{}\" is not a junction and cannot have an emitter", t.s(0))),
                }
            }
            Section::Leakage => {
                let (area, expansion) = (t.n(1)?, t.n(2)?);
                if let LinkAt::P(i) = self.link(t.s(0))? {
                    self.m.pipes[i].leakage = (area != 0.0 || expansion != 0.0).then_some((area, expansion));
                }
            }
            Section::Quality => {
                t.at_least(2)?;
                if toks.len() == 2 {
                    let (at, q) = (self.node(t.s(0))?, t.n(1)?);
                    self.set_quality(at, q);
                } else {
                    let q = t.n(2)?;
                    let hits: Vec<NodeAt> =
                        self.nodes.iter().filter(|(id, _)| in_range(id, t.s(0), t.s(1))).map(|(_, n)| *n).collect();
                    for at in hits {
                        self.set_quality(at, q);
                    }
                }
            }
            Section::Sources => {
                t.at_least(2)?;
                // EPANET 1.x files have no type column.
                let (kind, k) = match SourceType::ALL.iter().copied().find(|s| kw(t.s(1), s.as_str())) {
                    Some(kind) => (kind, 2),
                    None => (SourceType::Concen, 1),
                };
                let source = Some(QualitySource { kind, strength: t.n(k)?, pattern: t.id(k + 1) });
                match self.node(t.s(0))? {
                    NodeAt::J(i) => self.m.junctions[i].source = source,
                    NodeAt::R(i) => self.m.reservoirs[i].source = source,
                    NodeAt::T(i) => self.m.tanks[i].source = source,
                }
            }
            Section::Reactions => {
                t.at_least(3)?;
                let v = t.last()?;
                let r = &mut self.m.reactions;
                match (t.s(0), t.s(1)) {
                    (a, b) if kw(a, "ORDER") && kw(b, "BULK") => r.bulk_order = v,
                    (a, b) if kw(a, "ORDER") && kw(b, "TANK") => r.tank_order = v,
                    (a, b) if kw(a, "ORDER") && kw(b, "WALL") => r.wall_order = v,
                    (a, _) if kw(a, "ROUG") => r.roughness_correlation = v,
                    (a, _) if kw(a, "LIMIT") => r.limiting_potential = v,
                    (a, b) if kw(a, "GLOB") && kw(b, "BULK") => r.global_bulk = v,
                    (a, b) if kw(a, "GLOB") && kw(b, "WALL") => r.global_wall = v,
                    (a, _) if kw(a, "BULK") || kw(a, "WALL") || kw(a, "TANK") => {
                        let (from, to) = (t.s(1), if toks.len() > 3 { t.s(2) } else { t.s(1) });
                        let hit = |id: &str| if toks.len() > 3 { in_range(id, from, to) } else { id == from };
                        let mut found = false;
                        if kw(a, "TANK") {
                            for x in self.m.tanks.iter_mut().filter(|x| hit(&x.id)) {
                                (x.bulk_coeff, found) = (Some(v), true);
                            }
                        } else {
                            for p in self.m.pipes.iter_mut().filter(|p| hit(&p.id)) {
                                *(if kw(a, "BULK") { &mut p.bulk_coeff } else { &mut p.wall_coeff }) = Some(v);
                                found = true;
                            }
                        }
                        if !found {
                            return Err(format!("\"{from}\" does not exist"));
                        }
                    }
                    (a, b) => return Err(format!("\"{a} {b}\" is not a reaction setting")),
                }
            }
            Section::Mixing => {
                t.at_least(2)?;
                let model = MixingModel::parse(t.s(1)).ok_or_else(|| format!("\"{}\" is not a mixing model", t.s(1)))?;
                let NodeAt::T(i) = self.node(t.s(0))? else { return Err(format!("\"{}\" is not a tank", t.s(0))) };
                let fraction = if toks.len() > 2 { Some(t.n(2)?) } else { None };
                self.m.tanks[i].mixing = model;
                self.m.tanks[i].mixing_fraction = fraction.filter(|_| model == MixingModel::TwoCompartment);
            }
            Section::Coordinates => {
                let (x, y) = (t.n(1)?, t.n(2)?);
                match self.node(t.s(0))? {
                    NodeAt::J(i) => (self.m.junctions[i].x, self.m.junctions[i].y) = (x, y),
                    NodeAt::R(i) => (self.m.reservoirs[i].x, self.m.reservoirs[i].y) = (x, y),
                    NodeAt::T(i) => (self.m.tanks[i].x, self.m.tanks[i].y) = (x, y),
                }
            }
            Section::Vertices => {
                let p = Point2::new(t.n(1)?, t.n(2)?);
                match self.link(t.s(0))? {
                    LinkAt::P(i) => self.m.pipes[i].vertices.push(p),
                    LinkAt::U(i) => self.m.pumps[i].vertices.push(p),
                    LinkAt::V(i) => self.m.valves[i].vertices.push(p),
                }
            }
            _ => unreachable!("not a reference section"),
        }
        Ok(())
    }

    fn finish(&mut self, meta: &Collector, prov: &Collector, settings: &Collector) {
        trim_sections(&mut self.m.extra_sections);
        // Like the engine, an absent report step follows the pattern step.
        self.m.times.report_step = self.report_step.unwrap_or(self.m.times.pattern_step);

        // Curve types follow from use; `;PUMP:` comments are only an editor convention.
        let mut kinds: HashMap<&str, CurveType> = HashMap::new();
        for p in &self.m.pumps {
            kinds.insert(&p.head_curve, CurveType::Pump);
            kinds.insert(&p.efficiency_curve, CurveType::Efficiency);
        }
        kinds.extend(self.m.tanks.iter().map(|t| (t.volume_curve.as_str(), CurveType::Volume)));
        for v in &self.m.valves {
            kinds.insert(&v.curve, if v.kind == ValveType::Gpv { CurveType::Headloss } else { CurveType::Valve });
        }
        for c in &mut self.m.curves {
            if let Some(k) = kinds.get(c.id.as_str()) {
                c.kind = *k;
            }
        }

        // Links to missing nodes cannot be drawn, edited or simulated.
        let mut broken = Vec::new();
        for l in self.m.links() {
            for end in [l.start, l.end] {
                if !self.nodes.contains_key(end) {
                    broken.push(format!("{} \"{}\" refers to node \"{end}\", which does not exist", l.kind, l.id));
                }
            }
        }
        for b in broken {
            self.issue(b);
        }

        self.m.defaults = ProjectDefaults::for_units(self.m.hydraulics.flow_units, self.m.hydraulics.headloss);
        match settings.decode() {
            Some(Ok(v)) => {
                self.m.settings = v;
                if let Some(d) = self.m.settings.epanet_defaults.take() {
                    self.m.defaults = d;
                }
            }
            Some(Err(e)) => self.issue(format!("the stored design settings are damaged ({e})")),
            None => {}
        }
        match meta.decode() {
            Some(Ok(v)) => self.m.elevation_metadata = v,
            Some(Err(e)) => self.issue(format!("the stored elevation source details are damaged ({e})")),
            None => {}
        }
        match prov.decode() {
            Some(Ok(v)) => self.m.elevation_provenance = v,
            Some(Err(e)) => self.issue(format!("the stored elevation origins are damaged ({e})")),
            None => {}
        }
    }
}

/// Comments end at the line break; anything else would spill into the next record.
fn comment(text: &str) -> String {
    let t = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.is_empty() { ";".into() } else { format!(";{t}") }
}

/// Coordinates to the micrometre, or 1e-9 degrees worth of digits when small.
fn coord(v: f64) -> String {
    if !v.is_finite() {
        return "0".into();
    }
    let s = if v.abs() < 1000.0 { format!("{v:.9}") } else { format!("{v:.6}") };
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.to_owned() }
}

/// Serialises the model as an EPANET 2.2 / 2.3 `.inp` file.
pub fn write(m: &EpanetModel) -> String {
    let mut s = write_for_engine(m);
    let end = s.rfind("[END]").unwrap_or(s.len());
    let extra: String = m.extra_sections.iter().map(|(name, lines)| format!("[{name}]\n{}\n\n", lines.join("\n"))).collect();
    s.insert_str(end, &extra);
    s
}

/// Without unknown sections, which the engine refuses.
pub fn write_for_engine(m: &EpanetModel) -> String {
    let mut s = String::with_capacity(256 * (m.node_count() + m.link_count()) + 4096);
    macro_rules! ln { ($($a:tt)*) => { writeln!(s, $($a)*).expect("writing to a string") } }
    let n = fmt_num;

    ln!("[TITLE]");
    for l in &m.title {
        // A line starting with '[' would be taken for a section header.
        ln!("{}", l.trim_start_matches('['));
    }
    ln!("\n[JUNCTIONS]\n;ID\tElev\tDemand\tPattern");
    for j in &m.junctions {
        // A single unnamed demand fits here; anything richer goes to [DEMANDS].
        match &j.demands[..] {
            [d] if d.category.is_empty() => {
                ln!(" {}\t{}\t{}\t{}\t{}", j.id, n(j.elevation), n(d.base), d.pattern, comment(&j.description));
            }
            _ => ln!(" {}\t{}\t{}", j.id, n(j.elevation), comment(&j.description)),
        }
    }
    ln!("\n[RESERVOIRS]\n;ID\tHead\tPattern");
    for r in &m.reservoirs {
        ln!(" {}\t{}\t{}\t{}", r.id, n(r.head), r.head_pattern, comment(&r.description));
    }
    ln!("\n[TANKS]\n;ID\tElevation\tInitLevel\tMinLevel\tMaxLevel\tDiameter\tMinVol\tVolCurve\tOverflow");
    for t in &m.tanks {
        let curve = if t.volume_curve.is_empty() && t.can_overflow { "*" } else { &t.volume_curve };
        ln!(
            " {}\t{}\t{}\t{}\t{}\t{}\t{}\t{curve}\t{}\t{}",
            t.id, n(t.elevation), n(t.init_level), n(t.min_level), n(t.max_level), n(t.diameter), n(t.min_volume),
            if t.can_overflow { "YES" } else { "" }, comment(&t.description)
        );
    }
    ln!("\n[PIPES]\n;ID\tNode1\tNode2\tLength\tDiameter\tRoughness\tMinorLoss\tStatus");
    for p in &m.pipes {
        ln!(
            " {}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            p.id, p.start, p.end, n(p.length), n(p.diameter), n(p.roughness), n(p.minor_loss), p.status, comment(&p.description)
        );
    }
    ln!("\n[PUMPS]\n;ID\tNode1\tNode2\tParameters");
    for p in &m.pumps {
        let mut a = String::new();
        if !p.head_curve.is_empty() {
            let _ = write!(a, "HEAD {} ", p.head_curve);
        } else if let Some(v) = p.power {
            let _ = write!(a, "POWER {} ", n(v));
        }
        if let Some(v) = p.speed {
            let _ = write!(a, "SPEED {} ", n(v));
        }
        if !p.speed_pattern.is_empty() {
            let _ = write!(a, "PATTERN {} ", p.speed_pattern);
        }
        ln!(" {}\t{}\t{}\t{}\t{}", p.id, p.start, p.end, a.trim_end(), comment(&p.description));
    }
    ln!("\n[VALVES]\n;ID\tNode1\tNode2\tDiameter\tType\tSetting\tMinorLoss");
    for v in &m.valves {
        let setting = match v.kind {
            // Without the marks the minor loss would be read as the name of the curve.
            ValveType::Gpv if v.curve.is_empty() => "\"\"".to_owned(),
            ValveType::Gpv => v.curve.clone(),
            _ => n(v.setting),
        };
        let curve = if v.kind == ValveType::Pcv { v.curve.as_str() } else { "" };
        ln!(
            " {}\t{}\t{}\t{}\t{}\t{setting}\t{}\t{curve}\t{}",
            v.id, v.start, v.end, n(v.diameter), v.kind, n(v.minor_loss), comment(&v.description)
        );
    }

    ln!("\n[TAGS]");
    let node_tags = m.junctions.iter().map(|x| (&x.id, &x.tag))
        .chain(m.reservoirs.iter().map(|x| (&x.id, &x.tag)))
        .chain(m.tanks.iter().map(|x| (&x.id, &x.tag)));
    for (id, tag) in node_tags.filter(|(_, t)| !t.trim().is_empty()) {
        ln!(" NODE\t{id}\t{}", tag.trim());
    }
    let link_tags = m.pipes.iter().map(|x| (&x.id, &x.tag))
        .chain(m.pumps.iter().map(|x| (&x.id, &x.tag)))
        .chain(m.valves.iter().map(|x| (&x.id, &x.tag)));
    for (id, tag) in link_tags.filter(|(_, t)| !t.trim().is_empty()) {
        ln!(" LINK\t{id}\t{}", tag.trim());
    }

    ln!("\n[DEMANDS]\n;Junction\tDemand\tPattern\tCategory");
    for j in &m.junctions {
        if j.demands.len() > 1 || j.demands.iter().any(|d| !d.category.is_empty()) {
            for d in &j.demands {
                ln!(" {}\t{}\t{}\t{}", j.id, n(d.base), d.pattern, comment(&d.category));
            }
        }
    }

    ln!("\n[STATUS]\n;ID\tStatus/Setting");
    for p in &m.pumps {
        match p.status {
            PumpStatus::Open => {}
            PumpStatus::Closed => ln!(" {}\tClosed", p.id),
            PumpStatus::Speed(v) => ln!(" {}\t{}", p.id, n(v)),
        }
    }
    for v in m.valves.iter().filter(|v| v.status != ValveStatus::None) {
        ln!(" {}\t{}", v.id, v.status);
    }

    ln!("\n[PATTERNS]\n;ID\tMultipliers");
    for p in &m.patterns {
        if !p.comment.is_empty() {
            ln!("{}", comment(&p.comment));
        }
        for row in p.multipliers.chunks(6) {
            ln!(" {}\t{}", p.id, row.iter().map(|v| n(*v)).collect::<Vec<_>>().join("\t"));
        }
        if p.multipliers.is_empty() {
            // The engine rejects references to a pattern without rows.
            ln!(" {}\t1", p.id);
        }
    }
    ln!("\n[CURVES]\n;ID\tX-Value\tY-Value");
    for c in m.curves.iter().filter(|c| !c.points.is_empty()) {
        ln!(";{}: {}", c.kind, comment(&c.comment).trim_start_matches(';'));
        for p in &c.points {
            ln!(" {}\t{}\t{}", c.id, n(p.x), n(p.y));
        }
    }

    ln!("\n[CONTROLS]");
    for c in &m.controls {
        ln!(" {c}");
    }
    ln!("\n[RULES]");
    for r in &m.rules {
        ln!("RULE {}", r.name);
        for l in &r.lines {
            ln!("{l}");
        }
        ln!();
    }

    ln!("\n[ENERGY]\n Global Efficiency\t{}\n Global Price\t{}", n(m.energy.global_efficiency), n(m.energy.global_price));
    if !m.energy.price_pattern.is_empty() {
        ln!(" Global Pattern\t{}", m.energy.price_pattern);
    }
    ln!(" Demand Charge\t{}", n(m.energy.demand_charge));
    for p in &m.pumps {
        if !p.efficiency_curve.is_empty() {
            ln!(" Pump\t{}\tEfficiency\t{}", p.id, p.efficiency_curve);
        }
        if let Some(v) = p.energy_price {
            ln!(" Pump\t{}\tPrice\t{}", p.id, n(v));
        }
        if !p.price_pattern.is_empty() {
            ln!(" Pump\t{}\tPattern\t{}", p.id, p.price_pattern);
        }
    }

    ln!("\n[EMITTERS]\n;Junction\tCoefficient");
    for j in &m.junctions {
        if let Some(c) = j.emitter {
            ln!(" {}\t{}", j.id, n(c));
        }
    }
    if m.pipes.iter().any(|p| p.leakage.is_some()) {
        ln!("\n[LEAKAGE]\n;Pipe\tLeakArea\tExpansion");
        for p in &m.pipes {
            if let Some((a, e)) = p.leakage {
                ln!(" {}\t{}\t{}", p.id, n(a), n(e));
            }
        }
    }

    ln!("\n[QUALITY]\n;Node\tInitQual");
    let quality = m.junctions.iter().map(|x| (&x.id, x.initial_quality))
        .chain(m.reservoirs.iter().map(|x| (&x.id, x.initial_quality)))
        .chain(m.tanks.iter().map(|x| (&x.id, x.initial_quality)));
    for (id, q) in quality.filter(|(_, q)| *q != 0.0) {
        ln!(" {id}\t{}", n(q));
    }
    ln!("\n[SOURCES]\n;Node\tType\tQuality\tPattern");
    let sources = m.junctions.iter().map(|x| (&x.id, &x.source))
        .chain(m.reservoirs.iter().map(|x| (&x.id, &x.source)))
        .chain(m.tanks.iter().map(|x| (&x.id, &x.source)));
    for (id, src) in sources {
        if let Some(q) = src {
            ln!(" {id}\t{}\t{}\t{}", q.kind, n(q.strength), q.pattern);
        }
    }

    ln!("\n[REACTIONS]\n;Type\tPipe/Tank\tCoefficient");
    for p in &m.pipes {
        if let Some(v) = p.bulk_coeff {
            ln!(" Bulk\t{}\t{}", p.id, n(v));
        }
        if let Some(v) = p.wall_coeff {
            ln!(" Wall\t{}\t{}", p.id, n(v));
        }
    }
    for t in &m.tanks {
        if let Some(v) = t.bulk_coeff {
            ln!(" Tank\t{}\t{}", t.id, n(v));
        }
    }
    let r = &m.reactions;
    ln!(" Order Bulk\t{}\n Order Tank\t{}\n Order Wall\t{}", n(r.bulk_order), n(r.tank_order), n(r.wall_order));
    ln!(" Global Bulk\t{}\n Global Wall\t{}", n(r.global_bulk), n(r.global_wall));
    ln!(" Limiting Potential\t{}\n Roughness Correlation\t{}", n(r.limiting_potential), n(r.roughness_correlation));

    ln!("\n[MIXING]\n;Tank\tModel");
    for t in m.tanks.iter().filter(|t| t.mixing != MixingModel::Mixed) {
        ln!(" {}\t{}\t{}", t.id, t.mixing, t.mixing_fraction.map(n).unwrap_or_default());
    }

    let t = &m.times;
    ln!("\n[TIMES]\n Duration\t{}\n Hydraulic Timestep\t{}", format_time(t.duration), format_time(t.hydraulic_step));
    if let Some(q) = t.quality_step {
        ln!(" Quality Timestep\t{}", format_time(q));
    }
    if let Some(q) = t.rule_step {
        ln!(" Rule Timestep\t{}", format_time(q));
    }
    ln!(" Pattern Timestep\t{}\n Pattern Start\t{}", format_time(t.pattern_step), format_time(t.pattern_start));
    ln!(" Report Timestep\t{}\n Report Start\t{}", format_time(t.report_step), format_time(t.report_start));
    ln!(" Start ClockTime\t{}\n Statistic\t{}", format_time(t.start_clock), t.statistic);

    let yes = |b: bool| if b { "Yes" } else { "No" };
    ln!("\n[REPORT]\n Status\t{}\n Summary\t{}\n Energy\t{}\n Page\t{}", m.report.status, yes(m.report.summary), yes(m.report.energy), m.report.page);
    for l in &m.report.extra {
        ln!(" {l}");
    }

    let h = &m.hydraulics;
    ln!("\n[OPTIONS]\n Units\t{}", h.flow_units);
    if let Some(p) = h.pressure_units {
        ln!(" Pressure\t{p}");
    }
    ln!(" Headloss\t{}\n Specific Gravity\t{}\n Viscosity\t{}", h.headloss, n(h.specific_gravity), n(h.viscosity));
    ln!(" Trials\t{}\n Accuracy\t{}\n CHECKFREQ\t{}\n MAXCHECK\t{}", h.trials, n(h.accuracy), h.check_freq, h.max_check);
    ln!(" DAMPLIMIT\t{}", n(h.damp_limit));
    if h.head_error > 0.0 {
        ln!(" HEADERROR\t{}", n(h.head_error));
    }
    if h.flow_change > 0.0 {
        ln!(" FLOWCHANGE\t{}", n(h.flow_change));
    }
    match h.unbalanced {
        Unbalanced::Stop => ln!(" Unbalanced\tStop"),
        Unbalanced::Continue => ln!(" Unbalanced\tContinue {}", h.unbalanced_trials),
    }
    if !h.default_pattern.is_empty() {
        ln!(" Pattern\t{}", h.default_pattern);
    }
    ln!(" Demand Multiplier\t{}\n Emitter Exponent\t{}", n(h.demand_multiplier), n(h.emitter_exponent));
    if !h.emitter_backflow {
        ln!(" Backflow Allowed\tNO");
    }
    // Written in both demand models, so switching to DDA and back keeps the PDA settings.
    // The engine checks the required pressure against the minimum, which therefore comes first.
    ln!(" Demand Model\t{}\n Minimum Pressure\t{}\n Required Pressure\t{}", h.demand_model, n(h.minimum_pressure), n(h.required_pressure));
    ln!(" Pressure Exponent\t{}", n(h.pressure_exponent));
    let q = &m.quality;
    match q.analysis {
        QualityAnalysis::None => ln!(" Quality\tNone"),
        QualityAnalysis::Age => ln!(" Quality\tAge"),
        QualityAnalysis::Trace => ln!(" Quality\tTrace {}", q.trace_node),
        QualityAnalysis::Chemical => {
            let name = if q.chemical_name.trim().is_empty() { "Chemical" } else { q.chemical_name.trim() };
            ln!(" Quality\t{} {}", name.replace(' ', "_"), q.chemical_units);
        }
    }
    ln!(" Diffusivity\t{}\n Tolerance\t{}", n(q.diffusivity), n(q.tolerance));
    for l in &h.extra {
        ln!(" {l}");
    }

    ln!("\n[COORDINATES]\n;Node\tX-Coord\tY-Coord");
    for v in m.nodes() {
        ln!(" {}\t{}\t{}", v.id, coord(v.pos.x), coord(v.pos.y));
    }
    ln!("\n[VERTICES]\n;Link\tX-Coord\tY-Coord");
    for l in m.links() {
        for p in l.vertices {
            ln!(" {}\t{}\t{}", l.id, coord(p.x), coord(p.y));
        }
    }
    ln!("\n[LABELS]\n;X-Coord\tY-Coord\tLabel & Anchor Node");
    for l in &m.labels {
        ln!(" {}\t{}\t\"{}\"\t{}", coord(l.x), coord(l.y), l.text.replace(['"', '\n', '\r'], " "), l.anchor_node);
    }
    let b = &m.backdrop;
    ln!("\n[BACKDROP]");
    if let Some(d) = b.dimensions {
        ln!(" DIMENSIONS\t{}\t{}\t{}\t{}", coord(d.min_x), coord(d.min_y), coord(d.max_x), coord(d.max_y));
    }
    ln!(" UNITS\t{}\n FILE\t{}\n OFFSET\t{}\t{}", b.units, b.file, coord(b.offset.x), coord(b.offset.y));

    s.push('\n');
    if m.elevation_metadata != Default::default() {
        comments::encode(comments::META, &m.elevation_metadata, &mut s);
    }
    let usual = ProjectDefaults::for_units(m.hydraulics.flow_units, m.hydraulics.headloss);
    let epanet_defaults = (m.defaults != usual).then(|| m.defaults.clone());
    let settings = project::ProjectSettings { epanet_defaults, ..m.settings.clone() };
    if settings != Default::default() {
        comments::encode(project::COMMENT_PREFIX, &settings, &mut s);
    }
    comments::encode_provenance(&m.elevation_provenance, &mut s);
    s.push_str("[END]\n");
    s
}
