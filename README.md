<div align="center">
  <img src="Resources/icon.png" alt="uyuflow icon" width="128" height="128" />
  <h1>uyuflow</h1>
  <p><strong>Native macOS Desktop App for Water Supply (EPANET 2.3) &amp; Sewer / Stormwater (SWMM 5.2.4) Modeling</strong></p>
  <p>
    <img src="https://img.shields.io/badge/platform-macOS%2014%2B%20Apple%20Silicon-0A84FF?style=flat-square" alt="macOS 14+ Apple Silicon" />
    <img src="https://img.shields.io/badge/EPANET-2.3-00B4D8?style=flat-square" alt="EPANET 2.3" />
    <img src="https://img.shields.io/badge/SWMM-5.2.4-2EC4B6?style=flat-square" alt="SWMM 5.2.4" />
    <img src="https://img.shields.io/badge/Swift-6.0-F05138?style=flat-square" alt="Swift 6" />
    <img src="https://img.shields.io/badge/self--tests-605%20passing-34C759?style=flat-square" alt="605 Self-Tests Passing" />
    <img src="https://img.shields.io/badge/license-MIT-5856D6?style=flat-square" alt="MIT License" />
  </p>
  <p>
    <a href="#visual-tour">Visual Tour</a> •
    <a href="#capabilities">Capabilities</a> •
    <a href="#architecture">Architecture</a> •
    <a href="#project-status-tested-vs-beta">Tested vs. Beta</a> •
    <a href="#install">Install</a> •
    <a href="#build-from-source">Build</a> •
    <a href="docs/USER_MANUAL.md">User Manual</a>
  </p>
</div>

**uyuflow** is a self-contained native macOS desktop application for pressurized water distribution and gravity sewer / stormwater network modeling. Both **OWA-EPANET 2.3** and **OWA-SWMM 5.2.4** are compiled directly into the app in C with zero external runtime dependencies — no terminal, no localhost server, no Wine, and no Python environment required.

<div align="center">
  <a href="Resources/screenshot.jpg">
    <img src="Resources/screenshot.jpg" alt="uyuflow main workspace on macOS" width="920" />
  </a>
  <br />
  <sub><em>Dual-engine native macOS workspace with live hydraulic color ramps, Apple Maps underlays, property inspector, and Swift Charts reporting.</em></sub>
</div>

> [!TIP]
> **New to uyuflow?** Read the illustrated **[User Manual (`docs/USER_MANUAL.md`)](docs/USER_MANUAL.md)**, or launch the app and open **`uyuflow_EPANET_Showcase.inp`** / **`uyuflow_SWMM_Showcase.inp`** from `File → Open Sample Network` to explore full-feature pressurized water and 1D/2D sewer models immediately.

---

## Visual Tour

Click any diagram to open it full-size.

<table>
  <tr>
    <td width="50%" valign="top">
      <a href="docs/images/01_workspace_annotated.png">
        <img src="docs/images/01_workspace_annotated.png" alt="Annotated uyuflow workspace" width="100%" />
      </a>
      <br />
      <strong>1. Annotated Dual-Mode Workspace</strong><br />
      <sub>60 FPS Schematic CAD canvas &amp; 120 FPS native Apple Maps underlay, multi-node group drag, dynamic 5-band legends, simulation clock, and live Inspector with material presets.</sub>
    </td>
    <td width="50%" valign="top">
      <a href="docs/images/02_automap_workflow.png">
        <img src="docs/images/02_automap_workflow.png" alt="Auto-Build Network from Apple Maps workflow" width="100%" />
      </a>
      <br />
      <strong>2. Auto-Map from Apple Maps (<code>⇧⌘M</code>, Beta)</strong><br />
      <sub>Select any rectangle, circle, or polygon to extract OSM streets &amp; classified buildings, fetch DEM terrain elevations, and generate a ready-to-simulate EPANET or SWMM model.</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <a href="docs/images/03_engineering_qa_pipeline.png">
        <img src="docs/images/03_engineering_qa_pipeline.png" alt="Municipal QA and Hydraulic Analysis Pipeline" width="100%" />
      </a>
      <br />
      <strong>3. Municipal QA &amp; Analysis Pipeline (<code>⇧⌘K</code>)</strong><br />
      <sub>Pre-simulation Network Review, embedded C solver execution, Fire-Flow compliance &amp; bottleneck auto-sizing, multi-core PDA pipe criticality, and upstream/downstream tracing.</sub>
    </td>
    <td width="50%" valign="top">
      <a href="docs/images/04_dxf_cad_layers.png">
        <img src="docs/images/04_dxf_cad_layers.png" alt="AutoCAD DXF R2000 21-layer anatomy" width="100%" />
      </a>
      <br />
      <strong>4. AutoCAD DXF R2000 &amp; BOQ Export (<code>⇧⌘D</code>)</strong><br />
      <sub>True-meter 1:1 <code>AC1015</code> CAD drawings with 21 municipal layers: UTM grid, title block, scale bar, service laterals, fire hydrants, N-1 isolation valves, and tender-ready BOQ CSV.</sub>
    </td>
  </tr>
</table>

---

## Capabilities

| Domain | Key Features |
|---|---|
| **Dual Hydraulic Engines** | Embedded **OWA-EPANET 2.3** (DDA &amp; PDA, EPS, water quality, friction factor / reaction rate / age tables) and **OWA-SWMM 5.2.4** (Dynamic &amp; Kinematic Wave, subcatchments, pollutants, orifices, weirs, pumps, storage, **OpenSWMM 2D surface flood mesh**). Auto-detects engine when opening `.inp` or Windows EPANET `.net` binaries. |
| **Maps, CRS &amp; Editing** | Native **Apple Maps** underlays (`Standard`, `Hybrid`, `Satellite`) with built-in geodetic transforms (**WGS 84**, **UTM 1–60 N/S**, **ITRF96 / TUREF TM**, **Web Mercator**, **Local Anchor**). Multi-node region selection &amp; synchronized group drag, vertex editing, and one-click link reversal. |
| **Elevation Hardening** | Data-driven element-semantics table protects non-ground elevations (reservoir head, tanks, pump/valve end nodes, SWMM inverts/outfalls). Per-value provenance (`manual`, `imported`, `fetched`, `derived`, `designed`, `unknown`), interactive diff/preview/undo sheet on `Get Altitudes`, per-source no-data sentinel filtering, and DEM spacing warnings. |
| **SWMM Lift Station Decision Support** | Offers an explicit, engineer-confirmed **Lift Station** option beside *raise depth cap*, *reroute*, and *accept deep trench* for basins and infeasible reaches on both Schematic and Apple Maps. Zero-prefill T2 input form with optional selectable material &amp; 7-point manufacturer `PUMP3` curve catalogs, sourced standard-rule audit (`nil` / `"no source"` surfaces as explicit questions), engineer-only cost comparison, and confirmed generation of Storage + `PUMP` + `FORCE_MAIN`. |
| **Engineering Diagnostics &amp; Auto-Design** | **Network Review (`⇧⌘K`)**, **Fire-Flow Checker** with one-click bottleneck sizing, **PDA Pipe Criticality &amp; Todini Resilience**, **Isolated-Sector Classifier** &amp; closed-valve bleed quick-fix, and **Multi-Standard Auto-Design (`⌥⌘D`, Beta)** supporting **İLBANK**, **AWWA / Ten States**, **EN 805 / EN 752**, and **WHO**. |
| **Charts, Profiles &amp; Exports** | **Swift Charts** Time Series, Dijkstra Shortest-Path HGL Profiles, **SWMM Multi-Track Profiles**, System Flow Balance, Energy Reports, searchable Status Reports (`⌘F`), **AutoCAD DXF R2000 + BOQ**, **GeoPackage (`.gpkg`)**, **KML / KMZ**, **GeoJSON**, **WNTR `.py`**, and **8-File AI Export `.zip`** bundles. |

---

## Architecture

```mermaid
flowchart LR
    IN["Inputs &amp; Maps<br/>EPANET .inp / .net • SWMM .inp<br/>KML / KMZ • GeoPackage .gpkg<br/>Apple Maps + OSM + DEM"]
    GUARD["Elevation &amp; Provenance Guard<br/>Element Semantics • Diff Preview<br/>Legacy Unknown-Origin Protection"]
    ENG["Embedded C Hydraulic Engines<br/>OWA-EPANET 2.3 (DDA / PDA / WQ)<br/>OWA-SWMM 5.2.4 + 2D Flood Mesh"]
    QA["Diagnostics &amp; Decision Support<br/>Network Review • Fire-Flow • Tracing<br/>PDA Criticality • Lift Stations • Auto-Design"]
    OUT["Visuals &amp; Deliverables<br/>Apple Maps &amp; Schematic • Swift Charts<br/>DXF R2000 + BOQ • GIS • 8-File AI .zip"]

    IN --> GUARD --> ENG --> QA --> OUT
```

---

## Project Status: Tested vs. Beta

Core simulation, file I/O, elevation safety, lift-station hydraulics, GIS/CAD export, and diagnostics are backed by a **605-check** automated regression suite (`EPANETSelfTest`), while automated layout/design generators remain **Beta** preliminary engineering aids.

| Area | Status | What Is Verified / Current Limitations |
|---|---|---|
| **EPANET 2.3 &amp; SWMM 5.2.4 Simulation Engines** | **Tested** | Verified across `Net1`–`Net4`, Windows `.net` binaries, Showcase models, `.inp` round-trips, `cwd='/'` Finder launches, and `DYNWAVE` / `EPS` / 2D surface mesh runs (`605/605` checks passing). |
| **Elevation Subsystem Hardening (`Get Altitudes`)** | **Tested** | Element-semantics table, per-value provenance, diff/preview/undo, legacy unknown-origin protection, pump/valve end-node protection, per-source sentinel filtering, and DEM resolution warnings. |
| **SWMM Optional Lift Station Support** | **Tested** | Verified on hand-computed operating-point intersection, 7-point manufacturer `PUMP3` curve ordering, Showcase &amp; 120-node SWMM networks (0 warnings), sourced standard-rule audit, and engineer-only unit-cost comparison. Never auto-applied without confirmation. |
| **Network Review, Tracing, Fire-Flow &amp; PDA Resilience** | **Tested** | Topology &amp; Error 220 checks, isolated-sector bleed quick-fix, SWMM slope/cover/depth &amp; warning cross-checks, Dijkstra HGL &amp; multi-track profiles, and N-1 pipe criticality sweeps. |
| **GIS / CAD / AI Export (DXF, `.gpkg`, KML/KMZ, `.zip`)** | **Tested** | Validated PKZIP integrity, 8-file EPANET &amp; SWMM AI bundles, 21-layer DXF R2000 drawings, GeoPackage import/export, and geodetic CRS transforms. |
| **EPANET Water Auto-Design (`⌥⌘D`)** | **Beta** | Preliminary sizing for mains, PRVs, booster pumps, and hilltop tanks (US/SI unit-safe, idempotent). Requires engineer review for custom pump curves, pressure zones, water age, and fire contingencies. |
| **SWMM Sewer Auto-Design (`⌥⌘D`)** | **Beta** | Terrain-first routing, monotone ground fitting, `MH-*` spacing, depth-capped grading, and drop manholes. Explicitly surfaces infeasible reaches, raw-terrain basins, and ground-fit deviations for engineer review. |
| **Auto-Map OSM Extraction &amp; DEM Altitudes (`⇧⌘M`)** | **Beta** | Depends on public OSM completeness and DEM resolution (free Open-Meteo GLO-90 is ~90 m; optional Google Maps Elevation API via your own key). Suitable for preliminary layout, not final survey-grade sewer slopes. |
| **BOQ Unit-Cost Estimates** | **Beta** | Uses indicative default USD unit-cost curves for relative design comparison only; substitute local project unit rates before budgeting. |

> [!CAUTION]
> **Engineering Notice:** Auto-Design, Auto-Map, and AI Export are preliminary design and diagnostic assistants — not a substitute for a licensed engineer. Always verify survey elevations, peaking factors, local municipal standards, hydraulic results, and constructability before permitting or construction.

---

## Install

1. Download **`uyuflow.dmg`** from [Releases](../../releases).
2. Open the `.dmg` and drag **`uyuflow.app`** into **Applications**.
3. If macOS Gatekeeper warns on first launch (ad-hoc signed), right-click **`uyuflow.app`** → **Open**, or run:
   ```sh
   xattr -cr /Applications/uyuflow.app
   ```

<details>
<summary><strong>Quick Keyboard Shortcuts</strong></summary>

| Shortcut | Action |
|---|---|
| `⌘N` / `⌘O` / `⌘S` | New Project (EPANET / SWMM) / Open `.inp` or `.net` / Save |
| `⌘R` | Run Hydraulic Simulation |
| `⇧⌘K` | Network Review &amp; Pre-Simulation Diagnostics |
| `⇧⌘M` | Auto-Build Network from Apple Maps (OSM + DEM) |
| `⌥⌘D` | Multi-Standard Auto-Design Assistant |
| `⇧⌘D` | Export AutoCAD DXF R2000 &amp; BOQ |
| `⌘F` | Find Node/Link or Search Status Report |
| `⌘+` / `⌘-` / `⌘0` | Zoom In / Zoom Out / Fit Full Extent |

</details>

---

## Build from Source

Requires macOS 14+ with Command Line Tools (`Swift 6+`). Full Xcode is not required.

```bash
# Run the 605-check verification suite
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
- **OWA-SWMM 5.2.4** (`Sources/CSWMM`): Public Domain / CC0 — U.S. EPA &amp; Open Water Analytics (`OpenWaterAnalytics/Stormwater-Management-Model`).
