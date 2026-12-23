//! GeoPackage 1.3 export: tables `nodes`, `links`, `subcatchments` and `annotations` in the
//! project's own coordinate system, plus `uyuflow_project` with units and simulation time.

use std::path::Path;

use rusqlite::types::Assign;
use rusqlite::{Connection, OpenFlags, ToSql, params, params_from_iter};

use super::dataset::{Dataset, Engine, Table};
use super::fields::Value;
use super::{GisError, Result};
use crate::geo::crs::Crs;
use crate::geometry::{BBox, Point2, polygon_signed_area};

/// "GPKG" in ASCII.
pub(super) const APPLICATION_ID: i32 = 0x4750_4B47;
const VERSION: i32 = 10_300;
/// Id and organisation of grids that have no EPSG code.
const CUSTOM_SRS: i64 = 100_000;
pub(super) const CUSTOM_ORG: &str = "UYUFLOW";
pub(super) const PROJECT_TABLE: &str = "uyuflow_project";

const SCHEMA: &str = "
CREATE TABLE gpkg_spatial_ref_sys (srs_name TEXT NOT NULL, srs_id INTEGER NOT NULL PRIMARY KEY,
  organization TEXT NOT NULL, organization_coordsys_id INTEGER NOT NULL, definition TEXT NOT NULL, description TEXT);
CREATE TABLE gpkg_contents (table_name TEXT NOT NULL PRIMARY KEY, data_type TEXT NOT NULL, identifier TEXT UNIQUE,
  description TEXT DEFAULT '', last_change DATETIME NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
  min_x DOUBLE, min_y DOUBLE, max_x DOUBLE, max_y DOUBLE, srs_id INTEGER,
  CONSTRAINT fk_gc_r_srs_id FOREIGN KEY (srs_id) REFERENCES gpkg_spatial_ref_sys(srs_id));
CREATE TABLE gpkg_geometry_columns (table_name TEXT NOT NULL, column_name TEXT NOT NULL,
  geometry_type_name TEXT NOT NULL, srs_id INTEGER NOT NULL, z TINYINT NOT NULL, m TINYINT NOT NULL,
  CONSTRAINT pk_geom_cols PRIMARY KEY (table_name, column_name), CONSTRAINT uk_gc_table_name UNIQUE (table_name),
  CONSTRAINT fk_gc_tn FOREIGN KEY (table_name) REFERENCES gpkg_contents(table_name),
  CONSTRAINT fk_gc_srs FOREIGN KEY (srs_id) REFERENCES gpkg_spatial_ref_sys (srs_id));
CREATE TABLE uyuflow_project (fid INTEGER PRIMARY KEY AUTOINCREMENT NOT NULL, key TEXT NOT NULL, value TEXT);
INSERT INTO gpkg_spatial_ref_sys VALUES
  ('Undefined Cartesian SRS', -1, 'NONE', -1, 'undefined', 'undefined Cartesian coordinate reference system'),
  ('Undefined geographic SRS', 0, 'NONE', 0, 'undefined', 'undefined geographic coordinate reference system');
";

pub(super) fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

impl ToSql for Value {
    fn to_sql(&self, a: Assign) -> rusqlite::Result<()> {
        match self {
            Self::Null => a.assign_null(),
            Self::Num(v) => v.to_sql(a),
            Self::Text(s) => s.to_sql(a),
        }
    }
}

/// OGC WKT 1 definition of a system.
fn wkt(crs: &Crs) -> String {
    const UNIT: &str = "PRIMEM[\"Greenwich\",0,AUTHORITY[\"EPSG\",\"8901\"]],\
        UNIT[\"degree\",0.0174532925199433,AUTHORITY[\"EPSG\",\"9122\"]]";
    let wgs84 = format!(
        "GEOGCS[\"WGS 84\",DATUM[\"WGS_1984\",SPHEROID[\"WGS 84\",6378137,298.257223563,AUTHORITY[\"EPSG\",\"7030\"]],\
         AUTHORITY[\"EPSG\",\"6326\"]],{UNIT},AUTHORITY[\"EPSG\",\"4326\"]]"
    );
    let turef = format!(
        "GEOGCS[\"TUREF\",DATUM[\"Turkish_National_Reference_Frame\",SPHEROID[\"GRS 1980\",6378137,298.257222101,\
         AUTHORITY[\"EPSG\",\"7019\"]],AUTHORITY[\"EPSG\",\"1057\"]],{UNIT},AUTHORITY[\"EPSG\",\"5252\"]]"
    );
    let authority = crs.epsg().map_or(String::new(), |c| format!(",AUTHORITY[\"EPSG\",\"{c}\"]"));
    let tm = |name: &str, base: &str, cm: f64, k: f64, fe: f64, north: f64| {
        format!(
            "PROJCS[\"{}\",{base},PROJECTION[\"Transverse_Mercator\"],PARAMETER[\"latitude_of_origin\",0],\
             PARAMETER[\"central_meridian\",{cm}],PARAMETER[\"scale_factor\",{k}],PARAMETER[\"false_easting\",{fe}],\
             PARAMETER[\"false_northing\",{north}],UNIT[\"metre\",1,AUTHORITY[\"EPSG\",\"9001\"]]{authority}]",
            name.replace('"', "'")
        )
    };
    match crs {
        Crs::Wgs84 | Crs::Local { .. } => wgs84,
        Crs::Utm { zone, north } => {
            let name = format!("WGS 84 / UTM zone {zone}{}", if *north { 'N' } else { 'S' });
            tm(
                &name,
                &wgs84,
                f64::from(*zone) * 6.0 - 183.0,
                0.9996,
                500_000.0,
                if *north { 0.0 } else { 10_000_000.0 },
            )
        }
        Crs::TransverseMercator { name, central_meridian, scale, false_easting, false_northing } => {
            let base = if crs.epsg().is_some() { &turef } else { &wgs84 };
            tm(name, base, *central_meridian, *scale, *false_easting, *false_northing)
        }
        Crs::WebMercator => format!(
            "PROJCS[\"WGS 84 / Pseudo-Mercator\",{wgs84},PROJECTION[\"Mercator_1SP\"],PARAMETER[\"central_meridian\",0],\
             PARAMETER[\"scale_factor\",1],PARAMETER[\"false_easting\",0],PARAMETER[\"false_northing\",0],\
             UNIT[\"metre\",1,AUTHORITY[\"EPSG\",\"9001\"]],EXTENSION[\"PROJ4\",\"+proj=merc +a=6378137 +b=6378137 +lat_ts=0 \
             +lon_0=0 +x_0=0 +y_0=0 +k=1 +units=m +nadgrids=@null +wktext +no_defs\"]{authority}]"
        ),
    }
}

/// GeoPackage geometry blob: `GP` header with an XY envelope, then little-endian WKB.
fn geometry(points: &[Point2], area: bool, srs: i32) -> Vec<u8> {
    let mut ring;
    let mut points = points;
    if area {
        ring = points.to_vec();
        if polygon_signed_area(&ring) < 0.0 {
            ring.reverse();
        }
        ring.push(ring[0]);
        points = &ring;
    }
    let b = BBox::from_points(points.iter().copied()).unwrap_or(BBox::new(0.0, 0.0, 0.0, 0.0));
    let mut out = Vec::with_capacity(60 + points.len() * 16);
    out.extend_from_slice(b"GP");
    // Version 0; flags: little-endian header, envelope type 1.
    out.extend_from_slice(&[0, 0b0000_0011]);
    out.extend_from_slice(&srs.to_le_bytes());
    for v in [b.min_x, b.max_x, b.min_y, b.max_y] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.push(1);
    let kind: u32 = if area {
        3
    } else if points.len() == 1 {
        1
    } else {
        2
    };
    out.extend_from_slice(&kind.to_le_bytes());
    if area {
        out.extend_from_slice(&1u32.to_le_bytes());
    }
    if kind != 1 {
        out.extend_from_slice(&(points.len() as u32).to_le_bytes());
    }
    for p in points {
        out.extend_from_slice(&p.x.to_le_bytes());
        out.extend_from_slice(&p.y.to_le_bytes());
    }
    out
}

fn write_table(
    db: &Connection,
    name: &str,
    title: &str,
    t: &Table,
    srs: i64,
    place: &dyn Fn(Point2) -> Point2,
) -> Result<()> {
    let area = name == "subcatchments";
    let kind = if area {
        "POLYGON"
    } else if name == "links" {
        "LINESTRING"
    } else {
        "POINT"
    };
    let columns: String =
        t.columns.iter().map(|c| format!(", {} {}", quoted(c.key), if c.text { "TEXT" } else { "DOUBLE" })).collect();
    let table = quoted(name);
    db.execute_batch(&format!(
        "CREATE TABLE {table} (fid INTEGER PRIMARY KEY AUTOINCREMENT NOT NULL, geom {kind}, id TEXT NOT NULL, kind TEXT NOT NULL{columns});"
    ))?;
    let rows: Vec<Vec<Point2>> = t.rows.iter().map(|r| r.points.iter().map(|p| place(*p)).collect()).collect();
    let b = BBox::from_points(rows.iter().flatten().copied());
    db.execute(
        "INSERT INTO gpkg_contents (table_name, data_type, identifier, description, min_x, min_y, max_x, max_y, srs_id) \
         VALUES (?1, 'features', ?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![name, title, b.map(|b| b.min_x), b.map(|b| b.min_y), b.map(|b| b.max_x), b.map(|b| b.max_y), srs],
    )?;
    db.execute("INSERT INTO gpkg_geometry_columns VALUES (?1, 'geom', ?2, ?3, 0, 0)", params![name, kind, srs])?;
    let marks = vec!["?"; t.columns.len() + 3].join(",");
    let names: String = t.columns.iter().map(|c| format!(", {}", quoted(c.key))).collect();
    let mut insert = db.prepare(&format!("INSERT INTO {table} (geom, id, kind{names}) VALUES ({marks})"))?;
    for (r, points) in t.rows.iter().zip(&rows) {
        let blob = geometry(points, area, srs as i32);
        let head: [&dyn ToSql; 3] = [&blob, &r.id, &r.kind];
        insert.execute(params_from_iter(head.into_iter().chain(r.values.iter().map(|v| v as &dyn ToSql))))?;
    }
    Ok(())
}

/// Writes the file next to its destination and renames it, so an existing file is replaced only by
/// a complete one.
///
/// Without a coordinate system the layers are marked "undefined Cartesian"; local coordinates tied
/// to a geographic point are written as longitude and latitude.
pub fn write(d: &Dataset, crs: Option<&Crs>, path: &Path) -> Result<()> {
    if let Some(c) = crs {
        d.check_crs(c)?;
    }
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    // A journal beside the old file belongs to a program that has it open; it would be applied to the new file.
    let mut wal = path.as_os_str().to_owned();
    wal.push("-wal");
    if std::fs::metadata(&wal).is_ok_and(|m| m.len() > 0) {
        return Err(GisError::Io(std::io::Error::other(format!(
            "{} is open in another program. Close it there, or choose another file name.",
            path.display()
        ))));
    }
    let tmp = tempfile::Builder::new().prefix(".uyuflow-").suffix(".gpkg").tempfile_in(dir)?.into_temp_path();
    let mut db =
        Connection::open_with_flags(&tmp, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    // The file is private until it is renamed, so no rollback journal is needed.
    db.pragma_update(None, "journal_mode", "OFF")?;
    db.pragma_update(None, "application_id", APPLICATION_ID)?;
    db.pragma_update(None, "user_version", VERSION)?;
    let tx = db.transaction()?;
    tx.execute_batch(SCHEMA)?;

    let geographic = matches!(crs, Some(Crs::Local { .. }));
    let stored = if geographic { Some(&Crs::Wgs84) } else { crs };
    let add_srs = |c: &Crs| -> Result<i64> {
        let id = c.epsg().map_or(CUSTOM_SRS, i64::from);
        let org = if c.epsg().is_some() { "EPSG" } else { CUSTOM_ORG };
        tx.execute(
            "INSERT OR IGNORE INTO gpkg_spatial_ref_sys VALUES (?1, ?2, ?3, ?2, ?4, NULL)",
            params![c.display_name(), id, org, wkt(c)],
        )?;
        Ok(id)
    };
    add_srs(&Crs::Wgs84)?;
    let srs = stored.map_or(Ok(-1), add_srs)?;
    let place = |p: Point2| match crs {
        Some(c) if geographic => {
            let g = c.to_geo(p);
            Point2::new(g.lon, g.lat)
        }
        _ => p,
    };
    write_table(&tx, "nodes", "Network nodes", &d.nodes, srs, &place)?;
    write_table(&tx, "links", "Network links", &d.links, srs, &place)?;
    if !d.areas.rows.is_empty() {
        write_table(&tx, "subcatchments", "Subcatchments", &d.areas, srs, &place)?;
    }
    if !d.annotations.rows.is_empty() {
        write_table(&tx, "annotations", "Map labels and rain gages", &d.annotations, srs, &place)?;
    }

    let u = &d.units;
    let mut facts: Vec<(String, String)> = vec![
        ("engine".into(), if d.engine == Engine::Epanet { "EPANET" } else { "SWMM" }.into()),
        ("title".into(), d.title.clone()),
        ("flow_units".into(), u.flow.as_str().into()),
        ("pressure_units".into(), u.pressure.as_str().into()),
    ];
    facts.extend(u.headloss.map(|h| ("headloss".into(), h.as_str().into())));
    if let Some(c) = stored {
        facts.push(("crs".into(), serde_json::to_string(c).map_err(std::io::Error::other)?));
    }
    facts.extend(d.time_label.clone().map(|t| ("result_time".into(), t)));
    for (name, t) in [("nodes", &d.nodes), ("links", &d.links), ("subcatchments", &d.areas)] {
        facts.extend(
            t.columns.iter().filter(|c| !c.unit.is_empty()).map(|c| (format!("unit:{name}.{}", c.key), c.unit.clone())),
        );
    }
    tx.execute(
        "INSERT INTO gpkg_contents (table_name, data_type, identifier, description) VALUES (?1, 'attributes', ?1, 'Units and origin of the data')",
        [PROJECT_TABLE],
    )?;
    for (k, v) in &facts {
        tx.execute("INSERT INTO uyuflow_project (key, value) VALUES (?1, ?2)", params![k, v])?;
    }
    tx.commit()?;
    db.close().map_err(|(_, e)| e)?;
    std::fs::OpenOptions::new().write(true).open(&tmp)?.sync_all()?;
    tmp.persist(path).map_err(|e| {
        GisError::Io(std::io::Error::new(
            e.error.kind(),
            format!("{} could not be replaced ({}). Close it in other programs.", path.display(), e.error),
        ))
    })
}
