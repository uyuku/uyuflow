//! Reader for ASCII DXF: layers, blocks and the entities that can describe a network.
//!
//! Curves stay exact here and are turned into chords by [`flatten`], because the tolerance is known
//! only when the drawing unit is.

use std::collections::{BTreeMap, HashMap};

use super::{GisError, Result};
use crate::cancel::Job;
use crate::util::{decode_text, parse_num};

pub(crate) type P3 = [f64; 3];

/// Coordinates beyond this are damage.
const LIMIT: f64 = 1e12;
/// Unreadable lines after which the file is refused.
const MAX_BAD_LINES: usize = 100;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Geo {
    /// Straight and circular segments; the bulge belongs to the segment that starts at the vertex.
    Path {
        points: Vec<(P3, f64)>,
        closed: bool,
    },
    /// Circle or ellipse: centre, two half axes, start and end parameter in radians.
    Arc {
        center: P3,
        u: P3,
        v: P3,
        from: f64,
        to: f64,
    },
    Spline {
        degree: usize,
        knots: Vec<f64>,
        points: Vec<P3>,
        weights: Vec<f64>,
    },
    Point(P3),
    Text {
        at: P3,
        text: String,
    },
    Insert {
        at: P3,
        block: String,
        axes: [P3; 3],
        columns: u32,
        rows: u32,
        step: (f64, f64),
        attributes: Vec<(String, String)>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Entity {
    pub layer: String,
    pub geo: Geo,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Block {
    pub base: P3,
    pub entities: Vec<Entity>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Drawing {
    /// `AC1015` etc.; empty for very old files.
    pub version: String,
    /// `$INSUNITS`.
    pub units: Option<i32>,
    /// Layer name → visible.
    pub layers: BTreeMap<String, bool>,
    /// Names are folded to upper case.
    pub blocks: HashMap<String, Block>,
    pub entities: Vec<Entity>,
    /// Entity type or reason → count.
    pub skipped: BTreeMap<String, usize>,
    pub warnings: Vec<String>,
}

fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// `a + b * k`
pub(crate) fn add(a: P3, b: P3, k: f64) -> P3 {
    [a[0] + b[0] * k, a[1] + b[1] * k, a[2] + b[2] * k]
}

fn cross(a: P3, b: P3) -> P3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn norm(a: P3) -> f64 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

fn unit(a: P3) -> P3 {
    let n = norm(a);
    if n > 0.0 { a.map(|v| v / n) } else { a }
}

/// Axes of an object coordinate system ("arbitrary axis algorithm" of the DXF reference).
fn ocs(n: P3) -> [P3; 3] {
    let n = unit(n);
    if norm(n) == 0.0 || n == [0.0, 0.0, 1.0] {
        return [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    }
    let near_z = n[0].abs() < 1.0 / 64.0 && n[1].abs() < 1.0 / 64.0;
    let x = unit(cross(if near_z { [0.0, 1.0, 0.0] } else { [0.0, 0.0, 1.0] }, n));
    [x, unit(cross(n, x)), n]
}

pub(crate) fn apply(axes: &[P3; 3], p: P3) -> P3 {
    add(add(axes[0].map(|v| v * p[0]), axes[1], p[1]), axes[2], p[2])
}

/// Pairs of group code and value.
struct Groups<'a> {
    lines: std::str::Split<'a, char>,
    /// Value of the last pair, to find the rhythm again after damage.
    previous: &'a str,
    number: usize,
    bad: usize,
    first_bad: usize,
    ended: bool,
}

impl<'a> Groups<'a> {
    fn line(&mut self) -> Option<&'a str> {
        let l = self.lines.next()?;
        self.number += 1;
        Some(l.strip_suffix('\r').unwrap_or(l))
    }

    fn next(&mut self) -> Option<(i32, &'a str)> {
        loop {
            let line = self.line()?;
            if let Ok(code) = line.trim().parse() {
                self.previous = self.line()?;
                return Some((code, self.previous));
            }
            // The last line end leaves one empty piece. Anything else means that a line was lost:
            // this is a value, and its code was mistaken for the value before.
            if line.trim().is_empty() && self.lines.clone().next().is_none() {
                return None;
            }
            self.bad += 1;
            self.first_bad = if self.first_bad == 0 { self.number } else { self.first_bad };
            if let Ok(code) = std::mem::take(&mut self.previous).trim().parse() {
                return Some((code, line));
            }
        }
    }
}

/// The groups of one entity.
#[derive(Default)]
struct Raw<'a> {
    kind: &'a str,
    groups: Vec<(i32, &'a str)>,
}

impl Raw<'_> {
    fn text(&self, code: i32) -> Option<&str> {
        self.groups.iter().find(|g| g.0 == code).map(|g| g.1)
    }

    fn num(&self, code: i32) -> Option<f64> {
        self.text(code).and_then(parse_num).filter(|v| v.abs() <= LIMIT)
    }

    fn int(&self, code: i32) -> i64 {
        self.text(code).and_then(|s| s.trim().parse().ok()).unwrap_or(0)
    }

    /// Point with x at `code`, y at `code + 10`, z at `code + 20`. `None` without valid x and y.
    fn point(&self, code: i32) -> Option<P3> {
        Some([self.num(code)?, self.num(code + 10)?, self.num(code + 20).unwrap_or(0.0)])
    }

    /// Repeated points; the x value opens each one. `None` when a coordinate is unreadable.
    fn points(&self, code: i32) -> Option<Vec<P3>> {
        let mut out: Vec<P3> = Vec::new();
        for (c, v) in &self.groups {
            let axis = match c - code {
                0 => 0,
                10 => 1,
                20 => 2,
                _ => continue,
            };
            let v = parse_num(v).filter(|v| v.abs() <= LIMIT)?;
            if axis == 0 {
                out.push([v, 0.0, 0.0]);
            } else if let Some(p) = out.last_mut() {
                p[axis] = v;
            }
        }
        Some(out)
    }

    fn numbers(&self, code: i32) -> Vec<f64> {
        self.groups.iter().filter(|g| g.0 == code).filter_map(|g| parse_num(g.1)).collect()
    }

    fn axes(&self) -> [P3; 3] {
        ocs([self.num(210).unwrap_or(0.0), self.num(220).unwrap_or(0.0), self.num(230).unwrap_or(1.0)])
    }

    fn layer(&self) -> String {
        self.text(8).map_or_else(|| "0".to_owned(), name)
    }
}

/// Layer, block or attribute name. Files older than 2007 write letters outside their code page as
/// `\U+0130`.
fn name(s: &str) -> String {
    let mut parts = s.trim().split("\\U+");
    let mut out = parts.next().unwrap_or_default().to_owned();
    for p in parts {
        match p.get(..4).and_then(|h| u32::from_str_radix(h, 16).ok()).and_then(char::from_u32) {
            Some(c) => out.extend([c.to_string().as_str(), &p[4..]]),
            None => out.extend(["\\U+", p]),
        }
    }
    out
}

/// Plain text of a TEXT or MTEXT value: `%%` codes, `\U+` escapes and formatting removed.
pub(crate) fn plain_text(s: &str, multiline: bool) -> String {
    let mut out = String::with_capacity(s.len());
    let mut c = s.chars().peekable();
    while let Some(ch) = c.next() {
        match ch {
            '%' if c.peek() == Some(&'%') => {
                c.next();
                match c.next() {
                    Some('c' | 'C') => out.push('Ø'),
                    Some('d' | 'D') => out.push('°'),
                    Some('p' | 'P') => out.push('±'),
                    Some('%') => out.push('%'),
                    Some(d) if d.is_ascii_digit() => {
                        let mut code = d.to_digit(10).unwrap_or(0);
                        for _ in 0..2 {
                            if let Some(d) = c.peek().and_then(|d| d.to_digit(10)) {
                                code = code * 10 + d;
                                c.next();
                            }
                        }
                        out.extend(char::from_u32(code));
                    }
                    // Underline, overline and strike-through switches.
                    _ => {}
                }
            }
            '\\' => match c.next() {
                Some('U') if c.peek() == Some(&'+') => {
                    c.next();
                    let hex: String = c.by_ref().take(4).collect();
                    out.extend(u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32));
                }
                Some(e) if !multiline => out.extend(['\\', e]),
                Some('P' | 'N' | 'X') => out.push('\n'),
                Some('~') => out.push(' '),
                Some(e @ ('\\' | '{' | '}')) => out.push(e),
                Some('S') => {
                    let stacked: String = c.by_ref().take_while(|c| *c != ';').collect();
                    out.push_str(&stacked.replace(['^', '#'], "/"));
                }
                Some('A' | 'C' | 'c' | 'F' | 'f' | 'H' | 'Q' | 'T' | 'W' | 'p') => {
                    while c.next().is_some_and(|c| c != ';') {}
                }
                _ => {}
            },
            '{' | '}' if multiline => {}
            '^' if multiline && matches!(c.peek(), Some('I' | 'J' | 'M')) => {
                out.push(if c.next() == Some('I') { ' ' } else { '\n' })
            }
            ch => out.push(ch),
        }
    }
    out.trim().to_owned()
}

struct Reader<'a> {
    groups: Groups<'a>,
    /// Group code 0 that ended the previous entity.
    pending: Option<&'a str>,
    d: Drawing,
}

pub(crate) fn parse(bytes: &[u8], job: &Job) -> Result<Drawing> {
    if bytes.iter().all(u8::is_ascii_whitespace) {
        return Err(GisError::Empty("The file is empty.".into()));
    }
    if bytes.starts_with(b"AutoCAD Binary DXF") {
        return Err(GisError::Unsupported(
            "This is a binary DXF file. Save the drawing as ASCII DXF in your CAD program.".into(),
        ));
    }
    if bytes.starts_with(b"AC10") || bytes.starts_with(b"AC1.") {
        return Err(GisError::Unsupported("This is a DWG drawing. Save it as ASCII DXF in your CAD program.".into()));
    }
    let text = decode_text(bytes);
    let split = if text.contains('\n') { '\n' } else { '\r' };
    let groups = Groups { lines: text.split(split), previous: "", number: 0, bad: 0, first_bad: 0, ended: false };
    let mut r = Reader { groups, pending: None, d: Drawing::default() };
    let mut sections = 0;
    while let Some((code, value)) = r.next() {
        if r.groups.bad > MAX_BAD_LINES || (sections == 0 && r.groups.number > 2000) {
            break;
        }
        match (code, value.trim()) {
            (0, "SECTION") => {
                sections += 1;
                match r.next() {
                    Some((2, name)) => match name.trim() {
                        "HEADER" => r.header(),
                        "TABLES" => r.tables(),
                        "BLOCKS" => r.blocks(job)?,
                        "ENTITIES" => {
                            let e = r.entities("ENDSEC", job, bytes.len())?;
                            r.d.entities.extend(e);
                        }
                        _ => {}
                    },
                    other => r.pending = other.filter(|g| g.0 == 0).map(|g| g.1),
                }
            }
            (0, "EOF") => {
                r.groups.ended = true;
                break;
            }
            _ => {}
        }
    }
    let Reader { groups, mut d, .. } = r;
    if sections == 0 {
        return Err(GisError::Invalid("This is not a DXF file.".into()));
    }
    if groups.bad > MAX_BAD_LINES {
        return Err(GisError::Invalid(format!(
            "The DXF file is damaged, first at line {}. Export it again.",
            groups.first_bad
        )));
    }
    if groups.bad > 0 {
        d.warnings.push(format!(
            "{} unreadable lines were passed over, first at line {}. Check the drawing for missing parts.",
            groups.bad, groups.first_bad
        ));
    }
    if !groups.ended {
        d.warnings.push("The file has no end mark, so it is probably cut off. The last objects may be missing.".into());
    }
    Ok(d)
}

impl<'a> Reader<'a> {
    fn next(&mut self) -> Option<(i32, &'a str)> {
        match self.pending.take() {
            Some(v) => Some((0, v)),
            None => self.groups.next(),
        }
    }

    fn header(&mut self) {
        let mut variable = "";
        while let Some((code, value)) = self.next() {
            match code {
                0 => {
                    self.pending = Some(value);
                    return;
                }
                9 => variable = value.trim(),
                1 if variable == "$ACADVER" => self.d.version = value.trim().to_owned(),
                70 if variable == "$INSUNITS" => self.d.units = value.trim().parse().ok(),
                3 if variable == "$DWGCODEPAGE" => {
                    // From release 2007 (AC1021) on, text is UTF-8 whatever this says.
                    let page = value.trim().to_ascii_uppercase();
                    if self.d.version.as_str() < "AC1021"
                        && !matches!(page.as_str(), "ANSI_1254" | "ANSI_1252" | "ASCII" | "DOS850" | "")
                    {
                        self.d.warnings.push(format!(
                            "The drawing uses code page {page}; letters outside A–Z in names may be wrong."
                        ));
                    }
                }
                _ => {}
            }
        }
    }

    fn tables(&mut self) {
        while let Some((code, value)) = self.next() {
            match (code, value.trim()) {
                (0, "ENDSEC" | "EOF") => {
                    self.pending = Some(value);
                    return;
                }
                (0, "LAYER") => {
                    let e = self.collect("LAYER");
                    if let Some(name) = e.text(2) {
                        // Negative colour = switched off, bit 1 = frozen.
                        self.d.layers.insert(self::name(name), e.int(62) >= 0 && e.int(70) & 1 == 0);
                    }
                }
                _ => {}
            }
        }
    }

    fn collect(&mut self, kind: &'a str) -> Raw<'a> {
        let mut e = Raw { kind, groups: Vec::new() };
        let mut embedded = false;
        while let Some((code, value)) = self.next() {
            if code == 0 {
                self.pending = Some(value);
                break;
            }
            // 101 opens an embedded copy of the entity whose codes would override the real ones;
            // 1000 and above is application data.
            embedded |= code == 101;
            if !embedded && code < 1000 {
                e.groups.push((code, value));
            }
        }
        e
    }

    fn blocks(&mut self, job: &Job) -> Result<()> {
        while let Some((code, value)) = self.next() {
            match (code, value.trim()) {
                (0, "ENDSEC" | "EOF") => {
                    self.pending = Some(value);
                    return Ok(());
                }
                (0, "BLOCK") => {
                    let head = self.collect("BLOCK");
                    let name = name(head.text(2).unwrap_or_default()).to_uppercase();
                    let entities = self.entities("ENDBLK", job, 0)?;
                    // Paper space layouts are stored as blocks too.
                    if !name.starts_with("*PAPER_SPACE") {
                        self.d.blocks.insert(name, Block { base: head.point(10).unwrap_or_default(), entities });
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn skip(&mut self, what: &str) {
        *self.d.skipped.entry(what.to_owned()).or_default() += 1;
    }

    fn entities(&mut self, end: &str, job: &Job, size: usize) -> Result<Vec<Entity>> {
        let mut out = Vec::new();
        let mut n = 0usize;
        while let Some((code, value)) = self.next() {
            if code != 0 {
                continue;
            }
            let kind = value.trim();
            if kind == end || matches!(kind, "ENDSEC" | "EOF" | "SECTION") {
                // ENDBLK is consumed here; section marks are left for the caller.
                if kind != "ENDBLK" && (end == "ENDBLK" || kind != "ENDSEC") {
                    self.pending = Some(value);
                }
                break;
            }
            n += 1;
            if n.is_multiple_of(4096) {
                if job.is_cancelled() {
                    return Err(GisError::Cancelled);
                }
                if size > 0 {
                    // A line holds about ten bytes.
                    job.set_progress((self.groups.number as f64 * 10.0 / size as f64).min(0.95));
                }
            }
            let e = self.collect(kind);
            let children = match kind {
                "POLYLINE" => self.children("VERTEX"),
                "INSERT" if e.int(66) == 1 => self.children("ATTRIB"),
                _ => Vec::new(),
            };
            if e.int(67) == 1 {
                self.skip("objects in paper space");
            } else if e.int(60) == 1 {
                self.skip("hidden objects");
            } else {
                match entity(&e, &children) {
                    Ok(Some(geo)) => out.push(Entity { layer: e.layer(), geo }),
                    Ok(None) => {}
                    Err(reason) => self.skip(&reason),
                }
            }
        }
        Ok(out)
    }

    /// Sub-entities up to SEQEND.
    fn children(&mut self, kind: &str) -> Vec<Raw<'a>> {
        let mut out = Vec::new();
        while let Some((0, v)) = self.next() {
            match v.trim() {
                k if k == kind => out.push(self.collect(k)),
                "SEQEND" => {
                    self.collect("SEQEND");
                    break;
                }
                // The end mark is missing: hand the entity back.
                _ => {
                    self.pending = Some(v);
                    break;
                }
            }
        }
        out
    }
}

/// `Ok(None)` = nothing to draw and nothing to report.
fn entity(e: &Raw, children: &[Raw]) -> std::result::Result<Option<Geo>, String> {
    let damaged = || format!("damaged {} objects", e.kind);
    let geo = match e.kind {
        "LINE" => {
            let (a, b) = e.point(10).zip(e.point(11)).ok_or_else(damaged)?;
            Geo::Path { points: vec![(a, 0.0), (b, 0.0)], closed: false }
        }
        "LWPOLYLINE" => {
            let (axes, z) = (e.axes(), e.num(38).unwrap_or(0.0));
            let mirrored = axes[2][2] < 0.0;
            let mut points: Vec<(P3, f64)> = Vec::new();
            for (code, v) in &e.groups {
                match code {
                    10 | 20 | 42 => {
                        let v = parse_num(v).filter(|v| v.abs() <= LIMIT).ok_or_else(damaged)?;
                        if *code == 10 {
                            points.push(([v, 0.0, z], 0.0));
                        } else if let Some(p) = points.last_mut() {
                            if *code == 20 { p.0[1] = v } else { p.1 = v }
                        }
                    }
                    _ => {}
                }
            }
            points.iter_mut().for_each(|(p, b)| {
                *p = apply(&axes, *p);
                *b = if mirrored { -*b } else { *b };
            });
            Geo::Path { points, closed: e.int(70) & 1 != 0 }
        }
        "POLYLINE" => {
            let flags = e.int(70);
            if flags & (16 | 64) != 0 {
                return Err("surface meshes".into());
            }
            let is_3d = flags & 8 != 0;
            let (axes, z) = (e.axes(), e.num(30).unwrap_or(0.0));
            let mut points = Vec::with_capacity(children.len());
            // Bit 16 marks control points of a fitted curve, which are not on the line.
            for v in children.iter().filter(|v| v.int(70) & 16 == 0) {
                let p = v.point(10).ok_or_else(damaged)?;
                let bulge = v.num(42).unwrap_or(0.0);
                points.push(if is_3d {
                    (p, 0.0)
                } else {
                    (apply(&axes, [p[0], p[1], z]), if axes[2][2] < 0.0 { -bulge } else { bulge })
                });
            }
            Geo::Path { points, closed: flags & 1 != 0 }
        }
        "ARC" | "CIRCLE" => {
            let (c, r) = e.point(10).zip(e.num(40).filter(|r| *r > 0.0)).ok_or_else(damaged)?;
            let axes = e.axes();
            let (from, mut to) = if e.kind == "CIRCLE" {
                (0.0, std::f64::consts::TAU)
            } else {
                let (a, b) = e.num(50).zip(e.num(51)).ok_or_else(damaged)?;
                (a.to_radians(), b.to_radians())
            };
            if to <= from {
                to += std::f64::consts::TAU;
            }
            Geo::Arc { center: apply(&axes, c), u: axes[0].map(|v| v * r), v: axes[1].map(|v| v * r), from, to }
        }
        "ELLIPSE" => {
            let (c, major) = e.point(10).zip(e.point(11)).ok_or_else(damaged)?;
            let ratio = e.num(40).filter(|r| *r > 0.0).ok_or_else(damaged)?;
            let normal = e.axes()[2];
            let (from, mut to) = (e.num(41).unwrap_or(0.0), e.num(42).unwrap_or(std::f64::consts::TAU));
            if to <= from {
                to += std::f64::consts::TAU;
            }
            Geo::Arc { center: c, u: major, v: cross(normal, major).map(|v| v * ratio), from, to }
        }
        "SPLINE" => {
            let (points, fit) = e.points(10).zip(e.points(11)).ok_or_else(damaged)?;
            let degree = usize::try_from(e.int(71)).unwrap_or(0);
            let (knots, mut weights) = (e.numbers(40), e.numbers(41));
            if weights.len() != points.len() || weights.iter().any(|w| *w <= 0.0) {
                weights = vec![1.0; points.len()];
            }
            let sound = (1..=15).contains(&degree)
                && points.len() > degree
                && knots.len() == points.len() + degree + 1
                && knots.windows(2).all(|k| k[0] <= k[1])
                && knots[degree] < knots[points.len()];
            if sound {
                Geo::Spline { degree, knots, points, weights }
            } else if fit.len() >= 2 {
                Geo::Path { points: fit.into_iter().map(|p| (p, 0.0)).collect(), closed: e.int(70) & 1 != 0 }
            } else {
                return Err(damaged());
            }
        }
        "POINT" => Geo::Point(e.point(10).ok_or_else(damaged)?),
        "TEXT" => {
            // Aligned text is placed by its second point.
            let aligned = e.int(72) != 0 || e.int(73) != 0;
            let at = e.point(11).filter(|_| aligned).or_else(|| e.point(10)).ok_or_else(damaged)?;
            Geo::Text { at: apply(&e.axes(), at), text: plain_text(e.text(1).unwrap_or_default(), false) }
        }
        "MTEXT" => {
            // Long text comes in chunks of 250 characters: code 3 in order, code 1 last.
            let text: String =
                e.groups.iter().filter(|g| g.0 == 3).chain(e.groups.iter().filter(|g| g.0 == 1)).map(|g| g.1).collect();
            Geo::Text { at: e.point(10).ok_or_else(damaged)?, text: plain_text(&text, true) }
        }
        "INSERT" => {
            let ocs = e.axes();
            let scale = [41, 42, 43].map(|c| e.num(c).filter(|s| *s != 0.0).unwrap_or(1.0));
            let (s, c) = e.num(50).unwrap_or(0.0).to_radians().sin_cos();
            let count = |code| u32::try_from(e.int(code)).unwrap_or(1).clamp(1, 1000);
            Geo::Insert {
                at: apply(&ocs, e.point(10).ok_or_else(damaged)?),
                block: name(e.text(2).unwrap_or_default()).to_uppercase(),
                axes: [
                    apply(&ocs, [c * scale[0], s * scale[0], 0.0]),
                    apply(&ocs, [-s * scale[1], c * scale[1], 0.0]),
                    ocs[2].map(|v| v * scale[2]),
                ],
                columns: count(70),
                rows: count(71),
                step: (e.num(44).unwrap_or(0.0) / scale[0], e.num(45).unwrap_or(0.0) / scale[1]),
                attributes: children
                    .iter()
                    .filter_map(|a| Some((name(a.text(2)?), plain_text(a.text(1)?, false))))
                    .filter(|(_, v)| !v.is_empty())
                    .collect(),
            }
        }
        "SEQEND" | "VERTEX" | "ATTRIB" | "ATTDEF" | "VIEWPORT" => return Ok(None),
        k if k.starts_with("ACAD_PROXY") || k.starts_with("AECC") => {
            return Err("objects of add-on programs (explode them in your CAD program)".into());
        }
        k => return Err(format!("{k} objects")),
    };
    if let Geo::Path { points, .. } = &geo
        && points.len() < 2
    {
        return Err("lines with fewer than two points".into());
    }
    Ok(Some(geo))
}

/// Points of a line entity with chords no farther than `tolerance` from the curve, and whether it
/// is closed (the first point is then not repeated). `None` for points, texts and inserts.
pub(crate) fn flatten(geo: &Geo, tolerance: f64) -> Option<(Vec<P3>, bool)> {
    let steps = |radius: f64, angle: f64| {
        let half = (1.0 - (tolerance / radius).min(0.05)).acos();
        ((angle.abs() / (2.0 * half)).ceil()).clamp(1.0, 720.0) as usize
    };
    match geo {
        Geo::Path { points, closed } => {
            let mut out = Vec::with_capacity(points.len());
            for (i, (a, bulge)) in points.iter().enumerate() {
                out.push(*a);
                let last = i + 1 == points.len();
                if *bulge == 0.0 || (last && !closed) {
                    continue;
                }
                let b = points[(i + 1) % points.len()].0;
                let chord = sub(b, *a);
                let c = (chord[0] * chord[0] + chord[1] * chord[1]).sqrt();
                // bulge = tan(angle / 4), positive to the left of the chord direction.
                let angle = 4.0 * bulge.atan();
                let radius = c * (1.0 + bulge * bulge) / (4.0 * bulge.abs());
                if c <= 0.0 || !radius.is_finite() {
                    continue;
                }
                let offset = (1.0 - bulge * bulge) / (4.0 * bulge);
                let center = [(a[0] + b[0]) / 2.0 - chord[1] * offset, (a[1] + b[1]) / 2.0 + chord[0] * offset];
                let start = (a[1] - center[1]).atan2(a[0] - center[0]);
                let n = steps(radius, angle);
                out.extend((1..n).map(|k| {
                    let t = k as f64 / n as f64;
                    let (s, c) = (start + angle * t).sin_cos();
                    [center[0] + radius * c, center[1] + radius * s, a[2] + chord[2] * t]
                }));
            }
            let same = |a: P3, b: P3| norm(sub(a, b)) <= 1e-9 * (1.0 + norm(a));
            let mut ring = *closed;
            if out.len() > 2 && same(out[0], out[out.len() - 1]) {
                out.pop();
                ring = true;
            }
            Some((out, ring))
        }
        Geo::Arc { center, u, v, from, to } => {
            let n = steps(norm(*u).max(norm(*v)), to - from).max(2);
            let full = (to - from) > std::f64::consts::TAU - 1e-9;
            let at = |k: usize| {
                let (s, c) = (from + (to - from) * k as f64 / n as f64).sin_cos();
                add(add(*center, *u, c), *v, s)
            };
            Some(((0..n + usize::from(!full)).map(at).collect(), full))
        }
        Geo::Spline { degree, knots, points, weights } => {
            let at = |t: f64| de_boor(*degree, knots, points, weights, t);
            let mut out = vec![at(knots[*degree])];
            for k in knots[*degree..=points.len()].windows(2).filter(|k| k[1] > k[0]) {
                // Halving a cubic segment can hide an inflection in the middle, so start with four parts.
                for i in 0..4 {
                    let t = |j: usize| k[0] + (k[1] - k[0]) * j as f64 / 4.0;
                    chords(&at, (t(i), at(t(i))), (t(i + 1), at(t(i + 1))), tolerance, 8, &mut out);
                }
            }
            let closed = out.len() > 3 && norm(sub(out[0], out[out.len() - 1])) <= 1e-9 * (1.0 + norm(out[0]));
            if closed {
                out.pop();
            }
            Some((out, closed))
        }
        Geo::Point(_) | Geo::Text { .. } | Geo::Insert { .. } => None,
    }
}

fn chords(at: &impl Fn(f64) -> P3, a: (f64, P3), b: (f64, P3), tolerance: f64, depth: u8, out: &mut Vec<P3>) {
    let t = (a.0 + b.0) / 2.0;
    let mid = at(t);
    if depth > 0 && norm(sub(mid, add(a.1, sub(b.1, a.1), 0.5))) > tolerance {
        chords(at, a, (t, mid), tolerance, depth - 1, out);
        chords(at, (t, mid), b, tolerance, depth - 1, out);
    } else {
        out.push(b.1);
    }
}

fn de_boor(p: usize, knots: &[f64], points: &[P3], weights: &[f64], t: f64) -> P3 {
    let last = points.len() - 1;
    let k = (knots.partition_point(|k| *k <= t).max(1) - 1).clamp(p, last);
    let mut d: Vec<[f64; 4]> = (k - p..=k)
        .map(|i| {
            let w = weights[i];
            [points[i][0] * w, points[i][1] * w, points[i][2] * w, w]
        })
        .collect();
    for r in 1..=p {
        for j in (r..=p).rev() {
            let i = j + k - p;
            let span = knots[i + p + 1 - r] - knots[i];
            let a = if span > 0.0 { (t - knots[i]) / span } else { 0.0 };
            d[j] = std::array::from_fn(|c| (1.0 - a) * d[j - 1][c] + a * d[j][c]);
        }
    }
    let w = d[p][3];
    [d[p][0] / w, d[p][1] / w, d[p][2] / w]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(geo: &Geo, tol: f64) -> Vec<P3> {
        flatten(geo, tol).unwrap().0
    }

    #[test]
    fn bulge_is_a_half_circle() {
        // Bulge 1 from (0,0) to (2,0) runs below the chord, counter-clockwise around (1,0).
        let g = Geo::Path { points: vec![([0.0; 3], 1.0), ([2.0, 0.0, 0.0], 0.0)], closed: false };
        let p = path(&g, 0.001);
        assert!(p.len() > 20);
        assert!(p.iter().all(|p| (((p[0] - 1.0).powi(2) + p[1] * p[1]).sqrt() - 1.0).abs() < 1e-12 && p[1] < 1e-12));
        // A quarter circle has the bulge tan(22.5°).
        let g = Geo::Path {
            points: vec![([1.0, 0.0, 0.0], (std::f64::consts::PI / 8.0).tan()), ([0.0, 1.0, 0.0], 0.0)],
            closed: false,
        };
        assert!(path(&g, 0.001).iter().all(|p| ((p[0] * p[0] + p[1] * p[1]).sqrt() - 1.0).abs() < 1e-12));
    }

    #[test]
    fn rational_quadratic_spline_is_an_exact_circle_arc() {
        let g = Geo::Spline {
            degree: 2,
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            points: vec![[10.0, 0.0, 0.0], [10.0, 10.0, 0.0], [0.0, 10.0, 0.0]],
            weights: vec![1.0, std::f64::consts::FRAC_1_SQRT_2, 1.0],
        };
        let p = path(&g, 0.01);
        assert_eq!((p[0], p.len() > 5), ([10.0, 0.0, 0.0], true));
        assert!(p.iter().all(|p| ((p[0] * p[0] + p[1] * p[1]).sqrt() - 10.0).abs() < 1e-9));
        let mid = |w: &[P3]| ((w[0][0] + w[1][0]) / 2.0).hypot((w[0][1] + w[1][1]) / 2.0);
        assert!(p.windows(2).all(|w| 10.0 - mid(w) <= 0.0101));
    }

    #[test]
    fn mirrored_objects_use_their_own_axes() {
        // Extrusion (0,0,-1) turns x into -x.
        let text = "0\nSECTION\n2\nENTITIES\n0\nCIRCLE\n8\nA\n10\n5\n20\n7\n40\n1\n210\n0\n220\n0\n230\n-1\n0\nENDSEC\n0\nEOF\n";
        let d = parse(text.as_bytes(), &Job::default()).unwrap();
        let Geo::Arc { center, .. } = &d.entities[0].geo else { panic!() };
        assert_eq!((center[0], center[1]), (-5.0, 7.0));
        assert!(d.warnings.is_empty());
    }

    #[test]
    fn text_codes() {
        assert_eq!(plain_text("%%uDN200%%u %%c200 %%d", false), "DN200 Ø200 °");
        assert_eq!(plain_text(r"{\fArial|b0;\H2.5x;BACA\~\U+0130-1}\PK=\S1^2;", true), "BACA İ-1\nK=1/2");
        assert_eq!(plain_text(r"a\b", false), r"a\b");
        assert_eq!((name(r" \U+0130\U+015E ").as_str(), name(r"x\U+Ş").as_str()), ("İŞ", r"x\U+Ş"));
    }

    #[test]
    fn wrong_kinds_and_damage() {
        let j = Job::default();
        let kind = |b: &[u8]| parse(b, &j).unwrap_err();
        assert!(matches!(kind(b"AutoCAD Binary DXF\r\n\x1a\0"), GisError::Unsupported(_)));
        assert!(matches!(kind(b"AC1032\0\0\0"), GisError::Unsupported(_)));
        assert!(matches!(kind(b" \n"), GisError::Empty(_)));
        assert!(matches!(kind(b"hello\nworld\n"), GisError::Invalid(_)));
        // One lost line: the reader finds its rhythm again and says so.
        let text = "0\nSECTION\n2\nENTITIES\n0\nLINE\n8\n10\n0\n20\n0\n11\n5\n21\n5\n0\nPOINT\n8\nB\n10\n1\n20\n2\n0\nENDSEC\n0\nEOF";
        let d = parse(text.as_bytes(), &j).unwrap();
        assert!(d.entities.iter().any(|e| e.geo == Geo::Point([1.0, 2.0, 0.0])), "{d:?}");
        // Cut off in the middle of an object.
        let d = parse(&text.as_bytes()[..text.len() - 20], &j).unwrap();
        assert!(d.warnings.iter().any(|w| w.contains("cut off")));
        let huge = "0\nSECTION\n2\nENTITIES\n0\nPOINT\n8\nB\n10\n1e300\n20\nnan\n0\nENDSEC\n0\nEOF\n";
        assert_eq!(parse(huge.as_bytes(), &j).unwrap().skipped["damaged POINT objects"], 1);
    }
}
