//! In-memory SWMM 5.2 project.
//!
//! Design rule: anything the application does not edit is still stored and written back.
//! Opening a file and saving it must never change what the engine computes.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::lift_station::LiftStationRecord;
use super::mesh::SurfaceMesh;
use crate::epanet::model::{RenameError, validate_id};
use crate::geo::crs::Crs;
use crate::geo::elevation::{ElevationProjectMetadata, ElevationProvenance};
use crate::geometry::{BBox, Point2, polygon_area, polygon_centroid};
use crate::project::ProjectSettings;
use crate::string_enum;
use crate::units::{ACRE_M2, FT_TO_M, FlowUnit, HECTARE_M2};

string_enum! {
    pub enum SwmmFlowUnit { Cfs = "CFS", Gpm = "GPM", Mgd = "MGD", Cms = "CMS", Lps = "LPS", Mld = "MLD" }
}

impl SwmmFlowUnit {
    /// The same unit in the EPANET unit system, which owns labels and conversions.
    pub const fn flow_unit(self) -> FlowUnit {
        match self {
            Self::Cfs => FlowUnit::Cfs,
            Self::Gpm => FlowUnit::Gpm,
            Self::Mgd => FlowUnit::Mgd,
            Self::Cms => FlowUnit::Cms,
            Self::Lps => FlowUnit::Lps,
            Self::Mld => FlowUnit::Mld,
        }
    }

    pub const fn is_si(self) -> bool {
        self.flow_unit().is_si()
    }

    pub const fn label(self) -> &'static str {
        self.flow_unit().label()
    }

    pub const fn length_label(self) -> &'static str {
        self.flow_unit().length_label()
    }

    pub const fn velocity_label(self) -> &'static str {
        self.flow_unit().velocity_label()
    }

    pub const fn area_label(self) -> &'static str {
        if self.is_si() { "ha" } else { "ac" }
    }

    pub const fn rain_label(self) -> &'static str {
        if self.is_si() { "mm/h" } else { "in/h" }
    }

    pub const fn meters_per_length(self) -> f64 {
        if self.is_si() { 1.0 } else { FT_TO_M }
    }
}

string_enum! {
    pub enum RoutingModel { Steady = "STEADY", KinematicWave = "KINWAVE", DynamicWave = "DYNWAVE" }
}

impl RoutingModel {
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Steady => "Steady flow",
            Self::KinematicWave => "Kinematic wave",
            Self::DynamicWave => "Dynamic wave",
        }
    }
}

string_enum! {
    pub enum InfiltrationMethod {
        Horton = "HORTON",
        ModifiedHorton = "MODIFIED_HORTON",
        GreenAmpt = "GREEN_AMPT",
        ModifiedGreenAmpt = "MODIFIED_GREEN_AMPT",
        CurveNumber = "CURVE_NUMBER",
    }
}

impl InfiltrationMethod {
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Horton => "Horton",
            Self::ModifiedHorton => "Modified Horton",
            Self::GreenAmpt => "Green-Ampt",
            Self::ModifiedGreenAmpt => "Modified Green-Ampt",
            Self::CurveNumber => "Curve number",
        }
    }

    /// Name and unit of each `[INFILTRATION]` column. Unit placeholders: `{r}` rate, `{d}` depth.
    pub const fn parameters(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Horton | Self::ModifiedHorton => &[
                ("Max. rate", "{r}"), ("Min. rate", "{r}"), ("Decay constant", "1/h"),
                ("Drying time", "d"), ("Max. volume", "{d}"),
            ],
            Self::GreenAmpt | Self::ModifiedGreenAmpt => {
                &[("Suction head", "{d}"), ("Conductivity", "{r}"), ("Initial deficit", "")]
            }
            Self::CurveNumber => &[("Curve number", ""), ("Conductivity (unused)", "{r}"), ("Drying time", "d")],
        }
    }

    /// Typical urban soil values (sandy loam / CN 80), for newly drawn subcatchments.
    pub fn defaults(self, si: bool) -> Vec<f64> {
        let (rate, depth) = if si { (1.0, 1.0) } else { (1.0 / 25.4, 1.0 / 25.4) };
        match self {
            Self::Horton | Self::ModifiedHorton => vec![75.0 * rate, 10.0 * rate, 4.0, 7.0, 0.0],
            Self::GreenAmpt | Self::ModifiedGreenAmpt => vec![110.0 * depth, 10.9 * rate, 0.246],
            Self::CurveNumber => vec![80.0, 12.7 * rate, 7.0],
        }
    }
}

string_enum! {
    pub enum LinkOffsets { Depth = "DEPTH", Elevation = "ELEVATION" }
}
string_enum! {
    pub enum ForceMainEquation { HazenWilliams = "H-W", DarcyWeisbach = "D-W" }
}

/// Outfall boundary condition.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub enum OutfallKind {
    #[default]
    Free,
    Normal,
    Fixed(f64),
    /// Tidal curve ID.
    Tidal(String),
    /// Stage time series ID.
    TimeSeries(String),
}

impl OutfallKind {
    pub const fn keyword(&self) -> &'static str {
        match self {
            Self::Free => "FREE",
            Self::Normal => "NORMAL",
            Self::Fixed(_) => "FIXED",
            Self::Tidal(_) => "TIDAL",
            Self::TimeSeries(_) => "TIMESERIES",
        }
    }
}

string_enum! {
    /// Every cross-section shape of SWMM 5.2.
    pub enum XsectShape {
        Dummy = "DUMMY",
        Circular = "CIRCULAR",
        FilledCircular = "FILLED_CIRCULAR",
        RectClosed = "RECT_CLOSED",
        RectOpen = "RECT_OPEN",
        Trapezoidal = "TRAPEZOIDAL",
        Triangular = "TRIANGULAR",
        Parabolic = "PARABOLIC",
        Power = "POWER",
        RectTriangular = "RECT_TRIANGULAR",
        RectRound = "RECT_ROUND",
        ModBasketHandle = "MODBASKETHANDLE",
        HorizEllipse = "HORIZ_ELLIPSE",
        VertEllipse = "VERT_ELLIPSE",
        Arch = "ARCH",
        Egg = "EGG",
        Horseshoe = "HORSESHOE",
        Gothic = "GOTHIC",
        Catenary = "CATENARY",
        SemiElliptical = "SEMIELLIPTICAL",
        BasketHandle = "BASKETHANDLE",
        SemiCircular = "SEMICIRCULAR",
        /// Natural channel; `XSection::reference` names the transect.
        Irregular = "IRREGULAR",
        /// Shape curve; `XSection::reference` names the curve.
        Custom = "CUSTOM",
        ForceMain = "FORCE_MAIN",
        /// `XSection::reference` names the street section.
        Street = "STREET",
    }
}

impl XsectShape {
    pub const fn uses_reference(self) -> bool {
        matches!(self, Self::Irregular | Self::Custom | Self::Street)
    }

    pub const fn is_open(self) -> bool {
        matches!(
            self,
            Self::RectOpen | Self::Trapezoidal | Self::Triangular | Self::Parabolic | Self::Power | Self::Irregular | Self::Street
        )
    }

    /// Full depth is `geom1` and the section is a round pipe.
    pub const fn is_round(self) -> bool {
        matches!(self, Self::Circular | Self::ForceMain | Self::FilledCircular)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct XSection {
    pub shape: XsectShape,
    /// Height / diameter, width, and up to two shape parameters, in project length units.
    pub geom: [f64; 4],
    pub barrels: u32,
    pub culvert_code: Option<u32>,
    /// Transect, shape curve or street ID for shapes that need one.
    pub reference: String,
}

impl XSection {
    pub fn circular(diameter: f64) -> Self {
        Self {
            shape: XsectShape::Circular,
            geom: [diameter, 0.0, 0.0, 0.0],
            barrels: 1,
            culvert_code: None,
            reference: String::new(),
        }
    }

    pub const fn height(&self) -> f64 {
        self.geom[0]
    }

    /// Full-flow area and hydraulic radius of one barrel for the shapes with a closed form.
    /// `None` for tabulated shapes: callers must not guess.
    pub fn full_section(&self) -> Option<(f64, f64)> {
        use std::f64::consts::PI;
        let [g1, g2, g3, g4] = self.geom;
        let (area, perimeter) = match self.shape {
            XsectShape::Circular | XsectShape::ForceMain => (PI * g1 * g1 / 4.0, PI * g1),
            XsectShape::RectClosed => (g1 * g2, 2.0 * (g1 + g2)),
            XsectShape::RectOpen => (g1 * g2, 2.0 * g1 + g2),
            XsectShape::Trapezoidal => (
                g1 * (g2 + 0.5 * g1 * (g3 + g4)),
                g2 + g1 * ((1.0 + g3 * g3).sqrt() + (1.0 + g4 * g4).sqrt()),
            ),
            XsectShape::Triangular => {
                let slope = g2 / (2.0 * g1);
                (g1 * g2 / 2.0, 2.0 * g1 * (1.0 + slope * slope).sqrt())
            }
            _ => return None,
        };
        (area > 0.0 && perimeter > 0.0).then(|| (area, area / perimeter))
    }
}

string_enum! {
    pub enum SwmmCurveType {
        Storage = "STORAGE",
        Shape = "SHAPE",
        Diversion = "DIVERSION",
        Tidal = "TIDAL",
        Pump1 = "PUMP1",
        Pump2 = "PUMP2",
        Pump3 = "PUMP3",
        Pump4 = "PUMP4",
        Pump5 = "PUMP5",
        Rating = "RATING",
        Control = "CONTROL",
        Weir = "WEIR",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SwmmCurve {
    pub id: String,
    pub kind: SwmmCurveType,
    pub points: Vec<Point2>,
}

string_enum! {
    pub enum SwmmElementKind {
        Junction = "Manhole",
        Outfall = "Outfall",
        Storage = "Storage",
        Divider = "Divider",
        Conduit = "Conduit",
        Pump = "Pump",
        Orifice = "Orifice",
        Weir = "Weir",
        Outlet = "Outlet",
        Subcatchment = "Subcatchment",
        RainGage = "Rain gage",
    }
}

impl SwmmElementKind {
    pub const fn is_node(self) -> bool {
        matches!(self, Self::Junction | Self::Outfall | Self::Storage | Self::Divider)
    }

    pub const fn is_link(self) -> bool {
        matches!(self, Self::Conduit | Self::Pump | Self::Orifice | Self::Weir | Self::Outlet)
    }

    /// Usual beginning of new IDs.
    pub const fn prefix(self) -> &'static str {
        match self {
            Self::Junction => "MH-",
            Self::Outfall => "OF-",
            Self::Storage => "SU-",
            Self::Divider => "DV-",
            Self::Conduit => "C-",
            Self::Pump => "PMP-",
            Self::Orifice => "OR-",
            Self::Weir => "W-",
            Self::Outlet => "OL-",
            Self::Subcatchment => "SC-",
            Self::RainGage => "RG-",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SwmmElementRef {
    pub kind: SwmmElementKind,
    pub id: String,
}

impl SwmmElementRef {
    pub fn new(kind: SwmmElementKind, id: impl Into<String>) -> Self {
        Self { kind, id: id.into() }
    }
}

/// Direct external inflow of the `FLOW` constituent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DirectInflow {
    pub time_series: String,
    pub scale: f64,
    pub baseline: f64,
    pub baseline_pattern: String,
}

impl Default for DirectInflow {
    fn default() -> Self {
        Self { time_series: String::new(), scale: 1.0, baseline: 0.0, baseline_pattern: String::new() }
    }
}

impl DirectInflow {
    pub fn is_empty(&self) -> bool {
        self.time_series.is_empty() && self.baseline == 0.0
    }
}

/// Ground surface at a node, kept apart from the hydraulic rim so that a terrain fetch can
/// never silently move an invert or a rim.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Ground {
    /// Survey or DEM elevation; never written by Auto-Design.
    pub raw: Option<f64>,
    /// Monotone design ground fitted by Auto-Design.
    pub design: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Manhole {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub invert: f64,
    pub max_depth: f64,
    pub init_depth: f64,
    pub surcharge_depth: f64,
    pub ponded_area: f64,
    pub inflow: DirectInflow,
    pub ground: Ground,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Outfall {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub invert: f64,
    pub kind: OutfallKind,
    pub gated: bool,
    /// Subcatchment that receives the outfall's discharge.
    pub route_to: String,
    pub inflow: DirectInflow,
    pub ground: Ground,
}

/// Surface area of a storage unit as a function of depth.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum StorageShape {
    /// `area = a·depth^b + c`
    Functional { a: f64, b: f64, c: f64 },
    /// Storage curve ID.
    Tabular(String),
    /// `CYLINDRICAL`, `CONICAL`, `PARABOLIC` or `PYRAMIDAL` with its three coefficients.
    Geometric { keyword: String, params: [f64; 3] },
}

impl Default for StorageShape {
    fn default() -> Self {
        Self::Functional { a: 0.0, b: 0.0, c: 100.0 }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct StorageUnit {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub invert: f64,
    pub max_depth: f64,
    pub init_depth: f64,
    pub shape: StorageShape,
    pub surcharge_depth: f64,
    pub evap_fraction: f64,
    /// Green-Ampt seepage: suction head, conductivity, initial deficit.
    pub seepage: Option<[f64; 3]>,
    pub inflow: DirectInflow,
    pub ground: Ground,
}

/// Flow divider (only meaningful for steady and kinematic wave routing).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Divider {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub invert: f64,
    pub diverted_link: String,
    /// `OVERFLOW`, `CUTOFF`, `TABULAR` or `WEIR`.
    pub keyword: String,
    /// Parameters belonging to `keyword`, verbatim.
    pub params: Vec<String>,
    pub max_depth: f64,
    pub init_depth: f64,
    pub surcharge_depth: f64,
    pub ponded_area: f64,
    pub inflow: DirectInflow,
    pub ground: Ground,
}

macro_rules! rim {
    ($($t:ty),+) => { $(impl $t {
        pub fn rim(&self) -> f64 {
            self.invert + self.max_depth
        }

        /// Raw ground if known, otherwise the rim.
        pub fn ground_or_rim(&self) -> f64 {
            self.ground.raw.unwrap_or_else(|| self.rim())
        }

        pub fn design_ground_or_rim(&self) -> f64 {
            self.ground.design.unwrap_or_else(|| self.ground_or_rim())
        }
    })+ };
}
rim!(Manhole, StorageUnit, Divider);

/// `[LOSSES]` of a conduit.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct ConduitLosses {
    pub entry: f64,
    pub exit: f64,
    pub average: f64,
    pub flap_gate: bool,
    pub seepage_rate: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Conduit {
    pub id: String,
    pub from: String,
    pub to: String,
    pub vertices: Vec<Point2>,
    pub length: f64,
    /// Manning's n.
    pub roughness: f64,
    /// Offsets above the node inverts, or absolute elevations when
    /// [`SwmmOptions::link_offsets`] is `Elevation` (`None` = `*`, at the invert).
    /// Use [`SwmmModel::conduit_inverts`] instead of interpreting these directly.
    pub in_offset: Option<f64>,
    pub out_offset: Option<f64>,
    pub init_flow: f64,
    pub max_flow: f64,
    pub section: XSection,
    pub losses: ConduitLosses,
}

impl Default for Conduit {
    fn default() -> Self {
        Self {
            id: String::new(),
            from: String::new(),
            to: String::new(),
            vertices: Vec::new(),
            length: 100.0,
            roughness: 0.013,
            in_offset: None,
            out_offset: None,
            init_flow: 0.0,
            max_flow: 0.0,
            section: XSection::circular(0.4),
            losses: ConduitLosses::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SwmmPump {
    pub id: String,
    pub from: String,
    pub to: String,
    pub vertices: Vec<Point2>,
    /// Pump curve ID, `*` for an ideal pump.
    pub curve: String,
    pub initially_on: bool,
    pub startup_depth: f64,
    pub shutoff_depth: f64,
}

impl Default for SwmmPump {
    fn default() -> Self {
        Self {
            id: String::new(),
            from: String::new(),
            to: String::new(),
            vertices: Vec::new(),
            curve: "*".into(),
            initially_on: true,
            startup_depth: 0.0,
            shutoff_depth: 0.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Orifice {
    pub id: String,
    pub from: String,
    pub to: String,
    pub vertices: Vec<Point2>,
    /// `SIDE` or `BOTTOM`.
    pub kind: String,
    pub offset: Option<f64>,
    pub discharge_coeff: f64,
    pub flap_gate: bool,
    /// Hours to open or close fully.
    pub open_close_time: f64,
    pub section: XSection,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Weir {
    pub id: String,
    pub from: String,
    pub to: String,
    pub vertices: Vec<Point2>,
    /// `TRANSVERSE`, `SIDEFLOW`, `V-NOTCH`, `TRAPEZOIDAL` or `ROADWAY`.
    pub kind: String,
    pub crest_offset: Option<f64>,
    pub discharge_coeff: f64,
    pub flap_gate: bool,
    /// Everything after the flap gate (EC, Cd2, surcharge, road width, surface, curve), verbatim.
    pub extra: Vec<String>,
    pub section: XSection,
}

/// Outlet link with a user-defined rating.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct OutletLink {
    pub id: String,
    pub from: String,
    pub to: String,
    pub vertices: Vec<Point2>,
    pub offset: Option<f64>,
    /// `TABULAR/DEPTH`, `FUNCTIONAL/HEAD`, ...
    pub kind: String,
    /// Rating curve ID, or the two coefficients.
    pub params: Vec<String>,
    pub flap_gate: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimeSeriesEntry {
    /// Date exactly as written in the file (`MM/DD/YYYY`), if any.
    pub date: Option<String>,
    /// `H:MM[:SS]` or decimal hours, as written.
    pub time: String,
    pub value: f64,
}

impl TimeSeriesEntry {
    pub fn new(time: impl Into<String>, value: f64) -> Self {
        Self { date: None, time: time.into(), value }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct TimeSeries {
    pub id: String,
    pub entries: Vec<TimeSeriesEntry>,
    /// External data file, used instead of `entries`.
    pub file: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SwmmOptions {
    pub flow_units: SwmmFlowUnit,
    pub infiltration: InfiltrationMethod,
    pub routing: RoutingModel,
    pub link_offsets: LinkOffsets,
    pub force_main: ForceMainEquation,
    pub allow_ponding: bool,
    pub start_date: String,
    pub start_time: String,
    pub report_start_date: String,
    pub report_start_time: String,
    pub end_date: String,
    pub end_time: String,
    pub report_step: String,
    pub wet_step: String,
    pub dry_step: String,
    pub routing_step: String,
    /// Minimum conduit slope, %.
    pub min_slope: f64,
    /// `None` = engine default.
    pub head_tolerance: Option<f64>,
    /// Remaining `[OPTIONS]` as (keyword, value), in file order.
    pub extra: Vec<(String, String)>,
}

impl Default for SwmmOptions {
    fn default() -> Self {
        let extra = [("VARIABLE_STEP", "0.75"), ("INERTIAL_DAMPING", "PARTIAL"), ("NORMAL_FLOW_LIMITED", "BOTH")];
        Self {
            flow_units: SwmmFlowUnit::Lps,
            infiltration: InfiltrationMethod::Horton,
            routing: RoutingModel::DynamicWave,
            link_offsets: LinkOffsets::Depth,
            force_main: ForceMainEquation::HazenWilliams,
            allow_ponding: false,
            start_date: "01/01/2026".into(),
            start_time: "00:00:00".into(),
            report_start_date: "01/01/2026".into(),
            report_start_time: "00:00:00".into(),
            end_date: "01/01/2026".into(),
            end_time: "06:00:00".into(),
            report_step: "00:15:00".into(),
            wet_step: "00:05:00".into(),
            dry_step: "01:00:00".into(),
            routing_step: "00:00:30".into(),
            min_slope: 0.0,
            head_tolerance: None,
            extra: extra.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum RainSource {
    TimeSeries(String),
    File { path: String, station: String, units: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RainGage {
    pub id: String,
    /// `INTENSITY`, `VOLUME` or `CUMULATIVE`.
    pub format: String,
    pub interval: String,
    pub snow_catch: f64,
    pub source: RainSource,
    /// `[SYMBOLS]` position.
    pub position: Option<Point2>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Subcatchment {
    pub id: String,
    pub rain_gage: String,
    /// Node or subcatchment that receives the runoff.
    pub outlet: String,
    /// Hectares or acres.
    pub area: f64,
    pub imperv_pct: f64,
    pub width: f64,
    pub slope_pct: f64,
    pub curb_length: f64,
    pub snow_pack: String,
    pub n_imperv: f64,
    pub n_perv: f64,
    /// Depression storage, mm or in.
    pub s_imperv: f64,
    pub s_perv: f64,
    pub pct_zero: f64,
    /// `OUTLET`, `IMPERVIOUS` or `PERVIOUS`.
    pub route_to: String,
    pub pct_routed: f64,
    /// Overrides [`SwmmOptions::infiltration`] for this subcatchment (SWMM 5.2).
    pub infiltration_method: Option<InfiltrationMethod>,
    /// Values in the order of [`InfiltrationMethod::parameters`].
    pub infiltration: Vec<f64>,
    pub polygon: Vec<Point2>,
}

impl Subcatchment {
    pub fn new(id: impl Into<String>, si: bool, method: InfiltrationMethod) -> Self {
        let depth = if si { 1.0 } else { 1.0 / 25.4 };
        Self {
            id: id.into(),
            rain_gage: String::new(),
            outlet: String::new(),
            area: 1.0,
            imperv_pct: 60.0,
            width: if si { 50.0 } else { 160.0 },
            slope_pct: 2.0,
            curb_length: 0.0,
            snow_pack: String::new(),
            n_imperv: 0.012,
            n_perv: 0.10,
            s_imperv: 1.5 * depth,
            s_perv: 4.0 * depth,
            pct_zero: 25.0,
            route_to: "OUTLET".into(),
            pct_routed: 100.0,
            infiltration_method: None,
            infiltration: method.defaults(si),
            polygon: Vec::new(),
        }
    }

    pub fn centroid(&self) -> Option<Point2> {
        polygon_centroid(&self.polygon)
    }

    /// Polygon area in hectares or acres. `metres_per_unit` scales map units to metres; with
    /// geographic coordinates the polygon is first projected to a local tangent plane.
    pub fn polygon_area_in_model_units(polygon: &[Point2], si: bool, crs: Option<&Crs>) -> f64 {
        let m2 = match crs {
            Some(crs) => crs.polygon_area_m2(polygon),
            None => polygon_area(polygon) * if si { 1.0 } else { FT_TO_M * FT_TO_M },
        };
        m2 / if si { HECTARE_M2 } else { ACRE_M2 }
    }

    /// Characteristic overland flow width, taken as the square root of the area.
    pub fn suggested_width(area: f64, si: bool) -> f64 {
        let m = (area * if si { HECTARE_M2 } else { ACRE_M2 }).max(0.0).sqrt();
        if si { m } else { m / FT_TO_M }
    }
}

/// Borrowed view of any node.
#[derive(Debug, Clone, Copy)]
pub struct SwmmNodeView<'a> {
    pub kind: SwmmElementKind,
    pub id: &'a str,
    pub pos: Point2,
    pub invert: f64,
    /// `None` for outfalls, which have no rim.
    pub max_depth: Option<f64>,
    pub ground: Ground,
}

impl SwmmNodeView<'_> {
    pub fn rim(&self) -> Option<f64> {
        self.max_depth.map(|d| self.invert + d)
    }
}

/// Borrowed view of any link.
#[derive(Debug, Clone, Copy)]
pub struct SwmmLinkView<'a> {
    pub kind: SwmmElementKind,
    pub id: &'a str,
    pub from: &'a str,
    pub to: &'a str,
    pub vertices: &'a [Point2],
}

/// Values given to newly drawn elements.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SwmmDefaults {
    /// Beginning of new IDs where it differs from [`SwmmElementKind::prefix`].
    pub prefixes: BTreeMap<SwmmElementKind, String>,
    pub id_increment: u32,
    /// Length of a new conduit when it is not taken from the map.
    pub length: f64,
    pub diameter: f64,
    pub roughness: f64,
    pub max_depth: f64,
    pub auto_length: bool,
}

impl SwmmDefaults {
    pub fn for_units(si: bool) -> Self {
        Self {
            prefixes: BTreeMap::new(),
            id_increment: 1,
            length: if si { 100.0 } else { 330.0 },
            diameter: if si { 0.3 } else { 1.0 },
            roughness: 0.013,
            max_depth: if si { 2.0 } else { 6.5 },
            auto_length: true,
        }
    }
}

impl Default for SwmmDefaults {
    fn default() -> Self {
        Self::for_units(true)
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct SwmmModel {
    pub title: Vec<String>,
    pub options: SwmmOptions,
    pub rain_gages: Vec<RainGage>,
    pub subcatchments: Vec<Subcatchment>,
    pub junctions: Vec<Manhole>,
    pub outfalls: Vec<Outfall>,
    pub storages: Vec<StorageUnit>,
    pub dividers: Vec<Divider>,
    pub conduits: Vec<Conduit>,
    pub pumps: Vec<SwmmPump>,
    pub orifices: Vec<Orifice>,
    pub weirs: Vec<Weir>,
    pub outlets: Vec<OutletLink>,
    pub curves: Vec<SwmmCurve>,
    pub time_series: Vec<TimeSeries>,
    pub lift_stations: Vec<LiftStationRecord>,
    /// Shared, because a mesh can be large and each undo step holds a model.
    pub surface_mesh: Arc<SurfaceMesh>,
    /// `[REPORT]` lines, verbatim. The solver always receives a full report request.
    pub report: Vec<String>,
    /// Map extent and units (`[MAP]`).
    pub map_extent: Option<BBox>,
    pub map_units: Option<String>,
    /// Sections this version does not model, written back verbatim (header without brackets).
    pub extra_sections: Vec<(String, Vec<String>)>,

    /// Design basis, unit rates and coordinate system.
    pub settings: ProjectSettings,
    pub elevation_metadata: ElevationProjectMetadata,
    pub elevation_provenance: BTreeMap<String, ElevationProvenance>,
    pub defaults: SwmmDefaults,
}

/// Sections whose lines start with a node name / link name / subcatchment name.
const NODE_KEYED: [&str; 4] = ["INFLOWS", "DWF", "RDII", "TREATMENT"];
const SUBCATCH_KEYED: [&str; 7] = ["LID_USAGE", "GROUNDWATER", "GWF", "COVERAGES", "LOADINGS", "POLYGONS", "SUBAREAS"];

/// Slope as drop / horizontal run, computed like SWMM from the sloped length.
pub fn slope_of(drop: f64, length: f64) -> Option<f64> {
    if length <= 0.0 {
        None
    } else if drop.abs() >= length {
        Some(drop / length)
    } else {
        Some(drop / (length * length - drop * drop).sqrt())
    }
}

impl SwmmModel {
    /// SWMM imposes no fixed limit; long names only break its fixed-width report columns.
    pub const MAX_ID: usize = 63;

    pub fn new_project(units: SwmmFlowUnit) -> Self {
        let mut m = Self { defaults: SwmmDefaults::for_units(units.is_si()), ..Self::default() };
        m.options.flow_units = units;
        m
    }

    pub fn is_si(&self) -> bool {
        self.options.flow_units.is_si()
    }

    pub fn node_count(&self) -> usize {
        self.junctions.len() + self.outfalls.len() + self.storages.len() + self.dividers.len()
    }

    pub fn link_count(&self) -> usize {
        self.conduits.len() + self.pumps.len() + self.orifices.len() + self.weirs.len() + self.outlets.len()
    }

    pub fn is_empty(&self) -> bool {
        self.node_count() == 0 && self.link_count() == 0 && self.subcatchments.is_empty()
    }

    pub fn nodes(&self) -> impl Iterator<Item = SwmmNodeView<'_>> {
        let j = self.junctions.iter().map(|n| SwmmNodeView {
            kind: SwmmElementKind::Junction, id: &n.id, pos: Point2::new(n.x, n.y), invert: n.invert,
            max_depth: Some(n.max_depth), ground: n.ground,
        });
        let o = self.outfalls.iter().map(|n| SwmmNodeView {
            kind: SwmmElementKind::Outfall, id: &n.id, pos: Point2::new(n.x, n.y), invert: n.invert,
            max_depth: None, ground: n.ground,
        });
        let s = self.storages.iter().map(|n| SwmmNodeView {
            kind: SwmmElementKind::Storage, id: &n.id, pos: Point2::new(n.x, n.y), invert: n.invert,
            max_depth: Some(n.max_depth), ground: n.ground,
        });
        let d = self.dividers.iter().map(|n| SwmmNodeView {
            kind: SwmmElementKind::Divider, id: &n.id, pos: Point2::new(n.x, n.y), invert: n.invert,
            max_depth: Some(n.max_depth), ground: n.ground,
        });
        j.chain(o).chain(s).chain(d)
    }

    pub fn links(&self) -> impl Iterator<Item = SwmmLinkView<'_>> {
        macro_rules! view {
            ($list:expr, $kind:ident) => {
                $list.iter().map(|l| SwmmLinkView {
                    kind: SwmmElementKind::$kind, id: &l.id, from: &l.from, to: &l.to, vertices: &l.vertices,
                })
            };
        }
        view!(self.conduits, Conduit)
            .chain(view!(self.pumps, Pump))
            .chain(view!(self.orifices, Orifice))
            .chain(view!(self.weirs, Weir))
            .chain(view!(self.outlets, Outlet))
    }

    /// Node positions by ID. Build once and reuse: single lookups below are linear scans.
    pub fn node_positions(&self) -> HashMap<&str, Point2> {
        self.nodes().map(|n| (n.id, n.pos)).collect()
    }

    pub fn node(&self, id: &str) -> Option<SwmmNodeView<'_>> {
        self.nodes().find(|n| n.id == id)
    }

    pub fn link(&self, id: &str) -> Option<SwmmLinkView<'_>> {
        self.links().find(|l| l.id == id)
    }

    pub fn junction(&self, id: &str) -> Option<&Manhole> {
        self.junctions.iter().find(|n| n.id == id)
    }

    pub fn junction_mut(&mut self, id: &str) -> Option<&mut Manhole> {
        self.junctions.iter_mut().find(|n| n.id == id)
    }

    pub fn outfall(&self, id: &str) -> Option<&Outfall> {
        self.outfalls.iter().find(|n| n.id == id)
    }

    pub fn outfall_mut(&mut self, id: &str) -> Option<&mut Outfall> {
        self.outfalls.iter_mut().find(|n| n.id == id)
    }

    pub fn storage(&self, id: &str) -> Option<&StorageUnit> {
        self.storages.iter().find(|n| n.id == id)
    }

    pub fn storage_mut(&mut self, id: &str) -> Option<&mut StorageUnit> {
        self.storages.iter_mut().find(|n| n.id == id)
    }

    pub fn conduit(&self, id: &str) -> Option<&Conduit> {
        self.conduits.iter().find(|l| l.id == id)
    }

    pub fn conduit_mut(&mut self, id: &str) -> Option<&mut Conduit> {
        self.conduits.iter_mut().find(|l| l.id == id)
    }

    pub fn subcatchment(&self, id: &str) -> Option<&Subcatchment> {
        self.subcatchments.iter().find(|s| s.id == id)
    }

    pub fn subcatchment_mut(&mut self, id: &str) -> Option<&mut Subcatchment> {
        self.subcatchments.iter_mut().find(|s| s.id == id)
    }

    pub fn curve(&self, id: &str) -> Option<&SwmmCurve> {
        self.curves.iter().find(|c| c.id == id)
    }

    /// Ground record of any node, for editing.
    pub fn ground_mut(&mut self, id: &str) -> Option<&mut Ground> {
        if let Some(i) = self.junctions.iter().position(|n| n.id == id) {
            return Some(&mut self.junctions[i].ground);
        }
        if let Some(i) = self.outfalls.iter().position(|n| n.id == id) {
            return Some(&mut self.outfalls[i].ground);
        }
        if let Some(i) = self.storages.iter().position(|n| n.id == id) {
            return Some(&mut self.storages[i].ground);
        }
        self.dividers.iter_mut().find(|n| n.id == id).map(|n| &mut n.ground)
    }

    pub fn contains(&self, r: &SwmmElementRef) -> bool {
        match r.kind {
            SwmmElementKind::Subcatchment => self.subcatchment(&r.id).is_some(),
            SwmmElementKind::RainGage => self.rain_gages.iter().any(|g| g.id == r.id),
            k if k.is_node() => self.node(&r.id).is_some_and(|n| n.kind == k),
            k => self.link(&r.id).is_some_and(|l| l.kind == k),
        }
    }

    /// Absolute pipe invert elevations at the upstream and downstream end of a conduit,
    /// honouring the project's `LINK_OFFSETS` convention. `None` when an end node is missing.
    pub fn conduit_inverts(&self, c: &Conduit) -> Option<(f64, f64)> {
        let (a, b) = (self.node(&c.from)?.invert, self.node(&c.to)?.invert);
        Some((self.offset_elevation(a, c.in_offset), self.offset_elevation(b, c.out_offset)))
    }

    /// Absolute elevation of a link offset measured at a node with the given invert.
    pub fn offset_elevation(&self, node_invert: f64, offset: Option<f64>) -> f64 {
        match (offset, self.options.link_offsets) {
            (None, _) => node_invert,
            (Some(o), LinkOffsets::Depth) => node_invert + o,
            (Some(o), LinkOffsets::Elevation) => o,
        }
    }

    /// Inverse of [`Self::offset_elevation`].
    pub fn offset_for_elevation(&self, node_invert: f64, elevation: f64) -> Option<f64> {
        match self.options.link_offsets {
            LinkOffsets::Depth if (elevation - node_invert).abs() < 1e-9 => None,
            LinkOffsets::Depth => Some(elevation - node_invert),
            LinkOffsets::Elevation => Some(elevation),
        }
    }

    /// Slope from the upstream to the downstream end, see [`slope_of`].
    pub fn conduit_slope(&self, c: &Conduit) -> Option<f64> {
        let (up, down) = self.conduit_inverts(c)?;
        slope_of(up - down, c.length)
    }

    pub fn polyline(&self, link_id: &str) -> Vec<Point2> {
        let Some(l) = self.link(link_id) else { return Vec::new() };
        match (self.node(l.from), self.node(l.to)) {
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

    /// Bounds of everything drawn; `None` for an empty map.
    pub fn bounds(&self) -> Option<BBox> {
        BBox::from_points(
            self.nodes()
                .map(|n| n.pos)
                .chain(self.links().flat_map(|l| l.vertices.iter().copied()))
                .chain(self.subcatchments.iter().flat_map(|s| s.polygon.iter().copied()))
                .chain(self.rain_gages.iter().filter_map(|g| g.position))
                .chain(self.surface_mesh.vertices.iter().map(|v| Point2::new(v.x, v.y))),
        )
        .map(BBox::non_degenerate)
    }

    pub fn nearest_node(&self, to: Point2) -> Option<&str> {
        self.nodes()
            .min_by(|a, b| a.pos.distance(to).total_cmp(&b.pos.distance(to)))
            .map(|n| n.id)
    }

    pub fn next_id(&self, kind: SwmmElementKind) -> String {
        let prefix = self.defaults.prefixes.get(&kind).map_or(kind.prefix(), String::as_str);
        // SWMM compares names case-insensitively.
        let used: HashSet<String> = match kind {
            k if k.is_node() => self.nodes().map(|n| n.id.to_ascii_uppercase()).collect(),
            k if k.is_link() => self.links().map(|l| l.id.to_ascii_uppercase()).collect(),
            SwmmElementKind::Subcatchment => self.subcatchments.iter().map(|s| s.id.to_ascii_uppercase()).collect(),
            _ => self.rain_gages.iter().map(|g| g.id.to_ascii_uppercase()).collect(),
        };
        let step = u64::from(self.defaults.id_increment.max(1));
        (0u64..)
            .map(|i| format!("{prefix}{}", 1 + i * step))
            .find(|id| !used.contains(&id.to_ascii_uppercase()))
            .expect("unbounded candidate list")
    }

    pub fn set_node_position(&mut self, id: &str, to: Point2) -> bool {
        macro_rules! try_list {
            ($($list:ident),+) => { $(
                if let Some(n) = self.$list.iter_mut().find(|n| n.id == id) {
                    (n.x, n.y) = (to.x, to.y);
                    return true;
                }
            )+ };
        }
        try_list!(junctions, outfalls, storages, dividers);
        false
    }

    /// Deletes elements and everything that would dangle. Subcatchments that drained to a deleted
    /// node keep existing with an empty outlet: Network Review reports them, instead of runoff
    /// being silently rerouted to whichever node happens to be nearest.
    pub fn delete(&mut self, targets: &[SwmmElementRef]) -> Vec<SwmmElementRef> {
        let pick = |f: fn(SwmmElementKind) -> bool| -> HashSet<String> {
            targets.iter().filter(|t| f(t.kind)).map(|t| t.id.clone()).collect()
        };
        let nodes = pick(SwmmElementKind::is_node);
        let picked_links = pick(SwmmElementKind::is_link);
        let subs = pick(|k| k == SwmmElementKind::Subcatchment);
        let gages = pick(|k| k == SwmmElementKind::RainGage);

        let mut removed: Vec<SwmmElementRef> = Vec::new();
        removed.extend(self.nodes().filter(|n| nodes.contains(n.id)).map(|n| SwmmElementRef::new(n.kind, n.id)));
        let links: HashSet<String> = self
            .links()
            .filter(|l| picked_links.contains(l.id) || nodes.contains(l.from) || nodes.contains(l.to))
            .map(|l| {
                removed.push(SwmmElementRef::new(l.kind, l.id));
                l.id.to_owned()
            })
            .collect();
        removed.extend(targets.iter().filter(|t| !t.kind.is_node() && !t.kind.is_link() && self.contains(t)).cloned());

        self.junctions.retain(|n| !nodes.contains(&n.id));
        self.outfalls.retain(|n| !nodes.contains(&n.id));
        self.storages.retain(|n| !nodes.contains(&n.id));
        self.dividers.retain(|n| !nodes.contains(&n.id));
        self.conduits.retain(|l| !links.contains(&l.id));
        self.pumps.retain(|l| !links.contains(&l.id));
        self.orifices.retain(|l| !links.contains(&l.id));
        self.weirs.retain(|l| !links.contains(&l.id));
        self.outlets.retain(|l| !links.contains(&l.id));
        self.subcatchments.retain(|s| !subs.contains(&s.id));
        self.rain_gages.retain(|g| !gages.contains(&g.id));
        for s in &mut self.subcatchments {
            if nodes.contains(&s.outlet) || subs.contains(&s.outlet) {
                s.outlet.clear();
            }
            if gages.contains(&s.rain_gage) {
                s.rain_gage.clear();
            }
        }
        for o in self.outfalls.iter_mut().filter(|o| subs.contains(&o.route_to)) {
            o.route_to.clear();
        }
        self.elevation_provenance.retain(|id, _| !nodes.contains(id));
        if self.surface_mesh.couplings.iter().any(|c| nodes.contains(&c.node)) {
            Arc::make_mut(&mut self.surface_mesh).couplings.retain(|c| !nodes.contains(&c.node));
        }
        self.lift_stations.retain(|l| !l.references_any(&nodes, &links));

        // The text of these sections may spell a name in another case.
        let upper = |ids: &HashSet<String>| ids.iter().map(|id| id.to_ascii_uppercase()).collect::<HashSet<_>>();
        let (nodes, links, subs, gages) = (upper(&nodes), upper(&links), upper(&subs), upper(&gages));
        for (name, lines) in &mut self.extra_sections {
            let name = name.to_ascii_uppercase();
            let keys = if NODE_KEYED.contains(&name.as_str()) {
                &nodes
            } else if SUBCATCH_KEYED.contains(&name.as_str()) {
                &subs
            } else if name == "INLET_USAGE" {
                &links
            } else if name == "TAGS" {
                lines.retain(|l| {
                    let mut t = l.split_whitespace();
                    let mut word = || t.next().unwrap_or("").to_ascii_uppercase();
                    let (kind, id) = (word(), word());
                    !match kind.as_str() {
                        "NODE" => nodes.contains(&id),
                        "LINK" => links.contains(&id),
                        "SUBCATCH" => subs.contains(&id),
                        "GAGE" => gages.contains(&id),
                        _ => false,
                    }
                });
                continue;
            } else if name == "CONTROLS" {
                remove_control_rules(lines, &nodes, &links);
                continue;
            } else {
                continue;
            };
            lines.retain(|l| l.split_whitespace().next().is_none_or(|id| !keys.contains(&id.to_ascii_uppercase())));
        }
        removed
    }

    pub fn rename(&mut self, target: &SwmmElementRef, new: &str) -> Result<(), RenameError> {
        let new = validate_id(new, Self::MAX_ID)?.to_owned();
        let old = target.id.clone();
        if new == old {
            return Ok(());
        }
        if !self.contains(target) {
            return Err(RenameError::NotFound(old));
        }
        let taken = |id: &str| id.eq_ignore_ascii_case(&new) && id != old;
        let duplicate = match target.kind {
            k if k.is_node() => self.nodes().any(|n| taken(n.id)),
            k if k.is_link() => self.links().any(|l| taken(l.id)),
            SwmmElementKind::Subcatchment => self.subcatchments.iter().any(|s| taken(&s.id)),
            _ => self.rain_gages.iter().any(|g| taken(&g.id)),
        };
        if duplicate {
            return Err(RenameError::Duplicate(new));
        }
        let swap = |s: &mut String| {
            if *s == old {
                s.clone_from(&new);
            }
        };
        let (words, sections): (&[&str], &[&str]) = match target.kind {
            k if k.is_node() => {
                self.junctions.iter_mut().for_each(|n| swap(&mut n.id));
                self.outfalls.iter_mut().for_each(|n| swap(&mut n.id));
                self.storages.iter_mut().for_each(|n| swap(&mut n.id));
                self.dividers.iter_mut().for_each(|n| swap(&mut n.id));
                macro_rules! ends { ($($list:ident),+) => { $(self.$list.iter_mut().for_each(|l| {
                    swap(&mut l.from);
                    swap(&mut l.to);
                });)+ }; }
                ends!(conduits, pumps, orifices, weirs, outlets);
                self.subcatchments.iter_mut().for_each(|s| swap(&mut s.outlet));
                if self.surface_mesh.couplings.iter().any(|c| c.node == old) {
                    Arc::make_mut(&mut self.surface_mesh).couplings.iter_mut().for_each(|c| swap(&mut c.node));
                }
                if let Some(p) = self.elevation_provenance.remove(&old) {
                    self.elevation_provenance.insert(new.clone(), p);
                }
                self.lift_stations.iter_mut().for_each(|l| l.rename_node(&old, &new));
                (&["NODE"], &NODE_KEYED)
            }
            k if k.is_link() => {
                macro_rules! ids { ($($list:ident),+) => { $(self.$list.iter_mut().for_each(|l| swap(&mut l.id));)+ }; }
                ids!(conduits, pumps, orifices, weirs, outlets);
                self.dividers.iter_mut().for_each(|d| swap(&mut d.diverted_link));
                self.lift_stations.iter_mut().for_each(|l| l.rename_link(&old, &new));
                (&["LINK", "CONDUIT", "PUMP", "ORIFICE", "WEIR", "OUTLET"], &["INLET_USAGE"])
            }
            SwmmElementKind::Subcatchment => {
                self.subcatchments.iter_mut().for_each(|s| {
                    swap(&mut s.id);
                    swap(&mut s.outlet);
                });
                self.outfalls.iter_mut().for_each(|o| swap(&mut o.route_to));
                (&["SUBCATCH"], &SUBCATCH_KEYED)
            }
            _ => {
                self.rain_gages.iter_mut().for_each(|g| swap(&mut g.id));
                self.subcatchments.iter_mut().for_each(|s| swap(&mut s.rain_gage));
                (&["GAGE"], &[])
            }
        };
        for (name, lines) in &mut self.extra_sections {
            let name = name.to_ascii_uppercase();
            if sections.contains(&name.as_str()) {
                lines.iter_mut().for_each(|l| replace_token(l, |i, _, t| i == 0 && t.eq_ignore_ascii_case(&old), &new));
            } else if name == "TAGS" || name == "CONTROLS" {
                let hit = |_: usize, prev: Option<&str>, t: &str| {
                    t.eq_ignore_ascii_case(&old) && prev.is_some_and(|p| words.iter().any(|w| p.eq_ignore_ascii_case(w)))
                };
                lines.iter_mut().for_each(|l| replace_token(l, hit, &new));
            }
        }
        Ok(())
    }

    pub fn reverse_link(&mut self, id: &str) -> bool {
        if let Some(c) = self.conduits.iter_mut().find(|l| l.id == id) {
            std::mem::swap(&mut c.from, &mut c.to);
            std::mem::swap(&mut c.in_offset, &mut c.out_offset);
            std::mem::swap(&mut c.losses.entry, &mut c.losses.exit);
            c.vertices.reverse();
            return true;
        }
        macro_rules! try_list {
            ($($list:ident),+) => { $(
                if let Some(l) = self.$list.iter_mut().find(|l| l.id == id) {
                    std::mem::swap(&mut l.from, &mut l.to);
                    l.vertices.reverse();
                    return true;
                }
            )+ };
        }
        try_list!(pumps, orifices, weirs, outlets);
        false
    }

    /// Guarantees a usable rain gage for a new storm-water model and returns its ID. The storm is
    /// a generic 2-hour, front-loaded example event, named so that nobody mistakes it for a
    /// local design storm.
    pub fn ensure_rain_gage(&mut self) -> String {
        if let Some(g) = self.rain_gages.first() {
            return g.id.clone();
        }
        const SERIES: &str = "EXAMPLE-STORM";
        if !self.time_series.iter().any(|t| t.id == SERIES) {
            let k = if self.is_si() { 1.0 } else { 1.0 / 25.4 };
            let storm = [
                ("0:00", 5.0), ("0:15", 18.0), ("0:30", 42.0), ("0:45", 65.0),
                ("1:00", 35.0), ("1:15", 15.0), ("1:30", 6.0), ("1:45", 2.0), ("2:00", 0.0),
            ];
            self.time_series.push(TimeSeries {
                id: SERIES.into(),
                entries: storm.iter().map(|&(t, v)| TimeSeriesEntry::new(t, v * k)).collect(),
                file: None,
            });
        }
        let id = self.next_id(SwmmElementKind::RainGage);
        self.rain_gages.push(RainGage {
            id: id.clone(),
            format: "INTENSITY".into(),
            interval: "0:15".into(),
            snow_catch: 1.0,
            source: RainSource::TimeSeries(SERIES.into()),
            position: None,
        });
        id
    }

    /// Small three-manhole sanitary sewer used as a starting example.
    pub fn sample_gravity_sewer() -> Self {
        let mut m = Self::new_project(SwmmFlowUnit::Lps);
        m.title = vec!["Sample sanitary sewer network".into()];
        for (id, x, invert, q) in [("MH-1", 0.0, 105.0, 12.0), ("MH-2", 120.0, 103.5, 8.0), ("MH-3", 240.0, 102.0, 5.0)] {
            m.junctions.push(Manhole {
                id: id.into(), x, y: 200.0, invert, max_depth: 3.0,
                inflow: DirectInflow { baseline: q, ..DirectInflow::default() },
                ..Manhole::default()
            });
        }
        m.outfalls.push(Outfall { id: "OF-1".into(), x: 360.0, y: 200.0, invert: 100.5, ..Outfall::default() });
        for (id, from, to, d) in [("C-1", "MH-1", "MH-2", 0.4), ("C-2", "MH-2", "MH-3", 0.4), ("C-3", "MH-3", "OF-1", 0.5)] {
            m.conduits.push(Conduit {
                id: id.into(), from: from.into(), to: to.into(), length: 120.0,
                section: XSection::circular(d), ..Conduit::default()
            });
        }
        m
    }
}

/// Replaces whitespace-separated tokens accepted by `hit(index, previous, token)`, keeping the
/// original spacing. Text after `;` is a comment and is left alone.
fn replace_token(line: &mut String, hit: impl Fn(usize, Option<&str>, &str) -> bool, new: &str) {
    let code_len = line.find(';').unwrap_or(line.len());
    let code = &line[..code_len];
    let base = code.as_ptr() as usize;
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut prev: Option<&str> = None;
    for (i, t) in code.split_whitespace().enumerate() {
        if hit(i, prev, t) {
            let at = t.as_ptr() as usize - base;
            spans.push((at, at + t.len()));
        }
        prev = Some(t);
    }
    for (a, b) in spans.into_iter().rev() {
        line.replace_range(a..b, new);
    }
}

/// Drops whole `RULE` blocks that mention a deleted node or link.
/// `nodes` and `links` in upper case.
fn remove_control_rules(lines: &mut Vec<String>, nodes: &HashSet<String>, links: &HashSet<String>) {
    const LINKS: [&str; 6] = ["LINK", "CONDUIT", "PUMP", "ORIFICE", "WEIR", "OUTLET"];
    let mentions = |l: &str| {
        let toks: Vec<&str> = l.split(';').next().unwrap_or("").split_whitespace().collect();
        toks.windows(2).any(|w| {
            let (k, id) = (w[0].to_ascii_uppercase(), w[1].to_ascii_uppercase());
            (k == "NODE" && nodes.contains(&id)) || (LINKS.contains(&k.as_str()) && links.contains(&id))
        })
    };
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    let mut block: Vec<String> = Vec::new();
    let mut flush = |block: &mut Vec<String>| {
        if block.iter().any(|l| mentions(l)) { block.clear() } else { out.append(block) }
    };
    for l in lines.drain(..) {
        if l.split_whitespace().next().is_some_and(|t| t.eq_ignore_ascii_case("RULE")) {
            flush(&mut block);
        }
        block.push(l);
    }
    flush(&mut block);
    *lines = out;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_follow_the_project_convention() {
        let mut m = SwmmModel::sample_gravity_sewer();
        m.conduits[0].out_offset = Some(0.5);
        assert_eq!(m.conduit_inverts(&m.conduits[0]), Some((105.0, 104.0)));
        m.options.link_offsets = LinkOffsets::Elevation;
        m.conduits[0].out_offset = Some(103.8);
        assert_eq!(m.conduit_inverts(&m.conduits[0]), Some((105.0, 103.8)));
        assert_eq!(m.offset_for_elevation(103.5, 103.8), Some(103.8));
    }

    #[test]
    fn delete_and_rename_keep_references_consistent() {
        let mut m = SwmmModel::sample_gravity_sewer();
        let mut s = Subcatchment::new("S1", true, InfiltrationMethod::Horton);
        s.outlet = "MH-2".into();
        m.subcatchments.push(s);
        m.extra_sections = vec![
            ("DWF".into(), vec!["MH-2 FLOW 1.5".into(), "MH-3 FLOW 2".into()]),
            ("CONTROLS".into(), vec![
                "RULE A".into(), "IF NODE MH-2 DEPTH > 1".into(), "THEN CONDUIT C-3 STATUS = OPEN".into(),
                "RULE B".into(), "IF NODE MH-3 DEPTH > 1".into(), "THEN CONDUIT C-3 STATUS = OPEN".into(),
            ]),
        ];
        m.rename(&SwmmElementRef::new(SwmmElementKind::Junction, "MH-2"), "X2").unwrap();
        assert_eq!(m.subcatchments[0].outlet, "X2");
        assert_eq!(m.extra_sections[0].1[0], "X2 FLOW 1.5");
        assert_eq!(m.extra_sections[1].1[1], "IF NODE X2 DEPTH > 1");
        assert_eq!((m.conduits[0].to.as_str(), m.conduits[1].from.as_str()), ("X2", "X2"));
        assert!(matches!(
            m.rename(&SwmmElementRef::new(SwmmElementKind::Junction, "X2"), "mh-1"),
            Err(RenameError::Duplicate(_))
        ));

        let removed = m.delete(&[SwmmElementRef::new(SwmmElementKind::Junction, "X2")]);
        assert_eq!(removed.len(), 3);
        assert_eq!(m.subcatchments[0].outlet, "");
        assert_eq!(m.extra_sections[0].1, ["MH-3 FLOW 2"]);
        assert_eq!(m.extra_sections[1].1.len(), 3);
    }

    #[test]
    fn slope_uses_the_horizontal_run() {
        let m = SwmmModel::sample_gravity_sewer();
        let s = m.conduit_slope(&m.conduits[0]).unwrap();
        assert!((s - 1.5 / (120.0f64.powi(2) - 1.5f64.powi(2)).sqrt()).abs() < 1e-15);
    }
}
