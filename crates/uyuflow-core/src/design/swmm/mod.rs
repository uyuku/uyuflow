//! Automatic design of gravity sewers: flow directions, levels, diameters, manholes and drops.
//!
//! [`plan`] works on a copy of the project and returns the designed model with everything needed to
//! judge it. Reaches that cannot be drained within the limits stay in the plan with the levels they
//! would really need, are listed as [`Unresolved`] and keep the plan from being compliant until
//! [`resolve`] is given the engineer's choice.
//!
//! Only circular conduits under gravity are designed. Pumps, force mains, open channels, special
//! sections, orifices, weirs and storage units keep their levels, and the sewers fit to them.
//! Numbers in the public types are metric (m, mm, L/s, m/s, m³); texts use the project's units.

mod check;
mod diff;
mod grade;
mod ground;
mod limits;
mod manning;
mod net;
mod plan;
mod route;
mod simulate;
mod split;
mod unresolved;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use crate::analysis::standards::Source;
use crate::epanet::results::SimulationError;
use crate::export::boq::Currency;
use crate::geometry::Point2;
use crate::string_enum;
use crate::swmm::lift_station::{BuildError, DeepReach, LiftStationSpec, Site};
use crate::swmm::model::{SwmmElementRef, SwmmFlowUnit, SwmmModel};
use crate::swmm::results::{ContinuityErrors, SwmmResults};
use crate::units::FT_TO_M;
use crate::util::fmt_trim;

pub use plan::{plan, resolve};

string_enum! {
    /// Who decides where the water flows.
    #[derive(Default)]
    pub enum Routing {
        /// Ground levels do. The layout of an earlier design is kept while its ground is unchanged.
        #[default]
        Terrain = "terrain",
        /// Ground levels do, even if the network was designed before.
        Fresh = "fresh",
        /// Directions stay as drawn.
        Keep = "keep",
    }
}

impl Routing {
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Terrain => "From the terrain, keep an earlier design",
            Self::Fresh => "From the terrain, start again",
            Self::Keep => "Keep the drawn directions",
        }
    }
}

string_enum! {
    /// Which levels meet in a manhole where the diameter grows.
    #[derive(Default)]
    pub enum Alignment {
        #[default]
        Crown = "crown",
        Invert = "invert",
    }
}

string_enum! {
    /// Flow for which the minimum velocity has to be reached.
    #[derive(Default)]
    pub enum Cleansing {
        /// The full pipe, the usual basis of minimum slopes.
        #[default]
        FullFlow = "full-flow",
        /// The simulated peak flow. Reaches with little flow become steeper and deeper.
        PeakFlow = "peak-flow",
    }
}

/// Choices of the engineer. Limits, diameters and materials come from the project's design basis.
#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    pub routing: Routing,
    pub alignment: Alignment,
    pub cleansing: Cleansing,
    /// Insert manholes where the spacing is too long or a steep street needs more drops.
    pub add_manholes: bool,
    /// Join the conduits at `DM-…` manholes with two pipes, which earlier versions inserted as steps.
    pub merge_drop_manholes: bool,
    /// Take the rim as ground level where none is recorded.
    pub ground_from_rims: bool,
    /// Smooth fetched terrain levels to fall with the flow, by at most this much. Surveyed levels
    /// stay. `None` = no smoothing.
    pub smoothing_m: Option<f64>,
    /// Least distance between the highest water level and the rim. `None` = below the rim.
    pub freeboard_m: Option<f64>,
    /// Least depth of a sewer invert below ground, for example to drain basements.
    pub min_depth_m: Option<f64>,
    /// Diameters to choose from instead of the list of the design basis.
    pub diameters_mm: Option<Vec<f64>>,
    /// Existing conduits that must not change.
    pub keep: BTreeSet<String>,
    /// Upper limit for the number of simulations.
    pub max_runs: u32,
    /// Folder of the project file, for rain and time series files with relative names.
    pub base_dir: Option<PathBuf>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            routing: Routing::default(),
            alignment: Alignment::default(),
            cleansing: Cleansing::default(),
            add_manholes: true,
            merge_drop_manholes: false,
            ground_from_rims: false,
            smoothing_m: None,
            freeboard_m: None,
            min_depth_m: None,
            diameters_mm: None,
            keep: BTreeSet::new(),
            max_runs: 20,
            base_dir: None,
        }
    }
}

fn counted(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn list(ids: &[String]) -> String {
    let shown = ids.iter().take(10).map(String::as_str).collect::<Vec<_>>().join(", ");
    if ids.len() > 10 { format!("{shown} and {} more", ids.len() - 10) } else { shown }
}

#[derive(Debug, Clone, thiserror::Error)]
pub enum DesignError {
    #[error("The design was cancelled")]
    Cancelled,
    #[error("There are no circular gravity conduits to design")]
    NothingToDesign,
    #[error("The network has no outfall; turn the lowest node into one")]
    NoOutfall,
    #[error("SWMM allows one link per outfall; connect the others to a manhole in front of it: {}", list(.0))]
    OutfallLinks(Vec<String>),
    #[error("No route leads from these nodes to an outfall; connect them, add an outfall or correct the directions: {}", list(.0))]
    NoRoute(Vec<String>),
    #[error("With the drawn directions the water runs in circles; reverse a conduit or let the terrain decide: {}", list(.0))]
    Circular(Vec<String>),
    #[error("Ground levels are missing; enter or fetch them for: {}", list(.0))]
    MissingGround(Vec<String>),
    #[error("There is no flow to design for. {0}")]
    NoFlow(String),
    #[error("Correct these errors first: {}", list(.0))]
    Broken(Vec<String>),
    #[error("The design basis cannot be used: {0}")]
    Limits(String),
    #[error("The simulation of the designed network failed: {0}")]
    Engine(SimulationError),
    #[error("{0}")]
    Choice(String),
    #[error(transparent)]
    Station(#[from] BuildError),
}

string_enum! {
    pub enum Property {
        Added = "Added",
        Removed = "Removed",
        Direction = "Direction",
        Kind = "Kind",
        Invert = "Invert",
        MaxDepth = "Depth",
        InitialDepth = "Initial depth",
        DesignGround = "Design ground",
        Diameter = "Diameter",
        Roughness = "Manning's n",
        Length = "Length",
        UpstreamLevel = "Upstream invert",
        DownstreamLevel = "Downstream invert",
        Option = "Option",
    }
}

/// One difference between the project and the designed model.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    /// `None` for project options.
    pub element: Option<SwmmElementRef>,
    pub property: Property,
    /// Values in project units; empty for a new or removed element.
    pub old: String,
    pub new: String,
    pub unit: &'static str,
    pub reason: String,
}

/// Results of a simulation in one line each.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hydraulics {
    /// Highest values in the designed sewers.
    pub max_velocity: f64,
    pub max_fullness: f64,
    /// Manholes whose water rises above the crown of an outgoing sewer.
    pub surcharged_nodes: usize,
    pub flooded_nodes: usize,
    pub flooding_m3: f64,
    pub continuity: ContinuityErrors,
}

/// Key figures of a network, for the comparison before and after the design.
#[derive(Debug, Clone, PartialEq)]
pub struct Figures {
    pub manholes: usize,
    pub conduits: usize,
    pub length_m: f64,
    /// Depth of the manholes at the designed sewers.
    pub max_depth_m: f64,
    pub mean_depth_m: f64,
    /// Trench volume of all closed conduits by the trench rules of the project.
    pub excavation_m3: f64,
    pub min_slope: Option<f64>,
    pub max_slope: Option<f64>,
    /// Sewers without fall.
    pub adverse: usize,
    /// Pipes that enter a manhole at or above the drop height of the design basis.
    pub drops: usize,
    pub highest_drop_m: f64,
    /// Building cost at the project's unit rates; `None` while any rate is missing.
    pub cost: Option<f64>,
    pub currency: Currency,
    pub unpriced: usize,
    /// `None` when the network could not be simulated.
    pub hydraulics: Option<Hydraulics>,
}

/// One designed sewer with its results.
#[derive(Debug, Clone, PartialEq)]
pub struct Reach {
    pub conduit: String,
    pub from: String,
    pub to: String,
    pub length_m: f64,
    pub diameter_mm: f64,
    pub slope: f64,
    pub invert_from_m: f64,
    pub invert_to_m: f64,
    /// Ground to pipe invert.
    pub depth_from_m: f64,
    pub depth_to_m: f64,
    /// Peak flow and velocity of the simulation and greatest depth ratio.
    pub flow_lps: f64,
    pub velocity: f64,
    pub fullness: f64,
    /// Discharge at the greatest allowed depth ratio.
    pub capacity_lps: f64,
    /// Begins at least depth in a manhole that drains through another sewer.
    pub head_reach: bool,
    /// Index into [`Plan::systems`].
    pub system: usize,
}

/// A pipe that ends high above the manhole invert.
#[derive(Debug, Clone, PartialEq)]
pub struct Drop {
    pub node: String,
    pub conduit: String,
    /// Pipe invert to manhole invert.
    pub height_m: f64,
    pub flow_lps: f64,
    /// Velocity of uniform flow in the incoming pipe.
    pub velocity: f64,
    /// Difference of the energy heads of uniform flow in the incoming and the outgoing pipe.
    pub energy_loss_m: f64,
    /// ρ·g·Q·ΔH, to be absorbed by the structure.
    pub power_w: f64,
    /// Horizontal throw of a free jet falling to the manhole invert, `v·√(2h/g)`.
    pub jet_throw_m: f64,
    /// Least manhole diameter of the design basis.
    pub manhole_diameter_m: Option<f64>,
}

impl Drop {
    /// Without a drop pipe the jet would hit the opposite wall.
    pub fn hits_wall(&self) -> Option<bool> {
        self.manhole_diameter_m.map(|d| self.jet_throw_m > d)
    }
}

/// Difference between recorded and design ground.
#[derive(Debug, Clone, PartialEq)]
pub struct GroundDeviation {
    pub node: String,
    pub raw_m: f64,
    pub design_m: f64,
    /// Cover over the highest pipe crown measured from the recorded ground.
    pub cover_on_raw_m: f64,
}

string_enum! {
    /// Why a reach cannot be designed within the limits.
    pub enum Reason {
        /// The flattest allowed slope leads too deep.
        LongFlatRoute = "long-flat-route",
        /// The ground on the way to the outlet lies above the ground upstream: a basin.
        GroundRises = "ground-rises",
        /// The ground is so steep that the sewer has to start too deep.
        SteepGround = "steep-ground",
        /// The sewer arrives below the invert of its outfall or of a given structure.
        OutletTooHigh = "outlet-too-high",
        /// The largest diameter is too small.
        NoDiameter = "no-diameter",
    }
}

/// What the engineer can decide about an unresolved reach.
#[derive(Debug, Clone, PartialEq)]
pub enum Choice {
    /// Accept a deeper trench for these conduits.
    AllowDepth { conduits: Vec<String>, limit_m: f64 },
    /// Move the invert of an outfall or structure to this elevation.
    LowerOutlet { node: String, level_m: f64 },
    /// Fill the ground at a node up to this elevation.
    RaiseGround { node: String, level_m: f64 },
    /// Drain the node through another conduit that is connected to it.
    Reroute { node: String, conduit: String },
    /// Insert manholes, although the options say no.
    AddManholes,
    /// Pump. The specification has to be completed in the lift station designer first.
    LiftStation(Box<LiftStationSpec>),
}

impl Choice {
    pub fn title(&self) -> &'static str {
        match self {
            Self::AllowDepth { .. } => "Allow a deeper trench here",
            Self::LowerOutlet { .. } => "Lower the outlet",
            Self::RaiseGround { .. } => "Raise the ground",
            Self::Reroute { .. } => "Take another route",
            Self::AddManholes => "Insert drop manholes",
            Self::LiftStation(_) => "Build a lift station",
        }
    }

    pub fn detail(&self, units: SwmmFlowUnit) -> String {
        let show = Show(units);
        match self {
            Self::AllowDepth { conduits, limit_m } => format!("Up to {} for {}", show.length(*limit_m), list(conduits)),
            Self::LowerOutlet { node, level_m } => format!("Move the invert of {node} to {}", show.length(*level_m)),
            Self::RaiseGround { node, level_m } => format!("Fill the ground at {node} to {}", show.length(*level_m)),
            Self::Reroute { node, conduit } => format!("Drain {node} through {conduit}"),
            Self::AddManholes => "More drops keep the sewer near the surface".into(),
            Self::LiftStation(s) => format!(
                "Pump from {} to {}", s.wet_well_node, s.discharge_node.as_deref().unwrap_or("a node to be chosen")
            ),
        }
    }
}

/// A reach that needs a decision.
#[derive(Debug, Clone, PartialEq)]
pub struct Unresolved {
    pub reason: Reason,
    /// First conduit that breaks the limit.
    pub conduit: String,
    /// Middle of that conduit on the map.
    pub position: Point2,
    pub text: String,
    /// The conduits that stay beyond the limit from there on, in flow direction. For the lift
    /// station designer, which takes the first one.
    pub reaches: Vec<DeepReach>,
    /// Where a lift station would stand and discharge.
    pub site: Site,
    /// Choices with the smallest values that help. A lift station is prepared as far as the project
    /// allows.
    pub choices: Vec<Choice>,
}

string_enum! {
    pub enum Limit {
        Simulation = "Simulation",
        Continuity = "Continuity error",
        Flooding = "Flooding",
        Freeboard = "Water level",
        Surcharge = "Surcharge",
        Fullness = "Fullness",
        FastFlow = "Greatest velocity",
        SlowFlow = "Least velocity",
        FlatSlope = "Least slope",
        SteepSlope = "Greatest slope",
        Cover = "Cover",
        Depth = "Depth",
        Spacing = "Manhole spacing",
        SmallerDownstream = "Diameter smaller than upstream",
    }
}

/// A limit the designed network does not meet.
#[derive(Debug, Clone, PartialEq)]
pub struct Violation {
    pub limit: Limit,
    pub element: Option<SwmmElementRef>,
    /// Metric; slopes in m/m.
    pub value: f64,
    pub allowed: f64,
    pub text: String,
}

/// Sewers whose levels depend on each other. Independent of all other systems.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct System {
    /// Outfall or structure the system drains to, the first one if there are several.
    pub outlet: String,
    pub nodes: Vec<String>,
    pub conduits: Vec<String>,
    /// Indices into [`Plan::changes`].
    pub changes: Vec<usize>,
    /// Indices into [`Plan::unresolved`].
    pub unresolved: Vec<usize>,
}

/// A limit in force with its origin.
#[derive(Debug, Clone, PartialEq)]
pub struct LimitUsed {
    pub name: String,
    pub value: String,
    pub source: Source,
}

/// Result of the design. The project itself is untouched until the caller takes over
/// [`Self::model`] or the outcome of [`Self::accept`].
#[derive(Debug, Clone)]
pub struct Plan {
    pub model: SwmmModel,
    /// The simulation behind [`Self::after`].
    pub results: Arc<SwmmResults>,
    /// No unresolved reach, no violation.
    pub compliant: bool,
    pub changes: Vec<Change>,
    pub before: Figures,
    pub after: Figures,
    pub reaches: Vec<Reach>,
    pub drops: Vec<Drop>,
    pub unresolved: Vec<Unresolved>,
    pub violations: Vec<Violation>,
    pub systems: Vec<System>,
    pub ground: Vec<GroundDeviation>,
    pub limits: Vec<LimitUsed>,
    /// Assumptions, methods and side effects, in plain sentences.
    pub notes: Vec<String>,
    /// Simulations used, the one of the original network included.
    pub runs: u32,
    state: plan::State,
}

impl Plan {
    /// One paragraph for a message or a report.
    pub fn summary(&self) -> String {
        let show = Show(self.model.options.flow_units);
        let a = &self.after;
        let mut s = if self.changes.is_empty() {
            "The network already is designed this way; nothing changes.".to_owned()
        } else {
            format!("{} in {}.", counted(self.changes.len(), "change", "changes"), counted(a.conduits, "sewer", "sewers"))
        };
        s += &format!(" Depth up to {}, excavation {}", show.length(a.max_depth_m), show.volume(a.excavation_m3));
        if let Some(h) = &a.hydraulics {
            s += &format!(", up to {} % full, {}", fmt_trim(100.0 * h.max_fullness, 0), show.velocity(h.max_velocity));
        }
        s.push('.');
        if !self.unresolved.is_empty() {
            s += &format!(" {}.", counted(self.unresolved.len(), "reach needs a decision", "reaches need a decision"));
        }
        if !self.violations.is_empty() {
            s += &format!(" {}.", counted(self.violations.len(), "limit is not met", "limits are not met"));
        }
        if self.compliant {
            s += " All limits of the design basis are met.";
        }
        s
    }
}

/// Decisions made so far, metric.
#[derive(Debug, Clone, PartialEq, Default)]
struct Decisions {
    depth: BTreeMap<String, f64>,
    outlets: BTreeMap<String, f64>,
    ground: BTreeMap<String, f64>,
}

/// Formats metric values in the units of the project.
#[derive(Debug, Clone, Copy)]
struct Show(SwmmFlowUnit);

impl Show {
    fn length(self, m: f64) -> String {
        if self.0.is_si() { format!("{} m", fmt_trim(m, 2)) } else { format!("{} ft", fmt_trim(m / FT_TO_M, 1)) }
    }

    fn diameter(self, mm: f64) -> String {
        if self.0.is_si() { format!("Ø{} mm", fmt_trim(mm, 0)) } else { format!("Ø{} in", fmt_trim(mm / 25.4, 1)) }
    }

    fn velocity(self, ms: f64) -> String {
        let v = if self.0.is_si() { ms } else { ms / FT_TO_M };
        format!("{} {}", fmt_trim(v, 2), self.0.velocity_label())
    }

    fn flow(self, lps: f64) -> String {
        let q = self.0.flow_unit().from_lps(lps);
        format!("{} {}", fmt_trim(q, if q.abs() < 1.0 { 4 } else { 1 }), self.0.label())
    }

    fn volume(self, m3: f64) -> String {
        if self.0.is_si() { format!("{} m³", fmt_trim(m3, 0)) } else { format!("{} ft³", fmt_trim(m3 / FT_TO_M.powi(3), 0)) }
    }

    /// A volume that must not read as none, however small it is.
    fn at_least_one(self, m3: f64) -> String {
        let one = if self.0.is_si() { 1.0 } else { FT_TO_M.powi(3) };
        if m3 < one { format!("less than {}", self.volume(one)) } else { self.volume(m3) }
    }

    fn slope(self, s: f64) -> String {
        format!("{} %", fmt_trim(100.0 * s, 3))
    }
}

#[cfg(test)]
mod tests;
