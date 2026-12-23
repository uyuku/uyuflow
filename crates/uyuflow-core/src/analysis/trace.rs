//! Tracing, isolation of a break, shortest routes with longitudinal profiles, critical paths.

use std::collections::{BTreeSet, HashSet};

use super::demand::Demands;
use super::graph::{Graph, Path, UNREACHED};
use crate::epanet::model::{ElementKind, EpanetModel, PipeStatus, PumpStatus, ValveStatus, ValveType, without_remark};
use crate::epanet::results::EpanetResults;
use crate::swmm::model::{SwmmElementKind, SwmmModel};
use crate::swmm::results::{SwmmLinkParameter, SwmmNodeParameter, SwmmResults};

/// Flows below this (L/s) are solver noise and carry no direction.
const NO_FLOW_LPS: f64 = 1e-3;

/// What the direction of tracing is based on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Basis {
    /// Computed flows of one reporting period.
    Results { period: usize },
    /// The order in which links were drawn, which need not be the flow direction.
    Drawn,
}

/// Flow directions and link states of a network at one instant.
#[derive(Debug, Clone)]
pub struct Tracer {
    pub graph: Graph,
    pub basis: Basis,
    /// Flow from start to end node in project units; without results 1 along every open link.
    pub flow: Vec<f64>,
    pub closed: Vec<bool>,
    no_flow: f64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Trace {
    /// Reached nodes including the start, in network order.
    pub nodes: Vec<String>,
    pub links: Vec<String>,
}

fn no_node(id: &str) -> String {
    format!("Node \"{id}\" does not exist in the network.")
}

/// Column of `ids` for each element of `wanted`; an element without results is an error.
pub(crate) fn columns(wanted: &[String], find: impl Fn(&str) -> Option<usize>) -> Result<Vec<usize>, String> {
    let of = |id: &String| {
        find(id).ok_or_else(|| format!("The results do not contain \"{id}\". Run the simulation again."))
    };
    wanted.iter().map(of).collect()
}

fn check_period(period: usize, periods: usize) -> Result<(), String> {
    if period < periods { Ok(()) } else { Err(format!("The results have no reporting period {}.", period + 1)) }
}

impl Tracer {
    /// With results, flows and closed links are those of the given reporting period.
    pub fn epanet(m: &EpanetModel, results: Option<(&EpanetResults, usize)>) -> Result<Self, String> {
        let graph = Graph::epanet(m);
        let (flow, closed, basis) = match results {
            Some((r, period)) => {
                check_period(period, r.periods())?;
                let at = columns(&graph.links, |id| r.link_idx(id))?;
                let (q, s) = (r.flow.row(period), r.status.get(period, 0).map(|_| r.status.row(period)));
                let closed = at.iter().map(|&i| s.is_some_and(|s| s[i] < 0.5)).collect();
                (at.iter().map(|&i| q[i]).collect(), closed, Basis::Results { period })
            }
            None => {
                let closed: Vec<bool> = initially_closed(m);
                (closed.iter().map(|c| if *c { 0.0 } else { 1.0 }).collect(), closed, Basis::Drawn)
            }
        };
        Ok(Self { graph, basis, flow, closed, no_flow: m.hydraulics.flow_units.from_lps(NO_FLOW_LPS) })
    }

    pub fn swmm(m: &SwmmModel, results: Option<(&SwmmResults, usize)>) -> Result<Self, String> {
        let graph = Graph::swmm(m);
        let (flow, basis) = match results {
            Some((r, period)) => {
                check_period(period, r.periods())?;
                let q = r.link_series(SwmmLinkParameter::Flow).row(period);
                let at = columns(&graph.links, |id| r.link_idx(id))?;
                (at.iter().map(|&i| q[i]).collect(), Basis::Results { period })
            }
            None => (vec![1.0; graph.links.len()], Basis::Drawn),
        };
        let closed = vec![false; graph.links.len()];
        let no_flow = m.options.flow_units.flow_unit().from_lps(NO_FLOW_LPS);
        Ok(Self { graph, basis, flow, closed, no_flow })
    }

    /// Nodes at the upstream and downstream end of a link; `None` when it carries no flow.
    pub fn direction(&self, link: usize) -> Option<(usize, usize)> {
        let (a, b) = self.graph.ends[link]?;
        match self.flow[link] {
            q if q > self.no_flow => Some((a, b)),
            q if q < -self.no_flow => Some((b, a)),
            _ => None,
        }
    }

    /// Everything whose water passes `node`.
    pub fn upstream(&self, node: &str) -> Result<Trace, String> {
        self.trace(node, |l, from, _| self.direction(l).is_some_and(|(_, down)| down == from))
    }

    /// Everything that water passing `node` reaches.
    pub fn downstream(&self, node: &str) -> Result<Trace, String> {
        self.trace(node, |l, from, _| self.direction(l).is_some_and(|(up, _)| up == from))
    }

    /// Everything connected to `node` through links that are not closed.
    pub fn connected(&self, node: &str) -> Result<Trace, String> {
        self.trace(node, |l, _, _| !self.closed[l])
    }

    fn trace(&self, node: &str, step: impl Fn(usize, usize, usize) -> bool) -> Result<Trace, String> {
        let g = &self.graph;
        let via = g.reach([g.node(node).ok_or_else(|| no_node(node))?], &step);
        let reached = |n: usize| via[n] != UNREACHED;
        let on_route = |l: usize| {
            g.ends[l].is_some_and(|(a, b)| reached(a) && step(l, a, b) || reached(b) && step(l, b, a))
        };
        Ok(Trace {
            nodes: (0..g.nodes.len()).filter(|&n| reached(n)).map(|n| g.nodes[n].clone()).collect(),
            links: (0..g.links.len()).filter(|&l| on_route(l)).map(|l| g.links[l].clone()).collect(),
        })
    }

    /// Route of the main supply to `node`: from the source that feeds it, always along the link
    /// with the largest inflow. Needs results; `None` when the node receives no water.
    pub fn supply_path(&self, node: &str) -> Result<Option<Path>, String> {
        let Basis::Results { .. } = self.basis else {
            return Err("Run the simulation first: the supply path follows computed flows.".into());
        };
        let g = &self.graph;
        let mut at = g.node(node).ok_or_else(|| no_node(node))?;
        let mut path = Path { nodes: vec![at], ..Path::default() };
        let mut seen = HashSet::from([at]);
        loop {
            let inflow = |&&(l, _): &&(usize, usize)| self.direction(l).is_some_and(|(_, down)| down == at);
            let next = g.neighbors(at).iter().filter(inflow)
                .max_by(|a, b| self.flow[a.0].abs().total_cmp(&self.flow[b.0].abs()));
            // Flow follows falling head, so a repeated node only appears within solver tolerance.
            let Some(&(l, up)) = next.filter(|(_, up)| seen.insert(*up)) else { break };
            path.links.push(l);
            path.nodes.push(up);
            at = up;
        }
        path.nodes.reverse();
        path.links.reverse();
        Ok((!path.links.is_empty()).then_some(path))
    }
}

/// State of each link before any control acts, in link order.
pub(crate) fn initially_closed(m: &EpanetModel) -> Vec<bool> {
    let pump = |s: PumpStatus| matches!(s, PumpStatus::Closed) || matches!(s, PumpStatus::Speed(v) if v <= 0.0);
    m.pipes.iter().map(|p| p.status == PipeStatus::Closed)
        .chain(m.pumps.iter().map(|p| pump(p.status)))
        .chain(m.valves.iter().map(|v| v.status == ValveStatus::Closed))
        .collect()
}

/// IDs of the links whose state a control or rule may change.
pub(crate) fn controlled(m: &EpanetModel) -> HashSet<&str> {
    // LINK id setting ...
    let simple = m.controls.iter().filter_map(|c| without_remark(c).split_whitespace().nth(1));
    let rules = m.rules.iter().flat_map(|r| &r.lines).filter_map(|l| {
        let mut w = l.split(';').next()?.split_whitespace();
        let kind = w.nth(1)?;
        ["LINK", "PIPE", "PUMP", "VALVE"].iter().any(|k| kind.eq_ignore_ascii_case(k)).then(|| w.next())?
    });
    simple.chain(rules).collect()
}

/// Links that let water pass from start to end only: check valves, pumps, PRVs and PSVs.
pub(crate) fn one_way(m: &EpanetModel) -> Vec<bool> {
    m.pipes.iter().map(|p| p.status == PipeStatus::CheckValve)
        .chain(m.pumps.iter().map(|_| true))
        .chain(m.valves.iter().map(|v| matches!(v.kind, ValveType::Prv | ValveType::Psv)))
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BreakAt {
    Node(String),
    Link(String),
}

/// Which links can really be shut. An ordinary pipe cannot unless a gate valve is known on it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IsolationOptions {
    /// Pipes known to have an operable shut-off valve.
    pub valved_pipes: BTreeSet<String>,
    /// Do not rely on control valves (PRV, FCV, ...) to close tightly.
    pub exclude_control_valves: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    CloseValve,
    /// Shut the gate valve on this pipe.
    ClosePipeValve,
    StopPump,
    /// Closed before the break; it must not be opened.
    KeepClosed,
    /// A check valve already keeps water from flowing back to the break.
    None,
}

impl Action {
    pub const fn label(self) -> &'static str {
        match self {
            Self::CloseValve => "Close valve",
            Self::ClosePipeValve => "Close the shut-off valve on pipe",
            Self::StopPump => "Stop pump",
            Self::KeepClosed => "Keep closed",
            Self::None => "No action (check valve)",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AffectedNode {
    pub id: String,
    /// Average demand in project units.
    pub demand: f64,
    /// The node is outside the shut-off area but loses its supply.
    pub cut_off: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Isolation {
    pub actions: Vec<(String, Action)>,
    /// Links and nodes without water between the closed valves, including the break.
    pub links: Vec<String>,
    pub nodes: Vec<String>,
    /// Tanks and reservoirs inside that area: they feed the break until shut at the source itself.
    pub sources: Vec<String>,
    /// Junctions with demand that lose supply.
    pub affected: Vec<AffectedNode>,
    pub affected_demand: f64,
}

/// Finds the smallest area that can be shut off around a break and who loses water.
/// Link states are those of `state`, so pass a tracer for the time of the break.
pub fn isolate(
    m: &EpanetModel, state: &Tracer, at: &BreakAt, options: &IsolationOptions,
) -> Result<Isolation, String> {
    let g = &state.graph;
    let one_way = one_way(m);
    let (pipes, pumps) = (m.pipes.len(), m.pumps.len());
    if g.links.len() != m.link_count() || g.nodes.len() != m.node_count() {
        return Err("The network has changed since it was traced. Trace it again.".into());
    }
    let action = |l: usize| -> Option<Action> {
        if state.closed[l] {
            Some(Action::KeepClosed)
        } else if l < pipes {
            options.valved_pipes.contains(&g.links[l]).then_some(Action::ClosePipeValve)
        } else if l < pipes + pumps {
            Some(Action::StopPump)
        } else {
            (!options.exclude_control_valves).then_some(Action::CloseValve)
        }
    };

    let (starts, broken) = match at {
        BreakAt::Node(id) => (vec![g.node(id).ok_or_else(|| no_node(id))?], None),
        BreakAt::Link(id) => {
            let l = g.link(id).ok_or_else(|| format!("Link \"{id}\" does not exist in the network."))?;
            let (a, b) = g.ends[l].ok_or_else(|| format!("Link \"{id}\" is not connected at both ends."))?;
            // A valve on the broken link itself is of no use: its position on the pipe is unknown.
            (vec![a, b], Some(l))
        }
    };
    // Water reaches the break through a one-way link only from its start node.
    let holds = |l: usize, from: usize| one_way[l] && g.ends[l].is_some_and(|(a, _)| a == from);
    let blocked = |l: usize, from: usize| action(l).is_some() || holds(l, from);
    let inside = g.reach(starts, |l, from, _| Some(l) != broken && !blocked(l, from));
    let is_inside = |n: usize| inside[n] != UNREACHED;

    let mut out = Isolation::default();
    let mut shut = vec![false; g.links.len()];
    for (l, e) in g.ends.iter().enumerate() {
        let Some((a, b)) = *e else { continue };
        match (is_inside(a), is_inside(b)) {
            _ if Some(l) == broken => {}
            (true, true) if state.closed[l] => {
                shut[l] = true;
                continue;
            }
            (true, true) => {}
            (false, false) => continue,
            _ => {
                shut[l] = true;
                out.actions.push((g.links[l].clone(), action(l).unwrap_or(Action::None)));
                continue;
            }
        }
        shut[l] = true;
        out.links.push(g.links[l].clone());
    }

    let junctions = m.junctions.len();
    let sources = || junctions..g.nodes.len();
    let supplied = |l: usize, from: usize| !state.closed[l] && (!one_way[l] || holds(l, from));
    let before = g.reach(sources(), |l, from, _| supplied(l, from));
    let after = g.reach(sources().filter(|&s| !is_inside(s)), |l, from, _| !shut[l] && supplied(l, from));
    let demands = Demands::new(m);
    for n in 0..g.nodes.len() {
        let cut_off = !is_inside(n) && before[n] != UNREACHED && after[n] == UNREACHED;
        if is_inside(n) {
            out.nodes.push(g.nodes[n].clone());
            if n >= junctions {
                out.sources.push(g.nodes[n].clone());
            }
        }
        if n < junctions && (cut_off || is_inside(n)) {
            let demand = demands.average(&m.junctions[n]);
            if demand > 0.0 {
                out.affected_demand += demand;
                out.affected.push(AffectedNode { id: g.nodes[n].clone(), demand, cut_off });
            }
        }
    }
    Ok(out)
}

/// A route through the given stops in order, and the closed links it had to use.
#[derive(Debug, Clone, PartialEq)]
pub struct Route {
    pub path: Path,
    pub closed_links: Vec<String>,
}

/// Shortest route by link length; closed links are used only when there is no other way.
/// `lengths` is in link order, see [`epanet_lengths`] and [`swmm_lengths`].
pub fn route(state: &Tracer, stops: &[&str], lengths: &[f64]) -> Result<Route, String> {
    let g = &state.graph;
    let stops: Vec<usize> = stops.iter().map(|s| g.node(s).ok_or_else(|| no_node(s))).collect::<Result<_, _>>()?;
    let (Some(&first), true) = (stops.first(), stops.len() > 1) else {
        return Err("Choose at least two nodes.".into());
    };
    let mut path = Path { nodes: vec![first], ..Path::default() };
    for w in stops.windows(2) {
        let leg = g.shortest_path(w[0], w[1], |l, _, _| (!state.closed[l]).then_some(lengths[l]))
            .or_else(|| g.shortest_path(w[0], w[1], |l, _, _| Some(lengths[l])))
            .ok_or_else(|| format!("\"{}\" and \"{}\" are not connected.", g.nodes[w[0]], g.nodes[w[1]]))?;
        path.nodes.extend(&leg.nodes[1..]);
        path.links.extend(&leg.links);
        path.cost += leg.cost;
    }
    let closed_links = path.links.iter().filter(|&&l| state.closed[l]).map(|&l| g.links[l].clone()).collect();
    Ok(Route { path, closed_links })
}

/// Pipe lengths in link order; pumps and valves have none.
pub fn epanet_lengths(m: &EpanetModel) -> Vec<f64> {
    let mut v: Vec<f64> = m.pipes.iter().map(|p| p.length.max(0.0)).collect();
    v.resize(m.link_count(), 0.0);
    v
}

/// Conduit lengths in link order; pumps, orifices, weirs and outlets have none.
pub fn swmm_lengths(m: &SwmmModel) -> Vec<f64> {
    let mut v: Vec<f64> = m.conduits.iter().map(|c| c.length.max(0.0)).collect();
    v.resize(m.link_count(), 0.0);
    v
}

/// Distances, elevations and heads are in project length units, everything else in project units.
#[derive(Debug, Clone, PartialEq)]
pub struct HeadStation {
    pub id: String,
    pub kind: ElementKind,
    pub distance: f64,
    /// `None` for reservoirs, whose bottom EPANET does not know.
    pub elevation: Option<f64>,
    pub head: Option<f64>,
    pub pressure: Option<f64>,
    /// Lowest and highest head over all reporting periods.
    pub head_range: Option<(f64, f64)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HeadSegment {
    pub id: String,
    pub kind: ElementKind,
    pub length: f64,
    pub diameter: Option<f64>,
    /// Positive in the direction of the profile.
    pub flow: Option<f64>,
    pub velocity: Option<f64>,
    /// Energy grade line at both ends: head plus v²/2g of this link.
    pub energy: Option<(f64, f64)>,
    pub closed: bool,
}

/// Longitudinal profile: `segments[i]` joins `stations[i]` and `stations[i + 1]`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HeadProfile {
    pub stations: Vec<HeadStation>,
    pub segments: Vec<HeadSegment>,
}

/// Hydraulic and energy grade line along `path`. Head values need a tracer with results.
pub fn head_profile(
    m: &EpanetModel, state: &Tracer, path: &Path, results: Option<&EpanetResults>,
) -> Result<HeadProfile, String> {
    let g = &state.graph;
    let period = match (state.basis, results) {
        (Basis::Results { period }, Some(r)) => Some((r, period)),
        _ => None,
    };
    let kinds: Vec<_> = m.nodes().map(|n| (n.kind, n.elevation)).collect();
    let link_kinds: Vec<_> = m.links().map(|l| l.kind).collect();
    let lengths = epanet_lengths(m);
    let gravity = if m.is_si() { 9.806_65 } else { 32.174 };
    let mut p = HeadProfile::default();
    let mut distance = 0.0;
    for (i, &n) in path.nodes.iter().enumerate() {
        let id = &g.nodes[n];
        let (kind, elevation) = kinds[n];
        let col = period.and_then(|(r, _)| r.node_idx(id));
        p.stations.push(HeadStation {
            id: id.clone(),
            kind,
            distance,
            elevation: (kind != ElementKind::Reservoir).then_some(elevation),
            head: period.zip(col).and_then(|((r, t), c)| r.head.get(t, c)),
            pressure: period.zip(col).and_then(|((r, t), c)| r.pressure.get(t, c))
                .filter(|_| kind != ElementKind::Reservoir),
            head_range: period.zip(col).and_then(|((r, _), c)| crate::series::finite_range(r.head.column(c))),
        });
        let Some(&l) = path.links.get(i) else { break };
        distance += lengths[l];
        let along = g.ends[l].is_some_and(|(a, _)| a == n);
        let velocity = period.and_then(|(r, t)| r.velocity.get(t, r.link_idx(&g.links[l])?));
        p.segments.push(HeadSegment {
            id: g.links[l].clone(),
            kind: link_kinds[l],
            length: lengths[l],
            diameter: match l.checked_sub(m.pipes.len()) {
                None => Some(m.pipes[l].diameter),
                Some(k) => k.checked_sub(m.pumps.len()).map(|v| m.valves[v].diameter),
            },
            flow: period.map(|_| if along { state.flow[l] } else { -state.flow[l] }),
            velocity,
            energy: None,
            closed: state.closed[l],
        });
    }
    for i in 0..p.segments.len() {
        if let (Some(a), Some(b), Some(v)) = (p.stations[i].head, p.stations[i + 1].head, p.segments[i].velocity) {
            let k = v * v / (2.0 * gravity);
            p.segments[i].energy = Some((a + k, b + k));
        }
    }
    Ok(p)
}

#[derive(Debug, Clone, PartialEq)]
pub struct SewerStation {
    pub id: String,
    pub kind: SwmmElementKind,
    pub distance: f64,
    pub invert: f64,
    /// Top of the structure; `None` for outfalls.
    pub rim: Option<f64>,
    pub ground: Option<f64>,
    pub design_ground: Option<f64>,
    /// Water level at the chosen period, and the highest one of the simulation.
    pub head: Option<f64>,
    pub max_head: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SewerSegment {
    pub id: String,
    pub kind: SwmmElementKind,
    pub length: f64,
    /// Invert and crown elevation at the profile's start and end of a conduit.
    pub invert: Option<(f64, f64)>,
    pub crown: Option<(f64, f64)>,
    /// Fall per unit length in the direction of the profile.
    pub slope: Option<f64>,
    /// Positive in the direction of the profile.
    pub flow: Option<f64>,
    pub velocity: Option<f64>,
    /// Flow depth over full depth.
    pub fullness: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SewerProfile {
    pub stations: Vec<SewerStation>,
    pub segments: Vec<SewerSegment>,
}

/// Sewer profile along `path`. Water levels need a tracer with results.
pub fn sewer_profile(m: &SwmmModel, state: &Tracer, path: &Path, results: Option<&SwmmResults>) -> SewerProfile {
    let g = &state.graph;
    let period = match (state.basis, results) {
        (Basis::Results { period }, Some(r)) => Some((r, period)),
        _ => None,
    };
    let nodes: Vec<_> = m.nodes().map(|n| (n.kind, n.invert, n.rim(), n.ground)).collect();
    let kinds: Vec<_> = m.links().map(|l| l.kind).collect();
    let lengths = swmm_lengths(m);
    let mut p = SewerProfile::default();
    let mut distance = 0.0;
    for (i, &n) in path.nodes.iter().enumerate() {
        let id = &g.nodes[n];
        let (kind, invert, rim, ground) = nodes[n];
        let heads = period.and_then(|(r, t)| Some((r.node_series(SwmmNodeParameter::Head), r.node_idx(id)?, t)));
        p.stations.push(SewerStation {
            id: id.clone(),
            kind,
            distance,
            invert,
            rim,
            ground: ground.raw,
            design_ground: ground.design,
            head: heads.and_then(|(h, c, t)| h.get(t, c)),
            max_head: heads.and_then(|(h, c, _)| crate::series::finite_range(h.column(c))).map(|(_, hi)| hi),
        });
        let Some(&l) = path.links.get(i) else { break };
        let Some((from, to)) = g.ends[l] else { break };
        distance += lengths[l];
        let turn = |(a, b): (f64, f64)| if from == n { (a, b) } else { (b, a) };
        let conduit = m.conduits.get(l);
        let invert = conduit.map(|c| {
            turn((m.offset_elevation(nodes[from].1, c.in_offset), m.offset_elevation(nodes[to].1, c.out_offset)))
        });
        let of = |v: SwmmLinkParameter| period.and_then(|(r, t)| r.link_value(&g.links[l], v, t));
        p.segments.push(SewerSegment {
            id: g.links[l].clone(),
            kind: kinds[l],
            length: lengths[l],
            invert,
            crown: invert.zip(conduit).map(|((a, b), c)| (a + c.section.height(), b + c.section.height())),
            slope: invert.filter(|_| lengths[l] > 0.0).map(|(a, b)| (a - b) / lengths[l]),
            flow: of(SwmmLinkParameter::Flow).map(|q| if from == n { q } else { -q }),
            velocity: of(SwmmLinkParameter::Velocity),
            fullness: period.filter(|_| conduit.is_some()).and_then(|(r, t)| r.link_fullness(&g.links[l], t)),
        });
    }
    p
}

/// Supply route to the junction with demand that has the lowest pressure in the traced period.
pub fn critical_supply_path(m: &EpanetModel, state: &Tracer, r: &EpanetResults) -> Result<Option<Path>, String> {
    let Basis::Results { period } = state.basis else {
        return Err("Run the simulation first: the critical path needs pressures.".into());
    };
    let demands = Demands::new(m);
    let pressure = |id: &str| r.pressure.get(period, r.node_idx(id)?);
    let worst = m.junctions.iter()
        .filter(|j| demands.average(j) > 0.0)
        .filter_map(|j| Some((pressure(&j.id)?, &j.id)))
        .min_by(|a, b| a.0.total_cmp(&b.0));
    worst.map_or(Ok(None), |(_, id)| state.supply_path(id))
}

/// Longest sewer run: of the shortest downstream routes from every node to its nearest outfall,
/// the longest one. `None` when no node drains to an outfall.
pub fn longest_sewer_path(m: &SwmmModel, state: &Tracer) -> Option<Path> {
    let g = &state.graph;
    let lengths = swmm_lengths(m);
    let outfalls: Vec<usize> = m.outfalls.iter().filter_map(|o| g.node(&o.id)).collect();
    let tree = g.shortest_tree(&outfalls, None, |l, from, _| {
        state.direction(l).filter(|&(_, down)| down == from).map(|_| lengths[l])
    });
    let reached = (0..g.nodes.len()).filter(|&n| tree.cost[n].is_finite() && tree.via[n] != UNREACHED);
    let far = reached.max_by(|&a, &b| tree.cost[a].total_cmp(&tree.cost[b]))?;
    let mut path = tree.path(g, far)?;
    path.nodes.reverse();
    path.links.reverse();
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::graph::fixtures::{junction, pipe, sample, sample_path, water};
    use crate::epanet::engine::EpanetEngine;
    use crate::epanet::model::{Reservoir, Valve};
    use crate::geometry::Point2;
    use crate::swmm::engine::SwmmEngine;

    /// R -P0- A =V1= B -P1- C =V2= D -P3- F, with the branch B -P2- E.
    fn street() -> EpanetModel {
        let mut m = water();
        m.reservoirs.push(Reservoir::new("R", Point2::new(0.0, 0.0), 60.0));
        for (id, q) in [("A", 1.0), ("B", 2.0), ("C", 4.0), ("D", 8.0), ("E", 16.0), ("F", 32.0)] {
            m.junctions.push(junction(id, 0.0, 0.0, 0.0, q));
        }
        m.pipes = [("P0", "R", "A"), ("P1", "B", "C"), ("P2", "B", "E"), ("P3", "D", "F")]
            .map(|(id, a, b)| pipe(id, a, b, 100.0, 300.0)).into();
        m.valves = [("V1", "A", "B"), ("V2", "C", "D")].map(|(id, a, b)| Valve {
            id: id.into(), start: a.into(), end: b.into(), kind: ValveType::Tcv, diameter: 300.0, ..Valve::default()
        }).into();
        m
    }

    fn drawn(m: &EpanetModel) -> Tracer {
        Tracer::epanet(m, None).unwrap()
    }

    fn sorted(mut v: Vec<String>) -> String {
        v.sort();
        v.join(" ")
    }

    #[test]
    fn a_break_is_isolated_with_real_valves_only() {
        let m = street();
        let i = isolate(&m, &drawn(&m), &BreakAt::Link("P1".into()), &IsolationOptions::default()).unwrap();
        assert_eq!(i.actions, [("V1".into(), Action::CloseValve), ("V2".into(), Action::CloseValve)]);
        assert_eq!((sorted(i.nodes), sorted(i.links)), ("B C E".into(), "P1 P2".into()));
        let cut: Vec<_> = i.affected.iter().filter(|a| a.cut_off).map(|a| a.id.as_str()).collect();
        assert_eq!(cut, ["D", "F"]);
        assert_eq!(i.affected_demand, 2.0 + 4.0 + 16.0 + 8.0 + 32.0);

        // A gate valve on P2 keeps E out of the shut-off area, but E still has no other supply.
        let options = IsolationOptions { valved_pipes: ["P2".to_owned()].into(), ..Default::default() };
        let i = isolate(&m, &drawn(&m), &BreakAt::Node("C".into()), &options).unwrap();
        assert!(i.actions.contains(&("P2".into(), Action::ClosePipeValve)));
        assert_eq!(sorted(i.nodes), "B C");
        assert!(i.affected.iter().any(|a| a.id == "E" && a.cut_off));

        // Without trust in control valves the reservoir itself is in the area.
        let options = IsolationOptions { exclude_control_valves: true, ..Default::default() };
        let i = isolate(&m, &drawn(&m), &BreakAt::Link("P1".into()), &options).unwrap();
        assert_eq!((i.sources, i.actions.len()), (vec!["R".to_owned()], 0));
    }

    #[test]
    fn check_valves_and_second_sources_limit_the_damage() {
        let mut m = street();
        m.pipes[1].status = PipeStatus::CheckValve; // P1: B -> C
        m.reservoirs.push(Reservoir::new("R2", Point2::new(0.0, 0.0), 55.0));
        m.pipes.push(pipe("P4", "R2", "F", 100.0, 300.0));
        let i = isolate(&m, &drawn(&m), &BreakAt::Node("B".into()), &IsolationOptions::default()).unwrap();
        assert_eq!(i.actions, [("P1".into(), Action::None), ("V1".into(), Action::CloseValve)]);
        // C stays supplied from R2 through V2, and the check valve keeps that water from the break.
        assert_eq!(sorted(i.affected.iter().map(|a| a.id.clone()).collect()), "B E");
        assert!(isolate(&m, &drawn(&m), &BreakAt::Link("yok".into()), &IsolationOptions::default()).is_err());
    }

    #[test]
    fn drawn_directions_and_closed_links() {
        let mut m = street();
        let t = drawn(&m);
        assert_eq!(t.basis, Basis::Drawn);
        assert_eq!(sorted(t.downstream("B").unwrap().nodes), "B C D E F");
        assert_eq!(sorted(t.upstream("B").unwrap().nodes), "A B R");
        assert_eq!(sorted(t.upstream("B").unwrap().links), "P0 V1");
        m.valves[1].status = ValveStatus::Closed;
        let t = drawn(&m);
        assert_eq!(sorted(t.connected("F").unwrap().nodes), "D F");
        let r = route(&t, &["A", "F"], &epanet_lengths(&m)).unwrap();
        assert_eq!((r.path.cost, r.closed_links), (200.0, vec!["V2".to_owned()]));
        assert!(t.downstream("yok").unwrap_err().contains("yok"));
        assert!(route(&t, &["A"], &epanet_lengths(&m)).is_err());
    }

    #[test]
    fn net1_supply_path_and_grade_lines_follow_the_results() {
        let m = sample("Net1");
        let r = EpanetEngine::run(&m).unwrap();
        let t = Tracer::epanet(&m, Some((&r, 0))).unwrap();
        // At 0:00 the pump runs and the tank fills, so everything comes from reservoir 9.
        let up = t.upstream("32").unwrap();
        assert!(up.nodes.contains(&"9".to_owned()) && up.links.contains(&"9".to_owned()));
        let path = critical_supply_path(&m, &t, &r).unwrap().unwrap();
        assert_eq!(t.graph.nodes[path.nodes[0]], "9");
        assert_eq!(t.graph.nodes[*path.nodes.last().unwrap()], "32");
        let p = head_profile(&m, &t, &path, Some(&r)).unwrap();
        assert_eq!(p.stations.len(), p.segments.len() + 1);
        for (i, s) in p.segments.iter().enumerate() {
            let (a, b) = (p.stations[i].head.unwrap(), p.stations[i + 1].head.unwrap());
            assert_eq!(s.kind == ElementKind::Pump, b > a, "{}", s.id);
            assert!(s.flow.unwrap() > 0.0);
            let (ea, _) = s.energy.unwrap();
            let v = s.velocity.unwrap();
            assert!((ea - a - v * v / 64.348).abs() < 1e-9);
        }
        // Head of a junction = elevation + pressure (psi / 0.4333 ft of water).
        let s = &p.stations[2];
        assert!((s.head.unwrap() - s.elevation.unwrap() - s.pressure.unwrap() / 0.4333).abs() < 0.01);
        assert_eq!(p.stations.last().unwrap().distance, path.links.iter().map(|&l| epanet_lengths(&m)[l]).sum::<f64>());
        assert!(Tracer::epanet(&m, Some((&r, 9999))).is_err());
        let mut changed = m.clone();
        changed.pipes[0].id = "yeni".into();
        assert!(Tracer::epanet(&changed, Some((&r, 0))).unwrap_err().contains("yeni"));
    }

    #[test]
    fn sewer_profile_has_crown_ground_and_water_levels() {
        let m = crate::swmm::inp::read(&sample_path("uyuflow_SWMM_Showcase")).unwrap().model;
        let r = SwmmEngine::run_job(&m, None, &crate::cancel::Job::default()).unwrap();
        let t = Tracer::swmm(&m, Some((&r, r.periods() / 2))).unwrap();
        let path = longest_sewer_path(&m, &t).unwrap();
        let end = &t.graph.nodes[*path.nodes.last().unwrap()];
        assert!(m.outfall(end).is_some(), "{end}");
        let p = sewer_profile(&m, &t, &path, Some(&r));
        assert!(p.segments.len() >= 3);
        for (i, s) in p.segments.iter().enumerate() {
            let Some(c) = m.conduit(&s.id) else { continue };
            let ((a, b), (ca, _)) = (s.invert.unwrap(), s.crown.unwrap());
            assert_eq!(m.conduit_inverts(c), Some((a, b)), "drawn downstream");
            assert!((ca - a - c.section.height()).abs() < 1e-9);
            assert!((p.stations[i + 1].distance - p.stations[i].distance - c.length).abs() < 1e-9);
            assert!(p.stations[i].head.unwrap() >= p.stations[i].invert - 1e-3);
            assert!(p.stations[i].max_head >= p.stations[i].head);
        }
        // The same route walked backwards mirrors inverts and turns the flow.
        let mut back = path.clone();
        back.nodes.reverse();
        back.links.reverse();
        let b = sewer_profile(&m, &t, &back, Some(&r));
        let (f, l) = (&p.segments[0], b.segments.last().unwrap());
        assert_eq!((f.invert.map(|(a, b)| (b, a)), f.flow.map(|q| -q)), (l.invert, l.flow));
    }
}
