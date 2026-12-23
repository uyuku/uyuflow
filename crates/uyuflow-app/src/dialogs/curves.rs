//! Curves of the project with a table, a chart and the checks of the engine.

use egui::{Align2, Context, Rect, Sense, Ui, pos2, vec2};
use openbridge_egui::{Button, Dialog, DialogAction, Icon, Severity, message, metrics_of, palette};
use uyuflow_core::epanet::model::{Curve, CurveType, EpanetModel};
use uyuflow_core::geometry::Point2;
use uyuflow_core::swmm::model::{SwmmCurve, SwmmCurveType, SwmmModel};
use uyuflow_core::util::fmt_trim;

use super::DialogView;
use super::book::{Book, empty, visible_height};
use super::items::Item;
use super::table;
use crate::document::Model;
use crate::properties::form::{Form, note};
use crate::results::plot::{Axis, Dash, Pen, fixed, nice_range, nice_step, value_tip, step_decimals, ticks};
use crate::state::State;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Epanet(CurveType),
    Swmm(SwmmCurveType),
}

#[derive(Debug, Clone, PartialEq)]
struct Body {
    kind: Kind,
    comment: String,
    points: Vec<Point2>,
}

fn read(model: &Model) -> Vec<(String, Body)> {
    match model {
        Model::Epanet(m) => {
            let body = |c: &Curve| Body { kind: Kind::Epanet(c.kind), comment: c.comment.clone(), points: c.points.clone() };
            m.curves.iter().map(|c| (c.id.clone(), body(c))).collect()
        }
        Model::Swmm(m) => {
            let body = |c: &SwmmCurve| Body { kind: Kind::Swmm(c.kind), comment: String::new(), points: c.points.clone() };
            m.curves.iter().map(|c| (c.id.clone(), body(c))).collect()
        }
    }
}

fn write_epanet(m: &mut EpanetModel, list: Vec<(String, Body)>) {
    let curve = |(id, b): (String, Body)| match b.kind {
        Kind::Epanet(kind) => Some(Curve { id, kind, comment: b.comment, points: b.points }),
        Kind::Swmm(_) => None,
    };
    m.curves = list.into_iter().filter_map(curve).collect();
}

fn write_swmm(m: &mut SwmmModel, list: Vec<(String, Body)>) {
    let curve = |(id, b): (String, Body)| match b.kind {
        Kind::Swmm(kind) => Some(SwmmCurve { id, kind, points: b.points }),
        Kind::Epanet(_) => None,
    };
    m.curves = list.into_iter().filter_map(curve).collect();
}

impl Kind {
    fn all(self) -> Vec<Self> {
        match self {
            Self::Epanet(_) => CurveType::ALL.iter().copied().map(Self::Epanet).collect(),
            Self::Swmm(_) => SwmmCurveType::ALL.iter().copied().map(Self::Swmm).collect(),
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Epanet(CurveType::Pump) => "Pump head",
            Self::Epanet(CurveType::Efficiency) => "Pump efficiency",
            Self::Epanet(CurveType::Volume) => "Tank volume",
            Self::Epanet(CurveType::Headloss) => "Valve headloss (GPV)",
            Self::Epanet(CurveType::Valve) => "Valve opening (PCV)",
            Self::Epanet(CurveType::Generic) => "Other",
            Self::Swmm(SwmmCurveType::Storage) => "Storage area",
            Self::Swmm(SwmmCurveType::Shape) => "Conduit shape",
            Self::Swmm(SwmmCurveType::Diversion) => "Diverted flow",
            Self::Swmm(SwmmCurveType::Tidal) => "Tide",
            Self::Swmm(SwmmCurveType::Pump1) => "Pump, by volume",
            Self::Swmm(SwmmCurveType::Pump2) => "Pump, by depth, steps",
            Self::Swmm(SwmmCurveType::Pump3) => "Pump, by head",
            Self::Swmm(SwmmCurveType::Pump4) => "Pump, by depth",
            Self::Swmm(SwmmCurveType::Pump5) => "Pump, by head and speed",
            Self::Swmm(SwmmCurveType::Rating) => "Outlet rating",
            Self::Swmm(SwmmCurveType::Control) => "Control setting",
            Self::Swmm(SwmmCurveType::Weir) => "Weir coefficient",
        }
    }

    /// Names of both columns with their units.
    fn axes(self, model: &Model) -> [String; 2] {
        let (flow, len, volume, area) = match model {
            Model::Epanet(m) => {
                let u = m.hydraulics.flow_units;
                (u.label(), u.length_label(), u.volume_label(), "")
            }
            Model::Swmm(m) => {
                let u = m.options.flow_units;
                let (v, a) = if u.is_si() { ("m³", "m²") } else { ("ft³", "ft²") };
                (u.label(), u.length_label(), v, a)
            }
        };
        let axis = |name: &str, unit: &str| if unit.is_empty() { name.to_owned() } else { format!("{name}, {unit}") };
        let (x, y) = match self {
            Self::Epanet(CurveType::Pump) => (axis("Flow", flow), axis("Head", len)),
            Self::Epanet(CurveType::Efficiency) => (axis("Flow", flow), axis("Efficiency", "%")),
            Self::Epanet(CurveType::Volume) => (axis("Level", len), axis("Volume", volume)),
            Self::Epanet(CurveType::Headloss) => (axis("Flow", flow), axis("Headloss", len)),
            Self::Epanet(CurveType::Valve) => (axis("Opening", "%"), axis("Flow coefficient", "%")),
            Self::Epanet(CurveType::Generic) => ("X".into(), "Y".into()),
            Self::Swmm(SwmmCurveType::Storage) => (axis("Depth", len), axis("Surface area", area)),
            Self::Swmm(SwmmCurveType::Shape) => ("Depth / full depth".into(), "Width / full depth".into()),
            Self::Swmm(SwmmCurveType::Diversion) => (axis("Total inflow", flow), axis("Diverted flow", flow)),
            Self::Swmm(SwmmCurveType::Tidal) => ("Hour of the day".into(), axis("Water level", len)),
            Self::Swmm(SwmmCurveType::Pump1) => (axis("Volume", volume), axis("Flow", flow)),
            Self::Swmm(SwmmCurveType::Pump2 | SwmmCurveType::Pump4) => (axis("Depth", len), axis("Flow", flow)),
            Self::Swmm(SwmmCurveType::Pump3 | SwmmCurveType::Pump5) => (axis("Head", len), axis("Flow", flow)),
            Self::Swmm(SwmmCurveType::Rating) => (axis("Head", len), axis("Flow", flow)),
            Self::Swmm(SwmmCurveType::Control) => ("Controlled value".into(), "Setting".into()),
            Self::Swmm(SwmmCurveType::Weir) => (axis("Head", len), "Coefficient".into()),
        };
        [x, y]
    }

    /// The value holds from one point to the next instead of changing between them.
    const fn steps(self) -> bool {
        matches!(self, Self::Swmm(SwmmCurveType::Pump1 | SwmmCurveType::Pump2))
    }
}

/// What makes the engine refuse the whole project, whether the curve is used or not.
fn fatal(points: &[Point2]) -> Option<String> {
    if points.is_empty() {
        return Some("The curve has no points.".into());
    }
    let at = points.windows(2).position(|w| w[1].x <= w[0].x)?;
    Some(format!("The first column has to rise. Row {} is not above row {}.", at + 2, at + 1))
}

/// What does not fit the purpose of the curve.
fn remarks(kind: Kind, points: &[Point2]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut check = |bad: bool, text: &str| if bad { out.push(text.into()) };
    let falls = |strict: bool| points.windows(2).all(|w| if strict { w[1].y < w[0].y } else { w[1].y <= w[0].y });
    let rises = || points.windows(2).all(|w| w[1].y >= w[0].y);
    let within = |v: fn(&Point2) -> f64, a: f64, b: f64| points.iter().all(|p| (a..=b).contains(&v(p)));
    let (x, y): (fn(&Point2) -> f64, fn(&Point2) -> f64) = (|p| p.x, |p| p.y);
    let positive = f64::INFINITY;
    match kind {
        Kind::Epanet(CurveType::Pump) => {
            if points.len() == 1 || (points.len() == 3 && points[0].x == 0.0) {
                check(pump_fit(points).is_none(), "No pump curve goes through these points. The head has to fall, faster at high flow.");
            } else {
                check(!falls(true), "The head has to fall from row to row. The simulation does not start with a pump on this curve.");
            }
            check(!within(x, 0.0, positive), "Flows cannot be negative.");
        }
        Kind::Epanet(CurveType::Efficiency) => {
            check(!within(y, 0.0, 100.0), "Efficiencies have to be between 0 and 100 %.");
        }
        Kind::Epanet(CurveType::Volume) => {
            check(points.len() < 2, "A volume curve needs two points or more.");
            check(!rises(), "The volume cannot fall while the level rises.");
            check(!within(x, 0.0, positive) || !within(y, 0.0, positive), "Levels and volumes cannot be negative.");
        }
        Kind::Epanet(CurveType::Headloss) => {
            check(points.len() < 2, "A headloss curve needs two points or more.");
            check(!rises(), "The headloss should not fall while the flow rises.");
        }
        Kind::Epanet(CurveType::Valve) => {
            check(!within(x, 0.0, 100.0) || !within(y, 0.0, 100.0), "Opening and flow coefficient have to be between 0 and 100 %.");
            check(!rises(), "The flow coefficient should not fall while the valve opens.");
        }
        Kind::Swmm(SwmmCurveType::Shape) => {
            check(!within(x, 0.0, 1.0), "Depths are relative to the full depth and have to be between 0 and 1.");
            check(!within(y, 0.0, positive), "Widths cannot be negative.");
            check(points.len() < 2, "A shape needs two points or more.");
        }
        Kind::Swmm(SwmmCurveType::Storage) => {
            check(!within(x, 0.0, positive) || !within(y, 0.0, positive), "Depths and areas cannot be negative.");
        }
        Kind::Swmm(SwmmCurveType::Diversion) => {
            check(points.iter().any(|p| p.y > p.x), "More water is diverted than arrives.");
        }
        Kind::Swmm(SwmmCurveType::Tidal) => {
            check(!within(x, 0.0, 24.0), "Hours have to be between 0 and 24.");
        }
        Kind::Swmm(SwmmCurveType::Pump3 | SwmmCurveType::Pump5) => {
            check(!falls(false), "The flow should fall while the head rises.");
        }
        Kind::Swmm(SwmmCurveType::Pump1 | SwmmCurveType::Pump2 | SwmmCurveType::Pump4) => {
            check(!within(y, 0.0, positive), "Flows cannot be negative.");
        }
        Kind::Epanet(CurveType::Generic) | Kind::Swmm(SwmmCurveType::Rating | SwmmCurveType::Control | SwmmCurveType::Weir) => {}
    }
    out
}

/// `head = a - b × flow^c`, which EPANET puts through one or three points of a pump curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fit {
    pub a: f64,
    pub b: f64,
    pub c: f64,
}

impl Fit {
    fn head(self, q: f64) -> f64 {
        self.a - self.b * q.powf(self.c)
    }

    fn max_flow(self) -> f64 {
        (self.a / self.b).powf(1.0 / self.c)
    }
}

/// The function of the engine for one point, or three points that begin at zero flow. `None` when there is none.
pub fn pump_fit(points: &[Point2]) -> Option<Fit> {
    let (h0, q1, h1, q2, h2) = match points {
        [p] => (1.33334 * p.y, p.x, p.y, 2.0 * p.x, 0.0),
        [a, b, c] if a.x == 0.0 => (a.y, b.x, b.y, c.x, c.y),
        _ => return None,
    };
    const TINY: f64 = 1e-6;
    if h0 < TINY || h0 - h1 < TINY || h1 - h2 < TINY || q1 < TINY || q2 - q1 < TINY {
        return None;
    }
    let c = ((h0 - h2) / (h0 - h1)).ln() / (q2 / q1).ln();
    (c > 0.0 && c <= 20.0).then(|| Fit { a: h0, b: (h0 - h1) / q1.powf(c), c })
}

pub struct Curves {
    book: Book<Body>,
    /// Outcome of the last paste.
    pasted: Option<Result<usize, String>>,
}

impl Curves {
    pub fn new(s: &State) -> Self {
        Self { book: Book::new(Item::Curve, read(s.doc.model()), s.doc.revision()), pasted: None }
    }

    /// Curves that were edited here and would stop every simulation.
    fn blocked(&self) -> Option<String> {
        let mut wrong = self.book.edited().filter_map(|n| fatal(&n.body.points).map(|why| format!("Curve {}: {why}", n.id)));
        wrong.next()
    }

    fn editor(&mut self, ui: &mut Ui, model: &Model, height: f32) {
        let mut f = Form::default();
        self.book.name_row(ui, &mut f, model);
        let owners = self.book.owners(model).join(", ");
        let Some(n) = self.book.current() else { return empty(ui, Item::Curve, "Pumps, tanks, valves and other elements use curves.") };
        let (id, b) = (n.id.clone(), &mut n.body);
        let kinds = b.kind.all();
        f.choice(ui, "Type", &mut b.kind, kinds, |k| k.name().into());
        if matches!(b.kind, Kind::Epanet(_)) {
            f.text(ui, "Description", &mut b.comment, "none");
        }
        if !owners.is_empty() {
            ui.add(egui::Label::new(egui::RichText::new(format!("Used by {owners}")).small()).truncate());
        }
        ui.add_space(4.0);
        let axes = b.kind.axes(model);
        let room = (height - 170.0).max(240.0);
        ui.horizontal_top(|ui| {
            ui.allocate_ui(egui::vec2(260.0_f32.min(ui.available_width() * 0.45), room), |ui| {
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        table::paste_button(ui, "two columns");
                        table::copy_button(ui, || table::points_as_text(&b.points));
                        let sorted = b.points.windows(2).all(|w| w[0].x <= w[1].x);
                        if !sorted && ui.add(Button::flat("Sort")).clicked() {
                            b.points.sort_by(|a, b| a.x.total_cmp(&b.x));
                        }
                    });
                    if table::points(ui, &id, [&axes[0], &axes[1]], &mut b.points, room - 76.0) {
                        self.pasted = None;
                    }
                });
            });
            ui.vertical(|ui| {
                chart(ui, b, &axes, room - 40.0);
                if let Some(text) = fit_text(b, &axes) {
                    note(ui, text);
                }
            });
        });
        match &self.pasted {
            Some(Ok(1)) => _ = note(ui, "1 row was pasted."),
            Some(Ok(rows)) => _ = note(ui, format!("{rows} rows were pasted.")),
            Some(Err(why)) => _ = message(ui, Severity::Caution, format!("Nothing was pasted. {why}.")),
            None => {}
        }
        if let Some(why) = fatal(&b.points) {
            message(ui, Severity::Warning, why);
        } else {
            remarks(b.kind, &b.points).into_iter().for_each(|r| _ = message(ui, Severity::Caution, r));
        }
    }
}

/// How the engine reads a pump curve.
fn fit_text(b: &Body, axes: &[String; 2]) -> Option<String> {
    if b.kind != Kind::Epanet(CurveType::Pump) || b.points.is_empty() {
        return None;
    }
    let unit = |a: &str| a.split_once(", ").map_or("", |(_, u)| u).to_owned();
    Some(match pump_fit(&b.points) {
        Some(f) => format!(
            "EPANET uses head = {} - {} × flow^{}. Greatest head {} {}, greatest flow {} {}.",
            fmt_trim(f.a, 2), crate::properties::readable(f.b), fmt_trim(f.c, 3), fmt_trim(f.a, 2), unit(&axes[1]), fmt_trim(f.max_flow(), 1), unit(&axes[0])
        ),
        None if b.points.len() == 1 => return None,
        None => "EPANET connects the points with straight lines.".into(),
    })
}

/// Line with its points, always completely in view. `read` words the values under the pointer.
pub fn plot(ui: &mut Ui, axes: &[String; 2], line: &[[f64; 2]], points: &[[f64; 2]], height: f32, read: impl Fn([f64; 2]) -> String) {
    let p = palette(ui.ctx());
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, format!("Chart of {} by {}", axes[1], axes[0])));
    let values = || line.iter().chain(points).filter(|v| v[0].is_finite() && v[1].is_finite());
    if values().next().is_none() {
        return;
    }
    let limits = |i: usize, from: (f64, f64)| values().fold(from, |(a, b), v| (a.min(v[i]), b.max(v[i])));
    let pen = Pen::new(ui, p.container_global);
    let row = pen.row();

    // The title of the vertical axis stands above it, so that it fits at every height.
    let (top, bottom) = (rect.top() + row + 8.0, rect.bottom() - 2.0 * row - 8.0);
    let (y_range, y_step) = nice_range(limits(1, (0.0, 0.0)), (((bottom - top) / (2.5 * row)) as usize).clamp(1, 6));
    let y = Axis::new(y_range, [bottom, top]);
    let y_name = |v: f64| fixed(v, step_decimals(y_step));
    let left = ticks(y_range, y_step).map(|v| pen.width(&y_name(v))).fold(0.0, f32::max) + 6.0;
    let area = Rect::from_min_max(pos2(rect.left() + left, top), pos2(rect.right() - row, bottom));
    if area.width() < row || area.height() < row {
        return;
    }
    let x = Axis::new(limits(0, (f64::INFINITY, f64::NEG_INFINITY)), [area.left() + 6.0, area.right()]);
    // As many numbers as fit side by side.
    let names = |step: f64| ticks((x.lo, x.hi), step).map(move |v| fixed(v, step_decimals(step)));
    let fits = |step: &f64| f64::from(names(*step).map(|t| pen.width(&t)).fold(0.0, f32::max) + 12.0) <= step * x.scale();
    let x_step = (1..=6).rev().map(|n| nice_step(x.hi - x.lo, n)).find(fits).unwrap_or(x.hi - x.lo);
    pen.y_grid(area, &y, y_step, y_name);
    pen.x_grid(area, &x, x_step, |v| fixed(v, step_decimals(x_step)));
    pen.text_within(rect.left_top(), Align2::LEFT_TOP, &axes[1], p.element_active, rect.width());
    pen.text_within(pos2(area.center().x, rect.bottom()), Align2::CENTER_BOTTOM, &axes[0], p.element_active, rect.width());

    let at = |v: &[f64; 2]| pos2(x.at(v[0]), y.at(v[1]));
    pen.line(&line.iter().map(at).collect::<Vec<_>>(), 2.0, p.series[0], Dash::Solid);
    points.iter().for_each(|v| pen.dot(at(v), p.series[0]));
    let Some(pointer) = r.hover_pos().filter(|q| area.expand(6.0).contains(*q)) else { return };
    // An entered point close to the pointer, else the line above or below it.
    let near = points.iter().map(|v| (at(v).distance(pointer), *v)).filter(|(d, _)| *d < 12.0).min_by(|a, b| a.0.total_cmp(&b.0));
    let across = x.value(pointer.x);
    let on_line = || line.windows(2).find(|w| w[0][0] <= across && across <= w[1][0]).map(|w| {
        let span = w[1][0] - w[0][0];
        [across, if span > 0.0 { w[0][1] + (w[1][1] - w[0][1]) * (across - w[0][0]) / span } else { w[1][1] }]
    });
    if let Some(v) = near.map(|(_, v)| v).or_else(on_line) {
        pen.dot(at(&v), p.element_active);
        value_tip(&r, read(v));
    }
}

/// Line of the values that the engine uses, and the entered points.
fn chart(ui: &mut Ui, b: &Body, axes: &[String; 2], height: f32) {
    let point = |v: &Point2| [v.x, v.y];
    let line: Vec<[f64; 2]> = match (b.kind, pump_fit(&b.points)) {
        (Kind::Epanet(CurveType::Pump), Some(f)) => {
            let end = f.max_flow();
            (0..=60).map(|i| end * f64::from(i) / 60.0).map(|q| [q, f.head(q)]).collect()
        }
        (k, _) if k.steps() => {
            let corner = b.points.windows(2).flat_map(|w| [point(&w[0]), [w[1].x, w[0].y]]);
            corner.chain(b.points.last().map(point)).collect()
        }
        _ => b.points.iter().map(point).collect(),
    };
    let points: Vec<[f64; 2]> = b.points.iter().map(point).collect();
    plot(ui, axes, &line, &points, height, |v| {
        format!("{}: {}\n{}: {}", axes[0], fmt_trim(v[0], 3), axes[1], fmt_trim(v[1], 3))
    });
}

impl DialogView for Curves {
    fn name(&self) -> &'static str {
        "Curves"
    }

    fn show(&mut self, ctx: &Context, s: &mut State) -> bool {
        let model = s.doc.model().clone();
        let fresh = || Body {
            kind: if s.doc.is_epanet() { Kind::Epanet(CurveType::Pump) } else { Kind::Swmm(SwmmCurveType::Storage) },
            comment: String::new(),
            points: Vec::new(),
        };
        self.book.sync(s, || read(&model), fresh);
        let foreign = |b: &Body| matches!(b.kind, Kind::Epanet(_)) != s.doc.is_epanet();
        if self.book.draft.value.iter().any(|n| foreign(&n.body)) {
            // A project of the other engine was opened.
            return false;
        }
        if let Some(text) = table::take_paste(ctx) && let Some(n) = self.book.current() {
            let rows = table::numbers(&text, 2);
            if let Ok(rows) = &rows {
                n.body.points = rows.iter().map(|r| Point2::new(r[0], r[1])).collect();
            }
            self.pasted = Some(rows.map(|r| r.len()));
        }
        let blocked = self.blocked();
        let can = self.book.draft.can_apply() && blocked.is_none();
        let action = Dialog::new(self.name(), Icon::TREND, [860.0, 600.0]).accept("Apply", can).show(ctx, |ui| {
            self.book.draft.notice(ui);
            // The editor says it for the open curve.
            let open = self.book.current().map(|n| format!("Curve {}: ", n.id)).unwrap_or_default();
            if let Some(why) = blocked.filter(|why| !why.starts_with(&open)) {
                message(ui, Severity::Warning, why);
                ui.add_space(4.0);
            }
            let height = visible_height(ui);
            ui.horizontal_top(|ui| {
                let side = 220.0_f32.min(ui.available_width() * 0.35);
                ui.allocate_ui(egui::vec2(side, height), |ui| {
                    ui.vertical(|ui| {
                        self.book.list(ui, &model, height, fresh, |b| b.kind.name().into(), |b| {
                            fatal(&b.points).is_some() || !remarks(b.kind, &b.points).is_empty()
                        });
                    });
                });
                ui.add_space(metrics_of(ui.ctx()).row / 4.0);
                ui.vertical(|ui| self.editor(ui, &model, height));
            });
        });
        if action == DialogAction::Accept {
            match &model {
                Model::Epanet(_) => self.book.apply_epanet(s, "Edit curves", write_epanet),
                Model::Swmm(_) => self.book.apply_swmm(s, "Edit curves", write_swmm),
            }
        }
        action == DialogAction::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn points(list: &[(f64, f64)]) -> Vec<Point2> {
        list.iter().map(|(x, y)| Point2::new(*x, *y)).collect()
    }

    #[test]
    fn one_point_pump_curve() {
        let f = pump_fit(&points(&[(10.0, 30.0)])).unwrap();
        assert!((f.a - 40.0).abs() < 1e-3);
        assert!((f.head(10.0) - 30.0).abs() < 1e-9);
        assert!((f.max_flow() - 20.0).abs() < 1e-9);
        assert!((f.c - 2.0).abs() < 1e-4);
    }

    #[test]
    fn three_point_pump_curve_goes_through_its_points() {
        let p = points(&[(0.0, 50.0), (20.0, 42.0), (40.0, 15.0)]);
        let f = pump_fit(&p).unwrap();
        assert!(p.iter().all(|p| (f.head(p.x) - p.y).abs() < 1e-9), "{f:?}");
        assert_eq!(pump_fit(&points(&[(0.0, 50.0), (20.0, 55.0), (40.0, 15.0)])), None);
        assert_eq!(pump_fit(&points(&[(1.0, 50.0), (20.0, 42.0), (40.0, 15.0)])), None);
    }

    #[test]
    fn rows_that_stop_the_engine_are_named() {
        assert!(fatal(&[]).is_some());
        assert!(fatal(&points(&[(0.0, 1.0), (2.0, 1.0), (2.0, 3.0)])).unwrap().contains("Row 3"));
        assert_eq!(fatal(&points(&[(0.0, 1.0), (2.0, 1.0)])), None);
    }

    #[test]
    fn curves_are_checked_for_their_purpose() {
        let r = |k, p: &[(f64, f64)]| remarks(k, &points(p)).len();
        let pump = Kind::Epanet(CurveType::Pump);
        assert_eq!((r(pump, &[(10.0, 30.0)]), r(pump, &[(0.0, 30.0), (10.0, 35.0)]), r(pump, &[(0.0, 30.0), (10.0, 25.0)])), (0, 1, 0));
        assert_eq!(r(Kind::Epanet(CurveType::Efficiency), &[(10.0, 130.0)]), 1);
        assert_eq!(r(Kind::Epanet(CurveType::Volume), &[(0.0, 10.0), (1.0, 5.0)]), 1);
        assert_eq!(r(Kind::Swmm(SwmmCurveType::Shape), &[(0.0, 0.0), (2.0, 1.0)]), 1);
        assert_eq!(r(Kind::Swmm(SwmmCurveType::Diversion), &[(10.0, 12.0)]), 1);
        assert_eq!(r(Kind::Swmm(SwmmCurveType::Pump4), &[(0.0, 0.0), (1.0, 20.0)]), 0);
    }
}
