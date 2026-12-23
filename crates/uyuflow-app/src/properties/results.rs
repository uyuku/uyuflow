//! Results of one element at the shown time, with the least and greatest value of the whole simulation.

use std::sync::Arc;

use egui::{Align, Label, Layout, RichText, Ui};
use openbridge_egui::{Button, Severity, message, palette, semibold};
use uyuflow_core::epanet::results::{EpanetResults, LinkParameter, LinkState, NodeParameter};
use uyuflow_core::series::Series;
use uyuflow_core::swmm::results::{SwmmLinkParameter, SwmmNodeParameter, SwmmResults, SwmmSubcatchParameter};
use uyuflow_core::util::fmt_trim;

use super::form::{fact, note};
use super::{heading, memo};
use crate::command::Command;
use crate::document::{Model, Results};
use crate::element::{Element, Kind};
use crate::state::State;

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub name: String,
    pub unit: String,
    values: Vec<f64>,
    /// Period and value of the extremes. `None` when nothing was computed.
    pub range: Option<((usize, f64), (usize, f64))>,
}

impl Row {
    fn new(name: impl Into<String>, unit: impl Into<String>, values: Vec<f64>) -> Self {
        let finite = || values.iter().copied().enumerate().filter(|(_, v)| v.is_finite());
        let least = finite().reduce(|a, b| if b.1 < a.1 { b } else { a });
        let most = finite().reduce(|a, b| if b.1 > a.1 { b } else { a });
        Self { name: name.into(), unit: unit.into(), range: least.zip(most), values }
    }
}

fn row(s: &Series, i: usize, name: &str, unit: impl Into<String>) -> Row {
    Row::new(name, unit, s.column(i).collect())
}

fn epanet_rows(m: &uyuflow_core::epanet::model::EpanetModel, r: &EpanetResults, e: &Element) -> Vec<Row> {
    let quality = m.quality.analysis != uyuflow_core::epanet::model::QualityAnalysis::None;
    // Columns that are zero by definition would only hide the others.
    let used = |x: &Row| x.values.iter().any(|v| *v != 0.0);
    if e.kind.is_node() {
        let Some(i) = r.node_idx(&e.id) else { return Vec::new() };
        let all = NodeParameter::ALL.iter().filter(|p| p.is_computed() && (quality || **p != NodeParameter::Quality));
        let rows = all.filter_map(|p| {
            let rare = matches!(p, NodeParameter::DemandDeficit | NodeParameter::EmitterFlow | NodeParameter::LeakageFlow);
            let x = row(r.node_series(*p)?, i, p.as_str(), p.unit(m));
            (!rare || used(&x)).then_some(x)
        });
        rows.collect()
    } else {
        let Some(i) = r.link_idx(&e.id) else { return Vec::new() };
        let all = LinkParameter::ALL.iter().filter(|p| p.is_computed());
        let all = all.filter(|p| quality || !matches!(p, LinkParameter::Quality | LinkParameter::ReactionRate));
        let all = all.filter(|p| e.kind == Kind::Pipe || **p != LinkParameter::FrictionFactor);
        all.filter_map(|p| Some(row(r.link_series(*p)?, i, p.as_str(), p.unit(m)))).collect()
    }
}

fn swmm_rows(r: &SwmmResults, e: &Element) -> Vec<Row> {
    let u = r.flow_units;
    let quality = |all: &[Series], i: usize| -> Vec<Row> {
        r.pollutants.iter().zip(all).map(|(p, s)| row(s, i, &p.name, p.unit)).collect()
    };
    if e.kind == Kind::Subcatchment {
        let Some(i) = r.subcatch_idx(&e.id) else { return Vec::new() };
        let rows = SwmmSubcatchParameter::ALL.iter().map(|p| (p, row(r.subcatch_series(*p), i, p.as_str(), p.unit(u))));
        use SwmmSubcatchParameter::{Infiltration, Rainfall, Runoff};
        rows.filter(|(p, x)| matches!(p, Rainfall | Infiltration | Runoff) || x.values.iter().any(|v| *v != 0.0)).map(|x| x.1).collect()
    } else if e.kind.is_node() {
        let Some(i) = r.node_idx(&e.id) else { return Vec::new() };
        let mut rows: Vec<Row> = SwmmNodeParameter::ALL.iter().map(|p| row(r.node_series(*p), i, p.as_str(), p.unit(u))).collect();
        rows.extend(quality(&r.node_quality, i));
        rows
    } else if e.kind.is_link() {
        let Some(i) = r.link_idx(&e.id) else { return Vec::new() };
        let mut rows = Vec::new();
        for p in SwmmLinkParameter::ALL {
            let mut x = row(r.link_series(*p), i, p.as_str(), p.unit(u));
            if *p == SwmmLinkParameter::Capacity {
                let name = if e.kind == Kind::Conduit { "Full area used" } else { "Setting" };
                x = Row::new(name, "%", x.values.iter().map(|v| v * 100.0).collect());
            } else if e.kind != Kind::Conduit && matches!(p, SwmmLinkParameter::Velocity | SwmmLinkParameter::Volume) {
                continue;
            }
            rows.push(x);
        }
        rows.extend(quality(&r.link_quality, i));
        rows
    } else {
        Vec::new()
    }
}

pub fn rows(model: &Model, results: &Results, e: &Element) -> Vec<Row> {
    match (model, results) {
        (Model::Epanet(m), Results::Epanet(r)) => epanet_rows(m, r, e),
        (Model::Swmm(_), Results::Swmm(r)) => swmm_rows(r, e),
        _ => Vec::new(),
    }
}

/// Four significant digits are enough to read, never less than whole numbers.
pub fn readable(v: f64) -> String {
    if !v.is_finite() {
        return "–".into();
    }
    if (1e-9..1e-4).contains(&v.abs()) {
        return format!("{v:.2e}");
    }
    let digits = if v == 0.0 { 0 } else { v.abs().log10().floor() as i32 };
    fmt_trim(v, (3 - digits).clamp(0, 6) as usize)
}

pub fn show(ui: &mut Ui, s: &mut State, e: &Element) {
    if matches!(e.kind, Kind::Label | Kind::RainGage) {
        return;
    }
    let Some(results) = s.doc.results().cloned() else {
        heading(ui, "Results");
        note(ui, "No results yet. Run the simulation to see them here.");
        return;
    };
    let key = (s.doc.results_serial, s.doc.revision(), e.clone());
    let rows: Arc<Vec<Row>> = memo(ui, "element results", key, || Arc::new(rows(s.doc.model(), &results, e)));
    let period = s.doc.period.min(results.periods().saturating_sub(1));
    heading(ui, &format!("Results at {}", results.time_label(period)));
    if s.doc.results_outdated() {
        message(ui, Severity::Caution, "The network was changed after this simulation. Run it again.");
    }
    if rows.is_empty() {
        note(ui, "This element was not part of the simulation. Run it again.");
        return;
    }
    if let Results::Epanet(r) = &results {
        state(ui, r, e, period);
    }
    table(ui, s, &results, &rows, period);
    if ui.add(Button::new("Open chart").icon(Command::Chart.icon())).clicked() {
        s.send(Command::Chart);
    }
    if let Results::Epanet(r) = &results
        && let Some(x) = r.energy.iter().find(|x| e.kind == Kind::Pump && x.pump == e.id)
    {
        heading(ui, "Energy over the simulation");
        let volume = s.doc.epanet().map_or("", |m| m.hydraulics.flow_units.energy_volume_label());
        fact(ui, "Running time", readable(x.utilization_pct), "%");
        fact(ui, "Average efficiency", readable(x.efficiency_pct), "%");
        fact(ui, "Average power", readable(x.average_kw), "kW");
        fact(ui, "Peak power", readable(x.peak_kw), "kW");
        fact(ui, "Energy per volume", readable(x.kwh_per_volume), &format!("kWh/{volume}"));
        fact(ui, "Cost per day", readable(x.cost_per_day), "");
    }
}

/// Status of a link and where its water flows.
fn state(ui: &mut Ui, r: &EpanetResults, e: &Element, period: usize) {
    let Some(state) = r.link_state(&e.id, period).filter(|_| e.kind.is_link()) else { return };
    let text = match state {
        LinkState::Closed => "Closed",
        LinkState::Open => "Open",
        LinkState::Active => "Active, controlling",
    };
    fact(ui, "Status", text, "");
    if r.link_value(&e.id, LinkParameter::Flow, period).is_some_and(|q| q < 0.0) {
        note(ui, "A negative flow runs from the end node to the start node.");
    }
}

fn table(ui: &mut Ui, s: &mut State, results: &Results, rows: &[Row], period: usize) {
    let neutral = palette(ui.ctx()).element_neutral;
    let width = ui.available_width();
    let gap = ui.spacing().item_spacing.x;
    let number = ((width * 0.68 - 3.0 * gap) / 3.0).min(96.0);
    let name = width - 3.0 * (number + gap);
    let cell = |ui: &mut Ui, w: f32, right: bool, add: &mut dyn FnMut(&mut Ui)| {
        let layout = if right { Layout::top_down(Align::Max) } else { Layout::top_down(Align::Min) };
        ui.allocate_ui_with_layout(egui::vec2(w, 0.0), layout, |ui| {
            ui.set_width(w);
            ui.spacing_mut().item_spacing.y = 0.0;
            add(ui);
        });
    };
    let small = |t: String| Label::new(RichText::new(t).small().color(neutral)).truncate();
    ui.horizontal(|ui| {
        cell(ui, name, false, &mut |ui| _ = ui.add(small(String::new())));
        for t in ["Now", "Least", "Greatest"] {
            cell(ui, number, true, &mut |ui| _ = ui.add(small(t.into())));
        }
    });
    let mut go = None;
    for x in rows {
        ui.horizontal_top(|ui| {
            cell(ui, name, false, &mut |ui| {
                ui.add(Label::new(&x.name).truncate());
                ui.add(small(x.unit.clone()));
            });
            let now = x.values.get(period).copied().unwrap_or(f64::NAN);
            cell(ui, number, true, &mut |ui| _ = ui.add(Label::new(semibold(readable(now))).truncate()));
            for (word, at) in [("least", x.range.map(|r| r.0)), ("greatest", x.range.map(|r| r.1))] {
                cell(ui, number, true, &mut |ui| {
                    ui.add(Label::new(at.map_or_else(|| "–".into(), |(_, v)| readable(v))).truncate());
                    let Some((p, _)) = at.filter(|_| results.periods() > 1) else { return };
                    let time = RichText::new(results.time_label(p)).small();
                    let hint = format!("Show the time of the {word} {}", x.name.to_lowercase());
                    if ui.link(time).on_hover_text(hint).clicked() {
                        go = Some(p);
                    }
                });
            }
        });
    }
    if let Some(p) = go {
        s.doc.period = p;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_short_but_not_misleading() {
        assert_eq!(readable(1234.567), "1235");
        assert_eq!(readable(123_456.7), "123457");
        assert_eq!(readable(12.3456), "12.35");
        assert_eq!(readable(0.001_234_56), "0.001235");
        assert_eq!(readable(0.0), "0");
        assert_eq!(readable(-0.000_012_34), "-1.23e-5");
        assert_eq!(readable(1e-14), "0");
        assert_eq!(readable(f64::NAN), "–");
    }

    #[test]
    fn extremes_skip_missing_values() {
        let r = Row::new("x", "", vec![f64::NAN, 2.0, -1.0, 5.0, 5.0, -1.0]);
        assert_eq!(r.range, Some(((2, -1.0), (3, 5.0))));
        assert_eq!(Row::new("x", "", vec![f64::NAN]).range, None);
    }
}
