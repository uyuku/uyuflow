//! Node, link and subcatchment tables as CSV.

use std::path::Path;

use super::Result;
use super::dataset::{Dataset, Table};
use super::fields::Value;
use crate::geo::crs::Crs;
use crate::util::{csv_field, fmt_num, fmt_trim, write_atomic};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CsvStyle {
    /// Comma separated, decimal point (RFC 4180).
    #[default]
    International,
    /// Semicolon separated, decimal comma: what Excel expects on Turkish and most European systems.
    European,
}

impl CsvStyle {
    fn number(self, v: f64, computed: bool) -> String {
        // Six decimals hide binary noise; smaller inputs, such as reaction rates, keep all digits.
        let s = if computed {
            fmt_trim(v, 4)
        } else if v.abs() >= 0.001 {
            fmt_trim(v, 6)
        } else {
            fmt_num(v)
        };
        if self == Self::European { s.replace('.', ",") } else { s }
    }

    const fn separator(self) -> &'static str {
        if matches!(self, Self::European) { ";" } else { "," }
    }
}

/// One table. Columns without any value are left out. With a coordinate system, longitude and
/// latitude follow the map coordinates. Links have no coordinates of their own.
fn table(t: &Table, crs: Option<&Crs>, style: CsvStyle) -> String {
    let used: Vec<usize> =
        (0..t.columns.len()).filter(|&i| t.rows.iter().any(|r| r.values[i] != Value::Null)).collect();
    let points = t.rows.iter().all(|r| r.points.len() == 1);
    let mut header = vec!["ID".to_owned(), "Type".into()];
    if points {
        header.extend(["X", "Y"].map(String::from));
        if crs.is_some() {
            header.extend(["Longitude", "Latitude"].map(String::from));
        }
    }
    for &i in &used {
        let c = &t.columns[i];
        header.push(if c.unit.is_empty() { c.label.into() } else { format!("{} [{}]", c.label, c.unit) });
    }
    // The byte order mark makes Excel read UTF-8.
    let mut out = String::from("\u{FEFF}");
    let mut line = |cells: Vec<String>| {
        out.push_str(&cells.join(style.separator()));
        out.push_str("\r\n");
    };
    line(header.iter().map(|h| csv_field(h)).collect());
    let coordinate = |v: f64, digits| {
        let s = fmt_trim(v, digits);
        if style == CsvStyle::European { s.replace('.', ",") } else { s }
    };
    for r in &t.rows {
        let mut cells = vec![csv_field(&r.id), csv_field(r.kind)];
        if points {
            let p = r.points[0];
            cells.extend([coordinate(p.x, 6), coordinate(p.y, 6)]);
            if let Some(g) = crs.map(|c| c.to_geo(p)) {
                cells.extend([coordinate(g.lon, 8), coordinate(g.lat, 8)]);
            }
        }
        cells.extend(used.iter().map(|&i| match &r.values[i] {
            Value::Null => String::new(),
            Value::Num(v) => style.number(*v, t.columns[i].computed),
            Value::Text(s) => csv_field(s),
        }));
        line(cells);
    }
    out
}

pub fn nodes(d: &Dataset, crs: Option<&Crs>, style: CsvStyle) -> String {
    table(&d.nodes, crs, style)
}

pub fn links(d: &Dataset, style: CsvStyle) -> String {
    table(&d.links, None, style)
}

pub fn subcatchments(d: &Dataset, style: CsvStyle) -> String {
    table(&d.areas, None, style)
}

/// Writes `<name>_nodes.csv`, `<name>_links.csv` and, when there are any, `<name>_subcatchments.csv`
/// next to `path` and returns the files written.
pub fn write_all(d: &Dataset, crs: Option<&Crs>, style: CsvStyle, path: &Path) -> Result<Vec<std::path::PathBuf>> {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "network".into());
    let mut files = vec![("nodes", nodes(d, crs, style)), ("links", links(d, style))];
    if !d.areas.rows.is_empty() {
        files.push(("subcatchments", subcatchments(d, style)));
    }
    let mut written = Vec::new();
    for (suffix, text) in files {
        let file = path.with_file_name(format!("{stem}_{suffix}.csv"));
        write_atomic(&file, text.as_bytes())?;
        written.push(file);
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::epanet::model::{EpanetModel, HeadlossFormula, Junction, Pipe};
    use crate::geometry::Point2;
    use crate::units::FlowUnit;

    fn model() -> EpanetModel {
        let mut m = EpanetModel::new_project(FlowUnit::Lps, HeadlossFormula::HazenWilliams);
        m.junctions.push(Junction::new("Düğüm-1", Point2::new(100.5, 200.0), 12.25).with_demand(-1.5));
        m.junctions.push(Junction::new("=2+2", Point2::new(0.0, 0.0), 3.0));
        m.junctions[1].description = "vana; \"eski\"".into();
        m.pipes.push(Pipe {
            id: "P1".into(),
            start: "Düğüm-1".into(),
            end: "=2+2".into(),
            length: 224.5,
            ..Pipe::default()
        });
        m
    }

    #[test]
    fn tables_are_quoted_and_have_units() {
        let d = Dataset::epanet(&model(), None).unwrap();
        let text = nodes(&d, None, CsvStyle::International);
        let lines: Vec<&str> = text.trim_start_matches('\u{FEFF}').lines().collect();
        assert_eq!(lines[0], "ID,Type,X,Y,Elevation [m],Base demand [L/s],Description");
        assert_eq!(lines[1], "Düğüm-1,Junction,100.5,200,12.25,-1.5,");
        assert_eq!(lines[2], "'=2+2,Junction,0,0,3,0,\"vana; \"\"eski\"\"\"");
        // Without a simulation there are no result columns at all, so nobody reads zeros.
        assert!(!text.contains("Pressure"));
        assert!(links(&d, CsvStyle::International).contains("P1,Pipe,Düğüm-1,'=2+2,224.5,12,100,0,Open"));
    }

    #[test]
    fn european_style_keeps_columns_aligned() {
        let d = Dataset::epanet(&model(), None).unwrap();
        let text = nodes(&d, None, CsvStyle::European);
        assert_eq!(text.lines().nth(1), Some("Düğüm-1;Junction;100,5;200;12,25;-1,5;"));
    }
}
