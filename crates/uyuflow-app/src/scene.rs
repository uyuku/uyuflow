//! Indexed, engine-independent geometry of the open model, rebuilt when the model changes.

use std::collections::{HashMap, HashSet};

use uyuflow_core::epanet::model::{PipeStatus, PumpStatus, ValveStatus};
use uyuflow_core::geometry::{BBox, Point2, distance_to_polyline, point_in_polygon};

use crate::document::Model;
use crate::element::{Element, Kind};

pub struct SceneNode {
    pub kind: Kind,
    pub id: String,
    pub pos: Point2,
}

pub struct SceneLink {
    pub kind: Kind,
    pub id: String,
    /// Start node, vertices, end node.
    pub points: Vec<Point2>,
    pub bounds: BBox,
    /// Closed by its initial status.
    pub closed: bool,
}

pub struct SceneArea {
    pub id: String,
    pub polygon: Vec<Point2>,
    pub bounds: BBox,
    pub centroid: Point2,
    /// Node or subcatchment that receives the runoff.
    pub outlet: Option<Point2>,
}

/// Labels and rain gages: elements at a point that are not network nodes.
pub struct SceneMark {
    pub kind: Kind,
    pub id: String,
    pub pos: Point2,
    pub text: String,
}

#[derive(Default)]
pub struct Scene {
    pub nodes: Vec<SceneNode>,
    pub links: Vec<SceneLink>,
    pub areas: Vec<SceneArea>,
    pub marks: Vec<SceneMark>,
    pub bounds: Option<BBox>,
    node_index: HashMap<String, usize>,
    link_index: HashMap<String, usize>,
    grid: Grid,
}

/// Uniform grid over the drawing. Each cell lists what touches it.
#[derive(Default)]
struct Grid {
    origin: Point2,
    cell: f64,
    cols: usize,
    rows: usize,
    nodes: Vec<Vec<u32>>,
    links: Vec<Vec<u32>>,
}

impl Grid {
    fn new(bounds: Option<BBox>, count: usize) -> Self {
        let Some(b) = bounds.map(BBox::non_degenerate) else { return Self::default() };
        let side = ((count as f64).sqrt().ceil() as usize).clamp(1, 256);
        let cell = (b.width().max(b.height()) / side as f64).max(f64::MIN_POSITIVE);
        let cols = (b.width() / cell) as usize + 1;
        let rows = (b.height() / cell) as usize + 1;
        let empty = vec![Vec::new(); cols * rows];
        Self { origin: Point2::new(b.min_x, b.min_y), cell, cols, rows, nodes: empty.clone(), links: empty }
    }

    fn range(&self, b: BBox) -> impl Iterator<Item = usize> + use<> {
        let at = |v: f64, o: f64, n: usize| (((v - o) / self.cell).max(0.0) as usize).min(n.saturating_sub(1));
        let (x0, x1) = (at(b.min_x, self.origin.x, self.cols), at(b.max_x, self.origin.x, self.cols));
        let (y0, y1) = (at(b.min_y, self.origin.y, self.rows), at(b.max_y, self.origin.y, self.rows));
        let (cols, empty) = (self.cols, self.cols == 0);
        (y0..=y1).flat_map(move |y| (x0..=x1).map(move |x| y * cols + x)).filter(move |_| !empty)
    }
}

fn around(p: Point2, r: f64) -> BBox {
    BBox::new(p.x - r, p.y - r, p.x + r, p.y + r)
}

impl Scene {
    pub fn build(model: &Model) -> Self {
        let mut s = Self::default();
        let mut link = |kind: Kind, id: &str, a: Option<&Point2>, vertices: &[Point2], b: Option<&Point2>, closed: bool| {
            // Links to missing nodes were reported when the file was read and cannot be drawn.
            let (Some(a), Some(b)) = (a, b) else { return };
            let points: Vec<_> =
                std::iter::once(*a).chain(vertices.iter().copied()).chain([*b]).filter(|p| p.is_finite()).collect();
            if let Some(bounds) = BBox::from_points(points.iter().copied()).filter(|_| points.len() >= 2) {
                s.links.push(SceneLink { kind, id: id.into(), points, bounds, closed });
            }
        };
        match model {
            Model::Epanet(m) => {
                let at = m.node_positions();
                let pipes = m.pipes.iter().filter(|p| p.status == PipeStatus::Closed).map(|p| p.id.as_str());
                let valves = m.valves.iter().filter(|v| v.status == ValveStatus::Closed).map(|v| v.id.as_str());
                let pumps = m.pumps.iter().filter(|p| p.status == PumpStatus::Closed).map(|p| p.id.as_str());
                let closed: HashSet<&str> = pipes.chain(valves).chain(pumps).collect();
                for l in m.links() {
                    let (a, b) = (at.get(l.start), at.get(l.end));
                    link(l.kind.into(), l.id, a, l.vertices, b, closed.contains(l.id));
                }
                s.nodes.extend(m.nodes().map(|n| SceneNode { kind: n.kind.into(), id: n.id.into(), pos: n.pos }));
                s.marks.extend(m.labels.iter().map(|l| SceneMark {
                    kind: Kind::Label,
                    id: l.key.to_string(),
                    pos: Point2::new(l.x, l.y),
                    text: l.text.clone(),
                }));
            }
            Model::Swmm(m) => {
                let at = m.node_positions();
                m.links().for_each(|l| link(l.kind.into(), l.id, at.get(l.from), l.vertices, at.get(l.to), false));
                s.nodes.extend(m.nodes().map(|n| SceneNode { kind: n.kind.into(), id: n.id.into(), pos: n.pos }));
                let centroids: HashMap<&str, Point2> =
                    m.subcatchments.iter().filter_map(|a| Some((a.id.as_str(), a.centroid()?))).collect();
                for a in &m.subcatchments {
                    let polygon: Vec<_> = a.polygon.iter().copied().filter(|p| p.is_finite()).collect();
                    let (Some(bounds), Some(centroid)) =
                        (BBox::from_points(polygon.iter().copied()), centroids.get(a.id.as_str()))
                    else {
                        continue;
                    };
                    let outlet = at.get(a.outlet.as_str()).or_else(|| centroids.get(a.outlet.as_str())).copied();
                    s.areas.push(SceneArea { id: a.id.clone(), polygon, bounds, centroid: *centroid, outlet });
                }
                s.marks.extend(m.rain_gages.iter().filter_map(|g| {
                    Some(SceneMark { kind: Kind::RainGage, id: g.id.clone(), pos: g.position?, text: g.id.clone() })
                }));
            }
        }
        s.nodes.retain(|n| n.pos.is_finite());
        s.bounds = model.bounds();
        s.node_index = s.nodes.iter().enumerate().map(|(i, n)| (n.id.clone(), i)).collect();
        s.link_index = s.links.iter().enumerate().map(|(i, l)| (l.id.clone(), i)).collect();
        s.grid = Grid::new(s.bounds, s.nodes.len().max(s.links.len()));
        for (i, n) in s.nodes.iter().enumerate() {
            s.grid.range(around(n.pos, 0.0)).for_each(|c| s.grid.nodes[c].push(i as u32));
        }
        for (i, l) in s.links.iter().enumerate() {
            // Cells per segment, so that a long diagonal link does not fill its whole box.
            for w in l.points.windows(2) {
                let steps = ((w[0].distance(w[1]) / s.grid.cell).ceil() as usize).clamp(1, 512);
                for k in 0..steps {
                    let (a, b) = (k as f64 / steps as f64, (k + 1) as f64 / steps as f64);
                    let (p, q) = (w[0].lerp(w[1], a), w[0].lerp(w[1], b));
                    let bounds = BBox::new(p.x.min(q.x), p.y.min(q.y), p.x.max(q.x), p.y.max(q.y));
                    for c in s.grid.range(bounds) {
                        if s.grid.links[c].last() != Some(&(i as u32)) {
                            s.grid.links[c].push(i as u32);
                        }
                    }
                }
            }
        }
        s
    }

    pub fn node(&self, id: &str) -> Option<&SceneNode> {
        self.nodes.get(*self.node_index.get(id)?)
    }

    pub fn link(&self, id: &str) -> Option<&SceneLink> {
        self.links.get(*self.link_index.get(id)?)
    }

    /// Nearest node within `radius` of `p`.
    pub fn node_near(&self, p: Point2, radius: f64) -> Option<&SceneNode> {
        self.grid
            .range(around(p, radius))
            .flat_map(|c| &self.grid.nodes[c])
            .map(|&i| (&self.nodes[i as usize], self.nodes[i as usize].pos.distance(p)))
            .filter(|(_, d)| *d <= radius)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(n, _)| n)
    }

    pub fn link_near(&self, p: Point2, radius: f64) -> Option<&SceneLink> {
        self.grid
            .range(around(p, radius))
            .flat_map(|c| &self.grid.links[c])
            .map(|&i| (&self.links[i as usize], distance_to_polyline(p, &self.links[i as usize].points)))
            .filter(|(_, d)| *d <= radius)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(l, _)| l)
    }

    /// What a click at `p` means. Nodes win over marks, links and areas, in drawing order.
    pub fn pick(&self, p: Point2, node_radius: f64, link_radius: f64) -> Option<Element> {
        let mark = || {
            let near = self.marks.iter().map(|m| (m, m.pos.distance(p))).filter(|(_, d)| *d <= node_radius * 1.5);
            near.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(m, _)| Element::new(m.kind, m.id.clone()))
        };
        // The smallest area wins, so that one drawn inside another stays reachable.
        let area = || {
            let hits = self.areas.iter().filter(|a| a.bounds.contains(p) && point_in_polygon(p, &a.polygon));
            hits.min_by(|a, b| {
                (a.bounds.width() * a.bounds.height()).total_cmp(&(b.bounds.width() * b.bounds.height()))
            })
            .map(|a| Element::new(Kind::Subcatchment, a.id.clone()))
        };
        self.node_near(p, node_radius)
            .map(|n| Element::new(n.kind, n.id.clone()))
            .or_else(mark)
            .or_else(|| self.link_near(p, link_radius).map(|l| Element::new(l.kind, l.id.clone())))
            .or_else(area)
    }

    /// Everything inside a selection polygon; links and areas count when all their points are.
    pub fn inside(&self, polygon: &[Point2]) -> Vec<Element> {
        let hit = |p: Point2| point_in_polygon(p, polygon);
        let nodes = self.nodes.iter().filter(|n| hit(n.pos)).map(|n| Element::new(n.kind, n.id.clone()));
        let marks = self.marks.iter().filter(|m| hit(m.pos)).map(|m| Element::new(m.kind, m.id.clone()));
        let links = self.links.iter().filter(|l| l.points.iter().all(|p| hit(*p)));
        let areas = self.areas.iter().filter(|a| a.polygon.iter().all(|p| hit(*p)));
        nodes
            .chain(marks)
            .chain(links.map(|l| Element::new(l.kind, l.id.clone())))
            .chain(areas.map(|a| Element::new(Kind::Subcatchment, a.id.clone())))
            .collect()
    }

    /// Drawing extent of one element, for zooming to it.
    pub fn extent(&self, e: &Element) -> Option<BBox> {
        let point = |p: Point2| BBox::new(p.x, p.y, p.x, p.y);
        if e.kind.is_node() {
            return self.node(&e.id).map(|n| point(n.pos));
        }
        if e.kind.is_link() {
            return self.link(&e.id).map(|l| l.bounds);
        }
        if e.kind == Kind::Subcatchment {
            return self.areas.iter().find(|a| a.id == e.id).map(|a| a.bounds);
        }
        self.marks.iter().find(|m| m.kind == e.kind && m.id == e.id).map(|m| point(m.pos))
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty() && self.areas.is_empty() && self.marks.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use uyuflow_core::epanet::model::{EpanetModel, Junction, Pipe};
    use uyuflow_core::swmm::model::SwmmModel;

    use super::*;

    #[test]
    fn picks_nodes_before_links() {
        let mut m = EpanetModel::default();
        // Node and pipe share an ID, as in Net1.
        m.junctions.push(Junction::new("10", Point2::new(0.0, 0.0), 0.0));
        m.junctions.push(Junction::new("11", Point2::new(100.0, 100.0), 0.0));
        m.pipes.push(Pipe { id: "10".into(), start: "10".into(), end: "11".into(), ..Default::default() });
        let s = Scene::build(&Model::Epanet(Arc::new(m)));
        assert_eq!(s.pick(Point2::new(1.0, 1.0), 3.0, 2.0), Some(Element::new(Kind::Junction, "10")));
        assert_eq!(s.pick(Point2::new(50.5, 50.0), 3.0, 2.0), Some(Element::new(Kind::Pipe, "10")));
        assert_eq!(s.pick(Point2::new(50.0, 10.0), 3.0, 2.0), None);
        assert_eq!(s.pick(Point2::new(1e9, -1e9), 3.0, 2.0), None);
        let all = [(-1.0, -1.0), (101.0, -1.0), (101.0, 101.0), (-1.0, 101.0)].map(|(x, y)| Point2::new(x, y));
        assert_eq!(s.inside(&all).len(), 3);
    }

    #[test]
    fn grid_agrees_with_brute_force_on_a_large_network() {
        let mut m = EpanetModel::default();
        for i in 0..5_000u32 {
            let p = Point2::new(f64::from(i % 71) * 13.7, f64::from(i / 71) * 9.1 + f64::from(i * 7 % 5));
            m.junctions.push(Junction::new(i.to_string(), p, 0.0));
            if i > 0 {
                let (id, start) = (format!("P{i}"), (i * 31 % i).to_string());
                m.pipes.push(Pipe { id, start, end: i.to_string(), ..Default::default() });
            }
        }
        let s = Scene::build(&Model::Epanet(Arc::new(m)));
        for k in 0..200 {
            let p = Point2::new(f64::from(k * 37 % 970), f64::from(k * 53 % 640));
            let nearest = s.links.iter().map(|l| distance_to_polyline(p, &l.points)).fold(f64::MAX, f64::min);
            let found = s.link_near(p, 2.0).map(|l| distance_to_polyline(p, &l.points));
            assert_eq!(found, Some(nearest).filter(|d| *d <= 2.0));
        }
    }

    #[test]
    fn empty_and_sample_models_build() {
        assert!(Scene::build(&Model::Epanet(Arc::default())).is_empty());
        let s = Scene::build(&Model::Swmm(Arc::new(SwmmModel::sample_gravity_sewer())));
        assert!(!s.nodes.is_empty() && !s.links.is_empty());
    }
}
