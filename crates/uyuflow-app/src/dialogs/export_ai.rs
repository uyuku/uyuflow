use std::path::Path;
use std::sync::Arc;

use egui::{Context, TextEdit};
use openbridge_egui::{Button, Dialog, DialogAction, Icon, Severity, message, progress, section, switch};
use uyuflow_core::analysis::review::{self, ReviewOptions, review_epanet, review_swmm};
use uyuflow_core::export::ai_package::{
    self, AiPackage, AiPackageOptions, DesignChange, ReviewFinding, Simulation,
};
use uyuflow_core::util::write_atomic;

use super::DialogView;
use crate::document::Model;
use crate::files::Filters;
use crate::state::State;
use crate::task::Task;

const FILES: Filters = &[("Zip file", &["zip"])];
const TITLE: &str = "Export AI package";

type Written = Result<(String, AiPackage), String>;

/// Packs the project so that an AI assistant can work on it.
pub struct ExportAi {
    o: AiPackageOptions,
    task: Option<Task<Written>>,
    done: Option<Written>,
}

impl ExportAi {
    pub fn new(s: &State) -> Self {
        let o = AiPackageOptions { project: s.doc.file_stem(), ..Default::default() };
        Self { o, task: None, done: None }
    }

    fn start(&mut self, s: &State, path: &Path) {
        let mut o = self.o.clone();
        let current = !s.doc.results_outdated();
        o.period = s.doc.results().filter(|_| current).map(|_| s.doc.period);
        let now = crate::prefs::now();
        o.timestamp = format!("{} {:02}:{:02}", now.date(), now.hour(), now.minute());
        let (model, path) = (s.doc.model().clone(), path.to_owned());
        let net = s.doc.epanet_results().filter(|_| current).cloned();
        let sewer = s.doc.swmm_results().filter(|_| current).cloned();
        let failed = s.run_error.clone();
        let changes: Option<Arc<Vec<DesignChange>>> = s.doc.design_log.clone();
        self.done = None;
        self.task = Some(Task::spawn(&s.ctx, "Packing the project", move |job| {
            let options = ReviewOptions::default();
            let changes = changes.as_ref().map(|c| c.as_slice());
            let packed = match &model {
                Model::Epanet(m) => {
                    let findings = findings(&review_epanet(m, net.as_deref(), &options));
                    let run = simulation(net.as_deref(), failed.as_ref());
                    ai_package::package_epanet(m, run, Some(&findings), changes, &o, job)
                }
                Model::Swmm(m) => {
                    let findings = findings(&review_swmm(m, sewer.as_deref(), &options));
                    let run = simulation(sewer.as_deref(), failed.as_ref());
                    ai_package::package_swmm(m, run, Some(&findings), changes, &o, job)
                }
            };
            let packed = packed.map_err(|e| e.to_string())?;
            write_atomic(&path, &packed.zip).map_err(|e| e.to_string())?;
            Ok((path.file_name().unwrap_or_default().to_string_lossy().into_owned(), packed))
        }));
    }
}

fn simulation<'a, R>(results: Option<&'a R>, failed: Option<&'a uyuflow_core::epanet::results::SimulationError>) -> Simulation<'a, R> {
    match (results, failed) {
        (Some(r), _) => Simulation::Done(r),
        (None, Some(e)) => Simulation::Failed(e),
        (None, None) => Simulation::NotRun,
    }
}

fn findings(r: &review::Report) -> Vec<ReviewFinding> {
    use ai_package::Severity as S;
    let one = |f: &review::Finding| ReviewFinding {
        severity: match f.rule.severity() {
            review::Severity::Error => S::Error,
            review::Severity::Warning => S::Warning,
            review::Severity::Info => S::Info,
        },
        elements: f.elements.iter().map(|e| e.label()).collect(),
        text: if f.suggestion.is_empty() { f.message.clone() } else { format!("{} {}", f.message, f.suggestion) },
    };
    r.findings.iter().map(one).collect()
}

impl DialogView for ExportAi {
    fn name(&self) -> &'static str {
        TITLE
    }

    fn show(&mut self, ctx: &Context, s: &mut State) -> bool {
        if let Some(path) = s.take_file(TITLE) {
            self.start(s, &path);
        }
        if let Some(r) = self.task.as_mut().and_then(Task::poll) {
            self.task = None;
            self.done = Some(r.and_then(|r| r));
        }
        let action = Dialog::new(TITLE, Icon::AI_STAR, [560.0, 560.0]).accept("Save as…", self.task.is_none()).stays_open().show(ctx, |ui| {
            ui.label("A zip file with the network, its results, the findings of the review and instructions for an AI assistant. \
                      Nothing is sent anywhere: you decide where to upload it.");
            section(ui, "Your question");
            let r = ui.add(TextEdit::multiline(&mut self.o.question).desired_rows(4).desired_width(f32::INFINITY)
                .hint_text("Empty: a general review of the design"));
            ui.ctx().accesskit_node_builder(r.id, |n| n.set_label("Your question"));
            section(ui, "Content");
            switch(ui, &mut self.o.diagnostics, "Findings of the network review");
            switch(ui, &mut self.o.elements, "Table of all elements with results");
            switch(ui, &mut self.o.report, "Report of the simulation");
            if s.doc.results().is_none() || s.doc.results_outdated() {
                message(ui, Severity::Caution, "There are no current results: run the simulation first to include them.");
            }
            if let Some(t) = &self.task {
                progress(ui, None, &t.title);
            }
            match &self.done {
                Some(Ok((file, p))) => {
                    message(ui, Severity::Ok, format!("Saved {file} with {} files", p.files.len()));
                    super::remarks(ui, &p.notes);
                    if ui.add(Button::new("Copy the instructions").icon(Icon::CONTENT_COPY)).clicked() {
                        ui.ctx().copy_text(p.prompt.clone());
                    }
                }
                Some(Err(e)) => _ = message(ui, Severity::Alarm, e.as_str()),
                None => {}
            }
        });
        match action {
            DialogAction::Accept => {
                let name = format!("{} AI package.zip", s.doc.file_stem());
                s.ask_save(TITLE, name, FILES, |s, path| s.chosen_file = Some((TITLE, path)));
                true
            }
            DialogAction::Close => false,
            DialogAction::None => true,
        }
    }
}
