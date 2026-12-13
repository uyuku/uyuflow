import Foundation

/// Municipal hydraulic engineering design standards selectable in the UI.
public enum DesignStandard: String, CaseIterable, Identifiable, Codable, Sendable {
    case ilbank = "İLBANK (Türkiye)"
    case awwa = "AWWA / Ten States (US)"
    case eurocode = "EN 805 / EN 752 (Europe)"
    case who = "WHO / International"

    public var id: String { rawValue }

    public var shortName: String {
        switch self {
        case .ilbank: return "İLBANK"
        case .awwa: return "AWWA"
        case .eurocode: return "EN 805/752"
        case .who: return "WHO"
        }
    }

    public var criteria: HydraulicDesignCriteria {
        switch self {
        case .ilbank:
            return HydraulicDesignCriteria(
                standard: .ilbank,
                minOperatingPressureM: 20.0,
                maxStaticPressureM: 65.0,
                targetPRVSettingM: 45.0,
                minWaterVelocityMS: 0.50,
                maxWaterVelocityMS: 2.00,
                maxUnitHeadlossMPerKm: 8.0,
                minWaterMainMM: 100.0,
                minSewerMainMM: 200.0,
                maxSewerFullness: 0.70,
                minSewerVelocityMS: 0.50,
                maxSewerVelocityMS: 3.00,
                minCoverDepthM: 1.50
            )
        case .awwa:
            return HydraulicDesignCriteria(
                standard: .awwa,
                minOperatingPressureM: 24.6, // 35 psi
                maxStaticPressureM: 56.3,    // 80 psi
                targetPRVSettingM: 42.2,     // 60 psi
                minWaterVelocityMS: 0.60,
                maxWaterVelocityMS: 2.40,    // ~8 ft/s
                maxUnitHeadlossMPerKm: 10.0,
                minWaterMainMM: 150.0,       // 6-inch fire-flow minimum
                minSewerMainMM: 200.0,       // 8-inch minimum
                maxSewerFullness: 0.75,
                minSewerVelocityMS: 0.60,    // 2 ft/s
                maxSewerVelocityMS: 3.00,    // 10 ft/s
                minCoverDepthM: 1.50
            )
        case .eurocode:
            return HydraulicDesignCriteria(
                standard: .eurocode,
                minOperatingPressureM: 20.0, // 2.0 bar
                maxStaticPressureM: 60.0,    // 6.0 bar
                targetPRVSettingM: 40.0,     // 4.0 bar
                minWaterVelocityMS: 0.50,
                maxWaterVelocityMS: 2.50,
                maxUnitHeadlossMPerKm: 8.0,
                minWaterMainMM: 100.0,
                minSewerMainMM: 200.0,
                maxSewerFullness: 0.70,
                minSewerVelocityMS: 0.70,
                maxSewerVelocityMS: 3.00,
                minCoverDepthM: 1.40
            )
        case .who:
            return HydraulicDesignCriteria(
                standard: .who,
                minOperatingPressureM: 15.0,
                maxStaticPressureM: 60.0,
                targetPRVSettingM: 40.0,
                minWaterVelocityMS: 0.50,
                maxWaterVelocityMS: 2.00,
                maxUnitHeadlossMPerKm: 10.0,
                minWaterMainMM: 100.0,
                minSewerMainMM: 200.0,
                maxSewerFullness: 0.75,
                minSewerVelocityMS: 0.60,
                maxSewerVelocityMS: 3.00,
                minCoverDepthM: 1.20
            )
        }
    }
}

/// Hydraulic design criteria parameterized by the selected municipal standard.
public struct HydraulicDesignCriteria: Sendable {
    public var standard: DesignStandard = .ilbank

    // EPANET Pressurized Water Supply
    public var minOperatingPressureM: Double = 20.0
    public var maxStaticPressureM: Double = 65.0
    public var targetPRVSettingM: Double = 45.0
    public var minWaterVelocityMS: Double = 0.50
    public var maxWaterVelocityMS: Double = 2.00
    public var maxUnitHeadlossMPerKm: Double = 8.0
    public var minWaterMainMM: Double = 100.0
    public var waterStandardDiametersMM: [Double] = [100, 125, 150, 200, 250, 300, 350, 400, 500, 600, 700, 800, 1000]

    // SWMM Gravity Sewer
    public var minSewerMainMM: Double = 200.0
    public var sewerStandardDiametersMM: [Double] = [200, 250, 300, 350, 400, 500, 600, 800, 1000, 1200, 1500]
    public var maxSewerFullness: Double = 0.70
    public var minSewerVelocityMS: Double = 0.50
    public var maxSewerVelocityMS: Double = 3.00
    public var minCoverDepthM: Double = 1.50
    public var maxManholeDepthM: Double = 8.00
    /// Engineer-set maximum silently accepted ground-fit deviation (m). No default: when `nil`,
    /// every node where `GroundDesign` deviates from `GroundRaw` is marked "review required".
    public var maxSilentGroundFitDeviation: Double? = nil

    public init(
        standard: DesignStandard = .ilbank,
        minOperatingPressureM: Double = 20.0,
        maxStaticPressureM: Double = 65.0,
        targetPRVSettingM: Double = 45.0,
        minWaterVelocityMS: Double = 0.50,
        maxWaterVelocityMS: Double = 2.00,
        maxUnitHeadlossMPerKm: Double = 8.0,
        minWaterMainMM: Double = 100.0,
        minSewerMainMM: Double = 200.0,
        maxSewerFullness: Double = 0.70,
        minSewerVelocityMS: Double = 0.50,
        maxSewerVelocityMS: Double = 3.00,
        minCoverDepthM: Double = 1.50,
        maxManholeDepthM: Double = 8.00,
        maxSilentGroundFitDeviation: Double? = nil
    ) {
        self.standard = standard
        self.minOperatingPressureM = minOperatingPressureM
        self.maxStaticPressureM = maxStaticPressureM
        self.targetPRVSettingM = targetPRVSettingM
        self.minWaterVelocityMS = minWaterVelocityMS
        self.maxWaterVelocityMS = maxWaterVelocityMS
        self.maxUnitHeadlossMPerKm = maxUnitHeadlossMPerKm
        self.minWaterMainMM = minWaterMainMM
        self.minSewerMainMM = minSewerMainMM
        self.maxSewerFullness = maxSewerFullness
        self.minSewerVelocityMS = minSewerVelocityMS
        self.maxSewerVelocityMS = maxSewerVelocityMS
        self.minCoverDepthM = minCoverDepthM
        self.maxManholeDepthM = maxManholeDepthM
        self.maxSilentGroundFitDeviation = maxSilentGroundFitDeviation
    }

    /// Maximum manhole-to-manhole spacing (m) per municipal standard and nominal pipe diameter.
    /// İLBANK: Ø200–Ø550 mm -> 50 m, Ø600–Ø800 mm -> 70 m, Ø900–Ø1400 mm -> 100 m, >Ø1400 mm -> 125 m.
    public func maxManholeSpacingMeters(diameterMeters d: Double) -> Double {
        let mm = d * 1000.0
        switch standard {
        case .ilbank:
            if mm <= 550.0 { return 50.0 }
            if mm <= 850.0 { return 70.0 }
            if mm <= 1400.0 { return 100.0 }
            return 125.0
        case .awwa:
            return 120.0
        case .eurocode, .who:
            if mm <= 550.0 { return 60.0 }
            if mm <= 850.0 { return 80.0 }
            return 100.0
        }
    }

    /// Diameter-based minimum & maximum gravity slopes (m/m).
    public func sewerSlopeLimits(diameterMeters d: Double) -> (minSlope: Double, maxSlope: Double) {
        let mm = d * 1000.0
        if mm < 195.0 { return (1.0 / 100.0, 1.0 / 15.0) }
        if mm <= 310.0 { return (1.0 / 300.0, 1.0 / 15.0) }
        if mm <= 610.0 { return (1.0 / 500.0, 1.0 / 25.0) }
        if mm <= 1010.0 { return (1.0 / 1000.0, 1.0 / 50.0) }
        return (1.0 / 3000.0, 1.0 / 75.0)
    }

    /// Aged Hazen-Williams C & material label by nominal water main diameter.
    public func waterMaterial(forDiameterMM d: Double) -> (roughnessHW: Double, label: String) {
        if d <= 200.0 { return (140.0, "PE100") }
        if d <= 400.0 { return (130.0, "DI") }
        return (120.0, "Steel")
    }

    /// Sewer design Manning's n by diameter (HDPE SN8 / PVC <= Ø550: 0.012, Concrete >= Ø600: 0.013).
    public func sewerManningN(forDiameterMeters d: Double) -> Double {
        (d * 1000.0) <= 550.0 ? 0.012 : 0.013
    }
}

public typealias ILBANKDesignCriteria = HydraulicDesignCriteria

// MARK: - Municipal Pipe & Excavation Cost Catalog (BOQ Cost Optimization)

public struct NetworkCostEstimate: Sendable {
    public let pipeCostUSD: Double
    public let excavationCostUSD: Double
    public let appurtenanceCostUSD: Double
    public let totalLengthMeters: Double
    public var totalCostUSD: Double { pipeCostUSD + excavationCostUSD + appurtenanceCostUSD }
}

public struct PipeUnitCostCatalog: Sendable {
    public init() {}

    /// Installed water pipe cost (USD per meter) by nominal diameter in mm (PE100 / DI / Steel).
    public func waterPipeUSDPerMeter(diameterMM d: Double) -> Double {
        let table: [(Double, Double)] = [
            (50, 26), (63, 30), (100, 55), (125, 68), (150, 82),
            (200, 112), (250, 155), (300, 198), (350, 245), (400, 298),
            (500, 415), (600, 545), (700, 685), (800, 840), (1000, 1160)
        ]
        return Self.interpolate(d, table: table, fallbackSlope: 1.25)
    }

    /// Supplied & laid gravity sewer pipe cost (USD per meter, excluding deep trench excavation).
    public func sewerPipeUSDPerMeter(diameterMM d: Double) -> Double {
        let table: [(Double, Double)] = [
            (150, 44), (200, 64), (250, 84), (300, 110), (350, 140),
            (400, 175), (500, 248), (600, 332), (800, 515), (1000, 725),
            (1200, 960), (1500, 1380)
        ]
        return Self.interpolate(d, table: table, fallbackSlope: 1.05)
    }

    /// Trench excavation & backfill cost (USD per cubic meter, increasing slightly for deep shored trenches).
    public func excavationUSDPerCubicMeter(depthMeters depth: Double) -> Double {
        if depth <= 2.5 { return 28.0 }
        if depth <= 4.0 { return 38.0 }
        return 52.0
    }

    public var prvChamberCostUSD: Double { 14_000.0 }
    public var boosterPumpStationCostUSD: Double { 45_000.0 }
    public var elevatedTankCostUSD: Double { 120_000.0 }
    public var dropManholeCostUSD: Double { 3_500.0 }

    private static func interpolate(_ x: Double, table: [(Double, Double)], fallbackSlope: Double) -> Double {
        guard let first = table.first, let last = table.last else { return max(20.0, x * fallbackSlope) }
        if x <= first.0 { return first.1 }
        if x >= last.0 { return last.1 + (x - last.0) * fallbackSlope }
        for i in 0..<(table.count - 1) {
            let (x0, y0) = table[i]
            let (x1, y1) = table[i + 1]
            if x >= x0 && x <= x1 {
                let t = (x - x0) / max(1e-6, x1 - x0)
                return y0 + t * (y1 - y0)
            }
        }
        return last.1
    }

    public func estimateEPANETCost(model: NetworkModel) -> NetworkCostEstimate {
        let isSI = model.hydraulics.flowUnits.isSI
        let lenToM = isSI ? 1.0 : 0.3048
        let diamToMM = isSI ? 1.0 : 25.4

        var pipeCost = 0.0
        var excCost = 0.0
        var totalLen = 0.0
        for p in model.pipes {
            let lenM = max(0, p.length * lenToM)
            let dMM = max(25, p.diameter * diamToMM)
            totalLen += lenM
            pipeCost += lenM * waterPipeUSDPerMeter(diameterMM: dMM)
            // Standard 1.5 m water main trench
            let trenchW = max(0.7, (dMM / 1000.0) + 0.5)
            excCost += lenM * trenchW * 1.5 * excavationUSDPerCubicMeter(depthMeters: 1.5)
        }
        let appCost = Double(model.valves.count) * prvChamberCostUSD
            + Double(model.pumps.count) * boosterPumpStationCostUSD
            + Double(model.tanks.count) * elevatedTankCostUSD
        return NetworkCostEstimate(
            pipeCostUSD: pipeCost.rounded(),
            excavationCostUSD: excCost.rounded(),
            appurtenanceCostUSD: appCost.rounded(),
            totalLengthMeters: totalLen,
        )
    }

    public func estimateSWMMCost(model: SWMMModel) -> NetworkCostEstimate {
        let isSI = model.options.flowUnits.isSI
        let lenToM = isSI ? 1.0 : 0.3048
        var depthMap: [String: Double] = [:]
        for j in model.junctions { depthMap[j.id] = max(1.5, j.maxDepth * lenToM) }
        for o in model.outfalls { depthMap[o.id] = 2.5 }
        for s in model.storages { depthMap[s.id] = max(2.5, s.maxDepth * lenToM) }

        var pipeCost = 0.0
        var excCost = 0.0
        var totalLen = 0.0
        for c in model.conduits {
            let lenM = max(0, c.length * lenToM)
            let dM = max(0.15, c.geom1 * lenToM)
            let dMM = dM * 1000.0
            totalLen += lenM
            pipeCost += lenM * sewerPipeUSDPerMeter(diameterMM: dMM) * Double(max(1, c.barrels))
            let avgDepth = ((depthMap[c.fromNode] ?? 2.5) + (depthMap[c.toNode] ?? 2.5)) * 0.5
            let trenchW = max(0.9, dM + 0.6)
            excCost += lenM * trenchW * avgDepth * excavationUSDPerCubicMeter(depthMeters: avgDepth)
        }
        let dropManholes = model.conduits.filter { $0.outOffset > 0.05 }.count + model.junctions.filter { $0.id.hasPrefix("DM-") }.count
        let appCost = Double(dropManholes) * dropManholeCostUSD
        return NetworkCostEstimate(
            pipeCostUSD: pipeCost.rounded(),
            excavationCostUSD: excCost.rounded(),
            appurtenanceCostUSD: appCost.rounded(),
            totalLengthMeters: totalLen
        )
    }
}

public struct EPANETPipeSizingLogEntry: Codable, Sendable, Hashable {
    public let pipeID: String
    public let oldDiameter: Double
    public let newDiameter: Double
    public let peakFlow: Double
    public let peakVelocity: Double
    public let peakUnitHeadloss: Double
    public let rule: String
    public let action: String

    public init(
        pipeID: String,
        oldDiameter: Double,
        newDiameter: Double,
        peakFlow: Double,
        peakVelocity: Double,
        peakUnitHeadloss: Double,
        rule: String,
        action: String
    ) {
        self.pipeID = pipeID
        self.oldDiameter = oldDiameter
        self.newDiameter = newDiameter
        self.peakFlow = peakFlow
        self.peakVelocity = peakVelocity
        self.peakUnitHeadloss = peakUnitHeadloss
        self.rule = rule
        self.action = action
    }
}

public struct EPANETAppurtenanceLogEntry: Codable, Sendable, Hashable {
    public let kind: String
    public let elementID: String
    public let upstreamNode: String
    public let downstreamNode: String
    public let settingOrHead: String
    public let reason: String

    public init(
        kind: String,
        elementID: String,
        upstreamNode: String,
        downstreamNode: String,
        settingOrHead: String,
        reason: String
    ) {
        self.kind = kind
        self.elementID = elementID
        self.upstreamNode = upstreamNode
        self.downstreamNode = downstreamNode
        self.settingOrHead = settingOrHead
        self.reason = reason
    }
}

public struct EPANETPressureViolation: Codable, Sendable, Hashable {
    public let nodeID: String
    public let violationType: String
    public let observedPressure: Double
    public let limitPressure: Double
    public let unit: String
    public let options: [String]

    public init(
        nodeID: String,
        violationType: String,
        observedPressure: Double,
        limitPressure: Double,
        unit: String,
        options: [String]
    ) {
        self.nodeID = nodeID
        self.violationType = violationType
        self.observedPressure = observedPressure
        self.limitPressure = limitPressure
        self.unit = unit
        self.options = options
    }
}

public struct EPANETAutoDesignResult: Sendable {
    public let standard: DesignStandard
    public let model: NetworkModel
    public let results: SimulationResults
    public let iterations: Int
    public let pipesUpsized: Int
    public let pipesDownsized: Int
    public let prvsAdded: Int
    public let boostersAdded: Int
    public let tanksAdded: Int
    public let reservoirHeadAdjusted: Bool
    public let minPressure: Double
    public let maxPressure: Double
    public let maxVelocity: Double
    public let estimatedCostUSD: Double
    public let costSavedUSD: Double
    public let costEstimate: NetworkCostEstimate
    public let upsizeLog: [EPANETPipeSizingLogEntry]
    public let downsizeLog: [EPANETPipeSizingLogEntry]
    public let appurtenancesAdded: [EPANETAppurtenanceLogEntry]
    public let residualViolations: [EPANETPressureViolation]
    public let summary: String
}

public struct SWMMInfeasibleReach: Codable, Sendable, Hashable {
    public let conduitID: String
    public let fromNode: String
    public let toNode: String
    public let length: Double
    public let requiredDepth: Double
    public let maxDepthCap: Double
    public let options: [String]

    public init(
        conduitID: String,
        fromNode: String,
        toNode: String,
        length: Double,
        requiredDepth: Double,
        maxDepthCap: Double,
        options: [String]
    ) {
        self.conduitID = conduitID
        self.fromNode = fromNode
        self.toNode = toNode
        self.length = length
        self.requiredDepth = requiredDepth
        self.maxDepthCap = maxDepthCap
        self.options = options
    }
}

public struct SWMMUpsizeLogEntry: Codable, Sendable, Hashable {
    public let conduitID: String
    public let oldDiameter: Double
    public let newDiameter: Double
    public let flow: Double
    public let slope: Double
    public let fullnessBefore: Double
    public var fullnessAfter: Double
    public let rule: String
    public let action: String

    public init(
        conduitID: String,
        oldDiameter: Double,
        newDiameter: Double,
        flow: Double,
        slope: Double,
        fullnessBefore: Double,
        fullnessAfter: Double,
        rule: String,
        action: String = "Upsized"
    ) {
        self.conduitID = conduitID
        self.oldDiameter = oldDiameter
        self.newDiameter = newDiameter
        self.flow = flow
        self.slope = slope
        self.fullnessBefore = fullnessBefore
        self.fullnessAfter = fullnessAfter
        self.rule = rule
        self.action = action
    }
}

public struct SWMMGroundFitDeviation: Codable, Sendable, Hashable {
    public let nodeID: String
    public let groundRaw: Double
    public let groundDesign: Double
    public let delta: Double
    public let invertMinusGroundRaw: Double
    public let pipeAboveRawTerrain: Bool
    public let reviewRequired: Bool
    public let isTerrainJumpSuspect: Bool

    public init(
        nodeID: String,
        groundRaw: Double,
        groundDesign: Double,
        delta: Double,
        invertMinusGroundRaw: Double = 0.0,
        pipeAboveRawTerrain: Bool = false,
        reviewRequired: Bool = false,
        isTerrainJumpSuspect: Bool
    ) {
        self.nodeID = nodeID
        self.groundRaw = groundRaw
        self.groundDesign = groundDesign
        self.delta = delta
        self.invertMinusGroundRaw = invertMinusGroundRaw
        self.pipeAboveRawTerrain = pipeAboveRawTerrain
        self.reviewRequired = reviewRequired
        self.isTerrainJumpSuspect = isTerrainJumpSuspect
    }
}

/// Non-outfall node whose raw ground elevation is strictly lower than all connected neighbors.
public struct SWMMRawTerrainBasin: Codable, Sendable, Hashable {
    public let nodeID: String
    public let groundRaw: Double
    public let lowestNeighborID: String
    public let lowestNeighborGroundRaw: Double
    public let depthBelowLowestNeighbor: Double
    public let options: [String]

    public init(
        nodeID: String,
        groundRaw: Double,
        lowestNeighborID: String,
        lowestNeighborGroundRaw: Double,
        depthBelowLowestNeighbor: Double,
        options: [String] = [
            "Add a second outfall at this basin",
            "Insert a lift station / pump",
            "Add a new link toward the outfall",
            "Accept deep trench excavation"
        ]
    ) {
        self.nodeID = nodeID
        self.groundRaw = groundRaw
        self.lowestNeighborID = lowestNeighborID
        self.lowestNeighborGroundRaw = lowestNeighborGroundRaw
        self.depthBelowLowestNeighbor = depthBelowLowestNeighbor
        self.options = options
    }
}

/// Contiguous oriented path of conduits climbing against raw ground elevation.
public struct SWMMRawClimbPath: Codable, Sendable, Hashable {
    public let pathID: String
    public let conduitIDs: [String]
    public let startNode: String
    public let endNode: String
    public let climbingLength: Double
    public let totalRawRise: Double

    public init(
        pathID: String,
        conduitIDs: [String],
        startNode: String,
        endNode: String,
        climbingLength: Double,
        totalRawRise: Double
    ) {
        self.pathID = pathID
        self.conduitIDs = conduitIDs
        self.startNode = startNode
        self.endNode = endNode
        self.climbingLength = climbingLength
        self.totalRawRise = totalRawRise
    }
}

public struct SWMMAutoDesignResult: Sendable {
    public let standard: DesignStandard
    public let model: SWMMModel
    public let results: SWMMSimulationResults
    public let iterations: Int
    public let conduitsUpsized: Int
    public let conduitsDownsized: Int
    public let invertsGraded: Int
    public let dropManholesAdded: Int
    public let manholesInserted: Int
    public let depthCapHits: Int
    public let adverseReversed: Int
    public let maxFullness: Double
    public let maxVelocity: Double
    public let estimatedCostUSD: Double
    public let costSavedUSD: Double
    public let costEstimate: NetworkCostEstimate
    public let infeasibleReaches: [SWMMInfeasibleReach]
    public let upsizeLog: [SWMMUpsizeLogEntry]
    public let downsizeLog: [SWMMUpsizeLogEntry]
    public let groundFitDeviations: [SWMMGroundFitDeviation]
    public let maxSilentGroundFitDeviation: Double?
    public let rawGroundClimbingConduitIDs: [String]
    public let rawGroundClimbingLengthMeters: Double
    public let rawGroundClimbPaths: [SWMMRawClimbPath]
    public let rawTerrainBasins: [SWMMRawTerrainBasin]
    public let summary: String

    public var infeasibleTotalLength: Double {
        infeasibleReaches.reduce(0.0) { $0 + $1.length }
    }

    public var infeasibleConduitIDs: Set<String> {
        Set(infeasibleReaches.map(\.conduitID))
    }

    public var groundFitReviewNodeIDs: Set<String> {
        Set(groundFitDeviations.filter(\.reviewRequired).map(\.nodeID))
    }

    public var pipeAboveRawTerrainNodeIDs: Set<String> {
        Set(groundFitDeviations.filter(\.pipeAboveRawTerrain).map(\.nodeID))
    }

    public var rawTerrainBasinNodeIDs: Set<String> {
        Set(rawTerrainBasins.map(\.nodeID))
    }
}

/// Automated multi-standard hydraulic design, booster/PRV zoning, and cost-optimization engine for EPANET 2.3 & SWMM 5.2.
public struct NetworkAutoDesigner: Sendable {
    public init() {}

    // MARK: - EPANET 2.3 Auto-Design (Pressurized Water Supply)

    public func autoDesignEPANET(
        model inputModel: NetworkModel,
        standard: DesignStandard = .ilbank,
        maxIterations: Int = 6,
        allowHilltopTank: Bool = true,
        optimizeCost: Bool = true
    ) -> EPANETAutoDesignResult {
        autoDesignEPANET(
            model: inputModel,
            criteria: standard.criteria,
            maxIterations: maxIterations,
            allowHilltopTank: allowHilltopTank,
            optimizeCost: optimizeCost
        )
    }

    public func autoDesignEPANET(
        model inputModel: NetworkModel,
        criteria: HydraulicDesignCriteria,
        maxIterations: Int = 6,
        allowHilltopTank: Bool = true,
        optimizeCost: Bool = true
    ) -> EPANETAutoDesignResult {
        var sanitizedInput = Self.sanitizeEPANETTopology(inputModel)
        Self.collapseAutoPlacedEPANETAppurtenances(&sanitizedInput)
        var model = sanitizedInput
        let engine = EpanetEngine()
        let costCatalog = PipeUnitCostCatalog()
        let isSI = model.hydraulics.flowUnits.isSI
        let lenScale = isSI ? 1.0 : 3.280839895             // m -> ft
        let velScale = isSI ? 1.0 : 3.280839895             // m/s -> ft/s
        let diamScale = isSI ? 1.0 : (1.0 / 25.4)           // mm -> inches
        let pressureScale = isSI ? 1.0 : 1.42233433         // m H2O -> psi
        let pressureToHead = isSI ? 1.0 : 2.3066587         // psi -> ft (or mSS -> m)
        let flowScaleFromLPS: Double = {
            switch model.hydraulics.flowUnits {
            case .lps: return 1.0
            case .lpm: return 60.0
            case .mld: return 0.0864
            case .cmh: return 3.6
            case .cmd: return 86.4
            case .cms: return 0.001
            case .cfs: return 0.0353147
            case .gpm: return 15.8503
            case .mgd: return 0.0228245
            case .imgd: return 0.0190053
            case .afd: return 0.0700456
            }
        }()

        let stdDiams = criteria.waterStandardDiametersMM.map { $0 * diamScale }
        let minMainD = criteria.minWaterMainMM * diamScale

        var prvsAdded = 0
        var boostersAdded = 0
        var tanksAdded = 0
        var reservoirAdjusted = false
        var appurtenancesAdded: [EPANETAppurtenanceLogEntry] = []

        // Track initial diameters and sizing rules for final reconciliation
        var initialDiameters: [String: Double] = [:]
        var upsizeRuleByPipe: [String: String] = [:]
        var downsizeRuleByPipe: [String: String] = [:]

        // 1. Baseline: snap street mains to standard diameters (>= minMain) and assign materials
        for i in model.pipes.indices {
            let pid = model.pipes[i].id
            initialDiameters[pid] = model.pipes[i].diameter
            let isLateral = model.pipes[i].description.lowercased().contains("lateral") || pid.hasPrefix("L-")
            if !isLateral {
                let target = max(minMainD, model.pipes[i].diameter)
                let snapped = stdDiams.first(where: { $0 >= target - 1e-6 }) ?? stdDiams.last!
                if snapped > model.pipes[i].diameter + 1e-3 {
                    upsizeRuleByPipe[pid] = "Minimum water main standard (\(Int(criteria.minWaterMainMM)) mm)"
                }
                model.pipes[i].diameter = snapped
            }
            if model.hydraulics.headlossFormula == .hw {
                let dMM = model.pipes[i].diameter / diamScale
                model.pipes[i].roughness = criteria.waterMaterial(forDiameterMM: dMM).roughnessHW
            }
        }

        // 2. Iterative hydraulic jump-sizing (velocity <= maxWaterVelocityMS, headloss <= maxUnitHeadlossMPerKm)
        var sim = engine.run(model: model)
        var usedIterations = 0
        let maxVelLimit = criteria.maxWaterVelocityMS * velScale
        let minDownsizeVel = 0.20 * velScale

        if sim.succeeded {
            for iter in 1...max(1, maxIterations) {
                usedIterations = iter
                var changed = false

                for i in model.pipes.indices {
                    let pid = model.pipes[i].id
                    let isLateral = model.pipes[i].description.lowercased().contains("lateral") || pid.hasPrefix("L-")
                    var peakV = 0.0
                    var peakHL = 0.0
                    for p in 0..<sim.periodCount {
                        if let v = sim.linkValue(id: pid, parameter: .velocity, period: p, model: model) {
                            peakV = max(peakV, abs(v))
                        }
                        if let hl = sim.linkValue(id: pid, parameter: .unitHeadloss, period: p, model: model) {
                            peakHL = max(peakHL, abs(hl))
                        }
                    }

                    let curD = model.pipes[i].diameter
                    if peakV > maxVelLimit || peakHL > criteria.maxUnitHeadlossMPerKm {
                        let velRatio = peakV > maxVelLimit ? sqrt(peakV / (0.85 * maxVelLimit)) : 1.15
                        let hlRatio = peakHL > criteria.maxUnitHeadlossMPerKm ? pow(peakHL / (0.85 * criteria.maxUnitHeadlossMPerKm), 0.21) : 1.0
                        let desiredD = curD * max(velRatio, hlRatio)
                        if let nextD = stdDiams.first(where: { $0 >= desiredD - 1e-3 && $0 > curD + 1e-3 }) ?? stdDiams.first(where: { $0 > curD + 1e-3 }) {
                            model.pipes[i].diameter = nextD
                            if model.hydraulics.headlossFormula == .hw {
                                model.pipes[i].roughness = criteria.waterMaterial(forDiameterMM: nextD / diamScale).roughnessHW
                            }
                            upsizeRuleByPipe[pid] = peakV > maxVelLimit
                                ? String(format: "Velocity %.2f > %.2f %@", peakV, maxVelLimit, isSI ? "m/s" : "ft/s")
                                : String(format: "Unit headloss %.1f > %.1f", peakHL, criteria.maxUnitHeadlossMPerKm)
                            changed = true
                        }
                    } else if iter <= 2 && !isLateral && pid != "P-SRC" && peakV < minDownsizeVel && curD > minMainD + 1e-3 {
                        if let prevD = stdDiams.last(where: { $0 < curD - 1e-3 && $0 >= minMainD - 1e-6 }) {
                            model.pipes[i].diameter = prevD
                            if model.hydraulics.headlossFormula == .hw {
                                model.pipes[i].roughness = criteria.waterMaterial(forDiameterMM: prevD / diamScale).roughnessHW
                            }
                            downsizeRuleByPipe[pid] = String(format: "Low velocity %.2f < %.2f %@", peakV, minDownsizeVel, isSI ? "m/s" : "ft/s")
                            changed = true
                        }
                    }
                }

                if !changed { break }
                let nextSim = engine.run(model: model)
                if nextSim.succeeded {
                    sim = nextSim
                } else {
                    break
                }
            }
        }

        // 3. Tune auto-placed reservoir head (using proper psi <-> ft conversion in US Customary units!)
        //    ONLY raise R-SRC if doing so won't blow past maxStaticPressureM on the main zone;
        //    otherwise let Step 3b insert a Hilltop Booster Pump!
        let minPLimit = criteria.minOperatingPressureM * pressureScale
        let maxPLimit = criteria.maxStaticPressureM * pressureScale
        let prvTargetP = criteria.targetPRVSettingM * pressureScale
        let targetMinP = (criteria.minOperatingPressureM + 3.0) * pressureScale

        if sim.succeeded, let rIdx = model.reservoirs.firstIndex(where: { $0.id == "R-SRC" }) {
            let (minP, maxP) = Self.epanetPressureRange(model: model, sim: sim)
            if minP < minPLimit {
                let deltaP = targetMinP - minP
                if maxP + deltaP <= maxPLimit {
                    let deltaHead = deltaP * pressureToHead
                    var candidate = model
                    candidate.reservoirs[rIdx].totalHead = ((candidate.reservoirs[rIdx].totalHead + deltaHead) * 100).rounded() / 100.0
                    let candSim = engine.run(model: candidate)
                    if candSim.succeeded {
                        model = candidate
                        sim = candSim
                        reservoirAdjusted = true
                    }
                }
            } else if maxP > maxPLimit && minP > targetMinP + 2.0 * pressureScale {
                let trimP = min(minP - targetMinP, maxP - maxPLimit)
                if trimP > 2.0 * pressureScale {
                    let trimHead = trimP * pressureToHead
                    var candidate = model
                    candidate.reservoirs[rIdx].totalHead = ((candidate.reservoirs[rIdx].totalHead - trimHead) * 100).rounded() / 100.0
                    let candSim = engine.run(model: candidate)
                    if candSim.succeeded {
                        model = candidate
                        sim = candSim
                        reservoirAdjusted = true
                    }
                }
            }
        }

        // 3b. Auto Booster Pump & Hilltop Elevated Tank Placement for high-elevation pressure-deficient zones
        if sim.succeeded {
            var minNodeP: [String: Double] = [:]
            for j in model.junctions {
                var lo = Double.infinity
                for p in 0..<sim.periodCount {
                    if let v = sim.nodeValue(id: j.id, parameter: .pressure, period: p, model: model) {
                        lo = min(lo, v)
                    }
                }
                if lo.isFinite { minNodeP[j.id] = lo }
            }

            let highZone = Set(model.junctions.compactMap { j -> String? in
                guard let p = minNodeP[j.id], p < minPLimit else { return nil }
                return j.id
            })

            if !highZone.isEmpty {
                var boostCuts: [(pipeID: String, lowSideID: String, highSideID: String, deficit: Double)] = []
                for pipe in model.pipes {
                    if pipe.id == "P-SRC" || pipe.id.hasPrefix("L-") || pipe.id.hasPrefix("P-PMP-") || pipe.id.hasPrefix("P-PRV-") || pipe.id.hasPrefix("P-TANK-") { continue }
                    if pipe.startNode.hasPrefix("J-PMP-") || pipe.endNode.hasPrefix("J-PMP-") || pipe.startNode.hasPrefix("J-PRV-") || pipe.endNode.hasPrefix("J-PRV-") { continue }
                    let sInHigh = highZone.contains(pipe.startNode)
                    let eInHigh = highZone.contains(pipe.endNode)
                    if sInHigh == eInHigh { continue }
                    let lowSide = sInHigh ? pipe.endNode : pipe.startNode
                    let highSide = sInHigh ? pipe.startNode : pipe.endNode
                    let pHigh = minNodeP[highSide] ?? 0
                    boostCuts.append((pipe.id, lowSide, highSide, minPLimit - pHigh))
                }

                if !boostCuts.isEmpty {
                    var trial = model
                    var usedNodeIDs = Set(trial.allNodeIDs)
                    var usedLinkIDs = Set(trial.allLinkIDs)
                    var usedCurveIDs = Set(trial.curves.map(\.id))
                    func uniqNode(_ base: String) -> String {
                        var i = 1; while usedNodeIDs.contains("\(base)\(i)") { i += 1 }
                        let id = "\(base)\(i)"; usedNodeIDs.insert(id); return id
                    }
                    func uniqLink(_ base: String) -> String {
                        var i = 1; while usedLinkIDs.contains("\(base)\(i)") { i += 1 }
                        let id = "\(base)\(i)"; usedLinkIDs.insert(id); return id
                    }
                    func uniqCurve(_ base: String) -> String {
                        var i = 1; while usedCurveIDs.contains("\(base)\(i)") { i += 1 }
                        let id = "\(base)\(i)"; usedCurveIDs.insert(id); return id
                    }

                    let zoneDemand = model.junctions
                        .filter { highZone.contains($0.id) }
                        .reduce(0.0) { $0 + max(0.0, $1.baseDemand) }
                    let worstHighP = highZone.compactMap { minNodeP[$0] }.min() ?? 0
                    let deficitHead = max(0.0, ((criteria.minOperatingPressureM + 10.0) * pressureScale - worstHighP) * pressureToHead)
                    let targetBoostHead = max(12.0 * lenScale, min(65.0 * lenScale, deficitHead))
                    let activeCuts = Array(boostCuts.sorted(by: { $0.deficit > $1.deficit }).prefix(4))
                    let minQFloor = 5.0 * flowScaleFromLPS
                    let qPerPump = max(minQFloor, (zoneDemand * 1.15) / Double(activeCuts.count))

                    var addedPumps = 0
                    var suctionIDs: [String] = []
                    var pendingAppurtenances: [EPANETAppurtenanceLogEntry] = []

                    for cut in activeCuts {
                        guard let pIdx = trial.pipes.firstIndex(where: { $0.id == cut.pipeID }) else { continue }
                        let pipe = trial.pipes[pIdx]
                        guard let p1 = trial.nodeCoordinate(cut.lowSideID),
                              let p2 = trial.nodeCoordinate(cut.highSideID) else { continue }
                        let eLow = trial.junctions.first(where: { $0.id == cut.lowSideID })?.elevation
                            ?? trial.tanks.first(where: { $0.id == cut.lowSideID })?.elevation
                            ?? trial.reservoirs.first(where: { $0.id == cut.lowSideID })?.totalHead ?? 0
                        let eHigh = trial.junctions.first(where: { $0.id == cut.highSideID })?.elevation ?? eLow

                        let inID = uniqNode("J-PMP-IN-")
                        let outID = uniqNode("J-PMP-OUT-")
                        let pmpID = uniqLink("PMP-BOOST-")
                        let tailID = uniqLink("P-PMP-")
                        let crvID = uniqCurve("CRV-BOOST-")

                        let ptIn = Point2D(x: p1.x + 0.35 * (p2.x - p1.x), y: p1.y + 0.35 * (p2.y - p1.y))
                        let ptOut = Point2D(x: p1.x + 0.45 * (p2.x - p1.x), y: p1.y + 0.45 * (p2.y - p1.y))
                        let vaultElev = ((eLow + 0.35 * (eHigh - eLow)) * 100).rounded() / 100.0

                        trial.junctions.append(Junction(id: inID, x: (ptIn.x * 100).rounded() / 100.0, y: (ptIn.y * 100).rounded() / 100.0, description: "Auto-placed booster pump suction", elevation: vaultElev, baseDemand: 0))
                        trial.junctions.append(Junction(id: outID, x: (ptOut.x * 100).rounded() / 100.0, y: (ptOut.y * 100).rounded() / 100.0, description: "Auto-placed booster pump discharge", elevation: vaultElev, baseDemand: 0))
                        trial.curves.append(DataCurve(
                            id: crvID,
                            curveType: .pump,
                            comment: "Auto-sized \(criteria.standard.shortName) booster curve",
                            points: [
                                Point2D(x: 0.0, y: ((targetBoostHead * 1.33) * 10).rounded() / 10.0),
                                Point2D(x: (qPerPump * 10).rounded() / 10.0, y: (targetBoostHead * 10).rounded() / 10.0),
                                Point2D(x: (qPerPump * 2.0 * 10).rounded() / 10.0, y: 0.0)
                            ]
                        ))
                        trial.pipes[pIdx].startNode = cut.lowSideID
                        trial.pipes[pIdx].endNode = inID
                        trial.pipes[pIdx].length = max(1.0, (pipe.length * 0.35 * 10).rounded() / 10.0)
                        trial.pumps.append(Pump(
                            id: pmpID,
                            startNode: inID,
                            endNode: outID,
                            description: "Auto-placed \(criteria.standard.shortName) Booster Pump",
                            pumpCurve: crvID
                        ))
                        trial.pipes.append(Pipe(
                            id: tailID,
                            startNode: outID,
                            endNode: cut.highSideID,
                            description: pipe.description,
                            length: max(1.0, (pipe.length * 0.65 * 10).rounded() / 10.0),
                            diameter: pipe.diameter,
                            roughness: pipe.roughness
                        ))
                        if initialDiameters[tailID] == nil { initialDiameters[tailID] = initialDiameters[pipe.id] ?? pipe.diameter }
                        suctionIDs.append(inID)
                        pendingAppurtenances.append(EPANETAppurtenanceLogEntry(
                            kind: "Booster Pump",
                            elementID: pmpID,
                            upstreamNode: cut.lowSideID,
                            downstreamNode: cut.highSideID,
                            settingOrHead: String(format: "H=%.1f %@, Q=%.1f %@", targetBoostHead, isSI ? "m" : "ft", qPerPump, model.hydraulics.flowUnits.rawValue),
                            reason: String(format: "High-zone pressure deficit (min P < %.1f %@)", minPLimit, isSI ? "mSS" : "psi")
                        ))
                        addedPumps += 1
                    }

                    if addedPumps > 0 {
                        let boostSim = engine.run(model: trial)
                        if boostSim.succeeded {
                            let (oldMinP, _) = Self.epanetPressureRange(model: model, sim: sim)
                            let (newMinP, _) = Self.epanetPressureRange(model: trial, sim: boostSim)
                            let suctionOK = suctionIDs.allSatisfy { sid in
                                (0..<boostSim.periodCount).allSatisfy { p in
                                    (boostSim.nodeValue(id: sid, parameter: .pressure, period: p, model: trial) ?? 0.0) >= -0.5
                                }
                            }
                            if suctionOK && newMinP > oldMinP + 2.0 * pressureScale {
                                model = trial
                                sim = boostSim
                                boostersAdded += addedPumps
                                appurtenancesAdded.append(contentsOf: pendingAppurtenances)

                                // Optionally attach a hilltop elevated balancing tank at the highest boosted junction
                                if allowHilltopTank && highZone.count >= 2 && model.tanks.isEmpty,
                                   let topJ = model.junctions.filter({ highZone.contains($0.id) }).max(by: { $0.elevation < $1.elevation }) {
                                    var tankTrial = model
                                    let tankID = "T-HILL-1"
                                    let riserID = uniqLink("P-TANK-")
                                    let tankBaseElev = ((topJ.elevation + criteria.minOperatingPressureM * lenScale) * 10).rounded() / 10.0
                                    tankTrial.tanks.append(Tank(
                                        id: tankID,
                                        x: topJ.x + 15.0,
                                        y: topJ.y + 15.0,
                                        description: "Auto-placed hilltop balancing tank",
                                        elevation: tankBaseElev,
                                        initLevel: 6.0 * lenScale,
                                        minLevel: 2.0 * lenScale,
                                        maxLevel: 10.0 * lenScale,
                                        diameter: 12.0 * lenScale
                                    ))
                                    tankTrial.pipes.append(Pipe(
                                        id: riserID,
                                        startNode: topJ.id,
                                        endNode: tankID,
                                        description: "Auto-placed elevated tank riser",
                                        length: 20.0 * lenScale,
                                        diameter: max(minMainD, 200.0 * diamScale),
                                        roughness: criteria.waterMaterial(forDiameterMM: 200.0).roughnessHW
                                    ))
                                    let tankSim = engine.run(model: tankTrial)
                                    if tankSim.succeeded {
                                        let (tMinP, _) = Self.epanetPressureRange(model: tankTrial, sim: tankSim)
                                        if tMinP >= minPLimit - 1.0 * pressureScale {
                                            model = tankTrial
                                            sim = tankSim
                                            tanksAdded += 1
                                            appurtenancesAdded.append(EPANETAppurtenanceLogEntry(
                                                kind: "Elevated Tank",
                                                elementID: tankID,
                                                upstreamNode: topJ.id,
                                                downstreamNode: tankID,
                                                settingOrHead: String(format: "Base=%.1f %@, Init=%.1f %@", tankBaseElev, isSI ? "m" : "ft", 6.0 * lenScale, isSI ? "m" : "ft"),
                                                reason: "High-zone balancing storage at peak elevation node \(topJ.id)"
                                            ))
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // 4. Pressure-Zone Cut-Set PRV Placement (handles branched & looped valley feeds, reservoirs/tanks, and all EPS periods)
        if sim.succeeded {
            var elevMap: [String: Double] = [:]
            for j in model.junctions { elevMap[j.id] = j.elevation }
            for t in model.tanks { elevMap[t.id] = t.elevation }
            for r in model.reservoirs { elevMap[r.id] = r.totalHead }

            var maxNodeP: [String: Double] = [:]
            for j in model.junctions {
                var hi = -Double.infinity
                for p in 0..<sim.periodCount {
                    if let v = sim.nodeValue(id: j.id, parameter: .pressure, period: p, model: model) {
                        hi = max(hi, v)
                    }
                }
                if hi.isFinite { maxNodeP[j.id] = hi }
            }

            let lowZone = Set(model.junctions.compactMap { j -> String? in
                guard let p = maxNodeP[j.id], p > maxPLimit else { return nil }
                return j.id
            })

            if !lowZone.isEmpty {
                var cutPipes: [(pipeID: String, upID: String, downID: String, downP: Double)] = []
                for pipe in model.pipes {
                    if pipe.id == "P-SRC" || pipe.id.hasPrefix("L-") || pipe.id.hasPrefix("P-TANK-") || pipe.id.hasPrefix("P-PRV-") || pipe.id.hasPrefix("P-PMP-") { continue }
                    if pipe.startNode.hasPrefix("J-PRV-") || pipe.endNode.hasPrefix("J-PRV-") || pipe.startNode.hasPrefix("J-PMP-") || pipe.endNode.hasPrefix("J-PMP-") { continue }
                    let sInLow = lowZone.contains(pipe.startNode)
                    let eInLow = lowZone.contains(pipe.endNode)
                    if sInLow == eInLow { continue }
                    let upID = sInLow ? pipe.endNode : pipe.startNode
                    let downID = sInLow ? pipe.startNode : pipe.endNode
                    // CRITICAL: Only place a PRV if water flows FROM !lowZone INTO lowZone across simulated periods
                    var forwardCount = 0
                    var reverseCount = 0
                    for p in 0..<sim.periodCount {
                        let hUp = sim.nodeValue(id: upID, parameter: .head, period: p, model: model) ?? 0
                        let hDown = sim.nodeValue(id: downID, parameter: .head, period: p, model: model) ?? 0
                        if hUp > hDown + 1e-3 { forwardCount += 1 }
                        else if hDown > hUp + 1e-3 { reverseCount += 1 }
                    }
                    if forwardCount == 0 || reverseCount > forwardCount { continue }
                    let downP = maxNodeP[downID] ?? 0
                    cutPipes.append((pipe.id, upID, downID, downP))
                }

                var trial = model
                var addedInBatch = 0
                var pendingPRVs: [EPANETAppurtenanceLogEntry] = []
                var usedNodeIDs = Set(trial.allNodeIDs)
                var usedLinkIDs = Set(trial.allLinkIDs)
                func uniqueNodeID(_ base: String) -> String {
                    var idx = 1
                    while usedNodeIDs.contains("\(base)\(idx)") { idx += 1 }
                    let id = "\(base)\(idx)"
                    usedNodeIDs.insert(id)
                    return id
                }
                func uniqueLinkID(_ base: String) -> String {
                    var idx = 1
                    while usedLinkIDs.contains("\(base)\(idx)") { idx += 1 }
                    let id = "\(base)\(idx)"
                    usedLinkIDs.insert(id)
                    return id
                }

                for cut in cutPipes.sorted(by: { $0.downP > $1.downP }) where addedInBatch < 12 {
                    guard let pIdx = trial.pipes.firstIndex(where: { $0.id == cut.pipeID }) else { continue }
                    let pipe = trial.pipes[pIdx]
                    guard let p1 = trial.nodeCoordinate(cut.upID), let p2 = trial.nodeCoordinate(cut.downID),
                          let eUp = elevMap[cut.upID], let eDown = elevMap[cut.downID] else { continue }

                    let auxInID = uniqueNodeID("J-PRV-IN-")
                    var maxHeadUp = eUp + 30.0 * lenScale
                    for p in 0..<sim.periodCount {
                        if let h = sim.nodeValue(id: cut.upID, parameter: .head, period: p, model: model) {
                            maxHeadUp = max(maxHeadUp, h)
                        }
                    }
                    let safeUpstreamHeadGap = (criteria.maxStaticPressureM - 7.0) * lenScale
                    let targetAuxElev = max(eDown + 1.0 * lenScale, min(eUp, maxHeadUp - safeUpstreamHeadGap))
                    let elevSpan = max(1.0, abs(eUp - eDown))
                    let frac = max(0.20, min(0.75, abs(eUp - targetAuxElev) / elevSpan))
                    let auxInPt = Point2D(x: p1.x + frac * (p2.x - p1.x), y: p1.y + frac * (p2.y - p1.y))
                    let auxOutFrac = min(0.88, frac + 0.08)
                    let auxOutPt = Point2D(x: p1.x + auxOutFrac * (p2.x - p1.x), y: p1.y + auxOutFrac * (p2.y - p1.y))

                    trial.junctions.append(Junction(
                        id: auxInID,
                        x: (auxInPt.x * 100).rounded() / 100.0,
                        y: (auxInPt.y * 100).rounded() / 100.0,
                        description: "Auto-placed PRV vault inlet",
                        elevation: (targetAuxElev * 100).rounded() / 100.0,
                        baseDemand: 0
                    ))
                    let auxOutID = uniqueNodeID("J-PRV-OUT-")
                    let desiredDownHGL = eDown + prvTargetP * pressureToHead
                    let auxOutElev = min(targetAuxElev, max(eDown, desiredDownHGL - 10.0 * lenScale))
                    // Convert head difference (ft or m) back to EPANET pressure units (psi or mSS) for PRV setting!
                    let localPRVSetting = max(10.0 * pressureScale, (desiredDownHGL - auxOutElev) / pressureToHead)
                    trial.junctions.append(Junction(
                        id: auxOutID,
                        x: (auxOutPt.x * 100).rounded() / 100.0,
                        y: (auxOutPt.y * 100).rounded() / 100.0,
                        description: "Auto-placed PRV vault outlet",
                        elevation: (auxOutElev * 100).rounded() / 100.0,
                        baseDemand: 0
                    ))
                    let prvID = uniqueLinkID("PRV-")
                    let tailPipeID = uniqueLinkID("P-PRV-")
                    trial.pipes[pIdx].startNode = cut.upID
                    trial.pipes[pIdx].endNode = auxInID
                    trial.pipes[pIdx].length = max(1.0, (pipe.length * frac * 10).rounded() / 10.0)
                    trial.valves.append(Valve(
                        id: prvID,
                        startNode: auxInID,
                        endNode: auxOutID,
                        description: "Auto-placed \(criteria.standard.shortName) PRV",
                        diameter: pipe.diameter,
                        valveType: .prv,
                        setting: String(format: "%.1f", localPRVSetting)
                    ))
                    trial.pipes.append(Pipe(
                        id: tailPipeID,
                        startNode: auxOutID,
                        endNode: cut.downID,
                        description: pipe.description,
                        length: max(1.0, (pipe.length * (1.0 - frac) * 10).rounded() / 10.0),
                        diameter: pipe.diameter,
                        roughness: pipe.roughness
                    ))
                    if initialDiameters[tailPipeID] == nil { initialDiameters[tailPipeID] = initialDiameters[pipe.id] ?? pipe.diameter }
                    pendingPRVs.append(EPANETAppurtenanceLogEntry(
                        kind: "PRV",
                        elementID: prvID,
                        upstreamNode: cut.upID,
                        downstreamNode: cut.downID,
                        settingOrHead: String(format: "%.1f %@", localPRVSetting, isSI ? "mSS" : "psi"),
                        reason: String(format: "Valley overpressure %.1f > %.1f %@", cut.downP, maxPLimit, isSI ? "mSS" : "psi")
                    ))
                    addedInBatch += 1
                }

                if addedInBatch > 0 {
                    let batchSim = engine.run(model: trial)
                    if batchSim.succeeded {
                        let (_, oldMaxP) = Self.epanetPressureRange(model: model, sim: sim)
                        let (newMinP, newMaxP) = Self.epanetPressureRange(model: trial, sim: batchSim)
                        if newMinP > 0.0 && newMaxP <= oldMaxP + 0.5 * pressureScale {
                            model = trial
                            sim = batchSim
                            prvsAdded += addedInBatch
                            appurtenancesAdded.append(contentsOf: pendingPRVs)
                        }
                    }
                }
            }
        }

        // 5. Cost-Optimized Sizing Pass: greedily downsize over-sized pipes by highest $/step savings while preserving all hydraulic limits
        let preOptCost = costCatalog.estimateEPANETCost(model: model).totalCostUSD
        if optimizeCost && sim.succeeded {
            let (baseMinP, baseMaxP) = Self.epanetPressureRange(model: model, sim: sim)
            let minPFloor = min(baseMinP - 0.1 * pressureScale, minPLimit)
            let maxPCeil = max(baseMaxP + 0.1 * pressureScale, maxPLimit)
            let lenToM = isSI ? 1.0 : 0.3048

            var candidates: [(idx: Int, prevD: Double, saving: Double)] = []
            for i in model.pipes.indices {
                let p = model.pipes[i]
                let isLateral = p.description.lowercased().contains("lateral") || p.id.hasPrefix("L-")
                if isLateral || p.id == "P-SRC" || p.id.hasPrefix("P-TANK-") { continue }
                guard let prevD = stdDiams.last(where: { $0 < p.diameter - 1e-3 && $0 >= minMainD - 1e-6 }) else { continue }
                let curMM = p.diameter / diamScale
                let prevMM = prevD / diamScale
                let saving = (costCatalog.waterPipeUSDPerMeter(diameterMM: curMM) - costCatalog.waterPipeUSDPerMeter(diameterMM: prevMM)) * p.length * lenToM
                if saving > 100.0 {
                    candidates.append((i, prevD, saving))
                }
            }

            for cand in candidates.sorted(by: { $0.saving > $1.saving }).prefix(16) {
                let pid = model.pipes[cand.idx].id
                var trial = model
                trial.pipes[cand.idx].diameter = cand.prevD
                if trial.hydraulics.headlossFormula == .hw {
                    trial.pipes[cand.idx].roughness = criteria.waterMaterial(forDiameterMM: cand.prevD / diamScale).roughnessHW
                }
                let tSim = engine.run(model: trial)
                guard tSim.succeeded else { continue }
                let (tMinP, tMaxP) = Self.epanetPressureRange(model: trial, sim: tSim)
                let tMaxV = Self.epanetMaxVelocity(model: trial, sim: tSim)
                let tMaxHL = Self.epanetMaxUnitHeadloss(model: trial, sim: tSim)
                if tMinP >= minPFloor && tMaxP <= maxPCeil && tMaxV <= maxVelLimit && tMaxHL <= criteria.maxUnitHeadlossMPerKm {
                    model = trial
                    sim = tSim
                    downsizeRuleByPipe[pid] = String(format: "Cost optimization (saved $%.0f within limits)", cand.saving)
                }
            }
        }

        // Safety rollback: never turn a runnable model into an un-runnable one
        var rolledBack = false
        if !sim.succeeded {
            let origSim = engine.run(model: sanitizedInput)
            if origSim.succeeded {
                model = sanitizedInput
                sim = origSim
                rolledBack = true
                prvsAdded = 0; boostersAdded = 0; tanksAdded = 0; reservoirAdjusted = false
                appurtenancesAdded = []
            }
        }

        // Reconcile upsizeLog and downsizeLog strictly from FINAL model & FINAL simulation results
        var upsizeLog: [EPANETPipeSizingLogEntry] = []
        var downsizeLog: [EPANETPipeSizingLogEntry] = []
        if !rolledBack {
            for p in model.pipes {
                let origD = initialDiameters[p.id] ?? p.diameter
                let finalD = p.diameter
                guard abs(finalD - origD) > 1e-3 else { continue }

                var peakQ = 0.0, peakV = 0.0, peakHL = 0.0
                if sim.succeeded {
                    for per in 0..<sim.periodCount {
                        if let q = sim.linkValue(id: p.id, parameter: .flow, period: per, model: model) { peakQ = max(peakQ, abs(q)) }
                        if let v = sim.linkValue(id: p.id, parameter: .velocity, period: per, model: model) { peakV = max(peakV, abs(v)) }
                        if let hl = sim.linkValue(id: p.id, parameter: .unitHeadloss, period: per, model: model) { peakHL = max(peakHL, abs(hl)) }
                    }
                }
                if finalD > origD + 1e-3 {
                    upsizeLog.append(EPANETPipeSizingLogEntry(
                        pipeID: p.id,
                        oldDiameter: origD,
                        newDiameter: finalD,
                        peakFlow: peakQ,
                        peakVelocity: peakV,
                        peakUnitHeadloss: peakHL,
                        rule: upsizeRuleByPipe[p.id] ?? "Hydraulic sizing",
                        action: "Upsized"
                    ))
                } else if finalD < origD - 1e-3 {
                    downsizeLog.append(EPANETPipeSizingLogEntry(
                        pipeID: p.id,
                        oldDiameter: origD,
                        newDiameter: finalD,
                        peakFlow: peakQ,
                        peakVelocity: peakV,
                        peakUnitHeadloss: peakHL,
                        rule: downsizeRuleByPipe[p.id] ?? "Cost optimization downsize",
                        action: "Downsized"
                    ))
                }
            }
        }

        // Compute residual pressure violations on final model
        let unitP = isSI ? "mSS" : "psi"
        let unitV = isSI ? "m/s" : "ft/s"
        var residualViolations: [EPANETPressureViolation] = []
        if sim.succeeded {
            for j in model.junctions {
                var lo = Double.infinity, hi = -Double.infinity
                for per in 0..<sim.periodCount {
                    if let val = sim.nodeValue(id: j.id, parameter: .pressure, period: per, model: model), val.isFinite {
                        lo = min(lo, val); hi = max(hi, val)
                    }
                }
                if lo.isFinite && lo < 0.0 {
                    residualViolations.append(EPANETPressureViolation(
                        nodeID: j.id,
                        violationType: "Negative Pressure (Vacuum/Cavitation)",
                        observedPressure: (lo * 100).rounded() / 100.0,
                        limitPressure: 0.0,
                        unit: unitP,
                        options: ["Add booster pump upstream", "Raise source reservoir/tank head", "Upsize supply trunk main"]
                    ))
                } else if lo.isFinite && lo < minPLimit - 0.1 * pressureScale {
                    residualViolations.append(EPANETPressureViolation(
                        nodeID: j.id,
                        violationType: "Low Operating Pressure",
                        observedPressure: (lo * 100).rounded() / 100.0,
                        limitPressure: (minPLimit * 100).rounded() / 100.0,
                        unit: unitP,
                        options: ["Create boosted high-pressure zone", "Add hilltop elevated tank", "Upsize feeding main"]
                    ))
                }
                if hi.isFinite && hi > maxPLimit + 0.1 * pressureScale {
                    residualViolations.append(EPANETPressureViolation(
                        nodeID: j.id,
                        violationType: "Excessive Static/Operating Pressure",
                        observedPressure: (hi * 100).rounded() / 100.0,
                        limitPressure: (maxPLimit * 100).rounded() / 100.0,
                        unit: unitP,
                        options: ["Install PRV on valley feed(s)", "Split pressure zone with closed boundary valve", "Lower supply reservoir/tank HGL"]
                    ))
                }
            }
        }

        let finalCostEstimate = costCatalog.estimateEPANETCost(model: model)
        let finalCost = finalCostEstimate.totalCostUSD
        let costSaved = max(0.0, preOptCost - finalCost)
        let (minP, maxP) = sim.succeeded ? Self.epanetPressureRange(model: model, sim: sim) : (0, 0)
        let maxV = sim.succeeded ? Self.epanetMaxVelocity(model: model, sim: sim) : 0
        let pipesUpsized = upsizeLog.count
        let pipesDownsized = downsizeLog.count

        var extras: [String] = []
        if prvsAdded > 0 { extras.append("\(prvsAdded) PRV(s)") }
        if boostersAdded > 0 { extras.append("\(boostersAdded) booster(s)") }
        if tanksAdded > 0 { extras.append("\(tanksAdded) tank(s)") }
        if !residualViolations.isEmpty { extras.append("\(residualViolations.count) residual pressure warning(s)") }
        let extraStr = extras.isEmpty ? "" : ", " + extras.joined(separator: ", ")

        let summary = String(
            format: "%@ Water Auto-Design: %d upsized, %d downsized%@ • P: %.1f–%.1f %@, Vmax: %.2f %@ • Est. $%.0fk",
            criteria.standard.shortName, pipesUpsized, pipesDownsized, extraStr, minP, maxP, unitP, maxV, unitV, finalCost / 1000.0
        )

        if !rolledBack {
            model.elevationMetadata.derivedDataStatus = .recomputed
            model.elevationMetadata.derivedDataTimestamp = ElevationTimestamp.nowISO8601()
        }

        return EPANETAutoDesignResult(
            standard: criteria.standard,
            model: model,
            results: sim,
            iterations: usedIterations,
            pipesUpsized: pipesUpsized,
            pipesDownsized: pipesDownsized,
            prvsAdded: prvsAdded,
            boostersAdded: boostersAdded,
            tanksAdded: tanksAdded,
            reservoirHeadAdjusted: reservoirAdjusted,
            minPressure: minP,
            maxPressure: maxP,
            maxVelocity: maxV,
            estimatedCostUSD: finalCost,
            costSavedUSD: costSaved,
            costEstimate: finalCostEstimate,
            upsizeLog: upsizeLog,
            downsizeLog: downsizeLog,
            appurtenancesAdded: appurtenancesAdded,
            residualViolations: residualViolations,
            summary: summary
        )
    }

    /// Removes duplicate node/link IDs and self-loops so EPANET never fails on malformed topology.
    private static func sanitizeEPANETTopology(_ input: NetworkModel) -> NetworkModel {
        var m = input
        var seenNodes = Set<String>()
        m.junctions = m.junctions.filter { seenNodes.insert($0.id).inserted }
        m.reservoirs = m.reservoirs.filter { seenNodes.insert($0.id).inserted }
        m.tanks = m.tanks.filter { seenNodes.insert($0.id).inserted }

        var seenLinks = Set<String>()
        m.pipes = m.pipes.filter { p in
            p.startNode != p.endNode && seenNodes.contains(p.startNode) && seenNodes.contains(p.endNode) && seenLinks.insert(p.id).inserted
        }
        m.pumps = m.pumps.filter { p in
            p.startNode != p.endNode && seenNodes.contains(p.startNode) && seenNodes.contains(p.endNode) && seenLinks.insert(p.id).inserted
        }
        m.valves = m.valves.filter { v in
            v.startNode != v.endNode && seenNodes.contains(v.startNode) && seenNodes.contains(v.endNode) && seenLinks.insert(v.id).inserted
        }
        return m
    }

    /// Collapses prior `Auto-placed` PRV vaults, booster vaults, and hilltop balancing tanks so re-running
    /// `autoDesignEPANET` (or switching standards) is cleanly idempotent without touching user-placed equipment.
    private static func collapseAutoPlacedEPANETAppurtenances(_ m: inout NetworkModel) {
        // 1. Remove auto-placed hilltop tank (T-HILL-*) and its riser pipe
        let autoTanks = m.tanks.filter { $0.description.lowercased().contains("auto-placed") }
        for tank in autoTanks {
            m.pipes.removeAll { $0.startNode == tank.id || $0.endNode == tank.id }
            m.tanks.removeAll { $0.id == tank.id }
        }

        // 2. Collapse auto-placed PRVs: upPipe (u -> J-PRV-IN) + PRV (J-PRV-IN -> J-PRV-OUT) + tailPipe (J-PRV-OUT -> v)
        let autoPRVs = m.valves.filter { $0.description.lowercased().contains("auto-placed") && $0.valveType == .prv }
        for prv in autoPRVs {
            let inNode = prv.startNode
            let outNode = prv.endNode
            guard let upIdx = m.pipes.firstIndex(where: { $0.endNode == inNode || $0.startNode == inNode }),
                  let dnIdx = m.pipes.firstIndex(where: { $0.startNode == outNode || $0.endNode == outNode }),
                  upIdx != dnIdx else { continue }
            let upPipe = m.pipes[upIdx]
            let dnPipe = m.pipes[dnIdx]
            let u = upPipe.endNode == inNode ? upPipe.startNode : upPipe.endNode
            let v = dnPipe.startNode == outNode ? dnPipe.endNode : dnPipe.startNode
            guard u != v else { continue }
            var merged = upPipe
            merged.startNode = u
            merged.endNode = v
            merged.length = ((upPipe.length + dnPipe.length) * 10.0).rounded() / 10.0
            merged.diameter = max(upPipe.diameter, dnPipe.diameter)
            let hi = max(upIdx, dnIdx), lo = min(upIdx, dnIdx)
            m.pipes.remove(at: hi)
            m.pipes.remove(at: lo)
            m.pipes.append(merged)
            m.valves.removeAll { $0.id == prv.id }
            m.junctions.removeAll { $0.id == inNode || $0.id == outNode }
        }

        // 3. Collapse auto-placed Booster Pumps: upPipe (u -> J-PMP-IN) + Pump (J-PMP-IN -> J-PMP-OUT) + tailPipe (J-PMP-OUT -> v)
        let autoPumps = m.pumps.filter { $0.description.lowercased().contains("auto-placed") }
        var removedCurves: Set<String> = []
        for pmp in autoPumps {
            let inNode = pmp.startNode
            let outNode = pmp.endNode
            guard let upIdx = m.pipes.firstIndex(where: { $0.endNode == inNode || $0.startNode == inNode }),
                  let dnIdx = m.pipes.firstIndex(where: { $0.startNode == outNode || $0.endNode == outNode }),
                  upIdx != dnIdx else { continue }
            let upPipe = m.pipes[upIdx]
            let dnPipe = m.pipes[dnIdx]
            let u = upPipe.endNode == inNode ? upPipe.startNode : upPipe.endNode
            let v = dnPipe.startNode == outNode ? dnPipe.endNode : dnPipe.startNode
            guard u != v else { continue }
            var merged = upPipe
            merged.startNode = u
            merged.endNode = v
            merged.length = ((upPipe.length + dnPipe.length) * 10.0).rounded() / 10.0
            merged.diameter = max(upPipe.diameter, dnPipe.diameter)
            let hi = max(upIdx, dnIdx), lo = min(upIdx, dnIdx)
            m.pipes.remove(at: hi)
            m.pipes.remove(at: lo)
            m.pipes.append(merged)
            if !pmp.pumpCurve.isEmpty { removedCurves.insert(pmp.pumpCurve) }
            m.pumps.removeAll { $0.id == pmp.id }
            m.junctions.removeAll { $0.id == inNode || $0.id == outNode }
        }
        if !removedCurves.isEmpty {
            let stillUsed = Set(m.pumps.map(\.pumpCurve))
            m.curves.removeAll { removedCurves.contains($0.id) && !stillUsed.contains($0.id) }
        }
    }

    // MARK: - SWMM 5.2 Auto-Design (Gravity Sewer & Stormwater)

    public func autoDesignSWMM(
        model inputModel: SWMMModel,
        standard: DesignStandard = .ilbank,
        maxIterations: Int = 6,
        optimizeCost: Bool = true
    ) -> SWMMAutoDesignResult {
        autoDesignSWMM(model: inputModel, criteria: standard.criteria, maxIterations: maxIterations, optimizeCost: optimizeCost)
    }

    /// Part A1: Length-weighted L2 isotonic regression (Pool Adjacent Violators / projected L2 on DAG)
    /// so `groundDesign[u] >= groundDesign[v]` for every oriented conduit `(u -> v)` without overwriting `groundRaw`.
    public static func fitMonotoneGroundProfile(
        rawGround: [String: Double],
        conduits: [(from: String, to: String, length: Double)],
        topoOrder: [String],
        terrainJumpThreshold: Double = 3.0
    ) -> (groundDesign: [String: Double], deviations: [SWMMGroundFitDeviation]) {
        var g = rawGround
        var weights: [String: Double] = [:]
        for n in rawGround.keys { weights[n] = 1.0 }
        for c in conduits {
            let halfLen = max(1.0, c.length * 0.5)
            weights[c.from, default: 0.0] += halfLen
            weights[c.to, default: 0.0] += halfLen
        }

        // Weighted cyclic L2 projection onto the monotone cone {g[u] >= g[v] for all (u -> v)}
        if !conduits.isEmpty {
            for _ in 0..<120 {
                var maxViolation = 0.0
                for c in conduits {
                    guard let gu = g[c.from], let gv = g[c.to] else { continue }
                    if gu < gv - 1e-9 {
                        maxViolation = max(maxViolation, gv - gu)
                        let wu = max(1.0, weights[c.from] ?? 1.0)
                        let wv = max(1.0, weights[c.to] ?? 1.0)
                        let pooled = (wu * gu + wv * gv) / (wu + wv)
                        g[c.from] = pooled
                        g[c.to] = pooled
                    }
                }
                if maxViolation < 1e-6 { break }
            }
        }

        // Final strict upstream-to-downstream monotone pass to guarantee g[u] >= g[v] to machine precision
        var outByNode: [String: [String]] = [:]
        for c in conduits {
            outByNode[c.from, default: []].append(c.to)
        }
        for u in topoOrder {
            guard let gu = g[u] else { continue }
            for v in outByNode[u] ?? [] {
                if let gv = g[v], gv > gu {
                    g[v] = gu
                }
            }
        }

        // Flag terrain-jump suspects where adjacent raw ground jumps by > 3.0 m (or scaled threshold)
        var jumpNodes: Set<String> = []
        for c in conduits {
            if let ru = rawGround[c.from], let rv = rawGround[c.to], abs(ru - rv) > terrainJumpThreshold {
                jumpNodes.insert(c.from)
                jumpNodes.insert(c.to)
            }
        }

        var deviations: [SWMMGroundFitDeviation] = []
        for id in topoOrder {
            guard let raw = rawGround[id], let des = g[id] else { continue }
            let roundedDes = (des * 100.0).rounded() / 100.0
            g[id] = roundedDes
            let delta = ((roundedDes - raw) * 100.0).rounded() / 100.0
            let isJump = jumpNodes.contains(id)
            if abs(delta) > 0.005 || isJump {
                deviations.append(SWMMGroundFitDeviation(
                    nodeID: id,
                    groundRaw: (raw * 100.0).rounded() / 100.0,
                    groundDesign: roundedDes,
                    delta: delta,
                    isTerrainJumpSuspect: isJump
                ))
            }
        }

        // Re-enforce monotonicity after 0.01 rounding (round is monotone, but ensure strictness)
        for u in topoOrder {
            guard let gu = g[u] else { continue }
            for v in outByNode[u] ?? [] {
                if let gv = g[v], gv > gu {
                    g[v] = gu
                }
            }
        }

        return (g, deviations)
    }

    public func autoDesignSWMM(
        model inputModel: SWMMModel,
        criteria: HydraulicDesignCriteria,
        maxIterations: Int = 6,
        optimizeCost: Bool = true
    ) -> SWMMAutoDesignResult {
        var sanitizedInput = Self.sanitizeSWMMTopology(inputModel)
        Self.collapseLegacyDMChains(&sanitizedInput)
        var model = sanitizedInput
        let engine = SWMMEngine()
        let costCatalog = PipeUnitCostCatalog()
        let isSI = model.options.flowUnits.isSI
        let lenScale = isSI ? 1.0 : 3.280839895

        // Enforce Dynamic Wave with stable step for looped street grids
        model.options.routingModel = .dynwave
        model.options.routingStep = "00:00:15"
        model.options.minSlope = 0.0

        let stdDiamsM = criteria.sewerStandardDiametersMM.map { ($0 / 1000.0) * lenScale }
        let minMainM = (criteria.minSewerMainMM / 1000.0) * lenScale
        let minCover = criteria.minCoverDepthM * lenScale
        let maxDepthCap = criteria.maxManholeDepthM * lenScale
        let defaultBurial = max(minCover + minMainM, 2.2 * lenScale)

        var conduitsDownsized = 0
        var invertsGraded = 0
        var dropManholesAdded = 0
        var manholesInserted = 0
        var adverseReversed = 0
        var upsizeLog: [SWMMUpsizeLogEntry] = []
        var downsizeLog: [SWMMUpsizeLogEntry] = []
        var infeasibleReaches: [SWMMInfeasibleReach] = []
        var groundFitDeviations: [SWMMGroundFitDeviation] = []

        // Track initial diameters and sizing rules so final upsizeLog/downsizeLog are reconciled strictly from final model & results (T4)
        var initialDiameters: [String: Double] = [:]
        var upsizeRuleByConduit: [String: String] = [:]
        var downsizeRuleByConduit: [String: String] = [:]
        var firstFullnessBefore: [String: Double] = [:]

        // 1. Baseline: snap conduits to standard diameters (>= minMain) and assign realistic Manning's n
        for i in model.conduits.indices {
            let cid = model.conduits[i].id
            let isLateral = cid.hasPrefix("L-")
            let minD = isLateral ? (0.15 * lenScale) : minMainM
            let oldD = model.conduits[i].geom1
            initialDiameters[cid] = oldD
            let target = max(minD, oldD)
            let snapped = stdDiamsM.first(where: { $0 >= target - 1e-4 }) ?? stdDiamsM.last!
            if snapped > oldD + 1e-4 {
                upsizeRuleByConduit[cid] = "Minimum diameter standard (\(Int(criteria.minSewerMainMM)) mm)"
            }
            model.conduits[i].geom1 = snapped
            model.conduits[i].roughness = criteria.sewerManningN(forDiameterMeters: snapped / lenScale)
            model.conduits[i].length = max(5.0 * lenScale, model.conduits[i].length)
            model.conduits[i].inOffset = 0
            model.conduits[i].outOffset = 0
        }

        // 2. Capture raw ground per node (groundRaw is NEVER overwritten)
        let outfallSet = Set(model.outfalls.map(\.id))
        var rawGroundMap: [String: Double] = [:]
        var origInvertMap: [String: Double] = [:]
        for i in model.junctions.indices {
            let j = model.junctions[i]
            origInvertMap[j.id] = j.invertElev
            let depth = j.maxDepth > 0.1 * lenScale ? j.maxDepth : defaultBurial
            let rawG = j.groundRaw ?? (j.invertElev + depth)
            model.junctions[i].groundRaw = (rawG * 100.0).rounded() / 100.0
            rawGroundMap[j.id] = rawG
        }
        for i in model.outfalls.indices {
            let o = model.outfalls[i]
            origInvertMap[o.id] = o.invertElev
            let rawG = o.groundRaw ?? (o.invertElev + defaultBurial)
            model.outfalls[i].groundRaw = (rawG * 100.0).rounded() / 100.0
            rawGroundMap[o.id] = rawG
        }
        for i in model.storages.indices {
            let s = model.storages[i]
            origInvertMap[s.id] = s.invertElev
            let depth = s.maxDepth > 0.1 * lenScale ? s.maxDepth : max(defaultBurial, 3.0 * lenScale)
            let rawG = s.groundRaw ?? (s.invertElev + depth)
            model.storages[i].groundRaw = (rawG * 100.0).rounded() / 100.0
            rawGroundMap[s.id] = rawG
        }

        // T3: Lexicographic Terrain-First Dijkstra Drainage Potential from all outfalls.
        // Minimizes cumulative raw-ground climb (primary) then total path length (secondary), guaranteeing a sink-free DAG.
        func computeDrainagePotential(in m: SWMMModel, ground: [String: Double]) -> [String: Double] {
            var adj: [String: [(neighbor: String, length: Double)]] = [:]
            for c in m.conduits {
                adj[c.fromNode, default: []].append((c.toNode, c.length))
                adj[c.toNode, default: []].append((c.fromNode, c.length))
            }
            struct LexCost {
                var climb: Double
                var dist: Double
                var scalar: Double { climb * 1_000_000.0 + dist }
                func isBetter(than other: LexCost) -> Bool {
                    if abs(climb - other.climb) > 1e-4 { return climb < other.climb }
                    return dist < other.dist - 1e-6
                }
            }
            var cost: [String: LexCost] = [:]
            for o in outfallSet { cost[o] = LexCost(climb: 0.0, dist: 0.0) }
            var unvisited = Set(m.allNodeIDs)
            while !unvisited.isEmpty {
                var bestNode: String? = nil
                var bestCost = LexCost(climb: .infinity, dist: .infinity)
                for n in unvisited {
                    if let c = cost[n], c.climb.isFinite {
                        if bestNode == nil || c.isBetter(than: bestCost) {
                            bestCost = c
                            bestNode = n
                        }
                    }
                }
                guard let v = bestNode else { break }
                unvisited.remove(v)
                let rimV = ground[v] ?? (origInvertMap[v] ?? 0)
                for edge in adj[v] ?? [] {
                    let u = edge.neighbor
                    guard unvisited.contains(u) else { continue }
                    let rimU = ground[u] ?? (origInvertMap[u] ?? 0)
                    // Flow goes u -> v; climb occurs when rimV > rimU
                    let stepClimb = max(0.0, (rimV - rimU) / lenScale)
                    let stepDist = max(0.01, edge.length / lenScale)
                    let alt = LexCost(climb: bestCost.climb + stepClimb, dist: bestCost.dist + stepDist)
                    if let cur = cost[u] {
                        if alt.isBetter(than: cur) { cost[u] = alt }
                    } else {
                        cost[u] = alt
                    }
                }
            }
            var out: [String: Double] = [:]
            for (k, v) in cost { out[k] = v.scalar }
            return out
        }

        var drainPotential = computeDrainagePotential(in: model, ground: rawGroundMap)

        func isHigherDrainage(_ a: String, than b: String, potential: [String: Double], ground: [String: Double]) -> Bool {
            let aOut = outfallSet.contains(a) ? 0 : 1
            let bOut = outfallSet.contains(b) ? 0 : 1
            if aOut != bOut { return aOut > bOut }
            let pA = potential[a] ?? 1e9
            let pB = potential[b] ?? 1e9
            if abs(pA - pB) > 1e-6 { return pA > pB }
            let rimA = ground[a] ?? (origInvertMap[a] ?? 0)
            let rimB = ground[b] ?? (origInvertMap[b] ?? 0)
            if abs(rimA - rimB) > 1e-4 { return rimA > rimB }
            return a > b
        }

        // Orient conduits along the terrain-first drainage potential (guaranteed sink-free & acyclic)
        for i in model.conduits.indices {
            let u = model.conduits[i].fromNode
            let v = model.conduits[i].toNode
            if isHigherDrainage(v, than: u, potential: drainPotential, ground: rawGroundMap) {
                model.conduits[i].fromNode = v
                model.conduits[i].toNode = u
                model.conduits[i].vertices.reverse()
                adverseReversed += 1
            }
        }

        // Part A1: Fit monotone groundDesign profile on original nodes BEFORE inserting spacing manholes
        let origTopoNodes = model.allNodeIDs.sorted { isHigherDrainage($0, than: $1, potential: drainPotential, ground: rawGroundMap) }
        let origEdgeTuples = model.conduits.map { ($0.fromNode, $0.toNode, $0.length) }
        let fitResult = Self.fitMonotoneGroundProfile(
            rawGround: rawGroundMap,
            conduits: origEdgeTuples,
            topoOrder: origTopoNodes,
            terrainJumpThreshold: 3.0 * lenScale
        )
        var groundDesignMap = fitResult.groundDesign
        groundFitDeviations = fitResult.deviations

        for i in model.junctions.indices {
            model.junctions[i].groundDesign = groundDesignMap[model.junctions[i].id]
        }
        for i in model.outfalls.indices {
            model.outfalls[i].groundDesign = groundDesignMap[model.outfalls[i].id]
        }
        for i in model.storages.indices {
            model.storages[i].groundDesign = groundDesignMap[model.storages[i].id]
        }

        // Part A2: Real Municipal Manhole Spacing — linearly interpolate groundDesign along chainage
        // (NEVER resample DEM at inserted manholes; guarantees 0 uphill sub-segments)
        var usedNodeIDs = Set(model.allNodeIDs)
        var usedLinkIDs = Set(model.allLinkIDs)
        func nextUniqueMHID() -> String {
            var i = 1
            while usedNodeIDs.contains("MH-\(i)") { i += 1 }
            let id = "MH-\(i)"
            usedNodeIDs.insert(id)
            return id
        }
        func nextUniqueSegmentID(base: String, preferredSuffix: Int) -> String {
            var candidate = "\(base)-\(preferredSuffix)"
            var extra = preferredSuffix
            while usedLinkIDs.contains(candidate) {
                extra += 1
                candidate = "\(base)-\(extra)"
            }
            usedLinkIDs.insert(candidate)
            return candidate
        }

        var spacedConduits: [SWMMConduit] = []
        for c in model.conduits {
            let isSpecial = c.id == "C-OUT" || c.id.hasPrefix("L-") || outfallSet.contains(c.toNode) || outfallSet.contains(c.fromNode)
            let maxSpacing = criteria.maxManholeSpacingMeters(diameterMeters: c.geom1 / lenScale) * lenScale
            guard !isSpecial,
                  c.fromNode != c.toNode,
                  let p1 = model.nodeCoordinate(c.fromNode),
                  let p2 = model.nodeCoordinate(c.toNode) else {
                spacedConduits.append(c)
                continue
            }

            let gd1 = groundDesignMap[c.fromNode] ?? rawGroundMap[c.fromNode] ?? ((origInvertMap[c.fromNode] ?? 100.0) + defaultBurial)
            let gd2 = groundDesignMap[c.toNode] ?? rawGroundMap[c.toNode] ?? ((origInvertMap[c.toNode] ?? 100.0) + defaultBurial)
            let (_, maxS) = criteria.sewerSlopeLimits(diameterMeters: c.geom1 / lenScale)
            let slopeCap = min(maxS, 0.025)
            let rawDrop = max(0.0, gd1 - gd2)
            let excessDrop = max(0.0, rawDrop - c.length * slopeCap)

            let spacingSegs = c.length > maxSpacing * 1.05 ? Int(ceil(c.length / maxSpacing)) : 1
            let dropSegs = (excessDrop > 3.5 * lenScale && c.length >= 25.0 * lenScale)
                ? min(Int(floor(c.length / (15.0 * lenScale))), Int(ceil(excessDrop / (3.5 * lenScale))))
                : 1
            let segCount = max(spacingSegs, dropSegs)

            guard segCount >= 2 else {
                spacedConduits.append(c)
                continue
            }

            let fullPoly = [p1] + c.vertices + [p2]
            let subPolys = Self.splitPolyline(fullPoly, into: segCount)
            let segLen = (c.length / Double(segCount) * 10.0).rounded() / 10.0

            var prevNode = c.fromNode
            for s in 1...segCount {
                let nextNode: String
                let segVerts: [Point2D]
                let sub = subPolys[s - 1]
                if s < segCount {
                    let mhID = nextUniqueMHID()
                    let frac = Double(s) / Double(segCount)
                    let endPt = sub.last ?? Point2D(x: p1.x + frac * (p2.x - p1.x), y: p1.y + frac * (p2.y - p1.y))
                    // Linear interpolation of monotone groundDesign along chainage (never uphill)
                    let mhGD = ((gd1 + frac * (gd2 - gd1)) * 100.0).rounded() / 100.0
                    let mhInv = ((mhGD - defaultBurial) * 100.0).rounded() / 100.0
                    groundDesignMap[mhID] = mhGD
                    rawGroundMap[mhID] = mhGD
                    origInvertMap[mhID] = mhInv
                    model.junctions.append(SWMMJunction(
                        id: mhID,
                        x: (endPt.x * 100).rounded() / 100.0,
                        y: (endPt.y * 100).rounded() / 100.0,
                        invertElev: mhInv,
                        maxDepth: (defaultBurial * 100).rounded() / 100.0,
                        baseInflow: 0,
                        groundRaw: mhGD,
                        groundDesign: mhGD
                    ))
                    model.elevationProvenance[mhID] = ElevationProvenance(
                        value: mhGD,
                        rawFetchedValue: nil,
                        origin: .derived,
                        sourceName: "Linear interpolation along chainage",
                        sourceResolutionMeters: 0,
                        verticalReference: model.elevationMetadata.verticalReference,
                        units: isSI ? "m" : "ft",
                        timestamp: ElevationTimestamp.nowISO8601()
                    )
                    manholesInserted += 1
                    nextNode = mhID
                } else {
                    nextNode = c.toNode
                }
                segVerts = sub.count > 2 ? Array(sub.dropFirst().dropLast()) : []

                var seg = c
                seg.id = s == 1 ? c.id : nextUniqueSegmentID(base: c.id, preferredSuffix: s)
                if s > 1 {
                    initialDiameters[seg.id] = initialDiameters[c.id] ?? c.geom1
                    if let r = upsizeRuleByConduit[c.id] { upsizeRuleByConduit[seg.id] = r }
                }
                seg.fromNode = prevNode
                seg.toNode = nextNode
                seg.vertices = segVerts
                seg.length = max(5.0 * lenScale, segLen)
                spacedConduits.append(seg)
                prevNode = nextNode
            }
        }
        model.conduits = spacedConduits
        drainPotential = computeDrainagePotential(in: model, ground: groundDesignMap)

        // Part A3: Constrained Recurrence Grading (upstream -> downstream, 0 adverse conduits, record infeasible reaches)
        var maxDiamAtNode: [String: Double] = [:]
        for c in model.conduits {
            maxDiamAtNode[c.fromNode] = max(maxDiamAtNode[c.fromNode] ?? minMainM, c.geom1)
            maxDiamAtNode[c.toNode] = max(maxDiamAtNode[c.toNode] ?? minMainM, c.geom1)
        }

        var invertMap: [String: Double] = [:]
        for j in model.junctions {
            let gd = groundDesignMap[j.id] ?? (j.invertElev + defaultBurial)
            let dNode = maxDiamAtNode[j.id] ?? minMainM
            let shallowTarget = gd - max(minCover + dNode, 2.0 * lenScale)
            let deepestAllowed = gd - maxDepthCap
            invertMap[j.id] = max(deepestAllowed, shallowTarget)
        }
        for o in model.outfalls {
            invertMap[o.id] = o.invertElev
        }
        for s in model.storages {
            let gd = groundDesignMap[s.id] ?? (s.invertElev + max(defaultBurial, 3.0 * lenScale))
            let dNode = maxDiamAtNode[s.id] ?? minMainM
            let shallowTarget = gd - max(minCover + dNode, 2.5 * lenScale)
            invertMap[s.id] = max(gd - maxDepthCap, shallowTarget)
        }

        // Pre-deepen upstream manholes on steep reaches within maxDepthCap so drop manholes absorb steep excess
        for c in model.conduits {
            let u = c.fromNode
            let v = c.toNode
            guard !outfallSet.contains(u), !outfallSet.contains(v),
                  let gdU = groundDesignMap[u], let gdV = groundDesignMap[v],
                  let curZU = invertMap[u], c.length > 0 else { continue }
            let (_, maxS) = criteria.sewerSlopeLimits(diameterMeters: c.geom1 / lenScale)
            let slopeCap = min(maxS, 0.025)
            let shallowV = gdV - max(minCover + (maxDiamAtNode[v] ?? minMainM), 2.0 * lenScale)
            let maxStartZ = shallowV + c.length * slopeCap
            if curZU > maxStartZ + 0.05 * lenScale {
                let deepened = max(gdU - maxDepthCap, maxStartZ)
                if deepened < curZU {
                    invertMap[u] = ((deepened * 1000).rounded()) / 1000.0
                }
            }
        }

        // Topological order using Kahn's algorithm on the oriented conduits (fallback to drainage potential)
        var inDegree: [String: Int] = [:]
        var outEdges: [String: [Int]] = [:]
        for n in model.allNodeIDs { inDegree[n] = 0 }
        for i in model.conduits.indices {
            let c = model.conduits[i]
            outEdges[c.fromNode, default: []].append(i)
            inDegree[c.toNode, default: 0] += 1
        }
        var topoQueue = model.allNodeIDs
            .filter { (inDegree[$0] ?? 0) == 0 }
            .sorted { isHigherDrainage($0, than: $1, potential: drainPotential, ground: groundDesignMap) }
        var topoNodes: [String] = []
        var qIdx = 0
        while qIdx < topoQueue.count {
            let u = topoQueue[qIdx]; qIdx += 1
            topoNodes.append(u)
            for ci in outEdges[u] ?? [] {
                let v = model.conduits[ci].toNode
                inDegree[v, default: 1] -= 1
                if (inDegree[v] ?? 0) == 0 {
                    topoQueue.append(v)
                }
            }
        }
        if topoNodes.count < model.allNodeIDs.count {
            let seen = Set(topoNodes)
            let rem = model.allNodeIDs.filter { !seen.contains($0) }
                .sorted { isHigherDrainage($0, than: $1, potential: drainPotential, ground: groundDesignMap) }
            topoNodes.append(contentsOf: rem)
        }

        let infeasibleOptions = [
            "Raise manhole depth cap (with deep-trench shoring warning)",
            "Insert lift station / pump on this reach",
            "Reroute alignment along lower-ground corridor"
        ]

        // T5: Floor graded inverts to 0.001 m so short conduits on flat whole-metre plateaus never round below minS.
        for u in topoNodes {
            guard let zU = invertMap[u] else { continue }
            for ci in outEdges[u] ?? [] {
                let c = model.conduits[ci]
                let v = c.toNode
                guard let zV = invertMap[v] else { continue }
                let (minS, _) = criteria.sewerSlopeLimits(diameterMeters: c.geom1 / lenScale)
                let reqS = (c.id == "C-OUT" || outfallSet.contains(v)) ? max(0.005, minS) : max(0.003, minS)
                let reqDrop = max(0.01 * lenScale, c.length * reqS)
                let desiredZV = floor((zU - reqDrop) * 1000.0) / 1000.0
                if zV > desiredZV + 1e-5 {
                    if outfallSet.contains(v) {
                        invertMap[v] = desiredZV
                        invertsGraded += 1
                    } else {
                        let gdV = groundDesignMap[v] ?? (zV + defaultBurial)
                        let floorZV = floor((gdV - maxDepthCap) * 1000.0) / 1000.0
                        if desiredZV < floorZV - 1e-5 {
                            // Because groundDesign[u] >= groundDesign[v] and zU >= gdU - maxDepthCap,
                            // floorZV <= zU is mathematically guaranteed (0 adverse conduits!).
                            let safeZ = min(zU, floorZV)
                            if zV > safeZ + 1e-5 {
                                invertMap[v] = safeZ
                                invertsGraded += 1
                            }
                            let reqDepth = ((gdV - desiredZV) * 100.0).rounded() / 100.0
                            infeasibleReaches.append(SWMMInfeasibleReach(
                                conduitID: c.id,
                                fromNode: u,
                                toNode: v,
                                length: c.length,
                                requiredDepth: reqDepth,
                                maxDepthCap: maxDepthCap,
                                options: infeasibleOptions
                            ))
                        } else {
                            invertMap[v] = desiredZV
                            invertsGraded += 1
                        }
                    }
                }
            }
        }

        // Write graded inverts to 0.001 m precision and ALWAYS recompute MaxDepth = groundDesign - invertElev (T5)
        for i in model.junctions.indices {
            let id = model.junctions[i].id
            if let z = invertMap[id] {
                let roundedZ = (z * 1000.0).rounded() / 1000.0
                let gd = groundDesignMap[id] ?? (roundedZ + defaultBurial)
                model.junctions[i].invertElev = roundedZ
                model.junctions[i].groundDesign = (gd * 100.0).rounded() / 100.0
                let computedDepth = max(0.5 * lenScale, gd - roundedZ)
                model.junctions[i].maxDepth = (min(maxDepthCap, computedDepth) * 1000.0).rounded() / 1000.0
            }
        }
        for i in model.outfalls.indices {
            let id = model.outfalls[i].id
            if let z = invertMap[id] {
                model.outfalls[i].invertElev = (z * 1000.0).rounded() / 1000.0
                if let gd = groundDesignMap[id] {
                    model.outfalls[i].groundDesign = (gd * 100.0).rounded() / 100.0
                }
            }
        }
        for i in model.storages.indices {
            let id = model.storages[i].id
            if let z = invertMap[id] {
                let roundedZ = (z * 1000.0).rounded() / 1000.0
                let gd = groundDesignMap[id] ?? (roundedZ + 3.0 * lenScale)
                model.storages[i].invertElev = roundedZ
                model.storages[i].groundDesign = (gd * 100.0).rounded() / 100.0
                model.storages[i].maxDepth = (min(maxDepthCap, max(0.5 * lenScale, gd - roundedZ)) * 1000.0).rounded() / 1000.0
            }
        }

        // T2: Enrich groundFitDeviations with invertMinusGroundRaw, pipeAboveRawTerrain, and reviewRequired
        // using engineer-set maxSilentGroundFitDeviation (no default: when nil, every deviated node requires review).
        let silentLimitScaled = criteria.maxSilentGroundFitDeviation.map { $0 * lenScale }
        var enrichedDeviations: [SWMMGroundFitDeviation] = []
        var seenDevNodes: Set<String> = []
        for dev in groundFitDeviations {
            let z = invertMap[dev.nodeID] ?? (dev.groundDesign - defaultBurial)
            let invMinusRaw = ((z - dev.groundRaw) * 100.0).rounded() / 100.0
            let aboveRaw = z > dev.groundRaw + 1e-4
            let needsReview: Bool = {
                if aboveRaw { return true }
                if let limit = silentLimitScaled {
                    return abs(dev.delta) > limit + 1e-6
                }
                return abs(dev.delta) > 0.005
            }()
            enrichedDeviations.append(SWMMGroundFitDeviation(
                nodeID: dev.nodeID,
                groundRaw: dev.groundRaw,
                groundDesign: dev.groundDesign,
                delta: dev.delta,
                invertMinusGroundRaw: invMinusRaw,
                pipeAboveRawTerrain: aboveRaw,
                reviewRequired: needsReview,
                isTerrainJumpSuspect: dev.isTerrainJumpSuspect
            ))
            seenDevNodes.insert(dev.nodeID)
        }
        for j in model.junctions where !seenDevNodes.contains(j.id) {
            let raw = j.effectiveGroundRaw
            if j.invertElev > raw + 1e-4 {
                let des = j.effectiveGroundDesign
                let delta = ((des - raw) * 100.0).rounded() / 100.0
                let invMinusRaw = ((j.invertElev - raw) * 100.0).rounded() / 100.0
                enrichedDeviations.append(SWMMGroundFitDeviation(
                    nodeID: j.id,
                    groundRaw: (raw * 100.0).rounded() / 100.0,
                    groundDesign: (des * 100.0).rounded() / 100.0,
                    delta: delta,
                    invertMinusGroundRaw: invMinusRaw,
                    pipeAboveRawTerrain: true,
                    reviewRequired: true,
                    isTerrainJumpSuspect: false
                ))
            }
        }
        groundFitDeviations = enrichedDeviations

        let infeasibleIDSet = Set(infeasibleReaches.map(\.conduitID))

        // 5. Real Drop Manholes (Şütlü Baca, outOffset <= 4.0 m) at existing manholes — NEVER mutates invertElev
        // T6: Respect full minCoverDepthM above pipe crown so drop offsets never create shallow-cover violations.
        func applyDropOffsets(_ m: inout SWMMModel) -> Int {
            var inv: [String: Double] = [:]
            var depthMap: [String: Double] = [:]
            for j in m.junctions { inv[j.id] = j.invertElev; depthMap[j.id] = j.maxDepth }
            for o in m.outfalls { inv[o.id] = o.invertElev }
            for s in m.storages { inv[s.id] = s.invertElev; depthMap[s.id] = s.maxDepth }

            let maxRealDrop = 4.0 * lenScale
            let vTarget = 0.88 * criteria.maxSewerVelocityMS
            var drops = 0
            for i in m.conduits.indices {
                let c = m.conduits[i]
                guard let z1 = inv[c.fromNode], let z2 = inv[c.toNode], c.length > 0 else { continue }
                let dMeters = max(0.15, c.geom1 / lenScale)
                let (minS, maxS) = criteria.sewerSlopeLimits(diameterMeters: dMeters)
                let n = max(0.009, c.roughness)
                let sVelCap = pow((vTarget * n) / (1.12 * pow(dMeters / 4.0, 2.0 / 3.0)), 2.0)
                let slopeCap = max(minS * 1.5, min(maxS, sVelCap))
                let rawDrop = z1 - z2
                let maxAllowedDrop = c.length * slopeCap
                if rawDrop > maxAllowedDrop + 0.05 * lenScale, let nodeDepth = depthMap[c.toNode] {
                    let neededOffset = rawDrop - maxAllowedDrop
                    let safeMaxOffset = max(0.0, min(maxRealDrop, nodeDepth - c.geom1 - minCover))
                    let applied = min(neededOffset, safeMaxOffset)
                    if applied > 0.05 * lenScale {
                        m.conduits[i].outOffset = (applied * 100.0).rounded() / 100.0
                        drops += 1
                    } else {
                        m.conduits[i].outOffset = 0
                    }
                } else {
                    m.conduits[i].outOffset = 0
                }
            }
            return drops
        }

        dropManholesAdded = applyDropOffsets(&model)

        // 6. Part A5 & A6: Iterative SWMM 5.2 simulation & guarded Manning diameter selection
        //    NEVER upsize adverse, flat, or infeasible reaches; NEVER upsize for low velocity (< 0.50 m/s).
        var sim = engine.run(model: model)
        var usedIterations = 0
        let maxVelLimit = criteria.maxSewerVelocityMS * lenScale

        if sim.succeeded {
            for iter in 1...max(1, maxIterations) {
                usedIterations = iter
                var changed = false

                for i in model.conduits.indices {
                    let cid = model.conduits[i].id
                    // Part A5 guard: never upsize infeasible reaches
                    if infeasibleIDSet.contains(cid) { continue }

                    let z1 = (Self.swmmInvert(of: model.conduits[i].fromNode, in: model) ?? 0) + model.conduits[i].inOffset
                    let z2 = (Self.swmmInvert(of: model.conduits[i].toNode, in: model) ?? 0) + model.conduits[i].outOffset
                    let signedSlope = (z1 - z2) / max(1.0, model.conduits[i].length)
                    // Part A5 guard: never upsize adverse or flat reaches (slope <= 0)
                    if signedSlope <= 1e-5 { continue }

                    var peakCap = 0.0
                    var peakVel = 0.0
                    var peakFlow = 0.0
                    for p in 0..<sim.periodCount {
                        if let cap = sim.linkValue(id: cid, parameter: .capacity, period: p) { peakCap = max(peakCap, cap) }
                        if let v = sim.linkValue(id: cid, parameter: .velocity, period: p) { peakVel = max(peakVel, abs(v)) }
                        if let q = sim.linkValue(id: cid, parameter: .flow, period: p) { peakFlow = max(peakFlow, abs(q)) }
                    }

                    if peakCap > criteria.maxSewerFullness || peakVel > maxVelLimit {
                        let curD = model.conduits[i].geom1
                        let qM3s: Double = {
                            switch model.options.flowUnits {
                            case .lps: return peakFlow / 1000.0
                            case .cms: return peakFlow
                            case .mld: return peakFlow / 86.4
                            case .cfs: return peakFlow * 0.0283168
                            case .gpm: return peakFlow * 0.0000630902
                            case .mgd: return peakFlow * 0.0438126
                            }
                        }()
                        let n = max(0.009, model.conduits[i].roughness)
                        let reqDMeters = qM3s > 1e-5 ? pow((qM3s * 1.35 * n) / (0.3117 * sqrt(signedSlope)), 3.0 / 8.0) : 0
                        let desiredD = max(curD * 1.15, reqDMeters * lenScale)

                        if let nextD = stdDiamsM.first(where: { $0 >= desiredD - 1e-4 && $0 > curD + 1e-4 }) ?? stdDiamsM.first(where: { $0 > curD + 1e-4 }) {
                            let ruleReason = peakCap > criteria.maxSewerFullness
                                ? String(format: "d/D %.2f > %.2f", peakCap, criteria.maxSewerFullness)
                                : String(format: "V %.2f > %.2f %@", peakVel, maxVelLimit, isSI ? "m/s" : "ft/s")
                            model.conduits[i].geom1 = nextD
                            model.conduits[i].roughness = criteria.sewerManningN(forDiameterMeters: nextD / lenScale)
                            if firstFullnessBefore[cid] == nil { firstFullnessBefore[cid] = peakCap }
                            upsizeRuleByConduit[cid] = ruleReason
                            changed = true
                        }
                    }
                }

                if !changed { break }
                dropManholesAdded = applyDropOffsets(&model)
                let nextSim = engine.run(model: model)
                if nextSim.succeeded {
                    sim = nextSim
                } else {
                    break
                }
            }
        }

        // 7. Cost-Optimized Sizing Pass for SWMM: downsize over-sized conduits by highest pipe savings
        let preOptCost = costCatalog.estimateSWMMCost(model: model).totalCostUSD
        if optimizeCost && sim.succeeded {
            let lenToM = isSI ? 1.0 : 0.3048
            var candidates: [(idx: Int, prevD: Double, saving: Double, peakCap: Double)] = []
            for i in model.conduits.indices {
                let c = model.conduits[i]
                if c.id.hasPrefix("L-") || infeasibleIDSet.contains(c.id) { continue }
                guard let prevD = stdDiamsM.last(where: { $0 < c.geom1 - 1e-4 && $0 >= minMainM - 1e-4 }) else { continue }
                var peakCap = 0.0
                for p in 0..<sim.periodCount {
                    if let cap = sim.linkValue(id: c.id, parameter: .capacity, period: p) { peakCap = max(peakCap, cap) }
                }
                if peakCap > criteria.maxSewerFullness * 0.65 { continue }
                let curMM = (c.geom1 / lenScale) * 1000.0
                let prevMM = (prevD / lenScale) * 1000.0
                let saving = (costCatalog.sewerPipeUSDPerMeter(diameterMM: curMM) - costCatalog.sewerPipeUSDPerMeter(diameterMM: prevMM)) * c.length * lenToM
                if saving > 100.0 {
                    candidates.append((i, prevD, saving, peakCap))
                }
            }

            for cand in candidates.sorted(by: { $0.saving > $1.saving }).prefix(12) {
                let cid = model.conduits[cand.idx].id
                var trial = model
                trial.conduits[cand.idx].geom1 = cand.prevD
                trial.conduits[cand.idx].roughness = criteria.sewerManningN(forDiameterMeters: cand.prevD / lenScale)
                _ = applyDropOffsets(&trial)
                let tSim = engine.run(model: trial)
                guard tSim.succeeded else { continue }
                let (tCap, tVel) = Self.swmmPeakMetrics(sim: tSim)
                if tCap <= criteria.maxSewerFullness && tVel <= maxVelLimit {
                    model = trial
                    sim = tSim
                    if firstFullnessBefore[cid] == nil { firstFullnessBefore[cid] = cand.peakCap }
                    downsizeRuleByConduit[cid] = String(format: "Cost optimization (d/D %.2f <= %.2f)", cand.peakCap, criteria.maxSewerFullness * 0.65)
                }
            }
        }

        // Safety rollback: never turn a runnable SWMM model into an un-runnable one
        var rolledBack = false
        if !sim.succeeded {
            let origSim = engine.run(model: sanitizedInput)
            if origSim.succeeded {
                model = sanitizedInput
                sim = origSim
                rolledBack = true
                conduitsDownsized = 0; invertsGraded = 0; dropManholesAdded = 0; manholesInserted = 0; adverseReversed = 0
                upsizeLog = []; downsizeLog = []; infeasibleReaches = []; groundFitDeviations = []
            }
        }

        // T4: Reconcile upsizeLog and downsizeLog strictly from the FINAL model and FINAL simulation results.
        // Guarantees logged diameters, slopes, peak flows, and d/D match the exported INP, CSV, and BOQ.
        if !rolledBack {
            var finalInvMap: [String: Double] = [:]
            for j in model.junctions { finalInvMap[j.id] = j.invertElev }
            for o in model.outfalls { finalInvMap[o.id] = o.invertElev }
            for s in model.storages { finalInvMap[s.id] = s.invertElev }

            for c in model.conduits {
                let origD = initialDiameters[c.id] ?? c.geom1
                let finalD = c.geom1
                guard abs(finalD - origD) > 1e-4 else { continue }

                let z1 = (finalInvMap[c.fromNode] ?? 0) + c.inOffset
                let z2 = (finalInvMap[c.toNode] ?? 0) + c.outOffset
                let finalSlope = c.length > 0 ? (z1 - z2) / c.length : 0.0

                var finalPeakQ = 0.0
                var finalPeakCap = 0.0
                if sim.succeeded {
                    for p in 0..<sim.periodCount {
                        if let q = sim.linkValue(id: c.id, parameter: .flow, period: p) { finalPeakQ = max(finalPeakQ, abs(q)) }
                        if let cap = sim.linkValue(id: c.id, parameter: .capacity, period: p) { finalPeakCap = max(finalPeakCap, cap) }
                    }
                }
                let beforeCap = firstFullnessBefore[c.id] ?? finalPeakCap

                if finalD > origD + 1e-4 {
                    upsizeLog.append(SWMMUpsizeLogEntry(
                        conduitID: c.id,
                        oldDiameter: origD,
                        newDiameter: finalD,
                        flow: finalPeakQ,
                        slope: finalSlope,
                        fullnessBefore: beforeCap,
                        fullnessAfter: finalPeakCap,
                        rule: upsizeRuleByConduit[c.id] ?? "Hydraulic sizing",
                        action: "Upsized"
                    ))
                } else if finalD < origD - 1e-4 {
                    downsizeLog.append(SWMMUpsizeLogEntry(
                        conduitID: c.id,
                        oldDiameter: origD,
                        newDiameter: finalD,
                        flow: finalPeakQ,
                        slope: finalSlope,
                        fullnessBefore: beforeCap,
                        fullnessAfter: finalPeakCap,
                        rule: downsizeRuleByConduit[c.id] ?? "Cost optimization downsize",
                        action: "Downsized"
                    ))
                }
            }
        }

        // T3: Compute raw-terrain climbing conduits, climbing paths, and basin nodes on final oriented model
        let rawTerrainInfo = NetworkReviewer.analyzeRawTerrainOrientation(model: model)

        let finalCostEstimate = costCatalog.estimateSWMMCost(model: model)
        let finalCost = finalCostEstimate.totalCostUSD
        let costSaved = max(0.0, preOptCost - finalCost)
        let (maxCap, maxV) = sim.succeeded ? Self.swmmPeakMetrics(sim: sim) : (0, 0)
        let conduitsUpsized = upsizeLog.count
        conduitsDownsized = downsizeLog.count
        let depthCapHits = infeasibleReaches.count

        var extras: [String] = []
        if manholesInserted > 0 { extras.append("\(manholesInserted) MH inserted") }
        if dropManholesAdded > 0 { extras.append("\(dropManholesAdded) drop MH") }
        if !infeasibleReaches.isEmpty {
            let totalInfLen = infeasibleReaches.reduce(0.0) { $0 + $1.length }
            extras.append(String(format: "%d infeasible reach(es) (%.0f %@, cap %.0f m)", infeasibleReaches.count, totalInfLen, isSI ? "m" : "ft", criteria.maxManholeDepthM))
        }
        let extraStr = extras.isEmpty ? "" : ", " + extras.joined(separator: ", ")

        let summary = String(
            format: "%@ Sewer Auto-Design: %d upsized, %d downsized, %d inverts graded%@ • max d/D: %.2f, Vmax: %.2f %@ • Est. $%.0fk",
            criteria.standard.shortName, conduitsUpsized, conduitsDownsized, invertsGraded, extraStr, maxCap, maxV, isSI ? "m/s" : "ft/s", finalCost / 1000.0
        )

        if !rolledBack {
            model.elevationMetadata.derivedDataStatus = .recomputed
            model.elevationMetadata.derivedDataTimestamp = ElevationTimestamp.nowISO8601()
        }

        return SWMMAutoDesignResult(
            standard: criteria.standard,
            model: model,
            results: sim,
            iterations: usedIterations,
            conduitsUpsized: conduitsUpsized,
            conduitsDownsized: conduitsDownsized,
            invertsGraded: invertsGraded,
            dropManholesAdded: dropManholesAdded,
            manholesInserted: manholesInserted,
            depthCapHits: depthCapHits,
            adverseReversed: adverseReversed,
            maxFullness: maxCap,
            maxVelocity: maxV,
            estimatedCostUSD: finalCost,
            costSavedUSD: costSaved,
            costEstimate: finalCostEstimate,
            infeasibleReaches: infeasibleReaches,
            upsizeLog: upsizeLog,
            downsizeLog: downsizeLog,
            groundFitDeviations: groundFitDeviations,
            maxSilentGroundFitDeviation: criteria.maxSilentGroundFitDeviation,
            rawGroundClimbingConduitIDs: rawTerrainInfo.climbingConduitIDs,
            rawGroundClimbingLengthMeters: rawTerrainInfo.climbingLengthMeters,
            rawGroundClimbPaths: rawTerrainInfo.climbPaths,
            rawTerrainBasins: rawTerrainInfo.basins,
            summary: summary
        )
    }

    // MARK: - Helpers

    /// Collapses legacy degree-2 dummy DM-* stair-step nodes back into clean conduits and strips orphan DM-* nodes.
    private static func collapseLegacyDMChains(_ m: inout SWMMModel) {
        var changed = true
        var guardPasses = 0
        while changed && guardPasses < 100 {
            changed = false
            guardPasses += 1
            let dmNodes = m.junctions.filter { $0.id.hasPrefix("DM-") && abs($0.baseInflow) < 1e-6 }
            for dm in dmNodes {
                let incident = m.conduits.enumerated().filter { $0.element.fromNode == dm.id || $0.element.toNode == dm.id }
                let hasOtherLinks = m.pumps.contains { $0.fromNode == dm.id || $0.toNode == dm.id }
                    || m.orifices.contains { $0.fromNode == dm.id || $0.toNode == dm.id }
                    || m.weirs.contains { $0.fromNode == dm.id || $0.toNode == dm.id }
                if incident.isEmpty && !hasOtherLinks {
                    m.junctions.removeAll { $0.id == dm.id }
                    changed = true
                    break
                }
                guard incident.count == 2, !hasOtherLinks else { continue }

                let i1 = incident[0].offset, c1 = incident[0].element
                let i2 = incident[1].offset, c2 = incident[1].element
                let other1 = c1.fromNode == dm.id ? c1.toNode : c1.fromNode
                let other2 = c2.fromNode == dm.id ? c2.toNode : c2.fromNode
                guard other1 != other2 else { continue }

                // Merge c1 and c2 into a single conduit preserving length & geometry
                let (first, second): (SWMMConduit, SWMMConduit) = (c1.toNode == dm.id && c2.fromNode == dm.id) ? (c1, c2) : (c2, c1)
                let v1 = first.toNode == dm.id ? first.vertices : first.vertices.reversed()
                let v2 = second.fromNode == dm.id ? second.vertices : second.vertices.reversed()
                var merged = first
                merged.fromNode = first.toNode == dm.id ? first.fromNode : first.toNode
                merged.toNode = second.fromNode == dm.id ? second.toNode : second.fromNode
                merged.length = ((first.length + second.length) * 10.0).rounded() / 10.0
                merged.vertices = v1 + [Point2D(x: dm.x, y: dm.y)] + v2
                merged.inOffset = 0
                merged.outOffset = 0

                let hiIdx = max(i1, i2)
                let loIdx = min(i1, i2)
                m.conduits.remove(at: hiIdx)
                m.conduits.remove(at: loIdx)
                m.conduits.append(merged)
                m.junctions.removeAll { $0.id == dm.id }
                changed = true
                break
            }
        }
    }

    /// Splits a polyline into `count` equal-arc-length sub-polylines.
    private static func splitPolyline(_ pts: [Point2D], into count: Int) -> [[Point2D]] {
        guard pts.count >= 2, count >= 2 else { return [pts] }
        var cumLen: [Double] = [0.0]
        for i in 1..<pts.count {
            cumLen.append(cumLen[i - 1] + hypot(pts[i].x - pts[i - 1].x, pts[i].y - pts[i - 1].y))
        }
        let total = cumLen.last ?? 0
        guard total > 1e-6 else {
            return Array(repeating: [pts.first!, pts.last!], count: count)
        }

        func pointAt(dist target: Double) -> Point2D {
            if target <= 0 { return pts.first! }
            if target >= total { return pts.last! }
            for i in 1..<cumLen.count {
                if cumLen[i] >= target {
                    let segLen = max(1e-9, cumLen[i] - cumLen[i - 1])
                    let t = (target - cumLen[i - 1]) / segLen
                    return Point2D(
                        x: pts[i - 1].x + t * (pts[i].x - pts[i - 1].x),
                        y: pts[i - 1].y + t * (pts[i].y - pts[i - 1].y)
                    )
                }
            }
            return pts.last!
        }

        var result: [[Point2D]] = []
        let step = total / Double(count)
        for s in 0..<count {
            let dStart = Double(s) * step
            let dEnd = s == count - 1 ? total : Double(s + 1) * step
            var sub: [Point2D] = [pointAt(dist: dStart)]
            for i in 1..<(pts.count - 1) {
                if cumLen[i] > dStart + 1e-6 && cumLen[i] < dEnd - 1e-6 {
                    sub.append(pts[i])
                }
            }
            sub.append(pointAt(dist: dEnd))
            result.append(sub)
        }
        return result
    }

    /// Removes duplicate node/link IDs and self-loop conduits so SWMM never hits ERROR 207 or self-loop traps.
    private static func sanitizeSWMMTopology(_ input: SWMMModel) -> SWMMModel {
        var m = input
        var seenNodes = Set<String>()
        m.junctions = m.junctions.filter { seenNodes.insert($0.id).inserted }
        m.outfalls = m.outfalls.filter { seenNodes.insert($0.id).inserted }
        m.storages = m.storages.filter { seenNodes.insert($0.id).inserted }

        var seenLinks = Set<String>()
        m.conduits = m.conduits.filter { c in
            c.fromNode != c.toNode && seenNodes.contains(c.fromNode) && seenNodes.contains(c.toNode) && seenLinks.insert(c.id).inserted
        }
        m.pumps = m.pumps.filter { p in
            p.fromNode != p.toNode && seenNodes.contains(p.fromNode) && seenNodes.contains(p.toNode) && seenLinks.insert(p.id).inserted
        }
        m.orifices = m.orifices.filter { o in
            o.fromNode != o.toNode && seenNodes.contains(o.fromNode) && seenNodes.contains(o.toNode) && seenLinks.insert(o.id).inserted
        }
        m.weirs = m.weirs.filter { w in
            w.fromNode != w.toNode && seenNodes.contains(w.fromNode) && seenNodes.contains(w.toNode) && seenLinks.insert(w.id).inserted
        }
        return m
    }

    private static func swmmInvert(of nodeID: String, in model: SWMMModel) -> Double? {
        if let j = model.junctions.first(where: { $0.id == nodeID }) { return j.invertElev }
        if let o = model.outfalls.first(where: { $0.id == nodeID }) { return o.invertElev }
        if let s = model.storages.first(where: { $0.id == nodeID }) { return s.invertElev }
        return nil
    }

    private static func swmmPeakMetrics(sim: SWMMSimulationResults) -> (maxCap: Double, maxVel: Double) {
        var maxCap = 0.0
        var maxV = 0.0
        for cid in sim.linkIDs {
            for p in 0..<sim.periodCount {
                if let c = sim.linkValue(id: cid, parameter: .capacity, period: p) { maxCap = max(maxCap, c) }
                if let v = sim.linkValue(id: cid, parameter: .velocity, period: p) { maxV = max(maxV, abs(v)) }
            }
        }
        return (maxCap, maxV)
    }

    private static func epanetPressureRange(model: NetworkModel, sim: SimulationResults) -> (min: Double, max: Double) {
        var lo = Double.infinity
        var hi = -Double.infinity
        for j in model.junctions {
            for p in 0..<sim.periodCount {
                if let val = sim.nodeValue(id: j.id, parameter: .pressure, period: p, model: model), val.isFinite {
                    lo = min(lo, val)
                    hi = max(hi, val)
                }
            }
        }
        return (lo.isFinite ? lo : 0, hi.isFinite ? hi : 0)
    }

    private static func epanetMaxVelocity(model: NetworkModel, sim: SimulationResults) -> Double {
        var hi = 0.0
        for pipe in model.pipes {
            for p in 0..<sim.periodCount {
                if let v = sim.linkValue(id: pipe.id, parameter: .velocity, period: p, model: model), v.isFinite {
                    hi = max(hi, abs(v))
                }
            }
        }
        return hi
    }

    private static func epanetMaxUnitHeadloss(model: NetworkModel, sim: SimulationResults) -> Double {
        var hi = 0.0
        for pipe in model.pipes {
            for p in 0..<sim.periodCount {
                if let hl = sim.linkValue(id: pipe.id, parameter: .unitHeadloss, period: p, model: model), hl.isFinite {
                    hi = max(hi, abs(hl))
                }
            }
        }
        return hi
    }
}
