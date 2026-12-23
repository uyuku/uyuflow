//! Customary roughness values of new and used pipes, offered for selection. They are textbook values without a single
//! source, so the program never applies one by itself.

use egui::{Popup, Ui};
use openbridge_egui::{Button, Icon};
use uyuflow_core::epanet::model::HeadlossFormula;
use uyuflow_core::util::fmt_num;

use super::form::note;

pub struct Material {
    name: &'static str,
    /// Hazen-Williams C, roughness height in mm, Manning's n.
    values: Option<(f64, f64, f64)>,
    /// Manning's n of sewers and channels.
    sewer: Option<f64>,
}

const fn pipe(name: &'static str, c: f64, mm: f64, n: f64) -> Material {
    Material { name, values: Some((c, mm, n)), sewer: None }
}

const fn sewer(name: &'static str, n: f64) -> Material {
    Material { name, values: None, sewer: Some(n) }
}

const MATERIALS: [Material; 17] = [
    pipe("PVC, HDPE", 150.0, 0.0015, 0.009),
    pipe("Ductile iron, cement lined", 140.0, 0.03, 0.011),
    pipe("Ductile iron, unlined", 130.0, 0.25, 0.013),
    pipe("Steel, new, welded", 130.0, 0.045, 0.012),
    pipe("Concrete, smooth", 130.0, 0.3, 0.013),
    pipe("Cast iron, new", 130.0, 0.26, 0.013),
    pipe("Cast iron, over 20 years", 100.0, 1.5, 0.015),
    pipe("Galvanized iron", 120.0, 0.15, 0.014),
    pipe("Asbestos cement", 140.0, 0.025, 0.011),
    sewer("PVC, HDPE", 0.010),
    sewer("Concrete, smooth", 0.013),
    sewer("Concrete, rough", 0.015),
    sewer("Vitrified clay", 0.013),
    sewer("Ductile iron", 0.013),
    sewer("Brick", 0.016),
    sewer("Corrugated metal", 0.024),
    sewer("Earth channel, clean", 0.025),
];

impl Material {
    pub fn for_epanet(&self, formula: HeadlossFormula, si: bool) -> Option<f64> {
        let (c, mm, n) = self.values?;
        Some(match formula {
            HeadlossFormula::HazenWilliams => c,
            // 10⁻³ ft; rounded because the source values have two digits.
            HeadlossFormula::DarcyWeisbach if !si => (mm / 0.3048 * 1e4).round() / 1e4,
            HeadlossFormula::DarcyWeisbach => mm,
            HeadlossFormula::ChezyManning => n,
        })
    }

    pub const fn for_sewer(&self) -> Option<f64> {
        self.sewer
    }
}

/// Button with a list of materials. Returns the chosen roughness.
pub fn menu(ui: &mut Ui, value: impl Fn(&Material) -> Option<f64>) -> Option<f64> {
    let mut chosen = None;
    let button = ui.add(Button::flat("Typical roughness").trailing(Icon::CHEVRON_DOWN));
    Popup::menu(&button).show(|ui| {
        note(ui, "Customary values. Confirm them for your pipes.");
        for m in &MATERIALS {
            if let Some(v) = value(m)
                && ui.button(format!("{}   {}", m.name, fmt_num(v))).clicked()
            {
                chosen = Some(v);
            }
        }
    });
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_follow_the_formula_and_units() {
        let pvc = &MATERIALS[0];
        assert_eq!(pvc.for_epanet(HeadlossFormula::HazenWilliams, false), Some(150.0));
        assert_eq!(pvc.for_epanet(HeadlossFormula::DarcyWeisbach, true), Some(0.0015));
        // 0.0015 mm = 0.0000049 ft
        assert_eq!(pvc.for_epanet(HeadlossFormula::DarcyWeisbach, false), Some(0.0049));
        assert_eq!(pvc.for_sewer(), None);
        assert_eq!(MATERIALS.iter().filter(|m| m.for_sewer().is_some()).count(), 8);
    }
}
