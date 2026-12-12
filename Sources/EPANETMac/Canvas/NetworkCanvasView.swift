import SwiftUI
import AppKit
import MapKit
import EPANETCore

struct NetworkCanvasView: View {
    @ObservedObject var state: AppState

    @State private var viewportSize: CGSize = CGSize(width: 900, height: 600)
    @State private var dragStartOffset: CGSize? = nil
    @State private var draggingNodeID: String? = nil
    @State private var draggingNodeIDs: Set<String> = []
    @State private var dragStartNodeCoords: [String: Point2D] = [:]
    @State private var dragStartPipeVertices: [String: [Point2D]] = [:]
    @State private var dragStartScale: Double = 1.0
    @State private var draggingVertex: (linkID: String, index: Int)? = nil
    @State private var hasRecordedDragUndo: Bool = false
    @State private var regionDragRect: CGRect? = nil
    @State private var hoverPoint: CGPoint? = nil
    @State private var hoveredInfo: String? = nil
    @State private var baseZoomBeforeMagnify: Double = 1.0

    // MapKit Geo Mode state
    @State private var mapPosition: MapCameraPosition = .automatic
    @State private var latestMapRegion: MKCoordinateRegion? = nil
    @State private var mapCameraTick: Int = 0
    @State private var showCRSPopover: Bool = false
    @State private var mapSearchQuery: String = ""
    @State private var isSearchingLocation: Bool = false

    var body: some View {
        GeometryReader { geo in
            ZStack {
                if state.mapUnderlayMode.usesAppleMapKit {
                    geoMapModeView(size: geo.size)
                } else {
                    schematicModeView(size: geo.size)
                }

                // Classic EPANET Floating Overlays (Legends, Time Clock, Overview Map, Hover Tooltip)
                overlaysLayer(size: geo.size)
            }
            .clipped()
            .onAppear {
                viewportSize = geo.size
                baseZoomBeforeMagnify = state.zoomScale
                registerSnapshotCapture(size: geo.size)
                fitGeoMapToNetwork()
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
                fitGeoMapToNetwork()
            }
            .onChange(of: state.mapZoomRequest.token) { _, _ in
                guard state.mapUnderlayMode.usesAppleMapKit, let reg = latestMapRegion else { return }
                let f = state.mapZoomRequest.factor
                mapPosition = .region(MKCoordinateRegion(
                    center: reg.center,
                    span: MKCoordinateSpan(
                        latitudeDelta: max(0.0002, min(120, reg.span.latitudeDelta / f)),
                        longitudeDelta: max(0.0002, min(180, reg.span.longitudeDelta / f))
                    )
                ))
            }
            .onChange(of: state.mapUnderlayMode) { _, mode in
                if mode.usesAppleMapKit { fitGeoMapToNetwork() }
            }
            .onChange(of: state.projectCRS) { _, _ in
                if state.mapUnderlayMode.usesAppleMapKit { fitGeoMapToNetwork() }
            }
            .onChange(of: state.model) { _, _ in
                if state.mapUnderlayMode.usesAppleMapKit {
                    DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) {
                        mapCameraTick &+= 1
                    }
                }
            }
            .onChange(of: state.centerOnWorldPoint) { _, pt in
                guard let pt else { return }
                if state.mapUnderlayMode.usesAppleMapKit {
                    let geoPt = CoordinateTransform(crs: state.projectCRS).toWGS84(pt)
                    mapPosition = .region(MKCoordinateRegion(
                        center: CLLocationCoordinate2D(latitude: geoPt.latitude, longitude: geoPt.longitude),
                        span: MKCoordinateSpan(latitudeDelta: 0.008, longitudeDelta: 0.008)
                    ))
                } else {
                    let screenPt = worldToScreen(pt, size: viewportSize)
                    state.panOffset.width += (viewportSize.width / 2 - screenPt.x)
                    state.panOffset.height += (viewportSize.height / 2 - screenPt.y)
                }
                state.centerOnWorldPoint = nil
            }
        }
    }

    // MARK: - Mode 1: Schematic CAD Mode (60 FPS CoreGraphics + Scroll Zoom + Full Editing)

    private func schematicModeView(size: CGSize) -> some View {
        let isOSM = state.mapUnderlayMode == .openStreetMap
        return ZStack {
            (isOSM
                ? Color(red: 0.95, green: 0.96, blue: 0.94)
                : (state.mapOptions.darkCanvasBackground ? Color(red: 0.09, green: 0.11, blue: 0.14) : Color.white))

            if isOSM {
                OSMTileBackdropView(
                    crs: state.projectCRS,
                    bounds: state.model.computedBounds,
                    zoomScale: state.zoomScale,
                    panOffset: state.panOffset,
                    viewportSize: size
                )
            } else if state.showBackdropImage, let img = state.backdropImage {
                backdropImageLayer(img: img, size: size)
            }

            networkCanvas(size: size, geoProjector: nil, renderTick: 0)
                .contentShape(Rectangle())
                .gesture(primaryDragGesture(size: size))
                .simultaneousGesture(magnificationGesture)
                .onTapGesture { location in
                    handleSingleTap(at: location, size: size)
                }
                .onContinuousHover { phase in
                    switch phase {
                    case .active(let pt):
                        hoverPoint = pt
                        state.cursorWorldCoord = screenToWorld(pt, size: size)
                        hoveredInfo = computeHoverTooltip(at: pt, size: size, geoProjector: nil)
                    case .ended:
                        hoverPoint = nil
                        hoveredInfo = nil
                    }
                }
                .overlay(
                    ScrollWheelCatcher { deltaY, cursorLoc in
                        handleScrollZoom(deltaY: deltaY, cursorInView: cursorLoc, size: size)
                    }
                    .allowsHitTesting(false)
                )
                .contextMenu { canvasContextMenu }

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
                        HStack(spacing: 4) {
                            Image(systemName: "magnifyingglass").foregroundStyle(.secondary).font(.caption)
                            TextField("Jump to city or address...", text: $mapSearchQuery)
                                .textFieldStyle(.plain)
                                .font(.system(size: 11))
                                .frame(width: 155)
                                .onSubmit { searchMapLocation() }
                            if isSearchingLocation {
                                ProgressView().controlSize(.mini)
                            }
                        }
                        .padding(.horizontal, 7)
                        .padding(.vertical, 3)
                        .background(Color.primary.opacity(0.06), in: Capsule())

                        Divider().frame(height: 14)

                        Image(systemName: "map.fill").foregroundStyle(.green)
                        Text(state.projectCRS.displayName)
                            .font(.system(size: 11, weight: .medium))
                            .lineLimit(1)
                        Button("CRS...") { showCRSPopover.toggle() }
                            .controlSize(.mini)
                            .popover(isPresented: $showCRSPopover) {
                                QuickCRSPopover(state: state)
                            }
                        Button("Fit") { state.requestFullExtent() }
                            .controlSize(.mini)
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

    // MARK: - Mode 2: Native Apple MapKit Mode (MapPolyline + Annotation — 120 FPS & Zero Metal Occlusion)

    private struct GeoPipeRenderItem: Identifiable {
        let id: String
        let coordinates: [CLLocationCoordinate2D]
        let color: Color
        let width: CGFloat
        let isClosed: Bool
        let isSelected: Bool
        let isQueryHit: Bool
        let isTraced: Bool
        let midpoint: CLLocationCoordinate2D?
        let labelText: String?
    }

    private struct GeoSpecialLinkRenderItem: Identifiable {
        let id: String
        let isPump: Bool
        let coordinates: [CLLocationCoordinate2D]
        let midpoint: CLLocationCoordinate2D
        let isSelected: Bool
        let isTraced: Bool
    }

    private struct GeoNodeRenderItem: Identifiable {
        let id: String
        let kind: ElementKind
        let coordinate: CLLocationCoordinate2D
        let color: Color
        let isSelected: Bool
        let isQueryHit: Bool
        let isTraced: Bool
        let labelText: String?
        let tankFillRatio: Double
    }

    private struct GeoMapLabelRenderItem: Identifiable {
        let id: UUID
        let coordinate: CLLocationCoordinate2D
        let text: String
        let isSelected: Bool
    }

    private func computedNetworkRegion() -> MKCoordinateRegion {
        let tf = CoordinateTransform(crs: state.projectCRS)
        if state.model.allNodeIDs.isEmpty {
            let center: CLLocationCoordinate2D
            if case .localAnchor(_, _, let lat, let lon, _, _) = state.projectCRS {
                center = CLLocationCoordinate2D(latitude: lat, longitude: lon)
            } else {
                center = CLLocationCoordinate2D(latitude: 39.9208, longitude: 32.8541)
            }
            return MKCoordinateRegion(
                center: center,
                span: MKCoordinateSpan(latitudeDelta: 0.04, longitudeDelta: 0.04)
            )
        }
        let b = state.model.computedBounds
        let sw = tf.toWGS84(Point2D(x: b.minX, y: b.minY))
        let ne = tf.toWGS84(Point2D(x: b.maxX, y: b.maxY))
        let centerLat = max(-85, min(85, (sw.latitude + ne.latitude) / 2))
        let centerLon = max(-180, min(180, (sw.longitude + ne.longitude) / 2))
        let latSpan = max(0.002, min(80, abs(ne.latitude - sw.latitude) * 1.4))
        let lonSpan = max(0.002, min(160, abs(ne.longitude - sw.longitude) * 1.4))
        return MKCoordinateRegion(
            center: CLLocationCoordinate2D(latitude: centerLat, longitude: centerLon),
            span: MKCoordinateSpan(latitudeDelta: latSpan, longitudeDelta: lonSpan)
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

    private func buildGeoRenderData(transform: CoordinateTransform) -> (
        pipes: [GeoPipeRenderItem],
        specialLinks: [GeoSpecialLinkRenderItem],
        nodes: [GeoNodeRenderItem],
        labels: [GeoMapLabelRenderItem],
        pendingCoords: [CLLocationCoordinate2D]
    ) {
        let model = state.model
        let opts = state.mapOptions
        let coords = model.nodeCoordinatesMap()
        let nodeRange = state.currentNodeRange()
        let linkRange = state.currentLinkRange()
        let queryMatch = state.queryMatchingIDs()
        let nodeParam = state.nodeMapParameter
        let linkParam = state.linkMapParameter
        let selectedElement = state.selectedElement
        let regionNodes = state.regionSelectedNodes
        let regionLinks = state.regionSelectedLinks
        let traceNodes = state.activeTrace?.nodeIDs ?? []
        let traceLinks = state.activeTrace?.linkIDs ?? []
        let results = state.results
        let currentPeriod = state.currentPeriod
        let dark = opts.darkCanvasBackground || state.mapUnderlayMode == .satellite || state.mapUnderlayMode == .hybrid
        let defaultLinkColor = dark ? Color(red: 0.35, green: 0.85, blue: 1.0) : Color(red: 0.12, green: 0.36, blue: 0.78)
        let defaultNodeColor = dark ? Color(red: 0.30, green: 0.72, blue: 1.0) : Color(red: 0.15, green: 0.42, blue: 0.75)

        func toCL(_ pt: Point2D) -> CLLocationCoordinate2D? {
            let g = transform.toWGS84(pt)
            guard g.latitude.isFinite, g.longitude.isFinite, abs(g.latitude) <= 85.0, abs(g.longitude) <= 180.0 else { return nil }
            return CLLocationCoordinate2D(latitude: g.latitude, longitude: g.longitude)
        }

        var clNodes: [String: CLLocationCoordinate2D] = [:]
        clNodes.reserveCapacity(coords.count)
        for (id, pt) in coords {
            if let c = toCL(pt) { clNodes[id] = c }
        }

        var pipeItems: [GeoPipeRenderItem] = []
        pipeItems.reserveCapacity(model.pipes.count)
        for pipe in model.pipes {
            guard let c1 = clNodes[pipe.startNode], let c2 = clNodes[pipe.endNode] else { continue }
            let verts = pipe.vertices.compactMap(toCL)
            let pts = [c1] + verts + [c2]
            let isSelected = (selectedElement == ElementSelection(kind: .pipe, id: pipe.id)) || regionLinks.contains(pipe.id)
            let isQueryHit = queryMatch.links.contains(pipe.id)
            let isTraced = traceLinks.contains(pipe.id)
            let isClosed = (pipe.initialStatus == .closed) || (results?.linkStatus[safe: currentPeriod]?[safe: results?.linkIndex[pipe.id] ?? -1] == 0)

            let color: Color = {
                if isClosed { return .gray }
                if linkParam == .none { return defaultLinkColor }
                guard let v = state.currentLinkValue(id: pipe.id), v.isFinite else { return defaultLinkColor }
                let av = linkParam == .flow ? abs(v) : v
                let rgb = RGBColor.colorForValue(av, min: linkRange.min, max: linkRange.max)
                return Color(red: Double(rgb.r) / 255, green: Double(rgb.g) / 255, blue: Double(rgb.b) / 255)
            }()

            var labelText: String? = nil
            var midpoint: CLLocationCoordinate2D? = nil
            if opts.showLinkIDs || opts.showLinkValues {
                var parts: [String] = []
                if opts.showLinkIDs { parts.append(pipe.id) }
                if opts.showLinkValues, let v = state.currentLinkValue(id: pipe.id) {
                    parts.append(String(format: "%.2f", v))
                }
                if !parts.isEmpty {
                    labelText = parts.joined(separator: " ")
                    let midIdx = max(0, (pts.count - 1) / 2)
                    let a = pts[midIdx]
                    let b = pts[min(midIdx + 1, pts.count - 1)]
                    midpoint = CLLocationCoordinate2D(latitude: (a.latitude + b.latitude) * 0.5, longitude: (a.longitude + b.longitude) * 0.5)
                }
            }

            pipeItems.append(GeoPipeRenderItem(
                id: pipe.id,
                coordinates: pts,
                color: color,
                width: CGFloat(opts.linkWidth) + 1.2 + (isSelected ? 1.8 : 0),
                isClosed: isClosed,
                isSelected: isSelected,
                isQueryHit: isQueryHit,
                isTraced: isTraced,
                midpoint: midpoint,
                labelText: labelText
            ))
        }

        var specialItems: [GeoSpecialLinkRenderItem] = []
        for pump in model.pumps {
            guard let c1 = clNodes[pump.startNode], let c2 = clNodes[pump.endNode] else { continue }
            let mid = CLLocationCoordinate2D(latitude: (c1.latitude + c2.latitude) * 0.5, longitude: (c1.longitude + c2.longitude) * 0.5)
            specialItems.append(GeoSpecialLinkRenderItem(
                id: "pump_\(pump.id)",
                isPump: true,
                coordinates: [c1, c2],
                midpoint: mid,
                isSelected: selectedElement == ElementSelection(kind: .pump, id: pump.id),
                isTraced: traceLinks.contains(pump.id)
            ))
        }
        for valve in model.valves {
            guard let c1 = clNodes[valve.startNode], let c2 = clNodes[valve.endNode] else { continue }
            let mid = CLLocationCoordinate2D(latitude: (c1.latitude + c2.latitude) * 0.5, longitude: (c1.longitude + c2.longitude) * 0.5)
            specialItems.append(GeoSpecialLinkRenderItem(
                id: "valve_\(valve.id)",
                isPump: false,
                coordinates: [c1, c2],
                midpoint: mid,
                isSelected: selectedElement == ElementSelection(kind: .valve, id: valve.id),
                isTraced: traceLinks.contains(valve.id)
            ))
        }

        var nodeItems: [GeoNodeRenderItem] = []
        nodeItems.reserveCapacity(model.junctions.count + model.reservoirs.count + model.tanks.count)
        for j in model.junctions {
            guard let c = clNodes[j.id] else { continue }
            let col: Color = {
                if nodeParam == .none { return defaultNodeColor }
                guard let v = state.currentNodeValue(id: j.id), v.isFinite else { return defaultNodeColor }
                let rgb = RGBColor.colorForValue(v, min: nodeRange.min, max: nodeRange.max)
                return Color(red: Double(rgb.r) / 255, green: Double(rgb.g) / 255, blue: Double(rgb.b) / 255)
            }()
            var lbl: String? = nil
            if opts.showNodeIDs || opts.showNodeValues {
                var parts: [String] = []
                if opts.showNodeIDs { parts.append(j.id) }
                if opts.showNodeValues, let v = state.currentNodeValue(id: j.id) { parts.append(String(format: "%.1f", v)) }
                if !parts.isEmpty { lbl = parts.joined(separator: ":") }
            }
            nodeItems.append(GeoNodeRenderItem(
                id: j.id,
                kind: .junction,
                coordinate: c,
                color: col,
                isSelected: (selectedElement == ElementSelection(kind: .junction, id: j.id)) || regionNodes.contains(j.id),
                isQueryHit: queryMatch.nodes.contains(j.id),
                isTraced: traceNodes.contains(j.id),
                labelText: lbl,
                tankFillRatio: 0
            ))
        }
        for r in model.reservoirs {
            guard let c = clNodes[r.id] else { continue }
            nodeItems.append(GeoNodeRenderItem(
                id: r.id,
                kind: .reservoir,
                coordinate: c,
                color: Color(red: 0.08, green: 0.56, blue: 0.90),
                isSelected: (selectedElement == ElementSelection(kind: .reservoir, id: r.id)) || regionNodes.contains(r.id),
                isQueryHit: queryMatch.nodes.contains(r.id),
                isTraced: traceNodes.contains(r.id),
                labelText: opts.showNodeIDs ? r.id : nil,
                tankFillRatio: 1.0
            ))
        }
        for t in model.tanks {
            guard let c = clNodes[t.id] else { continue }
            var fillRatio = (t.maxLevel > t.minLevel) ? (t.initLevel - t.minLevel) / (t.maxLevel - t.minLevel) : 0.5
            if let res = results, res.succeeded,
               let p = res.nodeValue(id: t.id, parameter: .pressure, period: currentPeriod, model: model),
               t.maxLevel > t.minLevel {
                fillRatio = (p - t.minLevel) / (t.maxLevel - t.minLevel)
            }
            nodeItems.append(GeoNodeRenderItem(
                id: t.id,
                kind: .tank,
                coordinate: c,
                color: .teal,
                isSelected: (selectedElement == ElementSelection(kind: .tank, id: t.id)) || regionNodes.contains(t.id),
                isQueryHit: queryMatch.nodes.contains(t.id),
                isTraced: traceNodes.contains(t.id),
                labelText: opts.showNodeIDs ? t.id : nil,
                tankFillRatio: max(0.05, min(1.0, fillRatio))
            ))
        }

        var labelItems: [GeoMapLabelRenderItem] = []
        if opts.showMapLabels {
            for lbl in model.labels {
                if let c = toCL(Point2D(x: lbl.x, y: lbl.y)) {
                    labelItems.append(GeoMapLabelRenderItem(
                        id: lbl.id,
                        coordinate: c,
                        text: lbl.text,
                        isSelected: selectedElement == ElementSelection(kind: .label, id: lbl.id.uuidString)
                    ))
                }
            }
        }

        var pendingCoords: [CLLocationCoordinate2D] = []
        if let startID = state.pendingLinkStartNode, let startCL = clNodes[startID] {
            pendingCoords.append(startCL)
            pendingCoords.append(contentsOf: state.pendingLinkVertices.compactMap(toCL))
        }

        return (pipeItems, specialItems, nodeItems, labelItems, pendingCoords)
    }

    private func geoMapModeView(size: CGSize) -> some View {
        let style: MapStyle = {
            switch state.mapUnderlayMode {
            case .standard: return .standard
            case .hybrid: return .hybrid
            case .satellite: return .imagery
            case .none, .openStreetMap: return .standard
            }
        }()
        let transform = CoordinateTransform(crs: state.projectCRS)
        let fallbackRegion = latestMapRegion ?? computedNetworkRegion()
        let renderData = buildGeoRenderData(transform: transform)
        let opts = state.mapOptions
        let nodeD = max(8.0, CGFloat(opts.nodeSize) * 2.0)

        return MapReader { mapProxy in
            let projector: (Point2D) -> CGPoint? = { worldPt in
                let g = transform.toWGS84(worldPt)
                guard g.latitude.isFinite, g.longitude.isFinite, abs(g.latitude) <= 89.9, abs(g.longitude) <= 180 else {
                    return nil
                }
                if let p = mapProxy.convert(CLLocationCoordinate2D(latitude: g.latitude, longitude: g.longitude), to: .local),
                   p.x.isFinite, p.y.isFinite {
                    return p
                }
                return Self.webMercatorProject(g, region: fallbackRegion, size: size)
            }

            ZStack {
                Map(position: $mapPosition, interactionModes: .all) {
                    // 1. Highlight halos for traced / selected / query-matched pipes
                    ForEach(renderData.pipes.filter { $0.isTraced || $0.isSelected || $0.isQueryHit }) { p in
                        MapPolyline(coordinates: p.coordinates)
                            .stroke(
                                p.isTraced ? Color.cyan.opacity(0.75) : (p.isQueryHit ? Color.purple.opacity(0.6) : Color.accentColor.opacity(0.6)),
                                style: StrokeStyle(lineWidth: p.width + 6, lineCap: .round, lineJoin: .round)
                            )
                    }

                    // 2. Pressurized Water Mains (native MapKit polylines — 100% visible over Metal map!)
                    ForEach(renderData.pipes) { p in
                        MapPolyline(coordinates: p.coordinates)
                            .stroke(
                                p.color,
                                style: StrokeStyle(lineWidth: p.width, lineCap: .round, lineJoin: .round, dash: p.isClosed ? [6, 5] : [])
                            )
                    }

                    // 3. Optional Pipe Labels
                    if opts.showLinkIDs || opts.showLinkValues {
                        ForEach(renderData.pipes.filter { $0.labelText != nil && $0.midpoint != nil }) { p in
                            if let mid = p.midpoint, let txt = p.labelText {
                                Annotation("", coordinate: mid, anchor: .center) {
                                    Text(txt)
                                        .font(.system(size: max(8, opts.fontSize - 1.5), weight: .semibold, design: .monospaced))
                                        .foregroundStyle(.white)
                                        .padding(.horizontal, 3)
                                        .padding(.vertical, 1)
                                        .background(Color.black.opacity(0.6), in: RoundedRectangle(cornerRadius: 3))
                                        .allowsHitTesting(false)
                                }
                                .annotationTitles(.hidden)
                            }
                        }
                    }

                    // 4. Pumps & Control Valves
                    ForEach(renderData.specialLinks) { link in
                        MapPolyline(coordinates: link.coordinates)
                            .stroke(link.isPump ? Color.orange : Color.purple, lineWidth: CGFloat(opts.linkWidth) + 1.5)
                        Annotation("", coordinate: link.midpoint, anchor: .center) {
                            ZStack {
                                Circle()
                                    .fill(link.isPump ? Color.orange : Color.purple)
                                    .frame(width: 15, height: 15)
                                    .overlay(Circle().stroke(Color.white, lineWidth: 1.3))
                                Text(link.isPump ? "P" : "V")
                                    .font(.system(size: 8.5, weight: .bold))
                                    .foregroundStyle(.white)
                            }
                            .allowsHitTesting(false)
                        }
                        .annotationTitles(.hidden)
                    }

                    // 5. Pending Pipe Draft Preview
                    if renderData.pendingCoords.count >= 2 {
                        MapPolyline(coordinates: renderData.pendingCoords)
                            .stroke(Color.orange, style: StrokeStyle(lineWidth: 2.5, dash: [5, 4]))
                    }

                    // 6. Junctions, Reservoirs & Tanks (native MapKit Annotations)
                    ForEach(renderData.nodes) { node in
                        Annotation("", coordinate: node.coordinate, anchor: .center) {
                            VStack(spacing: 1) {
                                ZStack {
                                    if node.isTraced {
                                        Circle()
                                            .stroke(Color.cyan, lineWidth: 2.5)
                                            .frame(width: nodeD + 10, height: nodeD + 10)
                                    }
                                    if node.isSelected || node.isQueryHit {
                                        Circle()
                                            .stroke(node.isQueryHit ? Color.purple : Color.accentColor, lineWidth: 2.2)
                                            .frame(width: nodeD + 7, height: nodeD + 7)
                                    }
                                    if node.kind == .reservoir {
                                        RoundedRectangle(cornerRadius: 2)
                                            .fill(node.color)
                                            .frame(width: nodeD + 6, height: nodeD + 2)
                                            .overlay(RoundedRectangle(cornerRadius: 2).stroke(Color.white, lineWidth: 1.4))
                                    } else if node.kind == .tank {
                                        RoundedRectangle(cornerRadius: 3)
                                            .fill(Color.teal)
                                            .frame(width: nodeD + 5, height: nodeD + 7)
                                            .overlay(RoundedRectangle(cornerRadius: 3).stroke(Color.white, lineWidth: 1.4))
                                    } else {
                                        Circle()
                                            .fill(node.color)
                                            .frame(width: nodeD, height: nodeD)
                                            .overlay(Circle().stroke(Color.white.opacity(0.95), lineWidth: opts.nodeBorder ? 1.2 : 0))
                                    }
                                }
                                if let lbl = node.labelText {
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

                    // 7. Map Labels
                    ForEach(renderData.labels) { lbl in
                        Annotation("", coordinate: lbl.coordinate, anchor: .center) {
                            Text(lbl.text)
                                .font(.system(size: opts.fontSize + 1, weight: .semibold))
                                .foregroundStyle(lbl.isSelected ? Color.accentColor : Color.white)
                                .padding(.horizontal, 4)
                                .padding(.vertical, 1)
                                .background(Color.black.opacity(0.55), in: RoundedRectangle(cornerRadius: 3))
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
                        if let geoCoord = mapProxy.convert(pt, from: .local) {
                            let w = transform.fromWGS84(GeoCoordinate(latitude: geoCoord.latitude, longitude: geoCoord.longitude))
                            state.cursorWorldCoord = w
                        } else {
                            let g = Self.webMercatorUnproject(pt, region: fallbackRegion, size: size)
                            state.cursorWorldCoord = transform.fromWGS84(g)
                        }
                        hoveredInfo = computeHoverTooltip(at: pt, size: size, geoProjector: projector)
                    case .ended:
                        hoverPoint = nil
                        hoveredInfo = nil
                    }
                }
                .simultaneousGesture(
                    SpatialTapGesture().onEnded { value in
                        handleGeoMapTap(at: value.location, size: size, mapProxy: mapProxy, fallbackRegion: fallbackRegion, projector: projector, transform: transform)
                    }
                )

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
                                        selectElementsInRect(rect, size: size, geoProjector: projector)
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

                // Floating MapKit Control Pill (Location Search + CRS Picker + Fit)
                VStack {
                    Spacer()
                    HStack(spacing: 8) {
                        HStack(spacing: 4) {
                            Image(systemName: "magnifyingglass").foregroundStyle(.secondary).font(.caption)
                            TextField("Jump to city or address...", text: $mapSearchQuery)
                                .textFieldStyle(.plain)
                                .font(.system(size: 11))
                                .frame(width: 155)
                                .onSubmit { searchMapLocation() }
                            if isSearchingLocation {
                                ProgressView().controlSize(.mini)
                            }
                        }
                        .padding(.horizontal, 7)
                        .padding(.vertical, 3)
                        .background(Color.primary.opacity(0.06), in: Capsule())

                        Divider().frame(height: 14)

                        Image(systemName: "globe.europe.africa.fill").foregroundStyle(.blue)
                        Text(state.projectCRS.displayName)
                            .font(.system(size: 11, weight: .medium))
                            .lineLimit(1)
                        Button("CRS...") { showCRSPopover.toggle() }
                            .controlSize(.mini)
                            .popover(isPresented: $showCRSPopover) {
                                QuickCRSPopover(state: state)
                            }
                        Button("Fit") { fitGeoMapToNetwork() }
                            .controlSize(.mini)
                    }
                    .padding(.horizontal, 10)
                    .padding(.vertical, 5)
                    .background(.ultraThinMaterial, in: Capsule())
                    .overlay(Capsule().stroke(Color.primary.opacity(0.18)))
                    .padding(.bottom, 12)
                }
            }
            .onAppear {
                fitGeoMapToNetwork()
            }
        }
    }

    private func fitGeoMapToNetwork() {
        let targetRegion = computedNetworkRegion()
        latestMapRegion = targetRegion
        mapPosition = .region(targetRegion)
        mapCameraTick &+= 1
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.15) {
            self.mapCameraTick &+= 1
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.45) {
            self.mapCameraTick &+= 1
        }
    }

    private func searchMapLocation() {
        let q = mapSearchQuery.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !q.isEmpty else { return }
        isSearchingLocation = true
        let req = MKLocalSearch.Request()
        req.naturalLanguageQuery = q
        MKLocalSearch(request: req).start { response, _ in
            Task { @MainActor in
                self.isSearchingLocation = false
                if let item = response?.mapItems.first {
                    let c = item.placemark.coordinate
                    let geo = GeoCoordinate(latitude: c.latitude, longitude: c.longitude)
                    // If network is empty and CRS was generic WGS84/local, auto-set matching UTM zone for true-meter CAD
                    if self.state.model.allNodeIDs.isEmpty {
                        self.state.projectCRS = KMLImporter.suggestedUTM(for: geo)
                    }
                    if self.state.mapUnderlayMode == .openStreetMap {
                        let world = CoordinateTransform(crs: self.state.projectCRS).fromWGS84(geo)
                        self.state.centerOnWorldPoint = world
                    } else {
                        self.mapPosition = .region(MKCoordinateRegion(
                            center: c,
                            span: MKCoordinateSpan(latitudeDelta: 0.015, longitudeDelta: 0.015)
                        ))
                    }
                }
            }
        }
    }

    private func handleGeoMapTap(
        at location: CGPoint,
        size: CGSize,
        mapProxy: MapProxy,
        fallbackRegion: MKCoordinateRegion,
        projector: @escaping (Point2D) -> CGPoint?,
        transform: CoordinateTransform
    ) {
        let geo: GeoCoordinate
        if let clCoord = mapProxy.convert(location, from: .local) {
            geo = GeoCoordinate(latitude: clCoord.latitude, longitude: clCoord.longitude)
        } else {
            geo = Self.webMercatorUnproject(location, region: fallbackRegion, size: size)
        }
        let worldPt = transform.fromWGS84(geo)

        switch state.activeTool {
        case .selectObject, .selectVertex, .pan:
            if let hit = hitTestAny(at: location, size: size, geoProjector: projector) {
                state.selectedElement = hit
                state.regionSelectedNodes.removeAll()
                state.regionSelectedLinks.removeAll()
            } else {
                state.selectedElement = nil
            }

        case .addJunction:
            let id = state.model.nextID(for: .junction)
            let d = state.model.defaults
            let j = Junction(id: id, x: worldPt.x, y: worldPt.y, elevation: d.nodeElevation, baseDemand: 0)
            state.mutateModel { $0.junctions.append(j) }
            state.selectedElement = ElementSelection(kind: .junction, id: id)
            state.fetchElevationForNode(kind: .junction, id: id, geo: geo)

        case .addReservoir:
            let id = state.model.nextID(for: .reservoir)
            let r = Reservoir(id: id, x: worldPt.x, y: worldPt.y, totalHead: state.model.defaults.nodeElevation + 50)
            state.mutateModel { $0.reservoirs.append(r) }
            state.selectedElement = ElementSelection(kind: .reservoir, id: id)
            state.fetchElevationForNode(kind: .reservoir, id: id, geo: geo)

        case .addTank:
            let id = state.model.nextID(for: .tank)
            let d = state.model.defaults
            let t = Tank(id: id, x: worldPt.x, y: worldPt.y, elevation: d.nodeElevation, initLevel: d.tankHeight * 0.5, minLevel: 0, maxLevel: d.tankHeight, diameter: d.tankDiameter)
            state.mutateModel { $0.tanks.append(t) }
            state.selectedElement = ElementSelection(kind: .tank, id: id)
            state.fetchElevationForNode(kind: .tank, id: id, geo: geo)

        case .addPipe, .addPump, .addValve:
            if let hitNode = hitTestNode(at: location, size: size, geoProjector: projector) {
                if let startID = state.pendingLinkStartNode {
                    guard startID != hitNode.id else { return }
                    createLink(from: startID, to: hitNode.id, vertices: state.pendingLinkVertices, forceGeodesicLength: true)
                    state.pendingLinkStartNode = nil
                    state.pendingLinkVertices.removeAll()
                } else {
                    state.pendingLinkStartNode = hitNode.id
                    state.pendingLinkVertices.removeAll()
                }
            } else if state.pendingLinkStartNode != nil && state.activeTool == .addPipe {
                state.pendingLinkVertices.append(worldPt)
            }

        case .addLabel:
            let lbl = MapLabel(x: worldPt.x, y: worldPt.y, text: "Label \(state.model.labels.count + 1)")
            state.mutateModel { $0.labels.append(lbl) }
            state.selectedElement = ElementSelection(kind: .label, id: lbl.id.uuidString)

        default:
            break
        }
    }

    @ViewBuilder
    private var canvasContextMenu: some View {
        if state.selectedElement != nil {
            Button("Graph Time Series...") { state.activeSheet = .graphDialog }
            Button("Table Time Series...") { state.activeSheet = .tableDialog }
            Divider()
            Menu("Trace Network") {
                Button("Trace Upstream") { state.runTrace(direction: .upstream) }
                Button("Trace Downstream") { state.runTrace(direction: .downstream) }
                Button("Trace Connected Zone") { state.runTrace(direction: .connected) }
                if state.activeTrace != nil {
                    Divider()
                    Button("Clear Trace") { state.clearTrace() }
                }
            }
            if state.selectedLinkID != nil {
                Button("Reverse Link Direction") { state.reverseSelectedLink() }
            }
            Divider()
            Button("Delete Selected", role: .destructive) { state.deleteSelected() }
            Divider()
        }
        Button("Network Review & Checks...") {
            _ = state.runNetworkReview()
            state.activeSheet = .networkReview
        }
        Button("Full Extent (⌘0)") { state.requestFullExtent() }
        Button("Run Analysis (⌘R)") { state.runAnalysis(showPopup: true) }
        Button("Map Display Options...") { state.activeSheet = .mapDisplayOptions }
        Divider()
        Button("Export AutoCAD DXF (.dxf)...") { state.activeSheet = .dxfExport }
        Button("Export KML / KMZ (Google Earth)...") { state.activeSheet = .kmlExport }
    }

    // MARK: - Backdrop Image Layer

    private func backdropImageLayer(img: NSImage, size: CGSize) -> some View {
        let b = state.model.backdrop.dimensions ?? state.model.computedBounds
        let pTL = worldToScreen(Point2D(x: b.minX, y: b.maxY), size: size)
        let pBR = worldToScreen(Point2D(x: b.maxX, y: b.minY), size: size)
        let w = max(10, abs(pBR.x - pTL.x))
        let h = max(10, abs(pBR.y - pTL.y))
        return Image(nsImage: img)
            .resizable()
            .frame(width: w, height: h)
            .position(x: (pTL.x + pBR.x) / 2, y: (pTL.y + pBR.y) / 2)
            .opacity(0.65)
            .allowsHitTesting(false)
    }

    // MARK: - Coordinate Mapping (World Y-Up <-> Screen Y-Down)

    private func baseScaleAndOrigin(size: CGSize) -> (scale: Double, originX: Double, originY: Double) {
        let b = state.model.computedBounds
        let pad: Double = 56
        let usableW = max(40, Double(size.width) - 2 * pad)
        let usableH = max(40, Double(size.height) - 2 * pad)
        let bw = max(1e-6, b.width)
        let bh = max(1e-6, b.height)
        let fitScale = min(usableW / bw, usableH / bh)
        let s = fitScale * state.zoomScale
        let cx = (b.minX + b.maxX) / 2
        let cy = (b.minY + b.maxY) / 2
        let ox = Double(size.width) / 2.0 + Double(state.panOffset.width) - cx * s
        let oy = Double(size.height) / 2.0 + Double(state.panOffset.height) + cy * s
        return (s, ox, oy)
    }

    private func worldToScreen(_ pt: Point2D, size: CGSize) -> CGPoint {
        let (s, ox, oy) = baseScaleAndOrigin(size: size)
        return CGPoint(x: ox + pt.x * s, y: oy - pt.y * s)
    }

    private func screenToWorld(_ pt: CGPoint, size: CGSize) -> Point2D {
        let (s, ox, oy) = baseScaleAndOrigin(size: size)
        return Point2D(x: (Double(pt.x) - ox) / s, y: (oy - Double(pt.y)) / s)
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

    // MARK: - Vector Canvas Rendering (Works in Both Schematic & MapKit Geo Mode!)

    private func networkCanvas(size: CGSize, geoProjector: ((Point2D) -> CGPoint?)?, renderTick: Int) -> some View {
        let _ = renderTick
        let model = state.model
        let opts = state.mapOptions
        let nodeRange = state.currentNodeRange()
        let linkRange = state.currentLinkRange()
        let queryMatch = state.queryMatchingIDs()
        let coords = model.nodeCoordinatesMap()
        let dark = state.mapUnderlayMode == .openStreetMap ? false : (opts.darkCanvasBackground || state.mapUnderlayMode == .satellite || state.mapUnderlayMode == .hybrid)
        let nodeParam = state.nodeMapParameter
        let linkParam = state.linkMapParameter
        let selectedElement = state.selectedElement
        let regionNodes = state.regionSelectedNodes
        let regionLinks = state.regionSelectedLinks
        let traceNodes = state.activeTrace?.nodeIDs ?? []
        let traceLinks = state.activeTrace?.linkIDs ?? []
        let results = state.results
        let currentPeriod = state.currentPeriod
        let activeTool = state.activeTool
        let pendingStart = state.pendingLinkStartNode
        let pendingVerts = state.pendingLinkVertices
        let currentHover = hoverPoint
        let zoom = state.zoomScale
        let pan = state.panOffset
        let bounds = model.computedBounds

        var nodeValues: [String: Double] = [:]
        if nodeParam != .none {
            for id in model.allNodeIDs {
                if let v = state.currentNodeValue(id: id) { nodeValues[id] = v }
            }
        }
        var linkValues: [String: Double] = [:]
        if linkParam != .none {
            for id in model.allLinkIDs {
                if let v = state.currentLinkValue(id: id) { linkValues[id] = v }
            }
        }

        // Pre-project points when in MapKit mode (since MapProxy is main-actor)
        var projectedNodes: [String: CGPoint] = [:]
        var projectedPipeVerts: [String: [CGPoint]] = [:]
        var projectedLabels: [UUID: CGPoint] = [:]
        if let geoProjector {
            for (id, pt) in coords {
                if let sp = geoProjector(pt) { projectedNodes[id] = sp }
            }
            for pipe in model.pipes where !pipe.vertices.isEmpty {
                projectedPipeVerts[pipe.id] = pipe.vertices.compactMap { geoProjector($0) }
            }
            for lbl in model.labels {
                if let sp = geoProjector(Point2D(x: lbl.x, y: lbl.y)) { projectedLabels[lbl.id] = sp }
            }
        }
        let isGeoMode = (geoProjector != nil)

        return Canvas { ctx, canvasSize in
            let pad: Double = 56
            let usableW = max(40, Double(canvasSize.width) - 2 * pad)
            let usableH = max(40, Double(canvasSize.height) - 2 * pad)
            let fitScale = min(usableW / max(1e-6, bounds.width), usableH / max(1e-6, bounds.height))
            let s = fitScale * zoom
            let cx = (bounds.minX + bounds.maxX) / 2
            let cy = (bounds.minY + bounds.maxY) / 2
            let ox = Double(canvasSize.width) / 2.0 + Double(pan.width) - cx * s
            let oy = Double(canvasSize.height) / 2.0 + Double(pan.height) + cy * s

            func toScreen(_ pt: Point2D) -> CGPoint {
                CGPoint(x: ox + pt.x * s, y: oy - pt.y * s)
            }
            func nodeScreenPt(_ id: String) -> CGPoint? {
                if isGeoMode { return projectedNodes[id] }
                guard let w = coords[id] else { return nil }
                return toScreen(w)
            }

            let textColor = dark ? Color.white.opacity(0.95) : Color.black.opacity(0.85)
            let defaultLinkColor = dark ? Color(red: 0.45, green: 0.85, blue: 1.0) : Color(red: 0.25, green: 0.30, blue: 0.38)
            let defaultNodeColor = dark ? Color(red: 0.35, green: 0.72, blue: 1.0) : Color(red: 0.15, green: 0.42, blue: 0.75)

            func colorForLink(_ id: String) -> Color {
                if linkParam == .none { return defaultLinkColor }
                guard let v = linkValues[id], v.isFinite else { return defaultLinkColor }
                let av = linkParam == .flow ? abs(v) : v
                let rgb = RGBColor.colorForValue(av, min: linkRange.min, max: linkRange.max)
                return Color(red: Double(rgb.r) / 255, green: Double(rgb.g) / 255, blue: Double(rgb.b) / 255)
            }

            func colorForNode(_ id: String) -> Color {
                if nodeParam == .none { return defaultNodeColor }
                guard let v = nodeValues[id], v.isFinite else { return defaultNodeColor }
                let rgb = RGBColor.colorForValue(v, min: nodeRange.min, max: nodeRange.max)
                return Color(red: Double(rgb.r) / 255, green: Double(rgb.g) / 255, blue: Double(rgb.b) / 255)
            }

            // 1. Draw Pipes
            for pipe in model.pipes {
                guard let sp1 = nodeScreenPt(pipe.startNode), let sp2 = nodeScreenPt(pipe.endNode) else { continue }
                let verts: [CGPoint] = isGeoMode
                    ? (projectedPipeVerts[pipe.id] ?? [])
                    : pipe.vertices.map { toScreen($0) }
                let screenPts = [sp1] + verts + [sp2]
                let isSelected = (selectedElement == ElementSelection(kind: .pipe, id: pipe.id)) || regionLinks.contains(pipe.id)
                let isQueryHit = queryMatch.links.contains(pipe.id)

                var path = Path()
                path.move(to: screenPts[0])
                for pt in screenPts.dropFirst() { path.addLine(to: pt) }

                let width = CGFloat(opts.linkWidth) + (isGeoMode ? 0.8 : 0) + (isSelected ? 1.8 : 0)
                if traceLinks.contains(pipe.id) {
                    ctx.stroke(path, with: .color(Color.cyan.opacity(0.65)), lineWidth: width + 7)
                }
                if isSelected || isQueryHit {
                    ctx.stroke(path, with: .color((isQueryHit ? Color.purple : Color.accentColor).opacity(0.45)), lineWidth: width + 6)
                }

                let isClosed = (pipe.initialStatus == .closed) || (results?.linkStatus[safe: currentPeriod]?[safe: results?.linkIndex[pipe.id] ?? -1] == 0)
                let strokeStyle = StrokeStyle(
                    lineWidth: width,
                    lineCap: .round,
                    lineJoin: .round,
                    dash: isClosed ? [6, 5] : []
                )
                ctx.stroke(path, with: .color(isClosed ? Color.gray : colorForLink(pipe.id)), style: strokeStyle)

                let midIdx = max(0, (screenPts.count - 1) / 2)
                let a = screenPts[midIdx]
                let b = screenPts[min(midIdx + 1, screenPts.count - 1)]
                let mid = CGPoint(x: (a.x + b.x) / 2, y: (a.y + b.y) / 2)
                let segAngle = atan2(b.y - a.y, b.x - a.x)

                if opts.flowArrowStyle != .none,
                   let res = results, res.succeeded,
                   let flow = res.linkValue(id: pipe.id, parameter: .flow, period: currentPeriod, model: model),
                   let vel = res.linkValue(id: pipe.id, parameter: .velocity, period: currentPeriod, model: model),
                   abs(flow) > 1e-3 && abs(vel) > 1e-3 {
                    let arrowAngle = flow >= 0 ? segAngle : (segAngle + .pi)
                    drawArrow(ctx: &ctx, at: mid, angle: arrowAngle, size: CGFloat(opts.flowArrowSize), color: colorForLink(pipe.id), style: opts.flowArrowStyle)
                }

                if !isGeoMode && activeTool == .selectVertex && isSelected {
                    for vPt in screenPts.dropFirst().dropLast() {
                        let r: CGFloat = 4.5
                        let rect = CGRect(x: vPt.x - r, y: vPt.y - r, width: r * 2, height: r * 2)
                        ctx.fill(Path(rect), with: .color(.white))
                        ctx.stroke(Path(rect), with: .color(.accentColor), lineWidth: 1.5)
                    }
                }

                if opts.showLinkIDs || opts.showLinkValues {
                    var parts: [String] = []
                    if opts.showLinkIDs { parts.append(pipe.id) }
                    if opts.showLinkValues, let v = linkValues[pipe.id] {
                        parts.append(String(format: "%.2f", v))
                    }
                    let txt = Text(parts.joined(separator: " "))
                        .font(.system(size: opts.fontSize - 1, weight: .medium, design: .monospaced))
                        .foregroundColor(textColor.opacity(0.9))
                    ctx.draw(txt, at: CGPoint(x: mid.x, y: mid.y - 10))
                }
            }

            // 2. Draw Pumps
            for pump in model.pumps {
                guard let s1 = nodeScreenPt(pump.startNode), let s2 = nodeScreenPt(pump.endNode) else { continue }
                let isSelected = selectedElement == ElementSelection(kind: .pump, id: pump.id)
                var line = Path()
                line.move(to: s1); line.addLine(to: s2)
                if traceLinks.contains(pump.id) {
                    ctx.stroke(line, with: .color(Color.cyan.opacity(0.65)), lineWidth: CGFloat(opts.linkWidth) + 7)
                }
                if isSelected {
                    ctx.stroke(line, with: .color(Color.accentColor.opacity(0.45)), lineWidth: 8)
                }
                ctx.stroke(line, with: .color(Color.orange), lineWidth: CGFloat(opts.linkWidth) + 0.8)
                if opts.showPumpSymbols {
                    let mid = CGPoint(x: (s1.x + s2.x) / 2, y: (s1.y + s2.y) / 2)
                    let r: CGFloat = 7
                    let circle = Path(ellipseIn: CGRect(x: mid.x - r, y: mid.y - r, width: r * 2, height: r * 2))
                    ctx.fill(circle, with: .color(Color.orange))
                    ctx.stroke(circle, with: .color(dark ? .white : .black), lineWidth: 1.3)
                    let label = Text("P").font(.system(size: 8.5, weight: .bold)).foregroundColor(.white)
                    ctx.draw(label, at: mid)
                }
            }

            // 3. Draw Valves
            for valve in model.valves {
                guard let s1 = nodeScreenPt(valve.startNode), let s2 = nodeScreenPt(valve.endNode) else { continue }
                let isSelected = selectedElement == ElementSelection(kind: .valve, id: valve.id)
                var line = Path()
                line.move(to: s1); line.addLine(to: s2)
                if traceLinks.contains(valve.id) {
                    ctx.stroke(line, with: .color(Color.cyan.opacity(0.65)), lineWidth: CGFloat(opts.linkWidth) + 7)
                }
                if isSelected {
                    ctx.stroke(line, with: .color(Color.accentColor.opacity(0.45)), lineWidth: 8)
                }
                ctx.stroke(line, with: .color(Color.purple), lineWidth: CGFloat(opts.linkWidth) + 0.6)
                if opts.showValveSymbols {
                    let mid = CGPoint(x: (s1.x + s2.x) / 2, y: (s1.y + s2.y) / 2)
                    let angle = atan2(s2.y - s1.y, s2.x - s1.x)
                    drawValveBowtie(ctx: &ctx, at: mid, angle: angle, size: 7, fill: .purple, stroke: dark ? .white : .black)
                }
            }

            // 4. Rubber-band line while drawing a new link (works in both Schematic & MapKit modes!)
            if let startID = pendingStart, let startPt = nodeScreenPt(startID), let hp = currentHover {
                var draft = Path()
                draft.move(to: startPt)
                for v in pendingVerts {
                    if isGeoMode {
                        if let gv = geoProjector?(v) { draft.addLine(to: gv) }
                    } else {
                        draft.addLine(to: toScreen(v))
                    }
                }
                draft.addLine(to: hp)
                ctx.stroke(draft, with: .color(.orange), style: StrokeStyle(lineWidth: 2.2, dash: [5, 4]))
            }

            // 5. Draw Junctions
            let nodeR = CGFloat(opts.nodeSize)
            for j in model.junctions {
                guard let pt = nodeScreenPt(j.id) else { continue }
                let isSelected = (selectedElement == ElementSelection(kind: .junction, id: j.id)) || regionNodes.contains(j.id)
                let isQueryHit = queryMatch.nodes.contains(j.id)

                if traceNodes.contains(j.id) {
                    let rr = nodeR + 5.5
                    let ring = Path(ellipseIn: CGRect(x: pt.x - rr, y: pt.y - rr, width: rr * 2, height: rr * 2))
                    ctx.stroke(ring, with: .color(.cyan), lineWidth: 2.5)
                }
                if isSelected || isQueryHit {
                    let rr = nodeR + 4.5
                    let ring = Path(ellipseIn: CGRect(x: pt.x - rr, y: pt.y - rr, width: rr * 2, height: rr * 2))
                    ctx.stroke(ring, with: .color(isQueryHit ? .purple : .accentColor), lineWidth: 2.2)
                }

                let circle = Path(ellipseIn: CGRect(x: pt.x - nodeR, y: pt.y - nodeR, width: nodeR * 2, height: nodeR * 2))
                ctx.fill(circle, with: .color(colorForNode(j.id)))
                if opts.nodeBorder {
                    ctx.stroke(circle, with: .color(dark ? .white.opacity(0.9) : .black.opacity(0.75)), lineWidth: 1.0)
                }

                if opts.showNodeIDs || opts.showNodeValues {
                    var parts: [String] = []
                    if opts.showNodeIDs { parts.append(j.id) }
                    if opts.showNodeValues, let v = nodeValues[j.id] {
                        parts.append(String(format: "%.1f", v))
                    }
                    let txt = Text(parts.joined(separator: " : "))
                        .font(.system(size: opts.fontSize, weight: .medium, design: .monospaced))
                        .foregroundColor(textColor)
                    ctx.draw(txt, at: CGPoint(x: pt.x + nodeR + 14, y: pt.y - nodeR - 4))
                }
            }

            // 6. Draw Reservoirs
            for r in model.reservoirs {
                guard let pt = nodeScreenPt(r.id) else { continue }
                let isSelected = (selectedElement == ElementSelection(kind: .reservoir, id: r.id)) || regionNodes.contains(r.id)
                let sz: CGFloat = nodeR + 4
                let rect = CGRect(x: pt.x - sz, y: pt.y - sz * 0.75, width: sz * 2, height: sz * 1.5)
                if traceNodes.contains(r.id) {
                    ctx.stroke(Path(rect.insetBy(dx: -5, dy: -5)), with: .color(.cyan), lineWidth: 2.5)
                }
                if isSelected {
                    ctx.stroke(Path(rect.insetBy(dx: -4, dy: -4)), with: .color(.accentColor), lineWidth: 2.2)
                }
                ctx.fill(Path(rect), with: .color(Color(red: 0.08, green: 0.56, blue: 0.90)))
                ctx.stroke(Path(rect), with: .color(dark ? .white : .black), lineWidth: 1.4)
                if opts.showNodeIDs {
                    let label = Text(r.id).font(.system(size: opts.fontSize, weight: .bold, design: .monospaced)).foregroundColor(textColor)
                    ctx.draw(label, at: CGPoint(x: pt.x, y: pt.y + sz + 8))
                }
            }

            // 7. Draw Tanks
            for t in model.tanks {
                guard let pt = nodeScreenPt(t.id) else { continue }
                let isSelected = (selectedElement == ElementSelection(kind: .tank, id: t.id)) || regionNodes.contains(t.id)
                if !opts.showTankSymbols {
                    let circle = Path(ellipseIn: CGRect(x: pt.x - nodeR, y: pt.y - nodeR, width: nodeR * 2, height: nodeR * 2))
                    ctx.fill(circle, with: .color(.teal))
                    if traceNodes.contains(t.id) { ctx.stroke(circle, with: .color(.cyan), lineWidth: 2.5) }
                    if isSelected { ctx.stroke(circle, with: .color(.accentColor), lineWidth: 2.2) }
                    continue
                }
                let w: CGFloat = (nodeR + 4) * 1.8
                let h: CGFloat = (nodeR + 4) * 2.0
                let tankRect = CGRect(x: pt.x - w / 2, y: pt.y - h / 2, width: w, height: h)
                if traceNodes.contains(t.id) {
                    ctx.stroke(Path(roundedRect: tankRect.insetBy(dx: -5, dy: -5), cornerRadius: 5), with: .color(.cyan), lineWidth: 2.5)
                }
                if isSelected {
                    ctx.stroke(Path(roundedRect: tankRect.insetBy(dx: -4, dy: -4), cornerRadius: 4), with: .color(.accentColor), lineWidth: 2.2)
                }
                let tankPath = Path(roundedRect: tankRect, cornerRadius: 3)
                ctx.fill(tankPath, with: .color(dark ? Color.gray.opacity(0.45) : Color.white))

                var fillRatio = (t.maxLevel > t.minLevel) ? (t.initLevel - t.minLevel) / (t.maxLevel - t.minLevel) : 0.5
                if let res = results, res.succeeded,
                   let p = res.nodeValue(id: t.id, parameter: .pressure, period: currentPeriod, model: model),
                   t.maxLevel > t.minLevel {
                    fillRatio = (p - t.minLevel) / (t.maxLevel - t.minLevel)
                }
                fillRatio = max(0.05, min(1.0, fillRatio))
                let fillH = h * CGFloat(fillRatio)
                let fillRect = CGRect(x: tankRect.minX + 1, y: tankRect.maxY - fillH, width: tankRect.width - 2, height: fillH - 1)
                ctx.fill(Path(fillRect), with: .color(Color.teal.opacity(0.88)))
                ctx.stroke(tankPath, with: .color(dark ? .white : .black), lineWidth: 1.5)

                if opts.showNodeIDs {
                    let label = Text(t.id).font(.system(size: opts.fontSize, weight: .bold, design: .monospaced)).foregroundColor(textColor)
                    ctx.draw(label, at: CGPoint(x: pt.x, y: pt.y + h / 2 + 10))
                }
            }

            // 8. Draw Map Labels
            if opts.showMapLabels {
                for lbl in model.labels {
                    let pt: CGPoint? = isGeoMode ? projectedLabels[lbl.id] : toScreen(Point2D(x: lbl.x, y: lbl.y))
                    guard let pt else { continue }
                    let isSel = selectedElement == ElementSelection(kind: .label, id: lbl.id.uuidString)
                    let txt = Text(lbl.text)
                        .font(.system(size: opts.fontSize + 1.5, weight: isSel ? .bold : .semibold))
                        .foregroundColor(isSel ? .accentColor : textColor)
                    ctx.draw(txt, at: pt)
                }
            }
        }
    }

    private func drawArrow(ctx: inout GraphicsContext, at pt: CGPoint, angle: CGFloat, size: CGFloat, color: Color, style: ArrowStyle) {
        let tip = CGPoint(x: pt.x + cos(angle) * size * 0.65, y: pt.y + sin(angle) * size * 0.65)
        let left = CGPoint(x: pt.x + cos(angle + 2.55) * size, y: pt.y + sin(angle + 2.55) * size)
        let right = CGPoint(x: pt.x + cos(angle - 2.55) * size, y: pt.y + sin(angle - 2.55) * size)
        var p = Path()
        p.move(to: left)
        p.addLine(to: tip)
        p.addLine(to: right)
        if style == .open {
            ctx.stroke(p, with: .color(color), lineWidth: 1.6)
        } else {
            p.closeSubpath()
            ctx.fill(p, with: .color(color))
        }
    }

    private func drawValveBowtie(ctx: inout GraphicsContext, at pt: CGPoint, angle: CGFloat, size: CGFloat, fill: Color, stroke: Color) {
        func rot(_ dx: CGFloat, _ dy: CGFloat) -> CGPoint {
            CGPoint(x: pt.x + dx * cos(angle) - dy * sin(angle), y: pt.y + dx * sin(angle) + dy * cos(angle))
        }
        var p = Path()
        p.move(to: rot(-size, -size * 0.7))
        p.addLine(to: rot(-size, size * 0.7))
        p.addLine(to: rot(size, -size * 0.7))
        p.addLine(to: rot(size, size * 0.7))
        p.closeSubpath()
        ctx.fill(p, with: .color(fill))
        ctx.stroke(p, with: .color(stroke), lineWidth: 1.2)
    }

    // MARK: - Classic EPANET Floating Legends, Time Clock & Overview Map

    private func overlaysLayer(size: CGSize) -> some View {
        ZStack {
            VStack(alignment: .leading, spacing: 8) {
                if state.showNodeLegend && state.nodeMapParameter != .none {
                    let r = state.currentNodeRange()
                    let u = state.nodeMapParameter.unit(flowUnits: state.model.hydraulics.flowUnits, quality: state.model.quality)
                    LegendCardView(title: state.nodeMapParameter.rawValue, unit: u, minVal: r.min, maxVal: r.max)
                }
                if state.showLinkLegend && state.linkMapParameter != .none {
                    let r = state.currentLinkRange()
                    let u = state.linkMapParameter.unit(flowUnits: state.model.hydraulics.flowUnits, quality: state.model.quality)
                    LegendCardView(title: state.linkMapParameter.rawValue, unit: u, minVal: r.min, maxVal: r.max)
                }
                Spacer()
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(12)
            .allowsHitTesting(false)

            if state.showTimeLegend, let res = state.results, res.succeeded {
                VStack {
                    HStack {
                        Spacer()
                        VStack(alignment: .trailing, spacing: 2) {
                            Text("Day \(1 + res.timestamps[safe: state.currentPeriod, default: 0] / 86400)")
                                .font(.system(size: 10, weight: .semibold))
                                .foregroundStyle(.secondary)
                            Text("\(res.formattedTime(at: state.currentPeriod)) hrs")
                                .font(.system(size: 13, weight: .bold, design: .monospaced))
                        }
                        .padding(.horizontal, 10)
                        .padding(.vertical, 6)
                        .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: 7))
                        .overlay(RoundedRectangle(cornerRadius: 7).stroke(Color.primary.opacity(0.12)))
                    }
                    Spacer()
                }
                .padding(12)
                .allowsHitTesting(false)
            }

            if state.showOverviewMap && state.mapUnderlayMode == .none {
                VStack {
                    Spacer()
                    HStack {
                        overviewMinimap
                        Spacer()
                    }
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
                            .overlay(RoundedRectangle(cornerRadius: 6).stroke(Color.primary.opacity(0.15)))
                    }
                }
                .padding(12)
                .allowsHitTesting(false)
            }
        }
    }

    private var overviewMinimap: some View {
        let model = state.model
        let b = model.computedBounds
        let coords = model.nodeCoordinatesMap()
        return Canvas { ctx, sz in
            let pad: Double = 8
            let sx = (Double(sz.width) - 2 * pad) / max(1e-6, b.width)
            let sy = (Double(sz.height) - 2 * pad) / max(1e-6, b.height)
            let s = min(sx, sy)
            let ox = (Double(sz.width) - b.width * s) / 2 - b.minX * s
            let oy = (Double(sz.height) + b.height * s) / 2 + b.minY * s
            func mapPt(_ p: Point2D) -> CGPoint { CGPoint(x: ox + p.x * s, y: oy - p.y * s) }

            for pipe in model.pipes {
                guard let a = coords[pipe.startNode], let c = coords[pipe.endNode] else { continue }
                var path = Path()
                path.move(to: mapPt(a)); path.addLine(to: mapPt(c))
                ctx.stroke(path, with: .color(.blue.opacity(0.75)), lineWidth: 1.2)
            }
            for j in model.junctions {
                let p = mapPt(Point2D(x: j.x, y: j.y))
                ctx.fill(Path(ellipseIn: CGRect(x: p.x - 1.5, y: p.y - 1.5, width: 3, height: 3)), with: .color(.primary))
            }
        }
        .frame(width: 150, height: 110)
        .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: 7))
        .overlay(RoundedRectangle(cornerRadius: 7).stroke(Color.primary.opacity(0.2)))
    }

    // MARK: - Gestures & Editing Interactions

    private var magnificationGesture: some Gesture {
        MagnificationGesture()
            .onChanged { value in
                state.zoomScale = max(0.15, min(40.0, baseZoomBeforeMagnify * value))
            }
            .onEnded { _ in
                baseZoomBeforeMagnify = state.zoomScale
            }
    }

    private func beginNodeGroupDrag(nodeIDs: Set<String>, size: CGSize) {
        draggingNodeIDs = nodeIDs
        draggingNodeID = nodeIDs.count == 1 ? nodeIDs.first : nil
        dragStartScale = max(1e-9, baseScaleAndOrigin(size: size).scale)
        var starts: [String: Point2D] = [:]
        for nid in nodeIDs {
            if let pt = state.model.nodeCoordinate(nid) { starts[nid] = pt }
        }
        dragStartNodeCoords = starts
        var pipeVerts: [String: [Point2D]] = [:]
        for pipe in state.model.pipes where !pipe.vertices.isEmpty {
            if nodeIDs.contains(pipe.startNode) && nodeIDs.contains(pipe.endNode) {
                pipeVerts[pipe.id] = pipe.vertices
            }
        }
        dragStartPipeVertices = pipeVerts
        if !hasRecordedDragUndo {
            state.undoStack.append(state.model)
            if state.undoStack.count > 60 { state.undoStack.removeFirst() }
            state.redoStack.removeAll()
            hasRecordedDragUndo = true
        }
    }

    private func applyNodeGroupDrag(translation: CGSize) {
        let dx = Double(translation.width) / dragStartScale
        let dy = -Double(translation.height) / dragStartScale
        for (nid, startPt) in dragStartNodeCoords {
            state.model.setNodeCoordinate(id: nid, to: Point2D(x: startPt.x + dx, y: startPt.y + dy))
        }
        if !dragStartPipeVertices.isEmpty {
            for i in state.model.pipes.indices {
                if let origVerts = dragStartPipeVertices[state.model.pipes[i].id] {
                    state.model.pipes[i].vertices = origVerts.map { Point2D(x: $0.x + dx, y: $0.y + dy) }
                }
            }
        }
        if state.model.defaults.autoLength {
            for i in state.model.pipes.indices {
                if draggingNodeIDs.contains(state.model.pipes[i].startNode) || draggingNodeIDs.contains(state.model.pipes[i].endNode) {
                    let pts = state.model.polyline(for: state.model.pipes[i].id)
                    let len = state.model.polylineLength(pts)
                    if len > 0.1 { state.model.pipes[i].length = len }
                }
            }
        }
        state.isDirty = true
    }

    private func syncRegionSelectedLinks() {
        let nodes = state.regionSelectedNodes
        var links: Set<String> = []
        for p in state.model.pipes where nodes.contains(p.startNode) && nodes.contains(p.endNode) { links.insert(p.id) }
        for p in state.model.pumps where nodes.contains(p.startNode) && nodes.contains(p.endNode) { links.insert(p.id) }
        for v in state.model.valves where nodes.contains(v.startNode) && nodes.contains(v.endNode) { links.insert(v.id) }
        state.regionSelectedLinks = links
    }

    private func primaryDragGesture(size: CGSize) -> some Gesture {
        DragGesture(minimumDistance: 3)
            .onChanged { value in
                switch state.activeTool {
                case .pan:
                    if dragStartOffset == nil { dragStartOffset = state.panOffset }
                    state.panOffset = CGSize(
                        width: (dragStartOffset?.width ?? 0) + value.translation.width,
                        height: (dragStartOffset?.height ?? 0) + value.translation.height
                    )

                case .selectRegion:
                    if draggingNodeIDs.isEmpty && regionDragRect == nil {
                        if let hit = hitTestNode(at: value.startLocation, size: size, geoProjector: nil),
                           state.regionSelectedNodes.contains(hit.id),
                           !state.regionSelectedNodes.isEmpty {
                            beginNodeGroupDrag(nodeIDs: state.regionSelectedNodes, size: size)
                        }
                    }
                    if !draggingNodeIDs.isEmpty {
                        applyNodeGroupDrag(translation: value.translation)
                    } else {
                        let x = min(value.startLocation.x, value.location.x)
                        let y = min(value.startLocation.y, value.location.y)
                        let w = abs(value.location.x - value.startLocation.x)
                        let h = abs(value.location.y - value.startLocation.y)
                        regionDragRect = CGRect(x: x, y: y, width: w, height: h)
                    }

                case .selectObject:
                    if draggingNodeIDs.isEmpty && dragStartOffset == nil {
                        if let hit = hitTestNode(at: value.startLocation, size: size, geoProjector: nil) {
                            if state.regionSelectedNodes.contains(hit.id) && state.regionSelectedNodes.count > 1 {
                                beginNodeGroupDrag(nodeIDs: state.regionSelectedNodes, size: size)
                            } else {
                                state.regionSelectedNodes.removeAll()
                                state.regionSelectedLinks.removeAll()
                                state.selectedElement = hit
                                beginNodeGroupDrag(nodeIDs: [hit.id], size: size)
                            }
                        } else {
                            dragStartOffset = state.panOffset
                        }
                    }
                    if !draggingNodeIDs.isEmpty {
                        applyNodeGroupDrag(translation: value.translation)
                    } else if let startOff = dragStartOffset {
                        state.panOffset = CGSize(
                            width: startOff.width + value.translation.width,
                            height: startOff.height + value.translation.height
                        )
                    }

                case .selectVertex:
                    if draggingVertex == nil, let sel = state.selectedElement, sel.kind == .pipe,
                       let idx = state.model.pipes.firstIndex(where: { $0.id == sel.id }) {
                        for (vi, vp) in state.model.pipes[idx].vertices.enumerated() {
                            let sp = worldToScreen(vp, size: size)
                            if hypot(sp.x - value.startLocation.x, sp.y - value.startLocation.y) < 12 {
                                draggingVertex = (sel.id, vi)
                                if !hasRecordedDragUndo {
                                    state.undoStack.append(state.model)
                                    if state.undoStack.count > 60 { state.undoStack.removeFirst() }
                                    state.redoStack.removeAll()
                                    hasRecordedDragUndo = true
                                }
                                break
                            }
                        }
                    }
                    if let dv = draggingVertex,
                       let idx = state.model.pipes.firstIndex(where: { $0.id == dv.linkID }),
                       dv.index < state.model.pipes[idx].vertices.count {
                        state.model.pipes[idx].vertices[dv.index] = screenToWorld(value.location, size: size)
                        if state.model.defaults.autoLength {
                            let len = state.model.polylineLength(state.model.polyline(for: dv.linkID))
                            if len > 0.1 { state.model.pipes[idx].length = len }
                        }
                        state.isDirty = true
                    }

                default:
                    break
                }
            }
            .onEnded { _ in
                if let rect = regionDragRect {
                    selectElementsInRect(rect, size: size)
                    regionDragRect = nil
                }
                dragStartOffset = nil
                draggingNodeID = nil
                draggingNodeIDs.removeAll()
                dragStartNodeCoords.removeAll()
                dragStartPipeVertices.removeAll()
                draggingVertex = nil
                hasRecordedDragUndo = false
            }
    }

    private func handleSingleTap(at location: CGPoint, size: CGSize) {
        let worldPt = screenToWorld(location, size: size)

        switch state.activeTool {
        case .selectObject, .selectVertex, .selectRegion:
            if state.activeTool == .selectVertex, let sel = state.selectedElement, sel.kind == .pipe,
               let idx = state.model.pipes.firstIndex(where: { $0.id == sel.id }) {
                // Shift+Click on an existing vertex removes it
                if NSEvent.modifierFlags.contains(.shift) {
                    for (vi, vp) in state.model.pipes[idx].vertices.enumerated() {
                        let sp = worldToScreen(vp, size: size)
                        if hypot(sp.x - location.x, sp.y - location.y) < 12 {
                            state.mutateModel { $0.pipes[idx].vertices.remove(at: vi) }
                            return
                        }
                    }
                }
                // Option+Click inserts a vertex into the nearest pipe segment
                if NSEvent.modifierFlags.contains(.option) {
                    let poly = state.model.polyline(for: sel.id).map { worldToScreen($0, size: size) }
                    let insertIdx = nearestSegmentIndex(point: location, polyline: poly)
                    state.mutateModel { m in
                        let clamped = max(0, min(m.pipes[idx].vertices.count, insertIdx))
                        m.pipes[idx].vertices.insert(worldPt, at: clamped)
                    }
                    return
                }
            }
            if state.activeTool != .selectVertex, NSEvent.modifierFlags.contains(.shift),
               let hitNode = hitTestNode(at: location, size: size, geoProjector: nil) {
                if let existing = state.selectedElement, existing.kind.isNode {
                    state.regionSelectedNodes.insert(existing.id)
                }
                if state.regionSelectedNodes.contains(hitNode.id) {
                    state.regionSelectedNodes.remove(hitNode.id)
                } else {
                    state.regionSelectedNodes.insert(hitNode.id)
                }
                syncRegionSelectedLinks()
                if state.regionSelectedNodes.count == 1, let soleID = state.regionSelectedNodes.first,
                   let kind = state.model.nodeKind(soleID) {
                    state.selectedElement = ElementSelection(kind: kind, id: soleID)
                } else {
                    state.selectedElement = nil
                }
                return
            }
            if let hit = hitTestAny(at: location, size: size, geoProjector: nil) {
                state.selectedElement = hit
                state.regionSelectedNodes.removeAll()
                state.regionSelectedLinks.removeAll()
            } else {
                state.selectedElement = nil
                state.regionSelectedNodes.removeAll()
                state.regionSelectedLinks.removeAll()
            }

        case .zoomIn:
            handleScrollZoom(deltaY: 7.5, cursorInView: location, size: size)

        case .zoomOut:
            handleScrollZoom(deltaY: -7.5, cursorInView: location, size: size)

        case .addJunction:
            let id = state.model.nextID(for: .junction)
            let d = state.model.defaults
            let j = Junction(id: id, x: worldPt.x, y: worldPt.y, elevation: d.nodeElevation, baseDemand: 0)
            state.mutateModel { $0.junctions.append(j) }
            state.selectedElement = ElementSelection(kind: .junction, id: id)
            if state.mapUnderlayMode == .openStreetMap {
                state.fetchElevationForNode(kind: .junction, id: id, geo: CoordinateTransform(crs: state.projectCRS).toWGS84(worldPt))
            }

        case .addReservoir:
            let id = state.model.nextID(for: .reservoir)
            let r = Reservoir(id: id, x: worldPt.x, y: worldPt.y, totalHead: state.model.defaults.nodeElevation + 50)
            state.mutateModel { $0.reservoirs.append(r) }
            state.selectedElement = ElementSelection(kind: .reservoir, id: id)
            if state.mapUnderlayMode == .openStreetMap {
                state.fetchElevationForNode(kind: .reservoir, id: id, geo: CoordinateTransform(crs: state.projectCRS).toWGS84(worldPt))
            }

        case .addTank:
            let id = state.model.nextID(for: .tank)
            let d = state.model.defaults
            let t = Tank(id: id, x: worldPt.x, y: worldPt.y, elevation: d.nodeElevation, initLevel: d.tankHeight * 0.5, minLevel: 0, maxLevel: d.tankHeight, diameter: d.tankDiameter)
            state.mutateModel { $0.tanks.append(t) }
            state.selectedElement = ElementSelection(kind: .tank, id: id)
            if state.mapUnderlayMode == .openStreetMap {
                state.fetchElevationForNode(kind: .tank, id: id, geo: CoordinateTransform(crs: state.projectCRS).toWGS84(worldPt))
            }

        case .addPipe, .addPump, .addValve:
            if let hitNode = hitTestNode(at: location, size: size, geoProjector: nil) {
                if let startID = state.pendingLinkStartNode {
                    guard startID != hitNode.id else { return }
                    createLink(from: startID, to: hitNode.id, vertices: state.pendingLinkVertices, forceGeodesicLength: state.mapUnderlayMode == .openStreetMap)
                    state.pendingLinkStartNode = nil
                    state.pendingLinkVertices.removeAll()
                } else {
                    state.pendingLinkStartNode = hitNode.id
                    state.pendingLinkVertices.removeAll()
                }
            } else if state.pendingLinkStartNode != nil && state.activeTool == .addPipe {
                state.pendingLinkVertices.append(worldPt)
            }

        case .addLabel:
            let lbl = MapLabel(x: worldPt.x, y: worldPt.y, text: "Label \(state.model.labels.count + 1)")
            state.mutateModel { $0.labels.append(lbl) }
            state.selectedElement = ElementSelection(kind: .label, id: lbl.id.uuidString)

        default:
            break
        }
    }

    private func nearestSegmentIndex(point p: CGPoint, polyline pts: [CGPoint]) -> Int {
        guard pts.count >= 2 else { return 0 }
        var bestIdx = 0
        var bestDist = CGFloat.infinity
        for i in 0..<(pts.count - 1) {
            let d = distPointToSegment(p, pts[i], pts[i + 1])
            if d < bestDist {
                bestDist = d
                bestIdx = i
            }
        }
        return bestIdx
    }

    private func createLink(from startID: String, to endID: String, vertices: [Point2D], forceGeodesicLength: Bool = false) {
        let d = state.model.defaults
        switch state.activeTool {
        case .addPipe:
            let id = state.model.nextID(for: .pipe)
            var length = d.pipeLength
            if let p1 = state.model.nodeCoordinate(startID), let p2 = state.model.nodeCoordinate(endID) {
                if forceGeodesicLength {
                    let tf = CoordinateTransform(crs: state.projectCRS)
                    let pts = ([p1] + vertices + [p2]).map { tf.toWGS84($0) }
                    var meters = 0.0
                    for i in 0..<(pts.count - 1) {
                        meters += KMLImporter.haversineMeters(pts[i], pts[i + 1])
                    }
                    let converted = state.model.hydraulics.flowUnits.isSI ? meters : (meters * 3.280839895)
                    if converted > 0.1 { length = (converted * 100).rounded() / 100.0 }
                } else if d.autoLength {
                    let computed = state.model.polylineLength([p1] + vertices + [p2])
                    if computed > 0.1 { length = computed }
                }
            }
            let pipe = Pipe(id: id, startNode: startID, endNode: endID, vertices: vertices, length: length, diameter: d.pipeDiameter, roughness: d.pipeRoughness)
            state.mutateModel { $0.pipes.append(pipe) }
            state.selectedElement = ElementSelection(kind: .pipe, id: id)

        case .addPump:
            let id = state.model.nextID(for: .pump)
            let pump = Pump(id: id, startNode: startID, endNode: endID, pumpCurve: state.model.curves.first(where: { $0.curveType == .pump })?.id ?? "", power: 50)
            state.mutateModel { $0.pumps.append(pump) }
            state.selectedElement = ElementSelection(kind: .pump, id: id)

        case .addValve:
            let id = state.model.nextID(for: .valve)
            let valve = Valve(id: id, startNode: startID, endNode: endID, diameter: d.pipeDiameter, valveType: .prv, setting: "40")
            state.mutateModel { $0.valves.append(valve) }
            state.selectedElement = ElementSelection(kind: .valve, id: id)

        default:
            break
        }
    }

    private func updateConnectedPipeLengths(nodeID: String) {
        for i in state.model.pipes.indices {
            if state.model.pipes[i].startNode == nodeID || state.model.pipes[i].endNode == nodeID {
                let pts = state.model.polyline(for: state.model.pipes[i].id)
                let len = state.model.polylineLength(pts)
                if len > 0.1 { state.model.pipes[i].length = len }
            }
        }
    }

    private func selectElementsInRect(_ rect: CGRect, size: CGSize, geoProjector: ((Point2D) -> CGPoint?)? = nil) {
        var nodes: Set<String> = []
        var links: Set<String> = []
        let coords = state.model.nodeCoordinatesMap()
        for (id, pt) in coords {
            if let sp = projectPoint(pt, size: size, geoProjector: geoProjector), rect.contains(sp) { nodes.insert(id) }
        }
        for p in state.model.pipes {
            if nodes.contains(p.startNode) && nodes.contains(p.endNode) { links.insert(p.id) }
        }
        for p in state.model.pumps {
            if nodes.contains(p.startNode) && nodes.contains(p.endNode) { links.insert(p.id) }
        }
        for v in state.model.valves {
            if nodes.contains(v.startNode) && nodes.contains(v.endNode) { links.insert(v.id) }
        }
        state.regionSelectedNodes = nodes
        state.regionSelectedLinks = links
        state.selectedElement = nil
    }

    // MARK: - Hit Testing & Tooltips

    private func projectPoint(_ pt: Point2D, size: CGSize, geoProjector: ((Point2D) -> CGPoint?)?) -> CGPoint? {
        if let geoProjector { return geoProjector(pt) }
        return worldToScreen(pt, size: size)
    }

    private func hitTestNode(at pt: CGPoint, size: CGSize, geoProjector: ((Point2D) -> CGPoint?)?) -> ElementSelection? {
        let hitR: CGFloat = 13
        for j in state.model.junctions {
            guard let s = projectPoint(Point2D(x: j.x, y: j.y), size: size, geoProjector: geoProjector) else { continue }
            if hypot(s.x - pt.x, s.y - pt.y) <= hitR { return ElementSelection(kind: .junction, id: j.id) }
        }
        for r in state.model.reservoirs {
            guard let s = projectPoint(Point2D(x: r.x, y: r.y), size: size, geoProjector: geoProjector) else { continue }
            if hypot(s.x - pt.x, s.y - pt.y) <= hitR + 3 { return ElementSelection(kind: .reservoir, id: r.id) }
        }
        for t in state.model.tanks {
            guard let s = projectPoint(Point2D(x: t.x, y: t.y), size: size, geoProjector: geoProjector) else { continue }
            if hypot(s.x - pt.x, s.y - pt.y) <= hitR + 3 { return ElementSelection(kind: .tank, id: t.id) }
        }
        return nil
    }

    private func hitTestAny(at pt: CGPoint, size: CGSize, geoProjector: ((Point2D) -> CGPoint?)?) -> ElementSelection? {
        if let n = hitTestNode(at: pt, size: size, geoProjector: geoProjector) { return n }

        let threshold: CGFloat = 9
        for p in state.model.pipes {
            let pts = state.model.polyline(for: p.id).compactMap { projectPoint($0, size: size, geoProjector: geoProjector) }
            if minDistToPolyline(pt, pts) <= threshold { return ElementSelection(kind: .pipe, id: p.id) }
        }
        for p in state.model.pumps {
            let pts = state.model.polyline(for: p.id).compactMap { projectPoint($0, size: size, geoProjector: geoProjector) }
            if minDistToPolyline(pt, pts) <= threshold + 2 { return ElementSelection(kind: .pump, id: p.id) }
        }
        for v in state.model.valves {
            let pts = state.model.polyline(for: v.id).compactMap { projectPoint($0, size: size, geoProjector: geoProjector) }
            if minDistToPolyline(pt, pts) <= threshold + 2 { return ElementSelection(kind: .valve, id: v.id) }
        }
        for l in state.model.labels {
            guard let s = projectPoint(Point2D(x: l.x, y: l.y), size: size, geoProjector: geoProjector) else { continue }
            if hypot(s.x - pt.x, s.y - pt.y) <= 20 { return ElementSelection(kind: .label, id: l.id.uuidString) }
        }
        return nil
    }

    private func computeHoverTooltip(at pt: CGPoint, size: CGSize, geoProjector: ((Point2D) -> CGPoint?)?) -> String? {
        guard let hit = hitTestAny(at: pt, size: size, geoProjector: geoProjector) else { return nil }
        let u = state.model.hydraulics.flowUnits
        if hit.kind.isNode {
            var info = "\(hit.kind.rawValue) \(hit.id)"
            if let v = state.currentNodeValue(id: hit.id) {
                let unit = state.nodeMapParameter.unit(flowUnits: u, quality: state.model.quality)
                info += "  •  \(state.nodeMapParameter.rawValue): \(String(format: "%.2f", v)) \(unit)"
            }
            return info
        } else if hit.kind.isLink {
            var info = "\(hit.kind.rawValue) \(hit.id)"
            if let v = state.currentLinkValue(id: hit.id) {
                let unit = state.linkMapParameter.unit(flowUnits: u, quality: state.model.quality)
                info += "  •  \(state.linkMapParameter.rawValue): \(String(format: "%.2f", v)) \(unit)"
            }
            return info
        }
        return nil
    }

    private func minDistToPolyline(_ p: CGPoint, _ pts: [CGPoint]) -> CGFloat {
        guard pts.count >= 2 else { return .infinity }
        var best = CGFloat.infinity
        for i in 0..<(pts.count - 1) {
            best = min(best, distPointToSegment(p, pts[i], pts[i + 1]))
        }
        return best
    }

    private func distPointToSegment(_ p: CGPoint, _ a: CGPoint, _ b: CGPoint) -> CGFloat {
        let dx = b.x - a.x, dy = b.y - a.y
        let len2 = dx * dx + dy * dy
        if len2 < 1e-6 { return hypot(p.x - a.x, p.y - a.y) }
        let t = max(0, min(1, ((p.x - a.x) * dx + (p.y - a.y) * dy) / len2))
        return hypot(p.x - (a.x + t * dx), p.y - (a.y + t * dy))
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
                        bounds: state.model.computedBounds,
                        zoomScale: state.zoomScale,
                        panOffset: state.panOffset,
                        viewportSize: size
                    )
                }
                networkCanvas(size: size, geoProjector: nil, renderTick: 0)
                overlaysLayer(size: size)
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

// MARK: - Quick CRS Switcher Popover (Live on MapKit Underlay)

private struct QuickCRSPopover: View {
    @ObservedObject var state: AppState
    @Environment(\.dismiss) private var dismiss

    @State private var utmZone: Int = 36
    @State private var northern: Bool = true

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Project Coordinate System (CRS)").font(.headline)
            Text("Match the CRS used by this .inp file's [COORDINATES] section so pipes align on Apple Maps & KML.")
                .font(.caption).foregroundStyle(.secondary)
            Divider()
            ForEach(CRSDefinition.commonPresets, id: \.self) { preset in
                Button {
                    state.projectCRS = preset
                    dismiss()
                } label: {
                    HStack {
                        Text(preset.displayName).font(.system(size: 12))
                        Spacer()
                        if state.projectCRS == preset {
                            Image(systemName: "checkmark").foregroundStyle(Color.accentColor)
                        }
                    }
                }
                .buttonStyle(.plain)
            }
            Divider()
            HStack {
                Stepper("Custom UTM Zone: \(utmZone)", value: $utmZone, in: 1...60)
                Toggle("N", isOn: $northern).toggleStyle(.checkbox)
                Button("Set") {
                    state.projectCRS = .utm(zone: utmZone, northern: northern)
                    dismiss()
                }
                .controlSize(.small)
            }
        }
        .padding(14)
        .frame(width: 340)
    }
}

// MARK: - Native AppKit Mouse Scroll-Wheel Zoom Catcher

private struct ScrollWheelCatcher: NSViewRepresentable {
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
                let locInWin = event.locationInWindow
                let locInSelf = self.convert(locInWin, from: nil)
                if self.bounds.contains(locInSelf) {
                    // Convert AppKit bottom-left Y to SwiftUI top-left Y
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

        deinit {
            removeMonitor()
        }
    }
}

// MARK: - Classic EPANET 5-Band Legend Card

private struct LegendCardView: View {
    let title: String
    let unit: String
    let minVal: Double
    let maxVal: Double

    var body: some View {
        let breaks = (0...5).map { i in
            minVal + (maxVal - minVal) * Double(i) / 5.0
        }
        VStack(alignment: .leading, spacing: 4) {
            Text(unit.isEmpty ? title : "\(title) (\(unit))")
                .font(.system(size: 10.5, weight: .bold))
            ForEach(0..<RGBColor.epanetRamp.count, id: \.self) { i in
                let c = RGBColor.epanetRamp[i]
                HStack(spacing: 6) {
                    RoundedRectangle(cornerRadius: 2)
                        .fill(Color(red: Double(c.r) / 255, green: Double(c.g) / 255, blue: Double(c.b) / 255))
                        .frame(width: 14, height: 10)
                    Text(bandLabel(index: i, breaks: breaks))
                        .font(.system(size: 10, design: .monospaced))
                }
            }
        }
        .padding(8)
        .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: 7))
        .overlay(RoundedRectangle(cornerRadius: 7).stroke(Color.primary.opacity(0.14)))
    }

    private func bandLabel(index: Int, breaks: [Double]) -> String {
        if index == 0 { return String(format: "< %.2f", breaks[1]) }
        if index == 4 { return String(format: "> %.2f", breaks[4]) }
        return String(format: "%.2f – %.2f", breaks[index], breaks[index + 1])
    }
}

private extension Array {
    subscript(safe index: Int) -> Element? {
        indices.contains(index) ? self[index] : nil
    }
    subscript(safe index: Int, default defaultValue: Element) -> Element {
        indices.contains(index) ? self[index] : defaultValue
    }
}
