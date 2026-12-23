use egui::{Context, Sense};
use openbridge_egui::{Dialog, DialogAction, Icon, metrics_of, palette, semibold};

use super::DialogView;
use crate::command::Command;
use crate::document::Document;
use crate::element::Kind;
use crate::state::State;

pub const SAMPLES: [(&str, &str, Kind, &[u8]); 5] = [
    (
        "EPANET showcase",
        "Booster pump, tank, control valves, rules and chlorine decay over 24 h",
        Kind::Tank,
        include_bytes!("../../../../assets/samples/uyuflow_EPANET_Showcase.inp"),
    ),
    (
        "SWMM showcase",
        "Storm sewer with subcatchments, storage, a lift station and a 2D flood surface",
        Kind::Subcatchment,
        include_bytes!("../../../../assets/samples/uyuflow_SWMM_Showcase.inp"),
    ),
    ("Net1", "EPA example: chlorine decay in a small looped network", Kind::Junction, include_bytes!("../../../../assets/samples/Net1.inp")),
    ("Net2", "EPA example: 55-hour fluoride tracer study", Kind::Pipe, include_bytes!("../../../../assets/samples/Net2.inp")),
    ("Net3", "EPA example: two sources, three tanks, source tracing", Kind::Reservoir, include_bytes!("../../../../assets/samples/Net3.inp")),
];

/// The projects that come with the application.
#[derive(Default)]
pub struct Samples;

impl DialogView for Samples {
    fn name(&self) -> &'static str {
        "Open sample"
    }

    fn show(&mut self, ctx: &Context, s: &mut State) -> bool {
        let mut chosen = None;
        let action = Dialog::new(self.name(), Icon::DATABASE, [500.0, 380.0]).show(ctx, |ui| {
            let p = palette(ui.ctx());
            for (i, (title, about, kind, _)) in SAMPLES.iter().enumerate() {
                let width = ui.available_width();
                let (rect, r) = ui.allocate_exact_size(egui::vec2(width, metrics_of(ui.ctx()).control + 24.0), Sense::click());
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, *title));
                let (bg, _, _) = p.flat.at(true, r.hovered(), r.is_pointer_button_down_on());
                ui.painter().rect_filled(rect, 4.0, bg);
                if r.has_focus() {
                    ui.painter().rect_stroke(rect, 4.0, egui::Stroke::new(2.0, p.border_focus), egui::StrokeKind::Inside);
                }
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(egui::vec2(8.0, 6.0))));
                child.horizontal(|ui| {
                    ui.add(kind.icon().image(24.0, p.element_active));
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.label(semibold(*title));
                        ui.label(egui::RichText::new(*about).color(p.element_neutral));
                    });
                });
                if r.clicked() {
                    chosen = Some(i);
                }
            }
        });
        if let Some(i) = chosen {
            match Document::from_bytes(SAMPLES[i].3) {
                Ok(mut doc) => {
                    doc.name = Some(SAMPLES[i].0.into());
                    s.set_document(doc);
                    s.send(Command::Run);
                }
                Err(e) => s.toast(openbridge_egui::Severity::Alarm, e),
            }
        }
        action == DialogAction::None && chosen.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_open_without_problems() {
        for (name, _, _, bytes) in SAMPLES {
            let doc = Document::from_bytes(bytes).unwrap();
            assert!(doc.issues.is_empty(), "{name}: {:?}", doc.issues);
            assert!(!doc.model().is_empty(), "{name}");
        }
    }
}
