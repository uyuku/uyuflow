<p align="center">
  <img src="Resources/icon.png" width="128" height="128" alt="uyuflow — Native macOS EPANET 2.3 and SWMM 5.2.4 desktop app.">
</p>

# Open-source native macOS desktop app for EPANET 2.3 and SWMM 5.2.4

**uyuflow is a free, self-contained hydraulic modeling app for macOS.** Model pressurized water distribution networks and gravity sewer or stormwater systems in one native window. Both **OWA-EPANET 2.3** and **OWA-SWMM 5.2.4** are compiled directly into the app in C — no Wine, no virtual machine, no Python environment, and no localhost server.

**[Download uyuflow](#download)** · [Quick start](#quick-start) · [Compare with EPA EPANET &amp; SWMM](#uyuflow-vs-epa-epanet-and-swmm) · [Inside uyuflow](#inside-uyuflow) · [How verified is it?](#how-verified-is-it) · [FAQ](#frequently-asked-questions)

[User Manual](docs/USER_MANUAL.md) · [Releases](../../releases) · [Report an issue](../../issues) · [Build from source](#build-from-source) · [License](LICENSE)

<p align="center">
  <a href="Resources/screenshot.jpg"><img src="Resources/screenshot.jpg" width="840" alt="uyuflow running a 49-period EPANET 2.3 fire-flow simulation on a 101-junction municipal water network with live pressure and velocity legends and inspector results."></a>
</p>

**A 101-junction municipal water network running a 49-period Extended Period Simulation in EPANET 2.3.** Pressure and velocity legends update live as you scrub through time, and clicking any node shows its computed demand, total head, and pressure in the inspector.

<p align="center">
  <a href="../../releases"><img alt="macOS 14+ Apple Silicon" src="https://img.shields.io/badge/platform-macOS%2014%2B%20Apple%20Silicon-0A84FF?style=flat-square"></a>
  <img alt="EPANET 2.3" src="https://img.shields.io/badge/EPANET-2.3-00B4D8?style=flat-square">
  <img alt="SWMM 5.2.4" src="https://img.shields.io/badge/SWMM-5.2.4-2EC4B6?style=flat-square">
  <img alt="Swift 6" src="https://img.shields.io/badge/Swift-6.0-F05138?style=flat-square">
  <a href="LICENSE"><img alt="MIT License" src="https://img.shields.io/badge/license-MIT-34C759?style=flat-square"></a>
</p>

## Download

[Latest release](../../releases) · [Build from source](#build-from-source)

| Desktop | Download | First launch |
| --- | --- | --- |
| macOS · Apple Silicon (macOS 14+) | [**Mac installer (.dmg)**](../../releases) | Open `uyuflow.dmg` and drag **uyuflow.app** into **Applications**. |

**First-launch Gatekeeper note.** Releases are currently ad-hoc signed. If macOS warns on first launch, right-click **uyuflow.app** → **Open**, or clear the quarantine flag once:

```sh
xattr -cr /Applications/uyuflow.app
```

**Try it offline with zero setup.** Launch uyuflow and open **`uyuflow_EPANET_Showcase.inp`** or **`uyuflow_SWMM_Showcase.inp`** from **File → Open Sample Network**, then press <kbd>⌘</kbd> + <kbd>R</kbd> to run. No account, no API key, and no internet connection are required for simulation, editing, charts, or CAD/GIS export.

**Opening existing models.** Drop any EPANET `.inp`, Windows EPANET 2.0/2.2 binary `.net`, SWMM `.inp`, Google Earth `.kml`/`.kmz`, or GeoPackage `.gpkg` file onto the app. uyuflow detects whether the model belongs to EPANET 2.3 or SWMM 5.2.4 automatically.

## Quick start

| What you want to do | Where to start |
| --- | --- |
| Simulate an existing EPANET or SWMM model | Open `.inp` or Windows `.net` (<kbd>⌘</kbd> + <kbd>O</kbd>), run **Network Review** (<kbd>⇧</kbd><kbd>⌘</kbd><kbd>K</kbd>), then press <kbd>⌘</kbd> + <kbd>R</kbd>. |
| Build a starter network from a real neighborhood | Open **Auto-Map** (<kbd>⇧</kbd><kbd>⌘</kbd><kbd>M</kbd>), draw a box, circle, or polygon on Apple Maps, and pull OSM roads, buildings, and DEM elevations. |
| Run a preliminary sizing or sewer grading pass | Open **Auto-Design** (<kbd>⌥</kbd><kbd>⌘</kbd><kbd>D</kbd>), pick **İLBANK**, **AWWA / Ten States**, **EN 805 / EN 752**, or **WHO**, and review the flagged findings. |
| Evaluate a lift station for a deep or basin sewer reach | Click any flagged basin or infeasible reach in **Schematic**, **Apple Maps**, or **Network Review**, then choose **Lift Station…** to enter pump inputs and compare costs. |
| Deliver drawings, GIS layers, or an AI review pack | Export **AutoCAD DXF R2000 + BOQ** (<kbd>⇧</kbd><kbd>⌘</kbd><kbd>D</kbd>), **KML / KMZ**, **GeoPackage (`.gpkg`)**, **GeoJSON**, **WNTR `.py`**, or the **8-File AI `.zip`** bundle. |

1. **Open or draw a network.** Switch between the 60 FPS **Schematic** canvas and native **Apple Maps** (Standard, Hybrid, Satellite) at any time. Select multiple nodes with the region tool to drag them together.
2. **Check topology before solving.** Press <kbd>⇧</kbd><kbd>⌘</kbd><kbd>K</kbd> for **Network Review** — it catches orphan nodes, disconnected subnetworks, EPANET Error 220 valve loops, isolated sectors, adverse/steep sewer slopes, and cover/depth violations before you run.
3. **Run and inspect.** Press <kbd>⌘</kbd> + <kbd>R</kbd> to solve in C. Scrub the simulation clock, inspect full node/link tables (including friction factor, reaction rate, and water age), plot **Swift Charts** time series and Dijkstra HGL or SWMM multi-track profiles, or run **Fire-Flow** and **PDA Pipe Criticality** sweeps.

> [!IMPORTANT]
> **Preliminary design tools are assistants, not a stamp.** Auto-Design (`⌥⌘D`) and Auto-Map (`⇧⌘M`) are currently **Beta**. Always verify survey-grade elevations, peaking factors, municipal standards, hydraulic results, and constructability before permitting or construction.

## uyuflow vs. EPA EPANET and SWMM

Both use the same underlying open-source C solvers (**OWA-EPANET 2.3** and **OWA-SWMM 5.2.4**), so hydraulic numbers match on identical inputs. The difference is the native macOS workflow, GIS/CAD integration, and built-in engineering checks around the solvers.

| | uyuflow | Classic EPA EPANET / SWMM GUI |
| --- | --- | --- |
| Platform | Native macOS 14+ (Swift 6 + Apple Silicon) | Windows desktop (requires Wine or a VM on Mac) |
| Engines | EPANET 2.3 and SWMM 5.2.4 in one app (+ OpenSWMM 2D surface flood mesh) | Separate Windows applications |
| Maps &amp; CRS | Native Apple Maps underlays with WGS 84, UTM 1–60 N/S, ITRF96/TUREF TM, Web Mercator | Static backdrop bitmap images |
| Elevation safety | Element-semantics guard, per-value provenance, diff/preview/undo before writing | Manual editing or external scripts |
| QA &amp; resilience | Built-in Network Review, Fire-Flow checker, multi-core PDA criticality, Todini index, tracing | External tools or Python scripts |
| Exports | AutoCAD DXF R2000 (21 layers) + BOQ, KML/KMZ, GeoPackage `.gpkg`, GeoJSON, WNTR `.py`, 8-file AI `.zip` | `.inp`, `.net`, text reports, and basic exports |
| Access | Free under the [MIT license](LICENSE) | Public domain / open source |

## Inside uyuflow

Click any screenshot to open it full-size.

<table>
<tr>
  <td width="50%"><a href="docs/screenshots/swmm_workspace.png"><img src="docs/screenshots/swmm_workspace.png" alt="SWMM 5.2.4 1D/2D sewer workspace with subcatchments, flood mesh, and raw-terrain basin alert"></a></td>
  <td width="50%"><a href="docs/screenshots/elevation_diff.png"><img src="docs/screenshots/elevation_diff.png" alt="Get Altitudes elevation preview and diff guarding reservoir, tank, pump/valve nodes, and legacy unknown origins"></a></td>
</tr>
<tr>
  <td align="center">SWMM 5.2.4 workspace: subcatchments, 2D flood mesh, and basin alert</td>
  <td align="center">Get Altitudes: elevation preview &amp; diff with protected nodes</td>
</tr>
<tr>
  <td><a href="docs/screenshots/lift_station.png"><img src="docs/screenshots/lift_station.png" alt="SWMM Lift Station decision support with sourced Ten States rules and zero-prefill engineer inputs"></a></td>
  <td><a href="docs/screenshots/network_review.png"><img src="docs/screenshots/network_review.png" alt="Network Review pre-simulation and post-run diagnostics with one-click Locate and Lift Station actions"></a></td>
</tr>
<tr>
  <td align="center">SWMM Lift Station: sourced Ten States rules &amp; zero-prefill inputs</td>
  <td align="center">Network Review (<code>⇧⌘K</code>): diagnostics, Locate, and Lift Station</td>
</tr>
</table>

<details>
<summary>See keyboard shortcuts</summary>

| Shortcut | Action |
| --- | --- |
| <kbd>⌘</kbd> + <kbd>N</kbd> / <kbd>⌘</kbd> + <kbd>O</kbd> / <kbd>⌘</kbd> + <kbd>S</kbd> | New project (EPANET or SWMM) / Open `.inp` or `.net` / Save |
| <kbd>⌘</kbd> + <kbd>R</kbd> | Run hydraulic simulation |
| <kbd>⇧</kbd> + <kbd>⌘</kbd> + <kbd>K</kbd> | Network Review &amp; pre-simulation diagnostics |
| <kbd>⇧</kbd> + <kbd>⌘</kbd> + <kbd>M</kbd> | Auto-Build network from Apple Maps (OSM + DEM) |
| <kbd>⌥</kbd> + <kbd>⌘</kbd> + <kbd>D</kbd> | Multi-standard Auto-Design assistant (Beta) |
| <kbd>⇧</kbd> + <kbd>⌘</kbd> + <kbd>D</kbd> | Export AutoCAD DXF R2000 &amp; BOQ |
| <kbd>⌘</kbd> + <kbd>F</kbd> | Find node/link or search Status Report |
| <kbd>⌘</kbd> + <kbd>+</kbd> / <kbd>⌘</kbd> + <kbd>-</kbd> / <kbd>⌘</kbd> + <kbd>0</kbd> | Zoom in / Zoom out / Fit full extent |

</details>

## How verified is it?

Core simulation, file I/O, elevation safety, lift-station hydraulics, GIS/CAD export, and diagnostics are tested by an automated **605-check regression suite** (`swift run -c release EPANETSelfTest`, currently **605/605 passing**). Automated design and map-extraction workflows are marked **Beta**.

| Area | Status | What is verified / current limits |
| --- | --- | --- |
| **EPANET 2.3 &amp; SWMM 5.2.4 engines** | Tested | Verified on `Net1`–`Net4`, Windows `.net` binaries, Showcase models, `.inp` round-trips, `cwd='/'` Finder launches, EPS, DYNWAVE, and OpenSWMM 2D surface flood mesh runs. |
| **Elevation hardening (`Get Altitudes`)** | Tested | Data-driven element-semantics table blocks writes to reservoir heads, tanks, pump/valve end nodes, and SWMM inverts/outfalls. Tracks per-value provenance (`manual`, `imported`, `fetched`, `derived`, `designed`, `unknown`), shows a diff/preview/undo table, filters per-source no-data sentinels, and warns when node spacing is finer than DEM resolution. |
| **SWMM optional lift stations** | Tested | Never auto-applied. Verified on a hand-computed system/pump curve intersection (`Q = 30.0000 L/s`), 7-point manufacturer `PUMP3` ascending-head export, `uyuflow_SWMM_Showcase.inp`, and a 120-node SWMM network with **0 SWMM warnings**. Cost comparison runs only with engineer-entered unit costs. |
| **Network Review, Fire-Flow &amp; PDA resilience** | Tested | Topology &amp; Error 220 checks, isolated-sector classifier &amp; closed-valve bleed quick-fix, SWMM slope/cover/depth &amp; warning cross-checks, Dijkstra HGL &amp; multi-track profiles, and multi-core N-1 pipe criticality sweeps. |
| **CAD, GIS &amp; AI export** | Tested | Validated PKZIP integrity, 8-file EPANET &amp; SWMM AI bundles, 21-layer DXF R2000 drawings, GeoPackage (`.gpkg`) import/export, KML/KMZ, and geodetic CRS transforms. |
| **EPANET Auto-Design (`⌥⌘D`)** | **Beta** | Preliminary sizing for mains, PRVs, booster pumps, and hilltop tanks (US/SI unit-safe, idempotent). Needs engineer review for custom pump curves, pressure zones, water age, and fire contingencies. |
| **SWMM Auto-Design (`⌥⌘D`)** | **Beta** | Terrain-first routing, monotone ground fitting, `MH-*` spacing, depth-capped grading, and drop manholes. Flags infeasible reaches, raw-terrain basins, and ground-fit deviations explicitly instead of hiding them. |
| **Auto-Map OSM + DEM (`⇧⌘M`)** | **Beta** | Depends on public OSM completeness and DEM resolution (free Open-Meteo Copernicus GLO-90 is ~90 m; optional Google Maps Elevation API uses your own key). Suitable for preliminary layout, not final survey-grade sewer slopes. |
| **BOQ unit-cost estimates** | **Beta** | Uses indicative USD curves for relative comparison only; substitute local project unit rates before budgeting. |

## Standards and engineering guards

uyuflow lets you switch between four selectable standards — **İLBANK**, **AWWA / Ten States**, **EN 805 / EN 752**, and **WHO** — without hiding where numbers come from.

For SWMM lift stations, every rule in `DesignStandard.liftStationRules` carries an explicit document, edition, and clause reference in code. Any limit without a verifiable primary source is left `nil` (`no source`) and surfaced to the engineer as an explicit question rather than silently invented:

| Standard | Min. force-main velocity | Max. force-main velocity | Min. installed pumps | Standby pumps | Cited primary source |
| --- | --- | --- | --- | --- | --- |
| **AWWA / Ten States** | `0.61 m/s` (`2.0 ft/s`) | `no source` (asks engineer) | `2` | `1` | Ten States Standards (2014 Ed.), Ch. 40 §49.1 &amp; §42.31 |
| **EN 805 / EN 752** | `0.70 m/s` | `no source` (asks engineer) | `no source` (asks engineer) | `no source` (asks engineer) | EN 16932-2 (2018 Ed., superseding EN 1671) |
| **İLBANK** | `no source` (asks engineer) | `no source` (asks engineer) | `no source` (asks engineer) | `no source` (asks engineer) | No verified force-main clause on file |
| **WHO** | `no source` (asks engineer) | `no source` (asks engineer) | `no source` (asks engineer) | `no source` (asks engineer) | No verified force-main clause on file |

<details>
<summary>How elevation protection and lift-station confirmation work</summary>

- **Elevation provenance &amp; legacy files.** Nodes loaded from legacy `.inp` files without provenance metadata receive origin `unknown`. They appear in the `Get Altitudes` diff table unselected by default and are never overwritten by **Apply All** without explicit confirmation. Junctions directly connected to pumps or valves are also protected by default.
- **Zero-prefill lift-station form with optional reference catalogs.** Opening **Lift Station…** starts with blank engineer inputs (design flow, force main, wet-well geometry, start/stop depths, pump curve, and unit costs). Optional selectable catalogs for common pipe materials and 7-point manufacturer-style `PUMP3` curves are available in the UI, but nothing is prefilled or applied until you check the confirmation box and click **Apply Lift Station (Confirmed)**.
- **SWMM `PUMP3` ordering.** SWMM 5.2 requires `[CURVES]` `PUMP3` X-values (head) in strictly increasing order. uyuflow rejects duplicate head values and converts manufacturer curves into strictly ascending head order on export.

</details>

## Frequently asked questions

### Do I need Python, Wine, or an API key?

No. Both OWA-EPANET 2.3 and OWA-SWMM 5.2.4 run natively in C inside the app. You only need an internet connection if you use **Apple Maps**, **Auto-Map** (OpenStreetMap), or **Get Altitudes** (Open-Meteo DEM is free with no key; Google Maps Elevation API is optional if you bring your own key).

### Do the hydraulic results match Windows EPA EPANET and SWMM?

Yes. uyuflow embeds the upstream **OWA-EPANET 2.3** and **OWA-SWMM 5.2.4** C engines directly rather than re-implementing the solvers. For identical `.inp` inputs, node heads, pressures, flows, and conduit depths match the upstream engines.

### Will `Get Altitudes` overwrite my manual elevations or graded sewer inverts?

No. `Get Altitudes` checks a data-driven element-semantics table and per-value provenance before changing anything. Reservoir heads, tank elevations, pump/valve end nodes, SWMM inverts/outfalls, manual edits, and `unknown`-origin legacy nodes are protected by default, and every change goes through a diff preview with Undo.

### Does uyuflow add lift stations automatically during Auto-Design?

No. When SWMM Auto-Design hits a raw-terrain basin or an infeasible depth-cap reach, it flags the reach and offers **Lift Station…** beside *raise depth cap*, *reroute*, and *accept deep trench*. Nothing is added to the model until all required engineer inputs are filled and you explicitly confirm.

### Can I open Windows `.net` files or export to AutoCAD and QGIS?

Yes. uyuflow opens Windows EPANET 2.0/2.2 binary `.net` files directly, imports and exports **GeoPackage (`.gpkg`)**, **KML / KMZ**, and **GeoJSON** for QGIS and Google Earth, and exports 1:1 true-meter **AutoCAD DXF R2000** drawings across 21 municipal layers with a tender-ready BOQ CSV.

## Build from source

Requires **macOS 14+** with Xcode Command Line Tools (**Swift 6+**). Full Xcode is not required.

```sh
git clone https://github.com/uyuku/uyuflow.git
cd uyuflow
swift run -c release EPANETSelfTest
./Scripts/build_app.sh
```

| Command | Purpose |
| --- | --- |
| `swift run -c release EPANETSelfTest` | Run the 605-check offline regression suite (EPANET 2.3, SWMM 5.2.4, `.net`, CRS, KML/KMZ, `.gpkg`, 2D mesh, DXF, elevation hardening, lift stations, Auto-Design, AI export). |
| `./Scripts/build_app.sh` | Build the release binary and assemble `dist/uyuflow.app` (and install to `/Applications/uyuflow.app`). |
| `./Scripts/build_dmg.sh` | Package the drag-and-drop installer image at `dist/uyuflow.dmg`. |

## License

uyuflow is an independent open-source project under the [MIT license](LICENSE) — Necdet Omer BARUT.

Upstream hydraulic engines compiled into the app keep their original licenses:
- **OWA-EPANET 2.3** (`Sources/CEPANET`): MIT License — Open Water Analytics (`OpenWaterAnalytics/EPANET`).
- **OWA-SWMM 5.2.4** (`Sources/CSWMM`): Public Domain / CC0 — U.S. EPA &amp; Open Water Analytics (`OpenWaterAnalytics/Stormwater-Management-Model`).
