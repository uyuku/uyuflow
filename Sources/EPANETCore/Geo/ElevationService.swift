import Foundation

public enum ElevationServiceError: LocalizedError, Sendable {
    case invalidResponse
    case httpError(Int)
    case rateLimited
    case timeout
    case offline(String)

    public var errorDescription: String? {
        switch self {
        case .invalidResponse: return "Invalid elevation data returned by the elevation provider."
        case .httpError(let code): return "Elevation service returned HTTP \(code)."
        case .rateLimited: return "Elevation service rate limited the request (HTTP 429)."
        case .timeout: return "Elevation service request timed out."
        case .offline(let msg): return "Could not reach elevation service: \(msg)"
        }
    }
}

/// Injectable batch transport closure returning optional elevations (meters) aligned 1:1 with input coordinates.
/// Returning `nil` or a sentinel value for an entry causes that node to be rejected and reported as failed (T7).
public typealias ElevationBatchTransport = @Sendable (
    ElevationSourceDescriptor,
    [GeoCoordinate],
    MapAPIConfiguration
) async throws -> [Double?]

/// Fetches real-world terrain elevations with caching, batching, retry/backoff, sentinel rejection,
/// data-driven element semantics (T1), per-value provenance (T2), diff preview & undo (T3),
/// derived-data protection (T4), interpolated-node protection (T5), and resolution awareness (T6–T8).
public struct ElevationService: Sendable {
    private let cache: ElevationCache
    private let transport: ElevationBatchTransport?
    private let maxRetries: Int
    private let retryBaseDelayNanoseconds: UInt64
    private let batchSize: Int

    public init(
        cache: ElevationCache = .shared,
        transport: ElevationBatchTransport? = nil,
        maxRetries: Int = 3,
        retryBaseDelayNanoseconds: UInt64 = 250_000_000,
        batchSize: Int = 95
    ) {
        self.cache = cache
        self.transport = transport
        self.maxRetries = max(1, maxRetries)
        self.retryBaseDelayNanoseconds = retryBaseDelayNanoseconds
        self.batchSize = max(1, batchSize)
    }

    private struct OpenMeteoResponsePayload: Decodable {
        let elevation: [Double?]
    }

    private struct GoogleElevationResult: Decodable {
        let elevation: Double?
    }

    private struct GoogleElevationPayload: Decodable {
        let status: String
        let results: [GoogleElevationResult]?
    }

    // MARK: - Core Batched Fetch with Caching, Retry/Backoff & Strict Validation (T7)

    public struct BatchFetchResult: Sendable {
        public let source: ElevationSourceDescriptor
        public let validMetersByNode: [String: Double]
        public let failures: [ElevationFetchFailure]
        public let timestamp: String
    }

    /// Fetches elevations in meters for named coordinates using `sourceID` with caching, batching,
    /// exponential backoff on transient failures, and strict null/sentinel/partial-response validation (T7).
    /// Affected nodes never receive a fabricated or sentinel elevation and are listed in `failures`.
    public func fetchValidatedElevations(
        nodes: [(id: String, coord: GeoCoordinate)],
        sourceID: ElevationSourceID,
        config: MapAPIConfiguration = MapAPISettingsStore.current
    ) async -> BatchFetchResult {
        let source = ElevationSourceDescriptor.descriptor(for: sourceID)
        let ts = ElevationTimestamp.nowISO8601()
        guard !nodes.isEmpty else {
            return BatchFetchResult(source: source, validMetersByNode: [:], failures: [], timestamp: ts)
        }

        if source.requiresAPIKey && transport == nil && !config.hasGoogleKey {
            let fails = nodes.map {
                ElevationFetchFailure(
                    nodeID: $0.id,
                    reason: "API key required for \(source.name)",
                    sourceName: source.name,
                    timestamp: ts
                )
            }
            return BatchFetchResult(source: source, validMetersByNode: [:], failures: fails, timestamp: ts)
        }

        var validByNode: [String: Double] = [:]
        var failures: [ElevationFetchFailure] = []
        var uncached: [(id: String, coord: GeoCoordinate)] = []

        for item in nodes {
            if let cached = await cache.value(for: sourceID, coord: item.coord) {
                validByNode[item.id] = cached
            } else {
                uncached.append(item)
            }
        }

        var idx = 0
        while idx < uncached.count {
            let end = min(idx + batchSize, uncached.count)
            let batch = Array(uncached[idx..<end])
            let batchCoords = batch.map(\.coord)

            do {
                let rawValues = try await executeBatchWithRetry(
                    source: source,
                    coords: batchCoords,
                    config: config
                )
                for (offset, item) in batch.enumerated() {
                    if offset >= rawValues.count {
                        failures.append(ElevationFetchFailure(
                            nodeID: item.id,
                            reason: ElevationValueRejection.partialResponse.description,
                            sourceName: source.name,
                            timestamp: ts
                        ))
                        continue
                    }
                    switch ElevationValidation.validate(rawMeters: rawValues[offset], source: source) {
                    case .success(let meters):
                        validByNode[item.id] = meters
                        await cache.setValue(meters, for: sourceID, coord: item.coord)
                    case .failure(let rejection):
                        failures.append(ElevationFetchFailure(
                            nodeID: item.id,
                            reason: rejection.description,
                            sourceName: source.name,
                            timestamp: ts
                        ))
                    }
                }
            } catch {
                let reason = Self.describeError(error)
                for item in batch {
                    failures.append(ElevationFetchFailure(
                        nodeID: item.id,
                        reason: reason,
                        sourceName: source.name,
                        timestamp: ts
                    ))
                }
            }

            idx = end
        }

        return BatchFetchResult(
            source: source,
            validMetersByNode: validByNode,
            failures: failures,
            timestamp: ts
        )
    }

    private func executeBatchWithRetry(
        source: ElevationSourceDescriptor,
        coords: [GeoCoordinate],
        config: MapAPIConfiguration
    ) async throws -> [Double?] {
        var lastError: Error = ElevationServiceError.invalidResponse
        for attempt in 0..<maxRetries {
            do {
                if let customTransport = transport {
                    return try await customTransport(source, coords, config)
                }
                switch source.id {
                case .openMeteoCopernicusGLO90:
                    return try await fetchBatchOpenMeteo(coords: coords)
                case .googleMapsElevation:
                    let key = config.googleMapsAPIKey.trimmingCharacters(in: .whitespacesAndNewlines)
                    return try await fetchBatchGoogleMaps(coords: coords, apiKey: key)
                }
            } catch {
                lastError = error
                let retryable = Self.isRetryable(error)
                if !retryable || attempt + 1 >= maxRetries {
                    throw error
                }
                if retryBaseDelayNanoseconds > 0 {
                    let shift = UInt64(1 << min(attempt, 4))
                    try? await Task.sleep(nanoseconds: retryBaseDelayNanoseconds * shift)
                }
            }
        }
        throw lastError
    }

    private static func isRetryable(_ error: Error) -> Bool {
        if let e = error as? ElevationServiceError {
            switch e {
            case .timeout, .rateLimited: return true
            case .httpError(let code): return code == 429 || (500...599).contains(code)
            case .offline, .invalidResponse: return false
            }
        }
        let nsErr = error as NSError
        if nsErr.domain == NSURLErrorDomain && nsErr.code == NSURLErrorTimedOut {
            return true
        }
        return false
    }

    private static func describeError(_ error: Error) -> String {
        if let e = error as? ElevationServiceError {
            switch e {
            case .timeout: return ElevationValueRejection.timeout.description
            case .rateLimited: return ElevationValueRejection.rateLimited.description
            case .httpError(let code): return ElevationValueRejection.httpError(code).description
            case .invalidResponse: return ElevationValueRejection.partialResponse.description
            case .offline(let msg): return ElevationValueRejection.networkError(msg).description
            }
        }
        let nsErr = error as NSError
        if nsErr.domain == NSURLErrorDomain && nsErr.code == NSURLErrorTimedOut {
            return ElevationValueRejection.timeout.description
        }
        return error.localizedDescription
    }

    private func fetchBatchGoogleMaps(coords: [GeoCoordinate], apiKey: String) async throws -> [Double?] {
        let locs = coords.map { String(format: "%.6f,%.6f", $0.latitude, $0.longitude) }.joined(separator: "|")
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
        } catch let err as NSError where err.domain == NSURLErrorDomain && err.code == NSURLErrorTimedOut {
            throw ElevationServiceError.timeout
        } catch {
            throw ElevationServiceError.offline(error.localizedDescription)
        }
        if let http = response as? HTTPURLResponse {
            if http.statusCode == 429 { throw ElevationServiceError.rateLimited }
            if !(200...299).contains(http.statusCode) { throw ElevationServiceError.httpError(http.statusCode) }
        }
        let decoded = try JSONDecoder().decode(GoogleElevationPayload.self, from: data)
        if decoded.status == "OVER_QUERY_LIMIT" || decoded.status == "OVER_DAILY_LIMIT" {
            throw ElevationServiceError.rateLimited
        }
        guard decoded.status == "OK", let results = decoded.results else {
            throw ElevationServiceError.offline("Google Maps Elevation API status: \(decoded.status)")
        }
        return results.map(\.elevation)
    }

    private func fetchBatchOpenMeteo(coords: [GeoCoordinate]) async throws -> [Double?] {
        let lats = coords.map { String(format: "%.6f", $0.latitude) }.joined(separator: ",")
        let lons = coords.map { String(format: "%.6f", $0.longitude) }.joined(separator: ",")
        guard let url = URL(string: "https://api.open-meteo.com/v1/elevation?latitude=\(lats)&longitude=\(lons)") else {
            throw ElevationServiceError.invalidResponse
        }
        var req = URLRequest(url: url)
        req.timeoutInterval = 12
        let (data, response): (Data, URLResponse)
        do {
            (data, response) = try await URLSession.shared.data(for: req)
        } catch let err as NSError where err.domain == NSURLErrorDomain && err.code == NSURLErrorTimedOut {
            throw ElevationServiceError.timeout
        } catch {
            throw ElevationServiceError.offline(error.localizedDescription)
        }
        if let http = response as? HTTPURLResponse {
            if http.statusCode == 429 { throw ElevationServiceError.rateLimited }
            if !(200...299).contains(http.statusCode) { throw ElevationServiceError.httpError(http.statusCode) }
        }
        let decoded = try JSONDecoder().decode(OpenMeteoResponsePayload.self, from: data)
        return decoded.elevation
    }

    // MARK: - Single-Coordinate & Legacy Helpers (Hardened with Validation + Cache)

    public func resolvedSourceID(for config: MapAPIConfiguration) -> ElevationSourceID {
        config.effectiveUsesGoogleElevation ? .googleMapsElevation : .openMeteoCopernicusGLO90
    }

    public func fetchElevationMeters(
        for coord: GeoCoordinate,
        config: MapAPIConfiguration = MapAPISettingsStore.current
    ) async throws -> Double {
        let sourceID = resolvedSourceID(for: config)
        let batch = await fetchValidatedElevations(nodes: [("pt", coord)], sourceID: sourceID, config: config)
        if let m = batch.validMetersByNode["pt"] { return m }
        if sourceID == .googleMapsElevation && config.elevationMode == .auto {
            let fb = await fetchValidatedElevations(nodes: [("pt", coord)], sourceID: .openMeteoCopernicusGLO90, config: config)
            if let m = fb.validMetersByNode["pt"] { return m }
        }
        throw ElevationServiceError.offline(batch.failures.first?.reason ?? "No valid elevation returned.")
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
            let res = await fetchValidatedElevations(nodes: [("pt", coord)], sourceID: .googleMapsElevation, config: config)
            if let m = res.validMetersByNode["pt"] {
                return (m, ElevationSourceDescriptor.googleMaps.name, nil)
            }
            let errMsg = res.failures.first?.reason ?? "Google Maps Elevation failed"
            if config.elevationMode == .googleMaps {
                throw ElevationServiceError.offline(errMsg)
            }
            let fb = await fetchValidatedElevations(nodes: [("pt", coord)], sourceID: .openMeteoCopernicusGLO90, config: config)
            if let m = fb.validMetersByNode["pt"] {
                return (m, "Free Open-Meteo DEM (Fallback)", errMsg)
            }
            throw ElevationServiceError.offline(fb.failures.first?.reason ?? errMsg)
        }
        let res = await fetchValidatedElevations(nodes: [("pt", coord)], sourceID: .openMeteoCopernicusGLO90, config: config)
        if let m = res.validMetersByNode["pt"] {
            return (m, ElevationSourceDescriptor.openMeteoGLO90.name, nil)
        }
        throw ElevationServiceError.offline(res.failures.first?.reason ?? "Open-Meteo DEM failed")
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
        let indexed = coords.enumerated().map { (id: "\($0.offset)", coord: $0.element) }
        let primaryID = resolvedSourceID(for: config)
        let primary = await fetchValidatedElevations(nodes: indexed, sourceID: primaryID, config: config)
        if primary.failures.isEmpty {
            let arr = indexed.compactMap { primary.validMetersByNode[$0.id] }
            if arr.count == coords.count {
                return (arr, primary.source.name, primary.source.resolutionMeters)
            }
        }
        if primaryID == .googleMapsElevation && config.elevationMode == .auto {
            let fallback = await fetchValidatedElevations(nodes: indexed, sourceID: .openMeteoCopernicusGLO90, config: config)
            if fallback.failures.isEmpty {
                let arr = indexed.compactMap { fallback.validMetersByNode[$0.id] }
                if arr.count == coords.count {
                    return (arr, fallback.source.name, fallback.source.resolutionMeters)
                }
            }
        }
        throw ElevationServiceError.offline(primary.failures.first?.reason ?? "Elevation fetch failed.")
    }

    // MARK: - T3, T5, T6, T7: Preview Generation (Before Apply, Zero Mutation)

    /// Builds a full diff preview for an EPANET model without mutating it.
    /// Reservoirs, tanks, derived/interpolated nodes, and non-fetched/non-empty manual origins are never sent to the source or marked writable.
    public func previewEPANET(
        model: NetworkModel,
        crs: CRSDefinition,
        sourceID: ElevationSourceID,
        config: MapAPIConfiguration = MapAPISettingsStore.current
    ) async -> ElevationFetchPreview {
        let tf = CoordinateTransform(crs: crs)
        let isSI = model.hydraulics.flowUnits.isSI
        let scale = isSI ? 1.0 : 3.280839895
        let units = isSI ? "m" : "ft"
        let source = ElevationSourceDescriptor.descriptor(for: sourceID)

        // Fetch preview values for writable ground junctions (including legacy `.unknown` and overridable pump/valve junctions so they appear in the diff table).
        // Never send reservoirs, tanks, derived/interpolated nodes, auto-vaults, or manual/imported/designed origins.
        var nodesToFetch: [(id: String, coord: GeoCoordinate)] = []
        for j in model.junctions {
            let cat = ElevationSemanticsTable.epanetJunctionCategory(nodeID: j.id, in: model)
            let origin = model.elevationProvenance[j.id]?.origin
            if origin == .derived { continue } // T5: never send interpolated/derived nodes to elevation source
            if Self.isAutoVaultJunction(j) { continue }
            if ElevationSemanticsTable.canFetchWrite(element: cat, field: .groundElevation, existingOrigin: origin, allowUnknown: true, allowPumpOrValveOverride: true) {
                nodesToFetch.append((j.id, tf.toWGS84(Point2D(x: j.x, y: j.y))))
            }
        }

        let batch = await fetchValidatedElevations(nodes: nodesToFetch, sourceID: sourceID, config: config)
        var fetchedUnitsByNode: [String: Double] = [:]
        for (id, m) in batch.validMetersByNode {
            fetchedUnitsByNode[id] = (m * scale * 100.0).rounded() / 100.0
        }
        let failureByNode = Dictionary(uniqueKeysWithValues: batch.failures.map { ($0.nodeID, $0) })

        var rows: [ElevationDiffRow] = []
        for j in model.junctions {
            let cat = ElevationSemanticsTable.epanetJunctionCategory(nodeID: j.id, in: model)
            let isPumpOrValve = (cat == .epanetPumpEndJunction || cat == .epanetValveEndJunction) || ElevationSemanticsTable.isPumpStationNode(j.id, in: model)
            let pol: ElevationFieldPolicy = isPumpOrValve ? .nonWritableByDefaultOverridable : ElevationSemanticsTable.policy(for: cat, field: .groundElevation)
            let origin = model.elevationProvenance[j.id]?.origin
            let label = cat == .epanetPumpEndJunction ? "Pump End Junction" : (cat == .epanetValveEndJunction ? "Valve End Junction" : (isPumpOrValve ? "Pump Station Junction" : "Junction"))

            if origin == .derived {
                rows.append(ElevationDiffRow(
                    nodeID: j.id, elementLabel: label, oldValue: j.elevation, newValue: nil,
                    oldOrigin: origin, policy: pol, canApply: false, selectedByDefault: false,
                    skipReason: "Protected: derived interpolated node (not sent to source)"
                ))
            } else if Self.isAutoVaultJunction(j) {
                rows.append(ElevationDiffRow(
                    nodeID: j.id, elementLabel: label, oldValue: j.elevation, newValue: nil,
                    oldOrigin: origin ?? .designed, policy: .neverOverwrite, canApply: false, selectedByDefault: false,
                    skipReason: "Protected: calibrated PRV/booster vault node"
                ))
            } else if !ElevationSemanticsTable.canFetchWrite(element: cat, field: .groundElevation, existingOrigin: origin, allowUnknown: true, allowPumpOrValveOverride: true) {
                rows.append(ElevationDiffRow(
                    nodeID: j.id, elementLabel: label, oldValue: j.elevation, newValue: nil,
                    oldOrigin: origin, policy: pol, canApply: false, selectedByDefault: false,
                    skipReason: "Protected: \(origin?.displayName.lowercased() ?? "manual") origin"
                ))
            } else if let fail = failureByNode[j.id] {
                rows.append(ElevationDiffRow(
                    nodeID: j.id, elementLabel: label, oldValue: j.elevation, newValue: nil,
                    oldOrigin: origin, policy: pol, canApply: false, selectedByDefault: false,
                    skipReason: "Fetch failed: \(fail.reason)"
                ))
            } else if let newVal = fetchedUnitsByNode[j.id] {
                if isPumpOrValve {
                    rows.append(ElevationDiffRow(
                        nodeID: j.id, elementLabel: label, oldValue: j.elevation, newValue: newVal,
                        oldOrigin: origin, policy: .nonWritableByDefaultOverridable, canApply: false, selectedByDefault: false, isPumpOrValveOverrideable: true,
                        skipReason: "Protected by default: pump/valve-connected junction (overridable per node with confirmation)"
                    ))
                } else if origin == .unknown {
                    rows.append(ElevationDiffRow(
                        nodeID: j.id, elementLabel: label, oldValue: j.elevation, newValue: newVal,
                        oldOrigin: origin, policy: pol, canApply: true, selectedByDefault: false,
                        skipReason: "Unknown origin (legacy file) — unselected by default; requires explicit confirmation"
                    ))
                } else {
                    rows.append(ElevationDiffRow(
                        nodeID: j.id, elementLabel: label, oldValue: j.elevation, newValue: newVal,
                        oldOrigin: origin, policy: pol, canApply: true, selectedByDefault: true, skipReason: nil
                    ))
                }
            }
        }

        for r in model.reservoirs {
            let origin = model.elevationProvenance[r.id]?.origin
            rows.append(ElevationDiffRow(
                nodeID: r.id, elementLabel: "Reservoir (Head)", oldValue: r.totalHead, newValue: nil,
                oldOrigin: origin, policy: .neverOverwrite, canApply: false,
                skipReason: "Protected: reservoir water level (never overwritten by fetch)"
            ))
        }
        for t in model.tanks {
            let origin = model.elevationProvenance[t.id]?.origin
            rows.append(ElevationDiffRow(
                nodeID: t.id, elementLabel: "Tank (Base Elev)", oldValue: t.elevation, newValue: nil,
                oldOrigin: origin, policy: .neverOverwrite, canApply: false,
                skipReason: "Protected: tank base elevation (never overwritten by fetch)"
            ))
        }

        let scaleToM = isSI ? 1.0 : 0.3048
        let spatial = ElevationSpatialAnalysis.analyze(
            edgeLengthsMeters: model.pipes.map { $0.length * scaleToM },
            allNodeIDs: model.allNodeIDs,
            provenance: model.elevationProvenance,
            sourceResolutionMeters: source.resolutionMeters
        )
        let prevSource = model.elevationMetadata.sourceName
        let isSwitch = prevSource != "Unknown" && !prevSource.isEmpty && prevSource != source.name

        return ElevationFetchPreview(
            source: source,
            units: units,
            timestamp: batch.timestamp,
            rows: rows,
            failures: batch.failures,
            medianNodeSpacingMeters: spatial.medianSpacingMeters,
            spacingBelowSourceResolution: spatial.isBelowSourceResolution,
            spacingWarning: spatial.warningMessage,
            hasDerivedData: Self.isDesignedEPANETModel(model, hasDesignResult: model.elevationMetadata.derivedDataStatus != .none),
            isSourceSwitch: isSwitch,
            previousSourceName: isSwitch ? prevSource : nil,
            fetchedValuesByNode: fetchedUnitsByNode
        )
    }

    /// Builds a full diff preview for a SWMM model without mutating it.
    /// Only ground (`groundRaw`) is ever considered writable; inverts, rims, depths, outfall inverts,
    /// derived/interpolated nodes, and non-fetched/non-empty origins are strictly protected (T1, T2, T5).
    public func previewSWMM(
        model: SWMMModel,
        crs: CRSDefinition,
        sourceID: ElevationSourceID,
        config: MapAPIConfiguration = MapAPISettingsStore.current
    ) async -> ElevationFetchPreview {
        let tf = CoordinateTransform(crs: crs)
        let isSI = model.options.flowUnits.isSI
        let scale = isSI ? 1.0 : 3.280839895
        let units = isSI ? "m" : "ft"
        let source = ElevationSourceDescriptor.descriptor(for: sourceID)
        let insertedIDs = Self.insertedSpacingManholeIDs(in: model)

        var nodesToFetch: [(id: String, coord: GeoCoordinate)] = []
        for j in model.junctions {
            let origin = model.elevationProvenance[j.id]?.origin
            if origin == .derived || insertedIDs.contains(j.id) { continue } // T5: never send interpolated nodes
            if ElevationSemanticsTable.canFetchWrite(element: .swmmJunction, field: .swmmGround, existingOrigin: origin, allowUnknown: true) {
                nodesToFetch.append((j.id, tf.toWGS84(Point2D(x: j.x, y: j.y))))
            }
        }
        // Outfalls & storages: groundRaw is optional ground reference; invertElev is NEVER touched by a fetch.
        for o in model.outfalls {
            let origin = model.elevationProvenance[o.id]?.origin
            if ElevationSemanticsTable.canFetchWrite(element: .swmmOutfall, field: .swmmGround, existingOrigin: origin, allowUnknown: true) {
                nodesToFetch.append((o.id, tf.toWGS84(Point2D(x: o.x, y: o.y))))
            }
        }
        for s in model.storages {
            let origin = model.elevationProvenance[s.id]?.origin
            if ElevationSemanticsTable.canFetchWrite(element: .swmmStorage, field: .swmmGround, existingOrigin: origin, allowUnknown: true) {
                nodesToFetch.append((s.id, tf.toWGS84(Point2D(x: s.x, y: s.y))))
            }
        }

        let batch = await fetchValidatedElevations(nodes: nodesToFetch, sourceID: sourceID, config: config)
        var fetchedUnitsByNode: [String: Double] = [:]
        for (id, m) in batch.validMetersByNode {
            fetchedUnitsByNode[id] = (m * scale * 100.0).rounded() / 100.0
        }
        let failureByNode = Dictionary(uniqueKeysWithValues: batch.failures.map { ($0.nodeID, $0) })

        var rows: [ElevationDiffRow] = []
        for j in model.junctions {
            let origin = model.elevationProvenance[j.id]?.origin
            let pol = ElevationSemanticsTable.policy(for: .swmmJunction, field: .swmmGround)
            let oldVal = j.groundRaw ?? j.effectiveGroundRaw
            if origin == .derived || insertedIDs.contains(j.id) {
                rows.append(ElevationDiffRow(
                    nodeID: j.id, elementLabel: "Manhole (Ground)", oldValue: oldVal, newValue: nil,
                    oldOrigin: origin ?? .derived, policy: pol, canApply: false, selectedByDefault: false,
                    skipReason: "Protected: derived interpolated node (not sent to source)"
                ))
            } else if !ElevationSemanticsTable.canFetchWrite(element: .swmmJunction, field: .swmmGround, existingOrigin: origin, allowUnknown: true) {
                rows.append(ElevationDiffRow(
                    nodeID: j.id, elementLabel: "Manhole (Ground)", oldValue: oldVal, newValue: nil,
                    oldOrigin: origin, policy: pol, canApply: false, selectedByDefault: false,
                    skipReason: "Protected: \(origin?.displayName.lowercased() ?? "manual") origin"
                ))
            } else if let fail = failureByNode[j.id] {
                rows.append(ElevationDiffRow(
                    nodeID: j.id, elementLabel: "Manhole (Ground)", oldValue: oldVal, newValue: nil,
                    oldOrigin: origin, policy: pol, canApply: false, selectedByDefault: false,
                    skipReason: "Fetch failed: \(fail.reason)"
                ))
            } else if let newVal = fetchedUnitsByNode[j.id] {
                let isUnknown = (origin == .unknown)
                rows.append(ElevationDiffRow(
                    nodeID: j.id, elementLabel: "Manhole (Ground)", oldValue: oldVal, newValue: newVal,
                    oldOrigin: origin, policy: pol, canApply: true, selectedByDefault: !isUnknown,
                    skipReason: isUnknown ? "Unknown origin (legacy file) — unselected by default; requires explicit confirmation" : nil
                ))
            }
        }

        for o in model.outfalls {
            let origin = model.elevationProvenance[o.id]?.origin
            let pol = ElevationSemanticsTable.policy(for: .swmmOutfall, field: .swmmGround)
            let oldVal = o.groundRaw
            if !ElevationSemanticsTable.canFetchWrite(element: .swmmOutfall, field: .swmmGround, existingOrigin: origin, allowUnknown: true) {
                rows.append(ElevationDiffRow(
                    nodeID: o.id, elementLabel: "Outfall (Ground; Invert Protected)", oldValue: oldVal, newValue: nil,
                    oldOrigin: origin, policy: pol, canApply: false, selectedByDefault: false,
                    skipReason: "Protected: \(origin?.displayName.lowercased() ?? "manual") origin"
                ))
            } else if let fail = failureByNode[o.id] {
                rows.append(ElevationDiffRow(
                    nodeID: o.id, elementLabel: "Outfall (Ground; Invert Protected)", oldValue: oldVal, newValue: nil,
                    oldOrigin: origin, policy: pol, canApply: false, selectedByDefault: false,
                    skipReason: "Fetch failed: \(fail.reason)"
                ))
            } else if let newVal = fetchedUnitsByNode[o.id] {
                let isUnknown = (origin == .unknown)
                rows.append(ElevationDiffRow(
                    nodeID: o.id, elementLabel: "Outfall (Ground; Invert Protected)", oldValue: oldVal, newValue: newVal,
                    oldOrigin: origin, policy: pol, canApply: true, selectedByDefault: !isUnknown,
                    skipReason: isUnknown ? "Unknown origin (legacy file) — unselected by default; requires explicit confirmation" : nil
                ))
            }
        }

        for s in model.storages {
            let origin = model.elevationProvenance[s.id]?.origin
            let pol = ElevationSemanticsTable.policy(for: .swmmStorage, field: .swmmGround)
            let oldVal = s.groundRaw
            if !ElevationSemanticsTable.canFetchWrite(element: .swmmStorage, field: .swmmGround, existingOrigin: origin, allowUnknown: true) {
                rows.append(ElevationDiffRow(
                    nodeID: s.id, elementLabel: "Storage (Ground; Invert Protected)", oldValue: oldVal, newValue: nil,
                    oldOrigin: origin, policy: pol, canApply: false, selectedByDefault: false,
                    skipReason: "Protected: \(origin?.displayName.lowercased() ?? "manual") origin"
                ))
            } else if let fail = failureByNode[s.id] {
                rows.append(ElevationDiffRow(
                    nodeID: s.id, elementLabel: "Storage (Ground; Invert Protected)", oldValue: oldVal, newValue: nil,
                    oldOrigin: origin, policy: pol, canApply: false, selectedByDefault: false,
                    skipReason: "Fetch failed: \(fail.reason)"
                ))
            } else if let newVal = fetchedUnitsByNode[s.id] {
                let isUnknown = (origin == .unknown)
                rows.append(ElevationDiffRow(
                    nodeID: s.id, elementLabel: "Storage (Ground; Invert Protected)", oldValue: oldVal, newValue: newVal,
                    oldOrigin: origin, policy: pol, canApply: true, selectedByDefault: !isUnknown,
                    skipReason: isUnknown ? "Unknown origin (legacy file) — unselected by default; requires explicit confirmation" : nil
                ))
            }
        }

        let scaleToM = isSI ? 1.0 : 0.3048
        let spatial = ElevationSpatialAnalysis.analyze(
            edgeLengthsMeters: model.conduits.map { $0.length * scaleToM },
            allNodeIDs: model.allNodeIDs,
            provenance: model.elevationProvenance,
            sourceResolutionMeters: source.resolutionMeters
        )
        let prevSource = model.elevationMetadata.sourceName != "Unknown" ? model.elevationMetadata.sourceName : model.elevationSource
        let isSwitch = prevSource != "Unknown" && !prevSource.isEmpty && prevSource != source.name

        return ElevationFetchPreview(
            source: source,
            units: units,
            timestamp: batch.timestamp,
            rows: rows,
            failures: batch.failures,
            medianNodeSpacingMeters: spatial.medianSpacingMeters,
            spacingBelowSourceResolution: spatial.isBelowSourceResolution,
            spacingWarning: spatial.warningMessage,
            hasDerivedData: Self.isDesignedSWMMModel(model, hasDesignResult: model.elevationMetadata.derivedDataStatus != .none),
            isSourceSwitch: isSwitch,
            previousSourceName: isSwitch ? prevSource : nil,
            fetchedValuesByNode: fetchedUnitsByNode
        )
    }

    // MARK: - T3 & T4: Apply Preview with Explicit Outcome & One-Step Undo

    public struct EPANETElevationApplyResult: Sendable {
        public let model: NetworkModel
        public let undoSnapshot: EPANETElevationUndoSnapshot
        public let designResult: EPANETAutoDesignResult?
        public let wasBlocked: Bool
        public let appliedCount: Int
        public let failures: [ElevationFetchFailure]
        public let message: String
    }

    public struct SWMMElevationApplyResult: Sendable {
        public let model: SWMMModel
        public let undoSnapshot: SWMMElevationUndoSnapshot
        public let designResult: SWMMAutoDesignResult?
        public let wasBlocked: Bool
        public let appliedCount: Int
        public let failures: [ElevationFetchFailure]
        public let message: String
    }

    /// Applies an `ElevationFetchPreview` to an EPANET model, honoring `selectedNodeIDs` (nil = Apply All),
    /// explicit T4 `outcome`, `allowOverwriteUnknown` confirmation for legacy `.unknown`-origin nodes,
    /// per-node `overridePumpOrValveNodeIDs`, and returning a one-step `undoSnapshot` (T1–T7).
    public static func applyEPANETPreview(
        _ preview: ElevationFetchPreview,
        to current: NetworkModel,
        selectedNodeIDs: Set<String>? = nil,
        outcome: ElevationDerivedDataOutcome = .updateGroundMarkStale,
        standard: DesignStandard = .ilbank,
        allowOverwriteUnknown: Bool = false,
        overridePumpOrValveNodeIDs: Set<String> = []
    ) -> EPANETElevationApplyResult {
        let undo = EPANETElevationUndoSnapshot(model: current)
        if preview.hasDerivedData && outcome == .block {
            return EPANETElevationApplyResult(
                model: current,
                undoSnapshot: undo,
                designResult: nil,
                wasBlocked: true,
                appliedCount: 0,
                failures: preview.failures,
                message: "Elevation update blocked by engineer selection (existing derived data preserved)."
            )
        }

        let defaultApplyAllIDs = (allowOverwriteUnknown ? preview.applicableNodeIDs : preview.defaultSelectedNodeIDs).union(overridePumpOrValveNodeIDs)
        let targetIDs = selectedNodeIDs ?? defaultApplyAllIDs
        let rowMap = Dictionary(uniqueKeysWithValues: preview.rows.filter { ($0.canApply || ($0.isPumpOrValveOverrideable && overridePumpOrValveNodeIDs.contains($0.nodeID))) && targetIDs.contains($0.nodeID) }.map { ($0.nodeID, $0) })

        var updated = current
        var applied = 0

        for i in updated.junctions.indices {
            let id = updated.junctions[i].id
            guard let row = rowMap[id], let newVal = row.newValue else { continue }
            let cat = ElevationSemanticsTable.epanetJunctionCategory(nodeID: id, in: updated)
            let isPumpOrValve = (cat == .epanetPumpEndJunction || cat == .epanetValveEndJunction) || ElevationSemanticsTable.isPumpStationNode(id, in: updated)
            let existingOrigin = updated.elevationProvenance[id]?.origin
            let allowOverride = overridePumpOrValveNodeIDs.contains(id)
            if isPumpOrValve && !allowOverride { continue }
            guard ElevationSemanticsTable.canFetchWrite(
                element: cat,
                field: .groundElevation,
                existingOrigin: existingOrigin,
                allowUnknown: allowOverwriteUnknown,
                allowPumpOrValveOverride: allowOverride
            ) else {
                continue
            }
            updated.junctions[i].elevation = newVal
            updated.elevationProvenance[id] = ElevationProvenance(
                value: newVal,
                rawFetchedValue: newVal,
                origin: .fetched,
                sourceName: preview.source.name,
                sourceResolutionMeters: preview.source.resolutionMeters,
                verticalReference: preview.source.verticalReference,
                units: preview.units,
                timestamp: preview.timestamp
            )
            applied += 1
        }

        // Reservoirs & Tanks are NEVER modified by a fetch (T1).

        // Update project metadata (T6, T7, T9)
        updated.elevationMetadata.sourceID = preview.source.id.rawValue
        updated.elevationMetadata.sourceName = preview.source.name
        updated.elevationMetadata.sourceResolutionMeters = preview.source.resolutionMeters
        updated.elevationMetadata.verticalReference = preview.source.verticalReference
        updated.elevationMetadata.isSurfaceModel = preview.source.isSurfaceModel
        updated.elevationMetadata.elevationUnits = preview.units
        updated.elevationMetadata.lastFetchTimestamp = preview.timestamp
        updated.elevationMetadata.failedFetches = preview.failures
        updated.elevationMetadata.medianNodeSpacingMeters = preview.medianNodeSpacingMeters
        updated.elevationMetadata.spacingBelowSourceResolution = preview.spacingBelowSourceResolution

        if preview.hasDerivedData && applied > 0 {
            switch outcome {
            case .block:
                break
            case .updateGroundMarkStale:
                updated.elevationMetadata.derivedDataStatus = .stale
                updated.elevationMetadata.derivedDataTimestamp = preview.timestamp
            case .applyAndRerun:
                let redesigned = NetworkAutoDesigner().autoDesignEPANET(model: updated, standard: standard)
                var finalModel = redesigned.model
                finalModel.elevationMetadata.derivedDataStatus = .recomputed
                finalModel.elevationMetadata.derivedDataTimestamp = ElevationTimestamp.nowISO8601()
                return EPANETElevationApplyResult(
                    model: finalModel,
                    undoSnapshot: undo,
                    designResult: redesigned,
                    wasBlocked: false,
                    appliedCount: applied,
                    failures: preview.failures,
                    message: "Applied \(applied) ground elevation(s) from \(preview.source.name) and re-ran \(standard.shortName) Auto-Design (recomputed)."
                )
            }
        }

        let staleNote = (updated.elevationMetadata.derivedDataStatus == .stale) ? " Derived data marked stale." : ""
        return EPANETElevationApplyResult(
            model: updated,
            undoSnapshot: undo,
            designResult: nil,
            wasBlocked: false,
            appliedCount: applied,
            failures: preview.failures,
            message: "Applied \(applied) junction ground elevation(s) from \(preview.source.name) (\(Int(preview.source.resolutionMeters)) m).\(staleNote)"
        )
    }

    /// Applies an `ElevationFetchPreview` to a SWMM model, honoring `selectedNodeIDs`, explicit T4 `outcome`,
    /// preserving all SWMM inverts/rims/depths/outfall inverts (T1), re-interpolating `.derived` nodes (T5),
    /// and returning a one-step `undoSnapshot` (T3).
    public static func applySWMMPreview(
        _ preview: ElevationFetchPreview,
        to current: SWMMModel,
        selectedNodeIDs: Set<String>? = nil,
        outcome: ElevationDerivedDataOutcome = .updateGroundMarkStale,
        standard: DesignStandard = .ilbank,
        allowOverwriteUnknown: Bool = false
    ) -> SWMMElevationApplyResult {
        let undo = SWMMElevationUndoSnapshot(model: current)
        if preview.hasDerivedData && outcome == .block {
            return SWMMElevationApplyResult(
                model: current,
                undoSnapshot: undo,
                designResult: nil,
                wasBlocked: true,
                appliedCount: 0,
                failures: preview.failures,
                message: "Elevation update blocked by engineer selection (existing graded inverts and derived data preserved)."
            )
        }

        let targetIDs = selectedNodeIDs ?? (allowOverwriteUnknown ? preview.applicableNodeIDs : preview.defaultSelectedNodeIDs)
        let applicableMap = Dictionary(uniqueKeysWithValues: preview.rows.filter { $0.canApply && targetIDs.contains($0.nodeID) }.map { ($0.nodeID, $0) })

        var updated = current
        var applied = 0
        var derivedIDs = Self.insertedSpacingManholeIDs(in: updated)
        for (id, p) in updated.elevationProvenance where p.origin == .derived {
            derivedIDs.insert(id)
        }

        var baseGround: [String: Double] = [:]

        for i in updated.junctions.indices {
            let id = updated.junctions[i].id
            if derivedIDs.contains(id) {
                baseGround[id] = updated.junctions[i].effectiveGroundRaw
                continue
            }
            if let row = applicableMap[id], let newVal = row.newValue,
               ElevationSemanticsTable.canFetchWrite(element: .swmmJunction, field: .swmmGround, existingOrigin: updated.elevationProvenance[id]?.origin, allowUnknown: allowOverwriteUnknown) {
                updated.junctions[i].groundRaw = newVal
                updated.elevationProvenance[id] = ElevationProvenance(
                    value: newVal,
                    rawFetchedValue: newVal,
                    origin: .fetched,
                    sourceName: preview.source.name,
                    sourceResolutionMeters: preview.source.resolutionMeters,
                    verticalReference: preview.source.verticalReference,
                    units: preview.units,
                    timestamp: preview.timestamp
                )
                baseGround[id] = newVal
                applied += 1
            } else {
                baseGround[id] = updated.junctions[i].effectiveGroundRaw
            }
        }

        // Outfalls & Storages: NEVER modify invertElev or maxDepth; only record groundRaw when allowed.
        for i in updated.outfalls.indices {
            let id = updated.outfalls[i].id
            if let row = applicableMap[id], let newVal = row.newValue,
               ElevationSemanticsTable.canFetchWrite(element: .swmmOutfall, field: .swmmGround, existingOrigin: updated.elevationProvenance[id]?.origin, allowUnknown: allowOverwriteUnknown) {
                updated.outfalls[i].groundRaw = newVal
                updated.elevationProvenance[id] = ElevationProvenance(
                    value: newVal,
                    rawFetchedValue: newVal,
                    origin: .fetched,
                    sourceName: preview.source.name,
                    sourceResolutionMeters: preview.source.resolutionMeters,
                    verticalReference: preview.source.verticalReference,
                    units: preview.units,
                    timestamp: preview.timestamp
                )
                baseGround[id] = newVal
                applied += 1
            } else {
                baseGround[id] = updated.outfalls[i].effectiveGroundRaw
            }
        }

        for i in updated.storages.indices {
            let id = updated.storages[i].id
            if let row = applicableMap[id], let newVal = row.newValue,
               ElevationSemanticsTable.canFetchWrite(element: .swmmStorage, field: .swmmGround, existingOrigin: updated.elevationProvenance[id]?.origin, allowUnknown: allowOverwriteUnknown) {
                updated.storages[i].groundRaw = newVal
                updated.elevationProvenance[id] = ElevationProvenance(
                    value: newVal,
                    rawFetchedValue: newVal,
                    origin: .fetched,
                    sourceName: preview.source.name,
                    sourceResolutionMeters: preview.source.resolutionMeters,
                    verticalReference: preview.source.verticalReference,
                    units: preview.units,
                    timestamp: preview.timestamp
                )
                baseGround[id] = newVal
                applied += 1
            } else {
                baseGround[id] = updated.storages[i].effectiveGroundRaw
            }
        }

        // T5: Re-interpolate derived/subdivided nodes along chainage without ever sending them to the elevation source.
        if !derivedIDs.isEmpty {
            interpolateInsertedNodesGroundRaw(&updated, insertedIDs: derivedIDs, baseGround: baseGround, units: preview.units, timestamp: preview.timestamp)
        }

        // Update project metadata
        updated.elevationSource = preview.source.name
        updated.elevationResolutionMeters = preview.source.resolutionMeters
        updated.elevationMetadata.sourceID = preview.source.id.rawValue
        updated.elevationMetadata.sourceName = preview.source.name
        updated.elevationMetadata.sourceResolutionMeters = preview.source.resolutionMeters
        updated.elevationMetadata.verticalReference = preview.source.verticalReference
        updated.elevationMetadata.isSurfaceModel = preview.source.isSurfaceModel
        updated.elevationMetadata.elevationUnits = preview.units
        updated.elevationMetadata.lastFetchTimestamp = preview.timestamp
        updated.elevationMetadata.failedFetches = preview.failures
        updated.elevationMetadata.medianNodeSpacingMeters = preview.medianNodeSpacingMeters
        updated.elevationMetadata.spacingBelowSourceResolution = preview.spacingBelowSourceResolution

        if preview.hasDerivedData && applied > 0 {
            switch outcome {
            case .block:
                break
            case .updateGroundMarkStale:
                updated.elevationMetadata.derivedDataStatus = .stale
                updated.elevationMetadata.derivedDataTimestamp = preview.timestamp
            case .applyAndRerun:
                let redesigned = NetworkAutoDesigner().autoDesignSWMM(model: updated, standard: standard)
                var finalModel = redesigned.model
                finalModel.elevationMetadata.derivedDataStatus = .recomputed
                finalModel.elevationMetadata.derivedDataTimestamp = ElevationTimestamp.nowISO8601()
                return SWMMElevationApplyResult(
                    model: finalModel,
                    undoSnapshot: undo,
                    designResult: redesigned,
                    wasBlocked: false,
                    appliedCount: applied,
                    failures: preview.failures,
                    message: "Applied \(applied) ground elevation(s) from \(preview.source.name) and re-ran \(standard.shortName) SWMM Auto-Design (recomputed)."
                )
            }
        }

        let staleNote = (updated.elevationMetadata.derivedDataStatus == .stale) ? " Derived data marked stale." : ""
        return SWMMElevationApplyResult(
            model: updated,
            undoSnapshot: undo,
            designResult: nil,
            wasBlocked: false,
            appliedCount: applied,
            failures: preview.failures,
            message: "Applied \(applied) SWMM ground elevation(s) from \(preview.source.name) without modifying inverts/rims/depths.\(staleNote)"
        )
    }

    // MARK: - Hardened Convenience Population Methods (OSM Builder / Imports)

    /// Fetches raw DEM ground elevations per writable EPANET junction in model units (`m` or `ft`).
    public func fetchNodeGroundElevations(
        model: NetworkModel,
        crs: CRSDefinition,
        sourceID: ElevationSourceID? = nil,
        config: MapAPIConfiguration = MapAPISettingsStore.current
    ) async throws -> (groundByNode: [String: Double], sourceName: String, resolutionMeters: Double) {
        let sid = sourceID ?? resolvedSourceID(for: config)
        let preview = await previewEPANET(model: model, crs: crs, sourceID: sid, config: config)
        return (preview.fetchedValuesByNode, preview.source.name, preview.source.resolutionMeters)
    }

    /// Populates ground elevations on writable junctions in `model` using `crs` (T1, T2, T5, T7).
    /// Never overwrites reservoir totalHead, tank elevation/levels, or manual/derived elevations.
    public func populateNodeElevations(
        model: NetworkModel,
        crs: CRSDefinition,
        sourceID: ElevationSourceID? = nil,
        config: MapAPIConfiguration = MapAPISettingsStore.current
    ) async throws -> NetworkModel {
        let sid = sourceID ?? resolvedSourceID(for: config)
        let preview = await previewEPANET(model: model, crs: crs, sourceID: sid, config: config)
        return Self.applyEPANETPreview(preview, to: model, outcome: .updateGroundMarkStale).model
    }

    /// Populates ground elevations (`groundRaw`) and provenance on writable SWMM nodes using `crs` (T1, T2, T5, T7).
    /// Never overwrites SWMM invertElev, rimElev, maxDepth, or outfall invert.
    public func populateNodeElevations(
        swmmModel model: SWMMModel,
        crs: CRSDefinition,
        sourceID: ElevationSourceID? = nil,
        config: MapAPIConfiguration = MapAPISettingsStore.current
    ) async throws -> SWMMModel {
        let sid = sourceID ?? resolvedSourceID(for: config)
        let preview = await previewSWMM(model: model, crs: crs, sourceID: sid, config: config)
        return Self.applySWMMPreview(preview, to: model, outcome: .updateGroundMarkStale).model
    }

    // MARK: - Post-Design Detection & Legacy-Compatible Static Helpers

    public static func isDesignedSWMMModel(_ model: SWMMModel, hasDesignResult: Bool = false) -> Bool {
        if hasDesignResult { return true }
        if model.elevationMetadata.derivedDataStatus != .none { return true }
        if model.junctions.contains(where: { $0.groundDesign != nil }) { return true }
        if model.conduits.contains(where: { $0.outOffset > 0.05 || $0.inOffset > 0.05 }) { return true }
        return false
    }

    /// Identifies spacing-inserted intermediate manholes (degree-2 MH-* nodes with zero inflow, or origin == .derived).
    public static func insertedSpacingManholeIDs(in model: SWMMModel) -> Set<String> {
        var deg: [String: Int] = [:]
        for c in model.conduits {
            deg[c.fromNode, default: 0] += 1
            deg[c.toNode, default: 0] += 1
        }
        var out: Set<String> = []
        for j in model.junctions {
            if model.elevationProvenance[j.id]?.origin == .derived {
                out.insert(j.id)
            } else if j.id.hasPrefix("MH-") && abs(j.baseInflow) < 1e-6 && (deg[j.id] ?? 0) == 2 {
                out.insert(j.id)
            }
        }
        return out
    }

    /// Applies fetched DEM ground elevations to a SWMM model safely under the chosen post-design policy.
    /// Enforces T1 (never overwrites inverts on updateGroundOnly), T2 (origin protection), T4 (stale/recomputed), T5 (interpolated nodes).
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

        let ts = ElevationTimestamp.nowISO8601()
        let units = current.options.flowUnits.isSI ? "m" : "ft"
        let desc = ElevationSourceDescriptor.descriptor(matchingName: sourceName)
        let insertedIDs = insertedSpacingManholeIDs(in: current)
        var updated = current
        updated.elevationSource = sourceName
        updated.elevationResolutionMeters = resolutionMeters
        updated.elevationMetadata.sourceName = sourceName
        updated.elevationMetadata.sourceResolutionMeters = resolutionMeters
        updated.elevationMetadata.verticalReference = desc?.verticalReference
        updated.elevationMetadata.isSurfaceModel = desc?.isSurfaceModel
        updated.elevationMetadata.elevationUnits = units
        updated.elevationMetadata.lastFetchTimestamp = ts

        var origGround: [String: Double] = [:]
        for i in updated.junctions.indices {
            let id = updated.junctions[i].id
            let origin = updated.elevationProvenance[id]?.origin
            if !insertedIDs.contains(id),
               ElevationSemanticsTable.canFetchWrite(element: .swmmJunction, field: .swmmGround, existingOrigin: origin),
               let g = fetchedGroundByNode[id],
               case .success = ElevationValidation.validate(rawMeters: g, source: desc ?? .openMeteoGLO90) {
                let rg = (g * 100.0).rounded() / 100.0
                updated.junctions[i].groundRaw = rg
                updated.elevationProvenance[id] = ElevationProvenance(
                    value: rg, rawFetchedValue: rg, origin: .fetched,
                    sourceName: sourceName, sourceResolutionMeters: resolutionMeters,
                    verticalReference: desc?.verticalReference, units: units, timestamp: ts
                )
                origGround[id] = rg
            } else {
                origGround[id] = updated.junctions[i].effectiveGroundRaw
            }
        }
        for i in updated.outfalls.indices {
            let id = updated.outfalls[i].id
            let origin = updated.elevationProvenance[id]?.origin
            if ElevationSemanticsTable.canFetchWrite(element: .swmmOutfall, field: .swmmGround, existingOrigin: origin),
               let g = fetchedGroundByNode[id],
               case .success = ElevationValidation.validate(rawMeters: g, source: desc ?? .openMeteoGLO90) {
                let rg = (g * 100.0).rounded() / 100.0
                updated.outfalls[i].groundRaw = rg
                updated.elevationProvenance[id] = ElevationProvenance(
                    value: rg, rawFetchedValue: rg, origin: .fetched,
                    sourceName: sourceName, sourceResolutionMeters: resolutionMeters,
                    verticalReference: desc?.verticalReference, units: units, timestamp: ts
                )
                origGround[id] = rg
            } else {
                origGround[id] = updated.outfalls[i].effectiveGroundRaw
            }
        }
        for i in updated.storages.indices {
            let id = updated.storages[i].id
            let origin = updated.elevationProvenance[id]?.origin
            if ElevationSemanticsTable.canFetchWrite(element: .swmmStorage, field: .swmmGround, existingOrigin: origin),
               let g = fetchedGroundByNode[id],
               case .success = ElevationValidation.validate(rawMeters: g, source: desc ?? .openMeteoGLO90) {
                let rg = (g * 100.0).rounded() / 100.0
                updated.storages[i].groundRaw = rg
                updated.elevationProvenance[id] = ElevationProvenance(
                    value: rg, rawFetchedValue: rg, origin: .fetched,
                    sourceName: sourceName, sourceResolutionMeters: resolutionMeters,
                    verticalReference: desc?.verticalReference, units: units, timestamp: ts
                )
                origGround[id] = rg
            } else {
                origGround[id] = updated.storages[i].effectiveGroundRaw
            }
        }

        if !insertedIDs.isEmpty {
            interpolateInsertedNodesGroundRaw(&updated, insertedIDs: insertedIDs, baseGround: origGround, units: units, timestamp: ts)
        }

        if designed && policy == .updateOriginalAndInterpolate {
            updated.elevationMetadata.derivedDataStatus = .stale
            updated.elevationMetadata.derivedDataTimestamp = ts
            return SWMMPostDesignElevationResult(
                model: updated,
                designResult: nil,
                wasBlocked: false,
                message: "Updated raw ground on original nodes from \(sourceName) while preserving graded inverts and interpolated MH-* nodes. Derived data marked stale."
            )
        }

        if designed && policy == .resetAndRedesign {
            let redesigned = NetworkAutoDesigner().autoDesignSWMM(model: updated, standard: standard)
            var finalModel = redesigned.model
            finalModel.elevationMetadata.derivedDataStatus = .recomputed
            finalModel.elevationMetadata.derivedDataTimestamp = ElevationTimestamp.nowISO8601()
            return SWMMPostDesignElevationResult(
                model: finalModel,
                designResult: redesigned,
                wasBlocked: false,
                message: "Updated elevations from \(sourceName) and re-ran \(standard.shortName) Auto-Design (recomputed)."
            )
        }

        return SWMMPostDesignElevationResult(
            model: updated,
            designResult: nil,
            wasBlocked: false,
            message: "Updated SWMM ground elevations from \(sourceName) without modifying inverts, rims, or depths."
        )
    }

    public static func interpolateInsertedNodesGroundRaw(
        _ model: inout SWMMModel,
        insertedIDs: Set<String>,
        baseGround: [String: Double],
        units: String = "m",
        timestamp: String = ElevationTimestamp.nowISO8601()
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
            let id = model.junctions[i].id
            if let g = interpGround[id] {
                model.junctions[i].groundRaw = g
                let existingRaw = model.elevationProvenance[id]?.rawFetchedValue
                model.elevationProvenance[id] = ElevationProvenance(
                    value: g,
                    rawFetchedValue: existingRaw,
                    origin: .derived,
                    sourceName: model.elevationMetadata.sourceName == "Unknown" ? nil : model.elevationMetadata.sourceName,
                    sourceResolutionMeters: model.elevationMetadata.sourceResolutionMeters > 0 ? model.elevationMetadata.sourceResolutionMeters : nil,
                    verticalReference: model.elevationMetadata.verticalReference,
                    units: units,
                    timestamp: timestamp
                )
            }
        }
    }

    // MARK: - EPANET Post-Design Guard & Legacy-Compatible Static Helper

    public static func isDesignedEPANETModel(_ model: NetworkModel, hasDesignResult: Bool = false) -> Bool {
        if hasDesignResult { return true }
        if model.elevationMetadata.derivedDataStatus != .none { return true }
        if model.valves.contains(where: { $0.description.lowercased().contains("auto-placed") || $0.id.hasPrefix("PRV-") }) { return true }
        if model.pumps.contains(where: { $0.description.lowercased().contains("auto-placed") || $0.id.hasPrefix("PMP-BOOST-") }) { return true }
        if model.tanks.contains(where: { $0.description.lowercased().contains("auto-placed") || $0.id.hasPrefix("T-HILL-") }) { return true }
        return false
    }

    public static func isAutoVaultJunction(_ j: Junction) -> Bool {
        j.id.hasPrefix("J-PRV-IN-") || j.id.hasPrefix("J-PRV-OUT-")
            || j.id.hasPrefix("J-PMP-IN-") || j.id.hasPrefix("J-PMP-OUT-")
            || j.description.lowercased().contains("auto-placed")
    }

    /// Applies fetched DEM ground elevations to an EPANET model strictly obeying T1–T5:
    /// Never writes reservoir totalHead, never writes tank elevation or levels, never overwrites manual/derived junctions.
    public static func applyFetchedEPANETElevations(
        to current: NetworkModel,
        fetchedGroundByNode: [String: Double],
        sourceName: String,
        resolutionMeters: Double,
        hasDesignResult: Bool,
        policy: EPANETPostDesignElevationPolicy = .block,
        standard: DesignStandard = .ilbank
    ) -> EPANETPostDesignElevationResult {
        let designed = isDesignedEPANETModel(current, hasDesignResult: hasDesignResult)
        if designed && policy == .block {
            return EPANETPostDesignElevationResult(
                model: current,
                designResult: nil,
                wasBlocked: true,
                message: "Get Altitudes blocked: this water network has calibrated Auto-Design HGL/PRVs/boosters. Fetching raw DEM altitudes directly would shift pressure zones."
            )
        }

        let ts = ElevationTimestamp.nowISO8601()
        let units = current.hydraulics.flowUnits.isSI ? "m" : "ft"
        let desc = ElevationSourceDescriptor.descriptor(matchingName: sourceName)
        var updated = current
        var updatedJunctions = 0

        for i in updated.junctions.indices {
            let j = updated.junctions[i]
            if isAutoVaultJunction(j) { continue }
            let cat = ElevationSemanticsTable.epanetJunctionCategory(nodeID: j.id, in: updated)
            let existingOrigin = updated.elevationProvenance[j.id]?.origin
            guard ElevationSemanticsTable.canFetchWrite(element: cat, field: .groundElevation, existingOrigin: existingOrigin) else {
                continue
            }
            if let g = fetchedGroundByNode[j.id], case .success = ElevationValidation.validate(rawMeters: g, source: desc ?? .openMeteoGLO90) {
                let rounded = (g * 100.0).rounded() / 100.0
                updated.junctions[i].elevation = rounded
                updated.elevationProvenance[j.id] = ElevationProvenance(
                    value: rounded,
                    rawFetchedValue: rounded,
                    origin: .fetched,
                    sourceName: sourceName,
                    sourceResolutionMeters: resolutionMeters,
                    verticalReference: desc?.verticalReference,
                    units: units,
                    timestamp: ts
                )
                updatedJunctions += 1
            }
        }

        // T1: Tanks and Reservoirs are NEVER written by a fetch.

        updated.elevationMetadata.sourceName = sourceName
        updated.elevationMetadata.sourceResolutionMeters = resolutionMeters
        updated.elevationMetadata.verticalReference = desc?.verticalReference
        updated.elevationMetadata.isSurfaceModel = desc?.isSurfaceModel
        updated.elevationMetadata.elevationUnits = units
        updated.elevationMetadata.lastFetchTimestamp = ts

        if designed && policy == .resetAndRedesign {
            let redesigned = NetworkAutoDesigner().autoDesignEPANET(model: updated, standard: standard)
            var finalModel = redesigned.model
            finalModel.elevationMetadata.derivedDataStatus = .recomputed
            finalModel.elevationMetadata.derivedDataTimestamp = ElevationTimestamp.nowISO8601()
            return EPANETPostDesignElevationResult(
                model: finalModel,
                designResult: redesigned,
                wasBlocked: false,
                message: "Updated junction ground elevations from \(sourceName) and re-ran \(standard.shortName) Water Auto-Design (recomputed)."
            )
        }

        if designed && updatedJunctions > 0 {
            updated.elevationMetadata.derivedDataStatus = .stale
            updated.elevationMetadata.derivedDataTimestamp = ts
        }

        return EPANETPostDesignElevationResult(
            model: updated,
            designResult: nil,
            wasBlocked: false,
            message: "Updated elevations for \(updatedJunctions) junction(s) from \(sourceName) while preserving reservoir HGL, tanks & PRV/booster vaults."
        )
    }
}

public enum EPANETPostDesignElevationPolicy: String, Sendable {
    case block
    case updateJunctionsPreserveHGL
    case resetAndRedesign
}

public struct EPANETPostDesignElevationResult: Sendable {
    public let model: NetworkModel
    public let designResult: EPANETAutoDesignResult?
    public let wasBlocked: Bool
    public let message: String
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
