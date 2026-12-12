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

// MARK: - Styled MKOverlay Subclasses

private final class SelectionAreaPolygonOverlay: MKPolygon {}
private final class SelectionAreaCircleOverlay: MKCircle {}
private final class PreviewRoadPolylineOverlay: MKPolyline {}
private final class PreviewBuildingPolygonOverlay: MKPolygon {}
private final class DraftPolygonPolylineOverlay: MKPolyline {}
private final class DraftVertexCircleOverlay: MKCircle {}

// MARK: - Interactive Apple Maps NSViewRepresentable (120Hz CAShapeLayer rubber-band + separated overlay layers)

private struct InteractiveAreaMapView: NSViewRepresentable {
    @Binding var drawTool: AreaDrawTool
    @Binding var mapType: MKMapType
    var useOpenStreetMap: Bool
    @Binding var selectionArea: MapSelectionArea?
    @Binding var draftPolygonPoints: [GeoCoordinate]
    @Binding var searchTargetRegion: MKCoordinateRegion?
    var previewData: OSMExtractedData?
    var onBeforeSelectionMutate: () -> Void
    var onUndo: () -> Void
    var onRedo: () -> Void
    var onBackspace: () -> Bool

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

        let defaultRegion = searchTargetRegion ?? MKCoordinateRegion(
            center: CLLocationCoordinate2D(latitude: 39.9208, longitude: 32.8541),
            span: MKCoordinateSpan(latitudeDelta: 0.012, longitudeDelta: 0.015)
        )
        container.mapView.setRegion(defaultRegion, animated: false)

        container.onFinishRectangle = { startPt, endPt in
            context.coordinator.commitRectangle(from: startPt, to: endPt, in: container.mapView)
        }
        container.onFinishCircle = { centerPt, edgePt in
            context.coordinator.commitCircle(center: centerPt, edge: edgePt, in: container.mapView)
        }
        container.onPolygonClick = { pt, clickCount in
            context.coordinator.handlePolygonClick(at: pt, clickCount: clickCount, in: container.mapView)
        }
        container.onUndo = { context.coordinator.parent.onUndo() }
        container.onRedo = { context.coordinator.parent.onRedo() }
        container.onBackspace = { context.coordinator.parent.onBackspace() }

        return container
    }

    func updateNSView(_ container: AreaSelectionContainerView, context: Context) {
        context.coordinator.parent = self
        container.activeDrawTool = drawTool
        container.onUndo = { context.coordinator.parent.onUndo() }
        container.onRedo = { context.coordinator.parent.onRedo() }
        container.onBackspace = { context.coordinator.parent.onBackspace() }

        if !useOpenStreetMap && container.mapView.mapType != mapType {
            container.mapView.mapType = mapType
        }

        if let region = searchTargetRegion {
            container.mapView.setRegion(region, animated: true)
            DispatchQueue.main.async {
                self.searchTargetRegion = nil
            }
        }

        context.coordinator.syncBasemap(on: container.mapView, useOSM: useOpenStreetMap)
        context.coordinator.syncOverlays(on: container.mapView)
    }

    final class Coordinator: NSObject, MKMapViewDelegate {
        var parent: InteractiveAreaMapView
        private var osmOverlay: OSMTileOverlay?
        private var selectionOverlays: [MKOverlay] = []
        private var previewOverlays: [MKOverlay] = []
        private var lastSelectionSig: String = ""
        private var lastPreviewSig: String = ""

        func syncBasemap(on mapView: MKMapView, useOSM: Bool) {
            if useOSM {
                if osmOverlay == nil {
                    let overlay = OSMTileOverlay()
                    osmOverlay = overlay
                    mapView.addOverlay(overlay, level: .aboveLabels)
                }
            } else if let existing = osmOverlay {
                mapView.removeOverlay(existing)
                osmOverlay = nil
            }
        }

        init(_ parent: InteractiveAreaMapView) {
            self.parent = parent
        }

        func commitRectangle(from startPt: CGPoint, to endPt: CGPoint, in mapView: MKMapView) {
            let c1 = mapView.convert(startPt, toCoordinateFrom: mapView)
            let c2 = mapView.convert(endPt, toCoordinateFrom: mapView)
            let south = min(c1.latitude, c2.latitude)
            let north = max(c1.latitude, c2.latitude)
            let west = min(c1.longitude, c2.longitude)
            let east = max(c1.longitude, c2.longitude)
            guard (north - south) > 1e-6 && (east - west) > 1e-6 else { return }
            parent.onBeforeSelectionMutate()
            parent.draftPolygonPoints = []
            parent.selectionArea = .rectangle(south: south, west: west, north: north, east: east)
        }

        func commitCircle(center centerPt: CGPoint, edge edgePt: CGPoint, in mapView: MKMapView) {
            let c1 = mapView.convert(centerPt, toCoordinateFrom: mapView)
            let c2 = mapView.convert(edgePt, toCoordinateFrom: mapView)
            let centerGeo = GeoCoordinate(latitude: c1.latitude, longitude: c1.longitude)
            let edgeGeo = GeoCoordinate(latitude: c2.latitude, longitude: c2.longitude)
            let r = max(25.0, MapSelectionArea.haversineMeters(centerGeo, edgeGeo))
            parent.onBeforeSelectionMutate()
            parent.draftPolygonPoints = []
            parent.selectionArea = .circle(center: centerGeo, radiusMeters: r)
        }

        func handlePolygonClick(at pt: CGPoint, clickCount: Int, in mapView: MKMapView) {
            let cl = mapView.convert(pt, toCoordinateFrom: mapView)
            let geo = GeoCoordinate(latitude: cl.latitude, longitude: cl.longitude)
            if clickCount >= 2 && parent.draftPolygonPoints.count >= 3 {
                parent.onBeforeSelectionMutate()
                parent.selectionArea = .polygon(parent.draftPolygonPoints)
                parent.drawTool = .navigate
                return
            }
            parent.onBeforeSelectionMutate()
            parent.draftPolygonPoints.append(geo)
            if parent.draftPolygonPoints.count >= 3 {
                parent.selectionArea = .polygon(parent.draftPolygonPoints)
            } else {
                parent.selectionArea = nil
            }
        }

        func syncOverlays(on mapView: MKMapView) {
            // 1. Update preview overlays ONLY when OSM previewData actually changes (never during area redraws!)
            let pSig = "\(parent.previewData?.roads.count ?? -1)|\(parent.previewData?.buildings.count ?? -1)|\(parent.previewData?.roads.first?.id ?? 0)"
            if pSig != lastPreviewSig {
                lastPreviewSig = pSig
                if !previewOverlays.isEmpty {
                    mapView.removeOverlays(previewOverlays)
                    previewOverlays.removeAll()
                }
                if let preview = parent.previewData {
                    var added: [MKOverlay] = []
                    for b in preview.buildings.prefix(1500) {
                        let coords = b.coordinates.map { CLLocationCoordinate2D(latitude: $0.latitude, longitude: $0.longitude) }
                        if coords.count >= 3 {
                            added.append(PreviewBuildingPolygonOverlay(coordinates: coords, count: coords.count))
                        }
                    }
                    for r in preview.roads {
                        let coords = r.coordinates.map { CLLocationCoordinate2D(latitude: $0.latitude, longitude: $0.longitude) }
                        if coords.count >= 2 {
                            added.append(PreviewRoadPolylineOverlay(coordinates: coords, count: coords.count))
                        }
                    }
                    previewOverlays = added
                    mapView.addOverlays(added)
                }
            }

            // 2. Update selection overlays independently (fast!)
            let sSig = "\(String(describing: parent.selectionArea))|\(parent.draftPolygonPoints.count)"
            if sSig != lastSelectionSig {
                lastSelectionSig = sSig
                if !selectionOverlays.isEmpty {
                    mapView.removeOverlays(selectionOverlays)
                    selectionOverlays.removeAll()
                }
                var added: [MKOverlay] = []
                if let area = parent.selectionArea {
                    switch area {
                    case .rectangle(let s, let w, let n, let e):
                        let pts = [
                            CLLocationCoordinate2D(latitude: s, longitude: w),
                            CLLocationCoordinate2D(latitude: s, longitude: e),
                            CLLocationCoordinate2D(latitude: n, longitude: e),
                            CLLocationCoordinate2D(latitude: n, longitude: w)
                        ]
                        added.append(SelectionAreaPolygonOverlay(coordinates: pts, count: pts.count))
                    case .circle(let center, let radius):
                        let cl = CLLocationCoordinate2D(latitude: center.latitude, longitude: center.longitude)
                        added.append(SelectionAreaCircleOverlay(center: cl, radius: radius))
                    case .polygon(let pts):
                        let coords = pts.map { CLLocationCoordinate2D(latitude: $0.latitude, longitude: $0.longitude) }
                        if coords.count >= 3 {
                            added.append(SelectionAreaPolygonOverlay(coordinates: coords, count: coords.count))
                        }
                    }
                }
                if !parent.draftPolygonPoints.isEmpty {
                    if parent.draftPolygonPoints.count == 2 {
                        let coords = parent.draftPolygonPoints.map { CLLocationCoordinate2D(latitude: $0.latitude, longitude: $0.longitude) }
                        added.append(DraftPolygonPolylineOverlay(coordinates: coords, count: coords.count))
                    }
                    let meterPerPx = max(4.0, mapView.region.span.latitudeDelta * 111_000.0 / max(200.0, mapView.bounds.height) * 5.0)
                    for pt in parent.draftPolygonPoints {
                        let cl = CLLocationCoordinate2D(latitude: pt.latitude, longitude: pt.longitude)
                        added.append(DraftVertexCircleOverlay(center: cl, radius: meterPerPx))
                    }
                }
                selectionOverlays = added
                mapView.addOverlays(added)
            }
        }

        func mapView(_ mapView: MKMapView, rendererFor overlay: MKOverlay) -> MKOverlayRenderer {
            if let tile = overlay as? MKTileOverlay {
                return MKTileOverlayRenderer(tileOverlay: tile)
            }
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
                r.lineWidth = 2.4
                return r
            }
            if let bldg = overlay as? PreviewBuildingPolygonOverlay {
                let r = MKPolygonRenderer(polygon: bldg)
                r.fillColor = NSColor.systemOrange.withAlphaComponent(0.32)
                r.strokeColor = NSColor.systemOrange
                r.lineWidth = 0.8
                return r
            }
            return MKOverlayRenderer(overlay: overlay)
        }
    }
}

/// Container NSView hosting MKMapView + hardware-accelerated CAShapeLayer rubber-band view for 120 FPS dragging.
private final class AreaSelectionContainerView: NSView {
    let mapView = MKMapView()
    private let captureView = DrawCaptureOverlayView()
    private var keyMonitor: Any?

    var activeDrawTool: AreaDrawTool = .navigate {
        didSet {
            captureView.activeDrawTool = activeDrawTool
            captureView.isHidden = (activeDrawTool == .navigate)
            window?.invalidateCursorRects(for: self)
        }
    }

    var onFinishRectangle: ((CGPoint, CGPoint) -> Void)? {
        didSet { captureView.onFinishRectangle = onFinishRectangle }
    }
    var onFinishCircle: ((CGPoint, CGPoint) -> Void)? {
        didSet { captureView.onFinishCircle = onFinishCircle }
    }
    var onPolygonClick: ((CGPoint, Int) -> Void)? {
        didSet { captureView.onPolygonClick = onPolygonClick }
    }
    var onUndo: (() -> Void)?
    var onRedo: (() -> Void)?
    var onBackspace: (() -> Bool)?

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

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        removeKeyMonitor()
        guard window != nil else { return }
        keyMonitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
            guard let self, let win = self.window, event.window === win else { return event }
            if win.firstResponder is NSTextView || win.firstResponder is NSTextField {
                return event
            }
            let mods = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
            let chars = event.charactersIgnoringModifiers?.lowercased()
            if chars == "z" && (mods == .command || mods == .control) {
                self.onUndo?()
                return nil
            }
            if chars == "z" && (mods == [.command, .shift] || mods == [.control, .shift]) {
                self.onRedo?()
                return nil
            }
            if event.keyCode == 51 && mods.isEmpty {
                if self.onBackspace?() == true {
                    return nil
                }
            }
            return event
        }
    }

    private func removeKeyMonitor() {
        if let m = keyMonitor {
            NSEvent.removeMonitor(m)
            keyMonitor = nil
        }
    }

    deinit {
        removeKeyMonitor()
    }
}

/// GPU-composited rubber-band overlay view (0 SwiftUI re-renders during drag -> smooth 60/120 FPS).
private final class DrawCaptureOverlayView: NSView {
    weak var targetMapView: MKMapView?
    var activeDrawTool: AreaDrawTool = .navigate
    var onFinishRectangle: ((CGPoint, CGPoint) -> Void)?
    var onFinishCircle: ((CGPoint, CGPoint) -> Void)?
    var onPolygonClick: ((CGPoint, Int) -> Void)?

    private let rubberBandLayer = CAShapeLayer()
    private var dragStartLocal: CGPoint?
    private var dragStartMap: CGPoint?

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        wantsLayer = true
        rubberBandLayer.fillColor = NSColor.systemBlue.withAlphaComponent(0.18).cgColor
        rubberBandLayer.strokeColor = NSColor.systemBlue.cgColor
        rubberBandLayer.lineWidth = 2.2
        rubberBandLayer.lineDashPattern = [6, 4]
        layer?.addSublayer(rubberBandLayer)
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    override func resetCursorRects() {
        addCursorRect(bounds, cursor: .crosshair)
    }

    override func mouseDown(with event: NSEvent) {
        let localPt = convert(event.locationInWindow, from: nil)
        let mapPt = targetMapView?.convert(event.locationInWindow, from: nil) ?? localPt

        switch activeDrawTool {
        case .navigate:
            break
        case .rectangle, .circle:
            dragStartLocal = localPt
            dragStartMap = mapPt
            rubberBandLayer.path = nil
        case .polygon:
            onPolygonClick?(mapPt, event.clickCount)
        }
    }

    override func mouseDragged(with event: NSEvent) {
        guard let startLocal = dragStartLocal else { return }
        let curLocal = convert(event.locationInWindow, from: nil)

        CATransaction.begin()
        CATransaction.setDisableActions(true)
        switch activeDrawTool {
        case .rectangle:
            let rect = CGRect(
                x: min(startLocal.x, curLocal.x),
                y: min(startLocal.y, curLocal.y),
                width: abs(curLocal.x - startLocal.x),
                height: abs(curLocal.y - startLocal.y)
            )
            rubberBandLayer.path = CGPath(rect: rect, transform: nil)
        case .circle:
            let r = hypot(curLocal.x - startLocal.x, curLocal.y - startLocal.y)
            let rect = CGRect(x: startLocal.x - r, y: startLocal.y - r, width: r * 2, height: r * 2)
            rubberBandLayer.path = CGPath(ellipseIn: rect, transform: nil)
        case .polygon, .navigate:
            break
        }
        CATransaction.commit()
    }

    override func mouseUp(with event: NSEvent) {
        guard let startMap = dragStartMap else { return }
        let endMap = targetMapView?.convert(event.locationInWindow, from: nil) ?? convert(event.locationInWindow, from: nil)

        CATransaction.begin()
        CATransaction.setDisableActions(true)
        rubberBandLayer.path = nil
        CATransaction.commit()

        dragStartLocal = nil
        dragStartMap = nil

        switch activeDrawTool {
        case .rectangle:
            onFinishRectangle?(startMap, endMap)
        case .circle:
            onFinishCircle?(startMap, endMap)
        case .polygon, .navigate:
            break
        }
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
    @State private var mapStyleIndex: Int = 1 // 0=Standard, 1=Hybrid, 2=Satellite, 3=OSM
    @State private var searchQuery: String = ""
    @State private var searchTargetRegion: MKCoordinateRegion? = nil
    @State private var isSearchingPlace: Bool = false

    private struct SelectionSnapshot: Equatable {
        var area: MapSelectionArea?
        var draftPolygonPoints: [GeoCoordinate]
    }

    @State private var selectionArea: MapSelectionArea? = nil
    @State private var draftPolygonPoints: [GeoCoordinate] = []
    @State private var selectionUndoStack: [SelectionSnapshot] = []
    @State private var selectionRedoStack: [SelectionSnapshot] = []

    @State private var options = OSMNetworkBuildOptions()
    @State private var autoDesignEnabled: Bool = true
    @State private var autoRunAfterBuild: Bool = true

    @State private var previewData: OSMExtractedData? = nil
    @State private var isDetecting: Bool = false
    @State private var isBuilding: Bool = false
    @State private var statusText: String = "Draw a Rectangle, Circle, or Custom Polygon on the map to detect roads & buildings."
    @State private var errorText: String? = nil
    @State private var showAPISettings: Bool = false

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
                    Text("Select an area on Apple Maps or OpenStreetMap to extract roads, buildings & terrain elevations")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
                Spacer()
                Button {
                    showAPISettings = true
                } label: {
                    Label("API Settings", systemImage: "key.horizontal")
                        .font(.caption)
                }
                .controlSize(.small)
                .help("Configure custom Overpass server or Google Maps API key")
                Button("Close") { dismiss() }
                    .keyboardShortcut(.cancelAction)
            }
            .sheet(isPresented: $showAPISettings) {
                MapAPISettingsSheet()
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 10)
            Divider()

            HStack(spacing: 0) {
                // Left: Interactive Apple Map + Clean Non-Overlapping Control Bar
                VStack(spacing: 0) {
                    mapControlBar
                    Divider()
                    ZStack {
                        InteractiveAreaMapView(
                            drawTool: $drawTool,
                            mapType: currentMKMapType,
                            useOpenStreetMap: mapStyleIndex == 3,
                            selectionArea: $selectionArea,
                            draftPolygonPoints: $draftPolygonPoints,
                            searchTargetRegion: $searchTargetRegion,
                            previewData: previewData,
                            onBeforeSelectionMutate: recordSelectionUndo,
                            onUndo: undoSelection,
                            onRedo: redoSelection,
                            onBackspace: handleSelectionBackspace
                        )

                        // Top-right floating map style selector (keeps top toolbar spacious with zero clipping)
                        VStack {
                            HStack {
                                Spacer()
                                Picker("", selection: $mapStyleIndex) {
                                    Text("Standard").tag(0)
                                    Text("Hybrid").tag(1)
                                    Text("Satellite").tag(2)
                                    Text("OSM").tag(3)
                                }
                                .pickerStyle(.segmented)
                                .labelsHidden()
                                .frame(width: 235)
                                .controlSize(.small)
                                .padding(5)
                                .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: 8))
                            }
                            Spacer()
                            // Bottom-left floating status pill
                            HStack {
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
                                Spacer()
                                if mapStyleIndex == 3 {
                                    Text("© OpenStreetMap contributors")
                                        .font(.caption2)
                                        .foregroundStyle(.secondary)
                                        .padding(.horizontal, 8)
                                        .padding(.vertical, 4)
                                        .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: 6))
                                }
                            }
                        }
                        .padding(10)
                    }
                }
                .frame(minWidth: 620, maxWidth: .infinity, maxHeight: .infinity)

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
                                    Toggle("Fetch terrain elevations (DEM / Google Maps)", isOn: $options.fetchElevations)
                                    if options.targetEngine == .swmm {
                                        Toggle("Generate stormwater subcatchments & IDF storm", isOn: $options.generateStormSubcatchments)
                                        if options.generateStormSubcatchments {
                                            Picker("Design Storm", selection: $options.designStormReturnPeriodYears) {
                                                Text("5-Year Storm").tag(5)
                                                Text("10-Year Storm").tag(10)
                                                Text("25-Year Storm").tag(25)
                                                Text("50-Year Storm").tag(50)
                                            }
                                            .controlSize(.small)
                                        }
                                    }
                                    Toggle("Auto-design pipes, slopes & PRVs", isOn: $autoDesignEnabled)
                                    if autoDesignEnabled {
                                        Picker("Standard", selection: $state.designStandard) {
                                            ForEach(DesignStandard.allCases) { std in
                                                Text(std.rawValue).tag(std)
                                            }
                                        }
                                        .controlSize(.small)
                                    }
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
                .frame(width: 320)
            }
        }
        .frame(width: 1080, height: 700)
        .onAppear {
            options.targetEngine = state.engineMode
            if state.engineMode == .swmm {
                options.mainDiameterMM = 300
                options.lateralDiameterMM = 150
                options.roughness = 0.013
            }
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
        .onChange(of: options.targetEngine) { _, newEngine in
            if newEngine == .swmm {
                options.mainDiameterMM = 300
                options.lateralDiameterMM = 150
                options.roughness = 0.013
            } else {
                options.mainDiameterMM = 150
                options.lateralDiameterMM = 50
                options.roughness = 130.0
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
            .frame(width: 210)

            Divider().frame(height: 18)

            // Draw shape tools (zero wrapping / zero clipping)
            ForEach(AreaDrawTool.allCases) { tool in
                Button {
                    drawTool = tool
                } label: {
                    HStack(spacing: 4) {
                        Image(systemName: tool.systemImage)
                        Text(tool.rawValue).font(.caption).lineLimit(1)
                    }
                    .fixedSize()
                    .padding(.horizontal, 8)
                    .padding(.vertical, 4)
                    .background(drawTool == tool ? Color.accentColor : Color.clear, in: RoundedRectangle(cornerRadius: 5))
                    .foregroundStyle(drawTool == tool ? .white : .primary)
                }
                .buttonStyle(.plain)
            }

            Spacer(minLength: 4)

            Button {
                undoSelection()
            } label: {
                Image(systemName: "arrow.uturn.backward")
            }
            .controlSize(.small)
            .disabled(selectionUndoStack.isEmpty)
            .help("Undo selection change (⌘Z / ⌃Z)")

            if drawTool == .polygon && draftPolygonPoints.count >= 3 {
                Button("Finish") {
                    recordSelectionUndo()
                    selectionArea = .polygon(draftPolygonPoints)
                    drawTool = .navigate
                }
                .controlSize(.small)
                .buttonStyle(.borderedProminent)
                .fixedSize()
            }

            if selectionArea != nil || !draftPolygonPoints.isEmpty {
                Button("Clear") {
                    recordSelectionUndo()
                    selectionArea = nil
                    draftPolygonPoints = []
                    previewData = nil
                    errorText = nil
                    statusText = "Selection cleared. Draw a new area on the map."
                }
                .controlSize(.small)
                .fixedSize()
            }
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 7)
        .background(Color(nsColor: .controlBackgroundColor))
    }

    private func recordSelectionUndo() {
        selectionUndoStack.append(SelectionSnapshot(area: selectionArea, draftPolygonPoints: draftPolygonPoints))
        if selectionUndoStack.count > 100 { selectionUndoStack.removeFirst() }
        selectionRedoStack.removeAll()
    }

    private func undoSelection() {
        guard let prev = selectionUndoStack.popLast() else { return }
        selectionRedoStack.append(SelectionSnapshot(area: selectionArea, draftPolygonPoints: draftPolygonPoints))
        selectionArea = prev.area
        draftPolygonPoints = prev.draftPolygonPoints
        previewData = nil
        errorText = nil
    }

    private func redoSelection() {
        guard let next = selectionRedoStack.popLast() else { return }
        selectionUndoStack.append(SelectionSnapshot(area: selectionArea, draftPolygonPoints: draftPolygonPoints))
        selectionArea = next.area
        draftPolygonPoints = next.draftPolygonPoints
        previewData = nil
        errorText = nil
    }

    private func handleSelectionBackspace() -> Bool {
        guard !draftPolygonPoints.isEmpty else { return false }
        recordSelectionUndo()
        draftPolygonPoints.removeLast()
        selectionArea = draftPolygonPoints.count >= 3 ? .polygon(draftPolygonPoints) : nil
        previewData = nil
        return true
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
        let shouldAutoDesign = autoDesignEnabled
        let chosenStandard = state.designStandard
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
                    let designed = shouldAutoDesign ? NetworkAutoDesigner().autoDesignSWMM(model: built.model, standard: chosenStandard) : nil
                    let finalModel = designed?.model ?? built.model
                    let finalResults = designed?.results
                    let summaryMsg = designed?.summary ?? "Auto-built SWMM: \(finalModel.allNodeIDs.count) nodes, \(finalModel.conduits.count) conduits (\(built.connectedBuildings) buildings)"
                    await MainActor.run {
                        self.state.engineMode = .swmm
                        self.state.swmmUndoStack.append(self.state.swmmModel)
                        self.state.swmmRedoStack.removeAll()
                        self.state.swmmModel = finalModel
                        self.state.projectCRS = built.crs
                        self.state.lastExtractedOSMData = extracted
                        self.state.swmmResults = finalResults
                        self.state.currentPeriod = 0
                        self.state.swmmSelection = nil
                        self.state.activeTrace = nil
                        self.state.lastReviewReport = nil
                        self.state.regionSelectedNodes.removeAll()
                        self.state.regionSelectedLinks.removeAll()
                        self.state.currentFileURL = nil
                        self.state.isDirty = true
                        self.state.mapUnderlayMode = self.mapStyleIndex == 3 ? .openStreetMap : .hybrid
                        self.state.requestFullExtent()
                        self.state.lastRunMessage = summaryMsg
                        self.isBuilding = false
                        self.dismiss()
                        if shouldAutoRun && finalResults == nil {
                            self.state.runAnalysis(showPopup: false)
                        }
                    }
                } else {
                    let built = try await builder.buildEPANETAsync(from: extracted, area: area, options: opts)
                    let designed = shouldAutoDesign ? NetworkAutoDesigner().autoDesignEPANET(model: built.model, standard: chosenStandard) : nil
                    let finalModel = designed?.model ?? built.model
                    let finalResults = designed?.results
                    let summaryMsg = designed?.summary ?? "Auto-built EPANET: \(finalModel.allNodeIDs.count) nodes, \(finalModel.pipes.count) pipes (\(built.connectedBuildings) buildings)"
                    await MainActor.run {
                        self.state.engineMode = .epanet
                        self.state.undoStack.append(self.state.model)
                        self.state.redoStack.removeAll()
                        self.state.model = finalModel
                        self.state.projectCRS = built.crs
                        self.state.lastExtractedOSMData = extracted
                        self.state.results = finalResults
                        self.state.currentPeriod = 0
                        self.state.selectedElement = nil
                        self.state.activeTrace = nil
                        self.state.lastReviewReport = nil
                        self.state.regionSelectedNodes.removeAll()
                        self.state.regionSelectedLinks.removeAll()
                        self.state.currentFileURL = nil
                        self.state.isDirty = true
                        self.state.mapUnderlayMode = self.mapStyleIndex == 3 ? .openStreetMap : .hybrid
                        self.state.requestFullExtent()
                        self.state.lastRunMessage = summaryMsg
                        self.isBuilding = false
                        self.dismiss()
                        if shouldAutoRun && finalResults == nil {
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
