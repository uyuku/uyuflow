//! Water supply or sewer model from a street graph. The result is a starting network for
//! Auto-Design: every pipe has the same documented starting size, nothing is dimensioned here.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};

use super::crs::GeoCoord;
use super::elevation::{ElevationFetchFailure, ElevationOrigin, ElevationProjectMetadata, ElevationProvenance};
use super::grid::{LineGrid, PointGrid};
use super::map_settings::OSM_ATTRIBUTION;
use super::osm::BuildingUse;
use super::osm_graph::{GraphOptions, RoadGraph};
use crate::analysis::standards::{Criterion, DesignSettings};
use crate::cancel::Job;
use crate::epanet::{EpanetModel, HeadlossFormula, Junction, MapUnits, Pipe, Reservoir};
use crate::geometry::{BBox, Point2, polygon_area};
use crate::string_enum;
use crate::swmm::{Conduit, Ground, Manhole, Outfall, Subcatchment, SwmmFlowUnit, SwmmModel, XSection};
use crate::units::{FT_TO_M, FlowUnit};
use crate::util::fmt_trim;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum BuildError {
    #[error("Cancelled.")]
    Cancelled,
    #[error("The design basis has no minimum diameter. Enter a starting diameter.")]
    NoDiameter,
    #[error("The design basis has no minimum cover. Enter the cover of the sewers.")]
    NoCover,
    #[error("{0}")]
    Input(String),
}

/// How much water is used. Nothing is assumed: without an entry the model has no demand.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum DemandBasis {
    #[default]
    None,
    Total {
        lps: f64,
    },
    Population {
        persons: f64,
        litres_per_person_day: f64,
    },
    /// Per 100 m² of floor area.
    FloorArea {
        lps_per_100m2: f64,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct DemandOptions {
    pub basis: DemandBasis,
    /// Demand of a square metre relative to a dwelling; uses not listed count as 1.
    /// Default: outbuildings 0.
    pub weights: BTreeMap<BuildingUse, f64>,
    /// Storeys of buildings without that information. Default 2; the result tells how often it
    /// was used.
    pub assumed_levels: f64,
    /// Buildings farther than this from any street are not served. Default 150 m.
    pub reach_m: f64,
}

impl Default for DemandOptions {
    fn default() -> Self {
        Self {
            basis: DemandBasis::None,
            weights: BTreeMap::from([(BuildingUse::Outbuilding, 0.0)]),
            assumed_levels: 2.0,
            reach_m: 150.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Supply {
    None,
    /// A reservoir beside the highest street node of each connected part. `head_above_ground_m`
    /// = `None` takes the minimum pressure of the design basis.
    HighestGround {
        head_above_ground_m: Option<f64>,
    },
    /// Known source with its water level in metres.
    At {
        at: GeoCoord,
        head_m: f64,
    },
}

/// Service pipes from the street node to each building.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Laterals {
    pub diameter_mm: f64,
    /// Buildings beyond this number are served at the street nodes.
    pub max: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WaterOptions {
    /// Default L/s.
    pub flow_units: FlowUnit,
    pub design: DesignSettings,
    /// Starting diameter of all mains; `None` = minimum of the design basis.
    pub start_diameter_mm: Option<f64>,
    pub demand: DemandOptions,
    /// Default: reservoir at the highest ground.
    pub supply: Supply,
    /// Default: none.
    pub laterals: Option<Laterals>,
}

impl Default for WaterOptions {
    fn default() -> Self {
        Self {
            flow_units: FlowUnit::Lps,
            design: DesignSettings::default(),
            start_diameter_mm: None,
            demand: DemandOptions::default(),
            supply: Supply::HighestGround { head_above_ground_m: None },
            laterals: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Outfalls {
    None,
    /// Beside the lowest street node of each connected part.
    LowestGround,
    /// Known discharge points, each connected to the nearest street node.
    At(Vec<GeoCoord>),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CatchmentOptions {
    /// Paved width of streets without a mapped width. Default 8 m.
    pub street_width_m: f64,
    /// Greatest distance from the manhole; `None` = the whole area is divided. Default 75 m.
    pub reach_m: Option<f64>,
}

impl Default for CatchmentOptions {
    fn default() -> Self {
        Self { street_width_m: 8.0, reach_m: Some(75.0) }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SewerOptions {
    /// Default L/s.
    pub flow_units: SwmmFlowUnit,
    pub design: DesignSettings,
    /// Starting diameter of all sewers; `None` = minimum of the design basis.
    pub start_diameter_mm: Option<f64>,
    /// Ground to pipe crown; `None` = minimum of the design basis.
    pub cover_m: Option<f64>,
    /// Default: lowest ground.
    pub outfalls: Outfalls,
    /// Constant dry weather inflow.
    pub inflow: DemandOptions,
    /// Storm water catchments. Default: none.
    pub catchments: Option<CatchmentOptions>,
}

impl Default for SewerOptions {
    fn default() -> Self {
        Self {
            flow_units: SwmmFlowUnit::Lps,
            design: DesignSettings::default(),
            start_diameter_mm: None,
            cover_m: None,
            outfalls: Outfalls::LowestGround,
            inflow: DemandOptions::default(),
            catchments: None,
        }
    }
}

string_enum! {
    /// What the flow directions of a sewer network are based on.
    pub enum DirectionBasis {
        Terrain = "ground elevations",
        Partial = "incomplete ground elevations",
        Unknown = "not determined",
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Built<M> {
    pub model: M,
    /// Assumptions and gaps the user has to know.
    pub notes: Vec<String>,
    /// Demand or dry weather inflow in the model, L/s.
    pub demand_lps: f64,
    pub buildings_served: usize,
    pub missing_elevations: usize,
    /// Sewers only.
    pub directions: Option<DirectionBasis>,
}

impl GraphOptions {
    /// Defaults with manholes no farther apart than the design basis allows.
    pub fn for_sewers(design: &DesignSettings, start_diameter_mm: Option<f64>) -> Self {
        let d = start_diameter_mm.or(design.value(Criterion::MinSewerDiameter));
        let spacing = d.and_then(|d| design.manhole_spacing(d).value);
        Self { max_edge_m: spacing.or(Self::default().max_edge_m), ..Self::default() }
    }
}

/// Length of the stub to a placeholder reservoir or outfall, metres.
const STUB_M: f64 = 20.0;

fn diameter(chosen: Option<f64>, design: &DesignSettings, c: Criterion) -> Result<f64, BuildError> {
    let d = chosen.or(design.value(c)).ok_or(BuildError::NoDiameter)?;
    if d.is_finite() && (10.0..=5000.0).contains(&d) {
        Ok(d)
    } else {
        Err(BuildError::Input("Enter a diameter between 10 and 5000 mm.".into()))
    }
}

fn positive(v: f64, what: &str) -> Result<f64, BuildError> {
    if v.is_finite() && v >= 0.0 {
        Ok(v)
    } else {
        Err(BuildError::Input(format!("{what} must be zero or a positive number.")))
    }
}

/// Millimetre precision in model units.
fn rounded(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

struct Load {
    building: usize,
    edge: usize,
    /// Place along the edge, 0 to 1.
    t: f64,
    lps: f64,
}

/// Distributes the demand over buildings, or over street length when there are none. Returns the
/// buildings with their share and the remaining flow at each node.
fn loads(g: &RoadGraph, o: &DemandOptions, notes: &mut Vec<String>) -> Result<(Vec<Load>, Vec<f64>), BuildError> {
    let mut at_node = vec![0.0; g.nodes.len()];
    let total = match o.basis {
        DemandBasis::None => {
            notes.push("No demand was entered, so all nodes have zero demand.".into());
            return Ok((Vec::new(), at_node));
        }
        DemandBasis::Total { lps } => Some(positive(lps, "The demand")?),
        DemandBasis::Population { persons, litres_per_person_day: l } => {
            Some(positive(persons, "The population")? * positive(l, "The use per person")? / 86_400.0)
        }
        DemandBasis::FloorArea { lps_per_100m2 } => {
            positive(lps_per_100m2, "The demand per floor area")?;
            None
        }
    };
    let assumed = positive(o.assumed_levels, "The number of storeys")?;
    let mut grid = LineGrid::new(50.0);
    g.edges.iter().enumerate().for_each(|(i, e)| grid.insert(i, &e.points));
    let (mut out, mut far, mut unknown) = (Vec::new(), 0, 0);
    for (building, b) in g.buildings.iter().enumerate() {
        let weight = o.weights.get(&b.usage).copied().unwrap_or(1.0);
        let floor = b.roof_m2 * b.levels.unwrap_or(assumed) * positive(weight, "The weight of a building use")?;
        if floor <= 0.0 {
            continue;
        }
        let Some(hit) = grid.nearest(b.at, positive(o.reach_m, "The greatest distance")?.min(5000.0), |_| true) else {
            far += 1;
            continue;
        };
        unknown += usize::from(b.levels.is_none());
        let e = &g.edges[hit.line];
        let before =
            crate::geometry::polyline_length(&e.points[..=hit.segment]) + e.points[hit.segment].distance(hit.point);
        out.push(Load { building, edge: hit.line, t: (before / e.length_m).clamp(0.0, 1.0), lps: floor });
    }
    let sum: f64 = out.iter().map(|l| l.lps).sum();
    let factor = match (total, o.basis) {
        (Some(q), _) if sum > 0.0 => q / sum,
        (_, DemandBasis::FloorArea { lps_per_100m2 }) => lps_per_100m2 / 100.0,
        _ => 0.0,
    };
    out.iter_mut().for_each(|l| l.lps *= factor);
    if out.is_empty() {
        match total {
            Some(q) => {
                notes.push("The map has no usable buildings here; the demand was distributed by street length.".into());
                let per_m = q / g.total_length_m();
                for e in &g.edges {
                    at_node[e.from] += per_m * e.length_m / 2.0;
                    at_node[e.to] += per_m * e.length_m / 2.0;
                }
            }
            None => notes.push("The map has no usable buildings here, so all nodes have zero demand.".into()),
        }
    }
    if far > 0 {
        notes.push(format!(
            "Not served because farther than {} m from the streets: {far} buildings.",
            fmt_trim(o.reach_m, 0)
        ));
    }
    if unknown > 0 {
        notes.push(format!(
            "{unknown} of {} buildings have no storey count in the map; {} storeys were assumed.",
            out.len(),
            fmt_trim(assumed, 1)
        ));
    }
    Ok((out, at_node))
}

/// Splits the load of a building between the ends of its street section.
fn to_ends(g: &RoadGraph, l: &Load, at_node: &mut [f64]) {
    let e = &g.edges[l.edge];
    at_node[e.from] += l.lps * (1.0 - l.t);
    at_node[e.to] += l.lps * l.t;
}

/// Point beside `p`, on the side away from the middle of the network.
fn beside(p: Point2, middle: Point2) -> Point2 {
    let d = p.distance(middle);
    if d < 1.0 { Point2::new(p.x + STUB_M, p.y) } else { middle.lerp(p, 1.0 + STUB_M / d) }
}

fn title(g: &RoadGraph, what: &str) -> Vec<String> {
    let date = g
        .osm_timestamp
        .as_deref()
        .map(|t| format!(", map data of {}", t.split('T').next().unwrap_or(t)))
        .unwrap_or_default();
    vec![format!("{what} from the street network"), format!("Streets and buildings: {OSM_ATTRIBUTION}{date}")]
}

fn nearest_node(g: &RoadGraph, p: Point2) -> usize {
    let d = |i: &usize| g.nodes[*i].at.distance(p);
    (0..g.nodes.len()).min_by(|a, b| d(a).total_cmp(&d(b))).unwrap_or(0)
}

/// The nodes of each connected part and their centre.
fn parts(g: &RoadGraph) -> Vec<(Vec<usize>, Point2)> {
    let mut parts: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (i, c) in g.components().into_iter().enumerate() {
        parts.entry(c).or_default().push(i);
    }
    let middle =
        |n: &[usize]| BBox::from_points(n.iter().map(|i| g.nodes[*i].at)).map(BBox::center).unwrap_or_default();
    parts
        .into_values()
        .map(|n| {
            let c = middle(&n);
            (n, c)
        })
        .collect()
}

/// Records the origin of every known elevation. `metres` is the length unit of the model.
fn provenance(
    g: &RoadGraph,
    si: bool,
    id: impl Fn(usize) -> String,
    meta: &mut ElevationProjectMetadata,
    map: &mut BTreeMap<String, ElevationProvenance>,
) {
    let Some(e) = &g.elevations else { return };
    let metres = if si { 1.0 } else { FT_TO_M };
    for (i, z) in g.nodes.iter().enumerate().filter_map(|(i, n)| Some((i, n.elevation_m?))) {
        map.insert(id(i), e.source.provenance(rounded(z / metres), e.origin, si, &e.timestamp));
    }
    let failures: Vec<ElevationFetchFailure> = e
        .failures
        .iter()
        .filter_map(|f| Some(ElevationFetchFailure { node_id: id(f.node_id.parse().ok()?), ..f.clone() }))
        .collect();
    meta.record_fetch(&e.source, si, &e.timestamp, &failures);
}

fn missing_note(missing: usize, all: usize, notes: &mut Vec<String>) {
    if missing > 0 {
        notes.push(format!(
            "{missing} of {all} nodes have no ground elevation and stand at 0. Get altitudes or enter them before using any result."
        ));
    }
}

pub fn build_epanet(g: &RoadGraph, o: &WaterOptions, job: &Job) -> Result<Built<EpanetModel>, BuildError> {
    let mm = diameter(o.start_diameter_mm, &o.design, Criterion::MinMainDiameter)?;
    let mut m = EpanetModel::new_project(o.flow_units, HeadlossFormula::HazenWilliams);
    let (si, metres) = (o.flow_units.is_si(), o.flow_units.meters_per_length());
    m.title = title(g, "Water supply network");
    m.settings.crs = Some(g.crs.clone());
    m.settings.design = o.design.clone();
    m.backdrop.units = MapUnits::Meters;
    let mut notes = g.notes.clone();

    let (served, mut at_node) = loads(g, &o.demand, &mut notes)?;
    let own = o.laterals.map_or(0, |l| l.max).min(served.len());
    served[own..].iter().for_each(|l| to_ends(g, l, &mut at_node));
    let demand_lps = at_node.iter().sum::<f64>() + served[..own].iter().map(|l| l.lps).sum::<f64>();
    if job.is_cancelled() {
        return Err(BuildError::Cancelled);
    }

    let id = |i: usize| format!("J{}", i + 1);
    let ground = |i: usize| g.nodes[i].elevation_m.map_or(0.0, |z| rounded(z / metres));
    m.junctions = g
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| Junction::new(id(i), n.at, ground(i)).with_demand(o.flow_units.from_lps(at_node[i])))
        .collect();
    let roughness = |mm: f64| o.design.main_material(mm).map_or(m.defaults.pipe_roughness, |p| p.hazen_williams);
    let pipe = |id: String, start: String, end: String, length_m: f64, mm: f64| Pipe {
        id,
        start,
        end,
        length: rounded(length_m / metres).max(0.001),
        diameter: mm / o.flow_units.mm_per_diameter(),
        roughness: roughness(mm),
        ..Pipe::default()
    };
    let mut pipes: Vec<Pipe> = g
        .edges
        .iter()
        .enumerate()
        .map(|(i, e)| Pipe {
            vertices: e.points[1..e.points.len() - 1].to_vec(),
            description: e.name.clone(),
            tag: e.class.as_str().into(),
            ..pipe(format!("P{}", i + 1), id(e.from), id(e.to), e.length_m, mm)
        })
        .collect();
    provenance(g, si, id, &mut m.elevation_metadata, &mut m.elevation_provenance);

    if let Some(l) = o.laterals.filter(|_| own > 0) {
        let mm = diameter(Some(l.diameter_mm), &o.design, Criterion::MinMainDiameter)?;
        for (n, load) in served[..own].iter().enumerate() {
            let (b, e) = (&g.buildings[load.building], &g.edges[load.edge]);
            let street = if load.t < 0.5 { e.from } else { e.to };
            let name = format!("B{}", n + 1);
            pipes.push(pipe(format!("S{}", n + 1), id(street), name.clone(), g.nodes[street].at.distance(b.at), mm));
            let mut j = Junction::new(name.clone(), b.at, ground(street)).with_demand(o.flow_units.from_lps(load.lps));
            j.tag = b.usage.as_str().into();
            m.junctions.push(j);
            if g.nodes[street].elevation_m.is_some() {
                m.elevation_provenance
                    .insert(name, ElevationProvenance::new(ground(street), ElevationOrigin::Derived, si));
            }
        }
        notes.push("Buildings have the ground elevation of their street node.".into());
        if served.len() > own {
            notes.push(format!(
                "{own} of {} buildings have their own service pipe; the others are served at the street nodes.",
                served.len()
            ));
        }
    }

    let mut connect = |node: usize, at: Point2, head_m: f64| {
        let r = format!("R{}", m.reservoirs.len() + 1);
        m.reservoirs.push(Reservoir::new(r.clone(), at, rounded(head_m / metres)));
        pipes.push(pipe(
            format!("P{}", g.edges.len() + m.reservoirs.len()),
            r,
            id(node),
            g.nodes[node].at.distance(at),
            mm,
        ));
    };
    match o.supply {
        Supply::None => {
            notes.push("The network has no source yet. Add a reservoir or tank before the simulation.".into())
        }
        Supply::At { at, head_m } => {
            let p = g.crs.from_geo(at);
            if !at.is_valid() || !p.is_finite() || !head_m.is_finite() {
                return Err(BuildError::Input("Enter the position and the water level of the source.".into()));
            }
            let node = nearest_node(g, p);
            let distance = g.nodes[node].at.distance(p);
            connect(node, if distance < 0.1 { beside(p, g.nodes[node].at) } else { p }, head_m);
            if distance > 500.0 {
                notes.push(format!(
                    "The source is {} km from the nearest street; check its position.",
                    fmt_trim(distance / 1000.0, 1)
                ));
            }
            if parts(g).len() > 1 {
                notes.push("Only the part of the network next to the source is supplied.".into());
            }
        }
        Supply::HighestGround { head_above_ground_m } => {
            let above = head_above_ground_m.or(o.design.value(Criterion::MinPressure)).filter(|h| h.is_finite());
            let above = above
                .ok_or_else(|| BuildError::Input("Enter the height of the water level above the ground.".into()))?;
            let mut placed = 0;
            for (nodes, middle) in parts(g) {
                let top = nodes
                    .iter()
                    .filter_map(|i| Some((*i, g.nodes[*i].elevation_m?)))
                    .max_by(|a, b| a.1.total_cmp(&b.1));
                if let Some((i, z)) = top {
                    connect(i, beside(g.nodes[i].at, middle), z + above);
                    placed += 1;
                }
            }
            notes.push(if placed == 0 {
                "No reservoir was placed because no ground elevation is known. Add the source yourself.".into()
            } else {
                format!("The reservoir at the highest street node is a placeholder with its water level {} m above the ground. Replace it with the real source.", fmt_trim(above, 1))
            });
        }
    }
    m.pipes = pipes;
    let missing = g.nodes.iter().filter(|n| n.elevation_m.is_none()).count();
    missing_note(missing, g.nodes.len(), &mut notes);
    notes.push(format!("All mains start with {} mm. Run Auto-Design to size them.", fmt_trim(mm, 0)));
    Ok(Built {
        model: m,
        notes,
        demand_lps,
        buildings_served: served.len(),
        missing_elevations: missing,
        directions: None,
    })
}

/// Way of the water from each node to the nearest of `outlets`.
struct Drainage {
    /// Extra trench depth in metres on the way to the outlet, infinite without a connection.
    cost: Vec<f64>,
    /// Highest possible pipe level in metres if every sewer keeps its minimum slope, infinite
    /// where no ground is known.
    level: Vec<f64>,
}

impl Drainage {
    /// Sewers deepen where the ground falls less than `min_slope`; every node takes the way that
    /// deepens least.
    fn new(g: &RoadGraph, outlets: &[usize], min_slope: f64) -> Self {
        let mut adj: Vec<Vec<(usize, f64)>> = vec![Vec::new(); g.nodes.len()];
        for e in &g.edges {
            adj[e.from].push((e.to, e.length_m));
            adj[e.to].push((e.from, e.length_m));
        }
        let mut cost = vec![f64::INFINITY; g.nodes.len()];
        let mut next: Vec<Option<(usize, f64)>> = vec![None; g.nodes.len()];
        // The bits of non-negative numbers sort like the numbers.
        let mut heap: BinaryHeap<Reverse<(u64, usize)>> = BinaryHeap::new();
        for o in outlets {
            cost[*o] = 0.0;
            heap.push(Reverse((0, *o)));
        }
        while let Some(Reverse((bits, u))) = heap.pop() {
            let c = f64::from_bits(bits);
            if c > cost[u] {
                continue;
            }
            for (v, length) in &adj[u] {
                let fall =
                    g.nodes[*v].elevation_m.zip(g.nodes[u].elevation_m).map_or(0.0, |(upper, lower)| upper - lower);
                // The small second term prefers the shorter of two equally deep ways.
                let sum = c + (min_slope * length - fall).max(0.0) + 0.05 * min_slope * length;
                if sum < cost[*v] {
                    cost[*v] = sum;
                    next[*v] = Some((u, *length));
                    heap.push(Reverse((sum.to_bits(), *v)));
                }
            }
        }
        let mut level: Vec<f64> = g.nodes.iter().map(|n| n.elevation_m.unwrap_or(f64::INFINITY)).collect();
        let mut upstream_first: Vec<usize> = (0..cost.len()).filter(|i| next[*i].is_some()).collect();
        upstream_first.sort_by(|a, b| cost[*b].total_cmp(&cost[*a]));
        for i in upstream_first {
            if let Some((below, length)) = next[i] {
                level[below] = level[below].min(level[i] - min_slope * length);
            }
        }
        Self { cost, level }
    }

    /// Whether water runs from `a` to `b`. One order for all nodes, so there are no circles, and
    /// every connected node has a way to its outlet.
    fn runs(&self, a: usize, b: usize) -> bool {
        let by = |v: &[f64]| v[a].total_cmp(&v[b]);
        by(&self.level).then(by(&self.cost)).then(a.cmp(&b)).is_gt()
    }
}

pub fn build_swmm(g: &RoadGraph, o: &SewerOptions, job: &Job) -> Result<Built<SwmmModel>, BuildError> {
    let mm = diameter(o.start_diameter_mm, &o.design, Criterion::MinSewerDiameter)?;
    let cover = positive(o.cover_m.or(o.design.value(Criterion::SewerCover)).ok_or(BuildError::NoCover)?, "The cover")?;
    let mut m = SwmmModel::new_project(o.flow_units);
    let (si, metres) = (m.is_si(), o.flow_units.meters_per_length());
    m.title = title(g, "Sewer network");
    m.settings.crs = Some(g.crs.clone());
    m.settings.design = o.design.clone();
    m.map_units = Some("Meters".into());
    let mut notes = g.notes.clone();

    let mut flow = if o.inflow.basis == DemandBasis::None {
        (Vec::new(), vec![0.0; g.nodes.len()])
    } else {
        loads(g, &o.inflow, &mut notes)?
    };
    flow.0.iter().for_each(|l| to_ends(g, l, &mut flow.1));
    if job.is_cancelled() {
        return Err(BuildError::Cancelled);
    }

    let depth = cover + mm / 1000.0;
    let (min_slope, _, _) = o.design.slope_limits(mm);
    let id = |i: usize| format!("MH-{}", i + 1);
    let z = |i: usize| g.nodes[i].elevation_m;
    let invert_m = |i: usize| z(i).map_or(0.0, |z| z - depth);
    m.junctions = g
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let mut j = Manhole {
                id: id(i),
                x: n.at.x,
                y: n.at.y,
                invert: rounded(invert_m(i) / metres),
                max_depth: rounded(depth / metres),
                ..Manhole::default()
            };
            j.inflow.baseline = o.flow_units.flow_unit().from_lps(flow.1[i]);
            j.ground = Ground { raw: z(i).map(|z| rounded(z / metres)), design: None };
            j
        })
        .collect();
    provenance(g, si, id, &mut m.elevation_metadata, &mut m.elevation_provenance);

    // (street node, position of the outfall)
    let outfalls: Vec<(usize, Point2)> = match &o.outfalls {
        Outfalls::None => Vec::new(),
        Outfalls::At(points) => {
            if !points.iter().all(|p| p.is_valid()) {
                return Err(BuildError::Input("The position of an outfall is not valid.".into()));
            }
            let place = |p: Point2| {
                let n = nearest_node(g, p);
                let at = g.nodes[n].at;
                (n, if at.distance(p) < 0.1 { beside(p, at) } else { p })
            };
            points.iter().map(|p| place(g.crs.from_geo(*p))).collect()
        }
        Outfalls::LowestGround => parts(g)
            .into_iter()
            .filter_map(|(nodes, middle)| {
                let low = nodes
                    .into_iter()
                    .filter(|i| z(*i).is_some())
                    .min_by(|a, b| z(*a).unwrap_or(0.0).total_cmp(&z(*b).unwrap_or(0.0)))?;
                Some((low, beside(g.nodes[low].at, middle)))
            })
            .collect(),
    };
    let outlets: Vec<usize> = outfalls.iter().map(|x| x.0).collect();
    let drainage = Drainage::new(g, &outlets, min_slope);

    let roughness = o.design.sewer_material(mm).map_or(m.defaults.roughness, |s| s.manning_n);
    let section = XSection::circular(mm / 1000.0 / metres);
    let conduit = |id: String, from: String, to: String, vertices: Vec<Point2>, length_m: f64| Conduit {
        id,
        from,
        to,
        vertices,
        length: rounded(length_m / metres).max(0.001),
        roughness,
        section: section.clone(),
        ..Conduit::default()
    };
    let (mut adverse, mut adverse_m) = (0, 0.0);
    for (i, e) in g.edges.iter().enumerate() {
        // Without any elevation and outlet, the direction stays as drawn in the map.
        let known = |i: usize| drainage.level[i].is_finite() || drainage.cost[i].is_finite();
        let forward = !(known(e.from) && known(e.to)) || drainage.runs(e.from, e.to);
        let (from, to) = if forward { (e.from, e.to) } else { (e.to, e.from) };
        let mut vertices = e.points[1..e.points.len() - 1].to_vec();
        if !forward {
            vertices.reverse();
        }
        if z(from).zip(z(to)).is_some_and(|(a, b)| b > a) {
            adverse += 1;
            adverse_m += e.length_m;
        }
        m.conduits.push(conduit(format!("C-{}", i + 1), id(from), id(to), vertices, e.length_m));
    }
    for (n, (node, at)) in outfalls.iter().enumerate() {
        let length = g.nodes[*node].at.distance(*at);
        let name = format!("OF-{}", n + 1);
        m.outfalls.push(Outfall {
            id: name.clone(),
            x: at.x,
            y: at.y,
            invert: rounded((invert_m(*node) - min_slope * length) / metres),
            ..Outfall::default()
        });
        m.conduits.push(conduit(format!("C-{}", g.edges.len() + n + 1), id(*node), name, Vec::new(), length));
    }

    let missing = g.nodes.iter().filter(|n| n.elevation_m.is_none()).count();
    let directions = match missing {
        0 => DirectionBasis::Terrain,
        n if n == g.nodes.len() => DirectionBasis::Unknown,
        _ => DirectionBasis::Partial,
    };
    notes.push(match directions {
        DirectionBasis::Terrain if adverse > 0 => format!(
            "Flow follows the ground where possible. {adverse} sections ({} km) run against it and will be deep or need pumping.", fmt_trim(adverse_m / 1000.0, 2)
        ),
        DirectionBasis::Terrain => "All sections fall with the ground.".into(),
        DirectionBasis::Partial => "Flow directions are uncertain where ground elevations are missing.".into(),
        DirectionBasis::Unknown => "The flow directions are not designed because no ground elevation is known. Get altitudes and build the network again.".into(),
    });
    missing_note(missing, g.nodes.len(), &mut notes);
    if outfalls.is_empty() {
        notes.push("The network has no outfall yet. Add one before the simulation.".into());
    } else if o.outfalls == Outfalls::LowestGround {
        notes.push(
            "The outfall beside the lowest street node is a placeholder. Move it to the real discharge point.".into(),
        );
    }
    if !outfalls.is_empty() && drainage.cost.iter().any(|c| c.is_infinite()) {
        notes.push("Some parts of the network have no connection to an outfall.".into());
    }
    let spacing = o.design.manhole_spacing(mm);
    if let Some(limit) = spacing.value {
        let long = g.edges.iter().filter(|e| e.length_m > limit + 0.5).count();
        if long > 0 {
            notes.push(format!(
                "{long} sections are longer than the greatest manhole spacing of {} m.",
                fmt_trim(limit, 0)
            ));
        }
    }
    if let Some(c) = &o.catchments {
        catchments(g, c, &mut m, &mut notes, job)?;
    }
    notes.push(format!(
        "All sewers start with {} mm at {} m depth, parallel to the ground. Run Auto-Design to set slopes, depths and sizes.",
        fmt_trim(mm, 0), fmt_trim(depth, 2)
    ));
    Ok(Built {
        demand_lps: flow.1.iter().sum(),
        model: m,
        notes,
        buildings_served: flow.0.len(),
        missing_elevations: missing,
        directions: Some(directions),
    })
}

/// Keeps the part of `poly` that is closer to `p` than to `q`.
fn keep_nearer(poly: &[Point2], p: Point2, q: Point2) -> Vec<Point2> {
    let (mid, dx, dy) = (p.lerp(q, 0.5), q.x - p.x, q.y - p.y);
    let side = |v: Point2| (v.x - mid.x) * dx + (v.y - mid.y) * dy;
    let mut out = Vec::with_capacity(poly.len() + 1);
    for (i, a) in poly.iter().enumerate() {
        let b = poly[(i + 1) % poly.len()];
        let (sa, sb) = (side(*a), side(b));
        if sa <= 0.0 {
            out.push(*a);
        }
        if (sa < 0.0 && sb > 0.0) || (sa > 0.0 && sb < 0.0) {
            out.push(a.lerp(b, sa / (sa - sb)));
        }
    }
    out
}

/// Part of the area that is closer to node `i` than to any other node.
fn cell(i: usize, nodes: &[Point2], grid: &PointGrid, area: &[Point2], reach: Option<f64>) -> Vec<Point2> {
    let p = nodes[i];
    let mut poly = area.to_vec();
    if let Some(r) = reach {
        for k in 0..16 {
            let a = f64::from(k) / 16.0 * std::f64::consts::TAU;
            poly = keep_nearer(&poly, p, Point2::new(p.x + 2.0 * r * a.cos(), p.y + 2.0 * r * a.sin()));
        }
    }
    let radius = |poly: &[Point2]| poly.iter().map(|v| v.distance(p)).fold(0.0, f64::max);
    let (mut r, mut k, mut done) = (radius(&poly), 16, 0);
    loop {
        let near = grid.nearest(p, k, 2.0 * r);
        for (j, d) in &near[done.min(near.len())..] {
            if *d > 2.0 * r {
                return poly;
            }
            if *j != i && *d > 1e-6 {
                poly = keep_nearer(&poly, p, nodes[*j]);
                r = radius(&poly);
            }
        }
        if near.len() < k {
            return poly;
        }
        (done, k) = (k, 2 * k);
    }
}

fn catchments(
    g: &RoadGraph,
    o: &CatchmentOptions,
    m: &mut SwmmModel,
    notes: &mut Vec<String>,
    job: &Job,
) -> Result<(), BuildError> {
    let street = positive(o.street_width_m, "The street width")?;
    let reach = o.reach_m.map(|r| positive(r, "The greatest distance")).transpose()?.filter(|r| *r > 0.0);
    let nodes: Vec<Point2> = g.nodes.iter().map(|n| n.at).collect();
    let grid = PointGrid::balanced(nodes.clone());
    let mut paved = vec![0.0; nodes.len()];
    let mut relief = vec![(0.0, 0.0); nodes.len()];
    for e in &g.edges {
        for n in [e.from, e.to] {
            paved[n] += e.length_m / 2.0 * e.width_m.unwrap_or(street);
            if let Some((a, b)) = g.nodes[e.from].elevation_m.zip(g.nodes[e.to].elevation_m) {
                relief[n].0 += (a - b).abs();
                relief[n].1 += e.length_m;
            }
        }
    }
    for b in &g.buildings {
        if let Some((n, _)) = grid.nearest(b.at, 1, reach.unwrap_or(20_000.0)).first() {
            paved[*n] += b.roof_m2;
        }
    }
    let gage = m.ensure_rain_gage();
    let (si, method) = (m.is_si(), m.options.infiltration);
    let (mut total, mut flat) = (0.0, 0);
    for i in 0..nodes.len() {
        if i % 256 == 0 {
            job.set_progress(i as f64 / nodes.len() as f64);
            if job.is_cancelled() {
                return Err(BuildError::Cancelled);
            }
        }
        let polygon = cell(i, &nodes, &grid, &g.area, reach);
        let m2 = polygon_area(&polygon);
        if m2 < 1.0 {
            continue;
        }
        total += m2;
        let mut s = Subcatchment::new(format!("SC-{}", i + 1), si, method);
        s.rain_gage = gage.clone();
        s.outlet = m.junctions[i].id.clone();
        s.area = Subcatchment::polygon_area_in_model_units(&polygon, si, Some(&g.crs));
        s.width = Subcatchment::suggested_width(s.area, si);
        s.imperv_pct = (100.0 * paved[i] / m2).min(100.0);
        match relief[i] {
            (_, 0.0) => flat += 1,
            (dz, length) => s.slope_pct = (100.0 * dz / length).max(0.1),
        }
        s.polygon = polygon;
        m.subcatchments.push(s);
    }
    notes.push(format!(
        "{} catchments cover {} ha of the {} ha chosen. Their paved share comes from mapped roofs and streets ({} m wide where not mapped); \
         yards and car parks are not included.",
        m.subcatchments.len(), fmt_trim(total / 1e4, 1), fmt_trim(polygon_area(&g.area) / 1e4, 1), fmt_trim(street, 1)
    ));
    if g.buildings.is_empty() {
        notes.push("The map has no buildings here, so the paved share is too low.".into());
    }
    if flat > 0 {
        notes.push(format!("{flat} catchments have the default slope because no ground elevation is known."));
    }
    notes.push("The rain gage uses an example storm. Choose a local design storm before using the results.".into());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::elevation_cache::ElevationCache;
    use super::super::elevation_service::tests::meteo;
    use super::super::elevation_service::{Provider, fetch};
    use super::super::osm::parse_overpass;
    use super::super::osm::tests::{answer, at, way};
    use super::super::osm_graph::tests::{area, city};
    use super::*;
    use crate::epanet::{EpanetEngine, NodeParameter};
    use crate::swmm::{SwmmEngine, SwmmNodeParameter};
    use serde_json::{Value, json};
    use std::collections::HashMap;

    fn graph(ways: Vec<Value>, half: f64) -> RoadGraph {
        let a = area(half);
        let o = GraphOptions { max_edge_m: None, ..GraphOptions::default() };
        RoadGraph::build(&parse_overpass(&answer(ways)).unwrap(), &a, &a.suggested_crs(), &o, &Job::default()).unwrap()
    }

    /// Ground as a function of metres east and north of the test origin, fetched like real data.
    fn with_ground(mut g: RoadGraph, z: impl Fn(f64, f64) -> f64) -> RoadGraph {
        let o = g.crs.from_geo(at(0.0, 0.0));
        let (http, _) = meteo(|_| Some(1.0));
        let mut f = fetch(
            &g.elevation_requests(),
            &mut Provider::OpenMeteo,
            &http,
            &ElevationCache::in_memory(),
            &Job::default(),
        )
        .unwrap();
        for p in &mut f.points {
            let q = g.nodes[p.id.parse::<usize>().unwrap()].at;
            p.metres = z(q.x - o.x, q.y - o.y);
        }
        assert_eq!(g.set_elevations(&f), g.nodes.len());
        g
    }

    fn street(id: i64, nodes: &[(i64, f64, f64)]) -> Value {
        way(id, json!({"highway": "residential", "name": "Gül Sokağı"}), nodes)
    }

    fn building(id: i64, x: f64, y: f64, tags: Value) -> Value {
        way(
            id,
            tags,
            &[
                (1, x - 5.0, y - 5.0),
                (2, x + 5.0, y - 5.0),
                (3, x + 5.0, y + 5.0),
                (4, x - 5.0, y + 5.0),
                (1, x - 5.0, y - 5.0),
            ],
        )
    }

    fn demand(basis: DemandBasis) -> DemandOptions {
        DemandOptions { basis, ..DemandOptions::default() }
    }

    fn has(notes: &[String], text: &str) -> bool {
        notes.iter().any(|n| n.contains(text))
    }

    #[test]
    fn a_street_grid_becomes_a_running_water_network() {
        let g = with_ground(graph(city(6), 500.0), |x, _| 900.0 + 0.02 * x);
        let o = WaterOptions {
            demand: demand(DemandBasis::Population { persons: 8640.0, litres_per_person_day: 100.0 }),
            start_diameter_mm: Some(200.0),
            ..WaterOptions::default()
        };
        let b = build_epanet(&g, &o, &Job::default()).unwrap();
        assert!((b.demand_lps - 10.0).abs() < 1e-9 && b.missing_elevations == 0);
        assert!(has(&b.notes, "distributed by street length") && has(&b.notes, "placeholder"));
        let m = &b.model;
        assert_eq!((m.junctions.len(), m.pipes.len(), m.reservoirs.len()), (g.nodes.len(), g.edges.len() + 1, 1));
        assert_eq!((m.pipes[0].description.as_str(), m.pipes[0].roughness > 90.0), ("Çınar Sokak", true));
        assert_eq!(m.elevation_provenance.len(), m.junctions.len());
        // Highest street: 160 m east of the origin at most, i.e. 903.2 m, plus the minimum pressure.
        let top = m.junctions.iter().map(|j| j.elevation).fold(0.0, f64::max);
        let least = o.design.value(Criterion::MinPressure).unwrap();
        assert!((m.reservoirs[0].head - top - least).abs() < 1e-6 && (top - 903.2).abs() < 0.01);

        let r = EpanetEngine::run(m).unwrap();
        let at = r.node_value("R1", NodeParameter::Demand, 0).unwrap();
        assert!((at + 10.0).abs() < 0.01, "{at}");
        assert!(m.junctions.iter().all(|j| r.node_value(&j.id, NodeParameter::Pressure, 0).unwrap() > least - 5.0));
        let back = crate::epanet::inp::parse(&crate::epanet::inp::write(m)).model;
        assert_eq!((back.settings, back.elevation_provenance), (m.settings.clone(), m.elevation_provenance.clone()));
    }

    #[test]
    fn missing_elevations_are_not_invented() {
        let g = graph(city(4), 500.0);
        let b = build_epanet(&g, &WaterOptions::default(), &Job::default()).unwrap();
        assert!(b.model.reservoirs.is_empty() && b.model.elevation_provenance.is_empty() && b.demand_lps == 0.0);
        assert!(
            has(&b.notes, "No reservoir was placed")
                && has(&b.notes, "have no ground elevation")
                && has(&b.notes, "No demand was entered")
        );

        let b = build_swmm(&g, &SewerOptions::default(), &Job::default()).unwrap();
        assert_eq!((b.directions, b.model.outfalls.len()), (Some(DirectionBasis::Unknown), 0));
        assert!(has(&b.notes, "not designed") && has(&b.notes, "no outfall"));
        assert!(b.model.junctions.iter().all(|j| j.ground == Ground::default()));
        let o = SewerOptions { outfalls: Outfalls::At(vec![at(300.0, 0.0)]), ..SewerOptions::default() };
        let b = build_swmm(&g, &o, &Job::default()).unwrap();
        assert_eq!((b.directions, b.model.outfalls.len()), (Some(DirectionBasis::Unknown), 1));
    }

    #[test]
    fn buildings_load_the_ends_of_their_street() {
        let ways = vec![
            street(1, &[(11, 0.0, 0.0), (12, 100.0, 0.0)]),
            building(2, 25.0, 20.0, json!({"building": "apartments", "building:levels": "3"})),
            building(3, 100.0, 20.0, json!({"building": "house"})),
            building(4, 60.0, 20.0, json!({"building": "garage"})),
            building(5, 60.0, 300.0, json!({"building": "house"})),
        ];
        let g = graph(ways, 400.0);
        let mut o = WaterOptions {
            demand: demand(DemandBasis::Total { lps: 5.0 }),
            supply: Supply::At { at: at(-50.0, 0.0), head_m: 60.0 },
            ..WaterOptions::default()
        };
        let b = build_epanet(&g, &o, &Job::default()).unwrap();
        // 300 m² of floor at a quarter of the way, 200 m² at the far end.
        let q: Vec<f64> = b.model.junctions.iter().map(|j| j.base_demand()).collect();
        assert!((q[0] - 2.25).abs() < 0.001 && (q[1] - 2.75).abs() < 0.001, "{q:?}");
        assert_eq!((b.buildings_served, b.model.reservoirs[0].head), (2, 60.0));
        assert!((b.model.pipes[1].length - 50.0).abs() < 0.01);
        assert!(
            has(&b.notes, "farther than 150 m from the streets: 1 ")
                && has(&b.notes, "1 of 2 buildings have no storey count")
        );

        o.demand.basis = DemandBasis::FloorArea { lps_per_100m2: 0.01 };
        o.laterals = Some(Laterals { diameter_mm: 32.0, max: 1 });
        let b = build_epanet(&g, &o, &Job::default()).unwrap();
        assert!((b.demand_lps - 0.05).abs() < 1e-6);
        let j = b.model.junctions.iter().find(|j| j.id == "B1").unwrap();
        assert!(
            (j.base_demand() - 0.03).abs() < 1e-6
                && (b.model.pipes[1].diameter, b.model.pipes[1].start.as_str()) == (32.0, "J1")
        );
        EpanetEngine::run(&b.model).unwrap();

        o.demand.basis = DemandBasis::Total { lps: f64::NAN };
        assert!(matches!(build_epanet(&g, &o, &Job::default()), Err(BuildError::Input(_))));
    }

    #[test]
    fn us_units() {
        let g = with_ground(graph(vec![street(1, &[(11, 0.0, 0.0), (12, 304.8, 0.0)])], 400.0), |x, _| {
            if x > 1.0 { 30.48 } else { 0.0 }
        });
        let o = WaterOptions {
            flow_units: FlowUnit::Gpm,
            start_diameter_mm: Some(203.2),
            demand: demand(DemandBasis::Total { lps: 3.785_411_784 }),
            ..WaterOptions::default()
        };
        let m = build_epanet(&g, &o, &Job::default()).unwrap().model;
        assert_eq!((m.junctions[1].elevation, m.pipes[0].diameter, m.pipes[0].length.round()), (100.0, 8.0, 1000.0));
        assert!((m.junctions[0].base_demand() - 30.0).abs() < 1e-6);
        let o = SewerOptions {
            flow_units: SwmmFlowUnit::Cfs,
            cover_m: Some(1.0),
            start_diameter_mm: Some(304.8),
            catchments: Some(CatchmentOptions { reach_m: None, ..Default::default() }),
            ..SewerOptions::default()
        };
        let m = build_swmm(&g, &o, &Job::default()).unwrap().model;
        assert_eq!(
            (m.junctions[1].ground.raw, m.junctions[1].max_depth, m.conduits[0].section.geom[0]),
            (Some(100.0), 4.281, 1.0)
        );
        let acres: f64 = m.subcatchments.iter().map(|s| s.area).sum();
        assert!((acres - 640_000.0 / 4046.856).abs() < 0.1, "{acres}");
    }

    #[test]
    fn sewers_follow_the_valley_and_run() {
        // Valley along x = 0 that falls to the south.
        let g = with_ground(graph(city(7), 300.0), |x, y| 850.0 + 0.03 * x.abs() + 0.01 * y);
        let o = SewerOptions {
            inflow: demand(DemandBasis::Total { lps: 12.0 }),
            catchments: Some(CatchmentOptions { reach_m: None, ..Default::default() }),
            ..SewerOptions::default()
        };
        let b = build_swmm(&g, &o, &Job::default()).unwrap();
        let m = &b.model;
        assert_eq!((b.directions, m.outfalls.len()), (Some(DirectionBasis::Terrain), 1));
        let ground: HashMap<&str, f64> = m.junctions.iter().map(|j| (j.id.as_str(), j.ground.raw.unwrap())).collect();
        for c in m.conduits.iter().filter(|c| c.to != "OF-1") {
            assert!(ground[c.from.as_str()] >= ground[c.to.as_str()] - 1e-6, "{} runs uphill", c.id);
        }
        assert!(has(&b.notes, "All sections fall with the ground"), "{:?}", b.notes);
        // Every manhole has a way out.
        let leaving: std::collections::HashSet<&str> = m.conduits.iter().map(|c| c.from.as_str()).collect();
        assert!(m.junctions.iter().all(|j| leaving.contains(j.id.as_str())));
        let ha: f64 = m.subcatchments.iter().map(|s| s.area).sum();
        assert!((ha - 36.0).abs() < 0.01, "the cells fill the area exactly: {ha}");
        assert!(m.subcatchments.iter().all(|s| (0.0..=100.0).contains(&s.imperv_pct) && s.slope_pct > 0.5));

        let r = SwmmEngine::run(m).unwrap();
        let outflow = r.max_node_value("OF-1", SwmmNodeParameter::TotalInflow).unwrap();
        assert!(outflow > 11.0, "{outflow}");
    }

    #[test]
    fn a_ridge_is_crossed_only_when_there_is_no_way_around() {
        // Direct street over a 10 m hill, detour of 600 m along the flat side.
        let ways = |detour: bool| {
            let mut w = vec![
                street(1, &[(1, 0.0, 0.0), (2, 100.0, 0.0), (3, 200.0, 0.0)]),
                street(2, &[(3, 200.0, 0.0), (4, 200.0, -150.0)]),
                street(4, &[(2, 100.0, 0.0), (9, 100.0, 60.0)]),
                street(5, &[(7, -60.0, 60.0), (1, 0.0, 0.0), (8, -60.0, -60.0)]),
                street(6, &[(4, 200.0, -150.0), (10, 140.0, -150.0)]),
            ];
            if detour {
                w.push(street(3, &[(1, 0.0, 0.0), (5, 0.0, -200.0), (6, 200.0, -200.0), (4, 200.0, -150.0)]));
            }
            w
        };
        let hill = |x: f64, y: f64| {
            100.0 + if y > -50.0 && (50.0..150.0).contains(&x) { 10.0 } else { 0.0 } - 0.004 * x + 0.002 * y
        };
        let o = SewerOptions {
            outfalls: Outfalls::At(vec![at(200.0, -150.0)]),
            start_diameter_mm: Some(300.0),
            ..SewerOptions::default()
        };
        let from_west = |detour: bool| {
            let g = with_ground(graph(ways(detour), 400.0), hill);
            let b = build_swmm(&g, &o, &Job::default()).unwrap();
            let west = b
                .model
                .junctions
                .iter()
                .find(|j| (j.x - g.crs.from_geo(at(0.0, 0.0)).x).abs() < 1.0 && j.ground.raw < Some(105.0))
                .unwrap()
                .id
                .clone();
            let over = b.model.conduits.iter().any(|c| c.from == west && (c.length - 100.0).abs() < 1.0);
            (over, has(&b.notes, "run against it"))
        };
        assert_eq!(from_west(false), (true, true));
        assert_eq!(from_west(true), (false, false));
    }

    #[test]
    fn catchments_respect_the_reach_and_show_roofs() {
        let g = with_ground(
            graph(
                vec![
                    street(1, &[(11, -50.0, 0.0), (12, 50.0, 0.0)]),
                    building(2, -50.0, 20.0, json!({"building": "yes"})),
                ],
                200.0,
            ),
            |x, _| 0.02 * x,
        );
        let o = SewerOptions {
            catchments: Some(CatchmentOptions { street_width_m: 10.0, reach_m: Some(60.0) }),
            ..SewerOptions::default()
        };
        let b = build_swmm(&g, &o, &Job::default()).unwrap();
        let s = &b.model.subcatchments;
        // Half of a regular 16-gon is wider than 60 m on one side and cut at 50 m on the other.
        let full = 16.0 * 60.0f64.powi(2) * (std::f64::consts::PI / 16.0).tan() / 1e4;
        assert!(s[0].area < full && s[0].area > 0.9 * full, "{} {full}", s[0].area);
        assert!(
            (s[0].imperv_pct - 100.0 * 600.0 / (s[0].area * 1e4)).abs() < 0.1
                && (s[1].imperv_pct - 100.0 * 500.0 / (s[1].area * 1e4)).abs() < 0.1
        );
        assert!((s[0].slope_pct - 2.0).abs() < 0.01 && has(&b.notes, "example storm"));
    }

    #[test]
    fn unusable_options_are_refused() {
        let g = graph(city(3), 300.0);
        let job = Job::default();
        let o = SewerOptions { start_diameter_mm: Some(0.0), ..SewerOptions::default() };
        assert!(matches!(build_swmm(&g, &o, &job), Err(BuildError::Input(_))));
        let o = SewerOptions { outfalls: Outfalls::At(vec![GeoCoord::new(f64::NAN, 0.0)]), ..SewerOptions::default() };
        assert!(matches!(build_swmm(&g, &o, &job), Err(BuildError::Input(_))));
        job.cancel();
        assert_eq!(build_epanet(&g, &WaterOptions::default(), &job).unwrap_err(), BuildError::Cancelled);
        let sewer = GraphOptions::for_sewers(&DesignSettings::default(), Some(300.0));
        assert_eq!(sewer.max_edge_m, DesignSettings::default().manhole_spacing(300.0).value);
    }

    #[test]
    fn a_city_is_built_quickly() {
        let g = with_ground(graph(city(75), 3100.0), |x, y| 900.0 + 0.01 * x + 0.004 * y + (x / 300.0).sin());
        let t = std::time::Instant::now();
        let o = WaterOptions { demand: demand(DemandBasis::Total { lps: 100.0 }), ..WaterOptions::default() };
        assert_eq!(build_epanet(&g, &o, &Job::default()).unwrap().model.junctions.len(), 5621);
        let o = SewerOptions {
            catchments: Some(CatchmentOptions { reach_m: None, ..Default::default() }),
            ..SewerOptions::default()
        };
        let m = build_swmm(&g, &o, &Job::default()).unwrap().model;
        let ha: f64 = m.subcatchments.iter().map(|s| s.area).sum();
        assert!((ha - 3844.0).abs() < 1.0, "{ha}");
        assert!(t.elapsed().as_secs_f64() < 5.0, "{:?}", t.elapsed());
    }
}
