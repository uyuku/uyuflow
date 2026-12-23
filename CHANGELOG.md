# Changelog

## 3.0.1 – macOS & UI interaction fixes

- Prevented modal dialogs from being accidentally dragged off-screen when interacting with maps, tabs, or form controls (`movable(false)` + clamped `fixed_pos`/`fixed_size`).
- Fixed right-edge text clipping in `message()` alert boxes, `property()` rows, `choice()` dropdowns, and `Auto-Map` / `Lift Station` side panels.
- Added a translucent modal backdrop scrim behind centered dialogs so background clicks/scrolls do not leak through to the canvas.
- Replaced hardcoded `Ctrl+` shortcut labels (`Ctrl+3`, `Ctrl+Z`, `Ctrl+V`) with `⌘` on macOS.
- Added quick-access toolbar buttons (`Basemap`, `Auto-Map`, `Altitudes`, `Auto-Design`, `Fire Flow`) on wide windows (`>= 980 px`).

## 3.0.0 – one Rust application for Windows, macOS and Linux

The macOS application written in Swift is replaced by this one. The Swift sources were used as a
reference only and are unchanged. The simulation engines are the same C sources as before (EPANET
2.3.6, SWMM 5.2.4 with the 2D surface extension); they are compiled, not rewritten.

Projects saved by the Swift application open here. The files stay ordinary `.inp` files that EPANET
and SWMM read.

### New

- **Interface** in egui, drawn by the graphics card through wgpu, with the OpenBridge palettes
  Day, Bright, Dusk and Night. It scales from 100 % to 200 % and works from 900 × 600 upwards.
- **One bar at the top** for menus, actions and the window buttons. On macOS the menus are in the menu bar of the
  system.
- **SWMM and EPANET in one window** with the same tools: undo of every step, tables, profiles, tracing,
  review, exports.
- **EPANET Auto-Design** with catalogue pipes, custom pump curves, pressure zones, water age and fire
  flow, shown as a comparison before anything changes.
- **SWMM Auto-Design** with routing along the terrain, drop manholes, a check of the hydraulic grade line
  by simulation, and a direct way into the lift station designer where gravity is not enough.
- **Generate from map**: streets and buildings from OpenStreetMap, elevations from Open-Meteo, Google, a
  GeoTIFF or survey points.
- **Properties and editors** for all element types of both engines: every field of the file that has a meaning for the
  element, with unit, limits and the reason when a value is refused. Curves, patterns, time series, controls and
  options are checked while typing and applied as one step.
- **Design storm** from the rainfall statistics of a station, by table or formula. None is suggested.
- **Overview map** in a corner of the map.
- **Contours**, charts with measured data, pump curves with the curve of the network, tables with search by value, and
  profiles of several paths with tracks.
- **Bill of quantities** with unit prices entered per project. Nothing is priced without a price.
- **Design basis** that names the source of every limit. A limit without a verified source is
  labelled so and is asked for; values set by the engineer are saved in the project and exported.
- **Fire flow, pressure-driven supply, pipe breaks, shut-off plans and resilience indices.**
- **Import** of DXF, KML, KMZ, GeoPackage and EPANET `.net`; **export** to DXF, KML, KMZ, GeoJSON,
  GeoPackage, CSV, WNTR and the AI package; maps and charts as PNG or SVG.
- **Backdrop pictures** with world files, saved with the project.
- **Recovery copies** of unsaved work after a crash.

### Fixed

The complete lists, with the place in the Swift source, are in [docs/audit](docs/audit). The defects that
changed results or lost data:

**Reading and writing projects**
- Malformed numbers became 0 or a default. They are reported with line number and the text is kept.
- Unknown valve, source and mixing types were replaced by others (PRV, CONCEN, MIXED).
- Every SWMM project was saved with Horton infiltration and with ponding allowed.
- Lost on saving: SWMM dividers, outlets, `[LOSSES]`, tabular storage, tidal outfalls, many cross-section
  shapes, inflow patterns, dates of time series, unknown options; EPANET PCV valves, `BACKFLOW ALLOWED`,
  pressures of the PDA model, ID ranges in `[STATUS]`, `[QUALITY]` and `[REACTIONS]`.
- Remarks in EPANET controls and rules.
- `LINK_OFFSETS ELEVATION` was read as depth, which put conduits hundreds of metres above the ground.
- Renaming or deleting an element changed controls of another element with the same ID.

**Editing**
- Patterns and curves were rounded to three or four digits each time they were opened and saved.
- A new pattern or curve could replace an existing one.
- Group edit of SWMM changed all elements, not the selected ones.
- Options were changed directly, without undo or cancel. Controls were not checked at all.

**Simulation**
- Files and folders with Turkish or other non-ASCII letters could not be simulated on Windows.
- Pump energy was read one time step late; price patterns and prices per pump were ignored.
- SWMM results were shown one report step too early. A run without results showed invented zeros.
- Subcatchments without an outlet were connected to a node without telling anyone.

**Design and checks**
- Limits named standards without a clause. Only clauses that were read in the source are named now.
- Costs came from fixed US dollar curves, whatever the project's currency.
- Trenches had a fixed depth and manholes were not priced. Box culverts are now dug to their width.
- Every valve beside a tank was reported as "Error 220". The solver's own rules are used now.
- One review "fix" added artificial `BLEED` pipes to hide a warning. It is gone.
- Fire flow was multiplied by the demand pattern of the node.
- The static lift of lift stations ignored the water level in the wet well.

**Maps and exchange**
- A drawing without a coordinate system was placed in UTM zone 36N or at Ankara. The system is asked for.
- Streets on bridges were connected with the streets below them.
- An interrupted OpenStreetMap download was used as if it were complete.
- Elevations of 0 m at the coast were rejected.
- KML files contained time stamps of an invented date.

### Removed

- Artificial `BLEED` pipes, automatic change between elevation services, cost curves without a source.
