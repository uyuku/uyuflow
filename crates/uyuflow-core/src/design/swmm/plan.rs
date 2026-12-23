//! The course of a design: route, grade, simulate, repeat until the limits hold.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use super::grade::{Demand, Graded, Start};
use super::ground::Ground;
use super::limits::Limits;
use super::manning::slope_for_velocity;
use super::net::{NONE, Net, move_inverts};
use super::route::Layout;
use super::simulate::{Inflow, Run, missing_flow};
use super::split::{is_drop_manhole, join, reverse, split};
use super::{Choice, Decisions, DesignError, Figures, Options, Plan, Routing, Show, check, diff};
use crate::analysis::graph::Graph;
use crate::cancel::Job;
use crate::geo::elevation::{DerivedDataStatus, ElevationOrigin, ElevationProvenance};
use crate::swmm::lift_station::{self, LiftStationSpec};
use crate::swmm::model::{RoutingModel, SwmmModel, slope_of};

/// Depth ratios are reported with two decimals.
pub(super) const FILL_TOLERANCE: f64 = 0.005;
/// Simulated velocities swing around those of uniform flow.
pub(super) const VELOCITY_TOLERANCE: f64 = 1.01;
pub(super) const LEVEL_TOLERANCE: f64 = 0.005;
/// Manning sizes are enlarged by at most this many steps to lower a water level.
const MAX_STEPS: u8 = 3;
/// Simulations to find the flows behind a force main.
const MAX_TRIALS: usize = 3;

/// What a later decision needs to go on from a plan.
#[derive(Debug, Clone)]
pub(super) struct State {
    pub input: Arc<SwmmModel>,
    pub options: Options,
    pub made: Decisions,
    /// Inverts of structures that the plan lowers although nobody asked for it, in project units.
    pub lowered: BTreeMap<String, f64>,
    pub paths: Paths,
    pub inflow: Arc<Inflow>,
    pub notes: Vec<String>,
    pub merged: usize,
}

/// The layout by name, which stays valid while the network changes.
#[derive(Debug, Clone, Default)]
pub(super) struct Paths {
    /// Outlet conduit of a manhole.
    pub mains: BTreeMap<String, String>,
    /// Conduits that start at least cover.
    pub heads: BTreeSet<String>,
    /// Height of the other conduits above the main outlet, as drawn.
    above: BTreeMap<String, f64>,
    /// Start level of conduits at storage units, as drawn.
    drawn: BTreeMap<String, f64>,
}

/// A graded network that has been written to the model.
#[derive(Debug, Clone)]
pub(super) struct Stage {
    pub net: Net,
    pub lay: Layout,
    pub ground: Ground,
    pub graded: Graded,
    pub need: Demand,
}

struct Work<'a> {
    input: Arc<SwmmModel>,
    m: SwmmModel,
    o: Options,
    lim: Limits,
    made: Decisions,
    lowered: BTreeMap<String, f64>,
    paths: Paths,
    inflow: Option<Arc<Inflow>>,
    notes: Vec<String>,
    merged: usize,
    runs: u32,
    progress: f64,
    job: &'a Job,
}

/// Designs the gravity sewers of a project. The project itself is not changed.
pub fn plan(m: &SwmmModel, o: &Options, job: &Job) -> Result<Plan, DesignError> {
    let first = Net::new(m, &o.keep, f64::INFINITY, &Decisions::default())?;
    if first.pipes.is_empty() {
        return Err(DesignError::NothingToDesign);
    }
    if m.outfalls.is_empty() {
        return Err(DesignError::NoOutfall);
    }
    let crowded = (0..first.nodes.len()).filter(|n| first.nodes[*n].outfall && first.graph.degree(*n) > 1);
    let crowded: Vec<String> = crowded.map(|n| first.id(n).to_owned()).collect();
    if !crowded.is_empty() {
        return Err(DesignError::OutfallLinks(crowded));
    }
    let lim = Limits::new(m, o)?;
    if let Some(text) = missing_flow(m) {
        return Err(DesignError::NoFlow(text));
    }
    let input = Arc::new(m.clone());
    let mut w = Work {
        input, m: m.clone(), o: o.clone(), lim, made: Decisions::default(), lowered: BTreeMap::new(), paths: Paths::default(),
        inflow: None, notes: Vec::new(), merged: 0, runs: 0, progress: 0.0, job,
    };
    if o.merge_drop_manholes {
        w.merged = join(&mut w.m, |j| is_drop_manhole(&j.id));
    }
    w.route()?;
    w.dynamic_wave();

    // The flows into the manholes do not depend on the sewers, so the present network tells them.
    let before = match w.simulate(m) {
        Ok(run) => {
            let inflow = Inflow::read(&run.results);
            if inflow.is_empty() {
                return Err(no_inflow());
            }
            w.inflow = Some(Arc::new(inflow));
            Some(run)
        }
        Err(DesignError::Engine(e)) => {
            w.notes.push(format!("The present network cannot be simulated, so its results are missing: {e}"));
            None
        }
        Err(e) => return Err(e),
    };
    let figures = check::figures(m, &o.keep, &w.lim, before.as_ref())?;
    w.finish(figures, before)
}

fn no_inflow() -> DesignError {
    DesignError::NoFlow("The simulation brings no water to any manhole; check rainfall, dry weather flow and the dates".into())
}

/// Continues a design with the engineer's decision about an unresolved reach.
pub fn resolve(plan: &Plan, choice: &Choice, job: &Job) -> Result<Plan, DesignError> {
    let s = &plan.state;
    let mut w = Work {
        input: Arc::clone(&s.input), m: plan.model.clone(), lim: Limits::new(&plan.model, &s.options)?, o: s.options.clone(),
        made: s.made.clone(), lowered: s.lowered.clone(), paths: s.paths.clone(), inflow: Some(Arc::clone(&s.inflow)),
        notes: s.notes.clone(), merged: s.merged, runs: plan.runs, progress: 0.0, job,
    };
    let known = |id: &str| plan.model.node(id).map(|n| n.id.to_owned()).ok_or_else(|| DesignError::Choice(format!("There is no node {id}")));
    let finite = |v: f64, what: &str| if v.is_finite() { Ok(v) } else { Err(DesignError::Choice(format!("Enter {what}"))) };
    match choice {
        Choice::AllowDepth { conduits, limit_m } => {
            let limit = finite(*limit_m, "a depth")?;
            for id in conduits {
                let c = plan.model.conduit(id).ok_or_else(|| DesignError::Choice(format!("There is no conduit {id}")))?;
                w.made.depth.entry(c.id.clone()).and_modify(|d| *d = d.max(limit)).or_insert(limit.max(w.lim.depth));
            }
        }
        Choice::LowerOutlet { node, level_m } => {
            w.made.outlets.insert(known(node)?, finite(*level_m, "a level")?);
        }
        Choice::RaiseGround { node, level_m } => {
            w.made.ground.insert(known(node)?, finite(*level_m, "a level")?);
        }
        Choice::Reroute { node, conduit } => w.reroute(node, conduit)?,
        Choice::AddManholes => w.o.add_manholes = true,
        Choice::LiftStation(spec) => w.build_station(spec)?,
    }
    w.o.max_runs = w.runs.saturating_add(s.options.max_runs);
    let mut p = w.finish(plan.before.clone(), None)?;
    p.state.options.max_runs = s.options.max_runs;
    Ok(p)
}

impl Work<'_> {
    fn stop(&self) -> Result<(), DesignError> {
        if self.job.is_cancelled() { Err(DesignError::Cancelled) } else { Ok(()) }
    }

    fn simulate(&mut self, m: &SwmmModel) -> Result<Run, DesignError> {
        self.stop()?;
        // The number of runs is unknown; each one takes a third of what is left.
        let next = self.progress + (1.0 - self.progress) / 3.0;
        let part = self.job.part(self.progress, next);
        self.progress = next;
        self.runs += 1;
        Run::new(m, &self.o, &part)
    }

    /// Backwater, surcharge and drops only exist in dynamic wave routing.
    fn dynamic_wave(&mut self) {
        let o = &mut self.m.options;
        let named = o.extra.iter().any(|(k, _)| k.eq_ignore_ascii_case("FLOW_ROUTING") || k.eq_ignore_ascii_case("ROUTING_MODEL"));
        let other = |v: &str| !v.eq_ignore_ascii_case("DYNWAVE") && !v.eq_ignore_ascii_case("DW");
        let hidden = named && o.extra.iter().any(|(k, v)| (k.eq_ignore_ascii_case("FLOW_ROUTING") || k.eq_ignore_ascii_case("ROUTING_MODEL")) && other(v));
        if o.routing != RoutingModel::DynamicWave || hidden {
            o.routing = RoutingModel::DynamicWave;
            o.extra.retain(|(k, _)| !k.eq_ignore_ascii_case("FLOW_ROUTING") && !k.eq_ignore_ascii_case("ROUTING_MODEL"));
            self.notes.push("Flow routing is changed to dynamic wave, the only method that knows backwater and surcharge. Check that the routing step is short enough.".into());
        }
    }

    /// Storage units that lose their water to the ground and have no outlet.
    fn basins(&self, net: &Net) -> Vec<usize> {
        let first = self.m.junctions.len() + self.m.outfalls.len();
        let seeps = self.m.storages.iter().enumerate().filter(|(_, s)| s.seepage.is_some()).map(|(i, _)| first + i);
        seeps.filter(|n| net.graph.neighbors(*n).iter().all(|(l, _)| net.graph.ends[*l].is_some_and(|e| e.1 == *n))).collect()
    }

    fn net(&self) -> Result<(Net, Ground), DesignError> {
        let mut net = Net::new(&self.m, &self.o.keep, self.lim.depth, &self.made)?;
        let ground = net.read_ground(&self.m, &self.o, &self.made)?;
        Ok((net, ground))
    }

    /// Whether every manhole at a designed sewer carries the design ground of an earlier design
    /// that no later ground change has made stale.
    fn designed(&self, net: &Net) -> bool {
        let ground = self.m.nodes().map(|n| n.ground.design.is_some());
        self.m.elevation_metadata.derived_data_status == DerivedDataStatus::Recomputed
            && ground.zip(&net.nodes).all(|(known, n)| known || !n.used)
    }

    fn route(&mut self) -> Result<(), DesignError> {
        let (net, _) = self.net()?;
        let basins = self.basins(&net);
        let drawn = || net.drawn(&BTreeMap::new(), &basins);
        let kept = match self.o.routing {
            Routing::Keep => Some(drawn()?),
            Routing::Terrain if self.designed(&net) => drawn().ok(),
            _ => None,
        };
        let routed = kept.is_none();
        let (net, lay) = match kept {
            Some(lay) => (net, lay),
            None => {
                // Manholes that a design has inserted would only stand in the way of a better one.
                let inserted: BTreeSet<String> = self.m.elevation_provenance.iter()
                    .filter(|(_, p)| p.origin == ElevationOrigin::Derived).map(|(id, _)| id.clone()).collect();
                join(&mut self.m, |j| j.ground.raw.is_none() && inserted.contains(&j.id));
                let (net, _) = self.net()?;
                let lay = net.terrain(&self.lim, &self.basins(&net), self.job)?;
                (net, lay)
            }
        };
        if !routed && self.o.routing == Routing::Terrain {
            self.notes.push("The layout of the earlier design is kept; choose \"start again\" to route anew.".into());
        }
        self.adopt(&net, lay);
        if !routed {
            // Side outlets keep their height above the main outlet instead.
            self.paths.heads.clear();
        }
        Ok(())
    }

    fn adopt(&mut self, net: &Net, lay: Layout) {
        let main = |n: &usize| lay.main[*n] != NONE && net.pipe(lay.main[*n]).is_some();
        let mains = (0..net.nodes.len()).filter(main).map(|n| (net.id(n).to_owned(), net.graph.links[lay.main[n]].clone())).collect();
        self.paths = Paths { mains, heads: lay.heads.iter().map(|p| net.name(*p).to_owned()).collect(), ..Paths::default() };
        reverse(&mut self.m, &lay.reversed);
    }

    /// The network with its layout, ground and the way every sewer starts.
    fn lay_out(&mut self) -> Result<(Net, Layout, Ground, Vec<Start>), DesignError> {
        if !self.lowered.is_empty() {
            let g = Graph::swmm(&self.m);
            let to: HashMap<usize, f64> = self.lowered.iter().filter_map(|(id, z)| Some((g.node(id)?, *z))).collect();
            move_inverts(&mut self.m, &g, &to);
            self.lowered.clear();
        }
        let (mut net, ground) = self.net()?;
        let lay = net.drawn(&self.paths.mains, &self.basins(&net))?;
        if let Some(t) = self.o.smoothing_m.filter(|t| *t > 0.0) {
            net.smooth(&ground, &lay.main, &lay.order, t);
        }
        let mut starts = vec![Start::Main; net.pipes.len()];
        for i in 0..net.pipes.len() {
            let (id, from, level) = (net.name(i).to_owned(), net.pipes[i].from, net.pipes[i].start);
            if net.nodes[from].storage {
                net.pipes[i].drawn = *self.paths.drawn.entry(id.clone()).or_insert(level);
            }
            let main = lay.main[from];
            if main == net.pipes[i].link {
                continue;
            }
            let outlet = net.pipe(main).map_or(net.nodes[from].floor, |p| net.pipes[p].start);
            starts[i] = if self.paths.heads.contains(&id) {
                Start::Head
            } else {
                Start::Above(*self.paths.above.entry(id).or_insert((level - outlet).max(0.0)))
            };
        }
        Ok((net, lay, ground, starts))
    }

    /// Grades the network for `need`, or for the undelayed sum of all inflows, and inserts manholes
    /// until no pipe asks for one. The flag tells whether any was inserted.
    fn settle(&mut self, need: Option<Demand>) -> Result<(Stage, bool), DesignError> {
        let (mut need, mut inserted) = (need, false);
        loop {
            self.stop()?;
            let (mut net, lay, ground, starts) = self.lay_out()?;
            let now = need.clone().unwrap_or_else(|| {
                Demand::new(self.inflow.as_ref().map_or_else(|| vec![0.0; net.pipes.len()], |i| i.collect(&net, &lay)))
            });
            let graded = net.grade(&lay, &starts, &self.lim, &now);
            let mut parts = vec![1; net.pipes.len()];
            if self.o.add_manholes {
                for (n, p) in parts.iter_mut().zip(&net.pipes) {
                    let spacing = self.lim.size(p.d).map_or(f64::INFINITY, |s| s.spacing);
                    *n = ((p.length / spacing - 1e-3).ceil() as usize).max(1);
                }
                graded.steep.iter().for_each(|(p, n)| parts[*p] = parts[*p].max(*n));
            }
            let cuts: Vec<(usize, usize)> =
                parts.iter().zip(&net.pipes).filter(|(n, _)| **n > 1).map(|(n, p)| (p.link, *n)).collect();
            if cuts.is_empty() {
                return Ok((Stage { net, lay, ground, graded, need: now }, inserted));
            }
            inserted = true;
            for names in split(&mut self.m, &cuts) {
                if let Some(limit) = names.first().and_then(|n| self.made.depth.get(n)).copied() {
                    self.made.depth.extend(names.into_iter().map(|n| (n, limit)));
                }
            }
            if let Some(d) = &mut need {
                d.spread(&parts);
            }
        }
    }

    /// Writes a graded network to the model and remembers the structures it had to lower.
    fn write(&mut self, s: &Stage) {
        let old: Vec<(String, f64)> = self.m.nodes().map(|n| (n.id.to_owned(), n.invert)).collect();
        s.net.write(&mut self.m);
        let moved = old.into_iter().zip(self.m.nodes()).zip(&s.net.nodes).filter(|((o, n), v)| v.anchor && v.used && n.invert < o.1);
        self.lowered.extend(moved.map(|((o, _), _)| o));
    }

    /// Writes a graded network to the model and simulates it.
    fn try_out(&mut self, s: &Stage) -> Result<Run, DesignError> {
        self.write(s);
        let m = std::mem::take(&mut self.m);
        let run = self.simulate(&m);
        self.m = m;
        let mut run = run?;
        if let Some(inflow) = &self.inflow {
            run.without_surges(&s.net, &s.lay, inflow);
        }
        Ok(run)
    }

    fn size(&mut self) -> Result<(Stage, Run), DesignError> {
        if self.inflow.is_none() {
            let (mut net, lay, ground, starts) = self.lay_out()?;
            let need = Demand::new(vec![0.0; net.pipes.len()]);
            let graded = net.grade(&lay, &starts, &self.lim, &need);
            let inflow = Inflow::read(&self.try_out(&Stage { net, lay, ground, graded, need })?.results);
            if inflow.is_empty() {
                return Err(no_inflow());
            }
            self.inflow = Some(Arc::new(inflow));
        }
        // Manholes that turn out to be needed on the way change the flow times. Starting over with
        // them makes the result independent of the way it was found.
        let mut round = 0;
        loop {
            let (mut stage, _) = self.settle(None)?;
            let mut run = self.try_out(&stage)?;
            // Ample pipes were simulated; their peaks replace the undelayed sums.
            let peaks = |s: &Stage, r: &Run| Demand::new(s.net.pipes.iter().map(|p| r.flow[p.link]).collect());
            // The sums do not contain what a pump delivers. Pipes that are too small for it hold the
            // water back and send it other ways, so their peaks only lead to the next trial.
            for _ in 0..MAX_TRIALS {
                let net = &stage.net;
                let full = net.pipes.iter().any(|p| run.fullness[p.link] > self.lim.fill + FILL_TOLERANCE);
                if !full || self.runs + 3 >= self.o.max_runs || !net.nodes.iter().any(|n| n.used && n.given.is_finite()) {
                    break;
                }
                stage = self.settle(Some(peaks(&stage, &run)))?.0;
                run = self.try_out(&stage)?;
            }
            let mut need = peaks(&stage, &run);
            loop {
                let (next, inserted) = self.settle(Some(need))?;
                if inserted && round < 3 && self.runs + 3 < self.o.max_runs {
                    break;
                }
                let same = next.net.pipes.len() == stage.net.pipes.len()
                    && next.net.pipes.iter().zip(&stage.net.pipes).all(|(a, b)| (a.d, a.start, a.end) == (b.d, b.start, b.end));
                if same {
                    // Levels of structures were put back for grading.
                    self.write(&next);
                } else {
                    run = self.try_out(&next)?;
                }
                stage = next;
                match self.grow(&stage, &run) {
                    None => return Ok((stage, run)),
                    Some(_) if self.runs >= self.o.max_runs => {
                        self.notes.push(format!("Stopped after {} simulations before every size had settled; allow more to go on.", self.runs));
                        return Ok((stage, run));
                    }
                    Some(more) => need = more,
                }
            }
            round += 1;
        }
    }

    /// Raises the demand where the simulation breaks a limit; `None` if nothing can be improved.
    fn grow(&self, s: &Stage, run: &Run) -> Option<Demand> {
        let (net, lim) = (&s.net, &self.lim);
        let mut need = s.need.clone();
        let mut changed = false;
        let mut bad = vec![false; net.pipes.len()];
        let sump: Vec<f64> = self.m.nodes().map(|n| n.invert * net.k).collect();
        for (i, p) in net.pipes.iter().enumerate() {
            let q = run.flow[p.link];
            let grew = q > need.q[i] * 1.005 + 1e-6;
            if grew {
                need.q[i] = q;
                changed = true;
            }
            let v = run.velocity[p.link];
            if v > lim.fastest * VELOCITY_TOLERANCE && let Some(size) = lim.size(p.d) {
                let slope = slope_of(p.start - p.end, p.length).unwrap_or(0.0);
                // In uniform flow the velocity of a given discharge rises with the slope to the power 3/8.
                let less = (slope * (lim.fastest / v).powf(8.0 / 3.0))
                    .min(slope_for_velocity(q / p.barrels, p.d, p.n, lim.fastest, size.flattest, size.steepest))
                    .max(size.flattest);
                if less < slope * 0.999 && less < need.steepest[i] {
                    need.steepest[i] = less;
                    changed = true;
                }
            }
            let node = &net.nodes[p.from];
            let top = (p.start + p.d).min(node.ground - lim.freeboard) + LEVEL_TOLERANCE;
            let over = !node.storage && (sump[p.from] + run.depth[p.from] > top || run.flooding[p.from] > 0.0);
            bad[i] = !grew && (run.fullness[p.link] > lim.fill + FILL_TOLERANCE || over && s.lay.main[p.from] == p.link);
        }
        for (i, p) in net.pipes.iter().enumerate().filter(|(i, _)| bad[*i]) {
            // Backwater comes from below: start with the last pipe of a row.
            if net.pipe(s.lay.main[p.to]).is_some_and(|d| bad[d]) || need.steps[i] > MAX_STEPS {
                continue;
            }
            match lim.sizes.iter().find(|x| x.d > p.d + 5e-4) {
                Some(size) if need.steps[i] < MAX_STEPS => need.least[i] = size.d,
                // A larger pipe does not help against this water level, so it is not worth its price.
                _ => need.least[i] = 0.0,
            }
            need.steps[i] = if need.least[i] > 0.0 { need.steps[i] + 1 } else { MAX_STEPS + 1 };
            changed = true;
        }
        if !changed {
            for i in self.throttles(s, run, &sump) {
                if let Some(size) = lim.sizes.iter().find(|x| x.d > net.pipes[i].d + 5e-4) {
                    need.least[i] = size.d;
                    changed = true;
                }
            }
        }
        changed.then_some(need)
    }

    /// Where sewers are drowned from below, friction still decides whether the water reaches the
    /// rims upstream. Returns the pipe with the greatest loss below every manhole with too high a
    /// level, unless the level at the outlet alone is too high for it.
    fn throttles(&self, s: &Stage, run: &Run, sump: &[f64]) -> BTreeSet<usize> {
        let (net, lim) = (&s.net, &self.lim);
        let water = |n: usize| sump[n] + run.depth[n];
        // From the outlets up: the level at the outlet and the pipe with the greatest loss so far.
        let mut below: Vec<(f64, Option<(f64, usize)>)> = (0..net.nodes.len()).map(|n| (water(n), None)).collect();
        let mut out = BTreeSet::new();
        for &n in s.lay.order.iter().rev() {
            let Some(p) = net.pipe(s.lay.main[n]) else { continue };
            let to = net.pipes[p].to;
            let (outlet, mut worst) = below[to];
            let loss = water(n) - water(to);
            let can_grow = net.pipes[p].d < lim.sizes[lim.sizes.len() - 1].d - 5e-4;
            if can_grow && run.fullness[net.pipes[p].link] > lim.fill && worst.is_none_or(|w| loss > w.0) {
                worst = Some((loss, p));
            }
            below[n] = (outlet, worst);
            let node = &net.nodes[n];
            let limit = node.ground - lim.freeboard;
            let high = run.flooding[n] > 0.0 || water(n) > limit + LEVEL_TOLERANCE;
            if !node.storage && !node.anchor && high && outlet < limit {
                out.extend(worst.map(|w| w.1));
            }
        }
        out
    }

    fn reroute(&mut self, node: &str, conduit: &str) -> Result<(), DesignError> {
        let (net, lay, ..) = self.lay_out()?;
        let wrong = || DesignError::Choice(format!("{node} cannot be drained through {conduit}; the water would come back to it"));
        let (n, l) = net.graph.node(node).zip(net.graph.link(conduit)).ok_or_else(wrong)?;
        if !net.graph.neighbors(n).iter().any(|(x, _)| *x == l) {
            return Err(DesignError::Choice(format!("{conduit} is not connected to {node}")));
        }
        let main = net.switched(&lay.main, n, l).ok_or_else(wrong)?;
        let new = net.orient(main, None);
        self.adopt(&net, new);
        Ok(())
    }

    /// Builds a lift station. The sewers between it and its discharge point drain back into it, and
    /// the way behind starts again below least cover.
    fn build_station(&mut self, spec: &LiftStationSpec) -> Result<(), DesignError> {
        let target = spec.discharge_node.clone().unwrap_or_default();
        let (net, lay, ..) = self.lay_out()?;
        let find = |id: &str| net.graph.node(id).ok_or_else(|| DesignError::Choice(format!("Choose the nodes of the lift station; there is no node \"{id}\"")));
        let (well, out) = (find(&spec.wet_well_node)?, find(&target)?);
        let mut spec = spec.clone();
        let mut way = Vec::new();
        let mut at = well;
        while at != out && let Some(p) = net.pipe(lay.main[at]) {
            way.push(p);
            at = net.pipes[p].to;
        }
        if at != out {
            way.truncate(1);
        }
        if spec.discharge_level.is_none() {
            let d = way.last().map_or(self.lim.sizes[0].d, |p| net.pipes[*p].d);
            let level = net.discharge_level(&self.lim, &lay.main, out, d);
            let why = if net.nodes[out].anchor { "the lowest level that it can take" } else { "the highest level that the limits allow there" };
            self.notes.push(format!(
                "No discharge level was entered for the lift station at {}. It discharges into {target} at {}, {why}.",
                spec.wet_well_node, show(&self.m).length(level)
            ));
            spec.discharge_level = Some(level);
        }
        if let Some(&last) = way.last() {
            let mut main = lay.main.clone();
            main[well] = NONE;
            for &p in &way[..way.len() - 1] {
                main[net.pipes[p].to] = net.pipes[p].link;
            }
            let p = &net.pipes[last];
            let new = net.orient(main, Some((p.to, p.from)));
            self.adopt(&net, new);
        }
        let done = lift_station::apply(&mut self.m, &spec)?;
        self.notes.extend(done.notes);
        self.paths.mains.remove(&spec.wet_well_node);
        Ok(())
    }

    fn finish(mut self, before: Figures, first: Option<Run>) -> Result<Plan, DesignError> {
        let (stage, run) = self.size()?;
        for (id, z) in &self.made.ground {
            let Some(id) = self.m.node(id).map(|n| n.id.to_owned()) else { continue };
            let old = self.m.elevation_provenance.get(&id);
            let raw_fetched_value = old.and_then(|p| p.raw_fetched_value.or((p.origin == ElevationOrigin::Fetched).then_some(p.value)));
            let record = ElevationProvenance::new(z / stage.net.k, ElevationOrigin::Designed, self.m.is_si());
            self.m.elevation_provenance.insert(id, ElevationProvenance { raw_fetched_value, ..record });
        }
        // Differences below the accuracy of a levelling are no reason to touch a finished design.
        let (m, run) = match first {
            Some(mut run) if self.input.elevation_metadata.derived_data_status == DerivedDataStatus::Recomputed && diff::equal(&self.input, &self.m) => {
                if let Some(inflow) = &self.inflow {
                    run.without_surges(&stage.net, &stage.lay, inflow);
                }
                ((*self.input).clone(), run)
            }
            _ => {
                self.m.elevation_metadata.mark_recomputed();
                (self.m, run)
            }
        };
        let inflow = self.inflow.unwrap_or_default();
        let state = State {
            input: self.input, options: self.o, made: self.made, lowered: self.lowered, paths: self.paths, inflow, notes: self.notes,
            merged: self.merged,
        };
        self.job.set_progress(1.0);
        check::build(m, stage, run, &self.lim, before, state, self.runs)
    }
}

/// Texts with the numbers of a stage use the units of the project.
pub(super) fn show(m: &SwmmModel) -> Show {
    Show(m.options.flow_units)
}
