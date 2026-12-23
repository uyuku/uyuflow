//! Two-dimensional overland surface mesh coupled to the 1-D network.
//!
//! Vertices are in map coordinates with elevations in the model's length unit. Generated triangles
//! are counter-clockwise; those of a file may turn either way.

mod flood;
mod generate;

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use super::model::SwmmModel;
use crate::geo::crs::Crs;
use crate::geometry::{BBox, Point2};

pub use flood::{Balance, FloodPreview, PREVIEW_NOTE, flood_preview, spread};
pub use generate::{Generated, MeshOptions, Terrain, cell_for_triangles, generate, suggested_domain, triangulate};

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum MeshError {
    #[error("{0}")]
    Domain(String),
    #[error("The project coordinates cannot be converted to metres; check the coordinate system")]
    Scale,
    #[error("Enter {0}")]
    Option(&'static str),
    #[error("About {estimate} triangles are needed, the limit is {limit}; use a triangle size of at least {cell_m:.1} m")]
    TooFine { estimate: usize, limit: usize, cell_m: f64 },
    #[error("The terrain needs at least 3 ground levels, {0} found; enter ground levels at the nodes or load a terrain model")]
    NoTerrain(usize),
    #[error("The terrain model has no elevation for {missing} of {total} mesh points; use one that covers the whole area")]
    Uncovered { missing: usize, total: usize },
    #[error("The boundary could not be meshed near {x:.1}, {y:.1}; simplify it or use smaller triangles")]
    Boundary { x: f64, y: f64 },
    #[error("The mesh cannot be used: {0}")]
    Invalid(String),
    #[error("Cancelled")]
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct MeshVertex {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub tag: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeshTriangle {
    pub v: [usize; 3],
    pub manning_n: f64,
    pub tag: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum MeshTarget {
    Vertex(usize),
    Triangle(usize),
    /// All triangles carrying this tag.
    Tag(String),
}

/// Exchange opening between a mesh element and a network node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeshCoupling {
    pub target: MeshTarget,
    pub node: String,
    pub discharge_coeff: f64,
    pub area: f64,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct SurfaceMesh {
    pub vertices: Vec<MeshVertex>,
    pub triangles: Vec<MeshTriangle>,
    pub couplings: Vec<MeshCoupling>,
}

impl SurfaceMesh {
    pub fn is_empty(&self) -> bool {
        self.vertices.is_empty() || self.triangles.is_empty()
    }

    fn point(&self, vertex: usize) -> Point2 {
        self.vertices.get(vertex).map_or(Point2::new(f64::NAN, f64::NAN), |v| Point2::new(v.x, v.y))
    }

    pub fn corners(&self, triangle: usize) -> Option<[Point2; 3]> {
        self.triangles.get(triangle).map(|t| t.v.map(|i| self.point(i)))
    }

    pub fn bounds(&self) -> Option<BBox> {
        BBox::from_points((0..self.vertices.len()).map(|i| self.point(i)))
    }

    /// Lowest and highest vertex elevation, for a terrain legend.
    pub fn bed_range(&self) -> Option<(f64, f64)> {
        crate::series::finite_range(self.vertices.iter().map(|v| v.z))
    }

    /// Defects that make a mesh unusable, for meshes read from a file; empty when there are none.
    pub fn problems(&self, model: &SwmmModel) -> Vec<String> {
        let (mut bad, mut flat, mut twice) = (0, 0, 0);
        let mut seen: HashSet<[usize; 3]> = HashSet::with_capacity(self.triangles.len());
        let mut sides: HashMap<(usize, usize), usize> = HashMap::with_capacity(self.triangles.len() * 2);
        for t in &self.triangles {
            let mut key = t.v;
            key.sort_unstable();
            let p = t.v.map(|i| self.point(i));
            let ok = t.v.iter().all(|&i| self.vertices.get(i).is_some_and(|v| v.x.is_finite() && v.y.is_finite() && v.z.is_finite()));
            if !ok {
                bad += 1;
                continue;
            }
            let longest = p[0].distance(p[1]).max(p[1].distance(p[2])).max(p[2].distance(p[0]));
            flat += usize::from(cross(p[0], p[1], p[2]).abs() <= 1e-9 * longest * longest);
            twice += usize::from(!seen.insert(key));
            for i in 0..3 {
                let (a, b) = (t.v[i], t.v[(i + 1) % 3]);
                *sides.entry((a.min(b), a.max(b))).or_default() += 1;
            }
        }
        let shared = sides.values().filter(|n| **n > 2).count();
        let nodes: HashSet<&str> = model.nodes().map(|n| n.id).collect();
        let lost = |c: &&MeshCoupling| match &c.target {
            MeshTarget::Vertex(i) => *i >= self.vertices.len(),
            MeshTarget::Triangle(i) => *i >= self.triangles.len(),
            MeshTarget::Tag(tag) => !self.triangles.iter().any(|t| t.tag.eq_ignore_ascii_case(tag)),
        };
        let loose = self.couplings.iter().filter(lost).count();
        let unknown = self.couplings.iter().filter(|c| !nodes.contains(c.node.as_str())).count();
        [
            (bad, "triangles use missing vertices or vertices without coordinates"),
            (flat, "triangles have no area"),
            (twice, "triangles exist twice"),
            (shared, "edges belong to more than two triangles"),
            (loose, "couplings refer to vertices, triangles or tags that do not exist"),
            (unknown, "couplings refer to nodes that do not exist"),
        ]
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, text)| format!("{n} {text}"))
        .collect()
    }
}

/// Twice the signed area of a triangle, positive when counter-clockwise.
fn cross(a: Point2, b: Point2, c: Point2) -> f64 {
    (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
}

/// Map coordinates as metres around a centre. Good for the extent of a town in any system.
#[derive(Debug, Clone, Copy)]
struct Plane {
    origin: Point2,
    sx: f64,
    sy: f64,
}

impl Plane {
    fn new(crs: &Crs, b: BBox) -> Result<Self, MeshError> {
        let (o, d) = (b.center(), b.width().max(b.height()) / 2.0);
        let scale = |dx: f64, dy: f64| crs.distance_m(Point2::new(o.x - dx, o.y - dy), Point2::new(o.x + dx, o.y + dy)) / (2.0 * d);
        let (sx, sy) = (scale(d, 0.0), scale(0.0, d));
        if [sx, sy].iter().all(|s| s.is_finite() && *s > 0.0) { Ok(Self { origin: o, sx, sy }) } else { Err(MeshError::Scale) }
    }

    fn metres(&self, p: Point2) -> Point2 {
        Point2::new((p.x - self.origin.x) * self.sx, (p.y - self.origin.y) * self.sy)
    }

    fn map(&self, p: Point2) -> Point2 {
        Point2::new(self.origin.x + p.x / self.sx, self.origin.y + p.y / self.sy)
    }
}

/// Finds triangles by position, for hover text and picking.
#[derive(Debug, Clone, Default)]
pub struct MeshIndex {
    cells: HashMap<(i64, i64), Vec<u32>>,
    size: f64,
}

impl MeshIndex {
    pub fn new(mesh: &SurfaceMesh) -> Self {
        let Some(b) = mesh.bounds().map(BBox::non_degenerate) else { return Self::default() };
        // About one triangle per cell.
        let size = (b.width() * b.height() / mesh.triangles.len().max(1) as f64).sqrt();
        let mut index = Self { cells: HashMap::new(), size };
        for i in 0..mesh.triangles.len() {
            let Some(b) = mesh.corners(i).filter(|c| c.iter().all(|p| p.is_finite())).and_then(BBox::from_points) else { continue };
            let ((x0, y0), (x1, y1)) = (index.cell(Point2::new(b.min_x, b.min_y)), index.cell(Point2::new(b.max_x, b.max_y)));
            for x in x0..=x1 {
                for y in y0..=y1 {
                    index.cells.entry((x, y)).or_default().push(i as u32);
                }
            }
        }
        index
    }

    fn cell(&self, p: Point2) -> (i64, i64) {
        ((p.x / self.size).floor() as i64, (p.y / self.size).floor() as i64)
    }

    pub fn triangle_at(&self, mesh: &SurfaceMesh, p: Point2) -> Option<usize> {
        self.cells.get(&self.cell(p))?.iter().map(|&i| i as usize).find(|&i| weights(mesh, i, p).is_some())
    }

    /// Terrain elevation of the mesh at a map point.
    pub fn elevation_at(&self, mesh: &SurfaceMesh, p: Point2) -> Option<f64> {
        let i = self.triangle_at(mesh, p)?;
        let w = weights(mesh, i, p)?;
        Some((0..3).map(|k| w[k] * mesh.vertices[mesh.triangles[i].v[k]].z).sum())
    }
}

/// Barycentric coordinates of `p` in a triangle; `None` outside.
fn weights(mesh: &SurfaceMesh, triangle: usize, p: Point2) -> Option<[f64; 3]> {
    let [a, b, c] = mesh.corners(triangle)?;
    let area = cross(a, b, c);
    let w = [cross(b, c, p) / area, cross(c, a, p) / area, cross(a, b, p) / area];
    w.iter().all(|w| *w >= -1e-9).then_some(w)
}

#[cfg(test)]
mod tests;
