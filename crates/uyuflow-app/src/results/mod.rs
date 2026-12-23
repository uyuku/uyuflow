//! Charts, tables, profiles and the report of a simulation.

mod balance;
pub mod chart;
mod data;
mod distribution;
mod energy;
mod measured;
mod path;
pub mod plot;
pub mod profile;
mod pump;
mod pump_view;
pub mod report;
mod section;
mod series;
mod sheet;
pub mod table;
#[cfg(test)]
mod view_tests;

use egui::{Popup, Ui};
use openbridge_egui::{Button, Icon, palette};
use uyuflow_core::util::{csv_field, fmt_num};

use crate::command::Command;
use crate::state::State;

/// Ways to take a view out of the program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Export {
    Picture,
    Print,
    Csv,
    Copy,
}

/// The same export menu for every view; views without a drawing leave out the pictures.
fn export_menu(ui: &mut Ui, enabled: bool, drawing: bool) -> Option<Export> {
    let button = if ui.available_width() < 150.0 {
        Button::icon_only(Icon::ROUTE_EXPORT, "Export")
    } else {
        Button::flat("Export").icon(Icon::ROUTE_EXPORT).trailing(Icon::CHEVRON_DOWN)
    };
    let r = ui.add_enabled(enabled, button);
    let r = r.on_disabled_hover_text("There is nothing to export yet");
    let mut chosen = None;
    Popup::menu(&r).show(|ui| {
        let items = [
            (Export::Picture, "Picture (PNG or SVG)…"), (Export::Print, "Print or save as PDF…"),
            (Export::Csv, "Values as CSV…"), (Export::Copy, "Copy values"),
        ];
        for (e, name) in items.into_iter().skip(if drawing { 0 } else { 2 }) {
            if ui.button(name).clicked() {
                chosen = Some(e);
            }
        }
    });
    chosen
}

/// Carries out an export: `picture` draws the view as SVG, `rows` yields its values.
fn export(s: &mut State, what: Export, name: &str, picture: impl FnOnce() -> String, rows: impl FnOnce() -> Rows) {
    let file = format!("{} {}", s.doc.file_stem(), name.to_lowercase());
    match what {
        Export::Picture => s.save_picture(&format!("Save {}", name.to_lowercase()), file, picture()),
        Export::Print => {
            if let Err(e) = crate::vector::print(&picture(), &file) {
                s.toast(openbridge_egui::Severity::Alarm, format!("The print page could not be opened: {e}"));
            }
        }
        Export::Csv => save_rows(s, &format!("Save {}", name.to_lowercase()), file, &rows()),
        Export::Copy => {
            let rows = rows();
            s.ctx.copy_text(text(&rows, "\t"));
            s.toast(openbridge_egui::Severity::Ok, format!("Copied {} rows", rows.len().saturating_sub(1)));
        }
    }
}

const CSV: &[(&str, &[&str])] = &[("Comma separated values", &["csv"])];

fn save_rows(s: &mut State, title: &str, name: String, rows: &Rows) {
    // The mark at the start tells spreadsheet programs that the text is UTF-8.
    let bytes = format!("\u{feff}{}", text(rows, ","));
    s.ask_save(title, format!("{name}.csv"), CSV, move |s, path| {
        let done = uyuflow_core::util::write_atomic(&path, bytes.as_bytes()).map_err(|e| e.to_string());
        s.report_saved(&path, done);
    });
}

/// Values as text, headings first.
type Rows = Vec<Vec<String>>;

fn text(rows: &Rows, separator: &str) -> String {
    let field = |f: &String| if separator == "," { csv_field(f) } else { f.replace(['\t', '\n', '\r'], " ") };
    rows.iter().map(|r| r.iter().map(field).collect::<Vec<_>>().join(separator) + "\r\n").collect()
}

/// Number for files: the seven digits that engine results carry, empty when there is no value.
fn exact(v: f64) -> String {
    if v.is_finite() { format!("{v:.6e}").parse().map_or_else(|_| String::new(), fmt_num) } else { String::new() }
}

/// Shows what to do while there are no results. Returns whether there are none.
fn needs_results(ui: &mut Ui, s: &mut State) -> bool {
    if s.doc.results().is_some() {
        return false;
    }
    let (text, run) = match (s.running().is_some(), s.doc.model().is_empty()) {
        (true, _) => ("The simulation is running.", false),
        (_, true) => ("Draw or open a network first.", false),
        _ => ("There are no results yet.", true),
    };
    hint(ui, text);
    if run {
        ui.vertical_centered(|ui| {
            if ui.add(Button::raised("Run simulation").icon(Icon::MEDIA_PLAY)).clicked() {
                s.send(Command::Run);
            }
        });
    }
    true
}

/// Names with their values, which line up on the right.
fn facts(ui: &mut Ui, lines: &[(String, String)]) {
    let (font, color) = (egui::TextStyle::Body.resolve(ui.style()), palette(ui.ctx()).element_active);
    let bold = egui::FontId::new(font.size, openbridge_egui::theme::semibold_family());
    let layout = |text: &str, font: &egui::FontId| ui.painter().layout_no_wrap(text.to_owned(), font.clone(), color);
    let cells: Vec<_> = lines.iter().map(|(name, value)| (layout(name, &font), layout(value, &bold))).collect();
    let widest = |f: fn(&(std::sync::Arc<egui::Galley>, std::sync::Arc<egui::Galley>)) -> f32| cells.iter().map(f).fold(0.0, f32::max);
    let width = (widest(|c| c.0.size().x) + widest(|c| c.1.size().x) + 18.0).min(ui.available_width());
    for ((name, value), text) in cells.into_iter().zip(lines) {
        let (rect, r) = ui.allocate_exact_size(egui::vec2(width, name.size().y), egui::Sense::hover());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, format!("{}: {}", text.0, text.1)));
        ui.painter().galley(rect.min, name, color);
        ui.painter().galley(egui::pos2(rect.right() - value.size().x, rect.top()), value, color);
    }
}

/// Note in place of a view that has nothing to show.
fn hint(ui: &mut Ui, text: &str) {
    ui.add_space((ui.available_height() * 0.3).min(60.0));
    ui.vertical_centered(|ui| ui.label(egui::RichText::new(text).color(palette(ui.ctx()).element_neutral)));
    ui.add_space(6.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exported_text_is_safe_and_exact() {
        assert_eq!([0.1f32 as f64, 1.0 / 3.0, -12_345.678, f64::NAN].map(exact), ["0.1", "0.3333333", "-12345.68", ""]);
        let rows = vec![vec!["ID".into(), "Flow (L/s)".into()], vec!["=A,1".into(), "-2.5".into()]];
        assert_eq!(text(&rows, ","), "ID,Flow (L/s)\r\n\"'=A,1\",-2.5\r\n");
        assert_eq!(text(&rows, "\t"), "ID\tFlow (L/s)\r\n=A,1\t-2.5\r\n");
    }
}
