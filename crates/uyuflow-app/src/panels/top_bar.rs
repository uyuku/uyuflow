//! Menus, the most used actions, the run button and the window buttons.

use egui::{Align, Frame, Label, Layout, Margin, RichText, Ui};
use openbridge_egui::{Button, Icon, Scheme, metrics_of, palette, semibold};

use crate::command::Command::*;
use crate::menu;
use crate::state::State;
use crate::window_bar::{self, WindowBar};

/// Below this width the menus move into one button.
const COMPACT: f32 = 720.0;

pub fn show(ui: &mut Ui, s: &mut State) {
    let (p, m) = (palette(ui.ctx()), metrics_of(ui.ctx()));
    let bar = s.window_bar;
    let right = if bar == WindowBar::Own { 0 } else { 8 };
    let frame = Frame::new().fill(p.container_global).inner_margin(Margin { left: 8, right, top: 0, bottom: 0 });
    egui::Panel::top("top-bar").exact_size(m.top_bar).frame(frame).show(ui, |ui| {
        window_bar::move_area(ui, ui.max_rect());
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            if bar == WindowBar::Own {
                ui.add(Label::new(semibold("uyuflow").size(16.0)).selectable(false));
                ui.add_space(8.0);
                if ui.available_width() < COMPACT + bar.right() { menu::compact(ui, s) } else { menu::bar(ui, s) }
            } else {
                ui.add_space(bar.left(ui.ctx()));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                bar.buttons(ui);
                if bar == WindowBar::Own {
                    ui.add_space(8.0);
                }
                right_side(ui, s);
            });
        });
    });
}

fn right_side(ui: &mut Ui, s: &mut State) {
    let p = palette(ui.ctx());
    ui.spacing_mut().item_spacing.x = 4.0;
    let progress = s.running().map(|t| (t.progress(), t.is_cancelled()));
    if let Some((progress, cancelled)) = progress {
        let text = match progress {
            _ if cancelled => "Stopping".into(),
            Some(f) => format!("Cancel, {:.0} %", f * 100.0),
            None => "Cancel run".to_owned(),
        };
        if ui.add_enabled(!cancelled, Button::new(text).icon(Icon::MEDIA_STOP).min_width(128.0)).clicked()
            && let Some(t) = s.running()
        {
            t.cancel();
        }
    } else {
        let run = Button::raised("Run").icon(Icon::MEDIA_PLAY).min_width(96.0);
        let key = Run.keys(ui.ctx()).unwrap_or_default();
        let tip = format!("Run the simulation ({key})");
        if ui.add_enabled(Run.is_enabled(s), run).on_hover_text(tip).clicked() {
            s.send(Run);
        }
    }
    let wide_mac = s.window_bar == WindowBar::Mac && ui.ctx().content_rect().width() >= 1150.0;
    let actions: &[crate::command::Command] = if wide_mac {
        &[FireFlow, AutoDesign, Altitudes, AutoMap, ToggleBasemap, Review, Redo, Undo, Save, Open]
    } else {
        &[Review, Redo, Undo, Save, Open]
    };
    for &c in actions {
        let base = if c == ToggleBasemap { "Toggle street map".to_owned() } else { c.menu_text(s) };
        let tip = match c.keys(ui.ctx()) {
            Some(k) => format!("{} ({k})", base.trim_end_matches('…')),
            None => base,
        };
        if ui.add_enabled(c.is_enabled(s), Button::icon_only(c.icon(), tip)).clicked() {
            s.send(c);
        }
    }
    let scheme = s.prefs.theme.scheme;
    let r = ui.add(Button::icon_only(scheme_icon(scheme), "Display palette"));
    egui::Popup::menu(&r).show(|ui| {
        for v in Scheme::ALL {
            let icon = scheme_icon(v).image(16.0, p.element_active);
            if ui.add(egui::Button::image_and_text(icon, v.name()).selected(v == scheme)).clicked() {
                s.prefs.theme.scheme = v;
                ui.close();
            }
        }
    });
    let name = format!("{}{}", s.doc.file_stem(), if s.doc.is_dirty() { " •" } else { "" });
    let kind = s.doc.model().engine_name();
    let free = ui.available_rect_before_wrap().shrink2(egui::vec2(8.0, 0.0));
    let layout = Layout::centered_and_justified(egui::Direction::LeftToRight);
    ui.scope_builder(egui::UiBuilder::new().max_rect(free).layout(layout), |ui| {
        ui.add(Label::new(RichText::new(format!("{name}   {kind}")).color(p.element_neutral)).selectable(false).truncate());
    });
}

const fn scheme_icon(s: Scheme) -> Icon {
    match s {
        Scheme::Bright => Icon::PALETTE_DAY_BRIGHT,
        Scheme::Day => Icon::PALETTE_DAY,
        Scheme::Dusk => Icon::PALETTE_DUSK,
        Scheme::Night => Icon::PALETTE_NIGHT,
    }
}
