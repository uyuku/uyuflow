use super::*;
use crate::analysis::standards::DesignStandard;
use crate::export::boq::{UnitRate, UnitRates, WorkItem};
use crate::geo::crs::Crs;
use crate::swmm::engine::SwmmEngine;
use crate::swmm::inp;
use crate::swmm::model::{
    Conduit, DirectInflow, LinkOffsets, Manhole, Outfall, StorageShape, SwmmElementKind, SwmmElementRef, SwmmFlowUnit, SwmmModel, XSection,
};

/// Sewer that falls into a low manhole and would have to climb out of it. Elevations in m.
fn basin(units: SwmmFlowUnit) -> SwmmModel {
    let k = units.meters_per_length();
    let mut m = SwmmModel::new_project(units);
    m.settings.design = DesignSettings::new(DesignStandard::TenStates);
    m.options.end_time = "04:00:00".into();
    m.options.report_step = "00:01:00".into();
    m.options.routing_step = "00:00:02".into();
    for (id, x, invert, depth, lps) in
        [("MH-UP", 0.0, 97.0, 3.0, 12.0), ("MH-BASIN", 100.0, 87.0, 5.0, 8.0), ("MH-HIGH", 300.0, 99.0, 3.0, 0.0)]
    {
        m.junctions.push(Manhole {
            id: id.into(), x, invert: invert / k, max_depth: depth / k,
            inflow: DirectInflow { baseline: units.flow_unit().from_lps(lps), ..DirectInflow::default() },
            ..Manhole::default()
        });
    }
    m.outfalls.push(Outfall { id: "OF-1".into(), x: 400.0, invert: 94.0 / k, ..Outfall::default() });
    for (id, from, to, length, rise) in
        [("C-1", "MH-UP", "MH-BASIN", 100.0, 3.0), ("C-BASIN", "MH-BASIN", "MH-HIGH", 200.0, 0.0), ("C-OUT", "MH-HIGH", "OF-1", 100.0, 0.0)]
    {
        m.conduits.push(Conduit {
            id: id.into(), from: from.into(), to: to.into(), length: length / k, out_offset: Some(rise / k),
            section: XSection::circular(0.3 / k), ..Conduit::default()
        });
    }
    m
}

fn spec() -> LiftStationSpec {
    LiftStationSpec {
        station_id: "LS-1".into(),
        wet_well_node: "MH-BASIN".into(),
        discharge_node: Some("MH-HIGH".into()),
        design_flow_lps: Some(25.0),
        average_flow_lps: Some(10.0),
        length_m: Some(200.0),
        diameter_m: Some(0.2),
        roughness: Some(130.0),
        minor_k: Some(4.0),
        installed_pumps: Some(2),
        duty_pumps: Some(1),
        pump_curve: Some(PumpCurve {
            min_flow_lps: Some(15.0),
            max_flow_lps: Some(50.0),
            ..PumpCurve::new(&[(0.0, 22.0), (25.0, 18.0), (40.0, 14.0), (55.0, 8.0)])
        }),
        plan_area_m2: Some(12.0),
        start_depth_m: Some(2.0),
        stop_depth_m: Some(0.8),
        min_submergence_m: Some(0.6),
        max_starts_per_hour: Some(8.0),
        ..LiftStationSpec::default()
    }
}

fn close(a: f64, b: f64, tol: f64) {
    assert!((a - b).abs() <= tol, "{a} instead of {b}");
}

fn errors(f: &[Finding]) -> Vec<&str> {
    f.iter().filter(|f| f.severity == Severity::Error).map(|f| f.message.as_str()).collect()
}

const HW: ForceMain =
    ForceMain { length_m: 500.0, diameter_m: 0.2, roughness: 130.0, minor_k: 5.0, equation: ForceMainEquation::HazenWilliams };

#[test]
fn duty_point_equals_the_hand_calculation() {
    // 30 L/s in DN200: v = 0.9549 m/s, friction 2.488 m, local losses 5 v²/2g = 0.2325 m.
    close(HW.velocity(30.0), 0.9549, 1e-4);
    close(HW.friction(30.0), 2.488, 2e-3);
    close(HW.minor(30.0), 0.2325, 1e-4);
    let h = HW.head(10.0, 30.0);
    let curve = PumpCurve::new(&[(60.0, h - 6.0), (0.0, h + 6.0)]);
    let p = duty_point(&curve, 1, &HW, 10.0).unwrap();
    close(p.flow_lps, 30.0, 1e-9);
    close(p.head_m, h, 1e-9);
    // Two pumps deliver more together, but less than twice as much.
    let two = duty_point(&curve, 2, &HW, 10.0).unwrap();
    assert!(two.flow_lps > 30.0 && two.flow_per_pump_lps < 30.0, "{two:?}");
    close(two.head_m, h + 6.0 - two.flow_per_pump_lps / 5.0, 1e-9);

    assert!(matches!(duty_point(&curve, 1, &HW, 40.0), Err(NoDuty::TooLittleHead { .. })));
    assert_eq!(duty_point(&curve, 2, &HW, -30.0), Err(NoDuty::BeyondCurve { last_flow_lps: 120.0 }));
}

#[test]
fn darcy_weisbach_follows_the_moody_chart() {
    // Re = 1e5 and e/D = 0.001: f = 0.0222. Re = 1000: f = 64/Re.
    let main = ForceMain { length_m: 100.0, diameter_m: 0.1, roughness: 0.1, minor_k: 0.0, equation: ForceMainEquation::DarcyWeisbach };
    let nu = 1.1e-5 * 0.3048 * 0.3048;
    for (re, f, tol) in [(1e5, 0.0222, 0.02), (1000.0, 0.064, 1e-9)] {
        let v = re * nu / 0.1;
        let q = v * std::f64::consts::PI * 0.0025 * 1000.0;
        let expected = f * 1000.0 * v * v / (2.0 * 9.80665);
        close(main.friction(q) / expected, 1.0, tol);
    }
    // No jump between laminar and turbulent flow.
    let q = |re: f64| re * nu / 0.1 * std::f64::consts::PI * 0.0025 * 1000.0;
    for re in [2000.0, 4000.0] {
        close(main.friction(q(re * 1.0001)) / main.friction(q(re * 0.9999)), 1.0, 2e-3);
    }
}

#[test]
fn unusable_pump_curves_are_explained() {
    assert!(PumpCurve::new(&[(0.0, 20.0), (10.0, 15.0)]).problems().is_empty());
    for bad in [
        PumpCurve::default(),
        PumpCurve::new(&[(0.0, 20.0)]),
        PumpCurve::new(&[(0.0, 20.0), (10.0, 20.0), (20.0, 10.0)]),
        PumpCurve::new(&[(0.0, 18.0), (10.0, 20.0), (20.0, 10.0)]),
        PumpCurve::new(&[(5.0, 20.0), (5.0, 10.0)]),
        PumpCurve::new(&[(0.0, f64::NAN), (5.0, 10.0)]),
        PumpCurve { kind: SwmmCurveType::Pump2, ..PumpCurve::new(&[(0.0, 20.0), (10.0, 15.0)]) },
    ] {
        assert!(!bad.problems().is_empty(), "{bad:?}");
    }
    let c = PumpCurve::from_duty_point(20.0, 15.0);
    assert!(c.assumed && c.problems().is_empty());
    assert_eq!((c.points[0].head_m, c.points[5].flow_lps, c.points[5].head_m, c.points[10].head_m), (20.0, 20.0, 15.0, 0.0));
}

/// Steps through the filling and emptying of a well and returns the time between two starts.
fn step_cycle(stages: &[Stage], inflow: f64) -> f64 {
    let (dt, mut volume, mut t, mut running, mut starts) = (0.05, 0.0, 0.0, 0, Vec::new());
    while starts.len() < 2 {
        let on = stages.iter().rposition(|s| volume >= s.volume_m3).map_or(0, |i| i + 1);
        if running == 0 && on > 0 {
            starts.push(t);
        }
        running = if volume <= 0.0 { 0 } else { running.max(on) };
        let out = if running > 0 { stages[running - 1].flow_lps } else { 0.0 };
        volume = (volume + (inflow - out) / 1000.0 * dt).max(0.0);
        t += dt;
    }
    starts[1] - starts[0]
}

#[test]
fn shortest_cycle_is_at_half_the_pump_flow() {
    // V = Q·T/4: 20 L/s and 6 starts per hour need 3 m³.
    close(required_active_volume(20.0, 6.0).unwrap(), 3.0, 1e-12);
    let mut s = spec();
    // Negligible losses, so the pump works at 20 L/s halfway between the levels (lift 10.5 m).
    s.diameter_m = Some(3.0);
    s.minor_k = Some(0.0);
    s.length_m = Some(1.0);
    s.pump_curve = Some(PumpCurve::new(&[(0.0, 20.5), (40.0, 0.5)]));
    (s.stop_depth_m, s.start_depth_m, s.plan_area_m2) = (Some(1.0), Some(2.0), Some(3.0));
    let m = basin(SwmmFlowUnit::Lps);
    let c = evaluate(&s, &m).unwrap().cycle.unwrap();
    close(c.worst_inflow_lps, 10.0, 0.01);
    close(c.starts_per_hour, 6.0, 1e-3);
    close(c.fill_time_min.unwrap(), 5.0, 1e-3);
    close(c.retention_min.unwrap(), 7.5, 1e-3);
    assert_eq!(c.design_cycle_min, None, "25 L/s are more than the pump delivers");
    s.pumps_alternate = true;
    close(evaluate(&s, &m).unwrap().cycle.unwrap().starts_per_hour, 3.0, 1e-3);

    // Two pumps with separate start levels, against a step-by-step balance.
    (s.pumps_alternate, s.duty_pumps, s.lag_step_m) = (false, Some(2), Some(0.3));
    let h = evaluate(&s, &m).unwrap();
    assert_eq!(h.stages.iter().map(|s| s.pumps).collect::<Vec<_>>(), [1, 2]);
    let c = h.cycle.unwrap();
    let stepped = (1..40).map(f64::from).filter(|q| (q - h.stages[0].flow_lps).abs() > 0.5).map(|q| step_cycle(&h.stages, q));
    let shortest = stepped.fold(f64::INFINITY, f64::min) / 60.0;
    close(c.min_cycle_min, shortest, 0.02 * shortest);
}

#[test]
fn complete_station_passes_and_simulates_in_every_unit_system() {
    for (units, equation) in [
        (SwmmFlowUnit::Lps, ForceMainEquation::HazenWilliams),
        (SwmmFlowUnit::Cms, ForceMainEquation::DarcyWeisbach),
        (SwmmFlowUnit::Gpm, ForceMainEquation::HazenWilliams),
        (SwmmFlowUnit::Cfs, ForceMainEquation::DarcyWeisbach),
    ] {
        let mut m = basin(units);
        m.options.force_main = equation;
        if units == SwmmFlowUnit::Cms {
            // Link offsets as absolute elevations.
            let ends: Vec<(f64, f64)> = m.conduits.iter().map(|c| m.conduit_inverts(c).unwrap()).collect();
            m.options.link_offsets = LinkOffsets::Elevation;
            m.conduits.iter_mut().zip(ends).for_each(|(c, e)| (c.in_offset, c.out_offset) = (Some(e.0), Some(e.1)));
        }
        let mut s = spec();
        if equation == ForceMainEquation::DarcyWeisbach {
            s.roughness = Some(0.12);
        }
        let h = evaluate(&s, &m).unwrap();
        close(h.static_lift_max_m, 11.2, 1e-9);
        close(h.static_lift_min_m, 10.0, 1e-9);
        assert_eq!(errors(&audit(&s, &m)), Vec::<&str>::new(), "{units}");

        let done = apply(&mut m, &s).unwrap();
        assert_eq!(done.created.len(), 3);
        assert_eq!(done.removed, [SwmmElementRef::new(SwmmElementKind::Conduit, "C-BASIN")]);
        let record = &m.lift_stations[0];
        let left: Vec<Finding> = review(record, &m).into_iter().filter(|f| f.severity > Severity::Info).collect();
        assert_eq!(left, [], "{units}");

        let r = SwmmEngine::run(&m).unwrap();
        assert_eq!(r.warnings, Vec::<String>::new());
        let v = verify(record, &r).unwrap();
        assert_eq!(v.findings, [], "{units}");
        // The engine finds the same duty points between start and stop level.
        let (low, high) = (h.duty.unwrap(), h.duty_high.unwrap());
        assert!(v.max_flow_lps > low.flow_lps * 0.98 && v.max_flow_lps < high.flow_lps * 1.03, "{units}: {} {low:?} {high:?}", v.max_flow_lps);
        close(v.max_well_depth_m, 2.0, 0.05);
        // 20 L/s inflow against 14.4 m³ and about 45 L/s: one start every 22 minutes.
        let q = h.stages[0].flow_lps;
        let cycle_h = 14.4e3 / 3600.0 * (1.0 / 20.0 + 1.0 / (q - 20.0));
        let starts = f64::from(v.pumps[0].starts.unwrap());
        assert!((starts - (4.0 - 14.4e3 / 20.0 / 3600.0) / cycle_h).abs() <= 1.5, "{units}: {starts} starts, cycle {cycle_h} h");
        assert!(v.continuity_pct.abs() < 2.0, "{}", v.continuity_pct);
    }
}

#[test]
fn station_survives_the_file_and_older_records_stay_readable() {
    let mut m = basin(SwmmFlowUnit::Lps);
    let mut s = spec();
    s.station_id = "TM-Çeşme".into();
    s.vertices = vec![Point2::new(200.0, 30.0)];
    s.npsh = Some(NpshInput { required_m: 3.0, ..NpshInput::default() });
    apply(&mut m, &s).unwrap();
    let back = inp::parse(&inp::write(&m)).model;
    assert_eq!(back.lift_stations, m.lift_stations);
    assert_eq!((&back.storages, &back.pumps, &back.curves), (&m.storages, &m.pumps, &m.curves));

    let old = r#"[{"spec":{"stationID":"LS-7","wetWellNodeID":"W","dischargeNodeID":"D","designFlowLPS":25,
        "forceMainLengthMeters":200,"forceMainDiameterMeters":0.2,"forceMainRoughness":130,"minorLossK":4,
        "engineerMinVelocityMS":0.7,"engineerStandbyPumpsRequired":1,"numberOfPumps":2,"dutyPumpCount":1,
        "pumpCurve":{"curveType":"PUMP3","points":[{"flowLPS":0,"headMeters":22},{"flowLPS":25,"headMeters":18}],"minAllowedFlowLPS":15},
        "wetWellPlanAreaM2":12,"startDepthMeters":2,"stopDepthMeters":0.8,"minimumSubmergenceMeters":0.6,"maxStartsPerHour":8,
        "staticLiftReference":"somethingNew","futureField":{"a":[1]}},
        "standardName":"EN","storageNodeID":"W","manifoldNodeID":"FM-IN-LS-7","pumpLinkID":"P","forceMainConduitID":"F","curveID":"C",
        "inputAudit":[{"parameter":"x","value":"1","unit":"","origin":"engineer","note":""}],
        "hydraulicResult":{"flowStatus":"below_design"},"missingInputs":[],"createdTimestamp":"2026-05-01T00:00:00Z"}]"#;
    let mut r: Vec<LiftStationRecord> = serde_json::from_str(old).unwrap();
    let (s, r) = (r[0].spec.clone(), r.remove(0));
    assert_eq!((s.design_flow_lps, s.diameter_m, s.standby_pumps, s.min_velocity), (Some(25.0), Some(0.2), Some(1), Some(0.7)));
    assert_eq!((s.start_depth_m, s.min_submergence_m, s.max_starts_per_hour), (Some(2.0), Some(0.6), Some(8.0)));
    assert_eq!(s.lift_reference, LiftReference::Invert);
    let c = s.pump_curve.unwrap();
    assert_eq!((c.points[1], c.min_flow_lps), (PumpPoint { flow_lps: 25.0, head_m: 18.0 }, Some(15.0)));
    assert_eq!((r.storage_node.as_str(), r.pumps().collect::<Vec<_>>(), r.curve.as_str()), ("W", vec!["P"], "C"));
}

#[test]
fn applying_again_replaces_the_station_and_keeps_its_names() {
    let mut m = basin(SwmmFlowUnit::Lps);
    // Same name as a derived one, in another case.
    m.junctions[2].id = "fm-in-ls-1".into();
    m.conduits[1].to = "fm-in-ls-1".into();
    m.conduits[2].from = "fm-in-ls-1".into();
    let mut s = spec();
    s.discharge_node = Some("fm-in-ls-1".into());
    (s.duty_pumps, s.installed_pumps, s.lag_step_m) = (Some(2), Some(3), Some(0.3));
    apply(&mut m, &s).unwrap();
    assert_eq!(m.lift_stations[0].manifold_node, "FM-IN-LS-1-2");
    assert_eq!(m.lift_stations[0].lag_pumps, ["PMP-LS-1-2"]);
    close(m.pumps[1].startup_depth, 2.3, 1e-12);
    m.rename(&SwmmElementRef::new(SwmmElementKind::Pump, "PMP-LS-1"), "Pompa").unwrap();
    m.extra_sections.push(("CONTROLS".into(), ["RULE 1", "IF NODE MH-UP DEPTH > 1", "THEN PUMP Pompa STATUS = ON"].map(String::from).to_vec()));

    s.duty_pumps = Some(1);
    s.diameter_m = Some(0.25);
    s.bottom_level = Some(86.0);
    let done = apply(&mut m, &s).unwrap();
    assert_eq!(done.removed, [SwmmElementRef::new(SwmmElementKind::Pump, "PMP-LS-1-2")]);
    assert_eq!((m.lift_stations.len(), m.pumps.len(), m.curves.len(), m.storages.len(), m.junctions.len()), (1, 1, 1, 1, 3));
    assert_eq!((m.pumps[0].id.as_str(), m.extra_sections[0].1.len()), ("Pompa", 3));
    assert_eq!(m.conduit("FM-LS-1").unwrap().section.geom[0], 0.25);
    // The well is deeper, its rim and the sewer into it stay where they were.
    let w = m.storage("MH-BASIN").unwrap();
    assert_eq!((w.invert, w.rim(), m.conduit_inverts(&m.conduits[0]).unwrap().1), (86.0, 92.0, 90.0));
    assert_eq!(w.shape, StorageShape::Functional { a: 0.0, b: 0.0, c: 12.0 });
    assert!(SwmmEngine::run(&m).is_ok());

    let done = remove(&mut m, "ls-1").unwrap();
    assert_eq!(done.removed.len(), 3);
    assert!(m.lift_stations.is_empty() && m.pumps.is_empty() && m.curves.is_empty() && m.junctions.len() == 2);
    assert!(remove(&mut m, "LS-1").is_err());
}

#[test]
fn impossible_stations_leave_the_model_untouched() {
    let clean = basin(SwmmFlowUnit::Lps);
    let try_apply = |m: &SwmmModel, change: &dyn Fn(&mut LiftStationSpec)| {
        let (mut m2, mut s) = (m.clone(), spec());
        change(&mut s);
        let e = apply(&mut m2, &s).unwrap_err();
        assert_eq!(&m2, m, "{e}");
        e
    };
    let missing = |e: BuildError| match e {
        BuildError::Missing(q) => q.iter().map(|q| q.field).collect::<Vec<_>>(),
        e => panic!("{e}"),
    };
    let e = try_apply(&clean, &|s| *s = LiftStationSpec { station_id: "A B".into(), ..LiftStationSpec::default() });
    assert_eq!(missing(e), [
        "stationID", "wetWellNodeID", "dischargeNodeID", "designFlowLPS", "forceMainLengthMeters", "forceMainDiameterMeters",
        "forceMainRoughness", "startDepthMeters", "stopDepthMeters", "minorLossK", "pumpCurve", "dutyPumpCount", "wetWellPlanAreaM2",
    ]);
    assert_eq!(missing(try_apply(&clean, &|s| s.wet_well_node = "OF-1".into())), ["wetWellNodeID"]);
    assert_eq!(missing(try_apply(&clean, &|s| s.discharge_node = Some("MH-BASIN".into()))), ["dischargeNodeID"]);
    assert_eq!(missing(try_apply(&clean, &|s| s.stop_depth_m = Some(3.0))), ["startDepthMeters"]);
    assert!(matches!(try_apply(&clean, &|s| s.start_depth_m = Some(5.0)), BuildError::StartAboveRim { .. }));
    assert!(matches!(try_apply(&clean, &|s| s.discharge_level = Some(98.0)), BuildError::DischargeBelowInvert { .. }));
    assert!(matches!(try_apply(&clean, &|s| s.discharge_node = Some("OF-1".into())), BuildError::OutfallTaken(_)));
    assert!(matches!(
        try_apply(&clean, &|s| (s.bottom_level, s.start_depth_m) = (Some(90.5), Some(1.0))),
        BuildError::BottomAboveInlet { .. }
    ));
    let mut busy = clean.clone();
    apply(&mut busy, &spec()).unwrap();
    apply(&mut busy, &LiftStationSpec { station_id: "LS-2".into(), wet_well_node: "MH-UP".into(), start_depth_m: Some(1.5), ..spec() }).unwrap();
    assert!(matches!(try_apply(&busy, &|s| s.wet_well_node = "MH-UP".into()), BuildError::WellTaken { .. }));

    let empty = SwmmModel::default();
    assert!(evaluate(&spec(), &empty).is_none());
    assert!(!audit(&spec(), &empty).is_empty());
}

#[test]
fn audit_names_the_rule_and_admits_missing_ones() {
    let mut m = basin(SwmmFlowUnit::Lps);
    let mut s = spec();
    s.diameter_m = Some(0.08);
    s.installed_pumps = Some(1);
    s.plan_area_m2 = Some(1.0);
    s.min_submergence_m = Some(1.0);
    s.start_depth_m = Some(3.5);
    s.max_starts_per_hour = Some(2.0);
    s.motor_rated_kw = Some(1.0);
    s.efficiency = [(0.0, 10.0), (55.0, 60.0)].map(|(flow_lps, percent)| EfficiencyPoint { flow_lps, percent }).to_vec();
    let f = audit(&s, &m);
    let text = f.iter().map(|f| format!("{}: {} [{}]", f.severity, f.message, f.source.as_ref().map_or(String::new(), |s| s.to_string()))).collect::<Vec<_>>().join("\n");
    for expected in [
        "Error: The force main has 80 mm, the least diameter is 100 mm [Recommended Standards for Wastewater Facilities (2014), 49.1",
        "Error: 1 pump(s) installed, at least 2 are required [Recommended",
        "Error: 0 standby pump(s)",
        "less than the design flow of 25.0 L/s",
        "below its allowed minimum of 15.0 L/s",
        "below the submergence of 1.00 m",
        "Warning: The highest start level 90.50 m lies above the inlet of sewer C-1 at 90.00 m",
        "starts per hour at",
        "The motor has 1.0 kW",
    ] {
        assert!(text.contains(expected), "{expected}\nmissing in\n{text}");
    }
    assert!(f.windows(2).all(|w| w[0].severity >= w[1].severity));

    // No clause was verified for the other standards: the engineer is asked, no number appears.
    m.settings.design = DesignSettings::new(DesignStandard::En);
    let s = spec();
    let f = audit(&s, &m);
    let open: Vec<&Finding> = f.iter().filter(|f| f.source == Some(Source::Missing)).collect();
    assert_eq!(open.len(), 6);
    assert!(open.iter().all(|f| f.severity == Severity::Warning));
    let s = LiftStationSpec { min_velocity: Some(5.0), ..s };
    let f = audit(&s, &m);
    let fast = audit(&LiftStationSpec { max_velocity: Some(1.0), ..spec() }, &m);
    assert!(errors(&fast).iter().any(|t| t.contains("is above 1.00 m/s")), "{fast:?}");
    let own = f.iter().find(|f| f.message.contains("below 5.00 m/s")).unwrap();
    assert_eq!(own.source, Some(Source::Engineer("this station".into())));
    let rows = input_table(&s, &m);
    assert!(rows.iter().any(|r| r.parameter == "Minimum force main velocity" && r.value == "5"));
    assert!(rows.iter().any(|r| r.parameter == "Standby pumps" && r.value == "not set"));

    // The model is edited after the station was applied.
    apply(&mut m, &spec()).unwrap();
    m.conduits.last_mut().unwrap().length = 350.0;
    m.pumps[0].startup_depth = 1.0;
    m.curves.clear();
    let f = review(&m.lift_stations[0], &m);
    assert!(f.iter().any(|f| f.message.contains("force main length is 350 m in the model and 200 m in the design")));
    assert!(f.iter().any(|f| f.message.contains("pump start depth is 1 m")));
}

#[test]
fn power_suction_and_surge_are_hand_checked() {
    let m = basin(SwmmFlowUnit::Lps);
    let mut s = spec();
    s.efficiency = [(0.0, 70.0), (60.0, 70.0)].map(|(flow_lps, percent)| EfficiencyPoint { flow_lps, percent }).to_vec();
    (s.motor_efficiency_pct, s.motor_margin_pct) = (Some(90.0), Some(15.0));
    s.npsh = Some(NpshInput { required_m: 4.0, inlet_height_m: 0.5, suction_loss_m: 0.3, altitude_m: 0.0, water_temp_c: 20.0 });
    s.surge = Some(SurgeInput { wave_speed_ms: 1000.0, stop_time_s: None, pressure_rating_m: Some(100.0) });
    let h = evaluate(&s, &m).unwrap();
    let p = h.power.unwrap();
    close(p.hydraulic_kw, 9.80665 * p.flow_lps / 1000.0 * p.head_m, 1e-9);
    close(p.motor_kw.unwrap(), p.hydraulic_kw / 0.7 * 1.15, 1e-9);
    // 1 m³ lifted 1 m needs 9.80665/3600 kWh.
    close(p.kwh_per_m3.unwrap(), 9.80665 / 3600.0 * p.head_m / 0.7 / 0.9, 1e-9);
    // Sea level 10.33 m, vapour at 20 °C 0.24 m, 0.8 m water above the bottom.
    close(h.npsh.unwrap().available_m, 10.332 - 0.238 + 0.8 - 0.5 - 0.3, 0.005);
    let (v, surge) = (h.duty_high.unwrap().velocity, h.surge.unwrap());
    close(surge.rise_m, 1000.0 * v / 9.80665, 1e-9);
    close(surge.period_s, 0.4, 1e-12);
    // Stopping in ten periods leaves a tenth of the rise.
    s.surge.as_mut().unwrap().stop_time_s = Some(4.0);
    close(evaluate(&s, &m).unwrap().surge.unwrap().rise_m, surge.rise_m / 10.0, 1e-9);

    let c = charts(&s, &h);
    assert_eq!((c.pumps.len(), c.pumps[0].len(), c.system_stop.len()), (1, 4, 61));
    close(c.system_stop[0].y, 11.2, 1e-9);
    assert_eq!(c.allowed, Some((15.0, 50.0)));
}

#[test]
fn costs_use_only_the_projects_rates() {
    let m = basin(SwmmFlowUnit::Lps);
    let reach = DeepReach {
        conduit: "C-BASIN".into(), from: "MH-BASIN".into(), to: "MH-HIGH".into(), length_m: 200.0, diameter_m: 0.3,
        depth_from_m: 13.0, depth_to_m: 17.0, depth_limit_m: 8.0,
    };
    let cards = alternatives(&reach);
    assert_eq!(cards.iter().map(|c| c.kind).collect::<Vec<_>>(), AlternativeKind::ALL);
    assert!(cards[0].detail.contains("8.0 m to at least 17.0 m"));

    let mut rates = UnitRates::default();
    let c = compare_costs(&reach, &spec(), &m, &rates, 1.0);
    assert_eq!((c.gravity_total, c.station_total), (None, None));
    assert!(c.notes.iter().any(|n| n.contains("Gravity sewer, supplied and laid")));

    let mut add = |item, rate| rates.rates.push(UnitRate { item, spec: String::new(), up_to: None, rate });
    use WorkItem as W;
    for (item, rate) in [(W::SewerPipe, 100.0), (W::Excavation, 10.0), (W::Shoring, 5.0), (W::Bedding, 0.0), (W::Backfill, 0.0), (W::ForceMain, 80.0), (W::Pump, 9000.0)] {
        add(item, rate);
    }
    let c = compare_costs(&reach, &spec(), &m, &rates, 1.0);
    // 200 m × 100 + 0.8 m wide (0.3 + 2 × 0.2, at least 0.8), 15.1 m deep: 2416 m³ × 10, 6040 m² × 5.
    close(c.gravity_total.unwrap(), 20_000.0 + 24_160.0 + 30_200.0, 1e-6);
    assert_eq!(c.station_total, None, "the wet well has no rate yet");
    rates.rates.push(UnitRate { item: W::WetWell, spec: String::new(), up_to: None, rate: 500.0 });
    // Trench 0.6 m × 1.3 m × 200 m = 156 m³, two pumps, well 12 m² × 5 m.
    close(compare_costs(&reach, &spec(), &m, &rates, 1.0).station_total.unwrap(), 16_000.0 + 1560.0 + 18_000.0 + 30_000.0, 1e-6);
}

#[test]
fn suggestion_asks_instead_of_guessing() {
    let mut m = basin(SwmmFlowUnit::Lps);
    let site = Site {
        node: "MH-BASIN".into(), discharge_node: "MH-HIGH".into(), peak_lps: 25.0, route: vec![Point2::new(100.0, 150.0)], ..Site::default()
    };
    let crs = Crs::Utm { zone: 35, north: true };
    let s = suggest(&m, &site, Some(&crs), None);
    close(s.static_lift_m.unwrap(), 12.0, 1e-9);
    close(s.spec.length_m.unwrap(), 150.0 + 250.0, 0.05);
    // 25 L/s: DN200 0.80 m/s, DN250 0.51 m/s; the limit is 0.6 m/s.
    assert_eq!((s.spec.diameter_m, s.spec.duty_pumps, s.spec.installed_pumps), (Some(0.2), Some(1), Some(2)));
    let fields: Vec<&str> = s.missing.iter().filter(|q| q.required).map(|q| q.field).collect();
    assert_eq!(fields, ["forceMainRoughness", "startDepthMeters", "stopDepthMeters", "minorLossK", "pumpCurve", "wetWellPlanAreaM2"]);
    assert!(s.pipes.iter().all(|p| p.losses_m.is_none()));
    assert_eq!(suggest(&m, &site, None, None).spec.length_m, None);

    // With another station as template the suggestion is complete and can be built.
    apply(&mut m, &spec()).unwrap();
    let template = m.lift_stations[0].spec.clone();
    let site = Site { node: "MH-UP".into(), discharge_level: Some(104.0), length_m: Some(320.0), ..site };
    let s = suggest(&m, &site, None, Some(&template));
    assert_eq!((s.spec.station_id.as_str(), s.spec.length_m, s.spec.roughness), ("LS-2", Some(320.0), Some(130.0)));
    assert!(!s.missing.iter().any(|q| q.required), "{:?}", s.missing);
    assert!(s.pipes.iter().all(|p| p.losses_m.is_some()));
    apply(&mut m, &s.spec).unwrap();

    // Without limits there is no basis for a diameter.
    m.settings.design = DesignSettings::new(DesignStandard::Ilbank);
    let s = suggest(&m, &site, None, None);
    assert_eq!((s.spec.diameter_m, s.spec.duty_pumps), (None, None));
    assert!(s.pipes.iter().all(|p| p.allowed.is_none()));
}

#[test]
fn large_networks_stay_responsive() {
    let mut m = basin(SwmmFlowUnit::Lps);
    for i in 0..5000 {
        let id = format!("N{i}");
        m.junctions.push(Manhole { id: id.clone(), x: f64::from(i), y: 500.0, invert: 90.0, max_depth: 3.0, ..Manhole::default() });
        m.conduits.push(Conduit { id: format!("L{i}"), from: id, to: format!("N{}", i + 1), ..Conduit::default() });
    }
    let t = std::time::Instant::now();
    apply(&mut m, &spec()).unwrap();
    for _ in 0..20 {
        assert!(!review(&m.lift_stations[0], &m).is_empty());
    }
    assert!(t.elapsed().as_millis() < 1500, "{:?}", t.elapsed());
}
