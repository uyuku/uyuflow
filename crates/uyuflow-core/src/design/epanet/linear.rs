//! Direct solution of the linearised network equations.
//!
//! The matrix is the weighted Laplacian of the links with rows of known heads replaced by the
//! identity. Its structure never changes during a design, so it is ordered and analysed once.

use std::collections::{BTreeMap, BTreeSet};

/// `LDLᵀ` factorisation (up-looking, along the elimination tree) with a minimum degree ordering.
pub(super) struct Laplacian {
    n: usize,
    ends: Vec<Option<(usize, usize)>>,
    /// Row `k` of the ordered matrix below the diagonal: (column, link).
    rows: Vec<Vec<(usize, usize)>>,
    /// Position of each node in the elimination order.
    place: Vec<usize>,
    parent: Vec<usize>,
    /// Start of each column of the factor.
    start: Vec<usize>,
}

const NONE: usize = usize::MAX;

impl Laplacian {
    pub fn new(n: usize, ends: &[Option<(usize, usize)>]) -> Self {
        let place = minimum_degree(n, ends);
        let mut rows = vec![Vec::new(); n];
        for (l, e) in ends.iter().enumerate() {
            let Some((a, b)) = e.filter(|(a, b)| a != b) else { continue };
            let (a, b) = (place[a], place[b]);
            rows[a.max(b)].push((a.min(b), l));
        }
        let (mut parent, mut seen, mut count) = (vec![NONE; n], vec![NONE; n], vec![0usize; n]);
        for k in 0..n {
            seen[k] = k;
            for &(c, _) in &rows[k] {
                let mut i = c;
                while seen[i] != k {
                    if parent[i] == NONE {
                        parent[i] = k;
                    }
                    count[i] += 1;
                    seen[i] = k;
                    i = parent[i];
                }
            }
        }
        let mut start = vec![0; n + 1];
        for k in 0..n {
            start[k + 1] = start[k] + count[k];
        }
        Self { n, ends: ends.to_vec(), rows, place, parent, start }
    }

    /// Solves for the given link conductances. Nodes marked in `known` get the value 0, as do nodes
    /// without any conducting link to one.
    pub fn solve(&self, conductance: &[f64], known: &[bool], load: &[f64]) -> Vec<f64> {
        let n = self.n;
        let (mut diagonal, mut fixed, mut x) = (vec![0.0; n], vec![false; n], vec![0.0; n]);
        for i in 0..n {
            fixed[self.place[i]] = known[i];
            x[self.place[i]] = if known[i] { 0.0 } else { load[i] };
        }
        for (l, e) in self.ends.iter().enumerate() {
            let Some((a, b)) = e.filter(|(a, b)| a != b) else { continue };
            diagonal[self.place[a]] += conductance[l];
            diagonal[self.place[b]] += conductance[l];
        }
        let filled = self.start[n];
        let (mut li, mut lx, mut d) = (vec![0usize; filled], vec![0.0; filled], vec![0.0; n]);
        let (mut y, mut pattern, mut seen) = (vec![0.0; n], vec![0usize; n], vec![NONE; n]);
        let mut used = vec![0usize; n];
        for k in 0..n {
            let mut top = n;
            seen[k] = k;
            for &(c, l) in &self.rows[k] {
                if !(fixed[k] || fixed[c]) {
                    y[c] -= conductance[l];
                }
                let (mut i, mut len) = (c, 0);
                while seen[i] != k {
                    pattern[len] = i;
                    len += 1;
                    seen[i] = k;
                    i = self.parent[i];
                }
                while len > 0 {
                    top -= 1;
                    len -= 1;
                    pattern[top] = pattern[len];
                }
            }
            d[k] = if fixed[k] { 1.0 } else { diagonal[k] };
            for &i in &pattern[top..n] {
                let yi = std::mem::take(&mut y[i]);
                let (a, b) = (self.start[i], self.start[i] + used[i]);
                for p in a..b {
                    y[li[p]] -= lx[p] * yi;
                }
                let l = yi / d[i];
                d[k] -= l * yi;
                (li[b], lx[b]) = (k, l);
                used[i] += 1;
            }
            // A part of the network without a known head is singular: hold its last node.
            if d[k] <= 1e-12 * diagonal[k] || d[k] <= 0.0 {
                d[k] = 1e30;
            }
        }
        for i in 0..n {
            for p in self.start[i]..self.start[i + 1] {
                x[li[p]] -= lx[p] * x[i];
            }
        }
        for i in (0..n).rev() {
            x[i] /= d[i];
            for p in self.start[i]..self.start[i + 1] {
                x[i] -= lx[p] * x[li[p]];
            }
        }
        (0..n).map(|i| x[self.place[i]]).collect()
    }
}

/// Position of each node when the node with the fewest neighbours is eliminated first.
fn minimum_degree(n: usize, ends: &[Option<(usize, usize)>]) -> Vec<usize> {
    let mut near: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); n];
    for (a, b) in ends.iter().flatten().filter(|(a, b)| a != b) {
        near[*a].insert(*b);
        near[*b].insert(*a);
    }
    let mut queue: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    for (i, s) in near.iter().enumerate() {
        queue.entry(s.len()).or_default().insert(i);
    }
    let mut place = vec![0; n];
    for position in 0..n {
        let Some(mut first) = queue.first_entry() else { break };
        let v = first.get_mut().pop_first().unwrap_or_default();
        if first.get().is_empty() {
            first.remove();
        }
        place[v] = position;
        let around = std::mem::take(&mut near[v]);
        for &u in &around {
            let before = near[u].len();
            near[u].remove(&v);
            near[u].extend(around.iter().copied().filter(|w| *w != u));
            let after = near[u].len();
            if before != after {
                if let Some(s) = queue.get_mut(&before) {
                    s.remove(&u);
                    if s.is_empty() {
                        queue.remove(&before);
                    }
                }
                queue.entry(after).or_default().insert(u);
            }
        }
    }
    place
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solves_a_grid_and_leaves_isolated_parts_at_zero() {
        // 30 x 30 grid, two corners known, one separate pair of nodes and a closed link.
        let w = 30;
        let at = |x: usize, y: usize| y * w + x;
        let mut ends = Vec::new();
        for y in 0..w {
            for x in 0..w {
                if x + 1 < w { ends.push(Some((at(x, y), at(x + 1, y)))); }
                if y + 1 < w { ends.push(Some((at(x, y), at(x, y + 1)))); }
            }
        }
        let n = w * w + 2;
        ends.extend([Some((n - 2, n - 1)), None, Some((at(3, 3), at(3, 3))), Some((at(0, 0), at(5, 5)))]);
        let c: Vec<f64> = (0..ends.len()).map(|l| if l == 7 { 0.0 } else { 0.01 + (l * 37 % 101) as f64 }).collect();
        let mut known = vec![false; n];
        (known[at(0, 0)], known[at(29, 29)]) = (true, true);
        let load: Vec<f64> = (0..n).map(|i| if i < w * w { (i % 7) as f64 } else { 0.0 }).collect();
        let x = Laplacian::new(n, &ends).solve(&c, &known, &load);
        let mut residual = load.clone();
        for (l, (a, b)) in ends.iter().enumerate().filter_map(|(l, e)| Some((l, (*e)?))).filter(|(_, (a, b))| a != b) {
            residual[a] -= c[l] * (x[a] - x[b]);
            residual[b] -= c[l] * (x[b] - x[a]);
        }
        for i in (0..n).filter(|i| !known[*i]) {
            assert!(residual[i].abs() < 1e-8, "{i}: {}", residual[i]);
        }
        assert_eq!((x[at(0, 0)], x[n - 1], x[n - 2]), (0.0, 0.0, 0.0));
        assert!(x[at(15, 15)] > 0.0);
    }
}
