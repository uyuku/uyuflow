//! Plane geometry shared by both model types.

use serde::{Deserialize, Serialize};

pub use crate::swmm::mesh::triangulate;

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Point2 {
    pub x: f64,
    pub y: f64,
}

impl Point2 {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    pub fn distance(self, other: Self) -> f64 {
        (self.x - other.x).hypot(self.y - other.y)
    }

    pub fn lerp(self, other: Self, t: f64) -> Self {
        Self::new(self.x + (other.x - self.x) * t, self.y + (other.y - self.y) * t)
    }

    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BBox {
    pub min_x: f64,
    pub min_y: f64,
    pub max_x: f64,
    pub max_y: f64,
}

impl BBox {
    pub const fn new(min_x: f64, min_y: f64, max_x: f64, max_y: f64) -> Self {
        Self { min_x, min_y, max_x, max_y }
    }

    /// Tight bounds of the finite points; `None` when there are none.
    pub fn from_points(points: impl IntoIterator<Item = Point2>) -> Option<Self> {
        let mut b: Option<Self> = None;
        for p in points.into_iter().filter(|p| p.is_finite()) {
            b = Some(match b {
                None => Self::new(p.x, p.y, p.x, p.y),
                Some(b) => Self::new(b.min_x.min(p.x), b.min_y.min(p.y), b.max_x.max(p.x), b.max_y.max(p.y)),
            });
        }
        b
    }

    /// Expands zero-extent axes so the box can be used as a view rectangle.
    pub fn non_degenerate(mut self) -> Self {
        let pad = |lo: &mut f64, hi: &mut f64, other: f64| {
            if *hi - *lo <= 0.0 {
                let p = if other > 0.0 { other * 0.5 } else { 50.0 };
                *lo -= p;
                *hi += p;
            }
        };
        let (w, h) = (self.width(), self.height());
        pad(&mut self.min_x, &mut self.max_x, h);
        pad(&mut self.min_y, &mut self.max_y, w);
        self
    }

    pub fn width(self) -> f64 {
        self.max_x - self.min_x
    }

    pub fn height(self) -> f64 {
        self.max_y - self.min_y
    }

    pub fn center(self) -> Point2 {
        Point2::new((self.min_x + self.max_x) / 2.0, (self.min_y + self.max_y) / 2.0)
    }

    pub fn contains(self, p: Point2) -> bool {
        p.x >= self.min_x && p.x <= self.max_x && p.y >= self.min_y && p.y <= self.max_y
    }

    pub fn intersects(self, o: Self) -> bool {
        self.min_x <= o.max_x && self.max_x >= o.min_x && self.min_y <= o.max_y && self.max_y >= o.min_y
    }

    pub fn expanded(self, d: f64) -> Self {
        Self::new(self.min_x - d, self.min_y - d, self.max_x + d, self.max_y + d)
    }
}

pub fn polyline_length(points: &[Point2]) -> f64 {
    points.windows(2).map(|w| w[0].distance(w[1])).sum()
}

/// Point at `fraction` (0..=1) of the polyline's length, with the direction angle (radians,
/// counter-clockwise from +x) of the segment it falls on.
pub fn point_along(points: &[Point2], fraction: f64) -> Option<(Point2, f64)> {
    let first = *points.first()?;
    let total = polyline_length(points);
    if points.len() < 2 || total <= 0.0 {
        return Some((first, 0.0));
    }
    let mut remaining = total * fraction.clamp(0.0, 1.0);
    let mut last = None;
    for w in points.windows(2) {
        let len = w[0].distance(w[1]);
        if len <= 0.0 {
            continue;
        }
        let angle = (w[1].y - w[0].y).atan2(w[1].x - w[0].x);
        if remaining <= len {
            return Some((w[0].lerp(w[1], remaining / len), angle));
        }
        remaining -= len;
        last = Some((w[1], angle));
    }
    last
}

/// Closest point on a segment and its parameter in `0..=1`.
pub fn project_on_segment(p: Point2, a: Point2, b: Point2) -> (Point2, f64) {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 { (((p.x - a.x) * dx + (p.y - a.y) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
    (Point2::new(a.x + dx * t, a.y + dy * t), t)
}

pub fn distance_to_polyline(p: Point2, points: &[Point2]) -> f64 {
    match points {
        [] => f64::INFINITY,
        [only] => p.distance(*only),
        _ => points
            .windows(2)
            .map(|w| p.distance(project_on_segment(p, w[0], w[1]).0))
            .fold(f64::INFINITY, f64::min),
    }
}

/// Intersection of two segments, as (point, parameter on `a`, parameter on `b`).
/// Parallel and collinear segments return `None`.
pub fn segment_intersection(a0: Point2, a1: Point2, b0: Point2, b1: Point2) -> Option<(Point2, f64, f64)> {
    let r = Point2::new(a1.x - a0.x, a1.y - a0.y);
    let s = Point2::new(b1.x - b0.x, b1.y - b0.y);
    let denom = r.x * s.y - r.y * s.x;
    let scale = r.x.hypot(r.y) * s.x.hypot(s.y);
    if scale <= 0.0 || denom.abs() <= scale * 1e-12 {
        return None;
    }
    let q = Point2::new(b0.x - a0.x, b0.y - a0.y);
    let t = (q.x * s.y - q.y * s.x) / denom;
    let u = (q.x * r.y - q.y * r.x) / denom;
    ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)).then(|| (a0.lerp(a1, t), t, u))
}

/// Signed shoelace area (positive when counter-clockwise). Evaluated relative to the first
/// vertex: projected coordinates in the millions would otherwise cancel catastrophically.
pub fn polygon_signed_area(polygon: &[Point2]) -> f64 {
    if polygon.len() < 3 {
        return 0.0;
    }
    let o = polygon[0];
    let mut sum = 0.0;
    for i in 0..polygon.len() {
        let (a, b) = (polygon[i], polygon[(i + 1) % polygon.len()]);
        sum += (a.x - o.x) * (b.y - o.y) - (b.x - o.x) * (a.y - o.y);
    }
    sum * 0.5
}

pub fn polygon_area(polygon: &[Point2]) -> f64 {
    polygon_signed_area(polygon).abs()
}

/// Area centroid; falls back to the vertex mean for degenerate polygons.
pub fn polygon_centroid(polygon: &[Point2]) -> Option<Point2> {
    let o = *polygon.first()?;
    let n = polygon.len() as f64;
    let mean = Point2::new(
        o.x + polygon.iter().map(|p| p.x - o.x).sum::<f64>() / n,
        o.y + polygon.iter().map(|p| p.y - o.y).sum::<f64>() / n,
    );
    let area = polygon_signed_area(polygon);
    let extent = BBox::from_points(polygon.iter().copied())?;
    if area.abs() <= extent.width().max(extent.height()).powi(2) * 1e-12 {
        return Some(mean);
    }
    let (mut cx, mut cy) = (0.0, 0.0);
    for i in 0..polygon.len() {
        let (a, b) = (polygon[i], polygon[(i + 1) % polygon.len()]);
        let (ax, ay, bx, by) = (a.x - o.x, a.y - o.y, b.x - o.x, b.y - o.y);
        let cross = ax * by - bx * ay;
        cx += (ax + bx) * cross;
        cy += (ay + by) * cross;
    }
    Some(Point2::new(o.x + cx / (6.0 * area), o.y + cy / (6.0 * area)))
}

/// Even-odd point-in-polygon test.
pub fn point_in_polygon(p: Point2, polygon: &[Point2]) -> bool {
    if polygon.len() < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = polygon.len() - 1;
    for i in 0..polygon.len() {
        let (a, b) = (polygon[i], polygon[j]);
        // The strict comparison guarantees a.y != b.y inside the block.
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
        j = i;
    }
    inside
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_coordinates_keep_area_precision() {
        let (e, n) = (4_500_000.0, 4_400_000.0);
        let sq = [
            Point2::new(e, n),
            Point2::new(e + 10.0, n),
            Point2::new(e + 10.0, n + 10.0),
            Point2::new(e, n + 10.0),
        ];
        assert_eq!(polygon_area(&sq), 100.0);
        assert_eq!(polygon_centroid(&sq), Some(Point2::new(e + 5.0, n + 5.0)));
        assert!(point_in_polygon(Point2::new(e + 1.0, n + 9.0), &sq));
        assert!(!point_in_polygon(Point2::new(e + 11.0, n + 9.0), &sq));
    }

    #[test]
    fn point_along_skips_zero_length_segments() {
        let pts = [Point2::new(0.0, 0.0), Point2::new(0.0, 0.0), Point2::new(10.0, 0.0)];
        let (p, a) = point_along(&pts, 0.5).unwrap();
        assert_eq!((p, a), (Point2::new(5.0, 0.0), 0.0));
        assert_eq!(point_along(&pts, 1.0).unwrap().0, Point2::new(10.0, 0.0));
    }
}
