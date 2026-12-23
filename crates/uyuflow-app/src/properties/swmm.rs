//! Properties of SWMM elements.

use std::f64::consts::PI;
use std::ops::RangeInclusive;
use std::sync::Arc;

use egui::{Align2, Ui};
use openbridge_egui::{Button, Severity};
use uyuflow_core::geo::elevation::{ElevationProvenance, record_manual};
use uyuflow_core::geometry::Point2;
use uyuflow_core::swmm::model::*;
use uyuflow_core::units::{FT_TO_M, FlowUnit};
use uyuflow_core::util::{fmt_num, fmt_trim, parse_num};

use super::form::{ANY, FRACTION, Form, NOT_NEGATIVE, PERCENT, POSITIVE, fact, group, note, reference, warn};
use super::sections::{self, DryInflow};
use super::{Target, course, elevation_source, ends, heading, map_length, materials, memo, node_row, one_line, position, shown, step};
use crate::dialogs::items::Item;
use crate::dialogs::time_series::gage_remark;
use crate::element::{Element, Kind};
use crate::fields;
use crate::state::State;

pub fn show(ui: &mut Ui, s: &mut State, m: &Arc<SwmmModel>, e: &Element) {
    tag(ui, s, m, e);
    match e.kind {
        Kind::Manhole => manhole(ui, s, m, e),
        Kind::Outfall => outfall(ui, s, m, e),
        Kind::Storage => storage(ui, s, m, e),
        Kind::Divider => divider(ui, s, m, e),
        Kind::Conduit => conduit(ui, s, m, e),
        Kind::SwmmPump => pump(ui, s, m, e),
        Kind::Orifice => orifice(ui, s, m, e),
        Kind::Weir => weir(ui, s, m, e),
        Kind::Outlet => outlet(ui, s, m, e),
        Kind::Subcatchment => subcatchment(ui, s, m, e),
        Kind::RainGage => rain_gage(ui, s, m, e),
        _ => {}
    }
    other_data(ui, m, s.doc.revision(), e);
}

/// Writes an edited copy back as one undo step.
fn save(s: &mut State, f: Form, e: &Element, write: impl FnOnce(&mut SwmmModel)) {
    if let Some(what) = f.finish() {
        s.doc.edit_swmm(&step(&what, e), write);
    }
}

/// How `[TAGS]` calls the kind.
const fn tag_word(k: Kind) -> &'static str {
    match k {
        Kind::Subcatchment => "Subcatch",
        Kind::RainGage => "Gage",
        k if k.is_link() => "Link",
        _ => "Node",
    }
}

fn tag(ui: &mut Ui, s: &mut State, m: &SwmmModel, e: &Element) {
    let mut f = Form::default();
    let mut tag = memo(ui, "tag", (s.doc.revision(), e), || sections::tag(m, tag_word(e.kind), &e.id));
    f.help("One word for grouping elements, for example a drainage area.").checked(ui, "Tag", &mut tag, "none", one_line);
    save(s, f, e, |m| sections::set_tag(m, tag_word(e.kind), &e.id, &tag));
}

/// Sections with data of this element that have no editor. They are kept as they are.
fn other_data(ui: &mut Ui, m: &SwmmModel, revision: u64, e: &Element) {
    let names: Vec<String> = memo(ui, "other data", (revision, e), || {
        let (nodes, areas, links) = (
            ["INFLOWS", "RDII", "TREATMENT"].as_slice(),
            ["GROUNDWATER", "LID_USAGE", "COVERAGES", "LOADINGS", "GWF"].as_slice(),
            ["INLET_USAGE"].as_slice(),
        );
        let list = match e.kind {
            Kind::Subcatchment => areas,
            Kind::RainGage => &[],
            k if k.is_link() => links,
            _ => nodes,
        };
        let mentioned = |n: &str| sections::lines(m, n).any(|l| sections::split(l)[0].eq_ignore_ascii_case(&e.id));
        list.iter().filter(|n| mentioned(n)).map(|n| format!("[{n}]")).collect()
    });
    if !names.is_empty() {
        note(ui, format!("The file has more data for this element in {}. It is used and kept, but cannot be edited here.", names.join(", ")));
    }
}

struct Units {
    len: &'static str,
    /// Small depths: rain, depression storage.
    depth: &'static str,
    rain: &'static str,
    area: &'static str,
    flow: &'static str,
}

fn units(m: &SwmmModel) -> Units {
    let u = m.options.flow_units;
    let si = u.is_si();
    Units {
        len: u.length_label(),
        depth: if si { "mm" } else { "in" },
        rain: u.rain_label(),
        area: if si { "m²" } else { "ft²" },
        flow: u.label(),
    }
}

// --- Nodes ---------------------------------------------------------------------------------

const NODE: Target = Target { label: "Outlet", key: "property outlet", accepts: |k| k.is_node() || matches!(k, Kind::Subcatchment) };

fn find_node(m: &Arc<SwmmModel>) -> impl Fn(&str) -> Result<String, String> + use<> {
    let m = m.clone();
    move |t| {
        let t = t.trim();
        let found = m.nodes().find(|n| n.id.eq_ignore_ascii_case(t)).map(|n| n.id.to_owned());
        found.ok_or_else(|| format!("There is no node \"{t}\""))
    }
}

/// Invert, depth and rim. Any two give the third.
fn depths(ui: &mut Ui, s: &mut State, f: &mut Form, u: &Units, e: &Element, invert: &mut f64, depth: &mut f64) {
    position(ui, s, e);
    heading(ui, "Levels");
    f.number(ui, "Invert elevation", invert, u.len, ANY);
    f.help("From the invert to the rim.").number(ui, "Depth", depth, u.len, NOT_NEGATIVE);
    let mut rim = *invert + *depth;
    let before = rim;
    f.help("Changes the depth.").number(ui, "Rim elevation", &mut rim, u.len, *invert..=f64::INFINITY);
    if rim != before {
        // Typed with a few digits, so the difference should have few digits too.
        *depth = ((rim - *invert) * 1e6).round() / 1e6;
    }
    if *depth == 0.0 {
        note(ui, "With a depth of 0 the engine takes the top of the highest conduit as the rim.");
    }
}

fn within(depth: f64) -> RangeInclusive<f64> {
    if depth > 0.0 { 0.0..=depth } else { NOT_NEGATIVE }
}

struct Overflow<'a> {
    initial: &'a mut f64,
    surcharge: &'a mut f64,
    ponded: &'a mut f64,
}

fn overflow(ui: &mut Ui, f: &mut Form, m: &SwmmModel, u: &Units, depth: f64, o: Overflow) {
    f.number(ui, "Initial depth", o.initial, u.len, within(depth));
    f.help("Head above the rim that a bolted cover holds before water escapes.")
        .number(ui, "Surcharge depth", o.surcharge, u.len, NOT_NEGATIVE);
    f.help("Street area that stores water above the rim and gives it back later.").number(ui, "Ponded area", o.ponded, u.area, NOT_NEGATIVE);
    if *o.ponded > 0.0 && !m.options.allow_ponding {
        note(ui, "Ponding is switched off in the options: overflowing water is lost.");
    }
}

fn ground(ui: &mut Ui, f: &mut Form, u: &Units, g: &mut Ground, record: Option<&ElevationProvenance>) {
    let old = *g;
    group(ui, "Ground surface", g.raw.is_some() || g.design.is_some(), |ui| {
        f.help("Terrain at the node, from a survey or elevation service. It does not change the rim.")
            .optional(ui, "Ground elevation", &mut g.raw, "unknown", u.len, ANY);
        if let Some(v) = old.raw {
            elevation_source(ui, record, v);
        }
        f.help("Finished surface, where it differs from the terrain.").optional(ui, "Design surface", &mut g.design, "as the ground", u.len, ANY);
    });
}

fn remember_ground(m: &mut SwmmModel, id: &str, old: Ground, new: Ground) {
    if old.raw == new.raw {
        return;
    }
    let si = m.is_si();
    match new.raw {
        Some(v) => record_manual(&mut m.elevation_provenance, id, v, si),
        None => _ = m.elevation_provenance.remove(id),
    }
}

/// Everything that flows into a node from outside the network.
fn inflows(ui: &mut Ui, s: &mut State, f: &mut Form, m: &SwmmModel, u: &Units, e: &Element, d: &mut DirectInflow) {
    let dry = memo(ui, "dry inflows", (s.doc.revision(), e), || sections::dry_inflows(m, &e.id));
    let used = !d.is_empty() || dry.as_ref().is_ok_and(|r| !r.is_empty());
    group(ui, "Inflows", used, |ui| {
        f.number(ui, "Constant inflow", &mut d.baseline, u.flow, ANY);
        f.reference(ui, s, "Inflow pattern", &mut d.baseline_pattern, Item::Pattern, "None");
        f.reference(ui, s, "Inflow time series", &mut d.time_series, Item::Series, "None");
        if !d.time_series.is_empty() {
            f.number(ui, "Scale of the series", &mut d.scale, "", ANY);
        }
        note(ui, "Total = series × scale + constant × pattern");
        match dry {
            Ok(rows) => dry_weather(ui, s, m, u, e, rows),
            Err(line) => warn(ui, format!("The dry weather inflow cannot be edited, because this line of [DWF] is not readable: {line}")),
        }
    });
}

fn dry_weather(ui: &mut Ui, s: &mut State, m: &SwmmModel, u: &Units, e: &Element, mut rows: Vec<DryInflow>) {
    let mut f = Form::default();
    if !rows.iter().any(|r| r.constituent.eq_ignore_ascii_case("FLOW")) {
        rows.insert(0, DryInflow { constituent: "FLOW".into(), ..Default::default() });
    }
    for r in &mut rows {
        let flow = r.constituent.eq_ignore_ascii_case("FLOW");
        ui.push_id(r.constituent.clone(), |ui| {
            let (label, unit) = if flow { ("Dry weather flow".to_owned(), u.flow.to_owned()) } else { (format!("Dry weather {}", r.constituent), pollutant_unit(m, &r.constituent)) };
            f.help("Average sewage flow. Up to four patterns multiply it.").number(ui, &label, &mut r.average, &unit, ANY);
            if r.average == 0.0 && r.patterns.iter().all(String::is_empty) {
                return;
            }
            // One empty row more than are in use.
            let shown = (r.patterns.iter().rposition(|p| !p.is_empty()).map_or(0, |i| i + 1) + 1).min(4);
            for (i, p) in r.patterns.iter_mut().enumerate().take(shown) {
                f.reference(ui, s, &format!("Flow pattern {}", i + 1), p, Item::Pattern, "None");
            }
        });
    }
    rows.retain(|r| r.average != 0.0 || r.patterns.iter().any(|p| !p.is_empty()));
    save(s, f, e, |m| sections::set_dry_inflows(m, &e.id, &rows));
}

fn pollutant_unit(m: &SwmmModel, name: &str) -> String {
    let find = |l: &str| {
        let t = sections::split(l);
        (t[0].eq_ignore_ascii_case(name) && t.len() > 1).then(|| t[1].to_owned())
    };
    sections::lines(m, "POLLUTANTS").find_map(find).unwrap_or_default()
}

fn manhole(ui: &mut Ui, s: &mut State, m: &Arc<SwmmModel>, e: &Element) {
    let Some(old) = m.junction(&e.id) else { return };
    let (mut n, mut f, u) = (old.clone(), Form::default(), units(m));
    depths(ui, s, &mut f, &u, e, &mut n.invert, &mut n.max_depth);
    let o = Overflow { initial: &mut n.init_depth, surcharge: &mut n.surcharge_depth, ponded: &mut n.ponded_area };
    overflow(ui, &mut f, m, &u, old.max_depth, o);
    ground(ui, &mut f, &u, &mut n.ground, m.elevation_provenance.get(&e.id));
    inflows(ui, s, &mut f, m, &u, e, &mut n.inflow);
    save(s, f, e, |m| {
        remember_ground(m, &e.id, old.ground, n.ground);
        if let Some(x) = m.junction_mut(&e.id) {
            *x = n;
        }
    });
}

fn outfall_name(k: &OutfallKind) -> String {
    match k {
        OutfallKind::Free => "Free fall",
        OutfallKind::Normal => "Normal depth",
        OutfallKind::Fixed(_) => "Fixed level",
        OutfallKind::Tidal(_) => "Tidal curve",
        OutfallKind::TimeSeries(_) => "Over time",
    }
    .into()
}

fn outfall(ui: &mut Ui, s: &mut State, m: &Arc<SwmmModel>, e: &Element) {
    let Some(old) = m.outfall(&e.id) else { return };
    let (mut n, mut f, u) = (old.clone(), Form::default(), units(m));
    position(ui, s, e);
    heading(ui, "Outfall");
    f.number(ui, "Invert elevation", &mut n.invert, u.len, ANY);
    // A kind is replaced only when another one is chosen, so its value is not lost.
    let all = [OutfallKind::Free, OutfallKind::Normal, OutfallKind::Fixed(old.invert), OutfallKind::Tidal(String::new()), OutfallKind::TimeSeries(String::new())];
    let mut at = all.iter().position(|k| k.keyword() == n.kind.keyword()).unwrap_or(0);
    let before = at;
    f.choice(ui, "Water level", &mut at, 0..all.len(), |i| outfall_name(&all[*i]));
    if at != before {
        n.kind = all[at].clone();
    }
    match &mut n.kind {
        OutfallKind::Fixed(v) => f.number(ui, "Level", v, u.len, ANY),
        OutfallKind::Tidal(c) => f.reference(ui, s, "Tidal curve", c, Item::Curve, ""),
        OutfallKind::TimeSeries(t) => f.reference(ui, s, "Level time series", t, Item::Series, ""),
        _ => {}
    }
    match &n.kind {
        OutfallKind::Tidal(c) if c.is_empty() => warn(ui, "Choose a tidal curve. The simulation does not start without it."),
        OutfallKind::TimeSeries(c) if c.is_empty() => warn(ui, "Choose a time series. The simulation does not start without it."),
        _ => {}
    }
    if m.links().filter(|l| l.from == e.id || l.to == e.id).nth(1).is_some() {
        warn(ui, "SWMM allows only one link at an outfall. Join the links at a manhole before it.");
    }
    f.help("Keeps water from flowing back into the network.").switch(ui, "Flap gate", &mut n.gated);
    let areas = std::iter::once(String::new()).chain(m.subcatchments.iter().map(|a| a.id.clone()));
    f.help("Subcatchment that receives the outflow, for example a field below the outlet.")
        .choice(ui, "Flows onto", &mut n.route_to, areas, |a| if a.is_empty() { "Leaves the model".into() } else { a.clone() });
    ground(ui, &mut f, &u, &mut n.ground, m.elevation_provenance.get(&e.id));
    inflows(ui, s, &mut f, m, &u, e, &mut n.inflow);
    save(s, f, e, |m| {
        remember_ground(m, &e.id, old.ground, n.ground);
        if let Some(x) = m.outfall_mut(&e.id) {
            *x = n;
        }
    });
}

#[derive(Clone, Copy, PartialEq)]
enum ShapeKind {
    Functional,
    Tabular,
    Cylindrical,
    Conical,
    Paraboloid,
    Pyramidal,
}

use ShapeKind::*;

impl ShapeKind {
    const ALL: [Self; 6] = [Functional, Tabular, Cylindrical, Conical, Paraboloid, Pyramidal];

    const fn keyword(self) -> &'static str {
        match self {
            Functional => "FUNCTIONAL",
            Tabular => "TABULAR",
            Cylindrical => "CYLINDRICAL",
            Conical => "CONICAL",
            // The spelling the engine knows.
            Paraboloid => "PARABOLIC",
            Pyramidal => "PYRAMIDAL",
        }
    }

    fn of(s: &StorageShape) -> Self {
        match s {
            StorageShape::Functional { .. } => Functional,
            StorageShape::Tabular(_) => Tabular,
            StorageShape::Geometric { keyword, .. } => match keyword.to_ascii_uppercase() {
                k if k.starts_with("CON") => Conical,
                k if k.starts_with("PAR") => Paraboloid,
                k if k.starts_with("PYR") => Pyramidal,
                _ => Cylindrical,
            },
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Functional => "Formula",
            Tabular => "Table of areas",
            Cylindrical => "Cylinder",
            Conical => "Cone",
            Paraboloid => "Paraboloid",
            Pyramidal => "Sloped pit",
        }
    }

    /// Names of the sizes and whether each may be zero.
    const fn sizes(self) -> &'static [(&'static str, bool)] {
        match self {
            Cylindrical => &[("Length", false), ("Width", false)],
            Conical => &[("Bottom length", false), ("Bottom width", false), ("Side slope", true)],
            Paraboloid => &[("Top length", false), ("Top width", false), ("Height", false)],
            Pyramidal => &[("Bottom length", false), ("Bottom width", false), ("Side slope", true)],
            _ => &[],
        }
    }
}

/// Surface area and volume at a depth. `None` without a usable table.
pub fn storage_size(m: &SwmmModel, shape: &StorageShape, depth: f64) -> Option<(f64, f64)> {
    let poly = |c0: f64, c1: f64, c2: f64| {
        let d = depth;
        (c0 + c1 * d + c2 * d * d, c0 * d + c1 * d * d / 2.0 + c2 * d * d * d / 3.0)
    };
    Some(match shape {
        StorageShape::Functional { a, b, c } => (a * depth.powf(*b) + c, a / (b + 1.0) * depth.powf(b + 1.0) + c * depth),
        StorageShape::Geometric { params: [l, w, z], .. } => match ShapeKind::of(shape) {
            Conical if *l > 0.0 => poly(PI * l * w / 4.0, PI * w * z, PI * w / l * z * z),
            Paraboloid if *z > 0.0 => poly(0.0, PI * l * w / 4.0 / z, 0.0),
            Pyramidal => poly(l * w, 2.0 * (l + w) * z, 4.0 * z * z),
            Conical | Paraboloid => return None,
            _ => poly(PI * l * w / 4.0, 0.0, 0.0),
        },
        StorageShape::Tabular(id) => {
            let c = m.curves.iter().find(|c| c.id.eq_ignore_ascii_case(id) && !c.points.is_empty())?;
            let (first, last) = (c.points[0], c.points[c.points.len() - 1]);
            // Below the first and above the last depth the area stays the same.
            let mut points = vec![Point2::new(0.0, first.y)];
            points.extend(c.points.iter().filter(|p| p.x > 0.0));
            points.push(Point2::new(f64::INFINITY, last.y));
            let (mut volume, mut area) = (0.0, first.y);
            for w in points.windows(2) {
                let to = w[1].x.min(depth);
                if to <= w[0].x {
                    break;
                }
                let share = if w[1].x.is_finite() { (to - w[0].x) / (w[1].x - w[0].x) } else { 0.0 };
                area = w[0].y + (w[1].y - w[0].y) * share;
                volume += (w[0].y + area) / 2.0 * (to - w[0].x);
            }
            (area, volume)
        }
    })
}

fn storage(ui: &mut Ui, s: &mut State, m: &Arc<SwmmModel>, e: &Element) {
    let Some(old) = m.storage(&e.id) else { return };
    let (mut n, mut f, u) = (old.clone(), Form::default(), units(m));
    depths(ui, s, &mut f, &u, e, &mut n.invert, &mut n.max_depth);
    f.number(ui, "Initial depth", &mut n.init_depth, u.len, within(old.max_depth));
    f.help("Head above the rim that a closed tank holds before water escapes.").number(ui, "Surcharge depth", &mut n.surcharge_depth, u.len, NOT_NEGATIVE);

    heading(ui, "Shape");
    let mut kind = ShapeKind::of(&n.shape);
    f.choice(ui, "Shape", &mut kind, ShapeKind::ALL, |k| k.name().into());
    if kind != ShapeKind::of(&old.shape) {
        n.shape = match kind {
            // Keeps the present area at full depth, so that the new shape starts from something sensible.
            Functional => {
                let area = storage_size(m, &old.shape, old.max_depth).map_or(0.0, |a| a.0);
                StorageShape::Functional { a: 0.0, b: 0.0, c: (area * 1000.0).round() / 1000.0 }
            }
            Tabular => StorageShape::Tabular(String::new()),
            k => {
                let area = storage_size(m, &old.shape, old.max_depth).map_or(0.0, |a| a.0).max(0.0);
                let side = if area > 0.0 { (area.sqrt() * 100.0).round() / 100.0 } else { 1.0 };
                let third = if k == Paraboloid { old.max_depth.max(1.0) } else { 0.0 };
                StorageShape::Geometric { keyword: k.keyword().into(), params: [side, side, third] }
            }
        };
    }
    match &mut n.shape {
        StorageShape::Functional { a, b, c } => {
            f.number(ui, "Coefficient A", a, "", ANY);
            f.number(ui, "Exponent B", b, "", ANY);
            f.number(ui, "Constant C", c, u.area, NOT_NEGATIVE);
            note(ui, format!("Surface area in {} = A × depth^B + C, with the depth in {}.", u.area, u.len));
        }
        StorageShape::Tabular(c) => {
            f.help("Surface area for each depth.").reference(ui, s, "Storage curve", c, Item::Curve, "");
            if c.is_empty() {
                warn(ui, "Choose a storage curve. The simulation does not start without it.");
            }
        }
        StorageShape::Geometric { params, .. } => {
            for ((name, zero), v) in kind.sizes().iter().zip(params) {
                let unit = if *name == "Side slope" { "run/rise" } else { u.len };
                f.number(ui, name, v, unit, if *zero { NOT_NEGATIVE } else { POSITIVE });
            }
        }
    }
    if let Some((area, volume)) = storage_size(m, &old.shape, old.max_depth) {
        shown(ui, "Area at full depth", area, 1, u.area);
        shown(ui, "Volume at full depth", volume, 1, if m.is_si() { "m³" } else { "ft³" });
    }
    let used = n.evap_fraction != 0.0 || n.seepage.is_some();
    group(ui, "Evaporation and seepage", used, |ui| {
        f.help("Share of the evaporation rate that acts on this water surface.").number(ui, "Evaporation", &mut n.evap_fraction, "of rate", FRACTION);
        let mut on = n.seepage.is_some();
        f.switch(ui, "Water seeps into the soil", &mut on);
        match (&mut n.seepage, on) {
            (x @ None, true) => *x = Some([0.0; 3]),
            (x, false) => *x = None,
            _ => {}
        }
        if let Some([suction, rate, deficit]) = &mut n.seepage {
            f.number(ui, "Suction head", suction, u.depth, NOT_NEGATIVE);
            f.number(ui, "Conductivity", rate, u.rain, NOT_NEGATIVE);
            f.number(ui, "Moisture deficit", deficit, "", FRACTION);
        }
    });
    ground(ui, &mut f, &u, &mut n.ground, m.elevation_provenance.get(&e.id));
    inflows(ui, s, &mut f, m, &u, e, &mut n.inflow);
    save(s, f, e, |m| {
        remember_ground(m, &e.id, old.ground, n.ground);
        if let Some(x) = m.storage_mut(&e.id) {
            *x = n;
        }
    });
}

const DIVIDERS: [(&str, &str); 4] = [
    ("OVERFLOW", "The overflow"),
    ("CUTOFF", "Above a flow"),
    ("TABULAR", "By a table"),
    ("WEIR", "Weir"),
];

/// Text parameters of the older sections, as numbers.
fn text_number(f: &mut Form, ui: &mut Ui, label: &str, v: &mut String, unit: &str, range: RangeInclusive<f64>) {
    let mut n = parse_num(v).unwrap_or(0.0);
    let old = n;
    f.number(ui, label, &mut n, unit, range);
    if n != old {
        *v = fmt_num(n);
    }
}

fn divider(ui: &mut Ui, s: &mut State, m: &Arc<SwmmModel>, e: &Element) {
    let Some(old) = m.dividers.iter().find(|n| n.id == e.id) else { return };
    let (mut n, mut f, u) = (old.clone(), Form::default(), units(m));
    depths(ui, s, &mut f, &u, e, &mut n.invert, &mut n.max_depth);
    let o = Overflow { initial: &mut n.init_depth, surcharge: &mut n.surcharge_depth, ponded: &mut n.ponded_area };
    overflow(ui, &mut f, m, &u, old.max_depth, o);

    heading(ui, "Diversion");
    let links: Vec<String> = m.links().filter(|l| l.from == e.id).map(|l| l.id.to_owned()).collect();
    let missing = "Choose a link".to_owned();
    f.help("Link that takes the diverted flow. It has to start at this node.").choice(ui, "Diverted link", &mut n.diverted_link, links, |l| {
        if l.is_empty() || l == "*" { missing.clone() } else { l.clone() }
    });
    let mut kind = DIVIDERS.iter().position(|d| d.0.eq_ignore_ascii_case(&n.keyword));
    f.choice(ui, "Diverts", &mut kind, (0..4).map(Some), |k| k.map_or("Choose a rule", |i| DIVIDERS[i].1).into());
    let keyword = kind.map_or("", |i| DIVIDERS[i].0);
    if !keyword.eq_ignore_ascii_case(&old.keyword) {
        n.keyword = keyword.into();
        n.params = match keyword {
            "CUTOFF" => vec!["0".into()],
            "TABULAR" => vec![String::new()],
            "WEIR" => vec!["0".into(), "0".into(), "0".into()],
            _ => Vec::new(),
        };
    }
    match (keyword, n.params.as_mut_slice()) {
        ("CUTOFF", [q, ..]) => text_number(f.help("Flow that stays in the main conduit. Everything above it is diverted."), ui, "Cutoff flow", q, u.flow, NOT_NEGATIVE),
        ("TABULAR", [c, ..]) => f.help("Diverted flow for each total inflow.").reference(ui, s, "Diversion curve", c, Item::Curve, ""),
        ("WEIR", [q, h, c, ..]) => {
            text_number(f.help("Flow at which the diversion begins."), ui, "Start flow", q, u.flow, NOT_NEGATIVE);
            text_number(&mut f, ui, "Weir height", h, u.len, NOT_NEGATIVE);
            text_number(f.help("Weir coefficient times the length of the weir."), ui, "Coefficient", c, "", NOT_NEGATIVE);
        }
        _ => {}
    }
    if n.keyword.is_empty() || matches!(n.diverted_link.as_str(), "" | "*") || n.params.iter().any(String::is_empty) {
        warn(ui, "Choose the link and the rule of the diversion. The simulation does not start without them.");
    }
    if m.options.routing == RoutingModel::DynamicWave {
        note(ui, "With dynamic wave routing, SWMM treats a flow divider like a manhole.");
    }
    ground(ui, &mut f, &u, &mut n.ground, m.elevation_provenance.get(&e.id));
    inflows(ui, s, &mut f, m, &u, e, &mut n.inflow);
    save(s, f, e, |m| {
        remember_ground(m, &e.id, old.ground, n.ground);
        m.dividers.iter_mut().filter(|x| x.id == e.id).for_each(|x| *x = n.clone());
    });
}

// --- Links ---------------------------------------------------------------------------------

/// Orifices, weirs and outlets need a storage unit in front unless the full equations are solved.
fn regulator_start(ui: &mut Ui, m: &SwmmModel, from: &str) {
    if m.options.routing != RoutingModel::DynamicWave && m.node(from).is_some_and(|n| n.kind != SwmmElementKind::Storage) {
        let routing = m.options.routing.display_name().to_lowercase();
        warn(ui, format!("With {routing} routing this link has to start at a storage unit. Use dynamic wave routing or change the start."));
    }
}

/// Height of a link above the invert of its node, or its elevation when the project works with elevations.
fn offset(ui: &mut Ui, f: &mut Form, m: &SwmmModel, u: &Units, label: &str, v: &mut Option<f64>) {
    let elevation = m.options.link_offsets == LinkOffsets::Elevation;
    let help = if elevation {
        "Elevation. This project states link ends as elevations; see the options."
    } else {
        "Height above the invert of the node."
    };
    f.help(help).optional(ui, label, v, "at the invert", u.len, if elevation { ANY } else { NOT_NEGATIVE });
}

/// Meaning of a size of a cross-section.
#[derive(Clone, Copy, PartialEq)]
enum Size {
    Length,
    /// May be zero.
    OrNone,
    Slope,
    Plain,
    /// Standard size of a catalogue, 0 for own sizes.
    Code(u8),
    /// Hazen-Williams C or roughness height, after the options.
    Friction,
    Sides,
}

/// Sizes that a shape uses, in the order of the file.
const fn sizes(shape: XsectShape) -> &'static [(&'static str, Size)] {
    use Size::*;
    match shape {
        XsectShape::Dummy | XsectShape::Irregular | XsectShape::Street => &[],
        XsectShape::Circular => &[("Diameter", Length)],
        XsectShape::ForceMain => &[("Diameter", Length), ("Friction", Friction)],
        XsectShape::FilledCircular => &[("Diameter", Length), ("Sediment depth", OrNone)],
        XsectShape::RectClosed => &[("Height", Length), ("Width", Length)],
        XsectShape::RectOpen => &[("Height", Length), ("Width", Length), ("Smooth walls", Sides)],
        XsectShape::Trapezoidal => &[("Height", Length), ("Bottom width", OrNone), ("Left slope", Slope), ("Right slope", Slope)],
        XsectShape::Triangular | XsectShape::Parabolic => &[("Height", Length), ("Top width", Length)],
        XsectShape::Power => &[("Height", Length), ("Top width", Length), ("Exponent", Plain)],
        XsectShape::RectTriangular => &[("Height", Length), ("Top width", Length), ("Triangle height", Length)],
        XsectShape::RectRound => &[("Height", Length), ("Top width", Length), ("Bottom radius", Length)],
        XsectShape::ModBasketHandle => &[("Height", Length), ("Bottom width", Length), ("Top radius", Length)],
        XsectShape::HorizEllipse | XsectShape::VertEllipse => &[("Height", Length), ("Width", Length), ("Standard size", Code(23))],
        XsectShape::Arch => &[("Height", Length), ("Width", Length), ("Standard size", Code(102))],
        XsectShape::Custom => &[("Height", Length)],
        _ => &[("Height", Length)],
    }
}

pub const fn shape_name(shape: XsectShape) -> &'static str {
    match shape {
        XsectShape::Dummy => "None (dummy)",
        XsectShape::Circular => "Circular",
        XsectShape::ForceMain => "Force main",
        XsectShape::FilledCircular => "Circular, silted",
        XsectShape::RectClosed => "Closed rectangle",
        XsectShape::RectOpen => "Open rectangle",
        XsectShape::Trapezoidal => "Trapezoid",
        XsectShape::Triangular => "Triangle",
        XsectShape::Parabolic => "Parabola",
        XsectShape::Power => "Power function",
        XsectShape::RectTriangular => "Box, V-shaped floor",
        XsectShape::RectRound => "Box, round floor",
        XsectShape::ModBasketHandle => "Box, round top",
        XsectShape::HorizEllipse => "Ellipse, lying",
        XsectShape::VertEllipse => "Ellipse, standing",
        XsectShape::Arch => "Arch",
        XsectShape::Egg => "Egg",
        XsectShape::Horseshoe => "Horseshoe",
        XsectShape::Gothic => "Gothic",
        XsectShape::Catenary => "Catenary",
        XsectShape::SemiElliptical => "Semi-elliptical",
        XsectShape::BasketHandle => "Basket handle",
        XsectShape::SemiCircular => "Semicircular",
        XsectShape::Irregular => "Natural channel",
        XsectShape::Custom => "Shape curve",
        XsectShape::Street => "Street",
    }
}

/// Sizes of a cross-section. Returns nothing; the form remembers the change.
fn section_sizes(ui: &mut Ui, s: &mut State, f: &mut Form, m: &SwmmModel, u: &Units, x: &mut XSection) {
    for (i, (name, size)) in sizes(x.shape).iter().enumerate() {
        let height = x.geom[0];
        let v = &mut x.geom[i];
        match size {
            // The engine refuses sediment up to the crown.
            Size::OrNone if x.shape == XsectShape::FilledCircular => f.number(ui, name, v, u.len, 0.0..=height * 0.999),
            Size::Length => f.number(ui, name, v, u.len, POSITIVE),
            Size::OrNone => f.number(ui, name, v, u.len, NOT_NEGATIVE),
            Size::Slope => f.help("Horizontal run for each unit of height.").number(ui, name, v, "run/rise", NOT_NEGATIVE),
            Size::Plain => f.number(ui, name, v, "", POSITIVE),
            Size::Friction => match m.options.force_main {
                ForceMainEquation::HazenWilliams => f.number(ui, "Roughness C", v, "", POSITIVE),
                ForceMainEquation::DarcyWeisbach => f.number(ui, "Roughness height", v, u.depth, POSITIVE),
            },
            Size::Sides => {
                let mut n = *v as u8;
                f.help("Walls that belong to a neighbouring channel.").choice(ui, name, &mut n, [0, 1, 2], |n| n.to_string());
                *v = f64::from(n);
            }
            Size::Code(most) => {
                let mut n = *v as u32;
                f.help("Number in the engine's list of standard pipes. 0 uses the height and width above.").count(ui, name, &mut n, 0..=u32::from(*most));
                *v = f64::from(n);
            }
        }
    }
    let list = match x.shape {
        XsectShape::Irregular => ("Transect", "TRANSECTS"),
        XsectShape::Street => ("Street section", "STREETS"),
        XsectShape::Custom => return f.reference(ui, s, "Shape curve", &mut x.reference, Item::Curve, ""),
        _ => return,
    };
    let names = sections::names(m, list.1);
    if names.is_empty() {
        warn(ui, format!("The project has no [{}] section. Import one with the .inp file or choose another shape.", list.1));
    }
    f.choice(ui, list.0, &mut x.reference, names, |n| if n.is_empty() { "Choose one".into() } else { n.clone() });
}

/// Flow of the full section by Manning's formula, in the flow unit of the project.
fn full_flow(m: &SwmmModel, c: &Conduit) -> Option<f64> {
    let slope = m.conduit_slope(c).filter(|s| *s > 0.0)?;
    let (area, radius) = c.section.full_section().filter(|_| c.section.shape != XsectShape::ForceMain && c.roughness > 0.0)?;
    let k = if m.is_si() { 1.0 } else { 1.486 };
    let q = k / c.roughness * area * radius.powf(2.0 / 3.0) * slope.sqrt() * f64::from(c.section.barrels.max(1));
    let lps = if m.is_si() { q * 1000.0 } else { q * FT_TO_M.powi(3) * 1000.0 };
    let unit: FlowUnit = m.options.flow_units.flow_unit();
    Some(unit.from_lps(lps))
}

fn conduit(ui: &mut Ui, s: &mut State, m: &Arc<SwmmModel>, e: &Element) {
    let Some(old) = m.conduit(&e.id) else { return };
    let (mut c, mut f, u) = (old.clone(), Form::default(), units(m));
    heading(ui, "Course");
    ends(ui, s, &mut f, e, &mut c.from, &mut c.to, find_node(m));
    course(ui, s, e, c.vertices.len());
    f.number(ui, "Length", &mut c.length, u.len, POSITIVE);
    map_length(ui, s, e, &m.polyline(&e.id), old.length);
    offset(ui, &mut f, m, &u, "Start offset", &mut c.in_offset);
    offset(ui, &mut f, m, &u, "End offset", &mut c.out_offset);
    if let Some((a, b)) = m.conduit_inverts(old) {
        fact(ui, "Invert, start to end", format!("{} to {}", fmt_trim(a, 3), fmt_trim(b, 3)), u.len);
    }
    if let Some(slope) = m.conduit_slope(old) {
        shown(ui, "Slope", slope * 100.0, 3, "%");
        if slope < 0.0 {
            warn(ui, "The conduit rises in flow direction. Reverse it or check the elevations.");
        }
    }

    heading(ui, "Cross-section");
    f.choice(ui, "Shape", &mut c.section.shape, XsectShape::ALL.iter().copied(), |k| shape_name(*k).into());
    if c.section.shape != old.section.shape {
        adapt_section(&old.section, &mut c.section, m);
    }
    section_sizes(ui, s, &mut f, m, &u, &mut c.section);
    let high = if m.is_si() { 10.0 } else { 33.0 };
    if old.section.height() > high && !old.section.shape.is_open() {
        warn(ui, format!("The conduit is {} {} high. Sizes are in {} here, not in {}.", fmt_num(old.section.height()), u.len, if m.is_si() { "metres" } else { "feet" }, if m.is_si() { "millimetres" } else { "inches" }));
    }
    if c.section.shape != XsectShape::Dummy {
        f.count(ui, "Barrels", &mut c.section.barrels, 1..=127);
    }
    f.help("Used while the section flows partly full.").number(ui, "Manning's n", &mut c.roughness, "", POSITIVE);
    if let Some(v) = materials::menu(ui, materials::Material::for_sewer) {
        c.roughness = v;
        f.mark("Manning's n");
    }
    if let Some(q) = full_flow(m, old) {
        fact(ui, "Flow when full", super::results::readable(q), u.flow);
    }

    let used = c.init_flow != 0.0 || c.max_flow != 0.0;
    group(ui, "Flow limits", used, |ui| {
        f.number(ui, "Initial flow", &mut c.init_flow, u.flow, NOT_NEGATIVE);
        let mut limit = Some(c.max_flow).filter(|v| *v != 0.0);
        f.optional(ui, "Greatest flow", &mut limit, "no limit", u.flow, POSITIVE);
        c.max_flow = limit.unwrap_or(0.0);
    });
    group(ui, "Losses", c.losses != ConduitLosses::default(), |ui| {
        f.help("Loss coefficient at the start of the conduit.").number(ui, "Entry loss", &mut c.losses.entry, "", NOT_NEGATIVE);
        f.help("Loss coefficient at the end of the conduit.").number(ui, "Exit loss", &mut c.losses.exit, "", NOT_NEGATIVE);
        f.help("Loss coefficient of bends and fittings along the conduit.").number(ui, "Average loss", &mut c.losses.average, "", NOT_NEGATIVE);
        f.number(ui, "Seepage", &mut c.losses.seepage_rate, u.rain, NOT_NEGATIVE);
        f.help("Keeps water from flowing back.").switch(ui, "Flap gate", &mut c.losses.flap_gate);
    });
    group(ui, "Culvert", c.section.culvert_code.is_some_and(|c| c > 0), |ui| {
        let mut code = c.section.culvert_code.unwrap_or(0);
        f.help("Inlet type of the Federal Highway Administration, 1 to 57. 0 for an ordinary conduit.").count(ui, "Inlet type", &mut code, 0..=57);
        c.section.culvert_code = (code > 0).then_some(code);
    });
    save(s, f, e, |m| m.conduit_mut(&e.id).into_iter().for_each(|x| *x = c.clone()));
}

/// Sizes that fit another shape: the height stays, missing widths start equal to it.
fn adapt_section(old: &XSection, new: &mut XSection, m: &SwmmModel) {
    let height = if old.height() > 0.0 { old.height() } else { m.defaults.diameter };
    new.geom = [0.0; 4];
    new.reference.clear();
    for (i, (name, size)) in sizes(new.shape).iter().enumerate() {
        let same = sizes(old.shape).iter().position(|o| o.0 == *name).map(|at| old.geom[at]);
        let start = match size {
            _ if i == 0 => height,
            Size::Length => height,
            Size::OrNone if new.shape == XsectShape::Trapezoidal => height,
            Size::Slope => 1.0,
            Size::Plain => 2.0,
            Size::Friction if m.options.force_main == ForceMainEquation::HazenWilliams => 130.0,
            // About 0.25 mm.
            Size::Friction => if m.is_si() { 0.25 } else { 0.01 },
            _ => 0.0,
        };
        // A radius below half the width is not possible.
        let start = if name.contains("radius") { height / 2.0 } else { start };
        new.geom[i] = same.filter(|v| *v > 0.0).unwrap_or(start);
    }
}

fn pump(ui: &mut Ui, s: &mut State, m: &Arc<SwmmModel>, e: &Element) {
    let Some(old) = m.pumps.iter().find(|l| l.id == e.id) else { return };
    let (mut p, mut f, u) = (old.clone(), Form::default(), units(m));
    heading(ui, "Course");
    ends(ui, s, &mut f, e, &mut p.from, &mut p.to, find_node(m));
    course(ui, s, e, p.vertices.len());
    heading(ui, "Pump");
    let mut curve = if p.curve == "*" { String::new() } else { p.curve.clone() };
    f.reference(ui, s, "Pump curve", &mut curve, Item::Curve, "Ideal pump");
    if curve.is_empty() {
        note(ui, "An ideal pump moves whatever flows into its node, to any height.");
        curve = "*".into();
    } else if let Some(c) = m.curves.iter().find(|c| c.id.eq_ignore_ascii_case(&curve)) {
        match pump_curve_meaning(c.kind) {
            Some(text) => _ = note(ui, text),
            None => warn(ui, format!("{} is not a pump curve. The simulation will not start.", c.id)),
        }
    }
    // An empty curve in the file means the same.
    if !(p.curve.is_empty() && curve == "*") {
        p.curve = curve;
    }
    f.switch(ui, "On at the start", &mut p.initially_on);
    let wet_well = m.node(&old.from).and_then(|n| n.max_depth).filter(|d| *d > 0.0).unwrap_or(f64::INFINITY);
    f.help("Water depth in the start node that switches the pump on. 0 for no switching.").number(ui, "Switch-on depth", &mut p.startup_depth, u.len, 0.0..=wet_well);
    f.help("Water depth in the start node that switches the pump off.").number(ui, "Switch-off depth", &mut p.shutoff_depth, u.len, 0.0..=wet_well);
    if p.startup_depth > 0.0 && p.shutoff_depth >= p.startup_depth {
        warn(ui, "The switch-off depth has to be below the switch-on depth.");
    }
    save(s, f, e, |m| m.pumps.iter_mut().filter(|x| x.id == e.id).for_each(|x| *x = p.clone()));
}

/// What a pump does with its curve.
pub const fn pump_curve_meaning(k: SwmmCurveType) -> Option<&'static str> {
    Some(match k {
        SwmmCurveType::Pump1 => "The flow depends on the volume in the wet well, in steps.",
        SwmmCurveType::Pump2 => "The flow depends on the depth in the wet well, in steps.",
        SwmmCurveType::Pump3 => "The flow depends on the head between both nodes.",
        SwmmCurveType::Pump4 => "The flow depends on the depth in the wet well, continuously.",
        SwmmCurveType::Pump5 => "The flow depends on the head between both nodes; control rules can change the speed.",
        _ => return None,
    })
}

const ORIFICE_SHAPES: [XsectShape; 2] = [XsectShape::Circular, XsectShape::RectClosed];

fn orifice(ui: &mut Ui, s: &mut State, m: &Arc<SwmmModel>, e: &Element) {
    let Some(old) = m.orifices.iter().find(|l| l.id == e.id) else { return };
    let (mut o, mut f, u) = (old.clone(), Form::default(), units(m));
    heading(ui, "Course");
    ends(ui, s, &mut f, e, &mut o.from, &mut o.to, find_node(m));
    course(ui, s, e, o.vertices.len());
    regulator_start(ui, m, &old.from);
    heading(ui, "Orifice");
    let mut bottom = o.kind.eq_ignore_ascii_case("BOTTOM");
    f.choice(ui, "Opening in", &mut bottom, [false, true], |b| if *b { "The bottom".into() } else { "The side wall".into() });
    if bottom != old.kind.eq_ignore_ascii_case("BOTTOM") {
        o.kind = if bottom { "BOTTOM" } else { "SIDE" }.into();
    }
    offset(ui, &mut f, m, &u, "Opening offset", &mut o.offset);
    f.choice(ui, "Shape", &mut o.section.shape, ORIFICE_SHAPES, |k| shape_name(*k).into());
    if o.section.shape != old.section.shape {
        adapt_section(&old.section, &mut o.section, m);
    }
    section_sizes(ui, s, &mut f, m, &u, &mut o.section);
    f.help("Usually about 0.65.").number(ui, "Discharge coeff.", &mut o.discharge_coeff, "", POSITIVE);
    f.help("Keeps water from flowing back.").switch(ui, "Flap gate", &mut o.flap_gate);
    f.help("Time a gate needs to open or close fully. 0 for at once.").number(ui, "Gate time", &mut o.open_close_time, "h", NOT_NEGATIVE);
    save(s, f, e, |m| m.orifices.iter_mut().filter(|x| x.id == e.id).for_each(|x| *x = o.clone()));
}

const WEIRS: [(&str, &str, XsectShape); 5] = [
    ("TRANSVERSE", "Transverse", XsectShape::RectOpen),
    ("SIDEFLOW", "Side overflow", XsectShape::RectOpen),
    ("V-NOTCH", "V-notch", XsectShape::Triangular),
    ("TRAPEZOIDAL", "Trapezoidal", XsectShape::Trapezoidal),
    ("ROADWAY", "Roadway", XsectShape::RectOpen),
];

/// Columns of `[WEIRS]` after the flap gate, with what the engine takes for a missing one.
const WEIR_EXTRA: [&str; 6] = ["0", "0", "YES", "0", "*", "*"];

fn weir_extra(w: &Weir, i: usize) -> String {
    w.extra.get(i).filter(|v| !v.is_empty()).map_or_else(|| WEIR_EXTRA[i].to_owned(), Clone::clone)
}

fn set_weir_extra(w: &mut Weir, i: usize, v: String) {
    if weir_extra(w, i) == v {
        return;
    }
    for k in w.extra.len()..=i {
        w.extra.push(WEIR_EXTRA[k].to_owned());
    }
    w.extra[i] = v;
}

fn weir(ui: &mut Ui, s: &mut State, m: &Arc<SwmmModel>, e: &Element) {
    let Some(old) = m.weirs.iter().find(|l| l.id == e.id) else { return };
    let (mut w, mut f, u) = (old.clone(), Form::default(), units(m));
    heading(ui, "Course");
    ends(ui, s, &mut f, e, &mut w.from, &mut w.to, find_node(m));
    course(ui, s, e, w.vertices.len());
    regulator_start(ui, m, &old.from);
    heading(ui, "Weir");
    let mut kind = WEIRS.iter().position(|k| k.0.eq_ignore_ascii_case(&w.kind));
    f.choice(ui, "Type", &mut kind, (0..WEIRS.len()).map(Some), |k| k.map_or("Choose a type", |i| WEIRS[i].1).into());
    let Some(at) = kind else { return save(s, f, e, |_| {}) };
    let (keyword, _, shape) = WEIRS[at];
    if !keyword.eq_ignore_ascii_case(&old.kind) {
        w.kind = keyword.into();
    }
    if w.section.shape != shape {
        // Each type of weir has one shape; the engine stops at any other.
        w.section.shape = shape;
        adapt_section(&old.section, &mut w.section, m);
        if !f.is_changed() {
            warn(ui, "The shape in the file does not belong to this type of weir. Changing any value here corrects it.");
        }
    }
    offset(ui, &mut f, m, &u, "Crest offset", &mut w.crest_offset);
    let trapezoid = shape == XsectShape::Trapezoidal;
    let [height, width, left, right] = &mut w.section.geom;
    f.help("Height of the opening above the crest.").number(ui, "Opening height", height, u.len, POSITIVE);
    let name = if shape == XsectShape::Triangular { "Top width" } else { "Crest length" };
    f.number(ui, name, width, u.len, if trapezoid { NOT_NEGATIVE } else { POSITIVE });
    if trapezoid {
        f.help("Horizontal run for each unit of height.").number(ui, "Side slope", left, "run/rise", NOT_NEGATIVE);
        *right = *left;
    }
    f.help(if m.is_si() { "For m and m³/s: about 1.84 for a sharp crest." } else { "For ft and ft³/s: about 3.33 for a sharp crest." })
        .number(ui, "Discharge coeff.", &mut w.discharge_coeff, "", NOT_NEGATIVE);
    let mut curve = Some(weir_extra(&w, 5)).filter(|c| c != "*").unwrap_or_default();
    f.help("Coefficient for each head, instead of one value.").reference(ui, s, "Coefficient curve", &mut curve, Item::Curve, "None");
    set_weir_extra(&mut w, 5, if curve.is_empty() { "*".into() } else { curve });
    if trapezoid {
        let mut v = weir_extra(&w, 1);
        text_number(&mut f, ui, "End coefficient", &mut v, "", NOT_NEGATIVE);
        set_weir_extra(&mut w, 1, v);
    }
    if matches!(keyword, "TRANSVERSE" | "TRAPEZOIDAL") {
        let mut v = parse_num(&weir_extra(&w, 0)).unwrap_or(0.0) as u32;
        f.help("Ends of the crest where the jet narrows.").count(ui, "End contractions", &mut v, 0..=2);
        set_weir_extra(&mut w, 0, v.to_string());
    }
    if keyword == "ROADWAY" {
        let mut v = weir_extra(&w, 3);
        text_number(&mut f, ui, "Road width", &mut v, u.len, NOT_NEGATIVE);
        set_weir_extra(&mut w, 3, v);
        let mut v = weir_extra(&w, 4).to_ascii_uppercase();
        f.choice(ui, "Road surface", &mut v, ["*", "PAVED", "GRAVEL"].map(String::from), |v| match v.as_str() {
            "PAVED" => "Paved".into(),
            "GRAVEL" => "Gravel".into(),
            _ => "Not given".into(),
        });
        set_weir_extra(&mut w, 4, v);
    } else {
        let mut v = !weir_extra(&w, 2).eq_ignore_ascii_case("NO");
        f.help("Above the opening the weir acts like an orifice.").switch(ui, "Can be surcharged", &mut v);
        set_weir_extra(&mut w, 2, if v { "YES" } else { "NO" }.into());
    }
    f.help("Keeps water from flowing back.").switch(ui, "Flap gate", &mut w.flap_gate);
    save(s, f, e, |m| m.weirs.iter_mut().filter(|x| x.id == e.id).for_each(|x| *x = w.clone()));
}

const RATINGS: [(&str, &str); 4] = [
    ("TABULAR/DEPTH", "Table, depth"),
    ("TABULAR/HEAD", "Table, head"),
    ("FUNCTIONAL/DEPTH", "Formula, depth"),
    ("FUNCTIONAL/HEAD", "Formula, head"),
];

fn outlet(ui: &mut Ui, s: &mut State, m: &Arc<SwmmModel>, e: &Element) {
    let Some(old) = m.outlets.iter().find(|l| l.id == e.id) else { return };
    let (mut o, mut f, u) = (old.clone(), Form::default(), units(m));
    heading(ui, "Course");
    ends(ui, s, &mut f, e, &mut o.from, &mut o.to, find_node(m));
    course(ui, s, e, o.vertices.len());
    regulator_start(ui, m, &old.from);
    heading(ui, "Outlet");
    offset(ui, &mut f, m, &u, "Outlet offset", &mut o.offset);
    // Files may leave out "/DEPTH".
    let mut at = usize::from(o.kind.starts_with("FUNC")) * 2 + usize::from(o.kind.ends_with("/HEAD"));
    let before = at;
    f.help("Depth: water above the outlet in the start node. Head: difference between both nodes.");
    f.choice(ui, "Rating", &mut at, 0..RATINGS.len(), |i| RATINGS[*i].1.into());
    if at != before {
        o.kind = RATINGS[at].0.into();
        if (at < 2) != (before < 2) {
            o.params = if at < 2 { vec![String::new()] } else { vec!["0".into(), "0".into()] };
        }
    }
    match (at < 2, o.params.as_mut_slice()) {
        (true, [c, ..]) => {
            f.reference(ui, s, "Rating curve", c, Item::Curve, "");
            if c.is_empty() {
                warn(ui, "Choose a rating curve. The simulation does not start without it.");
            }
        }
        (false, [a, b, ..]) => {
            text_number(&mut f, ui, "Coefficient A", a, "", NOT_NEGATIVE);
            text_number(&mut f, ui, "Exponent B", b, "", NOT_NEGATIVE);
            note(ui, format!("Flow in {} = A × height^B, with the height in {}.", u.flow, u.len));
        }
        _ => {}
    }
    f.help("Keeps water from flowing back.").switch(ui, "Flap gate", &mut o.flap_gate);
    save(s, f, e, |m| m.outlets.iter_mut().filter(|x| x.id == e.id).for_each(|x| *x = o.clone()));
}

// --- Areas and gages -----------------------------------------------------------------------

/// Unit of an infiltration parameter.
fn infiltration_unit(unit: &str, u: &Units) -> String {
    unit.replace("{r}", u.rain).replace("{d}", u.depth)
}

fn subcatchment(ui: &mut Ui, s: &mut State, m: &Arc<SwmmModel>, e: &Element) {
    let Some(old) = m.subcatchment(&e.id) else { return };
    let (mut a, mut f, u) = (old.clone(), Form::default(), units(m));
    heading(ui, "Rain and outlet");
    let gages = m.rain_gages.iter().map(|g| g.id.clone());
    f.choice(ui, "Rain gage", &mut a.rain_gage, gages, |g| if g.is_empty() || g == "*" { "Choose a rain gage".into() } else { g.clone() });
    let node = find_node(m);
    let areas = m.clone();
    node_row(ui, s, &mut f, e, &NODE, &mut a.outlet, |t| {
        node(t).or_else(|_| {
            let found = areas.subcatchments.iter().find(|x| x.id.eq_ignore_ascii_case(t.trim())).map(|x| x.id.clone());
            found.ok_or_else(|| format!("There is no node or subcatchment \"{}\"", t.trim()))
        })
    });
    if old.outlet.is_empty() {
        warn(ui, "Choose the node or subcatchment that receives the runoff. The simulation does not start without it.");
    }

    heading(ui, "Surface");
    f.number(ui, "Area", &mut a.area, m.options.flow_units.area_label(), POSITIVE);
    drawn_area(ui, s, m, e, old);
    f.help("Area divided by the length of the flow path over the surface.").number(ui, "Width", &mut a.width, u.len, POSITIVE);
    let width = Subcatchment::suggested_width(old.area, m.is_si());
    if (width - old.width).abs() > 0.01 * width && ui.add(Button::flat(format!("Use {} {}, as for a square", fmt_trim(width, 1), u.len))).clicked() {
        a.width = (width * 10.0).round() / 10.0;
        f.mark("Width");
    }
    f.number(ui, "Slope", &mut a.slope_pct, "%", NOT_NEGATIVE);
    ui.push_id("impervious", |ui| {
        heading(ui, "Impervious area");
        f.help("Roofs, roads and other sealed surfaces.").number(ui, "Impervious", &mut a.imperv_pct, "% of area", PERCENT);
        f.number(ui, "Manning's n", &mut a.n_imperv, "", POSITIVE);
        f.help("Rain that stays in puddles.").number(ui, "Storage depth", &mut a.s_imperv, u.depth, NOT_NEGATIVE);
        f.help("Part of the impervious area that drains at once.").number(ui, "Without storage", &mut a.pct_zero, "%", PERCENT);
    });
    ui.push_id("pervious", |ui| {
        heading(ui, "Pervious area");
        f.number(ui, "Manning's n", &mut a.n_perv, "", POSITIVE);
        f.help("Rain that stays in puddles.").number(ui, "Storage depth", &mut a.s_perv, u.depth, NOT_NEGATIVE);
    });
    heading(ui, "Runoff");
    let mut route = a.route_to.to_ascii_uppercase();
    f.help("Where the rain goes first. \"Over pervious\" lets runoff of the paved area soak into the green area.")
        .choice(ui, "Runoff path", &mut route, ["OUTLET", "IMPERVIOUS", "PERVIOUS"].map(String::from), |r| match r.as_str() {
        "IMPERVIOUS" => "Over impervious".into(),
        "PERVIOUS" => "Over pervious".into(),
        _ => "To the outlet".into(),
    });
    if !route.eq_ignore_ascii_case(&old.route_to) && !(route.is_empty() && old.route_to.is_empty()) {
        a.route_to = route;
    }
    if !a.route_to.is_empty() && !a.route_to.eq_ignore_ascii_case("OUTLET") {
        f.number(ui, "Share on this path", &mut a.pct_routed, "%", PERCENT);
    }

    heading(ui, "Infiltration");
    let project = m.options.infiltration;
    let options = std::iter::once(None).chain(InfiltrationMethod::ALL.iter().copied().map(Some));
    f.choice(ui, "Method", &mut a.infiltration_method, options, |k| match k {
        None => format!("{} (project)", project.display_name()),
        Some(k) => k.display_name().into(),
    });
    let (method, was) = (a.infiltration_method.unwrap_or(project), old.infiltration_method.unwrap_or(project));
    if method.parameters() != was.parameters() {
        // The numbers of another method mean something else.
        a.infiltration = method.defaults(m.is_si());
        s.toast(Severity::Caution, format!("Typical values for {} were filled in. Check them for the soil of {}.", method.display_name(), e.id));
    }
    a.infiltration.resize(method.parameters().len().max(a.infiltration.len()), 0.0);
    for ((name, unit), v) in method.parameters().iter().zip(&mut a.infiltration) {
        // SWMM reads this column and ignores it.
        if !name.contains("unused") {
            let range = if *name == "Curve number" { 1.0..=100.0 } else { NOT_NEGATIVE };
            f.number(ui, name, v, &infiltration_unit(unit, &u), range);
        }
    }
    let used = a.curb_length != 0.0 || !a.snow_pack.is_empty();
    group(ui, "Curbs and snow", used, |ui| {
        f.help("Only used for the build-up of pollutants.").number(ui, "Curb length", &mut a.curb_length, u.len, NOT_NEGATIVE);
        let packs = std::iter::once(String::new()).chain(sections::names(m, "SNOWPACKS"));
        f.choice(ui, "Snow pack", &mut a.snow_pack, packs, |p| if p.is_empty() { "None".into() } else { p.clone() });
    });
    if !f.is_changed() {
        return;
    }
    save(s, f, e, |m| m.subcatchment_mut(&e.id).into_iter().for_each(|x| *x = a.clone()));
}

/// Compares the entered area with the polygon.
fn drawn_area(ui: &mut Ui, s: &mut State, m: &SwmmModel, e: &Element, a: &Subcatchment) {
    let unit = m.options.flow_units.area_label();
    if a.polygon.len() < 3 {
        note(ui, "No outline on the map.");
        return;
    }
    let drawn = Subcatchment::polygon_area_in_model_units(&a.polygon, m.is_si(), s.doc.crs().as_ref());
    let same = (drawn - a.area).abs() <= 0.0006_f64.max(drawn * 1e-4);
    ui.horizontal_wrapped(|ui| {
        note(ui, format!("Area on the map: {} {unit}{}", fmt_trim(drawn, 4), if same { ", as entered" } else { "" }));
        if !same && drawn > 0.0 && ui.add(Button::new("Use map area")).clicked() {
            let area = (drawn * 1e4).round() / 1e4;
            s.doc.edit_swmm(&step("Area", e), |m| m.subcatchment_mut(&e.id).into_iter().for_each(|x| x.area = area));
        }
    });
    if s.doc.crs().is_none() && !same {
        note(ui, "The drawing has no coordinate system, so this may not be the true area.");
    }
}

/// Recording interval: hours as `h:mm` or as a number.
fn interval(text: &str) -> Result<String, String> {
    match super::form::typed_time(text)? {
        0 => Err("Must be greater than 0".into()),
        t => Ok(uyuflow_core::epanet::inp::format_time(t)),
    }
}

fn rain_gage(ui: &mut Ui, s: &mut State, m: &Arc<SwmmModel>, e: &Element) {
    let Some(old) = m.rain_gages.iter().find(|g| g.id == e.id) else { return };
    let (mut g, mut f) = (old.clone(), Form::default());
    match old.position {
        Some(_) => position(ui, s, e),
        None => _ = note(ui, "The rain gage has no place on the map. It works without one."),
    }
    heading(ui, "Rain");
    let mut from_file = matches!(g.source, RainSource::File { .. });
    f.choice(ui, "Data from", &mut from_file, [false, true], |b| if *b { "A rain file".into() } else { "A time series".into() });
    if from_file != matches!(old.source, RainSource::File { .. }) {
        g.source = match from_file {
            true => RainSource::File { path: String::new(), station: "*".into(), units: if m.is_si() { "MM" } else { "IN" }.into() },
            false => RainSource::TimeSeries(String::new()),
        };
    }
    match &mut g.source {
        RainSource::TimeSeries(t) => {
            f.row(ui, "Rain time series", |ui| reference(ui, s, "Rain time series", t, Item::Series, ""));
            if t.is_empty() {
                warn(ui, "Choose a time series. The simulation does not start without it.");
            } else if let Some(why) = memo(ui, "rain interval", (s.doc.revision(), &e.id), || gage_remark(m, old)) {
                warn(ui, why);
            }
        }
        RainSource::File { path, station, units } => {
            f.text(ui, "File", path, "path of the file");
            if ui.add(Button::flat("Choose a file…")).clicked() {
                let e = e.clone();
                s.ask_open("Rain file", &[("Rain data", &["dat", "txt", "rff"])], move |s, chosen| {
                    let chosen = chosen.display().to_string();
                    s.doc.edit_swmm(&step("Rain file", &e), |m| {
                        for g in m.rain_gages.iter_mut().filter(|g| g.id == e.id) {
                            if let RainSource::File { path, .. } = &mut g.source {
                                path.clone_from(&chosen);
                            }
                        }
                    });
                });
            }
            f.help("Name of the station in the file. * for the first one.").checked(ui, "Station", station, "*", |t| match t.trim() {
                "" => Ok("*".into()),
                t if t.contains(char::is_whitespace) => Err("Cannot contain spaces".into()),
                t => Ok(t.to_owned()),
            });
            let mut mm = units.eq_ignore_ascii_case("MM");
            f.choice(ui, "Unit in the file", &mut mm, [true, false], |b| if *b { "mm".into() } else { "in".into() });
            if mm != units.eq_ignore_ascii_case("MM") {
                *units = if mm { "MM" } else { "IN" }.into();
            }
            if path.is_empty() {
                warn(ui, "Choose the file. The simulation does not start without it.");
            }
        }
    }
    let mut format = g.format.to_ascii_uppercase();
    let depth = if m.is_si() { "mm" } else { "in" };
    f.help("Depth: rain in each interval. Total depth: rain since the start of the event.");
    f.choice(ui, "Values are", &mut format, ["INTENSITY", "VOLUME", "CUMULATIVE"].map(String::from), |k| match k.as_str() {
        "VOLUME" => format!("Depth, {depth}"),
        "CUMULATIVE" => format!("Total depth, {depth}"),
        _ => format!("Intensity, {depth}/h"),
    });
    if !format.eq_ignore_ascii_case(&old.format) {
        g.format = format;
    }
    f.row(ui, "Recording interval", |ui| {
        match fields::parsed(ui, "Recording interval", &g.interval, "", "h:mm", Align2::RIGHT_CENTER, interval) {
            Some(v) if v != g.interval => {
                g.interval = v;
                true
            }
            _ => false,
        }
    });
    f.help("Corrects snow that the wind keeps out of the gage. 1 for no correction.").number(ui, "Snow catch factor", &mut g.snow_catch, "", NOT_NEGATIVE);
    let areas = memo(ui, "gage areas", (s.doc.revision(), e), || m.subcatchments.iter().filter(|a| a.rain_gage.eq_ignore_ascii_case(&e.id)).count());
    fact(ui, "Subcatchments", areas.to_string(), "");
    save(s, f, e, |m| m.rain_gages.iter_mut().filter(|x| x.id == e.id).for_each(|x| *x = g.clone()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_volumes() {
        let mut m = SwmmModel::default();
        let size = |m: &SwmmModel, s: &StorageShape| storage_size(m, s, 3.0).unwrap();
        assert_eq!(size(&m, &StorageShape::Functional { a: 2.0, b: 1.0, c: 5.0 }), (11.0, 24.0));
        let shape = |k: &str, p| StorageShape::Geometric { keyword: k.into(), params: p };
        let (area, volume) = size(&m, &shape("CYLINDRICAL", [2.0, 2.0, 0.0]));
        assert!((area - PI).abs() < 1e-12 && (volume - 3.0 * PI).abs() < 1e-12);
        // Pit of 4 × 2 with slope 1: 10 × 8 at a depth of 3.
        let (area, volume) = size(&m, &shape("PYRAMIDAL", [4.0, 2.0, 1.0]));
        assert_eq!((area, volume), (80.0, 24.0 + 54.0 + 36.0));
        // Cone of radius 1 with slope 1: radius 4 at a depth of 3, volume πh/3·(R² + Rr + r²).
        let (area, volume) = size(&m, &shape("CONICAL", [2.0, 2.0, 1.0]));
        assert!((area - 16.0 * PI).abs() < 1e-9 && (volume - 21.0 * PI).abs() < 1e-9, "{area} {volume}");
        assert_eq!(storage_size(&m, &StorageShape::Tabular("x".into()), 3.0), None);
        let points = vec![Point2::new(0.0, 10.0), Point2::new(2.0, 20.0)];
        m.curves.push(SwmmCurve { id: "X".into(), kind: SwmmCurveType::Storage, points });
        assert_eq!(storage_size(&m, &StorageShape::Tabular("x".into()), 3.0), Some((20.0, 50.0)));
        assert_eq!(storage_size(&m, &StorageShape::Tabular("x".into()), 1.0), Some((15.0, 12.5)));
    }

    #[test]
    fn every_shape_gets_sizes_the_engine_accepts() {
        let m = SwmmModel::default();
        for &shape in XsectShape::ALL {
            let old = XSection::circular(0.5);
            let mut x = XSection { shape, ..old.clone() };
            adapt_section(&old, &mut x, &m);
            for (i, (name, size)) in sizes(shape).iter().enumerate() {
                assert!(x.geom[i] > 0.0 || !matches!(size, Size::Length | Size::Plain | Size::Friction), "{shape} {name}");
            }
            assert_eq!(x.height() > 0.0, !sizes(shape).is_empty(), "{shape}");
        }
    }

    #[test]
    fn weir_columns_are_filled_up_to_the_edited_one() {
        let mut w = Weir {
            id: "W".into(), from: "A".into(), to: "B".into(), vertices: Vec::new(), kind: "ROADWAY".into(), crest_offset: None,
            discharge_coeff: 1.0, flap_gate: false, extra: vec!["1".into()], section: XSection::circular(1.0),
        };
        set_weir_extra(&mut w, 0, "1".into());
        set_weir_extra(&mut w, 2, "YES".into());
        assert_eq!(w.extra, ["1"]);
        set_weir_extra(&mut w, 3, "7.5".into());
        assert_eq!(w.extra, ["1", "0", "YES", "7.5"]);
    }

    #[test]
    fn full_flow_by_manning() {
        let mut m = SwmmModel::sample_gravity_sewer();
        m.conduits[0].roughness = 0.013;
        // D = 0.4 m, S = 1.5/120, n = 0.013: 0.2327 m³/s
        let q = full_flow(&m, &m.conduits[0]).unwrap();
        assert!((q - 232.9).abs() < 1.0, "{q}");
    }
}
