//! Input questions and design checks of a lift station.

use super::hydraulics::{can_be_well, levels, well_volume};
use super::*;
use crate::epanet::model::validate_id;
use crate::swmm::model::{RoutingModel, StorageShape, SwmmElementKind, SwmmModel};
use crate::util::fmt_trim;

string_enum! {
    pub enum Severity { Info = "Info", Warning = "Warning", Error = "Error" }
}

/// One line of a check list. `source` names the rule behind a limit; `None` for checks that
/// follow from the entered data alone.
#[derive(Debug, Clone, PartialEq)]
pub struct Finding {
    pub severity: Severity,
    pub message: String,
    pub source: Option<Source>,
}

impl Finding {
    pub(super) fn new(severity: Severity, message: impl Into<String>) -> Self {
        Self { severity, message: message.into(), source: None }
    }
}

/// A value only the engineer can give.
#[derive(Debug, Clone, PartialEq)]
pub struct MissingInput {
    /// Field name as stored in the project file, to focus the right form field.
    pub field: &'static str,
    pub question: String,
    pub unit: &'static str,
    /// The station can neither be computed nor built without it.
    pub required: bool,
}

/// Longest station name; leaves room for the prefixes of the derived SWMM names.
pub(super) const MAX_STATION_ID: usize = 40;

pub fn missing_inputs(spec: &LiftStationSpec, m: &SwmmModel) -> Vec<MissingInput> {
    let mut out: Vec<MissingInput> = Vec::new();
    let mut ask = |required, field, unit, question: &str| out.push(MissingInput { field, question: question.into(), unit, required });

    if let Err(e) = validate_id(&spec.station_id, MAX_STATION_ID) {
        ask(true, "stationID", "", &format!("Name the station: {e}"));
    }
    match m.node(&spec.wet_well_node) {
        None => ask(true, "wetWellNodeID", "", "Choose the node that becomes the wet well"),
        Some(n) if !can_be_well(n.kind) => ask(true, "wetWellNodeID", "", "An outfall cannot be a wet well; choose a manhole or storage unit"),
        Some(_) => {}
    }
    match spec.discharge_node.as_deref().and_then(|d| m.node(d)) {
        None => ask(true, "dischargeNodeID", "", "Choose the node the force main discharges to"),
        Some(n) if n.id == spec.wet_well_node => ask(true, "dischargeNodeID", "", "The force main must discharge to another node than the wet well"),
        Some(_) => {}
    }
    if spec.design_flow().is_none() {
        ask(true, "designFlowLPS", "L/s", "Enter the design peak flow, or the average flow and a peaking factor");
    }
    for (value, field, unit, question) in [
        (spec.length_m, "forceMainLengthMeters", "m", "Enter the length of the force main"),
        (spec.diameter_m, "forceMainDiameterMeters", "m", "Enter the internal diameter of the force main"),
        (
            spec.roughness,
            "forceMainRoughness",
            if m.options.force_main == ForceMainEquation::HazenWilliams { "" } else { "mm" },
            if m.options.force_main == ForceMainEquation::HazenWilliams {
                "Enter the Hazen-Williams C of the force main"
            } else {
                "Enter the roughness height of the force main"
            },
        ),
        (spec.start_depth_m, "startDepthMeters", "m", "Enter the water depth at which the lead pump starts"),
        (spec.stop_depth_m, "stopDepthMeters", "m", "Enter the water depth at which the pumps stop"),
    ] {
        if positive(value).is_none() {
            ask(true, field, unit, question);
        }
    }
    if spec.minor_k.filter(|k| *k >= 0.0 && k.is_finite()).is_none() {
        ask(true, "minorLossK", "", "Enter the sum of the loss coefficients of valves, bends and fittings (0 if none)");
    }
    if positive(spec.start_depth_m).is_some() && positive(spec.stop_depth_m).is_some() && spec.levels().is_none() {
        ask(true, "startDepthMeters", "m", "The start level must be above the stop level");
    }
    match &spec.pump_curve {
        None => ask(true, "pumpCurve", "L/s, m", "Enter the head-flow curve of the pump"),
        Some(c) => c.problems().iter().for_each(|p| ask(true, "pumpCurve", "L/s, m", p)),
    }
    match (spec.duty_pumps, spec.installed_pumps) {
        (None | Some(0), _) => ask(true, "dutyPumpCount", "", "Enter how many pumps run together at peak flow"),
        (Some(d), _) if d > MAX_PUMPS => ask(true, "dutyPumpCount", "", &format!("At most {MAX_PUMPS} duty pumps can be modelled")),
        (Some(d), Some(n)) if n < d => ask(true, "numberOfPumps", "", "The number of installed pumps must include all duty pumps"),
        (Some(_), None) => ask(false, "numberOfPumps", "", "Enter the number of installed pumps, standby included"),
        _ => {}
    }
    if spec.plan_area().is_none() && m.storage(&spec.wet_well_node).is_none() {
        ask(true, "wetWellPlanAreaM2", "m²", "Enter the plan area or the active volume of the wet well");
    }
    for (missing, field, unit, question) in [
        (positive(spec.average_flow_lps).is_none(), "averageFlowLPS", "L/s", "Enter the average flow to check fill time and retention"),
        (positive(spec.max_starts_per_hour).is_none(), "maxStartsPerHour", "1/h", "Enter the starts per hour the motor allows"),
        (positive(spec.min_submergence_m).is_none(), "minimumSubmergenceMeters", "m", "Enter the least submergence of the pump inlet"),
    ] {
        if missing {
            ask(false, field, unit, question);
        }
    }
    out
}

/// Row of the input list for display and export.
#[derive(Debug, Clone, PartialEq)]
pub struct InputRow {
    pub parameter: &'static str,
    pub value: String,
    pub unit: &'static str,
    pub origin: String,
}

/// Inputs in force with their origin, limits included.
pub fn input_table(spec: &LiftStationSpec, m: &SwmmModel) -> Vec<InputRow> {
    let mut rows = Vec::new();
    let mut row = |parameter, value: String, unit, origin: &str| rows.push(InputRow { parameter, value, unit, origin: origin.into() });
    let num = |v: f64| fmt_trim(v, 4);
    let entered = Source::Engineer(String::new()).to_string();
    match (positive(spec.design_flow_lps), spec.design_flow()) {
        (Some(q), _) => row("Design flow", num(q), "L/s", &entered),
        (None, Some(q)) => row("Design flow", num(q), "L/s", "Average flow × peaking factor"),
        _ => {}
    }
    let hw = m.options.force_main == ForceMainEquation::HazenWilliams;
    for (name, value, unit) in [
        ("Average flow", spec.average_flow_lps, "L/s"),
        ("Peaking factor", spec.peaking_factor, ""),
        ("Force main length", spec.length_m, "m"),
        ("Force main internal diameter", spec.diameter_m.map(|d| d * 1000.0), "mm"),
        (if hw { "Hazen-Williams C" } else { "Roughness height" }, spec.roughness, if hw { "" } else { "mm" }),
        ("Minor loss coefficient", spec.minor_k, ""),
        ("Installed pumps", spec.installed_pumps.map(f64::from), ""),
        ("Duty pumps", spec.duty_pumps.map(f64::from), ""),
        ("Wet well plan area", spec.plan_area_m2, "m²"),
        ("Wet well active volume", spec.active_volume_m3, "m³"),
        ("Start depth", spec.start_depth_m, "m"),
        ("Stop depth", spec.stop_depth_m, "m"),
        ("Step between start levels", spec.lag_step_m, "m"),
        ("Minimum submergence", spec.min_submergence_m, "m"),
        ("Allowed starts per hour", spec.max_starts_per_hour, "1/h"),
        ("Motor efficiency", spec.motor_efficiency_pct, "%"),
        ("Motor reserve", spec.motor_margin_pct, "%"),
        ("Motor rating", spec.motor_rated_kw, "kW"),
    ] {
        if let Some(v) = value {
            row(name, num(v), unit, &entered);
        }
    }
    if let Some(z) = levels(spec, m) {
        let from = |own: Option<f64>| if own.is_some() { entered.as_str() } else { "Invert of the node" };
        row("Wet well bottom level", num(z.bottom), "m", from(spec.bottom_level));
        row("Discharge level", num(z.discharge), "m", from(spec.discharge_level));
    }
    if let Some(c) = &spec.pump_curve {
        let points = c.sorted().iter().map(|p| format!("{} / {}", num(p.flow_lps), num(p.head_m))).collect::<Vec<_>>().join("; ");
        row("Pump curve", points, "L/s / m", if c.assumed { "Assumed from a duty point" } else { &entered });
    }
    for c in LIMITS {
        let r = spec.limit(&m.settings.design, c);
        row(c.display_name(), r.value.map_or_else(|| "not set".into(), num), c.unit(), &r.source.to_string());
    }
    rows
}

const LIMITS: [Criterion; 6] = [
    Criterion::MinForceMainVelocity,
    Criterion::MaxForceMainVelocity,
    Criterion::MinForceMainDiameter,
    Criterion::MinPumps,
    Criterion::StandbyPumps,
    Criterion::WetWellFillTime,
];

/// Checks a specification against the model and the design settings. Sorted by severity.
pub fn audit(spec: &LiftStationSpec, m: &SwmmModel) -> Vec<Finding> {
    use Severity::{Error, Info, Warning};
    let mut out: Vec<Finding> = missing_inputs(spec, m)
        .into_iter()
        .map(|q| Finding::new(if q.required { Error } else { Warning }, q.question))
        .collect();
    let mut add = |severity, message: String, source: Option<Source>| out.push(Finding { severity, message, source });
    let limit = |c| spec.limit(&m.settings.design, c);

    for c in LIMITS {
        let r = limit(c);
        if r.value.is_none() {
            let text = format!("{}: the design standard gives no value; enter one in the design settings", c.display_name());
            add(Warning, text, Some(r.source));
        }
    }
    let rule = |c| {
        let r = limit(c);
        r.value.map(|v| (v, Some(r.source)))
    };
    if let (Some(d), Some((least, src))) = (positive(spec.diameter_m), rule(Criterion::MinForceMainDiameter))
        && d * 1000.0 < least - 1e-6
    {
        add(Error, format!("The force main has {:.0} mm, the least diameter is {least:.0} mm", d * 1000.0), src);
    }
    if let Some(n) = spec.installed_pumps {
        if let Some((least, src)) = rule(Criterion::MinPumps).filter(|r| f64::from(n) < r.0) {
            add(Error, format!("{n} pump(s) installed, at least {least:.0} are required"), src);
        }
        let standby = n.saturating_sub(spec.duty_pumps.unwrap_or(n));
        if let Some((least, src)) = rule(Criterion::StandbyPumps).filter(|r| f64::from(standby) < r.0) {
            add(Error, format!("{standby} standby pump(s), at least {least:.0} are required"), src);
        }
    }

    if let Some((stop, start)) = spec.levels() {
        if let Some(s) = positive(spec.min_submergence_m).filter(|s| stop < *s) {
            add(Error, format!("The pumps stop at {stop:.2} m depth, below the submergence of {s:.2} m; raise the stop level"), None);
        }
        if let (Some(v), Some(a)) = (positive(spec.active_volume_m3), positive(spec.plan_area_m2))
            && (a * (start - stop) - v).abs() > 0.01 * v
        {
            let text = format!(
                "The entered active volume of {v:.2} m³ does not match plan area × (start − stop) = {:.2} m³; the plan area is used",
                a * (start - stop)
            );
            add(Warning, text, None);
        }
        if let (Some(z), Some(top)) = (levels(spec, m), spec.start_depths().and_then(|d| d.last().copied())) {
            let k = m.options.flow_units.meters_per_length();
            let well = m.node(&spec.wet_well_node);
            if let Some(rim) = well.and_then(|w| w.rim()).map(|r| r * k).filter(|r| z.bottom + top >= *r) {
                add(Error, format!("The highest start level {:.2} m is not below the wet well rim {rim:.2} m", z.bottom + top), None);
            }
            let inlet = m
                .conduits
                .iter()
                .filter(|c| c.to == spec.wet_well_node)
                .filter_map(|c| Some((m.conduit_inverts(c)?.1 * k, c.id.as_str())))
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((level, id)) = inlet.filter(|i| z.bottom + top > i.0 + 1e-6) {
                let text = format!(
                    "The highest start level {:.2} m lies above the inlet of sewer {id} at {level:.2} m; water backs up into the sewer",
                    z.bottom + top
                );
                add(Warning, text, None);
            }
        }
    }
    if spec.lift_reference == LiftReference::DesignGround {
        add(Warning, "The static lift is taken from ground levels; use the water levels for the final design".into(), None);
    }
    if spec.pump_curve.as_ref().is_some_and(|c| c.assumed) {
        add(Warning, "The pump curve is an assumption from the duty point; enter the curve of the selected pump".into(), None);
    }
    if let Some(h) = evaluate(spec, m) {
        hydraulic_checks(spec, &h, &rule, &mut add);
        if h.stages.is_empty() && well_volume(spec, m, 0.0, spec.start_depth_m.unwrap_or(0.0)).is_none() {
            add(Warning, "The volume of the storage unit cannot be computed; enter the plan area to check the pump starts".into(), None);
        }
    }
    if out.is_empty() {
        out.push(Finding::new(Info, "All checks passed"));
    }
    out.sort_by_key(|f| std::cmp::Reverse(f.severity));
    out
}

fn hydraulic_checks(
    spec: &LiftStationSpec,
    h: &Hydraulics,
    rule: &dyn Fn(Criterion) -> Option<(f64, Option<Source>)>,
    add: &mut dyn FnMut(Severity, String, Option<Source>),
) {
    use Severity::{Error, Info, Warning};
    if h.static_lift_min_m <= 0.0 {
        add(Warning, "The discharge lies below the start level: water can flow by gravity or siphon; check whether pumps are needed".into(), None);
    }
    match h.duty {
        Ok(p) if p.flow_lps < h.design_flow_lps * (1.0 - 1e-6) => add(
            Error,
            format!(
                "The duty pumps deliver {:.1} L/s, less than the design flow of {:.1} L/s; {:.1} m head are needed at that flow",
                p.flow_lps, h.design_flow_lps, h.required_head_m
            ),
            None,
        ),
        Ok(_) => {}
        Err(NoDuty::TooLittleHead { pump_head_m, needed_m }) => {
            add(Error, format!("The pump reaches {pump_head_m:.1} m head but {needed_m:.1} m are needed; choose a stronger pump"), None);
        }
        Err(NoDuty::BeyondCurve { last_flow_lps }) => add(
            Error,
            format!("The pumps run beyond the end of their curve ({last_flow_lps:.1} L/s): overload and cavitation are possible; choose a smaller pump or enter more of the curve"),
            None,
        ),
    }
    if let (Ok(p), Some((least, src))) = (h.duty, rule(Criterion::MinForceMainVelocity)) {
        if p.velocity < least {
            add(Error, format!("Velocity {:.2} m/s in the force main is below {least:.2} m/s: solids settle; use a smaller diameter", p.velocity), src);
        } else if let Some(lead) = h.lead.ok().filter(|l| l.velocity < least) {
            add(Info, format!("With one pump running the velocity is {:.2} m/s, below {least:.2} m/s", lead.velocity), src);
        }
    }
    if let (Some(p), Some((most, src))) = (h.duty_high.ok().or(h.duty.ok()), rule(Criterion::MaxForceMainVelocity))
        && p.velocity > most
    {
        add(Error, format!("Velocity {:.2} m/s in the force main is above {most:.2} m/s; use a larger diameter", p.velocity), src);
    }

    let curve = spec.pump_curve.as_ref();
    let points = [h.duty, h.duty_high, h.lead, h.lead_high].map(Result::ok).into_iter().flatten().map(|p| p.flow_per_pump_lps);
    let (low, high) = points.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), q| (a.min(q), b.max(q)));
    match curve.map(|c| (c.min_flow_lps, c.max_flow_lps)) {
        Some((None, None)) => add(Info, "Enter the flow range the pump maker allows to check the duty points".into(), None),
        Some((least, most)) if low <= high => {
            if let Some(q) = least.filter(|q| low < *q) {
                add(Error, format!("A pump works at {low:.1} L/s, below its allowed minimum of {q:.1} L/s"), None);
            }
            if let Some(q) = most.filter(|q| high > *q) {
                add(Error, format!("A pump works at {high:.1} L/s, above its allowed maximum of {q:.1} L/s"), None);
            }
        }
        _ => {}
    }

    if let Some(c) = h.cycle {
        if let Some(most) = positive(spec.max_starts_per_hour).filter(|s| c.starts_per_hour > s * (1.0 + 1e-9)) {
            let need = h.lead.ok().and_then(|p| required_active_volume(p.flow_lps, most));
            let hint = match need {
                Some(v) if h.stages.len() == 1 && !spec.pumps_alternate => format!("; {v:.1} m³ active volume are needed"),
                _ => "; enlarge the active volume".into(),
            };
            add(
                Error,
                format!("Up to {:.1} starts per hour at {:.1} L/s inflow, the motor allows {most:.1}{hint}", c.starts_per_hour, c.worst_inflow_lps),
                None,
            );
        }
        if let (Some(t), Some((most, src))) = (c.fill_time_min, rule(Criterion::WetWellFillTime))
            && t > most
        {
            add(Warning, format!("At average flow the wet well fills in {t:.0} min, longer than {most:.0} min: odour and corrosion"), src);
        }
    }

    match h.power {
        Some(p) => {
            if let (Some(rated), needed) = (positive(spec.motor_rated_kw), p.motor_kw.unwrap_or(p.shaft_kw))
                && rated < needed
            {
                add(Error, format!("The motor has {rated:.1} kW but {needed:.1} kW are needed"), None);
            }
        }
        None if spec.efficiency.is_empty() => add(Info, "Enter the efficiency curve of the pump to compute power and energy".into(), None),
        None => add(Warning, "The efficiency curve does not cover the duty points; power and energy are not computed".into(), None),
    }
    if let Some(n) = h.npsh.filter(|n| n.available_m < n.required_m) {
        add(
            Error,
            format!("NPSH available {:.1} m is below the required {:.1} m: the pump cavitates; lower the pump or raise the stop level", n.available_m, n.required_m),
            None,
        );
    }
    match (&h.surge, &spec.surge) {
        (Some(s), Some(input)) => {
            if let Some(limit) = positive(input.pressure_rating_m).filter(|l| s.max_head_m > *l) {
                add(Warning, format!("Surge screening: up to {:.0} m pressure head after a power failure, the pipe allows {limit:.0} m; analyse the transient", s.max_head_m), None);
            }
            // Full vacuum is about -10 m; below that the water column separates.
            if s.min_head_m < -10.0 {
                add(Warning, "Surge screening: the pressure can fall to vacuum and the water column separate; analyse the transient".into(), None);
            }
            add(Info, format!("Surge screening: ±{:.0} m at the pumps; high points of the route are not considered", s.rise_m), None);
        }
        _ => add(Info, "Enter the wave speed of the pipe for a surge screening".into(), None),
    }
}

/// Checks a station of the model: its design and whether the SWMM objects still match it.
pub fn review(record: &LiftStationRecord, m: &SwmmModel) -> Vec<Finding> {
    let spec = &record.spec;
    let mut out = audit(spec, m);
    let mut add = |s, text: String| out.push(Finding::new(s, text));
    let k = m.options.flow_units.meters_per_length();
    let lps = |q: f64| m.options.flow_units.flow_unit().to_lps(q);

    let mut lost: Vec<&str> = Vec::new();
    for id in [&record.storage_node, &record.manifold_node] {
        if m.node(id).is_none() {
            lost.push(id);
        }
    }
    lost.extend(record.pumps().chain([record.force_main.as_str()]).filter(|id| m.link(id).is_none()));
    if !lost.is_empty() {
        add(Severity::Error, format!("Missing in the model: {}. Apply the station again", lost.join(", ")));
    }
    if m.options.routing != RoutingModel::DynamicWave {
        add(Severity::Error, "Set the flow routing to dynamic wave; the other methods cannot compute a force main".into());
    }

    let mut pairs: Vec<(&str, f64, Option<f64>, &str)> = Vec::new();
    if let Some(c) = m.conduit(&record.force_main) {
        let geom = c.section.geom;
        let roughness = match m.options.force_main {
            ForceMainEquation::DarcyWeisbach if !m.is_si() => geom[1] * 25.4,
            _ => geom[1],
        };
        pairs.push(("force main length", c.length * k, spec.length_m, "m"));
        pairs.push(("force main diameter", geom[0] * k, spec.diameter_m, "m"));
        pairs.push(("force main roughness", roughness, spec.roughness, ""));
        pairs.push(("minor loss coefficient", c.losses.entry + c.losses.exit + c.losses.average, spec.minor_k, ""));
    }
    let depths = spec.start_depths().unwrap_or_default();
    for (p, start) in record.pumps().filter_map(|id| m.pumps.iter().find(|p| p.id == id)).zip(depths) {
        pairs.push(("pump start depth", p.startup_depth * k, Some(start), "m"));
        pairs.push(("pump stop depth", p.shutoff_depth * k, spec.stop_depth_m, "m"));
    }
    if let Some(s) = m.storage(&record.storage_node) {
        pairs.push(("wet well bottom", s.invert * k, spec.bottom_level, "m"));
        if let StorageShape::Functional { a, b, c } = s.shape
            && (a == 0.0 || b == 0.0)
        {
            // With b = 0 the term a·d^b is a constant area as well.
            pairs.push(("wet well plan area", (if b == 0.0 { a + c } else { c }) * k * k, spec.plan_area(), "m²"));
        }
    }
    for (what, model, design, unit) in pairs {
        if let Some(d) = design.filter(|d| (model - d).abs() > 0.005 * d.abs().max(0.02)) {
            let text = format!("The {what} is {} {unit} in the model and {} {unit} in the design", fmt_trim(model, 3), fmt_trim(d, 3));
            add(Severity::Warning, text.replace("  ", " "));
        }
    }
    if let (Some(c), Some(design)) = (m.curve(&record.curve), &spec.pump_curve) {
        let mut points: Vec<(f64, f64)> = c.points.iter().map(|p| (lps(p.y), p.x * k)).collect();
        points.sort_by(|a, b| a.0.total_cmp(&b.0));
        let design = design.sorted();
        let near = |a: f64, b: f64| (a - b).abs() <= 0.005 * b.abs().max(0.1);
        if points.len() != design.len() || points.iter().zip(&design).any(|(p, d)| !near(p.0, d.flow_lps) || !near(p.1, d.head_m)) {
            add(Severity::Warning, format!("Pump curve {} in the model differs from the design", record.curve));
        }
    }
    let gravity: Vec<&str> =
        m.links().filter(|l| l.from == record.storage_node && l.kind != SwmmElementKind::Pump).map(|l| l.id).collect();
    if !gravity.is_empty() {
        add(Severity::Warning, format!("{} also drains the wet well past the pumps; delete it if the station replaces it", gravity.join(", ")));
    }
    if out.len() > 1 {
        out.retain(|f| f.message != "All checks passed");
    }
    out.sort_by_key(|f| std::cmp::Reverse(f.severity));
    out
}
