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

public struct EPANETAutoDesignResult: Sendable {
    public let standard: DesignStandard
    public let model: NetworkModel
    public let results: SimulationResults
    public let iterations: Int
    public let pipesUpsized: Int
    public let pipesDownsized: Int
    public let prvsAdded: Int
    public let reservoirHeadAdjusted: Bool
    public let minPressure: Double
    public let maxPressure: Double
    public let maxVelocity: Double
    public let summary: String
}

public struct SWMMAutoDesignResult: Sendable {
    public let standard: DesignStandard
    public let model: SWMMModel
    public let results: SWMMSimulationResults
    public let iterations: Int
    public let conduitsUpsized: Int
    public let invertsGraded: Int
    public let dropManholesAdded: Int
    public let adverseReversed: Int
    public let maxFullness: Double
    public let maxVelocity: Double
    public let summary: String
}

/// Automated multi-standard hydraulic design & sizing engine for EPANET 2.3 and SWMM 5.2.
public struct NetworkAutoDesigner: Sendable {
    public init() {}

    // MARK: - EPANET 2.3 Auto-Design (Pressurized Water Supply)

    public func autoDesignEPANET(
        model inputModel: NetworkModel,
        standard: DesignStandard = .ilbank,
        maxIterations: Int = 6
    ) -> EPANETAutoDesignResult {
        autoDesignEPANET(model: inputModel, criteria: standard.criteria, maxIterations: maxIterations)
    }

    public func autoDesignEPANET(
        model inputModel: NetworkModel,
        criteria: HydraulicDesignCriteria,
        maxIterations: Int = 6
    ) -> EPANETAutoDesignResult {
        var model = inputModel
        let engine = EpanetEngine()
        let isSI = model.hydraulics.flowUnits.isSI
        let lenScale = isSI ? 1.0 : 3.280839895
        let velScale = isSI ? 1.0 : 3.280839895
        let diamScale = isSI ? 1.0 : (1.0 / 25.4) // mm -> inches

        let stdDiams = criteria.waterStandardDiametersMM.map { $0 * diamScale }
        let minMainD = criteria.minWaterMainMM * diamScale

        var pipesUpsized = 0
        var pipesDownsized = 0
        var prvsAdded = 0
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
                        // Jump directly to continuity-required diameter when velocity is far over limit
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

        // 3. Tune auto-placed reservoir head so minimum operating pressure meets standard
        if sim.succeeded, let rIdx = model.reservoirs.firstIndex(where: { $0.id == "R-SRC" }) {
            let (minP, maxP) = Self.epanetPressureRange(model: model, sim: sim)
            let targetMin = (criteria.minOperatingPressureM + 3.0) * lenScale
            if minP < criteria.minOperatingPressureM * lenScale {
                let delta = targetMin - minP
                var candidate = model
                candidate.reservoirs[rIdx].totalHead = ((candidate.reservoirs[rIdx].totalHead + delta) * 100).rounded() / 100.0
                let candSim = engine.run(model: candidate)
                if candSim.succeeded {
                    model = candidate
                    sim = candSim
                    reservoirAdjusted = true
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

            // Identify all over-pressurized low-zone junctions (> maxStaticPressureM)
            let lowZone = Set(model.junctions.compactMap { j -> String? in
                guard let p = maxNodeP[j.id], p > maxPLimit else { return nil }
                return j.id
            })

            if !lowZone.isEmpty {
                // Find the cut-set of ALL pipes crossing from upper zone (!lowZone) into lowZone
                var cutPipes: [(pipeID: String, upID: String, downID: String, downP: Double)] = []
                for pipe in model.pipes {
                    if pipe.id == "P-SRC" || pipe.id.hasPrefix("L-") { continue }
                    let sInLow = lowZone.contains(pipe.startNode)
                    let eInLow = lowZone.contains(pipe.endNode)
                    if sInLow == eInLow { continue } // interior to high zone or interior to low zone
                    let upID = sInLow ? pipe.endNode : pipe.startNode
                    let downID = sInLow ? pipe.startNode : pipe.endNode
                    let downP = maxNodeP[downID] ?? 0
                    cutPipes.append((pipe.id, upID, downID, downP))
                }

                // Apply PRVs across the entire cut-set (up to 12 feeds) so looped parallel feeds can't bypass regulation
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

                    // Use two vault nodes (auxIn -> PRV -> auxOut -> tail pipe -> downID) so parallel PRVs never share a node (avoids EPANET Error 220).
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
                        model = trial
                        sim = batchSim
                        prvsAdded += addedInBatch
                    }
                }
            }
        }

        let (minP, maxP) = sim.succeeded ? Self.epanetPressureRange(model: model, sim: sim) : (0, 0)
        let maxV = sim.succeeded ? Self.epanetMaxVelocity(model: model, sim: sim) : 0
        let unitP = isSI ? "mSS" : "psi"
        let unitV = isSI ? "m/s" : "ft/s"

        let summary = String(
            format: "%@ Water Auto-Design: %d upsized, %d downsized, %d PRV(s) • P: %.1f–%.1f %@, Vmax: %.2f %@",
            criteria.standard.shortName, pipesUpsized, pipesDownsized, prvsAdded, minP, maxP, unitP, maxV, unitV
        )

        return EPANETAutoDesignResult(
            standard: criteria.standard,
            model: model,
            results: sim,
            iterations: usedIterations,
            pipesUpsized: pipesUpsized,
            pipesDownsized: pipesDownsized,
            prvsAdded: prvsAdded,
            reservoirHeadAdjusted: reservoirAdjusted,
            minPressure: minP,
            maxPressure: maxP,
            maxVelocity: maxV,
            summary: summary
        )
    }

    // MARK: - SWMM 5.2 Auto-Design (Gravity Sewer)

    public func autoDesignSWMM(
        model inputModel: SWMMModel,
        standard: DesignStandard = .ilbank,
        maxIterations: Int = 6
    ) -> SWMMAutoDesignResult {
        autoDesignSWMM(model: inputModel, criteria: standard.criteria, maxIterations: maxIterations)
    }

    public func autoDesignSWMM(
        model inputModel: SWMMModel,
        criteria: HydraulicDesignCriteria,
        maxIterations: Int = 6
    ) -> SWMMAutoDesignResult {
        var model = inputModel
        let engine = SWMMEngine()
        let isSI = model.options.flowUnits.isSI
        let lenScale = isSI ? 1.0 : 3.280839895

        // Enforce Dynamic Wave with stable step for looped street grids
        model.options.routingModel = .dynwave
        model.options.routingStep = "00:00:15"
        model.options.minSlope = 0.0

        let stdDiamsM = criteria.sewerStandardDiametersMM.map { ($0 / 1000.0) * lenScale }
        let minMainM = (criteria.minSewerMainMM / 1000.0) * lenScale

        var conduitsUpsized = 0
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

        // 2. Build acyclic gravity drainage potential toward outfalls (combines elevation + hop distance)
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

        // Prioritize hop distance from Outfall FIRST so every manhole is mathematically guaranteed a sink-free path to OF-1.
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

        // Orient every conduit strictly downhill in the DAG (eliminates all adverse slopes & cycles)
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

        // 4. Cascading Drop Manholes (Şütlü Baca) on steep hillsides:
        //    First insert intermediate drop manholes on extreme cliffs (> 4 m excess drop), then apply outOffset drops.
        var cascadeConduits: [SWMMConduit] = []
        var dmCount = 0
        for c in model.conduits {
            guard let z1 = Self.swmmInvert(of: c.fromNode, in: model),
                  let z2 = Self.swmmInvert(of: c.toNode, in: model),
                  let p1 = model.nodeCoordinate(c.fromNode),
                  let p2 = model.nodeCoordinate(c.toNode),
                  c.length > 10.0 * lenScale else {
                cascadeConduits.append(c)
                continue
            }
            let (_, maxS) = criteria.sewerSlopeLimits(diameterMeters: c.geom1 / lenScale)
            let slopeCap = min(maxS, 0.05) // keep steep hillside pipes <= 5% so velocity stays <= 3.0 m/s
            let rawDrop = z1 - z2
            let maxAllowedDrop = c.length * slopeCap
            let excessDrop = rawDrop - maxAllowedDrop
            let maxDropPerManhole = 3.5 * lenScale

            if excessDrop > maxDropPerManhole && !outfallSet.contains(c.toNode) {
                let stages = min(5, max(1, Int(ceil(excessDrop / maxDropPerManhole)) - 1))
                let segCount = stages + 1
                let segLen = max(5.0 * lenScale, c.length / Double(segCount))
                let dropStep = rawDrop / Double(segCount)
                var prevNode = c.fromNode
                for s in 1...segCount {
                    let nextNode: String
                    if s < segCount {
                        dmCount += 1
                        let dmID = "DM-\(dmCount)"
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
                    seg.id = s == 1 ? c.id : "\(c.id)-\(s)"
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

        // 5. Iterative SWMM 5.2 simulation & direct Manning jump-sizing (d/D <= maxSewerFullness, V <= maxSewerVelocityMS)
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
                        // Estimate Manning required diameter for d/D <= target fullness (~0.70 -> ~0.82 * Qfull)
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

        var maxCap = 0.0
        var maxV = 0.0
        if sim.succeeded {
            for cid in sim.linkIDs {
                for p in 0..<sim.periodCount {
                    if let c = sim.linkValue(id: cid, parameter: .capacity, period: p) { maxCap = max(maxCap, c) }
                    if let v = sim.linkValue(id: cid, parameter: .velocity, period: p) { maxV = max(maxV, abs(v)) }
                }
            }
        }

        let summary = String(
            format: "%@ Sewer Auto-Design: %d upsized, %d inverts graded, %d drop manhole(s), %d reversed • max d/D: %.2f, Vmax: %.2f %@",
            criteria.standard.shortName, conduitsUpsized, invertsGraded, dropManholesAdded, adverseReversed, maxCap, maxV, isSI ? "m/s" : "ft/s"
        )

        return SWMMAutoDesignResult(
            standard: criteria.standard,
            model: model,
            results: sim,
            iterations: usedIterations,
            conduitsUpsized: conduitsUpsized,
            invertsGraded: invertsGraded,
            dropManholesAdded: dropManholesAdded,
            adverseReversed: adverseReversed,
            maxFullness: maxCap,
            maxVelocity: maxV,
            summary: summary
        )
    }

    // MARK: - Helpers

    private static func swmmInvert(of nodeID: String, in model: SWMMModel) -> Double? {
        if let j = model.junctions.first(where: { $0.id == nodeID }) { return j.invertElev }
        if let o = model.outfalls.first(where: { $0.id == nodeID }) { return o.invertElev }
        if let s = model.storages.first(where: { $0.id == nodeID }) { return s.invertElev }
        return nil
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
}
