# Terrain elevations and street networks

Rust: `crates/uyuflow-core/src/geo/` — `elevation`, `elevation_service`, `elevation_cache`, `elevation_csv`,
`elevation_update`, `dem`, `http`, `map_settings`, `osm`, `osm_graph`, `osm_build`, `grid` (internal).
Swift: `Sources/EPANETCore/Geo/` — EH = `ElevationHardening.swift`, ES = `ElevationService.swift`,
OSM = `OSMNetworkBuilder.swift`, MAP = `MapAPISettings.swift`.

## Defects in the Swift version

### Elevations

| Swift | Defect | Rust |
|---|---|---|
| EH 505 | 0 m from Open-Meteo is rejected as "no data"; coastal towns cannot be loaded | Offered, marked "0 m can also mean open water", written only when ticked |
| EH 508-516 | Google is described with a 10 m resolution, "EGM96/WGS84" and bare earth; the service states none of these | Resolution taken from the answer, height reference and surface kind stay unknown |
| EH 227-239 | Pump stations recognised by "PUMP", "LIFT", "BOOST" in IDs and descriptions | Only by pumps and valves actually connected |
| EH 217-223 | Every node searches all pumps and valves (n·m) | One set built once |
| EH 431-432 | A model without any derived data is reported as "recomputed" | Status "not applicable" stays what it is |
| EH 600 | Cache only in memory; Google results are cached like all others | Disk cache for Open-Meteo; Google answers are never written to disk (terms of use) |
| ES 124-133 | A short answer is assigned to the nodes by position although nobody knows which point is missing | Whole request is repeated, then reported as failed; Google answers are matched by coordinate |
| ES 305, 329, 367 | "Auto" silently replaces Google by Open-Meteo and mixes two height references | No automatic mode; the chosen source is used or an error is shown |
| ES 171-200 | `Retry-After` ignored; without a connection every request is tried again in full | `Retry-After` honoured; a lost connection stops the download and keeps what arrived |
| ES 413, 555, 717 | Two nodes with the same ID stop the program (`uniqueKeysWithValues`) | Tolerated |
| ES 1010-1011, 1242-1250 | "Designed" guessed from offsets, `PRV-`, `PMP-BOOST-`, `T-HILL-` prefixes and "auto-placed" | Only from the recorded origin and status |
| ES 1026 | Interpolated manholes guessed from the prefix `MH-`, which the street importer uses for ordinary ones | Only nodes recorded as derived with exactly two pipes |
| ES 772, 934, 1130 | Design is marked stale even when no value changed | Only when a value really changed and derived data exists |
| ES 411, 553 | Rounded to 1 cm (0.1 % slope over 10 m) | 1 mm |
| MAP 71-91 | Keys stored as plain text in the user defaults by the core | Plain settings struct, masked in debug output; storing is the application's decision |

### Street networks

| Swift | Defect | Rust |
|---|---|---|
| OSM 876-920 | OSM node numbers discarded; all vertices within 6 m are merged, so bridges and close parallel streets become intersections | Only shared OSM nodes connect; road *ends* are snapped (3 m) and never across bridge levels |
| OSM 914-915 | Vertices outside the area are dropped: a road that leaves and returns is closed by a straight false pipe; with fewer than two inside, the whole road is used | Exact cut at the border |
| OSM 959-968 | The second street between the same two intersections is dropped | Kept unless both follow the same line |
| OSM 1000-1020 | Largest part chosen by node count; the rest is called "stub nodes", whatever its size | By street length, with the omitted length |
| OSM 384-393 | A custom server silently falls back to the public ones | Custom server is used alone |
| OSM 439-505 | `remark` ("timed out", "out of memory") ignored: half a city looks complete | Error, next server |
| OSM 460 | Multipolygon buildings ignored | Read, with courtyards |
| OSM 330 | Fixed limit of 4 km² | Option, default 25 km² |
| OSM 395-436 | No second attempt, `Retry-After` ignored | Two attempts per server, wait honoured |
| OSM 47 | UTM zone without the exceptions for Norway and Svalbard | `Crs::utm_for` |
| OSM 545, 579 | Elevation errors swallowed (`try?`) | Separate step with its own errors and failures |
| OSM 556 | "Copernicus DEM" noted even when Google was used | Source recorded per node |
| OSM 518, 781 | Elevation 100 m, or 100 m + 0.5 m per street section from the outfall, when none is known | No elevation, no provenance, and a note |
| OSM 675-681, 782 | 0.25 L/s per node or 0.15 L/s inflow invented when there is no demand | Zero with a note; demand only from entered totals, population or floor-area rates |
| OSM 552, 698 | Reservoir at highest ground + 65 or 75 m | Highest ground + minimum pressure of the design basis, called a placeholder |
| OSM 696, 1202-1207 | Feed ≥ 250 mm; 300/250/200 mm by road class | One starting diameter (design minimum or entered); sizing is left to Auto-Design |
| OSM 160-166 | Demand factors 1.1-2.5 per building use without a source | All 1, outbuildings 0; the user can enter others |
| OSM 184-216 | Use guessed from parts of names: "lise" also matches "Kilise" | Exact OSM tags only |
| OSM 472 | Missing storey counts silently taken as 2 | Option, and the number of affected buildings is reported |
| OSM 1041, 1039 | At least 0.01 L/s and 25 m² per building | Actual values |
| OSM 1046-1050, 1291-1296 | Every building searches all nodes | Spatial index |
| OSM 806 | Conduits at least 5 m long | True length |
| OSM 1113-1200 | Directions minimise the climb first: a detour of kilometres avoids centimetres. Each step searches all nodes (n²). Missing ground counts as 0 m | Shortest extra trench depth at minimum slope, with a heap; result says whether elevations were complete |
| OSM 1220-1262 | Storm invented in the code, scaled by invented factors and named "IDF-10YR" | The existing example storm, called that in a note; **Network > Design storm** builds one from entered statistics (`swmm/storm.rs`) |
| OSM 1300-1325 | Catchments: at least 1200 m² or paved/0.62, paved share forced to 25-90 %, drawn as overlapping squares of another size | Cells nearest to each manhole, clipped to the area and reach; paved share from roofs and streets |
| OSM 403 | User agent names a fixed old version | `uyuflow/<version>`, nothing personal |

## New

- Elevations from local GeoTIFF files: tiled or striped, integers and floats (tested: int16, uint16, int32, f32, f64), no-data, scale and
  offset, feet, area and point rasters, rotated rasters. Only the blocks that are needed are decoded (128 MB at most in memory).
- Elevations from survey tables by ID or position, with decimal commas, Turkish headers, units in the header, nearest point
  or inverse distance within a stated distance.
- Preview shows for every row why it is protected; consent per node or per reason.
- Constant offset to surveyed nodes (another height reference), node spacing against grid size, outliers against the
  plane through the neighbours.
- Interpolated manholes follow their neighbours along the pipe length.
- Download, graph, elevations and model are separate steps that can be shown and cancelled.
- Dead ends that stop just short of a street are connected; turning circles and stubs are removed; greatest pipe length or
  manhole spacing; note about streets mapped as two carriageways.
- Demand of a building is divided between both ends of its street by its position.

## Tests

`cargo test -p uyuflow-core` on 2026-12-23 (Windows 11, private copy): 95 unit tests and 7 engine tests passed, none failed.
Of these, 66 belong to this part:

| Module | Tests | What they compare with |
|---|---|---|
| `dem` | 7 | Plane z = 100 + column + 10·row in int16, uint16, int32, f32, f64; gaps, feet, tiles, damaged files |
| `elevation_csv`, `elevation_cache`, `elevation` | 7 | Hand-computed inverse distance (16.0 m), decimal commas, restart from a damaged cache |
| `elevation_service`, `http` | 14 | Synthetic answers; key never in an error; local TCP server; lost connection; cancel |
| `elevation_update` | 8 | Consent rules, feet, interpolation along 30+30+60 m, 36.50 m datum offset, two planted outliers, 20,000 nodes |
| `osm`, `map_settings` | 10 | Synthetic Overpass answers, time-out remark, cut-off answer, second server |
| `osm_graph`, `grid` | 11 | Hand-drawn crossings, bridges, borders, loops; brute-force search; 75 x 75 street grid |
| `osm_build` | 9 | Demand split 2.25/2.75 L/s, catchments = 36.00 ha, valley, ridge; EPANET and SWMM runs; 5,621 nodes |

The 5,621-node network with catchments must build in under 5 s and the graph in under 10 s; both limits are checked by the tests.

One manual run against the real services (1.1 km² in the centre of Eskişehir, not part of the test suite): 239 roads and
611 buildings from overpass-api.de in 1.0 s, 360 nodes, 513 sections, 31.6 km; 360 elevations between 788 and 800 m from
Open-Meteo; the EPANET run and the SWMM run (flow continuity error -0.002 %) finished without an error.

## Not covered

- Google Elevation was tested only against recorded answers: no key was available.
- HTTPS uses the built-in root certificates. A company proxy with its own certificate will be refused.
- A running request cannot be interrupted; cancelling takes effect between requests and between attempts
  (at most 20 s for elevations and the server time limit + 30 s for streets).
- GeoTIFF: no JPEG, ZSTD or LERC compression, no world files, no rasters with several bands. Coordinate systems not known to
  `Crs::from_epsg` (among them EPSG:4258 and user-defined ones) need the user's choice. No file from a real provider was
  tested, only files written by the test encoder.
- Height references are recorded and compared with surveyed nodes, but not converted (no geoid model).
- Two carriageways of one street are reported, not merged.
- Areas across the 180° meridian are refused.
- Lengths are grid lengths of the UTM/TM system (up to 0.04 % shorter or 0.1 % longer than on the ground) and ignore the slope.
- The outlier limits (6 standard deviations, at least 3 m) and the snapping, stub and loop distances are screening defaults of
  this program, not values from a standard.
- The import creates a new model; adding streets to an existing network is not offered.
