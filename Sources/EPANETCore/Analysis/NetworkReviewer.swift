import Foundation

public enum ReviewSeverity: String, CaseIterable, Identifiable, Sendable {
    case error = "Error"
    case warning = "Warning"
    case info = "Info"

    public var id: String { rawValue }
}

public enum ReviewCategory: String, CaseIterable, Identifiable, Sendable {
    case orphanNode = "Orphan Nodes"
    case unsuppliedSubnetwork = "Connectivity"
    case topology = "Topology"
    case proximity = "Proximity Anomalies"
    case crossingLinks = "Crossing Links"
    case attribute = "Attribute Validation"

    public var id: String { rawValue }
}

public struct NetworkReviewIssue: Identifiable, Hashable, Sendable {
    public let id: String
    public let severity: ReviewSeverity
    public let category: ReviewCategory
    public let title: String
    public let detail: String
    public let nodeIDs: [String]
    public let linkIDs: [String]

    public init(
        id: String = UUID().uuidString,
        severity: ReviewSeverity,
        category: ReviewCategory,
        title: String,
        detail: String,
        nodeIDs: [String] = [],
        linkIDs: [String] = []
    ) {
        self.id = id
        self.severity = severity
        self.category = category
        self.title = title
        self.detail = detail
        self.nodeIDs = nodeIDs
        self.linkIDs = linkIDs
    }

    public var primaryNodeID: String? { nodeIDs.first }
    public var primaryLinkID: String? { linkIDs.first }
}

public struct NetworkReviewReport: Sendable {
    public let issues: [NetworkReviewIssue]
    public let subnetworkCount: Int
    public let nodeCount: Int
    public let linkCount: Int

    public var errorCount: Int { issues.filter { $0.severity == .error }.count }
    public var warningCount: Int { issues.filter { $0.severity == .warning }.count }
    public var infoCount: Int { issues.filter { $0.severity == .info }.count }
    public var isSimulationSafe: Bool { errorCount == 0 }

    public func issues(in category: ReviewCategory) -> [NetworkReviewIssue] {
        issues.filter { $0.category == category }
    }
}

/// Comprehensive pre-simulation & topological network reviewer.
/// Supports both pressurized water supply (EPANET 2.3) and gravity sewer/drainage (SWMM 5.2.4) models.
public struct NetworkReviewer: Sendable {
    public init() {}

    // MARK: - EPANET 2.3 Review

    public func review(
        model: NetworkModel,
        results: SimulationResults? = nil,
        standard: DesignStandard = .ilbank,
        proximityTolerance: Double? = nil
    ) -> NetworkReviewReport {
        var issues: [NetworkReviewIssue] = []

        // 0. Duplicate node / link IDs
        var seenNodeIDs = Set<String>()
        var dupNodeIDs = Set<String>()
        for nid in model.allNodeIDs where !seenNodeIDs.insert(nid).inserted { dupNodeIDs.insert(nid) }
        for nid in dupNodeIDs.sorted() {
            issues.append(NetworkReviewIssue(
                severity: .error,
                category: .topology,
                title: "Duplicate node ID \(nid)",
                detail: "Multiple nodes share ID \(nid). Rename or remove duplicates before simulation.",
                nodeIDs: [nid]
            ))
        }
        var seenLinkIDs = Set<String>()
        var dupLinkIDs = Set<String>()
        for lid in model.allLinkIDs where !seenLinkIDs.insert(lid).inserted { dupLinkIDs.insert(lid) }
        for lid in dupLinkIDs.sorted() {
            issues.append(NetworkReviewIssue(
                severity: .error,
                category: .topology,
                title: "Duplicate link ID \(lid)",
                detail: "Multiple links share ID \(lid). Rename or remove duplicates before simulation.",
                linkIDs: [lid]
            ))
        }

        let allNodes = Set(model.allNodeIDs)
        let sourceNodes = Set(model.reservoirs.map(\.id) + model.tanks.map(\.id))
        let coords = model.nodeCoordinatesMap()

        // Build adjacency + collect link specs
        struct LinkInfo {
            let id: String
            let start: String
            let end: String
            let isClosed: Bool
            let polyline: [Point2D]
        }

        var links: [LinkInfo] = []
        for p in model.pipes {
            links.append(LinkInfo(id: p.id, start: p.startNode, end: p.endNode, isClosed: p.initialStatus == .closed, polyline: model.polyline(for: p.id)))
        }
        for p in model.pumps {
            links.append(LinkInfo(id: p.id, start: p.startNode, end: p.endNode, isClosed: p.initialStatus.uppercased() == "CLOSED", polyline: model.polyline(for: p.id)))
        }
        for v in model.valves {
            links.append(LinkInfo(id: v.id, start: v.startNode, end: v.endNode, isClosed: v.fixedStatus == .closed, polyline: model.polyline(for: v.id)))
        }

        var degree: [String: Int] = [:]
        var adj: [String: [(neighbor: String, linkID: String)]] = [:]
        var pairCounts: [String: [String]] = [:]

        for l in links {
            if !allNodes.contains(l.start) || !allNodes.contains(l.end) {
                issues.append(NetworkReviewIssue(
                    severity: .error,
                    category: .topology,
                    title: "Missing endpoint on link \(l.id)",
                    detail: "References undefined node(s): \(l.start) → \(l.end).",
                    linkIDs: [l.id]
                ))
                continue
            }
            if l.start == l.end {
                issues.append(NetworkReviewIssue(
                    severity: .error,
                    category: .topology,
                    title: "Self-loop on link \(l.id)",
                    detail: "Link starts and ends at the same node (\(l.start)).",
                    nodeIDs: [l.start],
                    linkIDs: [l.id]
                ))
            }
            degree[l.start, default: 0] += 1
            degree[l.end, default: 0] += 1
            adj[l.start, default: []].append((l.end, l.id))
            adj[l.end, default: []].append((l.start, l.id))

            let key = l.start < l.end ? "\(l.start)|\(l.end)" : "\(l.end)|\(l.start)"
            pairCounts[key, default: []].append(l.id)
        }

        // 1. Orphan nodes
        for nid in model.allNodeIDs where (degree[nid] ?? 0) == 0 {
            let kind = model.nodeKind(nid)?.rawValue ?? "Node"
            issues.append(NetworkReviewIssue(
                severity: .error,
                category: .orphanNode,
                title: "Orphan \(kind.lowercased()) \(nid)",
                detail: "\(kind) \(nid) is not connected to any pipe, pump, or valve.",
                nodeIDs: [nid]
            ))
        }

        // 2. Connectivity & Unsupplied Subnetworks
        var visited: Set<String> = []
        var subnetworkCount = 0
        for nid in model.allNodeIDs where !visited.contains(nid) {
            if (degree[nid] ?? 0) == 0 {
                visited.insert(nid)
                continue
            }
            subnetworkCount += 1
            var queue: [String] = [nid]
            var compNodes: [String] = []
            visited.insert(nid)
            while !queue.isEmpty {
                let curr = queue.removeFirst()
                compNodes.append(curr)
                for edge in adj[curr] ?? [] where !visited.contains(edge.neighbor) {
                    visited.insert(edge.neighbor)
                    queue.append(edge.neighbor)
                }
            }
            let hasSupply = compNodes.contains { sourceNodes.contains($0) }
            if !hasSupply {
                issues.append(NetworkReviewIssue(
                    severity: .error,
                    category: .unsuppliedSubnetwork,
                    title: "Unsupplied subnetwork (\(compNodes.count) nodes)",
                    detail: "Subnetwork containing \(compNodes.prefix(4).joined(separator: ", ")) has no connected Reservoir or Tank.",
                    nodeIDs: compNodes
                ))
            }
        }
        if subnetworkCount > 1 {
            issues.append(NetworkReviewIssue(
                severity: .info,
                category: .unsuppliedSubnetwork,
                title: "Network has \(subnetworkCount) disconnected subnetworks",
                detail: "Consider verifying whether these \(subnetworkCount) zones are intentionally hydraulically isolated."
            ))
        }
        if sourceNodes.isEmpty && !allNodes.isEmpty {
            issues.append(NetworkReviewIssue(
                severity: .error,
                category: .unsuppliedSubnetwork,
                title: "No water source in network",
                detail: "Add at least one Reservoir or Tank so EPANET can solve hydraulic heads."
            ))
        }

        // 3. Parallel / duplicate links (info)
        for (_, lids) in pairCounts where lids.count > 1 {
            issues.append(NetworkReviewIssue(
                severity: .info,
                category: .topology,
                title: "Parallel links (\(lids.joined(separator: ", ")))",
                detail: "\(lids.count) links connect the same pair of nodes.",
                linkIDs: lids
            ))
        }

        // 4. Attribute validation
        for p in model.pipes {
            if p.length <= 0 {
                issues.append(NetworkReviewIssue(severity: .error, category: .attribute, title: "Non-positive length on pipe \(p.id)", detail: "Pipe length is \(p.length); must be > 0.", linkIDs: [p.id]))
            }
            if p.diameter <= 0 {
                issues.append(NetworkReviewIssue(severity: .error, category: .attribute, title: "Non-positive diameter on pipe \(p.id)", detail: "Pipe diameter is \(p.diameter); must be > 0.", linkIDs: [p.id]))
            }
            if p.roughness <= 0 {
                issues.append(NetworkReviewIssue(severity: .error, category: .attribute, title: "Non-positive roughness on pipe \(p.id)", detail: "Pipe roughness is \(p.roughness); must be > 0.", linkIDs: [p.id]))
            }
        }
        let curveIDs = Set(model.curves.map(\.id))
        for pump in model.pumps {
            let hasPower = (pump.power ?? 0) > 0
            let hasCurve = !pump.pumpCurve.isEmpty && curveIDs.contains(pump.pumpCurve)
            if !hasPower && !hasCurve {
                issues.append(NetworkReviewIssue(
                    severity: .error,
                    category: .attribute,
                    title: "Pump \(pump.id) missing head curve or power",
                    detail: pump.pumpCurve.isEmpty
                        ? "Assign a valid pump curve or positive constant power."
                        : "Referenced pump curve '\(pump.pumpCurve)' does not exist in [CURVES].",
                    linkIDs: [pump.id]
                ))
            }
        }
        for tank in model.tanks {
            if tank.diameter <= 0 {
                issues.append(NetworkReviewIssue(severity: .error, category: .attribute, title: "Non-positive diameter on tank \(tank.id)", detail: "Tank diameter must be > 0.", nodeIDs: [tank.id]))
            }
            if tank.minLevel > tank.maxLevel {
                issues.append(NetworkReviewIssue(severity: .error, category: .attribute, title: "Invalid tank levels on \(tank.id)", detail: "Min level (\(tank.minLevel)) exceeds max level (\(tank.maxLevel)).", nodeIDs: [tank.id]))
            } else if tank.initLevel < tank.minLevel || tank.initLevel > tank.maxLevel {
                issues.append(NetworkReviewIssue(severity: .warning, category: .attribute, title: "Initial level out of bounds on tank \(tank.id)", detail: "Init level (\(tank.initLevel)) should be between min (\(tank.minLevel)) and max (\(tank.maxLevel)).", nodeIDs: [tank.id]))
            }
        }

        // 4b. EPANET Error 220 Valve Topology Check (valve connected directly to reservoir, tank, pump, or another valve)
        let pumpEndpoints = Set(model.pumps.flatMap { [$0.startNode, $0.endNode] })
        var valveEndpointsCount: [String: Int] = [:]
        for v in model.valves {
            valveEndpointsCount[v.startNode, default: 0] += 1
            valveEndpointsCount[v.endNode, default: 0] += 1
        }
        for v in model.valves {
            if sourceNodes.contains(v.startNode) || sourceNodes.contains(v.endNode) {
                issues.append(NetworkReviewIssue(
                    severity: .error,
                    category: .topology,
                    title: "Valve \(v.id) directly connected to Reservoir/Tank (EPANET Error 220)",
                    detail: "EPANET does not allow a valve (\(v.valveType.rawValue)) to connect directly to a fixed-grade node. Insert a short pipe and junction between the source and \(v.id).",
                    linkIDs: [v.id]
                ))
            }
            if pumpEndpoints.contains(v.startNode) || pumpEndpoints.contains(v.endNode) {
                issues.append(NetworkReviewIssue(
                    severity: .warning,
                    category: .topology,
                    title: "Valve \(v.id) shares node with a Pump (EPANET Error 220 risk)",
                    detail: "Connecting a valve directly to a pump node can trigger EPANET Error 220 or hydraulic instability. Separate them with a short pipe segment.",
                    linkIDs: [v.id]
                ))
            }
            if (valveEndpointsCount[v.startNode] ?? 0) > 1 || (valveEndpointsCount[v.endNode] ?? 0) > 1 {
                issues.append(NetworkReviewIssue(
                    severity: .warning,
                    category: .topology,
                    title: "Valve \(v.id) connected directly to another Valve (EPANET Error 220 risk)",
                    detail: "Place a short pipe segment between series/parallel valves so EPANET can solve each valve head independently.",
                    linkIDs: [v.id]
                ))
            }
        }

        // 5. Proximity anomalies (close nodes not directly connected)
        let tol = proximityTolerance ?? defaultProximityTolerance(bounds: model.computedBounds)
        let connectedPairs = Set(pairCounts.keys)
        issues.append(contentsOf: findProximityAnomalies(nodeIDs: model.allNodeIDs, coords: coords, connectedPairs: connectedPairs, tolerance: tol))

        // 6. Crossing links (without a shared junction)
        let polySpecs = links.map { ($0.id, $0.start, $0.end, $0.polyline) }
        issues.append(contentsOf: findCrossingLinks(links: polySpecs))

        // 7. E4: Post-simulation & Standard Compliance checks (pressures, velocities, headlosses, Error 220, EPANET warnings)
        let compliance = reviewEPANETCompliance(model: model, results: results, standard: standard)
        for errLine in compliance.epanetReportErrors {
            issues.append(NetworkReviewIssue(severity: .error, category: .attribute, title: "EPANET Engine Error", detail: errLine))
        }
        for warnLine in compliance.epanetReportWarnings {
            issues.append(NetworkReviewIssue(severity: .warning, category: .attribute, title: "EPANET Engine Warning", detail: warnLine))
        }
        if !compliance.negativePressureNodeIDs.isEmpty {
            issues.append(NetworkReviewIssue(
                severity: .error,
                category: .attribute,
                title: "Negative pressure nodes (\(compliance.negativePressureNodeIDs.count))",
                detail: "Sub-atmospheric pressure (< 0 \(compliance.pressureUnit); intrusion/cavitation risk) at: \(compliance.negativePressureNodeIDs.prefix(10).joined(separator: ", ")).",
                nodeIDs: compliance.negativePressureNodeIDs
            ))
        }
        if !compliance.isolatedNumericalZeroNodeIDs.isEmpty {
            issues.append(NetworkReviewIssue(
                severity: .info,
                category: .unsuppliedSubnetwork,
                title: "Isolated-sector numerical-zero pressure (\(compliance.isolatedNumericalZeroNodeIDs.count))",
                detail: "Nodes isolated behind CLOSED valves/links reported tiny numerical-zero pressure (> -0.05 m / -0.1 psi) while disconnected from supply (not physical cavitation): \(compliance.isolatedNumericalZeroNodeIDs.prefix(10).joined(separator: ", ")). In sequential irrigation or zone-switching models, switch to PDA with a 0/1 schedule pattern or add a high-resistance bleed/vent link to eliminate EPANET disconnected/negative-pressure warnings.",
                nodeIDs: compliance.isolatedNumericalZeroNodeIDs
            ))
        }
        if !compliance.lowPressureNodeIDs.isEmpty {
            issues.append(NetworkReviewIssue(
                severity: .warning,
                category: .attribute,
                title: "Low operating pressure nodes (\(compliance.lowPressureNodeIDs.count))",
                detail: String(format: "Minimum EPS pressure below %.1f %@ at: %@.", compliance.minOperatingPressureLimit, compliance.pressureUnit, compliance.lowPressureNodeIDs.prefix(10).joined(separator: ", ")),
                nodeIDs: compliance.lowPressureNodeIDs
            ))
        }
        if !compliance.highPressureNodeIDs.isEmpty {
            issues.append(NetworkReviewIssue(
                severity: .warning,
                category: .attribute,
                title: "Excessive pressure nodes (\(compliance.highPressureNodeIDs.count))",
                detail: String(format: "Maximum EPS pressure exceeds %.1f %@ (burst/leakage risk) at: %@.", compliance.maxStaticPressureLimit, compliance.pressureUnit, compliance.highPressureNodeIDs.prefix(10).joined(separator: ", ")),
                nodeIDs: compliance.highPressureNodeIDs
            ))
        }
        if !compliance.highVelocityPipeIDs.isEmpty {
            issues.append(NetworkReviewIssue(
                severity: .warning,
                category: .attribute,
                title: "High velocity pipes (\(compliance.highVelocityPipeIDs.count))",
                detail: String(format: "Peak velocity exceeds %.2f %@ (water hammer/scour risk) on: %@.", compliance.maxVelocityLimit, compliance.velocityUnit, compliance.highVelocityPipeIDs.prefix(10).joined(separator: ", ")),
                linkIDs: compliance.highVelocityPipeIDs
            ))
        }
        if !compliance.highHeadlossPipeIDs.isEmpty {
            issues.append(NetworkReviewIssue(
                severity: .warning,
                category: .attribute,
                title: "High unit headloss pipes (\(compliance.highHeadlossPipeIDs.count))",
                detail: String(format: "Unit headloss exceeds %.1f m/km (ft/kft) on: %@.", standard.criteria.maxUnitHeadlossMPerKm, compliance.highHeadlossPipeIDs.prefix(10).joined(separator: ", ")),
                linkIDs: compliance.highHeadlossPipeIDs
            ))
        }
        if !compliance.undersizedMainPipeIDs.isEmpty {
            issues.append(NetworkReviewIssue(
                severity: .warning,
                category: .attribute,
                title: "Undersized water mains (\(compliance.undersizedMainPipeIDs.count))",
                detail: String(format: "Street main diameter below %@ Dmin (%.0f mm) on: %@.", standard.shortName, standard.criteria.minWaterMainMM, compliance.undersizedMainPipeIDs.prefix(10).joined(separator: ", ")),
                linkIDs: compliance.undersizedMainPipeIDs
            ))
        }
        if !compliance.lowVelocityPipeIDs.isEmpty {
            issues.append(NetworkReviewIssue(
                severity: .info,
                category: .attribute,
                title: "Low-velocity / stagnant mains (\(compliance.lowVelocityPipeIDs.count))",
                detail: String(format: "Peak velocity below %.2f %@ (water age / chlorine decay risk) on: %@.", compliance.minVelocityLimit, compliance.velocityUnit, compliance.lowVelocityPipeIDs.prefix(10).joined(separator: ", ")),
                linkIDs: compliance.lowVelocityPipeIDs
            ))
        }
        // T9: Elevation subsystem findings
        if compliance.belowElevationResolutionWarning {
            let medStr = compliance.medianNodeSpacingMeters.map { String(format: "%.1f m", $0) } ?? "n/a"
            issues.append(NetworkReviewIssue(
                severity: .warning,
                category: .attribute,
                title: "Elevation below source resolution (\(String(format: "%.0f", compliance.elevationResolutionMeters)) m)",
                detail: "Median node spacing (\(medStr)) is below elevation source '\(compliance.elevationSource)' resolution (\(String(format: "%.0f", compliance.elevationResolutionMeters)) m). Slopes, grades, and pressures derived from these elevations are below data resolution."
            ))
        }
        if !compliance.manualOverwrittenNodeIDs.isEmpty {
            issues.append(NetworkReviewIssue(
                severity: .error,
                category: .attribute,
                title: "Manual elevation values overwritten (\(compliance.manualOverwrittenNodeIDs.count))",
                detail: "Manual elevations were unexpectedly overwritten on: \(compliance.manualOverwrittenNodeIDs.prefix(10).joined(separator: ", ")).",
                nodeIDs: compliance.manualOverwrittenNodeIDs
            ))
        }
        if compliance.derivedDataStatus == .stale {
            issues.append(NetworkReviewIssue(
                severity: .warning,
                category: .attribute,
                title: "Stale derived data",
                detail: "Ground elevations changed after the last design/analysis pass (stale since \(compliance.derivedDataTimestamp)). Re-run hydraulic analysis or Auto-Design before exporting BOQ/design logs."
            ))
        }
        if !compliance.failedFetchNodeIDs.isEmpty {
            issues.append(NetworkReviewIssue(
                severity: .warning,
                category: .attribute,
                title: "Nodes with null or failed elevation fetch (\(compliance.failedFetchNodeIDs.count))",
                detail: "Elevation fetch failed or returned invalid/sentinel data (existing values kept unchanged) for: \(compliance.failedFetchNodeIDs.prefix(10).joined(separator: ", ")).",
                nodeIDs: compliance.failedFetchNodeIDs
            ))
        }

        return NetworkReviewReport(
            issues: sortIssues(issues),
            subnetworkCount: subnetworkCount,
            nodeCount: model.allNodeIDs.count,
            linkCount: model.allLinkIDs.count
        )
    }

    // MARK: - E4: EPANET Standard Compliance & Pressurized-Water QA Engine

    public func reviewEPANETCompliance(
        model: NetworkModel,
        results: SimulationResults?,
        standard: DesignStandard = .ilbank,
        designResult: EPANETAutoDesignResult? = nil
    ) -> EPANETComplianceReport {
        let criteria = standard.criteria
        let isSI = model.hydraulics.flowUnits.isSI
        let lenToM = isSI ? 1.0 : 0.3048
        let diamToMM = isSI ? 1.0 : 25.4
        let pressureScale = isSI ? 1.0 : 1.42233433 // m H2O -> psi
        let velScale = isSI ? 1.0 : 3.280839895     // m/s -> ft/s

        let minPLimit = criteria.minOperatingPressureM * pressureScale
        let maxPLimit = criteria.maxStaticPressureM * pressureScale
        let minVLimit = criteria.minWaterVelocityMS * velScale
        let maxVLimit = criteria.maxWaterVelocityMS * velScale
        let maxHLLimit = criteria.maxUnitHeadlossMPerKm

        var totalLengthM = 0.0
        var undersizedMainIDs: [String] = []
        var highVelocityIDs: [String] = []
        var lowVelocityIDs: [String] = []
        var highHeadlossIDs: [String] = []
        var negativePressureIDs: [String] = []
        var isolatedNumericalZeroIDs: [String] = []
        var lowPressureIDs: [String] = []
        var highPressureIDs: [String] = []
        var error220ValveIDs: [String] = []

        let sourceNodes = Set(model.reservoirs.map(\.id) + model.tanks.map(\.id))
        for v in model.valves {
            if sourceNodes.contains(v.startNode) || sourceNodes.contains(v.endNode) {
                error220ValveIDs.append(v.id)
            }
        }

        var minObsP = Double.infinity
        var maxObsP = -Double.infinity
        var maxObsV = 0.0
        var maxObsHL = 0.0

        for p in model.pipes {
            totalLengthM += max(0.0, p.length * lenToM)
            let dMM = p.diameter * diamToMM
            let isLateral = p.description.lowercased().contains("lateral") || p.id.hasPrefix("L-")
            if !isLateral && dMM < criteria.minWaterMainMM - 1.0 {
                undersizedMainIDs.append(p.id)
            }
            if let sim = results, sim.succeeded {
                var peakV = 0.0, peakHL = 0.0, peakQ = 0.0
                for per in 0..<max(1, sim.periodCount) {
                    if let v = sim.linkValue(id: p.id, parameter: .velocity, period: per, model: model), v.isFinite {
                        peakV = max(peakV, abs(v))
                    }
                    if let hl = sim.linkValue(id: p.id, parameter: .unitHeadloss, period: per, model: model), hl.isFinite {
                        peakHL = max(peakHL, abs(hl))
                    }
                    if let q = sim.linkValue(id: p.id, parameter: .flow, period: per, model: model), q.isFinite {
                        peakQ = max(peakQ, abs(q))
                    }
                }
                maxObsV = max(maxObsV, peakV)
                maxObsHL = max(maxObsHL, peakHL)
                if peakV > maxVLimit + 1e-3 { highVelocityIDs.append(p.id) }
                if peakHL > maxHLLimit + 1e-2 { highHeadlossIDs.append(p.id) }
                if !isLateral && peakQ > 1e-4 && peakV < minVLimit - 1e-3 { lowVelocityIDs.append(p.id) }
            }
        }

        if let sim = results, sim.succeeded {
            let numericalZeroTol = isSI ? 0.05 : 0.10 // 0.05 m H2O or 0.10 psi
            var reachableCache: [Int: Set<String>] = [:]
            func reachableFromSources(at per: Int) -> Set<String> {
                if let cached = reachableCache[per] { return cached }
                var openAdj: [String: [String]] = [:]
                func addIfOpen(id: String, u: String, v: String) {
                    let isClosed: Bool
                    if per < sim.linkStatus.count, let idx = sim.linkIndex[id], idx < sim.linkStatus[per].count {
                        isClosed = (sim.linkStatus[per][idx] == 0)
                    } else {
                        isClosed = false
                    }
                    if !isClosed {
                        openAdj[u, default: []].append(v)
                        openAdj[v, default: []].append(u)
                    }
                }
                for p in model.pipes { addIfOpen(id: p.id, u: p.startNode, v: p.endNode) }
                for p in model.pumps { addIfOpen(id: p.id, u: p.startNode, v: p.endNode) }
                for v in model.valves { addIfOpen(id: v.id, u: v.startNode, v: v.endNode) }
                var vis = sourceNodes
                var q = Array(sourceNodes)
                while !q.isEmpty {
                    let cur = q.removeFirst()
                    for nb in openAdj[cur] ?? [] where vis.insert(nb).inserted {
                        q.append(nb)
                    }
                }
                reachableCache[per] = vis
                return vis
            }

            for j in model.junctions {
                var lo = Double.infinity, hi = -Double.infinity
                var hasPhysicalNegative = false
                var hasIsolatedNumericalZero = false
                var loConnected = Double.infinity
                for per in 0..<max(1, sim.periodCount) {
                    if let pVal = sim.nodeValue(id: j.id, parameter: .pressure, period: per, model: model), pVal.isFinite {
                        lo = min(lo, pVal)
                        hi = max(hi, pVal)
                        if pVal < -1e-4 {
                            if pVal > -numericalZeroTol && !reachableFromSources(at: per).contains(j.id) {
                                hasIsolatedNumericalZero = true
                            } else {
                                hasPhysicalNegative = true
                            }
                        } else if pVal < 1e-4 && !reachableFromSources(at: per).contains(j.id) {
                            // Idle disconnected sector sitting at 0 pressure; do not penalize as low operating pressure
                        } else {
                            loConnected = min(loConnected, pVal)
                        }
                    }
                }
                if lo.isFinite {
                    minObsP = min(minObsP, lo)
                    maxObsP = max(maxObsP, hi)
                    if hasPhysicalNegative {
                        negativePressureIDs.append(j.id)
                    } else if hasIsolatedNumericalZero {
                        isolatedNumericalZeroIDs.append(j.id)
                        if loConnected.isFinite && loConnected < minPLimit - 0.1 * pressureScale {
                            lowPressureIDs.append(j.id)
                        }
                    } else if loConnected.isFinite && loConnected < minPLimit - 0.1 * pressureScale {
                        lowPressureIDs.append(j.id)
                    }
                    if hi > maxPLimit + 0.1 * pressureScale {
                        highPressureIDs.append(j.id)
                    }
                }
            }
        }

        var reportWarnings: [String] = []
        var reportErrors: [String] = []
        if let sim = results {
            reportWarnings.append(contentsOf: sim.warnings)
            for line in sim.statusReport.components(separatedBy: .newlines) {
                let t = line.trimmingCharacters(in: .whitespaces)
                if t.hasPrefix("WARNING") || t.contains("Negative pressures") || t.contains("System unbalanced") || t.contains("cannot deliver") {
                    if !reportWarnings.contains(t) { reportWarnings.append(t) }
                } else if t.hasPrefix("Error ") || t.hasPrefix("ERROR ") {
                    if !reportErrors.contains(t) { reportErrors.append(t) }
                }
            }
        }

        let spatial = ElevationSpatialAnalysis.analyze(epanet: model)
        let elevMeta = model.elevationMetadata
        let failedFetchIDs = elevMeta.failedFetches.map(\.nodeID)

        return EPANETComplianceReport(
            standard: standard.rawValue,
            flowUnits: model.hydraulics.flowUnits.rawValue,
            headlossFormula: model.hydraulics.headlossFormula.rawValue,
            pressureUnit: isSI ? "mSS" : "psi",
            velocityUnit: isSI ? "m/s" : "ft/s",
            junctionCount: model.junctions.count,
            pipeCount: model.pipes.count,
            pumpCount: model.pumps.count,
            valveCount: model.valves.count,
            tankCount: model.tanks.count,
            reservoirCount: model.reservoirs.count,
            totalLengthMeters: (totalLengthM * 10.0).rounded() / 10.0,
            minOperatingPressureLimit: (minPLimit * 100.0).rounded() / 100.0,
            maxStaticPressureLimit: (maxPLimit * 100.0).rounded() / 100.0,
            minVelocityLimit: (minVLimit * 100.0).rounded() / 100.0,
            maxVelocityLimit: (maxVLimit * 100.0).rounded() / 100.0,
            minObservedPressure: minObsP.isFinite ? (minObsP * 100.0).rounded() / 100.0 : nil,
            maxObservedPressure: maxObsP.isFinite ? (maxObsP * 100.0).rounded() / 100.0 : nil,
            maxObservedVelocity: (maxObsV * 1000.0).rounded() / 1000.0,
            maxObservedUnitHeadloss: (maxObsHL * 100.0).rounded() / 100.0,
            negativePressureNodeIDs: negativePressureIDs,
            isolatedNumericalZeroNodeIDs: isolatedNumericalZeroIDs,
            lowPressureNodeIDs: lowPressureIDs,
            highPressureNodeIDs: highPressureIDs,
            highVelocityPipeIDs: highVelocityIDs,
            lowVelocityPipeIDs: lowVelocityIDs,
            highHeadlossPipeIDs: highHeadlossIDs,
            undersizedMainPipeIDs: undersizedMainIDs,
            error220ValveIDs: error220ValveIDs,
            epanetReportWarnings: reportWarnings,
            epanetReportErrors: reportErrors,
            upsizeLog: designResult?.upsizeLog ?? [],
            downsizeLog: designResult?.downsizeLog ?? [],
            appurtenancesAdded: designResult?.appurtenancesAdded ?? [],
            residualViolations: designResult?.residualViolations ?? [],
            elevationSource: elevMeta.sourceName,
            elevationResolutionMeters: elevMeta.sourceResolutionMeters,
            elevationVerticalReference: elevMeta.verticalReference ?? "Unknown",
            elevationIsSurfaceModel: elevMeta.isSurfaceModel,
            medianNodeSpacingMeters: spatial.medianSpacingMeters.map { ($0 * 10.0).rounded() / 10.0 },
            belowElevationResolutionWarning: spatial.isBelowSourceResolution,
            isWholeMeterElevationResolution: spatial.isWholeMeterFetched,
            elevationOriginCounts: spatial.originCounts,
            failedFetchNodeIDs: failedFetchIDs,
            fetchFailures: elevMeta.failedFetches,
            manualOverwrittenNodeIDs: elevMeta.manualOverwrittenNodeIDs,
            derivedDataStatus: elevMeta.derivedDataStatus,
            derivedDataTimestamp: elevMeta.derivedDataTimestamp ?? ""
        )
    }

    // MARK: - One-Click Quick-Fix for Closed-Valve Isolated Sectors (Sequential Irrigation / Zone Switching)

    public struct ClosedValveSectorFixResult: Sendable {
        public let model: NetworkModel
        public let addedBypassPipeIDs: [String]
        public let repairedLinkIDs: [String]
        public let summary: String
    }

    /// Eliminates EPANET "System disconnected" and numerical-zero "Negative pressures" warnings on
    /// closed-valve isolated sectors (e.g., sequential irrigation stages behind CLOSED PRVs) by adding
    /// a high-resistance micro-bleed hydraulic reference bypass pipe across each isolating closed valve.
    /// Idempotent: running again does not duplicate existing bypasses.
    public static func fixClosedValveIsolatedSectors(
        model: NetworkModel,
        results: SimulationResults? = nil
    ) -> ClosedValveSectorFixResult {
        var out = model
        let isSI = model.hydraulics.flowUnits.isSI
        let sourceNodes = Set(model.reservoirs.map(\.id) + model.tanks.map(\.id))

        func pairKey(_ u: String, _ v: String) -> String {
            u < v ? "\(u)|\(v)" : "\(v)|\(u)"
        }

        var existingOpenPipePairs = Set<String>()
        for p in model.pipes where p.initialStatus != .closed {
            existingOpenPipePairs.insert(pairKey(p.startNode, p.endNode))
        }
        var existingIDs = Set(model.allLinkIDs)

        let controlsUpper = (model.simpleControls + model.rules.flatMap(\.lines)).joined(separator: "\n").uppercased()

        var candidateLinks: [(id: String, start: String, end: String)] = []
        var seenCandidateIDs = Set<String>()

        // 1. Valves that start CLOSED or are switched CLOSED in [CONTROLS]/[RULES]
        for v in model.valves {
            let closedByRule = controlsUpper.contains(v.id.uppercased()) && controlsUpper.contains("CLOSED")
            if v.fixedStatus == .closed || closedByRule {
                if seenCandidateIDs.insert(v.id).inserted {
                    candidateLinks.append((v.id, v.startNode, v.endNode))
                }
            }
        }

        // 2. Any valve or pipe that was closed in a simulated period and separated a reachable node from an unreachable node
        if let sim = results, sim.succeeded {
            for per in 0..<max(1, sim.periodCount) {
                var openAdj: [String: [String]] = [:]
                var closedLinks: [(id: String, u: String, v: String)] = []
                func inspect(id: String, u: String, v: String) {
                    let isClosed: Bool
                    if per < sim.linkStatus.count, let idx = sim.linkIndex[id], idx < sim.linkStatus[per].count {
                        isClosed = (sim.linkStatus[per][idx] == 0)
                    } else {
                        isClosed = false
                    }
                    if isClosed {
                        closedLinks.append((id, u, v))
                    } else {
                        openAdj[u, default: []].append(v)
                        openAdj[v, default: []].append(u)
                    }
                }
                for p in model.pipes { inspect(id: p.id, u: p.startNode, v: p.endNode) }
                for p in model.pumps { inspect(id: p.id, u: p.startNode, v: p.endNode) }
                for v in model.valves { inspect(id: v.id, u: v.startNode, v: v.endNode) }

                var vis = sourceNodes
                var q = Array(sourceNodes)
                while !q.isEmpty {
                    let cur = q.removeFirst()
                    for nb in openAdj[cur] ?? [] where vis.insert(nb).inserted {
                        q.append(nb)
                    }
                }
                for cl in closedLinks {
                    let uReach = vis.contains(cl.u)
                    let vReach = vis.contains(cl.v)
                    if uReach != vReach, seenCandidateIDs.insert(cl.id).inserted {
                        candidateLinks.append((cl.id, cl.u, cl.v))
                    }
                }
            }
        }

        let bleedLength = isSI ? 10_000.0 : 32_808.0
        let bleedDiameter = isSI ? 1.0 : 0.04
        let bleedRoughness: Double = {
            switch model.hydraulics.headlossFormula {
            case .dw: return isSI ? 10.0 : 0.03
            case .cm: return 0.05
            case .hw: return 50.0
            }
        }()

        var addedPipes: [String] = []
        var repairedLinks: [String] = []

        for cand in candidateLinks {
            let pk = pairKey(cand.start, cand.end)
            if existingOpenPipePairs.contains(pk) { continue }
            var newID = "BLEED-\(cand.id)"
            var suffix = 2
            while existingIDs.contains(newID) {
                newID = "BLEED-\(cand.id)-\(suffix)"
                suffix += 1
            }
            existingIDs.insert(newID)
            existingOpenPipePairs.insert(pk)

            let pipe = Pipe(
                id: newID,
                startNode: cand.start,
                endNode: cand.end,
                vertices: [],
                description: "Auto-bleed hydraulic reference bypass for closed-valve sector (\(cand.id))",
                length: bleedLength,
                diameter: bleedDiameter,
                roughness: bleedRoughness,
                minorLoss: 0,
                initialStatus: .open
            )
            out.pipes.append(pipe)
            addedPipes.append(newID)
            repairedLinks.append(cand.id)
        }

        let summary: String
        if addedPipes.isEmpty {
            summary = "No unbridged closed-valve isolated sectors found."
        } else {
            summary = "Added \(addedPipes.count) micro-bleed hydraulic reference bypass(es) across \(repairedLinks.joined(separator: ", "))."
        }

        return ClosedValveSectorFixResult(
            model: out,
            addedBypassPipeIDs: addedPipes,
            repairedLinkIDs: repairedLinks,
            summary: summary
        )
    }

    // MARK: - SWMM 5.2.4 Review

    public func review(
        swmmModel model: SWMMModel,
        results: SWMMSimulationResults? = nil,
        standard: DesignStandard = .ilbank,
        proximityTolerance: Double? = nil
    ) -> NetworkReviewReport {
        var issues: [NetworkReviewIssue] = []

        // 0. Duplicate node / link IDs (SWMM ERROR 207)
        var seenNodeIDs = Set<String>()
        var dupNodeIDs = Set<String>()
        for nid in model.allNodeIDs where !seenNodeIDs.insert(nid).inserted { dupNodeIDs.insert(nid) }
        for nid in dupNodeIDs.sorted() {
            issues.append(NetworkReviewIssue(
                severity: .error,
                category: .topology,
                title: "Duplicate node ID \(nid) (SWMM Error 207)",
                detail: "Multiple nodes share ID \(nid). Run Auto-Design to sanitize duplicates or remove them manually.",
                nodeIDs: [nid]
            ))
        }
        var seenLinkIDs = Set<String>()
        var dupLinkIDs = Set<String>()
        for lid in model.allLinkIDs where !seenLinkIDs.insert(lid).inserted { dupLinkIDs.insert(lid) }
        for lid in dupLinkIDs.sorted() {
            issues.append(NetworkReviewIssue(
                severity: .error,
                category: .topology,
                title: "Duplicate link ID \(lid) (SWMM Error 207)",
                detail: "Multiple links share ID \(lid). Run Auto-Design to sanitize duplicates or remove them manually.",
                linkIDs: [lid]
            ))
        }

        let allNodes = Set(model.allNodeIDs)
        let outfallIDs = Set(model.outfalls.map(\.id))
        let coords = model.nodeCoordinatesMap()
        var nodeInvert: [String: Double] = [:]
        for j in model.junctions { nodeInvert[j.id] = j.invertElev }
        for o in model.outfalls { nodeInvert[o.id] = o.invertElev }
        for s in model.storages { nodeInvert[s.id] = s.invertElev }

        struct SWMMLinkInfo {
            let id: String
            let from: String
            let to: String
            let polyline: [Point2D]
        }

        var links: [SWMMLinkInfo] = []
        for c in model.conduits { links.append(SWMMLinkInfo(id: c.id, from: c.fromNode, to: c.toNode, polyline: model.polyline(for: c.id))) }
        for p in model.pumps { links.append(SWMMLinkInfo(id: p.id, from: p.fromNode, to: p.toNode, polyline: model.polyline(for: p.id))) }
        for o in model.orifices { links.append(SWMMLinkInfo(id: o.id, from: o.fromNode, to: o.toNode, polyline: model.polyline(for: o.id))) }
        for w in model.weirs { links.append(SWMMLinkInfo(id: w.id, from: w.fromNode, to: w.toNode, polyline: model.polyline(for: w.id))) }

        var degree: [String: Int] = [:]
        var adj: [String: [(neighbor: String, linkID: String)]] = [:]
        var pairCounts: [String: [String]] = [:]

        for l in links {
            if !allNodes.contains(l.from) || !allNodes.contains(l.to) {
                issues.append(NetworkReviewIssue(
                    severity: .error,
                    category: .topology,
                    title: "Missing endpoint on link \(l.id)",
                    detail: "References undefined node(s): \(l.from) → \(l.to).",
                    linkIDs: [l.id]
                ))
                continue
            }
            if l.from == l.to {
                issues.append(NetworkReviewIssue(
                    severity: .error,
                    category: .topology,
                    title: "Self-loop on link \(l.id)",
                    detail: "Link starts and ends at the same node (\(l.from)).",
                    nodeIDs: [l.from],
                    linkIDs: [l.id]
                ))
            }
            degree[l.from, default: 0] += 1
            degree[l.to, default: 0] += 1
            adj[l.from, default: []].append((l.to, l.id))
            adj[l.to, default: []].append((l.from, l.id))

            let key = l.from < l.to ? "\(l.from)|\(l.to)" : "\(l.to)|\(l.from)"
            pairCounts[key, default: []].append(l.id)
        }

        // 1. Orphan nodes
        for nid in model.allNodeIDs where (degree[nid] ?? 0) == 0 {
            let kind = model.nodeKind(nid)?.rawValue ?? "Node"
            issues.append(NetworkReviewIssue(
                severity: .error,
                category: .orphanNode,
                title: "Orphan \(kind.lowercased()) \(nid)",
                detail: "\(kind) \(nid) is not connected to any conduit, pump, orifice, or weir.",
                nodeIDs: [nid]
            ))
        }

        // 2. Connectivity & Outfall check
        var visited: Set<String> = []
        var subnetworkCount = 0
        for nid in model.allNodeIDs where !visited.contains(nid) {
            if (degree[nid] ?? 0) == 0 {
                visited.insert(nid)
                continue
            }
            subnetworkCount += 1
            var queue: [String] = [nid]
            var compNodes: [String] = []
            visited.insert(nid)
            while !queue.isEmpty {
                let curr = queue.removeFirst()
                compNodes.append(curr)
                for edge in adj[curr] ?? [] where !visited.contains(edge.neighbor) {
                    visited.insert(edge.neighbor)
                    queue.append(edge.neighbor)
                }
            }
            if !compNodes.contains(where: { outfallIDs.contains($0) }) {
                issues.append(NetworkReviewIssue(
                    severity: .error,
                    category: .unsuppliedSubnetwork,
                    title: "Subnetwork without Outfall (\(compNodes.count) nodes)",
                    detail: "Subnetwork containing \(compNodes.prefix(4).joined(separator: ", ")) has no Outfall node to discharge flow.",
                    nodeIDs: compNodes
                ))
            }
        }
        if outfallIDs.isEmpty && !allNodes.isEmpty {
            issues.append(NetworkReviewIssue(
                severity: .error,
                category: .unsuppliedSubnetwork,
                title: "No Outfall node in SWMM network",
                detail: "Add at least one Outfall node so gravity flow can exit the drainage network."
            ))
        }

        // 2b. SWMM-specific Outfall & Routing-Model Topology Validation (ERROR 141 & ERROR 133)
        var outLinksByNode: [String: [String]] = [:]
        var inLinksByNode: [String: [String]] = [:]
        for l in links {
            outLinksByNode[l.from, default: []].append(l.id)
            inLinksByNode[l.to, default: []].append(l.id)
        }
        for o in model.outfalls {
            let outL = outLinksByNode[o.id] ?? []
            let inL = inLinksByNode[o.id] ?? []
            if outL.count + inL.count > 1 {
                issues.append(NetworkReviewIssue(
                    severity: .error,
                    category: .topology,
                    title: "Outfall \(o.id) has \(outL.count + inL.count) connected links (SWMM Error 141)",
                    detail: "SWMM allows at most 1 link connected to an Outfall. Connect all converging pipes to an upstream manhole, then run a single discharge conduit to \(o.id).",
                    nodeIDs: [o.id],
                    linkIDs: inL + outL
                ))
            } else if !outL.isEmpty && model.options.routingModel != .dynwave {
                issues.append(NetworkReviewIssue(
                    severity: .error,
                    category: .topology,
                    title: "Outfall \(o.id) has an outgoing link (SWMM Error 141)",
                    detail: "Reverse conduit \(outL[0]) so flow enters Outfall \(o.id).",
                    nodeIDs: [o.id],
                    linkIDs: outL
                ))
            }
        }
        if model.options.routingModel != .dynwave {
            for j in model.junctions {
                let outL = outLinksByNode[j.id] ?? []
                if outL.count > 1 {
                    issues.append(NetworkReviewIssue(
                        severity: .error,
                        category: .topology,
                        title: "Manhole \(j.id) has \(outL.count) outlet links under \(model.options.routingModel.rawValue) (SWMM Error 133)",
                        detail: "\(model.options.routingModel.displayName) routing only allows 1 outlet link per manhole. Switch Flow Routing to Dynamic Wave (DYNWAVE) in SWMM Options, or remove/reverse extra outlet links.",
                        nodeIDs: [j.id],
                        linkIDs: outL
                    ))
                }
            }
        }

        // 3. Attribute & Adverse-Slope Validation
        for c in model.conduits {
            if c.length <= 0 {
                issues.append(NetworkReviewIssue(severity: .error, category: .attribute, title: "Non-positive length on conduit \(c.id)", detail: "Conduit length is \(c.length); must be > 0.", linkIDs: [c.id]))
            }
            if c.geom1 <= 0 {
                issues.append(NetworkReviewIssue(severity: .error, category: .attribute, title: "Non-positive diameter/height on conduit \(c.id)", detail: "Cross-section Geom1 is \(c.geom1); must be > 0.", linkIDs: [c.id]))
            }
            if c.roughness <= 0 {
                issues.append(NetworkReviewIssue(severity: .error, category: .attribute, title: "Non-positive Manning n on conduit \(c.id)", detail: "Manning roughness is \(c.roughness); must be > 0.", linkIDs: [c.id]))
            }
            if c.shape != .forceMain, let z1 = nodeInvert[c.fromNode], let z2 = nodeInvert[c.toNode] {
                let inElev = z1 + c.inOffset
                let outElev = z2 + c.outOffset
                if outElev > inElev + 1e-6 {
                    issues.append(NetworkReviewIssue(
                        severity: .warning,
                        category: .topology,
                        title: "Adverse slope on conduit \(c.id)",
                        detail: String(format: "Outlet invert (%.2f) is higher than inlet invert (%.2f). Consider reversing conduit or adjusting invert elevations.", outElev, inElev),
                        linkIDs: [c.id]
                    ))
                } else if c.length > 0 {
                    let slopePct = ((inElev - outElev) / c.length) * 100.0
                    if slopePct < 0.3 {
                        issues.append(NetworkReviewIssue(
                            severity: .warning,
                            category: .topology,
                            title: String(format: "Flat slope on conduit %@ (%.2f%%)", c.id, slopePct),
                            detail: String(format: "Gravity slope %.2f%% is below the 0.30%% self-cleansing municipal minimum. Sediment deposition risk; increase slope or verify velocity.", slopePct),
                            linkIDs: [c.id]
                        ))
                    } else if slopePct > 15.0 {
                        issues.append(NetworkReviewIssue(
                            severity: .warning,
                            category: .topology,
                            title: String(format: "Steep slope on conduit %@ (%.1f%%)", c.id, slopePct),
                            detail: String(format: "Slope %.1f%% exceeds 15%%. Add a cover-safe drop manhole or step the reach to prevent supercritical scouring velocities.", slopePct),
                            linkIDs: [c.id]
                        ))
                    }
                }
            }
        }
        let minCoverDepth = model.options.flowUnits.isSI ? 1.2 : 4.0
        let depthUnit = model.options.flowUnits.isSI ? "m" : "ft"
        for j in model.junctions {
            if j.maxDepth < 0 {
                issues.append(NetworkReviewIssue(severity: .error, category: .attribute, title: "Negative max depth on manhole \(j.id)", detail: "Max depth must be ≥ 0.", nodeIDs: [j.id]))
            } else if j.maxDepth > 0 && j.maxDepth < minCoverDepth {
                issues.append(NetworkReviewIssue(
                    severity: .warning,
                    category: .attribute,
                    title: String(format: "Shallow cover depth on manhole %@ (%.2f %@)", j.id, j.maxDepth, depthUnit),
                    detail: String(format: "Rim-to-invert depth (%.2f %@) is below the %.1f %@ municipal frost/traffic cover minimum.", j.maxDepth, depthUnit, minCoverDepth, depthUnit),
                    nodeIDs: [j.id]
                ))
            }
        }

        // 3b. Subcatchment hydrology & outlet validation
        let rainGageIDs = Set(model.rainGages.map(\.id))
        let subcatchmentIDs = Set(model.subcatchments.map(\.id))
        for sc in model.subcatchments {
            if sc.outlet.isEmpty || (!allNodes.contains(sc.outlet) && !subcatchmentIDs.contains(sc.outlet)) {
                issues.append(NetworkReviewIssue(
                    severity: .error,
                    category: .topology,
                    title: "Subcatchment \(sc.id) missing valid outlet",
                    detail: sc.outlet.isEmpty
                        ? "Assign an outlet manhole, outfall, or storage node to subcatchment \(sc.id)."
                        : "Outlet '\(sc.outlet)' on subcatchment \(sc.id) does not exist in the network."
                ))
            }
            if sc.rainGage.isEmpty || !rainGageIDs.contains(sc.rainGage) {
                issues.append(NetworkReviewIssue(
                    severity: .error,
                    category: .attribute,
                    title: "Subcatchment \(sc.id) missing valid rain gage",
                    detail: sc.rainGage.isEmpty
                        ? "Assign a Rain Gage to subcatchment \(sc.id) in the Inspector or SWMM Options → Rain Gages."
                        : "Rain Gage '\(sc.rainGage)' referenced by subcatchment \(sc.id) does not exist."
                ))
            }
            if sc.area <= 0 || sc.width <= 0 {
                issues.append(NetworkReviewIssue(
                    severity: .error,
                    category: .attribute,
                    title: "Invalid area or width on subcatchment \(sc.id)",
                    detail: "Subcatchment \(sc.id) must have positive area (\(sc.area)) and overland flow width (\(sc.width))."
                ))
            }
        }

        // 4. Proximity anomalies & crossing links
        let tol = proximityTolerance ?? defaultProximityTolerance(bounds: model.computedBounds)
        let connectedPairs = Set(pairCounts.keys)
        issues.append(contentsOf: findProximityAnomalies(nodeIDs: model.allNodeIDs, coords: coords, connectedPairs: connectedPairs, tolerance: tol))

        let polySpecs = links.map { ($0.id, $0.from, $0.to, $0.polyline) }
        issues.append(contentsOf: findCrossingLinks(links: polySpecs))

        // 5. Part A8: Merge SWMM compliance & raw report WARNING/ERROR findings so diagnostics never disagree with SWMM
        let compliance = reviewSWMMCompliance(model: model, results: results, standard: standard)
        for errLine in compliance.swmmReportErrors {
            issues.append(NetworkReviewIssue(
                severity: .error,
                category: .attribute,
                title: "SWMM Engine Error",
                detail: errLine
            ))
        }
        for warnLine in compliance.swmmReportWarnings {
            issues.append(NetworkReviewIssue(
                severity: .warning,
                category: .attribute,
                title: "SWMM Engine Warning",
                detail: warnLine
            ))
        }
        if !compliance.uphillByDesignGroundConduitIDs.isEmpty {
            issues.append(NetworkReviewIssue(
                severity: .warning,
                category: .topology,
                title: "Uphill-by-design-ground conduits (\(compliance.uphillByDesignGroundConduitIDs.count))",
                detail: "Downstream design ground exceeds upstream design ground by > 0.5 m on \(compliance.uphillByDesignGroundConduitIDs.prefix(10).joined(separator: ", ")).",
                linkIDs: compliance.uphillByDesignGroundConduitIDs
            ))
        }
        if !compliance.subSegmentGroundNoiseConduitIDs.isEmpty {
            issues.append(NetworkReviewIssue(
                severity: .warning,
                category: .topology,
                title: "Sub-segment ground noise (\(compliance.subSegmentGroundNoiseConduitIDs.count))",
                detail: "Inserted manhole sub-segment(s) rise uphill instead of following monotone ground interpolation: \(compliance.subSegmentGroundNoiseConduitIDs.prefix(10).joined(separator: ", ")).",
                linkIDs: compliance.subSegmentGroundNoiseConduitIDs
            ))
        }
        if !compliance.depthCapClampedManholeIDs.isEmpty {
            issues.append(NetworkReviewIssue(
                severity: .warning,
                category: .attribute,
                title: "Depth-cap clamped manholes (\(compliance.depthCapClampedManholeIDs.count))",
                detail: "Manhole(s) reached the \(String(format: "%.1f", standard.criteria.maxManholeDepthM)) m depth cap: \(compliance.depthCapClampedManholeIDs.prefix(10).joined(separator: ", ")). Review infeasible reaches for cap raise, lift station, or reroute.",
                nodeIDs: compliance.depthCapClampedManholeIDs
            ))
        }
        if !compliance.shallowPipeCoverConduitIDs.isEmpty {
            issues.append(NetworkReviewIssue(
                severity: .warning,
                category: .attribute,
                title: "Shallow pipe crown cover conduits (\(compliance.shallowPipeCoverConduitIDs.count))",
                detail: String(format: "Pipe crown cover (rim - invert - offset - diameter) is below %.2f m at inlet or outlet on: %@.", standard.criteria.minCoverDepthM, compliance.shallowPipeCoverConduitIDs.prefix(10).joined(separator: ", ")),
                linkIDs: compliance.shallowPipeCoverConduitIDs
            ))
        }
        if !compliance.rawGroundClimbingConduitIDs.isEmpty {
            issues.append(NetworkReviewIssue(
                severity: .warning,
                category: .topology,
                title: String(format: "Flow climbing against raw ground (%d conduit(s), %.1f m)", compliance.rawGroundClimbingConduitIDs.count, compliance.rawGroundClimbingLengthMeters),
                detail: "Downstream raw ground exceeds upstream raw ground by > 0.5 m on: \(compliance.rawGroundClimbingConduitIDs.prefix(10).joined(separator: ", ")). Review flow direction or basin outlets.",
                linkIDs: compliance.rawGroundClimbingConduitIDs
            ))
        }
        if !compliance.rawTerrainBasins.isEmpty {
            issues.append(NetworkReviewIssue(
                severity: .warning,
                category: .topology,
                title: "Local raw-terrain basin nodes (\(compliance.rawTerrainBasins.count))",
                detail: "Non-outfall node(s) lower than all connected neighbors: \(compliance.rawTerrainBasins.map(\.nodeID).prefix(10).joined(separator: ", ")). Options: second outfall, lift station, new link toward outfall, or deep trench.",
                nodeIDs: compliance.rawTerrainBasins.map(\.nodeID)
            ))
        }
        if compliance.groundFitReviewRequiredCount > 0 {
            issues.append(NetworkReviewIssue(
                severity: .warning,
                category: .topology,
                title: "Ground-fit deviations requiring review (\(compliance.groundFitReviewRequiredCount))",
                detail: "Monotone ground fit adjusted GroundDesign from GroundRaw on: \(compliance.groundFitReviewRequiredNodeIDs.prefix(10).joined(separator: ", ")). Pipe above raw terrain: \(compliance.pipeAboveRawTerrainCount).",
                nodeIDs: compliance.groundFitReviewRequiredNodeIDs
            ))
        }
        if !compliance.oversizedDiameterConduitIDs.isEmpty {
            issues.append(NetworkReviewIssue(
                severity: .info,
                category: .attribute,
                title: "Oversized-for-flow conduits (\(compliance.oversizedDiameterConduitIDs.count))",
                detail: "Conduit(s) above standard Dmin (\(Int(standard.criteria.minSewerMainMM)) mm; Auto-Map / working minimum Ø300 mm vs standard Dmin \(Int(standard.criteria.minSewerMainMM)) mm) operate at very low fullness (d/D < 0.20): \(compliance.oversizedDiameterConduitIDs.prefix(10).joined(separator: ", ")).",
                linkIDs: compliance.oversizedDiameterConduitIDs
            ))
        }
        if !compliance.reverseFlowConduitIDs.isEmpty {
            issues.append(NetworkReviewIssue(
                severity: .warning,
                category: .topology,
                title: "Reverse-flow conduits (\(compliance.reverseFlowConduitIDs.count))",
                detail: "Negative (reverse) flow occurred during simulation on: \(compliance.reverseFlowConduitIDs.prefix(10).joined(separator: ", ")).",
                linkIDs: compliance.reverseFlowConduitIDs
            ))
        }
        if compliance.belowElevationResolutionWarning {
            let medStr = compliance.medianNodeSpacingMeters.map { String(format: "%.1f m", $0) } ?? "n/a"
            issues.append(NetworkReviewIssue(
                severity: .warning,
                category: .attribute,
                title: "Elevation below source resolution (\(String(format: "%.0f", compliance.elevationResolutionMeters)) m)",
                detail: "Median node spacing (\(medStr)) is below elevation source '\(compliance.elevationSource)' resolution (\(String(format: "%.0f", compliance.elevationResolutionMeters)) m). Slopes, grades, and pressures derived from these elevations are below data resolution."
            ))
        }
        if !compliance.manualOverwrittenNodeIDs.isEmpty {
            issues.append(NetworkReviewIssue(
                severity: .error,
                category: .attribute,
                title: "Manual elevation values overwritten (\(compliance.manualOverwrittenNodeIDs.count))",
                detail: "Manual elevations were unexpectedly overwritten on: \(compliance.manualOverwrittenNodeIDs.prefix(10).joined(separator: ", ")).",
                nodeIDs: compliance.manualOverwrittenNodeIDs
            ))
        }
        if compliance.derivedDataStatus == .stale {
            issues.append(NetworkReviewIssue(
                severity: .warning,
                category: .attribute,
                title: "Stale derived data",
                detail: "Ground elevations changed after the last SWMM grading/design pass (stale since \(compliance.derivedDataTimestamp)). Re-run Auto-Design before exporting BOQ, inverts, or compliance summary as current."
            ))
        }
        if !compliance.failedFetchNodeIDs.isEmpty {
            issues.append(NetworkReviewIssue(
                severity: .warning,
                category: .attribute,
                title: "Nodes with null or failed elevation fetch (\(compliance.failedFetchNodeIDs.count))",
                detail: "Elevation fetch failed or returned invalid/sentinel data (existing values kept unchanged) for: \(compliance.failedFetchNodeIDs.prefix(10).joined(separator: ", ")).",
                nodeIDs: compliance.failedFetchNodeIDs
            ))
        }

        // T5: Lift station review findings (cycle time, starts/hr, velocity, operating point, missing inputs)
        for station in model.liftStations {
            let audit = SWMMLiftStationEngine.reviewStation(record: station, in: model, standard: standard)
            issues.append(contentsOf: audit.issues)
        }

        return NetworkReviewReport(
            issues: sortIssues(issues),
            subnetworkCount: subnetworkCount,
            nodeCount: model.allNodeIDs.count,
            linkCount: model.allLinkIDs.count
        )
    }

    // MARK: - Geometric Helpers

    private func defaultProximityTolerance(bounds: BoundingBox) -> Double {
        let diag = hypot(bounds.width, bounds.height)
        if diag < 0.5 { return diag * 0.002 } // WGS84 degrees
        return max(0.5, min(2.0, diag * 0.002))
    }

    private func findProximityAnomalies(
        nodeIDs: [String],
        coords: [String: Point2D],
        connectedPairs: Set<String>,
        tolerance: Double
    ) -> [NetworkReviewIssue] {
        guard tolerance > 0, nodeIDs.count > 1, nodeIDs.count <= 4000 else { return [] }
        var out: [NetworkReviewIssue] = []
        let pts: [(id: String, pt: Point2D)] = nodeIDs.compactMap { id in
            guard let p = coords[id] else { return nil }
            return (id, p)
        }.sorted { $0.pt.x < $1.pt.x }

        let tol2 = tolerance * tolerance
        for i in 0..<pts.count {
            let a = pts[i]
            for j in (i + 1)..<pts.count {
                let b = pts[j]
                let dx = b.pt.x - a.pt.x
                if dx > tolerance { break }
                let dy = b.pt.y - a.pt.y
                let d2 = dx * dx + dy * dy
                if d2 <= tol2 {
                    let key = a.id < b.id ? "\(a.id)|\(b.id)" : "\(b.id)|\(a.id)"
                    if !connectedPairs.contains(key) {
                        out.append(NetworkReviewIssue(
                            severity: .warning,
                            category: .proximity,
                            title: "Unconnected nearby nodes: \(a.id) & \(b.id)",
                            detail: String(format: "Nodes are only %.2f map units apart with no connecting link (possible snap gap).", sqrt(d2)),
                            nodeIDs: [a.id, b.id]
                        ))
                        if out.count >= 50 { return out }
                    }
                }
            }
        }
        return out
    }

    private func findCrossingLinks(links: [(id: String, start: String, end: String, polyline: [Point2D])]) -> [NetworkReviewIssue] {
        guard links.count > 1, links.count <= 3000 else { return [] }
        struct Seg {
            let linkID: String
            let startNode: String
            let endNode: String
            let a: Point2D
            let b: Point2D
            let minX: Double
            let maxX: Double
            let minY: Double
            let maxY: Double
        }

        var segs: [Seg] = []
        segs.reserveCapacity(links.count)
        for l in links {
            guard l.polyline.count >= 2 else { continue }
            for i in 0..<(l.polyline.count - 1) {
                let p1 = l.polyline[i], p2 = l.polyline[i + 1]
                segs.append(Seg(
                    linkID: l.id, startNode: l.start, endNode: l.end,
                    a: p1, b: p2,
                    minX: min(p1.x, p2.x), maxX: max(p1.x, p2.x),
                    minY: min(p1.y, p2.y), maxY: max(p1.y, p2.y)
                ))
            }
        }
        segs.sort { $0.minX < $1.minX }

        var reportedPairs: Set<String> = []
        var out: [NetworkReviewIssue] = []

        for i in 0..<segs.count {
            let s1 = segs[i]
            for j in (i + 1)..<segs.count {
                let s2 = segs[j]
                if s2.minX > s1.maxX { break }
                if s1.linkID == s2.linkID { continue }
                if s1.maxY < s2.minY || s2.maxY < s1.minY { continue }
                // Skip links that share a node
                if s1.startNode == s2.startNode || s1.startNode == s2.endNode ||
                   s1.endNode == s2.startNode || s1.endNode == s2.endNode { continue }

                if segmentsStrictlyIntersect(s1.a, s1.b, s2.a, s2.b) {
                    let key = s1.linkID < s2.linkID ? "\(s1.linkID)|\(s2.linkID)" : "\(s2.linkID)|\(s1.linkID)"
                    if reportedPairs.insert(key).inserted {
                        out.append(NetworkReviewIssue(
                            severity: .warning,
                            category: .crossingLinks,
                            title: "Crossing links: \(s1.linkID) × \(s2.linkID)",
                            detail: "Links cross geometrically without sharing a junction/manhole.",
                            linkIDs: [s1.linkID, s2.linkID]
                        ))
                        if out.count >= 50 { return out }
                    }
                }
            }
        }
        return out
    }

    private func segmentsStrictlyIntersect(_ p1: Point2D, _ p2: Point2D, _ p3: Point2D, _ p4: Point2D) -> Bool {
        let d1x = p2.x - p1.x, d1y = p2.y - p1.y
        let d2x = p4.x - p3.x, d2y = p4.y - p3.y
        let denom = d1x * d2y - d1y * d2x
        if abs(denom) < 1e-12 { return false }
        let dx = p3.x - p1.x, dy = p3.y - p1.y
        let t = (dx * d2y - dy * d2x) / denom
        let u = (dx * d1y - dy * d1x) / denom
        let eps = 1e-4
        return t > eps && t < (1.0 - eps) && u > eps && u < (1.0 - eps)
    }

    private func sortIssues(_ issues: [NetworkReviewIssue]) -> [NetworkReviewIssue] {
        let rank: [ReviewSeverity: Int] = [.error: 0, .warning: 1, .info: 2]
        return issues.sorted { (rank[$0.severity] ?? 3) < (rank[$1.severity] ?? 3) }
    }

    // MARK: - SWMM Raw-Terrain Orientation & Basin Analysis (T3)

    /// Analyzes flow orientation against raw ground elevation (`groundRaw`) and detects local terrain basins
    /// (non-outfall nodes strictly lower than all connected neighbors).
    public static func analyzeRawTerrainOrientation(model: SWMMModel) -> (
        climbingConduitIDs: [String],
        climbingLengthMeters: Double,
        climbPaths: [SWMMRawClimbPath],
        basins: [SWMMRawTerrainBasin]
    ) {
        let isSI = model.options.flowUnits.isSI
        let lenToM = isSI ? 1.0 : 0.3048
        let outfallIDs = Set(model.outfalls.map(\.id))

        var rawG: [String: Double] = [:]
        for j in model.junctions { rawG[j.id] = j.effectiveGroundRaw * lenToM }
        for o in model.outfalls { rawG[o.id] = o.effectiveGroundRaw * lenToM }
        for s in model.storages { rawG[s.id] = s.effectiveGroundRaw * lenToM }

        var climbingIDs: [String] = []
        var climbingLenM = 0.0
        var climbingSet: Set<String> = []
        var climbingOutByNode: [String: [SWMMConduit]] = [:]
        var climbingInCount: [String: Int] = [:]
        var neighbors: [String: Set<String>] = [:]

        for c in model.conduits {
            neighbors[c.fromNode, default: []].insert(c.toNode)
            neighbors[c.toNode, default: []].insert(c.fromNode)
            if c.shape == .forceMain { continue }
            if let g1 = rawG[c.fromNode], let g2 = rawG[c.toNode], g2 > g1 + 0.5 {
                let lm = c.length * lenToM
                climbingIDs.append(c.id)
                climbingSet.insert(c.id)
                climbingLenM += lm
                climbingOutByNode[c.fromNode, default: []].append(c)
                climbingInCount[c.toNode, default: 0] += 1
            }
        }

        // Group contiguous climbing conduits into oriented climbing paths
        var visitedConduits: Set<String> = []
        var climbPaths: [SWMMRawClimbPath] = []
        var pathCounter = 0

        func tracePath(startConduit: SWMMConduit) {
            var ids: [String] = []
            var totalLen = 0.0
            var totalRise = 0.0
            let startNode = startConduit.fromNode
            var cur: SWMMConduit? = startConduit
            var endNode = startConduit.toNode
            while let c = cur, !visitedConduits.contains(c.id) {
                visitedConduits.insert(c.id)
                ids.append(c.id)
                totalLen += c.length * lenToM
                if let g1 = rawG[c.fromNode], let g2 = rawG[c.toNode] {
                    totalRise += max(0.0, g2 - g1)
                }
                endNode = c.toNode
                cur = (climbingOutByNode[c.toNode] ?? []).first(where: { !visitedConduits.contains($0.id) })
            }
            guard !ids.isEmpty else { return }
            pathCounter += 1
            climbPaths.append(SWMMRawClimbPath(
                pathID: "CLIMB-\(pathCounter)",
                conduitIDs: ids,
                startNode: startNode,
                endNode: endNode,
                climbingLength: (totalLen * 10.0).rounded() / 10.0,
                totalRawRise: (totalRise * 100.0).rounded() / 100.0
            ))
        }

        for c in model.conduits where climbingSet.contains(c.id) && (climbingInCount[c.fromNode] ?? 0) == 0 {
            if !visitedConduits.contains(c.id) { tracePath(startConduit: c) }
        }
        for c in model.conduits where climbingSet.contains(c.id) && !visitedConduits.contains(c.id) {
            tracePath(startConduit: c)
        }

        // Basin detection: non-outfall nodes whose raw ground is strictly lower than ALL connected neighbors
        var basins: [SWMMRawTerrainBasin] = []
        for nid in model.allNodeIDs where !outfallIDs.contains(nid) {
            guard let g = rawG[nid], let nbrs = neighbors[nid], !nbrs.isEmpty else { continue }
            var lowestNbrID: String? = nil
            var lowestNbrG = Double.infinity
            for nb in nbrs {
                if let ng = rawG[nb], ng < lowestNbrG {
                    lowestNbrG = ng
                    lowestNbrID = nb
                }
            }
            if let lID = lowestNbrID, g < lowestNbrG - 1e-3 {
                basins.append(SWMMRawTerrainBasin(
                    nodeID: nid,
                    groundRaw: (g * 100.0).rounded() / 100.0,
                    lowestNeighborID: lID,
                    lowestNeighborGroundRaw: (lowestNbrG * 100.0).rounded() / 100.0,
                    depthBelowLowestNeighbor: ((lowestNbrG - g) * 100.0).rounded() / 100.0
                ))
            }
        }

        return (climbingIDs, (climbingLenM * 10.0).rounded() / 10.0, climbPaths, basins)
    }

    // MARK: - SWMM Standard Compliance & Terrain QA Engine

    /// Comprehensive post-simulation & terrain compliance audit for SWMM 5.2.4 networks.
    public func reviewSWMMCompliance(
        model: SWMMModel,
        results: SWMMSimulationResults?,
        standard: DesignStandard = .ilbank,
        period: Int = 0,
        designResult: SWMMAutoDesignResult? = nil
    ) -> SWMMComplianceReport {
        let criteria = standard.criteria
        let isSI = model.options.flowUnits.isSI
        let lenToM = isSI ? 1.0 : 0.3048
        let velToMS = isSI ? 1.0 : 0.3048

        var invMap: [String: Double] = [:]
        var rimMap: [String: Double] = [:]
        var rawGroundMap: [String: Double] = [:]
        var designGroundMap: [String: Double] = [:]
        var depthMap: [String: Double] = [:]
        for j in model.junctions {
            invMap[j.id] = j.invertElev * lenToM
            depthMap[j.id] = j.maxDepth * lenToM
            rimMap[j.id] = (j.invertElev + j.maxDepth) * lenToM
            rawGroundMap[j.id] = j.effectiveGroundRaw * lenToM
            designGroundMap[j.id] = j.effectiveGroundDesign * lenToM
        }
        for o in model.outfalls {
            invMap[o.id] = o.invertElev * lenToM
            depthMap[o.id] = 2.5
            rimMap[o.id] = o.invertElev * lenToM + 2.5
            rawGroundMap[o.id] = o.effectiveGroundRaw * lenToM
            designGroundMap[o.id] = o.effectiveGroundDesign * lenToM
        }
        for s in model.storages {
            invMap[s.id] = s.invertElev * lenToM
            depthMap[s.id] = s.maxDepth * lenToM
            rimMap[s.id] = (s.invertElev + s.maxDepth) * lenToM
            rawGroundMap[s.id] = s.effectiveGroundRaw * lenToM
            designGroundMap[s.id] = s.effectiveGroundDesign * lenToM
        }

        // Part A8: Check whole-meter elevation resolution on GROUND LEVELS (groundRaw ?? rimElev), NOT inverts
        let isWholeMeterResolution: Bool = !model.junctions.isEmpty && model.junctions.allSatisfy { j in
            let gM = j.effectiveGroundRaw * lenToM
            return abs(gM - gM.rounded()) < 1e-3
        }

        var uphillConduits: [String] = []
        var uphillByDesignGround: [String] = []
        var subSegmentGroundNoise: [String] = []
        var uphillLengthM = 0.0
        var terrainJumpConduits: [String] = []
        var lowVelocityIDs: [String] = []
        var lowVelocityFindings: [SWMMLowVelocityFinding] = []
        var highVelocityIDs: [String] = []
        var highFullnessIDs: [String] = []
        var shallowCoverIDs: [String] = []
        var shallowPipeCoverIDs: [String] = []
        var deepManholeIDs: [String] = []
        var depthCapClampedIDs: [String] = []
        var undersizedDiamIDs: [String] = []
        var oversizedDiamIDs: [String] = []
        var reverseFlowIDs: [String] = []
        var adverseSlopeIDs: [String] = []
        var flatSlopeIDs: [String] = []
        var steepSlopeIDs: [String] = []
        var excessSpacingIDs: [String] = []
        var totalLengthM = 0.0
        var maxManholeDepthM = 0.0

        for j in model.junctions {
            let dM = j.maxDepth * lenToM
            maxManholeDepthM = max(maxManholeDepthM, dM)
            if dM > criteria.maxManholeDepthM + 0.05 {
                deepManholeIDs.append(j.id)
            }
            if dM >= criteria.maxManholeDepthM - 0.02 {
                depthCapClampedIDs.append(j.id)
            }
            if dM > 0 && dM < criteria.minCoverDepthM - 0.05 {
                shallowCoverIDs.append(j.id)
            }
        }

        let resM = model.elevationResolutionMeters
        var hasBelowResConduit = false

        for c in model.conduits {
            let lenM = c.length * lenToM
            totalLengthM += lenM
            if c.shape == .forceMain {
                continue // Pressurized force mains are audited under Lift Stations (T5)
            }
            if resM > 0 && lenM > 0 && lenM < resM {
                hasBelowResConduit = true
            }
            let diamM = c.geom1 * lenToM
            let diamMM = diamM * 1000.0
            let isLateral = c.id.hasPrefix("L-")

            if !isLateral && diamMM < criteria.minSewerMainMM - 1.0 {
                undersizedDiamIDs.append(c.id)
            }

            let maxSpaceM = criteria.maxManholeSpacingMeters(diameterMeters: diamM)
            if !isLateral && c.id != "C-OUT" && lenM > maxSpaceM * 1.05 {
                excessSpacingIDs.append(c.id)
            }

            if let g1 = rimMap[c.fromNode], let g2 = rimMap[c.toNode] {
                if g2 > g1 + 0.5 {
                    uphillConduits.append(c.id)
                    uphillLengthM += lenM
                }
            }
            if let gd1 = designGroundMap[c.fromNode], let gd2 = designGroundMap[c.toNode] {
                if gd2 > gd1 + 0.5 {
                    uphillByDesignGround.append(c.id)
                }
                if (c.fromNode.hasPrefix("MH-") || c.toNode.hasPrefix("MH-")) && gd2 > gd1 + 0.05 {
                    subSegmentGroundNoise.append(c.id)
                }
            }
            if let r1 = rawGroundMap[c.fromNode], let r2 = rawGroundMap[c.toNode] {
                if abs(r2 - r1) > 3.0 {
                    terrainJumpConduits.append(c.id)
                }
            }

            if let z1 = invMap[c.fromNode], let z2 = invMap[c.toNode], lenM > 0 {
                let inZ = z1 + c.inOffset * lenToM
                let outZ = z2 + c.outOffset * lenToM
                let slope = (inZ - outZ) / lenM
                let (minS, maxS) = criteria.sewerSlopeLimits(diameterMeters: diamM)
                if slope < -1e-6 {
                    adverseSlopeIDs.append(c.id)
                } else if slope < minS - 1e-5 {
                    flatSlopeIDs.append(c.id)
                } else if slope > max(maxS, 0.15) {
                    steepSlopeIDs.append(c.id)
                }
                // T6: Pipe crown cover check at both inlet and outlet ends
                if let r1 = rimMap[c.fromNode], let r2 = rimMap[c.toNode] {
                    let inCover = r1 - (inZ + diamM)
                    let outCover = r2 - (outZ + diamM)
                    if min(inCover, outCover) < criteria.minCoverDepthM - 0.05 {
                        shallowPipeCoverIDs.append(c.id)
                    }
                }
            }

            if let sim = results, sim.succeeded {
                let pCount = max(1, sim.periodCount)
                var peakV = 0.0
                var peakCap = 0.0
                var peakQ = 0.0
                var flowAtPeakV = 0.0
                var hasReverse = false
                for p in 0..<pCount {
                    let vRaw = sim.linkValue(id: c.id, parameter: .velocity, period: p) ?? 0
                    let vMS = abs(vRaw) * velToMS
                    let qRaw = sim.linkValue(id: c.id, parameter: .flow, period: p) ?? 0
                    if vMS >= peakV {
                        peakV = vMS
                        flowAtPeakV = qRaw
                    }
                    if let cap = sim.linkValue(id: c.id, parameter: .capacity, period: p) { peakCap = max(peakCap, cap) }
                    peakQ = max(peakQ, abs(qRaw))
                    if qRaw < -1e-4 { hasReverse = true }
                }
                if hasReverse {
                    reverseFlowIDs.append(c.id)
                }
                if peakQ > 1e-4 && peakV < criteria.minSewerVelocityMS - 1e-3 {
                    lowVelocityIDs.append(c.id)
                    lowVelocityFindings.append(SWMMLowVelocityFinding(
                        conduitID: c.id,
                        peakVelocityMS: (peakV * 1000.0).rounded() / 1000.0,
                        flowAtPeak: (flowAtPeakV * 1000.0).rounded() / 1000.0,
                        flowUnits: model.options.flowUnits.flowLabel
                    ))
                }
                if peakV > criteria.maxSewerVelocityMS + 1e-3 {
                    highVelocityIDs.append(c.id)
                }
                if peakCap > criteria.maxSewerFullness + 1e-3 {
                    highFullnessIDs.append(c.id)
                }
                if !isLateral && diamMM > criteria.minSewerMainMM + 1.0 && peakCap < 0.20 {
                    oversizedDiamIDs.append(c.id)
                }
            }
        }

        // Parse WARNING / ERROR lines, continuity shares, and worst continuity nodes directly from raw SWMM status report
        var reportWarnings: [String] = []
        var reportErrors: [String] = []
        var floodSharePct: Double? = nil
        var outfallSharePct: Double? = nil
        var worstNodes: [SWMMNodeContinuityError] = []

        if let raw = results?.statusReport {
            let lines = raw.components(separatedBy: .newlines)
            var inFlowRouting = false
            var inHighestContinuity = false
            var totalInflowVol = 0.0
            var floodingVol = 0.0
            var outfallVol = 0.0

            for line in lines {
                let trimmed = line.trimmingCharacters(in: .whitespaces)
                if trimmed.hasPrefix("WARNING ") || trimmed.contains("WARNING 0") || trimmed.contains("WARNING 1") {
                    reportWarnings.append(trimmed)
                } else if trimmed.hasPrefix("ERROR ") {
                    reportErrors.append(trimmed)
                }

                if trimmed.contains("Flow Routing Continuity") {
                    inFlowRouting = true
                    inHighestContinuity = false
                    continue
                }
                if trimmed.contains("Highest Continuity Errors") {
                    inHighestContinuity = true
                    inFlowRouting = false
                    continue
                }
                if trimmed.hasPrefix("***") || trimmed.hasPrefix("Time-Step") || trimmed.hasPrefix("Routing Time") || trimmed.hasPrefix("Node Depth") {
                    if inFlowRouting && !trimmed.contains("Flow Routing Continuity") { inFlowRouting = false }
                    if inHighestContinuity && !trimmed.contains("Highest Continuity Errors") { inHighestContinuity = false }
                }

                if inFlowRouting {
                    let parts = trimmed.split(whereSeparator: { $0.isWhitespace }).map(String.init)
                    if let val = parts.last.flatMap(Double.init) {
                        if trimmed.hasPrefix("Dry Weather Inflow") || trimmed.hasPrefix("Wet Weather Inflow") || trimmed.hasPrefix("External Inflow") || trimmed.hasPrefix("Groundwater Inflow") || trimmed.hasPrefix("RDII Inflow") {
                            totalInflowVol += max(0.0, val)
                        } else if trimmed.hasPrefix("Flooding Loss") {
                            floodingVol = max(0.0, val)
                        } else if trimmed.hasPrefix("External Outflow") {
                            outfallVol = max(0.0, val)
                        }
                    }
                } else if inHighestContinuity {
                    if trimmed.hasPrefix("Node ") {
                        let tokens = trimmed.split(whereSeparator: { $0.isWhitespace }).map(String.init)
                        if tokens.count >= 3 {
                            let nid = tokens[1]
                            let pctStr = tokens[2].replacingOccurrences(of: "(", with: "").replacingOccurrences(of: ")", with: "").replacingOccurrences(of: "%", with: "")
                            if let pct = Double(pctStr) {
                                worstNodes.append(SWMMNodeContinuityError(nodeID: nid, errorPct: pct))
                            }
                        }
                    }
                }
            }
            if totalInflowVol > 1e-6 {
                floodSharePct = ((floodingVol / totalInflowVol) * 1000.0).rounded() / 10.0
                outfallSharePct = ((outfallVol / totalInflowVol) * 1000.0).rounded() / 10.0
            }
        }

        let rawTerrain = Self.analyzeRawTerrainOrientation(model: model)
        let fitDevs = designResult?.groundFitDeviations ?? []
        let reviewNodes = fitDevs.filter(\.reviewRequired).map(\.nodeID)
        let aboveRawNodes = fitDevs.filter(\.pipeAboveRawTerrain).map(\.nodeID)
        let spatial = ElevationSpatialAnalysis.analyze(swmm: model)
        let elevMeta = model.elevationMetadata
        let effectiveWholeMeter = model.elevationProvenance.isEmpty ? isWholeMeterResolution : spatial.isWholeMeterFetched
        let effectiveBelowRes = spatial.isBelowSourceResolution
        let effectiveSource = elevMeta.sourceName != "Unknown" ? elevMeta.sourceName : model.elevationSource
        let effectiveRes = elevMeta.sourceResolutionMeters > 0 ? elevMeta.sourceResolutionMeters : model.elevationResolutionMeters

        return SWMMComplianceReport(
            standard: standard.rawValue,
            conduitCount: model.conduits.count,
            manholeCount: model.junctions.count,
            totalLengthMeters: (totalLengthM * 10).rounded() / 10.0,
            maxManholeDepthMeters: (maxManholeDepthM * 100).rounded() / 100.0,
            isWholeMeterElevationResolution: effectiveWholeMeter,
            uphillConduitIDs: uphillConduits,
            uphillByDesignGroundConduitIDs: uphillByDesignGround,
            subSegmentGroundNoiseConduitIDs: subSegmentGroundNoise,
            uphillLengthMeters: (uphillLengthM * 10).rounded() / 10.0,
            rawGroundClimbingConduitIDs: rawTerrain.climbingConduitIDs,
            rawGroundClimbingLengthMeters: rawTerrain.climbingLengthMeters,
            rawGroundClimbPaths: rawTerrain.climbPaths,
            rawTerrainBasins: rawTerrain.basins,
            terrainJumpConduitIDs: terrainJumpConduits,
            lowVelocityConduitIDs: lowVelocityIDs,
            lowVelocityFindings: lowVelocityFindings,
            highVelocityConduitIDs: highVelocityIDs,
            highFullnessConduitIDs: highFullnessIDs,
            shallowCoverManholeIDs: shallowCoverIDs,
            shallowPipeCoverConduitIDs: shallowPipeCoverIDs,
            deepManholeIDs: deepManholeIDs,
            depthCapClampedManholeIDs: depthCapClampedIDs,
            undersizedDiameterConduitIDs: undersizedDiamIDs,
            oversizedDiameterConduitIDs: oversizedDiamIDs,
            reverseFlowConduitIDs: reverseFlowIDs,
            adverseSlopeConduitIDs: adverseSlopeIDs,
            flatSlopeConduitIDs: flatSlopeIDs,
            steepSlopeConduitIDs: steepSlopeIDs,
            excessSpacingConduitIDs: excessSpacingIDs,
            swmmReportWarnings: reportWarnings,
            swmmReportErrors: reportErrors,
            floodVolumeShareOfInflow: floodSharePct,
            outfallShareOfInflow: outfallSharePct,
            continuityErrorWorstNodes: worstNodes,
            elevationSource: effectiveSource,
            elevationResolutionMeters: effectiveRes,
            elevationVerticalReference: elevMeta.verticalReference ?? "Unknown",
            elevationIsSurfaceModel: elevMeta.isSurfaceModel,
            medianNodeSpacingMeters: spatial.medianSpacingMeters.map { ($0 * 10.0).rounded() / 10.0 },
            belowElevationResolutionWarning: effectiveBelowRes,
            elevationOriginCounts: spatial.originCounts,
            failedFetchNodeIDs: elevMeta.failedFetches.map(\.nodeID),
            fetchFailures: elevMeta.failedFetches,
            manualOverwrittenNodeIDs: elevMeta.manualOverwrittenNodeIDs,
            derivedDataStatus: elevMeta.derivedDataStatus,
            derivedDataTimestamp: elevMeta.derivedDataTimestamp ?? "",
            infeasibleReaches: designResult?.infeasibleReaches ?? [],
            upsizeLog: designResult?.upsizeLog ?? [],
            downsizeLog: designResult?.downsizeLog ?? [],
            groundFitDeviations: fitDevs,
            maxSilentGroundFitDeviation: designResult?.maxSilentGroundFitDeviation,
            groundFitReviewRequiredCount: reviewNodes.count,
            groundFitReviewRequiredNodeIDs: reviewNodes,
            pipeAboveRawTerrainCount: aboveRawNodes.count,
            pipeAboveRawTerrainNodeIDs: aboveRawNodes,
            liftStations: model.liftStations.map { SWMMLiftStationEngine.reviewStation(record: $0, in: model, standard: standard).compliance }
        )
    }
}

public struct SWMMNodeContinuityError: Codable, Sendable, Hashable {
    public let nodeID: String
    public let errorPct: Double
}

public struct SWMMLowVelocityFinding: Codable, Sendable, Hashable {
    public let conduitID: String
    public let peakVelocityMS: Double
    public let flowAtPeak: Double
    public let flowUnits: String
}

public struct SWMMComplianceReport: Codable, Sendable {
    public let standard: String
    public let conduitCount: Int
    public let manholeCount: Int
    public let totalLengthMeters: Double
    public let maxManholeDepthMeters: Double
    public let isWholeMeterElevationResolution: Bool
    public let uphillConduitIDs: [String]
    public let uphillByDesignGroundConduitIDs: [String]
    public let subSegmentGroundNoiseConduitIDs: [String]
    public let uphillLengthMeters: Double
    public let rawGroundClimbingConduitIDs: [String]
    public let rawGroundClimbingLengthMeters: Double
    public let rawGroundClimbPaths: [SWMMRawClimbPath]
    public let rawTerrainBasins: [SWMMRawTerrainBasin]
    public let terrainJumpConduitIDs: [String]
    public let lowVelocityConduitIDs: [String]
    public let lowVelocityFindings: [SWMMLowVelocityFinding]
    public let highVelocityConduitIDs: [String]
    public let highFullnessConduitIDs: [String]
    public let shallowCoverManholeIDs: [String]
    public let shallowPipeCoverConduitIDs: [String]
    public let deepManholeIDs: [String]
    public let depthCapClampedManholeIDs: [String]
    public let undersizedDiameterConduitIDs: [String]
    public let oversizedDiameterConduitIDs: [String]
    public let reverseFlowConduitIDs: [String]
    public let adverseSlopeConduitIDs: [String]
    public let flatSlopeConduitIDs: [String]
    public let steepSlopeConduitIDs: [String]
    public let excessSpacingConduitIDs: [String]
    public let swmmReportWarnings: [String]
    public let swmmReportErrors: [String]
    public let floodVolumeShareOfInflow: Double?
    public let outfallShareOfInflow: Double?
    public let continuityErrorWorstNodes: [SWMMNodeContinuityError]
    public let elevationSource: String
    public let elevationResolutionMeters: Double
    public let elevationVerticalReference: String
    public let elevationIsSurfaceModel: Bool?
    public let medianNodeSpacingMeters: Double?
    public let belowElevationResolutionWarning: Bool
    public let elevationOriginCounts: [String: Int]
    public let failedFetchNodeIDs: [String]
    public let fetchFailures: [ElevationFetchFailure]
    public let manualOverwrittenNodeIDs: [String]
    public let derivedDataStatus: DerivedDataStatus
    public let derivedDataTimestamp: String
    public let infeasibleReaches: [SWMMInfeasibleReach]
    public let upsizeLog: [SWMMUpsizeLogEntry]
    public let downsizeLog: [SWMMUpsizeLogEntry]
    public let groundFitDeviations: [SWMMGroundFitDeviation]
    public let maxSilentGroundFitDeviation: Double?
    public let groundFitReviewRequiredCount: Int
    public let groundFitReviewRequiredNodeIDs: [String]
    public let pipeAboveRawTerrainCount: Int
    public let pipeAboveRawTerrainNodeIDs: [String]
    public let liftStations: [SWMMLiftStationComplianceEntry]

    public var totalViolationCount: Int {
        uphillConduitIDs.count + lowVelocityConduitIDs.count + highVelocityConduitIDs.count
            + highFullnessConduitIDs.count + shallowCoverManholeIDs.count + shallowPipeCoverConduitIDs.count
            + deepManholeIDs.count + undersizedDiameterConduitIDs.count + adverseSlopeConduitIDs.count
            + flatSlopeConduitIDs.count + steepSlopeConduitIDs.count + excessSpacingConduitIDs.count
    }
}

public struct EPANETComplianceReport: Codable, Sendable {
    public let standard: String
    public let flowUnits: String
    public let headlossFormula: String
    public let pressureUnit: String
    public let velocityUnit: String
    public let junctionCount: Int
    public let pipeCount: Int
    public let pumpCount: Int
    public let valveCount: Int
    public let tankCount: Int
    public let reservoirCount: Int
    public let totalLengthMeters: Double
    public let minOperatingPressureLimit: Double
    public let maxStaticPressureLimit: Double
    public let minVelocityLimit: Double
    public let maxVelocityLimit: Double
    public let minObservedPressure: Double?
    public let maxObservedPressure: Double?
    public let maxObservedVelocity: Double
    public let maxObservedUnitHeadloss: Double
    public let negativePressureNodeIDs: [String]
    public let isolatedNumericalZeroNodeIDs: [String]
    public let lowPressureNodeIDs: [String]
    public let highPressureNodeIDs: [String]
    public let highVelocityPipeIDs: [String]
    public let lowVelocityPipeIDs: [String]
    public let highHeadlossPipeIDs: [String]
    public let undersizedMainPipeIDs: [String]
    public let error220ValveIDs: [String]
    public let epanetReportWarnings: [String]
    public let epanetReportErrors: [String]
    public let upsizeLog: [EPANETPipeSizingLogEntry]
    public let downsizeLog: [EPANETPipeSizingLogEntry]
    public let appurtenancesAdded: [EPANETAppurtenanceLogEntry]
    public let residualViolations: [EPANETPressureViolation]
    public let elevationSource: String
    public let elevationResolutionMeters: Double
    public let elevationVerticalReference: String
    public let elevationIsSurfaceModel: Bool?
    public let medianNodeSpacingMeters: Double?
    public let belowElevationResolutionWarning: Bool
    public let isWholeMeterElevationResolution: Bool
    public let elevationOriginCounts: [String: Int]
    public let failedFetchNodeIDs: [String]
    public let fetchFailures: [ElevationFetchFailure]
    public let manualOverwrittenNodeIDs: [String]
    public let derivedDataStatus: DerivedDataStatus
    public let derivedDataTimestamp: String

    public var totalViolationCount: Int {
        negativePressureNodeIDs.count + lowPressureNodeIDs.count + highPressureNodeIDs.count
            + highVelocityPipeIDs.count + highHeadlossPipeIDs.count + undersizedMainPipeIDs.count
            + error220ValveIDs.count
    }
}
