//! Checks of the drawing with a uniform grid as spatial index.

use std::collections::HashMap;

use super::{Fix, Net, Report, Rule};
use crate::geometry::{BBox, Point2, polyline_length, project_on_segment, segment_intersection};
use crate::units::FT_TO_M;
use crate::util::fmt_trim;

type Cell = (i64, i64);

/// Buckets of a uniform grid.
struct Grid {
    size: f64,
    cells: HashMap<Cell, Vec<usize>>,
}

impl Grid {
    fn cell(&self, p: Point2) -> Cell {
        ((p.x / self.size).floor() as i64, (p.y / self.size).floor() as i64)
    }

    /// Files segment `a`-`b`, widened by `tol`, under every cell it touches, column by column.
    fn insert(&mut self, i: usize, a: Point2, b: Point2, tol: f64) {
        let (a, b) = if a.x <= b.x { (a, b) } else { (b, a) };
        let first = ((a.x - tol) / self.size).floor() as i64;
        let last = ((b.x + tol) / self.size).floor() as i64;
        for cx in first..=last {
            let (y0, y1) = if b.x > a.x {
                let y_at = |x: f64| a.y + (b.y - a.y) * ((x - a.x) / (b.x - a.x)).clamp(0.0, 1.0);
                (y_at(cx as f64 * self.size - tol), y_at((cx + 1) as f64 * self.size + tol))
            } else {
                (a.y, b.y)
            };
            let bottom = ((y0.min(y1) - tol) / self.size).floor() as i64;
            let top = ((y0.max(y1) + tol) / self.size).floor() as i64;
            for cy in bottom..=top {
                self.cells.entry((cx, cy)).or_default().push(i);
            }
        }
    }
}

/// Damaged files can hold coordinates that no place on earth has.
fn usable(p: Point2) -> bool {
    p.x.abs() < 1e9 && p.y.abs() < 1e9
}

/// Distances in the drawing are in metres when the coordinate system is known, else in map units.
pub(super) fn check(net: &Net, r: &mut Report) {
    let n = net.graph.nodes.len();
    // Readers place nodes without coordinates at the origin; one real node may lie there.
    let at_origin = |p: Point2| p.x == 0.0 && p.y == 0.0;
    let origin = net.pos.iter().filter(|p| at_origin(**p)).count();
    let placed: Vec<bool> = net.pos.iter().map(|p| usable(*p) && (origin < 2 || !at_origin(*p))).collect();
    let lost: Vec<usize> = (0..n).filter(|&i| !placed[i]).collect();
    if !lost.is_empty() {
        r.add(Rule::NoPosition, net.all_nodes(lost.iter().copied()), format!(
            "{} nodes have no usable coordinates.", lost.len()
        ))
            .hint("Place them on the map. They do not affect the hydraulics, but the checks of the drawing leave them out.");
    }
    let corners = net.pos.iter().zip(&placed).filter(|(_, ok)| **ok).map(|(p, _)| *p);
    let Some(bounds) = BBox::from_points(corners) else {
        if n > 0 {
            r.skip("Overlaps, crossings and drawn lengths", "No node has coordinates.");
        }
        return;
    };
    // Metres per map unit in both directions, taken at the middle of the network.
    let c = bounds.center();
    let (sx, sy) = net.crs.map_or((1.0, 1.0), |crs| {
        let d = if crs.is_geographic() { 1e-3 } else { 1.0 };
        (crs.distance_m(c, Point2::new(c.x + d, c.y)) / d, crs.distance_m(c, Point2::new(c.x, c.y + d)) / d)
    });
    if !(sx > 0.0 && sy > 0.0 && sx.is_finite() && sy.is_finite()) {
        r.skip("Overlaps, crossings and drawn lengths", "The coordinates do not fit the project's coordinate system.");
        return;
    }
    let local = |p: Point2| Point2::new((p.x - c.x) * sx, (p.y - c.y) * sy);
    let pos: Vec<Point2> = net.pos.iter().map(|p| local(*p)).collect();
    // Drawn route of each link whose ends are placed; bad vertices are left out.
    let lines: Vec<Vec<Point2>> = net.graph.ends.iter().zip(&net.vertices).map(|(e, v)| match *e {
        Some((a, b)) if placed[a] && placed[b] && a != b => std::iter::once(pos[a])
            .chain(v.iter().filter(|p| usable(**p)).map(|p| local(*p)))
            .chain([pos[b]])
            .collect(),
        _ => Vec::new(),
    }).collect();
    let mut drawn: Vec<f64> = lines.iter().map(|l| polyline_length(l)).filter(|d| *d > 0.0).collect();
    drawn.sort_by(f64::total_cmp);
    let median = drawn.get(drawn.len() / 2).copied().unwrap_or(0.0);

    lengths(net, &lines, r);

    let tol = if net.crs.is_some() { net.options.snap_distance } else { 0.005 * median };
    if !(tol > 0.0) {
        r.skip("Overlaps and crossings", "Every link is drawn with zero length.");
        return;
    }
    let distance = |d: f64| if net.crs.is_some() { net.length(d) } else { format!("{} map units", fmt_trim(d, 3)) };

    // Nodes on top of each other, except the two ends of one link.
    let mut near = Grid { size: tol, cells: HashMap::new() };
    for i in (0..n).filter(|&i| placed[i]) {
        let (cx, cy) = near.cell(pos[i]);
        let close = (cx - 1..=cx + 1)
            .flat_map(|x| (cy - 1..=cy + 1).map(move |y| (x, y)))
            .filter_map(|c| near.cells.get(&c))
            .flatten().copied()
            .find(|&j| pos[i].distance(pos[j]) <= tol && !net.graph.neighbors(i).iter().any(|(_, o)| *o == j));
        if let Some(j) = close {
            r.add(Rule::NearNodes, net.all_nodes([j, i]), format!(
                "{} and {} are {} apart and not connected.",
                net.nodes[j].label(), net.nodes[i].label(), distance(pos[i].distance(pos[j]))
            )).hint("If they are the same point, delete one and connect its links to the other.");
        }
        near.cells.entry((cx, cy)).or_default().push(i);
    }

    let longest = lines.iter().flat_map(|l| l.windows(2)).map(|w| w[0].distance(w[1])).fold(0.0, f64::max);
    // A single stray coordinate must not fill memory with the cells of one endless segment.
    let mut grid = Grid { size: median.max(longest / 10_000.0).max(4.0 * tol), cells: HashMap::new() };
    let segments: Vec<(usize, Point2, Point2)> =
        lines.iter().enumerate().flat_map(|(l, v)| v.windows(2).map(move |w| (l, w[0], w[1]))).collect();
    for (i, &(_, a, b)) in segments.iter().enumerate() {
        grid.insert(i, a, b, tol);
    }
    let ends = |l: usize| net.graph.ends[l].expect("only connected links are drawn");
    let at_end = |l: usize, p: Point2| {
        let (a, b) = ends(l);
        pos[a].distance(p) <= tol || pos[b].distance(p) <= tol
    };

    for i in (0..n).filter(|&i| placed[i]) {
        let mut last = None;
        for &s in grid.cells.get(&grid.cell(pos[i])).into_iter().flatten() {
            let (l, a, b) = segments[s];
            let (e0, e1) = ends(l);
            if e0 == i || e1 == i || last == Some(l) || at_end(l, pos[i]) {
                continue;
            }
            let d = project_on_segment(pos[i], a, b).0.distance(pos[i]);
            if d <= tol {
                last = Some(l);
                let mut e = net.node(i);
                e.extend(net.link(l));
                r.add(Rule::NodeOnLink, e, format!(
                    "{} lies on {} ({} from its axis) but water cannot pass between them.",
                    net.nodes[i].label(), net.links[l].label(), distance(d)
                )).hint("Split the link at the node if they are connected in reality.");
            }
        }
    }

    let mut pairs: Vec<(usize, usize, Point2)> = Vec::new();
    for (cell, items) in &grid.cells {
        for (k, &s) in items.iter().enumerate() {
            let (l, a, b) = segments[s];
            for &t in &items[k + 1..] {
                let (m, p, q) = segments[t];
                if l == m {
                    continue;
                }
                // Both segments are filed in the cell of the crossing, so each one is found once.
                if let Some((x, ..)) = segment_intersection(a, b, p, q)
                    && grid.cell(x) == *cell && !at_end(l, x) && !at_end(m, x)
                {
                    pairs.push((l.min(m), l.max(m), x));
                }
            }
        }
    }
    pairs.sort_by_key(|p| (p.0, p.1));
    pairs.dedup_by_key(|p| (p.0, p.1));
    for (l, m, x) in pairs {
        let mut e = net.link(l);
        e.extend(net.link(m));
        r.add(Rule::Crossing, e, format!(
            "{} and {} cross at X {}, Y {} without a node.", net.links[l].label(), net.links[m].label(),
            fmt_trim(x.x / sx + c.x, 5), fmt_trim(x.y / sy + c.y, 5)
        )).hint("Correct if they pass at different depths; otherwise connect them with a node.");
    }

    let mut routes: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
    for l in (0..lines.len()).filter(|&l| !lines[l].is_empty() && net.lengths[l].is_some()) {
        let (a, b) = ends(l);
        routes.entry((a.min(b), a.max(b))).or_default().push(l);
    }
    let mut repeated: Vec<(usize, usize)> = Vec::new();
    for group in routes.values().filter(|g| g.len() > 1) {
        for (k, &m) in group.iter().enumerate().skip(1) {
            let same = |&&l: &&usize| {
                let covers = |x: &[Point2], y: &[Point2]| {
                    x.iter().all(|p| crate::geometry::distance_to_polyline(*p, y) <= tol)
                };
                covers(&lines[l], &lines[m]) && covers(&lines[m], &lines[l])
            };
            if let Some(&l) = group[..k].iter().find(same) {
                repeated.push((l, m));
            }
        }
    }
    repeated.sort_unstable();
    for (l, m) in repeated {
        let mut e = net.link(l);
        e.extend(net.link(m));
        r.add(Rule::RepeatedLink, e, format!(
            "{} and {} join the same nodes on the same route, so they carry the flow together.",
            net.links[l].label(), net.links[m].label()
        )).hint("Delete one of them unless two parallel pipes really exist.");
    }
}

/// Entered against drawn length, and links too short for a stable solution.
fn lengths(net: &Net, lines: &[Vec<Point2>], r: &mut Report) {
    for (l, entered) in net.lengths.iter().enumerate() {
        if let Some(d) = entered.filter(|d| *d > 0.0 && *d < net.options.short_link) {
            r.add(Rule::ShortLink, net.link(l), format!("The length is only {}.", net.length(d)))
                .hint("Merge it with its neighbour or check the unit; very short links slow the solver down.");
        }
    }
    let Some(crs) = net.crs else {
        r.skip("Entered length against the drawing", "The coordinate system of the project is not set.");
        return;
    };
    for (l, entered) in net.lengths.iter().enumerate() {
        let (Some(entered), Some((a, b)), false) = (*entered, net.graph.ends[l], lines[l].is_empty()) else { continue };
        let mut p = net.pos[a];
        let mut drawn = 0.0;
        for q in net.vertices[l].iter().copied().filter(|p| usable(*p)).chain([net.pos[b]]) {
            drawn += crs.distance_m(p, q);
            p = q;
        }
        let tolerance = (net.options.length_tolerance * drawn).max(1.0);
        if !(entered > 0.0 && drawn.is_finite()) || (entered - drawn).abs() <= tolerance {
            continue;
        }
        let percent = if drawn > 0.0 { format!(" ({:+.0} %)", 100.0 * (entered - drawn) / drawn) } else { String::new() };
        let f = r.add(Rule::LengthMismatch, net.link(l), format!(
            "The entered length is {}, the drawn one {}{percent}.", net.length(entered), net.length(drawn)
        ));
        f.hint("Check for a missing vertex, a wrong scale or a typing error.");
        if drawn >= net.options.short_link {
            f.fix(Fix::SetLength {
                link: net.graph.links[l].clone(),
                length: (100.0 * if net.si { drawn } else { drawn / FT_TO_M }).round() / 100.0,
            });
        }
    }
}
