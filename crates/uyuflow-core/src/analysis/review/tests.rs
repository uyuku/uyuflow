use std::time::Instant;

use super::*;
use crate::analysis::graph::fixtures::{junction, pipe, sample, water};
use crate::analysis::standards::Override;
use crate::epanet::engine::EpanetEngine;
use crate::epanet::model::{
    Curve, CurveType, DemandModel, PipeStatus, Pump, PumpStatus, QualityAnalysis, Reservoir, Tank, Valve, ValveStatus, ValveType,
};
use crate::swmm::engine::SwmmEngine;
use crate::swmm::model::{
    Conduit, Divider, LinkOffsets, Manhole, Orifice, RoutingModel, StorageUnit, SwmmCurve, SwmmCurveType, SwmmPump, TimeSeries,
    TimeSeriesEntry, XSection,
};
use crate::swmm::results::SwmmNodeParameter;

fn has(r: &Report, rule: Rule) -> bool {
    r.findings.iter().any(|f| f.rule == rule)
}

fn ids(r: &Report, rule: Rule) -> Vec<&str> {
    r.findings.iter().filter(|f| f.rule == rule).flat_map(|f| f.elements.iter().map(Element::id)).collect()
}

fn net(m: &EpanetModel) -> Report {
    review_epanet(m, None, &ReviewOptions::default())
}

fn sewer(m: &SwmmModel) -> Report {
    review_swmm(m, None, &ReviewOptions::default())
}

fn curve(id: &str, kind: CurveType, points: &[(f64, f64)]) -> Curve {
    Curve { id: id.into(), kind, comment: String::new(), points: points.iter().map(|p| Point2::new(p.0, p.1)).collect() }
}

/// Source R, pump PU, junctions A to D, PRV V between B and C, tank T.
fn supply() -> EpanetModel {
    let mut m = water();
    m.reservoirs.push(Reservoir { id: "R".into(), head: 10.0, ..Reservoir::default() });
    for (id, x, q) in [("A", 100.0, 0.0), ("B", 200.0, 2.0), ("Çeşme", 300.0, 1.0), ("D", 400.0, 1.0)] {
        m.junctions.push(junction(id, x, 0.0, 12.0, q));
    }
    m.tanks.push(Tank {
        id: "T".into(), x: 200.0, y: 100.0, elevation: 40.0, min_level: 1.0, init_level: 2.0, max_level: 4.0, diameter: 12.0,
        ..Tank::default()
    });
    m.curves.push(curve("K", CurveType::Pump, &[(0.0, 60.0), (10.0, 45.0), (20.0, 10.0)]));
    m.curves.push(curve("HACİM", CurveType::Volume, &[(0.0, 0.0), (2.0, 200.0), (5.0, 700.0)]));
    m.pumps.push(Pump { id: "PU".into(), start: "R".into(), end: "A".into(), head_curve: "K".into(), ..Pump::default() });
    m.pipes = vec![pipe("P1", "A", "B", 100.0, 200.0), pipe("P2", "B", "T", 100.0, 200.0), pipe("P3", "Çeşme", "D", 100.0, 100.0)];
    m.valves.push(Valve {
        id: "V".into(), start: "B".into(), end: "Çeşme".into(), kind: ValveType::Prv, diameter: 100.0, setting: 25.0, ..Valve::default()
    });
    m
}

#[test]
fn a_sound_network_has_no_errors() {
    let m = supply();
    let results = EpanetEngine::run(&m).unwrap();
    let r = review_epanet(&m, Some(&results), &ReviewOptions::default());
    assert_eq!((r.count(Severity::Error), r.count(Severity::Warning)), (0, 0), "{}", r.to_markdown());
    let r = sewer(&SwmmModel::sample_gravity_sewer());
    assert_eq!(r.count(Severity::Error), 0, "{}", r.to_markdown());
}

/// The solver itself confirms every error the review announces, and accepts the corrected network.
#[test]
fn epanet_errors_are_announced_and_corrected() {
    type Change = fn(&mut EpanetModel);
    let cases: [(&str, Rule, Change); 20] = [
        ("224", Rule::NoSource, |m| {
            m.reservoirs.clear();
            m.tanks.clear();
            m.junctions.push(junction("R", 0.0, 0.0, 10.0, 0.0));
            m.junctions.push(junction("T", 200.0, 100.0, 10.0, 0.0));
        }),
        ("233", Rule::UnlinkedJunction, |m| m.junctions.push(junction("X", 50.0, 50.0, 0.0, 0.0))),
        ("222", Rule::SelfLoop, |m| m.pipes.push(pipe("P9", "D", "D", 10.0, 100.0))),
        ("203", Rule::DanglingLink, |m| m.pipes.push(pipe("P9", "D", "?", 10.0, 100.0))),
        ("202", Rule::InvalidValue, |m| m.pipes[0].length = -5.0),
        ("202", Rule::InvalidValue, |m| m.pipes[0].roughness = 0.0),
        ("205", Rule::MissingReference, |m| m.junctions[1].demands[0].pattern = "gece".into()),
        ("206", Rule::MissingReference, |m| m.pumps[0].head_curve = "k".into()),
        ("215", Rule::DuplicateId, |m| m.pipes[2].id = "P1".into()),
        ("219", Rule::ValveAtSource, |m| m.valves[0].start = "T".into()),
        ("220", Rule::ValvePair, |m| {
            let v = Valve { id: "V2".into(), start: "Çeşme".into(), end: "D".into(), ..m.valves[0].clone() };
            m.valves.push(v);
        }),
        ("220", Rule::ValvePair, |m| {
            let v = Valve { id: "V2".into(), start: "Çeşme".into(), end: "D".into(), kind: ValveType::Psv, ..m.valves[0].clone() };
            m.valves.push(v);
        }),
        ("225", Rule::TankLevels, |m| m.tanks[0].init_level = 4.5),
        ("225", Rule::TankLevels, |m| {
            m.tanks[0].volume_curve = "HACİM".into();
            m.tanks[0].max_level = 6.0;
        }),
        ("226", Rule::PumpUndefined, |m| m.pumps[0].head_curve.clear()),
        ("227", Rule::PumpCurve, |m| m.curves[0].points[1].y = 65.0),
        ("230", Rule::CurveOrder, |m| {
            m.tanks[0].volume_curve = "HACİM".into();
            m.curves[1].points.swap(1, 2);
        }),
        ("204", Rule::ControlTarget, |m| m.controls.push("LINK P7 CLOSED AT TIME 2".into())),
        ("207", Rule::ControlledCheckValve, |m| {
            m.pipes[2].status = PipeStatus::CheckValve;
            m.controls.push("LINK P3 CLOSED AT TIME 2".into());
        }),
        ("203", Rule::ControlTarget, |m| m.controls.push("LINK P1 CLOSED IF NODE Tank ABOVE 2".into())),
    ];
    for (code, rule, change) in cases {
        let mut m = supply();
        change(&mut m);
        let e = EpanetEngine::run(&m).expect_err(code);
        assert!(e.report.to_lowercase().contains(&format!("error {code}:")), "{code}: {e:?}");
        let r = net(&m);
        let f = r.findings.iter().find(|f| f.rule == rule).unwrap_or_else(|| panic!("{code}: {}", r.to_markdown()));
        assert_eq!(f.severity(), Severity::Error);
        assert!(!f.suggestion.is_empty());
        if let Some(fix) = &f.fix {
            fix.apply_epanet(&mut m).unwrap();
            assert_eq!(net(&m).count(Severity::Error), 0, "{code}: {}", net(&m).to_markdown());
            EpanetEngine::run(&m).unwrap_or_else(|e| panic!("{code} after \"{}\": {e:?}", fix.describe()));
        }
    }
}

#[test]
fn corrections_report_what_changed_and_refuse_a_changed_network() {
    let mut m = supply();
    m.tanks[0].init_level = 4.5;
    let fix = net(&m).findings.remove(0).fix.unwrap();
    assert_eq!(fix.apply_epanet(&mut m).unwrap(), "Changed the initial level of T from 4.5 to 4.");
    assert_eq!(m.tanks[0].init_level, 4.0);
    m.tanks.clear();
    assert!(fix.apply_epanet(&mut m).is_err());
    assert!(fix.apply_swmm(&mut SwmmModel::sample_gravity_sewer()).is_err());

    // The junction next to a tank takes its ground level, so that the setting means the same head.
    let mut m = supply();
    m.valves[0].start = "T".into();
    let fix = Fix::SeparateValve { valve: "V".into() };
    fix.apply_epanet(&mut m).unwrap();
    let new = m.junction(&m.valves[0].start).unwrap();
    assert_eq!(new.elevation, 40.0);
    assert!(m.pipes.last().is_some_and(|p| p.start == "T" && p.end == new.id && p.diameter == 100.0));
}

#[test]
fn supply_is_followed_through_directions_and_closed_links() {
    let mut m = supply();
    m.pumps[0].start = "A".into();
    m.pumps[0].end = "R".into();
    m.pipes[1].status = PipeStatus::Closed;
    let r = net(&m);
    // T is shut off and the pump runs into R: nobody has water.
    assert_eq!(ids(&r, Rule::WrongDirection), ["PU"]);
    assert_eq!(ids(&r, Rule::CutOff), ["B", "Çeşme", "D"]);
    r.findings.iter().find(|f| f.rule == Rule::WrongDirection).unwrap().fix.as_ref().unwrap().apply_epanet(&mut m).unwrap();
    assert!(!has(&net(&m), Rule::CutOff));
    // A closed link that a control can open is no finding; a node of the same name is no link.
    let mut m = supply();
    m.valves[0].status = ValveStatus::Closed;
    assert_eq!(ids(&net(&m), Rule::CutOff), ["Çeşme", "D"]);
    m.controls.push("LINK V OPEN AT TIME 1".into());
    assert!(!has(&net(&m), Rule::CutOff));
    m.controls = vec!["LINK P1 OPEN IF NODE T BELOW 2".into()];
    assert!(has(&net(&m), Rule::CutOff));

    let mut m = supply();
    m.junctions.extend([junction("X", 0.0, 500.0, 0.0, 3.0), junction("Y", 90.0, 500.0, 0.0, 0.5)]);
    m.pipes.push(pipe("P8", "X", "Y", 90.0, 100.0));
    let r = net(&m);
    assert_eq!(ids(&r, Rule::NoSupply), ["X", "Y"]);
    assert!(r.findings[0].message.contains("3.5 L/s"), "{}", r.findings[0].message);
    assert_eq!(ids(&r, Rule::DeadEnds), ["D", "X", "Y"]);
}

#[test]
fn pressures_are_judged_only_where_there_is_supply() {
    let limits = |m: &mut EpanetModel| {
        for (c, value) in [(Criterion::MinPressure, 20.0), (Criterion::MaxStaticPressure, 60.0)] {
            m.settings.design.overrides.insert(c, Override { value, reference: "Contract".into() });
        }
    };
    let mut m = water();
    limits(&mut m);
    m.reservoirs.push(Reservoir { id: "R".into(), head: 100.0, ..Reservoir::default() });
    m.junctions = vec![
        junction("NEG", 100.0, 0.0, 120.0, 0.1), junction("LOW", 200.0, 0.0, 90.0, 0.1), junction("OK", 300.0, 0.0, 60.0, 0.1),
        junction("HIGH", 400.0, 0.0, 30.0, 0.1), junction("DRY", 500.0, 0.0, 120.0, 0.1), junction("PIPE", 600.0, 0.0, 90.0, 0.0),
    ];
    m.pipes = vec![
        pipe("1", "R", "NEG", 100.0, 200.0), pipe("2", "NEG", "LOW", 100.0, 200.0), pipe("3", "LOW", "OK", 100.0, 200.0),
        pipe("4", "OK", "HIGH", 100.0, 200.0), pipe("5", "HIGH", "DRY", 100.0, 50.0), pipe("6", "HIGH", "PIPE", 100.0, 200.0),
    ];
    m.pipes[4].status = PipeStatus::Closed;
    let results = EpanetEngine::run(&m).unwrap();
    let r = review_epanet(&m, Some(&results), &ReviewOptions::default());
    assert_eq!(ids(&r, Rule::NegativePressure), ["NEG"]);
    // PIPE has the same low pressure but no consumers.
    assert_eq!(ids(&r, Rule::LowPressure), ["LOW"]);
    assert_eq!(ids(&r, Rule::HighPressure), ["HIGH"]);
    assert_eq!(ids(&r, Rule::Unsupplied), ["DRY"]);
    assert_eq!(ids(&r, Rule::SmallMain), ["5"]);
    let low = r.findings.iter().find(|f| f.rule == Rule::LowPressure).unwrap();
    assert!(low.message.starts_with("The lowest pressure is 10 m"), "{}", low.message);
    let limit = low.limit.as_ref().unwrap();
    assert_eq!((limit.value, limit.source.clone()), (20.0, m.settings.design.resolve(Criterion::MinPressure).source));
    assert!(r.to_markdown().contains("Contract"));
}

#[test]
fn what_cannot_be_checked_is_said() {
    let r = net(&supply());
    let topics: Vec<&str> = r.not_checked.iter().map(|n| n.topic.as_str()).collect();
    assert!(topics.iter().any(|t| t.starts_with("Pressures, velocities")), "{topics:?}");
    assert!(topics.contains(&"Entered length against the drawing"));
    assert!(r.summary().ends_with(&format!("Topics not checked: {}.", topics.len())));

    // Results of another version of the network must not be read by position.
    let m = supply();
    let results = EpanetEngine::run(&m).unwrap();
    let mut other = m.clone();
    other.junctions.insert(0, junction("NEW", 100.0, 50.0, 0.0, 0.0));
    other.pipes.push(pipe("P9", "NEW", "A", 50.0, 100.0));
    let r = review_epanet(&other, Some(&results), &ReviewOptions::default());
    assert!(r.not_checked.iter().any(|n| n.reason.contains("NEW")), "{:?}", r.not_checked);
    assert!(!r.findings.iter().any(|f| f.rule.category() == Category::Results));

    let mut m = sample("Net1");
    m.quality.analysis = QualityAnalysis::Age;
    m.settings.design.overrides.insert(Criterion::MaxWaterAge, Override { value: 30.0, reference: String::new() });
    let r = review_epanet(&m, Some(&EpanetEngine::run(&m).unwrap()), &ReviewOptions::default());
    assert!(r.not_checked.iter().any(|n| n.topic == "Water age" && n.reason.contains("24 h")), "{:?}", r.not_checked);
    m.settings.design.overrides.get_mut(&Criterion::MaxWaterAge).unwrap().value = 10.0;
    let r = review_epanet(&m, Some(&EpanetEngine::run(&m).unwrap()), &ReviewOptions::default());
    assert!(has(&r, Rule::WaterAge) && !r.not_checked.iter().any(|n| n.topic == "Water age"));
}

#[test]
fn the_drawing_is_checked_in_metres() {
    let mut m = water();
    m.settings.crs = Crs::from_epsg(32_636);
    let (x, y) = (500_000.0, 4_400_000.0);
    let at = |id: &str, dx: f64, dy: f64| junction(id, x + dx, y + dy, 5.0, 0.0);
    m.reservoirs.push(Reservoir { id: "R".into(), x, y, head: 50.0, ..Reservoir::default() });
    m.junctions = vec![
        at("A", 100.0, 0.0), at("B", 200.0, 0.0), at("C", 200.3, 0.0), at("D", 200.3, 100.0),
        at("ON", 50.0, 0.2), at("N", 50.0, 80.0), at("S", 150.0, -50.0), at("M", 150.0, 50.0),
    ];
    m.pipes = vec![
        pipe("1", "R", "A", 100.0, 100.0), pipe("2", "A", "B", 100.0, 100.0), pipe("3", "C", "D", 300.0, 100.0),
        pipe("4", "ON", "N", 79.8, 100.0), pipe("5", "S", "M", 100.0, 100.0), pipe("6", "B", "A", 100.0, 100.0),
        pipe("7", "M", "D", 71.0, 100.0),
    ];
    let r = net(&m);
    assert_eq!(ids(&r, Rule::NearNodes), ["B", "C"]);
    assert_eq!(ids(&r, Rule::NodeOnLink), ["ON", "1"]);
    assert_eq!(ids(&r, Rule::Crossing), ["2", "5", "5", "6"]);
    assert_eq!(ids(&r, Rule::RepeatedLink), ["2", "6"]);
    assert_eq!(ids(&r, Rule::LengthMismatch), ["3"]);
    let fix = r.findings.iter().find(|f| f.rule == Rule::LengthMismatch).unwrap().fix.clone().unwrap();
    fix.apply_epanet(&mut m).unwrap();
    assert_eq!(m.pipes[2].length, 100.0);
    assert!(!has(&net(&m), Rule::LengthMismatch));

    // A bend makes the second pipe a different route.
    m.pipes[5].vertices = vec![Point2::new(x + 150.0, y + 20.0)];
    assert!(!has(&net(&m), Rule::RepeatedLink));
}

#[test]
fn damaged_values_do_not_stop_the_review() {
    let mut m = supply();
    m.junctions[0].x = f64::NAN;
    m.junctions[1].x = 1e300;
    m.junctions[2].elevation = f64::INFINITY;
    m.pipes[0].length = f64::NAN;
    m.pipes[1].vertices = vec![Point2::new(f64::INFINITY, 0.0), Point2::new(-1e300, 1e18)];
    m.curves[0].points[1].x = f64::NAN;
    m.tanks[0].max_level = f64::NAN;
    m.controls = vec![String::new(), "LINK".into(), ";".into()];
    let r = net(&m);
    assert_eq!(ids(&r, Rule::NoPosition), ["A", "B"]);
    for id in ["Çeşme", "P1", "T", "K"] {
        assert!(ids(&r, Rule::InvalidValue).contains(&id), "{id}: {}", r.to_markdown());
    }
    let mut s = SwmmModel::sample_gravity_sewer();
    s.junctions[0].x = f64::NAN;
    s.junctions[1].invert = f64::NAN;
    s.conduits[0].length = f64::INFINITY;
    s.options.start_date = "31/31/".into();
    let r = sewer(&s);
    assert_eq!(ids(&r, Rule::InvalidValue), ["C-1", "MH-2"]);
    assert!(r.not_checked.iter().any(|n| n.topic == "Simulation period"));

    assert!(has(&net(&EpanetModel::default()), Rule::Empty));
    assert!(has(&sewer(&SwmmModel::default()), Rule::Empty));
}

#[test]
fn reports_escape_their_separators_and_codes_are_unique() {
    let mut m = supply();
    m.junctions.push(junction("Ş|1,\"x\"", 50.0, 50.0, 0.0, 0.0));
    let r = net(&m);
    let csv = r.to_csv();
    assert!(csv.contains("\"Junction Ş|1,\"\"x\"\"\""), "{csv}");
    assert!(r.to_markdown().contains("Junction Ş\\|1,\"x\""));
    assert_eq!(csv.lines().count(), 1 + r.findings.len() + r.not_checked.len());
    let codes: std::collections::BTreeSet<&str> = Rule::ALL.iter().map(|r| r.code()).collect();
    assert_eq!(codes.len(), Rule::ALL.len());
    assert_eq!(r.by_rule().iter().map(|(_, n)| n).sum::<usize>(), r.findings.len());
}

#[test]
fn stale_and_missing_elevations() {
    use crate::geo::elevation::{DerivedDataStatus, ElevationOrigin, ElevationProvenance};
    let mut m = supply();
    m.junctions.iter_mut().for_each(|j| j.elevation = 850.0);
    m.junctions[1].elevation = 0.0;
    m.tanks[0].elevation = 880.0;
    m.elevation_metadata.derived_data_status = DerivedDataStatus::Stale;
    m.elevation_provenance.insert("A".into(), ElevationProvenance::new(840.0, ElevationOrigin::Fetched, true));
    let r = net(&m);
    assert_eq!(ids(&r, Rule::ZeroElevation), ["B"]);
    assert_eq!(ids(&r, Rule::ChangedElevation), ["A"]);
    assert!(has(&r, Rule::StaleDerived));
    // A surveyed zero is a real value.
    m.elevation_provenance.insert("B".into(), ElevationProvenance::new(0.0, ElevationOrigin::Manual, true));
    assert!(!has(&net(&m), Rule::ZeroElevation));
}

#[test]
fn large_networks_are_checked_quickly() {
    const SIDE: usize = 70;
    let mut m = water();
    m.settings.crs = Crs::from_epsg(32_636);
    let at = |i: usize, j: usize| Point2::new(500_000.0 + 100.0 * i as f64, 4_400_000.0 + 100.0 * j as f64);
    let id = |i: usize, j: usize| format!("N{i}_{j}");
    m.reservoirs.push(Reservoir { id: "R".into(), x: 499_950.0, y: 4_400_000.0, head: 80.0, ..Reservoir::default() });
    m.pipes.push(pipe("S", "R", &id(0, 0), 50.0, 300.0));
    for i in 0..SIDE {
        for j in 0..SIDE {
            let p = at(i, j);
            m.junctions.push(junction(&id(i, j), p.x, p.y, 10.0, 0.01));
            for (a, b) in [(i + 1, j), (i, j + 1)] {
                if a < SIDE && b < SIDE {
                    m.pipes.push(pipe(&format!("P{i}_{j}_{a}"), &id(i, j), &id(a, b), 100.0, 200.0));
                }
            }
        }
    }
    // One link right across the grid passes 69 inner nodes' cells and 2 x 68 streets between them.
    m.pipes.push(pipe("X", &id(0, 0), &id(1, SIDE - 1), 6_900.7, 200.0));
    let start = Instant::now();
    let r = net(&m);
    let took = start.elapsed();
    assert_eq!(r.findings.iter().filter(|f| f.rule == Rule::Crossing).count(), SIDE - 2);
    assert!(!has(&r, Rule::NearNodes) && !has(&r, Rule::RepeatedLink) && !has(&r, Rule::LengthMismatch), "{}", r.summary());
    println!("{} nodes, {} links: {took:?}", m.junctions.len(), m.link_count());
    assert!(took.as_secs_f64() < 2.0, "{took:?}");
}

/// The solver itself confirms every error the review announces, and accepts the corrected network.
#[test]
fn swmm_errors_are_announced_and_corrected() {
    type Change = fn(&mut SwmmModel);
    let kinematic: Change = |m| m.options.routing = RoutingModel::KinematicWave;
    let dynamic: Change = |m| m.options.routing = RoutingModel::DynamicWave;
    let cases: [(&str, Rule, Change, Change); 17] = [
        ("145", Rule::NoOutfall, dynamic, |m| {
            let o = m.outfalls.remove(0);
            m.junctions.push(Manhole { id: o.id, x: o.x, y: o.y, invert: o.invert, max_depth: 2.0, ..Default::default() });
        }),
        ("111", Rule::InvalidValue, dynamic, |m| m.conduits[0].length = 0.0),
        ("113", Rule::InvalidValue, dynamic, |m| m.conduits[0].roughness = 0.0),
        ("211", Rule::InvalidValue, dynamic, |m| m.conduits[0].section.geom[0] = 0.0),
        ("115", Rule::AdverseSlopeError, kinematic, |m| m.junctions[1].invert = 106.0),
        ("133", Rule::MoreOutlets, kinematic, |m| {
            let c = Conduit { id: "C-9".into(), to: "MH-3".into(), ..m.conduits[0].clone() };
            m.conduits.push(c);
        }),
        ("131", Rule::Loop, kinematic, |m| {
            m.conduits[1].to = "MH-1".into();
            m.conduits[1].in_offset = Some(2.0);
        }),
        ("138", Rule::InitialDepth, dynamic, |m| m.junctions[0].init_depth = 3.5),
        ("139", Rule::Regulator, kinematic, |m| {
            let c = m.conduits.remove(2);
            m.orifices.push(Orifice {
                id: c.id, from: c.from, to: c.to, vertices: Vec::new(), kind: "SIDE".into(), offset: None, discharge_coeff: 0.65,
                flap_gate: false, open_close_time: 0.0, section: XSection::circular(0.3),
            });
        }),
        ("141", Rule::OutfallLinks, dynamic, |m| m.conduits[1].to = "OF-1".into()),
        ("141", Rule::OutfallLinks, kinematic, |m| {
            let c = &mut m.conduits[2];
            std::mem::swap(&mut c.from, &mut c.to);
        }),
        ("134", Rule::DummyLink, dynamic, |m| {
            m.pumps.push(SwmmPump { id: "PU".into(), from: "MH-2".into(), to: "MH-3".into(), curve: "*".into(), ..SwmmPump::default() });
        }),
        ("122", Rule::PumpDepths, dynamic, |m| {
            let c = m.conduits.remove(1);
            m.pumps.push(SwmmPump {
                id: c.id, from: c.from, to: c.to, curve: "*".into(), startup_depth: 0.5, shutoff_depth: 1.0, ..SwmmPump::default()
            });
        }),
        ("171", Rule::CurveOrder, dynamic, |m| {
            let points = vec![Point2::new(0.0, 0.0), Point2::new(3.0, 5.0), Point2::new(2.0, 4.0)];
            m.curves.push(SwmmCurve { id: "EĞRİ".into(), kind: SwmmCurveType::Pump4, points });
        }),
        ("173", Rule::SeriesOrder, dynamic, |m| {
            let entry = |time: &str| TimeSeriesEntry { date: None, time: time.into(), value: 1.0 };
            m.time_series.push(TimeSeries {
                id: "TS".into(), entries: vec![entry("0:00"), entry("2:00"), entry("1:30")], ..Default::default()
            });
        }),
        ("191", Rule::Period, dynamic, |m| m.options.end_date = "01/01/1999".into()),
        ("209", Rule::DanglingLink, dynamic, |m| m.conduits[0].from = "MH-9".into()),
    ];
    for (code, rule, routing, change) in cases {
        let mut m = SwmmModel::sample_gravity_sewer();
        routing(&mut m);
        assert_eq!(sewer(&m).count(Severity::Error), 0);
        change(&mut m);
        let e = SwmmEngine::run(&m).expect_err(code);
        assert!(e.report.to_lowercase().contains(&format!("error {code}:")), "{code}: {e:?}");
        let r = sewer(&m);
        let f = r.findings.iter().find(|f| f.rule == rule).unwrap_or_else(|| panic!("{code}: {}", r.to_markdown()));
        assert_eq!(f.severity(), Severity::Error);
        assert!(!f.suggestion.is_empty());
        if let Some(fix) = &f.fix {
            fix.apply_swmm(&mut m).unwrap();
            assert_eq!(sewer(&m).count(Severity::Error), 0, "{code}: {}", sewer(&m).to_markdown());
            SwmmEngine::run(&m).unwrap_or_else(|e| panic!("{code} after \"{}\": {e:?}", fix.describe()));
        }
    }
}

#[test]
fn every_sewer_needs_a_way_out() {
    let mut m = SwmmModel::sample_gravity_sewer();
    m.junctions.push(Manhole { id: "MH-4".into(), x: 0.0, y: 400.0, invert: 100.0, max_depth: 2.0, ..Manhole::default() });
    m.storages.push(StorageUnit { id: "HAVUZ".into(), x: 90.0, y: 400.0, invert: 98.0, max_depth: 3.0, ..StorageUnit::default() });
    let to_basin = Conduit { id: "C-4".into(), from: "MH-4".into(), to: "HAVUZ".into(), length: 90.0, ..m.conduits[0].clone() };
    m.conduits.push(to_basin);
    assert_eq!(ids(&sewer(&m), Rule::NoRoute), ["MH-4", "HAVUZ"]);
    m.storages[0].seepage = Some([110.0, 10.0, 0.3]);
    assert!(!has(&sewer(&m), Rule::NoRoute));
}

#[test]
fn lift_stations_are_reviewed_and_other_pumps_are_named() {
    use crate::swmm::LiftStationRecord;
    let mut m = SwmmModel::sample_gravity_sewer();
    let c = m.conduits.remove(1);
    m.pumps.push(SwmmPump { id: "PU".into(), from: c.from, to: c.to, curve: "*".into(), ..SwmmPump::default() });
    let mut station = LiftStationRecord { storage_node: "MH-2".into(), pump_link: "PU-9".into(), ..LiftStationRecord::default() };
    station.spec.station_id = "TERFİ-1".into();
    m.lift_stations.push(station);
    let r = sewer(&m);
    let lost = r.findings.iter().find(|f| f.rule == Rule::StationError && f.message.contains("PU-9"));
    assert_eq!(lost.unwrap().elements[0].label(), "Lift station TERFİ-1", "{}", r.to_markdown());
    assert!(r.not_checked.iter().any(|n| n.reason.ends_with("lift station: PU.")), "{:?}", r.not_checked);
    m.lift_stations[0].pump_link = "PU".into();
    assert!(!sewer(&m).not_checked.iter().any(|n| n.topic.starts_with("Pump cycles")));
}

#[test]
fn sewer_levels_and_design_limits() {
    let mut m = SwmmModel::sample_gravity_sewer();
    // 1.5 m fall on 120 m; crown of a 400 mm pipe 0.4 m above the invert, rim 3 m above it.
    let r = sewer(&m);
    assert!(!has(&r, Rule::FlatSlope) && !has(&r, Rule::Cover) && !has(&r, Rule::CrownAboveRim), "{}", r.to_markdown());
    assert_eq!(ids(&r, Rule::Spacing).len(), 3);

    m.junctions[0].max_depth = 0.8;
    m.conduits[0].length = 10_000.0;
    m.conduits[1].section.geom[0] = 0.15;
    let r = sewer(&m);
    assert_eq!(ids(&r, Rule::FlatSlope), ["C-1"]);
    assert_eq!(ids(&r, Rule::Cover), ["C-1"]);
    let cover = &r.findings.iter().find(|f| f.rule == Rule::Cover).unwrap().message;
    assert!(cover.contains("MH-1 is 0.4 m"), "{cover}");
    assert_eq!(ids(&r, Rule::SmallSewer), ["C-2"]);
    assert_eq!(ids(&r, Rule::SmallerDownstream), ["C-2", "C-1"]);

    let mut m = SwmmModel::sample_gravity_sewer();
    m.junctions[0].max_depth = 0.3;
    m.conduits[1].in_offset = Some(-0.2);
    m.conduits[2].in_offset = Some(0.5);
    m.conduits[0].out_offset = Some(0.9);
    let before = SwmmEngine::run(&m).unwrap().warnings;
    assert!(before.iter().any(|w| w.contains("WARNING 02")) && before.iter().any(|w| w.contains("WARNING 03")), "{before:?}");
    let r = sewer(&m);
    assert_eq!((ids(&r, Rule::CrownAboveRim), ids(&r, Rule::NegativeOffset)), (vec!["MH-1"], vec!["C-2"]));
    assert_eq!(ids(&r, Rule::HighOutlet), ["MH-3"]);
    assert_eq!(ids(&r, Rule::Drop), ["MH-2", "C-1"]);
    for f in r.findings.iter().filter_map(|f| f.fix.as_ref()) {
        f.apply_swmm(&mut m).unwrap();
    }
    let after = SwmmEngine::run(&m).unwrap().warnings;
    assert!(!after.iter().any(|w| w.contains("WARNING 02") || w.contains("WARNING 03")), "{after:?}");

    // Offsets given as elevations describe the same pipes.
    let mut m = SwmmModel::sample_gravity_sewer();
    m.options.link_offsets = LinkOffsets::Elevation;
    m.conduits[0].out_offset = Some(104.4);
    assert_eq!(ids(&sewer(&m), Rule::Drop), ["MH-2", "C-1"]);
}

#[test]
fn ground_against_the_flow() {
    let mut m = SwmmModel::sample_gravity_sewer();
    for (j, z) in m.junctions.iter_mut().zip([108.0, 104.0, 107.0]) {
        j.ground.raw = Some(z);
        j.max_depth = z - j.invert;
    }
    let r = sewer(&m);
    assert_eq!(ids(&r, Rule::AgainstGround), ["C-2"]);
    assert_eq!(ids(&r, Rule::LowPoint), ["MH-2"]);
    assert!(!has(&r, Rule::RimLevel));
    m.junctions[2].max_depth = 2.0;
    assert!(sewer(&m).not_checked.iter().any(|n| n.topic == Criterion::GroundFitTolerance.display_name()));
    m.settings.design.overrides.insert(Criterion::GroundFitTolerance, Override { value: 0.1, reference: String::new() });
    assert_eq!(ids(&sewer(&m), Rule::RimLevel), ["MH-3"]);
}

#[test]
fn sewer_results() {
    let mut m = SwmmModel::sample_gravity_sewer();
    let run = |m: &SwmmModel| review_swmm(m, Some(&SwmmEngine::run(m).unwrap()), &ReviewOptions::default());
    let r = run(&m);
    for rule in [Rule::Flooding, Rule::Surcharge, Rule::Fullness] {
        assert!(!has(&r, rule), "{}", r.to_markdown());
    }
    // Water enters at MH-3 only and first fills the pipes above it.
    let mut back = m.clone();
    back.options.report_step = "0:00:30".into();
    for (j, q) in back.junctions.iter_mut().zip([0.0, 0.0, 600.0]) {
        j.inflow.baseline = q;
    }
    assert!(ids(&run(&back), Rule::ReverseFlow).contains(&"C-2"));
    assert!(!has(&r, Rule::ReverseFlow));
    // Fifty times the flow is more than a 400 mm pipe carries.
    m.junctions[0].inflow.baseline = 600.0;
    let results = SwmmEngine::run(&m).unwrap();
    let r = review_swmm(&m, Some(&results), &ReviewOptions::default());
    assert!(ids(&r, Rule::Surcharge).contains(&"MH-1"));
    assert!(ids(&r, Rule::Fullness).contains(&"C-1"));
    // What does not leave through the outfall has flooded; the network itself holds under 60 m³.
    let out = results.node_series(SwmmNodeParameter::TotalInflow);
    let of = results.node_idx("OF-1").unwrap();
    let left: f64 = (1..results.periods())
        .map(|t| (613.0 - 0.5 * (out.get(t, of).unwrap() + out.get(t - 1, of).unwrap())) / 1000.0
            * (results.times[t] - results.times[t - 1]) as f64)
        .sum();
    let flooded: f64 = r.findings.iter().filter(|f| f.rule == Rule::Flooding)
        .map(|f| f.message.split("about ").nth(1).unwrap().split(' ').next().unwrap().parse::<f64>().unwrap())
        .sum();
    assert!(flooded > 100.0 && (flooded - left).abs() < 60.0 + 0.02 * left, "{flooded} m³ against {left} m³");
}

#[test]
fn tanks_and_pumps_in_operation() {
    let run = |m: &EpanetModel| review_epanet(m, Some(&EpanetEngine::run(m).unwrap()), &ReviewOptions::default());
    // 10 m wide and 5 m deep: 392.7 m³, empty after 2.18 h at 50 L/s.
    let mut m = water();
    m.times.duration = 3 * 3600;
    m.tanks.push(Tank { id: "Depo".into(), elevation: 40.0, init_level: 5.0, max_level: 5.0, diameter: 10.0, ..Tank::default() });
    m.junctions.push(junction("J", 100.0, 0.0, 0.0, 50.0));
    m.pipes.push(pipe("P", "Depo", "J", 100.0, 400.0));
    let r = run(&m);
    let empty = r.findings.iter().find(|f| f.rule == Rule::TankEmpties).unwrap();
    assert!(empty.message.ends_with("at 3:00."), "{}", empty.message);
    assert!(!has(&r, Rule::TankStaysFull) && !has(&r, Rule::TankDrift));

    // A higher reservoir keeps the tank full all day; started lower, the tank fills and does not return.
    m.times.duration = 86_400;
    m.junctions[0].demands[0].base = 1.0;
    m.reservoirs.push(Reservoir { id: "R".into(), head: 60.0, ..Reservoir::default() });
    m.pipes.push(pipe("Q", "R", "J", 100.0, 400.0));
    let r = run(&m);
    assert!(has(&r, Rule::TankStaysFull) && !has(&r, Rule::TankDrift) && !has(&r, Rule::TankEmpties), "{}", r.to_markdown());
    m.tanks[0].init_level = 2.0;
    assert_eq!(ids(&run(&m), Rule::TankDrift), ["Depo"]);

    let mut m = supply();
    assert!(!has(&run(&m), Rule::PumpRange));
    // The pump works downhill, past the 20 L/s where its curve ends.
    m.tanks[0].elevation = 5.0;
    let r = run(&m);
    assert_eq!(ids(&r, Rule::PumpRange), ["PU"]);
    assert!(r.findings.iter().any(|f| f.message.contains("curve at 20 L/s")), "{}", r.to_markdown());
    m.times.duration = 7200;
    m.pumps[0].status = PumpStatus::Closed;
    assert_eq!(ids(&run(&m), Rule::PumpIdle), ["PU"]);
}

#[test]
fn settings_and_options() {
    let mut m = supply();
    m.settings.design.overrides.insert(Criterion::PrvSetting, Override { value: 24.0, reference: String::new() });
    assert_eq!(ids(&net(&m), Rule::PrvSetting), ["V"]);
    m.hydraulics.demand_model = DemandModel::Pda;
    (m.hydraulics.minimum_pressure, m.hydraulics.required_pressure) = (10.0, 10.05);
    assert!(has(&net(&m), Rule::PressureDemand));
    m.hydraulics.required_pressure = 20.0;
    assert!(!has(&net(&m), Rule::PressureDemand));

    let mut m = SwmmModel::sample_gravity_sewer();
    m.junctions[0].max_depth = 9.0;
    m.junctions[0].invert = 130.0;
    let r = sewer(&m);
    assert_eq!((ids(&r, Rule::DeepManhole), ids(&r, Rule::SteepSlope)), (vec!["MH-1"], vec!["C-1"]));

    let mut results = SwmmEngine::run(&m).unwrap();
    (results.continuity.flow, results.continuity.runoff) = (-12.0, 6.0);
    let r = review_swmm(&m, Some(&results), &ReviewOptions::default());
    assert!(has(&r, Rule::ContinuityError) && has(&r, Rule::ContinuityWarning));

    m.options.report_step = "0:00:01".into();
    m.options.routing_step = "30".into();
    assert!(SwmmEngine::run(&m).unwrap_err().report.contains("ERROR 195"));
    assert!(has(&sewer(&m), Rule::Period));
}

#[test]
fn a_flow_divider_needs_its_second_link() {
    let mut m = SwmmModel::sample_gravity_sewer();
    m.options.routing = RoutingModel::KinematicWave;
    let j = m.junctions.remove(1);
    m.dividers.push(Divider { id: j.id, x: j.x, y: j.y, invert: j.invert, max_depth: j.max_depth, ..Divider::default() });
    assert_eq!(ids(&sewer(&m), Rule::DividerLinks), ["MH-2"]);
    let second = Conduit { id: "C-9".into(), to: "MH-3".into(), ..m.conduits[1].clone() };
    m.conduits.push(second);
    m.dividers[0].diverted_link = "c-9".into();
    let r = sewer(&m);
    assert!(!has(&r, Rule::DividerLinks) && !has(&r, Rule::MoreOutlets), "{}", r.to_markdown());
}
