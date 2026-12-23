//! Changes of the network structure: inserted manholes, joined conduits and the final levels.

use std::collections::{HashMap, HashSet};

use super::net::{NONE, Net, is_sewer, move_inverts, tidy};
use crate::analysis::graph::Graph;
use crate::geo::elevation::{ElevationOrigin, ElevationProvenance};
use crate::geometry::{Point2, polyline_length, project_on_segment};
use crate::swmm::model::{Conduit, ConduitLosses, Ground, LinkOffsets, Manhole, SwmmElementKind, SwmmElementRef, SwmmModel};

/// Cuts a polyline at equal distances; every original vertex stays on its part.
fn cut(line: &[Point2], parts: usize) -> Vec<Vec<Point2>> {
    let total = polyline_length(line);
    if !(total > 0.0) {
        let at = line.first().copied().unwrap_or_default();
        return vec![vec![at, line.last().copied().unwrap_or(at)]; parts];
    }
    let mut out = vec![vec![line[0]]];
    let mut walked = 0.0;
    for w in line.windows(2) {
        let len = w[0].distance(w[1]);
        while out.len() < parts {
            let next = total * out.len() as f64 / parts as f64;
            if next > walked + len || len <= 0.0 {
                break;
            }
            let p = w[0].lerp(w[1], (next - walked) / len);
            out.last_mut().into_iter().for_each(|v| v.push(p));
            out.push(vec![p]);
        }
        walked += len;
        out.last_mut().into_iter().filter(|v| v.last() != Some(&w[1])).for_each(|v| v.push(w[1]));
    }
    // Rounding may put the last cut on the end of the line.
    let end = line[line.len() - 1];
    out.resize(parts, vec![end]);
    out.iter_mut().filter(|v| v.len() == 1).for_each(|v| v.push(end));
    out
}

/// Splits conduits (model index, number of parts) by manholes at equal distances. The first part
/// keeps the name. Returns the names of all parts of every conduit.
pub(super) fn split(m: &mut SwmmModel, cuts: &[(usize, usize)]) -> Vec<Vec<String>> {
    let parts: HashMap<usize, usize> = cuts.iter().copied().filter(|c| c.1 > 1).collect();
    let pos: HashMap<String, Point2> = m.nodes().map(|n| (n.id.to_ascii_uppercase(), n.pos)).collect();
    let mut nodes: HashSet<String> = pos.keys().cloned().collect();
    let mut links: HashSet<String> = m.links().map(|l| l.id.to_ascii_uppercase()).collect();
    let mut inverts: HashMap<String, f64> = m.nodes().map(|n| (n.id.to_ascii_uppercase(), n.invert)).collect();
    let (mut count, mut made, si) = (0u64, Vec::new(), m.is_si());
    let old = std::mem::take(&mut m.conduits);
    let mut new = Vec::with_capacity(old.len() + cuts.len());
    for (i, c) in old.into_iter().enumerate() {
        let Some(&n) = parts.get(&i) else {
            new.push(c);
            continue;
        };
        let at = |id: &str| pos.get(&id.to_ascii_uppercase()).copied().unwrap_or_default();
        let line: Vec<Point2> = std::iter::once(at(&c.from)).chain(c.vertices.iter().copied()).chain([at(&c.to)]).collect();
        let level = |id: &str, o: Option<f64>| m.offset_elevation(inverts.get(&id.to_ascii_uppercase()).copied().unwrap_or(0.0), o);
        let (top, bottom) = (level(&c.from, c.in_offset), level(&c.to, c.out_offset));
        // Rounded distances from the start; the last part takes the rest, so that the sum is exact.
        let mark = |j: usize| if j == n { c.length } else { tidy(c.length * j as f64 / n as f64) };
        let mut before = c.from.clone();
        let mut names = Vec::with_capacity(n);
        for (j, line) in cut(&line, n).into_iter().enumerate() {
            let last = j + 1 == n;
            let after = if last {
                c.to.clone()
            } else {
                let id = loop {
                    count += 1;
                    let id = format!("MH-{count}");
                    if nodes.insert(id.clone()) {
                        break id;
                    }
                };
                let p = line.last().copied().unwrap_or_default();
                let invert = tidy(top + (bottom - top) * (j + 1) as f64 / n as f64);
                m.junctions.push(Manhole { id: id.clone(), x: p.x, y: p.y, invert, ..Manhole::default() });
                inverts.insert(id.clone(), invert);
                let source_name = Some("Interpolated between the neighbouring manholes".to_owned());
                let record = ElevationProvenance { source_name, ..ElevationProvenance::new(invert, ElevationOrigin::Derived, si) };
                m.elevation_provenance.insert(id.clone(), record);
                id
            };
            let id = if j == 0 { c.id.clone() } else { free(&mut links, &c.id, j + 1) };
            names.push(id.clone());
            let l = &c.losses;
            new.push(Conduit {
                id,
                from: std::mem::replace(&mut before, after.clone()),
                to: after,
                vertices: line[1..line.len() - 1].to_vec(),
                length: if last { c.length - mark(j) } else { tidy(mark(j + 1) - mark(j)) },
                in_offset: if j == 0 { c.in_offset } else { None },
                out_offset: if last { c.out_offset } else { None },
                losses: ConduitLosses {
                    entry: if j == 0 { l.entry } else { 0.0 },
                    exit: if last { l.exit } else { 0.0 },
                    average: l.average / n as f64,
                    flap_gate: l.flap_gate && last,
                    seepage_rate: l.seepage_rate,
                },
                ..c.clone()
            });
        }
        made.push(names);
    }
    m.conduits = new;
    made
}

fn free(used: &mut HashSet<String>, base: &str, first: usize) -> String {
    let room = |n: usize| {
        let tail = format!("-{n}");
        let mut end = base.len().min(SwmmModel::MAX_ID - tail.len());
        while !base.is_char_boundary(end) {
            end -= 1;
        }
        format!("{}{tail}", &base[..end])
    };
    let mut n = first;
    while !used.insert(room(n).to_ascii_uppercase()) {
        n += 1;
    }
    room(n)
}

/// Steps that earlier versions built as manholes.
pub(super) fn is_drop_manhole(id: &str) -> bool {
    id.get(..3).is_some_and(|s| s.eq_ignore_ascii_case("DM-"))
}

/// Joins the two conduits at every chosen manhole that has nothing else to do. Returns the number
/// of removed manholes.
pub(super) fn join(m: &mut SwmmModel, chosen: impl Fn(&Manhole) -> bool) -> usize {
    let g = Graph::swmm(m);
    let upper = |s: &str| s.to_ascii_uppercase();
    let coupled = m.surface_mesh.couplings.iter().map(|c| &c.node);
    let mut busy: HashSet<String> = m.subcatchments.iter().map(|s| &s.outlet).chain(coupled).map(|s| upper(s)).collect();
    for (name, lines) in &m.extra_sections {
        if ["INFLOWS", "DWF", "RDII", "TREATMENT"].contains(&upper(name).as_str()) {
            busy.extend(lines.iter().filter_map(|l| l.split_whitespace().next()).map(upper));
        } else if name.eq_ignore_ascii_case("CONTROLS") {
            busy.extend(lines.iter().flat_map(|l| l.split_whitespace()).map(upper));
        }
    }
    let mut conduits: Vec<Option<Conduit>> = m.conduits.iter().cloned().map(Some).collect();
    let mut at: HashMap<usize, Vec<usize>> = HashMap::new();
    for (l, e) in g.ends.iter().enumerate() {
        if let Some((a, b)) = *e {
            at.entry(a).or_default().push(l);
            at.entry(b).or_default().push(l);
        }
    }
    let positions: Vec<Point2> = m.nodes().map(|n| n.pos).collect();
    let place = |id: &str| g.node(id).map(|n| positions[n]);
    let mut gone = Vec::new();
    for (n, j) in m.junctions.iter().enumerate() {
        let idle = chosen(j) && j.inflow.is_empty() && !busy.contains(&upper(&j.id));
        let &[a, b] = at.get(&n).map_or(&[][..], Vec::as_slice) else { continue };
        if !idle || a == b || a >= conduits.len() || b >= conduits.len() {
            continue;
        }
        let (Some(first), Some(second)) = (conduits[a].clone(), conduits[b].clone()) else { continue };
        if !is_sewer(&first) || !is_sewer(&second) {
            continue;
        }
        // Order the two along the flow; opposite directions are left to the engineer.
        let ends_here = |c: &Conduit| c.to.eq_ignore_ascii_case(&j.id);
        let (up, down, keep, drop) = match (ends_here(&first), ends_here(&second)) {
            (true, false) => (first, second, a, b),
            (false, true) => (second, first, b, a),
            _ => continue,
        };
        if up.from.eq_ignore_ascii_case(&down.to) {
            continue;
        }
        let Some(far) = g.node(&down.to) else { continue };
        let mut vertices = up.vertices.clone();
        // A manhole on a straight line leaves no bend behind.
        let here = Point2::new(j.x, j.y);
        let before = vertices.last().copied().or_else(|| place(&up.from));
        let after = down.vertices.first().copied().or_else(|| place(&down.to));
        let straight = before.zip(after).is_some_and(|(a, b)| project_on_segment(here, a, b).0.distance(here) < 1e-6 * a.distance(b));
        if !straight {
            vertices.push(here);
        }
        vertices.extend(&down.vertices);
        conduits[keep] = Some(Conduit {
            to: down.to.clone(),
            vertices,
            // Lengths were cut to thousandths; the sum must not collect rounding noise.
            length: ((up.length + down.length) * 1e6).round() / 1e6,
            out_offset: down.out_offset,
            losses: ConduitLosses {
                exit: down.losses.exit,
                average: up.losses.average + down.losses.average,
                flap_gate: up.losses.flap_gate || down.losses.flap_gate,
                ..up.losses
            },
            ..up
        });
        conduits[drop] = None;
        if let Some(l) = at.get_mut(&far).and_then(|v| v.iter_mut().find(|l| **l == drop)) {
            *l = keep;
        }
        at.remove(&n);
        gone.push(j.id.clone());
    }
    let mut targets: Vec<SwmmElementRef> = gone.iter().map(|id| SwmmElementRef::new(SwmmElementKind::Junction, id)).collect();
    for (old, new) in m.conduits.iter_mut().zip(conduits) {
        match new {
            Some(c) => *old = c,
            None => targets.push(SwmmElementRef::new(SwmmElementKind::Conduit, &old.id)),
        }
    }
    if !targets.is_empty() {
        m.delete(&targets);
    }
    gone.len()
}

/// Turns conduits (model index) round with everything that belongs to their ends.
pub(super) fn reverse(m: &mut SwmmModel, conduits: &[usize]) {
    for &i in conduits {
        let c = &mut m.conduits[i];
        std::mem::swap(&mut c.from, &mut c.to);
        std::mem::swap(&mut c.in_offset, &mut c.out_offset);
        std::mem::swap(&mut c.losses.entry, &mut c.losses.exit);
        c.vertices.reverse();
    }
}

impl Net {
    /// Writes diameters, levels and ground to the model this network was made from.
    pub fn write(&self, m: &mut SwmmModel) {
        let k = self.k;
        let mut lowest = vec![f64::INFINITY; self.nodes.len()];
        for p in &self.pipes {
            lowest[p.from] = lowest[p.from].min(p.start / k);
            lowest[p.to] = lowest[p.to].min(p.end / k);
        }
        let mut arrive = vec![f64::INFINITY; self.nodes.len()];
        for p in &self.pipes {
            arrive[p.to] = arrive[p.to].min(p.end / k);
        }
        // Other links keep their levels, so a manhole reaches down to them.
        let old: Vec<f64> = m.nodes().map(|n| n.invert).collect();
        let mut keep = |id: &str, offset: Option<f64>| {
            if let Some(n) = self.graph.node(id) {
                lowest[n] = lowest[n].min(m.offset_elevation(old[n], offset));
            }
        };
        for (l, c) in m.conduits.iter().enumerate() {
            if self.pipe_of[l] == NONE {
                keep(&c.from, c.in_offset);
                keep(&c.to, c.out_offset);
            }
        }
        m.orifices.iter().for_each(|l| keep(&l.from, l.offset));
        m.weirs.iter().for_each(|l| keep(&l.from, l.crest_offset));
        m.outlets.iter().for_each(|l| keep(&l.from, l.offset));

        let mut to: HashMap<usize, f64> = HashMap::new();
        for (n, node) in self.nodes.iter().enumerate().filter(|(_, n)| n.used) {
            let z = if !node.anchor {
                lowest[n]
            } else if node.storage {
                // The start levels of its pumps move down with the bottom.
                old[n] - ((node.floor_now / k - arrive[n]).max(0.0))
            } else {
                old[n].min(arrive[n])
            };
            to.insert(n, if (z - old[n]).abs() < 1e-7 { old[n] } else { tidy(z) });
        }
        move_inverts(m, &self.graph, &to);
        let inverts: Vec<f64> = m.nodes().map(|n| n.invert).collect();
        let depth = m.options.link_offsets == LinkOffsets::Depth;
        for p in &self.pipes {
            let offset = |n: usize, z: f64| m.offset_for_elevation(inverts[n], tidy(z / k)).map(tidy).filter(|o| *o != 0.0 || !depth);
            let (a, b) = (offset(p.from, p.start), offset(p.to, p.end));
            let c = &mut m.conduits[p.link];
            (c.in_offset, c.out_offset) = (a, b);
            if (c.section.geom[0] * k - p.d).abs() > 1e-6 {
                c.section.geom[0] = ((p.d / k) * 1e6).round() / 1e6;
            }
            c.roughness = p.n;
        }
        self.write_ground(m);
    }

    fn write_ground(&self, m: &mut SwmmModel) {
        let k = self.k;
        let ground = |n: usize, g: &mut Ground| {
            let node = &self.nodes[n];
            if node.used {
                let z = node.ground / k;
                g.design = Some(g.raw.filter(|r| (r - z).abs() < 1e-7).unwrap_or_else(|| tidy(z)));
            }
            g.design.unwrap_or_default()
        };
        let mut n = 0;
        macro_rules! manholes { ($list:ident) => { for v in &mut m.$list {
            let z = ground(n, &mut v.ground);
            if self.nodes[n].used && !self.nodes[n].anchor {
                v.max_depth = tidy(z - v.invert);
                v.init_depth = v.init_depth.min(v.max_depth + v.surcharge_depth);
            }
            n += 1;
        } } }
        manholes!(junctions);
        for v in &mut m.outfalls {
            ground(n, &mut v.ground);
            n += 1;
        }
        for v in &mut m.storages {
            ground(n, &mut v.ground);
            n += 1;
        }
        manholes!(dividers);
        for (i, v) in m.junctions.iter().enumerate().filter(|(i, v)| self.nodes[*i].used && v.ground.raw.is_none()) {
            if let Some(p) = m.elevation_provenance.get_mut(&v.id).filter(|p| p.origin == ElevationOrigin::Derived) {
                p.value = tidy(self.nodes[i].ground / k);
            }
        }
    }
}
