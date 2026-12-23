//! Ground levels at the nodes: where they come from, interpolation and smoothing.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use super::net::{NONE, Net, tidy};
use super::{Decisions, DesignError, Options};
use crate::geo::elevation::ElevationOrigin;
use crate::swmm::model::SwmmModel;

/// Ground levels before smoothing.
#[derive(Debug, Clone)]
pub(super) struct Ground {
    /// Inserted manholes between two pipes, which follow their neighbours.
    pub between: Vec<bool>,
    /// Fetched terrain: the only levels that smoothing may change.
    pub noisy: Vec<bool>,
    pub from_rim: usize,
}

impl Net {
    /// Reads the ground of every node at a designed sewer. A missing level is an error.
    pub fn read_ground(&mut self, m: &SwmmModel, o: &Options, made: &Decisions) -> Result<Ground, DesignError> {
        let origin = |id: &str| m.elevation_provenance.get(id).map_or(ElevationOrigin::Unknown, |p| p.origin);
        let count = self.nodes.len();
        let mut g = Ground { between: vec![false; count], noisy: vec![false; count], from_rim: 0 };
        let mut missing = Vec::new();
        for (i, v) in m.nodes().enumerate() {
            if !self.nodes[i].used {
                continue;
            }
            let origin = origin(v.id);
            g.between[i] = origin == ElevationOrigin::Derived && self.graph.degree(i) == 2 && !made.ground.contains_key(v.id);
            g.noisy[i] = origin == ElevationOrigin::Fetched;
            let level = match made.ground.get(v.id) {
                Some(z) => Some(z / self.k),
                None if origin == ElevationOrigin::Designed => v.ground.design.or(v.ground.raw),
                None if origin == ElevationOrigin::Derived => v.ground.raw.or(v.ground.design),
                None => v.ground.raw.or(v.ground.design),
            };
            let level = level.or_else(|| {
                let rim = v.rim().filter(|_| o.ground_from_rims && v.max_depth.is_some_and(|d| d > 0.0))?;
                g.from_rim += 1;
                Some(rim)
            });
            match level.filter(|z| z.is_finite()) {
                Some(z) => self.nodes[i].ground = z * self.k,
                None if g.between[i] => {}
                None => missing.push(v.id.to_owned()),
            }
        }
        if !missing.is_empty() {
            return Err(DesignError::MissingGround(missing));
        }
        self.interpolate(&g);
        let lost: Vec<String> =
            (0..count).filter(|i| self.nodes[*i].used && self.nodes[*i].ground.is_nan()).map(|i| self.id(i).to_owned()).collect();
        if lost.is_empty() { Ok(g) } else { Err(DesignError::MissingGround(lost)) }
    }

    fn length_of(&self, link: usize) -> f64 {
        self.pipe(link).map_or(0.0, |p| self.pipes[p].length)
    }

    /// Levels of inserted manholes on the straight line between their neighbours.
    pub fn interpolate(&mut self, g: &Ground) {
        let mut done = vec![false; self.nodes.len()];
        for s in 0..self.nodes.len() {
            if !g.between[s] || done[s] {
                continue;
            }
            // From `s` to the next other node on one side, with the distances on the way.
            let walk = |first: usize| {
                let (mut link, mut at) = self.graph.neighbors(s)[first];
                let mut dist = self.length_of(link);
                let mut way = Vec::new();
                while g.between[at] && at != s {
                    way.push((at, dist));
                    let Some(&(l, to)) = self.graph.neighbors(at).iter().find(|(l, _)| *l != link) else { break };
                    (link, at) = (l, to);
                    dist += self.length_of(l);
                }
                (at, dist, way)
            };
            let ((a, left, before), (b, right, after)) = (walk(0), walk(1));
            let (za, zb, total) = (self.nodes[a].ground, self.nodes[b].ground, left + right);
            let points = before.iter().map(|(n, d)| (*n, left - d)).chain([(s, left)]).chain(after.iter().map(|(n, d)| (*n, left + d)));
            for (n, x) in points.collect::<Vec<_>>() {
                done[n] = true;
                if !g.between[a] && !g.between[b] && total > 0.0 {
                    self.nodes[n].ground = tidy((za + (zb - za) * x / total) / self.k) * self.k;
                }
            }
        }
    }

    /// Least-squares fit of the fetched levels that falls along every route in `main`, limited to
    /// `tolerance` metres per node. Weights are the pipe lengths at a node.
    pub fn smooth(&mut self, g: &Ground, main: &[usize], order: &[usize], tolerance: f64) {
        // The first other node behind inserted manholes, which carry no information of their own.
        let next = |n: usize| {
            let mut at = n;
            loop {
                let p = &self.pipes[self.pipe(main[at])?];
                at = p.to;
                if !g.between[at] {
                    return Some(at);
                }
            }
        };
        let count = self.nodes.len();
        let mut weight = vec![1.0; count];
        for n in (0..count).filter(|n| self.nodes[*n].used && !g.between[*n]) {
            for &(l, to) in self.graph.neighbors(n) {
                // The whole way to the next recorded level, so that inserting manholes changes nothing.
                let (mut link, mut at, mut len) = (l, to, self.length_of(l));
                while g.between[at] {
                    let Some(&(l, to)) = self.graph.neighbors(at).iter().find(|(l, _)| *l != link) else { break };
                    (link, at) = (l, to);
                    len += self.length_of(l);
                }
                weight[n] += len / 2.0;
            }
        }
        let nodes: Vec<usize> = order.iter().copied().filter(|n| self.nodes[*n].used && !g.between[*n]).collect();
        let mut down = vec![NONE; count];
        for &n in &nodes {
            // Surveyed levels hold against any number of noisy ones.
            if !g.noisy[n] {
                weight[n] *= 1e9;
            }
            down[n] = next(n).unwrap_or(NONE);
        }
        let level: Vec<f64> = self.nodes.iter().map(|n| n.ground).collect();
        let fit = isotonic(&nodes, &down, &weight, &level);
        for &n in nodes.iter().filter(|n| g.noisy[**n]) {
            let z = fit[n].clamp(level[n] - tolerance, level[n] + tolerance);
            let kept = tidy(z / self.k) * self.k;
            self.nodes[n].ground = if (kept - level[n]).abs() <= tolerance + 1e-9 { kept } else { level[n] };
        }
        self.interpolate(g);
    }
}

/// Pool of nodes with a common level, ordered so that the lowest comes out of the heap first.
struct Pool {
    root: usize,
    sum: f64,
    weight: f64,
}

impl Pool {
    fn level(&self) -> f64 {
        self.sum / self.weight
    }
}

impl Ord for Pool {
    fn cmp(&self, o: &Self) -> Ordering {
        o.level().total_cmp(&self.level()).then(o.root.cmp(&self.root))
    }
}
impl PartialOrd for Pool {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl PartialEq for Pool {
    fn eq(&self, o: &Self) -> bool {
        self.cmp(o).is_eq()
    }
}
impl Eq for Pool {}

/// Weighted isotonic regression on a forest: no node lies below the next one downstream. `nodes`
/// lists upstream nodes first. Pooling from the leaves to the roots gives the exact optimum
/// (Pardalos and Xue, "Algorithms for a class of isotonic regression problems", 1999).
fn isotonic(nodes: &[usize], down: &[usize], weight: &[f64], level: &[f64]) -> Vec<f64> {
    let mut above: Vec<BinaryHeap<Pool>> = (0..level.len()).map(|_| BinaryHeap::new()).collect();
    let mut joined: Vec<usize> = (0..level.len()).collect();
    let mut value = level.to_vec();
    for &n in nodes {
        let mut pool = Pool { root: n, sum: weight[n] * level[n], weight: weight[n] };
        let mut heap = std::mem::take(&mut above[n]);
        while heap.peek().is_some_and(|p| p.level() < pool.level()) {
            let Some(p) = heap.pop() else { break };
            pool.sum += p.sum;
            pool.weight += p.weight;
            joined[p.root] = n;
            let mut more = std::mem::take(&mut above[p.root]);
            if more.len() > heap.len() {
                std::mem::swap(&mut more, &mut heap);
            }
            heap.append(&mut more);
        }
        above[n] = heap;
        value[n] = pool.level();
        if down[n] != NONE {
            above[down[n]].push(pool);
        }
    }
    for &n in nodes.iter().rev() {
        if joined[n] != n {
            value[n] = value[joined[n]];
        }
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regression_pools_a_bump_and_leaves_the_rest() {
        // 0 → 1 → 2 → 3 with a bump at 1; 4 joins at 2 from the side.
        let (nodes, down) = ([0, 4, 1, 2, 3], [1, 2, 3, NONE, 2]);
        let fit = isotonic(&nodes, &down, &[1.0, 3.0, 1.0, 1.0, 1.0], &[10.0, 11.0, 9.0, 8.0, 8.5]);
        // 0 and 1 share (10 + 3·11) / 4; 4 lies below 2, so both take their mean.
        assert_eq!(fit, [10.75, 10.75, 8.75, 8.0, 8.75]);
        // A fall everywhere is left alone.
        let falling = [5.0, 4.0, 3.0, 2.0, 3.5];
        assert_eq!(isotonic(&nodes, &down, &[1.0; 5], &falling), falling);
    }

    #[test]
    fn regression_beats_every_other_falling_profile() {
        // Against a brute-force search on a grid.
        let level = [3.0, 5.0, 2.0, 4.0];
        let fit = isotonic(&[0, 1, 2, 3], &[1, 2, 3, NONE], &[1.0; 4], &level);
        let cost = |v: &[f64]| v.iter().zip(&level).map(|(a, b)| (a - b) * (a - b)).sum::<f64>();
        let grid: Vec<f64> = (0..=20).map(|i| 1.5 + 0.2 * f64::from(i)).collect();
        let mut best = f64::INFINITY;
        for &a in &grid {
            for &b in grid.iter().filter(|b| **b <= a) {
                for &c in grid.iter().filter(|c| **c <= b) {
                    for &d in grid.iter().filter(|d| **d <= c) {
                        best = best.min(cost(&[a, b, c, d]));
                    }
                }
            }
        }
        assert!(cost(&fit) <= best + 1e-9 && fit.windows(2).all(|w| w[0] >= w[1]), "{fit:?}");
    }
}
