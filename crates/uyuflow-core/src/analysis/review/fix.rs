//! Automatic corrections offered with a finding.

use super::Element;
use crate::epanet::model::{ElementKind, EpanetModel, Junction, Pipe};
use crate::geometry::Point2;
use crate::swmm::model::{SwmmElementKind, SwmmModel};
use crate::util::fmt_trim;

/// A correction of one finding. It is applied only on request, and says what it changed.
#[derive(Debug, Clone, PartialEq)]
pub enum Fix {
    Delete(Element),
    /// Gives every further link with this ID a new one; controls keep pointing at the first.
    RenameDuplicates { id: String },
    /// New length of a pipe or conduit in project units.
    SetLength { link: String, length: f64 },
    SortCurve { curve: String },
    /// Puts the initial level or depth of a tank or node inside its limits.
    ClampInitial { node: String },
    RemoveControl { line: String },
    /// Moves a PRV, PSV or FCV away from the tank or reservoir with a short pipe.
    SeparateValve { valve: String },
    ReverseLink { link: String },
    /// Raises the maximum depth of a node to the crown of its highest pipe, in project units.
    RaiseRim { node: String, depth: f64 },
    /// Puts a conduit end that lies below its node at the node's invert.
    ClearOffset { conduit: String, upstream: bool },
}

const GONE: &str = "The network has changed since the review. Run it again.";

fn not_here<T>() -> Result<T, String> {
    Err("This correction does not apply to this kind of network.".into())
}

impl Fix {
    /// What applying the correction would do.
    pub fn describe(&self) -> String {
        match self {
            Self::Delete(e) => format!("Delete {}", e.label()),
            Self::RenameDuplicates { id } => format!("Give the other links named {id} new IDs"),
            Self::SetLength { link, length } => {
                format!("Set the length of {link} to {}; this changes the hydraulics", fmt_trim(*length, 2))
            }
            Self::SortCurve { curve } => format!("Sort the points of curve {curve}"),
            Self::ClampInitial { node } => format!("Move the initial level of {node} inside its limits"),
            Self::RemoveControl { line } => format!("Remove the control \"{}\"", line.trim()),
            Self::SeparateValve { valve } => format!("Insert a short pipe between {valve} and the tank or reservoir"),
            Self::ReverseLink { link } => format!("Reverse {link}"),
            Self::RaiseRim { node, depth } => format!("Set the maximum depth of {node} to {}", fmt_trim(*depth, 3)),
            Self::ClearOffset { conduit, .. } => format!("Set the end of {conduit} to the invert of its node"),
        }
    }

    /// Applies the correction and tells what was changed.
    pub fn apply_epanet(&self, m: &mut EpanetModel) -> Result<String, String> {
        match self {
            Self::Delete(Element::Net(r)) => {
                if !m.contains(r) {
                    return Err(GONE.into());
                }
                let gone = m.delete(std::slice::from_ref(r));
                let names: Vec<String> = gone.iter().map(|r| format!("{} {}", r.kind, r.id)).collect();
                Ok(format!("Deleted {}.", names.join(", ")))
            }
            Self::RenameDuplicates { id } => {
                let same = m.links().enumerate().filter(|(_, l)| l.id == id);
                let kinds: Vec<_> = same.map(|(i, l)| (i, l.kind)).skip(1).collect();
                if kinds.is_empty() {
                    return Err(GONE.into());
                }
                let mut names = Vec::new();
                let (np, nu) = (m.pipes.len(), m.pumps.len());
                for (i, kind) in kinds {
                    let new = m.next_id(kind);
                    *match i {
                        i if i < np => &mut m.pipes[i].id,
                        i if i < np + nu => &mut m.pumps[i - np].id,
                        i => &mut m.valves[i - np - nu].id,
                    } = new.clone();
                    names.push(new);
                }
                Ok(format!("Renamed the other links named {id} to {}.", names.join(", ")))
            }
            Self::SetLength { link, length } => {
                let old = std::mem::replace(&mut m.pipe_mut(link).ok_or(GONE)?.length, *length);
                Ok(format!("Changed the length of {link} from {} to {}.", fmt_trim(old, 2), fmt_trim(*length, 2)))
            }
            Self::SortCurve { curve } => {
                let c = m.curves.iter_mut().find(|c| c.id == *curve).ok_or(GONE)?;
                sort_points(&mut c.points)?;
                Ok(format!("Sorted the points of curve {curve}."))
            }
            Self::ClampInitial { node } => {
                let t = m.tank_mut(node).ok_or(GONE)?;
                if t.min_level > t.max_level {
                    return Err("The minimum level is above the maximum level; correct these first.".into());
                }
                let old = t.init_level;
                t.init_level = old.clamp(t.min_level, t.max_level);
                Ok(format!("Changed the initial level of {node} from {} to {}.", fmt_trim(old, 3), fmt_trim(t.init_level, 3)))
            }
            Self::RemoveControl { line } => {
                let i = m.controls.iter().position(|c| c == line).ok_or(GONE)?;
                m.controls.remove(i);
                Ok(format!("Removed the control \"{}\".", line.trim()))
            }
            Self::SeparateValve { valve } => separate_valve(m, valve),
            Self::ReverseLink { link } => {
                if m.reverse_link(link) { Ok(format!("Reversed {link}.")) } else { Err(GONE.into()) }
            }
            Self::Delete(_) | Self::RaiseRim { .. } | Self::ClearOffset { .. } => not_here(),
        }
    }

    /// Applies the correction and tells what was changed.
    pub fn apply_swmm(&self, m: &mut SwmmModel) -> Result<String, String> {
        match self {
            Self::Delete(Element::Sewer(r)) => {
                if !m.contains(r) {
                    return Err(GONE.into());
                }
                let gone = m.delete(std::slice::from_ref(r));
                let names: Vec<String> = gone.iter().map(|r| format!("{} {}", r.kind, r.id)).collect();
                Ok(format!("Deleted {}.", names.join(", ")))
            }
            Self::RenameDuplicates { id } => {
                let kinds: Vec<SwmmElementKind> =
                    m.links().filter(|l| l.id.eq_ignore_ascii_case(id)).map(|l| l.kind).skip(1).collect();
                if kinds.is_empty() {
                    return Err(GONE.into());
                }
                let mut names = Vec::new();
                for kind in kinds {
                    let new = m.next_id(kind);
                    let ids = m.conduits.iter_mut().map(|l| &mut l.id)
                        .chain(m.pumps.iter_mut().map(|l| &mut l.id))
                        .chain(m.orifices.iter_mut().map(|l| &mut l.id))
                        .chain(m.weirs.iter_mut().map(|l| &mut l.id))
                        .chain(m.outlets.iter_mut().map(|l| &mut l.id));
                    let slot = ids.filter(|x| x.eq_ignore_ascii_case(id)).nth(1).ok_or(GONE)?;
                    slot.clone_from(&new);
                    names.push(new);
                }
                Ok(format!("Renamed the other links named {id} to {}.", names.join(", ")))
            }
            Self::SetLength { link, length } => {
                let old = std::mem::replace(&mut m.conduit_mut(link).ok_or(GONE)?.length, *length);
                Ok(format!("Changed the length of {link} from {} to {}.", fmt_trim(old, 2), fmt_trim(*length, 2)))
            }
            Self::SortCurve { curve } => {
                let c = m.curves.iter_mut().find(|c| c.id == *curve).ok_or(GONE)?;
                sort_points(&mut c.points)?;
                Ok(format!("Sorted the points of curve {curve}."))
            }
            Self::ClampInitial { node } => {
                let (depth, most) = if let Some(j) = m.junctions.iter_mut().find(|n| n.id == *node) {
                    (&mut j.init_depth, j.max_depth + j.surcharge_depth)
                } else if let Some(s) = m.storages.iter_mut().find(|n| n.id == *node) {
                    (&mut s.init_depth, s.max_depth + s.surcharge_depth)
                } else {
                    let d = m.dividers.iter_mut().find(|n| n.id == *node).ok_or(GONE)?;
                    (&mut d.init_depth, d.max_depth + d.surcharge_depth)
                };
                let old = std::mem::replace(depth, most.max(0.0));
                Ok(format!("Changed the initial depth of {node} from {} to {}.", fmt_trim(old, 3), fmt_trim(*depth, 3)))
            }
            Self::ReverseLink { link } => {
                if m.reverse_link(link) { Ok(format!("Reversed {link}.")) } else { Err(GONE.into()) }
            }
            Self::RaiseRim { node, depth } => {
                let slot = if let Some(j) = m.junctions.iter_mut().find(|n| n.id == *node) {
                    &mut j.max_depth
                } else {
                    &mut m.dividers.iter_mut().find(|n| n.id == *node).ok_or(GONE)?.max_depth
                };
                let old = std::mem::replace(slot, *depth);
                Ok(format!("Changed the maximum depth of {node} from {} to {}.", fmt_trim(old, 3), fmt_trim(*depth, 3)))
            }
            Self::ClearOffset { conduit, upstream } => {
                let c = m.conduit_mut(conduit).ok_or(GONE)?;
                *(if *upstream { &mut c.in_offset } else { &mut c.out_offset }) = None;
                let end = if *upstream { "upstream" } else { "downstream" };
                Ok(format!("Set the {end} end of {conduit} to the invert of its node."))
            }
            Self::Delete(_) | Self::RemoveControl { .. } | Self::SeparateValve { .. } => not_here(),
        }
    }
}

fn sort_points(points: &mut [Point2]) -> Result<(), String> {
    let mut sorted = points.to_vec();
    sorted.sort_by(|a, b| a.x.total_cmp(&b.x));
    if sorted.windows(2).any(|w| !(w[1].x > w[0].x)) {
        return Err("Two points of the curve have the same X value; correct them by hand.".into());
    }
    points.copy_from_slice(&sorted);
    Ok(())
}

fn separate_valve(m: &mut EpanetModel, id: &str) -> Result<String, String> {
    let i = m.valves.iter().position(|v| v.id == id).ok_or(GONE)?;
    let mut done = Vec::new();
    for at_start in [true, false] {
        let v = &m.valves[i];
        let (near, far) = if at_start { (&v.start, &v.end) } else { (&v.end, &v.start) };
        let (near, far) = (m.node(near).ok_or(GONE)?, m.node(far).ok_or(GONE)?);
        if m.junction(near.id).is_some() {
            continue;
        }
        // The level of the new node is the reference for the valve's pressure setting. EPANET
        // knows no ground level at a reservoir, so there the valve's other end supplies it.
        let elevation = m.tank(near.id).map_or(far.elevation, |t| t.elevation);
        if m.tank(near.id).is_none() && m.junction(far.id).is_none() {
            return Err(format!("No ground level is known next to {id}; insert the pipe by hand."));
        }
        let next = if at_start { v.vertices.first() } else { v.vertices.last() }.copied().unwrap_or(far.pos);
        let (near_id, at) = (near.id.to_owned(), near.pos.lerp(next, 0.3));
        let diameter = v.diameter;
        let (node, pipe) = (m.next_id(ElementKind::Junction), m.next_id(ElementKind::Pipe));
        let length = if m.is_si() { 1.0 } else { 3.0 };
        m.junctions.push(Junction::new(node.clone(), at, elevation));
        let (start, end) = if at_start { (near_id.clone(), node.clone()) } else { (node.clone(), near_id.clone()) };
        m.pipes.push(Pipe {
            id: pipe.clone(), start, end, length, diameter, roughness: m.defaults.pipe_roughness, ..Pipe::default()
        });
        let v = &mut m.valves[i];
        *(if at_start { &mut v.start } else { &mut v.end }) = node.clone();
        done.push(format!(
            "junction {node} at elevation {} and pipe {pipe} (length {}, diameter {}) between {near_id} and {id}",
            fmt_trim(elevation, 2), fmt_trim(length, 1), fmt_trim(diameter, 1)
        ));
    }
    if done.is_empty() { Err(GONE.into()) } else { Ok(format!("Inserted {}.", done.join(" and "))) }
}
