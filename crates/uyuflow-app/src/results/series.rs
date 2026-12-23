//! Values against time: stacked plots with one shared time axis.

use egui::{Align2, Color32, Pos2, Rect, Stroke, Vec2, pos2, vec2};

use super::data::{Clock, Line, Mark, Plot, Quantity, STATES};
use super::measured::Measured;
use super::plot::{Axis, Pen, fixed, nice_range, runs, series_style, step_decimals, stepped};
use super::{Rows, exact};
use crate::vector;

#[derive(Debug, Clone, Default)]
pub struct Figure {
    /// Seconds since the start of the simulation at each period.
    pub times: Vec<f64>,
    pub clock: Clock,
    pub plots: Vec<Plot>,
}

/// Where everything is on screen.
pub struct Frames {
    pub x: Axis,
    /// Axes of each plot and the step of its marks.
    pub plots: Vec<(Rect, Axis, f64)>,
}

/// What is emphasised in a drawing.
#[derive(Default, Clone, Copy)]
pub struct Look<'a> {
    pub now: Option<usize>,
    pub pointed: Option<usize>,
    /// Plot and line below the pointer in the list of values.
    pub hot: Option<(usize, usize)>,
    pub measured: &'a [Measured],
}

pub const LEAST_HEIGHT: f32 = 92.0;

impl Figure {
    pub fn new(times: &[i64], clock: Clock, plots: Vec<Plot>) -> Self {
        Self { times: times.iter().map(|t| *t as f64).collect(), clock, plots }
    }

    /// Time shown when nothing is zoomed.
    pub fn span(&self) -> (f64, f64) {
        let (Some(first), Some(last)) = (self.times.first(), self.times.last()) else { return (0.0, 1.0) };
        let step = self.times.get(1).map_or(3600.0, |t| t - first);
        // Drainage results start one step late; the axis still starts with the simulation.
        let lo = if *first <= 2.0 * step { 0.0 } else { *first };
        if *last > lo { (lo, *last) } else { (lo - step, lo + step) }
    }

    pub fn nearest(&self, t: f64) -> Option<usize> {
        let i = self.times.partition_point(|x| *x < t);
        let near = |i: usize| self.times.get(i).map(|x| (i, (x - t).abs()));
        [i.checked_sub(1).and_then(near), near(i)].into_iter().flatten().min_by(|a, b| a.1.total_cmp(&b.1)).map(|n| n.0)
    }

    fn range(&self, plot: &Plot, window: (f64, f64), measured: &[Measured]) -> (f64, f64) {
        if plot.quantity == Some(Quantity::Status) {
            return (0.0, 2.0);
        }
        let from = self.times.partition_point(|t| *t < window.0).saturating_sub(1);
        let to = (self.times.partition_point(|t| *t <= window.1) + 1).min(self.times.len());
        let values = plot.lines.iter().flat_map(|l| l.values.get(from..to).unwrap_or_default().iter().copied());
        let seen = measured.iter().filter(|m| plot.shows(m)).flat_map(|m| &m.points);
        let seen = seen.filter(|(t, _)| (window.0..=window.1).contains(t)).map(|p| p.1);
        let (lo, hi) = uyuflow_core::series::finite_range(values.chain(seen)).unwrap_or((0.0, 1.0));
        // Close enough to zero to show it; columns always stand on it.
        let near_zero = lo > 0.0 && lo < 0.35 * hi;
        if near_zero || plot.mark == Mark::Columns { (lo.min(0.0), hi.max(0.0)) } else { (lo, hi) }
    }

    pub fn layout(&self, pen: &Pen, area: Rect, zoom: Option<(f64, f64)>, measured: &[Measured]) -> Frames {
        let window = zoom.unwrap_or_else(|| self.span());
        let head = pen.row() + 5.0;
        let foot = pen.row() + 6.0;
        let n = self.plots.len().max(1) as f32;
        let height = (area.height() - foot) / n;
        let plot_height = height - head - 8.0;
        let marks = (plot_height / (pen.row() * 1.9)).clamp(2.0, 8.0) as usize;
        let ranges: Vec<((f64, f64), f64)> = self.plots.iter().map(|p| match p.quantity {
            Some(Quantity::Status) => ((-0.15, 2.15), 1.0),
            _ => nice_range(self.range(p, window, measured), marks),
        }).collect();
        // One left edge for all plots, wide enough for the longest number.
        let widest = |(p, (r, step)): (&Plot, &((f64, f64), f64))| {
            if p.quantity == Some(Quantity::Status) {
                return pen.width("Closed");
            }
            let d = step_decimals(*step);
            pen.width(&fixed(r.0, d)).max(pen.width(&fixed(r.1, d)))
        };
        let left = self.plots.iter().zip(&ranges).map(widest).fold(24.0, f32::max) + 10.0;
        let (x0, x1) = (area.left() + left, area.right() - 14.0);
        let plots = ranges.iter().enumerate().map(|(i, (range, step))| {
            let top = area.top() + i as f32 * height + head;
            let rect = Rect::from_min_max(pos2(x0, top), pos2(x1, top + plot_height));
            (rect, Axis::new(*range, [rect.bottom(), rect.top()]), *step)
        });
        Frames { x: Axis::new(window, [x0, x1]), plots: plots.collect() }
    }

    pub fn paint(&self, pen: &Pen, frames: &Frames, look: Look<'_>) {
        let last = self.plots.len().saturating_sub(1);
        let now = look.now.and_then(|p| self.times.get(p)).filter(|t| (frames.x.lo..=frames.x.hi).contains(t));
        let pill = now.zip(frames.plots.last()).map(|(t, (rect, ..))| self.pill(pen, frames.x.at(*t), rect, *t));
        for (i, (plot, (rect, y, step))) in self.plots.iter().zip(&frames.plots).enumerate() {
            pen.painter.text(
                pos2(rect.left(), rect.top() - 4.0), Align2::LEFT_BOTTOM, plot.heading(), pen.bold.clone(), pen.p.element_active,
            );
            pen.time_grid(*rect, &frames.x, &self.clock, i == last, pill.as_ref().map(|p| p.0));
            let d = step_decimals(*step);
            let states = plot.quantity == Some(Quantity::Status);
            pen.y_grid(*rect, y, *step, |v| if states { STATES[v.clamp(0.0, 2.0) as usize].into() } else { fixed(v, d) });
            if y.lo < 0.0 && y.hi > 0.0 && !states {
                pen.segment(pos2(rect.left(), y.at(0.0)), pos2(rect.right(), y.at(0.0)), 1.0, pen.p.tick_secondary);
            }
            let inner = pen.clipped(rect.expand2(vec2(0.0, 2.0)));
            for l in plot.limits.iter().filter(|l| (y.lo..=y.hi).contains(&l.value)) {
                let at = y.at(l.value);
                inner.reference(pos2(rect.left(), at), pos2(rect.right(), at), pen.p.element_neutral);
                // Below the line when there is no room above it.
                let (dy, align) = if at - rect.top() > pen.row() { (-2.0, Align2::RIGHT_BOTTOM) } else { (2.0, Align2::RIGHT_TOP) };
                inner.label(pos2(rect.right() - 4.0, at + dy), align, &format!("{} {}", l.name, fixed(l.value, 2)), pen.p.element_neutral);
            }
            for (k, line) in plot.lines.iter().enumerate() {
                let hot = look.hot == Some((i, k));
                self.line(&inner, line, plot.mark, frames, y, hot);
                for m in look.measured.iter().filter(|m| plot.shows(m) && Some(&m.element) == line.element.as_ref()) {
                    points(&inner, m, &frames.x, y, series_style(pen.p, line.slot).0);
                }
            }
            if let Some(t) = look.pointed.and_then(|p| self.times.get(p)) {
                let at = frames.x.at(*t);
                pen.segment(pos2(at, rect.top()), pos2(at, rect.bottom()), 1.0, pen.p.tick_primary);
                self.dots(&inner, plot, look.pointed, frames, y);
            }
        }
        if let (Some(t), Some((first, ..)), Some((rect, text))) = (now, frames.plots.first(), pill) {
            let (style, x) = (&pen.p.selected, frames.x.at(*t));
            pen.segment(pos2(x, first.top()), pos2(x, rect.top()), 1.5, style.border.0[0]);
            pen.painter.rect(rect, 3.0, style.background.0[0], Stroke::new(1.0, style.border.0[0]), egui::StrokeKind::Inside);
            pen.painter.galley(rect.min + vec2(5.0, 1.0), text, style.on[0]);
        }
    }

    /// Place and text of the label that names the period on the map.
    fn pill(&self, pen: &Pen, x: f32, plot: &Rect, t: f64) -> (Rect, std::sync::Arc<egui::Galley>) {
        let text = pen.galley(self.clock.label(t as i64), pen.p.selected.on[0]);
        let size = text.size() + vec2(10.0, 2.0);
        let left = (x - size.x / 2.0).min(pen.painter.clip_rect().right() - size.x - 1.0).max(plot.left() - 3.0);
        (Rect::from_min_size(pos2(left, plot.bottom() + 3.0), size), text)
    }

    fn line(&self, pen: &Pen, line: &Line, mark: Mark, frames: &Frames, y: &Axis, hot: bool) {
        let (color, dash) = series_style(pen.p, line.slot);
        let width = if hot { 3.5 } else { 2.0 };
        if mark == Mark::Columns {
            let step = self.times.windows(2).map(|w| w[1] - w[0]).fold(f64::MAX, f64::min).min(frames.x.hi - frames.x.lo);
            let w = ((step * frames.x.scale()) as f32 - 2.0).clamp(1.0, 24.0);
            for (t, v) in self.times.iter().zip(&line.values).filter(|(_, v)| v.is_finite() && **v != 0.0) {
                let (x, y0, y1) = (frames.x.at(*t), y.at(0.0), y.at(*v));
                pen.painter.rect_filled(Rect::from_x_y_ranges(x - w / 2.0..=x + w / 2.0, y1.min(y0)..=y1.max(y0)), 0.0, color);
            }
            return;
        }
        for run in runs(&self.times, &line.values, &frames.x, y) {
            match run[..] {
                [p] => pen.dot(p, color),
                _ if mark == Mark::Steps => pen.line(&stepped(&run), width, color, dash),
                _ => pen.line(&run, width, color, dash),
            }
        }
    }

    fn dots(&self, pen: &Pen, plot: &Plot, period: Option<usize>, frames: &Frames, y: &Axis) {
        let Some((p, t)) = period.and_then(|p| Some((p, self.times.get(p)?))) else { return };
        for l in plot.lines.iter().filter(|_| plot.mark != Mark::Columns) {
            if let Some(v) = l.values.get(p).filter(|v| v.is_finite()) {
                pen.dot(pos2(frames.x.at(*t), y.at(*v)), series_style(pen.p, l.slot).0);
            }
        }
    }

    /// One row per report time.
    pub fn rows(&self) -> Rows {
        let mut head = vec!["Time".to_owned(), "Elapsed (h)".to_owned()];
        for p in &self.plots {
            let unit = if p.unit.is_empty() { String::new() } else { format!(" ({})", p.unit) };
            head.extend(p.lines.iter().map(|l| {
                if l.element.is_some() { format!("{} {}{unit}", l.name, p.title.to_lowercase()) } else { format!("{}{unit}", l.name) }
            }));
        }
        let mut out = vec![head];
        for (i, t) in self.times.iter().enumerate() {
            let mut row = vec![self.clock.label(*t as i64), exact(t / 3600.0)];
            for p in &self.plots {
                let value = |l: &Line| l.values.get(i).copied().unwrap_or(f64::NAN);
                row.extend(p.lines.iter().map(|l| {
                    if p.quantity == Some(Quantity::Status) { p.text(value(l), 0) } else { exact(value(l)) }
                }));
            }
            out.push(row);
        }
        out
    }

    /// Drawing for paper with the names of the lines below.
    pub fn picture(&self, title: &str, zoom: Option<(f64, f64)>, measured: &[Measured]) -> String {
        let height = 90.0 + self.plots.len() as f32 * if self.plots.len() == 1 { 420.0 } else { 240.0 };
        vector::draw(vec2(1000.0, height), &|_| None, |ui| {
            let area = ui.max_rect().shrink(14.0);
            let pen = Pen::new(ui, openbridge_egui::palette(ui.ctx()).frame_primary);
            pen.painter.text(area.min, Align2::LEFT_TOP, title, pen.bold.clone(), pen.p.element_active);
            let names = names(&self.plots);
            let bottom = area.bottom() - legend(&pen, Rect::from_min_max(pos2(area.left(), 0.0), area.max), &names, true) - 8.0;
            let body = Rect::from_min_max(area.min + vec2(0.0, 24.0), pos2(area.right(), bottom));
            let frames = self.layout(&pen, body, zoom, measured);
            self.paint(&pen, &frames, Look { measured, ..Default::default() });
            legend(&pen, Rect::from_min_max(pos2(frames.x.px[0], bottom + 8.0), area.max), &names, false);
        })
    }
}

impl Plot {
    pub fn shows(&self, m: &Measured) -> bool {
        self.quantity == Some(m.quantity) && self.lines.iter().any(|l| l.element.as_ref() == Some(&m.element))
    }
}

/// Measured values as open circles, no more than one per two pixels.
fn points(pen: &Pen, m: &Measured, x: &Axis, y: &Axis, color: Color32) {
    let mut last = pos2(f32::MIN, 0.0);
    for (t, v) in m.points.iter().filter(|(t, _)| (x.lo..=x.hi).contains(t)) {
        let at: Pos2 = pos2(x.at(*t), y.at(*v));
        if at.distance(last) >= 2.0 {
            pen.painter.circle(at, 3.5, pen.surface, Stroke::new(1.5, color));
            last = at;
        }
    }
}

/// Every line once, although it may appear in several plots.
fn names(plots: &[Plot]) -> Vec<(String, usize)> {
    let mut out: Vec<(String, usize)> = Vec::new();
    for l in plots.iter().flat_map(|p| &p.lines) {
        if !out.iter().any(|(n, s)| *n == l.name && *s == l.slot) {
            out.push((l.name.clone(), l.slot));
        }
    }
    out
}

pub const KEY: Vec2 = vec2(22.0, 10.0);

/// Sample of a line as drawn in the plot.
pub fn key(pen: &Pen, rect: Rect, slot: usize, mark: Mark) {
    let (color, dash) = series_style(pen.p, slot);
    if mark == Mark::Columns {
        pen.painter.rect_filled(Rect::from_center_size(rect.center(), Vec2::splat(9.0)), 0.0, color);
    } else {
        pen.line(&[rect.left_center(), rect.right_center()], 2.5, color, dash);
    }
}

/// Names of the lines in rows from left to right. Returns the height; `measure` paints nothing.
pub fn legend(pen: &Pen, area: Rect, names: &[(String, usize)], measure: bool) -> f32 {
    let (mut x, mut y) = (area.left(), area.top());
    for (name, slot) in names {
        let galley = pen.galley(name.as_str(), pen.p.element_active);
        let width = KEY.x + 6.0 + galley.size().x + 18.0;
        if x + width > area.right() && x > area.left() {
            (x, y) = (area.left(), y + pen.row() + 4.0);
        }
        if !measure {
            key(pen, Rect::from_min_size(pos2(x, y + (pen.row() - KEY.y) / 2.0), KEY), *slot, Mark::Line);
            pen.painter.galley(pos2(x + KEY.x + 6.0, y), galley, pen.p.element_active);
        }
        x += width;
    }
    y - area.top() + pen.row()
}

