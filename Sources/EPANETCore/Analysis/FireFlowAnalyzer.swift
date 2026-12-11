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
}
