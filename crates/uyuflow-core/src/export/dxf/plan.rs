//! Layout of the plan: scale, symbols, labels without overlaps, frame.

use super::symbols::{self as s, Block};
use super::text::{Placer, Slab, width};
use super::writer::{HAlign, Header, Layer, Style, VAlign, Writer};
use super::*;
use crate::geo::osm::{BuildingUse, OsmData};
use crate::geometry::{point_along, polygon_centroid, polyline_length};

/// Line pitch of a label in text heights.
const PITCH: f64 = 1.5;

/// 1, 2, 2.5 and 5 times powers of ten.
fn standard_scale(v: f64, up: bool) -> f64 {
    let decade = 10f64.powf(v.log10().floor());
    let steps = [1.0, 2.0, 2.5, 5.0, 10.0].map(|k| k * decade);
    if up {
        steps.into_iter().find(|s| *s >= v * (1.0 - 1e-9)).unwrap_or(10.0 * decade)
    } else {
        steps.into_iter().rev().find(|s| *s <= v * (1.0 + 1e-9)).unwrap_or(decade)
    }
}

/// Next of 1, 2 and 5 times powers of ten.
pub(super) fn nice(v: f64) -> f64 {
    let decade = 10f64.powf(v.log10().floor());
    [1.0, 2.0, 5.0, 10.0].map(|k| k * decade).into_iter().find(|s| *s >= v * (1.0 - 1e-9)).unwrap_or(10.0 * decade)
}

/// Scale at which the plan fits an A1 sheet beside the title block, or a larger one if the pipes
/// would otherwise be too short for their labels: down to a quarter, which is four by four sheets.
fn automatic_scale(extent: BBox, edges: &[Edge], metres: f64) -> f64 {
    let sheet = (extent.width() * metres / 0.60).max(extent.height() * metres / 0.55);
    let mut lengths: Vec<f64> =
        edges.iter().filter(|e| !e.label.is_empty()).map(|e| polyline_length(&e.points) * metres).collect();
    lengths.sort_by(f64::total_cmp);
    let labels = lengths.get(lengths.len() / 2).copied().filter(|l| *l > 0.0).map_or(f64::INFINITY, |l| l / 0.045);
    if labels >= sheet { standard_scale(sheet, true) } else { standard_scale(labels.max(sheet / 4.0), false) }
}

struct Plan {
    w: Writer,
    /// Drawing units per millimetre of paper.
    u: f64,
    /// Text height in drawing units.
    h: f64,
    /// Symbols and labels: never covered.
    solid: Placer,
    /// Pipes: avoided where possible.
    lines: Placer,
    extent: BBox,
    placed: usize,
    left_out: usize,
}

impl Plan {
    fn grow(&mut self, s: &Slab) {
        let r = s.half.0.hypot(s.half.1);
        let b = &mut self.extent;
        *b = BBox::new(
            b.min_x.min(s.center.x - r),
            b.min_y.min(s.center.y - r),
            b.max_x.max(s.center.x + r),
            b.max_y.max(s.center.y + r),
        );
    }

    fn symbol(&mut self, layer: &Layer, block: Block, at: Point2, angle: f64, color: Option<i16>, attrs: &[Attr]) {
        self.w.insert(layer, block, at, self.u, angle, Style { color, dashed: false }, attrs);
        let (r, flat) = (block.radius() * self.u, matches!(block, Block::Flow | Block::IsolationValve));
        let (sin, cos) = angle.to_radians().sin_cos();
        // Slim signs on a pipe leave room for the text beside it.
        self.solid.add(Slab { center: at, dir: (cos, sin), half: (r, if flat { 0.55 * r } else { r }) });
    }

    /// Label beside a point: the most detailed variant at the place that hides least.
    fn beside(&mut self, layer: &Layer, at: Point2, radius: f64, variants: &[Vec<String>]) {
        if variants.iter().all(Vec::is_empty) {
            return;
        }
        /// Penalty, slab, tier, side and whether a leader is needed.
        type Place = (f64, Slab, usize, (f64, f64), bool);
        const SIDES: [(f64, f64); 8] =
            [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)];
        let (h, r) = (self.h, radius * self.u);
        let mut best: Option<Place> = None;
        for (tier, lines) in variants.iter().enumerate().filter(|(_, l)| !l.is_empty()) {
            let half = (
                lines.iter().map(|l| width(l)).fold(0.0, f64::max) * h / 2.0,
                (1.0 + PITCH * (lines.len() - 1) as f64) * h / 2.0,
            );
            for far in [false, true] {
                let gap = r + if far { 3.5 * h } else { 0.5 * h };
                for (i, (sx, sy)) in SIDES.into_iter().enumerate() {
                    let k = if sx != 0.0 && sy != 0.0 { 0.72 } else { 1.0 };
                    let center = Point2::new(at.x + sx * (gap * k + half.0), at.y + sy * (gap * k + half.1));
                    let slab = Slab::upright(center, half.0 + 0.25 * h, half.1 + 0.3 * h);
                    let base = tier as f64 * 1.2 + if far { 0.7 } else { 0.0 } + i as f64 * 0.03;
                    if best.as_ref().is_some_and(|b| b.0 <= base) || !self.solid.is_free(&slab) {
                        continue;
                    }
                    let cost = base + self.lines.conflicts(&slab) as f64;
                    if best.as_ref().is_none_or(|b| cost < b.0) {
                        best = Some((cost, slab, tier, (sx, sy), far));
                    }
                }
            }
        }
        let Some((_, slab, tier, (sx, sy), far)) = best else {
            self.left_out += 1;
            return;
        };
        let lines = &variants[tier];
        let half = (slab.half.0 - 0.25 * h, slab.half.1 - 0.3 * h);
        let (align, x) = match sx {
            s if s > 0.0 => (HAlign::Left, slab.center.x - half.0),
            s if s < 0.0 => (HAlign::Right, slab.center.x + half.0),
            _ => (HAlign::Center, slab.center.x),
        };
        for (i, line) in lines.iter().enumerate() {
            let y = slab.center.y + half.1 - h - PITCH * h * i as f64;
            self.w.text(layer, line, Point2::new(x, y), h, 0.0, align, VAlign::Baseline);
        }
        if far {
            let k = if sx != 0.0 && sy != 0.0 { 0.72 } else { 1.0 };
            let point = |d: f64| Point2::new(at.x + sx * d * k, at.y + sy * d * k);
            self.w.line(layer, point(r * 1.1), point(r + 3.2 * h));
        }
        self.solid.add(slab);
        self.grow(&slab);
        self.placed += 1;
    }

    /// Text along a line, readable from below or from the right, clear of bends.
    /// `above` is the preferred side.
    fn along(&mut self, layer: &Layer, points: &[Point2], variants: &[String], above: bool) {
        if variants.is_empty() {
            return;
        }
        let (h, total) = (self.h, polyline_length(points));
        let mut best: Option<(f64, Slab, usize, f64)> = None;
        for (tier, text) in variants.iter().enumerate() {
            let half = width(text) * h / 2.0;
            if total < 2.0 * half {
                continue;
            }
            let (room, step) = (total / 2.0 - half, (half * 0.8).max(total / 24.0));
            let shifts = (0..12)
                .map(|i| f64::from((i + 1) / 2) * step * if i % 2 == 0 { 1.0 } else { -1.0 })
                .filter(|s| s.abs() <= room);
            for (i, shift) in shifts.enumerate() {
                let (from, to) = ((total / 2.0 + shift - half) / total, (total / 2.0 + shift + half) / total);
                let (Some((a, _)), Some((b, _))) = (point_along(points, from), point_along(points, to)) else {
                    continue;
                };
                let chord = a.distance(b);
                if chord < 1.9 * half {
                    continue;
                }
                let mut angle = (b.y - a.y).atan2(b.x - a.x).to_degrees();
                // Vertical texts read from the right-hand side of the sheet.
                if angle > 90.0 + 1e-6 {
                    angle -= 180.0;
                } else if angle <= -90.0 + 1e-6 {
                    angle += 180.0;
                }
                let (sin, cos) = angle.to_radians().sin_cos();
                let middle = a.lerp(b, 0.5);
                // How far the line bulges to either side of the text's axis.
                let (mut up, mut down) = (0.0f64, 0.0f64);
                let mut run = 0.0;
                for w in points.windows(2) {
                    run += w[0].distance(w[1]);
                    if run > from * total && run < to * total {
                        let d = (w[1].y - middle.y) * cos - (w[1].x - middle.x) * sin;
                        (up, down) = (up.max(d), down.min(d));
                    }
                }
                if up - down > 1.2 * h {
                    continue;
                }
                for (k, side) in [above, !above].into_iter().enumerate() {
                    let d = if side { up + 1.1 * h } else { down - 1.1 * h };
                    let center = Point2::new(middle.x - sin * d, middle.y + cos * d);
                    let slab = Slab { center, dir: (cos, sin), half: (half + 0.25 * h, 0.75 * h) };
                    let base = tier as f64 * 1.5 + i as f64 * 0.05 + k as f64 * 0.12;
                    if best.as_ref().is_some_and(|b| b.0 <= base) || !self.solid.is_free(&slab) {
                        continue;
                    }
                    let cost = base + self.lines.conflicts(&slab) as f64;
                    if best.as_ref().is_none_or(|b| cost < b.0) {
                        best = Some((cost, slab, tier, angle));
                    }
                }
            }
        }
        match best {
            Some((_, slab, tier, angle)) => {
                self.w.text(layer, &variants[tier], slab.center, h, angle, HAlign::Center, VAlign::Middle);
                self.solid.add(slab);
                self.grow(&slab);
                self.placed += 1;
            }
            None => self.left_out += 1,
        }
    }
}

/// Middle of the longest straight piece, clear of bends, with its direction in radians.
fn straight_spot(points: &[Point2]) -> Option<(Point2, f64)> {
    let w = points.windows(2).max_by(|a, b| a[0].distance(a[1]).total_cmp(&b[0].distance(b[1])))?;
    Some((w[0].lerp(w[1], 0.5), (w[1].y - w[0].y).atan2(w[1].x - w[0].x)))
}

/// Largest ring of a building in drawing coordinates.
struct Footprint {
    outline: Vec<Point2>,
    usage: BuildingUse,
}

pub(super) fn draw(
    scene: Scene,
    frame: &Frame,
    map: Option<&OsmData>,
    o: &DxfOptions,
    job: &Job,
) -> Result<DxfDrawing, DxfError> {
    let mut notes = frame.notes.clone();
    notes.extend(scene.notes.iter().cloned());
    let points = || {
        let s = scene.symbols.iter().map(|s| s.at);
        let e = scene.edges.iter().flat_map(|e| e.points.iter().copied());
        s.chain(e)
            .chain(scene.areas.iter().flat_map(|a| a.points.iter().copied()))
            .chain(scene.texts.iter().map(|t| t.0))
    };
    let network = BBox::from_points(points()).ok_or(DxfError::Empty)?;
    let metres = frame.metres.unwrap_or(1.0);
    let scale = o.scale.unwrap_or_else(|| {
        let size = network.width().max(network.height());
        if size > 0.0 { automatic_scale(network, &scene.edges, metres) } else { 1000.0 }
    });
    let u = scale / 1000.0 / metres;

    // Drawn length against model length, as a median over the pipes.
    let mut ratios: Vec<f64> = scene
        .edges
        .iter()
        .filter_map(|e| Some(polyline_length(&e.points) * metres / e.length_m.filter(|l| *l > 0.0)?))
        .collect();
    ratios.sort_by(f64::total_cmp);
    if let Some(k) = ratios.get(ratios.len() / 2).filter(|k| !(0.8..=1.25).contains(*k)) {
        notes.push(format!(
            "The map is schematic: pipes are typically drawn at {} times their length in the model. Do not measure in \
            this drawing.",
            num3(*k)
        ));
    }

    let mut p = Plan {
        w: Writer::new(),
        u,
        h: o.text_mm * u,
        solid: Placer::new(12.0 * u),
        lines: Placer::new(12.0 * u),
        extent: network,
        placed: 0,
        left_out: 0,
    };
    let check = |done: f64| {
        job.set_progress(done);
        if job.is_cancelled() { Err(DxfError::Cancelled) } else { Ok(()) }
    };
    check(0.05)?;

    // Background first: later entities are drawn above earlier ones.
    let mut roads: Vec<(Vec<Point2>, &str)> = Vec::new();
    let mut footprints: Vec<Footprint> = Vec::new();
    let want_map = map.filter(|_| o.roads || o.buildings || o.proposals.services.is_some());
    match (want_map, &frame.source, &frame.target) {
        (Some(_), None, _) | (Some(_), _, None) => {
            notes.push("Roads and buildings are left out: they need the project's coordinate system.".into());
        }
        (Some(osm), Some(_), Some(crs)) => {
            let project = |g: &GeoCoord| crs.from_geo(*g);
            if o.roads {
                roads = osm
                    .ways
                    .iter()
                    .map(|w| (w.points.iter().map(|q| project(&q.1)).collect(), w.name.as_str()))
                    .collect();
                roads.retain(|r: &(Vec<Point2>, _)| r.0.len() >= 2 && r.0.iter().all(|q| q.is_finite()));
            }
            footprints = osm
                .buildings
                .iter()
                .map(|b| Footprint { outline: b.outline.iter().map(project).collect(), usage: b.usage })
                .filter(|b| b.outline.len() >= 3 && b.outline.iter().all(|q| q.is_finite()))
                .collect();
            notes.push(format!("{}.", crate::geo::map_settings::OSM_ATTRIBUTION));
        }
        (None, ..) => {}
    }
    for (line, _) in &roads {
        p.w.polyline(&s::ROADS, line, false, Style::default(), &[]);
    }
    if o.buildings {
        for b in &footprints {
            let name = format!("UYU_BUILDINGS_{}", b.usage.as_str().to_ascii_uppercase());
            let layer = Layer { name: name.into(), color: 8, weight: 9, dashed: false, title: "".into() };
            p.w.polyline(&layer, &b.outline, true, Style::default(), &[]);
        }
    }
    if let Some(b) = BBox::from_points(
        roads
            .iter()
            .flat_map(|r| r.0.iter())
            .chain(footprints.iter().filter(|_| o.buildings).flat_map(|b| b.outline.iter()))
            .copied(),
    ) {
        let e = p.extent;
        p.extent = BBox::new(e.min_x.min(b.min_x), e.min_y.min(b.min_y), e.max_x.max(b.max_x), e.max_y.max(b.max_y));
    }
    for a in &scene.areas {
        p.w.polyline(&s::SUBCATCHMENTS, &a.points, true, Style::default(), &[]);
        if let (Some(outlet), Some(c)) = (a.outlet, polygon_centroid(&a.points)) {
            p.w.line(&s::SUBCATCHMENT_OUTLETS, c, outlet);
            p.lines.add_line(&[c, outlet], 0.1 * u);
        }
        p.lines.add_line(&a.points, 0.1 * u);
    }
    check(0.1)?;

    let link_color = |v: Option<f64>| scene.link_classes.as_ref().map(|c| c.color(v));
    for e in &scene.edges {
        let drawn = polyline_length(&e.points);
        if drawn > 0.0 {
            // A device's own colour stays; only its line shows the result.
            p.w.polyline(&e.layer, &e.points, false, Style { color: link_color(e.value), dashed: e.dashed }, &e.data);
            p.lines.add_line(&e.points, 0.1 * u);
        }
    }
    for sym in &scene.symbols {
        let color = scene.node_classes.as_ref().map(|c| c.color(sym.value));
        p.symbol(sym.layer, sym.block, sym.at, 0.0, color, &sym.attrs);
    }
    let mut anchors: Vec<(Point2, &Device)> = Vec::new();
    let (mut arrows, mut short) = (0usize, 0usize);
    for e in &scene.edges {
        let Some((at, angle)) = point_along(&e.points, 0.5) else { continue };
        if let Some(d) = &e.device {
            p.symbol(d.layer, d.block, at, angle.to_degrees(), None, &d.attrs);
            anchors.push((at, d));
        } else if let (true, Some(forward)) = (o.flow_arrows, e.arrow) {
            let Some((at, angle)) = straight_spot(&e.points).filter(|_| polyline_length(&e.points) >= 5.0 * u) else {
                short += 1;
                continue;
            };
            p.symbol(
                &s::FLOW_ARROWS,
                Block::Flow,
                at,
                angle.to_degrees() + if forward { 0.0 } else { 180.0 },
                None,
                &[],
            );
            arrows += 1;
        }
    }
    check(0.2)?;

    let mut count = ProposalCount::default();
    let rules = &o.proposals;
    let asked = rules.hydrants.is_some() || rules.isolation_valves_from_mm.is_some() || rules.services.is_some();
    if asked && frame.metres.is_none() {
        notes.push("Proposals are left out: distances are unknown until the coordinate system is set.".into());
    } else if asked {
        let bad = |v: f64| !(v.is_finite() && v > 0.0);
        if rules.hydrants.is_some_and(|r| bad(r.reach_m))
            || rules.services.is_some_and(|r| bad(r.max_length_m) || bad(r.diameter_mm))
        {
            return Err(DxfError::Options("Enter distances and diameters above 0 for the proposals.".into()));
        }
        if let Some(r) = rules.hydrants {
            let at = propose::hydrants(&scene.edges, r, metres);
            count.hydrants = at.len();
            for q in at {
                p.symbol(&s::HYDRANTS, Block::Hydrant, q, 0.0, None, &[]);
            }
        }
        if let Some(mm) = rules.isolation_valves_from_mm {
            let at = propose::isolation_valves(&scene.edges, mm, 4.0 * u);
            count.isolation_valves = at.len();
            for (q, angle) in at {
                p.symbol(&s::ISOLATION_VALVES, Block::IsolationValve, q, angle, None, &[]);
            }
        }
        if let Some(r) = rules.services {
            let served: Vec<Vec<Point2>> =
                footprints.iter().filter(|b| b.usage != BuildingUse::Outbuilding).map(|b| b.outline.clone()).collect();
            let pipes = propose::services(&scene.edges, &served, r, metres);
            count.service_pipes = pipes.len();
            count.service_length_m = pipes.iter().map(|[a, b]| a.distance(*b) * metres).sum();
            for [a, b] in &pipes {
                p.w.line(&s::SERVICE_PIPES, *a, *b);
                p.lines.add_line(&[*a, *b], 0.1 * u);
            }
        }
        notes.push("Objects on layers UYU_PROPOSED_... are suggestions. They are not in the model, its results or its \
            quantities.".into());
    }
    check(0.3)?;

    // Texts of the user keep their place; everything else moves around them.
    for (at, text) in &scene.texts {
        let half = width(text) * p.h / 2.0;
        p.w.text(&s::MAP_LABELS, text, *at, p.h, 0.0, HAlign::Left, VAlign::Baseline);
        let slab = Slab::upright(Point2::new(at.x + half, at.y + p.h / 2.0), half + 0.25 * p.h, 0.8 * p.h);
        p.solid.add(slab);
        p.grow(&slab);
    }
    for sym in scene.symbols.iter().filter(|s| s.prominent) {
        p.beside(&s::NODE_LABELS, sym.at, sym.block.radius(), &sym.label);
    }
    for (at, d) in &anchors {
        p.beside(&s::DEVICE_LABELS, *at, d.block.radius(), &d.label);
    }
    let ordinary: Vec<&Symbol> = scene.symbols.iter().filter(|s| !s.prominent).collect();
    for (i, sym) in ordinary.iter().enumerate() {
        if i % 256 == 0 {
            check(0.3 + 0.25 * i as f64 / ordinary.len() as f64)?;
        }
        p.beside(&s::NODE_LABELS, sym.at, sym.block.radius(), &sym.label);
    }
    for (i, e) in scene.edges.iter().enumerate() {
        if i % 256 == 0 {
            check(0.55 + 0.3 * i as f64 / scene.edges.len() as f64)?;
        }
        p.along(&s::PIPE_LABELS, &e.points, &e.label, true);
        if let Some(r) = &e.result {
            p.along(&s::RESULT_LABELS, &e.points, std::slice::from_ref(r), false);
        }
    }
    for a in &scene.areas {
        if let Some(c) = polygon_centroid(&a.points) {
            p.beside(&s::SUBCATCHMENT_LABELS, c, 0.0, &a.label);
        }
    }
    // Background names are optional: a street without room for its name is no gap in the drawing.
    let (placed, left_out) = (p.placed, p.left_out);
    let mut named = std::collections::HashSet::new();
    let mut by_length: Vec<&(Vec<Point2>, &str)> = roads.iter().filter(|r| !r.1.trim().is_empty()).collect();
    by_length.sort_by(|a, b| polyline_length(&b.0).total_cmp(&polyline_length(&a.0)));
    for (line, name) in by_length {
        if !named.contains(name) {
            let before = p.placed;
            p.along(&s::ROAD_NAMES, line, &[(*name).to_owned()], true);
            if p.placed > before {
                named.insert(*name);
            }
        }
    }
    if left_out > 0 {
        notes.push(format!(
            "{left_out} of {} labels have no free place at 1:{} and are left out; their data are in the attributes. A \
            larger scale shows more.",
            placed + left_out,
            fmt_trim(scale, 2)
        ));
    }
    if short > 0 {
        notes.push(format!("{short} pipes are too short for a flow arrow at this scale."));
    }
    check(0.9)?;

    sheet::finish(
        &mut p.w,
        p.u,
        p.extent,
        &scene,
        frame,
        o,
        &sheet::Facts { notes: &notes, scale, count, arrows: arrows > 0 },
    );
    let data = p.w.finish(&Header { unit: u, insunits: frame.insunits });
    job.set_progress(1.0);
    Ok(DxfDrawing { data, notes, scale, labels: placed, labels_left_out: left_out, proposals: count })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scales_come_from_the_usual_series() {
        assert_eq!(standard_scale(1000.0, true), 1000.0);
        assert_eq!(standard_scale(1001.0, true), 2000.0);
        assert_eq!(standard_scale(2300.0, false), 2000.0);
        assert_eq!(standard_scale(0.7, true), 1.0);
        assert_eq!(nice(37.0), 50.0);
    }
}
