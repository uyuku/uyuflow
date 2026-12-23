//! Paints the network, from areas at the bottom to labels on top.

use std::collections::{HashMap, HashSet};

use egui::epaint::PathShape;
use egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2, vec2};
use openbridge_egui::theme::semibold_family;
use openbridge_egui::{Palette, Scheme};
use uyuflow_core::epanet::results::LinkState;
use uyuflow_core::geometry::{BBox, point_along};

use super::symbology::{Field, Symbology};
use super::view::View;
use crate::document::Document;
use crate::element::Kind;
use crate::prefs::Prefs;
use crate::scene::Scene;
use crate::state::Highlight;

pub struct Layers<'a> {
    pub doc: &'a Document,
    pub scene: &'a Scene,
    pub symbology: &'a Symbology,
    pub prefs: &'a Prefs,
    pub highlight: Option<&'a Highlight>,
}

pub struct Brush<'a> {
    pub painter: &'a Painter,
    pub view: &'a View,
    pub palette: &'static Palette,
    pub scheme: Scheme,
}

/// Greedy label placement: a label is drawn only where no earlier one is.
#[derive(Default)]
pub struct LabelSpace {
    cells: HashMap<(i32, i32), Vec<Rect>>,
}

impl LabelSpace {
    const CELL: f32 = 64.0;

    fn keys(r: Rect) -> impl Iterator<Item = (i32, i32)> {
        let cell = |v: f32| (v / Self::CELL).floor() as i32;
        (cell(r.top())..=cell(r.bottom())).flat_map(move |y| (cell(r.left())..=cell(r.right())).map(move |x| (x, y)))
    }

    /// Keeps an area free, whether or not it is in use already.
    pub fn reserve(&mut self, r: Rect) {
        Self::keys(r).for_each(|k| self.cells.entry(k).or_default().push(r));
    }

    pub fn claim(&mut self, r: Rect) -> bool {
        let taken = Self::keys(r).any(|k| self.cells.get(&k).is_some_and(|v| v.iter().any(|o| o.intersects(r))));
        if !taken {
            self.reserve(r);
        }
        !taken
    }
}

fn dashed(b: &Brush<'_>, points: &[Pos2], stroke: Stroke) {
    b.painter.extend(Shape::dashed_line(points, stroke, 6.0, 4.0));
}

impl Brush<'_> {
    pub fn line(&self, points: Vec<Pos2>, stroke: Stroke) {
        if let [a, z] = points[..] {
            self.painter.line_segment([a, z], stroke);
        } else {
            self.painter.add(Shape::line(points, stroke));
        }
    }

    /// Symbol of a node, `r` is its radius.
    pub fn node(&self, kind: Kind, at: Pos2, r: f32, fill: Color32) {
        let p = self.painter;
        let edge = Stroke::new(1.2, self.palette.element_active);
        let poly = |pts: &[(f32, f32)]| {
            let pts = pts.iter().map(|(x, y)| at + vec2(*x, *y) * r).collect();
            p.add(PathShape::convex_polygon(pts, fill, edge));
        };
        match kind {
            Kind::Junction => {
                p.circle(at, r, fill, if r > 2.5 { edge } else { Stroke::NONE });
            }
            Kind::Manhole => {
                p.circle(at, r * 1.15, fill, edge);
                if r > 3.5 {
                    p.circle_stroke(at, r * 0.55, Stroke::new(1.0, self.palette.element_active));
                }
            }
            // Open basin with a water line.
            Kind::Reservoir => {
                poly(&[(-1.9, -1.2), (1.9, -1.2), (1.3, 1.3), (-1.3, 1.3)]);
                p.line_segment([at + vec2(-1.6, -0.4) * r, at + vec2(1.6, -0.4) * r], edge);
            }
            Kind::Tank => {
                p.rect(Rect::from_center_size(at, vec2(3.0, 2.8) * r), 2.0, fill, edge, StrokeKind::Middle);
                p.line_segment([at + vec2(-1.5, -0.5) * r, at + vec2(1.5, -0.5) * r], edge);
            }
            Kind::Storage => {
                p.rect(Rect::from_center_size(at, Vec2::splat(2.7 * r)), 1.0, fill, edge, StrokeKind::Middle);
                p.line_segment([at + vec2(-1.35, 0.0) * r, at + vec2(1.35, 0.0) * r], edge);
            }
            Kind::Outfall => poly(&[(-1.6, -1.2), (1.6, -1.2), (0.0, 1.6)]),
            Kind::Divider => poly(&[(0.0, -1.6), (1.6, 0.0), (0.0, 1.6), (-1.6, 0.0)]),
            Kind::RainGage => {
                p.circle(at, r * 1.5, fill, edge);
                for x in [-0.6, 0.0, 0.6] {
                    p.line_segment([at + vec2(x + 0.15, -0.6) * r, at + vec2(x - 0.15, 0.6) * r], edge);
                }
            }
            _ => {}
        }
    }

    /// Symbol at the middle of a pump, valve or regulator; `dir` is the unit direction of the link.
    pub fn device(&self, kind: Kind, at: Pos2, dir: Vec2, r: f32, fill: Color32) {
        let p = self.painter;
        let edge = Stroke::new(1.2, self.palette.element_active);
        let n = dir.rot90();
        let local = |x: f32, y: f32| at + dir * (x * r) + n * (y * r);
        let tri = |a, b, c| p.add(PathShape::convex_polygon(vec![a, b, c], fill, edge));
        match kind {
            Kind::Pump | Kind::SwmmPump => {
                p.circle(at, r * 1.4, self.palette.frame_primary, edge);
                tri(local(-0.7, -1.1), local(1.35, 0.0), local(-0.7, 1.1));
            }
            Kind::Weir => {
                let pts = vec![local(-0.5, -1.4), local(0.5, -1.4), local(0.5, 1.4), local(-0.5, 1.4)];
                p.add(PathShape::convex_polygon(pts, fill, edge));
            }
            Kind::Orifice => {
                p.circle(at, r, self.palette.frame_primary, edge);
                p.circle_filled(at, r * 0.45, self.palette.element_active);
            }
            _ => {
                tri(local(-1.5, -1.0), local(-1.5, 1.0), at);
                tri(local(1.5, -1.0), local(1.5, 1.0), at);
            }
        }
    }
}

fn arrow(b: &Brush<'_>, points: &[Pos2], forward: bool, color: Color32, size: f32) {
    // Middle of the longest piece: short pieces give arbitrary directions.
    let Some(w) = points.windows(2).max_by(|a, c| a[0].distance(a[1]).total_cmp(&c[0].distance(c[1]))) else { return };
    let len = w[0].distance(w[1]);
    if len < 26.0 {
        return;
    }
    let d = (w[1] - w[0]) / len * if forward { 1.0 } else { -1.0 };
    let (tip, n) = (w[0].lerp(w[1], 0.5) + d * size, d.rot90());
    let pts = vec![tip, tip - d * size * 2.0 + n * size, tip - d * size * 2.0 - n * size];
    b.painter.add(PathShape::convex_polygon(pts, color, Stroke::new(1.0, b.palette.frame_primary)));
}

/// Radius of a junction at the current zoom: symbols shrink before they cover the network.
fn node_radius(scene: &Scene, view: &View, size: f32) -> f32 {
    let Some(b) = scene.bounds.filter(|_| scene.nodes.len() > 1) else { return 5.0 * size };
    let area = (b.width() * view.scale) * (b.height() * view.scale).max(1.0);
    let spacing = (area.max(1.0) / scene.nodes.len() as f64).sqrt() as f32;
    (spacing * 0.12).clamp(1.2, 5.5) * size
}

pub fn network(b: &Brush<'_>, l: &Layers<'_>) {
    let (p, view, scene) = (b.palette, b.view, l.scene);
    let visible = view.bounds().expanded(view.distance(60.0));
    let r = node_radius(scene, view, l.prefs.symbol_size);
    let selection: HashSet<(Kind, &str)> = l.doc.selection.iter().map(|e| (e.kind, e.id.as_str())).collect();
    let selected = |kind: Kind, id: &str| selection.contains(&(kind, id));
    let focus = p.border_focus;

    for (i, a) in scene.areas.iter().enumerate().filter(|(_, a)| a.bounds.intersects(visible)) {
        let color = l.symbology.areas.color(i, p, b.scheme).unwrap_or(p.mint[4]);
        let pts = view.area(&a.polygon);
        let is_selected = selected(Kind::Subcatchment, &a.id);
        fill_polygon(b.painter, &pts, color.gamma_multiply(if is_selected { 0.45 } else { 0.22 }));
        let stroke = if is_selected { Stroke::new(2.5, focus) } else { Stroke::new(1.0, color) };
        b.painter.add(Shape::closed_line(pts, stroke));
        if let Some(to) = a.outlet {
            view.line(&[a.centroid, to]).iter().for_each(|piece| dashed(b, piece, Stroke::new(1.0, color)));
        }
    }

    let results = l.doc.epanet_results();
    for (i, link) in scene.links.iter().enumerate().filter(|(_, k)| k.bounds.intersects(visible)) {
        let color = l.symbology.links.color(i, p, b.scheme).unwrap_or(p.element_neutral);
        let pieces = view.line(&link.points);
        let draw = |stroke: Stroke| pieces.iter().for_each(|piece| b.line(piece.clone(), stroke));
        if let Some(h) = l.highlight.filter(|h| h.links.contains(&link.id)) {
            draw(Stroke::new(9.0, h.severity.color(p).gamma_multiply(0.45)));
        }
        if selected(link.kind, &link.id) {
            draw(Stroke::new(7.0, focus.gamma_multiply(0.55)));
        }
        let closed = match results.and_then(|x| x.link_state(&link.id, l.doc.period)) {
            Some(s) => s == LinkState::Closed,
            None => link.closed,
        };
        let width = (r * 0.6).clamp(1.3, 3.0);
        if closed {
            pieces.iter().for_each(|piece| dashed(b, piece, Stroke::new(width, p.element_inactive)));
        } else {
            draw(Stroke::new(width, color));
        }
        if !matches!(link.kind, Kind::Pipe | Kind::Conduit) && r > 1.5 {
            if let Some((at, angle)) = point_along(&link.points, 0.5) {
                let dir = Vec2::new(angle.cos() as f32, -angle.sin() as f32);
                let fill = if closed { p.element_disabled } else { color };
                b.device(link.kind, view.to_screen(at), dir, r.max(4.0) * 1.3, fill);
            }
        } else if l.prefs.show_arrows
            && !closed
            && r > 2.0
            && let Some(forward) = flow_direction(l.doc, &link.id)
        {
            pieces.iter().for_each(|piece| arrow(b, piece, forward, color, (r * 1.1).clamp(3.5, 6.0)));
        }
    }

    for (i, n) in scene.nodes.iter().enumerate().filter(|(_, n)| visible.contains(n.pos)) {
        let at = view.to_screen(n.pos);
        let size = if n.kind == Kind::Junction { r } else { r.max(3.5) * 1.15 };
        if let Some(h) = l.highlight.filter(|h| h.nodes.contains(&n.id)) {
            b.painter.circle_filled(at, size + 6.0, h.severity.color(p).gamma_multiply(0.45));
        }
        if selected(n.kind, &n.id) {
            b.painter.circle(at, size + 5.0, focus.gamma_multiply(0.35), Stroke::new(2.0, focus));
        }
        let fill = l.symbology.nodes.color(i, p, b.scheme).unwrap_or(match n.kind {
            Kind::Reservoir | Kind::Tank | Kind::Storage => p.blue[3],
            Kind::Outfall => p.teal[3],
            _ => p.frame_primary,
        });
        b.node(n.kind, at, size, fill);
    }

    for m in scene.marks.iter().filter(|m| visible.contains(m.pos)) {
        let at = view.to_screen(m.pos);
        let is_selected = selected(m.kind, &m.id);
        if m.kind == Kind::Label {
            let color = if is_selected { focus } else { p.element_active };
            let font = FontId::new(13.0, semibold_family());
            let rect = b.painter.text(at, Align2::LEFT_BOTTOM, &m.text, font, color);
            if is_selected {
                b.painter.rect_stroke(rect.expand(3.0), 2.0, Stroke::new(1.5, focus), StrokeKind::Outside);
            }
        } else {
            if is_selected {
                b.painter.circle_stroke(at, r.max(4.0) * 1.5 + 4.0, Stroke::new(2.0, focus));
            }
            b.node(m.kind, at, r.max(4.0), p.blue[2]);
        }
    }
    labels(b, l, &selection, visible, r);
}

/// Flow direction relative to the drawn direction; `None` without flow.
fn flow_direction(doc: &Document, id: &str) -> Option<bool> {
    use uyuflow_core::epanet::results::LinkParameter;
    use uyuflow_core::swmm::results::SwmmLinkParameter;
    let field = if doc.is_epanet() { Field::Link(LinkParameter::Flow) } else { Field::SwmmLink(SwmmLinkParameter::Flow) };
    field.value(doc, id, doc.period).filter(|q| q.abs() > 1e-6).map(|q| q > 0.0)
}

fn labels(b: &Brush<'_>, l: &Layers<'_>, selection: &HashSet<(Kind, &str)>, visible: BBox, r: f32) {
    const MOST: usize = 600;
    if r < 2.2 && selection.is_empty() {
        return;
    }
    let (p, prefs) = (b.palette, l.prefs);
    let mut space = LabelSpace::default();
    let mut left = MOST;
    let font = FontId::proportional(11.5);
    let back = p.frame_primary.gamma_multiply(0.78);
    // Map texts and symbols have their place already.
    for m in l.scene.marks.iter().filter(|m| m.kind == Kind::Label && visible.contains(m.pos)) {
        let text = b.painter.layout_no_wrap(m.text.clone(), FontId::new(13.0, semibold_family()), p.element_active);
        space.reserve(Align2::LEFT_BOTTOM.anchor_size(b.view.to_screen(m.pos), text.size()));
    }
    for n in l.scene.nodes.iter().filter(|n| visible.contains(n.pos)) {
        let size = if matches!(n.kind, Kind::Junction | Kind::Manhole) { r } else { 1.5 * r };
        space.reserve(Rect::from_center_size(b.view.to_screen(n.pos), Vec2::splat(2.0 * size)));
    }
    for k in l.scene.links.iter().filter(|k| !matches!(k.kind, Kind::Pipe | Kind::Conduit) && k.bounds.intersects(visible)) {
        if let Some((at, _)) = point_along(&k.points, 0.5) {
            space.reserve(Rect::from_center_size(b.view.to_screen(at), Vec2::splat(3.0 * r)));
        }
    }
    // The first free place of those given is used.
    let mut put = |text: String, places: &[(Pos2, Align2)], strong: bool| {
        if left == 0 || text.is_empty() {
            return;
        }
        let color = if strong { p.border_focus } else { p.element_active };
        let galley = b.painter.layout_no_wrap(text, font.clone(), color);
        let mut rects = places.iter().map(|(at, align)| align.anchor_size(*at, galley.size()));
        if let Some(rect) = rects.find(|rect| space.claim(rect.expand(1.0))) {
            left -= 1;
            b.painter.rect_filled(rect.expand2(vec2(2.0, 0.0)), 2.0, back);
            b.painter.galley(rect.min, galley, color);
        }
    };
    let text = |id: &str, value: Option<&f32>, show_id: bool| {
        let value = value.filter(|v| prefs.show_values && !v.is_nan()).map(|v| short(f64::from(*v)));
        match (show_id, value) {
            (true, Some(v)) => format!("{id}  {v}"),
            (true, None) => id.to_owned(),
            (false, v) => v.unwrap_or_default(),
        }
    };
    // Selected elements first, then sources, then everything else.
    let mut nodes: Vec<_> = l.scene.nodes.iter().enumerate().filter(|(_, n)| visible.contains(n.pos)).collect();
    let is_selected = |kind: Kind, id: &str| selection.contains(&(kind, id));
    nodes.sort_by_key(|(_, n)| match n.kind {
        _ if is_selected(n.kind, &n.id) => 0,
        Kind::Junction | Kind::Manhole => 2,
        _ => 1,
    });
    for (i, n) in nodes {
        let strong = is_selected(n.kind, &n.id);
        if strong || r >= 2.2 {
            let t = text(&n.id, l.symbology.nodes.values.get(i), prefs.show_node_labels || strong);
            let (at, d) = (b.view.to_screen(n.pos), if matches!(n.kind, Kind::Junction | Kind::Manhole) { r } else { 1.5 * r } + 3.0);
            put(
                t,
                &[
                    (at + vec2(d, 1.0 - d), Align2::LEFT_BOTTOM),
                    (at + vec2(d, d - 1.0), Align2::LEFT_TOP),
                    (at + vec2(-d, 1.0 - d), Align2::RIGHT_BOTTOM),
                    (at + vec2(-d, d - 1.0), Align2::RIGHT_TOP),
                ],
                strong,
            );
        }
    }
    for (i, k) in l.scene.links.iter().enumerate().filter(|(_, k)| k.bounds.intersects(visible)) {
        let strong = is_selected(k.kind, &k.id);
        let t = text(&k.id, l.symbology.links.values.get(i), prefs.show_link_labels || strong);
        if t.is_empty() {
            continue;
        }
        if let Some((at, _)) = point_along(&k.points, 0.5) {
            let (at, d) = (b.view.to_screen(at), if matches!(k.kind, Kind::Pipe | Kind::Conduit) { 4.0 } else { 1.5 * r + 3.0 });
            put(t, &[(at - vec2(0.0, d), Align2::CENTER_BOTTOM), (at + vec2(0.0, d), Align2::CENTER_TOP)], strong);
        }
    }
    for a in l.scene.areas.iter().filter(|_| prefs.show_node_labels).filter(|a| visible.contains(a.centroid)) {
        put(a.id.clone(), &[(b.view.to_screen(a.centroid), Align2::CENTER_CENTER)], is_selected(Kind::Subcatchment, &a.id));
    }
}

/// Number for a label: three significant digits are enough on a map.
pub fn short(v: f64) -> String {
    let a = v.abs();
    let decimals = if a >= 100.0 || a == 0.0 { 0 } else if a >= 10.0 { 1 } else if a >= 0.1 { 2 } else { 3 };
    uyuflow_core::util::fmt_trim(v, decimals)
}

/// Fills any simple polygon; egui itself only fills convex ones.
pub fn fill_polygon(painter: &Painter, points: &[Pos2], color: Color32) {
    let mut mesh = egui::Mesh::default();
    points.iter().for_each(|p| mesh.colored_vertex(*p, color));
    for t in ear_clip(points) {
        mesh.add_triangle(t[0], t[1], t[2]);
    }
    painter.add(Shape::mesh(mesh));
}

fn ear_clip(points: &[Pos2]) -> Vec<[u32; 3]> {
    let cross = |a: Pos2, b: Pos2, c: Pos2| (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
    let area: f32 = (0..points.len()).map(|i| {
        let (a, b) = (points[i], points[(i + 1) % points.len()]);
        a.x * b.y - b.x * a.y
    }).sum();
    let mut idx: Vec<u32> = (0..points.len() as u32).collect();
    if area < 0.0 {
        idx.reverse();
    }
    let at = |i: u32| points[i as usize];
    let mut out = Vec::with_capacity(points.len());
    while idx.len() > 3 {
        let n = idx.len();
        let ear = (0..n).find(|&i| {
            let (a, b, c) = (idx[(i + n - 1) % n], idx[i], idx[(i + 1) % n]);
            let (pa, pb, pc) = (at(a), at(b), at(c));
            cross(pa, pb, pc) > 0.0
                && !idx.iter().any(|&k| {
                    let q = at(k);
                    ![a, b, c].contains(&k)
                        && ![pa, pb, pc].contains(&q)
                        && cross(pa, pb, q) >= 0.0 && cross(pb, pc, q) >= 0.0 && cross(pc, pa, q) >= 0.0
                })
        });
        // Self-crossing outlines have no ear left; collinear points are dropped the same way.
        let i = ear.unwrap_or(0);
        if ear.is_some() {
            out.push([idx[(i + n - 1) % n], idx[i], idx[(i + 1) % n]]);
        }
        idx.remove(i);
    }
    if let [a, b, c] = idx[..] {
        out.push([a, b, c]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concave_polygons_are_filled_exactly() {
        let l_shape = [(0.0, 0.0), (4.0, 0.0), (4.0, 1.0), (1.0, 1.0), (1.0, 3.0), (0.0, 3.0)];
        let mut pts: Vec<Pos2> = l_shape.iter().map(|(x, y)| Pos2::new(*x, *y)).collect();
        for _ in 0..2 {
            let area: f32 = ear_clip(&pts).iter().map(|t| {
                let [a, b, c] = t.map(|i| pts[i as usize]);
                ((b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)).abs() / 2.0
            }).sum();
            assert!((area - 6.0).abs() < 1e-5, "{area}");
            pts.reverse();
        }
        assert!(ear_clip(&[]).is_empty());
        assert!(ear_clip(&[Pos2::ZERO; 2]).is_empty());
        // Crossing outline: must end and not panic.
        ear_clip(&[(0.0, 0.0), (2.0, 2.0), (2.0, 0.0), (0.0, 2.0), (1.0, 3.0)].map(|(x, y)| Pos2::new(x, y)));
    }

    #[test]
    fn labels_do_not_overlap() {
        let mut s = LabelSpace::default();
        let r = |x: f32, y: f32| Rect::from_min_size(Pos2::new(x, y), vec2(100.0, 14.0));
        assert!(s.claim(r(0.0, 0.0)));
        assert!(!s.claim(r(90.0, 10.0)));
        assert!(s.claim(r(0.0, 20.0)));
        assert!(s.claim(r(-150.0, 0.0)));
    }
}
