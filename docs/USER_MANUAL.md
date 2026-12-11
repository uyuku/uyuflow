# uyuflow User Manual

**uyuflow** is a native macOS hydraulic modeling application combining **OWA-EPANET 2.3** (pressurized water distribution) and **OWA-SWMM 5.2.4** (gravity sewer & stormwater drainage) in a single self-contained `.app` bundle with Apple Maps underlays, OpenStreetMap Auto-Build, Municipal Fire-Flow Compliance, and AutoCAD DXF R2000 export.

---

## Table of Contents

1. [Installation & Quick Start](#1-installation--quick-start)
2. [Main Workspace Visual Guide](#2-main-workspace-visual-guide)
3. [Creating & Editing Networks](#3-creating--editing-networks)
4. [Auto-Build Network from Apple Maps (`⇧⌘M`)](#4-auto-build-network-from-apple-maps-m)
5. [Native Apple Maps Underlays, CRS & Terrain Altitudes](#5-native-apple-maps-underlays-crs--terrain-altitudes)
6. [Municipal QA, Simulation & Analysis Pipeline](#6-municipal-qa-simulation--analysis-pipeline)
7. [Charts, Profiles, Tables & Reports](#7-charts-profiles-tables--reports)
8. [AutoCAD DXF R2000 & Bill of Quantities Export (`⇧⌘D`)](#8-autocad-dxf-r2000--bill-of-quantities-export-d)
9. [KML / KMZ, GeoJSON & WNTR Interoperability](#9-kml--kmz-geojson--wntr-interoperability)
10. [Complete Keyboard Shortcuts Reference](#10-complete-keyboard-shortcuts-reference)

---

## 1. Installation & Quick Start

1. Download **`uyuflow.dmg`** from GitHub Releases (or build locally with `./Scripts/build_app.sh`).
2. Drag **`uyuflow.app`** into **`/Applications`**.
3. On first launch, if macOS Gatekeeper prompts about an ad-hoc signed app, right-click **`uyuflow.app` → Open** (or run `xattr -cr /Applications/uyuflow.app`).
4. Try a built-in sample immediately via **File → Open Sample Network** (`Net1.inp`, `Net2.inp`, `Net3.inp`, or **Sample Gravity Sewer (SWMM 5.2)**), then press **`⌘R`** to run a hydraulic simulation.

---

## 2. Main Workspace Visual Guide

![uyuflow Main Workspace Annotated](images/01_workspace_annotated.png)

| # | Area | Purpose & Key Actions |
|---|---|---|
| **1** | **Standard Toolbar** | File operations (`⌘N`, `⌘O`, `⌘S`, `⌘P`), Copy Map, Reverse Link, Delete (`⌘⌫`), Find (`⌘F`), **Review** (`⇧⌘K`), **Run** (`⌘R`), **Trace**, Query, Graph, Table, Status Report, Display Options, **CAD / GIS**, **Auto-Map** (`⇧⌘M`), **Resilience**, and **Fire-Flow**. |
| **2** | **Map & Underlay Bar** | Interactive editing tools: **Select Object**, **Select Vertex**, **Select Region**, **Pan**, Zoom (`⌘+`/`⌘-`/`⌘0`), Add Node/Link tools, Apple Maps Underlay switcher (`Schematic Only`, `Standard`, `Hybrid`, `Satellite`), `Auto-Alt` toggle, and **Get Altitudes**. |
| **3** | **Dynamic Legends** | Auto-scaled 5-band color ramps for Node parameters (Pressure, Head, Elevation, Demand, Quality) and Link parameters (Velocity, Flow, Unit Headloss, Status). |
| **4** | **Hydraulic Canvas** | 60 FPS CoreGraphics schematic CAD mode or 120 FPS native Apple MapKit mode (`MapPolyline` + `Annotation`) with flow direction arrows, selection rings, and cyan trace highlights. |
| **5** | **Simulation Clock** | Displays active reporting day and hour; updates live when scrubbing or animating the timeline in the **Map** tab. |
| **6** | **Data & Map Browser** | **Data** tab lists and filters all network objects (click any row to center and select). **Map** tab selects color-coding parameters, time playback controls, and label toggles. |
| **7** | **Live Property Editor** | Edit coordinates, elevation, demand, diameter, roughness (with built-in Hazen-Williams / Darcy-Weisbach / Manning *n* material presets) and view yellow computed hydraulic outputs. |
| **8** | **Interactive Status Bar** | Click **Auto-Length** to toggle automatic coordinate lengths; inspect active engine (`EPANET 2.3` / `SWMM 5.2`), flow units, `DDA/PDA`, zoom %, live cursor `X,Y`, and click the **Run Status / Warnings** badge to jump directly to the full Status Report. |

---

## 3. Creating & Editing Networks

### Choosing an Engine
Press **`⌘N`** (**File → New...**) to choose between:
- **Water Supply (EPANET 2.3):** Pressurized full-pipe networks with Junctions, Reservoirs, Tanks, Pipes, Pumps, and Valves (DDA or PDA).
- **Sewer & Drainage (SWMM 5.2):** Gravity open-channel and surcharged networks with Manholes, Outfalls, Storage Units, Conduits, Pumps, Orifices, and Weirs (Dynamic Wave / Kinematic Wave).

Opening any `.inp` file automatically detects whether it is an EPANET or SWMM model and switches the workspace accordingly.

### Drawing & Editing Tips
- **Place Nodes:** Select Junction / Reservoir / Tank (or Manhole / Outfall / Storage in SWMM) from the Map Toolbar and click anywhere on the schematic canvas or Apple Maps.
- **Connect Links:** Select Pipe / Pump / Valve (or Conduit / Pump / Orifice in SWMM), click a start node, optionally click intermediate bend points for pipes, then click the end node. Press **`Esc`** at any time to cancel drawing and return to **Select Object**.
- **Edit Vertices (Schematic Mode):** Switch to **Select Vertex**, drag any white vertex handle, **`Option + Click`** on a pipe to insert a vertex, or **`Shift + Click`** on a vertex to remove it.
- **Group Editing:** Use **Select Region** to box-select elements, then **Edit → Group Edit...** to batch-update diameters, roughness, elevations, or demands.
- **Reverse Link Direction:** Select any pipe/conduit and click the **`⇄`** Reverse button in the toolbar or right-click menu.

---

## 4. Auto-Build Network from Apple Maps (`⇧⌘M`)

![Auto-Build Network from Apple Maps Workflow](images/02_automap_workflow.png)

1. Click **Auto-Map** in the toolbar (or press **`⇧⌘M`**).
2. Search for any city, neighborhood, or address, then select **Rectangle**, **Circle**, or **Polygon** to mark your project area on Apple Maps.
3. Click **1. Detect Roads & Buildings** to preview extracted OpenStreetMap street centerlines and classified buildings:
   - **Hospital** (`2.5×` demand factor) • **Hotel** (`1.8×`) • **School** (`1.4×`) • **Industrial** (`1.3×`) • **Commercial** (`1.15×`) • **Civic** (`1.1×`) • **Residential** (`1.0×`).
4. Choose **EPANET 2.3 (Water)** or **SWMM 5.2 (Sewer)**, adjust default main diameter, demand per 100 m², and snap tolerance, then click **2. Build & Open Network**.
5. **uyuflow** automatically snaps intersections, aggregates building floor-area demands onto street junctions, fetches **Copernicus 90m DEM** terrain elevations, places a preliminary supply Reservoir (or lowest-elevation SWMM Outfall), opens the network on native Apple Maps, and runs the first simulation.

---

## 5. Native Apple Maps Underlays, CRS & Terrain Altitudes

- **Switching Map Modes:** Use the Map Toolbar dropdown to switch between **Schematic Only**, **Apple Maps (Standard)**, **Apple Maps (Hybrid)**, and **Apple Maps (Satellite)**.
- **Coordinate Reference System (CRS):** Click the **`CRS...`** button on the bottom map pill to match your `.inp` file's coordinate system (**WGS 84**, **UTM Zones 1–60 N/S**, **ITRF96 / TUREF TM**, **Web Mercator**, or a **Local Anchor**). Click **Fit** to frame the entire network.
- **Terrain Altitudes:** Enable **`Auto-Alt`** to populate ground elevations automatically as you click to place nodes on Apple Maps, or click **Get Altitudes** to batch-fetch Copernicus DEM elevations for all nodes in the model.

---

## 6. Municipal QA, Simulation & Analysis Pipeline

![Municipal QA and Hydraulic Analysis Pipeline](images/03_engineering_qa_pipeline.png)

### Step 1: Network Review (`⇧⌘K`)
Click **Review** before simulating to catch topology and engineering issues:
- Orphan nodes, unsupplied subnetworks (EPANET), or disconnected/no-outfall subnetworks (SWMM).
- Self-loops, parallel links, crossing pipes, and invalid diameters/lengths.
- **SWMM Municipal Checks:** Flags flat conduits with slope `< 0.30%` (self-cleansing warning), steep chutes `> 15%`, and shallow manholes with cover depth `< 1.2 m` (`< 4.0 ft`).

### Step 2: Run Simulation (`⌘R`)
Click **Run** (`⌘R`) to execute the embedded C solver. If warnings or errors occur (e.g., negative pressures or unbalanced trials), an orange/red badge appears in the Status Bar — click it to open the searchable **Status Report** (`⌘F` search + **Save Report...**).

### Step 3: Fire-Flow Compliance Check (EPANET)
Click **Fire-Flow** in the toolbar to test municipal fire-fighting capacity:
- Automatically targets every **Hospital**, **School**, and **Hotel** detected from OSM (plus top street hydrants).
- Adds required fire demand (`L/s` or `GPM`) on top of the active time period and runs multi-core EPANET 2.3 checks against **Minimum Residual Pressure** (default `14 m` / `20 psi`) and **Maximum Pipe Velocity** (default `3.0 m/s` / `10 ft/s`).
- Click any Node ID to focus on the map, hover **Compliance Notes** for full failure details, or click **Export CSV...** for municipal sign-off.

### Step 4: Resilience & Pipe Criticality (EPANET)
Click **Resilience** to run a concurrent N-1 pipe-break sweep under Pressure-Driven Analysis (PDA), computing the **Todini Resilience Index**, **Water Service Availability (WSA)**, and ranking the most critical water mains.

### Step 5: Flow & Topology Tracing
Select any node or link, open the **Trace** menu (or right-click on the canvas), and choose **Trace Upstream**, **Trace Downstream**, or **Trace Connected Zone** to highlight the hydraulic path in cyan.

---

## 7. Charts, Profiles, Tables & Reports

Open **Report → Graph...** or **Report → Table...** (or click the chart/table icons in the Standard Toolbar):
- **Graph Types:** Time Series, **Profile Plot** (auto-computes shortest-path Hydraulic Grade Line via Dijkstra between any two nodes), Contour Plot, Frequency Plot, and System Flow Balance.
- **Universal Export:** Every Graph, Table, Energy Report, Status Report, Fire-Flow sheet, and Resilience sheet includes native **Export CSV**, **Export PNG**, and **Export PDF** buttons.

---

## 8. AutoCAD DXF R2000 & Bill of Quantities Export (`⇧⌘D`)

![AutoCAD DXF R2000 Drawing and Layer Anatomy](images/04_dxf_cad_layers.png)

Open **CAD / GIS → Export AutoCAD DXF (.dxf)...** (or press **`⇧⌘D`**) to generate a 1:1 true-meter **AutoCAD R2000 (`AC1015`)** drawing with **21 municipal layers**:

| Layer Name | Contents |
|---|---|
| `UYU_PIPES_MAINS` / `UYU_LABELS_PIPES` | Pressurized mains or gravity conduits + rotated `ID DN L Q` labels |
| `UYU_PIPES_LATERALS` / `UYU_METERS` | Perpendicular building-to-main curb-tap service laterals + water meter boxes |
| `UYU_JUNCTIONS` / `UYU_RESERVOIRS` / `UYU_TANKS` | Manholes/junctions, reservoirs/outfalls, storage tanks + `E:` & `P:` labels |
| `UYU_PUMPS` / `UYU_VALVES` | Pumps and control valves (PRV, PSV, FCV, etc.) |
| `UYU_ISOLATION_VALVES` | Auto-placed **N-1** intersection gate valve bowties (`GV-x`) at tees & crosses |
| `UYU_HYDRANTS` | Red DN100 municipal fire hydrants (`FH-x`) at ≤ 120 m spacing + critical facilities |
| `UYU_BLDG_HOSPITALS` / `SCHOOLS` / `HOTELS` / `COMMERCIAL` / `RESIDENTIAL` | Color-coded OSM building footprints and facility tags |
| `UYU_ROADS` / `UYU_ROAD_NAMES` | OSM street network and aligned street names |
| `UYU_GRID_COORDS` / `UYU_TITLE_BLOCK` | UTM Easting/Northing dashed frame, North arrow, 100 m scale bar, auto-sized Title Block & live BOQ |

You can also click **Export BOQ CSV...** inside the DXF sheet to export a tender-ready Excel schedule of pipe lengths by DN, service laterals, meter boxes, hydrants, isolation valves, and served buildings.

---

## 9. KML / KMZ, GeoJSON & WNTR Interoperability

- **Import KML / KMZ (`CAD / GIS → Import KML / KMZ`):** Converts Google Earth placemarks and paths into EPANET or SWMM networks with automatic endpoint snapping, CRS projection, and Copernicus DEM elevation lookup.
- **Export KML / KMZ (`CAD / GIS → Export KML / KMZ`):** Generates color-coded Google Earth overlays with hydraulic attributes in placemark popups.
- **Export GeoJSON & WNTR Python Script (`File → Export`):** Exports standard RFC 7946 `.geojson` for QGIS/ArcGIS and runnable `wntr` `.py` scripts for Python research workflows.

---

## 10. Complete Keyboard Shortcuts Reference

| Shortcut | Action |
|---|---|
| `⌘N` | New Project Chooser (EPANET 2.3 / SWMM 5.2) |
| `⌘O` | Open `.inp` Network File |
| `⌘S` / `⇧⌘S` | Save / Save As `.inp` |
| `⇧⌘M` | Auto-Build Network from Apple Maps (OSM + DEM) |
| `⇧⌘D` | Export AutoCAD DXF R2000 + BOQ |
| `⇧⌘K` | Network Review & Pre-Simulation Diagnostics |
| `⌘R` | Run Hydraulic Simulation |
| `⌘F` | Find Node or Link (or search inside Status Report) |
| `⌘+` / `⌘-` / `⌘0` | Zoom In / Zoom Out / Full Extent |
| `⌘Z` / `⇧⌘Z` | Undo / Redo |
| `⌘A` | Select All Elements |
| `⇧⌘C` | Copy Map Image to Clipboard |
| `⌘⌫` | Delete Selected Element(s) |
| `⌘P` | Print Map |
| `Esc` | Cancel Link Drawing & Return to Select Object |
