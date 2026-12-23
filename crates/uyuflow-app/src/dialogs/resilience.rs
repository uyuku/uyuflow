use std::collections::BTreeSet;

use egui::{Context, RichText, Ui, pos2, vec2};
use openbridge_egui::{
    Button, Dialog, DialogAction, Icon, Severity, message, palette, progress, property, readout, section, switch, tabs,
};
use uyuflow_core::analysis::fire_flow::Limit;
use uyuflow_core::analysis::resilience::{
    BreakReport, Comparison, PressureDemand, Resilience as Index, break_scenarios, compare, resilience, single_pipe_breaks,
};
use uyuflow_core::analysis::trace::{Action, BreakAt, Isolation, IsolationOptions, isolate};
use uyuflow_core::epanet::model::EpanetModel;

use super::DialogView;
use super::fire_flow::shown;
use super::list::{list, rest};
use crate::canvas::draw::short;
use crate::element::{Element, Kind};
use crate::fields;
use crate::results::plot::{Axis, Dash, Pen, fixed, nice_range, nice_step, value_tip, step_decimals};
use crate::state::{Highlight, State};
use crate::task::Task;
use crate::trace::tracer;

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Supply,
    Breaks,
    ShutOff,
    Index,
}

enum Done {
    Supply(Box<Comparison>),
    Breaks(Box<BreakReport>),
}

/// How well the network copes with low pressure and with pipes out of service.
pub struct Resilience {
    tab: Tab,
    minimum: f64,
    required: Option<f64>,
    /// Origin of the proposed required pressure.
    standard: Option<Limit>,
    exponent: f64,
    task: Option<Task<Result<Done, String>>>,
    problem: Option<String>,
    supply: Option<Box<Comparison>>,
    breaks: Option<Box<BreakReport>>,
    only_selected: bool,
    broken: Option<Element>,
    valved: BTreeSet<String>,
    exclude_control_valves: bool,
}

impl Resilience {
    pub fn new(s: &State) -> Self {
        let known = s.doc.epanet().and_then(|m| PressureDemand::for_model(m).ok());
        Self {
            tab: Tab::Supply,
            minimum: known.as_ref().map_or(0.0, |p| shown(p.minimum)),
            required: known.as_ref().map(|p| shown(p.required.value)),
            standard: known.as_ref().map(|p| p.required.clone()),
            exponent: known.as_ref().map_or(0.5, |p| p.exponent),
            task: None,
            problem: None,
            supply: None,
            breaks: None,
            only_selected: false,
            broken: s.doc.single_selection().filter(|e| breakable(e.kind)).cloned(),
            valved: BTreeSet::new(),
            exclude_control_valves: false,
        }
    }

    fn demand(&self) -> Option<PressureDemand> {
        let v = self.required.filter(|v| *v > self.minimum)?;
        let required = match &self.standard {
            Some(l) if shown(l.value) == v => l.clone(),
            _ => Limit::engineer(v, ""),
        };
        Some(PressureDemand { minimum: self.minimum, required, exponent: self.exponent })
    }

    fn start(&mut self, s: &State) {
        let (Some(m), Some(p)) = (s.doc.epanet().cloned(), self.demand()) else { return };
        self.problem = None;
        self.task = Some(match self.tab {
            Tab::Breaks => {
                let chosen: Vec<Vec<String>> =
                    s.doc.selection.iter().filter(|e| e.kind == Kind::Pipe).map(|e| vec![e.id.clone()]).collect();
                let scenarios = if self.only_selected && !chosen.is_empty() { chosen } else { single_pipe_breaks(&m) };
                Task::spawn(&s.ctx, "Closing one pipe after the other", move |job| {
                    break_scenarios(&m, &p, &scenarios, None, job).map(|r| Done::Breaks(r.into())).map_err(|e| e.to_string())
                })
            }
            _ => Task::spawn(&s.ctx, "Simulating both demand models", move |job| {
                compare(&m, &p, job).map(|r| Done::Supply(r.into())).map_err(|e| e.to_string())
            }),
        });
    }

    fn pressures(&mut self, ui: &mut Ui, m: &EpanetModel) {
        let unit = m.hydraulics.pressure_unit().label();
        let index = self.tab == Tab::Index;
        if index {
            property(ui, "Required pressure", |ui| fields::optional(ui, "pda-full", &mut self.required, "needed", unit, 0.001..=1e4));
        } else {
            section(ui, "Delivery depends on pressure");
            property(ui, "Nothing below", |ui| fields::number(ui, "pda-min", &mut self.minimum, unit, 0.0..=1e4));
            property(ui, "Full demand from", |ui| fields::optional(ui, "pda-full", &mut self.required, "needed", unit, 0.001..=1e4));
            property(ui, "Exponent", |ui| fields::number(ui, "pda-exp", &mut self.exponent, "", 0.01..=5.0));
        }
        if let Some(l) = self.standard.as_ref().filter(|l| Some(shown(l.value)) == self.required) {
            ui.label(RichText::new(format!("Pressure for full demand: {}", l.source)).small().color(palette(ui.ctx()).element_neutral));
        } else if !index && self.required.is_some_and(|r| r <= self.minimum) {
            message(ui, Severity::Caution, "The pressure for full demand must be above the pressure without delivery.");
        }
    }

    fn supply(&mut self, ui: &mut Ui, s: &mut State) {
        let Some(c) = &self.supply else { return };
        let x = &c.pressure_driven;
        ui.horizontal(|ui| {
            readout(ui, "Demand delivered", &format!("{:.1}", x.satisfaction * 100.0), "%");
            ui.add_space(20.0);
            if let Some(d) = x.deficit_volume() {
                readout(ui, "Not delivered", &short(d), x.volume_unit);
            }
        });
        over_time(ui, &x.times, &[("Delivered share of the demand, %", x.system.iter().map(|v| v * 100.0).collect())]);
        let poor = c.deficient();
        if poor.is_empty() {
            message(ui, Severity::Ok, "Every junction gets its full demand at all times.");
        } else {
            let text = format!("Junctions without full supply: {}. A simulation with fixed demand does not show this.", poor.len());
            message(ui, Severity::Warning, text);
            let (fixed_name, real_name) = (format!("Lowest, fixed, {}", x.pressure_unit), format!("Lowest, real, {}", x.pressure_unit));
            let cols =
                [("Junction", 0.0, false), ("Delivered, %", 110.0, true), (fixed_name.as_str(), 150.0, true), (real_name.as_str(), 150.0, true)];
            let clicked = list(ui, "poor", &cols, poor.len(), 240.0, |i, c| {
                let (id, (a, b), share) = &poor[i];
                match c {
                    0 => (*id).to_owned(),
                    1 => format!("{:.1}", share * 100.0),
                    2 => short(*a),
                    _ => short(*b),
                }
            });
            if ui.add(Button::new("Show on the map")).clicked() {
                let nodes = poor.iter().map(|p| p.0.to_owned()).collect();
                let title = "Junctions without full supply".into();
                s.highlight = Some(Highlight { title, severity: Severity::Warning, nodes, links: Default::default() });
            }
            if let Some(i) = clicked {
                s.reveal(Element::new(Kind::Junction, poor[i].0));
            }
        }
        warnings(ui, &x.warnings);
    }

    fn breaks(&mut self, ui: &mut Ui, s: &mut State) {
        let selected = s.doc.selection.iter().filter(|e| e.kind == Kind::Pipe).count();
        if selected > 0 {
            switch(ui, &mut self.only_selected, &format!("Only the selected pipes ({selected})"));
        }
        let Some(r) = &self.breaks else {
            ui.label("Closes one pipe after the other for the whole simulation and compares the supply with the intact network.");
            return;
        };
        let ranked = r.ranked();
        let unit = r.intact.volume_unit;
        let missing = format!("Not delivered, {unit}");
        let cols = [
            ("Pipe out of service", 0.0, false),
            ("Loss of supply, %", 140.0, true),
            (missing.as_str(), 150.0, true),
            ("Junctions affected", 140.0, true),
        ];
        ui.label(format!("With all pipes in service {:.1} % of the demand is delivered.", r.intact.satisfaction * 100.0));
        let room = rest(ui);
        let clicked = list(ui, "breaks", &cols, ranked.len(), room, |i, c| {
            let x = ranked[i];
            match (&x.outcome, c) {
                (_, 0) => x.links.join(", "),
                (Err(_), 1) => "no solution".into(),
                (Err(_), _) => "–".into(),
                (Ok(o), 1) => format!("{:.2}", o.loss * 100.0),
                (Ok(o), 2) => o.deficit_volume.map_or_else(|| "–".into(), short),
                (Ok(o), _) => o.affected.len().to_string(),
            }
        });
        if let Some(x) = clicked.map(|i| ranked[i]) {
            let nodes = x.outcome.iter().flat_map(|o| &o.affected).map(|a| a.0.clone()).collect();
            let title = format!("Junctions with less water while {} is out of service", x.links.join(", "));
            s.highlight = Some(Highlight { title, severity: Severity::Warning, nodes, links: x.links.iter().cloned().collect() });
            s.reveal(Element::new(Kind::Pipe, x.links[0].clone()));
        }
    }

    fn shut_off(&mut self, ui: &mut Ui, s: &mut State, m: &EpanetModel) {
        section(ui, "Break");
        property(ui, "At", |ui| {
            ui.horizontal(|ui| {
                if ui.add(Button::new("Choose on the map…").icon(Icon::PIN)).clicked() {
                    s.ask_element("break", "Break: click the pipe or node", breakable);
                }
                ui.label(self.broken.as_ref().map_or_else(|| "nothing chosen".into(), Element::title));
            })
        });
        property(ui, "Control valves", |ui| {
            let mut tight = !self.exclude_control_valves;
            if switch(ui, &mut tight, "Can be closed tightly").changed() {
                self.exclude_control_valves = !tight;
            }
        });
        let pipes: Vec<String> = s.doc.selection.iter().filter(|e| e.kind == Kind::Pipe).map(|e| e.id.clone()).collect();
        property(ui, "Shut-off valves", |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(!pipes.is_empty(), Button::new(format!("Selected pipes have one ({})", pipes.len()))).clicked() {
                    self.valved.extend(pipes);
                }
                if ui.add(Button::flat("All pipes")).clicked() {
                    self.valved = m.pipes.iter().map(|p| p.id.clone()).collect();
                }
                if ui.add_enabled(!self.valved.is_empty(), Button::flat("None")).clicked() {
                    self.valved.clear();
                }
                ui.label(format!("{} known", self.valved.len()));
            })
        });
        let text = "EPANET files do not say where gate valves are. Mark the pipes that have one; without them only pumps and control \
                    valves can stop the water.";
        message(ui, Severity::Info, text);
        let Some(e) = self.broken.clone() else { return };
        let at = if e.kind.is_link() { BreakAt::Link(e.id.clone()) } else { BreakAt::Node(e.id.clone()) };
        let options = IsolationOptions { valved_pipes: self.valved.clone(), exclude_control_valves: self.exclude_control_valves };
        match tracer(s).and_then(|t| isolate(m, &t, &at, &options)) {
            Ok(plan) => shut_off_plan(ui, s, m, &e, &plan),
            Err(e) => _ = message(ui, Severity::Caution, e),
        }
    }

    fn index(&mut self, ui: &mut Ui, s: &mut State, m: &EpanetModel) {
        ui.label("Power left at the consumers compared with the power that could be lost: 1 is the best value, below 0 the required pressure is missed on balance.");
        let Some(required) = self.required else { return };
        let Some(r) = s.doc.epanet_results().filter(|_| !s.doc.results_outdated()) else {
            message(ui, Severity::Info, "The indices are computed from simulation results.");
            if ui.add(Button::new("Run simulation").icon(Icon::MEDIA_PLAY)).clicked() {
                s.send(crate::command::Command::Run);
            }
            return;
        };
        let list: Vec<Index> = match resilience(m, r, required) {
            Ok(l) => l,
            Err(e) => {
                message(ui, Severity::Caution, e);
                return;
            }
        };
        if let Some(now) = list.get(s.doc.period) {
            let value = |v: Option<f64>| v.map_or_else(|| "–".into(), |v| format!("{v:.3}"));
            ui.horizontal(|ui| {
                readout(ui, "Todini index", &value(now.todini), "");
                ui.add_space(20.0);
                readout(ui, "Network resilience", &value(now.network), "");
            });
            if let Some(n) = now.note {
                message(ui, Severity::Info, n);
            }
        }
        let times: Vec<i64> = list.iter().map(|i| i.time).collect();
        let column = |f: fn(&Index) -> Option<f64>| list.iter().map(|i| f(i).unwrap_or(f64::NAN)).collect();
        over_time(ui, &times, &[("Todini index", column(|i| i.todini)), ("Network resilience", column(|i| i.network))]);
    }
}

fn breakable(k: Kind) -> bool {
    k == Kind::Pipe || k == Kind::Junction
}

fn warnings(ui: &mut Ui, all: &[String]) {
    for w in all.iter().take(5) {
        message(ui, Severity::Caution, w.as_str());
    }
    if all.len() > 5 {
        ui.label(format!("{} more warnings", all.len() - 5));
    }
}

fn shut_off_plan(ui: &mut Ui, s: &mut State, m: &EpanetModel, at: &Element, plan: &Isolation) {
    section(ui, "Plan");
    if plan.actions.is_empty() && !plan.sources.is_empty() {
        message(ui, Severity::Warning, "Nothing between the break and the sources can be closed.");
    }
    for (id, what) in plan.actions.iter().filter(|a| a.1 != Action::None) {
        ui.horizontal(|ui| {
            ui.label(what.label());
            let kind = m.links().find(|l| l.id == id).map(|l| l.kind.into());
            if let Some(kind) = kind.filter(|_| ui.link(id).clicked()) {
                s.reveal(Element::new(kind, id.clone()));
            }
        });
    }
    if !plan.sources.is_empty() {
        message(ui, Severity::Warning, format!("Feeds the break until it is shut at the source: {}", plan.sources.join(", ")));
    }
    let cut: usize = plan.affected.iter().filter(|a| a.cut_off).count();
    let flow = m.hydraulics.flow_units.label();
    ui.label(format!(
        "Junctions without water: {}, of these outside the closed area: {cut}. Average demand: {} {flow}.",
        plan.affected.len(),
        short(plan.affected_demand)
    ));
    if ui.add(Button::new("Show on the map")).clicked() {
        let nodes = plan.nodes.iter().cloned().chain(plan.affected.iter().map(|a| a.id.clone())).collect();
        s.highlight = Some(Highlight {
            title: format!("Without water during the repair of {}", at.title()),
            severity: Severity::Warning,
            nodes,
            links: plan.links.iter().cloned().collect(),
        });
    }
}

/// Lines over the hours of the simulation, with the values below the pointer.
fn over_time(ui: &mut Ui, times: &[i64], lines: &[(&str, Vec<f64>)]) {
    let all = lines.iter().flat_map(|l| &l.1).copied();
    let Some((lo, hi)) = uyuflow_core::series::finite_range(all).filter(|_| times.len() > 1) else { return };
    let p = palette(ui.ctx());
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 190.0), egui::Sense::hover());
    let pen = Pen::new(ui, p.container_global);
    let plot = egui::Rect::from_min_max(rect.min + vec2(48.0, 24.0), rect.max - vec2(12.0, 36.0));
    let ((lo, hi), step) = nice_range((lo, hi), 4);
    let hours = |t: i64| t as f64 / 3600.0;
    let span = hours(times[times.len() - 1]);
    let (x, y) = (Axis::new((0.0, span), [plot.left(), plot.right()]), Axis::new((lo, hi), [plot.bottom(), plot.top()]));
    let x_step = nice_step(span, 8);
    pen.y_grid(plot, &y, step, |v| fixed(v, step_decimals(step)));
    pen.x_grid(plot, &x, x_step, |v| fixed(v, step_decimals(x_step)));
    pen.text(pos2(plot.center().x, rect.bottom() - 2.0), egui::Align2::CENTER_BOTTOM, "Hours", p.element_neutral);
    let mut at = pos2(plot.left(), rect.top() + 10.0);
    for (i, (name, values)) in lines.iter().enumerate() {
        if lines.len() > 1 {
            pen.segment(at, at + vec2(16.0, 0.0), 2.0, p.series[i]);
            at.x += 21.0;
        }
        at.x = pen.text(at, egui::Align2::LEFT_CENTER, *name, p.element_active).right() + 16.0;
        let mut run = Vec::new();
        for (t, v) in times.iter().zip(values) {
            if v.is_finite() {
                run.push(pos2(x.at(hours(*t)), y.at(*v)));
            } else {
                pen.line(&std::mem::take(&mut run), 2.0, p.series[i], Dash::Solid);
            }
        }
        pen.line(&run, 2.0, p.series[i], Dash::Solid);
    }
    if let Some(q) = r.hover_pos().filter(|q| plot.contains(*q)) {
        let t = x.value(q.x);
        let i = (0..times.len()).min_by(|a, b| (hours(times[*a]) - t).abs().total_cmp(&(hours(times[*b]) - t).abs())).unwrap_or(0);
        let at = x.at(hours(times[i]));
        pen.segment(pos2(at, plot.top()), pos2(at, plot.bottom()), 1.0, p.element_neutral);
        let rows: Vec<String> = lines.iter().map(|(n, v)| format!("{n}: {}", short(v[i]))).collect();
        value_tip(&r, format!("{:.2} h\n{}", hours(times[i]), rows.join("\n")));
    }
}

impl DialogView for Resilience {
    fn name(&self) -> &'static str {
        "Resilience"
    }

    fn show(&mut self, ctx: &Context, s: &mut State) -> bool {
        let Some(m) = s.doc.epanet().cloned() else { return false };
        if let Some(e) = s.take_pick("break") {
            self.broken = Some(e);
        }
        if let Some(r) = self.task.as_mut().and_then(Task::poll) {
            let cancelled = self.task.take().is_some_and(|t| t.is_cancelled());
            match r.and_then(|r| r) {
                _ if cancelled => {}
                Ok(Done::Supply(c)) => self.supply = Some(c),
                Ok(Done::Breaks(b)) => self.breaks = Some(b),
                Err(e) => self.problem = Some(e),
            }
        }
        let computed = matches!(self.tab, Tab::Supply | Tab::Breaks);
        let mut dialog = Dialog::new(self.name(), Icon::NETWORK_CUT, [720.0, 720.0]).beside();
        if computed {
            dialog = dialog.accept("Calculate", self.task.is_none() && self.demand().is_some()).stays_open();
        }
        let mut export = false;
        let table = match self.tab {
            Tab::Supply => self.supply.is_some(),
            Tab::Breaks => self.breaks.is_some(),
            _ => false,
        };
        let action = dialog.show_with_footer(
            ctx,
            |ui| {
                let all = [
                    (Tab::Supply, None, "Supply"),
                    (Tab::Breaks, None, "Pipe breaks"),
                    (Tab::ShutOff, None, "Shut-off plan"),
                    (Tab::Index, None, "Indices"),
                ];
                tabs(ui, &mut self.tab, &all);
                ui.add_space(4.0);
                if self.tab != Tab::ShutOff {
                    self.pressures(ui, &m);
                }
                if let Some(t) = self.task.as_ref().filter(|_| computed) {
                    progress(ui, t.progress(), &t.title);
                    if ui.add(Button::new("Stop")).clicked() {
                        t.cancel();
                    }
                }
                if let Some(e) = &self.problem {
                    message(ui, Severity::Alarm, e.as_str());
                }
                ui.add_space(4.0);
                match self.tab {
                    Tab::Supply => self.supply(ui, s),
                    Tab::Breaks => self.breaks(ui, s),
                    Tab::ShutOff => self.shut_off(ui, s, &m),
                    Tab::Index => self.index(ui, s, &m),
                }
            },
            |ui| {
                export = computed && ui.add_enabled(table, Button::new("Export CSV…")).clicked();
            },
        );
        let text = match self.tab {
            _ if !export => None,
            Tab::Supply => self.supply.as_ref().map(|c| ("supply", c.pressure_driven.to_csv())),
            Tab::Breaks => self.breaks.as_ref().map(|b| ("pipe breaks", b.to_csv())),
            _ => None,
        };
        if let Some((what, text)) = text {
            s.save_text("Export table", format!("{} {what}.csv", s.doc.file_stem()), &[("CSV table", &["csv"])], text);
        }
        match action {
            DialogAction::Accept => self.start(s),
            DialogAction::Close => return false,
            DialogAction::None => {}
        }
        true
    }
}
