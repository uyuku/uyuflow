//! Verification of the designed model and the figures of the plan.

use super::grade::{Graded, Start};
use super::limits::Limits;
use super::manning::{GRAVITY, capacity, normal_depth, slope_for_full_velocity, specific_energy, velocity};
use super::net::{Net, Pipe};
use super::plan::{FILL_TOLERANCE, LEVEL_TOLERANCE, Stage, State, VELOCITY_TOLERANCE, show};
use super::route::Layout;
use super::simulate::Run;
use super::*;
use crate::export::boq::{WorkItem, for_swmm};
use crate::swmm::model::{OutfallKind, SwmmElementKind, slope_of};

/// Continuity errors above this make the results doubtful, as the SWMM user's manual says.
const CONTINUITY: f64 = 10.0;

/// The final model with everything known about it. Pipe levels are those of the model.
pub(super) struct View<'a> {
    pub m: &'a SwmmModel,
    pub net: &'a Net,
    pub lay: &'a Layout,
    pub graded: &'a Graded,
    pub run: &'a Run,
    pub lim: &'a Limits,
    pub state: &'a State,
    pub show: Show,
    /// Node inverts, m.
    pub sump: Vec<f64>,
    pub into: Vec<Vec<usize>>,
}

impl View<'_> {
    pub fn slope(&self, i: usize) -> f64 {
        let p = &self.net.pipes[i];
        slope_of(p.start - p.end, p.length).unwrap_or(0.0)
    }

    /// Ground to pipe invert at both ends.
    pub fn depths(&self, i: usize) -> [f64; 2] {
        let p = &self.net.pipes[i];
        [self.net.nodes[p.from].ground - p.start, self.net.nodes[p.to].ground - p.end]
    }

    pub fn conduit(&self, i: usize) -> SwmmElementRef {
        SwmmElementRef::new(SwmmElementKind::Conduit, self.net.name(i))
    }

    pub fn is_main(&self, i: usize) -> bool {
        let p = &self.net.pipes[i];
        self.lay.main[p.from] == p.link
    }

    fn water(&self, n: usize) -> f64 {
        self.sump[n] + self.run.depth[n]
    }
}

/// Key figures of any model, for the comparison.
pub(super) fn figures(m: &SwmmModel, keep: &BTreeSet<String>, lim: &Limits, run: Option<&Run>) -> Result<Figures, DesignError> {
    let net = Net::new(m, keep, f64::INFINITY, &Decisions::default())?;
    let k = net.k;
    let mut f = Figures {
        manholes: m.junctions.len(), conduits: net.pipes.len(), length_m: 0.0, max_depth_m: 0.0, mean_depth_m: 0.0,
        excavation_m3: 0.0, min_slope: None, max_slope: None, adverse: 0, drops: 0, highest_drop_m: 0.0, cost: None,
        currency: m.settings.rates.currency, unpriced: 0, hydraulics: None,
    };
    let depths: Vec<f64> = 
        m.nodes().zip(&net.nodes).filter(|(_, n)| n.used && !n.outfall).filter_map(|(v, _)| v.max_depth).map(|d| d * k).collect();
    f.max_depth_m = depths.iter().copied().fold(0.0, f64::max);
    f.mean_depth_m = if depths.is_empty() { 0.0 } else { depths.iter().sum::<f64>() / depths.len() as f64 };
    for p in &net.pipes {
        f.length_m += p.length;
        if let Some(s) = slope_of(p.start - p.end, p.length) {
            f.min_slope = Some(f.min_slope.map_or(s, |v: f64| v.min(s)));
            f.max_slope = Some(f.max_slope.map_or(s, |v: f64| v.max(s)));
            f.adverse += usize::from(s <= 0.0);
        }
        let to = &net.nodes[p.to];
        let height = p.end - to.invert;
        if !to.outfall && !to.storage && height >= lim.drop - 1e-6 {
            f.drops += 1;
            f.highest_drop_m = f.highest_drop_m.max(height);
        }
    }
    let bill = for_swmm(m, &m.settings.design, &m.settings.rates);
    f.excavation_m3 = bill.lines.iter().filter(|l| l.item == WorkItem::Excavation).map(|l| l.quantity).sum();
    f.unpriced = bill.unpriced();
    f.cost = (bill.is_priced() && f.unpriced == 0).then(|| bill.total());
    f.hydraulics = run.map(|r| {
        let of = |v: &[f64]| net.pipes.iter().map(|p| v[p.link]).fold(0.0, f64::max);
        let flooded = r.flooding.iter().filter(|v| **v > 0.0);
        let mut high = vec![false; net.nodes.len()];
        for p in net.pipes.iter().filter(|p| !net.nodes[p.from].storage) {
            high[p.from] |= net.nodes[p.from].invert + r.depth[p.from] > p.start + p.d + LEVEL_TOLERANCE;
        }
        Hydraulics {
            max_velocity: of(&r.velocity),
            max_fullness: of(&r.fullness),
            surcharged_nodes: high.iter().filter(|h| **h).count(),
            flooded_nodes: flooded.clone().count(),
            flooding_m3: flooded.sum(),
            continuity: r.results.continuity,
        }
    });
    Ok(f)
}

/// Collects the plan of a finished design.
pub(super) fn build(
    m: SwmmModel, mut stage: Stage, run: Run, lim: &Limits, before: Figures, state: State, runs: u32,
) -> Result<Plan, DesignError> {
    // What counts is what stands in the model.
    let real = Net::new(&m, &state.options.keep, lim.depth, &state.made)?;
    for (a, b) in stage.net.pipes.iter_mut().zip(&real.pipes) {
        (a.start, a.end, a.d) = (b.start, b.end, b.d);
    }
    let mut into = vec![Vec::new(); real.nodes.len()];
    real.pipes.iter().enumerate().for_each(|(i, p)| into[p.to].push(i));
    let v = View {
        m: &m, net: &stage.net, lay: &stage.lay, graded: &stage.graded, run: &run, lim, state: &state, show: show(&m),
        sump: real.nodes.iter().map(|n| n.invert).collect(), into,
    };
    let after = figures(&m, &state.options.keep, lim, Some(&run))?;
    let unresolved = v.unresolved();
    let changes = v.changes();
    let (systems, owner) = v.systems(&changes, &unresolved);
    let reaches = v.reaches(&owner);
    let violations = v.violations();
    let (drops, ground) = (v.drops(), v.ground());
    let notes = v.notes(&stage.ground, &ground, &drops, runs);
    Ok(Plan {
        compliant: unresolved.is_empty() && violations.is_empty(),
        results: Arc::clone(&run.results),
        limits: lim.used.clone(),
        model: m, changes, before, after, reaches, drops, unresolved, violations, systems, ground, notes, runs, state,
    })
}

impl View<'_> {
    fn reaches(&self, owner: &[usize]) -> Vec<Reach> {
        self.net.pipes.iter().enumerate().map(|(i, p)| {
            let [depth_from_m, depth_to_m] = self.depths(i);
            Reach {
                conduit: self.net.name(i).to_owned(),
                from: self.net.id(p.from).to_owned(),
                to: self.net.id(p.to).to_owned(),
                length_m: p.length,
                diameter_mm: 1000.0 * p.d,
                slope: self.slope(i),
                invert_from_m: p.start,
                invert_to_m: p.end,
                depth_from_m,
                depth_to_m,
                flow_lps: 1000.0 * self.run.flow[p.link],
                velocity: self.run.velocity[p.link],
                fullness: self.run.fullness[p.link],
                capacity_lps: 1000.0 * p.barrels * capacity(p.d, self.slope(i), p.n, self.lim.fill),
                head_reach: !self.is_main(i),
                system: owner[i],
            }
        }).collect()
    }

    fn drops(&self) -> Vec<Drop> {
        let mut out = Vec::new();
        for (i, p) in self.net.pipes.iter().enumerate() {
            let node = &self.net.nodes[p.to];
            let height = p.end - self.sump[p.to];
            if node.outfall || node.storage || height < self.lim.drop - 1e-6 {
                continue;
            }
            let q = self.run.flow[p.link] / p.barrels;
            let v = velocity(q, p.d, self.slope(i), p.n);
            let below = self.net.pipe(self.lay.main[p.to]).map_or(self.sump[p.to], |j| {
                let o = &self.net.pipes[j];
                o.start + specific_energy(self.run.flow[o.link] / o.barrels, o.d, self.slope(j), o.n)
            });
            let loss = (p.end + specific_energy(q, p.d, self.slope(i), p.n) - below).max(0.0);
            out.push(Drop {
                node: self.net.id(p.to).to_owned(),
                conduit: self.net.name(i).to_owned(),
                height_m: height,
                flow_lps: 1000.0 * self.run.flow[p.link],
                velocity: v,
                energy_loss_m: loss,
                power_w: 1000.0 * GRAVITY * self.run.flow[p.link] * loss,
                jet_throw_m: v * (2.0 * height / GRAVITY).sqrt(),
                manhole_diameter_m: self.lim.manhole,
            });
        }
        out
    }

    fn ground(&self) -> Vec<GroundDeviation> {
        self.m.nodes().zip(&self.net.nodes).enumerate().filter(|(_, (_, n))| n.used).filter_map(|(i, (v, n))| {
            let raw = v.ground.raw? * self.net.k;
            let ends = self.net.graph.neighbors(i).iter().filter_map(|(l, _)| self.net.pipe(*l)).map(|p| {
                let p = &self.net.pipes[p];
                p.d + if p.from == i { p.start } else { p.end }
            });
            let crown = ends.fold(f64::NEG_INFINITY, f64::max);
            ((raw - n.ground).abs() > 1e-6).then(|| GroundDeviation {
                node: v.id.to_owned(), raw_m: raw, design_m: n.ground, cover_on_raw_m: raw - crown,
            })
        }).collect()
    }

    fn violations(&self) -> Vec<Violation> {
        let (lim, show, net, run) = (self.lim, self.show, self.net, self.run);
        let mut out = Vec::new();
        let mut add = |limit, element: Option<SwmmElementRef>, value: f64, allowed: f64, text: String| {
            out.push(Violation { limit, element, value, allowed, text });
        };
        let c = run.results.continuity;
        for (name, e) in [("runoff", c.runoff), ("flow", c.flow)] {
            if e.abs() > CONTINUITY {
                let text = format!("The simulation loses or gains {} % in {name}; shorten the time steps", fmt_trim(e, 1));
                add(Limit::Continuity, None, e.abs(), CONTINUITY, text);
            }
        }
        for (n, v) in self.m.nodes().enumerate() {
            let (node, id) = (&net.nodes[n], v.id);
            let at = || Some(SwmmElementRef::new(v.kind, id));
            if run.flooding[n] > 0.0 {
                add(Limit::Flooding, at(), run.flooding[n], 0.0, format!("{id} floods with {}", show.at_least_one(run.flooding[n])));
            }
            if !node.used || node.outfall || node.storage {
                continue;
            }
            let free = node.ground - self.water(n);
            if free < lim.freeboard - LEVEL_TOLERANCE {
                let text = format!("The water in {id} rises to {} below the rim; {} is required", show.length(free), show.length(lim.freeboard));
                add(Limit::Freeboard, at(), free, lim.freeboard, text);
            }
            let sewers = || net.graph.neighbors(n).iter().filter_map(|(l, _)| net.pipe(*l));
            let deep = sewers().any(|p| self.depths(p)[usize::from(net.pipes[p].to == n)] > net.pipes[p].limit);
            let (depth, limit) = (node.ground - self.sump[n], sewers().map(|p| net.pipes[p].limit).fold(lim.depth, f64::max));
            if !deep && depth > limit + LEVEL_TOLERANCE {
                let text = format!("{id} has to be {} deep to reach a link with given levels; the limit is {}", show.length(depth), show.length(limit));
                add(Limit::Depth, at(), depth, limit, text);
            }
        }
        for (i, p) in net.pipes.iter().enumerate() {
            let (id, at) = (net.name(i), || Some(self.conduit(i)));
            let slope = self.slope(i);
            let (fill, v) = (run.fullness[p.link], run.velocity[p.link]);
            let start = &net.nodes[p.from];
            let above = self.water(p.from) - (p.start + p.d);
            if !start.storage && above > LEVEL_TOLERANCE {
                let text = format!("The water at the start of {id} stands {} above the crown", show.length(above));
                add(Limit::Surcharge, at(), above, 0.0, text);
            }
            if fill > lim.fill + FILL_TOLERANCE {
                let text = format!("{id} is {} % full; {} % is allowed", fmt_trim(100.0 * fill, 0), fmt_trim(100.0 * lim.fill, 0));
                add(Limit::Fullness, at(), fill, lim.fill, text);
            }
            if v > lim.fastest * VELOCITY_TOLERANCE {
                let text = format!("{id} reaches {}; {} is allowed", show.velocity(v), show.velocity(lim.fastest));
                add(Limit::FastFlow, at(), v, lim.fastest, text);
            }
            if lim.cleansing == Cleansing::PeakFlow {
                let v = velocity(run.flow[p.link] / p.barrels, p.d, slope, p.n);
                if v < lim.slowest * 0.99 {
                    let text = format!("{id} only reaches {} at peak flow; {} is required", show.velocity(v), show.velocity(lim.slowest));
                    add(Limit::SlowFlow, at(), v, lim.slowest, text);
                }
            }
            if let Some(size) = lim.size(p.d) {
                let least = size.flattest.max(slope_for_full_velocity(p.d, p.n, lim.slowest));
                if slope < least * (1.0 - 1e-4) {
                    let text = format!("{id} falls {}; {} is required", show.slope(slope), show.slope(least));
                    add(Limit::FlatSlope, at(), slope, least, text);
                }
                if slope > size.steepest * (1.0 + 1e-4) {
                    let text = format!("{id} falls {}; {} is allowed", show.slope(slope), show.slope(size.steepest));
                    add(Limit::SteepSlope, at(), slope, size.steepest, text);
                }
                if p.length > size.spacing * 1.002 {
                    let text = format!("{id} is {} long; a manhole is required every {}", show.length(p.length), show.length(size.spacing));
                    add(Limit::Spacing, at(), p.length, size.spacing, text);
                }
            }
            for (n, depth) in [p.from, p.to].into_iter().zip(self.depths(i)) {
                // A pipe comes to the surface at its outfall.
                if !net.nodes[n].outfall && depth - p.d < lim.cover - 1e-4 {
                    let text = format!("{id} has {} of cover at {}; {} is required", show.length(depth - p.d), net.id(n), show.length(lim.cover));
                    add(Limit::Cover, at(), depth - p.d, lim.cover, text);
                }
            }
            let widest = self.into[p.from].iter().map(|j| net.pipes[*j].d).fold(start.given_d, f64::max);
            if self.is_main(i) && !start.storage && p.d < widest - 5e-4 {
                let text = format!("{id} is {}, smaller than the {} upstream", show.diameter(1e3 * p.d), show.diameter(1e3 * widest));
                add(Limit::SmallerDownstream, at(), 1e3 * p.d, 1e3 * widest, text);
            }
        }
        out
    }

    fn notes(&self, ground: &super::ground::Ground, moved: &[GroundDeviation], drops: &[Drop], runs: u32) -> Vec<String> {
        let (net, state, show) = (self.net, self.state, self.show);
        let mut out = state.notes.clone();
        out.push(format!(
            "Design flows are the peaks of dynamic wave simulations with the rainfall and inflows of the project ({}). Make sure that they describe the design storm.",
            counted(runs as usize, "run", "runs")
        ));
        let given = self.m.conduits.len() - net.pipes.len();
        if given > 0 {
            out.push(format!(
                "{}: other sections, culverts, pressure pipes and those to be kept.",
                counted(given, "conduit is not designed and keeps its levels", "conduits are not designed and keep their levels")
            ));
        }
        if ground.from_rim > 0 {
            out.push(format!("{} taken from the rims.", counted(ground.from_rim, "ground level is missing and was", "ground levels are missing and were")));
        }
        if state.merged > 0 {
            out.push(format!("{} removed and the conduits joined.", counted(state.merged, "drop manhole of an earlier version was", "drop manholes of an earlier version were")));
        }
        if state.options.smoothing_m.is_some() {
            let most = moved.iter().map(|d| (d.raw_m - d.design_m).abs()).fold(0.0, f64::max);
            out.push(format!(
                "Smoothing moved {} by up to {}; surveyed and entered levels were not touched.",
                counted(moved.len(), "fetched ground level", "fetched ground levels"), show.length(most)
            ));
        }
        let heads: Vec<String> = (0..net.pipes.len()).filter(|i| !self.is_main(*i)).map(|i| net.name(i).to_owned()).collect();
        if !heads.is_empty() {
            out.push(format!(
                "{} above the outlet of the upper manhole for what enters along the way: {}. When the water in that manhole stands higher, a part of it goes there too; the simulation includes this.",
                counted(heads.len(), "conduit starts", "conduits start"), list(&heads)
            ));
        }
        let bare = |i: usize, d: f64| self.depths(i)[1] - d < self.lim.cover - 1e-4;
        let shallow = net.pipes.iter().enumerate().filter(|(i, p)| net.nodes[p.to].outfall && bare(*i, p.d)).count();
        if shallow > 0 {
            out.push(format!("{} less than the least cover at the outfall, where a pipe comes to the surface.", counted(shallow, "sewer has", "sewers have")));
        }
        let drowned: Vec<String> = self.m.outfalls.iter().filter(|o| {
            let level = if let OutfallKind::Fixed(z) = o.kind { z * net.k } else { return false };
            net.graph.node(&o.id).is_some_and(|n| self.into[n].iter().any(|i| net.pipes[*i].end < level))
        }).map(|o| o.id.clone()).collect();
        if !drowned.is_empty() {
            out.push(format!(
                "The water at {} stands above the sewer from the start, so the simulation begins with a surge into empty pipes. Give the manholes an initial depth if it floods them.",
                list(&drowned)
            ));
        }
        if self.lim.freeboard <= 0.0 {
            out.push("No freeboard is set: the water may rise to the rim in manholes, as long as no sewer is surcharged.".into());
        }
        if !drops.is_empty() {
            out.push("The energy to be absorbed at a drop is the difference of the energy heads of uniform flow in both pipes; the throw is that of a free jet. Choose the type of drop manhole with these values.".into());
        }
        if self.lim.cleansing == Cleansing::PeakFlow {
            let speed = |i: usize| self.run.velocity[net.pipes[i].link];
            let slow: Vec<usize> = (0..net.pipes.len())
                .filter(|i| self.run.flow[net.pipes[*i].link] > 1e-6 && speed(*i) < 0.99 * self.lim.slowest)
                .collect();
            if let Some(&i) = slow.iter().min_by(|a, b| speed(**a).total_cmp(&speed(**b))) {
                out.push(format!(
                    "The least velocity is checked with uniform flow at the peak. In {} the simulation shows less, because deeper water downstream slows the flow; the lowest is {} in {}.",
                    counted(slow.len(), "sewer", "sewers"), show.velocity(speed(i)), net.name(i)
                ));
            }
        }
        let dry = net.pipes.iter().filter(|p| self.run.flow[p.link] <= 1e-6).count();
        if dry > 0 {
            out.push(format!("{} the least diameter.", counted(dry, "conduit stays dry in the simulation and gets", "conduits stay dry in the simulation and get")));
        }
        let slope = |p: &Pipe| slope_of(p.start - p.end, p.length).unwrap_or(0.0);
        let over = |p: &&Pipe| normal_depth(self.run.flow[p.link] / p.barrels, p.d, slope(p), p.n).is_none();
        let crowns = net.pipes.iter().filter(over).count();
        if crowns > 0 {
            out.push(format!("{} more than Manning's formula allows with a free surface.", counted(crowns, "conduit carries", "conduits carry")));
        }
        out.push("Cover and depth are checked at the manholes; the ground between them is taken as straight.".into());
        out
    }
}

/// All conduits that are not the outlet of their node start as head reaches.
pub(super) fn starts(net: &Net, lay: &Layout) -> Vec<Start> {
    net.pipes.iter().map(|p| if lay.main[p.from] == p.link { Start::Main } else { Start::Head }).collect()
}

