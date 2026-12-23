//! The menus. They are drawn in the window's top bar, except on macOS, where they belong into the menu bar of the system.

use egui::Ui;
use openbridge_egui::{Button, Icon, metrics_of, palette};

use crate::command::Command::{self, *};
use crate::files::Next;
use crate::state::State;

#[cfg(target_os = "macos")]
pub mod system;

#[derive(Clone, Copy)]
pub enum Item {
    Do(Command),
    Line,
    /// Projects opened before.
    Recent,
    Sub(&'static str, &'static [Item]),
}

use Item::{Do, Line, Recent, Sub};

const IMPORT: &[Item] = &[Do(ImportDxf), Do(ImportKml), Do(ImportGpkg), Do(AutoMap), Do(LoadBackdrop)];
const EXPORT: &[Item] = &[
    Do(ExportMap),
    Do(ExportCsv),
    Do(ExportReport),
    Line,
    Do(ExportDxf),
    Do(ExportKml),
    Do(ExportGeoJson),
    Do(ExportGpkg),
    Line,
    Do(ExportWntr),
    Do(ExportAi),
];
const FILE: &[Item] = &[
    Do(NewProject),
    Do(Open),
    Recent,
    Do(Samples),
    Line,
    Do(Save),
    Do(SaveAs),
    Line,
    Sub("Import", IMPORT),
    Sub("Export", EXPORT),
    Do(PrintMap),
    Line,
    Do(Settings),
    Do(Quit),
];
const EDIT: &[Item] = &[
    Do(Undo),
    Do(Redo),
    Line,
    Do(SelectAll),
    Do(Find),
    Do(Query),
    Do(GroupEdit),
    Do(ReverseLinks),
    Do(Delete),
    Line,
    Do(CopyMap),
];
const VIEW: &[Item] = &[
    Do(ZoomFit),
    Do(ZoomSelection),
    Do(ZoomIn),
    Do(ZoomOut),
    Line,
    Do(ToggleBrowser),
    Do(ToggleInspector),
    Do(ToggleBottom),
    Do(ToggleBasemap),
    Line,
    Do(Chart),
    Do(Table),
    Do(Profile),
    Do(Report),
];
const NETWORK: &[Item] = &[
    Do(Summary),
    Do(Options),
    Do(Defaults),
    Do(Coordinates),
    Line,
    Do(Curves),
    Do(Patterns),
    Do(TimeSeries),
    Do(DesignStorm),
    Do(Controls),
    Line,
    Do(Standards),
    Do(UnitRates),
    Line,
    Do(Altitudes),
];
const ANALYSIS: &[Item] = &[
    Do(Run),
    Do(Review),
    Line,
    Do(AutoDesign),
    Do(LiftStation),
    Do(FireFlow),
    Do(Resilience),
    Do(FloodMesh),
    Line,
    Do(TraceUpstream),
    Do(TraceDownstream),
    Do(TraceConnected),
    Do(ClearHighlight),
];

pub const MENUS: &[(&str, &[Item])] = &[
    ("File", FILE),
    ("Edit", EDIT),
    ("View", VIEW),
    ("Network", NETWORK),
    ("Analysis", ANALYSIS),
    ("Help", &[Do(Shortcuts), Do(About)]),
];

/// Menus side by side.
pub fn bar(ui: &mut Ui, s: &mut State) {
    for (title, items) in MENUS {
        let r = ui.add(Button::flat(*title));
        egui::Popup::menu(&r).show(|ui| rows(ui, s, items));
    }
}

/// All menus below one button.
pub fn compact(ui: &mut Ui, s: &mut State) {
    let r = ui.add(Button::icon_only(Icon::MENU_LINES, "Menu"));
    egui::Popup::menu(&r).show(|ui| {
        for (title, items) in MENUS {
            ui.menu_button(*title, |ui| rows(ui, s, items));
        }
    });
}

fn rows(ui: &mut Ui, s: &mut State, items: &[Item]) {
    ui.set_min_width(250.0);
    for item in items {
        match item {
            Do(c) => {
                if c.menu_item(ui, s) {
                    ui.close();
                }
            }
            Line => _ = ui.separator(),
            Recent => recent(ui, s),
            Sub(title, items) => {
                let icon = if *title == "Import" { Icon::ROUTE_IMPORT } else { Icon::ROUTE_EXPORT };
                let label = titled(ui, icon, title);
                ui.menu_button(label, |ui| rows(ui, s, items));
            }
        }
    }
}

/// Title of a submenu in line with the commands beside it.
fn titled(ui: &Ui, icon: Icon, title: &'static str) -> (egui::Image<'static>, &'static str) {
    let (p, m) = (palette(ui.ctx()), metrics_of(ui.ctx()));
    let color = if ui.is_enabled() { p.element_active } else { p.element_disabled };
    (icon.image(m.icon - 4.0, color), title)
}

fn recent(ui: &mut Ui, s: &mut State) {
    ui.add_enabled_ui(!s.prefs.recent.is_empty(), |ui| {
        let label = titled(ui, Icon::HISTORY, "Open recent");
        ui.menu_button(label, |ui| {
            ui.set_min_width(260.0);
            for path in s.prefs.recent.clone() {
                let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                if ui.button(name).on_hover_text(path.display().to_string()).clicked() {
                    s.leave_for(Next::OpenPath(path));
                    ui.close();
                }
            }
        });
    });
}
