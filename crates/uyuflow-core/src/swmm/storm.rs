//! Design storms from the rainfall statistics of a station, by the alternating block method.
//!
//! The statistics (depth, duration and frequency) are always entered by the engineer. Rainfall differs so much from
//! place to place that a built-in value would be wrong nearly everywhere.

use super::model::{RainGage, RainSource, SwmmElementKind, SwmmModel, TimeSeries, TimeSeriesEntry};

/// Rainfall of one return period.
#[derive(Debug, Clone, PartialEq)]
pub enum Rainfall {
    /// Duration in minutes and depth in mm or inches.
    Depths(Vec<(f64, f64)>),
    /// Mean intensity in mm/h or in/h over `t` minutes: `i = a / (t + b)^c`.
    Formula { a: f64, b: f64, c: f64 },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Storm {
    pub rainfall: Rainfall,
    pub duration_min: u32,
    pub step_min: u32,
    /// Place of the greatest block, 0 = at the start, 1 = at the end.
    pub peak: f64,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum StormError {
    #[error("Enter at least two durations with their rainfall")]
    TooFew,
    #[error("Durations and depths must be greater than 0")]
    NotPositive,
    #[error("The duration of {0} min is entered twice")]
    Repeated(f64),
    #[error("{longer} min have less rain than {shorter} min; the depth has to grow with the duration")]
    Falling { shorter: f64, longer: f64 },
    #[error("The mean intensity over {longer} min is greater than over {shorter} min; it has to fall with the duration")]
    Rising { shorter: f64, longer: f64 },
    #[error("The time step is {step} min, but the shortest duration entered is {shortest} min")]
    StepTooShort { step: u32, shortest: f64 },
    #[error("The storm lasts {duration} min, but the longest duration entered is {longest} min")]
    TooLong { duration: u32, longest: f64 },
    #[error("The duration has to be a multiple of the time step, at least two steps and at most 2000")]
    Steps,
    #[error("In i = a / (t + b)^c, a has to be greater than 0, b at least 0 and c between 0 and 1")]
    Formula,
}

impl Rainfall {
    /// Refuses statistics that no station can have, which are mostly typing errors.
    pub fn check(&self) -> Result<(), StormError> {
        match self {
            Self::Formula { a, b, c } => {
                let fine = a.is_finite() && *a > 0.0 && b.is_finite() && *b >= 0.0 && *c > 0.0 && *c <= 1.0;
                fine.then_some(()).ok_or(StormError::Formula)
            }
            Self::Depths(rows) => {
                if rows.iter().any(|(t, d)| !(t.is_finite() && d.is_finite() && *t > 0.0 && *d > 0.0)) {
                    return Err(StormError::NotPositive);
                }
                if rows.len() < 2 {
                    return Err(StormError::TooFew);
                }
                for w in sorted(rows).windows(2) {
                    let ((shorter, d0), (longer, d1)) = (w[0], w[1]);
                    if shorter == longer {
                        return Err(StormError::Repeated(shorter));
                    }
                    if d1 < d0 {
                        return Err(StormError::Falling { shorter, longer });
                    }
                    if d1 / longer > d0 / shorter * (1.0 + 1e-9) {
                        return Err(StormError::Rising { shorter, longer });
                    }
                }
                Ok(())
            }
        }
    }

    /// Greatest depth within `t` minutes; between two entered durations on a straight line in logarithmic scales, as
    /// such curves are usually drawn.
    fn depth(&self, t: f64) -> f64 {
        match self {
            Self::Formula { a, b, c } => a / (t + b).powf(*c) * t / 60.0,
            Self::Depths(rows) => {
                let rows = sorted(rows);
                let i = rows.partition_point(|r| r.0 < t).clamp(1, rows.len() - 1);
                let ((t0, d0), (t1, d1)) = (rows[i - 1], rows[i]);
                let part = (t / t0).ln() / (t1 / t0).ln();
                (d0.ln() + part * (d1 / d0).ln()).exp()
            }
        }
    }
}

fn sorted(rows: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut rows = rows.to_vec();
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    rows
}

impl Storm {
    /// Depth in each time step. Every duration around the peak has the depth of the statistics.
    pub fn blocks(&self) -> Result<Vec<f64>, StormError> {
        self.rainfall.check()?;
        let (duration, step) = (self.duration_min, self.step_min);
        if step == 0 || !duration.is_multiple_of(step) || !(2..=2000).contains(&(duration / step)) {
            return Err(StormError::Steps);
        }
        if let Rainfall::Depths(rows) = &self.rainfall {
            let rows = sorted(rows);
            let (shortest, longest) = (rows[0].0, rows[rows.len() - 1].0);
            if f64::from(step) < shortest {
                return Err(StormError::StepTooShort { step, shortest });
            }
            if f64::from(duration) > longest {
                return Err(StormError::TooLong { duration, longest });
            }
        }
        let n = (duration / step) as usize;
        let total: Vec<f64> = (0..=n).map(|i| if i == 0 { 0.0 } else { self.rainfall.depth(f64::from(step) * i as f64) }).collect();
        let mut growth: Vec<f64> = total.windows(2).map(|w| w[1] - w[0]).collect();
        // Between entered points the growth can rise a little; the greatest belongs to the peak.
        growth.sort_by(|a, b| b.total_cmp(a));
        let peak = (self.peak.clamp(0.0, 1.0) * (n - 1) as f64).round() as usize;
        let mut out = vec![0.0; n];
        let (mut left, mut right) = (peak, peak + 1);
        for (i, d) in growth.into_iter().enumerate() {
            // Alternately after and before the peak, until one side is full.
            let after = i > 0 && right < n && (i % 2 == 1 || left == 0);
            if after {
                out[right] = d;
                right += 1;
            } else {
                if i > 0 {
                    left -= 1;
                }
                out[left] = d;
            }
        }
        Ok(out)
    }

    /// Entries of a time series with the intensity from each time on.
    pub fn entries(&self) -> Result<Vec<TimeSeriesEntry>, StormError> {
        let per_hour = 60.0 / f64::from(self.step_min.max(1));
        let time = |i: usize| {
            let t = i as u32 * self.step_min;
            format!("{}:{:02}", t / 60, t % 60)
        };
        let blocks = self.blocks()?;
        let n = blocks.len();
        let round = |v: f64| (v * 1e4).round() / 1e4;
        let rain = blocks.into_iter().enumerate().map(|(i, d)| TimeSeriesEntry::new(time(i), round(d * per_hour)));
        Ok(rain.chain([TimeSeriesEntry::new(time(n), 0.0)]).collect())
    }

    /// Stores the storm as time series `id` and lets the gages use it; a project without a gage gets one. Returns the
    /// gages.
    pub fn assign(&self, m: &mut SwmmModel, id: &str, gages: &[String]) -> Result<Vec<String>, StormError> {
        let series = TimeSeries { id: id.to_owned(), entries: self.entries()?, file: None };
        match m.time_series.iter_mut().find(|t| t.id.eq_ignore_ascii_case(id)) {
            Some(t) => *t = series,
            None => m.time_series.push(series),
        }
        let mut gages = gages.to_vec();
        if m.rain_gages.is_empty() {
            let id = m.next_id(SwmmElementKind::RainGage);
            m.rain_gages.push(RainGage {
                id: id.clone(),
                format: String::new(),
                interval: String::new(),
                snow_catch: 1.0,
                source: RainSource::TimeSeries(String::new()),
                position: None,
            });
            gages = vec![id];
        }
        for g in m.rain_gages.iter_mut().filter(|g| gages.contains(&g.id)) {
            g.format = "INTENSITY".into();
            g.interval = format!("{}:{:02}", self.step_min / 60, self.step_min % 60);
            g.source = RainSource::TimeSeries(id.to_owned());
        }
        Ok(gages)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::swmm::model::SwmmFlowUnit;

    fn storm(rainfall: Rainfall) -> Storm {
        Storm { rainfall, duration_min: 60, step_min: 10, peak: 0.5 }
    }

    /// Depths of `i = 96.6 / (t^0.97 + 13.9)` in inches per hour, a published curve for ten years in Denver.
    fn denver() -> Vec<(f64, f64)> {
        (1..=12).map(|i| f64::from(i) * 10.0).map(|t: f64| (t, 96.6 / (t.powf(0.97) + 13.9) * t / 60.0)).collect()
    }

    #[test]
    fn blocks_agree_with_a_calculation_by_hand() {
        let s = Storm { rainfall: Rainfall::Depths(denver()), duration_min: 120, step_min: 10, peak: 0.45 };
        let b = s.blocks().unwrap();
        let hand = [0.024, 0.033, 0.050, 0.084, 0.178, 0.693, 0.308, 0.117, 0.063, 0.040, 0.028, 0.021];
        assert_eq!(b.len(), hand.len());
        assert!(b.iter().zip(&hand).all(|(a, b)| (a - b).abs() < 0.0006), "{b:?}");
    }

    #[test]
    fn every_duration_around_the_peak_has_its_depth() {
        let r = Rainfall::Formula { a: 1200.0, b: 12.0, c: 0.8 };
        for peak in [0.0, 0.3, 0.5, 1.0] {
            let s = Storm { peak, duration_min: 180, step_min: 5, ..storm(r.clone()) };
            let b = s.blocks().unwrap();
            assert!((b.iter().sum::<f64>() - r.depth(180.0)).abs() < 1e-9);
            for k in 1..=b.len() {
                let most = b.windows(k).map(|w| w.iter().sum::<f64>()).fold(0.0, f64::max);
                assert!((most - r.depth(5.0 * k as f64)).abs() < 1e-9, "{k} steps, peak at {peak}");
            }
        }
    }

    #[test]
    fn typing_errors_are_named() {
        let depths = |r: &[(f64, f64)]| storm(Rainfall::Depths(r.to_vec())).blocks().unwrap_err();
        assert_eq!(depths(&[(10.0, 5.0)]), StormError::TooFew);
        assert_eq!(depths(&[(10.0, 5.0), (60.0, 0.0)]), StormError::NotPositive);
        assert_eq!(depths(&[(10.0, 5.0), (10.0, 6.0)]), StormError::Repeated(10.0));
        assert_eq!(depths(&[(60.0, 5.0), (10.0, 6.0)]), StormError::Falling { shorter: 10.0, longer: 60.0 });
        assert_eq!(depths(&[(10.0, 5.0), (60.0, 60.0)]), StormError::Rising { shorter: 10.0, longer: 60.0 });
        assert_eq!(depths(&[(15.0, 5.0), (60.0, 12.0)]), StormError::StepTooShort { step: 10, shortest: 15.0 });
        assert_eq!(depths(&[(10.0, 5.0), (30.0, 12.0)]), StormError::TooLong { duration: 60, longest: 30.0 });
        assert_eq!(storm(Rainfall::Formula { a: 0.0, b: 0.0, c: 0.5 }).blocks().unwrap_err(), StormError::Formula);
        let odd = Storm { step_min: 7, ..storm(Rainfall::Formula { a: 100.0, b: 0.0, c: 0.5 }) };
        assert_eq!(odd.blocks().unwrap_err(), StormError::Steps);
    }

    #[test]
    fn the_engine_rains_what_was_entered() {
        let mut m = SwmmModel::sample_gravity_sewer();
        assert_eq!(m.options.flow_units, SwmmFlowUnit::Lps);
        let s = storm(Rainfall::Depths(vec![(10.0, 9.0), (30.0, 16.0), (60.0, 21.0)]));
        let gages = s.assign(&mut m, "STORM-10Y", &[]).unwrap();
        assert_eq!(gages.len(), 1);
        assert_eq!(m.rain_gages[0].interval, "0:10");
        // Again: replaced, not doubled.
        s.assign(&mut m, "storm-10y", &gages).unwrap();
        assert_eq!(m.time_series.iter().filter(|t| t.id.eq_ignore_ascii_case("storm-10y")).count(), 1);
        let depth: f64 = m.time_series.last().unwrap().entries.iter().map(|e| e.value / 6.0).sum();
        assert!((depth - 21.0).abs() < 1e-3, "{depth}");
    }
}
