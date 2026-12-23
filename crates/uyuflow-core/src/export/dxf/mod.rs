//! Plan drawing of a network as DXF, for CAD and GIS programs.
//!
//! Everything lies in model space at map coordinates. Symbols and texts are sized in millimetres
//! of paper for one plot scale. A symbol's data are invisible attributes of its block; pipes
//! carry theirs as extended data. Nothing is drawn that the model does not contain, except
//! proposals the user asked for, which have their own layers and are named as such.

mod epanet;
mod plan;
mod propose;
mod sheet;
mod swmm;
mod symbols;
#[cfg(test)]
mod tests;
mod text;
mod writer;

use std::collections::HashMap;

use crate::cancel::Job;
use crate::epanet::{EpanetModel, EpanetResults, MapUnits};
use crate::export::boq::BillOfQuantities;
use crate::geo::crs::{Crs, GeoCoord};
use crate::geo::elevation::{DerivedDataStatus, ElevationProjectMetadata};
use crate::geo::osm::OsmData;
use crate::geometry::{BBox, Point2};
use crate::series::Series;
use crate::string_enum;
use crate::swmm::{SwmmModel, SwmmResults};
use crate::units::FT_TO_M;
use crate::util::fmt_trim;

pub use propose::{HydrantRule, ProposalCount, ProposalRules, ServiceRule};
use symbols::Block;
use writer::{Attr, Layer};

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum DxfError {
    #[error("There is nothing to draw: the network has no elements with coordinates.")]
    Empty,
    #[error("Cancelled.")]
    Cancelled,
    #[error("{0}")]
    Options(String),
}

/// Fields of the title block; empty ones are printed as "not stated".
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TitleBlock {
    pub project: String,
    pub drawing: String,
    pub number: String,
    pub prepared_by: String,
    pub checked_by: String,
    pub date: String,
}

/// Contents of the text along pipes and conduits.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PipeLabels {
    pub id: bool,
    pub diameter: bool,
    pub length: bool,
    /// SWMM only: slope, and end inverts where they differ from the node inverts.
    pub slope: bool,
    /// Material that the design basis assigns to the diameter.
    pub material: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NodeLabels {
    pub id: bool,
    /// Elevation, head, ground and invert levels.
    pub levels: bool,
}

string_enum! {
    pub enum LinkResult {
        Flow = "Flow", Velocity = "Velocity",
        /// EPANET.
        UnitHeadloss = "Unit head loss",
        /// SWMM.
        Fullness = "Fullness (d/D)",
    }
}

string_enum! {
    pub enum NodeResult {
        /// EPANET.
        Pressure = "Pressure",
        Head = "Head",
        /// SWMM.
        Depth = "Water depth",
        /// SWMM.
        Flooding = "Flooding",
    }
}

/// Simulation results to show.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResultView {
    /// Reporting period; `None` = extremes of the run (least pressure, greatest of the others).
    pub period: Option<usize>,
    /// Print flow and velocity, pressure or depth.
    pub labels: bool,
    /// Colour links and nodes by value.
    pub links: Option<LinkResult>,
    pub nodes: Option<NodeResult>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DxfOptions {
    pub title: TitleBlock,
    /// Plot scale 1:N; `None` = chosen from the extent and the pipe lengths.
    pub scale: Option<f64>,
    /// Height of labels on paper.
    pub text_mm: f64,
    /// System to draw in; `None` = that of the model. Longitude/latitude is always projected,
    /// to the UTM zone of the network if nothing is chosen here.
    pub output_crs: Option<Crs>,
    /// One layer per pipe size instead of one for all.
    pub layers_by_diameter: bool,
    pub pipe_labels: PipeLabels,
    pub node_labels: NodeLabels,
    pub flow_arrows: bool,
    pub subcatchments: bool,
    /// Frame with coordinates.
    pub grid: bool,
    /// Title block, legend, notes, north arrow and scale bar.
    pub sheet: bool,
    /// Bill of quantities beside the plan.
    pub boq: bool,
    pub results: Option<ResultView>,
    /// Roads and buildings of the map data given to the export.
    pub roads: bool,
    pub buildings: bool,
    pub proposals: ProposalRules,
}

impl Default for DxfOptions {
    fn default() -> Self {
        Self {
            title: TitleBlock::default(),
            scale: None,
            text_mm: 1.8,
            output_crs: None,
            layers_by_diameter: false,
            pipe_labels: PipeLabels { id: true, diameter: true, length: true, slope: true, material: true },
            node_labels: NodeLabels { id: true, levels: true },
            flow_arrows: true,
            subcatchments: true,
            grid: true,
            sheet: true,
            boq: true,
            results: None,
            roads: true,
            buildings: true,
            proposals: ProposalRules::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DxfDrawing {
    /// The file.
    pub data: Vec<u8>,
    /// Gaps and assumptions, also printed in the drawing.
    pub notes: Vec<String>,
    /// Plot scale 1:N used for texts and symbols.
    pub scale: f64,
    pub labels: usize,
    /// Labels without a free place.
    pub labels_left_out: usize,
    pub proposals: ProposalCount,
}

/// `crs` is the system of the model's coordinates, `None` if the engineer has not stated one.
/// `map` supplies roads and buildings and needs a coordinate system.
pub fn export_epanet(
    m: &EpanetModel,
    results: Option<&EpanetResults>,
    crs: Option<&Crs>,
    map: Option<&OsmData>,
    o: &DxfOptions,
    job: &Job,
) -> Result<DxfDrawing, DxfError> {
    let stated = match m.backdrop.units {
        MapUnits::Meters => Some(1.0),
        MapUnits::Feet => Some(FT_TO_M),
        MapUnits::None | MapUnits::Degrees => None,
    };
    let frame = Frame::new(m.bounds(), crs, stated, o)?;
    plan::draw(epanet::scene(m, results, &frame, o)?, &frame, map, o, job)
}

/// See [`export_epanet`].
pub fn export_swmm(
    m: &SwmmModel,
    results: Option<&SwmmResults>,
    crs: Option<&Crs>,
    map: Option<&OsmData>,
    o: &DxfOptions,
    job: &Job,
) -> Result<DxfDrawing, DxfError> {
    let stated = m.map_units.as_deref().and_then(|u| match u.to_ascii_uppercase().as_str() {
        "METERS" => Some(1.0),
        "FEET" => Some(FT_TO_M),
        _ => None,
    });
    let frame = Frame::new(m.bounds(), crs, stated, o)?;
    plan::draw(swmm::scene(m, results, &frame, o)?, &frame, map, o, job)
}

/// Relation between map coordinates, drawing coordinates and the ground.
struct Frame {
    source: Option<Crs>,
    target: Option<Crs>,
    /// Metres on the ground per drawing unit; `None` when nobody stated it.
    metres: Option<f64>,
    insunits: i32,
    /// Direction of north, degrees counter-clockwise from +y.
    north: Option<f64>,
    /// Statements for the drawing.
    notes: Vec<String>,
}

impl Frame {
    fn new(bounds: Option<BBox>, crs: Option<&Crs>, stated: Option<f64>, o: &DxfOptions) -> Result<Self, DxfError> {
        if !(o.text_mm.is_finite() && (0.5..=20.0).contains(&o.text_mm)) {
            return Err(DxfError::Options("Enter a text height between 0.5 and 20 mm.".into()));
        }
        if o.scale.is_some_and(|s| !(s.is_finite() && s > 0.0)) {
            return Err(DxfError::Options("Enter a plot scale above 0, for example 1000 for 1:1000.".into()));
        }
        let center = bounds.ok_or(DxfError::Empty)?.center();
        let Some(crs) = crs else {
            if o.output_crs.is_some() {
                return Err(DxfError::Options(
                    "The drawing cannot be converted to another coordinate system before the project's own system is \
                    set.".into(),
                ));
            }
            let unit = match stated {
                Some(1.0) => "The file states metres as map unit.",
                Some(_) => "The file states feet as map unit.",
                None => "The map unit is not stated; the plot scale takes one drawing unit as 1 m.",
            };
            let insunits = match stated {
                Some(1.0) => 6,
                Some(_) => 2,
                None => 0,
            };
            let notes = vec![format!("Coordinate system: NOT SET. Coordinates are those of the model. {unit}")];
            return Ok(Self { source: None, target: None, metres: stated, insunits, north: None, notes });
        };
        let target = match &o.output_crs {
            Some(Crs::Wgs84) => {
                return Err(DxfError::Options(
                    "Choose a projected coordinate system for the drawing, not longitude and latitude.".into(),
                ));
            }
            Some(t) => t.clone(),
            None if *crs == Crs::Wgs84 => Crs::utm_for(crs.to_geo(center)),
            None => crs.clone(),
        };
        let geo = crs.to_geo(center);
        if !geo.is_valid() {
            return Err(DxfError::Options(format!("The coordinates of the network do not fit {}.", crs.display_name())));
        }
        let c = target.from_geo(geo);
        let mut notes = vec![format!("Coordinate system: {}.", target.display_name())];
        if target != *crs {
            notes.push(format!("Converted from {}.", crs.display_name()));
        }
        let (metres, north) = match &target {
            Crs::WebMercator => {
                let k = target.distance_m(c, Point2::new(c.x + 100.0, c.y)) / 100.0;
                notes.push(format!("Web Mercator stretches distances: one drawing unit is {} m here.", fmt_trim(k, 4)));
                (k, 0.0)
            }
            Crs::Local { meters_per_unit, .. } => {
                let up = target.from_geo(GeoCoord::new(geo.lat + 1e-3, geo.lon));
                (*meters_per_unit, (up.y - c.y).atan2(up.x - c.x).to_degrees() - 90.0)
            }
            _ => (1.0, 0.0),
        };
        if !(metres.is_finite() && metres > 0.0) {
            return Err(DxfError::Options("The coordinate system has no valid map unit.".into()));
        }
        let insunits = if (metres - FT_TO_M).abs() < 1e-6 {
            2
        } else if metres == 1.0 || target == Crs::WebMercator {
            6
        } else {
            0
        };
        if target != Crs::WebMercator {
            notes.push(format!("One drawing unit is {} m.", fmt_trim(metres, 6)));
        }
        Ok(Self {
            source: Some(crs.clone()),
            target: Some(target),
            metres: Some(metres),
            insunits,
            north: Some(north),
            notes,
        })
    }

    /// Map coordinates to drawing coordinates; unchanged unless the system changes.
    fn map(&self, p: Point2) -> Point2 {
        match (&self.source, &self.target) {
            (Some(s), Some(t)) if s != t => t.from_geo(s.to_geo(p)),
            _ => p,
        }
    }

    fn map_all(&self, points: &[Point2]) -> Vec<Point2> {
        points.iter().map(|p| self.map(*p)).filter(|p| p.is_finite()).collect()
    }
}

/// Node or other point symbol.
struct Symbol {
    block: Block,
    layer: &'static Layer,
    at: Point2,
    attrs: Vec<Attr>,
    /// Label from most to least detailed, each a list of lines.
    label: Vec<Vec<String>>,
    /// Labelled before the ordinary nodes.
    prominent: bool,
    /// Result that sets the colour.
    value: Option<f64>,
}

/// Device in the middle of a link.
struct Device {
    block: Block,
    layer: &'static Layer,
    attrs: Vec<Attr>,
    label: Vec<Vec<String>>,
}

struct Edge {
    layer: Layer,
    points: Vec<Point2>,
    /// Closed pipes.
    dashed: bool,
    device: Option<Device>,
    /// Label from most to least detailed.
    label: Vec<String>,
    result: Option<String>,
    /// Direction of flow, `Some(true)` = as drawn.
    arrow: Option<bool>,
    value: Option<f64>,
    data: Vec<String>,
    /// Length of the model in metres, for comparison with the drawn one.
    length_m: Option<f64>,
    /// Closed pipe that proposals may connect to, with its size in millimetres.
    main_mm: Option<f64>,
}

struct Area {
    points: Vec<Point2>,
    label: Vec<Vec<String>>,
    outlet: Option<Point2>,
}

/// A network ready to be drawn, in drawing coordinates.
struct Scene {
    engine: &'static str,
    /// Default drawing name.
    subject: &'static str,
    symbols: Vec<Symbol>,
    edges: Vec<Edge>,
    areas: Vec<Area>,
    texts: Vec<(Point2, String)>,
    /// Explanation of label abbreviations and units.
    keys: Vec<(&'static str, String)>,
    notes: Vec<String>,
    /// Line shown with the results, e.g. their time.
    result_time: Option<String>,
    link_classes: Option<Classes>,
    node_classes: Option<Classes>,
    boq: Option<BillOfQuantities>,
}

/// Value ranges with one colour each.
#[derive(Debug, Clone, PartialEq)]
struct Classes {
    title: String,
    /// Upper limits of all classes but the last.
    limits: Vec<f64>,
    decimals: usize,
    range: (f64, f64),
}

impl Classes {
    const COLORS: [i16; 5] = [170, 140, 92, 40, 10];
    const NO_VALUE: i16 = 8;

    /// Up to five classes of equal width with rounded limits. The colours follow the limits as
    /// printed, so the legend is exact.
    fn new(title: String, values: impl Iterator<Item = f64>) -> Option<Self> {
        let range = crate::series::finite_range(values)?;
        let step = (range.1 - range.0) / Self::COLORS.len() as f64;
        let decimals = if step > 0.0 { (1.0 - step.log10().floor()).clamp(0.0, 6.0) as usize } else { 2 };
        let round = |v: f64| format!("{v:.decimals$}").parse::<f64>().unwrap_or(v);
        let mut limits: Vec<f64> = (1..Self::COLORS.len()).map(|i| round(range.0 + step * i as f64)).collect();
        limits.dedup();
        limits.retain(|l| *l > range.0 && *l < range.1);
        Some(Self { title, limits, decimals, range })
    }

    fn color(&self, v: Option<f64>) -> i16 {
        v.map_or(Self::NO_VALUE, |v| Self::COLORS[self.limits.iter().filter(|l| v >= **l).count()])
    }

    /// Colour and range of every class.
    fn rows(&self) -> Vec<(i16, String)> {
        let n = |v: f64| format!("{v:.*}", self.decimals);
        if self.limits.is_empty() {
            return vec![(Self::COLORS[0], format!("{} to {}", n(self.range.0), n(self.range.1)))];
        }
        (0..=self.limits.len())
            .map(|i| {
                let text = match (i.checked_sub(1).map(|k| self.limits[k]), self.limits.get(i)) {
                    (None, Some(hi)) => format!("below {}", n(*hi)),
                    (Some(lo), None) => format!("{} and above", n(lo)),
                    (Some(lo), Some(hi)) => format!("{} to {}", n(lo), n(*hi)),
                    (None, None) => String::new(),
                };
                (Self::COLORS[i], text)
            })
            .collect()
    }
}

/// Value of one element in a period, or its extreme over the run (with sign for flows).
fn pick(series: &Series, element: Option<usize>, period: Option<usize>, least: bool) -> Option<f64> {
    let i = element.filter(|i| *i < series.cols())?;
    match period {
        Some(p) => series.get(p, i).filter(|v| v.is_finite()),
        None => series.column(i).filter(|v| v.is_finite()).reduce(|a, b| {
            let b_wins = if least { b < a } else { b.abs() > a.abs() };
            if b_wins { b } else { a }
        }),
    }
}

/// Three significant digits.
fn num3(v: f64) -> String {
    let digits = if v == 0.0 { 0.0 } else { 2.0 - v.abs().log10().floor() };
    fmt_trim(v, digits.clamp(0.0, 4.0) as usize)
}

/// Checks the chosen period; `Ok(None)` when the results cannot be shown, with the reason noted.
fn usable_period(view: Option<ResultView>, periods: Option<usize>, notes: &mut Vec<String>) -> Option<ResultView> {
    let v = view?;
    let problem = match (periods, v.period) {
        (None, _) => "Results are not shown: the network has not been simulated.".to_owned(),
        (Some(0), _) => "Results are not shown: the simulation has no reporting periods.".to_owned(),
        (Some(n), Some(p)) if p >= n => {
            format!("Results are not shown: period {} does not exist, the run has {n}.", p + 1)
        }
        _ => return Some(v),
    };
    notes.push(problem);
    None
}

fn elevation_notes(e: &ElevationProjectMetadata) -> Vec<String> {
    let source = (e.source_id.is_some() && !e.source_name.is_empty())
        .then(|| format!("Source of fetched ground elevations: {}.", e.source_name));
    let stale = (e.derived_data_status == DerivedDataStatus::Stale).then(|| e.derived_data_header());
    source.into_iter().chain(stale).collect()
}

/// Drops nodes without a usable position: not finite, or at exactly 0,0 while the network lies
/// far away, which is where readers leave nodes that the file gives no coordinates.
fn positions<'a>(
    nodes: impl Iterator<Item = (&'a str, Point2)>,
    frame: &Frame,
    notes: &mut Vec<String>,
) -> HashMap<&'a str, Point2> {
    let all: Vec<(&str, Point2)> = nodes.collect();
    let origin = Point2::default();
    let far = BBox::from_points(all.iter().map(|n| n.1).filter(|p| *p != origin)).is_some_and(|b| {
        let size = b.width().max(b.height());
        size > 0.0 && !b.expanded(20.0 * size).contains(origin)
    });
    let (placed, lost): (Vec<_>, Vec<_>) = all
        .into_iter()
        .map(|(id, p)| (id, p, frame.map(p)))
        .partition(|(_, p, d)| d.is_finite() && !(far && *p == origin));
    if !lost.is_empty() {
        let ids: Vec<&str> = lost.iter().map(|n| n.0).collect();
        notes.push(format!("Not drawn, no coordinates: {}.", list(&ids)));
    }
    placed.into_iter().map(|(id, _, d)| (id, d)).collect()
}

/// Drawn line of a link; empty when an end has no position.
fn route(nodes: &HashMap<&str, Point2>, from: &str, to: &str, vertices: &[Point2], frame: &Frame) -> Vec<Point2> {
    let (Some(a), Some(b)) = (nodes.get(from), nodes.get(to)) else { return Vec::new() };
    let mut points = vec![*a];
    points.extend(frame.map_all(vertices));
    points.push(*b);
    points.dedup();
    if points.len() == 1 {
        points.push(*b);
    }
    points
}

/// Up to ten names and the number of the others.
fn list<S: AsRef<str>>(ids: &[S]) -> String {
    let shown = ids.iter().take(10).map(AsRef::as_ref).collect::<Vec<_>>().join(", ");
    if ids.len() > 10 { format!("{shown} and {} more", ids.len() - 10) } else { shown }
}

/// Label variants from the wanted parts, dropping the least important part first.
fn shorten(parts: &[(bool, String)], order: &[usize]) -> Vec<String> {
    let mut on: Vec<bool> = parts.iter().map(|p| p.0 && !p.1.is_empty()).collect();
    let text = |on: &[bool]| {
        parts.iter().zip(on).filter(|(_, on)| **on).map(|(p, _)| p.1.as_str()).collect::<Vec<_>>().join("  ")
    };
    let mut out = vec![text(&on)];
    for i in order {
        if std::mem::replace(&mut on[*i], false) {
            out.push(text(&on));
        }
    }
    out.retain(|t| !t.is_empty());
    out
}

/// Layer of a pipe size, colour and weight by its rank among the sizes in use.
fn size_layer(name: &str, rank: usize, count: usize) -> Layer {
    const COLORS: [i16; 12] = [170, 140, 110, 92, 62, 40, 30, 20, 10, 230, 210, 190];
    const WEIGHTS: [i16; 6] = [25, 30, 35, 40, 50, 70];
    let weight = WEIGHTS[rank * WEIGHTS.len() / count.max(1)];
    // Layer names admit letters, digits and a few signs only.
    let clean: String = name
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| match c {
            '×' => 'X',
            c if c.is_ascii_alphanumeric() => c.to_ascii_uppercase(),
            _ => '_',
        })
        .collect();
    Layer {
        name: format!("UYU_PIPES_{clean}").into(),
        color: COLORS[rank % COLORS.len()],
        weight,
        dashed: false,
        title: format!("Pipe {name}").into(),
    }
}
