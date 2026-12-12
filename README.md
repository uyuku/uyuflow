<div align="center">
  <img src="Resources/icon.png" alt="uyuflow icon" width="128" height="128" />
  <h1>uyuflow</h1>
  <p><strong>Native macOS Desktop App for Water Supply (EPANET 2.3) &amp; Sewer/Drainage (SWMM 5.2.4) Modeling</strong></p>
  <p>
    <img src="https://img.shields.io/badge/platform-macOS%2014%2B%20Apple%20Silicon-0A84FF?style=flat-square" alt="macOS 14+ Apple Silicon" />
    <img src="https://img.shields.io/badge/EPANET-2.3-00B4D8?style=flat-square" alt="EPANET 2.3" />
    <img src="https://img.shields.io/badge/SWMM-5.2.4-2EC4B6?style=flat-square" alt="SWMM 5.2.4" />
    <img src="https://img.shields.io/badge/Swift-6.0-F05138?style=flat-square" alt="Swift 6" />
    <img src="https://img.shields.io/badge/license-MIT-34C759?style=flat-square" alt="MIT License" />
  </p>
</div>

**uyuflow** is a self-contained native macOS application for pressurized water distribution and gravity sewer/stormwater network modeling. Both **OWA-EPANET 2.3** and **OWA-SWMM 5.2.4** are compiled directly into the app in C with zero external runtime dependencies — no terminal, no localhost server, no Wine, and no Python setup required.

<div align="center">
  <img src="Resources/screenshot.jpg" alt="uyuflow screenshot" width="900" />
</div>

> **New to uyuflow?** Read the illustrated **[User Manual (`docs/USER_MANUAL.md`)](docs/USER_MANUAL.md)** with annotated workspace callouts, Auto-Map walkthroughs, QA pipeline diagrams, AutoCAD DXF layer anatomy, and keyboard shortcuts.

---

## Highlights

- **Dual Hydraulic Engines**: Switch seamlessly between **Water Supply (EPANET 2.3)** and **Sewer & Drainage (SWMM 5.2.4)** from `File → New` or automatically when opening `.inp` files.
- **Auto-Build Network from Map Area (`⇧⌘M`, Beta)**: Select any Rectangle, Circle, or Polygon on Apple Maps to extract OpenStreetMap roads and building footprints, populate terrain elevations (Open-Meteo Copernicus DEM or Google Maps Elevation API), and generate a ready-to-simulate EPANET or SWMM network with optional stormwater subcatchments and IDF design storms.
- **Multi-Standard Auto-Design (`⌥⌘D`, Beta)**: Early-stage preliminary design assistant to size EPANET pressurized mains, PRVs, booster pumps, and hilltop tanks or grade SWMM gravity sewers with municipal manhole spacing (`MH-*`, max 50 m under İLBANK), terrain-first routing, depth-capped inverts (≤ 8 m), and real drop manholes under **İLBANK**, **AWWA / Ten States**, **EN 805 / EN 752**, or **WHO** standards.
- **Native Apple Maps Underlays**: Render pipes, conduits, junctions, tanks, pumps, valves, and flow results directly on Apple Maps (Standard, Hybrid, Satellite) with built-in geodetic CRS transforms (WGS 84, UTM 1–60 N/S, ITRF96/TUREF TM, Web Mercator, Local Anchor).
- **AutoCAD DXF R2000 & BOQ Export**: Export layered AutoCAD `.dxf` drawings with UTM coordinate grid frames, title block, scale bar, classified OSM buildings, perpendicular service laterals, hydrants, isolation valves, and Bill of Quantities (BOQ).
- **KML / KMZ & GIS Import/Export**: Import Google Earth `.kml`/`.kmz` placemarks and paths with automatic endpoint snapping and terrain elevation scaling, or export color-coded `.kml`/`.kmz`, GeoJSON, CSV, and WNTR `.py` scripts for both EPANET and SWMM.
- **Engineering Diagnostics & Tracing**:
  - **Network Review (`⇧⌘K`)**: Checks orphan nodes, unsupplied/no-outfall subnetworks, self-loops, duplicate IDs, EPANET Error 220 valve topology, EPS pressure/velocity/headloss compliance, adverse/steep slopes, and SWMM cover/depth rules.
  - **Fire-Flow Compliance Checker**: Evaluates hydrant/junction residual pressures and velocity limits under fire demand scenarios, with one-click bottleneck auto-sizing.
  - **Flow & Topology Tracing**: Upstream, downstream, and connected-zone tracing on both canvases.
  - **Resilience & Pipe Criticality**: Multi-core PDA pipe-break sweep, Todini resilience index, and Water Service Availability (WSA).
- **Charts, Profiles & Reports**: Interactive Time Series, Dijkstra Shortest-Path HGL Profiles, System Flow Balance, Energy Reports, Status Reports (`⌘F` searchable), and universal CSV/PNG/PDF exports powered by **Swift Charts**.
- **Native `.net` & 8-File AI Export**: Open Windows EPANET 2.0/2.2 binary `.net` files directly, or package `.inp`, EPS/peak CSV results, structured compliance JSON (`05_COMPLIANCE_SUMMARY.json`), design log (`06_DESIGN_LOG.md`), BOQ, and diagnostics into an AI-ready `.zip` bundle. See [User Manual](docs/USER_MANUAL.md) for full workflows.

---

## Project Status: Tested vs. Beta

`uyuflow` is under active development. Core simulation, file I/O, GIS/CAD export, and diagnostics are backed by a **328-check automated regression suite** (`EPANETSelfTest`), while automated design and map-generation workflows are currently **Beta** and meant as an early-stage engineering starting point.

| Area | Status | What Is Tested / Current Limitations |
|---|---|---|
| **EPANET 2.3 & SWMM 5.2.4 Simulation Engines** | Tested | Verified against `Net1`–`Net4`, Windows `.net` binaries, `.inp` round-trips, `cwd='/'` Finder launches, and DYNWAVE/EPS runs (328/328 checks passing). |
| **Network Review, Tracing, Fire-Flow & PDA Resilience** | Tested | Topology checks, EPANET Error 220 & EPS compliance, SWMM slope/cover/depth & warning cross-checks, Dijkstra HGL profiles, and pipe criticality sweeps. |
| **GIS / CAD / AI Export (DXF, KML/KMZ, GeoJSON, `.zip`)** | Tested | Validated PKZIP integrity, 8-file EPANET & SWMM AI bundles with design-log consistency checks, DXF R2000 layers, and CRS transforms. |
| **Post-Design Elevation Guards (`Get Altitudes`)** | Tested | Blocks silent overwrites after Auto-Design on both SWMM (protects graded inverts & inserted `MH-*`) and EPANET (protects reservoir HGL, elevated tanks & PRV/booster vaults). |
| **EPANET Water Auto-Design (`⌥⌘D`)** | **Beta** | **Early-stage starting point.** Covers US/SI unit-safe sizing, PRV cut-sets, booster pumps with suction checks, hilltop tanks, and idempotent re-runs. Still requires engineer review for custom pump curves, pressure-zone boundaries, water age/turnover, and fire-flow contingencies. |
| **SWMM Sewer Auto-Design (`⌥⌘D`)** | **Beta** | **Early-stage starting point.** Covers terrain-first routing, monotone ground fitting, `MH-*` spacing, depth-capped grading, and drop manholes. Explicitly flags infeasible depth-cap reaches, raw-terrain basins, and ground-fit deviations for engineer review rather than hiding them. |
| **Auto-Map OSM Extraction & DEM Altitudes (`⇧⌘M`)** | **Beta** | Depends on public OSM road/building completeness and DEM resolution (free Open-Meteo GLO-90 is ~90 m / whole-metre; Google Maps Elevation API is optional via your own key). DEM altitudes are suitable for preliminary layout, not final survey-grade sewer slopes. |
| **BOQ Unit-Cost Estimates** | **Beta** | Uses indicative default USD unit-cost curves for relative design comparison only; substitute local project unit rates before budgeting. |

> **Engineering Notice:** Auto-Design and AI Export are preliminary design and diagnostic assistants — not a substitute for a licensed engineer. Always verify survey elevations, peaking factors, local municipal standards, hydraulic results, and constructability before permitting or construction.

---

## Install (Pre-Built Release)

1. Download **`uyuflow.dmg`** from [Releases](../../releases).
2. Open the `.dmg` and drag **`uyuflow.app`** into **Applications**.
3. If macOS Gatekeeper warns on first launch (ad-hoc signed), right-click **`uyuflow.app`** → **Open** (or run `xattr -cr /Applications/uyuflow.app`).

---

## Build from Source

Requires macOS 14+ with Command Line Tools (`Swift 6+`). Full Xcode is not required.

```bash
# Run the 328-check verification suite (EPANET 2.3, SWMM 5.2.4, .net, CRS, KML/KMZ, OSM, DXF, Auto-Design, Fire-Flow, AI Export)
swift run -c release EPANETSelfTest

# Build and install /Applications/uyuflow.app (and dist/uyuflow.app)
./Scripts/build_app.sh

# Package installer image at dist/uyuflow.dmg
./Scripts/build_dmg.sh
```

---

## Licenses & Upstream Engines

- **uyuflow** (`Sources/EPANETCore`, `Sources/EPANETMac`): MIT License — Necdet Omer BARUT.
- **OWA-EPANET 2.3** (`Sources/CEPANET`): MIT License — Open Water Analytics (`OpenWaterAnalytics/EPANET`).
- **OWA-SWMM 5.2.4** (`Sources/CSWMM`): Public Domain / CC0 — U.S. EPA & Open Water Analytics (`OpenWaterAnalytics/Stormwater-Management-Model`).
