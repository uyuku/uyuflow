import Foundation

public enum ElevationServiceError: LocalizedError {
    case invalidResponse
    case httpError(Int)
    case offline(String)

    public var errorDescription: String? {
        switch self {
        case .invalidResponse: return "Invalid elevation data returned by the elevation provider."
        case .httpError(let code): return "Elevation service returned HTTP \(code)."
        case .offline(let msg): return "Could not reach elevation service: \(msg)"
        }
    }
}

/// Fetches real-world terrain elevations via Google Maps Elevation API (if configured) or free Open-Meteo Copernicus DEM.
public struct ElevationService: Sendable {
    public init() {}

    private struct ResponsePayload: Decodable {
        let elevation: [Double]
    }

    private struct GoogleElevationResult: Decodable {
        let elevation: Double
    }
    private struct GoogleElevationPayload: Decodable {
        let status: String
        let results: [GoogleElevationResult]?
    }

    public func fetchElevationMeters(
        for coord: GeoCoordinate,
        config: MapAPIConfiguration = MapAPISettingsStore.current
    ) async throws -> Double {
        let vals = try await fetchElevationsMeters(for: [coord], config: config)
        return vals.first ?? 0.0
    }

    /// Tests a single coordinate against `config` without persisting settings, reporting the exact provider that responded.
    public func fetchElevationWithProvider(
        for coord: GeoCoordinate,
        config: MapAPIConfiguration
    ) async throws -> (meters: Double, provider: String, fallbackNote: String?) {
        if config.elevationMode == .googleMaps && !config.hasGoogleKey {
            throw ElevationServiceError.offline("Google Maps Elevation mode is selected, but no Google Maps API key is entered.")
        }
        if config.effectiveUsesGoogleElevation {
            do {
                let vals = try await fetchViaGoogleMaps(
                    coords: [coord],
                    apiKey: config.googleMapsAPIKey.trimmingCharacters(in: .whitespacesAndNewlines)
                )
                return (vals.first ?? 0.0, "Google Maps Elevation API", nil)
            } catch {
                if config.elevationMode == .googleMaps {
                    throw error
                }
                let fallbackVals = try await fetchViaOpenMeteo(coords: [coord])
                return (fallbackVals.first ?? 0.0, "Free Open-Meteo DEM (Fallback)", error.localizedDescription)
            }
        }
        let vals = try await fetchViaOpenMeteo(coords: [coord])
        return (vals.first ?? 0.0, "Free Open-Meteo DEM", nil)
    }

    public func fetchElevationsMeters(
        for coords: [GeoCoordinate],
        config: MapAPIConfiguration = MapAPISettingsStore.current
    ) async throws -> [Double] {
        let res = try await fetchElevationsWithMetadata(for: coords, config: config)
        return res.meters
    }

    public func fetchElevationsWithMetadata(
        for coords: [GeoCoordinate],
        config: MapAPIConfiguration = MapAPISettingsStore.current
    ) async throws -> (meters: [Double], sourceName: String, resolutionMeters: Double) {
        guard !coords.isEmpty else { return ([], "Unknown", 0.0) }
        if config.elevationMode == .googleMaps && !config.hasGoogleKey {
            throw ElevationServiceError.offline("Google Maps Elevation mode is selected, but no Google Maps API key is entered.")
        }
        if config.effectiveUsesGoogleElevation {
            do {
                let vals = try await fetchViaGoogleMaps(coords: coords, apiKey: config.googleMapsAPIKey.trimmingCharacters(in: .whitespacesAndNewlines))
                return (vals, "Google Maps Elevation API", 10.0)
            } catch {
                if config.elevationMode == .googleMaps {
                    throw error
                }
            }
        }
        let vals = try await fetchViaOpenMeteo(coords: coords)
        return (vals, "Open-Meteo Copernicus GLO-90", 90.0)
    }

    private func fetchViaGoogleMaps(coords: [GeoCoordinate], apiKey: String) async throws -> [Double] {
        var all: [Double] = []
        all.reserveCapacity(coords.count)
        let batchSize = 95
        var idx = 0
        while idx < coords.count {
            let end = min(idx + batchSize, coords.count)
            let batch = Array(coords[idx..<end])
            let locs = batch.map { String(format: "%.6f,%.6f", $0.latitude, $0.longitude) }.joined(separator: "|")
            var comps = URLComponents(string: "https://maps.googleapis.com/maps/api/elevation/json")
            comps?.queryItems = [
                URLQueryItem(name: "locations", value: locs),
                URLQueryItem(name: "key", value: apiKey)
            ]
            guard let url = comps?.url else { throw ElevationServiceError.invalidResponse }
            var req = URLRequest(url: url)
            req.timeoutInterval = 12
            let (data, response): (Data, URLResponse)
            do {
                (data, response) = try await URLSession.shared.data(for: req)
            } catch {
                throw ElevationServiceError.offline(error.localizedDescription)
            }
            if let http = response as? HTTPURLResponse, !(200...299).contains(http.statusCode) {
                throw ElevationServiceError.httpError(http.statusCode)
            }
            let decoded = try JSONDecoder().decode(GoogleElevationPayload.self, from: data)
            guard decoded.status == "OK", let results = decoded.results, results.count == batch.count else {
                throw ElevationServiceError.offline("Google Maps Elevation API status: \(decoded.status)")
            }
            all.append(contentsOf: results.map(\.elevation))
            idx = end
        }
        return all
    }

    private func fetchViaOpenMeteo(coords: [GeoCoordinate]) async throws -> [Double] {
        var all: [Double] = []
        all.reserveCapacity(coords.count)

        let batchSize = 95
        var idx = 0
        while idx < coords.count {
            let end = min(idx + batchSize, coords.count)
            let batch = Array(coords[idx..<end])
            let lats = batch.map { String(format: "%.6f", $0.latitude) }.joined(separator: ",")
            let lons = batch.map { String(format: "%.6f", $0.longitude) }.joined(separator: ",")

            guard let url = URL(string: "https://api.open-meteo.com/v1/elevation?latitude=\(lats)&longitude=\(lons)") else {
                throw ElevationServiceError.invalidResponse
            }

            var req = URLRequest(url: url)
            req.timeoutInterval = 12

            let data: Data
            let response: URLResponse
            do {
                (data, response) = try await URLSession.shared.data(for: req)
            } catch {
                throw ElevationServiceError.offline(error.localizedDescription)
            }

            if let http = response as? HTTPURLResponse, !(200...299).contains(http.statusCode) {
                throw ElevationServiceError.httpError(http.statusCode)
            }

            let decoded = try JSONDecoder().decode(ResponsePayload.self, from: data)
            guard decoded.elevation.count == batch.count else {
                throw ElevationServiceError.invalidResponse
            }
            all.append(contentsOf: decoded.elevation)
            idx = end
        }
        return all
    }

    /// Populates ground elevations on all nodes in `model` using `crs`.
    public func populateNodeElevations(model: NetworkModel, crs: CRSDefinition) async throws -> NetworkModel {
        let tf = CoordinateTransform(crs: crs)
        let isSI = model.hydraulics.flowUnits.isSI
        let scale = isSI ? 1.0 : 3.280839895

        var coords: [GeoCoordinate] = []
        coords.reserveCapacity(model.junctions.count + model.tanks.count + model.reservoirs.count)
        for j in model.junctions { coords.append(tf.toWGS84(Point2D(x: j.x, y: j.y))) }
        for t in model.tanks { coords.append(tf.toWGS84(Point2D(x: t.x, y: t.y))) }
        for r in model.reservoirs { coords.append(tf.toWGS84(Point2D(x: r.x, y: r.y))) }

        let meters = try await fetchElevationsMeters(for: coords)
        var updated = model
        var offset = 0
        for i in updated.junctions.indices {
            updated.junctions[i].elevation = (meters[offset] * scale * 100).rounded() / 100.0
            offset += 1
        }
        for i in updated.tanks.indices {
            updated.tanks[i].elevation = (meters[offset] * scale * 100).rounded() / 100.0
            offset += 1
        }
        for i in updated.reservoirs.indices {
            updated.reservoirs[i].totalHead = (meters[offset] * scale * 100).rounded() / 100.0
            offset += 1
        }
        return updated
    }

    /// Populates ground/invert elevations and raw ground provenance on all nodes in a SWMM model using `crs`.
    public func populateNodeElevations(swmmModel model: SWMMModel, crs: CRSDefinition) async throws -> SWMMModel {
        let tf = CoordinateTransform(crs: crs)
        let isSI = model.options.flowUnits.isSI
        let scale = isSI ? 1.0 : 3.280839895

        var coords: [GeoCoordinate] = []
        coords.reserveCapacity(model.junctions.count + model.outfalls.count + model.storages.count)
        for j in model.junctions { coords.append(tf.toWGS84(Point2D(x: j.x, y: j.y))) }
        for o in model.outfalls { coords.append(tf.toWGS84(Point2D(x: o.x, y: o.y))) }
        for s in model.storages { coords.append(tf.toWGS84(Point2D(x: s.x, y: s.y))) }

        let fetched = try await fetchElevationsWithMetadata(for: coords)
        var updated = model
        updated.elevationSource = fetched.sourceName
        updated.elevationResolutionMeters = fetched.resolutionMeters
        var offset = 0
        for i in updated.junctions.indices {
            let g = (fetched.meters[offset] * scale * 100).rounded() / 100.0
            updated.junctions[i].groundRaw = g
            updated.junctions[i].groundDesign = nil
            updated.junctions[i].invertElev = g
            offset += 1
        }
        for i in updated.outfalls.indices {
            let g = (fetched.meters[offset] * scale * 100).rounded() / 100.0
            updated.outfalls[i].groundRaw = g
            updated.outfalls[i].groundDesign = nil
            updated.outfalls[i].invertElev = g
            offset += 1
        }
        for i in updated.storages.indices {
            let g = (fetched.meters[offset] * scale * 100).rounded() / 100.0
            updated.storages[i].groundRaw = g
            updated.storages[i].groundDesign = nil
            updated.storages[i].invertElev = g
            offset += 1
        }
        return updated
    }

    // MARK: - T1: Post-Design Elevation Guard & Safe Update Policies

    public static func isDesignedSWMMModel(_ model: SWMMModel, hasDesignResult: Bool = false) -> Bool {
        if hasDesignResult { return true }
        if model.junctions.contains(where: { $0.groundDesign != nil }) { return true }
        if model.conduits.contains(where: { $0.outOffset > 0.05 || $0.inOffset > 0.05 }) { return true }
        return false
    }

    /// Identifies spacing-inserted intermediate manholes (degree-2 MH-* nodes with zero inflow).
    public static func insertedSpacingManholeIDs(in model: SWMMModel) -> Set<String> {
        var deg: [String: Int] = [:]
        for c in model.conduits {
            deg[c.fromNode, default: 0] += 1
            deg[c.toNode, default: 0] += 1
        }
        var out: Set<String> = []
        for j in model.junctions where j.id.hasPrefix("MH-") && abs(j.baseInflow) < 1e-6 && (deg[j.id] ?? 0) == 2 {
            out.insert(j.id)
        }
        return out
    }

    /// Applies fetched DEM ground elevations to a SWMM model safely under the chosen post-design policy (T1).
    public static func applyFetchedSWMMElevations(
        to current: SWMMModel,
        fetchedGroundByNode: [String: Double],
        sourceName: String,
        resolutionMeters: Double,
        hasDesignResult: Bool,
        policy: SWMMPostDesignElevationPolicy = .block,
        standard: DesignStandard = .ilbank
    ) -> SWMMPostDesignElevationResult {
        let designed = isDesignedSWMMModel(current, hasDesignResult: hasDesignResult)
        if designed && policy == .block {
            return SWMMPostDesignElevationResult(
                model: current,
                designResult: nil,
                wasBlocked: true,
                message: "Get Altitudes blocked: this network has graded inverts from Auto-Design. Fetching raw DEM altitudes would overwrite the design."
            )
        }

        let insertedIDs = insertedSpacingManholeIDs(in: current)
        var updated = current
        updated.elevationSource = sourceName
        updated.elevationResolutionMeters = resolutionMeters

        if designed && policy == .updateOriginalAndInterpolate {
            var origGround: [String: Double] = [:]
            for i in updated.junctions.indices {
                let id = updated.junctions[i].id
                if !insertedIDs.contains(id), let g = fetchedGroundByNode[id] {
                    let rg = (g * 100.0).rounded() / 100.0
                    updated.junctions[i].groundRaw = rg
                    origGround[id] = rg
                } else {
                    origGround[id] = updated.junctions[i].effectiveGroundRaw
                }
            }
            for i in updated.outfalls.indices {
                let id = updated.outfalls[i].id
                if let g = fetchedGroundByNode[id] {
                    let rg = (g * 100.0).rounded() / 100.0
                    updated.outfalls[i].groundRaw = rg
                    origGround[id] = rg
                } else {
                    origGround[id] = updated.outfalls[i].effectiveGroundRaw
                }
            }
            for i in updated.storages.indices {
                let id = updated.storages[i].id
                if let g = fetchedGroundByNode[id] {
                    let rg = (g * 100.0).rounded() / 100.0
                    updated.storages[i].groundRaw = rg
                    origGround[id] = rg
                } else {
                    origGround[id] = updated.storages[i].effectiveGroundRaw
                }
            }
            interpolateInsertedNodesGroundRaw(&updated, insertedIDs: insertedIDs, baseGround: origGround)
            return SWMMPostDesignElevationResult(
                model: updated,
                designResult: nil,
                wasBlocked: false,
                message: "Updated raw ground on original nodes from \(sourceName) while preserving graded inverts and interpolated MH-* nodes."
            )
        }

        // Either ungraded model OR explicit .resetAndRedesign
        let cover = updated.options.flowUnits.isSI ? 2.5 : 8.0
        var origGround: [String: Double] = [:]
        for i in updated.junctions.indices {
            let id = updated.junctions[i].id
            if (!designed || !insertedIDs.contains(id)), let g = fetchedGroundByNode[id] {
                let rg = (g * 100.0).rounded() / 100.0
                updated.junctions[i].groundRaw = rg
                updated.junctions[i].groundDesign = nil
                updated.junctions[i].invertElev = ((rg - cover) * 100.0).rounded() / 100.0
                updated.junctions[i].maxDepth = cover
                origGround[id] = rg
            } else {
                origGround[id] = updated.junctions[i].effectiveGroundRaw
            }
        }
        for i in updated.outfalls.indices {
            let id = updated.outfalls[i].id
            if let g = fetchedGroundByNode[id] {
                let rg = (g * 100.0).rounded() / 100.0
                updated.outfalls[i].groundRaw = rg
                updated.outfalls[i].groundDesign = nil
                updated.outfalls[i].invertElev = ((rg - cover) * 100.0).rounded() / 100.0
                origGround[id] = rg
            }
        }
        for i in updated.storages.indices {
            let id = updated.storages[i].id
            if let g = fetchedGroundByNode[id] {
                let rg = (g * 100.0).rounded() / 100.0
                updated.storages[i].groundRaw = rg
                updated.storages[i].groundDesign = nil
                updated.storages[i].invertElev = ((rg - cover) * 100.0).rounded() / 100.0
                updated.storages[i].maxDepth = max(cover, 3.0)
                origGround[id] = rg
            }
        }
        if designed && !insertedIDs.isEmpty {
            interpolateInsertedNodesGroundRaw(&updated, insertedIDs: insertedIDs, baseGround: origGround)
            for i in updated.junctions.indices where insertedIDs.contains(updated.junctions[i].id) {
                let rg = updated.junctions[i].effectiveGroundRaw
                updated.junctions[i].groundDesign = nil
                updated.junctions[i].invertElev = ((rg - cover) * 100.0).rounded() / 100.0
                updated.junctions[i].maxDepth = cover
            }
        }
        for i in updated.conduits.indices {
            updated.conduits[i].inOffset = 0
            updated.conduits[i].outOffset = 0
        }
        OSMNetworkBuilder.orientSWMMConduitsDownhill(&updated)

        if designed && policy == .resetAndRedesign {
            let redesigned = NetworkAutoDesigner().autoDesignSWMM(model: updated, standard: standard)
            return SWMMPostDesignElevationResult(
                model: redesigned.model,
                designResult: redesigned,
                wasBlocked: false,
                message: "Updated elevations from \(sourceName) and re-ran \(standard.shortName) Auto-Design."
            )
        }

        return SWMMPostDesignElevationResult(
            model: updated,
            designResult: nil,
            wasBlocked: false,
            message: "Updated SWMM terrain elevations from \(sourceName) (\(String(format: "%.1f", cover)) \(updated.options.flowUnits.isSI ? "m" : "ft") cover) & oriented downhill."
        )
    }

    private static func interpolateInsertedNodesGroundRaw(
        _ model: inout SWMMModel,
        insertedIDs: Set<String>,
        baseGround: [String: Double]
    ) {
        guard !insertedIDs.isEmpty else { return }
        var adj: [String: [(neighbor: String, length: Double)]] = [:]
        for c in model.conduits {
            adj[c.fromNode, default: []].append((c.toNode, max(1.0, c.length)))
            adj[c.toNode, default: []].append((c.fromNode, max(1.0, c.length)))
        }
        var visitedInserted: Set<String> = []
        var interpGround: [String: Double] = [:]

        for startID in insertedIDs where !visitedInserted.contains(startID) {
            let neighbors = adj[startID] ?? []
            guard neighbors.count == 2 else { continue }

            func walk(from prev: String, first: String, firstLen: Double) -> (anchor: String, chain: [(id: String, cumLen: Double)], totalLen: Double) {
                var curr = first
                var prevNode = prev
                var chain: [(id: String, cumLen: Double)] = []
                var dist = firstLen
                var guardCount = 0
                while insertedIDs.contains(curr) && guardCount < 500 {
                    guardCount += 1
                    chain.append((curr, dist))
                    guard let nextEdge = (adj[curr] ?? []).first(where: { $0.neighbor != prevNode }) else { break }
                    prevNode = curr
                    curr = nextEdge.neighbor
                    dist += nextEdge.length
                }
                return (curr, chain, dist)
            }

            let left = walk(from: startID, first: neighbors[0].neighbor, firstLen: neighbors[0].length)
            let right = walk(from: startID, first: neighbors[1].neighbor, firstLen: neighbors[1].length)
            guard let gLeft = baseGround[left.anchor], let gRight = baseGround[right.anchor] else { continue }
            let totalLen = max(1e-6, left.totalLen + right.totalLen)

            interpGround[startID] = ((gLeft + (left.totalLen / totalLen) * (gRight - gLeft)) * 100.0).rounded() / 100.0
            visitedInserted.insert(startID)

            for item in left.chain {
                let dFromLeft = left.totalLen - item.cumLen
                interpGround[item.id] = ((gLeft + (dFromLeft / totalLen) * (gRight - gLeft)) * 100.0).rounded() / 100.0
                visitedInserted.insert(item.id)
            }
            for item in right.chain {
                let dFromLeft = left.totalLen + item.cumLen
                interpGround[item.id] = ((gLeft + (dFromLeft / totalLen) * (gRight - gLeft)) * 100.0).rounded() / 100.0
                visitedInserted.insert(item.id)
            }
        }

        for i in model.junctions.indices {
            if let g = interpGround[model.junctions[i].id] {
                model.junctions[i].groundRaw = g
            }
        }
    }
}

public enum SWMMPostDesignElevationPolicy: String, Sendable {
    case block
    case updateOriginalAndInterpolate
    case resetAndRedesign
}

public struct SWMMPostDesignElevationResult: Sendable {
    public let model: SWMMModel
    public let designResult: SWMMAutoDesignResult?
    public let wasBlocked: Bool
    public let message: String
}
