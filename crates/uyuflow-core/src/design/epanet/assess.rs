//! Figures and limit checks of a network, taken from a full solver run.

use std::collections::{BTreeMap, HashMap};

use super::basis::{Basis, Units};
use super::zones::static_heads;
use super::{DesignError, Options, Problem};
use crate::analysis::demand::Demands;
use crate::analysis::graph::{Graph, UNREACHED};
use crate::analysis::fire_flow::Limit;
use crate::analysis::resilience::{self, PressureDemand};
use crate::analysis::review::{Element, Finding, NotChecked, ReviewOptions, Rule, review_epanet};
use crate::analysis::standards::{Criterion, Source};
use crate::analysis::trace::one_way;
use crate::cancel::Job;
use crate::epanet::engine::EpanetEngine;
use crate::epanet::model::{DemandModel, ElementKind, ElementRef, EpanetModel, QualityAnalysis, ReportStatistic};
use crate::epanet::results::EpanetResults;
use crate::export::boq::{self, Currency};
use crate::series::{Series, format_clock};
use crate::util::fmt_trim;

/// Extreme value with its place and time (seconds after the start).
#[derive(Debug, Clone, PartialEq)]
pub struct Extreme {
    pub value: f64,
    pub id: String,
    pub time: i64,
}

/// Key figures in project units. `None` where the network or the simulation has no such value.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Figures {
    /// Over junctions with demand.
    pub min_pressure: Option<Extreme>,
    pub max_pressure: Option<Extreme>,
    /// Highest pressure without flow, from source levels and valve settings; pumps not counted.
    pub static_pressure: Option<(f64, String)>,
    pub max_velocity: Option<Extreme>,
    /// Per 1000 length units.
    pub max_unit_headloss: Option<Extreme>,
    /// Share of the demand (0 to 1) that the pressures can deliver, by a pressure-driven run.
    pub demand_met: Option<f64>,
    /// Demand not delivered over the simulation, in m³ or ft³.
    pub unmet_volume: Option<f64>,
    /// Hours, over the last day of the simulation.
    pub max_age: Option<Extreme>,
    /// Lowest disinfectant concentration at junctions with demand over the last day.
    pub min_residual: Option<Extreme>,
    pub energy_kwh_per_day: f64,
    /// In the money of the energy prices of the project.
    pub energy_cost_per_day: f64,
    /// Construction cost with the project's unit rates.
    pub cost: Option<(f64, Currency)>,
    /// Items of the bill without a rate; they are not in the cost.
    pub unpriced: usize,
    /// Inner volume of all pipes in m³.
    pub pipe_volume: f64,
    /// Length per diameter.
    pub lengths: Vec<(f64, f64)>,
}

impl Figures {
    /// Names and values with units, always in the same order.
    pub(super) fn rows(&self, u: Units) -> Vec<(&'static str, String)> {
        let f = u.flow;
        let none = || "-".to_owned();
        let at = |x: &Option<Extreme>, unit: &str| x.as_ref().map_or_else(none, |x| {
            format!("{} {unit} at {}, {}", fmt_trim(x.value, 2), x.id, format_clock(x.time))
        });
        let pressure = u.pressure_label();
        vec![
            ("Lowest pressure at consumers", at(&self.min_pressure, pressure)),
            ("Highest pressure", at(&self.max_pressure, pressure)),
            ("Highest pressure without flow", self.static_pressure.as_ref().map_or_else(none, |(p, id)| {
                format!("{} {pressure} at {id}", fmt_trim(*p, 2))
            })),
            ("Highest velocity", at(&self.max_velocity, f.velocity_label())),
            ("Highest head loss per 1000", at(&self.max_unit_headloss, f.length_label())),
            ("Demand delivered", self.demand_met.map_or_else(none, |v| format!("{} %", fmt_trim(v * 100.0, 1)))),
            ("Highest water age", at(&self.max_age, "h")),
            ("Lowest disinfectant residual", at(&self.min_residual, "")),
            ("Pump energy", format!("{} kWh per day", fmt_trim(self.energy_kwh_per_day, 1))),
            ("Construction cost", self.cost.as_ref().map_or_else(|| "no unit rates".into(), |(c, unit)| {
                let open = if self.unpriced == 0 { String::new() } else {
                    format!(", {} items without a rate", self.unpriced)
                };
                format!("{} {}{open}", fmt_trim(*c, 0), unit.as_str())
            })),
            ("Pipe volume", format!("{} m³", fmt_trim(self.pipe_volume, 1))),
        ]
    }
}

/// What a solver run of a network shows against the limits.
#[derive(Debug, Clone, Default)]
pub struct Assessment {
    pub figures: Figures,
    pub problems: Vec<Problem>,
    pub not_checked: Vec<NotChecked>,
    pub results: EpanetResults,
}

impl Assessment {
    /// No limit that was checked is broken. See `not_checked` for the rest.
    pub fn compliant(&self) -> bool {
        !self.problems.iter().any(|p| p.violation)
    }
}

fn violates(r: Rule) -> Option<bool> {
    use Rule::*;
    match r {
        SmallMain | Unbalanced | NegativePressure | LowPressure | HighPressure | HighVelocity | HighHeadloss | WaterAge
        | Unsupplied | DemandNotMet | PumpRange => Some(true),
        LowVelocity | TankEmpties | TankStaysFull | TankDrift | PumpIdle | PrvSetting | SolverWarning => Some(false),
        _ => None,
    }
}

/// Greatest value of `series` over the given columns and rows; `sign` -1 finds the least.
fn extreme<'a>(
    s: &Series, columns: impl Iterator<Item = (usize, &'a str)>, times: &[i64], sign: f64,
    valid: impl Fn(usize, usize) -> bool,
) -> Option<Extreme> {
    let mut best: Option<(f64, &str, usize)> = None;
    for (c, id) in columns {
        for (t, v) in s.column(c).enumerate().filter(|(t, v)| v.is_finite() && valid(*t, c)) {
            if best.is_none_or(|b| sign * v > sign * b.0) {
                best = Some((v, id, t));
            }
        }
    }
    best.map(|(value, id, t)| Extreme { value, id: id.to_owned(), time: times.get(t).copied().unwrap_or(0) })
}

pub(super) fn assess(m: &EpanetModel, b: &Basis, o: &Options, job: &Job) -> Result<Assessment, DesignError> {
    let mut run = m.clone();
    // The project may report less than it computes; every hour counts here.
    run.times.statistic = ReportStatistic::None;
    run.times.report_start = 0;
    let steps = [run.times.report_step, run.times.hydraulic_step, run.times.pattern_step];
    run.times.report_step = steps.into_iter().filter(|s| *s > 0).min().unwrap_or(3600);
    run.settings.design = b.design.clone();
    let results = EpanetEngine::run_job(&run, &job.part(0.0, 0.5))?;
    let review = review_epanet(&run, Some(&results), &ReviewOptions::default());
    let mut a = Assessment { figures: figures(&run, b, &results), ..Default::default() };

    let h = &m.hydraulics;
    let demand = PressureDemand {
        minimum: 0.0, required: Limit { value: b.u.from_m(b.p_min), source: Source::Engineer(String::new()) }, exponent: 0.5,
    };
    let demand = if h.demand_model == DemandModel::Pda { PressureDemand::for_model(m).unwrap_or(demand) } else { demand };
    match resilience::pressure_driven(m, &demand, &job.part(0.5, 0.9)) {
        Ok(s) => {
            a.figures.unmet_volume = s.deficit_volume();
            a.figures.demand_met = (!s.nodes.is_empty()).then_some(s.satisfaction);
        }
        Err(e) if e.is_cancelled() => return Err(DesignError::Cancelled),
        Err(e) => a.not_checked.push(NotChecked { topic: "Demand delivered".into(), reason: e.message }),
    }

    group(&mut a, &review.findings, b);
    let quality = ["Water age", "Disinfectant residual"];
    a.not_checked.extend(review.not_checked.into_iter().filter(|n| {
        n.topic.contains("water age, tanks") || Criterion::ALL.iter().any(|c| n.topic == c.display_name())
    }));
    if let Some((p, id)) = a.figures.static_pressure.clone().filter(|(p, _)| b.u.to_m(*p) > b.p_max + 0.02) {
        // Junctions above the limit in operation are reported with their simulated pressure.
        if a.figures.max_pressure.as_ref().is_none_or(|x| b.u.to_m(x.value) <= b.p_max) {
            a.problems.push(Problem {
                title: "Pressure without flow above the limit".into(),
                elements: vec![Element::Net(ElementRef::new(ElementKind::Junction, id.clone()))],
                message: format!(
                    "Without flow the pressure at {id} rises to {}, above {}.", b.u.show_pressure(b.u.to_m(p)),
                    b.u.show_pressure(b.p_max)
                ),
                advice: "Separate a lower pressure zone, or lower the water level of the source.".into(),
                violation: true, limit: Some(Criterion::MaxStaticPressure),
            });
        }
    }
    quality_checks(m, b, o, &results, &mut a, &quality, &job.part(0.9, 1.0))?;
    peak_covered(m, b, &mut a);
    a.results = results;
    a.problems.sort_by_key(|p| !p.violation);
    job.set_progress(1.0);
    Ok(a)
}

fn figures(m: &EpanetModel, b: &Basis, r: &EpanetResults) -> Figures {
    let g = Graph::epanet(m);
    let (nj, nl) = (m.junctions.len(), g.links.len());
    let node: Vec<usize> = g.nodes.iter().filter_map(|id| r.node_idx(id)).collect();
    let link: Vec<usize> = g.links.iter().filter_map(|id| r.link_idx(id)).collect();
    if node.len() != g.nodes.len() || link.len() != nl || r.status.rows() != r.periods() {
        return Figures::default();
    }
    let directed = one_way(m);
    // Pressures of junctions that are cut off are left-overs of the solver.
    let mut supplied = Series::new(r.node_ids.len());
    let mut opened = vec![false; nl];
    for t in 0..r.periods() {
        let open: Vec<bool> = link.iter().map(|l| r.status.get(t, *l).is_some_and(|s| s > 0.5)).collect();
        let via = g.reach(nj..g.nodes.len(), |l, from, _| {
            open[l] && (!directed[l] || g.ends[l].is_some_and(|(a, _)| a == from))
        });
        let mut row = vec![0.0; r.node_ids.len()];
        via.iter().zip(&node).for_each(|(v, n)| row[*n] = f64::from(u8::from(*v != UNREACHED)));
        supplied.push_row(&row);
        opened.iter_mut().zip(&open).for_each(|(a, b)| *a |= b);
    }
    let ok = |t: usize, c: usize| supplied.get(t, c) == Some(1.0);
    let demands = Demands::new(m);
    let junctions = || m.junctions.iter().zip(&node).map(|(j, n)| (*n, j.id.as_str()));
    let consumers = || {
        m.junctions.iter().zip(&node).filter(|(j, _)| demands.average(j) > 0.0).map(|(j, n)| (*n, j.id.as_str()))
    };
    let pipes = || m.pipes.iter().zip(&link).map(|(p, l)| (*l, p.id.as_str()));
    let bill = boq::for_epanet(m, &m.settings.design, &m.settings.rates);
    let mut lengths: BTreeMap<i64, f64> = BTreeMap::new();
    for p in &m.pipes {
        *lengths.entry((p.diameter * 1000.0).round() as i64).or_default() += p.length;
    }
    let still = static_heads(m, &g, &opened, b.u.len, b.u.sg, |p| b.u.to_m(p));
    let highest = m.junctions.iter().zip(&still).filter(|(_, h)| h.is_finite())
        .map(|(j, h)| (b.u.from_m((h - j.elevation * b.u.len) * b.u.sg), j.id.clone()))
        .reduce(|a, b| if b.0 > a.0 { b } else { a });
    let last_day = |t: usize| r.times[t] >= r.times.last().copied().unwrap_or(0) - 86_400;
    let quality = |sign: f64| {
        if sign > 0.0 { extreme(&r.node_quality, junctions(), &r.times, 1.0, |t, c| last_day(t) && ok(t, c)) } else {
            extreme(&r.node_quality, consumers(), &r.times, -1.0, |t, c| last_day(t) && ok(t, c))
        }
    };
    let analysis = m.quality.analysis;
    Figures {
        min_pressure: extreme(&r.pressure, consumers(), &r.times, -1.0, ok),
        max_pressure: extreme(&r.pressure, junctions(), &r.times, 1.0, ok),
        static_pressure: highest,
        max_velocity: extreme(&r.velocity, pipes(), &r.times, 1.0, |_, _| true),
        max_unit_headloss: extreme(&r.unit_headloss, pipes(), &r.times, 1.0, |_, _| true),
        demand_met: None,
        unmet_volume: None,
        max_age: if analysis == QualityAnalysis::Age { quality(1.0) } else { None },
        min_residual: if analysis == QualityAnalysis::Chemical { quality(-1.0) } else { None },
        energy_kwh_per_day: r.energy.iter().fold(0.0, |a, e| a + e.average_kw * 24.0 * e.utilization_pct / 100.0),
        energy_cost_per_day: r.energy.iter().fold(r.demand_charge, |a, e| a + e.cost_per_day),
        cost: bill.is_priced().then(|| (bill.total(), bill.currency)),
        unpriced: if bill.is_priced() { bill.unpriced() } else { 0 },
        pipe_volume: m.pipes.iter()
            .map(|p| std::f64::consts::FRAC_PI_4 * (p.diameter * b.u.mm / 1000.0).powi(2) * p.length * b.u.len).sum(),
        lengths: lengths.into_iter().map(|(d, l)| (d as f64 / 1000.0, l)).collect(),
    }
}

/// One problem per rule instead of one per element, led by the worst case.
fn group(a: &mut Assessment, findings: &[Finding], b: &Basis) {
    let f = &a.figures;
    let worst: HashMap<Rule, &str> = [
        (Rule::LowPressure, &f.min_pressure), (Rule::HighPressure, &f.max_pressure), (Rule::HighVelocity, &f.max_velocity),
        (Rule::HighHeadloss, &f.max_unit_headloss), (Rule::WaterAge, &f.max_age),
    ].into_iter().filter_map(|(r, x)| Some((r, x.as_ref()?.id.as_str()))).collect();
    let mut by_rule: BTreeMap<Rule, Vec<&Finding>> = BTreeMap::new();
    for x in findings.iter().filter(|x| violates(x.rule).is_some()) {
        by_rule.entry(x.rule).or_default().push(x);
    }
    let mut problems = Vec::new();
    for (rule, list) in by_rule {
        let lead = list.iter().find(|x| Some(x.elements.first().map_or("", Element::id)) == worst.get(&rule).copied())
            .or(list.first());
        let Some(lead) = lead else { continue };
        let name = lead.elements.first().map(Element::label).unwrap_or_default();
        let (message, limit) = match list.len() {
            1 => (format!("{name}: {}", lead.message), criterion(rule)),
            n => (format!("{n} elements. Worst or first, {name}: {}", lead.message), criterion(rule)),
        };
        // Limits that nobody confirmed are compared, but a result is not judged by them.
        let preset = rule == Rule::WaterAge && !b.design.resolve(Criterion::MaxWaterAge).source.is_verified();
        problems.push(Problem {
            title: rule.title().into(), elements: list.iter().flat_map(|x| x.elements.iter().cloned()).collect(), message,
            advice: lead.suggestion.clone(), violation: violates(rule) == Some(true) && !preset, limit,
        });
    }
    a.problems = problems;
}

fn criterion(r: Rule) -> Option<Criterion> {
    Some(match r {
        Rule::LowPressure => Criterion::MinPressure,
        Rule::HighPressure => Criterion::MaxStaticPressure,
        Rule::HighVelocity => Criterion::MaxVelocity,
        Rule::LowVelocity => Criterion::MinVelocity,
        Rule::HighHeadloss => Criterion::MaxUnitHeadloss,
        Rule::SmallMain => Criterion::MinMainDiameter,
        Rule::WaterAge => Criterion::MaxWaterAge,
        Rule::PrvSetting => Criterion::PrvSetting,
        _ => return None,
    })
}

/// Water age and disinfectant residual, each only against a limit that somebody entered.
fn quality_checks(
    m: &EpanetModel, b: &Basis, o: &Options, r: &EpanetResults, a: &mut Assessment, topics: &[&str; 2], job: &Job,
) -> Result<(), DesignError> {
    let mut skip = |topic: &str, reason: String| a.not_checked.push(NotChecked { topic: topic.into(), reason });
    let limit = b.design.resolve(Criterion::MaxWaterAge);
    let hours = limit.value.unwrap_or(f64::NAN);
    let end = m.times.duration.max(0) as f64 / 3600.0;
    if m.quality.analysis == QualityAnalysis::Age && end >= hours {
        if !limit.source.is_verified() {
            skip(topics[0], format!("{} h is only a preset. Enter the limit that applies to the project.", fmt_trim(hours, 1)));
        }
    } else if o.water_age && hours.is_finite() {
        // Age keeps growing until old water has been replaced once, so the run covers the limit and a day.
        let mut long = m.clone();
        long.quality.analysis = QualityAnalysis::Age;
        long.times.duration = (((hours / 24.0).ceil() + 1.0) * 86_400.0) as i64;
        long.times.statistic = ReportStatistic::None;
        long.times.report_start = 0;
        long.settings.design = b.design.clone();
        let r = EpanetEngine::run_job(&long, job)?;
        a.figures.max_age = figures(&long, b, &r).max_age;
        let review = review_epanet(&long, Some(&r), &ReviewOptions::default());
        let old: Vec<Element> = review.findings.iter().filter(|f| f.rule == Rule::WaterAge)
            .flat_map(|f| f.elements.iter().cloned()).collect();
        if let (Some(x), false) = (&a.figures.max_age, old.is_empty()) {
            a.problems.push(Problem {
                title: Rule::WaterAge.title().into(), message: format!(
                    "Water at {} junctions is older than {} h; {} h at {}.", old.len(), fmt_trim(hours, 1),
                    fmt_trim(x.value, 1), x.id
                ),
                elements: old, advice: "Plan flushing at dead ends, close loops, or accept smaller pipes there.".into(),
                violation: limit.source.is_verified(), limit: Some(Criterion::MaxWaterAge),
            });
        }
        if !limit.source.is_verified() {
            a.not_checked.push(NotChecked { topic: topics[0].into(), reason: format!(
                "{} h is only a preset. Enter the limit that applies to the project.", fmt_trim(hours, 1)
            ) });
        }
    } else {
        skip(topics[0], if m.quality.analysis == QualityAnalysis::Age {
            format!("The simulation of {} h is shorter than the limit of {} h.", fmt_trim(end, 1), fmt_trim(hours, 1))
        } else {
            "The check was not asked for and the quality analysis is not set to Age.".into()
        });
    }

    match (m.quality.analysis, o.min_residual) {
        (QualityAnalysis::Chemical, Some(least)) => {
            let Some(x) = a.figures.min_residual.clone().filter(|x| x.value < least) else { return Ok(()) };
            let demands = Demands::new(m);
            let from = r.times.partition_point(|t| *t < r.times.last().copied().unwrap_or(0) - 86_400);
            let low = |id: &str| r.node_idx(id).is_some_and(|n| {
                (from..r.periods()).any(|t| r.node_quality.get(t, n).is_some_and(|v| v < least))
            });
            let elements: Vec<Element> = m.junctions.iter().filter(|j| demands.average(j) > 0.0 && low(&j.id))
                .map(|j| Element::Net(ElementRef::new(ElementKind::Junction, j.id.clone()))).collect();
            a.problems.push(Problem {
                title: "Disinfectant residual too low".into(), message: format!(
                    "{} junctions fall below {} {u}; the lowest is {} {u} at {}, {}.", elements.len(), fmt_trim(least, 2),
                    fmt_trim(x.value, 2), x.id, format_clock(x.time), u = m.quality.unit()
                ),
                elements, advice: "Raise the dose, add a dosing point, or shorten the residence time.".into(),
                violation: true, limit: None,
            });
        }
        (QualityAnalysis::Chemical, None) => a.not_checked.push(NotChecked {
            topic: topics[1].into(), reason: "No lowest concentration was entered.".into(),
        }),
        (_, Some(_)) => a.not_checked.push(NotChecked {
            topic: topics[1].into(), reason: "The quality analysis of the project is not set to a chemical.".into(),
        }),
        _ => {}
    }
    Ok(())
}

/// A simulation that ends before the highest demand of the patterns cannot prove the design.
fn peak_covered(m: &EpanetModel, b: &Basis, a: &mut Assessment) {
    let (_, covered) = Demands::new(m).peak();
    let mut whole = m.clone();
    let longest = m.patterns.iter().map(|p| p.multipliers.len()).max().unwrap_or(1) as i64;
    whole.times.duration = whole.times.duration.max(longest.min(10_000) * m.times.pattern_step.max(1));
    let (at, peak) = Demands::new(&whole).peak();
    if peak > covered * 1.001 && peak > 0.0 {
        let lps = |q: f64| b.u.show_flow(b.u.flow.to_lps(q));
        a.problems.push(Problem {
            title: "Peak demand is not simulated".into(), elements: Vec::new(),
            message: format!(
                "The patterns reach {} at {}, but the simulation ends before and covers only {}.", lps(peak), format_clock(at),
                lps(covered)
            ),
            advice: "Extend the simulation to a whole day, then design again.".into(), violation: true, limit: None,
        });
    }
}
