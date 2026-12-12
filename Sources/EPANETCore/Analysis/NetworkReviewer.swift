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

    public func review(model: NetworkModel, proximityTolerance: Double? = nil) -> NetworkReviewReport {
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

        // 5. Proximity anomalies (close nodes not directly connected)
        let tol = proximityTolerance ?? defaultProximityTolerance(bounds: model.computedBounds)
        let connectedPairs = Set(pairCounts.keys)
        issues.append(contentsOf: findProximityAnomalies(nodeIDs: model.allNodeIDs, coords: coords, connectedPairs: connectedPairs, tolerance: tol))

        // 6. Crossing links (without a shared junction)
        let polySpecs = links.map { ($0.id, $0.start, $0.end, $0.polyline) }
        issues.append(contentsOf: findCrossingLinks(links: polySpecs))

        return NetworkReviewReport(
            issues: sortIssues(issues),
            subnetworkCount: subnetworkCount,
            nodeCount: model.allNodeIDs.count,
            linkCount: model.allLinkIDs.count
        )
    }

    // MARK: - SWMM 5.2.4 Review

    public func review(swmmModel model: SWMMModel, proximityTolerance: Double? = nil) -> NetworkReviewReport {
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
            if let z1 = nodeInvert[c.fromNode], let z2 = nodeInvert[c.toNode] {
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
                            severity: .info,
                            category: .topology,
                            title: String(format: "Steep slope on conduit %@ (%.1f%%)", c.id, slopePct),
                            detail: String(format: "Slope %.1f%% exceeds 15%%. Consider adding a drop manhole to prevent supercritical scouring velocities.", slopePct),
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

        // 4. Proximity anomalies & crossing links
        let tol = proximityTolerance ?? defaultProximityTolerance(bounds: model.computedBounds)
        let connectedPairs = Set(pairCounts.keys)
        issues.append(contentsOf: findProximityAnomalies(nodeIDs: model.allNodeIDs, coords: coords, connectedPairs: connectedPairs, tolerance: tol))

        let polySpecs = links.map { ($0.id, $0.from, $0.to, $0.polyline) }
        issues.append(contentsOf: findCrossingLinks(links: polySpecs))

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

    // MARK: - SWMM Standard Compliance & Terrain QA Engine

    /// Comprehensive post-simulation & terrain compliance audit for SWMM 5.2.4 networks.
    public func reviewSWMMCompliance(
        model: SWMMModel,
        results: SWMMSimulationResults?,
        standard: DesignStandard = .ilbank,
        period: Int = 0
    ) -> SWMMComplianceReport {
        let criteria = standard.criteria
        let isSI = model.options.flowUnits.isSI
        let lenToM = isSI ? 1.0 : 0.3048
        let velToMS = isSI ? 1.0 : 0.3048

        var invMap: [String: Double] = [:]
        var rimMap: [String: Double] = [:]
        var depthMap: [String: Double] = [:]
        for j in model.junctions {
            invMap[j.id] = j.invertElev * lenToM
            depthMap[j.id] = j.maxDepth * lenToM
            rimMap[j.id] = (j.invertElev + j.maxDepth) * lenToM
        }
        for o in model.outfalls {
            invMap[o.id] = o.invertElev * lenToM
            depthMap[o.id] = 2.5
            rimMap[o.id] = o.invertElev * lenToM + 2.5
        }
        for s in model.storages {
            invMap[s.id] = s.invertElev * lenToM
            depthMap[s.id] = s.maxDepth * lenToM
            rimMap[s.id] = (s.invertElev + s.maxDepth) * lenToM
        }

        // Check whole-meter DEM elevation resolution
        let isWholeMeterResolution: Bool = !model.junctions.isEmpty && model.junctions.allSatisfy { j in
            let invM = j.invertElev * lenToM
            return abs(invM - invM.rounded()) < 1e-3
        }

        var uphillConduits: [String] = []
        var uphillLengthM = 0.0
        var terrainJumpConduits: [String] = []
        var lowVelocityIDs: [String] = []
        var highVelocityIDs: [String] = []
        var highFullnessIDs: [String] = []
        var shallowCoverIDs: [String] = []
        var deepManholeIDs: [String] = []
        var undersizedDiamIDs: [String] = []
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
            if dM > 0 && dM < criteria.minCoverDepthM - 0.05 {
                shallowCoverIDs.append(j.id)
            }
        }

        for c in model.conduits {
            let lenM = c.length * lenToM
            totalLengthM += lenM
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
                if abs(g2 - g1) > 3.0 {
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
            }

            if let sim = results, sim.succeeded {
                let pCount = max(1, sim.periodCount)
                var peakV = 0.0
                var peakCap = 0.0
                var peakQ = 0.0
                for p in 0..<pCount {
                    if let v = sim.linkValue(id: c.id, parameter: .velocity, period: p) { peakV = max(peakV, abs(v) * velToMS) }
                    if let cap = sim.linkValue(id: c.id, parameter: .capacity, period: p) { peakCap = max(peakCap, cap) }
                    if let q = sim.linkValue(id: c.id, parameter: .flow, period: p) { peakQ = max(peakQ, abs(q)) }
                }
                if peakQ > 1e-4 && peakV < criteria.minSewerVelocityMS - 1e-3 {
                    lowVelocityIDs.append(c.id)
                }
                if peakV > criteria.maxSewerVelocityMS + 1e-3 {
                    highVelocityIDs.append(c.id)
                }
                if peakCap > criteria.maxSewerFullness + 1e-3 {
                    highFullnessIDs.append(c.id)
                }
            }
        }

        // Parse WARNING / ERROR lines directly from the raw SWMM status report so diagnostics never contradict it
        var reportWarnings: [String] = []
        var reportErrors: [String] = []
        if let raw = results?.statusReport {
            for line in raw.components(separatedBy: .newlines) {
                let trimmed = line.trimmingCharacters(in: .whitespaces)
                if trimmed.hasPrefix("WARNING ") || trimmed.contains("WARNING 0") || trimmed.contains("WARNING 1") {
                    reportWarnings.append(trimmed)
                } else if trimmed.hasPrefix("ERROR ") {
                    reportErrors.append(trimmed)
                }
            }
        }

        return SWMMComplianceReport(
            standard: standard.rawValue,
            conduitCount: model.conduits.count,
            manholeCount: model.junctions.count,
            totalLengthMeters: (totalLengthM * 10).rounded() / 10.0,
            maxManholeDepthMeters: (maxManholeDepthM * 100).rounded() / 100.0,
            isWholeMeterElevationResolution: isWholeMeterResolution,
            uphillConduitIDs: uphillConduits,
            uphillLengthMeters: (uphillLengthM * 10).rounded() / 10.0,
            terrainJumpConduitIDs: terrainJumpConduits,
            lowVelocityConduitIDs: lowVelocityIDs,
            highVelocityConduitIDs: highVelocityIDs,
            highFullnessConduitIDs: highFullnessIDs,
            shallowCoverManholeIDs: shallowCoverIDs,
            deepManholeIDs: deepManholeIDs,
            undersizedDiameterConduitIDs: undersizedDiamIDs,
            adverseSlopeConduitIDs: adverseSlopeIDs,
            flatSlopeConduitIDs: flatSlopeIDs,
            steepSlopeConduitIDs: steepSlopeIDs,
            excessSpacingConduitIDs: excessSpacingIDs,
            swmmReportWarnings: reportWarnings,
            swmmReportErrors: reportErrors
        )
    }
}

public struct SWMMComplianceReport: Codable, Sendable {
    public let standard: String
    public let conduitCount: Int
    public let manholeCount: Int
    public let totalLengthMeters: Double
    public let maxManholeDepthMeters: Double
    public let isWholeMeterElevationResolution: Bool
    public let uphillConduitIDs: [String]
    public let uphillLengthMeters: Double
    public let terrainJumpConduitIDs: [String]
    public let lowVelocityConduitIDs: [String]
    public let highVelocityConduitIDs: [String]
    public let highFullnessConduitIDs: [String]
    public let shallowCoverManholeIDs: [String]
    public let deepManholeIDs: [String]
    public let undersizedDiameterConduitIDs: [String]
    public let adverseSlopeConduitIDs: [String]
    public let flatSlopeConduitIDs: [String]
    public let steepSlopeConduitIDs: [String]
    public let excessSpacingConduitIDs: [String]
    public let swmmReportWarnings: [String]
    public let swmmReportErrors: [String]

    public var totalViolationCount: Int {
        uphillConduitIDs.count + lowVelocityConduitIDs.count + highVelocityConduitIDs.count
            + highFullnessConduitIDs.count + shallowCoverManholeIDs.count + deepManholeIDs.count
            + undersizedDiameterConduitIDs.count + adverseSlopeConduitIDs.count + flatSlopeConduitIDs.count
            + steepSlopeConduitIDs.count + excessSpacingConduitIDs.count
    }
}
