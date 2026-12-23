//! Longitudinal section along a path: what is built, and the water in it at one period.

use std::collections::HashMap;

use uyuflow_core::analysis::standards::Criterion;
use uyuflow_core::export::boq::storage_volume;
use uyuflow_core::series::Series;
use uyuflow_core::swmm::model::{Conduit, SwmmElementKind, SwmmModel, XsectShape};
use uyuflow_core::swmm::results::{SwmmLinkParameter, SwmmNodeParameter};

use super::path::Path;
use super::plot::fixed;
use crate::document::{Document, Model, Results};
use crate::element::Element;

/// A node of the path. Elevations are in the length unit of the project.
#[derive(Debug, Clone, PartialEq)]
pub struct Station {
    pub element: Element,
    /// Sum of the pipe lengths up to here.
    pub chainage: f64,
    /// Place in the drawing, where links without length take some room.
    pub x: f64,
    /// Invert of a sewer node, elevation of a junction, bottom of a tank. A reservoir has none.
    pub bottom: Option<f64>,
    pub ground: Option<f64>,
    /// Top of a manhole or of the usable part of a tank.
    pub rim: Option<f64>,
    /// Height above the rim that water can reach under a closed cover.
    pub sealed: f64,
    /// Diameter; 0 for nodes that are only a point on the pipe.
    pub width: f64,
    /// Top of the highest pipe that ends here, also of pipes beside the path.
    pub crown: Option<f64>,
    /// Lowest and highest head over the run.
    pub heads: Option<(f64, f64)>,
    column: Option<usize>,
}

/// A link of the path, seen in the direction of the path.
#[derive(Debug, Clone, PartialEq)]
pub struct Reach {
    pub element: Element,
    /// `None` for pumps, valves and regulators.
    pub length: Option<f64>,
    /// The link itself runs in the direction of the path.
    pub forward: bool,
    /// Bottom at both ends.
    pub inverts: Option<[f64; 2]>,
    /// Inner height.
    pub height: Option<f64>,
    pub size: String,
    /// Name of a section that is not round.
    pub shape: Option<String>,
    /// Falling in the direction of the path is positive.
    pub slope: Option<f64>,
    /// Flow of the full pipe without pressure.
    pub capacity: Option<f64>,
    column: Option<usize>,
}

#[derive(Debug, Clone, Default)]
pub struct Section {
    pub stations: Vec<Station>,
    pub reaches: Vec<Reach>,
    pub drainage: bool,
    pub length_unit: &'static str,
    /// Acceleration of gravity in the length unit of the project.
    gravity: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Condition {
    #[default]
    Normal,
    /// The water stands above the pipes.
    Surcharged,
    /// Water leaves the node at the top.
    Flooded,
    /// Pressure below that of the air.
    Suction,
}

/// Water along the section at one period.
#[derive(Debug, Clone, Default)]
pub struct Levels {
    pub heads: Vec<f64>,
    /// Water level or pressure head at both ends of each link.
    pub water: Vec<[f64; 2]>,
    /// The same plus the velocity head.
    pub energy: Vec<[f64; 2]>,
    pub conditions: Vec<Condition>,
}

impl Section {
    pub fn of(doc: &Document, path: &Path) -> Self {
        let mut s = match doc.model() {
            Model::Epanet(m) => supply(m, path),
            Model::Swmm(m) => drainage(doc, m, path),
        };
        let mut chainage = 0.0;
        let total: f64 = s.reaches.iter().filter_map(|r| r.length).sum();
        // Links without length get the room of a short pipe.
        let gap = if total > 0.0 { total * 0.03 } else { 1.0 };
        let mut x = 0.0;
        for (i, st) in s.stations.iter_mut().enumerate() {
            (st.chainage, st.x) = (chainage, x);
            if let Some(r) = s.reaches.get(i) {
                chainage += r.length.unwrap_or(0.0);
                x += r.length.map_or(gap, |l| l.max(total * 1e-4));
            }
        }
        if let Some(results) = doc.results() {
            for st in &mut s.stations {
                st.column = match results {
                    Results::Epanet(r) => r.node_idx(&st.element.id),
                    Results::Swmm(r) => r.node_idx(&st.element.id),
                };
                st.heads = st.column.and_then(|c| uyuflow_core::series::finite_range(heads(results).column(c)));
            }
            for r in &mut s.reaches {
                r.column = match results {
                    Results::Epanet(e) => e.link_idx(&r.element.id),
                    Results::Swmm(e) => e.link_idx(&r.element.id),
                };
            }
        }
        s
    }

    /// Extent of the drawing.
    pub fn width(&self) -> f64 {
        self.stations.last().map_or(0.0, |s| s.x)
    }

    pub fn length(&self) -> f64 {
        self.stations.last().map_or(0.0, |s| s.chainage)
    }

    /// Place in the drawing of a distance along the pipes.
    pub fn place(&self, chainage: f64) -> f64 {
        let i = self.stations.partition_point(|s| s.chainage < chainage).clamp(1, self.stations.len().max(2) - 1);
        let (Some(a), Some(b)) = (self.stations.get(i - 1), self.stations.get(i)) else { return 0.0 };
        let span = b.chainage - a.chainage;
        if span > 0.0 { a.x + (chainage - a.chainage) / span * (b.x - a.x) } else { a.x }
    }

    /// Water at one period; `None` without results for it.
    pub fn levels(&self, doc: &Document, period: usize) -> Option<Levels> {
        let results = doc.results().filter(|r| period < r.periods())?;
        let at = |s: &Series, column: Option<usize>| column.and_then(|c| s.get(period, c)).unwrap_or(f64::NAN);
        let heads: Vec<f64> = self.stations.iter().map(|s| at(heads(results), s.column)).collect();
        let (velocity, depth) = match results {
            Results::Epanet(r) => (&r.velocity, None),
            Results::Swmm(r) => (r.link_series(SwmmLinkParameter::Velocity), Some(r.link_series(SwmmLinkParameter::Depth))),
        };
        let mut l = Levels { conditions: vec![Condition::Normal; self.stations.len()], ..Default::default() };
        for (i, r) in self.reaches.iter().enumerate() {
            let ends = [heads[i], heads[i + 1]];
            let water = match (r.inverts.filter(|_| self.drainage), depth) {
                // Where the pipe ends above the water of the node, only its mean depth is known.
                (Some(z), Some(d)) => [0, 1].map(|k| if ends[k] > z[k] { ends[k] } else { z[k] + at(d, r.column) }),
                _ => ends,
            };
            let v = if r.length.is_some() { at(velocity, r.column) } else { 0.0 };
            let head = if v.is_finite() { v * v / (2.0 * self.gravity) } else { 0.0 };
            l.water.push(water);
            l.energy.push(water.map(|w| w + head));
        }
        for (i, s) in self.stations.iter().enumerate() {
            let h = heads[i];
            l.conditions[i] = match results {
                Results::Epanet(r) if at(&r.pressure, s.column) < 0.0 => Condition::Suction,
                Results::Swmm(r) => {
                    let spills = at(r.node_series(SwmmNodeParameter::Flooding), s.column) > 0.0;
                    // The engine raises a rim that lies below the pipes.
                    let top = s.rim.map(|t| t.max(s.crown.unwrap_or(t)));
                    if spills || top.is_some_and(|t| h >= t + s.sealed - 1e-4) {
                        Condition::Flooded
                    } else if s.rim.is_some() && s.crown.is_some_and(|c| h > c + 1e-4) {
                        Condition::Surcharged
                    } else {
                        Condition::Normal
                    }
                }
                Results::Epanet(_) => Condition::Normal,
            };
        }
        l.heads = heads;
        Some(l)
    }
}

fn heads(r: &Results) -> &Series {
    match r {
        Results::Epanet(r) => &r.head,
        Results::Swmm(r) => r.node_series(SwmmNodeParameter::Head),
    }
}

fn station(element: &Element) -> Station {
    Station {
        element: element.clone(), chainage: 0.0, x: 0.0, bottom: None, ground: None, rim: None, sealed: 0.0, width: 0.0,
        crown: None, heads: None, column: None,
    }
}

fn reach(element: &Element) -> Reach {
    Reach {
        element: element.clone(), length: None, forward: true, inverts: None, height: None, size: String::new(), shape: None, slope: None,
        capacity: None, column: None,
    }
}

fn supply(m: &uyuflow_core::epanet::model::EpanetModel, path: &Path) -> Section {
    let u = m.hydraulics.flow_units;
    let elevations: HashMap<&str, f64> = m.junctions.iter().map(|j| (j.id.as_str(), j.elevation)).collect();
    let stations: Vec<Station> = path.nodes.iter().map(|e| match m.tank(&e.id) {
        Some(t) => Station {
            bottom: Some(t.elevation), rim: Some(t.elevation + t.max_level), width: t.diameter, ..station(e)
        },
        // The level of a reservoir is not the elevation of anything built.
        None => Station { bottom: elevations.get(e.id.as_str()).copied(), ..station(e) },
    }).collect();
    let pipes: HashMap<&str, _> = m.pipes.iter().map(|p| (p.id.as_str(), p)).collect();
    let starts: HashMap<&str, &str> = m.links().map(|l| (l.id, l.start)).collect();
    let reaches = path.links.iter().zip(stations.windows(2)).map(|(e, ends)| {
        let forward = starts.get(e.id.as_str()).is_none_or(|s| *s == ends[0].element.id);
        let Some(p) = pipes.get(e.id.as_str()) else { return Reach { forward, ..reach(e) } };
        let inverts = ends[0].bottom.zip(ends[1].bottom).map(|(a, b)| [a, b]);
        Reach {
            length: Some(p.length), forward, inverts, size: format!("{} {}", trim(p.diameter), u.diameter_label()), ..reach(e)
        }
    }).collect();
    Section { stations, reaches, drainage: false, length_unit: u.length_label(), gravity: 9.80665 / u.meters_per_length() }
}

fn drainage(doc: &Document, m: &SwmmModel, path: &Path) -> Section {
    let u = m.options.flow_units;
    let per_meter = 1.0 / u.meters_per_length();
    let nodes: HashMap<&str, _> = m.nodes().map(|n| (n.id, n)).collect();
    let full_depth = |c: &Conduit| {
        // Irregular sections have their depth in a table that only the engine has read.
        let computed = || doc.swmm_results().and_then(|r| r.link_full_depth.get(r.link_idx(&c.id)?)).copied();
        Some(c.section.height()).filter(|h| *h > 0.0).or_else(computed).filter(|h| *h > 0.0)
    };
    let inverts = |c: &Conduit| {
        let z = |id: &str, offset| nodes.get(id).map(|n| m.offset_elevation(n.invert, offset));
        Some([z(&c.from, c.in_offset)?, z(&c.to, c.out_offset)?])
    };
    let mut crowns: HashMap<&str, f64> = HashMap::new();
    for c in &m.conduits {
        let (Some(z), Some(h)) = (inverts(c), full_depth(c)) else { continue };
        for (id, z) in [(&c.from, z[0]), (&c.to, z[1])] {
            crowns.entry(id).and_modify(|top| *top = top.max(z + h)).or_insert(z + h);
        }
    }
    // Where water may pond, it leaves the manhole instead of building up pressure.
    let sealed = |depth: f64, pond: f64| if m.options.allow_ponding && pond > 0.0 { 0.0 } else { depth };
    let covers: HashMap<&str, f64> = m.junctions.iter().map(|j| (j.id.as_str(), sealed(j.surcharge_depth, j.ponded_area)))
        .chain(m.dividers.iter().map(|d| (d.id.as_str(), sealed(d.surcharge_depth, d.ponded_area))))
        .chain(m.storages.iter().map(|s| (s.id.as_str(), s.surcharge_depth))).collect();
    let manhole = m.settings.design.value(Criterion::ManholeDiameter).unwrap_or(1.0) * per_meter;
    let stations: Vec<Station> = path.nodes.iter().map(|e| {
        let Some(n) = nodes.get(e.id.as_str()) else { return station(e) };
        let width = match n.kind {
            SwmmElementKind::Outfall => 0.0,
            SwmmElementKind::Storage => m.storages.iter().find(|s| s.id == e.id).and_then(|s| {
                // A round basin of the same volume.
                let volume = storage_volume(m, &s.shape, s.max_depth).filter(|_| s.max_depth > 0.0)?;
                Some((4.0 * volume / s.max_depth / std::f64::consts::PI).sqrt())
            }).unwrap_or(manhole),
            _ => manhole,
        };
        Station {
            bottom: Some(n.invert), ground: n.ground.raw.or(n.rim()), rim: n.rim(), width,
            crown: crowns.get(e.id.as_str()).copied(), sealed: covers.get(e.id.as_str()).copied().unwrap_or(0.0),
            ..station(e)
        }
    }).collect();
    let conduits: HashMap<&str, &Conduit> = m.conduits.iter().map(|c| (c.id.as_str(), c)).collect();
    let starts: HashMap<&str, &str> = m.links().map(|l| (l.id, l.from)).collect();
    let reaches = path.links.iter().zip(&path.nodes).map(|(e, from)| {
        let forward = starts.get(e.id.as_str()).is_none_or(|s| *s == from.id);
        let Some(c) = conduits.get(e.id.as_str()) else { return Reach { forward, ..reach(e) } };
        let turn = |z: [f64; 2]| if forward { z } else { [z[1], z[0]] };
        let slope = m.conduit_slope(c).map(|s| if forward { s } else { -s });
        Reach {
            length: Some(c.length), forward, inverts: inverts(c).map(turn), height: full_depth(c), size: section_size(c, u.is_si()),
            shape: (!c.section.shape.is_round()).then(|| shape_name(c)), slope,
            capacity: capacity(m, c).map(|q| u.flow_unit().from_lps(q * 1000.0)), ..reach(e)
        }
    }).collect();
    Section { stations, reaches, drainage: true, length_unit: u.length_label(), gravity: 9.80665 * per_meter }
}

/// A number as people write it: "300", "0.45".
pub fn trim(v: f64) -> String {
    let s = fixed(v, 3);
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_owned() } else { s }
}

/// "Rect closed" for `RECT_CLOSED`.
pub fn shape_name(c: &Conduit) -> String {
    let words = c.section.shape.as_str().to_lowercase().replace('_', " ");
    words[..1].to_uppercase() + &words[1..]
}

/// "450 mm" for round pipes, height × width for others.
fn section_size(c: &Conduit, si: bool) -> String {
    let [height, width, ..] = c.section.geom;
    let (factor, unit) = if si { (1000.0, "mm") } else { (12.0, "in") };
    let size = match c.section.shape {
        s if s.is_round() => format!("{} {unit}", trim(height * factor)),
        _ if height > 0.0 && width > 0.0 => format!("{} × {} {unit}", trim(height * factor), trim(width * factor)),
        _ => shape_name(c),
    };
    if c.section.barrels > 1 { format!("{} × {size}", c.section.barrels) } else { size }
}

/// Manning flow of the full section in m³/s; `None` for force mains, shapes from tables and pipes that do not fall.
fn capacity(m: &SwmmModel, c: &Conduit) -> Option<f64> {
    let slope = m.conduit_slope(c).filter(|s| *s > 0.0)?;
    let (area, radius) = c.section.full_section().filter(|_| c.section.shape != XsectShape::ForceMain && c.roughness > 0.0)?;
    let k = m.options.flow_units.meters_per_length();
    Some(area * k * k * (radius * k).powf(2.0 / 3.0) * slope.sqrt() / c.roughness * f64::from(c.section.barrels.max(1)))
}

// --- Table below the drawing ---------------------------------------------------------------

/// A line of the table: values at the nodes, at pipe ends, or of the pipes between them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    Node,
    Size,
    Slope,
    Length,
    Chainage,
    Ground,
    Invert,
    PipeInverts,
    Depth,
    Cover,
    Water,
    Highest,
    Pressure,
}

impl Row {
    pub fn all(drainage: bool) -> &'static [Self] {
        if drainage {
            &[
                Self::Node, Self::Size, Self::Slope, Self::Length, Self::Chainage, Self::Ground, Self::Invert, Self::PipeInverts,
                Self::Depth, Self::Cover, Self::Water, Self::Highest,
            ]
        } else {
            &[Self::Node, Self::Size, Self::Length, Self::Chainage, Self::Invert, Self::Water, Self::Pressure, Self::Highest]
        }
    }

    pub fn usual(self) -> bool {
        !matches!(self, Self::PipeInverts | Self::Cover | Self::Highest)
    }

    /// The values belong to the links.
    pub fn of_links(self) -> bool {
        matches!(self, Self::Size | Self::Slope | Self::Length)
    }

    /// Two values at a node: where one pipe ends and the next one begins.
    pub fn at_ends(self) -> bool {
        matches!(self, Self::PipeInverts | Self::Cover)
    }

    pub fn title(self, s: &Section) -> String {
        let unit = s.length_unit;
        match (self, s.drainage) {
            (Self::Node, _) => "Node".into(),
            (Self::Size, _) => "Pipe".into(),
            (Self::Slope, _) => "Slope, %".into(),
            (Self::Length, _) => format!("Length, {unit}"),
            (Self::Chainage, _) => format!("Distance, {unit}"),
            (Self::Ground, _) => format!("Ground, {unit}"),
            (Self::Invert, true) => format!("Invert, {unit}"),
            (Self::Invert, false) => format!("Elevation, {unit}"),
            (Self::PipeInverts, _) => format!("Pipe inverts, {unit}"),
            (Self::Depth, _) => format!("Depth, {unit}"),
            (Self::Cover, _) => format!("Cover, {unit}"),
            (Self::Water, true) => format!("Water level, {unit}"),
            (Self::Water, false) => format!("Head, {unit}"),
            (Self::Highest, true) => format!("Highest level, {unit}"),
            (Self::Highest, false) => format!("Highest head, {unit}"),
            (Self::Pressure, _) => format!("Pressure, {unit}"),
        }
    }

    /// Value at a node, or of the link that starts there.
    pub fn text(self, s: &Section, l: Option<&Levels>, i: usize) -> String {
        let (Some(n), r) = (s.stations.get(i), s.reaches.get(i)) else { return String::new() };
        let some = |v: Option<f64>, d: usize| v.filter(|v| v.is_finite()).map_or(String::new(), |v| fixed(v, d));
        let head = l.and_then(|l| l.heads.get(i)).copied();
        match self {
            Self::Node => n.element.id.clone(),
            Self::Size => r.map(|r| r.size.clone()).unwrap_or_default(),
            Self::Slope => some(r.and_then(|r| r.slope).map(|v| v * 100.0), 2),
            Self::Length => some(r.and_then(|r| r.length), 1),
            Self::Chainage => fixed(n.chainage, 1),
            Self::Ground => some(n.ground, 2),
            Self::Invert => some(n.bottom, 2),
            Self::Depth => some(n.ground.zip(n.bottom).map(|(g, b)| g - b), 2),
            Self::Water => some(head, 2),
            Self::Highest => some(n.heads.map(|h| h.1), 2),
            Self::Pressure => some(head.zip(n.bottom).map(|(h, b)| h - b), 2),
            Self::PipeInverts | Self::Cover => {
                let [a, b] = self.pair(s, i);
                if a == b || b.is_empty() { a } else if a.is_empty() { b } else { format!("{a} / {b}") }
            }
        }
    }

    /// Values of the pipe that ends at a node and of the one that begins there.
    pub fn pair(self, s: &Section, i: usize) -> [String; 2] {
        let before = i.checked_sub(1).and_then(|k| s.reaches.get(k)).map(|r| (r, 1));
        [before, s.reaches.get(i).map(|r| (r, 0))].map(|end| {
            let Some((r, k)) = end else { return String::new() };
            let Some(z) = r.inverts.map(|z| z[k]) else { return String::new() };
            let cover = || s.stations[i].ground.zip(r.height).map(|(g, h)| g - z - h);
            let v = if self == Self::Cover { cover() } else { Some(z) };
            v.map_or(String::new(), |v| fixed(v, 2))
        })
    }
}

/// Values along the path as a table: one line per node with the link that follows it.
pub fn rows(doc: &Document, s: &Section, l: Option<&Levels>, tracks: &[super::data::Quantity], period: usize) -> super::Rows {
    use super::data::class;
    let columns = || Row::all(s.drainage).iter().filter(|r| r.of_links() || **r != Row::Node);
    let titles = columns().map(|r| r.title(s));
    let unit = |q: &super::data::Quantity| Some(q.unit(doc)).filter(|u| !u.is_empty()).map_or(String::new(), |u| format!(", {u}"));
    let mut out = vec![["Node".to_owned(), "Link".to_owned()].into_iter().chain(titles)
        .chain(tracks.iter().map(|q| format!("{}{}", q.name(doc), unit(q)))).collect::<Vec<_>>()];
    for (i, n) in s.stations.iter().enumerate() {
        let r = s.reaches.get(i);
        let mut row = vec![n.element.id.clone(), r.map(|r| r.element.id.clone()).unwrap_or_default()];
        row.extend(columns().map(|c| c.text(s, l, i).replace('−', "-")));
        row.extend(tracks.iter().map(|q| {
            let applies = |e: &Element| super::data::Quantity::computed(doc, e.kind).contains(q);
            let Some(e) = [Some(&n.element), r.map(|r| &r.element)].into_iter().flatten().find(|e| applies(e)) else {
                return String::new();
            };
            let sign = if class(e.kind) == 1 && q.is_signed_flow() && r.is_some_and(|r| !r.forward) { -1.0 } else { 1.0 };
            q.source(doc, e).and_then(|s| s.at(period)).map_or(String::new(), |v| super::exact(v * sign))
        }));
        out.push(row);
    }
    out
}

/// One line about the path, for the heading.
pub fn summary(s: &Section) -> String {
    format!("{} {}, {} nodes", trim((s.length() * 10.0).round() / 10.0), s.length_unit, s.stations.len())
}

#[cfg(test)]
mod tests {
    use uyuflow_core::epanet::results::NodeParameter;
    use uyuflow_core::swmm::engine::SwmmEngine;

    use super::*;
    use crate::element::Kind;
    use crate::results::path::Graph;
    use crate::results::view_tests::simulated;

    fn sewer() -> (Document, Section) {
        let doc = simulated("SWMM showcase");
        let path = Graph::of(doc.model()).to_outfall(&Element::new(Kind::Manhole, "MH1")).unwrap();
        let s = Section::of(&doc, &path);
        (doc, s)
    }

    #[test]
    fn chainage_is_the_sum_of_the_lengths() {
        let (doc, s) = sewer();
        let m = doc.swmm().unwrap();
        let mut sum = 0.0;
        for (st, r) in s.stations.iter().zip(&s.reaches) {
            assert_eq!(st.chainage, sum);
            sum += m.conduit(&r.element.id).unwrap().length;
        }
        assert_eq!(s.length(), sum);
        assert!(s.reaches.iter().all(|r| r.length.is_some()));
        assert!((s.place(200.0) - 200.0).abs() < 1e-9);
        assert_eq!(s.stations[1].chainage, 145.0);
    }

    #[test]
    fn levels_are_invert_plus_depth() {
        let (doc, s) = sewer();
        let r = doc.swmm_results().unwrap();
        for period in 0..r.periods() {
            let l = s.levels(&doc, period).unwrap();
            for (i, st) in s.stations.iter().enumerate() {
                let depth = r.node_value(&st.element.id, SwmmNodeParameter::Depth, period).unwrap();
                assert!((l.heads[i] - st.bottom.unwrap() - depth).abs() < 2e-3, "{} {period}", st.element.id);
                assert!(l.heads[i] <= st.heads.unwrap().1);
            }
            for (i, reach) in s.reaches.iter().enumerate() {
                let v = r.link_value(&reach.element.id, SwmmLinkParameter::Velocity, period).unwrap();
                for k in 0..2 {
                    assert!((l.energy[i][k] - l.water[i][k] - v * v / 19.6133).abs() < 1e-9);
                    // Water never lies below the pipe.
                    assert!(l.water[i][k] >= reach.inverts.unwrap()[k]);
                }
            }
        }
        assert!(s.levels(&doc, r.periods()).is_none());
    }

    #[test]
    fn surcharge_and_flooding_agree_with_the_engine() {
        let (doc, s) = sewer();
        let r = doc.swmm_results().unwrap();
        let mut seen = [0; 3];
        for period in 0..r.periods() {
            let l = s.levels(&doc, period).unwrap();
            for (st, c) in s.stations.iter().zip(&l.conditions) {
                let flooding = r.node_value(&st.element.id, SwmmNodeParameter::Flooding, period).unwrap();
                assert!(flooding == 0.0 || *c == Condition::Flooded);
                seen[*c as usize] += 1;
            }
        }
        // The storm of the sample overloads the upper reaches for a while.
        assert!(seen.iter().all(|n| *n > 0), "{seen:?}");
        // Under a closed cover the water rises above the ground without leaving.
        let mut m = SwmmModel::clone(doc.swmm().unwrap());
        m.options.allow_ponding = false;
        m.junctions.iter_mut().for_each(|j| j.surcharge_depth = 50.0);
        let r = SwmmEngine::run(&m).unwrap();
        let mut closed = Document::new(Model::Swmm(m.into()));
        let model = closed.model().clone();
        closed.set_results(Results::Swmm(r.into()), model);
        let path = Graph::of(closed.model()).to_outfall(&Element::new(Kind::Manhole, "MH1")).unwrap();
        let c = Section::of(&closed, &path);
        let above = (0..closed.results().unwrap().periods()).filter_map(|i| c.levels(&closed, i));
        assert!(above.flat_map(|l| l.conditions).all(|c| c != Condition::Flooded));
        assert!(c.stations[0].heads.unwrap().1 > c.stations[0].rim.unwrap() + 1.0);
        let mh1 = &s.stations[0];
        assert_eq!((mh1.rim, mh1.bottom, mh1.width), (Some(915.0), Some(912.0), 1.0));
    }

    #[test]
    fn full_flow_agrees_with_the_report() {
        let (doc, s) = sewer();
        let report = &doc.swmm_results().unwrap().report;
        let summary = &report[report.find("Link Flow Summary").unwrap()..];
        for r in &s.reaches {
            let line = summary.lines().find(|l| l.split_whitespace().next() == Some(&r.element.id)).unwrap();
            // Link, type, largest flow, day, time, velocity, share of the full flow, share of the full depth.
            let f: Vec<&str> = line.split_whitespace().collect();
            let (most, share): (f64, f64) = (f[2].parse().unwrap(), f[6].parse().unwrap());
            assert!((most / r.capacity.unwrap() - share).abs() < 0.006, "{}: {most} {share} {:?}", r.element.id, r.capacity);
        }
    }

    #[test]
    fn a_path_against_the_flow_turns_signs_and_ends() {
        let (doc, s) = sewer();
        let path = Graph::of(doc.model()).to_outfall(&Element::new(Kind::Manhole, "MH1")).unwrap().reversed();
        let back = Section::of(&doc, &path);
        let n = s.reaches.len();
        for (i, r) in s.reaches.iter().enumerate() {
            let b = &back.reaches[n - 1 - i];
            assert!(r.forward && !b.forward);
            let z = r.inverts.unwrap();
            assert_eq!(b.inverts, Some([z[1], z[0]]));
            assert_eq!(b.slope, r.slope.map(|s| -s));
        }
        let flow = [super::super::data::Quantity::Map(crate::canvas::symbology::Field::SwmmLink(SwmmLinkParameter::Flow))];
        let number = |rows: &super::super::Rows, i: usize| rows[i].last().unwrap().parse::<f64>().unwrap();
        let (a, b) = (rows(&doc, &s, None, &flow, 7), rows(&doc, &back, None, &flow, 7));
        assert_eq!(number(&a, 1), -number(&b, n));
        assert_eq!(a[0].last().unwrap(), "Flow, L/s");
    }

    #[test]
    fn supply_sections_show_heads_and_pressures() {
        let doc = simulated("EPANET showcase");
        let g = Graph::of(doc.model());
        let path = g.between(&Element::new(Kind::Reservoir, "R_WTP"), &Element::new(Kind::Junction, "J8")).unwrap();
        let s = Section::of(&doc, &path);
        let r = doc.epanet_results().unwrap();
        let l = s.levels(&doc, 5).unwrap();
        // The reservoir has a head but no elevation; the pump has no length but some room.
        assert_eq!((s.stations[0].bottom, s.reaches[0].length), (None, None));
        assert!(s.reaches.iter().any(|r| r.length.is_none()) && s.width() > s.length());
        assert_eq!(s.stations[1].chainage, 0.0);
        for (i, st) in s.stations.iter().enumerate().skip(1) {
            let p = r.node_value(&st.element.id, NodeParameter::Pressure, 5).unwrap();
            assert!((Row::Pressure.text(&s, Some(&l), i).parse::<f64>().unwrap() - p).abs() < 0.006);
        }
        let v = r.link_value(&s.reaches[1].element.id, uyuflow_core::epanet::results::LinkParameter::Velocity, 5).unwrap();
        assert!((l.energy[1][0] - l.heads[1] - v * v / 19.6133).abs() < 1e-9);
    }

    #[test]
    fn sizes_read_like_on_a_drawing() {
        assert_eq!([300.0, 0.45, 1.0].map(trim), ["300", "0.45", "1"]);
        let (_, s) = sewer();
        assert_eq!((s.reaches[0].size.as_str(), s.reaches[0].shape.as_deref()), ("400 mm", None));
        assert_eq!((s.reaches[4].size.as_str(), s.reaches[4].shape.as_deref()), ("750 × 1000 mm", Some("Rect closed")));
        assert_eq!(Row::Slope.text(&s, None, 0), "2.41");
        assert_eq!(Row::PipeInverts.text(&s, None, 2), "905.20 / 905.55");
        assert_eq!(Row::Depth.text(&s, None, 0), "3.00");
    }
}
