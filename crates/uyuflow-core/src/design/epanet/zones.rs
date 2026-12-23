//! Pressure zones: pumps for areas that no pipe size can supply, balancing tanks for them, and
//! pressure reducing valves for areas under too much pressure.

use std::collections::{HashMap, HashSet, VecDeque};

use super::basis::Basis;
use super::layout::{Names, TAG, cut};
use super::sizing::{Record, Sizer};
use super::{Boost, DesignError, Options, Problem, PumpCurve, Reason, TankOptions, Zone, ZoneKind};
use crate::analysis::demand::Demands;
use crate::analysis::graph::{Graph, UNREACHED};
use crate::analysis::review::Element;
use crate::analysis::trace::one_way;
use crate::cancel::Job;
use crate::epanet::model::{
    Curve, CurveType, ElementKind, ElementRef, EpanetModel, Junction, Pipe, PipeStatus, Pump, PumpStatus, Tank, Valve,
    ValveStatus, ValveType,
};
use crate::geometry::{Point2, point_along};
use crate::util::fmt_trim;

/// Least pressure left behind a valve, so that the pipe there stays under pressure, in metres.
const BEHIND_VALVE: f64 = 5.0;
/// Assumed depth of the outlet of a reservoir below its water level, in metres.
const OUTLET_DEPTH: f64 = 1.0;
/// Boundary pipes that bring less than this share of the largest inflow are closed instead.
const MINOR_FEED: f64 = 0.05;
const ROUNDS: usize = 12;
/// Share of the range between lowest and highest pressure by which a zone may reach beyond the places
/// that need it, and that is kept free for head losses in it.
const BLEND: f64 = 0.25;
/// Loss of pressure outside an area that larger pipes are trusted to win back, in metres.
const LOST: f64 = 3.0;
/// Reserve of the pumps against the losses of the final pipe sizes, in metres.
const SPARE: f64 = 0.1;
const NO_HEAD: &str = "Not enough head";
const NO_VALVE: &str = "Pressure cannot be reduced by a valve";

type Result<T> = std::result::Result<T, DesignError>;

/// Connected junctions with a common problem, and everything that is supplied only through them.
struct Area {
    core: Vec<usize>,
    nodes: Vec<usize>,
    inside: Vec<bool>,
}

/// Link between an area and the rest of the network.
struct Border {
    link: usize,
    outer: usize,
    inner: usize,
    /// Greatest flow into the area, in L/s.
    inflow: f64,
}

#[derive(Clone)]
pub(super) struct Zoning<'a> {
    b: &'a Basis,
    o: &'a Options,
    pub m: EpanetModel,
    names: Names,
    /// Size of short station pipes and valves: the pipe they belong to.
    pub follows: HashMap<String, String>,
    pub zones: Vec<Zone>,
    pub problems: Vec<Problem>,
    pub reasons: HashMap<Element, Reason>,
    /// Junctions of areas that could not be helped.
    given_up: HashSet<String>,
    pub notes: Vec<String>,
    stations: Vec<Station>,
    /// m³ kept in designed tanks for fire fighting.
    fire_reserve: f64,
    shape: Shape,
}

/// Number of elements and link directions of the network that the present graph describes. New
/// elements are appended, so the indexes of the graph stay valid while a round adds stations.
#[derive(Clone, Default)]
struct Shape {
    junctions: usize,
    reservoirs: usize,
    pipes: usize,
    pumps: usize,
    one_way: Vec<bool>,
}

fn net(kind: ElementKind, id: &str) -> Element {
    Element::Net(ElementRef::new(kind, id))
}

impl<'a> Zoning<'a> {
    pub fn new(m: EpanetModel, b: &'a Basis, o: &'a Options, fire_reserve: f64) -> Self {
        Self {
            b, o, names: Names::new(&m), m, follows: HashMap::new(), zones: Vec::new(), problems: Vec::new(),
            reasons: HashMap::new(), given_up: HashSet::new(), notes: Vec::new(),
            stations: Vec::new(), fire_reserve, shape: Shape::default(),
        }
    }

    fn observe(&mut self) {
        let m = &self.m;
        self.shape = Shape {
            junctions: m.junctions.len(), reservoirs: m.reservoirs.len(), pipes: m.pipes.len(), pumps: m.pumps.len(),
            one_way: one_way(m),
        };
    }

    pub fn sizer(&self) -> Result<Sizer<'a>> {
        Sizer::new(self.m.clone(), self.b, |id| !self.o.locked.contains(id), &self.follows)
    }

    /// The network with pipes sized for their flow alone, and its simulation.
    fn coarse(&self, job: &Job) -> Result<(Sizer<'a>, Record)> {
        let mut s = self.sizer()?;
        s.carry(job)?;
        let r = s.record()?;
        Ok((s, r))
    }

    fn elevation(&self, n: usize) -> f64 {
        let (nj, nr) = (self.shape.junctions, self.shape.reservoirs);
        let v = if n < nj {
            self.m.junctions[n].elevation
        } else if n < nj + nr {
            self.lowest_head(n - nj) - OUTLET_DEPTH / self.b.u.len
        } else {
            self.m.tanks[n - nj - nr].elevation
        };
        v * self.b.u.len
    }

    fn head_range(&self, reservoir: usize) -> (f64, f64) {
        let r = &self.m.reservoirs[reservoir];
        let pattern = self.m.pattern(&r.head_pattern).map_or(&[1.0][..], |p| &p.multipliers[..]);
        pattern.iter().map(|k| k * r.head).fold((f64::INFINITY, f64::NEG_INFINITY), |a, h| (a.0.min(h), a.1.max(h)))
    }

    fn lowest_head(&self, reservoir: usize) -> f64 {
        self.head_range(reservoir).0
    }

    /// Highest pressure of each junction in metres of water: the greater of the simulated one and,
    /// for supply by gravity, the one without flow.
    pub fn highest(&mut self, g: &Graph, r: &Record) -> Vec<f64> {
        self.observe();
        let nj = self.m.junctions.len();
        let still = static_heads(&self.m, g, &r.opened, self.b.u.len, self.b.u.sg, |p| self.b.u.to_m(p));
        (0..nj).map(|n| ((still[n] - self.elevation(n)) * self.b.u.sg).max(r.high[n])).collect()
    }

    /// Splits the marked junctions into areas, each with what depends on it. An area inside another
    /// one is left for the next round.
    fn areas(&self, g: &Graph, r: &Record, marked: &[bool]) -> Vec<Area> {
        let (nj, nr, nn) = (self.m.junctions.len(), self.m.reservoirs.len(), g.nodes.len());
        let along = |l: usize, from: usize| {
            r.opened[l] && (!self.shape.one_way[l] || g.ends[l].is_some_and(|(a, _)| a == from))
        };
        // A tank that a reservoir can fill depends on that supply; only others are sources.
        let filled = g.reach(nj..nj + nr, |l, from, _| along(l, from));
        let sources: Vec<usize> = (nj..nn).filter(|n| *n < nj + nr || filled[*n] == UNREACHED).collect();
        let is_marked = |n: usize| n < nj && marked[n];
        let (of, count) =
            g.components(|l| r.opened[l] && g.ends[l].is_some_and(|(a, b)| is_marked(a) && is_marked(b)));
        let mut cores: Vec<Vec<usize>> = vec![Vec::new(); count];
        (0..nj).filter(|n| marked[*n]).for_each(|n| cores[of[n]].push(n));
        let mut areas: Vec<Area> = cores.into_iter().filter(|c| !c.is_empty()).map(|core| {
            let mut inside = vec![false; nn];
            core.iter().for_each(|n| inside[*n] = true);
            let other_way = g.reach(sources.iter().copied(), |l, from, to| along(l, from) && !inside[to]);
            let mut queue: VecDeque<usize> = core.iter().copied().collect();
            while let Some(n) = queue.pop_front() {
                for &(l, to) in g.neighbors(n) {
                    if r.opened[l] && !inside[to] && other_way[to] == UNREACHED {
                        inside[to] = true;
                        queue.push_back(to);
                    }
                }
            }
            Area { nodes: (0..nn).filter(|n| inside[*n]).collect(), core, inside }
        }).collect();
        areas.sort_by(|a, b| b.nodes.len().cmp(&a.nodes.len()).then(a.core.cmp(&b.core)));
        let mut taken = vec![false; nn];
        areas.retain(|a| {
            let free = a.nodes.iter().all(|n| !taken[*n]);
            if free {
                a.nodes.iter().for_each(|n| taken[*n] = true);
            }
            free
        });
        areas
    }

    fn borders(&self, g: &Graph, r: &Record, area: &Area) -> Vec<Border> {
        let mut all = Vec::new();
        for &inner in &area.nodes {
            for &(link, outer) in g.neighbors(inner).iter().filter(|(l, o)| !area.inside[*o] && r.opened[*l]) {
                let sign = if g.ends[link].is_some_and(|(a, _)| a == outer) { 1.0 } else { -1.0 };
                let inflow = r.flow.column(link).map(|q| sign * q).fold(0.0, f64::max);
                all.push(Border { link, outer, inner, inflow });
            }
        }
        // Rounded, so that equal feeds keep their order whatever the units.
        all.sort_by_key(|x| (-(x.inflow * 100.0).round() as i64, x.link));
        all
    }

    fn junction_elements(&self, g: &Graph, nodes: &[usize]) -> Vec<Element> {
        nodes.iter().filter(|n| **n < self.shape.junctions).map(|n| net(ElementKind::Junction, &g.nodes[*n])).collect()
    }

    fn give_up(&mut self, g: &Graph, nodes: &[usize], title: &str, message: String, advice: &str) {
        let elements = self.junction_elements(g, nodes);
        self.given_up.extend(nodes.iter().map(|n| g.nodes[*n].clone()));
        self.problems.push(Problem {
            title: title.into(), elements, message, advice: advice.into(), violation: true, limit: None,
        });
    }

    // ---- Areas under too much pressure ----

    /// Adds pressure reducing valves until no junction is above the limit.
    pub fn reduce(&mut self, job: &Job) -> Result<()> {
        for round in 0..ROUNDS {
            job.set_progress(round as f64 / ROUNDS as f64);
            let (s, r) = self.coarse(job)?;
            let top = self.highest(s.graph(), &r);
            if !self.reduce_once(s.graph(), &r, &top, job)? {
                break;
            }
        }
        Ok(())
    }

    /// One round for the given simulation and highest pressures. Returns whether anything was added.
    pub fn reduce_once(&mut self, g: &Graph, r: &Record, top: &[f64], job: &Job) -> Result<bool> {
        self.observe();
        let marked: Vec<bool> = self.m.junctions.iter().enumerate()
            .map(|(n, j)| top[n] > self.b.p_max + 0.01 && !self.given_up.contains(&j.id)).collect();
        let areas = self.areas(g, r, &self.rounded(g, r, top, marked));
        let before = self.clone();
        let placed = areas.iter().filter(|a| self.reduce_area(g, r, top, a)).count();
        if placed == 0 {
            return Ok(false);
        }
        if self.harm(g, r, &areas, job)?.is_none() {
            return Ok(true);
        }
        // Some valve does harm: find it, area by area.
        *self = before;
        let mut added = false;
        for area in &areas {
            let before = self.clone();
            if !self.reduce_area(g, r, top, area) {
                continue;
            }
            match self.harm(g, r, std::slice::from_ref(area), job)? {
                None => added = true,
                Some(text) => {
                    *self = before;
                    let worst = area.core.iter().map(|n| top[*n]).fold(0.0, f64::max);
                    let text = format!("The area reaches {}, but behind a valve {text}", self.b.u.show_pressure(worst));
                    self.give_up(g, &self.over(area, top), NO_VALVE, text,
                        "Give the area a supply of its own, separate from the main that passes through it.");
                }
            }
        }
        Ok(added)
    }

    /// Adds the surroundings that a zone for the lowest place could also supply. Without them the
    /// border would follow every unevenness of the ground and leave zones of single junctions.
    fn rounded(&self, g: &Graph, r: &Record, top: &[f64], mut marked: Vec<bool>) -> Vec<bool> {
        let (nj, b) = (self.shape.junctions, self.b);
        let link = |l: usize, marked: &[bool]| {
            r.opened[l] && g.ends[l].is_some_and(|(a, b)| a < nj && b < nj && marked[a] && marked[b])
        };
        let (of, count) = g.components(|l| link(l, &marked));
        let mut cores: Vec<Vec<usize>> = vec![Vec::new(); count];
        (0..nj).filter(|n| marked[*n]).for_each(|n| cores[of[n]].push(n));
        let core = marked.clone();
        let band = (b.p_max - b.p_min) / b.u.sg;
        for nodes in cores.into_iter().filter(|c| !c.is_empty()) {
            let lowest = nodes.iter().map(|n| self.elevation(*n)).fold(f64::INFINITY, f64::min);
            let mut queue: VecDeque<usize> = nodes.into();
            let mut seen: HashSet<usize> = queue.iter().copied().collect();
            while let Some(n) = queue.pop_front() {
                for &(l, to) in g.neighbors(n) {
                    if to < nj && r.opened[l] && !core[to] && top[to] > b.p_max - BLEND * band
                        && self.elevation(to) < lowest + (1.0 - BLEND) * band && seen.insert(to)
                    {
                        marked[to] = true;
                        queue.push_back(to);
                    }
                }
            }
        }
        marked
    }

    /// Junctions of an area above the highest pressure.
    fn over(&self, area: &Area, top: &[f64]) -> Vec<usize> {
        area.core.iter().copied().filter(|n| top[*n] > self.b.p_max + 0.01).collect()
    }

    fn reduce_area(&mut self, g: &Graph, r: &Record, top: &[f64], area: &Area) -> bool {
        let over = self.over(area, top);
        if self.o.reduce.is_none() {
            let worst = area.core.iter().map(|n| top[*n]).fold(0.0, f64::max);
            let text = format!(
                "{} junctions reach up to {}, above {}. Pressure reducing valves are switched off for this design.",
                over.len(), self.b.u.show_pressure(worst), self.b.u.show_pressure(self.b.p_max)
            );
            self.give_up(g, &over, "Pressure above the limit", text, "Allow pressure reducing valves.");
            return false;
        }
        match self.reduction(g, r, top, area) {
            Ok(()) => true,
            Err((text, advice)) => {
                // Without the way to the high places behind it, the rest may still be reduced.
                if let Some(rest) = self.without_transit(g, r, top, area) {
                    let before = self.clone();
                    let placed: Vec<bool> = rest.iter().map(|a| self.reduction(g, r, top, a).is_ok()).collect();
                    if placed.contains(&true) {
                        let solved: HashSet<usize> = rest.iter().zip(&placed).filter(|(_, p)| **p)
                            .flat_map(|(a, _)| a.nodes.iter().copied()).collect();
                        let left: Vec<usize> = over.into_iter().filter(|n| !solved.contains(n)).collect();
                        if !left.is_empty() {
                            let text = format!(
                                "{} junctions stay on the main that carries water to higher consumers behind the area.",
                                left.len()
                            );
                            self.give_up(g, &left, "Pressure too high along a main to higher consumers", text,
                                "Give house connections there their own reducing valves, or connect them to the lower zone.");
                        }
                        return true;
                    }
                    *self = before;
                }
                self.give_up(g, &over, NO_VALVE, text, advice);
                false
            }
        }
    }

    /// The parts of an area that remain when its high places, which no zone for its lowest place can
    /// supply, stay connected to the network outside by the shortest and highest way.
    fn without_transit(&self, g: &Graph, r: &Record, top: &[f64], area: &Area) -> Option<Vec<Area>> {
        let (nj, b) = (self.shape.junctions, self.b);
        let band = (b.p_max - b.p_min) / b.u.sg;
        let lowest = self.over(area, top).into_iter().map(|n| self.elevation(n)).fold(f64::INFINITY, f64::min);
        let high = |n: usize| n >= nj || self.elevation(n) > lowest + (1.0 - BLEND) * band;
        let mut inside = area.inside.clone();
        let mut outer: Vec<usize> = self.borders(g, r, area).iter().filter(|x| x.inflow > 0.0).map(|x| x.outer).collect();
        outer.sort_unstable();
        outer.dedup();
        let tree = g.shortest_tree(&outer, None, |l, _, to| {
            let over = if to < nj { (top[to] - b.p_max).max(0.0) } else { 0.0 };
            (r.opened[l] && area.inside[to]).then(|| {
                let length = self.m.pipes.get(l).map_or(0.0, |p| p.length * b.u.len);
                length * (1.0 + over)
            })
        });
        let (of, count) = g.components(|l| r.opened[l] && g.ends[l].is_some_and(|(a, b)| {
            area.inside[a] && area.inside[b] && high(a) && high(b)
        }));
        let mut nearest: Vec<Option<usize>> = vec![None; count];
        for &n in area.nodes.iter().filter(|n| high(**n)) {
            inside[n] = false;
            if tree.via[n] != UNREACHED && nearest[of[n]].is_none_or(|k| tree.cost[n] < tree.cost[k]) {
                nearest[of[n]] = Some(n);
            }
        }
        if nearest.iter().all(Option::is_none) {
            return None;
        }
        for mut n in nearest.into_iter().flatten() {
            while let Some((a, b)) = g.ends.get(tree.via[n]).copied().flatten() {
                n = if a == n { b } else { a };
                inside[n] = false;
            }
        }
        let (of, count) = g.components(|l| r.opened[l] && g.ends[l].is_some_and(|(a, b)| inside[a] && inside[b]));
        let mut parts: Vec<Vec<usize>> = vec![Vec::new(); count];
        area.nodes.iter().filter(|n| inside[**n]).for_each(|n| parts[of[*n]].push(*n));
        let part = |nodes: Vec<usize>| {
            let mut inside = vec![false; g.nodes.len()];
            nodes.iter().for_each(|n| inside[*n] = true);
            Area { core: nodes.clone(), nodes, inside }
        };
        let is_over = |n: &usize| *n < nj && top[*n] > b.p_max + 0.01;
        Some(parts.into_iter().filter(|p| p.iter().any(is_over)).map(part).collect())
    }

    /// What the latest stations spoil: valves and pumps let no water back, which may have been the
    /// supply of others at some hours.
    fn harm(&self, g: &Graph, before: &Record, areas: &[Area], job: &Job) -> Result<Option<String>> {
        let (_, now) = self.coarse(job)?;
        let demands = Demands::new(&self.m);
        let (mut cut, mut weak) = (Vec::new(), Vec::new());
        for n in 0..before.low.len() {
            let q = demands.average(&self.m.junctions[n]);
            if q != 0.0 && now.cut_off[n] && !before.cut_off[n] {
                cut.push(n);
            } else if q > 0.0 && !areas.iter().any(|a| a.inside[n]) && before.low[n] >= self.b.p_min
                && now.low[n] < self.b.p_min - LOST
            {
                weak.push(n);
            }
        }
        Ok(match (cut.first(), weak.first()) {
            (Some(n), _) => Some(format!(
                "{} junctions lose their supply at some hours, for example {}.", cut.len(), g.nodes[*n]
            )),
            (None, Some(n)) => Some(format!(
                "{} consumers outside the area fall to {} and less, for example {}.", weak.len(),
                self.b.u.show_pressure(weak.iter().map(|n| now.low[*n]).fold(f64::MIN, f64::max)), g.nodes[*n]
            )),
            _ => None,
        })
    }

    /// Separates one area with valves. The error says why that is not possible and what helps.
    fn reduction(
        &mut self, g: &Graph, r: &Record, top: &[f64], area: &Area,
    ) -> std::result::Result<(), (String, &'static str)> {
        let (b, u, sg) = (self.b, self.b.u, self.b.u.sg);
        let (nj, np, nr) = (self.shape.junctions, self.shape.pipes, self.shape.reservoirs);
        let worst = area.core.iter().copied().max_by(|x, y| top[*x].total_cmp(&top[*y])).unwrap_or(0);
        let place = format!("{} at {}", u.show_pressure(top[worst]), g.nodes[worst]);
        // A tank among these junctions sets the pressure by its own level.
        for &t in area.nodes.iter().filter(|n| **n >= nj + nr) {
            let tank = &self.m.tanks[t - nj - nr];
            let level = (tank.elevation + tank.max_level) * u.len;
            if (level - self.elevation(worst)) * sg > b.p_max {
                return Err((
                    format!("Tank {} is filled through this area and its water level alone gives {place}.", tank.id),
                    "Lower the tank, or fill it through a main of its own and place the valve behind it.",
                ));
            }
        }
        let borders = self.borders(g, r, area);
        let largest = borders.first().map_or(0.0, |x| x.inflow);
        if largest <= 1e-3 {
            return Err((format!("No water enters the area with {place} during the simulation."), "Check the valve states."));
        }
        let most = self.o.reduce.as_ref().and_then(|x| x.max_feeds).unwrap_or(usize::MAX).max(1);
        let is_feed = |i: usize, x: &Border| i < most && x.inflow >= MINOR_FEED * largest;
        for (i, x) in borders.iter().enumerate().filter(|(_, x)| x.link >= np) {
            let one_way_out = g.ends[x.link].is_some_and(|(a, _)| a == x.inner) && self.shape.one_way[x.link];
            if one_way_out {
                continue;
            }
            let id = &g.links[x.link];
            if x.link < np + self.shape.pumps {
                if is_feed(i, x) {
                    return Err((
                        format!("Pump {id} delivers straight into the area and gives {place}."),
                        "Choose a pump with less head or a flatter curve, or control its speed.",
                    ));
                }
            } else {
                return Err((
                    format!("The area with {place} is connected through valve {id}, which the design does not change."),
                    "Lower the setting of this valve, or replace it by a pressure reducing valve.",
                ));
            }
        }
        let feeds: Vec<&Border> =
            borders.iter().enumerate().filter(|(i, x)| x.link < np && is_feed(*i, x)).map(|(_, x)| x).collect();
        let tops: Vec<f64> = (0..g.nodes.len()).map(|n| if n < nj { top[n] / sg + self.elevation(n) } else if n < nj + nr {
            self.head_range(n - nj).1 * u.len
        } else {
            let t = &self.m.tanks[n - nj - nr];
            (t.elevation + t.max_level) * u.len
        }).collect();
        let outer_top = |n: usize| tops[n];
        let before = feeds.iter().map(|x| outer_top(x.outer)).fold(f64::NEG_INFINITY, f64::max);

        // Head behind the valves: at most what the lowest junction bears, at least what every
        // consumer needs in each hour with the head losses of that hour.
        let junctions = || area.nodes.iter().copied().filter(|n| *n < nj && !r.cut_off[*n]);
        let bears = |n: usize| before - (top[n] - b.p_max) / sg;
        let demands = Demands::new(&self.m);
        let consumer: Vec<bool> = self.m.junctions[..nj].iter().map(|j| demands.average(j) > 0.0).collect();
        let mut low = area.nodes.iter().filter(|n| **n >= nj).map(|n| outer_top(*n)).fold(f64::NEG_INFINITY, f64::max);
        for t in 0..r.times.len() {
            let row = r.head.row(t);
            let feed = feeds.iter().map(|x| row[x.outer]).fold(f64::NEG_INFINITY, f64::max);
            for n in junctions() {
                let least = self.elevation(n) + if consumer[n] { b.p_min / sg } else { 0.0 };
                let loss = (feed - row[n]).max(0.0);
                // What these pipes lack can be won back by larger ones, as far as half of the loss.
                low = low.max(if least + loss <= feed { least + loss } else { (least + 0.5 * loss).min(feed) });
            }
        }
        // Places that bear less than the zone needs get a zone of their own in the next round.
        let mut head = junctions().map(bears).filter(|h| *h >= low - 1e-6).fold(f64::INFINITY, f64::min);
        for x in &feeds {
            let (_, z) = self.place(x, head, f64::NEG_INFINITY);
            head = head.min(z + b.p_set / sg);
        }
        let head = head.max(low);
        let eased = self.over(area, top).into_iter().filter(|n| top[*n] - (before - head) * sg <= b.p_max + 0.01).count();
        if eased == 0 || before - head < 1.0 {
            return Err((
                format!(
                    "The area with {place} also carries the water of higher consumers behind it, which need that head."
                ),
                "Supply the higher consumers through a main of their own, or give the low connections their own valves.",
            ));
        }

        let step = u.setting_step();
        let limit = format!("above {}", u.show_pressure(b.p_max));
        let reason = Reason { text: format!("{place} is {limit}") };
        let (mut devices, mut closed) = (Vec::new(), Vec::new());
        let plan: Vec<(usize, usize, bool, bool)> = borders.iter().enumerate().filter(|(_, x)| x.link < np)
            .map(|(i, x)| (i, x.link, g.ends[x.link].is_some_and(|(a, _)| a == x.outer), is_feed(i, x))).collect();
        for (i, p, from_start, feed) in plan {
            let id = self.m.pipes[p].id.clone();
            if !feed {
                let outer = &borders[i];
                let least = (0..r.times.len()).map(|t| r.head.row(t)[outer.outer]).fold(head, f64::min);
                let at = self.place(outer, least, head.max(outer_top(outer.outer)));
                if let Some(v) = self.close_border(p, from_start, at, &reason) {
                    closed.push(v);
                }
                continue;
            }
            let (fraction, z) = self.place(&borders[i], head, f64::NEG_INFINITY);
            let exact = (head - z) * sg;
            let rounded = (exact / step + 1e-6).floor() * step;
            let setting = if rounded / sg + z >= low - 1e-6 && rounded > 0.0 { rounded } else { exact };
            let name = format!("PRV-{id}");
            let valve = self.names.link(&name, "");
            let what = format!("pressure reducing valve {valve}");
            let s = cut(&mut self.m, &mut self.names, p, from_start, fraction, z / u.len, &valve, &what);
            let leader = self.follows.get(&id).cloned().unwrap_or(id);
            for link in [&s.stub, &valve] {
                self.follows.insert(link.clone(), leader.clone());
            }
            for (kind, id) in [
                (ElementKind::Junction, &s.inlet), (ElementKind::Junction, &s.outlet), (ElementKind::Pipe, &s.stub),
                (ElementKind::Valve, &valve),
            ] {
                self.reasons.insert(net(kind, id), reason.clone());
            }
            self.m.valves.push(Valve {
                id: valve.clone(), start: s.inlet, end: s.outlet, kind: ValveType::Prv, tag: TAG.into(),
                setting: (u.from_m(setting) * 1e4).round() / 1e4, diameter: self.m.pipes[p].diameter,
                description: "Designed pressure reducing valve".into(), ..Valve::default()
            });
            devices.push(valve);
        }
        self.zones.push(Zone {
            kind: ZoneKind::Reduced, devices, closed,
            nodes: area.nodes.iter().filter(|n| **n < nj).map(|n| g.nodes[*n].clone()).collect(),
            head: head / u.len,
        });
        Ok(())
    }

    /// Place of a station on a border pipe: share of the length from the outer end, and elevation.
    /// The ground must not be higher than the `low` side can fill, nor so low that the `high` side
    /// is above the highest pressure. As near to the outer end as this allows, with the ground
    /// rising or falling evenly between both ends.
    fn place(&self, x: &Border, low: f64, high: f64) -> (f64, f64) {
        let (outer, inner) = (self.elevation(x.outer), self.elevation(x.inner));
        let (most, least) = (low - BEHIND_VALVE / self.b.u.sg, high - self.b.p_max / self.b.u.sg);
        let z = outer.max(least).min(most).clamp(outer.min(inner), outer.max(inner));
        if (outer - inner).abs() < 1e-9 { (0.0, outer) } else { ((outer - z) / (outer - inner), z) }
    }

    /// Shuts a border pipe with a valve. A pipe that lets water only out of the area needs none.
    fn close_border(&mut self, p: usize, from_start: bool, (at, z): (f64, f64), reason: &Reason) -> Option<String> {
        let pipe = &self.m.pipes[p];
        if pipe.status == PipeStatus::CheckValve && !from_start {
            return None;
        }
        let (leader, diameter) = (pipe.id.clone(), pipe.diameter);
        let id = self.names.link(&format!("BV-{leader}"), "");
        let own = self.follows.get(&leader).cloned().unwrap_or(leader.clone());
        let reason = Reason { text: format!("Keeps the zone separate: {}", reason.text) };
        let (start, end) = if at > 0.0 {
            let what = format!("boundary valve {id}");
            let s = cut(&mut self.m, &mut self.names, p, from_start, at, z / self.b.u.len, &id, &what);
            self.follows.insert(s.stub.clone(), own.clone());
            self.reasons.insert(net(ElementKind::Pipe, &s.stub), reason.clone());
            self.reasons.insert(net(ElementKind::Junction, &s.inlet), reason.clone());
            (s.inlet, s.outlet)
        } else {
            // At the end of the pipe the valve stands directly at the junction.
            let line = self.m.polyline(&leader);
            let near = (1.0 / self.b.u.len / pipe.length.max(1e-9)).min(0.1);
            let pos = point_along(&line, if from_start { near } else { 1.0 - near }).map_or(Point2::default(), |p| p.0);
            let node = self.names.node(&id, "-OUT");
            let mut j = Junction::new(node.clone(), pos, z / self.b.u.len);
            (j.tag, j.description) = (TAG.into(), format!("Behind boundary valve {id}"));
            self.m.junctions.push(j);
            let pipe = &mut self.m.pipes[p];
            let end = if from_start { &mut pipe.start } else { &mut pipe.end };
            (std::mem::replace(end, node.clone()), node)
        };
        self.reasons.insert(net(ElementKind::Junction, &end), reason.clone());
        self.reasons.insert(net(ElementKind::Valve, &id), reason);
        self.follows.insert(id.clone(), own);
        self.m.valves.push(Valve {
            id: id.clone(), start, end, kind: ValveType::Tcv, status: ValveStatus::Closed, diameter,
            tag: TAG.into(), description: "Designed boundary valve, closed".into(), ..Valve::default()
        });
        Some(id)
    }

    // ---- Areas that need more head ----

    /// Adds pumps, and tanks if asked for, for areas that even the largest pipes cannot supply.
    pub fn boost(&mut self, job: &Job) -> Result<()> {
        // One area at a time: pumps change the flows of the others.
        for round in 0..4 * ROUNDS {
            job.set_progress(round as f64 / (4 * ROUNDS) as f64);
            let (mut s, r) = self.coarse(job)?;
            self.observe();
            let best = s.record_largest()?;
            let g = s.graph();
            let demands = Demands::new(&self.m);
            let consumer: Vec<bool> = self.m.junctions.iter().map(|j| demands.average(j) > 0.0).collect();
            // Pumps already chosen are adjusted by `tune`, not helped by further ones.
            let pumped: HashSet<&str> = self.stations.iter().flat_map(|s| &s.users).map(String::as_str).collect();
            let marked: Vec<bool> = self.m.junctions.iter().enumerate().map(|(n, j)| {
                best.low[n] < self.b.p_min - 0.01 && best.low[n].is_finite() && !self.given_up.contains(&j.id)
                    && !pumped.contains(j.id.as_str())
            }).collect();
            let areas: Vec<Area> =
                self.areas(g, &r, &marked).into_iter().filter(|a| a.core.iter().any(|n| consumer[*n])).collect();
            let mut placed = false;
            for area in areas {
                let before = self.clone();
                if !self.boost_area(g, &r, &area, &consumer, job)? {
                    continue;
                }
                match self.harm(g, &r, std::slice::from_ref(&area), job)? {
                    None => {
                        placed = true;
                        break;
                    }
                    Some(text) => {
                        *self = before;
                        self.give_up(g, &area.core, NO_HEAD, format!("The area needs more head, but behind pumps {text}"),
                            "Give the area a supply of its own, separate from the main that passes through it.");
                    }
                }
            }
            if !placed {
                break;
            }
        }
        Ok(())
    }

    fn boost_area(
        &mut self, g: &Graph, r: &Record, area: &Area, consumer: &[bool], job: &Job,
    ) -> Result<bool> {
        let u = self.b.u;
        let (nj, np) = (self.shape.junctions, self.shape.pipes);
        let users: Vec<usize> = area.nodes.iter().copied().filter(|n| *n < nj && consumer[*n]).collect();
        let lift = users.iter().map(|n| self.b.p_min - r.low[*n]).fold(0.0, f64::max) / u.sg;
        let borders = self.borders(g, r, area);
        let into = |t: usize| -> f64 {
            borders.iter().map(|x| {
                let q = r.flow.get(t, x.link).unwrap_or(0.0);
                if g.ends[x.link].is_some_and(|(a, _)| a == x.outer) { q } else { -q }
            }).sum()
        };
        let flow = (0..r.times.len()).map(into).fold(0.0, f64::max);
        let need = format!(
            "{} consumers stay below {} even with the largest pipes. The area needs about {} more head at {}.",
            area.core.iter().filter(|n| consumer[**n]).count(), u.show_pressure(self.b.p_min), u.show_length(lift),
            u.show_flow(flow)
        );
        let Some(boost) = self.o.boost.clone() else {
            self.give_up(g, &area.core, NO_HEAD, format!("{need} Pumps are switched off for this design."),
                "Allow pumps, raise the water level of the source, or supply the area from a higher source.");
            return Ok(false);
        };
        let Some(feed) = borders.first().filter(|x| x.inflow > 1e-3) else {
            self.give_up(g, &area.core, NO_HEAD, format!("{need} No water enters it during the simulation."),
                "Check the valve states and the connection of the area.");
            return Ok(false);
        };
        if feed.link >= np {
            let id = &g.links[feed.link];
            let text = if feed.link < np + self.shape.pumps {
                format!("{need} Pump {id} feeds the area and is too small.")
            } else {
                format!("{need} It is fed through valve {id}, which the design does not change.")
            };
            self.give_up(g, &area.core, NO_HEAD, text, "Replace or change this element for the duty given here.");
            return Ok(false);
        }

        let before = self.clone();
        let reason = Reason { text: need.clone() };
        let id = self.m.pipes[feed.link].id.clone();
        let from_start = g.ends[feed.link].is_some_and(|(a, _)| a == feed.outer);
        let first = self.names.link(&format!("PMP-{id}"), "");
        let range = |n: usize| (0..r.times.len()).map(|t| r.head.row(t)[n])
            .fold((f64::INFINITY, f64::NEG_INFINITY), |a, h| (a.0.min(h), a.1.max(h)));
        // Without flow the pumps press harder than at their duty point.
        let shut_off = if let PumpCurve::ThreePoint { shut_off, .. } = boost.curve { shut_off } else { 4.0 / 3.0 };
        let (suction, supply) = range(feed.outer);
        let depth = boost.tank.as_ref().map_or(0.0, |t| t.depth);
        let highest = supply + shut_off * (1.1 * lift + 1.0 + depth);
        let (at, z) = self.place(feed, suction, highest);
        let what = format!("pumps {first}");
        let s = cut(&mut self.m, &mut self.names, feed.link, from_start, at, z / u.len, &first, &what);
        self.follows.insert(s.stub.clone(), self.follows.get(&id).cloned().unwrap_or(id));
        let mut closed = Vec::new();
        for x in borders.iter().skip(1).filter(|x| x.link < np) {
            let at = self.place(x, range(x.outer).0, highest);
            closed.extend(self.close_border(x.link, g.ends[x.link].is_some_and(|(a, _)| a == x.outer), at, &reason));
        }
        let curve = self.names.curve(&first);
        let count = boost.parallel.max(1);
        let mut pumps = Vec::new();
        for i in 0..count + usize::from(boost.standby) {
            let id = if i == 0 { first.clone() } else { self.names.link(&first, "") };
            self.m.pumps.push(Pump {
                id: id.clone(), start: s.inlet.clone(), end: s.outlet.clone(), tag: TAG.into(), head_curve: curve.clone(),
                description: if i < count { "Designed pump" } else { "Designed standby pump" }.into(),
                status: if i < count { PumpStatus::Open } else { PumpStatus::Closed }, ..Pump::default()
            });
            pumps.push(id);
        }
        self.m.curves.push(Curve {
            id: curve.clone(), kind: CurveType::Pump, comment: format!("{TAG}: duty point of {first}"), points: Vec::new(),
        });
        let names: Vec<String> = area.nodes.iter().map(|n| g.nodes[*n].clone()).collect();
        let users: Vec<String> = users.iter().map(|n| g.nodes[*n].clone()).collect();
        let mut duty = Duty { curve: curve.clone(), flow, head: lift, inlet: s.inlet.clone(), outlet: s.outlet.clone() };
        let tank = match &boost.tank {
            Some(t) => self.add_tank(t, &names, &mut duty, &reason)?,
            None => None,
        };
        let mut station = Station { duty, users, tank, pumps, running: count };
        self.tune(&boost, &mut station, job)?;
        if !self.choose(&boost, &mut station) {
            *self = before;
            let duty = &station.duty;
            self.give_up(g, &area.core, "No offered pump fits", format!(
                "{need} No offered curve delivers {} at {} with up to {count} pumps in parallel.", u.show_length(duty.head),
                u.show_flow(duty.flow)
            ), "Offer a curve for this duty, or allow more pumps in parallel.");
            return Ok(false);
        }
        for (kind, id) in [
            (ElementKind::Junction, &s.inlet), (ElementKind::Junction, &s.outlet), (ElementKind::Pipe, &s.stub),
        ].into_iter().chain(station.pumps.iter().map(|p| (ElementKind::Pump, p))) {
            self.reasons.insert(net(kind, id), reason.clone());
        }
        self.reasons.insert(Element::Item("Curve", curve), reason);
        self.zones.push(Zone {
            kind: ZoneKind::Boosted { tank: station.tank.clone() }, devices: station.pumps.clone(), closed,
            nodes: names.into_iter().filter(|n| g.node(n).is_some_and(|i| i < nj)).collect(),
            head: station.duty.head / u.len,
        });
        self.stations.push(station);
        Ok(true)
    }

    /// Takes the best offered curve and the pumps it needs. Returns `false` when none is enough.
    fn choose(&mut self, boost: &Boost, s: &mut Station) -> bool {
        let PumpCurve::Offered(curves) = &boost.curve else { return true };
        let u = self.b.u;
        let Some((c, n)) = pick(curves, u.flow.from_lps(s.duty.flow), s.duty.head / u.len, s.running) else { return false };
        let extra: HashSet<String> = s.pumps.drain(n..s.running).collect();
        s.running = n;
        self.m.pumps.retain(|p| !extra.contains(&p.id));
        if let Some(own) = self.m.curves.iter_mut().find(|x| x.id == s.duty.curve) {
            (own.points, own.comment) = (curves[c].points.clone(), format!("{TAG}: copy of {}", curves[c].id));
        }
        true
    }

    /// Raises pumps and tanks whose area lacks pressure with the final pipe sizes. Returns whether
    /// anything was changed.
    pub fn retune(&mut self, g: &Graph, r: &Record) -> bool {
        let Some(boost) = self.o.boost.clone() else { return false };
        let mut changed = false;
        for mut s in std::mem::take(&mut self.stations) {
            let low = s.users.iter().filter_map(|id| g.node(id)).map(|n| r.low[n]).fold(f64::INFINITY, f64::min);
            let missing = (self.b.p_min - low) / self.b.u.sg;
            if missing > 0.0 && missing.is_finite() {
                s.duty.head += missing + SPARE;
                if let Some(t) = s.tank.as_ref().and_then(|t| self.m.tanks.iter_mut().find(|x| x.id == *t)) {
                    t.elevation += (missing + SPARE) / self.b.u.len;
                }
                self.set_curve(&boost, &s.duty);
                changed |= self.choose(&boost, &mut s);
            }
            self.stations.push(s);
        }
        changed
    }

    fn set_curve(&mut self, boost: &Boost, duty: &Duty) {
        let u = self.b.u;
        let step = if u.len == 1.0 { 0.5 } else { 1.0 };
        let q = round_up(u.flow.from_lps(duty.flow / boost.parallel.max(1) as f64));
        let h = ((duty.head / u.len / step).ceil() * step).max(step);
        let points = match &boost.curve {
            PumpCurve::ThreePoint { shut_off, end_flow, end_head } => {
                vec![Point2::new(0.0, h * shut_off), Point2::new(q, h), Point2::new(q * end_flow, h * end_head)]
            }
            _ => vec![Point2::new(q, h)],
        };
        if let Some(c) = self.m.curves.iter_mut().find(|c| c.id == duty.curve) {
            c.points = points;
        }
    }

    /// Adjusts the duty point, and the height of the tank, to the flows and head losses of the
    /// network with the pumps in it.
    fn tune(&mut self, boost: &Boost, station: &mut Station, job: &Job) -> Result<()> {
        let sg = self.b.u.sg;
        let Station { duty, users, tank, .. } = station;
        for _ in 0..8 {
            self.set_curve(boost, duty);
            let (s, r) = self.coarse(job)?;
            let g = s.graph();
            let at = |id: &str| g.node(id).unwrap_or(0);
            let low = users.iter().map(|id| r.low[at(id)]).fold(f64::INFINITY, f64::min);
            let missing = (self.b.p_min - low) / sg + SPARE;
            let (inlet, outlet) = (at(&duty.inlet), at(&duty.outlet));
            let (flow, head) = match tank.as_deref().and_then(|t| Some((at(t), self.m.tanks.iter().position(|x| x.id == t)?))) {
                Some((node, i)) => {
                    if missing > SPARE || missing < -0.5 {
                        self.m.tanks[i].elevation += missing / self.b.u.len;
                    }
                    let t = &self.m.tanks[i];
                    let full = (t.elevation + t.max_level) * self.b.u.len;
                    // The pumps throttle themselves while the tank is full, so the loss on the way to
                    // it is scaled from the hours in which it fills.
                    let pipe = g.neighbors(node).first().map_or(0, |x| x.0);
                    let station = self.m.pipes.len()..self.m.pipes.len() + self.m.pumps.len();
                    let own: Vec<usize> =
                        station.filter(|l| self.m.pumps[l - self.m.pipes.len()].start == duty.inlet).collect();
                    let mut loss = 0.0_f64;
                    for k in 0..r.times.len() {
                        let (h, q) = (r.head.row(k), own.iter().map(|l| r.flow.row(k)[*l]).sum::<f64>());
                        if q > 0.5 * duty.flow && r.flow.row(k)[pipe].abs() > 1e-3 && h[outlet] > h[node] {
                            loss = loss.max((h[outlet] - h[node]) * (duty.flow / q).powf(self.b.flow_exponent()));
                        }
                    }
                    let suction = (0..r.times.len()).map(|k| r.head.row(k)[inlet]).fold(f64::INFINITY, f64::min);
                    // The level after a day is the level to start with.
                    let day = r.times.iter().rposition(|t| *t <= 86_400).unwrap_or(0);
                    let level = (r.head.row(day)[node] / self.b.u.len - t.elevation).clamp(t.min_level, t.max_level);
                    self.m.tanks[i].init_level = (level * 100.0).round() / 100.0;
                    (duty.flow, full + loss - suction)
                }
                None => {
                    let links = self.m.pipes.len()..self.m.pipes.len() + self.m.pumps.len();
                    let own: Vec<usize> =
                        links.filter(|l| self.m.pumps[l - self.m.pipes.len()].start == duty.inlet).collect();
                    let through = |t: usize| own.iter().map(|l| r.flow.get(t, *l).unwrap_or(0.0)).sum::<f64>();
                    ((0..r.times.len()).map(through).fold(0.0, f64::max), duty.head + missing)
                }
            };
            let settled = (flow - duty.flow).abs() <= 0.005 * duty.flow && (head - duty.head).abs() < 0.1
                && (-0.5..=SPARE).contains(&missing);
            (duty.flow, duty.head) = (flow.max(1e-3), head.max(1.0));
            if settled {
                break;
            }
        }
        self.set_curve(boost, duty);
        Ok(())
    }

    /// Tank that balances the demand of an area over the day, so that the pumps can run evenly.
    fn add_tank(&mut self, o: &TankOptions, area: &[String], duty: &mut Duty, reason: &Reason) -> Result<Option<String>> {
        let u = self.b.u;
        if let Some(t) = self.m.tanks.iter().find(|t| area.contains(&t.id)) {
            self.notes.push(format!("No balancing tank was added: tank {} already serves the area.", t.id));
            return Ok(None);
        }
        let inside: HashSet<&str> = area.iter().map(String::as_str).collect();
        let day = Balance::of(&self.m, |id| inside.contains(id), |q| u.flow.to_lps(q));
        if day.volume < 1.0 || self.m.times.duration < 86_400 {
            self.notes.push(if self.m.times.duration < 86_400 {
                "No balancing tank was added: the simulation is shorter than a day.".into()
            } else {
                "No balancing tank was added: the demand of the area does not vary.".into()
            });
            return Ok(None);
        }
        let site = match &o.site {
            Some(id) => self.m.junctions.iter().find(|j| j.id == *id && inside.contains(id.as_str())).ok_or_else(|| {
                DesignError::Input(format!("The tank site \"{id}\" is not a junction of the area that needs pumps."))
            })?,
            None => self.m.junctions.iter().filter(|j| inside.contains(j.id.as_str()))
                .reduce(|a, b| if b.elevation > a.elevation { b } else { a })
                .ok_or_else(|| DesignError::Input("The area that needs pumps has no junction.".into()))?,
        }.clone();
        if !(o.depth > 0.0 && o.depth.is_finite()) {
            return Err(DesignError::Input("Enter a water depth above zero for the balancing tank.".into()));
        }
        // Whole half metres or feet, so that the volume is never below the computed one.
        let step = if u.len == 1.0 { 0.5 } else { FT };
        let volume = day.volume + self.fire_reserve;
        let diameter = ((volume / o.depth * 4.0 / std::f64::consts::PI).sqrt() / step).ceil() * step;
        let surface = std::f64::consts::FRAC_PI_4 * diameter * diameter;
        let reserve = self.fire_reserve / surface;
        let height = self.b.p_min / u.sg;
        let id = self.names.node(&format!("TNK-{}", site.id), "");
        let pipe = self.names.link(&id, "-P");
        self.m.tanks.push(Tank {
            id: id.clone(), x: site.x, y: site.y + 10.0 / u.len, tag: TAG.into(),
            description: format!(
                "Designed balancing tank: {} m³ for the day, {} m³ for fire", fmt_trim(day.volume, 0), fmt_trim(self.fire_reserve, 0)
            ),
            elevation: site.elevation + (height - reserve) / u.len, init_level: (reserve + day.at_start / surface) / u.len,
            min_level: 0.0, max_level: o.depth / u.len, diameter: diameter / u.len, ..Tank::default()
        });
        let largest = self.b.sizes.last().map_or(100.0, |s| s.mm);
        self.m.pipes.push(Pipe {
            id: pipe.clone(), start: site.id.clone(), end: id.clone(), length: (height / u.len * 10.0).round() / 10.0,
            diameter: largest / u.mm, roughness: self.typical_roughness(), tag: TAG.into(),
            description: format!("Connection of tank {id}"), ..Pipe::default()
        });
        self.reasons.insert(net(ElementKind::Tank, &id), Reason {
            text: format!("Balances the demand of the area over the day. {}", reason.text),
        });
        self.reasons.insert(net(ElementKind::Pipe, &pipe), reason.clone());
        duty.flow = day.average;
        Ok(Some(id))
    }

    /// Roughness of the most used kind of pipe, for a pipe that has no counterpart in the network.
    fn typical_roughness(&self) -> f64 {
        let mut lengths: Vec<(f64, f64)> = Vec::new();
        for p in self.m.pipes.iter().filter(|p| p.tag != TAG) {
            match lengths.iter_mut().find(|x| x.0 == p.roughness) {
                Some(x) => x.1 += p.length,
                None => lengths.push((p.roughness, p.length)),
            }
        }
        lengths.into_iter().reduce(|a, b| if b.1 > a.1 { b } else { a }).map_or(100.0, |x| x.0)
    }
}

const FT: f64 = crate::units::FT_TO_M;

/// Pumps that supply one area.
#[derive(Clone)]
struct Station {
    duty: Duty,
    /// Consumers of the area.
    users: Vec<String>,
    tank: Option<String>,
    /// Running pumps first, then the standby pump.
    pumps: Vec<String>,
    running: usize,
}

/// Operating point the pumps of one station are chosen for, in L/s and metres.
#[derive(Clone)]
struct Duty {
    curve: String,
    flow: f64,
    head: f64,
    inlet: String,
    outlet: String,
}

/// Rounds up to three significant digits.
fn round_up(v: f64) -> f64 {
    if !(v > 0.0) {
        return 0.0;
    }
    let k = 10f64.powi(2 - v.log10().floor() as i32);
    (v * k - 1e-9).ceil() / k
}

/// Daily storage of an area by the mass curve: with an even supply, the greatest difference
/// between accumulated supply and accumulated demand.
#[derive(Debug, PartialEq)]
pub(super) struct Balance {
    /// L/s.
    pub average: f64,
    /// m³.
    pub volume: f64,
    /// m³ in store at 0:00.
    pub at_start: f64,
}

impl Balance {
    pub fn of(m: &EpanetModel, inside: impl Fn(&str) -> bool, lps: impl Fn(f64) -> f64) -> Self {
        let demands = Demands::new(m);
        let step = m.times.pattern_step.max(1);
        let longest = m.patterns.iter().map(|p| p.multipliers.len()).max().unwrap_or(1);
        let n = longest.max((86_400 / step).max(1) as usize);
        let own: Vec<_> = m.junctions.iter().filter(|j| inside(&j.id)).collect();
        let q: Vec<f64> = (0..n).map(|i| lps(own.iter().map(|j| demands.at(j, i as i64 * step)).sum())).collect();
        let average = q.iter().sum::<f64>() / n as f64;
        let (mut stored, mut low, mut high) = (0.0_f64, 0.0_f64, 0.0_f64);
        for v in &q {
            stored += (average - v) * step as f64 / 1000.0;
            (low, high) = (low.min(stored), high.max(stored));
        }
        Self { average, volume: high - low, at_start: -low }
    }
}

/// Head of a pump curve at a flow as EPANET evaluates it; `None` outside the curve.
pub(super) fn curve_head(points: &[Point2], q: f64) -> Option<f64> {
    let power = |h0: f64, a: Point2, b: Point2| {
        let (d1, d2) = (h0 - a.y, h0 - b.y);
        if !(d1 > 0.0 && d2 > d1 && b.x > a.x && a.x > 0.0) {
            return None;
        }
        let n = (d2 / d1).ln() / (b.x / a.x).ln();
        Some(h0 - d1 * (q / a.x).powf(n)).filter(|h| *h >= 0.0)
    };
    match points {
        [] => None,
        // One point: 4/3 of its head without flow, none at twice its flow.
        [p] => power(4.0 / 3.0 * p.y, *p, Point2::new(2.0 * p.x, 0.0)),
        [a, b, c] if a.x == 0.0 => power(a.y, *b, *c),
        _ => points.windows(2).find(|w| (w[0].x..=w[1].x).contains(&q))
            .map(|w| w[0].y + (w[1].y - w[0].y) * (q - w[0].x) / (w[1].x - w[0].x).max(1e-12)),
    }
}

/// The offered curve and number of pumps that deliver `q` with at least head `h` and the least
/// excess head; fewer pumps win a tie.
fn pick(curves: &[Curve], q: f64, h: f64, most: usize) -> Option<(usize, usize)> {
    let mut best: Option<(f64, usize, usize)> = None;
    for n in 1..=most {
        for (i, c) in curves.iter().enumerate() {
            let Some(head) = curve_head(&c.points, q / n as f64).filter(|x| *x >= h - 1e-6) else { continue };
            if best.is_none_or(|b| head < b.0 - 1e-6) {
                best = Some((head, i, n));
            }
        }
    }
    best.map(|b| (b.1, b.2))
}

/// Highest head that each node can have without flow, in metres; minus infinity where only pumps
/// supply it. No flow means no head loss, so it is the highest source level that is connected,
/// limited by pressure reducing valves on the way. `to_m` converts valve settings.
pub(super) fn static_heads(
    m: &EpanetModel, g: &Graph, opened: &[bool], len: f64, sg: f64, to_m: impl Fn(f64) -> f64,
) -> Vec<f64> {
    let (nj, np, nu) = (m.junctions.len(), m.pipes.len(), m.pumps.len());
    let directed = one_way(m);
    let mut head = vec![f64::NEG_INFINITY; g.nodes.len()];
    let mut queue = VecDeque::new();
    for (i, r) in m.reservoirs.iter().enumerate() {
        let top = m.pattern(&r.head_pattern).map_or(1.0, |p| p.multipliers.iter().copied().fold(f64::NEG_INFINITY, f64::max));
        head[nj + i] = r.head * top * len;
        queue.push_back(nj + i);
    }
    for (i, t) in m.tanks.iter().enumerate() {
        head[nj + m.reservoirs.len() + i] = (t.elevation + t.max_level) * len;
        queue.push_back(nj + m.reservoirs.len() + i);
    }
    while let Some(n) = queue.pop_front() {
        for &(l, to) in g.neighbors(n) {
            let pump = (np..np + nu).contains(&l);
            if to >= nj || pump || !opened[l] || directed[l] && g.ends[l].is_none_or(|(a, _)| a != n) {
                continue;
            }
            let mut h = head[n];
            if let Some(v) = l.checked_sub(np + nu).and_then(|i| m.valves.get(i))
                && v.kind == ValveType::Prv && v.status == ValveStatus::None
            {
                h = h.min(m.junctions[to].elevation * len + to_m(v.setting) / sg);
            }
            if h > head[to] + 1e-9 {
                head[to] = h;
                queue.push_back(to);
            }
        }
    }
    head
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pump_curves_follow_the_solver() {
        let p = |x, y| Point2::new(x, y);
        assert!((curve_head(&[p(10.0, 30.0)], 0.0).unwrap() - 40.0).abs() < 1e-9);
        assert!((curve_head(&[p(10.0, 30.0)], 10.0).unwrap() - 30.0).abs() < 1e-9);
        assert_eq!(curve_head(&[p(10.0, 30.0)], 21.0), None);
        let line = [p(0.0, 50.0), p(10.0, 40.0), p(20.0, 20.0), p(30.0, 0.0)];
        assert_eq!(curve_head(&line, 15.0), Some(30.0));
        let curves = [("A", 60.0), ("B", 42.0), ("C", 35.0)].map(|(id, h)| Curve {
            id: id.into(), kind: CurveType::Pump, comment: String::new(), points: vec![p(10.0, h)],
        });
        assert_eq!(pick(&curves, 10.0, 40.0, 1), Some((1, 1)));
        assert_eq!(pick(&curves, 20.0, 40.0, 1), None);
        assert_eq!(pick(&curves, 20.0, 40.0, 2), Some((1, 2)));
        assert_eq!((round_up(12.341), round_up(0.012_31), round_up(100.0)), (12.4, 0.0124, 100.0));
    }
}
