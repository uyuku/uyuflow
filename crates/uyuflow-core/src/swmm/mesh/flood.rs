//! Flood preview: water that leaves the manholes is poured onto the mesh, runs to the lowest
//! ground and fills hollows with a level surface until they spill over.
//!
//! This is a volume balance, not a solution of the shallow water equations: it has no velocities,
//! no travel time and shows no water on slopes.

use std::cmp::{Ordering, Reverse};
use std::collections::{BinaryHeap, HashMap};

use rayon::prelude::*;

use super::{MeshError, MeshTarget, Plane, SurfaceMesh, cross};
use crate::cancel::Job;
use crate::geo::crs::Crs;
use crate::series::Series;
use crate::swmm::model::SwmmModel;
use crate::swmm::results::{SwmmNodeParameter, SwmmResults};

pub const PREVIEW_NOTE: &str = "Screening preview: flood volumes of the 1D results spread over the terrain by level filling. \
Not a two-dimensional flow simulation: no velocities, no travel time, no water on slopes.";

/// Water volumes of one period, m³. `poured` = `stored` + `left`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Balance {
    pub poured_m3: f64,
    /// On the mesh.
    pub stored_m3: f64,
    /// Ran over the edge of the mesh.
    pub left_m3: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FloodPreview {
    /// Seconds since the start of the simulation, as in the results.
    pub times: Vec<i64>,
    /// Water depth `[period][triangle]` in the model's length unit.
    pub depth: Series,
    /// Greatest depth of each triangle over all periods.
    pub max_depth: Vec<f64>,
    pub balance: Vec<Balance>,
    /// Restrictions to show next to the map; the first one is always [`PREVIEW_NOTE`].
    pub notes: Vec<String>,
}

impl FloodPreview {
    /// Range of the wet depths for a legend, of one period or of all; `None` when all is dry.
    pub fn depth_range(&self, period: Option<usize>) -> Option<(f64, f64)> {
        self.depth.range(period, |d| if d > 0.0 { d } else { f64::NAN })
    }

    pub fn wet_triangles(&self, period: usize) -> usize {
        self.depth.row(period).iter().filter(|d| **d > 0.0).count()
    }
}

/// Computes the preview for all periods of a simulation of `m`.
pub fn flood_preview(mesh: &SurfaceMesh, m: &SwmmModel, r: &SwmmResults, crs: &Crs, job: &Job) -> Result<FloodPreview, MeshError> {
    let defects = mesh.problems(m);
    if !defects.is_empty() || mesh.is_empty() {
        return Err(MeshError::Invalid(if mesh.is_empty() { "it has no triangles".into() } else { defects.join("; ") }));
    }
    let k = m.options.flow_units.meters_per_length();
    let ground = Ground::new(mesh, crs, k)?;
    let mut notes = vec![PREVIEW_NOTE.to_owned()];

    // Cumulative volume on the surface, one column per flooding node.
    let mut sources: Vec<(usize, Vec<f64>)> = Vec::new();
    let mut unplaced: Vec<&str> = Vec::new();
    let mut ponding = false;
    let entries = ground.entries(mesh);
    for (i, id) in r.node_ids.iter().enumerate() {
        if m.outfall(id).is_some() {
            continue;
        }
        let area = m.junction(id).filter(|_| m.options.allow_ponding).map_or(0.0, |j| j.ponded_area);
        let volumes: Vec<f64> = if area > 0.0 {
            // The engine keeps ponded water at the node and lets it drain back.
            ponding = true;
            let full = m.junction(id).map_or(0.0, |j| j.max_depth);
            r.node_series(SwmmNodeParameter::Depth).column(i).map(|d| (d - full).max(0.0) * area * k * k * k).collect()
        } else {
            let mut sum = 0.0;
            let mut last = (0, 0.0);
            r.node_series(SwmmNodeParameter::Flooding)
                .column(i)
                .zip(&r.times)
                .map(|(q, &t)| {
                    let q = r.flow_units.flow_unit().to_lps(q.max(0.0)) / 1000.0;
                    sum += (q + last.1) / 2.0 * (t - last.0) as f64;
                    last = (t, q);
                    sum
                })
                .collect()
        };
        if volumes.iter().any(|v| *v > 0.0) {
            match entries.get(id.as_str()) {
                Some(&t) => sources.push((t, volumes)),
                None => unplaced.push(id),
            }
        }
    }
    if !unplaced.is_empty() {
        notes.push(format!("Flooding outside the mesh is not shown: {}. Extend the area or couple the nodes", unplaced.join(", ")));
    }
    if ponding {
        notes.push("Nodes with a ponded area: the ponded volume is shown, which drains back into the sewer".into());
    } else if let Some(engine) = engine_flood_volume(r) {
        let ours: f64 = sources.iter().filter_map(|s| s.1.last()).sum();
        // The report rounds to 1 m³ (SI) or 3.8 m³ (US).
        if unplaced.is_empty() && (ours - engine).abs() > 0.1 * engine + 4.0 {
            notes.push(format!("The results give {ours:.0} m³ of flooding, the engine counted {engine:.0} m³; use a shorter report step"));
        }
    }

    let (periods, n) = (r.periods(), mesh.triangles.len());
    let done = std::sync::atomic::AtomicUsize::new(0);
    let rows: Vec<(Vec<f64>, Balance)> = (0..periods)
        .into_par_iter()
        .map(|p| {
            if job.is_cancelled() {
                return Err(MeshError::Cancelled);
            }
            let water: Vec<(usize, f64)> = sources.iter().map(|s| (s.0, s.1[p])).filter(|w| w.1 > 0.0).collect();
            let (mut depth, balance) = ground.fill(&water);
            depth.iter_mut().for_each(|d| *d /= k);
            job.set_progress((done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1) as f64 / periods as f64);
            Ok((depth, balance))
        })
        .collect::<Result<_, _>>()?;
    let mut depth = Series::new(n);
    let mut max_depth = vec![0.0f64; n];
    for (row, _) in &rows {
        depth.push_row(row);
        max_depth.iter_mut().zip(row).for_each(|(m, d)| *m = m.max(*d));
    }
    let balance: Vec<Balance> = rows.into_iter().map(|r| r.1).collect();
    if let Some(b) = balance.iter().max_by(|a, b| a.left_m3.total_cmp(&b.left_m3)).filter(|b| b.left_m3 > 0.01 * b.poured_m3) {
        notes.push(format!("{:.0} m³ of {:.0} m³ run over the edge of the mesh; extend the area to follow them", b.left_m3, b.poured_m3));
    }
    Ok(FloodPreview { times: r.times.clone(), depth, max_depth, balance, notes })
}

/// Spreads volumes (m³) given per triangle over the mesh. Returns depths in the model's length
/// unit and the balance.
pub fn spread(mesh: &SurfaceMesh, m: &SwmmModel, crs: &Crs, water: &[(usize, f64)]) -> Result<(Vec<f64>, Balance), MeshError> {
    let defects = mesh.problems(m);
    if !defects.is_empty() || mesh.is_empty() {
        return Err(MeshError::Invalid(defects.join("; ")));
    }
    let k = m.options.flow_units.meters_per_length();
    let valid: Vec<(usize, f64)> = water.iter().copied().filter(|w| w.0 < mesh.triangles.len() && w.1 > 0.0 && w.1.is_finite()).collect();
    let (mut depth, balance) = Ground::new(mesh, crs, k)?.fill(&valid);
    depth.iter_mut().for_each(|d| *d /= k);
    Ok((depth, balance))
}

/// Volume lost by flooding according to the engine's report, m³.
fn engine_flood_volume(r: &SwmmResults) -> Option<f64> {
    let flow = &r.report[r.report.find("Flow Routing Continuity")?..];
    let line = flow.lines().find(|l| l.contains("Flooding Loss"))?;
    let v: f64 = line.split_whitespace().last()?.parse().ok()?;
    // 10⁶ litres or 10⁶ US gallons.
    Some(v * if r.flow_units.is_si() { 1000.0 } else { 3_785.411_784 })
}

const NONE: u32 = u32::MAX;

/// Triangles as flat cells in metres.
struct Ground {
    bed: Vec<f64>,
    area: Vec<f64>,
    next: Vec<[u32; 3]>,
}

/// Bed level and number of a cell, ordered for the queues.
#[derive(Clone, Copy, PartialEq)]
struct Cell(f64, u32);

impl Eq for Cell {}

impl Ord for Cell {
    fn cmp(&self, o: &Self) -> Ordering {
        self.0.total_cmp(&o.0).then(self.1.cmp(&o.1))
    }
}

impl PartialOrd for Cell {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

/// Connected water body with one level.
struct Pool {
    level: f64,
    area: f64,
    cells: Vec<u32>,
    /// Neighbouring cells, lowest first; may still contain cells added in the meantime.
    rim: BinaryHeap<Reverse<Cell>>,
    /// Touches the edge of the mesh, where further water leaves.
    open: bool,
}

impl Ground {
    fn new(mesh: &SurfaceMesh, crs: &Crs, k: f64) -> Result<Self, MeshError> {
        let plane = Plane::new(crs, mesh.bounds().ok_or(MeshError::Scale)?)?;
        let n = mesh.triangles.len();
        let mut g = Self { bed: Vec::with_capacity(n), area: Vec::with_capacity(n), next: vec![[NONE; 3]; n] };
        let mut open: HashMap<(usize, usize), (usize, usize)> = HashMap::with_capacity(2 * n);
        for (i, t) in mesh.triangles.iter().enumerate() {
            let p = t.v.map(|v| plane.metres(mesh.point(v)));
            g.area.push(cross(p[0], p[1], p[2]).abs() / 2.0);
            g.bed.push(t.v.iter().map(|&v| mesh.vertices[v].z).sum::<f64>() / 3.0 * k);
            for j in 0..3 {
                let (a, b) = (t.v[j], t.v[(j + 1) % 3]);
                match open.remove(&(a.min(b), a.max(b))) {
                    Some((u, l)) => (g.next[i][j], g.next[u][l]) = (u as u32, i as u32),
                    None => {
                        open.insert((a.min(b), a.max(b)), (i, j));
                    }
                }
            }
        }
        Ok(g)
    }

    /// The lowest triangle each coupled node pours its water on.
    fn entries<'a>(&self, mesh: &'a SurfaceMesh) -> HashMap<&'a str, usize> {
        let lower = |a: usize, b: usize| if self.bed[b] < self.bed[a] { b } else { a };
        let mut at_vertex: Vec<Option<usize>> = vec![None; mesh.vertices.len()];
        for (i, t) in mesh.triangles.iter().enumerate() {
            for v in t.v {
                at_vertex[v] = Some(at_vertex[v].map_or(i, |j| lower(j, i)));
            }
        }
        let mut out = HashMap::new();
        for c in &mesh.couplings {
            let cell = match &c.target {
                MeshTarget::Vertex(v) => at_vertex.get(*v).copied().flatten(),
                MeshTarget::Triangle(i) => Some(*i).filter(|i| *i < mesh.triangles.len()),
                MeshTarget::Tag(tag) => (0..mesh.triangles.len()).filter(|&i| mesh.triangles[i].tag.eq_ignore_ascii_case(tag)).reduce(lower),
            };
            if let Some(cell) = cell {
                out.entry(c.node.as_str()).and_modify(|e| *e = lower(*e, cell)).or_insert(cell);
            }
        }
        out
    }

    /// Depths in metres after pouring `water` (cell, m³).
    fn fill(&self, water: &[(usize, f64)]) -> (Vec<f64>, Balance) {
        let mut depth = vec![0.0; self.bed.len()];
        let mut balance = Balance::default();
        if water.is_empty() {
            return (depth, balance);
        }
        let mut s = Surface { g: self, owner: vec![NONE; self.bed.len()], pools: Vec::new(), parent: Vec::new() };
        for &(cell, volume) in water {
            balance.poured_m3 += volume;
            balance.left_m3 += s.pour(cell as u32, volume);
        }
        for p in &s.pools {
            for &c in &p.cells {
                depth[c as usize] = (p.level - self.bed[c as usize]).max(0.0);
            }
        }
        balance.stored_m3 = depth.iter().zip(&self.area).map(|(d, a)| d * a).sum();
        (depth, balance)
    }
}

struct Surface<'a> {
    g: &'a Ground,
    owner: Vec<u32>,
    pools: Vec<Pool>,
    /// Merged pools point to the one that took them over.
    parent: Vec<u32>,
}

impl Surface<'_> {
    fn pool_at(&mut self, cell: u32) -> Option<usize> {
        let mut p = self.owner[cell as usize];
        if p == NONE {
            return None;
        }
        while self.parent[p as usize] != p {
            self.parent[p as usize] = self.parent[self.parent[p as usize] as usize];
            p = self.parent[p as usize];
        }
        self.owner[cell as usize] = p;
        Some(p as usize)
    }

    /// Follows the steepest way down to a pool, or starts one at the lowest cell reached.
    fn descend(&mut self, mut cell: u32) -> usize {
        loop {
            if let Some(p) = self.pool_at(cell) {
                return p;
            }
            let bed = |c: u32| self.g.bed[c as usize];
            let down = self.g.next[cell as usize].into_iter().filter(|&n| n != NONE).min_by(|&a, &b| bed(a).total_cmp(&bed(b)));
            match down.filter(|&n| bed(n) < bed(cell)) {
                Some(n) => cell = n,
                None => {
                    let p = self.pools.len();
                    self.parent.push(p as u32);
                    self.pools.push(Pool { level: bed(cell), area: 0.0, cells: Vec::new(), rim: BinaryHeap::new(), open: false });
                    self.add(p, cell);
                    return p;
                }
            }
        }
    }

    fn add(&mut self, p: usize, cell: u32) {
        self.owner[cell as usize] = p as u32;
        let pool = &mut self.pools[p];
        pool.cells.push(cell);
        pool.area += self.g.area[cell as usize];
        for n in self.g.next[cell as usize] {
            match n {
                NONE => pool.open = true,
                n if self.owner[n as usize] != p as u32 => pool.rim.push(Reverse(Cell(self.g.bed[n as usize], n))),
                _ => {}
            }
        }
    }

    fn merge(&mut self, a: usize, b: usize) -> usize {
        let (a, b) = if self.pools[a].cells.len() >= self.pools[b].cells.len() { (a, b) } else { (b, a) };
        let small = Pool { cells: Vec::new(), rim: BinaryHeap::new(), ..self.pools[b] };
        let small = std::mem::replace(&mut self.pools[b], small);
        let large = &mut self.pools[a];
        large.area += small.area;
        large.open |= small.open;
        large.cells.extend(small.cells);
        large.rim.extend(small.rim);
        self.parent[b] = a as u32;
        a
    }

    /// Adds water at a cell and returns the volume that leaves the mesh.
    fn pour(&mut self, cell: u32, mut volume: f64) -> f64 {
        let mut p = self.descend(cell);
        loop {
            if self.pools[p].open {
                return volume;
            }
            let Some(&Reverse(Cell(bed, c))) = self.pools[p].rim.peek() else {
                // No way out: the whole mesh is one closed basin.
                self.pools[p].level += volume / self.pools[p].area;
                return 0.0;
            };
            let owner = self.pool_at(c);
            if owner == Some(p) {
                self.pools[p].rim.pop();
                continue;
            }
            let level = self.pools[p].level;
            if bed < level {
                // Full to a saddle: the rest runs down the other side, or both sides are level.
                let q = self.descend(c);
                p = if self.pools[q].level >= level { self.merge(p, q) } else { q };
                continue;
            }
            let room = (bed - level) * self.pools[p].area;
            if volume <= room {
                self.pools[p].level += volume / self.pools[p].area;
                return 0.0;
            }
            volume -= room;
            self.pools[p].level = bed;
            self.pools[p].rim.pop();
            match owner {
                Some(q) => p = self.merge(p, q),
                None => self.add(p, c),
            }
        }
    }
}
