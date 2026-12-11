import Foundation

public enum ElevationServiceError: LocalizedError {
    case invalidResponse
    case httpError(Int)
    case offline(String)

    public var errorDescription: String? {
        switch self {
        case .invalidResponse: return "Invalid elevation data returned by Open-Meteo."
        case .httpError(let code): return "Elevation service returned HTTP \(code)."
        case .offline(let msg): return "Could not reach elevation service: \(msg)"
        }
    }
}

/// Fetches real-world terrain elevations (Copernicus 90m DEM) via Open-Meteo Elevation API.
/// Batches up to 100 coordinates per request, zero API key required.
public struct ElevationService: Sendable {
    public init() {}

    private struct ResponsePayload: Decodable {
        let elevation: [Double]
    }

    public func fetchElevationMeters(for coord: GeoCoordinate) async throws -> Double {
        let vals = try await fetchElevationsMeters(for: [coord])
        return vals.first ?? 0.0
    }

    public func fetchElevationsMeters(for coords: [GeoCoordinate]) async throws -> [Double] {
        guard !coords.isEmpty else { return [] }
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

    /// Populates ground/invert elevations on all nodes in a SWMM model using `crs`.
    public func populateNodeElevations(swmmModel model: SWMMModel, crs: CRSDefinition) async throws -> SWMMModel {
        let tf = CoordinateTransform(crs: crs)
        let isSI = model.options.flowUnits.isSI
        let scale = isSI ? 1.0 : 3.280839895

        var coords: [GeoCoordinate] = []
        coords.reserveCapacity(model.junctions.count + model.outfalls.count + model.storages.count)
        for j in model.junctions { coords.append(tf.toWGS84(Point2D(x: j.x, y: j.y))) }
        for o in model.outfalls { coords.append(tf.toWGS84(Point2D(x: o.x, y: o.y))) }
        for s in model.storages { coords.append(tf.toWGS84(Point2D(x: s.x, y: s.y))) }

        let meters = try await fetchElevationsMeters(for: coords)
        var updated = model
        var offset = 0
        for i in updated.junctions.indices {
            updated.junctions[i].invertElev = (meters[offset] * scale * 100).rounded() / 100.0
            offset += 1
        }
        for i in updated.outfalls.indices {
            updated.outfalls[i].invertElev = (meters[offset] * scale * 100).rounded() / 100.0
            offset += 1
        }
        for i in updated.storages.indices {
            updated.storages[i].invertElev = (meters[offset] * scale * 100).rounded() / 100.0
            offset += 1
        }
        return updated
    }
}
