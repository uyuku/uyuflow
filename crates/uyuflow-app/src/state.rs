//! Everything the panels, dialogs and the canvas share.

use std::collections::{HashSet, VecDeque};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use egui::Context;
use openbridge_egui::Severity;
use uyuflow_core::epanet::engine::EpanetEngine;
use uyuflow_core::epanet::results::SimulationError;
use uyuflow_core::geo::crs::Crs;
use uyuflow_core::swmm::lift_station::LiftStationSpec;
use uyuflow_core::geometry::{Point2, polyline_length};
use uyuflow_core::swmm::engine::SwmmEngine;

use crate::canvas::backdrop::BackdropLayer;
use crate::canvas::contour::Contours;
use crate::canvas::surface::Surface;
use crate::canvas::symbology::{Field, Symbology};
use crate::canvas::view::View;
use crate::command::Command;
use crate::dialogs::DialogView;
use crate::document::{Document, Model, Results};
use crate::element::{Element, Kind};
use crate::files::{FileRequest, Recovery};
use crate::prefs::Prefs;
use crate::scene::Scene;
use crate::task::Task;
use crate::window_bar::WindowBar;

/// What the pointer does on the map.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tool {
    #[default]
    Select,
    Pan,
    /// Free-form selection area.
    Lasso,
    Measure,
    /// Area drawn for a dialog, which finds it in [`State::outline`].
    Outline,
    Add(Kind),
}

/// Elements emphasised by a trace, a review finding or a profile path.
#[derive(Debug, Clone)]
pub struct Highlight {
    pub title: String,
    pub severity: Severity,
    pub nodes: HashSet<String>,
    pub links: HashSet<String>,
}

/// A dialog's request to choose an element on the map. The dialog reads `result`.
#[derive(Debug, Clone)]
pub struct Pick {
    /// Shown above the map, e.g. "Choose the start of the profile".
    pub prompt: String,
    pub accepts: fn(Kind) -> bool,
    /// Which question this answers; chosen by the dialog.
    pub key: &'static str,
    pub result: Option<Element>,
}

#[derive(Debug, Clone)]
pub struct Toast {
    pub severity: Severity,
    pub text: String,
    pub until: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BottomTab {
    #[default]
    Chart,
    Table,
    Profile,
    Report,
}

pub struct Playback {
    pub playing: bool,
    /// Periods per second.
    pub speed: f32,
    pub repeat: bool,
    next: f64,
}

type RunOutput = Result<Results, SimulationError>;

pub struct State {
    pub ctx: Context,
    pub doc: Document,
    pub prefs: Prefs,
    pub scene: Scene,
    scene_revision: u64,
    pub view: View,
    /// Set to show the whole network in the next frame.
    pub fit_requested: bool,
    pub symbology: Symbology,
    pub tool: Tool,
    /// Points of the link, area or measurement being drawn.
    pub draft: Draft,
    pub pick: Option<Pick>,
    /// Corners drawn with [`Tool::Outline`].
    pub outline: Option<Vec<Point2>>,
    pub surface: Surface,
    pub contours: Contours,
    pub backdrop: BackdropLayer,
    /// Station that the lift station designer hands back to the auto-designer.
    pub station_for_design: Option<Box<LiftStationSpec>>,
    /// File chosen for the dialog of that name.
    pub chosen_file: Option<(&'static str, std::path::PathBuf)>,
    pub highlight: Option<Highlight>,
    pub playback: Playback,
    pub toasts: Vec<Toast>,
    pub commands: VecDeque<Command>,
    pub new_dialogs: Vec<Box<dyn DialogView>>,
    run: Option<(Task<RunOutput>, Model)>,
    /// Last failed simulation, until the next run.
    pub run_error: Option<SimulationError>,
    pub file_request: Option<FileRequest>,
    pub recovery: Recovery,
    pub window_bar: WindowBar,
    /// Name of the graphics device, for questions to the support.
    pub graphics: String,
    /// Closing the window was confirmed.
    pub quit: bool,
    pub show_browser: bool,
    pub show_inspector: bool,
    pub show_bottom: bool,
    pub bottom_tab: BottomTab,
}

#[derive(Debug, Clone, Default)]
pub struct Draft {
    /// Node a new link starts from.
    pub start: Option<String>,
    pub points: Vec<Point2>,
}

impl Draft {
    pub fn is_empty(&self) -> bool {
        self.start.is_none() && self.points.is_empty()
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

impl State {
    pub fn new(ctx: &Context, prefs: Prefs) -> Self {
        Self {
            ctx: ctx.clone(),
            doc: Document::new_epanet(),
            prefs,
            scene: Scene::default(),
            scene_revision: 0,
            view: View::default(),
            fit_requested: true,
            symbology: Symbology::default(),
            tool: Tool::Select,
            draft: Draft::default(),
            pick: None,
            outline: None,
            surface: Surface::default(),
            contours: Contours::default(),
            backdrop: BackdropLayer::default(),
            station_for_design: None,
            chosen_file: None,
            highlight: None,
            playback: Playback { playing: false, speed: 4.0, repeat: true, next: 0.0 },
            toasts: Vec::new(),
            commands: VecDeque::new(),
            new_dialogs: Vec::new(),
            run: None,
            run_error: None,
            file_request: None,
            recovery: Recovery::default(),
            window_bar: WindowBar::native(),
            graphics: String::new(),
            quit: false,
            show_browser: true,
            show_inspector: true,
            show_bottom: false,
            bottom_tab: BottomTab::default(),
        }
    }

    /// Once per frame, before anything is drawn.
    pub fn update(&mut self) {
        self.poll_run();
        self.advance_playback();
        self.sync_scene();
        let now = self.ctx.input(|i| i.time);
        self.recovery.tick(now, self.prefs.autosave_minutes, &self.doc);
        self.toasts.retain(|t| t.until > now);
        if let Some(next) = self.toasts.iter().map(|t| t.until - now).reduce(f64::min) {
            self.ctx.request_repaint_after(Duration::from_secs_f64(next.max(0.05)));
        }
    }

    /// Rebuilds the drawing after an edit.
    pub fn sync_scene(&mut self) {
        if self.scene_revision != self.doc.revision() {
            self.scene = Scene::build(self.doc.model());
            self.scene_revision = self.doc.revision();
        }
        self.symbology.update(&self.doc, &self.scene);
        self.surface.update(&self.ctx, &self.doc);
        if self.prefs.show_contours && self.symbology.nodes.field != Field::None {
            self.contours.update(&self.scene, self.scene_revision, self.symbology.nodes.field);
        }
        self.backdrop.update(&self.ctx, &self.doc);
    }

    /// Shows another project and forgets everything about the previous one.
    pub fn set_document(&mut self, doc: Document) {
        self.run = None;
        self.run_error = None;
        self.highlight = None;
        self.pick = None;
        self.outline = None;
        self.surface = Surface::default();
        self.contours = Contours::default();
        self.draft.clear();
        self.tool = Tool::Select;
        self.playback.playing = false;
        self.symbology = Symbology::default();
        self.scene_revision = 0;
        self.doc = doc;
        self.fit_requested = true;
        let issues = self.doc.issues.len();
        if issues > 0 {
            self.toast(Severity::Warning, format!("{issues} lines of the file could not be used. See Report."));
            self.show_bottom = true;
            self.bottom_tab = BottomTab::Report;
        }
    }

    pub fn toast(&mut self, severity: Severity, text: impl Into<String>) {
        let seconds = if severity >= Severity::Caution { 9.0 } else { 4.5 };
        let (text, until) = (text.into(), self.ctx.input(|i| i.time) + seconds);
        self.toasts.retain(|t| t.text != text);
        self.toasts.push(Toast { severity, text, until });
        self.ctx.request_repaint();
    }

    pub fn send(&mut self, c: Command) {
        self.commands.push_back(c);
        self.ctx.request_repaint();
    }

    /// Opens a dialog; one that is already open stays and comes to the front.
    pub fn open(&mut self, d: impl DialogView + 'static) {
        self.new_dialogs.push(Box::new(d));
        self.ctx.request_repaint();
    }

    /// Asks for an element on the map; the open dialogs are hidden until it is chosen.
    pub fn ask_element(&mut self, key: &'static str, prompt: impl Into<String>, accepts: fn(Kind) -> bool) {
        self.pick = Some(Pick { prompt: prompt.into(), accepts, key, result: None });
        self.ctx.request_repaint();
    }

    /// A dialog waits for something on the map.
    pub fn is_picking(&self) -> bool {
        self.tool == Tool::Outline || self.pick.as_ref().is_some_and(|p| p.result.is_none())
    }

    /// The element chosen for `key`, once.
    pub fn take_pick(&mut self, key: &str) -> Option<Element> {
        self.pick.take_if(|p| p.key == key && p.result.is_some())?.result
    }

    pub fn set_tool(&mut self, tool: Tool) {
        self.tool = tool;
        self.draft.clear();
    }

    pub fn zoom_to(&mut self, e: &Element) {
        if let Some(b) = self.scene.extent(e) {
            let free = self.free_map();
            self.view.fit_in(free, b, free.width().min(free.height()) * 0.3);
        }
    }

    pub fn take_file(&mut self, dialog: &str) -> Option<std::path::PathBuf> {
        self.chosen_file.take_if(|f| f.0 == dialog).map(|f| f.1)
    }

    pub fn zoom_to_all(&mut self, elements: &[Element]) {
        if let Some(b) = crate::canvas::extent_of(self, elements) {
            let free = self.free_map();
            self.view.fit_in(free, b, 60.0);
        }
    }

    /// The map without the part that an open dialog covers, as far as enough of it is left.
    fn free_map(&self) -> egui::Rect {
        let all = self.view.rect;
        let Some(d) = openbridge_egui::dialog_rect(&self.ctx) else { return all };
        let (mut left, mut right) = (all, all);
        left.max.x = all.max.x.min(d.min.x);
        right.min.x = all.min.x.max(d.max.x);
        let best = if left.width() >= right.width() { left } else { right };
        if best.width() >= 160.0 { best } else { all }
    }

    /// Selects an element and brings it into view when it is outside.
    pub fn reveal(&mut self, e: Element) {
        let free = self.free_map();
        if let Some(b) = self.scene.extent(&e)
            && !free.contains(self.view.to_screen(b.center()))
        {
            self.view.center = b.center();
            self.view.pan(free.center() - self.view.rect.center());
        }
        self.doc.select_only(e);
        self.show_inspector = true;
    }

    /// Length of a drawn line in the model's length unit: over ground when the coordinate system
    /// is known, else in drawing units.
    pub fn drawn_length(&self, points: &[Point2]) -> f64 {
        match self.doc.crs() {
            Some(crs) => ground_length(&crs, points) / self.meters_per_length(),
            None => polyline_length(points),
        }
    }

    pub fn meters_per_length(&self) -> f64 {
        match self.doc.model() {
            Model::Epanet(m) => m.hydraulics.flow_units.meters_per_length(),
            Model::Swmm(m) => m.options.flow_units.meters_per_length(),
        }
    }

    pub fn length_label(&self) -> &'static str {
        if self.doc.model().is_si() { "m" } else { "ft" }
    }

    // --- Simulation ----------------------------------------------------------------------

    pub fn start_run(&mut self) {
        if self.run.is_some() {
            return;
        }
        let model = self.doc.model().clone();
        let base = self.doc.base_dir().map(Path::to_owned);
        let input = model.clone();
        let title = format!("Running {}", model.engine_name());
        let task = Task::spawn(&self.ctx, title, move |job| match &input {
            Model::Epanet(m) => EpanetEngine::run_job(m, job).map(|r| Results::Epanet(Arc::new(r))),
            Model::Swmm(m) => SwmmEngine::run_job(m, base.as_deref(), job).map(|r| Results::Swmm(Arc::new(r))),
        });
        self.run = Some((task, model));
    }

    pub fn running(&self) -> Option<&Task<RunOutput>> {
        self.run.as_ref().map(|(t, _)| t)
    }

    fn poll_run(&mut self) {
        let Some((task, _)) = &mut self.run else { return };
        let Some(out) = task.poll() else {
            // Progress has no wake-up of its own.
            self.ctx.request_repaint_after(Duration::from_millis(100));
            return;
        };
        let Some((_, model)) = self.run.take() else { return };
        self.run_error = None;
        match out {
            Ok(Ok(results)) => {
                let warnings = results.warnings().len();
                let first = self.doc.results().is_none();
                self.doc.set_results(results, model);
                if first {
                    self.symbology.set_defaults(&self.doc);
                }
                match warnings {
                    0 => self.toast(Severity::Ok, "Simulation finished"),
                    1 => self.toast(Severity::Caution, "Simulation finished with 1 warning. See Report."),
                    n => self.toast(Severity::Caution, format!("Simulation finished with {n} warnings. See Report.")),
                }
            }
            Ok(Err(e)) if e.is_cancelled() => self.toast(Severity::Info, "Simulation cancelled"),
            Ok(Err(e)) => self.fail_run(e),
            Err(message) => self.fail_run(SimulationError::new(0, message)),
        }
    }

    fn fail_run(&mut self, e: SimulationError) {
        self.toast(Severity::Alarm, format!("Simulation failed: {}", e.message.lines().next().unwrap_or("unknown error")));
        self.run_error = Some(e);
        self.show_bottom = true;
        self.bottom_tab = BottomTab::Report;
    }

    // --- Playback ------------------------------------------------------------------------

    pub fn periods(&self) -> usize {
        self.doc.results().map_or(0, Results::periods)
    }

    pub fn step_period(&mut self, by: isize) {
        let last = self.periods().saturating_sub(1);
        self.doc.period = self.doc.period.saturating_add_signed(by).min(last);
    }

    fn advance_playback(&mut self) {
        let n = self.periods();
        if !self.playback.playing || n < 2 {
            self.playback.playing = false;
            return;
        }
        let now = self.ctx.input(|i| i.time);
        let step = 1.0 / f64::from(self.playback.speed.max(0.1));
        if now >= self.playback.next {
            self.playback.next = now + step;
            if self.doc.period + 1 < n {
                self.doc.period += 1;
            } else if self.playback.repeat {
                self.doc.period = 0;
            } else {
                self.playback.playing = false;
            }
        }
        self.ctx.request_repaint_after(Duration::from_secs_f64((self.playback.next - now).max(0.0)));
    }
}

/// Ground length in metres.
pub fn ground_length(crs: &Crs, points: &[Point2]) -> f64 {
    points.windows(2).map(|w| crs.distance_m(w[0], w[1])).sum()
}
