use super::*;
use crate::cancel::Job;
use crate::geometry::{point_in_polygon, polygon_area, polygon_signed_area};
use crate::swmm::engine::SwmmEngine;
use crate::swmm::inp;
use crate::swmm::model::{Conduit, DirectInflow, Manhole, Outfall, SwmmFlowUnit, XSection};

const CRS: Crs = Crs::Utm { zone: 35, north: true };

fn network(nodes: &[(&str, f64, f64, f64)]) -> SwmmModel {
    let mut m = SwmmModel::new_project(SwmmFlowUnit::Lps);
    for &(id, x, y, rim) in nodes {
        m.junctions.push(Manhole { id: id.into(), x, y, invert: rim - 2.0, max_depth: 2.0, ..Manhole::default() });
    }
    m
}

fn square(size: f64) -> Vec<Point2> {
    [(0.0, 0.0), (size, 0.0), (size, size), (0.0, size)].map(|(x, y)| Point2::new(x, y)).to_vec()
}

fn options(cell_m: f64) -> MeshOptions {
    MeshOptions { cell_m, ..MeshOptions::default() }
}

/// Mesh with elevations of a formula.
fn formula(domain: &[Point2], cell: f64, z: &(dyn Fn(Point2) -> f64 + Sync)) -> SurfaceMesh {
    let f = |p: Point2| Some(z(p));
    generate(&SwmmModel::default(), domain, &Terrain::Model(&f), &CRS, &options(cell), &Job::default()).unwrap().mesh
}

fn close(a: f64, b: f64, tol: f64) {
    assert!((a - b).abs() <= tol, "{a} instead of {b}");
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Area, orientation and Euler's formula: together they exclude holes, overlaps and loose vertices.
fn check(mesh: &SurfaceMesh, m: &SwmmModel, area: f64) {
    assert_eq!(mesh.problems(m), Vec::<String>::new());
    let sum: f64 = (0..mesh.triangles.len()).map(|i| polygon_signed_area(&mesh.corners(i).unwrap())).inspect(|a| assert!(*a > 0.0)).sum();
    close(sum, area, 1e-6 * area);
    let edges: HashSet<(usize, usize)> =
        mesh.triangles.iter().flat_map(|t| (0..3).map(|i| (t.v[i].min(t.v[(i + 1) % 3]), t.v[i].max(t.v[(i + 1) % 3])))).collect();
    assert_eq!(mesh.vertices.len() + mesh.triangles.len(), edges.len() + 1);
}

#[test]
fn mesh_fills_the_area_and_meets_the_manholes() {
    // L-shaped, clockwise and closed, at real UTM coordinates.
    let (e, n) = (512_300.0, 4_421_700.0);
    let l: Vec<Point2> = [(0.0, 0.0), (0.0, 200.0), (80.0, 200.0), (80.0, 90.0), (250.0, 90.0), (250.0, 0.0), (0.0, 0.0)]
        .map(|(x, y)| Point2::new(e + x, n + y))
        .to_vec();
    let mut m = network(&[
        ("Çarşı", e + 41.3, n + 50.2, 101.0), ("MH-2", e + 42.0, n + 50.9, 102.0), ("MH-3", e + 200.0, n + 45.0, 99.0),
        ("Kenar", e + 249.5, n + 30.0, 98.0), ("Dışarı", e + 200.0, n + 150.0, 97.0),
    ]);
    m.outfalls.push(Outfall { id: "OF".into(), x: e + 100.0, y: n + 20.0, invert: 90.0, ..Outfall::default() });
    let g = generate(&m, &l, &Terrain::Nodes, &CRS, &options(8.0), &Job::default()).unwrap();
    let area = 80.0 * 200.0 + 170.0 * 90.0;
    check(&g.mesh, &m, area);
    close(g.area_m2, area, 1e-6 * area);
    assert!(g.min_angle_deg > 20.0, "{}", g.min_angle_deg);
    let expected = area / (0.433 * 64.0);
    assert!((g.mesh.triangles.len() as f64 / expected - 1.0).abs() < 0.25, "{} {expected}", g.mesh.triangles.len());
    assert!(g.mesh.triangles.iter().all(|t| t.manning_n == 0.015));

    assert_eq!(g.outside, ["Dışarı"]);
    assert_eq!(g.mesh.couplings.iter().map(|c| c.node.as_str()).collect::<Vec<_>>(), ["Çarşı", "MH-2", "MH-3", "Kenar"]);
    let at = |i: usize| match g.mesh.couplings[i].target {
        MeshTarget::Vertex(v) => &g.mesh.vertices[v],
        ref t => panic!("{t:?}"),
    };
    // Exactly at the manhole with its ground level; the neighbour a metre away shares the vertex.
    assert!((at(0).x - m.junctions[0].x).abs() < 1e-6 && (at(0).y - m.junctions[0].y).abs() < 1e-6);
    assert_eq!((at(0).z, at(2).z), (101.0, 99.0));
    assert_eq!(g.mesh.couplings[0].target, g.mesh.couplings[1].target);
    assert!((at(3).x - e - 249.5).hypot(at(3).y - n - 30.0) < 8.0);
    let (lo, hi) = g.mesh.bed_range().unwrap();
    assert!(lo >= 97.0 && hi <= 102.0, "interpolation stays within the data");
    assert!(g.notes[0].contains("5 node ground levels"));

    m.surface_mesh = g.mesh.into();
    let back = inp::parse(&inp::write(&m)).model.surface_mesh;
    assert_eq!((back.triangles.len(), back.couplings.len()), (m.surface_mesh.triangles.len(), 4));
    check(&back, &m, area);
}

#[test]
fn degrees_and_feet_are_converted() {
    let ring: Vec<Point2> = (0..40)
        .map(|i| (f64::from(i) * std::f64::consts::TAU / 40.0).sin_cos())
        .map(|(s, c)| Point2::new(27.14 + 0.002 * c, 38.42 + 0.0016 * s))
        .collect();
    let mut m = network(&[]);
    m.options.flow_units = SwmmFlowUnit::Gpm;
    m.junctions.push(Manhole { id: "A".into(), x: 27.14, y: 38.42, invert: 0.0, max_depth: 6.0, ..Manhole::default() });
    let z = |_: Point2| Some(3.0);
    let g = generate(&m, &ring, &Terrain::Model(&z), &Crs::Wgs84, &options(12.0), &Job::default()).unwrap();
    let area = Crs::Wgs84.polygon_area_m2(&ring);
    assert!((g.area_m2 / area - 1.0).abs() < 0.002, "{} {area}", g.area_m2);
    assert_eq!(g.mesh.problems(&m), Vec::<String>::new());
    // Openings are stored in the units of the project.
    close(g.mesh.couplings[0].area, 0.283 * 10.7639, 1e-3);
    // 100 m³ on a flat triangle grid run off; in a closed dent they stay. Depths are in feet.
    let dent = |p: Point2| Some(if (p.x - 27.14).hypot(p.y - 38.42) < 0.0008 { 0.0 } else { 10.0 });
    let g = generate(&m, &ring, &Terrain::Model(&dent), &Crs::Wgs84, &options(12.0), &Job::default()).unwrap();
    let low = (0..g.mesh.triangles.len()).find(|&i| g.mesh.triangles[i].v.iter().all(|&v| g.mesh.vertices[v].z == 0.0)).unwrap();
    let (depth, b) = spread(&g.mesh, &m, &Crs::Wgs84, &[(low, 100.0)]).unwrap();
    let wet: f64 = (0..depth.len()).map(|i| depth[i] * 0.3048 * Crs::Wgs84.polygon_area_m2(&g.mesh.corners(i).unwrap())).sum();
    close(wet, 100.0, 0.3);
    assert_eq!((b.left_m3, b.poured_m3), (0.0, 100.0));
}

#[test]
fn random_outlines_are_meshed_exactly() {
    let mut r = Random(42);
    for round in 0..300 {
        // Star-shaped rings with corners at random radii: many sharp notches and spikes.
        let n = 3 + (r.next() * 30.0) as usize;
        let ring: Vec<Point2> = (0..n)
            .map(|i| {
                let (s, c) = ((i as f64 + 0.8 * r.next()) / n as f64 * std::f64::consts::TAU).sin_cos();
                let d = 20.0 + 180.0 * r.next();
                Point2::new(1e6 + d * c, 4e6 + d * s)
            })
            .collect();
        let nodes: Vec<(String, Point2)> = (0..20).map(|i| (format!("N{i}"), Point2::new(1e6 + 300.0 * (r.next() - 0.5), 4e6 + 300.0 * (r.next() - 0.5)))).collect();
        let list: Vec<(&str, f64, f64, f64)> = nodes.iter().map(|(id, p)| (id.as_str(), p.x, p.y, 10.0)).collect();
        let m = network(&list);
        let z = |_: Point2| Some(1.0);
        match generate(&m, &ring, &Terrain::Model(&z), &CRS, &options(9.0), &Job::default()) {
            Ok(g) => {
                check(&g.mesh, &m, g.area_m2);
                assert!((g.area_m2 / polygon_area(&ring) - 1.0).abs() < 0.05, "round {round}");
                assert_eq!(g.outside.len(), nodes.iter().filter(|(_, p)| !point_in_polygon(*p, &ring)).count(), "round {round}");
            }
            Err(e) => assert!(matches!(e, MeshError::Domain(_)), "round {round}: {e} {ring:?}"),
        }
    }
}

#[test]
fn unusable_input_is_explained() {
    let m = network(&[("A", 10.0, 10.0, 5.0), ("B", 50.0, 50.0, 6.0)]);
    let z = |_: Point2| Some(1.0);
    let flat = Terrain::Model(&z);
    let run = |ring: &[Point2], t: &Terrain<'_>, o: &MeshOptions| generate(&m, ring, t, &CRS, o, &Job::default()).unwrap_err();
    let p = |x: f64, y: f64| Point2::new(x, y);
    assert!(matches!(run(&[], &flat, &options(5.0)), MeshError::Domain(_)));
    assert!(matches!(run(&[p(0.0, 0.0), p(9.0, 9.0)], &flat, &options(5.0)), MeshError::Domain(_)));
    assert!(matches!(run(&[p(0.0, 0.0), p(9.0, f64::NAN), p(5.0, 1.0)], &flat, &options(5.0)), MeshError::Domain(_)));
    let bow = [p(0.0, 0.0), p(100.0, 100.0), p(100.0, 0.0), p(0.0, 100.0)];
    assert!(run(&bow, &flat, &options(5.0)).to_string().contains("crosses itself near 50.0, 50.0"));
    let s = square(100.0);
    assert!(matches!(run(&s, &flat, &options(500.0)), MeshError::Domain(_)));
    assert!(matches!(run(&s, &flat, &options(0.0)), MeshError::Option(_)));
    assert!(matches!(run(&s, &flat, &options(f64::NAN)), MeshError::Option(_)));
    match run(&s, &flat, &options(0.1)) {
        MeshError::TooFine { cell_m, limit, .. } => assert!(cell_for_triangles(&s, &CRS, limit) < cell_m),
        e => panic!("{e}"),
    }
    assert_eq!(run(&s, &Terrain::Nodes, &options(5.0)), MeshError::NoTerrain(2));
    let half = |p: Point2| (p.x < 50.0).then_some(1.0);
    assert!(matches!(run(&s, &Terrain::Model(&half), &options(5.0)), MeshError::Uncovered { .. }));
    let job = Job::default();
    job.cancel();
    assert_eq!(generate(&m, &s, &flat, &CRS, &options(5.0), &job), Err(MeshError::Cancelled));

    let empty = SwmmModel::default();
    assert_eq!(suggested_domain(&empty, &CRS, 20.0), None);
    let ring = suggested_domain(&m, &CRS, 20.0).unwrap();
    assert!(point_in_polygon(p(10.0, 10.0), &ring) && !point_in_polygon(p(10.0, 50.0), &ring));
    // Two regular twelve-sided polygons of 1200 m² around the nodes and the strip between them.
    let area = 1200.0 + 3200f64.sqrt() * 40.0 * 15f64.to_radians().cos();
    close(polygon_area(&ring), area, 1e-6 * area);

    let mut broken = SurfaceMesh {
        vertices: s.iter().map(|p| MeshVertex { x: p.x, y: p.y, ..MeshVertex::default() }).collect(),
        triangles: [[0, 1, 2], [0, 2, 1], [0, 0, 1], [0, 1, 99]].map(|v| MeshTriangle { v, manning_n: 0.02, tag: String::new() }).to_vec(),
        couplings: vec![MeshCoupling { target: MeshTarget::Vertex(77), node: "X".into(), discharge_coeff: 0.6, area: 1.0 }],
    };
    // One of each kind.
    assert_eq!(broken.problems(&m).len(), 6, "{:?}", broken.problems(&m));
    assert!(matches!(spread(&broken, &m, &CRS, &[(0, 1.0)]), Err(MeshError::Invalid(_))));
    assert_eq!(MeshIndex::new(&broken).triangle_at(&broken, p(80.0, 20.0)), Some(0));
    broken.triangles.clear();
    assert!(matches!(spread(&broken, &m, &CRS, &[]), Err(MeshError::Invalid(_))));
    assert_eq!(MeshIndex::new(&broken).triangle_at(&broken, p(80.0, 20.0)), None);
}

#[test]
fn water_finds_the_level_of_a_paraboloid() {
    // z = r²/1000: a level L holds V = 500·π·L².
    let c = Point2::new(200.0, 200.0);
    let mesh = formula(&square(400.0), 5.0, &|p| p.distance(c).powi(2) / 1000.0);
    let index = MeshIndex::new(&mesh);
    let start = index.triangle_at(&mesh, Point2::new(60.0, 320.0)).unwrap();
    for level in [2.0, 5.0, 10.0] {
        let volume = 500.0 * std::f64::consts::PI * level * level;
        let (depth, b) = spread(&mesh, &SwmmModel::default(), &CRS, &[(start, volume)]).unwrap();
        close(b.stored_m3, volume, 1e-9 * volume);
        assert_eq!(b.left_m3, 0.0);
        let deepest = depth.iter().copied().fold(0.0, f64::max);
        close(deepest, level, 0.03 * level);
        // Dry far from the pond, also where the water was poured.
        assert_eq!(depth[start], 0.0);
    }
    // The rim of the square is lowest in the middle of its sides, at 40 m; the edge triangles
    // there lie a little lower.
    let full = 500.0 * std::f64::consts::PI * 1600.0;
    let (depth, b) = spread(&mesh, &SwmmModel::default(), &CRS, &[(start, 2.0 * full)]).unwrap();
    close(b.stored_m3, full, 0.05 * full);
    close(b.stored_m3 + b.left_m3, 2.0 * full, 1e-6 * full);
    assert!(depth.iter().copied().fold(0.0, f64::max) <= 40.0);
    close(index.elevation_at(&mesh, Point2::new(300.0, 200.0)).unwrap(), 10.0, 0.05);
    assert_eq!(index.elevation_at(&mesh, Point2::new(500.0, 200.0)), None);
}

#[test]
fn hollows_spill_over_and_join() {
    // Two hollows with their beds at 0 m and 1 m, saddle at 2 m, walls of 10 m. They hold about
    // 56,000 m³ and 28,000 m³ up to the saddle.
    let z = |p: Point2| {
        if p.y < 20.0 || p.y > 180.0 || p.x < 20.0 || p.x > 380.0 {
            10.0
        } else if p.x < 195.0 {
            0.0
        } else if p.x <= 205.0 {
            2.0
        } else {
            1.0
        }
    };
    let ring = [(0.0, 0.0), (400.0, 0.0), (400.0, 200.0), (0.0, 200.0)].map(|(x, y)| Point2::new(x, y));
    let mesh = formula(&ring, 5.0, &z);
    let index = MeshIndex::new(&mesh);
    let m = SwmmModel::default();
    let at = |x: f64| index.triangle_at(&mesh, Point2::new(x, 100.0)).unwrap();
    let level = |d: &[f64], x: f64| d[at(x)] + mesh.triangles[at(x)].v.iter().map(|&v| mesh.vertices[v].z).sum::<f64>() / 3.0;
    let pour = |v: f64| spread(&mesh, &m, &CRS, &[(at(100.0), v)]).unwrap();

    let (d, _) = pour(10_000.0);
    assert!(d[at(100.0)] > 0.3 && d[at(100.0)] < 0.5 && d[at(300.0)] == 0.0);
    let (d, b) = pour(70_000.0);
    // The first hollow is full to the saddle, the rest is in the second one.
    close(d[at(100.0)], 2.0, 1e-9);
    assert!(d[at(300.0)] > 0.05 && d[at(300.0)] < 1.0, "{}", d[at(300.0)]);
    close(b.stored_m3, 70_000.0, 1e-4);
    // Both full: one level above the saddle.
    let (d, b) = pour(120_000.0);
    close(level(&d, 100.0), level(&d, 300.0), 1e-9);
    assert!(level(&d, 200.0) > 2.0);
    close(b.stored_m3, 120_000.0, 1e-4);
    // The order in which manholes flood does not matter for the result.
    let parts = |w: &[(usize, f64)]| spread(&mesh, &m, &CRS, w).unwrap().0;
    let (a, b) = (parts(&[(at(100.0), 90_000.0), (at(300.0), 30_000.0)]), parts(&[(at(300.0), 30_000.0), (at(100.0), 90_000.0)]));
    a.iter().zip(&b).for_each(|(a, b)| close(*a, *b, 1e-9));
    // On a slope nothing stays.
    let slope = formula(&ring, 5.0, &|p| p.x / 100.0);
    let (d, b) = spread(&slope, &m, &CRS, &[(50, 500.0)]).unwrap();
    assert!(d.iter().sum::<f64>() < 0.5 && b.left_m3 > 490.0, "{b:?}");
}

#[test]
fn rough_terrain_keeps_every_drop_and_level_surfaces() {
    let mut r = Random(7);
    let m = SwmmModel::default();
    for _ in 0..40 {
        let waves: Vec<[f64; 4]> = (0..6).map(|_| [r.next() * 0.1, r.next() * 0.1, r.next() * 6.0, r.next()]).collect();
        let mesh = formula(&square(300.0), 8.0, &|p| {
            20.0 + p.distance(Point2::new(150.0, 150.0)) * 0.01 + waves.iter().map(|w| w[3] * (w[0] * p.x + w[1] * p.y + w[2]).sin()).sum::<f64>()
        });
        let water: Vec<(usize, f64)> =
            (0..15).map(|_| ((r.next() * mesh.triangles.len() as f64) as usize, r.next().powi(3) * 5000.0)).collect();
        let (depth, b) = spread(&mesh, &m, &CRS, &water).unwrap();
        close(b.stored_m3 + b.left_m3, water.iter().map(|w| w.1).sum(), 1e-6);
        let bed: Vec<f64> = mesh.triangles.iter().map(|t| t.v.iter().map(|&v| mesh.vertices[v].z).sum::<f64>() / 3.0).collect();
        let mut sides: HashMap<(usize, usize), usize> = HashMap::new();
        for (i, t) in mesh.triangles.iter().enumerate() {
            for k in 0..3 {
                let (a, b) = (t.v[k], t.v[(k + 1) % 3]);
                if let Some(j) = sides.insert((a.min(b), a.max(b)), i) {
                    for (i, j) in [(i, j), (j, i)] {
                        let level = bed[i] + depth[i];
                        // Water stands level and never above a lower dry neighbour.
                        assert!(depth[i] <= 1e-9 || bed[j] >= level - 1e-9 || (bed[j] + depth[j] - level).abs() < 1e-9);
                    }
                }
            }
        }
    }
}

/// One manhole that receives more than its pipe can carry, in a shallow dent of the street.
fn flooding(units: SwmmFlowUnit) -> SwmmModel {
    let k = units.meters_per_length();
    let mut m = SwmmModel::new_project(units);
    m.options.report_step = "00:01:00".into();
    m.options.routing_step = "00:00:05".into();
    m.options.end_time = "02:00:00".into();
    for (id, x, lps) in [("Taşan", 100.0, 90.0), ("MH-2", 160.0, 0.0)] {
        m.junctions.push(Manhole {
            id: id.into(), x, y: 100.0, invert: 8.0 / k, max_depth: 2.0 / k,
            inflow: DirectInflow { baseline: units.flow_unit().from_lps(lps), ..DirectInflow::default() },
            ..Manhole::default()
        });
    }
    m.outfalls.push(Outfall { id: "OF".into(), x: 220.0, y: 100.0, invert: 7.8 / k, ..Outfall::default() });
    for (id, from, to) in [("C-1", "Taşan", "MH-2"), ("C-2", "MH-2", "OF")] {
        m.conduits.push(Conduit { id: id.into(), from: from.into(), to: to.into(), length: 60.0 / k, section: XSection::circular(0.2 / k), ..Conduit::default() });
    }
    m
}

#[test]
fn preview_shows_the_volume_the_engine_lost() {
    for units in [SwmmFlowUnit::Lps, SwmmFlowUnit::Cfs] {
        let k = units.meters_per_length();
        let mut m = flooding(units);
        let z = |p: Point2| Some((10.0 + p.distance(Point2::new(100.0, 100.0)) / 200.0) / k);
        let g = generate(&m, &square(200.0), &Terrain::Model(&z), &CRS, &options(5.0), &Job::default()).unwrap();
        let r = SwmmEngine::run(&m).unwrap();
        let job = Job::default();
        let f = flood_preview(&g.mesh, &m, &r, &CRS, &job).unwrap();
        assert_eq!((f.depth.rows(), f.depth.cols(), f.balance.len()), (r.periods(), g.mesh.triangles.len(), r.periods()));
        assert_eq!(f.notes, [PREVIEW_NOTE], "the engine's own flood volume agrees");
        close(f64::from(job.progress()), 1.0, 1e-3);
        for b in &f.balance {
            close(b.stored_m3 + b.left_m3, b.poured_m3, 1e-6);
        }
        assert!(f.balance.windows(2).all(|w| w[1].poured_m3 >= w[0].poured_m3));
        // 90 L/s arrive, the pipe carries about 40: a few hundred m³ in two hours.
        let last = f.balance.last().unwrap();
        assert!(last.poured_m3 > 200.0 && last.poured_m3 < 648.0, "{last:?}");
        // A cone of 1:200 with that volume: V = π/3 (200 L)² L.
        let level = (last.poured_m3 * 3.0 / std::f64::consts::PI / 40_000.0).cbrt();
        // The lowest triangle lies 3 m from the tip on average, 0.017 m above it.
        close(f.depth_range(None).unwrap().1 * k, level - 0.017, 0.03 * level);
        let p = r.periods() - 1;
        assert_eq!(f.max_depth, f.depth.row(p));
        assert!(f.wet_triangles(p) > f.wet_triangles(5) && f.wet_triangles(5) > 0);

        // The same water without a mesh below the manhole is reported, not lost in silence.
        let far = generate(&m, &[(150.0, 50.0), (200.0, 50.0), (200.0, 150.0), (150.0, 150.0)].map(|(x, y)| Point2::new(x, y)), &Terrain::Model(&z), &CRS, &options(5.0), &job).unwrap();
        assert_eq!(far.outside, ["Taşan"]);
        let f = flood_preview(&far.mesh, &m, &r, &CRS, &job).unwrap();
        assert!(f.notes[1].contains("Taşan") && f.depth_range(None).is_none());

        // With ponding the engine keeps the water at the node.
        m.options.allow_ponding = true;
        m.junctions[0].ponded_area = 500.0 / k / k;
        let r = SwmmEngine::run(&m).unwrap();
        let f = flood_preview(&g.mesh, &m, &r, &CRS, &job).unwrap();
        let depth = r.node_value("Taşan", crate::swmm::results::SwmmNodeParameter::Depth, p).unwrap() * k;
        close(f.balance[p].poured_m3, (depth - 2.0) * 500.0, 0.01);
        assert!(depth > 2.1 && f.notes[1].contains("ponded area"));

        job.cancel();
        assert_eq!(flood_preview(&g.mesh, &m, &r, &CRS, &job), Err(MeshError::Cancelled));
    }
}

#[test]
fn hand_made_mesh_of_a_file_is_usable() {
    // Its triangles are clockwise and carry tags.
    let text = include_str!("../../../../../assets/samples/uyuflow_SWMM_Showcase.inp");
    let mut m = inp::parse(text).model;
    let mesh = m.surface_mesh.clone();
    assert_eq!((mesh.triangles.len(), mesh.couplings.len()), (16, 5));
    assert_eq!(mesh.problems(&m), Vec::<String>::new());
    let r = SwmmEngine::run(&m).unwrap();
    let f = flood_preview(&mesh, &m, &r, &CRS, &Job::default()).unwrap();
    assert_eq!(f.depth.rows(), r.periods());
    f.balance.iter().for_each(|b| close(b.stored_m3 + b.left_m3, b.poured_m3, 1e-6));
    // MH5 floods when it receives far more than its sewer carries; the water leaves downhill.
    m.junctions.iter_mut().find(|j| j.id == "MH5").unwrap().inflow.baseline = 5000.0;
    m.options.allow_ponding = false;
    let r = SwmmEngine::run(&m).unwrap();
    let f = flood_preview(&mesh, &m, &r, &CRS, &Job::default()).unwrap();
    let last = f.balance.last().unwrap();
    assert!(last.poured_m3 > 1000.0);
    close(last.stored_m3 + last.left_m3, last.poured_m3, 1e-6 * last.poured_m3);
    let tagged = MeshCoupling { target: MeshTarget::Tag("t8".into()), ..mesh.couplings[0].clone() };
    assert!(SurfaceMesh { couplings: vec![tagged], ..(*mesh).clone() }.problems(&m).is_empty(), "tags ignore case");
}

#[test]
fn twenty_thousand_triangles_are_quick() {
    let nodes: Vec<(String, f64, f64)> = (0..1000).map(|i| (format!("N{i}"), 20.0 + 48.0 * f64::from(i % 40), 20.0 + 78.0 * f64::from(i / 40))).collect();
    let list: Vec<(&str, f64, f64, f64)> = nodes.iter().map(|n| (n.0.as_str(), n.1, n.2, 100.0 + (n.1 / 90.0).sin() + (n.2 / 70.0).cos())).collect();
    let m = network(&list);
    let ring = square(1960.0);
    let cell = cell_for_triangles(&ring, &CRS, 20_000);
    let t = std::time::Instant::now();
    let g = generate(&m, &ring, &Terrain::Nodes, &CRS, &options(cell), &Job::default()).unwrap();
    let meshed = t.elapsed();
    assert!((18_000..24_000).contains(&g.mesh.triangles.len()), "{}", g.mesh.triangles.len());
    check(&g.mesh, &m, 1960.0 * 1960.0);
    assert!(g.min_angle_deg > 15.0, "{}", g.min_angle_deg);

    let water: Vec<(usize, f64)> = (0..500).map(|i| (i * 37, 300.0)).collect();
    let t = std::time::Instant::now();
    let (_, b) = spread(&g.mesh, &m, &CRS, &water).unwrap();
    let filled = t.elapsed();
    close(b.stored_m3 + b.left_m3, 150_000.0, 1e-3);
    println!("{} triangles in {meshed:?}, min angle {:.1}, filled in {filled:?}", g.mesh.triangles.len(), g.min_angle_deg);
    assert!(meshed.as_secs_f64() < 5.0 && filled.as_secs_f64() < 1.0, "{meshed:?} {filled:?}");
}

#[test]
fn scattered_points_are_joined_up_to_the_gap() {
    let grid: Vec<Point2> = (0..12).map(|i| Point2::new(f64::from(i % 4), f64::from(i / 4))).collect();
    let area = |p: &[Point2], t: &[[usize; 3]]| {
        let one = |t: &[usize; 3]| {
            let [a, b, c] = t.map(|i| p[i]);
            ((b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)) / 2.0
        };
        t.iter().map(one).sum::<f64>()
    };
    let t = triangulate(&grid, f64::INFINITY);
    assert_eq!(t.len(), 12);
    assert!((area(&grid, &t) - 6.0).abs() < 1e-9);
    // Two groups far apart are not joined, and a repeated or broken point does no harm.
    let mut two = grid.clone();
    two.extend(grid.iter().map(|p| Point2::new(p.x + 50.0, p.y)));
    two.push(grid[5]);
    two.push(Point2::new(f64::NAN, 0.0));
    let t = triangulate(&two, 1.5);
    assert!((area(&two, &t) - 12.0).abs() < 1e-9, "{}", area(&two, &t));
    // Nothing to fill: no point, one point, points on a line.
    assert!(triangulate(&[], 1.0).is_empty() && triangulate(&grid[..1], 1.0).is_empty());
    assert!(triangulate(&grid[..4], f64::INFINITY).is_empty());
}
