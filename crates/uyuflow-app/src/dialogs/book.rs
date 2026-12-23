//! Editing a list of named items (curves, patterns, time series): the list on the left, renaming with its references,
//! and applying everything as one step.

use std::collections::BTreeMap;

use egui::{Align, Layout, RichText, ScrollArea, Sense, Ui};
use openbridge_egui::{Button, Icon, Severity, metrics_of, palette};
use uyuflow_core::epanet::model::{EpanetModel, validate_id};
use uyuflow_core::swmm::model::SwmmModel;

use super::draft::Draft;
use super::items::{self, Item};
use crate::document::Model;
use crate::properties::form::Form;
use crate::state::State;

#[derive(Debug, Clone, PartialEq)]
pub struct Named<T> {
    /// ID in the project; `None` for a new item.
    pub origin: Option<String>,
    pub id: String,
    pub body: T,
}

pub struct Book<T> {
    item: Item,
    pub draft: Draft<Vec<Named<T>>>,
    at: usize,
    /// Owners of the references in the project at a revision.
    uses: (u64, BTreeMap<String, Vec<String>>),
    scroll: bool,
}

fn named<T>(list: Vec<(String, T)>) -> Vec<Named<T>> {
    list.into_iter().map(|(id, body)| Named { origin: Some(id.clone()), id, body }).collect()
}

/// New names of items that exist in the project, in an order that also works when two items swap their names.
fn renames<T>(list: &[Named<T>]) -> Vec<(String, String)> {
    let changed: Vec<_> = list.iter().filter_map(|n| n.origin.as_ref().filter(|o| **o != n.id).map(|o| (o, &n.id))).collect();
    let step = |i: usize| format!("\u{1}{i}");
    let away = changed.iter().enumerate().map(|(i, (old, _))| ((*old).clone(), step(i)));
    let back = changed.iter().enumerate().map(|(i, (_, new))| (step(i), (*new).clone()));
    away.chain(back).collect()
}

impl<T: Clone + PartialEq> Book<T> {
    pub fn new(item: Item, list: Vec<(String, T)>, revision: u64) -> Self {
        Self { item, draft: Draft::new(named(list), revision), at: 0, uses: (0, BTreeMap::new()), scroll: true }
    }

    /// Follows the project and goes to the item that was asked for.
    pub fn sync(&mut self, s: &State, list: impl FnOnce() -> Vec<(String, T)>, fresh: impl FnOnce() -> T) {
        self.draft.follow(s.doc.revision(), || named(list()));
        if self.uses.0 != s.doc.revision() {
            self.uses = (s.doc.revision(), items::uses(s.doc.model(), self.item));
        }
        match items::take_request(&s.ctx, self.item) {
            Some(Some(id)) => {
                if let Some(at) = self.draft.value.iter().position(|n| n.origin.as_deref().is_some_and(|o| items::same(s.doc.model(), o, &id))) {
                    self.go(at);
                }
            }
            Some(None) => self.add(fresh()),
            None => {}
        }
        self.at = self.at.min(self.draft.value.len().saturating_sub(1));
    }

    fn go(&mut self, at: usize) {
        (self.at, self.scroll) = (at, true);
    }

    pub fn add(&mut self, body: T) {
        let used: Vec<&str> = self.draft.value.iter().map(|n| n.id.as_str()).collect();
        let id = items::next_id(&used, self.item);
        self.draft.value.push(Named { origin: None, id, body });
        self.go(self.draft.value.len() - 1);
    }

    pub fn current(&mut self) -> Option<&mut Named<T>> {
        self.draft.value.get_mut(self.at)
    }

    /// Items that were added or edited here.
    pub fn edited(&self) -> impl Iterator<Item = &Named<T>> {
        self.draft.value.iter().filter(|n| !self.draft.base().contains(n))
    }

    /// Who refers to the open item.
    pub fn owners(&self, model: &Model) -> &[String] {
        let origin = self.draft.value.get(self.at).and_then(|n| n.origin.as_ref());
        origin.and_then(|o| self.uses.1.get(&items::use_key(model, o))).map_or(&[], Vec::as_slice)
    }

    /// The list with its buttons. `detail` describes an item in a few words, `flawed` marks it.
    pub fn list(
        &mut self, ui: &mut Ui, model: &Model, height: f32, fresh: impl FnOnce() -> T, detail: impl Fn(&T) -> String,
        mut flawed: impl FnMut(&T) -> bool,
    ) {
        let (p, m) = (palette(ui.ctx()), metrics_of(ui.ctx()));
        let noun = self.item.noun();
        let owners = self.owners(model);
        let blocked = match owners {
            [] => None,
            [one] => Some(format!("Used by {one}")),
            [one, rest @ ..] => Some(format!("Used by {one} and {} more", rest.len())),
        };
        ui.horizontal(|ui| {
            if ui.add(Button::flat("New").icon(Icon::WIDGET_ADD)).on_hover_text(format!("New {noun}")).clicked() {
                self.add(fresh());
            }
            let some = !self.draft.value.is_empty();
            if ui.add_enabled(some, Button::icon_only(Icon::CONTENT_COPY, format!("Copy this {noun}"))).clicked() && let Some(n) = self.current() {
                let body = n.body.clone();
                self.add(body);
            }
            let delete = ui.add_enabled(some && blocked.is_none(), Button::icon_only(Icon::DELETE, format!("Delete this {noun}")));
            if let Some(why) = &blocked {
                delete.on_disabled_hover_text(format!("{why}. Remove the reference first."));
            } else if delete.clicked() {
                self.draft.value.remove(self.at);
                self.go(self.at.min(self.draft.value.len().saturating_sub(1)));
            }
        });
        let mut open = None;
        let mut area = ScrollArea::vertical().id_salt(("list", noun)).max_height(height - m.control - 8.0).auto_shrink([false, false]);
        let step = m.row + ui.spacing().item_spacing.y;
        if std::mem::take(&mut self.scroll) {
            area = area.vertical_scroll_offset((self.at as f32 * step - height / 2.0).max(0.0));
        }
        area.show_rows(ui, m.row, self.draft.value.len(), |ui, rows| {
            for i in rows {
                let n = &self.draft.value[i];
                let (rect, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), m.row), Sense::click());
                let selected = i == self.at;
                openbridge_egui::announce_choice(&r, egui::Role::ListBoxOption, selected, n.id.as_str());
                let look = if selected { &p.selected } else { &p.flat };
                let (bg, _, text) = look.at(true, r.hovered(), r.is_pointer_button_down_on());
                ui.painter().rect_filled(rect, 4.0, bg);
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(egui::vec2(8.0, 0.0))));
                child.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if flawed(&n.body) {
                        let (at, _) = ui.allocate_exact_size(egui::Vec2::splat(16.0), Sense::hover());
                        Icon::WARNING.paint(ui, at, if selected { text } else { Severity::Caution.color(p) });
                    }
                    let info = RichText::new(detail(&n.body)).small().color(if selected { text } else { p.element_neutral });
                    ui.add(egui::Label::new(info).selectable(false));
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(egui::Label::new(RichText::new(&n.id).color(text)).truncate().selectable(false));
                    });
                });
                if r.clicked() {
                    open = Some(i);
                }
            }
        });
        if let Some(i) = open {
            self.at = i;
        }
    }

    /// Field for the ID of the open item.
    pub fn name_row(&mut self, ui: &mut Ui, f: &mut Form, model: &Model) {
        let swmm = matches!(model, Model::Swmm(_));
        let taken: Vec<String> = self.draft.value.iter().enumerate().filter(|(i, _)| *i != self.at).map(|(_, n)| n.id.clone()).collect();
        let at = self.at;
        let Some(n) = self.draft.value.get_mut(at) else { return };
        ui.push_id(at, |ui| {
            f.checked(ui, "ID", &mut n.id, "", |t| {
                let max = if swmm { SwmmModel::MAX_ID } else { EpanetModel::MAX_ID };
                let id = validate_id(t.trim(), max).map_err(|e| e.to_string())?;
                let same = |o: &String| if swmm { o.eq_ignore_ascii_case(id) } else { o == id };
                if taken.iter().any(same) { Err(format!("{id} exists already")) } else { Ok(id.to_owned()) }
            });
        });
    }

    /// The edited list and the changed IDs for [`retarget`](items::retarget_epanet).
    fn result(&self) -> (Vec<(String, String)>, Vec<(String, T)>) {
        (renames(&self.draft.value), self.draft.value.iter().map(|n| (n.id.clone(), n.body.clone())).collect())
    }

    pub fn apply_epanet(&self, s: &mut State, label: &str, write: impl FnOnce(&mut EpanetModel, Vec<(String, T)>)) {
        let (renames, list) = self.result();
        let item = self.item;
        s.doc.edit_epanet(label, |m| {
            renames.iter().for_each(|(old, new)| items::retarget_epanet(m, item, old, new));
            write(m, list);
        });
    }

    pub fn apply_swmm(&self, s: &mut State, label: &str, write: impl FnOnce(&mut SwmmModel, Vec<(String, T)>)) {
        let (renames, list) = self.result();
        let item = self.item;
        s.doc.edit_swmm(label, |m| {
            renames.iter().for_each(|(old, new)| items::retarget_swmm(m, item, old, new));
            write(m, list);
        });
    }
}

/// Height that is visible below the cursor in a dialog.
pub fn visible_height(ui: &Ui) -> f32 {
    (ui.clip_rect().bottom() - ui.cursor().top() - 6.0).max(260.0)
}

/// Text for a project without items.
pub fn empty(ui: &mut Ui, item: Item, purpose: &str) {
    ui.add_space(24.0);
    ui.vertical_centered(|ui| {
        ui.label(openbridge_egui::semibold(format!("No {} yet", item.plural())));
        ui.label(RichText::new(purpose).color(palette(ui.ctx()).element_neutral));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swapped_names_keep_their_references() {
        let list = [("A", "B"), ("B", "A"), ("C", "C")].map(|(o, i)| Named { origin: Some(o.into()), id: i.into(), body: () });
        let mut refs = vec!["A".to_owned(), "B".to_owned(), "C".to_owned()];
        for (old, new) in renames(&list) {
            refs.iter_mut().filter(|r| **r == old).for_each(|r| r.clone_from(&new));
        }
        assert_eq!(refs, ["B", "A", "C"]);
    }

    #[test]
    fn new_items_get_free_names_and_only_edited_ones_are_listed() {
        let mut b = Book::new(Item::Curve, vec![("C1".into(), 1), ("C2".into(), 2)], 1);
        b.add(3);
        assert_eq!(b.current().unwrap().id, "C3");
        assert_eq!(b.edited().count(), 1);
        b.at = 0;
        b.current().unwrap().body = 5;
        assert_eq!(b.edited().map(|n| n.id.as_str()).collect::<Vec<_>>(), ["C1", "C3"]);
    }
}
