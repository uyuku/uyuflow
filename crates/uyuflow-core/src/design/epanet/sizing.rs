//! Choice of commercial pipe sizes on real solver runs.
//!
//! 1. Start: demand is led to the nearest source along the shortest routes, and every pipe gets the
//!    smallest size that carries its share within the velocity and head loss limits.
//! 2. Enlarge: the pipes that lift the missing pressures most per cost, found from the linearised
//!    network equations, until every limit holds.
//! 3. Shrink: every pipe that can be smaller while all limits still hold, dearest relief first.
//!
//! The present diameters of pipes that may change are never used, so a second design of the same
//! network gives the same sizes.

use std::cmp::Reverse;
use std::collections::HashMap;

use super::DesignError;
use super::basis::Basis;
use super::linear::Laplacian;
use crate::analysis::demand::Demands;
use crate::analysis::graph::{Graph, UNREACHED};
use crate::analysis::trace::{controlled, initially_closed, one_way};
use crate::cancel::Job;
use crate::epanet::engine::{HydraulicSession, LinkStates, PumpState};
use crate::epanet::model::{Demand, DemandModel, EpanetModel, Pattern};
use crate::series::Series;

/// Reserve against rounding between two solver runs, in metres of water and as a share of a limit.
const MARGIN: f64 = 0.02;
const SHARE: f64 = 1e-4;
/// Pipes times solutions up to which each trial covers the whole simulation. Larger networks are
/// sized for the governing hours and then checked over the whole simulation.
const WHOLE_RUN: i64 = 12_000;
/// Work spent on exchanging sizes between pipes, and most work expected of a second descent from
/// the largest sizes, in links times solutions. A solution costs as much as [`FIXED`] links more.
const EXCHANGE: usize = 3_000_000;
const DESCENT: usize = 12_000_000;
const FIXED: usize = 30;
/// Number of pipes up to which sizes are reduced one by one and exchanged.
const SMALL: usize = 300;

/// Pipes that share one size: a pipe and the short pipes in front of its stations.
struct Var {
    pipes: Vec<usize>,
    length: f64,
}

/// Head and flow of the whole simulation in metres and L/s, in graph order.
pub(super) struct Record {
    pub times: Vec<i64>,
    pub head: Series,
    pub flow: Series,
    /// Lowest and highest pressure of each junction while it is supplied, in metres of water.
    pub low: Vec<f64>,
    pub high: Vec<f64>,
    /// Junctions without an open way to a source at some time.
    pub cut_off: Vec<bool>,
    pub opened: Vec<bool>,
}

struct Case {
    s: HydraulicSession,
    /// One instant, or the whole simulation.
    at: Option<i64>,
    /// Fire: node, demand category and demand in project units.
    fire: Option<(usize, usize, f64)>,
    states: LinkStates,
    /// Least pressure per junction; minus infinity where none is asked for.
    need: Vec<f64>,
    v_max: f64,
    j_max: f64,
    /// Solutions that did not balance in the first run and are therefore not held against a trial.
    unbalanced: usize,
    /// Solutions of the last visit that did not balance.
    skipped: usize,
}

#[derive(PartialEq, Clone, Copy)]
enum Visit {
    Complete,
    Stopped,
    /// No usable solution.
    Failed,
}

impl Case {
    /// Solves the case and hands every solution to `f`, which returns `false` to stop.
    fn visit(&mut self, mut f: impl FnMut(&HydraulicSession, i64) -> bool) -> Result<Visit> {
        if self.at.is_some() {
            for attempt in 0..2 {
                self.s.restore(&self.states)?;
                match self.s.solve() {
                    Ok(r) if !r.unbalanced() => {
                        return Ok(if f(&self.s, r.time) { Visit::Complete } else { Visit::Stopped });
                    }
                    // Link states and flows of other sizes can keep the solver from converging.
                    _ if attempt == 0 => self.settle()?,
                    _ => {}
                }
            }
            return Ok(Visit::Failed);
        }
        self.s.init()?;
        self.skipped = 0;
        loop {
            match self.s.solve() {
                Ok(r) if r.unbalanced() => {
                    self.skipped += 1;
                    if self.skipped > self.unbalanced {
                        return Ok(Visit::Failed);
                    }
                }
                Ok(r) => if !f(&self.s, r.time) {
                    return Ok(Visit::Stopped);
                },
                Err(_) => return Ok(Visit::Failed),
            }
            if self.s.advance()? <= 0 {
                return Ok(Visit::Complete);
            }
        }
    }

    /// Runs up to the instant with the present sizes, so that tank levels and link states fit them.
    fn settle(&mut self) -> Result<()> {
        let Some(at) = self.at else { return Ok(()) };
        if let Some((node, category, _)) = self.fire {
            self.s.set_base_demand(node, category, 0.0)?;
        }
        self.s.set_end(at)?;
        self.s.init()?;
        while self.s.solve()?.time < at && self.s.advance()? > 0 {}
        self.states = self.s.link_states();
        if let Some((node, category, q)) = self.fire {
            self.s.set_base_demand(node, category, q)?;
        }
        Ok(())
    }
}

/// What the judgement of a solution needs; constant during sizing.
struct Net<'b> {
    b: &'b Basis,
    g: Graph,
    /// Variable of each pipe.
    of: Vec<Option<usize>>,
    /// Lengths in metres.
    length: Vec<f64>,
    node_at: Vec<usize>,
    link_at: Vec<usize>,
    one_way: Vec<bool>,
    pumps: std::ops::Range<usize>,
    /// Variables that break a flow limit even with the largest size. They keep it and are not
    /// judged, or no other pipe could ever be made smaller.
    hopeless: Vec<bool>,
    equations: Laplacian,
}

/// State of all limits at the present sizes.
struct Look {
    /// Smallest size index of each variable that keeps velocity and head loss at the present flow.
    least: Vec<usize>,
    /// Sum of missing pressures.
    missing: f64,
    /// Rise of the weighted pressures if the head loss of the variable vanished.
    lever: Vec<f64>,
    failed: bool,
    /// Variables above a flow limit although they have the largest size.
    stuck: Vec<usize>,
}

pub(super) struct Sizer<'b> {
    net: Net<'b>,
    pub m: EpanetModel,
    vars: Vec<Var>,
    size: Vec<usize>,
    /// The first case is the whole simulation; `active` lists those that govern the sizes.
    cases: Vec<Case>,
    active: Vec<usize>,
    whole: bool,
    consumers: Vec<bool>,
    peak: i64,
    /// Solutions so far.
    solved: usize,
    /// Variable whose size is not to be changed at the moment.
    held: Option<usize>,
}

type Result<T> = std::result::Result<T, DesignError>;

impl<'b> Sizer<'b> {
    /// `free` tells which pipes may change; `follows` names for a short station pipe the pipe whose
    /// size it takes.
    pub fn new(
        mut m: EpanetModel, b: &'b Basis, free: impl Fn(&str) -> bool, follows: &HashMap<String, String>,
    ) -> Result<Self> {
        let g = Graph::epanet(&m);
        let np = m.pipes.len();
        let (closed, directed, ruled) = (initially_closed(&m), one_way(&m), controlled(&m));
        // A pipe that is shut for good has no flow to be sized for.
        let open: Vec<bool> = (0..g.links.len()).map(|l| !closed[l] || ruled.contains(g.links[l].as_str())).collect();
        let mut of: Vec<Option<usize>> = vec![None; np];
        let mut vars: Vec<Var> = Vec::new();
        for (i, p) in m.pipes.iter().enumerate() {
            let length = p.length * b.u.len;
            if !follows.contains_key(&p.id) && free(&p.id) && open[i] {
                of[i] = Some(vars.len());
                vars.push(Var { pipes: vec![i], length });
            }
        }
        for (i, p) in m.pipes.iter().enumerate() {
            let Some(leader) = follows.get(&p.id) else { continue };
            let Some(l) = g.link(leader).filter(|l| *l < np) else { continue };
            of[i] = of[l];
            if let Some(v) = of[l] {
                vars[v].pipes.push(i);
                vars[v].length += p.length * b.u.len;
            }
        }
        for i in 0..np {
            if of[i].is_none() && let Some(l) = follows.get(&m.pipes[i].id).and_then(|l| g.link(l)).filter(|l| *l < np) {
                m.pipes[i].diameter = m.pipes[l].diameter;
                m.pipes[i].roughness = m.pipes[l].roughness;
            }
        }
        let average = Demands::new(&m);
        let consumers: Vec<bool> = m.junctions.iter().map(|j| average.average(j) > 0.0).collect();
        let peak = average.peak().0;
        let steps = m.times.duration.max(0) / m.times.hydraulic_step.max(1) + 1;
        let size = start(&m, b, &g, &of, vars.len(), &open, &directed, peak);
        let net = Net {
            b, equations: Laplacian::new(g.nodes.len(), &g.ends), of,
            length: m.pipes.iter().map(|p| p.length * b.u.len).collect(),
            node_at: Vec::new(), link_at: Vec::new(), one_way: directed,
            pumps: np..np + m.pumps.len(), g, hopeless: vec![false; vars.len()],
        };
        let mut s = Self {
            net, m, vars, size, cases: Vec::new(), active: Vec::new(), whole: steps * np as i64 <= WHOLE_RUN, consumers, peak,
            solved: 0, held: None,
        };
        for v in 0..s.vars.len() {
            s.write_size(v);
        }
        let case = s.open(None, None)?;
        s.net.node_at = s.net.g.nodes.iter().map(|id| case.s.node(id).unwrap_or(usize::MAX)).collect();
        s.net.link_at = s.net.g.links.iter().map(|id| case.s.link(id).unwrap_or(usize::MAX)).collect();
        if s.net.node_at.contains(&usize::MAX) || s.net.link_at.contains(&usize::MAX) {
            return Err(DesignError::Input("The solver did not take over every element. Run the network review.".into()));
        }
        s.cases.push(case);
        if s.whole {
            s.active = vec![0];
        } else {
            s.watch(s.peak)?;
        }
        Ok(s)
    }

    /// Opens the network at its present sizes with demand that is always met in full: a design must
    /// deliver it, whatever the demand model of the project forgives.
    fn open(&self, at: Option<i64>, fire: Option<(usize, f64)>) -> Result<Case> {
        let mut m = self.m.clone();
        let h = &mut m.hydraulics;
        h.demand_model = DemandModel::Dda;
        h.accuracy = h.accuracy.min(1e-3);
        h.trials = h.trials.max(200);
        let mut category = 0;
        if let Some((n, _)) = fire {
            let mut id = "FIRE".to_owned();
            while m.pattern(&id).is_some() {
                id.push('_');
            }
            category = m.junctions[n].demands.len();
            m.junctions[n].demands.push(Demand { base: 0.0, pattern: id.clone(), category: "Fire".into() });
            m.patterns.push(Pattern { id, multipliers: vec![1.0], ..Pattern::default() });
        }
        let s = HydraulicSession::open(&m)?;
        let k = m.hydraulics.demand_multiplier;
        let fire = match fire {
            Some((n, q)) if k > 0.0 => {
                let node = s.node(&m.junctions[n].id).unwrap_or(n);
                Some((node, category, self.net.b.u.flow.from_lps(q) / k))
            }
            _ => None,
        };
        let need = vec![f64::NEG_INFINITY; m.junctions.len()];
        let states = s.link_states();
        let b = self.net.b;
        Ok(Case { s, at, fire, states, need, v_max: b.v_max, j_max: b.j_max, unbalanced: usize::MAX, skipped: 0 })
    }

    /// Lets the hour at `time` govern the sizes.
    fn watch(&mut self, time: i64) -> Result<()> {
        let mut case = self.open(Some(time), None)?;
        case.need = self.cases[0].need.clone();
        case.settle()?;
        self.active.push(self.cases.len());
        self.cases.push(case);
        Ok(())
    }

    fn write_size(&mut self, v: usize) {
        let b = self.net.b;
        let mm = b.sizes[self.size[v]].mm;
        for &p in &self.vars[v].pipes {
            let pipe = &mut self.m.pipes[p];
            pipe.roughness = b.roughness(pipe, mm);
            pipe.diameter = mm / b.u.mm;
        }
    }

    fn set(&mut self, v: usize, size: usize) -> Result<()> {
        self.size[v] = size;
        self.write_size(v);
        for &p in &self.vars[v].pipes {
            let (l, pipe) = (self.net.link_at[p], &self.m.pipes[p]);
            for c in &mut self.cases {
                c.s.set_diameter(l, pipe.diameter)?;
                c.s.set_roughness(l, pipe.roughness)?;
            }
        }
        Ok(())
    }

    fn weight(&self) -> f64 {
        self.vars.iter().zip(&self.size).map(|(v, s)| v.length * self.net.b.sizes[*s].weight).sum()
    }

    /// Head loss of a variable at size `to` over that at its present size, for the same flow.
    fn ratio(&self, v: usize, to: usize) -> f64 {
        let b = self.net.b;
        let p = &self.m.pipes[self.vars[v].pipes[0]];
        let (now, new) = (b.sizes[self.size[v]].mm, b.sizes[to].mm);
        // The same representative flow for both sizes; the exponents hardly depend on it.
        let q = 0.5 * now * now * 1e-3;
        b.friction(q, new, b.roughness(p, new)).1 / b.friction(q, now, b.roughness(p, now)).1
    }

    /// Runs the whole simulation at the present sizes.
    pub fn record(&mut self) -> Result<Record> {
        let (net, nj) = (&self.net, self.m.junctions.len());
        let (nn, nl) = (net.g.nodes.len(), net.g.links.len());
        let mut r = Record {
            times: Vec::new(), head: Series::new(nn), flow: Series::new(nl), low: vec![f64::INFINITY; nj],
            high: vec![f64::NEG_INFINITY; nj], cut_off: vec![false; nj], opened: vec![false; nl],
        };
        let u = net.b.u;
        self.cases[0].unbalanced = usize::MAX;
        let visit = self.cases[0].visit(|s, t| {
            r.times.push(t);
            let head: Vec<f64> = (0..nn).map(|n| s.head(net.node_at[n]) * u.len).collect();
            let flow: Vec<f64> = (0..nl).map(|l| u.flow.to_lps(s.flow(net.link_at[l]))).collect();
            let open: Vec<bool> = (0..nl).map(|l| can_flow(s, net.link_at[l])).collect();
            let via = net.g.reach(nj..nn, |l, from, _| {
                open[l] && (!net.one_way[l] || net.g.ends[l].is_some_and(|(a, _)| a == from))
            });
            for n in 0..nj {
                if via[n] == UNREACHED {
                    r.cut_off[n] = true;
                    continue;
                }
                let p = u.to_m(s.pressure(net.node_at[n]));
                (r.low[n], r.high[n]) = (r.low[n].min(p), r.high[n].max(p));
            }
            for (l, opened) in r.opened.iter_mut().enumerate() {
                *opened |= s.is_open(net.link_at[l]);
            }
            r.head.push_row(&head);
            r.flow.push_row(&flow);
            true
        })?;
        // Trials must not balance worse than this.
        self.cases[0].unbalanced = self.cases[0].skipped;
        if visit != Visit::Complete || r.times.is_empty() {
            return Err(DesignError::Input(
                "The solver finds no balanced solution for this network. Check pumps, valves and controls.".into(),
            ));
        }
        Ok(r)
    }

    /// Pressures of the whole simulation if every pipe that may change had the largest size.
    pub fn record_largest(&mut self) -> Result<Record> {
        let kept = self.size.clone();
        self.restore(&vec![self.net.b.sizes.len() - 1; self.vars.len()])?;
        let r = self.record();
        self.restore(&kept)?;
        r
    }

    /// Keeps velocity and head loss within the limits, without regard to pressure.
    pub fn carry(&mut self, job: &Job) -> Result<()> {
        self.enlarge_or_except(job).map(|_| ())
    }

    /// Enlarges pipes, and excepts those from the flow limits that no size in the list can help.
    fn enlarge_or_except(&mut self, job: &Job) -> Result<bool> {
        if self.enlarge(job)? {
            return Ok(true);
        }
        let active = self.active.clone();
        let stuck = self.look(&active, false)?.stuck;
        stuck.iter().for_each(|v| self.net.hopeless[*v] = true);
        Ok(!stuck.is_empty() && self.enlarge(job)?)
    }

    /// Asks for the minimum pressure at consumers and for no vacuum anywhere. Where even the largest
    /// pipes would not do, the pressure of pipes sized for the flow alone is asked for instead, so
    /// that money is not spent in vain.
    fn ask_for_pressure(&mut self) -> Result<()> {
        let best = self.record_largest()?;
        let plain = self.record()?;
        for (n, consumer) in self.consumers.iter().enumerate() {
            let want = if *consumer { self.net.b.p_min } else { 0.0 } + MARGIN;
            let need = if best.cut_off[n] || plain.cut_off[n] { f64::NEG_INFINITY } else if best.low[n] < want {
                want.min(plain.low[n] - MARGIN)
            } else {
                want
            };
            self.cases.iter_mut().for_each(|c| c.need[n] = need);
        }
        Ok(())
    }

    /// Adds a fire at a junction to the conditions the sizes must meet. Returns `false`, and leaves
    /// the conditions as they are, when even the largest pipes would not do.
    pub fn add_fire(
        &mut self, junction: &str, lps: f64, residual: f64, others: f64, v_max: Option<f64>, time: i64,
    ) -> Result<bool> {
        let Some(n) = self.net.g.node(junction).filter(|n| *n < self.m.junctions.len()) else { return Ok(false) };
        let mut case = self.open(Some(time), Some((n, lps)))?;
        (case.v_max, case.j_max) = (v_max.unwrap_or(f64::INFINITY), f64::INFINITY);
        case.settle()?;
        for i in (0..case.need.len()).filter(|i| self.consumers[*i]) {
            // Consumers that are below the limit without a fire are not the fire's fault.
            if self.cases[0].need[i] >= others {
                case.need[i] = others + MARGIN;
            }
        }
        case.need[n] = residual + MARGIN;
        let index = self.cases.len();
        self.cases.push(case);
        let kept = self.size.clone();
        self.restore(&vec![self.net.b.sizes.len() - 1; self.vars.len()])?;
        let possible = self.fits(index)?;
        self.restore(&kept)?;
        if possible { self.active.push(index) } else { _ = self.cases.pop() }
        Ok(possible)
    }

    /// Whether every limit of one case holds.
    fn fits(&mut self, case: usize) -> Result<bool> {
        let c = &mut self.cases[case];
        let (net, need, v_max, j_max) = (&self.net, std::mem::take(&mut c.need), c.v_max, c.j_max);
        let mut solved = 0;
        let r = c.visit(|s, _| {
            solved += 1;
            net.fits(s, &need, v_max, j_max)
        });
        c.need = need;
        self.solved += solved.max(1);
        Ok(r? == Visit::Complete)
    }

    fn all_fit(&mut self) -> Result<bool> {
        for i in 0..self.active.len() {
            let c = self.active[i];
            if !self.fits(c)? {
                // The case that failed last is the most likely to fail next.
                self.active.swap(0, i);
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Looks at every limit of the given cases. With `reserve`, pressures are weighted by how close
    /// they are to their limit instead of by what is missing.
    fn look(&mut self, cases: &[usize], reserve: bool) -> Result<Look> {
        let mut look = Look {
            least: vec![0; self.vars.len()], missing: 0.0, lever: vec![0.0; self.vars.len()], failed: false,
            stuck: Vec::new(),
        };
        for &i in cases {
            let c = &mut self.cases[i];
            let (net, need, v_max, j_max) = (&self.net, std::mem::take(&mut c.need), c.v_max, c.j_max);
            let (m, size) = (&self.m, &self.size);
            let mut tightest = (f64::INFINITY, 0);
            let mut solved = 0;
            let r = c.visit(|s, t| {
                solved += 1;
                net.required_sizes(s, m, size, v_max, j_max, &mut look);
                let slack = (0..need.len()).map(|n| net.pressure(s, n) - need[n]).fold(f64::INFINITY, f64::min);
                if slack < tightest.0 {
                    tightest = (slack, t);
                }
                if !reserve && slack < 0.0 {
                    let load: Vec<f64> = (0..need.len()).map(|n| (need[n] - net.pressure(s, n)).max(0.0)).collect();
                    look.missing += load.iter().sum::<f64>();
                    let load: Vec<f64> = load.iter().map(|v| f64::from(u8::from(*v > 0.0))).collect();
                    net.add_lever(s, &load, &mut look.lever);
                }
                true
            })?;
            if reserve && r == Visit::Complete {
                c.visit(|s, t| {
                    if t == tightest.1 {
                        let load = (0..need.len()).map(|n| {
                            if need[n].is_finite() { 1.0 / ((net.pressure(s, n) - need[n]).max(0.0) + 0.5) } else { 0.0 }
                        });
                        net.add_lever(s, &load.collect::<Vec<_>>(), &mut look.lever);
                    }
                    t < tightest.1
                })?;
            }
            self.solved += solved;
            look.failed |= r == Visit::Failed;
            c.need = need;
        }
        Ok(look)
    }

    /// Enlarges pipes until every limit holds. Returns `false` when no pipe is left that would help.
    fn enlarge(&mut self, job: &Job) -> Result<bool> {
        let active = self.active.clone();
        self.enlarge_for(&active, job)
    }

    fn enlarge_for(&mut self, cases: &[usize], job: &Job) -> Result<bool> {
        let largest = self.net.b.sizes.len() - 1;
        loop {
            check(job)?;
            let look = self.look(cases, false)?;
            // Flows first: they shift between pipes, and pressures follow them.
            let mut changed = false;
            for v in 0..self.vars.len() {
                if look.least[v] > self.size[v] {
                    if self.held == Some(v) {
                        return Ok(false);
                    }
                    self.set(v, look.least[v])?;
                    changed = true;
                }
            }
            if changed {
                continue;
            }
            if look.missing <= 0.0 {
                return Ok(!look.failed && look.stuck.is_empty());
            }
            let mut offers: Vec<(f64, usize, usize, f64)> = Vec::new();
            let may_grow = |v: &usize| self.size[*v] < largest && look.lever[*v] > 0.0 && self.held != Some(*v);
            for v in (0..self.vars.len()).filter(may_grow) {
                let now = self.net.b.sizes[self.size[v]].weight;
                let best = (self.size[v] + 1..=largest).map(|k| {
                    let gain = look.lever[v] * (1.0 - self.ratio(v, k));
                    let price = ((self.net.b.sizes[k].weight - now) * self.vars[v].length).max(1e-9);
                    (gain / price, v, k, gain)
                }).max_by(|a, b| a.0.total_cmp(&b.0));
                offers.extend(best.filter(|o| o.3 > 1e-6));
            }
            if offers.is_empty() {
                return Ok(false);
            }
            offers.sort_by_key(|o| (Reverse(rank(o.0)), o.1));
            let (mut hoped, many) = (0.0, (self.vars.len() / 200).max(1));
            for &(_, v, k, gain) in offers.iter().take(many) {
                self.set(v, k)?;
                hoped += gain;
                if hoped > 0.5 * look.missing {
                    break;
                }
            }
        }
    }

    /// Makes pipes smaller one step at a time as long as all limits hold.
    fn shrink(&mut self, job: &Job) -> Result<()> {
        let small = self.vars.len() <= SMALL;
        let mut first = true;
        loop {
            check(job)?;
            let mut blocked = vec![false; self.vars.len()];
            let mut accepted = 0;
            loop {
                let mut order = self.relief()?;
                order.retain(|v| !blocked[*v] && self.held != Some(*v) && !self.net.hopeless[*v]);
                let mut i = 0;
                let mut batch = if small { 1 } else { (order.len() / 8).max(1) };
                let mut again = false;
                while i < order.len() {
                    check(job)?;
                    if first && !small {
                        job.set_progress(i as f64 / order.len() as f64);
                    }
                    let set = &order[i..(i + batch).min(order.len())];
                    for &v in set {
                        self.set(v, self.size[v] - 1)?;
                    }
                    if self.all_fit()? {
                        accepted += set.len();
                        i += set.len();
                        batch *= 2;
                        again = true;
                        if small {
                            break;
                        }
                        continue;
                    }
                    for &v in set {
                        self.set(v, self.size[v] + 1)?;
                    }
                    if set.len() == 1 {
                        blocked[set[0]] = true;
                        i += 1;
                    }
                    batch = (set.len() / 4).max(1);
                }
                first = false;
                if !again {
                    break;
                }
            }
            if accepted == 0 {
                return Ok(());
            }
        }
    }

    /// Variables that are not at the smallest size, those first whose reduction saves most for the
    /// pressure it takes from the tightest junctions.
    fn relief(&mut self) -> Result<Vec<usize>> {
        let active = self.active.clone();
        let look = self.look(&active, true)?;
        let sizes = &self.net.b.sizes;
        let mut order: Vec<(f64, usize)> = (0..self.vars.len()).filter(|v| self.size[*v] > 0).map(|v| {
            let k = self.size[v];
            let saving = (sizes[k].weight - sizes[k - 1].weight) * self.vars[v].length;
            let harm = look.lever[v] * (self.ratio(v, k - 1) - 1.0);
            // A pipe already at its flow limit will hardly pass; it is tried last.
            let hopeless = look.least[v] >= k;
            (saving / harm.max(1e-9) * if hopeless { 1e-12 } else { 1.0 }, v)
        }).collect();
        order.sort_by_key(|o| (Reverse(rank(o.0)), o.1));
        Ok(order.into_iter().map(|o| o.1).collect())
    }

    fn restore(&mut self, sizes: &[usize]) -> Result<()> {
        for (v, s) in sizes.iter().enumerate() {
            if self.size[v] != *s {
                self.set(v, *s)?;
            }
        }
        Ok(())
    }

    /// Gives one pipe after the other every other size, mends the rest of the network, and keeps
    /// what is cheaper. Only as far as the trials are quick.
    fn exchange(&mut self, budget: usize, job: &Job) -> Result<()> {
        let mut best = self.weight();
        loop {
            let mut better = false;
            for v in 0..self.vars.len() {
                let now = self.size[v];
                let mut others: Vec<usize> = (0..self.net.b.sizes.len()).filter(|k| *k != now).collect();
                others.sort_by_key(|k| k.abs_diff(now));
                for k in others {
                    if self.solved > budget {
                        return Ok(());
                    }
                    let kept = self.size.clone();
                    self.set(v, k)?;
                    self.held = Some(v);
                    let sound = self.enlarge(job)?;
                    if sound {
                        self.shrink(job)?;
                    }
                    self.held = None;
                    if sound && self.weight() < best * (1.0 - 1e-9) && self.all_fit()? {
                        best = self.weight();
                        better = true;
                    } else {
                        self.restore(&kept)?;
                    }
                }
            }
            if !better {
                return Ok(());
            }
        }
    }

    /// Leaves a local optimum by changing a few pipes at random and starting from there.
    fn shake(&mut self, budget: usize, job: &Job) -> Result<()> {
        let (n, largest) = (self.vars.len(), self.net.b.sizes.len() - 1);
        let (mut idle, mut state) = (0, 0x2545_F491_4F6C_DD1D_u64);
        // The same numbers in every design.
        let mut random = |below: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 20) as usize % below
        };
        while n > 2 && idle < 40 * n && self.solved < budget {
            let (kept, best) = (self.size.clone(), self.weight());
            for _ in 0..2 + random(3) {
                let (v, step) = (random(n), 1 + random(3));
                let k = if random(2) == 0 { self.size[v].saturating_sub(step) } else { (self.size[v] + step).min(largest) };
                self.set(v, k)?;
            }
            if self.enlarge(job)? {
                self.shrink(job)?;
            }
            if self.weight() < best * (1.0 - 1e-9) && self.all_fit()? {
                self.exchange(budget, job)?;
                idle = 0;
            } else {
                self.restore(&kept)?;
                idle += 1;
            }
        }
        Ok(())
    }

    /// From the present sizes to the nearest cheap solution; small networks also come down from the
    /// largest sizes, which often ends with another main route and a lower price.
    fn search(&mut self, job: &Job) -> Result<()> {
        let share = EXCHANGE / (self.net.g.links.len() + FIXED) / 3;
        let sound = self.enlarge_or_except(job)?;
        self.shrink(job)?;
        if self.vars.len() > SMALL {
            return Ok(());
        }
        self.exchange(self.solved + share, job)?;
        let largest = self.net.b.sizes.len() - 1;
        let steps = if self.whole { (self.m.times.duration.max(0) / self.m.times.hydraulic_step.max(1)) as usize + 1 } else {
            self.active.len()
        };
        if !sound {
            return Ok(());
        }
        if 4 * self.vars.len() * largest * steps * self.net.g.links.len() > DESCENT {
            return self.shake(self.solved + share, job);
        }
        let first = (self.weight(), self.size.clone());
        self.restore(&vec![largest; self.vars.len()])?;
        if self.all_fit()? {
            self.shrink(job)?;
            self.exchange(self.solved + share, job)?;
        }
        if self.weight() >= first.0 || !self.all_fit()? {
            self.restore(&first.1)?;
        }
        self.shake(self.solved + share, job)
    }

    /// Finds the sizes for the limits of the design basis.
    pub fn optimise(&mut self, job: &Job) -> Result<()> {
        self.carry(job)?;
        self.ask_for_pressure()?;
        self.refine(job)
    }

    pub fn graph(&self) -> &Graph {
        &self.net.g
    }

    /// Improves the present sizes until all conditions hold, including fires added since.
    pub fn refine(&mut self, job: &Job) -> Result<()> {
        const ROUNDS: usize = 5;
        for round in 0..ROUNDS {
            let part = job.part(round as f64 / ROUNDS as f64, (round + 1) as f64 / ROUNDS as f64);
            self.search(&part)?;
            part.set_progress(1.0);
            if self.whole {
                return Ok(());
            }
            for i in 1..self.cases.len() {
                self.cases[i].settle()?;
            }
            let mut hours = self.failing_hours()?;
            hours.retain(|t| !self.active.iter().any(|c| self.cases[*c].fire.is_none() && self.cases[*c].at == Some(*t)));
            if hours.is_empty() && self.all_fit()? && self.fits(0)? {
                return Ok(());
            }
            for t in hours.into_iter().take(3) {
                self.watch(t)?;
            }
        }
        // Tank levels move with the sizes, so some hours may still fail: finish by enlarging only.
        let mut cases = self.active.clone();
        cases.push(0);
        self.enlarge_for(&cases, job)?;
        Ok(())
    }

    /// Hours at which a limit fails, worst first.
    fn failing_hours(&mut self) -> Result<Vec<i64>> {
        let c = &mut self.cases[0];
        let (net, need, v_max, j_max) = (&self.net, std::mem::take(&mut c.need), c.v_max, c.j_max);
        let mut hours: Vec<(f64, i64)> = Vec::new();
        c.visit(|s, t| {
            let excess = net.excess(s, &need, v_max, j_max);
            if excess > 0.0 {
                hours.push((excess, t));
            }
            true
        })?;
        c.need = need;
        hours.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        Ok(hours.into_iter().map(|h| h.1).collect())
    }
}

pub(super) fn check(job: &Job) -> Result<()> {
    if job.is_cancelled() { Err(DesignError::Cancelled) } else { Ok(()) }
}

impl Net<'_> {
    fn pressure(&self, s: &HydraulicSession, junction: usize) -> f64 {
        self.b.u.to_m(s.pressure(self.node_at[junction]))
    }

    /// Velocity in m/s and head loss in m/km of a pipe.
    fn pipe(&self, s: &HydraulicSession, p: usize) -> (f64, f64) {
        let v = s.velocity(self.link_at[p]) * self.b.u.len;
        if v <= 1e-6 {
            return (0.0, 0.0);
        }
        let Some((a, b)) = self.g.ends[p] else { return (v, 0.0) };
        let h = (s.head(self.node_at[a]) - s.head(self.node_at[b])).abs() * self.b.u.len;
        (v, h / self.length[p].max(1e-6) * 1000.0)
    }

    fn fits(&self, s: &HydraulicSession, need: &[f64], v_max: f64, j_max: f64) -> bool {
        (0..need.len()).all(|n| need[n] == f64::NEG_INFINITY || self.pressure(s, n) >= need[n])
            && (0..self.of.len()).all(|p| {
                self.of[p].is_none_or(|v| self.hopeless[v]) || {
                    let (v, j) = self.pipe(s, p);
                    v <= v_max * (1.0 - SHARE) && j <= j_max * (1.0 - SHARE)
                }
            })
    }

    /// Largest violation in relative terms, 0 when all limits hold.
    fn excess(&self, s: &HydraulicSession, need: &[f64], v_max: f64, j_max: f64) -> f64 {
        let low = (0..need.len()).map(|n| (need[n] - self.pressure(s, n)) / self.b.p_min).fold(0.0, f64::max);
        (0..self.of.len()).filter(|p| self.of[*p].is_some_and(|v| !self.hopeless[v])).fold(low, |x, p| {
            let (v, j) = self.pipe(s, p);
            x.max(v / v_max - 1.0 + SHARE).max(j / j_max - 1.0 + SHARE)
        })
    }

    /// Raises the least sizes to those that keep velocity and head loss at the present flows.
    fn required_sizes(
        &self, s: &HydraulicSession, m: &EpanetModel, size: &[usize], v_max: f64, j_max: f64, look: &mut Look,
    ) {
        let sizes = &self.b.sizes;
        for p in 0..self.of.len() {
            let Some(v) = self.of[p] else { continue };
            if self.hopeless[v] {
                look.least[v] = sizes.len() - 1;
                continue;
            }
            let (velocity, slope) = self.pipe(s, p);
            let now = size[v];
            let holds = |velocity: f64, slope: f64| velocity <= v_max * (1.0 - SHARE) && slope <= j_max * (1.0 - SHARE);
            if velocity == 0.0 || now == 0 && holds(velocity, slope) {
                continue;
            }
            let q = self.b.u.flow.to_lps(s.flow(self.link_at[p]));
            let rough = |k: usize| self.b.roughness(&m.pipes[p], sizes[k].mm);
            if now == sizes.len() - 1 && !holds(velocity, slope) {
                look.stuck.push(v);
            }
            // Scaled from the computed head loss, which includes local losses.
            let base = self.b.friction(q, sizes[now].mm, rough(now)).1.max(1e-12);
            let k = (0..sizes.len()).find(|&k| {
                if k == now {
                    return holds(velocity, slope);
                }
                let (v, j) = self.b.friction(q, sizes[k].mm, rough(k));
                holds(v, j / base * slope) && (k > now || holds(velocity, slope))
            });
            look.least[v] = look.least[v].max(k.unwrap_or(sizes.len() - 1));
        }
    }

    /// Adds to each variable how much the weighted pressures would rise without its head loss.
    ///
    /// With `D = dq/dh` of every link, heads answer a change `f` of head losses by
    /// `BᵀDB·H = BᵀD·f`, so one solution with the weights as load serves all pipes.
    fn add_lever(&self, s: &HydraulicSession, load: &[f64], lever: &mut [f64]) {
        let (nj, nn, nl) = (load.len(), self.g.nodes.len(), self.g.links.len());
        let mut known: Vec<bool> = (0..nn).map(|n| n >= nj).collect();
        let mut conductance = vec![0.0; nl];
        let mut loss = vec![0.0; nl];
        for l in 0..nl {
            let at = self.link_at[l];
            let Some((a, b)) = self.g.ends[l].filter(|_| can_flow(s, at)) else { continue };
            if s.is_active(at) {
                // The valve fixes the pressure behind it, whatever happens in front of it.
                known[b] = true;
                continue;
            }
            let q = self.b.u.flow.to_lps(s.flow(at));
            let h = (s.head(self.node_at[a]) - s.head(self.node_at[b])) * self.b.u.len;
            // The head of a pump hardly changes with the pipes behind it, as its flow is given.
            let slope = if self.pumps.contains(&l) { 0.0 } else { self.b.flow_exponent() * h.abs() / q.abs().max(1e-6) };
            conductance[l] = 1.0 / slope.max(1e-5);
            loss[l] = h;
        }
        let mut full = load.to_vec();
        full.resize(nn, 0.0);
        let y = self.equations.solve(&conductance, &known, &full);
        for p in 0..self.of.len() {
            let (Some(v), Some((a, b))) = (self.of[p], self.g.ends[p]) else { continue };
            lever[v] += conductance[p] * (y[b] - y[a]) * loss[p] * self.b.u.sg;
        }
    }
}

/// Order of magnitude in steps of 0.01 %, so that rounding does not decide between equal choices.
fn rank(v: f64) -> i64 {
    (v.max(1e-300).ln() * 1e4).round() as i64
}

/// Smallest sizes that carry the demand of the peak hour from the nearest sources.
#[allow(clippy::too_many_arguments)]
fn start(
    m: &EpanetModel, b: &Basis, g: &Graph, of: &[Option<usize>], vars: usize, open: &[bool], directed: &[bool], peak: i64,
) -> Vec<usize> {
    let np = m.pipes.len();
    let sources: Vec<usize> = (m.junctions.len()..g.nodes.len()).collect();
    let tree = g.shortest_tree(&sources, None, |l, from, _| {
        let along = !directed[l] || g.ends[l].is_some_and(|(a, _)| a == from);
        (open[l] && along).then(|| if l < np { m.pipes[l].length * b.u.len } else { 0.0 })
    });
    let demands = Demands::new(m);
    let mut flow: Vec<f64> = m.junctions.iter().map(|j| b.u.flow.to_lps(demands.at(j, peak)).max(0.0)).collect();
    flow.resize(g.nodes.len(), 0.0);
    // Children before parents. Links without length share a cost with their parent, so the order
    // comes from the depth in the tree.
    let mut depth = vec![usize::MAX; g.nodes.len()];
    let mut order: Vec<usize> = Vec::with_capacity(g.nodes.len());
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); g.nodes.len()];
    let parent = |n: usize| {
        let (a, b) = g.ends[tree.via[n]]?;
        Some(if a == n { b } else { a })
    };
    for n in 0..g.nodes.len() {
        if tree.via[n] != UNREACHED && let Some(p) = parent(n) {
            children[p].push(n);
        }
    }
    for s in sources {
        depth[s] = 0;
        order.push(s);
    }
    let mut i = 0;
    while let Some(&n) = order.get(i) {
        i += 1;
        for &c in &children[n] {
            if depth[c] == usize::MAX {
                depth[c] = depth[n] + 1;
                order.push(c);
            }
        }
    }
    let mut size = vec![0; vars];
    for &n in order.iter().rev().filter(|n| tree.via[**n] != UNREACHED) {
        let l = tree.via[n];
        if let Some(p) = parent(n) {
            flow[p] += flow[n];
        }
        if l < np && let Some(v) = of[l] {
            let k = b.sizes.iter().position(|s| {
                let (velocity, slope) = b.friction(flow[n], s.mm, b.roughness(&m.pipes[l], s.mm));
                velocity <= b.v_max && slope <= b.j_max
            });
            size[v] = size[v].max(k.unwrap_or(b.sizes.len() - 1));
        }
    }
    size
}

/// Water can pass a link of any kind at the moment: neither shut nor closed by its own hydraulics.
fn can_flow(s: &HydraulicSession, link: usize) -> bool {
    !matches!(s.pump_state(link), PumpState::Off | PumpState::CannotDeliverHead)
}
