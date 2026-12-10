# EPANET for macOS

A native, self-contained macOS desktop application for water distribution network modeling, powered by the open-source **OpenWaterAnalytics EPANET 2.3** ANSI C hydraulic and water-quality engine (MIT License).

No terminal, no localhost servers, no browser tabs, and no Python installation required.

## Key Features
- **Classic EPANET 2.2 Menus & Workflow**: Familiar `File`, `Edit`, `View`, `Project`, `Report`, `Window`, and `Help` menus, Standard & Map toolbars, Browser (`Data` / `Map` tabs), Property Editor, and Status Bar.
- **Full EPANET 2.2 / 2.3 Engine**: Demand-Driven (DDA) and Pressure-Driven (PDA) hydraulics, extended-period simulation (EPS) time playback, chemical/age/trace water quality, pump energy reports, simple & rule-based controls, and lossless `.inp` open/save.
- **Native macOS UI**: Built with SwiftUI, AppKit, CoreGraphics, **Swift Charts**, and optional **Apple MapKit** satellite/hybrid/standard map underlays.
- **Google Earth KML / KMZ & GIS Export**: Built-in pure-Swift geodetic transforms (WGS 84, UTM 1–60 N/S, ITRF96/TUREF TM, Web Mercator, Local Anchor) exporting color-coded layers, interactive popup tables, optional `<TimeStamp>`, and optional 3D pressure extrusion—plus GeoJSON, CSV, and reproducible WNTR Python script export.
- **WNTR-Inspired Resilience Tools**: Native multi-core PDA pipe-break criticality sweep, Todini resilience index, and Water Service Availability (WSA) summary.

## Build & Package (macOS 14+ Apple Silicon)
Only macOS Command Line Tools (Swift 6+) are needed — full Xcode is not required.

```bash
# Run core hydraulic, projection, and KML/KMZ verification tests
swift run EPANETSelfTest

# Build release app bundle: dist/EPANET.app
./Scripts/build_app.sh

# Build drag-to-Applications installer: dist/EPANET-Mac.dmg
./Scripts/build_dmg.sh
```

## License
- Embedded EPANET C engine (`Sources/CEPANET`): MIT License — Open Water Analytics (`OpenWaterAnalytics/EPANET`).
