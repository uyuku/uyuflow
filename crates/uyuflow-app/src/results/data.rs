//! What the result views show: quantities, their values through time, statistics, limits and clock times.

use uyuflow_core::analysis::standards::Criterion;
use uyuflow_core::epanet::model::{EpanetModel, QualityAnalysis, Tank, ValveType};
use uyuflow_core::epanet::results::{LinkParameter, NodeParameter};
use uyuflow_core::series::{Series, format_clock};
use uyuflow_core::swmm::model::{SwmmModel, XsectShape};
use uyuflow_core::swmm::results::{SwmmLinkParameter, SwmmNodeParameter, SwmmSubcatchParameter, SwmmSystemParameter};

use super::plot::DAY;
use crate::canvas::symbology::Field;
use crate::document::{Document, Model, Results};
use crate::element::{Element, Kind};

// --- Time --------------------------------------------------------------------------------

/// Turns simulation seconds into text, as elapsed or as clock time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Clock {
    /// Time of day at the start of the simulation, in seconds.
    pub start: i64,
    /// Date of the start in days since 1970; EPANET projects have none.
    pub date: Option<i64>,
    pub elapsed: bool,
}

/// Days since 1970-01-01 in the Gregorian calendar.
pub fn days_from_date(y: i64, m: i64, d: i64) -> i64 {
    // Years start in March, so that the leap day comes last.
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let year_of_era = y.rem_euclid(400);
    let day_of_year = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    era * 146_097 + year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year - 719_468
}

pub fn date_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, doy - (153 * mp + 2) / 5 + 1)
}

/// `H:MM` or `H:MM:SS` in seconds.
pub fn parse_hms(s: &str) -> Option<i64> {
    let parts: Vec<i64> = s.trim().split(':').map(|p| p.trim().parse().ok().filter(|v| *v >= 0)).collect::<Option<_>>()?;
    match parts[..] {
        [h, m] if m < 60 => Some(h * 3600 + m * 60),
        [h, m, s] if m < 60 && s < 60 => Some(h * 3600 + m * 60 + s),
        _ => None,
    }
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

impl Clock {
    pub fn of(model: &Model, elapsed: bool) -> Self {
        match model {
            Model::Epanet(m) => Self { start: m.times.start_clock, date: None, elapsed },
            Model::Swmm(m) => {
                let d: Vec<i64> = m.options.start_date.split(['/', '-']).filter_map(|p| p.trim().parse().ok()).collect();
                let date = if let [month, day, year] = d[..] { Some(days_from_date(year, month, day)) } else { None };
                Self { start: parse_hms(&m.options.start_time).unwrap_or(0), date, elapsed }
            }
        }
    }

    /// Seconds between zero on this scale and the start of the simulation.
    pub fn shift(&self) -> i64 {
        if self.elapsed { 0 } else { self.start }
    }

    pub fn day_of(&self, t: i64) -> i64 {
        (t + self.shift()).div_euclid(DAY)
    }

    pub fn day_name(&self, day: i64) -> String {
        match self.date {
            _ if self.elapsed => format!("{day} d"),
            Some(start) => {
                let (_, m, d) = date_from_days(start + day);
                format!("{d} {}", MONTHS[(m - 1) as usize])
            }
            None => format!("Day {}", day + 1),
        }
    }

    /// Text of a tick mark, and whether it stands for the start of a day.
    pub fn tick(&self, t: i64, step: i64) -> (String, bool) {
        let s = t + self.shift();
        if self.elapsed {
            return if step >= DAY { (self.day_name(s / DAY), false) } else { (format_clock(s), false) };
        }
        let in_day = s.rem_euclid(DAY);
        if in_day == 0 { (self.day_name(self.day_of(t)), true) } else { (self.time_of_day(in_day), false) }
    }

    fn time_of_day(&self, s: i64) -> String {
        let (h, m, s) = (s / 3600, s % 3600 / 60, s % 60);
        if s == 0 { format!("{h:02}:{m:02}") } else { format!("{h:02}:{m:02}:{s:02}") }
    }

    /// Time without its day, for headings with little room.
    pub fn short(&self, t: i64) -> String {
        if self.elapsed { format_clock(t) } else { self.time_of_day((t + self.start).rem_euclid(DAY)) }
    }

    /// Full text of a time, for tooltips and tables.
    pub fn label(&self, t: i64) -> String {
        if self.elapsed {
            return format_clock(t);
        }
        let day = self.day_of(t);
        let time = self.time_of_day((t + self.start).rem_euclid(DAY));
        // The first day of a run without a date needs no number.
        if day == 0 && self.date.is_none() { time } else { format!("{}, {time}", self.day_name(day)) }
    }
}

// --- Quantities --------------------------------------------------------------------------

/// Something that can be shown for an element.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quantity {
    Map(Field),
    /// Water level above the bottom of a tank.
    Level,
    /// Open, closed or active.
    Status,
    /// Speed of a pump or setting of a valve.
    Setting,
}

pub const STATES: [&str; 3] = ["Closed", "Open", "Active"];

/// What the sign of a value means.
pub const FLOW_SIGN: &str = "Positive from the start node to the end node of the link, negative the other way.";

/// Group of element kinds that share their quantities.
pub fn class(kind: Kind) -> usize {
    match kind {
        Kind::Subcatchment => 2,
        k if k.is_link() => 1,
        _ => 0,
    }
}

impl Quantity {
    /// Computed quantities of a kind that the results on display contain.
    pub fn computed(doc: &Document, kind: Kind) -> Vec<Self> {
        let Some(results) = doc.results() else { return Vec::new() };
        let fields = match class(kind) {
            _ if matches!(kind, Kind::Label | Kind::RainGage) => return Vec::new(),
            0 => Field::node_options(doc),
            1 => Field::link_options(doc),
            _ => Field::area_options(doc),
        };
        let mut out: Vec<Self> = fields.into_iter().filter(|f| f.is_computed()).map(Self::Map).collect();
        if let Results::Epanet(_) = results {
            match kind {
                Kind::Tank => out.insert(0, Self::Level),
                Kind::Pump | Kind::Valve => out.extend([Self::Status, Self::Setting]),
                Kind::Pipe => out.push(Self::Status),
                _ => {}
            }
        }
        out.retain(|q| q.matrix(results).is_some_and(|m| m.rows() > 0) && q.applies(doc, kind));
        out
    }

    /// Input data worth a column of its own.
    pub fn inputs(doc: &Document, kind: Kind) -> Vec<Self> {
        use Field as F;
        let fields: &[Field] = match (doc.model(), kind) {
            (Model::Epanet(_), Kind::Junction) => {
                &[F::Node(NodeParameter::Elevation), F::Node(NodeParameter::BaseDemand), F::Node(NodeParameter::InitialQuality)]
            }
            (Model::Epanet(_), Kind::Tank) => &[F::Node(NodeParameter::Elevation), F::Node(NodeParameter::InitialQuality)],
            (Model::Epanet(_), Kind::Reservoir) => &[F::Node(NodeParameter::InitialQuality)],
            (Model::Epanet(_), Kind::Pipe) => &[
                F::Link(LinkParameter::Length), F::Link(LinkParameter::Diameter), F::Link(LinkParameter::Roughness),
                F::Link(LinkParameter::BulkCoeff), F::Link(LinkParameter::WallCoeff),
            ],
            (Model::Epanet(_), Kind::Valve) => &[F::Link(LinkParameter::Diameter)],
            (Model::Swmm(_), Kind::Manhole | Kind::Storage | Kind::Divider) => &[F::Invert, F::MaxDepth],
            (Model::Swmm(_), Kind::Outfall) => &[F::Invert],
            (Model::Swmm(_), Kind::Conduit) => &[F::Height, F::Slope],
            (Model::Swmm(_), Kind::Subcatchment) => &[F::AreaSize, F::Imperviousness],
            _ => &[],
        };
        fields.iter().copied().map(Self::Map).collect()
    }

    fn applies(self, doc: &Document, kind: Kind) -> bool {
        let quality = |m: &EpanetModel| m.quality.analysis != QualityAnalysis::None;
        match (self, doc.simulated().unwrap_or(doc.model())) {
            // Friction, fullness and reactions belong to pipes only.
            (Self::Map(Field::Link(LinkParameter::FrictionFactor)), _) => kind == Kind::Pipe,
            (Self::Map(Field::Link(LinkParameter::ReactionRate)), Model::Epanet(m)) => kind == Kind::Pipe && quality(m),
            (Self::Map(Field::Node(NodeParameter::Quality) | Field::Link(LinkParameter::Quality)), Model::Epanet(m)) => quality(m),
            (Self::Map(Field::Node(NodeParameter::DemandDeficit | NodeParameter::EmitterFlow | NodeParameter::LeakageFlow)), _) => {
                kind == Kind::Junction
            }
            // The engine reports 0 for a free water surface.
            (Self::Map(Field::Node(NodeParameter::Pressure)), _) => kind != Kind::Reservoir,
            (Self::Map(Field::Fullness), _) => kind == Kind::Conduit,
            (Self::Map(Field::SwmmLink(SwmmLinkParameter::Depth | SwmmLinkParameter::Velocity | SwmmLinkParameter::Volume)), _) => {
                !matches!(kind, Kind::SwmmPump | Kind::Outlet)
            }
            _ => true,
        }
    }

    pub fn is_signed_flow(self) -> bool {
        matches!(
            self,
            Self::Map(Field::Link(LinkParameter::Flow) | Field::SwmmLink(SwmmLinkParameter::Flow | SwmmLinkParameter::Velocity))
        )
    }

    pub fn name(self, doc: &Document) -> String {
        match self {
            Self::Map(f) => f.name(doc),
            Self::Level => "Water level".into(),
            Self::Status => "Status".into(),
            Self::Setting => "Setting".into(),
        }
    }

    /// Unit the values were computed in, which the model on screen may no longer use.
    pub fn unit(self, doc: &Document) -> String {
        match (self, doc.simulated().unwrap_or(doc.model())) {
            (Self::Map(Field::Node(p)), Model::Epanet(m)) if p.is_computed() => p.unit(m).into(),
            (Self::Map(Field::Link(p)), Model::Epanet(m)) if p.is_computed() => p.unit(m),
            (Self::Map(Field::SwmmNode(p)), Model::Swmm(m)) => p.unit(m.options.flow_units).into(),
            (Self::Map(Field::SwmmLink(p)), Model::Swmm(m)) => p.unit(m.options.flow_units).into(),
            (Self::Map(Field::Area(p)), Model::Swmm(m)) => p.unit(m.options.flow_units).into(),
            (Self::Map(f), _) => f.unit(doc),
            (Self::Level, Model::Epanet(m)) => m.hydraulics.flow_units.length_label().into(),
            _ => String::new(),
        }
    }

    fn matrix(self, results: &Results) -> Option<&Series> {
        match (self, results) {
            (Self::Map(Field::Fullness), Results::Swmm(r)) => Some(r.link_series(SwmmLinkParameter::Depth)),
            (Self::Map(f), _) => f.series(Some(results)),
            (Self::Level, Results::Epanet(r)) => Some(&r.head),
            (Self::Status, Results::Epanet(r)) => Some(&r.status),
            (Self::Setting, Results::Epanet(r)) => Some(&r.setting),
            _ => None,
        }
    }

    /// Where the values of one element are.
    pub fn source<'a>(self, doc: &'a Document, e: &Element) -> Option<Source<'a>> {
        let results = doc.results()?;
        let series = self.matrix(results)?;
        let index = match (class(e.kind), results) {
            (0, Results::Epanet(r)) => r.node_idx(&e.id),
            (1, Results::Epanet(r)) => r.link_idx(&e.id),
            (0, Results::Swmm(r)) => r.node_idx(&e.id),
            (1, Results::Swmm(r)) => r.link_idx(&e.id),
            (_, Results::Swmm(r)) => r.subcatch_idx(&e.id),
            _ => None,
        }?;
        let (scale, offset) = match (self, results, doc.simulated()) {
            (Self::Map(Field::Fullness), Results::Swmm(r), _) => {
                (1.0 / r.link_full_depth.get(index).copied().filter(|d| *d > 0.0)?, 0.0)
            }
            (Self::Level, _, Some(Model::Epanet(m))) => (1.0, -m.tank(&e.id)?.elevation),
            (Self::Level, ..) => return None,
            _ => (1.0, 0.0),
        };
        Some(Source { series, index, scale, offset })
    }

    /// Text of a value: words for states, digits otherwise.
    pub fn text(self, v: f64, decimals: usize) -> String {
        match self {
            Self::Status => STATES.get(v as usize).copied().unwrap_or("–").into(),
            _ => super::plot::fixed(v, decimals),
        }
    }

    /// What people should know before they trust the number.
    pub fn note(self, doc: &Document) -> &'static str {
        match self {
            q if q.is_signed_flow() => FLOW_SIGN,
            Self::Map(Field::Node(NodeParameter::Demand)) => {
                "Junctions: water taken out, including emitters and leakage. Tanks and reservoirs: inflow, negative when they supply."
            }
            Self::Map(Field::Link(LinkParameter::UnitHeadloss)) => {
                "Pipes: head loss per 1000 length units. Pumps and valves: total change of head."
            }
            Self::Map(Field::SwmmLink(SwmmLinkParameter::Capacity)) => {
                "Conduits: filled part of the cross-section area. Pumps, orifices and weirs: control setting."
            }
            Self::Map(Field::Fullness) => "Flow depth over the full depth of the section.",
            Self::Setting if doc.is_epanet() => {
                "Pumps: relative speed. PRV, PSV, PBV: pressure. FCV: flow. TCV: loss coefficient."
            }
            Self::Status => "State at the report time. Active: a valve that holds its setting.",
            _ => "",
        }
    }
}

/// Column of a result matrix and the conversion of its numbers.
#[derive(Clone, Copy)]
pub struct Source<'a> {
    series: &'a Series,
    index: usize,
    scale: f64,
    offset: f64,
}

impl Source<'_> {
    pub fn at(&self, period: usize) -> Option<f64> {
        self.series.get(period, self.index).map(|v| v * self.scale + self.offset)
    }

    pub fn values(&self) -> impl Iterator<Item = f64> {
        self.series.column(self.index).map(|v| v * self.scale + self.offset)
    }
}

/// Smallest, largest and mean value, and when the extremes first occur.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stats {
    pub min: f64,
    pub max: f64,
    /// Mean of the values at the report times.
    pub mean: f64,
    pub at_min: usize,
    pub at_max: usize,
}

impl Stats {
    pub fn of(values: impl IntoIterator<Item = f64>) -> Option<Self> {
        let (mut s, mut n) = (Self { min: f64::MAX, max: f64::MIN, mean: 0.0, at_min: 0, at_max: 0 }, 0u32);
        for (i, v) in values.into_iter().enumerate().filter(|(_, v)| v.is_finite()) {
            if v < s.min {
                (s.min, s.at_min) = (v, i);
            }
            if v > s.max {
                (s.max, s.at_max) = (v, i);
            }
            s.mean += v;
            n += 1;
        }
        s.mean /= f64::from(n.max(1));
        (n > 0).then_some(s)
    }

    pub fn largest(&self) -> f64 {
        self.min.abs().max(self.max.abs())
    }
}

// --- Limits ------------------------------------------------------------------------------

/// Design limit in the units of the results.
#[derive(Debug, Clone, PartialEq)]
pub struct Limit {
    pub name: &'static str,
    pub value: f64,
    /// Values below are outside, not those above.
    pub lower: bool,
    /// It is enough to reach the value once: velocities that keep pipes clean.
    pub once: bool,
    pub origin: String,
}

impl Limit {
    pub fn broken_by(&self, v: f64) -> bool {
        // Results are printed with about four digits; the last one must not decide.
        let slack = self.value.abs() * 1e-6;
        if self.lower { v < self.value - slack } else { v > self.value + slack }
    }
}

/// Limits of the project's design basis for a quantity; criteria without a value are left out.
pub fn limits(doc: &Document, q: Quantity, kind: Kind) -> Vec<Limit> {
    use Criterion as C;
    let design = &doc.model().settings().design;
    let model = doc.simulated().unwrap_or(doc.model());
    let limit = |c: Criterion, factor: f64, lower: bool| {
        let r = design.resolve(c);
        let once = matches!(c, C::MinVelocity | C::MinSewerVelocity | C::MinForceMainVelocity);
        Some(Limit { name: c.display_name(), value: r.value? * factor, lower, once, origin: r.source.to_string() })
    };
    let found = match (q, model) {
        (Quantity::Map(Field::Node(p)), Model::Epanet(m)) if kind == Kind::Junction => match p {
            NodeParameter::Pressure => {
                let f = 1.0 / m.hydraulics.pressure_unit().to_meters(1.0);
                vec![limit(C::MinPressure, f, true), limit(C::MaxStaticPressure, f, false)]
            }
            NodeParameter::Quality if m.quality.analysis == QualityAnalysis::Age => vec![limit(C::MaxWaterAge, 1.0, false)],
            _ => vec![],
        },
        (Quantity::Map(Field::Link(p)), Model::Epanet(m)) if kind == Kind::Pipe => {
            let u = m.hydraulics.flow_units;
            let v = 1.0 / u.meters_per_length();
            match p {
                LinkParameter::Velocity => vec![limit(C::MinVelocity, v, true), limit(C::MaxVelocity, v, false)],
                LinkParameter::UnitHeadloss => vec![limit(C::MaxUnitHeadloss, 1.0, false)],
                LinkParameter::Diameter => vec![limit(C::MinMainDiameter, 1.0 / u.mm_per_diameter(), true)],
                _ => vec![],
            }
        }
        (Quantity::Map(f), Model::Swmm(m)) => {
            let k = 1.0 / m.options.flow_units.meters_per_length();
            match (f, kind) {
                (Field::Fullness, Kind::Conduit) => vec![limit(C::MaxFullness, 1.0, false)],
                (Field::SwmmLink(SwmmLinkParameter::Velocity), Kind::Conduit) => {
                    vec![limit(C::MinSewerVelocity, k, true), limit(C::MaxSewerVelocity, k, false)]
                }
                (Field::Height, Kind::Conduit) => vec![limit(C::MinSewerDiameter, k / 1000.0, true)],
                (Field::MaxDepth, Kind::Manhole) => vec![limit(C::MaxManholeDepth, k, false)],
                _ => vec![],
            }
        }
        _ => vec![],
    };
    found.into_iter().flatten().collect()
}

/// Whether gravity sewer limits apply: not to pipes that a pump keeps full.
pub fn is_force_main(m: &SwmmModel, id: &str) -> bool {
    m.conduit(id).is_some_and(|c| c.section.shape == XsectShape::ForceMain)
}

// --- Charts ------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mark {
    #[default]
    Line,
    /// The value holds until the next report time.
    Steps,
    Columns,
}

#[derive(Debug, Clone)]
pub struct Line {
    pub name: String,
    pub element: Option<Element>,
    /// Decides colour and dashes, and stays with the element.
    pub slot: usize,
    pub values: Vec<f64>,
    pub stats: Option<Stats>,
}

impl Line {
    pub fn new(name: impl Into<String>, slot: usize, values: Vec<f64>) -> Self {
        let stats = Stats::of(values.iter().copied());
        Self { name: name.into(), element: None, slot, values, stats }
    }
}

/// One set of axes with lines of the same quantity.
#[derive(Debug, Clone, Default)]
pub struct Plot {
    pub title: String,
    pub unit: String,
    pub note: &'static str,
    pub quantity: Option<Quantity>,
    pub mark: Mark,
    pub lines: Vec<Line>,
    pub limits: Vec<Limit>,
}

impl Plot {
    pub fn heading(&self) -> String {
        if self.unit.is_empty() { self.title.clone() } else { format!("{} ({})", self.title, self.unit) }
    }

    /// Decimals shown for all values of this plot.
    pub fn decimals(&self) -> usize {
        super::plot::decimals(self.lines.iter().filter_map(|l| l.stats).map(|s| s.largest()).fold(0.0, f64::max))
    }

    pub fn text(&self, v: f64, decimals: usize) -> String {
        self.quantity.map_or_else(|| super::plot::fixed(v, decimals), |q| q.text(v, decimals))
    }
}

/// Volume of water in a tank at a level above its bottom, as the engine computes it.
pub fn tank_volume(m: &EpanetModel, t: &Tank, level: f64) -> Option<f64> {
    if t.volume_curve.is_empty() {
        let area = std::f64::consts::FRAC_PI_4 * t.diameter * t.diameter;
        let least = if t.min_volume > 0.0 { t.min_volume } else { area * t.min_level };
        return Some(least + area * (level - t.min_level));
    }
    let p = &m.curve(&t.volume_curve)?.points;
    let i = p.partition_point(|q| q.x < level).clamp(1, p.len().checked_sub(1)?);
    let (a, b) = (p.get(i - 1)?, p.get(i)?);
    Some(a.y + (b.y - a.y) * (level - a.x) / (b.x - a.x))
}

/// Flows and volumes of the whole network.
pub fn system(doc: &Document) -> Vec<Plot> {
    match (doc.results(), doc.simulated()) {
        (Some(Results::Epanet(r)), Some(Model::Epanet(m))) => {
            let n = r.demand.rows();
            let mut flows = [vec![0.0; n], vec![0.0; n], vec![0.0; n]];
            let [supply, use_, store] = &mut flows;
            let mut stored = vec![0.0; n];
            let mut known = !m.tanks.is_empty();
            for (i, id) in r.node_ids.iter().enumerate() {
                let q = r.demand.column(i);
                if let Some(t) = m.tank(id) {
                    q.zip(store.iter_mut()).for_each(|(v, s)| *s += v);
                    for (h, s) in r.head.column(i).zip(&mut stored) {
                        match tank_volume(m, t, h - t.elevation) {
                            Some(v) => *s += v,
                            None => known = false,
                        }
                    }
                } else if m.reservoir(id).is_some() {
                    q.zip(supply.iter_mut()).for_each(|(v, s)| *s -= v);
                } else {
                    // A negative demand is a source, such as a well.
                    for (k, v) in q.enumerate() {
                        if v < 0.0 { supply[k] -= v } else { use_[k] += v }
                    }
                }
            }
            let mut lost = vec![0.0; r.leakage_flow.rows()];
            for (p, sum) in lost.iter_mut().enumerate() {
                *sum = r.leakage_flow.row(p).iter().sum();
            }
            let [supply, use_, store] = flows;
            let mut lines = vec![Line::new("Supply", 0, supply), Line::new("Consumption", 1, use_)];
            if !m.tanks.is_empty() {
                lines.push(Line::new("Into tanks", 2, store));
            }
            if lost.iter().any(|v| *v > 0.0) {
                lines.push(Line::new("Leakage", 3, lost));
            }
            let u = m.hydraulics.flow_units;
            let flow = Plot {
                title: "Flows".into(),
                unit: u.label().into(),
                note: "Supply: reservoirs and sources. Consumption: demand, emitters and leakage. Into tanks: negative while tanks \
                       empty. Supply equals consumption plus flow into tanks.",
                lines,
                ..Default::default()
            };
            let volume = Plot {
                title: "Water in tanks".into(),
                unit: u.volume_label().into(),
                note: "From the water levels with the tank diameters or volume curves.",
                lines: vec![Line::new("Stored volume", 2, stored)],
                ..Default::default()
            };
            if known { vec![flow, volume] } else { vec![flow] }
        }
        (Some(Results::Swmm(r)), _) => {
            use SwmmSystemParameter as P;
            let u = r.flow_units;
            let line = |p: P, name: &str, slot| Line::new(name, slot, r.system.column(p as usize).collect());
            let present = |l: &Line| l.stats.is_some_and(|s| s.largest() > 0.0);
            let rain = Plot {
                title: "Rainfall".into(),
                unit: u.rain_label().into(),
                note: "Average over all subcatchments.",
                mark: Mark::Columns,
                lines: vec![line(P::Rainfall, "Rainfall", 0)],
                ..Default::default()
            };
            // Flooding is always listed: a zero is good news worth seeing.
            let flows = [
                line(P::Runoff, "Runoff", 0), line(P::TotalLateralInflow, "Total inflow", 1),
                line(P::OutfallFlow, "Outflow at outfalls", 2), line(P::Flooding, "Flooding", 3),
            ];
            let keep = |(i, l): (usize, Line)| (i == 3 || present(&l)).then_some(l);
            let flow = Plot {
                title: "Flows".into(),
                unit: u.label().into(),
                note: "Total inflow: runoff, dry weather flow, groundwater and direct inflows entering the pipe network. \
                       Flooding: water lost from the network. Water that ponds at a manhole and flows back is stored, not lost.",
                lines: flows.into_iter().enumerate().filter_map(keep).collect(),
                ..Default::default()
            };
            let volume = Plot {
                title: "Water in the network".into(),
                unit: u.flow_unit().volume_label().into(),
                lines: vec![line(P::StoredVolume, "Stored volume", 2)],
                ..Default::default()
            };
            if r.subcatch_ids.is_empty() { vec![flow, volume] } else { vec![rain, flow, volume] }
        }
        _ => Vec::new(),
    }
}

/// First choice for a class of elements.
pub fn default_quantity(doc: &Document, kind: Kind) -> Quantity {
    Quantity::Map(match (doc.is_epanet(), class(kind)) {
        (true, 0) if kind == Kind::Tank => return Quantity::Level,
        (true, 0) => Field::Node(NodeParameter::Pressure),
        (true, _) => Field::Link(LinkParameter::Flow),
        (false, 0) => Field::SwmmNode(SwmmNodeParameter::Depth),
        (false, 1) => Field::SwmmLink(SwmmLinkParameter::Flow),
        _ => Field::Area(SwmmSubcatchParameter::Runoff),
    })
}

/// Unit of a valve's setting.
pub fn setting_unit(m: &EpanetModel, e: &Element) -> String {
    match (e.kind, m.valve(&e.id).map(|v| v.kind)) {
        (Kind::Valve, Some(ValveType::Prv | ValveType::Psv | ValveType::Pbv)) => m.hydraulics.pressure_unit().label().into(),
        (Kind::Valve, Some(ValveType::Fcv)) => m.hydraulics.flow_units.label().into(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use uyuflow_core::epanet::model::{Curve, CurveType, HeadlossFormula};
    use uyuflow_core::geometry::Point2;
    use uyuflow_core::units::FlowUnit;

    use super::*;

    #[test]
    fn dates_and_clock_times() {
        assert_eq!(days_from_date(1970, 1, 1), 0);
        assert_eq!(days_from_date(2024, 2, 29), days_from_date(2024, 3, 1) - 1);
        for d in [-1, 0, 59, 60, 11_016, 20_588, 36_524] {
            let (y, m, day) = date_from_days(d);
            assert_eq!(days_from_date(y, m, day), d);
        }
        let start = days_from_date(2026, 5, 15);
        let c = Clock { start: 6 * 3600, date: Some(start), elapsed: false };
        assert_eq!(c.label(0), "15 May, 06:00");
        assert_eq!(c.label(18 * 3600), "16 May, 00:00");
        assert_eq!(c.tick(18 * 3600, 3600), ("16 May".into(), true));
        let c = Clock { start: 0, date: None, elapsed: false };
        assert_eq!((c.label(5400), c.label(90_000)), ("01:30".into(), "Day 2, 01:00".into()));
        let c = Clock { elapsed: true, ..c };
        assert_eq!((c.label(90_000), c.tick(2 * DAY, DAY).0), ("25:00".into(), "2 d".into()));
        assert_eq!(["1:30", "00:00:10", "1:75", "x"].map(parse_hms), [Some(5400), Some(10), None, None]);
    }

    #[test]
    fn statistics_name_the_first_extreme_and_skip_gaps() {
        let s = Stats::of([3.0, f64::NAN, 1.0, 5.0, 5.0, 1.0]).unwrap();
        assert_eq!((s.min, s.max, s.mean, s.at_min, s.at_max), (1.0, 5.0, 3.0, 2, 3));
        assert_eq!(Stats::of([f64::NAN]), None);
    }

    #[test]
    fn tanks_hold_what_their_shape_says() {
        let mut m = EpanetModel::new_project(FlowUnit::Lps, HeadlossFormula::HazenWilliams);
        let mut t = Tank { diameter: 2.0, min_level: 1.0, ..Default::default() };
        assert!((tank_volume(&m, &t, 3.0).unwrap() - 3.0 * std::f64::consts::PI).abs() < 1e-9);
        t.min_volume = 10.0;
        assert!((tank_volume(&m, &t, 3.0).unwrap() - 10.0 - 2.0 * std::f64::consts::PI).abs() < 1e-9);
        t.volume_curve = "V".into();
        assert_eq!(tank_volume(&m, &t, 3.0), None);
        let points = [(0.0, 0.0), (2.0, 100.0), (4.0, 300.0)].map(|(x, y)| Point2::new(x, y)).into();
        m.curves.push(Curve { id: "V".into(), kind: CurveType::Volume, comment: String::new(), points });
        assert_eq!(tank_volume(&m, &t, 3.0), Some(200.0));
        assert_eq!(tank_volume(&m, &t, 1.0), Some(50.0));
    }
}
