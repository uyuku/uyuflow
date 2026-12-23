//! Pump curve with the curve of the network and the operating point.

use std::sync::Arc;

use egui::{Align, Align2, Layout, PopupAnchor, Rect, ScrollArea, Sense, Tooltip, Ui, UiBuilder, pos2, vec2};
use openbridge_egui::{Button, Severity, choice, message, palette, progress};

use super::plot::{Axis, Dash, Pen, Sample, decimals, fixed, nice_range, step_decimals};
use super::pump::{HeadCurve, Request, duty, efficiency};
use super::{Rows, exact, export, export_menu, facts, hint};
use crate::document::{Document, Model};
use crate::element::{Element, Kind};
use crate::state::State;
use crate::task::Task;
use crate::vector;

type Points = Vec<(f64, f64)>;

/// Everything drawn for one pump at one time.
#[derive(Debug, Clone, Default)]
struct Curves {
    head: Points,
    /// At full speed, when the pump turns slower or faster.
    full_speed: Points,
    efficiency: Points,
    duty: Option<(f64, f64)>,
    /// Operating points at all report times.
    others: Points,
    speed: f64,
    flow_unit: &'static str,
    head_unit: &'static str,
    facts: Vec<(String, String)>,
}

impl Curves {
    fn of(doc: &Document, pump: &str) -> Result<Self, String> {
        let (Some(Model::Epanet(m)), Some(r)) = (doc.simulated(), doc.epanet_results()) else {
            return Err("There are no results.".into());
        };
        let p = m.pumps.iter().find(|p| p.id == pump).ok_or("The pump is new. Run the simulation again.")?;
        let curve = HeadCurve::of(m, p)?;
        let link = r.link_idx(pump).ok_or("The pump has no results.")?;
        let at = |s: &uyuflow_core::series::Series| s.get(doc.period, link);
        let duty_now = duty(r, p, doc.period);
        let speed = at(&r.setting).filter(|s| *s > 0.0 && duty_now.is_some()).or(p.speed).unwrap_or(1.0);
        let others: Points = (0..r.periods()).filter_map(|i| duty(r, p, i)).collect();
        let used = others.iter().map(|d| d.0).fold(0.0, f64::max);
        let to = curve.greatest_flow(speed).unwrap_or(2.0 * used).max(1.05 * used);
        let line = |speed: f64, to: f64| -> Points {
            // The head of a pump of constant power grows without bound towards zero flow.
            let from = if matches!(curve, HeadCurve::ConstantPower(_)) { 0.2 * used.max(1e-6) } else { 0.0 };
            (0..=80).map(|i| from + (to - from) * f64::from(i) / 80.0).map(|q| (q, curve.head(q, speed))).filter(|p| p.1 >= -1e-9).collect()
        };
        let u = m.hydraulics.flow_units;
        let mut facts = vec![("State".to_owned(), if duty_now.is_some() { "Running" } else { "Off" }.to_owned())];
        let mut add = |name: &str, v: f64, unit: &str| {
            facts.push((name.to_owned(), format!("{} {unit}", fixed(v, decimals(v))).trim_end().to_owned()));
        };
        if let Some((q, h)) = duty_now {
            add("Speed", speed, "");
            add("Flow", q, u.label());
            add("Head", h, u.length_label());
            let e = efficiency(m, p, q, speed).unwrap_or(m.energy.global_efficiency);
            add("Efficiency", e, "%");
            let (q, h) = (u.to_lps(q) / 1000.0, h * u.meters_per_length());
            add("Power", 9.80665 * m.hydraulics.specific_gravity * q * h / (e / 100.0), "kW");
        }
        if let Some(q) = curve.greatest_flow(speed) {
            add("Largest flow", q, u.label());
            add("Head at no flow", curve.head(0.0, speed), u.length_label());
        }
        let flows = line(speed, to);
        Ok(Self {
            efficiency: flows.iter().filter_map(|(q, _)| Some((*q, efficiency(m, p, *q, speed)?))).collect(),
            head: flows,
            full_speed: if (speed - 1.0).abs() > 1e-3 { line(1.0, curve.greatest_flow(1.0).unwrap_or(to)) } else { Vec::new() },
            duty: duty_now, others, speed, flow_unit: u.label(), head_unit: u.length_label(), facts,
        })
    }

    fn greatest(&self) -> f64 {
        self.head.iter().chain(&self.full_speed).map(|p| p.0).fold(0.0, f64::max)
    }

    /// Draws the head and, below it on the same flow axis, the efficiency. Returns the flow axis.
    fn paint(&self, pen: &Pen, area: Rect, system: &Points, pointed: Option<f64>) -> Axis {
        let p = pen.p;
        let (row, foot) = (pen.row(), 2.0 * pen.row() + 8.0);
        let two = !self.efficiency.is_empty();
        let top = area.top() + row + 6.0;
        let height = area.bottom() - foot - top;
        let split = if two { top + (height * 0.66).max(height - 130.0) } else { top + height };
        let heads = self.head.iter().chain(&self.full_speed).chain(&self.others).map(|x| x.1);
        let highest = heads.clone().filter(|v| v.is_finite()).fold(0.0, f64::max);
        // A steep system curve must not squeeze the pump curve.
        let system: Points = system.iter().copied().filter(|x| x.1 <= 1.5 * highest).collect();
        let (lo, hi) = uyuflow_core::series::finite_range(heads.chain(system.iter().map(|x| x.1))).unwrap_or((0.0, 1.0));
        let marks = |h: f32| (h / (row * 2.0)).clamp(2.0, 7.0) as usize;
        let (range, step) = nice_range((lo.min(0.0), hi), marks(split - top));
        let left = [range.0, range.1].map(|v| pen.width(&fixed(v, step_decimals(step)))).into_iter().fold(pen.width("100"), f32::max) + 12.0;
        let plot = |a: f32, b: f32| Rect::from_min_max(pos2(area.left() + left, a), pos2(area.right() - 16.0, b));
        let upper = plot(top, split);
        let (flows, flow_step) = nice_range((0.0, self.greatest()), (upper.width() / 80.0) as usize);
        let x = Axis::new(flows, [upper.left(), upper.right()]);
        let y = Axis::new(range, [upper.bottom(), upper.top()]);
        let d = step_decimals(flow_step);
        let line = |points: &Points, y: &Axis| points.iter().map(|q| pos2(x.at(q.0), y.at(q.1))).collect::<Vec<_>>();
        pen.y_grid(upper, &y, step, |v| fixed(v, step_decimals(step)));
        let inner = pen.clipped(upper.expand(6.0));
        inner.line(&line(&self.full_speed, &y), 1.5, pen.faint(), Dash::Solid);
        inner.line(&line(&self.head, &y), 2.0, p.series[0], Dash::Solid);
        inner.line(&line(&system, &y), 2.0, p.series[1], Dash::Solid);
        for o in line(&self.others, &y) {
            inner.painter.circle_filled(o, 2.5, pen.faint());
        }
        let mut lower = None;
        if two {
            let rect = plot(split + row + 12.0, area.bottom() - foot);
            let e = Axis::new((0.0, 100.0), [rect.bottom(), rect.top()]);
            pen.baseline(upper);
            pen.text(pos2(rect.left(), rect.top() - 3.0), Align2::LEFT_BOTTOM, "Efficiency, %", p.element_active);
            pen.y_grid(rect, &e, 50.0, |v| fixed(v, 0));
            pen.line(&line(&self.efficiency, &e), 2.0, p.series[2], Dash::Solid);
            lower = Some((rect, e));
        }
        let last = lower.map_or(upper, |l| l.0);
        if two {
            for v in super::plot::ticks(flows, flow_step) {
                pen.segment(pos2(x.at(v), upper.top()), pos2(x.at(v), upper.bottom()), 1.0, pen.grid);
            }
        }
        pen.x_grid(last, &x, flow_step, |v| fixed(v, d));
        pen.text(pos2(last.center().x, area.bottom()), Align2::CENTER_BOTTOM, format!("Flow, {}", self.flow_unit), p.element_active);
        if let Some((q, h)) = self.duty {
            let below = lower.and_then(|(r, e)| Some((r, e, interpolate(&self.efficiency, q)?)));
            for (rect, y, v) in std::iter::once((upper, y, h)).chain(below) {
                pen.reference(pos2(x.at(q), y.at(v)), pos2(x.at(q), rect.bottom()), p.element_neutral);
                pen.dot(pos2(x.at(q), y.at(v)), p.element_active);
            }
        }
        if let Some(q) = pointed {
            pen.segment(pos2(x.at(q), upper.top()), pos2(x.at(q), last.bottom()), 1.0, p.tick_primary);
        }
        let title = pen.text(pos2(upper.left(), area.top()), Align2::LEFT_TOP, format!("Head, {}", self.head_unit), p.element_active);
        let head = format!("Pump at speed {}", super::section::trim(self.speed));
        let mut items = vec![(if self.full_speed.is_empty() { "Pump" } else { &head }, Sample::Line(p.series[0], 2.0, Dash::Solid))];
        if !self.full_speed.is_empty() {
            items.push(("At full speed", Sample::Line(pen.faint(), 2.0, Dash::Solid)));
        }
        if !system.is_empty() {
            items.push(("Network", Sample::Line(p.series[1], 2.0, Dash::Solid)));
        }
        if self.duty.is_some() {
            items.push(("Now", Sample::Dot(p.element_active)));
        }
        if !self.others.is_empty() {
            items.push(("Other times", Sample::Dot(pen.faint())));
        }
        pen.legend(pos2(title.right() + 24.0, title.center().y), upper.right() + 16.0, &items);
        x
    }

    fn rows(&self, system: &Points) -> Rows {
        let (q, h) = (self.flow_unit, self.head_unit);
        let mut out = vec![[format!("Flow, {q}"), format!("Pump head, {h}"), format!("Network head, {h}"), "Efficiency, %".into()].to_vec()];
        let mut flows: Vec<f64> = self.head.iter().step_by(4).map(|p| p.0).chain(system.iter().map(|p| p.0)).collect();
        flows.sort_by(f64::total_cmp);
        flows.dedup();
        let cell = |points: &Points, q: f64| interpolate(points, q).map_or(String::new(), exact);
        out.extend(flows.iter().map(|q| vec![exact(*q), cell(&self.head, *q), cell(system, *q), cell(&self.efficiency, *q)]));
        out
    }
}

/// Value between points in ascending order; none beyond them.
fn interpolate(points: &Points, x: f64) -> Option<f64> {
    let i = points.partition_point(|p| p.0 < x);
    let b = points.get(i)?;
    if b.0 == x {
        return Some(b.1);
    }
    let a = points.get(i.checked_sub(1)?)?;
    Some(a.1 + (x - a.0) / (b.0 - a.0) * (b.1 - a.1))
}

type Key = (u64, String, usize);

#[derive(Default)]
pub struct PumpView {
    pump: Option<String>,
    /// Pump selected on the map when it was last looked at.
    seen: Option<String>,
    key: Option<Key>,
    curves: Option<Result<Curves, String>>,
    task: Option<(Key, Task<Result<Points, String>>)>,
    system: Option<(Key, Result<Points, String>)>,
}

impl PumpView {
    pub fn show(&mut self, ui: &mut Ui, s: &mut State, choose: &mut dyn FnMut(&mut Ui, &State)) {
        let pumps: Vec<String> = s.doc.epanet().map(|m| m.pumps.iter().map(|p| p.id.clone()).collect()).unwrap_or_default();
        let selected = s.doc.selection.iter().find(|e| e.kind == Kind::Pump).map(|e| e.id.clone());
        if selected != self.seen {
            self.seen.clone_from(&selected);
            self.pump = selected.or(self.pump.take());
        }
        if !self.pump.as_ref().is_some_and(|p| pumps.contains(p)) {
            self.pump = pumps.first().cloned();
        }
        self.update(s);
        ui.horizontal(|ui| {
            choose(ui, s);
            if let Some(pump) = &mut self.pump {
                ui.scope(|ui| {
                    ui.set_max_width(150.0);
                    let before = pump.clone();
                    choice(ui, "pump", pump, pumps.iter().cloned(), |p| format!("Pump {p}"));
                    if *pump != before {
                        s.reveal(Element::new(Kind::Pump, pump.as_str()));
                    }
                });
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let curves = self.curves.as_ref().and_then(|c| c.as_ref().ok());
                if let Some(what) = export_menu(ui, curves.is_some(), true)
                    && let Some(c) = curves
                {
                    let (title, system) = (format!("{}: pump {}", s.doc.file_stem(), self.pump.clone().unwrap_or_default()), self.network());
                    export(s, what, "Pump curve", || picture(c, &system, &title), || c.rows(&system));
                }
            });
        });
        match &self.curves {
            None => hint(ui, "The network has no pumps."),
            Some(Err(e)) => hint(ui, e),
            Some(Ok(c)) => {
                let area = ui.available_rect_before_wrap();
                let (plot, list) = area.split_left_right_at_x(area.right() - (area.width() * 0.4).min(290.0));
                self.plot(&mut ui.new_child(UiBuilder::new().max_rect(plot)), c);
                let mut cancel = false;
                self.list(&mut ui.new_child(UiBuilder::new().max_rect(list.with_min_x(list.left() + 12.0))), c, &mut cancel);
                if cancel && let Some((key, _)) = self.task.take() {
                    self.system = Some((key, Err("The curve of the network was not computed.".into())));
                }
            }
        }
    }

    /// Curve of the network for what is shown now.
    fn network(&self) -> Points {
        self.system.as_ref().filter(|(k, _)| Some(k) == self.key.as_ref()).and_then(|(_, r)| r.clone().ok()).unwrap_or_default()
    }

    fn update(&mut self, s: &State) {
        let Some(pump) = self.pump.clone() else {
            (self.curves, self.key) = (None, None);
            return;
        };
        let key = (s.doc.results_serial, pump, s.doc.period);
        if self.key.as_ref() != Some(&key) {
            self.curves = Some(Curves::of(&s.doc, &key.1));
            self.key = Some(key.clone());
        }
        if let Some((k, task)) = &mut self.task
            && let Some(done) = task.poll()
        {
            self.system = Some((k.clone(), done.and_then(|r| r)));
            self.task = None;
        }
        let known = self.system.as_ref().is_some_and(|(k, _)| *k == key) || self.task.as_ref().is_some_and(|(k, _)| *k == key);
        let Some(Ok(c)) = self.curves.as_ref().filter(|_| !known && !s.playback.playing) else { return };
        let (Some(Model::Epanet(m)), Some(r)) = (s.doc.simulated(), s.doc.epanet_results()) else { return };
        let to = c.head.last().map_or(0.0, |p| p.0);
        let request = Request {
            model: Arc::clone(m), results: Arc::clone(r), pump: key.1.clone(), period: key.2,
            flows: (0..=8).map(|i| to * f64::from(i) / 8.0).collect(),
        };
        // Dropping the task of an earlier period stops it.
        self.task = Some((key, Task::spawn(&s.ctx, "Curve of the network", move |job| request.run(job))));
    }

    fn plot(&self, ui: &mut Ui, c: &Curves) {
        ScrollArea::vertical().id_salt("pump").auto_shrink([false, false]).show(ui, |ui| {
            let least = if c.efficiency.is_empty() { 150.0 } else { 240.0 };
            let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), ui.available_height().max(least)), Sense::hover());
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "Pump curve"));
            let pen = Pen::new(ui, palette(ui.ctx()).container_background);
            let system = self.network();
            // The axis is needed before the crosshair is drawn: it depends on the size only.
            let x = c.paint(&pen.clipped(Rect::NOTHING), rect, &system, None);
            let q = r.hover_pos().map(|p| x.value(p.x)).filter(|q| (0.0..=x.hi).contains(q));
            c.paint(&pen, rect, &system, q);
            let Some(q) = q else { return };
            let mut lines = vec![("Flow".to_owned(), format!("{} {}", fixed(q, decimals(x.hi)), c.flow_unit))];
            let curves =
                [("Pump head", &c.head, c.head_unit), ("Network head", &system, c.head_unit), ("Efficiency", &c.efficiency, "%")];
            for (name, points, unit) in curves {
                if let Some(v) = interpolate(points, q) {
                    lines.push((name.to_owned(), format!("{} {unit}", fixed(v, 2))));
                }
            }
            let id = ui.scope_id().with("values");
            let tip = Tooltip::always_open(ui.ctx().clone(), ui.layer_id(), id, PopupAnchor::Pointer).gap(16.0);
            tip.show(|ui| facts(ui, &lines));
        });
    }

    fn list(&self, ui: &mut Ui, c: &Curves, cancel: &mut bool) {
        ScrollArea::vertical().id_salt("pump values").auto_shrink([false, false]).show(ui, |ui| {
            facts(ui, &c.facts);
            ui.add_space(8.0);
            if let Some((_, task)) = &self.task {
                progress(ui, task.progress(), &task.title);
                *cancel = ui.add(Button::new("Cancel")).clicked();
            } else if let Some((_, r)) = self.system.as_ref().filter(|(k, _)| Some(k) == self.key.as_ref()) {
                match r {
                    Err(e) if c.duty.is_some() => _ = message(ui, Severity::Info, e.as_str()),
                    Err(_) => {}
                    Ok(_) => {
                        let text = "The curve of the network is the head it needs for each flow, with the demands, levels and valves of this time.";
                        ui.label(egui::RichText::new(text).small().color(palette(ui.ctx()).element_neutral));
                    }
                }
            }
        });
    }
}

fn picture(c: &Curves, system: &Points, title: &str) -> String {
    vector::draw(vec2(1000.0, if c.efficiency.is_empty() { 560.0 } else { 720.0 }), &|_| None, |ui| {
        let area = ui.max_rect().shrink(16.0);
        let pen = Pen::new(ui, palette(ui.ctx()).frame_primary);
        pen.painter.text(area.min, Align2::LEFT_TOP, title, pen.bold.clone(), pen.p.element_active);
        c.paint(&pen, area.with_min_y(area.top() + 28.0), system, None);
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::results::view_tests::simulated;

    #[test]
    fn values_between_points() {
        let p = vec![(0.0, 10.0), (4.0, 2.0)];
        assert_eq!([0.0, 1.0, 4.0, 5.0].map(|x| interpolate(&p, x)), [Some(10.0), Some(8.0), Some(2.0), None]);
        assert_eq!(interpolate(&Vec::new(), 1.0), None);
    }

    #[test]
    fn power_agrees_with_the_energy_account() {
        let mut doc = simulated("Net1");
        let summary = doc.epanet_results().unwrap().energy[0].clone();
        let mut most = 0.0_f64;
        for p in 0..doc.results().unwrap().periods() {
            doc.period = p;
            let c = Curves::of(&doc, "9").unwrap();
            if let Some((_, text)) = c.facts.iter().find(|f| f.0 == "Power") {
                most = most.max(text.trim_end_matches(" kW").parse().unwrap());
            }
        }
        assert!((most - summary.peak_kw).abs() < 0.02 * summary.peak_kw, "{most} {}", summary.peak_kw);
        assert_eq!(Curves::of(&doc, "none").unwrap_err(), "The pump is new. Run the simulation again.");
    }
}
