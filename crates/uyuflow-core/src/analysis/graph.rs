//! Integer-indexed connectivity of a network, built once per model.
//!
//! Index order is that of `model.nodes()` and `model.links()`, so per-element data gathered from
//! those iterators can be used side by side with the graph.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};

use crate::epanet::model::EpanetModel;
use crate::swmm::model::SwmmModel;

#[derive(Debug, Clone, Default)]
pub struct Graph {
    pub nodes: Vec<String>,
    pub links: Vec<String>,
    /// Start and end node of each link; `None` when either does not exist.
    pub ends: Vec<Option<(usize, usize)>>,
    /// Neighbours of node `i` are `adjacency[offsets[i]..offsets[i + 1]]`.
    offsets: Vec<usize>,
    adjacency: Vec<(usize, usize)>,
    node_index: HashMap<String, usize>,
    link_index: HashMap<String, usize>,
    fold_case: bool,
}

/// A walk through the network: `links[i]` joins `nodes[i]` and `nodes[i + 1]`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Path {
    pub nodes: Vec<usize>,
    pub links: Vec<usize>,
    pub cost: f64,
}

/// Marks unreached nodes in the result of [`Graph::reach`].
pub const UNREACHED: usize = usize::MAX;

impl Graph {
    pub fn epanet(m: &EpanetModel) -> Self {
        Self::new(m.nodes().map(|n| n.id), m.links().map(|l| (l.id, l.start, l.end)), false)
    }

    /// SWMM names are matched without regard to case.
    pub fn swmm(m: &SwmmModel) -> Self {
        Self::new(m.nodes().map(|n| n.id), m.links().map(|l| (l.id, l.from, l.to)), true)
    }

    pub fn new<'a>(
        nodes: impl Iterator<Item = &'a str>, links: impl Iterator<Item = (&'a str, &'a str, &'a str)>, fold_case: bool,
    ) -> Self {
        let mut g = Self { fold_case, ..Self::default() };
        for id in nodes {
            // The first of several equal IDs is the one that references resolve to.
            g.node_index.entry(g.key(id)).or_insert(g.nodes.len());
            g.nodes.push(id.to_owned());
        }
        for (id, a, b) in links {
            g.link_index.entry(g.key(id)).or_insert(g.links.len());
            g.links.push(id.to_owned());
            g.ends.push(g.node(a).zip(g.node(b)));
        }
        g.offsets = vec![0; g.nodes.len() + 1];
        for &(a, b) in g.ends.iter().flatten() {
            g.offsets[a + 1] += 1;
            if a != b {
                g.offsets[b + 1] += 1;
            }
        }
        for i in 0..g.nodes.len() {
            g.offsets[i + 1] += g.offsets[i];
        }
        let mut next = g.offsets.clone();
        g.adjacency = vec![(0, 0); next[g.nodes.len()]];
        for (l, e) in g.ends.iter().enumerate() {
            let Some((a, b)) = *e else { continue };
            g.adjacency[next[a]] = (l, b);
            next[a] += 1;
            if a != b {
                g.adjacency[next[b]] = (l, a);
                next[b] += 1;
            }
        }
        g
    }

    fn key(&self, id: &str) -> String {
        if self.fold_case { id.to_ascii_uppercase() } else { id.to_owned() }
    }

    pub fn node(&self, id: &str) -> Option<usize> {
        if self.fold_case { self.node_index.get(&self.key(id)) } else { self.node_index.get(id) }.copied()
    }

    pub fn link(&self, id: &str) -> Option<usize> {
        if self.fold_case { self.link_index.get(&self.key(id)) } else { self.link_index.get(id) }.copied()
    }

    /// `(link, other node)` for every link at `node`; a link from a node to itself appears once.
    pub fn neighbors(&self, node: usize) -> &[(usize, usize)] {
        &self.adjacency[self.offsets[node]..self.offsets[node + 1]]
    }

    pub fn degree(&self, node: usize) -> usize {
        self.neighbors(node).len()
    }

    /// Breadth-first search from `starts`. `step(link, from, to)` decides whether a link may be
    /// walked in that direction. Returns, per node, the link it was reached through: [`UNREACHED`]
    /// if it was not, and `links.len()` for the starts themselves.
    pub fn reach(
        &self, starts: impl IntoIterator<Item = usize>, mut step: impl FnMut(usize, usize, usize) -> bool,
    ) -> Vec<usize> {
        let mut via = vec![UNREACHED; self.nodes.len()];
        let mut queue: Vec<usize> = Vec::new();
        for s in starts {
            if via[s] == UNREACHED {
                via[s] = self.links.len();
                queue.push(s);
            }
        }
        let mut head = 0;
        while let Some(&n) = queue.get(head) {
            head += 1;
            for &(l, to) in self.neighbors(n) {
                if via[to] == UNREACHED && step(l, n, to) {
                    via[to] = l;
                    queue.push(to);
                }
            }
        }
        via
    }

    /// Component number of every node when only links accepted by `open` connect, and the number
    /// of components. Components are numbered in node order.
    pub fn components(&self, open: impl Fn(usize) -> bool) -> (Vec<usize>, usize) {
        let mut of = vec![UNREACHED; self.nodes.len()];
        let (mut count, mut stack) = (0, Vec::new());
        for i in 0..self.nodes.len() {
            if of[i] != UNREACHED {
                continue;
            }
            of[i] = count;
            stack.push(i);
            while let Some(n) = stack.pop() {
                for &(l, to) in self.neighbors(n) {
                    if of[to] == UNREACHED && open(l) {
                        of[to] = count;
                        stack.push(to);
                    }
                }
            }
            count += 1;
        }
        (of, count)
    }

    /// Cheapest walk between two nodes. `cost(link, from, to)` returns `None` where the link may
    /// not be used in that direction; negative and non-finite costs count as `None`.
    pub fn shortest_path(
        &self, from: usize, to: usize, cost: impl Fn(usize, usize, usize) -> Option<f64>,
    ) -> Option<Path> {
        self.shortest_tree(&[from], Some(to), cost).path(self, to)
    }

    /// Dijkstra from the nearest of `starts` to every node, or only until `until` is settled.
    pub fn shortest_tree(
        &self, starts: &[usize], until: Option<usize>, cost: impl Fn(usize, usize, usize) -> Option<f64>,
    ) -> Tree {
        let mut t = Tree { cost: vec![f64::INFINITY; self.nodes.len()], via: vec![UNREACHED; self.nodes.len()] };
        let mut heap = BinaryHeap::new();
        for &s in starts {
            t.cost[s] = 0.0;
            heap.push(Entry(0.0, s));
        }
        while let Some(Entry(d, n)) = heap.pop() {
            if d > t.cost[n] {
                continue;
            }
            if until == Some(n) {
                break;
            }
            for &(l, to) in self.neighbors(n) {
                let Some(c) = cost(l, n, to).filter(|c| *c >= 0.0 && c.is_finite()) else { continue };
                if d + c < t.cost[to] {
                    t.cost[to] = d + c;
                    t.via[to] = l;
                    heap.push(Entry(d + c, to));
                }
            }
        }
        t
    }
}

/// Result of [`Graph::shortest_tree`]: per node the least cost (infinite when unreachable) and the
/// link it was reached through ([`UNREACHED`] for the starts).
#[derive(Debug, Clone)]
pub struct Tree {
    pub cost: Vec<f64>,
    pub via: Vec<usize>,
}

impl Tree {
    /// The walk from the start that is nearest to `to`.
    pub fn path(&self, g: &Graph, to: usize) -> Option<Path> {
        if !self.cost[to].is_finite() {
            return None;
        }
        let mut path = Path { nodes: vec![to], links: Vec::new(), cost: self.cost[to] };
        let mut n = to;
        while self.via[n] != UNREACHED {
            let l = self.via[n];
            let (a, b) = g.ends[l]?;
            n = if n == b { a } else { b };
            path.links.push(l);
            path.nodes.push(n);
        }
        path.nodes.reverse();
        path.links.reverse();
        Some(path)
    }
}

/// Heap entry ordered so that the smallest cost comes out first.
struct Entry(f64, usize);

impl Ord for Entry {
    fn cmp(&self, o: &Self) -> Ordering {
        o.0.total_cmp(&self.0).then(o.1.cmp(&self.1))
    }
}
impl PartialOrd for Entry {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl PartialEq for Entry {
    fn eq(&self, o: &Self) -> bool {
        self.cmp(o).is_eq()
    }
}
impl Eq for Entry {}

/// Small networks for the tests of this module's users.
#[cfg(test)]
pub(crate) mod fixtures {
    use std::path::PathBuf;

    use crate::epanet::inp;
    use crate::epanet::model::{EpanetModel, HeadlossFormula, Junction, Pipe};
    use crate::geometry::Point2;
    use crate::units::FlowUnit;

    pub fn sample_path(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../../assets/samples/{name}.inp"))
    }

    pub fn sample(name: &str) -> EpanetModel {
        inp::read(&sample_path(name)).unwrap().model
    }

    /// Empty steady-state network in L/s, m and mm.
    pub fn water() -> EpanetModel {
        let mut m = EpanetModel::new_project(FlowUnit::Lps, HeadlossFormula::HazenWilliams);
        m.times.duration = 0;
        m
    }

    pub fn junction(id: &str, x: f64, y: f64, elevation: f64, demand: f64) -> Junction {
        Junction::new(id, Point2::new(x, y), elevation).with_demand(demand)
    }

    pub fn pipe(id: &str, start: &str, end: &str, length: f64, diameter: f64) -> Pipe {
        Pipe {
            id: id.into(), start: start.into(), end: end.into(), length, diameter, roughness: 100.0,
            ..Pipe::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph(nodes: &[&str], links: &[(&str, &str, &str)]) -> Graph {
        Graph::new(nodes.iter().copied(), links.iter().copied(), false)
    }

    #[test]
    fn dangling_self_and_parallel_links() {
        let g = graph(&["A", "B", "Ç"], &[("1", "A", "B"), ("2", "B", "A"), ("3", "B", "B"), ("4", "B", "?")]);
        assert_eq!((g.degree(0), g.degree(1), g.degree(2)), (2, 3, 0));
        assert_eq!(g.ends[3], None);
        assert_eq!(g.neighbors(1), [(0, 0), (1, 0), (2, 1)]);
        assert_eq!(g.components(|_| true), (vec![0, 0, 1], 2));
        assert_eq!(g.node("Ç"), Some(2));
    }

    #[test]
    fn shortest_path_prefers_the_cheaper_detour_and_respects_direction() {
        let g = graph(&["A", "B", "C"], &[("direct", "A", "C"), ("ab", "A", "B"), ("bc", "B", "C")]);
        let w = [10.0, 3.0, 4.0];
        let p = g.shortest_path(0, 2, |l, _, _| Some(w[l])).unwrap();
        assert_eq!((p.nodes, p.links, p.cost), (vec![0, 1, 2], vec![1, 2], 7.0));
        // One-way "bc" from C to B only.
        let p = g.shortest_path(0, 2, |l, from, _| (l != 2 || from == 2).then_some(w[l])).unwrap();
        assert_eq!(p.links, [0]);
        assert_eq!(g.shortest_path(0, 2, |_, _, _| None), None);
        assert_eq!(g.shortest_path(1, 1, |_, _, _| None).unwrap().nodes, [1]);
    }

    #[test]
    fn swmm_names_ignore_case_and_epanet_names_do_not() {
        let m = SwmmModel::sample_gravity_sewer();
        let g = Graph::swmm(&m);
        assert_eq!(g.node("mh-2"), Some(1));
        assert_eq!(g.link("c-3"), Some(2));
        assert_eq!(graph(&["a", "A"], &[]).node("A"), Some(1));
    }
}
