//! Available fire flow at junctions and the check of a required fire flow, on real solver runs.
//!
//! The fire is a constant, demand-driven withdrawal on top of the consumers' demand at the chosen
//! time. It is added to a copy of the network, never to the user's model.

use std::fmt::Write as _;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::demand::Demands;
use super::graph::{Graph, UNREACHED};
use super::standards::{Criterion, Source};
use super::trace::one_way;
use crate::cancel::Job;
use crate::epanet::engine::{HydraulicSession, LinkStates, PumpState, Solved, error_text};
use crate::epanet::model::{Demand, DemandModel, EpanetModel, Pattern};
use crate::epanet::results::SimulationError;
use crate::series::format_clock;
use crate::units::FT_TO_M;
use crate::util::{csv_field, fmt_trim};

/// A limit in project units and where it comes from.
#[derive(Debug, Clone, PartialEq)]
pub struct Limit {
    pub value: f64,
    pub source: Source,
}

impl Limit {
    /// A value entered by the user.
    pub fn engineer(value: f64, reference: impl Into<String>) -> Self {
        Self { value, source: Source::Engineer(reference.into()) }
    }

    /// The design basis value of `c` in the units of `m`; `None` when none is set.
    pub fn from_design(m: &EpanetModel, c: Criterion) -> Option<Self> {
        let r = m.settings.design.resolve(c);
        let h = &m.hydraulics;
        let to_project = |v: f64| match c.unit() {
            "m" => h.pressure_unit().from_meters(v),
            "L/s" => h.flow_units.from_lps(v),
            "m/s" if !m.is_si() => v / FT_TO_M,
            _ => v,
        };
        r.value.map(|v| Self { value: to_project(v), source: r.source })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct FireFlowCriteria {
    pub required_flow: Limit,
    /// Hours for which the required flow must be sustained. Without it only one instant is checked.
    pub duration: Option<Limit>,
    /// Lowest acceptable pressure at the burning node.
    pub residual_pressure: Limit,
    /// Lowest acceptable pressure at every other junction with demand. Without it these junctions
    /// must only stay above zero, below which a demand-driven solution is impossible in reality.
    pub network_pressure: Option<Limit>,
    /// Highest acceptable velocity; without it velocities are reported but not judged.
    pub max_velocity: Option<Limit>,
}

impl FireFlowCriteria {
    /// Flow, duration and residual pressure of the project's design basis. The error lists the
    /// criteria without a value, which the user must then supply.
    pub fn from_design(m: &EpanetModel) -> Result<Self, MissingCriteria> {
        let get = |c| Limit::from_design(m, c).ok_or(c);
        match (get(Criterion::FireFlow), get(Criterion::FireDuration), get(Criterion::FirePressure)) {
            (Ok(required_flow), Ok(duration), Ok(residual_pressure)) => Ok(Self {
                required_flow, duration: Some(duration), residual_pressure, network_pressure: None, max_velocity: None,
            }),
            (q, d, p) => Err(MissingCriteria([q.err(), d.err(), p.err()].into_iter().flatten().collect())),
        }
    }
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("Enter a value for {} in the design basis: no standard value is available.", names(.0))]
pub struct MissingCriteria(pub Vec<Criterion>);

fn names(c: &[Criterion]) -> String {
    c.iter().map(|c| c.display_name()).collect::<Vec<_>>().join(", ")
}

#[derive(Debug, Clone, PartialEq)]
pub struct FireFlowOptions {
    pub criteria: FireFlowCriteria,
    /// Seconds after the start of the simulation, see [`peak_time`].
    pub time: i64,
    /// Largest flow tried, in project units. `None`: ten times the required flow.
    pub max_flow: Option<f64>,
    /// Parallel solver runs. `None`: one per processor core, at most 8.
    pub threads: Option<usize>,
}

/// What keeps the flow from being larger.
#[derive(Debug, Clone, PartialEq)]
pub enum LimitedBy {
    ResidualPressure,
    /// Pressure at another junction.
    NetworkPressure(String),
    Velocity(String),
    /// The largest flow tried is still available.
    SearchLimit,
    /// The solver finds no balanced solution above this flow.
    Solver,
    /// Every source is shut off from the node at this time.
    NoSupply,
}

/// The network while the fire is being fought.
#[derive(Debug, Clone, PartialEq)]
pub struct FireState {
    pub flow: f64,
    pub pressure: f64,
    /// Lowest pressure among the other supplied junctions with demand.
    pub lowest_other: Option<(String, f64)>,
    /// Junctions that were above their limit before the fire and are now below it.
    pub low_nodes: usize,
    pub highest_velocity: Option<(String, f64)>,
    /// Pumps outside their curve.
    pub pump_limits: Vec<(String, PumpState)>,
    pub warning: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DurationCheck {
    pub lowest_pressure: f64,
    /// Seconds after the start of the simulation.
    pub at: i64,
    /// Tanks at their minimum level at some time during the fire.
    pub empty_tanks: Vec<String>,
    pub ok: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    Fail,
    /// No valid solution exists to judge; see the notes.
    NotDetermined,
}

impl Verdict {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Pass => "Pass",
            Self::Fail => "Fail",
            Self::NotDetermined => "Not determined",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct FireFlowNode {
    pub node: String,
    /// Pressure at the chosen time without a fire.
    pub static_pressure: Option<f64>,
    /// Largest flow that keeps every limit, `None` when it could not be determined.
    pub available: Option<f64>,
    pub limited_by: Option<LimitedBy>,
    pub at_available: Option<FireState>,
    pub at_required: Option<FireState>,
    pub sustained: Option<DurationCheck>,
    pub verdict: Verdict,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FireFlowReport {
    pub criteria: FireFlowCriteria,
    pub time: i64,
    pub flow_unit: &'static str,
    pub pressure_unit: &'static str,
    pub velocity_unit: &'static str,
    /// In the order the nodes were given.
    pub nodes: Vec<FireFlowNode>,
}

impl FireFlowReport {
    pub fn count(&self, v: Verdict) -> usize {
        self.nodes.iter().filter(|n| n.verdict == v).count()
    }

    pub fn to_csv(&self) -> String {
        let (q, p, v) = (self.flow_unit, self.pressure_unit, self.velocity_unit);
        let mut s = format!(
            "Node,Static pressure ({p}),Available flow ({q}),Limited by,Required flow ({q}),Pressure at required flow ({p}),\
             Lowest other pressure ({p}),Lowest other node,Highest velocity ({v}),Highest velocity link,\
             Lowest pressure over duration ({p}),Result,Notes\n"
        );
        let num = |v: Option<f64>| v.map_or(String::new(), |v| fmt_trim(v, 3));
        for n in &self.nodes {
            let at = n.at_required.as_ref();
            let other = at.and_then(|a| a.lowest_other.as_ref());
            let fast = at.and_then(|a| a.highest_velocity.as_ref());
            let row = [
                csv_field(&n.node), num(n.static_pressure), num(n.available),
                csv_field(&n.limited_by.as_ref().map_or(String::new(), LimitedBy::describe)),
                num(Some(self.criteria.required_flow.value)), num(at.map(|a| a.pressure)),
                num(other.map(|o| o.1)), csv_field(other.map_or("", |o| &o.0)),
                num(fast.map(|o| o.1)), csv_field(fast.map_or("", |o| &o.0)),
                num(n.sustained.as_ref().map(|d| d.lowest_pressure)),
                n.verdict.label().to_owned(), csv_field(&n.notes.join(" ")),
            ];
            let _ = writeln!(s, "{}", row.join(","));
        }
        s
    }
}

impl LimitedBy {
    pub fn describe(&self) -> String {
        match self {
            Self::ResidualPressure => "Pressure at the node".into(),
            Self::NetworkPressure(id) => format!("Pressure at {id}"),
            Self::Velocity(id) => format!("Velocity in {id}"),
            Self::SearchLimit => "Largest flow tried".into(),
            Self::Solver => "No balanced solution above this flow".into(),
            Self::NoSupply => "No open connection to a source".into(),
        }
    }
}

/// Time of the highest total demand, in seconds after the start.
pub fn peak_time(m: &EpanetModel) -> i64 {
    Demands::new(m).peak().0
}

fn invalid(text: impl Into<String>) -> SimulationError {
    SimulationError::new(0, text)
}

/// Checks every junction in `nodes`, or all junctions when it is empty.
pub fn analyze(
    m: &EpanetModel, nodes: &[String], options: &FireFlowOptions, job: &Job,
) -> Result<FireFlowReport, SimulationError> {
    let c = &options.criteria;
    let q = c.required_flow.value;
    if !(q > 0.0 && q.is_finite()) {
        return Err(invalid("The required fire flow must be greater than zero."));
    }
    if options.max_flow.is_some_and(|v| !(v >= q && v.is_finite())) {
        return Err(invalid("The largest flow to try must not be below the required fire flow."));
    }
    if !c.residual_pressure.value.is_finite() || c.duration.as_ref().is_some_and(|d| !(d.value > 0.0 && d.value <= 1e4)) {
        return Err(invalid("The residual pressure or the fire duration is not a usable number."));
    }
    if !(0..=m.times.duration.max(0)).contains(&options.time) {
        return Err(invalid(format!("{} is outside the simulated period.", format_clock(options.time))));
    }
    // The solver scales every demand by this factor, so a zero would also cancel the fire.
    if !(m.hydraulics.demand_multiplier > 0.0) {
        return Err(invalid("The demand multiplier must be greater than zero for a fire flow analysis."));
    }
    let graph = Graph::epanet(m);
    let all: Vec<String>;
    let nodes = if nodes.is_empty() {
        all = m.junctions.iter().map(|j| j.id.clone()).collect();
        &all
    } else {
        nodes
    };
    let mut copy = m.clone();
    let mut pattern = "FIRE".to_owned();
    while copy.pattern(&pattern).is_some() {
        pattern.push('_');
    }
    let mut targets = Vec::with_capacity(nodes.len());
    for id in nodes {
        let n = graph.node(id).filter(|n| *n < m.junctions.len())
            .ok_or_else(|| invalid(format!("\"{id}\" is not a junction: fire flow is taken from junctions.")))?;
        let demands = &mut copy.junctions[n].demands;
        targets.push((n, m.junctions[n].demands.len()));
        if demands.len() == m.junctions[n].demands.len() {
            demands.push(Demand { base: 0.0, pattern: pattern.clone(), category: "Fire".into() });
        }
    }
    copy.patterns.push(Pattern { id: pattern, multipliers: vec![1.0], ..Pattern::default() });

    let average = Demands::new(m);
    let shared = Shared {
        m, copy: &copy, graph: &graph, o: options,
        one_way: one_way(m),
        consumers: m.junctions.iter().map(|j| average.average(j) > 0.0).collect(),
    };
    let nodes = sweep(options.threads, targets.len(), job, || Fire::open(&shared), |f, i| {
        let (n, category) = targets[i];
        f.junction(n, category, job)
    })?;
    let h = &m.hydraulics;
    Ok(FireFlowReport {
        criteria: c.clone(),
        time: options.time,
        flow_unit: h.flow_units.label(),
        pressure_unit: h.pressure_unit().label(),
        velocity_unit: h.flow_units.velocity_label(),
        nodes,
    })
}

/// Runs `work(state, 0..n)` on a bounded number of threads, each with its own `open()` state, and
/// returns the results in order. The first error or a cancelled job ends the sweep.
pub(crate) fn sweep<S, R: Send>(
    threads: Option<usize>, n: usize, job: &Job, open: impl Fn() -> Result<S, SimulationError> + Sync,
    work: impl Fn(&mut S, usize) -> Result<R, SimulationError> + Sync,
) -> Result<Vec<R>, SimulationError> {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let threads = threads.unwrap_or(cores.min(8)).clamp(1, n.max(1));
    let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build()
        .map_err(|e| invalid(format!("The parallel runs could not start: {e}")))?;
    let (next, done) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let parts = pool.broadcast(|_| {
        let mut out = Vec::new();
        let mut run = || -> Result<(), SimulationError> {
            let mut state = open()?;
            loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= n {
                    return Ok(());
                }
                if job.is_cancelled() {
                    return Err(cancelled());
                }
                out.push((i, work(&mut state, i)?));
                job.set_progress((done.fetch_add(1, Ordering::Relaxed) + 1) as f64 / n as f64);
            }
        };
        let r = run();
        if r.is_err() {
            // Nothing is reported after an error, so the other threads need not go on.
            next.store(n, Ordering::Relaxed);
        }
        r.map(|()| out)
    });
    let mut all: Vec<Option<R>> = (0..n).map(|_| None).collect();
    for part in parts {
        for (i, r) in part? {
            all[i] = Some(r);
        }
    }
    all.into_iter().collect::<Option<Vec<R>>>().ok_or_else(cancelled)
}

pub(crate) fn cancelled() -> SimulationError {
    SimulationError::new(SimulationError::CANCELLED, "Analysis cancelled")
}

struct Shared<'a> {
    m: &'a EpanetModel,
    /// The network with a fire demand category at every target.
    copy: &'a EpanetModel,
    graph: &'a Graph,
    o: &'a FireFlowOptions,
    one_way: Vec<bool>,
    /// Junctions with demand.
    consumers: Vec<bool>,
}

/// One open network and its state at the chosen time without a fire.
struct Fire<'a> {
    x: &'a Shared<'a>,
    s: HydraulicSession,
    /// Pressures before the fire, with the project's own demand model.
    static_pressure: Vec<f64>,
    states: LinkStates,
    /// Consumers whose pressure is judged: supplied and above the limit before the fire.
    judged: Vec<usize>,
    supplied: Vec<bool>,
    base: Solved,
}

struct Trial {
    state: FireState,
    /// Smallest relative distance to a limit; negative when one is broken.
    margin: f64,
    limited_by: LimitedBy,
}

/// Why a flow has no usable solution.
struct NoSolution(String);

impl<'a> Fire<'a> {
    fn open(x: &'a Shared<'a>) -> Result<Self, SimulationError> {
        let s = HydraulicSession::open(x.copy)?;
        let mut f = Self {
            x, states: s.link_states(), s,
            static_pressure: Vec::new(), judged: Vec::new(), supplied: Vec::new(),
            base: Solved { time: 0, warning: 0 },
        };
        f.settle()?;
        f.static_pressure = (0..x.graph.nodes.len()).map(|n| f.s.pressure(n)).collect();
        let g = x.graph;
        let sources = x.m.junctions.len()..g.nodes.len();
        let open = |l: usize, from: usize| {
            f.s.is_open(l) && (!x.one_way[l] || g.ends[l].is_some_and(|(a, _)| a == from))
        };
        f.supplied = g.reach(sources, |l, from, _| open(l, from)).iter().map(|v| *v != UNREACHED).collect();
        // The fire is demand-driven, so its reference state is too.
        f.demand_driven()?;
        let floor = x.o.criteria.network_pressure.as_ref().map_or(0.0, |l| l.value);
        f.judged = (0..x.m.junctions.len())
            .filter(|&n| x.consumers[n] && f.supplied[n] && f.s.pressure(n) >= floor)
            .collect();
        Ok(f)
    }

    /// Runs the simulation without a fire up to the chosen time.
    fn settle(&mut self) -> Result<(), SimulationError> {
        let h = &self.x.m.hydraulics;
        self.s.set_demand_model(h.demand_model, h.minimum_pressure, h.required_pressure, h.pressure_exponent)?;
        self.s.set_end(self.x.o.time)?;
        self.s.init()?;
        loop {
            self.base = self.s.solve()?;
            if self.base.time >= self.x.o.time {
                break;
            }
            if self.s.advance()? <= 0 {
                return Err(invalid(format!(
                    "The simulation stops at {} because the hydraulics do not balance. Correct the network first.",
                    format_clock(self.base.time)
                )));
            }
        }
        self.states = self.s.link_states();
        Ok(())
    }

    fn demand_driven(&mut self) -> Result<Solved, SimulationError> {
        if self.x.m.hydraulics.demand_model == DemandModel::Dda {
            return Ok(self.base);
        }
        self.s.set_demand_model(DemandModel::Dda, 0.0, 0.0, 0.5)?;
        self.s.solve()
    }

    fn set_fire(&mut self, n: usize, category: usize, flow: f64) -> Result<(), SimulationError> {
        self.s.set_base_demand(n, category, flow / self.x.m.hydraulics.demand_multiplier)
    }

    fn trial(&mut self, n: usize, category: usize, flow: f64) -> Result<Result<Trial, NoSolution>, SimulationError> {
        self.s.restore(&self.states)?;
        self.set_fire(n, category, flow)?;
        match self.s.solve() {
            Ok(r) if r.unbalanced() => Ok(Err(NoSolution(error_text(r.warning)))),
            Ok(r) => Ok(Ok(self.judge(n, flow, r))),
            Err(e) => {
                // A failed solution leaves unusable flows behind.
                self.set_fire(n, category, 0.0)?;
                self.settle()?;
                self.demand_driven()?;
                Ok(Err(NoSolution(e.message)))
            }
        }
    }

    fn judge(&self, n: usize, flow: f64, r: Solved) -> Trial {
        let c = &self.x.o.criteria;
        let g = self.x.graph;
        // One metre of water in the project's unit: keeps the relative distance finite at zero.
        let unit = self.x.m.hydraulics.pressure_unit().from_meters(1.0);
        let distance = |p: f64, limit: f64| (p - limit) / limit.abs().max(unit);
        let pressure = self.s.pressure(n);
        let floor = c.network_pressure.as_ref().map_or(0.0, |l| l.value);
        let (mut lowest, mut low_nodes) = (None::<(usize, f64)>, 0);
        for &i in self.judged.iter().filter(|&&i| i != n) {
            let p = self.s.pressure(i);
            low_nodes += usize::from(p < floor);
            if lowest.is_none_or(|(_, q)| p < q) {
                lowest = Some((i, p));
            }
        }
        let velocities = (0..g.links.len()).map(|l| (l, self.s.velocity(l)));
        let fastest = velocities.max_by(|a, b| a.1.total_cmp(&b.1)).filter(|v| v.1 > 0.0);

        let mut margin = (distance(pressure, c.residual_pressure.value), LimitedBy::ResidualPressure);
        if let Some((i, p)) = lowest.filter(|(_, p)| distance(*p, floor) < margin.0) {
            margin = (distance(p, floor), LimitedBy::NetworkPressure(g.nodes[i].clone()));
        }
        if let (Some(limit), Some((l, v))) = (&c.max_velocity, fastest) {
            let d = 1.0 - v / limit.value.max(1e-9);
            if d < margin.0 {
                margin = (d, LimitedBy::Velocity(g.links[l].clone()));
            }
        }
        let limits = |l: usize| (self.s.is_pump(l)).then(|| (g.links[l].clone(), self.s.pump_state(l)));
        Trial {
            state: FireState {
                flow, pressure, low_nodes,
                lowest_other: lowest.map(|(i, p)| (g.nodes[i].clone(), p)),
                highest_velocity: fastest.map(|(l, v)| (g.links[l].clone(), v)),
                pump_limits: (0..g.links.len()).filter_map(limits)
                    .filter(|(_, s)| matches!(s, PumpState::BeyondCurve | PumpState::CannotDeliverHead)).collect(),
                warning: (r.warning != 0).then(|| error_text(r.warning)),
            },
            margin: margin.0,
            limited_by: margin.1,
        }
    }

    fn junction(&mut self, n: usize, category: usize, job: &Job) -> Result<FireFlowNode, SimulationError> {
        let o = self.x.o;
        let mut out = FireFlowNode {
            node: self.x.graph.nodes[n].clone(),
            static_pressure: self.supplied[n].then(|| self.static_pressure[n]),
            available: None, limited_by: None, at_available: None, at_required: None, sustained: None,
            verdict: Verdict::NotDetermined,
            notes: Vec::new(),
        };
        if !self.supplied[n] {
            out.available = Some(0.0);
            out.limited_by = Some(LimitedBy::NoSupply);
            out.verdict = Verdict::Fail;
            out.notes.push("Closed links cut the node off from every tank and reservoir at this time.".into());
            return Ok(out);
        }
        if self.base.unbalanced() {
            out.notes.push(format!("Even without a fire the solver reports: {}.", error_text(self.base.warning)));
            return Ok(out);
        }
        let required = o.criteria.required_flow.value;
        let at_required = self.trial(n, category, required)?;
        self.search(n, category, &at_required, &mut out, job)?;
        match at_required {
            Err(NoSolution(why)) => out.notes.push(format!("The required flow has no valid solution: {why}.")),
            Ok(t) => {
                let mut ok = t.margin >= -1e-6;
                if ok && let Some(d) = &o.criteria.duration {
                    match self.sustain(n, category, required, (d.value * 3600.0).round() as i64, job)? {
                        Ok(check) => {
                            ok = check.ok;
                            if !check.empty_tanks.is_empty() {
                                out.notes.push(format!("Tanks run empty during the fire: {}.", check.empty_tanks.join(", ")));
                            }
                            out.sustained = Some(check);
                            out.verdict = if ok { Verdict::Pass } else { Verdict::Fail };
                        }
                        Err(NoSolution(why)) => {
                            out.notes.push(format!("The flow could not be followed over the fire duration: {why}."));
                        }
                    }
                } else {
                    out.verdict = if ok { Verdict::Pass } else { Verdict::Fail };
                }
                for (id, s) in &t.state.pump_limits {
                    out.notes.push(match s {
                        PumpState::BeyondCurve => format!(
                            "Pump {id} runs beyond the end of its curve at the required flow; its head there is extrapolated."
                        ),
                        _ => format!("Pump {id} cannot deliver the head at the required flow and stands still."),
                    });
                }
                if let Some(w) = &t.state.warning {
                    out.notes.push(format!("At the required flow the solver reports: {w}."));
                }
                out.at_required = Some(t.state);
            }
        }
        self.set_fire(n, category, 0.0)?;
        Ok(out)
    }

    /// Finds the largest flow with a non-negative margin between 0 and the search limit.
    fn search(
        &mut self, n: usize, category: usize, at_required: &Result<Trial, NoSolution>, out: &mut FireFlowNode, job: &Job,
    ) -> Result<(), SimulationError> {
        let o = self.x.o;
        let required = o.criteria.required_flow.value;
        let cap = o.max_flow.unwrap_or(10.0 * required);
        let zero = match self.trial(n, category, 0.0)? {
            Ok(t) => t,
            Err(NoSolution(why)) => {
                out.notes.push(format!("Without a fire the demand-driven solution fails: {why}."));
                return Ok(());
            }
        };
        if zero.margin < 0.0 {
            out.available = Some(0.0);
            out.limited_by = Some(zero.limited_by);
            out.at_available = Some(zero.state);
            out.notes.push("The limit is already broken without a fire.".into());
            return Ok(());
        }
        // Invariant: `low` keeps every limit and the flow `high.0` does not.
        let mut low = zero;
        let mut high: (f64, Option<f64>, LimitedBy);
        let mut q = required;
        let mut first = Some(at_required);
        loop {
            let owned;
            let t = match first.take() {
                Some(t) => t,
                None => {
                    owned = self.trial(n, category, q)?;
                    &owned
                }
            };
            match t {
                Ok(t) if t.margin >= 0.0 => {
                    low = Trial { state: t.state.clone(), margin: t.margin, limited_by: t.limited_by.clone() };
                    if q >= cap {
                        out.available = Some(q);
                        out.limited_by = Some(LimitedBy::SearchLimit);
                        out.at_available = Some(low.state);
                        return Ok(());
                    }
                    q = (q * 2.0).min(cap);
                }
                Ok(t) => {
                    high = (q, Some(t.margin), t.limited_by.clone());
                    break;
                }
                Err(_) => {
                    high = (q, None, LimitedBy::Solver);
                    break;
                }
            }
        }
        // Regula falsi with the Illinois correction; plain halving when it stalls or when the
        // upper end has no solution to interpolate with.
        let tolerance = (1e-5 * required).max(self.x.m.hydraulics.flow_units.from_lps(1e-4));
        let (mut f_low, mut f_high) = (low.margin, high.1);
        for i in 0..60 {
            let (a, b) = (low.state.flow, high.0);
            if b - a <= tolerance || low.margin < 1e-6 {
                break;
            }
            if job.is_cancelled() {
                return Err(cancelled());
            }
            let secant = f_high.map(|f| a + (b - a) * f_low / (f_low - f)).filter(|_| i % 4 != 3);
            let q = secant.map_or(0.5 * (a + b), |q| q.clamp(a + 0.01 * (b - a), b - 0.01 * (b - a)));
            match self.trial(n, category, q)? {
                Ok(t) if t.margin >= 0.0 => {
                    f_low = t.margin;
                    f_high = f_high.map(|f| 0.5 * f);
                    low = t;
                }
                Ok(t) => {
                    f_low *= 0.5;
                    f_high = Some(t.margin);
                    high = (q, Some(t.margin), t.limited_by);
                }
                Err(_) => {
                    f_high = None;
                    high = (q, None, LimitedBy::Solver);
                }
            }
        }
        match (&high.2, high.1) {
            (LimitedBy::Solver, _) => {
                let note = "Above the available flow the solver finds no balanced solution; the real capacity may differ.";
                out.notes.push(note.into());
            }
            (_, Some(f)) if low.margin - f > 0.02 && high.0 - low.state.flow <= 2.0 * tolerance => {
                out.notes.push("At the available flow a pump or valve changes state and the pressure drops at once.".into());
            }
            _ => {}
        }
        out.available = Some(low.state.flow);
        out.limited_by = Some(high.2);
        out.at_available = Some(low.state);
        Ok(())
    }

    /// Follows the required flow from the chosen time to the end of the fire.
    fn sustain(
        &mut self, n: usize, category: usize, flow: f64, seconds: i64, job: &Job,
    ) -> Result<Result<DurationCheck, NoSolution>, SimulationError> {
        let tanks: Vec<(usize, f64)> = self.x.m.tanks.iter()
            .filter_map(|t| Some((self.s.node(&t.id)?, t.elevation + t.min_level)))
            .collect();
        let end = self.x.o.time + seconds;
        let mut check = DurationCheck { lowest_pressure: f64::INFINITY, at: end, empty_tanks: Vec::new(), ok: true };
        let mut empty = vec![false; tanks.len()];
        self.set_fire(n, category, 0.0)?;
        self.settle()?;
        self.demand_driven()?;
        self.s.restore(&self.states)?;
        self.set_fire(n, category, flow)?;
        self.s.set_end(end)?;
        let mut failure = None;
        loop {
            if job.is_cancelled() {
                return Err(cancelled());
            }
            let r = match self.s.solve() {
                Ok(r) if r.unbalanced() => {
                    failure = Some(format!("at {}: {}", format_clock(r.time), error_text(r.warning)));
                    break;
                }
                Ok(r) => r,
                Err(e) => {
                    failure = Some(e.message);
                    break;
                }
            };
            let t = self.judge(n, flow, r);
            check.ok &= t.margin >= -1e-6;
            if t.state.pressure < check.lowest_pressure {
                (check.lowest_pressure, check.at) = (t.state.pressure, r.time);
            }
            for (e, &(i, bottom)) in empty.iter_mut().zip(&tanks) {
                *e |= self.s.head(i) <= bottom + 1e-3;
            }
            if self.s.advance()? <= 0 {
                break;
            }
        }
        // Back to the chosen time for the next junction.
        self.set_fire(n, category, 0.0)?;
        self.settle()?;
        self.demand_driven()?;
        if let Some(why) = failure {
            return Ok(Err(NoSolution(why)));
        }
        check.empty_tanks = tanks.iter().zip(empty).filter(|(_, e)| *e)
            .map(|((i, _), _)| self.s.node_ids[*i].clone()).collect();
        Ok(Ok(check))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::graph::fixtures::{junction, pipe, sample, water};
    use crate::analysis::standards::DesignStandard;
    use crate::epanet::engine::EpanetEngine;
    use crate::epanet::model::{Reservoir, Tank};
    use crate::geometry::Point2;

    fn criteria(flow: f64, pressure: f64) -> FireFlowCriteria {
        FireFlowCriteria {
            required_flow: Limit::engineer(flow, "test"), duration: None,
            residual_pressure: Limit::engineer(pressure, "test"), network_pressure: None, max_velocity: None,
        }
    }

    fn options(c: FireFlowCriteria, time: i64) -> FireFlowOptions {
        FireFlowOptions { criteria: c, time, max_flow: None, threads: Some(3) }
    }

    /// Pressure at `node` and time `t` of an ordinary full run in which the junction draws `flow`
    /// more during that pattern period only.
    fn rerun(m: &EpanetModel, node: &str, flow: f64, t: i64) -> f64 {
        let mut c = m.clone();
        let n = (c.times.duration / c.times.pattern_step + 1) as usize;
        let mut f = vec![0.0; n];
        f[(t / c.times.pattern_step) as usize] = 1.0;
        c.patterns.push(Pattern { id: "HOUR".into(), multipliers: f, ..Pattern::default() });
        c.hydraulics.demand_model = DemandModel::Dda;
        let base = flow / c.hydraulics.demand_multiplier;
        c.junction_mut(node).unwrap().demands.push(Demand { base, pattern: "HOUR".into(), category: "X".into() });
        let r = EpanetEngine::run(&c).unwrap();
        let p = r.times.iter().position(|x| *x == t).unwrap();
        r.pressure.get(p, r.node_idx(node).unwrap()).unwrap()
    }

    #[test]
    fn single_main_matches_the_hazen_williams_formula() {
        let mut m = water();
        m.reservoirs.push(Reservoir::new("R", Point2::new(0.0, 0.0), 50.0));
        m.junctions.push(junction("J", 1000.0, 0.0, 0.0, 0.0));
        m.pipes.push(pipe("P", "R", "J", 1000.0, 200.0));
        m.hydraulics.accuracy = 1e-6;
        let r = analyze(&m, &[], &options(criteria(40.0, 15.0), 0), &Job::default()).unwrap();
        // h = 10.67 L Q^1.852 / (C^1.852 D^4.871) with h = 50 - 15 m, C = 100.
        let q = (35.0 * 100f64.powf(1.852) * 0.2f64.powf(4.871) / (10.67 * 1000.0)).powf(1.0 / 1.852) * 1000.0;
        let n = &r.nodes[0];
        assert!((n.available.unwrap() / q - 1.0).abs() < 2e-3, "{:?} vs {q}", n.available);
        assert_eq!(n.limited_by, Some(LimitedBy::ResidualPressure));
        assert!((n.at_available.as_ref().unwrap().pressure - 15.0).abs() < 0.01);
        assert_eq!((n.verdict, n.static_pressure), (Verdict::Pass, Some(50.0)));
        // The same network cannot supply 5 % more than that.
        let r = analyze(&m, &["J".into()], &options(criteria(q * 1.05, 15.0), 0), &Job::default()).unwrap();
        assert_eq!(r.nodes[0].verdict, Verdict::Fail);
        assert!(r.nodes[0].at_required.as_ref().unwrap().pressure < 15.0);
        assert!(r.to_csv().lines().nth(1).unwrap().starts_with("J,50,"));
    }

    #[test]
    fn found_flow_reproduces_the_residual_pressure_in_full_runs() {
        for (name, nodes, flow, limit) in [
            ("Net1", &["32", "13", "11"][..], 800.0, 40.0),
            ("Net2", &["7", "16", "23"][..], 500.0, 20.0),
            ("Net3", &["101", "203", "113"][..], 500.0, 20.0),
            ("uyuflow_EPANET_Showcase", &["J5", "J2"][..], 5.0, 36.5),
        ] {
            let m = sample(name);
            let t = peak_time(&m);
            let ids: Vec<String> = nodes.iter().map(|s| (*s).to_owned()).collect();
            let r = analyze(&m, &ids, &options(criteria(flow, limit), t), &Job::default()).unwrap();
            let mut at_limit = 0;
            for n in &r.nodes {
                let (q, state) = (n.available.unwrap(), n.at_available.as_ref().unwrap());
                let p = rerun(&m, &n.node, q, t);
                assert!((p - state.pressure).abs() < 0.1, "{name} {}: {p} vs {}", n.node, state.pressure);
                if n.limited_by == Some(LimitedBy::ResidualPressure) && q > 0.0 {
                    assert!((p - limit).abs() < 0.1, "{name} {}: {p} at {q}", n.node);
                    at_limit += 1;
                }
                let required = rerun(&m, &n.node, flow, t);
                let reported = n.at_required.as_ref().unwrap().pressure;
                assert!((required - reported).abs() < 0.1, "{name} {}: {required} vs {reported}", n.node);
            }
            assert!(at_limit > 0, "{name}: no junction is limited by its own pressure: {:?}", r.nodes);
        }
    }

    #[test]
    fn a_tank_too_small_for_the_duration_fails_the_check() {
        let mut m = water();
        // 10 m wide and 5 m deep: 392.7 m³, empty after 2.18 h at 50 L/s.
        m.tanks.push(Tank {
            id: "Depo".into(), elevation: 40.0, init_level: 5.0, max_level: 5.0, diameter: 10.0, ..Tank::default()
        });
        m.junctions.push(junction("J", 100.0, 0.0, 0.0, 0.0));
        m.pipes.push(pipe("P", "Depo", "J", 100.0, 400.0));
        m.times.duration = 3600;
        let mut c = criteria(50.0, 10.0);
        c.duration = Some(Limit::engineer(2.0, "test"));
        let r = analyze(&m, &[], &options(c.clone(), 0), &Job::default()).unwrap();
        assert_eq!(r.nodes[0].verdict, Verdict::Pass, "{:?}", r.nodes[0]);
        c.duration = Some(Limit::engineer(3.0, "test"));
        let r = analyze(&m, &[], &options(c, 0), &Job::default()).unwrap();
        assert_ne!(r.nodes[0].verdict, Verdict::Pass, "{:?}", r.nodes[0]);
        assert!(r.nodes[0].at_required.as_ref().unwrap().pressure > 10.0);
    }

    #[test]
    fn unbalanced_and_cut_off_nodes_never_pass() {
        let mut m = sample("Net1");
        m.hydraulics.trials = 1;
        m.hydraulics.accuracy = 1e-9;
        m.times.duration = 0;
        let r = analyze(&m, &["32".into()], &options(criteria(1.0, 1.0), 0), &Job::default()).unwrap();
        assert_eq!(r.nodes[0].verdict, Verdict::NotDetermined);
        assert!(!r.nodes[0].notes.is_empty());

        let mut m = water();
        m.reservoirs.push(Reservoir::new("R", Point2::new(0.0, 0.0), 50.0));
        m.junctions = vec![junction("A", 100.0, 0.0, 0.0, 1.0), junction("B", 200.0, 0.0, 0.0, 0.0)];
        m.pipes = vec![pipe("1", "R", "A", 100.0, 200.0), pipe("2", "A", "B", 100.0, 200.0)];
        m.pipes[1].status = crate::epanet::model::PipeStatus::Closed;
        let r = analyze(&m, &["B".into()], &options(criteria(5.0, 10.0), 0), &Job::default()).unwrap();
        assert_eq!((r.nodes[0].verdict, r.nodes[0].available), (Verdict::Fail, Some(0.0)));
        assert_eq!(r.nodes[0].limited_by, Some(LimitedBy::NoSupply));
    }

    #[test]
    fn bad_input_and_missing_criteria_are_reported() {
        let mut m = sample("Net1");
        m.settings.design = crate::analysis::standards::DesignSettings::new(DesignStandard::Ilbank);
        let e = FireFlowCriteria::from_design(&m).unwrap_err();
        assert!(e.0.contains(&Criterion::FireFlow), "{e}");
        let o = options(criteria(100.0, 20.0), 0);
        for (ids, o) in [
            (vec!["yok".to_owned()], o.clone()),
            (vec!["2".to_owned()], o.clone()),
            (vec![], FireFlowOptions { time: 25 * 3600, ..o.clone() }),
            (vec![], options(criteria(0.0, 20.0), 0)),
            (vec![], options(criteria(f64::NAN, 20.0), 0)),
        ] {
            assert!(!analyze(&m, &ids, &o, &Job::default()).unwrap_err().message.is_empty());
        }
        let job = Job::default();
        job.cancel();
        assert!(analyze(&m, &[], &o, &job).unwrap_err().is_cancelled());
    }
}
