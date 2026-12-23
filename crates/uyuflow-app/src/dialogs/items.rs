//! Named curves, patterns and time series of a project: which ones exist, who uses them, renaming.

use std::collections::BTreeMap;
use std::fmt::Arguments;

use egui::{Context, Id};
use uyuflow_core::epanet::model::EpanetModel;
use uyuflow_core::swmm::model::{OutfallKind, RainSource, StorageShape, SwmmModel, XsectShape};

use crate::command::Command;
use crate::document::Model;
use crate::properties::sections;
use crate::state::State;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Item {
    Curve,
    Pattern,
    Series,
}

impl Item {
    pub const fn noun(self) -> &'static str {
        match self {
            Self::Curve => "curve",
            Self::Pattern => "pattern",
            Self::Series => "time series",
        }
    }

    pub const fn plural(self) -> &'static str {
        match self {
            Self::Curve => "curves",
            Self::Pattern => "patterns",
            Self::Series => "time series",
        }
    }

    const fn command(self) -> Command {
        match self {
            Self::Curve => Command::Curves,
            Self::Pattern => Command::Patterns,
            Self::Series => Command::TimeSeries,
        }
    }
}

fn own<'a>(ids: impl Iterator<Item = &'a String>) -> Vec<String> {
    ids.cloned().collect()
}

pub fn ids(model: &Model, item: Item) -> Vec<String> {
    match (model, item) {
        (Model::Epanet(m), Item::Curve) => own(m.curves.iter().map(|c| &c.id)),
        (Model::Epanet(m), Item::Pattern) => own(m.patterns.iter().map(|c| &c.id)),
        (Model::Epanet(_), Item::Series) => Vec::new(),
        (Model::Swmm(m), Item::Curve) => own(m.curves.iter().map(|c| &c.id)),
        (Model::Swmm(m), Item::Pattern) => sections::names(m, "PATTERNS"),
        (Model::Swmm(m), Item::Series) => own(m.time_series.iter().map(|c| &c.id)),
    }
}

/// SWMM does not distinguish upper and lower case in names, EPANET does.
pub fn same(model: &Model, a: &str, b: &str) -> bool {
    if matches!(model, Model::Swmm(_)) { a.eq_ignore_ascii_case(b) } else { a == b }
}

pub fn exists(model: &Model, item: Item, id: &str) -> bool {
    match (model, item) {
        (Model::Epanet(m), Item::Curve) => m.curve(id).is_some(),
        (Model::Epanet(m), Item::Pattern) => m.pattern(id).is_some(),
        _ => ids(model, item).iter().any(|i| same(model, i, id)),
    }
}

/// First free ID in the style of the project: `C1`, `P1`, `TS1`.
pub fn next_id(used: &[&str], item: Item) -> String {
    let prefix = match item {
        Item::Curve => "C",
        Item::Pattern => "P",
        Item::Series => "TS",
    };
    let free = |id: &String| !used.iter().any(|u| u.eq_ignore_ascii_case(id));
    (1..=used.len() + 1).map(|n| format!("{prefix}{n}")).find(free).unwrap_or_else(|| format!("{prefix}{}", used.len() + 2))
}

#[derive(Clone, Default)]
struct Request(Option<String>);

const fn slot(item: Item) -> (&'static str, Item) {
    ("open item", item)
}

/// Opens the editor on an item, or on a new one. An editor that is already open goes there.
pub fn open(s: &mut State, item: Item, id: Option<&str>) {
    let request = Request(id.map(str::to_owned));
    s.ctx.data_mut(|d| d.insert_temp(Id::unique(slot(item)), request));
    s.send(item.command());
}

/// What `open` asked for: an ID, or `None` for a new item.
pub fn take_request(ctx: &Context, item: Item) -> Option<Option<String>> {
    ctx.data_mut(|d| d.remove_temp::<Request>(Id::unique(slot(item)))).map(|r| r.0)
}

/// Gets each reference and the name of its owner.
type Visit<'a> = &'a mut dyn FnMut(&mut String, Arguments<'_>);

/// Calls `f` for every reference to an item of this kind.
fn visit_epanet(m: &mut EpanetModel, item: Item, f: Visit) {
    match item {
        Item::Curve => {
            m.pumps.iter_mut().for_each(|p| {
                f(&mut p.head_curve, format_args!("pump {}", p.id));
                f(&mut p.efficiency_curve, format_args!("pump {}", p.id));
            });
            m.tanks.iter_mut().for_each(|t| f(&mut t.volume_curve, format_args!("tank {}", t.id)));
            m.valves.iter_mut().for_each(|v| f(&mut v.curve, format_args!("valve {}", v.id)));
        }
        Item::Pattern => {
            f(&mut m.hydraulics.default_pattern, format_args!("junctions without a pattern"));
            f(&mut m.energy.price_pattern, format_args!("energy price"));
            for j in &mut m.junctions {
                j.demands.iter_mut().for_each(|d| f(&mut d.pattern, format_args!("junction {}", j.id)));
                j.source.iter_mut().for_each(|s| f(&mut s.pattern, format_args!("junction {}", j.id)));
            }
            for r in &mut m.reservoirs {
                f(&mut r.head_pattern, format_args!("reservoir {}", r.id));
                r.source.iter_mut().for_each(|s| f(&mut s.pattern, format_args!("reservoir {}", r.id)));
            }
            for t in &mut m.tanks {
                t.source.iter_mut().for_each(|s| f(&mut s.pattern, format_args!("tank {}", t.id)));
            }
            for p in &mut m.pumps {
                f(&mut p.speed_pattern, format_args!("pump {}", p.id));
                f(&mut p.price_pattern, format_args!("pump {}", p.id));
            }
        }
        Item::Series => {}
    }
}

/// Hands a word of a text line to `f`.
fn visit_word(line: &mut String, at: usize, f: Visit, owner: Arguments) {
    let Some(range) = sections::words(line).get(at).cloned() else { return };
    let mut word = line[range.clone()].to_owned();
    f(&mut word, owner);
    if word != line[range.clone()] {
        line.replace_range(range, &word);
    }
}

fn visit_swmm(m: &mut SwmmModel, item: Item, f: Visit) {
    match item {
        Item::Curve => {
            for n in &mut m.storages {
                if let StorageShape::Tabular(c) = &mut n.shape {
                    f(c, format_args!("storage unit {}", n.id));
                }
            }
            for n in &mut m.outfalls {
                if let OutfallKind::Tidal(c) = &mut n.kind {
                    f(c, format_args!("outfall {}", n.id));
                }
            }
            for n in m.dividers.iter_mut().filter(|n| n.keyword.eq_ignore_ascii_case("TABULAR")) {
                n.params.first_mut().into_iter().for_each(|c| f(c, format_args!("flow divider {}", n.id)));
            }
            m.pumps.iter_mut().filter(|p| p.curve != "*").for_each(|p| f(&mut p.curve, format_args!("pump {}", p.id)));
            for l in m.outlets.iter_mut().filter(|l| l.kind.starts_with("TABULAR")) {
                l.params.first_mut().into_iter().for_each(|c| f(c, format_args!("outlet {}", l.id)));
            }
            for l in &mut m.weirs {
                l.extra.get_mut(5).filter(|c| *c != "*").into_iter().for_each(|c| f(c, format_args!("weir {}", l.id)));
            }
            for c in m.conduits.iter_mut().filter(|c| c.section.shape == XsectShape::Custom) {
                f(&mut c.section.reference, format_args!("conduit {}", c.id));
            }
        }
        Item::Series => {
            for n in &mut m.outfalls {
                if let OutfallKind::TimeSeries(t) = &mut n.kind {
                    f(t, format_args!("outfall {}", n.id));
                }
            }
            for g in &mut m.rain_gages {
                if let RainSource::TimeSeries(t) = &mut g.source {
                    f(t, format_args!("rain gage {}", g.id));
                }
            }
        }
        Item::Pattern => {}
    }
    if item != Item::Curve {
        let nodes = m.junctions.iter_mut().map(|n| (&n.id, &mut n.inflow));
        let nodes = nodes.chain(m.outfalls.iter_mut().map(|n| (&n.id, &mut n.inflow)));
        let nodes = nodes.chain(m.storages.iter_mut().map(|n| (&n.id, &mut n.inflow)));
        for (id, inflow) in nodes.chain(m.dividers.iter_mut().map(|n| (&n.id, &mut n.inflow))) {
            let r = if item == Item::Series { &mut inflow.time_series } else { &mut inflow.baseline_pattern };
            f(r, format_args!("inflow at {id}"));
        }
    }
    for (section, lines) in &mut m.extra_sections {
        for line in lines {
            let words: Vec<String> = sections::split(line).iter().map(|w| w.to_ascii_uppercase()).collect();
            let is = |i: usize, w: &str| words.get(i).is_some_and(|x| x == w);
            let owner = sections::split(line).first().map(|w| (*w).to_owned()).unwrap_or_default();
            match (section.as_str(), item) {
                ("CONTROLS", Item::Curve | Item::Series) => {
                    let word = if item == Item::Curve { "CURVE" } else { "TIMESERIES" };
                    // The word after CURVE or TIMESERIES in the value of an action.
                    if is(5, word) {
                        visit_word(line, 6, f, format_args!("control rules"));
                    }
                }
                ("LID_CONTROLS", Item::Curve) if is(1, "DRAIN") => {
                    visit_word(line, 8, f, format_args!("LID control {owner}"));
                }
                ("INLETS", Item::Curve) if is(1, "CUSTOM") => visit_word(line, 2, f, format_args!("inlet {owner}")),
                ("INFLOWS", Item::Series) => visit_word(line, 2, f, format_args!("inflow at {owner}")),
                ("INFLOWS", Item::Pattern) => visit_word(line, 7, f, format_args!("inflow at {owner}")),
                ("TEMPERATURE" | "EVAPORATION", Item::Series) if is(0, "TIMESERIES") => {
                    visit_word(line, 1, f, format_args!("climate data"));
                }
                ("EVAPORATION", Item::Pattern) if is(0, "RECOVERY") => visit_word(line, 1, f, format_args!("evaporation")),
                ("DWF", Item::Pattern) => {
                    (3..7).for_each(|i| visit_word(line, i, f, format_args!("dry weather inflow at {owner}")));
                }
                ("AQUIFERS", Item::Pattern) => visit_word(line, 13, f, format_args!("aquifer {owner}")),
                ("ADJUSTMENTS", Item::Pattern) if ["N-PERV", "DSTORE", "INFIL"].iter().any(|w| is(0, w)) => {
                    visit_word(line, 2, f, format_args!("monthly adjustments"));
                }
                _ => {}
            }
        }
    }
}

/// Owners of the references, by item ID (upper case for SWMM).
pub fn uses(model: &Model, item: Item) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut add = |id: String, owner: Arguments| {
        if !id.is_empty() {
            let owners = out.entry(id).or_default();
            let owner = owner.to_string();
            if owners.last() != Some(&owner) {
                owners.push(owner);
            }
        }
    };
    // The visitor needs a model it could change.
    match model {
        Model::Epanet(m) => visit_epanet(&mut (**m).clone(), item, &mut |id, owner| add(id.clone(), owner)),
        Model::Swmm(m) => visit_swmm(&mut (**m).clone(), item, &mut |id, owner| add(id.to_ascii_uppercase(), owner)),
    }
    out
}

/// Key of an ID in the result of [`uses`].
pub fn use_key(model: &Model, id: &str) -> String {
    if matches!(model, Model::Swmm(_)) { id.to_ascii_uppercase() } else { id.to_owned() }
}

/// Changes every reference to an EPANET item. The item itself is renamed by the caller.
pub fn retarget_epanet(m: &mut EpanetModel, item: Item, old: &str, new: &str) {
    visit_epanet(m, item, &mut |id, _| {
        if id == old {
            new.clone_into(id);
        }
    });
}

pub fn retarget_swmm(m: &mut SwmmModel, item: Item, old: &str, new: &str) {
    visit_swmm(m, item, &mut |id, _| {
        if id.eq_ignore_ascii_case(old) {
            new.clone_into(id);
        }
    });
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use uyuflow_core::epanet::model::{Demand, Junction, Pattern, Pump, QualitySource, SourceType, Tank};
    use uyuflow_core::geometry::Point2;
    use uyuflow_core::swmm::model::{SwmmPump, Weir, XSection};

    use super::*;

    #[test]
    fn every_epanet_reference_is_found_and_renamed() {
        let mut m = EpanetModel::default();
        m.patterns.push(Pattern { id: "P".into(), comment: String::new(), multipliers: vec![1.0] });
        let mut j = Junction::new("J", Point2::new(0.0, 0.0), 0.0);
        j.demands = vec![Demand { base: 1.0, pattern: "P".into(), category: String::new() }];
        j.source = Some(QualitySource { kind: SourceType::Mass, strength: 1.0, pattern: "P".into() });
        m.junctions.push(j);
        m.tanks.push(Tank { id: "T".into(), volume_curve: "V".into(), ..Default::default() });
        m.pumps.push(Pump { id: "U".into(), head_curve: "H".into(), speed_pattern: "P".into(), ..Default::default() });
        m.hydraulics.default_pattern = "P".into();
        let model = Model::Epanet(Arc::new(m.clone()));
        assert_eq!(uses(&model, Item::Pattern)["P"], ["junctions without a pattern", "junction J", "pump U"]);
        assert_eq!(uses(&model, Item::Curve).keys().collect::<Vec<_>>(), ["H", "V"]);
        retarget_epanet(&mut m, Item::Pattern, "P", "Q");
        retarget_epanet(&mut m, Item::Curve, "V", "W");
        let model = Model::Epanet(Arc::new(m));
        assert_eq!(uses(&model, Item::Pattern).keys().collect::<Vec<_>>(), ["Q"]);
        assert_eq!(uses(&model, Item::Curve).keys().collect::<Vec<_>>(), ["H", "W"]);
    }

    #[test]
    fn swmm_references_are_found_in_kept_text_too() {
        let mut m = SwmmModel::sample_gravity_sewer();
        m.pumps.push(SwmmPump { id: "P".into(), curve: "c1".into(), ..Default::default() });
        m.weirs.push(Weir {
            id: "W".into(), from: String::new(), to: String::new(), vertices: Vec::new(), kind: "TRANSVERSE".into(),
            crest_offset: None, discharge_coeff: 1.8, flap_gate: false,
            extra: ["0", "0", "YES", "0", "*", "C1"].map(String::from).to_vec(), section: XSection::circular(1.0),
        });
        m.junctions[0].inflow.baseline_pattern = "Day".into();
        m.junctions[1].inflow.time_series = "Q1".into();
        let text = |l: &[&str]| l.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        m.extra_sections = vec![
            ("CONTROLS".into(), text(&["RULE R", "IF NODE MH-1 DEPTH > 1", "THEN PUMP P SETTING = CURVE C1", "AND PUMP P SETTING = TIMESERIES Q1"])),
            ("DWF".into(), text(&["MH-2 FLOW 1 \"\" day"])),
        ];
        let model = Model::Swmm(Arc::new(m.clone()));
        assert_eq!(uses(&model, Item::Curve)["C1"], ["pump P", "weir W", "control rules"]);
        assert_eq!(uses(&model, Item::Series)["Q1"], ["inflow at MH-2", "control rules"]);
        assert_eq!(uses(&model, Item::Pattern)["DAY"], ["inflow at MH-1", "dry weather inflow at MH-2"]);
        retarget_swmm(&mut m, Item::Curve, "C1", "WetWell");
        retarget_swmm(&mut m, Item::Pattern, "DAY", "D2");
        assert_eq!(m.pumps[0].curve, "WetWell");
        assert_eq!(m.extra_sections[1].1[0], "MH-2 FLOW 1 \"\" D2");
        assert_eq!(m.junctions[0].inflow.baseline_pattern, "D2");
    }

    #[test]
    fn new_names_are_free() {
        assert_eq!(next_id(&[], Item::Curve), "C1");
        assert_eq!(next_id(&["c1", "C3"], Item::Curve), "C2");
        assert_eq!(next_id(&["P1", "P2"], Item::Pattern), "P3");
    }
}
