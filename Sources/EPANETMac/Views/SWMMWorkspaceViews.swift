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
                    ForEach(state.sampleURLs(), id: \.self) { url in
                        Button("EPANET: \(url.lastPathComponent)") {
                            state.openFile(url: url, autoRun: true)
                            dismiss()
                        }
                    }
                    Divider()
                    Button("SWMM: Sample Gravity Sewer") {
                        state.openSampleSWMM()
                        dismiss()
                    }
                }
                Button("Open .inp File...") {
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
    @State private var dragStartOffset: CGSize? = nil
    @State private var draggingNodeID: String? = nil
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
                if state.mapUnderlayMode != .none {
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
                if draggingNodeID == nil && dragStartOffset == nil {
                    baseZoomBeforeMagnify = newZoom
                }
            }
            .onChange(of: state.fitRequestToken) { _, _ in
                baseZoomBeforeMagnify = state.zoomScale
                fitMapToSWMM()
            }
            .onChange(of: state.mapZoomRequest.token) { _, _ in
                guard state.mapUnderlayMode != .none, let reg = latestMapRegion else { return }
                let f = state.mapZoomRequest.factor
                let newSpan = MKCoordinateSpan(
                    latitudeDelta: max(0.0002, min(120, reg.span.latitudeDelta / f)),
                    longitudeDelta: max(0.0002, min(180, reg.span.longitudeDelta / f))
                )
                mapPosition = .region(MKCoordinateRegion(center: reg.center, span: newSpan))
            }
            .onChange(of: state.centerOnWorldPoint) { _, pt in
                guard let pt else { return }
                if state.mapUnderlayMode != .none {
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
            .onChange(of: state.mapUnderlayMode) { _, mode in if mode != .none { fitMapToSWMM() } }
            .onChange(of: state.projectCRS) { _, _ in if state.mapUnderlayMode != .none { fitMapToSWMM() } }
            .onChange(of: state.swmmModel) { _, _ in
                if state.mapUnderlayMode != .none {
                    DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) {
                        mapCameraTick &+= 1
                    }
                }
            }
        }
    }

    private func schematicView(size: CGSize) -> some View {
        ZStack {
            (state.mapOptions.darkCanvasBackground ? Color(red: 0.09, green: 0.11, blue: 0.14) : Color.white)
            swmmCanvas(size: size, geoProjector: nil, renderTick: 0)
                .contentShape(Rectangle())
                .gesture(DragGesture(minimumDistance: 3).onChanged { v in
                    if draggingNodeID == nil && dragStartOffset == nil {
                        if let hit = hitTestNode(at: v.startLocation, size: size, geoProjector: nil), state.activeTool == .selectObject {
                            draggingNodeID = hit.id
                            state.swmmSelection = hit
                            if !hasRecordedDragUndo {
                                state.swmmUndoStack.append(state.swmmModel)
                                if state.swmmUndoStack.count > 60 { state.swmmUndoStack.removeFirst() }
                                state.swmmRedoStack.removeAll()
                                hasRecordedDragUndo = true
                            }
                        } else {
                            dragStartOffset = state.panOffset
                        }
                    }
                    if let nid = draggingNodeID {
                        state.swmmModel.setNodeCoordinate(id: nid, to: screenToWorld(v.location, size: size))
                        state.isDirty = true
                    } else if let off = dragStartOffset {
                        state.panOffset = CGSize(width: off.width + v.translation.width, height: off.height + v.translation.height)
                    }
                }.onEnded { _ in
                    dragStartOffset = nil
                    draggingNodeID = nil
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
                    handleTap(at: loc, size: size, worldPt: screenToWorld(loc, size: size), geo: nil, geoProjector: nil)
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

    private func geoMapView(size: CGSize) -> some View {
        let style: MapStyle = {
            switch state.mapUnderlayMode {
            case .standard: return .standard
            case .hybrid: return .hybrid
            case .satellite: return .imagery
            case .none: return .standard
            }
        }()
        let tf = CoordinateTransform(crs: state.projectCRS)

        return MapReader { mapProxy in
            let projector: (Point2D) -> CGPoint? = { w in
                let g = tf.toWGS84(w)
                guard g.latitude.isFinite, g.longitude.isFinite, abs(g.latitude) <= 89.9, abs(g.longitude) <= 180 else { return nil }
                return mapProxy.convert(CLLocationCoordinate2D(latitude: g.latitude, longitude: g.longitude), to: .local)
            }
            ZStack {
                Map(position: $mapPosition, interactionModes: .all) {}
                    .mapStyle(style)
                    .onMapCameraChange(frequency: .continuous) { ctx in
                        latestMapRegion = ctx.region
                        mapCameraTick &+= 1
                    }
                    .onContinuousHover { phase in
                        switch phase {
                        case .active(let pt):
                            hoverPoint = pt
                            if let cl = mapProxy.convert(pt, from: .local) {
                                state.cursorWorldCoord = tf.fromWGS84(GeoCoordinate(latitude: cl.latitude, longitude: cl.longitude))
                            }
                            hoveredInfo = hoverText(at: pt, size: size, geoProjector: projector)
                        case .ended:
                            hoverPoint = nil
                            hoveredInfo = nil
                        }
                    }
                    .simultaneousGesture(SpatialTapGesture().onEnded { value in
                        guard let cl = mapProxy.convert(value.location, from: .local) else { return }
                        let g = GeoCoordinate(latitude: cl.latitude, longitude: cl.longitude)
                        handleTap(at: value.location, size: size, worldPt: tf.fromWGS84(g), geo: g, geoProjector: projector)
                    })

                swmmCanvas(size: size, geoProjector: projector, renderTick: mapCameraTick)
                    .allowsHitTesting(false)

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
                    self.mapPosition = .region(MKCoordinateRegion(center: c, span: MKCoordinateSpan(latitudeDelta: 0.015, longitudeDelta: 0.015)))
                    if self.state.swmmModel.allNodeIDs.isEmpty {
                        self.state.projectCRS = KMLImporter.suggestedUTM(for: GeoCoordinate(latitude: c.latitude, longitude: c.longitude))
                    }
                }
            }
        }
    }

    private func fitMapToSWMM() {
        let tf = CoordinateTransform(crs: state.projectCRS)
        if state.swmmModel.allNodeIDs.isEmpty {
            mapPosition = .region(MKCoordinateRegion(center: CLLocationCoordinate2D(latitude: 39.9208, longitude: 32.8541), span: MKCoordinateSpan(latitudeDelta: 0.04, longitudeDelta: 0.04)))
            return
        }
        let b = state.swmmModel.computedBounds
        let sw = tf.toWGS84(Point2D(x: b.minX, y: b.minY))
        let ne = tf.toWGS84(Point2D(x: b.maxX, y: b.maxY))
        mapPosition = .region(MKCoordinateRegion(
            center: CLLocationCoordinate2D(latitude: (sw.latitude + ne.latitude) / 2, longitude: (sw.longitude + ne.longitude) / 2),
            span: MKCoordinateSpan(latitudeDelta: max(0.002, abs(ne.latitude - sw.latitude) * 1.4), longitudeDelta: max(0.002, abs(ne.longitude - sw.longitude) * 1.4))
        ))
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.15) {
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
        let dark = opts.darkCanvasBackground || state.mapUnderlayMode == .hybrid || state.mapUnderlayMode == .satellite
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

            // 1. Conduits
            for c in m.conduits {
                guard let p1 = pt(c.fromNode), let p2 = pt(c.toNode) else { continue }
                let verts: [CGPoint] = isGeo
                    ? (projVerts[c.id] ?? [])
                    : c.vertices.map { CGPoint(x: t.ox + $0.x * t.s, y: t.oy - $0.y * t.s) }
                let allPts = [p1] + verts + [p2]
                var path = Path()
                path.move(to: allPts[0])
                for p in allPts.dropFirst() { path.addLine(to: p) }
                let col: Color = {
                    if let res, res.succeeded, let v = res.linkValue(id: c.id, parameter: state.swmmLinkParam, period: period) {
                        let rgb = RGBColor.colorForValue(state.swmmLinkParam == .flow ? abs(v) : v, min: lRange.min, max: lRange.max)
                        return Color(red: Double(rgb.r) / 255, green: Double(rgb.g) / 255, blue: Double(rgb.b) / 255)
                    }
                    return dark ? .teal : Color(red: 0.15, green: 0.45, blue: 0.45)
                }()
                if sel == SWMMSelection(kind: .conduit, id: c.id) {
                    ctx.stroke(path, with: .color(.accentColor.opacity(0.45)), lineWidth: lw + 6)
                }
                ctx.stroke(path, with: .color(col), lineWidth: lw + 0.5)
                if opts.showLinkIDs {
                    let mid = CGPoint(x: (p1.x + p2.x) / 2, y: (p1.y + p2.y) / 2 - 10)
                    ctx.draw(Text(c.id).font(.system(size: opts.fontSize - 1, weight: .medium, design: .monospaced)).foregroundColor(textColor), at: mid)
                }
            }

            // 2. Pumps
            for p in m.pumps {
                guard let p1 = pt(p.fromNode), let p2 = pt(p.toNode) else { continue }
                var path = Path(); path.move(to: p1); path.addLine(to: p2)
                if sel == SWMMSelection(kind: .pump, id: p.id) {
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
                if sel == SWMMSelection(kind: .orifice, id: o.id) {
                    ctx.stroke(path, with: .color(.accentColor.opacity(0.45)), lineWidth: 8)
                }
                ctx.stroke(path, with: .color(.purple), lineWidth: lw + 0.8)
            }
            for w in m.weirs {
                guard let p1 = pt(w.fromNode), let p2 = pt(w.toNode) else { continue }
                var path = Path(); path.move(to: p1); path.addLine(to: p2)
                if sel == SWMMSelection(kind: .weir, id: w.id) {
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
                if sel == SWMMSelection(kind: .junction, id: j.id) {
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
            }

            // 6. Storage Units
            for st in m.storages {
                guard let sp = pt(st.id) else { continue }
                let sz: CGFloat = nodeR + 4
                let rect = CGRect(x: sp.x - sz, y: sp.y - sz, width: sz * 2, height: sz * 2)
                if sel == SWMMSelection(kind: .storage, id: st.id) {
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
                if sel == SWMMSelection(kind: .outfall, id: o.id) {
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
            if let hit = hitTestNode(at: loc, size: size, geoProjector: geoProjector) {
                state.swmmSelection = hit
            } else if let hitL = hitTestLink(at: loc, size: size, geoProjector: geoProjector) {
                state.swmmSelection = hitL
            } else {
                state.swmmSelection = nil
            }
        case .addJunction:
            let id = state.swmmModel.nextID(for: .junction)
            state.mutateSWMM { $0.junctions.append(SWMMJunction(id: id, x: worldPt.x, y: worldPt.y)) }
            state.swmmSelection = SWMMSelection(kind: .junction, id: id)
            if let geo, state.autoFetchElevationOnMap {
                Task {
                    if let m = try? await ElevationService().fetchElevationMeters(for: geo) {
                        await MainActor.run {
                            if let idx = state.swmmModel.junctions.firstIndex(where: { $0.id == id }) {
                                state.swmmModel.junctions[idx].invertElev = (m * 100).rounded() / 100.0
                            }
                        }
                    }
                }
            }
        case .addReservoir:
            let id = state.swmmModel.nextID(for: .outfall)
            state.mutateSWMM { $0.outfalls.append(SWMMOutfall(id: id, x: worldPt.x, y: worldPt.y)) }
            state.swmmSelection = SWMMSelection(kind: .outfall, id: id)
            if let geo, state.autoFetchElevationOnMap {
                Task {
                    if let m = try? await ElevationService().fetchElevationMeters(for: geo) {
                        await MainActor.run {
                            if let idx = state.swmmModel.outfalls.firstIndex(where: { $0.id == id }) {
                                state.swmmModel.outfalls[idx].invertElev = (m * 100).rounded() / 100.0
                            }
                        }
                    }
                }
            }
        case .addTank:
            let id = state.swmmModel.nextID(for: .storage)
            state.mutateSWMM { $0.storages.append(SWMMStorage(id: id, x: worldPt.x, y: worldPt.y)) }
            state.swmmSelection = SWMMSelection(kind: .storage, id: id)
            if let geo, state.autoFetchElevationOnMap {
                Task {
                    if let m = try? await ElevationService().fetchElevationMeters(for: geo) {
                        await MainActor.run {
                            if let idx = state.swmmModel.storages.firstIndex(where: { $0.id == id }) {
                                state.swmmModel.storages[idx].invertElev = (m * 100).rounded() / 100.0
                            }
                        }
                    }
                }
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
                                len = max(1.0, (KMLImporter.haversineMeters(tf.toWGS84(p1), tf.toWGS84(p2)) * 100).rounded() / 100.0)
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
        func hitSeg(_ from: String, _ to: String) -> Bool {
            guard let p1 = state.swmmModel.nodeCoordinate(from).flatMap(mapP),
                  let p2 = state.swmmModel.nodeCoordinate(to).flatMap(mapP) else { return false }
            let dx = p2.x - p1.x, dy = p2.y - p1.y, len2 = dx * dx + dy * dy
            let t = len2 > 1e-6 ? max(0, min(1, ((pt.x - p1.x) * dx + (pt.y - p1.y) * dy) / len2)) : 0
            return hypot(pt.x - (p1.x + t * dx), pt.y - (p1.y + t * dy)) <= 9
        }
        for c in state.swmmModel.conduits where hitSeg(c.fromNode, c.toNode) { return SWMMSelection(kind: .conduit, id: c.id) }
        for p in state.swmmModel.pumps where hitSeg(p.fromNode, p.toNode) { return SWMMSelection(kind: .pump, id: p.id) }
        for o in state.swmmModel.orifices where hitSeg(o.fromNode, o.toNode) { return SWMMSelection(kind: .orifice, id: o.id) }
        for w in state.swmmModel.weirs where hitSeg(w.fromNode, w.toNode) { return SWMMSelection(kind: .weir, id: w.id) }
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
        return nil
    }

    private func registerSnapshotCapture(size: CGSize) {
        state.captureCanvasPNG = {
            let snapView = ZStack {
                (state.mapOptions.darkCanvasBackground ? Color(red: 0.09, green: 0.11, blue: 0.14) : Color.white)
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
        VStack(alignment: .leading, spacing: 3) {
            Text(title).font(.system(size: 10.5, weight: .bold))
            HStack(spacing: 4) {
                Text(String(format: "%.2f", minVal)).font(.system(size: 9.5, design: .monospaced))
                LinearGradient(colors: [.blue, .cyan, .green, .yellow, .red], startPoint: .leading, endPoint: .trailing)
                    .frame(width: 80, height: 8)
                    .clipShape(RoundedRectangle(cornerRadius: 2))
                Text(String(format: "%.2f", maxVal)).font(.system(size: 9.5, design: .monospaced))
            }
        }
        .padding(7)
        .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: 6))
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
                            }
                        } label: { Image(systemName: "plus") }.controlSize(.small)

                        Button { state.deleteSelected() } label: { Image(systemName: "minus") }
                            .controlSize(.small)
                            .disabled(state.swmmSelection == nil)

                        Button("Options") { state.activeSheet = .analysisOptions(initialTab: 0) }
                            .controlSize(.mini)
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
                        Toggle("Node IDs", isOn: $state.mapOptions.showNodeIDs).controlSize(.small)
                        Toggle("Link IDs", isOn: $state.mapOptions.showLinkIDs).controlSize(.small)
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
                        Text("\(sel.kind.rawValue) \(sel.id)").font(.headline).frame(maxWidth: .infinity, alignment: .leading)
                        Divider()
                        if sel.kind == .junction, let i = state.swmmModel.junctions.firstIndex(where: { $0.id == sel.id }) {
                            swmmNum("X-Coord", value: $state.swmmModel.junctions[i].x)
                            swmmNum("Y-Coord", value: $state.swmmModel.junctions[i].y)
                            swmmNum("Invert Elev", value: $state.swmmModel.junctions[i].invertElev)
                            swmmNum("Max Depth", value: $state.swmmModel.junctions[i].maxDepth)
                            swmmNum("Init Depth", value: $state.swmmModel.junctions[i].initDepth)
                            swmmNum("Surcharge Depth", value: $state.swmmModel.junctions[i].surchargeDepth)
                            swmmNum("Ponded Area", value: $state.swmmModel.junctions[i].pondedArea)
                            swmmNum("Base Inflow", value: $state.swmmModel.junctions[i].baseInflow)
                        } else if sel.kind == .outfall, let i = state.swmmModel.outfalls.firstIndex(where: { $0.id == sel.id }) {
                            swmmNum("X-Coord", value: $state.swmmModel.outfalls[i].x)
                            swmmNum("Y-Coord", value: $state.swmmModel.outfalls[i].y)
                            swmmNum("Invert Elev", value: $state.swmmModel.outfalls[i].invertElev)
                            Picker("Outfall Type", selection: $state.swmmModel.outfalls[i].outfallType) {
                                ForEach(SWMMOutfallType.allCases) { t in Text(t.rawValue).tag(t) }
                            }
                            if state.swmmModel.outfalls[i].outfallType == .fixed {
                                swmmNum("Fixed Stage", value: $state.swmmModel.outfalls[i].fixedStage)
                            }
                            Toggle("Tide Gate", isOn: $state.swmmModel.outfalls[i].gated).controlSize(.small)
                        } else if sel.kind == .storage, let i = state.swmmModel.storages.firstIndex(where: { $0.id == sel.id }) {
                            swmmNum("X-Coord", value: $state.swmmModel.storages[i].x)
                            swmmNum("Y-Coord", value: $state.swmmModel.storages[i].y)
                            swmmNum("Invert Elev", value: $state.swmmModel.storages[i].invertElev)
                            swmmNum("Max Depth", value: $state.swmmModel.storages[i].maxDepth)
                            swmmNum("Init Depth", value: $state.swmmModel.storages[i].initDepth)
                            swmmNum("Area Coeff A", value: $state.swmmModel.storages[i].coeffA)
                            swmmNum("Exponent B", value: $state.swmmModel.storages[i].expB)
                            swmmNum("Constant C", value: $state.swmmModel.storages[i].constC)
                        } else if sel.kind == .conduit, let i = state.swmmModel.conduits.firstIndex(where: { $0.id == sel.id }) {
                            swmmRead("From Node", state.swmmModel.conduits[i].fromNode)
                            swmmRead("To Node", state.swmmModel.conduits[i].toNode)
                            swmmNum("Length", value: $state.swmmModel.conduits[i].length)
                            swmmNum("Manning n", value: $state.swmmModel.conduits[i].roughness)
                            swmmNum("Inlet Offset", value: $state.swmmModel.conduits[i].inOffset)
                            swmmNum("Outlet Offset", value: $state.swmmModel.conduits[i].outOffset)
                            swmmNum("Diameter / H", value: $state.swmmModel.conduits[i].geom1)
                            Picker("Shape", selection: $state.swmmModel.conduits[i].shape) {
                                ForEach(SWMMConduitShape.allCases) { s in Text(s.rawValue).tag(s) }
                            }
                        } else if sel.kind == .pump, let i = state.swmmModel.pumps.firstIndex(where: { $0.id == sel.id }) {
                            swmmRead("From Node", state.swmmModel.pumps[i].fromNode)
                            swmmRead("To Node", state.swmmModel.pumps[i].toNode)
                            swmmText("Pump Curve", text: $state.swmmModel.pumps[i].curveName)
                            swmmText("Initial Status", text: $state.swmmModel.pumps[i].initialStatus)
                            swmmNum("Startup Depth", value: $state.swmmModel.pumps[i].startupDepth)
                            swmmNum("Shutoff Depth", value: $state.swmmModel.pumps[i].shutoffDepth)
                        } else if sel.kind == .orifice, let i = state.swmmModel.orifices.firstIndex(where: { $0.id == sel.id }) {
                            swmmRead("From Node", state.swmmModel.orifices[i].fromNode)
                            swmmRead("To Node", state.swmmModel.orifices[i].toNode)
                            swmmText("Orifice Type", text: $state.swmmModel.orifices[i].type)
                            swmmNum("Offset", value: $state.swmmModel.orifices[i].offset)
                            swmmNum("Discharge Coeff", value: $state.swmmModel.orifices[i].dischargeCoeff)
                            swmmNum("Opening Height", value: $state.swmmModel.orifices[i].geom1)
                        } else if sel.kind == .weir, let i = state.swmmModel.weirs.firstIndex(where: { $0.id == sel.id }) {
                            swmmRead("From Node", state.swmmModel.weirs[i].fromNode)
                            swmmRead("To Node", state.swmmModel.weirs[i].toNode)
                            swmmText("Weir Type", text: $state.swmmModel.weirs[i].type)
                            swmmNum("Crest Height", value: $state.swmmModel.weirs[i].crestHeight)
                            swmmNum("Discharge Coeff", value: $state.swmmModel.weirs[i].dischargeCoeff)
                            swmmNum("Opening Height", value: $state.swmmModel.weirs[i].geom1)
                            swmmNum("Weir Length", value: $state.swmmModel.weirs[i].geom2)
                        }

                        if let res = state.swmmResults, res.succeeded {
                            Divider()
                            if sel.kind.isNode {
                                ForEach(SWMMNodeParameter.allCases) { p in
                                    let v = res.nodeValue(id: sel.id, parameter: p, period: state.currentPeriod) ?? 0
                                    HStack {
                                        Text(p.rawValue).font(.caption)
                                        Spacer()
                                        Text(String(format: "%.3f", v)).font(.caption.monospaced()).bold()
                                    }
                                    .padding(4).background(Color.yellow.opacity(0.15), in: RoundedRectangle(cornerRadius: 4))
                                }
                            } else {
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
                    Text("Select a Manhole, Outfall, Storage Unit, or Conduit to edit properties.")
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
                state.swmmSelection = SWMMSelection(kind: kind, id: id)
                if let pt = state.swmmModel.nodeCoordinate(id) { state.centerOnWorldPoint = pt }
            }
            .listRowBackground(isSel ? Color.accentColor.opacity(0.22) : Color.clear)
    }

    private func swmmNum(_ label: String, value: Binding<Double>) -> some View {
        HStack {
            Text(label).font(.caption).foregroundStyle(.secondary).frame(width: 105, alignment: .leading)
            TextField("", value: value, format: .number).textFieldStyle(.roundedBorder).controlSize(.small)
        }
    }

    private func swmmText(_ label: String, text: Binding<String>) -> some View {
        HStack {
            Text(label).font(.caption).foregroundStyle(.secondary).frame(width: 105, alignment: .leading)
            TextField("", text: text).textFieldStyle(.roundedBorder).controlSize(.small)
        }
    }

    private func swmmRead(_ label: String, _ value: String) -> some View {
        HStack {
            Text(label).font(.caption).foregroundStyle(.secondary).frame(width: 105, alignment: .leading)
            Text(value).font(.caption.monospaced()).frame(maxWidth: .infinity, alignment: .leading)
        }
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
            }
            .padding()
        }
        .frame(width: 520, height: 420)
    }
}
