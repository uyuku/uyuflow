use egui::{Context, RichText, Ui};
use openbridge_egui::{
    Button, Dialog, DialogAction, Icon, Severity, message, palette, progress, property, section, segmented, semibold,
};
use uyuflow_core::analysis::fire_flow::{
    FireFlowCriteria, FireFlowNode, FireFlowOptions, FireFlowReport, Limit, Verdict, analyze, peak_time,
};
use uyuflow_core::analysis::standards::Criterion;
use uyuflow_core::epanet::model::EpanetModel;

use super::DialogView;
use super::list::list;
use crate::canvas::draw::short;
use crate::element::{Element, Kind};
use crate::fields;
use crate::state::{Highlight, State};
use crate::task::Task;

/// A criterion as entered, with the origin of an unchanged value.
#[derive(Default)]
struct Entry {
    value: Option<f64>,
    standard: Option<Limit>,
}

impl Entry {
    fn of(m: &EpanetModel, c: Criterion) -> Self {
        let standard = Limit::from_design(m, c);
        Self { value: standard.as_ref().map(|l| shown(l.value)), standard }
    }

    fn row(&mut self, ui: &mut Ui, label: &str, hint: &str, unit: &str) {
        let note = match (&self.standard, self.value) {
            (Some(l), Some(v)) if v == shown(l.value) => l.source.to_string(),
            (_, Some(_)) => "Entered here".into(),
            _ => String::new(),
        };
        property(ui, label, |ui| {
            ui.horizontal(|ui| {
                ui.scope(|ui| {
                    ui.set_max_width(180.0);
                    fields::optional(ui, ("fire", label), &mut self.value, hint, unit, 0.0..=1e7);
                });
                ui.add(egui::Label::new(RichText::new(note).small().color(palette(ui.ctx()).element_neutral)).truncate());
            })
        });
    }

    fn limit(&self) -> Option<Limit> {
        let v = self.value?;
        match &self.standard {
            Some(l) if shown(l.value) == v => Some(l.clone()),
            _ => Some(Limit::engineer(v, "")),
        }
    }
}

/// A converted limit as people write it. The unrounded one is used as long as it is not changed.
pub fn shown(v: f64) -> f64 {
    format!("{v:.3e}").parse().unwrap_or(v)
}

#[derive(Clone, Copy, PartialEq)]
enum Nodes {
    All,
    Selected,
}

/// Tests how much water each junction can deliver for fire fighting.
pub struct FireFlow {
    flow: Entry,
    duration: Entry,
    residual: Entry,
    network: Entry,
    velocity: Entry,
    /// Hours after the start.
    time_h: f64,
    peak_h: f64,
    nodes: Nodes,
    selected: Vec<String>,
    task: Option<Task<Result<FireFlowReport, String>>>,
    report: Option<Result<FireFlowReport, String>>,
    only_failed: bool,
    /// Row whose details are shown.
    chosen: Option<String>,
}

impl FireFlow {
    pub fn new(s: &State) -> Self {
        let model = s.doc.epanet().cloned().unwrap_or_default();
        let m = &*model;
        let selected: Vec<String> =
            s.doc.selection.iter().filter(|e| e.kind == Kind::Junction).map(|e| e.id.clone()).collect();
        let peak_h = peak_time(m) as f64 / 3600.0;
        Self {
            flow: Entry::of(m, Criterion::FireFlow),
            duration: Entry::of(m, Criterion::FireDuration),
            residual: Entry::of(m, Criterion::FirePressure),
            network: Entry::default(),
            velocity: Entry::default(),
            time_h: peak_h,
            peak_h,
            nodes: if selected.is_empty() { Nodes::All } else { Nodes::Selected },
            selected,
            task: None,
            report: None,
            only_failed: false,
            chosen: None,
        }
    }

    fn criteria(&self) -> Option<FireFlowCriteria> {
        Some(FireFlowCriteria {
            required_flow: self.flow.limit().filter(|l| l.value > 0.0)?,
            duration: self.duration.limit().filter(|l| l.value > 0.0),
            residual_pressure: self.residual.limit()?,
            network_pressure: self.network.limit(),
            max_velocity: self.velocity.limit().filter(|l| l.value > 0.0),
        })
    }

    fn start(&mut self, s: &State) {
        let (Some(m), Some(criteria)) = (s.doc.epanet().cloned(), self.criteria()) else { return };
        let nodes = if self.nodes == Nodes::All { Vec::new() } else { self.selected.clone() };
        let options = FireFlowOptions { criteria, time: (self.time_h * 3600.0).round() as i64, max_flow: None, threads: None };
        (self.report, self.chosen) = (None, None);
        self.task = Some(Task::spawn(&s.ctx, "Testing the junctions", move |job| {
            analyze(&m, &nodes, &options, job).map_err(|e| e.to_string())
        }));
    }

    fn form(&mut self, ui: &mut Ui, m: &EpanetModel) {
        let units = m.hydraulics.flow_units;
        let (flow, pressure) = (units.label(), m.hydraulics.pressure_unit().label());
        section(ui, "Requirements");
        self.flow.row(ui, "Fire flow", "needed", flow);
        self.duration.row(ui, "Duration", "one instant", "h");
        self.residual.row(ui, "Pressure at the fire", "needed", pressure);
        self.network.row(ui, "Pressure elsewhere", "above zero", pressure);
        self.velocity.row(ui, "Greatest velocity", "not judged", units.velocity_label());
        section(ui, "Test");
        property(ui, "Junctions", |ui| {
            let some = format!("Selected ({})", self.selected.len());
            let options = [(Nodes::All, "All"), (Nodes::Selected, some.as_str())];
            segmented(ui, &mut self.nodes, &options[..if self.selected.is_empty() { 1 } else { 2 }])
        });
        property(ui, "Fire starts at", |ui| {
            ui.horizontal(|ui| {
                ui.scope(|ui| {
                    ui.set_max_width(180.0);
                    fields::number(ui, "time", &mut self.time_h, "h", 0.0..=1e5);
                });
                if (self.time_h - self.peak_h).abs() < 1e-6 {
                    ui.label(RichText::new("Highest demand").small().color(palette(ui.ctx()).element_neutral));
                } else if ui.add(Button::flat("Use highest demand")).clicked() {
                    self.time_h = self.peak_h;
                }
            })
        });
    }

    fn results(&mut self, ui: &mut Ui, s: &mut State) {
        let r = match &self.report {
            Some(Ok(r)) => r,
            Some(Err(e)) => {
                message(ui, Severity::Alarm, e.as_str());
                return;
            }
            None => return,
        };
        let failed = r.count(Verdict::Fail);
        let open = r.count(Verdict::NotDetermined);
        let (sev, text) = match (failed, open) {
            (0, 0) => (Severity::Ok, format!("All {} junctions deliver the fire flow.", r.nodes.len())),
            (0, n) => (Severity::Caution, format!("No junction fails, but {n} could not be judged.")),
            (f, 0) => (Severity::Warning, format!("{f} of {} junctions do not deliver the fire flow.", r.nodes.len())),
            (f, n) => (Severity::Warning, format!("{f} of {} junctions do not deliver the fire flow; {n} could not be judged.", r.nodes.len())),
        };
        message(ui, sev, text);
        let mut show = false;
        ui.horizontal_wrapped(|ui| {
            segmented(ui, &mut self.only_failed, &[(false, "All"), (true, "Not passed")]);
            show = ui.add_enabled(failed + open > 0, Button::new("Show on the map")).clicked();
        });
        if show {
            let nodes = r.nodes.iter().filter(|n| n.verdict != Verdict::Pass).map(|n| n.node.clone()).collect();
            let title = "Junctions without the required fire flow".into();
            s.highlight = Some(Highlight { title, severity: Severity::Warning, nodes, links: Default::default() });
        }
        let rows: Vec<&FireFlowNode> = r.nodes.iter().filter(|n| !self.only_failed || n.verdict != Verdict::Pass).collect();
        let value = |v: Option<f64>| v.map_or_else(|| "–".into(), short);
        let (static_name, flow_name) = (format!("Before, {}", r.pressure_unit), format!("Available, {}", r.flow_unit));
        let cols = [
            ("Junction", 110.0, false),
            (static_name.as_str(), 100.0, true),
            (flow_name.as_str(), 120.0, true),
            ("  Result", 110.0, false),
            ("Limited by", 0.0, false),
        ];
        let clicked = list(ui, "fire", &cols, rows.len(), 260.0, |i, c| {
            let n = rows[i];
            match c {
                0 => n.node.clone(),
                1 => value(n.static_pressure),
                2 => value(n.available),
                3 => format!("  {}", n.verdict.label()),
                _ => n.limited_by.as_ref().map_or_else(|| n.notes.join(" "), |l| l.describe()),
            }
        });
        if let Some(i) = clicked {
            self.chosen = Some(rows[i].node.clone());
            s.reveal(Element::new(Kind::Junction, rows[i].node.clone()));
        }
        if let Some(n) = self.chosen.as_ref().and_then(|id| r.nodes.iter().find(|n| n.node == *id)) {
            details(ui, r, n);
        }
    }
}

/// What happens in the network while the required flow is taken at one junction.
fn details(ui: &mut Ui, r: &FireFlowReport, n: &FireFlowNode) {
    section(ui, &format!("Junction {}", n.node));
    if let Some(x) = &n.at_required {
        let (p, v) = (r.pressure_unit, r.velocity_unit);
        ui.label(format!("With {} {}: {} {p} at the junction", short(x.flow), r.flow_unit, short(x.pressure)));
        if let Some((id, low)) = &x.lowest_other {
            ui.label(format!("Lowest pressure elsewhere: {} {p} at {id}; {} junctions fall below their limit", short(*low), x.low_nodes));
        }
        if let Some((id, fast)) = &x.highest_velocity {
            ui.label(format!("Highest velocity: {} {v} in {id}", short(*fast)));
        }
        for (id, _) in &x.pump_limits {
            message(ui, Severity::Caution, format!("Pump {id} works outside its curve"));
        }
        if let Some(w) = &x.warning {
            message(ui, Severity::Caution, w.as_str());
        }
    }
    if let Some(d) = &n.sustained {
        let text = format!(
            "Over the whole duration: lowest pressure {} {} after {:.1} h",
            short(d.lowest_pressure), r.pressure_unit, d.at as f64 / 3600.0
        );
        message(ui, if d.ok { Severity::Ok } else { Severity::Warning }, text);
        if !d.empty_tanks.is_empty() {
            message(ui, Severity::Warning, format!("Tanks at their lowest level: {}", d.empty_tanks.join(", ")));
        }
    }
    for t in &n.notes {
        message(ui, Severity::Info, t.as_str());
    }
}

impl DialogView for FireFlow {
    fn name(&self) -> &'static str {
        "Fire flow"
    }

    fn show(&mut self, ctx: &Context, s: &mut State) -> bool {
        let Some(m) = s.doc.epanet().cloned() else { return false };
        if let Some(r) = self.task.as_mut().and_then(Task::poll) {
            let cancelled = self.task.take().is_some_and(|t| t.is_cancelled());
            if !cancelled {
                self.report = Some(r.and_then(|r| r));
            }
        }
        let ready = self.task.is_none() && self.criteria().is_some();
        let mut export = false;
        let done = matches!(self.report, Some(Ok(_)));
        let action = Dialog::new(self.name(), Icon::FIRE, [680.0, 720.0]).accept("Run test", ready).stays_open().beside().show_with_footer(
            ctx,
            |ui| {
                ui.add_enabled_ui(self.task.is_none(), |ui| self.form(ui, &m));
                if let Some(t) = &self.task {
                    progress(ui, t.progress(), &t.title);
                    if ui.add(Button::new("Stop")).clicked() {
                        t.cancel();
                    }
                }
                if self.report.is_some() {
                    ui.add_space(4.0);
                    ui.label(semibold("Result"));
                    self.results(ui, s);
                }
            },
            |ui| {
                export = ui.add_enabled(done, Button::new("Export CSV…")).clicked();
            },
        );
        if let Some(text) = self.report.as_ref().filter(|_| export).and_then(|r| r.as_ref().ok()).map(FireFlowReport::to_csv) {
            let name = format!("{} fire flow.csv", s.doc.file_stem());
            s.save_text("Export fire flow", name, &[("CSV table", &["csv"])], text);
        }
        match action {
            DialogAction::Accept => self.start(s),
            DialogAction::Close => return false,
            DialogAction::None => {}
        }
        true
    }
}
