# GIS, CAD and script exchange

Swift: `IO/KMLImporter.swift`, `Export/KMLExporter.swift` (KML, GeoJSON, WNTR), `Geo/GeoPackageExporter.swift`,
`Geo/GeoPackageImporter.swift`, `Geo/DXFImporter.swift`. Rust: `crates/uyuflow-core/src/gis/`.

All exporters read one table (`dataset.rs`), all importers deliver raw shapes to one builder (`topology.rs`,
`build.rs`), so a fix in snapping, units or missing values applies to every format.

## Defects found in Swift

### KML import (`KMLImporter.swift`)

| Swift line | Defect | Rust |
|---|---|---|
| 83, 309 | UTM zone chosen without asking; no Norway / Svalbard exceptions | `suggested_crs` is a proposal, the import takes the system as an argument |
| merge | Added to an existing model without comparing coordinate systems | Refused when it differs from the project's |
| 134–145 | Every line end compared with every node | Spatial hash |
| 116–132 | ID limit counted in characters, second use of a name lost the name, counter loop O(n²) | 31 / 63 **bytes** cut at a letter, suffix `_2`, changes listed |
| 150–161 | Kind from any part of folder + name ("Resources" → source, "Depot" → tank) | Whole English or Turkish words; the folder's kind can be changed before import |
| 157 | Reservoir without altitude got head 100 | Head 0 and a request to enter it |
| 161–173 | Tank 12 / 3 / 0 / 6 in feet or metres alike | Project defaults, reported |
| 205–212 | Closed line made a second node on top of the first | Loop is cut in half |
| 222 | Length unit from the options, not from the merged model; lengths raised to at least 1 | Model's unit, measured length |
| 231 | Default diameter in the wrong unit system, not reported | Project default in project units, reported with a count |
| 259–279 | Last node silently became the outfall | Only a dead end with one link, the lowest one; always reported |
| 278 | Altitude used as invert, depth 3.0 also in feet | Altitude is ground (or invert, by choice); invert one default depth below, reported |
| 325–351 | Needs `/usr/bin/unzip`, no size limit, may hang on a full pipe | Read in memory, 512 MB limit |
| 386–448 | Polygons, ExtendedData and altitudeMode ignored without a word | Read; what cannot be used is counted |
| 450–459 | `lon, lat` with a blank dropped; NaN and 500° accepted | Read; invalid coordinates counted |

### KML, GeoJSON and WNTR export (`KMLExporter.swift`)

| Swift line | Defect | Rust |
|---|---|---|
| 89, 416 | Reporting period out of range silently clamped | Error |
| 91–103, 417–418 | Invented colour ranges without results | Plain symbols |
| 180–181 | Missing pressure = 0; factor 0.70307 for every US project, also with kPa or bar | Null; height from the real pressure unit |
| 277, 309, 339, 504, 752, 795 | O(n²) lookups per link | One hash map |
| 472–474, 516–518, 725–758, 779–802 | Missing results written as 0 | Left out |
| 518 | Area fraction labelled "Fullness (d/D)" | `capacity` and `fullness` (d/D) are separate |
| 460–523, 721–765 | SWMM pumps, orifices, weirs, outlets, dividers, subcatchments and GeoJSON pumps, valves missing | All elements |
| 683–697 | Time stamps on an invented date, 1 Jan 2026 | Simulation time in the description |
| 704–709 | Control characters make invalid XML | Removed |
| – | Links with a missing end node vanish | Listed in `Dataset::warnings` |
| 825 | WNTR: file name pasted unescaped into Python, relative to the working folder; the `.inp` was not written | Quoted literal beside the script; both files written |
| 839 | No units on results; "resilience" announced but not computed | SI units; Todini index with the project's minimum pressure |
| – | WNTR ignores the PRESSURE option (kPa, bar and ft read as psi or m) and cannot read PCV, m³/s, leakage, `BACKFLOW ALLOWED` | Values converted (valves, controls, rules, PDA limits), others refused or reported |

### GeoPackage (`GeoPackageExporter.swift`, `GeoPackageImporter.swift`)

| Swift line | Defect | Rust |
|---|---|---|
| Exp 377–379 | Existing file deleted before writing | Temporary file, then rename; refused while another program has it open in WAL mode |
| Exp 404–461 | Always EPSG:4326, project system lost | Project system with WKT; custom grids get their own entry |
| Exp 78, 120, 236, 279 | Elements dropped silently | Listed |
| Exp 106 | Reservoir head stored as `elevation` | `total_head`; `elevation` is NULL |
| Exp 153, 156, 312–318 | Bends of pumps, valves, orifices, weirs lost; zeros instead of NULL | Kept; NULL |
| Exp 262–268 | `ground_elev` mixed ground and rim | `ground_elev` (surveyed) and `top_elev` (invert + depth) |
| Exp 297 | Fullness was the area fraction | As above |
| Exp 308–319 | Dividers and outlets missing, discharge coefficient stored in `roughness` | Complete; `discharge_coeff` |
| Exp 514 | No envelope, no units anywhere | Envelope; table `uyuflow_project` with all units |
| Imp 49–51 | First table whose name contains "node", "link", … | All feature layers listed, the user chooses |
| Imp 62, 88 | Always L/s, whatever the file held | Units from the file, or project units with a warning |
| Imp 125, 198 | Every layer read as WGS 84 | Layer's EPSG system, transformed; undefined = question, unknown code = error |
| Imp 157, 231 | Links without end-node columns skipped silently | Connected by position |
| Imp 164–175, 201, 238–240 | Invented length, diameter, roughness, 10 kW pumps, PRV setting 40, invert 100 | Measured or project default, reported; a missing setting or curve is requested |
| Imp 243–247 | Bends lost | Kept |
| Imp 275 | Outlet = first node | Nearest node, reported |
| Imp 113 … | Table name not escaped in SQL | Quoted |
| Imp 410, 420, 435 | ISO Z / M types (1001 …) refused | ISO and EWKB Z, M, ZM, both byte orders |
| Imp 421–441 | Only the first part of a multi-geometry | All parts, also nested collections |
| Imp 449 | Memory reserved from an unchecked count | Checked against the bytes left |

### DXF import (`DXFImporter.swift`)

| Swift line | Defect | Rust |
|---|---|---|
| 162 | Latin-1 fallback breaks ğ ş ı İ | Code page 1254, UTF-8, `\U+0130` escapes also in layer names |
| 511–518 | Bad lines skipped in pairs, rest of the file misread | Reader finds its rhythm again; first bad line reported; cut-off file reported |
| 553–567, 703–706 | Bulges ignored; ARC, SPLINE, ELLIPSE, INSERT ignored silently | Read with a chord tolerance; other types counted |
| 356, 411, 434, 488 | `$INSUNITS` ignored; tolerance and lengths in drawing units, feet not converted | Stated unit is proposed; the unit is a required argument |
| – | No coordinate system for pipes (degrees became lengths) | `Placement::Local` or a system; a local drawing in a UTM or TM zone is refused |
| 365–371, 442–448, 313, 750–757 | O(n²) and O(n·m) searches | Spatial hash |
| 374, 451 | Invert and elevation 0 silently, z not read | From z or from height texts, otherwise reported |
| 382, 459 | Closed lines skipped silently | Loop with two nodes |
| – | No T-junctions, duplicates kept | Split at nodes; lines drawn twice dropped and counted |
| 694, 762 | MTEXT chunks in reverse order, formatting codes left in names | Correct order, codes removed |
| 251–256 | Every remaining line layer preselected as pipes | Only recognised names, or the only line layer |
| – | Paper space, meshes, mirrored objects (extrusion), hidden objects and DWG not handled | Handled or counted; DWG and binary DXF named in the error |

## New

- One report for every import: added IDs, skipped features by reason, list of points to check.
- Import into an existing project joins the existing network and does not repeat lines already there.
- CSV tables with units; comma style, or semicolon and decimal comma for Turkish Excel.
- DXF: nested and arrayed blocks, block attributes (ID, cover level, …) for manholes, names and heights from texts.
- GeoPackage: column mapping can be changed; data in other units are converted, also between EPANET and SWMM.
- KML: colour by any exported column with the class limits in the description.
- SWMM: outfalls with several links and conduits running uphill are pointed out.

## Tests

- `cargo test -p uyuflow-core --lib gis`: 48 passed. They include round trips of Net1 (KML into a metric project,
  GeoPackage) and of the SWMM showcase, engine runs of imported networks, big-endian Z multi-geometry, 9,940 pipes
  through KML, GeoPackage and DXF, and 240 randomly damaged files. One longer run with 40,000 damaged files had no panic.
  The damage test found one: column names that are not UTF-8 crashed the database library; they are now skipped.
- `cargo test -p uyuflow-core` together with the main tree's core of 23 December: 172 unit tests and 25 integration
  tests passed (`engines` 7, `inp_epanet` 7, `inp_swmm` 5, `robustness` 6).
- WNTR 1.5.0: scripts for Net1, Net2, Net3, the showcase and a kPa project with a PRV and Turkish IDs ran. Heads
  equal those of our engine within 0.0002 m at all nodes and times.
- GeoPackage (Python `sqlite3`, `pyproj` 3.8): 15 files; integrity and foreign keys, headers, envelopes, extents;
  the written definitions give the same coordinates as EPSG 4326, 3857, 5255, 32636 and 32736.
- KML and GeoJSON: parsed with Python; node positions differ from PROJ by at most 0.6 mm.
- DXF: drawings made with `ezdxf` 1.4.5 as R12, 2000, 2007, 2013 and 2018; plan lengths of arcs, mirrored arcs, bulges,
  ellipses, splines and a scaled, rotated block agree with `ezdxf` within 0.02 m at a chord tolerance of 1 mm.

The Python checks were run by hand and are not part of the test suite.

## Not covered or not verified

- **No file was opened in QGIS, Google Earth, AutoCAD or ArcGIS**; none was available. No GDAL either.
- No drawing or GeoPackage from a real municipality or CAD program was tested, only generated ones.
- GeoPackages have no spatial index (optional in the standard).
- KML and GeoPackage carry geometry and element data, not patterns, curves, controls, storage shapes or transects. An
  import names the elements that need them. Use `.inp` for complete exchange.
- Results are exported for one period. KML time stamps were dropped because EPANET has no calendar date.
- Only the systems of `Crs::from_epsg` are known: WGS 84, UTM, ETRS89 / UTM, TUREF TM27–45, Web Mercator. ED50 and
  national grids are refused with their name.
- ETRS89, TUREF and WGS 84 are treated as equal (below 1 m). UTM lengths are grid lengths, up to 0.04 % short.
- Lengths are plan lengths; slope is not added.
- DXF: symbols on a pump or valve layer do not turn the pipe below into a pump or valve. Objects of add-on programs
  (for example Civil 3D) must be exploded first. Text heights and rotation are not used to judge which element a text belongs to.
- DXF text in code pages other than 1252 and 1254 is read with 1254 and a warning.
- Columns that state a unit in their name (`diameter_mm`) are not mapped automatically.
- WNTR: water quality results were not compared. The Todini index of WNTR does not count tanks as sources.
