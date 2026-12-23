use std::collections::HashSet;

use egui::{Context, RichText, Ui};
use openbridge_egui::{
    Button, Dialog, DialogAction, Icon, Severity, choice, message, palette, progress, property, segmented, semibold,
};
use uyuflow_core::analysis::review::{self, Fix, Finding, Report, ReviewOptions, Rule, review_epanet, review_swmm};

use super::DialogView;
use crate::command::Command;
use crate::document::Model;
use crate::element::Element;
use crate::fields;
use crate::state::{Highlight, State};
use crate::task::Task;

/// Findings of one rule listed before the rest is only counted.
const SHOWN: usize = 100;

/// Checks the network and leads to each finding on the map.
pub struct Review {
    options: ReviewOptions,
    only: Option<review::Severity>,
    category: Option<review::Category>,
    report: Option<Report>,
    /// Model and results the report belongs to.
    checked: (u64, bool),
    task: Option<Task<Report>>,
    problem: Option<String>,
    /// What the last corrections did.
    changes: Vec<String>,
}

fn severity(s: review::Severity) -> Severity {
    match s {
        review::Severity::Error => Severity::Alarm,
        review::Severity::Warning => Severity::Caution,
        review::Severity::Info => Severity::Info,
    }
}

pub fn element(e: &review::Element) -> Option<Element> {
    match e {
        review::Element::Net(r) => Some(r.into()),
        review::Element::Sewer(r) => Some(r.into()),
        review::Element::Item(..) => None,
    }
}

/// Everything the findings point at, for the map.
fn highlight<'a>(title: String, sev: Severity, findings: impl Iterator<Item = &'a Finding>) -> Highlight {
    let (mut nodes, mut links) = (HashSet::new(), HashSet::new());
    for e in findings.flat_map(|f| &f.elements).filter_map(element) {
        if e.kind.is_link() {
            links.insert(e.id);
        } else {
            nodes.insert(e.id);
        }
    }
    Highlight { title, severity: sev, nodes, links }
}

enum Do {
    Show(Vec<Element>, Highlight),
    Fix(Vec<Fix>, Rule),
}

impl Review {
    pub fn new(s: &State) -> Self {
        let mut d = Self {
            options: ReviewOptions::default(),
            only: None,
            category: None,
            report: None,
            checked: (0, false),
            task: None,
            problem: None,
            changes: Vec::new(),
        };
        d.start(s);
        d
    }

    fn state(s: &State) -> (u64, bool) {
        (s.doc.revision(), s.doc.results().is_some() && !s.doc.results_outdated())
    }

    fn start(&mut self, s: &State) {
        self.checked = Self::state(s);
        let (options, model) = (self.options.clone(), s.doc.model().clone());
        let current = self.checked.1;
        let (net, sewer) = (s.doc.epanet_results().filter(|_| current).cloned(), s.doc.swmm_results().filter(|_| current).cloned());
        self.task = Some(Task::spawn(&s.ctx, "Checking the network", move |_| match &model {
            Model::Epanet(m) => review_epanet(m, net.as_deref(), &options),
            Model::Swmm(m) => review_swmm(m, sewer.as_deref(), &options),
        }));
    }

    fn apply(&mut self, s: &mut State, fixes: &[Fix], rule: Rule) {
        let mut done = Vec::new();
        let mut model = s.doc.model().clone();
        self.problem = None;
        for f in fixes {
            let r = match &mut model {
                Model::Epanet(m) => f.apply_epanet(std::sync::Arc::make_mut(m)),
                Model::Swmm(m) => f.apply_swmm(std::sync::Arc::make_mut(m)),
            };
            match r {
                Ok(text) => done.push(text),
                Err(e) => self.problem = Some(e),
            }
        }
        if !done.is_empty() {
            s.doc.replace_model(&format!("Correct: {}", rule.title().to_lowercase()), model);
            self.changes = done;
            self.start(s);
        }
    }

    fn options(&mut self, ui: &mut Ui) {
        egui::CollapsingHeader::new("Tolerances").id_salt("review-options").show(ui, |ui| {
            let o = &mut self.options;
            let mut pct = o.length_tolerance * 100.0;
            property(ui, "Length may differ from drawing by", |ui| {
                if fields::number(ui, "length", &mut pct, "%", 0.0..=1000.0) {
                    o.length_tolerance = pct / 100.0;
                }
            });
            property(ui, "Nodes are the same within", |ui| fields::number(ui, "snap", &mut o.snap_distance, "m", 0.0..=100.0));
            property(ui, "Links are short below", |ui| fields::number(ui, "short", &mut o.short_link, "m", 0.0..=1000.0));
        });
    }

    fn findings(&self, ui: &mut Ui, r: &Report) -> Option<Do> {
        let mut action = None;
        let p = palette(ui.ctx());
        let mut any = false;
        for (rule, count) in r.by_rule() {
            if self.only.is_some_and(|o| o != rule.severity()) || self.category.is_some_and(|c| c != rule.category()) {
                continue;
            }
            any = true;
            let sev = severity(rule.severity());
            let list: Vec<&Finding> = r.findings.iter().filter(|f| f.rule == rule).collect();
            let id = ui.make_persistent_id(("review", rule.code()));
            let header = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, count <= 3);
            header
                .show_header(ui, |ui| {
                    ui.add(sev.icon().image(18.0, sev.color(p)));
                    ui.label(semibold(rule.title()));
                    ui.label(RichText::new(if count == 1 { rule.code().to_owned() } else { format!("{} · {count}", rule.code()) }).color(p.element_neutral));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let mapped = list.iter().any(|f| f.elements.iter().any(|e| element(e).is_some()));
                        if count > 1 && mapped && ui.add(Button::flat("Show all")).clicked() {
                            let elements = list.iter().flat_map(|f| &f.elements).filter_map(element).collect();
                            action = Some(Do::Show(elements, highlight(rule.title().into(), sev, list.iter().copied())));
                        }
                        let fixes: Vec<Fix> = list.iter().filter_map(|f| f.fix.clone()).collect();
                        if fixes.len() > 1 && ui.add(Button::flat(format!("Correct {}", fixes.len()))).on_hover_text("One undo step").clicked() {
                            action = Some(Do::Fix(fixes, rule));
                        }
                    });
                })
                .body(|ui| {
                    for f in list.iter().take(SHOWN) {
                        if let Some(a) = finding(ui, f, sev) {
                            action = Some(a);
                        }
                    }
                    if count > SHOWN {
                        ui.label(format!("{} more are in the exported list.", count - SHOWN));
                    }
                });
        }
        if !any {
            let text = if r.findings.is_empty() { "No findings: everything that was checked is in order." } else { "No findings of this kind." };
            message(ui, Severity::Ok, text);
        }
        if !r.not_checked.is_empty() && self.only.is_none() {
            ui.add_space(6.0);
            egui::CollapsingHeader::new(format!("Not checked ({})", r.not_checked.len())).id_salt("review-skipped").show(ui, |ui| {
                for n in &r.not_checked {
                    ui.add(egui::Label::new(format!("{}: {}", n.topic, n.reason)).wrap());
                }
            });
        }
        action
    }
}

fn finding(ui: &mut Ui, f: &Finding, sev: Severity) -> Option<Do> {
    let p = palette(ui.ctx());
    let mut action = None;
    ui.add(egui::Label::new(&f.message).wrap());
    if !f.suggestion.is_empty() {
        ui.add(egui::Label::new(RichText::new(&f.suggestion).color(p.element_neutral)).wrap());
    }
    if let Some(l) = &f.limit {
        let text = format!("{}: {} {} ({})", l.name, uyuflow_core::util::fmt_trim(l.value, 4), l.unit, l.source);
        ui.add(egui::Label::new(RichText::new(text).small().color(p.element_neutral)).wrap());
    }
    let elements: Vec<Element> = f.elements.iter().filter_map(element).collect();
    ui.horizontal_wrapped(|ui| {
        for e in elements.iter().take(6) {
            if ui.link(e.title()).clicked() {
                let h = highlight(f.rule.title().into(), sev, std::iter::once(f));
                action = Some(Do::Show(vec![e.clone()], h));
            }
        }
        if elements.len() > 6 && ui.link(format!("and {} more", elements.len() - 6)).clicked() {
            action = Some(Do::Show(elements.clone(), highlight(f.rule.title().into(), sev, std::iter::once(f))));
        }
        if let Some(x) = &f.fix
            && ui.add(Button::new("Correct").icon(Icon::CHECK)).on_hover_text(x.describe()).clicked()
        {
            action = Some(Do::Fix(vec![x.clone()], f.rule));
        }
    });
    ui.add_space(6.0);
    action
}

impl DialogView for Review {
    fn name(&self) -> &'static str {
        "Network review"
    }

    fn show(&mut self, ctx: &Context, s: &mut State) -> bool {
        if let Some(r) = self.task.as_mut().and_then(Task::poll) {
            self.task = None;
            match r {
                Ok(r) => self.report = Some(r),
                Err(e) => self.problem = Some(e),
            }
        }
        let stale = self.task.is_none() && self.checked != Self::state(s);
        let mut action = None;
        let mut export = false;
        let has_report = self.report.is_some();
        let result = Dialog::new(self.name(), Icon::DIAGNOSTIC, [660.0, 700.0])
            .accept("Check again", self.task.is_none())
            .stays_open()
            .beside()
            .show_with_footer(
                ctx,
                |ui| {
                    if let Some(t) = &self.task {
                        progress(ui, None, &t.title);
                    }
                    if let Some(e) = &self.problem {
                        message(ui, Severity::Alarm, e.as_str());
                    }
                    if !self.changes.is_empty() {
                        let more = if self.changes.len() > 4 { format!(" and {} more", self.changes.len() - 4) } else { String::new() };
                        let first: Vec<&str> = self.changes.iter().take(4).map(String::as_str).collect();
                        let undo_key = if cfg!(target_os = "macos") { "Cmd+Z" } else { "Ctrl+Z" };
                        message(ui, Severity::Ok, format!("{}{more}. Undo with {undo_key}.", first.join(" ")));
                    }
                    if stale {
                        message(ui, Severity::Caution, "The network or its results have changed since this check.");
                    }
                    self.options(ui);
                    let Some(r) = &self.report else { return };
                    ui.label(semibold(r.summary()));
                    if !self.checked.1 {
                        ui.horizontal_wrapped(|ui| {
                            ui.label("Pressures, velocities and flooding are only checked with current results.");
                            if ui.add_enabled(Command::Run.is_enabled(s), Button::flat("Run simulation")).clicked() {
                                s.send(Command::Run);
                            }
                        });
                    }
                    ui.horizontal_wrapped(|ui| {
                        let names: Vec<(Option<review::Severity>, String)> = std::iter::once((None, "All".to_owned()))
                            .chain([review::Severity::Error, review::Severity::Warning, review::Severity::Info].map(|x| {
                                let name = match x {
                                    review::Severity::Error => "Errors",
                                    review::Severity::Warning => "Warnings",
                                    review::Severity::Info => "Notes",
                                };
                                (Some(x), format!("{name} {}", r.count(x)))
                            }))
                            .collect();
                        let options: Vec<_> = names.iter().map(|(v, n)| (*v, n.as_str())).collect();
                        segmented(ui, &mut self.only, &options);
                        ui.scope(|ui| {
                            ui.set_max_width(200.0);
                            let all = std::iter::once(None).chain(review::Category::ALL.iter().copied().map(Some));
                            choice(ui, "category", &mut self.category, all, |c| c.map_or("All topics".into(), |c| c.to_string()));
                        });
                    });
                    ui.add_space(4.0);
                    action = self.findings(ui, r);
                },
                |ui| {
                    export = ui.add_enabled(has_report, Button::new("Export…").icon(Icon::REPORT)).clicked();
                },
            );
        if let Some((csv, md)) = self.report.as_ref().filter(|_| export).map(|r| (r.to_csv(), r.to_markdown())) {
            let name = format!("{} review.csv", s.doc.file_stem());
            s.save_report("Export review", name, csv, md);
        }
        match action {
            Some(Do::Show(elements, h)) => {
                s.highlight = Some(h);
                match &elements[..] {
                    [one] => s.reveal(one.clone()),
                    many => s.zoom_to_all(many),
                }
            }
            Some(Do::Fix(fixes, rule)) => self.apply(s, &fixes, rule),
            None => {}
        }
        match result {
            DialogAction::Accept => {
                self.changes.clear();
                self.problem = None;
                self.start(s);
            }
            DialogAction::Close => return false,
            DialogAction::None => {}
        }
        true
    }
}
