use egui::{Context, TextEdit, Ui};
use openbridge_egui::{Density, Dialog, DialogAction, Icon, Scheme, Severity, choice, message, property, section, switch};
use uyuflow_core::geo::map_settings::{ElevationProvider, MapSettings, OverpassMode, PUBLIC_OVERPASS_NOTE};

use super::DialogView;
use crate::fields;
use crate::state::State;

/// Settings of the program, not of the project. Changes apply at once.
pub struct Settings;

fn secret(ui: &mut Ui, label: &str, value: &mut String) {
    property(ui, label, |ui| {
        let r = ui.add(TextEdit::singleline(value).password(true).hint_text("none").desired_width(f32::INFINITY));
        ui.ctx().accesskit_node_builder(r.id, |n| n.set_label(label));
    });
}

fn display(ui: &mut Ui, s: &mut State) {
    let t = &mut s.prefs.theme;
    property(ui, "Palette", |ui| choice(ui, "palette", &mut t.scheme, Scheme::ALL.iter().copied(), |v| v.name().into()));
    property(ui, "Control size", |ui| {
        choice(ui, "density", &mut t.density, [Density::Compact, Density::Touch], |d| match d {
            Density::Compact => "Compact".into(),
            Density::Touch => "Large, for touch screens".into(),
        })
    });
    property(ui, "Text and control scale", |ui| {
        let mut percent = (s.prefs.ui_scale * 100.0).round() as u32;
        let steps = [80, 90, 100, 110, 125, 150, 175, 200];
        if choice(ui, "scale", &mut percent, steps, |v| format!("{v} %")) {
            s.prefs.ui_scale = percent as f32 / 100.0;
        }
    });
    property(ui, "Recovery copy", |ui| {
        choice(ui, "autosave", &mut s.prefs.autosave_minutes, [0, 1, 2, 5, 10, 20], |v| match v {
            0 => "Off".into(),
            1 => "Every minute".into(),
            v => format!("Every {v} minutes"),
        })
    });
}

fn services(ui: &mut Ui, m: &mut MapSettings) {
    section(ui, "Street map");
    property(ui, "Tile address", |ui| fields::text(ui, "tiles", &mut m.tile_url, "https://…/{z}/{x}/{y}.png"));
    property(ui, "Credit shown on the map", |ui| fields::text(ui, "credit", &mut m.tile_attribution, "© …"));

    section(ui, "Street data for network generation (Overpass)");
    let mut own = m.overpass_mode == OverpassMode::Custom;
    property(ui, "Server", |ui| {
        if switch(ui, &mut own, "Use an own server").changed() {
            m.overpass_mode = if own { OverpassMode::Custom } else { OverpassMode::Public };
        }
    });
    if own {
        property(ui, "Server address", |ui| fields::text(ui, "overpass", &mut m.overpass_url, "https://…/api/interpreter"));
        secret(ui, "Access key", &mut m.overpass_key);
    } else {
        message(ui, Severity::Info, PUBLIC_OVERPASS_NOTE);
    }

    section(ui, "Ground elevations");
    property(ui, "Service", |ui| {
        choice(ui, "elevation", &mut m.elevation_provider, ElevationProvider::ALL.iter().copied(), |p| p.display_name().into())
    });
    if m.elevation_provider == ElevationProvider::Google {
        secret(ui, "Google key", &mut m.google_key);
    }
    message(ui, Severity::Info, m.elevation_provider.note());
    for p in m.problems() {
        message(ui, Severity::Caution, p);
    }
    if !m.google_key.is_empty() || !m.overpass_key.is_empty() {
        message(ui, Severity::Info, "Keys are stored unencrypted in the settings file of your user account, and never in project files.");
    }
}

impl DialogView for Settings {
    fn name(&self) -> &'static str {
        "Settings"
    }

    fn show(&mut self, ctx: &Context, s: &mut State) -> bool {
        let action = Dialog::new(self.name(), Icon::SETTINGS, [600.0, 620.0]).show(ctx, |ui| {
            section(ui, "Display");
            display(ui, s);
            services(ui, &mut s.prefs.map);
        });
        action == DialogAction::None
    }
}
