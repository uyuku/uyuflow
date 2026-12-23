//! Result views, driven like a user would.

use egui::{Event, Modifiers, PointerButton, Pos2, Role, pos2, vec2};
use egui_kittest::kittest::Queryable;
use openbridge_egui::{Scheme, Theme};
use uyuflow_core::epanet::engine::EpanetEngine;
use uyuflow_core::epanet::model::{EpanetModel, HeadlossFormula, Junction, Pipe, Reservoir};
use uyuflow_core::geometry::Point2;
use uyuflow_core::swmm::engine::SwmmEngine;
use uyuflow_core::units::FlowUnit;

use crate::dialogs::samples::SAMPLES;
use crate::document::{Document, Model, Results};
use crate::element::{Element, Kind};
use crate::prefs::Prefs;
use crate::results::chart::ChartView;
use crate::state::BottomTab;
use crate::ui_tests::{Window, click_at, sample, shot};

/// A sample with its results, without a window.
pub fn simulated(name: &str) -> Document {
    let bytes = SAMPLES.iter().find(|s| s.0 == name).unwrap().3;
    let mut doc = Document::from_bytes(bytes).unwrap();
    let model = doc.model().clone();
    let results = match &model {
        Model::Epanet(m) => Results::Epanet(EpanetEngine::run(m).unwrap().into()),
        Model::Swmm(m) => Results::Swmm(SwmmEngine::run(m).unwrap().into()),
    };
    doc.set_results(results, model);
    doc
}

/// A looped network of 5000 junctions with 200 periods.
pub fn large() -> Document {
    let mut m = EpanetModel::new_project(FlowUnit::Lps, HeadlossFormula::HazenWilliams);
    let (rows, columns) = (50, 100);
    let id = |r: usize, c: usize| format!("J{}", r * columns + c);
    let mut pipe = |from: String, to: String| {
        let id = format!("P{}", m.pipes.len());
        m.pipes.push(Pipe { id, start: from, end: to, length: 100.0, diameter: 400.0, roughness: 130.0, ..Default::default() });
    };
    for r in 0..rows {
        for c in 0..columns {
            if c > 0 {
                pipe(id(r, c - 1), id(r, c));
            }
            if r > 0 && c % 10 == 0 {
                pipe(id(r - 1, c), id(r, c));
            }
        }
    }
    pipe("R".into(), id(0, 0));
    let at = |r: usize, c: usize| Point2::new(c as f64 * 100.0, r as f64 * 100.0);
    let junction = |i: usize| Junction::new(format!("J{i}"), at(i / columns, i % columns), 10.0).with_demand(0.01);
    m.junctions = (0..rows * columns).map(junction).collect();
    m.reservoirs.push(Reservoir::new("R", Point2::new(-100.0, 0.0), 80.0));
    m.times.duration = 199 * 3600;
    let model = Model::Epanet(m.into());
    let mut doc = Document::new(model.clone());
    doc.set_results(Results::Epanet(EpanetEngine::run(doc.epanet().unwrap()).unwrap().into()), model);
    assert_eq!(doc.results().unwrap().periods(), 200);
    doc
}

/// Checks that an exported drawing can be shown, and keeps it for people to look at.
pub fn save_picture(name: &str, svg: &str) {
    let png = crate::vector::png(svg, 1.0).unwrap();
    if let Some(dir) = std::env::var_os("UYUFLOW_SHOTS") {
        std::fs::write(std::path::Path::new(&dir).join(format!("{name}.png")), png).unwrap();
    }
}

fn double_size() -> Prefs {
    let theme = Theme { scheme: Scheme::Bright, ..Default::default() };
    Prefs { ui_scale: 2.0, theme, ..Default::default() }
}

/// A simulated sample with elements selected and one of the result views open.
fn open(name: &str, scheme: Scheme, tab: BottomTab, selection: &[(Kind, &str)]) -> Window {
    let mut w = sample(name, scheme, true);
    let s = &mut w.state_mut().state;
    s.doc.selection = selection.iter().map(|(k, id)| Element::new(*k, *id)).collect();
    (s.show_bottom, s.bottom_tab) = (true, tab);
    w.run_steps(4);
    w
}

fn drag(w: &mut Window, from: Pos2, to: Pos2) {
    w.event(Event::PointerMoved(from));
    w.step();
    let button = |pressed, pos| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    w.event(button(true, from));
    w.step();
    for i in 1..=5 {
        w.event(Event::PointerMoved(from + (to - from) * (i as f32 / 5.0)));
        w.step();
    }
    w.event(button(false, to));
    w.run_steps(20);
}

/// Pulls the upper edge of the results panel until the panel is `height` high.
fn resize(w: &mut Window, height: f32) {
    let tab = w.get_by_role_and_label(Role::Tab, "Report").rect();
    let edge = pos2(tab.right() + 100.0, w.state().state.view.rect.bottom() + 2.0);
    let bottom = w.get_by_label("Next period").rect().top() - 8.0;
    drag(w, edge, pos2(edge.x, bottom - height));
}

#[test]
fn chart_follows_the_selection() {
    let selected = [(Kind::Junction, "J3"), (Kind::Junction, "J8"), (Kind::Pipe, "P2")];
    let mut w = open("EPANET showcase", Scheme::Day, BottomTab::Chart, &selected);
    shot(&mut w, "chart-day");
    resize(&mut w, 560.0);
    shot(&mut w, "chart-day-large");
    let plot = w.get_by_label_contains("Chart of").rect();
    // Three hours into the 24 hours shown.
    click_at(&mut w, pos2(plot.left() + 60.0, plot.center().y));
    shot(&mut w, "chart-day-pointed");
    assert!(w.state().state.doc.period < 4, "{}", w.state().state.doc.period);
    drag(&mut w, plot.center(), plot.center() + vec2(40.0, 0.0));
    assert!((9..=16).contains(&w.state().state.doc.period), "{}", w.state().state.doc.period);
}

#[test]
fn chart_looks_right_everywhere() {
    let nodes = [(Kind::Manhole, "MH3"), (Kind::Manhole, "MH4"), (Kind::Storage, "ST_BASIN"), (Kind::Conduit, "C4"), (Kind::Conduit, "C5")];
    let mut w = open("SWMM showcase", Scheme::Night, BottomTab::Chart, &nodes);
    shot(&mut w, "chart-night");
    resize(&mut w, 150.0);
    shot(&mut w, "chart-night-small");
    resize(&mut w, 600.0);
    w.get_by_label("Elapsed").click();
    w.run_steps(3);
    shot(&mut w, "chart-night-large");
    w.get_by_role(Role::ComboBox).click();
    w.run_steps(3);
    w.get_by_label("System").click();
    w.run_steps(3);
    shot(&mut w, "chart-night-system");
    drop(w);

    let mut w = open("Net3", Scheme::Bright, BottomTab::Chart, &[(Kind::Tank, "1"), (Kind::Pump, "10"), (Kind::Pump, "335")]);
    w.state_mut().state.prefs = double_size();
    w.run_steps(6);
    shot(&mut w, "chart-bright-200");
}

#[test]
fn table_and_map_share_the_selection() {
    let mut w = open("EPANET showcase", Scheme::Day, BottomTab::Table, &[(Kind::Junction, "J8")]);
    shot(&mut w, "table-day");
    resize(&mut w, 520.0);
    shot(&mut w, "table-day-large");
    let row = w.get_all_by_label("J5").map(|n| n.rect()).max_by(|a, b| a.left().total_cmp(&b.left())).unwrap();
    click_at(&mut w, row.center());
    assert_eq!(w.state().state.doc.single_selection(), Some(&Element::new(Kind::Junction, "J5")));
    w.get_by_label("Sort by Pressure").click();
    w.run_steps(4);
    shot(&mut w, "table-day-sorted");
    drop(w);

    let mut w = open("SWMM showcase", Scheme::Night, BottomTab::Table, &[(Kind::Conduit, "C2")]);
    w.state_mut().state.doc.period = 7;
    w.run_steps(3);
    shot(&mut w, "table-night");
    for (mode, name) in [("Over the run", "statistics"), ("One element", "element"), ("Balance", "balance")] {
        choose(&mut w, mode);
        shot(&mut w, &format!("table-night-{name}"));
    }
}

#[test]
fn profile_of_a_sewer() {
    let mut w = open("SWMM showcase", Scheme::Day, BottomTab::Profile, &[(Kind::Manhole, "MH1")]);
    shot(&mut w, "profile-start");
    w.get_by_label("Use the selection").click();
    w.state_mut().state.doc.period = 6;
    w.run_steps(4);
    assert!(w.state().state.highlight.as_ref().is_some_and(|h| h.links.contains("C2")));
    shot(&mut w, "profile-day");
    resize(&mut w, 600.0);
    let plot = w.get_by_role_and_label(Role::Image, "Profile MH1 – OUT1").rect();
    w.event(Event::PointerMoved(pos2(plot.left() + plot.width() * 0.45, plot.top() + 120.0)));
    w.run_steps(4);
    shot(&mut w, "profile-day-large");
    click_at(&mut w, pos2(plot.left() + plot.width() * 0.45, plot.top() + 120.0));
    assert!(w.state().state.doc.single_selection().is_some_and(|e| e.kind == Kind::Conduit));
    resize(&mut w, 170.0);
    shot(&mut w, "profile-day-small");
}

#[test]
fn profile_between_two_picked_nodes() {
    let mut w = open("EPANET showcase", Scheme::Night, BottomTab::Profile, &[]);
    w.get_by_label("Pick two nodes").click();
    w.run_steps(3);
    shot(&mut w, "profile-pick");
    for (kind, id) in [(Kind::Reservoir, "R_WTP"), (Kind::Junction, "J8")] {
        let pick = w.state_mut().state.pick.as_mut().unwrap();
        assert!((pick.accepts)(kind));
        pick.result = Some(Element::new(kind, id));
        w.run_steps(3);
    }
    assert!(w.state().state.pick.is_none());
    shot(&mut w, "profile-night");
    resize(&mut w, 620.0);
    w.get_by_label("Show").click();
    w.run_steps(3);
    shot(&mut w, "profile-night-menu");
    w.key_press(egui::Key::Escape);
    w.run_steps(3);
    w.get_by_label("Tracks").click();
    w.run_steps(3);
    for track in ["Flow", "Velocity", "Pressure"] {
        w.get_all_by_role_and_label(Role::CheckBox, track).next().unwrap().click();
        w.run_steps(2);
    }
    w.key_press(egui::Key::Escape);
    w.run_steps(3);
    shot(&mut w, "profile-night-large");
}

#[test]
fn profile_at_double_size() {
    let mut w = open("SWMM showcase", Scheme::Bright, BottomTab::Profile, &[(Kind::Storage, "ST_BASIN")]);
    w.get_by_label("Use the selection").click();
    w.run_steps(3);
    w.state_mut().state.prefs = double_size();
    w.run_steps(6);
    shot(&mut w, "profile-bright-200");
}

/// Opens the first choice of the lower panel. The property fields to its right have choices too.
fn open_choice(w: &mut Window) {
    let left = |n: &egui_kittest::Node<'_>| n.rect().left();
    w.get_all_by_role(Role::ComboBox).min_by(|a, b| left(a).total_cmp(&left(b))).unwrap().click();
}

/// Chooses another view of the chart panel.
fn choose(w: &mut Window, view: &str) {
    open_choice(w);
    w.run_steps(3);
    // The properties to the right may have a heading of the same name.
    let left = |n: &egui_kittest::Node<'_>| n.rect().left();
    w.get_all_by_label(view).min_by(|a, b| left(a).total_cmp(&left(b))).unwrap().click();
    w.run_steps(4);
}

#[test]
fn other_plots_of_a_supply_network() {
    let mut w = open("Net1", Scheme::Day, BottomTab::Chart, &[(Kind::Pump, "9")]);
    w.state_mut().state.doc.period = 2;
    choose(&mut w, "Pump curve");
    for _ in 0..200 {
        if w.query_by_label_contains("The curve of the network is").is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        w.step();
    }
    assert!(w.query_by_label_contains("The curve of the network is").is_some());
    shot(&mut w, "pump-day");
    choose(&mut w, "Energy");
    shot(&mut w, "energy-day");
    choose(&mut w, "Distribution");
    shot(&mut w, "distribution-day");
    drop(w);

    let mut w = open("SWMM showcase", Scheme::Dusk, BottomTab::Chart, &[]);
    w.state_mut().state.doc.period = 6;
    choose(&mut w, "Distribution");
    resize(&mut w, 420.0);
    shot(&mut w, "distribution-dusk");
    w.state_mut().state.bottom_tab = BottomTab::Report;
    w.run_steps(3);
    w.get_by_label("Go to").click();
    w.run_steps(3);
    w.get_by_label("Runoff Quantity Continuity").click();
    w.run_steps(4);
    shot(&mut w, "report-dusk");
}

#[test]
fn large_results_are_summarised_quickly() {
    let mut doc = large();
    let clock = std::time::Instant::now();
    let mut chart = ChartView::default();
    chart.summarise(&doc);
    let system = clock.elapsed();
    for p in 0..20 {
        doc.period = p;
        chart.summarise(&doc);
    }
    println!("System plots and 20 distributions, 5000 elements, 200 periods: {system:?} {:?}", clock.elapsed());
    assert!(clock.elapsed().as_secs() < 10);
}
