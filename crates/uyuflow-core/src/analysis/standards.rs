//! Design criteria: published clauses, customary presets and the engineer's own values.
//!
//! Every number carries its origin. A clause is cited only where the document's text was
//! checked; everything else is labelled a preset, and rules nobody could source have no value
//! at all, so that the application asks instead of inventing one.
//!
//! Checked texts: İller Bankası A.Ş., "İçmesuyu Tesisleri Etüt, Fizibilite ve Projelerinin
//! Hazırlanmasına Ait Teknik Şartname" (2013) and "Recommended Standards for Wastewater
//! Facilities" (Ten States Standards, 2014).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::string_enum;

string_enum! {
    pub enum DesignStandard { Ilbank = "ILBANK", TenStates = "TEN-STATES", En = "EN", Who = "WHO" }
}

impl DesignStandard {
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Ilbank => "İLBANK (Türkiye)",
            Self::TenStates => "Ten States / AWWA (US)",
            Self::En => "EN 805 / EN 752 (Europe)",
            Self::Who => "WHO / International",
        }
    }

    pub const fn short_name(self) -> &'static str {
        match self {
            Self::Ilbank => "İLBANK",
            Self::TenStates => "Ten States",
            Self::En => "EN 805/752",
            Self::Who => "WHO",
        }
    }
}

string_enum! {
    /// One design limit. Values are metric; see [`Criterion::unit`].
    pub enum Criterion {
        MinPressure = "min-pressure",
        FirePressure = "fire-pressure",
        MaxStaticPressure = "max-static-pressure",
        PrvSetting = "prv-setting",
        MinVelocity = "min-velocity",
        MaxVelocity = "max-velocity",
        MaxUnitHeadloss = "max-unit-headloss",
        MinMainDiameter = "min-main-diameter",
        MainCover = "main-cover",
        MaxWaterAge = "max-water-age",
        FireFlow = "fire-flow",
        FireDuration = "fire-duration",
        MinSewerDiameter = "min-sewer-diameter",
        MaxFullness = "max-fullness",
        MinSewerVelocity = "min-sewer-velocity",
        MaxSewerVelocity = "max-sewer-velocity",
        SewerCover = "sewer-cover",
        MaxManholeDepth = "max-manhole-depth",
        DropThreshold = "drop-threshold",
        ManholeDiameter = "manhole-diameter",
        GroundFitTolerance = "ground-fit-tolerance",
        MinForceMainVelocity = "min-force-main-velocity",
        MaxForceMainVelocity = "max-force-main-velocity",
        MinForceMainDiameter = "min-force-main-diameter",
        MinPumps = "min-pumps",
        StandbyPumps = "standby-pumps",
        WetWellFillTime = "wet-well-fill-time",
    }
}

impl Criterion {
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::MinPressure => "Minimum operating pressure",
            Self::FirePressure => "Minimum pressure during a fire",
            Self::MaxStaticPressure => "Maximum static pressure",
            Self::PrvSetting => "Pressure reducing valve setting",
            Self::MinVelocity => "Minimum velocity in mains",
            Self::MaxVelocity => "Maximum velocity in mains",
            Self::MaxUnitHeadloss => "Maximum unit head loss",
            Self::MinMainDiameter => "Minimum main diameter",
            Self::MainCover => "Minimum cover over mains",
            Self::MaxWaterAge => "Maximum water age",
            Self::FireFlow => "Fire flow",
            Self::FireDuration => "Fire duration",
            Self::MinSewerDiameter => "Minimum sewer diameter",
            Self::MaxFullness => "Maximum sewer fullness (d/D)",
            Self::MinSewerVelocity => "Minimum sewer velocity",
            Self::MaxSewerVelocity => "Maximum sewer velocity",
            Self::SewerCover => "Minimum cover over sewers",
            Self::MaxManholeDepth => "Maximum manhole depth",
            Self::DropThreshold => "Drop manhole threshold",
            Self::ManholeDiameter => "Minimum manhole diameter",
            Self::GroundFitTolerance => "Accepted ground fit deviation",
            Self::MinForceMainVelocity => "Minimum force main velocity",
            Self::MaxForceMainVelocity => "Maximum force main velocity",
            Self::MinForceMainDiameter => "Minimum force main diameter",
            Self::MinPumps => "Minimum installed pumps",
            Self::StandbyPumps => "Standby pumps",
            Self::WetWellFillTime => "Maximum wet well fill time",
        }
    }

    pub const fn unit(self) -> &'static str {
        match self {
            Self::MinPressure | Self::FirePressure | Self::MaxStaticPressure | Self::PrvSetting | Self::MainCover
            | Self::SewerCover | Self::MaxManholeDepth | Self::DropThreshold | Self::ManholeDiameter
            | Self::GroundFitTolerance => "m",
            Self::MinVelocity | Self::MaxVelocity | Self::MinSewerVelocity | Self::MaxSewerVelocity
            | Self::MinForceMainVelocity | Self::MaxForceMainVelocity => "m/s",
            Self::MaxUnitHeadloss => "m/km",
            Self::MinMainDiameter | Self::MinSewerDiameter | Self::MinForceMainDiameter => "mm",
            Self::MaxWaterAge | Self::FireDuration => "h",
            Self::FireFlow => "L/s",
            Self::WetWellFillTime => "min",
            Self::MaxFullness | Self::MinPumps | Self::StandbyPumps => "",
        }
    }

    /// Whether the limit belongs to pressurised supply (EPANET) rather than drainage (SWMM).
    pub fn is_water_supply(self) -> bool {
        self <= Self::FireDuration
    }
}

/// Where a design value comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Source {
    /// Text of the document was checked.
    Clause { document: String, clause: String },
    /// Customary starting value without a verified clause; the engineer must confirm it.
    Preset,
    /// Entered by the engineer, with an optional reference.
    Engineer(String),
    /// No value exists: ask.
    Missing,
}

impl Source {
    fn clause(document: &str, clause: &str) -> Self {
        Self::Clause { document: document.into(), clause: clause.into() }
    }

    pub fn is_verified(&self) -> bool {
        matches!(self, Self::Clause { .. } | Self::Engineer(_))
    }
}

impl std::fmt::Display for Source {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Clause { document, clause } => write!(f, "{document}, {clause}"),
            Self::Preset => f.write_str("Preset, no verified clause; confirm with the authority"),
            Self::Engineer(note) if note.trim().is_empty() => f.write_str("Set by the engineer"),
            Self::Engineer(note) => write!(f, "Set by the engineer: {}", note.trim()),
            Self::Missing => f.write_str("No source; engineer input required"),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Resolved {
    pub value: Option<f64>,
    pub source: Source,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Override {
    pub value: f64,
    /// Contract, regulation or reason.
    #[serde(default)]
    pub reference: String,
}

/// Material used for mains up to a diameter, with its aged Hazen-Williams coefficient.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MainMaterial {
    pub up_to_mm: f64,
    pub label: String,
    pub hazen_williams: f64,
}

/// Sewer pipe material up to a diameter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SewerMaterial {
    pub up_to_mm: f64,
    pub label: String,
    pub manning_n: f64,
}

/// The project's design basis. Saved with the project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DesignSettings {
    pub standard: DesignStandard,
    /// Design population; several İLBANK limits depend on it.
    pub population: Option<u32>,
    /// Buildings with three or more storeys (İLBANK tables 5.1 and 5.2).
    pub tall_buildings: bool,
    pub overrides: BTreeMap<Criterion, Override>,
    pub water_diameters_mm: Vec<f64>,
    pub sewer_diameters_mm: Vec<f64>,
    pub main_materials: Vec<MainMaterial>,
    pub sewer_materials: Vec<SewerMaterial>,
}

impl Default for DesignSettings {
    fn default() -> Self {
        let main = |up_to_mm, label: &str, hazen_williams| MainMaterial { up_to_mm, label: label.into(), hazen_williams };
        let sewer = |up_to_mm, label: &str, manning_n| SewerMaterial { up_to_mm, label: label.into(), manning_n };
        Self {
            standard: DesignStandard::Ilbank,
            population: None,
            tall_buildings: true,
            overrides: BTreeMap::new(),
            water_diameters_mm: vec![
                80.0, 100.0, 125.0, 150.0, 200.0, 250.0, 300.0, 350.0, 400.0, 500.0, 600.0, 700.0, 800.0, 1000.0, 1200.0,
            ],
            sewer_diameters_mm: vec![
                200.0, 250.0, 300.0, 350.0, 400.0, 500.0, 600.0, 800.0, 1000.0, 1200.0, 1500.0, 1800.0, 2000.0,
            ],
            main_materials: vec![main(200.0, "PE100", 140.0), main(400.0, "Ductile iron", 130.0), main(f64::MAX, "Steel", 120.0)],
            sewer_materials: vec![sewer(550.0, "HDPE / PVC", 0.012), sewer(f64::MAX, "Concrete", 0.013)],
        }
    }
}

const ILBANK_WATER: &str = "İLBANK İçmesuyu Projeleri Teknik Şartnamesi (2013)";
const TEN_STATES_WW: &str = "Recommended Standards for Wastewater Facilities (2014)";

/// Upper population bound with the values of İLBANK tables 5.1 and 5.2 for two-storey and
/// taller settlements: minimum secondary main (mm), fire flow (L/s). Fire duration is 2 h.
const ILBANK_BY_POPULATION: [(u32, [f64; 2], [f64; 2]); 6] = [
    (5_000, [65.0, 80.0], [5.0, 10.0]),
    (10_000, [65.0, 80.0], [5.0, 10.0]),
    (25_000, [80.0, 100.0], [10.0, 15.0]),
    (50_000, [100.0, 125.0], [15.0, 20.0]),
    (100_000, [125.0, 125.0], [15.0, 20.0]),
    (u32::MAX, [f64::NAN, 125.0], [f64::NAN, 25.0]),
];

impl DesignSettings {
    pub fn new(standard: DesignStandard) -> Self {
        Self { standard, ..Self::default() }
    }

    /// The standard's own value, before overrides.
    pub fn standard_value(&self, c: Criterion) -> Resolved {
        use Criterion as C;
        use DesignStandard as S;
        let preset = |v: f64| Resolved { value: Some(v), source: Source::Preset };
        let missing = || Resolved { value: None, source: Source::Missing };
        let il = |v: f64, clause: &str| Resolved { value: Some(v), source: Source::clause(ILBANK_WATER, clause) };
        let ts = |v: f64, clause: &str| Resolved { value: Some(v), source: Source::clause(TEN_STATES_WW, clause) };
        // (İLBANK, Ten States, EN, WHO)
        let by = |v: [f64; 4]| preset(v[self.standard as usize]);
        let s = self.standard;

        if s == S::Ilbank {
            let band = self.population.and_then(|p| {
                let row = ILBANK_BY_POPULATION.iter().find(|r| p <= r.0)?;
                let k = usize::from(self.tall_buildings);
                Some((row.1[k], row.2[k]))
            });
            match c {
                C::MinPressure => {
                    let (v, note) = match self.population {
                        Some(p) if p > 50_000 => (30.0, "5.9.1 (population above 50,000)"),
                        Some(_) => (20.0, "5.9.1 (population up to 50,000)"),
                        None => (20.0, "5.9.1 (population up to 50,000; 30 m above)"),
                    };
                    return il(v, note);
                }
                C::FirePressure => return il(15.0, "5.9.1"),
                C::MaxStaticPressure => return il(65.0, "5.9.1 (60 to 65 m)"),
                C::MaxVelocity => return il(2.0, "5.9.3"),
                C::MainCover => return il(1.0, "5.7.5 K (1.25 m above 2000 m altitude)"),
                C::MinMainDiameter => {
                    if let Some((d, _)) = band.filter(|b| b.0.is_finite()) {
                        return il(d, "5.9.4, table 5.2 (secondary mains, inner diameter)");
                    }
                }
                C::FireFlow => {
                    return match band.filter(|b| b.1.is_finite()) {
                        Some((_, q)) => il(q, "5.8.3, table 5.1"),
                        None => missing(),
                    };
                }
                C::FireDuration => return il(2.0, "5.8.3, table 5.1"),
                _ => {}
            }
        }
        if s == S::TenStates {
            match c {
                C::MinSewerDiameter => return ts(200.0, "33.1 (8 in)"),
                C::MinSewerVelocity => return ts(0.6, "33.41 (2 ft/s flowing full)"),
                C::MaxSewerVelocity => return ts(3.0, "33.45 (10 ft/s; protection required above)"),
                C::DropThreshold => return ts(0.61, "34.2 (24 in)"),
                C::ManholeDiameter => return ts(1.2, "34.3 (48 in)"),
                C::MinForceMainVelocity => return ts(0.6, "49.1 (2 ft/s)"),
                C::MaxForceMainVelocity => return ts(2.4, "49.1 (8 ft/s)"),
                C::MinForceMainDiameter => return ts(100.0, "49.1 (4 in, raw wastewater)"),
                C::MinPumps => return ts(2.0, "42.31"),
                C::StandbyPumps => return ts(1.0, "42.31 (peak flow with any unit out of service)"),
                C::WetWellFillTime => return ts(30.0, "42.62"),
                _ => {}
            }
        }
        match c {
            C::MinPressure => by([20.0, 24.6, 20.0, 15.0]),
            C::FirePressure => by([15.0, 14.1, 15.0, 10.0]),
            C::MaxStaticPressure => by([65.0, 56.3, 60.0, 60.0]),
            C::PrvSetting => by([45.0, 42.2, 40.0, 40.0]),
            C::MinVelocity => by([0.5, 0.6, 0.5, 0.5]),
            C::MaxVelocity => by([2.0, 2.4, 2.5, 2.0]),
            C::MaxUnitHeadloss => by([8.0, 10.0, 8.0, 10.0]),
            C::MinMainDiameter => by([100.0, 150.0, 100.0, 100.0]),
            C::MainCover => by([1.0, 1.0, 1.0, 1.0]),
            C::MaxWaterAge => preset(72.0),
            C::MinSewerDiameter => preset(200.0),
            C::MaxFullness => by([0.70, 0.75, 0.70, 0.75]),
            C::MinSewerVelocity => by([0.5, 0.6, 0.7, 0.6]),
            C::MaxSewerVelocity => preset(3.0),
            C::SewerCover => by([1.5, 1.5, 1.4, 1.2]),
            C::MaxManholeDepth => preset(8.0),
            C::DropThreshold => preset(0.6),
            C::ManholeDiameter => preset(1.0),
            C::FireFlow | C::FireDuration | C::GroundFitTolerance | C::MinForceMainVelocity | C::MaxForceMainVelocity
            | C::MinForceMainDiameter | C::MinPumps | C::StandbyPumps | C::WetWellFillTime => missing(),
        }
    }

    /// The value in force: the engineer's, else the standard's.
    pub fn resolve(&self, c: Criterion) -> Resolved {
        match self.overrides.get(&c) {
            Some(o) => Resolved { value: Some(o.value), source: Source::Engineer(o.reference.clone()) },
            None => self.standard_value(c),
        }
    }

    pub fn value(&self, c: Criterion) -> Option<f64> {
        self.resolve(c).value
    }

    /// Value of a criterion that always has at least a preset.
    fn known(&self, c: Criterion) -> f64 {
        self.value(c).unwrap_or(f64::NAN)
    }

    pub fn criteria(&self) -> DesignCriteria {
        use Criterion as C;
        DesignCriteria {
            standard: self.standard,
            min_pressure: self.known(C::MinPressure),
            fire_pressure: self.known(C::FirePressure),
            max_static_pressure: self.known(C::MaxStaticPressure),
            prv_setting: self.known(C::PrvSetting),
            min_velocity: self.known(C::MinVelocity),
            max_velocity: self.known(C::MaxVelocity),
            max_unit_headloss: self.known(C::MaxUnitHeadloss),
            min_main_mm: self.known(C::MinMainDiameter),
            main_cover: self.known(C::MainCover),
            max_water_age: self.known(C::MaxWaterAge),
            min_sewer_mm: self.known(C::MinSewerDiameter),
            max_fullness: self.known(C::MaxFullness),
            min_sewer_velocity: self.known(C::MinSewerVelocity),
            max_sewer_velocity: self.known(C::MaxSewerVelocity),
            sewer_cover: self.known(C::SewerCover),
            max_manhole_depth: self.known(C::MaxManholeDepth),
            drop_threshold: self.known(C::DropThreshold),
            ground_fit_tolerance: self.value(C::GroundFitTolerance),
        }
    }

    /// Hazen-Williams C and material for a main.
    pub fn main_material(&self, diameter_mm: f64) -> Option<&MainMaterial> {
        self.main_materials.iter().find(|m| diameter_mm <= m.up_to_mm + 0.5)
    }

    pub fn sewer_material(&self, diameter_mm: f64) -> Option<&SewerMaterial> {
        self.sewer_materials.iter().find(|m| diameter_mm <= m.up_to_mm + 0.5)
    }

    /// Greatest manhole spacing in metres for a sewer diameter.
    pub fn manhole_spacing(&self, diameter_mm: f64) -> Resolved {
        let d = diameter_mm;
        let pick = |rows: &[(f64, f64)]| rows.iter().find(|r| d <= r.0).map_or(100.0, |r| r.1);
        match self.standard {
            DesignStandard::TenStates => Resolved {
                value: Some(if d <= 400.0 { 120.0 } else { 150.0 }),
                source: Source::clause(TEN_STATES_WW, "34.1 (400 ft up to 15 in, 500 ft up to 30 in)"),
            },
            DesignStandard::Ilbank => Resolved {
                value: Some(pick(&[(550.0, 50.0), (850.0, 70.0), (1400.0, 100.0), (f64::MAX, 125.0)])),
                source: Source::Preset,
            },
            DesignStandard::En | DesignStandard::Who => Resolved {
                value: Some(pick(&[(550.0, 60.0), (850.0, 80.0), (f64::MAX, 100.0)])),
                source: Source::Preset,
            },
        }
    }

    /// Smallest and greatest gravity slope (m/m) for a diameter.
    pub fn slope_limits(&self, diameter_mm: f64) -> (f64, f64, Source) {
        let d = diameter_mm;
        // Greatest slopes are customary for every standard; high velocities are checked separately.
        let steepest = match d {
            d if d <= 310.0 => 1.0 / 15.0,
            d if d <= 610.0 => 1.0 / 25.0,
            d if d <= 1010.0 => 1.0 / 50.0,
            _ => 1.0 / 75.0,
        };
        if self.standard == DesignStandard::TenStates {
            // Nominal inches converted to millimetres, slope in per cent.
            const TABLE: [(f64, f64); 13] = [
                (200.0, 0.40), (250.0, 0.28), (300.0, 0.22), (375.0, 0.15), (450.0, 0.12), (525.0, 0.10), (600.0, 0.08),
                (675.0, 0.067), (750.0, 0.058), (825.0, 0.052), (900.0, 0.046), (975.0, 0.041), (1050.0, 0.037),
            ];
            // A size between two rows takes the smaller row's steeper, safer slope.
            let row = TABLE.iter().rev().find(|r| d >= r.0 - 1.0).unwrap_or(&TABLE[0]);
            return (row.1 / 100.0, steepest, Source::clause(TEN_STATES_WW, "33.41"));
        }
        let flattest = match d {
            d if d < 195.0 => 1.0 / 100.0,
            d if d <= 310.0 => 1.0 / 300.0,
            d if d <= 610.0 => 1.0 / 500.0,
            d if d <= 1010.0 => 1.0 / 1000.0,
            _ => 1.0 / 3000.0,
        };
        (flattest, steepest, Source::Preset)
    }

    /// Smallest catalogue size not below `mm`, and not below the minimum of the standard.
    pub fn next_main_diameter(&self, mm: f64) -> Option<f64> {
        let least = mm.max(self.known(Criterion::MinMainDiameter));
        self.water_diameters_mm.iter().copied().filter(|d| *d >= least - 0.5).reduce(f64::min)
    }

    pub fn next_sewer_diameter(&self, mm: f64) -> Option<f64> {
        let least = mm.max(self.known(Criterion::MinSewerDiameter));
        self.sewer_diameters_mm.iter().copied().filter(|d| *d >= least - 0.5).reduce(f64::min)
    }

    /// Table of every criterion with value and origin, for reports.
    pub fn table(&self) -> Vec<(Criterion, Resolved)> {
        Criterion::ALL.iter().map(|c| (*c, self.resolve(*c))).collect()
    }
}

/// Resolved limits in metric units, for the analysis code.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DesignCriteria {
    pub standard: DesignStandard,
    /// Metres of water.
    pub min_pressure: f64,
    pub fire_pressure: f64,
    pub max_static_pressure: f64,
    pub prv_setting: f64,
    /// Metres per second.
    pub min_velocity: f64,
    pub max_velocity: f64,
    /// Metres per kilometre.
    pub max_unit_headloss: f64,
    pub min_main_mm: f64,
    pub main_cover: f64,
    /// Hours.
    pub max_water_age: f64,
    pub min_sewer_mm: f64,
    pub max_fullness: f64,
    pub min_sewer_velocity: f64,
    pub max_sewer_velocity: f64,
    pub sewer_cover: f64,
    pub max_manhole_depth: f64,
    pub drop_threshold: f64,
    /// Ground fit deviation accepted without review; `None` = every deviation needs review.
    pub ground_fit_tolerance: Option<f64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ilbank_limits_follow_the_population() {
        let mut s = DesignSettings::new(DesignStandard::Ilbank);
        assert_eq!(s.value(Criterion::MinPressure), Some(20.0));
        assert_eq!(s.value(Criterion::FireFlow), None);
        s.population = Some(80_000);
        assert_eq!(s.value(Criterion::MinPressure), Some(30.0));
        assert_eq!(s.value(Criterion::MinMainDiameter), Some(125.0));
        assert_eq!(s.value(Criterion::FireFlow), Some(20.0));
        assert!(s.resolve(Criterion::FireFlow).source.is_verified());
        // The table has no two-storey row above 100,000 people.
        (s.population, s.tall_buildings) = (Some(200_000), false);
        assert_eq!(s.value(Criterion::FireFlow), None);
        assert_eq!(s.resolve(Criterion::MinMainDiameter).source, Source::Preset);
    }

    #[test]
    fn unsourced_rules_have_no_value() {
        for standard in [DesignStandard::Ilbank, DesignStandard::En, DesignStandard::Who] {
            let r = DesignSettings::new(standard).resolve(Criterion::MinForceMainVelocity);
            assert_eq!((r.value, r.source), (None, Source::Missing));
        }
        let r = DesignSettings::new(DesignStandard::TenStates).resolve(Criterion::MaxForceMainVelocity);
        assert_eq!(r.value, Some(2.4));
        assert!(r.source.to_string().contains("49.1"));
    }

    #[test]
    fn overrides_win_and_are_attributed() {
        let mut s = DesignSettings::default();
        s.overrides.insert(Criterion::MaxFullness, Override { value: 0.6, reference: "Contract 4.2".into() });
        let r = s.resolve(Criterion::MaxFullness);
        assert_eq!(r.value, Some(0.6));
        assert_eq!(r.source.to_string(), "Set by the engineer: Contract 4.2");
        assert_eq!(s.criteria().max_fullness, 0.6);
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<DesignSettings>(&json).unwrap(), s);
    }

    #[test]
    fn slopes_and_sizes() {
        let s = DesignSettings::new(DesignStandard::TenStates);
        assert!((s.slope_limits(200.0).0 - 0.004).abs() < 1e-12);
        assert!((s.slope_limits(400.0).0 - 0.0015).abs() < 1e-12);
        assert_eq!(s.next_sewer_diameter(210.0), Some(250.0));
        assert_eq!(s.next_sewer_diameter(9_000.0), None);
        assert_eq!(s.manhole_spacing(300.0).value, Some(120.0));
        for c in Criterion::ALL {
            for std in DesignStandard::ALL {
                let r = DesignSettings::new(*std).resolve(*c);
                assert_eq!(r.value.is_none(), r.source == Source::Missing, "{c} {std}");
            }
        }
    }
}
