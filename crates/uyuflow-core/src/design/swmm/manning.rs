//! Manning flow in circular pipes that run part full. Metres, m³/s, slope as drop over run.

/// Depth ratio of the greatest discharge; a fuller circular pipe carries less.
const BEST: f64 = 0.938;

/// Flow area and hydraulic radius of a pipe of diameter 1 at the depth ratio `y`.
fn section(y: f64) -> (f64, f64) {
    let t = 2.0 * (1.0 - 2.0 * y.clamp(0.0, 1.0)).acos();
    if t <= 0.0 { (0.0, 0.0) } else { ((t - t.sin()) / 8.0, (1.0 - t.sin() / t) / 4.0) }
}

/// Discharge at the depth ratio `y`.
pub(super) fn flow(d: f64, slope: f64, n: f64, y: f64) -> f64 {
    let (a, r) = section(y);
    a * d * d * (r * d).powf(2.0 / 3.0) * slope.max(0.0).sqrt() / n
}

/// Greatest discharge that keeps the depth ratio at or below `fill`.
pub(super) fn capacity(d: f64, slope: f64, n: f64, fill: f64) -> f64 {
    flow(d, slope, n, fill.min(BEST))
}

/// Root of the rising function `f` in `lo..=hi`, clamped to the ends.
fn solve(mut lo: f64, mut hi: f64, f: impl Fn(f64) -> f64) -> f64 {
    if f(lo) >= 0.0 {
        return lo;
    }
    for _ in 0..60 {
        let mid = 0.5 * (lo + hi);
        if f(mid) < 0.0 { lo = mid } else { hi = mid }
    }
    hi
}

/// Depth ratio in uniform flow; `None` when the pipe cannot carry `q` with a free surface.
pub(super) fn normal_depth(q: f64, d: f64, slope: f64, n: f64) -> Option<f64> {
    (q <= flow(d, slope, n, BEST)).then(|| solve(0.0, BEST, |y| flow(d, slope, n, y) - q))
}

/// Mean velocity in uniform flow, or of the full pipe when `q` exceeds its capacity.
pub(super) fn velocity(q: f64, d: f64, slope: f64, n: f64) -> f64 {
    if q <= 0.0 {
        return 0.0;
    }
    let y = normal_depth(q, d, slope, n).unwrap_or(1.0);
    q / (section(y).0 * d * d).max(f64::MIN_POSITIVE)
}

/// Slope in `lo..=hi` at which `q` flows with the velocity `v`, which rises with the slope.
pub(super) fn slope_for_velocity(q: f64, d: f64, n: f64, v: f64, lo: f64, hi: f64) -> f64 {
    if q <= 0.0 || velocity(q, d, hi, n) <= v { hi } else { solve(lo, hi, |s| velocity(q, d, s, n) - v) }
}

/// Slope at which the full pipe reaches the velocity `v`.
pub(super) fn slope_for_full_velocity(d: f64, n: f64, v: f64) -> f64 {
    (v * n / (d / 4.0).powf(2.0 / 3.0)).powi(2)
}

/// Fall over a pipe of sloped length `length`, the inverse of `swmm::model::slope_of`.
pub(super) fn fall(slope: f64, length: f64) -> f64 {
    slope * length / (1.0 + slope * slope).sqrt()
}

pub(super) const GRAVITY: f64 = 9.80665;

/// Flow depth and velocity head in uniform flow, m. A pressurised pipe counts as full.
pub(super) fn specific_energy(q: f64, d: f64, slope: f64, n: f64) -> f64 {
    let v = velocity(q, d, slope, n);
    normal_depth(q, d, slope, n).unwrap_or(1.0) * d + v * v / (2.0 * GRAVITY)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_and_half_full_pipes_follow_manning() {
        // Ø300, 1 %, n = 0.013: Q = A/n · (D/4)^(2/3) · √S = 0.070686 / 0.013 · 0.177845 · 0.1.
        let full = flow(0.3, 0.01, 0.013, 1.0);
        assert!((full - 0.096_70).abs() < 1e-4, "{full}");
        // Half full: half the discharge at the same velocity.
        assert!((flow(0.3, 0.01, 0.013, 0.5) / full - 0.5).abs() < 1e-9);
        assert!((velocity(full / 2.0, 0.3, 0.01, 0.013) - full / 0.070_686).abs() < 1e-4);
        // The well-known maximum of 1.076 times the full discharge.
        assert!((capacity(0.3, 0.01, 0.013, 1.0) / full - 1.076).abs() < 1e-3);
        assert!((normal_depth(full / 2.0, 0.3, 0.01, 0.013).unwrap() - 0.5).abs() < 1e-6);
        assert_eq!(normal_depth(full * 1.1, 0.3, 0.01, 0.013), None);
        assert_eq!(velocity(0.0, 0.3, 0.01, 0.013), 0.0);
    }

    #[test]
    fn slopes_for_a_velocity_are_inverse() {
        let s = slope_for_velocity(0.05, 0.3, 0.012, 2.0, 0.001, 0.1);
        assert!((velocity(0.05, 0.3, s, 0.012) - 2.0).abs() < 1e-6);
        assert_eq!(slope_for_velocity(0.05, 0.3, 0.012, 9.0, 0.001, 0.1), 0.1);
        let s = slope_for_full_velocity(0.2, 0.013, 0.61);
        assert!((s - 0.0034).abs() < 1e-4, "{s}");
        assert!((crate::swmm::model::slope_of(fall(0.3, 50.0), 50.0).unwrap() - 0.3).abs() < 1e-12);
    }
}
