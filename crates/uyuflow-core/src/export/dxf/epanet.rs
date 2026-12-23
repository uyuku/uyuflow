//! Drawing contents of a water supply network.

use std::collections::BTreeMap;

use super::symbols::{self as s, Block};
use super::writer::Attr;
use super::*;
use crate::epanet::{PipeStatus, PumpStatus, ValveStatus, ValveType};
use crate::export::boq;

pub(super) fn scene(
    m: &EpanetModel,
    r: Option<&EpanetResults>,
    frame: &Frame,
    o: &DxfOptions,
) -> Result<Scene, DxfError> {
    let mut notes = Vec::new();
    let nodes = positions(m.nodes().map(|n| (n.id, n.pos)), frame, &mut notes);
    if nodes.is_empty() {
        return Err(DxfError::Empty);
    }
    let q = m.hydraulics.flow_units;
    let (len, dia, p_unit) = (q.length_label(), q.diameter_label(), m.hydraulics.pressure_unit().label());
    let view = usable_period(o.results, r.map(EpanetResults::periods), &mut notes);
    let shown = view.zip(r);
    let level = |v: f64| format!("{v:.2}");

    // Node results: colour value and printed pressure.
    let node_kind = view.and_then(|v| v.nodes).filter(|k| {
        let ok = matches!(k, NodeResult::Pressure | NodeResult::Head);
        if !ok {
            notes.push(format!("{k} is not a result of a water supply network; nodes are not coloured."));
        }
        ok
    });
    let link_kind = view.and_then(|v| v.links).filter(|k| {
        let ok = *k != LinkResult::Fullness;
        if !ok {
            notes.push(format!("{k} is not a result of a water supply network; pipes are not coloured."));
        }
        ok
    });
    let node_value = |id: &str, kind: NodeResult| {
        let (v, r) = shown?;
        let series = if kind == NodeResult::Head { &r.head } else { &r.pressure };
        pick(series, r.node_idx(id), v.period, kind == NodeResult::Pressure)
    };
    let link_value = |id: &str, kind: LinkResult| {
        let (v, r) = shown?;
        let series = match kind {
            LinkResult::Flow => &r.flow,
            LinkResult::Velocity => &r.velocity,
            _ => &r.unit_headloss,
        };
        pick(series, r.link_idx(id), v.period, false)
    };
    let print = view.is_some_and(|v| v.labels);

    let mut symbols = Vec::new();
    let mut add = |block, layer, id: &str, attrs, level_text: String, prominent, pressure: bool| {
        let Some(at) = nodes.get(id) else { return };
        let result = (print && pressure).then(|| node_value(id, NodeResult::Pressure)).flatten();
        let result = result.map(|p| format!("P {} {p_unit}", num3(p)));
        let (id_line, level_line) =
            (o.node_labels.id.then(|| id.to_owned()), o.node_labels.levels.then_some(level_text));
        let label = [
            vec![id_line.clone(), level_line, result.clone()],
            vec![id_line.clone(), result.clone()],
            vec![id_line.or(result)],
        ];
        symbols.push(Symbol {
            block,
            layer,
            at: *at,
            attrs,
            label: label.into_iter().map(|l| l.into_iter().flatten().collect()).collect(),
            prominent,
            value: node_kind.and_then(|k| node_value(id, k)),
        });
    };
    for j in &m.junctions {
        let attrs = vec![
            Attr::new("ID", "Name", &j.id),
            Attr::new("ELEVATION", format!("Elevation ({len})"), fmt_trim(j.elevation, 3)),
            Attr::new("DEMAND", format!("Base demand ({})", q.label()), fmt_trim(j.base_demand(), 4)),
            Attr::new("TAG", "Tag", &j.tag),
        ];
        add(Block::Junction, &s::JUNCTIONS, &j.id, attrs, format!("EL {}", level(j.elevation)), false, true);
    }
    for v in &m.reservoirs {
        let attrs = vec![
            Attr::new("ID", "Name", &v.id),
            Attr::new("HEAD", format!("Total head ({len})"), fmt_trim(v.head, 3)),
            Attr::new("TAG", "Tag", &v.tag),
        ];
        add(Block::Reservoir, &s::RESERVOIRS, &v.id, attrs, format!("H {}", level(v.head)), true, false);
    }
    for t in &m.tanks {
        let attrs = vec![
            Attr::new("ID", "Name", &t.id),
            Attr::new("BOTTOM", format!("Bottom elevation ({len})"), fmt_trim(t.elevation, 3)),
            Attr::new("MIN_LEVEL", format!("Minimum level ({len})"), fmt_trim(t.min_level, 3)),
            Attr::new("MAX_LEVEL", format!("Maximum level ({len})"), fmt_trim(t.max_level, 3)),
            Attr::new("DIAMETER", format!("Diameter ({len})"), fmt_trim(t.diameter, 3)),
            Attr::new("TAG", "Tag", &t.tag),
        ];
        let levels = format!(
            "EL {}  WL {} to {}",
            level(t.elevation),
            level(t.elevation + t.min_level),
            level(t.elevation + t.max_level)
        );
        add(Block::Tank, &s::TANKS, &t.id, attrs, levels, true, false);
    }

    // Millimetres of every pipe size in use, for the layers.
    let to_mm = q.mm_per_diameter();
    let mut sizes: BTreeMap<i64, usize> =
        m.pipes.iter().map(|p| ((p.diameter * to_mm * 10.0).round() as i64, 0)).collect();
    let count = sizes.len();
    sizes.values_mut().enumerate().for_each(|(i, v)| *v = i);

    let result_text = |id: &str| {
        let flow = print.then(|| link_value(id, LinkResult::Flow)).flatten()?;
        let mut t = format!("{} {}", num3(flow.abs()), q.label());
        for k in [LinkResult::Velocity, LinkResult::UnitHeadloss] {
            let unit = if k == LinkResult::Velocity { q.velocity_label() } else { q.unit_headloss_label() };
            if (k == LinkResult::Velocity || link_kind == Some(k))
                && let Some(v) = link_value(id, k)
            {
                t += &format!("  {} {unit}", num3(v));
            }
        }
        Some(t)
    };
    let arrow = |id: &str| link_value(id, LinkResult::Flow).filter(|f| f.abs() > 1e-6).map(|f| f > 0.0);
    let value = |id: &str| link_kind.and_then(|k| link_value(id, k)).map(f64::abs);

    let (mut edges, mut broken, mut materials) = (Vec::new(), Vec::new(), false);
    for p in &m.pipes {
        let points = route(&nodes, &p.start, &p.end, &p.vertices, frame);
        if points.is_empty() {
            broken.push(p.id.clone());
            continue;
        }
        let mm = p.diameter * to_mm;
        let material = m.settings.design.main_material(mm).map_or("", |x| x.label.as_str());
        let size = if q.is_si() {
            format!("Ø{}", fmt_trim(p.diameter, 1))
        } else {
            format!("Ø{} {dia}", fmt_trim(p.diameter, 2))
        };
        let w = o.pipe_labels;
        let state = match p.status {
            PipeStatus::Open => "",
            PipeStatus::Closed => "closed",
            PipeStatus::CheckValve => "CV",
        };
        let parts = [
            (w.id, p.id.clone()),
            (w.diameter, size),
            (w.length, format!("L {} {len}", fmt_trim(p.length, 1))),
            (w.material, material.to_owned()),
            (w.id || w.diameter, state.to_owned()),
        ];
        materials |= w.material && !material.is_empty();
        let mut data = vec![
            format!("ID={}", p.id),
            "TYPE=Pipe".into(),
            format!("FROM={}", p.start),
            format!("TO={}", p.end),
            format!("DIAMETER={} {dia}", fmt_trim(p.diameter, 3)),
            format!("LENGTH={} {len}", fmt_trim(p.length, 3)),
            format!("ROUGHNESS={} ({})", fmt_trim(p.roughness, 5), m.hydraulics.headloss),
            format!("STATUS={}", p.status),
        ];
        data.extend((!p.tag.is_empty()).then(|| format!("TAG={}", p.tag)));
        let rank = sizes.get(&((mm * 10.0).round() as i64)).copied().unwrap_or(0);
        edges.push(Edge {
            layer: if o.layers_by_diameter {
                size_layer(&format!("{} {dia}", fmt_trim(p.diameter, 1)), rank, count)
            } else {
                s::MAINS.clone()
            },
            points,
            dashed: p.status == PipeStatus::Closed,
            device: None,
            label: shorten(&parts, &[3, 2, 1, 4]),
            result: result_text(&p.id),
            arrow: arrow(&p.id),
            value: value(&p.id),
            data,
            length_m: Some(p.length * q.meters_per_length()),
            main_mm: Some(mm),
        });
    }
    let mut device = |id: &str, from: &str, to: &str, vertices: &[Point2], d: Device| {
        let points = route(&nodes, from, to, vertices, frame);
        if points.is_empty() {
            broken.push(id.to_owned());
            return;
        }
        edges.push(Edge {
            layer: d.layer.clone(),
            points,
            dashed: false,
            device: Some(d),
            label: Vec::new(),
            result: None,
            arrow: None,
            value: value(id),
            data: vec![format!("ID={id}"), format!("FROM={from}"), format!("TO={to}")],
            length_m: None,
            main_mm: None,
        });
    };
    let flow_line = |id: &str| {
        print.then(|| link_value(id, LinkResult::Flow)).flatten().map(|f| format!("Q {} {}", num3(f), q.label()))
    };
    for p in &m.pumps {
        let state = match p.status {
            PumpStatus::Open => "open".to_owned(),
            PumpStatus::Closed => "closed".to_owned(),
            PumpStatus::Speed(v) => format!("speed {}", fmt_trim(v, 3)),
        };
        let power =
            p.power.map(|v| format!("{} {}", fmt_trim(v, 3), if q.is_si() { "kW" } else { "hp" })).unwrap_or_default();
        let attrs = vec![
            Attr::new("ID", "Name", &p.id),
            Attr::new("CURVE", "Head curve", &p.head_curve),
            Attr::new("POWER", "Constant power", power),
            Attr::new("STATUS", "Initial status", state),
            Attr::new("TAG", "Tag", &p.tag),
        ];
        let full = std::iter::once(p.id.clone()).chain(flow_line(&p.id)).collect();
        let label = vec![full, vec![p.id.clone()]];
        device(&p.id, &p.start, &p.end, &p.vertices, Device { block: Block::Pump, layer: &s::PUMPS, attrs, label });
    }
    for v in &m.valves {
        let setting = match (v.status, v.kind) {
            (ValveStatus::Open, _) => "fully open".to_owned(),
            (ValveStatus::Closed, _) => "closed".to_owned(),
            (_, ValveType::Prv | ValveType::Psv | ValveType::Pbv) => format!("{} {p_unit}", fmt_trim(v.setting, 3)),
            (_, ValveType::Fcv) => format!("{} {}", fmt_trim(v.setting, 3), q.label()),
            (_, ValveType::Tcv) => format!("K {}", fmt_trim(v.setting, 3)),
            (_, ValveType::Pcv) => format!("{} % open", fmt_trim(v.setting, 1)),
            (_, ValveType::Gpv) => format!("curve {}", v.curve),
        };
        let attrs = vec![
            Attr::new("ID", "Name", &v.id),
            Attr::new("TYPE", "Type", v.kind.as_str()),
            Attr::new("DIAMETER", format!("Diameter ({dia})"), fmt_trim(v.diameter, 3)),
            Attr::new("SETTING", "Setting", &setting),
            Attr::new("TAG", "Tag", &v.tag),
        ];
        let detail = format!("{} Ø{}  {setting}", v.kind, fmt_trim(v.diameter, 1));
        let full = [v.id.clone(), detail.clone()].into_iter().chain(flow_line(&v.id)).collect();
        let label = vec![full, vec![v.id.clone(), detail], vec![format!("{} {}", v.kind, v.id)]];
        device(&v.id, &v.start, &v.end, &v.vertices, Device { block: Block::Valve, layer: &s::VALVES, attrs, label });
    }
    if !broken.is_empty() {
        notes.push(format!("Not drawn, an end node is missing: {}.", list(&broken)));
    }

    let mut keys = vec![
        ("Ø", format!("pipe diameter as used in the hydraulic model, {dia}")),
        ("L", format!("length used in the hydraulic model, {len}")),
        ("EL", format!("elevation, {len}")),
    ];
    if !m.reservoirs.is_empty() {
        keys.push(("H", format!("total head of a reservoir, {len}")));
    }
    if !m.tanks.is_empty() {
        keys.push(("WL", format!("lowest and highest water level of a tank, {len}")));
    }
    if m.pipes.iter().any(|p| p.status == PipeStatus::CheckValve) {
        keys.push(("CV", "check valve in the pipe".into()));
    }
    if print {
        keys.push(("P", format!("pressure, {p_unit}")));
        keys.push(("Q", format!("flow, {}", q.label())));
    }
    if materials {
        notes.push("Pipe materials are those the design basis assigns to each diameter, not surveyed ones.".into());
    }
    if o.flow_arrows && shown.is_none() {
        notes.push("Flow directions are not shown: they are known only from simulation results.".into());
    }
    notes.extend(elevation_notes(&m.elevation_metadata));
    let title = |name: &str, unit: &str| if unit.is_empty() { name.to_owned() } else { format!("{name}, {unit}") };
    let link_classes = link_kind.and_then(|k| {
        let unit = match k {
            LinkResult::Flow => q.label(),
            LinkResult::Velocity => q.velocity_label(),
            _ => q.unit_headloss_label(),
        };
        Classes::new(title(k.as_str(), unit), edges.iter().filter_map(|e| e.value))
    });
    let node_classes = node_kind.and_then(|k| {
        let unit = if k == NodeResult::Head { len } else { p_unit };
        Classes::new(title(k.as_str(), unit), symbols.iter().filter_map(|s| s.value))
    });
    Ok(Scene {
        engine: "EPANET 2.3",
        subject: "Water supply network, plan",
        symbols,
        edges,
        areas: Vec::new(),
        texts: m
            .labels
            .iter()
            .map(|l| (frame.map(Point2::new(l.x, l.y)), l.text.clone()))
            .filter(|t| t.0.is_finite())
            .collect(),
        keys,
        notes,
        result_time: shown.map(|(v, r)| match v.period {
            Some(p) => format!("Results at {}", r.time_label(p)),
            None => format!("Extremes of the run ({} periods): least pressure, greatest of all others", r.periods()),
        }),
        link_classes,
        node_classes,
        boq: o.boq.then(|| boq::for_epanet(m, &m.settings.design, &m.settings.rates)),
    })
}
