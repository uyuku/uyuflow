//! Roads and buildings from OpenStreetMap: area, Overpass query, download and parsing.

use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::time::Duration;

use serde::Deserialize;

use super::crs::{Crs, GeoCoord};
use super::http::{Http, HttpError, Reject};
use super::map_settings::{MapSettings, OVERPASS_RETRY, OverpassMode};
use crate::cancel::Job;
use crate::geometry::Point2;
use crate::string_enum;
use crate::util::{fmt_trim, parse_num};

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum OsmError {
    #[error("Cancelled.")]
    Cancelled,
    #[error("{0}")]
    Area(String),
    #[error("Choose at least one road class.")]
    NoClasses,
    #[error("The map server answered with an error: {0}")]
    Server(String),
    #[error("The map server stopped before the answer was complete ({0}). Choose a smaller area or try again later.")]
    Incomplete(String),
    #[error("{0}")]
    Download(String),
}

/// Area to import, WGS 84.
#[derive(Debug, Clone, PartialEq)]
pub enum MapArea {
    Bbox {
        south: f64,
        west: f64,
        north: f64,
        east: f64,
    },
    /// Without repeating the first corner.
    Polygon(Vec<GeoCoord>),
}

impl MapArea {
    /// Circle as a polygon with 48 corners.
    pub fn circle(center: GeoCoord, radius_m: f64) -> Self {
        let crs = Crs::utm_for(center);
        let c = crs.from_geo(center);
        let corner = |i: u32| {
            let a = f64::from(i) / 48.0 * std::f64::consts::TAU;
            crs.to_geo(Point2::new(c.x + radius_m * a.cos(), c.y + radius_m * a.sin()))
        };
        Self::Polygon((0..48).map(corner).collect())
    }

    /// Corners in order.
    pub fn outline(&self) -> Vec<GeoCoord> {
        match self {
            Self::Bbox { south, west, north, east } => {
                [(*south, *west), (*south, *east), (*north, *east), (*north, *west)]
                    .map(|(a, o)| GeoCoord::new(a, o))
                    .into()
            }
            Self::Polygon(p) => p.clone(),
        }
    }

    fn center(&self) -> GeoCoord {
        let o = self.outline();
        let n = o.len().max(1) as f64;
        GeoCoord::new(o.iter().map(|p| p.lat).sum::<f64>() / n, o.iter().map(|p| p.lon).sum::<f64>() / n)
    }

    /// UTM zone of the area, for new projects.
    pub fn suggested_crs(&self) -> Crs {
        Crs::utm_for(self.center())
    }

    pub fn area_km2(&self) -> f64 {
        let crs = self.suggested_crs();
        crate::geometry::polygon_area(&self.outline().into_iter().map(|p| crs.from_geo(p)).collect::<Vec<_>>()) / 1e6
    }

    pub fn validate(&self, max_km2: f64) -> Result<(), OsmError> {
        let bad = |t: &str| Err(OsmError::Area(t.to_owned()));
        let o = self.outline();
        if o.len() < 3 {
            return bad("Draw an area with at least three corners.");
        }
        if !o.iter().all(|p| p.is_valid()) {
            return bad("The area contains invalid coordinates.");
        }
        if let Self::Bbox { south, west, north, east } = self
            && (south >= north || west >= east)
        {
            return bad("The area is empty. South must be below north and west left of east.");
        }
        let lon = |f: fn(f64, f64) -> f64, s| o.iter().map(|p| p.lon).fold(s, f);
        if lon(f64::max, f64::MIN) - lon(f64::min, f64::MAX) > 180.0 {
            return bad("Areas across the 180° meridian are not supported. Import both sides separately.");
        }
        let km2 = self.area_km2();
        if km2 > max_km2 {
            return Err(OsmError::Area(format!(
                "The area is {} km². Choose at most {} km², or raise the limit if you use your own map server.",
                fmt_trim(km2, 1),
                fmt_trim(max_km2, 1)
            )));
        }
        if km2 < 1e-4 { bad("The area is too small.") } else { Ok(()) }
    }

    fn filter(&self) -> String {
        match self {
            Self::Bbox { south, west, north, east } => format!("({south:.6},{west:.6},{north:.6},{east:.6})"),
            Self::Polygon(p) => {
                let corners: Vec<String> = p.iter().map(|c| format!("{:.6} {:.6}", c.lat, c.lon)).collect();
                format!("(poly:\"{}\")", corners.join(" "))
            }
        }
    }
}

string_enum! {
    /// Values of the OSM tag `highway` that can carry pipes.
    pub enum RoadClass {
        Motorway = "motorway",
        Trunk = "trunk",
        Primary = "primary",
        Secondary = "secondary",
        Tertiary = "tertiary",
        Unclassified = "unclassified",
        Residential = "residential",
        LivingStreet = "living_street",
        Pedestrian = "pedestrian",
        Road = "road",
        Service = "service",
        Track = "track",
    }
}

impl RoadClass {
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Motorway => "Motorway",
            Self::Trunk => "Trunk road",
            Self::Primary => "Primary road",
            Self::Secondary => "Secondary road",
            Self::Tertiary => "Tertiary road",
            Self::Unclassified => "Minor road",
            Self::Residential => "Residential street",
            Self::LivingStreet => "Living street",
            Self::Pedestrian => "Pedestrian street",
            Self::Road => "Road of unknown class",
            Self::Service => "Service road",
            Self::Track => "Track",
        }
    }

    const fn can_have_links(self) -> bool {
        matches!(self, Self::Motorway | Self::Trunk | Self::Primary | Self::Secondary | Self::Tertiary)
    }
}

string_enum! {
    /// Coarse use of a building, from its tags.
    pub enum BuildingUse {
        Residential = "residential",
        Commercial = "commercial",
        Industrial = "industrial",
        Public = "public",
        /// Garages, sheds, roofs, ruins: no people, no demand.
        Outbuilding = "outbuilding",
        /// The tags do not tell.
        Unknown = "unknown",
    }
}

impl BuildingUse {
    fn from_tags(tags: &HashMap<String, String>) -> Self {
        let tag = |k: &str| tags.get(k).map_or("", |v| v.trim());
        match tag("building") {
            "residential" | "apartments" | "house" | "detached" | "semidetached_house" | "terrace" | "dormitory"
            | "bungalow" | "farm" | "villa" | "cabin" | "houseboat" | "static_caravan" => Self::Residential,
            "commercial" | "retail" | "office" | "supermarket" | "kiosk" | "hotel" | "shop" => Self::Commercial,
            "industrial" | "warehouse" | "factory" | "manufacture" => Self::Industrial,
            "public" | "civic" | "school" | "kindergarten" | "university" | "college" | "hospital" | "clinic"
            | "government" | "mosque" | "church" | "cathedral" | "chapel" | "synagogue" | "temple" | "religious"
            | "train_station" | "transportation" | "fire_station" | "sports_hall" | "sports_centre" | "stadium"
            | "museum" => Self::Public,
            "garage" | "garages" | "carport" | "shed" | "hut" | "roof" | "greenhouse" | "barn" | "stable" | "sty"
            | "cowshed" | "farm_auxiliary" | "service" | "ruins" | "construction" | "parking" | "bunker"
            | "transformer_tower" | "water_tower" | "storage_tank" | "silo" => Self::Outbuilding,
            _ if !tag("healthcare").is_empty() => Self::Public,
            _ => match (tag("amenity"), tag("tourism")) {
                (
                    "school" | "kindergarten" | "university" | "college" | "hospital" | "clinic" | "doctors"
                    | "townhall" | "police" | "fire_station" | "courthouse" | "library" | "place_of_worship"
                    | "community_centre",
                    _,
                ) => Self::Public,
                ("bank" | "restaurant" | "cafe" | "fast_food" | "marketplace" | "fuel", _)
                | (_, "hotel" | "motel" | "hostel" | "guest_house" | "resort" | "apartment") => Self::Commercial,
                _ if !(tag("shop").is_empty() && tag("office").is_empty()) => Self::Commercial,
                _ => Self::Unknown,
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct OsmQuery {
    /// Default: every public street class except motorways and trunk roads.
    pub classes: Vec<RoadClass>,
    /// Slip roads of the chosen classes. Default: no.
    pub include_links: bool,
    /// Default: yes.
    pub buildings: bool,
    /// Time the server may work on the query, seconds. Default 60.
    pub timeout_s: u32,
    /// Default 25 km², a fair size for the public servers.
    pub max_area_km2: f64,
}

impl Default for OsmQuery {
    fn default() -> Self {
        use RoadClass::*;
        Self {
            classes: vec![Primary, Secondary, Tertiary, Unclassified, Residential, LivingStreet, Pedestrian, Road],
            include_links: false,
            buildings: true,
            timeout_s: 60,
            max_area_km2: 25.0,
        }
    }
}

/// The query in Overpass QL.
pub fn overpass_query(area: &MapArea, q: &OsmQuery) -> Result<String, OsmError> {
    area.validate(q.max_area_km2)?;
    if q.classes.is_empty() {
        return Err(OsmError::NoClasses);
    }
    let mut classes: Vec<String> = q.classes.iter().map(|c| c.as_str().to_owned()).collect();
    if q.include_links {
        classes.extend(q.classes.iter().filter(|c| c.can_have_links()).map(|c| format!("{c}_link")));
    }
    let filter = area.filter();
    let mut s = format!("[out:json][timeout:{}];\n(\n", q.timeout_s.clamp(5, 900));
    // Writing to a String cannot fail.
    let _ = writeln!(s, "  way[\"highway\"~\"^({})$\"][\"area\"!=\"yes\"]{filter};", classes.join("|"));
    if q.buildings {
        let _ =
            writeln!(s, "  way[\"building\"]{filter};\n  relation[\"type\"=\"multipolygon\"][\"building\"]{filter};");
    }
    s.push_str(");\nout body geom;\n");
    Ok(s)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Way {
    pub id: i64,
    pub class: RoadClass,
    pub link: bool,
    pub oneway: bool,
    /// Vertical order of bridges and tunnels, 0 = ground.
    pub layer: i32,
    pub name: String,
    /// Carriageway width in metres, if mapped.
    pub width_m: Option<f64>,
    /// OSM node and its position. Ways that share a node are connected there.
    pub points: Vec<(i64, GeoCoord)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Building {
    pub id: i64,
    pub usage: BuildingUse,
    /// Storeys above ground, if mapped.
    pub levels: Option<f64>,
    pub outline: Vec<GeoCoord>,
    pub courtyards: Vec<Vec<GeoCoord>>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct OsmData {
    pub ways: Vec<Way>,
    pub buildings: Vec<Building>,
    /// Date of the map data as stated by the server.
    pub timestamp: Option<String>,
    /// Host that answered.
    pub server: String,
    pub notes: Vec<String>,
}

#[derive(Deserialize)]
struct LatLon {
    lat: f64,
    lon: f64,
}

impl LatLon {
    fn geo(&self) -> Option<GeoCoord> {
        Some(GeoCoord::new(self.lat, self.lon)).filter(|g| g.is_valid())
    }
}

#[derive(Deserialize)]
struct Member {
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(rename = "ref", default)]
    id: i64,
    #[serde(default)]
    role: String,
    #[serde(default)]
    geometry: Vec<Option<LatLon>>,
}

#[derive(Deserialize)]
struct Element {
    #[serde(rename = "type")]
    kind: String,
    id: i64,
    #[serde(default)]
    tags: HashMap<String, String>,
    #[serde(default)]
    nodes: Vec<i64>,
    #[serde(default)]
    geometry: Vec<Option<LatLon>>,
    #[serde(default)]
    members: Vec<Member>,
}

#[derive(Deserialize, Default)]
struct Osm3s {
    timestamp_osm_base: Option<String>,
}

#[derive(Deserialize)]
struct Answer {
    #[serde(default)]
    osm3s: Osm3s,
    elements: Vec<Element>,
    remark: Option<String>,
}

/// Substitute for a missing node number: equal coordinates are the same point. Negative, so that
/// it never meets a real number.
fn position_id(p: GeoCoord) -> i64 {
    let (lat, lon) = (((p.lat + 90.0) * 1e7).round() as i64, ((p.lon + 180.0) * 1e7).round() as i64);
    -((lat << 32) | lon) - 1
}

/// First sentence of an HTML error page, without markup.
fn page_text(html: &str) -> String {
    let mut text = String::new();
    let mut inside = false;
    for c in html.chars() {
        match c {
            '<' => inside = true,
            '>' => {
                inside = false;
                text.push(' ');
            }
            c if !inside => text.push(c),
            _ => {}
        }
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    let text = words.join(" ");
    let start = text.find("Error").unwrap_or(0);
    text[start..].chars().take(160).collect()
}

/// Joins open pieces of a multipolygon end to end. Pieces that do not close are dropped.
fn rings(pieces: Vec<Vec<GeoCoord>>) -> Vec<Vec<GeoCoord>> {
    let mut open: Vec<Vec<GeoCoord>> = pieces.into_iter().filter(|p| p.len() >= 2).collect();
    let mut out = Vec::new();
    while let Some(mut ring) = open.pop() {
        while ring.first() != ring.last() {
            let end = ring.last().copied();
            let Some(i) = open.iter().position(|p| p.first().copied() == end || p.last().copied() == end) else {
                break;
            };
            let mut next = open.swap_remove(i);
            if next.first().copied() != end {
                next.reverse();
            }
            ring.extend(next.into_iter().skip(1));
        }
        if ring.first() == ring.last() && ring.len() >= 4 {
            ring.pop();
            out.push(ring);
        }
    }
    out
}

/// Reads an Overpass answer in JSON.
pub fn parse_overpass(text: &str) -> Result<OsmData, OsmError> {
    let trimmed = text.trim_start();
    if trimmed.starts_with('<') {
        return Err(OsmError::Server(page_text(trimmed)));
    }
    let answer: Answer = serde_json::from_str(trimmed).map_err(|e| {
        if e.is_eof() {
            OsmError::Incomplete("the download was cut off".into())
        } else {
            OsmError::Server(format!("unreadable answer, {e}"))
        }
    })?;
    // The server reports time and memory limits with status 200 and whatever it found so far.
    let mut notes = Vec::new();
    if let Some(r) = answer.remark {
        if r.to_lowercase().contains("error") {
            return Err(OsmError::Incomplete(
                r.trim().trim_start_matches("runtime error:").trim().trim_end_matches('.').to_owned(),
            ));
        }
        notes.push(format!("Remark of the map server: {r}"));
    }

    let mut data = OsmData { timestamp: answer.osm3s.timestamp_osm_base, ..OsmData::default() };
    let in_relation: HashSet<i64> = answer
        .elements
        .iter()
        .filter(|e| e.kind == "relation" && e.tags.contains_key("building"))
        .flat_map(|e| e.members.iter().filter(|m| m.kind == "way").map(|m| m.id))
        .collect();
    let mut seen = HashSet::new();
    let (mut gaps, mut open_buildings) = (0, 0);
    for e in answer.elements {
        if !seen.insert((e.kind.clone(), e.id)) {
            continue;
        }
        let tag = |k: &str| e.tags.get(k).map(|v| v.trim());
        if let Some(class) = tag("highway").filter(|_| e.kind == "way" && tag("area") != Some("yes")) {
            let link = class.strip_suffix("_link");
            let Some(class) = RoadClass::parse(link.unwrap_or(class)) else { continue };
            let have_ids = e.nodes.len() == e.geometry.len();
            let points: Vec<Option<(i64, GeoCoord)>> = e
                .geometry
                .iter()
                .enumerate()
                .map(|(i, p)| p.as_ref()?.geo().map(|g| (if have_ids { e.nodes[i] } else { position_id(g) }, g)))
                .collect();
            gaps += points.iter().filter(|p| p.is_none()).count();
            // A missing point splits the way: its neighbours are not connected by a straight road.
            for run in points.split(Option::is_none).filter(|r| r.len() >= 2) {
                data.ways.push(Way {
                    id: e.id,
                    class,
                    link: link.is_some(),
                    oneway: matches!(tag("oneway"), Some("yes" | "true" | "1" | "-1"))
                        || tag("junction") == Some("roundabout"),
                    layer: tag("layer").and_then(|l| l.parse().ok()).unwrap_or(0),
                    name: tag("name").unwrap_or_default().to_owned(),
                    width_m: tag("width")
                        .and_then(|w| parse_num(w.trim_end_matches('m').trim()))
                        .filter(|w| (1.0..100.0).contains(w)),
                    points: run.iter().flatten().copied().collect(),
                });
            }
        } else if tag("building").is_some_and(|b| b != "no") {
            let usage = BuildingUse::from_tags(&e.tags);
            let levels = tag("building:levels").and_then(parse_num).filter(|l| (0.5..200.0).contains(l));
            let line =
                |g: &[Option<LatLon>]| g.iter().map(|p| p.as_ref().and_then(LatLon::geo)).collect::<Option<Vec<_>>>();
            if e.kind == "way" {
                if in_relation.contains(&e.id) {
                    continue;
                }
                match line(&e.geometry).map(|p| rings(vec![p])).and_then(|mut r| r.pop()) {
                    Some(outline) => {
                        data.buildings.push(Building { id: e.id, usage, levels, outline, courtyards: Vec::new() })
                    }
                    None => open_buildings += 1,
                }
            } else if e.kind == "relation" {
                let part = |inner: bool| {
                    let ways = e.members.iter().filter(|m| m.kind == "way" && (m.role == "inner") == inner);
                    rings(ways.filter_map(|m| line(&m.geometry)).collect())
                };
                let (outer, inner) = (part(false), part(true));
                open_buildings += usize::from(outer.is_empty());
                let flat = |r: &[GeoCoord]| r.iter().map(|g| Point2::new(g.lon, g.lat)).collect::<Vec<_>>();
                for outline in outer {
                    let poly = flat(&outline);
                    let inside = |r: &&Vec<GeoCoord>| {
                        r.first().is_some_and(|g| crate::geometry::point_in_polygon(Point2::new(g.lon, g.lat), &poly))
                    };
                    let courtyards = inner.iter().filter(inside).cloned().collect();
                    data.buildings.push(Building { id: e.id, usage, levels, outline, courtyards });
                }
            }
        }
    }
    if gaps > 0 {
        notes.push(format!("{gaps} road points came without coordinates; the roads are interrupted there."));
    }
    if open_buildings > 0 {
        notes.push(format!("{open_buildings} buildings have an incomplete outline and are not used."));
    }
    data.notes = notes;
    Ok(data)
}

/// Downloads roads and buildings. The public servers are tried one after the other; a custom
/// server is never replaced by a public one.
pub fn fetch_osm(http: &Http, s: &MapSettings, area: &MapArea, q: &OsmQuery, job: &Job) -> Result<OsmData, OsmError> {
    let query = overpass_query(area, q)?;
    let mut problems: Vec<String> = Vec::new();
    // The server may queue the query before its own time limit starts.
    for r in s.overpass_requests(&query, Duration::from_secs(u64::from(q.timeout_s.clamp(5, 900)) + 30)) {
        match http.call(&r, OVERPASS_RETRY, job, |body| parse_overpass(body).map_err(|e| Reject::Fatal(e.to_string())))
        {
            Ok(mut data) => {
                data.server = r.host().to_owned();
                if data.ways.is_empty() {
                    data.notes.push("The area contains no road of the chosen classes.".into());
                }
                if let Some(p) = problems.first() {
                    data.notes.push(format!("Another server was used because the first one failed: {p}"));
                }
                return Ok(data);
            }
            Err(HttpError::Cancelled) => return Err(OsmError::Cancelled),
            Err(e) => problems.push(e.to_string()),
        }
    }
    let intro = if s.overpass_mode == OverpassMode::Public { "No public map server could answer. " } else { "" };
    problems.dedup();
    Err(OsmError::Download(format!("{intro}{}", problems.join(" "))))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::super::http::tests::ok;
    use super::*;
    use serde_json::{Value, json};
    use std::sync::{Arc, Mutex};

    pub(crate) const ORIGIN: GeoCoord = GeoCoord::new(39.9, 32.8);

    /// Position in metres east and north of [`ORIGIN`].
    pub(crate) fn at(x: f64, y: f64) -> GeoCoord {
        let crs = Crs::utm_for(ORIGIN);
        let o = crs.from_geo(ORIGIN);
        crs.to_geo(Point2::new(o.x + x, o.y + y))
    }

    fn geometry(points: &[(f64, f64)]) -> Value {
        points.iter().map(|(x, y)| at(*x, *y)).map(|g| json!({"lat": g.lat, "lon": g.lon})).collect()
    }

    /// `nodes` are OSM numbers with positions in metres.
    pub(crate) fn way(id: i64, tags: Value, nodes: &[(i64, f64, f64)]) -> Value {
        let points: Vec<(f64, f64)> = nodes.iter().map(|n| (n.1, n.2)).collect();
        json!({"type": "way", "id": id, "tags": tags, "nodes": nodes.iter().map(|n| n.0).collect::<Vec<_>>(), "geometry": geometry(&points)})
    }

    pub(crate) fn answer(elements: Vec<Value>) -> String {
        json!({"version": 0.6, "osm3s": {"timestamp_osm_base": "2026-01-02T03:04:05Z"}, "elements": elements})
            .to_string()
    }

    fn bbox() -> MapArea {
        let (a, b) = (at(-1000.0, -1000.0), at(1000.0, 1000.0));
        MapArea::Bbox { south: a.lat, west: a.lon, north: b.lat, east: b.lon }
    }

    #[test]
    fn query_text() {
        let area = MapArea::Bbox { south: 39.9, west: 32.8, north: 39.91, east: 32.815 };
        let q = OsmQuery {
            classes: vec![RoadClass::Primary, RoadClass::Residential],
            include_links: true,
            ..OsmQuery::default()
        };
        let text = overpass_query(&area, &q).unwrap();
        assert!(text.starts_with("[out:json][timeout:60];"));
        assert!(text.contains(r#"way["highway"~"^(primary|residential|primary_link)$"]["area"!="yes"](39.900000,32.800000,39.910000,32.815000);"#));
        assert!(text.contains(r#"relation["type"="multipolygon"]["building"]"#) && text.contains("out body geom;"));
        let poly =
            MapArea::Polygon(vec![GeoCoord::new(39.9, 32.8), GeoCoord::new(39.9, 32.81), GeoCoord::new(39.91, 32.8)]);
        let text = overpass_query(&poly, &OsmQuery { buildings: false, ..q }).unwrap();
        assert!(
            text.contains(r#"(poly:"39.900000 32.800000 39.900000 32.810000 39.910000 32.800000")"#)
                && !text.contains("building")
        );
    }

    #[test]
    fn areas_are_checked() {
        let q = OsmQuery::default();
        assert!((bbox().area_km2() - 4.0).abs() < 0.01);
        assert!((MapArea::circle(ORIGIN, 1000.0).area_km2() - 3.1326).abs() < 0.001, "48 corners: 24·sin(7.5°)");
        let e = MapArea::circle(ORIGIN, 5000.0).validate(q.max_area_km2).unwrap_err().to_string();
        assert!(e.starts_with("The area is 78.3 km². Choose at most 25 km²"), "{e}");
        let flipped = MapArea::Bbox { south: 40.0, west: 32.0, north: 39.0, east: 33.0 };
        let bad = [
            flipped,
            MapArea::Polygon(vec![ORIGIN; 2]),
            MapArea::Polygon(vec![ORIGIN; 5]),
            MapArea::Polygon(vec![GeoCoord::new(f64::NAN, 1.0); 3]),
        ];
        for a in bad {
            assert!(overpass_query(&a, &q).is_err(), "{a:?}");
        }
        assert_eq!(overpass_query(&bbox(), &OsmQuery { classes: vec![], ..q }), Err(OsmError::NoClasses));
        assert_eq!(bbox().suggested_crs(), Crs::Utm { zone: 36, north: true });
    }

    #[test]
    fn roads_and_buildings_are_read() {
        let mut gap = way(
            3,
            json!({"highway": "secondary_link"}),
            &[(1, 0.0, 0.0), (2, 10.0, 0.0), (3, 20.0, 0.0), (4, 30.0, 0.0), (5, 40.0, 0.0)],
        );
        gap["geometry"][2] = Value::Null;
        let mut numberless = way(4, json!({"highway": "road"}), &[(0, 0.0, 0.0), (0, 0.0, 9.0)]);
        numberless.as_object_mut().unwrap().remove("nodes");
        let square = |x: f64, s: f64| [(1, x, 0.0), (2, x + s, 0.0), (3, x + s, s), (4, x, s), (1, x, 0.0)];
        let outer = geometry(&[(0.0, 0.0), (50.0, 0.0), (50.0, 50.0)]);
        let rest = geometry(&[(0.0, 0.0), (0.0, 50.0), (50.0, 50.0)]);
        let hole = geometry(&[(10.0, 10.0), (20.0, 10.0), (20.0, 20.0), (10.0, 10.0)]);
        let d = parse_overpass(&answer(vec![
            way(1, json!({"highway": "residential", "name": "Şehit Çağrı Sokağı", "oneway": "yes", "layer": "-1", "width": "7 m"}), &[(1, 0.0, 0.0), (2, 9.0, 0.0)]),
            way(2, json!({"highway": "footway"}), &[(1, 0.0, 0.0), (2, 9.0, 0.0)]),
            way(9, json!({"highway": "pedestrian", "area": "yes"}), &square(0.0, 30.0)),
            gap,
            numberless,
            way(5, json!({"building": "apartments", "building:levels": "8"}), &square(100.0, 10.0)),
            way(6, json!({"building": "yes", "name": "Kilise", "building:levels": "3;4"}), &square(200.0, 10.0)),
            way(10, json!({"building": "yes", "amenity": "place_of_worship", "name": "Merkez Camii"}), &square(400.0, 10.0)),
            way(7, json!({"building": "yes"}), &[(1, 0.0, 0.0), (2, 9.0, 0.0), (3, 9.0, 9.0)]),
            way(8, json!({"building": "yes"}), &square(300.0, 10.0)),
            json!({"type": "relation", "id": 1, "tags": {"building": "school", "type": "multipolygon"}, "members": [
                {"type": "way", "ref": 8, "role": "outer", "geometry": outer}, {"type": "way", "ref": 81, "role": "outer", "geometry": rest},
                {"type": "way", "ref": 82, "role": "inner", "geometry": hole}]}),
        ]))
        .unwrap();
        let ids: Vec<(i64, usize)> = d.ways.iter().map(|w| (w.id, w.points.len())).collect();
        assert_eq!(ids, [(1, 2), (3, 2), (3, 2), (4, 2)]);
        let w = &d.ways[0];
        assert_eq!(
            (w.name.as_str(), w.oneway, w.layer, w.width_m, w.points[1].0),
            ("Şehit Çağrı Sokağı", true, -1, Some(7.0), 2)
        );
        assert!(d.ways[1].link && d.ways[1].class == RoadClass::Secondary);
        assert!(d.ways[3].points.iter().all(|p| p.0 < 0) && d.ways[3].points[0].0 != d.ways[3].points[1].0);
        let b: Vec<_> =
            d.buildings.iter().map(|b| (b.id, b.usage, b.levels, b.outline.len(), b.courtyards.len())).collect();
        assert_eq!(
            b,
            [
                (5, BuildingUse::Residential, Some(8.0), 4, 0),
                (6, BuildingUse::Unknown, None, 4, 0),
                (10, BuildingUse::Public, None, 4, 0),
                (1, BuildingUse::Public, None, 4, 1)
            ]
        );
        assert_eq!((d.notes.len(), d.timestamp.as_deref()), (2, Some("2026-01-02T03:04:05Z")), "{:?}", d.notes);
    }

    #[test]
    fn partial_and_broken_answers_are_errors() {
        let full = answer(vec![way(1, json!({"highway": "residential"}), &[(1, 0.0, 0.0), (2, 9.0, 0.0)])]);
        let timed_out = full.replace(
            "\"elements\"",
            "\"remark\":\"runtime error: Query timed out in \\\"query\\\" at line 3 after 61 seconds.\",\"elements\"",
        );
        let e = parse_overpass(&timed_out).unwrap_err();
        assert!(matches!(&e, OsmError::Incomplete(t) if t.starts_with("Query timed out")), "{e}");
        assert!(matches!(parse_overpass(&full[..full.len() - 20]), Err(OsmError::Incomplete(_))));
        let html = "<html><body><p><strong>Error</strong>: open64: 0 Success. The server is probably too busy.</p></body></html>";
        assert!(parse_overpass(html).unwrap_err().to_string().contains("too busy"));
        for t in ["", "{}", "[]", "null", "{\"elements\":7}"] {
            assert!(parse_overpass(t).is_err(), "{t}");
        }
        assert!(parse_overpass("{\"elements\":[]}").unwrap().ways.is_empty());
    }

    #[test]
    fn the_second_server_takes_over() {
        let body = answer(vec![way(1, json!({"highway": "residential"}), &[(1, 0.0, 0.0), (2, 9.0, 0.0)])]);
        let hosts = Arc::new(Mutex::new(Vec::new()));
        let log = hosts.clone();
        let http = Http::with_transport(move |r| {
            log.lock().unwrap().push(r.host().to_owned());
            assert!(r.form.as_ref().unwrap()[0].1.contains("highway"));
            if r.host() == "overpass-api.de" {
                ok(r#"{"elements":[],"remark":"runtime error: out of memory"}"#)
            } else {
                ok(body.clone())
            }
        });
        let d = fetch_osm(&http, &MapSettings::default(), &bbox(), &OsmQuery::default(), &Job::default()).unwrap();
        assert_eq!(*hosts.lock().unwrap(), ["overpass-api.de", "overpass.private.coffee"]);
        assert_eq!((d.ways.len(), d.server.as_str(), d.notes.len()), (1, "overpass.private.coffee", 1));
    }

    #[test]
    fn a_custom_server_is_used_alone() {
        let http = Http::with_transport(|r| {
            assert_eq!(r.host(), "harita.example");
            Err(HttpError::Offline { host: r.host().into() })
        });
        let s = MapSettings {
            overpass_mode: OverpassMode::Custom,
            overpass_url: "https://harita.example/{key}/api".into(),
            overpass_key: "gizli".into(),
            ..MapSettings::default()
        };
        let e = fetch_osm(&http, &s, &bbox(), &OsmQuery::default(), &Job::default()).unwrap_err().to_string();
        assert!(e.contains("harita.example") && !e.contains("gizli"), "{e}");
        let job = Job::default();
        job.cancel();
        assert_eq!(fetch_osm(&http, &s, &bbox(), &OsmQuery::default(), &job), Err(OsmError::Cancelled));
    }
}
