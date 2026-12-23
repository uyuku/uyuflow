use egui::{Context, RichText, Ui};
use openbridge_egui::{Dialog, DialogAction, Icon, palette, section, semibold};
use uyuflow_core::epanet::engine::EpanetEngine;
use uyuflow_core::swmm::engine::SwmmEngine;

use super::DialogView;
use crate::command::Command;
use crate::state::State;

pub struct Shortcuts;

const MOUSE: &[(&str, &str)] = &[
    ("Zoom", "Wheel, or pinch on a touchpad"),
    ("Pan", "Drag with the right or middle button, or hold Space"),
    ("Select", "Click; with Shift or Ctrl to add and remove"),
    ("Select an area", "Drag on empty map"),
    ("Move elements", "Drag a selected node"),
    ("Finish a pipe or area", "Click the last node, or press Enter"),
    ("Element menu", "Right click"),
    ("Time steps", "Left and right arrow on the time bar"),
];

fn keys(ui: &mut Ui, id: &str, rows: impl Iterator<Item = (String, String)>) {
    let p = palette(ui.ctx());
    egui::Grid::new(id).num_columns(2).spacing([24.0, 5.0]).striped(true).min_col_width(200.0).show(ui, |ui| {
        for (what, how) in rows {
            ui.label(what);
            ui.label(RichText::new(how).color(p.element_neutral));
            ui.end_row();
        }
    });
}

impl DialogView for Shortcuts {
    fn name(&self) -> &'static str {
        "Shortcuts"
    }

    fn show(&mut self, ctx: &Context, _: &mut State) -> bool {
        let action = Dialog::new(self.name(), Icon::INPUT_KEYBOARD, [560.0, 600.0]).show(ctx, |ui| {
            section(ui, "Keyboard");
            let name = |c: &Command| c.label().trim_end_matches('…').to_owned();
            keys(ui, "keys", Command::WITH_SHORTCUT.iter().filter_map(|c| Some((name(c), c.keys(ctx)?))));
            section(ui, "Mouse");
            keys(ui, "mouse", MOUSE.iter().map(|(a, b)| ((*a).into(), (*b).into())));
        });
        action == DialogAction::None
    }
}

pub struct About;

const PARTS: &[(&str, &str, &str)] = &[
    ("EPANET engine", "MIT", "https://github.com/OpenWaterAnalytics/EPANET"),
    ("SWMM engine", "MIT and public domain", "https://github.com/OpenWaterAnalytics/Stormwater-Management-Model"),
    ("OpenBridge design system", "Apache 2.0", "https://www.openbridge.no"),
    ("Noto Sans", "SIL OFL 1.1", "https://github.com/notofonts/latin-greek-cyrillic"),
    ("egui", "MIT or Apache 2.0", "https://github.com/emilk/egui"),
    ("OpenStreetMap data", "ODbL", "https://www.openstreetmap.org/copyright"),
];

/// `20306` → `2.3.6` (EPANET, `base` 100) or `52004` → `5.2.4` (SWMM, `base` 1000).
fn engine_version(v: i32, base: i32) -> String {
    format!("{}.{}.{}", v / 10_000, v % 10_000 / base, v % base)
}

impl DialogView for About {
    fn name(&self) -> &'static str {
        "About uyuflow"
    }

    fn show(&mut self, ctx: &Context, s: &mut State) -> bool {
        let p = palette(ctx);
        let action = Dialog::new(self.name(), Icon::INFO, [520.0, 490.0]).show(ctx, |ui| {
            ui.label(semibold(format!("uyuflow {}", env!("CARGO_PKG_VERSION"))).size(20.0));
            ui.label("Water supply and drainage networks");
            ui.label(RichText::new("© Necdet Omer BARUT, MIT licence").color(p.element_neutral));
            ui.add_space(4.0);
            let engines = format!(
                "EPANET {}, SWMM {}",
                engine_version(EpanetEngine::version(), 100),
                engine_version(SwmmEngine::version(), 1000)
            );
            ui.label(engines);
            if !s.graphics.is_empty() {
                ui.label(RichText::new(format!("Drawn by {}", s.graphics)).color(p.element_neutral));
            }
            section(ui, "Built with");
            egui::Grid::new("parts").num_columns(2).spacing([24.0, 5.0]).show(ui, |ui| {
                for (name, licence, url) in PARTS {
                    ui.hyperlink_to(*name, *url);
                    ui.label(RichText::new(*licence).color(p.element_neutral));
                    ui.end_row();
                }
            });
            section(ui, "Responsibility");
            ui.label(
                "Results depend on the data entered. A qualified engineer must check them before they are used for design \
                 or construction.",
            );
        });
        action == DialogAction::None
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn engine_versions_are_readable() {
        assert_eq!(super::engine_version(20306, 100), "2.3.6");
        assert_eq!(super::engine_version(52004, 1000), "5.2.4");
    }
}
