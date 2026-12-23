//! The top bar as title bar of the window: moving, resizing and the window buttons.

use egui::{
    Area, Color32, Context, CursorIcon, Id, Order, PointerButton, Pos2, Rect, ResizeDirection, Response, Sense, Shape, Stroke, StrokeKind, Ui,
    Vec2, ViewportBuilder, ViewportCommand, vec2,
};
use openbridge_egui::palette;

/// Who draws the window buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowBar {
    /// This application, at the right end.
    Own,
    /// macOS, on top of the left end. Name and menus of the application are in the menu bar of the system.
    Mac,
}

const BUTTON: f32 = 46.0;
/// Room for the three buttons of macOS, in points of the system.
const MAC_BUTTONS: f32 = 78.0;
/// Width of the edge that resizes the window, and of its corners.
const EDGE: f32 = 5.0;
const CORNER: f32 = 14.0;

impl WindowBar {
    pub const fn native() -> Self {
        if cfg!(target_os = "macos") { Self::Mac } else { Self::Own }
    }

    pub fn setup(self, window: ViewportBuilder) -> ViewportBuilder {
        match self {
            Self::Own => window.with_decorations(false),
            Self::Mac => window.with_fullsize_content_view(true).with_titlebar_shown(false).with_title_shown(false),
        }
    }

    /// Free space at the left end.
    pub fn left(self, ctx: &Context) -> f32 {
        let full = ctx.input(|i| i.viewport().fullscreen == Some(true));
        // The buttons do not grow with the size of this interface.
        if self == Self::Mac && !full { MAC_BUTTONS / ctx.zoom_factor() } else { 0.0 }
    }

    /// Width of the buttons at the right end.
    pub const fn right(self) -> f32 {
        if matches!(self, Self::Own) { 3.0 * BUTTON } else { 0.0 }
    }

    /// Minimize, maximize and close, for a layout from right to left.
    pub fn buttons(self, ui: &mut Ui) {
        if self != Self::Own {
            return;
        }
        ui.spacing_mut().item_spacing.x = 0.0;
        let maximized = is_maximized(ui.ctx());
        if button(ui, "Close window", Sign::Close).clicked() {
            ui.ctx().send_viewport_cmd(ViewportCommand::Close);
        }
        let (name, sign) = if maximized { ("Restore window", Sign::Restore) } else { ("Maximize window", Sign::Maximize) };
        if button(ui, name, sign).clicked() {
            ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!maximized));
        }
        if button(ui, "Minimize window", Sign::Minimize).clicked() {
            ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true));
        }
    }
}

fn is_maximized(ctx: &Context) -> bool {
    ctx.input(|i| i.viewport().maximized == Some(true))
}

/// Moves the window with the free parts of `bar`, and maximizes it with a double click. Call before the bar is filled.
pub fn move_area(ui: &Ui, bar: Rect) {
    let r = ui.interact(bar, Id::unique("window-bar"), Sense::click_and_drag());
    if r.double_clicked() {
        ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!is_maximized(ui.ctx())));
    } else if r.drag_started_by(PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Sign {
    Minimize,
    Maximize,
    Restore,
    Close,
}

fn button(ui: &mut Ui, name: &str, sign: Sign) -> Response {
    let p = palette(ui.ctx());
    let (rect, r) = ui.allocate_exact_size(vec2(BUTTON, ui.available_height()), Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    let active = r.hovered() || r.has_focus();
    let (fill, color) = match sign {
        // The red that Windows and most Linux desktops use here.
        Sign::Close if active => (Color32::from_rgb(0xC4, 0x2B, 0x1C), Color32::WHITE),
        _ if active => (p.element_active.gamma_multiply(0.12), p.element_active),
        _ => (Color32::TRANSPARENT, p.element_active),
    };
    ui.painter().rect_filled(rect, 0.0, fill);
    for shape in sign.shapes(rect.center(), color, ui.ctx().pixels_per_point()) {
        ui.painter().add(shape);
    }
    r.on_hover_text(name.trim_end_matches(" window"))
}

impl Sign {
    /// The window symbols of Windows 11: ten units wide, lines of one unit, aligned to whole pixels.
    fn shapes(self, center: Pos2, color: Color32, ppp: f32) -> Vec<Shape> {
        // One pixel up to 150 %; two would look heavy there.
        let w = (ppp + 0.25).floor().max(1.0);
        let size = (10.0 * ppp).round();
        let origin = (center.to_vec2() * ppp - Vec2::splat(size / 2.0)).round();
        // In pixels from the top left corner of the symbol, in the middle of the line.
        let at = |x: f32, y: f32| ((origin + vec2(x, y)) / ppp).to_pos2();
        let stroke = Stroke::new(w / ppp, color);
        let (near, far, unit) = (w / 2.0, size - w / 2.0, size / 10.0);
        // Points on a quarter of a circle; angles in degrees, clockwise from the right.
        let arc = |c: (f32, f32), r: f32, from: f32, to: f32| {
            (0..=8).map(move |i| {
                let a = (from + (to - from) * i as f32 / 8.0).to_radians();
                at(c.0 + r * a.cos(), c.1 + r * a.sin())
            })
        };
        let square = |top: f32, right: f32| {
            let (l, b, r) = (near + unit, far - unit, unit);
            let (t, e) = (top + unit, right - unit);
            let corners = [((l, t), 180.0), ((e, t), 270.0), ((e, b), 0.0), ((l, b), 90.0)];
            Shape::closed_line(corners.into_iter().flat_map(|(c, a)| arc(c, r, a, a + 90.0)).collect(), stroke)
        };
        let round_line = |a: Pos2, b: Pos2| {
            let end = |p| Shape::circle_filled(p, stroke.width / 2.0, color);
            // With thin lines the round ends cannot be seen and only blur.
            let ends = if w > 1.0 { vec![end(a), end(b)] } else { Vec::new() };
            std::iter::once(Shape::LineSegment { points: [a, b], stroke }).chain(ends).collect()
        };
        match self {
            Self::Minimize => {
                let y = (0.4 * size).round() + near;
                round_line(at(near, y), at(far, y))
            }
            Self::Maximize => vec![square(near, far)],
            Self::Restore => {
                // The window behind shows only its upper right edge, with a gap to the one in front.
                let step = (2.0 * unit).round();
                let (left, bottom, wide) = (step + near + unit, far - step - unit, 2.5 * unit);
                let behind = arc((left, near + unit), unit, 225.0, 270.0)
                    .chain(arc((far - wide, near + wide), wide, 270.0, 360.0))
                    .chain(arc((far - unit, bottom), unit, 0.0, 45.0))
                    .collect();
                vec![square(near + step, far - step), Shape::line(behind, stroke)]
            }
            Self::Close => {
                let mut v: Vec<Shape> = round_line(at(near, near), at(far, far));
                v.extend(round_line(at(near, far), at(far, near)));
                v
            }
        }
    }
}

/// Edges of a window without a frame of the system. Call last: they lie above everything else.
pub fn resize_edges(ctx: &Context) {
    if ctx.input(|i| i.viewport().fullscreen == Some(true)) || is_maximized(ctx) {
        return;
    }
    let w = ctx.content_rect();
    let strips = [
        Rect::from_min_max(w.left_top(), Pos2::new(w.right(), w.top() + EDGE)),
        Rect::from_min_max(Pos2::new(w.left(), w.bottom() - EDGE), w.right_bottom()),
        Rect::from_min_max(w.left_top(), Pos2::new(w.left() + EDGE, w.bottom())),
        Rect::from_min_max(Pos2::new(w.right() - EDGE, w.top()), w.right_bottom()),
    ];
    for (i, strip) in strips.into_iter().enumerate() {
        let area = Area::new(Id::unique(("window-edge", i))).order(Order::Foreground).fixed_pos(strip.min).constrain(false);
        area.show(ctx, |ui| {
            let r = ui.allocate_rect(strip, Sense::drag());
            let Some(at) = r.hover_pos().or(r.interact_pointer_pos()) else { return };
            let Some(d) = direction(w, at) else { return };
            ctx.set_cursor_icon(cursor(d));
            if r.drag_started_by(PointerButton::Primary) {
                ctx.send_viewport_cmd(ViewportCommand::BeginResize(d));
            }
        });
    }
    // Other systems draw a shadow; without one the window would have no outline before another dark one.
    if cfg!(target_os = "linux") {
        let layer = egui::LayerId::new(Order::Foreground, Id::unique("window-outline"));
        ctx.layer_painter(layer).rect_stroke(w, 0.0, Stroke::new(1.0, palette(ctx).border_outline), StrokeKind::Inside);
    }
}

fn direction(w: Rect, p: Pos2) -> Option<ResizeDirection> {
    use ResizeDirection::*;
    let on_edge = !w.shrink(EDGE).contains(p);
    let (left, right) = (p.x < w.left() + CORNER, p.x > w.right() - CORNER);
    let (top, bottom) = (p.y < w.top() + CORNER, p.y > w.bottom() - CORNER);
    on_edge.then_some(match (left, right, top, bottom) {
        (true, _, true, _) => NorthWest,
        (_, true, true, _) => NorthEast,
        (true, _, _, true) => SouthWest,
        (_, true, _, true) => SouthEast,
        (true, ..) => West,
        (_, true, ..) => East,
        (_, _, true, _) => North,
        _ => South,
    })
}

const fn cursor(d: ResizeDirection) -> CursorIcon {
    match d {
        ResizeDirection::North | ResizeDirection::South => CursorIcon::ResizeVertical,
        ResizeDirection::East | ResizeDirection::West => CursorIcon::ResizeHorizontal,
        ResizeDirection::NorthWest | ResizeDirection::SouthEast => CursorIcon::ResizeNwSe,
        ResizeDirection::NorthEast | ResizeDirection::SouthWest => CursorIcon::ResizeNeSw,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pictures of the symbols at usual scales, to compare them with those of the system.
    #[test]
    fn symbols_stay_inside_their_ten_units() {
        for ppp in [1.0, 1.25, 1.5, 1.75, 2.0, 3.0] {
            for sign in [Sign::Minimize, Sign::Maximize, Sign::Restore, Sign::Close] {
                let all = sign.shapes(Pos2::new(23.0, 22.0), Color32::WHITE, ppp);
                let r = all.iter().fold(Rect::NOTHING, |r, s| r.union(s.visual_bounding_rect()));
                assert!((r.width() - 10.0).abs() < 1.1, "{r:?} at {ppp}");
                assert!((r.center().x - 23.0).abs() < 0.6 && (r.center().y - 22.0).abs() < 1.2, "{r:?} at {ppp}");
            }
        }
    }

    #[test]
    fn edges_and_corners_resize_in_their_direction() {
        let w = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        let at = |x, y| direction(w, Pos2::new(x, y));
        assert_eq!(at(2.0, 300.0), Some(ResizeDirection::West));
        assert_eq!(at(400.0, 599.0), Some(ResizeDirection::South));
        assert_eq!(at(10.0, 1.0), Some(ResizeDirection::NorthWest));
        assert_eq!(at(799.0, 590.0), Some(ResizeDirection::SouthEast));
        assert_eq!(at(400.0, 300.0), None);
        assert_eq!(at(10.0, 10.0), None, "the corner is only its edge");
    }
}
