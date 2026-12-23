//! SWMM objects of a lift station: wet well, pumps, pump curve, manifold and force main.

use super::audit::MAX_STATION_ID;
use super::hydraulics::levels;
use super::*;
use crate::epanet::model::validate_id;
use crate::geometry::point_along;
use crate::swmm::model::{
    Conduit, ConduitLosses, LinkOffsets, Manhole, RoutingModel, StorageShape, StorageUnit, SwmmCurve, SwmmElementKind,
    SwmmElementRef, SwmmModel, SwmmPump, XSection, XsectShape,
};
use crate::swmm::results::{SwmmLinkParameter, SwmmNodeParameter, SwmmResults};

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum BuildError {
    #[error("{}", .0.iter().map(|q| q.question.as_str()).collect::<Vec<_>>().join(". "))]
    Missing(Vec<MissingInput>),
    #[error("The highest start level {start:.2} m must be below the wet well rim {rim:.2} m; deepen the well or lower the level")]
    StartAboveRim { start: f64, rim: f64 },
    #[error("The wet well bottom {bottom:.2} m lies above the end of {link} at {level:.2} m; lower the bottom")]
    BottomAboveInlet { bottom: f64, link: String, level: f64 },
    #[error("The discharge level {level:.2} m lies below the invert {invert:.2} m of {node}")]
    DischargeBelowInvert { level: f64, invert: f64, node: String },
    #[error("{node} already belongs to lift station {station}; choose another wet well or edit that station")]
    WellTaken { node: String, station: String },
    #[error("Outfall {0} is already connected and SWMM allows one link per outfall; discharge to a manhole instead")]
    OutfallTaken(String),
    #[error("There is no lift station named {0}")]
    NotFound(String),
}

/// What [`apply`] or [`remove`] did to the model.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Applied {
    pub created: Vec<SwmmElementRef>,
    pub removed: Vec<SwmmElementRef>,
    /// Side effects the engineer should know about.
    pub notes: Vec<String>,
}

fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

/// First free name `base`, `base-2`, … SWMM compares names case-insensitively.
fn free_id<'a>(base: &str, used: impl Iterator<Item = &'a str>) -> String {
    let used: HashSet<String> = used.map(str::to_ascii_uppercase).collect();
    let mut id = base.to_owned();
    let mut n = 2;
    while used.contains(&id.to_ascii_uppercase()) {
        id = format!("{base}-{n}");
        n += 1;
    }
    id
}

/// The name an earlier version used, else a free one.
fn keep<'a>(old: &str, base: String, used: impl Iterator<Item = &'a str>) -> String {
    if old.is_empty() { free_id(&base, used) } else { old.to_owned() }
}

fn drop_links(m: &mut SwmmModel, ids: &[&str]) {
    m.conduits.retain(|c| !ids.contains(&c.id.as_str()));
    m.pumps.retain(|p| !ids.contains(&p.id.as_str()));
}

fn drop_curve(m: &mut SwmmModel, id: &str) {
    if !m.pumps.iter().any(|p| same(&p.curve, id)) {
        m.curves.retain(|c| c.id != id);
    }
}

/// Creates the station's objects or replaces those of an earlier version of the same station.
/// Names are kept on replacement, so control rules and tags stay valid. Nothing is changed when an
/// error is returned.
pub fn apply(m: &mut SwmmModel, spec: &LiftStationSpec) -> Result<Applied, BuildError> {
    let missing: Vec<MissingInput> = missing_inputs(spec, m).into_iter().filter(|q| q.required).collect();
    let (Some(z), Some((stop, _)), Some(starts), Some(main), Some(curve), Some(discharge)) = (
        levels(spec, m),
        spec.levels(),
        spec.start_depths(),
        spec.force_main(m.options.force_main),
        &spec.pump_curve,
        spec.discharge_node.as_deref(),
    ) else {
        return Err(BuildError::Missing(missing));
    };
    if !missing.is_empty() {
        return Err(BuildError::Missing(missing));
    }
    let station = validate_id(&spec.station_id, MAX_STATION_ID).unwrap_or(&spec.station_id).to_owned();
    let units = m.options.flow_units;
    let k = units.meters_per_length();
    let (Some(well), Some(out)) = (m.node(&spec.wet_well_node), m.node(discharge)) else {
        return Err(BuildError::NotFound(station));
    };
    let (well_pos, out_pos, old_invert, out_invert) = (well.pos, out.pos, well.invert, out.invert);
    let (well_id, bottom) = (well.id.to_owned(), if spec.bottom_level.is_some() { z.bottom / k } else { well.invert });
    let rim = well.rim().unwrap_or(bottom);
    let top = starts.last().copied().unwrap_or(0.0);
    if bottom + top / k >= rim {
        return Err(BuildError::StartAboveRim { start: z.bottom + top, rim: rim * k });
    }
    if z.discharge < out_invert * k - 1e-6 {
        return Err(BuildError::DischargeBelowInvert { level: z.discharge, invert: out_invert * k, node: discharge.to_owned() });
    }

    let mut done = Applied::default();
    let mut earlier = m.lift_stations.iter().filter(|s| same(s.id(), &station) || s.storage_node == well_id);
    let old = earlier.next().cloned();
    if let (Some(a), Some(b)) = (&old, earlier.next()) {
        let other = if same(a.id(), &station) { b.id() } else { a.id() };
        return Err(BuildError::WellTaken { node: well_id, station: other.to_owned() });
    }
    let own = |id: &str| old.as_ref().is_some_and(|o| o.pumps().any(|p| p == id) || o.force_main == id);
    if out.kind == SwmmElementKind::Outfall {
        let other = |l: &crate::swmm::model::SwmmLinkView<'_>| {
            let end = if l.from == discharge { l.to } else { l.from };
            (l.from == discharge || l.to == discharge) && end != well_id && !own(l.id)
        };
        if m.links().any(|l| other(&l)) {
            return Err(BuildError::OutfallTaken(discharge.to_owned()));
        }
    }
    let moved = (bottom - old_invert).abs() > 1e-9;
    if moved {
        // Sewers keep their elevation when the bottom of the well moves.
        let low = m
            .conduits
            .iter()
            .filter(|c| !own(&c.id))
            .flat_map(|c| [(&c.from, c.in_offset, &c.id), (&c.to, c.out_offset, &c.id)])
            .chain(m.orifices.iter().map(|l| (&l.from, l.offset, &l.id)))
            .chain(m.weirs.iter().map(|l| (&l.from, l.crest_offset, &l.id)))
            .chain(m.outlets.iter().map(|l| (&l.from, l.offset, &l.id)))
            .filter(|(node, ..)| **node == well_id)
            .map(|(_, offset, id)| (m.offset_elevation(old_invert, offset), id))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((level, id)) = low.filter(|l| l.0 < bottom - 1e-9) {
            return Err(BuildError::BottomAboveInlet { bottom: z.bottom, link: id.clone(), level: level * k });
        }
    }

    // From here on nothing can fail.
    let old = old.unwrap_or_default();
    m.lift_stations.retain(|s| !same(s.id(), &station) && s.storage_node != well_id);
    if !old.storage_node.is_empty() && old.storage_node != well_id {
        done.notes.push(format!("The former wet well {} stays in the model as a storage unit", old.storage_node));
    }
    let surplus: Vec<SwmmElementRef> =
        old.pumps().skip(starts.len()).map(|p| SwmmElementRef::new(SwmmElementKind::Pump, p)).collect();
    if !surplus.is_empty() {
        done.removed.extend(m.delete(&surplus));
    }
    drop_links(m, &old.pumps().chain([old.force_main.as_str()]).collect::<Vec<_>>());
    m.junctions.retain(|j| old.manifold_node.is_empty() || j.id != old.manifold_node);
    drop_curve(m, &old.curve);
    let direct: Vec<SwmmElementRef> = m
        .conduits
        .iter()
        .filter(|c| (c.from == well_id && c.to == discharge) || (c.to == well_id && c.from == discharge))
        .map(|c| SwmmElementRef::new(SwmmElementKind::Conduit, &c.id))
        .collect();
    if !direct.is_empty() {
        done.notes.push("The gravity sewer between wet well and discharge was replaced by the force main".into());
        done.removed.extend(m.delete(&direct));
    }

    if moved {
        let (depth_mode, shift) = (m.options.link_offsets == LinkOffsets::Depth, old_invert - bottom);
        let fix = |node: &str, offset: &mut Option<f64>| {
            if node == well_id {
                *offset = Some(match *offset {
                    Some(o) if depth_mode => o + shift,
                    None if depth_mode => shift,
                    Some(o) => o,
                    None => old_invert,
                });
            }
        };
        for c in &mut m.conduits {
            fix(&c.from, &mut c.in_offset);
            fix(&c.to, &mut c.out_offset);
        }
        m.orifices.iter_mut().for_each(|l| fix(&l.from, &mut l.offset));
        m.weirs.iter_mut().for_each(|l| fix(&l.from, &mut l.crest_offset));
        m.outlets.iter_mut().for_each(|l| fix(&l.from, &mut l.offset));
        done.notes.push(format!("Bottom of {well_id} moved from {:.2} m to {:.2} m; its rim and sewers keep their level", old_invert * k, z.bottom));
    }

    let mut storage = take_as_storage(m, &well_id, &mut done);
    storage.invert = bottom;
    storage.max_depth = rim - bottom;
    // A station in operation is never empty.
    storage.init_depth = storage.init_depth.clamp(stop / k, storage.max_depth);
    if let Some(area) = spec.plan_area() {
        storage.shape = StorageShape::Functional { a: 0.0, b: 0.0, c: area / k / k };
    }
    m.storages.push(storage);

    let mut route = vec![well_pos];
    route.extend(spec.vertices.iter().copied().filter(|v| v.is_finite()));
    route.push(out_pos);
    // The manifold sits right next to the well; a schematic distance keeps the pumps visible.
    let (manifold_pos, _) = point_along(&route, 0.05).unwrap_or((well_pos, 0.0));
    let manifold = keep(&old.manifold_node, format!("FM-IN-{station}"), m.nodes().map(|n| n.id));
    let curve_id = keep(&old.curve, format!("CRV-{station}"), m.curves.iter().map(|c| c.id.as_str()));
    let curve_id = if m.curve(&curve_id).is_some() { free_id(&curve_id, m.curves.iter().map(|c| c.id.as_str())) } else { curve_id };
    let force_main = keep(&old.force_main, format!("FM-{station}"), m.links().map(|l| l.id));

    let shutoff = curve.sorted().first().map_or(0.0, |p| p.head_m);
    let full = (z.discharge / k - bottom).max(0.0);
    m.junctions.push(Manhole {
        id: manifold.clone(),
        x: manifold_pos.x,
        y: manifold_pos.y,
        invert: bottom,
        max_depth: rim - bottom,
        // The main stays full between two pump runs.
        init_depth: full,
        // A pressure fitting, not an open manhole: no head the pumps can produce may flood it.
        surcharge_depth: full + (shutoff + top) / k,
        ..Manhole::default()
    });
    let mut points: Vec<Point2> =
        curve.points.iter().map(|p| Point2::new(p.head_m / k, units.flow_unit().from_lps(p.flow_lps))).collect();
    points.sort_by(|a, b| a.x.total_cmp(&b.x));
    m.curves.push(SwmmCurve { id: curve_id.clone(), kind: curve.kind, points });

    let mut pumps: Vec<String> = Vec::new();
    let side = Point2::new(-(manifold_pos.y - well_pos.y), manifold_pos.x - well_pos.x);
    for (i, start) in starts.iter().enumerate() {
        let base = if i == 0 { format!("PMP-{station}") } else { format!("PMP-{station}-{}", i + 1) };
        let old_id = old.pumps().nth(i).unwrap_or("");
        let id = keep(old_id, base, m.links().map(|l| l.id));
        let mid = well_pos.lerp(manifold_pos, 0.5);
        let shift = 0.4 * i as f64;
        m.pumps.push(SwmmPump {
            id: id.clone(),
            from: well_id.clone(),
            to: manifold.clone(),
            vertices: if i == 0 { vec![] } else { vec![Point2::new(mid.x + side.x * shift, mid.y + side.y * shift)] },
            curve: curve_id.clone(),
            initially_on: false,
            startup_depth: start / k,
            shutoff_depth: stop / k,
        });
        pumps.push(id);
    }
    // Hydraulic roughness of the section: C, or mm (SI) and inches (US) for Darcy-Weisbach.
    let roughness = match main.equation {
        ForceMainEquation::DarcyWeisbach if !units.is_si() => main.roughness / 25.4,
        _ => main.roughness,
    };
    m.conduits.push(Conduit {
        id: force_main.clone(),
        from: manifold.clone(),
        to: discharge.to_owned(),
        vertices: route[1..route.len() - 1].to_vec(),
        length: main.length_m / k,
        roughness: m.defaults.roughness, // unused by the engine for force mains but must be positive
        in_offset: m.offset_for_elevation(bottom, bottom),
        out_offset: m.offset_for_elevation(out_invert, (z.discharge / k).max(out_invert)),
        section: XSection {
            shape: XsectShape::ForceMain,
            geom: [main.diameter_m / k, roughness, 0.0, 0.0],
            ..XSection::circular(main.diameter_m / k)
        },
        losses: ConduitLosses { average: main.minor_k, ..ConduitLosses::default() },
        ..Conduit::default()
    });
    if m.options.routing != RoutingModel::DynamicWave {
        done.notes.push(format!("Flow routing changed from {} to dynamic wave, which force mains need", m.options.routing.display_name()));
        m.options.routing = RoutingModel::DynamicWave;
    }

    done.created.push(SwmmElementRef::new(SwmmElementKind::Junction, &manifold));
    done.created.extend(pumps.iter().map(|p| SwmmElementRef::new(SwmmElementKind::Pump, p)));
    done.created.push(SwmmElementRef::new(SwmmElementKind::Conduit, &force_main));
    let gravity: Vec<&str> = m.links().filter(|l| l.from == well_id && l.kind != SwmmElementKind::Pump).map(|l| l.id).collect();
    if !gravity.is_empty() {
        done.notes.push(format!("{} still drains the wet well by gravity; delete it if the station replaces it", gravity.join(", ")));
    }
    let mut pumps = pumps.into_iter();
    let created = if old.created.is_empty() { crate::util::now_iso8601() } else { old.created };
    m.lift_stations.push(LiftStationRecord {
        spec: LiftStationSpec { station_id: station, wet_well_node: well_id.clone(), ..spec.clone() },
        standard_name: m.settings.design.standard.as_str().to_owned(),
        storage_node: well_id,
        manifold_node: manifold,
        pump_link: pumps.next().unwrap_or_default(),
        lag_pumps: pumps.collect(),
        force_main,
        curve: curve_id,
        created,
    });
    Ok(done)
}

/// Takes the wet well node out of the model as a storage unit with the same name, position,
/// inflow and ground levels.
fn take_as_storage(m: &mut SwmmModel, id: &str, done: &mut Applied) -> StorageUnit {
    if let Some(i) = m.storages.iter().position(|s| s.id == id) {
        return m.storages.remove(i);
    }
    macro_rules! convert { ($($list:ident $what:literal),+) => { $(
        if let Some(i) = m.$list.iter().position(|n| n.id == id) {
            let n = m.$list.remove(i);
            done.notes.push(format!(concat!($what, " {} is now a storage unit"), n.id));
            return StorageUnit {
                id: n.id, x: n.x, y: n.y, init_depth: n.init_depth, surcharge_depth: n.surcharge_depth, inflow: n.inflow,
                ground: n.ground, ..StorageUnit::default()
            };
        }
    )+ } }
    convert!(junctions "Manhole", dividers "Divider");
    StorageUnit { id: id.to_owned(), ..StorageUnit::default() }
}

/// Deletes pumps, manifold, force main and curve of a station. The wet well stays as a storage
/// unit because sewers and catchments drain to it.
pub fn remove(m: &mut SwmmModel, station_id: &str) -> Result<Applied, BuildError> {
    let i = m
        .lift_stations
        .iter()
        .position(|s| same(s.id(), station_id))
        .ok_or_else(|| BuildError::NotFound(station_id.to_owned()))?;
    let old = m.lift_stations.remove(i);
    let targets: Vec<SwmmElementRef> = old
        .pumps()
        .map(|p| SwmmElementRef::new(SwmmElementKind::Pump, p))
        .chain([
            SwmmElementRef::new(SwmmElementKind::Conduit, &old.force_main),
            SwmmElementRef::new(SwmmElementKind::Junction, &old.manifold_node),
        ])
        .collect();
    let removed = m.delete(&targets);
    drop_curve(m, &old.curve);
    let notes = vec![format!("{} stays in the model as a storage unit without an outlet; connect or delete it", old.storage_node)];
    Ok(Applied { removed, notes, ..Applied::default() })
}

/// Behaviour of one pump during a simulation.
#[derive(Debug, Clone, PartialEq)]
pub struct PumpRun {
    pub id: String,
    /// Starts and share of the time the pump ran, from the engine's report.
    pub starts: Option<u32>,
    pub running_pct: Option<f64>,
    /// Largest reported flow.
    pub max_flow_lps: f64,
}

/// Outcome of a simulation for one station.
#[derive(Debug, Clone, PartialEq)]
pub struct Verification {
    pub pumps: Vec<PumpRun>,
    pub duration_h: f64,
    /// Largest reported values.
    pub max_flow_lps: f64,
    pub max_velocity: f64,
    pub max_well_depth_m: f64,
    /// Overflow at the wet well, m³.
    pub well_flooding_m3: f64,
    /// Flow balance error of the whole run, per cent.
    pub continuity_pct: f64,
    pub findings: Vec<Finding>,
}

/// Judges a station by the results of a [`SwmmEngine`](crate::swmm::engine::SwmmEngine) run of the same model.
/// `None` when the results do not contain the station's objects.
pub fn verify(record: &LiftStationRecord, r: &SwmmResults) -> Option<Verification> {
    let units = r.flow_units;
    let k = units.meters_per_length();
    let lps = |q: f64| units.flow_unit().to_lps(q);
    let (well, main) = (r.node_idx(&record.storage_node)?, r.link_idx(&record.force_main)?);
    let peak = |s: &crate::series::Series, i: usize| s.column(i).map(f64::abs).fold(0.0, f64::max);

    let statistics = pump_statistics(&r.report);
    let mut pumps = Vec::new();
    for id in record.pumps() {
        let i = r.link_idx(id)?;
        let s = statistics.iter().find(|s| same(s.0, id));
        pumps.push(PumpRun {
            id: id.to_owned(),
            starts: s.map(|s| s.2),
            running_pct: s.map(|s| s.1),
            max_flow_lps: lps(peak(r.link_series(SwmmLinkParameter::Flow), i)),
        });
    }
    // Reported flooding is a rate; each value stands for the period that ends with it.
    let mut last = 0;
    let mut flooding = 0.0;
    for (q, &t) in r.node_series(SwmmNodeParameter::Flooding).column(well).zip(&r.times) {
        flooding += lps(q) / 1000.0 * (t - last) as f64;
        last = t;
    }
    let mut v = Verification {
        pumps,
        duration_h: last as f64 / 3600.0,
        max_flow_lps: lps(peak(r.link_series(SwmmLinkParameter::Flow), main)),
        max_velocity: peak(r.link_series(SwmmLinkParameter::Velocity), main) * k,
        max_well_depth_m: peak(r.node_series(SwmmNodeParameter::Depth), well) * k,
        well_flooding_m3: flooding,
        continuity_pct: r.continuity.flow,
        findings: Vec::new(),
    };

    let mut add = |severity, text: String| v.findings.push(Finding::new(severity, text));
    if flooding > 0.0 {
        add(Severity::Error, format!("The wet well overflows: {flooding:.1} m³ during the simulation"));
    }
    match v.pumps.first() {
        Some(p) if p.starts == Some(0) || p.max_flow_lps <= 0.0 => {
            add(Severity::Warning, "The lead pump never starts; simulate a longer period or a larger inflow".into());
        }
        _ => {}
    }
    if let Some(most) = positive(record.spec.max_starts_per_hour) {
        for p in &v.pumps {
            if let Some(rate) = p.starts.map(|n| f64::from(n) / v.duration_h).filter(|n| v.duration_h >= 1.0 && *n > most) {
                add(Severity::Error, format!("{} starts {rate:.1} times per hour on average, the motor allows {most:.1}", p.id));
            }
        }
    }
    if v.continuity_pct.abs() > 10.0 {
        // Bound given in the SWMM user's manual.
        add(Severity::Error, format!("Flow balance error {:.1} %: the results are not reliable; reduce the routing step", v.continuity_pct));
    }
    Some(v)
}

/// ID, share of time running (%) and number of starts of each pump in the engine's report.
fn pump_statistics(report: &str) -> Vec<(&str, f64, u32)> {
    let Some(at) = report.find("Pumping Summary") else { return Vec::new() };
    report[at..]
        .lines()
        .skip_while(|l| !l.contains("Start-Ups"))
        .skip(2)
        .take_while(|l| !l.trim().is_empty())
        .filter_map(|l| {
            let mut t = l.split_whitespace();
            Some((t.next()?, t.next()?.parse().ok()?, t.next()?.parse().ok()?))
        })
        .collect()
}
