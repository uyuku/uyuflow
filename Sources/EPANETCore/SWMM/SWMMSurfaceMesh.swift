import Foundation

// MARK: - OpenSWMM-Compatible 2D Surface Mesh Data Model

public struct SWMM2DVertex: Hashable, Codable, Sendable {
    public var x: Double
    public var y: Double
    public var z: Double
    public var tag: String

    public init(x: Double, y: Double, z: Double, tag: String = "") {
        self.x = x
        self.y = y
        self.z = z
        self.tag = tag
    }
}

public struct SWMM2DTriangle: Hashable, Codable, Sendable {
    public var v1: Int
    public var v2: Int
    public var v3: Int
    public var manningsN: Double
    public var tag: String

    public init(v1: Int, v2: Int, v3: Int, manningsN: Double = 0.025, tag: String = "") {
        self.v1 = v1
        self.v2 = v2
        self.v3 = v3
        self.manningsN = manningsN
        self.tag = tag
    }
}

public struct SWMM2DCoupling: Hashable, Codable, Sendable {
    public var targetIndex: Int
    public var targetTag: String
    public var nodeID: String
    public var cd: Double
    public var area: Double
    public var isTriangle: Bool

    public init(
        targetIndex: Int = -1,
        targetTag: String = "",
        nodeID: String,
        cd: Double = 0.65,
        area: Double = 2.0,
        isTriangle: Bool = false
    ) {
        self.targetIndex = targetIndex
        self.targetTag = targetTag
        self.nodeID = nodeID
        self.cd = cd
        self.area = area
        self.isTriangle = isTriangle
    }
}

public struct SWMM2DTriangleState: Sendable {
    public let index: Int
    public let p1: Point2D
    public let p2: Point2D
    public let p3: Point2D
    public let centroid: Point2D
    public let bedElev: Double
    public let depth: Double
    public let wse: Double
    public let vx: Double
    public let vy: Double
    public let speed: Double
    public let isCoupled: Bool
}

public struct SWMM2DMeshPreview: Sendable {
    public let triangles: [SWMM2DTriangleState]
    public let maxDepth: Double
    public let maxSpeed: Double
    public let wetCount: Int
    public let minBedElev: Double
    public let maxBedElev: Double

    /// Barycentric lookup of 2D water surface elevation (or bed elevation if dry) at a world point.
    public func sampleWaterSurface(at point: Point2D) -> (wse: Double, depth: Double)? {
        for tri in triangles {
            if Self.pointInTriangle(point, tri.p1, tri.p2, tri.p3) {
                return (tri.wse, tri.depth)
            }
        }
        return nil
    }

    private static func pointInTriangle(_ p: Point2D, _ a: Point2D, _ b: Point2D, _ c: Point2D) -> Bool {
        let d1 = (p.x - b.x) * (a.y - b.y) - (a.x - b.x) * (p.y - b.y)
        let d2 = (p.x - c.x) * (b.y - c.y) - (b.x - c.x) * (p.y - c.y)
        let d3 = (p.x - a.x) * (c.y - a.y) - (c.x - a.x) * (p.y - a.y)
        let hasNeg = (d1 < -1e-9) || (d2 < -1e-9) || (d3 < -1e-9)
        let hasPos = (d1 > 1e-9) || (d2 > 1e-9) || (d3 > 1e-9)
        return !(hasNeg && hasPos)
    }
}

public struct SWMMSurfaceMesh: Hashable, Codable, Sendable {
    public var vertices: [SWMM2DVertex] = []
    public var triangles: [SWMM2DTriangle] = []
    public var couplings: [SWMM2DCoupling] = []

    public init(
        vertices: [SWMM2DVertex] = [],
        triangles: [SWMM2DTriangle] = [],
        couplings: [SWMM2DCoupling] = []
    ) {
        self.vertices = vertices
        self.triangles = triangles
        self.couplings = couplings
    }

    public var isEmpty: Bool { vertices.isEmpty || triangles.isEmpty }

    public var bounds: BoundingBox? {
        guard !vertices.isEmpty else { return nil }
        var minX = Double.infinity, minY = Double.infinity
        var maxX = -Double.infinity, maxY = -Double.infinity
        for v in vertices {
            minX = min(minX, v.x); maxX = max(maxX, v.x)
            minY = min(minY, v.y); maxY = max(maxY, v.y)
        }
        return BoundingBox(minX: minX, minY: minY, maxX: maxX, maxY: maxY)
    }

    /// Auto-generates a regular triangulated 2D surface mesh covering the SWMM model extent,
    /// interpolating ground elevation from manholes/outfalls/storages via inverse-distance weighting (IDW).
    public static func generateOverlandMesh(
        for model: SWMMModel,
        cols: Int = 14,
        rows: Int = 10,
        manningsN: Double = 0.025
    ) -> SWMMSurfaceMesh {
        let b = model.computedBounds
        let padX = max(10.0, b.width * 0.12)
        let padY = max(10.0, b.height * 0.12)
        let minX = b.minX - padX
        let maxX = b.maxX + padX
        let minY = b.minY - padY
        let maxY = b.maxY + padY

        // Gather ground control points from manholes, storages, and outfalls
        var controlPts: [(x: Double, y: Double, z: Double, id: String)] = []
        for j in model.junctions {
            controlPts.append((j.x, j.y, j.effectiveGroundDesign, j.id))
        }
        for s in model.storages {
            controlPts.append((s.x, s.y, s.effectiveGroundDesign, s.id))
        }
        for o in model.outfalls {
            controlPts.append((o.x, o.y, o.effectiveGroundDesign, o.id))
        }
        if controlPts.isEmpty {
            return SWMMSurfaceMesh()
        }

        let nx = max(2, cols)
        let ny = max(2, rows)
        let dx = (maxX - minX) / Double(nx)
        let dy = (maxY - minY) / Double(ny)

        func idwElevation(x: Double, y: Double) -> Double {
            var wSum = 0.0
            var wzSum = 0.0
            for cp in controlPts {
                let d2 = (cp.x - x) * (cp.x - x) + (cp.y - y) * (cp.y - y)
                if d2 < 1e-6 { return cp.z }
                let w = 1.0 / d2
                wSum += w
                wzSum += w * cp.z
            }
            return wSum > 0 ? (wzSum / wSum) : 100.0
        }

        var verts: [SWMM2DVertex] = []
        verts.reserveCapacity((nx + 1) * (ny + 1))
        for r in 0...ny {
            let y = minY + Double(r) * dy
            for c in 0...nx {
                let x = minX + Double(c) * dx
                let z = (idwElevation(x: x, y: y) * 100.0).rounded() / 100.0
                verts.append(SWMM2DVertex(x: x, y: y, z: z))
            }
        }

        var tris: [SWMM2DTriangle] = []
        tris.reserveCapacity(nx * ny * 2)
        let stride = nx + 1
        for r in 0..<ny {
            for c in 0..<nx {
                let v00 = r * stride + c
                let v10 = v00 + 1
                let v01 = (r + 1) * stride + c
                let v11 = v01 + 1
                tris.append(SWMM2DTriangle(v1: v00, v2: v10, v3: v11, manningsN: manningsN))
                tris.append(SWMM2DTriangle(v1: v00, v2: v11, v3: v01, manningsN: manningsN))
            }
        }

        // Couple each manhole / storage to its nearest mesh vertex
        var couplings: [SWMM2DCoupling] = []
        for cp in controlPts {
            var bestV = 0
            var bestD2 = Double.infinity
            for (idx, v) in verts.enumerated() {
                let d2 = (v.x - cp.x) * (v.x - cp.x) + (v.y - cp.y) * (v.y - cp.y)
                if d2 < bestD2 {
                    bestD2 = d2
                    bestV = idx
                }
            }
            couplings.append(SWMM2DCoupling(
                targetIndex: bestV,
                targetTag: "",
                nodeID: cp.id,
                cd: 0.65,
                area: 2.0,
                isTriangle: false
            ))
        }

        return SWMMSurfaceMesh(vertices: verts, triangles: tris, couplings: couplings)
    }

    /// Evaluates a fast 1D-coupled 2D surface flood & overland velocity preview for the given timestep.
    /// Uses 1D SWMM flooding / surcharge head at coupled nodes and propagates overland water depth
    /// downhill across adjacent triangles via diffusive Manning routing.
    public func evaluatePreview(
        model: SWMMModel,
        results: SWMMSimulationResults?,
        period: Int
    ) -> SWMM2DMeshPreview {
        guard !isEmpty else {
            return SWMM2DMeshPreview(triangles: [], maxDepth: 0, maxSpeed: 0, wetCount: 0, minBedElev: 0, maxBedElev: 0)
        }

        let nT = triangles.count
        var p1s = [Point2D](repeating: Point2D(), count: nT)
        var p2s = [Point2D](repeating: Point2D(), count: nT)
        var p3s = [Point2D](repeating: Point2D(), count: nT)
        var centroids = [Point2D](repeating: Point2D(), count: nT)
        var beds = [Double](repeating: 0, count: nT)
        var slopeX = [Double](repeating: 0, count: nT)
        var slopeY = [Double](repeating: 0, count: nT)
        var manning = [Double](repeating: 0.025, count: nT)

        var vertexToTris: [Int: [Int]] = [:]
        var edgeToTris: [String: [Int]] = [:]
        var tagToTris: [String: [Int]] = [:]
        var minBed = Double.infinity
        var maxBed = -Double.infinity

        for (i, t) in triangles.enumerated() {
            guard t.v1 >= 0, t.v1 < vertices.count,
                  t.v2 >= 0, t.v2 < vertices.count,
                  t.v3 >= 0, t.v3 < vertices.count else { continue }
            let a = vertices[t.v1], b = vertices[t.v2], c = vertices[t.v3]
            p1s[i] = Point2D(x: a.x, y: a.y)
            p2s[i] = Point2D(x: b.x, y: b.y)
            p3s[i] = Point2D(x: c.x, y: c.y)
            centroids[i] = Point2D(x: (a.x + b.x + c.x) / 3.0, y: (a.y + b.y + c.y) / 3.0)
            let bed = (a.z + b.z + c.z) / 3.0
            beds[i] = bed
            minBed = min(minBed, bed)
            maxBed = max(maxBed, bed)
            manning[i] = max(0.01, t.manningsN)

            // Plane gradient dz/dx, dz/dy for triangle (a, b, c)
            let ux = b.x - a.x, uy = b.y - a.y, uz = b.z - a.z
            let vx = c.x - a.x, vy = c.y - a.y, vz = c.z - a.z
            let nx = uy * vz - uz * vy
            let ny = uz * vx - ux * vz
            let nz = ux * vy - uy * vx
            if abs(nz) > 1e-9 {
                slopeX[i] = -nx / nz
                slopeY[i] = -ny / nz
            }

            vertexToTris[t.v1, default: []].append(i)
            vertexToTris[t.v2, default: []].append(i)
            vertexToTris[t.v3, default: []].append(i)
            if !t.tag.isEmpty { tagToTris[t.tag.lowercased(), default: []].append(i) }

            for (u, v) in [(t.v1, t.v2), (t.v2, t.v3), (t.v3, t.v1)] {
                let key = u < v ? "\(u)|\(v)" : "\(v)|\(u)"
                edgeToTris[key, default: []].append(i)
            }
        }

        // Build triangle adjacency list
        var adj = [[Int]](repeating: [], count: nT)
        for (_, list) in edgeToTris where list.count == 2 {
            adj[list[0]].append(list[1])
            adj[list[1]].append(list[0])
        }

        // Map node rim elevations & coupled triangles
        var rimByNode: [String: Double] = [:]
        for j in model.junctions { rimByNode[j.id] = j.rimElev }
        for s in model.storages { rimByNode[s.id] = s.rimElev }
        for o in model.outfalls { rimByNode[o.id] = o.effectiveGroundDesign }

        var coupledTriSet = Set<Int>()
        var depths = [Double](repeating: 0.0, count: nT)

        if let sim = results, sim.succeeded {
            let isSI = model.options.flowUnits.isSI
            let lenToM = isSI ? 1.0 : 0.3048

            for cp in couplings {
                let targetTris: [Int]
                if cp.isTriangle {
                    if cp.targetIndex >= 0 && cp.targetIndex < nT {
                        targetTris = [cp.targetIndex]
                    } else if !cp.targetTag.isEmpty {
                        targetTris = tagToTris[cp.targetTag.lowercased()] ?? []
                    } else {
                        targetTris = []
                    }
                } else {
                    targetTris = vertexToTris[cp.targetIndex] ?? []
                }
                for ti in targetTris { coupledTriSet.insert(ti) }

                let head = sim.nodeValue(id: cp.nodeID, parameter: .head, period: period) ?? 0
                let flood = sim.nodeValue(id: cp.nodeID, parameter: .flooding, period: period) ?? 0
                let rim = rimByNode[cp.nodeID] ?? 0
                let surchargeAboveRim = max(0.0, head - rim) * lenToM
                // Estimate local surface ponding depth from surcharge head or flooding rate
                let floodDepthEstimate: Double
                if flood > 1e-4 {
                    // Convert flooding discharge to an intuitive local ponding depth (0.05..1.5 m)
                    let qCMS: Double = {
                        switch model.options.flowUnits {
                        case .cms: return flood
                        case .lps: return flood / 1000.0
                        case .mld: return flood / 86.4
                        case .cfs: return flood * 0.0283168
                        case .gpm: return flood * 0.0000630902
                        case .mgd: return flood * 0.0438126
                        }
                    }()
                    let weirDepth = pow(max(0.0, qCMS) / max(0.5, cp.cd * sqrt(cp.area) * 1.7), 2.0 / 3.0)
                    floodDepthEstimate = min(2.0, max(surchargeAboveRim, max(0.05, weirDepth)))
                } else {
                    floodDepthEstimate = surchargeAboveRim
                }

                if floodDepthEstimate > 1e-4 {
                    for ti in targetTris {
                        depths[ti] = max(depths[ti], floodDepthEstimate)
                    }
                }
            }

            // Diffusive downhill spreading (6 passes) so overland flood plumes follow mesh topography
            if depths.contains(where: { $0 > 1e-4 }) {
                for _ in 0..<6 {
                    var next = depths
                    for i in 0..<nT where depths[i] > 0.005 {
                        let wseI = beds[i] + depths[i]
                        for nb in adj[i] {
                            let drop = wseI - (beds[nb] + depths[nb])
                            if drop > 0.002 {
                                let transfer = min(depths[i] * 0.42, drop * 0.45)
                                next[nb] = max(next[nb], depths[nb] + transfer * 0.85)
                            }
                        }
                    }
                    depths = next
                }
            }
        } else {
            for cp in couplings {
                if cp.isTriangle {
                    if cp.targetIndex >= 0 && cp.targetIndex < nT { coupledTriSet.insert(cp.targetIndex) }
                    else if !cp.targetTag.isEmpty {
                        for ti in tagToTris[cp.targetTag.lowercased()] ?? [] { coupledTriSet.insert(ti) }
                    }
                } else {
                    for ti in vertexToTris[cp.targetIndex] ?? [] { coupledTriSet.insert(ti) }
                }
            }
        }

        // Compute per-triangle WSE and Manning overland velocity vectors
        var states: [SWMM2DTriangleState] = []
        states.reserveCapacity(nT)
        var maxDepth = 0.0
        var maxSpeed = 0.0
        var wetCount = 0

        for i in 0..<nT {
            let d = depths[i]
            let wse = beds[i] + d
            var vx = 0.0
            var vy = 0.0
            var speed = 0.0
            if d > 0.003 {
                wetCount += 1
                maxDepth = max(maxDepth, d)
                // Downhill surface slope from WSE gradient to lower neighbors (fallback to bed slope)
                var gx = -slopeX[i]
                var gy = -slopeY[i]
                var bestDrop = 0.0
                for nb in adj[i] {
                    let drop = wse - (beds[nb] + depths[nb])
                    if drop > bestDrop {
                        bestDrop = drop
                        let dx = centroids[nb].x - centroids[i].x
                        let dy = centroids[nb].y - centroids[i].y
                        let dist = max(1e-3, hypot(dx, dy))
                        gx = (dx / dist) * (drop / dist)
                        gy = (dy / dist) * (drop / dist)
                    }
                }
                let sMag = hypot(gx, gy)
                if sMag > 1e-5 {
                    let vMag = min(3.5, (1.0 / manning[i]) * pow(d, 2.0 / 3.0) * sqrt(sMag))
                    vx = (gx / sMag) * vMag
                    vy = (gy / sMag) * vMag
                    speed = vMag
                    maxSpeed = max(maxSpeed, speed)
                }
            }
            states.append(SWMM2DTriangleState(
                index: i,
                p1: p1s[i], p2: p2s[i], p3: p3s[i],
                centroid: centroids[i],
                bedElev: beds[i],
                depth: d,
                wse: wse,
                vx: vx, vy: vy, speed: speed,
                isCoupled: coupledTriSet.contains(i)
            ))
        }

        return SWMM2DMeshPreview(
            triangles: states,
            maxDepth: maxDepth,
            maxSpeed: maxSpeed,
            wetCount: wetCount,
            minBedElev: minBed.isFinite ? minBed : 0,
            maxBedElev: maxBed.isFinite ? maxBed : 0
        )
    }
}
