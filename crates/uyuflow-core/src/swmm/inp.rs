//! SWMM 5.2 `.inp` reader and writer.
//!
//! Every section is either modelled completely or kept verbatim, so opening and saving a file
//! made elsewhere never changes what the engine computes.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::lift_station;
use super::mesh::{MeshCoupling, MeshTarget, MeshTriangle, MeshVertex, SurfaceMesh};
use super::model::*;
use crate::epanet::inp::{ParseIssue, Parsed, kw, looks_like_inp, trim_sections};
use crate::geo::elevation::comments::{self, Collector};
use crate::project;
use crate::geometry::{BBox, Point2};
use crate::util::{fmt_num, parse_num, read_text_file, write_atomic};

/// Whitespace separated tokens; quoted tokens may contain blanks or be empty.
fn tokenize(code: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = code.trim();
    while !rest.is_empty() {
        if let Some(q) = rest.strip_prefix('"') {
            let end = q.find('"').unwrap_or(q.len());
            out.push(q[..end].to_owned());
            rest = q.get(end + 1..).unwrap_or("").trim_start();
        } else {
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            out.push(rest[..end].to_owned());
            rest = rest[end..].trim_start();
        }
    }
    out
}

/// A token for output: quoted when it is empty or contains blanks.
fn quoted(s: &str) -> String {
    if s.is_empty() || s.contains(char::is_whitespace) { format!("\"{s}\"") } else { s.to_owned() }
}

pub fn read(path: &Path) -> io::Result<Parsed<SwmmModel>> {
    let text = read_text_file(path)?;
    let parsed = parse(&text);
    if parsed.model.is_empty() && !looks_like_inp(&text) {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "this is not a SWMM input file"));
    }
    Ok(parsed)
}

/// Whether `.inp` text belongs to SWMM rather than EPANET.
pub fn is_swmm(text: &str) -> bool {
    const SWMM_ONLY: [&str; 9] =
        ["[CONDUITS", "[SUBCATCH", "[OUTFALLS", "[RAINGAGES", "[XSECT", "[INFILTRATION", "[STORAGE", "[EVAPORATION", "[DWF"];
    const EPANET_ONLY: [&str; 4] = ["[PIPES", "[RESERVOIRS", "[TANKS", "[EMITTERS"];
    for line in text.lines().map(str::trim).filter(|l| l.starts_with('[')) {
        let line = line.to_ascii_uppercase();
        if SWMM_ONLY.iter().any(|s| line.starts_with(s)) {
            return true;
        }
        if EPANET_ONLY.iter().any(|s| line.starts_with(s)) {
            return false;
        }
    }
    text.lines().any(|l| kw(l.trim_start(), "FLOW_UNITS") || kw(l.trim_start(), "FLOW_ROUTING"))
}

pub fn save(model: &SwmmModel, path: &Path) -> io::Result<()> {
    write_atomic(path, write(model).as_bytes())
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Section {
    Title, Options, RainGages, Subcatchments, Subareas, Infiltration, Junctions, Outfalls, Storage, Dividers,
    Conduits, Pumps, Orifices, Weirs, Outlets, Xsections, Losses, Inflows, Curves, TimeSeries, Report,
    Coordinates, Vertices, Polygons, Symbols, Map, MeshVertices, MeshTriangles, MeshVertexMap,
    MeshTriangleMap,
}

/// Section names by the prefix the engine compares, in lookup order.
const SECTIONS: [(&str, Section); 30] = [
    ("TITLE", Section::Title), ("OPTION", Section::Options), ("RAINGAGE", Section::RainGages),
    ("SUBCATCHMENT", Section::Subcatchments), ("SUBAREA", Section::Subareas), ("INFIL", Section::Infiltration),
    ("JUNC", Section::Junctions), ("OUTFALL", Section::Outfalls), ("STORAGE", Section::Storage),
    ("DIVIDER", Section::Dividers), ("CONDUIT", Section::Conduits), ("PUMP", Section::Pumps),
    ("ORIFICE", Section::Orifices), ("WEIR", Section::Weirs), ("OUTLET", Section::Outlets),
    ("XSECT", Section::Xsections), ("LOSS", Section::Losses), ("INFLOW", Section::Inflows),
    ("CURVE", Section::Curves), ("TIMESERIES", Section::TimeSeries), ("REPORT", Section::Report),
    ("COORDINATE", Section::Coordinates), ("VERTICES", Section::Vertices), ("POLYGON", Section::Polygons),
    ("SYMBOL", Section::Symbols), ("MAP", Section::Map), ("2D_VERTICES", Section::MeshVertices),
    ("2D_TRIANGLES", Section::MeshTriangles), ("2D_VERTEX_NODE_MAP", Section::MeshVertexMap),
    ("2D_TRIANGLE_NODE_MAP", Section::MeshTriangleMap),
];

#[derive(Clone, Copy, PartialEq)]
enum Place {
    Nowhere,
    Known(Section),
    /// Index into `extra_sections`.
    Extra(usize),
}

struct Rec<'a>(&'a [String]);

impl Rec<'_> {
    fn len(&self) -> usize {
        self.0.len()
    }

    fn s(&self, i: usize) -> &str {
        self.0.get(i).map_or("", String::as_str)
    }

    fn own(&self, i: usize) -> String {
        self.s(i).to_owned()
    }

    fn n(&self, i: usize) -> Result<f64, String> {
        match self.0.get(i) {
            None => Err(format!("value {} is missing", i + 1)),
            Some(s) => parse_num(s).ok_or_else(|| format!("\"{s}\" is not a number")),
        }
    }

    /// Missing trailing values take the engine's default.
    fn n_or(&self, i: usize, default: f64) -> Result<f64, String> {
        if i < self.0.len() { self.n(i) } else { Ok(default) }
    }

    /// A link offset, `*` meaning "at the node invert".
    fn offset(&self, i: usize) -> Result<Option<f64>, String> {
        if i >= self.0.len() || self.s(i) == "*" { Ok(None) } else { self.n(i).map(Some) }
    }

    fn yes(&self, i: usize) -> bool {
        kw(self.s(i), "YES")
    }

    fn at_least(&self, n: usize) -> Result<(), String> {
        if self.0.len() < n { Err(format!("expected at least {n} values, found {}", self.0.len())) } else { Ok(()) }
    }
}

/// Survey and design ground of one node, stored in a comment record.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GroundRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ground_raw: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ground_design: Option<f64>,
}

#[derive(Clone, Copy)]
enum NodeAt { J(usize), O(usize), S(usize), D(usize) }
#[derive(Clone, Copy)]
enum LinkAt { C(usize), P(usize), O(usize), W(usize), L(usize) }

#[derive(Default)]
struct Reader {
    m: SwmmModel,
    issues: Vec<ParseIssue>,
    line: usize,
    // SWMM compares object names without regard to case.
    nodes: HashMap<String, NodeAt>,
    links: HashMap<String, LinkAt>,
    subcatchments: HashMap<String, usize>,
    curves: HashMap<String, usize>,
    series: HashMap<String, usize>,
    deferred: Vec<(usize, Section, Vec<String>, String)>,
}

fn key(id: &str) -> String {
    id.to_lowercase()
}

/// Options as the engine presumes them when a file leaves them out.
fn engine_defaults() -> SwmmOptions {
    SwmmOptions {
        flow_units: SwmmFlowUnit::Cfs,
        start_date: "01/01/2004".into(),
        report_start_date: String::new(),
        report_start_time: String::new(),
        end_date: String::new(),
        end_time: "00:00:00".into(),
        routing_step: "20".into(),
        extra: Vec::new(),
        ..SwmmOptions::default()
    }
}

pub fn parse(text: &str) -> Parsed<SwmmModel> {
    let mut r = Reader::default();
    r.m.options = engine_defaults();
    let mut place = Place::Nowhere;
    let (mut meta, mut prov, mut ground, mut lifts) =
        (Collector::default(), Collector::default(), Collector::default(), Collector::default());
    let mut settings = Collector::default();

    for (i, raw) in text.trim_start_matches('\u{FEFF}').lines().enumerate() {
        r.line = i + 1;
        let line = raw.trim();
        if let Some(name) = line.strip_prefix('[') {
            let name = name.split(']').next().unwrap_or("").trim().to_owned();
            let upper = name.to_ascii_uppercase();
            place = match SECTIONS.iter().find(|(p, _)| upper.starts_with(p)) {
                Some((_, s)) => Place::Known(*s),
                None => Place::Extra(r.extra_section(&upper)),
            };
            continue;
        }
        if meta.take(comments::META, line)
            || prov.take(comments::PROVENANCE, line)
            || ground.take(comments::SWMM_GROUND, line)
            || lifts.take(lift_station::COMMENT_PREFIX, line)
            || settings.take(project::COMMENT_PREFIX, line)
        {
            continue;
        }
        let section = match place {
            Place::Nowhere => continue,
            Place::Extra(at) => {
                r.m.extra_sections[at].1.push(raw.trim_end().to_owned());
                continue;
            }
            Place::Known(s) => s,
        };
        if line.is_empty() || line.starts_with(';') {
            continue;
        }
        if section == Section::Title {
            r.m.title.push(line.to_owned());
            continue;
        }
        let code = line.split(';').next().unwrap_or("").trim_end();
        let toks = tokenize(code);
        if toks.is_empty() {
            continue;
        }
        match section {
            Section::Report => r.m.report.push(code.to_owned()),
            Section::Subareas | Section::Infiltration | Section::Xsections | Section::Losses | Section::Inflows
            | Section::Coordinates | Section::Vertices | Section::Polygons | Section::Symbols
            | Section::MeshVertexMap | Section::MeshTriangleMap => {
                r.deferred.push((r.line, section, toks, code.to_owned()));
            }
            _ => {
                if let Err(e) = r.record(section, &toks) {
                    r.issue(e);
                }
            }
        }
    }

    for (line, section, toks, code) in std::mem::take(&mut r.deferred) {
        r.line = line;
        if let Err(e) = r.reference(section, &toks, &code) {
            r.issue(e);
        }
    }
    r.line = 0;
    r.finish(&meta, &prov, &ground, &lifts, &settings);
    Parsed { model: r.m, issues: r.issues }
}

impl Reader {
    fn issue(&mut self, message: impl Into<String>) {
        self.issues.push(ParseIssue { line: self.line, message: message.into() });
    }

    fn mesh(&mut self) -> &mut SurfaceMesh {
        Arc::make_mut(&mut self.m.surface_mesh)
    }

    fn extra_section(&mut self, name: &str) -> usize {
        self.m.extra_sections.iter().position(|(n, _)| n == name).unwrap_or_else(|| {
            self.m.extra_sections.push((name.to_owned(), Vec::new()));
            self.m.extra_sections.len() - 1
        })
    }

    fn add_node(&mut self, id: &str, at: NodeAt) -> Result<(), String> {
        if self.nodes.contains_key(&key(id)) {
            return Err(format!("node \"{id}\" is defined twice; the second definition was ignored"));
        }
        self.nodes.insert(key(id), at);
        Ok(())
    }

    fn add_link(&mut self, id: &str, at: LinkAt) -> Result<(), String> {
        if self.links.contains_key(&key(id)) {
            return Err(format!("link \"{id}\" is defined twice; the second definition was ignored"));
        }
        self.links.insert(key(id), at);
        Ok(())
    }

    fn record(&mut self, section: Section, toks: &[String]) -> Result<(), String> {
        let t = Rec(toks);
        let id = t.own(0);
        if id.is_empty() {
            return Err("the name is empty".into());
        }
        match section {
            Section::Options => self.option(&t)?,
            Section::RainGages => {
                t.at_least(6)?;
                let source = if kw(t.s(4), "FILE") {
                    RainSource::File { path: t.own(5), station: t.own(6), units: t.own(7) }
                } else {
                    RainSource::TimeSeries(t.own(5))
                };
                self.m.rain_gages.push(RainGage {
                    id,
                    format: t.s(1).to_ascii_uppercase(),
                    interval: t.own(2),
                    snow_catch: t.n(3)?,
                    source,
                    position: None,
                });
            }
            Section::Subcatchments => {
                t.at_least(7)?;
                if self.subcatchments.contains_key(&key(&id)) {
                    return Err(format!("subcatchment \"{id}\" is defined twice; the second definition was ignored"));
                }
                let blank = |s: &str| if s == "*" { String::new() } else { s.to_owned() };
                let mut s = Subcatchment::new(id.clone(), true, InfiltrationMethod::Horton);
                s.rain_gage = blank(t.s(1));
                s.outlet = blank(t.s(2));
                s.area = t.n(3)?;
                s.imperv_pct = t.n(4)?;
                s.width = t.n(5)?;
                s.slope_pct = t.n(6)?;
                s.curb_length = t.n_or(7, 0.0)?;
                s.snow_pack = t.own(8);
                // Filled from [SUBAREAS] / [INFILTRATION]; empty means the file had no values.
                s.infiltration.clear();
                self.subcatchments.insert(key(&id), self.m.subcatchments.len());
                self.m.subcatchments.push(s);
            }
            Section::Junctions => {
                let node = Manhole {
                    id: id.clone(),
                    invert: t.n_or(1, 0.0)?,
                    max_depth: t.n_or(2, 0.0)?,
                    init_depth: t.n_or(3, 0.0)?,
                    surcharge_depth: t.n_or(4, 0.0)?,
                    ponded_area: t.n_or(5, 0.0)?,
                    ..Manhole::default()
                };
                self.add_node(&id, NodeAt::J(self.m.junctions.len()))?;
                self.m.junctions.push(node);
            }
            Section::Outfalls => {
                t.at_least(3)?;
                let (kind, k) = match t.s(2) {
                    w if kw(w, "FREE") => (OutfallKind::Free, 3),
                    w if kw(w, "NORMAL") => (OutfallKind::Normal, 3),
                    w if kw(w, "FIXED") => (OutfallKind::Fixed(t.n(3)?), 4),
                    w if kw(w, "TIDAL") => (OutfallKind::Tidal(t.own(3)), 4),
                    w if kw(w, "TIMESERIES") => (OutfallKind::TimeSeries(t.own(3)), 4),
                    w => return Err(format!("\"{w}\" is not an outfall type")),
                };
                let node = Outfall {
                    id: id.clone(),
                    invert: t.n(1)?,
                    kind,
                    gated: t.yes(k),
                    route_to: t.own(k + 1),
                    ..Outfall::default()
                };
                self.add_node(&id, NodeAt::O(self.m.outfalls.len()))?;
                self.m.outfalls.push(node);
            }
            Section::Storage => {
                t.at_least(6)?;
                let (shape, k) = match t.s(4) {
                    w if kw(w, "FUNCTIONAL") => {
                        (StorageShape::Functional { a: t.n(5)?, b: t.n(6)?, c: t.n_or(7, 0.0)? }, 8)
                    }
                    w if kw(w, "TABULAR") => (StorageShape::Tabular(t.own(5)), 6),
                    w if ["CYLIND", "CONIC", "PARAB", "PYRAMID"].iter().any(|p| kw(w, p)) => {
                        let params = [t.n(5)?, t.n(6)?, t.n_or(7, 0.0)?];
                        (StorageShape::Geometric { keyword: w.to_ascii_uppercase(), params }, 8)
                    }
                    w => return Err(format!("\"{w}\" is not a storage shape")),
                };
                let seepage = if t.len() >= k + 5 {
                    Some([t.n(k + 2)?, t.n(k + 3)?, t.n(k + 4)?])
                } else if t.len() == k + 3 {
                    // Old files give only the conductivity.
                    Some([0.0, t.n(k + 2)?, 0.0])
                } else {
                    None
                };
                let node = StorageUnit {
                    id: id.clone(),
                    invert: t.n(1)?,
                    max_depth: t.n(2)?,
                    init_depth: t.n(3)?,
                    shape,
                    surcharge_depth: t.n_or(k, 0.0)?,
                    evap_fraction: t.n_or(k + 1, 0.0)?,
                    seepage,
                    ..StorageUnit::default()
                };
                self.add_node(&id, NodeAt::S(self.m.storages.len()))?;
                self.m.storages.push(node);
            }
            Section::Dividers => {
                t.at_least(4)?;
                let keyword = t.s(3).to_ascii_uppercase();
                let count = match keyword.as_str() {
                    w if kw(w, "OVERFLOW") => 0,
                    w if kw(w, "CUTOFF") || kw(w, "TABULAR") => 1,
                    w if kw(w, "WEIR") => 3,
                    w => return Err(format!("\"{w}\" is not a divider type")),
                };
                t.at_least(4 + count)?;
                let k = 4 + count;
                let node = Divider {
                    id: id.clone(),
                    invert: t.n(1)?,
                    diverted_link: t.own(2),
                    keyword,
                    params: toks[4..k].to_vec(),
                    max_depth: t.n_or(k, 0.0)?,
                    init_depth: t.n_or(k + 1, 0.0)?,
                    surcharge_depth: t.n_or(k + 2, 0.0)?,
                    ponded_area: t.n_or(k + 3, 0.0)?,
                    ..Divider::default()
                };
                self.add_node(&id, NodeAt::D(self.m.dividers.len()))?;
                self.m.dividers.push(node);
            }
            Section::Conduits => {
                t.at_least(7)?;
                let link = Conduit {
                    id: id.clone(),
                    from: t.own(1),
                    to: t.own(2),
                    length: t.n(3)?,
                    roughness: t.n(4)?,
                    in_offset: t.offset(5)?,
                    out_offset: t.offset(6)?,
                    init_flow: t.n_or(7, 0.0)?,
                    max_flow: t.n_or(8, 0.0)?,
                    ..Conduit::default()
                };
                self.add_link(&id, LinkAt::C(self.m.conduits.len()))?;
                self.m.conduits.push(link);
            }
            Section::Pumps => {
                t.at_least(3)?;
                let link = SwmmPump {
                    id: id.clone(),
                    from: t.own(1),
                    to: t.own(2),
                    curve: if t.len() > 3 { t.own(3) } else { "*".into() },
                    initially_on: !kw(t.s(4), "OFF"),
                    startup_depth: t.n_or(5, 0.0)?,
                    shutoff_depth: t.n_or(6, 0.0)?,
                    ..SwmmPump::default()
                };
                self.add_link(&id, LinkAt::P(self.m.pumps.len()))?;
                self.m.pumps.push(link);
            }
            Section::Orifices => {
                t.at_least(6)?;
                let link = Orifice {
                    id: id.clone(),
                    from: t.own(1),
                    to: t.own(2),
                    vertices: Vec::new(),
                    kind: t.s(3).to_ascii_uppercase(),
                    offset: t.offset(4)?,
                    discharge_coeff: t.n(5)?,
                    flap_gate: t.yes(6),
                    open_close_time: t.n_or(7, 0.0)?,
                    section: XSection::circular(0.0),
                };
                self.add_link(&id, LinkAt::O(self.m.orifices.len()))?;
                self.m.orifices.push(link);
            }
            Section::Weirs => {
                t.at_least(6)?;
                let link = Weir {
                    id: id.clone(),
                    from: t.own(1),
                    to: t.own(2),
                    vertices: Vec::new(),
                    kind: t.s(3).to_ascii_uppercase(),
                    crest_offset: t.offset(4)?,
                    discharge_coeff: t.n(5)?,
                    flap_gate: t.yes(6),
                    extra: toks.get(7..).unwrap_or_default().to_vec(),
                    section: XSection { shape: XsectShape::RectOpen, ..XSection::circular(0.0) },
                };
                self.add_link(&id, LinkAt::W(self.m.weirs.len()))?;
                self.m.weirs.push(link);
            }
            Section::Outlets => {
                t.at_least(6)?;
                let kind = t.s(4).to_ascii_uppercase();
                let k = if kw(&kind, "TABULAR") { 6 } else { t.at_least(7)?; 7 };
                let link = OutletLink {
                    id: id.clone(),
                    from: t.own(1),
                    to: t.own(2),
                    vertices: Vec::new(),
                    offset: t.offset(3)?,
                    kind,
                    params: toks[5..k].to_vec(),
                    flap_gate: t.yes(k),
                };
                self.add_link(&id, LinkAt::L(self.m.outlets.len()))?;
                self.m.outlets.push(link);
            }
            Section::Curves => {
                t.at_least(2)?;
                let at = match self.curves.get(&key(&id)) {
                    Some(at) => *at,
                    None => {
                        let kind = SwmmCurveType::parse(t.s(1)).ok_or_else(|| format!("\"{}\" is not a curve type", t.s(1)))?;
                        self.curves.insert(key(&id), self.m.curves.len());
                        self.m.curves.push(SwmmCurve { id, kind, points: Vec::new() });
                        self.m.curves.len() - 1
                    }
                };
                let first = if parse_num(t.s(1)).is_some() { 1 } else { 2 };
                if !(toks.len() - first).is_multiple_of(2) {
                    return Err("a curve needs X and Y values in pairs".into());
                }
                for k in (first..toks.len()).step_by(2) {
                    self.m.curves[at].points.push(Point2::new(t.n(k)?, t.n(k + 1)?));
                }
            }
            Section::TimeSeries => {
                t.at_least(3)?;
                let at = *self.series.entry(key(&id)).or_insert_with(|| {
                    self.m.time_series.push(TimeSeries { id, ..TimeSeries::default() });
                    self.m.time_series.len() - 1
                });
                if kw(t.s(1), "FILE") {
                    self.m.time_series[at].file = Some(t.own(2));
                    return Ok(());
                }
                let mut k = 1;
                while k < toks.len() {
                    // Dates carry '/' or '-' separators; times are "h:mm" or decimal hours.
                    let date = (parse_num(t.s(k)).is_none() && t.s(k).contains(['/', '-'])).then(|| t.own(k));
                    k += usize::from(date.is_some());
                    let time = t.own(k);
                    let value = t.n(k + 1)?;
                    self.m.time_series[at].entries.push(TimeSeriesEntry { date, time, value });
                    k += 2;
                }
            }
            Section::Map => match t.s(0) {
                w if kw(w, "DIMENSIONS") => {
                    let (x1, y1, x2, y2) = (t.n(1)?, t.n(2)?, t.n(3)?, t.n(4)?);
                    self.m.map_extent = Some(BBox::new(x1.min(x2), y1.min(y2), x1.max(x2), y1.max(y2)));
                }
                w if kw(w, "UNITS") => self.m.map_units = Some(t.own(1)),
                w => return Err(format!("\"{w}\" is not a map setting")),
            },
            Section::MeshVertices => {
                let v = MeshVertex { x: t.n(0)?, y: t.n(1)?, z: t.n(2)?, tag: toks[3..].join(" ") };
                self.mesh().vertices.push(v);
            }
            Section::MeshTriangles => {
                let index = |i: usize| t.n(i).and_then(|v| if v >= 0.0 && v.fract() == 0.0 { Ok(v as usize) } else { Err(format!("{v} is not a vertex index")) });
                let tri = MeshTriangle {
                    v: [index(0)?, index(1)?, index(2)?],
                    manning_n: t.n_or(3, 0.025)?,
                    tag: toks.get(4..).unwrap_or_default().join(" "),
                };
                self.mesh().triangles.push(tri);
            }
            _ => unreachable!("handled elsewhere"),
        }
        Ok(())
    }

    fn option(&mut self, t: &Rec<'_>) -> Result<(), String> {
        let word = t.s(0).to_ascii_uppercase();
        let value = t.0[1..].join(" ");
        let bad = || format!("\"{value}\" is not valid for {word}");
        let o = &mut self.m.options;
        match word.as_str() {
            "FLOW_UNITS" => o.flow_units = SwmmFlowUnit::parse(&value).ok_or_else(bad)?,
            "INFILTRATION" => o.infiltration = InfiltrationMethod::parse(&value).ok_or_else(bad)?,
            "FLOW_ROUTING" | "ROUTING_MODEL" => {
                o.routing = match value.to_ascii_uppercase().as_str() {
                    // Names used by SWMM 5.0 files.
                    "NF" => RoutingModel::Steady,
                    "KW" => RoutingModel::KinematicWave,
                    "DW" => RoutingModel::DynamicWave,
                    // Routing switched off, or an experimental solver: keep exactly as given.
                    "NONE" | "XKINWAVE" | "EKW" => {
                        o.extra.push((word, value));
                        return Ok(());
                    }
                    v => RoutingModel::parse(v).ok_or_else(bad)?,
                };
            }
            "LINK_OFFSETS" => o.link_offsets = LinkOffsets::parse(&value).ok_or_else(bad)?,
            "FORCE_MAIN_EQUATION" => o.force_main = ForceMainEquation::parse(&value).ok_or_else(bad)?,
            "ALLOW_PONDING" => o.allow_ponding = kw(&value, "YES"),
            "START_DATE" => o.start_date = value,
            "START_TIME" => o.start_time = value,
            "REPORT_START_DATE" => o.report_start_date = value,
            "REPORT_START_TIME" => o.report_start_time = value,
            "END_DATE" => o.end_date = value,
            "END_TIME" => o.end_time = value,
            "REPORT_STEP" => o.report_step = value,
            "WET_STEP" => o.wet_step = value,
            "DRY_STEP" => o.dry_step = value,
            "ROUTING_STEP" => o.routing_step = value,
            "MIN_SLOPE" => o.min_slope = parse_num(&value).ok_or_else(bad)?,
            "HEAD_TOLERANCE" => o.head_tolerance = Some(parse_num(&value).ok_or_else(bad)?).filter(|v| *v > 0.0),
            _ => o.extra.push((word, value)),
        }
        Ok(())
    }

    fn subcatchment(&mut self, id: &str) -> Result<&mut Subcatchment, String> {
        match self.subcatchments.get(&key(id)) {
            Some(i) => Ok(&mut self.m.subcatchments[*i]),
            None => Err(format!("subcatchment \"{id}\" does not exist")),
        }
    }

    fn node(&self, id: &str) -> Result<NodeAt, String> {
        self.nodes.get(&key(id)).copied().ok_or_else(|| format!("node \"{id}\" does not exist"))
    }

    fn link(&self, id: &str) -> Result<LinkAt, String> {
        self.links.get(&key(id)).copied().ok_or_else(|| format!("link \"{id}\" does not exist"))
    }

    fn reference(&mut self, section: Section, toks: &[String], code: &str) -> Result<(), String> {
        let t = Rec(toks);
        match section {
            Section::Subareas => {
                t.at_least(7)?;
                let v = [t.n(1)?, t.n(2)?, t.n(3)?, t.n(4)?, t.n(5)?, t.n_or(7, 100.0)?];
                let route = t.s(6).to_ascii_uppercase();
                let s = self.subcatchment(t.s(0))?;
                [s.n_imperv, s.n_perv, s.s_imperv, s.s_perv, s.pct_zero, s.pct_routed] = v;
                s.route_to = match route {
                    w if kw(&w, "IMPERV") => "IMPERVIOUS".into(),
                    w if kw(&w, "PERV") => "PERVIOUS".into(),
                    _ => "OUTLET".into(),
                };
            }
            Section::Infiltration => {
                // SWMM 5.2 allows a trailing method name that overrides the project's.
                let method = InfiltrationMethod::parse(t.s(toks.len() - 1));
                let end = toks.len() - usize::from(method.is_some());
                let values = (1..end).map(|k| t.n(k)).collect::<Result<Vec<_>, _>>()?;
                let s = self.subcatchment(t.s(0))?;
                s.infiltration_method = method;
                s.infiltration = values;
            }
            Section::Xsections => {
                t.at_least(3)?;
                let shape = XsectShape::ALL
                    .iter()
                    .copied()
                    .find(|s| t.s(1).eq_ignore_ascii_case(s.as_str()))
                    .ok_or_else(|| format!("\"{}\" is not a cross-section shape", t.s(1)))?;
                let mut x = XSection { shape, ..XSection::circular(0.0) };
                match shape {
                    XsectShape::Irregular | XsectShape::Street => x.reference = t.own(2),
                    XsectShape::Custom => {
                        x.geom[0] = t.n(2)?;
                        x.reference = t.own(3);
                    }
                    _ => {
                        for k in 0..4 {
                            x.geom[k] = t.n_or(k + 2, 0.0)?;
                        }
                    }
                }
                x.barrels = t.n_or(6, 1.0)?.max(1.0) as u32;
                x.culvert_code = if t.len() > 7 { Some(t.n(7)? as u32).filter(|c| *c > 0) } else { None };
                match self.link(t.s(0))? {
                    LinkAt::C(i) => self.m.conduits[i].section = x,
                    LinkAt::O(i) => self.m.orifices[i].section = x,
                    LinkAt::W(i) => self.m.weirs[i].section = x,
                    // The engine accepts and ignores sections of pumps and outlets.
                    LinkAt::P(_) | LinkAt::L(_) => {}
                }
            }
            Section::Losses => {
                t.at_least(4)?;
                let l = ConduitLosses {
                    entry: t.n(1)?,
                    exit: t.n(2)?,
                    average: t.n(3)?,
                    flap_gate: t.yes(4),
                    seepage_rate: t.n_or(5, 0.0)?,
                };
                match self.link(t.s(0))? {
                    LinkAt::C(i) => self.m.conduits[i].losses = l,
                    _ => return Err(format!("\"{}\" is not a conduit and has no losses", t.s(0))),
                }
            }
            Section::Inflows => {
                t.at_least(3)?;
                let at = self.node(t.s(0))?;
                // Pollutant inflows are kept as text; only FLOW is edited in the application.
                if !t.s(1).eq_ignore_ascii_case("FLOW") {
                    let i = self.extra_section("INFLOWS");
                    self.m.extra_sections[i].1.push(code.to_owned());
                    return Ok(());
                }
                let inflow = DirectInflow {
                    time_series: t.own(2),
                    scale: t.n_or(5, 1.0)?,
                    baseline: t.n_or(6, 0.0)?,
                    baseline_pattern: t.own(7),
                };
                *self.inflow_mut(at) = inflow;
            }
            Section::Coordinates => {
                let (x, y) = (t.n(1)?, t.n(2)?);
                match self.node(t.s(0))? {
                    NodeAt::J(i) => (self.m.junctions[i].x, self.m.junctions[i].y) = (x, y),
                    NodeAt::O(i) => (self.m.outfalls[i].x, self.m.outfalls[i].y) = (x, y),
                    NodeAt::S(i) => (self.m.storages[i].x, self.m.storages[i].y) = (x, y),
                    NodeAt::D(i) => (self.m.dividers[i].x, self.m.dividers[i].y) = (x, y),
                }
            }
            Section::Vertices => {
                let p = Point2::new(t.n(1)?, t.n(2)?);
                match self.link(t.s(0))? {
                    LinkAt::C(i) => self.m.conduits[i].vertices.push(p),
                    LinkAt::P(i) => self.m.pumps[i].vertices.push(p),
                    LinkAt::O(i) => self.m.orifices[i].vertices.push(p),
                    LinkAt::W(i) => self.m.weirs[i].vertices.push(p),
                    LinkAt::L(i) => self.m.outlets[i].vertices.push(p),
                }
            }
            Section::Polygons => {
                let p = Point2::new(t.n(1)?, t.n(2)?);
                // SWMM 5.2 also stores the outline of storage units here.
                if !self.subcatchments.contains_key(&key(t.s(0))) && self.nodes.contains_key(&key(t.s(0))) {
                    let i = self.extra_section("POLYGONS");
                    self.m.extra_sections[i].1.push(code.to_owned());
                } else {
                    self.subcatchment(t.s(0))?.polygon.push(p);
                }
            }
            Section::Symbols => {
                let p = Point2::new(t.n(1)?, t.n(2)?);
                let g = self.m.rain_gages.iter_mut().find(|g| g.id.eq_ignore_ascii_case(t.s(0)));
                g.ok_or_else(|| format!("rain gage \"{}\" does not exist", t.s(0)))?.position = Some(p);
            }
            Section::MeshVertexMap | Section::MeshTriangleMap => {
                t.at_least(2)?;
                self.node(t.s(1))?;
                let index = t.s(0).parse::<usize>();
                let target = match (section, index) {
                    (Section::MeshVertexMap, Ok(i)) if i < self.m.surface_mesh.vertices.len() => MeshTarget::Vertex(i),
                    (Section::MeshTriangleMap, Ok(i)) if i < self.m.surface_mesh.triangles.len() => MeshTarget::Triangle(i),
                    (Section::MeshTriangleMap, Err(_)) => MeshTarget::Tag(t.own(0)),
                    _ => return Err(format!("mesh element {} does not exist", t.s(0))),
                };
                let coupling = MeshCoupling {
                    target,
                    node: t.own(1),
                    discharge_coeff: t.n_or(2, 0.65)?,
                    area: t.n_or(3, 1.0)?,
                };
                self.mesh().couplings.push(coupling);
            }
            _ => unreachable!("not a reference section"),
        }
        Ok(())
    }

    fn inflow_mut(&mut self, at: NodeAt) -> &mut DirectInflow {
        match at {
            NodeAt::J(i) => &mut self.m.junctions[i].inflow,
            NodeAt::O(i) => &mut self.m.outfalls[i].inflow,
            NodeAt::S(i) => &mut self.m.storages[i].inflow,
            NodeAt::D(i) => &mut self.m.dividers[i].inflow,
        }
    }

    fn finish(&mut self, meta: &Collector, prov: &Collector, ground: &Collector, lifts: &Collector, settings: &Collector) {
        // Names are case-insensitive to the engine but not to the rest of this program, so
        // references take the spelling of the object they refer to.
        let spelling: HashMap<String, String> = self.m.nodes().map(|n| (key(n.id), n.id.to_owned())).collect();
        let subs: HashMap<String, String> = self.m.subcatchments.iter().map(|s| (key(&s.id), s.id.clone())).collect();
        let gages: HashMap<String, String> = self.m.rain_gages.iter().map(|g| (key(&g.id), g.id.clone())).collect();
        let fix = |id: &mut String, maps: &[&HashMap<String, String>]| {
            let found = maps.iter().find_map(|m| m.get(&key(id)));
            if let Some(s) = found {
                id.clone_from(s);
            }
            found.is_some()
        };
        let mut broken = Vec::new();
        macro_rules! ends {
            ($($list:ident $what:literal),+) => { $(
                for l in &mut self.m.$list {
                    for end in [&mut l.from, &mut l.to] {
                        if !fix(end, &[&spelling]) {
                            broken.push(format!("{} \"{}\" refers to node \"{end}\", which does not exist", $what, l.id));
                        }
                    }
                }
            )+ };
        }
        ends!(conduits "Conduit", pumps "Pump", orifices "Orifice", weirs "Weir", outlets "Outlet");
        for s in &mut self.m.subcatchments {
            fix(&mut s.rain_gage, &[&gages]);
            if !s.outlet.is_empty() && !fix(&mut s.outlet, &[&spelling, &subs]) {
                broken.push(format!("Subcatchment \"{}\" drains to \"{}\", which does not exist", s.id, s.outlet));
            }
        }
        let mesh = Arc::make_mut(&mut self.m.surface_mesh);
        for c in &mut mesh.couplings {
            fix(&mut c.node, &[&spelling]);
        }
        let (count, before) = (mesh.vertices.len(), mesh.triangles.len());
        mesh.triangles.retain(|t| t.v.iter().all(|v| *v < count));
        let lost = before - mesh.triangles.len();
        if lost > 0 {
            broken.push(format!("{lost} mesh triangles refer to missing vertices and were removed"));
        }
        for b in broken {
            self.issue(b);
        }
        let curves: HashMap<String, String> = self.m.curves.iter().map(|c| (key(&c.id), c.id.clone())).collect();
        let series: HashMap<String, String> = self.m.time_series.iter().map(|t| (key(&t.id), t.id.clone())).collect();
        self.m.pumps.iter_mut().for_each(|p| _ = fix(&mut p.curve, &[&curves]));
        for s in &mut self.m.storages {
            if let StorageShape::Tabular(c) = &mut s.shape {
                fix(c, &[&curves]);
            }
        }
        for o in &mut self.m.outfalls {
            match &mut o.kind {
                OutfallKind::Tidal(c) => _ = fix(c, &[&curves]),
                OutfallKind::TimeSeries(t) => _ = fix(t, &[&series]),
                _ => {}
            }
            fix(&mut o.route_to, &[&subs]);
        }
        let m = &mut self.m;
        let inflows = m.junctions.iter_mut().map(|n| &mut n.inflow).chain(m.storages.iter_mut().map(|n| &mut n.inflow));
        let inflows = inflows.chain(m.outfalls.iter_mut().map(|n| &mut n.inflow)).chain(m.dividers.iter_mut().map(|n| &mut n.inflow));
        inflows.for_each(|f| _ = fix(&mut f.time_series, &[&series]));
        for g in &mut m.rain_gages {
            if let RainSource::TimeSeries(t) = &mut g.source {
                fix(t, &[&series]);
            }
        }

        trim_sections(&mut self.m.extra_sections);
        if self.m.options.link_offsets == LinkOffsets::Depth {
            // A depth offset of zero and "at the invert" are the same thing.
            let zero = |v: &mut Option<f64>| *v = v.filter(|v| *v != 0.0);
            self.m.conduits.iter_mut().for_each(|c| {
                zero(&mut c.in_offset);
                zero(&mut c.out_offset);
            });
            self.m.orifices.iter_mut().for_each(|l| zero(&mut l.offset));
            self.m.weirs.iter_mut().for_each(|l| zero(&mut l.crest_offset));
            self.m.outlets.iter_mut().for_each(|l| zero(&mut l.offset));
        }

        let o = &mut self.m.options;
        for (value, fallback) in [
            (&mut o.report_start_date, &o.start_date),
            (&mut o.report_start_time, &o.start_time),
            (&mut o.end_date, &o.start_date),
        ] {
            if value.is_empty() {
                value.clone_from(fallback);
            }
        }
        self.m.defaults = SwmmDefaults::for_units(self.m.options.flow_units.is_si());

        match settings.decode() {
            Some(Ok(v)) => {
                self.m.settings = v;
                if let Some(d) = self.m.settings.swmm_defaults.take() {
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
        match ground.decode::<BTreeMap<String, GroundRecord>>() {
            Some(Ok(map)) => {
                for (id, g) in map {
                    if let Some(slot) = self.m.ground_mut(&id) {
                        *slot = Ground { raw: g.ground_raw, design: g.ground_design };
                    }
                }
            }
            Some(Err(e)) => self.issue(format!("the stored ground elevations are damaged ({e})")),
            None => {}
        }
        match lifts.decode() {
            Some(Ok(v)) => self.m.lift_stations = v,
            Some(Err(e)) => self.issue(format!("the stored lift station records are damaged ({e})")),
            None => {}
        }
    }
}

/// What to include when serialising.
#[derive(Debug, Clone, Default)]
pub struct WriteOptions {
    /// Leave out sections the 1-D engine would reject.
    pub engine_only: bool,
    /// Folder that relative file names are resolved against, when they must be absolute.
    pub base_dir: Option<PathBuf>,
}

impl WriteOptions {
    pub fn for_engine(base_dir: Option<&Path>) -> Self {
        Self { engine_only: true, base_dir: base_dir.map(Path::to_path_buf) }
    }

    fn path(&self, file: &str) -> String {
        match &self.base_dir {
            Some(dir) if !file.is_empty() && Path::new(file).is_relative() => {
                quoted_path(&dir.join(file).to_string_lossy())
            }
            _ => quoted_path(file),
        }
    }
}

fn quoted_path(p: &str) -> String {
    format!("\"{p}\"")
}

/// Serialises the complete model for saving.
pub fn write(m: &SwmmModel) -> String {
    write_with(m, &WriteOptions::default())
}

pub fn write_with(m: &SwmmModel, opts: &WriteOptions) -> String {
    let mut s = String::with_capacity(200 * (m.node_count() + m.link_count()) + 8192);
    macro_rules! ln { ($($a:tt)*) => { writeln!(s, $($a)*).expect("writing to a string") } }
    let n = fmt_num;
    // The engine knows `*` only when offsets are elevations.
    let at_invert = if m.options.link_offsets == LinkOffsets::Elevation { "*" } else { "0" };
    let offset = |v: Option<f64>| v.map_or_else(|| at_invert.to_owned(), n);
    let yes = |b: bool| if b { "YES" } else { "NO" };
    let extra = |name: &str| m.extra_sections.iter().find(|(s, _)| s == name).map_or(&[][..], |(_, l)| &l[..]);

    ln!("[TITLE]");
    for l in &m.title {
        ln!("{}", l.trim_start_matches('['));
    }

    let o = &m.options;
    ln!("\n[OPTIONS]\nFLOW_UNITS\t{}\nINFILTRATION\t{}", o.flow_units, o.infiltration);
    if !o.extra.iter().any(|(k, _)| k == "FLOW_ROUTING" || k == "ROUTING_MODEL") {
        ln!("FLOW_ROUTING\t{}", o.routing);
    }
    ln!("LINK_OFFSETS\t{}\nFORCE_MAIN_EQUATION\t{}\nALLOW_PONDING\t{}", o.link_offsets, o.force_main, yes(o.allow_ponding));
    ln!("MIN_SLOPE\t{}\nSTART_DATE\t{}\nSTART_TIME\t{}", n(o.min_slope), o.start_date, o.start_time);
    ln!("REPORT_START_DATE\t{}\nREPORT_START_TIME\t{}", o.report_start_date, o.report_start_time);
    ln!("END_DATE\t{}\nEND_TIME\t{}", o.end_date, o.end_time);
    ln!("REPORT_STEP\t{}\nWET_STEP\t{}\nDRY_STEP\t{}\nROUTING_STEP\t{}", o.report_step, o.wet_step, o.dry_step, o.routing_step);
    if let Some(v) = o.head_tolerance {
        ln!("HEAD_TOLERANCE\t{}", n(v));
    }
    for (k, v) in &o.extra {
        // The scratch folder of another computer is of no use here.
        if !(opts.engine_only && k == "TEMPDIR") {
            ln!("{k}\t{v}");
        }
    }

    if !m.rain_gages.is_empty() {
        ln!("\n[RAINGAGES]\n;;Name\tFormat\tInterval\tSCF\tSource");
        for g in &m.rain_gages {
            let head = format!("{}\t{}\t{}\t{}", g.id, g.format, g.interval, n(g.snow_catch));
            match &g.source {
                RainSource::TimeSeries(ts) => ln!("{head}\tTIMESERIES\t{}", quoted(ts)),
                RainSource::File { path, station, units } => ln!("{head}\tFILE\t{}\t{station}\t{units}", opts.path(path)),
            }
        }
    }
    if !m.subcatchments.is_empty() {
        // `*` lets the engine report a missing outlet; it is never rerouted silently.
        let star = |s: &str| if s.trim().is_empty() { "*".to_owned() } else { s.to_owned() };
        ln!("\n[SUBCATCHMENTS]\n;;Name\tRainGage\tOutlet\tArea\t%Imperv\tWidth\t%Slope\tCurbLen\tSnowPack");
        for c in &m.subcatchments {
            ln!(
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                c.id, star(&c.rain_gage), star(&c.outlet), n(c.area), n(c.imperv_pct), n(c.width), n(c.slope_pct),
                n(c.curb_length), c.snow_pack
            );
        }
        ln!("\n[SUBAREAS]\n;;Subcatchment\tN-Imperv\tN-Perv\tS-Imperv\tS-Perv\tPctZero\tRouteTo\tPctRouted");
        for c in &m.subcatchments {
            ln!(
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                c.id, n(c.n_imperv), n(c.n_perv), n(c.s_imperv), n(c.s_perv), n(c.pct_zero), c.route_to, n(c.pct_routed)
            );
        }
        ln!("\n[INFILTRATION]\n;;Subcatchment\tParameters");
        for c in m.subcatchments.iter().filter(|c| !c.infiltration.is_empty()) {
            let values = c.infiltration.iter().map(|v| n(*v)).collect::<Vec<_>>().join("\t");
            ln!("{}\t{values}\t{}", c.id, c.infiltration_method.map_or("", InfiltrationMethod::as_str));
        }
    }

    ln!("\n[JUNCTIONS]\n;;Name\tElevation\tMaxDepth\tInitDepth\tSurDepth\tAponded");
    for j in &m.junctions {
        ln!("{}\t{}\t{}\t{}\t{}\t{}", j.id, n(j.invert), n(j.max_depth), n(j.init_depth), n(j.surcharge_depth), n(j.ponded_area));
    }
    ln!("\n[OUTFALLS]\n;;Name\tElevation\tType\tStageData\tGated\tRouteTo");
    for f in &m.outfalls {
        let data = match &f.kind {
            OutfallKind::Free | OutfallKind::Normal => String::new(),
            OutfallKind::Fixed(v) => n(*v),
            OutfallKind::Tidal(id) | OutfallKind::TimeSeries(id) => quoted(id),
        };
        ln!("{}\t{}\t{}\t{data}\t{}\t{}", f.id, n(f.invert), f.kind.keyword(), yes(f.gated), f.route_to);
    }
    if !m.dividers.is_empty() {
        ln!("\n[DIVIDERS]\n;;Name\tElevation\tDivertedLink\tType\tParameters");
        for d in &m.dividers {
            ln!(
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                d.id, n(d.invert), d.diverted_link, d.keyword, d.params.join("\t"), n(d.max_depth), n(d.init_depth),
                n(d.surcharge_depth), n(d.ponded_area)
            );
        }
    }
    if !m.storages.is_empty() {
        ln!("\n[STORAGE]\n;;Name\tElev\tMaxDepth\tInitDepth\tShape\tParameters\tSurDepth\tFevap\tPsi\tKsat\tIMD");
        for t in &m.storages {
            let shape = match &t.shape {
                StorageShape::Functional { a, b, c } => format!("FUNCTIONAL\t{}\t{}\t{}", n(*a), n(*b), n(*c)),
                StorageShape::Tabular(id) => format!("TABULAR\t{}", quoted(id)),
                StorageShape::Geometric { keyword, params: [a, b, c] } => format!("{keyword}\t{}\t{}\t{}", n(*a), n(*b), n(*c)),
            };
            let seepage = t.seepage.map_or_else(String::new, |v| v.map(n).join("\t"));
            ln!(
                "{}\t{}\t{}\t{}\t{shape}\t{}\t{}\t{seepage}",
                t.id, n(t.invert), n(t.max_depth), n(t.init_depth), n(t.surcharge_depth), n(t.evap_fraction)
            );
        }
    }

    ln!("\n[CONDUITS]\n;;Name\tFromNode\tToNode\tLength\tRoughness\tInOffset\tOutOffset\tInitFlow\tMaxFlow");
    for c in &m.conduits {
        ln!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            c.id, c.from, c.to, n(c.length), n(c.roughness), offset(c.in_offset), offset(c.out_offset), n(c.init_flow), n(c.max_flow)
        );
    }
    if !m.pumps.is_empty() {
        ln!("\n[PUMPS]\n;;Name\tFromNode\tToNode\tPumpCurve\tStatus\tStartup\tShutoff");
        for p in &m.pumps {
            let curve = if p.curve.is_empty() { "*".to_owned() } else { quoted(&p.curve) };
            ln!(
                "{}\t{}\t{}\t{curve}\t{}\t{}\t{}",
                p.id, p.from, p.to, if p.initially_on { "ON" } else { "OFF" }, n(p.startup_depth), n(p.shutoff_depth)
            );
        }
    }
    if !m.orifices.is_empty() {
        ln!("\n[ORIFICES]\n;;Name\tFromNode\tToNode\tType\tOffset\tQcoeff\tGated\tCloseTime");
        for l in &m.orifices {
            ln!(
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                l.id, l.from, l.to, l.kind, offset(l.offset), n(l.discharge_coeff), yes(l.flap_gate), n(l.open_close_time)
            );
        }
    }
    if !m.weirs.is_empty() {
        ln!("\n[WEIRS]\n;;Name\tFromNode\tToNode\tType\tCrestHt\tQcoeff\tGated\tEndCon\tEndCoeff\tSurcharge\tRoadWidth\tRoadSurf");
        for l in &m.weirs {
            ln!(
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                l.id, l.from, l.to, l.kind, offset(l.crest_offset), n(l.discharge_coeff), yes(l.flap_gate), l.extra.join("\t")
            );
        }
    }
    if !m.outlets.is_empty() {
        ln!("\n[OUTLETS]\n;;Name\tFromNode\tToNode\tOffset\tType\tParameters\tGated");
        for l in &m.outlets {
            ln!("{}\t{}\t{}\t{}\t{}\t{}\t{}", l.id, l.from, l.to, offset(l.offset), l.kind, l.params.join("\t"), yes(l.flap_gate));
        }
    }
    ln!("\n[XSECTIONS]\n;;Link\tShape\tGeom1\tGeom2\tGeom3\tGeom4\tBarrels\tCulvert");
    let sections = m.conduits.iter().map(|c| (&c.id, &c.section, true))
        .chain(m.orifices.iter().map(|c| (&c.id, &c.section, false)))
        .chain(m.weirs.iter().map(|c| (&c.id, &c.section, false)));
    for (id, x, conduit) in sections {
        let [a, b, c, d] = x.geom.map(n);
        let tail = if conduit { format!("\t{}\t{}", x.barrels.max(1), x.culvert_code.map_or_else(String::new, |c| c.to_string())) } else { String::new() };
        match x.shape {
            XsectShape::Irregular | XsectShape::Street => ln!("{id}\t{}\t{}", x.shape, x.reference),
            XsectShape::Custom => ln!("{id}\t{}\t{a}\t{}\t0\t0{tail}", x.shape, x.reference),
            _ => ln!("{id}\t{}\t{a}\t{b}\t{c}\t{d}{tail}", x.shape),
        }
    }
    if m.conduits.iter().any(|c| c.losses != ConduitLosses::default()) {
        ln!("\n[LOSSES]\n;;Link\tKentry\tKexit\tKavg\tFlapGate\tSeepage");
        for c in m.conduits.iter().filter(|c| c.losses != ConduitLosses::default()) {
            let l = &c.losses;
            ln!("{}\t{}\t{}\t{}\t{}\t{}", c.id, n(l.entry), n(l.exit), n(l.average), yes(l.flap_gate), n(l.seepage_rate));
        }
    }

    let inflows: Vec<(&str, &DirectInflow)> = m.junctions.iter().map(|x| (x.id.as_str(), &x.inflow))
        .chain(m.outfalls.iter().map(|x| (x.id.as_str(), &x.inflow)))
        .chain(m.storages.iter().map(|x| (x.id.as_str(), &x.inflow)))
        .chain(m.dividers.iter().map(|x| (x.id.as_str(), &x.inflow)))
        .filter(|(_, i)| !i.is_empty())
        .collect();
    if !inflows.is_empty() || !extra("INFLOWS").is_empty() {
        ln!("\n[INFLOWS]\n;;Node\tConstituent\tTimeSeries\tType\tMfactor\tSfactor\tBaseline\tPattern");
        for (id, i) in inflows {
            ln!("{id}\tFLOW\t{}\tFLOW\t1\t{}\t{}\t{}", quoted(&i.time_series), n(i.scale), n(i.baseline), i.baseline_pattern);
        }
        for l in extra("INFLOWS") {
            ln!("{l}");
        }
    }
    if !m.curves.is_empty() {
        ln!("\n[CURVES]\n;;Name\tType\tX-Value\tY-Value");
        for c in &m.curves {
            for (i, p) in c.points.iter().enumerate() {
                ln!("{}\t{}\t{}\t{}", quoted(&c.id), if i == 0 { c.kind.as_str() } else { "" }, n(p.x), n(p.y));
            }
        }
    }
    if !m.time_series.is_empty() {
        ln!("\n[TIMESERIES]\n;;Name\tDate\tTime\tValue");
        for t in &m.time_series {
            if let Some(f) = &t.file {
                ln!("{}\tFILE\t{}", quoted(&t.id), opts.path(f));
                continue;
            }
            for e in &t.entries {
                ln!("{}\t{}\t{}\t{}", quoted(&t.id), e.date.as_deref().unwrap_or(""), e.time, n(e.value));
            }
        }
    }

    ln!("\n[REPORT]");
    if opts.engine_only {
        // Results are read from the binary file, which holds only the objects listed here.
        ln!("INPUT\tNO\nCONTROLS\tNO\nSUBCATCHMENTS\tALL\nNODES\tALL\nLINKS\tALL");
    } else {
        for l in &m.report {
            ln!("{l}");
        }
    }

    for (name, lines) in &m.extra_sections {
        if name == "INFLOWS" || (opts.engine_only && (name.starts_with("2D_") || name == "POLYGONS")) {
            continue;
        }
        if name == "POLYGONS" {
            continue; // merged below
        }
        ln!("\n[{name}]");
        for l in lines {
            match opts.engine_only.then(|| absolute_file_line(name, l, opts)).flatten() {
                Some(fixed) => ln!("{fixed}"),
                None => ln!("{l}"),
            }
        }
    }

    if !opts.engine_only {
        if m.map_extent.is_some() || m.map_units.is_some() {
            ln!("\n[MAP]");
            if let Some(b) = m.map_extent {
                ln!("DIMENSIONS\t{}\t{}\t{}\t{}", n(b.min_x), n(b.min_y), n(b.max_x), n(b.max_y));
            }
            if let Some(u) = &m.map_units {
                ln!("Units\t{u}");
            }
        }
        ln!("\n[COORDINATES]\n;;Node\tX-Coord\tY-Coord");
        for v in m.nodes() {
            ln!("{}\t{}\t{}", v.id, n(v.pos.x), n(v.pos.y));
        }
        ln!("\n[VERTICES]\n;;Link\tX-Coord\tY-Coord");
        for l in m.links() {
            for p in l.vertices {
                ln!("{}\t{}\t{}", l.id, n(p.x), n(p.y));
            }
        }
        if m.subcatchments.iter().any(|c| !c.polygon.is_empty()) || !extra("POLYGONS").is_empty() {
            ln!("\n[Polygons]\n;;Subcatchment\tX-Coord\tY-Coord");
            for c in &m.subcatchments {
                for p in &c.polygon {
                    ln!("{}\t{}\t{}", c.id, n(p.x), n(p.y));
                }
            }
            for l in extra("POLYGONS") {
                ln!("{l}");
            }
        }
        if m.rain_gages.iter().any(|g| g.position.is_some()) {
            ln!("\n[SYMBOLS]\n;;Gage\tX-Coord\tY-Coord");
            for g in &m.rain_gages {
                if let Some(p) = g.position {
                    ln!("{}\t{}\t{}", g.id, n(p.x), n(p.y));
                }
            }
        }
        write_mesh(m, &mut s);

        s.push('\n');
        if m.elevation_metadata != Default::default() {
            comments::encode(comments::META, &m.elevation_metadata, &mut s);
        }
        let usual = SwmmDefaults::for_units(m.is_si());
        let swmm_defaults = (m.defaults != usual).then(|| m.defaults.clone());
        let settings = project::ProjectSettings { swmm_defaults, ..m.settings.clone() };
        if settings != Default::default() {
            comments::encode(project::COMMENT_PREFIX, &settings, &mut s);
        }
        comments::encode_provenance(&m.elevation_provenance, &mut s);
        let ground: BTreeMap<&str, GroundRecord> = m
            .nodes()
            .filter(|v| v.ground.raw.is_some() || v.ground.design.is_some())
            .map(|v| (v.id, GroundRecord { ground_raw: v.ground.raw, ground_design: v.ground.design }))
            .collect();
        if !ground.is_empty() {
            comments::encode(comments::SWMM_GROUND, &ground, &mut s);
        }
        if !m.lift_stations.is_empty() {
            comments::encode(lift_station::COMMENT_PREFIX, &m.lift_stations, &mut s);
        }
    }
    s
}

fn write_mesh(m: &SwmmModel, s: &mut String) {
    let mesh = &m.surface_mesh;
    if mesh.is_empty() {
        return;
    }
    macro_rules! ln { ($($a:tt)*) => { writeln!(s, $($a)*).expect("writing to a string") } }
    let n = fmt_num;
    ln!("\n[2D_VERTICES]\n;;X\tY\tZ\tTAG");
    for v in &mesh.vertices {
        ln!("{}\t{}\t{}\t{}", n(v.x), n(v.y), n(v.z), v.tag);
    }
    ln!("\n[2D_TRIANGLES]\n;;V1\tV2\tV3\tMANNINGS_N\tTAG");
    for t in &mesh.triangles {
        ln!("{}\t{}\t{}\t{}\t{}", t.v[0], t.v[1], t.v[2], n(t.manning_n), t.tag);
    }
    for (title, vertices) in [("2D_VERTEX_NODE_MAP", true), ("2D_TRIANGLE_NODE_MAP", false)] {
        let mut rows = mesh.couplings.iter().filter(|c| matches!(c.target, MeshTarget::Vertex(_)) == vertices).peekable();
        if rows.peek().is_none() {
            continue;
        }
        ln!("\n[{title}]\n;;ELEMENT\tSWMM_NODE\tCD\tAREA");
        for c in rows {
            let target = match &c.target {
                MeshTarget::Vertex(i) | MeshTarget::Triangle(i) => i.to_string(),
                MeshTarget::Tag(t) => t.clone(),
            };
            ln!("{target}\t{}\t{}\t{}", c.node, n(c.discharge_coeff), n(c.area));
        }
    }
}

/// `[FILES]` and `[TEMPERATURE] FILE` lines with their path made absolute.
fn absolute_file_line(section: &str, line: &str, opts: &WriteOptions) -> Option<String> {
    let toks = tokenize(line.split(';').next().unwrap_or(""));
    let at = match section {
        s if s.starts_with("FILE") => 2,
        s if s.starts_with("TEMP") && toks.first().is_some_and(|t| kw(t, "FILE")) => 1,
        _ => return None,
    };
    let path = opts.path(toks.get(at)?);
    let mut out: Vec<String> = toks[..at].to_vec();
    out.push(path);
    out.extend_from_slice(&toks[at + 1..]);
    Some(out.join("\t"))
}
