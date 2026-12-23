//! Pressure-driven supply, break scenarios and resilience indices.

use std::collections::HashSet;
use std::fmt::Write as _;

use super::fire_flow::{Limit, MissingCriteria, cancelled, sweep};
use super::graph::{Graph, UNREACHED};
use super::standards::Criterion;
use super::trace::{columns, controlled, one_way};
use crate::cancel::Job;
use crate::epanet::engine::{HydraulicSession, error_text};
use crate::epanet::model::{DemandModel, EpanetModel, Junction, Pipe, PipeStatus};
use crate::epanet::results::{EpanetResults, SimulationError};
use crate::geometry::Point2;
use crate::series::{Series, format_clock};
use crate::util::{csv_field, fmt_trim};

/// Pressure-demand relation of Wagner: nothing below `minimum`, everything above `required`, and
/// `((p - minimum) / (required - minimum)) ^ exponent` in between. Pressures in project units.
#[derive(Debug, Clone, PartialEq)]
pub struct PressureDemand {
    pub minimum: f64,
    pub required: Limit,
    pub exponent: f64,
}

impl PressureDemand {
    /// The project's own settings when it is pressure-driven, otherwise the minimum operating
    /// pressure of the design basis with an exponent of 0.5 (orifice flow).
    pub fn for_model(m: &EpanetModel) -> Result<Self, MissingCriteria> {
        let h = &m.hydraulics;
        if h.demand_model == DemandModel::Pda {
            let required = Limit::engineer(h.required_pressure, "pressure-driven demand settings of the project");
            return Ok(Self { minimum: h.minimum_pressure, required, exponent: h.pressure_exponent });
        }
        let required = Limit::from_design(m, Criterion::MinPressure)
            .ok_or_else(|| MissingCriteria(vec![Criterion::MinPressure]))?;
        Ok(Self { minimum: 0.0, required, exponent: 0.5 })
    }
}

/// Supply of one junction over the simulation.
#[derive(Debug, Clone, PartialEq)]
pub struct NodeSupply {
    pub id: String,
    /// Delivered over required volume (over required flow in a steady state).
    pub satisfaction: f64,
    /// Lowest momentary satisfaction and its time.
    pub worst: (f64, i64),
    /// Lowest pressure while the junction has demand, and its time.
    pub lowest_pressure: (f64, i64),
    /// Undelivered volume; `None` for a steady state, which has no volumes.
    pub deficit: Option<f64>,
}

/// Supply of the consumers over one simulation. Times are the solver's own steps, not only the
/// reporting periods, so volumes are exact for the computed flows.
#[derive(Debug, Clone, PartialEq)]
pub struct Supply {
    pub times: Vec<i64>,
    /// Seconds for which each solution holds; 0 for the last one.
    pub steps: Vec<i64>,
    /// Delivered over required flow of the whole network at each time; 1 without demand.
    pub system: Vec<f64>,
    /// Junctions that have demand at some time.
    pub nodes: Vec<NodeSupply>,
    /// Momentary satisfaction, one row per time and one column per entry of `nodes`.
    pub over_time: Series,
    pub satisfaction: f64,
    pub required_volume: Option<f64>,
    pub delivered_volume: Option<f64>,
    pub volume_unit: &'static str,
    pub pressure_unit: &'static str,
    /// Solver warnings with their time. Values at an unbalanced time are not reliable.
    pub warnings: Vec<String>,
    pub unbalanced: Vec<i64>,
}

impl Supply {
    pub fn deficit_volume(&self) -> Option<f64> {
        Some(self.required_volume? - self.delivered_volume?)
    }

    pub fn to_csv(&self) -> String {
        let mut s = format!(
            "Node,Satisfaction (%),Lowest satisfaction (%),At,Lowest pressure ({}),At,Deficit ({})\n",
            self.pressure_unit, self.volume_unit
        );
        for n in &self.nodes {
            let _ = writeln!(
                s, "{},{},{},{},{},{},{}", csv_field(&n.id), fmt_trim(100.0 * n.satisfaction, 2),
                fmt_trim(100.0 * n.worst.0, 2), format_clock(n.worst.1), fmt_trim(n.lowest_pressure.0, 3),
                format_clock(n.lowest_pressure.1), n.deficit.map_or(String::new(), |d| fmt_trim(d, 3))
            );
        }
        s
    }
}

/// Pressure-driven simulation over the project's duration.
pub fn pressure_driven(m: &EpanetModel, p: &PressureDemand, job: &Job) -> Result<Supply, SimulationError> {
    let supply = follow(&mut open(m, Some(p))?, m, true, job)?;
    job.set_progress(1.0);
    Ok(supply)
}

/// The same network solved with fixed and with pressure-driven demand.
#[derive(Debug, Clone, PartialEq)]
pub struct Comparison {
    pub demand_driven: Supply,
    pub pressure_driven: Supply,
}

impl Comparison {
    /// Junctions where the demand-driven model invents water: it delivers the full demand although
    /// the pressure-driven one does not. Pairs of lowest pressures (demand, pressure driven) and
    /// the pressure-driven satisfaction.
    pub fn deficient(&self) -> Vec<(&str, (f64, f64), f64)> {
        self.demand_driven.nodes.iter().zip(&self.pressure_driven.nodes)
            .filter(|(_, p)| p.worst.0 < 0.999)
            .map(|(d, p)| (d.id.as_str(), (d.lowest_pressure.0, p.lowest_pressure.0), p.satisfaction))
            .collect()
    }
}

pub fn compare(m: &EpanetModel, p: &PressureDemand, job: &Job) -> Result<Comparison, SimulationError> {
    let demand_driven = follow(&mut open(m, None)?, m, true, job)?;
    job.set_progress(0.5);
    let pressure_driven = follow(&mut open(m, Some(p))?, m, true, job)?;
    job.set_progress(1.0);
    Ok(Comparison { demand_driven, pressure_driven })
}

/// `None` opens the network with demand-driven analysis.
fn open(m: &EpanetModel, p: Option<&PressureDemand>) -> Result<HydraulicSession, SimulationError> {
    let mut s = HydraulicSession::open(m)?;
    match p {
        Some(p) => s.set_demand_model(DemandModel::Pda, p.minimum, p.required.value, p.exponent)?,
        None => s.set_demand_model(DemandModel::Dda, 0.0, 0.0, 0.5)?,
    }
    Ok(s)
}

/// Runs the open network from 0:00 to the project's duration.
fn follow(s: &mut HydraulicSession, m: &EpanetModel, keep_rows: bool, job: &Job) -> Result<Supply, SimulationError> {
    struct Tally {
        col: usize,
        required: f64,
        delivered: f64,
        /// Flows of the current solution.
        now: (f64, f64),
        worst: (f64, i64),
        lowest: (f64, i64),
    }
    let mut tally: Vec<Tally> = m.junctions.iter()
        .filter(|j| j.demands.iter().any(|d| d.base != 0.0))
        .filter_map(|j| s.node(&j.id))
        .map(|col| Tally {
            col, required: 0.0, delivered: 0.0, now: (0.0, 0.0), worst: (1.0, 0), lowest: (f64::INFINITY, 0),
        })
        .collect();
    let h = &m.hydraulics;
    let mut out = Supply {
        times: Vec::new(), steps: Vec::new(), system: Vec::new(), nodes: Vec::new(),
        over_time: Series::new(tally.len()), satisfaction: 1.0, required_volume: None, delivered_volume: None,
        volume_unit: h.flow_units.volume_label(), pressure_unit: h.pressure_unit().label(),
        warnings: Vec::new(), unbalanced: Vec::new(),
    };
    let duration = m.times.duration.max(0);
    let mut row = vec![1.0; tally.len()];
    s.init()?;
    loop {
        if job.is_cancelled() {
            return Err(cancelled());
        }
        let r = s.solve()?;
        if r.warning != 0 {
            out.warnings.push(format!("At {}: {}", format_clock(r.time), error_text(r.warning)));
        }
        if r.unbalanced() {
            out.unbalanced.push(r.time);
        }
        let mut sum = (0.0, 0.0);
        for (t, cell) in tally.iter_mut().zip(&mut row) {
            // Negative demands are inflows; they cannot be undersupplied.
            let required = s.full_demand(t.col).max(0.0);
            let delivered = (required - s.demand_deficit(t.col)).clamp(0.0, required);
            t.now = (required, delivered);
            sum = (sum.0 + required, sum.1 + delivered);
            *cell = if required > 0.0 { delivered / required } else { 1.0 };
            if required > 0.0 {
                if *cell < t.worst.0 {
                    t.worst = (*cell, r.time);
                }
                let p = s.pressure(t.col);
                if p < t.lowest.0 {
                    t.lowest = (p, r.time);
                }
            }
        }
        let step = s.advance()?;
        // A steady state has no volumes; its flows are weighted equally.
        let weight = if duration == 0 { 1.0 } else { step as f64 };
        for t in &mut tally {
            t.required += t.now.0 * weight;
            t.delivered += t.now.1 * weight;
        }
        out.times.push(r.time);
        out.steps.push(step);
        out.system.push(if sum.0 > 0.0 { sum.1 / sum.0 } else { 1.0 });
        if keep_rows {
            out.over_time.push_row(&row);
        }
        if step <= 0 {
            if r.time < duration {
                return Err(SimulationError::new(1, format!(
                    "The simulation stops at {} because the hydraulics do not balance.", format_clock(r.time)
                )));
            }
            break;
        }
    }
    let volume = {
        // Litres per second times seconds, in project volume units.
        let per_m3 = h.flow_units.meters_per_length().powi(3);
        move |q: f64| (duration > 0).then(|| h.flow_units.to_lps(q) / 1000.0 / per_m3)
    };
    let ratio = |delivered: f64, required: f64| if required > 0.0 { delivered / required } else { 1.0 };
    let total = tally.iter().fold((0.0, 0.0), |a, t| (a.0 + t.required, a.1 + t.delivered));
    out.satisfaction = ratio(total.1, total.0);
    (out.required_volume, out.delivered_volume) = (volume(total.0), volume(total.1));
    out.nodes = tally.into_iter().map(|t| NodeSupply {
        id: s.node_ids[t.col].clone(),
        satisfaction: ratio(t.delivered, t.required),
        worst: t.worst,
        lowest_pressure: t.lowest,
        deficit: volume(t.required - t.delivered),
    }).collect();
    Ok(out)
}

/// What closing a set of links does to the consumers.
#[derive(Debug, Clone, PartialEq)]
pub struct BreakOutcome {
    pub satisfaction: f64,
    /// Lowest momentary satisfaction of the whole network and its time.
    pub worst: (f64, i64),
    pub deficit_volume: Option<f64>,
    /// Loss of satisfaction against the intact network, 0..1.
    pub loss: f64,
    /// Junctions that get at least 1 % less than in the intact network, with their satisfaction.
    pub affected: Vec<(String, f64)>,
    /// Times without a balanced solution: the outcome is then only indicative.
    pub unbalanced: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BreakResult {
    /// Links closed together from the start of the simulation.
    pub links: Vec<String>,
    /// The error tells why the scenario has no solution.
    pub outcome: Result<BreakOutcome, String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BreakReport {
    pub intact: Supply,
    /// In the order of the scenarios.
    pub scenarios: Vec<BreakResult>,
}

impl BreakReport {
    /// Most harmful first; scenarios without a solution come last.
    pub fn ranked(&self) -> Vec<&BreakResult> {
        let mut v: Vec<&BreakResult> = self.scenarios.iter().collect();
        let loss = |r: &BreakResult| r.outcome.as_ref().map_or(f64::NEG_INFINITY, |o| o.loss);
        v.sort_by(|a, b| loss(b).total_cmp(&loss(a)));
        v
    }

    pub fn to_csv(&self) -> String {
        let mut s = format!(
            "Closed links,Satisfaction (%),Loss (%),Lowest satisfaction (%),At,Deficit ({}),Affected nodes,Remarks\n",
            self.intact.volume_unit
        );
        for r in self.ranked() {
            let links = csv_field(&r.links.join(" "));
            let _ = match &r.outcome {
                Ok(o) => writeln!(
                    s, "{links},{},{},{},{},{},{},{}", fmt_trim(100.0 * o.satisfaction, 2), fmt_trim(100.0 * o.loss, 2),
                    fmt_trim(100.0 * o.worst.0, 2), format_clock(o.worst.1),
                    o.deficit_volume.map_or(String::new(), |d| fmt_trim(d, 3)), o.affected.len(),
                    if o.unbalanced.is_empty() { "" } else { "Unbalanced solution" }
                ),
                Err(e) => writeln!(s, "{links},,,,,,,{}", csv_field(&format!("Not solved: {e}"))),
            };
        }
        s
    }
}

/// One scenario for every pipe that is not already closed.
pub fn single_pipe_breaks(m: &EpanetModel) -> Vec<Vec<String>> {
    m.pipes.iter().filter(|p| p.status != PipeStatus::Closed).map(|p| vec![p.id.clone()]).collect()
}

/// Simulates every scenario with pressure-driven demand on a bounded number of threads.
pub fn break_scenarios(
    m: &EpanetModel, p: &PressureDemand, scenarios: &[Vec<String>], threads: Option<usize>, job: &Job,
) -> Result<BreakReport, SimulationError> {
    let g = Graph::epanet(m);
    let mut links = Vec::with_capacity(scenarios.len());
    for s in scenarios {
        let of = |id: &String| {
            g.link(id).ok_or_else(|| SimulationError::new(204, format!("Link \"{id}\" does not exist in the network.")))
        };
        links.push(s.iter().map(of).collect::<Result<Vec<usize>, _>>()?);
    }
    let intact = follow(&mut open(m, Some(p))?, m, false, job)?;
    // The solver would reopen these links itself, so they are cut instead of closed.
    let controlled = controlled(m);
    let closable: Vec<bool> = (0..g.links.len())
        .map(|l| m.pipes.get(l).is_some_and(|p| p.status != PipeStatus::CheckValve && !controlled.contains(p.id.as_str())))
        .collect();
    let results = sweep(threads, scenarios.len(), job, || open(m, Some(p)), |s, i| {
        let set = &links[i];
        let run = if set.iter().all(|&l| closable[l]) {
            for &l in set {
                s.set_initially_open(l, false)?;
            }
            let run = follow(s, m, false, job);
            for &l in set {
                s.set_initially_open(l, m.pipes[l].status == PipeStatus::Open)?;
            }
            run
        } else {
            open(&cut(m, set), Some(p)).and_then(|mut s| follow(&mut s, m, false, job))
        };
        let outcome = match run {
            Err(e) if e.is_cancelled() => return Err(e),
            Err(e) => Err(e.message),
            Ok(r) => Ok(outcome(&intact, &r)),
        };
        Ok(BreakResult { links: scenarios[i].clone(), outcome })
    })?;
    Ok(BreakReport { intact, scenarios: results })
}

fn outcome(intact: &Supply, r: &Supply) -> BreakOutcome {
    let worst = (0..r.times.len()).min_by(|&a, &b| r.system[a].total_cmp(&r.system[b]));
    BreakOutcome {
        satisfaction: r.satisfaction,
        worst: worst.map_or((1.0, 0), |i| (r.system[i], r.times[i])),
        deficit_volume: r.deficit_volume(),
        loss: intact.satisfaction - r.satisfaction,
        affected: intact.nodes.iter().zip(&r.nodes)
            .filter(|(a, b)| a.satisfaction - b.satisfaction >= 0.01)
            .map(|(_, b)| (b.id.clone(), b.satisfaction)).collect(),
        unbalanced: r.unbalanced.clone(),
    }
}

/// Copy of the network in which the given links end at a new, unused junction, so that no control,
/// rule or check valve can make water pass them.
fn cut(m: &EpanetModel, links: &[usize]) -> EpanetModel {
    let mut c = m.clone();
    let nodes: HashSet<&str> = m.nodes().map(|n| n.id).collect();
    let pipes: HashSet<&str> = m.links().map(|l| l.id).collect();
    let mut n = 0;
    let mut fresh = |used: &HashSet<&str>| loop {
        n += 1;
        let id = format!("CUT{n}");
        if !used.contains(id.as_str()) {
            return id;
        }
    };
    let elevation = |id: &str| m.node(id).map_or(0.0, |v| v.elevation);
    for &l in links {
        let (np, nu) = (m.pipes.len(), m.pumps.len());
        let end = match l {
            l if l < np => &mut c.pipes[l].end,
            l if l < np + nu => &mut c.pumps[l - np].end,
            l => &mut c.valves[l - np - nu].end,
        };
        let (a, b) = (fresh(&nodes), fresh(&nodes));
        let far = std::mem::replace(end, a.clone());
        let z = elevation(&far);
        c.junctions.push(Junction::new(a, Point2::default(), z));
        c.junctions.push(Junction::new(b.clone(), Point2::default(), z));
        // Keeps the far node connected to something, which the solver demands of every junction.
        c.pipes.push(Pipe { id: fresh(&pipes), start: b, end: far, length: 1.0, ..Pipe::default() });
    }
    c
}

/// Resilience of the network at one reporting period. Both indices compare the power left at the
/// consumers with the power that could be dissipated; 1 is the best possible value and a negative
/// one means that the required pressure is missed on balance.
#[derive(Debug, Clone, PartialEq)]
pub struct Resilience {
    pub time: i64,
    /// Todini (2000).
    pub todini: Option<f64>,
    /// Network resilience of Prasad and Park (2004), which also rewards uniform pipe diameters.
    pub network: Option<f64>,
    /// Why there is no index.
    pub note: Option<&'static str>,
}

/// Indices for every reporting period of `r`. `required` is the pressure consumers need, in the
/// project's pressure unit.
///
/// `I = Σ(q·p − q*·p*) / (Σ Q·H + Σ Qp·Hp − Σ (q + e)·z − Σ q*·p*)` with the delivered and required
/// demand `q`, `q*` of consumers, their pressure head `p` and required pressure head `p*`, the
/// ground level `z`, emitter and leakage flow `e`, the net outflow `Q` and head `H` of reservoirs
/// and tanks (a filling tank counts negative) and the flow and head gain of pumps. With fixed
/// demand and no leakage this is Todini's formula; written with pressures it also stays independent
/// of the height datum when demand is not fully met. Prasad and Park multiply each node's surplus
/// by `ΣD / (n·max D)` of its `n` pipes.
pub fn resilience(m: &EpanetModel, r: &EpanetResults, required: f64) -> Result<Vec<Resilience>, String> {
    let g = Graph::epanet(m);
    let h = &m.hydraulics;
    if !(h.specific_gravity > 0.0 && required.is_finite()) {
        return Err("The specific gravity or the required pressure is not a usable number.".into());
    }
    if [&r.full_demand, &r.demand_deficit, &r.status].iter().any(|s| s.rows() != r.periods()) {
        return Err("The results hold a statistic instead of a time series. Set the report statistic to None.".into());
    }
    let wanted = h.pressure_unit().to_meters(required) / h.specific_gravity / h.flow_units.meters_per_length();
    let node = columns(&g.nodes, |id| r.node_idx(id))?;
    let link = columns(&g.links, |id| r.link_idx(id))?;
    let one_way = one_way(m);
    let nj = m.junctions.len();
    let uniformity: Vec<f64> = (0..nj).map(|n| {
        let d = g.neighbors(n).iter().filter_map(|&(l, _)| m.pipes.get(l)).map(|p| p.diameter);
        let (n, sum, max) = d.fold((0.0, 0.0, 0.0f64), |a, d| (a.0 + 1.0, a.1 + d, a.2.max(d)));
        if max > 0.0 { sum / (n * max) } else { 1.0 }
    }).collect();
    let pumps = m.pipes.len()..m.pipes.len() + m.pumps.len();

    Ok(r.times.iter().enumerate().map(|(t, &time)| {
        let (heads, demand, status, flow) = (r.head.row(t), r.demand.row(t), r.status.row(t), r.flow.row(t));
        let (full, deficit) = (r.full_demand.row(t), r.demand_deficit.row(t));
        let supplied = g.reach(nj..g.nodes.len(), |l, from, _| {
            status[link[l]] > 0.5 && (!one_way[l] || g.ends[l].is_some_and(|(a, _)| a == from))
        });
        let mut power: f64 = (nj..g.nodes.len()).map(|n| -demand[node[n]] * heads[node[n]]).sum();
        for l in pumps.clone() {
            if let Some((a, b)) = g.ends[l] {
                power += flow[link[l]] * (heads[node[b]] - heads[node[a]]);
            }
        }
        let (mut left, mut weighted, mut needed, mut consumers, mut cut_off) = (0.0, 0.0, 0.0, false, false);
        for (n, j) in m.junctions.iter().enumerate() {
            let (i, q) = (node[n], full[node[n]]);
            let pressure = heads[i] - j.elevation;
            if q > 0.0 {
                consumers = true;
                cut_off |= supplied[n] == UNREACHED;
                let surplus = (q - deficit[i]) * pressure - q * wanted;
                left += surplus;
                weighted += uniformity[n] * surplus;
                needed += q * wanted;
                power -= demand[i] * j.elevation;
            } else {
                // An inflow is a source at the head of its node; emitters and leaks end at ground level.
                power -= q * heads[i] + (demand[i] - q) * j.elevation;
            }
        }
        let available = power - needed;
        let note = if !consumers {
            Some("There is no demand at this time.")
        } else if cut_off {
            Some("Closed links cut some consumers off from every source.")
        } else if available <= 0.0 {
            Some("The sources do not have the power that the consumers require.")
        } else {
            None
        };
        let index = |v: f64| note.is_none().then(|| v / available);
        Resilience { time, todini: index(left), network: index(weighted), note }
    }).collect())
}

/// The required pressure of the design basis for [`resilience`], in project units.
pub fn required_pressure(m: &EpanetModel) -> Result<Limit, MissingCriteria> {
    PressureDemand::for_model(m).map(|p| p.required)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::graph::fixtures::{junction, pipe, sample, water};
    use crate::epanet::engine::EpanetEngine;
    use crate::epanet::model::{Curve, CurveType, Pump, Reservoir};
    use crate::units::PressureUnit;

    fn pda(required: f64) -> PressureDemand {
        PressureDemand { minimum: 0.0, required: Limit::engineer(required, "test"), exponent: 0.5 }
    }

    /// Reservoir at 50 m, junction J at 10 m with 20 L/s behind a DN 200 and a DN 100 main.
    fn twin() -> EpanetModel {
        let mut m = water();
        m.reservoirs.push(Reservoir::new("R", Point2::default(), 50.0));
        m.junctions.push(junction("J", 0.0, 0.0, 10.0, 20.0));
        m.pipes = vec![pipe("P1", "R", "J", 1000.0, 200.0), pipe("P2", "R", "J", 1000.0, 100.0)];
        m
    }

    #[test]
    fn indices_of_a_single_node_match_the_formulas() {
        let m = twin();
        let r = EpanetEngine::run(&m).unwrap();
        let h = r.head.get(0, 0).unwrap();
        let i = &resilience(&m, &r, 20.0).unwrap()[0];
        // (h - h*) / (H - h*) with h* = 10 + 20 m; C = (200 + 100) / (2 * 200).
        let todini = (h - 30.0) / 20.0;
        assert!(h < 48.0 && (i.todini.unwrap() - todini).abs() < 1e-3, "{i:?} {h}");
        assert!((i.network.unwrap() - 0.75 * todini).abs() < 1e-3);
        // 45 m can never be reached from a 50 m reservoir at 10 m elevation.
        let i = &resilience(&m, &r, 45.0).unwrap()[0];
        assert_eq!((i.todini, i.note.is_some()), (None, true));
    }

    #[test]
    fn units_specific_gravity_and_datum_do_not_change_the_index() {
        let mut m = twin();
        m.junctions[0].emitter = Some(0.4);
        m.hydraulics.demand_model = DemandModel::Pda;
        m.hydraulics.required_pressure = 38.0;
        let of = |m: &EpanetModel, p: f64| {
            resilience(m, &EpanetEngine::run(m).unwrap(), p).unwrap()[0].todini.unwrap()
        };
        let base = of(&m, 20.0);
        let mut high = m.clone();
        high.reservoirs[0].head += 900.0;
        high.junctions[0].elevation += 900.0;
        assert!((of(&high, 20.0) - base).abs() < 2e-3, "{base}");
        let mut bar = m.clone();
        bar.hydraulics.pressure_units = Some(PressureUnit::Bar);
        let k = PressureUnit::Bar.from_meters(1.0);
        bar.hydraulics.required_pressure = 38.0 * k;
        assert!((of(&bar, 20.0 * k) - base).abs() < 2e-3, "{base} {}", of(&bar, 20.0 * k));
    }

    #[test]
    fn pump_power_counts_as_supply() {
        let mut m = water();
        m.reservoirs.push(Reservoir::new("R", Point2::default(), 0.0));
        m.junctions = vec![junction("A", 0.0, 0.0, 0.0, 0.0), junction("B", 0.0, 0.0, 5.0, 30.0)];
        let points = vec![Point2::new(30.0, 40.0)];
        m.curves.push(Curve { id: "C".into(), kind: CurveType::Pump, comment: String::new(), points });
        m.pumps.push(Pump { id: "PU".into(), start: "R".into(), end: "A".into(), head_curve: "C".into(), ..Pump::default() });
        m.pipes.push(pipe("P", "A", "B", 2000.0, 200.0));
        let r = EpanetEngine::run(&m).unwrap();
        let (a, b) = (r.head.get(0, 0).unwrap(), r.head.get(0, 1).unwrap());
        assert!((a - 40.0).abs() < 0.05, "the pump works at its design point: {a}");
        let i = resilience(&m, &r, 10.0).unwrap()[0].todini.unwrap();
        assert!((i - (b - 15.0) / (a - 15.0)).abs() < 1e-3, "{i}");
    }

    #[test]
    fn deficit_follows_the_wagner_relation_and_adds_up_to_a_volume() {
        let mut m = twin();
        m.pipes.truncate(1);
        m.pipes[0].diameter = 125.0;
        m.times.duration = 2 * 3600;
        let c = compare(&m, &pda(30.0), &Job::default()).unwrap();
        let (n, d) = (&c.pressure_driven.nodes[0], &c.demand_driven);
        let expected = (n.lowest_pressure.0 / 30.0).sqrt();
        assert!(n.satisfaction < 0.95 && (n.satisfaction - expected).abs() < 1e-3, "{n:?}");
        assert!((n.deficit.unwrap() - (1.0 - n.satisfaction) * 144.0).abs() < 1e-6);
        assert!((c.pressure_driven.required_volume.unwrap() - 144.0).abs() < 1e-6);
        assert_eq!(c.pressure_driven.steps.iter().sum::<i64>(), 7200);
        // The demand-driven model delivers everything, at a pressure far below.
        assert_eq!((d.satisfaction, c.deficient().len()), (1.0, 1));
        assert!(d.nodes[0].lowest_pressure.0 < n.lowest_pressure.0);
    }

    #[test]
    fn supply_agrees_with_an_ordinary_pressure_driven_run() {
        let mut m = sample("Net1");
        m.hydraulics.demand_model = DemandModel::Pda;
        (m.hydraulics.minimum_pressure, m.hydraulics.required_pressure) = (0.0, 125.0);
        m.hydraulics.pressure_exponent = 0.5;
        let s = pressure_driven(&m, &PressureDemand::for_model(&m).unwrap(), &Job::default()).unwrap();
        let r = EpanetEngine::run(&m).unwrap();
        let mut compared = 0;
        for (p, t) in r.times.iter().enumerate() {
            let row = s.times.iter().position(|x| x == t).unwrap();
            for (c, n) in s.nodes.iter().enumerate() {
                let i = r.node_idx(&n.id).unwrap();
                let (full, deficit) = (r.full_demand.get(p, i).unwrap(), r.demand_deficit.get(p, i).unwrap());
                assert!((s.over_time.get(row, c).unwrap() - (1.0 - deficit / full)).abs() < 1e-3, "{} at {t}", n.id);
                compared += usize::from(deficit > 1.0);
            }
        }
        assert!(compared > 50, "{compared}");
        assert!(s.satisfaction < 0.99 && s.system.iter().all(|v| (0.0..=1.0).contains(v)));
    }

    #[test]
    fn closed_pipes_stay_closed_whatever_reopens_them() {
        let mut m = twin();
        m.times.duration = 4 * 3600;
        m.junctions.push(junction("Uç", 0.0, 0.0, 10.0, 5.0));
        m.pipes.push(Pipe { status: PipeStatus::CheckValve, ..pipe("CV", "J", "Uç", 100.0, 150.0) });
        m.controls.push("LINK P1 OPEN AT TIME 1".into());
        let sets: Vec<Vec<String>> = [&["P1"][..], &["P2"], &["CV"], &["P1", "P2"]]
            .iter().map(|s| s.iter().map(|x| (*x).to_owned()).collect()).collect();
        let r = break_scenarios(&m, &pda(20.0), &sets, Some(2), &Job::default()).unwrap();
        let of = |i: usize| r.scenarios[i].outcome.as_ref().unwrap();
        assert!(r.intact.satisfaction > 0.999);
        // DN 100 alone cannot carry 25 L/s over 1 km from 50 m; DN 200 can.
        assert!(of(0).satisfaction < 0.7, "{:?}", of(0));
        assert!(of(1).loss < 0.01 && of(1).affected.is_empty(), "{:?}", of(1));
        assert!((of(2).satisfaction - 0.8).abs() < 1e-3, "{:?}", of(2));
        assert_eq!(of(2).affected.iter().map(|a| a.0.as_str()).collect::<Vec<_>>(), ["Uç"]);
        assert!(of(3).satisfaction < 1e-3 && (of(3).deficit_volume.unwrap() - 360.0).abs() < 0.5);
        assert_eq!(r.ranked()[0].links, ["P1", "P2"]);
        assert!(r.to_csv().lines().nth(1).unwrap().starts_with("P1 P2,0"));
        assert_eq!(single_pipe_breaks(&m).len(), 3);
        assert!(break_scenarios(&m, &pda(20.0), &[vec!["yok".into()]], None, &Job::default()).is_err());
    }

    #[test]
    fn a_network_without_demand_or_criteria_is_explained() {
        let mut m = twin();
        m.junctions[0].demands.clear();
        let r = EpanetEngine::run(&m).unwrap();
        assert!(resilience(&m, &r, 20.0).unwrap()[0].note.unwrap().contains("no demand"));
        assert_eq!(pressure_driven(&m, &pda(20.0), &Job::default()).unwrap().satisfaction, 1.0);
        assert!(PressureDemand::for_model(&m).is_ok());
        assert!(pressure_driven(&water(), &pda(20.0), &Job::default()).is_err(), "an empty network has no solution");
    }
}
