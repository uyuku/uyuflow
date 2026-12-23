//! Edits made on the map. Each is one undo step.

use std::collections::HashSet;

use openbridge_egui::Severity;
use uyuflow_core::epanet::model as ep;
use uyuflow_core::geometry::{BBox, Point2};
use uyuflow_core::swmm::model as sw;

use crate::canvas::insertion_point;
use crate::document::Model;
use crate::element::{Element, Kind};
use crate::state::State;

pub fn is_movable(k: Kind) -> bool {
    k.is_node() || matches!(k, Kind::Label | Kind::RainGage)
}

/// Moves the selected nodes, marks and areas, and the bends between moved nodes.
pub fn move_selection(s: &mut State, dx: f64, dy: f64) {
    if dx == 0.0 && dy == 0.0 {
        return;
    }
    let nodes: HashSet<String> = s.doc.selection.iter().filter(|e| e.kind.is_node()).map(|e| e.id.clone()).collect();
    let marks: HashSet<(Kind, String)> =
        s.doc.selection.iter().filter(|e| !e.kind.is_node() && !e.kind.is_link()).map(|e| (e.kind, e.id.clone())).collect();
    let shift = |p: Point2| Point2::new(p.x + dx, p.y + dy);
    let key = Some("drag");
    s.doc.edit_epanet_merged("Move", key, |m| {
        let targets: Vec<_> = m.nodes().filter(|n| nodes.contains(n.id)).map(|n| (n.id.to_owned(), shift(n.pos))).collect();
        targets.iter().for_each(|(id, to)| _ = m.set_node_position(id, *to));
        let both = |a: &str, b: &str| nodes.contains(a) && nodes.contains(b);
        let pipes = m.pipes.iter_mut().filter(|l| both(&l.start, &l.end)).map(|l| &mut l.vertices);
        let pumps = m.pumps.iter_mut().filter(|l| both(&l.start, &l.end)).map(|l| &mut l.vertices);
        let valves = m.valves.iter_mut().filter(|l| both(&l.start, &l.end)).map(|l| &mut l.vertices);
        pipes.chain(pumps).chain(valves).flatten().for_each(|v| *v = shift(*v));
        for l in m.labels.iter_mut().filter(|l| marks.contains(&(Kind::Label, l.key.to_string()))) {
            (l.x, l.y) = (l.x + dx, l.y + dy);
        }
    });
    s.doc.edit_swmm_merged("Move", key, |m| {
        let targets: Vec<_> = m.nodes().filter(|n| nodes.contains(n.id)).map(|n| (n.id.to_owned(), shift(n.pos))).collect();
        targets.iter().for_each(|(id, to)| _ = m.set_node_position(id, *to));
        for c in m.conduits.iter_mut().filter(|l| nodes.contains(&l.from) && nodes.contains(&l.to)) {
            c.vertices.iter_mut().for_each(|v| *v = shift(*v));
        }
        for a in m.subcatchments.iter_mut().filter(|a| marks.contains(&(Kind::Subcatchment, a.id.clone()))) {
            a.polygon.iter_mut().for_each(|v| *v = shift(*v));
        }
        for g in m.rain_gages.iter_mut().filter(|g| marks.contains(&(Kind::RainGage, g.id.clone()))) {
            g.position = g.position.map(shift);
        }
    });
    follow_lengths(s, &nodes, "Move", key);
}

/// Puts one node or mark at a position, as one undo step.
pub fn place(s: &mut State, e: &Element, to: Point2) {
    if s.doc.position(e) == Some(to) {
        return;
    }
    s.doc.end_merge();
    let (label, key) = (format!("Move {}", e.phrase()), Some("place"));
    s.doc.edit_epanet_merged(&label, key, |m| {
        if e.kind == Kind::Label {
            m.labels.iter_mut().filter(|l| l.key.to_string() == e.id).for_each(|l| (l.x, l.y) = (to.x, to.y));
        } else {
            m.set_node_position(&e.id, to);
        }
    });
    s.doc.edit_swmm_merged(&label, key, |m| {
        if e.kind == Kind::RainGage {
            m.rain_gages.iter_mut().filter(|g| g.id == e.id).for_each(|g| g.position = Some(to));
        } else {
            m.set_node_position(&e.id, to);
        }
    });
    if e.kind.is_node() {
        follow_lengths(s, &HashSet::from([e.id.clone()]), &label, key);
    }
    s.doc.end_merge();
}

/// Updates the lengths of the pipes at moved nodes when the project takes lengths from the map.
fn follow_lengths(s: &mut State, nodes: &HashSet<String>, label: &str, key: Option<&str>) {
    let touching: Vec<String> = match s.doc.model() {
        Model::Epanet(m) if m.defaults.auto_length => {
            m.pipes.iter().filter(|p| nodes.contains(&p.start) || nodes.contains(&p.end)).map(|p| p.id.clone()).collect()
        }
        Model::Swmm(m) if m.defaults.auto_length => {
            m.conduits.iter().filter(|c| nodes.contains(&c.from) || nodes.contains(&c.to)).map(|c| c.id.clone()).collect()
        }
        _ => return,
    };
    set_drawn_lengths(s, &touching, label, key);
}

/// Sets the length of pipes or conduits to their drawn length.
pub fn set_drawn_lengths(s: &mut State, ids: &[String], label: &str, merge: Option<&str>) {
    let polyline = |id: &String| match s.doc.model() {
        Model::Epanet(m) => m.polyline(id),
        Model::Swmm(m) => m.polyline(id),
    };
    let lengths: Vec<(String, f64)> = ids
        .iter()
        .map(|id| (id.clone(), s.drawn_length(&polyline(id))))
        // A zero length makes both engines fail; such a pipe keeps the length it has.
        .filter(|(_, l)| *l > 0.0 && l.is_finite())
        .map(|(id, l)| (id, (l * 100.0).round() / 100.0))
        .collect();
    if lengths.is_empty() {
        return;
    }
    s.doc.edit_epanet_merged(label, merge, |m| {
        for (id, l) in &lengths {
            if let Some(p) = m.pipe_mut(id) {
                p.length = *l;
            }
        }
    });
    s.doc.edit_swmm_merged(label, merge, |m| {
        for (id, l) in &lengths {
            if let Some(c) = m.conduit_mut(id) {
                c.length = *l;
            }
        }
    });
}

/// Editable points of a link or area: bends without the end nodes, or all corners.
pub fn vertices(s: &State, e: &Element) -> Option<Vec<Point2>> {
    match s.doc.model() {
        Model::Epanet(m) => m.link(&e.id).filter(|_| e.kind.is_link()).map(|l| l.vertices.to_vec()),
        Model::Swmm(m) if e.kind == Kind::Subcatchment => m.subcatchment(&e.id).map(|a| a.polygon.clone()),
        Model::Swmm(m) => m.link(&e.id).filter(|_| e.kind.is_link()).map(|l| l.vertices.to_vec()),
    }
}

fn edit_vertices(s: &mut State, e: &Element, label: &str, merge: Option<&str>, f: impl Fn(&mut Vec<Point2>)) {
    let id = e.id.as_str();
    s.doc.edit_epanet_merged(label, merge, |m| {
        let v = match e.kind {
            Kind::Pipe => m.pipe_mut(id).map(|l| &mut l.vertices),
            Kind::Pump => m.pump_mut(id).map(|l| &mut l.vertices),
            Kind::Valve => m.valve_mut(id).map(|l| &mut l.vertices),
            _ => None,
        };
        v.map(&f);
    });
    s.doc.edit_swmm_merged(label, merge, |m| {
        let v = match e.kind {
            Kind::Conduit => m.conduit_mut(id).map(|l| &mut l.vertices),
            Kind::SwmmPump => m.pumps.iter_mut().find(|l| l.id == id).map(|l| &mut l.vertices),
            Kind::Orifice => m.orifices.iter_mut().find(|l| l.id == id).map(|l| &mut l.vertices),
            Kind::Weir => m.weirs.iter_mut().find(|l| l.id == id).map(|l| &mut l.vertices),
            Kind::Outlet => m.outlets.iter_mut().find(|l| l.id == id).map(|l| &mut l.vertices),
            Kind::Subcatchment => m.subcatchment_mut(id).map(|a| &mut a.polygon),
            _ => None,
        };
        v.map(&f);
    });
    let auto = match s.doc.model() {
        Model::Epanet(m) => e.kind == Kind::Pipe && m.defaults.auto_length,
        Model::Swmm(m) => e.kind == Kind::Conduit && m.defaults.auto_length,
    };
    if auto {
        // Same undo step as the bend itself.
        let key = merge.unwrap_or("bend");
        if merge.is_none() {
            s.doc.continue_step(key);
        }
        set_drawn_lengths(s, std::slice::from_ref(&e.id), label, Some(key));
        if merge.is_none() {
            s.doc.end_merge();
        }
    }
}

pub fn move_vertex(s: &mut State, e: &Element, index: usize, to: Point2) {
    edit_vertices(s, e, "Move bend", Some("vertex"), |v| {
        if let Some(p) = v.get_mut(index) {
            *p = to;
        }
    });
}

pub fn insert_vertex(s: &mut State, e: &Element, at: Point2) {
    let line = match s.doc.model() {
        Model::Epanet(m) => m.polyline(&e.id),
        Model::Swmm(_) if e.kind == Kind::Subcatchment => vertices(s, e).unwrap_or_default(),
        Model::Swmm(m) => m.polyline(&e.id),
    };
    let area = e.kind == Kind::Subcatchment;
    if let Some((i, _)) = insertion_point(&line, at, area) {
        // The polyline includes the start node, the bend list does not.
        let i = if area { i } else { i - 1 };
        edit_vertices(s, e, "Add bend", None, |v| v.insert(i.min(v.len()), at));
    }
}

pub fn clear_vertices(s: &mut State, e: &Element) {
    edit_vertices(s, e, "Remove bends", None, Vec::clear);
}

pub fn reverse(s: &mut State, links: &[Element]) {
    let label = match links {
        [] => return,
        [e] => format!("Reverse {}", e.phrase()),
        _ => format!("Reverse {} links", links.len()),
    };
    s.doc.edit_epanet(&label, |m| links.iter().for_each(|e| _ = m.reverse_link(&e.id)));
    s.doc.edit_swmm(&label, |m| links.iter().for_each(|e| _ = m.reverse_link(&e.id)));
}

pub fn add_node(s: &mut State, kind: Kind, at: Point2) {
    let label = format!("Add {}", kind.name().to_lowercase());
    let added = s
        .doc
        .edit_epanet(&label, |m| {
            let id = kind.epanet().map(|k| m.next_id(k)).unwrap_or_default();
            let elevation = m.defaults.node_elevation;
            match kind {
                Kind::Junction => m.junctions.push(ep::Junction::new(id.as_str(), at, elevation)),
                Kind::Reservoir => m.reservoirs.push(ep::Reservoir::new(id.as_str(), at, elevation)),
                Kind::Tank => {
                    let (diameter, max_level) = (m.defaults.tank_diameter, m.defaults.tank_height);
                    let (x, y, id) = (at.x, at.y, id.clone());
                    m.tanks.push(ep::Tank { id, x, y, elevation, diameter, max_level, ..Default::default() });
                }
                Kind::Label => return Element::new(kind, m.add_label(at, "Label").to_string()),
                _ => {}
            }
            Element::new(kind, id)
        })
        .or_else(|| {
            s.doc.edit_swmm(&label, |m| {
                let id = kind.swmm().map(|k| m.next_id(k)).unwrap_or_default();
                let (x, y, max_depth) = (at.x, at.y, m.defaults.max_depth);
                let key = id.clone();
                match kind {
                    Kind::Manhole => m.junctions.push(sw::Manhole { id: key, x, y, max_depth, ..Default::default() }),
                    Kind::Outfall => m.outfalls.push(sw::Outfall { id: key, x, y, ..Default::default() }),
                    Kind::Storage => m.storages.push(sw::StorageUnit { id: key, x, y, max_depth, ..Default::default() }),
                    Kind::Divider => m.dividers.push(sw::Divider { id: key, x, y, max_depth, keyword: "OVERFLOW".into(), diverted_link: "*".into(), ..Default::default() }),
                    Kind::RainGage => {
                        let id = m.ensure_rain_gage();
                        // The first gage gets a sample storm; later ones share its series.
                        if m.rain_gages.iter().any(|g| g.id == id && g.position.is_some()) {
                            let template = m.rain_gages.iter().find(|g| g.id == id).cloned();
                            let new = template.map(|g| sw::RainGage { id: key.clone(), position: Some(at), ..g });
                            m.rain_gages.extend(new);
                            return Element::new(kind, key);
                        }
                        if let Some(g) = m.rain_gages.iter_mut().find(|g| g.id == id) {
                            g.position = Some(at);
                        }
                        return Element::new(kind, id);
                    }
                    _ => {}
                }
                Element::new(kind, id)
            })
        });
    if let Some(e) = added {
        s.doc.select_only(e);
    }
}

pub fn add_link(s: &mut State, kind: Kind, start: &str, end: &str) {
    let label = format!("Add {}", kind.name().to_lowercase());
    let vertices = std::mem::take(&mut s.draft.points);
    let at = |s: &State, id: &str| s.scene.node(id).map(|n| n.pos);
    let line: Vec<_> = at(s, start).into_iter().chain(vertices.iter().copied()).chain(at(s, end)).collect();
    let drawn = (s.drawn_length(&line) * 100.0).round() / 100.0;
    let (from, to) = (start.to_owned(), end.to_owned());
    let added = if s.doc.is_epanet() {
        s.doc.edit_epanet(&label, |m| {
            let id = kind.epanet().map(|k| m.next_id(k)).unwrap_or_default();
            let (d, start, end) = (m.defaults.clone(), from, to);
            match kind {
                Kind::Pipe => {
                    let length = if d.auto_length && drawn > 0.0 { drawn } else { d.pipe_length };
                    let (diameter, roughness, id) = (d.pipe_diameter, d.pipe_roughness, id.clone());
                    m.pipes.push(ep::Pipe { id, start, end, vertices, length, diameter, roughness, ..Default::default() });
                }
                Kind::Pump => m.pumps.push(ep::Pump { id: id.clone(), start, end, vertices, ..Default::default() }),
                _ => {
                    let (id, diameter) = (id.clone(), d.pipe_diameter);
                    m.valves.push(ep::Valve { id, start, end, vertices, diameter, ..Default::default() });
                }
            }
            Element::new(kind, id)
        })
    } else {
        s.doc.edit_swmm(&label, |m| {
            let id = kind.swmm().map(|k| m.next_id(k)).unwrap_or_default();
            let key = id.clone();
            let section = sw::XSection::circular(m.defaults.diameter);
            match kind {
                Kind::Conduit => {
                    let length = if m.defaults.auto_length && drawn > 0.0 { drawn } else { m.defaults.length };
                    let roughness = m.defaults.roughness;
                    let c = sw::Conduit { id: key, from, to, vertices, length, roughness, section, ..Default::default() };
                    m.conduits.push(c);
                }
                Kind::SwmmPump => {
                    let curve = "*".into();
                    m.pumps.push(sw::SwmmPump { id: key, from, to, vertices, curve, initially_on: true, ..Default::default() });
                }
                Kind::Orifice => m.orifices.push(sw::Orifice {
                    id: key,
                    from,
                    to,
                    vertices,
                    kind: "SIDE".into(),
                    offset: None,
                    discharge_coeff: 0.65,
                    flap_gate: false,
                    open_close_time: 0.0,
                    section,
                }),
                Kind::Weir => m.weirs.push(sw::Weir {
                    id: key,
                    from,
                    to,
                    vertices,
                    kind: "TRANSVERSE".into(),
                    crest_offset: None,
                    // Sharp-crested weir; the coefficient has units.
                    discharge_coeff: if m.is_si() { 1.84 } else { 3.33 },
                    flap_gate: false,
                    extra: Vec::new(),
                    section: sw::XSection { shape: sw::XsectShape::RectOpen, geom: [1.0, 1.0, 0.0, 0.0], ..section },
                }),
                _ => m.outlets.push(sw::OutletLink {
                    id: key,
                    from,
                    to,
                    vertices,
                    offset: None,
                    kind: "FUNCTIONAL/DEPTH".into(),
                    params: vec!["10".into(), "0.5".into()],
                    flap_gate: false,
                }),
            }
            Element::new(kind, id)
        })
    };
    s.draft.clear();
    // The next link usually continues where this one ends.
    s.draft.start = (matches!(kind, Kind::Pipe | Kind::Conduit)).then(|| end.to_owned());
    if let Some(e) = added {
        s.doc.select_only(e);
    }
    match kind {
        Kind::Pump => s.toast(Severity::Caution, "The new pump needs a head curve or a power before the simulation can run"),
        Kind::SwmmPump => s.toast(Severity::Info, "The new pump is ideal: it pumps whatever flows in. Choose a pump curve if needed."),
        _ => {}
    }
}

pub fn add_subcatchment(s: &mut State) {
    let mut polygon = std::mem::take(&mut s.draft.points);
    // A double-click adds its corner twice.
    let tolerance = s.view.distance(3.0);
    polygon.dedup_by(|a, b| a.distance(*b) <= tolerance);
    s.draft.clear();
    let Some(bounds) = BBox::from_points(polygon.iter().copied()).filter(|_| polygon.len() >= 3) else { return };
    let crs = s.doc.crs();
    let added = s.doc.edit_swmm("Add subcatchment", |m| {
        let (si, method) = (m.is_si(), m.options.infiltration);
        let id = m.next_id(sw::SwmmElementKind::Subcatchment);
        let area = sw::Subcatchment::polygon_area_in_model_units(&polygon, si, crs.as_ref());
        let outlet = m.nearest_node(bounds.center()).unwrap_or_default().to_owned();
        let rain_gage = m.ensure_rain_gage();
        let width = sw::Subcatchment::suggested_width(area, si);
        let base = sw::Subcatchment::new(id.as_str(), si, method);
        let missing = outlet.is_empty();
        m.subcatchments.push(sw::Subcatchment { area, width, outlet: outlet.clone(), rain_gage, polygon, ..base });
        (Element::new(Kind::Subcatchment, id), if missing { None } else { Some(outlet) })
    });
    let Some((e, outlet)) = added else { return };
    match outlet {
        Some(o) => s.toast(Severity::Info, format!("{} drains to its nearest node, {o}. Change the outlet if needed.", e.title())),
        None => s.toast(Severity::Caution, format!("{} has no outlet yet. Add a node and set it.", e.title())),
    }
    s.doc.select_only(e);
}
