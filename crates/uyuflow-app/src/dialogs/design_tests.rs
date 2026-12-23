//! Window tests of the automatic design and of the exports that report on it.

use std::time::Duration;

use egui_kittest::kittest::Queryable;
use openbridge_egui::Scheme;
use uyuflow_core::analysis::standards::{DesignSettings, DesignStandard};
use uyuflow_core::geo::crs::Crs;
use uyuflow_core::swmm::lift_station::{LiftStationSpec, PumpCurve};
use uyuflow_core::swmm::model::{Conduit, DirectInflow, Manhole, Outfall, SwmmFlowUnit, SwmmModel, XSection};

use crate::command::Command;
use crate::document::Model;
use crate::ui_tests::{Window, sample, shot};

fn has(w: &Window, text: &str) -> bool {
    w.query_all_by_label_contains(text).count() > 0
}

fn until(w: &mut Window, text: &str) {
    for _ in 0..3000 {
        w.step();
        if has(w, text) {
            return w.run_steps(3);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    shot(w, "design-timeout");
    panic!("{text} did not appear");
}

fn open(w: &mut Window, c: Command) {
    w.state_mut().state.send(c);
    w.run_steps(3);
}

fn tab(w: &mut Window, name: &str, picture: &str) {
    w.get_all_by_label_contains(name).next().unwrap().click();
    w.run_steps(4);
    shot(w, picture);
}

/// A street on level ground, too long to drain by gravity within the depth limit.
fn flat_street() -> SwmmModel {
    let mut m = SwmmModel::new_project(SwmmFlowUnit::Lps);
    m.settings.crs = Some(Crs::Utm { zone: 36, north: true });
    m.options.end_time = "03:00:00".into();
    m.options.report_step = "00:05:00".into();
    m.options.routing_step = "00:00:10".into();
    let (east, north, n) = (500_000.0, 4_400_000.0, 47);
    for i in 0..n {
        let inflow = DirectInflow { baseline: 0.3, ..DirectInflow::default() };
        let (x, y) = (east + 50.0 * i as f64, north + 60.0 * (i as f64 / 9.0).sin());
        let mut j = Manhole { id: format!("M{i}"), x, y, invert: 98.0, max_depth: 2.0, inflow, ..Manhole::default() };
        j.ground.raw = Some(100.0);
        m.junctions.push(j);
        let to = if i + 1 == n { "OUT".into() } else { format!("M{}", i + 1) };
        let section = XSection::circular(0.3);
        m.conduits.push(Conduit { id: format!("C{i}"), from: format!("M{i}"), to, length: 50.0, section, ..Conduit::default() });
    }
    let mut out = Outfall { id: "OUT".into(), x: east + 50.0 * n as f64, y: north, invert: 86.0, ..Outfall::default() };
    out.ground.raw = Some(100.0);
    m.outfalls.push(out);
    m
}

#[test]
fn a_water_network_is_designed_and_undone() {
    let mut w = sample("Net1", Scheme::Day, false);
    let before = w.state().state.doc.epanet().unwrap().clone();
    open(&mut w, Command::AutoDesign);
    shot(&mut w, "design-water-form");
    w.get_by_label("Design").click();
    until(&mut w, "Apply");
    shot(&mut w, "design-water-summary");
    tab(&mut w, "Changes", "design-water-changes");
    assert_eq!(*w.state().state.doc.epanet().unwrap(), before, "a proposal changes nothing");
    w.get_by_label("Apply").click();
    w.run_steps(3);
    assert!(*w.state().state.doc.epanet().unwrap() != before);
    assert!(w.state().state.doc.design_log.as_ref().is_some_and(|l| !l.is_empty()));
    until(&mut w, "changes applied");
    shot(&mut w, "design-water-applied");
    open(&mut w, Command::Undo);
    assert_eq!(*w.state().state.doc.epanet().unwrap(), before, "one step takes the design back");
    assert!(w.state().state.doc.design_log.is_none());
}

#[test]
fn a_sewer_that_becomes_too_deep_is_pumped() {
    let mut w = sample("SWMM showcase", Scheme::Night, false);
    let mut m = flat_street();
    m.settings.design = DesignSettings::new(DesignStandard::Ilbank);
    w.state_mut().state.doc.replace_model("Test", Model::Swmm(m.into()));
    open(&mut w, Command::ZoomFit);
    open(&mut w, Command::AutoDesign);
    shot(&mut w, "design-sewer-form");
    w.get_by_label("Design").click();
    until(&mut w, "Decisions (1)");
    shot(&mut w, "design-sewer-decision");
    w.get_by_label_contains("Build a lift station").click();
    until(&mut w, "Use in the design");
    shot(&mut w, "design-sewer-station");
    w.get_all_by_label("Close (Esc)").last().unwrap().click();
    w.run_steps(3);
    assert!(has(&w, "Decisions (1)"), "the design waits behind the station");
    // The finished station comes back as the decision.
    let p = LiftStationSpec {
        station_id: "LS-1".into(),
        wet_well_node: "M37".into(),
        discharge_node: Some("M39".into()),
        design_flow_lps: Some(12.0),
        length_m: Some(110.0),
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
        ..LiftStationSpec::default()
    };
    w.state_mut().state.station_for_design = Some(p.into());
    w.run_steps(2);
    until(&mut w, "Designing with your decision");
    for _ in 0..3000 {
        w.step();
        if !has(&w, "Designing with your decision") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    w.run_steps(3);
    shot(&mut w, "design-sewer-pumped");
    assert!(has(&w, "Take back decision"));
    for (name, picture) in [("Changes", "changes"), ("Sewers", "sewers"), ("Basis", "basis")] {
        tab(&mut w, name, &format!("design-sewer-{picture}"));
    }
    assert!(!has(&w, "Decisions ("), "nothing is left to decide");
    w.get_by_label("Apply").click();
    w.run_steps(3);
    assert_eq!(w.state().state.doc.swmm().unwrap().lift_stations.len(), 1);
    open(&mut w, Command::Undo);
    assert_eq!(w.state().state.doc.swmm().unwrap().lift_stations.len(), 0);
}

#[test]
fn drawing_and_ai_package_are_written() {
    let dir = tempfile::tempdir().unwrap();
    for (name, scheme) in [("Net3", Scheme::Day), ("SWMM showcase", Scheme::Night)] {
        let mut w = sample(name, scheme, true);
        for (c, title, file) in [
            (Command::ExportDxf, "Export DXF drawing", "a.dxf"),
            (Command::ExportAi, "Export AI package", "a.zip"),
        ] {
            let path = dir.path().join(file);
            open(&mut w, c);
            shot(&mut w, &format!("export-{}-{}", &file[2..], scheme.name()));
            w.state_mut().state.chosen_file = Some((title, path.clone()));
            until(&mut w, "Saved ");
            shot(&mut w, &format!("exported-{}-{}", &file[2..], scheme.name()));
            assert!(std::fs::metadata(&path).unwrap().len() > 10_000, "{title}");
            w.get_by_label("Close (Esc)").click();
            w.run_steps(3);
            std::fs::remove_file(path).unwrap();
        }
        drop(w);
    }
}
