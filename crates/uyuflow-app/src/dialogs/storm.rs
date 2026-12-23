//! Rainfall for a simulation, from the statistics of a rainfall station.

use egui::{Align, Context, CornerRadius, Layout, Rect, Sense, Ui, pos2, vec2};
use openbridge_egui::{Button, Dialog, DialogAction, Icon, Severity, message, metrics_of, palette, property, section, segmented};
use uyuflow_core::swmm::model::SwmmModel;
use uyuflow_core::swmm::storm::{Rainfall, Storm};
use uyuflow_core::util::fmt_num;

use super::DialogView;
use crate::fields;
use crate::results::plot::{Axis, Pen, nice_range, value_tip, short, step_decimals, ticks, time_step, fixed};
use crate::state::State;

#[derive(Clone, Copy, PartialEq)]
enum Source {
    Table,
    Formula,
}

pub struct DesignStorm {
    source: Source,
    rows: Vec<(Option<f64>, Option<f64>)>,
    formula: [Option<f64>; 3],
    duration: f64,
    step: f64,
    peak_pct: f64,
    series: String,
    gages: Vec<(String, bool)>,
}

impl DesignStorm {
    pub fn new(s: &State) -> Self {
        let gages = s.doc.swmm().map(|m| m.rain_gages.iter().map(|g| (g.id.clone(), true)).collect()).unwrap_or_default();
        Self {
            source: Source::Table,
            rows: vec![(None, None); 5],
            formula: [None; 3],
            duration: 120.0,
            step: 5.0,
            peak_pct: 40.0,
            series: "DESIGN-STORM".into(),
            gages,
        }
    }

    /// The storm as entered, or what is still missing.
    fn storm(&self) -> Result<Storm, String> {
        let rainfall = match self.source {
            Source::Table => {
                let half = self.rows.iter().any(|r| r.0.is_some() != r.1.is_some());
                if half {
                    return Err("Every duration needs a depth".into());
                }
                Rainfall::Depths(self.rows.iter().filter_map(|r| Some((r.0?, r.1?))).collect())
            }
            Source::Formula => {
                let [Some(a), Some(b), Some(c)] = self.formula else { return Err("Enter a, b and c".into()) };
                Rainfall::Formula { a, b, c }
            }
        };
        let storm = Storm { rainfall, duration_min: self.duration as u32, step_min: self.step as u32, peak: self.peak_pct / 100.0 };
        storm.blocks().map_err(|e| e.to_string())?;
        Ok(storm)
    }

    fn is_empty(&self) -> bool {
        match self.source {
            Source::Table => self.rows.iter().all(|r| r.0.is_none() && r.1.is_none()),
            Source::Formula => self.formula.iter().all(Option::is_none),
        }
    }

    fn form(&mut self, ui: &mut Ui, m: &SwmmModel) {
        let si = m.is_si();
        let depth = if si { "mm" } else { "in" };
        section(ui, "Rainfall of the return period");
        property(ui, "Known as", |ui| {
            segmented(ui, &mut self.source, &[(Source::Table, "Depths"), (Source::Formula, "Formula")])
        });
        match self.source {
            Source::Table => {
                let mut remove = None;
                let rows = self.rows.len();
                for (i, (t, d)) in self.rows.iter_mut().enumerate() {
                    property(ui, if i == 0 { "Duration and depth" } else { "" }, |ui| {
                        ui.push_id(i, |ui| {
                            ui.horizontal(|ui| {
                                let size = vec2((ui.available_width() - 52.0) / 2.0, metrics_of(ui.ctx()).control);
                                let layout = egui::Layout::left_to_right(egui::Align::Center);
                                for (salt, v, unit) in [("t", t, "min"), ("d", d, depth)] {
                                    ui.allocate_ui_with_layout(size, layout, |ui| {
                                        fields::optional(ui, salt, v, "", unit, 1e-3..=1e5);
                                    });
                                }
                                let b = ui.add_enabled(rows > 2, Button::icon_only(Icon::DELETE, format!("Remove row {}", i + 1)));
                                if b.clicked() {
                                    remove = Some(i);
                                }
                            });
                        });
                    });
                }
                if let Some(i) = remove {
                    self.rows.remove(i);
                }
                property(ui, "", |ui| {
                    if ui.add(Button::new("Add a duration").icon(Icon::WIDGET_ADD)).clicked() {
                        self.rows.push((None, None));
                    }
                });
            }
            Source::Formula => {
                let unit = m.options.flow_units.rain_label();
                // Columns stretch the lines of a text to both edges.
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    ui.label(format!("i = a / (t + b)^c with the intensity i in {unit} and the duration t in minutes"));
                });
                for (name, v, max) in [("a", 0, 1e6), ("b", 1, 1e4), ("c", 2, 1.0)] {
                    property(ui, name, |ui| fields::optional(ui, name, &mut self.formula[v], "", "", 0.0..=max));
                }
            }
        }
        section(ui, "Storm");
        property(ui, "Duration", |ui| fields::number(ui, "duration", &mut self.duration, "min", 2.0..=10_080.0));
        property(ui, "Time step", |ui| fields::number(ui, "step", &mut self.step, "min", 1.0..=1440.0));
        property(ui, "Peak after", |ui| fields::number(ui, "peak", &mut self.peak_pct, "%", 0.0..=100.0));
        (self.duration, self.step) = (self.duration.round(), self.step.round());
        section(ui, "Use in the project");
        property(ui, "Time series", |ui| fields::text(ui, "series", &mut self.series, "Name"));
        match self.gages.len() {
            0 => _ = property(ui, "Rain gage", |ui| ui.label("A new one is added")),
            _ => {
                for (i, (id, on)) in self.gages.iter_mut().enumerate() {
                    property(ui, if i == 0 { "Rain gages" } else { "" }, |ui| ui.checkbox(on, id.as_str()));
                }
            }
        }
    }
}

/// What the user should know before using the storm.
fn remarks(m: &SwmmModel, name: &str, gages: &[String]) -> Vec<(Severity, String)> {
    let mut out = Vec::new();
    if m.time_series.iter().any(|t| t.id.eq_ignore_ascii_case(name)) {
        out.push((Severity::Caution, format!("The time series {name} exists and will be replaced.")));
    }
    let dry = m.subcatchments.iter().filter(|c| !m.rain_gages.is_empty() && !gages.contains(&c.rain_gage)).count();
    if m.subcatchments.is_empty() {
        out.push((Severity::Caution, "The project has no subcatchments, so the rain runs off nowhere yet.".into()));
    } else if dry > 0 {
        out.push((Severity::Info, format!("{dry} of {} subcatchments use another rain gage.", m.subcatchments.len())));
    }
    out
}

fn result(ui: &mut Ui, m: &SwmmModel, storm: &Result<Storm, String>, empty: bool, name: &str, gages: &[String]) {
    section(ui, "Result");
    match storm {
        Ok(storm) => {
            let blocks = storm.blocks().unwrap_or_default();
            let total: f64 = blocks.iter().sum();
            let depth = if m.is_si() { "mm" } else { "in" };
            property(ui, "Total depth", |ui| ui.label(format!("{} {depth}", fmt_num((total * 100.0).round() / 100.0))));
            chart(ui, &blocks, f64::from(storm.step_min), m.options.flow_units.rain_label());
            remarks(m, name, gages).iter().for_each(|(sev, t)| _ = message(ui, *sev, t.as_str()));
        }
        // Nothing entered yet is no mistake.
        Err(_) if empty => _ = message(ui, Severity::Info, "No values are suggested, because rainfall differs from place to place."),
        Err(e) => _ = message(ui, Severity::Caution, e.as_str()),
    }
}

/// Intensity over time as bars.
fn chart(ui: &mut Ui, blocks: &[f64], step: f64, unit: &str) {
    let p = palette(ui.ctx());
    let (all, response) = ui.allocate_exact_size(vec2(ui.available_width(), 220.0), Sense::hover());
    let pen = Pen::new(ui, p.container_background);
    let intensity: Vec<f64> = blocks.iter().map(|d| d * 60.0 / step).collect();
    let top = intensity.iter().copied().fold(0.0, f64::max);
    let ((_, hi), dy) = nice_range((0.0, top), 4);
    let row = pen.row();
    let label = |v: f64| fixed(v, step_decimals(dy));
    let left = ticks((0.0, hi), dy).map(|v| pen.width(&label(v))).fold(0.0, f32::max) + 8.0;
    let plot = Rect::from_min_max(all.min + vec2(left, row + 4.0), all.max - vec2(8.0, row + 4.0));
    pen.text(all.min, egui::Align2::LEFT_TOP, format!("Intensity, {unit}"), p.element_neutral);
    let y = Axis::new((0.0, hi), [plot.bottom(), plot.top()]);
    let minutes = step * blocks.len() as f64;
    let x = Axis::new((0.0, minutes), [plot.left(), plot.right()]);
    for v in ticks((0.0, hi), dy) {
        pen.segment(pos2(plot.left(), y.at(v)), pos2(plot.right(), y.at(v)), 1.0, pen.grid);
        pen.text(pos2(plot.left() - 6.0, y.at(v)), egui::Align2::RIGHT_CENTER, label(v), p.element_neutral);
    }
    let clock = |min: f64| format!("{}:{:02}", min as u32 / 60, min as u32 % 60);
    let dx = (time_step(minutes * 60.0, 6) as f64 / 60.0).max(1.0);
    for v in ticks((0.0, minutes), dx) {
        pen.text(pos2(x.at(v), plot.bottom() + 4.0), egui::Align2::CENTER_TOP, clock(v), p.element_neutral);
    }
    let width = x.at(step) - x.at(0.0);
    let gap = if width > 6.0 { 2.0 } else { 0.0 };
    let round = if width > 12.0 { 3 } else { 0 };
    let hovered = response.hover_pos().filter(|h| plot.x_range().contains(h.x)).map(|h| (x.value(h.x) / step) as usize);
    for (i, v) in intensity.iter().enumerate() {
        let from = x.at(i as f64 * step) + gap / 2.0;
        let bar = Rect::from_min_max(pos2(from, y.at(*v)), pos2(from + width - gap, plot.bottom()));
        let color = if hovered == Some(i) { p.series[0] } else { p.series[0].gamma_multiply(0.85) };
        pen.painter.rect_filled(bar, CornerRadius { nw: round, ne: round, sw: 0, se: 0 }, color);
    }
    if let Some((i, v)) = hovered.and_then(|i| Some((i, intensity.get(i)?))) {
        let (from, to) = (clock(i as f64 * step), clock((i + 1) as f64 * step));
        value_tip(&response, format!("{from} – {to}\n{} {unit}", short(*v)));
    }
}

impl DialogView for DesignStorm {
    fn name(&self) -> &'static str {
        "Design storm"
    }

    fn show(&mut self, ctx: &Context, s: &mut State) -> bool {
        let Some(m) = s.doc.swmm().cloned() else { return false };
        let storm = self.storm();
        let gages: Vec<String> = self.gages.iter().filter(|g| g.1).map(|g| g.0.clone()).collect();
        let name = self.series.trim().to_owned();
        let name_ok = !name.is_empty() && !name.contains(char::is_whitespace);
        let ready = storm.is_ok() && name_ok && (self.gages.is_empty() || !gages.is_empty());
        let action = Dialog::new(self.name(), Icon::RAIN, [920.0, 620.0]).accept("Use storm", ready).show(ctx, |ui| {
            ui.label(
                "Enter the rainfall of your station for one return period. The storm is built so that every duration around its peak \
                 has the depth of these statistics (alternating blocks).",
            );
            // The result stays in view while the values are entered.
            let gap = std::mem::replace(&mut ui.spacing_mut().item_spacing.x, 24.0);
            ui.columns(2, |c| {
                let [left, right] = c else { return };
                left.spacing_mut().item_spacing.x = gap;
                right.spacing_mut().item_spacing.x = gap;
                self.form(left, &m);
                result(right, &m, &storm, self.is_empty(), &name, &gages);
                if !name_ok {
                    message(right, Severity::Caution, "The time series needs a name without spaces.");
                }
            });
        });
        match (action, storm) {
            (DialogAction::Accept, Ok(storm)) => {
                let used = s.doc.edit_swmm("Design storm", |m| storm.assign(m, &name, &gages));
                match used {
                    Some(Ok(g)) => s.toast(Severity::Ok, format!("{name} rains at {}", g.join(", "))),
                    Some(Err(e)) => s.toast(Severity::Alarm, e.to_string()),
                    None => {}
                }
                false
            }
            (DialogAction::Close, _) => false,
            _ => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use egui_kittest::kittest::Queryable;
    use openbridge_egui::{Scheme, Theme};

    use super::*;
    use crate::command::Command;
    use crate::document::{Document, Model};
    use crate::prefs::Prefs;
    use crate::ui_tests::{shot, window};

    /// The storm from fields filled in order, and the picture before it is accepted.
    fn entered(scheme: Scheme, formula: bool, values: &[&str]) -> SwmmModel {
        let mut w = window(Prefs { theme: Theme { scheme, ..Default::default() }, ..Default::default() }, [1360.0, 900.0]);
        w.state_mut().state.set_document(Document::imported(Model::Swmm(SwmmModel::sample_gravity_sewer().into())));
        w.run_steps(3);
        w.state_mut().state.send(Command::DesignStorm);
        w.run_steps(4);
        if formula {
            w.get_by_label("Formula").click();
            w.run_steps(3);
        }
        for (i, v) in values.iter().enumerate() {
            // The first field is the search of the browser.
            let field = |w: &crate::ui_tests::Window| w.get_all_by_role(egui::accesskit::Role::TextInput).nth(i + 1).unwrap().rect().center();
            let at = field(&w);
            crate::ui_tests::click_at(&mut w, at);
            w.run_steps(2);
            w.get_all_by_role(egui::accesskit::Role::TextInput).nth(i + 1).unwrap().type_text(v);
            w.run_steps(2);
            w.key_press(egui::Key::Enter);
            w.run_steps(2);
        }
        shot(&mut w, &format!("storm-{}", scheme.name()));
        w.get_by_label("Use storm").click();
        w.run_steps(4);
        assert_eq!(w.state().state.doc.undo_label(), Some("Design storm"));
        SwmmModel::clone(w.state().state.doc.swmm().unwrap())
    }

    #[test]
    fn the_storm_goes_to_the_gage() {
        let depth = |m: &SwmmModel| m.time_series.last().unwrap().entries.iter().map(|e| e.value / 12.0).sum::<f64>();
        let m = entered(Scheme::Day, true, &["1200", "12", "0,8"]);
        assert_eq!((m.rain_gages.len(), m.rain_gages[0].interval.as_str()), (1, "0:05"));
        assert!((depth(&m) - 1200.0 / 132f64.powf(0.8) * 2.0).abs() < 0.01, "{}", depth(&m));
        let m = entered(Scheme::Night, false, &["5", "9.5", "30", "20", "120", "32"]);
        assert!((depth(&m) - 32.0).abs() < 0.01, "{}", depth(&m));
        let most = m.time_series.last().unwrap().entries.iter().map(|e| e.value).fold(0.0, f64::max);
        assert!((most - 9.5 * 12.0).abs() < 0.01);
    }
}
