//! In-memory EPANET 2.3 project.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::geo::elevation::{ElevationProjectMetadata, ElevationProvenance};
use crate::geometry::{BBox, Point2, polyline_length};
use crate::project::ProjectSettings;
use crate::string_enum;
use crate::units::{FlowUnit, PressureUnit};

string_enum! {
    pub enum HeadlossFormula { HazenWilliams = "H-W", DarcyWeisbach = "D-W", ChezyManning = "C-M" }
}

impl HeadlossFormula {
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::HazenWilliams => "Hazen-Williams (H-W)",
            Self::DarcyWeisbach => "Darcy-Weisbach (D-W)",
            Self::ChezyManning => "Chezy-Manning (C-M)",
        }
    }
}

string_enum! {
    pub enum DemandModel { Dda = "DDA", Pda = "PDA" }
}

impl DemandModel {
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Dda => "Demand driven (DDA)",
            Self::Pda => "Pressure driven (PDA)",
        }
    }
}

string_enum! {
    pub enum QualityAnalysis { None = "None", Chemical = "Chemical", Age = "Age", Trace = "Trace" }
}
string_enum! {
    pub enum SourceType { Concen = "CONCEN", Mass = "MASS", Setpoint = "SETPOINT", FlowPaced = "FLOWPACED" }
}
string_enum! {
    pub enum MixingModel { Mixed = "MIXED", TwoCompartment = "2COMP", Fifo = "FIFO", Lifo = "LIFO" }
}
string_enum! {
    pub enum PipeStatus { Open = "Open", Closed = "Closed", CheckValve = "CV" }
}
string_enum! {
    /// Status that overrides a valve's setting (`None` = the setting controls it).
    pub enum ValveStatus { None = "None", Open = "Open", Closed = "Closed" }
}
string_enum! {
    pub enum ValveType {
        Prv = "PRV", Psv = "PSV", Pbv = "PBV", Fcv = "FCV", Tcv = "TCV", Gpv = "GPV",
        /// Positional control valve, added in EPANET 2.3.
        Pcv = "PCV",
    }
}

impl ValveType {
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Prv => "Pressure reducing (PRV)",
            Self::Psv => "Pressure sustaining (PSV)",
            Self::Pbv => "Pressure breaker (PBV)",
            Self::Fcv => "Flow control (FCV)",
            Self::Tcv => "Throttle control (TCV)",
            Self::Gpv => "General purpose (GPV)",
            Self::Pcv => "Positional control (PCV)",
        }
    }
}

string_enum! {
    pub enum CurveType {
        Pump = "PUMP", Efficiency = "EFFICIENCY", Volume = "VOLUME", Headloss = "HEADLOSS",
        /// Percent open vs. percent of full-open flow coefficient, for PCVs.
        Valve = "VALVE",
        Generic = "GENERIC",
    }
}
string_enum! {
    pub enum ReportStatistic {
        None = "None", Average = "Average", Minimum = "Minimum", Maximum = "Maximum", Range = "Range",
    }
}
string_enum! {
    pub enum MapUnits { None = "None", Feet = "Feet", Meters = "Meters", Degrees = "Degrees" }
}

/// Water-quality source attached to a node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QualitySource {
    pub kind: SourceType,
    pub strength: f64,
    pub pattern: String,
}

/// One row of a junction's demand table.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Demand {
    pub base: f64,
    pub pattern: String,
    pub category: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Junction {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub description: String,
    pub tag: String,
    pub elevation: f64,
    /// Every demand of the junction. EPANET sums all of them; there is no separate "primary"
    /// value that could disagree with the list. Empty means no demand.
    pub demands: Vec<Demand>,
    pub emitter: Option<f64>,
    pub initial_quality: f64,
    pub source: Option<QualitySource>,
}

impl Junction {
    pub fn new(id: impl Into<String>, at: Point2, elevation: f64) -> Self {
        Self { id: id.into(), x: at.x, y: at.y, elevation, ..Self::default() }
    }

    pub fn base_demand(&self) -> f64 {
        self.demands.iter().map(|d| d.base).sum()
    }

    /// Sets the first demand category, creating or removing it as needed.
    pub fn set_primary_demand(&mut self, base: f64) {
        match self.demands.first_mut() {
            Some(d) => d.base = base,
            None if base != 0.0 => self.demands.push(Demand { base, ..Demand::default() }),
            None => {}
        }
    }

    pub fn with_demand(mut self, base: f64) -> Self {
        self.set_primary_demand(base);
        self
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Reservoir {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub description: String,
    pub tag: String,
    pub head: f64,
    pub head_pattern: String,
    pub initial_quality: f64,
    pub source: Option<QualitySource>,
}

impl Reservoir {
    pub fn new(id: impl Into<String>, at: Point2, head: f64) -> Self {
        Self { id: id.into(), x: at.x, y: at.y, head, ..Self::default() }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tank {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub description: String,
    pub tag: String,
    pub elevation: f64,
    pub init_level: f64,
    pub min_level: f64,
    pub max_level: f64,
    pub diameter: f64,
    pub min_volume: f64,
    pub volume_curve: String,
    pub can_overflow: bool,
    pub mixing: MixingModel,
    pub mixing_fraction: Option<f64>,
    pub bulk_coeff: Option<f64>,
    pub initial_quality: f64,
    pub source: Option<QualitySource>,
}

impl Default for Tank {
    fn default() -> Self {
        Self {
            id: String::new(),
            x: 0.0,
            y: 0.0,
            description: String::new(),
            tag: String::new(),
            elevation: 0.0,
            init_level: 10.0,
            min_level: 0.0,
            max_level: 20.0,
            diameter: 50.0,
            min_volume: 0.0,
            volume_curve: String::new(),
            can_overflow: false,
            mixing: MixingModel::Mixed,
            mixing_fraction: None,
            bulk_coeff: None,
            initial_quality: 0.0,
            source: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pipe {
    pub id: String,
    pub start: String,
    pub end: String,
    pub vertices: Vec<Point2>,
    pub description: String,
    pub tag: String,
    pub length: f64,
    pub diameter: f64,
    pub roughness: f64,
    pub minor_loss: f64,
    pub status: PipeStatus,
    pub bulk_coeff: Option<f64>,
    pub wall_coeff: Option<f64>,
    /// EPANET 2.3 `[LEAKAGE]`: (leak area per 100 length units, leak expansion rate).
    pub leakage: Option<(f64, f64)>,
}

impl Default for Pipe {
    fn default() -> Self {
        Self {
            id: String::new(),
            start: String::new(),
            end: String::new(),
            vertices: Vec::new(),
            description: String::new(),
            tag: String::new(),
            length: 1000.0,
            diameter: 12.0,
            roughness: 100.0,
            minor_loss: 0.0,
            status: PipeStatus::Open,
            bulk_coeff: None,
            wall_coeff: None,
            leakage: None,
        }
    }
}

/// Status a pump starts the simulation with.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub enum PumpStatus {
    #[default]
    Open,
    Closed,
    /// `[STATUS] pump 0.85`: starts running at this relative speed.
    Speed(f64),
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Pump {
    pub id: String,
    pub start: String,
    pub end: String,
    pub vertices: Vec<Point2>,
    pub description: String,
    pub tag: String,
    /// Head-flow curve (`HEAD`). Empty when the pump is defined by constant `power`.
    pub head_curve: String,
    pub power: Option<f64>,
    /// Relative speed (`SPEED`), 1 when absent.
    pub speed: Option<f64>,
    pub speed_pattern: String,
    pub status: PumpStatus,
    pub efficiency_curve: String,
    pub energy_price: Option<f64>,
    pub price_pattern: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Valve {
    pub id: String,
    pub start: String,
    pub end: String,
    pub vertices: Vec<Point2>,
    pub description: String,
    pub tag: String,
    pub diameter: f64,
    pub kind: ValveType,
    /// Pressure (PRV/PSV/PBV), flow (FCV), loss coefficient (TCV) or percent open (PCV).
    /// Unused for GPVs, whose behaviour comes from `curve`.
    pub setting: f64,
    /// Head-loss curve of a GPV, or optional characteristic curve of a PCV.
    pub curve: String,
    pub minor_loss: f64,
    pub status: ValveStatus,
}

impl Default for Valve {
    fn default() -> Self {
        Self {
            id: String::new(),
            start: String::new(),
            end: String::new(),
            vertices: Vec::new(),
            description: String::new(),
            tag: String::new(),
            diameter: 12.0,
            kind: ValveType::Prv,
            setting: 0.0,
            curve: String::new(),
            minor_loss: 0.0,
            status: ValveStatus::None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct MapLabel {
    /// Editor-local key; `.inp` files do not name labels.
    pub key: u32,
    pub x: f64,
    pub y: f64,
    pub text: String,
    pub anchor_node: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Pattern {
    pub id: String,
    pub comment: String,
    pub multipliers: Vec<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Curve {
    pub id: String,
    pub kind: CurveType,
    pub comment: String,
    pub points: Vec<Point2>,
}

/// A rule-based control. `lines` excludes the `RULE <name>` header. Remarks after a semicolon are part of the lines.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Rule {
    pub name: String,
    pub lines: Vec<String>,
}

string_enum! {
    pub enum Unbalanced { Stop = "STOP", Continue = "CONTINUE" }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HydraulicOptions {
    pub flow_units: FlowUnit,
    /// `None` = EPANET's default for the unit system (psi or metres).
    pub pressure_units: Option<PressureUnit>,
    pub headloss: HeadlossFormula,
    pub specific_gravity: f64,
    pub viscosity: f64,
    pub trials: u32,
    pub accuracy: f64,
    pub unbalanced: Unbalanced,
    /// Extra trials after `CONTINUE`.
    pub unbalanced_trials: u32,
    pub default_pattern: String,
    pub demand_multiplier: f64,
    pub emitter_exponent: f64,
    /// EPANET 2.3 `BACKFLOW ALLOWED`.
    pub emitter_backflow: bool,
    pub demand_model: DemandModel,
    pub minimum_pressure: f64,
    pub required_pressure: f64,
    pub pressure_exponent: f64,
    pub check_freq: u32,
    pub max_check: u32,
    pub damp_limit: f64,
    pub head_error: f64,
    pub flow_change: f64,
    /// `[OPTIONS]` lines this version does not model, written back verbatim.
    pub extra: Vec<String>,
}

impl Default for HydraulicOptions {
    fn default() -> Self {
        Self {
            flow_units: FlowUnit::Gpm,
            pressure_units: None,
            headloss: HeadlossFormula::HazenWilliams,
            specific_gravity: 1.0,
            viscosity: 1.0,
            trials: 200,
            accuracy: 0.001,
            unbalanced: Unbalanced::Continue,
            unbalanced_trials: 10,
            default_pattern: String::new(),
            demand_multiplier: 1.0,
            emitter_exponent: 0.5,
            emitter_backflow: true,
            demand_model: DemandModel::Dda,
            minimum_pressure: 0.0,
            required_pressure: 0.1,
            pressure_exponent: 0.5,
            check_freq: 2,
            max_check: 10,
            damp_limit: 0.0,
            head_error: 0.0,
            flow_change: 0.0,
            extra: Vec::new(),
        }
    }
}

impl HydraulicOptions {
    pub fn pressure_unit(&self) -> PressureUnit {
        self.pressure_units.unwrap_or(PressureUnit::default_for(self.flow_units))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QualityOptions {
    pub analysis: QualityAnalysis,
    pub chemical_name: String,
    pub chemical_units: String,
    pub trace_node: String,
    pub diffusivity: f64,
    pub tolerance: f64,
}

impl Default for QualityOptions {
    fn default() -> Self {
        Self {
            analysis: QualityAnalysis::None,
            chemical_name: "Chlorine".into(),
            chemical_units: "mg/L".into(),
            trace_node: String::new(),
            diffusivity: 1.0,
            tolerance: 0.01,
        }
    }
}

impl QualityOptions {
    /// Unit of simulated quality values.
    pub fn unit(&self) -> &str {
        match self.analysis {
            QualityAnalysis::None => "",
            QualityAnalysis::Chemical => &self.chemical_units,
            QualityAnalysis::Age => "h",
            QualityAnalysis::Trace => "%",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReactionOptions {
    pub bulk_order: f64,
    pub wall_order: f64,
    pub tank_order: f64,
    pub global_bulk: f64,
    pub global_wall: f64,
    pub limiting_potential: f64,
    pub roughness_correlation: f64,
}

impl Default for ReactionOptions {
    fn default() -> Self {
        Self {
            bulk_order: 1.0,
            wall_order: 1.0,
            tank_order: 1.0,
            global_bulk: 0.0,
            global_wall: 0.0,
            limiting_potential: 0.0,
            roughness_correlation: 0.0,
        }
    }
}

/// `[TIMES]`, all values in seconds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimeOptions {
    pub duration: i64,
    pub hydraulic_step: i64,
    /// `None` = EPANET derives it (hydraulic step / 10).
    pub quality_step: Option<i64>,
    pub rule_step: Option<i64>,
    pub pattern_step: i64,
    pub pattern_start: i64,
    pub report_step: i64,
    pub report_start: i64,
    /// Clock time at simulation start, seconds after midnight.
    pub start_clock: i64,
    pub statistic: ReportStatistic,
}

impl Default for TimeOptions {
    fn default() -> Self {
        Self {
            duration: 0,
            hydraulic_step: 3600,
            quality_step: None,
            rule_step: None,
            pattern_step: 3600,
            pattern_start: 0,
            report_step: 3600,
            report_start: 0,
            start_clock: 0,
            statistic: ReportStatistic::None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnergyOptions {
    pub global_efficiency: f64,
    pub global_price: f64,
    pub price_pattern: String,
    pub demand_charge: f64,
}

impl Default for EnergyOptions {
    fn default() -> Self {
        Self { global_efficiency: 75.0, global_price: 0.0, price_pattern: String::new(), demand_charge: 0.0 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReportOptions {
    /// `YES`, `NO` or `FULL`.
    pub status: String,
    pub summary: bool,
    pub energy: bool,
    pub page: u32,
    /// Remaining `[REPORT]` lines, verbatim.
    pub extra: Vec<String>,
}

impl Default for ReportOptions {
    fn default() -> Self {
        Self { status: "YES".into(), summary: false, energy: false, page: 0, extra: Vec::new() }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BackdropOptions {
    pub dimensions: Option<BBox>,
    pub units: MapUnits,
    pub file: String,
    pub offset: Point2,
}

impl Default for BackdropOptions {
    fn default() -> Self {
        Self { dimensions: None, units: MapUnits::None, file: String::new(), offset: Point2::default() }
    }
}

/// Values given to newly drawn elements.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectDefaults {
    pub junction_prefix: String,
    pub reservoir_prefix: String,
    pub tank_prefix: String,
    pub pipe_prefix: String,
    pub pump_prefix: String,
    pub valve_prefix: String,
    pub id_increment: u32,
    pub node_elevation: f64,
    pub tank_diameter: f64,
    pub tank_height: f64,
    pub pipe_length: f64,
    /// Compute pipe lengths from map coordinates while drawing.
    pub auto_length: bool,
    pub pipe_diameter: f64,
    pub pipe_roughness: f64,
}

impl ProjectDefaults {
    /// Sensible starting values in the project's own unit system.
    pub fn for_units(flow: FlowUnit, headloss: HeadlossFormula) -> Self {
        let si = flow.is_si();
        Self {
            junction_prefix: "J".into(),
            reservoir_prefix: "R".into(),
            tank_prefix: "T".into(),
            pipe_prefix: "P".into(),
            pump_prefix: "PU".into(),
            valve_prefix: "V".into(),
            id_increment: 1,
            node_elevation: 0.0,
            tank_diameter: if si { 15.0 } else { 50.0 },
            tank_height: if si { 6.0 } else { 20.0 },
            pipe_length: if si { 100.0 } else { 330.0 },
            auto_length: true,
            pipe_diameter: if si { 150.0 } else { 6.0 },
            pipe_roughness: match headloss {
                HeadlossFormula::HazenWilliams => 130.0,
                // Millimetres, or thousandths of a foot.
                HeadlossFormula::DarcyWeisbach => if si { 0.1 } else { 0.33 },
                HeadlossFormula::ChezyManning => 0.011,
            },
        }
    }
}

impl Default for ProjectDefaults {
    fn default() -> Self {
        Self::for_units(FlowUnit::Gpm, HeadlossFormula::HazenWilliams)
    }
}

string_enum! {
    pub enum ElementKind {
        Junction = "Junction", Reservoir = "Reservoir", Tank = "Tank",
        Pipe = "Pipe", Pump = "Pump", Valve = "Valve", Label = "Label",
    }
}

impl ElementKind {
    pub const fn is_node(self) -> bool {
        matches!(self, Self::Junction | Self::Reservoir | Self::Tank)
    }

    pub const fn is_link(self) -> bool {
        matches!(self, Self::Pipe | Self::Pump | Self::Valve)
    }
}

/// Reference to one element. Nodes and links live in separate ID spaces, so an ID alone is
/// ambiguous (`Net1` has both a node and a pipe called `10`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ElementRef {
    pub kind: ElementKind,
    /// For labels, the decimal `MapLabel::key`.
    pub id: String,
}

impl ElementRef {
    pub fn new(kind: ElementKind, id: impl Into<String>) -> Self {
        Self { kind, id: id.into() }
    }
}

/// Borrowed view of any link.
#[derive(Debug, Clone, Copy)]
pub struct LinkView<'a> {
    pub kind: ElementKind,
    pub id: &'a str,
    pub start: &'a str,
    pub end: &'a str,
    pub vertices: &'a [Point2],
}

/// Borrowed view of any node. `elevation` is the reservoir's total head for reservoirs.
#[derive(Debug, Clone, Copy)]
pub struct NodeView<'a> {
    pub kind: ElementKind,
    pub id: &'a str,
    pub pos: Point2,
    pub elevation: f64,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct EpanetModel {
    pub title: Vec<String>,
    pub junctions: Vec<Junction>,
    pub reservoirs: Vec<Reservoir>,
    pub tanks: Vec<Tank>,
    pub pipes: Vec<Pipe>,
    pub pumps: Vec<Pump>,
    pub valves: Vec<Valve>,
    pub labels: Vec<MapLabel>,
    pub patterns: Vec<Pattern>,
    pub curves: Vec<Curve>,
    /// Simple `LINK x status IF ...` controls, one per line. Remarks after a semicolon stay, also on lines of their own.
    pub controls: Vec<String>,
    pub rules: Vec<Rule>,

    pub hydraulics: HydraulicOptions,
    pub quality: QualityOptions,
    pub reactions: ReactionOptions,
    pub times: TimeOptions,
    pub energy: EnergyOptions,
    pub report: ReportOptions,
    pub backdrop: BackdropOptions,
    pub defaults: ProjectDefaults,

    /// Design basis, unit rates and coordinate system.
    pub settings: ProjectSettings,
    pub elevation_metadata: ElevationProjectMetadata,
    pub elevation_provenance: BTreeMap<String, ElevationProvenance>,

    /// Sections this version does not model, written back verbatim (header without brackets).
    pub extra_sections: Vec<(String, Vec<String>)>,
}

/// Node keywords and link keywords of the control/rule language.
const NODE_WORDS: [&str; 4] = ["NODE", "JUNC", "RESERV", "TANK"];
const LINK_WORDS: [&str; 4] = ["LINK", "PIPE", "PUMP", "VALVE"];

#[derive(Clone, Copy, PartialEq)]
enum IdSpace {
    Node,
    Link,
}

/// A line of controls or rules without the remark after the semicolon.
pub fn without_remark(line: &str) -> &str {
    line.split(';').next().unwrap_or_default().trim_end()
}

/// Byte ranges of the IDs in `line` that refer to an object of the given space.
fn control_id_spans(line: &str, space: IdSpace) -> Vec<(usize, usize)> {
    let words = match space {
        IdSpace::Node => NODE_WORDS,
        IdSpace::Link => LINK_WORDS,
    };
    let base = line.as_ptr() as usize;
    let toks: Vec<(usize, &str)> =
        without_remark(line).split_whitespace().map(|w| (w.as_ptr() as usize - base, w)).collect();
    // EPANET compares keywords by prefix, so "RESERVOIR" and "RESERV" are the same word.
    toks.windows(2)
        .filter(|w| words.iter().any(|k| w[0].1.to_ascii_uppercase().starts_with(k)))
        .map(|w| (w[1].0, w[1].0 + w[1].1.len()))
        .collect()
}

fn control_mentions(line: &str, space: IdSpace, ids: &HashSet<&str>) -> bool {
    control_id_spans(line, space).iter().any(|&(a, b)| ids.contains(&line[a..b]))
}

fn control_rename(line: &mut String, space: IdSpace, old: &str, new: &str) {
    for (a, b) in control_id_spans(line, space).into_iter().rev() {
        if &line[a..b] == old {
            line.replace_range(a..b, new);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RenameError {
    #[error("the ID is empty")]
    Empty,
    #[error("IDs cannot contain spaces, semicolons or quotation marks")]
    InvalidCharacter,
    #[error("IDs are limited to {0} bytes")]
    TooLong(usize),
    #[error("\"{0}\" is already in use")]
    Duplicate(String),
    #[error("\"{0}\" does not exist")]
    NotFound(String),
}

/// Checks an ID against the EPANET / SWMM lexical rules.
pub fn validate_id(id: &str, max_len: usize) -> Result<&str, RenameError> {
    let id = id.trim();
    if id.is_empty() {
        return Err(RenameError::Empty);
    }
    if id.chars().any(|c| c.is_whitespace() || c.is_control() || c == ';' || c == '"') || id.starts_with('[') {
        return Err(RenameError::InvalidCharacter);
    }
    if id.len() > max_len {
        return Err(RenameError::TooLong(max_len));
    }
    Ok(id)
}

impl EpanetModel {
    pub const MAX_ID: usize = cepanet_sys::EN_MAXID;

    /// Empty 24-hour project in the given units.
    pub fn new_project(flow: FlowUnit, headloss: HeadlossFormula) -> Self {
        let mut m = Self { defaults: ProjectDefaults::for_units(flow, headloss), ..Self::default() };
        m.hydraulics.flow_units = flow;
        m.hydraulics.headloss = headloss;
        m.times.duration = 24 * 3600;
        m
    }

    pub fn is_si(&self) -> bool {
        self.hydraulics.flow_units.is_si()
    }

    pub fn node_count(&self) -> usize {
        self.junctions.len() + self.reservoirs.len() + self.tanks.len()
    }

    pub fn link_count(&self) -> usize {
        self.pipes.len() + self.pumps.len() + self.valves.len()
    }

    pub fn is_empty(&self) -> bool {
        self.node_count() == 0 && self.link_count() == 0 && self.labels.is_empty()
    }

    /// All nodes: junctions, reservoirs, tanks.
    pub fn nodes(&self) -> impl Iterator<Item = NodeView<'_>> {
        let j = self.junctions.iter().map(|n| NodeView {
            kind: ElementKind::Junction, id: &n.id, pos: Point2::new(n.x, n.y), elevation: n.elevation,
        });
        let r = self.reservoirs.iter().map(|n| NodeView {
            kind: ElementKind::Reservoir, id: &n.id, pos: Point2::new(n.x, n.y), elevation: n.head,
        });
        let t = self.tanks.iter().map(|n| NodeView {
            kind: ElementKind::Tank, id: &n.id, pos: Point2::new(n.x, n.y), elevation: n.elevation,
        });
        j.chain(r).chain(t)
    }

    /// All links: pipes, pumps, valves.
    pub fn links(&self) -> impl Iterator<Item = LinkView<'_>> {
        let p = self.pipes.iter().map(|l| LinkView {
            kind: ElementKind::Pipe, id: &l.id, start: &l.start, end: &l.end, vertices: &l.vertices,
        });
        let u = self.pumps.iter().map(|l| LinkView {
            kind: ElementKind::Pump, id: &l.id, start: &l.start, end: &l.end, vertices: &l.vertices,
        });
        let v = self.valves.iter().map(|l| LinkView {
            kind: ElementKind::Valve, id: &l.id, start: &l.start, end: &l.end, vertices: &l.vertices,
        });
        p.chain(u).chain(v)
    }

    /// Node positions by ID. Build once and reuse: single lookups below are linear scans.
    pub fn node_positions(&self) -> HashMap<&str, Point2> {
        self.nodes().map(|n| (n.id, n.pos)).collect()
    }

    pub fn node(&self, id: &str) -> Option<NodeView<'_>> {
        self.nodes().find(|n| n.id == id)
    }

    pub fn link(&self, id: &str) -> Option<LinkView<'_>> {
        self.links().find(|l| l.id == id)
    }

    pub fn junction(&self, id: &str) -> Option<&Junction> {
        self.junctions.iter().find(|n| n.id == id)
    }

    pub fn junction_mut(&mut self, id: &str) -> Option<&mut Junction> {
        self.junctions.iter_mut().find(|n| n.id == id)
    }

    pub fn reservoir(&self, id: &str) -> Option<&Reservoir> {
        self.reservoirs.iter().find(|n| n.id == id)
    }

    pub fn reservoir_mut(&mut self, id: &str) -> Option<&mut Reservoir> {
        self.reservoirs.iter_mut().find(|n| n.id == id)
    }

    pub fn tank(&self, id: &str) -> Option<&Tank> {
        self.tanks.iter().find(|n| n.id == id)
    }

    pub fn tank_mut(&mut self, id: &str) -> Option<&mut Tank> {
        self.tanks.iter_mut().find(|n| n.id == id)
    }

    pub fn pipe(&self, id: &str) -> Option<&Pipe> {
        self.pipes.iter().find(|l| l.id == id)
    }

    pub fn pipe_mut(&mut self, id: &str) -> Option<&mut Pipe> {
        self.pipes.iter_mut().find(|l| l.id == id)
    }

    pub fn pump(&self, id: &str) -> Option<&Pump> {
        self.pumps.iter().find(|l| l.id == id)
    }

    pub fn pump_mut(&mut self, id: &str) -> Option<&mut Pump> {
        self.pumps.iter_mut().find(|l| l.id == id)
    }

    pub fn valve(&self, id: &str) -> Option<&Valve> {
        self.valves.iter().find(|l| l.id == id)
    }

    pub fn valve_mut(&mut self, id: &str) -> Option<&mut Valve> {
        self.valves.iter_mut().find(|l| l.id == id)
    }

    pub fn curve(&self, id: &str) -> Option<&Curve> {
        self.curves.iter().find(|c| c.id == id)
    }

    pub fn pattern(&self, id: &str) -> Option<&Pattern> {
        self.patterns.iter().find(|p| p.id == id)
    }

    pub fn label(&self, key: &str) -> Option<&MapLabel> {
        key.parse().ok().and_then(|k: u32| self.labels.iter().find(|l| l.key == k))
    }

    pub fn contains(&self, r: &ElementRef) -> bool {
        match r.kind {
            ElementKind::Label => self.label(&r.id).is_some(),
            k if k.is_node() => self.node(&r.id).is_some_and(|n| n.kind == k),
            k => self.link(&r.id).is_some_and(|l| l.kind == k),
        }
    }

    pub fn add_label(&mut self, at: Point2, text: impl Into<String>) -> u32 {
        let key = self.labels.iter().map(|l| l.key).max().map_or(1, |k| k + 1);
        self.labels.push(MapLabel { key, x: at.x, y: at.y, text: text.into(), anchor_node: String::new() });
        key
    }

    /// Start node, vertices, end node. Empty when an end node is missing.
    pub fn polyline(&self, link_id: &str) -> Vec<Point2> {
        let Some(l) = self.link(link_id) else { return Vec::new() };
        match (self.node(l.start), self.node(l.end)) {
            (Some(a), Some(b)) => {
                let mut pts = Vec::with_capacity(l.vertices.len() + 2);
                pts.push(a.pos);
                pts.extend_from_slice(l.vertices);
                pts.push(b.pos);
                pts
            }
            _ => Vec::new(),
        }
    }

    /// Drawn length in map units.
    pub fn map_length(&self, link_id: &str) -> f64 {
        polyline_length(&self.polyline(link_id))
    }

    /// Bounds of everything drawn; `None` for an empty map.
    pub fn bounds(&self) -> Option<BBox> {
        BBox::from_points(
            self.nodes()
                .map(|n| n.pos)
                .chain(self.links().flat_map(|l| l.vertices.iter().copied()))
                .chain(self.labels.iter().map(|l| Point2::new(l.x, l.y))),
        )
        .map(BBox::non_degenerate)
    }

    pub fn next_id(&self, kind: ElementKind) -> String {
        let d = &self.defaults;
        let prefix = match kind {
            ElementKind::Junction => &d.junction_prefix,
            ElementKind::Reservoir => &d.reservoir_prefix,
            ElementKind::Tank => &d.tank_prefix,
            ElementKind::Pipe => &d.pipe_prefix,
            ElementKind::Pump => &d.pump_prefix,
            ElementKind::Valve => &d.valve_prefix,
            ElementKind::Label => return String::new(),
        };
        let used: HashSet<&str> = if kind.is_node() {
            self.nodes().map(|n| n.id).collect()
        } else {
            self.links().map(|l| l.id).collect()
        };
        let step = u64::from(d.id_increment.max(1));
        (0u64..)
            .map(|i| format!("{prefix}{}", 1 + i * step))
            .find(|id| !used.contains(id.as_str()))
            .expect("unbounded candidate list")
    }

    pub fn set_node_position(&mut self, id: &str, to: Point2) -> bool {
        if let Some(n) = self.junction_mut(id) {
            (n.x, n.y) = (to.x, to.y);
        } else if let Some(n) = self.reservoir_mut(id) {
            (n.x, n.y) = (to.x, to.y);
        } else if let Some(n) = self.tank_mut(id) {
            (n.x, n.y) = (to.x, to.y);
        } else {
            return false;
        }
        true
    }

    /// Deletes elements together with everything that would dangle: links of a deleted node and
    /// controls/rules that name a deleted object (EPANET refuses to open files that do).
    /// Returns the elements actually removed, including cascaded links.
    pub fn delete(&mut self, targets: &[ElementRef]) -> Vec<ElementRef> {
        let nodes: HashSet<&str> = targets.iter().filter(|t| t.kind.is_node()).map(|t| t.id.as_str()).collect();
        let mut removed: Vec<ElementRef> = Vec::new();
        for n in self.nodes().filter(|n| nodes.contains(n.id)) {
            removed.push(ElementRef::new(n.kind, n.id));
        }
        let picked: HashSet<&str> = targets.iter().filter(|t| t.kind.is_link()).map(|t| t.id.as_str()).collect();
        let links: Vec<ElementRef> = self
            .links()
            .filter(|l| picked.contains(l.id) || nodes.contains(l.start) || nodes.contains(l.end))
            .map(|l| ElementRef::new(l.kind, l.id))
            .collect();
        let link_ids: HashSet<&str> = links.iter().map(|l| l.id.as_str()).collect();

        self.junctions.retain(|n| !nodes.contains(n.id.as_str()));
        self.reservoirs.retain(|n| !nodes.contains(n.id.as_str()));
        self.tanks.retain(|n| !nodes.contains(n.id.as_str()));
        self.elevation_provenance.retain(|id, _| !nodes.contains(id.as_str()));
        self.pipes.retain(|l| !link_ids.contains(l.id.as_str()));
        self.pumps.retain(|l| !link_ids.contains(l.id.as_str()));
        self.valves.retain(|l| !link_ids.contains(l.id.as_str()));

        let dangling = |line: &String| {
            control_mentions(line, IdSpace::Node, &nodes) || control_mentions(line, IdSpace::Link, &link_ids)
        };
        self.controls.retain(|c| !dangling(c));
        self.rules.retain(|r| !r.lines.iter().any(dangling));

        if nodes.contains(self.quality.trace_node.as_str()) {
            self.quality.trace_node.clear();
            if self.quality.analysis == QualityAnalysis::Trace {
                self.quality.analysis = QualityAnalysis::None;
            }
        }
        for l in &mut self.labels {
            if nodes.contains(l.anchor_node.as_str()) {
                l.anchor_node.clear();
            }
        }
        drop(link_ids);
        removed.extend(links);

        for t in targets.iter().filter(|t| t.kind == ElementKind::Label) {
            let before = self.labels.len();
            self.labels.retain(|l| l.key.to_string() != t.id);
            if self.labels.len() != before {
                removed.push(t.clone());
            }
        }
        removed
    }

    pub fn rename_node(&mut self, old: &str, new: &str) -> Result<(), RenameError> {
        let new = validate_id(new, Self::MAX_ID)?;
        if new == old {
            return Ok(());
        }
        if self.node(new).is_some() {
            return Err(RenameError::Duplicate(new.into()));
        }
        if let Some(n) = self.junction_mut(old) {
            n.id = new.into();
        } else if let Some(n) = self.reservoir_mut(old) {
            n.id = new.into();
        } else if let Some(n) = self.tank_mut(old) {
            n.id = new.into();
        } else {
            return Err(RenameError::NotFound(old.into()));
        }
        let ends = self
            .pipes
            .iter_mut()
            .map(|l| (&mut l.start, &mut l.end))
            .chain(self.pumps.iter_mut().map(|l| (&mut l.start, &mut l.end)))
            .chain(self.valves.iter_mut().map(|l| (&mut l.start, &mut l.end)));
        for (a, b) in ends {
            for end in [a, b] {
                if end == old {
                    *end = new.into();
                }
            }
        }
        self.rename_in_controls(IdSpace::Node, old, new);
        if let Some(p) = self.elevation_provenance.remove(old) {
            self.elevation_provenance.insert(new.into(), p);
        }
        if self.quality.trace_node == old {
            self.quality.trace_node = new.into();
        }
        for l in self.labels.iter_mut().filter(|l| l.anchor_node == old) {
            l.anchor_node = new.into();
        }
        Ok(())
    }

    pub fn rename_link(&mut self, old: &str, new: &str) -> Result<(), RenameError> {
        let new = validate_id(new, Self::MAX_ID)?;
        if new == old {
            return Ok(());
        }
        if self.link(new).is_some() {
            return Err(RenameError::Duplicate(new.into()));
        }
        if let Some(l) = self.pipe_mut(old) {
            l.id = new.into();
        } else if let Some(l) = self.pump_mut(old) {
            l.id = new.into();
        } else if let Some(l) = self.valve_mut(old) {
            l.id = new.into();
        } else {
            return Err(RenameError::NotFound(old.into()));
        }
        self.rename_in_controls(IdSpace::Link, old, new);
        Ok(())
    }

    fn rename_in_controls(&mut self, space: IdSpace, old: &str, new: &str) {
        let lines = self.controls.iter_mut().chain(self.rules.iter_mut().flat_map(|r| r.lines.iter_mut()));
        for line in lines {
            control_rename(line, space, old, new);
        }
    }

    /// Swaps the end nodes of a link, keeping its drawn shape.
    pub fn reverse_link(&mut self, id: &str) -> bool {
        let (a, b, v) = if let Some(l) = self.pipe_mut(id) {
            (&mut l.start, &mut l.end, &mut l.vertices)
        } else if let Some(l) = self.pumps.iter_mut().find(|l| l.id == id) {
            (&mut l.start, &mut l.end, &mut l.vertices)
        } else if let Some(l) = self.valves.iter_mut().find(|l| l.id == id) {
            (&mut l.start, &mut l.end, &mut l.vertices)
        } else {
            return false;
        };
        std::mem::swap(a, b);
        v.reverse();
        true
    }

    /// Total base demand of all junctions including the global multiplier, in model flow units.
    pub fn total_base_demand(&self) -> f64 {
        self.junctions.iter().map(Junction::base_demand).sum::<f64>() * self.hydraulics.demand_multiplier
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> EpanetModel {
        let mut m = EpanetModel::new_project(FlowUnit::Lps, HeadlossFormula::HazenWilliams);
        m.junctions.push(Junction::new("10", Point2::new(0.0, 0.0), 5.0).with_demand(2.0));
        m.junctions.push(Junction::new("11", Point2::new(100.0, 0.0), 6.0));
        m.reservoirs.push(Reservoir::new("R1", Point2::new(-50.0, 0.0), 60.0));
        m.pipes.push(Pipe { id: "10".into(), start: "10".into(), end: "11".into(), ..Pipe::default() });
        m.pumps.push(Pump { id: "9".into(), start: "R1".into(), end: "10".into(), ..Pump::default() });
        m.controls = vec![
            "LINK 9 OPEN IF NODE 11 BELOW 110".into(),
            "LINK 9 CLOSED  AT TIME 10".into(),
        ];
        m.rules = vec![Rule { name: "1".into(), lines: vec!["IF JUNCTION 10 PRESSURE < 5".into(), "THEN PUMP 9 STATUS = OPEN".into()] }];
        m
    }

    #[test]
    fn node_and_link_id_spaces_stay_separate() {
        // Deleting *pipe* 10 must not drop a rule about *junction* 10, and "TIME 10" is not an ID.
        let mut m = sample();
        let removed = m.delete(&[ElementRef::new(ElementKind::Pipe, "10")]);
        assert_eq!(removed.len(), 1);
        assert_eq!((m.controls.len(), m.rules.len()), (2, 1));

        let mut m = sample();
        m.rename_link("10", "P10").unwrap();
        assert_eq!(m.rules[0].lines[0], "IF JUNCTION 10 PRESSURE < 5");
        m.rename_node("10", "J10").unwrap();
        assert_eq!(m.rules[0].lines[0], "IF JUNCTION J10 PRESSURE < 5");
        assert_eq!(m.controls[1], "LINK 9 CLOSED  AT TIME 10");
        assert_eq!(m.pipes[0].start, "J10");
    }

    #[test]
    fn deleting_a_node_cascades() {
        let mut m = sample();
        let removed = m.delete(&[ElementRef::new(ElementKind::Junction, "10")]);
        assert_eq!(removed.len(), 3);
        assert!(m.pipes.is_empty() && m.pumps.is_empty());
        assert!(m.controls.is_empty() && m.rules.is_empty());
    }

    #[test]
    fn rename_rejects_bad_ids() {
        let mut m = sample();
        assert_eq!(m.rename_node("10", "11"), Err(RenameError::Duplicate("11".into())));
        assert_eq!(m.rename_node("10", "a b"), Err(RenameError::InvalidCharacter));
        assert_eq!(m.rename_node("10", &"x".repeat(32)), Err(RenameError::TooLong(31)));
        assert_eq!(m.rename_node("zz", "ok"), Err(RenameError::NotFound("zz".into())));
        // A link may share a node's ID.
        assert_eq!(m.rename_link("9", "11"), Ok(()));
    }

    #[test]
    fn next_id_skips_used() {
        let mut m = sample();
        m.junctions.push(Junction::new("J1", Point2::default(), 0.0));
        assert_eq!(m.next_id(ElementKind::Junction), "J2");
    }
}
