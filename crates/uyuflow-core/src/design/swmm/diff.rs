//! Differences between the project and the designed model, by element and by system.

use std::collections::{HashMap, HashSet};

use super::check::View;
use super::grade::Why;
use super::manning::fall;
use super::*;
use crate::swmm::model::{Conduit, SwmmElementKind};

fn upper(id: &str) -> String {
    id.to_ascii_uppercase()
}

/// Whether two models are the same sewers within the accuracy of construction.
pub(super) fn equal(a: &SwmmModel, b: &SwmmModel) -> bool {
    let near = |x: f64, y: f64| (x - y).abs() < 0.0035;
    let ground = |x: Option<f64>, y: Option<f64>| match (x, y) {
        (Some(x), Some(y)) => near(x, y),
        (x, y) => x.is_none() && y.is_none(),
    };
    let depth = |x: Option<f64>, y: Option<f64>| near(x.unwrap_or(0.0), y.unwrap_or(0.0));
    let level = |m: &SwmmModel, invert: &HashMap<&str, f64>, node: &str, o: Option<f64>| m.offset_elevation(invert.get(node).copied().unwrap_or(0.0), o);
    let inverts = |m: &SwmmModel| -> HashMap<String, f64> { m.nodes().map(|n| (n.id.to_owned(), n.invert)).collect() };
    let (ia, ib) = (inverts(a), inverts(b));
    let (ia, ib): (HashMap<&str, f64>, HashMap<&str, f64>) =
        (ia.iter().map(|(k, v)| (k.as_str(), *v)).collect(), ib.iter().map(|(k, v)| (k.as_str(), *v)).collect());
    a.options == b.options
        && a.node_count() == b.node_count()
        && a.link_count() == b.link_count()
        && a.nodes().zip(b.nodes()).all(|(x, y)| {
            x.id == y.id && x.kind == y.kind && near(x.invert, y.invert) && depth(x.max_depth, y.max_depth) && ground(x.ground.design, y.ground.design)
        })
        && a.conduits.iter().zip(&b.conduits).all(|(x, y)| {
            (&x.id, &x.from, &x.to, x.length, x.roughness) == (&y.id, &y.from, &y.to, y.length, y.roughness)
                && (x.section.geom[0] - y.section.geom[0]).abs() < 1e-5
                && near(level(a, &ia, &x.from, x.in_offset), level(b, &ib, &y.from, y.in_offset))
                && near(level(a, &ia, &x.to, x.out_offset), level(b, &ib, &y.to, y.out_offset))
        })
}

/// Disjoint sets of elements.
struct Sets(Vec<usize>);

impl Sets {
    fn root(&mut self, mut i: usize) -> usize {
        while self.0[i] != i {
            self.0[i] = self.0[self.0[i]];
            i = self.0[i];
        }
        i
    }

    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.root(a), self.root(b));
        self.0[a.max(b)] = a.min(b);
    }
}

impl View<'_> {
    fn start_reason(&self, i: usize) -> String {
        let (p, lim, show) = (&self.net.pipes[i], self.lim, self.show);
        let node = &self.net.nodes[p.from];
        let id = self.net.id(p.from);
        if (lim.highest(node.ground, p.d) - p.start).abs() < 0.0015 {
            return format!("Cover of {} at {id}", show.length(lim.cover));
        }
        if node.anchor && (p.start - node.invert).abs() < 0.0015 {
            return format!("Invert of {id}");
        }
        let follows = self.into[p.from].iter().any(|j| (self.net.pipes[*j].end - p.start - lim.step(p.d, self.net.pipes[*j].d)).abs() < 0.0015);
        if follows || (node.given - p.start).abs() < 0.0015 {
            return format!("Level with the pipes that arrive at {id}");
        }
        if self.slope(i) > lim.size(p.d).map_or(0.0, |s| s.flattest) * 1.01 {
            return format!("Starts lower to limit slope and velocity to {}", show.slope(self.slope(i)));
        }
        format!("Kept apart from the other pipes at {id}")
    }

    fn end_reason(&self, i: usize) -> String {
        let (p, lim, show) = (&self.net.pipes[i], self.lim, self.show);
        let node = &self.net.nodes[p.to];
        let id = self.net.id(p.to);
        let least = lim.size(p.d).map_or(lim.sizes[0].flattest, |s| s.flattest);
        if node.anchor && (p.end - node.floor).abs() < 0.0015 {
            return format!("Lowest inlet level of {id}");
        }
        if (lim.highest(node.ground, p.d) - p.end).abs() < 0.0015 {
            return format!("Cover of {} at {id}", show.length(lim.cover));
        }
        if (p.start - fall(least, p.length) - p.end).abs() < 0.0025 {
            return format!("Least slope of {} for {}", show.slope(least), show.diameter(1000.0 * p.d));
        }
        format!("Level with the outlet of {id}, or as steep as allowed")
    }

    fn size_reason(&self, i: usize) -> String {
        let (p, show) = (&self.net.pipes[i], self.show);
        let q = show.flow(1000.0 * self.graded_flow(i));
        match self.graded.why[i] {
            Why::Least => format!("Least diameter is enough for {q}"),
            Why::Upstream => format!("Not smaller than the pipe upstream; flow {q}"),
            Why::Flow => format!("Smallest listed size that carries {q} at most {} % full", fmt_trim(100.0 * self.lim.fill, 0)),
            Why::WaterLevel => format!("Keeps the simulated water level at {q} below the limits, {}", show.slope(self.slope(i))),
        }
        .replace("  ", " ") + if p.barrels > 1.0 { ", in all barrels together" } else { "" }
    }

    fn graded_flow(&self, i: usize) -> f64 {
        self.run.flow[self.net.pipes[i].link]
    }

    pub fn changes(&self) -> Vec<Change> {
        let (old, new, state) = (&*self.state.input, self.m, self.state);
        let si = new.is_si();
        let length = if si { "m" } else { "ft" };
        let (small, scale) = if si { ("mm", 1000.0) } else { ("in", 12.0) };
        let mut out = Vec::new();
        let num = |v: f64| fmt_trim(v, 3);
        let mut add = |element: Option<SwmmElementRef>, property, old: String, new: String, unit, reason: String| {
            out.push(Change { element, property, old, new, unit, reason });
        };
        let near = |a: f64, b: f64| (a - b).abs() < 5e-4;

        let a = old.options.routing.display_name();
        let b = new.options.routing.display_name();
        if a != b {
            add(None, Property::Option, a.into(), b.into(), "", "Only dynamic wave routing knows backwater and surcharge".into());
        }

        let before: HashMap<String, _> = old.nodes().map(|n| (upper(n.id), n)).collect();
        let now: HashMap<String, f64> = new.nodes().map(|n| (upper(n.id), n.invert)).collect();
        let then: HashMap<String, f64> = before.iter().map(|(k, n)| (k.clone(), n.invert)).collect();
        let station: HashSet<&str> = new.lift_stations.iter().flat_map(|s| [s.storage_node.as_str(), s.manifold_node.as_str()]).collect();
        for (i, n) in new.nodes().enumerate() {
            let at = || Some(SwmmElementRef::new(n.kind, n.id));
            let Some(o) = before.get(&upper(n.id)) else {
                let reason = if station.contains(n.id) { "Part of the lift station" } else { "Manhole spacing, or a drop on steep ground" };
                add(at(), Property::Added, String::new(), n.kind.as_str().into(), "", reason.into());
                add(at(), Property::Invert, String::new(), num(n.invert), length, "Lowest pipe in the manhole".into());
                add(at(), Property::MaxDepth, String::new(), num(n.max_depth.unwrap_or(0.0)), length, "Design ground to invert".into());
                continue;
            };
            let view = &self.net.nodes[i];
            if o.kind != n.kind {
                add(at(), Property::Kind, o.kind.as_str().into(), n.kind.as_str().into(), "", "Wet well of the lift station".into());
            }
            if !near(o.invert, n.invert) {
                let reason = if state.made.outlets.contains_key(n.id) {
                    "Lowered by decision"
                } else if state.lowered.contains_key(n.id) {
                    "The sewers arrive this low; not confirmed, see the open decisions"
                } else if station.contains(n.id) {
                    "Bottom of the wet well"
                } else {
                    "Lowest pipe in the manhole"
                };
                add(at(), Property::Invert, num(o.invert), num(n.invert), length, reason.into());
            }
            let (d0, d1) = (o.max_depth.unwrap_or(0.0), n.max_depth.unwrap_or(0.0));
            if !near(d0, d1) {
                add(at(), Property::MaxDepth, num(d0), num(d1), length, if view.anchor { "The rim stays where it is" } else { "Design ground to invert" }.into());
            }
            if o.ground.design != n.ground.design && n.ground.design != n.ground.raw && let Some(z) = n.ground.design {
                let reason = if state.made.ground.contains_key(n.id) {
                    "Filled by decision"
                } else if n.ground.raw.is_some() {
                    "Smoothed to fall with the flow"
                } else if new.elevation_provenance.contains_key(n.id) {
                    "Interpolated between the neighbouring manholes"
                } else {
                    "Taken from the rim"
                };
                let was = o.ground.design.or(o.ground.raw).map_or_else(String::new, num);
                add(at(), Property::DesignGround, was, num(z), length, reason.into());
            }
        }
        for (a, b) in old.junctions.iter().zip(&new.junctions).filter(|(a, b)| a.id == b.id && !near(a.init_depth, b.init_depth)) {
            let at = Some(SwmmElementRef::new(SwmmElementKind::Junction, &b.id));
            add(at, Property::InitialDepth, num(a.init_depth), num(b.init_depth), length, "Not above the rim".into());
        }
        for n in old.nodes().filter(|n| !now.contains_key(&upper(n.id))) {
            let reason = "Drop manhole of an earlier version, not needed";
            add(Some(SwmmElementRef::new(n.kind, n.id)), Property::Removed, n.kind.as_str().into(), String::new(), "", reason.into());
        }

        let links: HashMap<String, SwmmElementKind> = old.links().map(|l| (upper(l.id), l.kind)).collect();
        let left: HashSet<String> = new.links().map(|l| upper(l.id)).collect();
        let conduits: HashMap<String, &Conduit> = old.conduits.iter().map(|c| (upper(&c.id), c)).collect();
        let level = |m: &SwmmModel, z: &HashMap<String, f64>, node: &str, o: Option<f64>| m.offset_elevation(z.get(&upper(node)).copied().unwrap_or(0.0), o);
        for (l, c) in new.conduits.iter().enumerate() {
            let at = || Some(SwmmElementRef::new(SwmmElementKind::Conduit, &c.id));
            let pipe = self.net.pipe(l);
            let (z0, z1) = (level(new, &now, &c.from, c.in_offset), level(new, &now, &c.to, c.out_offset));
            let Some(o) = conduits.get(&upper(&c.id)) else {
                let reason = if pipe.is_some() { "Part of a divided conduit" } else { "Force main of the lift station" };
                add(at(), Property::Added, String::new(), format!("{} to {}", c.from, c.to), "", reason.into());
                add(at(), Property::Length, String::new(), num(c.length), length, reason.into());
                add(at(), Property::Diameter, String::new(), num(c.section.height() * scale), small, pipe.map_or_else(|| reason.into(), |i| self.size_reason(i)));
                add(at(), Property::UpstreamLevel, String::new(), num(z0), length, pipe.map_or_else(|| reason.into(), |i| self.start_reason(i)));
                add(at(), Property::DownstreamLevel, String::new(), num(z1), length, pipe.map_or_else(|| reason.into(), |i| self.end_reason(i)));
                continue;
            };
            let Some(i) = pipe else { continue };
            // A divided conduit keeps one of its ends.
            let turned = o.to.eq_ignore_ascii_case(&c.from)
                || o.from.eq_ignore_ascii_case(&c.to)
                || (!near(o.length, c.length) && !o.from.eq_ignore_ascii_case(&c.from));
            if turned {
                let reason = if self.is_main(i) {
                    format!("Drains {} on the shortest falling way with the least excavation", c.from)
                } else {
                    format!("Not needed to drain {}; starts there as a head reach", c.from)
                };
                add(at(), Property::Direction, format!("{} to {}", o.from, o.to), format!("{} to {}", c.from, c.to), "", reason);
            } else if !o.to.eq_ignore_ascii_case(&c.to) {
                add(at(), Property::Direction, format!("{} to {}", o.from, o.to), format!("{} to {}", c.from, c.to), "", "Divided by a new manhole, or joined at a removed one".into());
            }
            if !near(o.length, c.length) {
                add(at(), Property::Length, num(o.length), num(c.length), length, "Divided by a new manhole, or joined at a removed one".into());
            }
            if (o.section.height() - c.section.height()).abs() * scale > 0.05 {
                add(at(), Property::Diameter, num(o.section.height() * scale), num(c.section.height() * scale), small, self.size_reason(i));
            }
            if (o.roughness - c.roughness).abs() > 1e-9 {
                let mm = 1000.0 * self.net.pipes[i].d;
                let label = new.settings.design.sewer_material(mm).map_or_else(String::new, |s| s.label.clone());
                add(at(), Property::Roughness, fmt_trim(o.roughness, 4), fmt_trim(c.roughness, 4), "", format!("Material for {}: {label}", self.show.diameter(mm)));
            }
            let (mut a, mut b) = (level(old, &then, &o.from, o.in_offset), level(old, &then, &o.to, o.out_offset));
            if turned {
                std::mem::swap(&mut a, &mut b);
            }
            if !near(a, z0) {
                add(at(), Property::UpstreamLevel, num(a), num(z0), length, self.start_reason(i));
            }
            if !near(b, z1) {
                add(at(), Property::DownstreamLevel, num(b), num(z1), length, self.end_reason(i));
            }
        }
        for l in new.links().filter(|l| l.kind != SwmmElementKind::Conduit && !links.contains_key(&upper(l.id))) {
            let to = format!("{} to {}", l.from, l.to);
            add(Some(SwmmElementRef::new(l.kind, l.id)), Property::Added, String::new(), to, "", "Part of the lift station".into());
        }
        for l in old.links().filter(|l| !left.contains(&upper(l.id))) {
            let reason = "Replaced by a force main or joined with its neighbour";
            add(Some(SwmmElementRef::new(l.kind, l.id)), Property::Removed, format!("{} to {}", l.from, l.to), String::new(), "", reason.into());
        }
        out
    }

    /// Sewers whose levels depend on each other. Structures whose levels are given separate them,
    /// unless the design changed the structure itself. Also returns the system of every pipe.
    pub fn systems(&self, changes: &[Change], unresolved: &[Unresolved]) -> (Vec<System>, Vec<usize>) {
        let (old, new) = (&*self.state.input, self.m);
        // Nodes and links of both models under one numbering.
        let mut number: HashMap<(bool, String), usize> = HashMap::new();
        let mut names: Vec<(bool, String)> = Vec::new();
        let ids = new.nodes().map(|n| (true, n.id)).chain(new.links().map(|l| (false, l.id)));
        for (node, id) in ids.chain(old.nodes().map(|n| (true, n.id))).chain(old.links().map(|l| (false, l.id))) {
            number.entry((node, upper(id))).or_insert_with(|| {
                names.push((node, id.to_owned()));
                names.len() - 1
            });
        }
        let mut sets = Sets((0..names.len()).collect());
        let mut moved = HashSet::new();
        for c in changes.iter().filter(|c| matches!(c.property, Property::Invert | Property::Kind | Property::Added)) {
            moved.extend(c.element.iter().filter(|e| e.kind.is_node()).map(|e| upper(&e.id)));
        }
        let cut: HashSet<String> = new.nodes().zip(&self.net.nodes)
            .filter(|(v, n)| n.anchor && !n.outfall && !moved.contains(&upper(v.id)))
            .map(|(v, _)| upper(v.id)).collect();
        let was: HashSet<String> = old.links().map(|l| upper(l.id)).collect();
        let is: HashSet<String> = new.links().map(|l| upper(l.id)).collect();
        let mut touched = vec![false; names.len()];
        let designed = |l: usize| self.net.pipe(l).is_some();
        let links = new.links().enumerate().map(|(l, v)| (v.id, v.from, v.to, designed(l), !was.contains(&upper(v.id)) && !designed(l)));
        let gone = old.links().filter(|l| !is.contains(&upper(l.id))).map(|v| (v.id, v.from, v.to, true, false));
        for (id, from, to, sewer, station) in links.chain(gone).collect::<Vec<_>>() {
            if !sewer && !station {
                continue;
            }
            let Some(&l) = number.get(&(false, upper(id))) else { continue };
            touched[l] = true;
            for end in [from, to] {
                let Some(&n) = number.get(&(true, upper(end))) else { continue };
                touched[n] = true;
                if station || !cut.contains(&upper(end)) {
                    sets.join(l, n);
                }
            }
        }
        // A structure between systems belongs to the first one.
        for p in &self.net.pipes {
            for n in [p.from, p.to] {
                let id = upper(self.net.id(n));
                let (Some(&n), Some(&l)) = (number.get(&(true, id.clone())), number.get(&(false, upper(&self.net.graph.links[p.link])))) else { continue };
                if cut.contains(&id) && sets.root(n) == n && names[n].0 {
                    let l = sets.root(l);
                    // Nothing else hangs on it, so this joins no systems.
                    sets.0[n] = l;
                }
            }
        }
        let mut system_of: HashMap<usize, usize> = HashMap::new();
        let mut systems: Vec<System> = Vec::new();
        for i in (0..names.len()).filter(|i| touched[*i]).collect::<Vec<_>>() {
            let s = *system_of.entry(sets.root(i)).or_insert_with(|| {
                systems.push(System::default());
                systems.len() - 1
            });
            let (node, id) = &names[i];
            if *node { systems[s].nodes.push(id.clone()) } else { systems[s].conduits.push(id.clone()) }
        }
        let mut find = |node: bool, id: &str| -> Option<usize> {
            let i = *number.get(&(node, upper(id)))?;
            system_of.get(&sets.root(i)).copied()
        };
        let mut owner = vec![0; self.net.pipes.len()];
        for (i, p) in self.net.pipes.iter().enumerate() {
            owner[i] = find(false, &self.net.graph.links[p.link]).unwrap_or(0);
            let end = &self.net.nodes[p.to];
            if let Some(s) = systems.get_mut(owner[i]).filter(|s| end.outfall || end.anchor && s.outlet.is_empty()) {
                s.outlet = self.net.id(p.to).to_owned();
            }
        }
        for (i, c) in changes.iter().enumerate() {
            if let Some(s) = c.element.as_ref().and_then(|e| find(e.kind.is_node(), &e.id)) {
                systems[s].changes.push(i);
            }
        }
        for (i, u) in unresolved.iter().enumerate() {
            if let Some(s) = find(false, &u.conduit) {
                systems[s].unresolved.push(i);
            }
        }
        (systems, owner)
    }
}

/// The plan's version of the accepted elements and the project's version of all others.
fn merge<T: Clone>(old: &[T], new: &[T], id: impl Fn(&T) -> &str, accepted: &HashSet<String>) -> Vec<T> {
    let ours: HashMap<String, &T> = new.iter().map(|x| (upper(id(x)), x)).collect();
    let known: HashSet<String> = old.iter().map(|x| upper(id(x))).collect();
    let kept = old.iter().filter_map(|x| {
        let name = upper(id(x));
        if accepted.contains(&name) { ours.get(&name).map(|x| (*x).clone()) } else { Some(x.clone()) }
    });
    let added = new.iter().filter(|x| {
        let name = upper(id(x));
        accepted.contains(&name) && !known.contains(&name)
    });
    kept.chain(added.cloned()).collect()
}

impl Plan {
    /// The project with the design of the chosen systems (indices into [`Self::systems`]). Changed
    /// project options are taken over with the first system.
    pub fn accept(&self, systems: &[usize]) -> SwmmModel {
        let (old, new) = (&*self.state.input, &self.model);
        let chosen: BTreeSet<usize> = systems.iter().copied().filter(|s| *s < self.systems.len()).collect();
        if chosen.is_empty() {
            return old.clone();
        }
        if chosen.len() == self.systems.len() {
            return new.clone();
        }
        let of = |list: fn(&System) -> &Vec<String>| -> HashSet<String> {
            chosen.iter().flat_map(|s| list(&self.systems[*s])).map(|id| upper(id)).collect()
        };
        let (nodes, links) = (of(|s| &s.nodes), of(|s| &s.conduits));
        let mut m = old.clone();
        m.options = new.options.clone();
        macro_rules! take { ($set:ident: $($list:ident),+) => { $(m.$list = merge(&old.$list, &new.$list, |x| &x.id, &$set);)+ } }
        take!(nodes: junctions, outfalls, storages, dividers);
        take!(links: conduits, pumps, orifices, weirs, outlets);
        m.lift_stations = merge(&old.lift_stations, &new.lift_stations, |s| &s.storage_node, &nodes);
        if new.lift_stations.iter().any(|s| nodes.contains(&upper(&s.storage_node))) {
            m.curves = new.curves.clone();
        }
        let left: HashSet<String> = new.nodes().map(|n| upper(n.id)).collect();
        let gone: Vec<SwmmElementRef> = old.nodes()
            .filter(|n| nodes.contains(&upper(n.id)) && !left.contains(&upper(n.id)))
            .map(|n| SwmmElementRef::new(n.kind, n.id)).collect();
        if !gone.is_empty() {
            m.delete(&gone);
        }
        for (id, p) in new.elevation_provenance.iter().filter(|(id, _)| nodes.contains(&upper(id))) {
            m.elevation_provenance.insert(id.clone(), p.clone());
        }
        // The rest of a stale project stays stale.
        if old.elevation_metadata.derived_data_status != crate::geo::elevation::DerivedDataStatus::Stale {
            m.elevation_metadata = new.elevation_metadata.clone();
        }
        m
    }
}

