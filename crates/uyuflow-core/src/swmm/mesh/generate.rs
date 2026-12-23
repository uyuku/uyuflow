//! Constrained Delaunay mesh of a drainage area with manholes as vertices.

use std::collections::{HashMap, HashSet, VecDeque};

use super::{MeshCoupling, MeshError, MeshTarget, MeshTriangle, MeshVertex, Plane, SurfaceMesh, cross};
use crate::cancel::Job;
use crate::geo::crs::Crs;
use crate::geometry::{BBox, Point2, point_in_polygon, polygon_area, polygon_signed_area, project_on_segment, segment_intersection};
use crate::swmm::model::{SwmmElementKind, SwmmModel};

/// Area of an equilateral triangle with edge 1.
const UNIT_TRIANGLE: f64 = 0.433_012_701_892_219_3;

#[derive(Debug, Clone, PartialEq)]
pub struct MeshOptions {
    /// Length of a triangle edge, m.
    pub cell_m: f64,
    /// Manning's n of the surface.
    pub manning_n: f64,
    /// Orifice coefficient and opening area (m²) of the exchange between manhole and surface.
    /// Used by two-dimensional solvers that read the file, not by the flood preview.
    pub discharge_coeff: f64,
    pub opening_m2: f64,
    pub max_triangles: usize,
}

impl Default for MeshOptions {
    /// 10 m triangles on asphalt and open 600 mm covers.
    fn default() -> Self {
        Self { cell_m: 10.0, manning_n: 0.015, discharge_coeff: 0.65, opening_m2: 0.283, max_triangles: 100_000 }
    }
}

/// Origin of the vertex elevations.
pub enum Terrain<'a> {
    /// Interpolated between the ground levels of the nodes; the rim stands in for a missing one.
    Nodes,
    /// Interpolated between survey points: map position and elevation in the model's length unit.
    Points(&'a [(Point2, f64)]),
    /// Terrain model: elevation in the model's length unit at a map point.
    Model(&'a (dyn Fn(Point2) -> Option<f64> + Sync)),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Generated {
    pub mesh: SurfaceMesh,
    pub area_m2: f64,
    pub min_angle_deg: f64,
    /// Nodes that can flood but lie outside the area.
    pub outside: Vec<String>,
    /// Where the elevations come from and how far the data is away.
    pub notes: Vec<String>,
}

/// Triangle edge that covers `domain` with about `triangles` triangles, m.
pub fn cell_for_triangles(domain: &[Point2], crs: &Crs, triangles: usize) -> f64 {
    (crs.polygon_area_m2(domain) / (UNIT_TRIANGLE * triangles.max(1) as f64)).sqrt()
}

/// Convex outline of all nodes and subcatchments with a margin, as a first proposal for the area.
pub fn suggested_domain(m: &SwmmModel, crs: &Crs, margin_m: f64) -> Option<Vec<Point2>> {
    let points: Vec<Point2> = m
        .nodes()
        .map(|n| n.pos)
        .chain(m.subcatchments.iter().flat_map(|s| s.polygon.iter().copied()))
        .filter(|p| p.is_finite())
        .collect();
    let plane = Plane::new(crs, BBox::from_points(points.iter().copied())?.non_degenerate()).ok()?;
    let mut ring: Vec<Point2> = points
        .iter()
        .flat_map(|&p| {
            let p = plane.metres(p);
            (0..12).map(move |i| {
                let (s, c) = (std::f64::consts::TAU * f64::from(i) / 12.0).sin_cos();
                Point2::new(p.x + margin_m * c, p.y + margin_m * s)
            })
        })
        .collect();
    ring.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    ring.dedup();
    // Andrew's monotone chain.
    let mut hull: Vec<Point2> = Vec::new();
    for pass in 0..2 {
        let start = hull.len();
        for &p in &ring {
            while hull.len() >= start + 2 && cross(hull[hull.len() - 2], hull[hull.len() - 1], p) <= 0.0 {
                hull.pop();
            }
            hull.push(p);
        }
        hull.pop();
        if pass == 0 {
            ring.reverse();
        }
    }
    (hull.len() >= 3).then(|| hull.into_iter().map(|p| plane.map(p)).collect())
}

/// Meshes the inside of `domain` (map coordinates, open or closed ring). Manholes, dividers and
/// storage units in the area become vertices coupled to their node.
pub fn generate(
    m: &SwmmModel,
    domain: &[Point2],
    terrain: &Terrain<'_>,
    crs: &Crs,
    o: &MeshOptions,
    job: &Job,
) -> Result<Generated, MeshError> {
    for (ok, what) in [
        (o.cell_m > 0.0 && o.cell_m.is_finite(), "a triangle size above 0 m"),
        (o.manning_n > 0.0 && o.manning_n.is_finite(), "a Manning's n above 0"),
        (o.discharge_coeff >= 0.0 && o.opening_m2 >= 0.0, "a discharge coefficient and opening area of 0 or more"),
    ] {
        if !ok {
            return Err(MeshError::Option(what));
        }
    }
    let h = o.cell_m;
    if domain.iter().any(|p| !p.is_finite()) {
        return Err(MeshError::Domain("The boundary has a point without coordinates".into()));
    }
    let bounds = BBox::from_points(domain.iter().copied()).filter(|b| b.width() > 0.0 && b.height() > 0.0);
    let bounds = bounds.ok_or_else(|| MeshError::Domain("Draw a boundary with at least three corners".into()))?;
    let plane = Plane::new(crs, bounds)?;
    let ring = outline(domain.iter().map(|p| plane.metres(*p)).collect(), h, &plane)?;
    let area = polygon_area(&ring);
    let estimate = area / (UNIT_TRIANGLE * h * h);
    if estimate < 4.0 {
        return Err(MeshError::Domain(format!("The area of {area:.0} m² is too small for triangles of {h} m; use smaller ones")));
    }
    if estimate > o.max_triangles as f64 {
        let cell_m = (area / (UNIT_TRIANGLE * o.max_triangles as f64)).sqrt() * 1.01;
        return Err(MeshError::TooFine { estimate: estimate as usize, limit: o.max_triangles, cell_m });
    }

    // Boundary pieces no longer than h; free points keep half that distance, so that the circle
    // over each piece is empty and the piece is an edge of the mesh.
    let mut points: Vec<Point2> = Vec::new();
    for (i, &a) in ring.iter().enumerate() {
        let b = ring[(i + 1) % ring.len()];
        let n = (a.distance(b) / h).ceil().max(1.0) as usize;
        points.extend((0..n).map(|k| a.lerp(b, k as f64 / n as f64)));
    }
    let border = points.len();
    let next = |i: usize| (i + 1) % border;
    let middles: Vec<Point2> = (0..border).map(|i| points[i].lerp(points[next(i)], 0.5)).collect();
    let edges = Buckets::new(&middles, h);
    let clearance = |p: Point2, within: f64, points: &[Point2]| {
        let hit = edges.near(p, within + h / 2.0).any(|i| p.distance(project_on_segment(p, points[i], points[next(i)]).0) < within);
        !hit
    };

    let mut outside = Vec::new();
    let mut nodes: Vec<(&str, Point2)> = Vec::new();
    for n in m.nodes().filter(|n| n.kind != SwmmElementKind::Outfall) {
        let p = plane.metres(n.pos);
        if p.is_finite() && point_in_polygon(p, &ring) { nodes.push((n.id, p)) } else { outside.push(n.id.to_owned()) }
    }
    let positions: Vec<Point2> = nodes.iter().map(|n| n.1).collect();
    let near_node = Buckets::new(&positions, h);
    for (i, &p) in positions.iter().enumerate() {
        // Manholes side by side share a vertex; one at the edge uses the nearest vertex.
        let first = !near_node.near(p, 0.3 * h).any(|j| j < i);
        if first && clearance(p, 0.3 * h, &points[..border]) {
            points.push(p);
        }
    }
    let own = points[border..].to_vec();
    let fixed = Buckets::new(&own, h);
    let b = BBox::from_points(ring.iter().copied()).unwrap_or(BBox::new(0.0, 0.0, 0.0, 0.0));
    let row_height = h * 3f64.sqrt() / 2.0;
    let rows = (b.height() / row_height).ceil() as usize;
    let mut free: Vec<Point2> = Vec::new();
    for r in 0..=rows {
        let y = b.min_y + row_height * (r as f64 + 0.5);
        let mut cuts: Vec<f64> = (0..ring.len())
            .filter_map(|i| {
                let (p, q) = (ring[i], ring[(i + 1) % ring.len()]);
                ((p.y > y) != (q.y > y)).then(|| p.x + (y - p.y) / (q.y - p.y) * (q.x - p.x))
            })
            .collect();
        cuts.sort_by(f64::total_cmp);
        let shift = if r % 2 == 0 { 0.25 } else { 0.75 };
        let start = free.len();
        for span in cuts.as_chunks::<2>().0 {
            let first = ((span[0] - b.min_x) / h - shift).ceil() as i64;
            let last = ((span[1] - b.min_x) / h - shift).floor() as i64;
            for i in first..=last {
                let p = Point2::new(b.min_x + (i as f64 + shift) * h, y);
                if clearance(p, 0.55 * h, &points[..border]) && fixed.near(p, 0.6 * h).next().is_none() {
                    free.push(p);
                }
            }
        }
        // Rows alternate in direction, so that every point is close to the one before.
        if r % 2 == 1 {
            free[start..].reverse();
        }
    }
    points.extend(free);
    job.set_progress(0.1);

    let mut tin = Tin::new(b);
    let total = points.len();
    let mut ids = Vec::with_capacity(total);
    for (i, &p) in points.iter().enumerate() {
        if i % 1000 == 0 {
            if job.is_cancelled() {
                return Err(MeshError::Cancelled);
            }
            job.set_progress(0.1 + 0.6 * i as f64 / total as f64);
        }
        let at = |p: Point2| {
            let p = plane.map(p);
            MeshError::Boundary { x: p.x, y: p.y }
        };
        ids.push(tin.insert(p).ok_or_else(|| at(p))?);
    }
    let mut fences = HashSet::with_capacity(border);
    for i in 0..border {
        let (a, b) = (ids[i], ids[next(i)]);
        if a != b {
            if !tin.constrain(a, b) {
                let p = plane.map(points[i]);
                return Err(MeshError::Boundary { x: p.x, y: p.y });
            }
            fences.insert((a.min(b), a.max(b)));
        }
    }
    tin.improve(&fences);
    let kept = tin.inside(&fences);
    job.set_progress(0.8);

    let mut place: HashMap<usize, usize> = HashMap::new();
    let mut local: Vec<Point2> = Vec::new();
    let mut triangles = Vec::with_capacity(kept.len());
    let mut min_angle = 180.0f64;
    for t in kept {
        let v = tin.v[t].map(|i| {
            *place.entry(i).or_insert_with(|| {
                local.push(tin.p[i]);
                local.len() - 1
            })
        });
        let angle = smallest_angle(v.map(|i| local[i]));
        if angle.is_nan() || angle <= 0.0 {
            let p = plane.map(local[v[0]]);
            return Err(MeshError::Boundary { x: p.x, y: p.y });
        }
        min_angle = min_angle.min(angle);
        triangles.push(MeshTriangle { v, manning_n: o.manning_n, tag: String::new() });
    }
    let meshed: f64 = triangles.iter().map(|t| cross(local[t.v[0]], local[t.v[1]], local[t.v[2]]) / 2.0).sum();
    if triangles.is_empty() || (meshed - area).abs() > 1e-6 * area {
        let p = plane.map(ring[0]);
        return Err(MeshError::Boundary { x: p.x, y: p.y });
    }

    let map: Vec<Point2> = local.iter().map(|p| plane.map(*p)).collect();
    let (levels, notes) = elevations(m, terrain, &plane, &local, &map)?;
    let vertices = map.iter().zip(levels).map(|(p, z)| MeshVertex { x: p.x, y: p.y, z, tag: String::new() }).collect();
    let k = m.options.flow_units.meters_per_length();
    let finder = Buckets::new(&local, h);
    let couplings = nodes
        .iter()
        .filter_map(|(id, p)| {
            Some(MeshCoupling {
                target: MeshTarget::Vertex(finder.nearest(*p, 1).first()?.0),
                node: (*id).to_owned(),
                discharge_coeff: o.discharge_coeff,
                area: o.opening_m2 / (k * k),
            })
        })
        .collect();
    job.set_progress(1.0);
    Ok(Generated { mesh: SurfaceMesh { vertices, triangles, couplings }, area_m2: area, min_angle_deg: min_angle, outside, notes })
}

fn smallest_angle(p: [Point2; 3]) -> f64 {
    (0..3)
        .map(|i| {
            let (a, b, c) = (p[i], p[(i + 1) % 3], p[(i + 2) % 3]);
            cross(a, b, c).atan2((b.x - a.x) * (c.x - a.x) + (b.y - a.y) * (c.y - a.y)).to_degrees()
        })
        .fold(f64::INFINITY, f64::min)
}

/// Counter-clockwise simple ring without details far below the triangle size.
fn outline(mut ring: Vec<Point2>, h: f64, plane: &Plane) -> Result<Vec<Point2>, MeshError> {
    ring.dedup_by(|a, b| a.distance(*b) < 1e-3 * h);
    while ring.len() > 1 && ring[0].distance(ring[ring.len() - 1]) < 1e-3 * h {
        ring.pop();
    }
    if ring.len() < 3 {
        return Err(MeshError::Domain("Draw a boundary with at least three corners".into()));
    }
    if polygon_signed_area(&ring) < 0.0 {
        ring.reverse();
    }
    // Douglas-Peucker between the first corner and the one farthest from it.
    let far = (1..ring.len()).max_by(|&a, &b| ring[0].distance(ring[a]).total_cmp(&ring[0].distance(ring[b]))).unwrap_or(1);
    let n = ring.len();
    let mut keep = vec![false; n + 1];
    (keep[0], keep[far], keep[n]) = (true, true, true);
    let mut open = vec![(0, far), (far, n)];
    while let Some((a, b)) = open.pop() {
        let worst = (a + 1..b)
            .map(|i| (i, ring[i].distance(project_on_segment(ring[i], ring[a], ring[b % n]).0)))
            .max_by(|x, y| x.1.total_cmp(&y.1));
        if let Some((i, _)) = worst.filter(|w| w.1 > 0.05 * h) {
            keep[i] = true;
            open.extend([(a, i), (i, b)]);
        }
    }
    let simple: Vec<Point2> = (0..n).filter(|&i| keep[i]).map(|i| ring[i]).collect();
    if simple.len() >= 3 && self_crossing(&simple).is_none() {
        return Ok(simple);
    }
    match self_crossing(&ring) {
        None => Ok(ring),
        Some(p) => {
            let p = plane.map(p);
            Err(MeshError::Domain(format!("The boundary crosses itself near {:.1}, {:.1}; correct it", p.x, p.y)))
        }
    }
}

/// A point where the ring touches or crosses itself.
fn self_crossing(ring: &[Point2]) -> Option<Point2> {
    let n = ring.len();
    let side = |i: usize| (ring[i], ring[(i + 1) % n]);
    let boxes: Vec<BBox> = (0..n).filter_map(|i| BBox::from_points([side(i).0, side(i).1])).collect();
    for i in 0..n {
        for j in i + 2..n {
            if (i == 0 && j == n - 1) || !boxes[i].intersects(boxes[j]) {
                continue;
            }
            let ((a, b), (c, d)) = (side(i), side(j));
            if let Some((p, ..)) = segment_intersection(a, b, c, d) {
                return Some(p);
            }
            // Collinear sides that overlap have no single intersection.
            if [c, d].into_iter().any(|p| p.distance(project_on_segment(p, a, b).0) <= 1e-9 * a.distance(b)) {
                return Some(c);
            }
        }
        // A side that turns straight back over the one before it.
        let ((a, b), (_, d)) = (side(i), side((i + 1) % n));
        let (u, v) = (Point2::new(b.x - a.x, b.y - a.y), Point2::new(d.x - b.x, d.y - b.y));
        if u.x * v.x + u.y * v.y < 0.0 && (u.x * v.y - u.y * v.x).abs() <= 1e-12 * a.distance(b) * b.distance(d) {
            return Some(b);
        }
    }
    None
}

/// Elevation of every vertex in the model's length unit.
fn elevations(
    m: &SwmmModel,
    terrain: &Terrain<'_>,
    plane: &Plane,
    local: &[Point2],
    map: &[Point2],
) -> Result<(Vec<f64>, Vec<String>), MeshError> {
    let data: Vec<(Point2, f64)> = match terrain {
        Terrain::Model(f) => {
            let z: Vec<Option<f64>> = map.iter().map(|p| f(*p).filter(|z| z.is_finite())).collect();
            let missing = z.iter().filter(|z| z.is_none()).count();
            if missing > 0 {
                return Err(MeshError::Uncovered { missing, total: z.len() });
            }
            return Ok((z.into_iter().flatten().collect(), Vec::new()));
        }
        Terrain::Points(points) => points.to_vec(),
        Terrain::Nodes => m.nodes().filter_map(|n| Some((n.pos, n.ground.raw.or(n.ground.design).or(n.rim())?))).collect(),
    };
    let data: Vec<(Point2, f64)> = data.into_iter().filter(|(p, z)| p.is_finite() && z.is_finite()).map(|(p, z)| (plane.metres(p), z)).collect();
    if data.len() < 3 {
        return Err(MeshError::NoTerrain(data.len()));
    }
    let positions: Vec<Point2> = data.iter().map(|d| d.0).collect();
    let b = BBox::from_points(positions.iter().copied()).map(BBox::non_degenerate).ok_or(MeshError::Scale)?;
    let finder = Buckets::new(&positions, (b.width() * b.height() / data.len() as f64).sqrt() * 1.5);
    let mut farthest = 0.0f64;
    let z = local
        .iter()
        .map(|&p| {
            // Inverse distance squared over the eight nearest levels; exact at a level.
            let near = finder.nearest(p, 8);
            let d0 = near.first().map_or(0.0, |n| n.1);
            farthest = farthest.max(d0);
            if d0 < 1e-6 {
                return near.first().map_or(f64::NAN, |n| data[n.0].1);
            }
            let (sum, weight) = near.iter().fold((0.0, 0.0), |(s, w), &(i, d)| (s + data[i].1 / (d * d), w + 1.0 / (d * d)));
            sum / weight
        })
        .collect();
    let what = if matches!(terrain, Terrain::Nodes) { "node ground levels" } else { "survey points" };
    let note = format!("Terrain interpolated from {} {what}; the farthest mesh point is {farthest:.0} m from one", data.len());
    Ok((z, vec![note]))
}

/// Points hashed by square cells.
struct Buckets<'a> {
    points: &'a [Point2],
    size: f64,
    cells: HashMap<(i64, i64), Vec<usize>>,
    extent: f64,
}

impl<'a> Buckets<'a> {
    fn new(points: &'a [Point2], size: f64) -> Self {
        let mut cells: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
        for (i, p) in points.iter().enumerate() {
            cells.entry(((p.x / size).floor() as i64, (p.y / size).floor() as i64)).or_default().push(i);
        }
        let extent = BBox::from_points(points.iter().copied()).map_or(0.0, |b| b.width().hypot(b.height()));
        Self { points, size, cells, extent }
    }

    fn near(&self, p: Point2, r: f64) -> impl Iterator<Item = usize> + '_ {
        let cell = |v: f64| (v / self.size).floor() as i64;
        let (x0, x1, y0, y1) = (cell(p.x - r), cell(p.x + r), cell(p.y - r), cell(p.y + r));
        (x0..=x1)
            .flat_map(move |x| (y0..=y1).map(move |y| (x, y)))
            .filter_map(|c| self.cells.get(&c))
            .flatten()
            .copied()
            .filter(move |&i| self.points[i].distance(p) < r)
    }

    /// The `k` nearest points with their distances, nearest first.
    fn nearest(&self, p: Point2, k: usize) -> Vec<(usize, f64)> {
        let sort = |mut v: Vec<(usize, f64)>| {
            v.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
            v.truncate(k);
            v
        };
        let mut r = self.size;
        while r < 16.0 * self.size && r < self.extent {
            let found: Vec<(usize, f64)> = self.near(p, r).map(|i| (i, self.points[i].distance(p))).collect();
            if found.len() >= k {
                return sort(found);
            }
            r *= 2.0;
        }
        sort(self.points.iter().enumerate().map(|(i, q)| (i, q.distance(p))).collect())
    }
}

/// Triangles between scattered points, for a surface through values known there. Outer triangles that bridge more than
/// `gap` are left out, so that the surface follows the outline of the points. Of points at the same place the first is
/// used.
pub fn triangulate(points: &[Point2], gap: f64) -> Vec<[usize; 3]> {
    let usable = || points.iter().copied().enumerate().filter(|(_, p)| p.is_finite());
    let Some(b) = BBox::from_points(usable().map(|(_, p)| p)).filter(|b| b.width().max(b.height()) > 0.0) else {
        return Vec::new();
    };
    let mut tin = Tin::new(b);
    let mut source = vec![NONE; OUTER];
    for (i, p) in usable() {
        tin.insert(p);
        if tin.p.len() > source.len() {
            source.push(i);
        }
    }
    let inner = |t: usize| {
        let [a, b, c] = tin.corners(t);
        tin.v[t].iter().all(|i| *i >= OUTER) && turn(a, b, c) > 0.0
    };
    let mut keep: Vec<bool> = (0..tin.v.len()).map(inner).collect();
    let mut open: Vec<usize> = (0..tin.v.len()).collect();
    while let Some(t) = open.pop() {
        if !keep[t] {
            continue;
        }
        let c = tin.corners(t);
        let is_outer = |n: usize| n == NONE || !keep[n];
        if (0..3).any(|i| is_outer(tin.n[t][i]) && c[(i + 1) % 3].distance(c[(i + 2) % 3]) > gap) {
            keep[t] = false;
            open.extend(tin.n[t].iter().filter(|n| **n != NONE));
        }
    }
    (0..tin.v.len()).filter(|t| keep[*t]).map(|t| tin.v[t].map(|i| source[i])).collect()
}

const NONE: usize = usize::MAX;
/// Corners of the surrounding square, the first vertices of a [`Tin`].
const OUTER: usize = 4;

/// Triangulation with neighbour links: `n[t][i]` is the triangle across the edge opposite `v[t][i]`.
struct Tin {
    p: Vec<Point2>,
    v: Vec<[usize; 3]>,
    n: Vec<[usize; 3]>,
    /// One triangle at each vertex.
    at: Vec<usize>,
    last: usize,
}

/// Orientation of three points, 0 when it is within rounding.
fn turn(a: Point2, b: Point2, c: Point2) -> f64 {
    let (l, r) = ((b.x - a.x) * (c.y - a.y), (b.y - a.y) * (c.x - a.x));
    if (l - r).abs() <= 1e-14 * (l.abs() + r.abs()) { 0.0 } else { l - r }
}

/// Whether `d` lies clearly inside the circle through the counter-clockwise `a`, `b`, `c`.
fn in_circle(a: Point2, b: Point2, c: Point2, d: Point2) -> bool {
    let [a, b, c] = [a, b, c].map(|p| Point2::new(p.x - d.x, p.y - d.y));
    let sq = |p: Point2| p.x * p.x + p.y * p.y;
    let term = |p: Point2, q: Point2, r: Point2| (sq(p) * (q.x * r.y - r.x * q.y), sq(p) * ((q.x * r.y).abs() + (r.x * q.y).abs()));
    let t = [term(a, b, c), term(b, c, a), term(c, a, b)];
    t.iter().map(|t| t.0).sum::<f64>() > 1e-14 * t.iter().map(|t| t.1).sum::<f64>()
}

impl Tin {
    fn new(b: BBox) -> Self {
        let (c, r) = (b.center(), 20.0 * b.width().max(b.height()));
        let p = [(-r, -r), (r, -r), (r, r), (-r, r)].map(|(x, y)| Point2::new(c.x + x, c.y + y)).to_vec();
        Self { p, v: vec![[0, 1, 2], [0, 2, 3]], n: vec![[NONE, 1, NONE], [NONE, NONE, 0]], at: vec![0, 0, 0, 1], last: 0 }
    }

    fn corners(&self, t: usize) -> [Point2; 3] {
        self.v[t].map(|i| self.p[i])
    }

    /// Walks towards `p`; `None` when it lies outside the surrounding square.
    fn locate(&self, p: Point2) -> Option<usize> {
        let mut t = self.last;
        for _ in 0..self.v.len() + 3 {
            let c = self.corners(t);
            match (0..3).find(|&i| turn(c[(i + 1) % 3], c[(i + 2) % 3], p) < 0.0) {
                None => return Some(t),
                Some(i) if self.n[t][i] == NONE => return None,
                Some(i) => t = self.n[t][i],
            }
        }
        (0..self.v.len()).find(|&t| {
            let c = self.corners(t);
            (0..3).all(|i| turn(c[(i + 1) % 3], c[(i + 2) % 3], p) >= 0.0)
        })
    }

    fn set(&mut self, t: usize, v: [usize; 3], n: [usize; 3]) {
        (self.v[t], self.n[t]) = (v, n);
        for i in v {
            self.at[i] = t;
        }
    }

    fn relink(&mut self, t: usize, from: usize, to: usize) {
        if t != NONE {
            for n in &mut self.n[t] {
                if *n == from {
                    *n = to;
                    return;
                }
            }
        }
    }

    /// Adds a point and returns its index, or that of a vertex already there.
    fn insert(&mut self, p: Point2) -> Option<usize> {
        let t = self.locate(p)?;
        if let Some(&i) = self.v[t].iter().find(|&&i| self.p[i].distance(p) == 0.0) {
            return Some(i);
        }
        let ([a, b, c], [na, nb, nc]) = (self.v[t], self.n[t]);
        let i = self.p.len();
        self.p.push(p);
        self.at.push(t);
        let (t1, t2) = (self.v.len(), self.v.len() + 1);
        self.v.extend([[0; 3]; 2]);
        self.n.extend([[NONE; 3]; 2]);
        self.set(t, [i, b, c], [na, t1, t2]);
        self.set(t1, [i, c, a], [nb, t2, t]);
        self.set(t2, [i, a, b], [nc, t, t1]);
        self.relink(nb, t, t1);
        self.relink(nc, t, t2);
        self.last = t;
        // A point on an edge leaves a flat triangle, which the flip across that edge removes.
        let mut open = vec![t, t1, t2];
        while let Some(t) = open.pop() {
            if let Some(u) = self.legalise(t, 0) {
                open.extend([t, u]);
            }
        }
        Some(i)
    }

    /// Flips the edge opposite corner `i` when the neighbour's far vertex lies in the circle.
    fn legalise(&mut self, t: usize, i: usize) -> Option<usize> {
        let u = self.n[t][i];
        if u == NONE {
            return None;
        }
        let j = self.n[u].iter().position(|&x| x == t)?;
        let [a, b, c] = self.corners(t);
        let flat = turn(a, b, c) <= 0.0;
        (flat || in_circle(a, b, c, self.p[self.v[u][j]])).then(|| self.flip(t, i))?
    }

    /// Swaps the diagonal of the two triangles at the edge opposite corner `i` of `t`. Afterwards
    /// `t` = (apex, b, far) and the returned neighbour = (apex, far, c). `None` when not convex.
    fn flip(&mut self, t: usize, i: usize) -> Option<usize> {
        let u = self.n[t][i];
        if u == NONE {
            return None;
        }
        let j = self.n[u].iter().position(|&x| x == t)?;
        let (a, b, c) = (self.v[t][i], self.v[t][(i + 1) % 3], self.v[t][(i + 2) % 3]);
        let d = self.v[u][j];
        if turn(self.p[a], self.p[b], self.p[d]) <= 0.0 || turn(self.p[a], self.p[d], self.p[c]) <= 0.0 {
            return None;
        }
        let (tb, tc) = (self.n[t][(i + 1) % 3], self.n[t][(i + 2) % 3]);
        let (uc, ub) = (self.n[u][(j + 1) % 3], self.n[u][(j + 2) % 3]);
        self.set(t, [a, b, d], [uc, u, tc]);
        self.set(u, [a, d, c], [ub, tb, t]);
        self.relink(uc, u, t);
        self.relink(tb, t, u);
        Some(u)
    }

    /// Triangles around a vertex with the vertex' corner number.
    fn around(&self, a: usize) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        let mut t = self.at[a];
        while t != NONE && out.first().is_none_or(|f: &(usize, usize)| f.0 != t) && out.len() <= self.v.len() {
            let Some(i) = self.v[t].iter().position(|&x| x == a) else { break };
            out.push((t, i));
            t = self.n[t][(i + 1) % 3];
        }
        out
    }

    /// Triangle and corner opposite the edge `a`-`b`.
    fn edge(&self, a: usize, b: usize) -> Option<(usize, usize)> {
        self.around(a).into_iter().find_map(|(t, i)| {
            (1..3).find(|k| self.v[t][(i + k) % 3] == b).map(|k| (t, (i + 3 - k) % 3))
        })
    }

    /// Edges crossed by the line from vertex `a` to `b`; `None` when it runs through a vertex.
    fn crossings(&self, a: usize, b: usize) -> Option<VecDeque<(usize, usize)>> {
        let (pa, pb) = (self.p[a], self.p[b]);
        let mut out = VecDeque::new();
        let fan = self.around(a);
        if fan.iter().any(|&(t, _)| self.v[t].contains(&b)) {
            return Some(out);
        }
        let (mut t, i) = fan.into_iter().find(|&(t, i)| {
            let (r, l) = (self.v[t][(i + 1) % 3], self.v[t][(i + 2) % 3]);
            turn(pa, self.p[r], pb) > 0.0 && turn(pa, pb, self.p[l]) > 0.0
        })?;
        let (mut right, mut left) = (self.v[t][(i + 1) % 3], self.v[t][(i + 2) % 3]);
        let mut across = self.n[t][i];
        while out.len() <= self.v.len() {
            out.push_back((right, left));
            let j = self.n.get(across)?.iter().position(|&x| x == t)?;
            t = across;
            let d = self.v[t][j];
            if d == b {
                return Some(out);
            }
            let s = turn(pa, pb, self.p[d]);
            let replaced = if s > 0.0 { std::mem::replace(&mut left, d) } else { std::mem::replace(&mut right, d) };
            let k = self.v[t].iter().position(|&x| x == replaced)?;
            if s == 0.0 {
                return None;
            }
            across = self.n[t][k];
        }
        None
    }

    /// Makes `a`-`b` an edge by flipping the edges in its way.
    fn constrain(&mut self, a: usize, b: usize) -> bool {
        let Some(mut crossed) = self.crossings(a, b) else { return false };
        let (pa, pb) = (self.p[a], self.p[b]);
        let mut budget = 100 + 10 * crossed.len() * crossed.len();
        while let Some((p, q)) = crossed.pop_front() {
            if budget == 0 {
                return false;
            }
            budget -= 1;
            let Some((t, i)) = self.edge(p, q) else { return false };
            if self.flip(t, i).is_none() {
                crossed.push_back((p, q));
                continue;
            }
            let (c, d) = (self.v[t][0], self.v[t][2]);
            if ![c, d].contains(&a) && ![c, d].contains(&b) && turn(pa, pb, self.p[c]) * turn(pa, pb, self.p[d]) < 0.0 {
                crossed.push_back((c, d));
            }
        }
        self.edge(a, b).is_some()
    }

    /// Restores the Delaunay property everywhere except across the given edges.
    fn improve(&mut self, fences: &HashSet<(usize, usize)>) {
        let mut open: Vec<usize> = (0..self.v.len()).collect();
        let mut budget = 50 * self.v.len();
        while let Some(t) = open.pop() {
            for i in 0..3 {
                let (a, b) = (self.v[t][(i + 1) % 3], self.v[t][(i + 2) % 3]);
                if fences.contains(&(a.min(b), a.max(b))) {
                    continue;
                }
                if let Some(u) = self.legalise(t, i) {
                    open.extend([t, u]);
                    break;
                }
            }
            budget -= 1;
            if budget == 0 {
                return;
            }
        }
    }

    /// Triangles that cannot be reached from the surrounding square without crossing a fence.
    fn inside(&self, fences: &HashSet<(usize, usize)>) -> Vec<usize> {
        let mut out = vec![false; self.v.len()];
        let mut open: Vec<usize> = (0..self.v.len()).filter(|&t| self.v[t].iter().any(|&i| i < OUTER)).collect();
        for &t in &open {
            out[t] = true;
        }
        while let Some(t) = open.pop() {
            for i in 0..3 {
                let (a, b, u) = (self.v[t][(i + 1) % 3], self.v[t][(i + 2) % 3], self.n[t][i]);
                if u != NONE && !out[u] && !fences.contains(&(a.min(b), a.max(b))) {
                    out[u] = true;
                    open.push(u);
                }
            }
        }
        (0..self.v.len()).filter(|&t| !out[t]).collect()
    }
}
