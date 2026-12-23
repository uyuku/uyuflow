//! Windows on top of the map.

pub mod altitudes;
pub mod attributes;
pub mod auto_design;
pub mod auto_map;
pub mod backdrop;
pub mod book;
pub mod controls;
pub mod coordinates;
pub mod costs;
pub mod crs_picker;
pub mod curves;
pub mod dates;
pub mod defaults;
pub mod draft;
pub mod export;
pub mod export_ai;
pub mod export_dxf;
pub mod fire_flow;
pub mod flood_mesh;
pub mod group_edit;
pub mod help;
pub mod import;
pub mod items;
pub mod lift_station;
pub mod list;
pub mod new_project;
pub mod options;
pub mod patterns;
pub mod pump_diagram;
pub mod query;
pub mod recovered;
pub mod resilience;
pub mod review;
pub mod samples;
pub mod settings;
pub mod standards;
pub mod storm;
pub mod summary;
pub mod table;
pub mod time_series;
pub mod unsaved;

use std::path::PathBuf;

use egui::Context;

use self::export::Format;
use crate::command::Command;
use crate::files::Filters;
use crate::state::State;

/// An open dialog. It keeps its own input until it is accepted.
pub trait DialogView {
    /// Identifies the dialog; a second one with the same name is not opened.
    fn name(&self) -> &'static str;

    /// Draws the dialog. `false` closes it.
    fn show(&mut self, ctx: &Context, s: &mut State) -> bool;
}

/// Opens the dialog behind a command.
pub fn open(s: &mut State, c: Command) {
    let dialog: Box<dyn DialogView> = match c {
        Command::Settings => Box::new(settings::Settings),
        Command::Shortcuts => Box::new(help::Shortcuts),
        Command::About => Box::new(help::About),
        Command::Standards => Box::new(standards::Standards::new(s)),
        Command::Altitudes => Box::new(altitudes::Altitudes::default()),
        Command::AutoMap => Box::new(auto_map::AutoMap::new(s)),
        Command::LiftStation => Box::new(lift_station::LiftStation::new(s)),
        Command::DesignStorm => Box::new(storm::DesignStorm::new(s)),
        Command::FloodMesh => Box::new(flood_mesh::FloodMesh::new(s)),
        Command::FireFlow => Box::new(fire_flow::FireFlow::new(s)),
        Command::Resilience => Box::new(resilience::Resilience::new(s)),
        Command::Review => Box::new(review::Review::new(s)),
        Command::ImportDxf => return ask_import(s, "Import DXF", &[("DXF drawing", &["dxf"])]),
        Command::ImportKml => return ask_import(s, "Import KML", &[("KML and KMZ", &["kml", "kmz"])]),
        Command::ImportGpkg => return ask_import(s, "Import GeoPackage", &[("GeoPackage", &["gpkg"])]),
        Command::LoadBackdrop => Box::new(backdrop::Backdrop::new(s)),
        Command::AutoDesign => auto_design::open(s),
        Command::ExportDxf => Box::new(export_dxf::ExportDxf::new(s)),
        Command::ExportAi => Box::new(export_ai::ExportAi::new(s)),
        Command::ExportKml => Box::new(export::Export::new(Format::Kml)),
        Command::ExportGeoJson => Box::new(export::Export::new(Format::GeoJson)),
        Command::ExportGpkg => Box::new(export::Export::new(Format::Gpkg)),
        Command::ExportCsv => Box::new(export::Export::new(Format::Csv)),
        Command::ExportWntr => Box::new(export::Export::new(Format::Wntr)),
        Command::ExportReport => return export_report(s),
        Command::UnitRates => Box::new(costs::Costs::new(s)),
        Command::Options => Box::new(options::Options::new(s)),
        Command::Curves => Box::new(curves::Curves::new(s)),
        Command::Patterns => Box::new(patterns::Patterns::new(s)),
        Command::Defaults => Box::new(defaults::Defaults::new(s)),
        Command::Coordinates => Box::new(coordinates::Coordinates::new(s)),
        Command::Controls => Box::new(controls::Controls::new(s)),
        Command::Summary => Box::new(summary::Summary::new(s)),
        Command::TimeSeries => Box::new(time_series::SeriesBook::new(s)),
        Command::Query => Box::new(query::Query::new(s)),
        Command::GroupEdit => Box::new(group_edit::GroupEdit::new()),
        _ => return s.toast(openbridge_egui::Severity::Info, format!("{} is not available", c.label())),
    };
    s.new_dialogs.push(dialog);
}

/// Assumptions and gaps that a finished file has, in small type.
fn remarks(ui: &mut egui::Ui, notes: &[String]) {
    let color = openbridge_egui::palette(ui.ctx()).element_neutral;
    for n in notes {
        ui.add(egui::Label::new(egui::RichText::new(format!("• {n}")).small().color(color)).wrap());
    }
}

fn export_report(s: &mut State) {
    let Some(text) = s.doc.results().map(|r| r.report().to_owned()) else { return };
    s.save_text("Save report", format!("{} report.txt", s.doc.file_stem()), &[("Text", &["txt", "rpt"])], text);
}

fn ask_import(s: &mut State, title: &str, filters: Filters) {
    s.ask_open(title, filters, import_file);
}

/// Opens the import dialog for a file that is not a project.
pub fn import_file(s: &mut State, path: PathBuf) {
    let extension = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    if matches!(extension.as_str(), "png" | "jpg" | "jpeg" | "bmp") {
        let mut d = backdrop::Backdrop::new(s);
        d.choose(s, &path);
        s.open(d);
    } else {
        let d = import::Import::new(s, path);
        s.open(d);
    }
}

#[cfg(test)]
mod analysis_tests;
#[cfg(test)]
mod design_tests;
#[cfg(test)]
mod editor_tests;
#[cfg(test)]
mod exchange_tests;
