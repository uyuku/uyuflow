//! The surface mesh below the network: ground levels, or the water that floods out of the sewers.

use std::cell::RefCell;
use std::sync::Arc;

use egui::{Color32, Mesh, Painter, Pos2, Shape, Stroke};
use openbridge_egui::{Palette, Scheme};
use uyuflow_core::geometry::{BBox, Point2};
use uyuflow_core::swmm::mesh::{FloodPreview, MeshError, MeshIndex, SurfaceMesh, flood_preview};
use uyuflow_core::swmm::results::SwmmResults;

use super::draw::short;
use super::symbology::{CLASSES, Ramp, equal_breaks};
use super::view::View;
use crate::document::Document;
use crate::task::Task;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SurfaceView {
    Off,
    Ground,
    #[default]
    Depth,
    Deepest,
}

impl SurfaceView {
    pub const ALL: [(Self, &'static str); 4] = [
        (Self::Depth, "Water depth"),
        (Self::Deepest, "Greatest water depth"),
        (Self::Ground, "Ground level"),
        (Self::Off, "Hidden"),
    ];
}

/// Upper limits of the first four depth classes in metres and in feet. Fixed, so that colours mean the same at every
/// time and in every project.
const DEPTHS_M: [f64; CLASSES - 1] = [0.1, 0.3, 0.5, 1.0];
const DEPTHS_FT: [f64; CLASSES - 1] = [0.25, 1.0, 1.5, 3.0];

#[derive(Clone, PartialEq)]
struct DrawKey {
    center: (u64, u64),
    scale: u64,
    rect: egui::Rect,
    view: SurfaceView,
    period: usize,
    scheme: Scheme,
}

#[derive(Default)]
pub struct Surface {
    pub view: SurfaceView,
    pub edges: bool,
    mesh: Option<Arc<SurfaceMesh>>,
    results: Option<Arc<SwmmResults>>,
    task: Option<Task<Result<FloodPreview, MeshError>>>,
    pub preview: Option<Result<FloodPreview, String>>,
    index: MeshIndex,
    si: bool,
    ground_breaks: [f64; CLASSES - 1],
    drawn: RefCell<Option<(DrawKey, Arc<Mesh>)>>,
}

fn same<T>(a: &Option<Arc<T>>, b: &Option<Arc<T>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    }
}

impl Surface {
    /// Follows the model and its results. The flood preview is computed on another thread.
    pub fn update(&mut self, ctx: &egui::Context, doc: &Document) {
        let mesh = doc.swmm().map(|m| &m.surface_mesh).filter(|m| !m.is_empty()).cloned();
        let results = doc.swmm_results().cloned();
        if !same(&mesh, &self.mesh) {
            self.index = mesh.as_ref().map(|m| MeshIndex::new(m)).unwrap_or_default();
            let (lo, hi) = mesh.as_ref().and_then(|m| m.bed_range()).unwrap_or_default();
            self.ground_breaks = equal_breaks(lo, hi);
            self.si = doc.model().is_si();
            self.mesh = mesh;
            self.results = None;
            (self.task, self.preview) = (None, None);
            *self.drawn.borrow_mut() = None;
        }
        if self.mesh.is_some() && !same(&results, &self.results) {
            self.results = results;
            (self.task, self.preview) = (None, None);
            *self.drawn.borrow_mut() = None;
            if let (Some(m), Some(r)) = (doc.swmm().cloned(), self.results.clone()) {
                match doc.crs() {
                    Some(crs) => {
                        let work = move |job: &_| flood_preview(&m.surface_mesh, &m, &r, &crs, job);
                        self.task = Some(Task::spawn(ctx, "Flood preview", work));
                    }
                    None => self.preview = Some(Err("Set the coordinate system to see the flooded area".into())),
                }
            }
        }
        if let Some(done) = self.task.as_mut().and_then(Task::poll) {
            self.task = None;
            self.preview = Some(done.and_then(|r| r.map_err(|e| e.to_string())));
            *self.drawn.borrow_mut() = None;
        }
    }

    pub fn exists(&self) -> bool {
        self.mesh.is_some()
    }

    pub fn is_computing(&self) -> bool {
        self.task.is_some()
    }

    pub fn flood(&self) -> Option<&FloodPreview> {
        self.preview.as_ref()?.as_ref().ok()
    }

    fn breaks(&self) -> &[f64; CLASSES - 1] {
        match self.view {
            SurfaceView::Ground => &self.ground_breaks,
            _ if self.si => &DEPTHS_M,
            _ => &DEPTHS_FT,
        }
    }

    fn class_color(&self, class: usize, p: &Palette, scheme: Scheme) -> Color32 {
        let ramp = if self.view == SurfaceView::Ground { Ramp::Viridis } else { Ramp::Mako };
        ramp.color(p, scheme, class as f32 / (CLASSES - 1) as f32)
    }

    /// Water depth of a triangle in the view shown.
    fn depth(&self, triangle: usize, period: usize) -> Option<f64> {
        let f = self.flood()?;
        let d = match self.view {
            SurfaceView::Deepest => f.max_depth.get(triangle),
            _ => f.depth.row(period).get(triangle),
        };
        d.copied().filter(|d| *d > 0.0)
    }

    /// Rows of the legend, top class first.
    pub fn legend(&self, p: &Palette, scheme: Scheme) -> Option<(&'static str, Vec<(Color32, String)>)> {
        self.mesh.as_ref()?;
        let name = match self.view {
            SurfaceView::Off => return None,
            SurfaceView::Ground => if self.si { "Ground level, m" } else { "Ground level, ft" },
            _ => if self.si { "Flood depth, m" } else { "Flood depth, ft" },
        };
        if self.view != SurfaceView::Ground && self.flood().is_none() {
            return None;
        }
        let b = self.breaks();
        let rows = (0..CLASSES).rev().map(|class| {
            let label = match class {
                0 => format!("below {}", short(b[0])),
                c if c == CLASSES - 1 => format!("{} and more", short(b[c - 1])),
                c => format!("{} – {}", short(b[c - 1]), short(b[c])),
            };
            (self.class_color(class, p, scheme), label)
        });
        Some((name, rows.collect()))
    }

    /// Ground level and water depth at a map point, for the pointer.
    pub fn describe(&self, at: Point2, period: usize) -> Option<String> {
        let mesh = self.mesh.as_ref().filter(|_| self.view != SurfaceView::Off)?;
        let t = self.index.triangle_at(mesh, at)?;
        let unit = if self.si { "m" } else { "ft" };
        let mut text = format!("Ground {:.2} {unit}", self.index.elevation_at(mesh, at)?);
        if self.view != SurfaceView::Ground
            && let Some(d) = self.depth(t, period)
        {
            text += &format!("\nWater {d:.2} {unit}");
        }
        Some(text)
    }

    pub fn paint(&self, painter: &Painter, view: &View, period: usize, p: &Palette, scheme: Scheme) {
        let Some(mesh) = self.mesh.as_ref().filter(|_| self.view != SurfaceView::Off) else { return };
        let key = DrawKey {
            center: (view.center.x.to_bits(), view.center.y.to_bits()),
            scale: view.scale.to_bits(),
            rect: view.rect,
            view: self.view,
            period: if self.view == SurfaceView::Depth { period } else { 0 },
            scheme,
        };
        let mut drawn = self.drawn.borrow_mut();
        if drawn.as_ref().is_none_or(|d| d.0 != key) {
            *drawn = Some((key, Arc::new(self.build(mesh, view, period, p, scheme))));
        }
        if let Some((_, shape)) = &*drawn {
            painter.add(Shape::Mesh(shape.clone()));
        }
        if self.edges {
            self.paint_edges(mesh, painter, view, p);
        }
    }

    fn build(&self, mesh: &SurfaceMesh, view: &View, period: usize, p: &Palette, scheme: Scheme) -> Mesh {
        let visible = view.bounds();
        let breaks = self.breaks();
        let colors: [Color32; CLASSES] =
            std::array::from_fn(|c| self.class_color(c, p, scheme).gamma_multiply(if self.view == SurfaceView::Ground { 0.55 } else { 0.8 }));
        let mut out = Mesh::default();
        for (i, t) in mesh.triangles.iter().enumerate() {
            let Some(corners) = mesh.corners(i).filter(|c| in_view(c, &visible)) else { continue };
            let value = match self.view {
                SurfaceView::Ground => Some(t.v.iter().map(|v| mesh.vertices[*v].z).sum::<f64>() / 3.0),
                _ => self.depth(i, period),
            };
            let Some(v) = value.filter(|v| v.is_finite()) else { continue };
            let color = colors[breaks.iter().take_while(|b| v >= **b).count()];
            let first = out.vertices.len() as u32;
            corners.iter().for_each(|c| out.colored_vertex(view.to_screen(*c), color));
            out.add_triangle(first, first + 1, first + 2);
        }
        out
    }

    /// Edges of the triangles, as long as they are large enough to be told apart.
    fn paint_edges(&self, mesh: &SurfaceMesh, painter: &Painter, view: &View, p: &Palette) {
        let visible = view.bounds();
        let inside: Vec<[Point2; 3]> =
            (0..mesh.triangles.len()).filter_map(|i| mesh.corners(i)).filter(|c| in_view(c, &visible)).collect();
        let area = view.rect.area() / inside.len().max(1) as f32;
        if area < 60.0 {
            return;
        }
        let stroke = Stroke::new(0.5, p.element_neutral.gamma_multiply(0.6));
        painter.extend(inside.iter().map(|c| {
            let points: Vec<Pos2> = c.iter().map(|q| view.to_screen(*q)).collect();
            Shape::closed_line(points, stroke)
        }));
    }
}

fn in_view(c: &[Point2; 3], visible: &BBox) -> bool {
    let (x, y) = (c.map(|p| p.x), c.map(|p| p.y));
    let min = |v: [f64; 3]| v[0].min(v[1]).min(v[2]);
    let max = |v: [f64; 3]| v[0].max(v[1]).max(v[2]);
    max(x) >= visible.min_x && min(x) <= visible.max_x && max(y) >= visible.min_y && min(y) <= visible.max_y
}
