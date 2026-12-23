//! Window tests of import, export and the backdrop picture.

use std::path::{Path, PathBuf};
use std::time::Duration;

use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;
use openbridge_egui::Scheme;
use uyuflow_core::geo::crs::Crs;
use uyuflow_core::geometry::Point2;

use crate::command::Command;
use crate::dialogs::{export, import_file};
use crate::document::{Document, Model};
use crate::ui_tests::{Window, sample, shot};

fn until(w: &mut Window, what: &str, done: impl Fn(&Window) -> bool) {
    for _ in 0..1500 {
        w.step();
        if done(w) {
            return w.run_steps(3);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("{what} did not happen");
}

fn has(w: &Window, text: &str) -> bool {
    w.query_all_by_label_contains(text).count() > 0
}

/// Exports with the default choices and returns the file.
fn export(w: &mut Window, c: Command, title: &'static str, path: &Path) {
    w.state_mut().state.send(c);
    w.run_steps(3);
    shot(w, &format!("export-{}", path.extension().unwrap().to_string_lossy()));
    w.state_mut().state.chosen_file = Some((title, path.to_owned()));
    until(w, title, |w| has(w, "Saved ") || has(w, "could not"));
    assert!(path.is_file(), "{title}");
    w.get_by_label("Close (Esc)").click();
    w.run_steps(3);
}

#[test]
fn a_network_survives_export_and_import() {
    let dir = tempfile::tempdir().unwrap();
    let file = |n: &str| -> PathBuf { dir.path().join(n) };
    let mut w = sample("SWMM showcase", Scheme::Day, true);
    // Without a position on the earth the export asks for one instead of guessing.
    w.state_mut().state.doc.edit_settings("Test", None, |s| s.crs = None);
    w.state_mut().state.send(Command::ExportKml);
    w.run_steps(3);
    assert!(has(&w, "set the coordinate system first"));
    w.get_by_label("Close (Esc)").click();
    w.run_steps(2);
    w.state_mut().state.doc.edit_settings("Test", None, |s| s.crs = Some(Crs::Utm { zone: 36, north: true }));
    export(&mut w, Command::ExportKml, "Export KML / KMZ", &file("Ağ 1.kmz"));
    export(&mut w, Command::ExportGeoJson, "Export GeoJSON", &file("a.geojson"));
    export(&mut w, Command::ExportGpkg, "Export GeoPackage", &file("a.gpkg"));
    let csv = file("a_nodes.csv");
    w.state_mut().state.send(Command::ExportCsv);
    w.run_steps(3);
    w.state_mut().state.chosen_file = Some(("Export tables as CSV", file("a.csv")));
    until(&mut w, "tables", |_| csv.is_file());
    w.get_by_label("Close (Esc)").click();
    w.run_steps(2);
    let count = |m: &Model| match m {
        Model::Swmm(m) => (m.node_count(), m.link_count(), m.subcatchments.len()),
        Model::Epanet(_) => panic!("not a drainage model"),
    };
    let before = count(w.state().state.doc.model());
    for name in ["Ağ 1.kmz", "a.gpkg"] {
        w.state_mut().state.set_document(Document::new_swmm());
        import_file(&mut w.state_mut().state, file(name));
        until(&mut w, "reading", |w| has(w, "Import into"));
        shot(&mut w, &format!("import-{}", &name[name.len() - 4..]));
        w.get_by_label("New drainage network").click();
        w.run_steps(2);
        w.get_by_role_and_label(Role::Button, "Import").click();
        until(&mut w, "import", |w| has(w, "Open network"));
        shot(&mut w, &format!("import-done-{}", &name[name.len() - 4..]));
        w.get_by_label("Open network").click();
        w.run_steps(5);
        assert_eq!(count(w.state().state.doc.model()), before, "{name}");
    }
}

#[test]
fn a_drawing_asks_for_what_it_does_not_say() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("plan.dxf");
    let line = |layer: &str, a: (f64, f64), b: (f64, f64)| {
        format!("0\nLINE\n8\n{layer}\n10\n{}\n20\n{}\n11\n{}\n21\n{}\n", a.0, a.1, b.0, b.1)
    };
    let e = (480_000.0, 4_420_000.0);
    let body: String = (0..6)
        .map(|i| line("0-XY", (e.0 + f64::from(i) * 100.0, e.1), (e.0 + f64::from(i + 1) * 100.0, e.1 + 20.0 * f64::from(i % 2))))
        .collect();
    std::fs::write(&path, format!("0\nSECTION\n2\nENTITIES\n{body}0\nENDSEC\n0\nEOF\n")).unwrap();
    let mut w = sample("Net1", Scheme::Night, false);
    w.state_mut().state.set_document(Document::new_epanet());
    import_file(&mut w.state_mut().state, path);
    until(&mut w, "reading", |w| has(w, "Import into"));
    assert!(has(&w, "Choose the drawing unit"));
    shot(&mut w, "import-dxf");
}

#[test]
fn a_backdrop_lies_below_the_network() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("plan.png");
    image::RgbImage::from_fn(400, 300, |x, y| {
        if (x / 40 + y / 30) % 2 == 0 { image::Rgb([240, 210, 120]) } else { image::Rgb([120, 170, 230]) }
    })
    .save(&path)
    .unwrap();
    // Net1 reaches from (20, 40) to (70, 90).
    std::fs::write(dir.path().join("plan.pgw"), "0.2 0 0 -0.2 10.1 89.9").unwrap();
    let mut w = sample("Net1", Scheme::Day, false);
    import_file(&mut w.state_mut().state, path.clone());
    until(&mut w, "placing", |w| has(w, "world file") && w.state().state.backdrop.is_shown());
    shot(&mut w, "backdrop");
    let b = w.state().state.doc.model().settings().backdrop.clone().unwrap();
    assert!((b.extent.max_x - 90.0).abs() < 1e-9 && (b.extent.min_y - 30.0).abs() < 1e-9);
    // The exported map contains the picture even when only a part is visible.
    let at = w.state().state.view.to_screen(Point2::new(50.0, 60.0));
    w.state_mut().state.view.zoom(6.0, at);
    w.run_steps(2);
    let app = w.state();
    let svg = app.canvas.svg(&app.state);
    assert!(svg.contains("data:image/png;base64"));
    crate::vector::rasterize(&svg, 1.0).unwrap();
    w.state_mut().state.send(Command::Undo);
    w.run_steps(3);
    assert!(w.state().state.doc.model().settings().backdrop.is_none());
    let _ = export::Export::new(export::Format::Kml);
}
