//! The window: layout, commands, dialogs and notices.

use egui::{Align2, Context, Frame, Margin, Order, Stroke, Ui, ViewportCommand, vec2};
use openbridge_egui::{Button, Icon, Severity, Theme, palette};

use crate::canvas::Canvas;
use crate::command::Command;
use crate::dialogs::{self, DialogView};
use crate::files::{Next, Recovery};
use crate::panels::browser::{Browser, tool_rail};
use crate::panels::{bottom::Bottom, inspector::Inspector, status_bar, time_bar, top_bar};
use crate::prefs::Prefs;
use crate::state::{BottomTab, State, Tool};
use crate::window_bar::{self, WindowBar};
use crate::{edit, trace};

pub struct App {
    pub state: State,
    pub canvas: Canvas,
    browser: Browser,
    inspector: Inspector,
    bottom: Bottom,
    dialogs: Vec<Box<dyn DialogView>>,
    applied: Option<(Theme, f32)>,
    title: String,
    saved_prefs: Prefs,
    #[cfg(target_os = "macos")]
    system_menu: Option<crate::menu::system::SystemMenu>,
}

impl App {
    /// `prefs` are kept in memory only when they are given, as in tests.
    pub fn new(ctx: &Context, prefs: Option<Prefs>) -> Self {
        openbridge_egui::theme::install(ctx);
        // Ctrl and plus or minus zoom the map; the size of the interface is a setting.
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        let prefs = prefs.unwrap_or_else(Prefs::load);
        Self {
            state: State::new(ctx, prefs.clone()),
            canvas: Canvas::default(),
            browser: Browser::default(),
            inspector: Inspector::default(),
            bottom: Bottom::default(),
            dialogs: Vec::new(),
            applied: None,
            title: String::new(),
            saved_prefs: prefs,
            #[cfg(target_os = "macos")]
            system_menu: None,
        }
    }

    /// Puts the menus into the menu bar of the system.
    #[cfg(target_os = "macos")]
    pub fn install_system_menu(&mut self, ctx: &Context) {
        match crate::menu::system::SystemMenu::install(ctx) {
            Ok(m) => self.system_menu = Some(m),
            Err(e) => {
                // Then the window shows them, as on other systems.
                self.state.window_bar = crate::window_bar::WindowBar::Own;
                self.state.toast(Severity::Caution, format!("The menu bar could not be filled: {e}"));
            }
        }
    }

    #[cfg(target_os = "macos")]
    fn update_system_menu(&mut self) {
        use crate::menu::system::Choice;
        let Some(menu) = &mut self.system_menu else { return };
        for c in menu.chosen() {
            match c {
                // A key can still arrive for an entry that was just switched off.
                Choice::Do(Command::Quit) => self.state.send(Command::Quit),
                Choice::Do(c) if self.dialogs.is_empty() && c.is_enabled(&self.state) => self.state.send(c),
                Choice::Open(path) if self.dialogs.is_empty() => self.state.leave_for(Next::OpenPath(path)),
                _ => {}
            }
        }
        menu.sync(&self.state, !self.dialogs.is_empty());
    }

    /// Looks for unsaved work of an earlier run.
    pub fn start_recovery(&mut self) {
        let (recovery, found) = Recovery::start();
        self.state.recovery = recovery;
        if !found.is_empty() {
            self.state.open(dialogs::recovered::RecoveredWork::new(found));
        }
    }

    fn apply_theme(&mut self, ctx: &Context) {
        let wanted = (self.state.prefs.theme, self.state.prefs.ui_scale.clamp(0.6, 3.0));
        if self.applied != Some(wanted) {
            wanted.0.apply(ctx);
            ctx.set_zoom_factor(wanted.1);
            self.applied = Some(wanted);
        }
    }

    /// Work that does not draw: background results, shortcuts, dropped files, closing.
    pub fn update(&mut self, ctx: &Context) {
        self.apply_theme(ctx);
        self.state.update();
        let modal = !self.dialogs.is_empty();
        let picking = self.state.is_picking();
        for c in Command::pressed(ctx) {
            // Behind a dialog only Esc works, and it closes the dialog. A dialog that waits for a choice on the map is
            // hidden, and Esc brings it back.
            match (modal, c) {
                (true, Command::Escape | Command::ZoomIn | Command::ZoomOut | Command::ZoomFit) if picking => {
                    self.state.send(c);
                }
                (true, Command::Quit) => self.state.send(Command::Quit),
                (true, Command::Escape) => _ = self.dialogs.pop(),
                (false, _) if c.is_enabled(&self.state) => self.state.send(c),
                _ => {}
            }
        }
        #[cfg(target_os = "macos")]
        self.update_system_menu();
        let dropped: Vec<_> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_owned()).collect());
        if let Some(path) = dropped.into_iter().next() {
            self.state.drop_file(path);
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.state.quit {
            if self.state.doc.is_dirty() && !self.state.doc.model().is_empty() {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.state.leave_for(Next::Quit);
            } else {
                self.state.quit = true;
            }
        }
        while let Some(c) = self.state.commands.pop_front() {
            self.execute(ctx, c);
        }
        for d in std::mem::take(&mut self.state.new_dialogs) {
            if !self.dialogs.iter().any(|o| o.name() == d.name()) {
                self.dialogs.push(d);
            }
        }
        let title = format!("{}{} – uyuflow", if self.state.doc.is_dirty() { "• " } else { "" }, self.state.doc.file_stem());
        if title != self.title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.title = title;
        }
        // Not while a slider moves: this writes a file.
        if self.state.prefs != self.saved_prefs && !ctx.input(|i| i.pointer.any_down()) {
            self.save_prefs();
        }
    }

    #[cfg(test)]
    pub fn map_svg(&self) -> String {
        self.canvas.svg(&self.state)
    }

    fn save_prefs(&mut self) {
        self.saved_prefs = self.state.prefs.clone();
        if !cfg!(test)
            && let Err(e) = self.saved_prefs.save()
        {
            self.state.toast(Severity::Caution, format!("Settings could not be saved: {e}"));
        }
    }

    pub fn draw(&mut self, ui: &mut Ui) {
        let s = &mut self.state;
        top_bar::show(ui, s);
        status_bar::show(ui, s);
        time_bar::show(ui, s);
        tool_rail(ui, s);
        // In narrow windows the map comes first, then the properties.
        let room = ui.available_width();
        let inspector = s.show_inspector && room > 620.0;
        if s.show_browser && room > if inspector { 860.0 } else { 520.0 } {
            self.browser.show(ui, s);
        }
        if inspector {
            self.inspector.show(ui, s);
        }
        if s.show_bottom {
            self.bottom.show(ui, s);
        }
        egui::CentralPanel::default().frame(Frame::NONE).show(ui, |ui| self.canvas.show(ui, s));
        let ctx = ui.ctx().clone();
        // Taken out while they run, because each gets the whole state.
        if !s.is_picking() {
            let mut open = std::mem::take(&mut self.dialogs);
            open.retain_mut(|d| d.show(&ctx, s));
            self.dialogs = open;
        }
        toasts(&ctx, s);
        drop_hint(&ctx);
        if s.window_bar == WindowBar::Own {
            window_bar::resize_edges(&ctx);
        }
    }

    fn execute(&mut self, ctx: &Context, c: Command) {
        use Command::*;
        let s = &mut self.state;
        if !c.is_enabled(s) {
            return;
        }
        match c {
            NewProject => s.leave_for(Next::NewProject),
            Open => s.leave_for(Next::Open),
            Samples => s.leave_for(Next::Samples),
            Quit => s.leave_for(Next::Quit),
            Save => s.save(None),
            SaveAs => s.save_as(None),
            Undo | Redo => {
                let step = if c == Undo { s.doc.undo() } else { s.doc.redo() };
                if let Some(label) = step {
                    s.toast(Severity::Info, format!("{}: {label}", if c == Undo { "Undone" } else { "Redone" }));
                }
                s.draft.clear();
            }
            Delete => {
                let asked = s.doc.selection.len();
                let n = s.doc.delete_selection();
                if n > asked {
                    s.toast(Severity::Info, format!("{n} elements deleted, including the links of deleted nodes"));
                }
            }
            SelectAll => {
                let (nodes, links) = (s.scene.nodes.iter(), s.scene.links.iter());
                let all = nodes.map(|n| (n.kind, &n.id)).chain(links.map(|l| (l.kind, &l.id)));
                let areas = s.scene.areas.iter().map(|a| (crate::element::Kind::Subcatchment, &a.id));
                let marks = s.scene.marks.iter().map(|m| (m.kind, &m.id));
                let all = all.chain(areas).chain(marks).map(|(k, id)| crate::element::Element::new(k, id.as_str())).collect();
                s.doc.selection = all;
            }
            ReverseLinks => {
                let links: Vec<_> = s.doc.selection.iter().filter(|e| e.kind.is_link()).cloned().collect();
                edit::reverse(s, &links);
            }
            Find => {
                s.show_browser = true;
                self.browser.focus_search = true;
            }
            ZoomIn => s.view.zoom(1.3, s.view.rect.center()),
            ZoomOut => s.view.zoom(1.0 / 1.3, s.view.rect.center()),
            ZoomFit => s.fit_requested = true,
            ZoomSelection => {
                if let Some(b) = crate::canvas::extent_of(s, &s.doc.selection) {
                    s.view.fit(b, s.view.rect.size().min_elem() * 0.25);
                }
            }
            ToggleBrowser => s.show_browser = !s.show_browser,
            ToggleInspector => s.show_inspector = !s.show_inspector,
            ToggleBottom => s.show_bottom = !s.show_bottom,
            ToggleBasemap => {
                s.prefs.show_basemap = !s.prefs.show_basemap;
                if s.prefs.show_basemap && s.doc.crs().is_none() {
                    s.toast(Severity::Caution, "The street map needs the coordinate system of the drawing");
                    s.send(Coordinates);
                }
            }
            Run => s.start_run(),
            PlayPause => s.playback.playing = !s.playback.playing,
            TraceUpstream | TraceDownstream | TraceConnected => trace::run(s, c),
            ClearHighlight => s.highlight = None,
            Chart | Table | Profile | Report | ProfileFromHere => {
                s.show_bottom = true;
                s.bottom_tab = match c {
                    Chart => BottomTab::Chart,
                    Table => BottomTab::Table,
                    Report => BottomTab::Report,
                    _ => BottomTab::Profile,
                };
                if c == ProfileFromHere {
                    self.bottom.profile.start_from_selection(s);
                }
            }
            CopyMap | ExportMap | PrintMap => self.canvas.capture(ctx, s, c),
            Escape => {
                if s.pick.take().is_some() || !s.draft.is_empty() {
                    s.draft.clear();
                } else if s.tool != Tool::Select {
                    s.set_tool(Tool::Select);
                } else if s.highlight.is_some() {
                    s.highlight = None;
                } else {
                    s.doc.selection.clear();
                }
            }
            _ => dialogs::open(s, c),
        }
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        self.update(ctx);
        // Tests cannot answer a native dialog.
        if !cfg!(test) {
            self.state.show_file_dialog(frame);
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.draw(ui);
    }

    fn on_exit(&mut self) {
        self.save_prefs();
        self.state.recovery.discard();
    }
}

fn toasts(ctx: &Context, s: &mut State) {
    let p = palette(ctx);
    let mut closed = None;
    // Over the title while a dialog is open, else above the scale of the map: never over buttons or the legend.
    let (at, pivot) = match openbridge_egui::dialog_rect(ctx) {
        Some(_) => (ctx.content_rect().center_top() + vec2(0.0, 2.0), Align2::CENTER_TOP),
        None => (s.view.rect.right_bottom() - vec2(10.0, 48.0), Align2::RIGHT_BOTTOM),
    };
    egui::Area::new(egui::Id::unique("toasts")).order(Order::Foreground).pivot(pivot).fixed_pos(at).show(ctx, |ui| {
        for (i, t) in s.toasts.iter().enumerate() {
            let frame = Frame::new()
                .fill(p.container_global)
                .stroke(Stroke::new(1.0, p.border_outline))
                .shadow(ctx.global_style().visuals.popup_shadow)
                .corner_radius(6)
                .inner_margin(Margin { left: 10, right: 4, top: 4, bottom: 4 });
            frame.show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add(t.severity.icon().image(20.0, t.severity.color(p)));
                    let width = 300.0_f32.min(ctx.content_rect().width() - 120.0);
                    let font = egui::TextStyle::Body.resolve(ui.style());
                    let text = ui.painter().layout(t.text.clone(), font, p.element_active, width);
                    let (r, response) = ui.allocate_exact_size(text.size(), egui::Sense::hover());
                    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &t.text));
                    ui.painter().galley(r.min, text, p.element_active);
                    if ui.add(Button::icon_only(Icon::CLOSE, "Dismiss")).clicked() {
                        closed = Some(i);
                    }
                });
            });
        }
    });
    if let Some(i) = closed {
        s.toasts.remove(i);
    }
}

fn drop_hint(ctx: &Context) {
    if ctx.input(|i| i.raw.hovered_files.is_empty()) {
        return;
    }
    let p = palette(ctx);
    let painter = ctx.layer_painter(egui::LayerId::new(Order::Foreground, egui::Id::unique("drop")));
    let rect = ctx.content_rect();
    painter.rect_filled(rect, 0.0, p.container_backdrop.gamma_multiply(0.6));
    let font = egui::FontId::new(22.0, openbridge_egui::theme::semibold_family());
    painter.text(rect.center(), Align2::CENTER_CENTER, "Drop to open or import", font, p.element_active);
}
