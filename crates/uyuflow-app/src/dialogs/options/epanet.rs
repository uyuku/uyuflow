use egui::Ui;
use openbridge_egui::{Severity, message, section, tabs};
use uyuflow_core::epanet::inp::format_time;
use uyuflow_core::epanet::model::*;
use uyuflow_core::units::{FlowUnit, PressureUnit};

use super::unit_change;
use crate::dialogs::dates::typed_clock;
use crate::dialogs::items::Item;
use crate::fields;
use crate::properties::form::{ANY, Form, NOT_NEGATIVE, POSITIVE, note};
use crate::state::State;

#[derive(Clone, PartialEq)]
pub struct Parts {
    pub hydraulics: HydraulicOptions,
    pub quality: QualityOptions,
    pub reactions: ReactionOptions,
    pub times: TimeOptions,
    pub energy: EnergyOptions,
    pub report: ReportOptions,
}

#[derive(Clone, Copy, PartialEq, Default)]
pub enum Tab {
    #[default]
    Times,
    Hydraulics,
    Demand,
    Quality,
    Energy,
    Report,
}

impl Parts {
    pub fn of(m: &EpanetModel) -> Self {
        Self {
            hydraulics: m.hydraulics.clone(),
            quality: m.quality.clone(),
            reactions: m.reactions.clone(),
            times: m.times.clone(),
            energy: m.energy.clone(),
            report: m.report.clone(),
        }
    }

    pub fn apply(self, m: &mut EpanetModel) {
        // The defaults of new elements are numbers in the units of the project as well.
        let (old, new) = (&m.hydraulics, &self.hydraulics);
        let old = ProjectDefaults::for_units(old.flow_units, old.headloss);
        let new = ProjectDefaults::for_units(new.flow_units, new.headloss);
        let d = &mut m.defaults;
        for (v, old, new) in [
            (&mut d.tank_diameter, old.tank_diameter, new.tank_diameter),
            (&mut d.tank_height, old.tank_height, new.tank_height),
            (&mut d.pipe_length, old.pipe_length, new.pipe_length),
            (&mut d.pipe_diameter, old.pipe_diameter, new.pipe_diameter),
            (&mut d.pipe_roughness, old.pipe_roughness, new.pipe_roughness),
        ] {
            if old != new {
                *v = new;
            }
        }
        (m.hydraulics, m.quality, m.reactions) = (self.hydraulics, self.quality, self.reactions);
        (m.times, m.energy, m.report) = (self.times, self.energy, self.report);
    }

    /// What the engine refuses.
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        let h = &self.hydraulics;
        // The engine applies this limit in the pressure unit of the file.
        if h.demand_model == DemandModel::Pda && h.required_pressure - h.minimum_pressure < 0.1 - 1e-9 {
            let unit = h.pressure_unit().label();
            out.push(format!("The required pressure has to be at least 0.1 {unit} above the minimum pressure."));
        }
        if self.quality.analysis == QualityAnalysis::Trace && self.quality.trace_node.is_empty() {
            out.push("Enter the node whose water is traced.".into());
        }
        out
    }
}

/// How the engine corrects steps that do not fit together.
pub fn step_remarks(t: &TimeOptions) -> Vec<String> {
    let mut out = Vec::new();
    let limit = t.pattern_step.min(t.report_step);
    if t.hydraulic_step > limit && t.duration > 0 {
        let which = if t.pattern_step <= t.report_step { "pattern" } else { "report" };
        out.push(format!(
            "The hydraulic step is longer than the {which} step. EPANET shortens it to {}.", format_time(limit)
        ));
    }
    let hydraulic = t.hydraulic_step.min(limit);
    for (step, name) in [(t.quality_step, "water quality"), (t.rule_step, "rule")] {
        if step.is_some_and(|s| s > hydraulic) {
            out.push(format!("The {name} step is longer than the hydraulic step. EPANET shortens it to {}.", format_time(hydraulic)));
        }
    }
    if t.report_start > t.duration {
        out.push("The report start is after the end. EPANET reports from the beginning.".into());
    }
    out
}

/// Number of moments with results.
pub fn periods(t: &TimeOptions) -> i64 {
    if t.statistic != ReportStatistic::None || t.duration == 0 || t.report_step <= 0 {
        return 1;
    }
    let start = if t.report_start > t.duration { 0 } else { t.report_start };
    (t.duration - start) / t.report_step + 1
}

pub fn show(ui: &mut Ui, s: &mut State, m: &EpanetModel, old: &Parts, p: &mut Parts, tab: &mut Tab) {
    let list = [
        (Tab::Times, None, "Times"),
        (Tab::Hydraulics, None, "Hydraulics"),
        (Tab::Demand, None, "Demand"),
        (Tab::Quality, None, "Water quality"),
        (Tab::Energy, None, "Energy"),
        (Tab::Report, None, "Report"),
    ];
    tabs(ui, tab, &list);
    ui.add_space(4.0);
    let mut f = Form::default();
    match tab {
        Tab::Times => times(ui, &mut f, &mut p.times),
        Tab::Hydraulics => hydraulics(ui, &mut f, m, &old.hydraulics, &mut p.hydraulics),
        Tab::Demand => demand(ui, s, &mut f, &mut p.hydraulics),
        Tab::Quality => quality(ui, &mut f, m, p),
        Tab::Energy => energy(ui, s, &mut f, &mut p.energy),
        Tab::Report => report(ui, &mut f, &mut p.report),
    }
}

fn times(ui: &mut Ui, f: &mut Form, t: &mut TimeOptions) {
    section(ui, "Simulation");
    f.help("0 computes a single moment.").time(ui, "Duration", &mut t.duration, 0);
    f.row(ui, "Clock time at the start", |ui| {
        let current = format_time(t.start_clock);
        match fields::parsed(ui, "clock", &current, "", "h:mm", egui::Align2::RIGHT_CENTER, typed_clock) {
            Some(v) if v != t.start_clock => {
                t.start_clock = v;
                true
            }
            _ => false,
        }
    });

    section(ui, "Steps");
    f.help("Longest time between two solutions. EPANET adds steps when a tank gets full or a control acts.")
        .time(ui, "Hydraulic step", &mut t.hydraulic_step, 1);
    f.help("Time that each value of a pattern lasts.").time(ui, "Pattern step", &mut t.pattern_step, 1);
    f.help("Place in the patterns at which the simulation begins.").time(ui, "Pattern start", &mut t.pattern_start, 0);
    let derived = format_time((t.hydraulic_step.min(t.pattern_step).min(t.report_step) / 10).max(1));
    f.optional_time(ui, "Water quality step", &mut t.quality_step, &format!("{derived} (derived)"), 1);
    f.help("How often rule-based controls are checked.").optional_time(ui, "Rule step", &mut t.rule_step, &format!("{derived} (derived)"), 1);

    section(ui, "Results");
    f.time(ui, "Report step", &mut t.report_step, 1);
    f.time(ui, "Report start", &mut t.report_start, 0);
    f.help("Everything except \"All periods\" gives one value for the whole simulation.")
        .choice(ui, "Results show", &mut t.statistic, ReportStatistic::ALL.iter().copied(), |k| match k {
            ReportStatistic::None => "All periods".into(),
            ReportStatistic::Average => "Averages only".into(),
            ReportStatistic::Minimum => "Lowest values only".into(),
            ReportStatistic::Maximum => "Highest values only".into(),
            ReportStatistic::Range => "Highest minus lowest value".into(),
        });
    let n = periods(t);
    note(ui, if n == 1 { "The simulation gives one set of results.".into() } else { format!("The simulation gives results for {n} periods.") });
    for r in step_remarks(t) {
        message(ui, Severity::Caution, r);
    }
}

fn flow_name(u: FlowUnit) -> String {
    let label = u.label();
    if label.eq_ignore_ascii_case(u.as_str()) { label.into() } else { format!("{label} ({u})") }
}

fn hydraulics(ui: &mut Ui, f: &mut Form, m: &EpanetModel, old: &HydraulicOptions, h: &mut HydraulicOptions) {
    section(ui, "Units and formula");
    f.choice(ui, "Flow unit", &mut h.flow_units, FlowUnit::ALL.iter().copied(), |u| flow_name(*u));
    if h.flow_units != old.flow_units {
        let system = match (old.flow_units.is_si(), h.flow_units.is_si()) {
            (true, false) => Some("Lengths become feet, diameters inches and pressures psi."),
            (false, true) => Some("Lengths become metres, diameters millimetres and pressures metres."),
            _ => None,
        };
        unit_change(ui, old.flow_units.label(), h.flow_units.label(), system);
    }
    let default = PressureUnit::default_for(h.flow_units);
    let options = std::iter::once(None).chain(PressureUnit::ALL.iter().copied().map(Some));
    f.choice(ui, "Pressure unit", &mut h.pressure_units, options, |u| match u {
        None => format!("{} (default)", default.label()),
        Some(u) => u.label().into(),
    });
    if h.pressure_unit() != old.pressure_unit() && h.flow_units.is_si() == old.flow_units.is_si() {
        message(ui, Severity::Caution, "Valve settings, emitters and the pressure limits of the demand are read in the new unit. They are not converted.");
    }
    f.choice(ui, "Headloss formula", &mut h.headloss, HeadlossFormula::ALL.iter().copied(), |k| k.display_name().into());
    if h.headloss != old.headloss && !m.pipes.is_empty() {
        let n = m.pipes.len();
        message(ui, Severity::Caution, format!("The roughness of the {n} pipes means something else in this formula. Set new values, for example with \"Edit selected elements\"."));
    }

    section(ui, "Fluid");
    f.help("Density compared with water.").number(ui, "Specific gravity", &mut h.specific_gravity, "", POSITIVE);
    f.help("Compared with water at 20 °C. A value up to 0.001 is taken as kinematic viscosity.")
        .number(ui, "Relative viscosity", &mut h.viscosity, "", POSITIVE);

    section(ui, "Emitters");
    f.number(ui, "Exponent", &mut h.emitter_exponent, "", POSITIVE);
    f.help("At negative pressure water enters the network through emitters.").switch(ui, "Backflow through emitters", &mut h.emitter_backflow);

    section(ui, "Accuracy");
    f.count(ui, "Highest number of trials", &mut h.trials, 1..=100_000);
    f.help("Sum of all flow changes in the last trial divided by the total flow.").number(ui, "Accuracy", &mut h.accuracy, "", 1e-5..=0.1);
    f.help("0 for no limit.").number(ui, "Largest headloss error", &mut h.head_error, h.flow_units.length_label(), NOT_NEGATIVE);
    f.help("0 for no limit.").number(ui, "Largest flow change", &mut h.flow_change, h.flow_units.label(), NOT_NEGATIVE);
    f.choice(ui, "Without a solution", &mut h.unbalanced, Unbalanced::ALL.iter().copied(), |k| match k {
        Unbalanced::Stop => "Stop the simulation".into(),
        Unbalanced::Continue => "Continue with a warning".into(),
    });
    if h.unbalanced == Unbalanced::Continue {
        f.help("Trials with the status of all links kept as it is.").count(ui, "Extra trials", &mut h.unbalanced_trials, 0..=100_000);
    }
    f.help("Trials between two checks of pumps, check valves and tanks.").count(ui, "Status check every", &mut h.check_freq, 1..=1000);
    f.help("Trials after which the status is checked only at the end.").count(ui, "Status check until trial", &mut h.max_check, 1..=100_000);
    f.help("Accuracy from which flow changes are damped. 0 for no damping.").number(ui, "Damping below", &mut h.damp_limit, "", NOT_NEGATIVE);
    if !h.extra.is_empty() {
        note(ui, format!("The file has {} more lines in [OPTIONS]. They are kept as they are.", h.extra.len()));
    }
}

fn demand(ui: &mut Ui, s: &mut State, f: &mut Form, h: &mut HydraulicOptions) {
    let unit = h.pressure_unit().label();
    section(ui, "Demand model");
    f.choice(ui, "Demand model", &mut h.demand_model, DemandModel::ALL.iter().copied(), |k| k.display_name().into());
    if h.demand_model == DemandModel::Dda {
        note(ui, "Every junction gets its full demand, whatever the pressure. Low or negative pressures show where the network is too weak.");
    } else {
        note(ui, "The delivered demand falls with the pressure, from the full demand at the required pressure to nothing at the minimum pressure.");
        f.number(ui, "Minimum pressure", &mut h.minimum_pressure, unit, NOT_NEGATIVE);
        f.number(ui, "Required pressure", &mut h.required_pressure, unit, NOT_NEGATIVE);
        f.help("Delivered part = ((pressure - minimum) / (required - minimum)) ^ exponent.")
            .number(ui, "Exponent", &mut h.pressure_exponent, "", POSITIVE);
    }
    section(ui, "All demands");
    f.help("Applies to each demand without a pattern of its own.").reference(ui, s, "Default pattern", &mut h.default_pattern, Item::Pattern, "None, constant");
    f.help("Multiplies every demand, for example to look at future growth.").number(ui, "Demand multiplier", &mut h.demand_multiplier, "", POSITIVE);
}

fn quality(ui: &mut Ui, f: &mut Form, m: &EpanetModel, p: &mut Parts) {
    let q = &mut p.quality;
    section(ui, "Analysis");
    f.choice(ui, "Compute", &mut q.analysis, QualityAnalysis::ALL.iter().copied(), |k| match k {
        QualityAnalysis::None => "No water quality".into(),
        QualityAnalysis::Chemical => "A chemical".into(),
        QualityAnalysis::Age => "Water age".into(),
        QualityAnalysis::Trace => "Share of water from a node".into(),
    });
    match q.analysis {
        QualityAnalysis::None => return,
        QualityAnalysis::Chemical => {
            f.checked(ui, "Name", &mut q.chemical_name, "", |t| match t.trim() {
                "" => Err("Enter a name".into()),
                t if t.contains(char::is_whitespace) => Err("Cannot contain spaces".into()),
                t => Ok(t.into()),
            });
            f.choice(ui, "Unit", &mut q.chemical_units, ["mg/L", "ug/L"].map(String::from), |u| u.replace('u', "µ"));
        }
        QualityAnalysis::Age => {}
        QualityAnalysis::Trace => f.checked(ui, "Node", &mut q.trace_node, "ID of a node", |t| match t.trim() {
            t if m.node(t).is_some() => Ok(t.into()),
            t => Err(format!("There is no node \"{t}\"")),
        }),
    }
    let unit = q.unit().to_owned();
    f.help("Water parcels that differ by less are joined.").number(ui, "Tolerance", &mut q.tolerance, &unit, NOT_NEGATIVE);
    if p.times.duration == 0 {
        message(ui, Severity::Caution, "Water quality needs a duration above 0.");
    }
    if q.analysis != QualityAnalysis::Chemical {
        return;
    }
    f.help("Compared with chlorine in water at 20 °C. A value up to 0.0001 is taken as diffusivity.")
        .number(ui, "Relative diffusivity", &mut q.diffusivity, "", NOT_NEGATIVE);

    let r = &mut p.reactions;
    section(ui, "Reactions");
    f.help("0, 1, 2 or another order. Negative for special rate laws.").number(ui, "Order in pipes", &mut r.bulk_order, "", ANY);
    f.number(ui, "Order in tanks", &mut r.tank_order, "", ANY);
    let mut zero = r.wall_order == 0.0;
    f.choice(ui, "Order at the pipe wall", &mut zero, [true, false], |z| if *z { "0".into() } else { "1".into() });
    r.wall_order = if zero { 0.0 } else { 1.0 };
    f.help("Negative for decay, positive for growth. Applies to pipes and tanks without a value of their own.")
        .number(ui, "Bulk coefficient", &mut r.global_bulk, if r.bulk_order == 1.0 { "1/d" } else { "" }, ANY);
    let si = p.hydraulics.flow_units.is_si();
    let wall = match (zero, si) {
        (true, true) => "mg/m²/d",
        (true, false) => "mg/ft²/d",
        (false, true) => "m/d",
        (false, false) => "ft/d",
    };
    f.help("Applies to pipes without a value of their own.").number(ui, "Wall coefficient", &mut r.global_wall, wall, ANY);
    f.help("Concentration that growth or decay tends to. 0 for no limit.").number(ui, "Limiting concentration", &mut r.limiting_potential, &unit, NOT_NEGATIVE);
    f.help("Makes the wall coefficient of each pipe depend on its roughness. 0 for no effect.")
        .number(ui, "Roughness correlation", &mut r.roughness_correlation, "", ANY);
}

fn energy(ui: &mut Ui, s: &mut State, f: &mut Form, e: &mut EnergyOptions) {
    section(ui, "Pumps without own values");
    f.help("For pumps without an efficiency curve.").number(ui, "Efficiency", &mut e.global_efficiency, "%", 1.0..=100.0);
    f.help("For pumps without a price of their own, in any currency.").number(ui, "Energy price", &mut e.global_price, "/kWh", NOT_NEGATIVE);
    f.reference(ui, s, "Price pattern", &mut e.price_pattern, Item::Pattern, "None, constant");
    section(ui, "Peak power");
    f.help("Charge for the highest power during the simulation.").number(ui, "Demand charge", &mut e.demand_charge, "/kW", NOT_NEGATIVE);
}

fn report(ui: &mut Ui, f: &mut Form, r: &mut ReportOptions) {
    section(ui, "Text report of the engine");
    let mut status = r.status.to_ascii_uppercase();
    f.choice(ui, "Status changes", &mut status, ["NO", "YES", "FULL"].map(String::from), |k| match k.as_str() {
        "NO" => "Not listed".into(),
        "FULL" => "Every trial".into(),
        _ => "Each hydraulic step".into(),
    });
    if !status.eq_ignore_ascii_case(&r.status) {
        r.status = status;
    }
    f.switch(ui, "Summary of the network", &mut r.summary);
    f.switch(ui, "Energy of the pumps", &mut r.energy);
    f.help("0 for no page breaks.").count(ui, "Lines per page", &mut r.page, 0..=255);
    note(ui, "Only the text report changes, not the results.");
    if !r.extra.is_empty() {
        note(ui, format!("{} more settings of the report stay as they are in the file.", r.extra.len()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_that_the_engine_shortens_are_named() {
        let t = TimeOptions { duration: 86_400, hydraulic_step: 3600, pattern_step: 7200, report_step: 1800, ..Default::default() };
        assert_eq!(step_remarks(&t), ["The hydraulic step is longer than the report step. EPANET shortens it to 0:30."]);
        assert_eq!(step_remarks(&TimeOptions { hydraulic_step: 1800, ..t.clone() }), [""; 0]);
        let late = TimeOptions { hydraulic_step: 1800, quality_step: Some(3600), report_start: 90_000, ..t };
        assert_eq!(step_remarks(&late).len(), 2);
    }

    #[test]
    fn periods_match_the_engine() {
        let t = TimeOptions { duration: 86_400, report_step: 3600, ..Default::default() };
        assert_eq!(periods(&t), 25);
        assert_eq!(periods(&TimeOptions { report_start: 7200, ..t.clone() }), 23);
        assert_eq!(periods(&TimeOptions { statistic: ReportStatistic::Average, ..t.clone() }), 1);
        assert_eq!(periods(&TimeOptions { duration: 0, ..t }), 1);
    }

    #[test]
    fn pressure_limits_need_a_distance() {
        let mut p = Parts::of(&EpanetModel::default());
        p.hydraulics.demand_model = DemandModel::Pda;
        (p.hydraulics.minimum_pressure, p.hydraulics.required_pressure) = (5.0, 5.05);
        assert_eq!(p.problems().len(), 1);
        p.hydraulics.required_pressure = 5.1;
        assert!(p.problems().is_empty());
    }
}
