//! Right side: properties of the selection, or the look of the map.

use egui::{RichText, ScrollArea, Ui};
use openbridge_egui::{Button, Icon, palette, section, semibold, tabs};

use super::browser::Browser;
use super::{map_style, panel_frame};
use crate::command::Command;
use crate::properties;
use crate::state::State;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Tab {
    #[default]
    Properties,
    Map,
}

#[derive(Default)]
pub struct Inspector {
    tab: Tab,
}

impl Inspector {
    pub fn show(&mut self, ui: &mut Ui, s: &mut State) {
        let p = palette(ui.ctx());
        let panel = egui::Panel::right("inspector").default_size(310.0).size_range(250.0..=560.0).frame(panel_frame(p));
        panel.show(ui, |ui| {
            tabs(ui, &mut self.tab, &[
                (Tab::Properties, Some(Icon::CONFIGURE), "Properties"),
                (Tab::Map, Some(Icon::CHART_LAYERS), "Map"),
            ]);
            ScrollArea::vertical().id_salt(self.tab as u8).auto_shrink([false, false]).show(ui, |ui| match self.tab {
                Tab::Map => map_style::show(ui, s),
                Tab::Properties => selection(ui, s),
            });
        });
    }
}

fn selection(ui: &mut Ui, s: &mut State) {
    if let Some(e) = s.doc.single_selection().cloned() {
        // Editors keep their text per element.
        ui.push_id(&e, |ui| properties::show(ui, s, &e));
        return;
    }
    let p = palette(ui.ctx());
    let kinds = Browser::selected_kinds(&s.doc.selection);
    if kinds.is_empty() {
        ui.add_space(6.0);
        ui.label(semibold("Nothing selected"));
        ui.label(RichText::new("Click an element on the map or in the list.").color(p.element_neutral));
        return;
    }
    ui.add_space(6.0);
    ui.label(semibold(format!("{} elements selected", s.doc.selection.len())));
    for (kind, n) in kinds {
        ui.label(format!("{n} {}", if n == 1 { kind.name() } else { kind.plural() }.to_lowercase()));
    }
    section(ui, "Actions");
    for c in [Command::GroupEdit, Command::ZoomSelection, Command::ReverseLinks, Command::Delete] {
        if ui.add_enabled(c.is_enabled(s), Button::new(c.label()).icon(c.icon())).clicked() {
            s.send(c);
        }
    }
}
