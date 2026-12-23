//! Ways through a network, for longitudinal profiles.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};

use uyuflow_core::epanet::model::PipeStatus;

use crate::document::Model;
use crate::element::{Element, Kind};

/// Nodes in order and the links between them.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Path {
    pub nodes: Vec<Element>,
    pub links: Vec<Element>,
}

impl Path {
    pub fn name(&self) -> String {
        let id = |e: Option<&Element>| e.map_or("", |e| e.id.as_str()).to_owned();
        format!("{} – {}", id(self.nodes.first()), id(self.nodes.last()))
    }

    /// The same way in the other direction.
    pub fn reversed(&self) -> Self {
        Self { nodes: self.nodes.iter().rev().cloned().collect(), links: self.links.iter().rev().cloned().collect() }
    }
}

struct Edge {
    element: Element,
    ends: [usize; 2],
    length: f64,
    /// Used only when there is no other way: a closed pipe, or in a sewer anything that is not a conduit.
    detour: bool,
}

/// Connections of a network.
#[derive(Default)]
pub struct Graph {
    nodes: Vec<Element>,
    index: HashMap<Element, usize>,
    edges: Vec<Edge>,
    edge_index: HashMap<Element, usize>,
    /// Links at each node.
    at: Vec<Vec<usize>>,
}

/// Fewest detours first, then the shortest way, then the fewest links.
#[derive(Clone, Copy, PartialEq)]
struct Cost(u32, f64, u32);

impl Eq for Cost {}

impl PartialOrd for Cost {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Cost {
    fn cmp(&self, o: &Self) -> Ordering {
        self.0.cmp(&o.0).then(self.1.total_cmp(&o.1)).then(self.2.cmp(&o.2))
    }
}

impl Graph {
    pub fn of(model: &Model) -> Self {
        let mut g = Self::default();
        match model {
            Model::Epanet(m) => {
                m.nodes().for_each(|n| g.node(Element::new(n.kind.into(), n.id)));
                let pipes: HashMap<&str, _> = m.pipes.iter().map(|p| (p.id.as_str(), p)).collect();
                for l in m.links() {
                    let pipe = pipes.get(l.id).filter(|_| Kind::from(l.kind) == Kind::Pipe);
                    let closed = pipe.is_some_and(|p| p.status == PipeStatus::Closed);
                    g.edge(Element::new(l.kind.into(), l.id), l.start, l.end, pipe.map_or(0.0, |p| p.length), closed);
                }
            }
            Model::Swmm(m) => {
                m.nodes().for_each(|n| g.node(Element::new(n.kind.into(), n.id)));
                let lengths: HashMap<&str, f64> = m.conduits.iter().map(|c| (c.id.as_str(), c.length)).collect();
                for l in m.links() {
                    let conduit = Kind::from(l.kind) == Kind::Conduit;
                    let length = lengths.get(l.id).filter(|_| conduit).copied().unwrap_or(0.0);
                    g.edge(Element::new(l.kind.into(), l.id), l.from, l.to, length, !conduit);
                }
            }
        }
        g.at = vec![Vec::new(); g.nodes.len()];
        for (i, e) in g.edges.iter().enumerate() {
            e.ends.iter().for_each(|n| g.at[*n].push(i));
        }
        g
    }

    fn node(&mut self, e: Element) {
        self.index.insert(e.clone(), self.nodes.len());
        self.nodes.push(e);
    }

    /// Links with an unknown end are left out.
    fn edge(&mut self, element: Element, from: &str, to: &str, length: f64, detour: bool) {
        let find = |id: &str| {
            let kinds = if Kind::EPANET.contains(&element.kind) { Kind::EPANET } else { Kind::SWMM };
            kinds.iter().filter(|k| k.is_node()).find_map(|k| self.index.get(&Element::new(*k, id))).copied()
        };
        let (Some(a), Some(b)) = (find(from), find(to)) else { return };
        self.edge_index.insert(element.clone(), self.edges.len());
        self.edges.push(Edge { element, ends: [a, b], length: length.max(0.0), detour });
    }

    /// Shortest way from `start` to the first node that `goal` accepts; `along` allows links in their direction only.
    fn search(&self, start: usize, along: bool, goal: impl Fn(usize) -> bool) -> Option<Path> {
        let mut best = vec![Cost(u32::MAX, f64::MAX, u32::MAX); self.nodes.len()];
        let mut came: Vec<Option<(usize, usize)>> = vec![None; self.nodes.len()];
        let mut open = BinaryHeap::new();
        best[start] = Cost(0, 0.0, 0);
        open.push(std::cmp::Reverse((best[start], start)));
        while let Some(std::cmp::Reverse((cost, n))) = open.pop() {
            if cost > best[n] {
                continue;
            }
            if goal(n) {
                let (mut path, mut n) = (Path { nodes: vec![self.nodes[n].clone()], links: Vec::new() }, n);
                while let Some((link, from)) = came[n] {
                    path.links.push(self.edges[link].element.clone());
                    path.nodes.push(self.nodes[from].clone());
                    n = from;
                }
                return Some(path.reversed());
            }
            for i in &self.at[n] {
                let e = &self.edges[*i];
                if along && e.ends[0] != n {
                    continue;
                }
                let to = if e.ends[0] == n { e.ends[1] } else { e.ends[0] };
                let next = Cost(cost.0 + u32::from(e.detour), cost.1 + e.length, cost.2 + 1);
                if next < best[to] {
                    best[to] = next;
                    came[to] = Some((*i, n));
                    open.push(std::cmp::Reverse((next, to)));
                }
            }
        }
        None
    }

    pub fn knows(&self, node: &Element) -> bool {
        self.index.contains_key(node)
    }

    pub fn between(&self, a: &Element, b: &Element) -> Option<Path> {
        let (a, b) = (*self.index.get(a)?, *self.index.get(b)?);
        self.search(a, false, |n| n == b)
    }

    /// Way to the nearest outfall in the direction of the links.
    pub fn to_outfall(&self, a: &Element) -> Option<Path> {
        self.search(*self.index.get(a)?, true, |n| self.nodes[n].kind == Kind::Outfall)
    }

    /// Path made of exactly these links, when they form one line without branches. It runs in the direction of most
    /// of them.
    pub fn chain<'a>(&self, links: impl Iterator<Item = &'a Element>) -> Option<Path> {
        let mut left: Vec<usize> = links.map(|l| self.edge_index.get(l).copied()).collect::<Option<_>>()?;
        let mut degree: HashMap<usize, u32> = HashMap::new();
        left.iter().flat_map(|l| self.edges[*l].ends).for_each(|n| *degree.entry(n).or_default() += 1);
        let ends: Vec<usize> = degree.iter().filter(|d| *d.1 == 1).map(|d| *d.0).collect();
        if ends.len() != 2 || degree.values().any(|d| *d > 2) {
            return None;
        }
        let mut n = ends[0].min(ends[1]);
        let mut path = Path { nodes: vec![self.nodes[n].clone()], links: Vec::new() };
        let mut along = 0;
        while !left.is_empty() {
            // A second, separate ring of links ends the search.
            let e = &self.edges[left.swap_remove(left.iter().position(|l| self.edges[*l].ends.contains(&n))?)];
            along += if e.ends[0] == n { 1 } else { -1 };
            n = if e.ends[0] == n { e.ends[1] } else { e.ends[0] };
            path.links.push(e.element.clone());
            path.nodes.push(self.nodes[n].clone());
        }
        Some(if along < 0 { path.reversed() } else { path })
    }

    /// The links still exist and still join the nodes.
    pub fn holds(&self, path: &Path) -> bool {
        path.links.iter().zip(path.nodes.windows(2)).all(|(l, pair)| {
            let ends = self.edge_index.get(l).map(|i| self.edges[*i].ends);
            let nodes = [&pair[0], &pair[1]].map(|n| self.index.get(n).copied());
            ends.is_some_and(|[a, b]| nodes == [Some(a), Some(b)] || nodes == [Some(b), Some(a)])
        })
    }
}

#[cfg(test)]
mod tests {
    use uyuflow_core::swmm::model::SwmmModel;

    use super::*;
    use crate::results::view_tests::{large, simulated};

    fn ids(v: &[Element]) -> Vec<&str> {
        v.iter().map(|e| e.id.as_str()).collect()
    }

    #[test]
    fn the_shortest_way_is_found() {
        let doc = simulated("EPANET showcase");
        let g = Graph::of(doc.model());
        let node = |id: &str| Element::new(Kind::Junction, id);
        let p = g.between(&Element::new(Kind::Reservoir, "R_WTP"), &node("J8")).unwrap();
        assert_eq!((p.nodes.first().unwrap().id.as_str(), p.nodes.last().unwrap().id.as_str()), ("R_WTP", "J8"));
        assert_eq!(p.nodes.len(), p.links.len() + 1);
        assert!(g.holds(&p) && g.holds(&p.reversed()));
        // No single pipe can be swapped for a shorter way around.
        let length = |p: &Path| p.links.iter().filter_map(|l| doc.epanet().unwrap().pipe(&l.id)).map(|p| p.length).sum::<f64>();
        for (link, pair) in p.links.iter().zip(p.nodes.windows(2)) {
            let direct = g.between(&pair[0], &pair[1]).unwrap();
            let single = Path { links: vec![link.clone()], ..Default::default() };
            assert!(direct.links == single.links || length(&direct) >= length(&single));
        }
        assert_eq!(g.between(&node("J1"), &node("nowhere")), None);
        assert_eq!(g.between(&node("J1"), &node("J1")).unwrap().links.len(), 0);
    }

    #[test]
    fn sewers_are_followed_downstream() {
        let doc = simulated("SWMM showcase");
        let g = Graph::of(doc.model());
        // MH4 branches into the basin with its overflow and the main sewer: the sewer is preferred.
        let p = g.to_outfall(&Element::new(Kind::Manhole, "MH1")).unwrap();
        assert_eq!(ids(&p.nodes), ["MH1", "MH2", "MH3", "MH4", "MH5", "MH6", "MH8", "OUT1"]);
        assert!(p.links.iter().all(|l| l.kind == Kind::Conduit));
        let basin = g.to_outfall(&Element::new(Kind::Storage, "ST_BASIN")).unwrap();
        assert_eq!(basin.nodes.last().unwrap().kind, Kind::Outfall);
    }

    #[test]
    fn selected_links_become_a_path() {
        let doc = simulated("SWMM showcase");
        let g = Graph::of(doc.model());
        let links = |ids: &[&str]| ids.iter().map(|i| Element::new(Kind::Conduit, *i)).collect::<Vec<_>>();
        let p = g.chain(links(&["C3", "C1", "C2"]).iter()).unwrap();
        assert_eq!((ids(&p.nodes), ids(&p.links)), (vec!["MH1", "MH2", "MH3", "MH4"], vec!["C1", "C2", "C3"]));
        // Two separate pieces, and a branch, are no line.
        assert_eq!(g.chain(links(&["C1", "C3"]).iter()), None);
        assert_eq!(g.chain(links(&["C3", "C4", "C5"]).iter()), None);
        assert_eq!(g.chain(links(&["gone"]).iter()), None);
    }

    #[test]
    fn a_path_ends_with_its_links() {
        let doc = simulated("SWMM showcase");
        let p = Graph::of(doc.model()).to_outfall(&Element::new(Kind::Manhole, "MH1")).unwrap();
        let mut m = SwmmModel::clone(doc.swmm().unwrap());
        m.conduits.retain(|c| c.id != "C2");
        assert!(!Graph::of(&Model::Swmm(m.into())).holds(&p));
    }

    #[test]
    fn large_networks_are_searched_quickly() {
        let doc = large();
        let clock = std::time::Instant::now();
        let g = Graph::of(doc.model());
        let p = g.between(&Element::new(Kind::Reservoir, "R"), &Element::new(Kind::Junction, "J4999")).unwrap();
        // 1 pipe to the grid, then 49 rows down and 99 columns across.
        assert_eq!(p.links.len(), 149);
        assert!(clock.elapsed().as_millis() < 2000, "{:?}", clock.elapsed());
    }
}
