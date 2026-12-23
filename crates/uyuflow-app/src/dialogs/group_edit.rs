//! Changes one property of all selected elements.

use std::collections::HashSet;

use egui::Context;
use openbridge_egui::{Button, Dialog, DialogAction, Icon, Severity, message, segmented};

use super::DialogView;
use super::attributes::{self, Attribute, Change, Effect, Spread, Value};
use crate::command::Command;
use crate::document::Model;
use crate::element::Kind;
use crate::properties::form::{ANY, Form, fact, note};
use crate::properties::one_line;
use crate::state::State;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Action {
    Set,
    Multiply,
    Add,
}

pub struct GroupEdit {
    kind: Option<Kind>,
    property: String,
    action: Action,
    number: Option<f64>,
    factor: f64,
    sum: f64,
    text: Option<String>,
    /// Properties at a revision of the project.
    attributes: (u64, Vec<Attribute>),
    /// Selected IDs per kind, with the hash of the selection.
    chosen: (u64, Vec<(Kind, HashSet<String>)>),
    preview: Option<Preview>,
}

struct Preview {
    key: u64,
    now: Spread,
    /// The changed project and what is different in it.
    after: Option<(Model, Effect)>,
}

impl GroupEdit {
    pub fn new() -> Self {
        Self {
            kind: None,
            property: String::new(),
            action: Action::Set,
            number: None,
            factor: 1.0,
            sum: 0.0,
            text: None,
            attributes: (0, Vec::new()),
            chosen: (0, Vec::new()),
            preview: None,
        }
    }

    fn sync(&mut self, s: &State) {
        if self.attributes.0 != s.doc.revision() {
            self.attributes = (s.doc.revision(), attributes::all(s.doc.model()));
        }
        let key = egui::util::hash(&s.doc.selection);
        if self.chosen.0 != key {
            let mut kinds: Vec<(Kind, HashSet<String>)> = Vec::new();
            for e in &s.doc.selection {
                match kinds.last_mut() {
                    Some((k, ids)) if *k == e.kind => _ = ids.insert(e.id.clone()),
                    _ => kinds.push((e.kind, HashSet::from([e.id.clone()]))),
                }
            }
            kinds.retain(|(k, _)| self.attributes.1.iter().any(|a| a.kind == *k));
            self.chosen = (key, kinds);
        }
        let kinds = &self.chosen.1;
        if self.kind.is_none_or(|k| kinds.iter().all(|(x, _)| *x != k)) {
            self.kind = kinds.iter().max_by_key(|(_, ids)| ids.len()).map(|(k, _)| *k);
        }
        if let Some(kind) = self.kind
            && !self.attributes.1.iter().any(|a| a.kind == kind && a.name == self.property)
            && let Some(first) = self.attributes.1.iter().find(|a| a.kind == kind)
        {
            self.property.clone_from(&first.name);
            self.clear();
        }
    }

    fn clear(&mut self) {
        (self.number, self.text, self.factor, self.sum) = (None, None, 1.0, 0.0);
    }

    fn change(&self, is_number: bool) -> Option<Change> {
        match self.action {
            _ if !is_number => self.text.clone().map(|t| Change::Set(Value::Text(t))),
            Action::Set => self.number.map(|v| Change::Set(Value::Number(Some(v)))),
            Action::Multiply => (self.factor != 1.0).then_some(Change::Multiply(self.factor)),
            Action::Add => (self.sum != 0.0).then_some(Change::Add(self.sum)),
        }
    }

    fn update(&mut self, s: &State) -> Option<&Preview> {
        let (kind, ids) = self.chosen.1.iter().find(|(k, _)| Some(*k) == self.kind)?;
        let a = self.attributes.1.iter().find(|a| a.kind == *kind && a.name == self.property)?;
        let change = self.change(a.is_number);
        let key = egui::util::hash((s.doc.revision(), self.chosen.0, kind, &a.name, format!("{change:?}")));
        if self.preview.as_ref().is_none_or(|p| p.key != key) {
            let now = Spread::of(s.doc.model(), a, ids);
            let after = change.map(|c| {
                let mut model = s.doc.model().clone();
                let effect = attributes::apply(&mut model, a, ids, &c);
                (model, effect)
            });
            self.preview = Some(Preview { key, now, after });
        }
        self.preview.as_ref()
    }
}

impl DialogView for GroupEdit {
    fn name(&self) -> &'static str {
        "group edit"
    }

    fn show(&mut self, ctx: &Context, s: &mut State) -> bool {
        self.sync(s);
        let ready = self.update(s).and_then(|p| p.after.as_ref()).is_some_and(|(_, e)| e.changed > 0 && e.refused.is_none());
        let action = Dialog::new("Edit selected elements", Icon::EDIT, [460.0, 380.0]).accept("Apply", ready).show(ctx, |ui| {
            let Some(kind) = self.kind else {
                note(ui, "Select elements on the map or in the list. This window stays open.");
                if ui.add(Button::new(Command::Query.label()).icon(Command::Query.icon())).clicked() {
                    s.send(Command::Query);
                }
                return;
            };
            let mut f = Form::default();
            let sizes: Vec<(Kind, usize)> = self.chosen.1.iter().map(|(k, ids)| (*k, ids.len())).collect();
            let size = |k: Kind| sizes.iter().find(|(x, _)| *x == k).map_or(0, |(_, n)| *n);
            let count = |k: Kind| {
                let n = size(k);
                format!("{n} {}", if n == 1 { k.name() } else { k.plural() }.to_lowercase())
            };
            let mut chosen = kind;
            if sizes.len() > 1 {
                f.choice(ui, "Elements", &mut chosen, sizes.iter().map(|(k, _)| *k), |k| count(*k));
            } else {
                fact(ui, "Elements", count(kind), "");
            }
            self.kind = Some(chosen);
            let names: Vec<String> = self.attributes.1.iter().filter(|a| a.kind == kind).map(|a| a.name.clone()).collect();
            let mut property = self.property.clone();
            f.choice(ui, "Property", &mut property, names, Clone::clone);
            if property != self.property {
                self.property = property;
                self.clear();
            }
            let Some(a) = self.attributes.1.iter().find(|a| a.kind == kind && a.name == self.property) else { return };
            // Other properties have other fields; none may take over the text typed for the last one.
            ui.push_id((kind, &a.name), |ui| {
                if a.is_number {
                    f.row(ui, "Change", |ui| {
                        segmented(ui, &mut self.action, &[(Action::Set, "Set to"), (Action::Multiply, "Multiply by"), (Action::Add, "Add")])
                    });
                }
                match self.action {
                    _ if !a.options.is_empty() => {
                        let options = a.options.iter().map(|(stored, _)| Some(stored.clone()));
                        f.choice(ui, "New value", &mut self.text, options, |t| t.as_ref().map_or("Choose a value".into(), |t| a.shown(t)));
                    }
                    _ if !a.is_number => {
                        let mut text = self.text.clone().unwrap_or_default();
                        f.checked(ui, "New value", &mut text, "", one_line);
                        if text != self.text.clone().unwrap_or_default() {
                            self.text = Some(text);
                        }
                    }
                    Action::Set => f.optional(ui, "New value", &mut self.number, "", &a.unit, a.range.clone()),
                    Action::Multiply => f.number(ui, "Factor", &mut self.factor, "", ANY),
                    Action::Add => f.number(ui, "Amount", &mut self.sum, &a.unit, ANY),
                }
                ui.add_space(8.0);
                let Some(p) = self.preview.as_ref() else { return };
                fact(ui, "Now", p.now.describe(a), "");
                let Some((_, e)) = &p.after else {
                    fact(ui, "Afterwards", "no change", "");
                    return;
                };
                let after = match () {
                    _ if e.refused.is_some() => "not possible".into(),
                    _ if e.changed == 0 => "no change".into(),
                    _ => e.after.describe(a),
                };
                fact(ui, "Afterwards", after, "");
                ui.add_space(4.0);
                if let Some(why) = &e.refused {
                    message(ui, Severity::Warning, why.as_str());
                    return;
                }
                note(ui, format!("{} of {} get a new value.", e.changed, count(kind)));
                if e.skipped > 0 {
                    note(ui, format!("{} have no value of their own, so there is nothing to change. Use \"Set to\" for them.", e.skipped));
                }
                if p.now.elements < size(kind) {
                    note(ui, "The others do not have this property.");
                }
            });
        });
        if action == DialogAction::Accept
            && let Some((model, e)) = self.preview.take().and_then(|p| p.after)
        {
            let what = format!("{} of {} {}", self.property, e.changed, self.kind.map_or("elements", Kind::plural).to_lowercase());
            s.doc.replace_model(&what, model);
        }
        action == DialogAction::None
    }
}
