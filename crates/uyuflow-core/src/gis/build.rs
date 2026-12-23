//! Creates model elements from the points, lines and polygons of an imported file.
//!
//! Every importer delivers a [`RawNetwork`] in the coordinates of the target model. [`assemble`]
//! finds the topology; [`to_epanet`] and [`to_swmm`] add the elements to a base model and report
//! every value the file did not contain.

use std::collections::HashMap;

use super::fields::{Attrs, Field, Role, Shape, Units};
use super::ids::Ids;
use super::topology::{Base, Frame, Link, Node, PointGrid, RawNetwork, RawNode, assemble, frame_origin, sane};
use super::{GisError, ImportReport, Imported, Placement, Result};
use crate::cancel::Job;
use crate::epanet::model::{
    EpanetModel, Junction, MapUnits, Pipe, PipeStatus, Pump, PumpStatus, Reservoir, Tank, Valve, ValveStatus, ValveType,
};
use crate::geo::crs::Crs;
use crate::geo::elevation::{ElevationOrigin, ElevationProvenance};
use crate::geometry::Point2;
use crate::swmm::model::{
    Conduit, DirectInflow, Ground, Manhole, Orifice, Outfall, OutfallKind, OutletLink, StorageUnit, Subcatchment,
    SwmmElementKind, SwmmModel, SwmmPump, Weir, XSection, XsectShape,
};

/// What a height in the file means for a manhole.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ZMeaning {
    /// Ground surface: stored as ground, the invert is placed one default depth below.
    #[default]
    Ground,
    /// Invert (flow line). Different heights of pipes meeting at a manhole become drops.
    Invert,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BuildOptions {
    /// Line ends closer than this to a node, or to each other, are joined. Metres.
    pub snap_tolerance_m: f64,
    /// Split a line where another line ends on it or a node lies on it.
    pub split_at_nodes: bool,
    /// Drop lines drawn twice between the same nodes.
    pub remove_duplicates: bool,
    /// Used where the file states no value, in project units; `None` = the project's defaults.
    pub diameter: Option<f64>,
    pub roughness: Option<f64>,
    /// SWMM only.
    pub z_meaning: ZMeaning,
    /// Drain subcatchments without a stated outlet to the nearest node.
    pub auto_outlet: bool,
    /// Turn the lowest dead end into the outfall when the drainage network has none.
    pub auto_outfall: bool,
    /// Used where the file states no value; `None` = the program's defaults for new subcatchments.
    pub imperv_pct: Option<f64>,
    pub slope_pct: Option<f64>,
}

impl Default for BuildOptions {
    fn default() -> Self {
        Self {
            snap_tolerance_m: 1.0,
            split_at_nodes: true,
            remove_duplicates: true,
            diameter: None,
            roughness: None,
            z_meaning: ZMeaning::Ground,
            auto_outlet: true,
            auto_outfall: true,
            imperv_pct: None,
            slope_pct: None,
        }
    }
}

/// The system the additions are drawn in. An empty project takes the wanted one; an existing
/// drawing is never mixed with another system.
pub(crate) fn target_crs(project: &Option<Crs>, project_empty: bool, wanted: &Placement) -> Result<Option<Crs>> {
    let wanted = wanted.crs();
    let name = |c: Option<&Crs>| c.map_or_else(|| "local coordinates".to_owned(), Crs::display_name);
    if project.as_ref() == wanted || (project_empty && project.is_none()) {
        return Ok(wanted.cloned());
    }
    Err(GisError::CrsMismatch(format!(
        "The project uses {}, the import was asked to use {}. Set the project's coordinate system first, then import in it.",
        name(project.as_ref()),
        name(wanted)
    )))
}

fn round_length(v: f64) -> f64 {
    ((v * 1000.0).round() / 1000.0).max(0.001)
}

/// Length from the file, split by share when the line was, or measured on the map.
fn link_length(l: &Link, attrs: &Attrs, meters_per_length: f64) -> f64 {
    let given = attrs.num(Field::Length).filter(|v| *v > 0.0).map(|v| v * l.share);
    round_length(given.unwrap_or(l.length_m / meters_per_length))
}

fn positive(v: Option<f64>) -> Option<f64> {
    v.filter(|v| *v > 0.0)
}

fn nothing_to_import(rep: &ImportReport) -> GisError {
    let why: Vec<String> = rep.skipped.iter().map(|(k, n)| format!("{n} {k}")).collect();
    let tail = if why.is_empty() { String::new() } else { format!(" Skipped: {}.", why.join(", ")) };
    GisError::Empty(format!("The selected layers contain nothing that can be imported.{tail}"))
}

pub(crate) fn to_epanet(
    mut raw: RawNetwork,
    mut base: EpanetModel,
    crs: Option<&Crs>,
    o: &BuildOptions,
    job: &Job,
    mut rep: ImportReport,
) -> Result<Imported<EpanetModel>> {
    raw.check_fits(crs)?;
    raw.adopt_units(&Units::of_epanet(&base), &mut rep);
    let raw = &raw;
    let units = base.hydraulics.flow_units;
    let (si, mpl) = (units.is_si(), units.meters_per_length());
    let frame = Frame::new(crs, mpl, frame_origin(raw));
    let view = Base {
        nodes: base.nodes().map(|n| (n.id, n.pos)).collect(),
        links: base.links().map(|l| (l.start, l.end, l.vertices)).collect(),
        fold_case: false,
    };
    // EPANET has one elevation per node; heights of line ends are only used where nothing better exists.
    let net = assemble(raw, &view, &frame, o, ZMeaning::Ground, job, &mut rep)?;
    let mut node_ids = Ids::new(base.nodes().map(|n| n.id), EpanetModel::MAX_ID, false);
    let mut link_ids = Ids::new(base.links().map(|l| l.id), EpanetModel::MAX_ID, false);
    rep.skip("polygons (EPANET has no subcatchments)", raw.areas.len());
    let was_empty = base.is_empty();
    let d = base.defaults.clone();
    let (mut flat, mut no_head, mut tank_sizes, mut as_junction) = (0, Vec::new(), Vec::new(), Vec::new());
    let blank = RawNode::default();
    let ids: Vec<String> = net
        .nodes
        .iter()
        .map(|n| {
            if let Some(id) = &n.existing {
                return id.clone();
            }
            let r = n.raw.map_or(&blank, |i| &raw.nodes[i]);
            let a = &r.attrs;
            let z = a.num(Field::Elevation).or(n.z.map(|z| z / mpl)).or_else(|| a.num(Field::Ground));
            let (description, tag) =
                (a.text(Field::Description).unwrap_or_default(), a.text(Field::Tag).unwrap_or_default());
            let prefix = match r.role {
                Some(Role::Reservoir) => &d.reservoir_prefix,
                Some(Role::Tank) => &d.tank_prefix,
                _ => &d.junction_prefix,
            };
            let id = node_ids.take(&r.name, prefix);
            let mut known = z;
            match r.role.unwrap_or(Role::Junction) {
                Role::Reservoir => {
                    let head = a.num(Field::TotalHead).or(z);
                    known = head;
                    if head.is_none() {
                        no_head.push(id.clone());
                    }
                    base.reservoirs.push(Reservoir {
                        description,
                        tag,
                        ..Reservoir::new(&id, n.at, head.unwrap_or(0.0))
                    });
                }
                Role::Tank => {
                    let max = a.num(Field::MaxLevel);
                    let diameter = positive(a.num(Field::TankDiameter)).or_else(|| positive(a.num(Field::Diameter)));
                    if max.is_none() || diameter.is_none() {
                        tank_sizes.push(id.clone());
                    }
                    let max = max.unwrap_or(d.tank_height);
                    let min = a.num(Field::MinLevel).unwrap_or(0.0);
                    base.tanks.push(Tank {
                        id: id.clone(),
                        x: n.at.x,
                        y: n.at.y,
                        description,
                        tag,
                        elevation: z.unwrap_or(0.0),
                        min_level: min,
                        max_level: max,
                        init_level: a.num(Field::InitLevel).unwrap_or((min + max) / 2.0),
                        diameter: diameter.unwrap_or(d.tank_diameter),
                        ..Tank::default()
                    });
                    flat += usize::from(z.is_none());
                }
                role => {
                    if role != Role::Junction {
                        as_junction.push(id.clone());
                    }
                    flat += usize::from(z.is_none());
                    let demand = a.num(Field::BaseDemand).unwrap_or(0.0);
                    base.junctions.push(
                        Junction { description, tag, ..Junction::new(&id, n.at, z.unwrap_or(d.node_elevation)) }
                            .with_demand(demand),
                    );
                }
            }
            if let Some(v) = known {
                let mut p = ElevationProvenance::new(v, ElevationOrigin::Imported, si);
                p.source_name = Some(raw.source.clone());
                base.elevation_provenance.insert(id.clone(), p);
            }
            rep.nodes.push(id.clone());
            id
        })
        .collect();

    let (mut no_curve, mut no_diameter) = (Vec::new(), 0);
    for (i, l) in net.links.iter().enumerate() {
        if i % 4096 == 0 && job.is_cancelled() {
            return Err(GisError::Cancelled);
        }
        let r = &raw.links[l.raw];
        let a = &r.attrs;
        let role = r.role.unwrap_or(Role::Pipe);
        let prefix = match role {
            Role::Pipe => &d.pipe_prefix,
            Role::Pump => &d.pump_prefix,
            Role::Valve => &d.valve_prefix,
            other => {
                rep.skip(format!("{} links (not available in EPANET)", other.as_str().to_lowercase()), 1);
                continue;
            }
        };
        let id = link_ids.take(&r.name, prefix);
        let (start, end) = (ids[l.a].clone(), ids[l.b].clone());
        let (description, tag) =
            (a.text(Field::Description).unwrap_or_default(), a.text(Field::Tag).unwrap_or_default());
        let diameter = positive(a.num(Field::Diameter));
        let status = a.text(Field::Status).unwrap_or_default();
        let curve = a.text(Field::Curve).filter(|c| base.curve(c).is_some());
        match role {
            Role::Pump => {
                let power = positive(a.num(Field::Power));
                if curve.is_none() && power.is_none() {
                    no_curve.push(id.clone());
                }
                base.pumps.push(Pump {
                    id: id.clone(),
                    start,
                    end,
                    vertices: l.mid.clone(),
                    description,
                    tag,
                    power: if curve.is_some() { None } else { power },
                    head_curve: curve.unwrap_or_default(),
                    speed: a.num(Field::Speed).filter(|s| *s != 1.0),
                    status: if status.eq_ignore_ascii_case("closed") { PumpStatus::Closed } else { PumpStatus::Open },
                    ..Pump::default()
                });
            }
            Role::Valve => {
                // Older exports wrote the type into the kind: "Valve (PRV)".
                let kind_text =
                    a.text(Field::ValveType).or_else(|| a.text(Field::Kind)).unwrap_or_default().to_ascii_uppercase();
                let kind = ValveType::ALL.iter().copied().find(|k| kind_text.contains(k.as_str()));
                let setting = a.num(Field::Setting);
                if kind.is_none()
                    || (setting.is_none() && kind != Some(ValveType::Gpv))
                    || (kind == Some(ValveType::Gpv) && curve.is_none())
                {
                    no_curve.push(id.clone());
                }
                no_diameter += usize::from(diameter.is_none());
                base.valves.push(Valve {
                    id: id.clone(),
                    start,
                    end,
                    vertices: l.mid.clone(),
                    description,
                    tag,
                    // An open throttle valve passes water without inventing a pressure setting.
                    kind: kind.unwrap_or(ValveType::Tcv),
                    setting: setting.unwrap_or(0.0),
                    curve: curve.unwrap_or_default(),
                    diameter: diameter.or(o.diameter).unwrap_or(d.pipe_diameter),
                    minor_loss: a.num(Field::MinorLoss).unwrap_or(0.0).max(0.0),
                    status: ValveStatus::parse(&status).unwrap_or(ValveStatus::None),
                });
            }
            _ => {
                no_diameter += usize::from(diameter.is_none());
                base.pipes.push(Pipe {
                    id: id.clone(),
                    start,
                    end,
                    vertices: l.mid.clone(),
                    description,
                    tag,
                    length: link_length(l, a, mpl),
                    diameter: diameter.or(o.diameter).unwrap_or(d.pipe_diameter),
                    roughness: positive(a.num(Field::Roughness)).or(o.roughness).unwrap_or(d.pipe_roughness),
                    minor_loss: if l.first { a.num(Field::MinorLoss).unwrap_or(0.0).max(0.0) } else { 0.0 },
                    status: PipeStatus::parse(&status).unwrap_or(PipeStatus::Open),
                    ..Pipe::default()
                });
            }
        }
        rep.links.push(id);
    }
    if rep.nodes.is_empty() && rep.links.is_empty() {
        return Err(nothing_to_import(&rep));
    }
    rep.warn_ids(&no_head, "have no water level in the file: enter the total head of each reservoir.");
    rep.warn_ids(
        &no_curve,
        "need data the file does not contain: enter the pump curve or power, or the valve type and setting.",
    );
    if flat > 0 {
        rep.warnings.push(format!(
            "{flat} nodes have no elevation in the file. Enter them or fetch terrain elevations before running."
        ));
    }
    rep.warn_ids(&tank_sizes, "have default tank dimensions: enter diameter and levels.");
    rep.warn_ids(&as_junction, "were imported as junctions, the only comparable EPANET element.");
    if no_diameter > 0 {
        let used = crate::util::fmt_trim(o.diameter.unwrap_or(d.pipe_diameter), 2);
        rep.warnings.push(format!(
            "{no_diameter} links have no diameter in the file; {used} {} was used.",
            units.diameter_label()
        ));
    }
    node_ids.report("node", &mut rep);
    link_ids.report("link", &mut rep);

    if let Some(c) = crs {
        base.settings.crs.get_or_insert_with(|| c.clone());
        if was_empty {
            base.backdrop.units = if c.is_geographic() { MapUnits::Degrees } else { MapUnits::Meters };
        }
    }
    if base.title.iter().all(|t| t.trim().is_empty()) {
        base.title = vec![format!("Imported from {}", raw.source)];
    }
    rep.crs = base.settings.crs.clone();
    job.set_progress(1.0);
    Ok(Imported { model: base, report: rep })
}

pub(crate) fn to_swmm(
    mut raw: RawNetwork,
    mut base: SwmmModel,
    crs: Option<&Crs>,
    o: &BuildOptions,
    job: &Job,
    mut rep: ImportReport,
) -> Result<Imported<SwmmModel>> {
    raw.check_fits(crs)?;
    raw.adopt_units(&Units::of_swmm(&base), &mut rep);
    let raw = &raw;
    let units = base.options.flow_units;
    let (si, mpl) = (units.is_si(), units.meters_per_length());
    let frame = Frame::new(crs, mpl, frame_origin(raw));
    let view = Base {
        nodes: base.nodes().map(|n| (n.id, n.pos)).collect(),
        links: base.links().map(|l| (l.from, l.to, l.vertices)).collect(),
        fold_case: true,
    };
    let net = assemble(raw, &view, &frame, o, o.z_meaning, job, &mut rep)?;
    let was_empty = base.is_empty();
    let mut node_ids = Ids::new(base.nodes().map(|n| n.id), SwmmModel::MAX_ID, true);
    let mut link_ids = Ids::new(base.links().map(|l| l.id), SwmmModel::MAX_ID, true);
    let d = base.defaults.clone();
    let mut inverts: HashMap<String, f64> = base.nodes().map(|n| (n.id.to_owned(), n.invert)).collect();
    let (mut no_z, mut assumed_invert, mut dividers, mut storages) = (0, 0, Vec::new(), Vec::new());

    // Elevations first, because the automatic outfall is the lowest dead end.
    struct Level {
        invert: f64,
        depth: f64,
        ground: Option<f64>,
        known: bool,
    }
    let blank = RawNode::default();
    let source_of = |n: &Node| n.raw.map_or(&blank, |i| &raw.nodes[i]);
    let levels: Vec<Level> = net
        .nodes
        .iter()
        .map(|n| {
            let a = &source_of(n).attrs;
            let z = a.num(Field::Elevation).or(n.z.map(|z| z / mpl));
            let as_ground = o.z_meaning == ZMeaning::Ground;
            let ground = a.num(Field::Ground).or(z.filter(|_| as_ground));
            let invert = a.num(Field::Invert).or(z.filter(|_| !as_ground));
            let depth = a
                .num(Field::MaxDepth)
                .filter(|v| *v >= 0.0)
                .or_else(|| ground.zip(invert).map(|(g, i)| g - i).filter(|v| *v > 0.0))
                .unwrap_or(d.max_depth);
            if n.existing.is_none() {
                match (invert, ground) {
                    (None, Some(_)) => assumed_invert += 1,
                    (None, None) => no_z += 1,
                    _ => {}
                }
            }
            Level {
                invert: invert.or(ground.map(|g| g - depth)).unwrap_or(0.0),
                depth,
                ground,
                known: invert.or(ground).is_some(),
            }
        })
        .collect();

    let mut outgoing = vec![0u32; net.nodes.len()];
    let mut incoming = vec![0u32; net.nodes.len()];
    for l in &net.links {
        outgoing[l.a] += 1;
        incoming[l.b] += 1;
    }
    let role_of = |n: &Node| source_of(n).role.unwrap_or(Role::Junction);
    let mut chosen = None;
    if o.auto_outfall
        && base.outfalls.is_empty()
        && !net.links.is_empty()
        && !net.nodes.iter().any(|n| role_of(n) == Role::Outfall)
    {
        // SWMM allows exactly one link at an outfall. Without heights the drawn direction has to tell.
        let ends: Vec<usize> = (0..net.nodes.len())
            .filter(|&i| {
                net.nodes[i].existing.is_none()
                    && outgoing[i] + incoming[i] == 1
                    && role_of(&net.nodes[i]) == Role::Junction
            })
            .collect();
        chosen = if ends.iter().all(|&i| levels[i].known) {
            ends.iter().copied().min_by(|&a, &b| levels[a].invert.total_cmp(&levels[b].invert))
        } else {
            let mut last = ends.iter().copied().filter(|&i| incoming[i] == 1);
            last.next().filter(|_| last.next().is_none())
        };
    }

    let ids: Vec<String> = net
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| {
            if let Some(id) = &n.existing {
                return id.clone();
            }
            let r = source_of(n);
            let a = &r.attrs;
            let Level { invert, depth, ground, .. } = levels[i];
            let role = if chosen == Some(i) { Role::Outfall } else { r.role.unwrap_or(Role::Junction) };
            let kind = match role {
                Role::Outfall => SwmmElementKind::Outfall,
                Role::Tank | Role::Reservoir => SwmmElementKind::Storage,
                _ => SwmmElementKind::Junction,
            };
            let id = node_ids.take(&r.name, swmm_prefix(kind));
            let ground = Ground { raw: ground, design: None };
            let inflow = DirectInflow { baseline: a.num(Field::BaseInflow).unwrap_or(0.0), ..DirectInflow::default() };
            let init_depth = a.num(Field::InitDepth).unwrap_or(0.0).max(0.0);
            let surcharge_depth = a.num(Field::SurchargeDepth).unwrap_or(0.0).max(0.0);
            let (id2, x, y) = (id.clone(), n.at.x, n.at.y);
            match kind {
                SwmmElementKind::Outfall => {
                    let kind = match (
                        a.text(Field::OutfallType).unwrap_or_default().to_ascii_uppercase().as_str(),
                        a.num(Field::FixedStage),
                    ) {
                        ("NORMAL", _) => OutfallKind::Normal,
                        ("FIXED", Some(s)) => OutfallKind::Fixed(s),
                        _ => OutfallKind::Free,
                    };
                    base.outfalls.push(Outfall { id: id2, x, y, invert, kind, ground, inflow, ..Outfall::default() });
                }
                SwmmElementKind::Storage => {
                    storages.push(id.clone());
                    base.storages.push(StorageUnit {
                        id: id2,
                        x,
                        y,
                        invert,
                        max_depth: depth,
                        init_depth,
                        surcharge_depth,
                        inflow,
                        ground,
                        ..StorageUnit::default()
                    });
                }
                _ => {
                    if role == Role::Divider {
                        dividers.push(id.clone());
                    }
                    let ponded_area = a.num(Field::PondedArea).unwrap_or(0.0).max(0.0);
                    base.junctions.push(Manhole {
                        id: id2,
                        x,
                        y,
                        invert,
                        max_depth: depth,
                        init_depth,
                        surcharge_depth,
                        ponded_area,
                        inflow,
                        ground,
                    });
                }
            }
            if let Some(g) = ground.raw {
                let mut p = ElevationProvenance::new(g, ElevationOrigin::Imported, si);
                p.source_name = Some(raw.source.clone());
                base.elevation_provenance.insert(id.clone(), p);
            }
            inverts.insert(id.clone(), invert);
            rep.nodes.push(id.clone());
            id
        })
        .collect();

    let (mut no_curve, mut no_diameter) = (Vec::new(), 0);
    for (i, l) in net.links.iter().enumerate() {
        if i % 4096 == 0 && job.is_cancelled() {
            return Err(GisError::Cancelled);
        }
        let r = &raw.links[l.raw];
        let a = &r.attrs;
        let role = r.role.unwrap_or(Role::Pipe);
        let kind = match role {
            Role::Pump => SwmmElementKind::Pump,
            Role::Orifice => SwmmElementKind::Orifice,
            Role::Weir => SwmmElementKind::Weir,
            Role::Outlet => SwmmElementKind::Outlet,
            Role::Valve => {
                rep.skip("valve links (not available in SWMM)", 1);
                continue;
            }
            _ => SwmmElementKind::Conduit,
        };
        let id = link_ids.take(&r.name, swmm_prefix(kind));
        let (from, to, vertices) = (ids[l.a].clone(), ids[l.b].clone(), l.mid.clone());
        let bore = positive(a.num(Field::Diameter));
        let mut section = XSection::circular(bore.or(o.diameter).unwrap_or(d.diameter));
        if let Some(shape) = a.text(Field::XsectShape).and_then(|s| XsectShape::parse(&s)) {
            let reference = a.text(Field::Curve).unwrap_or_default();
            // A shape without the transect or curve it refers to would make the file unreadable.
            let usable = !shape.uses_reference() || (shape == XsectShape::Custom && base.curve(&reference).is_some());
            if usable {
                section.shape = shape;
                for (g, f) in [(1, Field::Geom2), (2, Field::Geom3), (3, Field::Geom4)] {
                    section.geom[g] = a.num(f).unwrap_or(0.0);
                }
                section.reference = if shape.uses_reference() { reference } else { String::new() };
            } else {
                no_curve.push(id.clone());
            }
        }
        section.barrels = a.num(Field::Barrels).filter(|b| (1.0..=100.0).contains(b)).map_or(1, |b| b as u32);
        let offset =
            |level: Option<f64>, node: &str| level.and_then(|z| base.offset_for_elevation(*inverts.get(node)?, z));
        let end_level =
            |f: Field, z: Option<f64>| a.num(f).or(z.filter(|_| o.z_meaning == ZMeaning::Invert).map(|z| z / mpl));
        let up = offset(end_level(Field::UpInvert, l.z.0).filter(|_| l.first || l.z.0.is_some()), &from);
        let curve = a.text(Field::Curve).filter(|c| base.curve(c).is_some());
        let cd = a.num(Field::DischargeCoeff).or_else(|| a.num(Field::Roughness)).filter(|v| *v > 0.0);
        match kind {
            SwmmElementKind::Pump => {
                if curve.is_none() && a.text(Field::Curve).as_deref() != Some("*") {
                    no_curve.push(id.clone());
                }
                base.pumps.push(SwmmPump {
                    id: id.clone(),
                    from,
                    to,
                    vertices,
                    curve: curve.unwrap_or_else(|| "*".into()),
                    ..SwmmPump::default()
                });
            }
            SwmmElementKind::Orifice => {
                no_diameter += usize::from(bore.is_none());
                if section.shape != XsectShape::RectClosed {
                    section.shape = XsectShape::Circular;
                }
                base.orifices.push(Orifice {
                    id: id.clone(),
                    from,
                    to,
                    vertices,
                    kind: "SIDE".into(),
                    offset: up,
                    discharge_coeff: cd.unwrap_or(0.65),
                    flap_gate: false,
                    open_close_time: 0.0,
                    section,
                });
            }
            SwmmElementKind::Weir => {
                no_diameter += usize::from(bore.is_none());
                if section.shape == XsectShape::Circular {
                    // Weirs need an open rectangle; its length defaults to the opening height.
                    section.shape = XsectShape::RectOpen;
                }
                section.geom[1] = positive(Some(section.geom[1])).unwrap_or(section.geom[0]);
                base.weirs.push(Weir {
                    id: id.clone(),
                    from,
                    to,
                    vertices,
                    kind: "TRANSVERSE".into(),
                    crest_offset: up,
                    discharge_coeff: cd.unwrap_or(if si { 1.84 } else { 3.33 }),
                    flap_gate: false,
                    extra: Vec::new(),
                    section,
                });
            }
            SwmmElementKind::Outlet => match curve {
                Some(c) => base.outlets.push(OutletLink {
                    id: id.clone(),
                    from,
                    to,
                    vertices,
                    offset: up,
                    kind: "TABULAR/DEPTH".into(),
                    params: vec![c],
                    flap_gate: false,
                }),
                None => {
                    rep.skip("outlet links without a rating curve", 1);
                    continue;
                }
            },
            _ => {
                no_diameter += usize::from(bore.is_none() && !section.shape.uses_reference());
                let down =
                    offset(end_level(Field::DownInvert, l.z.1).filter(|_| l.share > 0.999_999 || l.z.1.is_some()), &to);
                base.conduits.push(Conduit {
                    id: id.clone(),
                    from,
                    to,
                    vertices,
                    length: link_length(l, a, mpl),
                    roughness: positive(a.num(Field::Roughness)).or(o.roughness).unwrap_or(d.roughness),
                    in_offset: up,
                    out_offset: down,
                    section,
                    ..Conduit::default()
                });
            }
        }
        rep.links.push(id);
    }

    add_subcatchments(raw, &mut base, crs, &frame, o, &mut rep);
    if rep.nodes.is_empty() && rep.links.is_empty() && rep.subcatchments.is_empty() {
        return Err(nothing_to_import(&rep));
    }
    if let Some(i) = chosen {
        rep.warnings.insert(0, format!("{} was made the outfall because it is the lowest or the only downstream dead end. Check that water leaves the network there.", ids[i]));
    } else if base.outfalls.is_empty() && !base.conduits.is_empty() {
        rep.warnings.insert(
            0,
            "The network has no outfall. Convert the downstream manhole to an outfall before running.".into(),
        );
    }
    if no_z > 0 {
        rep.warnings.push(format!(
            "{no_z} nodes have no elevation in the file; their inverts are 0. Enter inverts before running."
        ));
    }
    if assumed_invert > 0 {
        rep.warnings.push(format!(
            "{assumed_invert} nodes have a ground level but no invert; inverts were placed {} {} below ground until designed or surveyed.",
            crate::util::fmt_trim(d.max_depth, 2), units.length_label()
        ));
    }
    let mut at_outfall: HashMap<&str, usize> = base.outfalls.iter().map(|o| (o.id.as_str(), 0)).collect();
    base.links().flat_map(|l| [l.from, l.to]).for_each(|id| {
        if let Some(n) = at_outfall.get_mut(id) {
            *n += 1;
        }
    });
    let mut crowded: Vec<String> =
        at_outfall.into_iter().filter(|(_, n)| *n > 1).map(|(id, _)| id.to_owned()).collect();
    crowded.sort_unstable();
    rep.warn_ids(
        &crowded,
        "are outfalls with more than one link; SWMM allows one. Join the links at a manhole before the outfall.",
    );
    let uphill = net
        .links
        .iter()
        .filter(|l| levels[l.a].known && levels[l.b].known && levels[l.a].invert < levels[l.b].invert)
        .filter(|l| matches!(raw.links[l.raw].role, None | Some(Role::Pipe)))
        .count();
    if uphill > 0 {
        rep.warnings.push(format!(
            "{uphill} conduits run from a lower to a higher manhole. Reverse them if they were drawn against the flow."
        ));
    }
    // No sewer is 20 m high; the usual cause is a table with millimetres.
    let huge = base.conduits.iter().filter(|c| c.section.geom[0] * mpl > 20.0).count();
    if huge > 0 {
        rep.warnings.insert(0, format!("{huge} conduits are more than 20 m high. The file's diameters are probably in mm or in; import again with those units."));
    }
    if no_diameter > 0 {
        let used = crate::util::fmt_trim(o.diameter.unwrap_or(d.diameter), 3);
        rep.warnings.push(format!(
            "{no_diameter} links have no diameter in the file; {used} {} was used.",
            units.length_label()
        ));
    }
    rep.warn_ids(&no_curve, "need a curve or transect the file does not contain.");
    rep.warn_ids(&storages, "are storage units with the default surface area: enter their real shape.");
    rep.warn_ids(&dividers, "were flow dividers and are now manholes; the file does not contain the dividing rule.");
    node_ids.report("node", &mut rep);
    link_ids.report("link", &mut rep);
    if let Some(c) = crs {
        base.settings.crs.get_or_insert_with(|| c.clone());
        if was_empty {
            base.map_units = Some(if c.is_geographic() { "Degrees" } else { "Meters" }.into());
        }
    }
    if base.title.iter().all(|t| t.trim().is_empty()) {
        base.title = vec![format!("Imported from {}", raw.source)];
    }
    rep.crs = base.settings.crs.clone();
    job.set_progress(1.0);
    Ok(Imported { model: base, report: rep })
}

const fn swmm_prefix(kind: SwmmElementKind) -> &'static str {
    match kind {
        SwmmElementKind::Outfall => "OF-",
        SwmmElementKind::Storage => "SU-",
        SwmmElementKind::Pump => "PMP-",
        SwmmElementKind::Orifice => "OR-",
        SwmmElementKind::Weir => "W-",
        SwmmElementKind::Outlet => "OL-",
        SwmmElementKind::Conduit => "C-",
        _ => "MH-",
    }
}

fn add_subcatchments(
    raw: &RawNetwork,
    base: &mut SwmmModel,
    crs: Option<&Crs>,
    frame: &Frame,
    o: &BuildOptions,
    rep: &mut ImportReport,
) {
    if raw.areas.is_empty() {
        return;
    }
    let si = base.is_si();
    let mut ids = Ids::new(base.subcatchments.iter().map(|s| s.id.as_str()), SwmmModel::MAX_ID, true);
    let names: Vec<String> = base.nodes().map(|n| n.id.to_owned()).collect();
    let points: Vec<Point2> = base.nodes().map(|n| frame.metric(n.pos)).collect();
    let mut grid = PointGrid::sized_for(&points, 1e-3);
    points.iter().for_each(|p| {
        grid.insert(*p);
    });
    let had_gage = !base.rain_gages.is_empty();
    let (mut nearest, mut none) = (0, Vec::new());
    let mut wanted_outlets: Vec<(usize, String)> = Vec::new();
    for a in &raw.areas {
        let mut ring: Vec<Point2> = a.ring.iter().copied().filter(|p| sane(*p)).collect();
        ring.dedup_by(|b, a| frame.metric(*a).distance(frame.metric(*b)) < 1e-6);
        while ring.len() > 1 && frame.metric(ring[0]).distance(frame.metric(ring[ring.len() - 1])) < 1e-6 {
            ring.pop();
        }
        let area = Subcatchment::polygon_area_in_model_units(&ring, si, crs);
        // One square metre is far below anything that drains to a sewer.
        if ring.len() < 3 || !area.is_finite() || area * if si { 1e4 } else { crate::units::ACRE_M2 } < 1.0 {
            rep.skip("polygons without area", 1);
            continue;
        }
        let mut s = Subcatchment::new(ids.take(&a.name, "SC-"), si, base.options.infiltration);
        s.area = positive(a.attrs.num(Field::Area)).unwrap_or(area);
        s.width = positive(a.attrs.num(Field::Width)).unwrap_or_else(|| Subcatchment::suggested_width(s.area, si));
        let pct = |v: Option<f64>, default: f64| v.map_or(default, |v| v.clamp(0.0, 100.0));
        s.imperv_pct = pct(a.attrs.num(Field::ImpervPct).or(o.imperv_pct), s.imperv_pct);
        s.slope_pct = a.attrs.num(Field::SlopePct).or(o.slope_pct).filter(|v| *v >= 0.0).unwrap_or(s.slope_pct);
        s.pct_zero = pct(a.attrs.num(Field::PctZero), s.pct_zero);
        for (f, v) in [
            (Field::NImperv, &mut s.n_imperv),
            (Field::NPerv, &mut s.n_perv),
            (Field::SImperv, &mut s.s_imperv),
            (Field::SPerv, &mut s.s_perv),
        ] {
            *v = a.attrs.num(f).filter(|x| *x >= 0.0).unwrap_or(*v);
        }
        let gage =
            a.attrs.text(Field::RainGage).filter(|g| base.rain_gages.iter().any(|r| r.id.eq_ignore_ascii_case(g)));
        s.rain_gage = gage.unwrap_or_else(|| base.ensure_rain_gage());
        if let Some(out) = a.attrs.text(Field::Outlet) {
            wanted_outlets.push((base.subcatchments.len(), out));
        } else if o.auto_outlet
            && let Some(i) = crate::geometry::polygon_centroid(&ring).and_then(|c| grid.nearest_any(frame.metric(c)))
        {
            s.outlet = names[i].clone();
            nearest += 1;
        } else {
            none.push(s.id.clone());
        }
        s.polygon = ring;
        rep.subcatchments.push(s.id.clone());
        base.subcatchments.push(s);
    }
    // An outlet may be a node or another subcatchment, so all of them must exist first.
    let known: HashMap<String, String> =
        names.iter().chain(&rep.subcatchments).map(|s| (s.to_ascii_uppercase(), s.clone())).collect();
    for (i, out) in wanted_outlets {
        match known.get(&out.to_ascii_uppercase()) {
            Some(id) => base.subcatchments[i].outlet.clone_from(id),
            None => none.push(base.subcatchments[i].id.clone()),
        }
    }
    if nearest > 0 {
        rep.warnings.push(format!("{nearest} subcatchments drain to the nearest node, because the file names no outlet. Check them on the map."));
    }
    rep.warn_ids(&none, "have no outlet: choose the node that receives their runoff.");
    if !had_gage && !base.rain_gages.is_empty() {
        rep.warnings
            .push("A rain gage with an example storm was added. Replace it with the local design storm.".into());
    }
    ids.report("subcatchment", rep);
}

/// Shape of a role, or the default role of a shape when the wanted one does not fit.
pub(crate) fn role_for(wanted: Option<Role>, shape: Shape) -> Role {
    wanted.filter(|r| r.shape() == shape).unwrap_or(Role::default_for(shape))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn additions_join_the_existing_network() {
        use super::super::topology::{RawLink, Vertex};
        use crate::epanet::model::HeadlossFormula;
        let mut base = EpanetModel::new_project(crate::units::FlowUnit::Lps, HeadlossFormula::HazenWilliams);
        base.junctions =
            vec![Junction::new("A", Point2::new(0.0, 0.0), 5.0), Junction::new("B", Point2::new(100.0, 0.0), 6.0)];
        base.pipes =
            vec![Pipe { id: "P1".into(), start: "A".into(), end: "B".into(), length: 123.0, ..Pipe::default() }];
        let line = |p: [(f64, f64); 2]| RawLink {
            path: p.map(|(x, y)| Vertex { p: Point2::new(x, y), z: None }).to_vec(),
            ..RawLink::default()
        };
        let raw = RawNetwork {
            links: vec![line([(100.4, 0.0), (100.0, 60.0)]), line([(100.0, 0.0), (0.0, 0.0)])],
            source: "ek.dxf".into(),
            ..RawNetwork::default()
        };
        let r = to_epanet(raw, base, None, &BuildOptions::default(), &Job::default(), ImportReport::default()).unwrap();
        assert_eq!(
            (r.model.junctions.len(), r.model.pipes.len(), r.report.links.as_slice()),
            (3, 2, &["P2".to_owned()][..])
        );
        assert_eq!((r.model.pipes[0].length, r.model.pipes[1].start.as_str()), (123.0, "B"));
        assert_eq!(r.report.skipped["lines drawn twice"], 1);
    }

    #[test]
    fn outfall_problems_are_reported() {
        use super::super::topology::{RawLink, Vertex};
        let node = |name: &str, x: f64, y: f64, z: f64, role| RawNode {
            role: Some(role),
            name: name.into(),
            at: Point2::new(x, y),
            z: Some(z),
            ..RawNode::default()
        };
        let line = |p: [(f64, f64); 2]| RawLink {
            path: p.map(|(x, y)| Vertex { p: Point2::new(x, y), z: None }).to_vec(),
            ..RawLink::default()
        };
        let raw = RawNetwork {
            nodes: vec![
                node("A", 0.0, 0.0, 10.0, Role::Junction),
                node("O", 50.0, 0.0, 9.0, Role::Outfall),
                node("B", 100.0, 0.0, 10.0, Role::Junction),
            ],
            links: vec![line([(0.0, 0.0), (50.0, 0.0)]), line([(50.0, 0.0), (100.0, 0.0)])],
            ..RawNetwork::default()
        };
        let base = SwmmModel::new_project(crate::swmm::model::SwmmFlowUnit::Lps);
        let r = to_swmm(raw, base, None, &BuildOptions::default(), &Job::default(), ImportReport::default()).unwrap();
        assert!(r.report.warnings.iter().any(|w| w.starts_with("O are outfalls")), "{:?}", r.report.warnings);
        assert!(
            r.report.warnings.iter().any(|w| w.starts_with("1 conduits run from a lower")),
            "{:?}",
            r.report.warnings
        );
    }
}
