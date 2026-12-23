//! Properties of EPANET elements.

use std::f64::consts::PI;
use std::sync::Arc;

use egui::Ui;
use openbridge_egui::{Button, Icon, Severity};
use uyuflow_core::epanet::model::*;
use uyuflow_core::geo::elevation::record_manual;
use uyuflow_core::util::fmt_num;

use super::form::{ANY, Form, NOT_NEGATIVE, PERCENT, POSITIVE, choice, group, note, warn};
use super::{
    Target, course, elevation_source, ends, heading, map_length, materials, node_row, one_line, position, shown, step,
};
use crate::dialogs::items::Item;
use crate::element::{Element, Kind};
use crate::state::State;

pub fn show(ui: &mut Ui, s: &mut State, m: &Arc<EpanetModel>, e: &Element) {
    match e.kind {
        Kind::Junction => junction(ui, s, m, e),
        Kind::Reservoir => reservoir(ui, s, m, e),
        Kind::Tank => tank(ui, s, m, e),
        Kind::Pipe => pipe(ui, s, m, e),
        Kind::Pump => pump(ui, s, m, e),
        Kind::Valve => valve(ui, s, m, e),
        Kind::Label => label(ui, s, m, e),
        _ => {}
    }
}

fn about(ui: &mut Ui, f: &mut Form, description: &mut String, tag: &mut String) {
    f.checked(ui, "Description", description, "none", one_line);
    f.help("One word for grouping elements, for example a pressure zone.").checked(ui, "Tag", tag, "none", one_line);
}

/// Writes an edited copy back as one undo step.
fn save(s: &mut State, f: Form, e: &Element, write: impl FnOnce(&mut EpanetModel)) {
    if let Some(what) = f.finish() {
        s.doc.edit_epanet(&step(&what, e), write);
    }
}

fn length_unit(m: &EpanetModel) -> &'static str {
    m.hydraulics.flow_units.length_label()
}

fn is_junction(m: &EpanetModel, id: &str) -> bool {
    m.junction(id).is_some()
}

// --- Nodes ---------------------------------------------------------------------------------

fn junction(ui: &mut Ui, s: &mut State, m: &EpanetModel, e: &Element) {
    let Some(old) = m.junction(&e.id) else { return };
    let (mut j, mut f) = (old.clone(), Form::default());
    about(ui, &mut f, &mut j.description, &mut j.tag);
    heading(ui, "Position");
    position(ui, s, e);
    f.number(ui, "Elevation", &mut j.elevation, length_unit(m), ANY);
    elevation_source(ui, m.elevation_provenance.get(&e.id), old.elevation);

    heading(ui, "Demand");
    demands(ui, s, &mut f, m, &mut j);

    group(ui, "Emitter", j.emitter.is_some(), |ui| {
        let unit = format!("{}/{}^{}", m.hydraulics.flow_units.label(), m.hydraulics.pressure_unit().label(), fmt_num(m.hydraulics.emitter_exponent));
        let mut v = j.emitter;
        f.help("Outflow = coefficient × pressure^exponent. Used for sprinklers, hydrants and leaks.")
            .optional(ui, "Coefficient", &mut v, "none", "", NOT_NEGATIVE);
        j.emitter = v.filter(|v| *v > 0.0);
        note(ui, format!("Unit: {unit}. The exponent is set in the options."));
    });
    quality(ui, s, &mut f, m, &mut j.initial_quality, &mut j.source);
    save(s, f, e, |m| {
        if j.elevation != old.elevation {
            let si = m.is_si();
            record_manual(&mut m.elevation_provenance, &e.id, j.elevation, si);
        }
        if let Some(x) = m.junction_mut(&e.id) {
            *x = j;
        }
    });
}

fn demands(ui: &mut Ui, s: &mut State, f: &mut Form, m: &EpanetModel, j: &mut Junction) {
    let unit = m.hydraulics.flow_units.label();
    let none = default_pattern(m);
    let several = j.demands.len() > 1;
    let mut rows = j.demands.clone();
    if rows.is_empty() {
        // One empty row to type into. It is stored when it gets a value.
        rows.push(Demand::default());
    }
    let mut remove = None;
    for (i, d) in rows.iter_mut().enumerate() {
        ui.push_id(("demand", i), |ui| {
            if several {
                ui.horizontal(|ui| {
                    ui.label(openbridge_egui::semibold(format!("Demand {}", i + 1)));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(Button::icon_only(Icon::DELETE, format!("Remove demand {}", i + 1))).clicked() {
                            remove = Some(i);
                        }
                    });
                });
            }
            f.help("Average demand. A negative value is an inflow.").number(ui, "Base demand", &mut d.base, unit, ANY);
            f.reference(ui, s, "Demand pattern", &mut d.pattern, Item::Pattern, &none);
            f.checked(ui, "Category", &mut d.category, "none", one_line);
        });
    }
    if several {
        shown(ui, "Sum", j.base_demand(), 4, unit);
    }
    if let Some(i) = remove {
        rows.remove(i);
        f.mark(format!("Remove demand {}", i + 1));
    }
    if ui.add(Button::flat("Add demand").icon(Icon::WIDGET_ADD)).clicked() {
        rows.push(Demand::default());
        f.mark("Add demand");
    }
    if f.is_changed() && !(rows.len() == 1 && rows[0] == Demand::default() && j.demands.is_empty()) {
        j.demands = rows;
    }
}

/// What applies to a demand without a pattern.
fn default_pattern(m: &EpanetModel) -> String {
    let id = &m.hydraulics.default_pattern;
    if !id.is_empty() && m.pattern(id).is_some() { format!("{id} (default)") } else { "Constant".into() }
}

const SOURCES: &str = "Inflow quality: concentration of water that enters the network here.
Mass per minute: added whatever the flow.
Fixed at outlet: raises the water leaving here to a concentration.
Added to flow: adds a concentration to the water passing.";

fn source_name(k: SourceType) -> &'static str {
    match k {
        SourceType::Concen => "Inflow quality",
        SourceType::Mass => "Mass per minute",
        SourceType::Setpoint => "Fixed at outlet",
        SourceType::FlowPaced => "Added to flow",
    }
}

fn quality(ui: &mut Ui, s: &mut State, f: &mut Form, m: &EpanetModel, initial: &mut f64, source: &mut Option<QualitySource>) {
    group(ui, "Water quality", *initial != 0.0 || source.is_some(), |ui| {
        let unit = m.quality.unit();
        f.number(ui, "Initial quality", initial, unit, NOT_NEGATIVE);
        let mut kind = source.as_ref().map(|x| x.kind);
        let options = std::iter::once(None).chain(SourceType::ALL.iter().copied().map(Some));
        f.help(SOURCES).choice(ui, "Source", &mut kind, options, |k| k.map_or("None", source_name).into());
        *source = kind.map(|kind| QualitySource { kind, ..source.take().unwrap_or(QualitySource { kind, strength: 0.0, pattern: String::new() }) });
        if let Some(x) = source {
            let per_minute = format!("{}/min", unit.split('/').next().unwrap_or_default());
            f.number(ui, "Source strength", &mut x.strength, if x.kind == SourceType::Mass { &per_minute } else { unit }, NOT_NEGATIVE);
            f.reference(ui, s, "Source pattern", &mut x.pattern, Item::Pattern, "Constant");
        }
        match m.quality.analysis {
            QualityAnalysis::None => _ = note(ui, "The simulation does not compute water quality. Choose an analysis in the options."),
            QualityAnalysis::Chemical => {}
            _ if source.is_some() => _ = note(ui, "Sources only act in a chemical analysis."),
            _ => {}
        }
    });
}

fn reservoir(ui: &mut Ui, s: &mut State, m: &EpanetModel, e: &Element) {
    let Some(old) = m.reservoir(&e.id) else { return };
    let (mut r, mut f) = (old.clone(), Form::default());
    about(ui, &mut f, &mut r.description, &mut r.tag);
    heading(ui, "Position");
    position(ui, s, e);
    heading(ui, "Water level");
    f.help("Elevation of the water surface plus any pressure head.").number(ui, "Total head", &mut r.head, length_unit(m), ANY);
    elevation_source(ui, m.elevation_provenance.get(&e.id), old.head);
    f.reference(ui, s, "Head pattern", &mut r.head_pattern, Item::Pattern, "Constant");
    quality(ui, s, &mut f, m, &mut r.initial_quality, &mut r.source);
    save(s, f, e, |m| {
        if r.head != old.head {
            let si = m.is_si();
            record_manual(&mut m.elevation_provenance, &e.id, r.head, si);
        }
        if let Some(x) = m.reservoir_mut(&e.id) {
            *x = r;
        }
    });
}

/// Volume of a tank at a level, from its curve or as a cylinder. `None` when the curve does not reach the level.
pub fn tank_volume(m: &EpanetModel, t: &Tank, level: f64) -> Option<f64> {
    let Some(c) = m.curve(&t.volume_curve) else {
        return Some(t.min_volume + PI * t.diameter * t.diameter / 4.0 * (level - t.min_level));
    };
    let w = c.points.windows(2).find(|w| w[0].x <= level && level <= w[1].x && w[1].x > w[0].x)?;
    Some(w[0].y + (w[1].y - w[0].y) * (level - w[0].x) / (w[1].x - w[0].x))
}

fn mixing_name(k: MixingModel) -> &'static str {
    match k {
        MixingModel::Mixed => "Fully mixed",
        MixingModel::TwoCompartment => "Two compartments",
        MixingModel::Fifo => "First in, first out",
        MixingModel::Lifo => "Last in, first out",
    }
}

fn tank(ui: &mut Ui, s: &mut State, m: &EpanetModel, e: &Element) {
    let Some(old) = m.tank(&e.id) else { return };
    let (mut t, mut f) = (old.clone(), Form::default());
    let (len, volume) = (length_unit(m), m.hydraulics.flow_units.volume_label());
    about(ui, &mut f, &mut t.description, &mut t.tag);
    heading(ui, "Position");
    position(ui, s, e);
    f.number(ui, "Bottom elevation", &mut t.elevation, len, ANY);
    elevation_source(ui, m.elevation_provenance.get(&e.id), old.elevation);

    heading(ui, "Levels above the bottom");
    f.number(ui, "Maximum level", &mut t.max_level, len, old.init_level.max(old.min_level)..=f64::INFINITY);
    f.number(ui, "Initial level", &mut t.init_level, len, old.min_level..=old.max_level);
    f.number(ui, "Minimum level", &mut t.min_level, len, 0.0..=old.init_level);
    f.help("When it is full, water flows out instead of the inlet closing.").switch(ui, "Can overflow", &mut t.can_overflow);

    heading(ui, "Volume");
    let by_curve = !t.volume_curve.is_empty();
    // A tank without a diameter would be a reservoir in the file.
    f.help("Diameter of a round tank with the same area.").number(ui, "Diameter", &mut t.diameter, len, POSITIVE);
    f.reference(ui, s, "Volume curve", &mut t.volume_curve, Item::Curve, "None");
    f.help("Volume below the minimum level.").number(ui, "Minimum volume", &mut t.min_volume, volume, NOT_NEGATIVE);
    match (tank_volume(m, old, old.min_level), tank_volume(m, old, old.max_level)) {
        (Some(a), Some(b)) => shown(ui, "Usable volume", b - a, 1, volume),
        _ => warn(ui, "The volume curve does not cover the levels from minimum to maximum. The simulation will stop with an error."),
    }
    if by_curve {
        note(ui, "The volume curve replaces the diameter and the minimum volume.");
    }
    let used = t.mixing != MixingModel::Mixed || t.bulk_coeff.is_some();
    group(ui, "Mixing and reaction", used, |ui| {
        f.choice(ui, "Mixing model", &mut t.mixing, MixingModel::ALL.iter().copied(), |k| mixing_name(*k).into());
        if t.mixing == MixingModel::TwoCompartment {
            f.help("Share of the volume that belongs to the compartment at the inlet.")
                .optional(ui, "Inlet compartment", &mut t.mixing_fraction, "1", "of total", 0.0..=1.0);
        }
        let global = fmt_num(m.reactions.global_bulk);
        f.help("Negative for decay, positive for growth.").optional(ui, "Bulk coefficient", &mut t.bulk_coeff, &format!("{global} (global)"), "1/d", ANY);
    });
    quality(ui, s, &mut f, m, &mut t.initial_quality, &mut t.source);
    save(s, f, e, |m| {
        if t.elevation != old.elevation {
            let si = m.is_si();
            record_manual(&mut m.elevation_provenance, &e.id, t.elevation, si);
        }
        if let Some(x) = m.tank_mut(&e.id) {
            *x = t;
        }
    });
}

const ANCHOR: Target = Target { label: "Stays with node", key: "property anchor", accepts: Kind::is_node };

fn label(ui: &mut Ui, s: &mut State, m: &Arc<EpanetModel>, e: &Element) {
    let Some(old) = m.label(&e.id) else { return };
    let (mut l, mut f) = (old.clone(), Form::default());
    f.checked(ui, "Text", &mut l.text, "", |t| match one_line(t)? {
        t if t.is_empty() => Err("Enter a text, or delete the label".into()),
        t => Ok(t),
    });
    position(ui, s, e);
    let find = find_node(m);
    node_row(ui, s, &mut f, e, &ANCHOR, &mut l.anchor_node, |t| if t.trim().is_empty() { Ok(String::new()) } else { find(t) });
    save(s, f, e, |m| m.labels.iter_mut().filter(|x| x.key == l.key).for_each(|x| *x = l.clone()));
}

// --- Links ---------------------------------------------------------------------------------

fn find_node(m: &Arc<EpanetModel>) -> impl Fn(&str) -> Result<String, String> + use<> {
    let m = m.clone();
    move |t| {
        let t = t.trim();
        if m.node(t).is_some() { Ok(t.to_owned()) } else { Err(format!("There is no node \"{t}\"")) }
    }
}

/// Unit of the wall coefficient, which follows the order of the reaction.
pub fn wall_unit(m: &EpanetModel) -> &'static str {
    match (m.reactions.wall_order == 0.0, m.is_si()) {
        (true, true) => "mg/m²/d",
        (true, false) => "mg/ft²/d",
        (false, true) => "m/d",
        (false, false) => "ft/d",
    }
}

/// Name and unit of the roughness in the headloss formula of the project.
pub fn roughness_label(m: &EpanetModel) -> (&'static str, &'static str) {
    match m.hydraulics.headloss {
        HeadlossFormula::HazenWilliams => ("Roughness C", ""),
        HeadlossFormula::DarcyWeisbach => ("Roughness height", if m.is_si() { "mm" } else { "0.001 ft" }),
        HeadlossFormula::ChezyManning => ("Manning's n", ""),
    }
}

fn pipe(ui: &mut Ui, s: &mut State, m: &Arc<EpanetModel>, e: &Element) {
    let Some(old) = m.pipe(&e.id) else { return };
    let (mut p, mut f) = (old.clone(), Form::default());
    let (len, dia) = (length_unit(m), m.hydraulics.flow_units.diameter_label());
    about(ui, &mut f, &mut p.description, &mut p.tag);
    heading(ui, "Course");
    ends(ui, s, &mut f, e, &mut p.start, &mut p.end, find_node(m));
    course(ui, s, e, p.vertices.len());
    f.number(ui, "Length", &mut p.length, len, POSITIVE);
    map_length(ui, s, e, &m.polyline(&e.id), old.length);

    heading(ui, "Pipe");
    f.number(ui, "Inner diameter", &mut p.diameter, dia, POSITIVE);
    let (name, unit) = roughness_label(m);
    f.number(ui, name, &mut p.roughness, unit, POSITIVE);
    if let Some(v) = materials::menu(ui, |x| x.for_epanet(m.hydraulics.headloss, m.is_si())) {
        p.roughness = v;
        f.mark(name);
    }
    f.help("Sum of the loss coefficients of bends, tees and fittings.").number(ui, "Minor loss", &mut p.minor_loss, "", NOT_NEGATIVE);
    f.help("A check valve lets water flow from the start to the end node only.");
    f.choice(ui, "Status", &mut p.status, PipeStatus::ALL.iter().copied(), |k| match k {
        PipeStatus::CheckValve => "Check valve".into(),
        k => k.as_str().into(),
    });
    group(ui, "Leakage", p.leakage.is_some(), |ui| {
        let (mut area, mut growth) = p.leakage.unwrap_or_default();
        f.number(ui, "Leak area", &mut area, "mm²", NOT_NEGATIVE);
        f.number(ui, "Growth", &mut growth, "mm²", NOT_NEGATIVE);
        note(ui, format!("Area per 100 {len} of pipe, and how much it grows per {len} of pressure head."));
        p.leakage = (area != 0.0 || growth != 0.0).then_some((area, growth));
    });
    group(ui, "Reaction", p.bulk_coeff.is_some() || p.wall_coeff.is_some(), |ui| {
        let global = |v: f64| format!("{} (global)", fmt_num(v));
        f.help("Negative for decay, positive for growth.").optional(ui, "Bulk coefficient", &mut p.bulk_coeff, &global(m.reactions.global_bulk), "1/d", ANY);
        f.optional(ui, "Wall coefficient", &mut p.wall_coeff, &global(m.reactions.global_wall), wall_unit(m), ANY);
    });
    save(s, f, e, |m| m.pipe_mut(&e.id).into_iter().for_each(|x| *x = p.clone()));
}

#[derive(Clone, Copy, PartialEq)]
enum Drive {
    Curve,
    Power,
}

#[derive(Clone, Copy, PartialEq)]
enum Start {
    On,
    Off,
    Speed,
}

fn pump(ui: &mut Ui, s: &mut State, m: &Arc<EpanetModel>, e: &Element) {
    let Some(old) = m.pump(&e.id) else { return };
    let (mut p, mut f) = (old.clone(), Form::default());
    about(ui, &mut f, &mut p.description, &mut p.tag);
    heading(ui, "Course");
    ends(ui, s, &mut f, e, &mut p.start, &mut p.end, find_node(m));
    course(ui, s, e, p.vertices.len());

    heading(ui, "Pump");
    // A pump with neither curve nor power is incomplete; what was chosen last says which one to ask for.
    let id = ui.make_persistent_id("drive");
    let chosen = ui.data(|d| d.get_temp::<Drive>(id));
    let mut drive = match (old.head_curve.is_empty(), old.power) {
        (false, _) => Drive::Curve,
        (true, Some(_)) => Drive::Power,
        _ => chosen.unwrap_or(Drive::Curve),
    };
    let before = drive;
    f.row(ui, "Described by", |ui| {
        choice(ui, "Described by", &mut drive, [Drive::Curve, Drive::Power], |d| {
            if *d == Drive::Curve { "Head curve".into() } else { "Constant power".into() }
        })
    });
    if drive != before {
        ui.data_mut(|d| d.insert_temp(id, drive));
        p.head_curve.clear();
        p.power = None;
    }
    match drive {
        Drive::Curve => f.reference(ui, s, "Head curve", &mut p.head_curve, Item::Curve, ""),
        Drive::Power => {
            let unit = if m.is_si() { "kW" } else { "hp" };
            f.help("Power given to the water, at any flow.").optional(ui, "Power", &mut p.power, "enter a value", unit, POSITIVE);
        }
    }
    if p.head_curve.is_empty() && p.power.is_none() {
        let missing = if drive == Drive::Curve { "Choose a head curve" } else { "Enter the power" };
        warn(ui, format!("{missing}. The simulation does not start without it."));
    }
    f.help("Speed compared with the one of the head curve.").optional(ui, "Relative speed", &mut p.speed, "1", "", NOT_NEGATIVE);
    f.reference(ui, s, "Speed pattern", &mut p.speed_pattern, Item::Pattern, "None");
    let mut start = match p.status {
        PumpStatus::Open => Start::On,
        PumpStatus::Closed => Start::Off,
        PumpStatus::Speed(_) => Start::Speed,
    };
    f.choice(ui, "At the start", &mut start, [Start::On, Start::Off, Start::Speed], |k| match k {
        Start::On => "On".into(),
        Start::Off => "Off".into(),
        Start::Speed => "On at another speed".into(),
    });
    p.status = match (start, p.status) {
        (Start::On, _) => PumpStatus::Open,
        (Start::Off, _) => PumpStatus::Closed,
        (_, PumpStatus::Speed(v)) => PumpStatus::Speed(v),
        _ => PumpStatus::Speed(p.speed.unwrap_or(1.0)),
    };
    if let PumpStatus::Speed(v) = &mut p.status {
        f.number(ui, "Speed at the start", v, "", NOT_NEGATIVE);
    }
    let used = !p.efficiency_curve.is_empty() || p.energy_price.is_some() || !p.price_pattern.is_empty();
    group(ui, "Energy", used, |ui| {
        let efficiency = format!("Constant {} %", fmt_num(m.energy.global_efficiency));
        f.reference(ui, s, "Efficiency curve", &mut p.efficiency_curve, Item::Curve, &efficiency);
        let price = format!("{} (global)", fmt_num(m.energy.global_price));
        f.optional(ui, "Energy price", &mut p.energy_price, &price, "/kWh", NOT_NEGATIVE);
        let global = &m.energy.price_pattern;
        let none = if global.is_empty() { "Constant".into() } else { format!("{global} (global)") };
        f.reference(ui, s, "Price pattern", &mut p.price_pattern, Item::Pattern, &none);
    });
    save(s, f, e, |m| m.pump_mut(&e.id).into_iter().for_each(|x| *x = p.clone()));
}

/// `PRV, pressure reducing`: the short form first, as lists cut off the end.
pub fn valve_name(k: ValveType) -> String {
    let name = k.display_name().split(" (").next().unwrap_or_default();
    format!("{}, {}", k.as_str(), name.to_lowercase())
}

/// Name, unit, limits and meaning.
pub type Setting = (&'static str, &'static str, std::ops::RangeInclusive<f64>, &'static str);

/// The setting of a type of valve. `None`: the type has no setting.
pub fn setting_of(m: &EpanetModel, kind: ValveType) -> Option<Setting> {
    let pressure = m.hydraulics.pressure_unit().label();
    Some(match kind {
        ValveType::Prv => ("Pressure setting", pressure, NOT_NEGATIVE, "Highest pressure allowed after the valve."),
        ValveType::Psv => ("Pressure setting", pressure, NOT_NEGATIVE, "Lowest pressure to keep before the valve."),
        ValveType::Pbv => ("Pressure drop", pressure, NOT_NEGATIVE, "Pressure that the valve always takes away."),
        ValveType::Fcv => ("Flow setting", m.hydraulics.flow_units.label(), NOT_NEGATIVE, "Highest flow the valve lets through."),
        ValveType::Tcv => ("Loss coefficient", "", NOT_NEGATIVE, "Minor loss coefficient of the throttled valve."),
        ValveType::Pcv => ("Opening", "%", PERCENT, "0 is closed, 100 is fully open."),
        ValveType::Gpv => return None,
    })
}

fn valve(ui: &mut Ui, s: &mut State, m: &Arc<EpanetModel>, e: &Element) {
    let Some(old) = m.valve(&e.id) else { return };
    let (mut v, mut f) = (old.clone(), Form::default());
    about(ui, &mut f, &mut v.description, &mut v.tag);
    heading(ui, "Course");
    ends(ui, s, &mut f, e, &mut v.start, &mut v.end, find_node(m));
    course(ui, s, e, v.vertices.len());

    heading(ui, "Valve");
    f.choice(ui, "Type", &mut v.kind, ValveType::ALL.iter().copied(), |k| valve_name(*k));
    if v.kind != old.kind {
        let pressure = |k| matches!(k, ValveType::Prv | ValveType::Psv | ValveType::Pbv);
        if !(pressure(v.kind) && pressure(old.kind)) {
            // 50 psi must not become 50 gpm.
            v.setting = if v.kind == ValveType::Pcv { 100.0 } else { 0.0 };
            v.curve.clear();
            s.toast(Severity::Info, format!("The setting of valve {} was reset, because it means something else for this type", e.id));
        }
    }
    f.number(ui, "Diameter", &mut v.diameter, m.hydraulics.flow_units.diameter_label(), POSITIVE);
    if let Some((name, unit, range, help)) = setting_of(m, v.kind) {
        f.help(help).number(ui, name, &mut v.setting, unit, range);
    }
    match v.kind {
        ValveType::Gpv => {
            f.help("Headloss for each flow.").reference(ui, s, "Headloss curve", &mut v.curve, Item::Curve, "");
            if v.curve.is_empty() {
                warn(ui, "Choose a headloss curve. The simulation does not start without it.");
            }
        }
        ValveType::Pcv => {
            f.help("Flow coefficient in percent of the fully open valve, for each opening.")
                .reference(ui, s, "Characteristic", &mut v.curve, Item::Curve, "Linear");
        }
        _ => {}
    }
    f.help("Loss coefficient of the fully open valve.").number(ui, "Minor loss", &mut v.minor_loss, "", NOT_NEGATIVE);
    f.help("An active valve works by its setting. The others ignore it until a control changes the valve.");
    f.choice(ui, "Status", &mut v.status, ValveStatus::ALL.iter().copied(), |k| match k {
        ValveStatus::None => "Active".into(),
        ValveStatus::Open => "Fully open".into(),
        ValveStatus::Closed => "Closed".into(),
    });
    if matches!(old.kind, ValveType::Prv | ValveType::Psv | ValveType::Fcv) && !(is_junction(m, &old.start) && is_junction(m, &old.end)) {
        warn(ui, "This type of valve cannot be connected to a reservoir or tank directly. Put a short pipe in between.");
    }
    save(s, f, e, |m| m.valve_mut(&e.id).into_iter().for_each(|x| *x = v.clone()));
}

#[cfg(test)]
mod tests {
    use uyuflow_core::geometry::Point2;

    use super::*;

    #[test]
    fn tank_volumes() {
        let mut m = EpanetModel::default();
        let mut t = Tank { diameter: 2.0, min_level: 1.0, max_level: 3.0, min_volume: 5.0, ..Default::default() };
        assert!((tank_volume(&m, &t, 3.0).unwrap() - (5.0 + 2.0 * PI)).abs() < 1e-9);
        let points = vec![Point2::new(0.0, 0.0), Point2::new(2.0, 10.0), Point2::new(4.0, 40.0)];
        m.curves.push(Curve { id: "V".into(), kind: CurveType::Volume, comment: String::new(), points });
        t.volume_curve = "V".into();
        assert_eq!(tank_volume(&m, &t, 3.0), Some(25.0));
        assert_eq!(tank_volume(&m, &t, 5.0), None);
    }
}
