import Foundation

// MARK: - Flow & Topology Tracing (EPANET + SWMM)

public enum TraceDirection: String, CaseIterable, Identifiable, Sendable {
    case upstream = "Upstream"
    case downstream = "Downstream"
    case connected = "Connected Zone"

    public var id: String { rawValue }
}

public struct NetworkTraceResult: Equatable, Sendable {
    public let direction: TraceDirection
    public let startID: String
    public let nodeIDs: Set<String>
    public let linkIDs: Set<String>

    public init(direction: TraceDirection, startID: String, nodeIDs: Set<String>, linkIDs: Set<String>) {
        self.direction = direction
        self.startID = startID
        self.nodeIDs = nodeIDs
        self.linkIDs = linkIDs
    }

    public var summary: String {
        "\(direction.rawValue) Trace from \(startID): \(nodeIDs.count) nodes, \(linkIDs.count) links"
    }
}

// MARK: - Shortest-Path HGL & Elevation Profile

public struct HGLProfilePoint: Identifiable, Hashable, Sendable {
    public let id: String
    public let nodeID: String
    public let distance: Double
    public let elevation: Double
    public let hgl: Double?
    public let egl: Double?
    public let crownElevation: Double?
    public let pipeCrownElevation: Double?
    public let lateralInflow: Double?
    public let totalInflow: Double?
    public let flooding: Double?
    public let isFlooded: Bool
    public let isSurcharged: Bool
    public let pollutantValues: [String: Double]

    public init(
        nodeID: String,
        distance: Double,
        elevation: Double,
        hgl: Double?,
        egl: Double? = nil,
        crownElevation: Double? = nil,
        pipeCrownElevation: Double? = nil,
        lateralInflow: Double? = nil,
        totalInflow: Double? = nil,
        flooding: Double? = nil,
        isFlooded: Bool = false,
        isSurcharged: Bool = false,
        pollutantValues: [String: Double] = [:]
    ) {
        self.id = "\(nodeID)-\(Int(distance * 100))"
        self.nodeID = nodeID
        self.distance = distance
        self.elevation = elevation
        self.hgl = hgl
        self.egl = egl
        self.crownElevation = crownElevation
        self.pipeCrownElevation = pipeCrownElevation
        self.lateralInflow = lateralInflow
        self.totalInflow = totalInflow
        self.flooding = flooding
        self.isFlooded = isFlooded
        self.isSurcharged = isSurcharged
        self.pollutantValues = pollutantValues
    }
}

public struct HGLProfileLinkSegment: Identifiable, Hashable, Sendable {
    public let id: String
    public let linkID: String
    public let fromNode: String
    public let toNode: String
    public let fromDistance: Double
    public let toDistance: Double
    public let fromInvert: Double
    public let toInvert: Double
    public let fromCrown: Double
    public let toCrown: Double
    public let diameter: Double
    public let flow: Double?
    public let velocity: Double?
    public let fullness: Double?
    public let pollutantValues: [String: Double]

    public init(
        linkID: String,
        fromNode: String,
        toNode: String,
        fromDistance: Double,
        toDistance: Double,
        fromInvert: Double,
        toInvert: Double,
        fromCrown: Double,
        toCrown: Double,
        diameter: Double,
        flow: Double? = nil,
        velocity: Double? = nil,
        fullness: Double? = nil,
        pollutantValues: [String: Double] = [:]
    ) {
        self.id = "\(linkID)-\(Int(fromDistance * 10))"
        self.linkID = linkID
        self.fromNode = fromNode
        self.toNode = toNode
        self.fromDistance = fromDistance
        self.toDistance = toDistance
        self.fromInvert = fromInvert
        self.toInvert = toInvert
        self.fromCrown = fromCrown
        self.toCrown = toCrown
        self.diameter = diameter
        self.flow = flow
        self.velocity = velocity
        self.fullness = fullness
        self.pollutantValues = pollutantValues
    }
}

public struct HGLProfilePath: Sendable {
    public let nodeIDs: [String]
    public let linkIDs: [String]
    public let totalLength: Double
    public let points: [HGLProfilePoint]
    public let segments: [HGLProfileLinkSegment]
    public let pollutantNames: [String]
    public let pollutantUnits: [String]

    public init(
        nodeIDs: [String],
        linkIDs: [String],
        totalLength: Double,
        points: [HGLProfilePoint],
        segments: [HGLProfileLinkSegment] = [],
        pollutantNames: [String] = [],
        pollutantUnits: [String] = []
    ) {
        self.nodeIDs = nodeIDs
        self.linkIDs = linkIDs
        self.totalLength = totalLength
        self.points = points
        self.segments = segments
        self.pollutantNames = pollutantNames
        self.pollutantUnits = pollutantUnits
    }
}

// MARK: - Standard Pipe / Conduit Material Library

public struct PipeMaterialPreset: Identifiable, Hashable, Sendable {
    public let id: String
    public let name: String
    public let hazenWilliamsC: Double
    public let darcyWeisbachMm: Double
    public let manningN: Double

    public init(name: String, hazenWilliamsC: Double, darcyWeisbachMm: Double, manningN: Double) {
        self.id = name
        self.name = name
        self.hazenWilliamsC = hazenWilliamsC
        self.darcyWeisbachMm = darcyWeisbachMm
        self.manningN = manningN
    }

    public func epanetRoughness(for formula: HeadlossFormula, isSI: Bool) -> Double {
        switch formula {
        case .hw: return hazenWilliamsC
        case .dw: return isSI ? darcyWeisbachMm : (darcyWeisbachMm / 304.8) * 1000.0 // millifeet in US units
        case .cm: return manningN
        }
    }

    public static let epanetPresets: [PipeMaterialPreset] = [
        PipeMaterialPreset(name: "PVC / HDPE", hazenWilliamsC: 150, darcyWeisbachMm: 0.0015, manningN: 0.009),
        PipeMaterialPreset(name: "Ductile Iron (Cement-Lined)", hazenWilliamsC: 140, darcyWeisbachMm: 0.03, manningN: 0.011),
        PipeMaterialPreset(name: "Ductile Iron (Unlined)", hazenWilliamsC: 130, darcyWeisbachMm: 0.25, manningN: 0.013),
        PipeMaterialPreset(name: "Steel (New Welded)", hazenWilliamsC: 130, darcyWeisbachMm: 0.045, manningN: 0.012),
        PipeMaterialPreset(name: "Concrete (Smooth)", hazenWilliamsC: 130, darcyWeisbachMm: 0.3, manningN: 0.013),
        PipeMaterialPreset(name: "Cast Iron (New)", hazenWilliamsC: 130, darcyWeisbachMm: 0.26, manningN: 0.013),
        PipeMaterialPreset(name: "Cast Iron (20+ yrs)", hazenWilliamsC: 100, darcyWeisbachMm: 1.5, manningN: 0.015),
        PipeMaterialPreset(name: "Galvanized Iron", hazenWilliamsC: 120, darcyWeisbachMm: 0.15, manningN: 0.014),
        PipeMaterialPreset(name: "Asbestos Cement", hazenWilliamsC: 140, darcyWeisbachMm: 0.025, manningN: 0.011)
    ]

    public static let swmmPresets: [PipeMaterialPreset] = [
        PipeMaterialPreset(name: "PVC / HDPE Sewer", hazenWilliamsC: 150, darcyWeisbachMm: 0.0015, manningN: 0.010),
        PipeMaterialPreset(name: "Concrete Pipe (Smooth)", hazenWilliamsC: 130, darcyWeisbachMm: 0.3, manningN: 0.013),
        PipeMaterialPreset(name: "Concrete Pipe (Rough)", hazenWilliamsC: 110, darcyWeisbachMm: 1.5, manningN: 0.015),
        PipeMaterialPreset(name: "Vitrified Clay Pipe", hazenWilliamsC: 130, darcyWeisbachMm: 0.3, manningN: 0.013),
        PipeMaterialPreset(name: "Corrugated Metal (CMP)", hazenWilliamsC: 90, darcyWeisbachMm: 3.0, manningN: 0.024),
        PipeMaterialPreset(name: "Ductile Iron", hazenWilliamsC: 130, darcyWeisbachMm: 0.25, manningN: 0.013),
        PipeMaterialPreset(name: "Brick Sewer", hazenWilliamsC: 100, darcyWeisbachMm: 2.0, manningN: 0.016),
        PipeMaterialPreset(name: "Earth Channel (Clean)", hazenWilliamsC: 80, darcyWeisbachMm: 5.0, manningN: 0.025)
    ]
}

// MARK: - NetworkTracer (EPANET & SWMM)

public struct NetworkTracer: Sendable {
    public init() {}

    private struct GraphEdge {
        let linkID: String
        let from: String
        let to: String
        let length: Double
        let isClosed: Bool
        /// Signed flow from `from` -> `to`. Nil if unsimulated.
        let flow: Double?
    }

    // MARK: - EPANET Trace

    public func trace(
        model: NetworkModel,
        results: SimulationResults?,
        period: Int,
        startNodeID: String? = nil,
        startLinkID: String? = nil,
        direction: TraceDirection
    ) -> NetworkTraceResult {
        var edges: [GraphEdge] = []
        let hasSim = (results?.succeeded == true)

        for p in model.pipes {
            let flow = hasSim ? results?.linkValue(id: p.id, parameter: .flow, period: period, model: model) : nil
            let closed = p.initialStatus == .closed || (hasSim && isLinkClosed(results!, linkID: p.id, period: period))
            edges.append(GraphEdge(linkID: p.id, from: p.startNode, to: p.endNode, length: p.length, isClosed: closed, flow: flow))
        }
        for p in model.pumps {
            let flow = hasSim ? results?.linkValue(id: p.id, parameter: .flow, period: period, model: model) : nil
            let closed = p.initialStatus.uppercased() == "CLOSED" || (hasSim && isLinkClosed(results!, linkID: p.id, period: period))
            edges.append(GraphEdge(linkID: p.id, from: p.startNode, to: p.endNode, length: 1.0, isClosed: closed, flow: flow))
        }
        for v in model.valves {
            let flow = hasSim ? results?.linkValue(id: v.id, parameter: .flow, period: period, model: model) : nil
            let closed = v.fixedStatus == .closed || (hasSim && isLinkClosed(results!, linkID: v.id, period: period))
            edges.append(GraphEdge(linkID: v.id, from: v.startNode, to: v.endNode, length: 1.0, isClosed: closed, flow: flow))
        }

        return executeTrace(
            edges: edges,
            startNodeID: startNodeID,
            startLinkID: startLinkID,
            direction: direction
        )
    }

    // MARK: - SWMM Trace

    public func trace(
        swmmModel model: SWMMModel,
        results: SWMMSimulationResults?,
        period: Int,
        startNodeID: String? = nil,
        startLinkID: String? = nil,
        direction: TraceDirection
    ) -> NetworkTraceResult {
        var edges: [GraphEdge] = []
        let hasSim = (results?.succeeded == true)

        for c in model.conduits {
            let flow = hasSim ? results?.linkValue(id: c.id, parameter: .flow, period: period) : nil
            edges.append(GraphEdge(linkID: c.id, from: c.fromNode, to: c.toNode, length: c.length, isClosed: false, flow: flow))
        }
        for p in model.pumps {
            let flow = hasSim ? results?.linkValue(id: p.id, parameter: .flow, period: period) : nil
            edges.append(GraphEdge(linkID: p.id, from: p.fromNode, to: p.toNode, length: 1.0, isClosed: p.initialStatus.uppercased() == "OFF", flow: flow))
        }
        for o in model.orifices {
            let flow = hasSim ? results?.linkValue(id: o.id, parameter: .flow, period: period) : nil
            edges.append(GraphEdge(linkID: o.id, from: o.fromNode, to: o.toNode, length: 1.0, isClosed: false, flow: flow))
        }
        for w in model.weirs {
            let flow = hasSim ? results?.linkValue(id: w.id, parameter: .flow, period: period) : nil
            edges.append(GraphEdge(linkID: w.id, from: w.fromNode, to: w.toNode, length: 1.0, isClosed: false, flow: flow))
        }

        return executeTrace(
            edges: edges,
            startNodeID: startNodeID,
            startLinkID: startLinkID,
            direction: direction
        )
    }

    private func executeTrace(
        edges: [GraphEdge],
        startNodeID: String?,
        startLinkID: String?,
        direction: TraceDirection
    ) -> NetworkTraceResult {
        let startLabel = startNodeID ?? startLinkID ?? ""
        var adj: [String: [GraphEdge]] = [:]
        var edgeByID: [String: GraphEdge] = [:]
        for e in edges {
            adj[e.from, default: []].append(e)
            adj[e.to, default: []].append(e)
            edgeByID[e.linkID] = e
        }

        var visitedNodes: Set<String> = []
        var visitedLinks: Set<String> = []
        var queue: [String] = []

        if let nid = startNodeID {
            visitedNodes.insert(nid)
            queue.append(nid)
        } else if let lid = startLinkID, let e = edgeByID[lid] {
            visitedLinks.insert(lid)
            switch direction {
            case .connected:
                visitedNodes.insert(e.from); visitedNodes.insert(e.to)
                queue.append(e.from); queue.append(e.to)
            case .downstream:
                let target = downstreamNode(of: e)
                if let t = target { visitedNodes.insert(t); queue.append(t) }
            case .upstream:
                let source = upstreamNode(of: e)
                if let s = source { visitedNodes.insert(s); queue.append(s) }
            }
        }

        while !queue.isEmpty {
            let curr = queue.removeFirst()
            for e in adj[curr] ?? [] {
                if e.isClosed { continue }
                let next: String?
                switch direction {
                case .connected:
                    next = (e.from == curr) ? e.to : e.from
                case .downstream:
                    if let src = upstreamNode(of: e), let dst = downstreamNode(of: e), src == curr {
                        next = dst
                    } else {
                        next = nil
                    }
                case .upstream:
                    if let src = upstreamNode(of: e), let dst = downstreamNode(of: e), dst == curr {
                        next = src
                    } else {
                        next = nil
                    }
                }
                if let n = next {
                    visitedLinks.insert(e.linkID)
                    if visitedNodes.insert(n).inserted {
                        queue.append(n)
                    }
                }
            }
        }

        return NetworkTraceResult(direction: direction, startID: startLabel, nodeIDs: visitedNodes, linkIDs: visitedLinks)
    }

    private func downstreamNode(of e: GraphEdge) -> String? {
        if let f = e.flow {
            if abs(f) < 1e-6 { return nil }
            return f > 0 ? e.to : e.from
        }
        return e.to
    }

    private func upstreamNode(of e: GraphEdge) -> String? {
        if let f = e.flow {
            if abs(f) < 1e-6 { return nil }
            return f > 0 ? e.from : e.to
        }
        return e.from
    }

    private func isLinkClosed(_ results: SimulationResults, linkID: String, period: Int) -> Bool {
        guard period >= 0, period < results.periodCount, let idx = results.linkIndex[linkID] else { return false }
        return results.linkStatus[period][idx] == 0
    }

    // MARK: - Shortest-Path HGL Profile (EPANET)

    public func shortestPathProfile(
        model: NetworkModel,
        results: SimulationResults?,
        period: Int,
        from startID: String,
        to endID: String
    ) -> HGLProfilePath? {
        var adj: [String: [(to: String, linkID: String, length: Double)]] = [:]
        for p in model.pipes {
            let len = max(0.01, p.length)
            adj[p.startNode, default: []].append((p.endNode, p.id, len))
            adj[p.endNode, default: []].append((p.startNode, p.id, len))
        }
        for p in model.pumps {
            adj[p.startNode, default: []].append((p.endNode, p.id, 1.0))
            adj[p.endNode, default: []].append((p.startNode, p.id, 1.0))
        }
        for v in model.valves {
            adj[v.startNode, default: []].append((v.endNode, v.id, 1.0))
            adj[v.endNode, default: []].append((v.startNode, v.id, 1.0))
        }

        guard let (nodes, links, cumDist) = dijkstra(adj: adj, from: startID, to: endID) else { return nil }

        var elevMap: [String: Double] = [:]
        for j in model.junctions { elevMap[j.id] = j.elevation }
        for r in model.reservoirs { elevMap[r.id] = r.totalHead }
        for t in model.tanks { elevMap[t.id] = t.elevation }

        var pts: [HGLProfilePoint] = []
        for (i, nid) in nodes.enumerated() {
            let elev = elevMap[nid] ?? 0
            let head = (results?.succeeded == true)
                ? results?.nodeValue(id: nid, parameter: .head, period: period, model: model)
                : nil
            pts.append(HGLProfilePoint(nodeID: nid, distance: cumDist[i], elevation: elev, hgl: head))
        }
        return HGLProfilePath(nodeIDs: nodes, linkIDs: links, totalLength: cumDist.last ?? 0, points: pts)
    }

    // MARK: - Shortest-Path HGL Profile (SWMM)

    public func shortestPathProfile(
        swmmModel model: SWMMModel,
        results: SWMMSimulationResults?,
        period: Int,
        from startID: String,
        to endID: String
    ) -> HGLProfilePath? {
        var adj: [String: [(to: String, linkID: String, length: Double)]] = [:]
        var maxGeomAtNode: [String: Double] = [:]

        for c in model.conduits {
            let len = max(0.01, c.length)
            adj[c.fromNode, default: []].append((c.toNode, c.id, len))
            adj[c.toNode, default: []].append((c.fromNode, c.id, len))
            maxGeomAtNode[c.fromNode] = max(maxGeomAtNode[c.fromNode] ?? 0, c.geom1)
            maxGeomAtNode[c.toNode] = max(maxGeomAtNode[c.toNode] ?? 0, c.geom1)
        }
        for p in model.pumps {
            adj[p.fromNode, default: []].append((p.toNode, p.id, 1.0))
            adj[p.toNode, default: []].append((p.fromNode, p.id, 1.0))
        }
        for o in model.orifices {
            adj[o.fromNode, default: []].append((o.toNode, o.id, 1.0))
            adj[o.toNode, default: []].append((o.fromNode, o.id, 1.0))
        }
        for w in model.weirs {
            adj[w.fromNode, default: []].append((w.toNode, w.id, 1.0))
            adj[w.toNode, default: []].append((w.fromNode, w.id, 1.0))
        }

        guard let (nodes, links, cumDist) = dijkstra(adj: adj, from: startID, to: endID) else { return nil }

        var elevMap: [String: Double] = [:]
        var rimMap: [String: Double] = [:]
        for j in model.junctions {
            elevMap[j.id] = j.invertElev
            rimMap[j.id] = j.invertElev + j.maxDepth
        }
        for o in model.outfalls {
            elevMap[o.id] = o.invertElev
            rimMap[o.id] = o.invertElev + (maxGeomAtNode[o.id] ?? 0.5)
        }
        for s in model.storages {
            elevMap[s.id] = s.invertElev
            rimMap[s.id] = s.invertElev + s.maxDepth
        }

        let conduitByID = Dictionary(uniqueKeysWithValues: model.conduits.map { ($0.id, $0) })
        let hasSim = (results?.succeeded == true)
        let g = model.options.flowUnits.isSI ? 9.80665 : 32.174
        let pNames = hasSim ? (results?.pollutantNames ?? []) : []
        let pUnits = hasSim ? (results?.pollutantUnits ?? []) : []

        var segments: [HGLProfileLinkSegment] = []
        segments.reserveCapacity(links.count)
        var nodeVelocityAccum: [Int: [Double]] = [:]
        var nodePipeCrown: [Int: Double] = [:]

        for (i, lid) in links.enumerated() {
            let u = nodes[i]
            let v = nodes[i + 1]
            let d1 = cumDist[i]
            let d2 = cumDist[i + 1]
            let z1Base = elevMap[u] ?? 0
            let z2Base = elevMap[v] ?? 0
            var fromInv = z1Base
            var toInv = z2Base
            var diam = 0.3
            if let c = conduitByID[lid] {
                diam = max(0.05, c.geom1)
                if c.fromNode == u && c.toNode == v {
                    fromInv = z1Base + c.inOffset
                    toInv = z2Base + c.outOffset
                } else {
                    fromInv = z1Base + c.outOffset
                    toInv = z2Base + c.inOffset
                }
            }
            let fromCr = fromInv + diam
            let toCr = toInv + diam
            nodePipeCrown[i] = max(nodePipeCrown[i] ?? fromCr, fromCr)
            nodePipeCrown[i + 1] = max(nodePipeCrown[i + 1] ?? toCr, toCr)

            let flow = hasSim ? results?.linkValue(id: lid, parameter: .flow, period: period) : nil
            let vel = hasSim ? results?.linkValue(id: lid, parameter: .velocity, period: period) : nil
            let full = hasSim ? results?.linkValue(id: lid, parameter: .capacity, period: period) : nil
            if let velVal = vel, velVal.isFinite {
                nodeVelocityAccum[i, default: []].append(abs(velVal))
                nodeVelocityAccum[i + 1, default: []].append(abs(velVal))
            }
            var linkPolls: [String: Double] = [:]
            if hasSim, let res = results {
                for (qIdx, qName) in pNames.enumerated() {
                    if let val = res.linkPollutantValue(id: lid, pollutantIndex: qIdx, period: period) {
                        linkPolls[qName] = val
                    }
                }
            }
            segments.append(HGLProfileLinkSegment(
                linkID: lid,
                fromNode: u,
                toNode: v,
                fromDistance: d1,
                toDistance: d2,
                fromInvert: fromInv,
                toInvert: toInv,
                fromCrown: fromCr,
                toCrown: toCr,
                diameter: diam,
                flow: flow,
                velocity: vel,
                fullness: full,
                pollutantValues: linkPolls
            ))
        }

        var pts: [HGLProfilePoint] = []
        pts.reserveCapacity(nodes.count)
        for (i, nid) in nodes.enumerated() {
            let elev = elevMap[nid] ?? 0
            let rim = rimMap[nid]
            let head = hasSim ? results?.nodeValue(id: nid, parameter: .head, period: period) : nil
            let latInflow = hasSim ? results?.nodeValue(id: nid, parameter: .lateralInflow, period: period) : nil
            let totInflow = hasSim ? results?.nodeValue(id: nid, parameter: .inflow, period: period) : nil
            let flood = hasSim ? results?.nodeValue(id: nid, parameter: .flooding, period: period) : nil
            let pipeCrown = nodePipeCrown[i] ?? (elev + (maxGeomAtNode[nid] ?? 0.3))

            let eglVal: Double?
            if let h = head {
                let vels = nodeVelocityAccum[i] ?? []
                let vAvg = vels.isEmpty ? 0.0 : (vels.reduce(0, +) / Double(vels.count))
                eglVal = h + (vAvg * vAvg) / (2.0 * g)
            } else {
                eglVal = nil
            }

            let isFlooded = (flood ?? 0.0) > 1e-4 || (head != nil && rim != nil && head! >= rim! - 1e-3)
            let isSurcharged = head != nil && head! > pipeCrown + 1e-3

            var nodePolls: [String: Double] = [:]
            if hasSim, let res = results {
                for (qIdx, qName) in pNames.enumerated() {
                    if let val = res.nodePollutantValue(id: nid, pollutantIndex: qIdx, period: period) {
                        nodePolls[qName] = val
                    }
                }
            }

            pts.append(HGLProfilePoint(
                nodeID: nid,
                distance: cumDist[i],
                elevation: elev,
                hgl: head,
                egl: eglVal,
                crownElevation: rim,
                pipeCrownElevation: pipeCrown,
                lateralInflow: latInflow,
                totalInflow: totInflow,
                flooding: flood,
                isFlooded: isFlooded,
                isSurcharged: isSurcharged,
                pollutantValues: nodePolls
            ))
        }
        return HGLProfilePath(
            nodeIDs: nodes,
            linkIDs: links,
            totalLength: cumDist.last ?? 0,
            points: pts,
            segments: segments,
            pollutantNames: pNames,
            pollutantUnits: pUnits
        )
    }

    private func dijkstra(
        adj: [String: [(to: String, linkID: String, length: Double)]],
        from startID: String,
        to endID: String
    ) -> (nodes: [String], links: [String], distances: [Double])? {
        guard startID != endID else { return ([startID], [], [0.0]) }
        var dist: [String: Double] = [startID: 0.0]
        var prevNode: [String: String] = [:]
        var prevLink: [String: String] = [:]
        var unvisited: Set<String> = [startID]
        var visited: Set<String> = []

        while !unvisited.isEmpty {
            guard let curr = unvisited.min(by: { (dist[$0] ?? .infinity) < (dist[$1] ?? .infinity) }) else { break }
            unvisited.remove(curr)
            if curr == endID { break }
            visited.insert(curr)
            let dCurr = dist[curr] ?? .infinity

            for edge in adj[curr] ?? [] where !visited.contains(edge.to) {
                let alt = dCurr + edge.length
                if alt < (dist[edge.to] ?? .infinity) {
                    dist[edge.to] = alt
                    prevNode[edge.to] = curr
                    prevLink[edge.to] = edge.linkID
                    unvisited.insert(edge.to)
                }
            }
        }

        guard dist[endID] != nil else { return nil }
        var pathNodes: [String] = []
        var pathLinks: [String] = []
        var pathDists: [Double] = []
        var cur: String? = endID
        while let n = cur {
            pathNodes.append(n)
            pathDists.append(dist[n] ?? 0)
            if let l = prevLink[n] { pathLinks.append(l) }
            cur = prevNode[n]
        }
        pathNodes.reverse()
        pathLinks.reverse()
        pathDists.reverse()
        return (pathNodes, pathLinks, pathDists)
    }
}
