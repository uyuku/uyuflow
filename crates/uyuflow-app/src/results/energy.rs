//! Energy use of the pumps over the run.

use egui::{Align, Layout, RichText, ScrollArea, Sense, Ui};
use egui_extras::{Column, TableBuilder};
use openbridge_egui::{metrics_of, palette, semibold};
use uyuflow_core::epanet::results::PumpEnergySummary;

use super::plot::fixed;
use super::{Rows, export, export_menu, hint};
use crate::document::Document;
use crate::element::{Element, Kind};
use crate::state::State;

/// Energy of a pump on an average day.
fn kwh_per_day(e: &PumpEnergySummary) -> f64 {
    e.average_kw * 24.0 * e.utilization_pct / 100.0
}

fn has_price(doc: &Document) -> bool {
    let run = doc.simulated().unwrap_or(doc.model());
    if let crate::document::Model::Epanet(m) = run {
        m.energy.global_price > 0.0 || m.pumps.iter().any(|p| p.energy_price.is_some_and(|v| v > 0.0))
    } else {
        false
    }
}

/// Headings with units, and what they mean.
fn columns(doc: &Document) -> [(&'static str, String, &'static str); 7] {
    let volume = doc.epanet().map_or(String::new(), |m| format!("kWh/{}", m.hydraulics.flow_units.energy_volume_label()));
    [
        ("Running", "%".into(), "Share of the simulated time in which the pump runs"),
        ("Efficiency", "%".into(), "Mean while running, from the efficiency curve or the efficiency of the project"),
        ("Specific energy", volume, "Energy for the water that the pump moves"),
        ("Mean power", "kW".into(), "While running"),
        ("Peak power", "kW".into(), "Largest power of the run"),
        ("Energy", "kWh/day".into(), "Mean power times the running time of a day"),
        ("Cost", "per day".into(), "In the currency of the energy price"),
    ]
}

fn cells(e: &PumpEnergySummary, price: bool) -> [f64; 7] {
    let cost = if price { e.cost_per_day } else { f64::NAN };
    // A pump that never ran has no efficiency and no specific energy.
    let ran = |v: f64| if e.utilization_pct > 0.0 { v } else { f64::NAN };
    [e.utilization_pct, ran(e.efficiency_pct), ran(e.kwh_per_volume), ran(e.average_kw), ran(e.peak_kw), kwh_per_day(e), cost]
}

const DECIMALS: [usize; 7] = [1, 1, 3, 2, 2, 1, 2];

/// One row per pump and the sums, headings first.
fn rows(doc: &Document) -> Rows {
    let Some(r) = doc.epanet_results() else { return Vec::new() };
    let price = has_price(doc);
    let heads = columns(doc).map(|c| format!("{}, {}", c.0, c.1));
    let mut out = vec![std::iter::once("Pump".to_owned()).chain(heads).collect::<Vec<_>>()];
    for e in &r.energy {
        let values = cells(e, price);
        out.push(std::iter::once(e.pump.clone()).chain(values.iter().zip(DECIMALS).map(|(v, d)| fixed(*v, d))).collect());
    }
    let mut total = vec![String::new(); 8];
    total[0] = "All pumps".into();
    total[6] = fixed(r.energy.iter().map(kwh_per_day).sum(), DECIMALS[5]);
    total[7] = fixed(if price { r.energy.iter().map(|e| e.cost_per_day).sum() } else { f64::NAN }, DECIMALS[6]);
    out.push(total);
    out
}

pub fn show(ui: &mut Ui, s: &mut State, choose: &mut dyn FnMut(&mut Ui, &State)) {
    let table = rows(&s.doc);
    let pumps = table.len().saturating_sub(2);
    ui.horizontal(|ui| {
        choose(ui, s);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if let Some(what) = export_menu(ui, pumps > 0, false) {
                export(s, what, "Energy", String::new, || table.iter().map(|r| r.iter().map(|c| c.replace('–', "")).collect()).collect());
            }
        });
    });
    if pumps == 0 {
        return hint(ui, "The network has no pumps.");
    }
    let (p, m) = (palette(ui.ctx()), metrics_of(ui.ctx()));
    let columns = columns(&s.doc);
    let charge = s.doc.epanet_results().map_or(0.0, |r| r.demand_charge);
    let mut notes = Vec::new();
    if !has_price(&s.doc) {
        notes.push("The project has no energy price, so there are no costs.".to_owned());
    }
    if charge > 0.0 {
        notes.push(format!("Demand charge for the largest power of all pumps together: {}", fixed(charge, 2)));
    }
    let small = egui::TextStyle::Small.resolve(ui.style()).size;
    let below = notes.len() as f32 * (small + 8.0);
    let height = (ui.available_height() - below - 6.0).max(m.row * 3.0);
    let mut found = None;
    ScrollArea::horizontal().auto_shrink([false, false]).max_height(height).show(ui, |ui| {
        let margins = (columns.len() + 1) as f32 * ui.visuals().table.cell_margin.sum().x;
        let room = ui.available_width() - 90.0 - margins - ui.spacing().scroll.allocated_width();
        let width = (room / columns.len() as f32).clamp(82.0, 130.0);
        let mut t = TableBuilder::new(ui).id_salt("energy").striped(true).sense(Sense::click()).auto_shrink([false, true]);
        t = t.max_scroll_height(height - small * 2.0 - 12.0).cell_layout(Layout::right_to_left(Align::Center));
        t = t.column(Column::exact(90.0));
        t.columns(Column::exact(width), columns.len()).header(small * 2.0 + 12.0, |mut h| {
            h.col(|ui| {
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add_space(6.0);
                    ui.label(RichText::new("Pump").small());
                });
            });
            for (name, unit, tip) in &columns {
                h.col(|ui| {
                    ui.with_layout(Layout::top_down(Align::Max), |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.label(RichText::new(*name).small()).on_hover_text(*tip);
                        ui.label(RichText::new(unit).small().color(p.element_neutral)).on_hover_text(*tip);
                    });
                });
            }
        }).body(|b| b.rows(m.row, pumps + 1, |mut row| {
            let i = row.index();
            let (cells, total) = (&table[i + 1], i == pumps);
            let text = |t: &String| if total { semibold(t) } else { RichText::new(t) };
            row.col(|ui| {
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add_space(6.0);
                    ui.add(egui::Label::new(text(&cells[0])).truncate().selectable(false));
                });
            });
            for c in &cells[1..] {
                row.col(|ui| _ = ui.add(egui::Label::new(text(c)).selectable(false)));
            }
            if !total && row.response().on_hover_text("Show the pump on the map").clicked() {
                found = Some(Element::new(Kind::Pump, cells[0].as_str()));
            }
        }));
    });
    for n in notes {
        ui.label(RichText::new(n).small().color(p.element_neutral));
    }
    if let Some(e) = found {
        s.reveal(e);
    }
}

#[cfg(test)]
mod tests {
    use uyuflow_core::epanet::engine::EpanetEngine;
    use uyuflow_core::epanet::model::EpanetModel;

    use super::*;
    use crate::document::{Model, Results};
    use crate::results::view_tests::simulated;

    #[test]
    fn the_table_repeats_the_account_of_the_engine() {
        let mut doc = simulated("Net1");
        let mut m = EpanetModel::clone(doc.epanet().unwrap());
        m.report.energy = true;
        let results = Results::Epanet(EpanetEngine::run(&m).unwrap().into());
        doc.set_results(results, Model::Epanet(m.into()));
        let rows = rows(&doc);
        assert_eq!((rows.len(), rows[1][0].as_str(), rows[2][0].as_str()), (3, "9", "All pumps"));
        // "Pump  Usage factor  Efficiency  Kwh/Mgal  Average kW  Peak kW  Cost/day" of the report.
        let report = &doc.epanet_results().unwrap().report;
        let usage = &report[report.find("Energy Usage").unwrap()..];
        let line = usage.lines().find(|l| l.split_whitespace().next() == Some("9")).unwrap();
        let f: Vec<f64> = line.split_whitespace().skip(1).map(|v| v.parse().unwrap()).collect();
        for (i, v) in f[..5].iter().enumerate() {
            let shown: f64 = rows[1][i + 1].parse().unwrap();
            assert!((shown - v).abs() <= 0.051, "{i}: {shown} {v}");
        }
        let energy: f64 = rows[1][6].parse().unwrap();
        assert!((energy - f[3] * 24.0 * f[0] / 100.0).abs() < 1.0);
        // Net1 has no price: no invented cost of zero.
        assert_eq!((rows[1][7].as_str(), rows[2][7].as_str()), ("–", "–"));
    }
}
