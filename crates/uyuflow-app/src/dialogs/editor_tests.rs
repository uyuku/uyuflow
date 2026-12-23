//! The editors of project data, driven like a user would.

use egui::Key;
use egui_kittest::kittest::Queryable;
use openbridge_egui::{Density, Scheme, Theme};
use uyuflow_core::epanet::model::*;
use uyuflow_core::epanet::results::NodeParameter;
use uyuflow_core::swmm::model::*;

use crate::command::Command;
use crate::dialogs::samples::SAMPLES;
use crate::document::Document;
use crate::element::{Element, Kind};
use crate::prefs::Prefs;
use crate::properties::tests::{EPANET, SWMM, choose, open, press, type_into};
use crate::ui_tests::{Window, sample, shot, window};

fn start(w: &mut Window, c: Command) {
    w.state_mut().state.send(c);
    w.run_steps(4);
    assert!(w.query_all_by_label("Close (Esc)").count() >= 1, "{c:?}");
}

fn is_open(w: &Window) -> bool {
    w.query_all_by_label("Close (Esc)").count() == 1
}

fn epanet(w: &Window) -> EpanetModel {
    (**w.state().state.doc.epanet().unwrap()).clone()
}

fn swmm(w: &Window) -> SwmmModel {
    (**w.state().state.doc.swmm().unwrap()).clone()
}

fn enabled(w: &Window, label: &str) -> bool {
    use egui_kittest::kittest::NodeT;
    !w.get_by_label(label).accesskit_node().is_disabled()
}

fn paste(w: &mut Window, text: &str) {
    w.event(egui::Event::Paste(text.into()));
    w.run_steps(3);
}

#[test]
fn epanet_options_are_applied_as_one_step() {
    let mut w = open(EPANET);
    let before = epanet(&w);
    start(&mut w, Command::Options);
    assert!(!enabled(&w, "Apply"));
    type_into(&mut w, "Duration", 0, "48");
    type_into(&mut w, "Hydraulic step", 0, "30 min");
    type_into(&mut w, "Clock time at the start", 0, "6 am");
    type_into(&mut w, "Water quality step", 0, "0:05");
    shot(&mut w, "options-epanet-times");
    press(&mut w, "Hydraulics");
    choose(&mut w, "Pressure unit", 0, "bar");
    type_into(&mut w, "Accuracy", 0, "0.0001");
    shot(&mut w, "options-epanet-hydraulics");
    press(&mut w, "Demand");
    choose(&mut w, "Demand model", 0, "Pressure driven (PDA)");
    type_into(&mut w, "Required pressure", 0, "0.05");
    assert!(!enabled(&w, "Apply"), "the engine would refuse this");
    shot(&mut w, "options-epanet-demand");
    type_into(&mut w, "Required pressure", 0, "2");
    choose(&mut w, "Default pattern", 0, "P2");
    press(&mut w, "Water quality");
    choose(&mut w, "Compute", 0, "A chemical");
    type_into(&mut w, "Bulk coefficient", 0, "-0.5");
    shot(&mut w, "options-epanet-quality");
    press(&mut w, "Energy");
    type_into(&mut w, "Energy price", 0, "0,15");
    shot(&mut w, "options-epanet-energy");
    press(&mut w, "Report");
    choose(&mut w, "Status changes", 0, "Every trial");
    shot(&mut w, "options-epanet-report");
    assert_eq!(epanet(&w), before, "nothing is written before it is applied");
    press(&mut w, "Apply");
    assert!(!is_open(&w));
    let m = epanet(&w);
    assert_eq!((m.times.duration, m.times.hydraulic_step, m.times.start_clock, m.times.quality_step), (172_800, 1800, 21_600, Some(300)));
    assert_eq!((m.hydraulics.accuracy, m.hydraulics.demand_model, m.hydraulics.required_pressure), (0.0001, DemandModel::Pda, 2.0));
    assert_eq!((&*m.hydraulics.default_pattern, m.quality.analysis, m.reactions.global_bulk), ("P2", QualityAnalysis::Chemical, -0.5));
    assert_eq!((m.energy.global_price, &*m.report.status), (0.15, "FULL"));
    let doc = &mut w.state_mut().state.doc;
    assert_eq!(doc.undo_label(), Some("Analysis options"));
    doc.undo();
    assert_eq!(**doc.epanet().unwrap(), before);
}

#[test]
fn swmm_options_are_applied_as_one_step() {
    let mut w = open(SWMM);
    let before = swmm(&w);
    start(&mut w, Command::Options);
    type_into(&mut w, "End", 0, "2026-01-02");
    type_into(&mut w, "End, time of day", 0, "12:30");
    type_into(&mut w, "Routing step", 0, "5");
    type_into(&mut w, "Rule step", 0, "0:01");
    shot(&mut w, "options-swmm-times");
    type_into(&mut w, "End", 0, "2025-01-02");
    assert!(!enabled(&w, "Apply"));
    type_into(&mut w, "End", 0, "2026-01-02");
    press(&mut w, "Model");
    choose(&mut w, "Routing", 0, "Dynamic wave");
    choose(&mut w, "Offsets", 0, "Elevation");
    choose(&mut w, "Infiltration", 0, "Curve number");
    press(&mut w, "Ponding above manholes");
    shot(&mut w, "options-swmm-model");
    press(&mut w, "Dynamic wave");
    type_into(&mut w, "Safety factor", 0, "0.5");
    choose(&mut w, "Full conduits", 0, "Slot");
    shot(&mut w, "options-swmm-dynamic");
    press(&mut w, "Processes");
    press(&mut w, "Snow melt");
    shot(&mut w, "options-swmm-processes");
    press(&mut w, "Apply");
    let m = swmm(&w);
    let o = &m.options;
    assert_eq!((&*o.end_date, &*o.end_time, &*o.routing_step), ("01/02/2026", "12:30:00", "5"));
    assert_eq!((o.routing, o.link_offsets, o.allow_ponding), (RoutingModel::DynamicWave, LinkOffsets::Elevation, true));
    for want in [("RULE_STEP", "00:01:00"), ("VARIABLE_STEP", "0.5"), ("SURCHARGE_METHOD", "SLOT"), ("IGNORE_SNOWMELT", "YES")] {
        assert!(o.extra.iter().any(|(k, v)| (k.as_str(), v.as_str()) == want), "{want:?} in {:?}", o.extra);
    }
    assert_eq!(m.weirs[0].crest_offset, Some(100.0));
    assert_eq!(m.subcatchments[0].infiltration, InfiltrationMethod::CurveNumber.defaults(true));
    let doc = &mut w.state_mut().state.doc;
    doc.undo();
    assert_eq!(**doc.swmm().unwrap(), before);
}

#[test]
fn a_dialog_does_not_overwrite_changes_made_elsewhere() {
    let mut w = open(EPANET);
    start(&mut w, Command::Options);
    type_into(&mut w, "Duration", 0, "48");
    w.state_mut().state.doc.edit_epanet("Elsewhere", |m| m.times.report_step = 1800);
    w.run_steps(3);
    assert!(!enabled(&w, "Apply"));
    press(&mut w, "Load the current state");
    type_into(&mut w, "Duration", 0, "12");
    press(&mut w, "Apply");
    let t = epanet(&w).times;
    assert_eq!((t.duration, t.report_step), (43_200, 1800));
}

#[test]
fn curves_are_edited_pasted_and_renamed() {
    let mut w = open(EPANET);
    start(&mut w, Command::Curves);
    shot(&mut w, "curves-one-point");
    type_into(&mut w, "ID", 0, "Booster");
    paste(&mut w, "Flow\tHead\n0\t50\n20\t42\n40\t15");
    shot(&mut w, "curves-pasted");
    type_into(&mut w, "Head, m, row 2", 0, "41");
    type_into(&mut w, "Flow, L/s, new row", 0, "30");
    type_into(&mut w, "Head, m, new row", 0, "10");
    assert!(!enabled(&w, "Apply"), "the flow has to rise");
    shot(&mut w, "curves-wrong-order");
    press(&mut w, "Remove row 4");
    paste(&mut w, "0\tx");
    assert!(w.query_all_by_label_contains("Nothing was pasted").count() == 1);
    // A curve that is in use cannot be deleted.
    assert!(!enabled(&w, "Delete this curve"));
    press(&mut w, "C1");
    press(&mut w, "Delete this curve");
    press(&mut w, "New");
    type_into(&mut w, "Flow, L/s, new row", 0, "5");
    type_into(&mut w, "Head, m, new row", 0, "20");
    press(&mut w, "Apply");
    let m = epanet(&w);
    assert!(m.curve("H1").is_none() && m.curve("C1").is_some_and(|c| c.kind == CurveType::Pump));
    assert_eq!(m.pump("U1").unwrap().head_curve, "Booster");
    let points: Vec<_> = m.curve("Booster").unwrap().points.iter().map(|p| (p.x, p.y)).collect();
    assert_eq!(points, [(0.0, 50.0), (20.0, 41.0), (40.0, 15.0)]);
    assert_eq!(m.curves.len(), 5);
}

/// The two numbers shown for a place in the chart of a dialog; `at` goes from 0 to 1.
fn value_at(w: &mut Window, at: f32) -> Option<[f64; 2]> {
    use egui_kittest::kittest::NodeT;
    let rect = w.get_by_label_contains("Chart of").rect();
    w.hover_at(egui::pos2(rect.left() + rect.width() * at, rect.center().y));
    w.run_steps(2);
    let text = w.query_all_by_label_contains("\n").find_map(|n| n.accesskit_node().value())?;
    let mut lines = text.lines().map(|l| l.split([':', ' ']).find_map(|t| t.parse().ok()));
    Some([lines.next()??, lines.next()??])
}

#[test]
fn charts_name_the_value_under_the_pointer() {
    let mut w = open(EPANET);
    start(&mut w, Command::Curves);
    paste(&mut w, "Flow\tHead\n0\t50\n20\t42\n40\t15");
    // EPANET puts head = 50 - a flow^c through three points.
    let c = (35.0_f64 / 8.0).log2();
    let read: Vec<_> = (0..50).filter_map(|i| value_at(&mut w, i as f32 / 50.0)).collect();
    assert!(read.len() > 30, "{}", read.len());
    for v in &read {
        assert!((v[1] - (50.0 - 8.0 * (v[0] / 20.0).powf(c))).abs() < 0.05, "{v:?}");
    }
    assert!(read[0][0] < 1.0 && read.last().unwrap()[0] > 45.0, "the whole curve can be read");
    shot(&mut w, "curves-value");
    drop(w);

    let mut w = open(SWMM);
    start(&mut w, Command::TimeSeries);
    paste(&mut w, "0:00\t5\n0:30\t18\n1:00\t0");
    let read: Vec<_> = (0..50).filter_map(|i| value_at(&mut w, i as f32 / 50.0)).collect();
    assert!(read.len() > 30, "{}", read.len());
    // Rain is constant from one entry to the next.
    for [hour, rain] in read {
        assert!(if hour < 0.5 { rain == 5.0 } else { [18.0, 0.0].contains(&rain) || hour == 0.5 }, "{hour} {rain}");
    }
    shot(&mut w, "series-value");
}

#[test]
fn a_curve_opens_from_the_inspector() {
    let mut w = open(EPANET);
    crate::properties::tests::select(&mut w, &Element::new(Kind::Tank, "T1"));
    choose(&mut w, "Volume curve", 0, "T9");
    press(&mut w, "Edit curve T9");
    assert!(is_open(&w));
    assert_eq!(w.query_all_by_label("Volume, m³, row 2").count(), 1);
}

#[test]
fn patterns_are_edited() {
    let mut w = open(EPANET);
    start(&mut w, Command::Patterns);
    type_into(&mut w, "ID", 0, "Homes");
    type_into(&mut w, "Factor at 1:00", 0, "2.2");
    type_into(&mut w, "New factor", 0, "0");
    press(&mut w, "Set average to 1");
    type_into(&mut w, "Multiply by", 0, "2");
    press(&mut w, "Multiply");
    press(&mut w, "Apply");
    let m = epanet(&w);
    let factors = &m.pattern("Homes").unwrap().multipliers;
    assert_eq!(factors.as_slice(), [2.0, 4.4, 1.6, 0.0]);
    assert_eq!((&*m.hydraulics.default_pattern, &*m.junction("J1").unwrap().demands[0].pattern), ("Homes", "Homes"));
    drop(w);

    let mut w = sample("EPANET showcase", Scheme::Night, false);
    start(&mut w, Command::Patterns);
    shot(&mut w, "patterns-night");
    drop(w);

    let mut w = open(SWMM);
    start(&mut w, Command::Patterns);
    shot(&mut w, "patterns-swmm");
    type_into(&mut w, "Factor at 1:00", 0, "0.5");
    paste(&mut w, "1\n2");
    assert!(w.query_all_by_label_contains("needs 24 factors").count() == 1);
    press(&mut w, "Apply");
    let list = crate::properties::sections::patterns(&swmm(&w)).unwrap();
    assert_eq!((list.len(), list[0].factors[1], list[0].factors[6]), (2, 0.5, 2.0));
}

#[test]
fn bars_follow_the_pointer() {
    let mut w = open(EPANET);
    start(&mut w, Command::Patterns);
    let rect = w.get_by_label("Bars of the factors").rect();
    let at = |x: f32, y: f32| rect.min + egui::vec2(40.0 + (rect.width() - 44.0) * x, 8.0 + (rect.height() - 28.0) * y);
    w.drag_at(at(0.1, 0.25));
    w.run_steps(2);
    w.hover_at(at(0.9, 0.25));
    w.run_steps(2);
    w.drop_at(at(0.9, 0.25));
    w.run_steps(3);
    press(&mut w, "Apply");
    let f = epanet(&w).pattern("P1").unwrap().multipliers.clone();
    assert!(f.iter().all(|v| (v - f[0]).abs() < 0.02), "all bars were passed at the same height: {f:?}");
    assert_ne!(f[0], 1.0);
}

const EDITORS: [Command; 9] = [
    Command::Options, Command::Defaults, Command::Coordinates, Command::Curves, Command::Patterns, Command::TimeSeries,
    Command::Controls, Command::Query, Command::Summary,
];

#[test]
fn showcases_open_every_editor() {
    for (name, scheme) in [("EPANET showcase", Scheme::Night), ("SWMM showcase", Scheme::Day)] {
        let mut w = sample(name, scheme, false);
        for c in EDITORS.into_iter().filter(|c| c.is_enabled(&w.state().state)).collect::<Vec<_>>() {
            start(&mut w, c);
            shot(&mut w, &format!("edit-{c:?}-{}", scheme.name()));
            w.key_press(Key::Escape);
            w.run_steps(3);
            assert!(!is_open(&w), "{c:?}");
        }
        assert_eq!(w.state().state.doc.undo_label(), None, "{name}: looking changes nothing");
    }
}

fn select_all(w: &mut Window, kinds: &[Kind]) {
    let doc = &mut w.state_mut().state.doc;
    doc.selection = kinds.iter().flat_map(|k| crate::panels::browser::ids(doc, *k).into_iter().map(|(id, _)| Element::new(*k, id))).collect();
    w.run_steps(3);
}

#[test]
fn a_property_of_all_selected_elements_is_changed() {
    let mut w = open(EPANET);
    let before = epanet(&w);
    select_all(&mut w, &[Kind::Junction, Kind::Pipe]);
    start(&mut w, Command::GroupEdit);
    choose(&mut w, "Elements", 0, &format!("{} pipes", before.pipes.len()));
    choose(&mut w, "Property", 0, "Inner diameter");
    press(&mut w, "Multiply by");
    assert!(!enabled(&w, "Apply"));
    type_into(&mut w, "Factor", 0, "-1");
    assert!(!enabled(&w, "Apply") && w.query_all_by_label_contains("greater than 0").count() == 1);
    shot(&mut w, "group-refused");
    type_into(&mut w, "Factor", 0, "1.5");
    shot(&mut w, "group-multiply");
    press(&mut w, "Apply");
    let m = epanet(&w);
    assert!(before.pipes.iter().zip(&m.pipes).all(|(a, b)| b.diameter == a.diameter * 1.5 && a.length == b.length));
    let doc = &mut w.state_mut().state.doc;
    assert_eq!(doc.undo_label().map(String::from), Some(format!("Inner diameter of {} pipes", before.pipes.len())));
    doc.undo();
    assert_eq!(**doc.epanet().unwrap(), before);

    // Texts have a list of values. The selection can change while the window is open.
    start(&mut w, Command::GroupEdit);
    choose(&mut w, "Elements", 0, &format!("{} junctions", before.junctions.len()));
    choose(&mut w, "Property", 0, "Demand pattern");
    choose(&mut w, "New value", 0, "P2");
    let doc = &mut w.state_mut().state.doc;
    doc.selection.retain(|e| e.id != "J1" || e.kind != Kind::Junction);
    w.run_steps(3);
    press(&mut w, "Apply");
    let m = epanet(&w);
    assert_eq!(m.junction("J1"), before.junction("J1"));
    assert!(m.junctions.iter().filter(|j| j.id != "J1").flat_map(|j| &j.demands).all(|d| d.pattern == "P2"));
}

#[test]
fn elements_are_found_by_data_and_results() {
    let mut w = open(EPANET);
    start(&mut w, Command::Query);
    choose(&mut w, "Property", 0, "Inner diameter");
    type_into(&mut w, "Value", 0, "150");
    let small: Vec<String> = epanet(&w).pipes.iter().filter(|p| p.diameter < 150.0).map(|p| p.id.clone()).collect();
    let total = epanet(&w).pipes.len();
    assert!(!small.is_empty() && small.len() < total);
    let found = |w: &Window, text: &str| w.query_all_by_label(text).count() == 1;
    assert!(found(&w, &format!("{} of {total} pipes", small.len())));
    press(&mut w, "Select");
    let selected: Vec<String> = w.state().state.doc.selection.iter().map(|e| e.id.clone()).collect();
    assert_eq!(selected, small);
    // A second condition narrows it down.
    press(&mut w, "Add a condition");
    choose(&mut w, "Property", 1, "Status");
    choose(&mut w, "Comparison", 1, "is not");
    shot(&mut w, "query-two");
    press(&mut w, "Remove condition 2");
    drop(w);

    let mut w = sample("EPANET showcase", Scheme::Day, true);
    start(&mut w, Command::Query);
    choose(&mut w, "Look for", 0, "Junctions");
    choose(&mut w, "Property", 0, "Pressure (result)");
    choose(&mut w, "Comparison", 0, "more than");
    type_into(&mut w, "Value", 0, "0");
    press(&mut w, "At any time");
    shot(&mut w, "query-pressure");
    let doc = &w.state().state.doc;
    let r = doc.epanet_results().unwrap();
    let ever = |id: &str| (0..r.periods()).any(|p| r.node_value(id, NodeParameter::Pressure, p).unwrap() > 0.0);
    let n = doc.epanet().unwrap().junctions.iter().filter(|j| ever(&j.id)).count();
    assert!(found(&w, &format!("{n} of 12 junctions")));
    press(&mut w, "Select and zoom");
    assert_eq!(w.state().state.doc.selection.len(), n);
    drop(w);

    let mut w = sample("SWMM showcase", Scheme::Night, true);
    start(&mut w, Command::Query);
    choose(&mut w, "Property", 0, "Velocity (result)");
    choose(&mut w, "Comparison", 0, "between");
    type_into(&mut w, "Upper value", 0, "2");
    shot(&mut w, "query-swmm");
    press(&mut w, "Select");
    start(&mut w, Command::GroupEdit);
    shot(&mut w, "group-swmm");
}

#[test]
fn new_elements_get_the_defaults() {
    let mut w = open(EPANET);
    start(&mut w, Command::Defaults);
    type_into(&mut w, "Pipes", 0, "Main-");
    type_into(&mut w, "Inner diameter", 0, "225");
    type_into(&mut w, "Junctions", 0, "a b");
    assert_eq!(w.query_all_by_label_contains("Main-1").count(), 1, "the next IDs are shown");
    shot(&mut w, "defaults-epanet");
    press(&mut w, "Apply");
    let s = &mut w.state_mut().state;
    assert_eq!((&*s.doc.epanet().unwrap().defaults.junction_prefix, s.doc.undo_label()), ("J", Some("Defaults for new elements")));
    crate::edit::add_link(s, Kind::Pipe, "J1", "J2");
    let m = epanet(&w);
    assert_eq!(m.pipe("Main-1").unwrap().diameter, 225.0);
    let again = Document::from_bytes(uyuflow_core::epanet::inp::write(&m).as_bytes()).unwrap();
    assert_eq!(again.epanet().unwrap().defaults, m.defaults, "saved with the project");
    drop(w);

    let mut w = open(SWMM);
    start(&mut w, Command::Defaults);
    type_into(&mut w, "Manholes", 0, "N");
    type_into(&mut w, "Count in steps of", 0, "10");
    type_into(&mut w, "Depth", 0, "3");
    shot(&mut w, "defaults-swmm");
    press(&mut w, "Apply");
    let s = &mut w.state_mut().state;
    for _ in 0..2 {
        crate::edit::add_node(s, Kind::Manhole, uyuflow_core::geometry::Point2::new(5.0, 5.0));
    }
    assert!(["N1", "N11"].iter().all(|id| swmm(&w).junctions.iter().any(|n| n.id == *id && n.max_depth == 3.0)));
}

#[test]
fn coordinates_are_stated_converted_and_moved() {
    use uyuflow_core::geo::crs::Crs;
    let mut w = open(EPANET);
    w.state_mut().state.doc.edit_epanet("To metres", |m| {
        m.junctions.iter_mut().for_each(|n| (n.x, n.y) = (n.x + 480_000.0, n.y + 4_410_000.0));
        m.reservoirs.iter_mut().for_each(|n| (n.x, n.y) = (n.x + 480_000.0, n.y + 4_410_000.0));
        m.tanks.iter_mut().for_each(|n| (n.x, n.y) = (n.x + 480_000.0, n.y + 4_410_000.0));
        m.labels.clear();
        m.pipes.iter_mut().for_each(|p| p.vertices.clear());
    });
    let before = epanet(&w);
    start(&mut w, Command::Coordinates);
    shot(&mut w, "coordinates-start");
    assert_eq!(w.query_all_by_label_contains("do not tell the zone").count(), 1);
    tab(&mut w, "Convert");
    assert!(egui_kittest::kittest::NodeT::accesskit_node(&button(&w, "Convert")).is_disabled(), "the present system is not stated");
    tab(&mut w, "System");
    type_into(&mut w, "EPSG code", 0, "EPSG:9999");
    assert!(!enabled(&w, "Apply"), "an unknown code changes nothing");
    type_into(&mut w, "EPSG code", 0, "EPSG:32636");
    shot(&mut w, "coordinates-state");
    press(&mut w, "Apply");
    assert_eq!(epanet(&w).settings.crs, Some(Crs::Utm { zone: 36, north: true }));
    assert_eq!(epanet(&w).junctions, before.junctions, "stating the system moves nothing");

    start(&mut w, Command::Coordinates);
    tab(&mut w, "Convert");
    shot(&mut w, "coordinates-convert");
    button(&w, "Convert").click();
    w.run_steps(4);
    let m = epanet(&w);
    assert_eq!(m.settings.crs, Some(Crs::Wgs84));
    assert!((39.0..40.5).contains(&m.junctions[0].y) && (32.0..34.0).contains(&m.junctions[0].x));
    assert_eq!(w.state().state.doc.undo_label(), Some("Convert coordinates"));
    w.state_mut().state.doc.undo();
    w.run_steps(3);

    start(&mut w, Command::Coordinates);
    press(&mut w, "Move, scale, turn");
    type_into(&mut w, "Move by, x", 0, "100");
    type_into(&mut w, "Scale by", 0, "2");
    press(&mut w, "Set all lengths to the new map lengths");
    shot(&mut w, "coordinates-move");
    button(&w, "Move").click();
    w.run_steps(4);
    let m = epanet(&w);
    let line = m.polyline(&m.pipes[1].id);
    assert!((m.pipes[1].length - uyuflow_core::geometry::polyline_length(&line)).abs() < 0.02);
    w.state_mut().state.doc.undo();
    assert_eq!(epanet(&w).pipes, before.pipes, "one step for positions and lengths");
}

#[test]
fn time_series_are_edited_and_pasted() {
    let mut w = open(SWMM);
    start(&mut w, Command::TimeSeries);
    shot(&mut w, "series-rain");
    let id = swmm(&w).time_series[0].id.clone();
    type_into(&mut w, "Time, row 2", 0, "0:00");
    shot(&mut w, "series-wrong");
    assert!(!enabled(&w, "Apply"), "the times have to rise");
    paste(&mut w, "0:00\t5\n0:05\t18\n0:10\t0");
    type_into(&mut w, "Value, row 2", 0, "20");
    type_into(&mut w, "Time, new row", 0, "0:15");
    type_into(&mut w, "Value, new row", 0, "1");
    type_into(&mut w, "ID", 0, "Shower");
    shot(&mut w, "series-pasted");
    press(&mut w, "Apply");
    let m = swmm(&w);
    let t = m.time_series.iter().find(|t| t.id == "Shower").unwrap();
    assert_eq!(t.entries.iter().map(|e| (&*e.time, e.value)).collect::<Vec<_>>(), [("0:00", 5.0), ("0:05", 20.0), ("0:10", 0.0), ("0:15", 1.0)]);
    let still = |s: &RainSource| matches!(s, RainSource::TimeSeries(t) if t.eq_ignore_ascii_case(&id));
    assert!(!m.rain_gages.iter().any(|g| still(&g.source)), "the gage follows the new name");
}

/// Buttons can have the name of a tab, so tabs are found by their role.
fn tab(w: &mut Window, label: &str) {
    w.get_by_role_and_label(egui::accesskit::Role::Tab, label).click();
    w.run_steps(4);
}

fn button<'a>(w: &'a Window, label: &'a str) -> egui_kittest::Node<'a> {
    w.get_by_role_and_label(egui::accesskit::Role::Button, label)
}

/// Types at the end of the text of a page.
fn write(w: &mut Window, page: &str, text: &str) {
    w.get_by_role_and_label(egui::accesskit::Role::MultilineTextInput, page).focus();
    w.run_steps(2);
    let end = egui::Modifiers { ctrl: true, command: true, ..Default::default() };
    w.key_press_modifiers(end, egui::Key::End);
    w.event(egui::Event::Text(text.to_owned()));
    w.run_steps(4);
}

#[test]
fn controls_are_checked_and_completed_while_typing() {
    let mut w = open(EPANET);
    start(&mut w, Command::Controls);
    shot(&mut w, "controls-empty");
    let (pump, tank) = (epanet(&w).pumps[0].id.clone(), epanet(&w).tanks[0].id.clone());
    press(&mut w, "Add an example");
    press(&mut w, "Close when a level or pressure is high");
    write(&mut w, "Simple controls", &format!("LINK {pump} OP"));
    w.key_press(egui::Key::Tab);
    w.run_steps(4);
    shot(&mut w, "controls-typing");
    assert!(!enabled(&w, "Apply"), "the line is not complete");
    write(&mut w, "Simple controls", &format!("IF NODE {tank} BELOW 1.5"));
    assert!(w.query_all_by_label_contains(&format!("Pump {pump} starts when the level in {tank} falls below 1.5")).count() > 0);
    press(&mut w, "Rules");
    press(&mut w, "Add an example");
    press(&mut w, "Pump only at night");
    write(&mut w, "Rules", "IF NOTHING");
    shot(&mut w, "controls-mistake");
    assert!(!enabled(&w, "Apply"));
    (0..10).for_each(|_| w.key_press(egui::Key::Backspace));
    w.run_steps(4);
    press(&mut w, "Apply");
    let m = epanet(&w);
    assert_eq!((m.controls.last().unwrap().as_str(), m.rules.last().unwrap().lines.len()), (&*format!("LINK {pump} OPEN IF NODE {tank} BELOW 1.5"), 5));
    assert!(uyuflow_core::epanet::engine::EpanetEngine::run(&m).is_ok());
    w.state_mut().state.doc.undo();
    assert_eq!((epanet(&w).controls.len() + 2, epanet(&w).rules.len() + 1), (m.controls.len(), m.rules.len()), "one step");
}

#[test]
fn rules_of_swmm_are_edited() {
    let mut w = open(SWMM);
    start(&mut w, Command::Controls);
    press(&mut w, "Add an example");
    press(&mut w, "Pump by the depth of a node");
    shot(&mut w, "controls-swmm");
    press(&mut w, "Apply");
    let m = swmm(&w);
    assert!(m.extra_sections.iter().any(|(n, l)| n == "CONTROLS" && l.iter().any(|l| l.starts_with("THEN PUMP"))));
    assert!(uyuflow_core::swmm::engine::SwmmEngine::run(&m).is_ok());
}

#[test]
fn the_summary_shows_totals_and_keeps_the_notes() {
    for text in [EPANET, SWMM] {
        let mut w = open(text);
        start(&mut w, Command::Summary);
        let name = if text == EPANET { "summary-epanet" } else { "summary-swmm" };
        shot(&mut w, name);
        write(&mut w, "Title and notes", "\n[draft]");
        assert!(!enabled(&w, "Apply"));
        w.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        w.event(egui::Event::Text("West side\n\nChecked by the city".into()));
        w.run_steps(3);
        press(&mut w, "Apply");
        let title = if text == EPANET { epanet(&w).title } else { swmm(&w).title };
        assert_eq!(title, ["West side", "Checked by the city"]);
        w.state_mut().state.doc.undo();
        assert_ne!(if text == EPANET { epanet(&w).title } else { swmm(&w).title }, title);
    }
}

#[test]
fn the_list_has_a_menu_for_its_elements() {
    let mut w = open(EPANET);
    let (first, second) = (epanet(&w).junctions[0].id.clone(), epanet(&w).junctions[1].id.clone());
    w.state_mut().state.show_browser = true;
    w.run_steps(3);
    let row = |w: &Window, id: &str| w.query_all_by_role_and_label(egui::accesskit::Role::Button, id).next().map(|n| n.click_secondary());
    assert!(row(&w, &first).is_some());
    w.run_steps(4);
    assert_eq!(w.state().state.doc.single_selection().map(|e| e.id.clone()), Some(first));
    shot(&mut w, "browser-menu");
    press(&mut w, "Delete");
    assert_eq!(epanet(&w).junctions[0].id, second);
    w.state_mut().state.doc.undo();
    w.run_steps(3);
    w.query_all_by_label("Junctions").next().unwrap().click_secondary();
    w.run_steps(4);
    press(&mut w, "Select all junctions");
    assert_eq!(w.state().state.doc.selection.len(), epanet(&w).junctions.len());
}

/// Large controls and text on a small screen.
#[test]
fn editors_fit_a_touch_screen() {
    let theme = Theme { scheme: Scheme::Bright, density: Density::Touch };
    for (name, ui_scale) in [("EPANET showcase", 1.0), ("SWMM showcase", 2.0)] {
        let mut w = window(Prefs { theme, ui_scale, ..Prefs::default() }, [1500.0, 940.0]);
        let bytes = SAMPLES.iter().find(|s| s.0 == name).unwrap().3;
        w.state_mut().state.set_document(Document::from_bytes(bytes).unwrap());
        w.run_steps(3);
        for c in EDITORS.into_iter().filter(|c| c.is_enabled(&w.state().state)).collect::<Vec<_>>() {
            start(&mut w, c);
            shot(&mut w, &format!("touch-{c:?}-{ui_scale}"));
            w.key_press(Key::Escape);
            w.run_steps(3);
            assert!(!is_open(&w), "{c:?}");
        }
        let link = if w.state().state.doc.is_epanet() { Kind::Pump } else { Kind::Conduit };
        let id = crate::panels::browser::ids(&w.state().state.doc, link)[0].0.clone();
        w.state_mut().state.doc.select_only(Element::new(link, id));
        w.run_steps(4);
        shot(&mut w, &format!("touch-properties-{ui_scale}"));
    }
}
