//! Analysis options of the project.

mod epanet;
mod swmm;

use egui::{Context, Ui};
use openbridge_egui::{Dialog, DialogAction, Icon, Severity, message};

use super::DialogView;
use super::draft::Draft;
use crate::document::Model;
use crate::state::State;

pub enum Options {
    Epanet(Draft<epanet::Parts>, epanet::Tab),
    Swmm(Draft<uyuflow_core::swmm::model::SwmmOptions>, swmm::Tab),
}

impl Options {
    pub fn new(s: &State) -> Self {
        let revision = s.doc.revision();
        match s.doc.model() {
            Model::Epanet(m) => Self::Epanet(Draft::new(epanet::Parts::of(m), revision), epanet::Tab::default()),
            Model::Swmm(m) => Self::Swmm(Draft::new(m.options.clone(), revision), swmm::Tab::default()),
        }
    }
}

/// Settings with which the engine would not start.
fn problems(ui: &mut Ui, list: &[String]) {
    for p in list {
        message(ui, Severity::Warning, p.as_str());
    }
    if !list.is_empty() {
        ui.add_space(6.0);
    }
}

/// The engines take every number in the units of the project, so another flow unit changes the meaning of all of them.
fn unit_change(ui: &mut Ui, old: &str, new: &str, other_system: Option<&str>) {
    let more = other_system.map(|t| format!(" {t}")).unwrap_or_default();
    message(ui, Severity::Caution, format!("Flows are read as {new} instead of {old} from now on. The numbers in the project are not converted.{more}"));
}

impl DialogView for Options {
    fn name(&self) -> &'static str {
        "Analysis options"
    }

    fn show(&mut self, ctx: &Context, s: &mut State) -> bool {
        let revision = s.doc.revision();
        let model = s.doc.model().clone();
        let dialog = Dialog::new(self.name(), Icon::CONFIGURE, [620.0, 660.0]);
        match (self, model) {
            (Self::Epanet(draft, tab), Model::Epanet(m)) => {
                draft.follow(revision, || epanet::Parts::of(&m));
                let wrong = draft.value.problems();
                let action = dialog.accept("Apply", draft.can_apply() && wrong.is_empty()).show(ctx, |ui| {
                    draft.notice(ui);
                    problems(ui, &wrong);
                    let base = draft.base().clone();
                    epanet::show(ui, s, &m, &base, &mut draft.value, tab);
                });
                if action == DialogAction::Accept {
                    let parts = draft.value.clone();
                    s.doc.edit_epanet("Analysis options", |m| parts.apply(m));
                }
                action == DialogAction::None
            }
            (Self::Swmm(draft, tab), Model::Swmm(m)) => {
                draft.follow(revision, || m.options.clone());
                let wrong = swmm::problems(&draft.value);
                let action = dialog.accept("Apply", draft.can_apply() && wrong.is_empty()).show(ctx, |ui| {
                    draft.notice(ui);
                    problems(ui, &wrong);
                    swmm::show(ui, &m, &mut draft.value, tab);
                });
                if action == DialogAction::Accept {
                    let options = draft.value.clone();
                    s.doc.edit_swmm("Analysis options", |m| swmm::apply(m, options));
                }
                action == DialogAction::None
            }
            // Another project was opened.
            _ => false,
        }
    }
}
