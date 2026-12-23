//! Properties of elements that can be compared and changed for many elements at once.

use std::collections::HashSet;
use std::ops::RangeInclusive;

use uyuflow_core::epanet::model::*;
use uyuflow_core::geo::elevation::record_manual;
use uyuflow_core::swmm::model::*;
use uyuflow_core::util::fmt_trim;

use super::items::{self, Item};
use crate::document::Model;
use crate::element::Kind;
use crate::properties::epanet::{roughness_label, setting_of, wall_unit};
use crate::properties::form::{ANY, FRACTION, NOT_NEGATIVE, PERCENT, POSITIVE};

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// `None` when the element has no value of its own, for example because a default applies.
    Number(Option<f64>),
    Text(String),
    /// The element cannot have this property, for example the power of a pump with a curve.
    Absent,
}

impl Value {
    fn only_if(self, applies: bool) -> Self {
        if applies { self } else { Self::Absent }
    }
}

/// Calls the function with the ID and value of every element.
type Read<M> = fn(&M, &mut dyn FnMut(&str, Value));
/// The function returns the new value of an element, or nothing to leave it alone.
type Write<M> = fn(&mut M, &mut dyn FnMut(&str, Value) -> Option<Value>);

enum Access {
    Epanet(Read<EpanetModel>, Write<EpanetModel>),
    Swmm(Read<SwmmModel>, Write<SwmmModel>),
}

pub struct Attribute {
    pub kind: Kind,
    pub name: String,
    pub unit: String,
    pub range: RangeInclusive<f64>,
    /// Allowed texts: stored value and name. Empty for numbers and free text.
    pub options: Vec<(String, String)>,
    pub is_number: bool,
    /// A changed value is noted as entered by hand.
    is_elevation: bool,
    access: Access,
}

impl Attribute {
    pub fn each(&self, model: &Model, f: &mut dyn FnMut(&str, Value)) {
        match (&self.access, model) {
            (Access::Epanet(read, _), Model::Epanet(m)) => read(m, f),
            (Access::Swmm(read, _), Model::Swmm(m)) => read(m, f),
            _ => {}
        }
    }

    /// Name of a stored text.
    pub fn shown(&self, text: &str) -> String {
        match self.options.iter().find(|(stored, _)| stored == text) {
            Some((_, name)) => name.clone(),
            None if text.is_empty() => "none".into(),
            None => text.to_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    Set(Value),
    Multiply(f64),
    Add(f64),
}

/// What a change does to the chosen elements.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Effect {
    pub changed: usize,
    /// Elements without a value of their own, which cannot be multiplied or increased.
    pub skipped: usize,
    pub after: Spread,
    /// First element with a refused value, and why.
    pub refused: Option<String>,
}

/// Values of several elements in short.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Spread {
    pub elements: usize,
    range: Option<(f64, f64)>,
    texts: Vec<(String, usize)>,
    unset: usize,
}

impl Spread {
    pub fn of(model: &Model, a: &Attribute, ids: &HashSet<String>) -> Self {
        let mut out = Self::default();
        a.each(model, &mut |id, v| {
            if ids.contains(id) {
                out.add(&v);
            }
        });
        out
    }

    fn add(&mut self, v: &Value) {
        self.elements += usize::from(*v != Value::Absent);
        match v {
            Value::Absent => {}
            Value::Number(None) => self.unset += 1,
            Value::Number(Some(v)) => {
                let (lo, hi) = self.range.unwrap_or((*v, *v));
                self.range = Some((lo.min(*v), hi.max(*v)));
            }
            Value::Text(t) => match self.texts.iter_mut().find(|(x, _)| x == t) {
                Some((_, n)) => *n += 1,
                None => self.texts.push((t.clone(), 1)),
            },
        }
        // Only the most frequent texts are of interest; free text could differ for every element.
        if self.texts.len() > 200 {
            self.texts.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
            self.texts.truncate(100);
        }
    }

    pub fn describe(&self, a: &Attribute) -> String {
        let mut out = Vec::new();
        if let Some((lo, hi)) = self.range {
            let (lo, hi) = (fmt_trim(lo, 4), fmt_trim(hi, 4));
            let values = if lo == hi { lo } else { format!("{lo} to {hi}") };
            out.push(if a.unit.is_empty() { values } else { format!("{values} {}", a.unit) });
        }
        let mut texts = self.texts.clone();
        texts.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        out.extend(texts.iter().take(3).map(|(t, n)| format!("{n} × {}", a.shown(t))));
        if texts.len() > 3 {
            out.push("others".into());
        }
        if self.unset > 0 {
            out.push(format!("{} not set", self.unset));
        }
        out.join(", ")
    }
}

/// New value of one element.
fn changed(change: &Change, old: &Value) -> Option<Value> {
    match (change, old) {
        (Change::Set(v), _) => Some(v.clone()),
        (Change::Multiply(k), Value::Number(Some(v))) => Some(Value::Number(Some(tidy(v * k)))),
        (Change::Add(d), Value::Number(Some(v))) => Some(Value::Number(Some(tidy(v + d)))),
        _ => None,
    }
}

/// Removes the noise of binary fractions, as in 0.1 + 0.2.
fn tidy(v: f64) -> f64 {
    format!("{v:.12e}").parse().unwrap_or(v)
}

/// Changes the elements with the given IDs. Refused values are reported and not written.
pub fn apply(model: &mut Model, a: &Attribute, ids: &HashSet<String>, change: &Change) -> Effect {
    let mut effect = Effect::default();
    let mut touched = Vec::new();
    let mut each = |id: &str, old: Value| -> Option<Value> {
        if old == Value::Absent || !ids.contains(id) {
            return None;
        }
        let Some(new) = changed(change, &old) else {
            effect.skipped += 1;
            effect.after.add(&old);
            return None;
        };
        effect.after.add(&new);
        if let Value::Number(Some(v)) = new
            && !(v.is_finite() && a.range.contains(&v))
        {
            effect.refused.get_or_insert_with(|| format!("{} {id} would get {}. {}.", a.kind.name(), fmt_trim(v, 4), limits(&a.range)));
            return None;
        }
        if new == old {
            return None;
        }
        effect.changed += 1;
        if let (true, Value::Number(Some(v))) = (a.is_elevation, &new) {
            touched.push((id.to_owned(), *v));
        }
        Some(new)
    };
    match (&a.access, &mut *model) {
        (Access::Epanet(_, write), Model::Epanet(m)) => {
            let m = std::sync::Arc::make_mut(m);
            write(m, &mut each);
            let si = m.is_si();
            touched.iter().for_each(|(id, v)| record_manual(&mut m.elevation_provenance, id, *v, si));
        }
        (Access::Swmm(_, write), Model::Swmm(m)) => write(std::sync::Arc::make_mut(m), &mut each),
        _ => {}
    }
    if effect.refused.is_none() {
        effect.refused = conflict(model, a, ids);
    }
    effect
}

fn limits(r: &RangeInclusive<f64>) -> String {
    match (*r.start(), *r.end()) {
        (a, _) if a == *POSITIVE.start() => "It must be greater than 0".into(),
        (a, f64::INFINITY) => format!("It must be at least {}", fmt_trim(a, 4)),
        (a, b) => format!("It must be between {} and {}", fmt_trim(a, 4), fmt_trim(b, 4)),
    }
}

/// First element whose values do not fit together.
fn conflict(model: &Model, a: &Attribute, ids: &HashSet<String>) -> Option<String> {
    let deep = |id: &str, start: f64, depth: f64| {
        (ids.contains(id) && start > depth).then(|| format!("{} {id}: the initial depth would be more than the depth.", a.kind.name()))
    };
    match (a.kind, model) {
        (Kind::Tank, Model::Epanet(m)) => {
            let ordered = |t: &&Tank| t.min_level <= t.init_level && t.init_level <= t.max_level;
            let t = m.tanks.iter().filter(|t| ids.contains(&t.id)).find(|t| !ordered(t))?;
            Some(format!("Tank {}: the initial level would not be between the minimum and maximum level.", t.id))
        }
        // A depth of 0 means that the highest conduit sets it.
        (Kind::Manhole, Model::Swmm(m)) => {
            m.junctions.iter().filter(|n| n.max_depth > 0.0).find_map(|n| deep(&n.id, n.init_depth, n.max_depth))
        }
        (Kind::Divider, Model::Swmm(m)) => {
            m.dividers.iter().filter(|n| n.max_depth > 0.0).find_map(|n| deep(&n.id, n.init_depth, n.max_depth))
        }
        (Kind::Subcatchment, Model::Swmm(m)) if a.name == OUTLET => {
            let key = str::to_ascii_lowercase;
            let known: HashSet<_> = m.nodes().map(|n| key(n.id)).chain(m.subcatchments.iter().map(|x| key(&x.id))).collect();
            let bad = m.subcatchments.iter().filter(|x| ids.contains(&x.id)).find(|x| !known.contains(&key(&x.outlet)))?;
            Some(format!("There is no node or subcatchment \"{}\".", bad.outlet))
        }
        (Kind::Storage, Model::Swmm(m)) => m.storages.iter().find_map(|n| deep(&n.id, n.init_depth, n.max_depth)),
        _ => None,
    }
}

/// `list.field` for a number, `list.field?` for a number that may be missing, or two closures for anything else.
macro_rules! number {
    ($side:ident, $kind:ident, $name:expr, $unit:expr, $range:expr, $list:ident.$($field:ident).+) => {
        number!($side, $kind, $name, $unit, $range, $list, |x| Value::Number(Some(x.$($field).+)), |x, v| x.$($field).+ = v)
    };
    ($side:ident, $kind:ident, $name:expr, $unit:expr, $range:expr, $list:ident.$field:ident?) => {
        number!($side, $kind, $name, $unit, $range, $list, |x| Value::Number(x.$field), |x, v| x.$field = Some(v))
    };
    ($side:ident, $kind:ident, $name:expr, $unit:expr, $range:expr, $list:ident, |$x:ident| $get:expr, |$y:ident, $v:ident| $set:expr) => {
        Attribute {
            kind: Kind::$kind,
            name: $name.into(),
            unit: $unit.into(),
            range: $range,
            options: Vec::new(),
            is_number: true,
            is_elevation: false,
            access: Access::$side(
                |m, f| m.$list.iter().for_each(|$x| f(&$x.id, $get)),
                |m, f| {
                    for $y in &mut m.$list {
                        let old = { let $x = &*$y; $get };
                        if let Some(Value::Number(Some($v))) = f(&$y.id, old) {
                            $set;
                        }
                    }
                },
            ),
        }
    };
}

/// `list.field` for a text, or two closures for anything else.
macro_rules! text {
    ($side:ident, $kind:ident, $name:expr, $options:expr, $list:ident.$field:ident) => {
        text!($side, $kind, $name, $options, $list, |x| Value::Text(x.$field.clone()), |x, v| x.$field = v)
    };
    ($side:ident, $kind:ident, $name:expr, $options:expr, $list:ident, |$x:ident| $get:expr, |$y:ident, $v:ident| $set:expr) => {
        Attribute {
            kind: Kind::$kind,
            name: $name.into(),
            unit: String::new(),
            range: ANY,
            options: $options,
            is_number: false,
            is_elevation: false,
            access: Access::$side(
                |m, f| m.$list.iter().for_each(|$x| f(&$x.id, $get)),
                |m, f| {
                    for $y in &mut m.$list {
                        let old = { let $x = &*$y; $get };
                        if let Some(Value::Text($v)) = f(&$y.id, old) {
                            $set;
                        }
                    }
                },
            ),
        }
    };
}

/// A switch.
macro_rules! switch {
    ($kind:ident, $name:expr, $list:ident.$($field:ident).+) => {
        text!(Swmm, $kind, $name, named(&[("true", "Yes"), ("false", "No")]), $list, |x| Value::Text(x.$($field).+.to_string()),
            |x, v| x.$($field).+ = v == "true")
    };
}

fn named(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter().map(|(a, b)| ((*a).to_owned(), (*b).to_owned())).collect()
}

/// All items of a kind, after an entry for "no reference".
fn references(model: &Model, item: Item, none: &str) -> Vec<(String, String)> {
    let ids = items::ids(model, item).into_iter().map(|id| (id.clone(), id));
    std::iter::once((String::new(), none.to_owned())).chain(ids).collect()
}

fn elevation(a: Attribute) -> Attribute {
    Attribute { is_elevation: true, ..a }
}

const OUTLET: &str = "Outlet";

pub fn all(model: &Model) -> Vec<Attribute> {
    match model {
        Model::Epanet(m) => epanet(model, m),
        Model::Swmm(m) => swmm(m),
    }
}

fn epanet(model: &Model, m: &EpanetModel) -> Vec<Attribute> {
    let h = &m.hydraulics;
    let (len, dia, flow) = (h.flow_units.length_label(), h.flow_units.diameter_label(), h.flow_units.label());
    let (volume, power) = if m.is_si() { ("m³", "kW") } else { ("ft³", "hp") };
    let quality = m.quality.unit();
    let emitter = format!("{flow}/{}^{}", h.pressure_unit().label(), fmt_trim(h.emitter_exponent, 3));
    let (roughness, roughness_unit) = roughness_label(m);
    let patterns = |none| references(model, Item::Pattern, none);
    let mut out = vec![
        elevation(number!(Epanet, Junction, "Elevation", len, ANY, junctions.elevation)),
        number!(Epanet, Junction, "Base demand", flow, ANY, junctions, |j| Value::Number(Some(j.base_demand())), |j, v| set_demand(j, v)),
        text!(Epanet, Junction, "Demand pattern", patterns("Default"), junctions, |j| j.demands.first().map_or(Value::Absent, |d| Value::Text(d.pattern.clone())),
            |j, v| j.demands.iter_mut().for_each(|d| d.pattern.clone_from(&v))),
        number!(Epanet, Junction, "Emitter coefficient", emitter, NOT_NEGATIVE, junctions.emitter?),
        number!(Epanet, Junction, "Initial quality", quality, NOT_NEGATIVE, junctions.initial_quality),
        text!(Epanet, Junction, "Tag", Vec::new(), junctions.tag),
        elevation(number!(Epanet, Reservoir, "Total head", len, ANY, reservoirs.head)),
        text!(Epanet, Reservoir, "Head pattern", patterns("Constant"), reservoirs.head_pattern),
        number!(Epanet, Reservoir, "Initial quality", quality, NOT_NEGATIVE, reservoirs.initial_quality),
        text!(Epanet, Reservoir, "Tag", Vec::new(), reservoirs.tag),
        elevation(number!(Epanet, Tank, "Bottom elevation", len, ANY, tanks.elevation)),
        number!(Epanet, Tank, "Initial level", len, NOT_NEGATIVE, tanks.init_level),
        number!(Epanet, Tank, "Minimum level", len, NOT_NEGATIVE, tanks.min_level),
        number!(Epanet, Tank, "Maximum level", len, NOT_NEGATIVE, tanks.max_level),
        number!(Epanet, Tank, "Diameter", len, POSITIVE, tanks.diameter),
        number!(Epanet, Tank, "Minimum volume", volume, NOT_NEGATIVE, tanks.min_volume),
        number!(Epanet, Tank, "Bulk coefficient", "1/d", ANY, tanks.bulk_coeff?),
        number!(Epanet, Tank, "Initial quality", quality, NOT_NEGATIVE, tanks.initial_quality),
        text!(Epanet, Tank, "Tag", Vec::new(), tanks.tag),
        number!(Epanet, Pipe, "Inner diameter", dia, POSITIVE, pipes.diameter),
        number!(Epanet, Pipe, roughness, roughness_unit, POSITIVE, pipes.roughness),
        number!(Epanet, Pipe, "Length", len, POSITIVE, pipes.length),
        number!(Epanet, Pipe, "Minor loss", "", NOT_NEGATIVE, pipes.minor_loss),
        text!(Epanet, Pipe, "Status", named(&[("Open", "Open"), ("Closed", "Closed"), ("CV", "Check valve")]), pipes, |p| Value::Text(p.status.as_str().into()),
            |p, v| p.status = PipeStatus::ALL.iter().copied().find(|s| s.as_str() == v).unwrap_or(p.status)),
        number!(Epanet, Pipe, "Bulk coefficient", "1/d", ANY, pipes.bulk_coeff?),
        number!(Epanet, Pipe, "Wall coefficient", wall_unit(m), ANY, pipes.wall_coeff?),
        number!(Epanet, Pipe, "Leak area", "mm²", NOT_NEGATIVE, pipes, |p| Value::Number(p.leakage.map(|l| l.0)),
            |p, v| p.leakage = Some((v, p.leakage.map_or(0.0, |l| l.1))).filter(|l| *l != (0.0, 0.0))),
        text!(Epanet, Pipe, "Tag", Vec::new(), pipes.tag),
        number!(Epanet, Pump, "Speed", "", NOT_NEGATIVE, pumps.speed?),
        number!(Epanet, Pump, "Power", power, POSITIVE, pumps, |p| Value::Number(p.power).only_if(p.power.is_some()), |p, v| p.power = Some(v)),
        text!(Epanet, Pump, "Speed pattern", patterns("Constant"), pumps.speed_pattern),
        number!(Epanet, Pump, "Energy price", "per kWh", NOT_NEGATIVE, pumps.energy_price?),
        text!(Epanet, Pump, "Tag", Vec::new(), pumps.tag),
        number!(Epanet, Valve, "Diameter", dia, POSITIVE, valves.diameter),
        number!(Epanet, Valve, "Minor loss", "", NOT_NEGATIVE, valves.minor_loss),
        text!(Epanet, Valve, "Status", named(&[("None", "Active"), ("Open", "Fully open"), ("Closed", "Closed")]), valves,
            |v| Value::Text(v.status.as_str().into()),
            |x, v| x.status = ValveStatus::ALL.iter().copied().find(|s| s.as_str() == v).unwrap_or(x.status)),
        text!(Epanet, Valve, "Tag", Vec::new(), valves.tag),
    ];
    // The setting means something else for every type of valve.
    macro_rules! settings {
        ($($kind:ident),+) => { $(
            if let Some((name, unit, range, _)) = setting_of(m, ValveType::$kind)
                && m.valves.iter().any(|v| v.kind == ValveType::$kind)
            {
                let name = format!("{name}, {}", ValveType::$kind.as_str());
                out.push(number!(Epanet, Valve, name, unit, range, valves,
                    |v| Value::Number(Some(v.setting)).only_if(v.kind == ValveType::$kind), |x, v| x.setting = v));
            }
        )+ };
    }
    settings!(Prv, Psv, Pbv, Fcv, Tcv, Pcv);
    out
}

/// Several demand categories keep their shares.
fn set_demand(j: &mut Junction, total: f64) {
    let old = j.base_demand();
    if j.demands.len() > 1 && old != 0.0 {
        j.demands.iter_mut().for_each(|d| d.base = tidy(d.base * total / old));
    } else {
        j.set_primary_demand(total);
    }
}

fn swmm(m: &SwmmModel) -> Vec<Attribute> {
    let u = m.options.flow_units;
    let (len, flow, rain) = (u.length_label(), u.label(), u.rain_label());
    let (small, area) = if u.is_si() { ("mm", "m²") } else { ("in", "ft²") };
    let gages = m.rain_gages.iter().map(|g| (g.id.clone(), g.id.clone())).collect();
    vec![
        number!(Swmm, Manhole, "Invert elevation", len, ANY, junctions.invert),
        number!(Swmm, Manhole, "Depth", len, NOT_NEGATIVE, junctions.max_depth),
        number!(Swmm, Manhole, "Initial depth", len, NOT_NEGATIVE, junctions.init_depth),
        number!(Swmm, Manhole, "Surcharge depth", len, NOT_NEGATIVE, junctions.surcharge_depth),
        number!(Swmm, Manhole, "Ponded area", area, NOT_NEGATIVE, junctions.ponded_area),
        number!(Swmm, Manhole, "Constant inflow", flow, ANY, junctions.inflow.baseline),
        number!(Swmm, Outfall, "Invert elevation", len, ANY, outfalls.invert),
        switch!(Outfall, "Flap gate", outfalls.gated),
        number!(Swmm, Storage, "Invert elevation", len, ANY, storages.invert),
        number!(Swmm, Storage, "Depth", len, POSITIVE, storages.max_depth),
        number!(Swmm, Storage, "Initial depth", len, NOT_NEGATIVE, storages.init_depth),
        number!(Swmm, Storage, "Surcharge depth", len, NOT_NEGATIVE, storages.surcharge_depth),
        number!(Swmm, Storage, "Evaporation factor", "", FRACTION, storages.evap_fraction),
        number!(Swmm, Divider, "Invert elevation", len, ANY, dividers.invert),
        number!(Swmm, Divider, "Depth", len, NOT_NEGATIVE, dividers.max_depth),
        number!(Swmm, Divider, "Initial depth", len, NOT_NEGATIVE, dividers.init_depth),
        number!(Swmm, Conduit, "Diameter or height", len, POSITIVE, conduits, |c| Value::Number(Some(c.section.geom[0])).only_if(has_height(c)),
            |c, v| c.section.geom[0] = v),
        number!(Swmm, Conduit, "Manning's n", "", POSITIVE, conduits.roughness),
        number!(Swmm, Conduit, "Length", len, POSITIVE, conduits.length),
        number!(Swmm, Conduit, "Start offset", len, ANY, conduits.in_offset?),
        number!(Swmm, Conduit, "End offset", len, ANY, conduits.out_offset?),
        number!(Swmm, Conduit, "Entry loss", "", NOT_NEGATIVE, conduits.losses.entry),
        number!(Swmm, Conduit, "Exit loss", "", NOT_NEGATIVE, conduits.losses.exit),
        number!(Swmm, Conduit, "Average loss", "", NOT_NEGATIVE, conduits.losses.average),
        number!(Swmm, Conduit, "Seepage", rain, NOT_NEGATIVE, conduits.losses.seepage_rate),
        number!(Swmm, Conduit, "Initial flow", flow, NOT_NEGATIVE, conduits.init_flow),
        switch!(Conduit, "Flap gate", conduits.losses.flap_gate),
        number!(Swmm, SwmmPump, "Switch-on depth", len, NOT_NEGATIVE, pumps.startup_depth),
        number!(Swmm, SwmmPump, "Switch-off depth", len, NOT_NEGATIVE, pumps.shutoff_depth),
        switch!(SwmmPump, "On at the start", pumps.initially_on),
        number!(Swmm, Orifice, "Discharge coeff.", "", POSITIVE, orifices.discharge_coeff),
        number!(Swmm, Orifice, "Opening offset", len, ANY, orifices.offset?),
        number!(Swmm, Weir, "Crest offset", len, ANY, weirs.crest_offset?),
        number!(Swmm, Weir, "Discharge coeff.", "", POSITIVE, weirs.discharge_coeff),
        number!(Swmm, Outlet, "Outlet offset", len, ANY, outlets.offset?),
        switch!(Outlet, "Flap gate", outlets.flap_gate),
        text!(Swmm, Subcatchment, "Rain gage", gages, subcatchments.rain_gage),
        text!(Swmm, Subcatchment, OUTLET, Vec::new(), subcatchments.outlet),
        number!(Swmm, Subcatchment, "Area", u.area_label(), POSITIVE, subcatchments.area),
        number!(Swmm, Subcatchment, "Impervious", "%", PERCENT, subcatchments.imperv_pct),
        number!(Swmm, Subcatchment, "Width", len, POSITIVE, subcatchments.width),
        number!(Swmm, Subcatchment, "Slope", "%", NOT_NEGATIVE, subcatchments.slope_pct),
        number!(Swmm, Subcatchment, "Manning's n, impervious", "", POSITIVE, subcatchments.n_imperv),
        number!(Swmm, Subcatchment, "Manning's n, pervious", "", POSITIVE, subcatchments.n_perv),
        number!(Swmm, Subcatchment, "Storage depth, impervious", small, NOT_NEGATIVE, subcatchments.s_imperv),
        number!(Swmm, Subcatchment, "Storage depth, pervious", small, NOT_NEGATIVE, subcatchments.s_perv),
        number!(Swmm, Subcatchment, "Impervious, without storage", "%", PERCENT, subcatchments.pct_zero),
    ]
}

/// Sections from a transect or street have their size there.
fn has_height(c: &Conduit) -> bool {
    !matches!(c.section.shape, XsectShape::Dummy | XsectShape::Irregular | XsectShape::Street)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Document;
    use crate::properties::tests::{EPANET, SWMM};

    fn ids(list: &[&str]) -> HashSet<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    fn find<'a>(list: &'a [Attribute], kind: Kind, name: &str) -> &'a Attribute {
        list.iter().find(|a| a.kind == kind && a.name == name).unwrap_or_else(|| panic!("{kind:?} {name}"))
    }

    fn values(model: &Model, a: &Attribute) -> Vec<(String, Value)> {
        let mut out = Vec::new();
        a.each(model, &mut |id, v| out.push((id.to_owned(), v)));
        out
    }

    /// Writes a new value through every attribute and reads it back: only that attribute of that element may differ.
    #[test]
    fn every_attribute_changes_only_itself() {
        for text in [EPANET, SWMM] {
            let mut model = Document::from_bytes(text.as_bytes()).unwrap().model().clone();
            if let Model::Epanet(m) = &mut model {
                let m = std::sync::Arc::make_mut(m);
                let by_power = Pump { id: "U9".into(), head_curve: String::new(), power: Some(5.0), ..m.pumps[0].clone() };
                m.pumps.push(by_power);
            } else if let Model::Swmm(m) = &mut model {
                let m = std::sync::Arc::make_mut(m);
                let second = RainGage { id: "G9".into(), ..m.rain_gages[0].clone() };
                m.rain_gages.push(second);
            }
            let list = all(&model);
            for (i, a) in list.iter().enumerate() {
                let Some((id, old)) = values(&model, a).into_iter().find(|(_, v)| *v != Value::Absent) else {
                    panic!("no element with {}", a.name)
                };
                let new = match a.is_number {
                    true => Value::Number(Some(if *a.range.end() == 1.0 { 0.25 } else { 1.25 })),
                    false if a.options.is_empty() => Value::Text(if a.name == OUTLET { "S2" } else { "zone" }.into()),
                    false => a.options.iter().map(|(stored, _)| Value::Text(stored.clone())).rfind(|v| *v != old).unwrap(),
                };
                let mut edited = model.clone();
                let effect = apply(&mut edited, a, &ids(&[&id]), &Change::Set(new.clone()));
                assert!(values(&edited, a).contains(&(id.clone(), new)), "{:?} {}", a.kind, a.name);
                assert_eq!((effect.changed, effect.skipped), (1, 0), "{:?} {}", a.kind, a.name);
                for (j, other) in list.iter().enumerate().filter(|(j, _)| *j != i) {
                    assert_eq!(values(&model, other), values(&edited, other), "{} changed {} too ({j})", a.name, other.name);
                }
            }
        }
    }

    #[test]
    fn factors_and_sums() {
        let mut model = Document::from_bytes(EPANET.as_bytes()).unwrap().model().clone();
        let list = all(&model);
        let diameter = find(&list, Kind::Pipe, "Inner diameter");
        let pipes: Vec<String> = values(&model, diameter).into_iter().map(|v| v.0).collect();
        let every: HashSet<String> = pipes.iter().cloned().collect();
        apply(&mut model, diameter, &every, &Change::Set(Value::Number(Some(100.0))));
        let e = apply(&mut model, diameter, &ids(&[&pipes[0]]), &Change::Multiply(1.1));
        assert_eq!((e.changed, e.after.describe(diameter)), (1, "110 mm".into()));
        assert_eq!(Spread::of(&model, diameter, &every).describe(diameter), "100 to 110 mm");
        // A refused value leaves the element alone.
        let before = values(&model, diameter);
        let e = apply(&mut model, diameter, &every, &Change::Add(-105.0));
        assert!(e.refused.unwrap().contains("must be greater than 0"));
        assert_eq!(values(&model, diameter)[1..], before[1..]);
        // No own coefficient: nothing to multiply.
        let bulk = find(&list, Kind::Pipe, "Bulk coefficient");
        assert_eq!(apply(&mut model, bulk, &every, &Change::Multiply(2.0)).changed, 0);
    }

    #[test]
    fn several_demands_keep_their_shares() {
        let mut j = Junction { demands: [3.0, 1.0].map(|base| Demand { base, ..Demand::default() }).into(), ..Junction::default() };
        set_demand(&mut j, 8.0);
        assert_eq!(j.demands.iter().map(|d| d.base).collect::<Vec<_>>(), [6.0, 2.0]);
    }

    #[test]
    fn levels_have_to_stay_in_order() {
        let mut model = Document::from_bytes(EPANET.as_bytes()).unwrap().model().clone();
        let list = all(&model);
        let a = find(&list, Kind::Tank, "Maximum level");
        let e = apply(&mut model, a, &ids(&["T1"]), &Change::Set(Value::Number(Some(0.0))));
        assert!(e.refused.unwrap().starts_with("Tank T1"));
    }
}
