//! Where each ground elevation came from, and what an automatic fetch may overwrite.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::string_enum;
use crate::util::now_iso8601;

string_enum! {
    pub enum ElevationOrigin {
        Manual = "manual", Imported = "imported", Fetched = "fetched",
        Derived = "derived", Designed = "designed", Unknown = "unknown",
    }
}

impl ElevationOrigin {
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Manual => "Manual",
            Self::Imported => "Imported",
            Self::Fetched => "Fetched",
            Self::Derived => "Derived",
            Self::Designed => "Designed",
            Self::Unknown => "Unknown",
        }
    }
}

/// Origin of one node's elevation. A node without a record has unknown origin.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ElevationProvenance {
    /// Elevation in model length units.
    pub value: f64,
    /// Unmodified fetched elevation, kept when a fitted value is used instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_fetched_value: Option<f64>,
    pub origin: ElevationOrigin,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_resolution_meters: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vertical_reference: Option<String>,
    /// `m` or `ft`.
    pub units: String,
    pub timestamp: String,
}

impl ElevationProvenance {
    pub fn new(value: f64, origin: ElevationOrigin, si: bool) -> Self {
        Self {
            value,
            raw_fetched_value: None,
            origin,
            source_name: None,
            source_resolution_meters: None,
            vertical_reference: None,
            units: if si { "m" } else { "ft" }.into(),
            timestamp: now_iso8601(),
        }
    }
}

/// Notes that the user typed an elevation, which protects it from later fetches.
pub fn record_manual(map: &mut BTreeMap<String, ElevationProvenance>, id: &str, value: f64, si: bool) {
    map.insert(id.to_owned(), ElevationProvenance::new(value, ElevationOrigin::Manual, si));
}

/// Number of nodes per origin; nodes without a record count as unknown.
pub fn origin_counts<'a>(
    ids: impl Iterator<Item = &'a str>,
    map: &BTreeMap<String, ElevationProvenance>,
) -> BTreeMap<ElevationOrigin, usize> {
    let mut counts = BTreeMap::new();
    for id in ids {
        *counts.entry(map.get(id).map_or(ElevationOrigin::Unknown, |p| p.origin)).or_insert(0) += 1;
    }
    counts
}

/// What is known about a terrain source. Unknown properties stay `None`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ElevationSource {
    /// Stable key, also used by the cache.
    pub id: String,
    pub name: String,
    pub resolution_m: Option<f64>,
    pub vertical_reference: Option<String>,
    /// `true` = surface model (buildings and trees), `false` = bare earth.
    pub surface_model: Option<bool>,
}

impl ElevationSource {
    /// Provenance of a value taken from this source, in model units.
    pub fn provenance(&self, value: f64, origin: ElevationOrigin, si: bool, timestamp: &str) -> ElevationProvenance {
        ElevationProvenance {
            raw_fetched_value: (origin == ElevationOrigin::Fetched).then_some(value),
            source_name: Some(self.name.clone()),
            source_resolution_meters: self.resolution_m,
            vertical_reference: self.vertical_reference.clone(),
            timestamp: timestamp.to_owned(),
            ..ElevationProvenance::new(value, origin, si)
        }
    }
}

string_enum! {
    /// Whether inverts, depths, quantities and costs still match the ground they were made from.
    pub enum DerivedDataStatus { NotApplicable = "none", Recomputed = "recomputed", Stale = "stale" }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ElevationFetchFailure {
    #[serde(rename = "nodeID")]
    pub node_id: String,
    pub reason: String,
    pub source_name: String,
    pub timestamp: String,
}

/// Project-level elevation bookkeeping, stored in `.inp` comments.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ElevationProjectMetadata {
    #[serde(rename = "sourceID", skip_serializing_if = "Option::is_none")]
    pub source_id: Option<String>,
    pub source_name: String,
    pub source_resolution_meters: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vertical_reference: Option<String>,
    /// `Some(true)` = surface model (buildings and trees), `Some(false)` = bare earth.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_surface_model: Option<bool>,
    pub elevation_units: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_fetch_timestamp: Option<String>,
    pub derived_data_status: DerivedDataStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub derived_data_timestamp: Option<String>,
    pub failed_fetches: Vec<ElevationFetchFailure>,
    #[serde(rename = "manualOverwrittenNodeIDs")]
    pub manual_overwritten_node_ids: Vec<String>,
    pub smoothing_along_streets_enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub median_node_spacing_meters: Option<f64>,
    pub spacing_below_source_resolution: bool,
}

impl Default for ElevationProjectMetadata {
    fn default() -> Self {
        Self {
            source_id: None,
            source_name: "Unknown".into(),
            source_resolution_meters: 0.0,
            vertical_reference: None,
            is_surface_model: None,
            elevation_units: "m".into(),
            last_fetch_timestamp: None,
            derived_data_status: DerivedDataStatus::NotApplicable,
            derived_data_timestamp: None,
            failed_fetches: Vec::new(),
            manual_overwritten_node_ids: Vec::new(),
            smoothing_along_streets_enabled: false,
            median_node_spacing_meters: None,
            spacing_below_source_resolution: false,
        }
    }
}

impl ElevationProjectMetadata {
    pub const fn model_type_description(&self) -> &'static str {
        match self.is_surface_model {
            Some(true) => "Surface model (DSM: includes buildings and vegetation)",
            Some(false) => "Terrain model (DTM: bare earth)",
            None => "Unknown",
        }
    }

    /// Describes the latest fetch. The derived-data status is left alone.
    pub fn record_fetch(&mut self, source: &ElevationSource, si: bool, timestamp: &str, failed: &[ElevationFetchFailure]) {
        self.source_id = Some(source.id.clone());
        self.source_name = source.name.clone();
        self.source_resolution_meters = source.resolution_m.unwrap_or(0.0);
        self.vertical_reference = source.vertical_reference.clone();
        self.is_surface_model = source.surface_model;
        self.elevation_units = if si { "m" } else { "ft" }.into();
        self.last_fetch_timestamp = Some(timestamp.to_owned());
        self.failed_fetches = failed.to_vec();
    }

    /// Ground elevations changed after inverts, quantities or costs were made from them.
    pub fn mark_stale(&mut self) {
        self.derived_data_status = DerivedDataStatus::Stale;
        self.derived_data_timestamp = Some(now_iso8601());
    }

    /// To be called after a design has been recomputed from the current ground.
    pub fn mark_recomputed(&mut self) {
        self.derived_data_status = DerivedDataStatus::Recomputed;
        self.derived_data_timestamp = Some(now_iso8601());
    }

    /// One-line status for the header of every derived export.
    pub fn derived_data_header(&self) -> String {
        let at = self.derived_data_timestamp.as_deref().unwrap_or("time not recorded");
        match self.derived_data_status {
            DerivedDataStatus::Stale => format!(
                "Derived data status: stale ({at}). Ground elevations changed after inverts, depths, \
                 quantities, costs and compliance results were generated; do not treat them as current."
            ),
            DerivedDataStatus::Recomputed => format!("Derived data status: recomputed ({at})"),
            DerivedDataStatus::NotApplicable => "Derived data status: not applicable".into(),
        }
    }
}

/// JSON records carried in `.inp` comments, which both engines ignore.
pub mod comments {
    use base64::{Engine, engine::general_purpose::STANDARD};

    use super::{BTreeMap, DeserializeOwned, ElevationOrigin, ElevationProvenance, Serialize};

    pub const META: &str = ";;@UYU_ELEV_META ";
    pub const PROVENANCE: &str = ";;@UYU_ELEV_PROV ";
    pub const SWMM_GROUND: &str = ";;@UYU_SWMM_GROUND ";
    /// Base64 characters per line; keeps lines far below the engines' line buffers.
    const CHUNK: usize = 160;

    pub fn encode<T: Serialize>(prefix: &str, value: &T, out: &mut String) {
        let json = serde_json::to_vec(value).expect("plain data always serialises");
        let b64 = STANDARD.encode(json);
        for chunk in b64.as_bytes().chunks(CHUNK) {
            out.push_str(prefix);
            out.push_str(std::str::from_utf8(chunk).expect("base64 is ASCII"));
            out.push('\n');
        }
    }

    pub fn encode_provenance(map: &BTreeMap<String, ElevationProvenance>, out: &mut String) {
        let known: BTreeMap<_, _> = map.iter().filter(|(_, p)| p.origin != ElevationOrigin::Unknown).collect();
        if !known.is_empty() {
            encode(PROVENANCE, &known, out);
        }
    }

    /// Collects the chunks of one record kind while a file is read.
    #[derive(Debug, Default)]
    pub struct Collector(String);

    impl Collector {
        /// Takes `line` when it belongs to `prefix`.
        pub fn take(&mut self, prefix: &str, line: &str) -> bool {
            let Some(rest) = line.strip_prefix(prefix) else { return false };
            self.0.push_str(rest.trim());
            true
        }

        /// `None` when nothing was collected, `Some(Err)` when the record is damaged.
        pub fn decode<T: DeserializeOwned>(&self) -> Option<Result<T, String>> {
            (!self.0.is_empty()).then(|| {
                let bytes = STANDARD.decode(&self.0).map_err(|e| e.to_string())?;
                serde_json::from_slice(&bytes).map_err(|e| e.to_string())
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origins_are_counted_and_status_is_recorded() {
        let mut map = BTreeMap::new();
        record_manual(&mut map, "Düğüm 1", 812.5, true);
        let dem = ElevationSource {
            id: "dem-file".into(), name: "arazi.tif".into(), resolution_m: Some(5.0), vertical_reference: Some("EGM96".into()),
            surface_model: Some(false),
        };
        map.insert("J2".into(), dem.provenance(100.0, ElevationOrigin::Fetched, false, "2026-01-01T00:00:00Z"));
        assert_eq!(map["J2"].raw_fetched_value, Some(100.0));
        let counts = origin_counts(["Düğüm 1", "J2", "J3", "J4"].into_iter(), &map);
        let expected = [(ElevationOrigin::Manual, 1), (ElevationOrigin::Fetched, 1), (ElevationOrigin::Unknown, 2)];
        assert_eq!(counts, BTreeMap::from(expected));

        let mut meta = ElevationProjectMetadata::default();
        meta.record_fetch(&dem, false, "2026-01-01T00:00:00Z", &[]);
        assert_eq!((meta.source_name.as_str(), meta.elevation_units.as_str(), meta.source_resolution_meters), ("arazi.tif", "ft", 5.0));
        meta.mark_stale();
        assert_eq!(meta.derived_data_status, DerivedDataStatus::Stale);
        meta.mark_recomputed();
        assert_eq!(meta.derived_data_status, DerivedDataStatus::Recomputed);
    }
}
