//! Limits in force, resolved once from the design basis and the options.

use super::manning::slope_for_full_velocity;
use super::{Alignment, Cleansing, DesignError, LimitUsed, Options, Show};
use crate::analysis::standards::{Criterion, DesignSettings, Source};
use crate::export::boq::TrenchRules;
use crate::swmm::model::SwmmModel;
use crate::util::fmt_trim;

/// A diameter of the list with what depends on it.
#[derive(Debug, Clone)]
pub(super) struct Size {
    pub d: f64,
    pub n: f64,
    pub flattest: f64,
    pub steepest: f64,
    pub spacing: f64,
}

#[derive(Debug, Clone)]
pub(super) struct Limits {
    /// In rising order, never empty.
    pub sizes: Vec<Size>,
    pub cover: f64,
    pub min_depth: f64,
    pub depth: f64,
    pub fill: f64,
    pub slowest: f64,
    pub fastest: f64,
    pub drop: f64,
    pub manhole: Option<f64>,
    pub freeboard: f64,
    pub alignment: Alignment,
    pub cleansing: Cleansing,
    pub trench: TrenchRules,
    pub used: Vec<LimitUsed>,
}

impl Limits {
    pub fn new(m: &SwmmModel, o: &Options) -> Result<Self, DesignError> {
        let basis: &DesignSettings = &m.settings.design;
        let show = Show(m.options.flow_units);
        let mut used = Vec::new();
        let mut get = |c: Criterion| -> Result<f64, DesignError> {
            let r = basis.resolve(c);
            let v = r.value.filter(|v| v.is_finite() && *v > 0.0);
            let v = v.ok_or_else(|| DesignError::Limits(format!("enter a value for \"{}\"", c.display_name())))?;
            let value = match c.unit() {
                "m" => show.length(v),
                "mm" => show.diameter(v),
                "m/s" => show.velocity(v),
                _ => fmt_trim(v, 2),
            };
            used.push(LimitUsed { name: c.display_name().into(), value, source: r.source });
            Ok(v)
        };
        let least = get(Criterion::MinSewerDiameter)?;
        let cover = get(Criterion::SewerCover)?;
        let depth = get(Criterion::MaxManholeDepth)?;
        let fill = get(Criterion::MaxFullness)?;
        let slowest = get(Criterion::MinSewerVelocity)?;
        let fastest = get(Criterion::MaxSewerVelocity)?;
        let drop = get(Criterion::DropThreshold)?;
        let manhole = get(Criterion::ManholeDiameter).ok();
        if fill > 1.0 {
            return Err(DesignError::Limits(format!("the greatest fullness {} is above 1", fmt_trim(fill, 2))));
        }

        let mut list = o.diameters_mm.clone().unwrap_or_else(|| basis.sewer_diameters_mm.clone());
        list.retain(|d| d.is_finite() && *d >= least - 0.5);
        list.sort_by(f64::total_cmp);
        list.dedup();
        let mut sizes = Vec::with_capacity(list.len());
        for mm in list {
            let material = basis.sewer_material(mm).filter(|x| x.manning_n > 0.0);
            let n = material.ok_or_else(|| DesignError::Limits(format!("add a sewer material for {}", show.diameter(mm))))?.manning_n;
            let d = mm / 1000.0;
            let (table, steepest, source) = basis.slope_limits(mm);
            let flattest = table.max(slope_for_full_velocity(d, n, slowest));
            if flattest >= steepest {
                return Err(DesignError::Limits(format!(
                    "{} needs a slope of {} for the least velocity, but at most {} is allowed",
                    show.diameter(mm), show.slope(flattest), show.slope(steepest)
                )));
            }
            let spacing = basis.manhole_spacing(mm);
            if sizes.is_empty() {
                used.push(LimitUsed {
                    name: format!("Slope of {}", show.diameter(mm)),
                    value: format!("{} to {}", show.slope(flattest), show.slope(steepest)),
                    source,
                });
                let value = spacing.value.map_or_else(|| "not limited".into(), |v| show.length(v));
                used.push(LimitUsed { name: format!("Manhole spacing at {}", show.diameter(mm)), value, source: spacing.source.clone() });
            }
            let spacing = spacing.value.filter(|v| *v > 0.0).unwrap_or(f64::INFINITY);
            sizes.push(Size { d, n, flattest, steepest, spacing });
        }
        let Some(smallest) = sizes.first() else {
            return Err(DesignError::Limits(format!("the diameter list has no size of at least {}", show.diameter(least))));
        };
        let min_depth = o.min_depth_m.filter(|v| v.is_finite()).unwrap_or(0.0);
        if depth <= min_depth.max(cover + smallest.d) {
            return Err(DesignError::Limits(format!(
                "the greatest depth {} leaves no room for the cover of {}", show.length(depth), show.length(cover)
            )));
        }
        for (name, v) in [("Least invert depth", o.min_depth_m), ("Freeboard below the rim", o.freeboard_m)] {
            if let Some(v) = v.filter(|v| *v > 0.0) {
                used.push(LimitUsed { name: name.into(), value: show.length(v), source: Source::Engineer(String::new()) });
            }
        }
        Ok(Self {
            sizes, cover, min_depth, depth, fill, slowest, fastest, drop, manhole,
            freeboard: o.freeboard_m.filter(|v| v.is_finite()).unwrap_or(0.0).max(0.0),
            alignment: o.alignment,
            cleansing: o.cleansing,
            trench: m.settings.rates.trench.clone(),
            used,
        })
    }

    /// Highest pipe invert that keeps the cover at a ground level.
    pub fn highest(&self, ground: f64, d: f64) -> f64 {
        ground - (self.cover + d).max(self.min_depth)
    }

    /// Listed size of a pipe, if it has one.
    pub fn size(&self, d: f64) -> Option<&Size> {
        self.sizes.iter().find(|s| (s.d - d).abs() < 5e-4)
    }

    /// Rise of a pipe above the outgoing one at which their crowns or inverts are level.
    pub fn step(&self, outgoing: f64, incoming: f64) -> f64 {
        match self.alignment {
            Alignment::Crown => (outgoing - incoming).max(0.0),
            Alignment::Invert => 0.0,
        }
    }
}
