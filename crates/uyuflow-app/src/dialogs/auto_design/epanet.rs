use std::collections::BTreeSet;
use std::sync::Arc;

use egui::{Context, Label, RichText, Ui};
use openbridge_egui::{
    Button, Dialog, DialogAction, Icon, Severity, choice, message, palette, progress, property, section, segmented, switch,
    tabs,
};
use uyuflow_core::design::epanet::{
    self as design, Assessment, Boost, Extreme, Fire, Options, Plan, PumpCurve, Reduce, Roughness, TankOptions,
};
use uyuflow_core::epanet::model::{CurveType, EpanetModel};

use super::{Compared, Pick, comparison, findings, number_or_dash, pick_rows, show_elements};
use crate::canvas::draw::short;
use crate::command::Command;
use crate::dialogs::DialogView;
use crate::document::Model;
use crate::element::Kind;
use crate::fields;
use crate::state::State;
use crate::task::Task;

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Summary,
    Changes,
    Zones,
    Basis,
}

/// Which junctions must be able to supply a fire.
#[derive(Clone, Copy, PartialEq)]
enum FireAt {
    Nowhere,
    Selected,
    Everywhere,
}

enum Done {
    Plan(Box<Plan>),
    /// The network with the selected changes only.
    Part(Box<(BTreeSet<usize>, EpanetModel, Assessment)>),
}

/// Sizes pipes, places pressure zones and pumps, and shows what would change.
pub struct WaterDesign {
    o: Options,
    boost: Boost,
    offered: bool,
    tank: TankOptions,
    with_tank: bool,
    fire: FireAt,
    selected_nodes: Vec<String>,
    selected_pipes: Vec<String>,
    keep_selected: bool,
    task: Option<Task<Result<Done, String>>>,
    problem: Option<String>,
    plan: Option<Box<Plan>>,
    chosen: BTreeSet<usize>,
    /// Checked network of a selection that leaves something out.
    part: Option<Box<(BTreeSet<usize>, EpanetModel, Assessment)>>,
    tab: Tab,
    revision: u64,
}

impl WaterDesign {
    pub fn new(s: &State) -> Self {
        let ids = |k: Kind| s.doc.selection.iter().filter(|e| e.kind == k).map(|e| e.id.clone()).collect::<Vec<_>>();
        Self {
            o: Options::default(),
            boost: Boost { curve: PumpCurve::DutyPoint, parallel: 1, standby: true, tank: None },
            offered: false,
            tank: TankOptions { depth: 4.0, site: None, fire_reserve: true },
            with_tank: false,
            fire: FireAt::Nowhere,
            selected_nodes: ids(Kind::Junction),
            selected_pipes: ids(Kind::Pipe),
            keep_selected: false,
            task: None,
            problem: None,
            plan: None,
            chosen: BTreeSet::new(),
            part: None,
            tab: Tab::Summary,
            revision: 0,
        }
    }

    fn options(&self, m: &EpanetModel) -> Options {
        let mut o = self.o.clone();
        if self.keep_selected {
            o.locked = self.selected_pipes.iter().cloned().collect();
        }
        if let Some(b) = &mut o.boost {
            *b = self.boost.clone();
            if self.offered {
                b.curve = PumpCurve::Offered(m.curves.iter().filter(|c| c.kind == CurveType::Pump).cloned().collect());
            }
            b.tank = self.with_tank.then(|| self.tank.clone());
        }
        let nodes = match self.fire {
            FireAt::Nowhere => Vec::new(),
            FireAt::Selected => self.selected_nodes.clone(),
            FireAt::Everywhere => m.junctions.iter().map(|j| j.id.clone()).collect(),
        };
        o.fire = (!nodes.is_empty()).then_some(Fire { nodes, criteria: None, time: None });
        o
    }

    fn start(&mut self, s: &State, m: &Arc<EpanetModel>) {
        let (m, o) = (m.clone(), self.options(m));
        self.revision = s.doc.revision();
        self.problem = None;
        self.task = Some(Task::spawn(&s.ctx, "Designing the network", move |job| {
            design::plan(&m, &o, job).map(|p| Done::Plan(p.into())).map_err(|e| e.to_string())
        }));
    }

    /// Simulates the network with the selected changes only.
    fn check(&mut self, s: &State, m: &Arc<EpanetModel>) {
        let Some(p) = &self.plan else { return };
        self.problem = None;
        match p.apply_selected(m, &self.chosen) {
            Ok(part) => {
                let (o, chosen) = (self.options(m), self.chosen.clone());
                self.task = Some(Task::spawn(&s.ctx, "Checking the selection", move |job| {
                    let a = design::evaluate(&part, &o, job).map_err(|e| e.to_string())?;
                    Ok(Done::Part(Box::new((chosen, part, a))))
                }));
            }
            Err(e) => self.problem = Some(e.to_string()),
        }
    }

    fn form(&mut self, ui: &mut Ui, s: &mut State, m: &EpanetModel) {
        section(ui, "Pipes");
        super::basis_link(ui, s);
        property(ui, "Roughness", |ui| {
            let all = [Roughness::Keep, Roughness::DesignBasis];
            choice(ui, "roughness", &mut self.o.roughness, all, |r| match r {
                Roughness::Keep => "Keep".into(),
                Roughness::DesignBasis => "From the material of the size".into(),
            })
        });
        if !self.selected_pipes.is_empty() {
            let text = format!("Keep the size of the selected pipes ({})", self.selected_pipes.len());
            switch(ui, &mut self.keep_selected, &text);
        }
        section(ui, "Pressure zones");
        let mut on = self.o.reduce.is_some();
        if switch(ui, &mut on, "Reducing valves where the pressure is too high").changed() {
            self.o.reduce = on.then(Reduce::default);
        }
        if let Some(r) = &mut self.o.reduce {
            property(ui, "Most valves per zone", |ui| {
                let mut n = r.max_feeds.map(|n| n as f64);
                if fields::optional(ui, "feeds", &mut n, "as needed", "", 1.0..=50.0) {
                    r.max_feeds = n.map(|n| n.round() as usize);
                }
            });
        }
        let mut on = self.o.boost.is_some();
        if switch(ui, &mut on, "Pumps where the pressure is too low").changed() {
            self.o.boost = on.then(|| self.boost.clone());
        }
        if on {
            self.pumps(ui, m);
        }
        section(ui, "Fire");
        property(ui, "Fire flow at", |ui| {
            let some = format!("Selected ({})", self.selected_nodes.len());
            let mut all = vec![(FireAt::Nowhere, "Not designed for")];
            if !self.selected_nodes.is_empty() {
                all.push((FireAt::Selected, some.as_str()));
            }
            all.push((FireAt::Everywhere, "All junctions"));
            segmented(ui, &mut self.fire, &all)
        });
        section(ui, "Water quality");
        switch(ui, &mut self.o.water_age, "Check the water age");
        property(ui, "Lowest disinfectant", |ui| {
            fields::optional(ui, "residual", &mut self.o.min_residual, "not checked", "mg/L", 0.0..=10.0)
        });
    }

    fn pumps(&mut self, ui: &mut Ui, m: &EpanetModel) {
        let n = m.curves.iter().filter(|c| c.kind == CurveType::Pump).count();
        property(ui, "Pump curve", |ui| {
            let own = format!("From the project ({n})");
            let mut all = vec![(false, "By duty point")];
            if n > 0 {
                all.push((true, own.as_str()));
            }
            segmented(ui, &mut self.offered, &all)
        });
        property(ui, "Pumps sharing the flow", |ui| {
            let mut v = self.boost.parallel as f64;
            if fields::number(ui, "parallel", &mut v, "", 1.0..=10.0) {
                self.boost.parallel = v.round() as usize;
            }
        });
        switch(ui, &mut self.boost.standby, "One more pump as standby");
        switch(ui, &mut self.with_tank, "Balancing tank in the zone");
        if self.with_tank {
            property(ui, "Water depth of the tank", |ui| fields::number(ui, "tank-depth", &mut self.tank.depth, "m", 0.5..=30.0));
            if self.fire != FireAt::Nowhere {
                switch(ui, &mut self.tank.fire_reserve, "Store the water for a fire");
            }
        }
    }

    fn result(&mut self, ui: &mut Ui, s: &mut State, m: &EpanetModel) {
        let Some(p) = &self.plan else { return };
        // Judges what would be applied, not what was planned, once a selection is checked.
        let part = self.part.as_ref().filter(|x| x.0 == self.chosen);
        let after = part.map_or(&p.after, |x| &x.2);
        let whole = self.chosen.len() == p.changes.len();
        if p.is_empty() {
            message(ui, Severity::Ok, "The network meets the design basis with its present sizes: nothing to change.");
        } else if !whole && part.is_none() {
            message(ui, Severity::Caution, "The selection is not checked yet. The figures below belong to the complete design.");
        } else if after.compliant() {
            message(ui, Severity::Ok, "Every limit that was checked holds.");
        } else {
            let n = after.problems.iter().filter(|x| x.violation).count();
            message(ui, Severity::Warning, format!("Limits that cannot be met: {n}. The summary has the reasons."));
        }
        let all = [
            (Tab::Summary, None, "Summary"),
            (Tab::Changes, None, "Changes"),
            (Tab::Zones, None, "Zones and pumps"),
            (Tab::Basis, None, "Basis"),
        ];
        tabs(ui, &mut self.tab, &all);
        ui.add_space(4.0);
        match self.tab {
            Tab::Summary => {
                comparison(ui, &figures(m, p.before.as_ref().ok(), after));
                if let Err(e) = &p.before {
                    message(ui, Severity::Info, format!("The present network cannot be simulated: {e}"));
                }
                let list = after.problems.iter().map(|x| (x.violation, &x.title, &x.message, &x.advice, &x.elements[..]));
                findings(ui, s, list);
                if !after.not_checked.is_empty() {
                    section(ui, "Not checked");
                    for n in &after.not_checked {
                        ui.add(Label::new(format!("{}: {}", n.topic, n.reason)).wrap());
                    }
                }
            }
            Tab::Changes => {
                let rows = p.changes.iter().map(|c| Pick {
                    group: &p.groups[c.group].title,
                    element: &c.element,
                    what: c.property,
                    old: &c.old,
                    new: &c.new,
                    reason: &c.reason,
                });
                let rows: Vec<Pick<'_>> = rows.collect();
                if let Some((i, on)) = pick_rows(ui, s, &rows, &self.chosen) {
                    p.select(&mut self.chosen, i, on);
                }
            }
            Tab::Zones => zones(ui, s, m, p),
            Tab::Basis => {
                for (c, v, source) in &p.limits {
                    property(ui, c.display_name(), |ui| {
                        ui.horizontal(|ui| {
                            ui.label(format!("{} {}", short(*v), c.unit()));
                            ui.label(RichText::new(source.to_string()).small().color(palette(ui.ctx()).element_neutral));
                        })
                    });
                }
                if !p.assumptions.is_empty() {
                    section(ui, "Assumptions");
                    for a in &p.assumptions {
                        ui.add(Label::new(format!("• {a}")).wrap());
                    }
                }
            }
        }
    }
}

fn zones(ui: &mut Ui, s: &mut State, m: &EpanetModel, p: &Plan) {
    let length = m.hydraulics.flow_units.length_label();
    if p.zones.is_empty() {
        ui.label("The design has no pressure zones.");
    }
    for z in &p.zones {
        section(ui, &z.title());
        property(ui, "Head", |ui| ui.label(format!("{} {length}", short(z.head))));
        property(ui, "Fed by", |ui| ui.add(Label::new(z.devices.join(", ")).wrap()));
        if !z.closed.is_empty() {
            property(ui, "Closed", |ui| ui.add(Label::new(z.closed.join(", ")).wrap()));
        }
        let nodes: Vec<String> = z.nodes.iter().filter(|n| m.node(n).is_some()).cloned().collect();
        property(ui, "Junctions", |ui| {
            ui.horizontal(|ui| {
                ui.label(z.nodes.len().to_string());
                if ui.add(Button::flat("Show on the map")).clicked() {
                    show_elements(s, z.title(), Severity::Info, nodes, Vec::new());
                }
            })
        });
    }
    if !p.pumps.is_empty() {
        section(ui, "Pumps");
        let flow = m.hydraulics.flow_units.label();
        let cols = [
            ("Pump", 120.0, false), ("Curve", 110.0, false), ("Flow", 110.0, true), ("Head", 90.0, true),
            ("Efficiency", 90.0, true), ("Power", 80.0, true), ("", 0.0, false),
        ];
        crate::dialogs::list::list(ui, "design-pumps", &cols, p.pumps.len(), 200.0, |i, c| {
            let x = &p.pumps[i];
            match c {
                0 => x.pump.clone(),
                1 => x.curve.clone(),
                2 => format!("{} {flow}", short(x.flow)),
                3 => format!("{} {length}", short(x.head)),
                4 => format!("{:.0} %", x.efficiency_pct),
                5 => format!("{} kW", short(x.power_kw)),
                _ => if x.standby { "  standby".into() } else { String::new() },
            }
        });
    }
}

fn figures(m: &EpanetModel, before: Option<&Assessment>, after: &Assessment) -> Vec<Compared> {
    let (b, a) = (before.map(|b| &b.figures), &after.figures);
    let h = &m.hydraulics;
    let (pressure, velocity) = (h.pressure_unit().label(), h.flow_units.velocity_label());
    let at = |e: Option<&Extreme>| e.map_or_else(|| "–".into(), |e| format!("{} ({})", short(e.value), e.id));
    let mut rows = Vec::new();
    let mut extreme = |name: &str, unit: &str, f: fn(&design::Figures) -> Option<&Extreme>| {
        if f(a).is_some() || b.is_some_and(|b| f(b).is_some()) {
            rows.push(Compared { name: format!("{name}, {unit}"), old: at(b.and_then(f)), new: at(f(a)) });
        }
    };
    extreme("Lowest pressure", pressure, |f| f.min_pressure.as_ref());
    extreme("Highest pressure", pressure, |f| f.max_pressure.as_ref());
    extreme("Highest velocity", velocity, |f| f.max_velocity.as_ref());
    extreme("Greatest head loss", if h.flow_units.is_si() { "m/km" } else { "ft/kft" }, |f| f.max_unit_headloss.as_ref());
    extreme("Oldest water", "h", |f| f.max_age.as_ref());
    extreme("Lowest disinfectant", "mg/L", |f| f.min_residual.as_ref());
    let mut row = |name: &str, f: &dyn Fn(&design::Figures) -> Option<f64>| {
        rows.push(Compared { name: name.into(), old: number_or_dash(b.and_then(f)), new: number_or_dash(f(a)) });
    };
    row("Demand delivered, %", &|f| f.demand_met.map(|v| v * 100.0));
    row("Water in the pipes, m³", &|f| Some(f.pipe_volume));
    row("Energy, kWh per day", &|f| Some(f.energy_kwh_per_day));
    if let Some((_, currency)) = &a.cost {
        row(&format!("Construction cost, {currency}"), &|f| f.cost.as_ref().map(|c| c.0));
    }
    rows
}

impl DialogView for WaterDesign {
    fn name(&self) -> &'static str {
        "Auto-design"
    }

    fn show(&mut self, ctx: &Context, s: &mut State) -> bool {
        let Some(m) = s.doc.epanet().cloned() else { return false };
        if let Some(r) = self.task.as_mut().and_then(Task::poll) {
            let cancelled = self.task.take().is_some_and(|t| t.is_cancelled());
            match r.and_then(|r| r) {
                _ if cancelled => {}
                Ok(Done::Plan(p)) => {
                    (self.chosen, self.part, self.tab) = (p.all(), None, Tab::Summary);
                    self.plan = Some(p);
                }
                Ok(Done::Part(p)) => self.part = Some(p),
                Err(e) => self.problem = Some(e),
            }
        }
        let planned = self.plan.is_some();
        let changed = planned && self.revision != s.doc.revision();
        let whole = self.plan.as_ref().is_some_and(|p| p.changes.len() == self.chosen.len());
        let checked = whole || self.part.as_ref().is_some_and(|x| x.0 == self.chosen);
        let idle = self.task.is_none();
        let (label, ready) = match (planned, checked) {
            (false, _) => ("Design", idle),
            (true, true) => ("Apply", idle && !changed && !self.chosen.is_empty()),
            (true, false) => ("Check selection", idle && !changed && !self.chosen.is_empty()),
        };
        let (mut back, mut export) = (false, false);
        let action = Dialog::new(self.name(), Icon::DESIGN, [760.0, 740.0]).accept(label, ready).beside().show_with_footer(
            ctx,
            |ui| {
                if let Some(t) = &self.task {
                    progress(ui, t.progress(), &t.title);
                    if ui.add(Button::new("Stop")).clicked() {
                        t.cancel();
                    }
                }
                if let Some(e) = &self.problem {
                    message(ui, Severity::Alarm, e.as_str());
                }
                if changed {
                    message(ui, Severity::Caution, "The network has changed since: go back and design again.");
                }
                if planned {
                    self.result(ui, s, &m);
                } else {
                    ui.add_enabled_ui(idle, |ui| self.form(ui, s, &m));
                }
            },
            |ui| {
                if planned {
                    back = ui.add(Button::new("Back").icon(Icon::CHEVRON_LEFT)).clicked();
                    export = ui.add(Button::new("Export…")).clicked();
                }
            },
        );
        if back {
            (self.plan, self.part) = (None, None);
        }
        if let Some(p) = self.plan.as_ref().filter(|_| export) {
            let name = format!("{} design.csv", s.doc.file_stem());
            s.save_report("Export design", name, p.changes_csv(), p.to_markdown());
        }
        match action {
            DialogAction::Accept if !planned => self.start(s, &m),
            DialogAction::Accept if !checked => self.check(s, &m),
            DialogAction::Accept => {
                let Some(p) = &self.plan else { return true };
                match p.apply_selected(&m, &self.chosen) {
                    Ok(new) => {
                        let log = self.chosen.iter().map(|i| &p.changes[*i]).map(|c| super::log(&c.element.label(), c.property, &c.old, &c.new, &c.reason));
                        s.doc.apply_design(Model::Epanet(Arc::new(new)), log.collect());
                        let undo_key = if cfg!(target_os = "macos") { "Cmd+Z" } else { "Ctrl+Z" };
                        s.toast(Severity::Ok, format!("{} changes applied. {undo_key} takes them back.", self.chosen.len()));
                        s.send(Command::Run);
                        return false;
                    }
                    Err(e) => self.problem = Some(e.to_string()),
                }
            }
            DialogAction::Close => return false,
            DialogAction::None => {}
        }
        true
    }
}
