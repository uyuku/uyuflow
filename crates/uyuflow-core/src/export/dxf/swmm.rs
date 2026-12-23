//! Drawing contents of a drainage network.

use std::collections::BTreeMap;

use super::symbols::{self as s, Block};
use super::writer::Attr;
use super::*;
use crate::export::boq;
use crate::swmm::model::slope_of;
use crate::swmm::{
    OutfallKind, SwmmElementKind as Kind, SwmmLinkParameter as LinkP, SwmmNodeParameter as NodeP, SwmmNodeView,
    XSection, XsectShape,
};

/// Height, or width × height, in millimetres or inches; name of the shape for tabulated sections.
fn size_text(x: &XSection, k: f64, unit: &str) -> String {
    let n = |v: f64| fmt_trim(v * k, 1);
    let suffix = if unit == "mm" { String::new() } else { format!(" {unit}") };
    let barrels = if x.barrels > 1 { format!("{}×", x.barrels) } else { String::new() };
    match x.shape {
        s if s.is_round() => format!("{barrels}Ø{}{suffix}", n(x.geom[0])),
        s if s.uses_reference() && !x.reference.is_empty() => format!("{barrels}{}", x.reference),
        _ if x.geom[1] > 0.0 => format!("{barrels}{}×{}{suffix}", n(x.geom[1]), n(x.geom[0])),
        _ => format!("{barrels}{} {}{suffix}", x.shape, n(x.geom[0])),
    }
}

pub(super) fn scene(m: &SwmmModel, r: Option<&SwmmResults>, frame: &Frame, o: &DxfOptions) -> Result<Scene, DxfError> {
    let mut notes = Vec::new();
    let nodes = positions(m.nodes().map(|n| (n.id, n.pos)), frame, &mut notes);
    let areas: Vec<Area> = m
        .subcatchments
        .iter()
        .filter(|c| o.subcatchments && c.polygon.len() >= 3)
        .map(|c| {
            let size = format!("{} {}", fmt_trim(c.area, 2), m.options.flow_units.area_label());
            let detail = format!("{size}  {} % impervious", fmt_trim(c.imperv_pct, 1));
            Area {
                points: frame.map_all(&c.polygon),
                label: vec![vec![c.id.clone(), detail], vec![c.id.clone(), size], vec![c.id.clone()]],
                outlet: nodes.get(c.outlet.as_str()).copied(),
            }
        })
        .filter(|a| a.points.len() >= 3)
        .collect();
    if nodes.is_empty() && areas.is_empty() {
        return Err(DxfError::Empty);
    }
    let undrawn: Vec<&str> = m.subcatchments.iter().filter(|c| c.polygon.len() < 3).map(|c| c.id.as_str()).collect();
    if o.subcatchments && !undrawn.is_empty() {
        notes.push(format!("Subcatchments without an outline are not drawn: {}.", list(&undrawn)));
    }

    let q = m.options.flow_units;
    let (len, si) = (q.length_label(), q.is_si());
    // Section sizes are printed in mm or inches.
    let (size_k, size_unit) = if si { (1000.0, "mm") } else { (12.0, "in") };
    let view = usable_period(o.results, r.map(SwmmResults::periods), &mut notes);
    let shown = view.zip(r);
    let node_kind = view.and_then(|v| v.nodes).filter(|k| {
        let ok = *k != NodeResult::Pressure;
        if !ok {
            notes.push(format!("{k} is not a result of a drainage network; nodes are not coloured."));
        }
        ok
    });
    let link_kind = view.and_then(|v| v.links).filter(|k| {
        let ok = *k != LinkResult::UnitHeadloss;
        if !ok {
            notes.push(format!("{k} is not a result of a drainage network; conduits are not coloured."));
        }
        ok
    });
    let node_value = |id: &str, kind: NodeResult| {
        let (v, r) = shown?;
        let p = match kind {
            NodeResult::Head => NodeP::Head,
            NodeResult::Flooding => NodeP::Flooding,
            _ => NodeP::Depth,
        };
        pick(r.node_series(p), r.node_idx(id), v.period, false)
    };
    let link_value = |id: &str, kind: LinkResult| {
        let (v, r) = shown?;
        let i = r.link_idx(id)?;
        match kind {
            LinkResult::Flow => pick(r.link_series(LinkP::Flow), Some(i), v.period, false),
            LinkResult::Fullness => {
                let full = r.link_full_depth.get(i).copied().filter(|d| *d > 0.0)?;
                pick(r.link_series(LinkP::Depth), Some(i), v.period, false).map(|d| d / full)
            }
            _ => pick(r.link_series(LinkP::Velocity), Some(i), v.period, false),
        }
    };
    let print = view.is_some_and(|v| v.labels);
    let level = |v: f64| format!("{v:.2}");

    let mut symbols: Vec<Symbol> = Vec::with_capacity(m.node_count());
    let (mut ground_known, mut rim_used) = (false, false);
    let kinds: HashMap<&str, &OutfallKind> = m.outfalls.iter().map(|f| (f.id.as_str(), &f.kind)).collect();
    for n in m.nodes() {
        let Some(at) = nodes.get(n.id) else { continue };
        let (block, layer) = match n.kind {
            Kind::Outfall => (Block::Outfall, &s::OUTFALLS),
            Kind::Storage => (Block::Storage, &s::STORAGES),
            Kind::Divider => (Block::Divider, &s::DIVIDERS),
            _ => (Block::Manhole, &s::MANHOLES),
        };
        let SwmmNodeView { ground, invert, .. } = n;
        let text = |v: Option<f64>| v.map(|v| fmt_trim(v, 3)).unwrap_or_default();
        let mut attrs = vec![
            Attr::new("ID", "Name", n.id),
            Attr::new("INVERT", format!("Invert level ({len})"), fmt_trim(invert, 3)),
        ];
        attrs.push(Attr::new("GROUND", format!("Ground level ({len})"), text(ground.raw)));
        match kinds.get(n.id).filter(|_| n.kind == Kind::Outfall) {
            Some(k) => attrs.push(Attr::new("TYPE", "Boundary", k.keyword())),
            None => {
                attrs.push(Attr::new("RIM", format!("Rim level ({len})"), text(n.rim())));
                attrs.push(Attr::new("DEPTH", format!("Greatest depth ({len})"), text(n.max_depth)));
            }
        }
        // The surveyed ground when known, otherwise the rim, under its own name.
        let top = match (ground.raw, n.rim()) {
            (Some(g), _) => {
                ground_known = true;
                Some(format!("GL {}", level(g)))
            }
            (None, Some(z)) => {
                rim_used = true;
                Some(format!("RL {}", level(z)))
            }
            _ => None,
        };
        let id_line = o.node_labels.id.then(|| n.id.to_owned());
        let levels = |v: Option<String>| v.filter(|_| o.node_labels.levels);
        let il = Some(format!("IL {}", level(invert)));
        let result =
            print.then(|| node_value(n.id, NodeResult::Depth)).flatten().map(|d| format!("D {} {len}", num3(d)));
        let label = [
            vec![id_line.clone(), levels(top), levels(il.clone()), result.clone()],
            vec![id_line.clone(), levels(il)],
            vec![id_line.or(result)],
        ];
        symbols.push(Symbol {
            block,
            layer,
            at: *at,
            attrs,
            label: label.into_iter().map(|l| l.into_iter().flatten().collect()).collect(),
            prominent: n.kind != Kind::Junction,
            value: node_kind.and_then(|k| node_value(n.id, k)),
        });
    }
    for g in &m.rain_gages {
        if let Some(at) = g.position.map(|p| frame.map(p)).filter(|p| p.is_finite()) {
            let attrs = vec![Attr::new("ID", "Name", &g.id), Attr::new("FORMAT", "Rain format", &g.format)];
            let label = vec![vec![g.id.clone()]];
            symbols.push(Symbol {
                block: Block::RainGage,
                layer: &s::RAINGAGES,
                at,
                attrs,
                label,
                prominent: true,
                value: None,
            });
        }
    }

    let inverts: HashMap<&str, f64> = m.nodes().map(|n| (n.id, n.invert)).collect();
    let mut sizes: BTreeMap<(i64, String), usize> = BTreeMap::new();
    let size_key = |x: &XSection| ((x.geom[0] * size_k * 10.0).round() as i64, size_text(x, size_k, size_unit));
    for c in m.conduits.iter().filter(|c| !c.section.shape.is_open()) {
        sizes.insert(size_key(&c.section), 0);
    }
    let count = sizes.len();
    sizes.values_mut().enumerate().for_each(|(i, v)| *v = i);

    let arrow = |id: &str| match shown {
        Some(_) => link_value(id, LinkResult::Flow).filter(|f| f.abs() > 1e-6).map(|f| f > 0.0),
        None => Some(true),
    };
    let value = |id: &str| link_kind.and_then(|k| link_value(id, k)).map(f64::abs);
    let result_text = |id: &str| {
        let flow = print.then(|| link_value(id, LinkResult::Flow)).flatten()?;
        let mut t = format!("{} {}", num3(flow), q.label());
        if let Some(v) = link_value(id, LinkResult::Velocity) {
            t += &format!("  {} {}", num3(v), q.velocity_label());
        }
        if let Some(v) = link_value(id, LinkResult::Fullness) {
            t += &format!("  d/D {}", fmt_trim(v, 2));
        }
        Some(t)
    };

    let (mut edges, mut broken) = (Vec::new(), Vec::new());
    let (mut materials, mut offsets, mut channels, mut forced) = (false, false, false, false);
    for c in &m.conduits {
        let points = route(&nodes, &c.from, &c.to, &c.vertices, frame);
        let (Some(from), Some(to), false) =
            (inverts.get(c.from.as_str()), inverts.get(c.to.as_str()), points.is_empty())
        else {
            broken.push(c.id.clone());
            continue;
        };
        let (up, down) = (m.offset_elevation(*from, c.in_offset), m.offset_elevation(*to, c.out_offset));
        let slope = slope_of(up - down, c.length);
        let x = &c.section;
        let (open, force) = (x.shape.is_open(), x.shape == XsectShape::ForceMain);
        channels |= open;
        forced |= force;
        let mm = x.height() * q.meters_per_length() * 1000.0;
        let design = &m.settings.design;
        let material = match x.shape {
            XsectShape::ForceMain => design.main_material(mm).map(|x| &x.label),
            _ if x.shape.is_round() => design.sewer_material(mm).map(|x| &x.label),
            _ => None,
        };
        let material = material.cloned().unwrap_or_default();
        let w = o.pipe_labels;
        let dropped = (up - from).abs() > 5e-4 || (down - to).abs() > 5e-4;
        materials |= w.material && !material.is_empty();
        offsets |= w.slope && dropped;
        let size = size_text(x, size_k, size_unit);
        let slope_text = slope.map(|s| format!("S {} %", fmt_trim(s * 100.0, 2))).unwrap_or_default();
        let parts = [
            (w.id, c.id.clone()),
            (w.diameter, size.clone()),
            (w.length, format!("L {} {len}", fmt_trim(c.length, 1))),
            (w.slope, slope_text),
            (w.slope && dropped, format!("IL {}/{}", level(up), level(down))),
            (w.material, material),
        ];
        let data = vec![
            format!("ID={}", c.id),
            "TYPE=Conduit".into(),
            format!("FROM={}", c.from),
            format!("TO={}", c.to),
            format!("SHAPE={}", x.shape),
            format!("SIZE={size} {}", if si && x.reference.is_empty() { "mm" } else { "" }).trim_end().to_owned(),
            format!("LENGTH={} {len}", fmt_trim(c.length, 3)),
            format!("MANNING_N={}", fmt_trim(c.roughness, 5)),
            format!("INVERT_UP={} {len}", fmt_trim(up, 3)),
            format!("INVERT_DOWN={} {len}", fmt_trim(down, 3)),
        ];
        let layer = if open {
            s::CHANNELS.clone()
        } else if o.layers_by_diameter {
            let name = if si && x.reference.is_empty() { format!("{size} mm") } else { size };
            size_layer(name.trim_start_matches('Ø'), sizes.get(&size_key(x)).copied().unwrap_or(0), count)
        } else if force {
            s::FORCE_MAINS.clone()
        } else {
            s::MAINS.clone()
        };
        edges.push(Edge {
            layer,
            points,
            dashed: false,
            device: None,
            label: shorten(&parts, &[5, 4, 2, 3, 1]),
            result: result_text(&c.id),
            arrow: arrow(&c.id),
            value: value(&c.id),
            data,
            length_m: Some(c.length * q.meters_per_length()),
            main_mm: (!open).then_some(mm),
        });
    }
    let mut device = |id: &str,
                      from: &str,
                      to: &str,
                      vertices: &[Point2],
                      block,
                      layer: &'static Layer,
                      detail: String,
                      extra: Vec<Attr>| {
        let points = route(&nodes, from, to, vertices, frame);
        if points.is_empty() {
            broken.push(id.to_owned());
            return;
        }
        let mut attrs = vec![Attr::new("ID", "Name", id)];
        attrs.extend(extra);
        let flow =
            print.then(|| link_value(id, LinkResult::Flow)).flatten().map(|f| format!("Q {} {}", num3(f), q.label()));
        let full = [id.to_owned(), detail].into_iter().filter(|t| !t.is_empty()).chain(flow).collect();
        edges.push(Edge {
            layer: layer.clone(),
            points,
            dashed: false,
            device: Some(Device { block, layer, attrs, label: vec![full, vec![id.to_owned()]] }),
            label: Vec::new(),
            result: None,
            arrow: None,
            value: value(id),
            data: vec![format!("ID={id}"), format!("FROM={from}"), format!("TO={to}")],
            length_m: None,
            main_mm: None,
        });
    };
    let size = |x: &XSection| size_text(x, size_k, size_unit);
    for p in &m.pumps {
        let curve = if p.curve == "*" { "ideal pump" } else { p.curve.as_str() };
        let extra = vec![
            Attr::new("CURVE", "Pump curve", curve),
            Attr::new("STARTUP", format!("Start-up depth ({len})"), fmt_trim(p.startup_depth, 3)),
            Attr::new("SHUTOFF", format!("Shut-off depth ({len})"), fmt_trim(p.shutoff_depth, 3)),
        ];
        device(&p.id, &p.from, &p.to, &p.vertices, Block::Pump, &s::PUMPS, String::new(), extra);
    }
    for l in &m.orifices {
        let extra = vec![
            Attr::new("TYPE", "Type", &l.kind),
            Attr::new("SIZE", format!("Size ({size_unit})"), size(&l.section)),
        ];
        device(&l.id, &l.from, &l.to, &l.vertices, Block::Orifice, &s::ORIFICES, size(&l.section), extra);
    }
    for l in &m.weirs {
        let extra = vec![
            Attr::new("TYPE", "Type", &l.kind),
            Attr::new("SIZE", format!("Size ({size_unit})"), size(&l.section)),
        ];
        device(&l.id, &l.from, &l.to, &l.vertices, Block::Weir, &s::WEIRS, size(&l.section), extra);
    }
    for l in &m.outlets {
        let extra = vec![Attr::new("TYPE", "Rating", &l.kind)];
        device(&l.id, &l.from, &l.to, &l.vertices, Block::Outlet, &s::OUTLETS, String::new(), extra);
    }
    if !broken.is_empty() {
        notes.push(format!("Not drawn, an end node is missing: {}.", list(&broken)));
    }

    let mut keys = vec![
        ("Ø", format!("diameter, {size_unit}")),
        ("W×H", format!("width × height of other sections, {size_unit}")),
        ("L", format!("length used in the hydraulic model, {len}")),
        ("S", "slope, positive when falling in the drawn direction".to_owned()),
        ("IL", format!("invert level, {len}")),
    ];
    if offsets {
        keys.push((
            "IL a/b",
            format!("conduit inverts at its start and end, {len}, where they differ from the manholes"),
        ));
    }
    if ground_known {
        keys.push(("GL", format!("ground level, {len}")));
    }
    if rim_used {
        keys.push(("RL", format!("rim level of the model, {len}, where no ground level was entered")));
    }
    if print {
        keys.push(("D", format!("water depth, {len}")));
        keys.push(("Q", format!("flow, {}", q.label())));
        keys.push(("d/D", "flow depth over full depth".into()));
    }
    if materials {
        notes.push("Pipe materials are those the design basis assigns to each diameter, not surveyed ones.".into());
    }
    if o.flow_arrows && shown.is_none() {
        notes.push("Flow arrows show the direction in which conduits were entered, not simulated flow.".into());
    }
    if channels {
        notes.push("Open channels and natural sections are drawn as lines on their own layer.".into());
    }
    if forced && o.layers_by_diameter {
        notes.push("Force mains are on the layers of their size.".into());
    }
    notes.extend(elevation_notes(&m.elevation_metadata));
    let title = |name: &str, unit: &str| if unit.is_empty() { name.to_owned() } else { format!("{name}, {unit}") };
    let link_classes = link_kind.and_then(|k| {
        let unit = match k {
            LinkResult::Flow => q.label(),
            LinkResult::Fullness => "",
            _ => q.velocity_label(),
        };
        Classes::new(title(k.as_str(), unit), edges.iter().filter_map(|e| e.value))
    });
    let node_classes = node_kind.and_then(|k| {
        let unit = if k == NodeResult::Flooding { q.label() } else { len };
        Classes::new(title(k.as_str(), unit), symbols.iter().filter_map(|s| s.value))
    });
    Ok(Scene {
        engine: "SWMM 5.2",
        subject: "Drainage network, plan",
        symbols,
        edges,
        areas,
        texts: Vec::new(),
        keys,
        notes,
        result_time: shown.map(|(v, r)| match v.period {
            Some(p) => format!("Results at {}", r.time_label(p)),
            None => format!("Greatest values of the run ({} periods)", r.periods()),
        }),
        link_classes,
        node_classes,
        boq: o.boq.then(|| boq::for_swmm(m, &m.settings.design, &m.settings.rates)),
    })
}
