//! DXF import: [`scan`] lists the layers for the dialog, then [`import_epanet`] / [`import_swmm`]
//! turn the chosen layers into a network. The drawing is parsed once and can be built repeatedly.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use super::build::{target_crs, to_epanet, to_swmm};
use super::dxf_parse::{Drawing, Entity, Geo, P3, add, apply, flatten, parse};
use super::fields::{Attrs, Field, Role, Shape, Value, fold};
use super::topology::{Frame, PointGrid, RawArea, RawLink, RawNetwork, RawNode, Vertex, frame_origin};
use super::{BuildOptions, GisError, ImportReport, Imported, Placement, Result};
use crate::cancel::Job;
use crate::epanet::model::EpanetModel;
use crate::geo::crs::Crs;
use crate::geometry::{BBox, Point2, distance_to_polyline, point_in_polygon, polygon_centroid};
use crate::string_enum;
use crate::swmm::model::SwmmModel;
use crate::util::parse_num;

/// Objects produced by expanding blocks before the drawing is refused; blocks can contain blocks,
/// so a small file can describe billions.
const MAX_EXPANDED: usize = 3_000_000;
const MAX_BLOCK_DEPTH: usize = 16;

string_enum! {
    /// What the texts of a layer are for.
    pub enum TextUse {
        NodeId = "Node names",
        LinkId = "Link names",
        AreaId = "Subcatchment names",
        Elevation = "Node elevations",
    }
}

/// A drawing layer. Set `role` and `text_use` before importing; layers with neither are ignored.
#[derive(Debug, Clone, PartialEq)]
pub struct DxfLayer {
    pub name: String,
    /// Neither switched off nor frozen in the drawing.
    pub visible: bool,
    pub lines: usize,
    /// Closed polylines, circles and ellipses.
    pub closed: usize,
    pub points: usize,
    pub blocks: usize,
    pub texts: usize,
    /// Lines that exist only inside blocks; they are read when blocks are exploded.
    pub lines_in_blocks: usize,
    pub has_heights: bool,
    /// Drawing units.
    pub bounds: Option<BBox>,
    pub role: Option<Role>,
    pub text_use: Option<TextUse>,
}

#[derive(Debug, Clone)]
pub struct DxfScan {
    /// Release name such as `AC1027`; empty for very old files.
    pub version: String,
    /// Unit stated by the drawing. Often left at a template's default, so show it for confirmation
    /// together with the extents.
    pub meters_per_unit: Option<f64>,
    /// Drawing units.
    pub bounds: BBox,
    pub layers: Vec<DxfLayer>,
    /// Object types that cannot be imported.
    pub skipped: BTreeMap<String, usize>,
    pub warnings: Vec<String>,
    pub source: String,
    drawing: Drawing,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DxfOptions {
    pub meters_per_unit: f64,
    /// Read the lines inside blocks, e.g. of an inserted base drawing.
    pub explode_blocks: bool,
    /// Take node elevations from the drawing's z values.
    pub z_from_drawing: bool,
    /// Farthest distance between a text and its element. Metres.
    pub text_distance_m: f64,
    /// Largest distance between a curve and the chords that replace it. Metres.
    pub chord_tolerance_m: f64,
    pub build: BuildOptions,
}

impl DxfOptions {
    pub fn new(meters_per_unit: f64) -> Self {
        Self {
            meters_per_unit,
            explode_blocks: false,
            z_from_drawing: false,
            text_distance_m: 5.0,
            chord_tolerance_m: 0.05,
            build: BuildOptions::default(),
        }
    }
}

/// Metres per drawing unit for `$INSUNITS`; `None` for 0 (unitless) and unknown codes.
pub fn insunits_meters(code: i32) -> Option<f64> {
    const US_FT: f64 = 1200.0 / 3937.0;
    Some(match code {
        1 => 0.0254,
        2 => 0.3048,
        3 => 1609.344,
        4 => 0.001,
        5 => 0.01,
        6 => 1.0,
        7 => 1000.0,
        8 => 0.0254e-6,
        9 => 0.0254e-3,
        10 => 0.9144,
        13 => 1e-6,
        14 => 0.1,
        15 => 10.0,
        16 => 100.0,
        21 => US_FT,
        22 => US_FT / 12.0,
        23 => US_FT * 3.0,
        24 => US_FT * 5280.0,
        _ => return None,
    })
}

/// What the import works with, after blocks are resolved.
enum Item {
    /// Open or closed (first point not repeated); `round` for circles and full ellipses.
    Line {
        points: Vec<P3>,
        closed: bool,
        round: bool,
    },
    Point(P3),
    Text(P3, String),
    /// Block insertion; `exploded` when its contents follow as separate items.
    Symbol {
        at: P3,
        attributes: Vec<(String, String)>,
        exploded: bool,
    },
}

struct Walk<'a> {
    d: &'a Drawing,
    /// Drawing units.
    tolerance: f64,
    explode: &'a dyn Fn(&str) -> bool,
    budget: usize,
    broken_blocks: usize,
}

impl Walk<'_> {
    /// `axes` and `origin` place block coordinates in the drawing; `parent` is the layer that
    /// objects on layer 0 of a block take over.
    fn run(
        &mut self,
        list: &[Entity],
        axes: &[P3; 3],
        origin: P3,
        parent: Option<&str>,
        depth: usize,
        f: &mut dyn FnMut(&str, bool, Item),
    ) -> Result<()> {
        let to = |p: P3| add(origin, apply(axes, p), 1.0);
        let scale = axes.iter().map(|a| a[0].hypot(a[1])).fold(1e-9, f64::max);
        for e in list {
            self.budget = self.budget.checked_sub(1).ok_or_else(|| {
                GisError::Unsupported(
                    "The blocks of this drawing contain too many objects. Import it without exploding blocks.".into(),
                )
            })?;
            let layer = if e.layer == "0" { parent.unwrap_or("0") } else { e.layer.as_str() };
            match &e.geo {
                Geo::Point(p) => f(layer, depth > 0, Item::Point(to(*p))),
                Geo::Text { at, text } => f(layer, depth > 0, Item::Text(to(*at), text.clone())),
                Geo::Insert { at, block, axes: own, columns, rows, step, attributes } => {
                    let content = self.d.blocks.get(block);
                    let explode = depth < MAX_BLOCK_DEPTH && content.is_some() && (self.explode)(layer);
                    self.broken_blocks += usize::from(content.is_none());
                    for (c, r) in (0..*columns).flat_map(|c| (0..*rows).map(move |r| (c, r))) {
                        let cell = [f64::from(c) * step.0, f64::from(r) * step.1, 0.0];
                        let place = add(*at, apply(own, cell), 1.0);
                        f(
                            layer,
                            depth > 0,
                            Item::Symbol { at: to(place), attributes: attributes.clone(), exploded: explode },
                        );
                        if let Some(b) = content.filter(|_| explode) {
                            let inner = own.map(|a| apply(axes, a));
                            let start = add(to(place), apply(&inner, b.base), -1.0);
                            self.run(&b.entities, &inner, start, Some(layer), depth + 1, f)?;
                        }
                    }
                }
                curve => {
                    if let Some((points, closed)) = flatten(curve, self.tolerance / scale) {
                        let round = closed && matches!(curve, Geo::Arc { .. });
                        f(layer, depth > 0, Item::Line { points: points.into_iter().map(to).collect(), closed, round });
                    }
                }
            }
        }
        Ok(())
    }
}

const WORLD: [P3; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

fn xy(p: P3) -> Point2 {
    Point2::new(p[0], p[1])
}

pub fn scan(path: &Path, job: &Job) -> Result<DxfScan> {
    let mut s = scan_bytes(&std::fs::read(path)?, job)?;
    s.source = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    Ok(s)
}

pub fn scan_bytes(bytes: &[u8], job: &Job) -> Result<DxfScan> {
    let drawing = parse(bytes, job)?;
    let blank = |name: &str| DxfLayer {
        name: name.to_owned(),
        visible: true,
        lines: 0,
        closed: 0,
        points: 0,
        blocks: 0,
        texts: 0,
        lines_in_blocks: 0,
        has_heights: false,
        bounds: None,
        role: None,
        text_use: None,
    };
    // Layer names are not case-sensitive.
    let mut layers: BTreeMap<String, DxfLayer> = BTreeMap::new();
    for (name, visible) in &drawing.layers {
        layers.insert(name.to_uppercase(), DxfLayer { visible: *visible, ..blank(name) });
    }
    let mut walk =
        Walk { d: &drawing, tolerance: f64::INFINITY, explode: &|_| true, budget: MAX_EXPANDED, broken_blocks: 0 };
    let mut count =
        |layer: &str, in_block: bool, item: Item| {
            let l = layers.entry(layer.to_uppercase()).or_insert_with(|| blank(layer));
            let points: &[P3] = match &item {
                Item::Line { points, .. } => points,
                Item::Point(p) | Item::Text(p, _) | Item::Symbol { at: p, .. } => std::slice::from_ref(p),
            };
            if in_block {
                l.lines_in_blocks += usize::from(matches!(item, Item::Line { .. }));
                return;
            }
            l.has_heights |= points.iter().any(|p| p[2].abs() > 1e-9);
            let b =
                BBox::from_points(points.iter().map(|p| xy(*p)).chain(
                    l.bounds.iter().flat_map(|b| [Point2::new(b.min_x, b.min_y), Point2::new(b.max_x, b.max_y)]),
                ));
            l.bounds = b;
            match item {
                Item::Line { closed: true, .. } => l.closed += 1,
                Item::Line { .. } => l.lines += 1,
                Item::Point(_) => l.points += 1,
                Item::Text(..) => l.texts += 1,
                Item::Symbol { .. } => l.blocks += 1,
            }
        };
    let walked = walk.run(&drawing.entities, &WORLD, [0.0; 3], None, 0, &mut count);
    let mut warnings = drawing.warnings.clone();
    if let Err(e) = walked {
        warnings.push(e.to_string());
    }
    if walk.broken_blocks > 0 {
        warnings.push(format!(
            "{} block insertions refer to blocks that are not in the file (external references).",
            walk.broken_blocks
        ));
    }
    let mut layers: Vec<DxfLayer> = layers
        .into_values()
        .filter(|l| l.lines + l.closed + l.points + l.blocks + l.texts + l.lines_in_blocks > 0)
        .collect();
    let corners = layers
        .iter()
        .filter_map(|l| l.bounds)
        .flat_map(|b| [Point2::new(b.min_x, b.min_y), Point2::new(b.max_x, b.max_y)]);
    let Some(bounds) = BBox::from_points(corners) else {
        return Err(GisError::Empty("The drawing contains no lines, points, blocks or texts in model space.".into()));
    };
    for l in &mut layers {
        (l.role, l.text_use) = suggest(l);
    }
    if layers.iter().all(|l| l.role.is_none()) {
        let mut with_lines = layers.iter_mut().filter(|l| l.lines > 0 && l.visible);
        if let (Some(only), None) = (with_lines.next(), with_lines.next()) {
            only.role = Some(Role::Pipe);
        }
    }
    Ok(DxfScan {
        version: drawing.version.clone(),
        meters_per_unit: drawing.units.and_then(insunits_meters),
        bounds,
        layers,
        skipped: drawing.skipped.clone(),
        warnings,
        source: "DXF drawing".into(),
        drawing,
    })
}

/// Role and text use a layer's name and contents point to. Names that say nothing stay unassigned.
fn suggest(l: &DxfLayer) -> (Option<Role>, Option<TextUse>) {
    /// Layers of this application's own drawings that show no model geometry, only symbols,
    /// background or annotation.
    const NOT_NETWORK: [&str; 12] = [
        "UYU_PIPES_LATERALS",
        "UYU_PUMPS",
        "UYU_VALVES",
        "UYU_ISOLATION_VALVES",
        "UYU_HYDRANTS",
        "UYU_METERS",
        "UYU_SUBCATCHMENT_OUTLETS",
        "UYU_ROADS",
        "UYU_ROAD_NAMES",
        "UYU_GRID_COORDS",
        "UYU_TITLE_BLOCK",
        "UYU_LABELS_PIPES",
    ];
    let name = l.name.to_uppercase();
    if NOT_NETWORK.contains(&name.as_str()) || name.starts_with("UYU_BLDG") {
        return (None, (name == "UYU_LABELS_PIPES" && l.texts > 0).then_some(TextUse::LinkId));
    }
    let role = if !l.visible {
        None
    } else {
        [(Shape::Line, l.lines > 0), (Shape::Area, l.closed > 0), (Shape::Point, l.points + l.blocks + l.closed > 0)]
            .into_iter()
            .filter(|(_, any)| *any)
            .find_map(|(shape, _)| Role::guess_shape(&l.name, shape))
    };
    if l.texts == 0 {
        return (role, None);
    }
    let folded = fold(&l.name);
    let has = |words: &[&str]| folded.split(|c: char| !c.is_alphanumeric()).any(|w| words.contains(&w));
    let by_shape = |s| match s {
        Shape::Point => TextUse::NodeId,
        Shape::Line => TextUse::LinkId,
        Shape::Area => TextUse::AreaId,
    };
    let text_use = if has(&["kot", "kotu", "kotlar", "elev", "elevation", "elevations", "level", "levels"]) {
        Some(TextUse::Elevation)
    } else {
        role.or_else(|| Role::guess(&l.name)).map(|r| by_shape(r.shape()))
    };
    (role, text_use)
}

/// First word of a label: "SC-1 1.00ha 50%" names SC-1.
fn label_name(text: &str) -> String {
    text.split_whitespace().next().unwrap_or_default().trim_end_matches([':', ';', ',']).to_owned()
}

/// The number in a height label such as "K=102,35 m"; `None` with no number or several.
fn label_number(text: &str) -> Option<f64> {
    let mut found = None;
    let is_part = |c: char| c.is_ascii_digit() || c == '.' || c == ',';
    let mut rest = text;
    while let Some(start) = rest.find(|c: char| c.is_ascii_digit()) {
        let negative = rest[..start].ends_with('-') && !rest[..start - 1].ends_with(char::is_alphanumeric);
        let len = rest[start..].find(|c| !is_part(c)).unwrap_or(rest.len() - start);
        let token = rest[start..start + len].trim_end_matches(['.', ',']);
        // One separator is a decimal mark in either notation; more would be ambiguous.
        let v = parse_num(&token.replace(',', "."))?;
        if found.replace(if negative { -v } else { v }).is_some() {
            return None;
        }
        rest = &rest[start + len..];
    }
    found
}

type Texts = Vec<(Point2, String)>;

/// Pairs each target with its closest text; every text and every target is used once.
fn match_texts(texts: &Texts, targets: &[Point2], radius: f64) -> Vec<(usize, usize)> {
    let mut grid = PointGrid::sized_for(targets, radius.max(1e-6));
    targets.iter().for_each(|t| {
        grid.insert(*t);
    });
    let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
    for (i, (p, _)) in texts.iter().enumerate() {
        for j in grid.near(BBox::new(p.x, p.y, p.x, p.y).expanded(radius)) {
            let d = targets[j].distance(*p);
            if d <= radius {
                pairs.push((d, i, j));
            }
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))));
    let (mut text_used, mut target_used) = (vec![false; texts.len()], vec![false; targets.len()]);
    pairs
        .into_iter()
        .filter(|&(_, i, j)| {
            let free = !text_used[i] && !target_used[j];
            if free {
                (text_used[i], target_used[j]) = (true, true);
            }
            free
        })
        .map(|(_, i, j)| (i, j))
        .collect()
}

impl DxfScan {
    /// `project_mpl`: metres per project length unit, in which height labels are written.
    fn network(
        &self,
        crs: Option<&Crs>,
        project_mpl: f64,
        o: &DxfOptions,
        job: &Job,
    ) -> Result<(RawNetwork, ImportReport)> {
        if !(o.meters_per_unit.is_finite() && o.meters_per_unit > 0.0) {
            return Err(GisError::Invalid("Enter the length of one drawing unit in metres.".into()));
        }
        let layers: HashMap<String, &DxfLayer> = self
            .layers
            .iter()
            .filter(|l| l.role.is_some() || l.text_use.is_some())
            .map(|l| (l.name.to_uppercase(), l))
            .collect();
        if !self.layers.iter().any(|l| l.role.is_some()) {
            return Err(GisError::Empty("Assign at least one layer to nodes, pipes or subcatchments.".into()));
        }
        // Drawing units to map units. Degrees are never scaled.
        let k = match crs {
            Some(Crs::Wgs84) => 1.0,
            Some(Crs::Local { meters_per_unit, .. }) => o.meters_per_unit / meters_per_unit,
            Some(_) => o.meters_per_unit,
            None => o.meters_per_unit / project_mpl,
        };
        let tolerance = (o.chord_tolerance_m.max(1e-4) / o.meters_per_unit)
            * if crs.is_some_and(Crs::is_geographic) { 9e-6 } else { 1.0 };
        let mut raw = RawNetwork { source: self.source.clone(), ..RawNetwork::default() };
        let mut rep =
            ImportReport { warnings: self.warnings.clone(), skipped: self.skipped.clone(), ..ImportReport::default() };
        let mut texts: BTreeMap<TextUse, Texts> = BTreeMap::new();
        let (mut flat, mut heights) = (0usize, 0usize);
        let explode = |layer: &str| {
            // Blocks on node layers are symbols whatever they contain.
            o.explode_blocks
                && layers.get(&layer.to_uppercase()).and_then(|l| l.role).is_none_or(|r| r.shape() != Shape::Point)
        };
        let mut walk = Walk { d: &self.drawing, tolerance, explode: &explode, budget: MAX_EXPANDED, broken_blocks: 0 };
        let mut take = |layer: &str, _: bool, item: Item| {
            let Some(l) = layers.get(&layer.to_uppercase()) else { return };
            let map = |p: P3| Point2::new(p[0] * k, p[1] * k);
            // Objects drawn in plan lie at exactly 0.
            let height = |p: P3| (o.z_from_drawing && p[2] != 0.0).then_some(p[2] * o.meters_per_unit);
            let mut note = |p: &[P3]| if p.iter().all(|p| p[2] == 0.0) { flat += 1 } else { heights += 1 };
            let mut node = |at: P3, attributes: &[(String, String)]| {
                let mut attrs = Attrs::default();
                for (tag, value) in attributes {
                    attrs.insert(tag, Value::text(value.as_str()));
                }
                let name = attrs.text(Field::Id).unwrap_or_default();
                note(&[at]);
                raw.nodes.push(RawNode { role: l.role, name, at: map(at), z: height(at), attrs });
            };
            match (item, l.role.map(Role::shape)) {
                (Item::Text(at, text), _) => {
                    if let Some(u) = l.text_use {
                        texts.entry(u).or_default().push((map(at), text));
                    }
                }
                (_, None) => {}
                (Item::Point(p), Some(Shape::Point)) => node(p, &[]),
                (Item::Symbol { at, attributes, .. }, Some(Shape::Point)) => node(at, &attributes),
                (Item::Line { points, closed: true, .. }, Some(Shape::Point)) => {
                    let n = points.len() as f64;
                    node(points.iter().fold([0.0; 3], |a, p| add(a, *p, 1.0 / n)), &[]);
                }
                (Item::Line { .. }, Some(Shape::Point)) => rep.skip("open lines on node layers", 1),
                (Item::Line { round: true, .. }, Some(Shape::Line)) => rep.skip("circles on link layers", 1),
                (Item::Line { mut points, closed, .. }, Some(Shape::Line)) => {
                    if closed {
                        points.push(points[0]);
                    }
                    note(&points);
                    let path = points.iter().map(|p| Vertex { p: map(*p), z: height(*p) }).collect();
                    raw.links.push(RawLink { role: l.role, name: String::new(), path, attrs: Attrs::default() });
                }
                (Item::Line { points, closed, .. }, Some(Shape::Area)) => {
                    // Outlines are often closed by drawing back to the start instead of by the flag;
                    // the reader has already recognised those.
                    if closed && points.len() >= 3 {
                        raw.areas.push(RawArea {
                            name: String::new(),
                            ring: points.iter().map(|p| map(*p)).collect(),
                            attrs: Attrs::default(),
                        });
                    } else {
                        rep.skip("open lines on subcatchment layers", 1);
                    }
                }
                (Item::Symbol { exploded: true, .. }, _) => {}
                (Item::Point(_) | Item::Symbol { .. }, _) => {
                    rep.skip("points and blocks on link or subcatchment layers", 1)
                }
            }
        };
        walk.run(&self.drawing.entities, &WORLD, [0.0; 3], None, 0, &mut take)?;
        job.set_progress(0.3);
        if o.z_from_drawing && heights == 0 {
            rep.warnings.push("The drawing is flat: it contains no heights to use as elevations.".into());
        } else if o.z_from_drawing && flat > 0 {
            rep.warnings.push(format!("{flat} objects are drawn at height 0 and were treated as having no elevation."));
        }
        if job.is_cancelled() {
            return Err(GisError::Cancelled);
        }
        apply_texts(&mut raw, &texts, crs, project_mpl, o, &mut rep);
        job.set_progress(0.5);
        Ok((raw, rep))
    }
}

fn apply_texts(
    raw: &mut RawNetwork,
    texts: &BTreeMap<TextUse, Texts>,
    crs: Option<&Crs>,
    project_mpl: f64,
    o: &DxfOptions,
    rep: &mut ImportReport,
) {
    let frame = Frame::new(crs, project_mpl, frame_origin(raw));
    let radius = if o.text_distance_m.is_finite() { o.text_distance_m.clamp(0.0, 1000.0) } else { 5.0 };
    let tol = if o.build.snap_tolerance_m.is_finite() { o.build.snap_tolerance_m.max(1e-6) } else { 1.0 };
    let metric = |u: TextUse| -> Texts {
        texts.get(&u).into_iter().flatten().map(|(p, s)| (frame.metric(*p), s.clone())).collect()
    };

    for (use_, what) in [(TextUse::NodeId, "node names"), (TextUse::Elevation, "height labels")] {
        let mut list = metric(use_);
        let mut values = Vec::new();
        if use_ == TextUse::Elevation {
            let before = list.len();
            list.retain(|(_, s)| label_number(s).map(|v| values.push(v)).is_some());
            rep.skip("height labels without exactly one number", before - list.len());
        } else {
            list.retain(|(_, s)| !label_name(s).is_empty());
        }
        if list.is_empty() {
            continue;
        }
        // Symbols first, then line ends that have no symbol.
        let mut targets: Vec<Point2> = raw.nodes.iter().map(|n| frame.metric(n.at)).collect();
        let mut grid = PointGrid::sized_for(&targets, tol);
        targets.iter().for_each(|t| {
            grid.insert(*t);
        });
        let mut ends: Vec<Point2> = Vec::new();
        for v in raw.links.iter().flat_map(|l| [l.path.first(), l.path.last()]).flatten() {
            let p = frame.metric(v.p);
            if grid.nearest(p, tol).is_none() {
                grid.insert(p);
                targets.push(p);
                ends.push(v.p);
            }
        }
        let symbols = raw.nodes.len();
        let pairs = match_texts(&list, &targets, radius);
        rep.skip(
            format!("{what} farther than {} m from a node", crate::util::fmt_trim(radius, 2)),
            list.len() - pairs.len(),
        );
        for (i, j) in pairs {
            let n = if j < symbols {
                &mut raw.nodes[j]
            } else {
                raw.nodes.push(RawNode { role: Some(Role::Junction), at: ends[j - symbols], ..RawNode::default() });
                raw.nodes.last_mut().expect("just added")
            };
            if use_ == TextUse::Elevation {
                n.z = Some(values[i] * project_mpl);
            } else if n.name.is_empty() {
                n.name = label_name(&list[i].1);
            }
        }
    }

    let names = metric(TextUse::LinkId);
    if !names.is_empty() {
        // Sample points along the lines find candidates; the exact distance decides.
        let step = radius.max(0.5);
        let lines: Vec<Vec<Point2>> =
            raw.links.iter().map(|l| l.path.iter().map(|v| frame.metric(v.p)).collect()).collect();
        let mut samples: Vec<(Point2, usize)> = Vec::new();
        for (i, l) in lines.iter().enumerate() {
            for w in l.windows(2) {
                let n = (w[0].distance(w[1]) / step).ceil().clamp(1.0, 2000.0) as usize;
                samples.extend((0..=n).map(|k| (w[0].lerp(w[1], k as f64 / n as f64), i)));
            }
        }
        let mut grid = PointGrid::sized_for(&samples.iter().map(|s| s.0).collect::<Vec<_>>(), step);
        samples.iter().for_each(|s| {
            grid.insert(s.0);
        });
        let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
        for (t, (p, _)) in names.iter().enumerate() {
            let mut near: Vec<usize> = grid
                .near(BBox::new(p.x, p.y, p.x, p.y).expanded(radius + step))
                .into_iter()
                .map(|i| samples[i].1)
                .collect();
            near.dedup();
            near.sort_unstable();
            near.dedup();
            pairs.extend(
                near.into_iter().map(|l| (distance_to_polyline(*p, &lines[l]), t, l)).filter(|x| x.0 <= radius),
            );
        }
        pairs.sort_by(|a, b| a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))));
        let mut used = vec![false; names.len()];
        for (_, t, l) in pairs {
            if !used[t] && raw.links[l].name.is_empty() {
                raw.links[l].name = label_name(&names[t].1);
                used[t] = true;
            }
        }
        rep.skip(
            format!("link names farther than {} m from a line", crate::util::fmt_trim(radius, 2)),
            used.iter().filter(|u| !**u).count(),
        );
    }

    let names = metric(TextUse::AreaId);
    if !names.is_empty() && !raw.areas.is_empty() {
        let mut grid = PointGrid::sized_for(&names.iter().map(|n| n.0).collect::<Vec<_>>(), 1.0);
        names.iter().for_each(|n| {
            grid.insert(n.0);
        });
        for a in &mut raw.areas {
            let ring: Vec<Point2> = a.ring.iter().map(|p| frame.metric(*p)).collect();
            let (Some(b), Some(c)) = (BBox::from_points(ring.iter().copied()), polygon_centroid(&ring)) else {
                continue;
            };
            let inside = grid.near(b).into_iter().filter(|&i| point_in_polygon(names[i].0, &ring));
            if let Some(i) = inside.min_by(|&i, &j| names[i].0.distance(c).total_cmp(&names[j].0.distance(c))) {
                a.name = label_name(&names[i].1);
            }
        }
    }
}

/// Adds the assigned layers to `base` (an existing project, or a new one with the wanted units).
pub fn import_epanet(
    s: &DxfScan,
    base: EpanetModel,
    place: &Placement,
    o: &DxfOptions,
    job: &Job,
) -> Result<Imported<EpanetModel>> {
    let crs = target_crs(&base.settings.crs, base.is_empty(), place)?;
    let (raw, rep) = s.network(crs.as_ref(), base.hydraulics.flow_units.meters_per_length(), o, job)?;
    to_epanet(raw, base, crs.as_ref(), &o.build, job, rep)
}

/// See [`import_epanet`].
pub fn import_swmm(
    s: &DxfScan,
    base: SwmmModel,
    place: &Placement,
    o: &DxfOptions,
    job: &Job,
) -> Result<Imported<SwmmModel>> {
    let crs = target_crs(&base.settings.crs, base.is_empty(), place)?;
    let (raw, rep) = s.network(crs.as_ref(), base.options.flow_units.meters_per_length(), o, job)?;
    to_swmm(raw, base, crs.as_ref(), &o.build, job, rep)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::epanet::EpanetEngine;
    use crate::epanet::model::HeadlossFormula;
    use crate::gis::ZMeaning;
    use crate::swmm::SwmmEngine;
    use crate::swmm::model::SwmmFlowUnit;
    use crate::units::FlowUnit;

    fn dxf(insunits: i32, blocks: &str, entities: &str) -> String {
        format!(
            "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1015\n9\n$INSUNITS\n70\n{insunits}\n0\nENDSEC\n\
             0\nSECTION\n2\nBLOCKS\n{blocks}0\nENDSEC\n0\nSECTION\n2\nENTITIES\n{entities}0\nENDSEC\n0\nEOF\n"
        )
    }

    fn line(layer: &str, a: P3, b: P3) -> String {
        format!(
            "0\nLINE\n8\n{layer}\n10\n{}\n20\n{}\n30\n{}\n11\n{}\n21\n{}\n31\n{}\n",
            a[0], a[1], a[2], b[0], b[1], b[2]
        )
    }

    fn text(layer: &str, x: f64, y: f64, s: &str) -> String {
        format!("0\nTEXT\n8\n{layer}\n10\n{x}\n20\n{y}\n40\n1\n1\n{s}\n")
    }

    fn polygon(layer: &str, flag: u8, p: &[(f64, f64)]) -> String {
        let v: String = p.iter().map(|(x, y)| format!("10\n{x}\n20\n{y}\n")).collect();
        format!("0\nLWPOLYLINE\n8\n{layer}\n90\n{}\n70\n{flag}\n{v}", p.len())
    }

    fn read(text: &str) -> DxfScan {
        scan_bytes(text.as_bytes(), &Job::default()).unwrap()
    }

    fn water(s: &DxfScan, o: &DxfOptions) -> Imported<EpanetModel> {
        let base = EpanetModel::new_project(FlowUnit::Lps, HeadlossFormula::HazenWilliams);
        import_epanet(s, base, &Placement::Local, o, &Job::default()).unwrap()
    }

    fn sewer(s: &DxfScan, o: &DxfOptions) -> Imported<SwmmModel> {
        import_swmm(s, SwmmModel::new_project(SwmmFlowUnit::Cms), &Placement::Local, o, &Job::default()).unwrap()
    }

    #[test]
    fn lines_are_snapped_split_and_deduplicated() {
        let e = [
            line("BORU", [0.0; 3], [100.0, 0.0, 0.0]),
            line("BORU", [100.3, 0.2, 0.0], [100.0, 80.0, 0.0]),
            line("BORU", [50.0, 0.4, 0.0], [50.0, 40.0, 0.0]),
            line("BORU", [100.0, 0.0, 0.0], [0.0; 3]),
            line("YOL", [0.0, 5.0, 0.0], [100.0, 5.0, 0.0]),
        ]
        .concat();
        let s = read(&dxf(6, "", &e));
        assert_eq!(
            s.layers.iter().map(|l| (l.name.as_str(), l.lines, l.role)).collect::<Vec<_>>(),
            [("BORU", 4, Some(Role::Pipe)), ("YOL", 1, None)]
        );
        let r = water(&s, &DxfOptions::new(s.meters_per_unit.unwrap()));
        assert_eq!((r.model.junctions.len(), r.model.pipes.len()), (5, 4), "{:?}", r.report);
        assert_eq!(r.report.skipped["lines drawn twice"], 2);
        let mut lengths: Vec<f64> = r.model.pipes.iter().map(|p| p.length.round()).collect();
        lengths.sort_by(f64::total_cmp);
        assert_eq!(lengths, [40.0, 50.0, 50.0, 80.0]);
        assert!(r.report.warnings.iter().any(|w| w.contains("5 nodes have no elevation")), "{:?}", r.report.warnings);
        assert_eq!(r.report.crs, None);
        // Importing the same drawing again adds nothing.
        let again = import_epanet(&s, r.model, &Placement::Local, &DxfOptions::new(1.0), &Job::default());
        assert!(matches!(again, Err(GisError::Empty(ref m)) if m.contains("drawn twice")), "{again:?}");
    }

    #[test]
    fn units_scale_coordinates_and_lengths() {
        // 100 m drawn in millimetres.
        let s = read(&dxf(4, "", &line("PIPES", [0.0; 3], [100_000.0, 0.0, 0.0])));
        assert_eq!(s.meters_per_unit, Some(0.001));
        let r = water(&s, &DxfOptions::new(0.001));
        assert_eq!((r.model.pipes[0].length, r.model.junctions[1].x), (100.0, 100.0));
        // The same in a US project: 328.084 ft.
        let base = EpanetModel::new_project(FlowUnit::Gpm, HeadlossFormula::HazenWilliams);
        let r = import_epanet(&s, base, &Placement::Local, &DxfOptions::new(0.001), &Job::default()).unwrap();
        assert!((r.model.pipes[0].length - 328.084).abs() < 0.001, "{}", r.model.pipes[0].length);
        assert_eq!(read(&dxf(0, "", &line("PIPES", [0.0; 3], [1.0, 0.0, 0.0]))).meters_per_unit, None);
    }

    #[test]
    fn catchment_plan_becomes_a_sewer_model() {
        let e = [
            polygon("UYU_SUBCATCHMENTS", 1, &[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)]),
            // Closed by drawing back to the start, not by the flag.
            polygon("UYU_SUBCATCHMENTS", 0, &[(200.0, 0.0), (300.0, 0.0), (300.0, 50.0), (200.0, 50.0), (200.0, 0.0)]),
            text("UYU_SUBCATCHMENT_LABELS", 40.0, 50.0, "SC-1 1.00ha 50%%%"),
            text("UYU_SUBCATCHMENT_LABELS", 250.0, 20.0, "Güney"),
            line("UYU_PIPES_MAINS", [50.0, -5.0, 102.0], [150.0, -5.0, 101.0]),
            line("UYU_PIPES_MAINS", [150.0, -5.0, 101.0], [250.0, -5.0, 99.5]),
            text("UYU_LABELS_NODES", 51.0, -4.0, "B1 E:102"),
            line("UYU_ROADS", [0.0, -9.0, 0.0], [300.0, -9.0, 0.0]),
        ]
        .concat();
        let mut s = read(&dxf(6, "", &e));
        s.layers.iter_mut().find(|l| l.name == "UYU_LABELS_NODES").unwrap().text_use = Some(TextUse::NodeId);
        let mut o = DxfOptions { z_from_drawing: true, ..DxfOptions::new(1.0) };
        o.build.z_meaning = ZMeaning::Invert;
        let Imported { mut model, report } = sewer(&s, &o);
        assert_eq!(
            model.subcatchments.iter().map(|s| (s.id.as_str(), s.area)).collect::<Vec<_>>(),
            [("SC-1", 1.0), ("Güney", 0.5)]
        );
        assert_eq!((model.junctions[0].id.as_str(), model.subcatchments[0].outlet.as_str()), ("B1", "B1"));
        assert_eq!(
            (model.junctions.len(), model.outfalls.len(), model.conduits.len(), model.rain_gages.len()),
            (2, 1, 2, 1)
        );
        assert_eq!(model.outfalls[0].invert, 99.5, "{report:?}");
        model.junctions[0].inflow.baseline = 0.01;
        assert!(SwmmEngine::run(&model).unwrap().continuity.flow.abs() < 5.0);
    }

    #[test]
    fn manhole_blocks_carry_their_data() {
        let block = "0\nBLOCK\n8\n0\n2\nBaca\n70\n0\n10\n0\n20\n0\n0\nCIRCLE\n8\n0\n10\n0\n20\n0\n40\n0.5\n0\nENDBLK\n";
        let insert = |x: f64, id: &str, rim: &str| {
            format!(
                "0\nINSERT\n8\nBACALAR\n66\n1\n2\nBACA\n10\n{x}\n20\n0\n0\nATTRIB\n8\nBACALAR\n10\n0\n20\n0\n40\n1\n1\n{id}\n2\nAD\n\
             0\nATTRIB\n8\nBACALAR\n10\n0\n20\n0\n40\n1\n1\n{rim}\n2\nKAPAK_KOTU\n0\nSEQEND\n8\nBACALAR\n"
            )
        };
        let e = [
            insert(0.0, "Ş-1", "100,50"),
            insert(40.0, "Ş-2", "99.80"),
            line("KANAL", [0.1, 0.0, 0.0], [40.0, 0.2, 0.0]),
        ]
        .concat();
        let (bytes, _): (Vec<u8>, ()) = (
            dxf(6, block, &e)
                .chars()
                .map(|c| match c {
                    'Ş' => 0xDE,
                    c => c as u8,
                })
                .collect(),
            (),
        );
        let s = scan_bytes(&bytes, &Job::default()).unwrap();
        assert_eq!(
            s.layers.iter().find(|l| l.name == "BACALAR").map(|l| (l.blocks, l.role)),
            Some((2, Some(Role::Junction)))
        );
        let r = sewer(&s, &DxfOptions::new(1.0));
        let depth = r.model.defaults.max_depth;
        assert_eq!((r.model.junctions[0].id.as_str(), r.model.junctions[0].ground.raw), ("Ş-1", Some(100.5)));
        assert_eq!((r.model.outfalls[0].id.as_str(), r.model.outfalls[0].invert), ("Ş-2", 99.8 - depth));
        assert_eq!(r.model.conduits.len(), 1);
    }

    #[test]
    fn height_labels_and_link_names() {
        let e = [
            line("BORU", [0.0; 3], [100.0, 0.0, 0.0]),
            text("KOTLAR", 1.0, 1.0, "K=102,35"),
            text("KOTLAR", 99.0, 1.0, "+98.10 m"),
            text("KOTLAR", 50.0, 1.0, "101.2/99.8"),
            text("BORU", 50.0, 2.0, "H-7 DN200"),
        ]
        .concat();
        let r = water(&read(&dxf(6, "", &e)), &DxfOptions::new(1.0));
        assert_eq!(r.model.junctions.iter().map(|j| j.elevation).collect::<Vec<_>>(), [102.35, 98.1]);
        assert_eq!(r.model.pipes[0].id, "H-7");
        assert_eq!(r.report.skipped["height labels without exactly one number"], 1);
        for (t, v) in
            [("-3.5", Some(-3.5)), ("BH-12", Some(12.0)), ("1.234,5", None), ("yok", None), ("12.", Some(12.0))]
        {
            assert_eq!(label_number(t), v, "{t}");
        }
    }

    #[test]
    fn nested_blocks_are_placed_and_bombs_refused() {
        // Block B holds a line from (1,0) to (3,0) with base point (1,0); A inserts it rotated by 90°.
        let inner =
            format!("0\nBLOCK\n8\n0\n2\nB\n10\n1\n20\n0\n{}0\nENDBLK\n", line("0", [1.0, 0.0, 0.0], [3.0, 0.0, 0.0]));
        let outer = "0\nBLOCK\n8\n0\n2\nA\n10\n0\n20\n0\n0\nINSERT\n8\n0\n2\nB\n10\n10\n20\n0\n50\n90\n0\nENDBLK\n";
        let place = "0\nINSERT\n8\nPIPES\n2\nA\n10\n100\n20\n0\n41\n-2\n42\n2\n43\n2\n";
        let mut s = read(&dxf(6, &(inner + outer), place));
        assert_eq!(s.layers[0].lines_in_blocks, 1);
        s.layers[0].role = Some(Role::Pipe);
        let r = water(&s, &DxfOptions { explode_blocks: true, ..DxfOptions::new(1.0) });
        // (0,0) → (10,0) → 100 - 20 = 80; the far end lies 2 up, doubled.
        let p: Vec<(f64, f64)> =
            r.model.junctions.iter().map(|j| ((j.x * 1e6).round() / 1e6, (j.y * 1e6).round() / 1e6)).collect();
        assert_eq!(p, [(80.0, 0.0), (80.0, 4.0)]);

        let mut bomb = format!("0\nBLOCK\n2\nL0\n10\n0\n20\n0\n{}0\nENDBLK\n", line("0", [0.0; 3], [1.0, 0.0, 0.0]));
        for i in 1..12 {
            let own = format!("0\nINSERT\n8\n0\n2\nL{}\n10\n0\n20\n0\n", i - 1).repeat(10);
            bomb += &format!("0\nBLOCK\n2\nL{i}\n10\n0\n20\n0\n{own}0\nENDBLK\n");
        }
        let s = read(&dxf(6, &bomb, "0\nINSERT\n8\nPIPES\n2\nL11\n10\n0\n20\n0\n"));
        assert!(s.warnings.iter().any(|w| w.contains("too many objects")), "{:?}", s.warnings);
        // A block that contains itself ends at the depth limit.
        read(&dxf(
            6,
            "0\nBLOCK\n2\nR\n10\n0\n20\n0\n0\nINSERT\n8\n0\n2\nR\n10\n1\n20\n0\n0\nENDBLK\n",
            "0\nINSERT\n8\nP\n2\nR\n10\n0\n20\n0\n",
        ));
    }

    #[test]
    fn local_drawings_do_not_fit_a_zone() {
        let s = read(&dxf(6, "", &line("PIPES", [0.0; 3], [100.0, 0.0, 0.0])));
        let base = || EpanetModel::new_project(FlowUnit::Lps, HeadlossFormula::HazenWilliams);
        let tm = Placement::Crs(Crs::turef(30));
        let r = import_epanet(&s, base(), &tm, &DxfOptions::new(1.0), &Job::default());
        assert!(matches!(r, Err(GisError::CrsMismatch(_))));
        let s = read(&dxf(6, "", &line("PIPES", [500_000.0, 4_400_000.0, 0.0], [500_100.0, 4_400_000.0, 0.0])));
        let r = import_epanet(&s, base(), &tm, &DxfOptions::new(1.0), &Job::default()).unwrap();
        assert_eq!((r.model.settings.crs, r.model.pipes[0].length), (Some(Crs::turef(30)), 100.0));
    }

    #[test]
    fn large_drawing_is_fast() {
        // 71 x 71 streets: 9,940 pipes, 5,041 nodes, drawn as long lines that have to be split.
        let mut e = String::new();
        for i in 0..71 {
            let c = f64::from(i) * 50.0;
            e += &line("BORU", [c, 0.0, 0.0], [c, 3500.0, 0.0]);
            for j in 0..70 {
                e += &line("BORU", [f64::from(j) * 50.0, c, 0.0], [f64::from(j + 1) * 50.0, c, 0.0]);
            }
        }
        // One stray object far away must not ruin the spatial index.
        e += &line("BORU", [9e6, 9e6, 0.0], [9e6 + 10.0, 9e6, 0.0]);
        let start = std::time::Instant::now();
        let r = water(&read(&dxf(6, "", &e)), &DxfOptions::new(1.0));
        assert_eq!((r.model.junctions.len(), r.model.pipes.len()), (5043, 9941), "{:?}", r.report);
        assert!(start.elapsed().as_secs_f64() < 5.0, "{:?}", start.elapsed());
        assert!(!r.report.warnings.is_empty());
    }

    #[test]
    fn imported_plan_with_a_source_runs() {
        let e = [
            "0\nCIRCLE\n8\nKAYNAK\n10\n0\n20\n0\n30\n60\n40\n2\n".to_owned(),
            polygon("BORU", 0, &[(0.0, 0.0), (50.0, 10.0), (100.0, 0.0)]),
        ]
        .concat();
        let s = read(&dxf(6, "", &e));
        let mut r = water(&s, &DxfOptions { z_from_drawing: true, ..DxfOptions::new(1.0) }).model;
        assert_eq!(
            (r.reservoirs[0].head, r.pipes[0].vertices.len(), r.pipes[0].start == r.reservoirs[0].id),
            (60.0, 1, true)
        );
        r.junctions[0].set_primary_demand(1.0);
        EpanetEngine::run(&r).unwrap();
    }
}
