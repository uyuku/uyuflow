//! Pump and system curves of a lift station.

use egui::{Align2, Color32, Pos2, Rect, Sense, Ui, pos2, vec2};
use openbridge_egui::palette;
use uyuflow_core::geometry::Point2;
use uyuflow_core::swmm::lift_station::Charts;

use crate::results::plot::{Axis, Dash, Pen, fixed, nice_range, value_tip, step_decimals};

const LEFT: f32 = 52.0;
const BOTTOM: f32 = 40.0;

fn value_at(line: &[Point2], x: f64) -> Option<f64> {
    line.windows(2).find(|w| (w[0].x..=w[1].x).contains(&x)).map(|w| {
        let t = if w[1].x > w[0].x { (x - w[0].x) / (w[1].x - w[0].x) } else { 0.0 };
        w[0].y + (w[1].y - w[0].y) * t
    })
}

pub fn show(ui: &mut Ui, c: &Charts, duty_pumps: u32, height: f32) {
    let efficiency = c.efficiency.len() >= 2;
    let share = if efficiency { 0.70 } else { 1.0 };
    let x_end = c.system_stop.last().map_or(1.0, |p| p.x);
    let (x_range, x_step) = nice_range((0.0, x_end), 8);
    let x_range = (0.0, x_range.1.min(x_end * 1.02).max(x_end));
    let top = heads(ui, c, x_range, x_step, (height * share - 8.0).max(180.0));
    if efficiency {
        efficiencies(ui, c, duty_pumps, x_range, x_step, (height * (1.0 - share) - 8.0).max(110.0), top);
    }
}

/// Name of a line next to a sample of it.
fn key(pen: &Pen, at: &mut Pos2, name: &str, color: Color32, dash: Dash) {
    pen.line(&[*at, *at + vec2(18.0, 0.0)], 2.0, color, dash);
    let r = pen.text(*at + vec2(23.0, 0.0), Align2::LEFT_CENTER, name, pen.p.element_active);
    at.x = r.right() + 16.0;
}

fn heads(ui: &mut Ui, c: &Charts, x_range: (f64, f64), x_step: f64, height: f32) -> Rect {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let p = palette(ui.ctx());
    let pen = Pen::new(ui, p.container_global);
    let (pump, system) = (p.series[0], p.series[1]);
    let mut at = rect.left_top() + vec2(LEFT, 10.0);
    key(&pen, &mut at, "Pumps", pump, Dash::Solid);
    key(&pen, &mut at, "System at stop level", system, Dash::Solid);
    key(&pen, &mut at, "System at start level", system, Dash::Dashed);

    let plot = Rect::from_min_max(rect.min + vec2(LEFT, 26.0), rect.max - vec2(12.0, BOTTOM));
    let top = c.pumps.iter().flatten().chain(&c.system_stop).map(|q| q.y).fold(0.0, f64::max);
    let (y_range, y_step) = nice_range((0.0, top), 6);
    let (x, y) = (Axis::new(x_range, [plot.left(), plot.right()]), Axis::new(y_range, [plot.bottom(), plot.top()]));
    let name = |step: f64| move |v: f64| fixed(v, step_decimals(step));
    pen.y_grid(plot, &y, y_step, name(y_step));
    pen.x_grid(plot, &x, x_step, name(x_step));
    pen.upright(pos2(rect.left() + 8.0, plot.center().y), "Head, m", p.element_neutral);
    pen.text(pos2(plot.center().x, rect.bottom() - 4.0), Align2::CENTER_BOTTOM, "Flow, L/s", p.element_neutral);

    let inside = pen.clipped(plot.expand(1.0));
    let to_screen = |line: &[Point2]| -> Vec<Pos2> { line.iter().map(|q| pos2(x.at(q.x), y.at(q.y))).collect() };
    if let Some((lo, hi)) = c.allowed {
        // Outside the range the manufacturer allows.
        for (a, b) in [(x_range.0, lo), (hi, x_range.1)] {
            if b > a {
                let shade = Rect::from_x_y_ranges(x.at(a)..=x.at(b), plot.y_range());
                inside.painter.rect_filled(shade, 0.0, p.element_neutral.gamma_multiply(0.14));
            }
        }
    }
    inside.line(&to_screen(&c.system_start), 2.0, system, Dash::Dashed);
    inside.line(&to_screen(&c.system_stop), 2.0, system, Dash::Solid);
    for (i, line) in c.pumps.iter().enumerate() {
        inside.line(&to_screen(line), 2.0, pump, Dash::Solid);
        if c.pumps.len() > 1
            && let Some(end) = line.iter().rev().find(|q| x_range.0 <= q.x && q.x <= x_range.1)
        {
            let text = if i == 0 { "1 pump".into() } else { format!("{} pumps", i + 1) };
            let at = pos2(x.at(end.x) - 4.0, y.at(end.y) - 6.0);
            inside.label(at, Align2::RIGHT_BOTTOM, &text, p.element_active);
        }
    }
    let mark = |q: Point2, name: &str, color: Color32, above: bool| {
        let at = pos2(x.at(q.x), y.at(q.y));
        pen.dot(at, color);
        let text = format!("{name}: {:.2} L/s, {:.2} m", q.x, q.y);
        let right = at.x + pen.width(&text) + 14.0 > plot.right();
        let (dx, dy) = (if right { -10.0 } else { 10.0 }, if above { -12.0 } else { 14.0 });
        pen.label(at + vec2(dx, dy), if right { Align2::RIGHT_CENTER } else { Align2::LEFT_CENTER }, &text, p.element_active);
    };
    if let Some(q) = c.design {
        // Two marks on the same spot would hide each other's text.
        let below = c.duty.is_none_or(|d| d.y >= q.y);
        mark(q, "Needed", p.element_neutral, !below);
        if let Some(d) = c.duty {
            mark(d, "Duty point", p.element_active, below);
        }
    } else if let Some(d) = c.duty {
        mark(d, "Duty point", p.element_active, true);
    }

    if let Some(at) = r.hover_pos().filter(|q| plot.contains(*q)) {
        let q = x.value(at.x);
        pen.segment(pos2(at.x, plot.top()), pos2(at.x, plot.bottom()), 1.0, p.element_neutral);
        let mut text = format!("{q:.2} L/s");
        for (i, line) in c.pumps.iter().enumerate() {
            if let Some(h) = value_at(line, q) {
                text += &format!("\n{} running: {h:.2} m", if i == 0 { "1 pump".into() } else { format!("{} pumps", i + 1) });
            }
        }
        for (name, line) in [("System at stop level", &c.system_stop), ("System at start level", &c.system_start)] {
            if let Some(h) = value_at(line, q) {
                text += &format!("\n{name}: {h:.2} m");
            }
        }
        value_tip(&r, text);
    }
    plot
}

/// Efficiency has its own diagram, with the flow of all duty pumps on the same axis as above.
fn efficiencies(ui: &mut Ui, c: &Charts, duty_pumps: u32, x_range: (f64, f64), x_step: f64, height: f32, above: Rect) {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let p = palette(ui.ctx());
    let pen = Pen::new(ui, p.container_global);
    let plot = Rect::from_min_max(pos2(above.left(), rect.top() + 8.0), pos2(above.right(), rect.bottom() - BOTTOM));
    let n = f64::from(duty_pumps.max(1));
    let line: Vec<Point2> = c.efficiency.iter().map(|q| Point2::new(q.x * n, q.y)).collect();
    let (y_range, y_step) = nice_range((0.0, line.iter().map(|q| q.y).fold(0.0, f64::max)), 4);
    let (x, y) = (Axis::new(x_range, [plot.left(), plot.right()]), Axis::new(y_range, [plot.bottom(), plot.top()]));
    pen.y_grid(plot, &y, y_step, |v| fixed(v, step_decimals(y_step)));
    pen.x_grid(plot, &x, x_step, |v| fixed(v, step_decimals(x_step)));
    pen.upright(pos2(rect.left() + 8.0, plot.center().y), "Efficiency, %", p.element_neutral);
    let title = if duty_pumps > 1 { "Flow of all duty pumps, L/s" } else { "Flow, L/s" };
    pen.text(pos2(plot.center().x, rect.bottom() - 4.0), Align2::CENTER_BOTTOM, title, p.element_neutral);
    let points: Vec<Pos2> = line.iter().map(|q| pos2(x.at(q.x), y.at(q.y))).collect();
    pen.clipped(plot.expand(1.0)).line(&points, 2.0, p.series[2], Dash::Solid);
    if let Some((d, e)) = c.duty.and_then(|d| Some((d, value_at(&line, d.x)?))) {
        let at = pos2(x.at(d.x), y.at(e));
        pen.dot(at, p.element_active);
        pen.label(at + vec2(10.0, 14.0), Align2::LEFT_CENTER, &format!("{e:.1} % at the duty point"), p.element_active);
    }
    if let Some(at) = r.hover_pos().filter(|q| plot.contains(*q)) {
        let q = x.value(at.x);
        pen.segment(pos2(at.x, plot.top()), pos2(at.x, plot.bottom()), 1.0, p.element_neutral);
        if let Some(e) = value_at(&line, q) {
            value_tip(&r, format!("{q:.2} L/s\n{e:.1} %"));
        }
    }
}
