use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use egui::{Align, Context, Layout, RichText, Ui};
use egui_extras::{Column, TableBuilder};
use openbridge_egui::{
    Button, Dialog, DialogAction, Icon, Severity, choice, message, metrics_of, palette, progress, property, section, segmented,
    semibold, switch,
};
use uyuflow_core::cancel::Job;
use uyuflow_core::geo::crs::Crs;
use uyuflow_core::geo::dem::{Dem, DemOptions, VerticalUnit};
use uyuflow_core::geo::elevation_cache::ElevationCache;
use uyuflow_core::geo::elevation_csv::{CsvOptions, ElevationCsv};
use uyuflow_core::geo::elevation_service::{Fetched, NodeRequest, Provider, fetch};
use uyuflow_core::geo::elevation_update::{
    ElevationPreview, ElevationRow, Protection, apply_epanet, apply_swmm, epanet_requests, preview_epanet, preview_swmm,
    swmm_requests,
};
use uyuflow_core::geo::http::Http;
use uyuflow_core::geo::map_settings::MapSettings;

use super::DialogView;
use crate::document::Model;
use crate::element::Element;
use crate::fields;
use crate::prefs::cache_dir;
use crate::state::State;
use crate::task::Task;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Source {
    Web,
    Terrain,
    Survey,
}

/// Where ground levels come from; also used when a network is generated from streets.
#[derive(Clone)]
pub struct SourceChoice {
    pub source: Source,
    file: Rc<RefCell<Option<PathBuf>>>,
    unit: Option<VerticalUnit>,
    /// The file states no coordinate system: it uses the one of the project.
    project_crs: bool,
}

impl Default for SourceChoice {
    fn default() -> Self {
        Self { source: Source::Web, file: Rc::default(), unit: None, project_crs: false }
    }
}

/// Everything needed to open a source on another thread.
pub enum Plan {
    Web(MapSettings),
    Terrain(PathBuf, DemOptions),
    Survey(PathBuf, CsvOptions),
}

impl SourceChoice {
    pub fn show(&mut self, ui: &mut Ui, s: &mut State, allow_survey: bool) {
        let all = [(Source::Web, "Web service"), (Source::Terrain, "Terrain file"), (Source::Survey, "Survey table")];
        property(ui, "Source", |ui| {
            if segmented(ui, &mut self.source, &all[..if allow_survey { 3 } else { 2 }]) {
                *self.file.borrow_mut() = None;
            }
        });
        self.details(ui, s);
    }

    /// The inputs that belong to the chosen kind of source.
    pub fn details(&mut self, ui: &mut Ui, s: &mut State) {
        if self.source == Source::Web {
            let provider = s.prefs.map.elevation_provider;
            property(ui, "Service", |ui| {
                ui.horizontal(|ui| {
                    ui.label(provider.display_name());
                    if ui.add(Button::flat("Change…")).clicked() {
                        s.send(crate::command::Command::Settings);
                    }
                })
            });
            message(ui, Severity::Info, format!("{} The positions of the nodes are sent to this service.", provider.note()));
            return;
        }
        let (title, filters): (_, crate::files::Filters) = match self.source {
            Source::Terrain => ("Terrain file", &[("GeoTIFF", &["tif", "tiff"])]),
            _ => ("Survey table", &[("Table", &["csv", "txt", "xyz", "tsv"])]),
        };
        property(ui, title, |ui| {
            ui.horizontal(|ui| {
                if ui.add(Button::new("Choose…").icon(Icon::FOLDER_OPEN)).clicked() {
                    let slot = self.file.clone();
                    s.ask_open(title, filters, move |_, path| *slot.borrow_mut() = Some(path));
                }
                let name = self.file.borrow().as_deref().and_then(Path::file_name).map(|n| n.to_string_lossy().into_owned());
                ui.add(egui::Label::new(name.unwrap_or_else(|| "No file chosen".into())).truncate());
            })
        });
        property(ui, "Elevation unit", |ui| {
            let units = [None, Some(VerticalUnit::Metre), Some(VerticalUnit::Foot), Some(VerticalUnit::UsSurveyFoot)];
            choice(ui, "vertical", &mut self.unit, units, |u| match u {
                None => "As stated in the file".into(),
                Some(VerticalUnit::Metre) => "Metres".into(),
                Some(VerticalUnit::Foot) => "Feet".into(),
                Some(VerticalUnit::UsSurveyFoot) => "US survey feet".into(),
            })
        });
        if self.source == Source::Terrain {
            property(ui, "Coordinate system", |ui| {
                switch(ui, &mut self.project_crs, "The project's, whatever the file says");
            });
        } else {
            message(
                ui,
                Severity::Info,
                "Columns id, elevation or x, y, z or lat, lon, z. Nodes take the average of the survey points within 50 m, near \
                 ones counting more.",
            );
        }
    }

    pub fn file(&self) -> Option<PathBuf> {
        self.file.borrow().clone().filter(|_| self.source != Source::Web)
    }

    /// What to open, or what is missing. `crs` is the coordinate system of the network.
    pub fn plan(&self, s: &State, crs: Option<Crs>) -> Result<Plan, String> {
        if self.source == Source::Web {
            return Ok(Plan::Web(s.prefs.map.clone()));
        }
        let path = self.file.borrow().clone().ok_or("Choose a file")?;
        Ok(if self.source == Source::Terrain {
            Plan::Terrain(path, DemOptions { crs: crs.filter(|_| self.project_crs), vertical_unit: self.unit, ..Default::default() })
        } else {
            Plan::Survey(path, CsvOptions { crs, unit: self.unit, ignore_case: !s.doc.is_epanet(), ..Default::default() })
        })
    }
}

/// Opens the source and asks it for all points. Runs on another thread.
pub fn look_up(plan: Plan, requests: &[NodeRequest], job: &Job) -> Result<Fetched, String> {
    let mut provider = match plan {
        Plan::Web(settings) => Provider::from_settings(&settings).map_err(|e| e.to_string())?,
        Plan::Terrain(path, options) => Provider::Dem(Box::new(Dem::open(&path, &options).map_err(|e| e.to_string())?)),
        Plan::Survey(path, options) => Provider::Csv(Box::new(ElevationCsv::open(&path, &options).map_err(|e| e.to_string())?)),
    };
    let cache = match cache_dir().filter(|_| matches!(provider, Provider::OpenMeteo | Provider::Google { .. })) {
        Some(dir) => ElevationCache::open(&dir.join("elevations.txt")),
        None => ElevationCache::in_memory(),
    };
    fetch(requests, &mut provider, &Http::new(), &cache, job).map_err(|e| e.to_string())
}

#[derive(Clone, Copy, PartialEq)]
enum Show {
    All,
    Undecided,
    Odd,
    Large,
    Missing,
}

#[derive(Clone, Copy, PartialEq)]
enum Order {
    Network,
    Difference,
}

struct Preview {
    fetched: Fetched,
    /// Model revision the rows belong to.
    revision: u64,
    rows: ElevationPreview,
    show: Show,
    order: Order,
    large: f64,
}

/// Looks up ground levels, shows them next to the present ones and writes only what is ticked.
#[derive(Default)]
pub struct Altitudes {
    choice: SourceChoice,
    task: Option<Task<Result<Fetched, String>>>,
    problem: Option<String>,
    preview: Option<Preview>,
}

fn preview_of(model: &Model, f: &Fetched) -> ElevationPreview {
    match model {
        Model::Epanet(m) => preview_epanet(m, f),
        Model::Swmm(m) => preview_swmm(m, f),
    }
}

fn requests_of(model: &Model, crs: Option<&Crs>) -> Vec<NodeRequest> {
    match model {
        Model::Epanet(m) => epanet_requests(m, crs),
        Model::Swmm(m) => swmm_requests(m, crs),
    }
}

impl Preview {
    fn new(s: &State, fetched: Fetched) -> Self {
        let mut rows = preview_of(s.doc.model(), &fetched);
        rows.accept_unprotected(true);
        let large = if rows.si { 2.0 } else { 5.0 };
        Self { fetched, revision: s.doc.revision(), rows, show: Show::All, order: Order::Network, large }
    }

    /// The network may be edited while the dialog is open. Decisions already made stay.
    fn follow(&mut self, s: &State) {
        if self.revision != s.doc.revision() {
            let accepted: std::collections::HashSet<String> =
                self.rows.rows.iter().filter(|r| r.accepted).map(|r| r.id.clone()).collect();
            self.rows = preview_of(s.doc.model(), &self.fetched);
            self.rows.rows.iter_mut().for_each(|r| r.accepted = r.can_accept() && accepted.contains(&r.id));
            self.revision = s.doc.revision();
        }
    }

    fn is_listed(&self, r: &ElevationRow, show: Show) -> bool {
        match show {
            Show::All => true,
            Show::Undecided => r.can_accept() && !r.protections.is_empty(),
            Show::Odd => r.outlier.is_some(),
            Show::Large => r.delta().is_some_and(|d| d.abs() > self.large),
            Show::Missing => r.failure.is_some() || r.new.is_none(),
        }
    }

    fn listed(&self) -> Vec<usize> {
        let mut rows: Vec<usize> = (0..self.rows.rows.len()).filter(|i| self.is_listed(&self.rows.rows[*i], self.show)).collect();
        if self.order == Order::Difference {
            let size = |i: &usize| self.rows.rows[*i].delta().map_or(-1.0, f64::abs);
            rows.sort_by(|a, b| size(b).total_cmp(&size(a)));
        }
        rows
    }

    fn ui(&mut self, ui: &mut Ui, s: &mut State) {
        let source = &self.rows.source;
        let facts = [
            source.resolution_m.map(|r| format!("grid {} m", uyuflow_core::util::fmt_num(r))),
            source.vertical_reference.as_ref().map(|v| format!("heights above {v}")),
            (self.fetched.from_cache > 0).then(|| format!("{} from earlier look-ups", self.fetched.from_cache)),
        ];
        let facts: Vec<String> = facts.into_iter().flatten().collect();
        ui.label(semibold(format!("{}{}{}", source.name, if facts.is_empty() { "" } else { ": " }, facts.join(", "))));
        for n in &self.rows.notes {
            message(ui, Severity::Info, n.as_str());
        }
        if let Some(previous) = &self.rows.previous_source {
            message(ui, Severity::Caution, format!("The present elevations came from {previous}. Two sources in one network rarely fit together."));
        }
        if self.rows.has_derived_data {
            message(ui, Severity::Caution, "Inverts, quantities or costs were computed with the present ground. They will be marked as outdated.");
        }

        let mut protected: Vec<(Protection, usize, usize)> = Vec::new();
        for r in self.rows.rows.iter().filter(|r| r.can_accept()) {
            if let [p] = r.protections[..] {
                match protected.iter_mut().find(|q| q.0 == p) {
                    Some(q) => (q.1, q.2) = (q.1 + 1, q.2 + usize::from(r.accepted)),
                    None => protected.push((p, 1, usize::from(r.accepted))),
                }
            }
        }
        if !protected.is_empty() {
            section(ui, "Keep unless switched on");
            for (p, n, on) in protected {
                let mut all = on == n;
                if switch(ui, &mut all, &format!("Overwrite {n} {}: {p}", if n == 1 { "node" } else { "nodes" })).changed() {
                    self.rows.accept_protected(p, all);
                }
            }
        }

        section(ui, "Nodes");
        ui.horizontal_wrapped(|ui| {
            let count = |show| self.rows.rows.iter().filter(|r| self.is_listed(r, show)).count();
            let shown = [
                (Show::All, "All nodes".to_owned()),
                (Show::Undecided, "Kept unless ticked".into()),
                (Show::Odd, "Unlike their surroundings".into()),
                (Show::Large, "Large differences".into()),
                (Show::Missing, "Without a new value".into()),
            ];
            let labels = shown.map(|(k, t)| (k, format!("{t} ({})", count(k))));
            choice(ui, "show", &mut self.show, labels.iter().map(|l| l.0), |k| {
                labels.iter().find(|l| l.0 == *k).map(|l| l.1.clone()).unwrap_or_default()
            });
            choice(ui, "order", &mut self.order, [Order::Network, Order::Difference], |o| match o {
                Order::Network => "In network order".into(),
                Order::Difference => "Largest difference first".into(),
            });
            if self.show == Show::Large {
                ui.label("over");
                ui.scope(|ui| {
                    ui.set_max_width(90.0);
                    fields::number(ui, "large", &mut self.large, self.rows.unit(), 0.0..=1e4);
                });
            }
        });
        ui.add_space(4.0);
        self.table(ui, s);
    }

    fn table(&mut self, ui: &mut Ui, s: &mut State) {
        let (row, unit, listed) = (metrics_of(ui.ctx()).row, self.rows.unit(), self.listed());
        let quiet = palette(ui.ctx()).element_neutral;
        let right = Layout::right_to_left(Align::Center);
        let value = |v: Option<f64>| v.map_or_else(|| "–".to_owned(), |v| format!("{v:.2}"));
        let (mut ticked, mut reveal) = (None, None);
        TableBuilder::new(ui)
            .id_salt("altitudes")
            .striped(true)
            .vscroll(false)
            .cell_layout(Layout::left_to_right(Align::Center))
            .column(Column::exact(28.0))
            .column(Column::exact(110.0).clip(true))
            .column(Column::exact(90.0))
            .column(Column::exact(90.0))
            .column(Column::exact(100.0))
            .column(Column::remainder().at_least(140.0).clip(true))
            .header(row, |mut h| {
                h.col(|_| {});
                h.col(|ui| _ = ui.label(semibold("Node")));
                for t in [format!("Now, {unit}"), format!("New, {unit}"), format!("Change, {unit}")] {
                    h.col(|ui| _ = ui.with_layout(right, |ui| ui.label(semibold(t))));
                }
                h.col(|ui| _ = ui.label(semibold("Remark")));
            })
            .body(|body| {
                body.rows(row, listed.len(), |mut t| {
                    let r = &self.rows.rows[listed[t.index()]];
                    t.col(|ui| {
                        let mut on = r.accepted;
                        let b = ui.add_enabled(r.can_accept(), egui::Checkbox::without_text(&mut on));
                        let name = format!("Write {}", r.id);
                        b.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, r.can_accept(), on, &name));
                        if b.changed() {
                            ticked = Some((r.id.clone(), on));
                        }
                    });
                    t.col(|ui| {
                        if ui.add(egui::Link::new(&r.id)).on_hover_text("Show on the map").clicked() {
                            reveal = Some(r.id.clone());
                        }
                    });
                    for v in [value(r.old), value(r.new), r.delta().map_or_else(|| "–".into(), |d| format!("{d:+.2}"))] {
                        t.col(|ui| _ = ui.with_layout(right, |ui| ui.label(v)));
                    }
                    t.col(|ui| {
                        let mut remarks: Vec<String> = r.protections.iter().map(ToString::to_string).collect();
                        remarks.extend(r.failure.clone());
                        remarks.extend(r.outlier.map(|o| format!("{o:+.1} {unit} from its surroundings")));
                        ui.add(egui::Label::new(RichText::new(remarks.join("; ")).color(quiet)).truncate());
                    });
                });
            });
        if let Some((id, on)) = ticked {
            self.rows.accept(&id, on);
        }
        if let Some(kind) = reveal.as_ref().and_then(|id| s.scene.node(id)).map(|n| n.kind) {
            s.reveal(Element::new(kind, reveal.unwrap_or_default()));
        }
    }
}

impl Altitudes {
    fn start(&mut self, s: &State) {
        self.problem = None;
        let crs = s.doc.crs();
        let plan = match self.choice.plan(s, crs.clone()) {
            Ok(p) => p,
            Err(e) => return self.problem = Some(e),
        };
        if crs.is_none() && self.choice.source != Source::Survey {
            self.problem = Some("The coordinate system of the project is unknown. Choose it under Network, Coordinate system.".into());
            return;
        }
        let requests = requests_of(s.doc.model(), crs.as_ref());
        self.task = Some(Task::spawn(&s.ctx, "Looking up elevations", move |job| look_up(plan, &requests, job)));
    }

    fn poll(&mut self, s: &State) {
        let Some(result) = self.task.as_mut().and_then(Task::poll) else { return };
        let cancelled = self.task.take().is_some_and(|t| t.is_cancelled());
        match result.and_then(|r| r) {
            Ok(f) => self.preview = Some(Preview::new(s, f)),
            Err(_) if cancelled => {}
            Err(e) => self.problem = Some(e),
        }
    }

    fn apply(&self, s: &mut State) {
        let Some(p) = &self.preview else { return };
        let report = if s.doc.is_epanet() {
            s.doc.edit_epanet("Get altitudes", |m| apply_epanet(m, &p.rows))
        } else {
            s.doc.edit_swmm("Get altitudes", |m| apply_swmm(m, &p.rows))
        };
        if let Some(r) = report {
            s.toast(if r.skipped.is_empty() { Severity::Info } else { Severity::Caution }, r.message);
        }
    }
}

impl DialogView for Altitudes {
    fn name(&self) -> &'static str {
        "Get altitudes"
    }

    fn show(&mut self, ctx: &Context, s: &mut State) -> bool {
        self.poll(s);
        if let Some(p) = &mut self.preview {
            p.follow(s);
        }
        let count = self.preview.as_ref().map_or(0, |p| p.rows.accepted_count());
        let (mut start, mut back) = (false, false);
        let label = if self.preview.is_none() { "Look up".into() } else { format!("Write {count} elevations") };
        let ready = if self.preview.is_none() { self.task.is_none() && !s.doc.model().is_empty() } else { count > 0 };
        let has_preview = self.preview.is_some();
        let action = Dialog::new(self.name(), Icon::ALTITUDE, [760.0, 640.0]).accept(&label, ready).show_with_footer(
            ctx,
            |ui| {
                if let Some(p) = &mut self.preview {
                    return p.ui(ui, s);
                }
                if let Some(t) = &self.task {
                    progress(ui, t.progress(), &t.title);
                    ui.add_space(6.0);
                    if ui.add(Button::new("Stop")).clicked() {
                        t.cancel();
                    }
                    return;
                }
                ui.label(if s.doc.is_epanet() {
                    "Compares the elevations of junctions and tanks with a terrain source. Nothing changes until you confirm."
                } else {
                    "Compares ground levels at manholes with a terrain source. Inverts and depths are never changed by this."
                });
                ui.add_space(6.0);
                self.choice.show(ui, s, true);
                if let Some(e) = &self.problem {
                    message(ui, Severity::Alarm, e.as_str());
                }
                if s.doc.model().is_empty() {
                    message(ui, Severity::Caution, "The network is empty.");
                }
            },
            |ui| back = has_preview && ui.add(Button::new("Other source")).clicked(),
        );
        if back {
            self.preview = None;
        }
        match action {
            DialogAction::Accept if has_preview => {
                self.apply(s);
                return false;
            }
            DialogAction::Accept => start = true,
            DialogAction::Close => return false,
            DialogAction::None => {}
        }
        if start {
            self.start(s);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use egui_kittest::kittest::Queryable;
    use openbridge_egui::Scheme;
    use uyuflow_core::geo::elevation::ElevationOrigin;

    use super::*;
    use crate::ui_tests::{Window, sample, shot};

    fn wait(w: &mut Window, text: &str) {
        for _ in 0..300 {
            w.step();
            if w.query_by_label_contains(text).is_some() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("{text} did not appear");
    }

    #[test]
    fn survey_levels_are_compared_and_written() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("ölçüm.csv");
        // Net1 is in feet. Node 10 has 710 ft there.
        std::fs::write(&file, "id,elevation (m)\n10,220\n11,216.408\n12,x\n13,300\n").unwrap();
        for scheme in [Scheme::Day, Scheme::Night] {
            let mut w = sample("Net1", scheme, false);
            let choice = SourceChoice { source: Source::Survey, ..Default::default() };
            *choice.file.borrow_mut() = Some(file.clone());
            w.state_mut().state.open(Altitudes { choice, ..Default::default() });
            w.run_steps(3);
            shot(&mut w, &format!("altitudes-source-{}", scheme.name()));
            w.get_by_label("Look up").click();
            wait(&mut w, "Other source");
            w.run_steps(3);
            shot(&mut w, &format!("altitudes-{}", scheme.name()));
            // Values of older files have an unknown origin: nothing is ticked by itself.
            assert_eq!(w.query_all_by_label("Write 0 elevations").count(), 1);
            w.get_by_label("Write 10").click();
            w.run_steps(3);
            w.get_by_label("Write 1 elevations").click();
            w.run_steps(3);
            let m = w.state().state.doc.epanet().unwrap().clone();
            let z = |id: &str| m.junctions.iter().find(|j| j.id == id).unwrap().elevation;
            assert!((z("10") - 220.0 / 0.3048).abs() < 0.01 && z("13") == 695.0, "{} {}", z("10"), z("13"));
            assert_eq!(m.elevation_provenance["10"].origin, ElevationOrigin::Imported);
            assert_eq!(w.state().state.doc.undo_label(), Some("Get altitudes"));
        }
    }

    #[test]
    fn terrain_needs_a_coordinate_system() {
        let mut w = sample("Net1", Scheme::Day, false);
        w.state_mut().state.open(Altitudes::default());
        w.run_steps(3);
        w.get_by_label("Look up").click();
        w.run_steps(3);
        assert!(w.query_by_label_contains("coordinate system of the project is unknown").is_some());
    }
}
