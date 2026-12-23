//! Position, coordinate system, units and size of the network.

use egui::{Align, Frame, Layout, Margin, RichText, Ui};
use openbridge_egui::palette;
use uyuflow_core::util::fmt_trim;

use crate::command::Command;
use crate::document::Model;
use crate::state::State;

pub fn show(ui: &mut Ui, s: &mut State) {
    let p = palette(ui.ctx());
    let frame = Frame::new().fill(p.container_section).inner_margin(Margin::symmetric(8, 0));
    egui::Panel::bottom("status-bar").exact_size(26.0).resizable(false).frame(frame).show(ui, |ui| {
        ui.horizontal_centered(|ui| {
            let small = |t: String| RichText::new(t).small().color(p.element_neutral);
            let crs = s.doc.crs();
            let at = ui.input(|i| i.pointer.hover_pos()).filter(|q| s.view.rect.contains(*q)).map(|q| s.view.to_model(q));
            let position = at.map(|m| {
                let geo = crs.as_ref().map(|c| c.to_geo(m)).filter(|g| g.is_valid());
                let geo = geo.map(|g| format!("    {:.6}°, {:.6}°", g.lat, g.lon)).unwrap_or_default();
                format!("X {}  Y {}{geo}", fmt_trim(m.x, 2), fmt_trim(m.y, 2))
            });
            ui.label(small(position.unwrap_or_default()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (nodes, links, units) = match s.doc.model() {
                    Model::Epanet(m) => (
                        m.node_count(),
                        m.link_count(),
                        format!("{}, {}", m.hydraulics.flow_units.as_str(), m.hydraulics.headloss.as_str()),
                    ),
                    Model::Swmm(m) => {
                        let o = &m.options;
                        (s.scene.nodes.len(), s.scene.links.len(), format!("{}, {}", o.flow_units, o.routing))
                    }
                };
                ui.label(small(format!("{nodes} nodes, {links} links")));
                ui.separator();
                ui.label(small(units));
                ui.separator();
                ui.spacing_mut().interact_size.y = 20.0;
                let text = crs.map_or_else(|| "No coordinate system".into(), |c| c.display_name());
                let r = ui.add(egui::Button::new(small(text)).frame_when_inactive(false));
                if r.on_hover_text("Coordinate system of the drawing").clicked() {
                    s.send(Command::Coordinates);
                }
            });
        });
    });
}
