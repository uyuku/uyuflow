//! Hash-grid indexes for neighbour searches in a metric plane.

use std::collections::HashMap;

use crate::geometry::{Point2, project_on_segment};

type Cell = (i64, i64);

fn cell_of(p: Point2, size: f64) -> Cell {
    ((p.x / size).floor() as i64, (p.y / size).floor() as i64)
}

/// Cells at Chebyshev distance `r` from `c`.
fn ring((cx, cy): Cell, r: i64) -> impl Iterator<Item = Cell> {
    (-r..=r).flat_map(move |dy| {
        let step = if dy.abs() == r { 1 } else { (2 * r).max(1) };
        (-r..=r).step_by(step as usize).map(move |dx| (cx + dx, cy + dy))
    })
}

/// Points, searchable by distance. Non-finite points must not be inserted.
#[derive(Debug)]
pub(crate) struct PointGrid {
    size: f64,
    cells: HashMap<Cell, Vec<u32>>,
    points: Vec<Point2>,
}

impl PointGrid {
    pub fn new(cell_size: f64) -> Self {
        Self { size: cell_size.max(1e-6), cells: HashMap::new(), points: Vec::new() }
    }

    pub fn points(&self) -> &[Point2] {
        &self.points
    }

    pub fn from_points(points: impl IntoIterator<Item = Point2>, cell_size: f64) -> Self {
        let mut g = Self::new(cell_size);
        for p in points {
            g.insert(p);
        }
        g
    }

    /// Grid whose cells hold about two points each.
    pub fn balanced(points: Vec<Point2>) -> Self {
        let area = crate::geometry::BBox::from_points(points.iter().copied()).map_or(1.0, |b| b.width() * b.height());
        let size = (2.0 * area / points.len().max(1) as f64).sqrt();
        Self::from_points(points, size.max(0.1))
    }

    pub fn insert(&mut self, p: Point2) -> usize {
        let i = self.points.len();
        self.points.push(p);
        self.cells.entry(cell_of(p, self.size)).or_default().push(i as u32);
        i
    }

    /// Up to `k` nearest points within `radius`, closest first, as (index, distance).
    pub fn nearest(&self, p: Point2, k: usize, radius: f64) -> Vec<(usize, f64)> {
        let center = cell_of(p, self.size);
        let (mut best, mut seen): (Vec<(usize, f64)>, usize) = (Vec::with_capacity(k + 1), 0);
        for r in 0.. {
            // Everything in ring r is at least (r - 1) cells away.
            let floor = (r - 1) as f64 * self.size;
            if floor > radius || seen == self.points.len() || (best.len() == k && best[k - 1].1 <= floor) {
                break;
            }
            for i in ring(center, r).filter_map(|c| self.cells.get(&c)).flatten() {
                seen += 1;
                let (i, d) = (*i as usize, self.points[*i as usize].distance(p));
                if d <= radius && (best.len() < k || d < best[k - 1].1) {
                    best.insert(best.partition_point(|b| b.1 <= d), (i, d));
                    best.truncate(k);
                }
            }
        }
        best
    }
}

/// Position found on an indexed polyline.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct OnLine {
    pub line: usize,
    /// Segment number within the polyline and the parameter `0..=1` on it.
    pub segment: usize,
    pub t: f64,
    pub point: Point2,
    pub distance: f64,
}

/// Polyline segments, searchable by distance.
#[derive(Debug)]
pub(crate) struct LineGrid {
    size: f64,
    cells: HashMap<Cell, Vec<u32>>,
    segments: Vec<(u32, u32, Point2, Point2)>,
}

impl LineGrid {
    pub fn new(cell_size: f64) -> Self {
        Self { size: cell_size.max(1e-6), cells: HashMap::new(), segments: Vec::new() }
    }

    pub fn insert(&mut self, line: usize, points: &[Point2]) {
        for (k, w) in points.windows(2).enumerate() {
            // Long segments are registered piecewise, so that a diagonal does not fill its whole box.
            let pieces = (w[0].distance(w[1]) / self.size).ceil().max(1.0) as usize;
            let id = self.segments.len() as u32;
            self.segments.push((line as u32, k as u32, w[0], w[1]));
            for i in 0..pieces {
                let at = |i: usize| cell_of(w[0].lerp(w[1], i as f64 / pieces as f64), self.size);
                let (a, b) = (at(i), at(i + 1));
                for y in a.1.min(b.1)..=a.1.max(b.1) {
                    for x in a.0.min(b.0)..=a.0.max(b.0) {
                        let ids = self.cells.entry((x, y)).or_default();
                        if ids.last() != Some(&id) {
                            ids.push(id);
                        }
                    }
                }
            }
        }
    }

    /// Closest position within `radius` on any line accepted by `keep`.
    pub fn nearest(&self, p: Point2, radius: f64, keep: impl Fn(usize) -> bool) -> Option<OnLine> {
        let center = cell_of(p, self.size);
        let mut best: Option<OnLine> = None;
        for r in 0.. {
            let floor = (r - 1) as f64 * self.size;
            if floor > radius || best.is_some_and(|b| b.distance <= floor) {
                break;
            }
            for &id in ring(center, r).filter_map(|c| self.cells.get(&c)).flatten() {
                let (line, segment, a, b) = self.segments[id as usize];
                let (point, t) = project_on_segment(p, a, b);
                let distance = p.distance(point);
                if distance <= radius && best.is_none_or(|b| distance < b.distance) && keep(line as usize) {
                    best = Some(OnLine { line: line as usize, segment: segment as usize, t, point, distance });
                }
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministic scatter without a random number dependency.
    fn scatter(n: usize) -> Vec<Point2> {
        (0..n).map(|i| Point2::new((i as f64 * 137.508) % 997.0, (i as f64 * 61.803) % 991.0)).collect()
    }

    #[test]
    fn grid_search_equals_brute_force() {
        let pts = scatter(600);
        let grid = PointGrid::balanced(pts.clone());
        for q in [Point2::new(500.0, 500.0), Point2::new(-300.0, 20.0), Point2::new(996.0, 3.0)] {
            let mut all: Vec<f64> = pts.iter().map(|p| p.distance(q)).collect();
            all.sort_by(f64::total_cmp);
            let got: Vec<f64> = grid.nearest(q, 9, 5000.0).iter().map(|n| n.1).collect();
            assert_eq!(got, all[..9]);
            let within = all.iter().filter(|d| **d <= 60.0).count();
            assert_eq!(grid.nearest(q, 600, 60.0).len(), within);
        }
        assert!(PointGrid::new(5.0).nearest(Point2::default(), 3, 1e4).is_empty());
    }

    #[test]
    fn line_search_equals_brute_force() {
        let pts = scatter(80);
        let mut grid = LineGrid::new(40.0);
        let lines: Vec<&[Point2]> = pts.chunks(4).collect();
        for (i, l) in lines.iter().enumerate() {
            grid.insert(i, l);
        }
        for q in scatter(97).into_iter().skip(80) {
            let q = Point2::new(q.x + 3.3, q.y - 7.7);
            let expected =
                lines.iter().map(|l| crate::geometry::distance_to_polyline(q, l)).fold(f64::INFINITY, f64::min);
            let hit = grid.nearest(q, 2000.0, |_| true).unwrap();
            assert!((hit.distance - expected).abs() < 1e-9);
            assert_ne!(grid.nearest(q, 2000.0, |l| l != hit.line).unwrap().line, hit.line);
        }
        assert!(grid.nearest(Point2::new(5000.0, 5000.0), 100.0, |_| true).is_none());
    }
}
