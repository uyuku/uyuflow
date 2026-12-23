//! Painting of charts: scales, tick marks, lines and areas.

use std::ops::Range;
use std::sync::Arc;

use egui::text::LayoutJob;
use egui::{Align2, Color32, FontId, Galley, Mesh, Painter, Pos2, Rect, Shape, Stroke, TextStyle, Ui, pos2, vec2};
use openbridge_egui::{Palette, palette, theme::semibold_family};

use super::data::Clock;

/// Linear scale between values and pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Axis {
    pub lo: f64,
    pub hi: f64,
    /// Pixels of `lo` and `hi`.
    pub px: [f32; 2],
}

impl Axis {
    pub fn new(range: (f64, f64), px: [f32; 2]) -> Self {
        let (lo, hi) = range;
        // A constant value still needs some height.
        let (lo, hi) = if hi > lo { (lo, hi) } else { (lo - 0.5, lo + 0.5) };
        Self { lo, hi, px }
    }

    pub fn at(&self, v: f64) -> f32 {
        let t = (v - self.lo) / (self.hi - self.lo);
        self.px[0] + (t * f64::from(self.px[1] - self.px[0])) as f32
    }

    pub fn value(&self, px: f32) -> f64 {
        self.lo + f64::from(px - self.px[0]) / f64::from(self.px[1] - self.px[0]) * (self.hi - self.lo)
    }

    /// Pixels per unit.
    pub fn scale(&self) -> f64 {
        f64::from((self.px[1] - self.px[0]).abs()) / (self.hi - self.lo)
    }
}

/// Step of 1, 2 or 5 times a power of ten that divides `span` into at most `n` parts.
pub fn nice_step(span: f64, n: usize) -> f64 {
    let raw = span / n.max(1) as f64;
    if !(raw.is_finite() && raw > 0.0) {
        return 1.0;
    }
    let unit = 10f64.powf(raw.log10().floor());
    // The tolerance keeps exact divisions from rounding up a step.
    let factor = [1.0, 2.0, 5.0, 10.0].into_iter().find(|f| f * unit >= raw * 0.999_999).unwrap_or(10.0);
    factor * unit
}

/// Value under the pointer in a chart. It follows the pointer, where a tooltip would wait until the pointer rests.
pub fn value_tip(r: &egui::Response, text: String) {
    let tip = egui::Tooltip::always_open(r.ctx.clone(), r.layer_id, r.id.with("readout"), egui::PopupAnchor::Pointer);
    tip.gap(16.0).show(|ui| ui.label(text));
}

/// Range widened to whole steps, and the step.
pub fn nice_range(range: (f64, f64), n: usize) -> ((f64, f64), f64) {
    let (mut lo, mut hi) = range;
    if hi - lo < 1e-9 * hi.abs().max(lo.abs()).max(1e-3) {
        // A constant quantity: room above and below instead of rounding noise blown up.
        let room = if lo == 0.0 { 1.0 } else { lo.abs() * 0.05 };
        (lo, hi) = if lo == 0.0 { (0.0, room) } else { (lo - room, hi + room) };
    }
    let step = nice_step(hi - lo, n);
    let whole = |v: f64, f: fn(f64) -> f64| f(v / step + if f(0.5) == 0.0 { 1e-9 } else { -1e-9 }) * step;
    ((whole(lo, f64::floor), whole(hi, f64::ceil)), step)
}

/// Multiples of `step` within the range.
pub fn ticks(range: (f64, f64), step: f64) -> impl Iterator<Item = f64> {
    let first = (range.0 / step - 1e-6).ceil() as i64;
    let last = (range.1 / step + 1e-6).floor() as i64;
    (first..=last.min(first + 200)).map(move |i| i as f64 * step)
}

/// Decimals that tell neighbouring tick marks apart.
pub fn step_decimals(step: f64) -> usize {
    (-(step * 1.000_001).log10().floor()).clamp(0.0, 9.0) as usize
}

/// Decimals for a column of values whose largest size is `max`.
pub fn decimals(max: f64) -> usize {
    match max.abs() {
        m if m >= 10_000.0 => 1,
        m if m > 0.0 && m < 1.0 => (2.0 - m.log10().floor()).min(6.0) as usize,
        _ => 2,
    }
}

/// Fixed decimals without a negative zero; a dash where there is no value.
pub fn fixed(v: f64, decimals: usize) -> String {
    if !v.is_finite() {
        return "–".into();
    }
    let s = format!("{v:.decimals$}");
    match s.strip_prefix('-') {
        Some(rest) if rest.bytes().all(|b| b == b'0' || b == b'.') => rest.into(),
        Some(rest) => format!("−{rest}"),
        None => s,
    }
}

/// Short form of a single value.
pub fn short(v: f64) -> String {
    fixed(v, decimals(v))
}

const MINUTE: i64 = 60;
const HOUR: i64 = 3600;
pub const DAY: i64 = 86_400;
const TIME_STEPS: [i64; 21] = [
    1, 5, 15, 30, MINUTE, 2 * MINUTE, 5 * MINUTE, 10 * MINUTE, 15 * MINUTE, 30 * MINUTE, HOUR, 2 * HOUR, 3 * HOUR,
    6 * HOUR, 12 * HOUR, DAY, 2 * DAY, 7 * DAY, 14 * DAY, 28 * DAY, 91 * DAY,
];

/// Interval between time marks that gives at most `n` of them.
pub fn time_step(span: f64, n: usize) -> i64 {
    let n = n.max(1) as f64;
    TIME_STEPS.into_iter().find(|s| span / *s as f64 <= n).unwrap_or(((span / n / 365e0 / DAY as f64).ceil() as i64) * 365 * DAY)
}

/// How a line is drawn when there are more lines than colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dash {
    Solid,
    Dashed,
    Dotted,
}

/// Colour and dash of the `slot`-th series.
pub fn series_style(p: &Palette, slot: usize) -> (Color32, Dash) {
    let n = p.series.len();
    (p.series[slot % n], [Dash::Solid, Dash::Dashed, Dash::Dotted][(slot / n) % 3])
}

/// Part of an axis in view after Ctrl + wheel or a pinch around `at`, and sideways scrolling; `None` shows all of it.
pub fn zoom(ui: &Ui, at: f64, all: (f64, f64), view: Option<(f64, f64)>, least: f64, width: f32) -> Option<(f64, f64)> {
    let (factor, pan) = ui.input(|i| (f64::from(i.zoom_delta()), f64::from(i.smooth_scroll_delta().x)));
    let (lo, hi) = view.unwrap_or(all);
    if factor == 1.0 && (pan == 0.0 || view.is_none()) {
        return view;
    }
    let whole = all.1 - all.0;
    let span = ((hi - lo) / factor).clamp(least.min(whole), whole);
    let lo = at - (at - lo) * span / (hi - lo) - pan * (hi - lo) / f64::from(width.max(200.0));
    window(lo, span, all)
}

/// A stretch of `span` from `lo` kept inside `all`; `None` when that is all of it.
pub fn window(lo: f64, span: f64, all: (f64, f64)) -> Option<(f64, f64)> {
    let lo = lo.clamp(all.0, (all.1 - span).max(all.0));
    (span < (all.1 - all.0) * 0.999).then_some((lo, lo + span))
}

/// How something looks in the drawing, for the legend.
#[derive(Clone, Copy)]
pub enum Sample<'a> {
    Line(Color32, f32, Dash),
    Dot(Color32),
    Sign(&'a dyn Fn(Pos2)),
}

/// Everything needed to paint: where, with which colours and fonts.
#[derive(Clone)]
pub struct Pen {
    pub painter: Painter,
    pub p: &'static Palette,
    pub small: FontId,
    pub bold: FontId,
    /// Colour behind the drawing.
    pub surface: Color32,
    /// Thin lines that must not compete with the data.
    pub grid: Color32,
}

impl Pen {
    pub fn new(ui: &Ui, surface: Color32) -> Self {
        let small = TextStyle::Small.resolve(ui.style());
        let bold = FontId::new(TextStyle::Body.resolve(ui.style()).size, semibold_family());
        let p = palette(ui.ctx());
        // Dividers of the high-contrast palette are too strong for a grid.
        let strong = surface.r().abs_diff(p.border_divider.r()) > 60;
        let grid = if strong { p.border_divider.lerp_to_gamma(surface, 0.6) } else { p.border_divider };
        Self { painter: ui.painter().clone(), p, small, bold, surface, grid }
    }

    pub fn clipped(&self, rect: Rect) -> Self {
        Self { painter: self.painter.with_clip_rect(rect.intersect(self.painter.clip_rect())), ..self.clone() }
    }

    /// Lines that give context to the data.
    pub fn faint(&self) -> Color32 {
        self.p.element_neutral.lerp_to_gamma(self.surface, 0.55)
    }

    pub fn row(&self) -> f32 {
        self.small.size * 1.35
    }

    pub fn galley(&self, text: impl Into<String>, color: Color32) -> Arc<Galley> {
        self.painter.layout_no_wrap(text.into(), self.small.clone(), color)
    }

    pub fn width(&self, text: &str) -> f32 {
        self.galley(text, self.p.element_neutral).size().x
    }

    pub fn text(&self, at: Pos2, align: Align2, text: impl Into<String>, color: Color32) -> Rect {
        self.painter.text(at, align, text.into(), self.small.clone(), color)
    }

    /// Text cut with an ellipsis at `width`.
    pub fn text_within(&self, at: Pos2, align: Align2, text: &str, color: Color32, width: f32) -> Rect {
        let mut job = LayoutJob::simple_singleline(text.to_owned(), self.small.clone(), color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(0.0));
        let galley = self.painter.layout_job(job);
        let rect = align.anchor_size(at, galley.size());
        self.painter.galley(rect.min, galley, color);
        rect
    }

    /// Text on a patch of the background, for labels that cross lines.
    pub fn label(&self, at: Pos2, align: Align2, text: &str, color: Color32) -> Rect {
        let galley = self.galley(text, color);
        let rect = align.anchor_size(at, galley.size());
        self.painter.rect_filled(rect.expand2(vec2(3.0, 0.0)), 2.0, self.surface);
        self.painter.galley(rect.min, galley, color);
        rect
    }

    /// Text reading upwards, centred on `at`.
    pub fn upright(&self, at: Pos2, text: &str, color: Color32) {
        let galley = self.galley(text, color);
        let origin = at + vec2(-galley.size().y / 2.0, galley.size().x / 2.0);
        self.painter.add(egui::epaint::TextShape::new(origin, galley, color).with_angle(-std::f32::consts::FRAC_PI_2));
    }

    pub fn segment(&self, a: Pos2, b: Pos2, width: f32, color: Color32) {
        self.painter.line_segment([a, b], Stroke::new(width, color));
    }

    pub fn line(&self, points: &[Pos2], width: f32, color: Color32, dash: Dash) {
        let stroke = Stroke::new(width, color);
        match (points, dash) {
            ([], _) => {}
            // One value between two gaps would be invisible as a line.
            ([one], _) => _ = self.painter.circle_filled(*one, width, color),
            (_, Dash::Solid) => _ = self.painter.line(points.to_vec(), stroke),
            (_, Dash::Dashed) => self.painter.extend(Shape::dashed_line(points, stroke, 7.0, 4.0)),
            (_, Dash::Dotted) => self.painter.extend(Shape::dashed_line(points, stroke, 2.0, 3.5)),
        }
    }

    /// Dashed line for limits and other references.
    pub fn reference(&self, a: Pos2, b: Pos2, color: Color32) {
        self.line(&[a, b], 1.5, color, Dash::Dashed);
    }

    /// Marker with a ring of the background, so that it stands out on lines.
    pub fn dot(&self, at: Pos2, color: Color32) {
        self.painter.circle_filled(at, 5.5, self.surface);
        self.painter.circle_filled(at, 3.8, color);
    }

    /// Fills between two lines with the same positions along x.
    pub fn band(&self, upper: &[Pos2], lower: &[Pos2], color: Color32) {
        let mut mesh = Mesh::default();
        for (a, b) in upper.iter().zip(lower) {
            mesh.colored_vertex(*a, color);
            mesh.colored_vertex(*b, color);
        }
        for i in 1..upper.len().min(lower.len()) as u32 {
            let k = 2 * i;
            mesh.add_triangle(k - 2, k - 1, k);
            mesh.add_triangle(k - 1, k, k + 1);
        }
        self.painter.add(mesh);
    }

    /// Names with samples from left to right, as far as they fit before `right`.
    pub fn legend(&self, from: Pos2, right: f32, items: &[(&str, Sample<'_>)]) {
        let mut x = from.x;
        for (name, sample) in items {
            let width = self.width(name);
            if x + 24.0 + width > right {
                continue;
            }
            let c = pos2(x + 9.0, from.y);
            match sample {
                Sample::Line(color, width, dash) => self.line(&[c - vec2(9.0, 0.0), c + vec2(9.0, 0.0)], *width, *color, *dash),
                Sample::Dot(color) => self.dot(c, *color),
                Sample::Sign(draw) => draw(c),
            }
            self.text(pos2(x + 23.0, from.y), Align2::LEFT_CENTER, *name, self.p.element_active);
            x += 23.0 + width + 14.0;
        }
    }

    /// Horizontal grid lines with their values to the left.
    pub fn y_grid(&self, plot: Rect, y: &Axis, step: f64, name: impl Fn(f64) -> String) {
        for v in ticks((y.lo, y.hi), step) {
            let at = self.painter.round_to_pixel_center(y.at(v));
            self.segment(pos2(plot.left(), at), pos2(plot.right(), at), 1.0, self.grid);
            self.text(pos2(plot.left() - 6.0, at), Align2::RIGHT_CENTER, name(v), self.p.element_neutral);
        }
    }

    pub fn x_grid(&self, plot: Rect, x: &Axis, step: f64, name: impl Fn(f64) -> String) {
        for v in ticks((x.lo, x.hi), step) {
            let at = self.painter.round_to_pixel_center(x.at(v));
            self.segment(pos2(at, plot.top()), pos2(at, plot.bottom()), 1.0, self.grid);
            self.text(pos2(at, plot.bottom() + 4.0), Align2::CENTER_TOP, name(v), self.p.element_neutral);
        }
        self.baseline(plot);
    }

    pub fn baseline(&self, plot: Rect) {
        let y = self.painter.round_to_pixel_center(plot.bottom());
        self.segment(pos2(plot.left(), y), pos2(plot.right(), y), 1.0, self.p.tick_secondary);
    }

    /// Vertical lines at round times; labels below when `named`, except where they would touch `taken`.
    pub fn time_grid(&self, plot: Rect, x: &Axis, clock: &Clock, named: bool, taken: Option<Rect>) {
        let widest = self.width("00:00").max(self.width(&clock.day_name(clock.day_of(x.hi as i64)))) + 14.0;
        let step = time_step(x.hi - x.lo, (plot.width() / widest) as usize);
        // Marks fall on round clock times, also when the run starts at 06:20.
        let shift = clock.shift();
        let first = ((x.lo as i64 + shift) as f64 / step as f64).ceil() as i64;
        for t in (first..).map(|i| i * step - shift).take_while(|t| *t as f64 <= x.hi) {
            let at = self.painter.round_to_pixel_center(x.at(t as f64));
            self.segment(pos2(at, plot.top()), pos2(at, plot.bottom()), 1.0, self.grid);
            if named {
                let (text, new_day) = clock.tick(t, step);
                let color = if new_day { self.p.element_active } else { self.p.element_neutral };
                let half = self.width(&text) / 2.0 + 3.0;
                if taken.is_none_or(|r| at + half < r.left() || at - half > r.right()) {
                    self.text(pos2(at, plot.bottom() + 4.0), Align2::CENTER_TOP, text, color);
                }
            }
        }
        self.baseline(plot);
    }
}

/// Points of a series on screen: no more than four per pixel column (first, lowest, highest, last), in one run per
/// stretch without gaps.
pub fn runs(xs: &[f64], ys: &[f64], x: &Axis, y: &Axis) -> Vec<Vec<Pos2>> {
    let mut out = Vec::new();
    let mut run: Vec<Pos2> = Vec::new();
    // Column in progress with its index range.
    let mut column: Option<(i32, Range<usize>)> = None;
    let flush = |run: &mut Vec<Pos2>, r: Range<usize>| {
        let by = |f: fn(f64, f64) -> bool| r.clone().reduce(|a, b| if f(ys[b], ys[a]) { b } else { a });
        let mut keep: Vec<usize> = match r.len() {
            0 => return,
            1..=4 => r.collect(),
            _ => [Some(r.start), by(|b, a| b < a), by(|b, a| b > a), Some(r.end - 1)].into_iter().flatten().collect(),
        };
        keep.sort_unstable();
        keep.dedup();
        run.extend(keep.into_iter().map(|i| pos2(x.at(xs[i]), y.at(ys[i]))));
    };
    let n = xs.len().min(ys.len());
    // One point beyond each side, so that lines reach the edge.
    let from = xs[..n].partition_point(|v| *v < x.lo).saturating_sub(1);
    let to = (xs[..n].partition_point(|v| *v <= x.hi) + 1).min(n);
    for i in from..to {
        if !ys[i].is_finite() {
            if let Some((_, r)) = column.take() {
                flush(&mut run, r);
            }
            if !run.is_empty() {
                out.push(std::mem::take(&mut run));
            }
            continue;
        }
        let c = x.at(xs[i]).floor() as i32;
        match &mut column {
            Some((k, r)) if *k == c => r.end = i + 1,
            _ => {
                if let Some((_, r)) = column.replace((c, i..i + 1)) {
                    flush(&mut run, r);
                }
            }
        }
    }
    if let Some((_, r)) = column {
        flush(&mut run, r);
    }
    if !run.is_empty() {
        out.push(run);
    }
    out
}

/// Holds each value until the next one.
pub fn stepped(points: &[Pos2]) -> Vec<Pos2> {
    let mut out = Vec::with_capacity(points.len() * 2);
    for p in points {
        if let Some(last) = out.last().copied() {
            let last: Pos2 = last;
            out.push(pos2(p.x, last.y));
        }
        out.push(*p);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_are_round_and_cover_the_range() {
        assert_eq!(nice_step(100.0, 5), 20.0);
        assert_eq!(nice_step(0.7, 5), 0.2);
        assert_eq!(nice_step(3.0, 6), 0.5);
        let ((lo, hi), step) = nice_range((33.2, 78.9), 5);
        assert_eq!((lo, hi, step), (30.0, 80.0, 10.0));
        assert_eq!(nice_range((-1.2, 3.9), 6), ((-2.0, 4.0), 1.0));
        // Exact ends stay where they are.
        assert_eq!(nice_range((0.0, 100.0), 5), ((0.0, 100.0), 20.0));
        let ((lo, hi), _) = nice_range((50.0, 50.0), 4);
        assert!(lo < 50.0 && hi > 50.0);
        assert_eq!(nice_range((0.0, 0.0), 4).0, (0.0, 1.0));
        assert_eq!(ticks((0.0, 0.3), 0.1).count(), 4);
        assert_eq!(nice_step(f64::NAN, 5), 1.0);
    }

    #[test]
    fn numbers_keep_useful_digits() {
        assert_eq!([0.2, 1.0, 50.0, 0.05].map(step_decimals), [1, 0, 0, 2]);
        assert_eq!([12.345, 0.0345, 0.0, 15_000.0].map(decimals), [2, 4, 2, 1]);
        assert_eq!(fixed(-0.0001, 2), "0.00");
        assert_eq!(fixed(-1.5, 1), "−1.5");
        assert_eq!(fixed(f64::NAN, 1), "–");
    }

    #[test]
    fn time_marks_are_times_people_use() {
        assert_eq!(time_step(86_400.0, 8), 3 * HOUR);
        assert_eq!(time_step(86_400.0, 4), 6 * HOUR);
        assert_eq!(time_step(6.0 * 3600.0, 12), 30 * MINUTE);
        assert_eq!(time_step(7.0 * 86_400.0, 10), DAY);
        assert!(time_step(4000.0 * 86_400.0, 10) >= 400 * DAY);
    }

    #[test]
    fn thinned_lines_keep_peaks_and_gaps() {
        let n = 20_000;
        let xs: Vec<f64> = (0..n).map(f64::from).collect();
        let mut ys: Vec<f64> = xs.iter().map(|x| (x / 900.0).sin()).collect();
        ys[7777] = 50.0;
        ys[12_000] = f64::NAN;
        let x = Axis::new((0.0, f64::from(n)), [0.0, 400.0]);
        let y = Axis::new((-1.0, 50.0), [100.0, 0.0]);
        let runs = runs(&xs, &ys, &x, &y);
        assert_eq!(runs.len(), 2);
        let points: Vec<Pos2> = runs.into_iter().flatten().collect();
        assert!(points.len() <= 1610, "{}", points.len());
        assert!(points.iter().any(|p| p.y == 0.0), "the peak is drawn");
        assert!(points.windows(2).all(|w| w[0].x <= w[1].x));
        assert_eq!(points.last().unwrap().x, x.at(xs[xs.len() - 1]));
    }

    #[test]
    fn a_zoomed_line_reaches_both_edges() {
        let xs = [0.0, 10.0, 20.0, 30.0, 40.0];
        let x = Axis::new((12.0, 28.0), [0.0, 160.0]);
        let y = Axis::new((0.0, 40.0), [40.0, 0.0]);
        let r = runs(&xs, &xs, &x, &y);
        assert!(r[0][0].x < 0.0 && r[0].last().unwrap().x > 160.0);
        assert_eq!(r[0].len(), 3);
        let axis = Axis::new((2.0, 6.0), [10.0, 50.0]);
        assert_eq!(axis.value(axis.at(3.5)), 3.5);
        assert_eq!(axis.scale(), 10.0);
    }
}
