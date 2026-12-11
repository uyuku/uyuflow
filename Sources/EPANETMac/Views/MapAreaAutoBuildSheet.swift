import SwiftUI
import AppKit
import MapKit
import EPANETCore

// MARK: - Interactive Area Selection Mode

enum AreaDrawTool: String, CaseIterable, Identifiable {
    case navigate = "Navigate"
    case rectangle = "Rectangle"
    case circle = "Circle"
    case polygon = "Polygon"

    var id: String { rawValue }

    var systemImage: String {
        switch self {
        case .navigate: return "hand.raised"
        case .rectangle: return "rectangle.dashed"
        case .circle: return "circle.dashed"
        case .polygon: return "pentagon"
        }
    }
}

// MARK: - Styled MKOverlay Subclasses for Distinct Rendering

private final class SelectionAreaPolygonOverlay: MKPolygon {}
private final class SelectionAreaCircleOverlay: MKCircle {}
private final class PreviewRoadPolylineOverlay: MKPolyline {}
private final class PreviewBuildingPolygonOverlay: MKPolygon {}
private final class DraftPolygonPolylineOverlay: MKPolyline {}
private final class DraftVertexCircleOverlay: MKCircle {}

// MARK: - Interactive Apple Maps NSViewRepresentable

private struct InteractiveAreaMapView: NSViewRepresentable {
    @Binding var drawTool: AreaDrawTool
    @Binding var mapType: MKMapType
    @Binding var selectionArea: MapSelectionArea?
    @Binding var draftPolygonPoints: [GeoCoordinate]
    @Binding var searchTargetRegion: MKCoordinateRegion?
    var previewData: OSMExtractedData?

    func makeCoordinator() -> Coordinator {
        Coordinator(self)
    }

    func makeNSView(context: Context) -> AreaSelectionContainerView {
        let container = AreaSelectionContainerView()
        container.mapView.delegate = context.coordinator
        container.mapView.mapType = mapType
        container.mapView.showsCompass = true
        container.mapView.showsScale = true
        container.mapView.showsZoomControls = true

        // Default region (Ankara center; overridden if searchTargetRegion is set)
        let defaultRegion = searchTargetRegion ?? MKCoordinateRegion(
            center: CLLocationCoordinate2D(latitude: 39.9208, longitude: 32.8541),
            span: MKCoordinateSpan(latitudeDelta: 0.012, longitudeDelta: 0.015)
        )
        container.mapView.setRegion(defaultRegion, animated: false)

        container.onMouseDown = { pt in context.coordinator.handleMouseDown(at: pt, in: container.mapView) }
        container.onMouseDragged = { pt in context.coordinator.handleMouseDragged(at: pt, in: container.mapView) }
        container.onMouseUp = { pt, clickCount in context.coordinator.handleMouseUp(at: pt, clickCount: clickCount, in: container.mapView) }

        return container
    }

    func updateNSView(_ container: AreaSelectionContainerView, context: Context) {
        context.coordinator.parent = self
        container.isDrawingEnabled = (drawTool != .navigate)

        if container.mapView.mapType != mapType {
            container.mapView.mapType = mapType
        }

        if let region = searchTargetRegion {
            container.mapView.setRegion(region, animated: true)
            DispatchQueue.main.async {
                self.searchTargetRegion = nil
            }
        }

        context.coordinator.syncOverlays(on: container.mapView)
    }

    final class Coordinator: NSObject, MKMapViewDelegate {
        var parent: InteractiveAreaMapView
        private var dragStartCoord: GeoCoordinate?
        private var lastOverlaySignature: String = ""

        init(_ parent: InteractiveAreaMapView) {
            self.parent = parent
        }

        func handleMouseDown(at viewPoint: CGPoint, in mapView: MKMapView) {
            let cl = mapView.convert(viewPoint, toCoordinateFrom: mapView)
            let geo = GeoCoordinate(latitude: cl.latitude, longitude: cl.longitude)

            switch parent.drawTool {
            case .navigate:
                break
            case .rectangle:
                dragStartCoord = geo
                parent.draftPolygonPoints = []
                parent.selectionArea = .rectangle(south: geo.latitude, west: geo.longitude, north: geo.latitude, east: geo.longitude)
            case .circle:
                dragStartCoord = geo
                parent.draftPolygonPoints = []
                parent.selectionArea = .circle(center: geo, radiusMeters: 25)
            case .polygon:
                parent.draftPolygonPoints.append(geo)
                if parent.draftPolygonPoints.count >= 3 {
                    parent.selectionArea = .polygon(parent.draftPolygonPoints)
                } else {
                    parent.selectionArea = nil
                }
            }
        }

        func handleMouseDragged(at viewPoint: CGPoint, in mapView: MKMapView) {
            guard let start = dragStartCoord else { return }
            let cl = mapView.convert(viewPoint, toCoordinateFrom: mapView)
            let cur = GeoCoordinate(latitude: cl.latitude, longitude: cl.longitude)

            switch parent.drawTool {
            case .rectangle:
                parent.selectionArea = .rectangle(
                    south: min(start.latitude, cur.latitude),
                    west: min(start.longitude, cur.longitude),
                    north: max(start.latitude, cur.latitude),
                    east: max(start.longitude, cur.longitude)
                )
            case .circle:
                let r = max(25.0, MapSelectionArea.haversineMeters(start, cur))
                parent.selectionArea = .circle(center: start, radiusMeters: r)
            case .polygon, .navigate:
                break
            }
        }

        func handleMouseUp(at viewPoint: CGPoint, clickCount: Int, in mapView: MKMapView) {
            if parent.drawTool == .rectangle || parent.drawTool == .circle {
                dragStartCoord = nil
            } else if parent.drawTool == .polygon && clickCount >= 2 && parent.draftPolygonPoints.count >= 3 {
                parent.selectionArea = .polygon(parent.draftPolygonPoints)
                parent.drawTool = .navigate
            }
        }

        func syncOverlays(on mapView: MKMapView) {
            let sig = "\(String(describing: parent.selectionArea))|\(parent.draftPolygonPoints.count)|\(parent.previewData?.roads.count ?? -1)|\(parent.previewData?.buildings.count ?? -1)"
            guard sig != lastOverlaySignature else { return }
            lastOverlaySignature = sig

            mapView.removeOverlays(mapView.overlays)

            // 1. Preview buildings (amber)
            if let preview = parent.previewData {
                for b in preview.buildings.prefix(1500) {
                    let coords = b.coordinates.map { CLLocationCoordinate2D(latitude: $0.latitude, longitude: $0.longitude) }
                    if coords.count >= 3 {
                        mapView.addOverlay(PreviewBuildingPolygonOverlay(coordinates: coords, count: coords.count))
                    }
                }
                // 2. Preview roads (cyan)
                for r in preview.roads {
                    let coords = r.coordinates.map { CLLocationCoordinate2D(latitude: $0.latitude, longitude: $0.longitude) }
                    if coords.count >= 2 {
                        mapView.addOverlay(PreviewRoadPolylineOverlay(coordinates: coords, count: coords.count))
                    }
                }
            }

            // 3. Active selection shape (blue)
            if let area = parent.selectionArea {
                switch area {
                case .rectangle(let s, let w, let n, let e):
                    let pts = [
                        CLLocationCoordinate2D(latitude: s, longitude: w),
                        CLLocationCoordinate2D(latitude: s, longitude: e),
                        CLLocationCoordinate2D(latitude: n, longitude: e),
                        CLLocationCoordinate2D(latitude: n, longitude: w)
                    ]
                    mapView.addOverlay(SelectionAreaPolygonOverlay(coordinates: pts, count: pts.count))
                case .circle(let center, let radius):
                    let cl = CLLocationCoordinate2D(latitude: center.latitude, longitude: center.longitude)
                    mapView.addOverlay(SelectionAreaCircleOverlay(center: cl, radius: radius))
                case .polygon(let pts):
                    let coords = pts.map { CLLocationCoordinate2D(latitude: $0.latitude, longitude: $0.longitude) }
                    if coords.count >= 3 {
                        mapView.addOverlay(SelectionAreaPolygonOverlay(coordinates: coords, count: coords.count))
                    }
                }
            }

            // 4. Draft polygon guide line & corner dots while placing polygon vertices
            if !parent.draftPolygonPoints.isEmpty {
                if parent.draftPolygonPoints.count == 2 {
                    let coords = parent.draftPolygonPoints.map { CLLocationCoordinate2D(latitude: $0.latitude, longitude: $0.longitude) }
                    mapView.addOverlay(DraftPolygonPolylineOverlay(coordinates: coords, count: coords.count))
                }
                let meterPerPx = max(4.0, mapView.region.span.latitudeDelta * 111_000.0 / max(200.0, mapView.bounds.height) * 5.0)
                for pt in parent.draftPolygonPoints {
                    let cl = CLLocationCoordinate2D(latitude: pt.latitude, longitude: pt.longitude)
                    mapView.addOverlay(DraftVertexCircleOverlay(center: cl, radius: meterPerPx))
                }
            }
        }

        func mapView(_ mapView: MKMapView, rendererFor overlay: MKOverlay) -> MKOverlayRenderer {
            if let poly = overlay as? SelectionAreaPolygonOverlay {
                let r = MKPolygonRenderer(polygon: poly)
                r.fillColor = NSColor.systemBlue.withAlphaComponent(0.16)
                r.strokeColor = NSColor.systemBlue
                r.lineWidth = 2.2
                r.lineDashPattern = [6, 4]
                return r
            }
            if let circ = overlay as? SelectionAreaCircleOverlay {
                let r = MKCircleRenderer(circle: circ)
                r.fillColor = NSColor.systemBlue.withAlphaComponent(0.16)
                r.strokeColor = NSColor.systemBlue
                r.lineWidth = 2.2
                r.lineDashPattern = [6, 4]
                return r
            }
            if let line = overlay as? DraftPolygonPolylineOverlay {
                let r = MKPolylineRenderer(polyline: line)
                r.strokeColor = NSColor.systemBlue
                r.lineWidth = 2.0
                r.lineDashPattern = [4, 4]
                return r
            }
            if let dot = overlay as? DraftVertexCircleOverlay {
                let r = MKCircleRenderer(circle: dot)
                r.fillColor = NSColor.systemBlue
                r.strokeColor = NSColor.white
                r.lineWidth = 1.5
                return r
            }
            if let road = overlay as? PreviewRoadPolylineOverlay {
                let r = MKPolylineRenderer(polyline: road)
                r.strokeColor = NSColor.systemCyan
                r.lineWidth = 2.6
                return r
            }
            if let bldg = overlay as? PreviewBuildingPolygonOverlay {
                let r = MKPolygonRenderer(polygon: bldg)
                r.fillColor = NSColor.systemOrange.withAlphaComponent(0.32)
                r.strokeColor = NSColor.systemOrange
                r.lineWidth = 1.0
                return r
            }
            return MKOverlayRenderer(overlay: overlay)
        }
    }
}

/// Container NSView hosting MKMapView plus a transparent drawing catcher view when a selection shape tool is active.
private final class AreaSelectionContainerView: NSView {
    let mapView = MKMapView()
    private let captureView = DrawCaptureOverlayView()

    var isDrawingEnabled: Bool = false {
        didSet {
            captureView.isHidden = !isDrawingEnabled
            window?.invalidateCursorRects(for: self)
        }
    }

    var onMouseDown: ((CGPoint) -> Void)? {
        didSet { captureView.onMouseDown = onMouseDown }
    }
    var onMouseDragged: ((CGPoint) -> Void)? {
        didSet { captureView.onMouseDragged = onMouseDragged }
    }
    var onMouseUp: ((CGPoint, Int) -> Void)? {
        didSet { captureView.onMouseUp = onMouseUp }
    }

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        mapView.translatesAutoresizingMaskIntoConstraints = false
        captureView.translatesAutoresizingMaskIntoConstraints = false
        captureView.targetMapView = mapView
        captureView.isHidden = true

        addSubview(mapView)
        addSubview(captureView)
        NSLayoutConstraint.activate([
            mapView.leadingAnchor.constraint(equalTo: leadingAnchor),
            mapView.trailingAnchor.constraint(equalTo: trailingAnchor),
            mapView.topAnchor.constraint(equalTo: topAnchor),
            mapView.bottomAnchor.constraint(equalTo: bottomAnchor),
            captureView.leadingAnchor.constraint(equalTo: leadingAnchor),
            captureView.trailingAnchor.constraint(equalTo: trailingAnchor),
            captureView.topAnchor.constraint(equalTo: topAnchor),
            captureView.bottomAnchor.constraint(equalTo: bottomAnchor)
        ])
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }
}

private final class DrawCaptureOverlayView: NSView {
    weak var targetMapView: MKMapView?
    var onMouseDown: ((CGPoint) -> Void)?
    var onMouseDragged: ((CGPoint) -> Void)?
    var onMouseUp: ((CGPoint, Int) -> Void)?

    override func resetCursorRects() {
        addCursorRect(bounds, cursor: .crosshair)
    }

    override func mouseDown(with event: NSEvent) {
        // Convert directly into MKMapView's coordinate space so flipped vs unflipped NSView never inverts Y
        let pt = targetMapView?.convert(event.locationInWindow, from: nil) ?? convert(event.locationInWindow, from: nil)
        onMouseDown?(pt)
    }

    override func mouseDragged(with event: NSEvent) {
        let pt = targetMapView?.convert(event.locationInWindow, from: nil) ?? convert(event.locationInWindow, from: nil)
        onMouseDragged?(pt)
    }

    override func mouseUp(with event: NSEvent) {
        let pt = targetMapView?.convert(event.locationInWindow, from: nil) ?? convert(event.locationInWindow, from: nil)
        onMouseUp?(pt, event.clickCount)
    }

    override func scrollWheel(with event: NSEvent) {
        targetMapView?.scrollWheel(with: event)
    }

    override func magnify(with event: NSEvent) {
        targetMapView?.magnify(with: event)
    }
}

// MARK: - Main Auto-Build Sheet

struct MapAreaAutoBuildSheet: View {
    @ObservedObject var state: AppState
    @Environment(\.dismiss) private var dismiss

    @State private var drawTool: AreaDrawTool = .rectangle
    @State private var mapStyleIndex: Int = 1 // 0=Standard, 1=Hybrid, 2=Satellite
    @State private var searchQuery: String = ""
    @State private var searchTargetRegion: MKCoordinateRegion? = nil
    @State private var isSearchingPlace: Bool = false

    @State private var selectionArea: MapSelectionArea? = nil
    @State private var draftPolygonPoints: [GeoCoordinate] = []

    @State private var options = OSMNetworkBuildOptions()
    @State private var autoRunAfterBuild: Bool = true

    @State private var previewData: OSMExtractedData? = nil
    @State private var isDetecting: Bool = false
    @State private var isBuilding: Bool = false
    @State private var statusText: String = "Draw a Rectangle, Circle, or Custom Polygon on the map to detect roads & buildings."
    @State private var errorText: String? = nil

    private var currentMKMapType: Binding<MKMapType> {
        Binding(
            get: {
                switch mapStyleIndex {
                case 0: return .standard
                case 2: return .satellite
                default: return .hybrid
                }
            },
            set: { newVal in
                switch newVal {
                case .standard: mapStyleIndex = 0
                case .satellite: mapStyleIndex = 2
                default: mapStyleIndex = 1
                }
            }
        )
    }

    private var areaSqKm: Double {
        selectionArea?.approxAreaSqKm() ?? 0
    }

    var body: some View {
        VStack(spacing: 0) {
            // Top bar
            HStack(spacing: 10) {
                Image(systemName: "wand.and.stars")
                    .font(.title3)
                    .foregroundStyle(.blue)
                VStack(alignment: .leading, spacing: 1) {
                    Text("Auto-Build Network from Map Area")
                        .font(.headline)
                    Text("Select an area on Apple Maps to extract OpenStreetMap roads, buildings & terrain elevations")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
                Spacer()
                Button("Close") { dismiss() }
                    .keyboardShortcut(.cancelAction)
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 10)
            Divider()

            HStack(spacing: 0) {
                // Left: Interactive Apple Map + Search + Draw Tools
                VStack(spacing: 0) {
                    mapControlBar
                    Divider()
                    ZStack(alignment: .bottomLeading) {
                        InteractiveAreaMapView(
                            drawTool: $drawTool,
                            mapType: currentMKMapType,
                            selectionArea: $selectionArea,
                            draftPolygonPoints: $draftPolygonPoints,
                            searchTargetRegion: $searchTargetRegion,
                            previewData: previewData
                        )

                        // Floating status pill on map
                        HStack(spacing: 10) {
                            if let area = selectionArea {
                                Label(String(format: "%@ • %.2f km²", area.displayName, areaSqKm), systemImage: "viewfinder")
                                    .font(.caption.weight(.semibold))
                                    .foregroundStyle(areaSqKm > 4.0 ? .red : .primary)
                            } else {
                                Text(drawTool == .navigate ? "Pick Rectangle, Circle, or Polygon above to select an area" : toolInstruction)
                                    .font(.caption)
                                    .foregroundStyle(.secondary)
                            }
                            if let p = previewData {
                                Divider().frame(height: 12)
                                Text("\(p.roads.count) roads • \(p.buildings.count) buildings")
                                    .font(.caption.monospacedDigit())
                                    .foregroundStyle(.blue)
                            }
                        }
                        .padding(.horizontal, 10)
                        .padding(.vertical, 6)
                        .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: 8))
                        .padding(10)
                    }
                }
                .frame(minWidth: 560, maxWidth: .infinity, maxHeight: .infinity)

                Divider()

                // Right: Configuration & Actions
                VStack(alignment: .leading, spacing: 10) {
                    ScrollView {
                        VStack(alignment: .leading, spacing: 12) {
                            GroupBox("Target Solver") {
                                Picker("", selection: $options.targetEngine) {
                                    Text("EPANET 2.3 (Water)").tag(ProjectEngineMode.epanet)
                                    Text("SWMM 5.2 (Sewer)").tag(ProjectEngineMode.swmm)
                                }
                                .pickerStyle(.segmented)
                                .labelsHidden()
                                .padding(4)
                            }

                            GroupBox("Building Connection") {
                                VStack(alignment: .leading, spacing: 8) {
                                    Picker("", selection: $options.connectionMode) {
                                        ForEach(BuildingConnectionMode.allCases) { m in
                                            Text(m.rawValue).tag(m)
                                        }
                                    }
                                    .labelsHidden()
                                    Text(connectionModeHint)
                                        .font(.caption2)
                                        .foregroundStyle(.secondary)
                                }
                                .padding(4)
                            }

                            GroupBox("Pipe & Hydraulic Defaults") {
                                VStack(alignment: .leading, spacing: 6) {
                                    HStack {
                                        Text("Main Diam. (mm)").font(.caption)
                                        Spacer()
                                        TextField("", value: $options.mainDiameterMM, format: .number)
                                            .textFieldStyle(.roundedBorder)
                                            .frame(width: 75)
                                    }
                                    if options.connectionMode == .serviceLaterals {
                                        HStack {
                                            Text("Lateral Diam. (mm)").font(.caption)
                                            Spacer()
                                            TextField("", value: $options.lateralDiameterMM, format: .number)
                                                .textFieldStyle(.roundedBorder)
                                                .frame(width: 75)
                                        }
                                    }
                                    HStack {
                                        Text(options.targetEngine == .swmm ? "Inflow / 100m² (L/s)" : "Demand / 100m² (L/s)").font(.caption)
                                        Spacer()
                                        TextField("", value: $options.demandPer100m2LPS, format: .number)
                                            .textFieldStyle(.roundedBorder)
                                            .frame(width: 75)
                                    }
                                    HStack {
                                        Text("Snap Tolerance (m)").font(.caption)
                                        Spacer()
                                        TextField("", value: $options.snapToleranceMeters, format: .number)
                                            .textFieldStyle(.roundedBorder)
                                            .frame(width: 75)
                                    }
                                }
                                .padding(4)
                            }

                            GroupBox("Automation Options") {
                                VStack(alignment: .leading, spacing: 6) {
                                    Toggle("Include service roads & alleys", isOn: $options.includeServiceRoads)
                                    Toggle("Keep largest connected network", isOn: $options.keepLargestComponentOnly)
                                    Toggle(options.targetEngine == .swmm ? "Auto-assign lowest node as Outfall" : "Auto-place preliminary Reservoir", isOn: $options.autoPlaceBoundaryNode)
                                    Toggle("Fetch Copernicus DEM elevations", isOn: $options.fetchElevations)
                                    Toggle("Run hydraulic simulation after build", isOn: $autoRunAfterBuild)
                                }
                                .font(.caption)
                                .padding(4)
                            }

                            if let err = errorText {
                                Text(err)
                                    .font(.caption)
                                    .foregroundStyle(.red)
                                    .padding(8)
                                    .frame(maxWidth: .infinity, alignment: .leading)
                                    .background(Color.red.opacity(0.08), in: RoundedRectangle(cornerRadius: 6))
                            } else {
                                Text(statusText)
                                    .font(.caption)
                                    .foregroundStyle(.secondary)
                            }
                        }
                        .padding(12)
                    }

                    Divider()

                    VStack(spacing: 8) {
                        Button {
                            detectOSMData()
                        } label: {
                            HStack {
                                if isDetecting {
                                    ProgressView().controlSize(.small)
                                } else {
                                    Image(systemName: "sparkle.magnifyingglass")
                                }
                                Text(isDetecting ? "Detecting Roads & Buildings..." : "1. Detect Roads & Buildings")
                            }
                            .frame(maxWidth: .infinity)
                        }
                        .buttonStyle(.bordered)
                        .disabled(selectionArea == nil || areaSqKm <= 0 || areaSqKm > 4.0 || isDetecting || isBuilding)

                        Button {
                            buildAndCommitNetwork()
                        } label: {
                            HStack {
                                if isBuilding {
                                    ProgressView().controlSize(.small)
                                } else {
                                    Image(systemName: "network")
                                }
                                Text(isBuilding ? "Building Network..." : "2. Build & Open Network")
                            }
                            .frame(maxWidth: .infinity)
                        }
                        .buttonStyle(.borderedProminent)
                        .disabled(selectionArea == nil || areaSqKm <= 0 || areaSqKm > 4.0 || isDetecting || isBuilding)
                    }
                    .padding(12)
                }
                .frame(width: 310)
            }
        }
        .frame(width: 1060, height: 700)
        .onAppear {
            options.targetEngine = state.engineMode
            if state.engineMode == .swmm {
                options.mainDiameterMM = 300
                options.lateralDiameterMM = 150
                options.roughness = 0.013
            }
            // Start near current georeferenced network if available
            if state.hasAnyNodes {
                let bounds = state.engineMode == .swmm ? state.swmmModel.computedBounds : state.model.computedBounds
                let centerGeo = CoordinateTransform(crs: state.projectCRS).toWGS84(bounds.center)
                if abs(centerGeo.latitude) <= 85 && abs(centerGeo.longitude) <= 180 && (abs(centerGeo.latitude) > 0.1 || abs(centerGeo.longitude) > 0.1) {
                    searchTargetRegion = MKCoordinateRegion(
                        center: CLLocationCoordinate2D(latitude: centerGeo.latitude, longitude: centerGeo.longitude),
                        span: MKCoordinateSpan(latitudeDelta: 0.012, longitudeDelta: 0.015)
                    )
                }
            }
        }
    }

    private var mapControlBar: some View {
        HStack(spacing: 8) {
            // Place search
            HStack(spacing: 4) {
                Image(systemName: "magnifyingglass").foregroundStyle(.secondary).font(.caption)
                TextField("Jump to city, district, or street...", text: $searchQuery)
                    .textFieldStyle(.plain)
                    .font(.system(size: 12))
                    .onSubmit { performPlaceSearch() }
                if isSearchingPlace {
                    ProgressView().controlSize(.mini)
                }
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 4)
            .background(Color(nsColor: .textBackgroundColor), in: RoundedRectangle(cornerRadius: 6))
            .overlay(RoundedRectangle(cornerRadius: 6).stroke(Color.secondary.opacity(0.25)))
            .frame(width: 175)

            Divider().frame(height: 18)

            // Draw shape tools
            ForEach(AreaDrawTool.allCases) { tool in
                Button {
                    drawTool = tool
                } label: {
                    HStack(spacing: 4) {
                        Image(systemName: tool.systemImage)
                        Text(tool.rawValue).font(.caption).lineLimit(1)
                    }
                    .fixedSize()
                    .padding(.horizontal, 7)
                    .padding(.vertical, 4)
                    .background(drawTool == tool ? Color.accentColor : Color.clear, in: RoundedRectangle(cornerRadius: 5))
                    .foregroundStyle(drawTool == tool ? .white : .primary)
                }
                .buttonStyle(.plain)
            }

            if drawTool == .polygon && draftPolygonPoints.count >= 3 {
                Button("Finish") {
                    selectionArea = .polygon(draftPolygonPoints)
                    drawTool = .navigate
                }
                .controlSize(.small)
                .buttonStyle(.borderedProminent)
            }

            if selectionArea != nil || !draftPolygonPoints.isEmpty {
                Button("Clear") {
                    selectionArea = nil
                    draftPolygonPoints = []
                    previewData = nil
                    errorText = nil
                    statusText = "Selection cleared. Draw a new area on the map."
                }
                .controlSize(.small)
            }

            Spacer()

            Picker("", selection: $mapStyleIndex) {
                Text("Standard").tag(0)
                Text("Hybrid").tag(1)
                Text("Satellite").tag(2)
            }
            .pickerStyle(.segmented)
            .frame(width: 170)
            .controlSize(.small)
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 7)
        .background(Color(nsColor: .controlBackgroundColor))
    }

    private var toolInstruction: String {
        switch drawTool {
        case .navigate: return "Pan & zoom map"
        case .rectangle: return "Click and drag on the map to draw a rectangle"
        case .circle: return "Click center and drag outward to set circle radius"
        case .polygon: return "Click to add polygon corners (\(draftPolygonPoints.count) placed); double-click or press Finish"
        }
    }

    private var connectionModeHint: String {
        switch options.connectionMode {
        case .aggregateOnMains:
            return "Recommended: computes each building's floor area and sums demand onto the nearest street junction."
        case .serviceLaterals:
            return "Creates a junction at each building and connects a lateral pipe to the nearest street junction (best for small areas)."
        case .roadsOnly:
            return "Extracts only the street pipe/conduit network without building footprints."
        }
    }

    private func performPlaceSearch() {
        let q = searchQuery.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !q.isEmpty else { return }
        isSearchingPlace = true
        let req = MKLocalSearch.Request()
        req.naturalLanguageQuery = q
        MKLocalSearch(request: req).start { response, _ in
            DispatchQueue.main.async {
                self.isSearchingPlace = false
                if let item = response?.mapItems.first {
                    self.searchTargetRegion = MKCoordinateRegion(
                        center: item.placemark.coordinate,
                        span: MKCoordinateSpan(latitudeDelta: 0.012, longitudeDelta: 0.015)
                    )
                }
            }
        }
    }

    private func detectOSMData() {
        guard let area = selectionArea else { return }
        isDetecting = true
        errorText = nil
        statusText = "Querying OpenStreetMap Overpass API..."
        let includeService = options.includeServiceRoads
        let includeBuildings = options.connectionMode != .roadsOnly

        Task.detached {
            do {
                let data = try await OSMOverpassClient().fetch(
                    area: area,
                    includeServiceRoads: includeService,
                    includeBuildings: includeBuildings
                )
                await MainActor.run {
                    self.previewData = data
                    self.isDetecting = false
                    if data.roads.isEmpty {
                        self.errorText = OSMBuilderError.noRoadsFound.localizedDescription
                    } else {
                        self.statusText = "Detected \(data.roads.count) road way(s) and \(data.buildings.count) building(s). Review the cyan/orange preview on the map, then click Build & Open Network."
                    }
                }
            } catch {
                await MainActor.run {
                    self.isDetecting = false
                    self.errorText = error.localizedDescription
                }
            }
        }
    }

    private func buildAndCommitNetwork() {
        guard let area = selectionArea else { return }
        isBuilding = true
        errorText = nil
        statusText = previewData == nil ? "Fetching roads, buildings & elevations..." : "Generating connected hydraulic network & fetching elevations..."
        let existingPreview = previewData
        let opts = options
        let shouldAutoRun = autoRunAfterBuild

        Task.detached {
            do {
                let extracted: OSMExtractedData
                if let cached = existingPreview {
                    extracted = cached
                } else {
                    extracted = try await OSMOverpassClient().fetch(
                        area: area,
                        includeServiceRoads: opts.includeServiceRoads,
                        includeBuildings: opts.connectionMode != .roadsOnly
                    )
                }

                let builder = OSMNetworkBuilder()
                if opts.targetEngine == .swmm {
                    let built = try await builder.buildSWMMAsync(from: extracted, area: area, options: opts)
                    await MainActor.run {
                        self.state.engineMode = .swmm
                        self.state.swmmUndoStack.append(self.state.swmmModel)
                        self.state.swmmModel = built.model
                        self.state.projectCRS = built.crs
                        self.state.swmmResults = nil
                        self.state.swmmSelection = nil
                        self.state.currentFileURL = nil
                        self.state.isDirty = true
                        self.state.mapUnderlayMode = .hybrid
                        self.state.requestFullExtent()
                        self.state.lastRunMessage = "Auto-built SWMM: \(built.model.allNodeIDs.count) nodes, \(built.model.conduits.count) conduits (\(built.connectedBuildings) buildings)"
                        self.isBuilding = false
                        self.dismiss()
                        if shouldAutoRun {
                            self.state.runAnalysis(showPopup: false)
                        }
                    }
                } else {
                    let built = try await builder.buildEPANETAsync(from: extracted, area: area, options: opts)
                    await MainActor.run {
                        self.state.engineMode = .epanet
                        self.state.undoStack.append(self.state.model)
                        self.state.model = built.model
                        self.state.projectCRS = built.crs
                        self.state.results = nil
                        self.state.selectedElement = nil
                        self.state.currentFileURL = nil
                        self.state.isDirty = true
                        self.state.mapUnderlayMode = .hybrid
                        self.state.requestFullExtent()
                        self.state.lastRunMessage = "Auto-built EPANET: \(built.model.allNodeIDs.count) nodes, \(built.model.pipes.count) pipes (\(built.connectedBuildings) buildings)"
                        self.isBuilding = false
                        self.dismiss()
                        if shouldAutoRun {
                            self.state.runAnalysis(showPopup: false)
                        }
                    }
                }
            } catch {
                await MainActor.run {
                    self.isBuilding = false
                    self.errorText = error.localizedDescription
                }
            }
        }
    }
}
