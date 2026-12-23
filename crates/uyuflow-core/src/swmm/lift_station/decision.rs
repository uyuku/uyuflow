//! Choosing a lift station for a sewer that would become too deep: alternatives, cost and a first
//! specification. Nothing here changes the model.

use super::hydraulics::can_be_well;
use super::*;
use crate::export::boq::{Currency, UnitRates, WorkItem};
use crate::geo::crs::Crs;
use crate::swmm::model::SwmmModel;
use crate::util::fmt_trim;

/// A sewer run that needs more depth than the project allows. Depths are ground to pipe invert.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DeepReach {
    pub conduit: String,
    pub from: String,
    pub to: String,
    pub length_m: f64,
    pub diameter_m: f64,
    pub depth_from_m: f64,
    pub depth_to_m: f64,
    pub depth_limit_m: f64,
}

string_enum! {
    pub enum AlternativeKind {
        RaiseLimit = "raise-limit",
        Reroute = "reroute",
        AcceptDeepTrench = "accept-deep-trench",
        LiftStation = "lift-station",
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Alternative {
    pub kind: AlternativeKind,
    pub title: &'static str,
    pub detail: String,
}

/// The engineer's choices for a reach that is too deep. The order is no recommendation.
pub fn alternatives(r: &DeepReach) -> Vec<Alternative> {
    let deepest = r.depth_from_m.max(r.depth_to_m);
    let make = |kind, title, detail| Alternative { kind, title, detail };
    vec![
        make(
            AlternativeKind::RaiseLimit,
            "Allow a deeper trench",
            format!("Raise the depth limit from {:.1} m to at least {deepest:.1} m in the design settings", r.depth_limit_m),
        ),
        make(
            AlternativeKind::Reroute,
            "Change the route",
            format!("Lead {} along falling ground, or drain {} to another sewer", r.conduit, r.from),
        ),
        make(
            AlternativeKind::AcceptDeepTrench,
            "Accept this reach",
            format!("Keep {} at up to {deepest:.1} m depth as an exception and record the reason", r.conduit),
        ),
        make(
            AlternativeKind::LiftStation,
            "Build a lift station",
            format!("Pump from {} towards {} and start the next sewer at normal depth", r.from, r.to),
        ),
    ]
}

#[derive(Debug, Clone, PartialEq)]
pub struct CostLine {
    pub item: WorkItem,
    pub quantity: f64,
    pub rate: Option<f64>,
}

/// Construction cost of a deep gravity sewer against a lift station, at the project's own rates.
#[derive(Debug, Clone, PartialEq)]
pub struct CostComparison {
    pub currency: Currency,
    pub source: String,
    pub gravity: Vec<CostLine>,
    pub station: Vec<CostLine>,
    /// `None` while a rate or quantity of that side is missing: a partial sum would mislead.
    pub gravity_total: Option<f64>,
    pub station_total: Option<f64>,
    /// What is missing, and what the comparison leaves out.
    pub notes: Vec<String>,
}

/// Compares building costs. `cover_m` is the cover over the crown of the force main.
pub fn compare_costs(reach: &DeepReach, spec: &LiftStationSpec, model: &SwmmModel, rates: &UnitRates, cover_m: f64) -> CostComparison {
    let mut notes = Vec::new();
    let trench = |length: f64, diameter: f64, depth: f64| {
        let t = &rates.trench;
        let total = depth + t.bedding_thickness;
        let width = t.width(diameter, total);
        let bedding = width * t.bedding_thickness * length;
        let volume = width * total * length;
        let pipe = std::f64::consts::FRAC_PI_4 * diameter * diameter * length;
        let mut lines = vec![(WorkItem::Excavation, Some(total), volume)];
        if total > t.shoring_from_depth {
            lines.push((WorkItem::Shoring, Some(total), 2.0 * total * length));
        }
        lines.extend([(WorkItem::Bedding, None, bedding), (WorkItem::Backfill, None, volume - bedding - pipe)]);
        lines
    };
    let design = &model.settings.design;
    let price = |lines: Vec<(WorkItem, &str, Option<f64>, f64)>| -> Vec<CostLine> {
        lines
            .into_iter()
            .map(|(item, material, size, quantity)| CostLine { item, quantity, rate: rates.find(item, material, size) })
            .collect()
    };
    let plain = |(item, size, quantity)| (item, "", size, quantity);

    let mm = reach.diameter_m * 1000.0;
    let material = design.sewer_material(mm).map_or("", |x| x.label.as_str());
    let mut lines = vec![(WorkItem::SewerPipe, material, Some(mm.round()), reach.length_m)];
    lines.extend(trench(reach.length_m, reach.diameter_m, (reach.depth_from_m + reach.depth_to_m) / 2.0).into_iter().map(plain));
    let gravity = price(lines);

    let mut lines = Vec::new();
    let hydraulics = evaluate(spec, model);
    match (positive(spec.length_m), positive(spec.diameter_m)) {
        (Some(length), Some(d)) => {
            let mm = d * 1000.0;
            let material = spec.material.as_deref().or_else(|| design.main_material(mm).map(|x| x.label.as_str())).unwrap_or("");
            lines.push((WorkItem::ForceMain, material, Some(mm.round()), length));
            lines.extend(trench(length, d, cover_m + d).into_iter().map(plain));
        }
        _ => notes.push("Enter length and diameter of the force main".to_owned()),
    }
    match spec.installed_pumps.filter(|n| *n > 0) {
        Some(n) => {
            let kw = positive(spec.motor_rated_kw).or_else(|| hydraulics.as_ref()?.power?.motor_kw);
            lines.push((WorkItem::Pump, "", kw, f64::from(n)));
        }
        None => notes.push("Enter the number of installed pumps".into()),
    }
    let k = model.options.flow_units.meters_per_length();
    let height = model.node(&spec.wet_well_node).and_then(|n| {
        let rim = n.rim().or(n.ground.design).or(n.ground.raw)? * k;
        Some(rim - spec.bottom_level.unwrap_or(n.invert * k))
    });
    match (spec.plan_area(), height.filter(|h| *h > 0.0)) {
        (Some(area), Some(h)) => lines.push((WorkItem::WetWell, "", Some((area * h).round()), area * h)),
        _ => notes.push("Enter the plan area and the bottom level of the wet well".into()),
    }
    let station_complete = notes.is_empty();
    let station = price(lines);

    for (side, lines) in [("gravity sewer", &gravity), ("lift station", &station)] {
        let mut unpriced: Vec<&str> = lines.iter().filter(|l| l.rate.is_none()).map(|l| l.item.display_name()).collect();
        unpriced.dedup();
        if !unpriced.is_empty() {
            notes.push(format!("No unit rate for the {side}: {}. Enter it in the price list", unpriced.join(", ")));
        }
    }
    let total = |lines: &[CostLine]| lines.iter().map(|l| Some(l.rate? * l.quantity)).sum::<Option<f64>>();
    notes.push("Not included: energy, operation, spare parts, power supply, dewatering and road repair".into());
    CostComparison {
        currency: rates.currency,
        source: rates.source.clone(),
        gravity_total: total(&gravity),
        station_total: if station_complete { total(&station) } else { None },
        gravity,
        station,
        notes,
    }
}

/// Where a station is wanted, as the auto-designer or the engineer knows it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Site {
    pub node: String,
    pub discharge_node: String,
    /// Design peak inflow at the node.
    pub peak_lps: f64,
    pub average_lps: Option<f64>,
    /// Level the sewage must be lifted to, m. `None` = invert of the discharge node.
    pub discharge_level: Option<f64>,
    /// Bends of the force main in map coordinates, without its end points.
    pub route: Vec<Point2>,
    /// Laid length; `None` = measure the route on the map, which needs `crs`.
    pub length_m: Option<f64>,
}

/// One diameter of the project's list for the design flow.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PipeOption {
    pub diameter_mm: f64,
    pub velocity: f64,
    /// Friction and minor losses at the design flow; `None` without roughness and loss coefficient.
    pub losses_m: Option<f64>,
    /// Within the velocity and diameter limits in force; `None` when a limit has no value.
    pub allowed: Option<bool>,
}

/// A first specification. Everything that needs a decision is `None` in `spec` and listed in
/// `missing`.
#[derive(Debug, Clone, PartialEq)]
pub struct Suggestion {
    pub spec: LiftStationSpec,
    pub pipes: Vec<PipeOption>,
    /// Lift from the wet well node's invert to the discharge level, m.
    pub static_lift_m: Option<f64>,
    pub notes: Vec<String>,
    pub missing: Vec<MissingInput>,
}

/// Simulated flows are single precision; more than four digits would be noise.
fn rounded(v: f64) -> f64 {
    format!("{v:.3e}").parse().unwrap_or(v)
}

/// Prepares a specification for a node that needs a lift station. Values come from the site, the
/// limits in force and, where given, `template`: another station of the project whose material,
/// pump and well data are reused.
pub fn suggest(m: &SwmmModel, site: &Site, crs: Option<&Crs>, template: Option<&LiftStationSpec>) -> Suggestion {
    let k = m.options.flow_units.meters_per_length();
    let (well, out) = (m.node(&site.node), m.node(&site.discharge_node));
    let mut notes = Vec::new();
    let used: HashSet<String> = m.lift_stations.iter().map(|s| s.id().to_ascii_uppercase()).collect();
    let mut spec = LiftStationSpec {
        station_id: (1u32..).map(|n| format!("LS-{n}")).find(|id| !used.contains(id)).unwrap_or_default(),
        wet_well_node: site.node.clone(),
        discharge_node: Some(site.discharge_node.clone()).filter(|d| !d.is_empty()),
        design_flow_lps: positive(Some(site.peak_lps)).map(rounded),
        average_flow_lps: positive(site.average_lps).map(rounded),
        length_m: positive(site.length_m),
        vertices: site.route.clone(),
        discharge_level: site.discharge_level,
        ..LiftStationSpec::default()
    };
    if let Some(w) = well.filter(|w| !can_be_well(w.kind)) {
        notes.push(format!("{} is an outfall; choose the manhole upstream of it as wet well", w.id));
    }
    if let (None, Some(a), Some(b)) = (spec.length_m, well, out) {
        match crs {
            Some(crs) => {
                let path: Vec<Point2> = std::iter::once(a.pos).chain(site.route.iter().copied()).chain([b.pos]).collect();
                let length: f64 = path.windows(2).map(|w| crs.distance_m(w[0], w[1])).sum();
                spec.length_m = positive(Some((length * 10.0).round() / 10.0));
                notes.push(format!("Force main length {length:.0} m measured on the map; add rises and bends"));
            }
            None => notes.push("Set the coordinate system to measure the force main on the map, or enter its length".into()),
        }
    }
    if let Some(t) = template {
        spec.fill_from(t);
        notes.push(format!("Material, pump, well and motor data copied from {}; check that they suit this station", t.station_id));
    }

    let settings = &m.settings.design;
    let limit = |c| spec.limit(settings, c).value;
    let (min_v, max_v) = (limit(Criterion::MinForceMainVelocity), limit(Criterion::MaxForceMainVelocity));
    let (min_d, min_pumps, standby) =
        (limit(Criterion::MinForceMainDiameter), limit(Criterion::MinPumps), limit(Criterion::StandbyPumps));
    let pipes: Vec<PipeOption> = spec.design_flow_lps.map_or_else(Vec::new, |q| {
        let pipe = |mm: f64| {
            let main = ForceMain {
                length_m: spec.length_m.unwrap_or(0.0),
                diameter_m: mm / 1000.0,
                roughness: spec.roughness.unwrap_or(0.0),
                minor_k: spec.minor_k.unwrap_or(0.0),
                equation: m.options.force_main,
            };
            let velocity = main.velocity(q);
            let known = spec.length_m.is_some() && positive(spec.roughness).is_some() && spec.minor_k.is_some();
            let below = min_v.zip(min_d).map(|(v, d)| velocity >= v && mm >= d - 1e-6);
            PipeOption {
                diameter_mm: mm,
                velocity,
                losses_m: known.then(|| main.head(0.0, q)),
                // One violated limit is enough to say no, even if the other has no value.
                allowed: match (below, max_v) {
                    (Some(false), _) => Some(false),
                    (_, Some(v)) if velocity > v => Some(false),
                    (Some(true), Some(_)) => Some(true),
                    _ => None,
                },
            }
        };
        settings.water_diameters_mm.iter().copied().filter(|d| *d > 0.0).map(pipe).collect()
    });
    // The largest pipe that still keeps the solids moving needs the least pumping head.
    match pipes.iter().filter(|p| p.allowed == Some(true)).max_by(|a, b| a.diameter_mm.total_cmp(&b.diameter_mm)) {
        Some(p) => {
            spec.diameter_m = Some(p.diameter_mm / 1000.0);
            notes.push(format!(
                "Ø{} mm is the largest listed diameter within the velocity limits ({:.2} m/s); enter the true internal diameter",
                fmt_trim(p.diameter_mm, 0),
                p.velocity
            ));
        }
        None if pipes.iter().all(|p| p.allowed == Some(false)) && !pipes.is_empty() => {
            notes.push("No listed diameter meets the force main limits at this flow; extend the diameter list or pump intermittently at a higher flow".into());
        }
        None if !pipes.is_empty() => notes.push("Enter the force main velocity and diameter limits to select a diameter".into()),
        None => {}
    }

    if let (Some(least), Some(standby)) = (min_pumps, standby) {
        let duty = spec.duty_pumps.unwrap_or(1);
        spec.duty_pumps = Some(duty);
        spec.installed_pumps.get_or_insert((f64::from(duty) + standby).max(least).round() as u32);
    }
    let lift = well.zip(out).map(|(a, b)| site.discharge_level.unwrap_or(b.invert * k) - spec.bottom_level.unwrap_or(a.invert * k));
    if let (Some(q), Some(lift)) = (spec.design_flow(), lift) {
        if let Some(main) = spec.force_main(m.options.force_main) {
            notes.push(format!("Look for a pump with about {q:.1} L/s at {:.1} m head", main.head(lift, q)));
        }
        if let Some(v) = spec.max_starts_per_hour.and_then(|s| required_active_volume(q, s)) {
            notes.push(format!("The active volume should be at least {v:.1} m³ for one duty pump"));
        }
    }
    let missing = missing_inputs(&spec, m);
    Suggestion { spec, pipes, static_lift_m: lift, notes, missing }
}
