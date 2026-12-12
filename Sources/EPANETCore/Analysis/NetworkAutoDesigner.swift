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
        minCoverDepthM: Double = 1.50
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

    /// Sewer Manning's n by diameter (HDPE SN8 / PVC <= Ø500, Concrete >= Ø600).
    public func sewerManningN(forDiameterMeters d: Double) -> Double {
        (d * 1000.0) <= 550.0 ? 0.011 : 0.013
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
    public let summary: String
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
    public let adverseReversed: Int
    public let maxFullness: Double
    public let maxVelocity: Double
    public let estimatedCostUSD: Double
    public let costSavedUSD: Double
    public let summary: String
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
        var model = inputModel
        let engine = EpanetEngine()
        let costCatalog = PipeUnitCostCatalog()
        let isSI = model.hydraulics.flowUnits.isSI
        let lenScale = isSI ? 1.0 : 3.280839895
        let velScale = isSI ? 1.0 : 3.280839895
        let diamScale = isSI ? 1.0 : (1.0 / 25.4) // mm -> inches

        let stdDiams = criteria.waterStandardDiametersMM.map { $0 * diamScale }
        let minMainD = criteria.minWaterMainMM * diamScale

        var pipesUpsized = 0
        var pipesDownsized = 0
        var prvsAdded = 0
        var boostersAdded = 0
        var tanksAdded = 0
        var reservoirAdjusted = false

        // 1. Baseline: snap street mains to standard diameters (>= minMain) and assign materials
        for i in model.pipes.indices {
            let isLateral = model.pipes[i].description.lowercased().contains("lateral") || model.pipes[i].id.hasPrefix("L-")
            if !isLateral {
                let target = max(minMainD, model.pipes[i].diameter)
                let snapped = stdDiams.first(where: { $0 >= target - 1e-6 }) ?? stdDiams.last!
                if snapped > model.pipes[i].diameter + 1e-3 { pipesUpsized += 1 }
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
                            pipesUpsized += 1
                            changed = true
                        }
                    } else if iter <= 2 && !isLateral && pid != "P-SRC" && peakV < minDownsizeVel && curD > minMainD + 1e-3 {
                        if let prevD = stdDiams.last(where: { $0 < curD - 1e-3 && $0 >= minMainD - 1e-6 }) {
                            model.pipes[i].diameter = prevD
                            if model.hydraulics.headlossFormula == .hw {
                                model.pipes[i].roughness = criteria.waterMaterial(forDiameterMM: prevD / diamScale).roughnessHW
                            }
                            pipesDownsized += 1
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

        // 3. Tune auto-placed reservoir head (ONLY if doing so won't blow past maxStaticPressureM on the main zone;
        //    otherwise let Step 3b insert a Hilltop Booster Pump!)
        if sim.succeeded, let rIdx = model.reservoirs.firstIndex(where: { $0.id == "R-SRC" }) {
            let (minP, maxP) = Self.epanetPressureRange(model: model, sim: sim)
            let targetMin = (criteria.minOperatingPressureM + 3.0) * lenScale
            if minP < criteria.minOperatingPressureM * lenScale {
                let delta = targetMin - minP
                // Only raise R-SRC if the resulting max pressure stays <= maxStaticPressureM (otherwise let Step 3b place a Booster Pump)
                if maxP + delta <= criteria.maxStaticPressureM * lenScale {
                    var candidate = model
                    candidate.reservoirs[rIdx].totalHead = ((candidate.reservoirs[rIdx].totalHead + delta) * 100).rounded() / 100.0
                    let candSim = engine.run(model: candidate)
                    if candSim.succeeded {
                        model = candidate
                        sim = candSim
                        reservoirAdjusted = true
                    }
                }
            } else if maxP > criteria.maxStaticPressureM * lenScale && minP > targetMin + 2.0 * lenScale {
                let trim = min(minP - targetMin, maxP - criteria.maxStaticPressureM * lenScale)
                if trim > 2.0 * lenScale {
                    var candidate = model
                    candidate.reservoirs[rIdx].totalHead = ((candidate.reservoirs[rIdx].totalHead - trim) * 100).rounded() / 100.0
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
            let minPLimit = criteria.minOperatingPressureM * lenScale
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
                    let targetBoost = max(12.0 * lenScale, min(65.0 * lenScale, (criteria.minOperatingPressureM + 10.0) * lenScale - worstHighP))
                    let activeCuts = Array(boostCuts.sorted(by: { $0.deficit > $1.deficit }).prefix(4))
                    let qPerPump = max(5.0, (zoneDemand * 1.15) / Double(activeCuts.count))

                    var addedPumps = 0
                    for cut in activeCuts {
                        guard let pIdx = trial.pipes.firstIndex(where: { $0.id == cut.pipeID }) else { continue }
                        let pipe = trial.pipes[pIdx]
                        guard let p1 = trial.nodeCoordinate(cut.lowSideID),
                              let p2 = trial.nodeCoordinate(cut.highSideID) else { continue }
                        let eLow = trial.junctions.first(where: { $0.id == cut.lowSideID })?.elevation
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

                        trial.junctions.append(Junction(id: inID, x: (ptIn.x * 100).rounded() / 100.0, y: (ptIn.y * 100).rounded() / 100.0, description: "Booster pump suction", elevation: vaultElev, baseDemand: 0))
                        trial.junctions.append(Junction(id: outID, x: (ptOut.x * 100).rounded() / 100.0, y: (ptOut.y * 100).rounded() / 100.0, description: "Booster pump discharge", elevation: vaultElev, baseDemand: 0))
                        trial.curves.append(DataCurve(
                            id: crvID,
                            curveType: .pump,
                            comment: "Auto-sized \(criteria.standard.shortName) booster curve",
                            points: [
                                Point2D(x: 0.0, y: ((targetBoost * 1.33) * 10).rounded() / 10.0),
                                Point2D(x: (qPerPump * 10).rounded() / 10.0, y: (targetBoost * 10).rounded() / 10.0),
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
                        addedPumps += 1
                    }

                    if addedPumps > 0 {
                        let boostSim = engine.run(model: trial)
                        if boostSim.succeeded {
                            let (oldMinP, _) = Self.epanetPressureRange(model: model, sim: sim)
                            let (newMinP, _) = Self.epanetPressureRange(model: trial, sim: boostSim)
                            if newMinP > oldMinP + 2.0 * lenScale {
                                model = trial
                                sim = boostSim
                                boostersAdded += addedPumps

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
                                        description: "Elevated tank riser",
                                        length: 20.0 * lenScale,
                                        diameter: max(minMainD, 200.0 * diamScale),
                                        roughness: criteria.waterMaterial(forDiameterMM: 200.0).roughnessHW
                                    ))
                                    let tankSim = engine.run(model: tankTrial)
                                    if tankSim.succeeded {
                                        let (tMinP, _) = Self.epanetPressureRange(model: tankTrial, sim: tankSim)
                                        if tMinP >= criteria.minOperatingPressureM * lenScale - 1.0 {
                                            model = tankTrial
                                            sim = tankSim
                                            tanksAdded += 1
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // 4. Pressure-Zone Cut-Set PRV Placement (handles both branched AND looped valley feeds!)
        if sim.succeeded {
            let maxPLimit = criteria.maxStaticPressureM * lenScale
            let prvSetting = criteria.targetPRVSettingM * lenScale
            let elevMap = Dictionary(model.junctions.map { ($0.id, $0.elevation) }, uniquingKeysWith: { a, _ in a })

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
                    // CRITICAL: Only place a PRV if water actually flows FROM !lowZone INTO lowZone (never block uphill supply!).
                    let hUp = sim.nodeValue(id: upID, parameter: .head, period: 0, model: model) ?? 0
                    let hDown = sim.nodeValue(id: downID, parameter: .head, period: 0, model: model) ?? 0
                    if hUp <= hDown + 1e-3 { continue }
                    let downP = maxNodeP[downID] ?? 0
                    cutPipes.append((pipe.id, upID, downID, downP))
                }

                var trial = model
                var addedInBatch = 0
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
                    let headUp = sim.nodeValue(id: cut.upID, parameter: .head, period: 0, model: model) ?? (eUp + 30.0 * lenScale)
                    let safeUpstreamHeadGap = (criteria.maxStaticPressureM - 7.0) * lenScale
                    let targetAuxElev = max(eDown + 1.0 * lenScale, min(eUp, headUp - safeUpstreamHeadGap))
                    let elevSpan = max(1.0, abs(eUp - eDown))
                    let frac = max(0.20, min(0.75, abs(eUp - targetAuxElev) / elevSpan))
                    let auxInPt = Point2D(x: p1.x + frac * (p2.x - p1.x), y: p1.y + frac * (p2.y - p1.y))
                    let auxOutFrac = min(0.88, frac + 0.08)
                    let auxOutPt = Point2D(x: p1.x + auxOutFrac * (p2.x - p1.x), y: p1.y + auxOutFrac * (p2.y - p1.y))

                    trial.junctions.append(Junction(
                        id: auxInID,
                        x: (auxInPt.x * 100).rounded() / 100.0,
                        y: (auxInPt.y * 100).rounded() / 100.0,
                        description: "PRV vault inlet",
                        elevation: (targetAuxElev * 100).rounded() / 100.0,
                        baseDemand: 0
                    ))
                    let auxOutID = uniqueNodeID("J-PRV-OUT-")
                    let desiredDownHGL = eDown + prvSetting
                    let auxOutElev = min(targetAuxElev, max(eDown, desiredDownHGL - 10.0 * lenScale))
                    let localPRVSetting = max(10.0 * lenScale, desiredDownHGL - auxOutElev)
                    trial.junctions.append(Junction(
                        id: auxOutID,
                        x: (auxOutPt.x * 100).rounded() / 100.0,
                        y: (auxOutPt.y * 100).rounded() / 100.0,
                        description: "PRV vault outlet",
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
                    addedInBatch += 1
                }

                if addedInBatch > 0 {
                    let batchSim = engine.run(model: trial)
                    if batchSim.succeeded {
                        let (newMinP, _) = Self.epanetPressureRange(model: trial, sim: batchSim)
                        if newMinP > 0.0 {
                            model = trial
                            sim = batchSim
                            prvsAdded += addedInBatch
                        }
                    }
                }
            }
        }

        // 5. Cost-Optimized Sizing Pass: greedily downsize over-sized pipes by highest $/step savings while preserving all hydraulic limits
        let preOptCost = costCatalog.estimateEPANETCost(model: model).totalCostUSD
        if optimizeCost && sim.succeeded {
            let (baseMinP, baseMaxP) = Self.epanetPressureRange(model: model, sim: sim)
            let minPFloor = min(baseMinP - 0.1, criteria.minOperatingPressureM * lenScale)
            let maxPCeil = max(baseMaxP + 0.1, criteria.maxStaticPressureM * lenScale)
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
                    pipesDownsized += 1
                }
            }
        }

        // Safety rollback: never turn a runnable model into an un-runnable one
        if !sim.succeeded {
            let origSim = engine.run(model: inputModel)
            if origSim.succeeded {
                model = inputModel
                sim = origSim
                pipesUpsized = 0; pipesDownsized = 0; prvsAdded = 0; boostersAdded = 0; tanksAdded = 0; reservoirAdjusted = false
            }
        }

        let finalCost = costCatalog.estimateEPANETCost(model: model).totalCostUSD
        let costSaved = max(0.0, preOptCost - finalCost)
        let (minP, maxP) = sim.succeeded ? Self.epanetPressureRange(model: model, sim: sim) : (0, 0)
        let maxV = sim.succeeded ? Self.epanetMaxVelocity(model: model, sim: sim) : 0
        let unitP = isSI ? "mSS" : "psi"
        let unitV = isSI ? "m/s" : "ft/s"

        var extras: [String] = []
        if prvsAdded > 0 { extras.append("\(prvsAdded) PRV(s)") }
        if boostersAdded > 0 { extras.append("\(boostersAdded) booster(s)") }
        if tanksAdded > 0 { extras.append("\(tanksAdded) tank(s)") }
        let extraStr = extras.isEmpty ? "" : ", " + extras.joined(separator: ", ")

        let summary = String(
            format: "%@ Water Auto-Design: %d upsized, %d downsized%@ • P: %.1f–%.1f %@, Vmax: %.2f %@ • Est. $%.0fk",
            criteria.standard.shortName, pipesUpsized, pipesDownsized, extraStr, minP, maxP, unitP, maxV, unitV, finalCost / 1000.0
        )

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
            summary: summary
        )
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

    public func autoDesignSWMM(
        model inputModel: SWMMModel,
        criteria: HydraulicDesignCriteria,
        maxIterations: Int = 6,
        optimizeCost: Bool = true
    ) -> SWMMAutoDesignResult {
        let sanitizedInput = Self.sanitizeSWMMTopology(inputModel)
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

        var conduitsUpsized = 0
        var conduitsDownsized = 0
        var invertsGraded = 0
        var dropManholesAdded = 0
        var adverseReversed = 0

        // 1. Baseline: snap conduits to standard diameters (>= minMain) and assign HDPE/Concrete Manning's n
        for i in model.conduits.indices {
            let isLateral = model.conduits[i].id.hasPrefix("L-")
            let minD = isLateral ? (0.15 * lenScale) : minMainM
            let target = max(minD, model.conduits[i].geom1)
            let snapped = stdDiamsM.first(where: { $0 >= target - 1e-4 }) ?? stdDiamsM.last!
            if snapped > model.conduits[i].geom1 + 1e-3 { conduitsUpsized += 1 }
            model.conduits[i].geom1 = snapped
            model.conduits[i].roughness = criteria.sewerManningN(forDiameterMeters: snapped / lenScale)
            model.conduits[i].length = max(5.0 * lenScale, model.conduits[i].length)
            model.conduits[i].inOffset = 0
            model.conduits[i].outOffset = 0
        }

        // 2. Build acyclic gravity drainage potential toward outfalls (hop distance first -> sink-free DAG)
        let outfallSet = Set(model.outfalls.map(\.id))
        var adj: [String: [String]] = [:]
        for c in model.conduits {
            adj[c.fromNode, default: []].append(c.toNode)
            adj[c.toNode, default: []].append(c.fromNode)
        }
        var hopDist: [String: Int] = [:]
        var queue = Array(outfallSet)
        for o in outfallSet { hopDist[o] = 0 }
        var qi = 0
        while qi < queue.count {
            let u = queue[qi]; qi += 1
            let d = hopDist[u] ?? 0
            for v in adj[u] ?? [] where hopDist[v] == nil {
                hopDist[v] = d + 1
                queue.append(v)
            }
        }

        var rimMap: [String: Double] = [:]
        var invertMap: [String: Double] = [:]
        for j in model.junctions {
            invertMap[j.id] = j.invertElev
            rimMap[j.id] = j.invertElev + max(j.maxDepth, 2.5 * lenScale)
        }
        for o in model.outfalls {
            invertMap[o.id] = o.invertElev
            rimMap[o.id] = o.invertElev + 2.5 * lenScale
        }
        for s in model.storages {
            invertMap[s.id] = s.invertElev
            rimMap[s.id] = s.invertElev + max(s.maxDepth, 3.0 * lenScale)
        }

        func nodePotential(_ id: String) -> (isOutfall: Int, hops: Int, elev: Double, id: String) {
            (outfallSet.contains(id) ? 0 : 1, hopDist[id] ?? 9999, invertMap[id] ?? 0, id)
        }
        func isHigher(_ a: String, than b: String) -> Bool {
            let pa = nodePotential(a), pb = nodePotential(b)
            if pa.isOutfall != pb.isOutfall { return pa.isOutfall > pb.isOutfall }
            if pa.hops != pb.hops { return pa.hops > pb.hops }
            if abs(pa.elev - pb.elev) > 1e-4 { return pa.elev > pb.elev }
            return pa.id > pb.id
        }

        for i in model.conduits.indices {
            let u = model.conduits[i].fromNode
            let v = model.conduits[i].toNode
            if isHigher(v, than: u) {
                model.conduits[i].fromNode = v
                model.conduits[i].toNode = u
                model.conduits[i].vertices.reverse()
                adverseReversed += 1
            }
        }

        // 3. Topological upstream -> downstream invert grading (enforces minimum self-cleansing slope)
        let topoNodes = model.allNodeIDs.sorted { isHigher($0, than: $1) }
        var outEdges: [String: [Int]] = [:]
        for i in model.conduits.indices {
            outEdges[model.conduits[i].fromNode, default: []].append(i)
        }

        for u in topoNodes {
            guard let zU = invertMap[u] else { continue }
            for ci in outEdges[u] ?? [] {
                let c = model.conduits[ci]
                let v = c.toNode
                guard let zV = invertMap[v] else { continue }
                let (minS, _) = criteria.sewerSlopeLimits(diameterMeters: c.geom1 / lenScale)
                let reqS = (c.id == "C-OUT" || outfallSet.contains(v)) ? max(0.01, minS) : max(0.0035, minS)
                let reqDrop = max(0.05 * lenScale, c.length * reqS)
                let maxAllowedZV = ((zU - reqDrop) * 1000).rounded() / 1000.0
                if zV > maxAllowedZV {
                    invertMap[v] = maxAllowedZV
                    invertsGraded += 1
                }
            }
        }

        let minDepth = max(criteria.minCoverDepthM * lenScale, 2.5 * lenScale)
        for i in model.junctions.indices {
            let id = model.junctions[i].id
            if let z = invertMap[id] {
                model.junctions[i].invertElev = (z * 100).rounded() / 100.0
                let rim = rimMap[id] ?? (z + minDepth)
                model.junctions[i].maxDepth = max(minDepth, ((rim - z) * 100).rounded() / 100.0)
            }
        }
        for i in model.outfalls.indices {
            let id = model.outfalls[i].id
            if let z = invertMap[id] {
                model.outfalls[i].invertElev = (z * 100).rounded() / 100.0
            }
        }
        for i in model.storages.indices {
            let id = model.storages[i].id
            if let z = invertMap[id] {
                model.storages[i].invertElev = (z * 100).rounded() / 100.0
                let rim = rimMap[id] ?? (z + 3.0 * lenScale)
                model.storages[i].maxDepth = max(3.0 * lenScale, ((rim - z) * 100).rounded() / 100.0)
            }
        }

        // 4. Cascading Drop Manholes (Şütlü Baca) on steep hillsides — strictly idempotent with unique IDs
        var usedNodeIDs = Set(model.allNodeIDs)
        var usedLinkIDs = Set(model.allLinkIDs)
        func nextUniqueDMID() -> String {
            var i = 1
            while usedNodeIDs.contains("DM-\(i)") { i += 1 }
            let id = "DM-\(i)"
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

        var cascadeConduits: [SWMMConduit] = []
        var dmCount = 0
        for c in model.conduits {
            // Never re-split an already-cascaded drop manhole segment or self-loop
            guard c.fromNode != c.toNode,
                  !c.fromNode.hasPrefix("DM-"),
                  !c.toNode.hasPrefix("DM-"),
                  let z1 = Self.swmmInvert(of: c.fromNode, in: model),
                  let z2 = Self.swmmInvert(of: c.toNode, in: model),
                  let p1 = model.nodeCoordinate(c.fromNode),
                  let p2 = model.nodeCoordinate(c.toNode),
                  c.length >= 20.0 * lenScale else {
                cascadeConduits.append(c)
                continue
            }
            let (_, maxS) = criteria.sewerSlopeLimits(diameterMeters: c.geom1 / lenScale)
            let slopeCap = min(maxS, 0.05)
            let rawDrop = z1 - z2
            let maxAllowedDrop = c.length * slopeCap
            let excessDrop = rawDrop - maxAllowedDrop
            let maxDropPerManhole = 3.5 * lenScale

            if excessDrop > maxDropPerManhole && !outfallSet.contains(c.toNode) {
                let maxByLength = max(1, Int(floor(c.length / (10.0 * lenScale))) - 1)
                let stages = min(4, min(maxByLength, max(1, Int(ceil(excessDrop / maxDropPerManhole)) - 1)))
                let segCount = stages + 1
                let segLen = max(8.0 * lenScale, c.length / Double(segCount))
                let dropStep = rawDrop / Double(segCount)
                var prevNode = c.fromNode
                for s in 1...segCount {
                    let nextNode: String
                    if s < segCount {
                        dmCount += 1
                        let dmID = nextUniqueDMID()
                        let frac = Double(s) / Double(segCount)
                        let pt = Point2D(x: p1.x + frac * (p2.x - p1.x), y: p1.y + frac * (p2.y - p1.y))
                        let dmInv = ((z1 - Double(s) * dropStep) * 100).rounded() / 100.0
                        model.junctions.append(SWMMJunction(
                            id: dmID,
                            x: (pt.x * 100).rounded() / 100.0,
                            y: (pt.y * 100).rounded() / 100.0,
                            invertElev: dmInv,
                            maxDepth: max(minDepth, (dropStep + c.geom1 + 1.0 * lenScale).rounded(.up)),
                            baseInflow: 0
                        ))
                        nextNode = dmID
                    } else {
                        nextNode = c.toNode
                    }
                    var seg = c
                    seg.id = s == 1 ? c.id : nextUniqueSegmentID(base: c.id, preferredSuffix: s)
                    seg.fromNode = prevNode
                    seg.toNode = nextNode
                    seg.vertices = []
                    seg.length = (segLen * 10).rounded() / 10.0
                    cascadeConduits.append(seg)
                    prevNode = nextNode
                }
            } else {
                cascadeConduits.append(c)
            }
        }
        model.conduits = cascadeConduits

        func applyDropOffsets(_ m: inout SWMMModel) -> Int {
            var inv: [String: Double] = [:]
            var jIdxMap: [String: Int] = [:]
            for (idx, j) in m.junctions.enumerated() { inv[j.id] = j.invertElev; jIdxMap[j.id] = idx }
            for o in m.outfalls { inv[o.id] = o.invertElev }
            for s in m.storages { inv[s.id] = s.invertElev }

            var drops = dmCount
            for i in m.conduits.indices {
                let c = m.conduits[i]
                guard let z1 = inv[c.fromNode], let z2 = inv[c.toNode], c.length > 0 else { continue }
                let (_, maxS) = criteria.sewerSlopeLimits(diameterMeters: c.geom1 / lenScale)
                let slopeCap = min(maxS, 0.05)
                let rawDrop = z1 - z2
                let maxAllowedDrop = c.length * slopeCap
                if rawDrop > maxAllowedDrop + 0.05 * lenScale {
                    let neededOffset = rawDrop - maxAllowedDrop
                    if let ji = jIdxMap[c.toNode] {
                        let reqDepth = neededOffset + c.geom1 + 0.6 * lenScale
                        if m.junctions[ji].maxDepth < reqDepth {
                            m.junctions[ji].maxDepth = min(8.0 * lenScale, (reqDepth * 10).rounded(.up) / 10.0)
                        }
                        let safeMaxOffset = max(0.0, m.junctions[ji].maxDepth - c.geom1 - 0.5 * lenScale)
                        let applied = min(neededOffset, safeMaxOffset)
                        if applied > 0.05 * lenScale {
                            m.conduits[i].outOffset = (applied * 100).rounded() / 100.0
                            drops += 1
                        }
                    }
                } else {
                    m.conduits[i].outOffset = 0
                }
            }
            return drops
        }

        dropManholesAdded = applyDropOffsets(&model)

        // 5. Iterative SWMM 5.2 simulation & direct Manning jump-sizing
        var sim = engine.run(model: model)
        var usedIterations = 0
        let maxVelLimit = criteria.maxSewerVelocityMS * lenScale

        if sim.succeeded {
            for iter in 1...max(1, maxIterations) {
                usedIterations = iter
                var changed = false

                for i in model.conduits.indices {
                    let cid = model.conduits[i].id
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
                        let z1 = (Self.swmmInvert(of: model.conduits[i].fromNode, in: model) ?? 0) + model.conduits[i].inOffset
                        let z2 = (Self.swmmInvert(of: model.conduits[i].toNode, in: model) ?? 0) + model.conduits[i].outOffset
                        let effSlope = max(0.003, abs(z1 - z2) / max(1.0, model.conduits[i].length))
                        let n = max(0.009, model.conduits[i].roughness)
                        let reqDMeters = qM3s > 1e-5 ? pow((qM3s * 1.35 * n) / (0.3117 * sqrt(effSlope)), 3.0 / 8.0) : 0
                        let desiredD = max(curD * 1.15, reqDMeters * lenScale)

                        if let nextD = stdDiamsM.first(where: { $0 >= desiredD - 1e-4 && $0 > curD + 1e-4 }) ?? stdDiamsM.first(where: { $0 > curD + 1e-4 }) {
                            model.conduits[i].geom1 = nextD
                            model.conduits[i].roughness = criteria.sewerManningN(forDiameterMeters: nextD / lenScale)
                            conduitsUpsized += 1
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

        // 6. Cost-Optimized Sizing Pass for SWMM: downsize over-sized conduits by highest pipe+excavation savings
        let preOptCost = costCatalog.estimateSWMMCost(model: model).totalCostUSD
        if optimizeCost && sim.succeeded {
            let lenToM = isSI ? 1.0 : 0.3048
            var candidates: [(idx: Int, prevD: Double, saving: Double)] = []
            for i in model.conduits.indices {
                let c = model.conduits[i]
                if c.id.hasPrefix("L-") { continue }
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
                    candidates.append((i, prevD, saving))
                }
            }

            for cand in candidates.sorted(by: { $0.saving > $1.saving }).prefix(12) {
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
                    conduitsDownsized += 1
                }
            }
        }

        // Safety rollback: never turn a runnable SWMM model into an un-runnable one
        if !sim.succeeded {
            let origSim = engine.run(model: sanitizedInput)
            if origSim.succeeded {
                model = sanitizedInput
                sim = origSim
                conduitsUpsized = 0; conduitsDownsized = 0; invertsGraded = 0; dropManholesAdded = 0; adverseReversed = 0
            }
        }

        let finalCost = costCatalog.estimateSWMMCost(model: model).totalCostUSD
        let costSaved = max(0.0, preOptCost - finalCost)
        let (maxCap, maxV) = sim.succeeded ? Self.swmmPeakMetrics(sim: sim) : (0, 0)

        let summary = String(
            format: "%@ Sewer Auto-Design: %d upsized, %d downsized, %d inverts graded, %d drop manhole(s) • max d/D: %.2f, Vmax: %.2f %@ • Est. $%.0fk",
            criteria.standard.shortName, conduitsUpsized, conduitsDownsized, invertsGraded, dropManholesAdded, maxCap, maxV, isSI ? "m/s" : "ft/s", finalCost / 1000.0
        )

        return SWMMAutoDesignResult(
            standard: criteria.standard,
            model: model,
            results: sim,
            iterations: usedIterations,
            conduitsUpsized: conduitsUpsized,
            conduitsDownsized: conduitsDownsized,
            invertsGraded: invertsGraded,
            dropManholesAdded: dropManholesAdded,
            adverseReversed: adverseReversed,
            maxFullness: maxCap,
            maxVelocity: maxV,
            estimatedCostUSD: finalCost,
            costSavedUSD: costSaved,
            summary: summary
        )
    }

    // MARK: - Helpers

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
