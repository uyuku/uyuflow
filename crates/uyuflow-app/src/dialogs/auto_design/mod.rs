//! Automatic design of water networks and sewers: input, comparison with the present network, choice of changes.

mod epanet;
mod swmm;

use std::collections::BTreeSet;

use egui::{Align, Label, Layout, RichText, Ui};
use egui_extras::{Column, TableBuilder};
use openbridge_egui::{Button, Severity, message, metrics_of, palette, property, section, semibold};
use uyuflow_core::analysis::review;
use uyuflow_core::export::ai_package::DesignChange;
use uyuflow_core::util::csv_field;

use super::DialogView;
use super::list::list;
use crate::canvas::draw::short;
use crate::command::Command;
use crate::element::Element;
use crate::state::{Highlight, State};

pub fn open(s: &State) -> Box<dyn DialogView> {
    if s.doc.is_epanet() { Box::new(epanet::WaterDesign::new(s)) } else { Box::new(swmm::SewerDesign::new(s)) }
}

/// One figure of the network before and after.
struct Compared {
    name: String,
    old: String,
    new: String,
}

/// One proposed change.
struct Pick<'a> {
    group: &'a str,
    element: &'a review::Element,
    what: &'a str,
    old: &'a str,
    new: &'a str,
    reason: &'a str,
}

fn number_or_dash(v: Option<f64>) -> String {
    v.map_or_else(|| "–".into(), |v| if v.abs() >= 1e4 { super::costs::grouped(v, 0) } else { short(v) })
}

fn log(element: &str, what: &str, old: &str, new: &str, reason: &str) -> DesignChange {
    DesignChange { element: element.into(), what: what.into(), old: old.into(), new: new.into(), reason: reason.into() }
}

fn csv(lines: &[DesignChange]) -> String {
    let mut out = String::from("Element,Change,Now,Designed,Why\n");
    for l in lines {
        out += &[&l.element, &l.what, &l.old, &l.new, &l.reason].map(|f| csv_field(f)).join(",");
        out.push('\n');
    }
    out
}

/// Shows the design basis in use and leads to it.
fn basis_link(ui: &mut Ui, s: &mut State) {
    let name = s.doc.model().settings().design.standard.display_name();
    property(ui, "Limits and sizes", |ui| {
        ui.horizontal(|ui| {
            ui.add(Label::new(name).truncate());
            if ui.add(Button::flat("Change…")).clicked() {
                s.send(Command::Standards);
            }
        })
    });
}

fn comparison(ui: &mut Ui, rows: &[Compared]) {
    let cols = [("", 0.0, false), ("Now", 170.0, true), ("Designed", 170.0, true)];
    list(ui, "comparison", &cols, rows.len(), 600.0, |i, c| match c {
        0 => rows[i].name.clone(),
        1 => rows[i].old.clone(),
        _ => rows[i].new.clone(),
    });
}

/// What stays open after the design, worst first. Each entry: breaks a limit, title, text, advice, elements.
fn findings<'a>(
    ui: &mut Ui, s: &mut State, all: impl Iterator<Item = (bool, &'a String, &'a String, &'a String, &'a [review::Element])>,
) {
    let mut all: Vec<_> = all.collect();
    if all.is_empty() {
        return;
    }
    all.sort_by_key(|x| !x.0);
    section(ui, "To solve or to check");
    for (violation, title, text, advice, elements) in all {
        let severity = if violation { Severity::Warning } else { Severity::Caution };
        message(ui, severity, format!("{title}: {text}"));
        if !advice.is_empty() {
            ui.add(Label::new(RichText::new(advice).color(palette(ui.ctx()).element_neutral)).wrap());
        }
        let known: Vec<Element> = elements.iter().filter_map(super::review::element).collect();
        ui.horizontal_wrapped(|ui| {
            for e in known.iter().take(5) {
                if ui.link(e.title()).clicked() {
                    s.reveal(e.clone());
                }
            }
            if known.len() > 1 && ui.add(Button::flat("Show all")).clicked() {
                let (links, nodes): (Vec<_>, Vec<_>) = known.iter().partition(|e| e.kind.is_link());
                let ids = |v: Vec<&Element>| v.into_iter().map(|e| e.id.clone()).collect();
                show_elements(s, title.clone(), severity, ids(nodes), ids(links));
            }
        });
    }
}

fn show_elements(s: &mut State, title: String, severity: Severity, nodes: Vec<String>, links: Vec<String>) {
    let kind = s.doc.model().kinds();
    let all: Vec<Element> = kind
        .iter()
        .flat_map(|k| if k.is_link() { &links } else { &nodes }.iter().map(move |id| Element::new(*k, id.clone())))
        .collect();
    s.zoom_to_all(&all);
    s.highlight = Some(Highlight { title, severity, nodes: nodes.into_iter().collect(), links: links.into_iter().collect() });
}

/// Table of changes with a mark for each. Returns the row whose mark was changed, and to what.
fn pick_rows(ui: &mut Ui, s: &mut State, rows: &[Pick<'_>], chosen: &BTreeSet<usize>) -> Option<(usize, bool)> {
    ui.label(format!(
        "{} of {} changes chosen. Changes that need each other are chosen together. Click a line to see it on the map.",
        chosen.len(),
        rows.len()
    ));
    let mut changed = None;
    let row = metrics_of(ui.ctx()).row;
    let height = (ui.clip_rect().bottom() - ui.cursor().top() - 60.0).max(160.0);
    ui.push_id("changes", |ui| {
        TableBuilder::new(ui)
            .striped(true)
            .sense(egui::Sense::click())
            .auto_shrink([false, true])
            .max_scroll_height(height)
            .min_scrolled_height(height.min(200.0))
            .cell_layout(Layout::left_to_right(Align::Center))
            .column(Column::exact(28.0))
            .column(Column::exact(130.0).clip(true))
            .column(Column::exact(110.0).clip(true))
            .column(Column::exact(90.0).clip(true))
            .column(Column::exact(110.0).clip(true))
            .column(Column::remainder().at_least(140.0).clip(true))
            .header(row, |mut h| {
                for t in ["", "Element", "Change", "Now", "Designed", "Why"] {
                    h.col(|ui| _ = ui.label(semibold(t)));
                }
            })
            .body(|body| {
                body.rows(row, rows.len(), |mut r| {
                    let i = r.index();
                    let x = &rows[i];
                    r.col(|ui| {
                        let mut on = chosen.contains(&i);
                        if ui.checkbox(&mut on, "").on_hover_text(x.group).changed() {
                            changed = Some((i, on));
                        }
                    });
                    for t in [&x.element.label(), x.what, x.old, x.new, x.reason] {
                        r.col(|ui| _ = ui.add(Label::new(t).selectable(false).truncate()));
                    }
                    if r.response().on_hover_text(x.reason).clicked()
                        && let Some(e) = super::review::element(x.element).filter(|e| s.doc.position(e).is_some() || e.kind.is_link())
                    {
                        s.reveal(e);
                    }
                });
            });
    });
    changed
}
