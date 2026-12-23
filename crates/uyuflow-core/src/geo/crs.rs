//! Coordinate reference systems on the WGS 84 ellipsoid.

use serde::{Deserialize, Serialize};

use crate::epanet::{EpanetModel, MapUnits};
use crate::geometry::{BBox, Point2, polygon_area};
use crate::swmm::SwmmModel;
use crate::units::FT_TO_M;

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct GeoCoord {
    pub lat: f64,
    pub lon: f64,
}

impl GeoCoord {
    pub const fn new(lat: f64, lon: f64) -> Self {
        Self { lat, lon }
    }

    pub fn is_valid(self) -> bool {
        self.lat.is_finite() && self.lon.is_finite() && self.lat.abs() <= 90.0 && self.lon.abs() <= 180.0
    }

    /// Great-circle distance in metres (mean Earth radius).
    pub fn haversine_m(self, o: Self) -> f64 {
        let (p1, p2) = (self.lat.to_radians(), o.lat.to_radians());
        let (dp, dl) = (p2 - p1, (o.lon - self.lon).to_radians());
        let h = (dp / 2.0).sin().powi(2) + p1.cos() * p2.cos() * (dl / 2.0).sin().powi(2);
        2.0 * 6_371_008.8 * h.sqrt().min(1.0).asin()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Crs {
    /// Longitude (x) and latitude (y) in degrees, EPSG:4326.
    Wgs84,
    /// UTM on WGS 84, EPSG:326zz / 327zz.
    Utm { zone: u8, north: bool },
    /// Any other transverse Mercator grid, e.g. ITRF96 / TUREF 3° zones. GRS 80 and WGS 84
    /// differ by 0.1 mm in the semi-minor axis, which is irrelevant here.
    TransverseMercator { name: String, central_meridian: f64, scale: f64, false_easting: f64, false_northing: f64 },
    /// EPSG:3857.
    WebMercator,
    /// Schematic or local site coordinates tied to one known geographic point.
    Local { origin: Point2, geo: GeoCoord, meters_per_unit: f64, rotation_deg: f64 },
}

const A: f64 = 6_378_137.0;
const F: f64 = 1.0 / 298.257_223_563;
const E2: f64 = F * (2.0 - F);
/// Latitude limit of the square Web Mercator world.
const MERCATOR_MAX_LAT: f64 = 85.051_128_779_806_6;

impl Crs {
    /// 3-degree TUREF / ITRF96 zone with central meridian 27, 30, ... 45.
    pub fn turef(central_meridian: u8) -> Self {
        Self::TransverseMercator {
            name: format!("TUREF / TM{central_meridian}"),
            central_meridian: f64::from(central_meridian),
            scale: 1.0,
            false_easting: 500_000.0,
            false_northing: 0.0,
        }
    }

    /// UTM zone containing a point, including the Norway and Svalbard exceptions.
    pub fn utm_for(c: GeoCoord) -> Self {
        let lon = (c.lon + 180.0).rem_euclid(360.0) - 180.0;
        let mut zone = ((lon + 180.0) / 6.0).floor() as i32 + 1;
        if (56.0..64.0).contains(&c.lat) && (3.0..12.0).contains(&lon) {
            zone = 32;
        }
        if (72.0..84.0).contains(&c.lat) {
            zone = match lon {
                l if (0.0..9.0).contains(&l) => 31,
                l if (9.0..21.0).contains(&l) => 33,
                l if (21.0..33.0).contains(&l) => 35,
                l if (33.0..42.0).contains(&l) => 37,
                _ => zone,
            };
        }
        Self::Utm { zone: zone.clamp(1, 60) as u8, north: c.lat >= 0.0 }
    }

    pub fn display_name(&self) -> String {
        match self {
            Self::Wgs84 => "WGS 84 geographic (EPSG:4326)".into(),
            Self::Utm { zone, north } => {
                let (h, base) = if *north { ("N", 32_600) } else { ("S", 32_700) };
                format!("WGS 84 / UTM zone {zone}{h} (EPSG:{})", base + u32::from(*zone))
            }
            Self::TransverseMercator { name, central_meridian, .. } => {
                let side = if *central_meridian < 0.0 { "W" } else { "E" };
                format!("{name} (CM {}°{side})", central_meridian.abs())
            }
            Self::WebMercator => "Web Mercator (EPSG:3857)".into(),
            Self::Local { geo, .. } => format!("Local coordinates at {:.5}, {:.5}", geo.lat, geo.lon),
        }
    }

    /// EPSG code, when the definition has one.
    pub fn epsg(&self) -> Option<u32> {
        match self {
            Self::Wgs84 => Some(4326),
            Self::WebMercator => Some(3857),
            Self::Utm { zone, north } => Some(if *north { 32_600 } else { 32_700 } + u32::from(*zone)),
            Self::TransverseMercator { central_meridian: cm, scale, false_easting, false_northing, .. } => {
                // TUREF / TM27..TM45 are EPSG:5253..5259.
                let i = (cm - 27.0) / 3.0;
                (*scale == 1.0 && *false_easting == 500_000.0 && *false_northing == 0.0
                    && i.fract() == 0.0 && (0.0..=6.0).contains(&i))
                    .then(|| 5253 + i as u32)
            }
            Self::Local { .. } => None,
        }
    }

    /// Inverse of [`Self::epsg`] for the systems this module implements.
    pub fn from_epsg(code: u32) -> Option<Self> {
        Some(match code {
            4326 => Self::Wgs84,
            3857 | 900_913 => Self::WebMercator,
            32_601..=32_660 => Self::Utm { zone: (code - 32_600) as u8, north: true },
            32_701..=32_760 => Self::Utm { zone: (code - 32_700) as u8, north: false },
            5253..=5259 => Self::turef((27 + (code - 5253) * 3) as u8),
            // ETRS89 / UTM: identical to WGS 84 / UTM at the accuracy of this application.
            25_828..=25_838 => Self::Utm { zone: (code - 25_800) as u8, north: true },
            _ => return None,
        })
    }

    pub fn is_geographic(&self) -> bool {
        matches!(self, Self::Wgs84)
    }

    pub fn to_geo(&self, p: Point2) -> GeoCoord {
        match self {
            Self::Wgs84 => GeoCoord::new(p.y, p.x),
            Self::Utm { zone, north } => {
                tm_inverse(p, utm_cm(*zone), 0.9996, 500_000.0, if *north { 0.0 } else { 1e7 })
            }
            Self::TransverseMercator { central_meridian, scale, false_easting, false_northing, .. } => {
                tm_inverse(p, *central_meridian, *scale, *false_easting, *false_northing)
            }
            Self::WebMercator => GeoCoord::new((p.y / A).sinh().atan().to_degrees(), (p.x / A).to_degrees()),
            Self::Local { origin, geo, meters_per_unit, rotation_deg } => {
                let (s, c) = rotation_deg.to_radians().sin_cos();
                let (dx, dy) = ((p.x - origin.x) * meters_per_unit, (p.y - origin.y) * meters_per_unit);
                let (mlat, mlon) = meters_per_degree(geo.lat);
                GeoCoord::new(geo.lat + (dx * s + dy * c) / mlat, geo.lon + (dx * c - dy * s) / mlon)
            }
        }
    }

    pub fn from_geo(&self, g: GeoCoord) -> Point2 {
        match self {
            Self::Wgs84 => Point2::new(g.lon, g.lat),
            Self::Utm { zone, north } => {
                tm_forward(g, utm_cm(*zone), 0.9996, 500_000.0, if *north { 0.0 } else { 1e7 })
            }
            Self::TransverseMercator { central_meridian, scale, false_easting, false_northing, .. } => {
                tm_forward(g, *central_meridian, *scale, *false_easting, *false_northing)
            }
            Self::WebMercator => {
                let lat = g.lat.clamp(-MERCATOR_MAX_LAT, MERCATOR_MAX_LAT).to_radians();
                Point2::new(A * g.lon.to_radians(), A * lat.tan().asinh())
            }
            Self::Local { origin, geo, meters_per_unit, rotation_deg } => {
                let (s, c) = rotation_deg.to_radians().sin_cos();
                let (mlat, mlon) = meters_per_degree(geo.lat);
                let (e, n) = ((g.lon - geo.lon) * mlon, (g.lat - geo.lat) * mlat);
                Point2::new(
                    origin.x + (e * c + n * s) / meters_per_unit,
                    origin.y + (n * c - e * s) / meters_per_unit,
                )
            }
        }
    }

    /// Ground distance in metres between two map points.
    pub fn distance_m(&self, a: Point2, b: Point2) -> f64 {
        match self {
            Self::Wgs84 | Self::WebMercator => self.to_geo(a).haversine_m(self.to_geo(b)),
            Self::Utm { .. } => a.distance(b),
            Self::TransverseMercator { .. } => a.distance(b),
            Self::Local { meters_per_unit, .. } => a.distance(b) * meters_per_unit,
        }
    }

    /// Ground area in square metres of a polygon in map coordinates.
    pub fn polygon_area_m2(&self, polygon: &[Point2]) -> f64 {
        match self {
            Self::Wgs84 | Self::WebMercator => {
                let geo: Vec<GeoCoord> = polygon.iter().map(|p| self.to_geo(*p)).collect();
                let Some(first) = geo.first() else { return 0.0 };
                let lat0 = geo.iter().map(|g| g.lat).sum::<f64>() / geo.len() as f64;
                let (mlat, mlon) = meters_per_degree(lat0);
                let local: Vec<Point2> =
                    geo.iter().map(|g| Point2::new((g.lon - first.lon) * mlon, (g.lat - first.lat) * mlat)).collect();
                polygon_area(&local)
            }
            Self::Local { meters_per_unit, .. } => polygon_area(polygon) * meters_per_unit * meters_per_unit,
            Self::Utm { .. } | Self::TransverseMercator { .. } => polygon_area(polygon),
        }
    }
}

fn utm_cm(zone: u8) -> f64 {
    f64::from(zone) * 6.0 - 183.0
}

/// Length of one degree of latitude and longitude, in metres.
pub fn meters_per_degree(lat: f64) -> (f64, f64) {
    let p = lat.to_radians();
    (
        111_132.92 - 559.82 * (2.0 * p).cos() + 1.175 * (4.0 * p).cos() - 0.0023 * (6.0 * p).cos(),
        (111_412.84 * p.cos() - 93.5 * (3.0 * p).cos() + 0.118 * (5.0 * p).cos()).max(1e-6),
    )
}

// Krüger series in the third flattening n, to order n⁴. Sub-millimetre anywhere a grid zone is
// used sensibly, and stable for points several zones away from the central meridian, where the
// truncated Snyder series diverges by metres.
const N: f64 = F / (2.0 - F);
const RECT_RADIUS: f64 = A / (1.0 + N) * (1.0 + N * N / 4.0 + N * N * N * N / 64.0);
const ALPHA: [f64; 4] = [
    N / 2.0 - 2.0 / 3.0 * N * N + 5.0 / 16.0 * N * N * N + 41.0 / 180.0 * N * N * N * N,
    13.0 / 48.0 * N * N - 3.0 / 5.0 * N * N * N + 557.0 / 1440.0 * N * N * N * N,
    61.0 / 240.0 * N * N * N - 103.0 / 140.0 * N * N * N * N,
    49_561.0 / 161_280.0 * N * N * N * N,
];
const BETA: [f64; 4] = [
    N / 2.0 - 2.0 / 3.0 * N * N + 37.0 / 96.0 * N * N * N - 1.0 / 360.0 * N * N * N * N,
    1.0 / 48.0 * N * N + 1.0 / 15.0 * N * N * N - 437.0 / 1440.0 * N * N * N * N,
    17.0 / 480.0 * N * N * N - 37.0 / 840.0 * N * N * N * N,
    4_397.0 / 161_280.0 * N * N * N * N,
];

fn tm_forward(g: GeoCoord, cm: f64, k0: f64, fe: f64, fnorth: f64) -> Point2 {
    let phi = g.lat.clamp(-89.999_999, 89.999_999).to_radians();
    let dl = ((g.lon - cm + 540.0).rem_euclid(360.0) - 180.0).to_radians();
    let e = E2.sqrt();
    let tau = phi.tan();
    let sigma = (e * (e * tau / (1.0 + tau * tau).sqrt()).atanh()).sinh();
    let tau1 = tau * (1.0 + sigma * sigma).sqrt() - sigma * (1.0 + tau * tau).sqrt();
    let xi1 = tau1.atan2(dl.cos());
    let eta1 = (dl.sin() / tau1.hypot(dl.cos())).asinh();
    let (mut xi, mut eta) = (xi1, eta1);
    for (j, a) in ALPHA.iter().enumerate() {
        let k = 2.0 * (j as f64 + 1.0);
        xi += a * (k * xi1).sin() * (k * eta1).cosh();
        eta += a * (k * xi1).cos() * (k * eta1).sinh();
    }
    Point2::new(fe + k0 * RECT_RADIUS * eta, fnorth + k0 * RECT_RADIUS * xi)
}

fn tm_inverse(p: Point2, cm: f64, k0: f64, fe: f64, fnorth: f64) -> GeoCoord {
    let xi = (p.y - fnorth) / (k0 * RECT_RADIUS);
    let eta = (p.x - fe) / (k0 * RECT_RADIUS);
    let (mut xi1, mut eta1) = (xi, eta);
    for (j, b) in BETA.iter().enumerate() {
        let k = 2.0 * (j as f64 + 1.0);
        xi1 -= b * (k * xi).sin() * (k * eta).cosh();
        eta1 -= b * (k * xi).cos() * (k * eta).sinh();
    }
    let tau1 = xi1.sin() / eta1.sinh().hypot(xi1.cos());
    let e = E2.sqrt();
    // Newton iteration for the geodetic latitude; converges in 2-3 steps.
    let mut tau = tau1;
    for _ in 0..6 {
        let root = (1.0 + tau * tau).sqrt();
        let sigma = (e * (e * tau / root).atanh()).sinh();
        let t = tau * (1.0 + sigma * sigma).sqrt() - sigma * root;
        let d = (tau1 - t) / (1.0 + t * t).sqrt() * (1.0 + (1.0 - E2) * tau * tau) / ((1.0 - E2) * root);
        tau += d;
        if d.abs() < 1e-14 {
            break;
        }
    }
    let lon = cm + eta1.sinh().atan2(xi1.cos()).to_degrees();
    GeoCoord::new(tau.atan().to_degrees(), (lon + 540.0).rem_euclid(360.0) - 180.0)
}

/// Outcome of looking at a model's coordinate range.
#[derive(Debug, Clone, PartialEq)]
pub enum CrsGuess {
    /// The range identifies the system beyond reasonable doubt.
    Certain(Crs),
    /// Projected metres, but the zone cannot be known from the numbers: the user must choose.
    ProjectedUnknownZone,
    /// Schematic coordinates with no geographic meaning.
    Schematic,
}

fn guess(b: Option<BBox>, declared_degrees: bool) -> CrsGuess {
    let Some(b) = b else { return CrsGuess::Schematic };
    let in_degrees = b.min_x >= -180.0 && b.max_x <= 180.0 && b.min_y >= -90.0 && b.max_y <= 90.0;
    if in_degrees {
        // A town spans well under a degree and is never at whole-number coordinates; schematic
        // drawings such as Net1 (0..100) are far larger.
        let town_sized = b.width() < 1.0 && b.height() < 1.0;
        let fractional = b.min_x.fract() != 0.0 && b.min_y.fract() != 0.0;
        let away_from_origin = b.center().x.abs() > 0.5 || b.center().y.abs() > 0.5;
        if declared_degrees || (town_sized && fractional && away_from_origin) {
            return CrsGuess::Certain(Crs::Wgs84);
        }
        return CrsGuess::Schematic;
    }
    if b.min_x >= 100_000.0 && b.max_x <= 900_000.0 && b.min_y >= 1_000_000.0 && b.max_y <= 10_000_000.0 {
        return CrsGuess::ProjectedUnknownZone;
    }
    CrsGuess::Schematic
}

impl CrsGuess {
    pub fn for_epanet(m: &EpanetModel) -> Self {
        guess(m.bounds(), m.backdrop.units == MapUnits::Degrees)
    }

    pub fn for_swmm(m: &SwmmModel) -> Self {
        let degrees = m.map_units.as_deref().is_some_and(|u| u.eq_ignore_ascii_case("degrees"));
        guess(m.bounds(), degrees)
    }
}

/// Local system that places the centre of a schematic drawing at a chosen geographic point.
pub fn local_anchor(bounds: BBox, at: GeoCoord, si: bool) -> Crs {
    Crs::Local {
        origin: bounds.center(),
        geo: at,
        meters_per_unit: if si { 1.0 } else { FT_TO_M },
        rotation_deg: 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Point2, b: Point2, tol: f64) {
        assert!((a.x - b.x).abs() < tol && (a.y - b.y).abs() < tol, "{a:?} vs {b:?}");
    }

    #[test]
    fn utm_matches_published_coordinates() {
        // CN Tower (43°38'33.24"N 79°23'13.7"W): 17N 630084 E 4833438 N.
        let g = GeoCoord::new(43.0 + 38.0 / 60.0 + 33.24 / 3600.0, -(79.0 + 23.0 / 60.0 + 13.7 / 3600.0));
        let crs = Crs::utm_for(g);
        assert_eq!(crs, Crs::Utm { zone: 17, north: true });
        close(crs.from_geo(g), Point2::new(630_084.0, 4_833_438.0), 1.5);
    }

    #[test]
    fn every_system_round_trips() {
        let systems = [
            Crs::Wgs84,
            Crs::Utm { zone: 36, north: true },
            Crs::Utm { zone: 56, north: false },
            Crs::turef(30),
            Crs::WebMercator,
            Crs::Local { origin: Point2::new(500.0, -20.0), geo: GeoCoord::new(39.92, 32.85), meters_per_unit: 0.3048, rotation_deg: 25.0 },
        ];
        for crs in &systems {
            let base = match crs {
                Crs::Utm { zone, north } => GeoCoord::new(if *north { 39.9 } else { -33.8 }, utm_cm(*zone) + 2.4),
                Crs::TransverseMercator { central_meridian, .. } => GeoCoord::new(40.2, central_meridian - 1.4),
                _ => GeoCoord::new(39.93, 32.86),
            };
            let back = crs.to_geo(crs.from_geo(base));
            assert!((back.lat - base.lat).abs() < 1e-10 && (back.lon - base.lon).abs() < 1e-10, "{crs:?} {back:?}");
        }
    }

    #[test]
    fn transverse_mercator_is_accurate_far_from_the_meridian() {
        let crs = Crs::Utm { zone: 36, north: true };
        let g = GeoCoord::new(41.0, 45.0);
        let back = crs.to_geo(crs.from_geo(g));
        assert!((back.lat - g.lat).abs() < 1e-8 && (back.lon - g.lon).abs() < 1e-8);
    }

    #[test]
    fn special_zones_and_codes() {
        assert_eq!(Crs::utm_for(GeoCoord::new(60.4, 5.3)), Crs::Utm { zone: 32, north: true });
        assert_eq!(Crs::utm_for(GeoCoord::new(-33.9, 151.2)), Crs::Utm { zone: 56, north: false });
        for code in [4326, 3857, 32_636, 32_756, 5254] {
            assert_eq!(Crs::from_epsg(code).unwrap().epsg(), Some(code));
        }
    }

    #[test]
    fn guess_never_invents_a_zone() {
        let b = |a, b, c, d| Some(BBox::new(a, b, c, d));
        assert_eq!(guess(b(10.0, 10.0, 70.0, 90.0), false), CrsGuess::Schematic);
        assert_eq!(guess(b(32.851, 39.921, 32.871, 39.941), false), CrsGuess::Certain(Crs::Wgs84));
        assert_eq!(guess(b(480_000.0, 4_410_000.0, 482_000.0, 4_412_000.0), false), CrsGuess::ProjectedUnknownZone);
    }

    #[test]
    fn web_mercator_areas_are_ground_areas() {
        // 1 km² at 60° N occupies about 4 km² of Web Mercator map.
        let crs = Crs::WebMercator;
        let o = GeoCoord::new(60.0, 10.0);
        let (mlat, mlon) = meters_per_degree(60.0);
        let sq: Vec<Point2> = [(0.0, 0.0), (1000.0, 0.0), (1000.0, 1000.0), (0.0, 1000.0)]
            .iter()
            .map(|(e, n)| crs.from_geo(GeoCoord::new(o.lat + n / mlat, o.lon + e / mlon)))
            .collect();
        assert!((crs.polygon_area_m2(&sq) - 1e6).abs() < 500.0);
    }
}
