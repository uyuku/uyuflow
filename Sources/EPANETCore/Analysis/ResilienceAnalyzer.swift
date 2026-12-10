import Foundation

public struct ResilienceSummary: Sendable {
    public let period: Int
    public let todiniIndex: Double
    public let waterServiceAvailability: Double
    public let minPressure: Double
    public let meanPressure: Double
    public let maxPressure: Double
    public let lowPressureNodeCount: Int
    public let highVelocityPipeCount: Int
}

public struct PipeCriticalityItem: Identifiable, Hashable, Sendable {
    public var id: String { pipeID }
    public let pipeID: String
    public let minPressureDuringBreak: Double
    public let pressureDrop: Double
    public let deficientNodes: Int
    public let serviceAvailability: Double
}

/// Native Swift WNTR-inspired hydraulic resilience & pipe criticality analyzer.
public struct ResilienceAnalyzer: Sendable {
    public init() {}

    public func summarize(
        model: NetworkModel,
        results: SimulationResults,
        period: Int,
        minPressureThreshold: Double = 20.0,
        maxVelocityThreshold: Double = 2.0
    ) -> ResilienceSummary {
        guard results.succeeded, results.periodCount > 0 else {
            return ResilienceSummary(
                period: 0, todiniIndex: 0, waterServiceAvailability: 1.0,
                minPressure: 0, meanPressure: 0, maxPressure: 0,
                lowPressureNodeCount: 0, highVelocityPipeCount: 0
            )
        }
        let p = min(max(0, period), results.periodCount - 1)
        let junctionIDs = Set(model.junctions.map(\.id))
        // Duplicate IDs would trap with uniqueKeysWithValues; keep the first occurrence instead.
        let elevMap = Dictionary(model.junctions.map { ($0.id, $0.elevation) }, uniquingKeysWith: { first, _ in first })
        // The threshold is a pressure (psi in US units, m in SI); elevations and heads are in ft / m.
        let thresholdHead = results.flowUnits.isSI ? minPressureThreshold : minPressureThreshold * 2.30666

        var pressures: [Double] = []
        var lowCount = 0
        var deliveredSum = 0.0
        var requestedSum = 0.0
        var todiniNum = 0.0
        var todiniDen = 0.0

        for (idx, id) in results.nodeIDs.enumerated() where junctionIDs.contains(id) {
            let pr = results.nodePressure[p][idx]
            let hd = results.nodeHead[p][idx]
            let dem = max(0, results.nodeDemand[p][idx])
            let req = max(dem, results.nodeFullDemand[p][idx])
            pressures.append(pr)
            if pr < minPressureThreshold { lowCount += 1 }
            deliveredSum += dem
            requestedSum += req

            let hStar = (elevMap[id] ?? 0) + thresholdHead
            if dem > 0 {
                todiniNum += dem * (hd - hStar)
            }
        }

        // Source power entering network from reservoirs/tanks (negative demand = outflow from source)
        var headByNodeID: [String: Double] = [:]
        headByNodeID.reserveCapacity(results.nodeIDs.count)
        for (idx, id) in results.nodeIDs.enumerated() {
            headByNodeID[id] = results.nodeHead[p][idx]
            if !junctionIDs.contains(id) {
                let dem = results.nodeDemand[p][idx]
                if dem < 0 {
                    todiniDen += (-dem) * results.nodeHead[p][idx]
                }
            }
        }
        // Add pump power supplied to the network: sum(Q_p * (H_end - H_start))
        let flowByLinkID = Dictionary(zip(results.linkIDs, results.linkFlow[p]), uniquingKeysWith: { first, _ in first })
        for pump in model.pumps {
            let q = flowByLinkID[pump.id] ?? 0
            if q > 0, let hs = headByNodeID[pump.startNode], let he = headByNodeID[pump.endNode], he > hs {
                todiniDen += q * (he - hs)
            }
        }
        // Subtract minimum required power at demand junctions
        var minReqPower = 0.0
        for (idx, id) in results.nodeIDs.enumerated() where junctionIDs.contains(id) {
            let dem = max(0, results.nodeDemand[p][idx])
            let hStar = (elevMap[id] ?? 0) + thresholdHead
            minReqPower += dem * hStar
        }
        let denom = todiniDen - minReqPower
        let todini = denom > 1e-6 ? max(-1.0, min(1.0, todiniNum / denom)) : 0.0
        let wsa = requestedSum > 1e-9 ? min(1.0, deliveredSum / requestedSum) : 1.0

        var highVel = 0
        let pipeIDs = Set(model.pipes.map(\.id))
        for (idx, id) in results.linkIDs.enumerated() where pipeIDs.contains(id) {
            if results.linkVelocity[p][idx] > maxVelocityThreshold { highVel += 1 }
        }

        let minP = pressures.min() ?? 0
        let maxP = pressures.max() ?? 0
        let meanP = pressures.isEmpty ? 0 : (pressures.reduce(0, +) / Double(pressures.count))

        return ResilienceSummary(
            period: p,
            todiniIndex: todini,
            waterServiceAvailability: wsa,
            minPressure: minP,
            meanPressure: meanP,
            maxPressure: maxP,
            lowPressureNodeCount: lowCount,
            highVelocityPipeCount: highVel
        )
    }

    /// Runs a concurrent pipe-break criticality sweep using parallel `EpanetEngine` instances.
    public func runPipeCriticalitySweep(
        model: NetworkModel,
        minPressureThreshold: Double = 20.0
    ) async -> [PipeCriticalityItem] {
        let engine = EpanetEngine()
        var pdaModel = model
        pdaModel.hydraulics.demandModel = .pda
        pdaModel.hydraulics.minimumPressure = 0.0
        pdaModel.hydraulics.requiredPressure = max(1.0, minPressureThreshold)

        let baseline = engine.run(model: pdaModel)
        guard baseline.succeeded, baseline.periodCount > 0 else { return [] }
        let baseMinP = summarize(model: pdaModel, results: baseline, period: 0, minPressureThreshold: minPressureThreshold).minPressure

        let pipeIndices = Array(pdaModel.pipes.indices)
        return await withTaskGroup(of: PipeCriticalityItem?.self, returning: [PipeCriticalityItem].self) { group in
            for idx in pipeIndices {
                group.addTask {
                    var broken = pdaModel
                    let pid = broken.pipes[idx].id
                    broken.pipes[idx].initialStatus = .closed
                    let res = EpanetEngine().run(model: broken)
                    guard res.succeeded, res.periodCount > 0 else {
                        return PipeCriticalityItem(
                            pipeID: pid,
                            minPressureDuringBreak: -999,
                            pressureDrop: 999,
                            deficientNodes: broken.junctions.count,
                            serviceAvailability: 0
                        )
                    }
                    // Worst period across simulation
                    var worstMinP = Double.infinity
                    var worstDeficient = 0
                    var worstWSA = 1.0
                    let analyzer = ResilienceAnalyzer()
                    for p in 0..<res.periodCount {
                        let s = analyzer.summarize(model: broken, results: res, period: p, minPressureThreshold: minPressureThreshold)
                        if s.minPressure < worstMinP { worstMinP = s.minPressure }
                        if s.lowPressureNodeCount > worstDeficient { worstDeficient = s.lowPressureNodeCount }
                        if s.waterServiceAvailability < worstWSA { worstWSA = s.waterServiceAvailability }
                    }
                    return PipeCriticalityItem(
                        pipeID: pid,
                        minPressureDuringBreak: worstMinP,
                        pressureDrop: baseMinP - worstMinP,
                        deficientNodes: worstDeficient,
                        serviceAvailability: worstWSA
                    )
                }
            }

            var items: [PipeCriticalityItem] = []
            for await item in group {
                if let item { items.append(item) }
            }
            return items.sorted {
                if abs($0.serviceAvailability - $1.serviceAvailability) > 0.001 {
                    return $0.serviceAvailability < $1.serviceAvailability
                }
                return $0.pressureDrop > $1.pressureDrop
            }
        }
    }
}
