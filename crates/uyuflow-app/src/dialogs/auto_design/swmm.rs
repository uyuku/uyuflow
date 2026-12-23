use std::collections::BTreeSet;
use std::sync::Arc;

use egui::{Context, Label, RichText, Ui};
use openbridge_egui::{
    Button, Dialog, DialogAction, Icon, Severity, choice, message, palette, progress, property, section, segmented, switch,
    tabs,
};
use uyuflow_core::analysis::review;
use uyuflow_core::design::swmm::{
    self as design, Alignment, Choice, Cleansing, Figures, Options, Plan, Routing, Unresolved,
};
use uyuflow_core::export::ai_package::DesignChange;
use uyuflow_core::swmm::model::SwmmModel;
use uyuflow_core::util::fmt_trim;

use super::{Compared, comparison, findings, log, show_elements};
use crate::command::Command;
use crate::dialogs::DialogView;
use crate::dialogs::lift_station::LiftStation;
use crate::dialogs::list::{list, rest};
use crate::document::Model;
use crate::element::{Element, Kind};
use crate::fields;
use crate::state::State;
use crate::task::Task;

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Summary,
    Decisions,
    Changes,
    Sewers,
    Drops,
    Basis,
}

/// Lays out, sizes and checks gravity sewers, and asks where gravity is not enough.
pub struct SewerDesign {
    o: Options,
    selected: Vec<String>,
    keep_selected: bool,
    task: Option<Task<Result<Plan, String>>>,
    problem: Option<String>,
    plan: Option<Box<Plan>>,
    /// Plans before each decision, to take it back.
    earlier: Vec<Plan>,
    /// Sewer systems to take over.
    chosen: BTreeSet<usize>,
    tab: Tab,
    revision: u64,
}

impl SewerDesign {
    pub fn new(s: &State) -> Self {
        let selected =
            s.doc.selection.iter().filter(|e| e.kind == Kind::Conduit).map(|e| e.id.clone()).collect::<Vec<_>>();
        Self {
            o: Options { base_dir: s.doc.base_dir().map(Into::into), ..Options::default() },
            selected,
            keep_selected: false,
            task: None,
            problem: None,
            plan: None,
            earlier: Vec::new(),
            chosen: BTreeSet::new(),
            tab: Tab::Summary,
            revision: 0,
        }
    }

    fn start(&mut self, s: &State, m: &Arc<SwmmModel>) {
        let (m, mut o) = (m.clone(), self.o.clone());
        if self.keep_selected {
            o.keep = self.selected.iter().cloned().collect();
        }
        (self.revision, self.problem) = (s.doc.revision(), None);
        self.earlier.clear();
        self.task = Some(Task::spawn(&s.ctx, "Designing the sewers", move |job| {
            design::plan(&m, &o, job).map_err(|e| e.to_string())
        }));
    }

    fn decide(&mut self, s: &State, c: Choice) {
        let Some(p) = &self.plan else { return };
        self.problem = None;
        self.earlier.push(Plan::clone(p));
        let p = p.clone();
        self.task = Some(Task::spawn(&s.ctx, "Designing with your decision", move |job| {
            design::resolve(&p, &c, job).map_err(|e| e.to_string())
        }));
    }

    fn form(&mut self, ui: &mut Ui, s: &mut State) {
        let o = &mut self.o;
        section(ui, "Layout");
        property(ui, "Flow directions", |ui| {
            choice(ui, "routing", &mut o.routing, Routing::ALL.iter().copied(), |r| r.display_name().into())
        });
        switch(ui, &mut o.add_manholes, "Insert manholes where they are too far apart or steep ground needs drops");
        switch(ui, &mut o.merge_drop_manholes, "Join the extra drop manholes (DM-…) of earlier versions");
        if !self.selected.is_empty() {
            let text = format!("Leave the selected conduits as they are ({})", self.selected.len());
            switch(ui, &mut self.keep_selected, &text);
        }
        section(ui, "Sizes and levels");
        super::basis_link(ui, s);
        property(ui, "Where pipes grow, align", |ui| {
            segmented(ui, &mut o.alignment, &[(Alignment::Crown, "Crowns"), (Alignment::Invert, "Inverts")])
        });
        property(ui, "Least velocity at", |ui| {
            segmented(ui, &mut o.cleansing, &[(Cleansing::FullFlow, "Full pipe"), (Cleansing::PeakFlow, "Peak flow")])
        });
        property(ui, "Water below the cover by", |ui| {
            fields::optional(ui, "freeboard", &mut o.freeboard_m, "below the rim", "m", 0.0..=10.0)
        });
        property(ui, "Sewers at least below ground", |ui| {
            fields::optional(ui, "least-depth", &mut o.min_depth_m, "by cover only", "m", 0.0..=20.0)
        });
        section(ui, "Ground");
        switch(ui, &mut o.ground_from_rims, "Use the rim where no ground level is recorded");
        property(ui, "Smooth terrain data by up to", |ui| {
            fields::optional(ui, "smooth", &mut o.smoothing_m, "no smoothing", "m", 0.0..=5.0)
        });
        ui.label(
            RichText::new("Levels are designed for the ground recorded with each manhole. Surveyed levels are never smoothed.")
                .small()
                .color(palette(ui.ctx()).element_neutral),
        );
    }

    fn result(&mut self, ui: &mut Ui, s: &mut State) -> Option<Choice> {
        let p = self.plan.as_ref()?;
        let severity = match (p.compliant, p.unresolved.is_empty()) {
            (true, _) => Severity::Ok,
            (false, true) => Severity::Caution,
            (false, false) => Severity::Warning,
        };
        message(ui, severity, p.summary());
        let decisions = format!("Decisions ({})", p.unresolved.len());
        let mut all = vec![(Tab::Summary, None, "Summary")];
        if !p.unresolved.is_empty() {
            all.push((Tab::Decisions, Some(Severity::Warning.icon()), decisions.as_str()));
        }
        all.extend([(Tab::Changes, None, "Changes"), (Tab::Sewers, None, "Sewers")]);
        if !p.drops.is_empty() {
            all.push((Tab::Drops, None, "Drops"));
        }
        all.push((Tab::Basis, None, "Basis"));
        if all.iter().all(|t| t.0 != self.tab) {
            self.tab = Tab::Summary;
        }
        tabs(ui, &mut self.tab, &all);
        ui.add_space(4.0);
        let units = p.model.options.flow_units;
        match self.tab {
            Tab::Summary => {
                comparison(ui, &figures(p));
                let none = String::new();
                let rows: Vec<(String, Vec<review::Element>, &String)> = p
                    .violations
                    .iter()
                    .map(|v| (v.limit.to_string(), v.element.iter().cloned().map(review::Element::Sewer).collect(), &v.text))
                    .collect();
                findings(ui, s, rows.iter().map(|r| (true, &r.0, r.2, &none, &r.1[..])));
            }
            Tab::Decisions => {
                ui.label("These sewers cannot be drained within the limits. Choose what to do; the design is then calculated again.");
                for (i, u) in p.unresolved.iter().enumerate() {
                    if let Some(c) = decision(ui, s, i, u, units, &p.model) {
                        return Some(c);
                    }
                }
            }
            Tab::Changes => {
                systems(ui, s, p, &mut self.chosen);
                let shown: Vec<usize> = self.chosen.iter().flat_map(|c| p.systems[*c].changes.iter().copied()).collect();
                let cols = [
                    ("Element", 140.0, false), ("Change", 120.0, false), ("Now", 100.0, true), ("Designed", 100.0, true),
                    ("  Why", 0.0, false),
                ];
                let room = rest(ui);
                let clicked = list(ui, "sewer-changes", &cols, shown.len(), room, |i, c| {
                    let x = &p.changes[shown[i]];
                    let value = |v: &str| if v.is_empty() { "–".into() } else { format!("{v} {}", x.unit) };
                    match c {
                        0 => x.element.as_ref().map_or_else(|| "Project".into(), |e| Element::from(e).title()),
                        1 => x.property.to_string(),
                        2 => value(&x.old),
                        3 => value(&x.new),
                        _ => format!("  {}", x.reason),
                    }
                });
                if let Some(e) = clicked.and_then(|i| p.changes[shown[i]].element.as_ref()).map(Element::from) {
                    reveal(s, e);
                }
            }
            Tab::Sewers => {
                let cols = [
                    ("Sewer", 0.0, false), ("Length, m", 80.0, true), ("Ø, mm", 65.0, true), ("Slope, %", 70.0, true),
                    ("Depth, m", 100.0, true), ("Peak, L/s", 80.0, true), ("m/s", 60.0, true), ("Full, %", 65.0, true),
                ];
                let room = rest(ui);
                let clicked = list(ui, "sewers", &cols, p.reaches.len(), room, |i, c| {
                    let r = &p.reaches[i];
                    match c {
                        0 => format!("{}: {} – {}", r.conduit, r.from, r.to),
                        1 => fmt_trim(r.length_m, 1),
                        2 => fmt_trim(r.diameter_mm, 0),
                        3 => format!("{:.2}", r.slope * 100.0),
                        4 => format!("{:.2} – {:.2}", r.depth_from_m, r.depth_to_m),
                        5 => format!("{:.1}", r.flow_lps),
                        6 => format!("{:.2}", r.velocity),
                        _ => format!("{:.0}", r.fullness * 100.0),
                    }
                });
                if let Some(i) = clicked {
                    reveal(s, Element::new(Kind::Conduit, p.reaches[i].conduit.clone()));
                }
            }
            Tab::Drops => {
                ui.label("Pipes that enter a manhole high above its invert. The structure has to absorb the energy.");
                let cols = [
                    ("Manhole", 0.0, false), ("Pipe", 110.0, false), ("Height, m", 80.0, true), ("Flow, L/s", 80.0, true),
                    ("Power, W", 80.0, true), ("Throw, m", 80.0, true), ("  Structure", 150.0, false),
                ];
                let room = rest(ui);
                let clicked = list(ui, "drops", &cols, p.drops.len(), room, |i, c| {
                    let d = &p.drops[i];
                    match c {
                        0 => d.node.clone(),
                        1 => d.conduit.clone(),
                        2 => format!("{:.2}", d.height_m),
                        3 => format!("{:.1}", d.flow_lps),
                        4 => fmt_trim(d.power_w, 0),
                        5 => format!("{:.2}", d.jet_throw_m),
                        _ => match d.hits_wall() {
                            Some(true) => "  needs a drop pipe".into(),
                            Some(false) => "  free fall fits".into(),
                            None => "  manhole size unknown".into(),
                        },
                    }
                });
                if let Some(i) = clicked {
                    reveal(s, Element::new(Kind::Manhole, p.drops[i].node.clone()));
                }
            }
            Tab::Basis => {
                for l in &p.limits {
                    property(ui, &l.name, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(&l.value);
                            ui.label(RichText::new(l.source.to_string()).small().color(palette(ui.ctx()).element_neutral));
                        })
                    });
                }
                section(ui, "Assumptions and notes");
                for n in &p.notes {
                    ui.add(Label::new(format!("• {n}")).wrap());
                }
                if !p.ground.is_empty() {
                    section(ui, "Design ground that differs from the recorded ground");
                    let cols = [("Manhole", 0.0, false), ("Recorded, m", 110.0, true), ("Design, m", 110.0, true), ("Cover on recorded, m", 160.0, true)];
                    list(ui, "ground", &cols, p.ground.len(), 260.0, |i, c| {
                        let g = &p.ground[i];
                        match c {
                            0 => g.node.clone(),
                            1 => format!("{:.2}", g.raw_m),
                            2 => format!("{:.2}", g.design_m),
                            _ => format!("{:.2}", g.cover_on_raw_m),
                        }
                    });
                }
            }
        }
        None
    }
}

/// Selects an element that exists already; new ones are not on the map before the design is applied.
fn reveal(s: &mut State, e: Element) {
    if e.swmm().is_some_and(|r| s.doc.swmm().is_some_and(|m| m.contains(&r))) {
        s.reveal(e);
    }
}

/// Independent parts of the network, each of which can be taken over or left.
fn systems(ui: &mut Ui, s: &mut State, p: &Plan, chosen: &mut BTreeSet<usize>) {
    if p.systems.len() < 2 {
        return;
    }
    section(ui, "Take over");
    for (i, x) in p.systems.iter().enumerate() {
        ui.horizontal(|ui| {
            let mut on = chosen.contains(&i);
            let open = if x.unresolved.is_empty() { String::new() } else { format!(", {} to decide", x.unresolved.len()) };
            let text = format!("To {}: {} sewers, {} changes{open}", x.outlet, x.conduits.len(), x.changes.len());
            if ui.checkbox(&mut on, text).changed() {
                if on { chosen.insert(i); } else { chosen.remove(&i); }
            }
            if ui.add(Button::flat("Show on the map")).clicked() {
                show_elements(s, format!("Sewers to {}", x.outlet), Severity::Info, x.nodes.clone(), x.conduits.clone());
            }
        });
    }
}

fn decision(
    ui: &mut Ui, s: &mut State, i: usize, u: &Unresolved, units: uyuflow_core::swmm::model::SwmmFlowUnit, designed: &SwmmModel,
) -> Option<Choice> {
    let mut made = None;
    section(ui, &format!("Sewer {}", u.conduit));
    ui.add(Label::new(&u.text).wrap());
    if ui.add(Button::flat("Show on the map")).clicked() {
        let links = u.reaches.iter().map(|r| r.conduit.clone()).chain([u.conduit.clone()]).collect();
        show_elements(s, format!("Too deep from {}", u.conduit), Severity::Warning, Vec::new(), links);
    }
    for (k, c) in u.choices.iter().enumerate() {
        ui.push_id((i, k), |ui| {
            ui.horizontal(|ui| {
                let pump = matches!(c, Choice::LiftStation(_));
                let label = if pump { format!("{}…", c.title()) } else { c.title().to_owned() };
                if ui.add(Button::new(label).min_width(210.0)).clicked() {
                    if let (Choice::LiftStation(spec), Some(reach)) = (c, u.reaches.first()) {
                        let d = LiftStation::for_design(s, (**spec).clone(), reach.clone(), designed.clone());
                        s.open(d);
                    } else {
                        made = Some(c.clone());
                    }
                }
                ui.add(Label::new(RichText::new(c.detail(units)).color(palette(ui.ctx()).element_neutral)).wrap());
            });
        });
    }
    made
}

fn line(c: &design::Change) -> DesignChange {
    let element = c.element.as_ref().map_or_else(|| "Project".into(), |e| Element::from(e).title());
    let value = |v: &str| if v.is_empty() { String::new() } else { format!("{v} {}", c.unit).trim_end().to_owned() };
    log(&element, c.property.as_str(), &value(&c.old), &value(&c.new), &c.reason)
}

fn figures(p: &Plan) -> Vec<Compared> {
    let (b, a) = (&p.before, &p.after);
    let mut rows = Vec::new();
    let mut row = |name: &str, f: &dyn Fn(&Figures) -> Option<String>| {
        let show = |x: &Figures| f(x).unwrap_or_else(|| "–".into());
        rows.push(Compared { name: name.into(), old: show(b), new: show(a) });
    };
    row("Manholes", &|f| Some(f.manholes.to_string()));
    row("Length of the sewers, m", &|f| Some(fmt_trim(f.length_m, 0)));
    row("Greatest depth, m", &|f| Some(format!("{:.2}", f.max_depth_m)));
    row("Mean depth, m", &|f| Some(format!("{:.2}", f.mean_depth_m)));
    row("Excavation, m³", &|f| Some(crate::dialogs::costs::grouped(f.excavation_m3, 0)));
    row("Least slope, %", &|f| f.min_slope.map(|v| format!("{:.2}", v * 100.0)));
    row("Greatest slope, %", &|f| f.max_slope.map(|v| format!("{:.2}", v * 100.0)));
    row("Sewers without fall", &|f| Some(f.adverse.to_string()));
    row("Drops", &|f| Some(if f.drops == 0 { "0".into() } else { format!("{}, up to {:.2} m", f.drops, f.highest_drop_m) }));
    row("Highest velocity, m/s", &|f| f.hydraulics.map(|h| format!("{:.2}", h.max_velocity)));
    row("Fullest sewer, %", &|f| f.hydraulics.map(|h| format!("{:.0}", h.max_fullness * 100.0)));
    row("Surcharged manholes", &|f| f.hydraulics.map(|h| h.surcharged_nodes.to_string()));
    row("Flooded manholes", &|f| f.hydraulics.map(|h| h.flooded_nodes.to_string()));
    row(&format!("Construction cost, {}", a.currency), &|f| f.cost.map(|c| crate::dialogs::costs::grouped(c, 0)));
    rows
}

impl DialogView for SewerDesign {
    fn name(&self) -> &'static str {
        "Auto-design"
    }

    fn show(&mut self, ctx: &Context, s: &mut State) -> bool {
        let Some(m) = s.doc.swmm().cloned() else { return false };
        // The lift station designer hands over the finished specification.
        if let Some(spec) = s.station_for_design.take()
            && self.plan.is_some()
        {
            self.decide(s, Choice::LiftStation(spec));
        }
        if let Some(r) = self.task.as_mut().and_then(Task::poll) {
            let cancelled = self.task.take().is_some_and(|t| t.is_cancelled());
            match r.and_then(|r| r) {
                Ok(p) if !cancelled => {
                    let first = self.plan.is_none();
                    self.chosen = (0..p.systems.len()).collect();
                    if first || p.unresolved.is_empty() {
                        self.tab = if p.unresolved.is_empty() { Tab::Summary } else { Tab::Decisions };
                    }
                    self.plan = Some(p.into());
                }
                r => {
                    // The decision did not lead to a new plan: the present one stays.
                    self.earlier.pop();
                    self.problem = r.err().filter(|_| !cancelled);
                }
            }
        }
        let planned = self.plan.is_some();
        let changed = planned && self.revision != s.doc.revision();
        let idle = self.task.is_none();
        let nothing = self.plan.as_ref().is_some_and(|p| p.changes.is_empty()) || self.chosen.is_empty();
        let (label, ready) = if planned { ("Apply", idle && !changed && !nothing) } else { ("Design", idle) };
        let (mut back, mut export, mut undo) = (false, false, false);
        let decided = self.earlier.len();
        let mut made = None;
        let action = Dialog::new(self.name(), Icon::DESIGN, [820.0, 740.0]).accept(label, ready).beside().show_with_footer(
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
                ui.add_enabled_ui(idle, |ui| {
                    if planned {
                        made = self.result(ui, s);
                    } else {
                        self.form(ui, s);
                    }
                });
            },
            |ui| {
                if planned {
                    back = ui.add(Button::new("Back").icon(Icon::CHEVRON_LEFT)).clicked();
                    undo = decided > 0 && ui.add_enabled(idle, Button::new("Take back decision").icon(Icon::UNDO)).clicked();
                    export = ui.add(Button::new("Export…")).clicked();
                }
            },
        );
        if let Some(c) = made {
            self.decide(s, c);
        }
        if undo {
            self.plan = self.earlier.pop().map(Box::new);
            self.chosen = self.plan.as_ref().map(|p| (0..p.systems.len()).collect()).unwrap_or_default();
        }
        if back {
            self.plan = None;
            self.earlier.clear();
        }
        if let Some(p) = self.plan.as_ref().filter(|_| export) {
            let name = format!("{} design.csv", s.doc.file_stem());
            let lines: Vec<DesignChange> = p.changes.iter().map(line).collect();
            s.save_text("Export changes", name, &[("CSV table", &["csv"])], super::csv(&lines));
        }
        match action {
            DialogAction::Accept if !planned => self.start(s, &m),
            DialogAction::Accept => {
                let Some(p) = &self.plan else { return true };
                let new = p.accept(&self.chosen.iter().copied().collect::<Vec<_>>());
                let taken: BTreeSet<usize> = self.chosen.iter().flat_map(|c| p.systems[*c].changes.iter().copied()).collect();
                let lines = taken.iter().map(|i| line(&p.changes[*i])).collect();
                s.doc.apply_design(Model::Swmm(Arc::new(new)), lines);
                let undo_key = if cfg!(target_os = "macos") { "Cmd+Z" } else { "Ctrl+Z" };
                s.toast(Severity::Ok, format!("{} changes applied. {undo_key} takes them back.", taken.len()));
                s.send(Command::Run);
                return false;
            }
            DialogAction::Close => return false,
            DialogAction::None => {}
        }
        true
    }
}
