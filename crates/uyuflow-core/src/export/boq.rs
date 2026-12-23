//! Bill of quantities priced with the project's own unit rates.
//!
//! Quantities come from the model; prices only from the [`UnitRates`] of the project. A work item
//! without a matching rate stays in the bill and is reported as unpriced instead of being guessed.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::analysis::standards::{Criterion, DesignSettings};
use crate::epanet::model::{EpanetModel, PumpStatus};
use crate::string_enum;
use crate::swmm::model::{StorageShape, SwmmModel, SwmmNodeView, XsectShape};
use crate::util::{csv_field, fmt_trim, parse_num};

string_enum! {
    pub enum Currency { Try = "TRY", Usd = "USD", Eur = "EUR" }
}

impl Currency {
    pub const fn symbol(self) -> &'static str {
        match self {
            Self::Try => "₺",
            Self::Usd => "$",
            Self::Eur => "€",
        }
    }
}

string_enum! {
    pub enum WorkItem {
        WaterPipe = "water-pipe",
        SewerPipe = "sewer-pipe",
        ForceMain = "force-main",
        Excavation = "excavation",
        Shoring = "shoring",
        Bedding = "bedding",
        Backfill = "backfill",
        Manhole = "manhole",
        DropManhole = "drop-manhole",
        Valve = "valve",
        Pump = "pump",
        Tank = "tank",
        WetWell = "wet-well",
        Outfall = "outfall",
    }
}

impl WorkItem {
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::WaterPipe => "Water main, supplied and laid",
            Self::SewerPipe => "Gravity sewer, supplied and laid",
            Self::ForceMain => "Force main, supplied and laid",
            Self::Excavation => "Trench excavation",
            Self::Shoring => "Trench shoring",
            Self::Bedding => "Pipe bedding",
            Self::Backfill => "Trench backfill",
            Self::Manhole => "Manhole",
            Self::DropManhole => "Drop connection at manhole",
            Self::Valve => "Valve with chamber",
            Self::Pump => "Pump",
            Self::Tank => "Storage tank",
            Self::WetWell => "Wet well or storage unit",
            Self::Outfall => "Outfall structure",
        }
    }

    pub const fn unit(self) -> &'static str {
        match self {
            Self::WaterPipe | Self::SewerPipe | Self::ForceMain => "m",
            Self::Excavation | Self::Bedding | Self::Backfill => "m³",
            Self::Shoring => "m²",
            Self::Tank | Self::WetWell => "m³",
            Self::Manhole | Self::DropManhole | Self::Valve | Self::Pump | Self::Outfall => "each",
        }
    }

    /// What `size` and `up_to` measure; empty when the item has no size.
    pub const fn size_unit(self) -> &'static str {
        match self {
            Self::WaterPipe | Self::SewerPipe | Self::ForceMain | Self::Valve | Self::Outfall => "mm",
            Self::Excavation | Self::Shoring | Self::Manhole | Self::DropManhole => "m deep",
            Self::Pump => "kW",
            Self::Tank | Self::WetWell => "m³",
            Self::Bedding | Self::Backfill => "",
        }
    }
}

/// One price of the schedule.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UnitRate {
    pub item: WorkItem,
    /// Pipe material or valve type; empty = any.
    #[serde(default)]
    pub spec: String,
    /// Applies to sizes up to and including this; `None` = any size.
    #[serde(default)]
    pub up_to: Option<f64>,
    pub rate: f64,
}

/// Trench geometry used for the earthwork quantities.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrenchRules {
    /// Working space on each side of the pipe, by diameter up to (mm).
    pub side_clearance: Vec<(f64, f64)>,
    /// Least width for trenches up to `shallow_depth` and for deeper ones.
    pub min_width_shallow: f64,
    pub min_width_deep: f64,
    pub shallow_depth: f64,
    pub bedding_thickness: f64,
    /// Trenches deeper than this are shored on both sides.
    pub shoring_from_depth: f64,
}

/// Widths of the İLBANK specification for water supply projects (2013), clause 5.7.5 K.
/// Bedding thickness and shoring depth are customary values to be confirmed.
impl Default for TrenchRules {
    fn default() -> Self {
        Self {
            side_clearance: vec![(400.0, 0.20), (700.0, 0.35), (f64::MAX, 0.60)],
            min_width_shallow: 0.60,
            min_width_deep: 0.80,
            shallow_depth: 1.75,
            bedding_thickness: 0.10,
            shoring_from_depth: 1.50,
        }
    }
}

impl TrenchRules {
    pub fn width(&self, diameter_m: f64, depth_m: f64) -> f64 {
        let mm = diameter_m * 1000.0;
        let side = self.side_clearance.iter().find(|r| mm <= r.0).map_or(0.6, |r| r.1);
        let least = if depth_m <= self.shallow_depth { self.min_width_shallow } else { self.min_width_deep };
        (diameter_m + 2.0 * side).max(least)
    }
}

/// The project's price schedule.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UnitRates {
    pub currency: Currency,
    /// Origin of the prices, for example "ÇŞB birim fiyatları 2026/1".
    pub source: String,
    pub rates: Vec<UnitRate>,
    pub trench: TrenchRules,
    /// Added to the subtotal, in per cent.
    pub contingency_pct: f64,
    pub vat_pct: f64,
}

impl Default for UnitRates {
    fn default() -> Self {
        Self {
            currency: Currency::Try,
            source: String::new(),
            rates: Vec::new(),
            trench: TrenchRules::default(),
            contingency_pct: 0.0,
            vat_pct: 0.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("line {line}: {message}")]
pub struct RateError {
    pub line: usize,
    pub message: String,
}

const CSV_HEADER: &str = "item,spec,up_to,unit,rate";

impl UnitRates {
    pub fn is_empty(&self) -> bool {
        self.rates.is_empty()
    }

    /// Unsourced round numbers that show how a schedule is structured. The source text says so
    /// and is printed with every estimate.
    pub fn example() -> Self {
        let mut rates = Vec::new();
        let mut add = |item, spec: &str, rows: &[(f64, f64)]| {
            rates.extend(rows.iter().map(|&(up_to, rate)| UnitRate {
                item,
                spec: spec.into(),
                up_to: up_to.is_finite().then_some(up_to),
                rate,
            }));
        };
        const ANY: f64 = f64::INFINITY;
        let water = [
            (63.0, 30.0), (80.0, 42.0), (100.0, 55.0), (125.0, 68.0), (150.0, 82.0), (200.0, 112.0), (250.0, 155.0),
            (300.0, 198.0), (350.0, 245.0), (400.0, 298.0), (500.0, 415.0), (600.0, 545.0), (700.0, 685.0),
            (800.0, 840.0), (1000.0, 1160.0),
        ];
        add(WorkItem::WaterPipe, "", &water);
        add(WorkItem::ForceMain, "", &water);
        add(
            WorkItem::SewerPipe,
            "",
            &[
                (150.0, 44.0), (200.0, 64.0), (250.0, 84.0), (300.0, 110.0), (350.0, 140.0), (400.0, 175.0),
                (500.0, 248.0), (600.0, 332.0), (800.0, 515.0), (1000.0, 725.0), (1200.0, 960.0), (1500.0, 1380.0),
            ],
        );
        add(WorkItem::Excavation, "", &[(2.5, 12.0), (4.0, 18.0), (ANY, 28.0)]);
        add(WorkItem::Shoring, "", &[(ANY, 15.0)]);
        add(WorkItem::Bedding, "", &[(ANY, 30.0)]);
        add(WorkItem::Backfill, "", &[(ANY, 14.0)]);
        add(WorkItem::Manhole, "", &[(2.0, 1200.0), (4.0, 2200.0), (ANY, 4000.0)]);
        add(WorkItem::DropManhole, "", &[(ANY, 3500.0)]);
        add(WorkItem::Valve, "PRV", &[(ANY, 14_000.0)]);
        add(WorkItem::Valve, "", &[(150.0, 1500.0), (300.0, 3500.0), (ANY, 8000.0)]);
        add(WorkItem::Pump, "", &[(ANY, 45_000.0)]);
        add(WorkItem::Tank, "", &[(ANY, 400.0)]);
        add(WorkItem::WetWell, "", &[(ANY, 600.0)]);
        add(WorkItem::Outfall, "", &[(ANY, 2500.0)]);
        Self {
            currency: Currency::Usd,
            source: "Example rates, not market prices. Replace before use.".into(),
            rates,
            ..Self::default()
        }
    }

    /// Best matching price: a rate for the exact spec wins over one for any spec, then the
    /// smallest size class that contains `size`. An unknown size matches only sizeless rates.
    /// `RECT_CLOSED, 2 m wide` also takes the rate for `RECT_CLOSED`.
    pub fn find(&self, item: WorkItem, spec: &str, size: Option<f64>) -> Option<f64> {
        let kind = spec.split_once(", ").filter(|_| spec.ends_with(" m wide")).map_or(spec, |x| x.0);
        let pick = |exact: bool| {
            self.rates
                .iter()
                .filter(|r| r.item == item && r.rate.is_finite())
                .filter(|r| if exact { !r.spec.is_empty() && [spec, kind].iter().any(|s| r.spec.eq_ignore_ascii_case(s)) } else { r.spec.is_empty() })
                .filter(|r| match (r.up_to, size) {
                    (None, _) => true,
                    (Some(limit), Some(s)) => s <= limit * (1.0 + 1e-6) + 1e-9,
                    (Some(_), None) => false,
                })
                .min_by(|a, b| a.up_to.unwrap_or(f64::INFINITY).total_cmp(&b.up_to.unwrap_or(f64::INFINITY)))
                .map(|r| r.rate)
        };
        pick(true).or_else(|| pick(false))
    }

    pub fn to_csv(&self) -> String {
        let mut out = format!("# currency,{}\n# source,{}\n{CSV_HEADER}\n", self.currency, csv_field(&self.source));
        for r in &self.rates {
            let size = r.up_to.map(|v| fmt_trim(v, 4)).unwrap_or_default();
            let _ = writeln!(out, "{},{},{},{},{}", r.item, csv_field(&r.spec), size, r.item.unit(), fmt_trim(r.rate, 4));
        }
        out
    }

    /// Replaces currency, source and prices with those of a CSV file (`,` or `;` separated; with
    /// `;` a decimal comma is accepted). Any unusable line fails the import as a whole.
    pub fn import_csv(&mut self, text: &str) -> Result<usize, RateError> {
        let (mut currency, mut source, mut rates) = (self.currency, String::new(), Vec::new());
        let sep = match text.lines().find(|l| !l.trim().is_empty() && !l.starts_with('#')) {
            Some(l) if l.contains(';') => ';',
            _ => ',',
        };
        for (i, raw) in text.lines().enumerate() {
            let err = |message: String| RateError { line: i + 1, message };
            let line = raw.trim();
            if line.is_empty() {
                continue;
            }
            if let Some(meta) = line.strip_prefix('#') {
                let fields = split_csv(meta.trim(), if meta.contains(';') && !meta.contains(',') { ';' } else { ',' });
                match (fields.first().map(|f| f.trim()), fields.get(1)) {
                    (Some("currency"), Some(v)) => {
                        currency = Currency::parse(v).ok_or_else(|| err(format!("unknown currency \"{v}\"")))?;
                    }
                    (Some("source"), Some(v)) => source = v.trim().to_owned(),
                    _ => {}
                }
                continue;
            }
            let f = split_csv(line, sep);
            if f[0].trim().eq_ignore_ascii_case("item") {
                continue;
            }
            if f.len() < 5 {
                return Err(err(format!("expected {CSV_HEADER}")));
            }
            let number = |s: &str| {
                let s = s.trim();
                let s = if sep == ';' { s.replace(',', ".") } else { s.to_owned() };
                parse_num(&s).filter(|v| v.is_finite() && *v >= 0.0)
            };
            let item = WorkItem::parse(&f[0]).ok_or_else(|| err(format!("unknown work item \"{}\"", f[0].trim())))?;
            let up_to = match f[2].trim() {
                "" => None,
                s => Some(number(s).ok_or_else(|| err(format!("size \"{s}\" is not a number")))?),
            };
            let unit = f[3].trim().replace("m3", "m³").replace("m2", "m²");
            if !unit.is_empty() && unit != item.unit() {
                return Err(err(format!("{item} is priced per {}, not per {unit}", item.unit())));
            }
            let rate = number(&f[4]).ok_or_else(|| err(format!("rate \"{}\" is not a number", f[4].trim())))?;
            rates.push(UnitRate { item, spec: f[1].trim().to_owned(), up_to, rate });
        }
        if rates.is_empty() {
            return Err(RateError { line: 1, message: "the file contains no rates".into() });
        }
        let n = rates.len();
        (self.currency, self.source, self.rates) = (currency, source, rates);
        Ok(n)
    }
}

/// Splits one CSV record with `"` quoting.
fn split_csv(line: &str, sep: char) -> Vec<String> {
    let (mut out, mut cur, mut quoted) = (Vec::new(), String::new(), false);
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cur.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            c if c == sep && !quoted => out.push(std::mem::take(&mut cur)),
            c => cur.push(c),
        }
    }
    out.push(cur);
    out
}

#[derive(Debug, Clone, PartialEq)]
pub struct BoqLine {
    pub item: WorkItem,
    pub spec: String,
    /// Size class shown in the bill, e.g. `Ø200 mm`.
    pub size: String,
    pub quantity: f64,
    pub rate: Option<f64>,
}

impl BoqLine {
    pub fn amount(&self) -> Option<f64> {
        self.rate.map(|r| r * self.quantity)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct BillOfQuantities {
    pub currency: Currency,
    pub source: String,
    pub lines: Vec<BoqLine>,
    pub contingency_pct: f64,
    pub vat_pct: f64,
    /// Elements left out and why.
    pub notes: Vec<String>,
}

impl BillOfQuantities {
    pub fn subtotal(&self) -> f64 {
        self.lines.iter().filter_map(BoqLine::amount).sum()
    }

    pub fn contingency(&self) -> f64 {
        self.subtotal() * self.contingency_pct / 100.0
    }

    pub fn vat(&self) -> f64 {
        (self.subtotal() + self.contingency()) * self.vat_pct / 100.0
    }

    pub fn total(&self) -> f64 {
        self.subtotal() + self.contingency() + self.vat()
    }

    pub fn unpriced(&self) -> usize {
        self.lines.iter().filter(|l| l.rate.is_none()).count()
    }

    pub fn is_priced(&self) -> bool {
        self.lines.iter().any(|l| l.rate.is_some())
    }

    /// Total length of pipe in metres.
    pub fn pipe_length(&self) -> f64 {
        use WorkItem::{ForceMain, SewerPipe, WaterPipe};
        self.lines.iter().filter(|l| matches!(l.item, WaterPipe | SewerPipe | ForceMain)).map(|l| l.quantity).sum()
    }

    pub fn to_csv(&self) -> String {
        let mut out = String::from("No,Work item,Type,Size,Unit,Quantity,Rate,Amount,Currency\n");
        for (i, l) in self.lines.iter().enumerate() {
            let num = |v: Option<f64>| v.map(|v| format!("{v:.2}")).unwrap_or_default();
            let _ = writeln!(
                out,
                "{},{},{},{},{},{:.2},{},{},{}",
                i + 1,
                csv_field(l.item.display_name()),
                csv_field(&l.spec),
                csv_field(&l.size),
                l.item.unit(),
                l.quantity,
                num(l.rate),
                num(l.amount()),
                self.currency,
            );
        }
        if self.is_priced() {
            let mut sum = |label: &str, v: f64| {
                let _ = writeln!(out, ",{},,,,,,{v:.2},{}", csv_field(label), self.currency);
            };
            sum("Subtotal", self.subtotal());
            if self.contingency_pct != 0.0 {
                sum(&format!("Contingency {}%", fmt_trim(self.contingency_pct, 2)), self.contingency());
            }
            if self.vat_pct != 0.0 {
                sum(&format!("VAT {}%", fmt_trim(self.vat_pct, 2)), self.vat());
            }
            sum(if self.unpriced() > 0 { "Total of the priced items" } else { "Total" }, self.total());
        }
        for n in self.remarks() {
            let _ = writeln!(out, ",{}", csv_field(&n));
        }
        out
    }

    pub fn to_markdown(&self) -> String {
        let mut out = String::from("| No | Work item | Type | Size | Unit | Quantity | Rate | Amount |\n|---:|---|---|---|---|---:|---:|---:|\n");
        for (i, l) in self.lines.iter().enumerate() {
            let num = |v: Option<f64>| v.map_or_else(|| "no rate".to_owned(), |v| format!("{v:.2}"));
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} | {} | {:.2} | {} | {} |",
                i + 1,
                l.item.display_name(),
                l.spec.replace('|', "/"),
                l.size,
                l.item.unit(),
                l.quantity,
                num(l.rate),
                num(l.amount())
            );
        }
        let _ = match (self.is_priced(), self.unpriced()) {
            (false, _) => writeln!(out, "\nTotal: not priced\n"),
            (true, 0) => writeln!(out, "\nTotal: {:.2} {}\n", self.total(), self.currency),
            (true, _) => writeln!(out, "\nTotal of the priced items: {:.2} {}\n", self.total(), self.currency),
        };
        for n in self.remarks() {
            let _ = writeln!(out, "- {n}");
        }
        out
    }

    /// Rate source, missing prices and omissions, to be shown with every estimate.
    pub fn remarks(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.is_priced() {
            let source = if self.source.trim().is_empty() { "not stated" } else { self.source.trim() };
            out.push(format!("Unit rate source: {source}"));
        }
        match self.unpriced() {
            0 => {}
            n => out.push(format!("{n} of {} items have no unit rate and are not in the total", self.lines.len())),
        }
        out.extend(self.notes.iter().cloned());
        out
    }
}

/// Sums quantities by item, spec and size class.
struct Builder<'a> {
    rates: &'a UnitRates,
    /// Key: item, spec, size in thousandths (`i64::MAX` = none). Value: quantity.
    lines: BTreeMap<(WorkItem, String, i64), f64>,
    notes: Vec<String>,
}

const NO_SIZE: i64 = i64::MAX;

impl<'a> Builder<'a> {
    fn new(rates: &'a UnitRates) -> Self {
        Self { rates, lines: BTreeMap::new(), notes: Vec::new() }
    }

    fn add(&mut self, item: WorkItem, spec: &str, size: Option<f64>, quantity: f64) {
        if quantity > 0.0 && quantity.is_finite() {
            let key = size.map_or(NO_SIZE, |s| (s * 1000.0).round() as i64);
            *self.lines.entry((item, spec.to_owned(), key)).or_default() += quantity;
        }
    }

    /// Earthwork for one pipe run. `across` is the width of one barrel, `area` its section in m²
    /// and `depth` ground to pipe invert.
    fn trench(&mut self, length: f64, across: f64, area: f64, depth: f64, barrels: f64) {
        let t = &self.rates.trench;
        let total = depth + t.bedding_thickness;
        let width = t.width(across, total) + (barrels - 1.0) * (across + 0.2);
        let (bedding, shored) = (width * t.bedding_thickness * length, total > t.shoring_from_depth);
        let volume = width * total * length;
        let pipe = barrels * area * length;
        // Prices usually change per depth class, so the bill groups by half metres.
        let class = Some((total * 2.0).ceil() / 2.0);
        self.add(WorkItem::Excavation, "", class, volume);
        if shored {
            self.add(WorkItem::Shoring, "", class, 2.0 * total * length);
        }
        self.add(WorkItem::Bedding, "", None, bedding);
        self.add(WorkItem::Backfill, "", None, volume - bedding - pipe);
    }

    fn finish(self) -> BillOfQuantities {
        let lines = self
            .lines
            .into_iter()
            .map(|((item, spec, key), quantity)| {
                let size = (key != NO_SIZE).then_some(key as f64 / 1000.0);
                let label = size.map_or_else(String::new, |s| match item.size_unit() {
                    // The height; the shape is in the spec.
                    "mm" if XsectShape::parse(spec.split(',').next().unwrap_or_default()).is_some() => {
                        format!("{} mm high", fmt_trim(s, 1))
                    }
                    "mm" => format!("Ø{} mm", fmt_trim(s, 1)),
                    "m deep" => format!("up to {} m deep", fmt_trim(s, 1)),
                    u => format!("{} {u}", fmt_trim(s, 1)),
                });
                BoqLine { rate: self.rates.find(item, &spec, size), item, spec, size: label, quantity }
            })
            .collect();
        BillOfQuantities {
            currency: self.rates.currency,
            source: self.rates.source.clone(),
            lines,
            contingency_pct: self.rates.contingency_pct,
            vat_pct: self.rates.vat_pct,
            notes: self.notes,
        }
    }
}

fn circle(d: f64) -> f64 {
    std::f64::consts::FRAC_PI_4 * d * d
}

/// Bill for a water supply network. Mains are assumed at the design basis' minimum cover, since
/// an EPANET model has no trench depths.
pub fn for_epanet(m: &EpanetModel, design: &DesignSettings, rates: &UnitRates) -> BillOfQuantities {
    let units = m.hydraulics.flow_units;
    let (to_m, to_mm) = (units.meters_per_length(), units.mm_per_diameter());
    let cover = design.value(Criterion::MainCover).unwrap_or(1.0);
    let mut b = Builder::new(rates);
    for p in &m.pipes {
        let (mm, length) = (p.diameter * to_mm, p.length * to_m);
        let material = design.main_material(mm).map_or("", |x| x.label.as_str());
        b.add(WorkItem::WaterPipe, material, Some(mm.round()), length);
        b.trench(length, mm / 1000.0, circle(mm / 1000.0), cover + mm / 1000.0, 1.0);
    }
    for v in &m.valves {
        b.add(WorkItem::Valve, v.kind.as_str(), Some((v.diameter * to_mm).round()), 1.0);
    }
    for p in &m.pumps {
        // Only constant power pumps state their power; it is in kW or hp.
        let kw = p.power.map(|w| if units.is_si() { w } else { w * 0.745_7 });
        let spec = if p.status == PumpStatus::Closed { "standby" } else { "" };
        b.add(WorkItem::Pump, spec, kw, 1.0);
    }
    for t in &m.tanks {
        let d = t.diameter * to_m;
        let volume = match m.curve(&t.volume_curve) {
            Some(c) => c.points.iter().map(|p| p.y).fold(0.0, f64::max) * to_m.powi(3),
            None => std::f64::consts::FRAC_PI_4 * d * d * (t.max_level - t.min_level) * to_m + t.min_volume * to_m.powi(3),
        };
        b.add(WorkItem::Tank, "", Some(volume.round()), volume);
    }
    if !m.pipes.is_empty() {
        b.notes.push(format!("Trench depth assumed from {} m cover over the pipe crown", fmt_trim(cover, 2)));
    }
    b.finish()
}

/// Bill for a drainage network, with trench depths from ground levels and conduit inverts.
pub fn for_swmm(m: &SwmmModel, design: &DesignSettings, rates: &UnitRates) -> BillOfQuantities {
    let to_m = m.options.flow_units.meters_per_length();
    let threshold = design.value(Criterion::DropThreshold).unwrap_or(0.6);
    let mut b = Builder::new(rates);
    let nodes: std::collections::HashMap<_, _> = m.nodes().map(|n| (n.id, n)).collect();
    let mut natural = 0usize;
    for c in &m.conduits {
        let length = c.length * to_m;
        let (Some(from), Some(to)) = (nodes.get(c.from.as_str()), nodes.get(c.to.as_str())) else { continue };
        // A connection in the model, not a pipe in the ground.
        if c.section.shape == XsectShape::Dummy {
            continue;
        }
        if c.section.shape.is_open() {
            natural += 1;
            continue;
        }
        let mm = c.section.height() * to_m * 1000.0;
        let force_main = c.section.shape == XsectShape::ForceMain;
        let (item, material) = if force_main {
            (WorkItem::ForceMain, design.main_material(mm).map_or("", |x| x.label.as_str()))
        } else {
            (WorkItem::SewerPipe, design.sewer_material(mm).map_or("", |x| x.label.as_str()))
        };
        // These shapes have a width of their own; that of the others follows from the height.
        let wide = match c.section.shape {
            XsectShape::RectClosed | XsectShape::HorizEllipse | XsectShape::VertEllipse | XsectShape::Arch
            | XsectShape::RectTriangular | XsectShape::RectRound | XsectShape::ModBasketHandle => {
                Some(c.section.geom[1] * to_m).filter(|w| *w > 0.0)
            }
            _ => None,
        };
        let across = wide.unwrap_or(mm / 1000.0);
        let area = c.section.full_section().map_or_else(|| circle(1.0) * across * mm / 1000.0, |s| s.0 * to_m * to_m);
        let shape = c.section.shape.as_str();
        let spec = match wide {
            _ if c.section.shape.is_round() => material.to_owned(),
            Some(w) => format!("{shape}, {} m wide", fmt_trim(w, 3)),
            None => shape.to_owned(),
        };
        let barrels = f64::from(c.section.barrels.max(1));
        b.add(item, &spec, Some(mm.round()), length * barrels);
        let Some((up, down)) = m.conduit_inverts(c) else { continue };
        let depth = |n: &SwmmNodeView<'_>, invert: f64| {
            let ground = n.ground.design.or(n.ground.raw).or_else(|| n.rim());
            ground.map(|g| (g - invert) * to_m).filter(|d| *d > 0.0)
        };
        match (depth(from, up), depth(to, down)) {
            (None, None) => b.notes.push(format!("{}: no ground level at either end, earthwork left out", c.id)),
            (a, z) => {
                let mean = [a, z].into_iter().flatten().sum::<f64>() / [a, z].into_iter().flatten().count() as f64;
                b.trench(length, across, area, mean, barrels);
            }
        }
        if !force_main && (down - to.invert) * to_m >= threshold {
            b.add(WorkItem::DropManhole, "", Some(((down - to.invert) * to_m * 10.0).round() / 10.0), 1.0);
        }
    }
    let class = |d: f64| Some((d * to_m * 2.0).ceil() / 2.0);
    for j in &m.junctions {
        b.add(WorkItem::Manhole, "", class(j.max_depth), 1.0);
    }
    for d in &m.dividers {
        b.add(WorkItem::Manhole, "divider", class(d.max_depth), 1.0);
    }
    for _ in &m.outfalls {
        b.add(WorkItem::Outfall, "", None, 1.0);
    }
    for _ in &m.pumps {
        b.add(WorkItem::Pump, "", None, 1.0);
    }
    for s in &m.storages {
        let volume = storage_volume(m, &s.shape, s.max_depth).map(|v| v * to_m.powi(3));
        match volume {
            Some(v) => b.add(WorkItem::WetWell, "", Some(v.round()), v),
            None => b.notes.push(format!("{}: storage volume unknown, left out", s.id)),
        }
    }
    if natural > 0 {
        b.notes.push(format!("Open channels are not in this bill: {natural}"));
    }
    b.finish()
}

/// Volume below `depth`, in model units.
pub fn storage_volume(m: &SwmmModel, shape: &StorageShape, depth: f64) -> Option<f64> {
    let d = depth.max(0.0);
    // Closed forms: area(y) = c + a·y^b, or c + k1·y + k2·y² for the solids of revolution.
    let quadratic = |c: f64, k1: f64, k2: f64| c * d + k1 * d * d / 2.0 + k2 * d.powi(3) / 3.0;
    match shape {
        StorageShape::Functional { a, b, c } => Some(c * d + a * d.powf(b + 1.0) / (b + 1.0)),
        StorageShape::Geometric { keyword, params: [l, w, z] } => {
            use std::f64::consts::PI;
            match keyword.to_ascii_uppercase().as_str() {
                "CYLINDRICAL" => Some(quadratic(PI / 4.0 * l * w, 0.0, 0.0)),
                "CONICAL" if *l > 0.0 => Some(quadratic(PI / 4.0 * l * w, PI * w * z, PI * w / l * z * z)),
                "PARABOLIC" if *z > 0.0 => Some(quadratic(0.0, PI / 4.0 * l * w / z, 0.0)),
                "PYRAMIDAL" => Some(quadratic(l * w, 2.0 * (l + w) * z, 4.0 * z * z)),
                _ => None,
            }
        }
        StorageShape::Tabular(curve) => {
            let pts = &m.curve(curve)?.points;
            let mut volume = 0.0;
            for w in pts.windows(2) {
                let (lo, hi) = (w[0], w[1]);
                if d <= lo.x {
                    break;
                }
                let top = d.min(hi.x);
                let t = if hi.x > lo.x { (top - lo.x) / (hi.x - lo.x) } else { 0.0 };
                volume += (top - lo.x) * (2.0 * lo.y + t * (hi.y - lo.y)) / 2.0;
            }
            // SWMM keeps the last area above the end of the curve.
            if let Some(last) = pts.last().filter(|p| d > p.x) {
                volume += (d - last.x) * last.y;
            }
            Some(volume)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::standards::DesignSettings;
    use crate::geometry::Point2;

    #[test]
    fn rates_round_trip_through_csv() {
        let rates = UnitRates::example();
        let mut back = UnitRates::default();
        assert_eq!(back.import_csv(&rates.to_csv()), Ok(rates.rates.len()));
        assert_eq!(back, rates);
        let semi = "item;spec;up_to;unit;rate\nwater-pipe;PE100;110;m;1.250,5\n";
        assert_eq!(back.import_csv(semi).unwrap_err().line, 2);
        let semi = "item;spec;up_to;unit;rate\nwater-pipe;PE100;110;m;1250,5\n";
        assert_eq!(back.import_csv(semi), Ok(1));
        assert_eq!(back.rates[0].rate, 1250.5);
        assert!(back.import_csv("item,spec,up_to,unit,rate\nvalve,,,m,5\n").is_err());
        assert_eq!(back.rates.len(), 1, "a failed import must leave the schedule alone");
    }

    #[test]
    fn a_missing_price_is_reported_not_guessed() {
        let r = UnitRates::example();
        assert_eq!(r.find(WorkItem::WaterPipe, "PE100", Some(110.0)), Some(68.0));
        assert_eq!(r.find(WorkItem::WaterPipe, "PE100", Some(2000.0)), None);
        assert_eq!(r.find(WorkItem::Valve, "PRV", Some(100.0)), Some(14_000.0));
        assert_eq!(r.find(WorkItem::Valve, "TCV", Some(100.0)), Some(1500.0));

        let mut m = EpanetModel::default();
        for (id, x) in [("A", 0.0), ("B", 100.0)] {
            m.junctions.push(crate::epanet::model::Junction::new(id, Point2::new(x, 0.0), 0.0));
        }
        m.hydraulics.flow_units = crate::units::FlowUnit::Lps;
        m.pipes.push(crate::epanet::model::Pipe {
            id: "P".into(), start: "A".into(), end: "B".into(), length: 100.0, diameter: 200.0, ..Default::default()
        });
        let none = for_epanet(&m, &DesignSettings::default(), &UnitRates::default());
        assert_eq!(none.total(), 0.0);
        assert_eq!(none.unpriced(), none.lines.len());
        let bill = for_epanet(&m, &DesignSettings::default(), &r);
        assert_eq!(bill.pipe_length(), 100.0);
        // Ø200 at 1.0 m cover: 1.30 m deep with bedding, 0.60 m wide.
        let dig = bill.lines.iter().find(|l| l.item == WorkItem::Excavation).unwrap();
        assert!((dig.quantity - 100.0 * 0.6 * 1.3).abs() < 1e-9);
        let sum: f64 = bill.lines.iter().map(|l| l.amount().unwrap()).sum();
        assert!((bill.total() - sum).abs() < 1e-9);
    }

    #[test]
    fn sewer_bill_uses_real_trench_depths() {
        let m = SwmmModel::sample_gravity_sewer();
        let bill = for_swmm(&m, &DesignSettings::default(), &UnitRates::example());
        let expected: f64 = m.conduits.iter().map(|c| c.length * m.options.flow_units.meters_per_length()).sum();
        assert!((bill.pipe_length() - expected).abs() < 1e-6);
        assert_eq!(bill.unpriced(), 0, "{:?}", bill.lines);
        assert!(bill.to_csv().contains("Total"));
    }

    #[test]
    fn box_culverts_are_told_apart_and_dug_to_their_width() {
        let mut m = SwmmModel::sample_gravity_sewer();
        m.conduits.truncate(2);
        for (c, w) in m.conduits.iter_mut().zip([2.0, 3.0]) {
            c.section.shape = XsectShape::RectClosed;
            c.section.geom = [0.75, w, 0.0, 0.0];
        }
        let mut rates = UnitRates::example();
        let culvert = UnitRate { item: WorkItem::SewerPipe, spec: "RECT_CLOSED".into(), up_to: None, rate: 777.0 };
        rates.rates.push(culvert);
        let bill = for_swmm(&m, &DesignSettings::default(), &rates);
        let pipes: Vec<_> = bill.lines.iter().filter(|l| l.item == WorkItem::SewerPipe).collect();
        assert_eq!(pipes.iter().map(|l| l.spec.as_str()).collect::<Vec<_>>(), ["RECT_CLOSED, 2 m wide", "RECT_CLOSED, 3 m wide"]);
        assert!(pipes.iter().all(|l| l.size == "750 mm high" && l.rate == Some(777.0)), "{pipes:?}");
        let of = |i: WorkItem| bill.lines.iter().filter(|l| l.item == i).map(|l| l.quantity).sum::<f64>();
        let water = m.conduits[0].length * 2.0 * 0.75 + m.conduits[1].length * 3.0 * 0.75;
        assert!((of(WorkItem::Excavation) - of(WorkItem::Bedding) - of(WorkItem::Backfill) - water).abs() < 1e-6);
        rates.rates.clear();
        let none = for_swmm(&m, &DesignSettings::default(), &rates);
        assert!(none.to_markdown().contains("Total: not priced") && !none.to_csv().contains("Total"));
    }

    #[test]
    fn storage_volumes() {
        let m = SwmmModel::default();
        let v = |s: StorageShape| storage_volume(&m, &s, 2.0).unwrap();
        assert_eq!(v(StorageShape::Functional { a: 0.0, b: 0.0, c: 10.0 }), 20.0);
        let cone = |z| StorageShape::Geometric { keyword: "CONICAL".into(), params: [4.0, 4.0, z] };
        // Frustum with radii 2 and 4, height 2.
        assert!((v(cone(1.0)) - std::f64::consts::PI * 2.0 / 3.0 * (4.0 + 8.0 + 16.0)).abs() < 1e-9);
        let pyramid = StorageShape::Geometric { keyword: "PYRAMIDAL".into(), params: [2.0, 2.0, 1.0] };
        assert!((v(pyramid) - (4.0 + 36.0 + 12.0) * 2.0 / 3.0).abs() < 1e-9);
    }
}
