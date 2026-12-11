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
- **Auto-Build Network from Map Area (`⇧⌘M`)**: Select any Rectangle, Circle, or Polygon on Apple Maps to extract OpenStreetMap roads and building footprints, populate Copernicus 90m DEM elevations, and generate a ready-to-simulate EPANET or SWMM network.
- **Native Apple Maps Underlays**: Render pipes, conduits, junctions, tanks, pumps, valves, and flow results directly on Apple Maps (Standard, Hybrid, Satellite) with built-in geodetic CRS transforms (WGS 84, UTM 1–60 N/S, ITRF96/TUREF TM, Web Mercator, Local Anchor).
- **AutoCAD DXF R2000 & BOQ Export**: Export layered AutoCAD `.dxf` drawings with UTM coordinate grid frames, title block, scale bar, classified OSM buildings, perpendicular service laterals, hydrants, isolation valves, and Bill of Quantities (BOQ).
- **KML / KMZ & GIS Import/Export**: Import Google Earth `.kml`/`.kmz` placemarks and paths with automatic endpoint snapping and terrain elevation scaling, or export color-coded `.kml`/`.kmz`, GeoJSON, CSV, and WNTR `.py` scripts for both EPANET and SWMM.
- **Engineering Diagnostics & Tracing**:
  - **Network Review (`⇧⌘K`)**: Checks orphan nodes, unsupplied or no-outfall subnetworks, self-loops, parallel links, crossing links, adverse slopes, and SWMM minimum slope/cover rules.
  - **Fire-Flow Compliance Checker**: Evaluates hydrant/junction residual pressures and velocity limits under fire demand scenarios.
  - **Flow & Topology Tracing**: Upstream, downstream, and connected-zone tracing on both canvases.
  - **Resilience & Pipe Criticality**: Multi-core PDA pipe-break sweep, Todini resilience index, and Water Service Availability (WSA).
- **Charts, Profiles & Reports**: Interactive Time Series, Dijkstra Shortest-Path HGL Profiles, System Flow Balance, Energy Reports, Status Reports (`⌘F` searchable), and universal CSV/PNG/PDF exports powered by **Swift Charts**.

---

## Install (Pre-Built Release)

1. Download **`uyuflow.dmg`** from [Releases](../../releases).
2. Open the `.dmg` and drag **`uyuflow.app`** into **Applications**.
3. If macOS Gatekeeper warns on first launch (ad-hoc signed), right-click **`uyuflow.app`** → **Open** (or run `xattr -cr /Applications/uyuflow.app`).

---

## Build from Source

Requires macOS 14+ with Command Line Tools (`Swift 6+`). Full Xcode is not required.

```bash
# Run the 162-check verification suite (EPANET 2.3, SWMM 5.2.4, CRS, KML/KMZ, OSM, DXF, Fire-Flow)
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
