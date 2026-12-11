import Foundation

// MARK: - Municipal Fire-Flow Compliance Models

public struct FireFlowTarget: Identifiable, Sendable {
    public let id: String
    public let nodeID: String
    public let facilityName: String
    public let category: OSMBuildingCategory?
    public let requiredFireFlow: Double

    public init(nodeID: String, facilityName: String, category: OSMBuildingCategory?, requiredFireFlow: Double) {
        self.id = "\(nodeID)|\(facilityName)"
        self.nodeID = nodeID
        self.facilityName = facilityName
        self.category = category
        self.requiredFireFlow = requiredFireFlow
    }
}

public struct FireFlowCheckResult: Identifiable, Sendable {
    public var id: String { target.id }
    public let target: FireFlowTarget
    public let baselinePressure: Double
    public let fireNodePressure: Double
    public let minSystemPressure: Double
    public let worstNodeID: String
    public let maxSystemVelocity: Double
    public let worstPipeID: String
    public let passed: Bool
    public let failureReason: String
}

public struct FireFlowReport: Sendable {
    public let period: Int
    public let flowUnits: FlowUnit
    public let minResidualPressure: Double
    public let maxVelocity: Double
    public let results: [FireFlowCheckResult]

    public var passCount: Int { results.filter(\.passed).count }
    public var failCount: Int { results.filter { !$0.passed }.count }
    public var lowestResidualPressure: Double { results.map(\.fireNodePressure).min() ?? 0 }
    public var peakVelocity: Double { results.map(\.maxSystemVelocity).max() ?? 0 }

    public func toCSV() -> String {
        let posix = Locale(identifier: "en_US_POSIX")
        let pUnit = flowUnits.isSI ? "m" : "psi"
        let vUnit = flowUnits.isSI ? "m/s" : "ft/s"
        var lines = ["Node,Facility,Category,FireFlow(\(flowUnits.rawValue)),BasePress(\(pUnit)),FirePress(\(pUnit)),MinSysPress(\(pUnit)),WorstNode,MaxVel(\(vUnit)),WorstPipe,Status,Notes"]
        for r in results {
            let cat = r.target.category?.displayName ?? "Street Hydrant"
            let cleanName = r.target.facilityName.replacingOccurrences(of: ",", with: " ")
            let cleanNote = r.failureReason.replacingOccurrences(of: ",", with: ";")
            lines.append(String(
                format: "%@,%@,%@,%.1f,%.2f,%.2f,%.2f,%@,%.2f,%@,%@,%@",
                locale: posix,
                r.target.nodeID, cleanName, cat, r.target.requiredFireFlow,
                r.baselinePressure, r.fireNodePressure, r.minSystemPressure,
                r.worstNodeID, r.maxSystemVelocity, r.worstPipeID,
                r.passed ? "PASS" : "FAIL", cleanNote
            ))
        }
        return lines.joined(separator: "\n") + "\n"
    }
}

// MARK: - Concurrent Multi-Core Fire-Flow Compliance Analyzer

public struct FireFlowAnalyzer: Sendable {
    public init() {}

    /// Builds a prioritized list of hydrant test targets from critical OSM facilities (hospitals, schools, hotels) + key street junctions.
    public func buildTargets(
        model: NetworkModel,
        crs: CRSDefinition,
        osmData: OSMExtractedData?,
        standardHydrantFlow: Double,
        criticalFacilityFlow: Double,
        includeGeneralJunctions: Bool = true,
        maxTargets: Int = 20
    ) -> [FireFlowTarget] {
        var targetsByNode: [String: FireFlowTarget] = [:]

        // 1. Map critical OSM facilities (hospitals, schools, hotels) to their nearest street junction
        if let osm = osmData, !osm.buildings.isEmpty, !model.junctions.isEmpty {
            let tf = CoordinateTransform(crs: crs)
            for b in osm.buildings where b.category.isCriticalFacility {
                let pts = b.coordinates.map { tf.fromWGS84($0) }
                guard !pts.isEmpty else { continue }
                let cx = pts.reduce(0.0) { $0 + $1.x } / Double(pts.count)
                let cy = pts.reduce(0.0) { $0 + $1.y } / Double(pts.count)
                var bestJ: Junction? = nil
                var bestD = 150.0
                for j in model.junctions {
                    let d = hypot(j.x - cx, j.y - cy)
                    if d < bestD {
                        bestD = d
                        bestJ = j
                    }
                }
                guard let j = bestJ else { continue }
                let reqFlow = b.category == .hospital ? criticalFacilityFlow : (criticalFacilityFlow * 0.75)
                let name = b.name.isEmpty ? b.category.displayName : b.name
                if let existing = targetsByNode[j.id] {
                    if reqFlow > existing.requiredFireFlow {
                        targetsByNode[j.id] = FireFlowTarget(nodeID: j.id, facilityName: name, category: b.category, requiredFireFlow: reqFlow)
                    }
                } else {
                    targetsByNode[j.id] = FireFlowTarget(nodeID: j.id, facilityName: name, category: b.category, requiredFireFlow: reqFlow)
                }
            }
        }

        var ordered = targetsByNode.values.sorted { $0.requiredFireFlow > $1.requiredFireFlow }

        // 2. Fill remaining slots with highest-demand / highest-elevation street junctions
        if includeGeneralJunctions || ordered.isEmpty {
            let candidates = model.junctions
                .filter { targetsByNode[$0.id] == nil }
                .sorted { ($0.baseDemand, $0.elevation) > ($1.baseDemand, $1.elevation) }
            for j in candidates {
                if ordered.count >= maxTargets { break }
                ordered.append(FireFlowTarget(
                    nodeID: j.id,
                    facilityName: "Street Hydrant @ \(j.id)",
                    category: nil,
                    requiredFireFlow: standardHydrantFlow
                ))
            }
        }

        return Array(ordered.prefix(maxTargets))
    }

    /// Runs concurrent EPANET 2.3 fire-flow simulations for every target junction.
    public func runComplianceCheck(
        model: NetworkModel,
        targets: [FireFlowTarget],
        period: Int = 0,
        minResidualPressure: Double = 14.0,
        maxVelocity: Double = 3.0
    ) async -> FireFlowReport {
        let baseRes = EpanetEngine().run(model: model)
        let safePeriod = max(0, min(period, max(0, baseRes.periodCount - 1)))

        let results: [FireFlowCheckResult] = await withTaskGroup(of: FireFlowCheckResult.self) { group in
            for target in targets {
                group.addTask {
                    var testModel = model
                    if let idx = testModel.junctions.firstIndex(where: { $0.id == target.nodeID }) {
                        testModel.junctions[idx].baseDemand += target.requiredFireFlow
                    }
                    let sim = EpanetEngine().run(model: testModel)
                    let pIdx = max(0, min(safePeriod, max(0, sim.periodCount - 1)))

                    let baseP = baseRes.nodeValue(id: target.nodeID, parameter: .pressure, period: safePeriod, model: model) ?? 0
                    guard sim.succeeded else {
                        return FireFlowCheckResult(
                            target: target,
                            baselinePressure: baseP,
                            fireNodePressure: -999,
                            minSystemPressure: -999,
                            worstNodeID: target.nodeID,
                            maxSystemVelocity: 0,
                            worstPipeID: "-",
                            passed: false,
                            failureReason: sim.errorMessage ?? "Hydraulic solver failed under fire flow"
                        )
                    }

                    let fireP = sim.nodeValue(id: target.nodeID, parameter: .pressure, period: pIdx, model: testModel) ?? 0
                    var minSysP = Double.infinity
                    var worstNode = target.nodeID
                    for j in testModel.junctions {
                        if let p = sim.nodeValue(id: j.id, parameter: .pressure, period: pIdx, model: testModel), p < minSysP {
                            minSysP = p
                            worstNode = j.id
                        }
                    }
                    if !minSysP.isFinite { minSysP = fireP }

                    var maxVel = 0.0
                    var worstPipe = "-"
                    for p in testModel.pipes {
                        if let v = sim.linkValue(id: p.id, parameter: .velocity, period: pIdx, model: testModel), abs(v) > maxVel {
                            maxVel = abs(v)
                            worstPipe = p.id
                        }
                    }

                    var reasons: [String] = []
                    if fireP < minResidualPressure {
                        reasons.append(String(format: "Hydrant residual %.1f < %.1f", fireP, minResidualPressure))
                    }
                    if minSysP < minResidualPressure {
                        reasons.append(String(format: "System min %.1f at %@ < %.1f", minSysP, worstNode, minResidualPressure))
                    }
                    if maxVel > maxVelocity {
                        reasons.append(String(format: "Velocity %.2f on %@ > %.1f", maxVel, worstPipe, maxVelocity))
                    }

                    return FireFlowCheckResult(
                        target: target,
                        baselinePressure: baseP,
                        fireNodePressure: fireP,
                        minSystemPressure: minSysP,
                        worstNodeID: worstNode,
                        maxSystemVelocity: maxVel,
                        worstPipeID: worstPipe,
                        passed: reasons.isEmpty,
                        failureReason: reasons.isEmpty ? "Compliant" : reasons.joined(separator: "; ")
                    )
                }
            }

            var collected: [FireFlowCheckResult] = []
            for await r in group { collected.append(r) }
            return collected.sorted {
                if $0.passed != $1.passed { return !$0.passed } // Failures first
                return $0.fireNodePressure < $1.fireNodePressure
            }
        }

        return FireFlowReport(
            period: safePeriod,
            flowUnits: model.hydraulics.flowUnits,
            minResidualPressure: minResidualPressure,
            maxVelocity: maxVelocity,
            results: results
        )
    }

    /// Iteratively upsizes only the bottleneck pipes under failing fire-flow scenarios until targets comply.
    public func autoSizeForFireFlow(
        model inputModel: NetworkModel,
        targets: [FireFlowTarget],
        standard: DesignStandard = .ilbank,
        period: Int = 0,
        minResidualPressure: Double = 14.0,
        maxVelocity: Double = 3.0,
        maxIterations: Int = 8
    ) async -> FireFlowAutoSizeResult {
        let criteria = standard.criteria
        let isSI = inputModel.hydraulics.flowUnits.isSI
        let diamScale = isSI ? 1.0 : (1.0 / 25.4)
        let stdDiams = criteria.waterStandardDiametersMM.map { $0 * diamScale }
        let costCatalog = PipeUnitCostCatalog()
        let initialCost = costCatalog.estimateEPANETCost(model: inputModel).totalCostUSD

        var model = inputModel
        let beforeReport = await runComplianceCheck(
            model: model,
            targets: targets,
            period: period,
            minResidualPressure: minResidualPressure,
            maxVelocity: maxVelocity
        )

        var currentReport = beforeReport
        var pipesUpsized = 0
        var usedIterations = 0
        var upsizedIDs: Set<String> = []

        if currentReport.failCount > 0 {
            for iter in 1...max(1, maxIterations) {
                usedIterations = iter
                let failing = currentReport.results.filter { !$0.passed }
                if failing.isEmpty { break }

                var bottleneckScores: [String: Double] = [:]
                for fail in failing {
                    if fail.worstPipeID != "-" {
                        bottleneckScores[fail.worstPipeID, default: 0] += max(1.0, fail.maxSystemVelocity)
                    }
                    var testModel = model
                    if let idx = testModel.junctions.firstIndex(where: { $0.id == fail.target.nodeID }) {
                        testModel.junctions[idx].baseDemand += fail.target.requiredFireFlow
                    }
                    let sim = EpanetEngine().run(model: testModel)
                    guard sim.succeeded else { continue }
                    let pIdx = max(0, min(period, max(0, sim.periodCount - 1)))
                    var pipeLosses: [(id: String, score: Double)] = []
                    for pipe in testModel.pipes {
                        if pipe.description.lowercased().contains("lateral") || pipe.id.hasPrefix("L-") { continue }
                        let hl = abs(sim.linkValue(id: pipe.id, parameter: .unitHeadloss, period: pIdx, model: testModel) ?? 0)
                        let vel = abs(sim.linkValue(id: pipe.id, parameter: .velocity, period: pIdx, model: testModel) ?? 0)
                        let totalLoss = hl * (pipe.length / 1000.0)
                        if totalLoss > 0.3 || vel > maxVelocity {
                            pipeLosses.append((pipe.id, totalLoss + (vel > maxVelocity ? vel * 2.0 : 0)))
                        }
                    }
                    for top in pipeLosses.sorted(by: { $0.score > $1.score }).prefix(3) {
                        bottleneckScores[top.id, default: 0] += top.score
                    }
                }

                if bottleneckScores.isEmpty { break }
                var changed = false
                for (pid, _) in bottleneckScores.sorted(by: { $0.value > $1.value }).prefix(6) {
                    guard let pIdx = model.pipes.firstIndex(where: { $0.id == pid }) else { continue }
                    let curD = model.pipes[pIdx].diameter
                    if let nextD = stdDiams.first(where: { $0 > curD + 1e-3 }) {
                        model.pipes[pIdx].diameter = nextD
                        if model.hydraulics.headlossFormula == .hw {
                            model.pipes[pIdx].roughness = criteria.waterMaterial(forDiameterMM: nextD / diamScale).roughnessHW
                        }
                        pipesUpsized += 1
                        upsizedIDs.insert(pid)
                        changed = true
                    }
                }

                if !changed { break }
                currentReport = await runComplianceCheck(
                    model: model,
                    targets: targets,
                    period: period,
                    minResidualPressure: minResidualPressure,
                    maxVelocity: maxVelocity
                )
                if currentReport.failCount == 0 { break }
            }
        }

        let finalCost = costCatalog.estimateEPANETCost(model: model).totalCostUSD
        let addedCost = max(0.0, finalCost - initialCost)
        let summary = String(
            format: "Fire-Flow Auto-Size: %d/%d -> %d/%d compliant (%d bottleneck pipe(s) upsized, +$%.0fk)",
            beforeReport.passCount, beforeReport.results.count,
            currentReport.passCount, currentReport.results.count,
            upsizedIDs.count, addedCost / 1000.0
        )

        return FireFlowAutoSizeResult(
            model: model,
            beforeReport: beforeReport,
            afterReport: currentReport,
            pipesUpsized: pipesUpsized,
            uniquePipesModified: upsizedIDs.count,
            iterations: usedIterations,
            estimatedAddedCostUSD: addedCost,
            summary: summary
        )
    }
}

public struct FireFlowAutoSizeResult: Sendable {
    public let model: NetworkModel
    public let beforeReport: FireFlowReport
    public let afterReport: FireFlowReport
    public let pipesUpsized: Int
    public let uniquePipesModified: Int
    public let iterations: Int
    public let estimatedAddedCostUSD: Double
    public let summary: String
}
