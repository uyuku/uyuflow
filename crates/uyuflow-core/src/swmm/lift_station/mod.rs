//! Lift station design: specification, hydraulics, audit and the matching SWMM objects.
//!
//! The specification is metric (m, L/s, mm for the Darcy-Weisbach roughness) whatever the units of
//! the project; the model is converted at the boundary. A missing input stays missing: nothing here
//! fills in a pump, a level or a limit that the engineer or the design settings did not give.

mod audit;
mod build;
mod decision;
mod hydraulics;

use std::collections::HashSet;

use serde::{Deserialize, Deserializer, Serialize, de::DeserializeOwned};

use super::model::{ForceMainEquation, SwmmCurveType};
use crate::analysis::standards::{Criterion, DesignSettings, Resolved, Source};
use crate::geometry::Point2;
use crate::string_enum;

pub use audit::{Finding, InputRow, MissingInput, Severity, audit, input_table, missing_inputs, review};
pub use build::{Applied, BuildError, PumpRun, Verification, apply, remove, verify};
pub use decision::{
    Alternative, AlternativeKind, CostComparison, DeepReach, PipeOption, Site, Suggestion, alternatives, compare_costs,
    suggest,
};
pub use hydraulics::{
    Charts, Cycle, DutyPoint, ForceMain, Hydraulics, NoDuty, Npsh, Power, Stage, Surge, charts, duty_point, evaluate,
    required_active_volume,
};

pub const COMMENT_PREFIX: &str = ";;@UYU_LIFT_STATIONS ";

/// Falls back to the default for a value this version cannot interpret, so that one unknown word
/// does not make every station of the file unreadable.
fn lenient<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(d: D) -> Result<T, D::Error> {
    Ok(serde_json::from_value(serde_json::Value::deserialize(d)?).unwrap_or_default())
}

string_enum! {
    /// Levels between which the static lift is measured.
    #[derive(Default)]
    pub enum LiftReference {
        /// Water level in the wet well to the discharge level.
        #[default]
        Invert = "invert",
        /// Ground to ground: an approximation while inverts are unknown.
        DesignGround = "designGround",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PumpPoint {
    #[serde(rename = "flowLPS")]
    pub flow_lps: f64,
    #[serde(rename = "headMeters")]
    pub head_m: f64,
}

/// Head-flow curve of one pump.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PumpCurve {
    /// `PUMP3`, or `PUMP5` for the same curve with affinity laws.
    #[serde(rename = "curveType", deserialize_with = "curve_kind")]
    pub kind: SwmmCurveType,
    pub points: Vec<PumpPoint>,
    /// Flow range the manufacturer allows, L/s.
    #[serde(rename = "minAllowedFlowLPS", skip_serializing_if = "Option::is_none")]
    pub min_flow_lps: Option<f64>,
    #[serde(rename = "maxAllowedFlowLPS", skip_serializing_if = "Option::is_none")]
    pub max_flow_lps: Option<f64>,
    /// Computed from a duty point instead of taken from a data sheet.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub assumed: bool,
}

/// An unreadable type becomes `PUMP1`, which the input check rejects, not a usable guess.
fn curve_kind<'de, D: Deserializer<'de>>(d: D) -> Result<SwmmCurveType, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_str().and_then(SwmmCurveType::parse).unwrap_or(SwmmCurveType::Pump1))
}

impl Default for PumpCurve {
    fn default() -> Self {
        Self { kind: SwmmCurveType::Pump3, points: Vec::new(), min_flow_lps: None, max_flow_lps: None, assumed: false }
    }
}

impl PumpCurve {
    pub fn new(points: &[(f64, f64)]) -> Self {
        let points = points.iter().map(|&(flow_lps, head_m)| PumpPoint { flow_lps, head_m }).collect();
        Self { points, ..Self::default() }
    }

    /// EPANET's one-point curve through a duty point: shutoff head 4/3 of the design head, zero head
    /// at twice the design flow. A stand-in until a pump is selected, and marked as such.
    pub fn from_duty_point(flow_lps: f64, head_m: f64) -> Self {
        let points: Vec<(f64, f64)> = (0..=10)
            .map(|i| f64::from(i) / 5.0)
            .map(|r| (flow_lps * r, head_m * (4.0 - r * r) / 3.0))
            .collect();
        Self { assumed: true, ..Self::new(&points) }
    }

    /// Reasons why the curve cannot be used; empty when it can. SWMM needs strictly rising heads,
    /// and a unique duty point needs a head that falls as the flow rises.
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        if !matches!(self.kind, SwmmCurveType::Pump3 | SwmmCurveType::Pump5) {
            out.push("Use a head-flow curve (PUMP3 or PUMP5); other pump types do not relate flow to head".to_owned());
        }
        if self.points.len() < 2 {
            out.push("Enter at least two points (flow in L/s, head in m) of the pump curve".to_owned());
        }
        if self.points.iter().any(|p| !(p.flow_lps >= 0.0 && p.head_m >= 0.0 && p.flow_lps.is_finite() && p.head_m.is_finite())) {
            out.push("Pump curve flows and heads must be zero or positive numbers".to_owned());
            return out;
        }
        let s = self.sorted();
        if s.windows(2).any(|w| w[1].flow_lps - w[0].flow_lps < 1e-6) {
            out.push("The pump curve has two points with the same flow".to_owned());
        } else if s.windows(2).any(|w| w[0].head_m - w[1].head_m < 1e-4) {
            out.push(
                "The head must fall as the flow rises; leave out the flat or rising part of the pump curve near zero flow".to_owned(),
            );
        }
        if let (Some(lo), Some(hi)) = (self.min_flow_lps, self.max_flow_lps)
            && lo >= hi
        {
            out.push("The lower limit of the allowed pump flow must be below the upper limit".to_owned());
        }
        out
    }

    /// Points in order of rising flow.
    pub(crate) fn sorted(&self) -> Vec<PumpPoint> {
        let mut s = self.points.clone();
        s.sort_by(|a, b| a.flow_lps.total_cmp(&b.flow_lps));
        s
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct EfficiencyPoint {
    #[serde(rename = "flowLPS")]
    pub flow_lps: f64,
    pub percent: f64,
}

/// Data for the suction check of dry-installed pumps.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NpshInput {
    /// NPSH required by the pump at its duty flow, m.
    pub required_m: f64,
    /// Pump inlet centre line above the wet well bottom, m.
    pub inlet_height_m: f64,
    pub suction_loss_m: f64,
    /// Site altitude above sea level, m.
    pub altitude_m: f64,
    pub water_temp_c: f64,
}

/// Data for the surge screening.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SurgeInput {
    /// Pressure wave speed of the installed pipe, m/s.
    pub wave_speed_ms: f64,
    /// Time in which the flow stops after a power failure, s. `None` = at once.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop_time_s: Option<f64>,
    /// Allowable pressure of the pipe, m of water.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pressure_rating_m: Option<f64>,
}

/// Everything the engineer decides about a station. `None` = not entered yet.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LiftStationSpec {
    #[serde(rename = "stationID")]
    pub station_id: String,
    #[serde(rename = "wetWellNodeID")]
    pub wet_well_node: String,
    #[serde(rename = "dischargeNodeID", skip_serializing_if = "Option::is_none")]
    pub discharge_node: Option<String>,

    /// Design peak flow; otherwise average flow times peaking factor.
    #[serde(rename = "designFlowLPS", skip_serializing_if = "Option::is_none")]
    pub design_flow_lps: Option<f64>,
    #[serde(rename = "averageFlowLPS", skip_serializing_if = "Option::is_none")]
    pub average_flow_lps: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub peaking_factor: Option<f64>,

    #[serde(rename = "forceMainLengthMeters", skip_serializing_if = "Option::is_none")]
    pub length_m: Option<f64>,
    /// Internal diameter.
    #[serde(rename = "forceMainDiameterMeters", skip_serializing_if = "Option::is_none")]
    pub diameter_m: Option<f64>,
    #[serde(rename = "forceMainMaterial", skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    /// Hazen-Williams C, or Darcy-Weisbach roughness in mm, following the project's equation.
    #[serde(rename = "forceMainRoughness", skip_serializing_if = "Option::is_none")]
    pub roughness: Option<f64>,
    /// Sum of the loss coefficients of valves, bends, fittings and outlet.
    #[serde(rename = "minorLossK", skip_serializing_if = "Option::is_none")]
    pub minor_k: Option<f64>,
    /// Bends of the force main between wet well and discharge, in map coordinates.
    #[serde(rename = "forceMainVertices", skip_serializing_if = "Vec::is_empty")]
    pub vertices: Vec<Point2>,

    /// Limits for this station only; they win over the project's design settings.
    #[serde(rename = "engineerMinVelocityMS", skip_serializing_if = "Option::is_none")]
    pub min_velocity: Option<f64>,
    #[serde(rename = "engineerMaxVelocityMS", skip_serializing_if = "Option::is_none")]
    pub max_velocity: Option<f64>,
    #[serde(rename = "engineerMinInstalledPumps", skip_serializing_if = "Option::is_none")]
    pub min_pumps: Option<u32>,
    #[serde(rename = "engineerStandbyPumpsRequired", skip_serializing_if = "Option::is_none")]
    pub standby_pumps: Option<u32>,

    /// Installed pumps, standby included.
    #[serde(rename = "numberOfPumps", skip_serializing_if = "Option::is_none")]
    pub installed_pumps: Option<u32>,
    #[serde(rename = "dutyPumpCount", skip_serializing_if = "Option::is_none")]
    pub duty_pumps: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pump_curve: Option<PumpCurve>,
    /// Pumps take turns as lead pump, which spreads the starts over all of them.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pumps_alternate: bool,
    #[serde(rename = "pumpEfficiency", skip_serializing_if = "Vec::is_empty")]
    pub efficiency: Vec<EfficiencyPoint>,
    #[serde(rename = "motorEfficiencyPercent", skip_serializing_if = "Option::is_none")]
    pub motor_efficiency_pct: Option<f64>,
    /// Reserve of the motor above the largest shaft power, per cent.
    #[serde(rename = "motorMarginPercent", skip_serializing_if = "Option::is_none")]
    pub motor_margin_pct: Option<f64>,
    #[serde(rename = "motorRatedKW", skip_serializing_if = "Option::is_none")]
    pub motor_rated_kw: Option<f64>,

    /// Bottom of the wet well, elevation in m. `None` = invert of the wet well node.
    #[serde(rename = "wetWellBottomMeters", skip_serializing_if = "Option::is_none")]
    pub bottom_level: Option<f64>,
    /// Volume between stop and start level.
    #[serde(rename = "wetWellActiveVolumeM3", skip_serializing_if = "Option::is_none")]
    pub active_volume_m3: Option<f64>,
    #[serde(rename = "wetWellPlanAreaM2", skip_serializing_if = "Option::is_none")]
    pub plan_area_m2: Option<f64>,
    /// Water depths above the wet well bottom.
    #[serde(rename = "startDepthMeters", skip_serializing_if = "Option::is_none")]
    pub start_depth_m: Option<f64>,
    #[serde(rename = "stopDepthMeters", skip_serializing_if = "Option::is_none")]
    pub stop_depth_m: Option<f64>,
    /// Rise between the start levels of successive duty pumps. `None` = all start together.
    #[serde(rename = "lagStartStepMeters", skip_serializing_if = "Option::is_none")]
    pub lag_step_m: Option<f64>,
    #[serde(rename = "minimumSubmergenceMeters", skip_serializing_if = "Option::is_none")]
    pub min_submergence_m: Option<f64>,
    /// Starts per hour the motor tolerates.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_starts_per_hour: Option<f64>,

    /// Water level or pipe invert at the discharge, elevation in m. `None` = invert of the node.
    #[serde(rename = "dischargeLevelMeters", skip_serializing_if = "Option::is_none")]
    pub discharge_level: Option<f64>,
    #[serde(rename = "staticLiftReference", deserialize_with = "lenient")]
    pub lift_reference: LiftReference,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub npsh: Option<NpshInput>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub surge: Option<SurgeInput>,
}

fn positive(v: Option<f64>) -> Option<f64> {
    v.filter(|v| v.is_finite() && *v > 0.0)
}

impl LiftStationSpec {
    /// Peak flow in L/s, entered or average times peaking factor.
    pub fn design_flow(&self) -> Option<f64> {
        positive(self.design_flow_lps)
            .or_else(|| Some(positive(self.average_flow_lps)? * positive(self.peaking_factor)?))
    }

    /// Stop depth and start depth of the lead pump, when both are usable.
    pub fn levels(&self) -> Option<(f64, f64)> {
        let (stop, start) = (positive(self.stop_depth_m)?, positive(self.start_depth_m)?);
        (start > stop).then_some((stop, start))
    }

    /// Plan area entered, or that of the entered active volume.
    pub fn plan_area(&self) -> Option<f64> {
        positive(self.plan_area_m2).or_else(|| {
            let (stop, start) = self.levels()?;
            Some(positive(self.active_volume_m3)? / (start - stop))
        })
    }

    /// Start depths of the duty pumps, lead pump first.
    pub fn start_depths(&self) -> Option<Vec<f64>> {
        let (_, start) = self.levels()?;
        let step = positive(self.lag_step_m).unwrap_or(0.0);
        Some((0..self.duty_pumps?.min(MAX_PUMPS)).map(|i| start + step * f64::from(i)).collect())
    }

    /// Limit in force: the station's own, else the project's, else missing.
    pub fn limit(&self, settings: &DesignSettings, c: Criterion) -> Resolved {
        let own = match c {
            Criterion::MinForceMainVelocity => positive(self.min_velocity),
            Criterion::MaxForceMainVelocity => positive(self.max_velocity),
            Criterion::MinPumps => self.min_pumps.map(f64::from),
            Criterion::StandbyPumps => self.standby_pumps.map(f64::from),
            _ => None,
        };
        match own {
            Some(v) => Resolved { value: Some(v), source: Source::Engineer("this station".into()) },
            None => settings.resolve(c),
        }
    }

    /// The force main, once all its inputs are entered.
    pub fn force_main(&self, equation: ForceMainEquation) -> Option<ForceMain> {
        Some(ForceMain {
            length_m: positive(self.length_m)?,
            diameter_m: positive(self.diameter_m)?,
            roughness: positive(self.roughness)?,
            minor_k: self.minor_k.filter(|k| k.is_finite() && *k >= 0.0)?,
            equation,
        })
    }

    /// Copies what does not depend on the site (material, loss coefficient, limits, pump, well and
    /// motor data) from another station of the project, where this one has no value yet.
    pub fn fill_from(&mut self, other: &Self) {
        macro_rules! fill { ($($f:ident),+) => { $( if self.$f.is_none() { self.$f.clone_from(&other.$f); } )+ } }
        // Levels and volumes belong together; mixing two stations' values would be meaningless.
        if self.plan_area_m2.is_none() && self.active_volume_m3.is_none() && self.start_depth_m.is_none() && self.stop_depth_m.is_none() {
            fill!(plan_area_m2, active_volume_m3, start_depth_m, stop_depth_m, lag_step_m);
        }
        fill!(
            peaking_factor, material, roughness, minor_k, min_velocity, max_velocity, min_pumps, standby_pumps, installed_pumps,
            duty_pumps, motor_efficiency_pct, motor_margin_pct, motor_rated_kw, min_submergence_m, max_starts_per_hour
        );
        if self.pump_curve.is_none() {
            self.pump_curve.clone_from(&other.pump_curve);
            self.efficiency.clone_from(&other.efficiency);
        }
    }
}

/// More than any real station; keeps a typing error from creating thousands of objects.
pub const MAX_PUMPS: u32 = 20;

/// Pipe material for the force main form. Typical textbook roughness of new pipe, offered for
/// selection only; the engineer confirms it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaterialOption {
    pub name: &'static str,
    pub hazen_williams: f64,
    pub roughness_mm: f64,
}

pub const MATERIALS: [MaterialOption; 4] = [
    MaterialOption { name: "HDPE PE100", hazen_williams: 140.0, roughness_mm: 0.01 },
    MaterialOption { name: "PVC-U", hazen_williams: 140.0, roughness_mm: 0.015 },
    MaterialOption { name: "Ductile iron, cement lined", hazen_williams: 130.0, roughness_mm: 0.12 },
    MaterialOption { name: "Steel, epoxy lined", hazen_williams: 130.0, roughness_mm: 0.05 },
];

/// A station of the model: its specification and the SWMM objects that represent it. Results are
/// not stored; [`audit()`] computes them from the current model.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LiftStationRecord {
    pub spec: LiftStationSpec,
    /// Design standard selected when the station was created, for information.
    pub standard_name: String,
    #[serde(rename = "storageNodeID")]
    pub storage_node: String,
    #[serde(rename = "manifoldNodeID")]
    pub manifold_node: String,
    /// Lead pump.
    #[serde(rename = "pumpLinkID")]
    pub pump_link: String,
    /// Further duty pumps, in starting order.
    #[serde(rename = "lagPumpLinkIDs", skip_serializing_if = "Vec::is_empty")]
    pub lag_pumps: Vec<String>,
    #[serde(rename = "forceMainConduitID")]
    pub force_main: String,
    #[serde(rename = "curveID")]
    pub curve: String,
    #[serde(rename = "createdTimestamp")]
    pub created: String,
}

impl LiftStationRecord {
    pub fn id(&self) -> &str {
        &self.spec.station_id
    }

    pub fn pumps(&self) -> impl Iterator<Item = &str> {
        std::iter::once(&self.pump_link).chain(&self.lag_pumps).map(String::as_str).filter(|p| !p.is_empty())
    }

    pub fn references_any(&self, nodes: &HashSet<String>, links: &HashSet<String>) -> bool {
        nodes.contains(&self.storage_node)
            || nodes.contains(&self.manifold_node)
            || links.contains(&self.force_main)
            || self.pumps().any(|p| links.contains(p))
    }

    pub fn rename_node(&mut self, old: &str, new: &str) {
        let spec = &mut self.spec;
        for id in [&mut self.storage_node, &mut self.manifold_node, &mut spec.wet_well_node].into_iter().chain(&mut spec.discharge_node) {
            if id == old {
                *id = new.to_owned();
            }
        }
    }

    pub fn rename_link(&mut self, old: &str, new: &str) {
        for id in [&mut self.pump_link, &mut self.force_main].into_iter().chain(&mut self.lag_pumps) {
            if id == old {
                *id = new.to_owned();
            }
        }
    }
}

#[cfg(test)]
mod tests;
