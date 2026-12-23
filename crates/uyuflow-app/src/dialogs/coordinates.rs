//! Coordinate system of the project: which one it is, converting to another one, and moving the network.

use std::sync::Arc;

use egui::{Align2, Context, Ui};
use openbridge_egui::{Button, Dialog, DialogAction, Icon, Severity, message, segmented};
use uyuflow_core::epanet::model::MapUnits;
use uyuflow_core::geo::crs::{Crs, CrsGuess, GeoCoord, local_anchor};
use uyuflow_core::geometry::{BBox, Point2};
use uyuflow_core::project::ProjectSettings;
use uyuflow_core::util::fmt_trim;

use super::DialogView;
use crate::document::Model;
use crate::edit;
use crate::fields;
use crate::properties::form::{ANY, Form, POSITIVE, fact, note};
use crate::properties::{heading, memo};
use crate::state::State;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Work {
    State,
    Convert,
    Move,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Sort {
    Unknown,
    Geographic,
    Utm,
    Turef,
    Grid,
    WebMercator,
    Local,
}

impl Sort {
    const PROJECTED: [Self; 5] = [Self::Geographic, Self::Utm, Self::Turef, Self::Grid, Self::WebMercator];

    const fn name(self) -> &'static str {
        match self {
            Self::Unknown => "Not stated",
            Self::Geographic => "Longitude and latitude (WGS 84)",
            Self::Utm => "UTM zone (WGS 84)",
            Self::Turef => "TUREF / ITRF96, 3° zone",
            Self::Grid => "Other transverse Mercator grid",
            Self::WebMercator => "Web Mercator",
            Self::Local => "Drawing placed at a known point",
        }
    }
}

/// Input of a coordinate system. It keeps the values of all sorts while one tries them out.
#[derive(Debug, Clone, PartialEq)]
struct System {
    sort: Sort,
    zone: u32,
    north: bool,
    meridian: u8,
    name: String,
    central: f64,
    scale: f64,
    east: f64,
    northing: f64,
    origin: Point2,
    geo: GeoCoord,
    unit: f64,
    rotation: f64,
}

impl System {
    fn of(crs: Option<&Crs>, model: &Model) -> Self {
        let mut s = Self {
            sort: Sort::Unknown,
            zone: 36,
            north: true,
            meridian: 33,
            name: "Local grid".into(),
            central: 33.0,
            scale: 1.0,
            east: 500_000.0,
            northing: 0.0,
            origin: Point2::default(),
            geo: GeoCoord::default(),
            unit: 1.0,
            rotation: 0.0,
        };
        if let Some(b) = model.bounds()
            && let Crs::Local { origin, meters_per_unit, .. } = local_anchor(b, GeoCoord::default(), model.is_si())
        {
            (s.origin, s.unit) = (Point2::new(neat(origin.x), neat(origin.y)), meters_per_unit);
        }
        match crs {
            None => {}
            Some(Crs::Wgs84) => s.sort = Sort::Geographic,
            Some(Crs::WebMercator) => s.sort = Sort::WebMercator,
            Some(Crs::Utm { zone, north }) => (s.sort, s.zone, s.north) = (Sort::Utm, u32::from(*zone), *north),
            Some(c @ Crs::TransverseMercator { central_meridian, .. }) if c.epsg().is_some() => {
                (s.sort, s.meridian) = (Sort::Turef, *central_meridian as u8);
            }
            Some(Crs::TransverseMercator { name, central_meridian, scale, false_easting, false_northing }) => {
                s.sort = Sort::Grid;
                (s.name, s.central, s.scale) = (name.clone(), *central_meridian, *scale);
                (s.east, s.northing) = (*false_easting, *false_northing);
            }
            Some(Crs::Local { origin, geo, meters_per_unit, rotation_deg }) => {
                (s.sort, s.origin, s.geo, s.unit, s.rotation) = (Sort::Local, *origin, *geo, *meters_per_unit, *rotation_deg);
            }
        }
        s
    }

    fn crs(&self) -> Option<Crs> {
        Some(match self.sort {
            Sort::Unknown => return None,
            Sort::Geographic => Crs::Wgs84,
            Sort::Utm => Crs::Utm { zone: self.zone as u8, north: self.north },
            Sort::Turef => Crs::turef(self.meridian),
            Sort::Grid => Crs::TransverseMercator {
                name: self.name.clone(),
                central_meridian: self.central,
                scale: self.scale,
                false_easting: self.east,
                false_northing: self.northing,
            },
            Sort::WebMercator => Crs::WebMercator,
            Sort::Local => Crs::Local { origin: self.origin, geo: self.geo, meters_per_unit: self.unit, rotation_deg: self.rotation },
        })
    }

    fn show(&mut self, ui: &mut Ui, model: &Model, sorts: impl IntoIterator<Item = Sort>) {
        let mut f = Form::default();
        f.choice(ui, "System", &mut self.sort, sorts, |k| k.name().into());
        let code = self.crs().and_then(|c| c.epsg()).map(|c| c.to_string()).unwrap_or_default();
        let known = |t: &str| {
            let digits = t.trim().trim_start_matches(|c: char| !c.is_ascii_digit());
            let code = digits.parse().map_err(|_| "Not a code. Write for example 32636".to_owned())?;
            Crs::from_epsg(code).ok_or_else(|| format!("EPSG {code} is not known here. If it is a transverse Mercator grid, enter its values under \"{}\"", Sort::Grid.name()))
        };
        f.help("Number of the system in the EPSG list. Files from surveyors and GIS programs often name it.").row(ui, "EPSG code", |ui| {
            if let Some(crs) = fields::parsed(ui, "EPSG code", &code, "none", "", Align2::RIGHT_CENTER, known)
                && self.crs().as_ref() != Some(&crs)
            {
                *self = Self::of(Some(&crs), model);
            }
            false
        });
        match self.sort {
            Sort::Utm => {
                f.help("Zone 1 begins at 180° W, each is 6° wide. Zone 36 covers 30° to 36° E.").count(ui, "Zone", &mut self.zone, 1..=60);
                f.row(ui, "Hemisphere", |ui| segmented(ui, &mut self.north, &[(true, "North"), (false, "South")]));
            }
            Sort::Turef => {
                f.choice(ui, "Central meridian", &mut self.meridian, (27..=45).step_by(3), |m| format!("{m}° E (TM{m})"));
            }
            Sort::Grid => {
                f.text(ui, "Name", &mut self.name, "");
                f.number(ui, "Central meridian", &mut self.central, "°", -180.0..=180.0);
                f.number(ui, "Scale factor", &mut self.scale, "", 0.9..=1.1);
                f.number(ui, "False easting", &mut self.east, "m", ANY);
                f.number(ui, "False northing", &mut self.northing, "m", ANY);
            }
            Sort::Local => {
                note(ui, "Give one point of the drawing and its position on the earth.");
                f.number(ui, "Point, x", &mut self.origin.x, "", ANY);
                f.number(ui, "Point, y", &mut self.origin.y, "", ANY);
                f.number(ui, "Latitude", &mut self.geo.lat, "° N", -85.0..=85.0);
                f.number(ui, "Longitude", &mut self.geo.lon, "° E", -180.0..=180.0);
                f.help("1 when the drawing is in metres, 0.3048 when it is in feet.").number(ui, "One drawing unit", &mut self.unit, "m", POSITIVE);
                f.help("Counterclockwise turn of the drawing on the earth.").number(ui, "Rotation", &mut self.rotation, "°", -360.0..=360.0);
            }
            Sort::Unknown | Sort::Geographic | Sort::WebMercator => {}
        }
    }
}

/// What the coordinates look like, and why.
fn suggestion(model: &Model) -> (String, Option<Crs>) {
    let Some(b) = model.bounds() else {
        return ("The network is empty. State the system before you draw on the street map.".into(), None);
    };
    let range = format!("x is {} and y is {}", span(b.min_x, b.max_x), span(b.min_y, b.max_y));
    match model.crs_guess() {
        CrsGuess::Certain(crs) => (format!("{range}. This fits longitude and latitude of a town."), Some(crs)),
        CrsGuess::ProjectedUnknownZone => (
            format!("{range}. This looks like metres in a grid such as UTM. The numbers do not tell the zone, so take it from the source of the data."),
            None,
        ),
        CrsGuess::Schematic => {
            (format!("{range}. This looks like a drawing without a position on the earth. You can place it at a known point."), None)
        }
    }
}

fn span(a: f64, b: f64) -> String {
    let digits = if (b - a).abs() < 1.0 { 5 } else { 1 };
    format!("{} to {}", fmt_trim(a, digits), fmt_trim(b, digits))
}

fn neat(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

fn position(g: GeoCoord) -> String {
    let (ns, ew) = (if g.lat < 0.0 { "S" } else { "N" }, if g.lon < 0.0 { "W" } else { "E" });
    format!("{:.5}° {ns}, {:.5}° {ew}", g.lat.abs(), g.lon.abs())
}

/// Where a network with these limits is on the earth. An error says why it cannot be there.
pub fn landing(crs: &Crs, b: BBox) -> Result<(String, String, Option<String>), String> {
    let corners = [(b.min_x, b.min_y), (b.max_x, b.min_y), (b.max_x, b.max_y), (b.min_x, b.max_y)].map(|(x, y)| Point2::new(x, y));
    if corners.iter().any(|p| !crs.to_geo(*p).is_valid()) || (crs.is_geographic() && corners.iter().any(|p| p.x.abs() > 180.0)) {
        return Err("The coordinates of the network are not possible in this system.".into());
    }
    let centre = crs.to_geo(b.center());
    let km = |m: f64| if m < 1000.0 { format!("{m:.0} m") } else { format!("{:.1} km", m / 1000.0) };
    let size = format!("{} × {}", km(crs.distance_m(corners[0], corners[1])), km(crs.distance_m(corners[0], corners[3])));
    let middle = match crs {
        Crs::Utm { zone, .. } => Some(f64::from(*zone) * 6.0 - 183.0),
        Crs::TransverseMercator { central_meridian, .. } => Some(*central_meridian),
        _ => None,
    };
    let away = middle.map(|m| (centre.lon - m).abs()).filter(|d| *d > 4.0);
    let doubt = away.map(|d| format!("The network would be {d:.0}° beside the middle of this zone. The zone is probably another one."));
    Ok((position(centre), size, doubt))
}

/// Changes every position of the project.
fn transform(model: &mut Model, digits: i32, f: impl Fn(Point2) -> Point2) {
    let k = 10_f64.powi(digits);
    let f = |p: Point2| {
        let q = f(p);
        Point2::new((q.x * k).round() / k, (q.y * k).round() / k)
    };
    let area = |b: BBox| {
        let corners = [(b.min_x, b.min_y), (b.max_x, b.min_y), (b.max_x, b.max_y), (b.min_x, b.max_y)];
        BBox::from_points(corners.map(|(x, y)| f(Point2::new(x, y)))).unwrap_or(b)
    };
    let line = |v: &mut Vec<Point2>| v.iter_mut().for_each(|p| *p = f(*p));
    macro_rules! nodes {
        ($m:ident: $($list:ident),+) => { $(
            for n in &mut $m.$list {
                let p = f(Point2::new(n.x, n.y));
                (n.x, n.y) = (p.x, p.y);
            }
        )+ };
    }
    macro_rules! links {
        ($m:ident: $($list:ident),+) => { $( $m.$list.iter_mut().for_each(|l| line(&mut l.vertices)); )+ };
    }
    match model {
        Model::Epanet(m) => {
            let m = Arc::make_mut(m);
            nodes!(m: junctions, reservoirs, tanks, labels);
            links!(m: pipes, pumps, valves);
            m.backdrop.dimensions = m.backdrop.dimensions.map(area);
        }
        Model::Swmm(m) => {
            let m = Arc::make_mut(m);
            nodes!(m: junctions, outfalls, storages, dividers);
            links!(m: conduits, pumps, orifices, weirs, outlets);
            m.subcatchments.iter_mut().for_each(|a| line(&mut a.polygon));
            m.rain_gages.iter_mut().for_each(|g| g.position = g.position.map(f));
            m.map_extent = m.map_extent.map(area);
            let mesh = Arc::make_mut(&mut m.surface_mesh);
            nodes!(mesh: vertices);
        }
    }
    if let Some(b) = &mut settings_mut(model).backdrop {
        b.extent = area(b.extent);
    }
}

fn settings_mut(model: &mut Model) -> &mut ProjectSettings {
    match model {
        Model::Epanet(m) => &mut Arc::make_mut(m).settings,
        Model::Swmm(m) => &mut Arc::make_mut(m).settings,
    }
}

/// Converts all positions to another system and states it.
fn convert(model: &mut Model, from: &Crs, to: &Crs) {
    // Tenths of a millimetre.
    transform(model, if to.is_geographic() { 9 } else { 4 }, |p| to.from_geo(from.to_geo(p)));
    let degrees = to.is_geographic();
    settings_mut(model).crs = Some(to.clone());
    match model {
        Model::Epanet(m) => {
            let m = Arc::make_mut(m);
            m.backdrop.units = if degrees { MapUnits::Degrees } else { MapUnits::Meters };
        }
        Model::Swmm(m) => {
            let m = Arc::make_mut(m);
            m.map_units = Some(if degrees { "Degrees" } else { "Meters" }.into());
        }
    }
}

/// Scales and turns about a point, then shifts.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Shift {
    dx: f64,
    dy: f64,
    factor: f64,
    angle: f64,
}

impl Shift {
    const NONE: Self = Self { dx: 0.0, dy: 0.0, factor: 1.0, angle: 0.0 };

    fn apply(self, about: Point2, p: Point2) -> Point2 {
        let (s, c) = self.angle.to_radians().sin_cos();
        let (x, y) = ((p.x - about.x) * self.factor, (p.y - about.y) * self.factor);
        Point2::new(about.x + x * c - y * s + self.dx, about.y + x * s + y * c + self.dy)
    }
}

pub struct Coordinates {
    work: Work,
    system: System,
    target: System,
    shift: Shift,
    lengths: bool,
    /// State of the project that the inputs were taken from.
    stated: Option<Crs>,
}

impl Coordinates {
    pub fn new(s: &State) -> Self {
        let (model, crs) = (s.doc.model(), s.doc.crs());
        let mut target = System::of(None, model);
        if let Some((crs, b)) = crs.as_ref().zip(model.bounds()) {
            // The usual reason to convert is to go from degrees to metres.
            let utm = Crs::utm_for(crs.to_geo(b.center()));
            target = System::of(Some(if crs.is_geographic() { &utm } else { &Crs::Wgs84 }), model);
        } else {
            target.sort = Sort::Utm;
        }
        let stated = model.settings().crs.clone();
        Self { work: Work::State, system: System::of(crs.as_ref(), model), target, shift: Shift::NONE, lengths: false, stated }
    }

    /// The changed project, or why there is none.
    fn result(&self, model: &Model, now: Option<&Crs>) -> Result<Model, Option<String>> {
        let mut new = model.clone();
        match self.work {
            Work::State => {
                let crs = self.system.crs();
                if let (Some(crs), Some(b)) = (&crs, model.bounds()) {
                    landing(crs, b).map_err(Some)?;
                }
                if crs == model.settings().crs {
                    return Err(None);
                }
                settings_mut(&mut new).crs = crs;
            }
            Work::Convert => {
                let from = now.ok_or_else(|| Some("State the present system first. Without it the network cannot be converted.".to_owned()))?;
                let to = self.target.crs().ok_or(None)?;
                let b = model.bounds().ok_or_else(|| Some("The network is empty.".to_owned()))?;
                landing(from, b).map_err(Some)?;
                if *from == to {
                    return Err(Some("The network is in this system already.".into()));
                }
                convert(&mut new, from, &to);
                let after = new.bounds().filter(|b| [b.min_x, b.min_y, b.max_x, b.max_y].iter().all(|v| v.is_finite()));
                landing(&to, after.ok_or_else(|| Some("The network does not fit into this system.".to_owned()))?).map_err(Some)?;
            }
            Work::Move => {
                let b = model.bounds().ok_or_else(|| Some("The network is empty.".to_owned()))?;
                if self.shift == Shift::NONE {
                    return Err(None);
                }
                let digits = if now.is_some_and(Crs::is_geographic) { 9 } else { 4 };
                transform(&mut new, digits, |p| self.shift.apply(b.center(), p));
                if let (Some(old), Some(moved)) = (&model.settings().backdrop, &mut settings_mut(&mut new).backdrop) {
                    // A picture stays upright.
                    let (upright, e) = (Shift { angle: 0.0, ..self.shift }, old.extent);
                    let corners = [(e.min_x, e.min_y), (e.max_x, e.max_y)].map(|(x, y)| upright.apply(b.center(), Point2::new(x, y)));
                    moved.extent = BBox::from_points(corners).unwrap_or(e);
                }
            }
        }
        Ok(new)
    }
}

/// Limits, position and size of the network in a system.
fn place(ui: &mut Ui, title: &str, crs: Option<&Crs>, bounds: BBox) {
    ui.push_id(title, |ui| {
        heading(ui, title);
        fact(ui, "x", span(bounds.min_x, bounds.max_x), "");
        fact(ui, "y", span(bounds.min_y, bounds.max_y), "");
        let Some(crs) = crs else { return };
        match landing(crs, bounds) {
            Ok((centre, size, doubt)) => {
                fact(ui, "Centre", centre, "");
                fact(ui, "Size on the ground", size, "");
                if let Some(doubt) = doubt {
                    message(ui, Severity::Caution, doubt);
                }
            }
            Err(why) => _ = message(ui, Severity::Warning, why),
        }
    });
}

impl DialogView for Coordinates {
    fn name(&self) -> &'static str {
        "Coordinate system"
    }

    fn show(&mut self, ctx: &Context, s: &mut State) -> bool {
        let model = s.doc.model().clone();
        let now = s.doc.crs();
        if self.stated != model.settings().crs {
            // Changed elsewhere, for example by undo.
            self.stated.clone_from(&model.settings().crs);
            self.system = System::of(now.as_ref(), &model);
        }
        let mut result = None;
        let mut take = None;
        let label = match self.work {
            Work::State => "Apply",
            Work::Convert => "Convert",
            Work::Move => "Move",
        };
        // The preview costs a copy of the project, so it is made once per input.
        let key = (s.doc.revision(), format!("{:?} {:?} {:?} {:?}", self.work, self.system, self.target, self.shift));
        let id = egui::Id::unique("coordinates preview");
        let hash = egui::util::hash(&key);
        let cached: Option<(u64, Arc<Result<Model, Option<String>>>)> = ctx.data(|d| d.get_temp(id));
        let preview = match cached {
            Some((k, r)) if k == hash => r,
            _ => {
                let r = Arc::new(self.result(&model, now.as_ref()));
                ctx.data_mut(|d| d.insert_temp(id, (hash, r.clone())));
                r
            }
        };
        let dialog = Dialog::new(self.name(), Icon::COORDINATE, [520.0, 600.0]).accept(label, preview.is_ok());
        let action = dialog.show(ctx, |ui| {
            openbridge_egui::tabs(ui, &mut self.work, &[
                (Work::State, None, "System"),
                (Work::Convert, None, "Convert"),
                (Work::Move, None, "Move, scale, turn"),
            ]);
            ui.add_space(6.0);
            let bounds = memo(ui, "coordinate bounds", s.doc.revision(), || model.bounds());
            let after = preview.as_ref().as_ref().ok().and_then(Model::bounds);
            match self.work {
                Work::State => {
                    note(ui, "States what the numbers mean. No coordinate changes.");
                    let (text, crs) = memo(ui, "coordinate guess", s.doc.revision(), || suggestion(&model));
                    message(ui, Severity::Info, text);
                    if let Some(crs) = crs.filter(|c| self.system.crs().as_ref() != Some(c))
                        && ui.add(Button::new(format!("Use {}", crs.display_name()))).clicked()
                    {
                        take = Some(crs);
                    }
                    ui.add_space(4.0);
                    let sorts = [Sort::Unknown].into_iter().chain(Sort::PROJECTED).chain([Sort::Local]);
                    self.system.show(ui, &model, sorts);
                    match (self.system.crs(), bounds) {
                        (Some(crs), Some(b)) => place(ui, "Where the network is", Some(&crs), b),
                        (None, _) => _ = note(ui, "Without a system there is no street map, and lengths are measured in drawing units."),
                        _ => {}
                    }
                }
                Work::Convert => {
                    note(ui, "Calculates all coordinates anew in another system. The network stays where it is on the earth, and entered lengths stay as they are.");
                    fact(ui, "Present system", now.as_ref().map_or("not stated".into(), Crs::display_name), "");
                    self.target.show(ui, &model, Sort::PROJECTED);
                    if let Some(b) = bounds {
                        place(ui, "Now", now.as_ref(), b);
                    }
                    if let Some(b) = after {
                        place(ui, "Afterwards", self.target.crs().as_ref(), b);
                    }
                }
                Work::Move => {
                    note(ui, "Moves the whole network. It is scaled and turned about its centre.");
                    let unit = match &now {
                        Some(c) if c.is_geographic() => "°",
                        Some(Crs::Local { .. }) | None => "units",
                        Some(_) => "m",
                    };
                    let mut f = Form::default();
                    f.number(ui, "Move by, x", &mut self.shift.dx, unit, ANY);
                    f.number(ui, "Move by, y", &mut self.shift.dy, unit, ANY);
                    f.number(ui, "Scale by", &mut self.shift.factor, "", POSITIVE);
                    f.help("Counterclockwise.").number(ui, "Turn by", &mut self.shift.angle, "°", -360.0..=360.0);
                    if self.shift.angle != 0.0 && model.settings().backdrop.is_some() {
                        message(ui, Severity::Caution, "The picture below the network is moved and scaled, but it cannot be turned.");
                    }
                    f.help("Otherwise the entered lengths stay as they are.").switch(ui, "Set all lengths to the new map lengths", &mut self.lengths);
                    if let Some(b) = bounds {
                        place(ui, "Now", now.as_ref(), b);
                    }
                    if let Some(b) = after {
                        place(ui, "Afterwards", now.as_ref(), b);
                    }
                }
            }
            if let Err(Some(why)) = preview.as_ref()
                && self.work != Work::State
            {
                ui.add_space(4.0);
                message(ui, Severity::Caution, why.as_str());
            }
        });
        if let Some(crs) = take {
            self.system = System::of(Some(&crs), &model);
        }
        if action == DialogAction::Accept
            && let Ok(new) = preview.as_ref()
        {
            result = Some(new.clone());
        }
        ctx.data_mut(|d| if action != DialogAction::None { d.remove::<(u64, Arc<Result<Model, Option<String>>>)>(id) });
        if let Some(new) = result {
            let label = match self.work {
                Work::State => "Coordinate system",
                Work::Convert => "Convert coordinates",
                Work::Move => "Move the network",
            };
            s.doc.replace_model(label, new);
            if self.work == Work::Move && self.lengths {
                let ids: Vec<String> = match s.doc.model() {
                    Model::Epanet(m) => m.pipes.iter().map(|p| p.id.clone()).collect(),
                    Model::Swmm(m) => m.conduits.iter().map(|c| c.id.clone()).collect(),
                };
                s.doc.continue_step("move network");
                edit::set_drawn_lengths(s, &ids, label, Some("move network"));
                s.doc.end_merge();
            }
            s.draft.clear();
            s.fit_requested = true;
        }
        action == DialogAction::None
    }
}

#[cfg(test)]
mod tests {
    use uyuflow_core::project::Backdrop;

    use super::*;
    use crate::document::Document;
    use crate::properties::tests::{EPANET, SWMM};

    fn every_point(model: &Model) -> Vec<Point2> {
        match model {
            Model::Epanet(m) => {
                let links = m.links().flat_map(|l| l.vertices.to_vec());
                m.nodes().map(|n| n.pos).chain(links).chain(m.labels.iter().map(|l| Point2::new(l.x, l.y))).collect()
            }
            Model::Swmm(m) => {
                let links = m.links().flat_map(|l| l.vertices.to_vec());
                let areas = m.subcatchments.iter().flat_map(|a| a.polygon.clone());
                m.nodes().map(|n| n.pos).chain(links).chain(areas).chain(m.rain_gages.iter().filter_map(|g| g.position)).collect()
            }
        }
    }

    #[test]
    fn converting_there_and_back_keeps_every_point() {
        let ankara = GeoCoord::new(39.92, 32.85);
        for text in [EPANET, SWMM] {
            let mut model = Document::from_bytes(text.as_bytes()).unwrap().model().clone();
            let start = every_point(&model);
            let extent = model.bounds().unwrap();
            settings_mut(&mut model).backdrop = Some(Backdrop { file: "plan.png".into(), extent, opacity: 1.0, visible: true });
            let local = local_anchor(model.bounds().unwrap(), ankara, true);
            for to in [Crs::Utm { zone: 36, north: true }, Crs::Wgs84, Crs::turef(33), Crs::WebMercator] {
                let from = model.settings().crs.clone().unwrap_or(local.clone());
                let before = model.bounds().map(|b| from.to_geo(b.center())).unwrap();
                convert(&mut model, &from, &to);
                assert_eq!(model.settings().crs.as_ref(), Some(&to));
                let after = to.to_geo(model.bounds().unwrap().center());
                assert!(before.haversine_m(after) < 1.0, "{to:?} {before:?} {after:?}");
                let picture = to.to_geo(model.settings().backdrop.as_ref().unwrap().extent.center());
                assert!(picture.haversine_m(after) < 1.0, "the picture stays below the network");
            }
            convert(&mut model, &Crs::WebMercator, &local);
            for (a, b) in start.iter().zip(every_point(&model)) {
                assert!(a.distance(b) < 0.005, "{a:?} {b:?}");
            }
        }
    }

    #[test]
    fn shifting_scaling_and_turning() {
        let s = Shift { dx: 5.0, dy: 0.0, factor: 2.0, angle: 90.0 };
        let p = s.apply(Point2::new(10.0, 10.0), Point2::new(11.0, 10.0));
        assert!((p.x - 15.0).abs() < 1e-9 && (p.y - 12.0).abs() < 1e-9, "{p:?}");
    }

    #[test]
    fn impossible_and_doubtful_places_are_named() {
        let b = BBox::new(480_000.0, 4_410_000.0, 482_000.0, 4_412_000.0);
        let (centre, size, doubt) = landing(&Crs::Utm { zone: 36, north: true }, b).unwrap();
        assert!(centre.starts_with("39.8") && centre.ends_with("° E"), "{centre}");
        assert_eq!((size.as_str(), doubt), ("2.0 km × 2.0 km", None));
        assert!(landing(&Crs::Wgs84, b).is_err());
        let drawing = BBox::new(0.0, 0.0, 100.0, 100.0);
        assert!(landing(&Crs::Utm { zone: 36, north: true }, drawing).unwrap().2.is_some(), "far beside the zone");
    }

    #[test]
    fn suggestions_give_their_reason() {
        let mut model = Document::from_bytes(EPANET.as_bytes()).unwrap().model().clone();
        assert!(suggestion(&model).0.contains("drawing without a position"));
        transform(&mut model, 4, |p| Point2::new(p.x + 480_000.0, p.y + 4_410_000.0));
        assert!(matches!(suggestion(&model), (text, None) if text.contains("do not tell the zone")));
        convert(&mut model, &Crs::Utm { zone: 36, north: true }, &Crs::Wgs84);
        assert_eq!(suggestion(&model).1, Some(Crs::Wgs84));
    }

    #[test]
    fn every_system_is_shown_as_it_is() {
        let model = Document::from_bytes(EPANET.as_bytes()).unwrap().model().clone();
        let grid = Crs::TransverseMercator { name: "Site".into(), central_meridian: 31.5, scale: 0.9999, false_easting: 0.0, false_northing: 10.0 };
        let local = local_anchor(model.bounds().unwrap(), GeoCoord::new(39.9, 32.8), false);
        for crs in [Crs::Wgs84, Crs::WebMercator, Crs::Utm { zone: 33, north: false }, Crs::turef(36), grid, local] {
            assert_eq!(System::of(Some(&crs), &model).crs(), Some(crs));
        }
    }
}
