<div align="center">
  <img src="Resources/icon.png" alt="uyuflow icon" width="128" height="128" />
  <h1>uyuflow</h1>
  <p><strong>Native macOS Desktop App for Water Supply (EPANET 2.3) &amp; Sewer/Drainage (SWMM 5.2.4) Modeling</strong></p>
  <p>
    <img src="https://img.shields.io/badge/platform-macOS%2014%2B%20Apple%20Silicon-0A84FF?style=flat-square" alt="macOS 14+ Apple Silicon" />
    <img src="https://img.shields.io/badge/EPANET-2.3-00B4D8?style=flat-square" alt="EPANET 2.3" />
    <img src="https://img.shields.io/badge/SWMM-5.2.4-2EC4B6?style=flat-square" alt="SWMM 5.2.4" />
    <img src="https://img.shields.io/badge/Swift-6.0-F05138?style=flat-square" alt="Swift 6" />
  </p>
</div>

**uyuflow** is a self-contained native macOS application for pressurized water distribution and gravity sewer/stormwater network modeling. Both **OWA-EPANET 2.3** and **OWA-SWMM 5.2.4** are compiled directly into the app in C with zero external runtime dependencies — no terminal, no localhost server, no Wine, and no Python setup required.

<div align="center">
  <img src="Resources/screenshot.jpg" alt="uyuflow screenshot" width="900" />
</div>

---

## Highlights

- **Dual Hydraulic Engines**: Switch seamlessly between **Water Supply (EPANET 2.3)** and **Sewer & Drainage (SWMM 5.2.4)** from `File → New` or automatically when opening `.inp` files.
- **Classic Engineering UI + Native macOS**: Familiar `File`, `Edit`, `View`, `Project`, `Report`, `Window`, and `Help` menus, Standard & Map toolbars, Browser (`Data` / `Map`), Property Editor, Status Bar, native Dark Mode, and native printing (`⌘P`).
- **Apple MapKit Underlays & Terrain Elevations**: Place nodes and pipes directly on Apple Maps (Standard, Hybrid, Satellite) with built-in geodetic CRS transforms (WGS 84, UTM 1–60 N/S, ITRF96/TUREF TM, Web Mercator, Local Anchor) and automatic ground elevation lookup via Open-Meteo Copernicus 90m DEM.
- **KML / KMZ Import & Export**: Import Google Earth `.kml`/`.kmz` placemarks and paths directly into EPANET or SWMM with automatic endpoint snapping and terrain elevation scaling, or export color-coded `.kml`/`.kmz`, GeoJSON, CSV, and reproducible WNTR `.py` scripts.
- **Resilience & Pipe Criticality (WNTR-Style)**: Multi-core Pressure-Driven Analysis (PDA) pipe-break sweep, Todini resilience index, and Water Service Availability (WSA) diagnostics.
- **Charts & Reports**: Interactive Time Series, Profile Plots, System Flow Balance, Energy Reports, and searchable/sortable Result Tables powered by **Swift Charts**.

---

## Install (Pre-Built Release)

1. Download **`uyuflow.dmg`** from [Releases](../../releases).
2. Open the `.dmg` and drag **`uyuflow.app`** into **Applications**.
3. If macOS Gatekeeper warns on first launch (ad-hoc signed), right-click **`uyuflow.app`** → **Open** (or run `xattr -cr /Applications/uyuflow.app`).

---

## Build from Source

Requires macOS 14+ with Command Line Tools (`Swift 6+`). Full Xcode is not required.

```bash
# Run the 65-check verification suite (EPANET 2.3, SWMM 5.2.4, CRS, KML/KMZ)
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
