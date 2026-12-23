//! Duty point, wet well cycle, power, suction and surge screening of a lift station.

use super::*;
use crate::geometry::Point2;
use crate::swmm::model::{StorageShape, SwmmElementKind, SwmmModel};

const G: f64 = 9.80665;
/// Kinematic viscosity the SWMM engine uses (1.1e-5 ft²/s), so that design and simulation agree.
const NU: f64 = 1.1e-5 * 0.3048 * 0.3048;
/// Specific weight of water, kN/m³.
const GAMMA: f64 = G;

/// Pressure pipe between the pumps and the discharge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ForceMain {
    pub length_m: f64,
    pub diameter_m: f64,
    /// Hazen-Williams C or roughness height in mm.
    pub roughness: f64,
    pub minor_k: f64,
    pub equation: ForceMainEquation,
}

impl ForceMain {
    pub fn velocity(&self, q_lps: f64) -> f64 {
        q_lps / 1000.0 / (std::f64::consts::PI * self.diameter_m * self.diameter_m / 4.0)
    }

    /// Volume of the filled pipe, m³.
    pub fn volume(&self) -> f64 {
        std::f64::consts::FRAC_PI_4 * self.diameter_m * self.diameter_m * self.length_m
    }

    /// Friction loss in m.
    pub fn friction(&self, q_lps: f64) -> f64 {
        if q_lps <= 0.0 {
            return 0.0;
        }
        let (q, l, d) = (q_lps / 1000.0, self.length_m, self.diameter_m);
        match self.equation {
            ForceMainEquation::HazenWilliams => 10.67 * l * (q / self.roughness).powf(1.852) / d.powf(4.8704),
            ForceMainEquation::DarcyWeisbach => {
                let v = self.velocity(q_lps);
                friction_factor(v * d / NU, self.roughness / 1000.0 / d) * l / d * v * v / (2.0 * G)
            }
        }
    }

    pub fn minor(&self, q_lps: f64) -> f64 {
        self.minor_k * self.velocity(q_lps).powi(2) / (2.0 * G)
    }

    /// Head the pumps must deliver, m.
    pub fn head(&self, static_lift_m: f64, q_lps: f64) -> f64 {
        static_lift_m + self.friction(q_lps) + self.minor(q_lps)
    }
}

/// Swamee-Jain, with the engine's linear transition between laminar and turbulent flow.
fn friction_factor(re: f64, relative_roughness: f64) -> f64 {
    let turbulent = |re: f64| 0.25 / (relative_roughness / 3.7 + 5.74 / re.powf(0.9)).log10().powi(2);
    match re.max(10.0) {
        re if re <= 2000.0 => 64.0 / re,
        re if re < 4000.0 => 0.032 + (turbulent(4000.0) - 0.032) * (re - 2000.0) / 2000.0,
        re => turbulent(re),
    }
}

/// Operating point of a group of equal pumps in parallel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DutyPoint {
    pub flow_lps: f64,
    pub flow_per_pump_lps: f64,
    pub head_m: f64,
    pub friction_m: f64,
    pub minor_m: f64,
    pub velocity: f64,
}

/// Why pump and system curve do not meet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NoDuty {
    /// Even at its smallest listed flow the pump delivers less head than the system needs.
    TooLittleHead { pump_head_m: f64, needed_m: f64 },
    /// The pump still has head to spare at the last point of its curve.
    BeyondCurve { last_flow_lps: f64 },
}

/// Value of a piecewise linear curve with rising x; `None` outside its range.
fn interpolate(points: impl Iterator<Item = (f64, f64)>, x: f64) -> Option<f64> {
    let mut last: Option<(f64, f64)> = None;
    for (bx, by) in points {
        if x == bx {
            return Some(by);
        }
        if x < bx {
            let (ax, ay) = last?;
            return Some(ay + (by - ay) * (x - ax) / (bx - ax));
        }
        last = Some((bx, by));
    }
    None
}

/// Duty point of `pumps` running pumps against `static_lift_m`. The curve must be free of
/// [`PumpCurve::problems`].
pub fn duty_point(curve: &PumpCurve, pumps: u32, main: &ForceMain, static_lift_m: f64) -> Result<DutyPoint, NoDuty> {
    let s = curve.sorted();
    let n = f64::from(pumps.max(1));
    let (Some(first), Some(last)) = (s.first(), s.last()) else {
        return Err(NoDuty::TooLittleHead { pump_head_m: 0.0, needed_m: static_lift_m });
    };
    let surplus = |p: PumpPoint| p.head_m - main.head(static_lift_m, p.flow_lps * n);
    if surplus(*first) <= 0.0 {
        return Err(NoDuty::TooLittleHead { pump_head_m: first.head_m, needed_m: main.head(static_lift_m, first.flow_lps * n) });
    }
    if surplus(*last) > 0.0 {
        return Err(NoDuty::BeyondCurve { last_flow_lps: last.flow_lps * n });
    }
    // The surplus falls strictly along the curve, so exactly one segment holds the crossing.
    let i = s.windows(2).position(|w| surplus(w[1]) <= 0.0).unwrap_or(0);
    let (a, b) = (s[i], s[i + 1]);
    let (mut lo, mut hi) = (0.0, 1.0);
    let at = |t: f64| PumpPoint { flow_lps: a.flow_lps + (b.flow_lps - a.flow_lps) * t, head_m: a.head_m + (b.head_m - a.head_m) * t };
    for _ in 0..60 {
        let mid = 0.5 * (lo + hi);
        if surplus(at(mid)) > 0.0 { lo = mid } else { hi = mid }
    }
    let q1 = at(0.5 * (lo + hi)).flow_lps;
    let q = q1 * n;
    Ok(DutyPoint {
        flow_lps: q,
        flow_per_pump_lps: q1,
        head_m: main.head(static_lift_m, q),
        friction_m: main.friction(q),
        minor_m: main.minor(q),
        velocity: main.velocity(q),
    })
}

/// Pumps that start at one level, all of them stopping at the common stop level.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stage {
    /// Running pumps once this level is reached.
    pub pumps: u32,
    pub start_depth_m: f64,
    /// Volume between the stop level and this start level.
    pub volume_m3: f64,
    pub flow_lps: f64,
}

/// Time between two starts in seconds at a constant inflow; `None` when the pumps never start or
/// never catch up.
fn cycle_seconds(stages: &[Stage], inflow_lps: f64) -> Option<f64> {
    let k = stages.iter().position(|s| s.flow_lps > inflow_lps)?;
    if inflow_lps <= 0.0 {
        return None;
    }
    // Filling, against the pumps already running, then emptying with the group that catches up.
    let (mut t, mut volume, mut running) = (0.0, 0.0, 0.0);
    for s in &stages[..=k] {
        t += (s.volume_m3 - volume) / (inflow_lps - running);
        (volume, running) = (s.volume_m3, s.flow_lps);
    }
    Some(1000.0 * (t + volume / (running - inflow_lps)))
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cycle {
    /// Lead pump, stop to start level.
    pub active_volume_m3: f64,
    /// Shortest time between two starts and the inflow that causes it (half the pump flow for a
    /// single duty pump).
    pub min_cycle_min: f64,
    pub worst_inflow_lps: f64,
    /// Starts of one motor per hour at that inflow, after sharing between alternating pumps.
    pub starts_per_hour: f64,
    /// At the design peak flow; `None` when the pumps cannot keep up with it.
    pub design_cycle_min: Option<f64>,
    /// At average flow: filling from stop to start level, pumping down again, and the mean time the
    /// sewage spends in the well at half active volume above the stop level.
    pub fill_time_min: Option<f64>,
    pub pump_down_min: Option<f64>,
    pub retention_min: Option<f64>,
}

/// Active volume for one duty pump of `flow_lps` that must not start more often than
/// `starts_per_hour` at any inflow: V = Q·T/4.
pub fn required_active_volume(flow_lps: f64, starts_per_hour: f64) -> Option<f64> {
    (flow_lps > 0.0 && starts_per_hour > 0.0).then(|| flow_lps / 1000.0 * 3600.0 / starts_per_hour / 4.0)
}

fn cycle(stages: &[Stage], spec: &LiftStationSpec, dead_volume_m3: Option<f64>) -> Option<Cycle> {
    let active = stages.first()?.volume_m3;
    let mut worst: Option<(f64, f64, u32)> = None;
    let mut below = 0.0;
    for s in stages {
        // Convex between two pump flows: ternary search.
        let (mut lo, mut hi) = (below, s.flow_lps);
        let time = |q: f64| cycle_seconds(stages, q).unwrap_or(f64::INFINITY);
        for _ in 0..100 {
            let (a, b) = (lo + (hi - lo) / 3.0, hi - (hi - lo) / 3.0);
            if time(a) < time(b) { hi = b } else { lo = a }
        }
        let q = 0.5 * (lo + hi);
        let t = time(q);
        if t.is_finite() && worst.is_none_or(|w| t < w.0) {
            worst = Some((t, q, s.pumps));
        }
        below = s.flow_lps;
    }
    let (seconds, inflow, started) = worst?;
    // Each cycle starts `started` pumps once; alternation shares them between all motors.
    let share = match spec.installed_pumps {
        Some(n) if spec.pumps_alternate && n > 0 => (f64::from(started) / f64::from(n)).min(1.0),
        _ => 1.0,
    };
    let average = positive(spec.average_flow_lps);
    let minutes = |m3: f64, lps: f64| (lps > 0.0).then(|| m3 * 1000.0 / lps / 60.0);
    Some(Cycle {
        active_volume_m3: active,
        min_cycle_min: seconds / 60.0,
        worst_inflow_lps: inflow,
        starts_per_hour: 3600.0 / seconds * share,
        design_cycle_min: spec.design_flow().and_then(|q| cycle_seconds(stages, q)).map(|t| t / 60.0),
        fill_time_min: average.and_then(|q| minutes(active, q)),
        pump_down_min: average.and_then(|q| minutes(active, stages[0].flow_lps - q)),
        retention_min: average.zip(dead_volume_m3).and_then(|(q, dead)| minutes(dead + active / 2.0, q)),
    })
}

/// Largest power demand over the operating range, per pump.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Power {
    pub flow_lps: f64,
    pub head_m: f64,
    pub efficiency_pct: f64,
    pub hydraulic_kw: f64,
    pub shaft_kw: f64,
    /// Shaft power plus the entered reserve.
    pub motor_kw: Option<f64>,
    /// Electricity per pumped volume.
    pub kwh_per_m3: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Npsh {
    pub available_m: f64,
    pub required_m: f64,
}

/// Rigid estimate of the pressure wave after a power failure. A screening value that shows whether
/// a transient analysis is needed; it does not replace one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Surge {
    /// Joukowsky rise, reduced by the ratio of wave period to stop time when the flow stops slowly.
    pub rise_m: f64,
    /// Time a wave takes along the main and back.
    pub period_s: f64,
    /// Pressure heads at the pumps, relative to the atmosphere.
    pub max_head_m: f64,
    pub min_head_m: f64,
}

/// Results of a complete specification.
#[derive(Debug, Clone, PartialEq)]
pub struct Hydraulics {
    pub main: ForceMain,
    pub design_flow_lps: f64,
    /// Static lift at stop level (greatest) and at the lead pump's start level (smallest).
    pub static_lift_max_m: f64,
    pub static_lift_min_m: f64,
    /// Pump head needed for the design flow at stop level.
    pub required_head_m: f64,
    /// All duty pumps at stop level: the smallest flow the station delivers.
    pub duty: Result<DutyPoint, NoDuty>,
    /// All duty pumps at start level: the greatest flow and velocity.
    pub duty_high: Result<DutyPoint, NoDuty>,
    /// Lead pump alone at stop and start level.
    pub lead: Result<DutyPoint, NoDuty>,
    pub lead_high: Result<DutyPoint, NoDuty>,
    pub stages: Vec<Stage>,
    pub cycle: Option<Cycle>,
    /// Time the sewage spends in the force main at average flow.
    pub main_retention_min: Option<f64>,
    pub power: Option<Power>,
    pub npsh: Option<Npsh>,
    pub surge: Option<Surge>,
}

/// Elevations in m that fix the static lift.
pub(super) struct Levels {
    pub bottom: f64,
    pub discharge: f64,
    pub ground_lift: Option<f64>,
}

pub(super) fn levels(spec: &LiftStationSpec, m: &SwmmModel) -> Option<Levels> {
    let k = m.options.flow_units.meters_per_length();
    let (well, out) = (m.node(&spec.wet_well_node)?, m.node(spec.discharge_node.as_deref()?)?);
    let ground = |n: &crate::swmm::model::SwmmNodeView<'_>| n.ground.design.or(n.ground.raw).or(n.rim());
    Some(Levels {
        bottom: spec.bottom_level.unwrap_or(well.invert * k),
        discharge: spec.discharge_level.unwrap_or(out.invert * k),
        ground_lift: ground(&out).zip(ground(&well)).map(|(a, b)| (a - b) * k),
    })
}

/// Volume in m³ between two depths of the wet well: from the entered geometry, else from the
/// storage unit already in the model.
pub(super) fn well_volume(spec: &LiftStationSpec, m: &SwmmModel, from: f64, to: f64) -> Option<f64> {
    if let Some(a) = spec.plan_area() {
        return Some(a * (to - from));
    }
    let s = m.storage(&spec.wet_well_node)?;
    let k = m.options.flow_units.meters_per_length();
    let (from, to) = (from / k, to / k);
    let volume = match &s.shape {
        StorageShape::Functional { a, b, c } => {
            let v = |d: f64| if *b > -1.0 { a * d.powf(b + 1.0) / (b + 1.0) + c * d } else { f64::NAN };
            v(to) - v(from)
        }
        StorageShape::Tabular(id) => {
            let points = &m.curve(id)?.points;
            // Beyond its last point SWMM keeps extending the curve; the check stops there instead.
            let area = |d: f64| interpolate(points.iter().map(|p| (p.x, p.y)), d);
            let mut cuts = vec![from, to];
            cuts.extend(points.iter().map(|p| p.x).filter(|x| *x > from && *x < to));
            cuts.sort_by(f64::total_cmp);
            cuts.windows(2).map(|w| Some((area(w[0])? + area(w[1])?) / 2.0 * (w[1] - w[0]))).sum::<Option<f64>>()?
        }
        StorageShape::Geometric { .. } => return None,
    };
    let m3 = volume * k * k * k;
    (m3.is_finite() && m3 > 0.0).then_some(m3)
}

/// Computes the station; `None` while [`missing_inputs`] still lists inputs the hydraulics need.
pub fn evaluate(spec: &LiftStationSpec, model: &SwmmModel) -> Option<Hydraulics> {
    let main = spec.force_main(model.options.force_main)?;
    let design = spec.design_flow()?;
    let curve = spec.pump_curve.as_ref().filter(|c| c.problems().is_empty())?;
    let n = spec.duty_pumps.filter(|n| (1..=MAX_PUMPS).contains(n))?;
    let (stop, start) = spec.levels()?;
    let z = levels(spec, model)?;
    let lift = |depth: f64| match spec.lift_reference {
        LiftReference::Invert => Some(z.discharge - z.bottom - depth),
        LiftReference::DesignGround => z.ground_lift,
    };
    let (high, low, middle) = (lift(stop)?, lift(start)?, lift(0.5 * (stop + start))?);
    let at = |pumps, static_lift| duty_point(curve, pumps, &main, static_lift);
    let (duty, duty_high, lead, lead_high) = (at(n, high), at(n, low), at(1, high), at(1, low));

    // A pump that runs out of its curve is taken at the last listed flow, as the engine does.
    let flow = |r: Result<DutyPoint, NoDuty>| match r {
        Ok(p) => Some(p.flow_lps),
        Err(NoDuty::BeyondCurve { last_flow_lps }) => Some(last_flow_lps),
        Err(NoDuty::TooLittleHead { .. }) => None,
    };
    let mut stages: Vec<Stage> = Vec::new();
    for (i, depth) in spec.start_depths()?.into_iter().enumerate() {
        let pumps = i as u32 + 1;
        let (Some(volume_m3), Some(flow_lps)) = (well_volume(spec, model, stop, depth), flow(at(pumps, middle))) else { break };
        match stages.last_mut() {
            Some(s) if depth - s.start_depth_m < 1e-9 => (s.pumps, s.flow_lps) = (pumps, flow_lps),
            // A lag pump that adds no flow never lets the group catch up any sooner.
            Some(s) if flow_lps <= s.flow_lps => {}
            _ => stages.push(Stage { pumps, start_depth_m: depth, volume_m3, flow_lps }),
        }
    }
    let cycle = cycle(&stages, spec, well_volume(spec, model, 0.0, stop));

    let motor = spec.motor_efficiency_pct.filter(|e| *e > 0.0 && *e <= 100.0);
    let mut efficiency = spec.efficiency.clone();
    efficiency.sort_by(|a, b| a.flow_lps.total_cmp(&b.flow_lps));
    let power = [duty, duty_high, lead, lead_high]
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let points = efficiency.iter().map(|e| (e.flow_lps, e.percent));
            let eff = interpolate(points, p.flow_per_pump_lps).filter(|e| *e > 0.0 && *e <= 100.0)?;
            let hydraulic_kw = GAMMA * p.flow_per_pump_lps / 1000.0 * p.head_m;
            let shaft_kw = hydraulic_kw / (eff / 100.0);
            Some(Power {
                flow_lps: p.flow_per_pump_lps,
                head_m: p.head_m,
                efficiency_pct: eff,
                hydraulic_kw,
                shaft_kw,
                motor_kw: spec.motor_margin_pct.filter(|m| *m >= 0.0).map(|m| shaft_kw * (1.0 + m / 100.0)),
                kwh_per_m3: motor.map(|e| shaft_kw / (e / 100.0) / (p.flow_per_pump_lps * 3.6)),
            })
        })
        .max_by(|a, b| a.shaft_kw.total_cmp(&b.shaft_kw));

    let npsh = spec.npsh.as_ref().filter(|n| n.required_m > 0.0).map(|n| Npsh {
        available_m: atmospheric_head(n.altitude_m) - vapour_head(n.water_temp_c) + stop - n.inlet_height_m - n.suction_loss_m,
        required_m: n.required_m,
    });
    let surge = spec.surge.as_ref().filter(|s| s.wave_speed_ms > 0.0).and_then(|s| {
        // Greatest velocity; heads at the pumps from the greatest static lift.
        let v = [duty_high, duty].into_iter().flatten().map(|p| p.velocity).reduce(f64::max)?;
        let period_s = 2.0 * main.length_m / s.wave_speed_ms;
        let slow = s.stop_time_s.filter(|t| *t > period_s).map_or(1.0, |t| period_s / t);
        let rise_m = s.wave_speed_ms * v / G * slow;
        Some(Surge { rise_m, period_s, max_head_m: high + rise_m, min_head_m: high - rise_m })
    });

    Some(Hydraulics {
        main,
        design_flow_lps: design,
        static_lift_max_m: high,
        static_lift_min_m: low,
        required_head_m: main.head(high, design),
        duty,
        duty_high,
        lead,
        lead_high,
        stages,
        cycle,
        main_retention_min: positive(spec.average_flow_lps).map(|q| main.volume() * 1000.0 / q / 60.0),
        power,
        npsh,
        surge,
    })
}

/// Head of the standard atmosphere, m of water at 1000 kg/m³.
fn atmospheric_head(altitude_m: f64) -> f64 {
    101_325.0 * (1.0 - 2.255_77e-5 * altitude_m).max(0.0).powf(5.255_88) / (1000.0 * G)
}

/// Saturation vapour pressure of water (Magnus formula), m of water.
fn vapour_head(temp_c: f64) -> f64 {
    611.2 * (17.62 * temp_c / (243.12 + temp_c)).exp() / (1000.0 * G)
}

/// Curves for the pump diagram: x in L/s, y in m.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Charts {
    /// Combined curve of 1, 2, … duty pumps.
    pub pumps: Vec<Vec<Point2>>,
    /// System head at stop level and at start level.
    pub system_stop: Vec<Point2>,
    pub system_start: Vec<Point2>,
    /// Efficiency in per cent against the flow of one pump.
    pub efficiency: Vec<Point2>,
    pub duty: Option<Point2>,
    pub design: Option<Point2>,
    /// Allowed flow range of all duty pumps together.
    pub allowed: Option<(f64, f64)>,
}

pub fn charts(spec: &LiftStationSpec, h: &Hydraulics) -> Charts {
    let Some(curve) = &spec.pump_curve else { return Charts::default() };
    let n = spec.duty_pumps.unwrap_or(1).clamp(1, MAX_PUMPS);
    let s = curve.sorted();
    let q_end = (s.last().map_or(0.0, |p| p.flow_lps) * f64::from(n)).max(h.design_flow_lps) * 1.05;
    let system = |lift: f64| (0..=60).map(|i| q_end * f64::from(i) / 60.0).map(|q| Point2::new(q, h.main.head(lift, q))).collect();
    let mut efficiency: Vec<Point2> = spec.efficiency.iter().map(|e| Point2::new(e.flow_lps, e.percent)).collect();
    efficiency.sort_by(|a, b| a.x.total_cmp(&b.x));
    Charts {
        pumps: (1..=n).map(|k| s.iter().map(|p| Point2::new(p.flow_lps * f64::from(k), p.head_m)).collect()).collect(),
        system_stop: system(h.static_lift_max_m),
        system_start: system(h.static_lift_min_m),
        efficiency,
        duty: h.duty.ok().map(|p| Point2::new(p.flow_lps, p.head_m)),
        design: Some(Point2::new(h.design_flow_lps, h.required_head_m)),
        allowed: curve.min_flow_lps.zip(curve.max_flow_lps).map(|(a, b)| (a * f64::from(n), b * f64::from(n))),
    }
}

/// Whether a node of this kind can become the wet well.
pub(super) fn can_be_well(kind: SwmmElementKind) -> bool {
    kind.is_node() && kind != SwmmElementKind::Outfall
}
