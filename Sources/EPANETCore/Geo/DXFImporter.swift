import Foundation

// MARK: - DXF Import Errors

public enum DXFImportError: LocalizedError, Sendable {
    case binaryDXFNotSupported
    case emptyOrInvalidFile
    case noEntitiesSelected

    public var errorDescription: String? {
        switch self {
        case .binaryDXFNotSupported:
            return "Binary DXF files are not supported. Save the drawing as ASCII DXF (e.g. AutoCAD R2000/2018 ASCII DXF) and try again."
        case .emptyOrInvalidFile:
            return "The selected DXF file does not contain a valid ENTITIES section."
        case .noEntitiesSelected:
            return "No eligible geometry was found on the selected layer(s)."
        }
    }
}

// MARK: - Parsed DXF Entities & Preview

public struct DXFPolylineEntity: Sendable {
    public var layer: String
    public var points: [Point2D]
    public var isClosed: Bool

    public init(layer: String, points: [Point2D], isClosed: Bool) {
        self.layer = layer
        self.points = points
        self.isClosed = isClosed
    }
}

public struct DXFPointEntity: Sendable {
    public var layer: String
    public var center: Point2D
    public var radius: Double

    public init(layer: String, center: Point2D, radius: Double = 0) {
        self.layer = layer
        self.center = center
        self.radius = radius
    }
}

public struct DXFTextEntity: Sendable {
    public var layer: String
    public var position: Point2D
    public var text: String

    public init(layer: String, position: Point2D, text: String) {
        self.layer = layer
        self.position = position
        self.text = text
    }
}

public struct DXFParsedDocument: Sendable {
    public var polylines: [DXFPolylineEntity]
    public var points: [DXFPointEntity]
    public var texts: [DXFTextEntity]

    public init(
        polylines: [DXFPolylineEntity] = [],
        points: [DXFPointEntity] = [],
        texts: [DXFTextEntity] = []
    ) {
        self.polylines = polylines
        self.points = points
        self.texts = texts
    }
}

public struct DXFLayerSummary: Identifiable, Sendable {
    public var id: String { name }
    public var name: String
    public var closedPolygonCount: Int
    public var openPolylineCount: Int
    public var pointCount: Int
    public var textCount: Int

    public var totalEntities: Int {
        closedPolygonCount + openPolylineCount + pointCount + textCount
    }
}

public struct DXFImportPreview: Sendable {
    public var fileName: String
    public var layers: [DXFLayerSummary]
    public var bounds: BoundingBox?
    public var defaultSubcatchmentLayers: Set<String>
    public var defaultPipeLayers: Set<String>
    public var document: DXFParsedDocument
}

// MARK: - Import Options & Result

public struct DXFSubcatchmentImportOptions: Sendable {
    public var selectedLayers: Set<String>
    public var defaultPercentImperv: Double = 40.0
    public var defaultSlopePercent: Double = 1.0
    public var useLabelTextForIDs: Bool = true
    public var autoAssignOutlets: Bool = true

    public init(
        selectedLayers: Set<String>,
        defaultPercentImperv: Double = 40.0,
        defaultSlopePercent: Double = 1.0,
        useLabelTextForIDs: Bool = true,
        autoAssignOutlets: Bool = true
    ) {
        self.selectedLayers = selectedLayers
        self.defaultPercentImperv = defaultPercentImperv
        self.defaultSlopePercent = defaultSlopePercent
        self.useLabelTextForIDs = useLabelTextForIDs
        self.autoAssignOutlets = autoAssignOutlets
    }
}

public struct DXFPipeImportOptions: Sendable {
    public var selectedLayers: Set<String>
    public var snapTolerance: Double = 1.0
    public var defaultDiameterMM: Double = 300.0
    public var defaultRoughness: Double = 0.013

    public init(
        selectedLayers: Set<String>,
        snapTolerance: Double = 1.0,
        defaultDiameterMM: Double = 300.0,
        defaultRoughness: Double = 0.013
    ) {
        self.selectedLayers = selectedLayers
        self.snapTolerance = snapTolerance
        self.defaultDiameterMM = defaultDiameterMM
        self.defaultRoughness = defaultRoughness
    }
}

public struct DXFImportResult: Sendable {
    public var subcatchmentsAdded: Int = 0
    public var nodesAdded: Int = 0
    public var linksAdded: Int = 0
    public var skippedDegenerate: Int = 0
    public var rainGageCreated: Bool = false

    public init() {}
}

// MARK: - Pure-Swift ASCII DXF Importer

public struct DXFImporter: Sendable {
    public init() {}

    /// Reads and inspects an ASCII DXF file from disk.
    public func inspect(url: URL) throws -> DXFImportPreview {
        let data = try Data(contentsOf: url)
        if data.starts(with: Data("AutoCAD Binary DXF".utf8)) {
            throw DXFImportError.binaryDXFNotSupported
        }
        guard let text = String(data: data, encoding: .utf8) ?? String(data: data, encoding: .isoLatin1) else {
            throw DXFImportError.binaryDXFNotSupported
        }
        return try inspect(content: text, fileName: url.lastPathComponent)
    }

    /// Parses ASCII DXF text and produces layer summaries and sensible default selections.
    public func inspect(content: String, fileName: String = "Drawing.dxf") throws -> DXFImportPreview {
        if content.hasPrefix("AutoCAD Binary DXF") {
            throw DXFImportError.binaryDXFNotSupported
        }
        let doc = try parseASCII(content)
        var layerMap: [String: DXFLayerSummary] = [:]

        func touch(_ name: String) -> String {
            let key = name.isEmpty ? "0" : name
            if layerMap[key] == nil {
                layerMap[key] = DXFLayerSummary(name: key, closedPolygonCount: 0, openPolylineCount: 0, pointCount: 0, textCount: 0)
            }
            return key
        }

        var minX = Double.infinity, minY = Double.infinity
        var maxX = -Double.infinity, maxY = -Double.infinity
        func includePt(_ p: Point2D) {
            minX = min(minX, p.x); minY = min(minY, p.y)
            maxX = max(maxX, p.x); maxY = max(maxY, p.y)
        }

        for pl in doc.polylines {
            let key = touch(pl.layer)
            if pl.isClosed && pl.points.count >= 3 {
                layerMap[key]?.closedPolygonCount += 1
            } else if pl.points.count >= 2 {
                layerMap[key]?.openPolylineCount += 1
            }
            for p in pl.points { includePt(p) }
        }
        for pt in doc.points {
            let key = touch(pt.layer)
            layerMap[key]?.pointCount += 1
            includePt(pt.center)
        }
        for t in doc.texts {
            let key = touch(t.layer)
            layerMap[key]?.textCount += 1
            includePt(t.position)
        }

        let sortedLayers = layerMap.values.sorted { a, b in
            if a.name.uppercased() == "UYU_SUBCATCHMENTS" { return true }
            if b.name.uppercased() == "UYU_SUBCATCHMENTS" { return false }
            if a.closedPolygonCount != b.closedPolygonCount { return a.closedPolygonCount > b.closedPolygonCount }
            if a.openPolylineCount != b.openPolylineCount { return a.openPolylineCount > b.openPolylineCount }
            return a.name.localizedCaseInsensitiveCompare(b.name) == .orderedAscending
        }

        let bounds: BoundingBox? = minX.isFinite
            ? BoundingBox(minX: minX, minY: minY, maxX: maxX, maxY: maxY)
            : nil

        // Default subcatchment layer selection
        var defaultSC: Set<String> = []
        if let exact = sortedLayers.first(where: { $0.name.uppercased() == "UYU_SUBCATCHMENTS" && $0.closedPolygonCount > 0 }) {
            defaultSC.insert(exact.name)
        } else {
            let namedMatches = sortedLayers.filter { l in
                guard l.closedPolygonCount > 0 else { return false }
                let u = l.name.uppercased()
                return u.contains("SUBCATCH") || u.contains("CATCHMENT") || u.contains("BASIN") || u.contains("ZONE") || u.contains("WATERSHED")
            }
            if !namedMatches.isEmpty {
                defaultSC = Set(namedMatches.map(\.name))
            } else {
                let excludedPrefixes = ["UYU_TITLE_BLOCK", "UYU_GRID_COORDS", "UYU_RESERVOIRS", "UYU_BLDG_", "UYU_METERS", "UYU_VALVES", "UYU_ISOLATION_VALVES"]
                let fallback = sortedLayers.filter { l in
                    guard l.closedPolygonCount > 0 else { return false }
                    let u = l.name.uppercased()
                    return !excludedPrefixes.contains(where: { u.hasPrefix($0) })
                }
                defaultSC = Set(fallback.map(\.name))
            }
        }

        // Default pipe/conduit layer selection
        var defaultPipes: Set<String> = []
        if let exact = sortedLayers.first(where: { $0.name.uppercased() == "UYU_PIPES_MAINS" && $0.openPolylineCount > 0 }) {
            defaultPipes.insert(exact.name)
        } else {
            let excluded = ["UYU_ROADS", "UYU_GRID_COORDS", "UYU_TITLE_BLOCK", "UYU_SUBCATCHMENT_OUTLETS", "UYU_PIPES_LATERALS", "UYU_HYDRANTS", "UYU_METERS"]
            let fallback = sortedLayers.filter { l in
                guard l.openPolylineCount > 0 else { return false }
                return !excluded.contains(l.name.uppercased())
            }
            defaultPipes = Set(fallback.map(\.name))
        }

        return DXFImportPreview(
            fileName: fileName,
            layers: sortedLayers,
            bounds: bounds,
            defaultSubcatchmentLayers: defaultSC,
            defaultPipeLayers: defaultPipes,
            document: doc
        )
    }

    // MARK: - Import Closed Polygons as SWMM Subcatchments

    public func importSubcatchments(
        from document: DXFParsedDocument,
        into model: inout SWMMModel,
        options: DXFSubcatchmentImportOptions,
        crs: CRSDefinition
    ) -> DXFImportResult {
        var result = DXFImportResult()
        let selectedUpper = Set(options.selectedLayers.map { $0.uppercased() })
        guard !selectedUpper.isEmpty else { return result }

        let hadRainGage = !model.rainGages.isEmpty
        let isSI = model.options.flowUnits.isSI
        let minRawArea = (crs == .wgs84) ? 1e-11 : 1e-3

        // Gather existing subcatchment IDs to prevent collisions
        var usedIDs = Set(model.subcatchments.map { $0.id.uppercased() })

        // Candidate label texts (prefer UYU_SUBCATCHMENT_LABELS or same layer)
        let labelTexts = document.texts

        for pl in document.polylines {
            guard pl.isClosed else { continue }
            guard selectedUpper.contains(pl.layer.uppercased()) else { continue }

            let cleaned = deduplicatePolygonVertices(pl.points)
            guard cleaned.count >= 3 else {
                result.skippedDegenerate += 1
                continue
            }

            let rawArea = SWMMSubcatchment.polygonAreaSquareUnits(cleaned)
            guard rawArea > minRawArea else {
                result.skippedDegenerate += 1
                continue
            }

            let gageID = model.ensureDefaultRainGage()
            if !hadRainGage && !result.rainGageCreated {
                result.rainGageCreated = true
            }

            let centroid = SWMMSubcatchment.polygonCentroid(cleaned) ?? cleaned[0]
            let outletID = options.autoAssignOutlets ? (model.nearestNodeID(to: centroid) ?? "") : ""
            let areaModel = SWMMSubcatchment.computedArea(polygon: cleaned, isSI: isSI, crs: crs)
            let widthModel = SWMMSubcatchment.suggestedWidth(areaInModelUnits: areaModel, isSI: isSI)

            var assignedID: String? = nil
            if options.useLabelTextForIDs {
                if let match = matchLabelID(for: cleaned, layer: pl.layer, texts: labelTexts),
                   !usedIDs.contains(match.uppercased()) {
                    assignedID = match
                }
            }
            let scID = assignedID ?? model.nextID(for: .subcatchment)
            usedIDs.insert(scID.uppercased())

            let sc = SWMMSubcatchment(
                id: scID,
                rainGage: gageID,
                outlet: outletID,
                area: max(0.01, (areaModel * 1000.0).rounded() / 1000.0),
                impervPct: max(0, min(100, options.defaultPercentImperv)),
                width: max(1.0, (widthModel * 10.0).rounded() / 10.0),
                slopePct: max(0.01, options.defaultSlopePercent),
                polygon: cleaned
            )
            model.subcatchments.append(sc)
            result.subcatchmentsAdded += 1
        }

        return result
    }

    // MARK: - Import Open Polylines as SWMM Conduits & Manholes

    public func importSWMMConduits(
        from document: DXFParsedDocument,
        into model: inout SWMMModel,
        options: DXFPipeImportOptions
    ) -> DXFImportResult {
        var result = DXFImportResult()
        let selectedUpper = Set(options.selectedLayers.map { $0.uppercased() })
        guard !selectedUpper.isEmpty else { return result }

        let isSI = model.options.flowUnits.isSI
        let tol = max(1e-4, options.snapTolerance)
        let geom1 = isSI ? (options.defaultDiameterMM / 1000.0) : (options.defaultDiameterMM / 304.8)

        // Track node positions (existing + newly created) for endpoint snapping
        var nodeCoords: [(id: String, pt: Point2D)] = model.nodeCoordinatesMap().map { ($0.key, $0.value) }

        func findOrCreateNode(at pt: Point2D) -> String {
            var bestID: String? = nil
            var bestDist = tol
            for entry in nodeCoords {
                let d = hypot(entry.pt.x - pt.x, entry.pt.y - pt.y)
                if d <= bestDist {
                    bestDist = d
                    bestID = entry.id
                }
            }
            if let existing = bestID { return existing }
            let newID = model.nextID(for: .junction)
            let j = SWMMJunction(id: newID, x: pt.x, y: pt.y, invertElev: 0, maxDepth: isSI ? 3.0 : 10.0)
            model.junctions.append(j)
            nodeCoords.append((newID, pt))
            result.nodesAdded += 1
            return newID
        }

        for pl in document.polylines {
            guard !pl.isClosed, pl.points.count >= 2 else { continue }
            guard selectedUpper.contains(pl.layer.uppercased()) else { continue }

            let pts = deduplicateConsecutivePoints(pl.points)
            guard pts.count >= 2 else {
                result.skippedDegenerate += 1
                continue
            }

            let totalLen = polylineLength(pts)
            guard totalLen > 1e-3 else {
                result.skippedDegenerate += 1
                continue
            }

            let fromID = findOrCreateNode(at: pts.first!)
            let toID = findOrCreateNode(at: pts.last!)
            guard fromID != toID else {
                result.skippedDegenerate += 1
                continue
            }

            let vertices = pts.count > 2 ? Array(pts[1..<(pts.count - 1)]) : []
            let cid = model.nextID(for: .conduit)
            let conduit = SWMMConduit(
                id: cid,
                fromNode: fromID,
                toNode: toID,
                vertices: vertices,
                length: max(1.0, (totalLen * 100.0).rounded() / 100.0),
                roughness: max(0.005, options.defaultRoughness),
                geom1: max(0.05, geom1)
            )
            model.conduits.append(conduit)
            result.linksAdded += 1
        }

        return result
    }

    // MARK: - Import Open Polylines as EPANET Pipes & Junctions

    public func importEPANETPipes(
        from document: DXFParsedDocument,
        into model: inout NetworkModel,
        options: DXFPipeImportOptions
    ) -> DXFImportResult {
        var result = DXFImportResult()
        let selectedUpper = Set(options.selectedLayers.map { $0.uppercased() })
        guard !selectedUpper.isEmpty else { return result }

        let isSI = model.hydraulics.flowUnits.isSI
        let tol = max(1e-4, options.snapTolerance)
        let diam = isSI ? options.defaultDiameterMM : (options.defaultDiameterMM / 25.4)

        var nodeCoords: [(id: String, pt: Point2D)] = model.nodeCoordinatesMap().map { ($0.key, $0.value) }

        func findOrCreateJunction(at pt: Point2D) -> String {
            var bestID: String? = nil
            var bestDist = tol
            for entry in nodeCoords {
                let d = hypot(entry.pt.x - pt.x, entry.pt.y - pt.y)
                if d <= bestDist {
                    bestDist = d
                    bestID = entry.id
                }
            }
            if let existing = bestID { return existing }
            let newID = model.nextID(for: .junction)
            let j = Junction(id: newID, x: pt.x, y: pt.y, elevation: 0, baseDemand: 0)
            model.junctions.append(j)
            nodeCoords.append((newID, pt))
            result.nodesAdded += 1
            return newID
        }

        for pl in document.polylines {
            guard !pl.isClosed, pl.points.count >= 2 else { continue }
            guard selectedUpper.contains(pl.layer.uppercased()) else { continue }

            let pts = deduplicateConsecutivePoints(pl.points)
            guard pts.count >= 2 else {
                result.skippedDegenerate += 1
                continue
            }

            let totalLen = polylineLength(pts)
            guard totalLen > 1e-3 else {
                result.skippedDegenerate += 1
                continue
            }

            let startID = findOrCreateJunction(at: pts.first!)
            let endID = findOrCreateJunction(at: pts.last!)
            guard startID != endID else {
                result.skippedDegenerate += 1
                continue
            }

            let vertices = pts.count > 2 ? Array(pts[1..<(pts.count - 1)]) : []
            let pid = model.nextID(for: .pipe)
            let pipe = Pipe(
                id: pid,
                startNode: startID,
                endNode: endID,
                vertices: vertices,
                length: max(1.0, (totalLen * 100.0).rounded() / 100.0),
                diameter: max(1.0, diam),
                roughness: max(0.001, options.defaultRoughness)
            )
            model.pipes.append(pipe)
            result.linksAdded += 1
        }

        return result
    }

    // MARK: - Low-Level ASCII DXF Parser

    private func parseASCII(_ content: String) throws -> DXFParsedDocument {
        let normalized = content.replacingOccurrences(of: "\r\n", with: "\n").replacingOccurrences(of: "\r", with: "\n")
        let rawLines = normalized.components(separatedBy: "\n")
        guard rawLines.count >= 4 else {
            throw DXFImportError.emptyOrInvalidFile
        }

        var pairs: [(code: Int, value: String)] = []
        pairs.reserveCapacity(rawLines.count / 2)
        var i = 0
        while i + 1 < rawLines.count {
            let codeStr = rawLines[i].trimmingCharacters(in: .whitespaces)
            let valStr = rawLines[i + 1].trimmingCharacters(in: .whitespaces)
            if let code = Int(codeStr) {
                pairs.append((code, valStr))
            }
            i += 2
        }

        // Locate ENTITIES section
        var idx = 0
        var foundEntities = false
        while idx + 1 < pairs.count {
            if pairs[idx].code == 0 && pairs[idx].value.uppercased() == "SECTION" &&
               pairs[idx + 1].code == 2 && pairs[idx + 1].value.uppercased() == "ENTITIES" {
                foundEntities = true
                idx += 2
                break
            }
            idx += 1
        }
        guard foundEntities else {
            throw DXFImportError.emptyOrInvalidFile
        }

        var doc = DXFParsedDocument()

        while idx < pairs.count {
            let p = pairs[idx]
            if p.code == 0 {
                let entityType = p.value.uppercased()
                if entityType == "ENDSEC" || entityType == "EOF" {
                    break
                }
                idx += 1

                switch entityType {
                case "LWPOLYLINE":
                    var layer = "0"
                    var flags = 0
                    var pts: [Point2D] = []
                    var pendingX: Double? = nil
                    while idx < pairs.count && pairs[idx].code != 0 {
                        let (c, v) = pairs[idx]
                        switch c {
                        case 8: layer = v
                        case 70: flags = Int(v) ?? 0
                        case 10: pendingX = Double(v)
                        case 20:
                            if let x = pendingX, let y = Double(v) {
                                pts.append(Point2D(x: x, y: y))
                                pendingX = nil
                            }
                        default: break
                        }
                        idx += 1
                    }
                    if pts.count >= 2 {
                        var isClosed = (flags & 1) != 0
                        if !isClosed && pts.count >= 4 {
                            let first = pts.first!, last = pts.last!
                            if hypot(first.x - last.x, first.y - last.y) < 1e-4 {
                                isClosed = true
                            }
                        }
                        if isClosed && pts.count >= 3 {
                            let first = pts.first!, last = pts.last!
                            if hypot(first.x - last.x, first.y - last.y) < 1e-4 {
                                pts.removeLast()
                            }
                        }
                        doc.polylines.append(DXFPolylineEntity(layer: layer, points: pts, isClosed: isClosed))
                    }

                case "POLYLINE":
                    var layer = "0"
                    var flags = 0
                    var pts: [Point2D] = []
                    while idx < pairs.count && pairs[idx].code != 0 {
                        let (c, v) = pairs[idx]
                        if c == 8 { layer = v }
                        else if c == 70 { flags = Int(v) ?? 0 }
                        idx += 1
                    }
                    // Consume VERTEX entities until SEQEND
                    while idx < pairs.count {
                        if pairs[idx].code == 0 {
                            let sub = pairs[idx].value.uppercased()
                            idx += 1
                            if sub == "SEQEND" {
                                while idx < pairs.count && pairs[idx].code != 0 { idx += 1 }
                                break
                            } else if sub == "VERTEX" {
                                var vx: Double? = nil
                                var vy: Double? = nil
                                while idx < pairs.count && pairs[idx].code != 0 {
                                    let (c, v) = pairs[idx]
                                    if c == 10 { vx = Double(v) }
                                    else if c == 20 { vy = Double(v) }
                                    idx += 1
                                }
                                if let x = vx, let y = vy {
                                    pts.append(Point2D(x: x, y: y))
                                }
                            } else {
                                // Unexpected entity without SEQEND; step back
                                idx -= 1
                                break
                            }
                        } else {
                            idx += 1
                        }
                    }
                    if pts.count >= 2 {
                        var isClosed = (flags & 1) != 0
                        if !isClosed && pts.count >= 4 {
                            let first = pts.first!, last = pts.last!
                            if hypot(first.x - last.x, first.y - last.y) < 1e-4 {
                                isClosed = true
                            }
                        }
                        if isClosed && pts.count >= 3 {
                            let first = pts.first!, last = pts.last!
                            if hypot(first.x - last.x, first.y - last.y) < 1e-4 {
                                pts.removeLast()
                            }
                        }
                        doc.polylines.append(DXFPolylineEntity(layer: layer, points: pts, isClosed: isClosed))
                    }

                case "LINE":
                    var layer = "0"
                    var x1: Double?, y1: Double?, x2: Double?, y2: Double?
                    while idx < pairs.count && pairs[idx].code != 0 {
                        let (c, v) = pairs[idx]
                        switch c {
                        case 8: layer = v
                        case 10: x1 = Double(v)
                        case 20: y1 = Double(v)
                        case 11: x2 = Double(v)
                        case 21: y2 = Double(v)
                        default: break
                        }
                        idx += 1
                    }
                    if let x1, let y1, let x2, let y2 {
                        doc.polylines.append(DXFPolylineEntity(
                            layer: layer,
                            points: [Point2D(x: x1, y: y1), Point2D(x: x2, y: y2)],
                            isClosed: false
                        ))
                    }

                case "CIRCLE", "POINT":
                    var layer = "0"
                    var cx: Double?, cy: Double?
                    var r: Double = 0
                    while idx < pairs.count && pairs[idx].code != 0 {
                        let (c, v) = pairs[idx]
                        switch c {
                        case 8: layer = v
                        case 10: cx = Double(v)
                        case 20: cy = Double(v)
                        case 40: r = Double(v) ?? 0
                        default: break
                        }
                        idx += 1
                    }
                    if let cx, let cy {
                        doc.points.append(DXFPointEntity(layer: layer, center: Point2D(x: cx, y: cy), radius: r))
                    }

                case "TEXT", "MTEXT":
                    var layer = "0"
                    var tx: Double?, ty: Double?
                    var str = ""
                    while idx < pairs.count && pairs[idx].code != 0 {
                        let (c, v) = pairs[idx]
                        switch c {
                        case 8: layer = v
                        case 10: tx = Double(v)
                        case 20: ty = Double(v)
                        case 1: str += v
                        case 3: str = v + str
                        default: break
                        }
                        idx += 1
                    }
                    if let tx, let ty, !str.isEmpty {
                        doc.texts.append(DXFTextEntity(layer: layer, position: Point2D(x: tx, y: ty), text: str))
                    }

                default:
                    while idx < pairs.count && pairs[idx].code != 0 {
                        idx += 1
                    }
                }
            } else {
                idx += 1
            }
        }

        return doc
    }

    // MARK: - Geometry Helpers

    private func deduplicateConsecutivePoints(_ pts: [Point2D]) -> [Point2D] {
        var out: [Point2D] = []
        out.reserveCapacity(pts.count)
        for p in pts {
            if let last = out.last, hypot(last.x - p.x, last.y - p.y) < 1e-6 {
                continue
            }
            out.append(p)
        }
        return out
    }

    private func deduplicatePolygonVertices(_ pts: [Point2D]) -> [Point2D] {
        var out = deduplicateConsecutivePoints(pts)
        if out.count >= 2, let first = out.first, let last = out.last,
           hypot(first.x - last.x, first.y - last.y) < 1e-6 {
            out.removeLast()
        }
        return out
    }

    private func polylineLength(_ pts: [Point2D]) -> Double {
        guard pts.count >= 2 else { return 0 }
        var total = 0.0
        for i in 0..<(pts.count - 1) {
            total += hypot(pts[i + 1].x - pts[i].x, pts[i + 1].y - pts[i].y)
        }
        return total
    }

    private func matchLabelID(for polygon: [Point2D], layer: String, texts: [DXFTextEntity]) -> String? {
        // Prefer labels on UYU_SUBCATCHMENT_LABELS or on the same layer that fall inside the polygon
        let preferred = texts.filter { t in
            let u = t.layer.uppercased()
            return (u == "UYU_SUBCATCHMENT_LABELS" || u == layer.uppercased()) &&
                   SWMMSubcatchment.pointInPolygon(t.position, polygon: polygon)
        }
        let candidates = preferred.isEmpty
            ? texts.filter { SWMMSubcatchment.pointInPolygon($0.position, polygon: polygon) }
            : preferred

        guard let firstText = candidates.first else { return nil }
        var raw = firstText.text.trimmingCharacters(in: .whitespacesAndNewlines)
        // Strip basic AutoCAD MTEXT formatting prefixes such as {\fArial|b0;SC-1}
        if raw.hasPrefix("{"), let semi = raw.firstIndex(of: ";") {
            raw = String(raw[raw.index(after: semi)...]).replacingOccurrences(of: "}", with: "")
        }
        let token = raw
            .split(whereSeparator: { $0.isWhitespace })
            .first
            .map(String.init) ?? ""
        // SWMM IDs must not contain whitespace, semicolons, or quotes and should be <= 31 chars
        let cleaned = token.replacingOccurrences(of: ";", with: "").replacingOccurrences(of: "\"", with: "")
        guard !cleaned.isEmpty, cleaned.count <= 31 else { return nil }
        return cleaned
    }
}
