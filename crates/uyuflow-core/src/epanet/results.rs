//! Results of an EPANET simulation and the parameters that can be mapped, plotted or tabulated.

use std::collections::HashMap;

use super::model::{EpanetModel, QualityOptions};
use crate::series::{Series, format_clock};
use crate::string_enum;
use crate::units::{FlowUnit, PressureUnit};

string_enum! {
    pub enum NodeParameter {
        Elevation = "Elevation",
        BaseDemand = "Base demand",
        InitialQuality = "Initial quality",
        Demand = "Demand",
        Head = "Head",
        Pressure = "Pressure",
        Quality = "Quality",
        DemandDeficit = "Demand deficit",
        EmitterFlow = "Emitter flow",
        LeakageFlow = "Leakage",
    }
}

impl NodeParameter {
    pub const fn is_computed(self) -> bool {
        !matches!(self, Self::Elevation | Self::BaseDemand | Self::InitialQuality)
    }

    pub fn unit(self, model: &EpanetModel) -> &str {
        self.unit_for(model.hydraulics.flow_units, model.hydraulics.pressure_unit(), &model.quality)
    }

    pub fn unit_for(self, flow: FlowUnit, pressure: PressureUnit, quality: &QualityOptions) -> &str {
        match self {
            Self::Elevation | Self::Head => flow.length_label(),
            Self::BaseDemand | Self::Demand | Self::DemandDeficit | Self::EmitterFlow | Self::LeakageFlow => {
                flow.label()
            }
            Self::Pressure => pressure.label(),
            Self::InitialQuality | Self::Quality => quality.unit(),
        }
    }
}

string_enum! {
    pub enum LinkParameter {
        Length = "Length",
        Diameter = "Diameter",
        Roughness = "Roughness",
        BulkCoeff = "Bulk coeff.",
        WallCoeff = "Wall coeff.",
        Flow = "Flow",
        Velocity = "Velocity",
        UnitHeadloss = "Unit headloss",
        FrictionFactor = "Friction factor",
        ReactionRate = "Reaction rate",
        Quality = "Quality",
    }
}

impl LinkParameter {
    pub const fn is_computed(self) -> bool {
        matches!(
            self,
            Self::Flow | Self::Velocity | Self::UnitHeadloss | Self::FrictionFactor | Self::ReactionRate | Self::Quality
        )
    }

    pub fn unit(self, model: &EpanetModel) -> String {
        let flow = model.hydraulics.flow_units;
        match self {
            Self::Length => flow.length_label().into(),
            Self::Diameter => flow.diameter_label().into(),
            Self::Roughness | Self::FrictionFactor => String::new(),
            Self::BulkCoeff => "1/d".into(),
            Self::WallCoeff => format!("{}/d", flow.length_label()),
            Self::Flow => flow.label().into(),
            Self::Velocity => flow.velocity_label().into(),
            Self::UnitHeadloss => flow.unit_headloss_label().into(),
            Self::ReactionRate => match model.quality.unit() {
                "" => String::new(),
                u => format!("{u}/d"),
            },
            Self::Quality => model.quality.unit().into(),
        }
    }
}

/// Energy statistics of one pump, taken from EPANET's own accounting (which honours speed,
/// efficiency curves, price patterns and per-pump prices).
#[derive(Debug, Clone, PartialEq)]
pub struct PumpEnergySummary {
    pub pump: String,
    pub utilization_pct: f64,
    pub efficiency_pct: f64,
    /// kWh per m³ (SI) or per million gallons (US).
    pub kwh_per_volume: f64,
    pub average_kw: f64,
    pub peak_kw: f64,
    pub cost_per_day: f64,
}

/// Link state at a reporting time, from the toolkit's `EN_STATUS`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkState {
    Closed,
    Open,
    /// Control valve actively throttling.
    Active,
}

#[derive(Debug, Clone, Default)]
pub struct EpanetResults {
    pub node_ids: Vec<String>,
    pub link_ids: Vec<String>,
    pub(crate) node_index: HashMap<String, usize>,
    pub(crate) link_index: HashMap<String, usize>,
    /// Simulation time of each reporting period, in seconds.
    pub times: Vec<i64>,

    pub demand: Series,
    pub head: Series,
    pub pressure: Series,
    pub node_quality: Series,
    pub demand_deficit: Series,
    pub full_demand: Series,
    pub emitter_flow: Series,
    pub leakage_flow: Series,

    pub flow: Series,
    pub velocity: Series,
    pub unit_headloss: Series,
    pub friction_factor: Series,
    pub reaction_rate: Series,
    pub link_quality: Series,
    /// 0 closed, 1 open, 2 active.
    pub status: Series,
    pub setting: Series,

    pub energy: Vec<PumpEnergySummary>,
    /// Peak simultaneous power of all pumps times the demand charge.
    pub demand_charge: f64,
    pub report: String,
    pub warnings: Vec<String>,
}

/// Simulation that produced no usable results.
#[derive(Debug, Clone, thiserror::Error)]
#[error("{message}")]
pub struct SimulationError {
    /// Engine error code, 0 when the failure happened outside the engine.
    pub code: i32,
    pub message: String,
    /// Status report written before the failure; usually names the offending input line.
    pub report: String,
}

impl SimulationError {
    pub fn new(code: i32, message: impl Into<String>) -> Self {
        Self { code, message: message.into(), report: String::new() }
    }

    pub const CANCELLED: i32 = -1;

    pub fn is_cancelled(&self) -> bool {
        self.code == Self::CANCELLED
    }
}

impl EpanetResults {
    pub fn periods(&self) -> usize {
        self.times.len()
    }

    pub fn time_label(&self, period: usize) -> String {
        self.times.get(period).map_or_else(|| "–".into(), |&t| format_clock(t))
    }

    pub fn node_idx(&self, id: &str) -> Option<usize> {
        self.node_index.get(id).copied()
    }

    pub fn link_idx(&self, id: &str) -> Option<usize> {
        self.link_index.get(id).copied()
    }

    pub fn node_series(&self, p: NodeParameter) -> Option<&Series> {
        Some(match p {
            NodeParameter::Demand => &self.demand,
            NodeParameter::Head => &self.head,
            NodeParameter::Pressure => &self.pressure,
            NodeParameter::Quality => &self.node_quality,
            NodeParameter::DemandDeficit => &self.demand_deficit,
            NodeParameter::EmitterFlow => &self.emitter_flow,
            NodeParameter::LeakageFlow => &self.leakage_flow,
            NodeParameter::Elevation | NodeParameter::BaseDemand | NodeParameter::InitialQuality => return None,
        })
    }

    pub fn link_series(&self, p: LinkParameter) -> Option<&Series> {
        Some(match p {
            LinkParameter::Flow => &self.flow,
            LinkParameter::Velocity => &self.velocity,
            LinkParameter::UnitHeadloss => &self.unit_headloss,
            LinkParameter::FrictionFactor => &self.friction_factor,
            LinkParameter::ReactionRate => &self.reaction_rate,
            LinkParameter::Quality => &self.link_quality,
            _ => return None,
        })
    }

    /// Computed value of a node; `None` for input parameters and unknown IDs.
    pub fn node_value(&self, id: &str, p: NodeParameter, period: usize) -> Option<f64> {
        self.node_series(p)?.get(period, self.node_idx(id)?)
    }

    /// Computed value of a link; `None` for input parameters and unknown IDs.
    pub fn link_value(&self, id: &str, p: LinkParameter, period: usize) -> Option<f64> {
        self.link_series(p)?.get(period, self.link_idx(id)?)
    }

    pub fn link_state(&self, id: &str, period: usize) -> Option<LinkState> {
        Some(match self.status.get(period, self.link_idx(id)?)? {
            s if s < 0.5 => LinkState::Closed,
            s if s < 1.5 => LinkState::Open,
            _ => LinkState::Active,
        })
    }
}

impl EpanetModel {
    /// Input value of a node parameter; `None` when it is computed or does not apply.
    pub fn node_input(&self, id: &str, p: NodeParameter) -> Option<f64> {
        match p {
            NodeParameter::Elevation => self.node(id).map(|n| n.elevation),
            NodeParameter::BaseDemand => self.junction(id).map(|j| j.base_demand()),
            NodeParameter::InitialQuality => self
                .junction(id)
                .map(|n| n.initial_quality)
                .or_else(|| self.reservoir(id).map(|n| n.initial_quality))
                .or_else(|| self.tank(id).map(|n| n.initial_quality)),
            _ => None,
        }
    }

    /// Input value of a link parameter; `None` when it is computed or does not apply.
    pub fn link_input(&self, id: &str, p: LinkParameter) -> Option<f64> {
        match p {
            LinkParameter::Length => self.pipe(id).map(|l| l.length),
            LinkParameter::Diameter => {
                self.pipe(id).map(|l| l.diameter).or_else(|| self.valve(id).map(|v| v.diameter))
            }
            LinkParameter::Roughness => self.pipe(id).map(|l| l.roughness),
            LinkParameter::BulkCoeff => self.pipe(id).map(|l| l.bulk_coeff.unwrap_or(self.reactions.global_bulk)),
            LinkParameter::WallCoeff => self.pipe(id).map(|l| l.wall_coeff.unwrap_or(self.reactions.global_wall)),
            _ => None,
        }
    }
}
