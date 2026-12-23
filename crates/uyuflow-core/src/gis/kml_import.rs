//! KML and KMZ import: placemarks, folders, points, lines, polygons, multi-geometries and
//! `ExtendedData`.

use std::collections::BTreeSet;
use std::io::{Cursor, Read};
use std::path::Path;

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

use super::build::{role_for, target_crs, to_epanet, to_swmm};
use super::fields::{Attrs, Field, Role, Shape, Units, Value, fold};
use super::topology::{RawArea, RawLink, RawNetwork, RawNode, Vertex};
use super::{BuildOptions, GisError, ImportReport, Imported, Placement, Result};
use crate::cancel::Job;
use crate::epanet::model::{EpanetModel, HeadlossFormula};
use crate::geo::crs::{Crs, GeoCoord};
use crate::geometry::{BBox, Point2};
use crate::swmm::model::SwmmModel;
use crate::units::{FlowUnit, PressureUnit};
use crate::util::{decode_text, parse_num};

/// Unpacked size above which a file is refused; a zip of a few kilobytes can expand to gigabytes.
const MAX_BYTES: u64 = 512 << 20;
/// Elements nested deeper than this do not occur in real files.
const MAX_DEPTH: usize = 200;

/// A folder of the file. Change `role` or `include` before importing.
#[derive(Debug, Clone, PartialEq)]
pub struct KmlFolder {
    /// Names from the outermost folder, joined with " / ".
    pub path: String,
    pub points: usize,
    pub lines: usize,
    pub areas: usize,
    /// Element kind for the matching shapes in the folder; `None` = decided per placemark.
    pub role: Option<Role>,
    pub include: bool,
}

/// A parsed file, ready for the import dialog and for import.
#[derive(Debug, Clone)]
pub struct KmlDocument {
    pub name: String,
    pub folders: Vec<KmlFolder>,
    /// Longitude (x) and latitude (y) range.
    pub bounds: BBox,
    /// UTM zone of the centre, as a proposal for projects without a coordinate system.
    pub suggested_crs: Crs,
    /// Attribute units, if the file states them; set it to override.
    pub units: Option<Units>,
    pub warnings: Vec<String>,
    placemarks: Vec<Placemark>,
    skipped: ImportReport,
    source: String,
}

#[derive(Debug, Clone, Default)]
struct Placemark {
    folder: usize,
    name: String,
    description: String,
    data: Vec<(String, String)>,
    parts: Vec<Geometry>,
}

#[derive(Debug, Clone, Default)]
struct Geometry {
    shape: Option<Shape>,
    /// Longitude, latitude; height in metres above sea level where the file means one.
    path: Vec<Vertex>,
    altitude_mode: String,
    holes: usize,
}

impl KmlDocument {
    pub fn points(&self) -> usize {
        self.folders.iter().map(|f| f.points).sum()
    }

    pub fn lines(&self) -> usize {
        self.folders.iter().map(|f| f.lines).sum()
    }

    pub fn areas(&self) -> usize {
        self.folders.iter().map(|f| f.areas).sum()
    }
}

fn too_large() -> GisError {
    GisError::Unsupported(format!(
        "The file is larger than {} MB when unpacked. Split it into smaller parts.",
        MAX_BYTES >> 20
    ))
}

fn damaged(e: impl std::fmt::Display) -> GisError {
    GisError::Invalid(format!("The KML file is damaged: {e}"))
}

pub fn read(path: &Path) -> Result<KmlDocument> {
    if std::fs::metadata(path)?.len() > MAX_BYTES {
        return Err(too_large());
    }
    let mut doc = parse(&std::fs::read(path)?)?;
    doc.source = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    Ok(doc)
}

/// Reads KML text or a KMZ archive, whichever the bytes are.
pub fn parse(bytes: &[u8]) -> Result<KmlDocument> {
    if bytes.starts_with(b"PK") {
        return parse_text(&decode_text(&unzip(bytes)?));
    }
    if bytes.iter().all(u8::is_ascii_whitespace) {
        return Err(GisError::Empty("The file is empty.".into()));
    }
    parse_text(&decode_text(bytes))
}

/// The main document of a KMZ: the first `.kml` in the archive.
fn unzip(bytes: &[u8]) -> Result<Vec<u8>> {
    let bad = |e: zip::result::ZipError| GisError::Invalid(format!("The KMZ archive is damaged: {e}"));
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).map_err(bad)?;
    for i in 0..z.len() {
        let f = z.by_index(i).map_err(bad)?;
        let is_kml = f.is_file() && f.name().is_ok_and(|n| n.to_lowercase().ends_with(".kml"));
        if !is_kml {
            continue;
        }
        let mut out = Vec::new();
        f.take(MAX_BYTES + 1)
            .read_to_end(&mut out)
            .map_err(|e| GisError::Invalid(format!("The KMZ archive is damaged: {e}")))?;
        return if out.len() as u64 > MAX_BYTES { Err(too_large()) } else { Ok(out) };
    }
    Err(GisError::Invalid("The KMZ archive contains no .kml document.".into()))
}

/// `lon,lat[,alt]` tuples separated by white space, also with blanks after the commas.
fn coordinates(text: &str) -> (Vec<Vertex>, usize) {
    let mut tuples: Vec<String> = Vec::new();
    let mut open = false;
    for token in text.split_whitespace() {
        match tuples.last_mut() {
            Some(last) if open || token.starts_with(',') => last.push_str(token),
            _ => tuples.push(token.to_owned()),
        }
        open = token.ends_with(',');
    }
    let total = tuples.len();
    let good: Vec<Vertex> = tuples
        .iter()
        .filter_map(|t| {
            let mut c = t.split(',');
            let (lon, lat) = (parse_num(c.next()?)?, parse_num(c.next()?)?);
            let z = c.next().and_then(parse_num).filter(|z| z.abs() < 20_000.0);
            GeoCoord::new(lat, lon).is_valid().then_some(Vertex { p: Point2::new(lon, lat), z })
        })
        .collect();
    let bad = total - good.len();
    (good, bad)
}

struct Parser {
    /// Local names of the open elements.
    stack: Vec<String>,
    /// Depth of the element and the index into `folders`.
    open_folders: Vec<(usize, usize)>,
    folders: Vec<KmlFolder>,
    placemark: Option<Placemark>,
    geometry: Option<Geometry>,
    placemarks: Vec<Placemark>,
    name: String,
    text: String,
    data_name: String,
    settings: Vec<(String, String)>,
    skipped: ImportReport,
}

fn attribute(e: &BytesStart, wanted: &str) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| a.key.local_name().as_ref() == wanted)
        .and_then(|a| a.normalized_value(quick_xml::XmlVersion::Implicit1_0).ok().map(|v| v.into_owned()))
}

impl Parser {
    fn parent(&self) -> &str {
        self.stack.iter().rev().nth(1).map_or("", String::as_str)
    }

    fn start(&mut self, e: &BytesStart) -> Result<()> {
        let tag = e.local_name().as_ref().to_owned();
        self.text.clear();
        let in_polygon = self.stack.iter().any(|s| s == "Polygon");
        match tag.as_str() {
            "Document" | "Folder" => {
                self.folders.push(KmlFolder {
                    path: String::new(),
                    points: 0,
                    lines: 0,
                    areas: 0,
                    role: None,
                    include: true,
                });
                self.open_folders.push((self.stack.len(), self.folders.len() - 1));
            }
            "Placemark" => {
                if self.folders.is_empty() {
                    self.folders.push(KmlFolder {
                        path: String::new(),
                        points: 0,
                        lines: 0,
                        areas: 0,
                        role: None,
                        include: true,
                    });
                }
                self.placemark =
                    Some(Placemark { folder: self.open_folders.last().map_or(0, |f| f.1), ..Placemark::default() });
            }
            "Point" => self.geometry = Some(Geometry { shape: Some(Shape::Point), ..Geometry::default() }),
            "LineString" => self.geometry = Some(Geometry { shape: Some(Shape::Line), ..Geometry::default() }),
            "LinearRing" if !in_polygon => {
                self.geometry = Some(Geometry { shape: Some(Shape::Line), ..Geometry::default() })
            }
            "Polygon" => self.geometry = Some(Geometry { shape: Some(Shape::Area), ..Geometry::default() }),
            "Data" | "SimpleData" => self.data_name = attribute(e, "name").unwrap_or_default(),
            "Model" | "Track" | "MultiTrack" if self.placemark.is_some() => {
                self.skipped.skip("3D models and tracks", 1)
            }
            "NetworkLink" => self.skipped.skip("links to other files (save them as KML and import those)", 1),
            "GroundOverlay" | "ScreenOverlay" | "PhotoOverlay" => self.skipped.skip("image overlays", 1),
            _ => {}
        }
        self.stack.push(tag);
        if self.stack.len() > MAX_DEPTH { Err(damaged("elements are nested too deeply")) } else { Ok(()) }
    }

    fn end(&mut self) {
        let tag = self.stack.last().cloned().unwrap_or_default();
        let parent = self.parent().to_owned();
        let text = std::mem::take(&mut self.text);
        match (tag.as_str(), parent.as_str()) {
            ("name", "Placemark") => {
                if let Some(p) = &mut self.placemark {
                    p.name = text.trim().to_owned();
                }
            }
            ("name", "Document" | "Folder") => {
                if self.name.is_empty() && parent == "Document" {
                    self.name = text.trim().to_owned();
                }
                // The document's own name is a title, not a layer.
                if parent == "Folder"
                    && let Some(&(_, i)) = self.open_folders.last()
                {
                    let above =
                        self.open_folders.iter().rev().nth(1).map_or("", |&(_, j)| self.folders[j].path.as_str());
                    self.folders[i].path =
                        if above.is_empty() { text.trim().to_owned() } else { format!("{above} / {}", text.trim()) };
                }
            }
            ("description", "Placemark") => {
                // Balloon HTML is presentation, not a remark.
                if let Some(p) = &mut self.placemark
                    && !text.contains('<')
                {
                    p.description = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect();
                }
            }
            ("value", "Data") | ("SimpleData", _) => {
                let entry = (std::mem::take(&mut self.data_name), text.trim().to_owned());
                match &mut self.placemark {
                    Some(p) => p.data.push(entry),
                    None => self.settings.push(entry),
                }
            }
            ("altitudeMode", _) => {
                if let Some(g) = &mut self.geometry {
                    g.altitude_mode = text.trim().to_owned();
                }
            }
            ("coordinates", _) => {
                let hole = self.stack.iter().any(|s| s == "innerBoundaryIs");
                if let Some(g) = &mut self.geometry {
                    if hole {
                        g.holes += 1;
                    } else {
                        let (path, bad) = coordinates(&text);
                        self.skipped.skip("coordinates that are not a longitude and latitude", bad);
                        g.path = path;
                    }
                }
            }
            ("Point" | "LineString" | "Polygon", _) => self.close_geometry(),
            ("LinearRing", _) if !self.stack.iter().any(|s| s == "Polygon") => self.close_geometry(),
            ("Placemark", _) => {
                if let Some(p) = self.placemark.take() {
                    if p.parts.is_empty() {
                        self.skipped.skip("placemarks without usable geometry", 1);
                    } else {
                        self.placemarks.push(p);
                    }
                }
            }
            ("Document" | "Folder", _) => {
                self.open_folders.pop();
            }
            _ => {}
        }
        self.stack.pop();
    }

    fn close_geometry(&mut self) {
        let (Some(g), Some(p)) = (self.geometry.take(), &mut self.placemark) else { return };
        let f = &mut self.folders[p.folder];
        match g.shape {
            Some(Shape::Point) if !g.path.is_empty() => f.points += 1,
            Some(Shape::Line) if g.path.len() >= 2 => f.lines += 1,
            Some(Shape::Area) if g.path.len() >= 3 => f.areas += 1,
            _ => return self.skipped.skip("shapes with too few points", 1),
        }
        p.parts.push(g);
    }
}

fn parse_text(text: &str) -> Result<KmlDocument> {
    let mut reader = Reader::from_str(text);
    reader.config_mut().expand_empty_elements = true;
    let mut p = Parser {
        stack: Vec::new(),
        open_folders: Vec::new(),
        folders: Vec::new(),
        placemark: None,
        geometry: None,
        placemarks: Vec::new(),
        name: String::new(),
        text: String::new(),
        data_name: String::new(),
        settings: Vec::new(),
        skipped: ImportReport::default(),
    };
    let mut is_kml = false;
    loop {
        match reader.read_event().map_err(damaged)? {
            Event::Start(e) => {
                is_kml |= matches!(e.local_name().as_ref(), "kml" | "Document" | "Folder" | "Placemark");
                if !is_kml {
                    return Err(GisError::Invalid("This is not a KML file.".into()));
                }
                p.start(&e)?;
            }
            Event::End(_) => p.end(),
            Event::Text(t) => p.text.push_str(&t.xml10_content()),
            Event::CData(t) => p.text.push_str(&t.xml10_content()),
            Event::GeneralRef(r) => match r.resolve_char_ref() {
                Ok(Some(c)) => p.text.push(c),
                _ => p.text.push_str(match r.xml10_content().as_ref() {
                    "lt" => "<",
                    "gt" => ">",
                    "amp" => "&",
                    "quot" => "\"",
                    "apos" => "'",
                    _ => "",
                }),
            },
            Event::Eof if p.stack.is_empty() => break,
            Event::Eof => return Err(damaged("it ends in the middle of the document. Export or copy it again")),
            _ => {}
        }
    }
    if !is_kml {
        return Err(GisError::Invalid("This is not a KML file.".into()));
    }
    let Some(bounds) =
        BBox::from_points(p.placemarks.iter().flat_map(|m| m.parts.iter().flat_map(|g| g.path.iter().map(|v| v.p))))
    else {
        return Err(GisError::Empty("The KML file contains no points, lines or polygons.".into()));
    };
    let mut warnings = Vec::new();
    if bounds.width() > 6.0 {
        warnings.push(format!(
            "The file spans {:.0} degrees of longitude. No single projection measures lengths correctly over that width.",
            bounds.width()
        ));
    }
    for f in &mut p.folders {
        // The innermost folder name that means something.
        f.role = f.path.rsplit(" / ").find_map(Role::guess);
    }
    let setting = |k: &str| p.settings.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    let units = setting("uyuflow_flow_units").and_then(FlowUnit::parse).map(|flow| Units {
        flow,
        pressure: setting("uyuflow_pressure_units")
            .and_then(PressureUnit::parse)
            .unwrap_or(PressureUnit::default_for(flow)),
        headloss: setting("uyuflow_headloss").and_then(HeadlossFormula::parse),
    });
    let c = bounds.center();
    Ok(KmlDocument {
        name: p.name,
        folders: p.folders,
        bounds,
        suggested_crs: Crs::utm_for(GeoCoord::new(c.y, c.x)),
        units,
        warnings,
        placemarks: p.placemarks,
        skipped: p.skipped,
        source: "KML file".into(),
    })
}

impl KmlDocument {
    fn network(&self, crs: &Crs, job: &Job) -> Result<(RawNetwork, ImportReport)> {
        let mut raw = RawNetwork { source: self.source.clone(), units: self.units, ..RawNetwork::default() };
        let mut rep = ImportReport {
            warnings: self.warnings.clone(),
            skipped: self.skipped.skipped.clone(),
            ..ImportReport::default()
        };
        let (mut relative, mut holes, mut unused) = (0, 0, BTreeSet::new());
        for (i, m) in self.placemarks.iter().enumerate() {
            if i % 1024 == 0 {
                if job.is_cancelled() {
                    return Err(GisError::Cancelled);
                }
                job.set_progress(0.5 * i as f64 / self.placemarks.len() as f64);
            }
            let folder = &self.folders[m.folder];
            if !folder.include {
                rep.skip("placemarks in folders that were switched off", 1);
                continue;
            }
            let mut attrs = Attrs::default();
            for (k, v) in &m.data {
                // Files of this application also carry results, which are not input.
                if !attrs.insert(k, Value::text(v.as_str())) && self.units.is_none() {
                    unused.insert(k.clone());
                }
            }
            if !m.description.is_empty() {
                attrs.0.entry(Field::Description).or_insert_with(|| Value::Text(m.description.clone()));
            }
            let kind = attrs.text(Field::Kind);
            if kind.as_deref().is_some_and(|k| matches!(fold(k).as_str(), "rain gage" | "label")) {
                rep.skip("map labels and rain gages", 1);
                continue;
            }
            if m.parts.len() > 1 {
                attrs.0.remove(&Field::Length);
            }
            let name = if m.name.is_empty() { attrs.text(Field::Id).unwrap_or_default() } else { m.name.clone() };
            for g in &m.parts {
                let shape = g.shape.unwrap_or(Shape::Line);
                let role = kind
                    .as_deref()
                    .and_then(|k| Role::guess_shape(k, shape))
                    .or(folder.role.filter(|r| r.shape() == shape))
                    .or_else(|| Role::guess_shape(&name, shape));
                let role = role_for(role, shape);
                let height = |z: Option<f64>| match g.altitude_mode.as_str() {
                    "absolute" => z,
                    "relativeToGround" | "relativeToSeaFloor" => None,
                    // Clamped shapes carry a dummy zero; other values are surveyed heights.
                    _ => z.filter(|z| *z != 0.0),
                };
                if g.altitude_mode.starts_with("relative") && g.path.iter().any(|v| v.z.is_some_and(|z| z != 0.0)) {
                    relative += 1;
                }
                let project = |v: &Vertex| Vertex { p: crs.from_geo(GeoCoord::new(v.p.y, v.p.x)), z: height(v.z) };
                let (name, attrs) = (name.clone(), attrs.clone());
                match shape {
                    Shape::Point => {
                        let v = project(&g.path[0]);
                        raw.nodes.push(RawNode { role: Some(role), name, at: v.p, z: v.z, attrs });
                    }
                    Shape::Line => raw.links.push(RawLink {
                        role: Some(role),
                        name,
                        path: g.path.iter().map(project).collect(),
                        attrs,
                    }),
                    Shape::Area => {
                        holes += g.holes;
                        raw.areas.push(RawArea { name, ring: g.path.iter().map(|v| project(v).p).collect(), attrs });
                    }
                }
            }
        }
        rep.skip("holes in polygons", holes);
        rep.warn_unused(unused);
        if relative > 0 {
            rep.warnings.push(format!(
                "{relative} shapes have heights above ground, which are not elevations; the heights were not used."
            ));
        }
        Ok((raw, rep))
    }

    /// Adds the placemarks to `base` (an existing project, or a new one with the wanted units).
    /// `crs` must be the project's own system if it has one.
    pub fn import_epanet(
        &self,
        base: EpanetModel,
        crs: &Crs,
        o: &BuildOptions,
        job: &Job,
    ) -> Result<Imported<EpanetModel>> {
        let crs = target_crs(&base.settings.crs, base.is_empty(), &Placement::Crs(crs.clone()))?;
        let (raw, rep) = self.network(crs.as_ref().expect("a placement with a system"), job)?;
        to_epanet(raw, base, crs.as_ref(), o, job, rep)
    }

    /// See [`Self::import_epanet`].
    pub fn import_swmm(&self, base: SwmmModel, crs: &Crs, o: &BuildOptions, job: &Job) -> Result<Imported<SwmmModel>> {
        let crs = target_crs(&base.settings.crs, base.is_empty(), &Placement::Crs(crs.clone()))?;
        let (raw, rep) = self.network(crs.as_ref().expect("a placement with a system"), job)?;
        to_swmm(raw, base, crs.as_ref(), o, job, rep)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::epanet::model::{Tank, Valve, ValveType};
    use crate::epanet::{EpanetEngine, inp};
    use crate::gis::Dataset;
    use crate::gis::kml::{self, KmlOptions};
    use crate::swmm::SwmmEngine;
    use crate::swmm::model::{InfiltrationMethod, Subcatchment};
    const UTM35: Crs = Crs::Utm { zone: 35, north: true };

    fn wrap(body: &str) -> String {
        format!(
            "<?xml version=\"1.0\"?><kml xmlns=\"http://www.opengis.net/kml/2.2\"><Document><name>Test</name>{body}</Document></kml>"
        )
    }

    fn point(name: &str, lon: f64, lat: f64, z: f64) -> String {
        format!("<Placemark><name>{name}</name><Point><coordinates>{lon},{lat},{z}</coordinates></Point></Placemark>")
    }

    fn line(name: &str, c: &str) -> String {
        format!("<Placemark><name>{name}</name><LineString><coordinates>{c}</coordinates></LineString></Placemark>")
    }

    fn epanet(doc: &KmlDocument) -> Result<Imported<EpanetModel>> {
        let base = EpanetModel::new_project(FlowUnit::Lps, HeadlossFormula::HazenWilliams);
        doc.import_epanet(base, &doc.suggested_crs, &BuildOptions::default(), &Job::default())
    }

    #[test]
    fn google_earth_sketch_becomes_a_network_that_runs() {
        let body = format!(
            "<Folder><name>Kaynaklar</name>{}</Folder>{}{}",
            point("Depo &amp; Kuyu", 29.0, 41.0, 150.0),
            line("Hat-1", "29.0,41.0,150 29.001,41.0,120 29.002, 41.0, 110"),
            line("Hat-2", "29.002001,41.0,110\n 29.002,41.001,100"),
        );
        let doc = parse(wrap(&body).as_bytes()).unwrap();
        assert_eq!((doc.points(), doc.lines(), doc.name.as_str()), (1, 2, "Test"));
        assert_eq!(doc.suggested_crs, UTM35);
        let Imported { mut model, report } = epanet(&doc).unwrap();
        assert_eq!(model.reservoirs[0].id, "Depo_&_Kuyu");
        assert_eq!((model.reservoirs[0].head, model.junctions.len(), model.pipes.len()), (150.0, 2, 2));
        assert_eq!((model.pipes[0].id.as_str(), model.pipes[0].vertices.len()), ("Hat-1", 1));
        // The second line starts 8 cm beside the end of the first.
        assert_eq!(model.pipes[0].end, model.pipes[1].start);
        // 0.001 degrees of latitude at 41 N are 111.05 m on the ellipsoid.
        assert!((model.pipes[1].length - 111.05).abs() < 0.1, "{}", model.pipes[1].length);
        assert_eq!(model.junctions[0].elevation, 110.0);
        assert_eq!(report.crs, Some(UTM35));
        assert!(report.warnings.iter().any(|w| w.contains("2 links have no diameter")), "{report:?}");
        model.junctions[1].set_primary_demand(5.0);
        let r = EpanetEngine::run(&model).unwrap();
        // Static head 50 m, minus a small loss in 300 mm pipe.
        let p = r.pressure.get(0, r.node_idx(&model.junctions[1].id).unwrap()).unwrap();
        assert!((49.0..50.0).contains(&p), "{p}");
    }

    #[test]
    fn sewer_sketch_gets_one_outfall_and_runs() {
        let body = format!(
            "<Folder><name>Bacalar</name>{}{}{}</Folder>{}{}",
            point("B1", 32.85, 39.92, 905.0),
            point("B2", 32.8505, 39.92, 903.0),
            point("B3", 32.851, 39.92, 901.0),
            line("", "32.85,39.92 32.8505,39.92"),
            line("", "32.8505,39.92 32.851,39.92"),
        );
        let doc = parse(wrap(&body).as_bytes()).unwrap();
        let base = SwmmModel::new_project(crate::swmm::model::SwmmFlowUnit::Lps);
        let Imported { mut model, report } =
            doc.import_swmm(base, &doc.suggested_crs, &BuildOptions::default(), &Job::default()).unwrap();
        assert_eq!((model.junctions.len(), model.outfalls.len(), model.conduits.len()), (2, 1, 2));
        assert_eq!(model.outfalls[0].id, "B3");
        assert!(report.warnings[0].contains("B3"), "{:?}", report.warnings);
        // Heights are ground levels, inverts lie one default depth below.
        let depth = model.defaults.max_depth;
        assert_eq!((model.junctions[0].ground.raw, model.junctions[0].invert), (Some(905.0), 905.0 - depth));
        model.junctions[0].inflow.baseline = 2.0;
        let r = SwmmEngine::run(&model).unwrap();
        assert!(r.continuity.flow.abs() < 5.0);
    }

    #[test]
    fn epanet_export_and_import_keep_the_data() {
        let mut m = inp::parse(include_str!("../../../../assets/samples/Net1.inp")).model;
        let o = UTM35.from_geo(GeoCoord::new(41.0, 29.0));
        for (x, y) in m
            .junctions
            .iter_mut()
            .map(|j| (&mut j.x, &mut j.y))
            .chain(m.tanks.iter_mut().map(|t| (&mut t.x, &mut t.y)))
            .chain(m.reservoirs.iter_mut().map(|t| (&mut t.x, &mut t.y)))
        {
            (*x, *y) = (o.x + *x, o.y + *y);
        }
        m.labels.clear();
        m.settings.crs = Some(UTM35);
        m.hydraulics.pressure_units = Some(PressureUnit::Bar);
        m.junctions[1].id = "Şişli_<&'>".into();
        m.pipes.iter_mut().filter(|p| p.end == "11").for_each(|p| p.end = m.junctions[1].id.clone());
        m.pipes.iter_mut().filter(|p| p.start == "11").for_each(|p| p.start = m.junctions[1].id.clone());
        let last = m.pipes[0].clone();
        m.valves.push(Valve {
            id: "V1".into(),
            start: "12".into(),
            end: "13".into(),
            kind: ValveType::Prv,
            setting: 3.0,
            diameter: 8.0,
            ..Valve::default()
        });
        m.pipes.retain(|p| p.id != "12");
        let r = EpanetEngine::run(&m).unwrap();
        let d = Dataset::epanet(&m, Some((&r, 3))).unwrap();
        let options = KmlOptions {
            color_nodes_by: Some("pressure".into()),
            height_by: Some("pressure".into()),
            ..KmlOptions::default()
        };
        let text = kml::to_kml(&d, &UTM35, &options).unwrap();
        assert!(text.contains("<name>Junctions (9)</name>") && text.contains("Nodes coloured by Pressure (bar)"));

        let doc = parse(&kml::to_kmz(&text).unwrap()).unwrap();
        // Back into a metric project: every value changes its unit.
        let mut base = EpanetModel::new_project(FlowUnit::Cmh, HeadlossFormula::HazenWilliams);
        base.curves = m.curves.clone();
        let back = doc.import_epanet(base, &UTM35, &BuildOptions::default(), &Job::default()).unwrap();
        let b = &back.model;
        assert_eq!((b.junctions.len(), b.pipes.len(), b.pumps.len(), b.valves.len(), b.tanks.len()), (9, 11, 1, 1, 1));
        let p = b.pipes.iter().find(|p| p.id == last.id).unwrap();
        assert_eq!(p.start, last.start);
        assert!((p.length - last.length * 0.3048).abs() < 0.001 && (p.diameter - last.diameter * 25.4).abs() < 1e-9);
        assert!(b.junctions.iter().any(|j| j.id == m.junctions[1].id), "{:?}", back.report.warnings);
        let (old, new) = (&m.junctions[3], b.junctions.iter().find(|j| j.id == m.junctions[3].id).unwrap());
        assert!((new.elevation - old.elevation * 0.3048).abs() < 1e-9);
        assert!((new.base_demand() - old.base_demand() * 0.227_124_7).abs() < 1e-6);
        assert!((new.x - old.x).abs() < 0.01 && (new.y - old.y).abs() < 0.01);
        let (t, u): (&Tank, &Tank) = (&m.tanks[0], &b.tanks[0]);
        assert!((u.diameter - t.diameter * 0.3048).abs() < 1e-9 && (u.max_level - t.max_level * 0.3048).abs() < 1e-9);
        assert_eq!(b.pumps[0].head_curve, m.pumps[0].head_curve);
        // 3 bar are 30.6 m of water.
        assert!(b.valves[0].kind == ValveType::Prv && (b.valves[0].setting - 30.6).abs() < 0.02, "{:?}", b.valves[0]);
    }

    #[test]
    fn swmm_export_contains_every_element_and_comes_back() {
        let mut m = crate::swmm::inp::parse(include_str!("../../../../assets/samples/uyuflow_SWMM_Showcase.inp")).model;
        let crs = m.settings.crs.get_or_insert(UTM35).clone();
        let mut s = Subcatchment::new("Alan-1", m.is_si(), InfiltrationMethod::Horton);
        let c = m.junctions[0].clone();
        s.polygon =
            [(0.0, 0.0), (50.0, 0.0), (50.0, 40.0), (0.0, 40.0)].map(|(x, y)| Point2::new(c.x + x, c.y + y)).into();
        s.outlet = c.id.clone();
        s.rain_gage = m.ensure_rain_gage();
        m.subcatchments.push(s);
        let d = Dataset::swmm(&m, None).unwrap();
        let doc = parse(kml::to_kml(&d, &crs, &KmlOptions::default()).unwrap().as_bytes()).unwrap();
        assert_eq!(doc.lines(), d.links.rows.len());
        assert_eq!(doc.areas(), d.areas.rows.len());
        let mut base = SwmmModel::new_project(m.options.flow_units);
        base.options.link_offsets = m.options.link_offsets;
        base.curves = m.curves.clone();
        let back = doc.import_swmm(base, &crs, &BuildOptions::default(), &Job::default()).unwrap().model;
        assert_eq!(back.conduits.len(), m.conduits.len());
        assert_eq!(back.outfalls.len(), m.outfalls.len());
        for (a, b) in m.conduits.iter().zip(&back.conduits) {
            assert_eq!((&a.id, &a.from, &a.to, a.section.shape), (&b.id, &b.from, &b.to, b.section.shape));
            assert!((a.length - b.length).abs() < 0.001 && (a.section.geom[0] - b.section.geom[0]).abs() < 1e-9);
        }
        let a = back.subcatchments.iter().find(|s| s.id == "Alan-1").unwrap();
        assert_eq!(a.outlet, c.id);
    }

    #[test]
    fn extended_data_schema_and_multigeometry() {
        let body = "<Placemark><name>H</name><ExtendedData><SchemaData schemaUrl=\"#s\"><SimpleData name=\"Çap\">160</SimpleData>\
            </SchemaData><Data name=\"length\"><value>999</value></Data><Data name=\"Malzeme\"><value>PE</value></Data></ExtendedData><MultiGeometry>\
            <LineString><coordinates>30,40 30.001,40</coordinates></LineString>\
            <LineString><coordinates>30.001,40 30.002,40</coordinates></LineString></MultiGeometry></Placemark>\
            <Placemark><name>A</name><Polygon><outerBoundaryIs><LinearRing><coordinates>30,40 30.001,40 30,40.001 30,40</coordinates>\
            </LinearRing></outerBoundaryIs><innerBoundaryIs><LinearRing><coordinates>30,40 30.0001,40 30,40.0001 30,40</coordinates>\
            </LinearRing></innerBoundaryIs></Polygon></Placemark>\
            <NetworkLink><name>x</name></NetworkLink>";
        let r = epanet(&parse(wrap(body).as_bytes()).unwrap()).unwrap();
        assert_eq!(r.model.pipes.iter().map(|p| p.diameter).collect::<Vec<_>>(), [160.0, 160.0]);
        assert_eq!(r.model.pipes[1].id, "H_2");
        // The stated length belongs to the whole feature, so the parts are measured.
        assert!((r.model.pipes[0].length - 85.4).abs() < 0.1, "{}", r.model.pipes[0].length);
        assert!(r.report.skipped.iter().any(|(k, n)| k.contains("polygons (EPANET") && *n == 1));
        assert!(r.report.skipped.iter().any(|(k, n)| k.contains("other files") && *n == 1));
        assert!(r.report.warnings.iter().any(|w| w.ends_with("not imported: Malzeme")), "{:?}", r.report.warnings);
        assert!(r.report.skipped.iter().any(|(k, n)| k.contains("holes") && *n == 1));
    }

    #[test]
    fn damaged_files_are_refused_or_reported() {
        assert!(matches!(parse(b""), Err(GisError::Empty(_))));
        assert!(matches!(parse(b"PK\x03\x04rubbish"), Err(GisError::Invalid(_))));
        assert!(matches!(parse(b"<html><body/></html>"), Err(GisError::Invalid(_))));
        assert!(matches!(parse(b"hello"), Err(GisError::Invalid(_))));
        let whole = wrap(&line("a", "29,41 29.1,41"));
        assert!(matches!(parse(&whole.as_bytes()[..whole.len() - 12]), Err(GisError::Invalid(_))));
        assert!(parse(wrap("<Folder><name>x</Folder>").as_bytes()).is_err());
        assert!(matches!(parse(wrap("").as_bytes()), Err(GisError::Empty(_))));
        let odd = wrap(&line("a", "NaN,41 29,41 1e400,2 29.001,41 500,10 inf,3 7"));
        let doc = parse(odd.as_bytes()).unwrap();
        assert_eq!(doc.lines(), 1);
        assert_eq!(doc.skipped.skipped_total(), 5);
        let deep = "<Folder>".repeat(5000);
        assert!(parse(wrap(&deep).as_bytes()).is_err());
    }

    #[test]
    fn project_system_is_never_mixed() {
        let doc = parse(wrap(&line("a", "29,41 29.001,41")).as_bytes()).unwrap();
        let mut base = EpanetModel::new_project(FlowUnit::Lps, HeadlossFormula::HazenWilliams);
        base.settings.crs = Some(Crs::turef(30));
        assert!(matches!(
            doc.import_epanet(base.clone(), &UTM35, &BuildOptions::default(), &Job::default()),
            Err(GisError::CrsMismatch(_))
        ));
        let r = doc.import_epanet(base, &Crs::turef(30), &BuildOptions::default(), &Job::default()).unwrap();
        assert!((r.model.pipes[0].length - 84.1).abs() < 0.2, "{}", r.model.pipes[0].length);
    }
}
