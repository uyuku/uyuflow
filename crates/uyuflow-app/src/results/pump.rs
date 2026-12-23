//! A pump at work: its head curve, the curve of the network around it and where they meet.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use uyuflow_core::cancel::Job;
use uyuflow_core::epanet::engine::EpanetEngine;
use uyuflow_core::epanet::model::{Demand, DemandModel, EpanetModel, Pattern, PipeStatus, Pump, PumpStatus, ReportStatistic, ValveStatus};
use uyuflow_core::epanet::results::{EpanetResults, NodeParameter};
use uyuflow_core::units::FlowUnit;

/// Head against flow at full speed, read as the engine does.
#[derive(Debug, Clone, PartialEq)]
pub enum HeadCurve {
    /// h = h0 − r·qⁿ
    Power { h0: f64, r: f64, n: f64 },
    /// Straight lines between points; the last ones go on at both ends.
    Points(Vec<(f64, f64)>),
    /// h·q = k
    ConstantPower(f64),
}

impl HeadCurve {
    pub fn of(m: &EpanetModel, p: &Pump) -> Result<Self, String> {
        if p.head_curve.is_empty() {
            let power = p.power.filter(|v| *v > 0.0).ok_or("The pump has neither a head curve nor a power.")?;
            return Ok(Self::ConstantPower(power * head_times_flow(m.hydraulics.flow_units)));
        }
        let curve = m.curves.iter().find(|c| c.id == p.head_curve).ok_or(format!("Curve {} does not exist.", p.head_curve))?;
        let points: Vec<(f64, f64)> = curve.points.iter().map(|p| (p.x, p.y)).collect();
        let fitted = |a, b, c| fit(a, b, c).ok_or(format!("Curve {}: the head must fall while the flow rises.", curve.id));
        match points[..] {
            [] => Err(format!("Curve {} has no points.", curve.id)),
            [(q, h)] => fitted((0.0, 1.33334 * h), (q, h), (2.0 * q, 0.0)),
            [a, b, c] if a.0 == 0.0 => fitted(a, b, c),
            _ if points.windows(2).all(|w| w[0].0 < w[1].0 && w[0].1 > w[1].1) => Ok(Self::Points(points)),
            _ => Err(format!("Curve {}: the head must fall while the flow rises.", curve.id)),
        }
    }

    /// Head at a relative speed.
    pub fn head(&self, q: f64, speed: f64) -> f64 {
        match self {
            Self::Power { h0, r, n } => h0 * speed * speed - r * speed.powf(2.0 - n) * q.powf(*n),
            Self::Points(p) => {
                let i = p.partition_point(|x| x.0 < q / speed).clamp(1, p.len() - 1);
                let (a, b) = (p[i - 1], p[i]);
                (a.1 + (q / speed - a.0) / (b.0 - a.0) * (b.1 - a.1)) * speed * speed
            }
            Self::ConstantPower(k) => k / q,
        }
    }

    /// Flow at which the head is used up; none for a pump of constant power.
    pub fn greatest_flow(&self, speed: f64) -> Option<f64> {
        match self {
            Self::Power { h0, r, n } => Some((h0 / r).powf(1.0 / n) * speed),
            Self::Points(p) => {
                let [.., a, b] = p[..] else { return None };
                Some((b.0 + b.1 * (b.0 - a.0) / (a.1 - b.1)) * speed)
            }
            Self::ConstantPower(_) => None,
        }
    }
}

/// Head times flow for one unit of power (hp or kW), with the constants of the engine.
fn head_times_flow(u: FlowUnit) -> f64 {
    let in_feet = 8.814 * u.from_lps(28.317);
    if u.is_si() { in_feet / 0.7457 * 0.3048 } else { in_feet }
}

/// Power function through three points, the first at zero flow.
fn fit(a: (f64, f64), b: (f64, f64), c: (f64, f64)) -> Option<HeadCurve> {
    let n = ((a.1 - c.1) / (a.1 - b.1)).ln() / (c.0 / b.0).ln();
    let r = (a.1 - b.1) / b.0.powf(n);
    (b.0 > 0.0 && a.1 > b.1 && b.1 > c.1 && n > 0.0 && n <= 20.0 && r > 0.0).then_some(HeadCurve::Power { h0: a.1, r, n })
}

/// Efficiency in percent at a flow, `None` without an efficiency curve.
pub fn efficiency(m: &EpanetModel, p: &Pump, q: f64, speed: f64) -> Option<f64> {
    let points = &m.curves.iter().find(|c| c.id == p.efficiency_curve)?.points;
    let (first, last, x) = (points.first()?, points.last()?, q / speed);
    let i = points.partition_point(|p| p.x < x);
    let e = match (i.checked_sub(1).and_then(|k| points.get(k)), points.get(i)) {
        (Some(a), Some(b)) => a.y + (x - a.x) / (b.x - a.x) * (b.y - a.y),
        (None, _) => first.y,
        _ => last.y,
    };
    // Smaller speeds lose a little, as the engine assumes.
    Some((100.0 - (100.0 - e) * (1.0 / speed).powf(0.1)).clamp(1.0, 100.0))
}

/// Flow and head of a pump at a report time; `None` while it is off.
pub fn duty(r: &EpanetResults, p: &Pump, period: usize) -> Option<(f64, f64)> {
    let link = r.link_idx(&p.id)?;
    let head = |node: &str| r.node_value(node, NodeParameter::Head, period);
    let q = r.flow.get(period, link)?;
    (r.status.get(period, link)? > 0.0 && q > 0.0).then_some((q, head(&p.end)? - head(&p.start)?))
}

/// The network at one report time without the pump: demands, levels, settings and states are held fixed.
fn frozen(m: &EpanetModel, r: &EpanetResults, pump: &Pump, period: usize) -> Option<EpanetModel> {
    let mut f = m.clone();
    let node = |id: &str, p: NodeParameter| r.node_value(id, p, period);
    let link = |id: &str| {
        let i = r.link_idx(id)?;
        Some((r.status.get(period, i)?, r.setting.get(period, i)?))
    };
    f.pumps.retain(|p| p.id != pump.id);
    f.controls.clear();
    f.rules.clear();
    let one = Pattern { id: "constant".into(), multipliers: vec![1.0], ..Default::default() };
    f.hydraulics.default_pattern.clone_from(&one.id);
    f.patterns = vec![one];
    f.hydraulics.demand_multiplier = 1.0;
    f.quality.analysis = uyuflow_core::epanet::model::QualityAnalysis::None;
    f.energy.price_pattern.clear();
    f.times.duration = 0;
    f.times.statistic = ReportStatistic::None;
    for j in &mut f.junctions {
        let i = r.node_idx(&j.id)?;
        j.demands = vec![Demand { base: r.full_demand.get(period, i)?, ..Default::default() }];
        j.source = None;
    }
    for t in &mut f.tanks {
        t.init_level = (node(&t.id, NodeParameter::Head)? - t.elevation).clamp(t.min_level, t.max_level);
        t.source = None;
    }
    for x in &mut f.reservoirs {
        x.head = node(&x.id, NodeParameter::Head)?;
        x.head_pattern.clear();
        x.source = None;
    }
    for p in f.pipes.iter_mut().filter(|p| p.status != PipeStatus::CheckValve) {
        p.status = if link(&p.id)?.0 > 0.0 { PipeStatus::Open } else { PipeStatus::Closed };
    }
    for p in &mut f.pumps {
        let (status, speed) = link(&p.id)?;
        p.status = if status > 0.0 { PumpStatus::Open } else { PumpStatus::Closed };
        p.speed = Some(if status > 0.0 { speed } else { 1.0 });
        p.speed_pattern.clear();
        p.price_pattern.clear();
    }
    for v in f.valves.iter_mut().filter(|v| v.status == ValveStatus::None && v.curve.is_empty()) {
        v.setting = link(&v.id)?.1;
    }
    Some(f)
}

/// A node with a fixed head can be reached from `start` without passing a pump.
fn reaches_storage(f: &EpanetModel, start: &str) -> bool {
    let fixed: HashSet<&str> = f.tanks.iter().map(|t| t.id.as_str()).chain(f.reservoirs.iter().map(|r| r.id.as_str())).collect();
    let closed: HashSet<&str> = f.pipes.iter().filter(|p| p.status == PipeStatus::Closed).map(|p| p.id.as_str()).collect();
    let pumps: HashSet<&str> = f.pumps.iter().map(|p| p.id.as_str()).collect();
    let mut at: HashMap<&str, Vec<&str>> = HashMap::new();
    for l in f.links().filter(|l| !closed.contains(l.id) && !pumps.contains(l.id)) {
        at.entry(l.start).or_default().push(l.end);
        at.entry(l.end).or_default().push(l.start);
    }
    let (mut seen, mut open) = (HashSet::from([start]), vec![start]);
    while let Some(n) = open.pop() {
        if fixed.contains(n) {
            return true;
        }
        open.extend(at.get(n).into_iter().flatten().copied().filter(|n| seen.insert(*n)));
    }
    false
}

/// Head that the network asks for at each flow through the pump. The first flow is the one at the operating point: the
/// curve is only returned when it goes through that point.
pub fn system_curve(
    m: &EpanetModel, r: &EpanetResults, pump: &str, period: usize, flows: &[f64], job: &Job,
) -> Result<Vec<(f64, f64)>, String> {
    let p = m.pumps.iter().find(|p| p.id == pump).ok_or("The pump is not part of the simulated network.")?;
    let (q0, h0) = duty(r, p, period).ok_or("The pump is off at this time.")?;
    let mut f = frozen(m, r, p, period).ok_or("The results of this period are not complete.")?;
    let fixed_flow = f.hydraulics.demand_model == DemandModel::Dda && f.junctions.iter().all(|j| j.emitter.is_none());
    for (end, side) in [(&p.end, "behind"), (&p.start, "before")] {
        if fixed_flow && !reaches_storage(&f, end) {
            return Err(format!(
                "No tank or reservoir is connected {side} this pump, so the demand alone fixes its flow. There is no system curve."
            ));
        }
    }
    let mut out = Vec::with_capacity(flows.len() + 1);
    for (i, q) in std::iter::once(&q0).chain(flows).enumerate() {
        if job.is_cancelled() {
            return Err("Stopped.".into());
        }
        job.set_progress(i as f64 / (flows.len() + 1) as f64);
        // The pump becomes a withdrawal on one side and a supply on the other.
        for (id, sign) in [(&p.start, 1.0), (&p.end, -1.0)] {
            if let Some(j) = f.junctions.iter_mut().find(|j| j.id == *id) {
                j.demands.truncate(1);
                j.demands.push(Demand { base: sign * q, ..Default::default() });
            }
        }
        let run = EpanetEngine::run_job(&f, job).map_err(|e| format!("The network without the pump cannot be computed: {e}"))?;
        let head = |id: &str| run.node_value(id, NodeParameter::Head, 0);
        let h = head(&p.end).zip(head(&p.start)).map(|(a, b)| a - b).ok_or("The network without the pump gave no result.")?;
        if i == 0 && (h - h0).abs() > (0.02 * h0.abs()).max(0.1 / m.hydraulics.flow_units.meters_per_length()) {
            return Err("Valves or other pumps react to this pump, so a single system curve would mislead.".into());
        }
        out.push((*q, h));
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    Ok(out)
}

/// Inputs of a system curve that runs in the background.
pub struct Request {
    pub model: Arc<EpanetModel>,
    pub results: Arc<EpanetResults>,
    pub pump: String,
    pub period: usize,
    pub flows: Vec<f64>,
}

impl Request {
    pub fn run(&self, job: &Job) -> Result<Vec<(f64, f64)>, String> {
        system_curve(&self.model, &self.results, &self.pump, self.period, &self.flows, job)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Document;
    use crate::results::view_tests::simulated;

    fn parts(doc: &Document, pump: &str) -> (Arc<EpanetModel>, Arc<EpanetResults>, Pump) {
        let m = Arc::clone(doc.epanet().unwrap());
        let p = m.pumps.iter().find(|p| p.id == pump).unwrap().clone();
        (m, Arc::clone(doc.epanet_results().unwrap()), p)
    }

    #[test]
    fn one_point_curves_follow_the_rule_of_the_engine() {
        let c = fit((0.0, 1.33334 * 60.0), (100.0, 60.0), (200.0, 0.0)).unwrap();
        assert!((c.head(0.0, 1.0) - 80.0004).abs() < 1e-9 && (c.head(100.0, 1.0) - 60.0).abs() < 1e-9);
        assert!((c.greatest_flow(1.0).unwrap() - 200.0).abs() < 1e-6);
        // Affinity: at half speed a quarter of the head at half the flow.
        assert!((c.head(50.0, 0.5) - 15.0).abs() < 1e-9 && (c.greatest_flow(0.5).unwrap() - 100.0).abs() < 1e-6);
        assert_eq!(fit((0.0, 50.0), (10.0, 60.0), (20.0, 0.0)), None);
        let t = HeadCurve::Points(vec![(0.0, 50.0), (10.0, 40.0), (20.0, 20.0)]);
        assert_eq!([0.0, 5.0, 15.0, 25.0].map(|q| t.head(q, 1.0)), [50.0, 45.0, 30.0, 10.0]);
        assert_eq!(t.greatest_flow(1.0), Some(30.0));
    }

    #[test]
    fn the_operating_point_lies_on_the_curve() {
        for (sample, pump) in [("Net1", "9"), ("EPANET showcase", "PU1"), ("Net3", "335"), ("Net3", "10")] {
            let doc = simulated(sample);
            let pumps = &doc.epanet().unwrap().pumps;
            let Some(p) = pumps.iter().find(|p| p.id == pump).or(pumps.first()).cloned() else {
                panic!("{sample} has no pump")
            };
            let (m, r, p) = parts(&doc, &p.id);
            let curve = HeadCurve::of(&m, &p).unwrap();
            let mut running = 0;
            for period in 0..r.periods() {
                let Some((q, h)) = duty(&r, &p, period) else { continue };
                let speed = r.setting.get(period, r.link_idx(&p.id).unwrap()).unwrap();
                let found = curve.head(q, speed);
                assert!((found - h).abs() < 0.01 * h.abs() + 0.02, "{sample} {pump} {period}: {q} {h} {found}");
                running += 1;
            }
            assert!(running > 0, "{sample}");
        }
    }

    #[test]
    fn the_system_curve_goes_through_the_operating_point() {
        let doc = simulated("Net1");
        let (m, r, p) = parts(&doc, "9");
        let (q, h) = duty(&r, &p, 3).unwrap();
        let flows: Vec<f64> = (0..=6).map(|i| f64::from(i) * q / 4.0).collect();
        let c = system_curve(&m, &r, "9", 3, &flows, &Job::default()).unwrap();
        assert_eq!(c.len(), 8);
        let at = c.iter().find(|p| p.0 == q).unwrap();
        assert!((at.1 - h).abs() < 0.05, "{at:?} {h}");
        // More flow needs more head.
        assert!(c.windows(2).all(|w| w[0].1 < w[1].1 + 1e-6), "{c:?}");
        // Off while the tank is full.
        let off = (0..r.periods()).find(|i| duty(&r, &p, *i).is_none()).unwrap();
        assert_eq!(system_curve(&m, &r, "9", off, &flows, &Job::default()).unwrap_err(), "The pump is off at this time.");
    }

    #[test]
    fn a_pump_into_a_network_without_storage_has_no_system_curve() {
        let doc = simulated("Net1");
        let mut m = EpanetModel::clone(doc.epanet().unwrap());
        m.tanks.clear();
        m.pipes.retain(|p| p.start != "2" && p.end != "2");
        m.controls.clear();
        let r = EpanetEngine::run(&m).unwrap();
        let e = system_curve(&m, &r, "9", 0, &[100.0], &Job::default()).unwrap_err();
        assert!(e.contains("No tank or reservoir is connected behind"), "{e}");
    }

    #[test]
    fn efficiency_is_the_one_of_the_energy_report() {
        let doc = simulated("Net3");
        for e in &doc.epanet_results().unwrap().energy {
            assert!((0.0..=100.0).contains(&e.efficiency_pct));
        }
        let mut m = EpanetModel::clone(doc.epanet().unwrap());
        m.curves.push(uyuflow_core::epanet::model::Curve {
            id: "eff".into(), kind: uyuflow_core::epanet::model::CurveType::Efficiency, comment: String::new(),
            points: [(0.0, 20.0), (1000.0, 60.0), (3000.0, 80.0), (20000.0, 50.0)].map(|(x, y)| uyuflow_core::geometry::Point2::new(x, y)).into(),
        });
        let p = m.pumps.iter_mut().find(|p| p.id == "10").unwrap();
        p.efficiency_curve = "eff".into();
        let p = p.clone();
        let r = EpanetEngine::run(&m).unwrap();
        let summary = r.energy.iter().find(|e| e.pump == "10").unwrap();
        // The mean over the running time lies between the values at the report times.
        let at: Vec<f64> = (0..r.periods()).filter_map(|i| duty(&r, &p, i)).map(|d| efficiency(&m, &p, d.0, 1.0).unwrap()).collect();
        let (lo, hi) = uyuflow_core::series::finite_range(at).unwrap();
        assert!((lo - 1.0..=hi + 1.0).contains(&summary.efficiency_pct), "{lo} {hi} {}", summary.efficiency_pct);
    }
}
