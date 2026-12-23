//! The network as the designer sees it: indices instead of names, metres instead of project units.

use std::collections::{BTreeSet, HashMap, HashSet};

use super::limits::Limits;
use super::{Decisions, DesignError};
use crate::analysis::graph::Graph;
use crate::geometry::Point2;
use crate::swmm::model::{Conduit, LinkOffsets, SwmmElementKind, SwmmModel, XsectShape};

pub(super) const NONE: usize = usize::MAX;

#[derive(Debug, Clone)]
pub(super) struct Node {
    pub pos: Point2,
    /// Level of the node invert, from the model.
    pub invert: f64,
    /// Ground used for the design; NaN where it is not needed.
    pub ground: f64,
    pub outfall: bool,
    pub storage: bool,
    /// The invert belongs to an outfall or to a structure that is not designed here.
    pub anchor: bool,
    /// Lowest level at which sewers may arrive at an anchor, and the same before any decision.
    pub floor: f64,
    pub floor_now: f64,
    /// Lowest end of the links with given levels that discharge here, and the widest round pipe of them.
    pub given: f64,
    pub given_d: f64,
    /// Link with given levels that drains the node.
    pub exit: usize,
    /// A designed sewer is connected.
    pub used: bool,
}

/// A sewer to be designed.
#[derive(Debug, Clone)]
pub(super) struct Pipe {
    /// Index of the conduit in the model and of the link in the graph.
    pub link: usize,
    pub from: usize,
    pub to: usize,
    pub length: f64,
    pub barrels: f64,
    pub d: f64,
    pub n: f64,
    /// Pipe inverts at both ends.
    pub start: f64,
    pub end: f64,
    /// `start` as found in the model.
    pub drawn: f64,
    /// Depth limit in force for this conduit.
    pub limit: f64,
}

#[derive(Debug, Clone)]
pub(super) struct Net {
    pub graph: Graph,
    pub nodes: Vec<Node>,
    pub pipes: Vec<Pipe>,
    /// Index into `pipes` by link, or [`NONE`].
    pub pipe_of: Vec<usize>,
    /// Links with given levels that water passes, weirs excluded.
    pub passes: Vec<bool>,
    /// Metres in a project unit.
    pub k: f64,
}

/// Errors that make every later step meaningless.
fn check(m: &SwmmModel, g: &Graph) -> Result<(), DesignError> {
    let mut bad = Vec::new();
    for (i, n) in m.nodes().enumerate() {
        if g.node(n.id) != Some(i) {
            bad.push(format!("node {} exists twice", n.id));
        }
        if !n.invert.is_finite() || n.max_depth.is_some_and(|d| !d.is_finite()) {
            bad.push(format!("{} has no usable invert or depth", n.id));
        }
    }
    for (i, l) in m.links().enumerate() {
        match g.ends[i] {
            None => bad.push(format!("an end node of {} does not exist", l.id)),
            Some((a, b)) if a == b => bad.push(format!("{} starts and ends at {}", l.id, l.from)),
            _ if g.link(l.id) != Some(i) => bad.push(format!("link {} exists twice", l.id)),
            _ => {}
        }
    }
    bad.extend(m.conduits.iter().filter(|c| !(c.length > 0.0 && c.length.is_finite())).map(|c| format!("{} has no length", c.id)));
    if bad.is_empty() { Ok(()) } else { Err(DesignError::Broken(bad)) }
}

impl Net {
    pub fn new(m: &SwmmModel, keep: &BTreeSet<String>, limit: f64, made: &Decisions) -> Result<Self, DesignError> {
        let graph = Graph::swmm(m);
        check(m, &graph)?;
        let k = m.options.flow_units.meters_per_length();
        let mut nodes: Vec<Node> = m
            .nodes()
            .map(|n| {
                let (outfall, storage) = (n.kind == SwmmElementKind::Outfall, n.kind == SwmmElementKind::Storage);
                Node {
                    pos: n.pos,
                    invert: n.invert * k,
                    ground: f64::NAN,
                    outfall,
                    storage,
                    anchor: outfall || storage,
                    floor: if outfall || storage { n.invert * k } else { f64::INFINITY },
                    floor_now: f64::INFINITY,
                    given: f64::INFINITY,
                    given_d: 0.0,
                    exit: NONE,
                    used: false,
                }
            })
            .collect();

        let mains: HashSet<String> = m.lift_stations.iter().map(|s| s.force_main.to_ascii_uppercase()).collect();
        let keep: HashSet<String> = keep.iter().map(|s| s.to_ascii_uppercase()).collect();
        let first_pump = m.conduits.len();
        let pumps = first_pump..first_pump + m.pumps.len();
        // A rising conduit with nothing but pumps at its start is a pressure pipe.
        let pressure = |l: usize, a: usize, drop: f64| {
            drop < 0.0 && graph.degree(a) > 1 && graph.neighbors(a).iter().all(|(o, _)| *o == l || pumps.contains(o))
        };
        let level = |n: usize, offset: Option<f64>| m.offset_elevation(nodes[n].invert / k, offset) * k;
        let mut pipes = Vec::new();
        let mut pipe_of = vec![NONE; graph.links.len()];
        // (link, from, to, level at the start, level at the end)
        let mut given = Vec::new();
        for (l, c) in m.conduits.iter().enumerate() {
            let Some((a, b)) = graph.ends[l] else { continue };
            let (start, end) = (level(a, c.in_offset), level(b, c.out_offset));
            let id = c.id.to_ascii_uppercase();
            if is_sewer(c) && !keep.contains(&id) && !mains.contains(&id) && !pressure(l, a, start - end) {
                pipe_of[l] = pipes.len();
                pipes.push(Pipe {
                    link: l, from: a, to: b, length: c.length * k, barrels: f64::from(c.section.barrels.max(1)),
                    d: c.section.height() * k, n: c.roughness, start, end, drawn: start,
                    limit: made.depth.get(&c.id).copied().unwrap_or(limit),
                });
            } else {
                let round = if c.section.shape.is_round() { c.section.height() * k } else { 0.0 };
                given.push((l, a, b, start, Some((end, round))));
            }
        }
        // The startup depth of a pump is measured from the invert whatever the offset convention.
        let others = m.pumps.iter().map(|p| (Some(p.startup_depth), true))
            .chain(m.orifices.iter().map(|o| (o.offset, false)))
            .chain(m.weirs.iter().map(|w| (w.crest_offset, false)))
            .chain(m.outlets.iter().map(|o| (o.offset, false)));
        for (i, (offset, above_invert)) in others.enumerate() {
            let l = first_pump + i;
            let Some((a, b)) = graph.ends[l] else { continue };
            let start = if above_invert { nodes[a].invert + offset.unwrap_or(0.0) * k } else { level(a, offset) };
            given.push((l, a, b, start, None));
        }

        let weirs = pumps.end + m.orifices.len()..pumps.end + m.orifices.len() + m.weirs.len();
        let mut passes = vec![false; graph.links.len()];
        for &(l, a, b, start, end) in &given {
            passes[l] = !weirs.contains(&l);
            if passes[l] {
                let n = &mut nodes[a];
                if n.exit == NONE {
                    n.exit = l;
                }
                // Sewers must reach a wet well above its highest start level, any other storage unit
                // at its invert, and a manhole at the lowest outgoing link.
                n.floor = match (n.storage, pumps.contains(&l)) {
                    (true, true) => n.floor.max(start),
                    (true, false) => n.floor,
                    _ if n.floor.is_finite() && pumps.contains(&l) => n.floor.max(start),
                    _ => n.floor.min(start),
                };
                n.anchor = true;
            }
            if let Some((end, round)) = end {
                let n = &mut nodes[b];
                n.given = n.given.min(end);
                n.given_d = n.given_d.max(round);
            }
        }
        for p in &pipes {
            nodes[p.from].used = true;
            nodes[p.to].used = true;
        }
        for n in &mut nodes {
            n.floor_now = n.floor;
        }
        for (id, z) in &made.outlets {
            if let Some(n) = graph.node(id) {
                nodes[n].floor = nodes[n].floor.min(*z);
            }
        }
        Ok(Self { graph, nodes, pipes, pipe_of, passes, k })
    }

    pub fn id(&self, node: usize) -> &str {
        &self.graph.nodes[node]
    }

    pub fn name(&self, pipe: usize) -> &str {
        &self.graph.links[self.pipes[pipe].link]
    }

    pub fn pipe(&self, link: usize) -> Option<usize> {
        self.pipe_of.get(link).copied().filter(|p| *p != NONE)
    }

    /// Levels are kept in thousandths of a project unit.
    pub fn quantum(&self) -> f64 {
        0.001 * self.k
    }

    pub fn round_down(&self, z: f64) -> f64 {
        (z / self.quantum() + 1e-5).floor() * self.quantum()
    }

    /// Level at which a force main discharges into a node: as high as the limits allow, so that the
    /// sewer behind starts shallow. `d` is the diameter where no sewer leads on.
    pub fn discharge_level(&self, lim: &Limits, main: &[usize], n: usize, d: f64) -> f64 {
        let node = &self.nodes[n];
        let onward = self.pipe(main[n]).map_or(d, |p| self.pipes[p].d);
        if node.anchor { node.floor } else { self.round_down(lim.highest(node.ground, onward)) }
    }
}

/// Whether a conduit has the shape this module can size.
pub(super) fn is_sewer(c: &Conduit) -> bool {
    c.section.shape == XsectShape::Circular && c.section.culvert_code.is_none()
}

/// Rounds a project value to thousandths, which removes the noise of unit conversions.
pub(super) fn tidy(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

/// Moves node inverts to new elevations (project units, by node index). Rims and the ends of all
/// links keep theirs.
pub(super) fn move_inverts(m: &mut SwmmModel, g: &Graph, to: &HashMap<usize, f64>) {
    let old: Vec<f64> = m.nodes().map(|n| n.invert).collect();
    let depth_mode = m.options.link_offsets == LinkOffsets::Depth;
    let fix = |node: &str, offset: &mut Option<f64>| {
        let Some((i, new)) = g.node(node).and_then(|i| Some((i, *to.get(&i)?))) else { return };
        if old[i] == new {
            return;
        }
        let level = match *offset {
            Some(o) if depth_mode => old[i] + o,
            Some(o) => o,
            None => old[i],
        };
        // A micrometre is far below any level's meaning and hides rounding noise.
        let o = ((if depth_mode { level - new } else { level }) * 1e6).round() / 1e6;
        *offset = if depth_mode && o == 0.0 { None } else { Some(o) };
    };
    for c in &mut m.conduits {
        fix(&c.from, &mut c.in_offset);
        fix(&c.to, &mut c.out_offset);
    }
    m.orifices.iter_mut().for_each(|l| fix(&l.from, &mut l.offset));
    m.weirs.iter_mut().for_each(|l| fix(&l.from, &mut l.crest_offset));
    m.outlets.iter_mut().for_each(|l| fix(&l.from, &mut l.offset));

    let (nj, no, ns) = (m.junctions.len(), m.outfalls.len(), m.storages.len());
    for (&i, &z) in to.iter().filter(|(i, z)| old[**i] != **z) {
        let (invert, depth) = if i < nj {
            let n = &mut m.junctions[i];
            (&mut n.invert, Some(&mut n.max_depth))
        } else if i < nj + no {
            (&mut m.outfalls[i - nj].invert, None)
        } else if i < nj + no + ns {
            let n = &mut m.storages[i - nj - no];
            (&mut n.invert, Some(&mut n.max_depth))
        } else {
            let n = &mut m.dividers[i - nj - no - ns];
            (&mut n.invert, Some(&mut n.max_depth))
        };
        if let Some(d) = depth {
            *d = tidy(*d + old[i] - z);
        }
        *invert = z;
    }
}
