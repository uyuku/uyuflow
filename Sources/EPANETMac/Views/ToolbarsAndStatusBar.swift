import SwiftUI
import EPANETCore

/// Exact classic EPANET 2.2 Standard Toolbar + Map Toolbar (native macOS styling).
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

    // Standard Toolbar: New, Open, Save, Print | Copy, Delete | Find, Run Analysis, Query, Graph, Table, Options | Export KML
    private var standardToolbar: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 4) {
                toolbarBtn("doc", help: "New Project — Choose EPANET or SWMM (⌘N)") { state.activeSheet = .newProjectChooser }
                toolbarBtn("folder", help: "Open .inp File (⌘O)") { state.openPanelAndLoad() }
                toolbarBtn("square.and.arrow.down", help: "Save Project (⌘S)") { state.saveProject() }
                toolbarBtn("printer", help: "Print Map (⌘P)") { state.printMap() }

                Divider().frame(height: 18).padding(.horizontal, 4)

                toolbarBtn("doc.on.doc", help: "Copy Map to Clipboard") { state.copyMapToClipboard() }
                toolbarBtn("trash", help: "Delete Selected Element (⌘⌫)") { state.deleteSelected() }
                    .disabled(state.selectedElement == nil && state.regionSelectedNodes.isEmpty && state.regionSelectedLinks.isEmpty)

                Divider().frame(height: 18).padding(.horizontal, 4)

                toolbarBtn("magnifyingglass", help: "Find Node or Link (⌘F)") { state.activeSheet = .find }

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
                .help("Run Hydraulic & Water Quality Analysis (⌘R)")

                toolbarBtn("questionmark.diamond", help: "Query Map") { state.activeSheet = .query }
                toolbarBtn("chart.xyaxis.line", help: "Graph Report") { state.activeSheet = .graphDialog }
                toolbarBtn("tablecells", help: "Table Report") { state.activeSheet = .tableDialog }
                toolbarBtn("doc.text", help: "Status Report") { state.activeSheet = .statusReport }
                toolbarBtn("slider.horizontal.3", help: "Map Display Options") { state.activeSheet = .mapDisplayOptions }

                Divider().frame(height: 18).padding(.horizontal, 4)

                Menu {
                    Button("Import KML / KMZ (Google Earth)...") { state.activeSheet = .kmlImport }
                    Button("Export KML / KMZ (Google Earth)...") { state.activeSheet = .kmlExport }
                } label: {
                    HStack(spacing: 4) {
                        Image(systemName: "globe.europe.africa.fill")
                            .foregroundStyle(.blue)
                        Text("KML / KMZ")
                            .font(.system(size: 11, weight: .medium))
                    }
                    .padding(.horizontal, 7)
                    .padding(.vertical, 4)
                    .background(Color.blue.opacity(0.10), in: RoundedRectangle(cornerRadius: 5))
                }
                .menuStyle(.borderlessButton)
                .fixedSize()
                .help("Import or Export Google Earth KML / KMZ")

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

                Spacer(minLength: 8)
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 5)
        }
    }

    // Map Toolbar: Select Object, Select Vertex, Select Region, Pan, Zoom In, Zoom Out, Full Extent | Add Junction, Reservoir, Tank, Pipe, Pump, Valve, Label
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
                toolToggle(.addLabel, tint: .secondary)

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
                .help("Toggle Apple MapKit Satellite/Street Underlay")

                if state.mapUnderlayMode != .none {
                    Toggle("Auto-Alt", isOn: $state.autoFetchElevationOnMap)
                        .toggleStyle(.checkbox)
                        .controlSize(.small)
                        .help("Automatically fetch ground elevation (altitude) when placing nodes on Apple Maps")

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
                    .disabled(state.isFetchingElevations || state.model.allNodeIDs.isEmpty)
                    .help("Fetch terrain elevations for all nodes from Open-Meteo Copernicus DEM")
                }

                if state.pendingLinkStartNode != nil {
                    HStack(spacing: 4) {
                        Text("Drawing \(state.activeTool.rawValue.replacingOccurrences(of: "Add ", with: "")) from \(state.pendingLinkStartNode!) — Click end node (Esc to cancel)")
                            .font(.caption)
                            .foregroundStyle(.orange)
                        Button("Cancel") {
                            state.pendingLinkStartNode = nil
                            state.pendingLinkVertices.removeAll()
                        }
                        .controlSize(.mini)
                    }
                    .padding(.leading, 8)
                }

                Spacer(minLength: 8)
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 4)
        }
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
        .help(tool.rawValue)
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
            .help("Toggle automatic pipe length computation from coordinates")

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

            // Run status indicator (classic EPANET faucet/status light)
            HStack(spacing: 5) {
                Image(systemName: runStatusIcon)
                    .foregroundStyle(runStatusColor)
                    .font(.system(size: 11))
                Text(state.lastRunMessage)
                    .font(.system(size: 11))
                    .lineLimit(1)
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

    private var runStatusIcon: String {
        guard let res = state.results else { return "drop" }
        if !res.succeeded { return "xmark.octagon.fill" }
        if !res.warnings.isEmpty { return "exclamationmark.triangle.fill" }
        return "drop.fill"
    }

    private var runStatusColor: Color {
        guard let res = state.results else { return .secondary }
        if !res.succeeded { return .red }
        if !res.warnings.isEmpty { return .orange }
        return .blue
    }
}
