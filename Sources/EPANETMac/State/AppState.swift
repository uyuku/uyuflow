import SwiftUI
import AppKit
import UniformTypeIdentifiers
import EPANETCore

public enum MapTool: String, CaseIterable, Identifiable {
    case selectObject = "Select Object"
    case selectVertex = "Select Vertex"
    case selectRegion = "Select Region"
    case pan = "Pan"
    case zoomIn = "Zoom In"
    case zoomOut = "Zoom Out"
    case addJunction = "Add Junction"
    case addReservoir = "Add Reservoir"
    case addTank = "Add Tank"
    case addPipe = "Add Pipe"
    case addPump = "Add Pump"
    case addValve = "Add Valve"
    case addSubcatchment = "Add Subcatchment"
    case addLabel = "Add Label"

    public var id: String { rawValue }

    public var systemImage: String {
        switch self {
        case .selectObject: return "cursorarrow"
        case .selectVertex: return "point.topleft.down.to.point.bottomright.curvepath"
        case .selectRegion: return "rectangle.dashed"
        case .pan: return "hand.raised"
        case .zoomIn: return "plus.magnifyingglass"
        case .zoomOut: return "minus.magnifyingglass"
        case .addJunction: return "circle.fill"
        case .addReservoir: return "water.waves"
        case .addTank: return "cylinder.fill"
        case .addPipe: return "line.diagonal"
        case .addPump: return "fan.fill"
        case .addValve: return "arrowtriangle.left.and.line.vertical.and.arrowtriangle.right"
        case .addSubcatchment: return "pentagon"
        case .addLabel: return "textformat"
        }
    }
}

public enum DataBrowserCategory: String, CaseIterable, Identifiable {
    case junctions = "Junctions"
    case reservoirs = "Reservoirs"
    case tanks = "Tanks"
    case pipes = "Pipes"
    case pumps = "Pumps"
    case valves = "Valves"
    case labels = "Labels"
    case patterns = "Patterns"
    case curves = "Curves"
    case controls = "Controls"
    case options = "Options"

    public var id: String { rawValue }
}

public enum BrowserTab: String, CaseIterable, Identifiable {
    case data = "Data"
    case map = "Map"

    public var id: String { rawValue }
}

public enum MapUnderlayMode: String, CaseIterable, Identifiable {
    case none = "Schematic Only"
    case standard = "Apple Maps (Standard)"
    case hybrid = "Apple Maps (Hybrid)"
    case satellite = "Apple Maps (Satellite)"
    case openStreetMap = "OpenStreetMap"

    public var id: String { rawValue }

    public var usesAppleMapKit: Bool {
        switch self {
        case .standard, .hybrid, .satellite: return true
        case .none, .openStreetMap: return false
        }
    }
}

public enum ArrowStyle: String, CaseIterable, Identifiable {
    case none = "None"
    case open = "Open"
    case filled = "Filled"
    case fancy = "Fancy"

    public var id: String { rawValue }
}

public struct MapDisplayOptions: Equatable {
    public var nodeSize: Double = 5.5
    public var nodeSizeByValue: Bool = false
    public var nodeBorder: Bool = true
    public var linkWidth: Double = 2.4
    public var linkWidthByValue: Bool = false
    public var showNodeIDs: Bool = true
    public var showNodeValues: Bool = false
    public var showLinkIDs: Bool = false
    public var showLinkValues: Bool = false
    public var showMapLabels: Bool = true
    public var showSubcatchments: Bool = true
    public var hatchSubcatchments: Bool = true
    public var flowArrowStyle: ArrowStyle = .filled
    public var flowArrowSize: Double = 7.5
    public var showTankSymbols: Bool = true
    public var showPumpSymbols: Bool = true
    public var showValveSymbols: Bool = true
    public var darkCanvasBackground: Bool = (UserDefaults.standard.string(forKey: "AppleInterfaceStyle") == "Dark")
    public var fontSize: Double = 10.5
}

public enum QueryOperator: String, CaseIterable, Identifiable {
    case below = "Below"
    case equalTo = "Equal To"
    case above = "Above"

    public var id: String { rawValue }
}

public struct MapQuery: Equatable {
    public var targetIsNodes: Bool = true
    public var nodeParam: NodeParameter = .pressure
    public var linkParam: LinkParameter = .velocity
    public var op: QueryOperator = .below
    public var threshold: Double = 20.0
    public var isActive: Bool = false
}

public enum ActiveSheet: Identifiable {
    case newProjectChooser
    case analysisOptions(initialTab: Int)
    case projectDefaults
    case projectSummary
    case mapDimensions
    case mapDisplayOptions
    case find
    case query
    case groupEdit
    case patternEditor(patternID: String?)
    case curveEditor(curveID: String?)
    case controlsEditor(isRules: Bool)
    case statusReport
    case energyReport
    case graphDialog
    case tableDialog
    case kmlImport
    case kmlExport
    case dxfImport
    case dxfExport
    case mapAreaAutoBuild
    case resilienceAnalyzer
    case fireFlowCompliance
    case networkReview
    case aiExport
    case mapAPISettings
    case helpReference
    case about

    public var id: String {
        switch self {
        case .newProjectChooser: return "new-chooser"
        case .analysisOptions(let t): return "options-\(t)"
        case .projectDefaults: return "defaults"
        case .projectSummary: return "summary"
        case .mapDimensions: return "dimensions"
        case .mapDisplayOptions: return "mapopts"
        case .find: return "find"
        case .query: return "query"
        case .groupEdit: return "groupedit"
        case .patternEditor(let id): return "pattern-\(id ?? "new")"
        case .curveEditor(let id): return "curve-\(id ?? "new")"
        case .controlsEditor(let r): return "controls-\(r)"
        case .statusReport: return "status"
        case .energyReport: return "energy"
        case .graphDialog: return "graph"
        case .tableDialog: return "table"
        case .kmlImport: return "kml-import"
        case .kmlExport: return "kml"
        case .dxfImport: return "dxf-import"
        case .dxfExport: return "dxf"
        case .mapAreaAutoBuild: return "map-area-auto-build"
        case .resilienceAnalyzer: return "resilience"
        case .fireFlowCompliance: return "fire-flow"
        case .networkReview: return "network-review"
        case .aiExport: return "ai-export"
        case .mapAPISettings: return "map-api-settings"
        case .helpReference: return "help"
        case .about: return "about"
        }
    }
}

@MainActor
public final class AppState: ObservableObject {
    // Engine Mode (EPANET vs SWMM)
    @Published public var engineMode: ProjectEngineMode = .epanet

    // Document & Model (EPANET)
    @Published public var model: NetworkModel = NetworkModel()
    @Published public var currentFileURL: URL? = nil
    @Published public var isDirty: Bool = false

    // Document & Model (SWMM)
    @Published public var swmmModel: SWMMModel = SWMMModel.sampleGravitySewer()
    @Published public var swmmResults: SWMMSimulationResults? = nil
    @Published public var swmmSelection: SWMMSelection? = nil
    @Published public var swmmNodeParam: SWMMNodeParameter = .depth
    @Published public var swmmLinkParam: SWMMLinkParameter = .capacity
    @Published public var swmmUndoStack: [SWMMModel] = []
    @Published public var swmmRedoStack: [SWMMModel] = []
    @Published public var showSWMM2DMesh: Bool = true
    @Published public var lastSWMMAutoDesignResult: SWMMAutoDesignResult? = nil
    @Published public var lastEPANETAutoDesignResult: EPANETAutoDesignResult? = nil

    public var infeasibleSWMMConduitIDs: Set<String> {
        lastSWMMAutoDesignResult?.infeasibleConduitIDs ?? []
    }

    public var groundFitReviewSWMMNodeIDs: Set<String> {
        lastSWMMAutoDesignResult?.groundFitReviewNodeIDs ?? []
    }

    public var directionConflictSWMMConduitIDs: Set<String> {
        if let r = lastSWMMAutoDesignResult {
            return Set(r.rawGroundClimbingConduitIDs)
        }
        return Set(NetworkReviewer.analyzeRawTerrainOrientation(model: swmmModel).climbingConduitIDs)
    }

    public var rawTerrainBasinSWMMNodeIDs: Set<String> {
        if let r = lastSWMMAutoDesignResult {
            return r.rawTerrainBasinNodeIDs
        }
        return Set(NetworkReviewer.analyzeRawTerrainOrientation(model: swmmModel).basins.map(\.nodeID))
    }

    // Undo / Redo
    @Published public var undoStack: [NetworkModel] = []
    @Published public var redoStack: [NetworkModel] = []

    // Simulation
    @Published public var results: SimulationResults? = nil
    @Published public var isRunningSimulation: Bool = false
    @Published public var isAutoDesigning: Bool = false
    @Published public var designStandard: DesignStandard = .ilbank
    @Published public var currentPeriod: Int = 0
    @Published public var isPlaying: Bool = false
    @Published public var playbackInterval: Double = 0.6
    @Published public var lastRunMessage: String = "Not Run"

    // Selection, Tracing & Review
    @Published public var activeTool: MapTool = .selectObject
    @Published public var selectedElement: ElementSelection? = nil
    @Published public var regionSelectedNodes: Set<String> = []
    @Published public var regionSelectedLinks: Set<String> = []
    @Published public var pendingLinkStartNode: String? = nil
    @Published public var pendingLinkVertices: [Point2D] = []
    @Published public var pendingSubcatchmentVertices: [Point2D] = []
    @Published public var activeTrace: NetworkTraceResult? = nil
    @Published public var lastReviewReport: NetworkReviewReport? = nil

    // Browser & Map Styling
    @Published public var browserTab: BrowserTab = .data
    @Published public var dataCategory: DataBrowserCategory = .junctions
    @Published public var nodeMapParameter: NodeParameter = .pressure
    @Published public var linkMapParameter: LinkParameter = .velocity
    @Published public var mapOptions: MapDisplayOptions = MapDisplayOptions()
    @Published public var mapQuery: MapQuery = MapQuery()

    // View Chrome Toggles (exact EPANET View menu)
    @Published public var showStandardToolbar: Bool = true
    @Published public var showMapToolbar: Bool = true
    @Published public var showStatusBar: Bool = true
    @Published public var showBrowser: Bool = true
    @Published public var showPropertyEditor: Bool = true
    @Published public var showNodeLegend: Bool = true
    @Published public var showLinkLegend: Bool = true
    @Published public var showTimeLegend: Bool = true
    @Published public var showOverviewMap: Bool = false

    // Canvas Viewport Transform
    @Published public var zoomScale: Double = 1.0
    @Published public var panOffset: CGSize = .zero
    @Published public var fitRequestToken: Int = 0
    @Published public var mapZoomRequest: (token: Int, factor: Double) = (0, 1.0)
    @Published public var cursorWorldCoord: Point2D = Point2D(x: 0, y: 0)
    @Published public var centerOnWorldPoint: Point2D? = nil

    // Backdrop Image & MapKit Underlay
    @Published public var backdropImage: NSImage? = nil
    @Published public var showBackdropImage: Bool = true
    @Published public var mapUnderlayMode: MapUnderlayMode = .none
    @Published public var projectCRS: CRSDefinition = .wgs84
    @Published public var lastExtractedOSMData: OSMExtractedData? = nil
    @Published public var autoFetchElevationOnMap: Bool = true
    @Published public var isFetchingElevations: Bool = false

    // Active Sheet & Alerts
    @Published public var activeSheet: ActiveSheet? = nil
    @Published public var alertTitle: String = ""
    @Published public var alertMessage: String = ""
    @Published public var showingAlert: Bool = false

    // Snapshot export callback
    public var captureCanvasPNG: (() -> Data?)?

    private var playTimer: Timer?

    public init() {
        loadInitialSampleIfAvailable()
        activeSheet = .newProjectChooser
    }

    public var windowTitle: String {
        let prefix = engineMode == .epanet ? "EPANET 2.3" : "SWMM 5.2"
        let name = currentFileURL?.lastPathComponent ?? "Untitled.inp"
        return "uyuflow • \(prefix) — \(name)\(isDirty ? " •" : "")"
    }

    public var canUndo: Bool {
        engineMode == .swmm ? !swmmUndoStack.isEmpty : !undoStack.isEmpty
    }

    public var canRedo: Bool {
        engineMode == .swmm ? !swmmRedoStack.isEmpty : !redoStack.isEmpty
    }

    public var hasSelection: Bool {
        if engineMode == .swmm {
            return swmmSelection != nil || !regionSelectedNodes.isEmpty || !regionSelectedLinks.isEmpty
        }
        return selectedElement != nil || !regionSelectedNodes.isEmpty || !regionSelectedLinks.isEmpty
    }

    public var selectedLinkID: String? {
        if engineMode == .swmm {
            guard let s = swmmSelection, s.kind.isLink else { return nil }
            return s.id
        }
        guard let s = selectedElement, s.kind.isLink else { return nil }
        return s.id
    }

    public var hasAnyNodes: Bool {
        engineMode == .swmm ? !swmmModel.allNodeIDs.isEmpty : !model.allNodeIDs.isEmpty
    }

    public var isGeoreferencedCRS: Bool {
        if case let .localAnchor(_, _, lat, lon, _, _) = projectCRS,
           abs(lat - 39.9208) < 1e-4 && abs(lon - 32.8541) < 1e-4 {
            return false
        }
        return true
    }

    // MARK: - Sample Loading

    public func sampleURLs() -> [URL] {
        var urls: [URL] = []
        if let bundleSamples = Bundle.main.resourceURL?.appendingPathComponent("Samples"),
           let items = try? FileManager.default.contentsOfDirectory(at: bundleSamples, includingPropertiesForKeys: nil) {
            urls.append(contentsOf: items.filter { $0.pathExtension.lowercased() == "inp" })
        }
        if urls.isEmpty {
            // Development fallback relative to repo root
            let cwdSamples = URL(fileURLWithPath: FileManager.default.currentDirectoryPath)
                .appendingPathComponent("Resources/Samples")
            if let items = try? FileManager.default.contentsOfDirectory(at: cwdSamples, includingPropertiesForKeys: nil) {
                urls.append(contentsOf: items.filter { $0.pathExtension.lowercased() == "inp" })
            }
        }
        return urls.sorted { $0.lastPathComponent < $1.lastPathComponent }
    }

    public func epanetSampleURLs() -> [URL] {
        sampleURLs().filter { !SWMMINPCodec.isSWMMINP(url: $0) }
    }

    public func swmmSampleURLs() -> [URL] {
        sampleURLs().filter { SWMMINPCodec.isSWMMINP(url: $0) }
    }

    private func loadInitialSampleIfAvailable() {
        if let net1 = sampleURLs().first(where: { $0.lastPathComponent == "Net1.inp" }) {
            openFile(url: net1, autoRun: true)
        } else {
            newProject()
        }
    }

    // MARK: - Undo / Redo & Mutation

    public func mutateModel(_ mutation: (inout NetworkModel) -> Void) {
        undoStack.append(model)
        if undoStack.count > 60 { undoStack.removeFirst() }
        redoStack.removeAll()
        mutation(&model)
        isDirty = true
    }

    public func mutateSWMM(_ mutation: (inout SWMMModel) -> Void) {
        swmmUndoStack.append(swmmModel)
        if swmmUndoStack.count > 60 { swmmUndoStack.removeFirst() }
        swmmRedoStack.removeAll()
        mutation(&swmmModel)
        isDirty = true
    }

    public func undo() {
        if engineMode == .swmm {
            guard let prev = swmmUndoStack.popLast() else { return }
            swmmRedoStack.append(swmmModel)
            swmmModel = prev
            isDirty = true
            return
        }
        guard let prev = undoStack.popLast() else { return }
        redoStack.append(model)
        model = prev
        isDirty = true
    }

    public func redo() {
        if engineMode == .swmm {
            guard let next = swmmRedoStack.popLast() else { return }
            swmmUndoStack.append(swmmModel)
            swmmModel = next
            isDirty = true
            return
        }
        guard let next = redoStack.popLast() else { return }
        undoStack.append(model)
        model = next
        isDirty = true
    }

    // MARK: - File Menu Actions

    public func newProject(mode: ProjectEngineMode = .epanet) {
        stopPlayback()
        engineMode = mode
        undoStack.removeAll()
        redoStack.removeAll()
        swmmUndoStack.removeAll()
        swmmRedoStack.removeAll()
        currentFileURL = nil
        results = nil
        swmmResults = nil
        lastSWMMAutoDesignResult = nil
        lastEPANETAutoDesignResult = nil
        selectedElement = nil
        swmmSelection = nil
        regionSelectedNodes.removeAll()
        regionSelectedLinks.removeAll()
        pendingLinkStartNode = nil
        pendingLinkVertices.removeAll()
        pendingSubcatchmentVertices.removeAll()
        activeTrace = nil
        lastReviewReport = nil
        lastExtractedOSMData = nil
        currentPeriod = 0
        isDirty = false
        if mode == .swmm {
            swmmModel = SWMMModel()
            lastRunMessage = "New Sewer & Drainage Project (SWMM 5.2)"
            projectCRS = CoordinateTransform.guessCRS(for: swmmModel)
        } else {
            backdropImage = nil
            model = NetworkModel.emptyProject(defaults: model.defaults)
            lastRunMessage = "New Water Supply Project (EPANET 2.3)"
            projectCRS = CoordinateTransform.guessCRS(for: model)
        }
        requestFullExtent()
    }

    public func openSampleSWMM() {
        stopPlayback()
        engineMode = .swmm
        swmmModel = SWMMModel.sampleGravitySewer()
        swmmResults = nil
        lastSWMMAutoDesignResult = nil
        swmmSelection = nil
        activeTrace = nil
        lastReviewReport = nil
        lastExtractedOSMData = nil
        currentFileURL = nil
        currentPeriod = 0
        isDirty = false
        projectCRS = CoordinateTransform.guessCRS(for: swmmModel)
        requestFullExtent()
        runAnalysis(showPopup: false)
    }

    public func openPanelAndLoad() {
        let panel = NSOpenPanel()
        panel.title = "Open EPANET (.inp / .net) or SWMM (.inp) Network"
        var types: [UTType] = [
            UTType(filenameExtension: "inp") ?? .plainText,
            UTType(filenameExtension: "net") ?? .data,
            .plainText
        ]
        if let dataType = UTType(filenameExtension: "net") {
            types.append(dataType)
        }
        panel.allowedContentTypes = types
        panel.allowsMultipleSelection = false
        if panel.runModal() == .OK, let url = panel.url {
            openFile(url: url, autoRun: false)
        }
    }

    public func openFile(url: URL, autoRun: Bool = false) {
        stopPlayback()
        if case .newProjectChooser = activeSheet {
            activeSheet = nil
        }
        do {
            let isBinaryNET = url.pathExtension.lowercased() == "net" || NETParser.isNETFile(url: url)
            if !isBinaryNET && SWMMINPCodec.isSWMMINP(url: url) {
                let parsed = try SWMMINPCodec().parse(url: url)
                engineMode = .swmm
                swmmUndoStack.removeAll()
                swmmRedoStack.removeAll()
                swmmModel = parsed
                currentFileURL = url
                swmmResults = nil
                lastSWMMAutoDesignResult = nil
                swmmSelection = nil
                activeTrace = nil
                lastReviewReport = nil
                lastExtractedOSMData = nil
                pendingLinkStartNode = nil
                pendingLinkVertices.removeAll()
                pendingSubcatchmentVertices.removeAll()
                currentPeriod = 0
                isDirty = false
                lastRunMessage = "Loaded SWMM \(url.lastPathComponent) — Ready to Run"
                projectCRS = CoordinateTransform.guessCRS(for: parsed)
                requestFullExtent()
                if autoRun { runAnalysis(showPopup: false) }
                return
            }

            let parsed = isBinaryNET ? try NETParser().parse(url: url) : try INPParser().parse(url: url)
            engineMode = .epanet
            backdropImage = nil
            undoStack.removeAll()
            redoStack.removeAll()
            model = parsed
            currentFileURL = url
            results = nil
            lastEPANETAutoDesignResult = nil
            selectedElement = nil
            regionSelectedNodes.removeAll()
            regionSelectedLinks.removeAll()
            activeTrace = nil
            lastReviewReport = nil
            lastExtractedOSMData = nil
            pendingLinkStartNode = nil
            pendingLinkVertices.removeAll()
            pendingSubcatchmentVertices.removeAll()
            currentPeriod = 0
            isDirty = false
            lastRunMessage = isBinaryNET
                ? "Imported EPANET binary \(url.lastPathComponent) — Ready to Run"
                : "Loaded \(url.lastPathComponent) — Ready to Run"
            projectCRS = CoordinateTransform.guessCRS(for: parsed)
            requestFullExtent()
            if autoRun {
                runAnalysis(showPopup: false)
            }
        } catch {
            presentAlert(title: "Failed to Open Network", message: error.localizedDescription)
        }
    }

    public func saveProject() {
        if let url = currentFileURL, url.pathExtension.lowercased() != "net" {
            do {
                if engineMode == .swmm {
                    try SWMMINPCodec().write(swmmModel, to: url)
                } else {
                    try INPWriter().write(model, to: url)
                }
                isDirty = false
                lastRunMessage = "Saved \(url.lastPathComponent)"
            } catch {
                presentAlert(title: "Save Failed", message: error.localizedDescription)
            }
        } else {
            saveProjectAs()
        }
    }

    public func saveProjectAs() {
        let panel = NSSavePanel()
        panel.title = engineMode == .swmm ? "Save SWMM Network As" : "Save EPANET Network As (.inp)"
        if let url = currentFileURL {
            let base = url.deletingPathExtension().lastPathComponent
            panel.nameFieldStringValue = "\(base).inp"
        } else {
            panel.nameFieldStringValue = engineMode == .swmm ? "SewerNetwork.inp" : "Network.inp"
        }
        panel.allowedContentTypes = [UTType(filenameExtension: "inp") ?? .plainText]
        if panel.runModal() == .OK, let url = panel.url {
            do {
                if engineMode == .swmm {
                    try SWMMINPCodec().write(swmmModel, to: url)
                } else {
                    try INPWriter().write(model, to: url)
                }
                currentFileURL = url
                isDirty = false
                lastRunMessage = "Saved \(url.lastPathComponent)"
            } catch {
                presentAlert(title: "Save Failed", message: error.localizedDescription)
            }
        }
    }

    public func loadBackdropImagePanel() {
        let panel = NSOpenPanel()
        panel.title = "Load Backdrop Map Image"
        panel.allowedContentTypes = [.image]
        if panel.runModal() == .OK, let url = panel.url, let img = NSImage(contentsOf: url) {
            backdropImage = img
            showBackdropImage = true
            mutateModel { $0.backdrop.file = url.path }
        }
    }

    public func exportMapPNG() {
        guard let data = captureCanvasPNG?() else {
            presentAlert(title: "Export Map", message: "Could not render map image.")
            return
        }
        let panel = NSSavePanel()
        panel.title = "Export Map Image"
        panel.nameFieldStringValue = (currentFileURL?.deletingPathExtension().lastPathComponent ?? "Network") + ".png"
        panel.allowedContentTypes = [.png]
        if panel.runModal() == .OK, let url = panel.url {
            do {
                try data.write(to: url)
            } catch {
                presentAlert(title: "Export Failed", message: error.localizedDescription)
            }
        }
    }

    public func printMap() {
        guard let data = captureCanvasPNG?(), let image = NSImage(data: data) else {
            presentAlert(title: "Print Map", message: "Could not render map for printing.")
            return
        }
        let imgView = NSImageView(frame: NSRect(origin: .zero, size: image.size))
        imgView.image = image
        imgView.imageScaling = .scaleProportionallyDown

        let printInfo = (NSPrintInfo.shared.copy() as? NSPrintInfo) ?? NSPrintInfo()
        printInfo.orientation = image.size.width >= image.size.height ? .landscape : .portrait
        printInfo.isHorizontallyCentered = true
        printInfo.isVerticallyCentered = true
        printInfo.scalingFactor = 1.0

        let op = NSPrintOperation(view: imgView, printInfo: printInfo)
        op.showsPrintPanel = true
        op.showsProgressPanel = true
        if let win = NSApp.keyWindow ?? NSApp.mainWindow {
            op.runModal(for: win, delegate: nil, didRun: nil, contextInfo: nil)
        } else {
            op.run()
        }
    }

    public func copyMapToClipboard() {
        guard let data = captureCanvasPNG?(), let img = NSImage(data: data) else { return }
        let pb = NSPasteboard.general
        pb.clearContents()
        pb.writeObjects([img])
        lastRunMessage = "Map copied to clipboard"
    }

    public func exportGeoJSONPanel() {
        let panel = NSSavePanel()
        panel.title = "Export GeoJSON"
        let defaultName = engineMode == .swmm ? "SWMM_Network" : "Network"
        panel.nameFieldStringValue = (currentFileURL?.deletingPathExtension().lastPathComponent ?? defaultName) + ".geojson"
        panel.allowedContentTypes = [UTType(filenameExtension: "geojson") ?? .json]
        if panel.runModal() == .OK, let url = panel.url {
            do {
                let data: Data
                if engineMode == .swmm {
                    data = try GeoJSONExporter().generateSWMMGeoJSON(
                        model: swmmModel,
                        results: swmmResults,
                        crs: projectCRS,
                        period: currentPeriod
                    )
                } else {
                    data = try GeoJSONExporter().generateGeoJSON(
                        model: model,
                        results: results,
                        crs: projectCRS,
                        period: currentPeriod
                    )
                }
                try data.write(to: url)
                lastRunMessage = "Exported \(url.lastPathComponent)"
            } catch {
                presentAlert(title: "GeoJSON Export Failed", message: error.localizedDescription)
            }
        }
    }

    public func exportGeoPackagePanel() {
        let panel = NSSavePanel()
        panel.title = "Export OGC GeoPackage (.gpkg)"
        let defaultName = engineMode == .swmm ? "SWMM_Network" : "Network"
        panel.nameFieldStringValue = (currentFileURL?.deletingPathExtension().lastPathComponent ?? defaultName) + ".gpkg"
        panel.allowedContentTypes = [UTType(filenameExtension: "gpkg") ?? .data]
        if panel.runModal() == .OK, let url = panel.url {
            do {
                let exporter = GeoPackageExporter()
                if engineMode == .swmm {
                    try exporter.exportSWMM(
                        model: swmmModel,
                        results: swmmResults,
                        crs: projectCRS,
                        period: currentPeriod,
                        to: url
                    )
                } else {
                    try exporter.exportEPANET(
                        model: model,
                        results: results,
                        crs: projectCRS,
                        period: currentPeriod,
                        to: url
                    )
                }
                lastRunMessage = "Exported GeoPackage \(url.lastPathComponent)"
            } catch {
                presentAlert(title: "GeoPackage Export Failed", message: error.localizedDescription)
            }
        }
    }

    public func importGeoPackagePanel() {
        let panel = NSOpenPanel()
        panel.title = "Import OGC GeoPackage (.gpkg)"
        panel.allowedContentTypes = [UTType(filenameExtension: "gpkg") ?? .data]
        panel.allowsMultipleSelection = false
        guard panel.runModal() == .OK, let url = panel.url else { return }
        do {
            let imported = try GeoPackageImporter().importGeoPackage(from: url, targetCRS: projectCRS)
            stopPlayback()
            switch imported.network {
            case .swmm(let m):
                engineMode = .swmm
                swmmUndoStack.removeAll()
                swmmRedoStack.removeAll()
                swmmModel = m
                swmmResults = nil
                lastSWMMAutoDesignResult = nil
                swmmSelection = nil
                projectCRS = CoordinateTransform.guessCRS(for: m)
            case .epanet(let m):
                engineMode = .epanet
                undoStack.removeAll()
                redoStack.removeAll()
                model = m
                results = nil
                lastEPANETAutoDesignResult = nil
                selectedElement = nil
                projectCRS = CoordinateTransform.guessCRS(for: m)
            }
            currentFileURL = nil
            activeTrace = nil
            lastReviewReport = nil
            currentPeriod = 0
            isDirty = true
            lastRunMessage = imported.summary
            requestFullExtent()
        } catch {
            presentAlert(title: "GeoPackage Import Failed", message: error.localizedDescription)
        }
    }

    public func exportWNTRScriptPanel() {
        let panel = NSSavePanel()
        panel.title = "Export WNTR Python Script"
        let baseName = currentFileURL?.deletingPathExtension().lastPathComponent ?? "Network"
        panel.nameFieldStringValue = "\(baseName)_wntr.py"
        panel.allowedContentTypes = [.pythonScript, .plainText]
        if panel.runModal() == .OK, let url = panel.url {
            let inpName = currentFileURL?.lastPathComponent ?? "\(baseName).inp"
            let script = WNTRScriptExporter().generateScript(inpFilename: inpName, model: model)
            do {
                try script.write(to: url, atomically: true, encoding: .utf8)
                lastRunMessage = "Exported \(url.lastPathComponent)"
            } catch {
                presentAlert(title: "Export Failed", message: error.localizedDescription)
            }
        }
    }

    public func exportResultsCSVPanel() {
        if engineMode == .swmm {
            guard let sres = swmmResults, sres.succeeded else {
                presentAlert(title: "No Results", message: "Run SWMM analysis first before exporting results CSV.")
                return
            }
            let panel = NSSavePanel()
            panel.title = "Export SWMM Results Table (CSV)"
            panel.nameFieldStringValue = "SWMM_results_\(sres.formattedTime(at: currentPeriod).replacingOccurrences(of: ":", with: "h")).csv"
            panel.allowedContentTypes = [.commaSeparatedText]
            if panel.runModal() == .OK, let url = panel.url {
                var lines = ["Type,ID,Depth,Head,Inflow,Flooding,Flow,Velocity,Fullness"]
                for id in sres.nodeIDs {
                    let d = sres.nodeValue(id: id, parameter: .depth, period: currentPeriod) ?? 0
                    let h = sres.nodeValue(id: id, parameter: .head, period: currentPeriod) ?? 0
                    let inf = sres.nodeValue(id: id, parameter: .inflow, period: currentPeriod) ?? 0
                    let fl = sres.nodeValue(id: id, parameter: .flooding, period: currentPeriod) ?? 0
                    lines.append(String(format: "Node,%@,%.4f,%.4f,%.4f,%.4f,,,", id, d, h, inf, fl))
                }
                for id in sres.linkIDs {
                    let fl = sres.linkValue(id: id, parameter: .flow, period: currentPeriod) ?? 0
                    let v = sres.linkValue(id: id, parameter: .velocity, period: currentPeriod) ?? 0
                    let cap = sres.linkValue(id: id, parameter: .capacity, period: currentPeriod) ?? 0
                    lines.append(String(format: "Link,%@,,,,,%.4f,%.4f,%.4f", id, fl, v, cap))
                }
                do {
                    try lines.joined(separator: "\n").write(to: url, atomically: true, encoding: .utf8)
                    lastRunMessage = "Exported \(url.lastPathComponent)"
                } catch {
                    presentAlert(title: "CSV Export Failed", message: error.localizedDescription)
                }
            }
            return
        }
        guard let res = results, res.succeeded else {
            presentAlert(title: "No Results", message: "Run hydraulic analysis first before exporting results CSV.")
            return
        }
        let panel = NSSavePanel()
        panel.title = "Export Results Table (CSV)"
        let baseName = currentFileURL?.deletingPathExtension().lastPathComponent ?? "Network"
        panel.nameFieldStringValue = "\(baseName)_results_\(res.formattedTime(at: currentPeriod).replacingOccurrences(of: ":", with: "h")).csv"
        panel.allowedContentTypes = [.commaSeparatedText]
        if panel.runModal() == .OK, let url = panel.url {
            var lines: [String] = ["Type,ID,Demand,Head,Pressure,Quality,Flow,Velocity,UnitHeadloss,FrictionFactor,ReactionRate,LinkQuality"]
            for id in res.nodeIDs {
                let d = res.nodeValue(id: id, parameter: .demand, period: currentPeriod, model: model) ?? 0
                let h = res.nodeValue(id: id, parameter: .head, period: currentPeriod, model: model) ?? 0
                let p = res.nodeValue(id: id, parameter: .pressure, period: currentPeriod, model: model) ?? 0
                let q = res.nodeValue(id: id, parameter: .quality, period: currentPeriod, model: model) ?? 0
                lines.append(String(format: "Node,%@,%.4f,%.4f,%.4f,%.4f,,,,,,", id, d, h, p, q))
            }
            for id in res.linkIDs {
                let fl = res.linkValue(id: id, parameter: .flow, period: currentPeriod, model: model) ?? 0
                let vel = res.linkValue(id: id, parameter: .velocity, period: currentPeriod, model: model) ?? 0
                let hl = res.linkValue(id: id, parameter: .unitHeadloss, period: currentPeriod, model: model) ?? 0
                let ff = res.linkValue(id: id, parameter: .frictionFactor, period: currentPeriod, model: model) ?? 0
                let rr = res.linkValue(id: id, parameter: .reactionRate, period: currentPeriod, model: model) ?? 0
                let lq = res.linkValue(id: id, parameter: .quality, period: currentPeriod, model: model) ?? 0
                lines.append(String(format: "Link,%@,,,,,%.4f,%.4f,%.4f,%.4f,%.4f,%.4f", id, fl, vel, hl, ff, rr, lq))
            }
            do {
                try lines.joined(separator: "\n").write(to: url, atomically: true, encoding: .utf8)
                lastRunMessage = "Exported \(url.lastPathComponent)"
            } catch {
                presentAlert(title: "CSV Export Failed", message: error.localizedDescription)
            }
        }
    }

    // MARK: - Simulation (Project -> Run Analysis)

    public func runAnalysis(showPopup: Bool = true) {
        guard !isRunningSimulation else { return }
        stopPlayback()
        isRunningSimulation = true

        if engineMode == .swmm {
            lastRunMessage = "Running SWMM 5.2 simulation..."
            let snapshot = swmmModel
            Task.detached(priority: .userInitiated) {
                let res = SWMMEngine().run(model: snapshot)
                await MainActor.run {
                    self.isRunningSimulation = false
                    self.swmmResults = res
                    self.currentPeriod = 0
                    if res.succeeded {
                        self.lastRunMessage = String(format: "SWMM Run OK (%d periods, mass err %.2f%%)", res.periodCount, res.flowRoutingErrorPct)
                        if showPopup {
                            self.presentAlert(
                                title: "SWMM 5.2 Run Status",
                                message: String(format: "Simulation completed successfully.\n\nNodes: %d  •  Links: %d  •  Periods: %d\nFlow Routing Error: %.3f%%", res.nodeIDs.count, res.linkIDs.count, res.periodCount, res.flowRoutingErrorPct)
                            )
                        }
                    } else {
                        self.lastRunMessage = "SWMM Run Failed"
                        self.presentAlert(title: "SWMM Run Was Unsuccessful", message: res.errorMessage ?? "Check Report → Status for details.")
                    }
                }
            }
            return
        }

        lastRunMessage = "Running EPANET 2.3 simulation..."
        let snapshot = model

        Task.detached(priority: .userInitiated) {
            let engine = EpanetEngine()
            let simResults = engine.run(model: snapshot)
            await MainActor.run {
                self.isRunningSimulation = false
                self.results = simResults
                self.currentPeriod = 0
                if simResults.succeeded {
                    if simResults.warnings.isEmpty {
                        self.lastRunMessage = "Run was successful (\(simResults.periodCount) periods)"
                        if showPopup {
                            self.presentAlert(
                                title: "Run Status",
                                message: "Run was successful.\n\nNodes: \(simResults.nodeIDs.count)  •  Links: \(simResults.linkIDs.count)  •  Periods: \(simResults.periodCount)"
                            )
                        }
                    } else {
                        self.lastRunMessage = "Run succeeded with \(simResults.warnings.count) warning(s)"
                        if showPopup {
                            self.presentAlert(
                                title: "Run Status — Warnings Generated",
                                message: "Run was successful with warning messages:\n\n" + simResults.warnings.prefix(5).joined(separator: "\n")
                            )
                        }
                    }
                } else {
                    self.lastRunMessage = "Run Failed"
                    self.presentAlert(
                        title: "Run Was Unsuccessful",
                        message: simResults.errorMessage ?? "Check Report → Status for details."
                    )
                }
            }
        }
    }

    // MARK: - Automated İLBANK Hydraulic Design (EPANET + SWMM)

    public func runAutoDesign(standard: DesignStandard? = nil, showPopup: Bool = true, onComplete: (() -> Void)? = nil) {
        guard !isAutoDesigning && !isRunningSimulation else { return }
        guard hasAnyNodes else {
            presentAlert(title: "Auto-Design", message: "Create or import a network first.")
            return
        }
        let chosen = standard ?? designStandard
        designStandard = chosen
        stopPlayback()
        isAutoDesigning = true
        lastRunMessage = "Running \(chosen.shortName) Auto-Design..."

        if engineMode == .swmm {
            let snapshot = swmmModel
            Task.detached(priority: .userInitiated) {
                let res = NetworkAutoDesigner().autoDesignSWMM(model: snapshot, standard: chosen)
                await MainActor.run {
                    self.isAutoDesigning = false
                    self.swmmUndoStack.append(self.swmmModel)
                    if self.swmmUndoStack.count > 60 { self.swmmUndoStack.removeFirst() }
                    self.swmmRedoStack.removeAll()
                    self.swmmModel = res.model
                    self.swmmResults = res.results
                    self.lastSWMMAutoDesignResult = res
                    self.currentPeriod = 0
                    self.activeTrace = nil
                    self.regionSelectedNodes.removeAll()
                    self.regionSelectedLinks.removeAll()
                    if let sel = self.swmmSelection {
                        let exists: Bool
                        if sel.kind.isNode { exists = res.model.allNodeIDs.contains(sel.id) }
                        else if sel.kind.isLink { exists = res.model.allLinkIDs.contains(sel.id) }
                        else { exists = res.model.subcatchments.contains(where: { $0.id == sel.id }) }
                        if !exists { self.swmmSelection = nil }
                    }
                    self.isDirty = true
                    self.lastRunMessage = res.results.succeeded ? res.summary : "Auto-Design finished with solver error"
                    if showPopup {
                        var detailMsg = res.summary
                        if !res.infeasibleReaches.isEmpty {
                            let unit = res.model.options.flowUnits.lengthLabel
                            let ids = res.infeasibleReaches.prefix(8).map(\.conduitID).joined(separator: ", ")
                            let extraCount = res.infeasibleReaches.count - 8
                            let more = extraCount > 0 ? " (+\(extraCount) more)" : ""
                            detailMsg += String(
                                format: "\n\nInfeasible Reaches Highlighted on Map: %d reach(es), %.1f %@ total [%@%@].\nOptions for engineer review:\n• Raise manhole depth cap (with shoring warning)\n• Insert lift station / pump\n• Reroute alignment",
                                res.infeasibleReaches.count,
                                res.infeasibleTotalLength,
                                unit,
                                ids,
                                more
                            )
                        }
                        if res.results.succeeded {
                            self.presentAlert(title: "\(chosen.shortName) Sewer Auto-Design Complete", message: detailMsg)
                        } else {
                            self.presentAlert(title: "\(chosen.shortName) Sewer Auto-Design Warning", message: "\(detailMsg)\n\nSolver error: \(res.results.errorMessage ?? "Check Report -> Status")")
                        }
                    }
                    onComplete?()
                }
            }
        } else {
            let snapshot = model
            Task.detached(priority: .userInitiated) {
                let res = NetworkAutoDesigner().autoDesignEPANET(model: snapshot, standard: chosen)
                await MainActor.run {
                    self.isAutoDesigning = false
                    self.undoStack.append(self.model)
                    if self.undoStack.count > 60 { self.undoStack.removeFirst() }
                    self.redoStack.removeAll()
                    self.model = res.model
                    self.results = res.results
                    self.lastEPANETAutoDesignResult = res
                    self.currentPeriod = 0
                    self.activeTrace = nil
                    self.regionSelectedNodes.removeAll()
                    self.regionSelectedLinks.removeAll()
                    if let sel = self.selectedElement, sel.kind != .label {
                        let exists = sel.kind.isNode ? res.model.allNodeIDs.contains(sel.id) : res.model.allLinkIDs.contains(sel.id)
                        if !exists { self.selectedElement = nil }
                    }
                    self.isDirty = true
                    self.lastRunMessage = res.results.succeeded ? res.summary : "Auto-Design finished with solver error"
                    if showPopup {
                        var detailMsg = res.summary
                        if !res.residualViolations.isEmpty {
                            let ids = res.residualViolations.prefix(8).map { "\($0.nodeID) (\($0.violationType))" }.joined(separator: ", ")
                            let extra = res.residualViolations.count - 8
                            let more = extra > 0 ? " (+\(extra) more)" : ""
                            detailMsg += "\n\nResidual Pressure Violations (\(res.residualViolations.count)): \(ids)\(more).\nReview Network Review or export AI Bundle for detailed EPS pressure diagnostics."
                        }
                        if res.results.succeeded {
                            self.presentAlert(title: "\(chosen.shortName) Water Auto-Design Complete", message: detailMsg)
                        } else {
                            self.presentAlert(title: "\(chosen.shortName) Water Auto-Design Warning", message: "\(detailMsg)\n\nSolver error: \(res.results.errorMessage ?? "Check Report -> Status")")
                        }
                    }
                    onComplete?()
                }
            }
        }
    }

    public func fixClosedValveIsolatedSectors(onComplete: (() -> Void)? = nil) {
        guard engineMode == .epanet else { return }
        let fixRes = NetworkReviewer.fixClosedValveIsolatedSectors(model: model, results: results)
        if fixRes.addedBypassPipeIDs.isEmpty {
            lastRunMessage = fixRes.summary
            onComplete?()
            return
        }
        mutateModel { m in
            m = fixRes.model
        }
        lastRunMessage = fixRes.summary
        let snapshot = model
        isRunningSimulation = true
        Task.detached(priority: .userInitiated) {
            let simResults = EpanetEngine().run(model: snapshot)
            await MainActor.run {
                self.isRunningSimulation = false
                self.results = simResults
                self.currentPeriod = 0
                self.lastRunMessage = "\(fixRes.summary) — re-simulated (\(simResults.warnings.count) warning(s))"
                onComplete?()
            }
        }
    }

    public func generateStormwaterSubcatchments(returnPeriodYears: Int = 10) {
        guard engineMode == .swmm else { return }
        guard !swmmModel.junctions.isEmpty else {
            presentAlert(title: "Stormwater Subcatchments", message: "Add or import SWMM manholes first before generating stormwater subcatchments.")
            return
        }
        let osm = lastExtractedOSMData ?? OSMExtractedData(roads: [], buildings: [])
        let crs = projectCRS
        var createdCount = 0
        mutateSWMM { m in
            createdCount = OSMNetworkBuilder.attachStormwaterHydrology(
                to: &m,
                osmData: osm,
                crs: crs,
                returnPeriodYears: returnPeriodYears
            )
        }
        lastRunMessage = "Generated \(createdCount) stormwater subcatchments (\(returnPeriodYears)-yr IDF storm)"
        runAnalysis(showPopup: false)
    }

    public func clearStormwaterSubcatchments() {
        guard engineMode == .swmm, !swmmModel.subcatchments.isEmpty || !swmmModel.rainGages.isEmpty else { return }
        mutateSWMM { m in
            m.subcatchments.removeAll()
            m.rainGages.removeAll()
            m.timeSeries.removeAll { $0.id.hasPrefix("IDF-") }
        }
        lastRunMessage = "Cleared stormwater subcatchments"
    }

    public func generateSWMM2DFloodMesh(cols: Int = 14, rows: Int = 10) {
        guard engineMode == .swmm, !swmmModel.allNodeIDs.isEmpty else { return }
        let mesh = SWMMSurfaceMesh.generateOverlandMesh(for: swmmModel, cols: cols, rows: rows)
        mutateSWMM { m in
            m.surfaceMesh = mesh
        }
        showSWMM2DMesh = true
        lastRunMessage = "Generated 2D surface mesh (\(mesh.vertices.count) vertices, \(mesh.triangles.count) triangles, \(mesh.couplings.count) 1D couplings)"
    }

    public func clearSWMM2DMesh() {
        guard engineMode == .swmm, !swmmModel.surfaceMesh.isEmpty else { return }
        mutateSWMM { m in
            m.surfaceMesh = SWMMSurfaceMesh()
        }
        lastRunMessage = "Cleared 2D surface mesh"
    }

    // MARK: - Playback Controls (Browser -> Map -> Time)

    public func togglePlayback() {
        if isPlaying {
            stopPlayback()
        } else {
            startPlayback()
        }
    }

    public func startPlayback() {
        let count = engineMode == .swmm ? (swmmResults?.periodCount ?? 0) : (results?.periodCount ?? 0)
        guard count > 1 else { return }
        isPlaying = true
        playTimer?.invalidate()
        playTimer = Timer.scheduledTimer(withTimeInterval: playbackInterval, repeats: true) { [weak self] _ in
            Task { @MainActor in
                guard let self else { return }
                let total = self.engineMode == .swmm ? (self.swmmResults?.periodCount ?? 0) : (self.results?.periodCount ?? 0)
                guard total > 0 else { return }
                self.currentPeriod = (self.currentPeriod + 1) % total
            }
        }
    }

    public func stopPlayback() {
        isPlaying = false
        playTimer?.invalidate()
        playTimer = nil
    }

    public func stepPeriod(_ delta: Int) {
        let count = engineMode == .swmm ? (swmmResults?.periodCount ?? 0) : (results?.periodCount ?? 0)
        guard count > 0 else { return }
        stopPlayback()
        currentPeriod = max(0, min(count - 1, currentPeriod + delta))
    }

    // MARK: - View & Selection Helpers

    public func requestFullExtent() {
        zoomScale = 1.0
        panOffset = .zero
        fitRequestToken += 1
    }

    public func zoomBy(_ factor: Double) {
        if mapUnderlayMode.usesAppleMapKit {
            mapZoomRequest = (mapZoomRequest.token + 1, factor)
        } else {
            zoomScale = max(0.15, min(40.0, zoomScale * factor))
        }
    }

    public func selectAll() {
        if engineMode == .swmm {
            regionSelectedNodes = Set(swmmModel.allNodeIDs)
            regionSelectedLinks = Set(swmmModel.allLinkIDs)
            swmmSelection = nil
        } else {
            regionSelectedNodes = Set(model.allNodeIDs)
            regionSelectedLinks = Set(model.allLinkIDs)
            selectedElement = nil
        }
    }

    public func deleteSelected() {
        if engineMode == .swmm {
            if let sel = swmmSelection {
                mutateSWMM { $0.deleteElement(sel) }
                swmmSelection = nil
            } else if !regionSelectedNodes.isEmpty || !regionSelectedLinks.isEmpty {
                let nodes = regionSelectedNodes
                let links = regionSelectedLinks
                mutateSWMM { m in
                    for nid in nodes {
                        if let kind = m.nodeKind(nid) { m.deleteElement(SWMMSelection(kind: kind, id: nid)) }
                    }
                    for lid in links {
                        if let kind = m.linkKind(lid) { m.deleteElement(SWMMSelection(kind: kind, id: lid)) }
                    }
                }
                regionSelectedNodes.removeAll()
                regionSelectedLinks.removeAll()
            }
            return
        }
        if let sel = selectedElement {
            mutateModel { $0.deleteElement(sel) }
            selectedElement = nil
        } else if !regionSelectedNodes.isEmpty || !regionSelectedLinks.isEmpty {
            let nodes = regionSelectedNodes
            let links = regionSelectedLinks
            mutateModel { m in
                for nid in nodes {
                    if let kind = m.nodeKind(nid) { m.deleteElement(ElementSelection(kind: kind, id: nid)) }
                }
                for lid in links {
                    if let kind = m.linkKind(lid) { m.deleteElement(ElementSelection(kind: kind, id: lid)) }
                }
            }
            regionSelectedNodes.removeAll()
            regionSelectedLinks.removeAll()
        }
    }

    public func focusOnElement(kind: ElementKind, id: String) {
        selectedElement = ElementSelection(kind: kind, id: id)
        if kind.isNode, let pt = model.nodeCoordinate(id) {
            centerOnWorldPoint = pt
        } else if kind.isLink {
            let pts = model.polyline(for: id)
            if pts.count >= 2 {
                let mid = Point2D(
                    x: (pts.first!.x + pts.last!.x) / 2,
                    y: (pts.first!.y + pts.last!.y) / 2
                )
                centerOnWorldPoint = mid
            }
        }
    }

    public func focusOnSWMMElement(kind: SWMMElementKind, id: String) {
        swmmSelection = SWMMSelection(kind: kind, id: id)
        if kind.isNode, let pt = swmmModel.nodeCoordinate(id) {
            centerOnWorldPoint = pt
        } else if kind.isLink {
            let pts = swmmModel.polyline(for: id)
            if pts.count >= 2 {
                let mid = Point2D(
                    x: (pts.first!.x + pts.last!.x) / 2,
                    y: (pts.first!.y + pts.last!.y) / 2
                )
                centerOnWorldPoint = mid
            }
        } else if kind == .subcatchment,
                  let sc = swmmModel.subcatchments.first(where: { $0.id == id }),
                  let center = SWMMSubcatchment.polygonCentroid(sc.polygon) {
            centerOnWorldPoint = center
        }
    }

    public func finishPendingSubcatchment() {
        guard engineMode == .swmm, pendingSubcatchmentVertices.count >= 3 else { return }
        let poly = pendingSubcatchmentVertices
        pendingSubcatchmentVertices.removeAll()
        let isSI = swmmModel.options.flowUnits.isSI
        let area = SWMMSubcatchment.computedArea(polygon: poly, isSI: isSI, crs: projectCRS)
        let width = SWMMSubcatchment.suggestedWidth(areaInModelUnits: area, isSI: isSI)
        let centroid = SWMMSubcatchment.polygonCentroid(poly) ?? poly[0]
        let outletID = swmmModel.nearestNodeID(to: centroid) ?? swmmModel.allNodeIDs.first ?? ""
        var newID = ""
        mutateSWMM { m in
            let rgID = m.ensureDefaultRainGage()
            newID = m.nextID(for: .subcatchment)
            let sc = SWMMSubcatchment(
                id: newID,
                rainGage: rgID,
                outlet: outletID,
                area: area,
                impervPct: 60.0,
                width: width,
                slopePct: 2.0,
                polygon: poly
            )
            m.subcatchments.append(sc)
        }
        swmmSelection = SWMMSelection(kind: .subcatchment, id: newID)
        mapOptions.showSubcatchments = true
        let unit = isSI ? "ha" : "ac"
        lastRunMessage = String(format: "Added subcatchment %@ (%.3f %@, outlet %@)", newID, area, unit, outletID.isEmpty ? "none" : outletID)
    }

    public func cancelPendingSubcatchment() {
        pendingSubcatchmentVertices.removeAll()
        lastRunMessage = "Cancelled subcatchment drawing"
    }

    // MARK: - Network Review, Flow Trace & Reverse Link

    @discardableResult
    public func runNetworkReview() -> NetworkReviewReport {
        let reviewer = NetworkReviewer()
        let report = engineMode == .swmm
            ? reviewer.review(swmmModel: swmmModel, results: swmmResults, standard: designStandard)
            : reviewer.review(model: model, results: results, standard: designStandard)
        lastReviewReport = report
        return report
    }

    public func runTrace(direction: TraceDirection) {
        let tracer = NetworkTracer()
        if engineMode == .swmm {
            guard let sel = swmmSelection else {
                presentAlert(title: "Trace", message: "Select a manhole, outfall, storage unit, or conduit first.")
                return
            }
            let res = tracer.trace(
                swmmModel: swmmModel,
                results: swmmResults,
                period: currentPeriod,
                startNodeID: sel.kind.isNode ? sel.id : nil,
                startLinkID: sel.kind.isLink ? sel.id : nil,
                direction: direction
            )
            activeTrace = res
            lastRunMessage = res.summary
        } else {
            guard let sel = selectedElement, sel.kind != .label else {
                presentAlert(title: "Trace", message: "Select a node or link first to run a flow trace.")
                return
            }
            let res = tracer.trace(
                model: model,
                results: results,
                period: currentPeriod,
                startNodeID: sel.kind.isNode ? sel.id : nil,
                startLinkID: sel.kind.isLink ? sel.id : nil,
                direction: direction
            )
            activeTrace = res
            lastRunMessage = res.summary
        }
    }

    public func clearTrace() {
        activeTrace = nil
        lastRunMessage = "Cleared trace highlight"
    }

    public func reverseSelectedLink() {
        if engineMode == .swmm {
            guard let sel = swmmSelection, sel.kind.isLink else { return }
            mutateSWMM { _ = $0.reverseLink(id: sel.id) }
            lastRunMessage = "Reversed \(sel.kind.rawValue) \(sel.id)"
        } else {
            guard let sel = selectedElement, sel.kind.isLink else { return }
            mutateModel { _ = $0.reverseLink(id: sel.id) }
            lastRunMessage = "Reversed \(sel.kind.rawValue) \(sel.id)"
        }
    }

    public func queryMatchingIDs() -> (nodes: Set<String>, links: Set<String>) {
        guard mapQuery.isActive else { return ([], []) }
        var matchedNodes: Set<String> = []
        var matchedLinks: Set<String> = []

        func matches(_ val: Double) -> Bool {
            switch mapQuery.op {
            case .below: return val < mapQuery.threshold
            case .equalTo: return abs(val - mapQuery.threshold) <= max(0.01, abs(mapQuery.threshold) * 0.01)
            case .above: return val > mapQuery.threshold
            }
        }

        if mapQuery.targetIsNodes {
            for id in model.allNodeIDs {
                let val: Double?
                if let res = results, res.succeeded {
                    val = res.nodeValue(id: id, parameter: mapQuery.nodeParam, period: currentPeriod, model: model)
                } else {
                    val = staticNodeValue(id: id, param: mapQuery.nodeParam)
                }
                if let v = val, matches(v) { matchedNodes.insert(id) }
            }
        } else {
            for id in model.allLinkIDs {
                let val: Double?
                if let res = results, res.succeeded {
                    val = res.linkValue(id: id, parameter: mapQuery.linkParam, period: currentPeriod, model: model)
                } else {
                    val = staticLinkValue(id: id, param: mapQuery.linkParam)
                }
                if let v = val, matches(mapQuery.linkParam == .flow ? abs(v) : v) { matchedLinks.insert(id) }
            }
        }
        return (matchedNodes, matchedLinks)
    }

    public func staticNodeValue(id: String, param: NodeParameter) -> Double? {
        switch param {
        case .elevation:
            if let j = model.junctions.first(where: { $0.id == id }) { return j.elevation }
            if let r = model.reservoirs.first(where: { $0.id == id }) { return r.totalHead }
            if let t = model.tanks.first(where: { $0.id == id }) { return t.elevation }
            return nil
        case .baseDemand:
            return model.junctions.first(where: { $0.id == id })?.baseDemand
        case .initialQuality:
            if let j = model.junctions.first(where: { $0.id == id }) { return j.initialQuality }
            if let r = model.reservoirs.first(where: { $0.id == id }) { return r.initialQuality }
            if let t = model.tanks.first(where: { $0.id == id }) { return t.initialQuality }
            return nil
        default: return nil
        }
    }

    public func staticLinkValue(id: String, param: LinkParameter) -> Double? {
        switch param {
        case .length: return model.pipes.first(where: { $0.id == id })?.length
        case .diameter:
            return model.pipes.first(where: { $0.id == id })?.diameter
                ?? model.valves.first(where: { $0.id == id })?.diameter
        case .roughness: return model.pipes.first(where: { $0.id == id })?.roughness
        case .bulkCoeff: return model.pipes.first(where: { $0.id == id })?.bulkCoeff ?? model.reactions.globalBulk
        case .wallCoeff: return model.pipes.first(where: { $0.id == id })?.wallCoeff ?? model.reactions.globalWall
        default: return nil
        }
    }

    public func currentNodeValue(id: String) -> Double? {
        guard nodeMapParameter != .none else { return nil }
        if nodeMapParameter.isComputed {
            return results?.nodeValue(id: id, parameter: nodeMapParameter, period: currentPeriod, model: model)
        }
        return staticNodeValue(id: id, param: nodeMapParameter)
    }

    public func currentLinkValue(id: String) -> Double? {
        guard linkMapParameter != .none else { return nil }
        if linkMapParameter.isComputed {
            return results?.linkValue(id: id, parameter: linkMapParameter, period: currentPeriod, model: model)
        }
        return staticLinkValue(id: id, param: linkMapParameter)
    }

    public func currentNodeRange() -> (min: Double, max: Double) {
        guard nodeMapParameter != .none else { return (0, 100) }
        if let res = results, res.succeeded, nodeMapParameter.isComputed {
            return res.nodeRange(parameter: nodeMapParameter, period: currentPeriod, model: model)
        }
        let vals = model.allNodeIDs.compactMap { staticNodeValue(id: $0, param: nodeMapParameter) }
        guard let lo = vals.min(), let hi = vals.max() else { return (0, 100) }
        return lo == hi ? (lo - 1, hi + 1) : (lo, hi)
    }

    public func currentLinkRange() -> (min: Double, max: Double) {
        guard linkMapParameter != .none else { return (0, 10) }
        if let res = results, res.succeeded, linkMapParameter.isComputed {
            return res.linkRange(parameter: linkMapParameter, period: currentPeriod, model: model)
        }
        let vals = model.allLinkIDs.compactMap { staticLinkValue(id: $0, param: linkMapParameter) }
        guard let lo = vals.min(), let hi = vals.max() else { return (0, 10) }
        return lo == hi ? (lo - 1, hi + 1) : (lo, hi)
    }

    public func presentAlert(title: String, message: String) {
        alertTitle = title
        alertMessage = message
        showingAlert = true
    }

    // MARK: - Global Esc Key Navigation

    public func handleEscapeKey() {
        if activeSheet != nil {
            activeSheet = nil
            return
        }
        if !pendingSubcatchmentVertices.isEmpty {
            cancelPendingSubcatchment()
            return
        }
        if pendingLinkStartNode != nil {
            pendingLinkStartNode = nil
            pendingLinkVertices.removeAll()
            lastRunMessage = "Cancelled link drawing"
            return
        }
        if activeTool != .selectObject {
            activeTool = .selectObject
            lastRunMessage = "Select Object"
            return
        }
        if activeTrace != nil {
            activeTrace = nil
            lastRunMessage = "Cleared trace highlight"
            return
        }
        if selectedElement != nil || swmmSelection != nil || !regionSelectedNodes.isEmpty || !regionSelectedLinks.isEmpty {
            selectedElement = nil
            swmmSelection = nil
            regionSelectedNodes.removeAll()
            regionSelectedLinks.removeAll()
        }
    }

    // MARK: - Terrain Elevation (Open-Meteo Copernicus DEM)

    public func fetchElevationForNode(kind: ElementKind, id: String, geo: GeoCoordinate) {
        guard autoFetchElevationOnMap else { return }
        let isSI = model.hydraulics.flowUnits.isSI
        let scale = isSI ? 1.0 : 3.280839895
        Task {
            do {
                let meters = try await ElevationService().fetchElevationMeters(for: geo)
                let elev = (meters * scale * 100).rounded() / 100.0
                await MainActor.run {
                    switch kind {
                    case .junction:
                        if let i = self.model.junctions.firstIndex(where: { $0.id == id }) {
                            self.model.junctions[i].elevation = elev
                        }
                    case .tank:
                        if let i = self.model.tanks.firstIndex(where: { $0.id == id }) {
                            self.model.tanks[i].elevation = elev
                        }
                    case .reservoir:
                        if let i = self.model.reservoirs.firstIndex(where: { $0.id == id }) {
                            self.model.reservoirs[i].totalHead = elev + (isSI ? 30.0 : 30.0 * 3.280839895)
                        }
                    default:
                        break
                    }
                    self.isDirty = true
                    self.lastRunMessage = String(format: "Set %@ elevation to %.1f %@", id, elev, isSI ? "m" : "ft")
                }
            } catch {
                // Silent fallback if offline; user keeps default elevation
            }
        }
    }

    public func fetchAllElevationsFromMap() {
        guard !isFetchingElevations else { return }
        guard hasAnyNodes else {
            presentAlert(title: "No Nodes", message: "Place or import nodes first before fetching terrain elevations.")
            return
        }
        if mapUnderlayMode == .none,
           case let .localAnchor(_, _, lat, lon, _, _) = projectCRS,
           abs(lat - 39.9208) < 1e-4 && abs(lon - 32.8541) < 1e-4 {
            let alert = NSAlert()
            alert.messageText = "Network Is Not Georeferenced"
            alert.informativeText = "This project is in Schematic Only mode with the default fallback anchor. Fetching terrain elevations will overwrite your current node elevations. Set a real CRS or switch to an Apple Maps backdrop first, or continue anyway."
            alert.alertStyle = .warning
            alert.addButton(withTitle: "Cancel")
            alert.addButton(withTitle: "Overwrite Elevations")
            if alert.runModal() == .alertFirstButtonReturn {
                return
            }
        }
        isFetchingElevations = true
        lastRunMessage = "Fetching terrain elevations..."
        let crs = projectCRS
        if engineMode == .swmm {
            let isDesigned = ElevationService.isDesignedSWMMModel(swmmModel, hasDesignResult: lastSWMMAutoDesignResult != nil)
            var chosenPolicy: SWMMPostDesignElevationPolicy = .resetAndRedesign
            if isDesigned {
                // T1: Block Get Altitudes after Auto-Design with a clear warning and safe alternatives.
                let alert = NSAlert()
                alert.messageText = "Sewer Auto-Design Already Applied"
                alert.informativeText = "This sewer network has graded inverts, drop offsets, and/or inserted spacing manholes from Auto-Design. Fetching raw terrain elevations directly would overwrite graded inverts and wipe the design."
                alert.alertStyle = .warning
                alert.addButton(withTitle: "Cancel (Keep Design)")
                alert.addButton(withTitle: "Update Original Ground & Re-Run Auto-Design")
                alert.addButton(withTitle: "Update Original Ground Only (Keep Graded Inverts)")
                let response = alert.runModal()
                switch response {
                case .alertFirstButtonReturn:
                    isFetchingElevations = false
                    lastRunMessage = "Cancelled Get Altitudes — existing Auto-Design preserved"
                    return
                case .alertSecondButtonReturn:
                    chosenPolicy = .resetAndRedesign
                default:
                    chosenPolicy = .updateOriginalAndInterpolate
                }
            }
            let swmmSnap = swmmModel
            let policy = chosenPolicy
            let standard = designStandard
            Task.detached {
                do {
                    let updated = try await ElevationService().populateNodeElevations(swmmModel: swmmSnap, crs: crs)
                    var fetchedGround: [String: Double] = [:]
                    for j in updated.junctions { fetchedGround[j.id] = j.groundRaw ?? j.invertElev }
                    for o in updated.outfalls { fetchedGround[o.id] = o.groundRaw ?? o.invertElev }
                    for s in updated.storages { fetchedGround[s.id] = s.groundRaw ?? s.invertElev }

                    let outcome = ElevationService.applyFetchedSWMMElevations(
                        to: swmmSnap,
                        fetchedGroundByNode: fetchedGround,
                        sourceName: updated.elevationSource,
                        resolutionMeters: updated.elevationResolutionMeters,
                        hasDesignResult: isDesigned,
                        policy: policy,
                        standard: standard
                    )
                    await MainActor.run {
                        self.mutateSWMM { m in
                            m = outcome.model
                        }
                        if let redesign = outcome.designResult {
                            self.swmmResults = redesign.results
                            self.lastSWMMAutoDesignResult = redesign
                        } else if !isDesigned {
                            self.lastSWMMAutoDesignResult = nil
                        }
                        self.isFetchingElevations = false
                        self.lastRunMessage = outcome.message
                    }
                } catch {
                    await MainActor.run {
                        self.isFetchingElevations = false
                        self.lastRunMessage = "Elevation fetch failed"
                        self.presentAlert(title: "Elevation Fetch Failed", message: error.localizedDescription)
                    }
                }
            }
            return
        }
        let isDesignedEP = ElevationService.isDesignedEPANETModel(model, hasDesignResult: lastEPANETAutoDesignResult != nil)
        var epPolicy: EPANETPostDesignElevationPolicy = .updateJunctionsPreserveHGL
        if isDesignedEP {
            let alert = NSAlert()
            alert.messageText = "Water Auto-Design Already Applied"
            alert.informativeText = "This pressurized water network has calibrated Reservoir HGL, elevated tanks, and/or auto-placed PRVs/boosters. How should fetched terrain elevations be applied?"
            alert.alertStyle = .warning
            alert.addButton(withTitle: "Cancel (Keep Design)")
            alert.addButton(withTitle: "Update Junctions Only (Preserve HGL & Vaults)")
            alert.addButton(withTitle: "Update Ground & Re-Run Auto-Design")
            let response = alert.runModal()
            switch response {
            case .alertFirstButtonReturn:
                isFetchingElevations = false
                lastRunMessage = "Cancelled Get Altitudes — existing Water Auto-Design preserved"
                return
            case .alertSecondButtonReturn:
                epPolicy = .updateJunctionsPreserveHGL
            default:
                epPolicy = .resetAndRedesign
            }
        }
        let snapshot = model
        let chosenPolicy = epPolicy
        let standard = designStandard
        Task.detached {
            do {
                let fetched = try await ElevationService().fetchNodeGroundElevations(model: snapshot, crs: crs)
                let outcome = ElevationService.applyFetchedEPANETElevations(
                    to: snapshot,
                    fetchedGroundByNode: fetched.groundByNode,
                    sourceName: fetched.sourceName,
                    resolutionMeters: fetched.resolutionMeters,
                    hasDesignResult: isDesignedEP,
                    policy: chosenPolicy,
                    standard: standard
                )
                await MainActor.run {
                    self.mutateModel { m in
                        m = outcome.model
                    }
                    if let redesign = outcome.designResult {
                        self.results = redesign.results
                        self.lastEPANETAutoDesignResult = redesign
                    } else if !isDesignedEP {
                        self.lastEPANETAutoDesignResult = nil
                    }
                    self.isFetchingElevations = false
                    self.lastRunMessage = outcome.message
                }
            } catch {
                await MainActor.run {
                    self.isFetchingElevations = false
                    self.lastRunMessage = "Elevation fetch failed"
                    self.presentAlert(title: "Elevation Fetch Failed", message: error.localizedDescription)
                }
            }
        }
    }
}
