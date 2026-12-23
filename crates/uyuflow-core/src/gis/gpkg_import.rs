//! GeoPackage import: [`scan`] lists layers, columns and coordinate systems for the dialog, then
//! [`import_epanet`] / [`import_swmm`] read the chosen layers.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags, OptionalExtension};

use super::build::{role_for, target_crs, to_epanet, to_swmm};
use super::fields::{Attrs, Field, Role, Shape, Units, Value, fold};
use super::gpkg::{CUSTOM_ORG, PROJECT_TABLE, quoted};
use super::topology::{RawArea, RawLink, RawNetwork, RawNode, Vertex};
use super::{BuildOptions, GisError, ImportReport, Imported, Placement, Result};
use crate::cancel::Job;
use crate::epanet::model::{EpanetModel, HeadlossFormula};
use crate::geo::crs::Crs;
use crate::geometry::Point2;
use crate::swmm::model::SwmmModel;
use crate::units::{FlowUnit, PressureUnit};

#[derive(Debug, Clone, PartialEq)]
pub struct GpkgColumn {
    pub name: String,
    /// What the column is used for; `None` = ignored.
    pub field: Option<Field>,
}

/// A feature table. Change `include`, `role`, `crs` and the column mapping before importing.
#[derive(Debug, Clone, PartialEq)]
pub struct GpkgLayer {
    pub table: String,
    pub title: String,
    pub geometry_column: String,
    /// As declared, e.g. `MULTILINESTRING`.
    pub geometry_type: String,
    pub count: usize,
    pub srs_name: String,
    /// `None` when the file does not define it or this application does not know it.
    pub crs: Option<Crs>,
    /// The layer says which system it uses, but it is not one this application knows.
    pub crs_unsupported: bool,
    pub columns: Vec<GpkgColumn>,
    /// Kind of the elements whose own type column says nothing; `None` = junction, pipe or subcatchment.
    pub role: Option<Role>,
    pub include: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GpkgScan {
    pub path: PathBuf,
    pub layers: Vec<GpkgLayer>,
    /// Attribute units, if the file states them; set it to override.
    pub units: Option<Units>,
}

fn open(path: &Path) -> Result<Connection> {
    let mut head = [0u8; 16];
    let mut f = std::fs::File::open(path)?;
    if f.metadata()?.len() == 0 {
        return Err(GisError::Empty("The file is empty.".into()));
    }
    if std::io::Read::read_exact(&mut f, &mut head).is_err() || &head != b"SQLite format 3\0" {
        return Err(GisError::Invalid("This is not a GeoPackage file.".into()));
    }
    Ok(Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?)
}

fn has_table(db: &Connection, name: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT count(*) FROM sqlite_master WHERE type IN ('table','view') AND name = ?1",
        [name],
        |r| r.get::<_, i64>(0),
    )? > 0)
}

pub fn scan(path: &Path) -> Result<GpkgScan> {
    let db = open(path)?;
    for t in ["gpkg_contents", "gpkg_geometry_columns", "gpkg_spatial_ref_sys"] {
        if !has_table(&db, t)? {
            return Err(GisError::Invalid(format!("This SQLite file is not a GeoPackage: the table {t} is missing.")));
        }
    }
    let facts: HashMap<String, String> = if has_table(&db, PROJECT_TABLE)? {
        let mut q = db.prepare(&format!("SELECT key, value FROM {PROJECT_TABLE} WHERE value IS NOT NULL"))?;
        q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
    } else {
        HashMap::new()
    };
    let units = facts.get("flow_units").and_then(|s| FlowUnit::parse(s)).map(|flow| Units {
        flow,
        pressure: facts
            .get("pressure_units")
            .and_then(|s| PressureUnit::parse(s))
            .unwrap_or(PressureUnit::default_for(flow)),
        headloss: facts.get("headloss").and_then(|s| HeadlossFormula::parse(s)),
    });

    type Head = (String, Option<String>, String, String, i64);
    let mut q = db.prepare(
        "SELECT c.table_name, c.identifier, g.column_name, g.geometry_type_name, g.srs_id FROM gpkg_contents c \
         JOIN gpkg_geometry_columns g ON g.table_name = c.table_name WHERE c.data_type = 'features' ORDER BY c.rowid",
    )?;
    let heads: Vec<Head> = q
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut layers = Vec::new();
    for (table, title, geometry_column, geometry_type, srs_id) in heads {
        // A layer listed in the contents whose table is gone is damage; the others are still usable.
        if !has_table(&db, &table)? {
            continue;
        }
        let count: i64 = db.query_row(&format!("SELECT count(*) FROM {}", quoted(&table)), [], |r| r.get(0))?;
        let srs: Option<(String, String, i64)> = db
            .query_row(
                "SELECT srs_name, organization, organization_coordsys_id FROM gpkg_spatial_ref_sys WHERE srs_id = ?1",
                [srs_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let (srs_name, org, code) = srs.unwrap_or((format!("SRS {srs_id}"), String::new(), srs_id));
        let crs = if org.eq_ignore_ascii_case("EPSG") {
            u32::try_from(code).ok().and_then(Crs::from_epsg)
        } else if org == CUSTOM_ORG {
            facts.get("crs").and_then(|s| serde_json::from_str(s).ok())
        } else {
            None
        };
        let mut names = db.prepare("SELECT name FROM pragma_table_info(?1)")?;
        let mut used = Vec::new();
        // Column names that are not UTF-8 are damage; those columns are left out.
        let mut columns: Vec<GpkgColumn> = names
            .query_map([&table], |r| r.get::<_, String>(0))?
            .flatten()
            .filter(|c| !c.eq_ignore_ascii_case(&geometry_column) && !c.eq_ignore_ascii_case("fid"))
            .map(|c| GpkgColumn { field: Field::from_column(&c), name: c })
            .collect();
        // Exact names claim their field before synonyms do, and each field is filled once.
        columns
            .iter()
            .filter(|c| c.field.is_some_and(|f| f.as_str().eq_ignore_ascii_case(&c.name)))
            .for_each(|c| used.extend(c.field));
        for c in &mut columns {
            if let Some(f) = c.field
                && !f.as_str().eq_ignore_ascii_case(&c.name)
            {
                if used.contains(&f) {
                    c.field = None;
                } else {
                    used.push(f);
                }
            }
        }
        let shape = declared_shape(&geometry_type);
        let role = match shape {
            Some(s) => Role::guess_shape(&table, s),
            None => Role::guess(&table),
        };
        layers.push(GpkgLayer {
            include: count > 0 && table != "annotations",
            title: title.unwrap_or_else(|| table.clone()),
            count: count.max(0) as usize,
            crs_unsupported: crs.is_none() && !matches!(srs_id, -1 | 0),
            table,
            geometry_column,
            geometry_type,
            srs_name,
            crs,
            columns,
            role,
        });
    }
    if layers.is_empty() {
        return Err(GisError::Empty("The GeoPackage contains no layers with points, lines or polygons.".into()));
    }
    Ok(GpkgScan { path: path.to_owned(), layers, units })
}

fn declared_shape(name: &str) -> Option<Shape> {
    match name.to_ascii_uppercase().trim_start_matches("MULTI") {
        "POINT" => Some(Shape::Point),
        "LINESTRING" => Some(Shape::Line),
        "POLYGON" => Some(Shape::Area),
        _ => None,
    }
}

enum Part {
    Point(Vertex),
    Line(Vec<Vertex>),
    /// Outer ring and number of holes.
    Area(Vec<Point2>, usize),
}

enum Decoded {
    Empty,
    /// Curves, surfaces and vendor extensions.
    Unsupported,
    Damaged,
}

struct Wkb<'a> {
    data: &'a [u8],
    little: bool,
}

impl Wkb<'_> {
    fn take<const N: usize>(&mut self) -> std::result::Result<[u8; N], Decoded> {
        let (head, tail) = self.data.split_first_chunk::<N>().ok_or(Decoded::Damaged)?;
        self.data = tail;
        Ok(*head)
    }

    fn u32(&mut self) -> std::result::Result<u32, Decoded> {
        let b = self.take()?;
        Ok(if self.little { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) })
    }

    fn f64(&mut self) -> std::result::Result<f64, Decoded> {
        let b = self.take()?;
        Ok(if self.little { f64::from_le_bytes(b) } else { f64::from_be_bytes(b) })
    }

    /// Element count, checked against the bytes that are left so a damaged count cannot allocate.
    fn count(&mut self, min_size: usize) -> std::result::Result<usize, Decoded> {
        let n = self.u32()? as usize;
        if n.checked_mul(min_size).is_some_and(|b| b <= self.data.len()) { Ok(n) } else { Err(Decoded::Damaged) }
    }

    fn vertex(&mut self, z: bool, m: bool) -> std::result::Result<Vertex, Decoded> {
        let p = Point2::new(self.f64()?, self.f64()?);
        let z = if z { Some(self.f64()?).filter(|z| z.is_finite()) } else { None };
        if m {
            self.f64()?;
        }
        Ok(Vertex { p, z })
    }

    fn line(&mut self, z: bool, m: bool) -> std::result::Result<Vec<Vertex>, Decoded> {
        let n = self.count(16 + 8 * (usize::from(z) + usize::from(m)))?;
        (0..n).map(|_| self.vertex(z, m)).collect()
    }

    fn geometry(&mut self, out: &mut Vec<Part>, depth: usize) -> std::result::Result<(), Decoded> {
        if depth > 8 {
            return Err(Decoded::Damaged);
        }
        self.little = match self.take::<1>()?[0] {
            0 => false,
            1 => true,
            _ => return Err(Decoded::Damaged),
        };
        let code = self.u32()?;
        // ISO adds 1000 / 2000 / 3000 for Z / M / ZM; EWKB sets the high bits.
        let (iso, kind) = ((code & 0x0FFF_FFFF) / 1000, (code & 0x0FFF_FFFF) % 1000);
        let (z, m) = (code & 0x8000_0000 != 0 || iso == 1 || iso == 3, code & 0x4000_0000 != 0 || iso >= 2);
        if code & 0x2000_0000 != 0 {
            self.u32()?;
        }
        match kind {
            1 => {
                let v = self.vertex(z, m)?;
                // An empty point is stored as NaN.
                if v.p.is_finite() {
                    out.push(Part::Point(v));
                }
            }
            2 => out.push(Part::Line(self.line(z, m)?)),
            3 => {
                let rings = self.count(4)?;
                let mut outer = Vec::new();
                for i in 0..rings {
                    let ring = self.line(z, m)?;
                    if i == 0 {
                        outer = ring.into_iter().map(|v| v.p).collect();
                    }
                }
                if rings > 0 {
                    out.push(Part::Area(outer, rings - 1));
                }
            }
            4..=7 => {
                for _ in 0..self.count(5)? {
                    self.geometry(out, depth + 1)?;
                }
            }
            _ => return Err(Decoded::Unsupported),
        }
        Ok(())
    }
}

/// Decodes a GeoPackage blob; plain WKB is accepted too.
fn decode(blob: &[u8]) -> std::result::Result<Vec<Part>, Decoded> {
    let mut body = blob;
    if let Some(rest) = blob.strip_prefix(b"GP") {
        let [_version, flags, _, _, _, _, ..] = *rest else { return Err(Decoded::Damaged) };
        if flags & 0b0010_0000 != 0 {
            return Err(Decoded::Unsupported);
        }
        if flags & 0b0001_0000 != 0 {
            return Err(Decoded::Empty);
        }
        let envelope = match (flags >> 1) & 7 {
            0 => 0,
            1 => 32,
            2 | 3 => 48,
            4 => 64,
            _ => return Err(Decoded::Damaged),
        };
        body = rest.get(6 + envelope..).ok_or(Decoded::Damaged)?;
    }
    let mut out = Vec::new();
    Wkb { data: body, little: true }.geometry(&mut out, 0)?;
    if out.is_empty() { Err(Decoded::Empty) } else { Ok(out) }
}

fn read_layers(s: &GpkgScan, target: Option<&Crs>, job: &Job) -> Result<(RawNetwork, ImportReport)> {
    let db = open(&s.path)?;
    let source = s.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut raw = RawNetwork { units: s.units, source, ..RawNetwork::default() };
    let mut rep = ImportReport::default();
    let total: usize = s.layers.iter().filter(|l| l.include).map(|l| l.count).sum();
    if total == 0 {
        return Err(GisError::Empty("Select at least one layer that contains features.".into()));
    }
    let mut done = 0;
    let mut holes = 0;
    for l in s.layers.iter().filter(|l| l.include) {
        match (&l.crs, target) {
            (None, Some(t)) if l.crs_unsupported => {
                return Err(GisError::CrsMismatch(format!(
                    "Layer \"{}\" uses {}, which is not supported. Reproject it in your GIS to {} and import again.",
                    l.table,
                    l.srs_name,
                    t.display_name()
                )));
            }
            (None, Some(_)) => {
                return Err(GisError::CrsRequired(format!(
                    "Layer \"{}\" does not say which coordinate system it uses. Choose it for the layer.",
                    l.table
                )));
            }
            (Some(c), None) => {
                return Err(GisError::CrsRequired(format!(
                    "Layer \"{}\" uses {}. Choose a coordinate system for the project.",
                    l.table,
                    c.display_name()
                )));
            }
            _ => {}
        }
        let place = |v: Vertex| match (&l.crs, target) {
            (Some(from), Some(to)) if from != to => {
                let g = from.to_geo(v.p);
                // Out-of-range positions turn into NaN and are counted as damage later.
                let p = if g.is_valid() { to.from_geo(g) } else { Point2::new(f64::NAN, f64::NAN) };
                Vertex { p, z: v.z }
            }
            _ => v,
        };
        let columns: Vec<&GpkgColumn> = l.columns.iter().filter(|c| c.field.is_some()).collect();
        let list: String = columns.iter().map(|c| format!(", {}", quoted(&c.name))).collect();
        let mut q = db.prepare(&format!("SELECT {}{list} FROM {}", quoted(&l.geometry_column), quoted(&l.table)))?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            if done % 1024 == 0 {
                if job.is_cancelled() {
                    return Err(GisError::Cancelled);
                }
                job.set_progress(0.5 * (done as f64 / total as f64).min(1.0));
            }
            done += 1;
            let parts = match r.get_ref(0)? {
                ValueRef::Blob(b) => decode(b),
                ValueRef::Null => Err(Decoded::Empty),
                _ => Err(Decoded::Damaged),
            };
            let parts = match parts {
                Ok(p) => p,
                Err(e) => {
                    rep.skip(
                        match e {
                            Decoded::Empty => "features without geometry",
                            Decoded::Unsupported => "curves and surfaces (convert them to lines in your GIS)",
                            Decoded::Damaged => "features with damaged geometry",
                        },
                        1,
                    );
                    continue;
                }
            };
            let mut attrs = Attrs::default();
            for (i, c) in columns.iter().enumerate() {
                let v = match r.get_ref(i + 1)? {
                    ValueRef::Integer(v) => Value::Num(v as f64),
                    ValueRef::Real(v) => Value::num(Some(v)),
                    ValueRef::Text(t) => Value::text(String::from_utf8_lossy(t)),
                    ValueRef::Null | ValueRef::Blob(_) => Value::Null,
                };
                if let Some(f) = c.field
                    && v != Value::Null
                {
                    attrs.0.insert(f, v);
                }
            }
            let kind = attrs.text(Field::Kind);
            if kind.as_deref().is_some_and(|k| matches!(fold(k).as_str(), "rain gage" | "label")) {
                rep.skip("map labels and rain gages", 1);
                continue;
            }
            if parts.len() > 1 {
                attrs.0.remove(&Field::Length);
            }
            let name = attrs.text(Field::Id).unwrap_or_default();
            let role = |shape| role_for(kind.as_deref().and_then(|k| Role::guess_shape(k, shape)).or(l.role), shape);
            for part in parts {
                let (name, attrs) = (name.clone(), attrs.clone());
                match part {
                    Part::Point(v) => {
                        let v = place(v);
                        raw.nodes.push(RawNode { role: Some(role(Shape::Point)), name, at: v.p, z: v.z, attrs });
                    }
                    Part::Line(path) => {
                        raw.links.push(RawLink {
                            role: Some(role(Shape::Line)),
                            name,
                            path: path.into_iter().map(place).collect(),
                            attrs,
                        });
                    }
                    Part::Area(ring, n) => {
                        holes += n;
                        raw.areas.push(RawArea {
                            name,
                            ring: ring.into_iter().map(|p| place(Vertex { p, z: None }).p).collect(),
                            attrs,
                        });
                    }
                }
            }
        }
    }
    rep.skip("holes in polygons", holes);
    // Files of this application also carry results, which are not input.
    if s.units.is_none() {
        let unused = s.layers.iter().filter(|l| l.include).flat_map(|l| &l.columns).filter(|c| c.field.is_none());
        rep.warn_unused(unused.map(|c| c.name.clone()).collect());
    }
    Ok((raw, rep))
}

/// Adds the selected layers to `base` (an existing project, or a new one with the wanted units).
/// Layers in other systems are transformed to `place`.
pub fn import_epanet(
    s: &GpkgScan,
    base: EpanetModel,
    place: &Placement,
    o: &BuildOptions,
    job: &Job,
) -> Result<Imported<EpanetModel>> {
    let crs = target_crs(&base.settings.crs, base.is_empty(), place)?;
    let (raw, rep) = read_layers(s, crs.as_ref(), job)?;
    to_epanet(raw, base, crs.as_ref(), o, job, rep)
}

/// See [`import_epanet`].
pub fn import_swmm(
    s: &GpkgScan,
    base: SwmmModel,
    place: &Placement,
    o: &BuildOptions,
    job: &Job,
) -> Result<Imported<SwmmModel>> {
    let crs = target_crs(&base.settings.crs, base.is_empty(), place)?;
    let (raw, rep) = read_layers(s, crs.as_ref(), job)?;
    to_swmm(raw, base, crs.as_ref(), o, job, rep)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::epanet::{EpanetEngine, inp};
    use crate::geo::crs::GeoCoord;
    use crate::gis::{Dataset, gpkg};
    use crate::swmm::SwmmEngine;
    use rusqlite::params;

    fn net1(crs: &Crs) -> EpanetModel {
        let mut m = inp::parse(include_str!("../../../../assets/samples/Net1.inp")).model;
        let o = crs.from_geo(GeoCoord::new(39.9, 32.8));
        m.junctions.iter_mut().for_each(|j| (j.x, j.y) = (j.x + o.x, j.y + o.y));
        m.tanks.iter_mut().for_each(|j| (j.x, j.y) = (j.x + o.x, j.y + o.y));
        m.reservoirs.iter_mut().for_each(|j| (j.x, j.y) = (j.x + o.x, j.y + o.y));
        m.settings.crs = Some(crs.clone());
        m
    }

    #[test]
    fn round_trip_in_the_project_grid() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Şebeke \"1\".gpkg".replace('"', "'"));
        let crs = Crs::turef(33);
        let mut m = net1(&crs);
        let bend = m.nodes().next().unwrap().pos.lerp(m.nodes().nth(1).unwrap().pos, 0.3);
        m.pipes[0].vertices = vec![bend];
        m.junctions[2].tag = "Bölge \"A\"; '1'".into();
        let r = EpanetEngine::run(&m).unwrap();
        std::fs::write(&path, "old contents").unwrap();
        gpkg::write(&Dataset::epanet(&m, Some((&r, 1))).unwrap(), Some(&crs), &path).unwrap();
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1, "no temporary files left");

        let db = Connection::open(&path).unwrap();
        let pragma = |n: &str| db.pragma_query_value(None, n, |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!((pragma("application_id"), pragma("user_version")), (0x4750_4B47, 10_300));
        assert_eq!(db.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0)).unwrap(), "ok");
        let ids: Vec<i64> = db
            .prepare("SELECT srs_id FROM gpkg_spatial_ref_sys ORDER BY srs_id")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(rusqlite::Result::unwrap)
            .collect();
        assert_eq!(ids, [-1, 0, 4326, 5255]);
        let (min_x, elevation): (f64, Option<f64>) = db.query_row(
            "SELECT (SELECT min_x FROM gpkg_contents WHERE table_name='nodes'), (SELECT elevation FROM nodes WHERE kind='Reservoir')",
            [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((min_x, elevation), (m.nodes().map(|n| n.pos.x).fold(f64::MAX, f64::min), None));
        db.close().unwrap();

        let s = scan(&path).unwrap();
        assert_eq!(
            (s.layers.len(), s.layers[0].count, s.layers[1].count),
            (2 + usize::from(!m.labels.is_empty()), 11, 13)
        );
        assert_eq!(s.layers[0].crs.as_ref(), Some(&crs));
        let mut base = EpanetModel::new_project(m.hydraulics.flow_units, m.hydraulics.headloss);
        base.curves = m.curves.clone();
        let back = import_epanet(&s, base, &Placement::Crs(crs), &BuildOptions::default(), &Job::default()).unwrap();
        let b = &back.model;
        for (x, y) in m.junctions.iter().zip(&b.junctions) {
            assert_eq!(
                (&x.id, x.x, x.y, x.elevation, x.base_demand(), &x.tag),
                (&y.id, y.x, y.y, y.elevation, y.base_demand(), &y.tag)
            );
        }
        for (x, y) in m.pipes.iter().zip(&b.pipes) {
            assert_eq!(
                (&x.id, &x.start, &x.end, x.length, x.diameter, x.roughness),
                (&y.id, &y.start, &y.end, y.length, y.diameter, y.roughness)
            );
            assert_eq!(x.vertices, y.vertices);
        }
        assert_eq!(
            (b.reservoirs[0].head, b.pumps[0].head_curve.as_str()),
            (m.reservoirs[0].head, m.pumps[0].head_curve.as_str())
        );
        assert!(back.report.warnings.is_empty(), "{:?}", back.report);
        EpanetEngine::run(b).unwrap();
    }

    /// Minimal file as other programs write it.
    fn foreign(path: &Path, srs: (i64, &str, i64), blobs: &[(Vec<u8>, &str, f64)]) {
        let db = Connection::open(path).unwrap();
        db.execute_batch(
            "CREATE TABLE gpkg_spatial_ref_sys (srs_name TEXT, srs_id INTEGER PRIMARY KEY, organization TEXT, organization_coordsys_id INTEGER, definition TEXT, description TEXT);
             CREATE TABLE gpkg_contents (table_name TEXT PRIMARY KEY, data_type TEXT, identifier TEXT, description TEXT, last_change TEXT, min_x, min_y, max_x, max_y, srs_id INTEGER);
             CREATE TABLE gpkg_geometry_columns (table_name TEXT, column_name TEXT, geometry_type_name TEXT, srs_id INTEGER, z, m);
             CREATE TABLE \"su \"\" hatları\" (fid INTEGER PRIMARY KEY, shape BLOB, Ad TEXT, DN REAL);
             INSERT INTO gpkg_contents (table_name, data_type) VALUES ('su \" hatları', 'features'), ('gone', 'features');",
        ).unwrap();
        db.execute("INSERT INTO gpkg_spatial_ref_sys VALUES ('x', ?1, ?2, ?3, '', '')", params![srs.0, srs.1, srs.2])
            .unwrap();
        db.execute("INSERT INTO gpkg_geometry_columns VALUES ('su \" hatları', 'shape', 'GEOMETRY', ?1, 2, 2), ('gone','g','POINT',0,0,0)", [srs.0]).unwrap();
        for (b, name, dn) in blobs {
            db.execute("INSERT INTO \"su \"\" hatları\" (shape, Ad, DN) VALUES (?1, ?2, ?3)", params![b, name, dn])
                .unwrap();
        }
    }

    fn gp(wkb: &[u8]) -> Vec<u8> {
        [b"GP\0\x01\0\0\0\0", wkb].concat()
    }

    fn be_line(kind: u32, points: &[[f64; 3]]) -> Vec<u8> {
        let mut b = vec![0u8];
        b.extend(kind.to_be_bytes());
        b.extend((points.len() as u32).to_be_bytes());
        points.iter().flatten().for_each(|v| b.extend(v.to_be_bytes()));
        b
    }

    #[test]
    fn foreign_multi_z_geometry_is_read_and_damage_is_counted() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.gpkg");
        // MultiLineString Z (1005), big endian, with two parts; then EWKB with SRID and Z flags.
        let mut multi = vec![0u8];
        multi.extend(1005u32.to_be_bytes());
        multi.extend(2u32.to_be_bytes());
        multi.extend(be_line(1002, &[[500_000.0, 4_400_000.0, 80.0], [500_100.0, 4_400_000.0, 75.0]]));
        multi.extend(be_line(1002, &[[500_100.0, 4_400_000.0, 75.0], [500_100.0, 4_400_050.0, 70.0]]));
        let mut ewkb = vec![0u8];
        ewkb.extend((2u32 | 0x8000_0000 | 0x2000_0000).to_be_bytes());
        ewkb.extend(5255u32.to_be_bytes());
        ewkb.extend(2u32.to_be_bytes());
        [500_100.0, 4_400_050.0, 70.0, 500_200.0, 4_400_050.0, 65.0f64]
            .iter()
            .for_each(|v| ewkb.extend(v.to_be_bytes()));
        let mut lying = vec![1u8, 2, 0, 0, 0];
        lying.extend(u32::MAX.to_le_bytes());
        let curve = [vec![1u8], 8u32.to_le_bytes().to_vec(), vec![0; 40]].concat();
        let whole = gp(&multi);
        foreign(
            &path,
            (5255, "epsg", 5255),
            &[
                (whole.clone(), "Hat", 200.0),
                (gp(&ewkb), "Son", 110.0),
                (gp(&lying), "x", 1.0),
                (gp(&curve), "y", 1.0),
                (whole[..40].to_vec(), "z", 1.0),
                (Vec::new(), "w", 1.0),
                (b"GP\0\x11\0\0\0\0".to_vec(), "e", 1.0),
            ],
        );
        let s = scan(&path).unwrap();
        assert_eq!(s.layers.len(), 1);
        assert_eq!(
            s.layers[0].columns.iter().map(|c| c.field).collect::<Vec<_>>(),
            [Some(Field::Id), Some(Field::Diameter)]
        );
        let base = EpanetModel::new_project(FlowUnit::Lps, HeadlossFormula::HazenWilliams);
        let r =
            import_epanet(&s, base.clone(), &Placement::Crs(Crs::turef(33)), &BuildOptions::default(), &Job::default())
                .unwrap();
        assert_eq!(
            r.model.pipes.iter().map(|p| (p.id.as_str(), p.length, p.diameter)).collect::<Vec<_>>(),
            [("Hat", 100.0, 200.0), ("Hat_2", 50.0, 200.0), ("Son", 100.0, 110.0)]
        );
        assert_eq!(r.model.junctions.iter().map(|j| j.elevation).collect::<Vec<_>>(), [80.0, 75.0, 70.0, 65.0]);
        assert_eq!(r.report.skipped["features with damaged geometry"], 3);
        assert_eq!(r.report.skipped_total(), 5);
        // Into a project with another grid the coordinates are transformed, lengths stay true.
        let mut utm = base;
        utm.settings.crs = Some(Crs::Utm { zone: 36, north: true });
        let r = import_epanet(
            &s,
            utm,
            &Placement::Crs(Crs::Utm { zone: 36, north: true }),
            &BuildOptions::default(),
            &Job::default(),
        )
        .unwrap();
        assert!((r.model.pipes[0].length - 99.96).abs() < 0.02, "{}", r.model.pipes[0].length);
    }

    #[test]
    fn unknown_systems_are_asked_for() {
        let dir = tempfile::tempdir().unwrap();
        let line = gp(&be_line(1002, &[[0.0, 0.0, 0.0], [100.0, 0.0, 0.0]]));
        let new = || SwmmModel::new_project(crate::swmm::model::SwmmFlowUnit::Lps);
        let (o, job) = (BuildOptions::default(), Job::default());
        let wanted = Placement::Crs(Crs::turef(30));

        let a = dir.path().join("a.gpkg");
        foreign(&a, (-1, "NONE", -1), &[(line.clone(), "a", 0.3)]);
        let s = scan(&a).unwrap();
        assert!(matches!(import_swmm(&s, new(), &wanted, &o, &job), Err(GisError::CrsRequired(_))));
        assert_eq!(import_swmm(&s, new(), &Placement::Local, &o, &job).unwrap().model.conduits[0].length, 100.0);

        let b = dir.path().join("b.gpkg");
        foreign(&b, (5636, "EPSG", 5636), &[(line, "a", 0.3)]);
        let e = import_swmm(&scan(&b).unwrap(), new(), &wanted, &o, &job).unwrap_err();
        assert!(matches!(e, GisError::CrsMismatch(_)), "{e}");
    }

    #[test]
    fn files_that_are_no_geopackage() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.gpkg");
        for (bytes, empty) in
            [(&b""[..], true), (b"SQLite", false), (b"SQLite format 3\0garbage", false), (b"<kml/>, but longer", false)]
        {
            std::fs::write(&path, bytes).unwrap();
            let e = scan(&path).unwrap_err();
            assert_eq!(matches!(e, GisError::Empty(_)), empty, "{e}");
        }
        std::fs::remove_file(&path).unwrap();
        Connection::open(&path).unwrap().execute_batch("CREATE TABLE t (a)").unwrap();
        assert!(matches!(scan(&path), Err(GisError::Invalid(_))));
        assert!(matches!(scan(&dir.path().join("missing")), Err(GisError::Io(_))));
    }

    #[test]
    fn swmm_showcase_survives_with_custom_grid() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.gpkg");
        let mut m = crate::swmm::inp::parse(include_str!("../../../../assets/samples/uyuflow_SWMM_Showcase.inp")).model;
        let crs = Crs::TransverseMercator {
            name: "ED50 benzeri".into(),
            central_meridian: 28.5,
            scale: 0.9999,
            false_easting: 400_000.0,
            false_northing: 10.0,
        };
        let o = crs.from_geo(GeoCoord::new(41.0, 28.6));
        let c = m.nodes().next().unwrap().pos;
        let shift = |x: &mut f64, y: &mut f64| (*x, *y) = (*x - c.x + o.x, *y - c.y + o.y);
        m.junctions.iter_mut().for_each(|j| shift(&mut j.x, &mut j.y));
        m.outfalls.iter_mut().for_each(|j| shift(&mut j.x, &mut j.y));
        m.storages.iter_mut().for_each(|j| shift(&mut j.x, &mut j.y));
        m.dividers.iter_mut().for_each(|j| shift(&mut j.x, &mut j.y));
        let shift_all = |v: &mut Vec<Point2>| v.iter_mut().for_each(|p| shift(&mut p.x, &mut p.y));
        m.conduits.iter_mut().for_each(|l| shift_all(&mut l.vertices));
        m.subcatchments.iter_mut().for_each(|s| shift_all(&mut s.polygon));
        m.rain_gages.iter_mut().for_each(|g| g.position = None);
        m.settings.crs = Some(crs.clone());
        let r = SwmmEngine::run(&m).unwrap();
        let d = Dataset::swmm(&m, Some((&r, r.periods() / 2))).unwrap();
        gpkg::write(&d, Some(&crs), &path).unwrap();
        let s = scan(&path).unwrap();
        assert_eq!(s.layers[0].crs.as_ref(), Some(&crs));
        let mut base = SwmmModel::new_project(m.options.flow_units);
        base.options = m.options.clone();
        base.curves = m.curves.clone();
        let b = import_swmm(&s, base, &Placement::Crs(crs), &BuildOptions::default(), &Job::default()).unwrap().model;
        assert_eq!(
            (b.junctions.len(), b.conduits.len(), b.subcatchments.len()),
            (m.junctions.len(), m.conduits.len(), m.subcatchments.len())
        );
        for (x, y) in m.conduits.iter().zip(&b.conduits) {
            assert_eq!((&x.id, &x.from, &x.to, x.length), (&y.id, &y.from, &y.to, y.length));
            let level =
                |m: &SwmmModel, id: &str, off| m.offset_elevation(m.nodes().find(|n| n.id == id).unwrap().invert, off);
            assert!((level(&m, &x.from, x.in_offset) - level(&b, &y.from, y.in_offset)).abs() < 1e-6, "{}", x.id);
        }
        for (x, y) in m.subcatchments.iter().zip(&b.subcatchments) {
            assert_eq!(
                (&x.id, &x.outlet, x.area, x.width, x.polygon.len()),
                (&y.id, &y.outlet, y.area, y.width, y.polygon.len())
            );
        }
    }
}
