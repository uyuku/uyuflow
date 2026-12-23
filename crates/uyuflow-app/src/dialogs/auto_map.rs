use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use egui::{Align, Align2, Color32, Context, FontId, Layout, PointerButton, Rect, RichText, Sense, Shape, Stroke, Ui, vec2};
use openbridge_egui::theme::current;
use openbridge_egui::{
    Button, Dialog, DialogAction, Icon, Severity, choice, message, metrics_of, palette, progress, property, search_field, section,
    segmented, switch,
};
use uyuflow_core::analysis::standards::Criterion;
use uyuflow_core::cancel::Job;
use uyuflow_core::geo::crs::{Crs, GeoCoord};
use uyuflow_core::geo::http::Http;
use uyuflow_core::geo::map_settings::{MapSettings, OverpassMode, PUBLIC_OVERPASS_NOTE};
use uyuflow_core::geo::osm::{MapArea, OsmData, OsmQuery, RoadClass, fetch_osm};
use uyuflow_core::geo::osm_build::{
    CatchmentOptions, DemandBasis, DemandOptions, Laterals, Outfalls, SewerOptions, Supply, WaterOptions, build_epanet, build_swmm,
};
use uyuflow_core::geo::osm_graph::{GraphOptions, RoadGraph};
use uyuflow_core::geo::place::{Place, search};
use uyuflow_core::geometry::{BBox, Point2};
use uyuflow_core::swmm::model::SwmmFlowUnit;
use uyuflow_core::units::FlowUnit;
use uyuflow_core::util::fmt_num;

use super::DialogView;
use super::altitudes::{Plan, SourceChoice, look_up};
use super::costs::grouped;
use crate::canvas::tiles::TileLayer;
use crate::canvas::view::View;
use crate::document::Model;
use crate::fields;
use crate::files::Next;
use crate::prefs::cache_dir;
use crate::state::State;
use crate::task::Task;

/// What dragging on the map does.
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Move,
    Rectangle,
    Outline,
    Circle,
}

#[derive(Clone, PartialEq)]
struct Options {
    sewer: bool,
    /// `None` = UTM zone of the area.
    crs: Option<Crs>,
    query: OsmQuery,
    graph: GraphOptions,
    elevations: bool,
    /// Same for both kinds of network.
    demand: DemandOptions,
    diameter: Option<f64>,
    water: WaterOptions,
    sewers: SewerOptions,
}

struct Generated {
    data: Arc<OsmData>,
    model: Model,
    /// Network in the coordinates of the dialog's map.
    lines: Vec<Vec<Point2>>,
    summary: Vec<(&'static str, String)>,
    /// Problems first, then assumptions.
    cautions: Vec<String>,
    notes: Vec<String>,
}

type Key = (MapArea, Options, Option<PathBuf>);

/// Generates a network from the streets and buildings of OpenStreetMap.
pub struct AutoMap {
    view: View,
    tiles: Option<TileLayer>,
    mode: Mode,
    /// Corners of an outline being drawn, or start of a rectangle or circle.
    drawing: Vec<Point2>,
    area: Option<MapArea>,
    place: String,
    places: Vec<Place>,
    place_task: Option<Task<Result<Vec<Place>, String>>>,
    options: Options,
    source: SourceChoice,
    /// Streets already downloaded, for changes that need no new download.
    data: Option<(MapArea, OsmQuery, Arc<OsmData>)>,
    task: Option<Task<Result<Generated, String>>>,
    phase: Arc<Mutex<&'static str>>,
    asked: Option<Key>,
    result: Option<Generated>,
    problem: Option<String>,
}

const MAP: Crs = Crs::WebMercator;

fn mercator(g: GeoCoord) -> Point2 {
    MAP.from_geo(g)
}

impl AutoMap {
    pub fn new(s: &State) -> Self {
        let mut view = View { center: mercator(GeoCoord::new(39.0, 35.0)), scale: 4e-4, ..View::default() };
        view.rect = Rect::from_min_size(egui::Pos2::ZERO, vec2(600.0, 500.0));
        // Start where the open project is.
        if let (Some(crs), Some(b)) = (s.doc.crs(), s.scene.bounds) {
            let corners = [Point2::new(b.min_x, b.min_y), Point2::new(b.max_x, b.max_y)].map(|p| mercator(crs.to_geo(p)));
            if let Some(b) = BBox::from_points(corners) {
                view.fit(b, 40.0);
            }
        }
        let design = s.doc.model().settings().design.clone();
        let options = Options {
            sewer: !s.doc.is_epanet(),
            crs: None,
            query: OsmQuery::default(),
            graph: GraphOptions::default(),
            elevations: true,
            demand: DemandOptions::default(),
            diameter: None,
            water: WaterOptions { design: design.clone(), ..Default::default() },
            sewers: SewerOptions { design, ..Default::default() },
        };
        Self {
            view, tiles: None, mode: Mode::Move, drawing: Vec::new(), area: None, place: String::new(), places: Vec::new(),
            place_task: None, options, source: SourceChoice::default(), data: None, task: None, phase: Arc::default(), asked: None,
            result: None, problem: None,
        }
    }

    // --- Map -----------------------------------------------------------------------------

    fn go_to(&mut self, p: &Place) {
        match p.extent.and_then(|(a, b)| BBox::from_points([mercator(a), mercator(b)])) {
            Some(b) => self.view.fit(b, 20.0),
            None => {
                self.view.center = mercator(p.at);
                self.view.scale = 0.2;
            }
        }
    }

    fn find_place(&mut self, ui: &mut Ui, s: &State) {
        if let Some(found) = self.place_task.as_mut().and_then(Task::poll) {
            self.place_task = None;
            match found.and_then(|r| r) {
                Ok(list) if list.is_empty() => self.problem = Some(format!("No place called \"{}\" was found.", self.place)),
                Ok(list) => {
                    self.go_to(&list[0]);
                    self.places = list;
                }
                Err(e) => self.problem = Some(e),
            }
        }
        ui.horizontal(|ui| {
            let r = ui.scope(|ui| {
                ui.set_max_width((ui.available_width() - 90.0).min(360.0));
                search_field(ui, &mut self.place, "Place, or latitude and longitude")
            });
            let enter = r.inner.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let ready = !self.place.trim().is_empty() && self.place_task.is_none();
            if (ui.add_enabled(ready, Button::new("Go")).clicked() || enter) && ready {
                (self.places, self.problem) = (Vec::new(), None);
                let text = self.place.clone();
                self.place_task =
                    Some(Task::spawn(&s.ctx, "Finding the place", move |job| search(&Http::new(), &text, job).map_err(|e| e.to_string())));
            }
        });
        if self.places.len() > 1 {
            let mut chosen = None;
            egui::ScrollArea::vertical().id_salt("places").max_height(84.0).show(ui, |ui| {
                for (i, p) in self.places.iter().enumerate() {
                    if ui.add(egui::Label::new(&p.name).truncate().sense(Sense::click())).on_hover_text(&p.name).clicked() {
                        chosen = Some(i);
                    }
                }
            });
            if let Some(p) = chosen.and_then(|i| self.places.get(i).cloned()) {
                self.go_to(&p);
                self.places.clear();
            }
        }
    }

    fn map(&mut self, ui: &mut Ui, s: &State, height: f32) {
        let modes = [(Mode::Move, "Move map"), (Mode::Rectangle, "Rectangle"), (Mode::Outline, "Outline"), (Mode::Circle, "Circle")];
        let top = ui.cursor().top();
        self.find_place(ui, s);
        ui.horizontal(|ui| {
            if segmented(ui, &mut self.mode, &modes) {
                self.drawing.clear();
            }
            for (icon, name, factor) in [(Icon::ZOOM_IN, "Zoom in", 2.0), (Icon::ZOOM_OUT, "Zoom out", 0.5)] {
                if ui.add(Button::icon_only(icon, name)).clicked() {
                    self.view.zoom(factor, self.view.rect.center());
                }
            }
        });
        let status = metrics_of(ui.ctx()).row + 4.0;
        let size = vec2(ui.available_width(), (height - (ui.cursor().top() - top) - status).max(160.0));
        let (rect, r) = ui.allocate_exact_size(size, Sense::click_and_drag());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, "Street map"));
        self.view.rect = rect;
        self.view.navigate(ui, &r);
        self.draw_area(ui, &r);

        if self.tiles.as_ref().is_none_or(|t| t.template() != s.prefs.map.tile_url) {
            self.tiles = Some(TileLayer::new(ui.ctx(), &s.prefs.map.tile_url, cache_dir().map(|d| d.join("tiles"))));
        }
        let (p, painter) = (palette(ui.ctx()), ui.painter_at(rect));
        painter.rect_filled(rect, 4.0, p.frame_primary);
        if let Some(t) = &mut self.tiles {
            t.update(ui.ctx(), &self.view, &MAP);
            let light = if current(ui.ctx()).scheme.is_dark() { 0.5 } else { 1.0 };
            t.paint(&painter, &self.view, &MAP, Color32::from_gray((255.0 * light) as u8));
        }
        let line = |points: &[Point2], stroke: Stroke| {
            self.view.line(points).into_iter().for_each(|piece| _ = painter.add(Shape::line(piece, stroke)));
        };
        if let Some(a) = &self.area {
            let mut outline: Vec<Point2> = a.outline().into_iter().map(mercator).collect();
            crate::canvas::draw::fill_polygon(&painter, &self.view.area(&outline), p.border_focus.gamma_multiply(0.15));
            outline.extend(outline.first().copied());
            line(&outline, Stroke::new(2.5, p.border_focus));
        }
        for l in self.result.iter().flat_map(|g| &g.lines) {
            line(l, Stroke::new(2.0, p.series[0]));
        }
        if self.mode == Mode::Outline && !self.drawing.is_empty() {
            let mut open = self.drawing.clone();
            open.extend(r.hover_pos().map(|q| self.view.to_model(q)));
            line(&open, Stroke::new(2.0, p.border_focus));
            self.drawing.iter().for_each(|c| _ = painter.circle_filled(self.view.to_screen(*c), 4.0, p.border_focus));
        }
        let credit = self.tiles.as_ref().and_then(|t| t.error.clone()).unwrap_or_else(|| s.prefs.map.tile_credit().to_owned());
        let text = painter.layout_no_wrap(credit, FontId::proportional(10.5), p.element_active);
        let at = Align2::RIGHT_BOTTOM.anchor_size(rect.right_bottom() - vec2(6.0, 4.0), text.size());
        painter.rect_filled(at.expand(3.0), 2.0, p.container_global);
        painter.galley(at.min, text, p.element_active);

        let hint = match (self.mode, &self.area) {
            (Mode::Outline, _) if !self.drawing.is_empty() => "Click the corners. Double-click ends the outline.".to_owned(),
            (_, Some(a)) => format!("Area {} km²", fmt_num((a.area_km2() * 1000.0).round() / 1000.0)),
            (Mode::Move, None) => "Find the place, then draw the area with Rectangle, Outline or Circle.".into(),
            (Mode::Rectangle | Mode::Circle, None) => "Drag on the map to draw the area.".into(),
            (Mode::Outline, None) => "Click the corners of the area on the map.".into(),
        };
        ui.label(hint);
    }

    fn draw_area(&mut self, ui: &Ui, r: &egui::Response) {
        let side = r.dragged_by(PointerButton::Middle) || r.dragged_by(PointerButton::Secondary);
        if side || (r.dragged() && matches!(self.mode, Mode::Move | Mode::Outline)) {
            self.view.pan(r.drag_delta());
            return;
        }
        let Some(at) = r.interact_pointer_pos().map(|p| self.view.to_model(p)) else { return };
        if matches!(self.mode, Mode::Rectangle | Mode::Circle) {
            if r.drag_started() {
                let from = ui.input(|i| i.pointer.press_origin()).map_or(at, |p| self.view.to_model(p));
                self.drawing = vec![from];
            }
            let Some(from) = self.drawing.first().copied().filter(|_| r.dragged()) else { return };
            let (a, b) = (MAP.to_geo(from), MAP.to_geo(at));
            self.area = Some(if self.mode == Mode::Circle {
                MapArea::circle(a, a.haversine_m(b))
            } else {
                MapArea::Bbox { south: a.lat.min(b.lat), north: a.lat.max(b.lat), west: a.lon.min(b.lon), east: a.lon.max(b.lon) }
            });
        } else if self.mode == Mode::Outline && r.clicked() {
            let closes = self.drawing.first().is_some_and(|f| self.view.to_screen(*f).distance(self.view.to_screen(at)) < 10.0);
            if self.drawing.is_empty() {
                self.area = None;
            }
            if r.double_clicked() || (closes && self.drawing.len() > 2) {
                if self.drawing.len() > 2 {
                    self.area = Some(MapArea::Polygon(self.drawing.drain(..).map(|p| MAP.to_geo(p)).collect()));
                }
            } else {
                self.drawing.push(at);
            }
        }
    }

    // --- Options -------------------------------------------------------------------------

    fn options(&mut self, ui: &mut Ui, s: &mut State) {
        let o = &mut self.options;
        segmented(ui, &mut o.sewer, &[(false, "Water supply"), (true, "Sewers")]);
        property(ui, "Flow units", |ui| {
            if o.sewer {
                choice(ui, "flow", &mut o.sewers.flow_units, SwmmFlowUnit::ALL.iter().copied(), |u| u.to_string())
            } else {
                choice(ui, "flow", &mut o.water.flow_units, FlowUnit::ALL.iter().copied(), |u| u.to_string())
            }
        });
        let suggested = self.area.as_ref().map(MapArea::suggested_crs);
        let center = self.area.as_ref().and_then(|a| {
            let b = BBox::from_points(a.outline().iter().map(|g| Point2::new(g.lon, g.lat)))?;
            Some(b.center())
        });
        // The 3° zones are the national grid of Türkiye.
        let national = center
            .filter(|c| (25.5..=45.5).contains(&c.x) && (35.5..=42.5).contains(&c.y))
            .map(|c| Crs::turef(((c.x / 3.0).round() * 3.0).clamp(27.0, 45.0) as u8));
        property(ui, "Coordinate system", |ui| {
            choice(ui, "crs", &mut o.crs, [None].into_iter().chain(national.map(Some)), |c| match (c, &suggested) {
                (Some(c), _) | (None, Some(c)) => c.display_name(),
                _ => "UTM zone of the area".into(),
            })
        });

        section(ui, "Streets");
        ui.horizontal_wrapped(|ui| {
            for class in RoadClass::ALL {
                let mut on = o.query.classes.contains(class);
                if ui.checkbox(&mut on, class.display_name()).changed() {
                    if on { o.query.classes.push(*class) } else { o.query.classes.retain(|c| c != class) }
                }
            }
        });
        if s.prefs.map.overpass_mode == OverpassMode::Custom {
            property(ui, "Largest area", |ui| fields::number(ui, "km2", &mut o.query.max_area_km2, "km²", 0.1..=2000.0));
        }
        property(ui, "Join ends within", |ui| fields::number(ui, "snap", &mut o.graph.snap_m, "m", 0.0..=50.0));
        property(ui, "Drop dead ends below", |ui| fields::number(ui, "stub", &mut o.graph.min_stub_m, "m", 0.0..=500.0));
        let (hint, label) = match (o.sewer, GraphOptions::for_sewers(&o.sewers.design, o.diameter).max_edge_m) {
            (true, Some(d)) => (format!("{} by the criteria", fmt_num(d)), "Manhole spacing"),
            _ => ("250".into(), "Node spacing up to"),
        };
        property(ui, label, |ui| fields::optional(ui, "spacing", &mut o.graph.max_edge_m, &hint, "m", 10.0..=5000.0));
        property(ui, "Separate parts", |ui| switch(ui, &mut o.graph.largest_component_only, "Keep the largest only"));

        section(ui, "Ground");
        switch(ui, &mut o.elevations, "Look up ground elevations");
        if o.elevations {
            self.source.show(ui, s, false);
        } else {
            let what = if o.sewer { "Without ground elevations, flow directions and depths cannot be determined." } else { "All elevations will be 0." };
            message(ui, Severity::Caution, what);
        }

        section(ui, if o.sewer { "Sewers" } else { "Mains" });
        let design = if o.sewer { &o.sewers.design } else { &o.water.design };
        let least = |c: Criterion| design.value(c).map_or_else(|| "required".into(), |v| format!("{} by the criteria", fmt_num(v)));
        let diameter = least(if o.sewer { Criterion::MinSewerDiameter } else { Criterion::MinMainDiameter });
        let (cover, pressure) = (least(Criterion::SewerCover), least(Criterion::MinPressure));
        property(ui, "Starting diameter", |ui| fields::optional(ui, "diameter", &mut o.diameter, &diameter, "mm", 10.0..=5000.0));
        if o.sewer {
            property(ui, "Cover", |ui| fields::optional(ui, "cover", &mut o.sewers.cover_m, &cover, "m", 0.0..=30.0));
            let mut on = o.sewers.outfalls != Outfalls::None;
            if switch(ui, &mut on, "Outfall at the lowest street of each part").changed() {
                o.sewers.outfalls = if on { Outfalls::LowestGround } else { Outfalls::None };
            }
        } else {
            let mut on = o.water.supply != Supply::None;
            if switch(ui, &mut on, "Reservoir at the highest street of each part").changed() {
                o.water.supply = if on { Supply::HighestGround { head_above_ground_m: None } } else { Supply::None };
            }
            if let Supply::HighestGround { head_above_ground_m } = &mut o.water.supply {
                property(ui, "Head above ground", |ui| fields::optional(ui, "head", head_above_ground_m, &pressure, "m", 0.0..=500.0));
            }
            let mut on = o.water.laterals.is_some();
            if switch(ui, &mut on, "Service pipe to each building").changed() {
                o.water.laterals = on.then_some(Laterals { diameter_mm: 32.0, max: 2000 });
            }
            if let Some(l) = &mut o.water.laterals {
                property(ui, "Service pipe diameter", |ui| fields::number(ui, "lateral", &mut l.diameter_mm, "mm", 10.0..=300.0));
            }
        }

        section(ui, if o.sewer { "Dry weather flow" } else { "Demand" });
        demand(ui, &mut o.demand, o.sewer);
        if o.sewer {
            section(ui, "Rain");
            let mut on = o.sewers.catchments.is_some();
            if switch(ui, &mut on, "Subcatchment for each manhole").changed() {
                o.sewers.catchments = on.then(CatchmentOptions::default);
            }
            if let Some(c) = &mut o.sewers.catchments {
                property(ui, "Street width if not mapped", |ui| fields::number(ui, "width", &mut c.street_width_m, "m", 0.0..=100.0));
                property(ui, "Reach from the manhole", |ui| fields::optional(ui, "reach", &mut c.reach_m, "whole area", "m", 5.0..=1000.0));
                message(ui, Severity::Info, "Enter the rainfall afterwards under Network, Design storm. None is assumed.");
            }
        }
    }

    // --- Work ----------------------------------------------------------------------------

    fn key(&self) -> Option<Key> {
        let mut o = self.options.clone();
        let people = o.demand.basis != DemandBasis::None;
        o.query.buildings = people || (!o.sewer && o.water.laterals.is_some()) || (o.sewer && o.sewers.catchments.is_some());
        Some((self.area.clone()?, o, self.source.file()))
    }

    fn start(&mut self, s: &State) {
        (self.problem, self.result) = (None, None);
        let Some(key) = self.key() else { return };
        let (area, o, _) = key.clone();
        let crs = o.crs.clone().unwrap_or_else(|| area.suggested_crs());
        let plan = match o.elevations.then(|| self.source.plan(s, Some(crs.clone()))).transpose() {
            Ok(p) => p,
            Err(e) => return self.problem = Some(format!("Ground elevations: {e}.")),
        };
        let known = self.data.as_ref().filter(|d| d.0 == area && d.1 == o.query).map(|d| Arc::clone(&d.2));
        let (settings, phase) = (s.prefs.map.clone(), Arc::clone(&self.phase));
        self.asked = Some(key);
        self.task = Some(Task::spawn(&s.ctx, "Network generation", move |job| {
            let tell = |t| *phase.lock().unwrap_or_else(PoisonError::into_inner) = t;
            generate(&area, &o, crs, plan, known, &settings, tell, job)
        }));
    }

    fn poll(&mut self) {
        let Some(result) = self.task.as_mut().and_then(Task::poll) else { return };
        let cancelled = self.task.take().is_some_and(|t| t.is_cancelled());
        match result.and_then(|r| r) {
            Ok(g) => {
                self.data = self.asked.as_ref().map(|k| (k.0.clone(), k.1.query.clone(), Arc::clone(&g.data)));
                self.result = Some(g);
            }
            Err(_) if cancelled => {}
            Err(e) => self.problem = Some(e),
        }
    }

    fn outcome(&self, ui: &mut Ui) {
        if let Some(e) = &self.problem {
            message(ui, Severity::Alarm, e.as_str());
        }
        if let Some(t) = &self.task {
            progress(ui, t.progress(), *self.phase.lock().unwrap_or_else(PoisonError::into_inner));
            if ui.add(Button::new("Stop")).clicked() {
                t.cancel();
            }
        }
        let Some(g) = &self.result else { return };
        section(ui, "Generated network");
        for (label, value) in &g.summary {
            property(ui, label, |ui| ui.label(value));
        }
        g.cautions.iter().for_each(|n| _ = message(ui, Severity::Caution, n.as_str()));
        g.notes.iter().for_each(|n| _ = message(ui, Severity::Info, n.as_str()));
        ui.add_space(8.0);
    }
}

fn demand(ui: &mut Ui, d: &mut DemandOptions, sewer: bool) {
    #[derive(Clone, Copy, PartialEq)]
    enum Basis {
        None,
        Total,
        Population,
        FloorArea,
    }
    let mut basis = match d.basis {
        DemandBasis::None => Basis::None,
        DemandBasis::Total { .. } => Basis::Total,
        DemandBasis::Population { .. } => Basis::Population,
        DemandBasis::FloorArea { .. } => Basis::FloorArea,
    };
    property(ui, "Based on", |ui| {
        let all = [Basis::None, Basis::Total, Basis::Population, Basis::FloorArea];
        if choice(ui, "basis", &mut basis, all, |b| match b {
            Basis::None => "Not included".into(),
            Basis::Total => "Total flow".into(),
            Basis::Population => "Population".into(),
            Basis::FloorArea => "Floor area".into(),
        }) {
            d.basis = match basis {
                Basis::None => DemandBasis::None,
                Basis::Total => DemandBasis::Total { lps: 0.0 },
                Basis::Population => DemandBasis::Population { persons: 0.0, litres_per_person_day: 0.0 },
                Basis::FloorArea => DemandBasis::FloorArea { lps_per_100m2: 0.0 },
            };
        }
    });
    match &mut d.basis {
        DemandBasis::None => return,
        DemandBasis::Total { lps } => property(ui, "Average flow", |ui| fields::number(ui, "lps", lps, "L/s", 0.0..=1e5)),
        DemandBasis::Population { persons, litres_per_person_day } => {
            property(ui, "Inhabitants", |ui| fields::number(ui, "persons", persons, "", 0.0..=1e8));
            let label = if sewer { "Waste water per person" } else { "Water per person" };
            property(ui, label, |ui| fields::number(ui, "lpd", litres_per_person_day, "L/day", 0.0..=5000.0))
        }
        DemandBasis::FloorArea { lps_per_100m2 } => {
            property(ui, "Flow per 100 m² of floor", |ui| fields::number(ui, "area", lps_per_100m2, "L/s", 0.0..=100.0))
        }
    };
    property(ui, "Storeys if not mapped", |ui| fields::number(ui, "levels", &mut d.assumed_levels, "", 0.5..=100.0));
    property(ui, "Farthest building from a street", |ui| fields::number(ui, "far", &mut d.reach_m, "m", 1.0..=5000.0));
}

#[allow(clippy::too_many_arguments)]
fn generate(
    area: &MapArea, o: &Options, crs: Crs, ground: Option<Plan>, known: Option<Arc<OsmData>>, settings: &MapSettings,
    tell: impl Fn(&'static str), job: &Job,
) -> Result<Generated, String> {
    tell("Downloading streets");
    let data = match known {
        Some(d) => d,
        None => Arc::new(fetch_osm(&Http::new(), settings, area, &o.query, job).map_err(|e| e.to_string())?),
    };
    tell("Connecting streets");
    let mut graph_options = o.graph.clone();
    if o.sewer {
        let spacing = GraphOptions::for_sewers(&o.sewers.design, o.diameter).max_edge_m;
        // The field starts with the general spacing; the criteria are stricter for manholes.
        graph_options.max_edge_m = o.graph.max_edge_m.filter(|d| *d != 250.0).or(spacing);
    } else {
        graph_options.max_edge_m = o.graph.max_edge_m.or(Some(250.0));
    }
    let mut g = RoadGraph::build(&data, area, &crs, &graph_options, job).map_err(|e| e.to_string())?;
    let mut cautions = Vec::new();
    if let Some(plan) = ground {
        tell("Looking up ground elevations");
        match look_up(plan, &g.elevation_requests(), job) {
            Ok(f) => {
                g.set_elevations(&f);
                g.notes.extend(f.notes);
            }
            Err(e) if job.is_cancelled() => return Err(e),
            Err(e) => cautions.push(format!("Ground elevations are missing: {e} Generate again to retry; the streets are kept.")),
        }
    }
    tell("Building the network");
    let lines = g.edges.iter().map(|e| e.points.iter().map(|p| mercator(crs.to_geo(*p))).collect()).collect();
    let mut summary = vec![("Streets", format!("{} km", grouped(g.total_length_m() / 1000.0, 1)))];
    let (model, notes, flow, missing) = if o.sewer {
        let options = SewerOptions { start_diameter_mm: o.diameter, inflow: o.demand.clone(), ..o.sewers.clone() };
        let b = build_swmm(&g, &options, job).map_err(|e| e.to_string())?;
        summary.push(("Manholes", b.model.junctions.len().to_string()));
        summary.push(("Conduits", b.model.conduits.len().to_string()));
        if !b.model.subcatchments.is_empty() {
            summary.push(("Subcatchments", b.model.subcatchments.len().to_string()));
        }
        if let Some(d) = b.directions {
            summary.push(("Flow directions from", d.to_string()));
        }
        (Model::Swmm(Arc::new(b.model)), b.notes, b.demand_lps, b.missing_elevations)
    } else {
        let options = WaterOptions { start_diameter_mm: o.diameter, demand: o.demand.clone(), ..o.water.clone() };
        let b = build_epanet(&g, &options, job).map_err(|e| e.to_string())?;
        summary.push(("Junctions", b.model.junctions.len().to_string()));
        summary.push(("Pipes", b.model.pipes.len().to_string()));
        (Model::Epanet(Arc::new(b.model)), b.notes, b.demand_lps, b.missing_elevations)
    };
    if o.demand.basis != DemandBasis::None {
        summary.push((if o.sewer { "Dry weather flow" } else { "Demand" }, format!("{} L/s", grouped(flow, 2))));
    }
    if missing > 0 && o.elevations && cautions.is_empty() {
        cautions.push(format!("{missing} nodes have no ground elevation."));
    }
    Ok(Generated { data, model, lines, summary, cautions, notes })
}

impl DialogView for AutoMap {
    fn name(&self) -> &'static str {
        "Generate from map"
    }

    fn show(&mut self, ctx: &Context, s: &mut State) -> bool {
        self.poll();
        let key = self.key();
        if self.task.is_none() && self.result.is_some() && key != self.asked {
            self.result = None;
        }
        let limit = if s.prefs.map.overpass_mode == OverpassMode::Custom { self.options.query.max_area_km2 } else { 25.0 };
        let problem = self.area.as_ref().and_then(|a| a.validate(limit).err()).map(|e| e.to_string());
        let ready = self.task.is_none() && (self.result.is_some() || (key.is_some() && problem.is_none()));
        let label = if self.result.is_some() { "Create network" } else { "Generate" };
        let action = Dialog::new(self.name(), Icon::ROUTE_PLANNING, [1040.0, 720.0]).accept(label, ready).show(ctx, |ui| {
            let (width, height) = (ui.available_width(), ui.clip_rect().height() - 14.0);
            let side = 390.0f32.min(width * 0.46);
            ui.horizontal_top(|ui| {
                let column = |w: f32| (vec2(w, height), Layout::top_down(Align::Min));
                let (size, layout) = column((width - side - 14.0).max(200.0));
                ui.allocate_ui_with_layout(size, layout, |ui| self.map(ui, s, height));
                let (size, layout) = column(side);
                ui.allocate_ui_with_layout(size, layout, |ui| {
                    egui::ScrollArea::vertical().id_salt("options").auto_shrink([false, false]).max_height(height).show(ui, |ui| {
                        ui.set_max_width((side - 18.0).max(160.0));
                        if let Some(e) = &problem {
                            message(ui, Severity::Caution, e.as_str());
                        }
                        self.outcome(ui);
                        ui.add_enabled_ui(self.task.is_none(), |ui| self.options(ui, s));
                        if s.prefs.map.overpass_mode == OverpassMode::Public {
                            ui.add_space(6.0);
                            ui.label(RichText::new(PUBLIC_OVERPASS_NOTE).small().color(palette(ui.ctx()).element_neutral));
                        }
                    });
                });
            });
        });
        match action {
            DialogAction::Accept => match self.result.take() {
                Some(g) => {
                    let name = if self.options.sewer { "Sewers from map" } else { "Water network from map" };
                    s.leave_for(Next::Show(g.model, name.into(), Some(g.data)));
                    return false;
                }
                None => self.start(s),
            },
            DialogAction::Close => return false,
            DialogAction::None => {}
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use egui_kittest::kittest::Queryable;
    use openbridge_egui::Scheme;
    use uyuflow_core::geo::osm::parse_overpass;

    use super::*;
    use crate::prefs::Prefs;
    use crate::ui_tests::{shot, window};

    /// Two streets crossing near Ankara, one house.
    fn streets() -> OsmData {
        let geometry = |p: &[(f64, f64)]| {
            p.iter().map(|(a, o)| format!(r#"{{"lat":{a},"lon":{o}}}"#)).collect::<Vec<_>>().join(",")
        };
        let way = |id: i32, nodes: &str, tags: &str, p: &[(f64, f64)]| {
            format!(r#"{{"type":"way","id":{id},"nodes":[{nodes}],"tags":{{{tags}}},"geometry":[{}]}}"#, geometry(p))
        };
        let house = [(39.9202, 32.8502), (39.9203, 32.8502), (39.9203, 32.8504), (39.9202, 32.8504), (39.9202, 32.8502)];
        let all = [
            way(1, "1,2,3", r#""highway":"residential","name":"Atatürk Caddesi""#, &[(39.92, 32.848), (39.92, 32.85), (39.92, 32.852)]),
            way(2, "4,2,5", r#""highway":"residential","name":"Çınar Sokak""#, &[(39.918, 32.85), (39.92, 32.85), (39.922, 32.85)]),
            way(3, "6,7,8,9,6", r#""building":"apartments","building:levels":"4""#, &house),
        ];
        parse_overpass(&format!(r#"{{"version":0.6,"osm3s":{{"timestamp_osm_base":"2026-01-01T00:00:00Z"}},"elements":[{}]}}"#, all.join(",")))
            .unwrap()
    }

    fn dialog(s: &State, sewer: bool) -> AutoMap {
        let mut d = AutoMap::new(s);
        d.options.sewer = sewer;
        d.options.elevations = false;
        d.options.demand.basis = DemandBasis::Population { persons: 100.0, litres_per_person_day: 86.4 };
        d.area = Some(MapArea::Bbox { south: 39.917, west: 32.847, north: 39.923, east: 32.853 });
        let b = BBox::from_points(d.area.as_ref().unwrap().outline().into_iter().map(mercator)).unwrap();
        d.view.fit(b, 30.0);
        // Downloaded before: the test works without a network.
        let key = d.key().unwrap();
        d.data = Some((key.0, key.1.query, Arc::new(streets())));
        d
    }

    #[test]
    fn streets_become_a_network() {
        for (scheme, sewer) in [(Scheme::Day, false), (Scheme::Night, true)] {
            let mut prefs = Prefs::default();
            prefs.theme.scheme = scheme;
            // No requests from tests.
            prefs.map.tile_url = "http://localhost:9/{z}/{x}/{y}.png".into();
            let mut w = window(prefs, [1360.0, 860.0]);
            let d = dialog(&w.state().state, sewer);
            w.state_mut().state.open(d);
            w.run_steps(4);
            shot(&mut w, &format!("auto-map-{}", scheme.name()));
            w.get_by_label("Generate").click();
            for _ in 0..500 {
                w.step();
                if w.query_by_label("Create network").is_some() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            w.run_steps(3);
            shot(&mut w, &format!("auto-map-result-{}", scheme.name()));
            w.get_by_label("Create network").click();
            w.run_steps(4);
            shot(&mut w, &format!("auto-map-network-{}", scheme.name()));
            let doc = &w.state().state.doc;
            assert!(doc.is_dirty() && doc.crs() == Some(Crs::Utm { zone: 36, north: true }));
            if sewer {
                let m = doc.swmm().unwrap();
                let flow: f64 = m.junctions.iter().map(|j| j.inflow.baseline).sum();
                assert!(m.conduits.len() >= 4 && (flow - 0.1).abs() < 1e-6, "{flow}");
            } else {
                let m = doc.epanet().unwrap();
                let demand: f64 = m.junctions.iter().flat_map(|j| &j.demands).map(|d| d.base).sum();
                assert!(m.pipes.len() >= 4 && (demand - 0.1).abs() < 1e-6, "{demand}");
            }
        }
    }

    #[test]
    fn the_area_is_drawn_on_the_map() {
        let mut prefs = Prefs::default();
        prefs.map.tile_url = "http://localhost:9/{z}/{x}/{y}.png".into();
        let mut w = window(prefs, [1360.0, 860.0]);
        w.state_mut().state.send(crate::command::Command::AutoMap);
        w.run_steps(4);
        w.get_by_label("Rectangle").click();
        w.run_steps(2);
        let map = w.get_by_label("Street map").rect();
        let (a, b) = (map.center() - vec2(60.0, 40.0), map.center() + vec2(60.0, 40.0));
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Default::default() };
        w.event(egui::Event::PointerMoved(a));
        w.event(button(a, true));
        w.step();
        for t in [0.3, 0.6, 1.0] {
            w.event(egui::Event::PointerMoved(a.lerp(b, t)));
            w.step();
        }
        w.event(button(b, false));
        w.run_steps(3);
        // Far too large at this zoom, and said so before anything is sent.
        assert!(w.query_by_label_contains("Choose at most 25 km²").is_some());
    }
}
