//! Differences between a network and its design, in groups that only make sense together, and the
//! application of a selection of them.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::basis::{Basis, Units};
use super::layout::{TAG, without_missing};
use super::{DesignError, Reason, Zone, ZoneKind};
use crate::analysis::review::Element;
use crate::epanet::model::{
    Curve, ElementKind, ElementRef, EpanetModel, Junction, Pipe, PipeStatus, Pump, Reservoir, Tank, Valve, ValveType,
};
use crate::epanet::results::EpanetResults;
use crate::geometry::Point2;
use crate::util::fmt_trim;

/// One line of the preview.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub element: Element,
    /// "Diameter", "New valve", ...
    pub property: &'static str,
    /// Values with units; empty for an element that is new or removed.
    pub old: String,
    pub new: String,
    pub reason: String,
    /// Index into the groups of the plan.
    pub group: usize,
    edit: Edit,
}

/// Changes that are applied together or not at all.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub title: String,
    /// Indexes of its changes.
    pub changes: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq)]
enum Edit {
    Put(Object),
    Remove,
    Diameter(f64),
    Roughness(f64),
    Course { start: String, end: String, length: f64, vertices: Vec<Point2> },
}

#[derive(Debug, Clone, PartialEq)]
enum Object {
    Junction(Junction),
    Reservoir(Reservoir),
    Tank(Tank),
    Pipe(Pipe),
    Pump(Pump),
    Valve(Valve),
    Curve(Curve),
}

/// Equal but for rounding. Lengths that were cut and joined again differ in the last digits.
fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 + 1e-6 * a.abs().max(b.abs())
}

/// Equal for an engineer: a thousandth of a metre, foot or psi.
fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 2e-3
}

fn same_line(a: &[Point2], b: &[Point2]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(p, q)| near(p.x, q.x) && near(p.y, q.y))
}

fn all(m: &EpanetModel) -> Vec<Object> {
    let mut v: Vec<Object> = m.junctions.iter().cloned().map(Object::Junction).collect();
    v.extend(m.reservoirs.iter().cloned().map(Object::Reservoir));
    v.extend(m.tanks.iter().cloned().map(Object::Tank));
    v.extend(m.pipes.iter().cloned().map(Object::Pipe));
    v.extend(m.pumps.iter().cloned().map(Object::Pump));
    v.extend(m.valves.iter().cloned().map(Object::Valve));
    v.extend(m.curves.iter().cloned().map(Object::Curve));
    v
}

fn put<T>(list: &mut Vec<T>, item: T, id: impl Fn(&T) -> &str) {
    match list.iter().position(|x| id(x) == id(&item)) {
        Some(i) => list[i] = item,
        None => list.push(item),
    }
}

impl Object {
    fn element(&self) -> Element {
        let (kind, id) = match self {
            Self::Junction(x) => (ElementKind::Junction, &x.id),
            Self::Reservoir(x) => (ElementKind::Reservoir, &x.id),
            Self::Tank(x) => (ElementKind::Tank, &x.id),
            Self::Pipe(x) => (ElementKind::Pipe, &x.id),
            Self::Pump(x) => (ElementKind::Pump, &x.id),
            Self::Valve(x) => (ElementKind::Valve, &x.id),
            Self::Curve(x) => return Element::Item("Curve", x.id.clone()),
        };
        Element::Net(ElementRef::new(kind, id.clone()))
    }

    /// Whether the difference to `old` is only rounding.
    fn same(&self, old: &Self) -> bool {
        match (self.clone(), old) {
            (Self::Junction(mut a), Self::Junction(b)) => {
                if near(a.x, b.x) && near(a.y, b.y) && close(a.elevation, b.elevation) {
                    (a.x, a.y, a.elevation) = (b.x, b.y, b.elevation);
                }
                a == *b
            }
            (Self::Tank(mut a), Self::Tank(b)) => {
                let pairs = [
                    (&mut a.elevation, b.elevation), (&mut a.init_level, b.init_level), (&mut a.max_level, b.max_level),
                    (&mut a.min_level, b.min_level), (&mut a.diameter, b.diameter), (&mut a.x, b.x), (&mut a.y, b.y),
                ];
                pairs.into_iter().filter(|(x, y)| close(**x, *y)).for_each(|(x, y)| *x = y);
                a == *b
            }
            (Self::Valve(mut a), Self::Valve(b)) => {
                if close(a.setting, b.setting) && near(a.diameter, b.diameter) {
                    (a.setting, a.diameter) = (b.setting, b.diameter);
                }
                a == *b
            }
            (Self::Curve(mut a), Self::Curve(b)) => {
                if same_line(&a.points, &b.points) {
                    a.points.clone_from(&b.points);
                }
                a == *b
            }
            (a, b) => a == *b,
        }
    }

    fn property(&self, new: bool) -> &'static str {
        match (self, new) {
            (Self::Junction(_), true) => "New junction",
            (Self::Reservoir(_), true) => "New reservoir",
            (Self::Tank(_), true) => "New tank",
            (Self::Pipe(_), true) => "New pipe",
            (Self::Pump(_), true) => "New pump",
            (Self::Valve(_), true) => "New valve",
            (Self::Curve(_), true) => "New curve",
            (Self::Curve(_), false) => "Points",
            _ => "Data",
        }
    }

    fn describe(&self, u: Units) -> String {
        let (len, d) = (u.flow.length_label(), |v: f64| u.show_diameter(v * u.mm));
        match self {
            Self::Junction(x) => format!("Elevation {} {len}", fmt_trim(x.elevation, 2)),
            Self::Reservoir(x) => format!("Head {} {len}", fmt_trim(x.head, 2)),
            Self::Tank(x) => format!(
                "Diameter {} {len}, bottom {} {len}, water {} to {} {len}", fmt_trim(x.diameter, 1), fmt_trim(x.elevation, 2),
                fmt_trim(x.min_level, 2), fmt_trim(x.max_level, 2)
            ),
            Self::Pipe(x) => format!("{}, {} {len}, {} to {}", d(x.diameter), fmt_trim(x.length, 1), x.start, x.end),
            Self::Pump(x) => format!("{} to {}, curve {}", x.start, x.end, x.head_curve),
            Self::Valve(x) => {
                let what = match x.kind {
                    ValveType::Prv => format!("PRV set to {}", u.show_pressure(u.to_m(x.setting))),
                    ValveType::Tcv => "Closed boundary valve".into(),
                    kind => format!("{kind} set to {}", fmt_trim(x.setting, 2)),
                };
                format!("{what}, {}, {} to {}", d(x.diameter), x.start, x.end)
            }
            Self::Curve(x) => x.points.iter()
                .map(|p| format!("{} {} at {} {len}", fmt_trim(p.x, 2), u.flow.label(), fmt_trim(p.y, 1)))
                .collect::<Vec<_>>().join("; "),
        }
    }

    /// Nodes, links and curves that this object needs or is.
    fn touches(&self) -> Vec<Key> {
        let node = |id: &str| Key::Node(id.to_owned());
        match self {
            Self::Junction(x) => vec![node(&x.id)],
            Self::Reservoir(x) => vec![node(&x.id)],
            Self::Tank(x) => vec![node(&x.id)],
            Self::Pipe(x) => vec![Key::Link(x.id.clone()), node(&x.start), node(&x.end)],
            Self::Pump(x) => {
                vec![Key::Link(x.id.clone()), node(&x.start), node(&x.end), Key::Curve(x.head_curve.clone())]
            }
            Self::Valve(x) => vec![Key::Link(x.id.clone()), node(&x.start), node(&x.end)],
            Self::Curve(x) => vec![Key::Curve(x.id.clone())],
        }
    }

    fn put_into(self, m: &mut EpanetModel) {
        match self {
            Self::Junction(x) => put(&mut m.junctions, x, |x| &x.id),
            Self::Reservoir(x) => put(&mut m.reservoirs, x, |x| &x.id),
            Self::Tank(x) => put(&mut m.tanks, x, |x| &x.id),
            Self::Pipe(x) => put(&mut m.pipes, x, |x| &x.id),
            Self::Pump(x) => put(&mut m.pumps, x, |x| &x.id),
            Self::Valve(x) => put(&mut m.valves, x, |x| &x.id),
            Self::Curve(x) => put(&mut m.curves, x, |x| &x.id),
        }
    }
}

/// What ties changes together: an element that is added, removed or connected differently, or the
/// size of a pipe.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Key {
    Node(String),
    Link(String),
    Curve(String),
    Size(String),
}

/// Sets of keys that belong together.
#[derive(Default)]
struct Ties {
    index: HashMap<Key, usize>,
    parent: Vec<usize>,
}

impl Ties {
    fn at(&mut self, k: &Key) -> usize {
        if let Some(i) = self.index.get(k) {
            return self.root(*i);
        }
        self.index.insert(k.clone(), self.parent.len());
        self.parent.push(self.parent.len());
        self.parent.len() - 1
    }

    fn root(&mut self, mut i: usize) -> usize {
        while self.parent[i] != i {
            self.parent[i] = self.parent[self.parent[i]];
            i = self.parent[i];
        }
        i
    }

    fn join(&mut self, a: &Key, b: &Key) {
        let (a, b) = (self.at(a), self.at(b));
        self.parent[a.max(b)] = a.min(b);
    }
}

/// Lists what must change in `base` to get `design`. `follows` names the pipe that a station pipe
/// or valve takes its size from.
pub(super) fn compare(
    base: &EpanetModel, design: &EpanetModel, b: &Basis, zones: &[Zone], reasons: &HashMap<Element, Reason>,
    follows: &HashMap<String, String>,
) -> (Vec<Change>, Vec<Group>) {
    let u = b.u;
    let old: HashMap<Element, Object> = all(base).into_iter().map(|o| (o.element(), o)).collect();
    let new = all(design);
    let kept: BTreeSet<String> = new.iter().map(|o| o.element().label()).collect();
    let mut ties = Ties::default();
    let mut found: Vec<(Change, Key)> = Vec::new();
    let mut structural: Vec<Object> = Vec::new();
    let mut add = |element: &Element, property, old: String, new: String, edit, key: Key| {
        let reason = reasons.get(element).map_or(String::new(), |r| r.text.clone());
        found.push((Change { element: element.clone(), property, old, new, reason, group: 0, edit }, key));
    };
    for o in new {
        let e = o.element();
        let Some(before) = old.get(&e) else {
            add(&e, o.property(true), String::new(), o.describe(u), Edit::Put(o.clone()), o.touches()[0].clone());
            structural.push(o);
            continue;
        };
        let (Object::Pipe(p), Object::Pipe(q)) = (&o, before) else {
            if !o.same(before) {
                add(&e, o.property(false), before.describe(u), o.describe(u), Edit::Put(o.clone()), o.touches()[0].clone());
                structural.push(o);
            }
            continue;
        };
        let size = Key::Size(p.id.clone());
        let resized = (p.diameter - q.diameter).abs() * u.mm > 0.1;
        if resized {
            let show = |d: f64| u.show_diameter(d * u.mm);
            add(&e, "Diameter", show(q.diameter), show(p.diameter), Edit::Diameter(p.diameter), size.clone());
        }
        if !near(p.roughness, q.roughness) {
            let show = |r: f64| fmt_trim(r, 4);
            add(&e, "Roughness", show(q.roughness), show(p.roughness), Edit::Roughness(p.roughness), size.clone());
        }
        if let Some(leader) = follows.get(&p.id) {
            ties.join(&size, &Key::Size(leader.clone()));
        }
        if p.start != q.start || p.end != q.end || !near(p.length, q.length) || !same_line(&p.vertices, &q.vertices) {
            let show = |p: &Pipe| format!("{} to {}, {} {}", p.start, p.end, fmt_trim(p.length, 2), u.flow.length_label());
            let edit = Edit::Course {
                start: p.start.clone(), end: p.end.clone(), length: p.length, vertices: p.vertices.clone(),
            };
            add(&e, "Course", show(q), show(p), edit, Key::Link(p.id.clone()));
            structural.extend([o.clone(), before.clone()]);
        }
    }
    for o in all(base) {
        let e = o.element();
        if kept.contains(&e.label()) {
            continue;
        }
        add(&e, "Removed", o.describe(u), String::new(), Edit::Remove, o.touches()[0].clone());
        structural.push(o);
    }
    // Untouched nodes do not tie changes together: many stations may hang on one of them.
    let changed: BTreeSet<String> = found.iter().filter(|(_, k)| matches!(k, Key::Node(_)))
        .map(|(c, _)| c.element.id().to_owned()).collect();
    for o in &structural {
        let keys = o.touches();
        for k in &keys[1..] {
            if !matches!(k, Key::Node(id) if !changed.contains(id)) {
                ties.join(&keys[0], k);
            }
        }
    }
    for z in zones {
        let links: Vec<Key> = z.devices.iter().chain(&z.closed).map(|id| Key::Link(id.clone())).collect();
        links.windows(2).for_each(|w| ties.join(&w[0], &w[1]));
        if let (Some(first), ZoneKind::Boosted { tank: Some(t) }) = (links.first(), &z.kind) {
            ties.join(first, &Key::Node(t.clone()));
        }
    }

    // Zones first, then sizes in the order of the pipes.
    found.sort_by_key(|(_, k)| matches!(k, Key::Size(_)));
    let mut zones_of: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (i, z) in zones.iter().enumerate() {
        if let Some(id) = z.devices.first() {
            zones_of.entry(ties.at(&Key::Link(id.clone()))).or_default().push(i);
        }
    }
    let (mut groups, mut index): (Vec<Group>, HashMap<usize, usize>) = (Vec::new(), HashMap::new());
    for (i, (c, k)) in found.iter_mut().enumerate() {
        let root = ties.at(k);
        c.group = *index.entry(root).or_insert_with(|| {
            let title = match (zones_of.get(&root), &*k) {
                (_, Key::Size(id)) => format!("Size of pipe {id}"),
                (Some(list), _) => {
                    let names: Vec<String> = list.iter().map(|z| zones[*z].title()).collect();
                    names.join("; ")
                }
                _ => "Objects of an earlier design".into(),
            };
            groups.push(Group { title, changes: Vec::new() });
            groups.len() - 1
        });
        groups[c.group].changes.push(i);
        if c.reason.is_empty() {
            c.reason = match (&c.edit, zones_of.get(&root)) {
                (Edit::Remove, _) => "Added by an earlier design and no longer needed.".into(),
                (Edit::Course { .. }, Some(_)) => "Makes room for the new station.".into(),
                (Edit::Course { .. }, None) => "Closes the gap of the removed station.".into(),
                _ => String::new(),
            };
        }
    }
    (found.into_iter().map(|f| f.0).collect(), groups)
}

/// Explains the new sizes with the flows of the final simulation.
pub(super) fn explain_sizes(changes: &mut [Change], base: &EpanetModel, r: &EpanetResults, b: &Basis) {
    let u = b.u;
    let pipes: HashMap<&str, &Pipe> = base.pipes.iter().map(|p| (p.id.as_str(), p)).collect();
    for c in changes {
        let (Edit::Diameter(_) | Edit::Roughness(_), Some(p)) = (&c.edit, pipes.get(c.element.id())) else { continue };
        if matches!(c.edit, Edit::Roughness(_)) {
            c.reason = "Coefficient of the pipe material in the design basis.".into();
            continue;
        }
        let Edit::Diameter(d) = c.edit else { continue };
        let Some(l) = r.link_idx(&p.id) else { continue };
        let q = r.flow.column(l).fold(0.0_f64, |a, q| a.max(u.flow.to_lps(q).abs()));
        let (v, j) = b.friction(q, p.diameter * u.mm, p.roughness);
        let fast = |v: f64| format!("{} {}", fmt_trim(v / u.len, 2), u.flow.velocity_label());
        let why = if d < p.diameter {
            "A smaller pipe keeps all limits.".to_owned()
        } else if v > b.v_max {
            format!("The old size would give {}, above {}.", fast(v), fast(b.v_max))
        } else if j > b.j_max {
            format!("The old size would lose {} per 1000, above {}.", fmt_trim(j, 1), fmt_trim(b.j_max, 1))
        } else if p.diameter * u.mm < b.sizes[0].mm - 0.5 {
            "The old size is below the smallest size allowed.".to_owned()
        } else {
            "Holds the pressure of the consumers behind it.".to_owned()
        };
        let now = b.friction(q, d * u.mm, p.roughness);
        c.reason = format!("Carries up to {} at {}. {why}", u.show_flow(q), fast(now.0));
    }
}

pub(super) fn apply(
    base: &EpanetModel, changes: &[Change], groups: &[Group], selected: &BTreeSet<usize>, follows: &HashMap<String, String>,
) -> Result<EpanetModel, DesignError> {
    if let Some(i) = selected.iter().find(|i| **i >= changes.len()) {
        return Err(DesignError::Input(format!("The plan has no change number {}.", i + 1)));
    }
    if let Some(g) = groups.iter().find(|g| {
        let n = g.changes.iter().filter(|c| selected.contains(c)).count();
        n != 0 && n != g.changes.len()
    }) {
        return Err(DesignError::Split(g.title.clone()));
    }
    let mut m = base.clone();
    let index: HashMap<String, usize> = m.pipes.iter().enumerate().map(|(i, p)| (p.id.clone(), i)).collect();
    let mut removed = Vec::new();
    let picked = || selected.iter().map(|i| &changes[*i]);
    for c in picked() {
        let pipe = index.get(c.element.id()).map(|i| &mut m.pipes[*i]);
        match (&c.edit, pipe) {
            (Edit::Diameter(d), Some(p)) => p.diameter = *d,
            (Edit::Roughness(r), Some(p)) => p.roughness = *r,
            (Edit::Course { start, end, length, vertices }, Some(p)) => {
                (p.start, p.end, p.length) = (start.clone(), end.clone(), *length);
                p.vertices.clone_from(vertices);
            }
            (Edit::Remove, _) => match &c.element {
                Element::Net(r) => removed.push(r.clone()),
                e => m.curves.retain(|x| x.id != e.id()),
            },
            _ => {}
        }
    }
    // After the pipes have left their old ends, or they would be deleted with them.
    m.delete(&removed);
    for c in picked() {
        if let Edit::Put(o) = &c.edit {
            o.clone().put_into(&mut m);
        }
    }
    let size: HashMap<String, (f64, f64)> =
        m.pipes.iter().map(|p| (p.id.clone(), (p.diameter, p.roughness))).collect();
    let leader = |id: &str| follows.get(id).and_then(|l| size.get(l)).copied();
    for p in m.pipes.iter_mut().filter(|p| p.tag == TAG) {
        if let Some((d, r)) = leader(&p.id) {
            (p.diameter, p.roughness) = (d, r);
        }
    }
    for v in m.valves.iter_mut().filter(|v| v.tag == TAG) {
        if let Some((d, _)) = leader(&v.id) {
            v.diameter = d;
        }
    }
    (m.controls, m.rules) = without_missing(base, &m);
    Ok(m)
}

pub(super) fn closed_pipes(m: &EpanetModel) -> usize {
    m.pipes.iter().filter(|p| p.status == PipeStatus::Closed).count()
}
