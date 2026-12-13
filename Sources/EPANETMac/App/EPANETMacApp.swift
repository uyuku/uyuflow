import SwiftUI
import AppKit
import EPANETCore

final class EPANETAppDelegate: NSObject, NSApplicationDelegate {
    weak var appState: AppState?
    private var escMonitor: Any?

    func applicationDidFinishLaunching(_ notification: Notification) {
        FileManager.default.changeCurrentDirectoryPath(NSTemporaryDirectory())
        NSApp.setActivationPolicy(.regular)
        NSApp.activate(ignoringOtherApps: true)

        escMonitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
            if event.keyCode == 53 { // Esc
                // Only intercept Esc when no modal sheet is handling it or to dismiss SwiftUI sheet/tool
                if let state = self?.appState {
                    Task { @MainActor in
                        state.handleEscapeKey()
                    }
                    return nil
                }
            }
            if event.keyCode == 36 || event.keyCode == 76 { // Return or Numpad Enter
                let mods = event.modifierFlags.intersection([.command, .option, .control])
                if mods.isEmpty,
                   let state = self?.appState,
                   !(NSApp.keyWindow?.firstResponder is NSTextView),
                   !(NSApp.keyWindow?.firstResponder is NSTextField) {
                    let handled = MainActor.assumeIsolated { () -> Bool in
                        guard state.activeSheet == nil,
                              state.engineMode == .swmm,
                              state.activeTool == .addSubcatchment,
                              state.pendingSubcatchmentVertices.count >= 3 else { return false }
                        state.finishPendingSubcatchment()
                        return true
                    }
                    if handled { return nil }
                }
            }
            if event.keyCode == 51 || event.keyCode == 117 { // Backspace (⌫) or Forward Delete (⌦)
                let mods = event.modifierFlags.intersection([.command, .option, .control])
                if mods.isEmpty,
                   let state = self?.appState,
                   !(NSApp.keyWindow?.firstResponder is NSTextView),
                   !(NSApp.keyWindow?.firstResponder is NSTextField) {
                    let handled = MainActor.assumeIsolated { () -> Bool in
                        guard state.activeSheet == nil, state.hasSelection else { return false }
                        state.deleteSelected()
                        return true
                    }
                    if handled { return nil }
                }
            }
            return event
        }
    }

    deinit {
        if let m = escMonitor { NSEvent.removeMonitor(m) }
    }

    func application(_ application: NSApplication, open urls: [URL]) {
        guard let first = urls.first else { return }
        Task { @MainActor in
            self.appState?.openFile(url: first, autoRun: false)
        }
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        true
    }
}

@main
struct EPANETMacApp: App {
    @NSApplicationDelegateAdaptor(EPANETAppDelegate.self) private var appDelegate
    @StateObject private var state = AppState()

    var body: some Scene {
        WindowGroup {
            MainWorkspaceView(state: state)
                .frame(minWidth: 1020, minHeight: 660)
                .onAppear {
                    appDelegate.appState = state
                }
                .navigationTitle(state.windowTitle)
        }
        .defaultSize(width: 1360, height: 860)
        .commands {
            CommandGroup(replacing: .appSettings) {
                Button("Map & API Settings...") { state.activeSheet = .mapAPISettings }
                    .keyboardShortcut(",", modifiers: .command)
            }

            // 1. FILE MENU (Exact EPANET 2.2 Order + New Chooser & KML/KMZ Import/Export)
            CommandGroup(replacing: .newItem) {
                Button("New...") { state.activeSheet = .newProjectChooser }
                    .keyboardShortcut("n", modifiers: .command)
                Button("Open...") { state.openPanelAndLoad() }
                    .keyboardShortcut("o", modifiers: .command)
                Menu("Open Sample Network") {
                    ForEach(state.epanetSampleURLs(), id: \.self) { url in
                        Button("EPANET: \(url.lastPathComponent)") {
                            state.openFile(url: url, autoRun: true)
                        }
                    }
                    Divider()
                    ForEach(state.swmmSampleURLs(), id: \.self) { url in
                        Button("SWMM: \(url.lastPathComponent)") {
                            state.openFile(url: url, autoRun: true)
                        }
                    }
                    Button("SWMM: Sample Gravity Sewer (Built-in)") {
                        state.openSampleSWMM()
                    }
                }
                Divider()
                Button("Save") { state.saveProject() }
                    .keyboardShortcut("s", modifiers: .command)
                Button("Save As...") { state.saveProjectAs() }
                    .keyboardShortcut("s", modifiers: [.command, .shift])
                Divider()
                Menu("Import") {
                    Button("Network (.inp / .net)...") { state.openPanelAndLoad() }
                    Button("AutoCAD DXF (.dxf)...") { state.activeSheet = .dxfImport }
                    Button("KML / KMZ (Google Earth)...") { state.activeSheet = .kmlImport }
                    Button("GeoPackage (.gpkg)...") { state.importGeoPackagePanel() }
                    Button("Auto-Build from Map Area (OSM)...") { state.activeSheet = .mapAreaAutoBuild }
                        .keyboardShortcut("m", modifiers: [.command, .shift])
                    Button("Backdrop Image...") { state.loadBackdropImagePanel() }
                }
                Menu("Export") {
                    Button("Network (.inp)...") { state.saveProjectAs() }
                    Button("Map Image (.png)...") { state.exportMapPNG() }
                    Divider()
                    Button("AutoCAD DXF (.dxf)...") { state.activeSheet = .dxfExport }
                        .keyboardShortcut("d", modifiers: [.command, .shift])
                    Button("KML / KMZ (Google Earth)...") { state.activeSheet = .kmlExport }
                    Button("GeoJSON (.geojson)...") { state.exportGeoJSONPanel() }
                    Button("GeoPackage (.gpkg)...") { state.exportGeoPackagePanel() }
                    Button("Results Table (.csv)...") { state.exportResultsCSVPanel() }
                    Button("WNTR Python Script (.py)...") { state.exportWNTRScriptPanel() }
                    Divider()
                    Button("Export for AI / LLM (.zip)...") { state.activeSheet = .aiExport }
                        .keyboardShortcut("e", modifiers: [.command, .shift])
                }
                Divider()
                Button("Print Map...") { state.printMap() }
                    .keyboardShortcut("p", modifiers: .command)
            }

            // 2. EDIT MENU (Exact EPANET 2.2 Order + Reverse Link)
            CommandGroup(replacing: .undoRedo) {
                Button("Undo") { state.undo() }
                    .keyboardShortcut("z", modifiers: .command)
                    .disabled(!state.canUndo)
                Button("Redo") { state.redo() }
                    .keyboardShortcut("z", modifiers: [.command, .shift])
                    .disabled(!state.canRedo)
            }
            CommandGroup(replacing: .pasteboard) {
                Button("Copy To Clipboard (Map)") { state.copyMapToClipboard() }
                    .keyboardShortcut("c", modifiers: [.command, .shift])
                Divider()
                Button("Select Object") { state.activeTool = .selectObject }
                Button("Select Vertex") { state.activeTool = .selectVertex }
                Button("Select Region") { state.activeTool = .selectRegion }
                Button("Select All") { state.selectAll() }
                    .keyboardShortcut("a", modifiers: .command)
                Button("Group Edit...") { state.activeSheet = .groupEdit }
                Button("Reverse Link Direction") { state.reverseSelectedLink() }
                    .disabled(state.selectedLinkID == nil)
                Divider()
                Button("Delete Selected") { state.deleteSelected() }
                    .keyboardShortcut(.delete, modifiers: .command)
                    .disabled(!state.hasSelection)
            }

            // 3. VIEW MENU (Merged into macOS system View menu so View does not appear twice)
            CommandGroup(replacing: .toolbar) {
                Button("Dimensions...") { state.activeSheet = .mapDimensions }
                Menu("Backdrop") {
                    Button("Load...") { state.loadBackdropImagePanel() }
                    Button("Unload") {
                        state.backdropImage = nil
                        state.mutateModel { $0.backdrop.file = "" }
                    }
                    .disabled(state.backdropImage == nil)
                    Toggle("Show Backdrop Image", isOn: $state.showBackdropImage)
                    Divider()
                    Picker("Map Underlay", selection: $state.mapUnderlayMode) {
                        ForEach(MapUnderlayMode.allCases) { m in Text(m.rawValue).tag(m) }
                    }
                }
                Divider()
                Button("Pan") { state.activeTool = .pan }
                Button("Zoom In") { state.zoomBy(1.3) }
                    .keyboardShortcut("+", modifiers: .command)
                Button("Zoom Out") { state.zoomBy(1.0 / 1.3) }
                    .keyboardShortcut("-", modifiers: .command)
                Button("Full Extent") { state.requestFullExtent() }
                    .keyboardShortcut("0", modifiers: .command)
                Divider()
                Button("Find...") { state.activeSheet = .find }
                    .keyboardShortcut("f", modifiers: .command)
                Button("Query...") { state.activeSheet = .query }
                Toggle("Overview Map", isOn: $state.showOverviewMap)
                Menu("Legends") {
                    Toggle("Node Legend", isOn: $state.showNodeLegend)
                    Toggle("Link Legend", isOn: $state.showLinkLegend)
                    Toggle("Time Legend", isOn: $state.showTimeLegend)
                }
                Menu("Toolbars") {
                    Toggle("Standard", isOn: $state.showStandardToolbar)
                    Toggle("Map", isOn: $state.showMapToolbar)
                }
                Toggle("Status Bar", isOn: $state.showStatusBar)
                Divider()
                Button("Options...") { state.activeSheet = .mapDisplayOptions }
            }

            // 4. PROJECT MENU (Exact EPANET 2.2 Order + Network Review & Flow Trace)
            CommandMenu("Project") {
                Button("Summary...") { state.activeSheet = .projectSummary }
                Button("Defaults...") { state.activeSheet = .projectDefaults }
                Button("Analysis Options...") { state.activeSheet = .analysisOptions(initialTab: 0) }
                Divider()
                Button("Run Analysis") { state.runAnalysis(showPopup: true) }
                    .keyboardShortcut("r", modifiers: .command)
                Button("Network Review & Checks...") { state.activeSheet = .networkReview }
                    .keyboardShortcut("k", modifiers: [.command, .shift])
                Button("Auto-Design Network (\(state.designStandard.shortName))") { state.runAutoDesign(showPopup: true) }
                    .keyboardShortcut("d", modifiers: [.command, .option])
                    .disabled(!state.hasAnyNodes || state.isAutoDesigning)
                Menu("Flow & Topology Trace") {
                    Button("Trace Upstream") { state.runTrace(direction: .upstream) }
                    Button("Trace Downstream") { state.runTrace(direction: .downstream) }
                    Button("Trace Connected Zone") { state.runTrace(direction: .connected) }
                    Divider()
                    Button("Clear Trace Highlight") { state.clearTrace() }
                        .disabled(state.activeTrace == nil)
                }
                Divider()
                Button("Auto-Build Network from Map Area...") { state.activeSheet = .mapAreaAutoBuild }
                Button("Fetch Elevations from Map") { state.fetchAllElevationsFromMap() }
                Button("Resilience & Pipe Criticality...") { state.activeSheet = .resilienceAnalyzer }
                    .disabled(state.engineMode == .swmm)
                Button("Fire-Flow Compliance Check...") { state.activeSheet = .fireFlowCompliance }
                    .disabled(state.engineMode == .swmm)
            }

            // 5. REPORT MENU (Exact EPANET 2.2 Order)
            CommandMenu("Report") {
                Button("Status") { state.activeSheet = .statusReport }
                Button("Energy") { state.activeSheet = .energyReport }
                Divider()
                Button("Graph...") { state.activeSheet = .graphDialog }
                Button("Table...") { state.activeSheet = .tableDialog }
            }

            // 6. WINDOW EXTRAS
            CommandGroup(after: .windowArrangement) {
                Divider()
                Toggle("Show Browser", isOn: $state.showBrowser)
                Toggle("Show Property Editor", isOn: $state.showPropertyEditor)
                Button("Reset Workspace Layout") {
                    state.showStandardToolbar = true
                    state.showMapToolbar = true
                    state.showStatusBar = true
                    state.showBrowser = true
                    state.showPropertyEditor = true
                    state.requestFullExtent()
                }
            }

            // 7. HELP MENU
            CommandGroup(replacing: .help) {
                Button("EPANET Help Topics & Shortcuts") { state.activeSheet = .helpReference }
                Button("About uyuflow") { state.activeSheet = .about }
            }
        }
    }
}

struct MainWorkspaceView: View {
    @ObservedObject var state: AppState

    var body: some View {
        VStack(spacing: 0) {
            EPANETToolbarsView(state: state)

            HSplitView {
                if state.engineMode == .swmm {
                    SWMMCanvasView(state: state)
                        .frame(minWidth: 520, maxWidth: .infinity, maxHeight: .infinity)
                    if state.showBrowser || state.showPropertyEditor {
                        SWMMBrowserAndInspectorView(state: state)
                            .frame(minWidth: 270, idealWidth: 300, maxWidth: 360, maxHeight: .infinity)
                    }
                } else {
                    NetworkCanvasView(state: state)
                        .frame(minWidth: 520, maxWidth: .infinity, maxHeight: .infinity)
                    if state.showBrowser || state.showPropertyEditor {
                        BrowserAndInspectorView(state: state)
                            .frame(minWidth: 270, idealWidth: 300, maxWidth: 360, maxHeight: .infinity)
                    }
                }
            }

            if state.showStatusBar {
                Divider()
                EPANETStatusBarView(state: state)
            }
        }
        .sheet(item: $state.activeSheet) { sheet in
            sheetView(for: sheet)
        }
        .alert(state.alertTitle, isPresented: $state.showingAlert) {
            Button("OK", role: .cancel) {}
        } message: {
            Text(state.alertMessage)
        }
        .onKeyPress(.escape) {
            if state.pendingLinkStartNode != nil {
                state.pendingLinkStartNode = nil
                state.pendingLinkVertices.removeAll()
                return .handled
            }
            state.activeTool = .selectObject
            return .handled
        }
    }

    @ViewBuilder
    private func sheetView(for sheet: ActiveSheet) -> some View {
        switch sheet {
        case .newProjectChooser:
            NewProjectChooserSheet(state: state)
        case .analysisOptions(let tab):
            if state.engineMode == .swmm {
                SWMMAnalysisOptionsSheet(state: state)
            } else {
                AnalysisOptionsSheet(state: state, initialTab: tab)
            }
        case .projectDefaults:
            ProjectDefaultsSheet(state: state)
        case .projectSummary:
            ProjectSummarySheet(state: state)
        case .mapDimensions:
            MapDimensionsSheet(state: state)
        case .mapDisplayOptions:
            MapDisplayOptionsSheet(state: state)
        case .find:
            FindDialogSheet(state: state)
        case .query:
            QueryDialogSheet(state: state)
        case .groupEdit:
            GroupEditSheet(state: state)
        case .patternEditor(let id):
            PatternEditorSheet(state: state, initialID: id)
        case .curveEditor(let id):
            CurveEditorSheet(state: state, initialID: id)
        case .controlsEditor(let isRules):
            ControlsEditorSheet(state: state, isRules: isRules)
        case .statusReport:
            StatusReportSheet(state: state)
        case .energyReport:
            EnergyReportSheet(state: state)
        case .graphDialog:
            GraphDialogSheet(state: state)
        case .tableDialog:
            TableDialogSheet(state: state)
        case .kmlImport:
            KMLImportSheet(state: state)
        case .kmlExport:
            KMLExportSheet(state: state)
        case .dxfExport:
            DXFExportSheet(state: state)
        case .elevationFetch:
            ElevationFetchSheet(state: state)
        case .dxfImport:
            DXFImportSheet(state: state)
        case .mapAreaAutoBuild:
            MapAreaAutoBuildSheet(state: state)
        case .resilienceAnalyzer:
            ResilienceAnalyzerSheet(state: state)
        case .fireFlowCompliance:
            FireFlowComplianceSheet(state: state)
        case .networkReview:
            NetworkReviewSheet(state: state)
        case .liftStation(let targetID, let targetKind):
            LiftStationSheet(state: state, initialTargetID: targetID, initialTargetKind: targetKind)
        case .aiExport:
            AIExportSheet(state: state)
        case .mapAPISettings:
            MapAPISettingsSheet()
        case .helpReference:
            HelpReferenceSheet()
        case .about:
            AboutEPANETSheet()
        }
    }
}
