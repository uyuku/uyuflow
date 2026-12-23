//! Areas between the nodes in the colours of their values, with a line at each class limit.
//!
//! The values run straight between neighbouring nodes, so that the surface has the computed value at every node.

use std::cell::RefCell;
use std::sync::Arc;

use egui::{Color32, Mesh, Painter, Pos2, Rect, Shape, Stroke};
use openbridge_egui::{Palette, Scheme};
use uyuflow_core::epanet::results::NodeParameter;
use uyuflow_core::geometry::{BBox, triangulate};

use super::symbology::{CLASSES, Field, Layer, Legend};
use super::view::View;
use crate::element::Kind;
use crate::scene::Scene;

type Version = Option<(u64, u64, usize, Field)>;

#[derive(Clone, PartialEq)]
struct Key {
    view: (u64, u64, u64),
    rect: Rect,
    scheme: Scheme,
    values: Version,
    breaks: [f64; CLASSES - 1],
    legend: Legend,
}

#[derive(Default)]
pub struct Contours {
    triangles: Vec<[usize; 3]>,
    /// Revision of the model and whether reservoirs take part.
    made_for: Option<(u64, bool)>,
    drawn: RefCell<Option<(Key, Vec<Shape>)>>,
}

/// A corner on the screen with its value.
type Corner = (Pos2, f64);

impl Contours {
    pub fn update(&mut self, scene: &Scene, revision: u64, field: Field) {
        // The pressure of a reservoir is 0 by definition and says nothing about the ground beside it.
        let reservoirs = field != Field::Node(NodeParameter::Pressure);
        if self.made_for == Some((revision, reservoirs)) {
            return;
        }
        self.made_for = Some((revision, reservoirs));
        let used: Vec<usize> =
            (0..scene.nodes.len()).filter(|i| reservoirs || scene.nodes[*i].kind != Kind::Reservoir).collect();
        let points: Vec<_> = used.iter().map(|i| scene.nodes[*i].pos).collect();
        // Neighbours further apart than the ends of any link belong to different parts of the network.
        let ends = scene.links.iter().filter_map(|l| Some(l.points.first()?.distance(*l.points.last()?)));
        let gap = ends.fold(0.0, f64::max);
        let gap = if gap > 0.0 { gap * 1.001 } else { f64::INFINITY };
        self.triangles = triangulate(&points, gap).into_iter().map(|t| t.map(|i| used[i])).collect();
        *self.drawn.borrow_mut() = None;
    }

    pub fn paint(&self, painter: &Painter, view: &View, scene: &Scene, layer: &Layer, p: &Palette, scheme: Scheme) {
        let key = Key {
            view: (view.center.x.to_bits(), view.center.y.to_bits(), view.scale.to_bits()),
            rect: view.rect,
            scheme,
            values: layer.version(),
            breaks: layer.breaks,
            legend: layer.legend.clone(),
        };
        let mut drawn = self.drawn.borrow_mut();
        if drawn.as_ref().is_none_or(|d| d.0 != key) {
            *drawn = Some((key, self.build(view, scene, layer, p, scheme)));
        }
        if let Some((_, shapes)) = &*drawn {
            painter.extend(shapes.iter().cloned());
        }
    }

    fn build(&self, view: &View, scene: &Scene, layer: &Layer, p: &Palette, scheme: Scheme) -> Vec<Shape> {
        let visible = view.bounds();
        let solid: [Color32; CLASSES] = std::array::from_fn(|c| layer.class_color(c, p, scheme));
        let mut areas = Mesh::default();
        let mut lines = Vec::new();
        for t in &self.triangles {
            // The model can be newer than the triangles for the length of one frame.
            let corner = |i: usize| Some((scene.nodes.get(i)?.pos, f64::from(*layer.values.get(i)?)));
            let [Some(a), Some(b), Some(c)] = t.map(corner) else { continue };
            let corners = [a, b, c];
            let seen = BBox::from_points(corners.map(|c| c.0)).is_some_and(|b| b.intersects(visible));
            if !seen || corners.iter().any(|c| c.1.is_nan()) {
                continue;
            }
            let on_screen = corners.map(|(at, v)| (view.to_screen(at), v));
            let classes = corners.map(|c| layer.class_of(c.1));
            let (low, high) = (classes[0].min(classes[1]).min(classes[2]), classes[0].max(classes[1]).max(classes[2]));
            for class in low..=high {
                let from = if class > low { layer.breaks[class - 1] } else { f64::NEG_INFINITY };
                let to = if class < high { layer.breaks[class] } else { f64::INFINITY };
                let part = between(&on_screen, from, to);
                let first = areas.vertices.len() as u32;
                part.iter().for_each(|c| areas.colored_vertex(c.0, solid[class].gamma_multiply(0.45)));
                (2..part.len() as u32).for_each(|i| areas.add_triangle(first, first + i - 1, first + i));
                if class > low {
                    let ends: Vec<Pos2> = part.iter().filter(|c| c.1 == from).map(|c| c.0).collect();
                    if let [a, .., b] = ends[..] {
                        lines.push(Shape::line_segment([a, b], Stroke::new(1.0, solid[class])));
                    }
                }
            }
        }
        std::iter::once(Shape::Mesh(Arc::new(areas))).chain(lines).collect()
    }
}

/// Part of a triangle where the value lies between two limits. New corners carry exactly the limit.
fn between(corners: &[Corner; 3], from: f64, to: f64) -> Vec<Corner> {
    let cut = |c: Vec<Corner>, limit: f64, inside: fn(f64, f64) -> bool| {
        if limit.is_infinite() {
            return c;
        }
        let mut out = Vec::with_capacity(c.len() + 1);
        for (i, &a) in c.iter().enumerate() {
            let b = c[(i + 1) % c.len()];
            if inside(a.1, limit) {
                out.push(a);
            }
            if inside(a.1, limit) != inside(b.1, limit) && a.1 != limit && b.1 != limit {
                out.push((a.0.lerp(b.0, ((limit - a.1) / (b.1 - a.1)) as f32), limit));
            }
        }
        out
    };
    let above = cut(corners.to_vec(), from, |v, limit| v >= limit);
    cut(above, to, |v, limit| v <= limit)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(c: &[Corner]) -> f32 {
        let n = c.len();
        (0..n).map(|i| c[i].0.x * c[(i + 1) % n].0.y - c[(i + 1) % n].0.x * c[i].0.y).sum::<f32>().abs() / 2.0
    }

    #[test]
    fn bands_fill_the_triangle_without_overlap() {
        let t = [(Pos2::new(0.0, 0.0), 0.0), (Pos2::new(10.0, 0.0), 10.0), (Pos2::new(0.0, 10.0), 5.0)];
        let limits = [f64::NEG_INFINITY, 2.0, 5.0, 8.0, f64::INFINITY];
        let parts: Vec<_> = limits.windows(2).map(|w| between(&t, w[0], w[1])).collect();
        assert!((parts.iter().map(|p| area(p)).sum::<f32>() - 50.0).abs() < 1e-3);
        // Above 8 on the edges with 10 at one end: 2 of 10 and 2 of 5 of their lengths.
        assert!((area(&parts[3]) - 50.0 * 0.2 * 0.4).abs() < 1e-3);
        for (p, w) in parts.iter().zip(limits.windows(2)) {
            assert!(p.iter().all(|c| c.1 >= w[0] && c.1 <= w[1]));
        }
        assert!(between(&t, 11.0, f64::INFINITY).is_empty());
    }
}
