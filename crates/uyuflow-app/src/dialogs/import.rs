//! Import of DXF, KML/KMZ and GeoPackage files: read, choose, build, check, take over.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui::{Align, Context, Label, Layout, RichText, Ui};
use egui_extras::{Column, TableBuilder};
use openbridge_egui::{
    Button, Dialog, DialogAction, Icon, Severity, choice, message, metrics_of, palette, progress, property, section,
    segmented, semibold, switch,
};
use uyuflow_core::cancel::Job;
use uyuflow_core::epanet::model::{EpanetModel, HeadlossFormula};
use uyuflow_core::geo::crs::Crs;
use uyuflow_core::geometry::Point2;
use uyuflow_core::gis::dxf_import::{self, DxfOptions, DxfScan, TextUse};
use uyuflow_core::gis::fields::Shape;
use uyuflow_core::gis::gpkg_import::{self, GpkgScan};
use uyuflow_core::gis::kml_import::{self, KmlDocument};
use uyuflow_core::gis::{BuildOptions, Field, GisError, ImportReport, Placement, Role, ZMeaning};
use uyuflow_core::swmm::model::{SwmmFlowUnit, SwmmModel};
use uyuflow_core::units::FlowUnit;

use super::DialogView;
use super::crs_picker::CrsPicker;
use crate::document::Model;
use crate::fields;
use crate::files::Next;
use crate::state::State;
use crate::task::Task;

/// What the file contains, before anything is built from it.
enum Source {
    Dxf(DxfScan),
    Kml(KmlDocument),
    Gpkg(GpkgScan),
}

fn read(path: &Path, job: &Job) -> Result<Source, GisError> {
    let extension = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    Ok(match extension.as_str() {
        "dxf" => Source::Dxf(dxf_import::scan(path, job)?),
        "gpkg" => Source::Gpkg(gpkg_import::scan(path)?),
        _ => Source::Kml(kml_import::read(path)?),
    })
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Target {
    Epanet,
    Swmm,
    /// Add to the open project.
    Current,
}

type Built = (Source, Result<(Model, ImportReport), String>);

pub struct Import {
    path: PathBuf,
    reading: Option<Task<Result<Source, String>>>,
    /// `None` while reading or building.
    source: Option<Source>,
    target: Target,
    flow: FlowUnit,
    headloss: HeadlossFormula,
    swmm_flow: SwmmFlowUnit,
    crs: CrsPicker,
    /// For layers that do not say which system they use.
    layer_crs: CrsPicker,
    /// Metres per drawing unit; `None` until known or chosen.
    drawing_unit: Option<f64>,
    options: DxfOptions,
    building: Option<Task<Built>>,
    result: Option<(Model, ImportReport)>,
    /// Revision of the open project the additions were made to.
    base: u64,
    problem: Option<String>,
}

const UNITS: [(f64, &str); 7] = [
    (1.0, "Metres"),
    (0.01, "Centimetres"),
    (0.001, "Millimetres"),
    (1000.0, "Kilometres"),
    (0.3048, "Feet"),
    (1200.0 / 3937.0, "US survey feet"),
    (0.0254, "Inches"),
];

impl Import {
    pub fn new(s: &State, path: PathBuf) -> Self {
        let file = path.clone();
        let reading = Task::spawn(&s.ctx, "Reading the file", move |job| read(&file, job).map_err(|e| e.to_string()));
        let (flow, headloss) = s.doc.epanet().map_or((FlowUnit::Lps, HeadlossFormula::HazenWilliams), |m| {
            (m.hydraulics.flow_units, m.hydraulics.headloss)
        });
        let open = s.doc.model();
        let target = match open {
            m if !m.is_empty() => Target::Current,
            Model::Swmm(_) => Target::Swmm,
            Model::Epanet(_) => Target::Epanet,
        };
        Self {
            path,
            reading: Some(reading),
            source: None,
            target,
            flow,
            headloss,
            swmm_flow: s.doc.swmm().map_or(SwmmFlowUnit::Lps, |m| m.options.flow_units),
            crs: CrsPicker::new(s.doc.crs().as_ref()),
            layer_crs: CrsPicker::new(None),
            drawing_unit: None,
            options: DxfOptions::new(1.0),
            building: None,
            result: None,
            base: 0,
            problem: None,
        }
    }

    fn is_swmm(&self, s: &State) -> bool {
        match self.target {
            Target::Epanet => false,
            Target::Swmm => true,
            Target::Current => !s.doc.is_epanet(),
        }
    }

    /// The file is read: proposes what it says about itself.
    fn arrived(&mut self, s: &State, source: Source) {
        let units = match &source {
            Source::Dxf(d) => {
                self.drawing_unit = d.meters_per_unit;
                None
            }
            Source::Kml(d) => {
                if self.crs.placement().is_none() {
                    self.crs = CrsPicker::new(Some(&d.suggested_crs));
                }
                d.units
            }
            Source::Gpkg(d) => {
                if self.crs.placement().is_none() {
                    self.crs = CrsPicker::new(d.layers.iter().filter(|l| l.include).find_map(|l| l.crs.as_ref()));
                }
                let areas = d.layers.iter().any(|l| l.role == Some(Role::Subcatchment));
                if areas && s.doc.model().is_empty() {
                    self.target = Target::Swmm;
                }
                d.units
            }
        };
        if let Some(u) = units {
            self.flow = u.flow;
            self.headloss = u.headloss.unwrap_or(self.headloss);
        }
        self.source = Some(source);
    }

    /// Where the additions go. `None` while the question is open.
    fn placement(&self, s: &State) -> Option<Placement> {
        match (self.target, s.doc.crs()) {
            (Target::Current, Some(c)) => Some(Placement::Crs(c)),
            // An existing drawing without a system stays in its own coordinates.
            (Target::Current, None) => Some(Placement::Local),
            _ => self.crs.placement(),
        }
    }

    /// What is missing before the import can start.
    fn missing(&self, s: &State) -> Option<&'static str> {
        let Some(source) = &self.source else { return Some("") };
        match source {
            Source::Dxf(d) if self.drawing_unit.is_none() => return Some("Choose the drawing unit."),
            Source::Dxf(d) if d.layers.iter().all(|l| l.role.is_none()) => {
                return Some("Say for at least one layer what its lines or points are.");
            }
            Source::Kml(d) if d.folders.iter().all(|f| !f.include) => return Some("Include at least one folder."),
            Source::Gpkg(d) if d.layers.iter().all(|l| !l.include) => return Some("Include at least one layer."),
            Source::Gpkg(d) if self.undefined(d) && self.layer_crs.crs().is_none() && self.placement(s) != Some(Placement::Local) => {
                return Some("Choose the coordinate system of the layers that do not state one.");
            }
            _ => {}
        }
        match self.placement(s) {
            None => Some("Choose the coordinate system."),
            Some(Placement::Local) if matches!(source, Source::Kml(_)) => {
                Some("KML coordinates are longitudes and latitudes: give the project a coordinate system first.")
            }
            Some(_) => None,
        }
    }

    fn undefined(&self, d: &GpkgScan) -> bool {
        d.layers.iter().any(|l| l.include && l.crs.is_none() && !l.crs_unsupported)
    }

    fn start(&mut self, s: &State) {
        let (Some(place), Some(mut source)) = (self.placement(s), self.source.take()) else { return };
        if let (Source::Gpkg(d), Some(c)) = (&mut source, self.layer_crs.crs()) {
            for l in d.layers.iter_mut().filter(|l| l.crs.is_none() && !l.crs_unsupported) {
                l.crs = Some(c.clone());
            }
        }
        let base = match self.target {
            Target::Epanet => Model::Epanet(Arc::new(EpanetModel::new_project(self.flow, self.headloss))),
            Target::Swmm => Model::Swmm(Arc::new(SwmmModel::new_project(self.swmm_flow))),
            Target::Current => with_crs(s.doc.model().clone(), place.crs()),
        };
        let mut options = self.options.clone();
        options.meters_per_unit = self.drawing_unit.unwrap_or(1.0);
        self.base = s.doc.revision();
        self.problem = None;
        self.building = Some(Task::spawn(&s.ctx, "Building the network", move |job| {
            let built = build(&source, base, &place, &options, job).map_err(|e| e.to_string());
            (source, built)
        }));
    }

    fn choices(&mut self, ui: &mut Ui, s: &State) {
        let swmm = self.is_swmm(s);
        section(ui, "Import into");
        let mut targets = vec![(Target::Epanet, "New water network"), (Target::Swmm, "New drainage network")];
        if !s.doc.model().is_empty() {
            targets.insert(0, (Target::Current, "Open project"));
        }
        segmented(ui, &mut self.target, &targets);
        match self.target {
            Target::Epanet => {
                property(ui, "Flow units", |ui| {
                    choice(ui, "flow", &mut self.flow, FlowUnit::ALL.iter().copied(), |u| u.to_string())
                });
                property(ui, "Head loss formula", |ui| {
                    choice(ui, "loss", &mut self.headloss, HeadlossFormula::ALL.iter().copied(), |h| h.display_name().into())
                });
            }
            Target::Swmm => {
                property(ui, "Flow units", |ui| {
                    choice(ui, "swmm-flow", &mut self.swmm_flow, SwmmFlowUnit::ALL.iter().copied(), |u| u.to_string())
                });
            }
            Target::Current => {}
        }
        let Some(source) = &mut self.source else { return };
        section(ui, "Position");
        let mut sample = None;
        match source {
            Source::Dxf(d) => {
                let unit = &mut self.drawing_unit;
                property(ui, "Drawing unit", |ui| {
                    let known = UNITS.iter().map(|u| Some(u.0)).chain(unit.filter(|v| UNITS.iter().all(|u| u.0 != *v)).map(Some));
                    choice(ui, "drawing-unit", unit, known.collect::<Vec<_>>(), |u| match u {
                        None => "Choose…".into(),
                        Some(v) => UNITS.iter().find(|x| x.0 == *v).map_or_else(|| format!("{v} m"), |x| x.1.into()),
                    })
                });
                let f = unit.unwrap_or(1.0);
                let (w, h) = ((d.bounds.max_x - d.bounds.min_x) * f, (d.bounds.max_y - d.bounds.min_y) * f);
                if unit.is_some() {
                    let size = format!("The drawing is {} × {} m large", length(w), length(h));
                    ui.label(RichText::new(size).small().color(palette(ui.ctx()).element_neutral));
                }
                sample = Some(Point2::new((d.bounds.min_x + d.bounds.max_x) / 2.0 * f, (d.bounds.min_y + d.bounds.max_y) / 2.0 * f));
            }
            Source::Gpkg(d) => {
                if d.layers.iter().any(|l| l.include && l.crs.is_none() && !l.crs_unsupported) {
                    ui.label("Layers without a stated coordinate system use:");
                    self.layer_crs.show(ui, "layer-crs", false, None);
                    ui.add_space(4.0);
                }
            }
            Source::Kml(_) => {}
        }
        match (self.target, s.doc.crs()) {
            (Target::Current, Some(c)) => {
                property(ui, "Coordinate system", |ui| ui.label(c.display_name()));
            }
            (Target::Current, None) => {
                message(ui, Severity::Info, "The open project has no coordinate system: coordinates are taken over as they are.");
            }
            _ => self.crs.show(ui, "crs", !matches!(source, Source::Kml(_)), sample),
        }
        layers(ui, source, swmm);
        self.build_options(ui, swmm);
    }

    fn build_options(&mut self, ui: &mut Ui, swmm: bool) {
        let dxf = matches!(self.source, Some(Source::Dxf(_)));
        egui::CollapsingHeader::new("Joining and missing values").id_salt("import-options").default_open(false).show(ui, |ui| {
            if dxf {
                let o = &mut self.options;
                switch(ui, &mut o.explode_blocks, "Read lines inside blocks");
                switch(ui, &mut o.z_from_drawing, "Take elevations from the drawing's heights");
                property(ui, "Text belongs to elements within", |ui| {
                    fields::number(ui, "text-distance", &mut o.text_distance_m, "m", 0.0..=1000.0)
                });
                property(ui, "Curves may deviate by", |ui| {
                    fields::number(ui, "chord", &mut o.chord_tolerance_m, "m", 0.001..=100.0)
                });
            }
            let o: &mut BuildOptions = &mut self.options.build;
            property(ui, "Join ends within", |ui| fields::number(ui, "snap", &mut o.snap_tolerance_m, "m", 0.0..=1000.0));
            switch(ui, &mut o.split_at_nodes, "Split lines where others end on them");
            switch(ui, &mut o.remove_duplicates, "Leave out lines drawn twice");
            property(ui, "Diameter where none is stated", |ui| {
                fields::optional(ui, "diameter", &mut o.diameter, "project default", "", 0.0..=1e5)
            });
            property(ui, "Roughness where none is stated", |ui| {
                fields::optional(ui, "roughness", &mut o.roughness, "project default", "", 0.0..=1e4)
            });
            if swmm {
                property(ui, "Heights are", |ui| {
                    segmented(ui, &mut o.z_meaning, &[(ZMeaning::Ground, "Ground"), (ZMeaning::Invert, "Invert")])
                });
                switch(ui, &mut o.auto_outlet, "Drain subcatchments to the nearest node");
                switch(ui, &mut o.auto_outfall, "Make the lowest end the outfall if there is none");
            }
        });
    }
}

/// The open network with its system stated, also when only the coordinates had told it.
fn with_crs(mut m: Model, crs: Option<&Crs>) -> Model {
    if m.settings().crs.as_ref() != crs {
        match &mut m {
            Model::Epanet(m) => Arc::make_mut(m).settings.crs = crs.cloned(),
            Model::Swmm(m) => Arc::make_mut(m).settings.crs = crs.cloned(),
        }
    }
    m
}

fn length(m: f64) -> String {
    if m >= 100.0 { super::costs::grouped(m.round(), 0) } else { format!("{m:.2}") }
}

fn build(
    source: &Source, base: Model, place: &Placement, o: &DxfOptions, job: &Job,
) -> Result<(Model, ImportReport), GisError> {
    Ok(match base {
        Model::Epanet(m) => {
            let m = (*m).clone();
            let i = match source {
                Source::Dxf(d) => dxf_import::import_epanet(d, m, place, o, job)?,
                Source::Gpkg(d) => gpkg_import::import_epanet(d, m, place, &o.build, job)?,
                Source::Kml(d) => d.import_epanet(m, wanted(place)?, &o.build, job)?,
            };
            (Model::Epanet(Arc::new(i.model)), i.report)
        }
        Model::Swmm(m) => {
            let m = (*m).clone();
            let i = match source {
                Source::Dxf(d) => dxf_import::import_swmm(d, m, place, o, job)?,
                Source::Gpkg(d) => gpkg_import::import_swmm(d, m, place, &o.build, job)?,
                Source::Kml(d) => d.import_swmm(m, wanted(place)?, &o.build, job)?,
            };
            (Model::Swmm(Arc::new(i.model)), i.report)
        }
    })
}

fn wanted(place: &Placement) -> Result<&Crs, GisError> {
    place.crs().ok_or_else(|| GisError::CrsRequired("Choose the coordinate system.".into()))
}

/// Element kinds a shape can become in the model.
fn roles(shapes: &[Shape], swmm: bool) -> Vec<Role> {
    let fits = |r: &Role| match r {
        Role::Junction | Role::Tank | Role::Pipe | Role::Pump => true,
        Role::Reservoir | Role::Valve => !swmm,
        _ => swmm,
    };
    Role::ALL.iter().copied().filter(|r| fits(r) && shapes.contains(&r.shape())).collect()
}

fn role_name(r: Role, swmm: bool) -> String {
    match r {
        Role::Junction if swmm => "Manhole".into(),
        Role::Tank if swmm => "Storage".into(),
        Role::Pipe if swmm => "Conduit".into(),
        r => r.to_string(),
    }
}

/// One line per layer or folder, with what it holds and what becomes of it.
fn layers(ui: &mut Ui, source: &mut Source, swmm: bool) {
    let (title, count) = match source {
        Source::Dxf(d) => ("Layers", d.layers.len()),
        Source::Kml(d) => ("Folders", d.folders.len()),
        Source::Gpkg(d) => ("Layers", d.layers.len()),
    };
    section(ui, title);
    let row = metrics_of(ui.ctx()).control + 4.0;
    let dxf = matches!(source, Source::Dxf(_));
    let mut t = TableBuilder::new(ui)
        .id_salt("layers")
        .striped(true)
        .auto_shrink([false, true])
        .max_scroll_height(230.0)
        .min_scrolled_height(120.0)
        .cell_layout(Layout::left_to_right(Align::Center));
    if !dxf {
        t = t.column(Column::exact(54.0));
    }
    t = t.column(Column::remainder().at_least(120.0).clip(true)).column(Column::exact(170.0).clip(true)).column(Column::exact(160.0));
    if dxf {
        t = t.column(Column::exact(160.0));
    }
    t.header(row, |mut h| {
        let titles: &[&str] = if dxf { &["Name", "Content", "Becomes", "Texts are"] } else { &["Use", "Name", "Content", "Becomes"] };
        for t in titles {
            h.col(|ui| _ = ui.label(semibold(*t)));
        }
    })
    .body(|body| {
        body.rows(row, count, |mut r| {
            let i = r.index();
            let name = |r: &mut egui_extras::TableRow<'_, '_>, name: &str, content: String| {
                r.col(|ui| _ = ui.add(Label::new(name).truncate()));
                r.col(|ui| _ = ui.add(Label::new(content).truncate()));
            };
            match source {
                Source::Dxf(d) => {
                    let l = &mut d.layers[i];
                    let shapes = present(l.points + l.blocks, l.lines + l.lines_in_blocks, l.closed);
                    let content = counts(&[
                        (l.lines, "line"), (l.closed, "area"), (l.points, "point"), (l.blocks, "block"), (l.texts, "text"),
                    ]);
                    name(&mut r, &if l.visible { l.name.clone() } else { format!("{} (hidden)", l.name) }, content);
                    r.col(|ui| role(ui, i, &mut l.role, &shapes, swmm, "Nothing"));
                    r.col(|ui| {
                        if l.texts > 0 {
                            let all = std::iter::once(None).chain(TextUse::ALL.iter().copied().map(Some));
                            choice(ui, ("text", i), &mut l.text_use, all, |t| t.map_or("Not used".into(), |t| t.to_string()));
                        }
                    });
                }
                Source::Kml(d) => {
                    let f = &mut d.folders[i];
                    r.col(|ui| _ = ui.checkbox(&mut f.include, ""));
                    let path = if f.path.is_empty() { "Not in a folder" } else { &f.path };
                    name(&mut r, path, counts(&[(f.points, "point"), (f.lines, "line"), (f.areas, "area")]));
                    let shapes = present(f.points, f.lines, f.areas);
                    r.col(|ui| role(ui, i, &mut f.role, &shapes, swmm, "By name"));
                }
                Source::Gpkg(d) => {
                    let l = &mut d.layers[i];
                    r.col(|ui| _ = ui.checkbox(&mut l.include, ""));
                    let kind = l.geometry_type.to_lowercase();
                    let title = if l.title.is_empty() { &l.table } else { &l.title };
                    name(&mut r, title, counts(&[(l.count, "feature")]));
                    let shapes = match kind.as_str() {
                        k if k.contains("point") => vec![Shape::Point],
                        k if k.contains("line") || k.contains("curve") => vec![Shape::Line],
                        k if k.contains("polygon") => vec![Shape::Area],
                        _ => vec![Shape::Point, Shape::Line, Shape::Area],
                    };
                    r.col(|ui| role(ui, i, &mut l.role, &shapes, swmm, "By type"));
                }
            }
        });
    });
    match source {
        Source::Gpkg(d) => columns(ui, d),
        Source::Dxf(d) => notes(ui, &d.warnings),
        Source::Kml(d) => notes(ui, &d.warnings),
    }
}

fn present(points: usize, lines: usize, areas: usize) -> Vec<Shape> {
    [(points, Shape::Point), (lines + areas, Shape::Line), (areas, Shape::Area)].into_iter().filter(|s| s.0 > 0).map(|s| s.1).collect()
}

fn counts(of: &[(usize, &str)]) -> String {
    let parts: Vec<String> =
        of.iter().filter(|c| c.0 > 0).map(|(n, w)| if *n == 1 { format!("1 {w}") } else { format!("{n} {w}s") }).collect();
    if parts.is_empty() { "empty".into() } else { parts.join(", ") }
}

fn role(ui: &mut Ui, row: usize, value: &mut Option<Role>, shapes: &[Shape], swmm: bool, none: &str) {
    let options = std::iter::once(None).chain(roles(shapes, swmm).into_iter().map(Some));
    choice(ui, ("role", row), value, options.collect::<Vec<_>>(), |r| r.map_or(none.into(), |r| role_name(r, swmm)));
}

/// Which column of a table holds which attribute.
fn columns(ui: &mut Ui, d: &mut GpkgScan) {
    for (i, l) in d.layers.iter_mut().enumerate().filter(|(_, l)| l.include) {
        let used = l.columns.iter().filter(|c| c.field.is_some()).count();
        let title = format!("Columns of {} ({used} of {} used)", l.table, l.columns.len());
        egui::CollapsingHeader::new(title).id_salt(("columns", i)).show(ui, |ui| {
            for (k, c) in l.columns.iter_mut().enumerate() {
                property(ui, &c.name, |ui| {
                    let all = std::iter::once(None).chain(Field::ALL.iter().copied().map(Some));
                    choice(ui, ("column", i, k), &mut c.field, all, |f| f.map_or("Not used".into(), |f| f.as_str().replace('_', " ")))
                });
            }
        });
        if l.crs_unsupported {
            message(ui, Severity::Caution, format!("{}: the coordinate system {} is not supported.", l.table, l.srs_name));
        }
    }
}

fn notes(ui: &mut Ui, all: &[String]) {
    for w in all {
        message(ui, Severity::Caution, w.as_str());
    }
}

fn outcome(ui: &mut Ui, r: &ImportReport) {
    message(ui, if r.nodes.is_empty() && r.links.is_empty() { Severity::Warning } else { Severity::Ok }, r.summary());
    if !r.warnings.is_empty() {
        section(ui, "To check");
        notes(ui, &r.warnings);
    }
    if !r.skipped.is_empty() {
        section(ui, "Left out");
        for (why, n) in &r.skipped {
            ui.add(Label::new(format!("{n} × {why}")).wrap());
        }
    }
}

impl DialogView for Import {
    fn name(&self) -> &'static str {
        "Import"
    }

    fn show(&mut self, ctx: &Context, s: &mut State) -> bool {
        if let Some(r) = self.reading.as_mut().and_then(Task::poll) {
            self.reading = None;
            match r.and_then(|r| r) {
                Ok(source) => self.arrived(s, source),
                Err(e) => self.problem = Some(e),
            }
        }
        if let Some(r) = self.building.as_mut().and_then(Task::poll) {
            let cancelled = self.building.take().is_some_and(|t| t.is_cancelled());
            match r {
                Ok((source, built)) => {
                    self.source = Some(source);
                    match built {
                        _ if cancelled => {}
                        Ok(r) => self.result = Some(r),
                        Err(e) => self.problem = Some(e),
                    }
                }
                Err(e) => self.problem = Some(e),
            }
        }
        let file = self.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let missing = self.missing(s);
        let changed = self.target == Target::Current && self.base != s.doc.revision();
        let (label, ready) = match &self.result {
            Some((_, r)) if self.target == Target::Current => ("Add to project", !changed && !r.nodes.is_empty()),
            Some((_, r)) => ("Open network", !r.nodes.is_empty()),
            None => ("Import", self.building.is_none() && missing.is_none()),
        };
        let (mut back, mut stop) = (false, false);
        let (has_result, is_building) = (self.result.is_some(), self.building.is_some());
        let action = Dialog::new(self.name(), Icon::FILE_UPLOAD, [740.0, 720.0]).accept(label, ready).show_with_footer(
            ctx,
            |ui| {
                ui.add(Label::new(semibold(file)).truncate());
                for t in [self.reading.as_ref().map(|t| (t.progress(), &t.title)), self.building.as_ref().map(|t| (t.progress(), &t.title))]
                    .into_iter()
                    .flatten()
                {
                    progress(ui, t.0, t.1);
                }
                if let Some(e) = &self.problem {
                    message(ui, Severity::Alarm, e.as_str());
                }
                if let Some((_, r)) = &self.result {
                    if changed {
                        message(ui, Severity::Caution, "The project has changed since: go back and import again.");
                    }
                    outcome(ui, r);
                } else if self.source.is_some() {
                    self.choices(ui, s);
                    if let Some(m) = missing.filter(|m| !m.is_empty()) {
                        message(ui, Severity::Info, m);
                    }
                }
            },
            |ui| {
                if has_result {
                    back = ui.add(Button::new("Back").icon(Icon::CHEVRON_LEFT)).clicked();
                } else if is_building {
                    stop = ui.add(Button::new("Stop")).clicked();
                }
            },
        );
        if let Some(t) = self.building.as_ref().filter(|_| stop) {
            t.cancel();
        }
        if back {
            self.result = None;
        }
        match action {
            DialogAction::Accept => match self.result.take() {
                None => self.start(s),
                Some((model, r)) => {
                    let name = self.path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                    if self.target == Target::Current {
                        s.doc.replace_model(&format!("Import {name}"), model);
                        s.send(crate::command::Command::ZoomFit);
                    } else {
                        s.leave_for(Next::Show(model, name, None));
                    }
                    s.toast(Severity::Ok, r.summary());
                    return false;
                }
            },
            DialogAction::Close => return false,
            DialogAction::None => {}
        }
        true
    }
}
