//! Charts, tables, profiles and the report below the map.

use egui::{Align, Layout, Ui};
use openbridge_egui::{Button, Icon, palette, tabs};

use super::panel_frame;
use crate::results::{chart::ChartView, profile::ProfileView, report, table::TableView};
use crate::state::{BottomTab, State};

#[derive(Default)]
pub struct Bottom {
    pub chart: ChartView,
    pub table: TableView,
    pub profile: ProfileView,
    report: report::ReportView,
}

impl Bottom {
    pub fn show(&mut self, ui: &mut Ui, s: &mut State) {
        let p = palette(ui.ctx());
        let most = (ui.available_height() - 180.0).max(160.0);
        let panel = egui::Panel::bottom("results").resizable(true).default_size(300.0).size_range(140.0..=most);
        panel.frame(panel_frame(p)).show(ui, |ui| {
            ui.horizontal(|ui| {
                let icon = |i| (ui.available_width() > 470.0).then_some(i);
                let options = [
                    (BottomTab::Chart, icon(Icon::TIME_SERIES), "Chart"),
                    (BottomTab::Table, icon(Icon::TABLE), "Table"),
                    (BottomTab::Profile, icon(Icon::PROFILE), "Profile"),
                    (BottomTab::Report, icon(Icon::REPORT), "Report"),
                ];
                tabs(ui, &mut s.bottom_tab, &options);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let close_tip = if cfg!(target_os = "macos") { "Close results panel (Cmd+3)" } else { "Close results panel (Ctrl+3)" };
                    if ui.add(Button::icon_only(Icon::CLOSE, close_tip)).clicked() {
                        s.show_bottom = false;
                    }
                });
            });
            ui.add_space(2.0);
            match s.bottom_tab {
                BottomTab::Chart => self.chart.show(ui, s),
                BottomTab::Table => self.table.show(ui, s),
                BottomTab::Profile => self.profile.show(ui, s),
                BottomTab::Report => self.report.show(ui, s),
            }
        });
    }
}
