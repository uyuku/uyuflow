//! Drawing of a longitudinal section: the section to scale, a table below it and tracks of further values, all on
//! one distance axis.

use std::ops::Range;

use egui::{Align2, Pos2, Rect, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use openbridge_egui::Severity;

use super::data::{Limit, Quantity};
use super::plot::{Axis, Dash, Pen, Sample, fixed, nice_range, nice_step, step_decimals, ticks};
use super::section::{Condition, Levels, Reach, Row, Section, trim};
use crate::panels::browser::kind_icon;

/// Values of one quantity along the path.
#[derive(Debug, Clone)]
pub struct Track {
    pub quantity: Quantity,
    pub title: String,
    pub unit: String,
    /// One value per link, otherwise one per node.
    pub of_links: bool,
    pub values: Vec<f64>,
    /// Smallest and largest value of each over the run.
    pub spans: Vec<Option<(f64, f64)>>,
    /// Smallest and largest value over the run, so that the axis stands still while time runs.
    pub range: (f64, f64),
    pub limits: Vec<Limit>,
}

/// What to draw.
pub struct Content<'a> {
    pub section: &'a Section,
    pub levels: Option<&'a Levels>,
    pub rows: &'a [Row],
    pub tracks: &'a [Track],
    pub energy: bool,
    pub envelope: bool,
    /// Least height of the section itself.
    pub least: f32,
}

/// Where everything is on screen.
pub struct Frames {
    pub x: Axis,
    pub section: Rect,
    y: Axis,
    y_step: f64,
    rows: Vec<Rect>,
    tracks: Vec<(Rect, Axis, f64)>,
    /// Stations in view.
    visible: Range<usize>,
}

/// Text in a row of the table.
struct Cell {
    x: f32,
    /// Width free for level text.
    room: f32,
    align: Align2,
    text: String,
}

const TRACK: f32 = 84.0;

impl Content<'_> {
    /// Height below which parts would overlap.
    pub fn least_height(&self, pen: &Pen, width: f32, zoom: Option<(f64, f64)>) -> f32 {
        let area = Rect::from_min_size(Pos2::ZERO, vec2(width, 0.0));
        let f = self.layout(pen, area, zoom);
        self.least + f.rows.iter().map(Rect::height).sum::<f32>() + self.tracks.len() as f32 * TRACK + self.foot(pen) + pen.row() + 6.0
    }

    /// Room for the distance axis.
    fn foot(&self, pen: &Pen) -> f32 {
        if self.rows.contains(&Row::Chainage) && self.tracks.is_empty() { 4.0 } else { pen.row() + 8.0 }
    }

    pub fn layout(&self, pen: &Pen, area: Rect, zoom: Option<(f64, f64)>) -> Frames {
        let s = self.section;
        let titles = self.rows.iter().map(|r| r.title(s)).chain(self.tracks.iter().map(|t| t.title.clone()));
        let left = titles.map(|t| pen.width(&t)).fold(60.0, f32::max).min(area.width() * 0.35) + 22.0;
        let edge = |i: usize| s.stations.get(i).map_or(0.0, |n| n.width / 2.0);
        // A wide basin at the end needs its half beside the last distance mark.
        let all = (-edge(0), s.width() + edge(s.stations.len().saturating_sub(1)));
        let x = Axis::new(zoom.unwrap_or(all), [area.left() + left + 8.0, area.right() - 22.0]);
        let from = s.stations.partition_point(|n| n.x < x.lo).saturating_sub(1);
        let to = (s.stations.partition_point(|n| n.x <= x.hi) + 1).min(s.stations.len());
        let visible = from..to;
        let mut top = area.top() + pen.row() + 6.0;
        let heights: Vec<f32> = self.rows.iter().map(|r| {
            let cells = self.cells(pen, *r, &x, &visible);
            if level(pen, &cells) { pen.row() + 4.0 } else {
                cells.iter().map(|c| pen.width(&c.text)).fold(pen.row(), f32::max).min(110.0) + 8.0
            }
        }).collect();
        let foot = self.foot(pen);
        let free = area.height() - heights.iter().sum::<f32>() - foot - pen.row() - 6.0;
        let track = if self.tracks.is_empty() { 0.0 } else { (free * 0.6 / self.tracks.len() as f32).clamp(TRACK, 130.0) };
        let height = (free - track * self.tracks.len() as f32).max(self.least);
        let plot = |top: f32, height: f32| Rect::from_x_y_ranges(x.px[0]..=x.px[1], top + 6.0..=top + height - 8.0);
        let section = plot(top, height);
        top += height;
        let rows = heights.iter().map(|h| {
            top += h;
            Rect::from_min_max(pos2(area.left(), top - h), pos2(area.right(), top))
        }).collect();
        let marks = |r: &Rect, most: f32| (r.height() / (pen.row() * 2.0)).clamp(2.0, most) as usize;
        let (range, y_step) = nice_range(self.elevations(), marks(&section, 8.0));
        let tracks = self.tracks.iter().map(|t| {
            let r = plot(top, track);
            top += track;
            // Zero is the edge unless there are values beyond it.
            let (lo, hi) = t.range;
            let room = ((hi - lo) * 0.06).max(1e-9);
            let range = (if lo < 0.0 { lo - room } else { lo }, hi + room);
            (r, Axis::new(range, [r.bottom(), r.top()]), nice_step(range.1 - range.0, marks(&r, 4.0)))
        }).collect();
        Frames { x, section, y: Axis::new(range, [section.bottom(), section.top()]), y_step, rows, tracks, visible }
    }

    /// Everything that is shown at any time lies in this range.
    fn elevations(&self) -> (f64, f64) {
        let s = self.section;
        let nodes = s.stations.iter().flat_map(|n| {
            let heads = n.heads.map_or([None, None], |h| [Some(h.0), Some(h.1)]);
            [n.bottom, n.ground, n.rim].into_iter().chain(heads).flatten()
        });
        let pipes = s.reaches.iter().flat_map(|r| {
            let top = r.height.unwrap_or(0.0);
            r.inverts.into_iter().flatten().flat_map(move |z| [z, z + top])
        });
        let (lo, hi) = uyuflow_core::series::finite_range(nodes.chain(pipes)).unwrap_or((0.0, 1.0));
        // Room for the marks above the ground.
        (lo, hi + (hi - lo) * 0.08)
    }

    fn cells(&self, pen: &Pen, row: Row, x: &Axis, visible: &Range<usize>) -> Vec<Cell> {
        let s = self.section;
        let at = |i: usize| x.at(s.stations[i].x);
        let mut out: Vec<Cell> = Vec::new();
        let mut last = f32::MIN;
        let (left, right) = (x.px[0] - 8.0, x.px[1] + 20.0);
        let gap = pen.row();
        for i in visible.clone() {
            if row.of_links() {
                if i + 1 >= s.stations.len() {
                    break;
                }
                let (a, b) = (at(i).max(left), at(i + 1).min(right));
                if b - a >= gap && b > left {
                    out.push(Cell { x: (a + b) / 2.0, room: b - a - 6.0, align: Align2::CENTER_CENTER, text: row.text(s, self.levels, i) });
                }
                continue;
            }
            let here = at(i);
            if here < left || here > right {
                continue;
            }
            let near = |k: Option<usize>| k.filter(|k| *k < s.stations.len()).map_or(f32::MAX, |k| (at(k) - here).abs());
            let room = near(i.checked_sub(1)).min(near(Some(i + 1)));
            let pair = if row.at_ends() { row.pair(s, i) } else { Default::default() };
            if row.at_ends() && pair[0] != pair[1] {
                if here - last < 2.0 * gap {
                    continue;
                }
                for (text, side, align) in [(&pair[0], -1.0, Align2::RIGHT_CENTER), (&pair[1], 1.0, Align2::LEFT_CENTER)] {
                    if !text.is_empty() {
                        out.push(Cell { x: here + side * gap / 2.0, room: room / 2.0 - gap / 2.0, align, text: text.clone() });
                    }
                }
            } else if here - last < gap {
                continue;
            } else {
                let text = if row.at_ends() { pair[0].clone() } else { row.text(s, self.levels, i) };
                out.push(Cell { x: here, room: room - 6.0, align: Align2::CENTER_CENTER, text });
            }
            last = here;
        }
        out
    }

    /// Paints everything; `pointed` is the place of the crosshair.
    pub fn paint(&self, ui: &Ui, pen: &Pen, f: &Frames, pointed: Option<f64>) {
        let (s, p) = (self.section, pen.p);
        let (left, right) = (f.section.left(), f.section.right());
        let bottom = f.tracks.last().map(|t| t.0).or(f.rows.last().copied()).unwrap_or(f.section).bottom();
        let all = Rect::from_min_max(pos2(left - 8.0, f.section.top() - 6.0), pos2(right + 20.0, bottom));
        let wide = pen.clipped(all);
        let d = step_decimals(f.y_step);
        pen.y_grid(f.section, &f.y, f.y_step, |v| fixed(v, d));
        // Lines through all parts at the nodes tie the table and the tracks to the drawing.
        let mut last = f32::MIN;
        for n in &s.stations[f.visible.clone()] {
            let x = pen.painter.round_to_pixel_center(f.x.at(n.x));
            if x - last >= 6.0 {
                wide.segment(pos2(x, f.section.top()), pos2(x, bottom), 1.0, pen.grid);
                last = x;
            }
        }
        if s.drainage { self.sewer(ui, &wide, f) } else { self.main(ui, &wide, f) }
        self.legend(pen, f);
        self.table(pen, f);
        for (t, (rect, y, step)) in self.tracks.iter().zip(&f.tracks) {
            self.track(pen, &wide, f, t, *rect, y, *step);
        }
        if self.foot(pen) > 5.0 {
            let y = bottom + if f.tracks.is_empty() { 0.0 } else { 8.0 };
            self.distances(pen, f, y);
        }
        if let Some(x) = pointed.map(|v| f.x.at(v)) {
            wide.segment(pos2(x, f.section.top()), pos2(x, bottom), 1.0, p.tick_primary);
        }
    }

    fn distances(&self, pen: &Pen, f: &Frames, y: f32) {
        let s = self.section;
        let marks = (f.section.width() / (pen.width("10 000") + 24.0)).max(1.0) as usize;
        let mut last = f32::MIN;
        for v in ticks((0.0, s.length()), nice_step((f.x.hi - f.x.lo).min(s.length()), marks)) {
            let x = f.x.at(s.place(v));
            if x >= f.section.left() - 8.0 && x <= f.section.right() + 8.0 && x - last > 24.0 {
                pen.segment(pos2(x, y - 4.0), pos2(x, y), 1.0, pen.p.tick_secondary);
                last = pen.text(pos2(x, y + 2.0), Align2::CENTER_TOP, trim(v), pen.p.element_neutral).right();
            }
        }
        pen.text(pos2(f.section.left() - 14.0, y + 2.0), Align2::RIGHT_TOP, format!("Distance, {}", s.length_unit), pen.p.element_neutral);
    }

    // --- Sewers ----------------------------------------------------------------------------

    fn sewer(&self, ui: &Ui, pen: &Pen, f: &Frames) {
        let (s, p) = (self.section, pen.p);
        let (water, wall) = (p.series[0].gamma_multiply(0.32), p.element_neutral);
        let at = |x: f64, v: f64| pos2(f.x.at(x), f.y.at(v));
        let stations = &s.stations[f.visible.clone()];
        for pair in stations.windows(2) {
            if let (Some(a), Some(b)) = (pair[0].ground, pair[1].ground) {
                let (a, b) = (at(pair[0].x, a), at(pair[1].x, b));
                let floor = f.section.bottom();
                pen.band(&[a, b], &[pos2(a.x, floor), pos2(b.x, floor)], pen.grid.gamma_multiply(0.4));
                pen.segment(a, b, 2.0, p.tick_primary);
            }
        }
        for (i, r) in self.reaches(f) {
            let (a, b) = (s.stations[i].x, s.stations[i + 1].x);
            let Some(z) = r.inverts else {
                self.regulator(ui, pen, f, i, r);
                continue;
            };
            let crown = r.height.map(|h| z.map(|z| z + h));
            let floor = [at(a, z[0]), at(b, z[1])];
            if let Some(c) = crown {
                pen.band(&[at(a, c[0]), at(b, c[1])], &floor, pen.surface);
            }
            if let Some(w) = self.levels.map(|l| l.water[i]).filter(|w| w.iter().all(|v| v.is_finite())) {
                let (mut upper, mut lower) = (Vec::new(), Vec::new());
                for (t, v) in below(w, crown.unwrap_or(w)) {
                    let x = a + t * (b - a);
                    upper.push(at(x, v.max(z[0] + t * (z[1] - z[0]))));
                    lower.push(at(x, z[0] + t * (z[1] - z[0])));
                }
                pen.band(&upper, &lower, water);
            }
            for line in [Some(z), crown].into_iter().flatten() {
                pen.segment(at(a, line[0]), at(b, line[1]), 1.5, wall);
            }
        }
        for (i, n) in stations.iter().enumerate().map(|(k, n)| (k + f.visible.start, n)) {
            let Some(bottom) = n.bottom else { continue };
            let head = self.levels.map(|l| l.heads[i]).filter(|h| h.is_finite());
            if let Some(rim) = n.rim {
                let rim = rim.max(n.crown.unwrap_or(rim));
                let half = ((n.width / 2.0 * f.x.scale()) as f32).max(2.5);
                let c = f.x.at(n.x);
                let shaft = Rect::from_x_y_ranges(c - half..=c + half, f.y.at(rim)..=f.y.at(bottom));
                pen.painter.rect_filled(shaft, 0.0, pen.surface);
                if let Some(h) = head {
                    let level = f.y.at(h.min(rim)).min(shaft.bottom());
                    pen.painter.rect_filled(shaft.with_min_y(level), 0.0, water);
                }
                pen.painter.rect_stroke(shaft, 0.0, Stroke::new(1.5, wall), StrokeKind::Middle);
            } else {
                let c = at(n.x, bottom) + vec2(0.0, 11.0);
                kind_icon_at(ui, pen, n.element.kind, c);
            }
        }
        self.lines(pen, f);
        self.marks(pen, f);
    }

    /// Pumps, orifices, weirs and valves stand between two nodes without a length.
    fn regulator(&self, ui: &Ui, pen: &Pen, f: &Frames, i: usize, r: &Reach) {
        let (a, b) = (&self.section.stations[i], &self.section.stations[i + 1]);
        let Some(v) = a.bottom.zip(b.bottom).map(|(a, b)| (a + b) / 2.0).or(a.bottom).or(b.bottom) else { return };
        let end = |n: &super::section::Station| pos2(f.x.at(n.x), f.y.at(n.bottom.unwrap_or(v)));
        pen.line(&[end(a), end(b)], 1.5, pen.p.element_neutral, Dash::Dotted);
        kind_icon_at(ui, pen, r.element.kind, pos2(f.x.at((a.x + b.x) / 2.0), f.y.at(v)));
    }

    fn reaches(&self, f: &Frames) -> impl Iterator<Item = (usize, &Reach)> {
        let to = f.visible.end.saturating_sub(1);
        (f.visible.start..to).filter_map(|i| Some((i, self.section.reaches.get(i)?)))
    }

    // --- Mains -----------------------------------------------------------------------------

    fn main(&self, ui: &Ui, pen: &Pen, f: &Frames) {
        let (s, p) = (self.section, pen.p);
        let at = |x: f64, v: f64| pos2(f.x.at(x), f.y.at(v));
        for (i, r) in self.reaches(f) {
            let (Some(z), Some(l)) = (r.inverts, self.levels) else { continue };
            let (a, b, h) = (s.stations[i].x, s.stations[i + 1].x, l.water[i]);
            if !h.iter().all(|v| v.is_finite()) {
                continue;
            }
            // Split where the head falls below the pipe.
            let mut cuts = vec![0.0, 1.0];
            cuts.extend(crossing(h, z));
            cuts.sort_by(f64::total_cmp);
            for w in cuts.windows(2) {
                let on = |v: [f64; 2], t: f64| at(a + t * (b - a), v[0] + t * (v[1] - v[0]));
                let middle = (w[0] + w[1]) / 2.0;
                let suction = h[0] + middle * (h[1] - h[0]) < z[0] + middle * (z[1] - z[0]);
                let color = if suction { p.alarm.gamma_multiply(0.35) } else { p.series[0].gamma_multiply(0.14) };
                pen.band(&[on(h, w[0]), on(h, w[1])], &[on(z, w[0]), on(z, w[1])], color);
            }
        }
        for (i, r) in self.reaches(f) {
            match r.inverts.filter(|_| r.length.is_some()) {
                Some(z) => pen.segment(at(s.stations[i].x, z[0]), at(s.stations[i + 1].x, z[1]), 2.5, p.tick_primary),
                None => self.regulator(ui, pen, f, i, r),
            }
        }
        for (i, n) in s.stations.iter().enumerate().take(f.visible.end).skip(f.visible.start) {
            let head = self.levels.map(|l| l.heads[i]).filter(|h| h.is_finite());
            let c = f.x.at(n.x);
            match (n.bottom, n.rim) {
                (Some(bottom), Some(top)) => {
                    let half = ((n.width / 2.0 * f.x.scale()) as f32).max(7.0);
                    let tank = Rect::from_x_y_ranges(c - half..=c + half, f.y.at(top)..=f.y.at(bottom));
                    pen.painter.rect_filled(tank, 0.0, pen.surface);
                    if let Some(h) = head {
                        let level = f.y.at(h).clamp(tank.top(), tank.bottom());
                        pen.painter.rect_filled(tank.with_min_y(level), 0.0, p.series[0].gamma_multiply(0.32));
                    }
                    pen.painter.rect_stroke(tank, 0.0, Stroke::new(1.5, p.element_neutral), StrokeKind::Middle);
                }
                (None, _) => {
                    if let Some(h) = head {
                        // The usual sign of a free water surface.
                        let tip = pos2(c, f.y.at(h));
                        let corners = vec![tip, tip + vec2(-6.0, -9.0), tip + vec2(6.0, -9.0)];
                        pen.painter.add(Shape::closed_line(corners, Stroke::new(1.5, p.element_neutral)));
                        pen.segment(tip + vec2(-9.0, 0.0), tip + vec2(9.0, 0.0), 2.0, p.series[0]);
                    }
                }
                _ => _ = pen.painter.circle_filled(at(n.x, n.bottom.unwrap_or(0.0)), 3.0, p.tick_primary),
            }
        }
        self.lines(pen, f);
        self.marks(pen, f);
    }

    // --- Water -----------------------------------------------------------------------------

    /// Water level or head, energy line and the extremes of the run.
    fn lines(&self, pen: &Pen, f: &Frames) {
        let (s, p) = (self.section, pen.p);
        let at = |x: f64, v: f64| pos2(f.x.at(x), f.y.at(v));
        if self.envelope {
            let ends: &[fn((f64, f64)) -> f64] = if s.drainage { &[|h| h.1] } else { &[|h| h.1, |h| h.0] };
            for pick in ends {
                let line = s.stations[f.visible.clone()].iter().map(|n| n.heads.map_or(f64::NAN, *pick)).zip(&s.stations[f.visible.clone()]);
                let lines = polylines(line.map(|(v, n)| v.is_finite().then(|| at(n.x, v))));
                lines.iter().for_each(|l| pen.line(l, 1.5, p.series[0], Dash::Dashed));
            }
        }
        let Some(l) = self.levels else { return };
        if self.energy {
            for (i, _) in self.reaches(f).filter(|(_, r)| r.length.is_some()) {
                let e = l.energy[i];
                if e.iter().all(|v| v.is_finite()) {
                    pen.segment(at(s.stations[i].x, e[0]), at(s.stations[i + 1].x, e[1]), 1.5, p.series[1]);
                }
            }
        }
        let points = f.visible.clone().flat_map(|i| {
            let half = if s.stations[i].rim.is_some() && s.drainage { s.stations[i].width / 2.0 } else { 0.0 };
            let x = s.stations[i].x;
            let before = i.checked_sub(1).filter(|k| *k + 1 > f.visible.start).map(|k| (x - half, l.water[k][1]));
            let after = l.water.get(i).map(|w| (x + half, w[0]));
            [before, Some((x - half, l.heads[i])), Some((x + half, l.heads[i])), after].into_iter().flatten()
        });
        for line in polylines(points.map(|(x, v)| v.is_finite().then(|| at(x, v)))) {
            pen.line(&line, 2.0, p.series[0], Dash::Solid);
        }
    }

    /// Signs at nodes with too much or too little pressure.
    fn marks(&self, pen: &Pen, f: &Frames) {
        let Some(l) = self.levels else { return };
        for i in f.visible.clone() {
            let (n, c) = (&self.section.stations[i], l.conditions[i]);
            let top = n.rim.map(|r| r.max(n.crown.unwrap_or(r))).unwrap_or(l.heads[i]);
            if c != Condition::Normal && top.is_finite() {
                sign(pen, pos2(f.x.at(n.x), f.y.at(top) - 11.0), c);
            }
        }
    }

    fn legend(&self, pen: &Pen, f: &Frames) {
        let (p, drainage) = (pen.p, self.section.drainage);
        let mut items = Vec::new();
        if self.levels.is_some() {
            items.push((if drainage { "Water level" } else { "Head" }, Sample::Line(p.series[0], 2.5, Dash::Solid)));
            if self.energy {
                items.push(("Energy line", Sample::Line(p.series[1], 1.5, Dash::Solid)));
            }
        }
        if self.envelope && self.section.stations.iter().any(|s| s.heads.is_some()) {
            items.push((if drainage { "Highest level" } else { "Highest and lowest head" }, Sample::Line(p.series[0], 1.5, Dash::Dashed)));
        }
        items.push((if drainage { "Ground" } else { "Pipe elevation" }, Sample::Line(p.tick_primary, 2.0, Dash::Solid)));
        if !self.tracks.is_empty() {
            let name = if self.tracks.iter().any(|t| !t.of_links) { "Range of the run" } else { "Largest of the run" };
            items.push((name, Sample::Line(pen.faint(), 2.5, Dash::Solid)));
        }
        if self.tracks.iter().any(|t| t.shows_capacity(self.section)) {
            items.push(("Full pipe flow", Sample::Line(p.element_neutral, 1.5, Dash::Dotted)));
        }
        let signs = [(Condition::Flooded, "Flooded"), (Condition::Surcharged, "Surcharged"), (Condition::Suction, "Negative pressure")];
        let draw = signs.map(|(c, _)| move |at: Pos2| sign(pen, at, c));
        for ((c, name), draw) in signs.iter().zip(&draw) {
            if self.levels.is_some_and(|l| l.conditions.contains(c)) {
                items.push((*name, Sample::Sign(draw)));
            }
        }
        let from = pos2(f.section.left(), f.section.top() - 6.0 - pen.row() / 2.0);
        pen.legend(from, f.section.right() + 20.0, &items);
    }

    // --- Table and tracks --------------------------------------------------------------------

    fn table(&self, pen: &Pen, f: &Frames) {
        let p = pen.p;
        for (row, rect) in self.rows.iter().zip(&f.rows) {
            pen.segment(rect.left_top(), rect.right_top(), 1.0, p.border_divider);
            let y = rect.center().y;
            pen.text_within(pos2(rect.left(), y), Align2::LEFT_CENTER, &row.title(self.section), p.element_neutral, f.section.left() - 18.0 - rect.left());
            let cells = self.cells(pen, *row, &f.x, &f.visible);
            let flat = level(pen, &cells);
            for c in cells.into_iter().filter(|c| !c.text.is_empty()) {
                if flat {
                    if pen.width(&c.text) <= c.room + 4.0 {
                        // On a patch of the background, clear of the line through the node.
                        pen.label(pos2(c.x, y), c.align, &c.text, p.element_active);
                    }
                } else {
                    let size = vec2(pen.row(), pen.width(&c.text) + 4.0);
                    pen.painter.rect_filled(Rect::from_center_size(pos2(c.x, y), size), 0.0, pen.surface);
                    pen.upright(pos2(c.x, y), &c.text, p.element_active);
                }
            }
        }
        if let Some(last) = f.rows.last() {
            pen.segment(last.left_bottom(), last.right_bottom(), 1.0, p.border_divider);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn track(&self, pen: &Pen, wide: &Pen, f: &Frames, t: &Track, rect: Rect, y: &Axis, step: f64) {
        let (s, p) = (self.section, pen.p);
        let left = f.rows.first().map_or(rect.left() - 100.0, Rect::left);
        let d = step_decimals(step);
        pen.y_grid(rect, y, step, |v| fixed(v, d));
        let widest = [y.lo, y.hi].map(|v| pen.width(&fixed(v, d))).into_iter().fold(0.0, f32::max);
        let room = rect.left() - 10.0 - widest - left;
        pen.text_within(pos2(left, rect.top()), Align2::LEFT_TOP, &t.title, p.element_active, room);
        pen.text_within(pos2(left, rect.top() + pen.row()), Align2::LEFT_TOP, &t.unit, p.element_neutral, room);
        if y.lo < 0.0 && y.hi > 0.0 {
            pen.segment(pos2(rect.left(), y.at(0.0)), pos2(rect.right(), y.at(0.0)), 1.0, p.tick_secondary);
        }
        let inner = wide.clipped(rect.expand2(vec2(20.0, 3.0)));
        for l in t.limits.iter().filter(|l| (y.lo..=y.hi).contains(&l.value)) {
            let at = y.at(l.value);
            inner.reference(pos2(rect.left(), at), pos2(rect.right(), at), p.element_neutral);
            let (dy, align) = if at - rect.top() > pen.row() { (-2.0, Align2::RIGHT_BOTTOM) } else { (2.0, Align2::RIGHT_TOP) };
            inner.label(pos2(rect.right() - 4.0, at + dy), align, &format!("{} {}", l.name, trim(l.value)), p.element_neutral);
        }
        let place = |i: usize| f.x.at(s.stations[i].x);
        let steps = |value: &dyn Fn(usize) -> f64| {
            let points = self.reaches(f).flat_map(|(i, _)| {
                let v = value(i);
                [i, i + 1].map(|k| v.is_finite().then(|| pos2(place(k), y.at(v))))
            });
            polylines(points)
        };
        let capacity = |i: usize| {
            let sign = if t.values.get(i).is_some_and(|v| *v < 0.0) { -1.0 } else { 1.0 };
            s.reaches[i].capacity.map_or(f64::NAN, |c| c * sign)
        };
        if t.of_links {
            for l in steps(&|i| t.largest(i)) {
                inner.line(&l, 1.5, pen.faint(), Dash::Solid);
            }
            if t.shows_capacity(s) {
                steps(&capacity).iter().for_each(|l| inner.line(l, 1.5, p.element_neutral, Dash::Dotted));
            }
            for l in steps(&|i| t.values.get(i).copied().unwrap_or(f64::NAN)) {
                inner.line(&l, 2.0, p.series[0], Dash::Solid);
            }
        } else {
            for i in f.visible.clone() {
                let Some(v) = t.values.get(i) else { continue };
                let x = place(i);
                if let Some((lo, hi)) = t.spans.get(i).copied().flatten() {
                    let bar = Rect::from_x_y_ranges(x - 3.5..=x + 3.5, y.at(hi) - 1.0..=y.at(lo) + 1.0);
                    inner.painter.rect_filled(bar, 0.0, pen.faint());
                }
                if v.is_finite() {
                    inner.segment(pos2(x, y.at(0.0_f64.clamp(y.lo, y.hi))), pos2(x, y.at(*v)), 2.0, p.series[0]);
                    inner.dot(pos2(x, y.at(*v)), p.series[0]);
                }
            }
        }
        pen.baseline(rect);
    }
}

impl Track {
    /// The flow of full pipes is drawn as a comparison.
    pub fn shows_capacity(&self, s: &Section) -> bool {
        use crate::canvas::symbology::Field;
        use uyuflow_core::swmm::results::SwmmLinkParameter::Flow;
        self.quantity == Quantity::Map(Field::SwmmLink(Flow)) && s.reaches.iter().any(|r| r.capacity.is_some())
    }

    /// The value of the run that is furthest from zero.
    fn largest(&self, i: usize) -> f64 {
        self.spans.get(i).copied().flatten().map_or(f64::NAN, |(lo, hi)| if lo.abs() > hi.abs() { lo } else { hi })
    }
}

/// All texts of a row fit side by side.
fn level(pen: &Pen, cells: &[Cell]) -> bool {
    let fits = cells.iter().filter(|c| pen.width(&c.text) <= c.room + 4.0).count();
    fits * 10 >= cells.len() * 8
}

/// Stretches of consecutive points.
fn polylines(points: impl Iterator<Item = Option<Pos2>>) -> Vec<Vec<Pos2>> {
    let mut out: Vec<Vec<Pos2>> = vec![Vec::new()];
    for p in points {
        match (p, out.last_mut()) {
            (Some(p), Some(line)) if line.last() != Some(&p) => line.push(p),
            (None, Some(line)) if !line.is_empty() => out.push(Vec::new()),
            _ => {}
        }
    }
    out.retain(|l| l.len() > 1);
    out
}

/// Share of the way at which one line crosses another.
fn crossing(a: [f64; 2], b: [f64; 2]) -> Option<f64> {
    let (d0, d1) = (a[0] - b[0], a[1] - b[1]);
    (d0 * d1 < 0.0).then(|| d0 / (d0 - d1))
}

/// The lower one of two lines as points along the way.
fn below(a: [f64; 2], b: [f64; 2]) -> Vec<(f64, f64)> {
    let mut out = vec![(0.0, a[0].min(b[0]))];
    out.extend(crossing(a, b).map(|t| (t, a[0] + t * (a[1] - a[0]))));
    out.push((1.0, a[1].min(b[1])));
    out
}

/// Triangle down: water leaves or air is drawn in. Triangle up: water stands above the pipes.
fn sign(pen: &Pen, at: Pos2, c: Condition) {
    let (k, severity) = if c == Condition::Surcharged { (-1.0, Severity::Warning) } else { (1.0, Severity::Alarm) };
    let points = vec![at + vec2(-6.0, -4.5 * k), at + vec2(6.0, -4.5 * k), at + vec2(0.0, 5.5 * k)];
    pen.painter.add(Shape::convex_polygon(points, severity.color(pen.p), Stroke::new(1.5, pen.surface)));
}

fn kind_icon_at(ui: &Ui, pen: &Pen, kind: crate::element::Kind, at: Pos2) {
    pen.painter.circle_filled(at, 9.0, pen.surface);
    kind_icon(ui, kind, Rect::from_center_size(at, vec2(14.0, 14.0)), pen.p.element_active);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn water_stops_at_the_crown() {
        // Half of the pipe is full: water 2 → 0, crown 1 → 1.
        assert_eq!(below([2.0, 0.0], [1.0, 1.0]), [(0.0, 1.0), (0.5, 1.0), (1.0, 0.0)]);
        assert_eq!(below([0.5, 0.2], [1.0, 1.0]), [(0.0, 0.5), (1.0, 0.2)]);
        assert_eq!(crossing([3.0, 1.0], [0.0, 2.0]), Some(0.75));
        assert_eq!(crossing([3.0, 3.0], [0.0, 2.0]), None);
    }

    #[test]
    fn lines_break_at_missing_values() {
        let p = |x: f32| Some(pos2(x, 0.0));
        let lines = polylines([p(0.0), p(1.0), p(1.0), None, None, p(2.0), None, p(3.0), p(4.0)].into_iter());
        assert_eq!(lines.iter().map(Vec::len).collect::<Vec<_>>(), [2, 2]);
    }
}
