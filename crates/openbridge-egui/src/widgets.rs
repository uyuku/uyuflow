//! OpenBridge components.

use egui::{
    Align, Align2, Color32, Context, CornerRadius, CursorIcon, FontSelection, Frame, Id, InnerResponse, Layout, Margin,
    Rect, Response, RichText, Role, Sense, Stroke, StrokeKind, TextStyle, TextWrapMode, Ui, UiBuilder, Vec2, Widget,
    WidgetInfo, WidgetText, vec2,
};

use crate::icons::Icon;
use crate::theme::{Palette, Style, metrics, palette, semibold};

/// OpenBridge button variants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Variant {
    /// The main action of a view.
    Raised,
    #[default]
    Normal,
    /// Toolbars and secondary actions.
    Flat,
}

/// Button with an optional icon; shows only the icon when the label is empty.
#[must_use = "add it with `ui.add`"]
pub struct Button {
    label: String,
    icon: Option<Icon>,
    trailing: Option<Icon>,
    variant: Variant,
    selected: Option<bool>,
    min_width: f32,
    /// Name for screen readers when there is no visible label.
    name: String,
}

impl Button {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            icon: None,
            trailing: None,
            variant: Variant::Normal,
            selected: None,
            min_width: 0.0,
            name: String::new(),
        }
    }

    pub fn raised(label: impl Into<String>) -> Self {
        Self::new(label).variant(Variant::Raised)
    }

    pub fn flat(label: impl Into<String>) -> Self {
        Self::new(label).variant(Variant::Flat)
    }

    /// Icon-only toolbar button; `name` is its tooltip and accessible name.
    pub fn icon_only(icon: Icon, name: impl Into<String>) -> Self {
        Self { name: name.into(), ..Self::flat("").icon(icon) }
    }

    /// Icon-only button without an icon, for callers that draw their own symbol on it.
    pub fn blank(name: impl Into<String>) -> Self {
        Self { name: name.into(), ..Self::flat("") }
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn trailing(mut self, icon: Icon) -> Self {
        self.trailing = Some(icon);
        self
    }

    pub fn variant(mut self, variant: Variant) -> Self {
        self.variant = variant;
        self
    }

    /// Makes it a button that stays down. Screen readers then announce it as switched on or off.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = Some(selected);
        self
    }

    pub fn min_width(mut self, width: f32) -> Self {
        self.min_width = width;
        self
    }
}

impl Widget for Button {
    fn ui(self, ui: &mut Ui) -> Response {
        let (p, m) = (palette(ui.ctx()), metrics(ui.ctx()));
        let has_label = !self.label.is_empty();
        let galley = has_label.then(|| {
            let text = if self.variant == Variant::Raised { semibold(&self.label) } else { RichText::new(&self.label) };
            WidgetText::from(text).into_galley(ui, Some(TextWrapMode::Extend), f32::INFINITY, TextStyle::Button)
        });
        let pad = if has_label { 10.0 } else { (m.control - m.icon) / 2.0 };
        let gap = 6.0;
        let text_width = galley.as_ref().map_or(0.0, |g| g.size().x);
        let icons = [self.icon, self.trailing].iter().flatten().count() as f32;
        let content = text_width + icons * m.icon + if has_label { icons * gap } else { 0.0 };
        let size = vec2((content + 2.0 * pad).max(self.min_width).max(m.control), m.control);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        let enabled = ui.is_enabled();
        response.widget_info(|| {
            let name = if has_label { &self.label } else { &self.name };
            match self.selected {
                Some(on) => WidgetInfo::selected(Role::Button, enabled, on, name),
                None => WidgetInfo::labeled(Role::Button, enabled, name),
            }
        });
        if ui.is_rect_visible(rect) {
            let style: &Style = match self.variant {
                _ if self.selected == Some(true) => &p.selected,
                Variant::Raised => &p.raised,
                Variant::Normal => &p.normal,
                Variant::Flat => &p.flat,
            };
            let (bg, border, on) = style.at(enabled, response.hovered(), response.is_pointer_button_down_on());
            ui.painter().rect(rect, 4.0, bg, Stroke::new(1.0, border), StrokeKind::Inside);
            focus_ring(ui, &response, rect);
            let mut x = rect.center().x - content / 2.0;
            let icon = |i: Icon, x: &mut f32| {
                let r = Rect::from_min_size(egui::pos2(*x, rect.center().y - m.icon / 2.0), Vec2::splat(m.icon));
                i.paint(ui, r, on);
                *x += m.icon + gap;
            };
            if let Some(i) = self.icon {
                icon(i, &mut x);
            }
            if let Some(g) = galley {
                ui.painter().galley(egui::pos2(x, rect.center().y - g.size().y / 2.0), g, on);
                x += text_width + gap;
            }
            if let Some(i) = self.trailing {
                icon(i, &mut x);
            }
        }
        if !self.name.is_empty() { response.on_hover_text(self.name) } else { response }
    }
}

fn focus_ring(ui: &Ui, response: &Response, rect: Rect) {
    if response.has_focus() {
        let stroke = Stroke::new(2.0, palette(ui.ctx()).border_focus);
        ui.painter().rect_stroke(rect.expand(1.0), 5.0, stroke, StrokeKind::Outside);
    }
}

/// OpenBridge toggle switch with its label.
pub fn switch(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    let p = palette(ui.ctx());
    let galley = WidgetText::from(label).into_galley(ui, None, ui.available_width() - 44.0, TextStyle::Body);
    let track = vec2(34.0, 18.0);
    let size = vec2(track.x + 8.0 + galley.size().x, galley.size().y.max(metrics(ui.ctx()).control));
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, enabled, *on, label));
    if ui.is_rect_visible(rect) {
        let t = ui.ctx().animate_bool(response.id, *on);
        let style = if *on { &p.selected } else { &p.indent };
        let (bg, border, _) = style.at(enabled, response.hovered(), false);
        let r = Rect::from_min_size(egui::pos2(rect.left(), rect.center().y - track.y / 2.0), track);
        ui.painter().rect(r, 9.0, bg, Stroke::new(1.0, border), StrokeKind::Inside);
        let x = egui::lerp(r.left() + 9.0..=r.right() - 9.0, t);
        let thumb = if *on { p.selected.on[0] } else { p.element_neutral };
        ui.painter().circle_filled(egui::pos2(x, r.center().y), 6.0, thumb);
        focus_ring(ui, &response, r);
        let color = if enabled { p.element_active } else { p.element_disabled };
        ui.painter().galley(egui::pos2(r.right() + 8.0, rect.center().y - galley.size().y / 2.0), galley, color);
    }
    response
}

/// Toggle button group: one choice out of a few.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, &str)]) -> bool {
    let p = palette(ui.ctx());
    let mut changed = false;
    Frame::new().fill(p.indent.background.0[0]).stroke(Stroke::new(1.0, p.indent.border.0[0])).corner_radius(4).show(
        ui,
        |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.horizontal(|ui| {
                for (v, label) in options {
                    let selected = *value == *v;
                    if ui.add(Button::flat(*label).selected(selected)).clicked() && !selected {
                        *value = *v;
                        changed = true;
                    }
                }
            });
        },
    );
    changed
}

/// Drop-down for one of several values. Returns true when the choice changed.
pub fn choice<T: PartialEq + Clone>(
    ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, value: &mut T, options: impl IntoIterator<Item = T>,
    name: impl Fn(&T) -> String,
) -> bool {
    let before = value.clone();
    let width = (ui.available_width() - 4.0).clamp(60.0, 280.0);
    egui::ComboBox::from_id_salt(id).selected_text(name(value)).width(width).truncate().height(360.0).show_ui(ui, |ui| {
        for o in options {
            let text = name(&o);
            ui.selectable_value(value, o, text);
        }
    });
    *value != before
}

/// Tells screen readers about one of several entries, such as a tab. egui reports it as switched on or off, which Windows does
/// not accept for these roles, so the entry could not be selected.
pub fn announce_choice(r: &Response, role: Role, selected: bool, label: &str) {
    r.widget_info(|| WidgetInfo::selected(role, true, selected, label));
    r.ctx.accesskit_node_builder(r.id, |n| {
        n.clear_toggled();
        n.set_selected(selected);
    });
}

/// Tab row with an underline below the open tab.
pub fn tabs<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, Option<Icon>, &str)]) -> bool {
    let (p, m) = (palette(ui.ctx()), metrics(ui.ctx()));
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for (v, icon, label) in options {
            let selected = *value == *v;
            let text = if selected { semibold(*label) } else { RichText::new(*label) };
            let g = WidgetText::from(text).into_galley(ui, Some(TextWrapMode::Extend), f32::INFINITY, TextStyle::Button);
            let icon_w = if icon.is_some() { m.icon + 6.0 } else { 0.0 };
            let (rect, r) = ui.allocate_exact_size(vec2(g.size().x + icon_w + 20.0, m.control + 4.0), Sense::click());
            announce_choice(&r, Role::Tab, selected, label);
            let (bg, _, _) = p.flat.at(true, r.hovered(), r.is_pointer_button_down_on());
            ui.painter().rect_filled(rect, CornerRadius { nw: 4, ne: 4, sw: 0, se: 0 }, bg);
            let color = if selected { p.element_active } else { p.element_neutral };
            let mut x = rect.left() + 10.0;
            if let Some(i) = icon {
                let at = egui::pos2(x, rect.center().y - m.icon / 2.0);
                i.paint(ui, Rect::from_min_size(at, Vec2::splat(m.icon)), color);
                x += icon_w;
            }
            ui.painter().galley(egui::pos2(x, rect.center().y - g.size().y / 2.0), g, color);
            if selected {
                let line = Rect::from_min_max(egui::pos2(rect.left(), rect.bottom() - 3.0), rect.right_bottom());
                ui.painter().rect_filled(line, 1.0, p.selected.background.0[0]);
            }
            focus_ring(ui, &r, rect);
            if r.clicked() && !selected {
                *value = *v;
                changed = true;
            }
        }
    });
    changed
}

/// OpenBridge alert categories, plus the two states without an alert.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    Ok,
    Info,
    Caution,
    Warning,
    Alarm,
}

impl Severity {
    /// Each category has its own shape as well as its colour.
    pub const fn icon(self) -> Icon {
        match self {
            Self::Ok => Icon::PASSED,
            Self::Info => Icon::INFO,
            Self::Caution => Icon::CAUTION,
            Self::Warning => Icon::WARNING,
            Self::Alarm => Icon::ERROR,
        }
    }

    pub fn color(self, p: &Palette) -> Color32 {
        match self {
            Self::Ok => p.running_fill,
            Self::Info => p.blue[4],
            Self::Caution => p.caution_outline,
            Self::Warning => p.warning_outline,
            Self::Alarm => p.alarm,
        }
    }
}

/// Message with its category icon, wrapped to the available width.
pub fn message(ui: &mut Ui, severity: Severity, text: impl Into<WidgetText>) -> Response {
    let (p, m) = (palette(ui.ctx()), metrics(ui.ctx()));
    let color = severity.color(p);
    Frame::new()
        .fill(p.container_section)
        .stroke(Stroke::new(1.0, p.border_outline))
        .corner_radius(4)
        .inner_margin(Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.add(severity.icon().image(m.icon, color));
                let text_w = (ui.available_width() - 2.0).max(40.0);
                ui.allocate_ui(vec2(text_w, 0.0), |ui| {
                    ui.set_max_width(text_w);
                    ui.add(egui::Label::new(text).wrap().selectable(true));
                });
            });
        })
        .response
}

/// Small filled tag.
pub fn tag(ui: &mut Ui, severity: Severity, text: &str) -> Response {
    let p = palette(ui.ctx());
    let (bg, fg) = match severity {
        Severity::Ok => (p.running_fill, p.on_running_fill),
        Severity::Info => (p.selected.background.0[0], p.selected.on[0]),
        Severity::Caution => (p.caution, p.on_caution),
        Severity::Warning => (p.warning, p.on_warning),
        Severity::Alarm => (p.alarm, p.on_alarm),
    };
    let g = WidgetText::from(semibold(text)).into_galley(ui, Some(TextWrapMode::Extend), f32::INFINITY, TextStyle::Small);
    let (rect, r) = ui.allocate_exact_size(g.size() + vec2(12.0, 4.0), Sense::hover());
    ui.painter().rect_filled(rect, 3.0, bg);
    ui.painter().galley(rect.min + vec2(6.0, 2.0), g, fg);
    r
}

/// Card with a title.
pub fn card<R>(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui) -> R) -> InnerResponse<R> {
    let p = palette(ui.ctx());
    Frame::new()
        .fill(p.container_global)
        .stroke(Stroke::new(1.0, p.border_outline))
        .corner_radius(6)
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if !title.is_empty() {
                ui.label(semibold(title));
                ui.add_space(2.0);
            }
            add(ui)
        })
}

/// Heading of a group of rows inside a panel.
pub fn section(ui: &mut Ui, title: &str) {
    let p = palette(ui.ctx());
    ui.add_space(4.0);
    ui.label(semibold(title).color(p.element_neutral).text_style(TextStyle::Small));
    let y = ui.cursor().top();
    ui.painter().hline(ui.max_rect().x_range(), y, Stroke::new(1.0, p.border_divider));
    ui.add_space(4.0);
}

/// Instrument readout: label, large value, unit.
pub fn readout(ui: &mut Ui, label: &str, value: &str, unit: &str) -> Response {
    let p = palette(ui.ctx());
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.label(RichText::new(label).small().color(p.element_neutral));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.label(semibold(value).size(20.0).color(p.enhanced_secondary));
            ui.label(RichText::new(unit).small().color(p.element_neutral));
        });
    })
    .response
}

/// Label on the left, editor on the right, aligned over all rows of a form.
pub fn property<R>(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    let p = palette(ui.ctx());
    let width = (ui.available_width() * 0.44).min(210.0);
    ui.horizontal(|ui| {
        let height = metrics(ui.ctx()).control;
        let (rect, r) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        let mut child = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)));
        let shown = child.add(egui::Label::new(RichText::new(label).color(p.element_neutral)).truncate());
        shown.union(r);
        let rest = (ui.available_width() - 2.0).max(40.0);
        ui.allocate_ui(vec2(rest, height), |ui| {
            ui.set_max_width(rest);
            ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);
            add(ui)
        })
        .inner
    })
    .inner
}

/// What a dialog's footer reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DialogAction {
    #[default]
    None,
    Accept,
    Close,
}

/// Movable dialog window with a header, scrolling content and a footer with the main action.
pub struct Dialog<'a> {
    pub title: &'a str,
    pub icon: Icon,
    pub size: Vec2,
    /// Label of the main action; `None` shows only "Close".
    pub accept: Option<&'a str>,
    pub accept_enabled: bool,
    /// The main action leaves the dialog open, so there is nothing to cancel.
    pub stays: bool,
    /// Opens at the right edge, because it is used together with what lies behind it.
    pub beside: bool,
}

/// Area of the dialog that was drawn last, if one is open.
pub fn dialog_rect(ctx: &Context) -> Option<Rect> {
    let (pass, rect) = ctx.data(|d| d.get_temp::<(u64, Rect)>(Id::unique("dialog-rect")))?;
    (ctx.cumulative_pass_nr() <= pass + 2).then_some(rect)
}

impl<'a> Dialog<'a> {
    pub fn new(title: &'a str, icon: Icon, size: [f32; 2]) -> Self {
        Self { title, icon, size: size.into(), accept: None, accept_enabled: true, stays: false, beside: false }
    }

    pub fn accept(mut self, label: &'a str, enabled: bool) -> Self {
        (self.accept, self.accept_enabled) = (Some(label), enabled);
        self
    }

    pub fn stays_open(mut self) -> Self {
        self.stays = true;
        self
    }

    pub fn beside(mut self) -> Self {
        self.beside = true;
        self
    }

    pub fn show(self, ctx: &Context, content: impl FnOnce(&mut Ui)) -> DialogAction {
        self.show_with_footer(ctx, content, |_| {})
    }

    /// `footer` adds controls to the left of the standard buttons.
    pub fn show_with_footer(
        self, ctx: &Context, content: impl FnOnce(&mut Ui), footer: impl FnOnce(&mut Ui),
    ) -> DialogAction {
        let (p, m) = (palette(ctx), metrics(ctx));
        // The top bar stays free: it moves and closes the window.
        let mut screen = ctx.content_rect().shrink(16.0);
        screen.min.y = ctx.content_rect().top() + m.top_bar + 6.0;
        let size = self.size.min(screen.size());
        let mut action = DialogAction::None;
        let frame = Frame::new()
            .fill(p.container_global)
            .stroke(Stroke::new(1.0, p.border_outline))
            .corner_radius(8)
            .shadow(ctx.global_style().visuals.window_shadow);
        if !self.beside {
            let mut scrim = ctx.content_rect();
            scrim.min.y = ctx.content_rect().top() + m.top_bar;
            egui::Area::new(Id::unique(("dialog-scrim", self.title)))
                .order(egui::Order::Middle)
                .fixed_pos(scrim.min)
                .interactable(true)
                .show(ctx, |ui| {
                    let (r, _) = ui.allocate_exact_size(scrim.size(), Sense::click_and_drag());
                    ui.painter().rect_filled(r, 0.0, Color32::from_black_alpha(75));
                });
        }
        let top_left = if self.beside {
            egui::pos2(
                (screen.right() - size.x).max(screen.left()),
                (screen.center().y - size.y * 0.5).max(screen.top()),
            )
        } else {
            egui::pos2(
                (screen.center().x - size.x * 0.5).max(screen.left()),
                (screen.center().y - size.y * 0.5).max(screen.top()),
            )
        };
        let window = egui::Window::new(self.title)
            .id(Id::unique(("dialog", self.title)))
            .title_bar(false)
            .frame(frame)
            .collapsible(false)
            .movable(false)
            .resizable(false)
            .fixed_size(size)
            .fixed_pos(top_left)
            .constrain_to(screen)
            .show(ctx, |ui| {
                ui.set_min_size(vec2(ui.available_width(), 0.0));
                egui::Panel::top("header")
                    .frame(Frame::new().inner_margin(Margin { left: 14, right: 6, top: 6, bottom: 6 }))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.add(self.icon.image(m.icon, p.element_active));
                            ui.label(semibold(self.title).text_style(TextStyle::Heading));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.add(Button::icon_only(Icon::CLOSE, "Close (Esc)")).clicked() {
                                    action = DialogAction::Close;
                                }
                            });
                        });
                    });
                egui::Panel::bottom("footer").frame(Frame::new().inner_margin(Margin::symmetric(14, 8))).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        footer(ui);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if let Some(label) = self.accept {
                                let b = Button::raised(label).min_width(96.0);
                                if ui.add_enabled(self.accept_enabled, b).clicked() {
                                    action = DialogAction::Accept;
                                }
                            }
                            let label = if self.accept.is_some() && !self.stays { "Cancel" } else { "Close" };
                            if ui.add(Button::new(label).min_width(80.0)).clicked() {
                                action = DialogAction::Close;
                            }
                        });
                    });
                });
                egui::CentralPanel::default().frame(Frame::new().inner_margin(Margin::symmetric(14, 10))).show(ui, |ui| {
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, content);
                });
            });
        if let Some(w) = window {
            if !self.beside {
                ctx.move_to_top(w.response.layer_id);
            }
            let drawn = (ctx.cumulative_pass_nr(), w.response.rect);
            ctx.data_mut(|d| d.insert_temp(Id::unique("dialog-rect"), drawn));
        }
        action
    }
}

/// Text field with a leading search icon and a clear button.
pub fn search_field(ui: &mut Ui, text: &mut String, hint: &str) -> Response {
    let (p, m) = (palette(ui.ctx()), metrics(ui.ctx()));
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), m.control), Sense::hover());
    let (bg, border, _) = p.normal.at(true, false, false);
    ui.painter().rect(rect, 4.0, bg, Stroke::new(1.0, border), StrokeKind::Inside);
    let icon = Rect::from_center_size(egui::pos2(rect.left() + 4.0 + m.icon / 2.0, rect.center().y), Vec2::splat(m.icon));
    Icon::SEARCH.paint(ui, icon, p.element_inactive);
    let clear = Rect::from_center_size(egui::pos2(rect.right() - m.control / 2.0, rect.center().y), Vec2::splat(m.icon));
    let inner = Rect::from_min_max(egui::pos2(icon.right() + 2.0, rect.top()), egui::pos2(clear.left(), rect.bottom()));
    let font = FontSelection::from(TextStyle::Body);
    let edit = egui::TextEdit::singleline(text).hint_text(hint).font(font).frame(Frame::NONE).align(Align2::LEFT_CENTER);
    let mut r = ui.put(inner, edit);
    ui.ctx().accesskit_node_builder(r.id, |n| n.set_label(hint));
    if r.has_focus() {
        ui.painter().rect_stroke(rect, 4.0, Stroke::new(2.0, p.border_focus), StrokeKind::Inside);
    }
    if !text.is_empty() {
        let c = ui.interact(clear, r.id.with("clear"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        c.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Clear the search"));
        Icon::CLOSE.paint(ui, clear.shrink(3.0), if c.hovered() { p.element_active } else { p.element_inactive });
        if c.clicked() {
            text.clear();
            r.mark_changed();
        }
    }
    r
}

/// Progress with a label; `None` = unknown length.
pub fn progress(ui: &mut Ui, fraction: Option<f32>, label: &str) {
    let p = palette(ui.ctx());
    ui.label(label);
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
    r.widget_info(|| WidgetInfo::labeled(Role::ProgressIndicator, true, label));
    ui.painter().rect_filled(rect, 3.0, p.indent.border.0[0]);
    let (from, to) = match fraction {
        Some(f) => (0.0, f.clamp(0.0, 1.0)),
        None => {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
            let t = (ui.input(|i| i.time) % 1.6 / 1.6) as f32 * 1.3 - 0.3;
            (t.max(0.0), (t + 0.3).min(1.0))
        }
    };
    let x = |t| egui::lerp(rect.x_range(), t);
    let bar = Rect::from_x_y_ranges(x(from)..=x(to), rect.y_range());
    ui.painter().rect_filled(bar, 3.0, p.selected.background.0[0]);
}
