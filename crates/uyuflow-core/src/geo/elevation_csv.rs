//! Surveyed elevations from text tables: by node ID, or by position with interpolation.

use std::collections::HashMap;
use std::path::Path;

use super::crs::{Crs, GeoCoord};
use super::dem::VerticalUnit;
use super::elevation::ElevationSource;
use super::grid::PointGrid;
use crate::geometry::Point2;
use crate::string_enum;
use crate::util::{parse_num, read_text_file};

string_enum! {
    pub enum CsvLayout {
        /// One elevation per node ID.
        ById = "id,elevation",
        /// Map coordinates in the system given in [`CsvOptions::crs`].
        Xyz = "x,y,z",
        LatLonZ = "lat,lon,z",
    }
}

/// How a node between survey points gets its elevation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Interpolation {
    Nearest,
    /// Weights 1 / distance^`power` over the `neighbours` closest points.
    InverseDistance {
        power: f64,
        neighbours: usize,
    },
}

#[derive(Debug, Clone)]
pub struct CsvOptions {
    /// `None` = decide from the header line or the number of columns.
    pub layout: Option<CsvLayout>,
    /// System of x and y; needed for [`CsvLayout::Xyz`].
    pub crs: Option<Crs>,
    /// `None` = as written in the header, e.g. `z (ft)`, otherwise metres with a note.
    pub unit: Option<VerticalUnit>,
    /// SWMM names ignore case, EPANET names do not. Default: no.
    pub ignore_case: bool,
    pub interpolation: Interpolation,
    /// Survey points farther away than this many metres are not used for a node.
    pub within_m: f64,
}

impl Default for CsvOptions {
    /// Inverse distance squared over 8 points within 50 m.
    fn default() -> Self {
        Self {
            layout: None,
            crs: None,
            unit: None,
            ignore_case: false,
            interpolation: Interpolation::InverseDistance { power: 2.0, neighbours: 8 },
            within_m: 50.0,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum CsvError {
    #[error("The elevation file cannot be opened: {0}.")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Layout(String),
}

#[derive(Debug)]
enum Data {
    /// Metres by ID, and by lower-case ID (`None` = ambiguous) if case is ignored.
    ById(HashMap<String, f64>, HashMap<String, Option<f64>>),
    Points {
        plane: Crs,
        grid: PointGrid,
        z: Vec<f64>,
    },
}

#[derive(Debug)]
pub struct ElevationCsv {
    data: Data,
    pub source: ElevationSource,
    /// Lines that could not be used, with the reason.
    pub skipped: Vec<String>,
    /// Assumptions made while reading.
    pub notes: Vec<String>,
    interpolation: Interpolation,
    within_m: f64,
}

/// Splits one line; quotes may enclose separators (RFC 4180).
fn fields(line: &str, sep: char) -> Vec<String> {
    if sep == ' ' {
        return line.split_whitespace().map(str::to_owned).collect();
    }
    let (mut out, mut cur, mut quoted) = (Vec::new(), String::new(), false);
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                cur.push('"');
            }
            '"' => quoted = !quoted,
            c if c == sep && !quoted => out.push(std::mem::take(&mut cur).trim().to_owned()),
            c => cur.push(c),
        }
    }
    out.push(cur.trim().to_owned());
    out
}

/// Number with a decimal point, or with a decimal comma where commas do not separate columns.
fn number(s: &str, sep: char) -> Option<f64> {
    if sep != ','
        && let Some(comma) = s.rfind(',')
    {
        if s.rfind('.').is_some_and(|dot| dot > comma) {
            return parse_num(&s.replace(',', ""));
        }
        return parse_num(&s.replace('.', "").replace(',', "."));
    }
    parse_num(s)
}

#[derive(Clone, Copy, PartialEq)]
enum Column {
    Id,
    X,
    Y,
    Lat,
    Lon,
    Z,
}

fn column(header: &str) -> Option<Column> {
    let h = header.trim_start_matches('\u{feff}').to_lowercase();
    let name = h.split(['(', '[']).next().unwrap_or("").trim().replace([' ', '-'], "_");
    Some(match name.as_str() {
        "id" | "node" | "node_id" | "nodeid" | "name" | "point" | "nokta" | "no" | "nokta_no" | "düğüm" => {
            Column::Id
        }
        "x" | "e" | "east" | "easting" | "sağa" | "saga" => Column::X,
        "y" | "n" | "north" | "northing" | "yukarı" | "yukari" => Column::Y,
        "lat" | "latitude" | "enlem" => Column::Lat,
        "lon" | "lng" | "long" | "longitude" | "boylam" => Column::Lon,
        "z" | "h" | "elevation" | "elev" | "altitude" | "height" | "ground" | "kot" | "zemin_kotu" | "yükseklik" => {
            Column::Z
        }
        _ => return None,
    })
}

fn header_unit(header: &str) -> Option<VerticalUnit> {
    let unit = header.split_once(['(', '['])?.1.trim_end_matches([')', ']', ' ']);
    match unit.trim().to_lowercase().as_str() {
        "m" | "metre" | "meter" | "meters" | "metres" => Some(VerticalUnit::Metre),
        "ft" | "feet" | "foot" => Some(VerticalUnit::Foot),
        "ftus" | "us-ft" => Some(VerticalUnit::UsSurveyFoot),
        _ => None,
    }
}

impl ElevationCsv {
    pub fn open(path: &Path, options: &CsvOptions) -> Result<Self, CsvError> {
        let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        Self::parse(&read_text_file(path)?, &name, options)
    }

    pub fn parse(text: &str, name: &str, options: &CsvOptions) -> Result<Self, CsvError> {
        let bad = |t: &str| CsvError::Layout(t.to_owned());
        let mut lines = text
            .lines()
            .enumerate()
            .map(|(i, l)| (i + 1, l))
            .filter(|(_, l)| !l.trim().is_empty() && !l.starts_with('#'))
            .peekable();
        let first = lines.peek().ok_or_else(|| bad("The elevation file is empty."))?.1;
        let sep = [';', '\t', ','].into_iter().find(|s| first.contains(*s)).unwrap_or(' ');
        let head = fields(first, sep);
        let numeric = head.iter().filter(|f| number(f, sep).is_some()).count();
        let has_header = if head.len() == 2 { number(&head[1], sep).is_none() } else { numeric < head.len().min(3) };

        let mut notes = Vec::new();
        let mut unit = options.unit;
        let (layout, cols) = if has_header {
            let columns: Vec<Option<Column>> = head.iter().map(|h| column(h)).collect();
            let find = |c: Column| columns.iter().position(|x| *x == Some(c));
            let z = find(Column::Z)
                .ok_or_else(|| bad("The header has no elevation column. Name it \"z\" or \"elevation\"."))?;
            unit = unit.or_else(|| header_unit(&head[z]));
            let layout = options.layout.or(match (find(Column::Lat), find(Column::X), find(Column::Id)) {
                (Some(_), ..) => Some(CsvLayout::LatLonZ),
                (_, Some(_), _) => Some(CsvLayout::Xyz),
                (.., Some(_)) => Some(CsvLayout::ById),
                _ => None,
            });
            let layout =
                layout.ok_or_else(|| bad("The header must name the columns: id,elevation or x,y,z or lat,lon,z."))?;
            if options.layout.is_none() && layout != CsvLayout::ById && find(Column::Id).is_some() {
                notes.push("The points are used by their position, not by their ID.".into());
            }
            let pair = match layout {
                CsvLayout::ById => find(Column::Id).map(|i| (i, i)),
                CsvLayout::Xyz => find(Column::X).zip(find(Column::Y)),
                CsvLayout::LatLonZ => find(Column::Lat).zip(find(Column::Lon)),
            };
            let (a, b) =
                pair.ok_or_else(|| CsvError::Layout(format!("The header does not contain the columns {layout}.")))?;
            (layout, (a, b, z))
        } else {
            match (options.layout, head.len()) {
                (Some(CsvLayout::ById) | None, 2) => (CsvLayout::ById, (0, 0, 1)),
                (Some(l @ (CsvLayout::Xyz | CsvLayout::LatLonZ)), 3) => (l, (0, 1, 2)),
                (None, 3) if options.crs.as_ref().is_some_and(|c| !c.is_geographic()) => (CsvLayout::Xyz, (0, 1, 2)),
                _ => return Err(bad("Add a header line that names the columns: id,elevation or x,y,z or lat,lon,z.")),
            }
        };
        if has_header {
            lines.next();
        }
        let unit = unit.unwrap_or_else(|| {
            notes.push("The file does not state the unit of its elevations; metres are assumed.".into());
            VerticalUnit::Metre
        });

        let mut skipped = Vec::new();
        let mut by_id: HashMap<String, f64> = HashMap::new();
        let mut conflicts: Vec<String> = Vec::new();
        let mut points: Vec<(f64, f64, f64)> = Vec::new();
        for (n, line) in lines {
            let f = fields(line, sep);
            let get = |i: usize| f.get(i).map_or("", String::as_str);
            let Some(z) = number(get(cols.2), sep).map(|z| z * unit.metres()) else {
                skipped.push(format!("Line {n}: the elevation \"{}\" is not a number.", get(cols.2)));
                continue;
            };
            if layout == CsvLayout::ById {
                let id = get(cols.0);
                if id.is_empty() {
                    skipped.push(format!("Line {n}: the ID is missing."));
                } else if by_id.insert(id.to_owned(), z).is_some_and(|old| old != z) {
                    conflicts.push(id.to_owned());
                }
            } else if let (Some(a), Some(b)) = (number(get(cols.0), sep), number(get(cols.1), sep)) {
                points.push((a, b, z));
            } else {
                skipped.push(format!("Line {n}: the coordinates are not numbers."));
            }
        }
        for id in conflicts {
            if by_id.remove(&id).is_some() {
                skipped.push(format!("\"{id}\" is listed with different elevations and is not used."));
            }
        }

        let data = if layout == CsvLayout::ById {
            let mut folded: HashMap<String, Option<f64>> = HashMap::new();
            for (id, z) in by_id.iter().filter(|_| options.ignore_case) {
                folded.entry(id.to_lowercase()).and_modify(|v| *v = None).or_insert(Some(*z));
            }
            Data::ById(by_id, folded)
        } else {
            let crs = match (layout, &options.crs) {
                (CsvLayout::LatLonZ, _) => &Crs::Wgs84,
                (_, Some(crs)) => crs,
                (_, None) => return Err(bad("Choose the coordinate system of the x and y columns.")),
            };
            if matches!(crs, Crs::Utm { .. } | Crs::TransverseMercator { .. })
                && !points.is_empty()
                && points.iter().all(|p| p.0 >= 1e6 && p.1 < 1e6)
            {
                notes.push(
                    "The first coordinate is a northing (as usual in Turkish survey files), so X and Y were exchanged."
                        .into(),
                );
                points.iter_mut().for_each(|p| std::mem::swap(&mut p.0, &mut p.1));
            }
            let geo: Vec<GeoCoord> = points
                .iter()
                .map(|p| {
                    if layout == CsvLayout::LatLonZ {
                        GeoCoord::new(p.0, p.1)
                    } else {
                        crs.to_geo(Point2::new(p.0, p.1))
                    }
                })
                .collect();
            let valid: Vec<(GeoCoord, f64)> =
                geo.iter().zip(&points).filter(|(g, _)| g.is_valid()).map(|(g, p)| (*g, p.2)).collect();
            if valid.len() < points.len() {
                skipped.push(format!("{} points have coordinates outside the Earth.", points.len() - valid.len()));
            }
            // Distances are measured in the zone of the first point.
            let plane = valid.first().map_or(Crs::Wgs84, |v| Crs::utm_for(v.0));
            let grid = PointGrid::balanced(valid.iter().map(|v| plane.from_geo(v.0)).collect());
            Data::Points { plane, grid, z: valid.into_iter().map(|v| v.1).collect() }
        };
        let source = ElevationSource {
            id: "csv-file".into(),
            name: name.to_owned(),
            resolution_m: None,
            vertical_reference: None,
            surface_model: None,
        };
        let table = Self {
            data,
            source,
            skipped,
            notes,
            interpolation: options.interpolation,
            within_m: options.within_m.max(0.0),
        };
        if table.is_empty() { Err(bad("The file contains no usable elevation.")) } else { Ok(table) }
    }

    pub fn len(&self) -> usize {
        match &self.data {
            Data::ById(m, _) => m.len(),
            Data::Points { z, .. } => z.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Survey points and their elevations in metres; empty for a table by node.
    pub fn points(&self) -> Vec<(GeoCoord, f64)> {
        match &self.data {
            Data::ById(..) => Vec::new(),
            Data::Points { plane, grid, z } => grid.points().iter().map(|p| plane.to_geo(*p)).zip(z.iter().copied()).collect(),
        }
    }

    /// Whether nodes need a map position to be found.
    pub fn uses_position(&self) -> bool {
        matches!(self.data, Data::Points { .. })
    }

    /// Elevation in metres for one node, or the reason why there is none.
    pub fn lookup(&self, id: &str, at: Option<GeoCoord>) -> Result<f64, String> {
        match &self.data {
            Data::ById(exact, folded) => exact
                .get(id)
                .copied()
                .or_else(|| folded.get(&id.to_lowercase()).copied().flatten())
                .ok_or_else(|| "not listed in the file".into()),
            Data::Points { plane, grid, z } => {
                let p = plane.from_geo(at.ok_or("the node has no map position")?);
                let (k, power) = match self.interpolation {
                    Interpolation::Nearest => (1, 1.0),
                    Interpolation::InverseDistance { power, neighbours } => (neighbours.max(1), power),
                };
                let near = grid.nearest(p, k, self.within_m);
                match near.first() {
                    None => Err(format!("no survey point within {} m", crate::util::fmt_trim(self.within_m, 1))),
                    Some((i, d)) if k == 1 || *d < 0.01 => Ok(z[*i]),
                    Some(_) => {
                        let (sum, weight) = near.iter().fold((0.0, 0.0), |(s, w), (i, d)| {
                            let v = d.powf(-power);
                            (s + z[*i] * v, w + v)
                        });
                        Ok(sum / weight)
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str, o: &CsvOptions) -> ElevationCsv {
        ElevationCsv::parse(text, "kotlar.csv", o).unwrap()
    }

    #[test]
    fn values_by_id_with_turkish_number_format() {
        let t = parse(
            "Nokta No;Kot (m)\nJ-1;1.234,50\nŞebeke-2;812,25\nJ-9;yok\nA;5\nA;6\nj-3;7\n",
            &CsvOptions::default(),
        );
        assert_eq!(t.lookup("J-1", None), Ok(1234.5));
        assert_eq!(t.lookup("Şebeke-2", None), Ok(812.25));
        assert_eq!((t.lookup("j-3", None), t.lookup("J-3", None).is_err()), (Ok(7.0), true));
        let t = parse("id;z\nJ-3;7\nmh1;1\nMH1;2\n", &CsvOptions { ignore_case: true, ..CsvOptions::default() });
        assert_eq!(
            (t.lookup("j-3", None), t.lookup("MH1", None), t.lookup("Mh1", None).is_err()),
            (Ok(7.0), Ok(2.0), true)
        );
        let t = parse("Nokta No;Kot (m)\nJ-9;yok\nA;5\nA;6\nB;1\n", &CsvOptions::default());
        assert!(t.lookup("A", None).is_err() && t.lookup("J-9", None).is_err());
        assert_eq!(t.skipped.len(), 2, "{:?}", t.skipped);
        assert!(t.notes.is_empty() && !t.uses_position());
    }

    #[test]
    fn feet_come_from_the_header_and_quotes_are_honoured() {
        let t = parse("id,note,elev (ft)\n\"A,1\",x,100\n", &CsvOptions::default());
        assert!((t.lookup("A,1", None).unwrap() - 30.48).abs() < 1e-12);
        let t = parse("1,250.5\n2,251\n", &CsvOptions::default());
        assert_eq!((t.lookup("2", None), t.notes.len()), (Ok(251.0), 1));
    }

    #[test]
    fn interpolation_stays_within_the_stated_distance() {
        let crs = Crs::Utm { zone: 36, north: true };
        let text = "x,y,z\n500000,4420000,10\n500030,4420000,40\n500000,4420400,99\n";
        let geo = |x: f64, y: f64| Some(crs.to_geo(Point2::new(500_000.0 + x, 4_420_000.0 + y)));
        let o = CsvOptions { crs: Some(crs.clone()), ..CsvOptions::default() };
        let t = parse(text, &o);
        // 10 m and 20 m away: weights 1/100 and 1/400, i.e. (4·10 + 1·40) / 5.
        assert!((t.lookup("n", geo(10.0, 0.0)).unwrap() - 16.0).abs() < 1e-6);
        assert_eq!(t.lookup("n", geo(0.0, 0.0)), Ok(10.0));
        assert_eq!(t.lookup("n", geo(0.0, 200.0)), Err("no survey point within 50 m".into()));
        assert!(t.lookup("n", None).is_err());
        let near = CsvOptions { interpolation: Interpolation::Nearest, ..o };
        assert_eq!(parse(text, &near).lookup("n", geo(16.0, 0.0)), Ok(40.0));
        assert!(matches!(ElevationCsv::parse(text, "", &CsvOptions::default()), Err(CsvError::Layout(_))));
    }

    #[test]
    fn northing_first_files_and_degrees() {
        let crs = Crs::turef(33);
        let o = CsvOptions { crs: Some(crs.clone()), within_m: 5.0, ..CsvOptions::default() };
        let t = parse("no\ty\tx\tz\n1\t500000\t4420000\t10\n", &o);
        let at = crs.to_geo(Point2::new(500_000.0, 4_420_000.0));
        assert_eq!(t.lookup("", Some(at)), Ok(10.0));
        let t = parse("4420000 500000 10\n", &o);
        assert_eq!(t.lookup("", Some(at)), Ok(10.0));
        assert!(t.notes.iter().any(|n| n.contains("northing")), "{:?}", t.notes);
        let t = parse("lat,lon,z\n39.92,32.85,938\n99,200,1\n", &CsvOptions::default());
        assert_eq!(t.lookup("", Some(GeoCoord::new(39.9201, 32.85))), Ok(938.0));
        assert_eq!(t.skipped.len(), 1);
    }

    #[test]
    fn unusable_files_are_explained() {
        for t in ["", "a,b\nc,d\n", "id,x\nA,1\n", "1,2,3,4\n", "id,z\nA,\n", "lat,z\n1,2\n"] {
            assert!(ElevationCsv::parse(t, "", &CsvOptions::default()).is_err(), "{t:?}");
        }
    }
}
