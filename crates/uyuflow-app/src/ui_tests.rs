//! The whole window, driven like a user would.

use std::ops::{Deref, DerefMut};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

use egui::{Event, Key, Modifiers, PointerButton, Pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use openbridge_egui::{Scheme, Theme};
use uyuflow_core::geometry::Point2;

use crate::app::App;
use crate::command::Command;
use crate::dialogs::samples::SAMPLES;
use crate::document::Document;
use crate::element::{Element, Kind};
use crate::prefs::Prefs;
use crate::state::Tool;

/// Several graphics devices at once in one process crash some drivers, so tests with pictures take turns. A test must
/// drop one window before it opens the next.
static GRAPHICS: Mutex<()> = Mutex::new(());

pub struct Window {
    harness: Harness<'static, App>,
    _turn: Option<MutexGuard<'static, ()>>,
}

impl Deref for Window {
    type Target = Harness<'static, App>;

    fn deref(&self) -> &Self::Target {
        &self.harness
    }
}

impl DerefMut for Window {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.harness
    }
}

fn shots() -> Option<PathBuf> {
    std::env::var_os("UYUFLOW_SHOTS").map(PathBuf::from)
}

/// While pictures are saved there is one window at a time: drop the first before a test opens a second.
pub fn window(prefs: Prefs, size: [f32; 2]) -> Window {
    let builder = Harness::builder().with_size(size).with_max_steps(60);
    let turn = shots().map(|_| GRAPHICS.lock().unwrap_or_else(PoisonError::into_inner));
    let mut harness = builder.build_eframe(move |cc| App::new(&cc.egui_ctx, Some(prefs)));
    harness.run_steps(3);
    Window { harness, _turn: turn }
}

/// Window with one of the samples, simulated when `run` is set.
pub fn sample(name: &str, scheme: Scheme, run: bool) -> Window {
    let prefs = Prefs { theme: Theme { scheme, ..Default::default() }, ..Default::default() };
    let mut w = window(prefs, [1360.0, 860.0]);
    let bytes = SAMPLES.iter().find(|s| s.0 == name).unwrap().3;
    w.state_mut().state.set_document(Document::from_bytes(bytes).unwrap());
    w.run_steps(3);
    if run {
        w.state_mut().state.start_run();
        for _ in 0..600 {
            w.step();
            if w.state().state.running().is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(w.state().state.doc.results().is_some(), "{:?}", w.state().state.run_error);
        w.run_steps(3);
    }
    w
}

/// Saves a picture for people to look at when `UYUFLOW_SHOTS` names a folder.
pub fn shot(w: &mut Window, name: &str) {
    if let Some(dir) = shots() {
        w.render().unwrap().save(dir.join(format!("{name}.png"))).unwrap();
    }
}

pub fn click_at(w: &mut Window, p: Pos2) {
    for pressed in [true, false] {
        w.event(Event::PointerMoved(p));
        w.event(Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
        w.step();
    }
    // Two clicks at one place would otherwise count as a double click.
    w.run_steps(20);
}

fn screen(w: &Window, p: Point2) -> Pos2 {
    w.state().state.view.to_screen(p)
}

#[test]
fn samples_look_right_in_every_palette() {
    for (scheme, name) in Scheme::ALL.into_iter().zip(["EPANET showcase", "SWMM showcase", "Net3", "Net1"]) {
        let mut w = sample(name, scheme, true);
        shot(&mut w, &format!("{}-{}", scheme.name(), name));
    }
}

#[test]
fn a_network_is_drawn_with_the_mouse() {
    let mut w = window(Prefs::default(), [1360.0, 860.0]);
    let center = w.state().state.view.rect.center();
    let (a, b) = (center - vec2(150.0, 0.0), center + vec2(150.0, 40.0));
    w.state_mut().state.set_tool(Tool::Add(Kind::Reservoir));
    click_at(&mut w, a);
    w.state_mut().state.set_tool(Tool::Add(Kind::Junction));
    click_at(&mut w, b);
    w.state_mut().state.set_tool(Tool::Add(Kind::Pipe));
    click_at(&mut w, a);
    click_at(&mut w, center);
    click_at(&mut w, b);
    let m = w.state().state.doc.epanet().unwrap().clone();
    assert_eq!((m.reservoirs.len(), m.junctions.len(), m.pipes.len()), (1, 1, 1));
    let p = &m.pipes[0];
    assert_eq!((&p.start, &p.end, p.vertices.len()), (&m.reservoirs[0].id, &m.junctions[0].id, 1));
    assert!((p.length - m.map_length(&p.id)).abs() < 0.01, "{} m", p.length);

    // Three undo steps, one per element.
    for _ in 0..3 {
        w.key_press_modifiers(Modifiers::COMMAND, Key::Z);
        w.run_steps(2);
    }
    assert!(w.state().state.doc.model().is_empty());
    assert!(!w.state().state.doc.is_dirty());
}

#[test]
fn nodes_are_dragged_as_one_step() {
    let mut w = sample("Net1", Scheme::Day, false);
    let node = w.state().state.scene.node("11").unwrap().pos;
    let from = screen(&w, node);
    w.event(Event::PointerMoved(from));
    w.event(Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    w.step();
    for i in 1..=10 {
        w.event(Event::PointerMoved(from + vec2(6.0, -3.0) * i as f32));
        w.step();
    }
    let to = from + vec2(60.0, -30.0);
    w.event(Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    w.run_steps(3);
    let s = &w.state().state;
    assert_eq!(s.doc.single_selection(), Some(&Element::new(Kind::Junction, "11")));
    let moved = s.view.to_screen(s.scene.node("11").unwrap().pos);
    assert!(moved.distance(to) < 1.5, "{moved:?} instead of {to:?}");
    assert_eq!(s.doc.undo_label(), Some("Move"));
    w.state_mut().state.doc.undo();
    assert_eq!(w.state().state.doc.undo_label(), None);
}

#[test]
fn unsaved_changes_are_not_lost_silently() {
    let mut w = sample("Net1", Scheme::Day, false);
    w.state_mut().state.doc.edit_epanet("Clear", |m| m.pipes.clear());
    w.state_mut().state.send(Command::NewProject);
    w.run_steps(3);
    shot(&mut w, "unsaved");
    w.get_by_label("Cancel").click();
    w.run_steps(3);
    assert!(w.state().state.doc.is_dirty());
    w.state_mut().state.send(Command::NewProject);
    w.run_steps(3);
    w.get_by_label("Don't save").click();
    w.run_steps(4);
    shot(&mut w, "new-project");
    w.get_by_label("Create").click();
    w.run_steps(3);
    assert!(w.state().state.doc.model().is_empty() && !w.state().state.doc.is_dirty());
}

#[test]
fn the_map_is_exported_as_drawn() {
    let mut w = sample("Net3", Scheme::Night, true);
    let app = w.state_mut();
    let svg = app.map_svg();
    // Every pipe is drawn, and the picture uses the palette for paper whatever the screen shows.
    let lines = svg.matches("<line ").count() + svg.matches("<polyline ").count();
    assert!(lines >= app.state.scene.links.len(), "{lines}");
    let image = crate::vector::rasterize(&svg, 1.0).unwrap();
    let white = image.pixels().iter().filter(|c| c.r() > 240 && c.g() > 240).count();
    assert!(white * 2 > image.pixels().len());
    if let Some(dir) = shots() {
        std::fs::write(dir.join("map.svg"), &svg).unwrap();
        std::fs::write(dir.join("map.png"), crate::vector::png(&svg, 1.5).unwrap()).unwrap();
    }
}

#[test]
fn the_window_is_closed_from_its_own_bar() {
    let mut w = sample("Net1", Scheme::Night, false);
    w.state_mut().state.window_bar = crate::window_bar::WindowBar::Own;
    w.run_steps(2);
    shot(&mut w, "window-buttons");
    w.get_by_label("Close window").hover();
    w.run_steps(2);
    shot(&mut w, "window-close");
    for (button, sent) in [
        ("Minimize window", egui::ViewportCommand::Minimized(true)),
        ("Maximize window", egui::ViewportCommand::Maximized(true)),
        ("Close window", egui::ViewportCommand::Close),
    ] {
        w.get_by_label(button).click();
        let mut seen = Vec::new();
        for _ in 0..3 {
            w.step();
            seen.extend(w.output().viewport_output.values().flat_map(|v| v.commands.clone()));
        }
        assert!(seen.contains(&sent), "{button}: {seen:?}");
    }
    // Free space of the bar moves the window; the map does not.
    for (at, moves) in [(egui::pos2(600.0, 20.0), true), (egui::pos2(600.0, 400.0), false)] {
        let mut seen = Vec::new();
        let modifiers = Default::default();
        let button = egui::PointerButton::Primary;
        w.event(Event::PointerMoved(at));
        w.event(Event::PointerButton { pos: at, button, pressed: true, modifiers });
        w.event(Event::PointerMoved(at + egui::vec2(20.0, 5.0)));
        for _ in 0..3 {
            w.step();
            seen.extend(w.output().viewport_output.values().flat_map(|v| v.commands.clone()));
        }
        w.event(Event::PointerButton { pos: at, button, pressed: false, modifiers });
        w.run_steps(2);
        assert_eq!(seen.contains(&egui::ViewportCommand::StartDrag), moves, "{seen:?}");
    }
    // A maximized window offers to restore it.
    w.input_mut().viewports.entry(egui::ViewportId::ROOT).or_default().maximized = Some(true);
    w.run_steps(2);
    assert!(w.query_by_label("Maximize window").is_none());
    w.get_by_label("Restore window").click();
    let mut seen = Vec::new();
    for _ in 0..3 {
        w.step();
        seen.extend(w.output().viewport_output.values().flat_map(|v| v.commands.clone()));
    }
    assert!(seen.contains(&egui::ViewportCommand::Maximized(false)), "{seen:?}");
    // On macOS name and menus are in the menu bar of the system.
    w.state_mut().state.window_bar = crate::window_bar::WindowBar::Mac;
    w.run_steps(2);
    shot(&mut w, "window-bar-mac");
    assert!(w.query_by_label("File").is_none() && w.query_by_label("uyuflow").is_none());
    assert!(w.query_by_label("Close window").is_none() && w.query_by_label("Run").is_some());
}

#[test]
fn contours_fill_the_area_between_the_nodes() {
    for (name, scheme) in [("Net3", Scheme::Day), ("SWMM showcase", Scheme::Night), ("Net1", Scheme::Bright)] {
        let mut w = sample(name, scheme, true);
        w.state_mut().state.show_inspector = true;
        w.get_by_label("Map").click();
        w.run_steps(3);
        w.get_by_label("Colour the area between the nodes").click();
        w.run_steps(3);
        assert!(w.state().state.prefs.show_contours);
        shot(&mut w, &format!("contour-{name}"));
        // The picture for a report has the areas too.
        let svg = w.state_mut().map_svg();
        w.state_mut().state.prefs.show_contours = false;
        let without = w.state_mut().map_svg();
        let areas = |s: &str| s.matches("<polygon").count();
        assert!(areas(&svg) > areas(&without), "{name}");
        if let Some(dir) = shots() {
            std::fs::write(dir.join(format!("contour-export-{name}.png")), crate::vector::png(&svg, 1.5).unwrap()).unwrap();
        }
    }
}

#[test]
fn the_overview_map_leads_to_another_place() {
    let mut w = sample("Net3", Scheme::Day, true);
    w.state_mut().state.prefs.show_overview = true;
    w.run_steps(3);
    let c = w.state().state.view.rect.center();
    w.state_mut().state.view.zoom(5.0, c);
    w.run_steps(3);
    let before = w.state().state.view.center;
    let selected = w.state().state.doc.selection.len();
    let at = w.get_by_label("Overview map").rect();
    click_at(&mut w, at.left_bottom() + egui::vec2(60.0, -30.0));
    w.run_steps(3);
    let after = w.state().state.view.center;
    assert!(after.x < before.x && after.y < before.y, "{before:?} {after:?}");
    // The map below did not get the click.
    assert_eq!(w.state().state.doc.selection.len(), selected);
    shot(&mut w, "overview");
}

#[test]
fn menus_are_as_wide_as_their_content() {
    let mut w = sample("EPANET showcase", Scheme::Day, false);
    w.state_mut().state.window_bar = crate::window_bar::WindowBar::Own;
    w.run_steps(2);
    let entries = [("File", "Save as"), ("Edit", "Select all"), ("View", "Zoom in"), ("Network", "Curves"), ("Analysis", "Run"), ("Help", "About")];
    for (menu, entry) in entries {
        w.get_by_label(menu).click();
        w.run_steps(4);
        shot(&mut w, &format!("menu-{menu}"));
        let width = w.query_all_by_label_contains(entry).map(|n| n.rect().width()).fold(0.0, f32::max);
        assert!((200.0..420.0).contains(&width), "{menu}: {width}");
        w.key_press(Key::Escape);
        w.run_steps(3);
    }
}

#[test]
fn window_symbols_are_sharp_at_every_scale() {
    for scale in [1.0, 1.25, 1.5, 2.0] {
        for maximized in [false, true] {
            let mut w = window(Prefs { ui_scale: scale, ..Default::default() }, [900.0, 480.0]);
            w.input_mut().viewports.entry(egui::ViewportId::ROOT).or_default().maximized = Some(maximized);
            w.run_steps(3);
            shot(&mut w, &format!("symbols-{scale}-{}", if maximized { "restore" } else { "maximize" }));
            drop(w);
        }
    }
}

#[test]
fn tabs_and_kinds_can_be_chosen_without_a_mouse() {
    use egui_kittest::kittest::NodeT;
    let mut w = sample("EPANET showcase", Scheme::Day, false);
    let selected = |w: &Window, label: &str| {
        let n = w.get_by_role_and_label(egui::accesskit::Role::Tab, label).accesskit_node();
        (n.is_selected(), n.toggled())
    };
    for (label, on) in [("Junctions", true), ("Pumps", false), ("Properties", true), ("Map", false)] {
        assert_eq!(selected(&w, label), (Some(on), None), "{label}");
    }
    w.get_by_role_and_label(egui::accesskit::Role::Tab, "Pumps").click_accesskit();
    w.run_steps(3);
    assert_eq!((selected(&w, "Junctions").0, selected(&w, "Pumps").0), (Some(false), Some(true)));
    w.get_by_label("Find by ID");
}

#[test]
fn small_windows_and_large_text_still_work() {
    for (size, scale) in [([760.0, 480.0], 1.0), ([1360.0, 860.0], 2.0)] {
        let mut w = window(Prefs { ui_scale: scale, ..Default::default() }, size);
        w.state_mut().state.set_document(Document::from_bytes(SAMPLES[2].3).unwrap());
        w.run_steps(5);
        assert!(w.state().state.view.rect.width() > 80.0);
        shot(&mut w, &format!("scale-{scale}-{}", size[0]));
    }
}

#[test]
fn settings_and_standards_are_edited() {
    let mut w = sample("EPANET showcase", Scheme::Day, false);
    for c in [Command::Settings, Command::Shortcuts, Command::About, Command::Standards, Command::UnitRates] {
        w.state_mut().state.send(c);
        w.run_steps(4);
        assert_eq!(w.query_all_by_label("Close (Esc)").count(), 1, "{c:?}");
        shot(&mut w, &format!("dialog-{c:?}"));
        if c == Command::UnitRates {
            w.get_by_label("Fill with example rates").click();
            w.run_steps(3);
            shot(&mut w, "dialog-UnitRates-filled");
            w.get_by_label("Bill of quantities").click();
            w.run_steps(3);
            shot(&mut w, "dialog-Bill");
            w.get_by_label("Apply").click();
            w.run_steps(3);
            assert!(!w.state().state.doc.model().settings().rates.rates.is_empty());
            assert_eq!(w.state().state.doc.undo_label(), Some("Unit rates"));
        } else {
            w.key_press(Key::Escape);
            w.run_steps(3);
        }
        assert_eq!(w.query_all_by_label("Close (Esc)").count(), 0, "{c:?}");
    }
    drop(w);
    let mut w = sample("SWMM showcase", Scheme::Night, false);
    w.state_mut().state.send(Command::Standards);
    w.run_steps(4);
    shot(&mut w, "dialog-Standards-night");
}

/// Grid of `n` × `n` junctions with a day of hourly results to come. Some pipes are closed, so dashed.
fn grid(n: usize) -> String {
    use std::fmt::Write;
    let mut s = String::from("[RESERVOIRS]\nR 90\n[JUNCTIONS]\n");
    for i in 0..n * n {
        writeln!(s, "N{i} {} 0.05", i % 20).unwrap();
    }
    s += "[PIPES]\nPR R N0 100 800 130\n";
    for i in 0..n * n {
        if i % n + 1 < n {
            writeln!(s, "H{i} N{i} N{} 100 250 130 0 {}", i + 1, if i % 7 == 3 { "Closed" } else { "Open" }).unwrap();
        }
        if i + n < n * n {
            writeln!(s, "V{i} N{i} N{} 100 250 130", i + n).unwrap();
        }
    }
    s += "[OPTIONS]\nUNITS LPS\nHEADLOSS H-W\n[TIMES]\nDURATION 24\n[PATTERNS]\n1 1 1.5 0.5\n[COORDINATES]\nR 399900 4400000\n";
    (0..n * n).for_each(|i| writeln!(s, "N{i} {} {}", 400_000 + i % n * 100, 4_400_000 + i / n * 100).unwrap());
    s
}

/// 5,041 junctions and 9,941 pipes: scrubbing through time, extreme zoom and every label at once.
#[test]
fn a_large_network_stays_fluent() {
    let mut w = window(Prefs::default(), [1360.0, 860.0]);
    w.state_mut().state.set_document(Document::from_bytes(grid(71).as_bytes()).unwrap());
    w.state_mut().state.start_run();
    for _ in 0..3000 {
        w.step();
        if w.state().state.running().is_none() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(w.state().state.periods(), 25, "{:?}", w.state().state.run_error);

    // Time of one frame including the triangles, which a test does not make by itself.
    let mut slowest: Vec<(f64, String)> = Vec::new();
    let mut frame = |w: &mut Window, what: String| {
        let t = std::time::Instant::now();
        w.step();
        let shapes = w.output().shapes.clone();
        let triangles: usize = w
            .ctx
            .tessellate(shapes, 1.0)
            .iter()
            .map(|c| if let egui::epaint::Primitive::Mesh(m) = &c.primitive { m.indices.len() / 3 } else { 0 })
            .sum();
        slowest.push((t.elapsed().as_secs_f64(), what));
        triangles
    };
    for k in 0..75 {
        w.state_mut().state.doc.period = k * 7 % 25;
        frame(&mut w, format!("period {k}"));
    }
    w.state_mut().state.prefs.show_node_labels = true;
    w.state_mut().state.prefs.show_link_labels = true;
    let center = w.state().state.scene.node("N2520").unwrap().pos;
    for f in [1.0, 4.0, 1e3, 1e9, 1e-12, 1e-12] {
        let s = &mut w.state_mut().state;
        let at = s.view.rect.center();
        s.view.center = center;
        s.view.zoom(f, at);
        let triangles = frame(&mut w, format!("zoom {f}"));
        assert!(triangles < 1_500_000, "{triangles} triangles at zoom {f}");
        if f == 4.0 {
            shot(&mut w, "large-network");
        }
    }
    slowest.sort_by(|a, b| b.0.total_cmp(&a.0));
    let median = slowest[slowest.len() / 2].0;
    println!("median {:.1} ms, slowest {:?}", 1e3 * median, &slowest[..5]);
    // Generous for a test build on a busy computer; a quadratic step anywhere takes far longer.
    assert!(median < 0.25 && slowest[0].0 < 2.0, "median {median} s, slowest {:?}", &slowest[..5]);
}

#[test]
fn unreadable_files_are_refused_or_reported() {
    let net1 = SAMPLES.iter().find(|s| s.0 == "Net1").unwrap().3;
    assert!(Document::from_bytes(b"").is_err() || Document::from_bytes(b"").unwrap().model().is_empty());
    for bytes in [&net1[..net1.len() / 3], b"PK\x03\x04 not a network", &[0u8, 159, 146, 150, 255, 254][..]] {
        let Ok(doc) = Document::from_bytes(bytes) else { continue };
        let mut w = window(Prefs::default(), [1360.0, 860.0]);
        w.state_mut().state.set_document(doc);
        w.run_steps(3);
        w.state_mut().state.start_run();
        for _ in 0..200 {
            w.step();
            if w.state().state.running().is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(w.state().state.running().is_none());
    }
}
