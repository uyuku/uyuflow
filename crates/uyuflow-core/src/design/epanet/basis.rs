//! Limits, commercial sizes and unit conversions of one design. Everything here is metric: metres of
//! water, m/s, L/s and millimetres.

use super::{DesignError, Options, Roughness};
use crate::analysis::standards::{Criterion, DesignSettings};
use crate::epanet::model::{EpanetModel, HeadlossFormula, HydraulicOptions, Pipe};
use crate::export::boq::{self, WorkItem};
use crate::units::{FlowUnit, PressureUnit};
use crate::util::fmt_trim;

#[derive(Debug, Clone, Copy)]
pub(super) struct Units {
    pub flow: FlowUnit,
    pressure: PressureUnit,
    /// Metres per length unit, millimetres per diameter unit.
    pub len: f64,
    pub mm: f64,
    /// Specific gravity: metres of pressure per metre of head.
    pub sg: f64,
}

impl Units {
    pub fn new(h: &HydraulicOptions) -> Self {
        let f = h.flow_units;
        Self {
            flow: f, pressure: h.pressure_unit(), len: f.meters_per_length(), mm: f.mm_per_diameter(),
            sg: if h.specific_gravity > 0.0 { h.specific_gravity } else { 1.0 },
        }
    }

    pub fn to_m(self, p: f64) -> f64 {
        self.pressure.to_meters(p)
    }

    pub fn from_m(self, p: f64) -> f64 {
        self.pressure.from_meters(p)
    }

    pub fn pressure_label(self) -> &'static str {
        self.pressure.label()
    }

    /// Texts with the project's units for metric values.
    pub fn show_pressure(self, m: f64) -> String {
        format!("{} {}", fmt_trim(self.from_m(m), 1), self.pressure.label())
    }

    pub fn show_length(self, m: f64) -> String {
        format!("{} {}", fmt_trim(m / self.len, 1), self.flow.length_label())
    }

    pub fn show_flow(self, lps: f64) -> String {
        format!("{} {}", fmt_trim(self.flow.from_lps(lps), 2), self.flow.label())
    }

    pub fn show_diameter(self, mm: f64) -> String {
        format!("{} {}", fmt_trim(mm / self.mm, if self.mm > 1.0 { 2 } else { 0 }), self.flow.diameter_label())
    }

    /// Step to which valve settings are rounded, in metres of water: a value that can be read on a gauge.
    pub fn setting_step(self) -> f64 {
        self.to_m(match self.pressure {
            PressureUnit::Psi | PressureUnit::Feet => 1.0,
            PressureUnit::Kpa => 5.0,
            PressureUnit::Meters => 0.5,
            PressureUnit::Bar => 0.05,
        })
    }
}

/// One commercial size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Size {
    pub mm: f64,
    /// Price per metre laid, or the inner volume per metre when prices are missing.
    pub weight: f64,
}

pub(super) struct Basis {
    pub u: Units,
    pub design: DesignSettings,
    pub p_min: f64,
    pub p_max: f64,
    pub p_set: f64,
    pub v_max: f64,
    pub j_max: f64,
    /// Rising sizes, none below the minimum main diameter.
    pub sizes: Vec<Size>,
    /// Sizes are compared by the project's prices, otherwise by volume.
    pub by_cost: bool,
    /// Listed sizes in mm that are left out because the project has prices, but none for them.
    pub unpriced: Vec<f64>,
    pub formula: HeadlossFormula,
    viscosity: f64,
    roughness: Roughness,
}

impl Basis {
    pub fn new(m: &EpanetModel, o: &Options) -> Result<Self, DesignError> {
        let mut design = m.settings.design.clone();
        design.overrides.extend(o.limits.iter().map(|(c, v)| (*c, v.clone())));
        let need = |c: Criterion| {
            design.value(c).filter(|v| v.is_finite() && *v > 0.0).ok_or_else(|| {
                DesignError::Input(format!("Enter a value above zero for \"{}\" in the design basis.", c.display_name()))
            })
        };
        let (p_min, p_max) = (need(Criterion::MinPressure)?, need(Criterion::MaxStaticPressure)?);
        let (v_min, v_max) = (need(Criterion::MinVelocity)?, need(Criterion::MaxVelocity)?);
        if p_min >= p_max || v_min >= v_max {
            return Err(DesignError::Input("A minimum limit is not below its maximum. Correct the design basis.".into()));
        }
        let least = need(Criterion::MinMainDiameter)?;
        let listed = o.diameters_mm.as_ref().unwrap_or(&design.water_diameters_mm);
        if listed.iter().any(|d| !(d.is_finite() && *d > 0.0)) {
            return Err(DesignError::Input("The list of pipe sizes contains a value that is not above zero.".into()));
        }
        // Half a millimetre covers sizes converted from inches.
        let mut mm: Vec<f64> = listed.iter().copied().filter(|d| *d >= least - 0.5).collect();
        mm.sort_by(f64::total_cmp);
        mm.dedup_by(|a, b| (*a - *b).abs() < 0.1);
        if mm.is_empty() {
            return Err(DesignError::Input(format!(
                "No pipe size in the list reaches the minimum main diameter of {} mm.", fmt_trim(least, 1)
            )));
        }
        let h = &m.hydraulics;
        if o.roughness == Roughness::DesignBasis {
            if h.headloss != HeadlossFormula::HazenWilliams {
                return Err(DesignError::Input(
                    "The design basis has only Hazen-Williams coefficients. Keep the roughness of the pipes.".into(),
                ));
            }
            if let Some(d) = mm.iter().find(|d| design.main_material(**d).is_none()) {
                return Err(DesignError::Input(format!("The design basis has no pipe material for {} mm.", fmt_trim(*d, 1))));
            }
        }
        let u = Units::new(h);
        let priced: Vec<Size> =
            mm.iter().filter_map(|d| Some(Size { mm: *d, weight: price(m, &design, *d)? })).collect();
        let by_cost = !priced.is_empty();
        let volume = |d: f64| std::f64::consts::FRAC_PI_4 * (d / 1000.0).powi(2);
        let unpriced = if by_cost { mm.iter().copied().filter(|d| priced.iter().all(|s| s.mm != *d)).collect() } else {
            Vec::new()
        };
        let sizes = if by_cost { priced } else { mm.iter().map(|d| Size { mm: *d, weight: volume(*d) }).collect() };
        Ok(Self {
            u, p_min, p_max, p_set: need(Criterion::PrvSetting)?, v_max, j_max: need(Criterion::MaxUnitHeadloss)?,
            sizes, by_cost, unpriced, formula: h.headloss,
            // EPANET takes small numbers as m²/s or ft²/s and others relative to water at 20 °C.
            viscosity: if h.viscosity > 1e-3 { h.viscosity * 1.022e-6 } else { h.viscosity * u.len * u.len },
            roughness: o.roughness, design,
        })
    }

    /// Roughness, in project units, of `pipe` when it is laid with the given size.
    pub fn roughness(&self, pipe: &Pipe, mm: f64) -> f64 {
        match self.roughness {
            Roughness::Keep => pipe.roughness,
            Roughness::DesignBasis => self.design.main_material(mm).map_or(pipe.roughness, |x| x.hazen_williams),
        }
    }

    /// Velocity (m/s) and head loss (m/km) for a flow in L/s.
    pub fn friction(&self, lps: f64, mm: f64, roughness: f64) -> (f64, f64) {
        let (q, d) = (lps.abs() / 1000.0, mm / 1000.0);
        let v = q / (std::f64::consts::FRAC_PI_4 * d * d);
        let slope = match self.formula {
            HeadlossFormula::HazenWilliams => 10.667 * (q / roughness).powf(1.852) / d.powf(4.871),
            HeadlossFormula::ChezyManning => 10.294 * (roughness * q).powi(2) / d.powf(16.0 / 3.0),
            HeadlossFormula::DarcyWeisbach => {
                let re = (v * d / self.viscosity.max(1e-9)).max(1.0);
                // Millimetres, or thousandths of a foot.
                let e = roughness * self.u.len / 1000.0;
                let f = if re < 2000.0 { 64.0 / re } else {
                    0.25 / (e / (3.7 * d) + 5.74 / re.powf(0.9)).log10().powi(2)
                };
                f * v * v / (2.0 * 9.81 * d)
            }
        };
        (v, slope * 1000.0)
    }

    pub fn flow_exponent(&self) -> f64 {
        if self.formula == HeadlossFormula::HazenWilliams { 1.852 } else { 2.0 }
    }
}

/// Price of one metre of pipe with its trench, `None` when the pipe itself has no rate.
fn price(m: &EpanetModel, design: &DesignSettings, mm: f64) -> Option<f64> {
    let u = m.hydraulics.flow_units;
    let mut one = EpanetModel::new_project(u, m.hydraulics.headloss);
    one.pipes.push(Pipe { length: 1.0 / u.meters_per_length(), diameter: mm / u.mm_per_diameter(), ..Pipe::default() });
    let bill = boq::for_epanet(&one, design, &m.settings.rates);
    let priced = |l: &boq::BoqLine| l.item != WorkItem::WaterPipe || l.rate.is_some();
    (bill.lines.iter().all(priced) && bill.subtotal() > 0.0).then(|| bill.subtotal())
}
