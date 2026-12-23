# Surface mesh and flood preview

Swift: `SWMM/SWMMSurfaceMesh.swift`. Rust: `crates/uyuflow-core/src/swmm/mesh/` (`mod`, `generate`, `flood`).

## Defects found in Swift

| Swift (`SWMMSurfaceMesh.swift`) | Defect | Rust |
|---|---|---|
| 135–144 | Fixed 14 × 10 grid over the padded bounding box, whatever the size or shape of the area | Constrained Delaunay mesh of a given boundary with a triangle size in metres |
| 177 | Ground level 100.0 when nothing is known | Error below three levels |
| 155, 306 | Invert of outfalls used as ground level when no ground was entered | Outfalls count only with a ground level |
| 168–177, 210 | Every vertex against every node, twice | Hashed cells: 19,300 triangles in about 0.15 s |
| 186 | Levels rounded to 0.01 m, which makes flat steps on gentle streets | Not rounded |
| 210–223 | Manholes coupled to the nearest grid point, however far; outfalls coupled too | Manholes are vertices; those outside are listed; outfalls are left out |
| 140 | Padding of 10 map units: 10 degrees for longitude/latitude | Metres through the project's coordinate system |
| 348–349 | Depth invented from the flooding rate with a weir formula, forced between 0.05 and 2 m | Volume of the flooding rate over time |
| 333 | Head minus rim is always 0 without ponding | Not used; ponded volume is taken for nodes with a ponded area |
| 330–332 | Missing results and rims counted as 0 | Nodes without a place on the mesh are named |
| 363–377 | Six smoothing passes that create water | Level filling with a volume balance per period |
| 313, 366, 400 | Metres of depth added to beds in feet | Computed in metres, returned in project units |
| 408–424 | Velocities from the invented depth, capped at 3.5 m/s | No velocities: a volume balance has none |
| 290 | Text keys for edges | Integer keys |
| 85 | Linear search per hover | `MeshIndex` |

The earlier preview showed each period on its own; water from earlier periods was forgotten. Now volumes accumulate.

## New

- Boundary checks (crossing, too few corners, too small or too fine), proposal of an outline, triangle size for a
  wanted number of triangles, terrain from nodes, survey points or a terrain model.
- `problems` finds unusable meshes in files before they are used.
- Water fills hollows, spills over saddles, joins, and leaves at the edge of the mesh; every period reports poured,
  stored and lost volume. The total is compared with the engine's own flood volume.
- Depths per triangle and period, greatest depths, legend ranges. Cancelling and progress.

## Tests run (`cargo test -p uyuflow-core --lib swmm::mesh`: 10 passed)

- L-shaped area at UTM coordinates with manholes side by side, at the edge and outside: exact area, Euler's formula,
  smallest angle above 20°, exact positions, round trip through `.inp`.
- 300 random star-shaped outlines with 20 manholes each: exact area, no overlap, no hole.
- Longitude/latitude with feet. Bad outlines, options and meshes.
- Paraboloid (volume formula, 3 %), two hollows with a saddle, slope, independence of the order.
- 40 random terrains with 15 sources: balance to 1e-6 m³, level surfaces, no water above a lower dry neighbour.
- SWMM run of a flooding manhole in LPS and CFS: poured volume agrees with the engine's report; cone depth by hand;
  ponded nodes; nodes outside the mesh.
- Sample file `uyuflow_SWMM_Showcase.inp` with its own mesh.
- 19,300 triangles with 1000 manholes: meshed in about 0.15 s, 500 sources filled in about 0.04 s.

## Not covered

- The preview is no two-dimensional flow simulation. Water on slopes, travel time, velocities, storm inlets and water that
  returns to the sewer are not shown.
- Flood volumes are integrated from reported rates; short peaks need a short report step. A deviation above 10 % is noted.
- No holes in the area (buildings) and no break lines.
- Boundary details below 5 % of the triangle size are smoothed.
- Results of external two-dimensional solvers are not read.
