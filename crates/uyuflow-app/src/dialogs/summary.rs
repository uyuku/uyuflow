//! Title and notes of the project, and what the network consists of.

use egui::{Align2, Context, Rect, Sense, TextEdit, Ui, Vec2, pos2, vec2};
use openbridge_egui::{Button, Dialog, DialogAction, Icon, Severity, message, metrics_of, palette, section};
use uyuflow_core::epanet::inp::format_time;
use uyuflow_core::epanet::model::EpanetModel;
use uyuflow_core::swmm::model::SwmmModel;
use uyuflow_core::util::{fmt_trim, parse_num};

use super::DialogView;
use super::coordinates::landing;
use super::costs::grouped;
use super::dates::{shown_date, shown_time};
use super::draft::Draft;
use crate::command::Command;
use crate::document::{Document, Model};
use crate::element::Kind;
use crate::panels::browser::{count, kind_icon};
use crate::properties::epanet::tank_volume;
use crate::properties::form::{fact, note};
use crate::properties::sections::{lines, split};
use crate::properties::swmm::storage_size;
use crate::state::State;

/// A line of the summary: name, value and unit.
type Fact = (String, String, String);

fn row(name: &str, value: impl Into<String>, unit: &str) -> Fact {
    (name.into(), value.into(), unit.into())
}

/// `low to high`, or one number when all are the same.
fn range(name: &str, values: impl Iterator<Item = f64>, unit: &str) -> Option<Fact> {
    let (low, high) = values.fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), v| (l.min(v), h.max(v)));
    let text = |v: f64| fmt_trim(v, 2);
    (low <= high).then(|| row(name, if low == high { text(low) } else { format!("{} to {}", text(low), text(high)) }, unit))
}

fn many(name: &str, n: usize) -> Option<Fact> {
    (n > 0).then(|| row(name, grouped(n as f64, 0), ""))
}

fn epanet_facts(m: &EpanetModel) -> [Vec<Fact>; 2] {
    let (length, size, volume) = if m.is_si() { ("m", "mm", "m³") } else { ("ft", "in", "ft³") };
    let tanks: Option<f64> = m.tanks.iter().map(|t| tank_volume(m, t, t.max_level)).sum();
    let demand = m.total_base_demand();
    let network = [
        (!m.pipes.is_empty()).then(|| row("Length of all pipes", grouped(m.pipes.iter().map(|p| p.length).sum(), 0), length)),
        range("Pipe diameters", m.pipes.iter().map(|p| p.diameter), size),
        range("Elevation of junctions", m.junctions.iter().map(|j| j.elevation), length),
        (!m.junctions.is_empty()).then(|| row("Base demand", grouped(demand, 2), m.hydraulics.flow_units.label())),
        (!m.tanks.is_empty()).then(|| row("Full tank volume", tanks.map_or("not known".into(), |v| grouped(v, 0)), volume)),
        many("Patterns", m.patterns.len()),
        many("Curves", m.curves.len()),
        many("Simple controls", m.controls.len()),
        many("Rules", m.rules.len()),
    ];
    let t = &m.times;
    let simulation = vec![
        row("Engine", "EPANET", ""),
        row("Flow unit", m.hydraulics.flow_units.label(), ""),
        row("Headloss formula", m.hydraulics.headloss.display_name(), ""),
        if t.duration == 0 { row("Duration", "one moment", "") } else { row("Duration", format_time(t.duration), "h") },
        row("Hydraulic time step", format_time(t.hydraulic_step), "h"),
    ];
    [network.into_iter().flatten().collect(), simulation]
}

fn swmm_facts(m: &SwmmModel) -> [Vec<Fact>; 2] {
    let (length, area, volume) = if m.is_si() { ("m", "ha", "m³") } else { ("ft", "acres", "ft³") };
    let total: f64 = m.subcatchments.iter().map(|s| s.area).sum();
    let hard: f64 = m.subcatchments.iter().map(|s| s.area * s.imperv_pct / 100.0).sum();
    let storages: Option<f64> = m.storages.iter().map(|s| Some(storage_size(m, &s.shape, s.max_depth)?.1)).sum();
    let dry = lines(m, "DWF").map(split).filter(|t| t.get(1).is_some_and(|c| c.eq_ignore_ascii_case("FLOW")));
    let dry: Vec<f64> = dry.filter_map(|t| parse_num(t.get(2)?)).collect();
    let rules = lines(m, "CONTROLS").filter(|l| split(l).first().is_some_and(|w| w.eq_ignore_ascii_case("RULE"))).count();
    let network = [
        (!m.conduits.is_empty()).then(|| row("Length of all conduits", grouped(m.conduits.iter().map(|c| c.length).sum(), 0), length)),
        range("Bottom elevation", m.junctions.iter().map(|j| j.invert), length),
        range("Depth of manholes", m.junctions.iter().map(|j| j.max_depth), length),
        (!m.storages.is_empty()).then(|| row("Full storage volume", storages.map_or("not known".into(), |v| grouped(v, 0)), volume)),
        (total > 0.0).then(|| row("Subcatchment area", grouped(total, 2), area)),
        (total > 0.0).then(|| row("Impervious part", fmt_trim(hard / total * 100.0, 1), "%")),
        (!dry.is_empty()).then(|| row("Dry weather inflow", grouped(dry.iter().sum(), 2), m.options.flow_units.label())),
        many("Time series", m.time_series.len()),
        many("Curves", m.curves.len()),
        many("Control rules", rules),
    ];
    let o = &m.options;
    let simulation = vec![
        row("Engine", "SWMM", ""),
        row("Flow unit", o.flow_units.label(), ""),
        row("Flow routing", o.routing.display_name(), ""),
        row("Infiltration", o.infiltration.display_name(), ""),
        row("Start", format!("{} {}", shown_date(&o.start_date), shown_time(&o.start_time)), ""),
        row("End", format!("{} {}", shown_date(&o.end_date), shown_time(&o.end_time)), ""),
    ];
    [network.into_iter().flatten().collect(), simulation]
}

/// Where the network lies.
fn place(doc: &Document) -> Vec<Fact> {
    let stated = doc.model().settings().crs.is_some();
    let crs = doc.crs();
    let name = match &crs {
        Some(c) if stated => c.display_name(),
        Some(c) => format!("{}, assumed", c.display_name()),
        None => "not stated".into(),
    };
    let mut out = vec![row("Coordinate system", name, "")];
    let Some(b) = doc.model().bounds() else { return out };
    let text = |low: f64, high: f64| format!("{} to {}", fmt_trim(low, 4), fmt_trim(high, 4));
    out.push(row("x", text(b.min_x, b.max_x), ""));
    out.push(row("y", text(b.min_y, b.max_y), ""));
    if let Some((centre, size, _)) = crs.and_then(|c| landing(&c, b).ok()) {
        out.push(row("Size", size, ""));
        out.push(row("Middle", centre, ""));
    }
    out
}

/// Numbers of the whole project for one revision.
struct Numbers {
    revision: u64,
    elements: Vec<(Kind, usize)>,
    groups: [(&'static str, Vec<Fact>); 3],
}

impl Numbers {
    fn of(doc: &Document) -> Self {
        let model = doc.model();
        let kinds = if doc.is_epanet() { Kind::EPANET } else { Kind::SWMM };
        let elements = kinds.iter().map(|k| (*k, count(model, *k))).filter(|(_, n)| *n > 0).collect();
        let [network, simulation] = match model {
            Model::Epanet(m) => epanet_facts(m),
            Model::Swmm(m) => swmm_facts(m),
        };
        let groups = [("Network", network), ("Simulation", simulation), ("Position", place(doc))];
        Self { revision: doc.revision(), elements, groups }
    }

    /// Everything as rows for a spreadsheet or an e-mail.
    fn as_text(&self, title: &str) -> String {
        let mut out = format!("{title}\n");
        self.elements.iter().for_each(|(k, n)| out += &format!("{}\t{n}\n", k.plural()));
        for (name, facts) in self.groups.iter().filter(|(_, facts)| !facts.is_empty()) {
            out += &format!("\n{name}\n");
            facts.iter().for_each(|(name, value, unit)| out += &format!("{}\n", format!("{name}\t{value}\t{unit}").trim_end()));
        }
        out
    }
}

fn title_of(model: &Model) -> String {
    match model {
        Model::Epanet(m) => m.title.join("\n"),
        Model::Swmm(m) => m.title.join("\n"),
    }
}

/// Why a text cannot be stored in the title section of a project file.
fn wrong(title: &str) -> Option<String> {
    let (i, line) = title.lines().enumerate().find(|(_, l)| l.trim_start().starts_with(['[', ';']) || l.len() > 1000)?;
    Some(match line.trim_start().chars().next() {
        Some(c @ ('[' | ';')) => format!("Line {} begins with {c}, which has a meaning of its own in project files. Begin it with another character.", i + 1),
        _ => format!("Line {} is too long. Divide it.", i + 1),
    })
}

pub struct Summary {
    title: Draft<String>,
    numbers: Option<Numbers>,
}

impl Summary {
    pub fn new(s: &State) -> Self {
        Self { title: Draft::new(title_of(s.doc.model()), s.doc.revision()), numbers: None }
    }

    fn apply(&self, s: &mut State) {
        let lines = self.title.value.lines().map(|l| l.trim().to_owned()).filter(|l| !l.is_empty()).collect();
        if s.doc.is_epanet() {
            s.doc.edit_epanet("Edit title and notes", |m| m.title = lines);
        } else {
            s.doc.edit_swmm("Edit title and notes", |m| m.title = lines);
        }
    }
}

fn elements(ui: &mut Ui, list: &[(Kind, usize)]) {
    let (p, row) = (palette(ui.ctx()), metrics_of(ui.ctx()).row);
    section(ui, "Elements");
    for (kind, n) in list {
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), row), Sense::hover());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, format!("{} {n}", kind.plural())));
        kind_icon(ui, *kind, Rect::from_center_size(pos2(rect.left() + 9.0, rect.center().y), Vec2::splat(18.0)), p.element_active);
        let font = egui::TextStyle::Body.resolve(ui.style());
        ui.painter().text(pos2(rect.left() + 26.0, rect.center().y), Align2::LEFT_CENTER, kind.plural(), font.clone(), p.element_neutral);
        ui.painter().text(rect.right_center(), Align2::RIGHT_CENTER, grouped(*n as f64, 0), font, p.element_active);
    }
    if list.is_empty() {
        note(ui, "The network is empty.");
    }
}

impl DialogView for Summary {
    fn name(&self) -> &'static str {
        "Project summary"
    }

    fn show(&mut self, ctx: &Context, s: &mut State) -> bool {
        let revision = s.doc.revision();
        self.title.follow(revision, || title_of(s.doc.model()));
        if self.numbers.as_ref().is_none_or(|n| n.revision != revision) {
            self.numbers = Some(Numbers::of(&s.doc));
        }
        let problem = wrong(&self.title.value);
        let can = self.title.can_apply() && problem.is_none();
        let action = Dialog::new(self.name(), Icon::INFO, [720.0, 640.0]).accept("Apply", can).show(ctx, |ui| {
            self.title.notice(ui);
            section(ui, "Title and notes");
            let edit = TextEdit::multiline(&mut self.title.value).desired_width(f32::INFINITY).desired_rows(4);
            let r = ui.add(edit.hint_text("Name of the project"));
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::MultilineTextInput, true, "Title and notes"));
            note(ui, "The first line is the title. Empty lines are not kept.");
            if let Some(why) = &problem {
                message(ui, Severity::Warning, why.as_str());
            }
            ui.add_space(6.0);
            let Some(n) = &self.numbers else { return };
            let [network, simulation, position] = &n.groups;
            let list = |ui: &mut Ui, (name, facts): &(&str, Vec<Fact>)| {
                if !facts.is_empty() {
                    section(ui, name);
                    facts.iter().for_each(|(name, value, unit)| fact(ui, name, value.as_str(), unit));
                    ui.add_space(8.0);
                }
            };
            let gap = std::mem::replace(&mut ui.spacing_mut().item_spacing.x, 24.0);
            ui.columns(2, |c| {
                c.iter_mut().for_each(|ui| ui.spacing_mut().item_spacing.x = gap);
                elements(&mut c[0], &n.elements);
                c[0].add_space(8.0);
                list(&mut c[0], simulation);
                list(&mut c[1], network);
                list(&mut c[1], position);
            });
            ui.spacing_mut().item_spacing.x = gap;
            ui.horizontal(|ui| {
                if ui.add(Button::flat("Copy").icon(Icon::CONTENT_COPY)).on_hover_text("Copy the summary as a table").clicked() {
                    ui.copy_text(n.as_text(&self.title.value));
                }
                for c in [Command::Options, Command::Coordinates] {
                    if ui.add(Button::flat(c.label())).clicked() {
                        s.send(c);
                    }
                }
            });
        });
        if action == DialogAction::Accept {
            self.apply(s);
        }
        action == DialogAction::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::properties::tests::{EPANET, SWMM};

    fn value<'a>(facts: &'a [Fact], name: &str) -> &'a str {
        &facts.iter().find(|(n, ..)| n == name).unwrap_or_else(|| panic!("no {name} in {facts:?}")).1
    }

    #[test]
    fn totals_of_both_engines() {
        let mut m = uyuflow_core::epanet::inp::parse(EPANET).model;
        m.pipes.iter_mut().enumerate().for_each(|(i, p)| p.length = 100.0 * (i + 1) as f64);
        m.hydraulics.demand_multiplier = 2.0;
        let sum: f64 = m.junctions.iter().flat_map(|j| &j.demands).map(|d| d.base).sum();
        let n = m.pipes.len();
        let [network, _] = epanet_facts(&m);
        assert_eq!(value(&network, "Length of all pipes"), grouped((n * (n + 1) * 50) as f64, 0));
        assert_eq!(value(&network, "Base demand"), grouped(sum * 2.0, 2));

        let mut m = uyuflow_core::swmm::inp::parse(SWMM).model;
        let mut other = m.subcatchments[0].clone();
        (m.subcatchments[0].area, m.subcatchments[0].imperv_pct) = (3.0, 40.0);
        (other.area, other.imperv_pct) = (1.0, 80.0);
        m.subcatchments = vec![m.subcatchments[0].clone(), other];
        let [network, simulation] = swmm_facts(&m);
        assert_eq!((value(&network, "Subcatchment area"), value(&network, "Impervious part")), ("4.00", "50"));
        assert_eq!(value(&simulation, "Engine"), "SWMM");
    }

    #[test]
    fn a_title_cannot_break_the_file() {
        assert_eq!(wrong("Town\nStage 2; east [part]"), None);
        assert!(wrong("Town\n [PIPES]").unwrap().contains("Line 2"));
        assert!(wrong("; draft").is_some());
        assert_eq!(range("x", [2.0, 2.0].into_iter(), "m").unwrap().1, "2");
        assert_eq!(range("x", [2.0, -1.5].into_iter(), "m").unwrap().1, "-1.5 to 2");
        assert_eq!(range("x", std::iter::empty(), "m"), None);
    }
}
