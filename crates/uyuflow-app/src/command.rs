//! Every action of the application: its name, icon, shortcut and when it is available.

use egui::{Context, Key, KeyboardShortcut, Modifiers, Ui};
use openbridge_egui::{Icon, metrics_of, palette};

use crate::state::State;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Command {
    NewProject,
    Open,
    Samples,
    Save,
    SaveAs,
    ImportDxf,
    ImportKml,
    ImportGpkg,
    AutoMap,
    LoadBackdrop,
    ExportMap,
    ExportDxf,
    ExportKml,
    ExportGeoJson,
    ExportGpkg,
    ExportCsv,
    ExportWntr,
    ExportAi,
    ExportReport,
    PrintMap,
    Settings,
    Quit,
    Undo,
    Redo,
    CopyMap,
    SelectAll,
    GroupEdit,
    ReverseLinks,
    Delete,
    Find,
    Query,
    ZoomIn,
    ZoomOut,
    ZoomFit,
    ZoomSelection,
    ToggleBrowser,
    ToggleInspector,
    ToggleBottom,
    ToggleBasemap,
    Summary,
    Options,
    Defaults,
    Coordinates,
    Curves,
    Patterns,
    Controls,
    TimeSeries,
    DesignStorm,
    UnitRates,
    Standards,
    Run,
    Review,
    AutoDesign,
    LiftStation,
    Altitudes,
    FireFlow,
    Resilience,
    FloodMesh,
    TraceUpstream,
    TraceDownstream,
    TraceConnected,
    ClearHighlight,
    ProfileFromHere,
    Chart,
    Table,
    Profile,
    Report,
    PlayPause,
    Shortcuts,
    About,
    Escape,
}

use Command::*;

const CTRL: Modifiers = Modifiers::COMMAND;
const CTRL_SHIFT: Modifiers = Modifiers::COMMAND.plus(Modifiers::SHIFT);
const CTRL_ALT: Modifiers = Modifiers::COMMAND.plus(Modifiers::ALT);

impl Command {
    /// Commands with a shortcut. Longer modifier sets come first, so that Ctrl+Shift+S is not taken for Ctrl+S.
    pub const WITH_SHORTCUT: &'static [Command] = &[
        SaveAs, AutoMap, ExportDxf, ExportAi, Redo, CopyMap, Review, AutoDesign, NewProject, Open, Save, PrintMap, Settings,
        Quit, Undo, SelectAll, Find, ZoomIn, ZoomOut, ZoomFit, Run, ToggleBrowser, ToggleInspector, ToggleBottom, Delete,
        Escape, PlayPause, Shortcuts,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            NewProject => "New project…",
            Open => "Open…",
            Samples => "Open sample…",
            Save => "Save",
            SaveAs => "Save as…",
            ImportDxf => "Import DXF…",
            ImportKml => "Import KML / KMZ…",
            ImportGpkg => "Import GeoPackage…",
            AutoMap => "Generate from map…",
            LoadBackdrop => "Backdrop image…",
            ExportMap => "Map image…",
            ExportDxf => "DXF drawing…",
            ExportKml => "KML / KMZ…",
            ExportGeoJson => "GeoJSON…",
            ExportGpkg => "GeoPackage…",
            ExportCsv => "Results as CSV…",
            ExportWntr => "WNTR Python script…",
            ExportAi => "AI package (.zip)…",
            ExportReport => "Report as text…",
            PrintMap => "Print map…",
            Settings => "Settings…",
            Quit => "Quit",
            Undo => "Undo",
            Redo => "Redo",
            CopyMap => "Copy map",
            SelectAll => "Select all",
            GroupEdit => "Edit selected elements…",
            ReverseLinks => "Reverse selected links",
            Delete => "Delete",
            Find => "Find…",
            Query => "Select by value…",
            ZoomIn => "Zoom in",
            ZoomOut => "Zoom out",
            ZoomFit => "Zoom to network",
            ZoomSelection => "Zoom to selection",
            ToggleBrowser => "Element list",
            ToggleInspector => "Properties",
            ToggleBottom => "Results panel",
            ToggleBasemap => "Street map",
            Summary => "Project summary…",
            Options => "Analysis options…",
            Defaults => "Defaults for new elements…",
            Coordinates => "Coordinate system…",
            Curves => "Curves…",
            Patterns => "Patterns…",
            Controls => "Controls and rules…",
            TimeSeries => "Time series…",
            DesignStorm => "Design storm…",
            UnitRates => "Unit rates…",
            Standards => "Design criteria…",
            Run => "Run simulation",
            Review => "Review network…",
            AutoDesign => "Auto-design…",
            LiftStation => "Lift station…",
            Altitudes => "Get altitudes…",
            FireFlow => "Fire flow…",
            Resilience => "Resilience…",
            FloodMesh => "2D flood surface…",
            TraceUpstream => "Trace upstream",
            TraceDownstream => "Trace downstream",
            TraceConnected => "Trace connected zone",
            ClearHighlight => "Clear highlight",
            ProfileFromHere => "Profile from here…",
            Chart => "Chart",
            Table => "Table",
            Profile => "Profile",
            Report => "Report",
            PlayPause => "Play / pause",
            Shortcuts => "Keyboard shortcuts…",
            About => "About uyuflow…",
            Escape => "Cancel",
        }
    }

    pub const fn icon(self) -> Icon {
        match self {
            NewProject => Icon::FILE_NEW,
            Open => Icon::FOLDER_OPEN,
            Samples => Icon::DATABASE,
            Save | SaveAs => Icon::SAVE,
            ImportDxf | ImportKml | ImportGpkg => Icon::ROUTE_IMPORT,
            AutoMap => Icon::ROUTE_PLANNING,
            LoadBackdrop => Icon::IMAGE,
            ExportMap | CopyMap => Icon::SCREEN_SHOT,
            ExportDxf | ExportKml | ExportGeoJson | ExportGpkg | ExportCsv | ExportWntr | ExportReport => Icon::ROUTE_EXPORT,
            ExportAi => Icon::AI_STAR,
            PrintMap => Icon::PRINT,
            Settings => Icon::SETTINGS,
            Quit | Escape => Icon::CLOSE,
            Undo => Icon::UNDO,
            Redo => Icon::REDO,
            SelectAll => Icon::SELECT_ALL,
            GroupEdit => Icon::EDIT,
            ReverseLinks => Icon::REVERSE,
            Delete => Icon::DELETE,
            Find | ZoomSelection => Icon::SEARCH,
            Query => Icon::FUNNEL,
            ZoomIn => Icon::ZOOM_IN,
            ZoomOut => Icon::ZOOM_OUT,
            ZoomFit => Icon::SCREEN_FIT,
            ToggleBrowser => Icon::DOCK_LEFT,
            ToggleInspector => Icon::DOCK_RIGHT,
            ToggleBottom => Icon::DOCK_BOTTOM,
            ToggleBasemap => Icon::CHART,
            Summary => Icon::INFO,
            Options => Icon::CONFIGURE,
            Defaults => Icon::USER_SETTINGS,
            Coordinates => Icon::COORDINATE,
            Curves => Icon::TREND,
            Patterns => Icon::BARS,
            Controls => Icon::CODE,
            TimeSeries => Icon::TIME_SERIES,
            DesignStorm => Icon::RAIN,
            UnitRates => Icon::PRICE_TAG,
            Standards => Icon::BOOK,
            Run => Icon::MEDIA_PLAY,
            Review => Icon::DIAGNOSTIC,
            AutoDesign => Icon::DESIGN,
            LiftStation => Icon::LIFT_STATION,
            Altitudes => Icon::ALTITUDE,
            FireFlow => Icon::FIRE,
            Resilience => Icon::NETWORK_CUT,
            FloodMesh => Icon::WAVES,
            TraceUpstream => Icon::ARROW_UP,
            TraceDownstream => Icon::ARROW_DOWN,
            TraceConnected => Icon::LINK,
            ClearHighlight => Icon::VISIBILITY_OFF,
            ProfileFromHere | Profile => Icon::PROFILE,
            Chart => Icon::LINE_CHART,
            Table => Icon::TABLE,
            Report => Icon::REPORT,
            PlayPause => Icon::MEDIA_PLAY,
            Shortcuts => Icon::INPUT_KEYBOARD,
            About => Icon::HELP,
        }
    }

    pub const fn shortcut(self) -> Option<KeyboardShortcut> {
        let (m, k) = match self {
            NewProject => (CTRL, Key::N),
            Open => (CTRL, Key::O),
            Save => (CTRL, Key::S),
            SaveAs => (CTRL_SHIFT, Key::S),
            AutoMap => (CTRL_SHIFT, Key::M),
            ExportDxf => (CTRL_SHIFT, Key::D),
            ExportAi => (CTRL_SHIFT, Key::E),
            PrintMap => (CTRL, Key::P),
            Settings => (CTRL, Key::Comma),
            Quit => (CTRL, Key::Q),
            Undo => (CTRL, Key::Z),
            Redo => (CTRL_SHIFT, Key::Z),
            CopyMap => (CTRL_SHIFT, Key::C),
            SelectAll => (CTRL, Key::A),
            Delete => (Modifiers::NONE, Key::Delete),
            Find => (CTRL, Key::F),
            ZoomIn => (CTRL, Key::Plus),
            ZoomOut => (CTRL, Key::Minus),
            ZoomFit => (CTRL, Key::Num0),
            ToggleBrowser => (CTRL, Key::Num1),
            ToggleInspector => (CTRL, Key::Num2),
            ToggleBottom => (CTRL, Key::Num3),
            Run => (CTRL, Key::R),
            Review => (CTRL_SHIFT, Key::K),
            AutoDesign => (CTRL_ALT, Key::D),
            PlayPause => (Modifiers::NONE, Key::F8),
            Shortcuts => (Modifiers::NONE, Key::F1),
            Escape => (Modifiers::NONE, Key::Escape),
            _ => return None,
        };
        Some(KeyboardShortcut::new(m, k))
    }

    pub fn is_enabled(self, s: &State) -> bool {
        let epanet = s.doc.is_epanet();
        let has_model = !s.doc.model().is_empty();
        let selection = &s.doc.selection;
        match self {
            Undo => s.doc.undo_label().is_some(),
            Redo => s.doc.redo_label().is_some(),
            Delete | ZoomSelection | GroupEdit => !selection.is_empty(),
            ReverseLinks => selection.iter().any(|e| e.kind.is_link()),
            TraceUpstream | TraceDownstream | TraceConnected | ProfileFromHere => {
                s.doc.single_selection().is_some_and(|e| e.kind.is_node() || e.kind.is_link())
            }
            Run => has_model && s.running().is_none(),
            ExportCsv | ExportReport => s.doc.results().is_some(),
            PlayPause => s.periods() > 1,
            FireFlow | Resilience => epanet && has_model,
            ExportWntr => epanet && has_model,
            Patterns | Curves | Controls => true,
            TimeSeries | DesignStorm => !epanet,
            LiftStation | FloodMesh => !epanet && has_model,
            Review | AutoDesign | Altitudes | ExportDxf | ExportKml | ExportGeoJson | ExportGpkg | ExportAi | ExportMap
            | PrintMap | CopyMap | SelectAll | Find | Query | ZoomFit => has_model,
            ClearHighlight => s.highlight.is_some(),
            _ => true,
        }
    }

    /// Only macOS asks, for a menu that is built once.
    #[cfg(target_os = "macos")]
    pub const fn is_switch(self) -> bool {
        matches!(self, ToggleBrowser | ToggleInspector | ToggleBottom | ToggleBasemap)
    }

    /// State of commands that switch something on and off.
    pub fn is_on(self, s: &State) -> Option<bool> {
        Some(match self {
            ToggleBrowser => s.show_browser,
            ToggleInspector => s.show_inspector,
            ToggleBottom => s.show_bottom,
            ToggleBasemap => s.prefs.show_basemap,
            _ => return None,
        })
    }

    /// Text with the affected step where the label alone says too little.
    pub fn menu_text(self, s: &State) -> String {
        let with = |label: Option<&str>| match label {
            Some(l) => format!("{} {}", self.label(), lower_first(l)),
            None => self.label().into(),
        };
        match self {
            Undo => with(s.doc.undo_label()),
            Redo => with(s.doc.redo_label()),
            _ => self.label().into(),
        }
    }

    /// Shortcut as it is printed on the keyboard.
    pub fn keys(self, ctx: &Context) -> Option<String> {
        let text = ctx.format_shortcut(&self.shortcut()?);
        Some(text.replace("Comma", ",").replace("Plus", "+").replace("Minus", "-"))
    }

    /// Menu row. Sends the command and returns true when it was chosen.
    pub fn menu_item(self, ui: &mut Ui, s: &mut State) -> bool {
        let (p, m) = (palette(ui.ctx()), metrics_of(ui.ctx()));
        let enabled = self.is_enabled(s);
        let color = if enabled { p.element_active } else { p.element_disabled };
        let icon = if self.is_on(s) == Some(true) { Icon::CHECK } else { self.icon() };
        let mut b = egui::Button::image_and_text(icon.image(m.icon - 4.0, color), self.menu_text(s)).frame_when_inactive(false);
        if let Some(k) = self.keys(ui.ctx()) {
            b = b.shortcut_text(k);
        }
        let clicked = ui.add_enabled(enabled, b.min_size(egui::vec2(0.0, m.row))).clicked();
        if clicked {
            s.send(self);
        }
        clicked
    }

    /// Commands whose shortcut was pressed. Typing in a field keeps the keys that edit text.
    pub fn pressed(ctx: &Context) -> Vec<Command> {
        // The map and buttons can have the focus too; only text fields keep these keys.
        let typing = ctx.text_edit_focused();
        let text_keys = [Delete, SelectAll, Undo, Redo];
        let candidates = Self::WITH_SHORTCUT.iter().filter(|c| !typing || !text_keys.contains(c));
        ctx.input_mut(|i| {
            let mut pressed: Vec<_> =
                candidates.copied().filter(|c| c.shortcut().is_some_and(|k| i.consume_shortcut(&k))).collect();
            // The key named Delete on a Mac is Backspace.
            if cfg!(target_os = "macos") && !typing && i.consume_key(Modifiers::NONE, Key::Backspace) {
                pressed.push(Delete);
            }
            pressed
        })
    }
}

/// "Add pipe" → "add pipe", but "DXF import" stays.
fn lower_first(s: &str) -> String {
    let mut chars = s.chars();
    match (chars.next(), chars.clone().next()) {
        (Some(a), Some(b)) if b.is_lowercase() => a.to_lowercase().chain(chars).collect(),
        _ => s.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_are_unique_and_complete() {
        let mut seen: Vec<KeyboardShortcut> = Vec::new();
        for c in Command::WITH_SHORTCUT {
            let k = c.shortcut().unwrap_or_else(|| panic!("{c:?} has no shortcut"));
            assert!(!seen.contains(&k), "{c:?}");
            // A shorter set of modifiers that comes first would swallow the longer one.
            let swallowed = seen.iter().any(|o| o.logical_key == k.logical_key && k.modifiers.contains(o.modifiers));
            assert!(!swallowed, "{c:?}");
            seen.push(k);
        }
    }

    #[test]
    fn step_names_read_as_part_of_the_menu_text() {
        assert_eq!(lower_first("Add pipe"), "add pipe");
        assert_eq!(lower_first("DXF import"), "DXF import");
        assert_eq!(lower_first(""), "");
    }
}
