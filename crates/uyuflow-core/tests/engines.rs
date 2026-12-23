//! Runs the bundled engines on the sample projects and checks them against upstream behaviour.

use std::path::{Path, PathBuf};

use uyuflow_core::epanet::{self, EpanetEngine, EpanetModel, LinkParameter, NodeParameter};
use uyuflow_core::swmm::{self, SwmmEngine, SwmmLinkParameter, SwmmModel, SwmmNodeParameter};

fn samples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/samples")
}

fn load(name: &str) -> EpanetModel {
    let p = epanet::inp::read(&samples().join(name)).unwrap();
    assert!(p.issues.is_empty(), "{name}: {:?}", p.issues);
    p.model
}

fn load_swmm(name: &str) -> SwmmModel {
    let p = swmm::inp::read(&samples().join(name)).unwrap();
    assert!(p.issues.is_empty(), "{name}: {:?}", p.issues);
    p.model
}

#[test]
fn versions_are_the_bundled_ones() {
    assert_eq!(EpanetEngine::version(), 20_306);
    assert_eq!(SwmmEngine::version(), 52_004);
}

/// Figures of the published EPANET Net1 tutorial.
#[test]
fn net1_reproduces_the_tutorial() {
    let r = EpanetEngine::run(&load("Net1.inp")).unwrap();
    assert_eq!(r.times.len(), 25);
    let p = |id: &str| r.node_value(id, NodeParameter::Pressure, 0).unwrap();
    assert!((p("11") - 119.26).abs() < 0.02, "{}", p("11"));
    assert!((p("10") - 127.54).abs() < 0.02, "{}", p("10"));
    let q = r.link_value("9", LinkParameter::Flow, 0).unwrap();
    assert!((q - 1866.18).abs() < 0.1, "{q}");
}

/// Our serialisation must not change the hydraulics of a file.
#[test]
fn saving_a_file_does_not_change_its_results() {
    for name in ["Net1.inp", "Net2.inp", "Net3.inp", "uyuflow_EPANET_Showcase.inp"] {
        let original = uyuflow_core::util::read_text_file(&samples().join(name)).unwrap();
        let a = EpanetEngine::run_inp_text(&original, &Default::default()).unwrap();
        let model = load(name);
        let b = EpanetEngine::run(&model).unwrap();
        assert_eq!(a.times, b.times, "{name}");
        for id in &a.node_ids {
            for k in 0..a.times.len() {
                let (x, y) = (a.node_value(id, NodeParameter::Head, k), b.node_value(id, NodeParameter::Head, k));
                let (x, y) = (x.unwrap(), y.unwrap());
                assert!((x - y).abs() < 1e-3 * x.abs().max(1.0), "{name} node {id} period {k}: {x} vs {y}");
            }
        }
        let again = epanet::inp::parse(&epanet::inp::write(&model));
        assert!(again.issues.is_empty(), "{:?}", again.issues);
        assert_eq!(again.model, model, "{name}");
    }
}

#[test]
fn swmm_showcase_runs_and_round_trips() {
    let name = "uyuflow_SWMM_Showcase.inp";
    let original = uyuflow_core::util::read_text_file(&samples().join(name)).unwrap();
    let model = load_swmm(name);
    let a = SwmmEngine::run(&model).unwrap();
    assert!(a.periods() > 1);
    assert!(a.continuity.flow.abs() < 5.0, "{:?}", a.continuity);
    assert!(a.times.windows(2).all(|w| w[1] > w[0]));
    // Same numbers from the untouched file, for the objects it reports. The upstream engine
    // rejects the 2-D sections, so the reference run goes without them.
    let mut keep = true;
    let original: String = original
        .lines()
        .filter(|l| {
            if l.trim_start().starts_with('[') {
                keep = !l.contains("[2D_");
            }
            keep
        })
        .flat_map(|l| [l, "\n"])
        .collect();
    let b = SwmmEngine::run_inp_text(&original, &Default::default()).unwrap();
    assert_eq!(a.times, b.times);
    for id in &b.node_ids {
        for k in 0..b.periods() {
            let x = a.node_value(id, SwmmNodeParameter::Depth, k).unwrap();
            let y = b.node_value(id, SwmmNodeParameter::Depth, k).unwrap();
            assert!((x - y).abs() < 1e-4, "{id} {k}: {x} {y}");
        }
    }
    let again = swmm::inp::parse(&swmm::inp::write(&model));
    assert!(again.issues.is_empty(), "{:?}", again.issues);
    assert_eq!(again.model, model);
}

#[test]
fn gravity_sewer_example_runs() {
    let r = SwmmEngine::run(&SwmmModel::sample_gravity_sewer()).unwrap();
    let peak = r.link_series(SwmmLinkParameter::Flow).column(0).fold(0.0, f64::max);
    assert!(peak > 0.0);
}

/// EPANET projects are independent, SWMM is serialised; neither may disturb the other.
#[test]
fn engines_run_side_by_side() {
    let net = load("Net1.inp");
    let sewer = SwmmModel::sample_gravity_sewer();
    let reference = SwmmEngine::run(&sewer).unwrap();
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                let r = EpanetEngine::run(&net).unwrap();
                assert!((r.node_value("11", NodeParameter::Pressure, 0).unwrap() - 119.26).abs() < 0.02);
            });
            s.spawn(|| {
                let r = SwmmEngine::run(&sewer).unwrap();
                assert_eq!(r.link_series(SwmmLinkParameter::Flow), reference.link_series(SwmmLinkParameter::Flow));
            });
        }
    });
}

#[test]
fn errors_name_the_problem() {
    let mut m = load("Net1.inp");
    m.pipes[0].diameter = 0.0;
    let e = EpanetEngine::run(&m).unwrap_err();
    assert!(!e.message.is_empty() && e.code != 0, "{e:?}");
    let mut s = SwmmModel::sample_gravity_sewer();
    s.conduits[0].from = "missing".into();
    let e = SwmmEngine::run(&s).unwrap_err();
    assert!(e.code != 0 && (e.message + &e.report).contains("missing"));
    // The engine recovers for the next run.
    assert!(SwmmEngine::run(&SwmmModel::sample_gravity_sewer()).is_ok());
}
