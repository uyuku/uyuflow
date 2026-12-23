//! Map data services chosen by the user. Storing the settings is the application's job; they
//! contain access keys, so they never belong into a project file.

use std::fmt;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::http::{Request, RetryPolicy};
use crate::string_enum;

string_enum! {
    pub enum OverpassMode { Public = "public", Custom = "custom" }
}

string_enum! {
    pub enum ElevationProvider {
        OpenMeteo = "open-meteo", Google = "google", DemFile = "dem-file", CsvFile = "csv-file",
    }
}

impl ElevationProvider {
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::OpenMeteo => "Open-Meteo (Copernicus GLO-90, no key)",
            Self::Google => "Google Elevation API (own key)",
            Self::DemFile => "Terrain file (GeoTIFF)",
            Self::CsvFile => "Survey file (CSV)",
        }
    }

    /// Conditions and limits the user should know before choosing the provider.
    pub const fn note(self) -> &'static str {
        match self {
            Self::OpenMeteo => {
                "90 m grid, whole metres, buildings and trees included. Suitable for a first study only. \
                 The free service is meant for non-commercial use."
            }
            Self::Google => {
                "Billed to your Google account. Google restricts storing its elevations and deriving terrain data from them; \
                 check your agreement."
            }
            Self::DemFile => "Works offline. Accuracy depends on the file.",
            Self::CsvFile => "Works offline. Surveyed values are protected from later terrain fetches.",
        }
    }

    /// Credit to print next to results.
    pub const fn attribution(self) -> &'static str {
        match self {
            Self::OpenMeteo => {
                "Elevation: Open-Meteo.com, Copernicus DEM GLO-90 © DLR e.V. 2010-2014 and © Airbus Defence and Space GmbH \
                 2014-2018, provided under COPERNICUS by the European Union and ESA; all rights reserved"
            }
            Self::Google => "Elevation: Google Maps",
            Self::DemFile | Self::CsvFile => "",
        }
    }
}

pub const OSM_TILES: &str = "https://tile.openstreetmap.org/{z}/{x}/{y}.png";
pub const OSM_ATTRIBUTION: &str = "© OpenStreetMap contributors";
pub const OSM_COPYRIGHT_URL: &str = "https://www.openstreetmap.org/copyright";

/// Public Overpass servers, tried in this order.
pub const PUBLIC_OVERPASS: [&str; 4] = [
    "https://overpass-api.de/api/interpreter",
    "https://overpass.private.coffee/api/interpreter",
    "https://overpass.openstreetmap.fr/api/interpreter",
    "https://maps.mail.ru/osm/tools/overpass/api/interpreter",
];
pub const PUBLIC_OVERPASS_NOTE: &str = "The public servers are run by volunteers for occasional, small requests. For regular or commercial use, \
     enter the address of your own or a paid server.";

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MapSettings {
    pub overpass_mode: OverpassMode,
    /// Full interpreter address; `{key}` is replaced by the key where the server wants it in the path.
    pub overpass_url: String,
    pub overpass_key: String,
    pub elevation_provider: ElevationProvider,
    pub google_key: String,
    /// `{z}`, `{x}`, `{y}` and optionally `{s}` (subdomain a, b, c). Empty = OpenStreetMap.
    pub tile_url: String,
    /// Credit required by a custom tile server.
    pub tile_attribution: String,
}

impl Default for MapSettings {
    fn default() -> Self {
        Self {
            overpass_mode: OverpassMode::Public,
            overpass_url: String::new(),
            overpass_key: String::new(),
            elevation_provider: ElevationProvider::OpenMeteo,
            google_key: String::new(),
            tile_url: OSM_TILES.into(),
            tile_attribution: String::new(),
        }
    }
}

/// Keys are masked so that a debug print of the application state cannot leak them.
impl fmt::Debug for MapSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mask = |s: &str| if s.is_empty() { "" } else { "***" };
        f.debug_struct("MapSettings")
            .field("overpass_mode", &self.overpass_mode)
            .field("overpass_url", &mask(&self.overpass_url))
            .field("overpass_key", &mask(&self.overpass_key))
            .field("elevation_provider", &self.elevation_provider)
            .field("google_key", &mask(&self.google_key))
            .field("tile_url", &mask(&self.tile_url))
            .field("tile_attribution", &self.tile_attribution)
            .finish()
    }
}

impl MapSettings {
    /// Problems that would make a request fail, in words for the settings dialog.
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        let address = |url: &str| !Request::new(url, Duration::ZERO).host().is_empty();
        if self.overpass_mode == OverpassMode::Custom && !address(self.overpass_url.trim()) {
            out.push("Enter the full address of the Overpass server, e.g. https://server/api/interpreter.".into());
        }
        if self.overpass_url.contains("{key}") && self.overpass_key.trim().is_empty() {
            out.push("The Overpass address contains {key}, but no key is entered.".into());
        }
        if self.elevation_provider == ElevationProvider::Google && self.google_key.trim().is_empty() {
            out.push(
                "Enter a Google Maps Platform key with the Elevation API enabled, or choose another source.".into(),
            );
        }
        let t = self.tile_url.trim();
        if !t.is_empty() && !(address(t) && ["{z}", "{x}", "{y}"].iter().all(|k| t.contains(k))) {
            out.push("The tile address must contain {z}, {x} and {y}.".into());
        }
        out
    }

    pub fn uses_osm_tiles(&self) -> bool {
        matches!(self.tile_url.trim(), "" | OSM_TILES)
    }

    pub fn tile(&self, z: u32, x: u32, y: u32) -> String {
        let t = if self.uses_osm_tiles() { OSM_TILES } else { self.tile_url.trim() };
        let sub = ["a", "b", "c"][(x as usize + y as usize) % 3];
        t.replace("{z}", &z.to_string())
            .replace("{x}", &x.to_string())
            .replace("{y}", &y.to_string())
            .replace("{s}", sub)
    }

    /// Text that must stay visible on the map.
    pub fn tile_credit(&self) -> &str {
        if self.uses_osm_tiles() { OSM_ATTRIBUTION } else { self.tile_attribution.trim() }
    }

    /// Requests for one Overpass query, in the order in which servers are tried. A custom server
    /// is used alone: its user did not ask for the area to be sent to public servers.
    pub(super) fn overpass_requests(&self, query: &str, timeout: Duration) -> Vec<Request> {
        let form = Some(vec![("data", query.to_owned())]);
        let max_bytes = 256 << 20;
        if self.overpass_mode == OverpassMode::Public {
            return PUBLIC_OVERPASS
                .iter()
                .map(|u| Request { form: form.clone(), max_bytes, ..Request::new(*u, timeout) })
                .collect();
        }
        let (url, key) = (self.overpass_url.trim(), self.overpass_key.trim());
        let mut r = Request { form, max_bytes, ..Request::new(url.replace("{key}", key), timeout) };
        if !key.is_empty() {
            r.secrets.push(key.into());
            if !url.contains("{key}") {
                r.headers = vec![("Authorization", format!("Bearer {key}")), ("X-API-Key", key.into())];
            }
        }
        vec![r]
    }
}

/// One repeat per server: a busy public server is left for the next one instead of being pressed.
pub(super) const OVERPASS_RETRY: RetryPolicy = RetryPolicy {
    attempts: 2,
    delay: Duration::from_secs(2),
    rate_limit_delay: Duration::from_secs(5),
    max_wait: Duration::from_secs(20),
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_output_and_requests_hide_keys() {
        let s = MapSettings {
            overpass_mode: OverpassMode::Custom,
            overpass_url: "https://maps.example/{key}/api/interpreter".into(),
            overpass_key: "GİZLİ-1".into(),
            google_key: "AIza-2".into(),
            ..MapSettings::default()
        };
        let text = format!("{s:?}");
        assert!(!text.contains("GİZLİ") && !text.contains("AIza"), "{text}");
        let r = s.overpass_requests("q", Duration::from_secs(1));
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].url, "https://maps.example/GİZLİ-1/api/interpreter");
        assert!(r[0].headers.is_empty() && r[0].secrets == ["GİZLİ-1"]);
        assert_eq!(MapSettings::default().overpass_requests("q", Duration::ZERO).len(), PUBLIC_OVERPASS.len());
    }

    #[test]
    fn stored_settings_survive_and_old_files_get_defaults() {
        let s =
            MapSettings { google_key: "k".into(), elevation_provider: ElevationProvider::Google, ..Default::default() };
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<MapSettings>(&json).unwrap(), s);
        assert_eq!(serde_json::from_str::<MapSettings>("{}").unwrap(), MapSettings::default());
    }

    #[test]
    fn problems_name_what_is_missing() {
        assert!(MapSettings::default().problems().is_empty());
        let s = MapSettings {
            overpass_mode: OverpassMode::Custom,
            overpass_url: "server".into(),
            elevation_provider: ElevationProvider::Google,
            tile_url: "https://t.example/{z}/{x}.png".into(),
            ..Default::default()
        };
        assert_eq!(s.problems().len(), 3);
    }

    #[test]
    fn tiles() {
        let s = MapSettings::default();
        assert_eq!(s.tile(12, 2423, 1551), "https://tile.openstreetmap.org/12/2423/1551.png");
        assert_eq!(s.tile_credit(), OSM_ATTRIBUTION);
        let s = MapSettings {
            tile_url: "https://{s}.t.example/{z}/{x}/{y}".into(),
            tile_attribution: "© T".into(),
            ..Default::default()
        };
        assert_eq!(s.tile(1, 1, 0), "https://b.t.example/1/1/0");
        assert_eq!(s.tile_credit(), "© T");
    }
}
