//! Window tests of the review, tracing, fire flow and resilience.

use egui_kittest::kittest::Queryable;
use openbridge_egui::Scheme;

use crate::command::Command;
use crate::dialogs::resilience::Resilience;
use crate::element::{Element, Kind};
use crate::ui_tests::{Window, click_at, sample, shot};

fn until(w: &mut Window, text: &str) {
    for _ in 0..1500 {
        w.step();
        if w.query_all_by_label_contains(text).count() > 0 {
            w.run_steps(3);
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("{text} did not appear");
}

fn open(w: &mut Window, c: Command) {
    w.state_mut().state.send(c);
    w.run_steps(3);
}

#[test]
fn findings_lead_to_the_map_and_are_corrected() {
    for (name, scheme) in [("Net3", Scheme::Day), ("SWMM showcase", Scheme::Night)] {
        let mut w = sample(name, scheme, true);
        open(&mut w, Command::Review);
        until(&mut w, "Errors:");
        shot(&mut w, &format!("review-{}", scheme.name()));
    }
    let mut w = sample("Net1", Scheme::Bright, false);
    // A pipe drawn twice between the same nodes, and one whose length is far off.
    w.state_mut().state.doc.edit_epanet("Test", |m| {
        let mut twin = m.pipes[2].clone();
        twin.id = "TWIN".into();
        m.pipes.push(twin);
        m.junctions[3].id = "11".into();
    });
    open(&mut w, Command::Review);
    until(&mut w, "Errors:");
    shot(&mut w, "review-errors");
    w.get_all_by_label("Show all").next().into_iter().for_each(|n| n.click());
    w.run_steps(3);
    assert!(w.query_all_by_label_contains("ID used twice").count() > 0);
}

#[test]
fn tracing_follows_the_flow() {
    let mut w = sample("Net3", Scheme::Day, true);
    w.state_mut().state.doc.select_only(Element::new(Kind::Junction, "123"));
    open(&mut w, Command::TraceUpstream);
    let up = w.state().state.highlight.clone().unwrap();
    assert!(up.title.starts_with("Upstream of 123") && up.title.contains("by the flows at"), "{}", up.title);
    shot(&mut w, "trace-upstream");
    open(&mut w, Command::TraceDownstream);
    let down = w.state().state.highlight.clone().unwrap();
    assert!(up.nodes.contains("123") && down.nodes.contains("123") && up.nodes != down.nodes);
    // Without results the drawing decides, and the text says so.
    let mut w2 = {
        drop(w);
        sample("Net1", Scheme::Day, false)
    };
    w2.state_mut().state.doc.select_only(Element::new(Kind::Pipe, "11"));
    open(&mut w2, Command::TraceDownstream);
    assert!(w2.state().state.highlight.as_ref().unwrap().title.contains("direction the links were drawn"));
}

#[test]
fn fire_flow_of_all_junctions() {
    let mut w = sample("Net1", Scheme::Day, false);
    open(&mut w, Command::FireFlow);
    shot(&mut w, "fire-form");
    let missing = w.query_by_label("Run test").is_some_and(|b| egui_kittest::kittest::NodeT::accesskit_node(&b).is_disabled());
    if missing {
        // The standard has no value for this project: the engineer must decide.
        w.state_mut().state.doc.edit_settings("Test", None, |s| {
            use uyuflow_core::analysis::standards::{Criterion, Override};
            for (c, value) in [(Criterion::FireFlow, 30.0), (Criterion::FireDuration, 2.0), (Criterion::FirePressure, 14.0)] {
                s.design.overrides.insert(c, Override { value, reference: "Test".into() });
            }
        });
        w.get_by_label("Close (Esc)").click();
        w.run_steps(3);
        open(&mut w, Command::FireFlow);
    }
    w.get_by_label("Run test").click();
    until(&mut w, "Limited by");
    shot(&mut w, "fire-result");
    assert!(w.query_all_by_label_contains("junctions").count() > 0);
}

#[test]
fn pressure_driven_supply_and_breaks() {
    let mut w = sample("Net1", Scheme::Day, true);
    w.state_mut().state.doc.edit_settings("Test", None, |s| {
        use uyuflow_core::analysis::standards::{Criterion, Override};
        s.design.overrides.insert(Criterion::MinPressure, Override { value: 90.0, reference: "Test".into() });
    });
    w.state_mut().state.start_run();
    for _ in 0..200 {
        w.step();
        if w.state().state.running().is_none() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    open(&mut w, Command::Resilience);
    w.get_by_label("Calculate").click();
    until(&mut w, "Demand delivered");
    shot(&mut w, "resilience-supply");
    w.get_by_label("Pipe breaks").click();
    w.run_steps(2);
    w.get_by_label("Calculate").click();
    until(&mut w, "Pipe out of service");
    shot(&mut w, "resilience-breaks");
    w.get_by_label("Indices").click();
    w.run_steps(3);
    shot(&mut w, "resilience-index");
    assert!(w.query_all_by_label_contains("Todini index").count() > 0);
    w.get_by_label("Shut-off plan").click();
    w.run_steps(2);
    w.get_by_label("Choose on the map…").click();
    w.run_steps(3);
    let at = w.state().state.view.to_screen(uyuflow_core::geometry::Point2::new(40.0, 70.0));
    click_at(&mut w, at);
    w.get_by_label("All pipes").click();
    w.run_steps(3);
    shot(&mut w, "resilience-shut-off");
    assert!(w.query_all_by_label_contains("Junctions without water").count() > 0);
    let _ = Resilience::new(&w.state().state);
}
