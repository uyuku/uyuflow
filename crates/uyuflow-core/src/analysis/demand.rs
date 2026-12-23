//! Consumer demand of an EPANET model as a function of time, without running the solver.

use std::collections::HashMap;

use crate::epanet::model::{EpanetModel, Junction};

/// Demands with patterns and the global multiplier applied, in the project's flow unit.
pub struct Demands<'a> {
    m: &'a EpanetModel,
    patterns: HashMap<&'a str, &'a [f64]>,
}

impl<'a> Demands<'a> {
    pub fn new(m: &'a EpanetModel) -> Self {
        let patterns = m.patterns.iter().filter(|p| !p.multipliers.is_empty());
        Self { m, patterns: patterns.map(|p| (p.id.as_str(), &p.multipliers[..])).collect() }
    }

    /// An empty ID means the default pattern, and a missing default pattern a constant 1.
    fn multipliers(&self, id: &str) -> &'a [f64] {
        let id = if id.is_empty() { &self.m.hydraulics.default_pattern } else { id };
        self.patterns.get(id).copied().unwrap_or(&[1.0])
    }

    fn total(&self, j: &Junction, factor: impl Fn(&[f64]) -> f64) -> f64 {
        let sum: f64 = j.demands.iter().map(|d| d.base * factor(self.multipliers(&d.pattern))).sum();
        sum * self.m.hydraulics.demand_multiplier
    }

    /// Demand `seconds` after the start of the simulation.
    pub fn at(&self, j: &Junction, seconds: i64) -> f64 {
        let t = &self.m.times;
        let period = (seconds + t.pattern_start).max(0) / t.pattern_step.max(1);
        self.total(j, |f| f[period as usize % f.len()])
    }

    /// Mean demand over whole pattern cycles.
    pub fn average(&self, j: &Junction) -> f64 {
        self.total(j, |f| f.iter().sum::<f64>() / f.len() as f64)
    }

    /// Start of the pattern period with the highest total demand and that demand. The first such
    /// period is returned; 0:00 when demand is constant.
    pub fn peak(&self) -> (i64, f64) {
        // Longer simulations repeat what the first periods already show.
        const MAX_PERIODS: i64 = 10_000;
        let (step, shift) = (self.m.times.pattern_step.max(1), self.m.times.pattern_start.max(0));
        let mut best = (0, f64::NEG_INFINITY);
        for i in 0..=(self.m.times.duration.max(0) / step + 1).min(MAX_PERIODS) {
            // Period boundaries are offset when the pattern starts part-way through a period.
            let t = (i * step - shift % step).max(0);
            if t > self.m.times.duration.max(0) {
                break;
            }
            let q: f64 = self.m.junctions.iter().map(|j| self.at(j, t)).sum();
            if q > best.1 + 1e-9 * q.abs() {
                best = (t, q);
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::epanet::model::{Demand, HeadlossFormula, Pattern};
    use crate::geometry::Point2;
    use crate::units::FlowUnit;

    #[test]
    fn patterns_categories_and_the_multiplier_are_applied() {
        let mut m = EpanetModel::new_project(FlowUnit::Lps, HeadlossFormula::HazenWilliams);
        m.patterns = vec![
            Pattern { id: "Gün".into(), multipliers: vec![0.5, 2.0, 1.1], ..Pattern::default() },
            Pattern { id: "D".into(), multipliers: vec![3.0], ..Pattern::default() },
        ];
        m.hydraulics.default_pattern = "D".into();
        m.hydraulics.demand_multiplier = 1.5;
        (m.times.pattern_step, m.times.pattern_start, m.times.duration) = (3600, 1800, 4 * 3600);
        let mut j = Junction::new("J", Point2::new(0.0, 0.0), 0.0);
        j.demands = vec![
            Demand { base: 10.0, pattern: "Gün".into(), ..Demand::default() },
            Demand { base: 1.0, ..Demand::default() },
        ];
        m.junctions.push(j);
        let d = Demands::new(&m);
        let j = &m.junctions[0];
        assert!((d.at(j, 0) - 1.5 * (5.0 + 3.0)).abs() < 1e-12);
        assert!((d.at(j, 1800) - 1.5 * (20.0 + 3.0)).abs() < 1e-12);
        assert!((d.average(j) - 1.5 * (12.0 + 3.0)).abs() < 1e-12);
        assert_eq!(d.peak(), (1800, 34.5));
    }
}
