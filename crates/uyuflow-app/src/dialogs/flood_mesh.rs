use std::sync::{Arc, Mutex};

use egui::{Context, Ui};
use openbridge_egui::{Button, Dialog, DialogAction, Icon, Severity, message, progress, property, section, segmented};
use uyuflow_core::cancel::Job;
use uyuflow_core::geo::crs::Crs;
use uyuflow_core::geo::dem::Dem;
use uyuflow_core::geo::elevation_csv::ElevationCsv;
use uyuflow_core::geometry::Point2;
use uyuflow_core::swmm::mesh::{Generated, MeshOptions, Terrain, cell_for_triangles, generate, suggested_domain};
use uyuflow_core::swmm::model::SwmmModel;

use super::DialogView;
use super::altitudes::{Plan, Source, SourceChoice};
use super::costs::grouped;
use crate::canvas::surface::SurfaceView;
use crate::command::Command;
use crate::fields;
use crate::state::{State, Tool};
use crate::task::Task;

#[derive(Clone, Copy, PartialEq)]
enum Area {
    Around,
    Drawn,
}

#[derive(Clone, Copy, PartialEq)]
enum Ground {
    Nodes,
    Terrain,
    Survey,
}

/// Creates the ground surface on which water from overflowing manholes spreads.
pub struct FloodMesh {
    area: Area,
    margin_m: f64,
    outline: Vec<Point2>,
    ground: Ground,
    source: SourceChoice,
    options: MeshOptions,
    task: Option<Task<Result<Generated, String>>>,
    done: Option<Result<Vec<(Severity, String)>, String>>,
}

impl FloodMesh {
    pub fn new(s: &State) -> Self {
        let mut d = Self {
            area: Area::Around,
            margin_m: 50.0,
            outline: Vec::new(),
            ground: Ground::Nodes,
            source: SourceChoice::default(),
            options: MeshOptions::default(),
            task: None,
            done: None,
        };
        if let (Some(m), Some(crs)) = (s.doc.swmm(), s.doc.crs())
            && let Some(ring) = suggested_domain(m, &crs, d.margin_m)
        {
            // Fine enough to see streets, coarse enough to stay quick.
            let cell = cell_for_triangles(&ring, &crs, 20_000).clamp(2.0, 100.0);
            d.options.cell_m = if cell < 10.0 { cell.ceil() } else { (cell / 5.0).ceil() * 5.0 };
        }
        d
    }

    fn ring(&self, m: &SwmmModel, crs: &Crs) -> Option<Vec<Point2>> {
        match self.area {
            Area::Around => suggested_domain(m, crs, self.margin_m),
            Area::Drawn => (self.outline.len() >= 3).then(|| self.outline.clone()),
        }
    }

    fn start(&mut self, s: &State, m: &Arc<SwmmModel>, crs: Crs) {
        let Some(ring) = self.ring(m, &crs) else { return };
        let plan = match self.ground {
            Ground::Nodes => None,
            _ => match self.source.plan(s, Some(crs.clone())) {
                Ok(p) => Some(p),
                Err(e) => {
                    self.done = Some(Err(e));
                    return;
                }
            },
        };
        let (m, options) = (m.clone(), self.options.clone());
        self.done = None;
        self.task = Some(Task::spawn(&s.ctx, "Creating the surface", move |job| mesh(&m, &ring, plan, &crs, &options, job)));
    }

    fn finish(&mut self, s: &mut State, result: Result<Generated, String>) {
        self.done = Some(result.map(|g| {
            let km2 = g.area_m2 / 1e6;
            let text = format!(
                "The surface has {} triangles on {km2:.3} km², smallest angle {:.0}°. Run the simulation to see where water spreads.",
                grouped(g.mesh.triangles.len() as f64, 0),
                g.min_angle_deg
            );
            let mut notes = vec![(Severity::Ok, text)];
            if !g.outside.is_empty() {
                let more = if g.outside.len() > 6 { ", …" } else { "" };
                let some = g.outside.iter().take(6).cloned().collect::<Vec<_>>().join(", ");
                notes.push((Severity::Caution, format!("Outside the area, their overflow is not shown: {some}{more}")));
            }
            notes.extend(g.notes.into_iter().map(|n| (Severity::Info, n)));
            s.doc.edit_swmm("Create flood surface", |m| m.surface_mesh = Arc::new(g.mesh));
            s.surface.view = if s.doc.swmm_results().is_some() { SurfaceView::Depth } else { SurfaceView::Ground };
            notes
        }));
    }

    fn form(&mut self, ui: &mut Ui, s: &mut State, m: &SwmmModel, crs: &Crs) {
        section(ui, "Area");
        property(ui, "Covers", |ui| {
            segmented(ui, &mut self.area, &[(Area::Around, "The whole network"), (Area::Drawn, "Drawn outline")])
        });
        match self.area {
            Area::Around => {
                property(ui, "Margin", |ui| fields::number(ui, "margin", &mut self.margin_m, "m", 1.0..=2000.0));
            }
            Area::Drawn => _ = property(ui, "Outline", |ui| {
                ui.horizontal(|ui| {
                    if ui.add(Button::new("Draw on the map…").icon(Icon::LASSO)).clicked() {
                        s.outline = None;
                        s.set_tool(Tool::Outline);
                    }
                    let n = self.outline.len();
                    ui.label(if n < 3 { "Not drawn yet".into() } else { format!("{n} corners") });
                })
            }),
        }
        section(ui, "Ground levels");
        property(ui, "From", |ui| {
            let all = [(Ground::Nodes, "Manholes"), (Ground::Terrain, "Terrain file"), (Ground::Survey, "Survey table")];
            if segmented(ui, &mut self.ground, &all) {
                self.source = SourceChoice::default();
                self.source.source = if self.ground == Ground::Survey { Source::Survey } else { Source::Terrain };
            }
        });
        if self.ground == Ground::Nodes {
            let text = "Interpolated between the ground levels of the manholes. Streets, kerbs and hollows between them are not in \
                        the surface; a terrain file shows where water really collects.";
            message(ui, Severity::Info, text);
        } else {
            self.source.details(ui, s);
        }
        section(ui, "Triangles");
        let o = &mut self.options;
        property(ui, "Edge length", |ui| fields::number(ui, "cell", &mut o.cell_m, "m", 0.2..=1000.0));
        if let Some(ring) = self.ring(m, crs) {
            let area = crs.polygon_area_m2(&ring).abs();
            let count = area / (0.433 * self.options.cell_m * self.options.cell_m);
            property(ui, "Size", |ui| ui.label(format!("{:.3} km², about {} triangles", area / 1e6, grouped(count.round(), 0))));
        }
        section(ui, "For 2D solvers that read the file");
        let o = &mut self.options;
        property(ui, "Manning n of the ground", |ui| fields::number(ui, "n", &mut o.manning_n, "", 0.001..=1.0));
        property(ui, "Discharge coefficient", |ui| fields::number(ui, "cd", &mut o.discharge_coeff, "", 0.0..=1.0));
        property(ui, "Opening of a manhole", |ui| fields::number(ui, "opening", &mut o.opening_m2, "m²", 0.0..=100.0));
    }
}

/// Meshes the area. Runs on another thread.
fn mesh(
    m: &SwmmModel, ring: &[Point2], plan: Option<Plan>, crs: &Crs, options: &MeshOptions, job: &Job,
) -> Result<Generated, String> {
    let k = m.options.flow_units.meters_per_length();
    let run = |t: &Terrain<'_>| generate(m, ring, t, crs, options, job).map_err(|e| e.to_string());
    match plan {
        None => run(&Terrain::Nodes),
        Some(Plan::Terrain(path, o)) => {
            let dem = Mutex::new(Dem::open(&path, &o).map_err(|e| e.to_string())?);
            let failure = Mutex::new(None);
            let level = |p: Point2| match dem.lock().ok()?.sample(crs.to_geo(p)) {
                Ok(v) => v.ok().map(|z| z / k),
                Err(e) => {
                    *failure.lock().ok()? = Some(e.to_string());
                    None
                }
            };
            let out = run(&Terrain::Model(&level));
            // A damaged file is a better explanation than missing points.
            match failure.into_inner() {
                Ok(Some(e)) => Err(e),
                _ => out,
            }
        }
        Some(Plan::Survey(path, o)) => {
            let table = ElevationCsv::open(&path, &o).map_err(|e| e.to_string())?;
            let points: Vec<(Point2, f64)> = table.points().into_iter().map(|(g, z)| (crs.from_geo(g), z / k)).collect();
            if points.is_empty() {
                return Err("A surface needs survey points with coordinates; this table lists elevations by node".into());
            }
            let mut out = run(&Terrain::Points(&points))?;
            out.notes.extend(table.notes);
            Ok(out)
        }
        Some(Plan::Web(_)) => Err("Choose a terrain file".into()),
    }
}

impl DialogView for FloodMesh {
    fn name(&self) -> &'static str {
        "Flood surface"
    }

    fn show(&mut self, ctx: &Context, s: &mut State) -> bool {
        let Some(m) = s.doc.swmm().cloned() else { return false };
        let crs = s.doc.crs();
        if let Some(points) = s.outline.take() {
            self.outline = points;
        }
        if let Some(r) = self.task.as_mut().and_then(Task::poll) {
            let cancelled = self.task.take().is_some_and(|t| t.is_cancelled());
            if !cancelled {
                self.finish(s, r.and_then(|r| r));
            }
        }
        let exists = !m.surface_mesh.is_empty();
        let ready = self.task.is_none() && crs.as_ref().is_some_and(|c| self.ring(&m, c).is_some());
        let label = if exists { "Create again" } else { "Create surface" };
        let mut remove = false;
        let busy = self.task.is_some();
        let action = Dialog::new(self.name(), Icon::WAVES, [600.0, 640.0]).accept(label, ready).stays_open().show_with_footer(
            ctx,
            |ui| {
                ui.label("Water that leaves the sewers in the simulation is spread over this surface by filling the hollows of the ground.");
                match &self.done {
                    Some(Ok(notes)) => notes.iter().for_each(|(sev, t)| _ = message(ui, *sev, t.as_str())),
                    Some(Err(e)) => _ = message(ui, Severity::Alarm, e.as_str()),
                    None => {}
                }
                if let Some(t) = &self.task {
                    progress(ui, t.progress(), &t.title);
                    if ui.add(Button::new("Stop")).clicked() {
                        t.cancel();
                    }
                }
                match &crs {
                    Some(crs) => _ = ui.add_enabled_ui(self.task.is_none(), |ui| self.form(ui, s, &m, crs)),
                    None => {
                        message(ui, Severity::Caution, "The surface needs real distances. Set the coordinate system of the project first.");
                        if ui.add(Button::new("Set coordinate system").icon(Icon::COORDINATE)).clicked() {
                            s.send(Command::Coordinates);
                        }
                    }
                }
            },
            |ui| remove = exists && !busy && ui.add(Button::new("Remove surface").icon(Icon::DELETE)).clicked(),
        );
        if remove {
            s.doc.edit_swmm("Remove flood surface", |m| m.surface_mesh = Arc::default());
            self.done = None;
        }
        match action {
            DialogAction::Accept => crs.iter().for_each(|c| self.start(s, &m, c.clone())),
            DialogAction::Close => return false,
            DialogAction::None => {}
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use egui_kittest::kittest::Queryable;
    use openbridge_egui::{Scheme, Theme};

    use super::*;
    use crate::dialogs::lift_station::tests::basin;
    use crate::document::{Document, Model};
    use crate::prefs::Prefs;
    use crate::ui_tests::{Window, click_at, shot, window};

    fn until(w: &mut Window, what: &str, ready: impl Fn(&Window) -> bool) {
        for _ in 0..600 {
            w.step();
            if ready(w) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("{what} did not happen: {:?}", w.state().state.run_error);
    }

    #[test]
    fn overflowing_water_is_shown_on_the_ground() {
        for scheme in [Scheme::Day, Scheme::Night] {
            let mut w = window(Prefs { theme: Theme { scheme, ..Default::default() }, ..Default::default() }, [1360.0, 860.0]);
            // Without a way out of the low manhole all its water comes up.
            let mut m = basin();
            m.junctions.iter_mut().for_each(|j| j.inflow.baseline *= 10.0);
            w.state_mut().state.set_document(Document::imported(Model::Swmm(m.into())));
            w.run_steps(3);
            w.state_mut().state.send(Command::FloodMesh);
            w.run_steps(4);
            shot(&mut w, &format!("flood-dialog-{}", scheme.name()));
            w.get_by_label("Create surface").click();
            until(&mut w, "mesh", |w| !w.state().state.doc.swmm().unwrap().surface_mesh.is_empty());
            w.run_steps(3);
            shot(&mut w, &format!("flood-done-{}", scheme.name()));
            w.get_by_label("Close (Esc)").click();
            w.run_steps(3);
            shot(&mut w, &format!("flood-ground-{}", scheme.name()));
            w.state_mut().state.start_run();
            until(&mut w, "preview", |w| w.state().state.surface.preview.is_some());
            let s = &mut w.state_mut().state;
            let last = s.periods() - 1;
            (s.doc.period, s.surface.view) = (last, SurfaceView::Depth);
            w.get_by_label("Map").click();
            w.run_steps(4);
            shot(&mut w, &format!("flood-water-{}", scheme.name()));
            let f = w.state().state.surface.flood().unwrap();
            assert!(f.wet_triangles(last) > 5 && f.balance[last].poured_m3 > 100.0);
            assert!(w.query_by_label_contains("Not a two-dimensional flow simulation").is_some());
            // Other edits keep sharing the mesh.
            let before = w.state().state.doc.swmm().unwrap().surface_mesh.clone();
            w.state_mut().state.doc.edit_swmm("Test", |m| m.junctions[0].invert += 0.1);
            assert!(Arc::ptr_eq(&before, &w.state().state.doc.swmm().unwrap().surface_mesh));
        }
    }

    #[test]
    fn an_outline_is_drawn_for_the_dialog() {
        let mut w = window(Prefs::default(), [1360.0, 860.0]);
        w.state_mut().state.set_document(Document::imported(Model::Swmm(basin().into())));
        w.run_steps(3);
        w.state_mut().state.send(Command::FloodMesh);
        w.run_steps(4);
        w.get_by_label("Drawn outline").click();
        w.run_steps(2);
        w.get_by_label("Draw on the map…").click();
        w.run_steps(2);
        assert!(w.query_by_label("Flood surface").is_none());
        let c = w.state().state.view.rect.center();
        for (x, y) in [(-200.0, -80.0), (150.0, -80.0), (150.0, 90.0), (-200.0, 90.0), (-200.0, -80.0)] {
            click_at(&mut w, c + egui::vec2(x, y));
        }
        w.run_steps(3);
        assert!(w.query_by_label("4 corners").is_some());
        shot(&mut w, "flood-outline");
    }
}
