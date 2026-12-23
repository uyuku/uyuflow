//! Results of a SWMM simulation and the parameters that can be mapped, plotted or tabulated.

use std::collections::HashMap;

use super::model::SwmmFlowUnit;
use crate::series::{Series, format_clock};
use crate::string_enum;

string_enum! {
    pub enum SwmmNodeParameter {
        Depth = "Depth",
        Head = "Head (HGL)",
        Volume = "Stored volume",
        LateralInflow = "Lateral inflow",
        TotalInflow = "Total inflow",
        Flooding = "Flooding",
    }
}

impl SwmmNodeParameter {
    pub const fn unit(self, u: SwmmFlowUnit) -> &'static str {
        match self {
            Self::Depth | Self::Head => u.length_label(),
            Self::Volume => u.flow_unit().volume_label(),
            Self::LateralInflow | Self::TotalInflow | Self::Flooding => u.label(),
        }
    }
}

string_enum! {
    pub enum SwmmLinkParameter {
        Flow = "Flow",
        Depth = "Flow depth",
        Velocity = "Velocity",
        Volume = "Stored volume",
        /// Fraction of the full area for conduits, control setting for other links.
        Capacity = "Capacity used",
    }
}

impl SwmmLinkParameter {
    pub const fn unit(self, u: SwmmFlowUnit) -> &'static str {
        match self {
            Self::Flow => u.label(),
            Self::Depth => u.length_label(),
            Self::Velocity => u.velocity_label(),
            Self::Volume => u.flow_unit().volume_label(),
            Self::Capacity => "",
        }
    }
}

string_enum! {
    pub enum SwmmSubcatchParameter {
        Rainfall = "Rainfall",
        SnowDepth = "Snow depth",
        Evaporation = "Evaporation",
        Infiltration = "Infiltration",
        Runoff = "Runoff",
        GroundwaterFlow = "Groundwater flow",
        GroundwaterElevation = "Groundwater elevation",
        SoilMoisture = "Soil moisture",
    }
}

impl SwmmSubcatchParameter {
    pub const fn unit(self, u: SwmmFlowUnit) -> &'static str {
        match self {
            Self::Rainfall | Self::Infiltration => u.rain_label(),
            Self::SnowDepth => if u.is_si() { "mm" } else { "in" },
            Self::Evaporation => if u.is_si() { "mm/d" } else { "in/d" },
            Self::Runoff | Self::GroundwaterFlow => u.label(),
            Self::GroundwaterElevation => u.length_label(),
            Self::SoilMoisture => "",
        }
    }
}

string_enum! {
    /// System-wide variables, in the order of the engine's results file.
    pub enum SwmmSystemParameter {
        AirTemperature = "Air temperature",
        Rainfall = "Rainfall",
        SnowDepth = "Snow depth",
        Infiltration = "Infiltration",
        Runoff = "Runoff",
        DryWeatherInflow = "Dry weather inflow",
        GroundwaterInflow = "Groundwater inflow",
        RdiiInflow = "RDII inflow",
        DirectInflow = "Direct inflow",
        TotalLateralInflow = "Total lateral inflow",
        Flooding = "Flooding",
        OutfallFlow = "Outfall flow",
        StoredVolume = "Stored volume",
        Evaporation = "Evaporation",
        PotentialEvaporation = "Potential evaporation",
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Pollutant {
    pub name: String,
    pub unit: &'static str,
}

/// Mass-balance errors in percent.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ContinuityErrors {
    pub runoff: f64,
    pub flow: f64,
    pub quality: f64,
}

#[derive(Debug, Clone)]
pub struct SwmmResults {
    pub flow_units: SwmmFlowUnit,
    pub node_ids: Vec<String>,
    pub link_ids: Vec<String>,
    pub subcatch_ids: Vec<String>,
    pub(crate) node_index: HashMap<String, usize>,
    pub(crate) link_index: HashMap<String, usize>,
    pub(crate) subcatch_index: HashMap<String, usize>,
    /// Seconds since the start of the simulation for each reporting period. The engine first
    /// reports one report step after the start (or at the report start date), never at zero.
    pub times: Vec<i64>,

    /// Indexed like the parameter enums' `ALL`.
    pub node_vars: Vec<Series>,
    pub link_vars: Vec<Series>,
    pub subcatch_vars: Vec<Series>,
    /// `[period][SwmmSystemParameter]`.
    pub system: Series,

    pub pollutants: Vec<Pollutant>,
    /// Indexed by pollutant.
    pub node_quality: Vec<Series>,
    pub link_quality: Vec<Series>,

    /// Full depth of each link's section (0 for pumps and outlets).
    pub link_full_depth: Vec<f64>,
    pub continuity: ContinuityErrors,
    pub warning_count: u32,
    /// `WARNING ...` lines of the status report.
    pub warnings: Vec<String>,
    pub report: String,
}

impl SwmmResults {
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

    pub fn subcatch_idx(&self, id: &str) -> Option<usize> {
        self.subcatch_index.get(id).copied()
    }

    pub fn node_series(&self, p: SwmmNodeParameter) -> &Series {
        &self.node_vars[p as usize]
    }

    pub fn link_series(&self, p: SwmmLinkParameter) -> &Series {
        &self.link_vars[p as usize]
    }

    pub fn subcatch_series(&self, p: SwmmSubcatchParameter) -> &Series {
        &self.subcatch_vars[p as usize]
    }

    pub fn node_value(&self, id: &str, p: SwmmNodeParameter, period: usize) -> Option<f64> {
        self.node_series(p).get(period, self.node_idx(id)?)
    }

    pub fn link_value(&self, id: &str, p: SwmmLinkParameter, period: usize) -> Option<f64> {
        self.link_series(p).get(period, self.link_idx(id)?)
    }

    pub fn subcatch_value(&self, id: &str, p: SwmmSubcatchParameter, period: usize) -> Option<f64> {
        self.subcatch_series(p).get(period, self.subcatch_idx(id)?)
    }

    /// Flow depth over full depth (d/D); `None` for links without a section.
    pub fn link_fullness(&self, id: &str, period: usize) -> Option<f64> {
        let i = self.link_idx(id)?;
        let full = *self.link_full_depth.get(i)?;
        (full > 0.0).then(|| self.link_series(SwmmLinkParameter::Depth).get(period, i).map(|d| d / full))?
    }

    pub fn max_node_value(&self, id: &str, p: SwmmNodeParameter) -> Option<f64> {
        self.node_series(p).column(self.node_idx(id)?).reduce(f64::max)
    }
}
