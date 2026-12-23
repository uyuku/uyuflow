use egui::{Context, RichText, Ui};
use egui_extras::{Column, TableBuilder};
use openbridge_egui::{
    Button, Dialog, DialogAction, Icon, Severity, choice, message, metrics_of, palette, property, section, segmented,
    semibold, switch, tag,
};
use uyuflow_core::analysis::standards::{Criterion, DesignSettings, DesignStandard, MainMaterial, Override, SewerMaterial, Source};
use uyuflow_core::util::fmt_trim;

use super::DialogView;
use crate::document::Model;
use crate::fields;
use crate::state::State;

pub struct Standards {
    draft: DesignSettings,
    drainage: bool,
}

impl Standards {
    pub fn new(s: &State) -> Self {
        Self { draft: s.doc.model().settings().design.clone(), drainage: matches!(s.doc.model(), Model::Swmm(_)) }
    }

    fn general(&mut self, ui: &mut Ui) {
        let d = &mut self.draft;
        let mut standard = d.standard;
        property(ui, "Standard", |ui| {
            choice(ui, "standard", &mut standard, DesignStandard::ALL.iter().copied(), |s| s.display_name().into())
        });
        if standard != d.standard {
            change_standard(d, standard);
        }
        property(ui, "Design population", |ui| {
            let mut n = d.population.map(f64::from);
            if fields::optional(ui, "population", &mut n, "not set", "people", 1.0..=1e8) {
                d.population = n.map(|v| v.round() as u32);
            }
        });
        if !self.drainage {
            property(ui, "Buildings", |ui| switch(ui, &mut d.tall_buildings, "Over 3 floors"));
        }
    }

    fn limits(&mut self, ui: &mut Ui) {
        let p = palette(ui.ctx());
        let row = metrics_of(ui.ctx()).control + 4.0;
        let rows: Vec<_> = self.draft.table().into_iter().filter(|(c, _)| c.is_water_supply() != self.drainage).collect();
        TableBuilder::new(ui)
            .id_salt(("limits", self.drainage))
            .striped(true)
            .vscroll(false)
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .column(Column::exact(230.0))
            .column(Column::exact(130.0))
            .column(Column::remainder().clip(true))
            .header(row, |mut h| {
                for t in ["Limit", "Value", "Source"] {
                    h.col(|ui| _ = ui.label(semibold(t)));
                }
            })
            .body(|mut body| {
                for (c, resolved) in rows {
                    body.row(row, |mut r| {
                        r.col(|ui| _ = ui.label(c.display_name()));
                        let standard = self.draft.standard_value(c);
                        let own = self.draft.overrides.get(&c).cloned();
                        r.col(|ui| {
                            let hint = standard.value.map_or_else(|| "enter".into(), |v| fmt_trim(v, 4));
                            let mut v = own.as_ref().map(|o| o.value);
                            let range = if c == Criterion::MaxFullness { 0.01..=1.0 } else { 0.0..=1e6 };
                            if fields::optional(ui, (c.as_str(), "value"), &mut v, &hint, c.unit(), range) {
                                match v {
                                    Some(value) => {
                                        let reference = own.clone().map(|o| o.reference).unwrap_or_default();
                                        self.draft.overrides.insert(c, Override { value, reference });
                                    }
                                    None => _ = self.draft.overrides.remove(&c),
                                }
                            }
                        });
                        r.col(|ui| match self.draft.overrides.get_mut(&c) {
                            Some(o) => {
                                if ui.add(Button::icon_only(Icon::UNDO, "Use the value of the standard")).clicked() {
                                    self.draft.overrides.remove(&c);
                                } else {
                                    fields::text(ui, (c.as_str(), "ref"), &mut o.reference, "Reason or reference");
                                }
                            }
                            None => {
                                if resolved.source == Source::Missing {
                                    tag(ui, Severity::Caution, "No value");
                                }
                                let text = RichText::new(resolved.source.to_string()).color(p.element_neutral);
                                ui.add(egui::Label::new(text).truncate()).on_hover_text(resolved.source.to_string());
                            }
                        });
                    });
                }
            });
    }

    fn sizes(&mut self, ui: &mut Ui) {
        let d = &mut self.draft;
        let list = if self.drainage { &mut d.sewer_diameters_mm } else { &mut d.water_diameters_mm };
        section(ui, "Pipe sizes for design");
        property(ui, "Diameters, mm", |ui| {
            let text = list.iter().map(|v| fmt_trim(*v, 1)).collect::<Vec<_>>().join("; ");
            let align = egui::Align2::LEFT_CENTER;
            if let Some(v) = fields::parsed(ui, ("sizes", self.drainage), &text, "", "", align, parse_sizes) {
                *list = v;
            }
        });
        section(ui, "Pipe materials for design");
        if self.drainage {
            let rows = d.sewer_materials.iter_mut().map(|m| (&mut m.up_to_mm, &mut m.label, &mut m.manning_n));
            if let Some(i) = materials(ui, "Manning n", 0.005..=0.05, rows.collect()) {
                d.sewer_materials.remove(i);
            }
            if ui.add(Button::new("Add material").icon(Icon::WIDGET_ADD)).clicked() {
                d.sewer_materials.push(SewerMaterial { up_to_mm: 1000.0, label: "New material".into(), manning_n: 0.013 });
            }
        } else {
            let rows = d.main_materials.iter_mut().map(|m| (&mut m.up_to_mm, &mut m.label, &mut m.hazen_williams));
            if let Some(i) = materials(ui, "Hazen-Williams C", 40.0..=160.0, rows.collect()) {
                d.main_materials.remove(i);
            }
            if ui.add(Button::new("Add material").icon(Icon::WIDGET_ADD)).clicked() {
                d.main_materials.push(MainMaterial { up_to_mm: 1000.0, label: "New material".into(), hazen_williams: 130.0 });
            }
        }
    }
}

/// Lists that were not edited follow the new standard; the engineer's own values stay.
fn change_standard(d: &mut DesignSettings, to: DesignStandard) {
    let (old, new) = (DesignSettings::new(d.standard), DesignSettings::new(to));
    d.standard = to;
    if d.water_diameters_mm == old.water_diameters_mm {
        d.water_diameters_mm = new.water_diameters_mm;
    }
    if d.sewer_diameters_mm == old.sewer_diameters_mm {
        d.sewer_diameters_mm = new.sewer_diameters_mm;
    }
    if d.main_materials == old.main_materials {
        d.main_materials = new.main_materials;
    }
    if d.sewer_materials == old.sewer_materials {
        d.sewer_materials = new.sewer_materials;
    }
}

fn parse_sizes(s: &str) -> Result<Vec<f64>, String> {
    let words = s.split([';', ' ']).filter(|w| !w.is_empty());
    let mut v = words
        .map(|w| fields::parse_typed(w).filter(|v| (10.0..=5000.0).contains(v)).ok_or(format!("“{w}” is not a diameter in mm")))
        .collect::<Result<Vec<_>, _>>()?;
    v.sort_by(f64::total_cmp);
    v.dedup();
    if v.is_empty() { Err("Enter at least one diameter".into()) } else { Ok(v) }
}

/// Returns the row to delete.
fn materials(
    ui: &mut Ui, coefficient: &str, range: std::ops::RangeInclusive<f64>, rows: Vec<(&mut f64, &mut String, &mut f64)>,
) -> Option<usize> {
    let mut delete = None;
    let several = rows.len() > 1;
    egui::Grid::new(coefficient).num_columns(4).spacing([10.0, 4.0]).show(ui, |ui| {
        for t in ["Up to", "Material", coefficient, ""] {
            ui.label(semibold(t));
        }
        ui.end_row();
        let cell = |ui: &mut Ui, w: f32, add: &mut dyn FnMut(&mut Ui)| {
            ui.allocate_ui(egui::vec2(w, 0.0), |ui| ui.horizontal(|ui| add(ui)));
        };
        for (i, (up_to, label, c)) in rows.into_iter().enumerate() {
            cell(ui, 120.0, &mut |ui| _ = fields::number(ui, ("up", i), up_to, "mm", 10.0..=10_000.0));
            cell(ui, 200.0, &mut |ui| _ = fields::text(ui, ("name", i), label, "Name"));
            cell(ui, 120.0, &mut |ui| _ = fields::number(ui, ("c", i), c, "", range.clone()));
            if ui.add_enabled(several, Button::icon_only(Icon::DELETE, "Remove material")).clicked() {
                delete = Some(i);
            }
            ui.end_row();
        }
    });
    delete
}

impl DialogView for Standards {
    fn name(&self) -> &'static str {
        "Design standards"
    }

    fn show(&mut self, ctx: &Context, s: &mut State) -> bool {
        let changed = self.draft != s.doc.model().settings().design;
        let action = Dialog::new(self.name(), Icon::BOOK, [760.0, 640.0]).accept("Apply", changed).show(ctx, |ui| {
            segmented(ui, &mut self.drainage, &[(false, "Water supply"), (true, "Drainage")]);
            ui.add_space(4.0);
            self.general(ui);
            section(ui, "Limits");
            let missing = self.draft.table().iter().filter(|(c, r)| c.is_water_supply() != self.drainage && r.value.is_none()).count();
            if missing > 0 {
                let what = if missing == 1 { "1 limit has".into() } else { format!("{missing} limits have") };
                message(ui, Severity::Caution, format!("{what} no published value. Checks that need it are skipped until you enter one."));
            }
            self.limits(ui);
            self.sizes(ui);
        });
        if action == DialogAction::Accept {
            let draft = self.draft.clone();
            s.doc.edit_settings("Design standards", None, |p| p.design = draft);
        }
        action == DialogAction::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_lists_are_checked_and_sorted() {
        assert_eq!(parse_sizes("200; 100 150;100"), Ok(vec![100.0, 150.0, 200.0]));
        assert_eq!(parse_sizes("62,5"), Ok(vec![62.5]));
        assert!(parse_sizes("100; abc").unwrap_err().contains("abc"));
        assert!(parse_sizes(" ").is_err());
    }

    #[test]
    fn own_lists_survive_a_change_of_standard() {
        let mut d = DesignSettings::new(DesignStandard::Ilbank);
        d.water_diameters_mm = vec![123.0];
        d.overrides.insert(Criterion::MinPressure, Override { value: 25.0, reference: String::new() });
        change_standard(&mut d, DesignStandard::TenStates);
        let new = DesignSettings::new(DesignStandard::TenStates);
        assert_eq!((d.water_diameters_mm.as_slice(), &d.sewer_diameters_mm), (&[123.0][..], &new.sewer_diameters_mm));
        assert_eq!(d.value(Criterion::MinPressure), Some(25.0));
    }
}
