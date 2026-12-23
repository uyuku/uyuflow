//! Objects that a design adds to a network, and their removal by a later design.
//!
//! A station (valve or pumps) is cut into a pipe: the pipe keeps its ID on the downstream side, and
//! a short pipe that takes its length from it leads to the inlet of the station. All added objects
//! carry [`TAG`], so that contracting them gives the original network back.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

use crate::analysis::graph::Graph;
use crate::epanet::model::{ElementKind, ElementRef, EpanetModel, Junction, Pipe, PipeStatus, Rule};
use crate::geometry::Point2;

/// Tag of every object added by a design. Remove it from an object to keep it in the next design.
pub const TAG: &str = "uyuflow-design";

/// Length of the pipe in front of a station and space for the station itself on the map, in metres.
const INLET: f64 = 2.0;
const GAP: f64 = 1.0;

/// IDs in use. Node and link IDs are separate, so one set serves each kind.
#[derive(Clone)]
pub(super) struct Names {
    nodes: HashSet<String>,
    links: HashSet<String>,
    curves: HashSet<String>,
}

impl Names {
    pub fn new(m: &EpanetModel) -> Self {
        Self {
            nodes: m.nodes().map(|n| n.id.to_owned()).collect(),
            links: m.links().map(|l| l.id.to_owned()).collect(),
            curves: m.curves.iter().map(|c| c.id.clone()).collect(),
        }
    }

    pub fn node(&mut self, base: &str, end: &str) -> String {
        fresh(&mut self.nodes, base, end)
    }

    pub fn link(&mut self, base: &str, end: &str) -> String {
        fresh(&mut self.links, base, end)
    }

    pub fn curve(&mut self, base: &str) -> String {
        fresh(&mut self.curves, base, "")
    }
}

fn fresh(used: &mut HashSet<String>, base: &str, end: &str) -> String {
    let fit = |end: &str| {
        let mut b = base;
        while b.len() + end.len() > EpanetModel::MAX_ID {
            b = &b[..b.char_indices().last().map_or(0, |(i, _)| i)];
        }
        format!("{b}{end}")
    };
    let id = (1..).map(|n| if n == 1 { fit(end) } else { fit(&format!("{end}-{n}")) }).find(|id| !used.contains(id))
        .expect("unbounded candidate list");
    used.insert(id.clone());
    id
}

/// Inlet and outlet node of a new station and the short pipe in front of it.
pub(super) struct Station {
    pub inlet: String,
    pub outlet: String,
    pub stub: String,
}

/// Cuts pipe `p` at `fraction` of its length from the end where the water comes from.
pub(super) fn cut(
    m: &mut EpanetModel, names: &mut Names, p: usize, from_start: bool, fraction: f64, elevation: f64, name: &str,
    what: &str,
) -> Station {
    let k = m.hydraulics.flow_units.meters_per_length();
    let (inlet, outlet, stub) = (names.node(name, "-IN"), names.node(name, "-OUT"), names.link(name, "-P"));
    let line = m.polyline(&m.pipes[p].id);
    let line: Vec<Point2> = if from_start { line } else { line.into_iter().rev().collect() };
    let pipe = &mut m.pipes[p];
    let total = pipe.length;
    let least = (INLET / k).min(0.2 * total);
    let before = ((fraction * total).clamp(least, total - least) * 100.0).round() / 100.0;
    let gap = (GAP / k).min(0.1 * total);
    let (at, vertices) = split(&line, before / total);
    let (out, _) = split(&line, (before + gap) / total);
    let far = if from_start { std::mem::replace(&mut pipe.start, outlet.clone()) } else {
        std::mem::replace(&mut pipe.end, outlet.clone())
    };
    let new = Pipe {
        id: stub.clone(), start: far, end: inlet.clone(), length: before, vertices: vertices.0, tag: TAG.into(),
        description: format!("Inlet of {what}"), minor_loss: 0.0, status: PipeStatus::Open, leakage: None, ..pipe.clone()
    };
    pipe.length = total - before;
    pipe.vertices = vertices.1;
    if !from_start {
        pipe.vertices.reverse();
    }
    m.pipes.push(new);
    for (id, pos, end) in [(&inlet, at, "Inlet"), (&outlet, out, "Outlet")] {
        let mut j = Junction::new(id.clone(), pos, elevation);
        (j.tag, j.description) = (TAG.into(), format!("{end} of {what}"));
        m.junctions.push(j);
    }
    Station { inlet, outlet, stub }
}

/// Point at a fraction of the drawn length and the vertices before and after it.
fn split(line: &[Point2], fraction: f64) -> (Point2, (Vec<Point2>, Vec<Point2>)) {
    let inner = line.get(1..line.len().saturating_sub(1)).unwrap_or(&[]);
    let whole: f64 = line.windows(2).map(|w| w[0].distance(w[1])).sum();
    let (mut left, mut first) = (fraction * whole, 0);
    for w in line.windows(2) {
        let d = w[0].distance(w[1]);
        if left <= d || first == inner.len() {
            let at = if d > 0.0 { w[0].lerp(w[1], (left / d).min(1.0)) } else { w[0] };
            return (at, (inner[..first].to_vec(), inner[first..].to_vec()));
        }
        left -= d;
        first += 1;
    }
    (line.first().copied().unwrap_or_default(), (inner.to_vec(), Vec::new()))
}

/// A network without the objects of earlier designs.
pub(super) struct Stripped {
    pub model: EpanetModel,
    /// Tagged objects that could not be taken out because the network around them was edited.
    pub kept: Vec<ElementRef>,
}

pub(super) fn strip(base: &EpanetModel) -> Stripped {
    let mut m = base.clone();
    let g = Graph::epanet(base);
    let node_tags: Vec<bool> = base.junctions.iter().map(|x| &x.tag).chain(base.reservoirs.iter().map(|x| &x.tag))
        .chain(base.tanks.iter().map(|x| &x.tag)).map(|t| t.trim() == TAG).collect();
    let link_tags: Vec<bool> = base.pipes.iter().map(|x| &x.tag).chain(base.pumps.iter().map(|x| &x.tag))
        .chain(base.valves.iter().map(|x| &x.tag)).map(|t| t.trim() == TAG).collect();
    let kinds: Vec<ElementKind> = base.nodes().map(|n| n.kind).collect();
    if !node_tags.contains(&true) && !link_tags.contains(&true) {
        return Stripped { model: m, kept: Vec::new() };
    }
    // Stations, and the untagged node each one hangs on.
    let (of, count) = g.components(|l| link_tags[l] && g.ends[l].is_some_and(|(a, b)| node_tags[a] && node_tags[b]));
    let mut anchors: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); count];
    let mut sound = vec![true; count];
    for (a, b) in g.ends.iter().zip(&link_tags).filter(|(_, t)| **t).filter_map(|(e, _)| *e) {
        match (node_tags[a], node_tags[b]) {
            (true, false) => _ = anchors[of[a]].insert(b),
            (false, true) => _ = anchors[of[b]].insert(a),
            _ => {}
        }
    }
    for (n, j) in base.junctions.iter().enumerate().filter(|(n, _)| node_tags[*n]) {
        // The engineer gave the node a purpose of its own.
        if j.base_demand() != 0.0 || j.emitter.is_some() {
            sound[of[n]] = false;
        }
    }
    let gone = |n: usize| node_tags[n] && sound[of[n]] && anchors[of[n]].len() == 1;
    let dead_link = |l: usize| link_tags[l] && g.ends[l].is_some_and(|(a, b)| gone(a) || gone(b));
    let mut kept: Vec<ElementRef> = (0..g.nodes.len()).filter(|n| node_tags[*n] && !gone(*n))
        .map(|n| ElementRef::new(kinds[n], g.nodes[n].clone())).collect();
    kept.extend(base.links().zip(0..).filter(|(_, l)| link_tags[*l] && !dead_link(*l))
        .map(|(v, _)| ElementRef::new(v.kind, v.id)));

    // Way from a removed node to the node that takes its place, along the removed links.
    let way = |from: usize| -> (usize, Vec<usize>) {
        let (mut via, mut queue) = (HashMap::from([(from, usize::MAX)]), VecDeque::from([from]));
        while let Some(n) = queue.pop_front() {
            if !gone(n) {
                let (mut at, mut links) = (n, Vec::new());
                while let Some(&l) = via.get(&at).filter(|l| **l != usize::MAX) {
                    links.push(l);
                    let (a, b) = g.ends[l].unwrap_or((at, at));
                    at = if a == at { b } else { a };
                }
                return (n, links);
            }
            for &(l, to) in g.neighbors(n) {
                if dead_link(l) && !via.contains_key(&to) {
                    via.insert(to, l);
                    queue.push_back(to);
                }
            }
        }
        (from, Vec::new())
    };
    for l in (0..base.pipes.len()).filter(|l| !dead_link(*l)) {
        let Some((a, b)) = g.ends[l] else { continue };
        for (n, at_start) in [(a, true), (b, false)] {
            if !gone(n) {
                continue;
            }
            let (root, links) = way(n);
            // Vertices from the root to the station, along pipes drawn away from the root.
            let mut before = Vec::new();
            for s in links.iter().filter_map(|l| base.pipes.get(*l)) {
                before.extend_from_slice(&s.vertices);
                m.pipes[l].length += s.length;
            }
            let p = &mut m.pipes[l];
            if at_start {
                p.start = g.nodes[root].clone();
                p.vertices.splice(0..0, before);
            } else {
                p.end = g.nodes[root].clone();
                p.vertices.extend(before.into_iter().rev());
            }
        }
    }
    let np = base.pipes.len();
    for (l, ends) in m.pumps.iter_mut().map(|x| (&mut x.start, &mut x.end))
        .chain(m.valves.iter_mut().map(|x| (&mut x.start, &mut x.end))).enumerate().map(|(i, e)| (np + i, e))
    {
        let Some((a, b)) = g.ends[l].filter(|_| !dead_link(l)) else { continue };
        for (n, end) in [(a, ends.0), (b, ends.1)] {
            if gone(n) {
                *end = g.nodes[way(n).0].clone();
            }
        }
    }

    let dead: HashSet<&str> = (0..g.links.len()).filter(|l| dead_link(*l)).map(|l| g.links[l].as_str()).collect();
    let lost: HashSet<&str> = (0..g.nodes.len()).filter(|n| gone(*n)).map(|n| g.nodes[n].as_str()).collect();
    let curves: HashSet<&str> =
        base.pumps.iter().filter(|p| dead.contains(p.id.as_str())).map(|p| p.head_curve.as_str()).collect();
    m.pipes.retain(|x| !dead.contains(x.id.as_str()));
    m.pumps.retain(|x| !dead.contains(x.id.as_str()));
    m.valves.retain(|x| !dead.contains(x.id.as_str()));
    m.junctions.retain(|x| !lost.contains(x.id.as_str()));
    m.tanks.retain(|x| !lost.contains(x.id.as_str()));
    m.reservoirs.retain(|x| !lost.contains(x.id.as_str()));
    let used: HashSet<String> = m.pumps.iter().map(|p| p.head_curve.clone()).collect();
    m.curves.retain(|c| !(curves.contains(c.id.as_str()) && c.comment.starts_with(TAG) && !used.contains(&c.id)));
    (m.controls, m.rules) = without_missing(base, &m);
    Stripped { model: m, kept }
}

/// Controls and rules of `base` that name only elements which `m` still has.
pub(super) fn without_missing(base: &EpanetModel, m: &EpanetModel) -> (Vec<String>, Vec<Rule>) {
    let nodes: HashSet<&str> = m.nodes().map(|n| n.id).collect();
    let links: HashSet<&str> = m.links().map(|l| l.id).collect();
    let mut missing: Vec<ElementRef> =
        base.nodes().filter(|n| !nodes.contains(n.id)).map(|n| ElementRef::new(n.kind, n.id)).collect();
    let mut ghost = EpanetModel { controls: base.controls.clone(), rules: base.rules.clone(), ..Default::default() };
    // `delete` finds links through the network, so the missing ones are given to it as bare pipes.
    for l in base.links().filter(|l| !links.contains(l.id)) {
        ghost.pipes.push(Pipe { id: l.id.into(), ..Pipe::default() });
        missing.push(ElementRef::new(ElementKind::Pipe, l.id));
    }
    ghost.delete(&missing);
    (ghost.controls, ghost.rules)
}
