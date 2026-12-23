//! Proposed hydrants, isolation valves and service pipes. They are suggestions for the designer,
//! never part of the model, and are drawn only on request.

use std::collections::HashMap;

use super::Edge;
use crate::geo::grid::{LineGrid, PointGrid};
use crate::geometry::{Point2, point_along, point_in_polygon, polyline_length, segment_intersection};

/// Which proposals to draw. All lengths in metres on the ground. The values are the engineer's:
/// there are no defaults.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ProposalRules {
    pub hydrants: Option<HydrantRule>,
    /// Isolation valves on all but one main at every node with three or more mains, if the mains
    /// have at least this diameter in mm.
    pub isolation_valves_from_mm: Option<f64>,
    /// Service pipes from mapped buildings to the nearest main.
    pub services: Option<ServiceRule>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HydrantRule {
    /// No point of a main is farther from a hydrant than this.
    pub reach_m: f64,
    /// Smallest main that may carry hydrants.
    pub min_main_mm: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ServiceRule {
    pub diameter_mm: f64,
    /// Buildings farther from every main stay without a service pipe.
    pub max_length_m: f64,
}

/// Numbers of proposed objects, listed apart from the quantities of the model.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ProposalCount {
    pub hydrants: usize,
    pub isolation_valves: usize,
    pub service_pipes: usize,
    pub service_length_m: f64,
}

/// Hydrants on the mains. Candidates are at most `reach` apart along every main and are dropped
/// only if another hydrant stands within half of it, which keeps the promise of the rule.
pub(super) fn hydrants(edges: &[Edge], rule: HydrantRule, metres: f64) -> Vec<Point2> {
    let reach = rule.reach_m / metres;
    let mut placed = PointGrid::new(reach);
    let mut out = Vec::new();
    for e in edges.iter().filter(|e| e.main_mm.is_some_and(|d| d >= rule.min_main_mm)) {
        let parts = (polyline_length(&e.points) / reach).ceil().clamp(1.0, 100_000.0) as usize;
        for i in 0..=parts {
            let Some((p, _)) = point_along(&e.points, i as f64 / parts as f64) else { continue };
            if placed.nearest(p, 1, reach / 2.0).is_empty() {
                placed.insert(p);
                out.push(p);
            }
        }
    }
    out
}

/// Valves on n - 1 of the n mains that meet at a node, `offset` away from it, with the direction
/// of the main in degrees.
pub(super) fn isolation_valves(edges: &[Edge], min_mm: f64, offset: f64) -> Vec<(Point2, f64)> {
    let mut ends: HashMap<(u64, u64), Vec<(usize, bool)>> = HashMap::new();
    let mut order = Vec::new();
    for (i, e) in edges.iter().enumerate().filter(|(_, e)| e.main_mm.is_some_and(|d| d >= min_mm)) {
        for (p, start) in [(e.points.first(), true), (e.points.last(), false)] {
            let Some(p) = p else { continue };
            let key = (p.x.to_bits(), p.y.to_bits());
            let list = ends.entry(key).or_default();
            if list.is_empty() {
                order.push(key);
            }
            list.push((i, start));
        }
    }
    let mut out = Vec::new();
    for branches in order.iter().map(|k| &ends[k]).filter(|b| b.len() >= 3) {
        for (i, start) in &branches[1..] {
            let points = &edges[*i].points;
            let length = polyline_length(points);
            // A third at most, so that valves of both ends stay apart.
            let f = if length > 0.0 { (offset / length).min(1.0 / 3.0) } else { continue };
            out.extend(point_along(points, if *start { f } else { 1.0 - f }).map(|(p, a)| (p, a.to_degrees())));
        }
    }
    out
}

/// Straight service pipes from the outline of each building to the nearest main.
pub(super) fn services(edges: &[Edge], buildings: &[Vec<Point2>], rule: ServiceRule, metres: f64) -> Vec<[Point2; 2]> {
    let limit = rule.max_length_m / metres;
    let mut mains = LineGrid::new(limit.max(1.0));
    for (i, e) in edges.iter().enumerate().filter(|(_, e)| e.main_mm.is_some()) {
        mains.insert(i, &e.points);
    }
    let mut out = Vec::new();
    for outline in buildings {
        let Some(center) = crate::geometry::polygon_centroid(outline) else { continue };
        let size = outline.iter().map(|p| p.distance(center)).fold(0.0, f64::max);
        let Some(hit) = mains.nearest(center, limit + size, |_| true) else { continue };
        // Leaves the building at the wall nearest to the main; a main below the building has none.
        let wall = (0..outline.len())
            .filter_map(|i| segment_intersection(center, hit.point, outline[i], outline[(i + 1) % outline.len()]))
            .max_by(|a, b| a.1.total_cmp(&b.1));
        let Some((wall, ..)) =
            wall.filter(|w| !point_in_polygon(hit.point, outline) && w.0.distance(hit.point) <= limit)
        else {
            continue;
        };
        if wall.distance(hit.point) > 0.0 {
            out.push([wall, hit.point]);
        }
    }
    out
}
