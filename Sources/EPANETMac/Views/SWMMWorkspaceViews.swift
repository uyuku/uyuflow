import SwiftUI
import AppKit
import MapKit
import Charts
import EPANETCore

// MARK: - File -> New Project Chooser (EPANET vs SWMM)

struct NewProjectChooserSheet: View {
    @ObservedObject var state: AppState
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("Create New Network Project")
                .font(.title3).bold()
            Text("Choose the hydraulic solver engine for your project:")
                .font(.subheadline)
                .foregroundStyle(.secondary)

            HStack(spacing: 14) {
                engineCard(
                    title: "Water Supply (EPANET 2.3)",
                    subtitle: "Pressurized full-pipe networks",
                    bullets: "Junctions, Reservoirs, Tanks, Pipes, Pumps, Valves • DDA & PDA • Water Quality & Resilience",
                    icon: "drop.fill",
                    tint: .blue
                ) {
                    state.newProject(mode: .epanet)
                    dismiss()
                }

                engineCard(
                    title: "Sewer & Drainage (SWMM 5.2)",
                    subtitle: "Gravity open-channel & surcharge networks",
                    bullets: "Manholes, Outfalls, Storage Units, Conduits, Orifices, Weirs • Dynamic & Kinematic Wave",
                    icon: "arrow.down.to.line.circle.fill",
                    tint: .teal
                ) {
                    state.newProject(mode: .swmm)
                    dismiss()
                }
            }

            Divider()

            HStack(spacing: 10) {
                Menu("Open Sample...") {
                    ForEach(state.epanetSampleURLs(), id: \.self) { url in
                        Button("EPANET: \(url.lastPathComponent)") {
                            state.openFile(url: url, autoRun: true)
                            dismiss()
                        }
                    }
                    Divider()
                    ForEach(state.swmmSampleURLs(), id: \.self) { url in
                        Button("SWMM: \(url.lastPathComponent)") {
                            state.openFile(url: url, autoRun: true)
                            dismiss()
                        }
                    }
                    Button("SWMM: Sample Gravity Sewer (Built-in)") {
                        state.openSampleSWMM()
                        dismiss()
                    }
                }
                Button("Open .inp / .net File...") {
                    dismiss()
                    state.openPanelAndLoad()
                }
                Button("Import KML / KMZ...") {
                    dismiss()
                    state.activeSheet = .kmlImport
                }
                Spacer()
                Button("Cancel") { dismiss() }
                    .keyboardShortcut(.cancelAction)
            }
        }
        .padding(20)
        .frame(width: 640)
    }

    private func engineCard(
        title: String,
        subtitle: String,
        bullets: String,
        icon: String,
        tint: Color,
        action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Image(systemName: icon)
                        .font(.title2)
                        .foregroundStyle(tint)
                    Spacer()
                }
                Text(title)
                    .font(.headline)
                    .foregroundStyle(.primary)
                Text(subtitle)
                    .font(.caption)
                    .fontWeight(.semibold)
                    .foregroundStyle(tint)
                Text(bullets)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                Spacer(minLength: 4)
            }
            .padding(14)
            .frame(maxWidth: .infinity, minHeight: 155, alignment: .topLeading)
            .background(tint.opacity(0.08), in: RoundedRectangle(cornerRadius: 10))
            .overlay(RoundedRectangle(cornerRadius: 10).stroke(tint.opacity(0.35), lineWidth: 1))
        }
        .buttonStyle(.plain)
    }
}

// MARK: - SWMM 5.2 Canvas & Apple MapKit View

struct SWMMCanvasView: View {
    @ObservedObject var state: AppState
    @State private var viewportSize: CGSize = CGSize(width: 900, height: 600)
    private enum DraggingVertexTarget {
        case conduit(id: String, index: Int)
        case subcatchment(id: String, index: Int)
    }

    @State private var dragStartOffset: CGSize? = nil
    @State private var draggingNodeID: String? = nil
    @State private var draggingNodeIDs: Set<String> = []
    @State private var dragStartNodeCoords: [String: Point2D] = [:]
    @State private var dragStartConduitVertices: [String: [Point2D]] = [:]
    @State private var dragStartScale: Double = 1.0
    @State private var draggingVertex: DraggingVertexTarget? = nil
    @State private var regionDragRect: CGRect? = nil
    @State private var hasRecordedDragUndo: Bool = false
    @State private var hoverPoint: CGPoint? = nil
    @State private var hoveredInfo: String? = nil
    @State private var mapPosition: MapCameraPosition = .automatic
    @State private var latestMapRegion: MKCoordinateRegion? = nil
    @State private var mapCameraTick: Int = 0
    @State private var baseZoomBeforeMagnify: Double = 1.0
    @State private var mapSearchQuery: String = ""
    @State private var showCRSPopover: Bool = false

    var body: some View {
        GeometryReader { geo in
            ZStack {
                if state.mapUnderlayMode.usesAppleMapKit {
                    geoMapView(size: geo.size)
                } else {
                    schematicView(size: geo.size)
                }

                // Legends
                VStack(alignment: .leading, spacing: 8) {
                    if state.showNodeLegend, let res = state.swmmResults, res.succeeded {
                        let nr = res.nodeRange(parameter: state.swmmNodeParam, period: state.currentPeriod)
                        SWMMLegendCard(title: "\(state.swmmNodeParam.rawValue) (\(state.swmmNodeParam.unit(flowUnits: res.flowUnits)))", minVal: nr.min, maxVal: nr.max)
                    }
                    if state.showLinkLegend, let res = state.swmmResults, res.succeeded {
                        let lr = res.linkRange(parameter: state.swmmLinkParam, period: state.currentPeriod)
                        SWMMLegendCard(title: "\(state.swmmLinkParam.rawValue) (\(state.swmmLinkParam.unit(flowUnits: res.flowUnits)))", minVal: lr.min, maxVal: lr.max)
                    }
                    Spacer()
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(12)
                .allowsHitTesting(false)

                if state.showTimeLegend, let res = state.swmmResults, res.succeeded {
                    VStack {
                        HStack {
                            Spacer()
                            VStack(alignment: .trailing, spacing: 2) {
                                Text("SWMM 5.2")
                                    .font(.system(size: 10, weight: .semibold))
                                    .foregroundStyle(.teal)
                                Text("\(res.formattedTime(at: state.currentPeriod)) hrs")
                                    .font(.system(size: 13, weight: .bold, design: .monospaced))
                            }
                            .padding(.horizontal, 10)
                            .padding(.vertical, 6)
                            .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: 7))
                        }
                        Spacer()
                    }
                    .padding(12)
                    .allowsHitTesting(false)
                }

                if let info = hoveredInfo {
                    VStack {
                        Spacer()
                        HStack {
                            Spacer()
                            Text(info)
                                .font(.system(size: 11, design: .monospaced))
                                .padding(.horizontal, 9)
                                .padding(.vertical, 5)
                                .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: 6))
                        }
                    }
                    .padding(12)
                    .allowsHitTesting(false)
                }

                // Lift station decision chip shown on BOTH Schematic and Apple Maps for selected/detected basins & infeasible reaches
                if let liftTarget = activeLiftStationOverlayTarget() {
                    VStack {
                        HStack {
                            Spacer()
                            HStack(spacing: 8) {
                                Image(systemName: "arrow.up.circle.fill")
                                    .foregroundStyle(.orange)
                                VStack(alignment: .leading, spacing: 1) {
                                    Text(liftTarget.title)
                                        .font(.system(size: 11, weight: .semibold))
                                    Text("Options: raise cap • reroute • deep trench • lift station")
                                        .font(.system(size: 9.5))
                                        .foregroundStyle(.secondary)
                                }
                                Button("Lift Station...") {
                                    state.activeSheet = .liftStation(targetID: liftTarget.id, targetKind: liftTarget.kind)
                                }
                                .buttonStyle(.borderedProminent)
                                .tint(.orange)
                                .controlSize(.small)
                            }
                            .padding(.horizontal, 10)
                            .padding(.vertical, 6)
                            .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: 8))
                            .overlay(RoundedRectangle(cornerRadius: 8).stroke(Color.orange.opacity(0.45), lineWidth: 1))
                        }
                        Spacer()
                    }
                    .padding(.top, state.showTimeLegend && state.swmmResults?.succeeded == true ? 62 : 12)
                    .padding(.trailing, 12)
                }
            }
            .clipped()
            .onAppear {
                viewportSize = geo.size
                baseZoomBeforeMagnify = state.zoomScale
                registerSnapshotCapture(size: geo.size)
                fitMapToSWMM()
            }
            .onChange(of: geo.size) { _, newSize in
                viewportSize = newSize
                registerSnapshotCapture(size: newSize)
            }
            .onChange(of: state.zoomScale) { _, newZoom in
                if draggingNodeID == nil && draggingNodeIDs.isEmpty && dragStartOffset == nil {
                    baseZoomBeforeMagnify = newZoom
                }
            }
            .onChange(of: state.fitRequestToken) { _, _ in
                baseZoomBeforeMagnify = state.zoomScale
                fitMapToSWMM()
            }
            .onChange(of: state.mapZoomRequest.token) { _, _ in
                guard state.mapUnderlayMode.usesAppleMapKit, let reg = latestMapRegion else { return }
                let f = state.mapZoomRequest.factor
                let newSpan = MKCoordinateSpan(
                    latitudeDelta: max(0.0002, min(120, reg.span.latitudeDelta / f)),
                    longitudeDelta: max(0.0002, min(180, reg.span.longitudeDelta / f))
                )
                mapPosition = .region(MKCoordinateRegion(center: reg.center, span: newSpan))
            }
            .onChange(of: state.centerOnWorldPoint) { _, pt in
                guard let pt else { return }
                if state.mapUnderlayMode.usesAppleMapKit {
                    let g = CoordinateTransform(crs: state.projectCRS).toWGS84(pt)
                    mapPosition = .region(MKCoordinateRegion(
                        center: CLLocationCoordinate2D(latitude: g.latitude, longitude: g.longitude),
                        span: MKCoordinateSpan(latitudeDelta: 0.008, longitudeDelta: 0.008)
                    ))
                } else {
                    let sPt = worldToScreen(pt, size: viewportSize)
                    state.panOffset.width += (viewportSize.width / 2 - sPt.x)
                    state.panOffset.height += (viewportSize.height / 2 - sPt.y)
                }
                state.centerOnWorldPoint = nil
            }
            .onChange(of: state.mapUnderlayMode) { _, mode in if mode.usesAppleMapKit { fitMapToSWMM() } }
            .onChange(of: state.projectCRS) { _, _ in if state.mapUnderlayMode.usesAppleMapKit { fitMapToSWMM() } }
            .onChange(of: state.swmmModel) { _, _ in
                if state.mapUnderlayMode.usesAppleMapKit {
                    DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) {
                        mapCameraTick &+= 1
                    }
                }
            }
        }
    }

    private func schematicView(size: CGSize) -> some View {
        let isOSM = state.mapUnderlayMode == .openStreetMap
        return ZStack {
            (isOSM
                ? Color(red: 0.95, green: 0.96, blue: 0.94)
                : (state.mapOptions.darkCanvasBackground ? Color(red: 0.09, green: 0.11, blue: 0.14) : Color.white))
            if isOSM {
                OSMTileBackdropView(
                    crs: state.projectCRS,
                    bounds: state.swmmModel.computedBounds,
                    zoomScale: state.zoomScale,
                    panOffset: state.panOffset,
                    viewportSize: size
                )
            }
            swmmCanvas(size: size, geoProjector: nil, renderTick: 0)
                .contentShape(Rectangle())
                .gesture(DragGesture(minimumDistance: 3).onChanged { v in
                    switch state.activeTool {
                    case .pan:
                        if dragStartOffset == nil { dragStartOffset = state.panOffset }
                        state.panOffset = CGSize(
                            width: (dragStartOffset?.width ?? 0) + v.translation.width,
                            height: (dragStartOffset?.height ?? 0) + v.translation.height
                        )
                    case .selectRegion:
                        if draggingNodeIDs.isEmpty && regionDragRect == nil {
                            if let hit = hitTestNode(at: v.startLocation, size: size, geoProjector: nil),
                               state.regionSelectedNodes.contains(hit.id),
                               !state.regionSelectedNodes.isEmpty {
                                beginSWMMNodeGroupDrag(nodeIDs: state.regionSelectedNodes, size: size)
                            }
                        }
                        if !draggingNodeIDs.isEmpty {
                            applySWMMNodeGroupDrag(translation: v.translation)
                        } else {
                            let x = min(v.startLocation.x, v.location.x)
                            let y = min(v.startLocation.y, v.location.y)
                            regionDragRect = CGRect(x: x, y: y, width: abs(v.location.x - v.startLocation.x), height: abs(v.location.y - v.startLocation.y))
                        }
                    case .selectVertex:
                        if draggingVertex == nil, let sel = state.swmmSelection {
                            if sel.kind == .conduit,
                               let idx = state.swmmModel.conduits.firstIndex(where: { $0.id == sel.id }) {
                                for (vi, vp) in state.swmmModel.conduits[idx].vertices.enumerated() {
                                    let sp = worldToScreen(vp, size: size)
                                    if hypot(sp.x - v.startLocation.x, sp.y - v.startLocation.y) < 12 {
                                        draggingVertex = .conduit(id: sel.id, index: vi)
                                        if !hasRecordedDragUndo {
                                            state.swmmUndoStack.append(state.swmmModel)
                                            if state.swmmUndoStack.count > 60 { state.swmmUndoStack.removeFirst() }
                                            state.swmmRedoStack.removeAll()
                                            hasRecordedDragUndo = true
                                        }
                                        break
                                    }
                                }
                            } else if sel.kind == .subcatchment,
                                      let idx = state.swmmModel.subcatchments.firstIndex(where: { $0.id == sel.id }) {
                                for (vi, vp) in state.swmmModel.subcatchments[idx].polygon.enumerated() {
                                    let sp = worldToScreen(vp, size: size)
                                    if hypot(sp.x - v.startLocation.x, sp.y - v.startLocation.y) < 12 {
                                        draggingVertex = .subcatchment(id: sel.id, index: vi)
                                        if !hasRecordedDragUndo {
                                            state.swmmUndoStack.append(state.swmmModel)
                                            if state.swmmUndoStack.count > 60 { state.swmmUndoStack.removeFirst() }
                                            state.swmmRedoStack.removeAll()
                                            hasRecordedDragUndo = true
                                        }
                                        break
                                    }
                                }
                            }
                        }
                        switch draggingVertex {
                        case .conduit(let cid, let vi):
                            if let idx = state.swmmModel.conduits.firstIndex(where: { $0.id == cid }),
                               vi < state.swmmModel.conduits[idx].vertices.count {
                                state.swmmModel.conduits[idx].vertices[vi] = screenToWorld(v.location, size: size)
                                if state.model.defaults.autoLength {
                                    let pts = state.swmmModel.polyline(for: cid)
                                    let len = swmmPolylineLength(pts)
                                    if len > 0.1 { state.swmmModel.conduits[idx].length = (len * 100).rounded() / 100.0 }
                                }
                                state.isDirty = true
                            }
                        case .subcatchment(let sid, let vi):
                            if let idx = state.swmmModel.subcatchments.firstIndex(where: { $0.id == sid }),
                               vi < state.swmmModel.subcatchments[idx].polygon.count {
                                state.swmmModel.subcatchments[idx].polygon[vi] = screenToWorld(v.location, size: size)
                                let isSI = state.swmmModel.options.flowUnits.isSI
                                let area = SWMMSubcatchment.computedArea(
                                    polygon: state.swmmModel.subcatchments[idx].polygon,
                                    isSI: isSI,
                                    crs: state.projectCRS
                                )
                                if area > 0 {
                                    state.swmmModel.subcatchments[idx].area = (area * 10_000).rounded() / 10_000.0
                                    state.swmmModel.subcatchments[idx].width = SWMMSubcatchment.suggestedWidth(areaInModelUnits: area, isSI: isSI)
                                }
                                state.isDirty = true
                            }
                        case nil:
                            break
                        }
                    default:
                        if draggingNodeIDs.isEmpty && dragStartOffset == nil {
                            if let hit = hitTestNode(at: v.startLocation, size: size, geoProjector: nil), state.activeTool == .selectObject {
                                if state.regionSelectedNodes.contains(hit.id) && state.regionSelectedNodes.count > 1 {
                                    beginSWMMNodeGroupDrag(nodeIDs: state.regionSelectedNodes, size: size)
                                } else {
                                    state.swmmSelection = hit
                                    state.regionSelectedNodes.removeAll()
                                    state.regionSelectedLinks.removeAll()
                                    beginSWMMNodeGroupDrag(nodeIDs: [hit.id], size: size)
                                }
                            } else {
                                dragStartOffset = state.panOffset
                            }
                        }
                        if !draggingNodeIDs.isEmpty {
                            applySWMMNodeGroupDrag(translation: v.translation)
                        } else if let off = dragStartOffset {
                            state.panOffset = CGSize(width: off.width + v.translation.width, height: off.height + v.translation.height)
                        }
                    }
                }.onEnded { _ in
                    if let rect = regionDragRect {
                        selectSWMMElementsInRect(rect, size: size)
                        regionDragRect = nil
                    }
                    dragStartOffset = nil
                    draggingNodeID = nil
                    draggingNodeIDs.removeAll()
                    dragStartNodeCoords.removeAll()
                    dragStartConduitVertices.removeAll()
                    draggingVertex = nil
                    hasRecordedDragUndo = false
                })
                .simultaneousGesture(
                    MagnificationGesture()
                        .onChanged { val in
                            state.zoomScale = max(0.15, min(40.0, baseZoomBeforeMagnify * val))
                        }
                        .onEnded { _ in
                            baseZoomBeforeMagnify = state.zoomScale
                        }
                )
                .onTapGesture { loc in
                    let worldPt = screenToWorld(loc, size: size)
                    let geo: GeoCoordinate? = isOSM ? CoordinateTransform(crs: state.projectCRS).toWGS84(worldPt) : nil
                    handleTap(at: loc, size: size, worldPt: worldPt, geo: geo, geoProjector: nil)
                }
                .onContinuousHover { phase in
                    switch phase {
                    case .active(let pt):
                        hoverPoint = pt
                        state.cursorWorldCoord = screenToWorld(pt, size: size)
                        hoveredInfo = hoverText(at: pt, size: size, geoProjector: nil)
                    case .ended:
                        hoverPoint = nil
                        hoveredInfo = nil
                    }
                }
                .overlay(
                    SWMMScrollWheelCatcher { deltaY, cursorLoc in
                        handleScrollZoom(deltaY: deltaY, cursorInView: cursorLoc, size: size)
                    }
                    .allowsHitTesting(false)
                )
            if let rect = regionDragRect {
                Rectangle()
                    .fill(Color.accentColor.opacity(0.12))
                    .overlay(
                        Rectangle()
                            .stroke(Color.accentColor, style: StrokeStyle(lineWidth: 1.2, dash: [5, 3]))
                    )
                    .frame(width: rect.width, height: rect.height)
                    .position(x: rect.midX, y: rect.midY)
                    .allowsHitTesting(false)
            }

            if isOSM {
                VStack {
                    Spacer()
                    HStack(spacing: 8) {
                        TextField("Jump to city or address...", text: $mapSearchQuery)
                            .textFieldStyle(.plain)
                            .font(.system(size: 11))
                            .frame(width: 160)
                            .onSubmit { searchLocation() }
                        Divider().frame(height: 14)
                        Image(systemName: "map.fill").foregroundStyle(.green)
                        Text(state.projectCRS.displayName).font(.system(size: 11))
                        Button("CRS...") { showCRSPopover.toggle() }
                            .controlSize(.mini)
                            .popover(isPresented: $showCRSPopover) {
                                SWMMQuickCRSPopover(state: state)
                            }
                        Button("Fit") { state.requestFullExtent() }.controlSize(.mini)
                        Divider().frame(height: 14)
                        Text("© OpenStreetMap")
                            .font(.system(size: 10))
                            .foregroundStyle(.secondary)
                    }
                    .padding(.horizontal, 10)
                    .padding(.vertical, 5)
                    .background(.ultraThinMaterial, in: Capsule())
                    .overlay(Capsule().stroke(Color.primary.opacity(0.18)))
                    .padding(.bottom, 12)
                }
            }
        }
    }

    private func handleScrollZoom(deltaY: CGFloat, cursorInView: CGPoint, size: CGSize) {
        guard abs(deltaY) > 0.01 else { return }
        let worldBefore = screenToWorld(cursorInView, size: size)
        let factor = exp(Double(deltaY) * 0.04)
        let clampedNewZoom = max(0.15, min(40.0, state.zoomScale * factor))
        state.zoomScale = clampedNewZoom
        baseZoomBeforeMagnify = clampedNewZoom
        let screenAfter = worldToScreen(worldBefore, size: size)
        state.panOffset.width += (cursorInView.x - screenAfter.x)
        state.panOffset.height += (cursorInView.y - screenAfter.y)
    }

    private func computedSWMMRegion() -> MKCoordinateRegion {
        let tf = CoordinateTransform(crs: state.projectCRS)
        if state.swmmModel.allNodeIDs.isEmpty {
            return MKCoordinateRegion(
                center: CLLocationCoordinate2D(latitude: 39.9208, longitude: 32.8541),
                span: MKCoordinateSpan(latitudeDelta: 0.04, longitudeDelta: 0.04)
            )
        }
        let b = state.swmmModel.computedBounds
        let sw = tf.toWGS84(Point2D(x: b.minX, y: b.minY))
        let ne = tf.toWGS84(Point2D(x: b.maxX, y: b.maxY))
        return MKCoordinateRegion(
            center: CLLocationCoordinate2D(latitude: (sw.latitude + ne.latitude) / 2, longitude: (sw.longitude + ne.longitude) / 2),
            span: MKCoordinateSpan(latitudeDelta: max(0.002, abs(ne.latitude - sw.latitude) * 1.4), longitudeDelta: max(0.002, abs(ne.longitude - sw.longitude) * 1.4))
        )
    }

    private static func mercatorY(_ latDeg: Double) -> Double {
        let clamped = max(-85.05112878, min(85.05112878, latDeg))
        return log(tan(.pi / 4.0 + clamped * .pi / 360.0))
    }

    private static func webMercatorProject(_ geo: GeoCoordinate, region: MKCoordinateRegion, size: CGSize) -> CGPoint {
        let lonSpan = max(1e-7, region.span.longitudeDelta)
        let halfLat = max(1e-7, region.span.latitudeDelta / 2.0)
        let topY = mercatorY(region.center.latitude + halfLat)
        let botY = mercatorY(region.center.latitude - halfLat)
        let midY = (topY + botY) * 0.5
        let spanY = max(1e-9, topY - botY)
        let x = size.width * 0.5 + CGFloat((geo.longitude - region.center.longitude) / lonSpan) * size.width
        let y = size.height * 0.5 - CGFloat((mercatorY(geo.latitude) - midY) / spanY) * size.height
        return CGPoint(x: x, y: y)
    }

    private static func webMercatorUnproject(_ pt: CGPoint, region: MKCoordinateRegion, size: CGSize) -> GeoCoordinate {
        let lonSpan = max(1e-7, region.span.longitudeDelta)
        let halfLat = max(1e-7, region.span.latitudeDelta / 2.0)
        let topY = mercatorY(region.center.latitude + halfLat)
        let botY = mercatorY(region.center.latitude - halfLat)
        let midY = (topY + botY) * 0.5
        let spanY = max(1e-9, topY - botY)
        let lon = region.center.longitude + Double((pt.x - size.width * 0.5) / max(1, size.width)) * lonSpan
        let my = midY - Double((pt.y - size.height * 0.5) / max(1, size.height)) * spanY
        let lat = (2.0 * atan(exp(my)) - .pi / 2.0) * 180.0 / .pi
        return GeoCoordinate(latitude: lat, longitude: lon)
    }

    private struct GeoSWMMLinkItem: Identifiable {
        let id: String
        let coordinates: [CLLocationCoordinate2D]
        let color: Color
        let width: CGFloat
        let isSelected: Bool
        let isTraced: Bool
        let isInfeasible: Bool
        let isDirectionConflict: Bool
    }

    private struct GeoSWMMSubcatchmentItem: Identifiable {
        let id: String
        let polygon: [CLLocationCoordinate2D]
        let centroid: CLLocationCoordinate2D
        let outletLeader: [CLLocationCoordinate2D]
        let isSelected: Bool
        let labelText: String?
    }

    private struct GeoSWMMNodeItem: Identifiable {
        let id: String
        let kind: SWMMElementKind
        let coordinate: CLLocationCoordinate2D
        let color: Color
        let isSelected: Bool
        let isTraced: Bool
        let isGroundFitReview: Bool
        let isBasin: Bool
        let labelText: String?
    }

    private func buildSWMMGeoData(tf: CoordinateTransform) -> (subcatchments: [GeoSWMMSubcatchmentItem], links: [GeoSWMMLinkItem], nodes: [GeoSWMMNodeItem]) {
        let m = state.swmmModel
        let opts = state.mapOptions
        let res = state.swmmResults
        let period = state.currentPeriod
        let coords = m.nodeCoordinatesMap()
        let sel = state.swmmSelection
        let regNodes = state.regionSelectedNodes
        let regLinks = state.regionSelectedLinks
        let trace = state.activeTrace
        let dark = opts.darkCanvasBackground || state.mapUnderlayMode == .hybrid || state.mapUnderlayMode == .satellite
        let nRange = res?.nodeRange(parameter: state.swmmNodeParam, period: period) ?? (min: 0, max: 1)
        let lRange = res?.linkRange(parameter: state.swmmLinkParam, period: period) ?? (min: 0, max: 1)

        func toCL(_ pt: Point2D) -> CLLocationCoordinate2D? {
            let g = tf.toWGS84(pt)
            guard g.latitude.isFinite, g.longitude.isFinite, abs(g.latitude) <= 85.0, abs(g.longitude) <= 180.0 else { return nil }
            return CLLocationCoordinate2D(latitude: g.latitude, longitude: g.longitude)
        }

        var clNodes: [String: CLLocationCoordinate2D] = [:]
        for (id, p) in coords { if let c = toCL(p) { clNodes[id] = c } }

        var links: [GeoSWMMLinkItem] = []
        let lw = CGFloat(opts.linkWidth) + 1.2
        let infeasibleIDs = state.infeasibleSWMMConduitIDs
        let dirConflictIDs = state.directionConflictSWMMConduitIDs
        let fitReviewNodeIDs = state.groundFitReviewSWMMNodeIDs
        let basinNodeIDs = state.rawTerrainBasinSWMMNodeIDs
        for c in m.conduits {
            guard let c1 = clNodes[c.fromNode], let c2 = clNodes[c.toNode] else { continue }
            let isInfeasible = infeasibleIDs.contains(c.id)
            let isDirConflict = !isInfeasible && dirConflictIDs.contains(c.id)
            let col: Color = {
                if isInfeasible {
                    return Color(red: 1.0, green: 0.10, blue: 0.45)
                }
                if isDirConflict {
                    return Color(red: 1.0, green: 0.62, blue: 0.0)
                }
                if let res, res.succeeded, let v = res.linkValue(id: c.id, parameter: state.swmmLinkParam, period: period) {
                    let rgb = RGBColor.colorForValue(state.swmmLinkParam == .flow ? abs(v) : v, min: lRange.min, max: lRange.max)
                    return Color(red: Double(rgb.r) / 255, green: Double(rgb.g) / 255, blue: Double(rgb.b) / 255)
                }
                return dark ? .teal : Color(red: 0.12, green: 0.50, blue: 0.50)
            }()
            links.append(GeoSWMMLinkItem(
                id: "c_\(c.id)",
                coordinates: [c1] + c.vertices.compactMap(toCL) + [c2],
                color: col,
                width: isInfeasible ? lw + 2.5 : (isDirConflict ? lw + 1.5 : lw),
                isSelected: sel == SWMMSelection(kind: .conduit, id: c.id) || regLinks.contains(c.id),
                isTraced: trace?.linkIDs.contains(c.id) ?? false,
                isInfeasible: isInfeasible,
                isDirectionConflict: isDirConflict
            ))
        }
        for p in m.pumps {
            guard let c1 = clNodes[p.fromNode], let c2 = clNodes[p.toNode] else { continue }
            links.append(GeoSWMMLinkItem(id: "p_\(p.id)", coordinates: [c1, c2], color: .orange, width: lw + 0.5, isSelected: sel == SWMMSelection(kind: .pump, id: p.id) || regLinks.contains(p.id), isTraced: trace?.linkIDs.contains(p.id) ?? false, isInfeasible: false, isDirectionConflict: false))
        }
        for o in m.orifices {
            guard let c1 = clNodes[o.fromNode], let c2 = clNodes[o.toNode] else { continue }
            links.append(GeoSWMMLinkItem(id: "o_\(o.id)", coordinates: [c1, c2], color: .purple, width: lw + 0.5, isSelected: sel == SWMMSelection(kind: .orifice, id: o.id) || regLinks.contains(o.id), isTraced: trace?.linkIDs.contains(o.id) ?? false, isInfeasible: false, isDirectionConflict: false))
        }
        for w in m.weirs {
            guard let c1 = clNodes[w.fromNode], let c2 = clNodes[w.toNode] else { continue }
            links.append(GeoSWMMLinkItem(id: "w_\(w.id)", coordinates: [c1, c2], color: .pink, width: lw + 0.5, isSelected: sel == SWMMSelection(kind: .weir, id: w.id) || regLinks.contains(w.id), isTraced: trace?.linkIDs.contains(w.id) ?? false, isInfeasible: false, isDirectionConflict: false))
        }

        var nodes: [GeoSWMMNodeItem] = []
        for j in m.junctions {
            guard let c = clNodes[j.id] else { continue }
            let col: Color = {
                if let res, res.succeeded, let v = res.nodeValue(id: j.id, parameter: state.swmmNodeParam, period: period) {
                    let rgb = RGBColor.colorForValue(v, min: nRange.min, max: nRange.max)
                    return Color(red: Double(rgb.r) / 255, green: Double(rgb.g) / 255, blue: Double(rgb.b) / 255)
                }
                return .teal
            }()
            nodes.append(GeoSWMMNodeItem(id: j.id, kind: .junction, coordinate: c, color: col, isSelected: sel == SWMMSelection(kind: .junction, id: j.id) || regNodes.contains(j.id), isTraced: trace?.nodeIDs.contains(j.id) ?? false, isGroundFitReview: fitReviewNodeIDs.contains(j.id), isBasin: basinNodeIDs.contains(j.id), labelText: opts.showNodeIDs ? j.id : nil))
        }
        for st in m.storages {
            guard let c = clNodes[st.id] else { continue }
            nodes.append(GeoSWMMNodeItem(id: st.id, kind: .storage, coordinate: c, color: .indigo, isSelected: sel == SWMMSelection(kind: .storage, id: st.id) || regNodes.contains(st.id), isTraced: trace?.nodeIDs.contains(st.id) ?? false, isGroundFitReview: fitReviewNodeIDs.contains(st.id), isBasin: basinNodeIDs.contains(st.id), labelText: opts.showNodeIDs ? st.id : nil))
        }
        for o in m.outfalls {
            guard let c = clNodes[o.id] else { continue }
            nodes.append(GeoSWMMNodeItem(id: o.id, kind: .outfall, coordinate: c, color: .orange, isSelected: sel == SWMMSelection(kind: .outfall, id: o.id) || regNodes.contains(o.id), isTraced: trace?.nodeIDs.contains(o.id) ?? false, isGroundFitReview: fitReviewNodeIDs.contains(o.id), isBasin: false, labelText: opts.showNodeIDs ? o.id : nil))
        }

        var subcatchments: [GeoSWMMSubcatchmentItem] = []
        if opts.showSubcatchments {
            for sc in m.subcatchments {
                let poly = sc.polygon.compactMap(toCL)
                guard poly.count >= 3 else { continue }
                let avgLat = poly.reduce(0.0) { $0 + $1.latitude } / Double(poly.count)
                let avgLon = poly.reduce(0.0) { $0 + $1.longitude } / Double(poly.count)
                let center = CLLocationCoordinate2D(latitude: avgLat, longitude: avgLon)
                let leader: [CLLocationCoordinate2D] = clNodes[sc.outlet].map { [center, $0] } ?? []
                subcatchments.append(GeoSWMMSubcatchmentItem(
                    id: sc.id,
                    polygon: poly,
                    centroid: center,
                    outletLeader: leader,
                    isSelected: sel == SWMMSelection(kind: .subcatchment, id: sc.id),
                    labelText: opts.showMapLabels ? sc.id : nil
                ))
            }
        }
        return (subcatchments, links, nodes)
    }

    private func geoMapView(size: CGSize) -> some View {
        let style: MapStyle = {
            switch state.mapUnderlayMode {
            case .standard: return .standard
            case .hybrid: return .hybrid
            case .satellite: return .imagery
            case .none, .openStreetMap: return .standard
            }
        }()
        let tf = CoordinateTransform(crs: state.projectCRS)
        let fallbackRegion = latestMapRegion ?? computedSWMMRegion()
        let renderData = buildSWMMGeoData(tf: tf)
        let opts = state.mapOptions
        let nodeD = max(8.0, CGFloat(opts.nodeSize) * 2.0)

        return MapReader { mapProxy in
            let projector: (Point2D) -> CGPoint? = { w in
                let g = tf.toWGS84(w)
                guard g.latitude.isFinite, g.longitude.isFinite, abs(g.latitude) <= 89.9, abs(g.longitude) <= 180 else { return nil }
                if let p = mapProxy.convert(CLLocationCoordinate2D(latitude: g.latitude, longitude: g.longitude), to: .local),
                   p.x.isFinite, p.y.isFinite {
                    return p
                }
                return Self.webMercatorProject(g, region: fallbackRegion, size: size)
            }
            ZStack {
                let pendingCL: [CLLocationCoordinate2D] = state.pendingSubcatchmentVertices.compactMap { wp in
                    let g = tf.toWGS84(wp)
                    guard g.latitude.isFinite, g.longitude.isFinite, abs(g.latitude) <= 85.0, abs(g.longitude) <= 180.0 else { return nil }
                    return CLLocationCoordinate2D(latitude: g.latitude, longitude: g.longitude)
                }
                Map(position: $mapPosition, interactionModes: .all) {
                    ForEach(renderData.subcatchments) { sc in
                        MapPolygon(coordinates: sc.polygon)
                            .foregroundStyle(sc.isSelected ? Color.accentColor.opacity(0.22) : Color.cyan.opacity(0.16))
                            .stroke(
                                sc.isSelected ? Color.accentColor : Color.teal.opacity(0.85),
                                style: StrokeStyle(lineWidth: sc.isSelected ? 2.4 : 1.5, dash: sc.isSelected ? [] : [5, 3])
                            )
                        if sc.outletLeader.count == 2 {
                            MapPolyline(coordinates: sc.outletLeader)
                                .stroke(sc.isSelected ? Color.accentColor : Color.teal.opacity(0.65), style: StrokeStyle(lineWidth: 1.1, dash: [3, 3]))
                        }
                        if let lbl = sc.labelText {
                            Annotation("", coordinate: sc.centroid, anchor: .center) {
                                Text(lbl)
                                    .font(.system(size: max(8, opts.fontSize - 2), weight: .semibold, design: .monospaced))
                                    .foregroundStyle(sc.isSelected ? .white : .teal)
                                    .padding(.horizontal, 3)
                                    .padding(.vertical, 0.5)
                                    .background((sc.isSelected ? Color.accentColor : Color.black).opacity(0.62), in: RoundedRectangle(cornerRadius: 3))
                                    .allowsHitTesting(false)
                            }
                            .annotationTitles(.hidden)
                        }
                    }
                    if pendingCL.count >= 2 {
                        MapPolyline(coordinates: pendingCL)
                            .stroke(Color.teal, style: StrokeStyle(lineWidth: 2.0, dash: [6, 4]))
                    }
                    if pendingCL.count >= 3 {
                        MapPolygon(coordinates: pendingCL)
                            .foregroundStyle(Color.teal.opacity(0.14))
                    }
                    ForEach(Array(pendingCL.enumerated()), id: \.offset) { idx, coord in
                        Annotation("", coordinate: coord, anchor: .center) {
                            Circle()
                                .fill(idx == 0 && pendingCL.count >= 3 ? Color.orange : Color.teal)
                                .frame(width: idx == 0 && pendingCL.count >= 3 ? 11 : 8, height: idx == 0 && pendingCL.count >= 3 ? 11 : 8)
                                .overlay(Circle().stroke(Color.white, lineWidth: 1.5))
                                .allowsHitTesting(false)
                        }
                        .annotationTitles(.hidden)
                    }
                    ForEach(renderData.links.filter { $0.isTraced || $0.isSelected }) { l in
                        MapPolyline(coordinates: l.coordinates)
                            .stroke(l.isTraced ? Color.cyan.opacity(0.75) : Color.accentColor.opacity(0.6), lineWidth: l.width + 6)
                    }
                    ForEach(renderData.links) { l in
                        if l.isInfeasible {
                            MapPolyline(coordinates: l.coordinates)
                                .stroke(l.color, style: StrokeStyle(lineWidth: l.width, lineCap: .round, dash: [8, 5]))
                        } else if l.isDirectionConflict {
                            MapPolyline(coordinates: l.coordinates)
                                .stroke(l.color, style: StrokeStyle(lineWidth: l.width, lineCap: .round, dash: [4, 4]))
                        } else {
                            MapPolyline(coordinates: l.coordinates)
                                .stroke(l.color, style: StrokeStyle(lineWidth: l.width, lineCap: .round, lineJoin: .round))
                        }
                    }
                    ForEach(renderData.nodes) { n in
                        Annotation("", coordinate: n.coordinate, anchor: .center) {
                            VStack(spacing: 1) {
                                ZStack {
                                    if n.isBasin {
                                        Circle().stroke(Color.purple, lineWidth: 2.4).frame(width: nodeD + 13, height: nodeD + 13)
                                    }
                                    if n.isGroundFitReview {
                                        Circle().stroke(Color.yellow, lineWidth: 2.2).frame(width: nodeD + 9, height: nodeD + 9)
                                    }
                                    if n.isTraced {
                                        Circle().stroke(Color.cyan, lineWidth: 2.5).frame(width: nodeD + 10, height: nodeD + 10)
                                    }
                                    if n.isSelected {
                                        Circle().stroke(Color.accentColor, lineWidth: 2.2).frame(width: nodeD + 7, height: nodeD + 7)
                                    }
                                    if n.kind == .storage {
                                        RoundedRectangle(cornerRadius: 3)
                                            .fill(n.color)
                                            .frame(width: nodeD + 5, height: nodeD + 5)
                                            .overlay(RoundedRectangle(cornerRadius: 3).stroke(Color.white, lineWidth: 1.4))
                                    } else if n.kind == .outfall {
                                        Image(systemName: "arrowtriangle.down.fill")
                                            .font(.system(size: nodeD + 3))
                                            .foregroundStyle(n.color)
                                    } else {
                                        Circle()
                                            .fill(n.color)
                                            .frame(width: nodeD, height: nodeD)
                                            .overlay(Circle().stroke(Color.white, lineWidth: opts.nodeBorder ? 1.2 : 0))
                                    }
                                }
                                if let lbl = n.labelText {
                                    Text(lbl)
                                        .font(.system(size: max(8.5, opts.fontSize - 1), weight: .semibold, design: .monospaced))
                                        .foregroundStyle(.white)
                                        .padding(.horizontal, 3)
                                        .padding(.vertical, 0.5)
                                        .background(Color.black.opacity(0.62), in: RoundedRectangle(cornerRadius: 3))
                                }
                            }
                            .allowsHitTesting(false)
                        }
                        .annotationTitles(.hidden)
                    }
                }
                .mapStyle(style)
                .onMapCameraChange(frequency: .continuous) { ctx in
                    latestMapRegion = ctx.region
                }
                .onContinuousHover { phase in
                    switch phase {
                    case .active(let pt):
                        hoverPoint = pt
                        if let cl = mapProxy.convert(pt, from: .local) {
                            state.cursorWorldCoord = tf.fromWGS84(GeoCoordinate(latitude: cl.latitude, longitude: cl.longitude))
                        } else {
                            let g = Self.webMercatorUnproject(pt, region: fallbackRegion, size: size)
                            state.cursorWorldCoord = tf.fromWGS84(g)
                        }
                        hoveredInfo = hoverText(at: pt, size: size, geoProjector: projector)
                    case .ended:
                        hoverPoint = nil
                        hoveredInfo = nil
                    }
                }
                .simultaneousGesture(SpatialTapGesture().onEnded { value in
                    let g: GeoCoordinate
                    if let cl = mapProxy.convert(value.location, from: .local) {
                        g = GeoCoordinate(latitude: cl.latitude, longitude: cl.longitude)
                    } else {
                        g = Self.webMercatorUnproject(value.location, region: fallbackRegion, size: size)
                    }
                    handleTap(at: value.location, size: size, worldPt: tf.fromWGS84(g), geo: g, geoProjector: projector)
                })

                if state.activeTool == .selectRegion {
                    Color.clear
                        .contentShape(Rectangle())
                        .gesture(
                            DragGesture(minimumDistance: 3)
                                .onChanged { v in
                                    let x = min(v.startLocation.x, v.location.x)
                                    let y = min(v.startLocation.y, v.location.y)
                                    regionDragRect = CGRect(x: x, y: y, width: abs(v.location.x - v.startLocation.x), height: abs(v.location.y - v.startLocation.y))
                                }
                                .onEnded { _ in
                                    if let rect = regionDragRect {
                                        selectSWMMElementsInRect(rect, size: size, geoProjector: projector)
                                        regionDragRect = nil
                                    }
                                }
                        )
                }
                if let rect = regionDragRect {
                    Rectangle()
                        .fill(Color.accentColor.opacity(0.14))
                        .overlay(
                            Rectangle()
                                .stroke(Color.accentColor, style: StrokeStyle(lineWidth: 1.4, dash: [5, 3]))
                        )
                        .frame(width: rect.width, height: rect.height)
                        .position(x: rect.midX, y: rect.midY)
                        .allowsHitTesting(false)
                }

                VStack {
                    Spacer()
                    HStack(spacing: 8) {
                        TextField("Jump to city or address...", text: $mapSearchQuery)
                            .textFieldStyle(.plain)
                            .font(.system(size: 11))
                            .frame(width: 160)
                            .onSubmit { searchLocation() }
                        Divider().frame(height: 14)
                        Image(systemName: "globe.europe.africa.fill").foregroundStyle(.blue)
                        Text(state.projectCRS.displayName).font(.system(size: 11))
                        Button("CRS...") { showCRSPopover.toggle() }
                            .controlSize(.mini)
                            .popover(isPresented: $showCRSPopover) {
                                SWMMQuickCRSPopover(state: state)
                            }
                        Button("Fit") { fitMapToSWMM() }.controlSize(.mini)
                    }
                    .padding(.horizontal, 10)
                    .padding(.vertical, 5)
                    .background(.ultraThinMaterial, in: Capsule())
                    .padding(.bottom, 12)
                }
            }
            .onAppear {
                fitMapToSWMM()
            }
        }
    }

    private func searchLocation() {
        let q = mapSearchQuery.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !q.isEmpty else { return }
        let req = MKLocalSearch.Request()
        req.naturalLanguageQuery = q
        MKLocalSearch(request: req).start { resp, _ in
            Task { @MainActor in
                if let item = resp?.mapItems.first {
                    let c = item.placemark.coordinate
                    let geo = GeoCoordinate(latitude: c.latitude, longitude: c.longitude)
                    if self.state.swmmModel.allNodeIDs.isEmpty {
                        self.state.projectCRS = KMLImporter.suggestedUTM(for: geo)
                    }
                    if self.state.mapUnderlayMode == .openStreetMap {
                        self.state.centerOnWorldPoint = CoordinateTransform(crs: self.state.projectCRS).fromWGS84(geo)
                    } else {
                        let reg = MKCoordinateRegion(center: c, span: MKCoordinateSpan(latitudeDelta: 0.015, longitudeDelta: 0.015))
                        self.latestMapRegion = reg
                        self.mapPosition = .region(reg)
                    }
                }
            }
        }
    }

    private func fitMapToSWMM() {
        let reg = computedSWMMRegion()
        latestMapRegion = reg
        mapPosition = .region(reg)
        mapCameraTick &+= 1
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.15) {
            self.mapCameraTick &+= 1
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.45) {
            self.mapCameraTick &+= 1
        }
    }

    private func baseTransform(size: CGSize) -> (s: Double, ox: Double, oy: Double) {
        let b = state.swmmModel.computedBounds
        let pad: Double = 56
        let s = min(max(40, Double(size.width) - 2 * pad) / max(1e-6, b.width), max(40, Double(size.height) - 2 * pad) / max(1e-6, b.height)) * state.zoomScale
        let cx = (b.minX + b.maxX) / 2, cy = (b.minY + b.maxY) / 2
        return (s, Double(size.width) / 2 + Double(state.panOffset.width) - cx * s, Double(size.height) / 2 + Double(state.panOffset.height) + cy * s)
    }

    private func worldToScreen(_ pt: Point2D, size: CGSize) -> CGPoint {
        let t = baseTransform(size: size)
        return CGPoint(x: t.ox + pt.x * t.s, y: t.oy - pt.y * t.s)
    }

    private func screenToWorld(_ pt: CGPoint, size: CGSize) -> Point2D {
        let t = baseTransform(size: size)
        return Point2D(x: (Double(pt.x) - t.ox) / t.s, y: (t.oy - Double(pt.y)) / t.s)
    }

    private func swmmCanvas(size: CGSize, geoProjector: ((Point2D) -> CGPoint?)?, renderTick: Int) -> some View {
        let _ = renderTick
        let m = state.swmmModel
        let opts = state.mapOptions
        let res = state.swmmResults
        let period = state.currentPeriod
        let coords = m.nodeCoordinatesMap()
        let sel = state.swmmSelection
        let regNodes = state.regionSelectedNodes
        let regLinks = state.regionSelectedLinks
        let activeTool = state.activeTool
        let trace = state.activeTrace
        let dark = state.mapUnderlayMode == .openStreetMap ? false : (opts.darkCanvasBackground || state.mapUnderlayMode == .hybrid || state.mapUnderlayMode == .satellite)
        let isGeo = geoProjector != nil
        var projNodes: [String: CGPoint] = [:]
        var projVerts: [String: [CGPoint]] = [:]
        if let geoProjector {
            for (id, p) in coords { if let sp = geoProjector(p) { projNodes[id] = sp } }
            for c in m.conduits where !c.vertices.isEmpty {
                projVerts[c.id] = c.vertices.compactMap { geoProjector($0) }
            }
        }
        let nRange: (min: Double, max: Double) = res?.nodeRange(parameter: state.swmmNodeParam, period: period) ?? (min: 0, max: 1)
        let lRange: (min: Double, max: Double) = res?.linkRange(parameter: state.swmmLinkParam, period: period) ?? (min: 0, max: 1)

        return Canvas { ctx, sz in
            let t = baseTransform(size: sz)
            func pt(_ id: String) -> CGPoint? {
                if isGeo { return projNodes[id] }
                guard let w = coords[id] else { return nil }
                return CGPoint(x: t.ox + w.x * t.s, y: t.oy - w.y * t.s)
            }
            let textColor = dark ? Color.white : Color.black
            let nodeR = CGFloat(opts.nodeSize)
            let lw = CGFloat(opts.linkWidth)

            // -1. OpenSWMM 2D Surface Mesh Flood Depth & Overland Velocity Preview
            if state.showSWMM2DMesh && !m.surfaceMesh.isEmpty {
                let preview = m.surfaceMesh.evaluatePreview(model: m, results: res, period: period)
                let maxD = max(0.05, preview.maxDepth)
                let maxV = max(0.1, preview.maxSpeed)
                let edgeCol = dark ? Color.white.opacity(0.14) : Color.teal.opacity(0.22)
                for tri in preview.triangles {
                    let s1: CGPoint?
                    let s2: CGPoint?
                    let s3: CGPoint?
                    if let geoProjector {
                        s1 = geoProjector(tri.p1)
                        s2 = geoProjector(tri.p2)
                        s3 = geoProjector(tri.p3)
                    } else {
                        s1 = CGPoint(x: t.ox + tri.p1.x * t.s, y: t.oy - tri.p1.y * t.s)
                        s2 = CGPoint(x: t.ox + tri.p2.x * t.s, y: t.oy - tri.p2.y * t.s)
                        s3 = CGPoint(x: t.ox + tri.p3.x * t.s, y: t.oy - tri.p3.y * t.s)
                    }
                    guard let a = s1, let b = s2, let c = s3 else { continue }
                    var tp = Path()
                    tp.move(to: a); tp.addLine(to: b); tp.addLine(to: c); tp.closeSubpath()
                    if tri.depth > 0.003 {
                        let norm = min(1.0, tri.depth / maxD)
                        let fillCol = Color(
                            red: 0.08 + 0.72 * max(0, norm - 0.5) * 2.0,
                            green: 0.75 * (1.0 - norm * 0.65),
                            blue: 0.92 * (1.0 - max(0, norm - 0.7) * 1.4)
                        ).opacity(0.28 + 0.42 * norm)
                        ctx.fill(tp, with: .color(fillCol))
                    } else if tri.isCoupled {
                        ctx.fill(tp, with: .color(Color.teal.opacity(dark ? 0.08 : 0.06)))
                    }
                    ctx.stroke(tp, with: .color(edgeCol), lineWidth: 0.6)
                    if tri.speed > 0.02 {
                        let sc: CGPoint? = geoProjector != nil
                            ? geoProjector?(tri.centroid)
                            : CGPoint(x: t.ox + tri.centroid.x * t.s, y: t.oy - tri.centroid.y * t.s)
                        if let center = sc {
                            let ang = atan2(-tri.vy, tri.vx)
                            let len = CGFloat(8.0 + 10.0 * min(1.0, tri.speed / maxV))
                            let tip = CGPoint(x: center.x + cos(ang) * len, y: center.y + sin(ang) * len)
                            var vec = Path()
                            vec.move(to: center); vec.addLine(to: tip)
                            let hLen: CGFloat = 4.2
                            vec.move(to: tip)
                            vec.addLine(to: CGPoint(x: tip.x - cos(ang - 0.5) * hLen, y: tip.y - sin(ang - 0.5) * hLen))
                            vec.move(to: tip)
                            vec.addLine(to: CGPoint(x: tip.x - cos(ang + 0.5) * hLen, y: tip.y - sin(ang + 0.5) * hLen))
                            let vCol = tri.speed > 0.8 ? Color.yellow : Color(red: 0.12, green: 0.35, blue: 0.85)
                            ctx.stroke(vec, with: .color(vCol.opacity(0.85)), lineWidth: 1.2)
                        }
                    }
                }
            }

            // 0. Stormwater Subcatchments
            if opts.showSubcatchments {
                for sc in m.subcatchments {
                    let polyPts: [CGPoint] = sc.polygon.compactMap { wp in
                        if let geoProjector { return geoProjector(wp) }
                        return CGPoint(x: t.ox + wp.x * t.s, y: t.oy - wp.y * t.s)
                    }
                    guard polyPts.count >= 3 else { continue }
                    let isSel = (sel == SWMMSelection(kind: .subcatchment, id: sc.id))
                    var poly = Path()
                    poly.move(to: polyPts[0])
                    for p in polyPts.dropFirst() { poly.addLine(to: p) }
                    poly.closeSubpath()
                    ctx.fill(poly, with: .color((isSel ? Color.accentColor : Color.cyan).opacity(dark ? (isSel ? 0.22 : 0.13) : (isSel ? 0.18 : 0.10))))
                    if opts.hatchSubcatchments {
                        let xs = polyPts.map(\.x), ys = polyPts.map(\.y)
                        if let minX = xs.min(), let maxX = xs.max(), let minY = ys.min(), let maxY = ys.max() {
                            let h = maxY - minY
                            let spacing: CGFloat = 10.0
                            var hatch = Path()
                            var x = minX - h
                            while x <= maxX + spacing {
                                hatch.move(to: CGPoint(x: x, y: maxY))
                                hatch.addLine(to: CGPoint(x: x + h, y: minY))
                                x += spacing
                            }
                            ctx.drawLayer { layer in
                                layer.clip(to: poly)
                                layer.stroke(
                                    hatch,
                                    with: .color((isSel ? Color.accentColor : Color.teal).opacity(dark ? 0.28 : 0.24)),
                                    lineWidth: 0.85
                                )
                            }
                        }
                    }
                    if isSel {
                        ctx.stroke(poly, with: .color(.accentColor.opacity(0.42)), lineWidth: 5.0)
                    }
                    ctx.stroke(
                        poly,
                        with: .color(isSel ? Color.accentColor : Color.teal.opacity(0.85)),
                        style: StrokeStyle(lineWidth: isSel ? 2.0 : 1.35, dash: isSel ? [] : [5, 3])
                    )
                    if !isGeo && activeTool == .selectVertex && isSel {
                        for vPt in polyPts {
                            let r: CGFloat = 4.5
                            let rect = CGRect(x: vPt.x - r, y: vPt.y - r, width: r * 2, height: r * 2)
                            ctx.fill(Path(rect), with: .color(.white))
                            ctx.stroke(Path(rect), with: .color(.accentColor), lineWidth: 1.5)
                        }
                    }
                    let cx = polyPts.reduce(0.0) { $0 + $1.x } / CGFloat(polyPts.count)
                    let cy = polyPts.reduce(0.0) { $0 + $1.y } / CGFloat(polyPts.count)
                    let center = CGPoint(x: cx, y: cy)
                    if let outPt = pt(sc.outlet) {
                        var leader = Path()
                        leader.move(to: center)
                        leader.addLine(to: outPt)
                        ctx.stroke(leader, with: .color((isSel ? Color.accentColor : Color.teal).opacity(0.60)), style: StrokeStyle(lineWidth: 1.0, dash: [3, 3]))
                    }
                    if opts.showMapLabels {
                        ctx.draw(
                            Text(sc.id).font(.system(size: max(8, opts.fontSize - 1.5), weight: .semibold, design: .monospaced)).foregroundColor(isSel ? .accentColor : .teal),
                            at: center
                        )
                    }
                }
            }

            // 0b. Pending Subcatchment Polygon Preview
            if !state.pendingSubcatchmentVertices.isEmpty {
                let pendPts: [CGPoint] = state.pendingSubcatchmentVertices.compactMap { wp in
                    if let geoProjector { return geoProjector(wp) }
                    return CGPoint(x: t.ox + wp.x * t.s, y: t.oy - wp.y * t.s)
                }
                if !pendPts.isEmpty {
                    var draft = Path()
                    draft.move(to: pendPts[0])
                    for p in pendPts.dropFirst() { draft.addLine(to: p) }
                    if let hp = hoverPoint { draft.addLine(to: hp) }
                    if pendPts.count >= 3 {
                        var fillPoly = Path()
                        fillPoly.move(to: pendPts[0])
                        for p in pendPts.dropFirst() { fillPoly.addLine(to: p) }
                        if let hp = hoverPoint { fillPoly.addLine(to: hp) }
                        fillPoly.closeSubpath()
                        ctx.fill(fillPoly, with: .color(Color.teal.opacity(0.14)))
                    }
                    ctx.stroke(draft, with: .color(.teal), style: StrokeStyle(lineWidth: 1.8, dash: [6, 4]))
                    for (idx, p) in pendPts.enumerated() {
                        let isCloseSnap = idx == 0 && pendPts.count >= 3
                        let r: CGFloat = isCloseSnap ? 6.0 : 4.0
                        let c = Path(ellipseIn: CGRect(x: p.x - r, y: p.y - r, width: r * 2, height: r * 2))
                        ctx.fill(c, with: .color(isCloseSnap ? .orange : .teal))
                        ctx.stroke(c, with: .color(.white), lineWidth: 1.3)
                    }
                }
            }

            // 1. Conduits
            let infeasibleIDs = state.infeasibleSWMMConduitIDs
            let dirConflictIDs = state.directionConflictSWMMConduitIDs
            let fitReviewNodeIDs = state.groundFitReviewSWMMNodeIDs
            let basinNodeIDs = state.rawTerrainBasinSWMMNodeIDs
            for c in m.conduits {
                guard let p1 = pt(c.fromNode), let p2 = pt(c.toNode) else { continue }
                let verts: [CGPoint] = isGeo
                    ? (projVerts[c.id] ?? [])
                    : c.vertices.map { CGPoint(x: t.ox + $0.x * t.s, y: t.oy - $0.y * t.s) }
                let allPts = [p1] + verts + [p2]
                let isSel = (sel == SWMMSelection(kind: .conduit, id: c.id)) || regLinks.contains(c.id)
                let isInfeasible = infeasibleIDs.contains(c.id)
                let isDirConflict = !isInfeasible && dirConflictIDs.contains(c.id)
                var path = Path()
                path.move(to: allPts[0])
                for p in allPts.dropFirst() { path.addLine(to: p) }
                let col: Color = {
                    if isInfeasible {
                        return Color(red: 1.0, green: 0.10, blue: 0.45)
                    }
                    if isDirConflict {
                        return Color(red: 1.0, green: 0.62, blue: 0.0)
                    }
                    if let res, res.succeeded, let v = res.linkValue(id: c.id, parameter: state.swmmLinkParam, period: period) {
                        let rgb = RGBColor.colorForValue(state.swmmLinkParam == .flow ? abs(v) : v, min: lRange.min, max: lRange.max)
                        return Color(red: Double(rgb.r) / 255, green: Double(rgb.g) / 255, blue: Double(rgb.b) / 255)
                    }
                    return dark ? .teal : Color(red: 0.15, green: 0.45, blue: 0.45)
                }()
                if let trace, trace.linkIDs.contains(c.id) {
                    ctx.stroke(path, with: .color(.cyan.opacity(0.65)), lineWidth: lw + 7)
                }
                if isInfeasible {
                    ctx.stroke(path, with: .color(Color(red: 1.0, green: 0.10, blue: 0.45).opacity(0.35)), lineWidth: lw + 7)
                    ctx.stroke(path, with: .color(col), style: StrokeStyle(lineWidth: lw + 2.0, lineCap: .round, dash: [8, 5]))
                } else if isDirConflict {
                    ctx.stroke(path, with: .color(Color(red: 1.0, green: 0.62, blue: 0.0).opacity(0.30)), lineWidth: lw + 5)
                    ctx.stroke(path, with: .color(col), style: StrokeStyle(lineWidth: lw + 1.4, lineCap: .round, dash: [4, 4]))
                } else {
                    if isSel {
                        ctx.stroke(path, with: .color(.accentColor.opacity(0.45)), lineWidth: lw + 6)
                    }
                    ctx.stroke(path, with: .color(col), lineWidth: lw + 0.5)
                }

                if !isGeo && activeTool == .selectVertex && sel == SWMMSelection(kind: .conduit, id: c.id) {
                    for vPt in verts {
                        let r: CGFloat = 4.5
                        let rect = CGRect(x: vPt.x - r, y: vPt.y - r, width: r * 2, height: r * 2)
                        ctx.fill(Path(rect), with: .color(.white))
                        ctx.stroke(Path(rect), with: .color(.accentColor), lineWidth: 1.5)
                    }
                }

                let midSegIdx = max(0, (allPts.count - 1) / 2)
                let a = allPts[midSegIdx]
                let b = allPts[min(allPts.count - 1, midSegIdx + 1)]
                let mid = CGPoint(x: (a.x + b.x) / 2, y: (a.y + b.y) / 2)

                if opts.flowArrowStyle != .none, let res, res.succeeded,
                   let q = res.linkValue(id: c.id, parameter: .flow, period: period), abs(q) > 1e-6 {
                    let ang = atan2(b.y - a.y, b.x - a.x) + (q < 0 ? .pi : 0)
                    let arrowLen = CGFloat(opts.flowArrowSize) + 2
                    var arrow = Path()
                    let tip = CGPoint(x: mid.x + cos(ang) * arrowLen * 0.6, y: mid.y + sin(ang) * arrowLen * 0.6)
                    let left = CGPoint(x: tip.x - cos(ang - 0.55) * arrowLen, y: tip.y - sin(ang - 0.55) * arrowLen)
                    let right = CGPoint(x: tip.x - cos(ang + 0.55) * arrowLen, y: tip.y - sin(ang + 0.55) * arrowLen)
                    arrow.move(to: tip); arrow.addLine(to: left); arrow.addLine(to: right); arrow.closeSubpath()
                    ctx.fill(arrow, with: .color(col))
                }
                if opts.showLinkIDs {
                    ctx.draw(Text(c.id).font(.system(size: opts.fontSize - 1, weight: .medium, design: .monospaced)).foregroundColor(textColor), at: CGPoint(x: mid.x, y: mid.y - 10))
                }
                if opts.showLinkValues, let res, res.succeeded,
                   let v = res.linkValue(id: c.id, parameter: state.swmmLinkParam, period: period) {
                    ctx.draw(Text(String(format: "%.2f", v)).font(.system(size: max(8, opts.fontSize - 2), design: .monospaced)).foregroundColor(.cyan), at: CGPoint(x: mid.x, y: mid.y + 10))
                }
            }

            // 2. Pumps
            for p in m.pumps {
                guard let p1 = pt(p.fromNode), let p2 = pt(p.toNode) else { continue }
                var path = Path(); path.move(to: p1); path.addLine(to: p2)
                if let trace, trace.linkIDs.contains(p.id) {
                    ctx.stroke(path, with: .color(.cyan.opacity(0.65)), lineWidth: lw + 7)
                }
                if sel == SWMMSelection(kind: .pump, id: p.id) || regLinks.contains(p.id) {
                    ctx.stroke(path, with: .color(.accentColor.opacity(0.45)), lineWidth: 8)
                }
                ctx.stroke(path, with: .color(.orange), lineWidth: lw + 0.8)
                let mid = CGPoint(x: (p1.x + p2.x) / 2, y: (p1.y + p2.y) / 2)
                let c = Path(ellipseIn: CGRect(x: mid.x - 7, y: mid.y - 7, width: 14, height: 14))
                ctx.fill(c, with: .color(.orange))
                ctx.draw(Text("P").font(.system(size: 8.5, weight: .bold)).foregroundColor(.white), at: mid)
            }

            // 3. Orifices & Weirs
            for o in m.orifices {
                guard let p1 = pt(o.fromNode), let p2 = pt(o.toNode) else { continue }
                var path = Path(); path.move(to: p1); path.addLine(to: p2)
                if let trace, trace.linkIDs.contains(o.id) {
                    ctx.stroke(path, with: .color(.cyan.opacity(0.65)), lineWidth: lw + 7)
                }
                if sel == SWMMSelection(kind: .orifice, id: o.id) || regLinks.contains(o.id) {
                    ctx.stroke(path, with: .color(.accentColor.opacity(0.45)), lineWidth: 8)
                }
                ctx.stroke(path, with: .color(.purple), lineWidth: lw + 0.8)
            }
            for w in m.weirs {
                guard let p1 = pt(w.fromNode), let p2 = pt(w.toNode) else { continue }
                var path = Path(); path.move(to: p1); path.addLine(to: p2)
                if let trace, trace.linkIDs.contains(w.id) {
                    ctx.stroke(path, with: .color(.cyan.opacity(0.65)), lineWidth: lw + 7)
                }
                if sel == SWMMSelection(kind: .weir, id: w.id) || regLinks.contains(w.id) {
                    ctx.stroke(path, with: .color(.accentColor.opacity(0.45)), lineWidth: 8)
                }
                ctx.stroke(path, with: .color(.pink), lineWidth: lw + 0.8)
            }

            // 4. Rubber-band preview
            if let startID = state.pendingLinkStartNode, let sp = pt(startID), let hp = hoverPoint {
                var draft = Path()
                draft.move(to: sp)
                draft.addLine(to: hp)
                ctx.stroke(draft, with: .color(.orange), style: StrokeStyle(lineWidth: 2, dash: [5, 4]))
            }

            // 5. Manholes (Junctions)
            for j in m.junctions {
                guard let sp = pt(j.id) else { continue }
                let col: Color = {
                    if let res, res.succeeded, let v = res.nodeValue(id: j.id, parameter: state.swmmNodeParam, period: period) {
                        let rgb = RGBColor.colorForValue(v, min: nRange.min, max: nRange.max)
                        return Color(red: Double(rgb.r) / 255, green: Double(rgb.g) / 255, blue: Double(rgb.b) / 255)
                    }
                    return .teal
                }()
                let circle = Path(ellipseIn: CGRect(x: sp.x - nodeR, y: sp.y - nodeR, width: nodeR * 2, height: nodeR * 2))
                if basinNodeIDs.contains(j.id) {
                    let br = nodeR + 7
                    ctx.stroke(Path(ellipseIn: CGRect(x: sp.x - br, y: sp.y - br, width: br * 2, height: br * 2)), with: .color(.purple), lineWidth: 2.2)
                }
                if fitReviewNodeIDs.contains(j.id) {
                    let fr = nodeR + 5
                    ctx.stroke(Path(ellipseIn: CGRect(x: sp.x - fr, y: sp.y - fr, width: fr * 2, height: fr * 2)), with: .color(.yellow), lineWidth: 2.2)
                }
                if let trace, trace.nodeIDs.contains(j.id) {
                    let tr = nodeR + 5
                    ctx.stroke(Path(ellipseIn: CGRect(x: sp.x - tr, y: sp.y - tr, width: tr * 2, height: tr * 2)), with: .color(.cyan), lineWidth: 2.5)
                }
                if sel == SWMMSelection(kind: .junction, id: j.id) || regNodes.contains(j.id) {
                    let rr = nodeR + 4
                    ctx.stroke(Path(ellipseIn: CGRect(x: sp.x - rr, y: sp.y - rr, width: rr * 2, height: rr * 2)), with: .color(.accentColor), lineWidth: 2.2)
                }
                ctx.fill(circle, with: .color(col))
                if opts.nodeBorder {
                    ctx.stroke(circle, with: .color(dark ? .white : .black), lineWidth: 1)
                }
                if opts.showNodeIDs {
                    ctx.draw(Text(j.id).font(.system(size: opts.fontSize, weight: .medium, design: .monospaced)).foregroundColor(textColor), at: CGPoint(x: sp.x + nodeR + 14, y: sp.y - nodeR - 4))
                }
                if opts.showNodeValues, let res, res.succeeded,
                   let v = res.nodeValue(id: j.id, parameter: state.swmmNodeParam, period: period) {
                    ctx.draw(Text(String(format: "%.2f", v)).font(.system(size: max(8, opts.fontSize - 2), design: .monospaced)).foregroundColor(.orange), at: CGPoint(x: sp.x + nodeR + 14, y: sp.y + nodeR + 6))
                }
            }

            // 6. Storage Units
            for st in m.storages {
                guard let sp = pt(st.id) else { continue }
                let sz: CGFloat = nodeR + 4
                let rect = CGRect(x: sp.x - sz, y: sp.y - sz, width: sz * 2, height: sz * 2)
                if let trace, trace.nodeIDs.contains(st.id) {
                    ctx.stroke(Path(roundedRect: rect.insetBy(dx: -5, dy: -5), cornerRadius: 5), with: .color(.cyan), lineWidth: 2.5)
                }
                if sel == SWMMSelection(kind: .storage, id: st.id) || regNodes.contains(st.id) {
                    ctx.stroke(Path(roundedRect: rect.insetBy(dx: -4, dy: -4), cornerRadius: 4), with: .color(.accentColor), lineWidth: 2.2)
                }
                let p = Path(roundedRect: rect, cornerRadius: 3)
                ctx.fill(p, with: .color(Color.indigo.opacity(0.85)))
                ctx.stroke(p, with: .color(dark ? .white : .black), lineWidth: 1.4)
                if opts.showNodeIDs {
                    ctx.draw(Text(st.id).font(.system(size: opts.fontSize, weight: .bold, design: .monospaced)).foregroundColor(textColor), at: CGPoint(x: sp.x, y: sp.y + sz + 10))
                }
            }

            // 7. Outfalls
            for o in m.outfalls {
                guard let sp = pt(o.id) else { continue }
                let sz: CGFloat = nodeR + 3
                var tri = Path()
                tri.move(to: CGPoint(x: sp.x, y: sp.y + sz))
                tri.addLine(to: CGPoint(x: sp.x - sz, y: sp.y - sz * 0.85))
                tri.addLine(to: CGPoint(x: sp.x + sz, y: sp.y - sz * 0.85))
                tri.closeSubpath()
                if let trace, trace.nodeIDs.contains(o.id) {
                    ctx.stroke(tri, with: .color(.cyan), lineWidth: 5)
                }
                if sel == SWMMSelection(kind: .outfall, id: o.id) || regNodes.contains(o.id) {
                    ctx.stroke(tri, with: .color(.accentColor), lineWidth: 4.5)
                }
                ctx.fill(tri, with: .color(.orange))
                ctx.stroke(tri, with: .color(dark ? .white : .black), lineWidth: 1.3)
                if opts.showNodeIDs {
                    ctx.draw(Text(o.id).font(.system(size: opts.fontSize, weight: .bold, design: .monospaced)).foregroundColor(textColor), at: CGPoint(x: sp.x, y: sp.y + sz + 10))
                }
            }
        }
    }

    private func handleTap(at loc: CGPoint, size: CGSize, worldPt: Point2D, geo: GeoCoordinate?, geoProjector: ((Point2D) -> CGPoint?)?) {
        switch state.activeTool {
        case .selectObject, .selectVertex, .selectRegion, .pan:
            if geoProjector == nil, state.activeTool == .selectVertex, let sel = state.swmmSelection {
                if sel.kind == .conduit,
                   let idx = state.swmmModel.conduits.firstIndex(where: { $0.id == sel.id }) {
                    // Shift+Click removes an existing conduit vertex
                    if NSEvent.modifierFlags.contains(.shift) {
                        for (vi, vp) in state.swmmModel.conduits[idx].vertices.enumerated() {
                            let sp = worldToScreen(vp, size: size)
                            if hypot(sp.x - loc.x, sp.y - loc.y) < 12 {
                                state.mutateSWMM { $0.conduits[idx].vertices.remove(at: vi) }
                                return
                            }
                        }
                    }
                    // Option+Click inserts a vertex on the nearest conduit segment
                    if NSEvent.modifierFlags.contains(.option) {
                        let poly = state.swmmModel.polyline(for: sel.id).map { worldToScreen($0, size: size) }
                        let insertIdx = nearestSWMMSegmentIndex(point: loc, polyline: poly)
                        state.mutateSWMM { m in
                            let clamped = max(0, min(m.conduits[idx].vertices.count, insertIdx))
                            m.conduits[idx].vertices.insert(worldPt, at: clamped)
                        }
                        return
                    }
                } else if sel.kind == .subcatchment,
                          let idx = state.swmmModel.subcatchments.firstIndex(where: { $0.id == sel.id }) {
                    // Shift+Click removes a polygon vertex (keeping at least 3)
                    if NSEvent.modifierFlags.contains(.shift), state.swmmModel.subcatchments[idx].polygon.count > 3 {
                        for (vi, vp) in state.swmmModel.subcatchments[idx].polygon.enumerated() {
                            let sp = worldToScreen(vp, size: size)
                            if hypot(sp.x - loc.x, sp.y - loc.y) < 12 {
                                state.mutateSWMM { m in
                                    m.subcatchments[idx].polygon.remove(at: vi)
                                    let isSI = m.options.flowUnits.isSI
                                    let area = SWMMSubcatchment.computedArea(polygon: m.subcatchments[idx].polygon, isSI: isSI, crs: state.projectCRS)
                                    if area > 0 {
                                        m.subcatchments[idx].area = (area * 10_000).rounded() / 10_000.0
                                        m.subcatchments[idx].width = SWMMSubcatchment.suggestedWidth(areaInModelUnits: area, isSI: isSI)
                                    }
                                }
                                return
                            }
                        }
                    }
                    // Option+Click inserts a vertex on the nearest polygon edge
                    if NSEvent.modifierFlags.contains(.option), state.swmmModel.subcatchments[idx].polygon.count >= 3 {
                        let screenPts = state.swmmModel.subcatchments[idx].polygon.map { worldToScreen($0, size: size) }
                        let closedPts = screenPts + [screenPts[0]]
                        let insertIdx = nearestSWMMSegmentIndex(point: loc, polyline: closedPts) + 1
                        state.mutateSWMM { m in
                            let clamped = max(0, min(m.subcatchments[idx].polygon.count, insertIdx))
                            m.subcatchments[idx].polygon.insert(worldPt, at: clamped)
                            let isSI = m.options.flowUnits.isSI
                            let area = SWMMSubcatchment.computedArea(polygon: m.subcatchments[idx].polygon, isSI: isSI, crs: state.projectCRS)
                            if area > 0 {
                                m.subcatchments[idx].area = (area * 10_000).rounded() / 10_000.0
                                m.subcatchments[idx].width = SWMMSubcatchment.suggestedWidth(areaInModelUnits: area, isSI: isSI)
                            }
                        }
                        return
                    }
                }
            }
            if state.activeTool != .selectVertex, NSEvent.modifierFlags.contains(.shift),
               let hitNode = hitTestNode(at: loc, size: size, geoProjector: geoProjector) {
                if let existing = state.swmmSelection, existing.kind.isNode {
                    state.regionSelectedNodes.insert(existing.id)
                }
                if state.regionSelectedNodes.contains(hitNode.id) {
                    state.regionSelectedNodes.remove(hitNode.id)
                } else {
                    state.regionSelectedNodes.insert(hitNode.id)
                }
                syncSWMMRegionSelectedLinks()
                if state.regionSelectedNodes.count == 1, let soleID = state.regionSelectedNodes.first,
                   let kind = state.swmmModel.nodeKind(soleID) {
                    state.swmmSelection = SWMMSelection(kind: kind, id: soleID)
                } else {
                    state.swmmSelection = nil
                }
                return
            }
            if let hit = hitTestNode(at: loc, size: size, geoProjector: geoProjector) {
                state.swmmSelection = hit
                state.regionSelectedNodes.removeAll()
                state.regionSelectedLinks.removeAll()
            } else if let hitL = hitTestLink(at: loc, size: size, geoProjector: geoProjector) {
                state.swmmSelection = hitL
                state.regionSelectedNodes.removeAll()
                state.regionSelectedLinks.removeAll()
            } else if state.mapOptions.showSubcatchments,
                      let hitSC = hitTestSubcatchment(at: loc, size: size, geoProjector: geoProjector) {
                state.swmmSelection = hitSC
                state.regionSelectedNodes.removeAll()
                state.regionSelectedLinks.removeAll()
            } else {
                state.swmmSelection = nil
                state.regionSelectedNodes.removeAll()
                state.regionSelectedLinks.removeAll()
            }
        case .addSubcatchment:
            if state.pendingSubcatchmentVertices.count >= 3,
               let firstWorld = state.pendingSubcatchmentVertices.first {
                let firstScreen: CGPoint? = geoProjector != nil ? geoProjector?(firstWorld) : worldToScreen(firstWorld, size: size)
                if let fs = firstScreen, hypot(fs.x - loc.x, fs.y - loc.y) <= 15 {
                    state.finishPendingSubcatchment()
                    return
                }
            }
            state.pendingSubcatchmentVertices.append(worldPt)
        case .addJunction:
            let id = state.swmmModel.nextID(for: .junction)
            state.mutateSWMM { $0.junctions.append(SWMMJunction(id: id, x: worldPt.x, y: worldPt.y)) }
            state.swmmSelection = SWMMSelection(kind: .junction, id: id)
            if let geo, state.autoFetchElevationOnMap {
                // T1/T8: Auto-Alt writes SWMM manhole ground (never invert/rim/depth) with origin .fetched.
                let isSI = state.swmmModel.options.flowUnits.isSI
                let factor = isSI ? 1.0 : 3.280839895
                let units = isSI ? "m" : "ft"
                Task {
                    let result = await ElevationService().fetchValidatedElevations(
                        nodes: [(id: id, coord: geo)],
                        sourceID: ElevationService().resolvedSourceID(for: MapAPISettingsStore.current)
                    )
                    if let m = result.validMetersByNode[id] {
                        let ground = (m * factor * 100).rounded() / 100.0
                        await MainActor.run {
                            if let idx = state.swmmModel.junctions.firstIndex(where: { $0.id == id }) {
                                state.swmmModel.junctions[idx].groundRaw = ground
                                state.swmmModel.elevationProvenance[id] = ElevationProvenance(
                                    value: ground,
                                    rawFetchedValue: ground,
                                    origin: .fetched,
                                    sourceName: result.source.name,
                                    sourceResolutionMeters: result.source.resolutionMeters,
                                    verticalReference: result.source.verticalReference,
                                    units: units,
                                    timestamp: ElevationTimestamp.nowISO8601()
                                )
                                state.lastRunMessage = String(format: "Auto-Alt set %@ ground to %.2f %@ (origin: fetched; invert unchanged)", id, ground, units)
                            }
                        }
                    } else if let failure = result.failures.first {
                        await MainActor.run {
                            state.lastRunMessage = "Auto-Alt failed for \(id): \(failure.reason) — enter ground manually"
                        }
                    }
                }
            }
        case .addReservoir:
            let id = state.swmmModel.nextID(for: .outfall)
            state.mutateSWMM { $0.outfalls.append(SWMMOutfall(id: id, x: worldPt.x, y: worldPt.y)) }
            state.swmmSelection = SWMMSelection(kind: .outfall, id: id)
            if state.autoFetchElevationOnMap {
                // T1/T8: Outfall invert is never written by Auto-Alt; leave for manual entry with visible prompt.
                state.lastRunMessage = "Manual entry required: Auto-Alt does not set outfall invert for \(id). Enter outfall invert in the Inspector."
            }
        case .addTank:
            let id = state.swmmModel.nextID(for: .storage)
            state.mutateSWMM { $0.storages.append(SWMMStorage(id: id, x: worldPt.x, y: worldPt.y)) }
            state.swmmSelection = SWMMSelection(kind: .storage, id: id)
            if state.autoFetchElevationOnMap {
                // T1/T8: Storage invert/depth is never written by Auto-Alt; leave for manual entry with visible prompt.
                state.lastRunMessage = "Manual entry required: Auto-Alt does not set storage invert for \(id). Enter storage elevation in the Inspector."
            }
        case .addPipe, .addPump, .addValve:
            if let hit = hitTestNode(at: loc, size: size, geoProjector: geoProjector) {
                if let start = state.pendingLinkStartNode {
                    guard start != hit.id else { return }
                    if state.activeTool == .addPump {
                        let pid = state.swmmModel.nextID(for: .pump)
                        state.mutateSWMM { $0.pumps.append(SWMMPump(id: pid, fromNode: start, toNode: hit.id)) }
                        state.swmmSelection = SWMMSelection(kind: .pump, id: pid)
                    } else if state.activeTool == .addValve {
                        let oid = state.swmmModel.nextID(for: .orifice)
                        state.mutateSWMM { $0.orifices.append(SWMMOrifice(id: oid, fromNode: start, toNode: hit.id)) }
                        state.swmmSelection = SWMMSelection(kind: .orifice, id: oid)
                    } else {
                        let cid = state.swmmModel.nextID(for: .conduit)
                        var len = 100.0
                        if let p1 = state.swmmModel.nodeCoordinate(start), let p2 = state.swmmModel.nodeCoordinate(hit.id) {
                            if geo != nil {
                                let tf = CoordinateTransform(crs: state.projectCRS)
                                let meters = KMLImporter.haversineMeters(tf.toWGS84(p1), tf.toWGS84(p2))
                                let factor = state.swmmModel.options.flowUnits.isSI ? 1.0 : 3.280839895
                                len = max(1.0, (meters * factor * 100).rounded() / 100.0)
                            } else {
                                len = max(1.0, (hypot(p2.x - p1.x, p2.y - p1.y) * 100).rounded() / 100.0)
                            }
                        }
                        state.mutateSWMM { $0.conduits.append(SWMMConduit(id: cid, fromNode: start, toNode: hit.id, length: len)) }
                        state.swmmSelection = SWMMSelection(kind: .conduit, id: cid)
                    }
                    state.pendingLinkStartNode = nil
                } else {
                    state.pendingLinkStartNode = hit.id
                }
            }
        case .zoomIn:
            if geo != nil, let reg = latestMapRegion {
                mapPosition = .region(MKCoordinateRegion(
                    center: reg.center,
                    span: MKCoordinateSpan(latitudeDelta: max(0.0002, reg.span.latitudeDelta / 1.4), longitudeDelta: max(0.0002, reg.span.longitudeDelta / 1.4))
                ))
            } else {
                handleScrollZoom(deltaY: 7.5, cursorInView: loc, size: size)
            }
        case .zoomOut:
            if geo != nil, let reg = latestMapRegion {
                mapPosition = .region(MKCoordinateRegion(
                    center: reg.center,
                    span: MKCoordinateSpan(latitudeDelta: min(120, reg.span.latitudeDelta * 1.4), longitudeDelta: min(180, reg.span.longitudeDelta * 1.4))
                ))
            } else {
                handleScrollZoom(deltaY: -7.5, cursorInView: loc, size: size)
            }
        default: break
        }
    }

    private func beginSWMMNodeGroupDrag(nodeIDs: Set<String>, size: CGSize) {
        draggingNodeIDs = nodeIDs
        draggingNodeID = nodeIDs.count == 1 ? nodeIDs.first : nil
        dragStartScale = max(1e-9, baseTransform(size: size).s)
        var starts: [String: Point2D] = [:]
        for nid in nodeIDs {
            if let pt = state.swmmModel.nodeCoordinate(nid) { starts[nid] = pt }
        }
        dragStartNodeCoords = starts
        var conduitVerts: [String: [Point2D]] = [:]
        for c in state.swmmModel.conduits where !c.vertices.isEmpty {
            if nodeIDs.contains(c.fromNode) && nodeIDs.contains(c.toNode) {
                conduitVerts[c.id] = c.vertices
            }
        }
        dragStartConduitVertices = conduitVerts
        if !hasRecordedDragUndo {
            state.swmmUndoStack.append(state.swmmModel)
            if state.swmmUndoStack.count > 60 { state.swmmUndoStack.removeFirst() }
            state.swmmRedoStack.removeAll()
            hasRecordedDragUndo = true
        }
    }

    private func applySWMMNodeGroupDrag(translation: CGSize) {
        let dx = Double(translation.width) / dragStartScale
        let dy = -Double(translation.height) / dragStartScale
        for (nid, startPt) in dragStartNodeCoords {
            state.swmmModel.setNodeCoordinate(id: nid, to: Point2D(x: startPt.x + dx, y: startPt.y + dy))
        }
        if !dragStartConduitVertices.isEmpty {
            for i in state.swmmModel.conduits.indices {
                if let origVerts = dragStartConduitVertices[state.swmmModel.conduits[i].id] {
                    state.swmmModel.conduits[i].vertices = origVerts.map { Point2D(x: $0.x + dx, y: $0.y + dy) }
                }
            }
        }
        if state.model.defaults.autoLength {
            for i in state.swmmModel.conduits.indices {
                if draggingNodeIDs.contains(state.swmmModel.conduits[i].fromNode) || draggingNodeIDs.contains(state.swmmModel.conduits[i].toNode) {
                    let pts = state.swmmModel.polyline(for: state.swmmModel.conduits[i].id)
                    let len = swmmPolylineLength(pts)
                    if len > 0.1 { state.swmmModel.conduits[i].length = (len * 100).rounded() / 100.0 }
                }
            }
        }
        state.isDirty = true
    }

    private func syncSWMMRegionSelectedLinks() {
        let nodes = state.regionSelectedNodes
        var links: Set<String> = []
        for c in state.swmmModel.conduits where nodes.contains(c.fromNode) && nodes.contains(c.toNode) { links.insert(c.id) }
        for p in state.swmmModel.pumps where nodes.contains(p.fromNode) && nodes.contains(p.toNode) { links.insert(p.id) }
        for o in state.swmmModel.orifices where nodes.contains(o.fromNode) && nodes.contains(o.toNode) { links.insert(o.id) }
        for w in state.swmmModel.weirs where nodes.contains(w.fromNode) && nodes.contains(w.toNode) { links.insert(w.id) }
        state.regionSelectedLinks = links
    }

    private func selectSWMMElementsInRect(_ rect: CGRect, size: CGSize, geoProjector: ((Point2D) -> CGPoint?)? = nil) {
        var nodes: Set<String> = []
        for (id, pt) in state.swmmModel.nodeCoordinatesMap() {
            let sp = geoProjector != nil ? geoProjector?(pt) : worldToScreen(pt, size: size)
            if let sp, rect.contains(sp) { nodes.insert(id) }
        }
        state.regionSelectedNodes = nodes
        syncSWMMRegionSelectedLinks()
        state.swmmSelection = nil
    }

    private func swmmPolylineLength(_ pts: [Point2D]) -> Double {
        guard pts.count >= 2 else { return 0 }
        var total = 0.0
        for i in 0..<(pts.count - 1) {
            total += hypot(pts[i + 1].x - pts[i].x, pts[i + 1].y - pts[i].y)
        }
        return total
    }

    private func nearestSWMMSegmentIndex(point p: CGPoint, polyline pts: [CGPoint]) -> Int {
        guard pts.count >= 2 else { return 0 }
        var bestIdx = 0
        var bestDist = CGFloat.infinity
        for i in 0..<(pts.count - 1) {
            let a = pts[i], b = pts[i + 1]
            let dx = b.x - a.x, dy = b.y - a.y, len2 = dx * dx + dy * dy
            let t = len2 > 1e-6 ? max(0, min(1, ((p.x - a.x) * dx + (p.y - a.y) * dy) / len2)) : 0
            let d = hypot(p.x - (a.x + t * dx), p.y - (a.y + t * dy))
            if d < bestDist { bestDist = d; bestIdx = i }
        }
        return bestIdx
    }

    private func hitTestNode(at pt: CGPoint, size: CGSize, geoProjector: ((Point2D) -> CGPoint?)?) -> SWMMSelection? {
        func mapP(_ w: Point2D) -> CGPoint? { geoProjector != nil ? geoProjector?(w) : worldToScreen(w, size: size) }
        for j in state.swmmModel.junctions {
            if let s = mapP(Point2D(x: j.x, y: j.y)), hypot(s.x - pt.x, s.y - pt.y) <= 13 { return SWMMSelection(kind: .junction, id: j.id) }
        }
        for o in state.swmmModel.outfalls {
            if let s = mapP(Point2D(x: o.x, y: o.y)), hypot(s.x - pt.x, s.y - pt.y) <= 14 { return SWMMSelection(kind: .outfall, id: o.id) }
        }
        for st in state.swmmModel.storages {
            if let s = mapP(Point2D(x: st.x, y: st.y)), hypot(s.x - pt.x, s.y - pt.y) <= 14 { return SWMMSelection(kind: .storage, id: st.id) }
        }
        return nil
    }

    private func hitTestLink(at pt: CGPoint, size: CGSize, geoProjector: ((Point2D) -> CGPoint?)?) -> SWMMSelection? {
        func mapP(_ w: Point2D) -> CGPoint? { geoProjector != nil ? geoProjector?(w) : worldToScreen(w, size: size) }
        func hitPolyline(_ worldPts: [Point2D]) -> Bool {
            let pts = worldPts.compactMap(mapP)
            guard pts.count >= 2 else { return false }
            for i in 0..<(pts.count - 1) {
                let p1 = pts[i], p2 = pts[i + 1]
                let dx = p2.x - p1.x, dy = p2.y - p1.y, len2 = dx * dx + dy * dy
                let t = len2 > 1e-6 ? max(0, min(1, ((pt.x - p1.x) * dx + (pt.y - p1.y) * dy) / len2)) : 0
                if hypot(pt.x - (p1.x + t * dx), pt.y - (p1.y + t * dy)) <= 9 { return true }
            }
            return false
        }
        func hitSeg(_ from: String, _ to: String) -> Bool {
            guard let p1 = state.swmmModel.nodeCoordinate(from), let p2 = state.swmmModel.nodeCoordinate(to) else { return false }
            return hitPolyline([p1, p2])
        }
        for c in state.swmmModel.conduits where hitPolyline(state.swmmModel.polyline(for: c.id)) { return SWMMSelection(kind: .conduit, id: c.id) }
        for p in state.swmmModel.pumps where hitSeg(p.fromNode, p.toNode) { return SWMMSelection(kind: .pump, id: p.id) }
        for o in state.swmmModel.orifices where hitSeg(o.fromNode, o.toNode) { return SWMMSelection(kind: .orifice, id: o.id) }
        for w in state.swmmModel.weirs where hitSeg(w.fromNode, w.toNode) { return SWMMSelection(kind: .weir, id: w.id) }
        return nil
    }

    private func hitTestSubcatchment(at pt: CGPoint, size: CGSize, geoProjector: ((Point2D) -> CGPoint?)?) -> SWMMSelection? {
        func mapP(_ w: Point2D) -> CGPoint? { geoProjector != nil ? geoProjector?(w) : worldToScreen(w, size: size) }
        // Check in reverse order so smaller/newer top-most polygons hit first
        for sc in state.swmmModel.subcatchments.reversed() {
            let poly = sc.polygon.compactMap(mapP).map { Point2D(x: Double($0.x), y: Double($0.y)) }
            if poly.count >= 3, SWMMSubcatchment.pointInPolygon(Point2D(x: Double(pt.x), y: Double(pt.y)), polygon: poly) {
                return SWMMSelection(kind: .subcatchment, id: sc.id)
            }
        }
        return nil
    }

    private func hoverText(at pt: CGPoint, size: CGSize, geoProjector: ((Point2D) -> CGPoint?)?) -> String? {
        if let n = hitTestNode(at: pt, size: size, geoProjector: geoProjector) {
            if let res = state.swmmResults, res.succeeded,
               let v = res.nodeValue(id: n.id, parameter: state.swmmNodeParam, period: state.currentPeriod) {
                return "\(n.kind.rawValue) \(n.id) • \(state.swmmNodeParam.rawValue): \(String(format: "%.2f", v))"
            }
            return "\(n.kind.rawValue) \(n.id)"
        }
        if let l = hitTestLink(at: pt, size: size, geoProjector: geoProjector) {
            if let res = state.swmmResults, res.succeeded,
               let v = res.linkValue(id: l.id, parameter: state.swmmLinkParam, period: state.currentPeriod) {
                return "\(l.kind.rawValue) \(l.id) • \(state.swmmLinkParam.rawValue): \(String(format: "%.2f", v))"
            }
            return "\(l.kind.rawValue) \(l.id)"
        }
        if state.mapOptions.showSubcatchments,
           let scHit = hitTestSubcatchment(at: pt, size: size, geoProjector: geoProjector),
           let sc = state.swmmModel.subcatchments.first(where: { $0.id == scHit.id }) {
            let unit = state.swmmModel.options.flowUnits.isSI ? "ha" : "ac"
            return String(format: "Subcatchment %@ • %.3f %@ • %.0f%% imp • Outlet %@", sc.id, sc.area, unit, sc.impervPct, sc.outlet.isEmpty ? "—" : sc.outlet)
        }
        return nil
    }

    private func activeLiftStationOverlayTarget() -> (id: String, kind: String, title: String)? {
        let basins = state.rawTerrainBasinSWMMNodeIDs
        let infeasible = state.infeasibleSWMMConduitIDs
        if let sel = state.swmmSelection {
            if sel.kind.isNode && basins.contains(sel.id) {
                return (sel.id, "basin", "Basin \(sel.id)")
            }
            if sel.kind == .conduit && infeasible.contains(sel.id) {
                return (sel.id, "infeasible_reach", "Infeasible Reach \(sel.id)")
            }
        }
        if let firstInf = infeasible.sorted().first {
            return (firstInf, "infeasible_reach", "\(infeasible.count) Infeasible Reach(es)")
        }
        if let firstBasin = basins.sorted().first {
            return (firstBasin, "basin", "\(basins.count) Raw-Terrain Basin(s)")
        }
        return nil
    }

    private func registerSnapshotCapture(size: CGSize) {
        state.captureCanvasPNG = {
            let isOSM = state.mapUnderlayMode == .openStreetMap
            let snapView = ZStack {
                (isOSM
                    ? Color(red: 0.95, green: 0.96, blue: 0.94)
                    : (state.mapOptions.darkCanvasBackground ? Color(red: 0.09, green: 0.11, blue: 0.14) : Color.white))
                if isOSM {
                    OSMTileBackdropView(
                        crs: state.projectCRS,
                        bounds: state.swmmModel.computedBounds,
                        zoomScale: state.zoomScale,
                        panOffset: state.panOffset,
                        viewportSize: size
                    )
                }
                swmmCanvas(size: size, geoProjector: nil, renderTick: 0)
            }
            .frame(width: max(600, size.width), height: max(400, size.height))
            let renderer = ImageRenderer(content: snapView)
            renderer.scale = 2.0
            guard let cgImg = renderer.cgImage else { return nil }
            let rep = NSBitmapImageRep(cgImage: cgImg)
            return rep.representation(using: .png, properties: [:])
        }
    }
}

private struct SWMMScrollWheelCatcher: NSViewRepresentable {
    let onScroll: (CGFloat, CGPoint) -> Void

    func makeNSView(context: Context) -> ScrollMonitorView {
        let v = ScrollMonitorView()
        v.onScroll = onScroll
        return v
    }

    func updateNSView(_ nsView: ScrollMonitorView, context: Context) {
        nsView.onScroll = onScroll
    }

    final class ScrollMonitorView: NSView {
        var onScroll: ((CGFloat, CGPoint) -> Void)?
        private var monitor: Any?

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            removeMonitor()
            guard window != nil else { return }
            monitor = NSEvent.addLocalMonitorForEvents(matching: .scrollWheel) { [weak self] event in
                guard let self, let win = self.window, event.window === win else { return event }
                let locInSelf = self.convert(event.locationInWindow, from: nil)
                if self.bounds.contains(locInSelf) {
                    let swiftUIPt = CGPoint(x: locInSelf.x, y: self.bounds.height - locInSelf.y)
                    let dy = event.hasPreciseScrollingDeltas ? event.scrollingDeltaY * 0.25 : event.scrollingDeltaY * 1.5
                    self.onScroll?(dy, swiftUIPt)
                    return nil
                }
                return event
            }
        }

        private func removeMonitor() {
            if let m = monitor {
                NSEvent.removeMonitor(m)
                monitor = nil
            }
        }

        deinit { removeMonitor() }
    }
}

private struct SWMMQuickCRSPopover: View {
    @ObservedObject var state: AppState
    @Environment(\.dismiss) private var dismiss
    @State private var utmZone: Int = 36
    @State private var northern: Bool = true

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Project Coordinate System (CRS)").font(.headline)
            ForEach(CRSDefinition.commonPresets, id: \.self) { preset in
                Button {
                    state.projectCRS = preset
                    dismiss()
                } label: {
                    HStack {
                        Text(preset.displayName).font(.system(size: 12))
                        Spacer()
                        if state.projectCRS == preset { Image(systemName: "checkmark").foregroundStyle(Color.accentColor) }
                    }
                }
                .buttonStyle(.plain)
            }
            Divider()
            HStack {
                Stepper("UTM: \(utmZone)", value: $utmZone, in: 1...60)
                Toggle("N", isOn: $northern).toggleStyle(.checkbox)
                Button("Set") { state.projectCRS = .utm(zone: utmZone, northern: northern); dismiss() }.controlSize(.small)
            }
        }
        .padding(12)
        .frame(width: 320)
    }
}

private struct SWMMLegendCard: View {
    let title: String
    let minVal: Double
    let maxVal: Double

    var body: some View {
        let span = max(1e-6, maxVal - minVal)
        let stops = (0..<5).map { i -> (Color, String) in
            let c = RGBColor.epanetRamp[i]
            let lo = minVal + span * Double(i) / 5.0
            let hi = minVal + span * Double(i + 1) / 5.0
            return (Color(red: Double(c.r) / 255, green: Double(c.g) / 255, blue: Double(c.b) / 255),
                    String(format: "%.2f – %.2f", lo, hi))
        }
        return VStack(alignment: .leading, spacing: 3) {
            Text(title).font(.system(size: 10.5, weight: .bold))
            ForEach(0..<stops.count, id: \.self) { idx in
                HStack(spacing: 5) {
                    RoundedRectangle(cornerRadius: 2)
                        .fill(stops[idx].0)
                        .frame(width: 14, height: 8)
                    Text(stops[idx].1).font(.system(size: 9.5, design: .monospaced))
                }
            }
        }
        .padding(8)
        .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: 7))
    }
}

// MARK: - SWMM Browser & Complete Property Editor (All 7 Element Types)

struct SWMMBrowserAndInspectorView: View {
    @ObservedObject var state: AppState
    @State private var category: SWMMElementKind = .junction

    var body: some View {
        VStack(spacing: 0) {
            VStack(spacing: 6) {
                HStack {
                    Text("SWMM Browser").font(.system(size: 11, weight: .semibold)).foregroundStyle(.teal)
                    Spacer()
                    Picker("", selection: $state.browserTab) {
                        ForEach(BrowserTab.allCases) { t in Text(t.rawValue).tag(t) }
                    }.pickerStyle(.segmented).frame(width: 120).controlSize(.small)
                }
                .padding(.horizontal, 10).padding(.top, 6)

                if state.browserTab == .data {
                    Picker("", selection: $category) {
                        Text("Manholes (\(state.swmmModel.junctions.count))").tag(SWMMElementKind.junction)
                        Text("Outfalls (\(state.swmmModel.outfalls.count))").tag(SWMMElementKind.outfall)
                        Text("Storage (\(state.swmmModel.storages.count))").tag(SWMMElementKind.storage)
                        Text("Conduits (\(state.swmmModel.conduits.count))").tag(SWMMElementKind.conduit)
                        Text("Pumps (\(state.swmmModel.pumps.count))").tag(SWMMElementKind.pump)
                        Text("Orifices (\(state.swmmModel.orifices.count))").tag(SWMMElementKind.orifice)
                        Text("Weirs (\(state.swmmModel.weirs.count))").tag(SWMMElementKind.weir)
                        Text("Subcatchments (\(state.swmmModel.subcatchments.count))").tag(SWMMElementKind.subcatchment)
                    }.labelsHidden().padding(.horizontal, 8)

                    List {
                        switch category {
                        case .junction: ForEach(state.swmmModel.junctions) { row(id: $0.id, kind: .junction) }
                        case .outfall: ForEach(state.swmmModel.outfalls) { row(id: $0.id, kind: .outfall) }
                        case .storage: ForEach(state.swmmModel.storages) { row(id: $0.id, kind: .storage) }
                        case .conduit: ForEach(state.swmmModel.conduits) { row(id: $0.id, kind: .conduit) }
                        case .pump: ForEach(state.swmmModel.pumps) { row(id: $0.id, kind: .pump) }
                        case .orifice: ForEach(state.swmmModel.orifices) { row(id: $0.id, kind: .orifice) }
                        case .weir: ForEach(state.swmmModel.weirs) { row(id: $0.id, kind: .weir) }
                        case .subcatchment: ForEach(state.swmmModel.subcatchments) { row(id: $0.id, kind: .subcatchment) }
                        }
                    }
                    .listStyle(.inset)

                    HStack(spacing: 6) {
                        Button {
                            switch category {
                            case .junction: state.activeTool = .addJunction
                            case .outfall: state.activeTool = .addReservoir
                            case .storage: state.activeTool = .addTank
                            case .conduit: state.activeTool = .addPipe
                            case .pump: state.activeTool = .addPump
                            case .orifice, .weir: state.activeTool = .addValve
                            case .subcatchment: state.activeTool = .addSubcatchment
                            }
                        } label: { Image(systemName: "plus") }.controlSize(.small)

                        Button { state.deleteSelected() } label: { Image(systemName: "minus") }
                            .controlSize(.small)
                            .disabled(state.swmmSelection == nil)

                        Button("Options") { state.activeSheet = .analysisOptions(initialTab: 0) }
                            .controlSize(.mini)
                        Button("Lift Station...") {
                            state.activeSheet = .liftStation(targetID: state.swmmSelection?.id, targetKind: "manual")
                        }
                        .controlSize(.mini)
                        .tint(.orange)
                        Spacer()
                    }
                    .padding(.horizontal, 8)
                    .padding(.bottom, 6)
                } else {
                    Form {
                        Picker("Nodes", selection: $state.swmmNodeParam) {
                            ForEach(SWMMNodeParameter.allCases) { p in Text(p.rawValue).tag(p) }
                        }
                        Picker("Links", selection: $state.swmmLinkParam) {
                            ForEach(SWMMLinkParameter.allCases) { p in Text(p.rawValue).tag(p) }
                        }
                        if let res = state.swmmResults, res.succeeded, res.periodCount > 1 {
                            Slider(value: Binding(get: { Double(state.currentPeriod) }, set: { state.currentPeriod = Int($0.rounded()) }), in: 0...Double(res.periodCount - 1), step: 1)
                            HStack {
                                Button { state.stepPeriod(-1) } label: { Image(systemName: "backward.frame.fill") }
                                Button { state.togglePlayback() } label: { Image(systemName: state.isPlaying ? "pause.fill" : "play.fill") }
                                Button { state.stepPeriod(1) } label: { Image(systemName: "forward.frame.fill") }
                                Spacer()
                                Text("\(res.formattedTime(at: state.currentPeriod)) hrs").font(.caption.monospaced())
                            }.controlSize(.mini)
                        }
                        Toggle("2D Surface Mesh", isOn: $state.showSWMM2DMesh).controlSize(.small)
                            .disabled(state.swmmModel.surfaceMesh.isEmpty)
                        Toggle("Subcatchments", isOn: $state.mapOptions.showSubcatchments).controlSize(.small)
                        Toggle("Hatch Subcatchments", isOn: $state.mapOptions.hatchSubcatchments).controlSize(.small)
                            .disabled(!state.mapOptions.showSubcatchments)
                        Toggle("Subcatchment IDs", isOn: $state.mapOptions.showMapLabels).controlSize(.small)
                        Toggle("Node IDs", isOn: $state.mapOptions.showNodeIDs).controlSize(.small)
                        Toggle("Node Values", isOn: $state.mapOptions.showNodeValues).controlSize(.small)
                        Toggle("Link IDs", isOn: $state.mapOptions.showLinkIDs).controlSize(.small)
                        Toggle("Link Values", isOn: $state.mapOptions.showLinkValues).controlSize(.small)
                        Picker("Flow Arrows", selection: $state.mapOptions.flowArrowStyle) {
                            ForEach(ArrowStyle.allCases) { a in Text(a.rawValue).tag(a) }
                        }.controlSize(.small)
                        Toggle("Dark Canvas", isOn: $state.mapOptions.darkCanvasBackground).controlSize(.small)
                    }
                    .formStyle(.grouped)
                }
            }
            .frame(minHeight: 230, maxHeight: 330)

            Divider()

            // Property Editor for all 7 SWMM Element Types
            ScrollView {
                if let sel = state.swmmSelection {
                    VStack(spacing: 6) {
                        HStack {
                            Text("\(sel.kind.rawValue) \(sel.id)").font(.headline)
                            Spacer()
                            if sel.kind.isLink {
                                Button {
                                    state.reverseSelectedLink()
                                } label: {
                                    Label("Reverse", systemImage: "arrow.left.arrow.right")
                                }
                                .buttonStyle(.bordered)
                                .controlSize(.mini)
                                .help("Reverse From/To link direction")
                            }
                        }
                        Divider()
                        // Inline Lift Station Decision Card for basins, infeasible reaches, or existing lift-station elements
                        if (sel.kind.isNode && state.rawTerrainBasinSWMMNodeIDs.contains(sel.id))
                            || (sel.kind == .conduit && state.infeasibleSWMMConduitIDs.contains(sel.id)) {
                            let isReach = (sel.kind == .conduit)
                            VStack(alignment: .leading, spacing: 5) {
                                Label(isReach ? "Infeasible Gravity Reach" : "Raw-Terrain Basin Detected", systemImage: "exclamationmark.triangle.fill")
                                    .font(.caption.bold())
                                    .foregroundStyle(.orange)
                                Text("Alternatives: raise depth cap, reroute, accept deep trench, or add an engineer-confirmed lift station.")
                                    .font(.caption2)
                                    .foregroundStyle(.secondary)
                                Button("Open Lift Station Decision Card...") {
                                    state.activeSheet = .liftStation(targetID: sel.id, targetKind: isReach ? "infeasible_reach" : "basin")
                                }
                                .buttonStyle(.borderedProminent)
                                .tint(.orange)
                                .controlSize(.small)
                            }
                            .padding(8)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .background(Color.orange.opacity(0.10), in: RoundedRectangle(cornerRadius: 7))
                            .overlay(RoundedRectangle(cornerRadius: 7).stroke(Color.orange.opacity(0.4), lineWidth: 1))
                        }
                        if let rec = state.swmmModel.liftStations.first(where: {
                            $0.storageNodeID == sel.id || $0.manifoldNodeID == sel.id || $0.pumpLinkID == sel.id || $0.forceMainConduitID == sel.id
                        }) {
                            let rev = SWMMLiftStationEngine.reviewStation(record: rec, in: state.swmmModel, standard: state.designStandard)
                            VStack(alignment: .leading, spacing: 4) {
                                Label("Lift Station \(rec.spec.stationID)", systemImage: "arrow.up.circle.fill")
                                    .font(.caption.bold())
                                    .foregroundStyle(.teal)
                                if let h = rev.compliance.hydraulicResult, let opQ = h.operatingFlowLPS, let opH = h.operatingHeadMeters {
                                    Text(String(format: "Operating pt: %.2f L/s @ %.2f m • v = %.2f m/s", opQ, opH, h.forceMainVelocityMS ?? 0))
                                        .font(.caption2.monospaced())
                                }
                                Text(rev.issues.isEmpty ? "All lift-station checks passed." : "\(rev.issues.count) review finding(s)")
                                    .font(.caption2)
                                    .foregroundStyle(rev.issues.isEmpty ? .green : .orange)
                                Button("Inspect Lift Station...") {
                                    state.activeSheet = .liftStation(targetID: rec.storageNodeID, targetKind: "basin")
                                }
                                .controlSize(.mini)
                            }
                            .padding(8)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .background(Color.teal.opacity(0.10), in: RoundedRectangle(cornerRadius: 7))
                        }
                        if sel.kind == .junction, state.swmmModel.junctions.contains(where: { $0.id == sel.id }) {
                            swmmNum("X-Coord", value: swmmJunctionBinding(sel.id, \.x, default: 0))
                            swmmNum("Y-Coord", value: swmmJunctionBinding(sel.id, \.y, default: 0))
                            swmmNum("Invert Elev", value: swmmJunctionBinding(sel.id, \.invertElev, default: 0))
                            swmmNum("Max Depth", value: swmmJunctionBinding(sel.id, \.maxDepth, default: 0))
                            swmmNum("Init Depth", value: swmmJunctionBinding(sel.id, \.initDepth, default: 0))
                            swmmNum("Surcharge Depth", value: swmmJunctionBinding(sel.id, \.surchargeDepth, default: 0))
                            swmmNum("Ponded Area", value: swmmJunctionBinding(sel.id, \.pondedArea, default: 0))
                            swmmNum("Base Inflow", value: swmmJunctionBinding(sel.id, \.baseInflow, default: 0))
                        } else if sel.kind == .outfall, let outfall = state.swmmModel.outfalls.first(where: { $0.id == sel.id }) {
                            swmmNum("X-Coord", value: swmmOutfallBinding(sel.id, \.x, default: 0))
                            swmmNum("Y-Coord", value: swmmOutfallBinding(sel.id, \.y, default: 0))
                            swmmNum("Invert Elev", value: swmmOutfallBinding(sel.id, \.invertElev, default: 0))
                            Picker("Outfall Type", selection: swmmOutfallBinding(sel.id, \.outfallType, default: .free)) {
                                ForEach(SWMMOutfallType.allCases) { t in Text(t.rawValue).tag(t) }
                            }
                            if outfall.outfallType == .fixed {
                                swmmNum("Fixed Stage", value: swmmOutfallBinding(sel.id, \.fixedStage, default: 0))
                            }
                            Toggle("Tide Gate", isOn: swmmOutfallBinding(sel.id, \.gated, default: false)).controlSize(.small)
                        } else if sel.kind == .storage, state.swmmModel.storages.contains(where: { $0.id == sel.id }) {
                            swmmNum("X-Coord", value: swmmStorageBinding(sel.id, \.x, default: 0))
                            swmmNum("Y-Coord", value: swmmStorageBinding(sel.id, \.y, default: 0))
                            swmmNum("Invert Elev", value: swmmStorageBinding(sel.id, \.invertElev, default: 0))
                            swmmNum("Max Depth", value: swmmStorageBinding(sel.id, \.maxDepth, default: 0))
                            swmmNum("Init Depth", value: swmmStorageBinding(sel.id, \.initDepth, default: 0))
                            swmmNum("Area Coeff A", value: swmmStorageBinding(sel.id, \.coeffA, default: 0))
                            swmmNum("Exponent B", value: swmmStorageBinding(sel.id, \.expB, default: 0))
                            swmmNum("Constant C", value: swmmStorageBinding(sel.id, \.constC, default: 0))
                        } else if sel.kind == .conduit, let conduit = state.swmmModel.conduits.first(where: { $0.id == sel.id }) {
                            swmmRead("From Node", conduit.fromNode)
                            swmmRead("To Node", conduit.toNode)
                            swmmNum("Length", value: swmmConduitBinding(sel.id, \.length, default: 0))
                            swmmNum("Manning n", value: swmmConduitBinding(sel.id, \.roughness, default: 0.013))
                            HStack {
                                Text("Material Preset").font(.caption).foregroundStyle(.secondary).frame(width: 105, alignment: .leading)
                                Menu("Apply Manning n...") {
                                    ForEach(PipeMaterialPreset.swmmPresets) { preset in
                                        Button("\(preset.name) (n = \(String(format: "%.3f", preset.manningN)))") {
                                            state.mutateSWMM { m in
                                                if let idx = m.conduits.firstIndex(where: { $0.id == sel.id }) {
                                                    m.conduits[idx].roughness = preset.manningN
                                                }
                                            }
                                        }
                                    }
                                }
                                .controlSize(.small)
                            }
                            swmmNum("Inlet Offset", value: swmmConduitBinding(sel.id, \.inOffset, default: 0))
                            swmmNum("Outlet Offset", value: swmmConduitBinding(sel.id, \.outOffset, default: 0))
                            swmmNum("Diameter / H", value: swmmConduitBinding(sel.id, \.geom1, default: 0.3))
                            Picker("Shape", selection: swmmConduitBinding(sel.id, \.shape, default: .circular)) {
                                ForEach(SWMMConduitShape.allCases) { s in Text(s.rawValue).tag(s) }
                            }
                        } else if sel.kind == .pump, let pump = state.swmmModel.pumps.first(where: { $0.id == sel.id }) {
                            swmmRead("From Node", pump.fromNode)
                            swmmRead("To Node", pump.toNode)
                            swmmText("Pump Curve", text: swmmPumpBinding(sel.id, \.curveName, default: ""))
                            swmmText("Initial Status", text: swmmPumpBinding(sel.id, \.initialStatus, default: "ON"))
                            swmmNum("Startup Depth", value: swmmPumpBinding(sel.id, \.startupDepth, default: 0))
                            swmmNum("Shutoff Depth", value: swmmPumpBinding(sel.id, \.shutoffDepth, default: 0))
                        } else if sel.kind == .orifice, let orifice = state.swmmModel.orifices.first(where: { $0.id == sel.id }) {
                            swmmRead("From Node", orifice.fromNode)
                            swmmRead("To Node", orifice.toNode)
                            swmmText("Orifice Type", text: swmmOrificeBinding(sel.id, \.type, default: "SIDE"))
                            swmmNum("Offset", value: swmmOrificeBinding(sel.id, \.offset, default: 0))
                            swmmNum("Discharge Coeff", value: swmmOrificeBinding(sel.id, \.dischargeCoeff, default: 0.65))
                            swmmNum("Opening Height", value: swmmOrificeBinding(sel.id, \.geom1, default: 0.3))
                        } else if sel.kind == .weir, let weir = state.swmmModel.weirs.first(where: { $0.id == sel.id }) {
                            swmmRead("From Node", weir.fromNode)
                            swmmRead("To Node", weir.toNode)
                            swmmText("Weir Type", text: swmmWeirBinding(sel.id, \.type, default: "TRANSVERSE"))
                            swmmNum("Crest Height", value: swmmWeirBinding(sel.id, \.crestHeight, default: 0))
                            swmmNum("Discharge Coeff", value: swmmWeirBinding(sel.id, \.dischargeCoeff, default: 1.84))
                            swmmNum("Opening Height", value: swmmWeirBinding(sel.id, \.geom1, default: 0.5))
                            swmmNum("Weir Length", value: swmmWeirBinding(sel.id, \.geom2, default: 1.0))
                        } else if sel.kind == .subcatchment, let sc = state.swmmModel.subcatchments.first(where: { $0.id == sel.id }) {
                            let areaUnit = state.swmmModel.options.flowUnits.isSI ? "ha" : "ac"
                            let lenUnit = state.swmmModel.options.flowUnits.isSI ? "m" : "ft"
                            HStack {
                                Text("Outlet Node").font(.caption).foregroundStyle(.secondary).frame(width: 105, alignment: .leading)
                                Picker("", selection: swmmSubcatchmentBinding(sel.id, \.outlet, default: "")) {
                                    Text("(None)").tag("")
                                    ForEach(state.swmmModel.allNodeIDs, id: \.self) { nid in
                                        Text(nid).tag(nid)
                                    }
                                }
                                .labelsHidden()
                                .controlSize(.small)
                            }
                            HStack {
                                Text("Rain Gage").font(.caption).foregroundStyle(.secondary).frame(width: 105, alignment: .leading)
                                Picker("", selection: swmmSubcatchmentBinding(sel.id, \.rainGage, default: "")) {
                                    ForEach(state.swmmModel.rainGages, id: \.id) { rg in
                                        Text(rg.id).tag(rg.id)
                                    }
                                    if !sc.rainGage.isEmpty && !state.swmmModel.rainGages.contains(where: { $0.id == sc.rainGage }) {
                                        Text(sc.rainGage).tag(sc.rainGage)
                                    }
                                }
                                .labelsHidden()
                                .controlSize(.small)
                                if state.swmmModel.rainGages.isEmpty {
                                    Button("Add") {
                                        state.mutateSWMM { m in
                                            let rg = m.ensureDefaultRainGage()
                                            if let idx = m.subcatchments.firstIndex(where: { $0.id == sel.id }) {
                                                m.subcatchments[idx].rainGage = rg
                                            }
                                        }
                                    }
                                    .controlSize(.mini)
                                }
                            }
                            swmmNum("Area (\(areaUnit))", value: swmmSubcatchmentBinding(sel.id, \.area, default: 0.5))
                            HStack {
                                Text("Polygon").font(.caption).foregroundStyle(.secondary).frame(width: 105, alignment: .leading)
                                Text("\(sc.polygon.count) vertices").font(.caption.monospaced())
                                Spacer()
                                Button("Recompute") {
                                    state.mutateSWMM { m in
                                        guard let idx = m.subcatchments.firstIndex(where: { $0.id == sel.id }) else { return }
                                        let isSI = m.options.flowUnits.isSI
                                        let a = SWMMSubcatchment.computedArea(polygon: m.subcatchments[idx].polygon, isSI: isSI, crs: state.projectCRS)
                                        if a > 0 {
                                            m.subcatchments[idx].area = (a * 10_000).rounded() / 10_000.0
                                            m.subcatchments[idx].width = SWMMSubcatchment.suggestedWidth(areaInModelUnits: a, isSI: isSI)
                                        }
                                    }
                                }
                                .controlSize(.mini)
                            }
                            swmmNum("% Impervious", value: swmmSubcatchmentBinding(sel.id, \.impervPct, default: 45))
                            swmmNum("Width (\(lenUnit))", value: swmmSubcatchmentBinding(sel.id, \.width, default: 100))
                            swmmNum("Slope (%)", value: swmmSubcatchmentBinding(sel.id, \.slopePct, default: 1.0))
                            Divider()
                            swmmNum("N-Imperv", value: swmmSubcatchmentBinding(sel.id, \.nImperv, default: 0.012))
                            swmmNum("N-Perv", value: swmmSubcatchmentBinding(sel.id, \.nPerv, default: 0.1))
                            swmmNum("Dstore-Imp", value: swmmSubcatchmentBinding(sel.id, \.sImperv, default: 1.5))
                            swmmNum("Dstore-Perv", value: swmmSubcatchmentBinding(sel.id, \.sPerv, default: 4.5))
                            swmmNum("% Zero-Imp", value: swmmSubcatchmentBinding(sel.id, \.pctZero, default: 25))
                            Divider()
                            swmmNum("Max Infil Rate", value: swmmSubcatchmentBinding(sel.id, \.maxRate, default: 75))
                            swmmNum("Min Infil Rate", value: swmmSubcatchmentBinding(sel.id, \.minRate, default: 10))
                            swmmNum("Decay Rate", value: swmmSubcatchmentBinding(sel.id, \.decay, default: 4.0))
                        }

                        if let res = state.swmmResults, res.succeeded {
                            if sel.kind.isNode {
                                Divider()
                                ForEach(SWMMNodeParameter.allCases) { p in
                                    let v = res.nodeValue(id: sel.id, parameter: p, period: state.currentPeriod) ?? 0
                                    HStack {
                                        Text(p.rawValue).font(.caption)
                                        Spacer()
                                        Text(String(format: "%.3f", v)).font(.caption.monospaced()).bold()
                                    }
                                    .padding(4).background(Color.yellow.opacity(0.15), in: RoundedRectangle(cornerRadius: 4))
                                }
                            } else if sel.kind.isLink {
                                Divider()
                                ForEach(SWMMLinkParameter.allCases) { p in
                                    let v = res.linkValue(id: sel.id, parameter: p, period: state.currentPeriod) ?? 0
                                    HStack {
                                        Text(p.rawValue).font(.caption)
                                        Spacer()
                                        Text(String(format: "%.3f", v)).font(.caption.monospaced()).bold()
                                    }
                                    .padding(4).background(Color.yellow.opacity(0.15), in: RoundedRectangle(cornerRadius: 4))
                                }
                            }
                        }
                    }
                    .padding(10)
                    .id(sel)
                } else {
                    Text("Select a Manhole, Outfall, Storage Unit, Conduit, or Subcatchment to edit properties.")
                        .font(.caption).foregroundStyle(.secondary).padding(24)
                }
            }
        }
        .background(Color(nsColor: .controlBackgroundColor))
    }

    private func row(id: String, kind: SWMMElementKind) -> some View {
        let isSel = state.swmmSelection == SWMMSelection(kind: kind, id: id)
        return Text(id).font(.system(size: 12, design: .monospaced))
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
            .onTapGesture {
                state.focusOnSWMMElement(kind: kind, id: id)
            }
            .listRowBackground(isSel ? Color.accentColor.opacity(0.22) : Color.clear)
    }

    private func swmmNum(_ label: String, value: Binding<Double>) -> some View {
        let dirtyBinding = Binding<Double>(
            get: { value.wrappedValue },
            set: { value.wrappedValue = $0; state.isDirty = true }
        )
        return HStack {
            Text(label).font(.caption).foregroundStyle(.secondary).frame(width: 105, alignment: .leading)
            TextField("", value: dirtyBinding, format: .number).textFieldStyle(.roundedBorder).controlSize(.small)
        }
    }

    private func swmmText(_ label: String, text: Binding<String>) -> some View {
        let dirtyBinding = Binding<String>(
            get: { text.wrappedValue },
            set: { text.wrappedValue = $0; state.isDirty = true }
        )
        return HStack {
            Text(label).font(.caption).foregroundStyle(.secondary).frame(width: 105, alignment: .leading)
            TextField("", text: dirtyBinding).textFieldStyle(.roundedBorder).controlSize(.small)
        }
    }

    private func swmmRead(_ label: String, _ value: String) -> some View {
        HStack {
            Text(label).font(.caption).foregroundStyle(.secondary).frame(width: 105, alignment: .leading)
            Text(value).font(.caption.monospaced()).frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    // MARK: - Safe ID-Based SWMM Bindings

    private func swmmJunctionBinding<T>(_ id: String, _ kp: WritableKeyPath<SWMMJunction, T>, default fallback: T) -> Binding<T> {
        Binding(
            get: { state.swmmModel.junctions.first(where: { $0.id == id })?[keyPath: kp] ?? fallback },
            set: { val in
                guard let idx = state.swmmModel.junctions.firstIndex(where: { $0.id == id }) else { return }
                state.swmmModel.junctions[idx][keyPath: kp] = val
                state.isDirty = true
            }
        )
    }

    private func swmmOutfallBinding<T>(_ id: String, _ kp: WritableKeyPath<SWMMOutfall, T>, default fallback: T) -> Binding<T> {
        Binding(
            get: { state.swmmModel.outfalls.first(where: { $0.id == id })?[keyPath: kp] ?? fallback },
            set: { val in
                guard let idx = state.swmmModel.outfalls.firstIndex(where: { $0.id == id }) else { return }
                state.swmmModel.outfalls[idx][keyPath: kp] = val
                state.isDirty = true
            }
        )
    }

    private func swmmStorageBinding<T>(_ id: String, _ kp: WritableKeyPath<SWMMStorage, T>, default fallback: T) -> Binding<T> {
        Binding(
            get: { state.swmmModel.storages.first(where: { $0.id == id })?[keyPath: kp] ?? fallback },
            set: { val in
                guard let idx = state.swmmModel.storages.firstIndex(where: { $0.id == id }) else { return }
                state.swmmModel.storages[idx][keyPath: kp] = val
                state.isDirty = true
            }
        )
    }

    private func swmmConduitBinding<T>(_ id: String, _ kp: WritableKeyPath<SWMMConduit, T>, default fallback: T) -> Binding<T> {
        Binding(
            get: { state.swmmModel.conduits.first(where: { $0.id == id })?[keyPath: kp] ?? fallback },
            set: { val in
                guard let idx = state.swmmModel.conduits.firstIndex(where: { $0.id == id }) else { return }
                state.swmmModel.conduits[idx][keyPath: kp] = val
                state.isDirty = true
            }
        )
    }

    private func swmmPumpBinding<T>(_ id: String, _ kp: WritableKeyPath<SWMMPump, T>, default fallback: T) -> Binding<T> {
        Binding(
            get: { state.swmmModel.pumps.first(where: { $0.id == id })?[keyPath: kp] ?? fallback },
            set: { val in
                guard let idx = state.swmmModel.pumps.firstIndex(where: { $0.id == id }) else { return }
                state.swmmModel.pumps[idx][keyPath: kp] = val
                state.isDirty = true
            }
        )
    }

    private func swmmOrificeBinding<T>(_ id: String, _ kp: WritableKeyPath<SWMMOrifice, T>, default fallback: T) -> Binding<T> {
        Binding(
            get: { state.swmmModel.orifices.first(where: { $0.id == id })?[keyPath: kp] ?? fallback },
            set: { val in
                guard let idx = state.swmmModel.orifices.firstIndex(where: { $0.id == id }) else { return }
                state.swmmModel.orifices[idx][keyPath: kp] = val
                state.isDirty = true
            }
        )
    }

    private func swmmWeirBinding<T>(_ id: String, _ kp: WritableKeyPath<SWMMWeir, T>, default fallback: T) -> Binding<T> {
        Binding(
            get: { state.swmmModel.weirs.first(where: { $0.id == id })?[keyPath: kp] ?? fallback },
            set: { val in
                guard let idx = state.swmmModel.weirs.firstIndex(where: { $0.id == id }) else { return }
                state.swmmModel.weirs[idx][keyPath: kp] = val
                state.isDirty = true
            }
        )
    }

    private func swmmSubcatchmentBinding<T>(_ id: String, _ kp: WritableKeyPath<SWMMSubcatchment, T>, default fallback: T) -> Binding<T> {
        Binding(
            get: { state.swmmModel.subcatchments.first(where: { $0.id == id })?[keyPath: kp] ?? fallback },
            set: { val in
                guard let idx = state.swmmModel.subcatchments.firstIndex(where: { $0.id == id }) else { return }
                state.swmmModel.subcatchments[idx][keyPath: kp] = val
                state.isDirty = true
            }
        )
    }
}

// MARK: - SWMM Analysis Options Sheet

struct SWMMAnalysisOptionsSheet: View {
    @ObservedObject var state: AppState
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Text("SWMM 5.2 Simulation Options").font(.headline)
                Spacer()
                Button("Run Analysis") {
                    dismiss()
                    state.runAnalysis(showPopup: true)
                }
                .buttonStyle(.borderedProminent)
                Button("Done") { dismiss() }
                    .keyboardShortcut(.cancelAction)
            }
            .padding()
            Divider()
            TabView {
                Form {
                    Picker("Flow Units", selection: $state.swmmModel.options.flowUnits) {
                        ForEach(SWMMFlowUnits.allCases) { u in Text("\(u.rawValue) (\(u.flowLabel))").tag(u) }
                    }
                    Picker("Routing Model", selection: $state.swmmModel.options.routingModel) {
                        ForEach(SWMMRoutingModel.allCases) { r in Text(r.displayName).tag(r) }
                    }
                    TextField("Minimum Conduit Slope (%)", value: $state.swmmModel.options.minSlope, format: .number)
                    TextField("Head Convergence Tolerance", value: $state.swmmModel.options.headTolerance, format: .number)
                }
                .formStyle(.grouped)
                .tabItem { Text("General") }

                Form {
                    TextField("Start Date (MM/DD/YYYY)", text: $state.swmmModel.options.startDate)
                    TextField("Start Time (HH:MM:SS)", text: $state.swmmModel.options.startTime)
                    TextField("End Date (MM/DD/YYYY)", text: $state.swmmModel.options.endDate)
                    TextField("End Time (HH:MM:SS)", text: $state.swmmModel.options.endTime)
                    TextField("Reporting Step (HH:MM:SS)", text: $state.swmmModel.options.reportStep)
                    TextField("Routing Step (HH:MM:SS)", text: $state.swmmModel.options.routingStep)
                }
                .formStyle(.grouped)
                .tabItem { Text("Dates & Steps") }

                VStack(alignment: .leading, spacing: 8) {
                    HStack {
                        Text("Configured Rain Gages (\(state.swmmModel.rainGages.count))").font(.subheadline).bold()
                        Spacer()
                        Button("Add Default Storm Gage") {
                            state.mutateSWMM { _ = $0.ensureDefaultRainGage() }
                        }
                        .controlSize(.small)
                    }
                    if state.swmmModel.rainGages.isEmpty {
                        Text("No rain gages defined yet. Add a default 10-year storm gage or draw a subcatchment to create one automatically.")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .padding(.top, 8)
                        Spacer()
                    } else {
                        List(state.swmmModel.rainGages) { rg in
                            HStack {
                                Text(rg.id).font(.system(size: 12, weight: .semibold, design: .monospaced))
                                Text(rg.format).font(.caption).foregroundStyle(.secondary)
                                Text(rg.interval).font(.caption.monospaced()).foregroundStyle(.secondary)
                                Spacer()
                                Text("Series: \(rg.seriesName)").font(.caption.monospaced()).foregroundStyle(.teal)
                            }
                        }
                    }
                }
                .padding(8)
                .tabItem { Text("Rain Gages") }
            }
            .padding()
        }
        .frame(width: 520, height: 420)
    }
}
