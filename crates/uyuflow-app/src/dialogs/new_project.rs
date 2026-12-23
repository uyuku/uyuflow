use std::sync::Arc;

use egui::Context;
use openbridge_egui::{Dialog, DialogAction, Icon, Severity, choice, message, property, section, segmented};
use uyuflow_core::epanet::model::{EpanetModel, HeadlossFormula};
use uyuflow_core::swmm::model::{SwmmFlowUnit, SwmmModel};
use uyuflow_core::units::FlowUnit;

use super::DialogView;
use crate::document::{Document, Model};
use crate::state::State;

pub struct NewProject {
    swmm: bool,
    flow: FlowUnit,
    headloss: HeadlossFormula,
    swmm_flow: SwmmFlowUnit,
}

impl Default for NewProject {
    fn default() -> Self {
        Self {
            swmm: false,
            flow: FlowUnit::Lps,
            headloss: HeadlossFormula::HazenWilliams,
            swmm_flow: SwmmFlowUnit::Lps,
        }
    }
}

impl DialogView for NewProject {
    fn name(&self) -> &'static str {
        "New project"
    }

    fn show(&mut self, ctx: &Context, s: &mut State) -> bool {
        let action = Dialog::new(self.name(), Icon::LOG_ADD, [480.0, 330.0]).accept("Create", true).show(ctx, |ui| {
            segmented(ui, &mut self.swmm, &[(false, "Water supply (EPANET)"), (true, "Drainage (SWMM)")]);
            section(ui, "Units");
            if self.swmm {
                property(ui, "Flow units", |ui| {
                    choice(ui, "flow", &mut self.swmm_flow, SwmmFlowUnit::ALL.iter().copied(), |u| u.to_string())
                });
            } else {
                property(ui, "Flow units", |ui| {
                    choice(ui, "flow", &mut self.flow, FlowUnit::ALL.iter().copied(), |u| u.to_string())
                });
                property(ui, "Head loss formula", |ui| {
                    choice(ui, "loss", &mut self.headloss, HeadlossFormula::ALL.iter().copied(), |h| h.display_name().into())
                });
            }
            let si = if self.swmm { self.swmm_flow.is_si() } else { self.flow.is_si() };
            message(ui, Severity::Info, if si { "Lengths in m, diameters in metric units" } else { "Lengths in ft, diameters in US units" });
        });
        if action == DialogAction::Accept {
            let model = if self.swmm {
                Model::Swmm(Arc::new(SwmmModel::new_project(self.swmm_flow)))
            } else {
                Model::Epanet(Arc::new(EpanetModel::new_project(self.flow, self.headloss)))
            };
            s.set_document(Document::new(model));
        }
        action == DialogAction::None
    }
}
