//! Export for GIS, spreadsheets and Python.

use std::path::Path;

use egui::Context;
use openbridge_egui::{
    Button, Dialog, DialogAction, Icon, Severity, message, progress, property, section, segmented, switch,
};
use uyuflow_core::epanet::results::EpanetResults;
use uyuflow_core::geo::crs::Crs;
use uyuflow_core::gis::csv::{self, CsvStyle};
use uyuflow_core::gis::dataset::{epanet_link_key, epanet_node_key, swmm_link_key, swmm_node_key};
use uyuflow_core::gis::kml::{self, KmlOptions};
use uyuflow_core::gis::{Dataset, GisError, geojson, gpkg, wntr};
use uyuflow_core::swmm::results::SwmmResults;

use super::DialogView;
use crate::canvas::symbology::Field;
use crate::command::Command;
use crate::document::Model;
use crate::fields;
use crate::files::Filters;
use crate::state::State;
use crate::task::Task;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Format {
    Kml,
    GeoJson,
    Gpkg,
    Csv,
    Wntr,
}

impl Format {
    const fn title(self) -> &'static str {
        match self {
            Self::Kml => "Export KML / KMZ",
            Self::GeoJson => "Export GeoJSON",
            Self::Gpkg => "Export GeoPackage",
            Self::Csv => "Export tables as CSV",
            Self::Wntr => "Export WNTR script",
        }
    }

    const fn about(self) -> &'static str {
        match self {
            Self::Kml => "For Google Earth and other viewers.",
            Self::GeoJson => "Longitude and latitude with all attributes, for web maps and GIS.",
            Self::Gpkg => "One layer per kind of element with all attributes, for QGIS and ArcGIS.",
            Self::Csv => "Separate files for nodes, links and subcatchments beside each other.",
            Self::Wntr => "A Python script and the network it reads, for resilience studies with WNTR.",
        }
    }

    const fn files(self) -> (Filters, &'static str) {
        match self {
            Self::Kml => (&[("KMZ, compressed", &["kmz"]), ("KML", &["kml"])], "kmz"),
            Self::GeoJson => (&[("GeoJSON", &["geojson", "json"])], "geojson"),
            Self::Gpkg => (&[("GeoPackage", &["gpkg"])], "gpkg"),
            Self::Csv => (&[("CSV table", &["csv"])], "csv"),
            Self::Wntr => (&[("Python script", &["py"])], "py"),
        }
    }

    const fn needs_crs(self) -> bool {
        matches!(self, Self::Kml | Self::GeoJson)
    }
}

/// Results for the export; at most one is there.
type Computed = (Option<std::sync::Arc<EpanetResults>>, Option<std::sync::Arc<SwmmResults>>);

pub struct Export {
    format: Format,
    results: bool,
    colours: bool,
    heights: bool,
    labels: bool,
    line_width: f64,
    csv: CsvStyle,
    task: Option<Task<Result<Vec<String>, String>>>,
    /// Name of the written file and what could not be exported.
    done: Option<Result<(String, Vec<String>), String>>,
    file: String,
}

impl Export {
    pub fn new(format: Format) -> Self {
        Self {
            format,
            results: true,
            colours: true,
            heights: false,
            labels: true,
            line_width: 3.5,
            csv: CsvStyle::default(),
            task: None,
            done: None,
            file: String::new(),
        }
    }

    fn kml(&self, s: &State) -> KmlOptions {
        let key = |f: Field| match f {
            Field::Node(p) => epanet_node_key(p),
            Field::Link(p) => epanet_link_key(p),
            Field::SwmmNode(p) => swmm_node_key(p),
            Field::SwmmLink(p) => swmm_link_key(p),
            _ => "",
        };
        let colour = |f: Field| Some(key(f).to_owned()).filter(|k| self.colours && !k.is_empty());
        KmlOptions {
            document_name: s.doc.file_stem(),
            color_nodes_by: colour(s.symbology.nodes.field),
            color_links_by: colour(s.symbology.links.field),
            height_by: self.heights.then(|| if s.doc.is_epanet() { "pressure" } else { "depth" }.to_owned()),
            labels: self.labels,
            line_width: self.line_width,
        }
    }

    fn start(&mut self, s: &State, path: &Path) {
        let (format, model, crs, period, csv, kml) =
            (self.format, s.doc.model().clone(), s.doc.crs(), s.doc.period, self.csv, self.kml(s));
        let computed: Computed = if self.results && !s.doc.results_outdated() {
            (s.doc.epanet_results().cloned(), s.doc.swmm_results().cloned())
        } else {
            (None, None)
        };
        let path = path.to_owned();
        self.file = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        self.done = None;
        self.task = Some(Task::spawn(&s.ctx, "Writing the file", move |_| {
            write(format, &model, &computed, period, crs.as_ref(), csv, &kml, &path).map_err(|e| e.to_string())
        }));
    }
}

#[allow(clippy::too_many_arguments)]
fn write(
    format: Format, model: &Model, computed: &Computed, period: usize, crs: Option<&Crs>, csv: CsvStyle, kml: &KmlOptions,
    path: &Path,
) -> Result<Vec<String>, GisError> {
    if let (Format::Wntr, Model::Epanet(m)) = (format, model) {
        let w = wntr::write(m, path)?;
        let beside = w.inp.file_name().unwrap_or_default().to_string_lossy().into_owned();
        return Ok(std::iter::once(format!("The script reads {beside}: keep both files together.")).chain(w.warnings).collect());
    }
    let d = match model {
        Model::Epanet(m) => Dataset::epanet(m, computed.0.as_deref().map(|r| (r, period)))?,
        Model::Swmm(m) => Dataset::swmm(m, computed.1.as_deref().map(|r| (r, period)))?,
    };
    let required = || crs.ok_or_else(|| GisError::CrsRequired("Set the coordinate system first.".into()));
    let mut notes = d.warnings.clone();
    match format {
        Format::Kml => kml::write(&d, required()?, kml, path)?,
        Format::GeoJson => geojson::write(&d, required()?, path)?,
        Format::Gpkg => gpkg::write(&d, crs, path)?,
        Format::Csv => {
            let files = csv::write_all(&d, crs, csv, path)?;
            let names: Vec<_> = files.iter().filter_map(|f| f.file_name()).map(|f| f.to_string_lossy().into_owned()).collect();
            notes.insert(0, format!("Written: {}", names.join(", ")));
        }
        Format::Wntr => return Err(GisError::Unsupported("WNTR works with water networks only.".into())),
    }
    Ok(notes)
}

impl DialogView for Export {
    fn name(&self) -> &'static str {
        self.format.title()
    }

    fn show(&mut self, ctx: &Context, s: &mut State) -> bool {
        if let Some(path) = s.take_file(self.format.title()) {
            self.start(s, &path);
        }
        if let Some(r) = self.task.as_mut().and_then(Task::poll) {
            self.task = None;
            self.done = Some(r.and_then(|r| r).map(|notes| (self.file.clone(), notes)));
        }
        let crs = s.doc.crs();
        let ready = self.task.is_none() && (crs.is_some() || !self.format.needs_crs());
        let has_results = s.doc.results().is_some();
        let action = Dialog::new(self.name(), Icon::ROUTE_EXPORT, [540.0, 480.0]).accept("Save as…", ready).stays_open().show(ctx, |ui| {
            ui.label(self.format.about());
            if self.format != Format::Wntr {
                section(ui, "Content");
                property(ui, "Coordinate system", |ui| match &crs {
                    Some(c) => _ = ui.label(c.display_name()),
                    None => {
                        if ui.add(Button::new("Set coordinate system…").icon(Icon::COORDINATE)).clicked() {
                            s.send(Command::Coordinates);
                        }
                    }
                });
                if crs.is_none() && self.format.needs_crs() {
                    message(ui, Severity::Caution, "This format stores positions on the earth: set the coordinate system first.");
                } else if crs.is_none() && self.format == Format::Gpkg {
                    message(ui, Severity::Info, "Without a coordinate system a GIS cannot place the layers on a map.");
                }
                property(ui, "Results", |ui| {
                    ui.add_enabled_ui(has_results && !s.doc.results_outdated(), |ui| {
                        let time = s.doc.results().map_or("none yet".into(), |r| format!("At {}", r.time_label(s.doc.period)));
                        switch(ui, &mut self.results, &time);
                    });
                });
                if s.doc.results_outdated() {
                    message(ui, Severity::Caution, "The network has changed since the simulation: results are left out until it runs again.");
                }
            }
            if self.format == Format::Kml {
                section(ui, "Appearance");
                switch(ui, &mut self.colours, "Colours by the values shown on the map");
                switch(ui, &mut self.heights, if s.doc.is_epanet() { "Raise nodes by their pressure" } else { "Raise nodes by their water depth" });
                switch(ui, &mut self.labels, "Names");
                property(ui, "Line width", |ui| fields::number(ui, "width", &mut self.line_width, "px", 0.5..=20.0));
            }
            if self.format == Format::Csv {
                property(ui, "Numbers", |ui| {
                    let styles = [(CsvStyle::International, "1.5 , comma"), (CsvStyle::European, "1,5 ; semicolon")];
                    segmented(ui, &mut self.csv, &styles)
                });
            }
            if let Some(t) = &self.task {
                progress(ui, None, &t.title);
            }
            match &self.done {
                Some(Ok((file, notes))) => {
                    message(ui, Severity::Ok, format!("Saved {file}"));
                    for n in notes {
                        message(ui, Severity::Info, n.as_str());
                    }
                }
                Some(Err(e)) => _ = message(ui, Severity::Alarm, e.as_str()),
                None => {}
            }
        });
        match action {
            DialogAction::Accept => {
                let (filters, extension) = self.format.files();
                let name = format!("{}.{extension}", s.doc.file_stem());
                let title = self.format.title();
                s.ask_save(title, name, filters, move |s, path| s.chosen_file = Some((title, path)));
                true
            }
            DialogAction::Close => false,
            DialogAction::None => true,
        }
    }
}
