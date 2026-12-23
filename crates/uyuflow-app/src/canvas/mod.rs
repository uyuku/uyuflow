//! The map: drawing, navigation and editing with the pointer.

pub mod backdrop;
pub mod contour;
pub mod draw;
pub mod overview;
pub mod surface;
pub mod symbology;
pub mod tiles;
pub mod view;

use egui::{
    Align2, Color32, CursorIcon, FontFamily, FontId, Frame, Key, Margin, Modifiers, PointerButton, Pos2,
    Rect, Response, RichText, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, vec2,
};
use openbridge_egui::theme::{current, metrics, semibold_family};
use openbridge_egui::{Button, Icon, Palette, Scheme, Severity, palette, semibold};
use uyuflow_core::geometry::{BBox, Point2, polygon_signed_area, project_on_segment};

use self::draw::{Brush, Layers};
use self::symbology::{CLASSES, Field, Layer};
use self::tiles::TileLayer;
use crate::command::Command;
use crate::{edit, vector};
use crate::element::{Element, Kind};
use crate::state::{State, Tool, ground_length};

const NODE_RADIUS: f32 = 9.0;
const LINK_RADIUS: f32 = 6.0;

/// What a drag that started on the map does.
#[derive(Debug, Clone, PartialEq)]
enum Drag {
    Pan,
    /// Selected nodes and marks; the last model position of the pointer.
    Move(Point2),
    Vertex { element: Element, index: usize },
    Rect(Pos2),
    Lasso(Vec<Pos2>),
}

#[derive(Default)]
pub struct Canvas {
    drag: Option<Drag>,
    tiles: Option<TileLayer>,
    /// Element below the pointer when the context menu opened.
    menu_target: Option<Element>,
    overview: overview::Overview,
    pub rect: Option<Rect>,
}

impl Canvas {
    pub fn show(&mut self, ui: &mut Ui, s: &mut State) {
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, "Network map"));
        self.rect = Some(rect);
        s.view.rect = rect;
        if s.fit_requested && rect.width() > 50.0 {
            s.fit_requested = false;
            if let Some(b) = s.scene.bounds {
                s.view.fit(b, 50.0);
            }
        }
        s.view.navigate(ui, &response);
        let hovered = self.pointer(ui, s, &response);
        s.sync_scene();

        self.update_tiles(ui.ctx(), s);
        let p = palette(ui.ctx());
        let painter = ui.painter_at(rect);
        self.paint(&painter, s, p, current(ui.ctx()).scheme);
        self.handles(s, &painter, p);
        self.overlay(ui, s, &response, &painter, p);
        if let Some(e) = hovered.filter(|_| self.drag.is_none() && s.draft.is_empty()) {
            hover_card(s, &response, &e);
        } else if let Some(at) = response.hover_pos().filter(|_| self.drag.is_none() && s.draft.is_empty())
            && let Some(text) = s.surface.describe(s.view.to_model(at), s.doc.period)
        {
            response.clone().on_hover_text_at_pointer(text);
        }
        self.context_menu(s, &response);
        if s.scene.is_empty() && s.draft.is_empty() && s.tool == Tool::Select {
            empty_hint(ui, s, rect);
        }
        banner(ui, s, rect);
        if s.prefs.show_overview {
            self.overview.show(ui, &mut s.view, &s.scene, s.doc.revision());
        }
    }

    /// The map as it is also exported and printed.
    fn paint(&self, painter: &egui::Painter, s: &State, p: &'static Palette, scheme: Scheme) {
        painter.rect_filled(s.view.rect, 0.0, p.frame_primary);
        self.basemap(s, painter, p, scheme);
        s.backdrop.paint(painter, &s.view, &s.doc);
        if s.prefs.show_grid {
            grid(painter, s, p);
        }
        s.surface.paint(painter, &s.view, s.doc.period, p, scheme);
        if s.prefs.show_contours && s.symbology.nodes.field != Field::None {
            s.contours.paint(painter, &s.view, &s.scene, &s.symbology.nodes, p, scheme);
        }
        let brush = Brush { painter, view: &s.view, palette: p, scheme };
        let layers = Layers {
            doc: &s.doc,
            scene: &s.scene,
            symbology: &s.symbology,
            prefs: &s.prefs,
            highlight: s.highlight.as_ref(),
        };
        draw::network(&brush, &layers);
        legends(painter, s, p, scheme);
        scale_bar(painter, s, p);
    }

    /// The visible part of the map as an SVG document in the palette for paper.
    pub fn svg(&self, s: &State) -> String {
        let scheme = Scheme::Bright;
        let images = |id| s.backdrop.encoded(id).or_else(|| self.tiles.as_ref().and_then(|t| t.picture(id)));
        let offset = s.view.rect.min.to_vec2();
        vector::draw(s.view.rect.size(), &images, |ui| {
            let layer = ui.layer_id();
            ui.ctx().set_transform_layer(layer, egui::emath::TSTransform::from_translation(-offset));
            let painter = egui::Painter::new(ui.ctx().clone(), layer, s.view.rect);
            self.paint(&painter, s, scheme.palette(), scheme);
        })
    }

    pub fn capture(&self, ctx: &egui::Context, s: &mut State, c: Command) {
        let svg = self.svg(s);
        let title = s.doc.file_stem();
        match c {
            Command::CopyMap => match vector::rasterize(&svg, 2.0) {
                Ok(image) => {
                    ctx.copy_image(image);
                    s.toast(Severity::Ok, "Map copied to the clipboard");
                }
                Err(e) => s.toast(Severity::Alarm, format!("The map could not be copied: {e}")),
            },
            Command::PrintMap => match vector::print(&svg, &title) {
                Ok(()) => s.toast(Severity::Info, "The map opens in your web browser for printing"),
                Err(e) => s.toast(Severity::Alarm, format!("The map could not be printed: {e}")),
            },
            _ => s.save_picture("Save map", title, svg),
        }
    }

    // --- Navigation ----------------------------------------------------------------------

    // --- Pointer -------------------------------------------------------------------------

    fn pointer(&mut self, ui: &Ui, s: &mut State, r: &Response) -> Option<Element> {
        let (node_r, link_r) = (s.view.distance(NODE_RADIUS), s.view.distance(LINK_RADIUS));
        let pos = r.interact_pointer_pos().or_else(|| r.hover_pos());
        let hit = |s: &State, p: Pos2| s.scene.pick(s.view.to_model(p), node_r, link_r);
        let space = ui.input(|i| i.key_down(Key::Space)) && !ui.ctx().text_edit_focused();
        let mods = ui.input(|i| i.modifiers);

        if r.drag_started() {
            let start = ui.input(|i| i.pointer.press_origin()).or(pos).unwrap_or(r.rect.center());
            let secondary = r.drag_started_by(PointerButton::Middle) || r.drag_started_by(PointerButton::Secondary);
            self.drag = if secondary || space || s.tool == Tool::Pan || s.pick.is_some() {
                Some(Drag::Pan)
            } else {
                match s.tool {
                    Tool::Select => Some(self.start_drag(s, start, mods, hit(s, start))),
                    Tool::Lasso => Some(Drag::Lasso(vec![start])),
                    _ => Some(Drag::Pan),
                }
            };
        }
        if r.dragged()
            && let (Some(drag), Some(p)) = (&mut self.drag, pos)
        {
            match drag {
                Drag::Pan => s.view.pan(r.drag_delta()),
                Drag::Move(last) => {
                    let now = s.view.to_model(p);
                    edit::move_selection(s, now.x - last.x, now.y - last.y);
                    *last = now;
                }
                Drag::Vertex { element, index } => edit::move_vertex(s, element, *index, s.view.to_model(p)),
                Drag::Rect(_) => {}
                Drag::Lasso(points) => {
                    if points.last().is_none_or(|l| l.distance(p) > 4.0) {
                        points.push(p);
                    }
                }
            }
        }
        if r.drag_stopped()
            && let Some(drag) = self.drag.take()
        {
            let area = match (&drag, pos) {
                (Drag::Rect(a), Some(b)) => {
                    let q = Rect::from_two_pos(*a, b);
                    vec![q.left_top(), q.right_top(), q.right_bottom(), q.left_bottom()]
                }
                (Drag::Lasso(points), _) => points.clone(),
                _ => Vec::new(),
            };
            if area.len() >= 3 {
                let polygon: Vec<_> = area.iter().map(|p| s.view.to_model(*p)).collect();
                if !mods.shift && !mods.command {
                    s.doc.selection.clear();
                }
                s.doc.selection.extend(s.scene.inside(&polygon));
            }
            if matches!(drag, Drag::Move(_) | Drag::Vertex { .. }) {
                s.doc.end_merge();
            }
        }

        let hovered = r.hover_pos().filter(|_| r.hovered()).and_then(|p| hit(s, p));
        if let Some(p) = pos.filter(|_| r.clicked()) {
            r.request_focus();
            self.click(s, p, hit(s, p), mods);
        }
        if let Some(p) = pos.filter(|_| r.double_clicked()) {
            self.double_click(s, p, hit(s, p));
        }
        if r.secondary_clicked() {
            self.menu_target = pos.and_then(|p| hit(s, p));
            if s.draft.points.is_empty()
                && let Some(e) = self.menu_target.clone().filter(|e| !s.doc.selection.contains(e))
            {
                s.doc.select_only(e);
            }
        }
        let cursor = match (&self.drag, s.tool) {
            (Some(Drag::Pan), _) => CursorIcon::Grabbing,
            (Some(Drag::Move(_) | Drag::Vertex { .. }), _) => CursorIcon::Move,
            _ if s.pick.is_some() => CursorIcon::Crosshair,
            _ if space => CursorIcon::Grab,
            (_, Tool::Pan) => CursorIcon::Grab,
            (_, Tool::Select) if hovered.is_some() => CursorIcon::PointingHand,
            (_, Tool::Select) => CursorIcon::Default,
            _ => CursorIcon::Crosshair,
        };
        if r.hovered() {
            ui.ctx().set_cursor_icon(cursor);
        }
        hovered
    }

    fn start_drag(&self, s: &mut State, at: Pos2, mods: Modifiers, hit: Option<Element>) -> Drag {
        if let Some((element, index)) = vertex_at(s, at) {
            return Drag::Vertex { element, index };
        }
        match hit {
            Some(e) if edit::is_movable(e.kind) && !mods.shift => {
                if !s.doc.selection.contains(&e) {
                    s.doc.select_only(e);
                }
                Drag::Move(s.view.to_model(at))
            }
            _ => Drag::Rect(at),
        }
    }

    fn click(&mut self, s: &mut State, at: Pos2, hit: Option<Element>, mods: Modifiers) {
        if let Some(pick) = &mut s.pick {
            if let Some(e) = hit.filter(|e| (pick.accepts)(e.kind)) {
                pick.result = Some(e);
            }
            return;
        }
        let m = s.view.to_model(at);
        match s.tool {
            Tool::Select | Tool::Lasso => match hit {
                Some(e) if mods.shift || mods.command => {
                    if !s.doc.selection.remove(&e) {
                        s.doc.selection.insert(e);
                    }
                }
                Some(e) => s.doc.select_only(e),
                None if !mods.shift && !mods.command => s.doc.selection.clear(),
                None => {}
            },
            Tool::Pan => {}
            Tool::Measure => s.draft.points.push(m),
            Tool::Add(k) if k.is_link() => {
                let node = s.scene.node_near(m, s.view.distance(NODE_RADIUS)).map(|n| n.id.clone());
                match (s.draft.start.clone(), node) {
                    (None, Some(n)) => s.draft.start = Some(n),
                    (None, None) => s.toast(Severity::Info, format!("Start the {} at a node", k.name().to_lowercase())),
                    (Some(a), Some(b)) if a != b => edit::add_link(s, k, &a, &b),
                    (Some(_), None) => s.draft.points.push(m),
                    _ => {}
                }
            }
            Tool::Outline | Tool::Add(Kind::Subcatchment) => {
                let closes = s.draft.points.first().is_some_and(|f| s.view.to_screen(*f).distance(at) < 10.0);
                if closes && s.draft.points.len() >= 3 {
                    close_area(s);
                } else {
                    s.draft.points.push(m);
                }
            }
            Tool::Add(k) => edit::add_node(s, k, m),
        }
    }

    fn double_click(&mut self, s: &mut State, at: Pos2, hit: Option<Element>) {
        match s.tool {
            Tool::Outline | Tool::Add(Kind::Subcatchment) if s.draft.points.len() >= 3 => close_area(s),
            Tool::Select if s.pick.is_none() => {
                let Some(e) = hit else { return };
                let editable = e.kind.is_link() || e.kind == Kind::Subcatchment;
                if editable && s.doc.single_selection() == Some(&e) {
                    edit::insert_vertex(s, &e, s.view.to_model(at));
                }
                s.show_inspector = true;
            }
            _ => {}
        }
    }

    fn context_menu(&mut self, s: &mut State, r: &Response) {
        let target = self.menu_target.clone();
        r.context_menu(|ui| {
            ui.set_min_width(210.0);
            let item = |ui: &mut Ui, s: &mut State, c: Command| {
                if c.menu_item(ui, s) {
                    ui.close();
                }
            };
            if !s.draft.is_empty() || matches!(s.tool, Tool::Add(_)) {
                item(ui, s, Command::Escape);
                return;
            }
            if let Some(e) = &target {
                ui.label(semibold(e.title()));
                ui.separator();
                if ui.button("Zoom to element").clicked() {
                    s.zoom_to(e);
                }
                if e.kind.is_link() && ui.button("Reverse direction").clicked() {
                    edit::reverse(s, std::slice::from_ref(e));
                }
                if e.kind.is_link() && edit::vertices(s, e).is_some_and(|v| !v.is_empty()) && ui.button("Remove bends").clicked()
                {
                    edit::clear_vertices(s, e);
                }
                if e.kind.is_node() || e.kind.is_link() {
                    ui.separator();
                    for c in [Command::TraceUpstream, Command::TraceDownstream, Command::ProfileFromHere] {
                        item(ui, s, c);
                    }
                }
                ui.separator();
                item(ui, s, Command::Delete);
            } else {
                for c in [Command::SelectAll, Command::ZoomFit, Command::CopyMap] {
                    item(ui, s, c);
                }
            }
        });
    }

    // --- Overlays ------------------------------------------------------------------------

    fn update_tiles(&mut self, ctx: &egui::Context, s: &State) {
        let Some(crs) = s.doc.crs().filter(|_| s.prefs.show_basemap) else {
            self.tiles = None;
            return;
        };
        if self.tiles.as_ref().is_none_or(|t| t.template() != s.prefs.map.tile_url) {
            let cache = crate::prefs::cache_dir().map(|d| d.join("tiles"));
            self.tiles = Some(TileLayer::new(ctx, &s.prefs.map.tile_url, cache));
        }
        if let Some(tiles) = &mut self.tiles {
            tiles.update(ctx, &s.view, &crs);
        }
    }

    fn basemap(&self, s: &State, painter: &egui::Painter, p: &Palette, scheme: Scheme) {
        let (Some(tiles), Some(crs)) = (&self.tiles, s.doc.crs()) else { return };
        // Tiles are drawn for daylight; dark palettes dim them.
        let light = if scheme.is_dark() { 0.45 } else { 1.0 };
        let tint = Color32::from_gray((255.0 * light) as u8).gamma_multiply(s.prefs.basemap_opacity.clamp(0.05, 1.0));
        tiles.paint(painter, &s.view, &crs, tint);
        let note = tiles.error.clone().unwrap_or_else(|| s.prefs.map.tile_credit().to_owned());
        let at = s.view.rect.right_bottom() - vec2(6.0, 4.0);
        let g = painter.layout_no_wrap(note, FontId::proportional(10.5), p.element_neutral);
        let r = Align2::RIGHT_BOTTOM.anchor_size(at, g.size());
        painter.rect_filled(r.expand(3.0), 2.0, p.frame_primary.gamma_multiply(0.8));
        painter.galley(r.min, g, p.element_neutral);
    }

    fn handles(&self, s: &State, painter: &egui::Painter, p: &Palette) {
        if s.tool != Tool::Select {
            return;
        }
        let Some(points) = s.doc.single_selection().and_then(|e| edit::vertices(s, e)) else { return };
        for v in points {
            let r = Rect::from_center_size(s.view.to_screen(v), Vec2::splat(8.0));
            painter.rect(r, 1.0, p.frame_primary, Stroke::new(1.5, p.border_focus), StrokeKind::Middle);
        }
    }

    fn overlay(&self, ui: &Ui, s: &State, r: &Response, painter: &egui::Painter, p: &Palette) {
        let stroke = Stroke::new(2.0, p.border_focus);
        let fill = p.border_focus.gamma_multiply(0.12);
        let pointer = r.hover_pos();
        match &self.drag {
            Some(Drag::Rect(a)) => {
                if let Some(b) = ui.input(|i| i.pointer.latest_pos()) {
                    painter.rect(Rect::from_two_pos(*a, b), 0.0, fill, Stroke::new(1.0, p.border_focus), StrokeKind::Inside);
                }
            }
            Some(Drag::Lasso(points)) => {
                draw::fill_polygon(painter, points, fill);
                painter.add(Shape::closed_line(points.clone(), Stroke::new(1.0, p.border_focus)));
            }
            _ => {}
        }
        let start = s.draft.start.as_ref().and_then(|id| s.scene.node(id)).map(|n| n.pos);
        let mut model: Vec<Point2> = start.into_iter().chain(s.draft.points.iter().copied()).collect();
        if model.is_empty() {
            return;
        }
        model.extend(pointer.map(|q| s.view.to_model(q)));
        let pts: Vec<Pos2> = model.iter().map(|q| s.view.to_screen(*q)).collect();
        if matches!(s.tool, Tool::Outline | Tool::Add(Kind::Subcatchment)) {
            draw::fill_polygon(painter, &s.view.area(&model), fill);
        }
        pts.iter().take(pts.len() - usize::from(pointer.is_some())).for_each(|q| {
            painter.circle_filled(*q, 3.5, p.border_focus);
        });
        for piece in s.view.line(&model) {
            painter.extend(Shape::dashed_line(&piece, stroke, 7.0, 4.0));
        }
        let text = match s.tool {
            Tool::Measure => measure_text(s, &model),
            Tool::Outline | Tool::Add(Kind::Subcatchment) => return,
            _ => format!("{} {}", draw::short(s.drawn_length(&model)), s.length_label()),
        };
        if let Some(q) = pointer {
            let g = painter.layout_no_wrap(text, FontId::proportional(12.5), p.element_active);
            let at = Rect::from_min_size(q + vec2(14.0, 10.0), g.size());
            painter.rect(at.expand(4.0), 3.0, p.container_global, Stroke::new(1.0, p.border_outline), StrokeKind::Outside);
            painter.galley(at.min, g, p.element_active);
        }
    }
}

/// Ends the drawing of an area.
fn close_area(s: &mut State) {
    if s.tool == Tool::Outline {
        let mut points = std::mem::take(&mut s.draft.points);
        // The double click that ends the outline sets its last corner twice.
        let near = s.view.distance(4.0);
        points.dedup_by(|a, b| a.distance(*b) < near);
        s.outline = Some(points);
        s.set_tool(Tool::Select);
    } else {
        edit::add_subcatchment(s);
    }
}

fn vertex_at(s: &State, at: Pos2) -> Option<(Element, usize)> {
    let e = s.doc.single_selection()?;
    let hit = edit::vertices(s, e)?.iter().position(|v| s.view.to_screen(*v).distance(at) <= 8.0)?;
    Some((e.clone(), hit))
}

fn measure_text(s: &State, points: &[Point2]) -> String {
    let Some(crs) = s.doc.crs() else {
        return format!("{} drawing units", draw::short(uyuflow_core::geometry::polyline_length(points)));
    };
    let si = s.doc.model().is_si();
    let m = ground_length(&crs, points);
    let mut out = match si {
        true if m >= 1000.0 => format!("{:.3} km", m / 1000.0),
        true => format!("{m:.1} m"),
        false if m >= 1609.344 => format!("{:.3} mi", m / 1609.344),
        false => format!("{:.0} ft", m / 0.3048),
    };
    if points.len() >= 4 || (points.len() == 3 && polygon_signed_area(points) != 0.0) {
        let a = crs.polygon_area_m2(points).abs();
        out += &if si { format!("  ·  {:.3} ha", a / 10_000.0) } else { format!("  ·  {:.3} ac", a / 4_046.856) };
    }
    out
}

fn hover_card(s: &State, r: &Response, e: &Element) {
    let row = |f: Field| {
        let value = f.value(&s.doc, &e.id, s.doc.period)?;
        (f != Field::None).then(|| format!("{}  {} {}", f.name(&s.doc), draw::short(value), f.unit(&s.doc)))
    };
    let layer: &Layer = match e.kind {
        k if k.is_node() => &s.symbology.nodes,
        k if k.is_link() => &s.symbology.links,
        _ => &s.symbology.areas,
    };
    let value = row(layer.field);
    r.clone().on_hover_ui_at_pointer(|ui| {
        ui.label(semibold(e.title()));
        if let Some(v) = value {
            ui.label(v);
        }
    });
}

fn grid(painter: &egui::Painter, s: &State, p: &Palette) {
    let step = nice_step(s.view.distance(90.0));
    let b = s.view.bounds();
    let stroke = Stroke::new(1.0, p.border_silhouette);
    let lines = |from: f64, to: f64, vertical: bool| {
        let first = (from / step).ceil();
        for k in 0..((to - from) / step).ceil().clamp(0.0, 200.0) as usize {
            let v = (first + k as f64) * step;
            if vertical {
                painter.vline(s.view.to_screen(Point2::new(v, 0.0)).x, s.view.rect.y_range(), stroke);
            } else {
                painter.hline(s.view.rect.x_range(), s.view.to_screen(Point2::new(0.0, v)).y, stroke);
            }
        }
    };
    lines(b.min_x, b.max_x, true);
    lines(b.min_y, b.max_y, false);
}

/// 1, 2 or 5 times a power of ten, not above `v`.
fn nice_step(v: f64) -> f64 {
    let v = if v.is_finite() && v > 0.0 { v } else { 1.0 };
    let base = 10f64.powf(v.log10().floor());
    base * [5.0, 2.0, 1.0].into_iter().find(|k| base * k <= v * (1.0 + 1e-9)).unwrap_or(1.0)
}

fn scale_bar(painter: &egui::Painter, s: &State, p: &Palette) {
    if s.scene.is_empty() {
        return;
    }
    let c = s.view.center;
    let per_unit = s.doc.crs().map(|crs| {
        let d = s.view.distance(100.0);
        crs.distance_m(c, Point2::new(c.x + d, c.y)) / d
    });
    let feet = !s.doc.model().is_si() && per_unit.is_some();
    let units_per_point = s.view.distance(1.0) * per_unit.unwrap_or(1.0) / if feet { 0.3048 } else { 1.0 };
    let length = nice_step(units_per_point * 140.0);
    let width = (length / units_per_point) as f32;
    let label = match (per_unit.is_some(), feet) {
        (true, false) if length >= 1000.0 => format!("{} km", draw::short(length / 1000.0)),
        (true, false) => format!("{} m", draw::short(length)),
        (true, true) => format!("{} ft", draw::short(length)),
        _ if length == 1.0 => "1 unit".into(),
        _ => format!("{} units", draw::short(length)),
    };
    let right = s.view.rect.right_bottom() - vec2(14.0, 26.0);
    let left = right - vec2(width, 0.0);
    let stroke = Stroke::new(1.5, p.element_active);
    let text = painter.layout_no_wrap(label, FontId::proportional(11.5), p.element_active);
    let at = Align2::CENTER_BOTTOM.anchor_size(left.lerp(right, 0.5) - vec2(0.0, 3.0), text.size());
    painter.rect_filled(at.union(Rect::from_two_pos(left, right)).expand2(vec2(6.0, 4.0)), 2.0, p.container_global);
    painter.line_segment([left, right], stroke);
    for x in [left, right] {
        painter.line_segment([x - vec2(0.0, 5.0), x], stroke);
    }
    painter.galley(at.min, text, p.element_active);
}

/// Boxes that explain the colours, from the lower left corner to the right.
fn legends(painter: &egui::Painter, s: &State, p: &Palette, scheme: Scheme) {
    if s.scene.is_empty() {
        return;
    }
    let mut boxes: Vec<(&str, String, Vec<(Option<Color32>, String)>)> = Vec::new();
    for (title, layer) in [("Nodes", &s.symbology.nodes), ("Links", &s.symbology.links), ("Areas", &s.symbology.areas)] {
        if layer.field == Field::None {
            continue;
        }
        let (name, unit) = (layer.field.name(&s.doc), layer.field.unit(&s.doc));
        let rows = if layer.range.is_none() {
            let why = if layer.field.is_computed() { "Run the simulation first" } else { "No data" };
            vec![(None, why.to_owned())]
        } else {
            let b = &layer.breaks;
            let label = |class| match class {
                0 => format!("below {}", draw::short(b[0])),
                c if c == CLASSES - 1 => format!("{} and more", draw::short(b[c - 1])),
                c => format!("{} – {}", draw::short(b[c - 1]), draw::short(b[c])),
            };
            (0..CLASSES).rev().map(|c| (Some(layer.class_color(c, p, scheme)), label(c))).collect()
        };
        boxes.push((title, if unit.is_empty() { name } else { format!("{name}, {unit}") }, rows));
    }
    if let Some((name, rows)) = s.surface.legend(p, scheme) {
        let title = if s.surface.view == surface::SurfaceView::Ground { "Surface" } else { "Surface, screening preview" };
        boxes.push((title, name.into(), rows.into_iter().map(|(c, t)| (Some(c), t)).collect()));
    }

    let mut left = s.view.rect.left() + 10.0;
    for (title, name, rows) in boxes {
        let text = |t: String, size: f32, strong: bool, color: Color32| {
            let family = if strong { semibold_family() } else { FontFamily::Proportional };
            painter.layout_no_wrap(t, FontId::new(size, family), color)
        };
        let heads =
            [(None, text(title.into(), 11.0, false, p.element_neutral)), (None, text(name, 13.0, true, p.element_active))];
        let rows: Vec<_> =
            heads.into_iter().chain(rows.into_iter().map(|(c, t)| (c, text(t, 11.5, false, p.element_active)))).collect();
        let indent = |swatch: &Option<Color32>| if swatch.is_some() { 24.0 } else { 0.0 };
        let width = rows.iter().map(|(c, g)| g.size().x + indent(c)).fold(0.0, f32::max);
        let height: f32 = rows.iter().map(|(_, g)| g.size().y + 1.0).sum();
        let size = vec2(width, height) + Vec2::splat(16.0);
        let frame = Rect::from_min_size(Pos2::new(left, s.view.rect.bottom() - 10.0 - size.y), size);
        painter.rect(frame, 4.0, p.container_global, Stroke::new(1.0, p.border_outline), StrokeKind::Inside);
        let mut at = frame.min + Vec2::splat(8.0);
        for (swatch, g) in rows {
            let step = g.size().y + 1.0;
            if let Some(c) = swatch {
                painter.rect_filled(Rect::from_min_size(at + vec2(0.0, step / 2.0 - 5.0), vec2(16.0, 10.0)), 2.0, c);
            }
            painter.galley(at + vec2(indent(&swatch), 0.0), g, p.element_active);
            at.y += step;
        }
        left = frame.right() + 8.0;
    }
}

/// Strip above the map: what is being chosen, drawn or highlighted, and how to leave it.
fn banner(ui: &mut Ui, s: &mut State, rect: Rect) {
    let text = if let Some(k) = &s.pick {
        k.prompt.clone()
    } else {
        match s.tool {
            Tool::Add(k) if k.is_link() && s.draft.start.is_none() => {
                format!("{}: click the start node", k.name())
            }
            Tool::Add(k) if k.is_link() => format!("{}: click bends, then the end node", k.name()),
            Tool::Add(Kind::Subcatchment) => "Subcatchment: click the corners, double-click to close".into(),
            Tool::Add(k) => format!("{}: click a position", k.name()),
            Tool::Measure => "Measure: click points along the line".into(),
            Tool::Outline => "Outline: click the corners, double-click to close".into(),
            Tool::Lasso => "Draw around the elements to select".into(),
            _ => match &s.highlight {
                Some(h) => h.title.clone(),
                None => return,
            },
        }
    };
    let p = palette(ui.ctx());
    let area = egui::Area::new(ui.scope_id().with("banner"))
        .pivot(Align2::CENTER_TOP)
        .fixed_pos(rect.center_top() + vec2(0.0, 10.0))
        .constrain_to(rect);
    area.show(ui.ctx(), |ui| {
        let frame = Frame::new()
            .fill(p.amplified.background.0[0])
            .stroke(Stroke::new(1.0, p.amplified.border.0[0]))
            .corner_radius(6)
            .inner_margin(Margin { left: 12, right: 4, top: 2, bottom: 2 });
        frame.show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.set_min_height(metrics(ui.ctx()).control);
                ui.label(RichText::new(text).color(p.amplified.on[0]));
                if ui.add(Button::icon_only(Icon::CLOSE, "Leave (Esc)")).clicked() {
                    s.send(Command::Escape);
                }
            });
        });
    });
}

fn empty_hint(ui: &mut Ui, s: &mut State, rect: Rect) {
    let p = palette(ui.ctx());
    let area = egui::Area::new(ui.scope_id().with("start")).pivot(Align2::CENTER_CENTER).fixed_pos(rect.center());
    area.show(ui.ctx(), |ui| {
        ui.set_max_width(380.0);
        ui.vertical_centered(|ui| {
            ui.label(semibold("This network is empty").size(20.0));
            ui.label(RichText::new("Open a project, generate one from a map, or draw with the tools on the left.").color(p.element_neutral));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                for c in [Command::Open, Command::AutoMap, Command::Samples] {
                    if ui.add(Button::new(c.label()).icon(c.icon())).clicked() {
                        s.send(c);
                    }
                }
            });
        });
    });
}

/// Nearest place on a polyline to insert a vertex: index in the point list and the position.
pub fn insertion_point(points: &[Point2], at: Point2, closed: bool) -> Option<(usize, Point2)> {
    let n = points.len();
    let segments = if closed { n } else { n.saturating_sub(1) };
    (0..segments)
        .map(|i| {
            let (q, _) = project_on_segment(at, points[i], points[(i + 1) % n]);
            (i + 1, q)
        })
        .min_by(|a, b| a.1.distance(at).total_cmp(&b.1.distance(at)))
}

/// Extent of several elements.
pub fn extent_of<'a>(s: &State, elements: impl IntoIterator<Item = &'a Element>) -> Option<BBox> {
    let corners = elements.into_iter().filter_map(|e| s.scene.extent(e));
    BBox::from_points(corners.flat_map(|b| [Point2::new(b.min_x, b.min_y), Point2::new(b.max_x, b.max_y)]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_are_round_numbers() {
        for (v, want) in [(1.0, 1.0), (1.9, 1.0), (2.3, 2.0), (7.0, 5.0), (0.03, 0.02), (12_345.0, 10_000.0)] {
            assert!((nice_step(v) - want).abs() < want * 1e-9, "{v}");
        }
        assert_eq!(nice_step(0.0), 1.0);
    }

    #[test]
    fn vertices_go_into_the_nearest_segment() {
        let pts = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)].map(|(x, y)| Point2::new(x, y));
        assert_eq!(insertion_point(&pts, Point2::new(11.0, 6.0), false).unwrap().0, 2);
        assert_eq!(insertion_point(&pts, Point2::new(4.0, 5.0), true).unwrap().0, 3);
        assert!(insertion_point(&pts[..1], Point2::default(), false).is_none());
    }
}
