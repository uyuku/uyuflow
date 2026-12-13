import Foundation

// MARK: - T1: Data-Driven Element Semantics Table

/// Policy governing whether an elevation fetch may write to a specific element field.
public enum ElevationFieldPolicy: String, Codable, Hashable, Sendable {
    /// Ground elevation field; writable by a fetch only when existing origin is `.fetched` or empty (`.unknown` requires explicit confirmation).
    case writableGround = "writable_ground"
    /// Junction directly connected to a pump or valve; non-writable by default and overridable per node with a visible confirmation prompt.
    case nonWritableByDefaultOverridable = "non_writable_by_default_overridable"
    /// Non-ground hydraulic/designed field (reservoir head, tank elevation/levels, SWMM invert/rim/depth, outfall invert).
    case neverOverwrite = "never_overwrite"
}

/// Element categories covered by the elevation semantics table.
public enum ElevationElementCategory: String, CaseIterable, Codable, Hashable, Sendable {
    case epanetJunction = "epanet_junction"
    case epanetReservoir = "epanet_reservoir"
    case epanetTank = "epanet_tank"
    case epanetPumpEndJunction = "epanet_pump_end_junction"
    case epanetValveEndJunction = "epanet_valve_end_junction"
    case swmmJunction = "swmm_junction"
    case swmmOutfall = "swmm_outfall"
    case swmmStorage = "swmm_storage"
}

/// Element fields governed by the elevation semantics table.
public enum ElevationFieldKind: String, CaseIterable, Codable, Hashable, Sendable {
    case groundElevation = "ground_elevation"
    case totalHead = "total_head"
    case tankElevation = "tank_elevation"
    case tankLevels = "tank_levels"
    case swmmGround = "swmm_ground"
    case swmmInvert = "swmm_invert"
    case swmmRim = "swmm_rim"
    case swmmDepth = "swmm_depth"
}

/// Single row in the data-driven elevation semantics table.
public struct ElevationFieldRule: Hashable, Codable, Sendable {
    public let engine: ProjectEngineMode
    public let element: ElevationElementCategory
    public let field: ElevationFieldKind
    public let policy: ElevationFieldPolicy
    public let rationale: String

    public init(
        engine: ProjectEngineMode,
        element: ElevationElementCategory,
        field: ElevationFieldKind,
        policy: ElevationFieldPolicy,
        rationale: String
    ) {
        self.engine = engine
        self.element = element
        self.field = field
        self.policy = policy
        self.rationale = rationale
    }
}

/// Single data-driven source of truth mapping each element type and field to what an elevation fetch may do (T1).
public enum ElevationSemanticsTable {
    public static let rules: [ElevationFieldRule] = [
        // EPANET
        ElevationFieldRule(
            engine: .epanet,
            element: .epanetJunction,
            field: .groundElevation,
            policy: .writableGround,
            rationale: "Junction elevation represents ground level and is writable when origin is fetched or empty."
        ),
        ElevationFieldRule(
            engine: .epanet,
            element: .epanetReservoir,
            field: .totalHead,
            policy: .neverOverwrite,
            rationale: "Reservoir total head is a water surface elevation / HGL and is never written by a fetch."
        ),
        ElevationFieldRule(
            engine: .epanet,
            element: .epanetTank,
            field: .tankElevation,
            policy: .neverOverwrite,
            rationale: "Tank base elevation is an engineered structural level and is never written by a fetch."
        ),
        ElevationFieldRule(
            engine: .epanet,
            element: .epanetTank,
            field: .tankLevels,
            policy: .neverOverwrite,
            rationale: "Tank initial, minimum, and maximum water levels are never written by a fetch."
        ),
        ElevationFieldRule(
            engine: .epanet,
            element: .epanetPumpEndJunction,
            field: .groundElevation,
            policy: .nonWritableByDefaultOverridable,
            rationale: "Junctions directly connected to a pump are non-writable by default (overridable per node with a visible confirmation prompt), regardless of manual flag."
        ),
        ElevationFieldRule(
            engine: .epanet,
            element: .epanetValveEndJunction,
            field: .groundElevation,
            policy: .nonWritableByDefaultOverridable,
            rationale: "Junctions directly connected to a valve are non-writable by default (overridable per node with a visible confirmation prompt), regardless of manual flag."
        ),

        // SWMM
        ElevationFieldRule(
            engine: .swmm,
            element: .swmmJunction,
            field: .swmmGround,
            policy: .writableGround,
            rationale: "SWMM node ground (groundRaw) is writable when origin is fetched or empty."
        ),
        ElevationFieldRule(
            engine: .swmm,
            element: .swmmJunction,
            field: .swmmInvert,
            policy: .neverOverwrite,
            rationale: "SWMM manhole invert elevation is derived or designed and is never written by a fetch."
        ),
        ElevationFieldRule(
            engine: .swmm,
            element: .swmmJunction,
            field: .swmmRim,
            policy: .neverOverwrite,
            rationale: "SWMM rim elevation is derived (invert + depth) and is never written by a fetch."
        ),
        ElevationFieldRule(
            engine: .swmm,
            element: .swmmJunction,
            field: .swmmDepth,
            policy: .neverOverwrite,
            rationale: "SWMM manhole depth is derived or designed and is never written by a fetch."
        ),
        ElevationFieldRule(
            engine: .swmm,
            element: .swmmOutfall,
            field: .swmmGround,
            policy: .writableGround,
            rationale: "SWMM outfall ground reference (groundRaw) may be recorded without touching outfall invert."
        ),
        ElevationFieldRule(
            engine: .swmm,
            element: .swmmOutfall,
            field: .swmmInvert,
            policy: .neverOverwrite,
            rationale: "SWMM outfall invert elevation is a boundary condition and is never written by a fetch."
        ),
        ElevationFieldRule(
            engine: .swmm,
            element: .swmmStorage,
            field: .swmmGround,
            policy: .writableGround,
            rationale: "SWMM storage ground reference (groundRaw) may be recorded without touching invert or depth."
        ),
        ElevationFieldRule(
            engine: .swmm,
            element: .swmmStorage,
            field: .swmmInvert,
            policy: .neverOverwrite,
            rationale: "SWMM storage invert elevation is engineered and is never written by a fetch."
        ),
        ElevationFieldRule(
            engine: .swmm,
            element: .swmmStorage,
            field: .swmmRim,
            policy: .neverOverwrite,
            rationale: "SWMM storage rim elevation is derived and is never written by a fetch."
        ),
        ElevationFieldRule(
            engine: .swmm,
            element: .swmmStorage,
            field: .swmmDepth,
            policy: .neverOverwrite,
            rationale: "SWMM storage depth is engineered and is never written by a fetch."
        )
    ]

    /// Looks up the policy for an element category and field. Unlisted pairs fail safe to `.neverOverwrite`.
    public static func policy(
        for element: ElevationElementCategory,
        field: ElevationFieldKind
    ) -> ElevationFieldPolicy {
        rules.first { $0.element == element && $0.field == field }?.policy ?? .neverOverwrite
    }

    /// Returns true if an elevation fetch is permitted to write to `(element, field)` given the existing origin.
    /// Enforces T1 (element semantics), T2 (origin protection), legacy `.unknown` confirmation, and pump/valve default protection.
    public static func canFetchWrite(
        element: ElevationElementCategory,
        field: ElevationFieldKind,
        existingOrigin: ElevationOrigin?,
        allowUnknown: Bool = false,
        allowPumpOrValveOverride: Bool = false
    ) -> Bool {
        let pol = policy(for: element, field: field)
        switch pol {
        case .neverOverwrite:
            return false
        case .writableGround:
            guard let origin = existingOrigin else { return true }
            if origin == .fetched { return true }
            if origin == .unknown { return allowUnknown }
            return false
        case .nonWritableByDefaultOverridable:
            guard allowPumpOrValveOverride else { return false }
            guard let origin = existingOrigin else { return true }
            if origin == .fetched { return true }
            if origin == .unknown { return allowUnknown }
            return false
        }
    }

    public static func isPumpEndNode(_ nodeID: String, in model: NetworkModel) -> Bool {
        model.pumps.contains { $0.startNode == nodeID || $0.endNode == nodeID }
    }

    public static func isValveEndNode(_ nodeID: String, in model: NetworkModel) -> Bool {
        model.valves.contains { $0.startNode == nodeID || $0.endNode == nodeID }
    }

    public static func isPumpStationNode(_ nodeID: String, in model: NetworkModel) -> Bool {
        if isPumpEndNode(nodeID, in: model) { return true }
        let upper = nodeID.uppercased()
        if upper.contains("PMP") || upper.contains("PUMP") || upper.contains("BOOST") || upper.hasPrefix("PS-") || upper.hasPrefix("PS_") { return true }
        if let j = model.junctions.first(where: { $0.id == nodeID }) {
            let desc = j.description.lowercased()
            if desc.contains("pump") || desc.contains("booster") { return true }
        }
        return false
    }

    public static func isPumpStationNode(_ nodeID: String, in model: SWMMModel) -> Bool {
        if model.pumps.contains(where: { $0.fromNode == nodeID || $0.toNode == nodeID }) { return true }
        let upper = nodeID.uppercased()
        return upper.contains("PMP") || upper.contains("PUMP") || upper.contains("LIFT")
    }

    /// Determines the element category for an EPANET junction (checking pump/valve adjacency).
    public static func epanetJunctionCategory(nodeID: String, in model: NetworkModel) -> ElevationElementCategory {
        if isPumpEndNode(nodeID, in: model) { return .epanetPumpEndJunction }
        if isValveEndNode(nodeID, in: model) { return .epanetValveEndJunction }
        return .epanetJunction
    }

    // MARK: - T8: Auto-Alt Disposition

    public static func autoAltDisposition(
        epanetKind: ElementKind,
        isPumpStationNode: Bool = false
    ) -> AutoAltDisposition {
        switch epanetKind {
        case .reservoir:
            return .requireManualEntry(reason: "Reservoir total head is a water surface elevation — enter manually.")
        case .tank:
            return .requireManualEntry(reason: "Tank base elevation and levels are structural — enter manually.")
        case .junction:
            if isPumpStationNode {
                return .requireManualEntry(reason: "Pump-station node elevation requires manual verification — enter manually.")
            }
            return .fetchGround
        case .pipe, .pump, .valve, .label:
            return .requireManualEntry(reason: "Non-node element does not receive a ground elevation fetch.")
        }
    }

    public static func autoAltDisposition(
        swmmKind: SWMMElementKind,
        isPumpStationNode: Bool = false
    ) -> AutoAltDisposition {
        switch swmmKind {
        case .outfall:
            return .requireManualEntry(reason: "Outfall invert is a hydraulic boundary condition — enter manually.")
        case .storage:
            return .requireManualEntry(reason: "Storage unit invert and depth are engineered — enter manually.")
        case .junction:
            if isPumpStationNode {
                return .requireManualEntry(reason: "Pump-station node elevation requires manual verification — enter manually.")
            }
            return .fetchGround
        case .conduit, .pump, .orifice, .weir, .subcatchment:
            return .requireManualEntry(reason: "Non-node element does not receive a ground elevation fetch.")
        }
    }
}

/// Decision returned by T8 Auto-Alt when creating a new node.
public enum AutoAltDisposition: Hashable, Sendable {
    case fetchGround
    case requireManualEntry(reason: String)
}

// MARK: - T2: Provenance Per Value & Project Metadata

public enum ElevationOrigin: String, CaseIterable, Codable, Hashable, Sendable {
    case manual = "manual"
    case imported = "imported"
    case fetched = "fetched"
    case derived = "derived"
    case designed = "designed"
    case unknown = "unknown"

    public var displayName: String {
        switch self {
        case .manual: return "Manual"
        case .imported: return "Imported"
        case .fetched: return "Fetched"
        case .derived: return "Derived"
        case .designed: return "Designed"
        case .unknown: return "Unknown"
        }
    }
}

/// Per-node elevation provenance record (T2).
public struct ElevationProvenance: Hashable, Codable, Sendable {
    /// Current ground/elevation value in model length units (`m` or `ft`).
    public var value: Double
    /// Raw fetched ground elevation kept even when a derived or fitted value is used.
    public var rawFetchedValue: Double?
    /// Origin of the current value.
    public var origin: ElevationOrigin
    /// Name of the elevation source (if fetched or imported from a known source).
    public var sourceName: String?
    /// Nominal horizontal resolution of the source in meters (if known).
    public var sourceResolutionMeters: Double?
    /// Vertical datum / reference frame if known (e.g., "EGM2008", "EGM96/WGS84").
    public var verticalReference: String?
    /// Length unit of `value` and `rawFetchedValue` ("m" or "ft").
    public var units: String
    /// ISO-8601 UTC timestamp when this provenance record was written.
    public var timestamp: String

    public init(
        value: Double,
        rawFetchedValue: Double? = nil,
        origin: ElevationOrigin,
        sourceName: String? = nil,
        sourceResolutionMeters: Double? = nil,
        verticalReference: String? = nil,
        units: String = "m",
        timestamp: String = ElevationTimestamp.nowISO8601()
    ) {
        self.value = value
        self.rawFetchedValue = rawFetchedValue
        self.origin = origin
        self.sourceName = sourceName
        self.sourceResolutionMeters = sourceResolutionMeters
        self.verticalReference = verticalReference
        self.units = units
        self.timestamp = timestamp
    }
}

/// Status of derived engineering outputs (inverts, depth, BOQ, cost, design log, compliance summary) relative to current ground elevations (T4).
public enum DerivedDataStatus: String, Codable, Hashable, Sendable {
    case none = "none"
    case recomputed = "recomputed"
    case stale = "stale"

    public var exportHeaderLabel: String {
        switch self {
        case .none: return "not-applicable"
        case .recomputed: return "recomputed"
        case .stale: return "stale"
        }
    }
}

/// Recorded failure for a single node during an elevation fetch (T7, T9).
public struct ElevationFetchFailure: Hashable, Codable, Sendable, Identifiable {
    public var id: String { "\(nodeID)|\(reason)" }
    public var nodeID: String
    public var reason: String
    public var sourceName: String
    public var timestamp: String

    public init(
        nodeID: String,
        reason: String,
        sourceName: String,
        timestamp: String = ElevationTimestamp.nowISO8601()
    ) {
        self.nodeID = nodeID
        self.reason = reason
        self.sourceName = sourceName
        self.timestamp = timestamp
    }
}

/// Project-level elevation metadata stored on `NetworkModel` and `SWMMModel` and persisted in `.inp` comment headers (T2, T4, T6, T7, T9).
public struct ElevationProjectMetadata: Hashable, Codable, Sendable {
    public var sourceID: String? = nil
    public var sourceName: String = "Unknown"
    public var sourceResolutionMeters: Double = 0.0
    public var verticalReference: String? = nil
    /// `true` = surface model (DSM, includes buildings and vegetation), `false` = terrain model (DTM), `nil` = unknown.
    public var isSurfaceModel: Bool? = nil
    public var elevationUnits: String = "m"
    public var lastFetchTimestamp: String? = nil
    public var derivedDataStatus: DerivedDataStatus = .none
    public var derivedDataTimestamp: String? = nil
    public var failedFetches: [ElevationFetchFailure] = []
    /// Node IDs where a manual elevation was overwritten (tracked for T9 audit; expected empty after hardening).
    public var manualOverwrittenNodeIDs: [String] = []
    /// Optional smoothing along streets (T7 / Q4): documented and OFF by default until engineer specifies method.
    public var smoothingAlongStreetsEnabled: Bool = false
    public var medianNodeSpacingMeters: Double? = nil
    public var spacingBelowSourceResolution: Bool = false

    public init() {}

    public var modelTypeDescription: String {
        switch isSurfaceModel {
        case .some(true): return "Surface model (DSM — includes buildings and vegetation)"
        case .some(false): return "Terrain model (DTM — bare earth)"
        case .none: return "Unknown"
        }
    }

    public var derivedDataHeaderLine: String {
        let ts = derivedDataTimestamp ?? ElevationTimestamp.nowISO8601()
        switch derivedDataStatus {
        case .stale:
            return "Derived data status: stale (timestamp: \(ts)) — ground elevations changed after derived data was generated; do not treat inverts/depth/BOQ/cost/compliance as current."
        case .recomputed:
            return "Derived data status: recomputed (timestamp: \(ts))"
        case .none:
            return "Derived data status: recomputed (timestamp: \(ts))"
        }
    }
}

public enum ElevationTimestamp {
    public static func nowISO8601() -> String {
        let f = ISO8601DateFormatter()
        f.formatOptions = [.withInternetDateTime]
        return f.string(from: Date())
    }
}

// MARK: - T7: Source Catalog, Validation, Caching

public enum ElevationSourceID: String, CaseIterable, Codable, Hashable, Sendable, Identifiable {
    case openMeteoCopernicusGLO90 = "open_meteo_copernicus_glo90"
    case googleMapsElevation = "google_maps_elevation"

    public var id: String { rawValue }
}

/// Metadata describing an elevation source (T6, T7).
public struct ElevationSourceDescriptor: Hashable, Codable, Sendable, Identifiable {
    public let id: ElevationSourceID
    public let name: String
    public let resolutionMeters: Double
    public let verticalReference: String
    /// `true` if DSM (includes buildings & vegetation), `false` if DTM (bare earth terrain).
    public let isSurfaceModel: Bool
    public let nativeUnits: String
    public let requiresAPIKey: Bool
    /// Per-source documented no-data sentinel values in meters (e.g., 0.0 only for sources where 0 denotes no-data).
    public let noDataSentinelsMeters: [Double]

    public var treatsZeroAsNoData: Bool {
        noDataSentinelsMeters.contains { abs($0) < 1e-9 }
    }

    public var modelTypeLabel: String {
        isSurfaceModel
            ? "Surface Model (DSM — includes buildings & vegetation)"
            : "Terrain Model (DTM — bare earth)"
    }

    public init(
        id: ElevationSourceID,
        name: String,
        resolutionMeters: Double,
        verticalReference: String,
        isSurfaceModel: Bool,
        nativeUnits: String = "m",
        requiresAPIKey: Bool,
        noDataSentinelsMeters: [Double] = [-9999.0, -32768.0, 9999.0, 32767.0, -99999.0]
    ) {
        self.id = id
        self.name = name
        self.resolutionMeters = resolutionMeters
        self.verticalReference = verticalReference
        self.isSurfaceModel = isSurfaceModel
        self.nativeUnits = nativeUnits
        self.requiresAPIKey = requiresAPIKey
        self.noDataSentinelsMeters = noDataSentinelsMeters
    }

    public static let openMeteoGLO90 = ElevationSourceDescriptor(
        id: .openMeteoCopernicusGLO90,
        name: "Open-Meteo Copernicus GLO-90",
        resolutionMeters: 90.0,
        verticalReference: "EGM2008",
        isSurfaceModel: true,
        nativeUnits: "m",
        requiresAPIKey: false,
        noDataSentinelsMeters: [0.0, -9999.0, -32768.0, 9999.0, 32767.0, -99999.0]
    )

    public static let googleMaps = ElevationSourceDescriptor(
        id: .googleMapsElevation,
        name: "Google Maps Elevation API",
        resolutionMeters: 10.0,
        verticalReference: "EGM96/WGS84",
        isSurfaceModel: false,
        nativeUnits: "m",
        requiresAPIKey: true,
        noDataSentinelsMeters: [-9999.0, -32768.0, 9999.0, 32767.0, -99999.0]
    )

    public static let catalog: [ElevationSourceDescriptor] = [
        .openMeteoGLO90,
        .googleMaps
    ]

    public static func descriptor(for id: ElevationSourceID) -> ElevationSourceDescriptor {
        catalog.first { $0.id == id } ?? .openMeteoGLO90
    }

    public static func descriptor(matchingName name: String) -> ElevationSourceDescriptor? {
        let lower = name.lowercased()
        if lower.contains("google") { return .googleMaps }
        if lower.contains("open-meteo") || lower.contains("copernicus") || lower.contains("glo-90") {
            return .openMeteoGLO90
        }
        return nil
    }
}

/// Validation helper rejecting null, NaN/Inf, source-configured no-data sentinels, and physically impossible values (T7).
/// Rejection of 0 m is governed strictly by the source's documented `noDataSentinelsMeters`, not a global rule.
public enum ElevationValidation {
    public static func validate(
        rawMeters: Double?,
        source: ElevationSourceDescriptor
    ) -> Result<Double, ElevationValueRejection> {
        validate(rawMeters: rawMeters, noDataSentinels: source.noDataSentinelsMeters)
    }

    public static func validate(
        rawMeters: Double?,
        noDataSentinels: [Double] = ElevationSourceDescriptor.openMeteoGLO90.noDataSentinelsMeters
    ) -> Result<Double, ElevationValueRejection> {
        guard let val = rawMeters else {
            return .failure(.nullValue)
        }
        guard val.isFinite else {
            return .failure(.nonFinite)
        }
        for s in noDataSentinels where abs(val - s) < 1e-6 {
            if abs(s) < 1e-9 {
                return .failure(.zeroSentinel)
            }
            return .failure(.noDataSentinel(s))
        }
        if val < -500.0 || val > 9000.0 {
            return .failure(.outOfRange(val))
        }
        return .success(val)
    }
}

public enum ElevationValueRejection: Error, Hashable, Sendable, CustomStringConvertible {
    case nullValue
    case nonFinite
    case zeroSentinel
    case noDataSentinel(Double)
    case outOfRange(Double)
    case partialResponse
    case timeout
    case rateLimited
    case httpError(Int)
    case networkError(String)

    public var description: String {
        switch self {
        case .nullValue: return "null value"
        case .nonFinite: return "non-finite (NaN/Inf)"
        case .zeroSentinel: return "zero sentinel (0.0)"
        case .noDataSentinel(let v): return "no-data sentinel (\(Int(v)))"
        case .outOfRange(let v): return "out-of-range value (\(String(format: "%.2f", v)) m)"
        case .partialResponse: return "partial response (missing entry)"
        case .timeout: return "request timed out"
        case .rateLimited: return "rate limited (HTTP 429)"
        case .httpError(let code): return "HTTP \(code)"
        case .networkError(let msg): return "network error: \(msg)"
        }
    }
}

/// Thread-safe cache keyed by elevation source and 6-decimal coordinate so repeated fetches avoid re-requesting (T7).
public actor ElevationCache {
    public static let shared = ElevationCache()

    private var store: [String: Double] = [:]

    public init() {}

    private func key(sourceID: ElevationSourceID, coord: GeoCoordinate) -> String {
        String(format: "%@|%.6f|%.6f", sourceID.rawValue, coord.latitude, coord.longitude)
    }

    public func value(for sourceID: ElevationSourceID, coord: GeoCoordinate) -> Double? {
        store[key(sourceID: sourceID, coord: coord)]
    }

    public func setValue(_ meters: Double, for sourceID: ElevationSourceID, coord: GeoCoordinate) {
        store[key(sourceID: sourceID, coord: coord)] = meters
    }

    public func clear() {
        store.removeAll()
    }

    public var count: Int {
        store.count
    }
}

// MARK: - T3 & T4: Preview Diff Table, Outcomes & One-Step Undo

public struct ElevationDiffRow: Identifiable, Hashable, Codable, Sendable {
    public var id: String { nodeID }
    public let nodeID: String
    public let elementLabel: String
    public let oldValue: Double?
    public let newValue: Double?
    public let delta: Double?
    public let oldOrigin: ElevationOrigin?
    public let policy: ElevationFieldPolicy
    public let canApply: Bool
    public let selectedByDefault: Bool
    public let isPumpOrValveOverrideable: Bool
    public let skipReason: String?

    public init(
        nodeID: String,
        elementLabel: String,
        oldValue: Double?,
        newValue: Double?,
        oldOrigin: ElevationOrigin?,
        policy: ElevationFieldPolicy,
        canApply: Bool,
        selectedByDefault: Bool? = nil,
        isPumpOrValveOverrideable: Bool = false,
        skipReason: String?
    ) {
        self.nodeID = nodeID
        self.elementLabel = elementLabel
        self.oldValue = oldValue
        self.newValue = newValue
        if let o = oldValue, let n = newValue {
            self.delta = ((n - o) * 100.0).rounded() / 100.0
        } else {
            self.delta = nil
        }
        self.oldOrigin = oldOrigin
        self.policy = policy
        self.canApply = canApply
        self.selectedByDefault = selectedByDefault ?? canApply
        self.isPumpOrValveOverrideable = isPumpOrValveOverrideable
        self.skipReason = skipReason
    }

    /// Highlights rows whose |delta| exceeds the engineer-supplied threshold.
    /// Returns false when `threshold` is nil (Q1: no invented default threshold).
    public func exceedsThreshold(_ threshold: Double?) -> Bool {
        guard let t = threshold, t >= 0, let d = delta else { return false }
        return abs(d) > t
    }
}

/// Explicit engineer-selected outcome when derived data exists (T4).
public enum ElevationDerivedDataOutcome: String, CaseIterable, Codable, Hashable, Sendable, Identifiable {
    case block = "block"
    case updateGroundMarkStale = "update_ground_mark_stale"
    case applyAndRerun = "apply_and_rerun"

    public var id: String { rawValue }

    public var displayName: String {
        switch self {
        case .block:
            return "Block (keep existing derived data)"
        case .updateGroundMarkStale:
            return "Update ground only & mark derived data stale"
        case .applyAndRerun:
            return "Apply ground & re-run dependent Auto-Design"
        }
    }
}

/// Preview generated by Get Altitudes before applying any change to the model (T3, T6, T7).
public struct ElevationFetchPreview: Hashable, Sendable {
    public let source: ElevationSourceDescriptor
    public let units: String
    public let timestamp: String
    public let rows: [ElevationDiffRow]
    public let failures: [ElevationFetchFailure]
    public let medianNodeSpacingMeters: Double?
    public let spacingBelowSourceResolution: Bool
    public let spacingWarning: String?
    public let hasDerivedData: Bool
    public let isSourceSwitch: Bool
    public let previousSourceName: String?
    public let fetchedValuesByNode: [String: Double]

    public var applicableNodeIDs: Set<String> {
        Set(rows.filter(\.canApply).map(\.nodeID))
    }

    /// Writable nodes selected by default (excludes `.unknown`-origin legacy nodes and pump/valve-connected junctions).
    public var defaultSelectedNodeIDs: Set<String> {
        Set(rows.filter { $0.canApply && $0.selectedByDefault }.map(\.nodeID))
    }

    /// Legacy nodes with `.unknown` origin that appear in the diff table but require explicit confirmation to overwrite.
    public var unknownOriginNodeIDs: Set<String> {
        Set(rows.filter { $0.oldOrigin == .unknown && $0.canApply }.map(\.nodeID))
    }

    /// Pump- or valve-connected junctions that are non-writable by default but overridable per node with a visible prompt.
    public var pumpOrValveOverrideableNodeIDs: Set<String> {
        Set(rows.filter(\.isPumpOrValveOverrideable).map(\.nodeID))
    }

    public func highlightedNodeIDs(threshold: Double?) -> Set<String> {
        Set(rows.filter { $0.exceedsThreshold(threshold) }.map(\.nodeID))
    }
}

/// One-step undo snapshot restoring every previous elevation value and provenance origin (T3).
public struct EPANETElevationUndoSnapshot: Sendable {
    public let junctionElevations: [String: Double]
    public let provenance: [String: ElevationProvenance]
    public let metadata: ElevationProjectMetadata

    public init(model: NetworkModel) {
        var elevs: [String: Double] = [:]
        for j in model.junctions { elevs[j.id] = j.elevation }
        self.junctionElevations = elevs
        self.provenance = model.elevationProvenance
        self.metadata = model.elevationMetadata
    }

    public func restore(into model: inout NetworkModel) {
        for i in model.junctions.indices {
            if let old = junctionElevations[model.junctions[i].id] {
                model.junctions[i].elevation = old
            }
        }
        model.elevationProvenance = provenance
        model.elevationMetadata = metadata
    }
}

public struct SWMMElevationUndoSnapshot: Sendable {
    public let junctions: [SWMMJunction]
    public let outfalls: [SWMMOutfall]
    public let storages: [SWMMStorage]
    public let conduits: [SWMMConduit]
    public let provenance: [String: ElevationProvenance]
    public let metadata: ElevationProjectMetadata
    public let elevationSource: String
    public let elevationResolutionMeters: Double

    public init(model: SWMMModel) {
        self.junctions = model.junctions
        self.outfalls = model.outfalls
        self.storages = model.storages
        self.conduits = model.conduits
        self.provenance = model.elevationProvenance
        self.metadata = model.elevationMetadata
        self.elevationSource = model.elevationSource
        self.elevationResolutionMeters = model.elevationResolutionMeters
    }

    public func restore(into model: inout SWMMModel) {
        model.junctions = junctions
        model.outfalls = outfalls
        model.storages = storages
        model.conduits = conduits
        model.elevationProvenance = provenance
        model.elevationMetadata = metadata
        model.elevationSource = elevationSource
        model.elevationResolutionMeters = elevationResolutionMeters
    }
}

// MARK: - T6: Resolution Awareness & Whole-Metre Analysis

public struct ElevationSpatialAnalysis: Hashable, Codable, Sendable {
    public let medianSpacingMeters: Double?
    public let sourceResolutionMeters: Double
    public let isBelowSourceResolution: Bool
    public let warningMessage: String?
    public let fetchedCount: Int
    /// True only when fetched elevations (>= 2) are all whole-metre integers (never evaluated on derived values).
    public let isWholeMeterFetched: Bool
    public let originCounts: [String: Int]

    public static func analyze(
        edgeLengthsMeters: [Double],
        allNodeIDs: [String],
        provenance: [String: ElevationProvenance],
        sourceResolutionMeters: Double
    ) -> ElevationSpatialAnalysis {
        let validLens = edgeLengthsMeters.filter { $0.isFinite && $0 > 0.01 }.sorted()
        let median: Double?
        if validLens.isEmpty {
            median = nil
        } else if validLens.count % 2 == 1 {
            median = validLens[validLens.count / 2]
        } else {
            median = 0.5 * (validLens[validLens.count / 2 - 1] + validLens[validLens.count / 2])
        }

        let belowRes = (sourceResolutionMeters > 0) && (median != nil) && (median! < sourceResolutionMeters)
        let warning: String?
        if belowRes, let med = median {
            warning = String(
                format: "Median node spacing (%.1f m) is below the elevation source resolution (%.0f m). Slopes, grades, and pressures derived from these elevations are below data resolution.",
                med, sourceResolutionMeters
            )
        } else {
            warning = nil
        }

        // Whole-metre detection runs STRICTLY on fetched elevations (not derived/designed/manual values) (T6).
        var fetchedValues: [Double] = []
        var counts: [String: Int] = [:]
        for origin in ElevationOrigin.allCases { counts[origin.rawValue] = 0 }
        var untagged = 0
        for id in allNodeIDs {
            if let p = provenance[id] {
                counts[p.origin.rawValue, default: 0] += 1
                if p.origin == .fetched {
                    let v = p.rawFetchedValue ?? p.value
                    fetchedValues.append(v)
                }
            } else {
                untagged += 1
            }
        }
        if untagged > 0 { counts["untagged"] = untagged }

        let isWholeMeter: Bool
        if fetchedValues.count >= 2 {
            isWholeMeter = fetchedValues.allSatisfy { abs($0 - $0.rounded()) < 1e-6 }
        } else {
            isWholeMeter = false
        }

        return ElevationSpatialAnalysis(
            medianSpacingMeters: median,
            sourceResolutionMeters: sourceResolutionMeters,
            isBelowSourceResolution: belowRes,
            warningMessage: warning,
            fetchedCount: fetchedValues.count,
            isWholeMeterFetched: isWholeMeter,
            originCounts: counts
        )
    }

    public static func analyze(epanet model: NetworkModel) -> ElevationSpatialAnalysis {
        let scaleToM = model.hydraulics.flowUnits.isSI ? 1.0 : 0.3048
        let lens = model.pipes.map { $0.length * scaleToM }
        return analyze(
            edgeLengthsMeters: lens,
            allNodeIDs: model.allNodeIDs,
            provenance: model.elevationProvenance,
            sourceResolutionMeters: model.elevationMetadata.sourceResolutionMeters
        )
    }

    public static func analyze(swmm model: SWMMModel) -> ElevationSpatialAnalysis {
        let scaleToM = model.options.flowUnits.isSI ? 1.0 : 0.3048
        let lens = model.conduits.map { $0.length * scaleToM }
        let resM = model.elevationMetadata.sourceResolutionMeters > 0
            ? model.elevationMetadata.sourceResolutionMeters
            : model.elevationResolutionMeters
        return analyze(
            edgeLengthsMeters: lens,
            allNodeIDs: model.allNodeIDs,
            provenance: model.elevationProvenance,
            sourceResolutionMeters: resM
        )
    }
}

// MARK: - T2: .inp Comment Serialization Helpers (Lossless, Solver-Compatible)

public enum ElevationCommentCodec {
    public static let metaPrefix = ";;@UYU_ELEV_META "
    public static let provPrefix = ";;@UYU_ELEV_PROV "
    public static let swmmGroundPrefix = ";;@UYU_SWMM_GROUND "
    /// Maximum base64 payload characters per comment line so every line stays well below C EPANET/SWMM MAXLINE (255 bytes).
    public static let maxChunkLength = 160

    public struct SWMMGroundRecord: Codable, Hashable, Sendable {
        public let groundRaw: Double?
        public let groundDesign: Double?
        public init(groundRaw: Double?, groundDesign: Double?) {
            self.groundRaw = groundRaw
            self.groundDesign = groundDesign
        }
    }

    private static func chunkedLines(prefix: String, base64: String) -> [String] {
        guard !base64.isEmpty else { return [] }
        var lines: [String] = []
        var idx = base64.startIndex
        while idx < base64.endIndex {
            let next = base64.index(idx, offsetBy: maxChunkLength, limitedBy: base64.endIndex) ?? base64.endIndex
            lines.append(prefix + String(base64[idx..<next]))
            idx = next
        }
        return lines
    }

    public static func extractPayload(prefix: String, from line: String) -> String? {
        guard line.hasPrefix(prefix) else { return nil }
        return String(line.dropFirst(prefix.count)).trimmingCharacters(in: .whitespacesAndNewlines)
    }

    public static func encodeMetadataLines(_ meta: ElevationProjectMetadata) -> [String] {
        guard let data = try? JSONEncoder().encode(meta) else { return [] }
        return chunkedLines(prefix: metaPrefix, base64: data.base64EncodedString())
    }

    public static func encodeMetadata(_ meta: ElevationProjectMetadata) -> String? {
        let lines = encodeMetadataLines(meta)
        return lines.isEmpty ? nil : lines.joined(separator: "\n")
    }

    public static func decodeMetadata(fromBase64 b64: String) -> ElevationProjectMetadata? {
        guard !b64.isEmpty, let data = Data(base64Encoded: b64) else { return nil }
        return try? JSONDecoder().decode(ElevationProjectMetadata.self, from: data)
    }

    public static func decodeMetadata(from line: String) -> ElevationProjectMetadata? {
        guard let b64 = extractPayload(prefix: metaPrefix, from: line) else { return nil }
        return decodeMetadata(fromBase64: b64)
    }

    /// Serializes known provenance records (omitting default `.unknown` entries, which parsers re-assign automatically on load).
    public static func encodeProvenanceLines(_ prov: [String: ElevationProvenance]) -> [String] {
        let explicit = prov.filter { $0.value.origin != .unknown }
        guard !explicit.isEmpty, let data = try? JSONEncoder().encode(explicit) else { return [] }
        return chunkedLines(prefix: provPrefix, base64: data.base64EncodedString())
    }

    public static func encodeProvenance(_ prov: [String: ElevationProvenance]) -> String? {
        let lines = encodeProvenanceLines(prov)
        return lines.isEmpty ? nil : lines.joined(separator: "\n")
    }

    public static func decodeProvenance(fromBase64 b64: String) -> [String: ElevationProvenance]? {
        guard !b64.isEmpty, let data = Data(base64Encoded: b64) else { return nil }
        return try? JSONDecoder().decode([String: ElevationProvenance].self, from: data)
    }

    public static func decodeProvenance(from line: String) -> [String: ElevationProvenance]? {
        guard let b64 = extractPayload(prefix: provPrefix, from: line) else { return nil }
        return decodeProvenance(fromBase64: b64)
    }

    public static func encodeSWMMGroundLines(_ model: SWMMModel) -> [String] {
        var map: [String: SWMMGroundRecord] = [:]
        for j in model.junctions where j.groundRaw != nil || j.groundDesign != nil {
            map[j.id] = SWMMGroundRecord(groundRaw: j.groundRaw, groundDesign: j.groundDesign)
        }
        for o in model.outfalls where o.groundRaw != nil || o.groundDesign != nil {
            map[o.id] = SWMMGroundRecord(groundRaw: o.groundRaw, groundDesign: o.groundDesign)
        }
        for s in model.storages where s.groundRaw != nil || s.groundDesign != nil {
            map[s.id] = SWMMGroundRecord(groundRaw: s.groundRaw, groundDesign: s.groundDesign)
        }
        guard !map.isEmpty, let data = try? JSONEncoder().encode(map) else { return [] }
        return chunkedLines(prefix: swmmGroundPrefix, base64: data.base64EncodedString())
    }

    public static func encodeSWMMGround(_ model: SWMMModel) -> String? {
        let lines = encodeSWMMGroundLines(model)
        return lines.isEmpty ? nil : lines.joined(separator: "\n")
    }

    public static func decodeSWMMGround(fromBase64 b64: String) -> [String: SWMMGroundRecord]? {
        guard !b64.isEmpty, let data = Data(base64Encoded: b64) else { return nil }
        return try? JSONDecoder().decode([String: SWMMGroundRecord].self, from: data)
    }

    public static func decodeSWMMGround(from line: String) -> [String: SWMMGroundRecord]? {
        guard let b64 = extractPayload(prefix: swmmGroundPrefix, from: line) else { return nil }
        return decodeSWMMGround(fromBase64: b64)
    }
}
