//! GeoJSON (RFC 7946): longitude / latitude on WGS 84, counter-clockwise outer rings, no `crs` member.

use std::path::Path;

use serde_json::{Map, Value as Json, json};

use super::Result;
use super::dataset::Dataset;
use super::fields::Value;
use crate::geo::crs::Crs;
use crate::geometry::{Point2, polygon_signed_area};
use crate::util::write_atomic;

/// `unit_headloss` → `unitHeadloss`.
fn camel(key: &str) -> String {
    let mut out = String::with_capacity(key.len());
    let mut upper = false;
    for c in key.chars() {
        match c {
            '_' => upper = true,
            c if upper => {
                out.extend(c.to_uppercase());
                upper = false;
            }
            c => out.push(c),
        }
    }
    out
}

pub fn to_geojson(d: &Dataset, crs: &Crs) -> Result<String> {
    d.check_crs(crs)?;
    // 1e-8 degrees is about a millimetre; more digits only inflate the file.
    let round = |v: f64| (v * 1e8).round() / 1e8;
    let position = |p: &Point2| {
        let g = crs.to_geo(*p);
        [round(g.lon), round(g.lat)]
    };
    let mut features = Vec::new();
    for t in d.tables() {
        let keys: Vec<String> = t.columns.iter().map(|c| camel(c.key)).collect();
        for r in &t.rows {
            let mut line: Vec<[f64; 2]> = r.points.iter().map(position).collect();
            let geometry = if r.kind == "Subcatchment" {
                let ring: Vec<Point2> = line.iter().map(|[x, y]| Point2::new(*x, *y)).collect();
                if polygon_signed_area(&ring) < 0.0 {
                    line.reverse();
                }
                line.push(line[0]);
                json!({ "type": "Polygon", "coordinates": [line] })
            } else if line.len() >= 2 {
                json!({ "type": "LineString", "coordinates": line })
            } else {
                json!({ "type": "Point", "coordinates": line[0] })
            };
            let mut p = Map::new();
            p.insert("id".into(), r.id.clone().into());
            p.insert("type".into(), r.kind.into());
            for (k, v) in keys.iter().zip(&r.values) {
                let v = match v {
                    Value::Null => continue,
                    Value::Num(v) => json!(v),
                    Value::Text(s) => json!(s),
                };
                p.insert(k.clone(), v);
            }
            features.push(json!({ "type": "Feature", "geometry": geometry, "properties": Json::Object(p) }));
        }
    }
    let mut root = json!({ "type": "FeatureCollection", "features": features });
    // Foreign members are allowed and tell the reader which units the numbers have.
    root["flowUnits"] = json!(d.units.flow.as_str());
    if let Some(t) = &d.time_label {
        root["resultTime"] = json!(t);
    }
    Ok(serde_json::to_string(&root).map_err(std::io::Error::other)?)
}

pub fn write(d: &Dataset, crs: &Crs, path: &Path) -> Result<()> {
    Ok(write_atomic(path, to_geojson(d, crs)?.as_bytes())?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geo::crs::GeoCoord;
    use crate::swmm::SwmmEngine;
    use crate::swmm::model::{InfiltrationMethod, Subcatchment, SwmmModel};

    #[test]
    fn swmm_features_follow_rfc_7946() {
        let crs = Crs::Utm { zone: 36, north: true };
        let mut m = SwmmModel::sample_gravity_sewer();
        let o = crs.from_geo(GeoCoord::new(39.92, 32.85));
        for j in &mut m.junctions {
            (j.x, j.y) = (j.x + o.x, j.y + o.y);
        }
        (m.outfalls[0].x, m.outfalls[0].y) = (o.x + 360.0, o.y + 200.0);
        m.junctions[0].id = "Çankaya_\\1".into();
        m.conduits[0].from = "Çankaya_\\1".into();
        let mut s = Subcatchment::new("S1", true, InfiltrationMethod::Horton);
        // Clockwise on purpose.
        s.polygon =
            [(0.0, 0.0), (0.0, 100.0), (100.0, 100.0), (100.0, 0.0)].map(|(x, y)| Point2::new(o.x + x, o.y + y)).into();
        (s.rain_gage, s.outlet) = (m.ensure_rain_gage(), "MH-2".into());
        m.subcatchments.push(s);
        let r = SwmmEngine::run(&m).unwrap();
        let d = Dataset::swmm(&m, Some((&r, r.periods() - 1))).unwrap();
        let v: Json = serde_json::from_str(&to_geojson(&d, &crs).unwrap()).unwrap();
        let f = v["features"].as_array().unwrap();
        assert_eq!(f.len(), 1 + 3 + 4 + m.rain_gages.iter().filter(|g| g.position.is_some()).count());
        assert!(v.get("crs").is_none());
        let ring: Vec<Point2> = f[0]["geometry"]["coordinates"][0]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| Point2::new(p[0].as_f64().unwrap(), p[1].as_f64().unwrap()))
            .collect();
        assert_eq!((ring.len(), ring[0]), (5, ring[4]));
        assert!(polygon_signed_area(&ring) > 0.0);
        let mh = f.iter().find(|f| f["properties"]["id"] == "Çankaya_\\1").unwrap();
        assert_eq!(mh["properties"]["type"], "Manhole");
        assert_eq!(mh["properties"]["invertElev"], 105.0);
        assert!(mh["properties"]["depth"].as_f64().unwrap() > 0.0);
        let (lon, lat) =
            (mh["geometry"]["coordinates"][0].as_f64().unwrap(), mh["geometry"]["coordinates"][1].as_f64().unwrap());
        assert!((lon - 32.85).abs() < 0.01 && (lat - 39.92).abs() < 0.01, "{lon} {lat}");
    }

    #[test]
    fn schematic_coordinates_are_refused_as_degrees() {
        let d = Dataset::swmm(&SwmmModel::sample_gravity_sewer(), None).unwrap();
        assert!(matches!(to_geojson(&d, &Crs::Wgs84), Err(super::super::GisError::CrsMismatch(_))));
    }
}
