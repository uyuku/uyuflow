//! Finds elements by their data or results and selects them.

use egui::{Align, Context, Layout, Sense, Ui};
use egui_extras::{Column, TableBuilder};
use openbridge_egui::{Button, Dialog, DialogAction, Icon, metrics_of, palette, segmented, semibold};

use super::attributes::{self, Attribute, Value};
use super::{DialogView, book};
use crate::canvas::symbology::Field;
use crate::command::Command;
use crate::document::{Document, Results};
use crate::element::{Element, Kind};
use crate::panels::browser::kind_icon;
use crate::properties::form::{ANY, Form, choice, fact, note};
use crate::state::State;
use crate::{fields, properties};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Test {
    Below,
    AtMost,
    Above,
    AtLeast,
    Between,
    Equal,
    Different,
    Empty,
    Is,
    IsNot,
    Contains,
}

use Test::*;

impl Test {
    const NUMBERS: [Self; 8] = [Below, AtMost, Above, AtLeast, Between, Equal, Different, Empty];
    const TEXTS: [Self; 3] = [Is, IsNot, Contains];
    const CHOICES: [Self; 2] = [Is, IsNot];

    const fn name(self) -> &'static str {
        match self {
            Below => "less than",
            AtMost => "at most",
            Above => "more than",
            AtLeast => "at least",
            Between => "between",
            Equal => "equal to",
            Different => "not equal to",
            Empty => "not set",
            Is => "is",
            IsNot => "is not",
            Contains => "contains",
        }
    }

    fn number(self, v: Option<f64>, a: f64, b: f64) -> bool {
        // Results have single precision, so 0.1 read from them is not exactly 0.1.
        let same = |v: f64| (v - a).abs() <= 1e-6 * v.abs().max(a.abs());
        match (self, v) {
            (Empty, v) => v.is_none(),
            (_, None) => false,
            (Below, Some(v)) => v < a && !same(v),
            (AtMost, Some(v)) => v <= a || same(v),
            (Above, Some(v)) => v > a && !same(v),
            (AtLeast, Some(v)) => v >= a || same(v),
            (Between, Some(v)) => (a.min(b)..=a.max(b)).contains(&v),
            (Equal, Some(v)) => same(v),
            (Different, Some(v)) => !same(v),
            _ => false,
        }
    }

    fn text(self, v: &str, wanted: &str) -> bool {
        match self {
            Is => v.eq_ignore_ascii_case(wanted),
            IsNot => !v.eq_ignore_ascii_case(wanted),
            Contains => v.to_lowercase().contains(&wanted.to_lowercase()),
            _ => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Condition {
    property: String,
    test: Test,
    a: f64,
    b: f64,
    text: String,
}

impl Condition {
    fn new(property: &str) -> Self {
        Self { property: property.into(), test: Below, a: 0.0, b: 0.0, text: String::new() }
    }
}

/// Something that an element can be asked for.
enum Source {
    Input(Attribute),
    Result { name: String, unit: String, field: Field },
}

impl Source {
    fn name(&self) -> &str {
        match self {
            Self::Input(a) => &a.name,
            Self::Result { name, .. } => name,
        }
    }

    fn unit(&self) -> &str {
        match self {
            Self::Input(a) => &a.unit,
            Self::Result { unit, .. } => unit,
        }
    }

    fn tests(&self) -> &'static [Test] {
        match self {
            Self::Input(a) if !a.is_number && a.options.is_empty() => &Test::TEXTS,
            Self::Input(a) if !a.is_number => &Test::CHOICES,
            Self::Input(_) => &Test::NUMBERS,
            Self::Result { .. } => &Test::NUMBERS[..7],
        }
    }
}

/// Results of a kind of element. They are named so that they cannot be confused with the input data.
fn sources(doc: &Document, kind: Kind) -> Vec<Source> {
    let inputs = attributes::all(doc.model()).into_iter().filter(|a| a.kind == kind).map(Source::Input);
    let fields = match () {
        _ if doc.results().is_none() => Vec::new(),
        _ if kind.is_node() => Field::node_options(doc),
        _ if kind.is_link() => Field::link_options(doc),
        _ if kind == Kind::Subcatchment => Field::area_options(doc),
        _ => Vec::new(),
    };
    let results = fields.into_iter().filter(|f| f.is_computed()).map(|field| {
        let name = format!("{} (result)", field.name(doc));
        Source::Result { name, unit: field.unit(doc), field }
    });
    inputs.chain(results).collect()
}

/// Element with the values that the conditions asked for.
struct Hit {
    id: String,
    values: Vec<String>,
}

struct Question<'a> {
    kind: Kind,
    conditions: &'a [Condition],
    any_time: bool,
    within_selection: bool,
}

/// All elements that meet every condition, and how many were looked at.
fn find(doc: &Document, sources: &[Source], q: &Question) -> (Vec<Hit>, usize) {
    let mut hits: Vec<Hit> = Vec::new();
    let mut total = 0;
    // The first property of a kind lists all of its elements.
    if let Some(Source::Input(a)) = sources.first() {
        a.each(doc.model(), &mut |id, _| {
            if !q.within_selection || doc.selection.contains(&Element::new(q.kind, id)) {
                total += 1;
                hits.push(Hit { id: id.to_owned(), values: Vec::new() });
            }
        });
    }
    for c in q.conditions {
        let Some(source) = sources.iter().find(|s| s.name() == c.property) else { continue };
        match source {
            Source::Input(a) => {
                let mut values = std::collections::HashMap::new();
                a.each(doc.model(), &mut |id, v| _ = values.insert(id.to_owned(), v));
                hits.retain_mut(|h| {
                    let shown = match values.get(&h.id) {
                        Some(Value::Number(v)) if c.test.number(*v, c.a, c.b) => v.map(properties::readable).unwrap_or_default(),
                        Some(Value::Text(t)) if c.test.text(t, &c.text) => a.shown(t),
                        _ => return false,
                    };
                    h.values.push(shown);
                    true
                });
            }
            Source::Result { field, .. } => hits.retain_mut(|h| match result(doc, *field, &h.id, c, q.any_time) {
                Some(v) => {
                    h.values.push(properties::readable(v));
                    true
                }
                None => false,
            }),
        }
    }
    (hits, total)
}

/// Value that meets the condition: at the shown time, or the one that meets it most clearly at any time.
fn result(doc: &Document, field: Field, id: &str, c: &Condition, any_time: bool) -> Option<f64> {
    let meets = |v: &f64| c.test.number(Some(*v), c.a, c.b);
    if !any_time {
        return field.value(doc, id, doc.period).filter(meets);
    }
    let better = |a: f64, b: f64| match c.test {
        Below | AtMost => a.min(b),
        Above | AtLeast => a.max(b),
        _ => a,
    };
    let column = match doc.results()? {
        Results::Epanet(r) => r.node_idx(id).filter(|_| matches!(field, Field::Node(_))).or_else(|| r.link_idx(id)),
        Results::Swmm(r) => match field {
            Field::SwmmNode(_) | Field::SwmmNodeQuality(_) => r.node_idx(id),
            Field::Area(_) => r.subcatch_idx(id),
            _ => r.link_idx(id),
        },
    };
    match (field.series(doc.results()), column) {
        (Some(series), Some(i)) => series.column(i).filter(meets).reduce(better),
        // Derived results have no series of their own.
        _ => (0..doc.results()?.periods()).filter_map(|p| field.value(doc, id, p)).filter(meets).reduce(better),
    }
}

pub struct Query {
    kind: Kind,
    conditions: Vec<Condition>,
    any_time: bool,
    within_selection: bool,
    /// Properties of the kind, and the kinds in the project, for one state of the project.
    sources: (u64, Vec<Source>),
    kinds: Vec<Kind>,
    found: (u64, Vec<Hit>, usize),
}

impl Query {
    pub fn new(s: &State) -> Self {
        let kind = s.doc.selection.first().map(|e| e.kind).unwrap_or(if s.doc.is_epanet() { Kind::Pipe } else { Kind::Conduit });
        let sources = (0, Vec::new());
        Self { kind, conditions: Vec::new(), any_time: false, within_selection: false, sources, kinds: Vec::new(), found: (0, Vec::new(), 0) }
    }

    fn sync(&mut self, s: &State) {
        let doc = &s.doc;
        let key = egui::util::hash((doc.revision(), doc.results_serial, self.kind));
        if self.sources.0 != key {
            let mut present: Vec<Kind> = Vec::new();
            for a in attributes::all(doc.model()) {
                if !present.contains(&a.kind) {
                    let mut some = false;
                    a.each(doc.model(), &mut |_, _| some = true);
                    if some {
                        present.push(a.kind);
                    }
                }
            }
            if !present.contains(&self.kind) && let Some(first) = present.first() {
                self.kind = *first;
            }
            self.kinds = present;
            self.sources = (egui::util::hash((doc.revision(), doc.results_serial, self.kind)), sources(doc, self.kind));
            let known = |c: &Condition| self.sources.1.iter().any(|s| s.name() == c.property);
            self.conditions.retain(known);
        }
        if self.conditions.is_empty() && let Some(first) = self.sources.1.first() {
            self.conditions.push(Condition::new(first.name()));
        }
        let selection = if self.within_selection { egui::util::hash(&doc.selection) } else { 0 };
        let when = if self.any_time { usize::MAX } else { doc.period };
        let key = egui::util::hash((self.sources.0, selection, when, format!("{:?}", self.conditions)));
        if self.found.0 != key {
            let q = Question {
                kind: self.kind,
                conditions: &self.conditions,
                any_time: self.any_time,
                within_selection: self.within_selection,
            };
            let (hits, total) = find(doc, &self.sources.1, &q);
            self.found = (key, hits, total);
        }
    }

    fn condition(&mut self, ui: &mut Ui, i: usize) -> bool {
        let removable = self.conditions.len() > 1;
        let c = &mut self.conditions[i];
        let names = self.sources.1.iter().map(|s| s.name().to_owned());
        let width = ui.available_width();
        let m = metrics_of(ui.ctx());
        let mut keep = true;
        ui.horizontal(|ui| {
            let part = |ui: &mut Ui, w: f32, add: &mut dyn FnMut(&mut Ui)| {
                ui.allocate_ui_with_layout(egui::vec2(w, m.control), Layout::left_to_right(Align::Center), |ui| {
                    ui.set_width(w);
                    add(ui);
                });
            };
            part(ui, width * 0.38, &mut |ui| {
                if choice(ui, "Property", &mut c.property, names.clone(), Clone::clone) {
                    (c.a, c.b, c.text) = (0.0, 0.0, String::new());
                }
            });
            let Some(source) = self.sources.1.iter().find(|s| s.name() == c.property) else { return };
            if !source.tests().contains(&c.test) {
                c.test = source.tests()[0];
            }
            part(ui, width * 0.2, &mut |ui| _ = choice(ui, "Comparison", &mut c.test, source.tests().iter().copied(), |t| t.name().into()));
            let rest = ui.available_width() - m.control - ui.spacing().item_spacing.x;
            ui.push_id(&c.property, |ui| match source {
                _ if c.test == Empty => ui.add_space(rest),
                Source::Input(a) if !a.options.is_empty() => {
                    if a.options.iter().all(|(stored, _)| *stored != c.text) {
                        c.text.clone_from(&a.options[0].0);
                    }
                    let options = a.options.iter().map(|(stored, _)| stored.clone());
                    part(ui, rest, &mut |ui| _ = choice(ui, "Value", &mut c.text, options.clone(), |t| a.shown(t)));
                }
                Source::Input(a) if !a.is_number => part(ui, rest, &mut |ui| {
                    fields::name_next(ui, "Value");
                    fields::text(ui, "value", &mut c.text, "any text");
                }),
                _ => {
                    let two = c.test == Between;
                    let gap = ui.spacing().item_spacing.x;
                    let half = if two { (rest - gap) / 2.0 } else { rest };
                    part(ui, half, &mut |ui| {
                        fields::name_next(ui, "Value");
                        fields::number(ui, "value", &mut c.a, if two { "" } else { source.unit() }, ANY);
                    });
                    if two {
                        part(ui, half, &mut |ui| {
                            fields::name_next(ui, "Upper value");
                            fields::number(ui, "upper", &mut c.b, source.unit(), ANY);
                        });
                    }
                }
            });
            keep = !ui.add_enabled(removable, Button::icon_only(Icon::DELETE, format!("Remove condition {}", i + 1))).clicked();
        });
        keep
    }

    fn list(&self, ui: &mut Ui, s: &mut State) {
        let (m, p) = (metrics_of(ui.ctx()), palette(ui.ctx()));
        let hits = &self.found.1;
        let mut table = TableBuilder::new(ui)
            .id_salt("hits")
            .striped(true)
            .sense(Sense::click())
            .cell_layout(Layout::left_to_right(Align::Center))
            .min_scrolled_height(120.0)
            .auto_shrink([false, true])
            .column(Column::initial(150.0).at_least(80.0).clip(true));
        for _ in &self.conditions {
            table = table.column(Column::remainder().at_least(70.0).clip(true));
        }
        let head = table.header(m.row, |mut h| {
            h.col(|ui| _ = ui.label(semibold(self.kind.name())));
            for c in &self.conditions {
                let unit = self.sources.1.iter().find(|x| x.name() == c.property).map_or("", Source::unit);
                h.col(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let text = if unit.is_empty() { c.property.clone() } else { format!("{}, {unit}", c.property) };
                        ui.add(egui::Label::new(semibold(text)).truncate());
                    });
                });
            }
        });
        head.body(|body| {
            body.rows(m.row, hits.len(), |mut row| {
                let hit = &hits[row.index()];
                let e = Element::new(self.kind, hit.id.as_str());
                row.set_selected(s.doc.selection.contains(&e));
                row.col(|ui| {
                    let (at, _) = ui.allocate_exact_size(egui::Vec2::splat(16.0), Sense::hover());
                    kind_icon(ui, self.kind, at, p.element_neutral);
                    ui.add(egui::Label::new(&hit.id).truncate().selectable(false));
                });
                for v in &hit.values {
                    row.col(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add(egui::Label::new(v).truncate().selectable(false));
                        });
                    });
                }
                let r = row.response();
                if r.double_clicked() {
                    s.zoom_to(&e);
                } else if r.clicked() {
                    s.reveal(e);
                }
            });
        });
    }
}

impl DialogView for Query {
    fn name(&self) -> &'static str {
        "query"
    }

    fn show(&mut self, ctx: &Context, s: &mut State) -> bool {
        self.sync(s);
        let some = !self.found.1.is_empty();
        let (mut zoom, mut add) = (false, false);
        let dialog = Dialog::new("Select by value", Icon::FUNNEL, [640.0, 560.0]).accept("Select", some);
        let content = |ui: &mut Ui| {
            let mut f = Form::default();
            if self.kinds.is_empty() {
                note(ui, "The network has no elements yet.");
                return;
            }
            f.choice(ui, "Look for", &mut self.kind, self.kinds.iter().copied(), |k| k.plural().into());
            let n = s.doc.selection.iter().filter(|e| e.kind == self.kind).count();
            f.row(ui, "Within", |ui| {
                segmented(ui, &mut self.within_selection, &[(false, "The whole network"), (true, &format!("The selection ({n})"))])
            });
            ui.add_space(4.0);
            let mut removed = None;
            for i in 0..self.conditions.len() {
                if !ui.push_id(i, |ui| self.condition(ui, i)).inner {
                    removed = Some(i);
                }
            }
            if let Some(i) = removed {
                self.conditions.remove(i);
            }
            ui.horizontal(|ui| {
                if ui.add(Button::flat("Add a condition").icon(Icon::WIDGET_ADD)).on_hover_text("Elements have to meet all conditions").clicked() {
                    let first = self.sources.1.first().map_or("", Source::name);
                    self.conditions.push(Condition::new(first));
                }
            });
            let periods = s.doc.results().map_or(0, Results::periods);
            let results = |c: &Condition| self.sources.1.iter().any(|s| s.name() == c.property && matches!(s, Source::Result { .. }));
            if periods > 1 && self.conditions.iter().any(results) {
                let now = format!("At {}", s.doc.results().map_or(String::new(), |r| r.time_label(s.doc.period)));
                f.row(ui, "Results", |ui| segmented(ui, &mut self.any_time, &[(false, now.as_str()), (true, "At any time")]));
            } else if periods == 0 {
                note(ui, "Run a simulation to look for results such as pressure or velocity.");
            }
            ui.add_space(6.0);
            let what = if self.found.2 == 1 { self.kind.name() } else { self.kind.plural() }.to_lowercase();
            fact(ui, "Found", format!("{} of {} {what}", self.found.1.len(), self.found.2), "");
            if self.found.1.is_empty() {
                return;
            }
            ui.allocate_ui(egui::vec2(ui.available_width(), book::visible_height(ui)), |ui| self.list(ui, s));
        };
        let footer = |ui: &mut Ui| {
            add = ui.add_enabled(some, Button::new("Add to selection")).clicked();
            zoom = ui.add_enabled(some, Button::new("Select and zoom")).clicked();
        };
        let action = dialog.show_with_footer(ctx, content, footer);
        if add || zoom || action == DialogAction::Accept {
            if !add {
                s.doc.selection.clear();
            }
            let kind = self.kind;
            s.doc.selection.extend(self.found.1.iter().map(|h| Element::new(kind, h.id.as_str())));
            s.show_inspector = true;
            if zoom {
                s.send(Command::ZoomSelection);
            }
        }
        action != DialogAction::Close
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comparisons() {
        assert!(Below.number(Some(19.9), 20.0, 0.0) && !Below.number(Some(20.0), 20.0, 0.0));
        assert!(AtMost.number(Some(20.0), 20.0, 0.0) && AtLeast.number(Some(20.0), 20.0, 0.0));
        assert!(!Above.number(None, 0.0, 0.0) && Empty.number(None, 0.0, 0.0));
        assert!(Between.number(Some(5.0), 10.0, 1.0), "limits in any order");
        assert!(Equal.number(Some(f64::from(0.1_f32)), 0.1, 0.0), "results have single precision");
        assert!(!Equal.number(Some(0.10001), 0.1, 0.0));
        assert!(Contains.text("North zone", "ZONE") && Is.text("p1", "P1") && IsNot.text("", "P1"));
    }
}
