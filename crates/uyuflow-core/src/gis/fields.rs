//! Element roles, attribute names and unit conversion shared by all exchange formats.

use std::collections::HashMap;

use crate::epanet::model::{EpanetModel, HeadlossFormula};
use crate::string_enum;
use crate::swmm::model::SwmmModel;
use crate::units::{FlowUnit, PressureUnit};
use crate::util::{fmt_num, parse_num};

string_enum! {
    /// What a drawn feature becomes. Water supply and drainage share the list: a junction is a
    /// manhole in SWMM, a pipe is a conduit, a tank is a storage unit.
    pub enum Role {
        Junction = "Junction",
        Reservoir = "Reservoir",
        Tank = "Tank",
        Outfall = "Outfall",
        Divider = "Divider",
        Pipe = "Pipe",
        Pump = "Pump",
        Valve = "Valve",
        Orifice = "Orifice",
        Weir = "Weir",
        Outlet = "Outlet",
        Subcatchment = "Subcatchment",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Shape {
    Point,
    Line,
    Area,
}

impl Role {
    pub const fn shape(self) -> Shape {
        match self {
            Self::Junction | Self::Reservoir | Self::Tank | Self::Outfall | Self::Divider => Shape::Point,
            Self::Pipe | Self::Pump | Self::Valve | Self::Orifice | Self::Weir | Self::Outlet => Shape::Line,
            Self::Subcatchment => Shape::Area,
        }
    }

    pub const fn default_for(shape: Shape) -> Self {
        match shape {
            Shape::Point => Self::Junction,
            Shape::Line => Self::Pipe,
            Shape::Area => Self::Subcatchment,
        }
    }

    /// Recognises a role in a layer, folder or type name (English and Turkish words). Only whole
    /// words count, so "Resource" is not a source and "Depot" is not a tank.
    pub fn guess(text: &str) -> Option<Self> {
        Self::guess_where(text, |_| true)
    }

    /// Like [`Self::guess`], but only roles that can be drawn as `shape`.
    pub fn guess_shape(text: &str, shape: Shape) -> Option<Self> {
        Self::guess_where(text, |r| r.shape() == shape)
    }

    fn guess_where(text: &str, accept: impl Fn(Role) -> bool) -> Option<Self> {
        // Specific words first: "main reservoir" is a reservoir, not a pipe.
        const WORDS: [(Role, &[&str]); 12] = [
            (Role::Subcatchment, &["subcatchment", "catchment", "subbasin", "basin", "watershed", "havza", "althavza"]),
            (Role::Outfall, &["outfall", "desarj"]),
            (Role::Reservoir, &["reservoir", "source", "kaynak", "well", "kuyu"]),
            (Role::Tank, &["tank", "depo", "hazne", "storage", "wetwell"]),
            (Role::Divider, &["divider"]),
            (Role::Junction, &["junction", "node", "manhole", "baca", "dugum", "hydrant", "hidrant"]),
            (Role::Orifice, &["orifice", "orifis"]),
            (Role::Weir, &["weir", "savak"]),
            (Role::Pump, &["pump", "pompa"]),
            (Role::Valve, &["valve", "vana", "prv", "psv", "pbv", "fcv", "tcv", "gpv", "pcv"]),
            (Role::Pipe, &["pipe", "conduit", "sewer", "boru", "main", "pipeline", "kolektor", "link", "kanal"]),
            (Role::Outlet, &["outlet"]),
        ];
        // Plurals and Turkish possessives: "tanks", "depolar", "su deposu".
        const ENDINGS: [&str; 8] = ["", "s", "es", "lar", "ler", "lari", "leri", "su"];
        let folded = fold(text);
        let words: Vec<&str> = folded.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
        let hit = |w: &str, k: &str| w.strip_prefix(k).is_some_and(|rest| ENDINGS.contains(&rest));
        WORDS
            .iter()
            .filter(|(r, _)| accept(*r))
            .find(|(_, keys)| words.iter().any(|w| keys.iter().any(|k| hit(w, k))))
            .map(|(r, _)| *r)
    }
}

/// Lower case with Turkish letters reduced to ASCII, for name matching only.
pub(crate) fn fold(s: &str) -> String {
    s.chars()
        .flat_map(|c| {
            match c {
                'İ' | 'I' | 'ı' => 'i',
                'Ş' | 'ş' => 's',
                'Ğ' | 'ğ' => 'g',
                'Ü' | 'ü' => 'u',
                'Ö' | 'ö' => 'o',
                'Ç' | 'ç' => 'c',
                c => c,
            }
            .to_lowercase()
        })
        .collect()
}

string_enum! {
    /// Element attributes that can be exchanged; the text is the column name written on export.
    pub enum Field {
        Id = "id",
        Kind = "kind",
        Description = "description",
        Tag = "tag",
        Elevation = "elevation",
        TotalHead = "total_head",
        BaseDemand = "base_demand",
        InitLevel = "init_level",
        MinLevel = "min_level",
        MaxLevel = "max_level",
        TankDiameter = "tank_diameter",
        Start = "start_node",
        End = "end_node",
        Length = "length",
        Diameter = "diameter",
        Roughness = "roughness",
        MinorLoss = "minor_loss",
        Status = "status",
        ValveType = "valve_type",
        Setting = "setting",
        Curve = "curve",
        Power = "power",
        Speed = "speed",
        Invert = "invert_elev",
        MaxDepth = "max_depth",
        InitDepth = "init_depth",
        SurchargeDepth = "surcharge_depth",
        PondedArea = "ponded_area",
        Ground = "ground_elev",
        BaseInflow = "base_inflow",
        OutfallType = "outfall_type",
        FixedStage = "fixed_stage",
        XsectShape = "shape",
        Geom2 = "geom2",
        Geom3 = "geom3",
        Geom4 = "geom4",
        Barrels = "barrels",
        UpInvert = "up_invert",
        DownInvert = "down_invert",
        DischargeCoeff = "discharge_coeff",
        Outlet = "outlet",
        RainGage = "rain_gage",
        Area = "area",
        ImpervPct = "imperv_pct",
        Width = "width",
        SlopePct = "slope_pct",
        NImperv = "n_imperv",
        NPerv = "n_perv",
        SImperv = "s_imperv",
        SPerv = "s_perv",
        PctZero = "pct_zero",
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Dim {
    None,
    Length,
    /// Millimetres or inches.
    Bore,
    Flow,
    /// Darcy-Weisbach roughness height; dimensionless for the other formulas.
    Roughness,
    /// m² or ft².
    Surface,
    /// Hectares or acres.
    Land,
    /// Millimetres or inches of rain.
    Rain,
    /// kW or hp.
    Power,
}

impl Field {
    /// Other spellings found in GIS data, already folded to lower-case ASCII. Names that state a
    /// unit (`diameter_mm`) are left out, because the unit may differ from the rest of the file.
    const fn synonyms(self) -> &'static [&'static str] {
        match self {
            Self::Id => &["name", "ad", "adi", "no", "node_id", "link_id", "pipe_id", "label", "kod"],
            Self::Kind => &["type", "tip", "tur", "element_type"],
            Self::Description => &["desc", "aciklama", "comment", "notes"],
            Self::Elevation => &["elev", "kot", "z", "zemin_kotu", "ground_level"],
            Self::TotalHead => &["totalhead", "hgl_fixed"],
            Self::BaseDemand => &["basedemand", "demand_base", "ihtiyac", "debi"],
            Self::Start => &[
                "from_node",
                "from",
                "node1",
                "startnode",
                "fromnode",
                "us_node",
                "upstream",
                "baslangic",
                "bas_dugum",
            ],
            Self::End => {
                &["to_node", "to", "node2", "endnode", "tonode", "ds_node", "downstream", "bitis", "bit_dugum"]
            }
            Self::Length => &["uzunluk", "boy"],
            Self::Diameter => &["diam", "dia", "dn", "cap", "geom1"],
            Self::Roughness => &["rough", "puruzluluk", "manning", "hazen", "c_factor"],
            Self::MinorLoss => &["minorloss"],
            Self::Status => &["durum"],
            Self::Invert => &["invertelev", "invert", "invert_elevation", "akar_kotu", "akar_kot"],
            Self::MaxDepth => &["maxdepth", "depth_max", "derinlik"],
            Self::Ground => &["ground", "rim", "rim_elev", "cover_level", "groundelev", "kapak_kotu"],
            Self::BaseInflow => &["baseinflow", "inflow_base"],
            Self::Area => &["alan"],
            Self::ImpervPct => &["imperv", "pct_imperv", "impervious", "percent_imperv"],
            Self::SlopePct => &["slope", "pct_slope", "egim"],
            Self::RainGage => &["raingage", "rain_gauge", "gage"],
            Self::OutfallType => &["outfalltype"],
            _ => &[],
        }
    }

    /// Field a column of a foreign table most likely holds. Exact names only, never fragments.
    pub fn from_column(name: &str) -> Option<Self> {
        let n = fold(name.trim()).replace([' ', '-'], "_");
        Self::ALL.iter().copied().find(|f| f.as_str() == n).or_else(|| {
            Self::ALL.iter().copied().find(|f| f.synonyms().contains(&n.as_str()) || f.as_str().replace('_', "") == n)
        })
    }

    const fn dim(self, swmm: bool) -> Dim {
        match self {
            Self::Elevation
            | Self::TotalHead
            | Self::InitLevel
            | Self::MinLevel
            | Self::MaxLevel
            | Self::TankDiameter
            | Self::Length
            | Self::Invert
            | Self::MaxDepth
            | Self::InitDepth
            | Self::SurchargeDepth
            | Self::Ground
            | Self::FixedStage
            | Self::UpInvert
            | Self::DownInvert
            | Self::Width => Dim::Length,
            Self::Diameter => {
                if swmm {
                    Dim::Length
                } else {
                    Dim::Bore
                }
            }
            Self::BaseDemand | Self::BaseInflow => Dim::Flow,
            Self::Roughness => {
                if swmm {
                    Dim::None
                } else {
                    Dim::Roughness
                }
            }
            Self::PondedArea => Dim::Surface,
            Self::Area => Dim::Land,
            Self::SImperv | Self::SPerv => Dim::Rain,
            Self::Power => Dim::Power,
            _ => Dim::None,
        }
    }
}

/// Unit system of a file or a project.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Units {
    pub flow: FlowUnit,
    pub pressure: PressureUnit,
    /// `None` for drainage models.
    pub headloss: Option<HeadlossFormula>,
}

impl Units {
    pub fn of_epanet(m: &EpanetModel) -> Self {
        let h = &m.hydraulics;
        Self { flow: h.flow_units, pressure: h.pressure_unit(), headloss: Some(h.headloss) }
    }

    pub fn of_swmm(m: &SwmmModel) -> Self {
        let flow = m.options.flow_units.flow_unit();
        Self { flow, pressure: PressureUnit::default_for(flow), headloss: None }
    }

    const fn is_swmm(&self) -> bool {
        self.headloss.is_none()
    }

    /// Factor that turns a value of `field` in `self` units into `to` units.
    pub fn factor(&self, to: &Self, field: Field) -> f64 {
        const KW_PER_HP: f64 = 0.745_699_872;
        let len = self.flow.meters_per_length() / to.flow.meters_per_length();
        let bore = self.flow.mm_per_diameter() / to.flow.mm_per_diameter();
        let us_si = |us: f64| match (self.flow.is_si(), to.flow.is_si()) {
            (false, true) => us,
            (true, false) => 1.0 / us,
            _ => 1.0,
        };
        // A bore written by the other engine changes between mm (or in) and m (or ft).
        if field == Field::Diameter && self.is_swmm() != to.is_swmm() {
            let to_m = |u: &Self| {
                if u.is_swmm() { u.flow.meters_per_length() } else { u.flow.mm_per_diameter() / 1000.0 }
            };
            return to_m(self) / to_m(to);
        }
        match field.dim(to.is_swmm()) {
            Dim::None => 1.0,
            Dim::Length => len,
            Dim::Bore | Dim::Rain => bore,
            Dim::Flow => self.flow.lps_per_unit() / to.flow.lps_per_unit(),
            // mm or 0.001 ft.
            Dim::Roughness if to.headloss == Some(HeadlossFormula::DarcyWeisbach) => len,
            Dim::Roughness => 1.0,
            Dim::Surface => len * len,
            Dim::Land => us_si(crate::units::ACRE_M2 / crate::units::HECTARE_M2),
            Dim::Power => us_si(KW_PER_HP),
        }
    }
}

/// Attribute value as stored in a table cell.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Num(f64),
    Text(String),
}

impl Value {
    pub fn num(v: Option<f64>) -> Self {
        v.filter(|v| v.is_finite()).map_or(Self::Null, Self::Num)
    }

    /// Empty text becomes `Null`.
    pub fn text(s: impl Into<String>) -> Self {
        let s = s.into();
        if s.trim().is_empty() { Self::Null } else { Self::Text(s) }
    }

    pub fn as_num(&self) -> Option<f64> {
        match self {
            Self::Num(v) => Some(*v),
            // GIS text columns often carry decimal commas.
            Self::Text(s) => parse_num(s).or_else(|| parse_num(&s.replace(',', "."))),
            Self::Null => None,
        }
    }

    pub fn as_text(&self) -> Option<String> {
        match self {
            Self::Num(v) => Some(fmt_num(*v)),
            Self::Text(s) => Some(s.trim().to_owned()).filter(|s| !s.is_empty()),
            Self::Null => None,
        }
    }
}

/// Attributes of one imported feature.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Attrs(pub HashMap<Field, Value>);

impl Attrs {
    /// Stores a table column under the field its name stands for. The exact column name wins over
    /// a synonym. False when the name means nothing here.
    pub fn insert(&mut self, column: &str, v: Value) -> bool {
        let Some(f) = Field::from_column(column) else { return false };
        if v != Value::Null && (f.as_str().eq_ignore_ascii_case(column.trim()) || !self.0.contains_key(&f)) {
            self.0.insert(f, v);
        }
        true
    }

    /// True when a number in here means something different in another unit system.
    pub fn has_dimensions(&self, u: &Units) -> bool {
        self.0.iter().any(|(f, v)| f.dim(u.is_swmm()) != Dim::None && v.as_num().is_some_and(|v| v != 0.0))
    }

    pub fn num(&self, f: Field) -> Option<f64> {
        self.0.get(&f)?.as_num().filter(|v| v.is_finite())
    }

    pub fn text(&self, f: Field) -> Option<String> {
        self.0.get(&f)?.as_text()
    }

    /// Converts every dimensional value from the file's units to the project's.
    pub fn convert(&mut self, from: &Units, to: &Units) {
        use crate::swmm::model::XsectShape as X;
        let len = from.flow.meters_per_length() / to.flow.meters_per_length();
        let valve = self.text(Field::ValveType).unwrap_or_default().to_ascii_uppercase();
        let weir = self.text(Field::Kind).and_then(|k| Role::guess(&k)) == Some(Role::Weir);
        let shape = self.text(Field::XsectShape).and_then(|s| X::parse(&s));
        for (f, v) in &mut self.0 {
            let k = match f {
                Field::Setting => match valve.as_str() {
                    "PRV" | "PSV" | "PBV" => from.pressure.meters_per_unit() / to.pressure.meters_per_unit(),
                    "FCV" => from.flow.lps_per_unit() / to.flow.lps_per_unit(),
                    _ => 1.0,
                },
                // Q = C L H^1.5, so C carries the square root of a length.
                Field::DischargeCoeff if weir => len.sqrt(),
                // The second dimension of a force main is its roughness coefficient.
                Field::Geom2 if shape != Some(X::ForceMain) => len,
                Field::Geom3 if matches!(shape, Some(X::RectTriangular | X::RectRound | X::ModBasketHandle)) => len,
                _ => from.factor(to, *f),
            };
            if k != 1.0
                && let Some(x) = v.as_num()
            {
                *v = Value::Num(x * k);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roles_are_recognised_by_whole_words() {
        for (text, role) in [
            ("Junctions (9)", Some(Role::Junction)),
            ("UYU_PIPES_MAINS", Some(Role::Pipe)),
            ("Su Deposu", Some(Role::Tank)),
            ("SU DEPOLARI", Some(Role::Tank)),
            ("Vanalar", Some(Role::Valve)),
            ("BORULAR", Some(Role::Pipe)),
            ("Bacalar", Some(Role::Junction)),
            ("DEŞARJ", Some(Role::Outfall)),
            ("Resources", None),
            ("Depot", None),
            ("Storage Units (1)", Some(Role::Tank)),
            ("UYU_SUBCATCHMENTS", Some(Role::Subcatchment)),
            ("", None),
            ("Valve (PRV)", Some(Role::Valve)),
            ("Main KAYNAK", Some(Role::Reservoir)),
        ] {
            assert_eq!(Role::guess(text), role, "{text}");
        }
        assert_eq!(Role::guess_shape("Pump station manhole", Shape::Point), Some(Role::Junction));
        assert_eq!(Role::guess_shape("Main Street", Shape::Point), None);
    }

    #[test]
    fn columns_match_exactly_or_by_known_synonym() {
        assert_eq!(Field::from_column("From_Node"), Some(Field::Start));
        assert_eq!(Field::from_column("Çap"), Some(Field::Diameter));
        assert_eq!(Field::from_column("KOT"), Some(Field::Elevation));
        assert_eq!(Field::from_column("baseDemand"), Some(Field::BaseDemand));
        assert_eq!(Field::from_column("lengthening"), None);
    }

    #[test]
    fn unit_factors() {
        let units = |flow, headloss| Units { flow, pressure: PressureUnit::default_for(flow), headloss };
        let gpm = units(FlowUnit::Gpm, Some(HeadlossFormula::DarcyWeisbach));
        let lps = units(FlowUnit::Lps, Some(HeadlossFormula::DarcyWeisbach));
        assert_eq!(gpm.factor(&lps, Field::Diameter), 25.4);
        assert_eq!(gpm.factor(&lps, Field::Length), 0.3048);
        assert!((gpm.factor(&lps, Field::BaseDemand) - 0.063_090_196).abs() < 1e-8);
        // 1 millifoot of roughness is 0.3048 mm.
        assert_eq!(gpm.factor(&lps, Field::Roughness), 0.3048);
        // 200 mm of an EPANET file is 0.2 m in SWMM.
        assert!((lps.factor(&units(FlowUnit::Lps, None), Field::Diameter) - 0.001).abs() < 1e-15);
        assert!((units(FlowUnit::Cfs, None).factor(&units(FlowUnit::Cms, None), Field::Area) - 0.404_686).abs() < 1e-6);

        let mut prv = Attrs([(Field::ValveType, Value::Text("PRV".into())), (Field::Setting, Value::Num(50.0))].into());
        prv.convert(&gpm, &lps);
        assert!((prv.num(Field::Setting).unwrap() - 35.17).abs() < 0.01);
    }
}
