//! The whole network in a corner of the map, with a frame around the part in view. Click or drag it to go elsewhere.

use egui::{CursorIcon, Id, Rect, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use openbridge_egui::palette;
use uyuflow_core::geometry::Point2;

use super::view::View;
use crate::scene::Scene;

const SIZE: egui::Vec2 = vec2(200.0, 140.0);

#[derive(Default)]
pub struct Overview {
    /// Revision of the model, place, colour and the lines for them.
    drawn: Option<(u64, Rect, egui::Color32, Vec<Shape>)>,
}

impl Overview {
    pub fn show(&mut self, ui: &Ui, view: &mut View, scene: &Scene, revision: u64) {
        let Some(bounds) = scene.bounds else { return };
        let map = view.rect;
        // On a small map it would hide what one is looking at.
        if map.width() < 2.5 * SIZE.x || map.height() < 2.5 * SIZE.y {
            return;
        }
        let rect = Rect::from_min_size(pos2(map.right() - SIZE.x - 10.0, map.top() + 10.0), SIZE);
        let r = ui.interact(rect, Id::unique("overview map"), Sense::click_and_drag()).on_hover_cursor(CursorIcon::Crosshair);
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "Overview map"));

        let mut small = View { rect: rect.shrink(1.0), ..View::default() };
        small.fit(bounds, 10.0);
        if let Some(at) = r.interact_pointer_pos().filter(|_| r.clicked() || r.dragged()) {
            view.center = small.to_model(at.clamp(rect.min, rect.max));
        }

        let p = palette(ui.ctx());
        let painter = ui.painter_at(rect);
        painter.rect(rect, 4.0, p.container_global, Stroke::new(1.0, p.border_outline), StrokeKind::Inside);
        let same = self.drawn.as_ref().is_some_and(|d| d.0 == revision && d.1 == rect && d.2 == p.element_neutral);
        if !same {
            let stroke = Stroke::new(1.0, p.element_neutral);
            let lines = scene.links.iter().flat_map(|l| small.line(&l.points)).map(|l| Shape::line(thinned(l), stroke));
            let dots = scene.nodes.iter().filter(|_| scene.links.is_empty());
            let dots = dots.map(|n| Shape::circle_filled(small.to_screen(n.pos), 1.5, p.element_neutral));
            self.drawn = Some((revision, rect, p.element_neutral, lines.chain(dots).collect()));
        }
        if let Some(d) = &self.drawn {
            painter.extend(d.3.iter().cloned());
        }
        let b = view.bounds();
        let corners = [(b.min_x, b.max_y), (b.max_x, b.min_y)].map(|(x, y)| small.to_screen(Point2::new(x, y)));
        // Kept inside, so that the frame can also be seen when it surrounds everything.
        let frame = Rect::from_two_pos(corners[0], corners[1]).intersect(rect.shrink(3.0));
        let fill = p.border_focus.gamma_multiply(0.12);
        if frame.is_positive() {
            let frame = Rect::from_center_size(frame.center(), frame.size().max(vec2(4.0, 4.0)));
            painter.rect(frame, 0.0, fill, Stroke::new(1.5, p.border_focus), StrokeKind::Inside);
        }
    }
}

/// Bends closer than a point cannot be seen at this size.
fn thinned(mut line: Vec<egui::Pos2>) -> Vec<egui::Pos2> {
    let n = line.len();
    let (mut i, mut last) = (0, None);
    line.retain(|q| {
        i += 1;
        let keep = i == 1 || i == n || last.is_none_or(|l: egui::Pos2| l.distance(*q) >= 1.0);
        if keep {
            last = Some(*q);
        }
        keep
    });
    line
}
