//! Writing fetched ground elevations into a model: which fields may change, a row-by-row
//! preview, and applying the accepted rows.

use std::collections::{BTreeMap, HashMap, HashSet};

use super::crs::{Crs, GeoCoord};
use super::elevation::{
    DerivedDataStatus, ElevationFetchFailure, ElevationOrigin, ElevationProjectMetadata, ElevationProvenance,
    ElevationSource,
};
use super::elevation_service::{Fetched, NodeRequest};
use super::grid::PointGrid;
use crate::epanet::{ElementKind, EpanetModel};
use crate::geometry::Point2;
use crate::string_enum;
use crate::swmm::{Ground, SwmmElementKind, SwmmModel};
use crate::util::{fmt_trim, now_iso8601};

/// What a terrain fetch may do to an element.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WritePolicy {
    /// The value is a ground level.
    Ground,
    /// Close to ground level, but engineered: only when the user ticks the node.
    WithConsent,
    /// Not a ground level; the text says what to do instead.
    Never(&'static str),
}

pub const fn epanet_policy(kind: ElementKind) -> WritePolicy {
    match kind {
        ElementKind::Junction => WritePolicy::Ground,
        ElementKind::Tank => WritePolicy::WithConsent,
        ElementKind::Reservoir => WritePolicy::Never("A reservoir's head is a water level. Enter it yourself."),
        _ => WritePolicy::Never("Only nodes have an elevation."),
    }
}

/// Applies to the separate ground record of a node. Inverts, rims and depths are never written.
pub const fn swmm_policy(kind: SwmmElementKind) -> WritePolicy {
    if kind.is_node() { WritePolicy::Ground } else { WritePolicy::Never("Only nodes have a ground elevation.") }
}

string_enum! {
    pub enum ElevationField { Junction = "Junction elevation", TankBase = "Tank base", Ground = "Ground elevation" }
}

string_enum! {
    /// Why a row is not accepted unless the user ticks it.
    pub enum Protection {
        Manual = "entered manually",
        Imported = "surveyed or imported",
        Designed = "set by a design",
        Unknown = "origin unknown (older file)",
        PumpOrValve = "end of a pump or valve",
        TankBase = "tank base, may be a tower",
        MaybeWater = "0 m can also mean open water in this source",
        Interpolated = "interpolated between its neighbours",
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ElevationRow {
    pub id: String,
    pub field: ElevationField,
    /// Model units. `None` = never set.
    pub old: Option<f64>,
    pub new: Option<f64>,
    pub old_origin: ElevationOrigin,
    pub old_source: Option<String>,
    pub protections: Vec<Protection>,
    pub failure: Option<String>,
    /// Difference from the terrain around it, when that is suspiciously large.
    pub outlier: Option<f64>,
    /// Ticked by the user. Only accepted rows are written.
    pub accepted: bool,
}

impl ElevationRow {
    pub fn delta(&self) -> Option<f64> {
        Some(self.new? - self.old?)
    }

    pub fn can_accept(&self) -> bool {
        self.new.is_some()
    }
}

/// Node distance compared with the grid of the source.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SpacingCheck {
    pub median_spacing_m: Option<f64>,
    pub below_resolution: bool,
    /// All fetched values are whole metres.
    pub whole_metres: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ElevationPreview {
    pub rows: Vec<ElevationRow>,
    pub source: ElevationSource,
    pub origin: ElevationOrigin,
    pub si: bool,
    pub timestamp: String,
    /// Inverts, quantities or costs exist that were made from the present ground.
    pub has_derived_data: bool,
    /// Name of the source used last time, when it was a different one.
    pub previous_source: Option<String>,
    pub spacing: SpacingCheck,
    /// Median of new minus surveyed elevation and the number of surveyed nodes.
    pub survey_offset: Option<(f64, usize)>,
    pub failures: Vec<ElevationFetchFailure>,
    pub notes: Vec<String>,
}

impl ElevationPreview {
    pub fn unit(&self) -> &'static str {
        if self.si { "m" } else { "ft" }
    }

    /// "Accept all" / "accept none": protected rows are never accepted this way.
    pub fn accept_unprotected(&mut self, accept: bool) {
        for r in &mut self.rows {
            r.accepted = accept && r.can_accept() && r.protections.is_empty();
        }
    }

    /// Explicit consent for one node, whatever protects it. False when it has no new value.
    pub fn accept(&mut self, id: &str, accept: bool) -> bool {
        let Some(r) = self.rows.iter_mut().find(|r| r.id == id && r.can_accept()) else { return false };
        r.accepted = accept;
        true
    }

    /// Explicit consent for all nodes whose only protection is `p`.
    pub fn accept_protected(&mut self, p: Protection, accept: bool) {
        for r in self.rows.iter_mut().filter(|r| r.can_accept() && r.protections == [p]) {
            r.accepted = accept;
        }
    }

    pub fn accepted_count(&self) -> usize {
        self.rows.iter().filter(|r| r.accepted && r.can_accept()).count()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ElevationChange {
    pub id: String,
    pub old: Option<f64>,
    pub new: f64,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ApplyReport {
    pub changed: Vec<ElevationChange>,
    /// Nodes between surveyed or fetched ones that followed their neighbours.
    pub interpolated: Vec<ElevationChange>,
    /// Accepted rows that were not written, with the reason.
    pub skipped: Vec<(String, String)>,
    /// Derived data was marked stale.
    pub stale: bool,
    pub message: String,
}

/// A writable node of either model type.
struct Slot<'a> {
    id: &'a str,
    pos: Point2,
    field: ElevationField,
    /// `None` = never set.
    value: Option<f64>,
    pump_or_valve: bool,
}

/// Links as (node, node, length in model units).
type Edges<'a> = Vec<(&'a str, &'a str, f64)>;

fn epanet_slots(m: &EpanetModel) -> Vec<Slot<'_>> {
    let ends: HashSet<&str> = m
        .pumps
        .iter()
        .flat_map(|l| [l.start.as_str(), &l.end])
        .chain(m.valves.iter().flat_map(|l| [l.start.as_str(), &l.end]))
        .collect();
    let placeholder = m.defaults.node_elevation;
    let slot = |id, x, y, field, z: f64| {
        // EPANET files cannot leave an elevation blank: zero or the drawing default without any
        // record of its origin is a placeholder.
        let unset = !m.elevation_provenance.contains_key(id) && (z == 0.0 || z == placeholder);
        Slot { id, pos: Point2::new(x, y), field, value: (!unset).then_some(z), pump_or_valve: ends.contains(id) }
    };
    let j = m.junctions.iter().map(|n| slot(n.id.as_str(), n.x, n.y, ElevationField::Junction, n.elevation));
    let t = m.tanks.iter().map(|n| slot(n.id.as_str(), n.x, n.y, ElevationField::TankBase, n.elevation));
    j.chain(t).collect()
}

fn swmm_slots(m: &SwmmModel) -> Vec<Slot<'_>> {
    m.nodes()
        .map(|n| Slot {
            id: n.id,
            pos: n.pos,
            field: ElevationField::Ground,
            value: n.ground.raw,
            pump_or_valve: false,
        })
        .collect()
}

fn epanet_edges(m: &EpanetModel) -> Edges<'_> {
    m.pipes.iter().map(|p| (p.start.as_str(), p.end.as_str(), p.length)).collect()
}

fn swmm_edges(m: &SwmmModel) -> Edges<'_> {
    m.conduits.iter().map(|c| (c.from.as_str(), c.to.as_str(), c.length)).collect()
}

type Provenance = BTreeMap<String, ElevationProvenance>;

fn origin(prov: &Provenance, id: &str) -> ElevationOrigin {
    prov.get(id).map_or(ElevationOrigin::Unknown, |p| p.origin)
}

/// Nodes placed between others by a design: they follow their two neighbours instead of being
/// looked up, because a coarse terrain grid would put steps into an evenly graded pipe.
fn interpolated<'a>(slots: &[Slot<'a>], edges: &Edges<'_>, prov: &Provenance) -> HashSet<&'a str> {
    let derived: HashSet<&str> =
        slots.iter().map(|s| s.id).filter(|id| origin(prov, id) == ElevationOrigin::Derived).collect();
    let mut degree: HashMap<&str, usize> = HashMap::new();
    for id in edges.iter().flat_map(|e| [e.0, e.1]).filter(|id| derived.contains(id)) {
        *degree.entry(id).or_insert(0) += 1;
    }
    slots.iter().map(|s| s.id).filter(|id| degree.get(id) == Some(&2)).collect()
}

fn requests(slots: &[Slot<'_>], edges: &Edges<'_>, prov: &Provenance, crs: Option<&Crs>) -> Vec<NodeRequest> {
    let skip = interpolated(slots, edges, prov);
    slots
        .iter()
        .filter(|s| !skip.contains(s.id))
        .map(|s| NodeRequest { id: s.id.to_owned(), at: crs.filter(|_| s.pos.is_finite()).map(|c| c.to_geo(s.pos)) })
        .collect()
}

/// Points to look up. Protected nodes are included so that the user can compare them.
/// `crs` may be `None` only for sources that list elevations by ID.
pub fn epanet_requests(m: &EpanetModel, crs: Option<&Crs>) -> Vec<NodeRequest> {
    requests(&epanet_slots(m), &epanet_edges(m), &m.elevation_provenance, crs)
}

pub fn swmm_requests(m: &SwmmModel, crs: Option<&Crs>) -> Vec<NodeRequest> {
    requests(&swmm_slots(m), &swmm_edges(m), &m.elevation_provenance, crs)
}

fn median(v: &mut [f64]) -> Option<f64> {
    v.sort_by(f64::total_cmp);
    let n = v.len();
    (n > 0).then(|| (v[(n - 1) / 2] + v[n / 2]) / 2.0)
}

fn has_derived(meta: &ElevationProjectMetadata, prov: &Provenance, design_ground: bool) -> bool {
    design_ground
        || meta.derived_data_status != DerivedDataStatus::NotApplicable
        || prov.values().any(|p| matches!(p.origin, ElevationOrigin::Designed | ElevationOrigin::Derived))
}

fn preview(
    slots: &[Slot<'_>],
    edges: &Edges<'_>,
    prov: &Provenance,
    meta: &ElevationProjectMetadata,
    si: bool,
    derived: bool,
    f: &Fetched,
) -> ElevationPreview {
    let to_model = if si { 1.0 } else { 1.0 / crate::units::FT_TO_M };
    let by_id: HashMap<&str, usize> = f.points.iter().enumerate().map(|(i, p)| (p.id.as_str(), i)).collect();
    let failed: HashMap<&str, &str> = f.failures.iter().map(|x| (x.node_id.as_str(), x.reason.as_str())).collect();
    let located: Vec<(GeoCoord, f64)> = f.points.iter().filter_map(|p| Some((p.at?, p.metres))).collect();
    let odd: HashMap<usize, f64> = if located.len() == f.points.len() {
        outliers(&located, &OutlierOptions::default()).into_iter().map(|o| (o.index, o.residual_m)).collect()
    } else {
        HashMap::new()
    };
    let between = interpolated(slots, edges, prov);

    let mut survey = Vec::new();
    let mut rows = Vec::with_capacity(slots.len());
    for s in slots {
        let old_origin = origin(prov, s.id);
        let point = by_id.get(s.id).map(|i| (*i, &f.points[*i]));
        // Millimetres: finer than any source, coarse enough for readable files.
        let new = point.map(|(_, p)| (p.metres * to_model * 1000.0).round() / 1000.0);
        let mut protections = Vec::new();
        if between.contains(s.id) {
            protections.push(Protection::Interpolated);
        }
        match old_origin {
            ElevationOrigin::Manual => protections.push(Protection::Manual),
            ElevationOrigin::Imported => protections.push(Protection::Imported),
            ElevationOrigin::Designed => protections.push(Protection::Designed),
            ElevationOrigin::Unknown if s.value.is_some() => protections.push(Protection::Unknown),
            _ => {}
        }
        if s.pump_or_valve {
            protections.push(Protection::PumpOrValve);
        }
        if s.field == ElevationField::TankBase {
            protections.push(Protection::TankBase);
        }
        if point.is_some_and(|(_, p)| p.maybe_water) {
            protections.push(Protection::MaybeWater);
        }
        if matches!(old_origin, ElevationOrigin::Manual | ElevationOrigin::Imported)
            && s.field != ElevationField::TankBase
            && let (Some(old), Some(new)) = (s.value, new)
        {
            survey.push(new - old);
        }
        rows.push(ElevationRow {
            id: s.id.to_owned(),
            field: s.field,
            old: s.value,
            new,
            old_origin,
            old_source: prov.get(s.id).and_then(|p| p.source_name.clone()),
            accepted: new.is_some() && protections.is_empty(),
            protections,
            failure: failed.get(s.id).map(|r| (*r).to_owned()),
            outlier: point.and_then(|(i, _)| odd.get(&i)).map(|r| r * to_model),
        });
    }

    let unit = if si { "m" } else { "ft" };
    let mut notes = f.notes.clone();
    let mut lengths: Vec<f64> = edges.iter().map(|e| e.2 / to_model).filter(|l| l.is_finite() && *l > 0.0).collect();
    let median_spacing_m = median(&mut lengths);
    let below = median_spacing_m.zip(f.source.resolution_m).filter(|(s, r)| s < r);
    if let Some((s, r)) = below {
        notes.push(format!(
            "Nodes are {} m apart on average (median), closer than the {} m grid of the source. Slopes between neighbouring \
             nodes are not reliable; use a finer terrain file or a survey for design.",
            fmt_trim(s, 0), fmt_trim(r, 0)
        ));
    }
    let whole_metres = f.points.len() > 1 && f.points.iter().all(|p| p.metres.fract() == 0.0);
    if whole_metres {
        notes.push("The source delivers whole metres only, which is too coarse for sewer slopes.".into());
    }
    if f.source.surface_model == Some(true) {
        notes.push("The source is a surface model: buildings and trees can raise the elevations.".into());
    }
    let survey_offset = median(&mut survey).map(|m| (m, survey.len()));
    if let Some((offset, n)) = survey_offset.filter(|s| s.1 >= 3) {
        notes.push(format!(
            "Compared with {n} surveyed or manually entered nodes, the source differs by {offset:+.2} {unit} (median). \
             A constant difference usually means another height reference."
        ));
    }
    if !odd.is_empty() {
        notes.push(format!("{} elevations do not fit the terrain around them. Check the marked rows.", odd.len()));
    }
    let previous = Some(&meta.source_name).filter(|n| !n.is_empty() && *n != "Unknown" && **n != f.source.name);
    ElevationPreview {
        rows,
        source: f.source.clone(),
        origin: f.origin,
        si,
        timestamp: f.timestamp.clone(),
        has_derived_data: derived,
        previous_source: previous.cloned(),
        spacing: SpacingCheck { median_spacing_m, below_resolution: below.is_some(), whole_metres },
        survey_offset,
        failures: f.failures.clone(),
        notes,
    }
}

/// Rows for the "Get altitudes" dialog. Nothing is written.
pub fn preview_epanet(m: &EpanetModel, f: &Fetched) -> ElevationPreview {
    let derived = has_derived(&m.elevation_metadata, &m.elevation_provenance, false);
    let mut p = preview(
        &epanet_slots(m),
        &epanet_edges(m),
        &m.elevation_provenance,
        &m.elevation_metadata,
        m.is_si(),
        derived,
        f,
    );
    if !m.reservoirs.is_empty() {
        p.notes.push(format!(
            "Reservoirs left out: {}. Their head is a water level, not a ground level.",
            m.reservoirs.len()
        ));
    }
    p
}

pub fn preview_swmm(m: &SwmmModel, f: &Fetched) -> ElevationPreview {
    let derived =
        has_derived(&m.elevation_metadata, &m.elevation_provenance, m.nodes().any(|n| n.ground.design.is_some()));
    preview(&swmm_slots(m), &swmm_edges(m), &m.elevation_provenance, &m.elevation_metadata, m.is_si(), derived, f)
}

/// Values to write, decided without touching the model.
fn plan(slots: &[Slot<'_>], edges: &Edges<'_>, prov: &Provenance, p: &ElevationPreview) -> ApplyReport {
    let mut report = ApplyReport::default();
    let mut ground: HashMap<&str, Option<f64>> = slots.iter().map(|s| (s.id, s.value)).collect();
    let mut touched: HashSet<&str> = HashSet::new();
    for r in p.rows.iter().filter(|r| r.accepted) {
        let Some(new) = r.new else { continue };
        match ground.get_mut(r.id.as_str()) {
            None => report.skipped.push((r.id.clone(), "the node no longer exists".into())),
            Some(v) if *v != r.old => {
                report.skipped.push((r.id.clone(), "the node was edited after the preview".into()))
            }
            Some(v) => {
                *v = Some(new);
                touched.insert(r.id.as_str());
                report.changed.push(ElevationChange { id: r.id.clone(), old: r.old, new });
            }
        }
    }

    let mut between = interpolated(slots, edges, prov);
    between.retain(|id| !touched.contains(id));
    let mut adj: HashMap<&str, Vec<(&str, f64)>> = HashMap::new();
    for (a, b, l) in edges {
        adj.entry(a).or_default().push((b, l.max(0.0)));
        adj.entry(b).or_default().push((a, l.max(0.0)));
    }
    let mut done: HashSet<&str> = HashSet::new();
    for s in slots.iter().filter(|s| between.contains(s.id)) {
        if done.contains(s.id) {
            continue;
        }
        // Walk to the fixed node at each end. Edges are identified by position in the adjacency
        // list, so that two parallel pipes between the same nodes do not send the walk back.
        let walk = |first: usize| {
            let (mut prev, (mut at, mut dist)) = (s.id, adj[s.id][first]);
            let mut chain = Vec::new();
            while between.contains(at) && at != s.id && chain.len() < between.len() {
                chain.push((at, dist));
                let next = adj[at].iter().position(|(n, _)| *n == prev).map(|i| adj[at][1 - i]);
                let Some((n, l)) = next else { break };
                (prev, at, dist) = (at, n, dist + l);
            }
            (at, chain, dist)
        };
        let ((a, left, da), (b, right, db)) = (walk(0), walk(1));
        done.insert(s.id);
        done.extend(left.iter().chain(&right).map(|c| c.0));
        if !touched.contains(a) && !touched.contains(b) {
            continue;
        }
        let (Some(Some(za)), Some(Some(zb)), true) = (ground.get(a), ground.get(b), da + db > 0.0) else { continue };
        let (za, zb) = (*za, *zb);
        let ids = left
            .iter()
            .rev()
            .map(|(id, d)| (*id, da - d))
            .chain([(s.id, da)])
            .chain(right.iter().map(|(id, d)| (*id, da + d)));
        for (id, x) in ids.collect::<Vec<_>>() {
            let new = ((za + (zb - za) * x / (da + db)) * 1000.0).round() / 1000.0;
            let old = ground.insert(id, Some(new)).flatten();
            if old != Some(new) {
                report.interpolated.push(ElevationChange { id: id.to_owned(), old, new });
            }
        }
    }
    report
}

fn record(meta: &mut ElevationProjectMetadata, prov: &mut Provenance, p: &ElevationPreview, r: &mut ApplyReport) {
    if r.changed.is_empty() {
        r.message = "No elevation was changed.".into();
        return;
    }
    for c in &r.changed {
        let protected = matches!(
            origin(prov, &c.id),
            ElevationOrigin::Manual | ElevationOrigin::Imported | ElevationOrigin::Designed
        );
        if protected && !meta.manual_overwritten_node_ids.contains(&c.id) {
            meta.manual_overwritten_node_ids.push(c.id.clone());
        }
        prov.insert(c.id.clone(), p.source.provenance(c.new, p.origin, p.si, &p.timestamp));
    }
    for c in &r.interpolated {
        let mut rec = p.source.provenance(c.new, ElevationOrigin::Derived, p.si, &now_iso8601());
        rec.raw_fetched_value = prov.get(&c.id).and_then(|o| o.raw_fetched_value);
        prov.insert(c.id.clone(), rec);
    }
    meta.record_fetch(&p.source, p.si, &p.timestamp, &p.failures);
    meta.median_node_spacing_meters = p.spacing.median_spacing_m;
    meta.spacing_below_source_resolution = p.spacing.below_resolution;
    let moved = r.changed.iter().any(|c| c.old != Some(c.new)) || !r.interpolated.is_empty();
    if p.has_derived_data && moved {
        meta.mark_stale();
        r.stale = true;
    }
    r.message = format!("{} ground elevations taken from {}.", r.changed.len(), p.source.name);
    if !r.interpolated.is_empty() {
        r.message += &format!(" {} nodes between them were interpolated.", r.interpolated.len());
    }
    if !r.skipped.is_empty() {
        r.message += &format!(" {} accepted rows were skipped.", r.skipped.len());
    }
    if r.stale {
        r.message += " Inverts, quantities and costs were made from the old ground and are now marked as outdated: run the design again.";
    }
}

/// Writes the accepted rows. The caller keeps a snapshot of the model for undo.
pub fn apply_epanet(m: &mut EpanetModel, p: &ElevationPreview) -> ApplyReport {
    let mut r = plan(&epanet_slots(m), &epanet_edges(m), &m.elevation_provenance, p);
    let new: HashMap<&str, f64> = r.changed.iter().chain(&r.interpolated).map(|c| (c.id.as_str(), c.new)).collect();
    let nodes = m
        .junctions
        .iter_mut()
        .map(|n| (&n.id, &mut n.elevation))
        .chain(m.tanks.iter_mut().map(|n| (&n.id, &mut n.elevation)));
    for (id, z) in nodes {
        if let Some(v) = new.get(id.as_str()) {
            *z = *v;
        }
    }
    record(&mut m.elevation_metadata, &mut m.elevation_provenance, p, &mut r);
    r
}

/// Writes the accepted rows into the ground records; inverts, rims and depths stay as they are.
pub fn apply_swmm(m: &mut SwmmModel, p: &ElevationPreview) -> ApplyReport {
    let mut r = plan(&swmm_slots(m), &swmm_edges(m), &m.elevation_provenance, p);
    let new: HashMap<&str, f64> = r.changed.iter().chain(&r.interpolated).map(|c| (c.id.as_str(), c.new)).collect();
    let write = |id: &String, g: &mut Ground| {
        if let Some(v) = new.get(id.as_str()) {
            g.raw = Some(*v);
        }
    };
    m.junctions.iter_mut().for_each(|n| write(&n.id, &mut n.ground));
    m.outfalls.iter_mut().for_each(|n| write(&n.id, &mut n.ground));
    m.storages.iter_mut().for_each(|n| write(&n.id, &mut n.ground));
    m.dividers.iter_mut().for_each(|n| write(&n.id, &mut n.ground));
    record(&mut m.elevation_metadata, &mut m.elevation_provenance, p, &mut r);
    r
}

/// Screening limits for elevations that do not fit their surroundings. They help to find typing
/// errors and terrain artefacts; they are not acceptance criteria.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OutlierOptions {
    /// Neighbours compared with each point.
    pub neighbours: usize,
    /// Multiple of the network's usual deviation (median absolute deviation, scaled to σ).
    pub sigma: f64,
    /// Deviations below this many metres are never reported.
    pub min_residual_m: f64,
}

impl Default for OutlierOptions {
    fn default() -> Self {
        Self { neighbours: 8, sigma: 6.0, min_residual_m: 3.0 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Outlier {
    pub index: usize,
    /// Elevation expected from the neighbours, metres.
    pub expected_m: f64,
    /// Actual minus expected, metres.
    pub residual_m: f64,
}

/// Elevation at the origin of a plane fitted to (x, y, z) relative to it, or the median when the
/// points do not define a plane.
fn plane_at_origin(pts: &[(Point2, f64)]) -> Option<f64> {
    let n = pts.len() as f64;
    let mean = |f: &dyn Fn(&(Point2, f64)) -> f64| pts.iter().map(f).sum::<f64>() / n;
    let (mx, my, mz) = (mean(&|p| p.0.x), mean(&|p| p.0.y), mean(&|p| p.1));
    let (mut xx, mut yy, mut xy, mut xz, mut yz) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for (p, z) in pts {
        let (x, y, z) = (p.x - mx, p.y - my, z - mz);
        xx += x * x;
        yy += y * y;
        xy += x * y;
        xz += x * z;
        yz += y * z;
    }
    let det = xx * yy - xy * xy;
    if pts.len() >= 4 && det > 1e-3 * (xx + yy).powi(2) {
        let (a, b) = ((xz * yy - yz * xy) / det, (yz * xx - xz * xy) / det);
        return Some(mz - a * mx - b * my);
    }
    median(&mut pts.iter().map(|p| p.1).collect::<Vec<_>>())
}

/// Points whose elevation differs from the plane through their neighbours far more than usual.
pub fn outliers(points: &[(GeoCoord, f64)], o: &OutlierOptions) -> Vec<Outlier> {
    let Some(first) =
        points.first().filter(|_| points.len() >= 5 && points.iter().all(|p| p.0.is_valid() && p.1.is_finite()))
    else {
        return Vec::new();
    };
    let plane = Crs::utm_for(first.0);
    let pos: Vec<Point2> = points.iter().map(|p| plane.from_geo(p.0)).collect();
    let grid = PointGrid::balanced(pos.clone());
    let reach = 1e4;
    // One extra neighbour for the point itself, and spares to replace outliers.
    let near: Vec<Vec<usize>> = pos
        .iter()
        .enumerate()
        .map(|(i, p)| {
            grid.nearest(*p, 2 * o.neighbours + 1, reach).into_iter().map(|n| n.0).filter(|j| *j != i).collect()
        })
        .collect();
    let mut found: BTreeMap<usize, Outlier> = BTreeMap::new();
    // A wrong point also spoils its neighbours' planes: accept only the worst of each
    // neighbourhood, then judge the others again without it.
    for _ in 0..10 {
        let fit: Vec<Option<(f64, f64)>> = (0..points.len())
            .map(|i| {
                let around: Vec<(Point2, f64)> = near[i]
                    .iter()
                    .filter(|j| !found.contains_key(j))
                    .take(o.neighbours)
                    .map(|j| (Point2::new(pos[*j].x - pos[i].x, pos[*j].y - pos[i].y), points[*j].1))
                    .collect();
                let expected = if around.len() >= 3 { plane_at_origin(&around)? } else { return None };
                Some((expected, points[i].1 - expected))
            })
            .collect();
        let size = |i: usize| fit[i].map_or(0.0, |f| f.1.abs());
        let mut sizes: Vec<f64> = fit.iter().flatten().map(|f| f.1.abs()).collect();
        let limit = o.min_residual_m.max(o.sigma * 1.4826 * median(&mut sizes).unwrap_or(0.0));
        let worst: Vec<usize> = (0..points.len())
            .filter(|i| !found.contains_key(i) && size(*i) > limit)
            .filter(|i| near[*i].iter().take(o.neighbours).all(|j| found.contains_key(j) || size(*j) <= size(*i)))
            .collect();
        if worst.is_empty() {
            break;
        }
        for i in worst {
            if let Some((expected_m, residual_m)) = fit[i] {
                found.insert(i, Outlier { index: i, expected_m, residual_m });
            }
        }
    }
    found.into_values().collect()
}

/// Suspicious junction elevations of a whole model, as (node ID, details in metres).
pub fn epanet_outliers(m: &EpanetModel, crs: &Crs, o: &OutlierOptions) -> Vec<(String, Outlier)> {
    let k = m.hydraulics.flow_units.meters_per_length();
    named_outliers(epanet_slots(m).iter().filter(|s| s.field == ElevationField::Junction), crs, k, o)
}

pub fn swmm_outliers(m: &SwmmModel, crs: &Crs, o: &OutlierOptions) -> Vec<(String, Outlier)> {
    named_outliers(swmm_slots(m).iter(), crs, m.options.flow_units.meters_per_length(), o)
}

fn named_outliers<'a>(
    slots: impl Iterator<Item = &'a Slot<'a>>,
    crs: &Crs,
    metres: f64,
    o: &OutlierOptions,
) -> Vec<(String, Outlier)> {
    let (ids, points): (Vec<&str>, Vec<(GeoCoord, f64)>) = slots
        .filter_map(|s| Some((s.id, (crs.to_geo(s.pos), s.value? * metres))))
        .filter(|(_, (g, z))| g.is_valid() && z.is_finite())
        .unzip();
    outliers(&points, o).into_iter().map(|x| (ids[x.index].to_owned(), x)).collect()
}

#[cfg(test)]
mod tests {
    use super::super::elevation::record_manual;
    use super::super::elevation_service::FetchedPoint;
    use super::*;
    use crate::epanet::{HeadlossFormula, Junction, Pipe, Reservoir, Tank, Valve};
    use crate::swmm::{Conduit, Manhole, Outfall, SwmmFlowUnit};
    use crate::units::FlowUnit;

    const UTM: Crs = Crs::Utm { zone: 36, north: true };

    fn at(x: f64) -> Point2 {
        Point2::new(500_000.0 + x, 4_420_000.0)
    }

    fn pipe(id: &str, a: &str, b: &str, length: f64) -> Pipe {
        Pipe { id: id.into(), start: a.into(), end: b.into(), length, ..Pipe::default() }
    }

    /// R1 - J1 - J2 -(valve)- J3 - T1, elevations 0 = never set.
    fn water() -> EpanetModel {
        let mut m = EpanetModel::new_project(FlowUnit::Lps, HeadlossFormula::HazenWilliams);
        m.junctions = [("J1", 0.0), ("J2", 100.0), ("J3", 110.0), ("Şube", 200.0)]
            .map(|(id, x)| Junction::new(id, at(x), 0.0))
            .to_vec();
        m.reservoirs = vec![Reservoir::new("R1", at(-100.0), 950.0)];
        m.tanks = vec![Tank { id: "T1".into(), x: at(300.0).x, y: at(300.0).y, elevation: 920.0, ..Tank::default() }];
        m.pipes = vec![
            pipe("P1", "R1", "J1", 100.0),
            pipe("P2", "J1", "J2", 100.0),
            pipe("P3", "J3", "Şube", 90.0),
            pipe("P4", "Şube", "T1", 100.0),
        ];
        m.valves = vec![Valve { id: "V1".into(), start: "J2".into(), end: "J3".into(), ..Valve::default() }];
        m
    }

    fn fetched(requests: &[NodeRequest], metres: impl Fn(&str) -> Option<f64>) -> Fetched {
        let (mut points, mut failures) = (Vec::new(), Vec::new());
        for r in requests {
            match metres(&r.id) {
                Some(metres) => points.push(FetchedPoint { id: r.id.clone(), at: r.at, metres, maybe_water: false }),
                None => failures.push(ElevationFetchFailure {
                    node_id: r.id.clone(),
                    reason: "no data".into(),
                    source_name: "Test".into(),
                    timestamp: String::new(),
                }),
            }
        }
        let source = ElevationSource {
            id: "test".into(),
            name: "Test DEM".into(),
            resolution_m: Some(90.0),
            vertical_reference: None,
            surface_model: None,
        };
        Fetched {
            source,
            origin: ElevationOrigin::Fetched,
            points,
            failures,
            from_cache: 0,
            notes: Vec::new(),
            timestamp: "2026-01-01T00:00:00Z".into(),
        }
    }

    fn elevation(m: &EpanetModel, id: &str) -> f64 {
        m.node(id).unwrap().elevation
    }

    #[test]
    fn only_unprotected_ground_is_written_without_consent() {
        let mut m = water();
        m.junctions[0].elevation = 880.0;
        record_manual(&mut m.elevation_provenance, "J1", 880.0, true);
        let f = fetched(&epanet_requests(&m, Some(&UTM)), |_| Some(900.25));
        assert_eq!(f.points.len(), 5, "the reservoir is not looked up");
        let mut p = preview_epanet(&m, &f);
        let row = |p: &ElevationPreview, id: &str| p.rows.iter().find(|r| r.id == id).unwrap().clone();
        assert_eq!(row(&p, "J1").protections, [Protection::Manual]);
        assert_eq!(row(&p, "J1").delta(), Some(20.25));
        assert_eq!(row(&p, "J2").protections, [Protection::PumpOrValve]);
        assert_eq!(row(&p, "T1").protections, [Protection::Unknown, Protection::TankBase]);
        assert_eq!((row(&p, "Şube").old, row(&p, "Şube").accepted, p.accepted_count()), (None, true, 1));

        let r = apply_epanet(&mut m, &p);
        assert_eq!(r.changed, [ElevationChange { id: "Şube".into(), old: None, new: 900.25 }]);
        assert_eq!(
            [elevation(&m, "J1"), elevation(&m, "J2"), elevation(&m, "T1"), elevation(&m, "R1")],
            [880.0, 0.0, 920.0, 950.0]
        );
        assert!(!r.stale && m.elevation_metadata.manual_overwritten_node_ids.is_empty());
        assert_eq!(origin(&m.elevation_provenance, "Şube"), ElevationOrigin::Fetched);

        // Explicit consent, node by node.
        p.accept_unprotected(false);
        assert!(p.accept("J1", true) && p.accept("J3", true) && !p.accept("R1", true));
        let r = apply_epanet(&mut m, &p);
        assert_eq!(
            (r.changed.len(), elevation(&m, "J1"), elevation(&m, "J3"), elevation(&m, "J2")),
            (2, 900.25, 900.25, 0.0)
        );
        assert_eq!(m.elevation_metadata.manual_overwritten_node_ids, ["J1"]);
    }

    #[test]
    fn older_files_need_confirmation() {
        let mut m = water();
        m.junctions.iter_mut().for_each(|j| j.elevation = 865.0);
        let mut p = preview_epanet(&m, &fetched(&epanet_requests(&m, Some(&UTM)), |_| Some(999.0)));
        assert_eq!(p.accepted_count(), 0);
        assert_eq!(apply_epanet(&mut m, &p).message, "No elevation was changed.");
        assert_eq!(m.elevation_metadata, ElevationProjectMetadata::default());
        p.accept_protected(Protection::Unknown, true);
        assert_eq!(p.accepted_count(), 2, "valve ends and the tank stay out");
    }

    #[test]
    fn edits_after_the_preview_are_not_overwritten() {
        let mut m = water();
        let mut p = preview_epanet(&m, &fetched(&epanet_requests(&m, Some(&UTM)), |_| Some(10.0)));
        m.junctions[0].elevation = 5.0;
        m.junctions.pop();
        p.accept_unprotected(true);
        let r = apply_epanet(&mut m, &p);
        assert_eq!((r.changed.len(), r.skipped.len(), elevation(&m, "J1")), (0, 2, 5.0));
    }

    #[test]
    fn us_models_receive_feet_and_failures_change_nothing() {
        let mut m = water();
        m.hydraulics.flow_units = FlowUnit::Gpm;
        let p = preview_epanet(&m, &fetched(&epanet_requests(&m, Some(&UTM)), |id| (id == "J1").then_some(100.0)));
        assert_eq!((p.unit(), p.failures.len()), ("ft", 4));
        apply_epanet(&mut m, &p);
        assert_eq!((elevation(&m, "J1"), elevation(&m, "Şube")), (328.084, 0.0));
        assert_eq!(m.elevation_metadata.failed_fetches.len(), 4);
        // 100 ft pipes on a 90 m grid.
        assert!(p.spacing.below_resolution && (p.spacing.median_spacing_m.unwrap() - 30.48).abs() < 1e-9);
        let back = crate::epanet::inp::parse(&crate::epanet::inp::write(&m)).model;
        assert_eq!(back.elevation_provenance, m.elevation_provenance);
        assert_eq!(back.elevation_metadata, m.elevation_metadata);
    }

    fn sewer() -> SwmmModel {
        let mut m = SwmmModel::new_project(SwmmFlowUnit::Lps);
        m.junctions = [("M1", 0.0), ("A", 30.0), ("B", 60.0), ("M2", 120.0)]
            .map(|(id, x)| Manhole {
                id: id.into(),
                x: at(x).x,
                y: at(x).y,
                invert: 890.0,
                max_depth: 2.5,
                ..Manhole::default()
            })
            .to_vec();
        m.outfalls =
            vec![Outfall { id: "O1".into(), x: at(200.0).x, y: at(200.0).y, invert: 885.0, ..Outfall::default() }];
        m.conduits =
            [("C1", "M1", "A", 30.0), ("C2", "B", "A", 30.0), ("C3", "B", "M2", 60.0), ("C4", "M2", "O1", 80.0)]
                .map(|(id, a, b, length)| Conduit {
                    id: id.into(),
                    from: a.into(),
                    to: b.into(),
                    length,
                    ..Conduit::default()
                })
                .to_vec();
        for id in ["A", "B"] {
            m.elevation_provenance.insert(id.into(), ElevationProvenance::new(892.5, ElevationOrigin::Derived, true));
        }
        m
    }

    #[test]
    fn inserted_manholes_follow_their_neighbours() {
        let mut m = sewer();
        let requests = swmm_requests(&m, Some(&UTM));
        assert_eq!(requests.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["M1", "M2", "O1"]);
        let p = preview_swmm(&m, &fetched(&requests, |id| Some(if id == "M1" { 900.0 } else { 888.0 })));
        assert!(p.has_derived_data);
        let r = apply_swmm(&mut m, &p);
        // Linear along 30 + 30 + 60 m.
        assert_eq!(m.junctions.iter().map(|n| n.ground.raw.unwrap()).collect::<Vec<_>>(), [900.0, 897.0, 894.0, 888.0]);
        assert_eq!((r.changed.len(), r.interpolated.len(), r.stale), (3, 2, true));
        assert_eq!(m.elevation_metadata.derived_data_status, DerivedDataStatus::Stale);
        assert_eq!(origin(&m.elevation_provenance, "A"), ElevationOrigin::Derived);
        assert!(m.junctions.iter().all(|n| (n.invert, n.max_depth) == (890.0, 2.5)) && m.outfalls[0].invert == 885.0);

        // The same values again change nothing, so a finished design stays current.
        m.elevation_metadata.mark_recomputed();
        let again = preview_swmm(&m, &fetched(&requests, |id| Some(if id == "M1" { 900.0 } else { 888.0 })));
        let r = apply_swmm(&mut m, &again);
        assert!(!r.stale && m.elevation_metadata.derived_data_status == DerivedDataStatus::Recomputed);
    }

    #[test]
    fn survey_points_reveal_another_datum() {
        let mut m = water();
        for (i, id) in ["J1", "J2", "J3"].into_iter().enumerate() {
            m.junctions[i].elevation = 850.0 + i as f64;
            record_manual(&mut m.elevation_provenance, id, 850.0 + i as f64, true);
        }
        let p = preview_epanet(&m, &fetched(&epanet_requests(&m, Some(&UTM)), |_| Some(887.5)));
        assert_eq!(p.survey_offset, Some((36.5, 3)));
        assert!(p.notes.iter().any(|n| n.contains("+36.50 m")), "{:?}", p.notes);
    }

    #[test]
    fn outliers_stand_out_on_a_hillside() {
        // 15 % slope with ±0.4 m of roughness; one point is 25 m too high, one 12 m too low.
        let mut pts: Vec<(GeoCoord, f64)> = (0..400)
            .map(|i| {
                let (x, y) = (f64::from(i % 20) * 60.0, f64::from(i / 20) * 60.0);
                (
                    UTM.to_geo(Point2::new(500_000.0 + x, 4_420_000.0 + y)),
                    800.0 + 0.15 * x + 0.4 * f64::from(i * 7 % 5 - 2) / 2.0,
                )
            })
            .collect();
        let o = OutlierOptions::default();
        assert!(outliers(&pts, &o).is_empty());
        pts[210].1 += 25.0;
        pts[39].1 -= 12.0;
        let found = outliers(&pts, &o);
        assert_eq!(found.iter().map(|f| f.index).collect::<Vec<_>>(), [39, 210]);
        assert!((found[1].residual_m - 25.0).abs() < 1.0 && (found[0].residual_m + 12.0).abs() < 1.0);
        assert!(outliers(&pts[..3], &o).is_empty());
        pts[5].1 = f64::NAN;
        assert!(outliers(&pts, &o).is_empty());
    }

    #[test]
    fn large_networks_stay_fast() {
        let mut m = EpanetModel::new_project(FlowUnit::Lps, HeadlossFormula::HazenWilliams);
        for i in 0..20_000 {
            let p = Point2::new(500_000.0 + f64::from(i % 150) * 80.0, 4_420_000.0 + f64::from(i / 150) * 80.0);
            m.junctions.push(Junction::new(format!("J{i}"), p, 0.0));
            if i > 0 {
                m.pipes.push(pipe(&format!("P{i}"), &format!("J{}", i - 1), &format!("J{i}"), 80.0));
            }
            // Long chains of derived nodes.
            if i % 5000 != 0 {
                m.elevation_provenance
                    .insert(format!("J{i}"), ElevationProvenance::new(0.0, ElevationOrigin::Derived, true));
            }
        }
        let t = std::time::Instant::now();
        let requests = epanet_requests(&m, Some(&UTM));
        assert_eq!(requests.len(), 5, "four anchors and the open end");
        let p = preview_epanet(&m, &fetched(&requests, |_| Some(100.0)));
        let r = apply_epanet(&mut m, &p);
        assert_eq!((r.changed.len(), r.interpolated.len()), (5, 19_995));
        for p in m.elevation_provenance.values_mut() {
            p.origin = ElevationOrigin::Fetched;
        }
        let p = preview_epanet(&m, &fetched(&epanet_requests(&m, Some(&UTM)), |id| Some(id.len() as f64)));
        assert_eq!(apply_epanet(&mut m, &p).changed.len(), 20_000);
        assert!(t.elapsed().as_secs_f64() < 5.0, "{:?}", t.elapsed());
    }
}
