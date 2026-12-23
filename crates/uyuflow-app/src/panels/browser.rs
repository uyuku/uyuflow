//! Drawing tools and the list of elements.

use std::collections::BTreeSet;

use egui::{Frame, Margin, RichText, ScrollArea, Sense, Ui};
use openbridge_egui::{Button, Icon, metrics_of, palette, search_field, semibold};

use super::panel_frame;
use crate::command::Command;
use crate::document::{Document, Model};
use crate::element::{Element, Kind};
use crate::state::{State, Tool};

#[derive(Default)]
pub struct Browser {
    kind: Option<Kind>,
    filter: String,
    /// Elements of `kind` that match `filter`, for the model revision in `key`.
    list: Vec<Element>,
    key: Option<(u64, Kind, String)>,
    /// Selection the list last scrolled to.
    shown: Option<Element>,
    pub focus_search: bool,
}

pub fn tool_rail(ui: &mut Ui, s: &mut State) {
    let (p, m) = (palette(ui.ctx()), metrics_of(ui.ctx()));
    let frame = Frame::new().fill(p.container_background).inner_margin(Margin::symmetric(6, 8));
    egui::Panel::left("tools").exact_size(m.control + 13.0).resizable(false).frame(frame).show(ui, |ui| {
        ScrollArea::vertical().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let fixed = [
                (Tool::Select, Icon::CURSOR_POINTER, "Select and move"),
                (Tool::Pan, Icon::PAN, "Pan (or drag with the right button)"),
                (Tool::Lasso, Icon::LASSO, "Select by drawing an area"),
                (Tool::Measure, Icon::MEASURE, "Measure length and area"),
            ];
            for (tool, icon, name) in fixed {
                if ui.add(Button::icon_only(icon, name).selected(s.tool == tool)).clicked() {
                    s.set_tool(tool);
                }
            }
            ui.separator();
            for k in s.doc.model().kinds() {
                let tool = Tool::Add(*k);
                // The symbol of the map, drawn over an empty button.
                let r = ui.add(Button::blank(format!("Add {}", k.name().to_lowercase())).selected(s.tool == tool));
                let style = if s.tool == tool { &p.selected } else { &p.flat };
                let at = egui::Rect::from_center_size(r.rect.center(), egui::Vec2::splat(m.icon));
                kind_icon(ui, *k, at, style.on[0]);
                if r.clicked() {
                    s.set_tool(if s.tool == tool { Tool::Select } else { tool });
                }
            }
        });
    });
}

/// The map symbol of an element kind in one colour.
pub fn kind_icon(ui: &Ui, kind: Kind, rect: egui::Rect, color: egui::Color32) {
    use egui::{Shape, Stroke, vec2};
    let (c, r) = (rect.center(), rect.width() / 2.0);
    let line = Stroke::new(1.6, color);
    let at = |x: f32, y: f32| c + vec2(x, y) * r;
    let ring = |x, y, size| ui.painter().circle_stroke(at(x, y), size * r, line);
    let seg = |a: (f32, f32), b: (f32, f32)| ui.painter().line_segment([at(a.0, a.1), at(b.0, b.1)], line);
    let poly = |pts: &[(f32, f32)], fill: bool| {
        let pts = pts.iter().map(|(x, y)| at(*x, *y)).collect();
        let shape = if fill { Shape::convex_polygon(pts, color, Stroke::NONE) } else { Shape::closed_line(pts, line) };
        ui.painter().add(shape)
    };
    match kind {
        Kind::Junction => _ = ui.painter().circle_filled(c, 0.42 * r, color),
        Kind::Manhole => _ = (ring(0.0, 0.0, 0.68), ring(0.0, 0.0, 0.32)),
        Kind::Reservoir => _ = (poly(&[(-0.85, -0.5), (0.85, -0.5), (0.55, 0.6), (-0.55, 0.6)], false), seg((-0.72, -0.1), (0.72, -0.1))),
        Kind::Tank => {
            ui.painter().rect_stroke(egui::Rect::from_center_size(c, vec2(1.4, 1.4) * r), 2.0, line, egui::StrokeKind::Middle);
            seg((-0.7, -0.25), (0.7, -0.25));
        }
        Kind::Storage => _ = (poly(&[(-0.7, -0.6), (0.7, -0.6), (0.7, 0.6), (-0.7, 0.6)], false), seg((-0.7, 0.0), (0.7, 0.0))),
        Kind::Outfall => _ = poly(&[(-0.75, -0.55), (0.75, -0.55), (0.0, 0.75)], false),
        Kind::Divider => _ = poly(&[(0.0, -0.8), (0.8, 0.0), (0.0, 0.8), (-0.8, 0.0)], false),
        Kind::Pipe | Kind::Conduit => {
            seg((-0.5, 0.5), (0.5, -0.5));
            [(-0.65, 0.65), (0.65, -0.65)].iter().for_each(|q| _ = ui.painter().circle_filled(at(q.0, q.1), 0.22 * r, color));
        }
        Kind::Pump | Kind::SwmmPump => _ = (ring(0.0, 0.0, 0.75), poly(&[(-0.3, -0.45), (0.55, 0.0), (-0.3, 0.45)], true)),
        Kind::Valve => _ = (poly(&[(-0.85, -0.5), (-0.85, 0.5), (0.0, 0.0)], true), poly(&[(0.85, -0.5), (0.85, 0.5), (0.0, 0.0)], true)),
        Kind::Orifice => _ = (ring(0.0, 0.0, 0.6), ui.painter().circle_filled(c, 0.22 * r, color)),
        Kind::Weir => _ = (seg((-0.8, 0.0), (0.8, 0.0)), poly(&[(-0.2, -0.7), (0.2, -0.7), (0.2, 0.7), (-0.2, 0.7)], true)),
        Kind::Outlet => _ = (seg((-0.8, 0.0), (0.2, 0.0)), poly(&[(0.1, -0.45), (0.8, 0.0), (0.1, 0.45)], true)),
        Kind::Subcatchment => _ = poly(&[(-0.75, -0.35), (0.1, -0.75), (0.75, -0.1), (0.4, 0.7), (-0.6, 0.5)], false),
        Kind::Label | Kind::RainGage => kind.icon().paint(ui, rect, color),
    }
}

pub fn ids(doc: &Document, kind: Kind) -> Vec<(String, String)> {
    let own = |ids: Vec<&str>| ids.into_iter().map(|s| (s.to_owned(), s.to_owned())).collect();
    match doc.model() {
        Model::Epanet(m) if kind == Kind::Label => m.labels.iter().map(|l| (l.key.to_string(), l.text.clone())).collect(),
        Model::Epanet(m) => match kind {
            Kind::Junction => own(m.junctions.iter().map(|e| e.id.as_str()).collect()),
            Kind::Reservoir => own(m.reservoirs.iter().map(|e| e.id.as_str()).collect()),
            Kind::Tank => own(m.tanks.iter().map(|e| e.id.as_str()).collect()),
            Kind::Pipe => own(m.pipes.iter().map(|e| e.id.as_str()).collect()),
            Kind::Pump => own(m.pumps.iter().map(|e| e.id.as_str()).collect()),
            _ => own(m.valves.iter().map(|e| e.id.as_str()).collect()),
        },
        Model::Swmm(m) => match kind {
            Kind::Manhole => own(m.junctions.iter().map(|e| e.id.as_str()).collect()),
            Kind::Outfall => own(m.outfalls.iter().map(|e| e.id.as_str()).collect()),
            Kind::Storage => own(m.storages.iter().map(|e| e.id.as_str()).collect()),
            Kind::Divider => own(m.dividers.iter().map(|e| e.id.as_str()).collect()),
            Kind::Conduit => own(m.conduits.iter().map(|e| e.id.as_str()).collect()),
            Kind::SwmmPump => own(m.pumps.iter().map(|e| e.id.as_str()).collect()),
            Kind::Orifice => own(m.orifices.iter().map(|e| e.id.as_str()).collect()),
            Kind::Weir => own(m.weirs.iter().map(|e| e.id.as_str()).collect()),
            Kind::Outlet => own(m.outlets.iter().map(|e| e.id.as_str()).collect()),
            Kind::Subcatchment => own(m.subcatchments.iter().map(|e| e.id.as_str()).collect()),
            _ => own(m.rain_gages.iter().map(|e| e.id.as_str()).collect()),
        },
    }
}

/// What can be done with the selected elements.
fn menu(ui: &mut Ui, s: &mut State) {
    ui.set_width(230.0);
    let title = match s.doc.single_selection() {
        Some(e) => e.title(),
        None => format!("{} elements selected", s.doc.selection.len()),
    };
    ui.label(semibold(title));
    ui.separator();
    let one = s.doc.single_selection().map(|e| e.kind);
    let mut commands = vec![Command::ZoomSelection];
    if one.is_none_or(Kind::is_link) {
        commands.push(Command::ReverseLinks);
    }
    commands.push(Command::GroupEdit);
    if one.is_some_and(|k| k.is_node() || k.is_link()) {
        commands.extend([Command::TraceUpstream, Command::TraceDownstream, Command::ProfileFromHere]);
    }
    commands.push(Command::Delete);
    for c in commands {
        if c.menu_item(ui, s) {
            ui.close();
        }
    }
}

impl Browser {
    pub fn show(&mut self, ui: &mut Ui, s: &mut State) {
        let p = palette(ui.ctx());
        let panel = egui::Panel::left("browser").default_size(210.0).size_range(150.0..=420.0).frame(panel_frame(p));
        panel.show(ui, |ui| self.content(ui, s));
    }

    fn content(&mut self, ui: &mut Ui, s: &mut State) {
        let (p, row) = (palette(ui.ctx()), metrics_of(ui.ctx()).row);
        let kinds = s.doc.model().kinds();
        // Follow the selection, so that the list always shows the element picked on the map.
        let single = s.doc.single_selection().cloned();
        if single != self.shown
            && let Some(e) = &single
            && self.kind.is_some_and(|k| k != e.kind)
        {
            self.kind = Some(e.kind);
        }
        let mut kind = self.kind.filter(|k| kinds.contains(k)).unwrap_or(kinds[0]);
        let search = search_field(ui, &mut self.filter, "Find by ID");
        if std::mem::take(&mut self.focus_search) {
            search.request_focus();
        }
        let counts: Vec<(Kind, usize)> = kinds.iter().map(|k| (*k, count(s.doc.model(), *k))).collect();
        for (k, n) in counts {
            let (rect, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), row), Sense::click());
            openbridge_egui::announce_choice(&r, egui::Role::Tab, k == kind, k.plural());
            let style = if k == kind { &p.amplified } else { &p.flat };
            let (bg, _, on) = style.at(true, r.hovered(), r.is_pointer_button_down_on());
            ui.painter().rect_filled(rect, 4.0, bg);
            let icon = egui::Rect::from_min_size(rect.min + egui::vec2(4.0, (row - 18.0) / 2.0), egui::Vec2::splat(18.0));
            kind_icon(ui, k, icon, on);
            let mid = rect.center().y;
            let font = egui::TextStyle::Body.resolve(ui.style());
            ui.painter().text(egui::pos2(icon.right() + 6.0, mid), egui::Align2::LEFT_CENTER, k.plural(), font.clone(), on);
            let muted = if n == 0 { p.element_disabled } else { p.element_neutral };
            ui.painter().text(egui::pos2(rect.right() - 6.0, mid), egui::Align2::RIGHT_CENTER, n.to_string(), font, muted);
            if r.clicked() {
                kind = k;
            }
            r.context_menu(|ui| {
                let all = egui::Button::new(format!("Select all {}", k.plural().to_lowercase()));
                if ui.add_enabled(n > 0, all).on_disabled_hover_text("The project has none.").clicked() {
                    s.doc.selection = ids(&s.doc, k).into_iter().map(|(id, _)| Element::new(k, id)).collect();
                    kind = k;
                }
            });
        }
        self.kind = Some(kind);
        ui.separator();
        self.update_list(s, kind);
        if self.list.is_empty() {
            let text = if self.filter.is_empty() { format!("No {}", kind.plural().to_lowercase()) } else { "No match".into() };
            ui.label(RichText::new(text).color(p.element_inactive));
            self.shown = single;
            return;
        }
        let mut area = ScrollArea::vertical().auto_shrink([false, false]);
        if single != self.shown
            && let Some(i) = single.as_ref().and_then(|e| self.list.iter().position(|x| x == e))
        {
            let spacing = ui.spacing().item_spacing.y;
            area = area.vertical_scroll_offset(((row + spacing) * i as f32 - ui.available_height() * 0.4).max(0.0));
        }
        self.shown = single;
        let names = kind == Kind::Label;
        area.show_rows(ui, row, self.list.len(), |ui, range| {
            for e in &self.list[range] {
                let selected = s.doc.selection.contains(e);
                let text = match s.doc.epanet().filter(|_| names).and_then(|m| m.label(&e.id)) {
                    Some(l) => l.text.clone(),
                    None => e.id.clone(),
                };
                let text = if selected { semibold(text) } else { RichText::new(text) };
                let b = egui::Button::selectable(selected, text).truncate().min_size(egui::vec2(ui.available_width(), row));
                let r = ui.add(b);
                if r.clicked() {
                    if ui.input(|i| i.modifiers.command || i.modifiers.shift) {
                        if !s.doc.selection.remove(e) {
                            s.doc.selection.insert(e.clone());
                        }
                    } else {
                        s.reveal(e.clone());
                        self.shown = Some(e.clone());
                    }
                }
                if r.double_clicked() {
                    s.zoom_to(e);
                }
                if r.secondary_clicked() && !s.doc.selection.contains(e) {
                    s.doc.select_only(e.clone());
                    self.shown = Some(e.clone());
                }
                r.context_menu(|ui| menu(ui, s));
            }
        });
    }

    fn update_list(&mut self, s: &State, kind: Kind) {
        let key = (s.doc.revision(), kind, self.filter.trim().to_lowercase());
        if self.key.as_ref() != Some(&key) {
            let all = ids(&s.doc, kind).into_iter();
            let found = all.filter(|(_, name)| key.2.is_empty() || name.to_lowercase().contains(&key.2));
            self.list = found.map(|(id, _)| Element::new(kind, id)).collect();
            self.key = Some(key);
        }
    }

    /// First element whose ID starts with, or else contains, the search text.
    pub fn selected_kinds(selection: &BTreeSet<Element>) -> Vec<(Kind, usize)> {
        let mut out: Vec<(Kind, usize)> = Vec::new();
        for e in selection {
            match out.last_mut().filter(|l| l.0 == e.kind) {
                Some(l) => l.1 += 1,
                None => out.push((e.kind, 1)),
            }
        }
        out
    }
}

pub fn count(model: &Model, kind: Kind) -> usize {
    match model {
        Model::Epanet(m) => match kind {
            Kind::Junction => m.junctions.len(),
            Kind::Reservoir => m.reservoirs.len(),
            Kind::Tank => m.tanks.len(),
            Kind::Pipe => m.pipes.len(),
            Kind::Pump => m.pumps.len(),
            Kind::Valve => m.valves.len(),
            _ => m.labels.len(),
        },
        Model::Swmm(m) => match kind {
            Kind::Manhole => m.junctions.len(),
            Kind::Outfall => m.outfalls.len(),
            Kind::Storage => m.storages.len(),
            Kind::Divider => m.dividers.len(),
            Kind::Conduit => m.conduits.len(),
            Kind::SwmmPump => m.pumps.len(),
            Kind::Orifice => m.orifices.len(),
            Kind::Weir => m.weirs.len(),
            Kind::Outlet => m.outlets.len(),
            Kind::Subcatchment => m.subcatchments.len(),
            _ => m.rain_gages.len(),
        },
    }
}
