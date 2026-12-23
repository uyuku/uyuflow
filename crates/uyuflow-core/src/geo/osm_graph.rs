//! Street network as a graph: roads clipped to the area, split at intersections and cleaned up.

use std::collections::{BTreeMap, HashMap};

use super::crs::Crs;
use super::elevation::{ElevationFetchFailure, ElevationOrigin, ElevationSource};
use super::elevation_service::{Fetched, NodeRequest};
use super::grid::{LineGrid, PointGrid};
use super::osm::{BuildingUse, MapArea, OsmData, RoadClass};
use crate::cancel::Job;
use crate::geometry::{
    Point2, distance_to_polyline, point_along, point_in_polygon, polygon_area, polygon_centroid, polyline_length,
    segment_intersection,
};
use crate::util::fmt_trim;

#[derive(Debug, Clone, PartialEq)]
pub struct GraphOptions {
    /// Cut roads at the border of the area. Default: yes. Otherwise a road that enters the area
    /// is kept in full length.
    pub clip: bool,
    /// Road ends closer than this many metres are the same junction. Default 3 m, about half a
    /// lane more than the usual drawing accuracy.
    pub snap_m: f64,
    /// Dead ends shorter than this are left out. Default 10 m.
    pub min_stub_m: f64,
    /// Closed loops at a single junction, e.g. turning circles, shorter than this are left out.
    /// Default 60 m.
    pub min_loop_m: f64,
    /// Keep only the connected part with the greatest street length. Default: yes.
    pub largest_component_only: bool,
    /// Longer sections get intermediate nodes. Default 250 m; `None` = never.
    pub max_edge_m: Option<f64>,
}

impl Default for GraphOptions {
    fn default() -> Self {
        Self {
            clip: true,
            snap_m: 3.0,
            min_stub_m: 10.0,
            min_loop_m: 60.0,
            largest_component_only: true,
            max_edge_m: Some(250.0),
        }
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum GraphError {
    #[error("Cancelled.")]
    Cancelled,
    #[error("No street was found in the area. Choose a larger area or more road classes.")]
    NoRoads,
    #[error("Streets are measured in metres. Choose a UTM or TUREF coordinate system for the new network.")]
    NotMetric,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RoadNode {
    pub at: Point2,
    /// Ground, metres.
    pub elevation_m: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RoadEdge {
    pub from: usize,
    pub to: usize,
    /// Including both ends.
    pub points: Vec<Point2>,
    pub length_m: f64,
    /// Class, name and width of the longest road in this section.
    pub class: RoadClass,
    pub name: String,
    pub oneway: bool,
    pub width_m: Option<f64>,
}

/// Building reduced to what demand and runoff need.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Footprint {
    pub at: Point2,
    pub roof_m2: f64,
    pub levels: Option<f64>,
    pub usage: BuildingUse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GraphStats {
    pub roads: usize,
    pub snapped: usize,
    pub duplicates_removed: usize,
    pub loops_removed: usize,
    pub stubs_removed: usize,
    /// Connected parts before the smaller ones were left out.
    pub parts: usize,
}

/// Where the node elevations came from.
#[derive(Debug, Clone, PartialEq)]
pub struct GraphElevations {
    pub source: ElevationSource,
    pub origin: ElevationOrigin,
    pub timestamp: String,
    pub failures: Vec<ElevationFetchFailure>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RoadGraph {
    /// Metric system of all coordinates.
    pub crs: Crs,
    /// Outline of the chosen area.
    pub area: Vec<Point2>,
    pub nodes: Vec<RoadNode>,
    pub edges: Vec<RoadEdge>,
    pub buildings: Vec<Footprint>,
    pub elevations: Option<GraphElevations>,
    /// Date of the map data.
    pub osm_timestamp: Option<String>,
    pub stats: GraphStats,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone)]
struct Edge {
    from: usize,
    to: usize,
    points: Vec<Point2>,
    /// Road that gives class and name, and how many metres of the section belong to it.
    way: usize,
    share: f64,
}

struct Work<'a> {
    data: &'a OsmData,
    pos: Vec<Point2>,
    edges: Vec<Option<Edge>>,
    stats: GraphStats,
}

fn key(a: usize, b: usize) -> (usize, usize) {
    (a.min(b), a.max(b))
}

impl Work<'_> {
    fn live(&self) -> impl Iterator<Item = (usize, &Edge)> {
        self.edges.iter().enumerate().filter_map(|(i, e)| Some((i, e.as_ref()?)))
    }

    /// Edges at each node; a loop is listed twice.
    fn adjacency(&self) -> Vec<Vec<usize>> {
        let mut adj = vec![Vec::new(); self.pos.len()];
        for (i, e) in self.live() {
            adj[e.from].push(i);
            adj[e.to].push(i);
        }
        adj
    }

    fn layer(&self, e: &Edge) -> i32 {
        self.data.ways[e.way].layer
    }

    /// Merges nodes closer than `tol`, busiest first, unless a bridge separates them.
    fn snap(&mut self, tol: f64) {
        if tol <= 0.0 {
            return;
        }
        let adj = self.adjacency();
        let mut order: Vec<usize> = (0..adj.len()).filter(|n| !adj[*n].is_empty()).collect();
        order.sort_by_key(|n| (std::cmp::Reverse(adj[*n].len()), *n));
        let layers: Vec<(i32, i32)> = order
            .iter()
            .map(|n| {
                let l = adj[*n].iter().filter_map(|e| self.edges[*e].as_ref()).map(|e| self.layer(e));
                l.fold((i32::MAX, i32::MIN), |(a, b), v| (a.min(v), b.max(v)))
            })
            .collect();
        let grid = PointGrid::from_points(order.iter().map(|n| self.pos[*n]), tol);
        let mut target: Vec<Option<usize>> = vec![None; order.len()];
        for i in 0..order.len() {
            if target[i].is_some() {
                continue;
            }
            target[i] = Some(i);
            for (j, _) in grid.nearest(self.pos[order[i]], 64, tol) {
                if target[j].is_none() && layers[i].0 <= layers[j].1 && layers[j].0 <= layers[i].1 {
                    target[j] = Some(i);
                    self.stats.snapped += 1;
                }
            }
        }
        let moved: HashMap<usize, usize> =
            order.iter().zip(&target).filter_map(|(n, t)| Some((*n, order[(*t)?]))).filter(|(a, b)| a != b).collect();
        for e in self.edges.iter_mut().flatten() {
            if let Some(t) = moved.get(&e.from) {
                e.from = *t;
                e.points[0] = self.pos[*t];
            }
            if let Some(t) = moved.get(&e.to) {
                e.to = *t;
                if let Some(p) = e.points.last_mut() {
                    *p = self.pos[*t];
                }
            }
        }
    }

    /// Connects dead ends that stop just short of another road at the same level.
    fn attach_dead_ends(&mut self, tol: f64) {
        if tol <= 0.0 {
            return;
        }
        let mut grid = LineGrid::new(50.0);
        self.live().for_each(|(i, e)| grid.insert(i, &e.points));
        let mut splits: BTreeMap<usize, Vec<(usize, f64, usize)>> = BTreeMap::new();
        for (n, edges) in self.adjacency().into_iter().enumerate() {
            let [own] = edges[..] else { continue };
            let Some(layer) = self.edges[own].as_ref().map(|e| self.layer(e)) else { continue };
            let other = |l: usize| l != own && self.edges[l].as_ref().is_some_and(|e| self.layer(e) == layer);
            if let Some(hit) = grid.nearest(self.pos[n], tol, other) {
                splits.entry(hit.line).or_default().push((hit.segment, hit.t, n));
                self.pos[n] = hit.point;
                self.stats.snapped += 1;
            }
        }
        for (line, mut at) in splits {
            at.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
            let Some(e) = self.edges[line].take() else { continue };
            let (mut from, mut points, mut next) = (e.from, vec![e.points[0]], 1);
            for (segment, _, n) in at {
                points.extend_from_slice(&e.points[next..=segment]);
                next = segment + 1;
                points.push(self.pos[n]);
                self.push(from, n, std::mem::replace(&mut points, vec![self.pos[n]]), e.way);
                from = n;
            }
            points.extend_from_slice(&e.points[next..]);
            self.push(from, e.to, points, e.way);
        }
        for e in self.edges.iter_mut().flatten() {
            let last = e.points.len() - 1;
            e.points[0] = self.pos[e.from];
            e.points[last] = self.pos[e.to];
        }
    }

    fn push(&mut self, from: usize, to: usize, points: Vec<Point2>, way: usize) {
        let share = polyline_length(&points);
        self.edges.push(Some(Edge { from, to, points, way, share }));
    }

    /// Joins the two edges of every node that is not an intersection.
    fn merge_chains(&mut self) -> bool {
        let mut adj = self.adjacency();
        let mut merged = false;
        for n in 0..adj.len() {
            let [a, b] = adj[n][..] else { continue };
            if a == b {
                continue;
            }
            let (Some(mut first), Some(mut second)) = (self.edges[a].take(), self.edges[b].take()) else { continue };
            if first.to != n {
                std::mem::swap(&mut first.from, &mut first.to);
                first.points.reverse();
            }
            if second.from != n {
                std::mem::swap(&mut second.from, &mut second.to);
                second.points.reverse();
            }
            first.to = second.to;
            first.points.extend(second.points.into_iter().skip(1));
            if first.way == second.way {
                first.share += second.share;
            } else if second.share > first.share {
                (first.way, first.share) = (second.way, second.share);
            }
            if let Some(slot) = adj[first.to].iter_mut().find(|e| **e == b) {
                *slot = a;
            }
            adj[n].clear();
            self.edges[a] = Some(first);
            merged = true;
        }
        merged
    }

    fn drop_loops(&mut self, min_m: f64) -> bool {
        let before = self.stats.loops_removed;
        for slot in &mut self.edges {
            if slot.as_ref().is_some_and(|e| e.from == e.to && polyline_length(&e.points) < min_m) {
                *slot = None;
                self.stats.loops_removed += 1;
            }
        }
        before != self.stats.loops_removed
    }

    /// Removes sections drawn twice. Different streets between the same junctions stay.
    fn drop_duplicates(&mut self, tol: f64) -> bool {
        let mut kept: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
        let mut twice = Vec::new();
        for (i, e) in self.live() {
            let same = kept.entry(key(e.from, e.to)).or_default();
            let near = |other: &Edge| {
                [0.25, 0.5, 0.75].iter().all(|f| {
                    point_along(&e.points, *f).is_some_and(|p| distance_to_polyline(p.0, &other.points) <= tol)
                }) && (polyline_length(&e.points) - polyline_length(&other.points)).abs() <= 2.0 * tol
            };
            if same.iter().filter_map(|j| self.edges[*j].as_ref()).any(near) { twice.push(i) } else { same.push(i) }
        }
        self.stats.duplicates_removed += twice.len();
        twice.iter().for_each(|i| self.edges[*i] = None);
        !twice.is_empty()
    }

    fn drop_stubs(&mut self, min_m: f64) -> bool {
        let mut degree: Vec<usize> = self.adjacency().iter().map(Vec::len).collect();
        let mut short: Vec<(f64, usize)> =
            self.live().map(|(i, e)| (polyline_length(&e.points), i)).filter(|(l, _)| *l < min_m).collect();
        short.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let before = self.stats.stubs_removed;
        for (_, i) in short {
            let Some((a, b)) = self.edges[i].as_ref().map(|e| (e.from, e.to)) else { continue };
            // A dead end at an intersection, or a crumb without any connection.
            if degree[a].min(degree[b]) == 1 && degree[a].max(degree[b]) != 2 {
                self.edges[i] = None;
                degree[a] -= 1;
                degree[b] -= 1;
                self.stats.stubs_removed += 1;
            }
        }
        before != self.stats.stubs_removed
    }
}

/// Part number of each node, numbered by first appearance.
fn components(nodes: usize, edges: impl Iterator<Item = (usize, usize)>) -> Vec<usize> {
    let mut parent: Vec<usize> = (0..nodes).collect();
    fn root(p: &mut [usize], mut i: usize) -> usize {
        while p[i] != i {
            p[i] = p[p[i]];
            i = p[i];
        }
        i
    }
    for (a, b) in edges {
        let (a, b) = (root(&mut parent, a), root(&mut parent, b));
        parent[a.max(b)] = a.min(b);
    }
    let mut number = HashMap::new();
    (0..nodes)
        .map(|i| {
            let (r, next) = (root(&mut parent, i), number.len());
            *number.entry(r).or_insert(next)
        })
        .collect()
}

/// Cuts a polyline into `n` pieces of equal length.
fn cut(points: &[Point2], n: usize) -> Vec<Vec<Point2>> {
    let step = polyline_length(points) / n as f64;
    let mut out = Vec::with_capacity(n);
    let mut piece = vec![points[0]];
    let mut walked = 0.0;
    for w in points.windows(2) {
        let (start, len) = (walked, w[0].distance(w[1]));
        walked += len;
        while out.len() + 1 < n && walked >= step * (out.len() + 1) as f64 && len > 0.0 {
            let p = w[0].lerp(w[1], (step * (out.len() + 1) as f64 - start) / len);
            piece.push(p);
            out.push(std::mem::replace(&mut piece, vec![p]));
        }
        if piece.last() != Some(&w[1]) {
            piece.push(w[1]);
        }
    }
    out.push(piece);
    out
}

/// Parts of a road inside `area`. Points on the border are appended to `pos`.
fn clip(road: &[usize], pos: &mut Vec<Point2>, area: &[Point2]) -> Vec<Vec<usize>> {
    let mut out = Vec::new();
    let mut run: Vec<usize> = Vec::new();
    for w in road.windows(2) {
        let (a, b) = (pos[w[0]], pos[w[1]]);
        let mut cuts = vec![0.0, 1.0];
        for i in 0..area.len() {
            if let Some((_, t, _)) = segment_intersection(a, b, area[i], area[(i + 1) % area.len()])
                && t > 1e-9
                && t < 1.0 - 1e-9
            {
                cuts.push(t);
            }
        }
        cuts.sort_by(f64::total_cmp);
        for c in cuts.windows(2).filter(|c| c[1] - c[0] > 1e-9) {
            if point_in_polygon(a.lerp(b, (c[0] + c[1]) / 2.0), area) {
                let mut vertex = |t: f64| match t {
                    0.0 => w[0],
                    1.0 => w[1],
                    t => {
                        pos.push(a.lerp(b, t));
                        pos.len() - 1
                    }
                };
                if run.is_empty() {
                    run.push(vertex(c[0]));
                }
                run.push(vertex(c[1]));
            } else if !run.is_empty() {
                out.push(std::mem::take(&mut run));
            }
        }
    }
    if !run.is_empty() {
        out.push(run);
    }
    out
}

impl RoadGraph {
    /// Builds the graph. `crs` must be a transverse Mercator system such as
    /// [`MapArea::suggested_crs`]; all lengths are grid lengths in metres.
    pub fn build(data: &OsmData, area: &MapArea, crs: &Crs, o: &GraphOptions, job: &Job) -> Result<Self, GraphError> {
        if !matches!(crs, Crs::Utm { .. } | Crs::TransverseMercator { .. }) {
            return Err(GraphError::NotMetric);
        }
        let check = |progress: f64| {
            job.set_progress(progress);
            if job.is_cancelled() { Err(GraphError::Cancelled) } else { Ok(()) }
        };
        check(0.0)?;
        let outline: Vec<Point2> = area.outline().into_iter().map(|g| crs.from_geo(g)).collect();
        let mut pos: Vec<Point2> = Vec::new();
        let mut index: HashMap<i64, usize> = HashMap::new();
        let mut pieces: Vec<(usize, Vec<usize>)> = Vec::new();
        for (i, way) in data.ways.iter().enumerate() {
            let mut road: Vec<usize> = way
                .points
                .iter()
                .map(|(id, g)| {
                    *index.entry(*id).or_insert_with(|| {
                        pos.push(crs.from_geo(*g));
                        pos.len() - 1
                    })
                })
                .collect();
            road.dedup();
            if o.clip {
                pieces.extend(clip(&road, &mut pos, &outline).into_iter().map(|p| (i, p)));
            } else if road.iter().any(|v| point_in_polygon(pos[*v], &outline)) {
                pieces.push((i, road));
            }
        }
        check(0.2)?;

        // Points used by more than one road, or twice by the same one, are intersections.
        let mut uses = vec![0u32; pos.len()];
        for (_, p) in &pieces {
            p.iter().for_each(|v| uses[*v] += 1);
        }
        let mut w = Work {
            data,
            pos,
            edges: Vec::new(),
            stats: GraphStats { roads: data.ways.len(), ..GraphStats::default() },
        };
        for (way, p) in pieces.iter().filter(|p| p.1.len() >= 2) {
            let mut start = 0;
            for i in 1..p.len() {
                if i + 1 == p.len() || uses[p[i]] > 1 {
                    let points = p[start..=i].iter().map(|v| w.pos[*v]).collect();
                    w.push(p[start], p[i], points, *way);
                    start = i;
                }
            }
        }
        let tol = if o.snap_m.is_finite() { o.snap_m.clamp(0.0, 50.0) } else { 0.0 };
        w.snap(tol);
        check(0.4)?;
        w.attach_dead_ends(tol);
        w.snap(tol);
        check(0.6)?;
        loop {
            let mut changed = w.drop_loops(o.min_loop_m.max(tol).max(0.01));
            changed |= w.drop_duplicates(tol.max(0.5));
            changed |= w.merge_chains();
            changed |= w.drop_stubs(o.min_stub_m);
            if !changed {
                break;
            }
            check(0.7)?;
        }

        let mut notes = data.notes.clone();
        let part = components(w.pos.len(), w.live().map(|(_, e)| (e.from, e.to)));
        let mut lengths: BTreeMap<usize, f64> = BTreeMap::new();
        for (_, e) in w.live() {
            *lengths.entry(part[e.from]).or_default() += polyline_length(&e.points);
        }
        w.stats.parts = lengths.len();
        let Some((&largest, _)) = lengths.iter().max_by(|a, b| a.1.total_cmp(b.1).then(b.0.cmp(a.0))) else {
            return Err(GraphError::NoRoads);
        };
        if lengths.len() > 1 {
            let rest: f64 = lengths.iter().filter(|l| *l.0 != largest).map(|l| l.1).sum();
            let km = fmt_trim(rest / 1000.0, 2);
            if o.largest_component_only {
                notes.push(format!(
                    "Streets without a connection to the main network were left out: {km} km in {} separate parts.",
                    lengths.len() - 1
                ));
                w.edges
                    .iter_mut()
                    .filter(|e| e.as_ref().is_some_and(|e| part[e.from] != largest))
                    .for_each(|e| *e = None);
            } else {
                notes.push(format!(
                    "The network has {} separate parts. Each needs its own source or outfall.",
                    lengths.len()
                ));
            }
        }
        check(0.8)?;

        let mut g = Self {
            crs: crs.clone(),
            area: outline,
            nodes: Vec::new(),
            edges: Vec::new(),
            buildings: Vec::new(),
            elevations: None,
            osm_timestamp: data.timestamp.clone(),
            stats: w.stats,
            notes,
        };
        let mut number: HashMap<usize, usize> = HashMap::new();
        let longest = o.max_edge_m.filter(|m| *m >= 1.0);
        for e in w.edges.into_iter().flatten() {
            let mut node = |v: usize, at: Point2| {
                *number.entry(v).or_insert_with(|| {
                    g.nodes.push(RoadNode { at, elevation_m: None });
                    g.nodes.len() - 1
                })
            };
            let (mut from, to) = (node(e.from, e.points[0]), node(e.to, w.pos[e.to]));
            let length = polyline_length(&e.points);
            // A loop needs two intermediate nodes: no link may start and end at the same node.
            let n = longest.map_or(1, |m| (length / m - 1e-6).ceil() as usize).max(if from == to { 3 } else { 1 });
            let way = &data.ways[e.way];
            let pieces = cut(&e.points, n);
            for (i, points) in pieces.into_iter().enumerate() {
                let end = if i + 1 == n {
                    to
                } else {
                    g.nodes.push(RoadNode { at: points[points.len() - 1], elevation_m: None });
                    g.nodes.len() - 1
                };
                g.edges.push(RoadEdge {
                    from,
                    to: end,
                    length_m: polyline_length(&points),
                    points,
                    class: way.class,
                    name: way.name.clone(),
                    oneway: way.oneway,
                    width_m: way.width_m,
                });
                from = end;
            }
        }
        g.note_carriageways();

        for b in &data.buildings {
            let ring = |r: &[super::crs::GeoCoord]| r.iter().map(|p| crs.from_geo(*p)).collect::<Vec<_>>();
            let outer = ring(&b.outline);
            let Some(at) = polygon_centroid(&outer).filter(|c| point_in_polygon(*c, &g.area)) else { continue };
            let holes: f64 = b.courtyards.iter().map(|c| polygon_area(&ring(c))).sum();
            let roof_m2 = (polygon_area(&outer) - holes).max(0.0);
            g.buildings.push(Footprint { at, roof_m2, levels: b.levels, usage: b.usage });
        }
        check(1.0)?;
        Ok(g)
    }

    /// Streets mapped as two one-way carriageways would get two pipes.
    fn note_carriageways(&mut self) {
        let mut grid = LineGrid::new(50.0);
        let one_way = |e: &RoadEdge| e.oneway && !e.name.is_empty();
        self.edges.iter().enumerate().filter(|(_, e)| one_way(e)).for_each(|(i, e)| grid.insert(i, &e.points));
        let mut metres = 0.0;
        for (i, e) in self.edges.iter().enumerate().filter(|(_, e)| one_way(e)) {
            // Consecutive sections touch at their ends, parallel ones face each other half way.
            let twin = |j: usize| {
                let o = &self.edges[j];
                i != j
                    && o.name == e.name
                    && key(o.from, o.to) != key(e.from, e.to)
                    && ![o.from, o.to].contains(&e.from)
                    && ![o.from, o.to].contains(&e.to)
            };
            if e.length_m > 40.0 && point_along(&e.points, 0.5).and_then(|m| grid.nearest(m.0, 30.0, twin)).is_some() {
                metres += e.length_m;
            }
        }
        if metres > 0.0 {
            self.notes.push(format!(
                "About {} km of streets are mapped as two one-way carriageways and appear twice. Delete one side where a single pipe is enough.",
                fmt_trim(metres / 2000.0, 1)
            ));
        }
    }

    pub fn total_length_m(&self) -> f64 {
        self.edges.iter().map(|e| e.length_m).sum()
    }

    /// Part number of each node; nodes with the same number are connected.
    pub fn components(&self) -> Vec<usize> {
        components(self.nodes.len(), self.edges.iter().map(|e| (e.from, e.to)))
    }

    /// Points for [`super::elevation_service::fetch`]; the IDs are node numbers.
    pub fn elevation_requests(&self) -> Vec<NodeRequest> {
        self.nodes
            .iter()
            .enumerate()
            .map(|(i, n)| NodeRequest { id: i.to_string(), at: Some(self.crs.to_geo(n.at)) })
            .collect()
    }

    /// Takes over the elevations and returns how many nodes now have one.
    pub fn set_elevations(&mut self, f: &Fetched) -> usize {
        for p in &f.points {
            if let Some(n) = p.id.parse::<usize>().ok().and_then(|i| self.nodes.get_mut(i)) {
                n.elevation_m = Some(p.metres);
            }
        }
        let zero = f.points.iter().filter(|p| p.maybe_water).count();
        if zero > 0 {
            self.notes.push(format!("{zero} nodes have exactly 0 m, which this source also reports for open water. Check them."));
        }
        self.elevations = Some(GraphElevations {
            source: f.source.clone(),
            origin: f.origin,
            timestamp: f.timestamp.clone(),
            failures: f.failures.clone(),
        });
        self.nodes.iter().filter(|n| n.elevation_m.is_some()).count()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::super::osm::parse_overpass;
    use super::super::osm::tests::{answer, at, way};
    use super::*;
    use serde_json::{Value, json};

    pub(crate) fn area(half: f64) -> MapArea {
        MapArea::Polygon([(-half, -half), (half, -half), (half, half), (-half, half)].map(|(x, y)| at(x, y)).into())
    }

    pub(crate) fn graph(ways: Vec<Value>, half: f64, o: &GraphOptions) -> Result<RoadGraph, GraphError> {
        let a = area(half);
        RoadGraph::build(&parse_overpass(&answer(ways)).unwrap(), &a, &a.suggested_crs(), o, &Job::default())
    }

    fn street() -> Value {
        json!({"highway": "residential", "name": "Çınar Sokak"})
    }

    fn summary(g: &RoadGraph) -> (usize, usize, f64) {
        (g.nodes.len(), g.edges.len(), g.total_length_m().round())
    }

    fn plain() -> GraphOptions {
        GraphOptions { max_edge_m: None, ..GraphOptions::default() }
    }

    #[test]
    fn shared_points_are_intersections_and_mere_crossings_are_not() {
        // A cross with a shared point, and a bridge over the western arm without one.
        let g = graph(
            vec![
                way(1, street(), &[(1, -100.0, 0.0), (2, 0.0, 0.0), (3, 100.0, 0.0)]),
                way(2, street(), &[(4, 0.0, -100.0), (2, 0.0, 0.0), (5, 0.0, 100.0)]),
                way(3, json!({"highway": "primary", "layer": "1"}), &[(6, -50.0, -80.0), (7, -50.0, 80.0)]),
            ],
            500.0,
            &GraphOptions { largest_component_only: false, ..plain() },
        )
        .unwrap();
        assert_eq!((summary(&g), g.stats.parts), ((7, 5, 560.0), 2));
        assert_eq!(g.edges.iter().filter(|e| e.name == "Çınar Sokak").count(), 4);
        assert_eq!(g.components().iter().max(), Some(&1));
    }

    #[test]
    fn chains_keep_their_length_and_shape() {
        let g = graph(
            vec![
                way(1, street(), &[(1, 0.0, 0.0), (2, 30.0, 40.0), (3, 60.0, 0.0)]),
                way(2, json!({"highway": "tertiary", "name": "Uzun Cadde"}), &[(4, 460.0, 0.0), (3, 60.0, 0.0)]),
            ],
            500.0,
            &plain(),
        )
        .unwrap();
        assert_eq!(summary(&g), (2, 1, 500.0));
        assert_eq!((g.edges[0].points.len(), g.edges[0].name.as_str()), (4, "Uzun Cadde"));

        let g = graph(
            vec![way(1, street(), &[(1, 0.0, 0.0), (2, 300.0, 0.0), (3, 300.0, 230.0)])],
            500.0,
            &GraphOptions::default(),
        )
        .unwrap();
        assert_eq!(summary(&g), (4, 3, 530.0));
        assert!(g.edges.iter().all(|e| (e.length_m - 530.0 / 3.0).abs() < 0.01), "{:?}", g.edges);
        assert_eq!(g.edges.iter().map(|e| e.points.len()).collect::<Vec<_>>(), [2, 3, 2]);
    }

    #[test]
    fn near_misses_are_joined_and_bridges_are_not() {
        let ground = [(1, -100.0, 0.0), (2, 100.0, 0.0)];
        let build = |tags: Value, y: f64| {
            graph(vec![way(1, street(), &ground), way(2, tags, &[(3, 20.0, y), (4, 20.0, 90.0)])], 500.0, &plain())
                .unwrap()
        };
        let g = build(street(), 2.0);
        assert_eq!((g.nodes.len(), g.edges.len(), g.stats.parts), (4, 3, 1));
        assert_eq!(build(street(), 4.0).stats.parts, 2);
        assert_eq!(build(json!({"highway": "residential", "layer": "1"}), 2.0).stats.parts, 2);
        // Ends of different roads 2 m apart.
        let g = graph(
            vec![way(1, street(), &ground), way(2, street(), &[(3, 102.0, 0.0), (4, 200.0, 0.0)])],
            500.0,
            &plain(),
        )
        .unwrap();
        assert_eq!((g.nodes.len(), g.edges.len()), (2, 1));
        // Two roads that end opposite each other, on both sides of a third.
        let g = graph(
            vec![
                way(1, street(), &ground),
                way(2, street(), &[(3, 20.0, 2.0), (4, 20.0, 90.0)]),
                way(3, street(), &[(5, 20.5, -2.0), (6, 20.0, -90.0)]),
            ],
            500.0,
            &plain(),
        )
        .unwrap();
        assert_eq!((g.nodes.len(), g.edges.len()), (5, 4), "{g:?}");
    }

    #[test]
    fn roads_are_cut_at_the_border() {
        // Leaves the area in the east and comes back 200 m further north.
        let road = [(1, 0.0, 0.0), (2, 200.0, 0.0), (3, 200.0, 90.0), (4, 0.0, 90.0)];
        let o = GraphOptions { largest_component_only: false, ..plain() };
        let g = graph(vec![way(1, street(), &road)], 100.0, &o).unwrap();
        assert_eq!(summary(&g), (4, 2, 200.0));
        let whole = graph(vec![way(1, street(), &road)], 100.0, &GraphOptions { clip: false, ..o }).unwrap();
        assert_eq!(summary(&whole), (2, 1, 490.0));
        // Crosses the area without a point inside it.
        let g = graph(vec![way(1, street(), &[(1, -300.0, 10.0), (2, 300.0, 10.0)])], 100.0, &plain()).unwrap();
        assert_eq!(summary(&g), (2, 1, 200.0));
    }

    #[test]
    fn crumbs_are_removed_and_real_loops_kept() {
        let main = way(1, street(), &[(1, -200.0, 0.0), (2, 0.0, 0.0), (3, 200.0, 0.0)]);
        let circle = |id: i64, r: f64| {
            way(
                id,
                street(),
                &[(2, 0.0, 0.0), (id * 10, r, r), (id * 10 + 1, 0.0, 2.0 * r), (id * 10 + 2, -r, r), (2, 0.0, 0.0)],
            )
        };
        let g = graph(
            vec![
                main.clone(),
                circle(5, 6.0),
                way(6, street(), &[(2, 0.0, 0.0), (61, 0.0, -8.0)]),
                way(7, street(), &[(3, 200.0, 0.0), (2, 0.0, 0.0)]),
            ],
            500.0,
            &plain(),
        )
        .unwrap();
        assert_eq!(summary(&g), (2, 1, 400.0), "{g:?}");
        assert_eq!((g.stats.loops_removed, g.stats.stubs_removed, g.stats.duplicates_removed), (1, 1, 1));

        let g = graph(vec![main, circle(5, 50.0)], 500.0, &plain()).unwrap();
        assert_eq!(summary(&g), (5, 5, 400.0 + (4.0 * 50.0 * 2f64.sqrt()).round()));
        assert!(g.edges.iter().all(|e| e.from != e.to));
    }

    #[test]
    fn parallel_streets_between_the_same_junctions_stay() {
        let g = graph(
            vec![
                way(1, street(), &[(1, 0.0, 0.0), (2, 200.0, 0.0)]),
                way(2, street(), &[(1, 0.0, 0.0), (3, 0.0, 60.0), (4, 200.0, 60.0), (2, 200.0, 0.0)]),
                way(3, street(), &[(1, 0.0, 0.0), (5, -100.0, 0.0)]),
                way(4, street(), &[(2, 200.0, 0.0), (6, 300.0, 0.0)]),
            ],
            500.0,
            &plain(),
        )
        .unwrap();
        assert_eq!(summary(&g), (4, 4, 720.0));
    }

    #[test]
    fn small_parts_are_reported() {
        let ways = || {
            vec![
                way(1, street(), &[(1, 0.0, 0.0), (2, 200.0, 0.0)]),
                way(2, street(), &[(3, 0.0, 300.0), (4, 120.0, 300.0)]),
            ]
        };
        let g = graph(ways(), 500.0, &plain()).unwrap();
        assert_eq!(summary(&g), (2, 1, 200.0));
        assert!(g.notes[0].contains("0.12 km in 1 separate"), "{:?}", g.notes);
        let twin = |id: i64, y: f64| {
            way(
                id,
                json!({"highway": "secondary", "name": "Bulvar", "oneway": "yes"}),
                &[(id * 10, 0.0, y), (id * 10 + 1, 300.0, y)],
            )
        };
        let g =
            graph(vec![twin(1, 0.0), twin(2, 15.0)], 500.0, &GraphOptions { largest_component_only: false, ..plain() })
                .unwrap();
        assert!(g.notes.iter().any(|n| n.starts_with("About 0.3 km of streets are mapped as two")), "{:?}", g.notes);
    }

    #[test]
    fn unusable_input_is_explained() {
        let o = plain();
        assert_eq!(graph(vec![], 500.0, &o), Err(GraphError::NoRoads));
        assert_eq!(
            graph(vec![way(1, street(), &[(1, 900.0, 0.0), (2, 950.0, 0.0)])], 500.0, &o),
            Err(GraphError::NoRoads)
        );
        let data = OsmData::default();
        assert_eq!(RoadGraph::build(&data, &area(10.0), &Crs::Wgs84, &o, &Job::default()), Err(GraphError::NotMetric));
        let job = Job::default();
        job.cancel();
        assert_eq!(
            RoadGraph::build(&data, &area(10.0), &area(10.0).suggested_crs(), &o, &job),
            Err(GraphError::Cancelled)
        );
    }

    /// `n` x `n` street grid with a spacing of 80 m, drawn as one way per street.
    pub(crate) fn city(n: i64) -> Vec<Value> {
        let c = |i: i64| (i - n / 2) as f64 * 80.0;
        let id = |x: i64, y: i64| y * n + x + 1;
        let row = |y: i64| way(y + 1, street(), &(0..n).map(|x| (id(x, y), c(x), c(y))).collect::<Vec<_>>());
        let column = |x: i64| way(n + x + 1, street(), &(0..n).map(|y| (id(x, y), c(x), c(y))).collect::<Vec<_>>());
        (0..n).map(row).chain((0..n).map(column)).collect()
    }

    #[test]
    fn a_city_is_built_quickly() {
        let ways = city(75);
        let t = std::time::Instant::now();
        let g = graph(ways, 4000.0, &plain()).unwrap();
        // The four corners have two streets each and are not intersections.
        assert_eq!((g.nodes.len(), g.edges.len()), (75 * 75 - 4, 2 * 75 * 74 - 4));
        assert!((g.total_length_m() - f64::from(2 * 75 * 74 * 80)).abs() < 1.0);
        assert!(t.elapsed().as_secs_f64() < 10.0, "{:?}", t.elapsed());
    }
}
