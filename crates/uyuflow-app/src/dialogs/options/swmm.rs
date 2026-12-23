use egui::{Align2, Ui};
use openbridge_egui::{Severity, message, section, tabs};
use uyuflow_core::epanet::inp::format_time;
use uyuflow_core::swmm::model::*;
use uyuflow_core::util::{fmt_num, parse_num};

use super::unit_change;
use crate::dialogs::dates::{Date, hms, seconds, shown_date, shown_time, typed_clock, typed_date};
use crate::fields;
use crate::properties::form::{Form, NOT_NEGATIVE, PERCENT, POSITIVE, note, typed_time};

#[derive(Clone, Copy, PartialEq, Default)]
pub enum Tab {
    #[default]
    Times,
    Model,
    Dynamic,
    Processes,
}

fn extra<'a>(o: &'a SwmmOptions, key: &str) -> Option<&'a str> {
    o.extra.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.as_str())
}

/// `None` leaves the setting to the engine.
fn set_extra(o: &mut SwmmOptions, key: &str, value: Option<String>) {
    let at = o.extra.iter().position(|(k, _)| k.eq_ignore_ascii_case(key));
    match (at, value) {
        (Some(i), Some(v)) => o.extra[i].1 = v,
        (Some(i), None) => _ = o.extra.remove(i),
        (None, Some(v)) => o.extra.push((key.into(), v)),
        (None, None) => {}
    }
}

/// Seconds of a step written as `H:MM:SS` or as a number of seconds.
pub fn step_seconds(text: &str) -> Option<f64> {
    seconds(text).map(|s| s as f64).or_else(|| parse_num(text))
}

/// Seconds since 1970 for a date and time of the file.
fn moment(date: &str, time: &str) -> Option<i64> {
    Some(Date::from_file(date)?.number() * 86_400 + if time.trim().is_empty() { 0 } else { seconds(time)? })
}

/// Simulated time in seconds.
pub fn duration(o: &SwmmOptions) -> Option<i64> {
    Some(moment(&o.end_date, &o.end_time)? - moment(&o.start_date, &o.start_time)?)
}

/// Routing switched off or an experimental solver, which the model keeps as text.
fn other_routing(o: &SwmmOptions) -> Option<&str> {
    extra(o, "FLOW_ROUTING").or_else(|| extra(o, "ROUTING_MODEL"))
}

/// What the engine refuses.
pub fn problems(o: &SwmmOptions) -> Vec<String> {
    let mut out = Vec::new();
    match duration(o) {
        None => out.push("The start or the end is not a date and time.".into()),
        Some(d) if d <= 0 => out.push("The end has to be after the start.".into()),
        _ => {}
    }
    if let (Some(report), Some(end)) = (moment(&o.report_start_date, &o.report_start_time), moment(&o.end_date, &o.end_time))
        && report >= end
    {
        out.push("The results have to start before the end.".into());
    }
    if let (Some(report), Some(routing)) = (step_seconds(&o.report_step), step_seconds(&o.routing_step))
        && report < routing
    {
        out.push("The report step has to be at least as long as the routing step.".into());
    }
    out
}

/// How the engine corrects steps that do not fit together.
pub fn step_remarks(m: &SwmmModel, o: &SwmmOptions) -> Vec<String> {
    let mut out = Vec::new();
    let Some(mut wet) = step_seconds(&o.wet_step) else { return out };
    let gage = m.rain_gages.iter().filter_map(|g| seconds(&g.interval).map(|i| (i as f64, &g.id))).min_by(|a, b| a.0.total_cmp(&b.0));
    if let Some((interval, id)) = gage && interval > 0.0 && wet > interval {
        out.push(format!("Rain gage {id} has values every {}. SWMM shortens the wet step to that.", format_time(interval as i64)));
        wet = interval;
    }
    if step_seconds(&o.dry_step).is_some_and(|dry| dry < wet) {
        out.push(format!("The dry step is shorter than the wet step. SWMM extends it to {}.", format_time(wet as i64)));
    }
    if step_seconds(&o.routing_step).is_some_and(|r| r > wet) {
        out.push(format!("The routing step is longer than the wet step. SWMM shortens it to {} s.", fmt_num(wet)));
    }
    out
}

/// Writes the options and what depends on them.
pub fn apply(m: &mut SwmmModel, o: SwmmOptions) {
    if m.options.link_offsets != o.link_offsets {
        convert_offsets(m, o.link_offsets);
    }
    if m.options.infiltration.parameters() != o.infiltration.parameters() {
        let si = o.flow_units.is_si();
        for a in m.subcatchments.iter_mut().filter(|a| a.infiltration_method.is_none()) {
            a.infiltration = o.infiltration.defaults(si);
        }
    }
    if m.options.flow_units.is_si() != o.flow_units.is_si() {
        // The defaults of new elements are numbers in the units of the project as well.
        let SwmmDefaults { prefixes, id_increment, auto_length, .. } = std::mem::take(&mut m.defaults);
        m.defaults = SwmmDefaults { prefixes, id_increment, auto_length, ..SwmmDefaults::for_units(o.flow_units.is_si()) };
    }
    m.options = o;
}

/// Heights above the invert to elevations, or back, so that the network stays the same.
fn convert_offsets(m: &mut SwmmModel, to: LinkOffsets) {
    let inverts: std::collections::HashMap<String, f64> = m.nodes().map(|n| (n.id.to_ascii_uppercase(), n.invert)).collect();
    let convert = |v: &mut Option<f64>, node: &str| {
        if let (Some(x), Some(invert)) = (v.as_mut(), inverts.get(&node.to_ascii_uppercase())) {
            let new = if to == LinkOffsets::Elevation { *x + invert } else { (*x - invert).max(0.0) };
            // Without the noise of the subtraction.
            *x = (new * 1e6).round() / 1e6;
        }
    };
    for c in &mut m.conduits {
        convert(&mut c.in_offset, &c.from);
        convert(&mut c.out_offset, &c.to);
    }
    m.orifices.iter_mut().for_each(|x| convert(&mut x.offset, &x.from));
    m.weirs.iter_mut().for_each(|x| convert(&mut x.crest_offset, &x.from));
    m.outlets.iter_mut().for_each(|x| convert(&mut x.offset, &x.from));
}

pub fn show(ui: &mut Ui, m: &SwmmModel, o: &mut SwmmOptions, tab: &mut Tab) {
    let list = [
        (Tab::Times, None, "Times"),
        (Tab::Model, None, "Model"),
        (Tab::Dynamic, None, "Dynamic wave"),
        (Tab::Processes, None, "Processes"),
    ];
    tabs(ui, tab, &list);
    ui.add_space(4.0);
    let mut f = Form::default();
    match tab {
        Tab::Times => times(ui, &mut f, m, o),
        Tab::Model => model(ui, &mut f, m, o),
        Tab::Dynamic => dynamic(ui, &mut f, o),
        Tab::Processes => processes(ui, &mut f, o),
    }
}

/// A date and a time of day in one row.
fn moment_row(ui: &mut Ui, f: &mut Form, label: &str, date: &mut String, time: &mut String) {
    f.row(ui, label, |ui| {
        let mut changed = false;
        let width = ui.available_width() * 0.5;
        ui.scope(|ui| {
            ui.set_max_width(width);
            if let Some(d) = fields::parsed(ui, (label, "date"), &shown_date(date), "year-month-day", "", Align2::LEFT_CENTER, typed_date) {
                let new = d.to_file();
                changed = new != *date;
                *date = new;
            }
        });
        fields::name_next(ui, &format!("{label}, time of day"));
        if let Some(t) = fields::parsed(ui, (label, "time"), &shown_time(time), "0:00", "h:mm", Align2::RIGHT_CENTER, typed_clock) {
            let new = hms(t);
            changed |= new != *time;
            *time = new;
        }
        changed
    });
}

fn step(ui: &mut Ui, f: &mut Form, label: &str, v: &mut String) {
    let parse = |t: &str| match typed_time(t)? {
        0 => Err("Must be greater than 0".to_owned()),
        s => Ok(s),
    };
    f.row(ui, label, |ui| match fields::parsed(ui, label, &shown_time(v), "", "h:mm", Align2::RIGHT_CENTER, parse) {
        Some(s) if seconds(v) != Some(s) => {
            *v = hms(s);
            true
        }
        _ => false,
    });
}

fn times(ui: &mut Ui, f: &mut Form, m: &SwmmModel, o: &mut SwmmOptions) {
    section(ui, "Simulation");
    moment_row(ui, f, "Start", &mut o.start_date, &mut o.start_time);
    moment_row(ui, f, "End", &mut o.end_date, &mut o.end_time);
    moment_row(ui, f, "Results from", &mut o.report_start_date, &mut o.report_start_time);
    if let (Some(d), Some(step)) = (duration(o).filter(|d| *d > 0), seconds(&o.report_step).filter(|s| *s > 0)) {
        let begin = moment(&o.report_start_date, &o.report_start_time).max(moment(&o.start_date, &o.start_time));
        let reported = moment(&o.end_date, &o.end_time).zip(begin).map_or(d, |(e, b)| e - b);
        note(ui, format!("The simulation covers {} h and gives results for {} periods.", format_time(d), reported.max(0) / step));
    }

    section(ui, "Steps");
    f.help("Interval of the results.");
    step(ui, f, "Report step", &mut o.report_step);
    f.help("Runoff while it rains or water stands on the surface.");
    step(ui, f, "Runoff step, wet", &mut o.wet_step);
    f.help("Runoff between rain events.");
    step(ui, f, "Runoff step, dry", &mut o.dry_step);
    let mut routing = step_seconds(&o.routing_step).unwrap_or(20.0);
    f.help("Flow in the conduits. Dynamic wave routing needs a short step, 30 s or less.").number(ui, "Routing step", &mut routing, "s", 0.01..=3600.0);
    if step_seconds(&o.routing_step) != Some(routing) {
        o.routing_step = fmt_num(routing);
    }
    let mut rule = extra(o, "RULE_STEP").and_then(seconds).filter(|s| *s > 0);
    let before = rule;
    f.help("How often control rules are checked.").optional_time(ui, "Rule step", &mut rule, "each routing step", 1);
    if rule != before {
        set_extra(o, "RULE_STEP", rule.map(hms));
    }
    for r in step_remarks(m, o) {
        message(ui, Severity::Caution, r);
    }

    section(ui, "Before the start");
    extra_number(ui, f, o, "Dry days before", "DRY_DAYS", "0", "d", NOT_NEGATIVE, "Lets pollutants build up on the surface.");
}

#[expect(clippy::too_many_arguments, reason = "one row of a form")]
fn extra_number(
    ui: &mut Ui, f: &mut Form, o: &mut SwmmOptions, label: &str, key: &str, default: &str, unit: &str,
    range: std::ops::RangeInclusive<f64>, help: &'static str,
) {
    let mut v = extra(o, key).and_then(parse_num);
    let before = v;
    f.help(help).optional(ui, label, &mut v, &format!("{default} (default)"), unit, range);
    if v != before {
        set_extra(o, key, v.map(fmt_num));
    }
}

fn extra_choice(ui: &mut Ui, f: &mut Form, o: &mut SwmmOptions, label: &str, key: &str, options: &[(&str, &str)], help: &'static str) {
    // The first option is the engine's default.
    let current = extra(o, key).unwrap_or(options[0].0);
    let mut at = options.iter().position(|(k, _)| k.eq_ignore_ascii_case(current));
    let before = at;
    f.help(help).choice(ui, label, &mut at, (0..options.len()).map(Some), |i| i.map_or("Unknown", |i| options[i].1).into());
    if at != before {
        set_extra(o, key, at.map(|i| options[i].0.to_owned()));
    }
}

fn model(ui: &mut Ui, f: &mut Form, m: &SwmmModel, o: &mut SwmmOptions) {
    section(ui, "Units");
    let old = m.options.flow_units;
    f.choice(ui, "Flow unit", &mut o.flow_units, SwmmFlowUnit::ALL.iter().copied(), |u| {
        let label = u.label();
        if label.eq_ignore_ascii_case(u.as_str()) { label.into() } else { format!("{label} ({u})") }
    });
    if o.flow_units != old {
        let system = match (old.is_si(), o.flow_units.is_si()) {
            (true, false) => Some("Lengths become feet, areas acres and rain inches."),
            (false, true) => Some("Lengths become metres, areas hectares and rain millimetres."),
            _ => None,
        };
        unit_change(ui, old.label(), o.flow_units.label(), system);
    }

    section(ui, "Runoff");
    f.choice(ui, "Infiltration", &mut o.infiltration, InfiltrationMethod::ALL.iter().copied(), |k| k.display_name().into());
    if o.infiltration.parameters() != m.options.infiltration.parameters() {
        let n = m.subcatchments.iter().filter(|a| a.infiltration_method.is_none()).count();
        if n > 0 {
            let who = if n == 1 { "One subcatchment gets".into() } else { format!("{n} subcatchments get") };
            message(ui, Severity::Caution, format!("This method needs other soil values. {who} typical ones when you apply this. Check them for your soil."));
        }
    }

    section(ui, "Flow routing");
    // `None` stands for the text that the model keeps.
    let other = other_routing(o).map(str::to_owned);
    let mut routing = if other.is_some() { None } else { Some(o.routing) };
    let before = routing;
    let options = other.is_some().then_some(None).into_iter().chain(RoutingModel::ALL.iter().copied().map(Some));
    f.choice(ui, "Routing", &mut routing, options, |k| match k {
        Some(k) => k.display_name().into(),
        None => format!("As in the file: {}", other.as_deref().unwrap_or_default()),
    });
    if let Some(k) = routing && routing != before {
        o.routing = k;
        set_extra(o, "FLOW_ROUTING", None);
        set_extra(o, "ROUTING_MODEL", None);
    }
    note(ui, match routing {
        Some(RoutingModel::DynamicWave) => "Full flow equations with backwater, pressure flow and loops.",
        Some(RoutingModel::KinematicWave) => "Flow follows the slope of each conduit. No backwater and no pressure flow.",
        Some(RoutingModel::Steady) => "Inflow passes through at once, without storage in the conduits.",
        None => "The setting of the file stays as it is.",
    });
    f.help("Floods at a manhole wait above it and flow back. Needs a ponded area at the manhole.").switch(ui, "Ponding above manholes", &mut o.allow_ponding);
    f.help("Conduits with less slope get this one. 0 for no limit.").number(ui, "Smallest slope", &mut o.min_slope, "%", 0.0..=99.0);
    f.choice(ui, "Force main formula", &mut o.force_main, ForceMainEquation::ALL.iter().copied(), |k| match k {
        ForceMainEquation::HazenWilliams => "Hazen-Williams".into(),
        ForceMainEquation::DarcyWeisbach => "Darcy-Weisbach".into(),
    });
    let mains = m.conduits.iter().filter(|c| c.section.shape == XsectShape::ForceMain).count();
    if o.force_main != m.options.force_main && mains > 0 {
        message(ui, Severity::Caution, format!("The roughness of the {mains} force mains means something else in this formula. Set new values."));
    }

    section(ui, "Ends of the links");
    f.choice(ui, "Offsets", &mut o.link_offsets, LinkOffsets::ALL.iter().copied(), |k| match k {
        LinkOffsets::Depth => "Height above the invert".into(),
        LinkOffsets::Elevation => "Elevation".into(),
    });
    if o.link_offsets != m.options.link_offsets {
        message(ui, Severity::Info, "The offsets of all links are converted when you apply this. The network stays the same.");
    }

    section(ui, "Steady periods");
    let mut skip = extra(o, "SKIP_STEADY_STATE").is_some_and(|v| v.eq_ignore_ascii_case("YES"));
    let before = skip;
    f.help("Saves time in long simulations: flows are kept while the inflow hardly changes.").switch(ui, "Skip steady periods", &mut skip);
    if skip != before {
        set_extra(o, "SKIP_STEADY_STATE", Some(if skip { "YES" } else { "NO" }.into()));
    }
    if skip {
        extra_number(ui, f, o, "System tolerance", "SYS_FLOW_TOL", "5", "%", PERCENT, "Largest difference between total inflow and outflow of a steady period.");
        extra_number(ui, f, o, "Inflow tolerance", "LAT_FLOW_TOL", "5", "%", PERCENT, "Largest change of an inflow in a steady period.");
    }
}

fn dynamic(ui: &mut Ui, f: &mut Form, o: &mut SwmmOptions) {
    if o.routing != RoutingModel::DynamicWave || other_routing(o).is_some() {
        message(ui, Severity::Info, "These settings only act with dynamic wave routing. Choose it on the tab \"Model\".");
    }
    let si = o.flow_units.is_si();
    section(ui, "Time step");
    extra_number(ui, f, o, "Safety factor", "VARIABLE_STEP", "0.75", "", 0.0..=2.0, "Shortens the routing step where the water is fast. 0 keeps the step fixed.");
    extra_number(ui, f, o, "Shortest step", "MINIMUM_STEP", "0.5", "s", NOT_NEGATIVE, "Limit for the variable step.");
    extra_number(ui, f, o, "Lengthen conduits for", "LENGTHENING_STEP", "0", "s", NOT_NEGATIVE,
        "Short conduits are computed as if they were longer, so that they are stable at this step. 0 for never.");

    section(ui, "Equations");
    extra_choice(ui, f, o, "Inertia", "INERTIAL_DAMPING", &[("PARTIAL", "Reduce near critical flow"), ("NONE", "Keep"), ("FULL", "Ignore")],
        "Less inertia makes the solution more stable.");
    extra_choice(ui, f, o, "Limit to normal flow", "NORMAL_FLOW_LIMITED",
        &[("BOTH", "By slope and Froude number"), ("SLOPE", "By slope"), ("FROUDE", "By Froude number"), ("NONE", "Never")],
        "When the flow is fast and shallow, it cannot exceed the flow at normal depth.");
    extra_choice(ui, f, o, "Full conduits", "SURCHARGE_METHOD", &[("EXTRAN", "Extran"), ("SLOT", "Slot")],
        "Extran solves the pressure at the nodes. Slot adds a narrow slot on top of the conduit and needs a shorter step.");

    section(ui, "Accuracy");
    let area = if si { "1.167" } else { "12.566" };
    extra_number(ui, f, o, "Node surface area", "MIN_SURFAREA", area, if si { "m²" } else { "ft²" }, NOT_NEGATIVE, "Smallest water surface at a node.");
    let mut trials = extra(o, "MAX_TRIALS").and_then(parse_num).filter(|v| *v > 0.0);
    let before = trials;
    f.help("Trials in each step.").optional(ui, "Highest number of trials", &mut trials, "8 (default)", "", 1.0..=1000.0);
    if trials != before {
        set_extra(o, "MAX_TRIALS", trials.map(|t| fmt_num(t.round())));
    }
    let hint = if si { "0.0015 (default)" } else { "0.005 (default)" };
    f.help("Largest difference of the water level between two trials.")
        .optional(ui, "Water level tolerance", &mut o.head_tolerance, hint, if si { "m" } else { "ft" }, POSITIVE);
    extra_number(ui, f, o, "Processor cores", "THREADS", "1", "", 1.0..=64.0, "More cores help in networks with more than about 1000 conduits.");
}

fn processes(ui: &mut Ui, f: &mut Form, o: &mut SwmmOptions) {
    section(ui, "Take part in the simulation");
    for (key, label) in [
        ("IGNORE_RAINFALL", "Rain and runoff"),
        ("IGNORE_RDII", "Rain that seeps into the sewers"),
        ("IGNORE_SNOWMELT", "Snow melt"),
        ("IGNORE_GROUNDWATER", "Groundwater"),
        ("IGNORE_ROUTING", "Flow in the conduits"),
        ("IGNORE_QUALITY", "Pollutants"),
    ] {
        let ignored = extra(o, key).is_some_and(|v| v.eq_ignore_ascii_case("YES"));
        let mut on = !ignored;
        f.switch(ui, label, &mut on);
        if on == ignored {
            set_extra(o, key, (!on).then(|| "YES".into()));
        }
    }
    note(ui, "A process only acts when the project has data for it.");
    let known = [
        "VARIABLE_STEP", "MINIMUM_STEP", "LENGTHENING_STEP", "INERTIAL_DAMPING", "NORMAL_FLOW_LIMITED", "SURCHARGE_METHOD", "MIN_SURFAREA",
        "MAX_TRIALS", "THREADS", "SKIP_STEADY_STATE", "SYS_FLOW_TOL", "LAT_FLOW_TOL", "RULE_STEP", "DRY_DAYS", "FLOW_ROUTING", "ROUTING_MODEL",
    ];
    let other: Vec<_> = o.extra.iter().filter(|(k, _)| !known.contains(&k.as_str()) && !k.starts_with("IGNORE_")).map(|(k, v)| format!("{k} {v}")).collect();
    if !other.is_empty() {
        section(ui, "Other options of the file");
        note(ui, format!("Kept as they are: {}", other.join(", ")));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options() -> SwmmOptions {
        SwmmOptions { end_date: "01/02/2026".into(), ..Default::default() }
    }

    #[test]
    fn impossible_times_are_named() {
        let mut o = options();
        assert_eq!((duration(&o), problems(&o)), (Some(30 * 3600), vec![]));
        o.end_date = "12/31/2025".into();
        assert_eq!(problems(&o).len(), 2);
        o = options();
        (o.report_step, o.routing_step) = ("00:00:10".into(), "20".into());
        assert_eq!(problems(&o).len(), 1);
    }

    #[test]
    fn steps_that_the_engine_corrects_are_named() {
        let mut m = SwmmModel::default();
        let mut o = options();
        assert_eq!(step_remarks(&m, &o), [""; 0]);
        let id = m.ensure_rain_gage();
        m.rain_gages.iter_mut().filter(|g| g.id == id).for_each(|g| g.interval = "0:01".into());
        o.dry_step = "0:00:30".into();
        o.routing_step = "90".into();
        assert_eq!(step_remarks(&m, &o).len(), 3);
    }

    #[test]
    fn offsets_keep_the_geometry() {
        let mut m = SwmmModel::sample_gravity_sewer();
        m.conduits[0].in_offset = Some(0.25);
        m.conduits[0].out_offset = None;
        let before = m.clone();
        let invert = m.node(&m.conduits[0].from).unwrap().invert;
        apply(&mut m, SwmmOptions { link_offsets: LinkOffsets::Elevation, ..before.options.clone() });
        assert_eq!((m.conduits[0].in_offset, m.conduits[0].out_offset), (Some(invert + 0.25), None));
        apply(&mut m, before.options.clone());
        assert_eq!(m, before);
    }

    #[test]
    fn defaults_follow_the_units() {
        let mut m = SwmmModel::default();
        m.defaults.prefixes.insert(SwmmElementKind::Conduit, "S".into());
        let other = if m.is_si() { SwmmFlowUnit::Cfs } else { SwmmFlowUnit::Lps };
        let options = SwmmOptions { flow_units: other, ..m.options.clone() };
        apply(&mut m, options);
        assert_eq!(m.defaults.diameter, SwmmDefaults::for_units(other.is_si()).diameter);
        assert_eq!(m.next_id(SwmmElementKind::Conduit), "S1");

        use uyuflow_core::epanet::model::{EpanetModel, HeadlossFormula};
        let mut m = EpanetModel::new_project(uyuflow_core::units::FlowUnit::Lps, HeadlossFormula::HazenWilliams);
        m.defaults.pipe_diameter = 200.0;
        let mut parts = super::super::epanet::Parts::of(&m);
        parts.hydraulics.headloss = HeadlossFormula::DarcyWeisbach;
        parts.apply(&mut m);
        assert_eq!((m.defaults.pipe_diameter, m.defaults.pipe_roughness), (200.0, 0.1));
    }

    #[test]
    fn soil_values_follow_the_method() {
        let file = "[SUBCATCHMENTS]\nA * N 1 50 100 1 0\nB * N 1 50 100 1 0\n[INFILTRATION]\nA 75 10 4 7 0 HORTON\nB 75 10 4 7 0\n";
        let mut m = uyuflow_core::swmm::inp::parse(file).model;
        assert_eq!(m.subcatchments[0].infiltration_method, Some(InfiltrationMethod::Horton));
        let kept = m.subcatchments[0].infiltration.clone();
        let options = SwmmOptions { infiltration: InfiltrationMethod::CurveNumber, ..m.options.clone() };
        apply(&mut m, options);
        assert_eq!(m.subcatchments[0].infiltration, kept);
        let typical = InfiltrationMethod::CurveNumber.defaults(m.is_si());
        assert_eq!(m.subcatchments[1].infiltration, typical);
    }

    #[test]
    fn unknown_options_are_kept() {
        let mut o = SwmmOptions { extra: vec![("TEMPDIR".into(), "x".into())], ..Default::default() };
        set_extra(&mut o, "THREADS", Some("4".into()));
        set_extra(&mut o, "threads", Some("2".into()));
        assert_eq!((extra(&o, "THREADS"), o.extra.len()), (Some("2"), 2));
        set_extra(&mut o, "THREADS", None);
        assert_eq!(o.extra, [("TEMPDIR".to_owned(), "x".to_owned())]);
    }
}
