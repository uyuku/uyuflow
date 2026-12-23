//! KML 2.2 and KMZ export for Google Earth, QGIS and other viewers.
//!
//! Attributes are written as typed `ExtendedData`, which viewers show as a table and QGIS reads as
//! fields; [`super::kml_import`] restores a model from them.

use std::fmt::Write as _;
use std::io::{Cursor, Write as _};
use std::path::Path;

use quick_xml::escape::escape;

use super::dataset::{Column, Dataset, Row, Table};
use super::fields::Value;
use super::{GisError, Result};
use crate::geo::crs::{Crs, GeoCoord};
use crate::geometry::Point2;
use crate::series::finite_range;
use crate::units::PressureUnit;
use crate::util::{fmt_trim, write_atomic};

#[derive(Debug, Clone, PartialEq)]
pub struct KmlOptions {
    pub document_name: String,
    /// Dataset column that colours nodes and links (see the `*_key` functions of
    /// [`super::dataset`]); `None` or a column without values gives plain symbols.
    pub color_nodes_by: Option<String>,
    pub color_links_by: Option<String>,
    /// Raises each node above the ground by this pressure or depth column.
    pub height_by: Option<String>,
    pub labels: bool,
    /// Line width in pixels.
    pub line_width: f64,
}

impl Default for KmlOptions {
    fn default() -> Self {
        Self {
            document_name: "Network".into(),
            color_nodes_by: None,
            color_links_by: None,
            height_by: None,
            labels: true,
            line_width: 3.5,
        }
    }
}

/// Blue, cyan, green, amber, red as KML `aabbggrr`.
const RAMP: [(&str, &str); 5] =
    [("blue", "ffff0000"), ("cyan", "ffffcc00"), ("green", "ff40c400"), ("yellow", "ff00ccff"), ("red", "ff1e1eeb")];

/// `(kind, icon or empty for lines and areas, colour)`.
const SYMBOLS: [(&str, &str, &str); 17] = [
    ("Junction", "placemark_circle", "ffdd6622"),
    ("Reservoir", "water", "ffff8800"),
    ("Tank", "square", "ff00aa44"),
    ("Manhole", "placemark_circle", "ffaa9900"),
    ("Outfall", "triangle", "ff0088ff"),
    ("Storage", "square", "ffcc5533"),
    ("Divider", "diamond", "ff8844cc"),
    ("Rain gage", "partly_cloudy", "ffffaa00"),
    ("Pipe", "", "ffcc7722"),
    ("Conduit", "", "ffaa9900"),
    ("Pump", "", "ff0055ff"),
    ("Valve", "", "ffcc00cc"),
    ("Orifice", "", "ff00aaaa"),
    ("Weir", "", "ff66aa00"),
    ("Outlet", "", "ff8800aa"),
    ("Subcatchment", "", "ff55aa55"),
    ("Label", "", ""),
];

/// Escapes text and drops characters XML 1.0 cannot represent.
fn xml(s: &str) -> String {
    let legal = |c: &char| matches!(c, '\t' | '\n' | '\r') || (*c >= ' ' && !matches!(c, '\u{FFFE}' | '\u{FFFF}'));
    escape(s.chars().filter(legal).collect::<String>()).into_owned()
}

/// Five equal classes over the values of one column. Flow is classed by magnitude.
struct Theme {
    column: usize,
    range: (f64, f64),
    magnitude: bool,
}

impl Theme {
    fn new(t: &Table, key: Option<&str>) -> Option<Self> {
        let column = t.column(key?)?;
        let magnitude = t.columns[column].key == "flow";
        let values = t.rows.iter().filter_map(|r| r.values[column].as_num());
        let range = finite_range(values.map(|v| if magnitude { v.abs() } else { v }))?;
        Some(Self { column, range, magnitude })
    }

    fn band(&self, r: &Row) -> Option<usize> {
        let v = r.values[self.column].as_num()?;
        let (lo, hi) = self.range;
        let v = if self.magnitude { v.abs() } else { v };
        // All values equal: use the middle colour rather than an extreme.
        let t = if hi - lo > 1e-12 * hi.abs().max(1.0) { (v - lo) / (hi - lo) } else { 0.5 };
        Some(((t * RAMP.len() as f64) as usize).min(RAMP.len() - 1))
    }

    fn legend(&self, what: &str, c: &Column) -> String {
        let (lo, hi) = self.range;
        let step = (hi - lo) / RAMP.len() as f64;
        let classes: Vec<String> = RAMP
            .iter()
            .enumerate()
            .map(|(i, (name, _))| {
                format!("{name} {}–{}", fmt_trim(lo + step * i as f64, 3), fmt_trim(lo + step * (i + 1) as f64, 3))
            })
            .collect();
        format!("{what} coloured by {}: {}", caption(c), classes.join(", "))
    }
}

fn caption(c: &Column) -> String {
    if c.unit.is_empty() { c.label.to_owned() } else { format!("{} ({})", c.label, c.unit) }
}

fn coordinates(points: &[Point2], crs: &Crs, z: f64) -> String {
    let one = |p: &Point2| {
        let GeoCoord { lat, lon } = crs.to_geo(*p);
        format!("{lon:.8},{lat:.8},{}", fmt_trim(z, 2))
    };
    points.iter().map(one).collect::<Vec<_>>().join(" ")
}

pub fn to_kml(d: &Dataset, crs: &Crs, o: &KmlOptions) -> Result<String> {
    d.check_crs(crs)?;
    let node_theme = Theme::new(&d.nodes, o.color_nodes_by.as_deref());
    let link_theme = Theme::new(&d.links, o.color_links_by.as_deref());
    let height = o.height_by.as_deref().and_then(|k| d.nodes.column(k)).and_then(|i| {
        let unit = PressureUnit::ALL.iter().find(|p| p.label() == d.nodes.columns[i].unit)?;
        Some((i, unit.meters_per_unit()))
    });

    let mut about = vec![format!("Coordinate system of the project: {}", crs.display_name())];
    about.push(match &d.time_label {
        Some(t) => format!("Results at {t} h"),
        None => "Input data only, no simulation results".into(),
    });
    about.extend(node_theme.as_ref().map(|t| t.legend("Nodes", &d.nodes.columns[t.column])));
    about.extend(link_theme.as_ref().map(|t| t.legend("Links", &d.links.columns[t.column])));

    let mut s = String::with_capacity(900 * (d.nodes.rows.len() + d.links.rows.len()) + 8192);
    macro_rules! w { ($($a:tt)*) => { writeln!(s, $($a)*).expect("writing to a string") } }
    w!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<kml xmlns=\"http://www.opengis.net/kml/2.2\">\n<Document>");
    w!("<name>{}</name>\n<description>{}</description>", xml(&o.document_name), xml(&about.join("\n")));

    let label_scale = if o.labels { "0.7" } else { "0" };
    let icon = |name: &str, color: &str| {
        format!(
            "<IconStyle><color>{color}</color><scale>0.7</scale><Icon><href>http://maps.google.com/mapfiles/kml/shapes/{name}.png\
             </href></Icon></IconStyle><LabelStyle><scale>{label_scale}</scale></LabelStyle>"
        )
    };
    let width = fmt_trim(o.line_width.clamp(0.1, 50.0), 1);
    let line = |color: &str| format!("<LineStyle><color>{color}</color><width>{width}</width></LineStyle>");
    for (i, (_, color)) in RAMP.iter().enumerate() {
        w!(
            "<Style id=\"node{i}\">{}</Style>\n<Style id=\"link{i}\">{}</Style>",
            icon("placemark_circle", color),
            line(color)
        );
    }
    for (kind, symbol, color) in SYMBOLS {
        let id = kind.replace(' ', "");
        match (kind, symbol) {
            ("Label", _) => {
                w!(
                    "<Style id=\"{id}\"><IconStyle><scale>0</scale></IconStyle><LabelStyle><scale>0.9</scale></LabelStyle></Style>"
                );
            }
            ("Subcatchment", _) => {
                w!("<Style id=\"{id}\">{}<PolyStyle><color>40{}</color></PolyStyle></Style>", line(color), &color[2..])
            }
            (_, "") => w!("<Style id=\"{id}\">{}</Style>", line(color)),
            _ => w!("<Style id=\"{id}\">{}</Style>", icon(symbol, color)),
        }
    }
    let u = &d.units;
    w!("<ExtendedData>");
    let mut project = vec![("uyuflow_flow_units", u.flow.as_str()), ("uyuflow_pressure_units", u.pressure.as_str())];
    project.extend(u.headloss.map(|h| ("uyuflow_headloss", h.as_str())));
    for (k, v) in project {
        w!("<Data name=\"{k}\"><value>{v}</value></Data>");
    }
    w!("</ExtendedData>");

    for table in d.tables() {
        for (kind, count) in table.kinds() {
            if kind == "Label" && !o.labels {
                continue;
            }
            let plural = if kind.ends_with('s') { "" } else { "s" };
            w!("<Folder>\n<name>{kind}{plural} ({count})</name>");
            for r in table.rows.iter().filter(|r| r.kind == kind) {
                let is_line = r.points.len() >= 2;
                let theme = if std::ptr::eq(table, &d.nodes) {
                    node_theme.as_ref().map(|t| ("node", t))
                } else if std::ptr::eq(table, &d.links) {
                    link_theme.as_ref().map(|t| ("link", t))
                } else {
                    None
                };
                let style = theme
                    .and_then(|(prefix, t)| t.band(r).map(|b| format!("{prefix}{b}")))
                    .unwrap_or_else(|| kind.replace(' ', ""));
                w!("<Placemark>\n<name>{}</name>\n<styleUrl>#{style}</styleUrl>\n<ExtendedData>", xml(&r.id));
                w!("<Data name=\"kind\"><displayName>Type</displayName><value>{kind}</value></Data>");
                for (c, v) in table.columns.iter().zip(&r.values) {
                    let text = match v {
                        Value::Null => continue,
                        // Results are for reading; inputs must survive a round trip.
                        Value::Num(v) if c.computed => fmt_trim(*v, 4),
                        v => v.as_text().unwrap_or_default(),
                    };
                    w!(
                        "<Data name=\"{}\"><displayName>{}</displayName><value>{}</value></Data>",
                        c.key,
                        xml(&caption(c)),
                        xml(&text)
                    );
                }
                w!("</ExtendedData>");
                if kind == "Subcatchment" {
                    let mut ring = r.points.clone();
                    ring.extend(r.points.first());
                    w!(
                        "<Polygon><tessellate>1</tessellate><outerBoundaryIs><LinearRing><coordinates>{}</coordinates>\
                         </LinearRing></outerBoundaryIs></Polygon>",
                        coordinates(&ring, crs, 0.0)
                    );
                } else if is_line {
                    w!(
                        "<LineString><tessellate>1</tessellate><coordinates>{}</coordinates></LineString>",
                        coordinates(&r.points, crs, 0.0)
                    );
                } else {
                    let z = height.and_then(|(i, k)| Some(r.values.get(i)?.as_num()? * k)).filter(|z| *z > 0.0);
                    let mode = if z.is_some() {
                        "<extrude>1</extrude><altitudeMode>relativeToGround</altitudeMode>"
                    } else {
                        ""
                    };
                    w!(
                        "<Point>{mode}<coordinates>{}</coordinates></Point>",
                        coordinates(&r.points, crs, z.unwrap_or(0.0))
                    );
                }
                w!("</Placemark>");
            }
            w!("</Folder>");
        }
    }
    s.push_str("</Document>\n</kml>\n");
    Ok(s)
}

/// Zips a KML document as `doc.kml`.
pub fn to_kmz(kml: &str) -> Result<Vec<u8>> {
    let failed = |e: zip::result::ZipError| GisError::Io(std::io::Error::other(e));
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    z.start_file("doc.kml", options).map_err(failed)?;
    z.write_all(kml.as_bytes())?;
    Ok(z.finish().map_err(failed)?.into_inner())
}

/// Writes `.kmz` when the file name says so, otherwise plain `.kml`.
pub fn write(d: &Dataset, crs: &Crs, o: &KmlOptions, path: &Path) -> Result<()> {
    let kml = to_kml(d, crs, o)?;
    let zipped = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("kmz"));
    let bytes = if zipped { to_kmz(&kml)? } else { kml.into_bytes() };
    Ok(write_atomic(path, &bytes)?)
}
