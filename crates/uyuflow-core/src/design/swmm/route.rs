//! Flow directions: which conduit drains each node, and where the other conduits begin.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BinaryHeap};

use super::DesignError;
use super::limits::Limits;
use super::manning::fall;
use super::net::{NONE, Net};
use crate::analysis::graph::UNREACHED;
use crate::cancel::Job;

/// A drainage forest over the network.
#[derive(Debug, Clone)]
pub(super) struct Layout {
    /// Link each node drains through; [`NONE`] at the outlets of the network.
    pub main: Vec<usize>,
    /// All nodes, upstream ones first.
    pub order: Vec<usize>,
    /// Conduits (model index) that must be turned round.
    pub reversed: Vec<usize>,
    /// Sewers (pipe index) that no node needs as its outlet. They start as head reaches.
    pub heads: Vec<usize>,
}

/// Heap entry that brings the highest ground first.
struct High(f64, usize);

impl Ord for High {
    fn cmp(&self, o: &Self) -> Ordering {
        self.0.total_cmp(&o.0).then(o.1.cmp(&self.1))
    }
}
impl PartialOrd for High {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl PartialEq for High {
    fn eq(&self, o: &Self) -> bool {
        self.cmp(o).is_eq()
    }
}
impl Eq for High {}

impl Net {
    pub fn other_end(&self, link: usize, node: usize) -> usize {
        self.graph.ends[link].map_or(NONE, |(a, b)| if a == node { b } else { a })
    }

    fn names(&self, nodes: impl Iterator<Item = usize>) -> Vec<String> {
        nodes.map(|n| self.id(n).to_owned()).collect()
    }

    /// Topological order of the given edges, upstream first and high ground before low ground.
    /// Shorter than the node list when the edges contain a circle.
    fn sort(&self, edges: &[(usize, usize)]) -> Vec<usize> {
        let count = self.nodes.len();
        let mut open = vec![0usize; count];
        let mut down = vec![Vec::new(); count];
        for &(a, b) in edges {
            down[a].push(b);
            open[b] += 1;
        }
        let key = |n: usize| High(if self.nodes[n].ground.is_nan() { f64::MIN } else { self.nodes[n].ground }, n);
        let mut heap: BinaryHeap<High> = (0..count).filter(|n| open[*n] == 0).map(key).collect();
        let mut order = Vec::with_capacity(count);
        while let Some(High(_, n)) = heap.pop() {
            order.push(n);
            for &d in &down[n] {
                open[d] -= 1;
                if open[d] == 0 {
                    heap.push(key(d));
                }
            }
        }
        order
    }

    /// Nodes that take up water for good: outfalls and basins that only lose water into the ground.
    fn outlets(&self, basins: &[usize]) -> Vec<usize> {
        (0..self.nodes.len()).filter(|n| self.nodes[*n].outfall).chain(basins.iter().copied()).collect()
    }

    /// Directions as drawn. `mains` names the outlet of a node where it is already known.
    pub fn drawn(&self, mains: &BTreeMap<String, String>, basins: &[usize]) -> Result<Layout, DesignError> {
        let count = self.nodes.len();
        let mut out = vec![Vec::new(); count];
        for (i, p) in self.pipes.iter().enumerate() {
            out[p.from].push(i);
        }
        let outlets = self.outlets(basins);
        let mut main = vec![NONE; count];
        for n in 0..count {
            let known = mains.get(self.id(n)).and_then(|id| self.pipe(self.graph.link(id)?)).filter(|p| self.pipes[*p].from == n);
            // Where a node has several outlets, the lowest one always carries water.
            let lowest = || {
                out[n].iter().copied().min_by(|a, b| {
                    let (a, b) = (&self.pipes[*a], &self.pipes[*b]);
                    a.start.total_cmp(&b.start).then(b.d.total_cmp(&a.d)).then(a.link.cmp(&b.link))
                })
            };
            main[n] = match self.nodes[n].exit {
                NONE if self.nodes[n].outfall => NONE,
                NONE => known.or_else(lowest).map_or(NONE, |p| self.pipes[p].link),
                exit => exit,
            };
            // A weir drains a node that has no other outlet.
            if main[n] == NONE && !self.nodes[n].outfall {
                let weir = self.graph.neighbors(n).iter().find(|(l, _)| self.pipe(*l).is_none() && self.graph.ends[*l].is_some_and(|e| e.0 == n));
                main[n] = weir.map_or(NONE, |(l, _)| *l);
            }
        }
        let sewers: Vec<(usize, usize)> = self.pipes.iter().map(|p| (p.from, p.to)).collect();
        let given = (0..count).filter(|n| main[*n] != NONE && self.pipe(main[*n]).is_none()).map(|n| (n, self.other_end(main[n], n)));
        let mut order = self.sort(&sewers.iter().copied().chain(given).collect::<Vec<_>>());
        if order.len() < count {
            // Pumps may return water; only sewers have to run downhill.
            order = self.sort(&sewers);
        }
        if order.len() < count {
            let mut seen = vec![false; count];
            order.iter().for_each(|n| seen[*n] = true);
            return Err(DesignError::Circular(self.names((0..count).filter(|n| !seen[*n]))));
        }
        let drained = self.graph.reach(outlets, |l, down, up| main[up] == l && self.other_end(l, up) == down);
        let lost = self.names((0..count).filter(|n| drained[*n] == UNREACHED && self.nodes[*n].used));
        if !lost.is_empty() {
            return Err(DesignError::NoRoute(lost));
        }
        let heads = (0..self.pipes.len()).filter(|i| main[self.pipes[*i].from] != self.pipes[*i].link).collect();
        Ok(Layout { main, order, reversed: Vec::new(), heads })
    }

    /// Directions from the ground. A shortest-path tree that avoids climbing is improved by moving
    /// single streets to another outlet as long as that saves excavation.
    pub fn terrain(&self, lim: &Limits, basins: &[usize], job: &Job) -> Result<Layout, DesignError> {
        let size = &lim.sizes[0];
        let outlets = self.outlets(basins);
        let tree = self.graph.shortest_tree(&outlets, None, |l, down, up| {
            let node = &self.nodes[up];
            if node.outfall {
                return None;
            }
            match self.pipe(l) {
                Some(_) if node.exit != NONE => None,
                Some(p) => {
                    // Missing fall digs the rest of the way deeper: a metre is worth a long detour.
                    let len = self.pipes[p].length;
                    let short = fall(size.flattest, len) - (node.ground - self.nodes[down].ground);
                    Some(len + 200.0 * short.max(0.0))
                }
                None if self.graph.ends[l].is_none_or(|e| e.0 != up) => None,
                // A weir is an overflow and drains a node only if nothing else does.
                None => Some(if self.passes[l] { 1e-3 } else { 1e6 }),
            }
        });
        let lost = self.names((0..self.nodes.len()).filter(|n| !tree.cost[*n].is_finite() && self.nodes[*n].used));
        if !lost.is_empty() {
            return Err(DesignError::NoRoute(lost));
        }
        let mut search = Search::new(self, lim, tree.via.iter().map(|l| if *l == UNREACHED { NONE } else { *l }).collect());
        search.improve(job)?;
        Ok(self.orient(search.main, None))
    }

    /// Directs every sewer along the forest `main`; the others run from high to low rank, which
    /// follows the ground and cannot close a circle. `also` is one more direction to respect.
    pub fn orient(&self, main: Vec<usize>, also: Option<(usize, usize)>) -> Layout {
        let count = self.nodes.len();
        let edges = |given: bool| -> Vec<(usize, usize)> {
            let of = |n: &usize| main[*n] != NONE && (given || self.pipe(main[*n]).is_some());
            (0..count).filter(of).map(|n| (n, self.other_end(main[n], n))).chain(also).collect()
        };
        let mut order = self.sort(&edges(true));
        if order.len() < count {
            order = self.sort(&edges(false));
        }
        let mut rank = vec![0; count];
        order.iter().enumerate().for_each(|(i, n)| rank[*n] = i);
        let (mut reversed, mut heads) = (Vec::new(), Vec::new());
        for (i, p) in self.pipes.iter().enumerate() {
            let forward = main[p.from] == p.link;
            let backward = main[p.to] == p.link;
            if !forward && !backward {
                heads.push(i);
            }
            if backward || !forward && rank[p.from] > rank[p.to] {
                reversed.push(p.link);
            }
        }
        Layout { main, order, reversed, heads }
    }

    /// Whether the water of `at` passes `node`.
    fn drains_through(&self, main: &[usize], mut at: usize, node: usize) -> bool {
        // A pump may lift water back into its own catchment, so the walk is limited.
        for _ in 0..=main.len() {
            if at == node {
                return true;
            }
            if main[at] == NONE {
                return false;
            }
            at = self.other_end(main[at], at);
        }
        true
    }

    /// Changes (node, new outlet) that lead `node` through `link`, to be made in this order.
    /// Manholes in the middle of that street turn round with it. `None` when the water would come
    /// back to the node.
    fn detour(&self, main: &[usize], node: usize, link: usize) -> Option<Vec<(usize, usize)>> {
        self.pipe(link)?;
        if self.nodes[node].exit != NONE || self.nodes[node].outfall || main[node] == link {
            return None;
        }
        let mut moves = vec![(node, link)];
        let (mut came, mut at) = (link, self.other_end(link, node));
        while self.drains_through(main, at, node) {
            let mut others = self.graph.neighbors(at).iter().filter(|(l, _)| *l != came);
            let (Some(&(l, to)), None) = (others.next(), others.next()) else { return None };
            if self.pipe(l).is_none() || at == node {
                return None;
            }
            moves.push((at, l));
            (came, at) = (l, to);
        }
        moves.reverse();
        Some(moves)
    }

    /// The forest after leading `node` through `link`, if that is possible.
    pub fn switched(&self, main: &[usize], node: usize, link: usize) -> Option<Vec<usize>> {
        let mut new = main.to_vec();
        self.detour(main, node, link)?.into_iter().for_each(|(n, l)| new[n] = l);
        Some(new)
    }
}

/// Local search over drainage forests with levels at least cover and the smallest diameter.
struct Search<'a> {
    net: &'a Net,
    lim: &'a Limits,
    main: Vec<usize>,
    kids: Vec<Vec<usize>>,
    /// Level at which the sewer of each node arrives at the next one, and what it costs.
    arrive: Vec<f64>,
    cost: Vec<f64>,
    total: f64,
    /// Least and greatest fall by pipe.
    falls: Vec<(f64, f64)>,
}

impl<'a> Search<'a> {
    fn new(net: &'a Net, lim: &'a Limits, main: Vec<usize>) -> Self {
        let count = net.nodes.len();
        let size = &lim.sizes[0];
        let mut kids = vec![Vec::new(); count];
        for n in (0..count).filter(|n| main[*n] != NONE) {
            kids[net.other_end(main[n], n)].push(n);
        }
        let falls = net.pipes.iter().map(|p| (fall(size.flattest, p.length), fall(size.steepest, p.length))).collect();
        let mut s = Self { net, lim, main, kids, arrive: vec![f64::INFINITY; count], cost: vec![0.0; count], total: 0.0, falls };
        for n in net.orient(s.main.clone(), None).order {
            s.settle(n);
        }
        s
    }

    /// Recomputes the sewer of one node; `false` when its lower end did not move.
    fn settle(&mut self, n: usize) -> bool {
        let Some(i) = self.net.pipe(self.main[n]) else { return false };
        let (p, size) = (&self.net.pipes[i], &self.lim.sizes[0]);
        let (here, next) = (&self.net.nodes[n], &self.net.nodes[self.net.other_end(p.link, n)]);
        let (least, most) = self.falls[i];
        let top = self.kids[n].iter().map(|c| self.arrive[*c]).fold(self.lim.highest(here.ground, size.d), f64::min);
        let mut goal = self.lim.highest(next.ground, size.d);
        if next.anchor {
            goal = goal.max(next.floor);
        }
        let end = goal.min(top - least);
        let start = top.min(end + most);
        let depth = [here.ground - start, next.ground - end];
        let mean = 0.5 * (depth[0] + depth[1]).max(0.0) + self.lim.trench.bedding_thickness;
        let over: f64 = depth.iter().map(|d| (d - p.limit).max(0.0)).sum();
        let below = if next.anchor { (next.floor - end).max(0.0) } else { 0.0 };
        // Any broken limit outweighs ordinary excavation.
        let cost = self.lim.trench.width(size.d, mean) * mean * p.length * (1.0 + 100.0 * over) + 1e5 * below;
        self.total += cost - self.cost[n];
        self.cost[n] = cost;
        let moved = (self.arrive[n] - end).abs() > 1e-9;
        self.arrive[n] = end;
        moved
    }

    /// Recomputes a node and everything downstream that it changes.
    fn refresh(&mut self, mut n: usize) {
        while self.main[n] != NONE && self.settle(n) {
            n = self.net.other_end(self.main[n], n);
        }
    }

    fn lead(&mut self, n: usize, link: usize) {
        let old = self.net.other_end(self.main[n], n);
        self.kids[old].retain(|c| *c != n);
        self.main[n] = link;
        self.arrive[n] = f64::INFINITY;
        self.kids[self.net.other_end(link, n)].push(n);
        self.refresh(old);
        self.refresh(n);
    }

    fn improve(&mut self, job: &Job) -> Result<(), DesignError> {
        for _ in 0..20 {
            let mut better = false;
            for n in 0..self.main.len() {
                if n % 256 == 0 && job.is_cancelled() {
                    return Err(DesignError::Cancelled);
                }
                if self.net.pipe(self.main[n]).is_none() {
                    continue;
                }
                for &(l, _) in self.net.graph.neighbors(n) {
                    let Some(moves) = self.net.detour(&self.main, n, l) else { continue };
                    let before = self.total;
                    let old: Vec<(usize, usize)> = moves.iter().rev().map(|(n, _)| (*n, self.main[*n])).collect();
                    moves.into_iter().for_each(|(n, l)| self.lead(n, l));
                    if self.total < before - 1.0 {
                        better = true;
                    } else {
                        old.into_iter().for_each(|(n, l)| self.lead(n, l));
                    }
                }
            }
            if !better {
                break;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::design::swmm::{Decisions, Options, tests::grid};

    #[test]
    fn the_search_comes_close_to_the_best_of_all_forests() {
        let mut seed = 7u32;
        let mut worst: f64 = 1.0;
        for _ in 0..12 {
            let mut m = grid(3, 3, 50.0, 0.004, 1.0);
            for n in &mut m.junctions {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                n.ground.raw = n.ground.raw.map(|z| z + f64::from(seed >> 16 & 0xff) / 100.0);
            }
            let (o, none) = (Options::default(), Decisions::default());
            let lim = Limits::new(&m, &o).unwrap();
            let mut net = Net::new(&m, &o.keep, lim.depth, &none).unwrap();
            net.read_ground(&m, &o, &none).unwrap();
            let cost = |main: Vec<usize>| Search::new(&net, &lim, main).total;
            let found = cost(net.terrain(&lim, &[], &Job::default()).unwrap().main);

            // Every way to give each of the nine crossings an outlet, without circles.
            let ways: Vec<Vec<usize>> = (0..9).map(|n| net.graph.neighbors(n).iter().map(|(l, _)| *l).collect()).collect();
            let mut best = f64::INFINITY;
            for mut code in 0..ways.iter().map(Vec::len).product::<usize>() {
                let mut main: Vec<usize> = ways.iter().map(|w| {
                    let l = w[code % w.len()];
                    code /= w.len();
                    l
                }).collect();
                main.push(NONE);
                if (0..9).all(|n| (0..9).fold(n, |at, _| if at == 9 { 9 } else { net.other_end(main[at], at) }) == 9) {
                    best = best.min(cost(main));
                }
            }
            assert!(found >= best - 1e-6 && best.is_finite());
            worst = worst.max(found / best);
        }
        println!("at most {:.2} % above the optimum", 100.0 * (worst - 1.0));
        assert!(worst < 1.05, "{worst}");
    }
}
