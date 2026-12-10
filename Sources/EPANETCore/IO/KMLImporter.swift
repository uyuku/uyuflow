import Foundation

public struct KMLImportOptions: Sendable {
    public var targetCRS: CRSDefinition? // nil = auto-detect UTM zone from centroid
    public var flowUnits: FlowUnit = .lps
    public var headlossFormula: HeadlossFormula = .hw
    public var defaultDiameter: Double = 150.0 // mm (SI) or in (US)
    public var defaultRoughness: Double = 130.0
    public var snapToleranceMeters: Double = 1.5
    public var mergeIntoExisting: Bool = false

    public init(
        targetCRS: CRSDefinition? = nil,
        flowUnits: FlowUnit = .lps,
        headlossFormula: HeadlossFormula = .hw,
        defaultDiameter: Double = 150.0,
        defaultRoughness: Double = 130.0,
        snapToleranceMeters: Double = 1.5,
        mergeIntoExisting: Bool = false
    ) {
        self.targetCRS = targetCRS
        self.flowUnits = flowUnits
        self.headlossFormula = headlossFormula
        self.defaultDiameter = defaultDiameter
        self.defaultRoughness = defaultRoughness
        self.snapToleranceMeters = snapToleranceMeters
        self.mergeIntoExisting = mergeIntoExisting
    }
}

public struct KMLImportPreview: Sendable {
    public let pointCount: Int
    public let lineCount: Int
    public let suggestedCRS: CRSDefinition
    public let centroid: GeoCoordinate
}

public enum KMLImportError: LocalizedError {
    case invalidFile(String)
    case emptyGeometry

    public var errorDescription: String? {
        switch self {
        case .invalidFile(let msg): return "Invalid KML/KMZ file: \(msg)"
        case .emptyGeometry: return "No Point or LineString placemarks were found in the KML/KMZ file."
        }
    }
}

/// Imports Google Earth `.kml` and `.kmz` files into an EPANET `NetworkModel`.
public struct KMLImporter: Sendable {
    public init() {}

    public func inspect(url: URL) throws -> KMLImportPreview {
        let kmlData = try loadKMLData(from: url)
        let parsed = try parseXML(data: kmlData)
        let allCoords = parsed.points.map(\.coord.geo) + parsed.lines.flatMap { $0.coords.map(\.geo) }
        guard !allCoords.isEmpty else { throw KMLImportError.emptyGeometry }
        let avgLat = allCoords.map(\.latitude).reduce(0, +) / Double(allCoords.count)
        let avgLon = allCoords.map(\.longitude).reduce(0, +) / Double(allCoords.count)
        let centroid = GeoCoordinate(latitude: avgLat, longitude: avgLon)
        return KMLImportPreview(
            pointCount: parsed.points.count,
            lineCount: parsed.lines.count,
            suggestedCRS: Self.suggestedUTM(for: centroid),
            centroid: centroid
        )
    }

    public func importFile(
        url: URL,
        options: KMLImportOptions,
        existingModel: NetworkModel? = nil
    ) throws -> (model: NetworkModel, crs: CRSDefinition) {
        let kmlData = try loadKMLData(from: url)
        let parsed = try parseXML(data: kmlData)
        let allCoords = parsed.points.map(\.coord.geo) + parsed.lines.flatMap { $0.coords.map(\.geo) }
        guard !allCoords.isEmpty else { throw KMLImportError.emptyGeometry }

        let avgLat = allCoords.map(\.latitude).reduce(0, +) / Double(allCoords.count)
        let avgLon = allCoords.map(\.longitude).reduce(0, +) / Double(allCoords.count)
        let centroid = GeoCoordinate(latitude: avgLat, longitude: avgLon)
        let crs = options.targetCRS ?? Self.suggestedUTM(for: centroid)
        let tf = CoordinateTransform(crs: crs)

        var model: NetworkModel
        if options.mergeIntoExisting, let existing = existingModel {
            model = existing
        } else {
            model = NetworkModel.emptyProject()
            model.title = ["Imported from \(url.lastPathComponent)"]
            model.hydraulics.flowUnits = options.flowUnits
            model.hydraulics.headlossFormula = options.headlossFormula
            model.defaults.flowUnits = options.flowUnits
            model.defaults.headlossFormula = options.headlossFormula
            model.defaults.pipeDiameter = options.defaultDiameter
            model.defaults.pipeRoughness = options.defaultRoughness
            model.defaults.autoLength = true
        }

        model.backdrop.units = (crs == .wgs84) ? .degrees : .meters

        // Track existing + newly created nodes with their WGS84 coordinates for endpoint snapping
        var nodeGeoList: [(id: String, geo: GeoCoordinate)] = []
        if options.mergeIntoExisting {
            for j in model.junctions { nodeGeoList.append((j.id, tf.toWGS84(Point2D(x: j.x, y: j.y)))) }
            for r in model.reservoirs { nodeGeoList.append((r.id, tf.toWGS84(Point2D(x: r.x, y: r.y)))) }
            for t in model.tanks { nodeGeoList.append((t.id, tf.toWGS84(Point2D(x: t.x, y: t.y)))) }
        }

        var usedNodeIDs = Set(model.allNodeIDs)
        var usedLinkIDs = Set(model.allLinkIDs)
        // KML altitudes are metres; EPANET elevations follow the project's unit system.
        let elevScale = model.hydraulics.flowUnits.isSI ? 1.0 : 3.280839895

        func uniqueID(preferred: String, fallbackPrefix: String, used: inout Set<String>) -> String {
            let clean = preferred
                .trimmingCharacters(in: .whitespacesAndNewlines)
                .replacingOccurrences(of: " ", with: "_")
                .replacingOccurrences(of: ";", with: "_")
                .replacingOccurrences(of: "\"", with: "_")
                .replacingOccurrences(of: "\t", with: "_")
            if !clean.isEmpty && clean.count <= 30 && !used.contains(clean) {
                used.insert(clean)
                return clean
            }
            var n = 1
            while used.contains("\(fallbackPrefix)\(n)") { n += 1 }
            let id = "\(fallbackPrefix)\(n)"
            used.insert(id)
            return id
        }

        func findSnapNode(near geo: GeoCoordinate) -> String? {
            var bestID: String? = nil
            var bestDist = options.snapToleranceMeters
            for item in nodeGeoList {
                let d = Self.haversineMeters(item.geo, geo)
                if d <= bestDist {
                    bestDist = d
                    bestID = item.id
                }
            }
            return bestID
        }

        // 1. Import Point placemarks -> Junctions / Tanks / Reservoirs
        for pt in parsed.points {
            let projected = tf.fromWGS84(pt.coord.geo)
            let hint = (pt.folder + " " + pt.name).lowercased()
            if hint.contains("reservoir") || hint.contains("source") || hint.contains("kaynak") {
                let id = uniqueID(preferred: pt.name, fallbackPrefix: "R-", used: &usedNodeIDs)
                let r = Reservoir(
                    id: id,
                    x: projected.x,
                    y: projected.y,
                    totalHead: pt.coord.altitude != 0 ? pt.coord.altitude * elevScale : 100.0
                )
                model.reservoirs.append(r)
                nodeGeoList.append((id, pt.coord.geo))
            } else if hint.contains("tank") || hint.contains("depo") {
                let id = uniqueID(preferred: pt.name, fallbackPrefix: "T-", used: &usedNodeIDs)
                let t = Tank(
                    id: id,
                    x: projected.x,
                    y: projected.y,
                    elevation: pt.coord.altitude * elevScale,
                    initLevel: 3.0,
                    minLevel: 0.0,
                    maxLevel: 6.0,
                    diameter: 12.0
                )
                model.tanks.append(t)
                nodeGeoList.append((id, pt.coord.geo))
            } else {
                let id = uniqueID(preferred: pt.name, fallbackPrefix: "J-", used: &usedNodeIDs)
                let j = Junction(
                    id: id,
                    x: projected.x,
                    y: projected.y,
                    elevation: pt.coord.altitude * elevScale,
                    baseDemand: 0.0
                )
                model.junctions.append(j)
                nodeGeoList.append((id, pt.coord.geo))
            }
        }

        // 2. Import LineString placemarks -> Pipes (snapping endpoints to nodes)
        for line in parsed.lines where line.coords.count >= 2 {
            let startGeo = line.coords.first!
            let endGeo = line.coords.last!

            let startID: String
            if let snapped = findSnapNode(near: startGeo.geo) {
                startID = snapped
            } else {
                startID = uniqueID(preferred: "", fallbackPrefix: "J-", used: &usedNodeIDs)
                let proj = tf.fromWGS84(startGeo.geo)
                model.junctions.append(Junction(id: startID, x: proj.x, y: proj.y, elevation: startGeo.altitude * elevScale))
                nodeGeoList.append((startID, startGeo.geo))
            }

            let endID: String
            if let snapped = findSnapNode(near: endGeo.geo), snapped != startID {
                endID = snapped
            } else {
                endID = uniqueID(preferred: "", fallbackPrefix: "J-", used: &usedNodeIDs)
                let proj = tf.fromWGS84(endGeo.geo)
                model.junctions.append(Junction(id: endID, x: proj.x, y: proj.y, elevation: endGeo.altitude * elevScale))
                nodeGeoList.append((endID, endGeo.geo))
            }

            // Intermediate bend vertices
            let midVerts: [Point2D] = line.coords.dropFirst().dropLast().map { tf.fromWGS84($0.geo) }

            // True geodesic pipe length
            var meters = 0.0
            for i in 0..<(line.coords.count - 1) {
                meters += Self.haversineMeters(line.coords[i], line.coords[i + 1])
            }
            let lengthInUnits = options.flowUnits.isSI ? max(1.0, meters) : max(1.0, meters * 3.280839895)

            let pipeID = uniqueID(preferred: line.name, fallbackPrefix: "P-", used: &usedLinkIDs)
            let pipe = Pipe(
                id: pipeID,
                startNode: startID,
                endNode: endID,
                vertices: midVerts,
                length: (lengthInUnits * 100).rounded() / 100.0,
                diameter: options.defaultDiameter,
                roughness: options.defaultRoughness
            )
            model.pipes.append(pipe)
        }

        model.backdrop.dimensions = model.computedBounds
        return (model, crs)
    }

    /// Imports Google Earth `.kml` / `.kmz` directly into a `SWMMModel` (Manholes, Outfall, Gravity Conduits).
    public func importToSWMM(
        url: URL,
        targetCRS: CRSDefinition? = nil,
        flowUnits: SWMMFlowUnits = .lps,
        defaultDiameter: Double = 0.4,
        defaultRoughness: Double = 0.013,
        snapToleranceMeters: Double = 1.5
    ) throws -> (model: SWMMModel, crs: CRSDefinition) {
        let epanetOpts = KMLImportOptions(
            targetCRS: targetCRS,
            flowUnits: flowUnits.isSI ? .lps : .gpm,
            defaultDiameter: defaultDiameter,
            defaultRoughness: defaultRoughness,
            snapToleranceMeters: snapToleranceMeters
        )
        let (ep, crs) = try importFile(url: url, options: epanetOpts)
        var swmm = SWMMModel()
        swmm.title = ["Imported from \(url.lastPathComponent) (SWMM 5)"]
        swmm.options.flowUnits = flowUnits
        swmm.options.routingModel = .dynwave
        swmm.defaultDiameter = defaultDiameter
        swmm.defaultRoughness = defaultRoughness

        // Convert nodes to SWMM Junctions (Manholes); pick terminal node with no outgoing pipe (or lowest) as Outfall
        let startNodeSet = Set(ep.pipes.map(\.startNode))
        let outfallCandidateID: String? = {
            if let r = ep.reservoirs.first { return r.id }
            let terminals = ep.junctions.filter { !startNodeSet.contains($0.id) }
            if let lowestTerminal = terminals.min(by: { $0.elevation < $1.elevation }) { return lowestTerminal.id }
            return ep.junctions.last?.id
        }()

        for j in ep.junctions {
            if j.id == outfallCandidateID {
                swmm.outfalls.append(SWMMOutfall(id: j.id, x: j.x, y: j.y, invertElev: j.elevation, outfallType: .free))
            } else {
                swmm.junctions.append(SWMMJunction(id: j.id, x: j.x, y: j.y, invertElev: j.elevation, maxDepth: 3.0))
            }
        }
        for r in ep.reservoirs {
            if r.id == outfallCandidateID {
                swmm.outfalls.append(SWMMOutfall(id: r.id, x: r.x, y: r.y, invertElev: r.totalHead, outfallType: .free))
            } else {
                swmm.junctions.append(SWMMJunction(id: r.id, x: r.x, y: r.y, invertElev: r.totalHead, maxDepth: 3.0))
            }
        }
        for t in ep.tanks {
            swmm.storages.append(SWMMStorage(id: t.id, x: t.x, y: t.y, invertElev: t.elevation, maxDepth: max(3.0, t.maxLevel)))
        }

        for p in ep.pipes {
            swmm.conduits.append(SWMMConduit(
                id: p.id,
                fromNode: p.startNode,
                toNode: p.endNode,
                vertices: p.vertices,
                length: p.length,
                roughness: defaultRoughness,
                shape: .circular,
                geom1: defaultDiameter
            ))
        }
        return (swmm, crs)
    }

    // MARK: - Helpers

    public static func suggestedUTM(for coord: GeoCoordinate) -> CRSDefinition {
        let zone = max(1, min(60, Int(floor((coord.longitude + 180.0) / 6.0)) + 1))
        return .utm(zone: zone, northern: coord.latitude >= 0)
    }

    public static func haversineMeters(_ a: GeoCoordinate, _ b: GeoCoordinate) -> Double {
        let R = 6_371_000.0
        let lat1 = a.latitude * .pi / 180.0
        let lat2 = b.latitude * .pi / 180.0
        let dLat = (b.latitude - a.latitude) * .pi / 180.0
        let dLon = (b.longitude - a.longitude) * .pi / 180.0
        let h = sin(dLat / 2) * sin(dLat / 2) + cos(lat1) * cos(lat2) * sin(dLon / 2) * sin(dLon / 2)
        return 2.0 * R * asin(min(1.0, sqrt(h)))
    }

    private func loadKMLData(from url: URL) throws -> Data {
        if url.pathExtension.lowercased() == "kmz" {
            // List entries in KMZ archive and extract the first .kml entry
            let listProc = Process()
            listProc.executableURL = URL(fileURLWithPath: "/usr/bin/unzip")
            listProc.arguments = ["-Z1", url.path]
            let listOut = Foundation.Pipe()
            listProc.standardOutput = listOut
            listProc.standardError = Foundation.Pipe()
            try listProc.run()
            listProc.waitUntilExit()
            let entries = String(data: listOut.fileHandleForReading.readDataToEndOfFile(), encoding: .utf8)?
                .components(separatedBy: .newlines)
                .filter { $0.lowercased().hasSuffix(".kml") } ?? []
            guard let targetKML = entries.first(where: { $0.lowercased() == "doc.kml" }) ?? entries.first else {
                throw KMLImportError.invalidFile("No .kml entry found inside KMZ archive.")
            }

            let extractProc = Process()
            extractProc.executableURL = URL(fileURLWithPath: "/usr/bin/unzip")
            extractProc.arguments = ["-p", url.path, targetKML]
            let outPipe = Foundation.Pipe()
            extractProc.standardOutput = outPipe
            extractProc.standardError = Foundation.Pipe()
            try extractProc.run()
            extractProc.waitUntilExit()
            let data = outPipe.fileHandleForReading.readDataToEndOfFile()
            guard !data.isEmpty else { throw KMLImportError.invalidFile("Extracted KML was empty.") }
            return data
        } else {
            return try Data(contentsOf: url)
        }
    }

    private struct RawPoint {
        let name: String
        let folder: String
        let coord: KMLCoord
    }

    private struct RawLine {
        let name: String
        let folder: String
        let coords: [KMLCoord]
    }

    private struct KMLParsed {
        let points: [RawPoint]
        let lines: [RawLine]
    }

    private func parseXML(data: Data) throws -> KMLParsed {
        let delegate = KMLXMLDelegate()
        let parser = XMLParser(data: data)
        parser.delegate = delegate
        guard parser.parse() else {
            throw KMLImportError.invalidFile(parser.parserError?.localizedDescription ?? "Malformed XML")
        }
        return KMLParsed(points: delegate.points, lines: delegate.lines)
    }

    private final class KMLXMLDelegate: NSObject, XMLParserDelegate {
        var points: [RawPoint] = []
        var lines: [RawLine] = []

        private var elementStack: [String] = []
        private var folderStack: [String] = []
        private var currentText: String = ""
        private var placemarkName: String = ""
        private var inPlacemark: Bool = false
        private var inPoint: Bool = false
        private var inLineString: Bool = false

        func parser(_ parser: XMLParser, didStartElement elementName: String, namespaceURI: String?, qualifiedName qName: String?, attributes attributeDict: [String: String] = [:]) {
            let local = elementName.components(separatedBy: ":").last ?? elementName
            elementStack.append(local)
            currentText = ""

            if local == "Folder" {
                folderStack.append("")
            } else if local == "Placemark" {
                inPlacemark = true
                placemarkName = ""
            } else if local == "Point" {
                inPoint = true
            } else if local == "LineString" {
                inLineString = true
            }
        }

        func parser(_ parser: XMLParser, foundCharacters string: String) {
            currentText += string
        }

        func parser(_ parser: XMLParser, didEndElement elementName: String, namespaceURI: String?, qualifiedName qName: String?) {
            let local = elementName.components(separatedBy: ":").last ?? elementName
            let trimmed = currentText.trimmingCharacters(in: .whitespacesAndNewlines)

            if local == "name" {
                if inPlacemark {
                    placemarkName = trimmed
                } else if !folderStack.isEmpty && elementStack.dropLast().last == "Folder" {
                    folderStack[folderStack.count - 1] = trimmed
                }
            } else if local == "coordinates" && inPlacemark {
                let coords = parseCoordinatesList(trimmed)
                let folderName = folderStack.last(where: { !$0.isEmpty }) ?? ""
                if inPoint, let first = coords.first {
                    points.append(RawPoint(name: placemarkName, folder: folderName, coord: first))
                } else if inLineString, coords.count >= 2 {
                    lines.append(RawLine(name: placemarkName, folder: folderName, coords: coords))
                }
            } else if local == "Point" {
                inPoint = false
            } else if local == "LineString" {
                inLineString = false
            } else if local == "Placemark" {
                inPlacemark = false
            } else if local == "Folder" && !folderStack.isEmpty {
                folderStack.removeLast()
            }

            if !elementStack.isEmpty { elementStack.removeLast() }
            currentText = ""
        }

        private func parseCoordinatesList(_ text: String) -> [KMLCoord] {
            text.split(whereSeparator: { $0.isWhitespace }).compactMap { tuple in
                let parts = tuple.split(separator: ",")
                guard parts.count >= 2,
                      let lon = Double(parts[0]),
                      let lat = Double(parts[1]) else { return nil }
                let alt = parts.count >= 3 ? (Double(parts[2]) ?? 0.0) : 0.0
                return KMLCoord(latitude: lat, longitude: lon, altitude: alt)
            }
        }
    }
}

private struct KMLCoord {
    let latitude: Double
    let longitude: Double
    let altitude: Double

    var geo: GeoCoordinate {
        GeoCoordinate(latitude: latitude, longitude: longitude)
    }
}

private extension KMLImporter {
    static func haversineMeters(_ a: KMLCoord, _ b: KMLCoord) -> Double {
        haversineMeters(
            GeoCoordinate(latitude: a.latitude, longitude: a.longitude),
            GeoCoordinate(latitude: b.latitude, longitude: b.longitude)
        )
    }
}

private extension Junction {
    init(id: String, x: Double, y: Double, elevation: Double) {
        self.init(id: id, x: x, y: y, elevation: elevation, baseDemand: 0.0)
    }
}
