//! Finds a place on Earth by name (Nominatim, OpenStreetMap data) or by typed coordinates.

use std::time::Duration;

use serde::Deserialize;

use super::crs::GeoCoord;
use super::http::{Http, HttpError, Reject, Request, RetryPolicy};
use crate::cancel::Job;

#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub name: String,
    pub at: GeoCoord,
    /// South-west and north-east corner.
    pub extent: Option<(GeoCoord, GeoCoord)>,
}

const RETRY: RetryPolicy = RetryPolicy {
    attempts: 2,
    delay: Duration::from_secs(2),
    rate_limit_delay: Duration::from_secs(5),
    max_wait: Duration::from_secs(20),
};

/// `39.92, 32.85` or `39.92 32.85`: latitude first, as map sites write it.
pub fn parse_coordinates(text: &str) -> Option<GeoCoord> {
    let parts: Vec<&str> = text.split([',', ';', ' ', '\t']).filter(|t| !t.is_empty()).collect();
    let [lat, lon] = parts[..] else { return None };
    let number = |t: &str| t.trim_end_matches('°').parse::<f64>().ok();
    Some(GeoCoord::new(number(lat)?, number(lon)?)).filter(|g| g.is_valid())
}

/// Best matches first. Coordinates are recognised without asking the server.
pub fn search(http: &Http, text: &str, job: &Job) -> Result<Vec<Place>, HttpError> {
    let text = text.trim();
    if let Some(at) = parse_coordinates(text) {
        return Ok(vec![Place { name: format!("{:.5}, {:.5}", at.lat, at.lon), at, extent: None }]);
    }
    let mut r = Request::new("https://nominatim.openstreetmap.org/search", Duration::from_secs(15));
    r.query = vec![("format", "jsonv2".into()), ("limit", "8".into()), ("q", text.into())];
    http.call(&r, RETRY, job, |body| parse(body).map_err(|e| Reject::Fatal(format!("the answer cannot be read ({e})"))))
}

#[derive(Deserialize)]
struct Hit {
    lat: String,
    lon: String,
    display_name: String,
    /// South, north, west, east.
    #[serde(default)]
    boundingbox: Vec<String>,
}

fn parse(body: &str) -> serde_json::Result<Vec<Place>> {
    let hits: Vec<Hit> = serde_json::from_str(body)?;
    let geo = |lat: &str, lon: &str| Some(GeoCoord::new(lat.parse().ok()?, lon.parse().ok()?)).filter(|g| g.is_valid());
    Ok(hits
        .into_iter()
        .filter_map(|h| {
            let extent = match &h.boundingbox[..] {
                [s, n, w, e] => geo(s, w).zip(geo(n, e)),
                _ => None,
            };
            Some(Place { at: geo(&h.lat, &h.lon)?, name: h.display_name, extent })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::super::http::tests::ok;
    use super::*;

    #[test]
    fn coordinates_are_recognised() {
        assert_eq!(parse_coordinates(" 39.92, 32.85"), Some(GeoCoord::new(39.92, 32.85)));
        assert_eq!(parse_coordinates("-33.9° 18.4°"), Some(GeoCoord::new(-33.9, 18.4)));
        for t in ["Ankara", "39.92", "95 10", "1, 2, 3", ""] {
            assert_eq!(parse_coordinates(t), None, "{t}");
        }
    }

    #[test]
    fn answers_are_read() {
        let body = r#"[{"lat":"39.9207","lon":"32.8541","display_name":"Çankaya, Ankara, Türkiye",
            "boundingbox":["39.6","40.0","32.6","33.0"]},{"lat":"x","lon":"1","display_name":"damaged"}]"#;
        let http = Http::with_transport(move |r| {
            assert_eq!(r.query[2], ("q", "Çankaya".to_owned()));
            ok(body)
        });
        let found = search(&http, " Çankaya ", &Job::default()).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].extent, Some((GeoCoord::new(39.6, 32.6), GeoCoord::new(40.0, 33.0))));
        let none = Http::with_transport(|_| panic!("coordinates need no server"));
        assert_eq!(search(&none, "40 30", &Job::default()).unwrap()[0].at, GeoCoord::new(40.0, 30.0));
        assert!(search(&Http::with_transport(|_| ok("<html>")), "x", &Job::default()).is_err());
    }
}
