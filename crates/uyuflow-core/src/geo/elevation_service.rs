//! Looks up ground elevations for named points from a web service or a local file.

use std::collections::HashMap;
use std::time::Duration;

use serde::Deserialize;

use super::crs::GeoCoord;
use super::dem::{Dem, DemError};
use super::elevation::{ElevationFetchFailure, ElevationOrigin, ElevationSource};
use super::elevation_cache::{CellKey, ElevationCache, cell_key};
use super::elevation_csv::ElevationCsv;
use super::http::{Http, HttpError, Reject, Request, RetryPolicy};
use super::map_settings::{ElevationProvider, MapSettings};
use crate::cancel::Job;
use crate::util::now_iso8601;

/// Points per request. Open-Meteo accepts at most 100; Google returns coarser data the more
/// points are asked for at once.
const BATCH: usize = 100;
const TIMEOUT: Duration = Duration::from_secs(20);
const RETRY: RetryPolicy = RetryPolicy {
    attempts: 4,
    delay: Duration::from_secs(1),
    // Open-Meteo's shortest quota is per minute.
    rate_limit_delay: Duration::from_secs(20),
    max_wait: Duration::from_secs(65),
};
const OPEN_METEO: &str = "open-meteo-glo90";
const GOOGLE: &str = "google-elevation";

/// A point to look up. `at` may be missing for files that list elevations by ID.
#[derive(Debug, Clone, PartialEq)]
pub struct NodeRequest {
    pub id: String,
    pub at: Option<GeoCoord>,
}

pub enum Provider {
    OpenMeteo,
    Google { key: String },
    Dem(Box<Dem>),
    Csv(Box<ElevationCsv>),
}

#[derive(Debug, thiserror::Error)]
pub enum ElevationError {
    #[error("Cancelled.")]
    Cancelled,
    #[error("Enter a Google Maps Platform key in the map settings, or choose another elevation source.")]
    NoKey,
    #[error("Open the terrain or survey file first.")]
    NoFile,
    #[error("No node was selected.")]
    NoNodes,
    #[error(transparent)]
    Http(HttpError),
    #[error(transparent)]
    Dem(DemError),
}

impl From<HttpError> for ElevationError {
    fn from(e: HttpError) -> Self {
        if e == HttpError::Cancelled { Self::Cancelled } else { Self::Http(e) }
    }
}

impl From<DemError> for ElevationError {
    fn from(e: DemError) -> Self {
        if matches!(e, DemError::Cancelled) { Self::Cancelled } else { Self::Dem(e) }
    }
}

impl Provider {
    /// The web service chosen in the settings. Files are opened by the caller.
    pub fn from_settings(s: &MapSettings) -> Result<Self, ElevationError> {
        match s.elevation_provider {
            ElevationProvider::OpenMeteo => Ok(Self::OpenMeteo),
            ElevationProvider::Google if s.google_key.trim().is_empty() => Err(ElevationError::NoKey),
            ElevationProvider::Google => Ok(Self::Google { key: s.google_key.trim().into() }),
            ElevationProvider::DemFile | ElevationProvider::CsvFile => Err(ElevationError::NoFile),
        }
    }

    pub fn source(&self) -> ElevationSource {
        match self {
            Self::OpenMeteo => ElevationSource {
                id: OPEN_METEO.into(),
                name: "Open-Meteo, Copernicus DEM GLO-90".into(),
                resolution_m: Some(90.0),
                vertical_reference: Some("EGM2008".into()),
                surface_model: Some(true),
            },
            // The service documents neither its vertical datum nor its kind of surface model, and
            // reports the resolution with each answer.
            Self::Google { .. } => ElevationSource {
                id: GOOGLE.into(),
                name: "Google Elevation API".into(),
                resolution_m: None,
                vertical_reference: None,
                surface_model: None,
            },
            Self::Dem(d) => d.source.clone(),
            Self::Csv(c) => c.source.clone(),
        }
    }

    /// Survey tables count as imported data and are protected from later fetches.
    pub fn origin(&self) -> ElevationOrigin {
        if matches!(self, Self::Csv(_)) { ElevationOrigin::Imported } else { ElevationOrigin::Fetched }
    }

    /// Whether every node needs a map position.
    pub fn uses_position(&self) -> bool {
        !matches!(self, Self::Csv(c) if !c.uses_position())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct FetchedPoint {
    pub id: String,
    pub at: Option<GeoCoord>,
    pub metres: f64,
    /// Exactly 0 m from a source that also reports 0 m for open water.
    pub maybe_water: bool,
}

/// Everything a fetch delivered. Nothing has been written to a model yet.
#[derive(Debug, Clone, PartialEq)]
pub struct Fetched {
    pub source: ElevationSource,
    pub origin: ElevationOrigin,
    pub points: Vec<FetchedPoint>,
    pub failures: Vec<ElevationFetchFailure>,
    /// Points answered without a new request.
    pub from_cache: usize,
    pub notes: Vec<String>,
    pub timestamp: String,
}

/// Rejects no-data markers and values no ground surface on Earth can have.
fn plausible(m: f64) -> Result<f64, String> {
    if !m.is_finite() {
        Err("the source has no value here".into())
    } else if !(-500.0..=9000.0).contains(&m) {
        Err(format!("{} m is not a ground elevation (no-data marker?)", crate::util::fmt_trim(m, 1)))
    } else {
        Ok(m)
    }
}

/// Elevations for all requests. Points without a result are listed in [`Fetched::failures`]; an
/// error is returned only when nothing at all could be read.
pub fn fetch(
    requests: &[NodeRequest],
    provider: &mut Provider,
    http: &Http,
    cache: &ElevationCache,
    job: &Job,
) -> Result<Fetched, ElevationError> {
    if requests.is_empty() {
        return Err(ElevationError::NoNodes);
    }
    let mut out = Fetched {
        source: provider.source(),
        origin: provider.origin(),
        points: Vec::with_capacity(requests.len()),
        failures: Vec::new(),
        from_cache: 0,
        notes: Vec::new(),
        timestamp: now_iso8601(),
    };
    let results = match provider {
        Provider::Dem(dem) => {
            out.notes.append(&mut dem.notes.clone());
            let located: Vec<(usize, GeoCoord)> =
                requests.iter().enumerate().filter_map(|(i, r)| Some((i, position(r).ok()?))).collect();
            let sampled = dem.sample_all(&located.iter().map(|l| l.1).collect::<Vec<_>>(), job)?;
            let mut results: Vec<Result<f64, String>> =
                requests.iter().map(|r| position(r).map(|_| f64::NAN)).collect();
            for ((i, _), v) in located.into_iter().zip(sampled) {
                results[i] = v.map_err(|e| e.to_string());
            }
            results
        }
        Provider::Csv(csv) => {
            out.notes.append(&mut csv.notes.clone());
            if !csv.skipped.is_empty() {
                out.notes.push(format!(
                    "Lines of the file that were not used: {}. First: {}",
                    csv.skipped.len(),
                    csv.skipped[0]
                ));
            }
            requests.iter().map(|r| csv.lookup(&r.id, r.at.filter(|p| p.is_valid()))).collect()
        }
        Provider::OpenMeteo | Provider::Google { .. } => fetch_web(requests, provider, http, cache, job, &mut out)?,
    };
    let zero_is_unclear = matches!(provider, Provider::OpenMeteo);
    for (r, v) in requests.iter().zip(results) {
        match v.and_then(plausible) {
            Ok(metres) => out.points.push(FetchedPoint {
                id: r.id.clone(),
                at: r.at,
                metres,
                maybe_water: zero_is_unclear && metres == 0.0,
            }),
            Err(reason) => out.failures.push(ElevationFetchFailure {
                node_id: r.id.clone(),
                reason,
                source_name: out.source.name.clone(),
                timestamp: out.timestamp.clone(),
            }),
        }
    }
    if !out.failures.is_empty() {
        out.notes.push(format!(
            "Points without an elevation from this source: {} of {}.",
            out.failures.len(),
            requests.len()
        ));
    }
    Ok(out)
}

fn position(r: &NodeRequest) -> Result<GeoCoord, String> {
    r.at.filter(|p| p.is_valid()).ok_or_else(|| "the node has no valid map position".into())
}

fn fetch_web(
    requests: &[NodeRequest],
    provider: &Provider,
    http: &Http,
    cache: &ElevationCache,
    job: &Job,
    out: &mut Fetched,
) -> Result<Vec<Result<f64, String>>, ElevationError> {
    let source = out.source.id.clone();
    // Several nodes may share a cell; each cell is asked for once.
    let mut wanted: Vec<(CellKey, GeoCoord)> = Vec::new();
    let mut answers: HashMap<CellKey, Result<f64, String>> = HashMap::new();
    for p in requests.iter().filter_map(|r| position(r).ok()) {
        let k = cell_key(p);
        if answers.contains_key(&k) {
            continue;
        }
        let cached = cache.get(&source, p);
        if cached.is_none() {
            wanted.push((k, GeoCoord::new(f64::from(k.0) / 1e5, f64::from(k.1) / 1e5)));
        }
        answers.insert(k, cached.ok_or_else(|| "not requested".into()));
    }
    out.from_cache =
        requests.iter().filter_map(|r| position(r).ok()).filter(|p| answers[&cell_key(*p)].is_ok()).count();

    let mut resolutions = Vec::new();
    let (mut error, mut refused, mut stopped) = (None, 0, false);
    for (n, batch) in wanted.chunks(BATCH).enumerate() {
        let at: Vec<GeoCoord> = batch.iter().map(|b| b.1).collect();
        let answer = match provider {
            Provider::Google { key } => http.call(&google_request(&at, key), RETRY, job, |b| google_answer(b, &at)),
            _ => http.call(&open_meteo_request(&at), RETRY, job, |b| open_meteo_answer(b, at.len())),
        };
        match answer {
            Ok(values) => {
                refused = 0;
                for ((k, p), (v, res)) in batch.iter().zip(values) {
                    resolutions.extend(res);
                    let v = v.ok_or_else(|| "the source has no value here".to_owned()).and_then(plausible);
                    if let Ok(m) = v {
                        cache.put(&source, *p, m);
                    }
                    answers.insert(*k, v);
                }
            }
            Err(HttpError::Cancelled) => {
                // Finished batches stay usable for the next attempt.
                save(cache, out);
                return Err(ElevationError::Cancelled);
            }
            Err(e) => {
                refused += 1;
                // An unusable answer may concern this batch only. Without a connection, quota or
                // permission, further batches would fail the same way.
                let last = !matches!(e, HttpError::Answer { .. }) || refused == 2;
                let affected = if last { &wanted[n * BATCH..] } else { batch };
                for (k, _) in affected {
                    answers.insert(*k, Err(e.to_string()));
                }
                error = Some(e);
                if last {
                    stopped = true;
                    break;
                }
            }
        }
        job.set_progress(((n + 1) * BATCH) as f64 / wanted.len() as f64);
    }
    save(cache, out);
    if let Some(e) = error {
        if answers.values().all(Result::is_err) {
            return Err(e.into());
        }
        if stopped {
            out.notes.push(format!("The download stopped early: {e} The elevations received so far can be used."));
        }
    }
    resolutions.sort_by(f64::total_cmp);
    if out.source.resolution_m.is_none() {
        out.source.resolution_m = resolutions.get(resolutions.len() / 2).copied();
    }
    Ok(requests.iter().map(|r| position(r).and_then(|p| answers[&cell_key(p)].clone())).collect())
}

fn save(cache: &ElevationCache, out: &mut Fetched) {
    // Google's terms do not allow its elevations to be stored.
    if let Err(e) = cache.save_except(&[GOOGLE]) {
        out.notes
            .push(format!("The elevation cache could not be saved ({e}). The elevations themselves are complete."));
    }
}

/// Metres and, if stated, the resolution in metres of one point.
type Answer = (Option<f64>, Option<f64>);

fn open_meteo_request(at: &[GeoCoord]) -> Request {
    let list = |f: fn(&GeoCoord) -> f64| at.iter().map(|p| format!("{:.5}", f(p))).collect::<Vec<_>>().join(",");
    let mut r = Request::new("https://api.open-meteo.com/v1/elevation", TIMEOUT);
    r.query = vec![("latitude", list(|p| p.lat)), ("longitude", list(|p| p.lon))];
    r
}

fn open_meteo_answer(body: &str, n: usize) -> Result<Vec<Answer>, Reject> {
    #[derive(Deserialize)]
    struct Body {
        elevation: Vec<Option<f64>>,
    }
    let b: Body = serde_json::from_str(body).map_err(|_| Reject::Retry("the answer is not readable.".into()))?;
    if b.elevation.len() != n {
        // The values carry no coordinates, so a short list cannot be assigned to points.
        return Err(Reject::Retry(format!("{} elevations were returned for {n} points.", b.elevation.len())));
    }
    Ok(b.elevation.into_iter().map(|e| (e, None)).collect())
}

fn google_request(at: &[GeoCoord], key: &str) -> Request {
    let mut r = Request::new("https://maps.googleapis.com/maps/api/elevation/json", TIMEOUT);
    let locations = at.iter().map(|p| format!("{:.5},{:.5}", p.lat, p.lon)).collect::<Vec<_>>().join("|");
    r.query = vec![("locations", locations), ("key", key.to_owned())];
    r.secrets = vec![key.to_owned()];
    r
}

fn google_answer(body: &str, at: &[GeoCoord]) -> Result<Vec<Answer>, Reject> {
    #[derive(Deserialize)]
    struct Location {
        lat: f64,
        lng: f64,
    }
    #[derive(Deserialize)]
    struct Item {
        elevation: Option<f64>,
        location: Location,
        resolution: Option<f64>,
    }
    #[derive(Deserialize)]
    struct Body {
        status: String,
        #[serde(default)]
        error_message: String,
        #[serde(default)]
        results: Vec<Item>,
    }
    let b: Body = serde_json::from_str(body).map_err(|_| Reject::Retry("the answer is not readable.".into()))?;
    let explain = |text: &str| Reject::Fatal(format!("{text} {}", b.error_message).trim().to_owned());
    match b.status.as_str() {
        "OK" => {}
        "OVER_QUERY_LIMIT" => return Err(Reject::RateLimited),
        "UNKNOWN_ERROR" => return Err(Reject::Retry("temporary server error.".into())),
        "DATA_NOT_AVAILABLE" => return Ok(vec![(None, None); at.len()]),
        "REQUEST_DENIED" | "OVER_DAILY_LIMIT" => {
            return Err(explain("the key was refused. Check that the Elevation API and billing are enabled for it."));
        }
        s => return Err(explain(&format!("the request was refused ({s})."))),
    }
    // Every result names its point, which reveals missing and reordered ones.
    let mut found: HashMap<CellKey, Answer> = HashMap::new();
    for r in &b.results {
        found.insert(cell_key(GeoCoord::new(r.location.lat, r.location.lng)), (r.elevation, r.resolution));
    }
    Ok(at.iter().map(|p| found.get(&cell_key(*p)).copied().unwrap_or((None, None))).collect())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::super::elevation_csv::CsvOptions;
    use super::super::http::Response;
    use super::super::http::tests::ok;
    use super::*;
    use std::sync::{Arc, Mutex};

    pub(crate) fn requests(n: usize) -> Vec<NodeRequest> {
        (0..n)
            .map(|i| NodeRequest { id: format!("N{i}"), at: Some(GeoCoord::new(39.0 + i as f64 * 1e-3, 32.0)) })
            .collect()
    }

    fn param<'a>(r: &'a Request, k: &str) -> &'a str {
        r.query.iter().find(|q| q.0 == k).map_or("", |q| &q.1)
    }

    /// Open-Meteo double whose elevation is a function of latitude.
    pub(crate) fn meteo(f: impl Fn(f64) -> Option<f64> + Send + Sync + 'static) -> (Http, Arc<Mutex<usize>>) {
        let n = Arc::new(Mutex::new(0));
        let count = n.clone();
        let http = Http::with_transport(move |r| {
            let v: Vec<Option<f64>> = param(r, "latitude").split(',').map(|l| f(l.parse().unwrap())).collect();
            assert!(v.len() <= 100);
            *count.lock().unwrap() += 1;
            ok(serde_json::json!({ "elevation": v }).to_string())
        });
        (http, n)
    }

    fn run(n: usize, http: &Http, cache: &ElevationCache) -> Result<Fetched, ElevationError> {
        fetch(&requests(n), &mut Provider::OpenMeteo, http, cache, &Job::default())
    }

    #[test]
    fn batches_are_cached_and_repeats_are_free() {
        let (http, calls) = meteo(|lat| Some(lat.fract() * 1000.0));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("c.tsv");
        let f = run(250, &http, &ElevationCache::open(&path)).unwrap();
        assert_eq!((f.points.len(), f.failures.len(), f.from_cache, *calls.lock().unwrap()), (250, 0, 0, 3));
        assert!((f.points[137].metres - 137.0).abs() < 1e-6 && f.points[137].id == "N137");
        assert!(f.points[0].maybe_water && !f.points[1].maybe_water);
        let again = run(250, &http, &ElevationCache::open(&path)).unwrap();
        assert_eq!((again.from_cache, *calls.lock().unwrap()), (250, 3));
    }

    #[test]
    fn missing_values_and_markers_fail_alone() {
        let (http, _) = meteo(|lat| match (lat.fract() * 1000.0).round() as i32 {
            1 => None,
            2 => Some(-9999.0),
            3 => Some(32_767.0),
            v => Some(f64::from(v) + 100.0),
        });
        let mut r = requests(6);
        r[5].at = None;
        r.push(NodeRequest { id: "Bozuk".into(), at: Some(GeoCoord::new(f64::NAN, 0.0)) });
        let f = fetch(&r, &mut Provider::OpenMeteo, &http, &ElevationCache::in_memory(), &Job::default()).unwrap();
        assert_eq!(f.points.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["N0", "N4"]);
        assert_eq!(
            f.failures.iter().map(|p| p.node_id.as_str()).collect::<Vec<_>>(),
            ["N1", "N2", "N3", "N5", "Bozuk"]
        );
        assert!(f.failures[1].reason.contains("-9999"));
    }

    #[test]
    fn a_short_answer_is_never_assigned_by_position() {
        assert!(matches!(open_meteo_answer(r#"{"elevation":[1.0]}"#, 2), Err(Reject::Retry(_))));
        assert!(matches!(open_meteo_answer("<html>busy</html>", 2), Err(Reject::Retry(_))));
    }

    #[test]
    fn losing_the_connection_keeps_what_arrived() {
        let n = Mutex::new(0);
        let http = Http::with_transport(move |r| {
            *n.lock().unwrap() += 1;
            if *n.lock().unwrap() > 1 {
                return Err(HttpError::Offline { host: r.host().into() });
            }
            ok(serde_json::json!({ "elevation": vec![5.0; 100] }).to_string())
        });
        let f = run(230, &http, &ElevationCache::in_memory()).unwrap();
        assert_eq!((f.points.len(), f.failures.len()), (100, 130));
        assert!(f.notes[0].contains("Check the internet connection"), "{:?}", f.notes);

        let http = Http::with_transport(|r| Err(HttpError::Offline { host: r.host().into() }));
        let e = run(230, &http, &ElevationCache::in_memory()).unwrap_err();
        assert!(e.to_string().starts_with("Could not connect to api.open-meteo.com"), "{e}");
    }

    #[test]
    fn cancelling_keeps_finished_batches_in_the_cache() {
        let job = Job::default();
        let j = job.clone();
        let http = Http::with_transport(move |_| {
            j.cancel();
            ok(serde_json::json!({ "elevation": vec![5.0; 100] }).to_string())
        });
        let cache = ElevationCache::in_memory();
        let r = fetch(&requests(200), &mut Provider::OpenMeteo, &http, &cache, &job);
        assert!(matches!(r, Err(ElevationError::Cancelled)));
        assert_eq!(cache.len(), 100);
    }

    #[test]
    fn google_answers_are_matched_by_location_and_never_reveal_the_key() {
        let at = [GeoCoord::new(39.0, 32.0), GeoCoord::new(39.001, 32.0), GeoCoord::new(39.002, 32.0)];
        let body = r#"{"status":"OK","results":[
            {"elevation":12.5,"location":{"lat":39.002,"lng":32.0},"resolution":19.1},
            {"elevation":10.5,"location":{"lat":39.0,"lng":32.0},"resolution":9.5}]}"#;
        assert_eq!(
            google_answer(body, &at).unwrap(),
            [(Some(10.5), Some(9.5)), (None, None), (Some(12.5), Some(19.1))]
        );

        let http = Http::with_transport(|r| {
            assert_eq!(param(r, "key"), "AIzaKEY");
            ok(r#"{"status":"REQUEST_DENIED","error_message":"The key AIzaKEY is invalid.","results":[]}"#)
        });
        let f = fetch(
            &requests(3),
            &mut Provider::Google { key: "AIzaKEY".into() },
            &http,
            &ElevationCache::in_memory(),
            &Job::default(),
        );
        let text = format!("{f:?}");
        assert!(text.contains("the key was refused") && !text.contains("AIzaKEY"), "{text}");
        let s = MapSettings { elevation_provider: ElevationProvider::Google, ..Default::default() };
        assert!(matches!(Provider::from_settings(&s), Err(ElevationError::NoKey)));
    }

    #[test]
    fn google_elevations_are_not_written_to_disk() {
        let http = Http::with_transport(|r| {
            let results: Vec<_> = param(r, "locations")
                .split('|')
                .map(|l| {
                    let (lat, lng) = l.split_once(',').unwrap();
                    serde_json::json!({"elevation": 7.0, "resolution": 30.0,
                    "location": {"lat": lat.parse::<f64>().unwrap(), "lng": lng.parse::<f64>().unwrap()}})
                })
                .collect();
            Ok(Response {
                status: 200,
                retry_after: None,
                body: serde_json::json!({"status": "OK", "results": results}).to_string(),
            })
        });
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("c.tsv");
        let cache = ElevationCache::open(&path);
        let f = fetch(&requests(3), &mut Provider::Google { key: "k".into() }, &http, &cache, &Job::default()).unwrap();
        assert_eq!((f.points.len(), f.source.resolution_m, cache.len()), (3, Some(30.0), 3));
        assert!(ElevationCache::open(&path).is_empty());
    }

    #[test]
    fn local_files_need_no_connection() {
        use super::super::dem::{
            DemOptions,
            tests::{Spec, write},
        };
        let offline = Http::with_transport(|_| panic!("no request expected"));
        let spec = Spec { epsg: 4326, geo: [0.001, 0.001, 31.9985, 39.0015], ..Spec::default() };
        let z: Vec<i16> = (0..12).map(|i| 200 + i / 4).collect();
        let (_dir, path) =
            write::<tiff::encoder::colortype::GrayI16>("arazi.tif", &spec, &z, tiff::encoder::Compression::Lzw);
        let mut p = Provider::Dem(Box::new(Dem::open(&path, &DemOptions::default()).unwrap()));
        let f = fetch(&requests(5), &mut p, &offline, &ElevationCache::in_memory(), &Job::default()).unwrap();
        // Rows run north to south: 39.001 is row 0, 39.000 is row 1.
        assert_eq!(f.points.iter().map(|p| p.metres.round()).collect::<Vec<_>>(), [201.0, 200.0]);
        assert_eq!((f.failures.len(), f.origin, f.source.name.as_str()), (3, ElevationOrigin::Fetched, "arazi.tif"));

        let csv = ElevationCsv::parse("id,z (m)\nN1,55.5\n", "survey.csv", &CsvOptions::default()).unwrap();
        let mut p = Provider::Csv(Box::new(csv));
        assert!(!p.uses_position());
        let r: Vec<NodeRequest> = requests(3).into_iter().map(|r| NodeRequest { at: None, ..r }).collect();
        let f = fetch(&r, &mut p, &offline, &ElevationCache::in_memory(), &Job::default()).unwrap();
        assert_eq!((f.points[0].metres, f.failures.len(), f.origin), (55.5, 2, ElevationOrigin::Imported));
    }
}
