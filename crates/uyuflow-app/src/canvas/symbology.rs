//! Which quantity colours the map, its classes and the values behind them.

use std::collections::HashMap;

use egui::Color32;
use openbridge_egui::theme::{Scale, sample};
use openbridge_egui::{Palette, Scheme};
use serde::{Deserialize, Serialize};
use uyuflow_core::epanet::results::{LinkParameter, NodeParameter};
use uyuflow_core::series::{Series, finite_range};
use uyuflow_core::swmm::model::{Conduit, slope_of};
use uyuflow_core::swmm::results::{SwmmLinkParameter, SwmmNodeParameter, SwmmSubcatchParameter};

use crate::document::{Document, Model, Results};
use crate::scene::Scene;

/// A quantity shown on the map.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Field {
    #[default]
    None,
    Node(NodeParameter),
    Link(LinkParameter),
    SwmmNode(SwmmNodeParameter),
    /// Index of the pollutant.
    SwmmNodeQuality(usize),
    Invert,
    MaxDepth,
    SwmmLink(SwmmLinkParameter),
    SwmmLinkQuality(usize),
    Height,
    Slope,
    Fullness,
    Area(SwmmSubcatchParameter),
    AreaSize,
    Imperviousness,
}

impl Field {
    pub fn node_options(doc: &Document) -> Vec<Self> {
        let mut out = vec![Self::None];
        match doc.model() {
            Model::Epanet(_) => out.extend(NodeParameter::ALL.iter().map(|p| Self::Node(*p))),
            Model::Swmm(_) => {
                out.extend([Self::Invert, Self::MaxDepth]);
                out.extend(SwmmNodeParameter::ALL.iter().map(|p| Self::SwmmNode(*p)));
                let n = doc.swmm_results().map_or(0, |r| r.pollutants.len());
                out.extend((0..n).map(Self::SwmmNodeQuality));
            }
        }
        out
    }

    pub fn link_options(doc: &Document) -> Vec<Self> {
        let mut out = vec![Self::None];
        match doc.model() {
            Model::Epanet(_) => out.extend(LinkParameter::ALL.iter().map(|p| Self::Link(*p))),
            Model::Swmm(_) => {
                out.extend([Self::Height, Self::Slope, Self::Fullness]);
                out.extend(SwmmLinkParameter::ALL.iter().map(|p| Self::SwmmLink(*p)));
                let n = doc.swmm_results().map_or(0, |r| r.pollutants.len());
                out.extend((0..n).map(Self::SwmmLinkQuality));
            }
        }
        out
    }

    pub fn area_options(doc: &Document) -> Vec<Self> {
        if doc.is_epanet() {
            return vec![Self::None];
        }
        let results = SwmmSubcatchParameter::ALL.iter().map(|p| Self::Area(*p));
        [Self::None, Self::AreaSize, Self::Imperviousness].into_iter().chain(results).collect()
    }

    /// The quantities most people want to see first after a run.
    pub fn defaults(doc: &Document) -> [Self; 3] {
        match (doc.model(), doc.results().is_some()) {
            (Model::Epanet(_), true) => [Self::Node(NodeParameter::Pressure), Self::Link(LinkParameter::Velocity), Self::None],
            (Model::Swmm(_), true) => [Self::SwmmNode(SwmmNodeParameter::Depth), Self::Fullness, Self::None],
            _ => [Self::None; 3],
        }
    }

    pub fn is_computed(self) -> bool {
        match self {
            Self::Node(p) => p.is_computed(),
            Self::Link(p) => p.is_computed(),
            Self::None | Self::Invert | Self::MaxDepth | Self::Height | Self::Slope | Self::AreaSize
            | Self::Imperviousness => false,
            _ => true,
        }
    }

    pub fn name(self, doc: &Document) -> String {
        let pollutant = |i: usize| doc.swmm_results().and_then(|r| r.pollutants.get(i)).map(|p| p.name.clone());
        match self {
            Self::None => "None".into(),
            Self::Node(p) => p.to_string(),
            Self::Link(p) => p.to_string(),
            Self::SwmmNode(p) => p.to_string(),
            Self::SwmmLink(p) => p.to_string(),
            Self::Area(p) => p.to_string(),
            Self::SwmmNodeQuality(i) | Self::SwmmLinkQuality(i) => pollutant(i).unwrap_or_else(|| "Quality".into()),
            Self::Invert => "Invert elevation".into(),
            Self::MaxDepth => "Maximum depth".into(),
            Self::Height => "Pipe height".into(),
            Self::Slope => "Slope".into(),
            Self::Fullness => "Fullness (d/D)".into(),
            Self::AreaSize => "Area".into(),
            Self::Imperviousness => "Imperviousness".into(),
        }
    }

    pub fn unit(self, doc: &Document) -> String {
        match (self, doc.model()) {
            (Self::Node(p), Model::Epanet(m)) => p.unit(m).into(),
            (Self::Link(p), Model::Epanet(m)) => p.unit(m),
            (_, Model::Swmm(m)) => {
                let u = m.options.flow_units;
                match self {
                    Self::SwmmNode(p) => p.unit(u).into(),
                    Self::SwmmLink(p) => p.unit(u).into(),
                    Self::Area(p) => p.unit(u).into(),
                    Self::Invert | Self::MaxDepth | Self::Height => u.length_label().into(),
                    Self::Slope | Self::Imperviousness => "%".into(),
                    Self::AreaSize => u.area_label().into(),
                    Self::SwmmNodeQuality(i) | Self::SwmmLinkQuality(i) => {
                        doc.swmm_results().and_then(|r| r.pollutants.get(i)).map_or("", |p| p.unit).into()
                    }
                    _ => String::new(),
                }
            }
            _ => String::new(),
        }
    }

    /// Value for one element; signed where the sign means direction.
    pub fn value(self, doc: &Document, id: &str, period: usize) -> Option<f64> {
        match (doc.model(), doc.results()) {
            (Model::Epanet(m), results) => {
                let r = if let Some(Results::Epanet(r)) = results { Some(r) } else { None };
                match self {
                    Self::Node(p) if p.is_computed() => r?.node_value(id, p, period),
                    Self::Node(p) => m.node_input(id, p),
                    Self::Link(p) if p.is_computed() => r?.link_value(id, p, period),
                    Self::Link(p) => m.link_input(id, p),
                    _ => None,
                }
            }
            (Model::Swmm(m), results) => {
                let r = if let Some(Results::Swmm(r)) = results { Some(r) } else { None };
                match self {
                    Self::SwmmNode(p) => r?.node_value(id, p, period),
                    Self::SwmmNodeQuality(i) => r?.node_quality.get(i)?.get(period, r?.node_idx(id)?),
                    Self::SwmmLink(p) => r?.link_value(id, p, period),
                    Self::SwmmLinkQuality(i) => r?.link_quality.get(i)?.get(period, r?.link_idx(id)?),
                    Self::Fullness => r?.link_fullness(id, period),
                    Self::Area(p) => r?.subcatch_value(id, p, period),
                    Self::Invert => m.node(id).map(|n| n.invert),
                    Self::MaxDepth => m.node(id)?.max_depth,
                    Self::Height => m.conduit(id).map(|c| c.section.height()),
                    Self::Slope => m.conduit(id).and_then(|c| m.conduit_slope(c)).map(|s| s * 100.0),
                    Self::AreaSize => m.subcatchment(id).map(|s| s.area),
                    Self::Imperviousness => m.subcatchment(id).map(|s| s.imperv_pct),
                    _ => None,
                }
            }
        }
    }

    /// Input data of all elements in one pass; looking each one up would be quadratic.
    pub fn inputs(self, doc: &Document) -> HashMap<&str, f64> {
        match (self, doc.model()) {
            (Self::Node(NodeParameter::Elevation), Model::Epanet(m)) => m.nodes().map(|n| (n.id, n.elevation)).collect(),
            (Self::Node(NodeParameter::BaseDemand), Model::Epanet(m)) => {
                m.junctions.iter().map(|j| (j.id.as_str(), j.base_demand())).collect()
            }
            (Self::Node(NodeParameter::InitialQuality), Model::Epanet(m)) => {
                let junctions = m.junctions.iter().map(|n| (n.id.as_str(), n.initial_quality));
                let reservoirs = m.reservoirs.iter().map(|n| (n.id.as_str(), n.initial_quality));
                junctions.chain(reservoirs).chain(m.tanks.iter().map(|n| (n.id.as_str(), n.initial_quality))).collect()
            }
            (Self::Link(p), Model::Epanet(m)) => {
                let pipes = m.pipes.iter().filter_map(|l| {
                    let v = match p {
                        LinkParameter::Length => l.length,
                        LinkParameter::Diameter => l.diameter,
                        LinkParameter::Roughness => l.roughness,
                        LinkParameter::BulkCoeff => l.bulk_coeff.unwrap_or(m.reactions.global_bulk),
                        LinkParameter::WallCoeff => l.wall_coeff.unwrap_or(m.reactions.global_wall),
                        _ => return None,
                    };
                    Some((l.id.as_str(), v))
                });
                let valves = m.valves.iter().filter(|_| p == LinkParameter::Diameter);
                pipes.chain(valves.map(|v| (v.id.as_str(), v.diameter))).collect()
            }
            (Self::Invert, Model::Swmm(m)) => m.nodes().map(|n| (n.id, n.invert)).collect(),
            (Self::MaxDepth, Model::Swmm(m)) => m.nodes().filter_map(|n| Some((n.id, n.max_depth?))).collect(),
            (Self::Height, Model::Swmm(m)) => m.conduits.iter().map(|c| (c.id.as_str(), c.section.height())).collect(),
            (Self::Slope, Model::Swmm(m)) => {
                let invert: HashMap<_, _> = m.nodes().map(|n| (n.id, n.invert)).collect();
                let slope = |c: &Conduit| {
                    let up = m.offset_elevation(*invert.get(c.from.as_str())?, c.in_offset);
                    let down = m.offset_elevation(*invert.get(c.to.as_str())?, c.out_offset);
                    slope_of(up - down, c.length)
                };
                m.conduits.iter().filter_map(|c| Some((c.id.as_str(), slope(c)? * 100.0))).collect()
            }
            (Self::AreaSize, Model::Swmm(m)) => m.subcatchments.iter().map(|a| (a.id.as_str(), a.area)).collect(),
            (Self::Imperviousness, Model::Swmm(m)) => {
                m.subcatchments.iter().map(|a| (a.id.as_str(), a.imperv_pct)).collect()
            }
            _ => HashMap::new(),
        }
    }

    /// Result matrix behind the field, to find its range over the whole run.
    pub fn series(self, results: Option<&Results>) -> Option<&Series> {
        match (self, results?) {
            (Self::Node(p), Results::Epanet(r)) => r.node_series(p),
            (Self::Link(p), Results::Epanet(r)) => r.link_series(p),
            (Self::SwmmNode(p), Results::Swmm(r)) => Some(r.node_series(p)),
            (Self::SwmmLink(p), Results::Swmm(r)) => Some(r.link_series(p)),
            (Self::SwmmNodeQuality(i), Results::Swmm(r)) => r.node_quality.get(i),
            (Self::SwmmLinkQuality(i), Results::Swmm(r)) => r.link_quality.get(i),
            (Self::Area(p), Results::Swmm(r)) => Some(r.subcatch_series(p)),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Ramp {
    #[default]
    Viridis,
    Turbo,
    Mako,
    Plasma,
    HotCold,
}

impl Ramp {
    pub const ALL: [(Self, &'static str); 5] = [
        (Self::Viridis, "Viridis"),
        (Self::Turbo, "Rainbow"),
        (Self::Mako, "Mako"),
        (Self::Plasma, "Plasma"),
        (Self::HotCold, "Hot–cold"),
    ];

    /// Colour at `t`, trimmed so that neither end disappears into the map background.
    pub fn color(self, p: &Palette, scheme: Scheme, t: f32) -> Color32 {
        let scale: Scale = match self {
            Self::Viridis => p.viridis,
            Self::Turbo => p.turbo,
            Self::Mako => p.mako,
            Self::Plasma => p.plasma,
            Self::HotCold => p.hot_cold,
        };
        let t = match (self, scheme.is_dark()) {
            (Self::HotCold, _) => 1.0 - t,
            // Dark maps read brighter as more; light maps read darker as more.
            (Self::Turbo, true) => 0.86 * (1.0 - t),
            (Self::Turbo, false) => 1.0 - 0.92 * t - 0.08,
            (_, true) => 0.78 * (1.0 - t),
            (_, false) => 0.16 + 0.84 * t,
        };
        let c = sample(scale, t);
        // The middle of the diverging scale is nearly the background.
        if self == Self::HotCold { c.lerp_to_gamma(p.element_neutral, 0.35) } else { c }
    }
}

pub const CLASSES: usize = 5;

#[derive(Debug, Clone, PartialEq)]
pub struct Legend {
    pub ramp: Ramp,
    pub inverted: bool,
    /// Upper limits of the first four classes, set by the user; `None` = equal steps.
    pub manual: Option<[f64; CLASSES - 1]>,
}

impl Default for Legend {
    fn default() -> Self {
        Self { ramp: Ramp::Viridis, inverted: false, manual: None }
    }
}

/// Values of one layer for the period on display.
#[derive(Default)]
pub struct Layer {
    pub field: Field,
    pub legend: Legend,
    /// One value per scene element; NaN = no value.
    pub values: Vec<f32>,
    pub breaks: [f64; CLASSES - 1],
    pub range: Option<(f64, f64)>,
    key: Option<(u64, u64, usize, Field)>,
}

/// Rounds the class limits to numbers a person would choose.
pub fn equal_breaks(lo: f64, hi: f64) -> [f64; CLASSES - 1] {
    let step = (hi - lo) / CLASSES as f64;
    let digits = if step > 0.0 { 1 - step.log10().floor() as i32 } else { 2 };
    let k = 10f64.powi(digits.clamp(-9, 9));
    std::array::from_fn(|i| ((lo + step * (i + 1) as f64) * k).round() / k)
}

impl Layer {
    pub fn update<'a>(&mut self, doc: &Document, ids: impl Iterator<Item = &'a str>) {
        let period = if self.field.is_computed() { doc.period } else { 0 };
        let key = (doc.revision(), doc.results_serial, period, self.field);
        if self.key != Some(key) {
            let same_data = self.key.is_some_and(|k| (k.0, k.1, k.3) == (key.0, key.1, key.3));
            self.key = Some(key);
            if self.field == Field::None {
                self.values.clear();
                self.range = None;
                return;
            }
            // Flow keeps its sign for the arrows, but its size decides the colour.
            self.values = if self.field.is_computed() {
                ids.map(|id| self.field.value(doc, id, period).map_or(f32::NAN, |v| v as f32)).collect()
            } else {
                let inputs = self.field.inputs(doc);
                ids.map(|id| inputs.get(id).map_or(f32::NAN, |v| *v as f32)).collect()
            };
            if !same_data {
                let all_periods = self.field.series(doc.results()).and_then(|s| s.range(None, f64::abs));
                let signed = |s: &Series| s.range(None, |v| v);
                self.range = if self.is_directional() {
                    all_periods
                } else {
                    let series = self.field.series(doc.results());
                    series.and_then(signed).or_else(|| finite_range(self.values.iter().map(|v| f64::from(*v))))
                };
            }
        }
        self.breaks = match (self.legend.manual, self.range) {
            (Some(b), _) => b,
            (None, Some((lo, hi))) => equal_breaks(lo, hi),
            _ => [0.0; CLASSES - 1],
        };
    }

    /// Changes with the values.
    pub fn version(&self) -> Option<(u64, u64, usize, Field)> {
        self.key
    }

    pub fn is_directional(&self) -> bool {
        matches!(self.field, Field::Link(LinkParameter::Flow) | Field::SwmmLink(SwmmLinkParameter::Flow | SwmmLinkParameter::Velocity))
    }

    pub fn class_of(&self, value: f64) -> usize {
        let v = if self.is_directional() { value.abs() } else { value };
        self.breaks.iter().filter(|b| v >= **b).count()
    }

    pub fn class_color(&self, class: usize, p: &Palette, scheme: Scheme) -> Color32 {
        let t = class as f32 / (CLASSES - 1) as f32;
        self.legend.ramp.color(p, scheme, if self.legend.inverted { 1.0 - t } else { t })
    }

    /// Colour of element `i`, or `None` when it has no value.
    pub fn color(&self, i: usize, p: &Palette, scheme: Scheme) -> Option<Color32> {
        let v = *self.values.get(i)?;
        (!v.is_nan()).then(|| self.class_color(self.class_of(f64::from(v)), p, scheme))
    }
}

/// Colouring of the three layers of the map.
#[derive(Default)]
pub struct Symbology {
    pub nodes: Layer,
    pub links: Layer,
    pub areas: Layer,
}

impl Symbology {
    pub fn update(&mut self, doc: &Document, scene: &Scene) {
        self.nodes.update(doc, scene.nodes.iter().map(|n| n.id.as_str()));
        self.links.update(doc, scene.links.iter().map(|l| l.id.as_str()));
        self.areas.update(doc, scene.areas.iter().map(|a| a.id.as_str()));
    }

    pub fn set_defaults(&mut self, doc: &Document) {
        let [n, l, a] = Field::defaults(doc);
        for (layer, field) in [(&mut self.nodes, n), (&mut self.links, l), (&mut self.areas, a)] {
            if layer.field != field {
                (layer.field, layer.legend.manual) = (field, None);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes_cover_the_range() {
        let breaks = equal_breaks(0.0, 100.0);
        assert_eq!(breaks, [20.0, 40.0, 60.0, 80.0]);
        let l = Layer { breaks, ..Default::default() };
        assert_eq!([0.0, 19.9, 20.0, 79.0, 80.0, 500.0].map(|v| l.class_of(v)), [0, 0, 1, 3, 4, 4]);
        assert_eq!(equal_breaks(5.0, 5.0), [5.0; 4]);
        assert_eq!(equal_breaks(0.0, 0.5), [0.1, 0.2, 0.3, 0.4]);
    }

    #[test]
    fn map_colours_stand_out_from_the_background() {
        for scheme in Scheme::ALL {
            let p = scheme.palette();
            for (ramp, name) in Ramp::ALL {
                for i in 0..CLASSES {
                    let c = ramp.color(p, scheme, i as f32 / 4.0);
                    let bg = p.frame_primary;
                    let d = |a: u8, b: u8| (i32::from(a) - i32::from(b)).abs();
                    let distance = d(c.r(), bg.r()) + d(c.g(), bg.g()) + d(c.b(), bg.b());
                    assert!(distance > 60, "{} {name} class {i}: {c:?} on {bg:?}", scheme.name());
                }
            }
        }
    }
}
