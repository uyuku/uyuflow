use std::time::{Duration, Instant};

use super::*;
use crate::analysis::graph::fixtures::sample_path;
use crate::analysis::review::{ReviewOptions, Severity, review_swmm};
use crate::analysis::standards::Criterion;
use crate::cancel::Job;
use crate::geo::elevation::{ElevationOrigin, ElevationProvenance};
use crate::swmm::engine::SwmmEngine;
use crate::swmm::inp;
use crate::swmm::lift_station::PumpCurve;
use crate::swmm::model::{
    Conduit, DirectInflow, LinkOffsets, Manhole, Outfall, OutfallKind, RainGage, RainSource, RoutingModel, StorageUnit, Subcatchment,
    SwmmElementKind, TimeSeries, TimeSeriesEntry, XSection, slope_of,
};
use crate::swmm::results::{SwmmLinkParameter, SwmmNodeParameter};

/// Empty project with steady flows, long enough to fill the pipes. All builders take metres and L/s.
fn project(units: SwmmFlowUnit) -> SwmmModel {
    let mut m = SwmmModel::new_project(units);
    m.options.end_time = "03:00:00".into();
    m.options.report_step = "00:05:00".into();
    m.options.routing_step = "00:00:10".into();
    m
}

fn manhole(m: &mut SwmmModel, id: &str, x: f64, y: f64, ground: f64, lps: f64) {
    let (k, q) = (m.options.flow_units.meters_per_length(), m.options.flow_units.flow_unit().from_lps(lps));
    let mut n = Manhole { id: id.into(), x, y, invert: (ground - 2.0) / k, max_depth: 2.0 / k, ..Manhole::default() };
    n.inflow = DirectInflow { baseline: q, ..DirectInflow::default() };
    n.ground.raw = Some(ground / k);
    m.junctions.push(n);
}

fn outfall(m: &mut SwmmModel, id: &str, x: f64, y: f64, ground: f64, invert: f64) {
    let k = m.options.flow_units.meters_per_length();
    let mut n = Outfall { id: id.into(), x, y, invert: invert / k, ..Outfall::default() };
    n.ground.raw = Some(ground / k);
    m.outfalls.push(n);
}

fn sewer(m: &mut SwmmModel, id: &str, from: &str, to: &str, length: f64) {
    let k = m.options.flow_units.meters_per_length();
    m.conduits.push(Conduit {
        id: id.into(), from: from.into(), to: to.into(), length: length / k, section: XSection::circular(0.3 / k), ..Conduit::default()
    });
}

/// A straight street: manholes `M0…` every `step` metres with the given ground levels, the last one
/// the outfall `OUT`, and an inflow of `lps` at every manhole.
fn street(units: SwmmFlowUnit, ground: &[f64], step: f64, lps: f64, outlet: f64) -> SwmmModel {
    let mut m = project(units);
    let last = ground.len() - 1;
    for (i, z) in ground[..last].iter().enumerate() {
        manhole(&mut m, &format!("M{i}"), step * i as f64, 0.0, *z, lps);
    }
    outfall(&mut m, "OUT", step * last as f64, 0.0, ground[last], outlet);
    for i in 0..last {
        let to = if i + 1 == last { "OUT".into() } else { format!("M{}", i + 1) };
        sewer(&mut m, &format!("C{i}"), &format!("M{i}"), &to, step);
    }
    m
}

/// Streets on a grid of `nx` × `ny` crossings that falls to the outfall at the origin.
pub(super) fn grid(nx: usize, ny: usize, step: f64, fall: f64, lps: f64) -> SwmmModel {
    let mut m = project(SwmmFlowUnit::Lps);
    let id = |x: usize, y: usize| format!("N{x}-{y}");
    for y in 0..ny {
        for x in 0..nx {
            // Bumps of a few decimetres, as in real streets.
            let bump = 0.15 * ((x * 7 + y * 13) % 5) as f64;
            manhole(&mut m, &id(x, y), step * x as f64, step * y as f64, 50.0 + fall * step * (x + y) as f64 + bump, lps);
        }
    }
    outfall(&mut m, "OUT", -step, 0.0, 49.5, 46.0);
    sewer(&mut m, "S-OUT", &id(0, 0), "OUT", step);
    for y in 0..ny {
        for x in 0..nx {
            if x + 1 < nx {
                // Every other street is drawn against the slope.
                let (a, b) = if y % 2 == 0 { (x, x + 1) } else { (x + 1, x) };
                sewer(&mut m, &format!("H{x}-{y}"), &id(a, y), &id(b, y), step);
            }
            if y + 1 < ny {
                sewer(&mut m, &format!("V{x}-{y}"), &id(x, y), &id(x, y + 1), step);
            }
        }
    }
    m
}

fn run(m: &SwmmModel, o: &Options) -> Plan {
    plan(m, o, &Job::default()).unwrap()
}

/// Levels of a conduit in metres.
fn levels(m: &SwmmModel, id: &str) -> (f64, f64) {
    let c = m.conduit(id).unwrap();
    let (a, b) = m.conduit_inverts(c).unwrap();
    let k = m.options.flow_units.meters_per_length();
    (a * k, b * k)
}

fn mm(m: &SwmmModel, id: &str) -> f64 {
    (m.conduit(id).unwrap().section.height() * m.options.flow_units.meters_per_length() * 1000.0).round()
}

/// Checks a compliant design from outside: the geometry of the model, a new simulation and the
/// independent model review.
fn assert_sound(p: &Plan) {
    assert!(p.compliant, "{:#?}\n{:#?}", p.unresolved, p.violations);
    assert_geometry(p, |_| p.model.settings.design.value(Criterion::MaxManholeDepth).unwrap());
    let r = SwmmEngine::run(&p.model).unwrap();
    for reach in &p.reaches {
        let i = r.link_idx(&reach.conduit).unwrap();
        let full = r.link_full_depth[i];
        let fill = r.link_series(SwmmLinkParameter::Depth).column(i).fold(0.0, f64::max) / full;
        assert!(fill <= 0.706, "{} is {fill} full", reach.conduit);
        let n = r.node_idx(&reach.from).unwrap();
        assert_eq!(r.node_series(SwmmNodeParameter::Flooding).column(n).fold(0.0, f64::max), 0.0);
    }
    assert!(r.report.contains("No nodes were flooded"), "{}", r.report);
    let review = review_swmm(&p.model, Some(&r), &ReviewOptions::default());
    let serious: Vec<_> = review.findings.iter().filter(|f| f.severity() == Severity::Error).collect();
    assert!(serious.is_empty(), "{serious:#?}");
}

fn assert_geometry(p: &Plan, limit: impl Fn(&str) -> f64) {
    let (m, basis) = (&p.model, &p.model.settings.design);
    let k = m.options.flow_units.meters_per_length();
    for r in &p.reaches {
        let c = m.conduit(&r.conduit).unwrap();
        let (a, b) = levels(m, &c.id);
        let d = c.section.height() * k;
        let slope = slope_of(a - b, c.length * k).unwrap();
        let (flattest, steepest, _) = basis.slope_limits(1000.0 * d);
        assert!(slope >= flattest * 0.9999 && slope <= steepest * 1.0001, "{}: {slope} not in {flattest}..{steepest}", c.id);
        for (id, z) in [(&c.from, a), (&c.to, b)] {
            let n = m.node(id).unwrap();
            assert!(z >= n.invert * k - 1e-6, "{} lies below the invert of {id}", c.id);
            let ground = n.ground.design.or(n.ground.raw).unwrap() * k;
            assert!(ground - z <= limit(&c.id) + 0.002, "{} is {} deep at {id}", c.id, ground - z);
            if n.kind != SwmmElementKind::Outfall {
                assert!(ground - z - d >= 1.5 - 1e-6, "{} has {} of cover at {id}", c.id, ground - z - d);
                assert!((n.rim().unwrap() * k - ground).abs() < 0.002);
            }
        }
        // No smaller pipe follows, and the water always finds its outlet at the bottom.
        for next in p.reaches.iter().filter(|n| n.from == r.to && !n.head_reach) {
            assert!(next.diameter_mm >= r.diameter_mm - 0.01, "{} after {}", next.conduit, r.conduit);
            assert!(next.invert_from_m <= r.invert_to_m + 1e-6 && next.invert_from_m <= m.node(&r.to).unwrap().invert * k + 1e-6);
        }
    }
}

fn assert_stable(p: &Plan, o: &Options) {
    let again = run(&p.model, o);
    let differ: Vec<_> = again.reaches.iter().zip(&p.reaches).filter(|(a, b)| a != b).map(|(a, b)| format!("{a:?}\n{b:?}\n")).collect();
    assert!(again.changes.is_empty(), "{o:?}\n{}", differ.join("\n"));
    assert_eq!(again.model, p.model);
}

/// Discharge of a circular pipe filled to 70 %, from the tabulated ratio of 0.837 to the full pipe.
fn at_70_percent(d: f64, slope: f64, n: f64) -> f64 {
    0.837 * std::f64::consts::PI / 4.0 * d * d * (d / 4.0).powf(2.0 / 3.0) * slope.sqrt() / n * 1000.0
}

#[test]
fn three_reaches_match_a_hand_calculation() {
    // 2 % ground, 1.50 m of cover: Ø200 starts 1.70 m deep and follows the ground.
    let m = street(SwmmFlowUnit::Lps, &[100.0, 99.0, 98.0, 97.0], 50.0, 20.0, 94.0);
    let p = run(&m, &Options::default());
    assert_sound(&p);
    assert_eq!([mm(&p.model, "C0"), mm(&p.model, "C1"), mm(&p.model, "C2")], [200.0, 200.0, 250.0]);
    let s = 1.0 / (50.0f64 * 50.0 - 1.0).sqrt();
    assert!(at_70_percent(0.2, s, 0.012) > 40.0 && at_70_percent(0.2, s, 0.012) < 60.0 && at_70_percent(0.25, s, 0.012) > 60.0);
    let near = |a: (f64, f64), b: (f64, f64)| assert!((a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6, "{a:?} instead of {b:?}");
    near(levels(&p.model, "C0"), (98.3, 97.3));
    near(levels(&p.model, "C1"), (97.3, 96.3));
    // Crowns are level at the larger pipe: 96.30 + 0.20 = 96.25 + 0.25.
    near(levels(&p.model, "C2"), (96.25, 95.25));
    assert_eq!(p.model.node("M2").unwrap().invert, 96.25);
    assert_eq!(p.model.junctions[2].max_depth, 1.75);
    assert_eq!(p.model.outfalls[0].invert, 94.0);
    // Inverts instead of crowns: the 5 cm between them disappear.
    let p = run(&m, &Options { alignment: Alignment::Invert, ..Options::default() });
    assert_sound(&p);
    near(levels(&p.model, "C1"), (97.3, 96.25));
    // Trenches 0.80 m wide with 0.10 m of bedding: 50 m · 0.8 m · (1.80 + 1.825 + 1.85) m.
    assert!((p.after.excavation_m3 - 219.0).abs() < 0.1, "{}", p.after.excavation_m3);
    assert!(p.changes.iter().any(|c| c.property == Property::Diameter && c.old == "300" && c.new == "200" && c.unit == "mm"));
    assert!(p.changes.iter().all(|c| !c.reason.is_empty()));
}

#[test]
fn the_project_is_untouched_and_a_second_design_changes_nothing() {
    let m = grid(5, 4, 60.0, 0.006, 1.5);
    let copy = m.clone();
    let o = Options::default();
    let p = run(&m, &o);
    assert_eq!(m, copy);
    assert_sound(&p);
    assert!(p.model.junctions.len() > m.junctions.len(), "60 m need a manhole in between");
    assert_stable(&p, &o);
    // Also when everything is routed again, or the directions are kept as they are.
    assert_stable(&p, &Options { routing: Routing::Fresh, ..o.clone() });
    assert_stable(&p, &Options { routing: Routing::Keep, ..o });
}

#[test]
fn a_steep_street_gets_drops() {
    // 12 % ground, 6.67 % allowed: 50 m of street fall 6 m, the sewer 3.33 m.
    let ground: Vec<f64> = (0..6).map(|i| 200.0 - 6.0 * f64::from(i)).collect();
    let m = street(SwmmFlowUnit::Lps, &ground, 50.0, 4.0, 160.0);
    let o = Options::default();
    let p = run(&m, &o);
    assert_sound(&p);
    assert_eq!(p.model.junctions.len(), 5, "8 m of depth leave room for drops of 2.7 m");
    assert_eq!(p.drops.len(), 4);
    let d = &p.drops[0];
    assert!(d.height_m > 2.6 && d.height_m < 2.8, "{d:?}");
    // The energy of the fall and nothing else is lost: both pipes flow alike.
    assert!((d.energy_loss_m - d.height_m).abs() < 0.1 && (d.power_w / (9806.65 * 0.004 * d.energy_loss_m) - 1.0).abs() < 0.02, "{d:?}");
    assert!((d.jet_throw_m - d.velocity * (2.0 * d.height_m / 9.80665).sqrt()).abs() < 1e-9 && d.velocity > 1.0);
    assert_stable(&p, &o);

    // 30 %: the sewer would have to start 12.7 m deep, so further manholes are needed.
    let ground: Vec<f64> = (0..6).map(|i| 200.0 - 15.0 * f64::from(i)).collect();
    let m = street(SwmmFlowUnit::Lps, &ground, 50.0, 4.0, 110.0);
    let p = run(&m, &Options { add_manholes: false, ..o.clone() });
    assert!(!p.compliant && p.unresolved.iter().all(|u| u.reason == Reason::SteepGround));
    assert!(p.unresolved[0].choices.contains(&Choice::AddManholes));
    let q = resolve(&p, &Choice::AddManholes, &Job::default()).unwrap();
    assert_sound(&q);
    assert!(q.model.junctions.len() > 5);
    assert_stable(&q, &o);
}

fn flat(lps: f64) -> SwmmModel {
    street(SwmmFlowUnit::Lps, &[100.0; 48], 50.0, lps, 86.0)
}

/// Nothing that was pumped runs back: the conduits carry no more than enters along them, in L/s.
fn assert_no_return(q: &Plan, carries: &[(&str, f64)]) {
    let r = SwmmEngine::run(&q.model).unwrap();
    for (id, inflow) in carries {
        let peak = r.link_series(SwmmLinkParameter::Flow).column(r.link_idx(id).unwrap()).map(f64::abs).fold(0.0, f64::max);
        assert!(peak <= inflow + 0.05, "{id} carries {peak} L/s, {inflow} L/s enter");
    }
}

fn complete(spec: &LiftStationSpec) -> LiftStationSpec {
    LiftStationSpec {
        roughness: Some(130.0),
        minor_k: Some(4.0),
        diameter_m: Some(0.15),
        installed_pumps: Some(2),
        duty_pumps: Some(1),
        pump_curve: Some(PumpCurve::new(&[(0.0, 22.0), (25.0, 18.0), (40.0, 14.0), (55.0, 8.0)])),
        plan_area_m2: Some(12.0),
        bottom_level: Some(89.0),
        start_depth_m: Some(2.0),
        stop_depth_m: Some(0.8),
        min_submergence_m: Some(0.6),
        max_starts_per_hour: Some(8.0),
        ..spec.clone()
    }
}

#[test]
fn a_flat_street_becomes_too_deep_and_is_solved_by_a_lift_station() {
    // Ø200 falls 1:300, so 8.00 m are reached after (8.00 − 1.70) · 300 = 1,890 m.
    let m = flat(0.3);
    let o = Options::default();
    let p = run(&m, &o);
    assert!(!p.compliant);
    assert_eq!(p.unresolved.len(), 1, "{:#?}", p.unresolved);
    let u = &p.unresolved[0];
    assert_eq!((u.reason, u.conduit.as_str()), (Reason::LongFlatRoute, "C37"));
    let r = &u.reaches[0];
    assert!((r.depth_to_m - (1.7 + 1900.0 / 300.0)).abs() < 0.05 && r.depth_limit_m == 8.0 && r.length_m == 50.0 && r.diameter_m == 0.2, "{r:?}");
    assert_eq!(u.reaches.len(), 47 - 37);
    assert_eq!((u.site.node.as_str(), u.position), ("M37", Point2::new(37.5 * 50.0, 0.0)));
    assert!((u.site.peak_lps - 38.0 * 0.3).abs() < 0.6 && u.site.average_lps.is_some());
    assert!((u.site.discharge_level.unwrap() - 98.3).abs() < 1e-6 && u.site.length_m.unwrap() >= 50.0);
    // The slope is never flattened below the limit to hide the problem.
    assert_geometry(&p, |_| f64::MAX);

    let Some(Choice::LiftStation(spec)) = u.choices.iter().find(|c| matches!(c, Choice::LiftStation(_))) else {
        panic!("{:?}", u.choices)
    };
    // Nobody but the engineer can choose the pump.
    assert!(matches!(resolve(&p, &Choice::LiftStation(spec.clone()), &Job::default()), Err(DesignError::Station(_))));
    let q = resolve(&p, &Choice::LiftStation(Box::new(complete(spec))), &Job::default()).unwrap();
    assert!(q.compliant, "{:#?} {:#?}", q.unresolved, q.violations);
    assert_geometry(&q, |_| 8.0);
    assert_eq!(q.model.lift_stations.len(), 1);
    assert_eq!(q.model.node("M37").unwrap().kind, SwmmElementKind::Storage);
    let behind = format!("C{}", 37 + (u.site.length_m.unwrap() / 50.0).round() as usize);
    let (start, d) = (levels(&q.model, &behind).0, mm(&q.model, &behind) / 1000.0);
    assert!((start - (100.0 - 1.5 - d)).abs() < 1e-6, "the sewer starts again below least cover: {start}");
    let r = SwmmEngine::run(&q.model).unwrap();
    let main = r.link_idx(&q.model.lift_stations[0].force_main).unwrap();
    assert!(r.link_series(SwmmLinkParameter::Flow).column(main).fold(0.0, f64::max) > 11.0, "the pump delivers");
    assert_stable(&q, &o);

    // The other way out.
    let deeper = u.choices.iter().find(|c| matches!(c, Choice::AllowDepth { .. })).unwrap();
    let q = resolve(&p, deeper, &Job::default()).unwrap();
    assert!(q.compliant, "{:#?}", q.unresolved);
    assert_eq!(q.model.conduits, p.model.conduits);
}

#[test]
fn a_basin_is_pumped_over_the_ridge() {
    // From M4 the ground rises by 8 m until M8 and then falls to the outfall.
    let ground = [100.0, 99.0, 98.0, 97.0, 96.0, 98.0, 100.0, 102.0, 104.0, 102.0, 100.0];
    let m = street(SwmmFlowUnit::Lps, &ground, 50.0, 1.0, 97.0);
    let p = run(&m, &Options::default());
    let u = p.unresolved.iter().find(|u| u.reason == Reason::GroundRises).unwrap_or_else(|| panic!("{:#?}", p.unresolved));
    // The station stands at the lowest place and pumps to the first one from where gravity works.
    assert_eq!((u.site.node.as_str(), u.site.discharge_node.as_str()), ("M4", "M6"), "{u:#?}");
    assert!(u.text.contains("M4"), "{}", u.text);
    let Some(Choice::LiftStation(spec)) = u.choices.iter().find(|c| matches!(c, Choice::LiftStation(_))) else { panic!("{u:#?}") };
    let spec = LiftStationSpec { bottom_level: Some(91.5), ..complete(spec) };
    let q = resolve(&p, &Choice::LiftStation(Box::new(spec)), &Job::default()).unwrap();
    assert!(q.compliant, "{:#?} {:#?}", q.unresolved, q.violations);
    assert_geometry(&q, |_| 8.0);
    // The street between the station and the ridge drains back to the station.
    let c = q.reaches.iter().find(|r| r.conduit == "C4").unwrap();
    assert_eq!((c.from.as_str(), c.to.as_str(), c.head_reach), ("M5", "M4", false));
    assert_no_return(&q, &[("C5", 0.0), ("C4", 1.0)]);
}

#[test]
fn high_outlets_and_raised_ground_are_decisions() {
    let m = street(SwmmFlowUnit::Lps, &[100.0; 11], 50.0, 1.0, 97.5);
    let o = Options::default();
    let p = run(&m, &o);
    // 1.70 m of depth and 500 / 300 m of fall lead to 96.633.
    let u = &p.unresolved[0];
    assert_eq!((p.unresolved.len(), u.reason, u.conduit.as_str()), (1, Reason::OutletTooHigh, "C9"));
    assert!((97.5 - p.model.outfalls[0].invert - 0.867).abs() < 0.012 && !p.compliant);
    assert!(p.changes.iter().any(|c| c.property == Property::Invert && c.reason.contains("not confirmed")));
    let lower = u.choices.iter().find(|c| matches!(c, Choice::LowerOutlet { .. })).unwrap();
    let q = resolve(&p, lower, &Job::default()).unwrap();
    assert_sound(&q);
    assert_eq!(q.model.outfalls[0].invert, p.model.outfalls[0].invert);
    assert_stable(&q, &o);
    // Raising the first manhole alone does not help here: the others have no spare cover.
    assert!(!u.choices.iter().any(|c| matches!(c, Choice::RaiseGround { .. })));

    // One hollow in a falling street pulls the whole sewer down.
    let ground = [100.0, 99.5, 96.0, 98.5, 98.0, 97.5];
    let m = street(SwmmFlowUnit::Lps, &ground, 50.0, 1.0, 94.0);
    let p = run(&m, &o);
    let u = &p.unresolved[0];
    let raise = u.choices.iter().find(|c| matches!(c, Choice::RaiseGround { .. })).unwrap_or_else(|| panic!("{u:#?}"));
    let q = resolve(&p, raise, &Job::default()).unwrap();
    assert_sound(&q);
    assert_eq!(q.model.node("M2").unwrap().ground.raw, Some(96.0), "the record of the survey stays");
    assert!(q.ground.iter().any(|d| d.node == "M2" && d.design_m > 96.15 && d.design_m < 96.3));
    assert_stable(&q, &o);
}

#[test]
fn streets_with_loops_drain_downhill() {
    let m = grid(6, 5, 40.0, 0.01, 1.0);
    let p = run(&m, &Options::default());
    assert_sound(&p);
    assert_eq!(p.model.conduits.len(), m.conduits.len(), "no conduit disappears");
    let heads = p.reaches.iter().filter(|r| r.head_reach).count();
    assert_eq!(heads, m.conduits.len() - m.junctions.len(), "one outlet for every manhole");
    assert!(p.notes.iter().any(|n| n.starts_with(&format!("{heads} conduits start above"))));
    // Everything arrives.
    let out = p.reaches.iter().find(|r| r.to == "OUT").unwrap();
    assert!((out.flow_lps - 30.0).abs() < 0.3, "{out:?}");
    assert!(p.changes.iter().any(|c| c.property == Property::Direction));
    // As drawn, the streets run uphill or in circles.
    let keep = plan(&m, &Options { routing: Routing::Keep, ..Options::default() }, &Job::default());
    assert!(matches!(keep, Err(DesignError::NoRoute(_) | DesignError::Circular(_))), "{:?}", keep.map(|p| p.summary()));
}

#[test]
fn two_outfalls_share_a_ridge() {
    let mut m = street(SwmmFlowUnit::Lps, &[97.0, 98.0, 99.0, 100.0, 99.0, 98.0, 97.0], 50.0, 2.0, 94.0);
    outfall(&mut m, "Batı", -50.0, 0.0, 96.0, 93.0);
    sewer(&mut m, "Çıkış", "M0", "Batı", 50.0);
    let p = run(&m, &Options::default());
    assert_sound(&p);
    let flow = |id: &str| p.reaches.iter().find(|r| r.to == id).unwrap().flow_lps;
    assert!((flow("OUT") + flow("Batı") - 12.0).abs() < 0.2 && flow("OUT") > 3.0 && flow("Batı") > 3.0);
    assert_eq!(p.systems.len(), 1, "the ridge manhole joins both sides");

    // Without the reach over the ridge there are two systems that can be accepted one by one.
    m.conduits.retain(|c| c.id != "C3");
    let p = run(&m, &Options::default());
    assert_sound(&p);
    assert_eq!(p.systems.len(), 2);
    let west = p.systems.iter().position(|s| s.outlet == "Batı").unwrap();
    let part = p.accept(&[west]);
    assert_eq!(part.conduit("Çıkış"), p.model.conduit("Çıkış"));
    assert_eq!(part.conduit("C0"), p.model.conduit("C0"));
    assert_eq!(part.conduit("C5"), m.conduit("C5"));
    assert_eq!(part.junctions[5], m.junctions[5]);
    SwmmEngine::run(&part).unwrap();
    assert_eq!(p.accept(&[]), m);
    assert_eq!(p.accept(&[0, 1]), p.model);
    let listed: usize = p.systems.iter().map(|s| s.changes.len()).sum();
    assert_eq!(listed, p.changes.len(), "every change belongs to one system");
}

#[test]
fn offsets_and_units_do_not_change_the_design() {
    let ground = [100.0, 99.0, 95.0, 94.8, 94.0, 93.0];
    let base = run(&street(SwmmFlowUnit::Lps, &ground, 45.72, 15.0, 88.0), &Options::default());
    assert_sound(&base);
    assert!(!base.drops.is_empty() || base.model.conduits.iter().any(|c| c.out_offset.is_some()), "the case has offsets");

    let mut m = street(SwmmFlowUnit::Lps, &ground, 45.72, 15.0, 88.0);
    m.options.link_offsets = LinkOffsets::Elevation;
    let p = run(&m, &Options::default());
    assert_sound(&p);
    for c in &base.model.conduits {
        assert_eq!(levels(&base.model, &c.id), levels(&p.model, &c.id));
    }

    for units in [SwmmFlowUnit::Cfs, SwmmFlowUnit::Gpm, SwmmFlowUnit::Mgd, SwmmFlowUnit::Cms] {
        let p = run(&street(units, &ground, 45.72, 15.0, 88.0), &Options::default());
        assert_sound(&p);
        for c in &base.model.conduits {
            let ((a, b), (x, y)) = (levels(&base.model, &c.id), levels(&p.model, &c.id));
            assert!((a - x).abs() < 0.004 && (b - y).abs() < 0.004, "{units:?} {}: {a} {b} and {x} {y}", c.id);
            assert_eq!(mm(&base.model, &c.id), mm(&p.model, &c.id), "{units:?}");
        }
        assert!((p.after.excavation_m3 / base.after.excavation_m3 - 1.0).abs() < 0.005);
        assert_stable(&p, &Options::default());
    }
}

#[test]
fn backwater_is_reported_and_never_called_compliant() {
    let mut m = street(SwmmFlowUnit::Lps, &[100.0, 99.8, 99.6, 99.4, 99.2], 50.0, 10.0, 96.0);
    let free = run(&m, &Options::default());
    assert_sound(&free);
    // The level at the outfall rises within an hour, faster would only cause a surge.
    let entries = [("0:00", 96.0), ("1:00", 98.6), ("9:00", 98.6)].map(|(t, v)| TimeSeriesEntry::new(t, v)).to_vec();
    m.time_series.push(TimeSeries { id: "GEL-GİT".into(), entries, file: None });
    m.outfalls[0].kind = OutfallKind::TimeSeries("GEL-GİT".into());
    let p = run(&m, &Options::default());
    assert!(!p.compliant && p.unresolved.is_empty(), "{:#?} {:#?}", p.unresolved, p.reaches);
    assert!(p.violations.iter().any(|v| v.limit == Limit::Surcharge) && p.violations.iter().any(|v| v.limit == Limit::Fullness));
    assert!(p.after.hydraulics.unwrap().surcharged_nodes > 0);
    // A freeboard of the engineer's choice is checked against the rim.
    let too_high = |p: &Plan| -> Vec<(String, f64)> {
        p.violations.iter().filter(|v| v.limit == Limit::Freeboard).map(|v| (v.element.clone().unwrap().id, v.value)).collect()
    };
    // Friction in drowned pipes of the usual size would lift the water to 0.17 m below the rims.
    // Larger ones bring it down where the level at the outfall allows it, ...
    let p = run(&m, &Options { freeboard_m: Some(0.5), ..Options::default() });
    assert!(too_high(&p).is_empty() && !p.compliant, "{:#?}", p.violations);
    // ... which is not the case for 99.40 − 1.20 = 98.20 < 98.60.
    let p = run(&m, &Options { freeboard_m: Some(1.2), ..Options::default() });
    let high = too_high(&p);
    assert!(high.iter().any(|(id, free)| id == "M3" && (0.6..0.81).contains(free)) && high.iter().all(|(id, _)| id != "M0"), "{high:?}");
}

#[test]
fn missing_data_is_named() {
    let o = Options::default();
    let good = street(SwmmFlowUnit::Lps, &[100.0, 99.0, 98.0], 50.0, 5.0, 94.0);
    let fail = |edit: &dyn Fn(&mut SwmmModel), o: &Options| {
        let mut m = good.clone();
        edit(&mut m);
        plan(&m, o, &Job::default()).map(|p| p.summary()).unwrap_err()
    };
    let e = fail(&|m| m.junctions[1].ground.raw = None, &o);
    assert!(matches!(&e, DesignError::MissingGround(n) if n == &["M1"]), "{e}");
    assert!(run(&{ let mut m = good.clone(); m.junctions[1].ground.raw = None; m }, &Options { ground_from_rims: true, ..o.clone() }).compliant);
    assert!(matches!(fail(&|m| m.outfalls.clear(), &o), DesignError::Broken(_)));
    let e = fail(&|m| { m.outfalls.clear(); m.conduits.pop(); }, &o);
    assert!(matches!(e, DesignError::NoOutfall), "{e}");
    let e = fail(&|m| m.junctions.iter_mut().for_each(|n| n.inflow.baseline = 0.0), &o);
    assert!(matches!(&e, DesignError::NoFlow(t) if t.contains("inflows")), "{e}");
    let e = fail(&|m| { manhole(m, "Yalnız", 0.0, 9.0, 90.0, 1.0); manhole(m, "Ada", 9.0, 9.0, 90.0, 1.0); sewer(m, "Kopuk", "Yalnız", "Ada", 9.0); }, &o);
    assert!(matches!(&e, DesignError::NoRoute(n) if n.len() == 2), "{e}");
    let e = fail(&|m| sewer(m, "C9", "M0", "OUT", 90.0), &o);
    assert!(matches!(&e, DesignError::OutfallLinks(n) if n == &["OUT"]), "{e}");
    assert!(matches!(fail(&|m| m.conduits.clear(), &o), DesignError::NothingToDesign));
    assert!(matches!(plan(&SwmmModel::default(), &o, &Job::default()), Err(DesignError::NothingToDesign)));
    for edit in [
        (&|m: &mut SwmmModel| m.conduits[0].length = f64::NAN) as &dyn Fn(&mut SwmmModel),
        &|m| m.conduits[0].length = 0.0,
        &|m| m.conduits[0].to = "yok".into(),
        &|m| m.conduits[0].to = "M0".into(),
        &|m| m.conduits[1].id = "c0".into(),
        &|m| m.junctions[1].id = "m0".into(),
        &|m| m.junctions[1].invert = f64::INFINITY,
    ] {
        assert!(matches!(fail(edit, &o), DesignError::Broken(_)));
    }
    let e = fail(&|_| {}, &Options { diameters_mm: Some(vec![100.0]), ..o.clone() });
    assert!(matches!(e, DesignError::Limits(_)), "{e}");
    let job = Job::default();
    job.cancel();
    assert!(matches!(plan(&good, &o, &job), Err(DesignError::Cancelled)));
}

#[test]
fn small_lists_and_large_flows_are_unresolved() {
    let m = street(SwmmFlowUnit::Lps, &[100.0, 99.0, 98.0, 97.0], 50.0, 60.0, 93.0);
    let p = run(&m, &Options { diameters_mm: Some(vec![200.0, 250.0]), ..Options::default() });
    assert!(!p.compliant && p.unresolved.iter().any(|u| u.reason == Reason::NoDiameter && u.conduit == "C2"), "{:#?}", p.unresolved);
    let p = run(&m, &Options::default());
    assert_sound(&p);
}

#[test]
fn long_conduits_are_divided_exactly() {
    let mut m = street(SwmmFlowUnit::Lps, &[100.0, 97.0, 96.5], 130.7, 5.0, 92.0);
    m.conduits[0].vertices = vec![Point2::new(40.0, 30.0), Point2::new(90.0, 30.0)];
    m.conduits[0].losses.entry = 0.5;
    m.conduits[0].losses.exit = 1.0;
    m.conduits[0].losses.average = 0.3;
    let o = Options::default();
    let p = run(&m, &o);
    assert_sound(&p);
    let parts: Vec<&Conduit> = p.model.conduits.iter().filter(|c| c.id == "C0" || c.id.starts_with("C0-")).collect();
    assert_eq!(parts.len(), 3);
    assert_eq!(parts.iter().map(|c| c.length).sum::<f64>(), 130.7);
    assert!(parts.windows(2).all(|w| w[0].to == w[1].from) && parts[0].from == "M0" && parts[2].to == "M1");
    assert_eq!((parts[0].losses.entry, parts[1].losses.entry, parts[2].losses.exit, parts[0].losses.exit), (0.5, 0.0, 1.0, 0.0));
    assert!((parts.iter().map(|c| c.losses.average).sum::<f64>() - 0.3).abs() < 1e-12);
    // The line on the map stays the same line.
    let at = |id: &str| p.model.node(id).unwrap().pos;
    let line: Vec<Point2> = parts.iter().flat_map(|c| std::iter::once(at(&c.from)).chain(c.vertices.iter().copied())).chain([at("M1")]).collect();
    let drawn = [Point2::new(0.0, 0.0), Point2::new(40.0, 30.0), Point2::new(90.0, 30.0), Point2::new(130.7, 0.0)];
    assert!((crate::geometry::polyline_length(&line) - crate::geometry::polyline_length(&drawn)).abs() < 1e-9);
    assert!(drawn.iter().all(|v| line.contains(v)));
    // The ground between two manholes is interpolated and marked as such, not surveyed.
    let n = p.model.node(&parts[0].to).unwrap();
    assert_eq!(n.ground.raw, None);
    assert!((n.ground.design.unwrap() - 99.0).abs() < 0.001);
    assert_eq!(p.model.elevation_provenance[n.id].origin, ElevationOrigin::Derived);
    assert_stable(&p, &o);
    // A changed survey moves the inserted manholes with it.
    let mut m = p.model.clone();
    m.junctions[0].ground.raw = Some(103.0);
    let q = run(&m, &o);
    assert_sound(&q);
    assert!((q.model.node(&parts[0].to).unwrap().ground.design.unwrap() - 101.0).abs() < 0.001);
    let p = run(&m, &Options { add_manholes: false, ..o });
    assert!(p.model.conduits.len() == q.model.conduits.len() && !p.changes.is_empty());
}

#[test]
fn smoothing_moves_fetched_levels_only_and_only_within_the_tolerance() {
    let ground = [100.0, 99.0, 99.6, 98.0, 98.3, 97.0];
    let mut m = street(SwmmFlowUnit::Lps, &ground, 50.0, 2.0, 93.0);
    for n in &m.junctions {
        // M4 is surveyed.
        let origin = if n.id == "M4" { ElevationOrigin::Manual } else { ElevationOrigin::Fetched };
        m.elevation_provenance.insert(n.id.clone(), ElevationProvenance::new(n.ground.raw.unwrap(), origin, true));
    }
    let plain = run(&m, &Options::default());
    assert!(plain.ground.is_empty() && plain.model.junctions.iter().all(|n| n.ground.design == n.ground.raw));
    let o = Options { smoothing_m: Some(0.25), ..Options::default() };
    let p = run(&m, &o);
    assert_sound(&p);
    let design = |id: &str| p.model.node(id).unwrap().ground.design.unwrap();
    // 99.0 and 99.6 meet at 99.3 but may move by 0.25 only; 98.0 is lifted towards the survey.
    assert!((design("M1") - 99.25).abs() < 1e-6 && (design("M2") - 99.35).abs() < 1e-6, "{} {}", design("M1"), design("M2"));
    assert!((design("M3") - 98.25).abs() < 1e-6 && design("M4") == 98.3);
    assert!(p.model.junctions.iter().zip(&m.junctions).all(|(a, b)| a.ground.raw == b.ground.raw));
    let d = p.ground.iter().find(|d| d.node == "M2").unwrap();
    assert!((d.raw_m - 99.6).abs() < 1e-9 && d.cover_on_raw_m > 1.5);
    assert_stable(&p, &o);
}

#[test]
fn storm_runoff_and_given_structures() {
    // A storm of 60 mm/h on one hectare, a channel and a tank that keep their levels.
    let mut m = street(SwmmFlowUnit::Lps, &[100.0, 99.0, 98.0, 97.0, 96.0], 50.0, 0.0, 90.0);
    let entries = [("0:00", 60.0), ("0:30", 60.0), ("1:00", 0.0)].map(|(t, v)| TimeSeriesEntry::new(t, v)).to_vec();
    m.time_series.push(TimeSeries { id: "STORM".into(), entries, file: None });
    m.rain_gages.push(RainGage {
        id: "G".into(), format: "INTENSITY".into(), interval: "0:30".into(), snow_catch: 1.0,
        source: RainSource::TimeSeries("STORM".into()), position: None,
    });
    let mut s = Subcatchment::new("S1", true, m.options.infiltration);
    (s.rain_gage, s.outlet, s.imperv_pct) = ("G".into(), "M0".into(), 90.0);
    m.subcatchments.push(s);
    let o = Options::default();
    let p = run(&m, &o);
    assert_sound(&p);
    let peak = p.reaches[0].flow_lps;
    // Rational method: 1 ha · 60 mm/h = 167 L/s.
    assert!(peak > 100.0 && peak < 167.0, "{peak}");
    assert!(at_70_percent(p.reaches[0].diameter_mm / 1000.0, p.reaches[0].slope, 0.012) >= peak * 0.99);
    assert_stable(&p, &o);

    // M2 becomes a tank with a given bottom, the last reach a kept pipe.
    let tank = StorageUnit { id: "M2".into(), x: 100.0, invert: 94.5, max_depth: 3.5, ground: m.junctions[2].ground, ..StorageUnit::default() };
    m.junctions.remove(2);
    m.storages.push(tank);
    m.conduits[3].in_offset = None;
    m.junctions.last_mut().unwrap().invert = 93.0;
    m.junctions.last_mut().unwrap().max_depth = 4.0;
    let o = Options { keep: ["c3".to_owned()].into(), ..o };
    let p = run(&m, &o);
    assert_eq!(p.model.conduit("C3"), m.conduit("C3"));
    assert_eq!(p.model.storages[0].invert, 94.5);
    assert_eq!(p.model.node("M3").unwrap().invert, 93.0, "a kept pipe keeps its manhole");
    assert!(levels(&p.model, "C1").1 >= 94.5 && levels(&p.model, "C2").0 >= 94.5);
    assert_eq!(p.reaches.len(), 3);
    assert_eq!(p.systems.len(), 2, "the tank separates the levels: {:#?}", p.systems);
}

#[test]
fn drop_manholes_of_earlier_versions_can_be_merged() {
    let mut m = street(SwmmFlowUnit::Lps, &[100.0, 98.0, 96.0], 40.0, 5.0, 90.0);
    m.conduits[0].to = "DM-1".into();
    m.conduits[0].length = 15.0;
    manhole(&mut m, "DM-1", 15.0, 0.0, 99.25, 0.0);
    manhole(&mut m, "DM-2", 30.0, 3.0, 98.5, 0.0);
    sewer(&mut m, "L-1", "DM-1", "DM-2", 15.0);
    sewer(&mut m, "L-2", "DM-2", "M1", 10.0);
    let o = Options::default();
    let p = run(&m, &o);
    assert_sound(&p);
    assert_eq!(p.model.junctions.len(), 4, "ordinary manholes by default");
    let o = Options { merge_drop_manholes: true, ..o };
    let p = run(&m, &o);
    assert_sound(&p);
    assert_eq!(p.model.junctions.len(), 2);
    let c = p.model.conduit("C0").unwrap();
    assert_eq!((c.to.as_str(), c.length, &c.vertices[..]), ("M1", 40.0, &[Point2::new(15.0, 0.0), Point2::new(30.0, 3.0)][..]));
    assert_eq!(p.changes.iter().filter(|c| c.property == Property::Removed).count(), 4);
    assert_eq!(p.systems.len(), 1);
    assert_stable(&p, &o);
}

#[test]
fn another_route_is_offered_and_taken() {
    // As drawn, the water of M1 climbs over the hill at M2 although M3 lies lower.
    let mut m = project(SwmmFlowUnit::Lps);
    for (id, x, y, z) in [("M0", 0.0, 0.0, 100.0), ("M1", 50.0, 0.0, 99.0), ("M2", 100.0, 0.0, 107.0), ("M3", 50.0, 50.0, 98.5), ("M4", 100.0, 50.0, 98.0)] {
        manhole(&mut m, id, x, y, z, 2.0);
    }
    outfall(&mut m, "OUT", 150.0, 50.0, 97.5, 93.0);
    for (id, a, b) in [("A", "M0", "M1"), ("B", "M1", "M2"), ("C", "M2", "M4"), ("D", "M3", "M1"), ("E", "M3", "M4"), ("F", "M4", "OUT")] {
        sewer(&mut m, id, a, b, 50.0);
        m.conduits.last_mut().unwrap().in_offset = (id == "D").then_some(0.2);
    }
    let p = run(&m, &Options { routing: Routing::Keep, ..Options::default() });
    let u = p.unresolved.iter().find(|u| u.conduit == "B").unwrap_or_else(|| panic!("{:#?}", p.unresolved));
    let way = u.choices.iter().find(|c| **c == Choice::Reroute { node: "M1".into(), conduit: "D".into() }).unwrap_or_else(|| panic!("{u:#?}"));
    let q = resolve(&p, way, &Job::default()).unwrap();
    assert_sound(&q);
    let d = q.model.conduit("D").unwrap();
    assert_eq!((d.from.as_str(), d.to.as_str()), ("M1", "M3"));
    assert!(resolve(&p, &Choice::Reroute { node: "M4".into(), conduit: "C".into() }, &Job::default()).is_err());
    assert_sound(&run(&m, &Options::default()));
}

#[test]
fn the_showcase_sample_can_be_designed() {
    let m = inp::read(&sample_path("uyuflow_SWMM_Showcase")).unwrap().model;
    let o = Options { ground_from_rims: true, ..Options::default() };
    assert!(matches!(plan(&m, &Options::default(), &Job::default()), Err(DesignError::MissingGround(_))));
    let p = run(&m, &o);
    // Channels, pump and storage keep their levels.
    let kept = |m: &SwmmModel, id: &str| (levels(m, id), m.conduit(id).unwrap().section.clone());
    for id in ["C6", "C7", "C8"] {
        assert_eq!(kept(&p.model, id), kept(&m, id));
    }
    let designed = |id: &str| p.reaches.iter().any(|r| r.conduit == id);
    assert!(["C1", "C2", "C3", "C4", "C5"].into_iter().all(designed) && !["C6", "C7", "C8"].into_iter().any(designed));
    let text = inp::write(&p.model);
    let back = inp::parse(&text).model;
    let r = SwmmEngine::run(&back).unwrap();
    assert!(r.continuity.flow.abs() < 10.0);
    assert!(p.violations.iter().all(|v| !v.text.is_empty()));
    assert_stable(&p, &o);
}

#[test]
fn five_thousand_conduits_take_few_runs_and_stop_at_once() {
    let m = grid(50, 51, 45.0, 0.004, 0.15);
    assert!(m.conduits.len() > 5000 - 10);
    let t = Instant::now();
    let p = run(&m, &Options::default());
    let whole = t.elapsed();
    let t = Instant::now();
    SwmmEngine::run(&p.model).unwrap();
    let one = t.elapsed();
    println!("{} conduits, {} runs, {whole:?}, one run {one:?}: {}", p.reaches.len(), p.runs, p.summary());
    // Measured in simulations, which holds on any computer: few of them, and little time besides.
    assert!(p.runs <= 5 && whole < 3 * p.runs * one, "{} runs, {whole:?}, one run {one:?}", p.runs);
    assert_geometry(&p, |_| f64::MAX);
    assert!(p.violations.is_empty(), "{:#?}", p.violations.iter().take(5).collect::<Vec<_>>());

    let job = Job::default();
    let other = job.clone();
    let worker = std::thread::spawn(move || (plan(&m, &Options::default(), &other).err(), Instant::now()));
    while job.progress() < 0.4 && !worker.is_finished() {
        std::thread::sleep(Duration::from_millis(5));
    }
    let t = Instant::now();
    job.cancel();
    let (end, at) = worker.join().unwrap();
    assert!(matches!(end, Some(DesignError::Cancelled)));
    assert!(at.duration_since(t) < one / 2, "{:?}, one run {one:?}", at.duration_since(t));
}

#[test]
fn a_station_may_discharge_into_another_node_than_proposed() {
    let o = Options::default();
    let p = run(&flat(0.3), &o);
    let u = &p.unresolved[0];
    let Some(Choice::LiftStation(spec)) = u.choices.iter().find(|c| matches!(c, Choice::LiftStation(_))) else {
        panic!("{:?}", u.choices)
    };
    assert_eq!((u.site.node.as_str(), u.site.discharge_node.as_str()), ("M37", "M38"));
    let build = |s: LiftStationSpec| resolve(&p, &Choice::LiftStation(Box::new(s)), &Job::default()).unwrap();
    let told = |q: &Plan| q.notes.iter().any(|n| n.starts_with("No discharge level was entered for the lift station at M37"));

    let far = LiftStationSpec {
        discharge_node: Some("M39".into()),
        discharge_level: None,
        length_m: Some(100.0),
        vertices: vec![Point2::new(1900.0, 0.0)],
        ..complete(spec)
    };
    let q = build(far.clone());
    assert!(q.compliant && q.unresolved.is_empty(), "{:#?} {:#?}", q.unresolved, q.violations);
    assert_geometry(&q, |_| 8.0);
    assert!(told(&q), "{:#?}", q.notes);
    // The street before M39 starts below least cover and drains back to the station. The sewer
    // behind lies lower by its greatest depth of flow, 70 %, so that no pumped water returns.
    let (start, d) = (levels(&q.model, "C39").0, mm(&q.model, "C39") / 1000.0);
    assert_eq!((levels(&q.model, "C38").0, mm(&q.model, "C38")), (98.3, 200.0));
    assert!((start - (98.3 - 0.7 * d)).abs() < 1.1e-3, "{start} with {d}");
    assert_no_return(&q, &[("C38", 0.0), ("C37", 0.3)]);
    for (id, from, to) in [("C37", "M38", "M37"), ("C38", "M39", "M38")] {
        let c = q.model.conduit(id).unwrap();
        assert_eq!((c.from.as_str(), c.to.as_str()), (from, to), "{id}");
    }
    assert_stable(&q, &o);

    // Without a level the proposed node gets the proposed one; an entered level is taken as it is.
    let same = build(LiftStationSpec { discharge_level: None, ..complete(spec) });
    assert_eq!(same.model.conduits, build(complete(spec)).model.conduits);
    assert!(told(&same) && same.model.lift_stations[0].spec.discharge_level == u.site.discharge_level);
    let q = build(LiftStationSpec { discharge_level: Some(98.0), ..far });
    assert!(!told(&q) && q.model.lift_stations[0].spec.discharge_level == Some(98.0));
}

#[test]
fn only_manholes_flood_and_never_with_nothing() {
    // Far more water than the largest listed size can take.
    let m = street(SwmmFlowUnit::Lps, &[100.0, 99.8, 99.6, 99.4], 50.0, 400.0, 90.0);
    let p = run(&m, &Options { diameters_mm: Some(vec![200.0]), ..Options::default() });
    let flooded: Vec<&Violation> = p.violations.iter().filter(|v| v.limit == Limit::Flooding).collect();
    assert!(!flooded.is_empty() && !p.compliant && p.after.hydraulics.as_ref().unwrap().flooding_m3 > 1.0, "{:#?}", p.violations);
    assert!(flooded.iter().all(|v| v.element.as_ref().unwrap().id != "OUT" && v.value > 0.0), "{flooded:#?}");
    // Without flooding the report goes on with the table of the outfalls, which is another one.
    let dry = run(&street(SwmmFlowUnit::Lps, &[100.0, 99.8, 99.6, 99.4], 50.0, 1.0, 90.0), &Options::default());
    assert!(dry.compliant && dry.after.hydraulics.as_ref().unwrap().flooding_m3 == 0.0, "{:#?}", dry.violations);
    let show = Show(SwmmFlowUnit::Lps);
    assert_eq!((show.at_least_one(0.001), show.at_least_one(68.4)), ("less than 1 m³".into(), "68 m³".into()));
    assert_eq!(Show(SwmmFlowUnit::Cfs).at_least_one(0.001), "less than 1 ft³");
}

#[test]
fn the_summary_counts_in_singular_and_plural() {
    let mut p = run(&flat(0.3), &Options::default());
    let v = Violation { limit: Limit::Flooding, element: None, value: 1.0, allowed: 0.0, text: String::new() };
    p.violations = vec![v.clone()];
    let s = p.summary();
    assert!(s.contains(" 1 reach needs a decision.") && s.contains(" 1 limit is not met."), "{s}");
    p.violations.push(v);
    p.unresolved.push(p.unresolved[0].clone());
    p.changes.truncate(1);
    let s = p.summary();
    assert!(s.contains(" 2 reaches need a decision.") && s.contains(" 2 limits are not met."), "{s}");
    assert!(s.starts_with("1 change in 47 sewers."), "{s}");
}

#[test]
fn options_routing_method_and_prices() {
    let mut m = street(SwmmFlowUnit::Lps, &[100.0, 99.8, 99.6, 99.4, 99.2, 99.0], 50.0, 1.0, 92.0);
    m.options.routing = RoutingModel::KinematicWave;
    let plain = run(&m, &Options::default());
    assert_sound(&plain);
    assert_eq!(plain.model.options.routing, RoutingModel::DynamicWave);
    assert!(plain.changes.iter().any(|c| c.element.is_none() && c.property == Property::Option));
    assert!(plain.before.cost.is_none() && plain.after.cost.is_none() && plain.after.unpriced > 0, "no price is made up");

    m.settings.rates = crate::export::boq::UnitRates::example();
    let p = run(&m, &Options { min_depth_m: Some(2.5), ..Options::default() });
    assert_sound(&p);
    assert!(p.reaches.iter().all(|r| r.depth_from_m >= 2.5 - 1e-6 && r.depth_to_m >= 2.5 - 1e-6));
    let priced = run(&m, &Options::default());
    assert!(p.after.cost.unwrap() > priced.after.cost.unwrap() && p.after.excavation_m3 > plain.after.excavation_m3);

    // Uniform flow of 1 L/s in Ø200 with n = 0.012 reaches 0.50 m/s at 1.021 %, filled to 11.5 %.
    let p = run(&m, &Options { cleansing: Cleansing::PeakFlow, ..Options::default() });
    assert_sound(&p);
    let slope = |p: &Plan| p.reaches[0].slope;
    assert!((0.01021..0.01024).contains(&slope(&p)) && slope(&plain) < 0.005, "{} and {}", slope(&p), slope(&plain));
    // The deeper water of the next sewer slows the simulated flow, which has to be said.
    assert!(p.reaches[0].velocity < 0.49, "{:?}", p.reaches[0]);
    let said = |p: &Plan| p.notes.iter().any(|n| n.contains("uniform flow at the peak") && n.contains("the simulation shows less"));
    assert!(said(&p) && !said(&plain), "{:#?}", p.notes);
    assert_stable(&p, &Options { cleansing: Cleansing::PeakFlow, ..Options::default() });
}
