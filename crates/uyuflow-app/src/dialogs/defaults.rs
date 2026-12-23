//! Values and IDs of new elements.

use egui::{Context, Ui};
use openbridge_egui::{Button, Dialog, DialogAction, Icon};
use uyuflow_core::epanet::model::{EpanetModel, ProjectDefaults, validate_id};
use uyuflow_core::swmm::model::{SwmmDefaults, SwmmElementKind, SwmmModel};

use super::DialogView;
use super::draft::Draft;
use crate::document::Model;
use crate::element::Kind;
use crate::properties::epanet::roughness_label;
use crate::properties::form::{ANY, Form, NOT_NEGATIVE, POSITIVE, note};
use crate::properties::{heading, materials, memo};
use crate::state::State;

pub enum Defaults {
    Epanet(Draft<ProjectDefaults>),
    Swmm(Draft<SwmmDefaults>),
}

/// Refuses a prefix that would not give valid IDs.
fn prefix(text: &str, max: usize) -> Result<String, String> {
    let text = text.trim();
    // Room for five digits.
    validate_id(&format!("{text}10000"), max).map_err(|e| e.to_string())?;
    Ok(text.to_owned())
}

fn usual(m: &EpanetModel) -> ProjectDefaults {
    ProjectDefaults::for_units(m.hydraulics.flow_units, m.hydraulics.headloss)
}

fn length_rows(ui: &mut Ui, f: &mut Form, auto: &mut bool, length: &mut f64, unit: &str) {
    f.help("The length also follows when a node or bend is moved.").switch(ui, "Take lengths from the map", auto);
    if !*auto {
        f.number(ui, "Length", length, unit, POSITIVE);
    }
}

impl Defaults {
    pub fn new(s: &State) -> Self {
        match s.doc.model() {
            Model::Epanet(m) => Self::Epanet(Draft::new(m.defaults.clone(), s.doc.revision())),
            Model::Swmm(m) => Self::Swmm(Draft::new(m.defaults.clone(), s.doc.revision())),
        }
    }
}

fn epanet(ui: &mut Ui, m: &EpanetModel, revision: u64, d: &mut ProjectDefaults) {
    let mut f = Form::default();
    let u = m.hydraulics.flow_units;
    let id = |t: &str| prefix(t, EpanetModel::MAX_ID);
    heading(ui, "Beginning of new IDs");
    let rows = [
        (Kind::Junction, &mut d.junction_prefix),
        (Kind::Reservoir, &mut d.reservoir_prefix),
        (Kind::Tank, &mut d.tank_prefix),
        (Kind::Pipe, &mut d.pipe_prefix),
        (Kind::Pump, &mut d.pump_prefix),
        (Kind::Valve, &mut d.valve_prefix),
    ];
    for (kind, text) in rows {
        f.checked(ui, kind.plural(), text, "only a number", id);
    }
    f.help("10 gives J1, J11, J21 and leaves room for later elements.").count(ui, "Count in steps of", &mut d.id_increment, 1..=1000);
    let next = memo(ui, "next EPANET IDs", (revision, format!("{d:?}")), || {
        let m = EpanetModel { defaults: d.clone(), ..m.clone() };
        Kind::EPANET.iter().filter(|k| **k != Kind::Label).filter_map(|k| Some(m.next_id(k.epanet()?))).collect::<Vec<_>>().join(", ")
    });
    note(ui, format!("Next IDs: {next}"));

    heading(ui, "New nodes");
    f.number(ui, "Elevation", &mut d.node_elevation, u.length_label(), ANY);
    f.number(ui, "Tank diameter", &mut d.tank_diameter, u.length_label(), POSITIVE);
    f.number(ui, "Tank height", &mut d.tank_height, u.length_label(), NOT_NEGATIVE);

    heading(ui, "New pipes");
    f.number(ui, "Inner diameter", &mut d.pipe_diameter, u.diameter_label(), POSITIVE);
    let (name, unit) = roughness_label(m);
    f.number(ui, name, &mut d.pipe_roughness, unit, POSITIVE);
    if let Some(v) = materials::menu(ui, |x| x.for_epanet(m.hydraulics.headloss, m.is_si())) {
        d.pipe_roughness = v;
    }
    length_rows(ui, &mut f, &mut d.auto_length, &mut d.pipe_length, u.length_label());
}

fn swmm(ui: &mut Ui, m: &SwmmModel, revision: u64, d: &mut SwmmDefaults) {
    let mut f = Form::default();
    let len = m.options.flow_units.length_label();
    heading(ui, "Beginning of new IDs");
    for kind in Kind::SWMM {
        let Some(k) = kind.swmm() else { continue };
        let mut text = d.prefixes.get(&k).map_or(k.prefix(), String::as_str).to_owned();
        f.checked(ui, kind.plural(), &mut text, "only a number", |t| prefix(t, SwmmModel::MAX_ID));
        if text == k.prefix() {
            d.prefixes.remove(&k);
        } else {
            d.prefixes.insert(k, text);
        }
    }
    f.help("10 gives MH-1, MH-11, MH-21 and leaves room for later elements.").count(ui, "Count in steps of", &mut d.id_increment, 1..=1000);
    let next = memo(ui, "next SWMM IDs", (revision, format!("{d:?}")), || {
        let m = SwmmModel { defaults: d.clone(), ..m.clone() };
        SwmmElementKind::ALL.iter().map(|k| m.next_id(*k)).collect::<Vec<_>>().join(", ")
    });
    note(ui, format!("Next IDs: {next}"));

    heading(ui, "New nodes");
    f.help("For manholes, storage units and flow dividers.").number(ui, "Depth", &mut d.max_depth, len, NOT_NEGATIVE);

    heading(ui, "New conduits");
    f.number(ui, "Diameter", &mut d.diameter, len, POSITIVE);
    f.number(ui, "Manning's n", &mut d.roughness, "", POSITIVE);
    if let Some(v) = materials::menu(ui, materials::Material::for_sewer) {
        d.roughness = v;
    }
    length_rows(ui, &mut f, &mut d.auto_length, &mut d.length, len);
}

impl DialogView for Defaults {
    fn name(&self) -> &'static str {
        "defaults"
    }

    fn show(&mut self, ctx: &Context, s: &mut State) -> bool {
        let revision = s.doc.revision();
        let mut reset = false;
        let dialog = |ready: bool| Dialog::new("Defaults for new elements", Icon::USER_SETTINGS, [480.0, 620.0]).accept("Apply", ready);
        let footer = |ui: &mut Ui| {
            reset = ui.add(Button::new("Usual values")).on_hover_text("Puts the usual values for the units of this project here").clicked();
        };
        let explain = |ui: &mut Ui| _ = note(ui, "Only for elements that you add from now on. They are saved with the project.");
        let action = match (self, s.doc.model().clone()) {
            (Self::Epanet(draft), Model::Epanet(m)) => {
                draft.follow(revision, || m.defaults.clone());
                let action = dialog(draft.can_apply()).show_with_footer(ctx, |ui| {
                    draft.notice(ui);
                    explain(ui);
                    epanet(ui, &m, revision, &mut draft.value);
                }, footer);
                if reset {
                    draft.value = usual(&m);
                }
                if action == DialogAction::Accept {
                    let d = draft.value.clone();
                    s.doc.edit_epanet("Defaults for new elements", |m| m.defaults = d);
                }
                action
            }
            (Self::Swmm(draft), Model::Swmm(m)) => {
                draft.follow(revision, || m.defaults.clone());
                let action = dialog(draft.can_apply()).show_with_footer(ctx, |ui| {
                    draft.notice(ui);
                    explain(ui);
                    swmm(ui, &m, revision, &mut draft.value);
                }, footer);
                if reset {
                    draft.value = SwmmDefaults::for_units(m.is_si());
                }
                if action == DialogAction::Accept {
                    let d = draft.value.clone();
                    s.doc.edit_swmm("Defaults for new elements", |m| m.defaults = d);
                }
                action
            }
            // Another project was opened.
            _ => DialogAction::Close,
        };
        action == DialogAction::None
    }
}

#[cfg(test)]
mod tests {
    use super::prefix;

    #[test]
    fn prefixes_have_to_give_valid_ids() {
        assert_eq!(prefix(" J- ", 31), Ok("J-".into()));
        assert_eq!(prefix("", 31), Ok(String::new()));
        assert!(prefix("New pipe", 31).is_err());
        assert!(prefix("\"", 31).is_err());
        assert!(prefix(&"x".repeat(30), 31).is_err());
    }
}
