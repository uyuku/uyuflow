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
}
