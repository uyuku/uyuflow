use std::collections::BTreeSet;

use super::*;
use crate::analysis::graph::fixtures::{junction, pipe, sample, water};
use crate::analysis::fire_flow::Limit;
use crate::analysis::graph::{Graph, UNREACHED};
use crate::epanet::engine::EpanetEngine;
use crate::epanet::inp;
use crate::epanet::model::{CurveType, DemandModel, HeadlossFormula, Pattern, PipeStatus, Reservoir, ValveType};
use crate::epanet::results::EpanetResults;
use crate::export::boq::{UnitRate, WorkItem};
use crate::geometry::Point2;
use crate::units::FlowUnit;

fn source(id: &str, x: f64, y: f64, head: f64) -> Reservoir {
    Reservoir::new(id, Point2::new(x, y), head)
}

fn limit(o: &mut Options, c: Criterion, value: f64) {
    o.limits.insert(c, Override { value, reference: "Test".into() });
}

fn day(m: &mut EpanetModel, multipliers: &[f64]) {
    m.patterns.push(Pattern { id: "DAY".into(), comment: String::new(), multipliers: multipliers.to_vec() });
    m.junctions.iter_mut().flat_map(|j| &mut j.demands).for_each(|d| d.pattern = "DAY".into());
    m.times.duration = multipliers.len() as i64 * 3600;
    (m.times.pattern_step, m.times.hydraulic_step, m.times.report_step) = (3600, 3600, 3600);
}

/// Runs the network as a user would who saved and opened it.
fn fresh(m: &EpanetModel) -> EpanetResults {
    let read = inp::parse(&inp::write(m));
    assert!(read.issues.is_empty(), "{:?}", read.issues);
    EpanetEngine::run(&read.model).unwrap()
}

/// Lowest pressure at junctions with demand and highest pressure at all, in metres.
fn pressures(m: &EpanetModel, r: &EpanetResults) -> (f64, f64) {
    let u = m.hydraulics.pressure_unit();
    let column = |id: &str| r.pressure.column(r.node_idx(id).unwrap());
    let low = m.junctions.iter().filter(|j| j.base_demand() > 0.0).flat_map(|j| column(&j.id)).fold(f64::MAX, f64::min);
    let high = m.junctions.iter().flat_map(|j| column(&j.id)).fold(f64::MIN, f64::max);
    (u.to_meters(low), u.to_meters(high))
}

/// Asserts the default İLBANK limits on a fresh run.
fn assert_limits(m: &EpanetModel) -> EpanetResults {
    let r = fresh(m);
    let (low, high) = pressures(m, &r);
    let len = m.hydraulics.flow_units.meters_per_length();
    assert!(low >= 20.0 && high <= 65.0 + 1e-3, "{low} to {high}");
    for p in &m.pipes {
        let l = r.link_idx(&p.id).unwrap();
        let v = r.velocity.column(l).fold(0.0, f64::max) * len;
        let j = r.unit_headloss.column(l).fold(0.0, f64::max);
        assert!(v <= 2.0 && j <= 8.0, "{} {v} {j}", p.id);
    }
    r
}

fn sizes(m: &EpanetModel) -> Vec<f64> {
    m.pipes.iter().map(|p| p.diameter).collect()
}

fn go(m: &EpanetModel, o: &Options) -> Plan {
    let p = plan(m, o, &Job::default()).unwrap();
    assert_eq!(p.model, p.apply_selected(m, &p.all()).unwrap());
    p
}

/// R - P1 - J1 - P2 - J2, with P3 from J1 to J3.
fn branched(head: f64) -> EpanetModel {
    let mut m = water();
    m.reservoirs.push(source("R", 0.0, 0.0, head));
    m.junctions = vec![
        junction("J1", 1000.0, 0.0, 60.0, 25.0), junction("J2", 1800.0, 0.0, 60.0, 25.0),
        junction("J3", 1000.0, 600.0, 62.0, 10.0),
    ];
    m.pipes = vec![
        pipe("P1", "R", "J1", 1000.0, 80.0), pipe("P2", "J1", "J2", 800.0, 800.0), pipe("P3", "J1", "J3", 600.0, 80.0),
    ];
    m.pipes.iter_mut().for_each(|p| p.roughness = 130.0);
    m
}

#[test]
fn branched_network_gets_the_sizes_of_a_hand_calculation() {
    // Hazen-Williams with C 130: 60 L/s need 250 mm (6.1 m/km, 200 mm: 18.0), 25 L/s need 200 mm
    // (3.6, 150 mm: 14.4), 10 L/s need 125 mm (6.4, 100 mm: 19.1). Lowest pressure 28.1 m at J3.
    let p = go(&branched(100.0), &Options::default());
    assert_eq!(sizes(&p.model), [250.0, 200.0, 125.0]);
    assert!(p.compliant());
    let low = p.after.figures.min_pressure.clone().unwrap();
    assert!((low.value - (100.0 - 6.06 - 3.86 - 62.0)).abs() < 0.05 && low.id == "J3", "{low:?}");
    assert_limits(&p.model);
    // 10 m less head leave J3 1.9 m short: P3 with 150 mm wins 2.3 m for 3.2 m³ of pipe, P1 with
    // 300 mm 3.6 m for 21.6 m³.
    let p = go(&branched(90.0), &Options::default());
    assert_eq!(sizes(&p.model), [250.0, 200.0, 150.0]);
    assert_limits(&p.model);
}

/// Two-loop network of Alperovits and Shamir (1977); the best known design costs 419,000.
fn two_loops() -> (EpanetModel, Options) {
    let mut m = EpanetModel::new_project(FlowUnit::Cmh, HeadlossFormula::HazenWilliams);
    m.times.duration = 0;
    m.reservoirs.push(source("1", 2000.0, 2000.0, 210.0));
    m.junctions = vec![
        junction("2", 1000.0, 2000.0, 150.0, 100.0), junction("3", 0.0, 2000.0, 160.0, 100.0),
        junction("4", 1000.0, 1000.0, 155.0, 120.0), junction("5", 0.0, 1000.0, 150.0, 270.0),
        junction("6", 1000.0, 0.0, 165.0, 330.0), junction("7", 0.0, 0.0, 160.0, 200.0),
    ];
    let ends = [("1", "2"), ("2", "3"), ("2", "4"), ("4", "5"), ("4", "6"), ("6", "7"), ("3", "5"), ("5", "7")];
    m.pipes = ends.iter().enumerate().map(|(i, (a, b))| pipe(&(i + 1).to_string(), a, b, 1000.0, 100.0)).collect();
    m.pipes.iter_mut().for_each(|p| p.roughness = 130.0);
    let prices = [
        (1.0, 2.0), (2.0, 5.0), (3.0, 8.0), (4.0, 11.0), (6.0, 16.0), (8.0, 23.0), (10.0, 32.0), (12.0, 50.0), (14.0, 60.0),
        (16.0, 90.0), (18.0, 130.0), (20.0, 170.0), (22.0, 300.0), (24.0, 550.0),
    ];
    m.settings.rates.rates = prices.iter().map(|(inch, rate)| UnitRate {
        item: WorkItem::WaterPipe, spec: String::new(), up_to: Some((inch * 25.4_f64).round() + 0.5), rate: *rate,
    }).collect();
    let mut o = Options { diameters_mm: Some(prices.iter().map(|p| p.0 * 25.4).collect()), ..Options::default() };
    for (c, v) in [
        (Criterion::MinPressure, 30.0), (Criterion::MaxVelocity, 5.0), (Criterion::MaxUnitHeadloss, 100.0),
        (Criterion::MinMainDiameter, 25.0),
    ] {
        limit(&mut o, c, v);
    }
    (m, o)
}

#[test]
fn looped_benchmark_comes_near_the_best_known_cost() {
    let (m, o) = two_loops();
    let p = go(&m, &o);
    let cost = p.after.figures.cost.unwrap().0;
    assert!((419_000.0 - 1.0..=419_000.0 * 1.01).contains(&cost), "{cost}");
    assert!(pressures(&p.model, &fresh(&p.model)).0 >= 30.0);
    assert!(p.compliant());
}

const DAY: [f64; 24] = [
    0.3, 0.2, 0.2, 0.2, 0.3, 0.6, 1.2, 1.7, 1.6, 1.3, 1.1, 1.1, 1.2, 1.1, 1.0, 1.0, 1.1, 1.4, 1.7, 1.6, 1.3, 0.9, 0.6, 0.3,
];

/// Two streets down a slope, joined at every second crossing. Rows are 300 m apart.
fn slope(head: f64, elevations: &[f64]) -> EpanetModel {
    let mut m = water();
    m.reservoirs.push(source("Depo", -300.0, 0.0, head));
    for (i, z) in elevations.iter().enumerate() {
        for (s, x) in [("Ç", 0.0), ("Ş", 200.0)] {
            m.junctions.push(junction(&format!("{s}{i}"), x, i as f64 * 300.0, *z, 2.0));
        }
        if i % 2 == 0 {
            m.pipes.push(pipe(&format!("yan-{i}"), &format!("Ç{i}"), &format!("Ş{i}"), 200.0, 100.0));
        }
        if i > 0 {
            for s in ["Ç", "Ş"] {
                m.pipes.push(pipe(&format!("{s}-{i}"), &format!("{s}{}", i - 1), &format!("{s}{i}"), 300.0, 100.0));
            }
        }
    }
    m.pipes.push(pipe("ana", "Depo", "Ç0", 300.0, 100.0));
    day(&mut m, &DAY);
    m
}

const STEEP: [f64; 7] = [170.0, 150.0, 120.0, 95.0, 70.0, 45.0, 20.0];

/// Nodes with an open way to a source that uses none of the given links.
fn reached_without(m: &EpanetModel, links: &BTreeSet<&str>) -> BTreeSet<String> {
    let g = Graph::epanet(m);
    let shut = |id: &str| {
        links.contains(id) || m.pipe(id).is_some_and(|p| p.status == PipeStatus::Closed)
            || m.valve(id).is_some_and(|v| v.status == crate::epanet::model::ValveStatus::Closed)
    };
    let via = g.reach(m.junctions.len()..g.nodes.len(), |l, _, _| !shut(&g.links[l]));
    g.nodes.iter().zip(via).filter(|(_, v)| *v != UNREACHED).map(|(n, _)| n.clone()).collect()
}

fn no_review_errors(m: &EpanetModel) {
    let r = review_epanet(m, None, &ReviewOptions::default());
    let errors: Vec<_> = r.findings.iter().filter(|f| f.severity() == Severity::Error).collect();
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn steep_terrain_gets_closed_zones_behind_reducing_valves() {
    let m = slope(200.0, &STEEP);
    let p = go(&m, &Options::default());
    assert!(p.compliant() && p.zones.len() >= 2, "{:?}", p.zones);
    assert_limits(&p.model);
    no_review_errors(&p.model);
    for z in &p.zones {
        assert_eq!(z.kind, ZoneKind::Reduced);
        for id in &z.devices {
            let v = p.model.valve(id).unwrap();
            assert!(v.kind == ValveType::Prv && v.setting > 0.0 && v.setting <= 45.0 && v.tag == TAG, "{v:?}");
        }
        // No way round the valves, and no junction cut off when they are open.
        let without = reached_without(&p.model, &z.devices.iter().map(String::as_str).collect());
        assert!(z.nodes.iter().all(|n| !without.contains(n)), "{z:?}");
    }
    assert_eq!(reached_without(&p.model, &BTreeSet::new()).len(), p.model.node_count());

    // One feed per zone: the other connections are shut.
    let one = Options { reduce: Some(Reduce { max_feeds: Some(1) }), ..Options::default() };
    let p = go(&m, &one);
    assert!(p.compliant() && p.zones.iter().all(|z| z.devices.len() == 1));
    assert!(p.zones.iter().any(|z| !z.closed.is_empty()));
    assert_limits(&p.model);

    // Not allowed: the pressure is reported and nothing is built.
    let none = go(&m, &Options { reduce: None, ..Options::default() });
    assert!(!none.compliant() && none.model.valves.is_empty());
    assert!(none.after.problems.iter().any(|x| x.violation && x.limit == Some(Criterion::MaxStaticPressure)));
}

fn boost() -> Boost {
    Boost { curve: PumpCurve::DutyPoint, parallel: 1, standby: false, tank: None }
}

/// The hill behind J2 is too high for the reservoir and has two ways up.
fn hill() -> EpanetModel {
    let mut m = water();
    m.reservoirs.push(source("R", 0.0, 0.0, 100.0));
    m.junctions = vec![
        junction("J1", 500.0, 0.0, 60.0, 5.0), junction("J2", 1000.0, 0.0, 70.0, 5.0), junction("H1", 1000.0, 400.0, 95.0, 4.0),
        junction("H2", 500.0, 400.0, 98.0, 4.0), junction("H3", 500.0, 800.0, 104.0, 4.0),
    ];
    let ends = [
        ("R", "J1", 500.0), ("J1", "J2", 500.0), ("J2", "H1", 400.0), ("H1", "H2", 500.0), ("J1", "H2", 400.0),
        ("H2", "H3", 400.0),
    ];
    m.pipes = ends.iter().enumerate().map(|(i, (a, b, l))| pipe(&format!("P{i}"), a, b, *l, 100.0)).collect();
    day(&mut m, &DAY);
    m
}

#[test]
fn missing_head_is_reported_and_pumped_only_when_allowed() {
    let m = hill();
    let p = go(&m, &Options::default());
    assert!(!p.compliant() && p.model.pumps.is_empty());
    let lack = p.after.problems.iter().find(|x| x.title == "Not enough head").unwrap();
    let ids: Vec<&str> = lack.elements.iter().map(Element::id).collect();
    assert_eq!(ids, ["H1", "H2", "H3"]);

    let mut o = Options { boost: Some(Boost { parallel: 2, standby: true, ..boost() }), ..Options::default() };
    let p = go(&m, &o);
    assert!(p.compliant());
    assert_limits(&p.model);
    no_review_errors(&p.model);
    let ZoneKind::Boosted { tank: None } = &p.zones[0].kind else { panic!("{:?}", p.zones) };
    assert_eq!((p.zones.len(), p.zones[0].closed.len(), p.model.pumps.len()), (1, 1, 3));
    let run: Vec<&PumpDuty> = p.pumps.iter().filter(|d| !d.standby).collect();
    // Peak of the hill: 12 L/s x 1.7, shared by two pumps.
    assert!(run.len() == 2 && run.iter().all(|d| (d.flow - 10.2).abs() < 0.1), "{run:?}");
    assert!(p.pumps.iter().any(|d| d.standby && d.flow == 0.0));
    let kw = 9.81 * run[0].flow / 1000.0 * run[0].head / 0.75;
    assert!((run[0].power_kw - kw).abs() < 1e-6);
    // H3 needs 104 + 20 m; what the pumps add is little more than what is missing.
    let r = fresh(&p.model);
    let (low, _) = pressures(&p.model, &r);
    assert!(low < 23.0, "{low}");

    // A curve of given shape: its ends follow from the duty point, and the pump runs on it.
    let shape = PumpCurve::ThreePoint { shut_off: 1.2, end_flow: 1.5, end_head: 0.6 };
    let q = go(&m, &Options { boost: Some(Boost { curve: shape, ..boost() }), ..Options::default() });
    assert!(q.compliant());
    assert_limits(&q.model);
    assert!(pressures(&q.model, &fresh(&q.model)).0 < 23.0);
    let c = &q.model.curve(&q.model.pumps[0].head_curve).unwrap().points;
    let ratios = [c[0].x, c[0].y / c[1].y - 1.2, c[2].x / c[1].x - 1.5, c[2].y / c[1].y - 0.6];
    assert!(c.len() == 3 && ratios.iter().all(|r| r.abs() < 1e-6), "{c:?}");
    let d = &q.pumps[0];
    assert!((d.flow - 20.4).abs() < 0.2 && (zones::curve_head(c, d.flow).unwrap() - d.head).abs() < 0.05, "{d:?} {c:?}");

    // Real pumps: the smallest that is sufficient, or a clear message.
    let head = run[0].head;
    let curve = |id: &str, q: f64, h: f64| crate::epanet::model::Curve {
        id: id.into(), kind: CurveType::Pump, comment: String::new(), points: vec![Point2::new(q, h)],
    };
    o.boost = Some(Boost {
        curve: PumpCurve::Offered(vec![curve("BIG", 21.0, head + 30.0), curve("FIT", 21.0, head + 3.0), curve("LOW", 21.0, 5.0)]),
        ..boost()
    });
    let q = go(&m, &o);
    let used = q.model.curve(&q.model.pumps[0].head_curve).unwrap();
    assert!(used.comment.contains("FIT") && used.points[0].y == head + 3.0, "{used:?}");
    assert_limits(&q.model);
    o.boost = Some(Boost { curve: PumpCurve::Offered(vec![curve("LOW", 21.0, 5.0)]), ..boost() });
    let q = go(&m, &o);
    assert!(q.model.pumps.is_empty() && q.after.problems.iter().any(|x| x.title == "No offered pump fits"));
}

#[test]
fn balancing_tank_holds_the_daily_variation() {
    // Two hours without demand and two with twice the average: the tank stores two hours of flow.
    let mut m = water();
    m.junctions = vec![junction("A", 0.0, 0.0, 0.0, 10.0)];
    day(&mut m, &[0.0, 0.0, 2.0, 2.0]);
    m.times.duration = 86_400;
    let b = zones::Balance::of(&m, |_| true, |q| q);
    assert!((b.average - 10.0).abs() < 1e-9 && (b.volume - 72.0).abs() < 1e-9 && b.at_start.abs() < 1e-9, "{b:?}");

    let m = hill();
    let tank = TankOptions { depth: 4.0, site: None, fire_reserve: false };
    let o = Options { boost: Some(Boost { tank: Some(tank), ..boost() }), ..Options::default() };
    let p = go(&m, &o);
    let t = &p.model.tanks[0];
    let r = fresh(&p.model);
    let level = |h: f64| h - t.elevation;
    let n = r.node_idx(&t.id).unwrap();
    let levels: Vec<f64> = r.head.column(n).map(level).collect();
    let mean: f64 = DAY.iter().sum::<f64>() / 24.0;
    let (mut s, mut low, mut high) = (0.0_f64, 0.0_f64, 0.0_f64);
    for k in DAY {
        s += (mean - k) * 12.0 * 3.6;
        (low, high) = (low.min(s), high.max(s));
    }
    let volume = std::f64::consts::FRAC_PI_4 * t.diameter * t.diameter * t.max_level;
    assert!(volume >= high - low && volume < 1.5 * (high - low), "{volume} {}", high - low);
    // The pumps deliver little more than the average instead of the peak of 20.4 L/s, and the day
    // ends with the level it began with.
    assert!((12.0 * mean..14.3).contains(&p.pumps[0].flow), "{:?}", p.pumps);
    assert!(levels.iter().all(|l| *l > 0.0) && (levels[0] - levels[24]).abs() < 0.1, "{levels:?}");
    assert!(pressures(&p.model, &r).0 >= 20.0 && p.compliant());
    no_review_errors(&p.model);
}

#[test]
fn fire_flow_enlarges_pipes_or_says_that_it_cannot() {
    let m = branched(100.0);
    let criteria = |q: f64| FireFlowCriteria {
        required_flow: Limit::engineer(q, ""), duration: None, residual_pressure: Limit::engineer(15.0, ""),
        network_pressure: None, max_velocity: None,
    };
    let fire = |q: f64| Some(Fire { nodes: vec!["J2".into(), "J3".into()], criteria: Some(criteria(q)), time: None });
    let plain = go(&m, &Options::default());
    let o = FireFlowOptions { criteria: criteria(20.0), time: 0, max_flow: None, threads: Some(1) };
    let check = |m: &EpanetModel| fire_flow::analyze(m, &["J2".into(), "J3".into()], &o, &Job::default()).unwrap();
    assert!(check(&plain.model).count(Verdict::Fail) > 0);
    let p = go(&m, &Options { fire: fire(20.0), ..Options::default() });
    assert!(p.compliant() && check(&p.model).count(Verdict::Pass) == 2);
    assert!(p.after.figures.pipe_volume > plain.after.figures.pipe_volume);
    assert_limits(&p.model);

    let p = go(&m, &Options { fire: fire(20_000.0), ..Options::default() });
    assert_eq!(sizes(&p.model), sizes(&plain.model));
    let x = p.after.problems.iter().find(|x| x.limit == Some(Criterion::FireFlow)).unwrap();
    assert!(x.violation && x.elements.len() == 2 && !p.compliant());
}

#[test]
fn fire_flow_of_the_design_basis_is_held_over_its_duration() {
    let mut m = slope(200.0, &[170.0, 165.0, 160.0, 158.0]);
    m.settings.design.population = Some(4_000);
    let fire = Fire { nodes: vec!["Ç3".into(), "Ş1".into()], criteria: None, time: None };
    let p = go(&m, &Options { fire: Some(fire), ..Options::default() });
    let r = p.fire.as_ref().unwrap();
    assert!(r.criteria.required_flow.value == 10.0 && r.criteria.duration.as_ref().unwrap().value == 2.0);
    assert!(r.count(Verdict::Pass) == 2 && r.nodes.iter().all(|n| n.sustained.as_ref().is_some_and(|d| d.ok)), "{r:?}");
    assert!(p.compliant());
    assert_limits(&p.model);
}

#[test]
fn water_age_and_residual_are_judged_only_by_entered_limits() {
    let mut m = branched(100.0);
    m.times.quality_step = Some(60);
    let mut o = Options { water_age: true, ..Options::default() };
    let p = go(&m, &o);
    // 1000 m at 1.22 m/s and 800 m at 0.80 m/s to J2, 600 m at 0.81 m/s to J3.
    let age = p.after.figures.max_age.clone().unwrap();
    assert!(age.id == "J2" && (age.value - (1000.0 / 1.222 + 800.0 / 0.796) / 3600.0).abs() < 0.03, "{age:?}");
    assert!(p.compliant() && p.after.not_checked.iter().any(|n| n.topic == "Water age" && n.reason.contains("preset")));
    limit(&mut o, Criterion::MaxWaterAge, 0.47);
    let p = go(&m, &o);
    let x = p.after.problems.iter().find(|x| x.limit == Some(Criterion::MaxWaterAge)).unwrap();
    assert!(x.violation && !p.compliant() && x.elements.len() == 1 && x.elements[0].id() == "J2", "{x:?}");
    let p = go(&m, &Options::default());
    assert!(p.after.figures.max_age.is_none() && p.after.not_checked.iter().any(|n| n.topic == "Water age"));

    let m = sample("Net1");
    let b = Options { min_residual: Some(0.1), ..Options::default() };
    let residual = |o: &Options| evaluate(&m, o, &Job::default()).unwrap();
    let is_low = |a: &Assessment| a.problems.iter().any(|x| x.title.contains("residual"));
    let good = residual(&b);
    let low = good.figures.min_residual.clone().unwrap().value;
    assert!(!is_low(&good) && low > 0.1);
    let bad = residual(&Options { min_residual: Some(low + 0.01), ..b });
    assert!(is_low(&bad) && !bad.compliant());
    assert!(residual(&Options::default()).not_checked.iter().any(|n| n.topic == "Disinfectant residual"));
}

#[test]
fn demand_that_falls_with_pressure_does_not_hide_a_lack_of_pressure() {
    let mut m = branched(90.0);
    let h = &mut m.hydraulics;
    (h.demand_model, h.required_pressure) = (DemandModel::Pda, 20.0);
    let p = go(&m, &Options::default());
    assert_eq!(sizes(&p.model), [250.0, 200.0, 150.0]);
    assert!(p.compliant() && p.after.figures.demand_met.unwrap() > 0.999);
    // The old pipes deliver only a part.
    assert!(p.before.unwrap().figures.demand_met.unwrap() < 0.9);
}

#[test]
fn unit_rates_decide_between_sizes_and_the_report_names_the_result() {
    let mut m = branched(90.0);
    m.settings.rates = crate::export::boq::UnitRates::example();
    let p = go(&m, &Options::default());
    assert!(p.assumptions.iter().any(|a| a.contains("unit rates")));
    let (cost, _) = p.after.figures.cost.unwrap();
    let bill = crate::export::boq::for_epanet(&p.model, &m.settings.design, &m.settings.rates);
    assert_eq!(cost, bill.total());
    let text = p.to_markdown();
    assert!(text.contains("| Pipe P3 | Diameter | 80 mm | 150 mm |") && text.contains("keeps every limit"), "{text}");
    assert_eq!(p.changes_csv().lines().count(), p.changes.len() + 1);
}

#[test]
fn locked_pipes_keep_their_size() {
    let mut m = branched(100.0);
    m.pipes[1].diameter = 150.0;
    let locked = |id: &str| Options { locked: BTreeSet::from([id.to_owned()]), ..Options::default() };
    let p = go(&m, &locked("P2"));
    assert_eq!(sizes(&p.model), [250.0, 150.0, 125.0]);
    // 14.4 m/km in the locked pipe are above the limit, and the plan says so.
    let x = p.after.problems.iter().find(|x| x.limit == Some(Criterion::MaxUnitHeadloss)).unwrap();
    assert!(x.violation && x.elements[0].id() == "P2" && !p.compliant());
    // A valve in a locked pipe divides it, but its size stays.
    let p = go(&slope(200.0, &STEEP), &locked("Ç-2"));
    assert!(p.model.pipe("Ç-2").unwrap().diameter == 100.0 && p.model.pipe("PRV-Ç-2-P").unwrap().diameter == 100.0);
    assert!(p.model.pipe("Ş-2").unwrap().diameter > 100.0);
    let e = plan(&m, &locked("Yok"), &Job::default()).unwrap_err();
    assert!(e.to_string().contains("Yok"), "{e}");
}

#[test]
fn every_group_can_be_applied_alone() {
    let m = slope(200.0, &STEEP);
    let p = go(&m, &Options::default());
    assert_eq!(p.apply_selected(&m, &BTreeSet::new()).unwrap(), m);
    for g in &p.groups {
        let mut picked = BTreeSet::new();
        p.select(&mut picked, g.changes[0], true);
        assert_eq!(picked, g.changes.iter().copied().collect());
        let part = p.apply_selected(&m, &picked).unwrap();
        fresh(&part);
        no_review_errors(&part);
        let fire = Fire { nodes: vec![m.junctions[0].id.clone()], criteria: None, time: None };
        for (fire, named) in [(None, false), (Some(fire), true)] {
            let a = evaluate(&part, &Options { fire, ..Options::default() }, &Job::default()).unwrap();
            assert_eq!(a.not_checked.iter().any(|n| n.topic == "Fire flow"), named);
        }
        if g.changes.len() > 1 {
            picked.remove(&g.changes[0]);
            assert!(matches!(p.apply_selected(&m, &picked), Err(DesignError::Split(_))));
        }
    }
    // A station keeps the size of a pipe whose change was refused.
    let zones: BTreeSet<usize> = p.zones.iter().flat_map(|z| {
        let i = p.changes.iter().position(|c| c.element.id() == z.devices[0]).unwrap();
        p.groups[p.changes[i].group].changes.clone()
    }).collect();
    let part = p.apply_selected(&m, &zones).unwrap();
    assert!(part.pipes.iter().all(|p| p.diameter == 100.0) && part.valves.iter().all(|v| v.diameter == 100.0));
    let mut edited = m.clone();
    edited.junctions[0].elevation += 1.0;
    assert!(matches!(p.apply_selected(&edited, &p.all()), Err(DesignError::Changed)));
    assert!(p.apply_selected(&m, &BTreeSet::from([9999])).is_err());
}

#[test]
fn a_second_design_changes_nothing() {
    let tank = TankOptions { depth: 4.0, site: None, fire_reserve: false };
    let pumps = |tank| Options { boost: Some(Boost { tank, ..boost() }), ..Options::default() };
    let (loops, benchmark) = two_loops();
    for (name, m, o) in [
        ("slope", slope(200.0, &STEEP), Options::default()), ("hill", hill(), pumps(None)), ("tank", hill(), pumps(Some(tank))),
        ("loops", loops, benchmark),
    ] {
        let p = go(&m, &o);
        assert!(!p.is_empty());
        let again = go(&p.model, &o);
        assert!(again.is_empty(), "{name}\n{}", again.changes_csv());
        assert_eq!(again.model, p.model);
        // After a change of the demand the earlier stations are replaced, not doubled.
        let mut grown = p.model.clone();
        grown.junctions.iter_mut().for_each(|j| j.demands.iter_mut().for_each(|d| d.base *= 1.3));
        let next = go(&grown, &o);
        assert_eq!(next.model.pumps.len(), p.model.pumps.len(), "{name}");
        assert_eq!(next.model.tanks.len(), p.model.tanks.len(), "{name}");
        assert!(next.model.links().all(|l| !l.id.ends_with("-2") || p.model.link(l.id).is_some()), "{name}");
        // Without the permission they are taken out again and the drawing is as before.
        let plain = go(&p.model, &Options { reduce: None, boost: None, ..o.clone() });
        assert_eq!((plain.model.node_count(), plain.model.link_count()), (m.node_count(), m.link_count()), "{name}");
        for (a, b) in plain.model.pipes.iter().zip(&m.pipes) {
            assert!((&a.start, &a.end, a.vertices.len()) == (&b.start, &b.end, b.vertices.len()));
            assert!((a.length - b.length).abs() < 1e-6);
        }
    }
}

fn to_us(m: &EpanetModel) -> EpanetModel {
    let mut u = m.clone();
    let f = |v: &mut f64| *v /= 0.3048;
    u.hydraulics.flow_units = FlowUnit::Gpm;
    for j in &mut u.junctions {
        [&mut j.x, &mut j.y, &mut j.elevation].into_iter().for_each(f);
        j.demands.iter_mut().for_each(|d| d.base = FlowUnit::Gpm.from_lps(d.base));
    }
    for r in &mut u.reservoirs {
        [&mut r.x, &mut r.y, &mut r.head].into_iter().for_each(f);
    }
    for p in &mut u.pipes {
        f(&mut p.length);
        p.diameter /= 25.4;
    }
    u
}

#[test]
fn us_and_si_units_give_the_same_design() {
    for m in [branched(90.0), slope(200.0, &[170.0, 165.0, 160.0, 152.0])] {
        let (a, b) = (go(&m, &Options::default()), go(&to_us(&m), &Options::default()));
        for (p, q) in a.model.pipes.iter().zip(&b.model.pipes) {
            assert!((p.diameter - q.diameter * 25.4).abs() < 0.01, "{} {} {}", p.id, p.diameter, q.diameter * 25.4);
        }
    }
    let m = slope(200.0, &STEEP);
    let (a, b) = (go(&m, &Options::default()), go(&to_us(&m), &Options::default()));
    assert!(b.compliant());
    assert_limits(&b.model);
    let devices = |p: &Plan| p.zones.iter().map(|z| z.devices.clone()).collect::<Vec<_>>();
    assert_eq!(devices(&a), devices(&b));
    for (p, q) in a.zones.iter().zip(&b.zones) {
        assert!((p.head - q.head * 0.3048).abs() < 0.5, "{} {}", p.head, q.head * 0.3048);
    }
}

#[test]
fn unusable_input_gives_a_message() {
    let o = Options::default();
    let job = Job::default();
    let text = |m: &EpanetModel, o: &Options| plan(m, o, &job).unwrap_err().to_string();
    assert!(text(&water(), &o).contains("nothing to design"));
    let mut m = branched(100.0);
    m.pipes[1].end = "Yok".into();
    assert!(matches!(plan(&m, &o, &job), Err(DesignError::Review(_))), "{}", text(&m, &o));
    let mut m = branched(100.0);
    m.junctions[1].id = "J1".into();
    assert!(matches!(plan(&m, &o, &job), Err(DesignError::Review(_))));
    let mut m = branched(100.0);
    m.junctions[1].elevation = f64::NAN;
    assert!(text(&m, &o).contains("J2"));
    let m = branched(100.0);
    for list in [vec![], vec![50.0], vec![100.0, f64::NAN], vec![-1.0]] {
        assert!(matches!(plan(&m, &Options { diameters_mm: Some(list), ..o.clone() }, &job), Err(DesignError::Input(_))));
    }
    let mut wrong = o.clone();
    limit(&mut wrong, Criterion::MinPressure, 90.0);
    assert!(text(&m, &wrong).contains("minimum"));
    let mut b = Options { boost: Some(Boost { parallel: 0, ..boost() }), ..o.clone() };
    assert!(text(&m, &b).contains("parallel"));
    b.boost = Some(Boost { curve: PumpCurve::Offered(Vec::new()), ..boost() });
    assert!(text(&m, &b).contains("curve"));
    let f = Options { fire: Some(Fire { nodes: vec!["?".into()], criteria: None, time: None }), ..o.clone() };
    assert!(text(&m, &f).contains('?'));
}

#[test]
fn long_and_turkish_names_stay_valid_and_unique() {
    let mut m = slope(200.0, &STEEP);
    // 31 bytes, the longest that EPANET accepts, with letters of two bytes at the cut.
    for p in m.pipes.iter_mut() {
        p.id = format!("{}{}", "ğüşıöçĞÜŞİÖÇ", p.id.replace("yan", "y").replace("ana", "a"));
        assert!(p.id.len() <= EpanetModel::MAX_ID, "{}", p.id.len());
    }
    let p = go(&m, &Options::default());
    let ids: BTreeSet<&str> = p.model.links().map(|l| l.id).collect();
    assert_eq!(ids.len(), p.model.link_count());
    assert!(p.model.links().all(|l| l.id.len() <= EpanetModel::MAX_ID));
    assert_limits(&p.model);
    assert!(go(&p.model, &Options::default()).is_empty());
}

/// Grid of streets over hills, with a reservoir at two corners.
fn town(n: usize) -> EpanetModel {
    let mut m = water();
    let id = |i: usize, k: usize| format!("N{i}-{k}");
    for i in 0..n {
        for k in 0..n {
            let (x, y) = (i as f64 / n as f64, k as f64 / n as f64);
            let z = 40.0 + 25.0 * (x * 5.0).sin() * (y * 4.0).cos() + ((i * 7 + k * 13) % 5) as f64;
            m.junctions.push(junction(&id(i, k), i as f64 * 100.0, k as f64 * 100.0, z, 0.15));
            if i > 0 {
                m.pipes.push(pipe(&format!("X{i}-{k}"), &id(i - 1, k), &id(i, k), 100.0, 100.0));
            }
            if k > 0 {
                m.pipes.push(pipe(&format!("Y{i}-{k}"), &id(i, k - 1), &id(i, k), 100.0, 100.0));
            }
        }
    }
    m.reservoirs = vec![source("R1", -200.0, 0.0, 115.0), source("R2", n as f64 * 100.0 + 100.0, n as f64 * 100.0, 112.0)];
    m.pipes.push(pipe("M1", "R1", &id(0, 0), 200.0, 100.0));
    m.pipes.push(pipe("M2", "R2", &id(n - 1, n - 1), 200.0, 100.0));
    day(&mut m, &DAY);
    m
}

#[test]
fn five_thousand_pipes_are_designed_in_minutes_and_cancelled_at_once() {
    let m = town(50);
    assert!(m.pipes.len() > 4_900);
    let job = Job::default();
    let start = std::time::Instant::now();
    let p = plan(&m, &Options::default(), &job).unwrap();
    println!("{} pipes in {:.1?}", m.pipes.len(), start.elapsed());
    assert!(start.elapsed().as_secs() < 600 && job.progress() > 0.99);
    assert!(p.compliant() && !p.zones.is_empty(), "{:?}", p.after.problems);
    assert_limits(&p.model);

    let job = Job::default();
    let handle = job.clone();
    let worker = std::thread::spawn(move || plan(&m, &Options::default(), &handle));
    while job.progress() < 0.5 && !worker.is_finished() {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let at = job.progress();
    job.cancel();
    assert!(matches!(worker.join().unwrap(), Err(DesignError::Cancelled)));
    // Counted in work, because the speed of the machine says nothing about the design.
    assert!(at < 0.9 && job.progress() - at < 0.05, "{at} {}", job.progress());
}

#[test]
fn high_places_within_a_low_zone_keep_their_main() {
    let mut m = town(18);
    for (n, j) in m.junctions.iter_mut().enumerate() {
        // A hill of 69 m within a ring of 15 m.
        let (x, y) = ((n / 18) as f64 / 8.5 - 1.0, (n % 18) as f64 / 8.5 - 1.0);
        let d = (x * x + y * y).sqrt();
        j.elevation = if d < 0.7 { 15.0 + 54.0 * (1.0 - d / 0.7) } else { 15.0 + (d - 0.7) * 45.0 };
    }
    let p = go(&m, &Options::default());
    let r = fresh(&p.model);
    // The hill is supplied, and all but a few of the places in the ring are below the highest pressure.
    assert!(pressures(&p.model, &r).0 >= 20.0);
    let top = |m: &EpanetModel, r: &EpanetResults| -> Vec<String> {
        m.junctions.iter().filter(|j| r.pressure.column(r.node_idx(&j.id).unwrap()).fold(0.0, f64::max) > 65.01)
            .map(|j| j.id.clone()).collect()
    };
    let (left, before) = (top(&p.model, &r), top(&m, &fresh(&m)));
    assert!(before.len() > 100 && left.len() <= 5, "{} {}", before.len(), left.len());
    let named: BTreeSet<&str> =
        p.after.problems.iter().filter(|x| x.violation).flat_map(|x| &x.elements).map(Element::id).collect();
    assert!(!left.is_empty() && !p.compliant() && left.iter().all(|id| named.contains(id.as_str())));
}

#[test]
fn edited_stations_are_kept_and_controls_survive() {
    let m = slope(200.0, &STEEP);
    let mut own = go(&m, &Options::default()).model;
    own.junction_mut("PRV-Ç-2-OUT").unwrap().set_primary_demand(1.0);
    let p = go(&own, &Options::default());
    assert!(p.model.valve("PRV-Ç-2").is_some() && p.model.junction("PRV-Ç-2-OUT").unwrap().base_demand() == 1.0);
    assert!(p.assumptions.iter().any(|a| a.contains("PRV-Ç-2-OUT")), "{:?}", p.assumptions);
    no_review_errors(&p.model);
    fresh(&p.model);

    let o = Options { boost: Some(boost()), ..Options::default() };
    let mut own = go(&hill(), &o).model;
    let pump = own.pumps[0].id.clone();
    own.controls.push(format!("LINK {pump} OPEN AT TIME 0"));
    assert_eq!(go(&own, &o).model.controls, own.controls);
    let without = go(&own, &Options::default());
    assert!(without.model.controls.is_empty() && without.assumptions.iter().any(|a| a.contains("1 controls")));
}

#[test]
fn sample_networks_stay_valid() {
    for name in ["Net1", "Net2", "Net3", "uyuflow_EPANET_Showcase"] {
        let m = sample(name);
        for o in [Options::default(), Options { boost: Some(boost()), ..Options::default() }] {
            let p = go(&m, &o);
            no_review_errors(&p.model);
            let (low, high) = pressures(&p.model, &fresh(&p.model));
            // The tanks of the first three stand too high for their lowest districts.
            assert_eq!(p.compliant(), name == "uyuflow_EPANET_Showcase", "{name}");
            assert_eq!(p.compliant(), low >= 20.0 && high <= 65.01, "{name} {low} {high}");
            let flow = [Criterion::MaxVelocity, Criterion::MaxUnitHeadloss];
            assert!(!p.after.problems.iter().any(|x| x.limit.is_some_and(|c| flow.contains(&c))), "{name}");
            assert!(p.after.figures.max_unit_headloss.as_ref().unwrap().value <= 8.0);
            assert!(go(&p.model, &o).is_empty(), "{name}");
        }
    }
}
