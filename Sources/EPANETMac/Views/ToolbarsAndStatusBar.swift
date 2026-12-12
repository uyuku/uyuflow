import SwiftUI
import EPANETCore

/// Exact classic EPANET 2.2 Standard Toolbar + Map Toolbar (native macOS styling), supporting EPANET 2.3 and SWMM 5.2.4.
struct EPANETToolbarsView: View {
    @ObservedObject var state: AppState

    var body: some View {
        VStack(spacing: 0) {
            if state.showStandardToolbar {
                standardToolbar
                Divider()
            }
            if state.showMapToolbar {
                mapToolbar
                Divider()
            }
        }
        .background(Color(nsColor: .windowBackgroundColor))
    }

    // Standard Toolbar: New, Open, Save, Print | Copy, Delete, Reverse | Find, Review, Run Analysis, Trace, Query, Graph, Table, Status, Options | KML, Resilience
    private var standardToolbar: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 4) {
                toolbarBtn("doc", help: "New Project — Choose EPANET or SWMM (⌘N)") { state.activeSheet = .newProjectChooser }
                toolbarBtn("folder", help: "Open .inp File (⌘O)") { state.openPanelAndLoad() }
                toolbarBtn("square.and.arrow.down", help: "Save Project (⌘S)") { state.saveProject() }
                toolbarBtn("printer", help: "Print Map (⌘P)") { state.printMap() }

                Divider().frame(height: 18).padding(.horizontal, 4)

                toolbarBtn("doc.on.doc", help: "Copy Map to Clipboard") { state.copyMapToClipboard() }
                toolbarBtn("arrow.left.arrow.right", help: "Reverse Selected Link Direction") { state.reverseSelectedLink() }
                    .disabled(state.selectedLinkID == nil)
                toolbarBtn("trash", help: "Delete Selected Element (⌘⌫)") { state.deleteSelected() }
                    .disabled(!state.hasSelection)

                Divider().frame(height: 18).padding(.horizontal, 4)

                toolbarBtn("magnifyingglass", help: "Find Node or Link (⌘F)") { state.activeSheet = .find }

                // Network Review & Pre-Simulation Checks
                Button {
                    _ = state.runNetworkReview()
                    state.activeSheet = .networkReview
                } label: {
                    HStack(spacing: 4) {
                        Image(systemName: "checkmark.shield")
                            .foregroundStyle(.indigo)
                        Text("Review")
                            .font(.system(size: 11, weight: .medium))
                    }
                    .padding(.horizontal, 7)
                    .padding(.vertical, 4)
                    .background(Color.indigo.opacity(0.10), in: RoundedRectangle(cornerRadius: 5))
                }
                .buttonStyle(.plain)
                .help("Network Review & Pre-Simulation Diagnostics (⇧⌘K)")

                // Classic EPANET Lightning Bolt — Run Analysis!
                Button {
                    state.runAnalysis(showPopup: true)
                } label: {
                    HStack(spacing: 4) {
                        if state.isRunningSimulation {
                            ProgressView().controlSize(.small)
                        } else {
                            Image(systemName: "bolt.fill")
                                .foregroundStyle(.yellow)
                        }
                        Text("Run")
                            .font(.system(size: 11, weight: .semibold))
                    }
                    .padding(.horizontal, 8)
                    .padding(.vertical, 4)
                    .background(Color.accentColor.opacity(0.16), in: RoundedRectangle(cornerRadius: 5))
                }
                .buttonStyle(.plain)
                .help("Run Hydraulic Simulation (⌘R)")

                // Flow & Topology Trace Menu
                Menu {
                    Button("Trace Upstream from Selection") { state.runTrace(direction: .upstream) }
                        .disabled(!state.hasSelection)
                    Button("Trace Downstream from Selection") { state.runTrace(direction: .downstream) }
                        .disabled(!state.hasSelection)
                    Button("Trace Connected Zone") { state.runTrace(direction: .connected) }
                        .disabled(!state.hasSelection)
                    Divider()
                    Button("Clear Trace Highlight") { state.clearTrace() }
                        .disabled(state.activeTrace == nil)
                } label: {
                    HStack(spacing: 4) {
                        Image(systemName: "point.topleft.down.curvedto.point.bottomright.up")
                            .foregroundStyle(state.activeTrace != nil ? .cyan : .secondary)
                        Text("Trace")
                            .font(.system(size: 11, weight: .medium))
                    }
                    .padding(.horizontal, 7)
                    .padding(.vertical, 4)
                    .background((state.activeTrace != nil ? Color.cyan : Color.secondary).opacity(0.12), in: RoundedRectangle(cornerRadius: 5))
                }
                .menuStyle(.borderlessButton)
                .fixedSize()
                .help("Trace Upstream / Downstream Flow or Connected Subnetwork")

                toolbarBtn("questionmark.diamond", help: "Query Map") { state.activeSheet = .query }
                toolbarBtn("chart.xyaxis.line", help: "Graph & HGL Profile Report") { state.activeSheet = .graphDialog }
                toolbarBtn("tablecells", help: "Table Report") { state.activeSheet = .tableDialog }
                toolbarBtn("doc.text", help: "Status Report") { state.activeSheet = .statusReport }
                toolbarBtn("slider.horizontal.3", help: "Map Display Options") { state.activeSheet = .mapDisplayOptions }

                Divider().frame(height: 18).padding(.horizontal, 4)

                Menu {
                    Button("Import AutoCAD DXF (.dxf)...") { state.activeSheet = .dxfImport }
                    Button("Export AutoCAD DXF (.dxf)...") { state.activeSheet = .dxfExport }
                    Divider()
                    Button("Import KML / KMZ (Google Earth)...") { state.activeSheet = .kmlImport }
                    Button("Export KML / KMZ (Google Earth)...") { state.activeSheet = .kmlExport }
                    Divider()
                    Button("Import GeoPackage (.gpkg)...") { state.importGeoPackagePanel() }
                    Button("Export GeoPackage (.gpkg)...") { state.exportGeoPackagePanel() }
                    Button("Export GeoJSON...") { state.exportGeoJSONPanel() }
                    Button("Export for AI / LLM (.zip)...") { state.activeSheet = .aiExport }
                    Divider()
                    Button("Map & API Settings...") { state.activeSheet = .mapAPISettings }
                } label: {
                    HStack(spacing: 4) {
                        Image(systemName: "globe.europe.africa.fill")
                            .foregroundStyle(.blue)
                        Text("CAD / GIS")
                            .font(.system(size: 11, weight: .medium))
                    }
                    .padding(.horizontal, 7)
                    .padding(.vertical, 4)
                    .background(Color.blue.opacity(0.10), in: RoundedRectangle(cornerRadius: 5))
                }
                .menuStyle(.borderlessButton)
                .fixedSize()
                .help("Export AutoCAD DXF, Google Earth KML/KMZ & GeoJSON")

                Button {
                    state.activeSheet = .mapAreaAutoBuild
                } label: {
                    HStack(spacing: 4) {
                        Image(systemName: "wand.and.stars")
                            .foregroundStyle(.purple)
                        Text("Auto-Map")
                            .font(.system(size: 11, weight: .medium))
                    }
                    .padding(.horizontal, 7)
                    .padding(.vertical, 4)
                    .background(Color.purple.opacity(0.10), in: RoundedRectangle(cornerRadius: 5))
                }
                .buttonStyle(.plain)
                .help("Select an area on Apple Maps to auto-detect roads & buildings and build a connected network (⇧⌘M)")

                // Standalone Auto-Design & Stormwater Automation Menu (works on any open EPANET or SWMM network)
                Menu {
                    Button {
                        state.runAutoDesign(showPopup: true)
                    } label: {
                        Label("Run Auto-Design (\(state.designStandard.shortName))", systemImage: "sparkles")
                    }
                    .disabled(!state.hasAnyNodes || state.isAutoDesigning || state.isRunningSimulation)

                    Menu("Design Standard: \(state.designStandard.shortName)") {
                        ForEach(DesignStandard.allCases) { std in
                            Button {
                                state.designStandard = std
                            } label: {
                                if state.designStandard == std {
                                    Label(std.rawValue, systemImage: "checkmark")
                                } else {
                                    Text(std.rawValue)
                                }
                            }
                        }
                    }

                    Divider()

                    if state.engineMode == .swmm {
                        Menu("Generate Stormwater & IDF Storm") {
                            ForEach([5, 10, 25, 50], id: \.self) { yr in
                                Button("\(yr)-Year Design Storm (Subcatchments + IDF)") {
                                    state.generateStormwaterSubcatchments(returnPeriodYears: yr)
                                }
                            }
                        }
                        .disabled(state.swmmModel.junctions.isEmpty)

                        if !state.swmmModel.subcatchments.isEmpty {
                            Button("Clear Subcatchments (\(state.swmmModel.subcatchments.count))") {
                                state.clearStormwaterSubcatchments()
                            }
                        }

                        Divider()

                        Button("Generate 2D Flood Surface Mesh") {
                            state.generateSWMM2DFloodMesh()
                        }
                        .disabled(state.swmmModel.allNodeIDs.isEmpty)

                        if !state.swmmModel.surfaceMesh.isEmpty {
                            Button("Clear 2D Surface Mesh (\(state.swmmModel.surfaceMesh.triangles.count) tris)") {
                                state.clearSWMM2DMesh()
                            }
                        }
                    } else {
                        Button("Fire-Flow Compliance & Auto-Size...") {
                            state.activeSheet = .fireFlowCompliance
                        }
                        .disabled(!state.hasAnyNodes)
                    }
                } label: {
                    HStack(spacing: 4) {
                        if state.isAutoDesigning {
                            ProgressView().controlSize(.small)
                        } else {
                            Image(systemName: "sparkles")
                                .foregroundStyle(.mint)
                        }
                        Text("Auto-Design")
                            .font(.system(size: 11, weight: .medium))
                    }
                    .padding(.horizontal, 7)
                    .padding(.vertical, 4)
                    .background(Color.mint.opacity(0.14), in: RoundedRectangle(cornerRadius: 5))
                }
                .menuStyle(.borderlessButton)
                .fixedSize()
                .help("Run hydraulic Auto-Design, choose design standard, or generate stormwater subcatchments on the current network (⌥⌘D)")

                Button {
                    state.activeSheet = .aiExport
                } label: {
                    HStack(spacing: 4) {
                        Image(systemName: "brain.head.profile")
                            .foregroundStyle(.pink)
                        Text("AI Export")
                            .font(.system(size: 11, weight: .medium))
                    }
                    .padding(.horizontal, 7)
                    .padding(.vertical, 4)
                    .background(Color.pink.opacity(0.10), in: RoundedRectangle(cornerRadius: 5))
                }
                .buttonStyle(.plain)
                .help("Export .inp, simulation report, diagnostics, CSV & LLM instructions as a .zip (⇧⌘E)")

                if state.engineMode == .epanet {
                    Button {
                        state.activeSheet = .resilienceAnalyzer
                    } label: {
                        HStack(spacing: 4) {
                            Image(systemName: "shield.lefthalf.filled")
                                .foregroundStyle(.teal)
                            Text("Resilience")
                                .font(.system(size: 11, weight: .medium))
                        }
                        .padding(.horizontal, 7)
                        .padding(.vertical, 4)
                        .background(Color.teal.opacity(0.10), in: RoundedRectangle(cornerRadius: 5))
                    }
                    .buttonStyle(.plain)
                    .help("WNTR-Style Pipe Criticality & Resilience Analysis")

                    Button {
                        state.activeSheet = .fireFlowCompliance
                    } label: {
                        HStack(spacing: 4) {
                            Image(systemName: "flame.fill")
                                .foregroundStyle(.red)
                            Text("Fire-Flow")
                                .font(.system(size: 11, weight: .medium))
                        }
                        .padding(.horizontal, 7)
                        .padding(.vertical, 4)
                        .background(Color.red.opacity(0.10), in: RoundedRectangle(cornerRadius: 5))
                    }
                    .buttonStyle(.plain)
                    .help("Municipal Fire-Flow Compliance Check for Hospitals, Schools, Hotels & Hydrants")
                }

                Spacer(minLength: 8)
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 5)
        }
    }

    // Map Toolbar: Select Object, Select Vertex, Select Region, Pan, Zoom In, Zoom Out, Full Extent | Add Nodes & Links
    private var mapToolbar: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 3) {
                toolToggle(.selectObject)
                toolToggle(.selectVertex)
                toolToggle(.selectRegion)
                toolToggle(.pan)

                Divider().frame(height: 18).padding(.horizontal, 4)

                toolbarBtn("plus.magnifyingglass", help: "Zoom In (⌘+)") { state.zoomBy(1.3) }
                toolbarBtn("minus.magnifyingglass", help: "Zoom Out (⌘-)") { state.zoomBy(1.0 / 1.3) }
                toolbarBtn("arrow.up.left.and.down.right.magnifyingglass", help: "Full Extent (⌘0)") { state.requestFullExtent() }

                Divider().frame(height: 18).padding(.horizontal, 4)

                toolToggle(.addJunction, tint: .blue)
                toolToggle(.addReservoir, tint: .cyan)
                toolToggle(.addTank, tint: .green)
                toolToggle(.addPipe, tint: .primary)
                toolToggle(.addPump, tint: .orange)
                toolToggle(.addValve, tint: .purple)
                if state.engineMode == .swmm {
                    toolToggle(.addSubcatchment, tint: .teal)
                }
                if state.engineMode == .epanet {
                    toolToggle(.addLabel, tint: .secondary)
                }

                Divider().frame(height: 18).padding(.horizontal, 4)

                // Quick MapKit Underlay Picker
                Picker("", selection: $state.mapUnderlayMode) {
                    ForEach(MapUnderlayMode.allCases) { mode in
                        Text(mode.rawValue).tag(mode)
                    }
                }
                .pickerStyle(.menu)
                .frame(width: 160)
                .controlSize(.small)
                .help("Toggle Apple Maps or OpenStreetMap Underlay")

                if state.mapUnderlayMode != .none {
                    Toggle("Auto-Alt", isOn: $state.autoFetchElevationOnMap)
                        .toggleStyle(.checkbox)
                        .controlSize(.small)
                        .help("Automatically fetch ground elevation (altitude) when placing nodes on Apple Maps")
                }

                if state.mapUnderlayMode != .none || state.isGeoreferencedCRS {
                    Button {
                        state.fetchAllElevationsFromMap()
                    } label: {
                        if state.isFetchingElevations {
                            ProgressView().controlSize(.mini)
                        } else {
                            Label("Get Altitudes", systemImage: "mountain.2.fill")
                                .font(.system(size: 11))
                        }
                    }
                    .controlSize(.small)
                    .disabled(state.isFetchingElevations || !state.hasAnyNodes)
                    .help("Fetch terrain elevations for all nodes using the configured elevation provider (works in Schematic Only mode when georeferenced)")
                }

                if !state.pendingSubcatchmentVertices.isEmpty {
                    HStack(spacing: 6) {
                        Text("Drawing Subcatchment (\(state.pendingSubcatchmentVertices.count) pts) — Click first point or press Enter to close")
                            .font(.caption)
                            .foregroundStyle(.teal)
                        Button("Finish") {
                            state.finishPendingSubcatchment()
                        }
                        .controlSize(.mini)
                        .buttonStyle(.borderedProminent)
                        .disabled(state.pendingSubcatchmentVertices.count < 3)
                        Button("Cancel") {
                            state.cancelPendingSubcatchment()
                        }
                        .controlSize(.mini)
                    }
                    .padding(.leading, 8)
                } else if let startNode = state.pendingLinkStartNode {
                    HStack(spacing: 4) {
                        Text("Drawing \(toolDisplayName(state.activeTool).replacingOccurrences(of: "Add ", with: "")) from \(startNode) — Click end node (Esc to cancel)")
                            .font(.caption)
                            .foregroundStyle(.orange)
                        Button("Cancel") {
                            state.pendingLinkStartNode = nil
                            state.pendingLinkVertices.removeAll()
                        }
                        .controlSize(.mini)
                    }
                    .padding(.leading, 8)
                } else if let toolHint = activeToolInstruction {
                    HStack(spacing: 6) {
                        Image(systemName: state.activeTool.systemImage)
                            .font(.caption)
                            .foregroundStyle(.orange)
                        Text(toolHint)
                            .font(.caption)
                            .foregroundStyle(.secondary)
                        Button("Done") {
                            state.activeTool = .selectObject
                        }
                        .controlSize(.mini)
                    }
                    .padding(.horizontal, 8)
                    .padding(.vertical, 2)
                    .background(Color.orange.opacity(0.10), in: Capsule())
                    .padding(.leading, 6)
                }

                Spacer(minLength: 8)
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 4)
        }
    }

    private var activeToolInstruction: String? {
        let name = toolDisplayName(state.activeTool)
        switch state.activeTool {
        case .addSubcatchment:
            return "Add Subcatchment: Click vertices to draw catchment area, click start point or press Enter to close"
        case .addPipe, .addPump, .addValve:
            return "\(name): Click a start node, then an end node (Esc to cancel)"
        case .addJunction, .addReservoir, .addTank, .addLabel:
            return "\(name): Click anywhere on the map to place"
        default:
            return nil
        }
    }

    private func toolDisplayName(_ tool: MapTool) -> String {
        if state.engineMode == .swmm {
            switch tool {
            case .addJunction: return "Add Manhole"
            case .addReservoir: return "Add Outfall"
            case .addTank: return "Add Storage Unit"
            case .addPipe: return "Add Conduit"
            case .addPump: return "Add Pump"
            case .addValve: return "Add Orifice"
            case .addSubcatchment: return "Add Subcatchment Area"
            default: return tool.rawValue
            }
        }
        return tool.rawValue
    }

    private func toolbarBtn(_ icon: String, help: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: icon)
                .font(.system(size: 13))
                .frame(width: 26, height: 24)
        }
        .buttonStyle(.borderless)
        .help(help)
    }

    private func toolToggle(_ tool: MapTool, tint: Color = .accentColor) -> some View {
        let isActive = state.activeTool == tool
        return Button {
            state.activeTool = tool
            state.pendingLinkStartNode = nil
            state.pendingLinkVertices.removeAll()
            state.pendingSubcatchmentVertices.removeAll()
        } label: {
            Image(systemName: tool.systemImage)
                .font(.system(size: 12.5, weight: isActive ? .semibold : .regular))
                .foregroundStyle(isActive ? Color.white : tint)
                .frame(width: 26, height: 24)
                .background(
                    RoundedRectangle(cornerRadius: 5)
                        .fill(isActive ? Color.accentColor : Color.clear)
                )
        }
        .buttonStyle(.plain)
        .help(toolDisplayName(tool))
    }
}

/// Exact classic EPANET 2.2 Status Bar at the bottom of the main window.
struct EPANETStatusBarView: View {
    @ObservedObject var state: AppState

    var body: some View {
        HStack(spacing: 12) {
            Button {
                state.mutateModel { $0.defaults.autoLength.toggle() }
            } label: {
                Text("Auto-Length \(state.model.defaults.autoLength ? "On" : "Off")")
                    .font(.system(size: 11))
            }
            .buttonStyle(.plain)
            .help("Toggle automatic pipe/conduit length computation from coordinates")

            Divider().frame(height: 12)

            Text(state.engineMode == .swmm ? "SWMM 5.2" : "EPANET 2.3")
                .font(.system(size: 10.5, weight: .bold))
                .foregroundStyle(state.engineMode == .swmm ? .teal : .blue)

            Divider().frame(height: 12)

            Text(state.engineMode == .swmm ? state.swmmModel.options.flowUnits.rawValue : state.model.hydraulics.flowUnits.rawValue)
                .font(.system(size: 11, weight: .medium))

            Divider().frame(height: 12)

            Text(state.engineMode == .swmm ? state.swmmModel.options.routingModel.rawValue : state.model.hydraulics.demandModel.rawValue)
                .font(.system(size: 11, weight: .medium))
                .foregroundStyle(.secondary)

            Divider().frame(height: 12)

            Text(String(format: "Zoom: %.0f%%", state.zoomScale * 100))
                .font(.system(size: 11, design: .monospaced))

            Divider().frame(height: 12)

            // Run status indicator (classic EPANET faucet/status light — clickable to open Status Report & Warnings)
            Button {
                state.activeSheet = .statusReport
            } label: {
                HStack(spacing: 5) {
                    Image(systemName: runStatusIcon)
                        .foregroundStyle(runStatusColor)
                        .font(.system(size: 11))
                    Text(state.lastRunMessage)
                        .font(.system(size: 11, weight: hasRunWarningsOrErrors ? .medium : .regular))
                        .foregroundStyle(hasRunWarningsOrErrors ? runStatusColor : .primary)
                        .lineLimit(1)
                    if hasRunWarningsOrErrors {
                        Text("View Report")
                            .font(.system(size: 10, weight: .semibold))
                            .padding(.horizontal, 5)
                            .padding(.vertical, 1)
                            .background(runStatusColor.opacity(0.16), in: Capsule())
                            .foregroundStyle(runStatusColor)
                    }
                }
            }
            .buttonStyle(.plain)
            .help("Click to open the full Status Report & Warnings")

            if let trace = state.activeTrace {
                Divider().frame(height: 12)
                HStack(spacing: 4) {
                    Text("\(trace.direction.rawValue): \(trace.nodeIDs.count)N / \(trace.linkIDs.count)L")
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(.cyan)
                    Button("Clear") { state.clearTrace() }
                        .controlSize(.mini)
                }
            }

            if state.mapQuery.isActive {
                Divider().frame(height: 12)
                let m = state.queryMatchingIDs()
                let count = state.mapQuery.targetIsNodes ? m.nodes.count : m.links.count
                HStack(spacing: 4) {
                    Text("Query: \(count) found")
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(.purple)
                    Button("Clear") { state.mapQuery.isActive = false }
                        .controlSize(.mini)
                }
            }

            Spacer()

            Text(String(format: "X,Y: %.2f, %.2f", state.cursorWorldCoord.x, state.cursorWorldCoord.y))
                .font(.system(size: 11, design: .monospaced))
                .foregroundStyle(.secondary)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 4)
        .background(Color(nsColor: .controlBackgroundColor))
    }

    private var hasRunWarningsOrErrors: Bool {
        if state.engineMode == .swmm {
            guard let sres = state.swmmResults else { return false }
            return !sres.succeeded || abs(sres.flowRoutingErrorPct) > 5.0
        }
        guard let res = state.results else { return false }
        return !res.succeeded || !res.warnings.isEmpty
    }

    private var runStatusIcon: String {
        if state.engineMode == .swmm {
            guard let sres = state.swmmResults else { return "drop" }
            if !sres.succeeded { return "xmark.octagon.fill" }
            if abs(sres.flowRoutingErrorPct) > 5.0 { return "exclamationmark.triangle.fill" }
            return "drop.fill"
        }
        guard let res = state.results else { return "drop" }
        if !res.succeeded { return "xmark.octagon.fill" }
        if !res.warnings.isEmpty { return "exclamationmark.triangle.fill" }
        return "drop.fill"
    }

    private var runStatusColor: Color {
        if state.engineMode == .swmm {
            guard let sres = state.swmmResults else { return .secondary }
            if !sres.succeeded { return .red }
            if abs(sres.flowRoutingErrorPct) > 5.0 { return .orange }
            return .teal
        }
        guard let res = state.results else { return .secondary }
        if !res.succeeded { return .red }
        if !res.warnings.isEmpty { return .orange }
        return .blue
    }
}
