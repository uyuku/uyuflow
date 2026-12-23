//! Finds the network in loose points and lines: joins line ends, splits lines at T-junctions and
//! drops lines drawn twice.

use std::collections::{HashMap, HashSet};

use super::build::{BuildOptions, ZMeaning};
use super::fields::{Attrs, Field, Role, Units};
use super::{GisError, ImportReport, Result};
use crate::cancel::Job;
use crate::geo::crs::{Crs, meters_per_degree};
use crate::geometry::{BBox, Point2, distance_to_polyline, polyline_length, project_on_segment};

#[derive(Debug, Clone, Default)]
pub(crate) struct RawNode {
    pub role: Option<Role>,
    /// Empty for anonymous symbols, which may be merged with a neighbour.
    pub name: String,
    pub at: Point2,
    /// Metres.
    pub z: Option<f64>,
    pub attrs: Attrs,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Vertex {
    pub p: Point2,
    /// Metres.
    pub z: Option<f64>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct RawLink {
    pub role: Option<Role>,
    pub name: String,
    pub path: Vec<Vertex>,
    pub attrs: Attrs,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct RawArea {
    pub name: String,
    pub ring: Vec<Point2>,
    pub attrs: Attrs,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct RawNetwork {
    pub nodes: Vec<RawNode>,
    pub links: Vec<RawLink>,
    pub areas: Vec<RawArea>,
    /// Units of the attributes; `None` = the file does not say.
    pub units: Option<Units>,
    /// File name, for the title and the elevation records.
    pub source: String,
}

impl RawNetwork {
    /// Brings all attributes to the project's units.
    pub(super) fn adopt_units(&mut self, to: &Units, rep: &mut ImportReport) {
        let mut all = self
            .nodes
            .iter_mut()
            .map(|n| &mut n.attrs)
            .chain(self.links.iter_mut().map(|l| &mut l.attrs))
            .chain(self.areas.iter_mut().map(|a| &mut a.attrs));
        if let Some(from) = &self.units {
            all.for_each(|a| a.convert(from, to));
        } else if all.any(|a| a.has_dimensions(to)) {
            let (len, bore) = (
                to.flow.length_label(),
                if to.headloss.is_some() { to.flow.diameter_label() } else { to.flow.length_label() },
            );
            rep.warnings.push(format!(
                "The file does not state its units. Its values were read as project units: lengths in {len}, diameters in {bore}, flows in {}.",
                to.flow.label()
            ));
        }
    }

    /// Refuses coordinates that cannot belong to the chosen system, such as a drawing with a local
    /// origin placed in a UTM zone.
    pub(super) fn check_fits(&self, crs: Option<&Crs>) -> Result<()> {
        let Some(crs) = crs else { return Ok(()) };
        // Metres from the central meridian; a zone is at most 334 km wide on each side.
        const MAX_OFFSET: f64 = 450_000.0;
        let fits = |p: Point2| match crs {
            Crs::Utm { .. } => (p.x - 500_000.0).abs() < MAX_OFFSET && (-10_000.0..=10_100_000.0).contains(&p.y),
            Crs::TransverseMercator { false_easting, .. } => {
                (p.x - false_easting).abs() < MAX_OFFSET && crs.to_geo(p).is_valid()
            }
            Crs::Wgs84 | Crs::WebMercator | Crs::Local { .. } => crs.to_geo(p).is_valid(),
        };
        let points = self
            .nodes
            .iter()
            .map(|n| n.at)
            .chain(self.links.iter().flat_map(|l| l.path.iter().map(|v| v.p)))
            .chain(self.areas.iter().flat_map(|a| a.ring.iter().copied()));
        let (mut bad, mut total, mut example) = (0usize, 0usize, None);
        for p in points.filter(|p| sane(*p)) {
            total += 1;
            if !fits(p) {
                bad += 1;
                example.get_or_insert(p);
            }
        }
        match example {
            // Single strays are drawing damage; the rest of the file decides.
            Some(p) if bad * 10 > total => Err(GisError::CrsMismatch(format!(
                "The coordinates, for example {}, {}, do not fit {}. Choose the coordinate system of the drawing, \
                 or import it as local coordinates.",
                crate::util::fmt_trim(p.x, 3),
                crate::util::fmt_trim(p.y, 3),
                crs.display_name()
            ))),
            _ => Ok(()),
        }
    }
}

/// Coordinates beyond this are damage, not geography.
const MAX_COORD: f64 = 1e10;

pub(crate) fn sane(p: Point2) -> bool {
    p.x.abs() <= MAX_COORD && p.y.abs() <= MAX_COORD
}

/// Map coordinates to local metres, for tolerances and lengths.
pub(crate) struct Frame<'a> {
    crs: Option<&'a Crs>,
    origin: Point2,
    scale: Point2,
}

impl<'a> Frame<'a> {
    pub fn new(crs: Option<&'a Crs>, meters_per_map_unit: f64, origin: Point2) -> Self {
        let scale = match crs {
            Some(c @ Crs::Wgs84) => {
                let (lat, lon) = meters_per_degree(c.to_geo(origin).lat);
                Point2::new(lon, lat)
            }
            Some(c @ Crs::WebMercator) => {
                let k = c.to_geo(origin).lat.to_radians().cos();
                Point2::new(k, k)
            }
            Some(Crs::Local { meters_per_unit, .. }) => Point2::new(*meters_per_unit, *meters_per_unit),
            Some(Crs::Utm { .. } | Crs::TransverseMercator { .. }) => Point2::new(1.0, 1.0),
            None => Point2::new(meters_per_map_unit, meters_per_map_unit),
        };
        Self { crs, origin, scale }
    }

    pub fn metric(&self, p: Point2) -> Point2 {
        Point2::new((p.x - self.origin.x) * self.scale.x, (p.y - self.origin.y) * self.scale.y)
    }

    pub fn length_m(&self, line: &[Point2]) -> f64 {
        match self.crs {
            // Degrees and Web Mercator metres change their length with latitude.
            Some(c @ (Crs::Wgs84 | Crs::WebMercator)) => line
                .windows(2)
                .map(|w| {
                    let (a, b) = (c.to_geo(w[0]), c.to_geo(w[1]));
                    let (lat, lon) = meters_per_degree((a.lat + b.lat) / 2.0);
                    ((b.lat - a.lat) * lat).hypot((b.lon - a.lon) * lon)
                })
                .sum(),
            _ => polyline_length(line) * self.scale.x,
        }
    }
}

/// Spatial hash over points; indices are insertion order.
pub(crate) struct PointGrid {
    cell: f64,
    cells: HashMap<(i64, i64), Vec<u32>>,
    points: Vec<Point2>,
}

impl PointGrid {
    /// Cell size suited to the given points. The extent ignores the outer 5 % on each side, so one
    /// stray point far away does not put the whole network into a single cell.
    pub fn sized_for(points: &[Point2], min_cell: f64) -> Self {
        let span = |f: fn(&Point2) -> f64| {
            let mut v: Vec<f64> = points.iter().map(f).collect();
            v.sort_by(f64::total_cmp);
            let k = v.len() / 20;
            if v.is_empty() { 0.0 } else { v[v.len() - 1 - k] - v[k] }
        };
        let (w, h, n) = (span(|p| p.x), span(|p| p.y), points.len().max(1) as f64);
        let cell = (w * h / n).sqrt().max(w.max(h) / n).max(min_cell).max(1e-6);
        Self { cell, cells: HashMap::new(), points: Vec::with_capacity(points.len()) }
    }

    fn key(&self, p: Point2) -> (i64, i64) {
        ((p.x / self.cell).floor() as i64, (p.y / self.cell).floor() as i64)
    }

    pub fn insert(&mut self, p: Point2) -> usize {
        let i = self.points.len();
        self.cells.entry(self.key(p)).or_default().push(i as u32);
        self.points.push(p);
        i
    }

    /// Indices of the points in the cells touched by `b` (a superset of the points inside).
    pub fn near(&self, b: BBox) -> Vec<usize> {
        let (x0, y0) = self.key(Point2::new(b.min_x, b.min_y));
        let (x1, y1) = self.key(Point2::new(b.max_x, b.max_y));
        let count = (x1 as f64 - x0 as f64 + 1.0) * (y1 as f64 - y0 as f64 + 1.0);
        let mut out = Vec::new();
        if count > self.cells.len() as f64 {
            for (k, v) in &self.cells {
                if (x0..=x1).contains(&k.0) && (y0..=y1).contains(&k.1) {
                    out.extend(v.iter().map(|&i| i as usize));
                }
            }
        } else {
            for x in x0..=x1 {
                for y in y0..=y1 {
                    out.extend(self.cells.get(&(x, y)).into_iter().flatten().map(|&i| i as usize));
                }
            }
        }
        out.sort_unstable();
        out
    }

    /// Closest point within `radius`; the earliest one on a tie.
    pub fn nearest(&self, p: Point2, radius: f64) -> Option<(usize, f64)> {
        self.near(BBox::new(p.x, p.y, p.x, p.y).expanded(radius))
            .into_iter()
            .map(|i| (i, self.points[i].distance(p)))
            .filter(|(_, d)| *d <= radius)
            .min_by(|a, b| a.1.total_cmp(&b.1))
    }

    /// Closest point at any distance.
    pub fn nearest_any(&self, p: Point2) -> Option<usize> {
        let mut r = self.cell;
        for _ in 0..8 {
            if let Some((i, _)) = self.nearest(p, r) {
                return Some(i);
            }
            r *= 2.0;
        }
        (0..self.points.len()).min_by(|&a, &b| self.points[a].distance(p).total_cmp(&self.points[b].distance(p)))
    }
}

pub(super) struct Node {
    pub at: Point2,
    pub z: Option<f64>,
    /// Index into [`RawNetwork::nodes`]; `None` for line ends without a symbol.
    pub raw: Option<usize>,
    /// ID in the base model.
    pub existing: Option<String>,
}

pub(super) struct Link {
    pub a: usize,
    pub b: usize,
    /// Vertices between the end nodes.
    pub mid: Vec<Point2>,
    /// Heights of the two ends.
    pub z: (Option<f64>, Option<f64>),
    pub raw: usize,
    pub length_m: f64,
    /// Share of the drawn line this piece covers.
    pub share: f64,
    pub first: bool,
}

pub(super) struct Assembled {
    pub nodes: Vec<Node>,
    pub links: Vec<Link>,
}

pub(super) struct Base<'a> {
    pub nodes: Vec<(&'a str, Point2)>,
    /// Start, end, vertices.
    pub links: Vec<(&'a str, &'a str, &'a [Point2])>,
    /// SWMM names are case-insensitive.
    pub fold_case: bool,
}

fn drop_repeats(path: &mut Vec<Vertex>, m: &impl Fn(Point2) -> Point2) {
    path.dedup_by(|b, a| m(a.p).distance(m(b.p)) < 1e-6);
}

pub(super) fn assemble(
    raw: &RawNetwork,
    base: &Base,
    frame: &Frame,
    o: &BuildOptions,
    z: ZMeaning,
    job: &Job,
    rep: &mut ImportReport,
) -> Result<Assembled> {
    let tol = if o.snap_tolerance_m.is_finite() { o.snap_tolerance_m.clamp(1e-6, 1e4) } else { 1.0 };
    let m = |p: Point2| frame.metric(p);

    let mut seeds: Vec<Point2> = base.nodes.iter().map(|(_, p)| m(*p)).collect();
    seeds.extend(raw.nodes.iter().map(|n| m(n.at)));
    seeds.extend(raw.links.iter().flat_map(|l| [l.path.first(), l.path.last()]).flatten().map(|v| m(v.p)));
    seeds.retain(|p| p.is_finite());
    let mut grid = PointGrid::sized_for(&seeds, tol);
    let mut nodes: Vec<Node> = Vec::with_capacity(seeds.len());
    let key = |s: &str| if base.fold_case { s.to_ascii_uppercase() } else { s.to_owned() };

    for (id, at) in base.nodes.iter().filter(|(_, p)| p.is_finite()) {
        grid.insert(m(*at));
        nodes.push(Node { at: *at, z: None, raw: None, existing: Some((*id).to_owned()) });
    }

    // Node symbols. Named nodes are distinct objects and stay apart even when close together, as
    // in a pump station; anonymous symbols within the tolerance are one node drawn twice.
    let mut by_name: HashMap<String, Option<usize>> = HashMap::new();
    let mut merged = 0;
    for (i, n) in raw.nodes.iter().enumerate() {
        if !sane(n.at) {
            rep.skip("points with impossible coordinates", 1);
            continue;
        }
        let p = m(n.at);
        let twin = if n.name.is_empty() {
            grid.nearest(p, tol)
        } else {
            grid.nearest(p, 1e-3).filter(|(j, _)| match &nodes[*j] {
                Node { existing: Some(id), .. } => key(id) == key(&n.name),
                Node { raw: Some(r), .. } => key(&raw.nodes[*r].name) == key(&n.name),
                _ => false,
            })
        };
        if let Some((j, _)) = twin {
            // A tank symbol on top of a plain node decides what the node is.
            let node = &mut nodes[j];
            let role_of = |r: Option<usize>| r.and_then(|r| raw.nodes[r].role).unwrap_or(Role::Junction);
            if node.existing.is_none() && role_of(node.raw) == Role::Junction && role_of(Some(i)) != Role::Junction {
                node.raw = Some(i);
            }
            node.z = node.z.or(n.z);
            merged += 1;
            continue;
        }
        let j = grid.insert(p);
        nodes.push(Node { at: n.at, z: n.z, raw: Some(i), existing: None });
        if !n.name.is_empty() {
            // A name used twice identifies nothing.
            by_name.entry(key(&n.name)).and_modify(|e| *e = None).or_insert(Some(j));
        }
    }
    rep.skip("node symbols on top of another node", merged);

    let mut links: Vec<Link> = Vec::with_capacity(raw.links.len());
    // Polylines already present between a pair of nodes, for duplicate detection.
    let mut pairs: HashMap<(usize, usize), Vec<Vec<Point2>>> = HashMap::new();
    if o.remove_duplicates {
        let index: HashMap<&str, usize> =
            base.nodes.iter().filter(|(_, p)| p.is_finite()).enumerate().map(|(i, (id, _))| (*id, i)).collect();
        for (a, b, v) in &base.links {
            if let (Some(&a), Some(&b)) = (index.get(a), index.get(b)) {
                let line = std::iter::once(nodes[a].at).chain(v.iter().copied()).chain([nodes[b].at]).map(m).collect();
                pairs.entry((a.min(b), a.max(b))).or_default().push(line);
            }
        }
    }

    // First pass: end nodes. `pending` keeps lines whose interior may still have to be split.
    struct Pending {
        a: usize,
        b: usize,
        path: Vec<Vertex>,
        raw: usize,
        /// End nodes were named by the file, so its topology is authoritative.
        named: bool,
    }
    let mut pending: Vec<Pending> = Vec::with_capacity(raw.links.len());
    let mut unresolved = 0;
    for (i, l) in raw.links.iter().enumerate() {
        if i % 1024 == 0 {
            if job.is_cancelled() {
                return Err(GisError::Cancelled);
            }
            job.set_progress(0.5 + 0.2 * i as f64 / raw.links.len() as f64);
        }
        let mut path: Vec<Vertex> = l.path.iter().copied().filter(|v| sane(v.p)).collect();
        if path.len() < l.path.len() {
            rep.skip("vertices with impossible coordinates", l.path.len() - path.len());
        }
        drop_repeats(&mut path, &m);
        let named = |f| l.attrs.text(f).map(|s| by_name.get(&key(&s)).copied().flatten());
        let ends = (named(Field::Start), named(Field::End));
        if let (Some(Some(a)), Some(Some(b))) = ends {
            if a == b {
                rep.skip("links that start and end at the same node", 1);
                continue;
            }
            let (pa, pb) = (m(nodes[a].at), m(nodes[b].at));
            if let (Some(f), Some(e)) = (path.first().map(|v| m(v.p)), path.last().map(|v| m(v.p)))
                && f.distance(pb) + e.distance(pa) < f.distance(pa) + e.distance(pb)
            {
                path.reverse();
            }
            // Drawn ends that miss their node stay as vertices, so the shape is not cut off.
            let far = |v: Option<&Vertex>, n: Point2| v.is_some_and(|v| m(v.p).distance(n) > tol);
            let mut full = vec![Vertex { p: nodes[a].at, z: path.first().and_then(|v| v.z) }];
            let skip_first = usize::from(!far(path.first(), pa) && !path.is_empty());
            let keep_to = path.len() - usize::from(!far(path.last(), pb) && path.len() > skip_first);
            let end_z = path.last().and_then(|v| v.z);
            full.extend_from_slice(path.get(skip_first..keep_to).unwrap_or(&[]));
            full.push(Vertex { p: nodes[b].at, z: end_z });
            pending.push(Pending { a, b, path: full, raw: i, named: true });
            continue;
        }
        if ends.0.is_some() || ends.1.is_some() {
            unresolved += 1;
        }
        if path.len() < 2 {
            rep.skip("lines without length", 1);
            continue;
        }
        let length: f64 = path.windows(2).map(|w| m(w[0].p).distance(m(w[1].p))).sum();
        let mut join = |v: Vertex, nodes: &mut Vec<Node>| {
            let p = m(v.p);
            let j = grid.nearest(p, tol).map_or_else(
                || {
                    nodes.push(Node { at: v.p, z: None, raw: None, existing: None });
                    grid.insert(p)
                },
                |(j, _)| j,
            );
            let n = &mut nodes[j];
            let has_own = n.raw.is_some_and(|r| raw.nodes[r].z.is_some());
            if n.existing.is_none() && !has_own {
                n.z = match (n.z, v.z) {
                    (Some(a), Some(b)) if z == ZMeaning::Invert => Some(a.min(b)),
                    (a, b) => a.or(b),
                };
            }
            j
        };
        let (a, b) = (join(path[0], &mut nodes), join(path[path.len() - 1], &mut nodes));
        if a != b {
            pending.push(Pending { a, b, path, raw: i, named: false });
            continue;
        }
        if length <= 4.0 * tol {
            rep.skip("lines shorter than the snap tolerance", 1);
            continue;
        }
        // A closed loop needs a second node, because no engine accepts a link from a node to itself.
        let (first, second) = cut_path(&path, length / 2.0, &m);
        let c = join(second[0], &mut nodes);
        if c == a {
            rep.skip("lines shorter than the snap tolerance", 1);
            continue;
        }
        pending.push(Pending { a, b: c, path: first, raw: i, named: false });
        pending.push(Pending { a: c, b, path: second, raw: i, named: false });
    }
    if unresolved > 0 {
        rep.warnings.push(format!(
            "{unresolved} links name end nodes that are not in the file; they were connected by position instead."
        ));
    }

    // Second pass: split at nodes on the interior, then drop duplicates.
    let mut seen_raw: HashSet<usize> = HashSet::new();
    let total = pending.len();
    let mut splits = 0;
    for (i, l) in pending.into_iter().enumerate() {
        if i % 1024 == 0 {
            if job.is_cancelled() {
                return Err(GisError::Cancelled);
            }
            job.set_progress(0.7 + 0.2 * i as f64 / total as f64);
        }
        let mut path = l.path;
        path[0].p = nodes[l.a].at;
        let last = path.len() - 1;
        path[last].p = nodes[l.b].at;
        let mut cuts: Vec<(f64, usize)> = Vec::new();
        if o.split_at_nodes && !l.named {
            let total_len: f64 = path.windows(2).map(|w| m(w[0].p).distance(m(w[1].p))).sum();
            let mut run = 0.0;
            let mut best: HashMap<usize, (f64, f64)> = HashMap::new();
            for w in path.windows(2) {
                let (p, q) = (m(w[0].p), m(w[1].p));
                let seg = p.distance(q);
                let b = BBox::new(p.x.min(q.x), p.y.min(q.y), p.x.max(q.x), p.y.max(q.y)).expanded(tol);
                for j in grid.near(b).into_iter().filter(|&j| j != l.a && j != l.b) {
                    let (foot, t) = project_on_segment(grid.points[j], p, q);
                    let d = foot.distance(grid.points[j]);
                    let s = run + t * seg;
                    if d <= tol && s > tol && s < total_len - tol && best.get(&j).is_none_or(|(bd, _)| d < *bd) {
                        best.insert(j, (d, s));
                    }
                }
                run += seg;
            }
            cuts = best.into_iter().map(|(j, (_, s))| (s, j)).collect();
            cuts.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        }
        splits += cuts.len();
        let whole = frame.length_m(&path.iter().map(|v| v.p).collect::<Vec<_>>());
        let mut start = l.a;
        let mut done = 0.0;
        let mut rest = path;
        let mut pieces: Vec<(usize, usize, Vec<Vertex>)> = Vec::with_capacity(cuts.len() + 1);
        for (s, j) in cuts {
            let (head, mut tail) = cut_path(&rest, s - done, &m);
            let mut head = head;
            let p = nodes[j].at;
            head.last_mut().expect("a cut path has two ends").p = p;
            tail[0].p = p;
            pieces.push((start, j, head));
            (start, done, rest) = (j, s, tail);
        }
        pieces.push((start, l.b, rest));
        for (a, b, path) in pieces {
            let line: Vec<Point2> = path.iter().map(|v| v.p).collect();
            let length_m = frame.length_m(&line);
            if length_m <= 0.0 || !length_m.is_finite() {
                rep.skip("lines without length", 1);
                continue;
            }
            if o.remove_duplicates && !l.named {
                let metric: Vec<Point2> = line.iter().map(|p| m(*p)).collect();
                let same = pairs.entry((a.min(b), a.max(b))).or_default();
                let close = |p: &[Point2], q: &[Point2]| p.iter().all(|v| distance_to_polyline(*v, q) <= tol);
                if same.iter().any(|other| close(other, &metric) && close(&metric, other)) {
                    rep.skip("lines drawn twice", 1);
                    continue;
                }
                same.push(metric);
            }
            let ends = (path[0].z, path[path.len() - 1].z);
            links.push(Link {
                a,
                b,
                mid: line[1..line.len() - 1].to_vec(),
                z: ends,
                raw: l.raw,
                length_m,
                share: if whole > 0.0 { (length_m / whole).min(1.0) } else { 1.0 },
                first: seen_raw.insert(l.raw),
            });
        }
    }
    if splits > 0 {
        rep.warnings
            .push(format!("{splits} T-junctions were made where a line ends on another line or a node lies on it."));
    }
    let used: HashSet<usize> = links.iter().flat_map(|l| [l.a, l.b]).collect();
    let loose = nodes.iter().enumerate().filter(|(i, n)| n.existing.is_none() && !used.contains(i)).count();
    if loose > 0 && !raw.links.is_empty() {
        rep.warnings.push(format!(
            "{loose} nodes are not connected to any line within {} m. Check the snap tolerance.",
            crate::util::fmt_trim(tol, 3)
        ));
    }
    Ok(Assembled { nodes, links })
}

/// Cuts a path at a distance along it. Both parts contain the cut point; vertices that coincide
/// with it are dropped.
fn cut_path(path: &[Vertex], at: f64, m: &impl Fn(Point2) -> Point2) -> (Vec<Vertex>, Vec<Vertex>) {
    let mut run = 0.0;
    for (i, w) in path.windows(2).enumerate() {
        let seg = m(w[0].p).distance(m(w[1].p));
        if run + seg >= at || i + 2 == path.len() {
            let t = if seg > 0.0 { ((at - run) / seg).clamp(0.0, 1.0) } else { 0.0 };
            let z = w[0].z.zip(w[1].z).map(|(a, b)| a + (b - a) * t);
            let cut = Vertex { p: w[0].p.lerp(w[1].p, t), z };
            let head = path[..=i].iter().copied().chain([cut]).collect::<Vec<_>>();
            let tail = std::iter::once(cut).chain(path[i + 1..].iter().copied()).collect::<Vec<_>>();
            let tidy = |mut p: Vec<Vertex>, keep_last: bool| {
                if p.len() > 2 {
                    let (a, b) = if keep_last { (p.len() - 2, p.len() - 1) } else { (1, 0) };
                    if m(p[a].p).distance(m(p[b].p)) < 1e-6 {
                        p.remove(a);
                    }
                }
                p
            };
            return (tidy(head, true), tidy(tail, false));
        }
        run += seg;
    }
    (path.to_vec(), path.to_vec())
}

pub(crate) fn frame_origin(raw: &RawNetwork) -> Point2 {
    let points = raw
        .nodes
        .iter()
        .map(|n| n.at)
        .chain(raw.links.iter().flat_map(|l| l.path.iter().map(|v| v.p)))
        .chain(raw.areas.iter().flat_map(|a| a.ring.iter().copied()))
        .filter(|p| sane(*p));
    BBox::from_points(points).map_or(Point2::default(), BBox::center)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(points: &[(f64, f64)]) -> RawLink {
        RawLink {
            path: points.iter().map(|(x, y)| Vertex { p: Point2::new(*x, *y), z: None }).collect(),
            ..RawLink::default()
        }
    }

    fn network(links: Vec<RawLink>, nodes: Vec<RawNode>, o: &BuildOptions) -> (Assembled, ImportReport) {
        let raw = RawNetwork { nodes, links, ..RawNetwork::default() };
        let mut rep = ImportReport::default();
        let base = Base { nodes: Vec::new(), links: Vec::new(), fold_case: false };
        let frame = Frame::new(None, 1.0, Point2::default());
        (assemble(&raw, &base, &frame, o, ZMeaning::Ground, &Job::default(), &mut rep).unwrap(), rep)
    }

    #[test]
    fn closed_loop_gets_a_second_node() {
        let (n, _) = network(
            vec![link(&[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0), (0.0, 0.0)])],
            Vec::new(),
            &BuildOptions::default(),
        );
        assert_eq!((n.nodes.len(), n.links.len()), (2, 2));
        assert_eq!(n.nodes[1].at, Point2::new(10.0, 10.0));
        assert_eq!(n.links.iter().map(|l| (l.length_m, l.mid.len())).collect::<Vec<_>>(), [(20.0, 1), (20.0, 1)]);
    }

    #[test]
    fn crossing_lines_without_a_node_stay_separate() {
        let lines = vec![link(&[(0.0, 0.0), (100.0, 0.0)]), link(&[(50.0, -50.0), (50.0, 50.0)])];
        assert_eq!(network(lines.clone(), Vec::new(), &BuildOptions::default()).0.links.len(), 2);
        let at_crossing = vec![RawNode { name: "N".into(), at: Point2::new(50.0, 0.5), ..RawNode::default() }];
        let (n, rep) = network(lines.clone(), at_crossing.clone(), &BuildOptions::default());
        assert_eq!((n.links.len(), rep.warnings.len()), (4, 1));
        assert!(n.links.iter().all(|l| (l.share - 0.5).abs() < 0.01 && (l.a == 0 || l.b == 0)));
        let o = BuildOptions { split_at_nodes: false, ..BuildOptions::default() };
        let (n, rep) = network(lines, at_crossing, &o);
        assert!(n.links.len() == 2 && rep.warnings[0].contains("1 nodes are not connected"));
    }

    #[test]
    fn stated_end_nodes_win_over_position() {
        let node = |name: &str, x: f64| RawNode { name: name.into(), at: Point2::new(x, 0.0), ..RawNode::default() };
        // Pump station: three named nodes closer together than the tolerance stay apart.
        let mut l = link(&[(0.6, 0.0), (0.3, 0.0)]);
        l.attrs.insert("start_node", super::super::fields::Value::Text("A".into()));
        l.attrs.insert("end_node", super::super::fields::Value::Text("C".into()));
        let (n, _) = network(vec![l], vec![node("A", 0.0), node("B", 0.3), node("C", 0.6)], &BuildOptions::default());
        assert_eq!((n.nodes.len(), n.links[0].a, n.links[0].b), (3, 0, 2));
    }

    #[test]
    fn grid_finds_the_nearest_point() {
        let points: Vec<Point2> =
            (0..400).map(|i| Point2::new(f64::from(i % 20) * 3.0, f64::from(i / 20) * 7.0)).collect();
        let mut g = PointGrid::sized_for(&points, 0.5);
        points.iter().for_each(|p| {
            g.insert(*p);
        });
        for q in [Point2::new(10.4, 33.0), Point2::new(-500.0, 9.0), Point2::new(1e9, 1e9)] {
            let best =
                (0..points.len()).min_by(|&a, &b| points[a].distance(q).total_cmp(&points[b].distance(q))).unwrap();
            assert_eq!(points[g.nearest_any(q).unwrap()].distance(q), points[best].distance(q), "{q:?}");
        }
        assert_eq!(g.nearest(Point2::new(1.5, 3.5), 1.0), None);
    }
}
