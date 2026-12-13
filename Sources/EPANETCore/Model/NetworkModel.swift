import Foundation

// MARK: - Basic Geometry & Enumerations

public struct Point2D: Hashable, Codable, Sendable {
    public var x: Double
    public var y: Double

    public init(x: Double = 0, y: Double = 0) {
        self.x = x
        self.y = y
    }
}

public struct BoundingBox: Hashable, Codable, Sendable {
    public var minX: Double
    public var minY: Double
    public var maxX: Double
    public var maxY: Double

    public init(minX: Double, minY: Double, maxX: Double, maxY: Double) {
        self.minX = minX
        self.minY = minY
        self.maxX = maxX
        self.maxY = maxY
    }

    public var width: Double { maxX - minX }
    public var height: Double { maxY - minY }
    public var center: Point2D { Point2D(x: (minX + maxX) / 2, y: (minY + maxY) / 2) }
}

public enum FlowUnit: String, CaseIterable, Codable, Sendable, Identifiable {
    case cfs = "CFS"
    case gpm = "GPM"
    case mgd = "MGD"
    case imgd = "IMGD"
    case afd = "AFD"
    case lps = "LPS"
    case lpm = "LPM"
    case mld = "MLD"
    case cmh = "CMH"
    case cmd = "CMD"
    case cms = "CMS"

    public var id: String { rawValue }

    public var isSI: Bool {
        switch self {
        case .cfs, .gpm, .mgd, .imgd, .afd: return false
        case .lps, .lpm, .mld, .cmh, .cmd, .cms: return true
        }
    }

    public var flowLabel: String {
        switch self {
        case .cfs: return "cfs"
        case .gpm: return "GPM"
        case .mgd: return "MGD"
        case .imgd: return "IMGD"
        case .afd: return "AFD"
        case .lps: return "L/s"
        case .lpm: return "L/min"
        case .mld: return "MLD"
        case .cmh: return "m³/h"
        case .cmd: return "m³/d"
        case .cms: return "m³/s"
        }
    }

    public var lengthLabel: String { isSI ? "m" : "ft" }
    public var diameterLabel: String { isSI ? "mm" : "in" }
    public var pressureLabel: String { isSI ? "m" : "psi" }
    public var headLabel: String { isSI ? "m" : "ft" }
    public var velocityLabel: String { isSI ? "m/s" : "ft/s" }
    public var unitHeadlossLabel: String { isSI ? "m/km" : "ft/kft" }
    public var volumeLabel: String { isSI ? "m³" : "ft³" }
}

public enum HeadlossFormula: String, CaseIterable, Codable, Sendable, Identifiable {
    case hw = "H-W"
    case dw = "D-W"
    case cm = "C-M"

    public var id: String { rawValue }
    public var displayName: String {
        switch self {
        case .hw: return "H-W (Hazen-Williams)"
        case .dw: return "D-W (Darcy-Weisbach)"
        case .cm: return "C-M (Chezy-Manning)"
        }
    }
}

public enum DemandModelType: String, CaseIterable, Codable, Sendable, Identifiable {
    case dda = "DDA"
    case pda = "PDA"

    public var id: String { rawValue }
    public var displayName: String {
        switch self {
        case .dda: return "DDA (Demand Driven)"
        case .pda: return "PDA (Pressure Driven)"
        }
    }
}

public enum QualityAnalysisType: String, CaseIterable, Codable, Sendable, Identifiable {
    case none = "None"
    case chemical = "Chemical"
    case age = "Age"
    case trace = "Trace"

    public var id: String { rawValue }
}

public enum SourceQualityType: String, CaseIterable, Codable, Sendable, Identifiable {
    case concen = "CONCEN"
    case mass = "MASS"
    case setpoint = "SETPOINT"
    case flowpaced = "FLOWPACED"

    public var id: String { rawValue }
}

public enum TankMixingModel: String, CaseIterable, Codable, Sendable, Identifiable {
    case mixed = "MIXED"
    case twoComp = "2COMP"
    case fifo = "FIFO"
    case lifo = "LIFO"

    public var id: String { rawValue }
}

public enum PipeInitialStatus: String, CaseIterable, Codable, Sendable, Identifiable {
    case open = "Open"
    case closed = "Closed"
    case cv = "CV"

    public var id: String { rawValue }
}

public enum ValveType: String, CaseIterable, Codable, Sendable, Identifiable {
    case prv = "PRV"
    case psv = "PSV"
    case pbv = "PBV"
    case fcv = "FCV"
    case tcv = "TCV"
    case gpv = "GPV"

    public var id: String { rawValue }
}

public enum ValveFixedStatus: String, CaseIterable, Codable, Sendable, Identifiable {
    case none = "None"
    case open = "Open"
    case closed = "Closed"

    public var id: String { rawValue }
}

public enum CurveType: String, CaseIterable, Codable, Sendable, Identifiable {
    case pump = "PUMP"
    case efficiency = "EFFICIENCY"
    case volume = "VOLUME"
    case headloss = "HEADLOSS"
    case generic = "GENERIC"

    public var id: String { rawValue }
}

public enum ReportStatistic: String, CaseIterable, Codable, Sendable, Identifiable {
    case none = "None"
    case average = "Average"
    case minimum = "Minimum"
    case maximum = "Maximum"
    case range = "Range"

    public var id: String { rawValue }
}

public enum MapUnits: String, CaseIterable, Codable, Sendable, Identifiable {
    case none = "None"
    case feet = "Feet"
    case meters = "Meters"
    case degrees = "Degrees"

    public var id: String { rawValue }
}

// MARK: - Network Elements (Exact EPANET 2.2 Schema)

public struct DemandCategory: Hashable, Codable, Sendable, Identifiable {
    public var id: UUID
    public var baseDemand: Double
    public var pattern: String
    public var category: String

    public init(id: UUID = UUID(), baseDemand: Double = 0, pattern: String = "", category: String = "") {
        self.id = id
        self.baseDemand = baseDemand
        self.pattern = pattern
        self.category = category
    }
}

public struct Junction: Hashable, Codable, Sendable, Identifiable {
    public var id: String
    public var x: Double
    public var y: Double
    public var description: String
    public var tag: String
    public var elevation: Double
    public var baseDemand: Double
    public var demandPattern: String
    public var demandCategories: [DemandCategory]
    public var emitterCoeff: Double?
    public var initialQuality: Double
    public var sourceType: SourceQualityType?
    public var sourceQuality: Double?
    public var sourcePattern: String

    public init(
        id: String,
        x: Double = 0,
        y: Double = 0,
        description: String = "",
        tag: String = "",
        elevation: Double = 0,
        baseDemand: Double = 0,
        demandPattern: String = "",
        demandCategories: [DemandCategory] = [],
        emitterCoeff: Double? = nil,
        initialQuality: Double = 0,
        sourceType: SourceQualityType? = nil,
        sourceQuality: Double? = nil,
        sourcePattern: String = ""
    ) {
        self.id = id
        self.x = x
        self.y = y
        self.description = description
        self.tag = tag
        self.elevation = elevation
        self.baseDemand = baseDemand
        self.demandPattern = demandPattern
        self.demandCategories = demandCategories
        self.emitterCoeff = emitterCoeff
        self.initialQuality = initialQuality
        self.sourceType = sourceType
        self.sourceQuality = sourceQuality
        self.sourcePattern = sourcePattern
    }
}

public struct Reservoir: Hashable, Codable, Sendable, Identifiable {
    public var id: String
    public var x: Double
    public var y: Double
    public var description: String
    public var tag: String
    public var totalHead: Double
    public var headPattern: String
    public var initialQuality: Double
    public var sourceType: SourceQualityType?
    public var sourceQuality: Double?
    public var sourcePattern: String

    public init(
        id: String,
        x: Double = 0,
        y: Double = 0,
        description: String = "",
        tag: String = "",
        totalHead: Double = 0,
        headPattern: String = "",
        initialQuality: Double = 0,
        sourceType: SourceQualityType? = nil,
        sourceQuality: Double? = nil,
        sourcePattern: String = ""
    ) {
        self.id = id
        self.x = x
        self.y = y
        self.description = description
        self.tag = tag
        self.totalHead = totalHead
        self.headPattern = headPattern
        self.initialQuality = initialQuality
        self.sourceType = sourceType
        self.sourceQuality = sourceQuality
        self.sourcePattern = sourcePattern
    }
}

public struct Tank: Hashable, Codable, Sendable, Identifiable {
    public var id: String
    public var x: Double
    public var y: Double
    public var description: String
    public var tag: String
    public var elevation: Double
    public var initLevel: Double
    public var minLevel: Double
    public var maxLevel: Double
    public var diameter: Double
    public var minVolume: Double
    public var volumeCurve: String
    public var canOverflow: Bool
    public var mixingModel: TankMixingModel
    public var mixingFraction: Double?
    public var reactionCoeff: Double?
    public var initialQuality: Double
    public var sourceType: SourceQualityType?
    public var sourceQuality: Double?
    public var sourcePattern: String

    public init(
        id: String,
        x: Double = 0,
        y: Double = 0,
        description: String = "",
        tag: String = "",
        elevation: Double = 0,
        initLevel: Double = 10,
        minLevel: Double = 0,
        maxLevel: Double = 20,
        diameter: Double = 50,
        minVolume: Double = 0,
        volumeCurve: String = "",
        canOverflow: Bool = false,
        mixingModel: TankMixingModel = .mixed,
        mixingFraction: Double? = nil,
        reactionCoeff: Double? = nil,
        initialQuality: Double = 0,
        sourceType: SourceQualityType? = nil,
        sourceQuality: Double? = nil,
        sourcePattern: String = ""
    ) {
        self.id = id
        self.x = x
        self.y = y
        self.description = description
        self.tag = tag
        self.elevation = elevation
        self.initLevel = initLevel
        self.minLevel = minLevel
        self.maxLevel = maxLevel
        self.diameter = diameter
        self.minVolume = minVolume
        self.volumeCurve = volumeCurve
        self.canOverflow = canOverflow
        self.mixingModel = mixingModel
        self.mixingFraction = mixingFraction
        self.reactionCoeff = reactionCoeff
        self.initialQuality = initialQuality
        self.sourceType = sourceType
        self.sourceQuality = sourceQuality
        self.sourcePattern = sourcePattern
    }
}

public struct Pipe: Hashable, Codable, Sendable, Identifiable {
    public var id: String
    public var startNode: String
    public var endNode: String
    public var vertices: [Point2D]
    public var description: String
    public var tag: String
    public var length: Double
    public var diameter: Double
    public var roughness: Double
    public var minorLoss: Double
    public var initialStatus: PipeInitialStatus
    public var bulkCoeff: Double?
    public var wallCoeff: Double?

    public init(
        id: String,
        startNode: String,
        endNode: String,
        vertices: [Point2D] = [],
        description: String = "",
        tag: String = "",
        length: Double = 1000,
        diameter: Double = 12,
        roughness: Double = 100,
        minorLoss: Double = 0,
        initialStatus: PipeInitialStatus = .open,
        bulkCoeff: Double? = nil,
        wallCoeff: Double? = nil
    ) {
        self.id = id
        self.startNode = startNode
        self.endNode = endNode
        self.vertices = vertices
        self.description = description
        self.tag = tag
        self.length = length
        self.diameter = diameter
        self.roughness = roughness
        self.minorLoss = minorLoss
        self.initialStatus = initialStatus
        self.bulkCoeff = bulkCoeff
        self.wallCoeff = wallCoeff
    }
}

public struct Pump: Hashable, Codable, Sendable, Identifiable {
    public var id: String
    public var startNode: String
    public var endNode: String
    public var vertices: [Point2D]
    public var description: String
    public var tag: String
    public var pumpCurve: String
    public var power: Double?
    public var speed: Double?
    public var speedPattern: String
    public var initialStatus: String // "Open" or "Closed" or speed override
    public var efficiencyCurve: String
    public var energyPrice: Double?
    public var pricePattern: String

    public init(
        id: String,
        startNode: String,
        endNode: String,
        vertices: [Point2D] = [],
        description: String = "",
        tag: String = "",
        pumpCurve: String = "",
        power: Double? = nil,
        speed: Double? = nil,
        speedPattern: String = "",
        initialStatus: String = "Open",
        efficiencyCurve: String = "",
        energyPrice: Double? = nil,
        pricePattern: String = ""
    ) {
        self.id = id
        self.startNode = startNode
        self.endNode = endNode
        self.vertices = vertices
        self.description = description
        self.tag = tag
        self.pumpCurve = pumpCurve
        self.power = power
        self.speed = speed
        self.speedPattern = speedPattern
        self.initialStatus = initialStatus
        self.efficiencyCurve = efficiencyCurve
        self.energyPrice = energyPrice
        self.pricePattern = pricePattern
    }
}

public struct Valve: Hashable, Codable, Sendable, Identifiable {
    public var id: String
    public var startNode: String
    public var endNode: String
    public var vertices: [Point2D]
    public var description: String
    public var tag: String
    public var diameter: Double
    public var valveType: ValveType
    public var setting: String // Double or Curve ID for GPV
    public var minorLoss: Double
    public var fixedStatus: ValveFixedStatus

    public init(
        id: String,
        startNode: String,
        endNode: String,
        vertices: [Point2D] = [],
        description: String = "",
        tag: String = "",
        diameter: Double = 12,
        valveType: ValveType = .prv,
        setting: String = "0",
        minorLoss: Double = 0,
        fixedStatus: ValveFixedStatus = .none
    ) {
        self.id = id
        self.startNode = startNode
        self.endNode = endNode
        self.vertices = vertices
        self.description = description
        self.tag = tag
        self.diameter = diameter
        self.valveType = valveType
        self.setting = setting
        self.minorLoss = minorLoss
        self.fixedStatus = fixedStatus
    }
}

public struct MapLabel: Hashable, Codable, Sendable, Identifiable {
    public var id: UUID
    public var x: Double
    public var y: Double
    public var text: String
    public var anchorNode: String

    public init(id: UUID = UUID(), x: Double, y: Double, text: String, anchorNode: String = "") {
        self.id = id
        self.x = x
        self.y = y
        self.text = text
        self.anchorNode = anchorNode
    }
}

public struct TimePattern: Hashable, Codable, Sendable, Identifiable {
    public var id: String
    public var comment: String
    public var multipliers: [Double]

    public init(id: String, comment: String = "", multipliers: [Double] = [1.0]) {
        self.id = id
        self.comment = comment
        self.multipliers = multipliers
    }
}

public struct DataCurve: Hashable, Codable, Sendable, Identifiable {
    public var id: String
    public var curveType: CurveType
    public var comment: String
    public var points: [Point2D]

    public init(id: String, curveType: CurveType = .pump, comment: String = "", points: [Point2D] = []) {
        self.id = id
        self.curveType = curveType
        self.comment = comment
        self.points = points
    }
}

public struct RuleControl: Hashable, Codable, Sendable, Identifiable {
    public var id: UUID
    public var name: String
    public var lines: [String]

    public init(id: UUID = UUID(), name: String, lines: [String] = []) {
        self.id = id
        self.name = name
        self.lines = lines
    }
}

// MARK: - Options & Defaults (Exact EPANET 2.2 Categories)

public struct HydraulicOptions: Hashable, Codable, Sendable {
    public var flowUnits: FlowUnit = .gpm
    public var headlossFormula: HeadlossFormula = .hw
    public var specificGravity: Double = 1.0
    public var relativeViscosity: Double = 1.0
    public var maxTrials: Int = 40
    public var accuracy: Double = 0.001
    public var unbalanced: String = "Continue 10"
    public var defaultPattern: String = ""
    public var demandMultiplier: Double = 1.0
    public var emitterExponent: Double = 0.5
    public var demandModel: DemandModelType = .dda
    public var minimumPressure: Double = 0.0
    public var requiredPressure: Double = 0.1
    public var pressureExponent: Double = 0.5
    public var checkFreq: Int = 2
    public var maxCheck: Int = 10
    public var dampLimit: Double = 0.0
    public var headError: Double = 0.0
    public var flowChange: Double = 0.0
    public var pressureUnits: String = ""

    public init() {}
}

public struct QualityOptions: Hashable, Codable, Sendable {
    public var analysisType: QualityAnalysisType = .none
    public var chemicalName: String = "Chlorine"
    public var chemicalUnits: String = "mg/L"
    public var traceNode: String = ""
    public var relativeDiffusivity: Double = 1.0
    public var tolerance: Double = 0.01

    public init() {}
}

public struct ReactionOptions: Hashable, Codable, Sendable {
    public var bulkOrder: Double = 1.0
    public var wallOrder: Double = 1.0
    public var tankOrder: Double = 1.0
    public var globalBulk: Double = 0.0
    public var globalWall: Double = 0.0
    public var limitingPotential: Double = 0.0
    public var roughnessCorrelation: Double = 0.0

    public init() {}
}

public struct TimeOptions: Hashable, Codable, Sendable {
    public var duration: String = "0:00"
    public var hydraulicTimestep: String = "1:00"
    public var qualityTimestep: String = "0:05"
    public var patternTimestep: String = "1:00"
    public var patternStart: String = "0:00"
    public var reportTimestep: String = "1:00"
    public var reportStart: String = "0:00"
    public var startClocktime: String = "12 am"
    public var statistic: ReportStatistic = .none
    public var ruleTimestep: String = ""

    public init() {}
}

public struct EnergyOptions: Hashable, Codable, Sendable {
    public var globalEfficiency: Double = 75.0
    public var globalPrice: Double = 0.0
    public var pricePattern: String = ""
    public var demandCharge: Double = 0.0

    public init() {}
}

public struct ReportOptions: Hashable, Codable, Sendable {
    public var status: String = "Yes"
    public var summary: String = "No"
    public var page: Int = 0
    public var energy: String = "No"
    public var extraLines: [String] = []

    public init() {}
}

public struct BackdropOptions: Hashable, Codable, Sendable {
    public var dimensions: BoundingBox?
    public var units: MapUnits = .none
    public var file: String = ""
    public var offset: Point2D = Point2D(x: 0, y: 0)

    public init() {}
}

public struct ProjectDefaults: Hashable, Codable, Sendable {
    // ID Labels tab
    public var junctionPrefix: String = ""
    public var reservoirPrefix: String = ""
    public var tankPrefix: String = ""
    public var pipePrefix: String = ""
    public var pumpPrefix: String = ""
    public var valvePrefix: String = ""
    public var patternPrefix: String = ""
    public var curvePrefix: String = ""
    public var idIncrement: Int = 1

    // Properties tab
    public var nodeElevation: Double = 0.0
    public var tankDiameter: Double = 50.0
    public var tankHeight: Double = 20.0
    public var pipeLength: Double = 1000.0
    public var autoLength: Bool = false
    public var pipeDiameter: Double = 12.0
    public var pipeRoughness: Double = 100.0

    // Hydraulics tab
    public var flowUnits: FlowUnit = .gpm
    public var headlossFormula: HeadlossFormula = .hw

    public init() {}
}

// MARK: - Selection Identifier

public enum ElementKind: String, CaseIterable, Hashable, Codable, Sendable {
    case junction = "Junction"
    case reservoir = "Reservoir"
    case tank = "Tank"
    case pipe = "Pipe"
    case pump = "Pump"
    case valve = "Valve"
    case label = "Label"

    public var isNode: Bool {
        switch self {
        case .junction, .reservoir, .tank: return true
        default: return false
        }
    }

    public var isLink: Bool {
        switch self {
        case .pipe, .pump, .valve: return true
        default: return false
        }
    }
}

public struct ElementSelection: Hashable, Sendable {
    public var kind: ElementKind
    public var id: String

    public init(kind: ElementKind, id: String) {
        self.kind = kind
        self.id = id
    }
}

// MARK: - Root Network Model

public struct NetworkModel: Hashable, Codable, Sendable {
    public var title: [String] = []
    public var junctions: [Junction] = []
    public var reservoirs: [Reservoir] = []
    public var tanks: [Tank] = []
    public var pipes: [Pipe] = []
    public var pumps: [Pump] = []
    public var valves: [Valve] = []
    public var labels: [MapLabel] = []
    public var patterns: [TimePattern] = []
    public var curves: [DataCurve] = []
    public var simpleControls: [String] = []
    public var rules: [RuleControl] = []

    public var hydraulics: HydraulicOptions = HydraulicOptions()
    public var quality: QualityOptions = QualityOptions()
    public var reactions: ReactionOptions = ReactionOptions()
    public var times: TimeOptions = TimeOptions()
    public var energy: EnergyOptions = EnergyOptions()
    public var report: ReportOptions = ReportOptions()
    public var backdrop: BackdropOptions = BackdropOptions()
    public var defaults: ProjectDefaults = ProjectDefaults()

    // Elevation provenance and project-level source metadata (T2, T4, T6, T7, T9)
    public var elevationMetadata: ElevationProjectMetadata = ElevationProjectMetadata()
    public var elevationProvenance: [String: ElevationProvenance] = [:]

    // Preserved raw sections not explicitly modeled (e.g., [LEAKAGE]) for lossless round-trip
    public var extraSections: [String: [String]] = [:]

    public init() {}

    // MARK: - Lookup Helpers

    public func nodeCoordinate(_ id: String) -> Point2D? {
        if let j = junctions.first(where: { $0.id == id }) { return Point2D(x: j.x, y: j.y) }
        if let r = reservoirs.first(where: { $0.id == id }) { return Point2D(x: r.x, y: r.y) }
        if let t = tanks.first(where: { $0.id == id }) { return Point2D(x: t.x, y: t.y) }
        return nil
    }

    public func nodeCoordinatesMap() -> [String: Point2D] {
        var map: [String: Point2D] = [:]
        map.reserveCapacity(junctions.count + reservoirs.count + tanks.count)
        for j in junctions { map[j.id] = Point2D(x: j.x, y: j.y) }
        for r in reservoirs { map[r.id] = Point2D(x: r.x, y: r.y) }
        for t in tanks { map[t.id] = Point2D(x: t.x, y: t.y) }
        return map
    }

    public var allNodeIDs: [String] {
        junctions.map(\.id) + reservoirs.map(\.id) + tanks.map(\.id)
    }

    public var allLinkIDs: [String] {
        pipes.map(\.id) + pumps.map(\.id) + valves.map(\.id)
    }

    public func nodeKind(_ id: String) -> ElementKind? {
        if junctions.contains(where: { $0.id == id }) { return .junction }
        if reservoirs.contains(where: { $0.id == id }) { return .reservoir }
        if tanks.contains(where: { $0.id == id }) { return .tank }
        return nil
    }

    public func linkKind(_ id: String) -> ElementKind? {
        if pipes.contains(where: { $0.id == id }) { return .pipe }
        if pumps.contains(where: { $0.id == id }) { return .pump }
        if valves.contains(where: { $0.id == id }) { return .valve }
        return nil
    }

    public func linkEndpoints(_ id: String) -> (start: String, end: String, vertices: [Point2D])? {
        if let p = pipes.first(where: { $0.id == id }) { return (p.startNode, p.endNode, p.vertices) }
        if let p = pumps.first(where: { $0.id == id }) { return (p.startNode, p.endNode, p.vertices) }
        if let v = valves.first(where: { $0.id == id }) { return (v.startNode, v.endNode, v.vertices) }
        return nil
    }

    public var computedBounds: BoundingBox {
        var pts: [Point2D] = []
        pts.reserveCapacity(junctions.count + reservoirs.count + tanks.count)
        for j in junctions { pts.append(Point2D(x: j.x, y: j.y)) }
        for r in reservoirs { pts.append(Point2D(x: r.x, y: r.y)) }
        for t in tanks { pts.append(Point2D(x: t.x, y: t.y)) }
        for p in pipes { pts.append(contentsOf: p.vertices) }
        for p in pumps { pts.append(contentsOf: p.vertices) }
        for v in valves { pts.append(contentsOf: v.vertices) }

        if pts.isEmpty {
            return backdrop.dimensions ?? BoundingBox(minX: 0, minY: 0, maxX: 10000, maxY: 10000)
        }

        var minX = Double.infinity, minY = Double.infinity
        var maxX = -Double.infinity, maxY = -Double.infinity
        for p in pts {
            if p.x < minX { minX = p.x }
            if p.y < minY { minY = p.y }
            if p.x > maxX { maxX = p.x }
            if p.y > maxY { maxY = p.y }
        }
        if minX == maxX { minX -= 50; maxX += 50 }
        if minY == maxY { minY -= 50; maxY += 50 }
        return BoundingBox(minX: minX, minY: minY, maxX: maxX, maxY: maxY)
    }

    public func nextID(for kind: ElementKind) -> String {
        let existing: Set<String>
        let prefix: String
        switch kind {
        case .junction:
            existing = Set(allNodeIDs)
            prefix = defaults.junctionPrefix
        case .reservoir:
            existing = Set(allNodeIDs)
            prefix = defaults.reservoirPrefix
        case .tank:
            existing = Set(allNodeIDs)
            prefix = defaults.tankPrefix
        case .pipe:
            existing = Set(allLinkIDs)
            prefix = defaults.pipePrefix
        case .pump:
            existing = Set(allLinkIDs)
            prefix = defaults.pumpPrefix
        case .valve:
            existing = Set(allLinkIDs)
            prefix = defaults.valvePrefix
        case .label:
            return "Label"
        }

        var n = 1
        let step = max(1, defaults.idIncrement)
        while existing.contains("\(prefix)\(n)") {
            n += step
        }
        return "\(prefix)\(n)"
    }

    public mutating func setNodeCoordinate(id: String, to point: Point2D) {
        if let idx = junctions.firstIndex(where: { $0.id == id }) {
            junctions[idx].x = point.x; junctions[idx].y = point.y
        } else if let idx = reservoirs.firstIndex(where: { $0.id == id }) {
            reservoirs[idx].x = point.x; reservoirs[idx].y = point.y
        } else if let idx = tanks.firstIndex(where: { $0.id == id }) {
            tanks[idx].x = point.x; tanks[idx].y = point.y
        }
    }

    public mutating func deleteElement(_ selection: ElementSelection) {
        switch selection.kind {
        case .junction:
            junctions.removeAll { $0.id == selection.id }
            elevationProvenance.removeValue(forKey: selection.id)
            removeConnectedLinks(nodeID: selection.id)
        case .reservoir:
            reservoirs.removeAll { $0.id == selection.id }
            elevationProvenance.removeValue(forKey: selection.id)
            removeConnectedLinks(nodeID: selection.id)
        case .tank:
            tanks.removeAll { $0.id == selection.id }
            elevationProvenance.removeValue(forKey: selection.id)
            removeConnectedLinks(nodeID: selection.id)
        case .pipe:
            pipes.removeAll { $0.id == selection.id }
            purgeControlReferences(to: [selection.id])
        case .pump:
            pumps.removeAll { $0.id == selection.id }
            purgeControlReferences(to: [selection.id])
        case .valve:
            valves.removeAll { $0.id == selection.id }
            purgeControlReferences(to: [selection.id])
        case .label:
            labels.removeAll { $0.id.uuidString == selection.id }
        }
    }

    private mutating func removeConnectedLinks(nodeID: String) {
        var removedIDs: [String] = [nodeID]
        removedIDs += pipes.filter { $0.startNode == nodeID || $0.endNode == nodeID }.map { $0.id }
        removedIDs += pumps.filter { $0.startNode == nodeID || $0.endNode == nodeID }.map { $0.id }
        removedIDs += valves.filter { $0.startNode == nodeID || $0.endNode == nodeID }.map { $0.id }
        pipes.removeAll { $0.startNode == nodeID || $0.endNode == nodeID }
        pumps.removeAll { $0.startNode == nodeID || $0.endNode == nodeID }
        valves.removeAll { $0.startNode == nodeID || $0.endNode == nodeID }
        purgeControlReferences(to: removedIDs)
        if quality.traceNode == nodeID {
            quality.traceNode = ""
            if quality.analysisType == .trace { quality.analysisType = .none }
        }
        for i in labels.indices where labels[i].anchorNode == nodeID { labels[i].anchorNode = "" }
    }

    // MARK: - Control / rule reference maintenance

    private static let objectKeywords: Set<String> = [
        "LINK", "NODE", "JUNCTION", "RESERVOIR", "TANK", "PIPE", "PUMP", "VALVE"
    ]

    private static func controlWords(_ line: String) -> [String] {
        line.components(separatedBy: .whitespaces).filter { !$0.isEmpty }
    }

    private static func controlLine(_ line: String, references id: String) -> Bool {
        let words = controlWords(line)
        guard words.count > 1 else { return false }
        for i in 1..<words.count where words[i] == id && objectKeywords.contains(words[i - 1].uppercased()) {
            return true
        }
        return false
    }

    private static func controlLine(_ line: String, renaming oldID: String, to newID: String) -> String {
        let words = controlWords(line)
        var out: [String] = []
        out.reserveCapacity(words.count)
        for (i, w) in words.enumerated() {
            if i > 0, w == oldID, objectKeywords.contains(words[i - 1].uppercased()) {
                out.append(newID)
            } else {
                out.append(w)
            }
        }
        return out.joined(separator: " ")
    }

    /// Drops simple controls and rules that mention a deleted node or link (EPANET refuses to open such files).
    private mutating func purgeControlReferences(to ids: [String]) {
        guard !ids.isEmpty else { return }
        simpleControls.removeAll { line in ids.contains { Self.controlLine(line, references: $0) } }
        rules.removeAll { rule in
            rule.lines.contains { line in ids.contains { Self.controlLine(line, references: $0) } }
        }
    }

    private mutating func renameControlReferences(from oldID: String, to newID: String) {
        simpleControls = simpleControls.map { Self.controlLine($0, renaming: oldID, to: newID) }
        for i in rules.indices {
            rules[i].lines = rules[i].lines.map { Self.controlLine($0, renaming: oldID, to: newID) }
        }
    }

    /// EPANET IDs cannot contain whitespace, semicolons or double quotes.
    private static func isValidObjectID(_ id: String) -> Bool {
        !id.isEmpty && id.rangeOfCharacter(from: .whitespacesAndNewlines) == nil && !id.contains(";") && !id.contains("\"")
    }

    public mutating func renameNode(from oldID: String, to newID: String) -> Bool {
        let trimmed = newID.trimmingCharacters(in: .whitespacesAndNewlines)
        guard Self.isValidObjectID(trimmed), trimmed != oldID, !allNodeIDs.contains(trimmed) else { return false }
        if let idx = junctions.firstIndex(where: { $0.id == oldID }) {
            junctions[idx].id = trimmed
        } else if let idx = reservoirs.firstIndex(where: { $0.id == oldID }) {
            reservoirs[idx].id = trimmed
        } else if let idx = tanks.firstIndex(where: { $0.id == oldID }) {
            tanks[idx].id = trimmed
        } else {
            return false
        }
        for i in pipes.indices {
            if pipes[i].startNode == oldID { pipes[i].startNode = trimmed }
            if pipes[i].endNode == oldID { pipes[i].endNode = trimmed }
        }
        for i in pumps.indices {
            if pumps[i].startNode == oldID { pumps[i].startNode = trimmed }
            if pumps[i].endNode == oldID { pumps[i].endNode = trimmed }
        }
        for i in valves.indices {
            if valves[i].startNode == oldID { valves[i].startNode = trimmed }
            if valves[i].endNode == oldID { valves[i].endNode = trimmed }
        }
        renameControlReferences(from: oldID, to: trimmed)
        if let prov = elevationProvenance.removeValue(forKey: oldID) {
            elevationProvenance[trimmed] = prov
        }
        if quality.traceNode == oldID { quality.traceNode = trimmed }
        for i in labels.indices where labels[i].anchorNode == oldID { labels[i].anchorNode = trimmed }
        return true
    }

    public mutating func renameLink(from oldID: String, to newID: String) -> Bool {
        let trimmed = newID.trimmingCharacters(in: .whitespacesAndNewlines)
        guard Self.isValidObjectID(trimmed), trimmed != oldID, !allLinkIDs.contains(trimmed) else { return false }
        if let idx = pipes.firstIndex(where: { $0.id == oldID }) {
            pipes[idx].id = trimmed
        } else if let idx = pumps.firstIndex(where: { $0.id == oldID }) {
            pumps[idx].id = trimmed
        } else if let idx = valves.firstIndex(where: { $0.id == oldID }) {
            valves[idx].id = trimmed
        } else {
            return false
        }
        renameControlReferences(from: oldID, to: trimmed)
        return true
    }

    @discardableResult
    public mutating func reverseLink(id: String) -> Bool {
        if let idx = pipes.firstIndex(where: { $0.id == id }) {
            let oldStart = pipes[idx].startNode
            pipes[idx].startNode = pipes[idx].endNode
            pipes[idx].endNode = oldStart
            pipes[idx].vertices.reverse()
            return true
        }
        if let idx = pumps.firstIndex(where: { $0.id == id }) {
            let oldStart = pumps[idx].startNode
            pumps[idx].startNode = pumps[idx].endNode
            pumps[idx].endNode = oldStart
            pumps[idx].vertices.reverse()
            return true
        }
        if let idx = valves.firstIndex(where: { $0.id == id }) {
            let oldStart = valves[idx].startNode
            valves[idx].startNode = valves[idx].endNode
            valves[idx].endNode = oldStart
            valves[idx].vertices.reverse()
            return true
        }
        return false
    }

    public func polyline(for linkID: String) -> [Point2D] {
        guard let ep = linkEndpoints(linkID),
              let p1 = nodeCoordinate(ep.start),
              let p2 = nodeCoordinate(ep.end) else { return [] }
        return [p1] + ep.vertices + [p2]
    }

    public func polylineLength(_ points: [Point2D]) -> Double {
        guard points.count >= 2 else { return 0 }
        var sum = 0.0
        for i in 0..<(points.count - 1) {
            let dx = points[i + 1].x - points[i].x
            let dy = points[i + 1].y - points[i].y
            sum += hypot(dx, dy)
        }
        return sum
    }

    public static func emptyProject(defaults: ProjectDefaults = ProjectDefaults()) -> NetworkModel {
        var model = NetworkModel()
        model.defaults = defaults
        model.hydraulics.flowUnits = defaults.flowUnits
        model.hydraulics.headlossFormula = defaults.headlossFormula
        model.times.duration = "24:00"
        model.backdrop.dimensions = BoundingBox(minX: 0, minY: 0, maxX: 10000, maxY: 10000)
        return model
    }
}
