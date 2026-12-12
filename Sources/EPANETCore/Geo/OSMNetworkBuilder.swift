import Foundation

// MARK: - Map Area Selection Geometry

public enum MapSelectionArea: Sendable, Equatable {
    case rectangle(south: Double, west: Double, north: Double, east: Double)
    case circle(center: GeoCoordinate, radiusMeters: Double)
    case polygon([GeoCoordinate])

    public var displayName: String {
        switch self {
        case .rectangle: return "Rectangle"
        case .circle: return "Circle"
        case .polygon: return "Custom Polygon"
        }
    }

    public func boundingBox() -> (south: Double, west: Double, north: Double, east: Double) {
        switch self {
        case .rectangle(let s, let w, let n, let e):
            return (min(s, n), min(w, e), max(s, n), max(w, e))
        case .circle(let center, let radiusMeters):
            let dLat = radiusMeters / 111_320.0
            let cosLat = max(0.05, cos(center.latitude * .pi / 180.0))
            let dLon = radiusMeters / (111_320.0 * cosLat)
            return (center.latitude - dLat, center.longitude - dLon, center.latitude + dLat, center.longitude + dLon)
        case .polygon(let pts):
            guard !pts.isEmpty else { return (0, 0, 0, 0) }
            let lats = pts.map(\.latitude)
            let lons = pts.map(\.longitude)
            return (lats.min()!, lons.min()!, lats.max()!, lons.max()!)
        }
    }

    public var center: GeoCoordinate {
        switch self {
        case .circle(let c, _):
            return c
        default:
            let b = boundingBox()
            return GeoCoordinate(latitude: (b.south + b.north) / 2.0, longitude: (b.west + b.east) / 2.0)
        }
    }

    public func suggestedUTMCRS() -> CRSDefinition {
        let c = center
        let zone = max(1, min(60, Int(floor((c.longitude + 180.0) / 6.0)) + 1))
        return .utm(zone: zone, northern: c.latitude >= 0)
    }

    public func approxAreaSqKm() -> Double {
        let tf = CoordinateTransform(crs: suggestedUTMCRS())
        switch self {
        case .rectangle(let s, let w, let n, let e):
            let p1 = tf.fromWGS84(GeoCoordinate(latitude: s, longitude: w))
            let p2 = tf.fromWGS84(GeoCoordinate(latitude: n, longitude: e))
            return abs((p2.x - p1.x) * (p2.y - p1.y)) / 1_000_000.0
        case .circle(_, let r):
            return (.pi * r * r) / 1_000_000.0
        case .polygon(let pts):
            guard pts.count >= 3 else { return 0 }
            let utm = pts.map { tf.fromWGS84($0) }
            return OSMNetworkBuilder.polygonArea(utm) / 1_000_000.0
        }
    }

    public func contains(_ coord: GeoCoordinate) -> Bool {
        switch self {
        case .rectangle(let s, let w, let n, let e):
            let minLat = min(s, n), maxLat = max(s, n)
            let minLon = min(w, e), maxLon = max(w, e)
            return coord.latitude >= minLat && coord.latitude <= maxLat &&
                   coord.longitude >= minLon && coord.longitude <= maxLon
        case .circle(let center, let radiusMeters):
            return Self.haversineMeters(center, coord) <= radiusMeters
        case .polygon(let pts):
            guard pts.count >= 3 else { return false }
            var inside = false
            var j = pts.count - 1
            for i in 0..<pts.count {
                let xi = pts[i].longitude, yi = pts[i].latitude
                let xj = pts[j].longitude, yj = pts[j].latitude
                let intersects = ((yi > coord.latitude) != (yj > coord.latitude)) &&
                    (coord.longitude < (xj - xi) * (coord.latitude - yi) / ((yj - yi) == 0 ? 1e-12 : (yj - yi)) + xi)
                if intersects { inside.toggle() }
                j = i
            }
            return inside
        }
    }

    /// Overpass QL spatial filter clause for this area (always POSIX decimal points).
    public func overpassFilterClause() -> String {
        let posix = Locale(identifier: "en_US_POSIX")
        switch self {
        case .rectangle:
            let b = boundingBox()
            return String(format: "(%.6f,%.6f,%.6f,%.6f)", locale: posix, b.south, b.west, b.north, b.east)
        case .circle(let center, let radiusMeters):
            return String(format: "(around:%.1f,%.6f,%.6f)", locale: posix, max(20, radiusMeters), center.latitude, center.longitude)
        case .polygon(let pts):
            let coords = pts.map { String(format: "%.6f %.6f", locale: posix, $0.latitude, $0.longitude) }.joined(separator: " ")
            return "(poly:\"\(coords)\")"
        }
    }

    public static func haversineMeters(_ a: GeoCoordinate, _ b: GeoCoordinate) -> Double {
        let R = 6_371_000.0
        let dLat = (b.latitude - a.latitude) * .pi / 180.0
        let dLon = (b.longitude - a.longitude) * .pi / 180.0
        let lat1 = a.latitude * .pi / 180.0
        let lat2 = b.latitude * .pi / 180.0
        let h = sin(dLat / 2) * sin(dLat / 2) + cos(lat1) * cos(lat2) * sin(dLon / 2) * sin(dLon / 2)
        return 2 * R * asin(min(1.0, sqrt(h)))
    }
}

// MARK: - Extracted OSM Data Models

public struct OSMRoadWay: Identifiable, Sendable {
    public let id: Int64
    public let name: String
    public let highwayType: String
    public let coordinates: [GeoCoordinate]

    public init(id: Int64, name: String, highwayType: String, coordinates: [GeoCoordinate]) {
        self.id = id
        self.name = name
        self.highwayType = highwayType
        self.coordinates = coordinates
    }
}

public enum OSMBuildingCategory: String, CaseIterable, Identifiable, Sendable, Hashable {
    case hospital = "hospital"
    case school = "school"
    case hotel = "hotel"
    case commercial = "commercial"
    case civic = "civic"
    case industrial = "industrial"
    case residential = "residential"

    public var id: String { rawValue }

    public var displayName: String {
        switch self {
        case .hospital: return "Hospitals & Healthcare"
        case .school: return "Schools & Education"
        case .hotel: return "Hotels & Lodging"
        case .commercial: return "Commercial & Retail"
        case .civic: return "Civic & Public"
        case .industrial: return "Industrial & Warehouse"
        case .residential: return "Residential"
        }
    }

    /// Municipal engineering demand weighting multiplier relative to standard residential floor area.
    public var demandMultiplier: Double {
        switch self {
        case .hospital: return 2.5
        case .hotel: return 1.8
        case .school: return 1.4
        case .industrial: return 1.3
        case .commercial: return 1.15
        case .civic: return 1.1
        case .residential: return 1.0
        }
    }

    /// Critical facilities require guaranteed fire-hydrant coverage and priority CAD layer tagging.
    public var isCriticalFacility: Bool {
        switch self {
        case .hospital, .school, .hotel: return true
        default: return false
        }
    }

    public static func classify(
        building: String,
        amenity: String = "",
        tourism: String = "",
        healthcare: String = "",
        shop: String = "",
        office: String = "",
        name: String = ""
    ) -> OSMBuildingCategory {
        let b = building.lowercased()
        let a = amenity.lowercased()
        let t = tourism.lowercased()
        let h = healthcare.lowercased()
        let n = name.lowercased()

        if b == "hospital" || a == "hospital" || a == "clinic" || a == "doctors" || !h.isEmpty ||
            n.contains("hospital") || n.contains("hastane") || n.contains("tıp merkezi") || n.contains("sağlık") {
            return .hospital
        }
        if b == "school" || b == "university" || b == "college" || b == "kindergarten" ||
            a == "school" || a == "university" || a == "college" || a == "kindergarten" ||
            n.contains("school") || n.contains("okul") || n.contains("lise") || n.contains("üniversite") || n.contains("kolej") {
            return .school
        }
        if b == "hotel" || t == "hotel" || t == "motel" || t == "hostel" || t == "guest_house" || t == "resort" ||
            n.contains("hotel") || n.contains("otel") {
            return .hotel
        }
        if b == "industrial" || b == "warehouse" || b == "factory" || b == "manufacture" {
            return .industrial
        }
        if b == "civic" || b == "public" || b == "government" || b == "mosque" || b == "church" || b == "cathedral" ||
            a == "townhall" || a == "police" || a == "fire_station" || a == "courthouse" || a == "library" || a == "place_of_worship" ||
            n.contains("belediye") || n.contains("bakanlık") || n.contains("cami") {
            return .civic
        }
        if b == "commercial" || b == "retail" || b == "office" || b == "supermarket" || b == "mall" ||
            !shop.isEmpty || !office.isEmpty || a == "bank" || a == "restaurant" || a == "cafe" || a == "marketplace" {
            return .commercial
        }
        return .residential
    }
}

public struct OSMBuildingPolygon: Identifiable, Sendable {
    public let id: Int64
    public let name: String
    public let buildingType: String
    public let category: OSMBuildingCategory
    public let amenity: String
    public let tourism: String
    public let address: String
    public let levels: Double
    public let coordinates: [GeoCoordinate]

    public init(
        id: Int64,
        name: String,
        buildingType: String,
        levels: Double = 2.0,
        coordinates: [GeoCoordinate],
        category: OSMBuildingCategory? = nil,
        amenity: String = "",
        tourism: String = "",
        address: String = ""
    ) {
        self.id = id
        self.name = name
        self.buildingType = buildingType
        self.levels = levels
        self.coordinates = coordinates
        self.amenity = amenity
        self.tourism = tourism
        self.address = address
        self.category = category ?? OSMBuildingCategory.classify(
            building: buildingType,
            amenity: amenity,
            tourism: tourism,
            name: name
        )
    }
}

public struct OSMExtractedData: Sendable {
    public let roads: [OSMRoadWay]
    public let buildings: [OSMBuildingPolygon]

    public init(roads: [OSMRoadWay], buildings: [OSMBuildingPolygon]) {
        self.roads = roads
        self.buildings = buildings
    }
}

// MARK: - Build Options & Results

public enum BuildingConnectionMode: String, CaseIterable, Identifiable, Sendable {
    case aggregateOnMains = "Aggregate Demand on Mains"
    case serviceLaterals = "Connect Service Laterals"
    case roadsOnly = "Roads Only (No Buildings)"

    public var id: String { rawValue }
}

public struct OSMNetworkBuildOptions: Sendable {
    public var targetEngine: ProjectEngineMode = .epanet
    public var connectionMode: BuildingConnectionMode = .aggregateOnMains
    public var includeServiceRoads: Bool = false
    public var snapToleranceMeters: Double = 6.0
    public var mainDiameterMM: Double = 150.0
    public var lateralDiameterMM: Double = 50.0
    public var roughness: Double = 130.0
    public var demandPer100m2LPS: Double = 0.05
    public var autoPlaceBoundaryNode: Bool = true
    public var fetchElevations: Bool = true
    public var keepLargestComponentOnly: Bool = true
    public var maxServiceLateralBuildings: Int = 400
    public var generateStormSubcatchments: Bool = false
    public var designStormReturnPeriodYears: Int = 10

    public init() {}
}

public struct OSMEpanetBuildResult: Sendable {
    public let model: NetworkModel
    public let crs: CRSDefinition
    public let roadCount: Int
    public let buildingCount: Int
    public let connectedBuildings: Int
    public let elevationPopulated: Bool
    public let notes: [String]
}

public struct OSMSWMMBuildResult: Sendable {
    public let model: SWMMModel
    public let crs: CRSDefinition
    public let roadCount: Int
    public let buildingCount: Int
    public let connectedBuildings: Int
    public let elevationPopulated: Bool
    public let notes: [String]
}

public enum OSMBuilderError: LocalizedError {
    case areaTooLarge(Double)
    case invalidArea
    case networkFailure(String)
    case overpassError(Int)
    case noRoadsFound

    public var errorDescription: String? {
        switch self {
        case .areaTooLarge(let km2):
            return String(format: "Selected area (%.2f km²) exceeds the 4.0 km² safety limit. Draw a smaller neighborhood.", km2)
        case .invalidArea:
            return "Please draw a valid selection area on the map first."
        case .networkFailure(let msg):
            return "Failed to fetch OpenStreetMap data: \(msg)"
        case .overpassError(let code):
            return "OpenStreetMap Overpass API returned HTTP \(code). Try again in a moment or pick a smaller area."
        case .noRoadsFound:
            return "No roads were found inside the selected area. Try expanding the selection or enabling service roads."
        }
    }
}

// MARK: - OpenStreetMap Overpass Client

public struct OSMOverpassClient: Sendable {
    private static let endpoints = [
        "https://overpass-api.de/api/interpreter",
        "https://overpass.kumi.systems/api/interpreter",
        "https://maps.mail.ru/osm/tools/overpass/api/interpreter"
    ]

    private static let formAllowed: CharacterSet = {
        var set = CharacterSet.alphanumerics
        set.insert(charactersIn: "-._~")
        return set
    }()

    public init() {}

    public func buildQuery(area: MapSelectionArea, includeServiceRoads: Bool, includeBuildings: Bool) -> String {
        let filter = area.overpassFilterClause()
        let highwayRegex = includeServiceRoads
            ? "^(primary|secondary|tertiary|residential|unclassified|living_street|road|service)$"
            : "^(primary|secondary|tertiary|residential|unclassified|living_street|road)$"

        var body = "[out:json][timeout:25];\n(\n"
        body += "  way[\"highway\"~\"\(highwayRegex)\"]\(filter);\n"
        if includeBuildings {
            body += "  way[\"building\"]\(filter);\n"
        }
        body += ");\nout body geom;"
        return body
    }

    public func fetch(area: MapSelectionArea, includeServiceRoads: Bool, includeBuildings: Bool) async throws -> OSMExtractedData {
        let km2 = area.approxAreaSqKm()
        if km2 <= 1e-6 { throw OSMBuilderError.invalidArea }
        if km2 > 4.0 { throw OSMBuilderError.areaTooLarge(km2) }

        let query = buildQuery(area: area, includeServiceRoads: includeServiceRoads, includeBuildings: includeBuildings)
        let encodedQuery = query.addingPercentEncoding(withAllowedCharacters: Self.formAllowed) ?? query
        let encodedBody = "data=\(encodedQuery)"

        let config = MapAPISettingsStore.current
        var targets: [(url: String, apiKey: String?)] = []
        let customURL = config.customOverpassURL.trimmingCharacters(in: .whitespacesAndNewlines)
        let customKey = config.customOverpassAPIKey.trimmingCharacters(in: .whitespacesAndNewlines)
        if config.overpassMode == .customOverpass, !customURL.isEmpty {
            targets.append((customURL, customKey.isEmpty ? nil : customKey))
        }
        for ep in Self.endpoints {
            targets.append((ep, nil))
        }

        var lastError: Error = OSMBuilderError.networkFailure("No endpoints available")
        for target in targets {
            guard let url = URL(string: target.url) else { continue }
            var req = URLRequest(url: url)
            req.httpMethod = "POST"
            req.httpBody = encodedBody.data(using: .utf8)
            req.setValue("application/x-www-form-urlencoded; charset=UTF-8", forHTTPHeaderField: "Content-Type")
            req.setValue("application/json", forHTTPHeaderField: "Accept")
            req.setValue("uyuflow-macOS/1.4 (hydraulic-network-builder)", forHTTPHeaderField: "User-Agent")
            if let key = target.apiKey, !key.isEmpty {
                req.setValue("Bearer \(key)", forHTTPHeaderField: "Authorization")
                req.setValue(key, forHTTPHeaderField: "X-API-Key")
            }
            req.timeoutInterval = 30

            do {
                let (data, response) = try await URLSession.shared.data(for: req)
                if let http = response as? HTTPURLResponse {
                    if http.statusCode == 429 || http.statusCode >= 500 {
                        lastError = OSMBuilderError.overpassError(http.statusCode)
                        continue
                    }
                    if !(200...299).contains(http.statusCode) {
                        let snippet = String(data: data.prefix(200), encoding: .utf8) ?? ""
                        lastError = OSMBuilderError.networkFailure("HTTP \(http.statusCode): \(snippet)")
                        continue
                    }
                }
                // Verify payload is JSON (Overpass mirrors occasionally return HTML/XML busy pages with HTTP 200)
                let trimmedPrefix = String(data: data.prefix(64), encoding: .utf8)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
                if !trimmedPrefix.hasPrefix("{") {
                    lastError = OSMBuilderError.networkFailure("Overpass server returned non-JSON response; retrying mirror.")
                    continue
                }
                return try Self.parseOverpassJSON(data)
            } catch let err as OSMBuilderError {
                lastError = err
            } catch {
                lastError = OSMBuilderError.networkFailure(error.localizedDescription)
            }
        }
        throw lastError
    }

    /// Parses Overpass JSON (`out body geom;`) into road polylines and building polygons.
    public static func parseOverpassJSON(_ data: Data) throws -> OSMExtractedData {
        struct RawGeom: Decodable {
            let lat: Double
            let lon: Double
        }
        struct RawElement: Decodable {
            let type: String
            let id: Int64
            let tags: [String: String]?
            let geometry: [RawGeom]?
        }
        struct RawResponse: Decodable {
            let elements: [RawElement]
        }

        let decoded = try JSONDecoder().decode(RawResponse.self, from: data)
        var roads: [OSMRoadWay] = []
        var buildings: [OSMBuildingPolygon] = []

        for el in decoded.elements {
            guard el.type == "way", let geom = el.geometry, geom.count >= 2 else { continue }
            let tags = el.tags ?? [:]
            let coords = geom.map { GeoCoordinate(latitude: $0.lat, longitude: $0.lon) }

            if let hw = tags["highway"], !hw.isEmpty {
                roads.append(OSMRoadWay(
                    id: el.id,
                    name: tags["name"] ?? "",
                    highwayType: hw,
                    coordinates: coords
                ))
            } else if let bldg = tags["building"], !bldg.isEmpty, coords.count >= 3 {
                let levels = Double(tags["building:levels"] ?? "") ?? 2.0
                let amenity = tags["amenity"] ?? ""
                let tourism = tags["tourism"] ?? ""
                let healthcare = tags["healthcare"] ?? ""
                let shop = tags["shop"] ?? ""
                let office = tags["office"] ?? ""
                let bName = tags["name"] ?? ""
                let street = tags["addr:street"] ?? ""
                let houseNo = tags["addr:housenumber"] ?? ""
                let address = [street, houseNo].filter { !$0.isEmpty }.joined(separator: " ")
                let cat = OSMBuildingCategory.classify(
                    building: bldg,
                    amenity: amenity,
                    tourism: tourism,
                    healthcare: healthcare,
                    shop: shop,
                    office: office,
                    name: bName
                )
                buildings.append(OSMBuildingPolygon(
                    id: el.id,
                    name: bName,
                    buildingType: bldg,
                    levels: max(1.0, min(50.0, levels)),
                    coordinates: coords,
                    category: cat,
                    amenity: amenity,
                    tourism: tourism,
                    address: address
                ))
            }
        }

        return OSMExtractedData(roads: roads, buildings: buildings)
    }
}

// MARK: - Pure-Swift Graph & Hydraulic Network Builder

public struct OSMNetworkBuilder: Sendable {
    public init() {}

    // Internal topological graph built from OSM road ways
    private struct GraphNode {
        let id: String
        var point: Point2D
        var elevation: Double = 100.0
        var demandLPS: Double = 0.0
        var isBuildingNode: Bool = false
    }

    private struct GraphEdge {
        let id: String
        var startNode: String
        var endNode: String
        var vertices: [Point2D]
        var lengthMeters: Double
        var diameterMM: Double
        var highwayType: String
        var isLateral: Bool
    }

    // MARK: - Public Async Pipelines (OSM + Elevation + Topology)

    public func buildEPANETAsync(
        from data: OSMExtractedData,
        area: MapSelectionArea,
        options: OSMNetworkBuildOptions
    ) async throws -> OSMEpanetBuildResult {
        var result = try buildEPANET(from: data, area: area, options: options)
        guard options.fetchElevations, !result.model.allNodeIDs.isEmpty else {
            return result
        }
        if let elevated = try? await ElevationService().populateNodeElevations(model: result.model, crs: result.crs) {
            var updated = elevated
            // Re-adjust auto-placed reservoir head above highest junction elevation (scaled for high-demand downtown blocks)
            if options.autoPlaceBoundaryNode,
               let rIdx = updated.reservoirs.firstIndex(where: { $0.id == "R-SRC" }) {
                let maxElev = updated.junctions.map(\.elevation).max() ?? updated.reservoirs[rIdx].totalHead
                let totalDemand = updated.junctions.reduce(0.0) { $0 + $1.baseDemand }
                let headBoost = totalDemand > 60.0 ? 75.0 : 65.0
                updated.reservoirs[rIdx].totalHead = ((maxElev + headBoost) * 100).rounded() / 100.0
            }
            var notes = result.notes
            notes.append("Populated terrain elevations from Copernicus DEM.")
            result = OSMEpanetBuildResult(
                model: updated,
                crs: result.crs,
                roadCount: result.roadCount,
                buildingCount: result.buildingCount,
                connectedBuildings: result.connectedBuildings,
                elevationPopulated: true,
                notes: notes
            )
        }
        return result
    }

    public func buildSWMMAsync(
        from data: OSMExtractedData,
        area: MapSelectionArea,
        options: OSMNetworkBuildOptions
    ) async throws -> OSMSWMMBuildResult {
        var result = try buildSWMM(from: data, area: area, options: options)
        guard options.fetchElevations, !result.model.allNodeIDs.isEmpty else {
            return result
        }
        if let elevated = try? await ElevationService().populateNodeElevations(swmmModel: result.model, crs: result.crs) {
            var updated = elevated
            // Convert terrain ground elevation to realistic buried sewer invert (2.5 m cover) while preserving raw ground.
            let buryDepth = updated.options.flowUnits.isSI ? 2.5 : 8.0
            for i in updated.junctions.indices {
                let rawGround = updated.junctions[i].groundRaw ?? updated.junctions[i].invertElev
                updated.junctions[i].groundRaw = (rawGround * 100).rounded() / 100.0
                updated.junctions[i].invertElev = ((rawGround - buryDepth) * 100).rounded() / 100.0
                updated.junctions[i].maxDepth = max(0.5, ((rawGround - updated.junctions[i].invertElev) * 100).rounded() / 100.0)
            }
            for i in updated.storages.indices {
                let rawGround = updated.storages[i].groundRaw ?? updated.storages[i].invertElev
                updated.storages[i].groundRaw = (rawGround * 100).rounded() / 100.0
                updated.storages[i].invertElev = ((rawGround - buryDepth) * 100).rounded() / 100.0
                updated.storages[i].maxDepth = max(0.5, ((rawGround - updated.storages[i].invertElev) * 100).rounded() / 100.0)
            }
            if options.autoPlaceBoundaryNode {
                Self.reanchorSWMMOutfallToLowestManhole(&updated)
            }
            Self.orientSWMMConduitsDownhill(&updated)
            if options.generateStormSubcatchments {
                Self.attachStormwaterHydrology(to: &updated, osmData: data, crs: result.crs, returnPeriodYears: options.designStormReturnPeriodYears)
            }
            var notes = result.notes
            let resText = updated.elevationResolutionMeters > 0
                ? String(format: " (~%.0f m resolution)", updated.elevationResolutionMeters)
                : ""
            notes.append("Populated terrain elevations from \(updated.elevationSource)\(resText) (2.5 m cover), anchored Outfall OF-1 at lowest manhole, and oriented conduits downhill.")
            if updated.elevationResolutionMeters > 0 {
                let isSI = updated.options.flowUnits.isSI
                let resInModelUnits = isSI ? updated.elevationResolutionMeters : (updated.elevationResolutionMeters * 3.28084)
                let shortConduitCount = updated.conduits.filter { $0.length > 0 && $0.length < resInModelUnits }.count
                if shortConduitCount > 0 {
                    notes.append("Warning: \(shortConduitCount) conduit(s) are shorter than the \(updated.elevationSource) grid resolution (\(String(format: "%.0f", updated.elevationResolutionMeters)) m); sub-grid elevation noise is expected until a finer DEM or survey is imported.")
                }
            }
            result = OSMSWMMBuildResult(
                model: updated,
                crs: result.crs,
                roadCount: result.roadCount,
                buildingCount: result.buildingCount,
                connectedBuildings: result.connectedBuildings,
                elevationPopulated: true,
                notes: notes
            )
        }
        return result
    }

    // MARK: - Synchronous Deterministic Builders (Unit-Testable Offline)

    public func buildEPANET(
        from data: OSMExtractedData,
        area: MapSelectionArea,
        options: OSMNetworkBuildOptions
    ) throws -> OSMEpanetBuildResult {
        let crs = area.suggestedUTMCRS()
        let (nodes, edges, connectedBuildings, notes) = try buildGraph(from: data, area: area, crs: crs, options: options)

        var model = NetworkModel()
        model.title = ["Auto-Generated from OpenStreetMap (\(area.displayName))"]
        model.hydraulics.flowUnits = .lps
        model.hydraulics.headlossFormula = .hw
        model.times.duration = "24:00"
        model.times.hydraulicTimestep = "1:00"
        model.times.reportTimestep = "1:00"
        model.backdrop.units = .meters
        model.defaults.autoLength = true
        model.defaults.flowUnits = .lps
        model.defaults.pipeDiameter = options.mainDiameterMM
        model.defaults.pipeRoughness = options.roughness

        for n in nodes {
            model.junctions.append(Junction(
                id: n.id,
                x: (n.point.x * 100).rounded() / 100.0,
                y: (n.point.y * 100).rounded() / 100.0,
                description: n.isBuildingNode ? "Building service node" : "Street junction",
                elevation: n.elevation,
                baseDemand: (n.demandLPS * 1000).rounded() / 1000.0
            ))
        }

        for e in edges {
            model.pipes.append(Pipe(
                id: e.id,
                startNode: e.startNode,
                endNode: e.endNode,
                vertices: e.vertices,
                description: e.isLateral ? "Building lateral" : "Street main (\(e.highwayType))",
                length: max(1.0, (e.lengthMeters * 10).rounded() / 10.0),
                diameter: e.diameterMM,
                roughness: options.roughness
            ))
        }

        // Ensure at least some non-zero demand if buildings weren't included so hydraulics show flow
        var totalDemand = model.junctions.reduce(0.0) { $0 + $1.baseDemand }
        if totalDemand <= 0 && !model.junctions.isEmpty {
            for i in model.junctions.indices {
                model.junctions[i].baseDemand = 0.25
            }
            totalDemand = Double(model.junctions.count) * 0.25
        }

        // Auto-place a pressurized Reservoir connected to the highest-degree central hub so flow distributes smoothly
        if options.autoPlaceBoundaryNode, !model.junctions.isEmpty {
            var deg: [String: Int] = [:]
            for p in model.pipes {
                deg[p.startNode, default: 0] += 1
                deg[p.endNode, default: 0] += 1
            }
            let mainJunctions = model.junctions.filter { $0.description != "Building service node" }
            let anchor = (mainJunctions.max(by: { (deg[$0.id] ?? 0) < (deg[$1.id] ?? 0) })) ?? model.junctions[0]
            // Size supply feed pipe for <= 1.5 m/s velocity based on total network demand
            let qM3s = max(0.01, totalDemand / 1000.0)
            let reqDiamMM = sqrt(4.0 * qM3s / (.pi * 1.5)) * 1000.0
            let feedDiamMM = max(250.0, ceil(reqDiamMM / 50.0) * 50.0)
            let maxElev = model.junctions.map(\.elevation).max() ?? anchor.elevation
            let headBoost = totalDemand > 60.0 ? 75.0 : 65.0
            let resID = "R-SRC"
            model.reservoirs.append(Reservoir(
                id: resID,
                x: anchor.x - 15.0,
                y: anchor.y + 15.0,
                description: "Auto-placed preliminary supply reservoir (reposition as needed)",
                totalHead: maxElev + headBoost
            ))
            model.pipes.append(Pipe(
                id: "P-SRC",
                startNode: resID,
                endNode: anchor.id,
                description: "Supply feed main",
                length: 15.0,
                diameter: feedDiamMM,
                roughness: options.roughness
            ))
        }

        model.backdrop.dimensions = model.computedBounds

        return OSMEpanetBuildResult(
            model: model,
            crs: crs,
            roadCount: data.roads.count,
            buildingCount: data.buildings.count,
            connectedBuildings: connectedBuildings,
            elevationPopulated: false,
            notes: notes
        )
    }

    public func buildSWMM(
        from data: OSMExtractedData,
        area: MapSelectionArea,
        options: OSMNetworkBuildOptions
    ) throws -> OSMSWMMBuildResult {
        let crs = area.suggestedUTMCRS()
        let (nodes, edges, connectedBuildings, notes) = try buildGraph(from: data, area: area, crs: crs, options: options, nodePrefix: "MH-")

        var swmm = SWMMModel()
        swmm.title = ["Auto-Generated SWMM Gravity Network from OpenStreetMap (\(area.displayName))"]
        swmm.options.flowUnits = .lps
        // Dynamic Wave natively solves looped street grids, backwater, surcharging, and mild/adverse slopes without ERROR 133.
        swmm.options.routingModel = .dynwave
        swmm.options.routingStep = "00:00:15"
        swmm.options.minSlope = 0.0

        // Pick a boundary street manhole (degree 1 preferred) as the initial outfall anchor (re-evaluated after DEM fetch).
        var degree: [String: Int] = [:]
        for e in edges {
            degree[e.startNode, default: 0] += 1
            degree[e.endNode, default: 0] += 1
        }
        let streetNodes = nodes.filter { !$0.isBuildingNode }
        let anchorNodeID: String? = options.autoPlaceBoundaryNode
            ? (streetNodes.first(where: { (degree[$0.id] ?? 0) == 1 })?.id ?? streetNodes.last?.id ?? nodes.last?.id)
            : nil

        // Compute BFS hop distance from anchor so even without DEM, synthetic inverts slope smoothly toward the outfall.
        var distFromAnchor: [String: Int] = [:]
        if let aID = anchorNodeID {
            var adj: [String: [String]] = [:]
            for e in edges {
                adj[e.startNode, default: []].append(e.endNode)
                adj[e.endNode, default: []].append(e.startNode)
            }
            var queue: [String] = [aID]
            distFromAnchor[aID] = 0
            var qi = 0
            while qi < queue.count {
                let u = queue[qi]; qi += 1
                let d = distFromAnchor[u] ?? 0
                for v in adj[u] ?? [] where distFromAnchor[v] == nil {
                    distFromAnchor[v] = d + 1
                    queue.append(v)
                }
            }
        }

        for n in nodes {
            let hops = Double(distFromAnchor[n.id] ?? 1)
            let synthInvert = 100.0 + hops * 0.5
            let inflow = n.demandLPS > 0 ? n.demandLPS : 0.15
            swmm.junctions.append(SWMMJunction(
                id: n.id,
                x: (n.point.x * 100).rounded() / 100.0,
                y: (n.point.y * 100).rounded() / 100.0,
                invertElev: synthInvert,
                maxDepth: 3.0,
                baseInflow: (inflow * 1000).rounded() / 1000.0
            ))
        }

        let manningN = options.roughness > 1.0 ? 0.013 : min(0.1, max(0.008, options.roughness))
        for e in edges {
            let diamMeters = max(0.15, (e.isLateral ? options.lateralDiameterMM : max(200.0, options.mainDiameterMM)) / 1000.0)
            let dStart = distFromAnchor[e.startNode] ?? 1
            let dEnd = distFromAnchor[e.endNode] ?? 0
            let fromN = dStart >= dEnd ? e.startNode : e.endNode
            let toN = dStart >= dEnd ? e.endNode : e.startNode
            let verts = dStart >= dEnd ? e.vertices : e.vertices.reversed()
            swmm.conduits.append(SWMMConduit(
                id: e.id.replacingOccurrences(of: "P-", with: "C-"),
                fromNode: fromN,
                toNode: toN,
                vertices: verts,
                length: max(5.0, (e.lengthMeters * 10).rounded() / 10.0),
                roughness: manningN,
                shape: .circular,
                geom1: diamMeters
            ))
        }

        // Attach a dedicated Outfall OF-1 via a single discharge conduit C-OUT so OF-1 NEVER violates SWMM ERROR 141.
        if options.autoPlaceBoundaryNode, let aID = anchorNodeID,
           let anchor = swmm.junctions.first(where: { $0.id == aID }) {
            let totalInflowLPS = swmm.junctions.reduce(0.0) { $0 + max(0, $1.baseInflow) }
            let outDiamM = Self.recommendedSWMMOutfallDiameterMeters(totalInflowLPS: totalInflowLPS, manningN: manningN, minDiamM: max(0.3, options.mainDiameterMM / 1000.0))
            swmm.outfalls.append(SWMMOutfall(
                id: "OF-1",
                x: ((anchor.x + 15.0) * 100).rounded() / 100.0,
                y: ((anchor.y - 15.0) * 100).rounded() / 100.0,
                invertElev: ((anchor.invertElev - 0.15) * 100).rounded() / 100.0,
                outfallType: .free
            ))
            swmm.conduits.append(SWMMConduit(
                id: "C-OUT",
                fromNode: anchor.id,
                toNode: "OF-1",
                length: 15.0,
                roughness: manningN,
                shape: .circular,
                geom1: outDiamM
            ))
        }

        Self.orientSWMMConduitsDownhill(&swmm)

        var outNotes = notes
        if options.generateStormSubcatchments {
            let scCount = Self.attachStormwaterHydrology(
                to: &swmm,
                osmData: data,
                crs: crs,
                returnPeriodYears: options.designStormReturnPeriodYears
            )
            if scCount > 0 {
                outNotes.append("Generated \(scCount) stormwater subcatchment(s) with \(options.designStormReturnPeriodYears)-yr IDF design storm.")
            }
        }

        return OSMSWMMBuildResult(
            model: swmm,
            crs: crs,
            roadCount: data.roads.count,
            buildingCount: data.buildings.count,
            connectedBuildings: connectedBuildings,
            elevationPopulated: false,
            notes: outNotes
        )
    }

    // MARK: - Core Topology Construction

    private func buildGraph(
        from data: OSMExtractedData,
        area: MapSelectionArea,
        crs: CRSDefinition,
        options: OSMNetworkBuildOptions,
        nodePrefix: String = "J-"
    ) throws -> (nodes: [GraphNode], edges: [GraphEdge], connectedBuildings: Int, notes: [String]) {
        guard !data.roads.isEmpty else {
            throw OSMBuilderError.noRoadsFound
        }

        let tf = CoordinateTransform(crs: crs)
        let tol = max(0.5, options.snapToleranceMeters)
        var notes: [String] = []

        // 1. Spatial grid snapping for all road vertices
        struct GridKey: Hashable { let gx: Int; let gy: Int }
        var buckets: [GridKey: [Int]] = [:]
        var canonicalPoints: [Point2D] = []

        func snapPoint(_ pt: Point2D) -> Int {
            let gx = Int(floor(pt.x / tol))
            let gy = Int(floor(pt.y / tol))
            for dx in -1...1 {
                for dy in -1...1 {
                    if let list = buckets[GridKey(gx: gx + dx, gy: gy + dy)] {
                        for idx in list {
                            if hypot(canonicalPoints[idx].x - pt.x, canonicalPoints[idx].y - pt.y) <= tol {
                                return idx
                            }
                        }
                    }
                }
            }
            let newIdx = canonicalPoints.count
            canonicalPoints.append(pt)
            buckets[GridKey(gx: gx, gy: gy), default: []].append(newIdx)
            return newIdx
        }

        // Convert each road way into canonical point index sequences (filtering segments inside or touching area)
        struct SnappedRoad {
            let highwayType: String
            let indices: [Int]
        }
        var snappedRoads: [SnappedRoad] = []
        var pointUseCount: [Int: Int] = [:]
        var isEndpoint: Set<Int> = []

        for road in data.roads {
            let filtered = road.coordinates.filter { area.contains($0) }
            let coordsToUse = filtered.count >= 2 ? filtered : road.coordinates
            guard coordsToUse.count >= 2 else { continue }

            var idxs: [Int] = []
            for c in coordsToUse {
                let idx = snapPoint(tf.fromWGS84(c))
                if idxs.last != idx {
                    idxs.append(idx)
                }
            }
            guard idxs.count >= 2 else { continue }
            snappedRoads.append(SnappedRoad(highwayType: road.highwayType, indices: idxs))
            isEndpoint.insert(idxs.first!)
            isEndpoint.insert(idxs.last!)
            for idx in idxs {
                pointUseCount[idx, default: 0] += 1
            }
        }

        guard !snappedRoads.isEmpty else {
            throw OSMBuilderError.noRoadsFound
        }

        // 2. Split roads at intersections (pointUseCount > 1) or endpoints, preserving curve vertices
        var nodeIndexToID: [Int: String] = [:]
        var nodes: [GraphNode] = []
        var edges: [GraphEdge] = []
        var seenEdges: Set<String> = []

        func getOrCreateNode(pointIdx: Int) -> String {
            if let existing = nodeIndexToID[pointIdx] { return existing }
            let id = "\(nodePrefix)\(nodes.count + 1)"
            nodeIndexToID[pointIdx] = id
            nodes.append(GraphNode(id: id, point: canonicalPoints[pointIdx]))
            return id
        }

        for road in snappedRoads {
            var segStart = 0
            for i in 1..<road.indices.count {
                let ptIdx = road.indices[i]
                let isJunction = (i == road.indices.count - 1) || (pointUseCount[ptIdx] ?? 0) > 1 || isEndpoint.contains(ptIdx)
                if isJunction {
                    let startPtIdx = road.indices[segStart]
                    let endPtIdx = ptIdx
                    if startPtIdx != endPtIdx {
                        let startID = getOrCreateNode(pointIdx: startPtIdx)
                        let endID = getOrCreateNode(pointIdx: endPtIdx)
                        let pairKey = startID < endID ? "\(startID)|\(endID)" : "\(endID)|\(startID)"
                        let midVerts = (segStart + 1 < i) ? road.indices[(segStart + 1)..<i].map { canonicalPoints[$0] } : []
                        let poly = [canonicalPoints[startPtIdx]] + midVerts + [canonicalPoints[endPtIdx]]
                        let len = Self.polylineLength(poly)
                        if len >= 0.5 && !seenEdges.contains(pairKey) {
                            seenEdges.insert(pairKey)
                            let diam = Self.diameterForHighway(road.highwayType, defaultMainMM: options.mainDiameterMM)
                            edges.append(GraphEdge(
                                id: "P-\(edges.count + 1)",
                                startNode: startID,
                                endNode: endID,
                                vertices: midVerts,
                                lengthMeters: len,
                                diameterMM: diam,
                                highwayType: road.highwayType,
                                isLateral: false
                            ))
                        }
                    }
                    segStart = i
                }
            }
        }

        guard !edges.isEmpty else {
            throw OSMBuilderError.noRoadsFound
        }

        // 3. Optionally keep only the largest connected component so simulation has zero orphan islands
        if options.keepLargestComponentOnly {
            var adj: [String: [String]] = [:]
            for e in edges {
                adj[e.startNode, default: []].append(e.endNode)
                adj[e.endNode, default: []].append(e.startNode)
            }
            var visited: Set<String> = []
            var largest: Set<String> = []
            for n in nodes where !visited.contains(n.id) {
                var comp: Set<String> = []
                var q: [String] = [n.id]
                visited.insert(n.id)
                var qi = 0
                while qi < q.count {
                    let u = q[qi]; qi += 1
                    comp.insert(u)
                    for v in adj[u] ?? [] where !visited.contains(v) {
                        visited.insert(v)
                        q.append(v)
                    }
                }
                if comp.count > largest.count {
                    largest = comp
                }
            }
            let removedNodes = nodes.count - largest.count
            if removedNodes > 0 {
                nodes = nodes.filter { largest.contains($0.id) }
                edges = edges.filter { largest.contains($0.startNode) && largest.contains($0.endNode) }
                notes.append("Pruned \(removedNodes) disconnected road stub node(s) outside the main network.")
            }
        }

        // 4. Connect buildings (aggregated demand on nearest junction OR individual service laterals)
        var connectedBuildings = 0
        if options.connectionMode != .roadsOnly && !data.buildings.isEmpty && !nodes.isEmpty {
            let mainNodeCount = nodes.count
            var lateralCount = 0
            let effectiveLaterals = options.connectionMode == .serviceLaterals

            for bldg in data.buildings {
                let utmPts = bldg.coordinates.map { tf.fromWGS84($0) }
                guard !utmPts.isEmpty else { continue }
                let centroid = Point2D(
                    x: utmPts.reduce(0, { $0 + $1.x }) / Double(utmPts.count),
                    y: utmPts.reduce(0, { $0 + $1.y }) / Double(utmPts.count)
                )
                let footprintM2 = max(25.0, Self.polygonArea(utmPts))
                let floorAreaM2 = footprintM2 * bldg.levels
                let demand = max(0.01, (floorAreaM2 / 100.0) * options.demandPer100m2LPS * bldg.category.demandMultiplier)

                // Find nearest main street node within 150 m
                var bestIdx = -1
                var bestDist = 150.0
                for i in 0..<mainNodeCount {
                    let d = hypot(nodes[i].point.x - centroid.x, nodes[i].point.y - centroid.y)
                    if d < bestDist {
                        bestDist = d
                        bestIdx = i
                    }
                }
                guard bestIdx >= 0 else { continue }

                if effectiveLaterals && lateralCount < options.maxServiceLateralBuildings {
                    let bNodeID = "B-\(lateralCount + 1)"
                    lateralCount += 1
                    nodes.append(GraphNode(
                        id: bNodeID,
                        point: centroid,
                        elevation: nodes[bestIdx].elevation,
                        demandLPS: demand,
                        isBuildingNode: true
                    ))
                    edges.append(GraphEdge(
                        id: "L-\(lateralCount)",
                        startNode: nodes[bestIdx].id,
                        endNode: bNodeID,
                        vertices: [],
                        lengthMeters: max(2.0, bestDist),
                        diameterMM: options.lateralDiameterMM,
                        highwayType: "lateral",
                        isLateral: true
                    ))
                } else {
                    nodes[bestIdx].demandLPS += demand
                }
                connectedBuildings += 1
            }

            if effectiveLaterals && data.buildings.count > options.maxServiceLateralBuildings {
                notes.append("Capped individual service laterals at \(options.maxServiceLateralBuildings); remaining buildings were aggregated onto street junctions.")
            }
        }

        return (nodes, edges, connectedBuildings, notes)
    }

    private static func recommendedSWMMOutfallDiameterMeters(totalInflowLPS: Double, manningN: Double, minDiamM: Double) -> Double {
        let qM3s = max(0.01, (totalInflowLPS / 1000.0) * 1.25)
        let slope = 0.01
        let n = max(0.008, manningN)
        // Manning full circular pipe: Q = (0.3117 / n) * D^(8/3) * S^(1/2)
        let reqD = pow((qM3s * n) / (0.3117 * sqrt(slope)), 3.0 / 8.0)
        let standardDiams: [Double] = [0.3, 0.4, 0.5, 0.6, 0.8, 1.0, 1.2, 1.5, 1.8, 2.0]
        let target = max(minDiamM, reqD)
        return standardDiams.first(where: { $0 >= target }) ?? ceil(target * 5.0) / 5.0
    }

    private static func reanchorSWMMOutfallToLowestManhole(_ model: inout SWMMModel) {
        guard let ofIdx = model.outfalls.firstIndex(where: { $0.id == "OF-1" }),
              let outConduitIdx = model.conduits.firstIndex(where: { $0.id == "C-OUT" }) else { return }
        let streetJunctions = model.junctions.filter { !$0.id.hasPrefix("B-") }
        guard let lowest = (streetJunctions.isEmpty ? model.junctions : streetJunctions).min(by: { $0.invertElev < $1.invertElev }) else { return }
        model.outfalls[ofIdx].x = ((lowest.x + 15.0) * 100).rounded() / 100.0
        model.outfalls[ofIdx].y = ((lowest.y - 15.0) * 100).rounded() / 100.0
        model.outfalls[ofIdx].invertElev = ((lowest.invertElev - 0.15) * 100).rounded() / 100.0
        model.conduits[outConduitIdx].fromNode = lowest.id
        model.conduits[outConduitIdx].toNode = "OF-1"
        model.conduits[outConduitIdx].vertices = []
    }

    /// T3: Terrain-first least-cost Dijkstra orientation from outfalls over the street graph.
    /// Strictly minimizes cumulative raw-ground climb first, then total path length, guaranteeing
    /// an acyclic, sink-free flow tree toward outfalls (basins are reported separately by NetworkReviewer).
    public static func orientSWMMConduitsDownhill(_ model: inout SWMMModel) {
        let lenScale = model.options.flowUnits.isSI ? 1.0 : 3.280839895
        var groundMap: [String: Double] = [:]
        for j in model.junctions { groundMap[j.id] = j.effectiveGroundRaw }
        for o in model.outfalls { groundMap[o.id] = o.effectiveGroundRaw }
        for s in model.storages { groundMap[s.id] = s.effectiveGroundRaw }
        let outfallSet = Set(model.outfalls.map(\.id))

        var adj: [String: [(neighbor: String, length: Double)]] = [:]
        for c in model.conduits {
            let l = max(1.0, c.length)
            adj[c.fromNode, default: []].append((c.toNode, l))
            adj[c.toNode, default: []].append((c.fromNode, l))
        }

        // Lexicographic cost (totalUphillClimbMeters, totalLengthMeters) from outfalls
        var climbCost: [String: Double] = [:]
        var lenCost: [String: Double] = [:]
        for o in outfallSet {
            climbCost[o] = 0.0
            lenCost[o] = 0.0
        }
        var unvisited = Set(model.allNodeIDs)
        while !unvisited.isEmpty {
            var bestNode: String? = nil
            var bestClimb = Double.infinity
            var bestLen = Double.infinity
            for n in unvisited {
                guard let cc = climbCost[n], let lc = lenCost[n] else { continue }
                if cc < bestClimb - 1e-6 || (abs(cc - bestClimb) <= 1e-6 && lc < bestLen) {
                    bestClimb = cc
                    bestLen = lc
                    bestNode = n
                }
            }
            guard let v = bestNode, bestClimb.isFinite else { break }
            unvisited.remove(v)
            let gV = groundMap[v] ?? 0.0
            for edge in adj[v] ?? [] {
                let u = edge.neighbor
                guard unvisited.contains(u) else { continue }
                let gU = groundMap[u] ?? 0.0
                // Edge oriented u -> v climbs against raw ground if gV > gU
                let climb = max(0.0, (gV - gU) / lenScale)
                let altClimb = bestClimb + climb
                let altLen = bestLen + edge.length / lenScale
                let curClimb = climbCost[u] ?? Double.infinity
                let curLen = lenCost[u] ?? Double.infinity
                if altClimb < curClimb - 1e-6 || (abs(altClimb - curClimb) <= 1e-6 && altLen < curLen) {
                    climbCost[u] = altClimb
                    lenCost[u] = altLen
                }
            }
        }

        func isHigherDrainage(_ a: String, than b: String) -> Bool {
            let aOut = outfallSet.contains(a) ? 0 : 1
            let bOut = outfallSet.contains(b) ? 0 : 1
            if aOut != bOut { return aOut > bOut }
            let cA = climbCost[a] ?? 1e12, cB = climbCost[b] ?? 1e12
            if abs(cA - cB) > 1e-6 { return cA > cB }
            let lA = lenCost[a] ?? 1e12, lB = lenCost[b] ?? 1e12
            if abs(lA - lB) > 1e-4 { return lA > lB }
            let gA = groundMap[a] ?? 0.0, gB = groundMap[b] ?? 0.0
            if abs(gA - gB) > 1e-4 { return gA > gB }
            return a > b
        }

        for i in model.conduits.indices {
            let fromID = model.conduits[i].fromNode
            let toID = model.conduits[i].toNode
            if outfallSet.contains(fromID) && !outfallSet.contains(toID) {
                model.conduits[i].fromNode = toID
                model.conduits[i].toNode = fromID
                model.conduits[i].vertices.reverse()
                continue
            }
            if outfallSet.contains(toID) { continue }
            if isHigherDrainage(toID, than: fromID) {
                model.conduits[i].fromNode = toID
                model.conduits[i].toNode = fromID
                model.conduits[i].vertices.reverse()
            }
        }
    }

    private static func diameterForHighway(_ hw: String, defaultMainMM: Double) -> Double {
        switch hw {
        case "primary": return max(defaultMainMM, 300.0)
        case "secondary": return max(defaultMainMM, 250.0)
        case "tertiary": return max(defaultMainMM, 200.0)
        default: return defaultMainMM
        }
    }

    private static func polylineLength(_ pts: [Point2D]) -> Double {
        guard pts.count >= 2 else { return 0 }
        var sum = 0.0
        for i in 0..<(pts.count - 1) {
            sum += hypot(pts[i + 1].x - pts[i].x, pts[i + 1].y - pts[i].y)
        }
        return sum
    }

    /// Generates SWMM stormwater subcatchments + Chicago-style synthetic IDF design storm from OSM buildings & roads.
    @discardableResult
    public static func attachStormwaterHydrology(
        to swmm: inout SWMMModel,
        osmData: OSMExtractedData,
        crs: CRSDefinition,
        returnPeriodYears: Int = 10
    ) -> Int {
        let streetManholes = swmm.junctions.filter { !$0.id.hasPrefix("B-") }
        guard !streetManholes.isEmpty else { return 0 }

        let tf = CoordinateTransform(crs: crs)
        let isSI = swmm.options.flowUnits.isSI
        let rp = max(2, min(100, returnPeriodYears))
        let tsID = "IDF-\(rp)YR"
        let rgID = "RG-1"

        // 1. Build 2-hour Chicago-style synthetic IDF storm (5-min steps, peak at t = 0:40).
        let rpScale: Double = {
            switch rp {
            case ..<5: return 0.72
            case 5..<10: return 0.85
            case 10..<25: return 1.00
            case 25..<50: return 1.22
            default: return 1.45
            }
        }()
        let baseMMPerHr: [Double] = [
            6.0, 8.0, 10.5, 13.5, 18.0, 24.0, 34.0, 48.0, 66.0, 52.0, 38.0, 28.0,
            21.0, 16.5, 13.0, 10.5, 8.5, 7.0, 6.0, 5.0, 4.0, 3.5, 3.0, 0.0
        ]
        var entries: [(time: String, value: Double)] = []
        for (idx, val) in baseMMPerHr.enumerated() {
            let mins = idx * 5
            let hh = mins / 60
            let mm = mins % 60
            let intensitySI = (val * rpScale * 10.0).rounded() / 10.0
            let intensity = isSI ? intensitySI : ((intensitySI / 25.4) * 100.0).rounded() / 100.0
            entries.append((String(format: "%d:%02d", hh, mm), intensity))
        }
        swmm.timeSeries.removeAll { $0.id == tsID }
        swmm.timeSeries.append(SWMMTimeSeries(id: tsID, entries: entries))
        swmm.rainGages.removeAll { $0.id == rgID }
        swmm.rainGages.append(SWMMRainGage(id: rgID, format: "INTENSITY", interval: "0:05", scf: 1.0, seriesName: tsID))

        // 2. Accumulate impervious building roof area and road pavement area per nearest street manhole.
        var roofAreaByNode: [String: Double] = [:]
        var roadAreaByNode: [String: Double] = [:]
        var slopeByNode: [String: [Double]] = [:]
        var invMap: [String: Double] = [:]
        for j in swmm.junctions { invMap[j.id] = j.invertElev }
        for o in swmm.outfalls { invMap[o.id] = o.invertElev }

        for c in swmm.conduits where c.length > 1.0 {
            let roadWidth = 9.0
            let halfRoadM2 = 0.5 * c.length * roadWidth
            roadAreaByNode[c.fromNode, default: 0] += halfRoadM2
            roadAreaByNode[c.toNode, default: 0] += halfRoadM2
            if let z1 = invMap[c.fromNode], let z2 = invMap[c.toNode] {
                let sPct = max(0.5, min(12.0, abs(z1 - z2) / c.length * 100.0))
                slopeByNode[c.fromNode, default: []].append(sPct)
                slopeByNode[c.toNode, default: []].append(sPct)
            }
        }

        for b in osmData.buildings {
            let pts = b.coordinates.map { tf.fromWGS84($0) }
            guard !pts.isEmpty else { continue }
            let cx = pts.reduce(0.0) { $0 + $1.x } / Double(pts.count)
            let cy = pts.reduce(0.0) { $0 + $1.y } / Double(pts.count)
            let areaM2 = max(25.0, Self.polygonArea(pts))
            var bestID: String? = nil
            var bestD = 180.0
            for j in streetManholes {
                let d = hypot(j.x - cx, j.y - cy)
                if d < bestD { bestD = d; bestID = j.id }
            }
            if let id = bestID {
                roofAreaByNode[id, default: 0] += areaM2
            }
        }

        // 3. Create one SWMM subcatchment per street manhole with computed area, %Imperv, width, and slope.
        swmm.subcatchments.removeAll()
        for (idx, j) in streetManholes.enumerated() {
            let roofM2 = roofAreaByNode[j.id] ?? 0
            let roadM2 = roadAreaByNode[j.id] ?? 450.0
            let impervM2 = roofM2 + roadM2
            let totalM2 = max(1200.0, impervM2 / 0.62)
            let impervPct = max(25.0, min(90.0, (impervM2 / totalM2) * 100.0))
            let areaUnit = isSI ? (totalM2 / 10_000.0) : (totalM2 / 4_046.8564224)
            let widthM = max(15.0, sqrt(totalM2) * 1.2)
            let widthUnit = isSI ? widthM : (widthM * 3.280839895)
            let slopes = slopeByNode[j.id] ?? [2.0]
            let avgSlopePct = slopes.reduce(0.0, +) / Double(slopes.count)

            let halfSide = sqrt(totalM2) * 0.35
            let poly = [
                Point2D(x: ((j.x - halfSide) * 100).rounded() / 100.0, y: ((j.y - halfSide) * 100).rounded() / 100.0),
                Point2D(x: ((j.x + halfSide) * 100).rounded() / 100.0, y: ((j.y - halfSide) * 100).rounded() / 100.0),
                Point2D(x: ((j.x + halfSide) * 100).rounded() / 100.0, y: ((j.y + halfSide) * 100).rounded() / 100.0),
                Point2D(x: ((j.x - halfSide) * 100).rounded() / 100.0, y: ((j.y + halfSide) * 100).rounded() / 100.0)
            ]

            swmm.subcatchments.append(SWMMSubcatchment(
                id: "SC-\(idx + 1)",
                rainGage: rgID,
                outlet: j.id,
                area: max(0.05, (areaUnit * 1000.0).rounded() / 1000.0),
                impervPct: (impervPct * 10.0).rounded() / 10.0,
                width: (widthUnit * 10.0).rounded() / 10.0,
                slopePct: (avgSlopePct * 100.0).rounded() / 100.0,
                sImperv: isSI ? 1.5 : 0.06,
                sPerv: isSI ? 4.0 : 0.16,
                maxRate: isSI ? 75.0 : 3.0,
                minRate: isSI ? 10.0 : 0.4,
                polygon: poly
            ))
        }
        return swmm.subcatchments.count
    }

    public static func polygonArea(_ pts: [Point2D]) -> Double {
        guard pts.count >= 3 else { return 0 }
        var area = 0.0
        for i in 0..<pts.count {
            let j = (i + 1) % pts.count
            area += pts[i].x * pts[j].y - pts[j].x * pts[i].y
        }
        return abs(area) * 0.5
    }
}
