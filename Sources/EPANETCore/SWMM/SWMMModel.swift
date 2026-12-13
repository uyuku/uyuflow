import Foundation

public enum ProjectEngineMode: String, CaseIterable, Identifiable, Codable, Sendable {
    case epanet = "EPANET"
    case swmm = "SWMM"

    public var id: String { rawValue }

    public var displayName: String {
        switch self {
        case .epanet: return "Water Supply (EPANET 2.3)"
        case .swmm: return "Sewer & Drainage (SWMM 5.2)"
        }
    }
}

public enum SWMMFlowUnits: String, CaseIterable, Identifiable, Codable, Sendable {
    case cfs = "CFS"
    case gpm = "GPM"
    case mgd = "MGD"
    case cms = "CMS"
    case lps = "LPS"
    case mld = "MLD"

    public var id: String { rawValue }
    public var isSI: Bool {
        switch self {
        case .cfs, .gpm, .mgd: return false
        case .cms, .lps, .mld: return true
        }
    }
    public var flowLabel: String {
        switch self {
        case .cfs: return "cfs"
        case .gpm: return "GPM"
        case .mgd: return "MGD"
        case .cms: return "m³/s"
        case .lps: return "L/s"
        case .mld: return "MLD"
        }
    }
    public var lengthLabel: String { isSI ? "m" : "ft" }
    public var velocityLabel: String { isSI ? "m/s" : "ft/s" }
}

public enum SWMMRoutingModel: String, CaseIterable, Identifiable, Codable, Sendable {
    case steady = "STEADY"
    case kinwave = "KINWAVE"
    case dynwave = "DYNWAVE"

    public var id: String { rawValue }
    public var displayName: String {
        switch self {
        case .steady: return "Steady Flow"
        case .kinwave: return "Kinematic Wave"
        case .dynwave: return "Dynamic Wave"
        }
    }
}

public enum SWMMOutfallType: String, CaseIterable, Identifiable, Codable, Sendable {
    case free = "FREE"
    case normal = "NORMAL"
    case fixed = "FIXED"

    public var id: String { rawValue }
}

public enum SWMMConduitShape: String, CaseIterable, Identifiable, Codable, Sendable {
    case circular = "CIRCULAR"
    case forceMain = "FORCE_MAIN"
    case rectClosed = "RECT_CLOSED"
    case rectOpen = "RECT_OPEN"
    case trapezoidal = "TRAPEZOIDAL"
    case egg = "EGG"

    public var id: String { rawValue }
}

public enum SWMMForceMainEquation: String, CaseIterable, Identifiable, Codable, Sendable {
    case hw = "H-W"
    case dw = "D-W"

    public var id: String { rawValue }
    public var displayName: String {
        switch self {
        case .hw: return "Hazen-Williams (H-W)"
        case .dw: return "Darcy-Weisbach (D-W)"
        }
    }
}

public enum SWMMCurveType: String, CaseIterable, Identifiable, Codable, Sendable {
    case pump1 = "PUMP1"
    case pump2 = "PUMP2"
    case pump3 = "PUMP3"
    case pump4 = "PUMP4"
    case storage = "STORAGE"
    case rating = "RATING"
    case control = "CONTROL"

    public var id: String { rawValue }
}

public struct SWMMCurvePoint: Hashable, Codable, Sendable {
    public var x: Double
    public var y: Double

    public init(x: Double, y: Double) {
        self.x = x
        self.y = y
    }
}

public struct SWMMCurve: Identifiable, Hashable, Codable, Sendable {
    public var id: String
    public var type: SWMMCurveType
    public var points: [SWMMCurvePoint]

    public init(id: String, type: SWMMCurveType = .pump3, points: [SWMMCurvePoint] = []) {
        self.id = id
        self.type = type
        self.points = points
    }
}

public enum SWMMElementKind: String, CaseIterable, Hashable, Codable, Sendable {
    case junction = "Manhole"
    case outfall = "Outfall"
    case storage = "Storage"
    case conduit = "Conduit"
    case pump = "Pump"
    case orifice = "Orifice"
    case weir = "Weir"
    case subcatchment = "Subcatchment"

    public var isNode: Bool {
        switch self {
        case .junction, .outfall, .storage: return true
        default: return false
        }
    }
    public var isLink: Bool {
        switch self {
        case .conduit, .pump, .orifice, .weir: return true
        default: return false
        }
    }
}

public struct SWMMSelection: Hashable, Sendable {
    public var kind: SWMMElementKind
    public var id: String

    public init(kind: SWMMElementKind, id: String) {
        self.kind = kind
        self.id = id
    }
}

public struct SWMMJunction: Identifiable, Hashable, Codable, Sendable {
    public var id: String
    public var x: Double
    public var y: Double
    public var invertElev: Double
    public var maxDepth: Double
    public var initDepth: Double
    public var surchargeDepth: Double
    public var pondedArea: Double
    public var baseInflow: Double
    public var inflowTimeSeries: String
    /// Raw ground elevation from DEM/survey (never overwritten by Auto-Design).
    public var groundRaw: Double?
    /// Monotone-fitted design ground elevation derived by Auto-Design.
    public var groundDesign: Double?

    public var rimElev: Double { invertElev + maxDepth }
    public var effectiveGroundRaw: Double { groundRaw ?? rimElev }
    public var effectiveGroundDesign: Double { groundDesign ?? effectiveGroundRaw }

    public init(
        id: String,
        x: Double = 0,
        y: Double = 0,
        invertElev: Double = 100,
        maxDepth: Double = 3.0,
        initDepth: Double = 0,
        surchargeDepth: Double = 0,
        pondedArea: Double = 0,
        baseInflow: Double = 0,
        inflowTimeSeries: String = "",
        groundRaw: Double? = nil,
        groundDesign: Double? = nil
    ) {
        self.id = id
        self.x = x
        self.y = y
        self.invertElev = invertElev
        self.maxDepth = maxDepth
        self.initDepth = initDepth
        self.surchargeDepth = surchargeDepth
        self.pondedArea = pondedArea
        self.baseInflow = baseInflow
        self.inflowTimeSeries = inflowTimeSeries
        self.groundRaw = groundRaw
        self.groundDesign = groundDesign
    }
}

public struct SWMMOutfall: Identifiable, Hashable, Codable, Sendable {
    public var id: String
    public var x: Double
    public var y: Double
    public var invertElev: Double
    public var outfallType: SWMMOutfallType
    public var fixedStage: Double
    public var gated: Bool
    public var groundRaw: Double?
    public var groundDesign: Double?

    public var effectiveGroundRaw: Double { groundRaw ?? (invertElev + 2.5) }
    public var effectiveGroundDesign: Double { groundDesign ?? effectiveGroundRaw }

    public init(
        id: String,
        x: Double = 0,
        y: Double = 0,
        invertElev: Double = 95,
        outfallType: SWMMOutfallType = .free,
        fixedStage: Double = 0,
        gated: Bool = false,
        groundRaw: Double? = nil,
        groundDesign: Double? = nil
    ) {
        self.id = id
        self.x = x
        self.y = y
        self.invertElev = invertElev
        self.outfallType = outfallType
        self.fixedStage = fixedStage
        self.gated = gated
        self.groundRaw = groundRaw
        self.groundDesign = groundDesign
    }
}

public struct SWMMStorage: Identifiable, Hashable, Codable, Sendable {
    public var id: String
    public var x: Double
    public var y: Double
    public var invertElev: Double
    public var maxDepth: Double
    public var initDepth: Double
    public var coeffA: Double
    public var expB: Double
    public var constC: Double
    public var groundRaw: Double?
    public var groundDesign: Double?
    public var baseInflow: Double
    public var inflowTimeSeries: String

    public var rimElev: Double { invertElev + maxDepth }
    public var effectiveGroundRaw: Double { groundRaw ?? rimElev }
    public var effectiveGroundDesign: Double { groundDesign ?? effectiveGroundRaw }

    public init(
        id: String,
        x: Double = 0,
        y: Double = 0,
        invertElev: Double = 100,
        maxDepth: Double = 5.0,
        initDepth: Double = 0.5,
        coeffA: Double = 100.0,
        expB: Double = 0.0,
        constC: Double = 0.0,
        groundRaw: Double? = nil,
        groundDesign: Double? = nil,
        baseInflow: Double = 0,
        inflowTimeSeries: String = ""
    ) {
        self.id = id
        self.x = x
        self.y = y
        self.invertElev = invertElev
        self.maxDepth = maxDepth
        self.initDepth = initDepth
        self.coeffA = coeffA
        self.expB = expB
        self.constC = constC
        self.groundRaw = groundRaw
        self.groundDesign = groundDesign
        self.baseInflow = baseInflow
        self.inflowTimeSeries = inflowTimeSeries
    }
}

public struct SWMMConduit: Identifiable, Hashable, Codable, Sendable {
    public var id: String
    public var fromNode: String
    public var toNode: String
    public var vertices: [Point2D]
    public var length: Double
    public var roughness: Double // Manning's n
    public var inOffset: Double
    public var outOffset: Double
    public var initFlow: Double
    public var maxFlow: Double
    public var shape: SWMMConduitShape
    public var geom1: Double // Diameter or height (m or ft)
    public var geom2: Double
    public var geom3: Double
    public var geom4: Double
    public var barrels: Int

    public init(
        id: String,
        fromNode: String,
        toNode: String,
        vertices: [Point2D] = [],
        length: Double = 100,
        roughness: Double = 0.013,
        inOffset: Double = 0,
        outOffset: Double = 0,
        initFlow: Double = 0,
        maxFlow: Double = 0,
        shape: SWMMConduitShape = .circular,
        geom1: Double = 0.4,
        geom2: Double = 0,
        geom3: Double = 0,
        geom4: Double = 0,
        barrels: Int = 1
    ) {
        self.id = id
        self.fromNode = fromNode
        self.toNode = toNode
        self.vertices = vertices
        self.length = length
        self.roughness = roughness
        self.inOffset = inOffset
        self.outOffset = outOffset
        self.initFlow = initFlow
        self.maxFlow = maxFlow
        self.shape = shape
        self.geom1 = geom1
        self.geom2 = geom2
        self.geom3 = geom3
        self.geom4 = geom4
        self.barrels = barrels
    }
}

public struct SWMMPump: Identifiable, Hashable, Codable, Sendable {
    public var id: String
    public var fromNode: String
    public var toNode: String
    public var curveName: String
    public var initialStatus: String
    public var startupDepth: Double
    public var shutoffDepth: Double

    public init(id: String, fromNode: String, toNode: String, curveName: String = "*", initialStatus: String = "ON", startupDepth: Double = 0, shutoffDepth: Double = 0) {
        self.id = id
        self.fromNode = fromNode
        self.toNode = toNode
        self.curveName = curveName
        self.initialStatus = initialStatus
        self.startupDepth = startupDepth
        self.shutoffDepth = shutoffDepth
    }
}

public struct SWMMOrifice: Identifiable, Hashable, Codable, Sendable {
    public var id: String
    public var fromNode: String
    public var toNode: String
    public var type: String // SIDE / BOTTOM
    public var offset: Double
    public var dischargeCoeff: Double
    public var shape: SWMMConduitShape
    public var geom1: Double
    public var geom2: Double

    public init(id: String, fromNode: String, toNode: String, type: String = "SIDE", offset: Double = 0, dischargeCoeff: Double = 0.65, shape: SWMMConduitShape = .circular, geom1: Double = 0.3, geom2: Double = 0) {
        self.id = id
        self.fromNode = fromNode
        self.toNode = toNode
        self.type = type
        self.offset = offset
        self.dischargeCoeff = dischargeCoeff
        self.shape = shape
        self.geom1 = geom1
        self.geom2 = geom2
    }
}

public struct SWMMWeir: Identifiable, Hashable, Codable, Sendable {
    public var id: String
    public var fromNode: String
    public var toNode: String
    public var type: String // TRANSVERSE / SIDEFLOW / V-NOTCH / TRAPEZOIDAL
    public var crestHeight: Double
    public var dischargeCoeff: Double
    public var geom1: Double // height
    public var geom2: Double // length

    public init(id: String, fromNode: String, toNode: String, type: String = "TRANSVERSE", crestHeight: Double = 0, dischargeCoeff: Double = 1.84, geom1: Double = 0.5, geom2: Double = 1.0) {
        self.id = id
        self.fromNode = fromNode
        self.toNode = toNode
        self.type = type
        self.crestHeight = crestHeight
        self.dischargeCoeff = dischargeCoeff
        self.geom1 = geom1
        self.geom2 = geom2
    }
}

public struct SWMMTimeSeries: Identifiable, Hashable, Codable, Sendable {
    public var id: String
    public var entries: [(time: String, value: Double)]

    public init(id: String, entries: [(time: String, value: Double)] = [("0:00", 1.0)]) {
        self.id = id
        self.entries = entries
    }

    public static func == (lhs: SWMMTimeSeries, rhs: SWMMTimeSeries) -> Bool {
        lhs.id == rhs.id && lhs.entries.count == rhs.entries.count &&
        zip(lhs.entries, rhs.entries).allSatisfy { $0.time == $1.time && $0.value == $1.value }
    }

    public func hash(into hasher: inout Hasher) {
        hasher.combine(id)
        for e in entries {
            hasher.combine(e.time)
            hasher.combine(e.value)
        }
    }

    enum CodingKeys: String, CodingKey { case id, times, values }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        let times = try c.decode([String].self, forKey: .times)
        let values = try c.decode([Double].self, forKey: .values)
        entries = Array(zip(times, values)).map { ($0.0, $0.1) }
    }
    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(id, forKey: .id)
        try c.encode(entries.map(\.time), forKey: .times)
        try c.encode(entries.map(\.value), forKey: .values)
    }
}

public struct SWMMOptions: Hashable, Codable, Sendable {
    public var flowUnits: SWMMFlowUnits = .lps
    public var routingModel: SWMMRoutingModel = .dynwave
    public var forceMainEquation: SWMMForceMainEquation = .hw
    public var startDate: String = "01/01/2026"
    public var startTime: String = "00:00:00"
    public var reportStartDate: String = "01/01/2026"
    public var reportStartTime: String = "00:00:00"
    public var endDate: String = "01/01/2026"
    public var endTime: String = "06:00:00"
    public var reportStep: String = "00:15:00"
    public var wetStep: String = "00:05:00"
    public var dryStep: String = "01:00:00"
    public var routingStep: String = "00:00:30"
    public var minSlope: Double = 0.0
    public var headTolerance: Double = 0.0015

    public init() {}
}

public struct SWMMRainGage: Identifiable, Hashable, Codable, Sendable {
    public var id: String
    public var format: String // INTENSITY | VOLUME | CUMULATIVE
    public var interval: String // e.g. "0:05"
    public var scf: Double // Snow catch factor
    public var seriesName: String

    public init(id: String, format: String = "INTENSITY", interval: String = "0:05", scf: Double = 1.0, seriesName: String) {
        self.id = id
        self.format = format
        self.interval = interval
        self.scf = scf
        self.seriesName = seriesName
    }
}

public struct SWMMSubcatchment: Identifiable, Hashable, Codable, Sendable {
    public var id: String
    public var rainGage: String
    public var outlet: String
    public var area: Double // ha (SI) or acres (US)
    public var impervPct: Double // 0..100
    public var width: Double // m (SI) or ft (US)
    public var slopePct: Double // %
    public var curbLength: Double
    public var nImperv: Double
    public var nPerv: Double
    public var sImperv: Double // mm (SI) or in (US)
    public var sPerv: Double   // mm (SI) or in (US)
    public var pctZero: Double
    public var maxRate: Double // Horton f0 (mm/hr or in/hr)
    public var minRate: Double // Horton f_inf (mm/hr or in/hr)
    public var decay: Double   // Horton decay (1/hr)
    public var dryTime: Double // days
    public var maxInfil: Double
    public var polygon: [Point2D]

    public init(
        id: String,
        rainGage: String,
        outlet: String,
        area: Double,
        impervPct: Double = 60.0,
        width: Double = 50.0,
        slopePct: Double = 2.0,
        curbLength: Double = 0.0,
        nImperv: Double = 0.012,
        nPerv: Double = 0.10,
        sImperv: Double = 1.5,
        sPerv: Double = 4.0,
        pctZero: Double = 25.0,
        maxRate: Double = 75.0,
        minRate: Double = 10.0,
        decay: Double = 4.0,
        dryTime: Double = 7.0,
        maxInfil: Double = 0.0,
        polygon: [Point2D] = []
    ) {
        self.id = id
        self.rainGage = rainGage
        self.outlet = outlet
        self.area = area
        self.impervPct = impervPct
        self.width = width
        self.slopePct = slopePct
        self.curbLength = curbLength
        self.nImperv = nImperv
        self.nPerv = nPerv
        self.sImperv = sImperv
        self.sPerv = sPerv
        self.pctZero = pctZero
        self.maxRate = maxRate
        self.minRate = minRate
        self.decay = decay
        self.dryTime = dryTime
        self.maxInfil = maxInfil
        self.polygon = polygon
    }

    /// Unsigned polygon area in raw coordinate square units via the Shoelace formula.
    public static func polygonAreaSquareUnits(_ polygon: [Point2D]) -> Double {
        guard polygon.count >= 3 else { return 0 }
        var sum = 0.0
        for i in 0..<polygon.count {
            let a = polygon[i]
            let b = polygon[(i + 1) % polygon.count]
            sum += (a.x * b.y) - (b.x * a.y)
        }
        return abs(sum) * 0.5
    }

    /// Area-weighted centroid of a polygon (falls back to vertex average if degenerate).
    public static func polygonCentroid(_ polygon: [Point2D]) -> Point2D? {
        guard !polygon.isEmpty else { return nil }
        guard polygon.count >= 3 else {
            let cx = polygon.reduce(0.0) { $0 + $1.x } / Double(polygon.count)
            let cy = polygon.reduce(0.0) { $0 + $1.y } / Double(polygon.count)
            return Point2D(x: cx, y: cy)
        }
        var signedArea2 = 0.0
        var cx = 0.0
        var cy = 0.0
        for i in 0..<polygon.count {
            let a = polygon[i]
            let b = polygon[(i + 1) % polygon.count]
            let cross = a.x * b.y - b.x * a.y
            signedArea2 += cross
            cx += (a.x + b.x) * cross
            cy += (a.y + b.y) * cross
        }
        if abs(signedArea2) > 1e-9 {
            return Point2D(x: cx / (3.0 * signedArea2), y: cy / (3.0 * signedArea2))
        }
        let avgX = polygon.reduce(0.0) { $0 + $1.x } / Double(polygon.count)
        let avgY = polygon.reduce(0.0) { $0 + $1.y } / Double(polygon.count)
        return Point2D(x: avgX, y: avgY)
    }

    /// Standard ray-casting point-in-polygon test.
    public static func pointInPolygon(_ point: Point2D, polygon: [Point2D]) -> Bool {
        guard polygon.count >= 3 else { return false }
        var inside = false
        var j = polygon.count - 1
        for i in 0..<polygon.count {
            let pi = polygon[i]
            let pj = polygon[j]
            if ((pi.y > point.y) != (pj.y > point.y)) {
                let xIntersect = (pj.x - pi.x) * (point.y - pi.y) / ((pj.y - pi.y) + 1e-18) + pi.x
                if point.x < xIntersect {
                    inside.toggle()
                }
            }
            j = i
        }
        return inside
    }

    /// Computes subcatchment area in SWMM model units (hectares for SI, acres for US Customary).
    /// When CRS is WGS84 degrees, converts polygon vertices to local tangent-plane meters first.
    public static func computedArea(polygon: [Point2D], isSI: Bool, crs: CRSDefinition? = nil) -> Double {
        guard polygon.count >= 3 else { return 0 }
        var metricOrModelPts = polygon
        var areaInSqMeters = false
        if case .wgs84 = crs {
            let meanLat = polygon.reduce(0.0) { $0 + $1.y } / Double(polygon.count)
            let meanLon = polygon.reduce(0.0) { $0 + $1.x } / Double(polygon.count)
            let mPerDegLat = 111_132.92 - 559.82 * cos(2 * meanLat * .pi / 180.0)
            let mPerDegLon = 111_412.84 * cos(meanLat * .pi / 180.0)
            metricOrModelPts = polygon.map { p in
                Point2D(x: (p.x - meanLon) * mPerDegLon, y: (p.y - meanLat) * mPerDegLat)
            }
            areaInSqMeters = true
        }
        let rawArea = polygonAreaSquareUnits(metricOrModelPts)
        let areaVal: Double
        if isSI {
            areaVal = rawArea / 10_000.0 // m² -> ha
        } else if areaInSqMeters {
            areaVal = rawArea / 4_046.8564224 // m² -> acres
        } else {
            areaVal = rawArea / 43_560.0 // ft² -> acres
        }
        return max(0.001, (areaVal * 10_000.0).rounded() / 10_000.0)
    }

    /// Characteristic overland flow width estimate (~sqrt(area)) in meters (SI) or feet (US).
    public static func suggestedWidth(areaInModelUnits: Double, isSI: Bool) -> Double {
        let sq = isSI ? areaInModelUnits * 10_000.0 : areaInModelUnits * 43_560.0
        let w = sqrt(max(1.0, sq))
        let minW = isSI ? 5.0 : 15.0
        return max(minW, (w * 10.0).rounded() / 10.0)
    }
}

public struct SWMMModel: Hashable, Codable, Sendable {
    public var title: [String] = []
    public var options: SWMMOptions = SWMMOptions()
    public var rainGages: [SWMMRainGage] = []
    public var subcatchments: [SWMMSubcatchment] = []
    public var junctions: [SWMMJunction] = []
    public var outfalls: [SWMMOutfall] = []
    public var storages: [SWMMStorage] = []
    public var conduits: [SWMMConduit] = []
    public var pumps: [SWMMPump] = []
    public var orifices: [SWMMOrifice] = []
    public var weirs: [SWMMWeir] = []
    public var curves: [SWMMCurve] = []
    public var timeSeries: [SWMMTimeSeries] = []
    public var liftStations: [SWMMLiftStationRecord] = []
    public var surfaceMesh: SWMMSurfaceMesh = SWMMSurfaceMesh()
    public var extraSections: [String: [String]] = [:]

    // Elevation provenance & metadata (Part A9 + T2/T4/T6/T7/T9)
    public var elevationSource: String = "Unknown"
    public var elevationResolutionMeters: Double = 0.0
    public var elevationMetadata: ElevationProjectMetadata = ElevationProjectMetadata()
    public var elevationProvenance: [String: ElevationProvenance] = [:]

    // Defaults for new elements
    public var defaultDiameter: Double = 0.4
    public var defaultRoughness: Double = 0.013
    public var defaultMaxDepth: Double = 3.0

    public init() {}

    public var allNodeIDs: [String] {
        junctions.map(\.id) + outfalls.map(\.id) + storages.map(\.id)
    }

    public var allLinkIDs: [String] {
        conduits.map(\.id) + pumps.map(\.id) + orifices.map(\.id) + weirs.map(\.id)
    }

    public func nodeCoordinate(_ id: String) -> Point2D? {
        if let j = junctions.first(where: { $0.id == id }) { return Point2D(x: j.x, y: j.y) }
        if let o = outfalls.first(where: { $0.id == id }) { return Point2D(x: o.x, y: o.y) }
        if let s = storages.first(where: { $0.id == id }) { return Point2D(x: s.x, y: s.y) }
        return nil
    }

    public func nodeCoordinatesMap() -> [String: Point2D] {
        var map: [String: Point2D] = [:]
        for j in junctions { map[j.id] = Point2D(x: j.x, y: j.y) }
        for o in outfalls { map[o.id] = Point2D(x: o.x, y: o.y) }
        for s in storages { map[s.id] = Point2D(x: s.x, y: s.y) }
        return map
    }

    public func nodeKind(_ id: String) -> SWMMElementKind? {
        if junctions.contains(where: { $0.id == id }) { return .junction }
        if outfalls.contains(where: { $0.id == id }) { return .outfall }
        if storages.contains(where: { $0.id == id }) { return .storage }
        return nil
    }

    public func linkKind(_ id: String) -> SWMMElementKind? {
        if conduits.contains(where: { $0.id == id }) { return .conduit }
        if pumps.contains(where: { $0.id == id }) { return .pump }
        if orifices.contains(where: { $0.id == id }) { return .orifice }
        if weirs.contains(where: { $0.id == id }) { return .weir }
        return nil
    }

    public func linkEndpoints(_ id: String) -> (start: String, end: String, vertices: [Point2D])? {
        if let c = conduits.first(where: { $0.id == id }) { return (c.fromNode, c.toNode, c.vertices) }
        if let p = pumps.first(where: { $0.id == id }) { return (p.fromNode, p.toNode, []) }
        if let o = orifices.first(where: { $0.id == id }) { return (o.fromNode, o.toNode, []) }
        if let w = weirs.first(where: { $0.id == id }) { return (w.fromNode, w.toNode, []) }
        return nil
    }

    public func polyline(for linkID: String) -> [Point2D] {
        guard let ep = linkEndpoints(linkID),
              let p1 = nodeCoordinate(ep.start),
              let p2 = nodeCoordinate(ep.end) else { return [] }
        return [p1] + ep.vertices + [p2]
    }

    public var computedBounds: BoundingBox {
        var pts: [Point2D] = []
        for j in junctions { pts.append(Point2D(x: j.x, y: j.y)) }
        for o in outfalls { pts.append(Point2D(x: o.x, y: o.y)) }
        for s in storages { pts.append(Point2D(x: s.x, y: s.y)) }
        for c in conduits { pts.append(contentsOf: c.vertices) }
        for sc in subcatchments { pts.append(contentsOf: sc.polygon) }
        for v in surfaceMesh.vertices { pts.append(Point2D(x: v.x, y: v.y)) }
        if pts.isEmpty { return BoundingBox(minX: 0, minY: 0, maxX: 1000, maxY: 1000) }
        var minX = Double.infinity, minY = Double.infinity, maxX = -Double.infinity, maxY = -Double.infinity
        for p in pts {
            minX = min(minX, p.x); minY = min(minY, p.y)
            maxX = max(maxX, p.x); maxY = max(maxY, p.y)
        }
        if minX == maxX { minX -= 50; maxX += 50 }
        if minY == maxY { minY -= 50; maxY += 50 }
        return BoundingBox(minX: minX, minY: minY, maxX: maxX, maxY: maxY)
    }

    public func nearestNodeID(to point: Point2D) -> String? {
        var bestID: String? = nil
        var bestDist = Double.infinity
        for j in junctions {
            let d = hypot(j.x - point.x, j.y - point.y)
            if d < bestDist { bestDist = d; bestID = j.id }
        }
        for s in storages {
            let d = hypot(s.x - point.x, s.y - point.y)
            if d < bestDist { bestDist = d; bestID = s.id }
        }
        for o in outfalls {
            let d = hypot(o.x - point.x, o.y - point.y)
            if d < bestDist { bestDist = d; bestID = o.id }
        }
        return bestID
    }

    /// Ensures at least one valid RainGage and associated TimeSeries exist for stormwater simulation.
    @discardableResult
    public mutating func ensureDefaultRainGage() -> String {
        if let existing = rainGages.first {
            if !timeSeries.contains(where: { $0.id == existing.seriesName }) {
                let isSI = options.flowUnits.isSI
                let factor = isSI ? 1.0 : (1.0 / 25.4)
                timeSeries.append(SWMMTimeSeries(id: existing.seriesName, entries: [
                    ("0:00", 5.0 * factor), ("0:15", 18.0 * factor), ("0:30", 42.0 * factor),
                    ("0:45", 65.0 * factor), ("1:00", 35.0 * factor), ("1:15", 15.0 * factor),
                    ("1:30", 6.0 * factor), ("2:00", 0.0)
                ]))
            }
            return existing.id
        }
        let tsID = "STORM-10YR"
        let isSI = options.flowUnits.isSI
        let factor = isSI ? 1.0 : (1.0 / 25.4)
        if !timeSeries.contains(where: { $0.id == tsID }) {
            timeSeries.append(SWMMTimeSeries(id: tsID, entries: [
                ("0:00", 5.0 * factor), ("0:15", 18.0 * factor), ("0:30", 42.0 * factor),
                ("0:45", 65.0 * factor), ("1:00", 35.0 * factor), ("1:15", 15.0 * factor),
                ("1:30", 6.0 * factor), ("2:00", 0.0)
            ]))
        }
        let rg = SWMMRainGage(id: "RG-1", format: "INTENSITY", interval: "0:15", scf: 1.0, seriesName: tsID)
        rainGages.append(rg)
        return rg.id
    }

    public func nextID(for kind: SWMMElementKind) -> String {
        let prefix: String
        let used: Set<String>
        switch kind {
        case .junction: prefix = "MH-"; used = Set(allNodeIDs)
        case .outfall: prefix = "OF-"; used = Set(allNodeIDs)
        case .storage: prefix = "SU-"; used = Set(allNodeIDs)
        case .conduit: prefix = "C-"; used = Set(allLinkIDs)
        case .pump: prefix = "PMP-"; used = Set(allLinkIDs)
        case .orifice: prefix = "OR-"; used = Set(allLinkIDs)
        case .weir: prefix = "W-"; used = Set(allLinkIDs)
        case .subcatchment: prefix = "SC-"; used = Set(subcatchments.map(\.id))
        }
        var n = 1
        while used.contains("\(prefix)\(n)") { n += 1 }
        return "\(prefix)\(n)"
    }

    public mutating func setNodeCoordinate(id: String, to point: Point2D) {
        if let i = junctions.firstIndex(where: { $0.id == id }) { junctions[i].x = point.x; junctions[i].y = point.y }
        else if let i = outfalls.firstIndex(where: { $0.id == id }) { outfalls[i].x = point.x; outfalls[i].y = point.y }
        else if let i = storages.firstIndex(where: { $0.id == id }) { storages[i].x = point.x; storages[i].y = point.y }
    }

    public mutating func deleteElement(_ sel: SWMMSelection) {
        switch sel.kind {
        case .junction:
            junctions.removeAll { $0.id == sel.id }
            elevationProvenance.removeValue(forKey: sel.id)
            removeConnectedLinks(nodeID: sel.id)
            reassignOrphanedSubcatchments(deletedNodeID: sel.id)
        case .outfall:
            outfalls.removeAll { $0.id == sel.id }
            elevationProvenance.removeValue(forKey: sel.id)
            removeConnectedLinks(nodeID: sel.id)
            reassignOrphanedSubcatchments(deletedNodeID: sel.id)
        case .storage:
            storages.removeAll { $0.id == sel.id }
            elevationProvenance.removeValue(forKey: sel.id)
            removeConnectedLinks(nodeID: sel.id)
            reassignOrphanedSubcatchments(deletedNodeID: sel.id)
        case .conduit:
            conduits.removeAll { $0.id == sel.id }
        case .pump:
            pumps.removeAll { $0.id == sel.id }
        case .orifice:
            orifices.removeAll { $0.id == sel.id }
        case .weir:
            weirs.removeAll { $0.id == sel.id }
        case .subcatchment:
            subcatchments.removeAll { $0.id == sel.id }
        }
    }

    private mutating func reassignOrphanedSubcatchments(deletedNodeID: String) {
        for i in subcatchments.indices where subcatchments[i].outlet == deletedNodeID {
            if let center = SWMMSubcatchment.polygonCentroid(subcatchments[i].polygon),
               let nearest = nearestNodeID(to: center) {
                subcatchments[i].outlet = nearest
            } else {
                subcatchments[i].outlet = allNodeIDs.first ?? ""
            }
        }
    }

    private mutating func removeConnectedLinks(nodeID: String) {
        conduits.removeAll { $0.fromNode == nodeID || $0.toNode == nodeID }
        pumps.removeAll { $0.fromNode == nodeID || $0.toNode == nodeID }
        orifices.removeAll { $0.fromNode == nodeID || $0.toNode == nodeID }
        weirs.removeAll { $0.fromNode == nodeID || $0.toNode == nodeID }
    }

    @discardableResult
    public mutating func reverseLink(id: String) -> Bool {
        if let i = conduits.firstIndex(where: { $0.id == id }) {
            let oldFrom = conduits[i].fromNode
            conduits[i].fromNode = conduits[i].toNode
            conduits[i].toNode = oldFrom
            conduits[i].vertices.reverse()
            let oldIn = conduits[i].inOffset
            conduits[i].inOffset = conduits[i].outOffset
            conduits[i].outOffset = oldIn
            return true
        }
        if let i = pumps.firstIndex(where: { $0.id == id }) {
            let oldFrom = pumps[i].fromNode
            pumps[i].fromNode = pumps[i].toNode
            pumps[i].toNode = oldFrom
            return true
        }
        if let i = orifices.firstIndex(where: { $0.id == id }) {
            let oldFrom = orifices[i].fromNode
            orifices[i].fromNode = orifices[i].toNode
            orifices[i].toNode = oldFrom
            return true
        }
        if let i = weirs.firstIndex(where: { $0.id == id }) {
            let oldFrom = weirs[i].fromNode
            weirs[i].fromNode = weirs[i].toNode
            weirs[i].toNode = oldFrom
            return true
        }
        return false
    }

    public static func sampleGravitySewer() -> SWMMModel {
        var m = SWMMModel()
        m.title = ["Sample Sanitary Sewer Network (SWMM 5)"]
        m.options.flowUnits = .lps
        m.options.routingModel = .dynwave
        m.junctions = [
            SWMMJunction(id: "MH-1", x: 0, y: 200, invertElev: 105.0, maxDepth: 3.0, baseInflow: 12.0),
            SWMMJunction(id: "MH-2", x: 120, y: 200, invertElev: 103.5, maxDepth: 3.0, baseInflow: 8.0),
            SWMMJunction(id: "MH-3", x: 240, y: 200, invertElev: 102.0, maxDepth: 3.0, baseInflow: 5.0)
        ]
        m.outfalls = [
            SWMMOutfall(id: "OF-1", x: 360, y: 200, invertElev: 100.5, outfallType: .free)
        ]
        m.conduits = [
            SWMMConduit(id: "C-1", fromNode: "MH-1", toNode: "MH-2", length: 120, roughness: 0.013, geom1: 0.4),
            SWMMConduit(id: "C-2", fromNode: "MH-2", toNode: "MH-3", length: 120, roughness: 0.013, geom1: 0.4),
            SWMMConduit(id: "C-3", fromNode: "MH-3", toNode: "OF-1", length: 120, roughness: 0.013, geom1: 0.5)
        ]
        return m
    }
}
