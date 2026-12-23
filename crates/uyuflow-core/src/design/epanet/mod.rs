//! Automatic design of water supply networks: pipe sizes, pressure zones, pumps and fire flow.
//!
//! [`plan`] never touches its input. It returns a proposal: the designed network, the list of changes
//! with their reasons, the figures before and after, everything that could not be solved, and every
//! assumption. All limits come from the design basis of the project or from [`Options`]; all figures
//! come from a full solver run of the final network.

mod assess;
mod basis;
mod changes;
mod layout;
mod linear;
mod sizing;
#[cfg(test)]
mod tests;
mod zones;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;

pub use assess::{Assessment, Extreme, Figures};
use basis::{Basis, Units};
pub use changes::{Change, Group};
pub use layout::TAG;
use zones::Zoning;

use crate::analysis::demand::Demands;
use crate::analysis::fire_flow::{self, FireFlowCriteria, FireFlowOptions, FireFlowReport, Verdict};
use crate::analysis::review::{Element, Finding, NotChecked, ReviewOptions, Severity, review_epanet};
use crate::analysis::standards::{Criterion, Override, Source};
use crate::cancel::Job;
use crate::epanet::model::{Curve, ElementKind, ElementRef, EpanetModel, PumpStatus};
use crate::epanet::results::SimulationError;
use crate::util::{csv_field, fmt_trim};

/// What the design may do. The default sizes all pipes and places pressure reducing valves.
#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    /// Commercial inner diameters in mm. `None`: the list of the design basis.
    pub diameters_mm: Option<Vec<f64>>,
    /// Limits that replace those of the design basis for this design, in the unit of the criterion.
    pub limits: BTreeMap<Criterion, Override>,
    /// Pipes that keep their size.
    pub locked: BTreeSet<String>,
    pub roughness: Roughness,
    /// Pressure reducing valves for areas above the highest pressure. `None`: not allowed.
    pub reduce: Option<Reduce>,
    /// Pumps for areas that lack head. `None`: not allowed.
    pub boost: Option<Boost>,
    /// Fires that the pipes must be able to supply.
    pub fire: Option<Fire>,
    /// Computes the water age even if the project does not.
    pub water_age: bool,
    /// Lowest disinfectant concentration at consumers, in the unit of the project.
    pub min_residual: Option<f64>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            diameters_mm: None, limits: BTreeMap::new(), locked: BTreeSet::new(), roughness: Roughness::Keep,
            reduce: Some(Reduce::default()), boost: None, fire: None, water_age: false, min_residual: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Roughness {
    /// Each pipe keeps its value whatever its size.
    Keep,
    /// Hazen-Williams coefficient of the pipe material that the design basis gives for the size.
    DesignBasis,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Reduce {
    /// Most valves per zone, on the feeds with the largest flow; other connections are closed.
    /// `None`: a valve on every feed that carries at least 5 % of the flow of the largest one.
    pub max_feeds: Option<usize>,
}

impl Default for Reduce {
    /// Two feeds: the zone stays supplied while one valve is serviced.
    fn default() -> Self {
        Self { max_feeds: Some(2) }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Boost {
    pub curve: PumpCurve,
    /// Pumps that share the flow (at least 1).
    pub parallel: usize,
    /// One more pump, switched off.
    pub standby: bool,
    /// Balancing tank, so that the pumps deliver the average flow.
    pub tank: Option<TankOptions>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PumpCurve {
    /// Only the duty point; EPANET completes the curve.
    DutyPoint,
    /// Head without flow, and flow and head at the end of the curve, as multiples of the duty point.
    ThreePoint { shut_off: f64, end_flow: f64, end_head: f64 },
    /// Curves of real pumps in project units. The one with the least excess head is taken.
    Offered(Vec<Curve>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct TankOptions {
    /// Usable water depth in metres.
    pub depth: f64,
    /// Junction next to the tank. `None`: the highest one of the area.
    pub site: Option<String>,
    /// Adds the fire flow of [`Options::fire`] over its duration to the volume.
    pub fire_reserve: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Fire {
    /// Junctions where a fire is assumed, one at a time.
    pub nodes: Vec<String>,
    /// `None`: from the design basis.
    pub criteria: Option<FireFlowCriteria>,
    /// Seconds after the start. `None`: the hour of the highest demand.
    pub time: Option<i64>,
}

#[derive(Debug, Clone, thiserror::Error)]
pub enum DesignError {
    /// Errors in the network data that would make any design worthless.
    #[error("{}", review_text(.0))]
    Review(Vec<Finding>),
    #[error("{0}")]
    Input(String),
    #[error("{0}")]
    Solver(SimulationError),
    #[error("The design was cancelled.")]
    Cancelled,
    #[error("The network was edited after the design. Design it again.")]
    Changed,
    #[error("The changes of \"{0}\" depend on each other. Select all of them or none.")]
    Split(String),
}

impl From<SimulationError> for DesignError {
    fn from(e: SimulationError) -> Self {
        if e.is_cancelled() { Self::Cancelled } else { Self::Solver(e) }
    }
}

fn review_text(f: &[Finding]) -> String {
    let first = f.first().map_or(String::new(), |f| {
        format!("{}: {}", f.elements.first().map(Element::label).unwrap_or_default(), f.message)
    });
    let errors = if f.len() == 1 { "an error".to_owned() } else { format!("{} errors", f.len()) };
    format!("The network has {errors} that must be corrected before a design. {first}")
}

/// Something that the design could not solve, or that the engineer should look at.
#[derive(Debug, Clone, PartialEq)]
pub struct Problem {
    pub title: String,
    pub elements: Vec<Element>,
    pub message: String,
    pub advice: String,
    /// A limit is broken, so the design does not comply.
    pub violation: bool,
    pub limit: Option<Criterion>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Zone {
    pub kind: ZoneKind,
    /// Pressure reducing valves or pumps that feed the zone.
    pub devices: Vec<String>,
    /// Closed boundary valves.
    pub closed: Vec<String>,
    pub nodes: Vec<String>,
    /// Head behind the valves, or lift of the pumps, in project units.
    pub head: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ZoneKind {
    Reduced,
    Boosted { tank: Option<String> },
}

impl Zone {
    pub fn title(&self) -> String {
        let what = if self.kind == ZoneKind::Reduced { "Reduced pressure zone" } else { "Boosted zone" };
        format!("{what} behind {}", self.devices.join(", "))
    }
}

/// Operating point of a designed pump at its highest flow in the final simulation.
#[derive(Debug, Clone, PartialEq)]
pub struct PumpDuty {
    pub pump: String,
    pub curve: String,
    /// Project units.
    pub flow: f64,
    pub head: f64,
    pub efficiency_pct: f64,
    /// Shaft power for this point and efficiency.
    pub power_kw: f64,
    pub standby: bool,
}

/// Why an object was added.
#[derive(Debug, Clone)]
struct Reason {
    text: String,
}

/// A design that waits for the engineer's decision.
#[derive(Debug, Clone)]
pub struct Plan {
    /// The network with all changes.
    pub model: EpanetModel,
    pub changes: Vec<Change>,
    pub groups: Vec<Group>,
    /// The network as it was; the error text when the solver cannot simulate it.
    pub before: Result<Assessment, String>,
    pub after: Assessment,
    pub zones: Vec<Zone>,
    pub pumps: Vec<PumpDuty>,
    pub fire: Option<FireFlowReport>,
    /// Limits used, in the unit of the criterion.
    pub limits: Vec<(Criterion, f64, Source)>,
    pub assumptions: Vec<String>,
    base: EpanetModel,
    follows: HashMap<String, String>,
}

impl Plan {
    /// Every limit that was checked holds. What was not checked is in `after.not_checked`.
    pub fn compliant(&self) -> bool {
        self.after.compliant()
    }

    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }

    /// All changes, as a start for a selection.
    pub fn all(&self) -> BTreeSet<usize> {
        (0..self.changes.len()).collect()
    }

    /// Selects or deselects a change together with those it depends on.
    pub fn select(&self, selected: &mut BTreeSet<usize>, change: usize, on: bool) {
        let Some(g) = self.changes.get(change).and_then(|c| self.groups.get(c.group)) else { return };
        for c in &g.changes {
            if on { selected.insert(*c); } else { selected.remove(c); }
        }
    }

    /// The network with only the selected changes. Fails when `base` is not the network that was
    /// designed, or when the selection splits a group. Judge the result with [`evaluate`].
    pub fn apply_selected(&self, base: &EpanetModel, selected: &BTreeSet<usize>) -> Result<EpanetModel, DesignError> {
        if *base != self.base {
            return Err(DesignError::Changed);
        }
        changes::apply(base, &self.changes, &self.groups, selected, &self.follows)
    }

    pub fn changes_csv(&self) -> String {
        let mut s = String::from("Group,Element,Property,Old,New,Reason\n");
        for c in &self.changes {
            let row = [&self.groups[c.group].title, &c.element.label(), c.property, &c.old, &c.new, &c.reason];
            let _ = writeln!(s, "{}", row.map(csv_field).join(","));
        }
        s
    }

    /// Report with result, figures, limits, problems, changes and assumptions.
    pub fn to_markdown(&self) -> String {
        let cell = |s: &str| s.replace('|', "\\|").replace(['\n', '\r'], " ");
        let mut s = String::from("# Design of the water supply network\n\n");
        s.push_str(if self.compliant() { "The design keeps every limit that was checked.\n" } else {
            "**The design does not keep all limits. See the problems below.**\n"
        });
        if let Err(e) = &self.before {
            let _ = writeln!(s, "\nThe network before the design cannot be simulated: {e}");
        }
        s.push_str("\n## Figures\n\n| | Before | After |\n|---|---|---|\n");
        let u = Units::new(&self.model.hydraulics);
        let before = self.before.as_ref().map(|a| a.figures.rows(u)).unwrap_or_default();
        for (i, (name, value)) in self.after.figures.rows(u).into_iter().enumerate() {
            let _ = writeln!(s, "| {name} | {} | {} |", before.get(i).map_or("", |b| &b.1), cell(&value));
        }
        s.push_str("\n## Limits\n\n| Limit | Value | Source |\n|---|---|---|\n");
        for (c, v, source) in &self.limits {
            let source = cell(&source.to_string());
            let _ = writeln!(s, "| {} | {} {} | {source} |", c.display_name(), fmt_trim(*v, 2), c.unit());
        }
        if !self.after.problems.is_empty() {
            s.push_str("\n## Problems and notes\n\n| | Finding | What to do |\n|---|---|---|\n");
            for p in &self.after.problems {
                let kind = if p.violation { "Limit broken" } else { "Note" };
                let _ = writeln!(s, "| {kind} | {}: {} | {} |", cell(&p.title), cell(&p.message), cell(&p.advice));
            }
        }
        if !self.pumps.is_empty() {
            let f = self.model.hydraulics.flow_units;
            let _ = writeln!(
                s, "\n## Pumps\n\n| Pump | Flow ({}) | Head ({}) | Efficiency (%) | Shaft power (kW) |", f.label(),
                f.length_label()
            );
            s.push_str("|---|---|---|---|---|\n");
            for p in &self.pumps {
                let _ = if p.standby { writeln!(s, "| {} | standby | | | |", cell(&p.pump)) } else {
                    writeln!(s, "| {} | {} | {} | {} | {} |", cell(&p.pump), fmt_trim(p.flow, 2), fmt_trim(p.head, 1),
                        fmt_trim(p.efficiency_pct, 0), fmt_trim(p.power_kw, 2))
                };
            }
        }
        s.push_str("\n## Changes\n\n| Element | Property | Old | New | Reason |\n|---|---|---|---|---|\n");
        for c in &self.changes {
            let (old, new, reason) = (cell(&c.old), cell(&c.new), cell(&c.reason));
            let _ = writeln!(s, "| {} | {} | {old} | {new} | {reason} |", cell(&c.element.label()), c.property);
        }
        s.push_str("\n## Assumptions\n\n");
        self.assumptions.iter().for_each(|a| _ = writeln!(s, "- {a}"));
        if !self.after.not_checked.is_empty() {
            s.push_str("\n## Not checked\n\n");
            self.after.not_checked.iter().for_each(|n| _ = writeln!(s, "- {}: {}", n.topic, n.reason));
        }
        s
    }
}

/// Checks a network against the limits of a design, for example after a partial application.
/// Fire flow is only named as not checked, see [`fire_flow::analyze`].
pub fn evaluate(m: &EpanetModel, o: &Options, job: &Job) -> Result<Assessment, DesignError> {
    let b = Basis::new(m, o)?;
    reviewed(m, &b)?;
    let mut a = assess::assess(m, &b, o, job)?;
    if o.fire.is_some() {
        let reason = "Fire flow is only checked for the whole design. Run the fire flow analysis after applying a part of it.";
        a.not_checked.push(NotChecked { topic: "Fire flow".into(), reason: reason.into() });
    }
    Ok(a)
}

fn reviewed(m: &EpanetModel, b: &Basis) -> Result<(), DesignError> {
    let mut own = m.clone();
    own.settings.design = b.design.clone();
    let errors: Vec<Finding> = review_epanet(&own, None, &ReviewOptions::default()).findings.into_iter()
        .filter(|f| f.severity() == Severity::Error).collect();
    if errors.is_empty() { Ok(()) } else { Err(DesignError::Review(errors)) }
}

fn input(text: impl Into<String>) -> DesignError {
    DesignError::Input(text.into())
}

fn check_options(m: &EpanetModel, o: &Options) -> Result<(), DesignError> {
    let pipes: HashSet<&str> = m.pipes.iter().map(|p| p.id.as_str()).collect();
    if let Some(id) = o.locked.iter().find(|id| !pipes.contains(id.as_str())) {
        return Err(input(format!("The locked pipe \"{id}\" is not in the network.")));
    }
    if o.min_residual.is_some_and(|c| !(c.is_finite() && c > 0.0)) {
        return Err(input("The lowest disinfectant concentration must be above zero."));
    }
    if let Some(b) = &o.boost {
        if !(1..=10).contains(&b.parallel) {
            return Err(input("Choose between 1 and 10 parallel pumps."));
        }
        match &b.curve {
            PumpCurve::DutyPoint => {}
            PumpCurve::ThreePoint { shut_off, end_flow, end_head } => {
                if !(*shut_off > 1.0 && *end_flow > 1.0 && *end_head >= 0.0 && *end_head < 1.0 && shut_off.is_finite()
                    && end_flow.is_finite())
                {
                    return Err(input(
                        "The pump curve must fall: head without flow above 1, end flow above 1, end head below 1 times \
                         the duty point.",
                    ));
                }
            }
            PumpCurve::Offered(list) => {
                if list.is_empty() {
                    return Err(input("Add at least one pump curve to choose from."));
                }
                let falls = |c: &Curve| {
                    let p = &c.points;
                    !p.is_empty() && p.iter().all(|p| p.x.is_finite() && p.y.is_finite() && p.x >= 0.0 && p.y >= 0.0)
                        && p.windows(2).all(|w| w[1].x > w[0].x && w[1].y < w[0].y)
                };
                if let Some(c) = list.iter().find(|c| !falls(c)) {
                    return Err(input(format!("In pump curve \"{}\" the head must fall as the flow rises.", c.id)));
                }
            }
        }
        if b.tank.as_ref().is_some_and(|t| t.fire_reserve) && o.fire.is_none() {
            return Err(input("Enter the fire flow whose volume the tank must keep in reserve."));
        }
    }
    let demands = Demands::new(m);
    if m.pipes.is_empty() || !m.junctions.iter().any(|j| demands.average(j) > 0.0) {
        return Err(input("There is nothing to design: the network needs pipes and at least one junction with demand."));
    }
    Ok(())
}

/// Designs the network. See the module description.
pub fn plan(base: &EpanetModel, o: &Options, job: &Job) -> Result<Plan, DesignError> {
    let b = Basis::new(base, o)?;
    check_options(base, o)?;
    reviewed(base, &b)?;
    let before = match assess::assess(base, &b, o, &job.part(0.0, 0.05)) {
        Ok(a) => Ok(a),
        Err(DesignError::Cancelled) => return Err(DesignError::Cancelled),
        Err(e) => Err(e.to_string()),
    };

    let stripped = layout::strip(base);
    let fire = o.fire.as_ref().map(|f| fire_case(base, &b, f)).transpose()?;
    let reserve = match (&o.boost, &fire) {
        (Some(Boost { tank: Some(TankOptions { fire_reserve: true, .. }), .. }), Some(f)) => {
            let hours = f.criteria.duration.as_ref().map(|d| d.value)
                .ok_or_else(|| input("Enter the fire duration for the reserve in the tank."))?;
            b.u.flow.to_lps(f.criteria.required_flow.value) * hours * 3.6
        }
        _ => 0.0,
    };
    let mut z = Zoning::new(stripped.model, &b, o, reserve);
    z.boost(&job.part(0.05, 0.15))?;
    z.reduce(&job.part(0.15, 0.25))?;
    const ROUNDS: usize = 6;
    let mut round = 0;
    let mut sizer = loop {
        let from = 0.25 + 0.4 * round as f64 / ROUNDS as f64;
        let mut s = z.sizer()?;
        s.optimise(&job.part(from, from + 0.4 / ROUNDS as f64))?;
        let r = s.record()?;
        // Larger pipes lose less head, so pumps may now press harder on low places.
        let top = z.highest(s.graph(), &r);
        round += 1;
        if round >= ROUNDS || !(z.retune(s.graph(), &r) | z.reduce_once(s.graph(), &r, &top, job)?) {
            break s;
        }
    };
    if let Some(f) = &fire {
        fight(&mut sizer, &b, f, &job.part(0.65, 0.85))?;
    }

    let mut design = sizer.m.clone();
    for v in design.valves.iter_mut().filter(|v| v.tag == TAG) {
        if let Some(p) = z.follows.get(&v.id).and_then(|id| sizer.m.pipe(id)) {
            v.diameter = p.diameter;
        }
    }
    let (mut changes, groups) = changes::compare(base, &design, &b, &z.zones, &z.reasons, &z.follows);
    let all = (0..changes.len()).collect();
    let model = changes::apply(base, &changes, &groups, &all, &z.follows)?;
    let mut after = assess::assess(&model, &b, o, &job.part(0.85, 0.95))?;
    changes::explain_sizes(&mut changes, base, &after.results, &b);
    let report = fire.as_ref().map(|f| fire_flow::analyze(&model, &f.nodes, &f.options(), &job.part(0.95, 1.0)))
        .transpose()?;
    if let Some(r) = &report {
        after.problems.extend(fire_problem(r));
    }
    after.problems.splice(0..0, std::mem::take(&mut z.problems));
    after.problems.sort_by_key(|p| !p.violation);

    let mut assumptions = assumptions(&b, o, &model, &z);
    let kept = stripped.kept.len();
    if kept > 0 {
        assumptions.push(format!(
            "{kept} objects of an earlier design were kept, because the network around them was edited: {}.",
            list(stripped.kept.iter().map(|e| e.id.as_str()))
        ));
    }
    let (controls, rules) = (base.controls.len() - model.controls.len(), base.rules.len() - model.rules.len());
    if controls + rules > 0 {
        assumptions.push(format!("{controls} controls and {rules} rules that name removed objects are dropped."));
    }
    job.set_progress(1.0);
    Ok(Plan {
        pumps: duties(&model, &b, &after), changes, groups, before, after, zones: z.zones, fire: report, assumptions,
        limits: limits(&b), base: base.clone(), follows: z.follows, model,
    })
}

struct FireCase {
    nodes: Vec<String>,
    criteria: FireFlowCriteria,
    time: i64,
}

impl FireCase {
    fn options(&self) -> FireFlowOptions {
        let q = self.criteria.required_flow.value;
        FireFlowOptions { criteria: self.criteria.clone(), time: self.time, max_flow: Some(q), threads: None }
    }
}

fn fire_case(m: &EpanetModel, b: &Basis, f: &Fire) -> Result<FireCase, DesignError> {
    let ids: HashSet<&str> = m.junctions.iter().map(|j| j.id.as_str()).collect();
    if f.nodes.is_empty() {
        return Err(input("Choose the junctions where a fire is assumed."));
    }
    if let Some(id) = f.nodes.iter().find(|n| !ids.contains(n.as_str())) {
        return Err(input(format!("The fire junction \"{id}\" is not in the network.")));
    }
    let criteria = match &f.criteria {
        Some(c) => c.clone(),
        None => {
            let mut own = m.clone();
            own.settings.design = b.design.clone();
            FireFlowCriteria::from_design(&own).map_err(|e| input(e.to_string()))?
        }
    };
    Ok(FireCase { nodes: f.nodes.clone(), criteria, time: f.time.unwrap_or_else(|| fire_flow::peak_time(m)) })
}

/// Enlarges pipes until every fire can be supplied that the largest pipes could supply.
fn fight(s: &mut sizing::Sizer, b: &Basis, f: &FireCase, job: &Job) -> Result<(), DesignError> {
    const ROUNDS: usize = 8;
    let c = &f.criteria;
    let others = c.network_pressure.as_ref().map_or(0.0, |p| b.u.to_m(p.value));
    let v_max = c.max_velocity.as_ref().map(|v| v.value * b.u.len);
    let mut tried: HashSet<String> = HashSet::new();
    for round in 0..ROUNDS {
        let part = job.part(round as f64 / ROUNDS as f64, (round + 1) as f64 / ROUNDS as f64);
        let r = fire_flow::analyze(&s.m, &f.nodes, &f.options(), &part.part(0.0, 0.3))?;
        let mut failed: Vec<(f64, &str)> = r.nodes.iter()
            .filter(|n| n.verdict != Verdict::Pass && !tried.contains(&n.node))
            .map(|n| (n.at_required.as_ref().map_or(f64::NEG_INFINITY, |a| a.pressure), n.node.as_str())).collect();
        failed.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(b.1)));
        let mut added = false;
        for (_, id) in failed.into_iter().take(4) {
            sizing::check(job)?;
            tried.insert(id.to_owned());
            added |= s.add_fire(
                id, b.u.flow.to_lps(c.required_flow.value), b.u.to_m(c.residual_pressure.value), others, v_max, f.time,
            )?;
        }
        if added {
            s.refine(&part.part(0.3, 1.0))?;
        } else if r.nodes.iter().all(|n| n.verdict == Verdict::Pass || tried.contains(&n.node)) {
            break;
        }
    }
    Ok(())
}

fn fire_problem(r: &FireFlowReport) -> Option<Problem> {
    let failed: Vec<_> = r.nodes.iter().filter(|n| n.verdict != Verdict::Pass).collect();
    let worst = failed.iter().min_by(|a, b| {
        let p = |n: &fire_flow::FireFlowNode| n.available.unwrap_or(-1.0);
        p(a).total_cmp(&p(b))
    })?;
    let need = format!("{} {}", fmt_trim(r.criteria.required_flow.value, 1), r.flow_unit);
    let have = worst.available.map_or("no flow could be determined".into(), |q| {
        format!("only {} {} are available", fmt_trim(q, 1), r.flow_unit)
    });
    let why = worst.limited_by.as_ref().map_or(String::new(), |l| format!(" ({})", l.describe()));
    let sustained = worst.available.is_some_and(|q| q >= r.criteria.required_flow.value * 0.999);
    Some(Problem {
        title: "Fire flow is not available".into(),
        elements: failed.iter().map(|n| Element::Net(ElementRef::new(ElementKind::Junction, n.node.clone()))).collect(),
        message: if sustained {
            format!("At {} of {} junctions {need} cannot be held over the fire duration, first at {}.", failed.len(),
                r.nodes.len(), worst.node)
        } else {
            format!("At {} of {} junctions {need} cannot be drawn. At {} {have}{why}.", failed.len(), r.nodes.len(), worst.node)
        },
        advice: "Allow larger pipes, unlock pipes on the way to these junctions, close a loop, or provide a fire pump \
                 or tank nearby.".into(),
        violation: true, limit: Some(Criterion::FireFlow),
    })
}

fn duties(m: &EpanetModel, b: &Basis, a: &Assessment) -> Vec<PumpDuty> {
    let r = &a.results;
    m.pumps.iter().filter(|p| p.tag == TAG).map(|p| {
        let ends = (r.link_idx(&p.id), r.node_idx(&p.start), r.node_idx(&p.end));
        let (mut flow, mut head) = (0.0, 0.0);
        if let (Some(l), Some(i), Some(j)) = ends {
            for t in 0..r.periods() {
                let q = r.flow.get(t, l).unwrap_or(0.0);
                if q > flow {
                    flow = q;
                    head = r.head.get(t, j).unwrap_or(0.0) - r.head.get(t, i).unwrap_or(0.0);
                }
            }
        }
        let efficiency_pct = m.energy.global_efficiency;
        let water_kw = 9.81 * b.u.sg * b.u.flow.to_lps(flow) / 1000.0 * head * b.u.len;
        PumpDuty {
            pump: p.id.clone(), curve: p.head_curve.clone(), flow, head, efficiency_pct,
            power_kw: if efficiency_pct > 0.0 { water_kw / efficiency_pct * 100.0 } else { 0.0 },
            standby: p.status == PumpStatus::Closed,
        }
    }).collect()
}

fn limits(b: &Basis) -> Vec<(Criterion, f64, Source)> {
    use Criterion::*;
    [MinPressure, MaxStaticPressure, PrvSetting, MinVelocity, MaxVelocity, MaxUnitHeadloss, MinMainDiameter, MaxWaterAge]
        .into_iter().filter_map(|c| {
            let r = b.design.resolve(c);
            Some((c, r.value?, r.source))
        }).collect()
}

/// The first few IDs of a list.
fn list<'a>(ids: impl Iterator<Item = &'a str>) -> String {
    let ids: Vec<&str> = ids.collect();
    let shown = ids.iter().take(8).copied().collect::<Vec<_>>().join(", ");
    if ids.len() > 8 { format!("{shown} and {} more", ids.len() - 8) } else { shown }
}

fn assumptions(b: &Basis, o: &Options, m: &EpanetModel, z: &Zoning) -> Vec<String> {
    let mut a = vec![
        if b.by_cost {
            "Sizes are compared by the unit rates of the project, trench and laying included.".to_owned()
        } else {
            "Sizes are compared by pipe volume, because the project has no unit rates for pipes.".to_owned()
        },
        "Pressures are designed for the full demand of every hour, also if the project lets demand fall with pressure."
            .to_owned(),
        match o.roughness {
            Roughness::Keep => "Pipes keep their roughness when their size changes.".to_owned(),
            Roughness::DesignBasis => "The roughness follows the pipe material of the design basis.".to_owned(),
        },
    ];
    if !b.unpriced.is_empty() {
        let sizes: Vec<String> = b.unpriced.iter().map(|d| fmt_trim(*d, 0)).collect();
        a.push(format!("Not used, because they have no unit rate: {} mm.", sizes.join(", ")));
    }
    if !o.locked.is_empty() {
        a.push(format!("{} pipes are locked and keep their size.", o.locked.len()));
    }
    let shut = changes::closed_pipes(m);
    if shut > 0 {
        a.push(format!("{shut} pipes are closed. Those that never open keep their size and are not checked."));
    }
    if z.zones.iter().any(|z| z.kind == ZoneKind::Reduced) {
        a.push("Without flow the pressure is that of the highest source level that is connected; pumps are not counted.".into());
        a.push("Valves stand at the upper end of the pipe. Between two junctions the ground is taken as even.".into());
        a.push("Boundary valves are closed. Connections that carry less than 5 % of the largest feed count as boundary.".into());
    }
    if z.zones.iter().any(|z| z.kind != ZoneKind::Reduced) {
        a.push(format!(
            "Pump power uses the efficiency of {} % of the energy options. Pump curves other than offered ones are \
             requirements, not products.", fmt_trim(m.energy.global_efficiency, 0)
        ));
        if z.zones.iter().any(|z| matches!(z.kind, ZoneKind::Boosted { tank: Some(_) })) {
            a.push("The balancing tank covers the daily variation of demand by the mass curve; the pumps deliver the average \
                    without controls. A full tank must shut its inlet.".into());
        }
    }
    if m.reservoirs.iter().any(|_| !z.zones.is_empty()) {
        a.push("At a reservoir the ground is taken 1 m below its lowest water level.".into());
    }
    a.extend(z.notes.iter().cloned());
    a
}
