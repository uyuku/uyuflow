import Foundation

// MARK: - Lift Station Provenance & Sourced Standard Rules (T2 / Follow-up 1)

/// Origin of every lift-station input or computed value recorded in exports and design logs.
public enum SWMMLiftStationValueOrigin: String, Codable, Hashable, Sendable {
    case engineer = "engineer"
    case standard = "standard"
    case derived = "derived"
}

/// Recorded input/parameter with explicit origin for auditability in AI bundles and design logs.
public struct SWMMLiftStationAuditEntry: Codable, Hashable, Sendable {
    public let parameter: String
    public let value: String
    public let unit: String
    public let origin: SWMMLiftStationValueOrigin
    public let note: String

    public init(parameter: String, value: String, unit: String, origin: SWMMLiftStationValueOrigin, note: String = "") {
        self.parameter = parameter
        self.value = value
        self.unit = unit
        self.origin = origin
        self.note = note
    }
}

/// Explicit question emitted when a required engineer input is missing (never replaced by an invented default).
public struct SWMMLiftStationInputQuestion: Codable, Hashable, Sendable, Identifiable {
    public var id: String { field + ":" + question }
    public let field: String
    public let question: String
    public let expectedUnit: String

    public init(field: String, question: String, expectedUnit: String) {
        self.field = field
        self.question = question
        self.expectedUnit = expectedUnit
    }
}

/// A single standard-table rule value accompanied by its verifiable source reference
/// (document, edition, clause or table). When no verifiable source exists, `value` is `nil`
/// and `sourceReference` returns `"no source"`, causing the engine to surface an engineer question.
public struct SWMMSourcedRuleValue<Value: Codable & Hashable & Sendable>: Codable, Hashable, Sendable {
    public let value: Value?
    public let sourceDocument: String?
    public let edition: String?
    public let clauseOrTable: String?

    public init(
        value: Value?,
        sourceDocument: String? = nil,
        edition: String? = nil,
        clauseOrTable: String? = nil
    ) {
        if let v = value, let doc = sourceDocument, !doc.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            self.value = v
            self.sourceDocument = doc
            self.edition = edition
            self.clauseOrTable = clauseOrTable
        } else {
            // Never keep a numeric rule value without a verifiable source reference.
            self.value = nil
            self.sourceDocument = nil
            self.edition = nil
            self.clauseOrTable = nil
        }
    }

    public static var unsourced: SWMMSourcedRuleValue<Value> {
        SWMMSourcedRuleValue(value: nil)
    }

    public var isSourced: Bool {
        value != nil && sourceDocument != nil
    }

    public var sourceReference: String {
        guard let doc = sourceDocument else { return "no source" }
        var parts = [doc]
        if let ed = edition, !ed.isEmpty { parts.append(ed) }
        if let cl = clauseOrTable, !cl.isEmpty { parts.append(cl) }
        return parts.joined(separator: ", ")
    }
}

/// Standard-table force-main velocity limits and pump redundancy rules.
/// Every numeric value is either backed by a verifiable source citation or `nil` ("no source").
public struct SWMMLiftStationStandardRules: Codable, Hashable, Sendable {
    public let standardName: String
    public let minForceMainVelocityMS: SWMMSourcedRuleValue<Double>
    public let maxForceMainVelocityMS: SWMMSourcedRuleValue<Double>
    public let minInstalledPumps: SWMMSourcedRuleValue<Int>
    public let standbyPumpsRequired: SWMMSourcedRuleValue<Int>
    public let redundancyRuleDescription: String

    public init(
        standardName: String,
        minForceMainVelocityMS: SWMMSourcedRuleValue<Double>,
        maxForceMainVelocityMS: SWMMSourcedRuleValue<Double>,
        minInstalledPumps: SWMMSourcedRuleValue<Int>,
        standbyPumpsRequired: SWMMSourcedRuleValue<Int>,
        redundancyRuleDescription: String
    ) {
        self.standardName = standardName
        self.minForceMainVelocityMS = minForceMainVelocityMS
        self.maxForceMainVelocityMS = maxForceMainVelocityMS
        self.minInstalledPumps = minInstalledPumps
        self.standbyPumpsRequired = standbyPumpsRequired
        self.redundancyRuleDescription = redundancyRuleDescription
    }
}

public extension DesignStandard {
    /// Active standard's force-main velocity limits and pump redundancy table.
    /// Only values backed by a verifiable primary document, edition, and clause/table are populated;
    /// all other fields are `nil` ("no source") and surface as explicit engineer questions.
    var liftStationRules: SWMMLiftStationStandardRules {
        switch self {
        case .awwa:
            return SWMMLiftStationStandardRules(
                standardName: rawValue,
                minForceMainVelocityMS: SWMMSourcedRuleValue(
                    value: 0.61, // 2.0 ft/s = 0.6096 m/s
                    sourceDocument: "Recommended Standards for Wastewater Facilities (Ten States Standards)",
                    edition: "2014 Edition",
                    clauseOrTable: "Chapter 40, Section 49.1 (Velocity and Diameter: min. 2 ft/s cleansing velocity)"
                ),
                maxForceMainVelocityMS: .unsourced,
                minInstalledPumps: SWMMSourcedRuleValue(
                    value: 2,
                    sourceDocument: "Recommended Standards for Wastewater Facilities (Ten States Standards)",
                    edition: "2014 Edition",
                    clauseOrTable: "Chapter 40, Section 42.31 (Multiple Units: multiple pumps required)"
                ),
                standbyPumpsRequired: SWMMSourcedRuleValue(
                    value: 1,
                    sourceDocument: "Recommended Standards for Wastewater Facilities (Ten States Standards)",
                    edition: "2014 Edition",
                    clauseOrTable: "Chapter 40, Section 42.31 (Multiple Units: firm capacity with any unit out of service)"
                ),
                redundancyRuleDescription: "Ten States Standards (2014), Section 42.31: N+1 firm capacity with any unit out of service (min 2 pumps)"
            )
        case .eurocode:
            return SWMMLiftStationStandardRules(
                standardName: rawValue,
                minForceMainVelocityMS: SWMMSourcedRuleValue(
                    value: 0.70,
                    sourceDocument: "EN 16932-2 (Drain and sewer systems outside buildings — Pumping systems — Part 2: Positive pressure systems, superseding EN 1671)",
                    edition: "2018 Edition",
                    clauseOrTable: "Hydraulic design self-cleansing velocity (min. 0.7 m/s at least once per 24 h)"
                ),
                maxForceMainVelocityMS: .unsourced,
                minInstalledPumps: .unsourced,
                standbyPumpsRequired: .unsourced,
                redundancyRuleDescription: "No verifiable universal EN 752 / EN 16932-2 pump-count clause — engineer input required"
            )
        case .ilbank:
            return SWMMLiftStationStandardRules(
                standardName: rawValue,
                minForceMainVelocityMS: .unsourced,
                maxForceMainVelocityMS: .unsourced,
                minInstalledPumps: .unsourced,
                standbyPumpsRequired: .unsourced,
                redundancyRuleDescription: "No verifiable İLBANK clause in local reference — engineer input required"
            )
        case .who:
            return SWMMLiftStationStandardRules(
                standardName: rawValue,
                minForceMainVelocityMS: .unsourced,
                maxForceMainVelocityMS: .unsourced,
                minInstalledPumps: .unsourced,
                standbyPumpsRequired: .unsourced,
                redundancyRuleDescription: "No verifiable WHO force-main / pump-redundancy clause — engineer input required"
            )
        }
    }
}

// MARK: - Selectable Engineer Reference Catalogs (Never Prefilled Automatically)

/// Optional engineer-selectable force-main material reference entry (chosen explicitly by the engineer in UI).
public struct SWMMForceMainMaterialOption: Identifiable, Hashable, Sendable {
    public let id: String
    public let name: String
    public let hazenWilliamsC: Double
    public let darcyWeisbachMM: Double
    public let referenceNote: String

    public static let catalog: [SWMMForceMainMaterialOption] = [
        SWMMForceMainMaterialOption(
            id: "hdpe-pe100",
            name: "HDPE PE100 (PN10/PN16)",
            hazenWilliamsC: 140,
            darcyWeisbachMM: 0.01,
            referenceNote: "Typical smooth thermoplastic pipe (engineer to confirm project spec)"
        ),
        SWMMForceMainMaterialOption(
            id: "pvc-u",
            name: "PVC-U Pressure Pipe",
            hazenWilliamsC: 140,
            darcyWeisbachMM: 0.015,
            referenceNote: "Typical pressure PVC pipe (engineer to confirm project spec)"
        ),
        SWMMForceMainMaterialOption(
            id: "ductile-iron-cement",
            name: "Ductile Iron (Cement-Mortar Lined)",
            hazenWilliamsC: 130,
            darcyWeisbachMM: 0.12,
            referenceNote: "Typical cement-lined DI wastewater force main (engineer to confirm)"
        ),
        SWMMForceMainMaterialOption(
            id: "steel-epoxy",
            name: "Epoxy-Lined Steel",
            hazenWilliamsC: 130,
            darcyWeisbachMM: 0.05,
            referenceNote: "Typical epoxy-lined steel force main (engineer to confirm)"
        )
    ]
}

/// Optional engineer-selectable manufacturer-style multi-point PUMP3 curve templates (chosen explicitly by engineer).
public struct SWMMPumpCurveTemplate: Identifiable, Hashable, Sendable {
    public let id: String
    public let name: String
    public let description: String
    public let curve: SWMMLiftStationPumpCurve

    public static let templates: [SWMMPumpCurveTemplate] = [
        SWMMPumpCurveTemplate(
            id: "submersible-small-15lps",
            name: "Submersible Sewage Class A (~15 L/s @ 14 m)",
            description: "7-point manufacturer-style head-flow curve (POR 8–22 L/s)",
            curve: SWMMLiftStationPumpCurve(
                curveType: .pump3,
                points: [
                    SWMMPumpCurvePoint(flowLPS: 0, headMeters: 20.0),
                    SWMMPumpCurvePoint(flowLPS: 5, headMeters: 19.2),
                    SWMMPumpCurvePoint(flowLPS: 10, headMeters: 17.6),
                    SWMMPumpCurvePoint(flowLPS: 15, headMeters: 15.0),
                    SWMMPumpCurvePoint(flowLPS: 20, headMeters: 11.6),
                    SWMMPumpCurvePoint(flowLPS: 25, headMeters: 7.4),
                    SWMMPumpCurvePoint(flowLPS: 30, headMeters: 2.5)
                ],
                minAllowedFlowLPS: 8.0,
                maxAllowedFlowLPS: 22.0
            )
        ),
        SWMMPumpCurveTemplate(
            id: "submersible-medium-35lps",
            name: "Submersible Sewage Class B (~35 L/s @ 19 m)",
            description: "7-point manufacturer-style head-flow curve (POR 15–48 L/s)",
            curve: SWMMLiftStationPumpCurve(
                curveType: .pump3,
                points: [
                    SWMMPumpCurvePoint(flowLPS: 0, headMeters: 26.0),
                    SWMMPumpCurvePoint(flowLPS: 10, headMeters: 25.2),
                    SWMMPumpCurvePoint(flowLPS: 20, headMeters: 23.6),
                    SWMMPumpCurvePoint(flowLPS: 30, headMeters: 21.0),
                    SWMMPumpCurvePoint(flowLPS: 40, headMeters: 17.5),
                    SWMMPumpCurvePoint(flowLPS: 50, headMeters: 12.8),
                    SWMMPumpCurvePoint(flowLPS: 60, headMeters: 6.5)
                ],
                minAllowedFlowLPS: 15.0,
                maxAllowedFlowLPS: 48.0
            )
        ),
        SWMMPumpCurveTemplate(
            id: "submersible-large-75lps",
            name: "Submersible Sewage Class C (~75 L/s @ 22 m)",
            description: "7-point manufacturer-style head-flow curve (POR 35–95 L/s)",
            curve: SWMMLiftStationPumpCurve(
                curveType: .pump3,
                points: [
                    SWMMPumpCurvePoint(flowLPS: 0, headMeters: 31.0),
                    SWMMPumpCurvePoint(flowLPS: 20, headMeters: 29.8),
                    SWMMPumpCurvePoint(flowLPS: 40, headMeters: 27.6),
                    SWMMPumpCurvePoint(flowLPS: 60, headMeters: 24.4),
                    SWMMPumpCurvePoint(flowLPS: 80, headMeters: 20.2),
                    SWMMPumpCurvePoint(flowLPS: 100, headMeters: 14.8),
                    SWMMPumpCurvePoint(flowLPS: 120, headMeters: 8.0)
                ],
                minAllowedFlowLPS: 35.0,
                maxAllowedFlowLPS: 95.0
            )
        )
    ]
}

// MARK: - T2: Engineer-Supplied Station Specification (Zero Invented Defaults)

public enum SWMMStaticLiftReference: String, Codable, Hashable, Sendable, CaseIterable, Identifiable {
    case invert = "invert"
    case designGround = "designGround"
    public var id: String { rawValue }
    public var label: String {
        switch self {
        case .invert: return "Invert Elevation"
        case .designGround: return "Design Ground Elevation"
        }
    }
}

public struct SWMMPumpCurvePoint: Codable, Hashable, Sendable, Identifiable {
    public var id: String { "\(flowLPS)_\(headMeters)" }
    /// Flow rate in L/s.
    public var flowLPS: Double
    /// Total dynamic head in m.
    public var headMeters: Double

    public init(flowLPS: Double, headMeters: Double) {
        self.flowLPS = flowLPS
        self.headMeters = headMeters
    }
}

public struct SWMMLiftStationPumpCurve: Codable, Hashable, Sendable {
    public var curveType: SWMMCurveType
    public var points: [SWMMPumpCurvePoint]
    /// Optional manufacturer preferred operating range (POR) lower flow limit in L/s.
    public var minAllowedFlowLPS: Double?
    /// Optional manufacturer preferred operating range (POR) upper flow limit in L/s.
    public var maxAllowedFlowLPS: Double?

    public init(
        curveType: SWMMCurveType = .pump3,
        points: [SWMMPumpCurvePoint],
        minAllowedFlowLPS: Double? = nil,
        maxAllowedFlowLPS: Double? = nil
    ) {
        self.curveType = curveType
        self.points = points
        self.minAllowedFlowLPS = minAllowedFlowLPS
        self.maxAllowedFlowLPS = maxAllowedFlowLPS
    }

    /// Validates SWMM 5.2 `[CURVES]` point-order and uniqueness rules for `PUMP3` curves.
    /// Per SWMM 5.2 User's Manual (Section [CURVES]):
    /// - For `PUMP3`, X = Head difference across pump, Y = Flow rate.
    /// - X-values (Head) MUST be entered in strictly increasing order (`X_0 < X_1 < ... < X_n`).
    /// - Manufacturer curves are typically tabulated in ascending Flow (descending Head);
    ///   `swmmCurvePoints(...)` reverses/sorts by ascending Head, so distinct non-negative Head values are required.
    public func validateSWMMPump3Ordering() -> [String] {
        var errors: [String] = []
        if points.count < 2 {
            errors.append("Pump curve requires at least 2 (flow, head) points.")
            return errors
        }
        for (idx, pt) in points.enumerated() {
            if !pt.flowLPS.isFinite || !pt.headMeters.isFinite {
                errors.append("Curve point \(idx + 1) contains non-finite values.")
            } else if pt.flowLPS < 0 || pt.headMeters < 0 {
                errors.append("Curve point \(idx + 1) has negative flow (\(pt.flowLPS)) or head (\(pt.headMeters)).")
            }
        }
        if curveType == .pump3 {
            let sortedByHead = points.sorted { $0.headMeters < $1.headMeters }
            for i in 1..<sortedByHead.count {
                if abs(sortedByHead[i].headMeters - sortedByHead[i - 1].headMeters) < 1e-6 {
                    errors.append(String(format: "SWMM PUMP3 requires strictly increasing Head (X) values; duplicate head %.3f m found.", sortedByHead[i].headMeters))
                }
            }
        }
        return errors
    }

    /// Converts engineer `(flowLPS, headMeters)` points into SWMM `[CURVES]` `(x, y)` pairs
    /// honoring SWMM 5.2 strictly-increasing X-value ordering (`PUMP3`: X = Head ascending, Y = Flow).
    public func toSWMMCurvePoints(
        dutyPumpCount: Int,
        lenScale: Double,
        flowFromLPS: Double
    ) -> [SWMMCurvePoint] {
        let nDuty = Double(max(1, dutyPumpCount))
        if curveType == .pump3 {
            return points
                .map { pt in
                    SWMMCurvePoint(
                        x: (pt.headMeters * lenScale * 1000.0).rounded() / 1000.0,
                        y: (pt.flowLPS * nDuty * flowFromLPS * 1000.0).rounded() / 1000.0
                    )
                }
                .sorted { $0.x < $1.x }
        } else {
            return points
                .map { pt in
                    SWMMCurvePoint(
                        x: (pt.flowLPS * nDuty * flowFromLPS * 1000.0).rounded() / 1000.0,
                        y: (pt.headMeters * lenScale * 1000.0).rounded() / 1000.0
                    )
                }
                .sorted { $0.x < $1.x }
        }
    }
}

/// Complete engineer-supplied lift station specification. Every numeric parameter defaults to `nil`
/// so missing inputs are always surfaced as explicit questions and never silently invented.
public struct SWMMLiftStationSpec: Codable, Hashable, Sendable {
    public var stationID: String
    public var wetWellNodeID: String
    public var dischargeNodeID: String?

    // Flow: either designFlowLPS directly, or (averageFlowLPS + peakingFactor) to derive it
    public var designFlowLPS: Double?
    public var averageFlowLPS: Double?
    public var peakingFactor: Double?

    // Force main geometry & hydraulic parameters
    public var forceMainLengthMeters: Double?
    public var forceMainDiameterMeters: Double?
    public var forceMainMaterial: String?
    /// Hazen-Williams C (when FORCE_MAIN_EQUATION = H-W) or Darcy-Weisbach roughness height in mm (when D-W).
    public var forceMainRoughness: Double?
    /// Sum of minor loss coefficients (K) across check valves, isolation valves, bends, and discharge exit.
    public var minorLossK: Double?

    // Engineer-supplied velocity / redundancy limits (required whenever the active standard has `nil` / "no source")
    public var engineerMinVelocityMS: Double?
    public var engineerMaxVelocityMS: Double?
    public var engineerMinInstalledPumps: Int?
    public var engineerStandbyPumpsRequired: Int?

    // Pumping configuration
    public var numberOfPumps: Int?
    public var dutyPumpCount: Int?
    public var pumpCurve: SWMMLiftStationPumpCurve?

    // Wet well geometry & cycle controls
    public var wetWellActiveVolumeM3: Double?
    public var wetWellPlanAreaM2: Double?
    public var startDepthMeters: Double?
    public var stopDepthMeters: Double?
    public var minimumSubmergenceMeters: Double?
    public var maxStartsPerHour: Double?

    // Reference datum for static lift
    public var staticLiftReference: SWMMStaticLiftReference

    public init(
        stationID: String,
        wetWellNodeID: String,
        dischargeNodeID: String? = nil,
        designFlowLPS: Double? = nil,
        averageFlowLPS: Double? = nil,
        peakingFactor: Double? = nil,
        forceMainLengthMeters: Double? = nil,
        forceMainDiameterMeters: Double? = nil,
        forceMainMaterial: String? = nil,
        forceMainRoughness: Double? = nil,
        minorLossK: Double? = nil,
        engineerMinVelocityMS: Double? = nil,
        engineerMaxVelocityMS: Double? = nil,
        engineerMinInstalledPumps: Int? = nil,
        engineerStandbyPumpsRequired: Int? = nil,
        numberOfPumps: Int? = nil,
        dutyPumpCount: Int? = nil,
        pumpCurve: SWMMLiftStationPumpCurve? = nil,
        wetWellActiveVolumeM3: Double? = nil,
        wetWellPlanAreaM2: Double? = nil,
        startDepthMeters: Double? = nil,
        stopDepthMeters: Double? = nil,
        minimumSubmergenceMeters: Double? = nil,
        maxStartsPerHour: Double? = nil,
        staticLiftReference: SWMMStaticLiftReference = .invert
    ) {
        self.stationID = stationID
        self.wetWellNodeID = wetWellNodeID
        self.dischargeNodeID = dischargeNodeID
        self.designFlowLPS = designFlowLPS
        self.averageFlowLPS = averageFlowLPS
        self.peakingFactor = peakingFactor
        self.forceMainLengthMeters = forceMainLengthMeters
        self.forceMainDiameterMeters = forceMainDiameterMeters
        self.forceMainMaterial = forceMainMaterial
        self.forceMainRoughness = forceMainRoughness
        self.minorLossK = minorLossK
        self.engineerMinVelocityMS = engineerMinVelocityMS
        self.engineerMaxVelocityMS = engineerMaxVelocityMS
        self.engineerMinInstalledPumps = engineerMinInstalledPumps
        self.engineerStandbyPumpsRequired = engineerStandbyPumpsRequired
        self.numberOfPumps = numberOfPumps
        self.dutyPumpCount = dutyPumpCount
        self.pumpCurve = pumpCurve
        self.wetWellActiveVolumeM3 = wetWellActiveVolumeM3
        self.wetWellPlanAreaM2 = wetWellPlanAreaM2
        self.startDepthMeters = startDepthMeters
        self.stopDepthMeters = stopDepthMeters
        self.minimumSubmergenceMeters = minimumSubmergenceMeters
        self.maxStartsPerHour = maxStartsPerHour
        self.staticLiftReference = staticLiftReference
    }

    /// Resolves design flow (L/s) and its origin (`.engineer` if directly entered, `.derived` if `averageFlow * peakingFactor`).
    public var resolvedDesignFlow: (flowLPS: Double, origin: SWMMLiftStationValueOrigin)? {
        if let q = designFlowLPS, q > 0 { return (q, .engineer) }
        if let qAvg = averageFlowLPS, qAvg > 0, let pf = peakingFactor, pf > 0 {
            return (qAvg * pf, .derived)
        }
        return nil
    }

    /// Resolves active wet-well volume (m³) and its origin (`.engineer` if directly entered, `.derived` if `area * (start - stop)`).
    public var resolvedActiveVolume: (volumeM3: Double, origin: SWMMLiftStationValueOrigin)? {
        if let v = wetWellActiveVolumeM3, v > 0 { return (v, .engineer) }
        if let a = wetWellPlanAreaM2, a > 0,
           let start = startDepthMeters, let stop = stopDepthMeters, start > stop {
            return (a * (start - stop), .derived)
        }
        return nil
    }

    /// Resolves wet-well plan area (m²) for SWMM `[STORAGE]` functional curve (`Area = coeffA`).
    public var resolvedPlanAreaM2: (areaM2: Double, origin: SWMMLiftStationValueOrigin)? {
        if let a = wetWellPlanAreaM2, a > 0 { return (a, .engineer) }
        if let v = wetWellActiveVolumeM3, v > 0,
           let start = startDepthMeters, let stop = stopDepthMeters, start > stop {
            return (v / (start - stop), .derived)
        }
        return nil
    }

    /// Resolves min/max force-main velocity limits from the active standard (if sourced) or engineer input.
    public func resolvedMinVelocity(standard: DesignStandard) -> (value: Double, origin: SWMMLiftStationValueOrigin, note: String)? {
        if let eng = engineerMinVelocityMS, eng > 0 {
            return (eng, .engineer, "Engineer-specified minimum force-main velocity")
        }
        let rule = standard.liftStationRules.minForceMainVelocityMS
        if let v = rule.value {
            return (v, .standard, rule.sourceReference)
        }
        return nil
    }

    public func resolvedMaxVelocity(standard: DesignStandard) -> (value: Double, origin: SWMMLiftStationValueOrigin, note: String)? {
        if let eng = engineerMaxVelocityMS, eng > 0 {
            return (eng, .engineer, "Engineer-specified maximum force-main velocity")
        }
        let rule = standard.liftStationRules.maxForceMainVelocityMS
        if let v = rule.value {
            return (v, .standard, rule.sourceReference)
        }
        return nil
    }

    public func resolvedMinInstalledPumps(standard: DesignStandard) -> (value: Int, origin: SWMMLiftStationValueOrigin, note: String)? {
        if let eng = engineerMinInstalledPumps, eng > 0 {
            return (eng, .engineer, "Engineer-specified minimum installed pumps")
        }
        let rule = standard.liftStationRules.minInstalledPumps
        if let v = rule.value {
            return (v, .standard, rule.sourceReference)
        }
        return nil
    }

    public func resolvedStandbyPumpsRequired(standard: DesignStandard) -> (value: Int, origin: SWMMLiftStationValueOrigin, note: String)? {
        if let eng = engineerStandbyPumpsRequired, eng >= 0 {
            return (eng, .engineer, "Engineer-specified standby pump count")
        }
        let rule = standard.liftStationRules.standbyPumpsRequired
        if let v = rule.value {
            return (v, .standard, rule.sourceReference)
        }
        return nil
    }
}

// MARK: - T1: Decision Support & Engineer-Only Cost Comparison

public enum SWMMGravityAlternativeKind: String, Codable, Hashable, Sendable {
    case raiseDepthCap = "raise_cap"
    case reroute = "reroute"
    case acceptDeepTrench = "accept_deep_trench"
    case liftStation = "lift_station"
}

public struct SWMMGravityAlternativeOption: Codable, Hashable, Sendable, Identifiable {
    public var id: String { kind.rawValue }
    public let kind: SWMMGravityAlternativeKind
    public let label: String
    public let description: String
    public let requiresConfirmation: Bool

    public init(kind: SWMMGravityAlternativeKind, label: String, description: String, requiresConfirmation: Bool = true) {
        self.kind = kind
        self.label = label
        self.description = description
        self.requiresConfirmation = requiresConfirmation
    }
}

/// Engineer-supplied unit costs for comparing a lift station against a deep-trench gravity alternative.
/// All fields default to `nil`; missing unit costs block cost comparison rather than inventing numbers.
public struct SWMMLiftStationEngineerUnitCosts: Codable, Hashable, Sendable {
    public var currency: String?
    /// Deep-trench excavation & backfill unit cost per m³.
    public var deepTrenchExcavationPerM3: Double?
    /// Deep-trench shoring / dewatering cost per linear meter of trench.
    public var deepTrenchShoringPerMeter: Double?
    /// Deep-trench gravity pipe supply & installation cost per linear meter.
    public var deepTrenchPipePerMeter: Double?
    /// Trench width (m) used to compute excavation volume (`length * width * depth`).
    public var deepTrenchWidthMeters: Double?
    /// Lift station civil + mechanical + electrical lump-sum capital cost.
    public var liftStationCivilMechanicalLumpSum: Double?
    /// Force-main supply & trench installation cost per linear meter.
    public var forceMainPerMeter: Double?

    public init(
        currency: String? = nil,
        deepTrenchExcavationPerM3: Double? = nil,
        deepTrenchShoringPerMeter: Double? = nil,
        deepTrenchPipePerMeter: Double? = nil,
        deepTrenchWidthMeters: Double? = nil,
        liftStationCivilMechanicalLumpSum: Double? = nil,
        forceMainPerMeter: Double? = nil
    ) {
        self.currency = currency
        self.deepTrenchExcavationPerM3 = deepTrenchExcavationPerM3
        self.deepTrenchShoringPerMeter = deepTrenchShoringPerMeter
        self.deepTrenchPipePerMeter = deepTrenchPipePerMeter
        self.deepTrenchWidthMeters = deepTrenchWidthMeters
        self.liftStationCivilMechanicalLumpSum = liftStationCivilMechanicalLumpSum
        self.forceMainPerMeter = forceMainPerMeter
    }
}

public struct SWMMLiftStationCostComparison: Codable, Hashable, Sendable {
    public let currency: String
    public let deepTrenchLengthMeters: Double
    public let deepTrenchDepthMeters: Double
    public let deepTrenchExcavationVolumeM3: Double
    public let deepTrenchTotalCost: Double
    public let liftStationForceMainLengthMeters: Double
    public let liftStationTotalCost: Double
    public let differenceLiftMinusTrench: Double
    public let lowerCostOption: String
    public let inputAudit: [SWMMLiftStationAuditEntry]
}

public enum SWMMLiftStationCostComparisonResult: Sendable {
    case computed(SWMMLiftStationCostComparison)
    case blocked(missingInputs: [SWMMLiftStationInputQuestion])
}

public struct SWMMLiftStationDecisionCard: Sendable {
    public let targetID: String
    public let targetKind: String // "infeasible_reach" or "basin"
    public let options: [SWMMGravityAlternativeOption]
    public let missingStationInputs: [SWMMLiftStationInputQuestion]
    public let costComparison: SWMMLiftStationCostComparisonResult
    public let appliedAutomatically: Bool
}

// MARK: - T3: Hydraulic Check Result

public enum SWMMLiftStationFlowStatus: String, Codable, Hashable, Sendable {
    case atOrAboveDesign = "at_or_above_design"
    case belowDesign = "below_design"
    case noIntersection = "no_intersection"
}

public enum SWMMLiftStationVelocityStatus: String, Codable, Hashable, Sendable {
    case withinLimits = "within_limits"
    case belowMinimum = "below_minimum"
    case aboveMaximum = "above_maximum"
    case limitsIncomplete = "limits_incomplete"
}

public enum SWMMLiftStationCurveRangeStatus: String, Codable, Hashable, Sendable {
    case withinAllowedRange = "within_allowed_range"
    case belowAllowedMin = "below_allowed_min"
    case aboveAllowedMax = "above_allowed_max"
    case notDefined = "not_defined"
}

public struct SWMMLiftStationHydraulicResult: Codable, Hashable, Sendable {
    public let forceMainEquation: String
    public let staticLiftMeters: Double
    public let staticLiftReference: SWMMStaticLiftReference
    public let designFlowLPS: Double
    public let operatingFlowLPS: Double?
    public let operatingHeadMeters: Double?
    public let frictionHeadAtOperatingPointM: Double?
    public let minorLossHeadAtOperatingPointM: Double?
    public let flowStatus: SWMMLiftStationFlowStatus
    public let forceMainVelocityMS: Double?
    public let standardMinVelocityMS: Double?
    public let standardMaxVelocityMS: Double?
    public let minVelocitySource: String
    public let maxVelocitySource: String
    public let velocityStatus: SWMMLiftStationVelocityStatus?
    public let pumpCurveRangeStatus: SWMMLiftStationCurveRangeStatus
    public let minCycleTimeMinutes: Double?
    public let designCycleTimeMinutes: Double?
    public let maxStartsPerHourComputed: Double?
    public let maxStartsPerHourLimit: Double?
    public let startsPerHourExceeded: Bool
    public let submergenceOK: Bool
    public let redundancyOK: Bool
}

// MARK: - T4 & T5: Stored Station Record & Compliance Entry

public struct SWMMLiftStationRecord: Codable, Hashable, Sendable, Identifiable {
    public var id: String { spec.stationID }
    public let spec: SWMMLiftStationSpec
    public let standardName: String
    public let storageNodeID: String
    public let manifoldNodeID: String
    public let pumpLinkID: String
    public let forceMainConduitID: String
    public let curveID: String
    public let inputAudit: [SWMMLiftStationAuditEntry]
    public let hydraulicResult: SWMMLiftStationHydraulicResult?
    public let missingInputs: [SWMMLiftStationInputQuestion]
    public let createdTimestamp: String

    public init(
        spec: SWMMLiftStationSpec,
        standardName: String,
        storageNodeID: String,
        manifoldNodeID: String,
        pumpLinkID: String,
        forceMainConduitID: String,
        curveID: String,
        inputAudit: [SWMMLiftStationAuditEntry],
        hydraulicResult: SWMMLiftStationHydraulicResult?,
        missingInputs: [SWMMLiftStationInputQuestion],
        createdTimestamp: String
    ) {
        self.spec = spec
        self.standardName = standardName
        self.storageNodeID = storageNodeID
        self.manifoldNodeID = manifoldNodeID
        self.pumpLinkID = pumpLinkID
        self.forceMainConduitID = forceMainConduitID
        self.curveID = curveID
        self.inputAudit = inputAudit
        self.hydraulicResult = hydraulicResult
        self.missingInputs = missingInputs
        self.createdTimestamp = createdTimestamp
    }
}

public struct SWMMLiftStationComplianceEntry: Codable, Hashable, Sendable {
    public let stationID: String
    public let roleTag: String
    public let storageNodeID: String
    public let manifoldNodeID: String
    public let pumpLinkID: String
    public let forceMainConduitID: String
    public let curveID: String
    public let inputs: [SWMMLiftStationAuditEntry]
    public let hydraulicResult: SWMMLiftStationHydraulicResult?
    public let findings: [String]
    public let missingInputs: [SWMMLiftStationInputQuestion]
}

public enum SWMMLiftStationApplyResult: Sendable {
    case requiresConfirmation(decisionCard: SWMMLiftStationDecisionCard)
    case blocked(missingInputs: [SWMMLiftStationInputQuestion])
    case applied(model: SWMMModel, record: SWMMLiftStationRecord)
}

// MARK: - Lift Station Engine (T1–T5)

public enum SWMMLiftStationEngine {

    // MARK: T1 Decision Support

    public static func decisionOptions(
        forInfeasibleReach reach: SWMMInfeasibleReach,
        in model: SWMMModel,
        standard: DesignStandard = .awwa,
        stationSpec: SWMMLiftStationSpec? = nil,
        engineerCosts: SWMMLiftStationEngineerUnitCosts? = nil
    ) -> SWMMLiftStationDecisionCard {
        let spec = stationSpec ?? SWMMLiftStationSpec(
            stationID: "LS-\(reach.fromNode)",
            wetWellNodeID: reach.fromNode,
            dischargeNodeID: reach.toNode
        )
        let missing = validateInputs(spec: spec, in: model, standard: standard)
        let costRes = compareCosts(
            deepTrenchLengthMeters: reach.length,
            deepTrenchDepthMeters: reach.requiredDepth,
            forceMainLengthMeters: spec.forceMainLengthMeters,
            engineerCosts: engineerCosts
        )
        let options = [
            SWMMGravityAlternativeOption(
                kind: .raiseDepthCap,
                label: "Raise depth cap",
                description: String(format: "Raise manhole depth cap above %.2f m to accommodate %.2f m required depth.", reach.maxDepthCap, reach.requiredDepth)
            ),
            SWMMGravityAlternativeOption(
                kind: .reroute,
                label: "Reroute alignment",
                description: "Reroute gravity sewer along a lower-ground corridor."
            ),
            SWMMGravityAlternativeOption(
                kind: .acceptDeepTrench,
                label: "Accept deep trench",
                description: String(format: "Construct %.1f m reach at %.2f m depth with engineered shoring/dewatering.", reach.length, reach.requiredDepth)
            ),
            SWMMGravityAlternativeOption(
                kind: .liftStation,
                label: "Lift station",
                description: "Install a wet-well lift station, pump, and force main from \(reach.fromNode) to \(reach.toNode) (requires engineer inputs and explicit confirmation)."
            )
        ]
        return SWMMLiftStationDecisionCard(
            targetID: reach.conduitID,
            targetKind: "infeasible_reach",
            options: options,
            missingStationInputs: missing,
            costComparison: costRes,
            appliedAutomatically: false
        )
    }

    public static func decisionOptions(
        forBasin basin: SWMMRawTerrainBasin,
        in model: SWMMModel,
        standard: DesignStandard = .awwa,
        stationSpec: SWMMLiftStationSpec? = nil,
        engineerCosts: SWMMLiftStationEngineerUnitCosts? = nil,
        deepTrenchLengthMeters: Double? = nil,
        deepTrenchDepthMeters: Double? = nil
    ) -> SWMMLiftStationDecisionCard {
        let spec = stationSpec ?? SWMMLiftStationSpec(
            stationID: "LS-\(basin.nodeID)",
            wetWellNodeID: basin.nodeID,
            dischargeNodeID: basin.lowestNeighborID
        )
        let missing = validateInputs(spec: spec, in: model, standard: standard)
        let costRes = compareCosts(
            deepTrenchLengthMeters: deepTrenchLengthMeters,
            deepTrenchDepthMeters: deepTrenchDepthMeters,
            forceMainLengthMeters: spec.forceMainLengthMeters,
            engineerCosts: engineerCosts
        )
        let options = [
            SWMMGravityAlternativeOption(
                kind: .raiseDepthCap,
                label: "Raise depth cap",
                description: "Raise depth cap to allow deeper gravity cut out of basin \(basin.nodeID)."
            ),
            SWMMGravityAlternativeOption(
                kind: .reroute,
                label: "Reroute / add second outfall",
                description: "Add a second outfall at basin \(basin.nodeID) or reroute toward a lower outlet."
            ),
            SWMMGravityAlternativeOption(
                kind: .acceptDeepTrench,
                label: "Accept deep trench",
                description: basin.lowestNeighborID.isEmpty
                    ? "Excavate deep trench to drain basin by gravity."
                    : String(format: "Excavate deep trench past %.2f m terrain rise toward %@.", basin.depthBelowLowestNeighbor, basin.lowestNeighborID)
            ),
            SWMMGravityAlternativeOption(
                kind: .liftStation,
                label: "Lift station",
                description: "Install a wet-well lift station, pump, and force main lifting flow out of basin \(basin.nodeID) (requires engineer inputs and explicit confirmation)."
            )
        ]
        return SWMMLiftStationDecisionCard(
            targetID: basin.nodeID,
            targetKind: "basin",
            options: options,
            missingStationInputs: missing,
            costComparison: costRes,
            appliedAutomatically: false
        )
    }

    /// T1/T6.5: Cost comparison using strictly engineer-supplied unit costs. Refuses to run if any cost or dimension is missing.
    public static func compareCosts(
        deepTrenchLengthMeters: Double?,
        deepTrenchDepthMeters: Double?,
        forceMainLengthMeters: Double?,
        engineerCosts: SWMMLiftStationEngineerUnitCosts?
    ) -> SWMMLiftStationCostComparisonResult {
        var missing: [SWMMLiftStationInputQuestion] = []
        if deepTrenchLengthMeters == nil || (deepTrenchLengthMeters ?? 0) <= 0 {
            missing.append(SWMMLiftStationInputQuestion(field: "deepTrenchLengthMeters", question: "What is the deep-trench gravity reach length?", expectedUnit: "m"))
        }
        if deepTrenchDepthMeters == nil || (deepTrenchDepthMeters ?? 0) <= 0 {
            missing.append(SWMMLiftStationInputQuestion(field: "deepTrenchDepthMeters", question: "What is the required deep-trench excavation depth?", expectedUnit: "m"))
        }
        if forceMainLengthMeters == nil || (forceMainLengthMeters ?? 0) <= 0 {
            missing.append(SWMMLiftStationInputQuestion(field: "forceMainLengthMeters", question: "What is the force main length?", expectedUnit: "m"))
        }
        let c = engineerCosts
        if c?.deepTrenchExcavationPerM3 == nil || (c?.deepTrenchExcavationPerM3 ?? -1) < 0 {
            missing.append(SWMMLiftStationInputQuestion(field: "deepTrenchExcavationPerM3", question: "What is the engineer-supplied deep-trench excavation unit cost?", expectedUnit: "currency/m³"))
        }
        if c?.deepTrenchShoringPerMeter == nil || (c?.deepTrenchShoringPerMeter ?? -1) < 0 {
            missing.append(SWMMLiftStationInputQuestion(field: "deepTrenchShoringPerMeter", question: "What is the engineer-supplied deep-trench shoring/dewatering cost per meter?", expectedUnit: "currency/m"))
        }
        if c?.deepTrenchPipePerMeter == nil || (c?.deepTrenchPipePerMeter ?? -1) < 0 {
            missing.append(SWMMLiftStationInputQuestion(field: "deepTrenchPipePerMeter", question: "What is the engineer-supplied gravity pipe unit cost per meter?", expectedUnit: "currency/m"))
        }
        if c?.deepTrenchWidthMeters == nil || (c?.deepTrenchWidthMeters ?? 0) <= 0 {
            missing.append(SWMMLiftStationInputQuestion(field: "deepTrenchWidthMeters", question: "What is the deep-trench excavation width?", expectedUnit: "m"))
        }
        if c?.liftStationCivilMechanicalLumpSum == nil || (c?.liftStationCivilMechanicalLumpSum ?? -1) < 0 {
            missing.append(SWMMLiftStationInputQuestion(field: "liftStationCivilMechanicalLumpSum", question: "What is the engineer-supplied lift station civil/mechanical/electrical lump-sum cost?", expectedUnit: "currency"))
        }
        if c?.forceMainPerMeter == nil || (c?.forceMainPerMeter ?? -1) < 0 {
            missing.append(SWMMLiftStationInputQuestion(field: "forceMainPerMeter", question: "What is the engineer-supplied force-main installed unit cost per meter?", expectedUnit: "currency/m"))
        }

        if !missing.isEmpty {
            return .blocked(missingInputs: missing)
        }

        let trenchL = deepTrenchLengthMeters!
        let trenchD = deepTrenchDepthMeters!
        let fmL = forceMainLengthMeters!
        let costs = c!
        let curr = (costs.currency?.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty == false) ? costs.currency! : "currency"

        let excVol = trenchL * costs.deepTrenchWidthMeters! * trenchD
        let deepTrenchCost = excVol * costs.deepTrenchExcavationPerM3!
            + trenchL * costs.deepTrenchShoringPerMeter!
            + trenchL * costs.deepTrenchPipePerMeter!
        let liftStationCost = costs.liftStationCivilMechanicalLumpSum! + fmL * costs.forceMainPerMeter!
        let diff = liftStationCost - deepTrenchCost
        let lower = liftStationCost <= deepTrenchCost ? "lift station" : "deep trench"

        let audit: [SWMMLiftStationAuditEntry] = [
            SWMMLiftStationAuditEntry(parameter: "deepTrenchExcavationPerM3", value: String(format: "%.2f", costs.deepTrenchExcavationPerM3!), unit: "\(curr)/m³", origin: .engineer),
            SWMMLiftStationAuditEntry(parameter: "deepTrenchShoringPerMeter", value: String(format: "%.2f", costs.deepTrenchShoringPerMeter!), unit: "\(curr)/m", origin: .engineer),
            SWMMLiftStationAuditEntry(parameter: "deepTrenchPipePerMeter", value: String(format: "%.2f", costs.deepTrenchPipePerMeter!), unit: "\(curr)/m", origin: .engineer),
            SWMMLiftStationAuditEntry(parameter: "deepTrenchWidthMeters", value: String(format: "%.2f", costs.deepTrenchWidthMeters!), unit: "m", origin: .engineer),
            SWMMLiftStationAuditEntry(parameter: "liftStationCivilMechanicalLumpSum", value: String(format: "%.2f", costs.liftStationCivilMechanicalLumpSum!), unit: curr, origin: .engineer),
            SWMMLiftStationAuditEntry(parameter: "forceMainPerMeter", value: String(format: "%.2f", costs.forceMainPerMeter!), unit: "\(curr)/m", origin: .engineer),
            SWMMLiftStationAuditEntry(parameter: "deepTrenchExcavationVolumeM3", value: String(format: "%.2f", excVol), unit: "m³", origin: .derived),
            SWMMLiftStationAuditEntry(parameter: "deepTrenchTotalCost", value: String(format: "%.2f", deepTrenchCost), unit: curr, origin: .derived),
            SWMMLiftStationAuditEntry(parameter: "liftStationTotalCost", value: String(format: "%.2f", liftStationCost), unit: curr, origin: .derived)
        ]

        return .computed(SWMMLiftStationCostComparison(
            currency: curr,
            deepTrenchLengthMeters: trenchL,
            deepTrenchDepthMeters: trenchD,
            deepTrenchExcavationVolumeM3: excVol,
            deepTrenchTotalCost: deepTrenchCost,
            liftStationForceMainLengthMeters: fmL,
            liftStationTotalCost: liftStationCost,
            differenceLiftMinusTrench: diff,
            lowerCostOption: lower,
            inputAudit: audit
        ))
    }

    // MARK: T2 Input Validation (Missing Inputs + Unsourced Standard Rules -> Explicit Question List)

    public static func validateInputs(
        spec: SWMMLiftStationSpec,
        in model: SWMMModel,
        standard: DesignStandard
    ) -> [SWMMLiftStationInputQuestion] {
        var questions: [SWMMLiftStationInputQuestion] = []
        let allNodes = Set(model.allNodeIDs)
        let rules = standard.liftStationRules

        if !allNodes.contains(spec.wetWellNodeID) {
            questions.append(SWMMLiftStationInputQuestion(
                field: "wetWellNodeID",
                question: "Which existing SWMM node is the lift station wet well location?",
                expectedUnit: "node ID"
            ))
        }
        if let dID = spec.dischargeNodeID, !dID.isEmpty {
            if !allNodes.contains(dID) {
                questions.append(SWMMLiftStationInputQuestion(
                    field: "dischargeNodeID",
                    question: "Discharge node '\(dID)' was not found in the model. Which existing node is the force-main discharge point?",
                    expectedUnit: "node ID"
                ))
            } else if dID == spec.wetWellNodeID {
                questions.append(SWMMLiftStationInputQuestion(
                    field: "dischargeNodeID",
                    question: "Discharge node must differ from wet-well node '\(spec.wetWellNodeID)'. Which downstream node receives the force main?",
                    expectedUnit: "node ID"
                ))
            }
        } else {
            questions.append(SWMMLiftStationInputQuestion(
                field: "dischargeNodeID",
                question: "Which node is the force-main discharge point?",
                expectedUnit: "node ID"
            ))
        }

        if spec.resolvedDesignFlow == nil {
            questions.append(SWMMLiftStationInputQuestion(
                field: "designFlowLPS",
                question: "What is the lift station design flow (or average flow and peaking factor)?",
                expectedUnit: "L/s"
            ))
        }
        if spec.forceMainLengthMeters == nil || (spec.forceMainLengthMeters ?? 0) <= 0 {
            questions.append(SWMMLiftStationInputQuestion(
                field: "forceMainLengthMeters",
                question: "What is the force main length?",
                expectedUnit: "m"
            ))
        }
        if spec.forceMainDiameterMeters == nil || (spec.forceMainDiameterMeters ?? 0) <= 0 {
            questions.append(SWMMLiftStationInputQuestion(
                field: "forceMainDiameterMeters",
                question: "What is the force main internal diameter?",
                expectedUnit: "m"
            ))
        }
        if spec.forceMainMaterial?.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ?? true {
            questions.append(SWMMLiftStationInputQuestion(
                field: "forceMainMaterial",
                question: "What is the force main pipe material (e.g. HDPE PE100, Ductile Iron, PVC)?",
                expectedUnit: "text"
            ))
        }
        if spec.forceMainRoughness == nil || (spec.forceMainRoughness ?? 0) <= 0 {
            let unit = model.options.forceMainEquation == .hw ? "Hazen-Williams C" : "Darcy-Weisbach roughness (mm)"
            questions.append(SWMMLiftStationInputQuestion(
                field: "forceMainRoughness",
                question: "What is the force main roughness for \(model.options.forceMainEquation.rawValue)?",
                expectedUnit: unit
            ))
        }
        if spec.minorLossK == nil || (spec.minorLossK ?? -1) < 0 {
            questions.append(SWMMLiftStationInputQuestion(
                field: "minorLossK",
                question: "What is the total minor-loss coefficient (sum of K for valves, fittings, and exit)?",
                expectedUnit: "dimensionless"
            ))
        }

        // Standard rule values with no verifiable source surface as explicit engineer questions
        if spec.resolvedMinVelocity(standard: standard) == nil {
            questions.append(SWMMLiftStationInputQuestion(
                field: "engineerMinVelocityMS",
                question: "Active standard (\(standard.shortName)) has no verified source for minimum force-main velocity. What minimum velocity limit should be enforced?",
                expectedUnit: "m/s"
            ))
        }
        if spec.resolvedMaxVelocity(standard: standard) == nil {
            questions.append(SWMMLiftStationInputQuestion(
                field: "engineerMaxVelocityMS",
                question: "Active standard (\(standard.shortName)) has no verified source for maximum force-main velocity. What maximum velocity limit should be enforced?",
                expectedUnit: "m/s"
            ))
        } else if let minV = spec.resolvedMinVelocity(standard: standard)?.value,
                  let maxV = spec.resolvedMaxVelocity(standard: standard)?.value,
                  maxV <= minV {
            questions.append(SWMMLiftStationInputQuestion(
                field: "engineerMaxVelocityMS",
                question: String(format: "Maximum velocity limit (%.2f m/s) must exceed minimum velocity limit (%.2f m/s).", maxV, minV),
                expectedUnit: "m/s"
            ))
        }
        if spec.resolvedMinInstalledPumps(standard: standard) == nil {
            questions.append(SWMMLiftStationInputQuestion(
                field: "engineerMinInstalledPumps",
                question: "Active standard (\(standard.shortName)) has no verified source for minimum installed pump count. What minimum installed pump count is required?",
                expectedUnit: "count"
            ))
        }
        if spec.resolvedStandbyPumpsRequired(standard: standard) == nil {
            questions.append(SWMMLiftStationInputQuestion(
                field: "engineerStandbyPumpsRequired",
                question: "Active standard (\(standard.shortName)) has no verified source for standby pump redundancy. How many standby pumps are required (e.g. 1 for N+1)?",
                expectedUnit: "count"
            ))
        }

        if spec.numberOfPumps == nil || (spec.numberOfPumps ?? 0) <= 0 {
            questions.append(SWMMLiftStationInputQuestion(
                field: "numberOfPumps",
                question: "How many total pumps are installed (\(rules.redundancyRuleDescription))?",
                expectedUnit: "count"
            ))
        }
        if spec.dutyPumpCount == nil || (spec.dutyPumpCount ?? 0) <= 0 {
            questions.append(SWMMLiftStationInputQuestion(
                field: "dutyPumpCount",
                question: "How many duty pumps operate simultaneously at design flow?",
                expectedUnit: "count"
            ))
        }
        if spec.startDepthMeters == nil || (spec.startDepthMeters ?? 0) <= 0 {
            questions.append(SWMMLiftStationInputQuestion(
                field: "startDepthMeters",
                question: "What is the pump start (lead-on) water depth above wet-well invert?",
                expectedUnit: "m"
            ))
        }
        if spec.stopDepthMeters == nil || (spec.stopDepthMeters ?? -1) < 0 {
            questions.append(SWMMLiftStationInputQuestion(
                field: "stopDepthMeters",
                question: "What is the pump stop (shutoff) water depth above wet-well invert?",
                expectedUnit: "m"
            ))
        } else if let start = spec.startDepthMeters, let stop = spec.stopDepthMeters, start <= stop {
            questions.append(SWMMLiftStationInputQuestion(
                field: "startDepthMeters",
                question: "Pump start depth (\(start) m) must exceed stop depth (\(stop) m). What are the corrected start/stop depths?",
                expectedUnit: "m"
            ))
        }
        if spec.resolvedActiveVolume == nil {
            questions.append(SWMMLiftStationInputQuestion(
                field: "wetWellActiveVolumeM3",
                question: "What is the active wet-well storage volume (or wet-well plan area with start/stop depths)?",
                expectedUnit: "m³"
            ))
        }
        if spec.minimumSubmergenceMeters == nil || (spec.minimumSubmergenceMeters ?? -1) < 0 {
            questions.append(SWMMLiftStationInputQuestion(
                field: "minimumSubmergenceMeters",
                question: "What is the minimum required pump submergence depth?",
                expectedUnit: "m"
            ))
        }
        if spec.maxStartsPerHour == nil || (spec.maxStartsPerHour ?? 0) <= 0 {
            questions.append(SWMMLiftStationInputQuestion(
                field: "maxStartsPerHour",
                question: "What is the motor's maximum allowable starts per hour?",
                expectedUnit: "starts/hr"
            ))
        }
        if let curve = spec.pumpCurve {
            let curveErrors = curve.validateSWMMPump3Ordering()
            for err in curveErrors {
                questions.append(SWMMLiftStationInputQuestion(
                    field: "pumpCurve",
                    question: err,
                    expectedUnit: "(L/s, m)"
                ))
            }
        } else {
            questions.append(SWMMLiftStationInputQuestion(
                field: "pumpCurve",
                question: "What is the pump curve (SWMM curve type and flow-head points)?",
                expectedUnit: "(L/s, m)"
            ))
        }

        return questions
    }

    // MARK: T3 Hydraulic Check & Curve Intersection

    /// Computes friction headloss (m) for SI inputs (Q in m³/s, L in m, D in m).
    public static func frictionHeadlossMeters(
        flowM3s: Double,
        lengthMeters: Double,
        diameterMeters: Double,
        roughness: Double,
        equation: SWMMForceMainEquation
    ) -> Double {
        guard flowM3s > 0, lengthMeters > 0, diameterMeters > 0, roughness > 0 else { return 0.0 }
        switch equation {
        case .hw:
            // SI Hazen-Williams: hf = 10.67 * L * Q^1.852 / (C^1.852 * D^4.8704)
            return 10.67 * lengthMeters * pow(flowM3s, 1.852) / (pow(roughness, 1.852) * pow(diameterMeters, 4.8704))
        case .dw:
            // SI Darcy-Weisbach: roughness input is in mm (SWMM 5.2 SI convention)
            let area = Double.pi * diameterMeters * diameterMeters / 4.0
            let v = flowM3s / area
            let g = 9.80665
            let nu = 1.004e-6 // kinematic viscosity of water at 20 °C (m²/s)
            let re = max(1.0, v * diameterMeters / nu)
            let epsMeters = roughness / 1000.0
            let f: Double
            if re < 2000.0 {
                f = 64.0 / re
            } else {
                // Colebrook-White solved via Swamee-Jain seed + 6 fixed-point iterations
                var fEst = 0.25 / pow(log10((epsMeters / (3.7 * diameterMeters)) + (5.74 / pow(re, 0.9))), 2.0)
                for _ in 0..<6 {
                    let rhs = -2.0 * log10((epsMeters / (3.7 * diameterMeters)) + (2.51 / (re * sqrt(max(1e-9, fEst)))))
                    fEst = 1.0 / (rhs * rhs)
                }
                f = fEst
            }
            return f * (lengthMeters / diameterMeters) * (v * v) / (2.0 * g)
        }
    }

    /// Computes system head (m) at flow `flowLPS`: `H_sys(Q) = H_static + h_f(Q) + K * v² / (2g)`.
    public static func systemHeadMeters(
        flowLPS: Double,
        staticLiftMeters: Double,
        lengthMeters: Double,
        diameterMeters: Double,
        roughness: Double,
        minorLossK: Double,
        equation: SWMMForceMainEquation
    ) -> (totalHead: Double, frictionHead: Double, minorLossHead: Double) {
        let qM3s = max(0.0, flowLPS) / 1000.0
        let area = Double.pi * diameterMeters * diameterMeters / 4.0
        let v = area > 0 ? (qM3s / area) : 0.0
        let hf = frictionHeadlossMeters(
            flowM3s: qM3s,
            lengthMeters: lengthMeters,
            diameterMeters: diameterMeters,
            roughness: roughness,
            equation: equation
        )
        let hm = minorLossK * (v * v) / (2.0 * 9.80665)
        return (staticLiftMeters + hf + hm, hf, hm)
    }

    /// Evaluates piecewise-linear pump head (m) at total station flow `flowLPS` (scales flow by `dutyPumpCount` in parallel).
    public static func pumpHeadMeters(curve: SWMMLiftStationPumpCurve, totalFlowLPS: Double, dutyPumpCount: Int = 1) -> Double? {
        let pts = curve.points.sorted { $0.flowLPS < $1.flowLPS }
        guard pts.count >= 2 else { return nil }
        let qPerPump = totalFlowLPS / Double(max(1, dutyPumpCount))
        guard qPerPump >= pts.first!.flowLPS - 1e-9, qPerPump <= pts.last!.flowLPS + 1e-9 else { return nil }
        if qPerPump <= pts.first!.flowLPS { return pts.first!.headMeters }
        if qPerPump >= pts.last!.flowLPS { return pts.last!.headMeters }
        for i in 0..<(pts.count - 1) {
            let a = pts[i], b = pts[i + 1]
            if qPerPump >= a.flowLPS - 1e-12 && qPerPump <= b.flowLPS + 1e-12 {
                let span = b.flowLPS - a.flowLPS
                if abs(span) < 1e-12 { return a.headMeters }
                let t = (qPerPump - a.flowLPS) / span
                return a.headMeters + t * (b.headMeters - a.headMeters)
            }
        }
        return nil
    }

    /// Finds the intersection of the pump curve and system curve on the pump curve's flow domain.
    public static func findOperatingPoint(
        staticLiftMeters: Double,
        lengthMeters: Double,
        diameterMeters: Double,
        roughness: Double,
        minorLossK: Double,
        equation: SWMMForceMainEquation,
        curve: SWMMLiftStationPumpCurve,
        dutyPumpCount: Int = 1
    ) -> (flowLPS: Double, headMeters: Double, frictionHead: Double, minorLossHead: Double)? {
        let pts = curve.points.sorted { $0.flowLPS < $1.flowLPS }
        guard pts.count >= 2 else { return nil }
        let nDuty = Double(max(1, dutyPumpCount))
        let qMin = pts.first!.flowLPS * nDuty
        let qMax = pts.last!.flowLPS * nDuty
        guard qMax > qMin else { return nil }

        func residual(_ q: Double) -> Double? {
            guard let hp = pumpHeadMeters(curve: curve, totalFlowLPS: q, dutyPumpCount: dutyPumpCount) else { return nil }
            let hs = systemHeadMeters(
                flowLPS: q,
                staticLiftMeters: staticLiftMeters,
                lengthMeters: lengthMeters,
                diameterMeters: diameterMeters,
                roughness: roughness,
                minorLossK: minorLossK,
                equation: equation
            ).totalHead
            return hp - hs
        }

        let sampleCount = 200
        var bracket: (Double, Double)? = nil
        var prevQ = qMin
        guard var prevR = residual(prevQ) else { return nil }
        if abs(prevR) < 1e-7 {
            let sys = systemHeadMeters(flowLPS: prevQ, staticLiftMeters: staticLiftMeters, lengthMeters: lengthMeters, diameterMeters: diameterMeters, roughness: roughness, minorLossK: minorLossK, equation: equation)
            return (prevQ, sys.totalHead, sys.frictionHead, sys.minorLossHead)
        }
        for step in 1...sampleCount {
            let q = qMin + (qMax - qMin) * Double(step) / Double(sampleCount)
            guard let r = residual(q) else { continue }
            if abs(r) < 1e-7 {
                let sys = systemHeadMeters(flowLPS: q, staticLiftMeters: staticLiftMeters, lengthMeters: lengthMeters, diameterMeters: diameterMeters, roughness: roughness, minorLossK: minorLossK, equation: equation)
                return (q, sys.totalHead, sys.frictionHead, sys.minorLossHead)
            }
            if (prevR > 0 && r < 0) || (prevR < 0 && r > 0) {
                bracket = (prevQ, q)
                break
            }
            prevQ = q
            prevR = r
        }

        guard var (lo, hi) = bracket, let rLoInit = residual(lo) else { return nil }
        var rLo = rLoInit
        for _ in 0..<80 {
            let mid = 0.5 * (lo + hi)
            guard let rMid = residual(mid) else { break }
            if abs(rMid) < 1e-8 || (hi - lo) < 1e-7 {
                let sys = systemHeadMeters(flowLPS: mid, staticLiftMeters: staticLiftMeters, lengthMeters: lengthMeters, diameterMeters: diameterMeters, roughness: roughness, minorLossK: minorLossK, equation: equation)
                return (mid, sys.totalHead, sys.frictionHead, sys.minorLossHead)
            }
            if (rLo > 0 && rMid > 0) || (rLo < 0 && rMid < 0) {
                lo = mid
                rLo = rMid
            } else {
                hi = mid
            }
        }
        let qSol = 0.5 * (lo + hi)
        let sys = systemHeadMeters(flowLPS: qSol, staticLiftMeters: staticLiftMeters, lengthMeters: lengthMeters, diameterMeters: diameterMeters, roughness: roughness, minorLossK: minorLossK, equation: equation)
        return (qSol, sys.totalHead, sys.frictionHead, sys.minorLossHead)
    }

    public static func evaluateHydraulics(
        spec: SWMMLiftStationSpec,
        in model: SWMMModel,
        standard: DesignStandard
    ) -> SWMMLiftStationHydraulicResult? {
        guard let dischargeID = spec.dischargeNodeID,
              let qDesign = spec.resolvedDesignFlow?.flowLPS,
              let fmLen = spec.forceMainLengthMeters, fmLen > 0,
              let fmDiam = spec.forceMainDiameterMeters, fmDiam > 0,
              let fmRough = spec.forceMainRoughness, fmRough > 0,
              let minorK = spec.minorLossK, minorK >= 0,
              let curve = spec.pumpCurve, curve.points.count >= 2,
              let dutyCount = spec.dutyPumpCount, dutyCount > 0,
              let totalPumps = spec.numberOfPumps, totalPumps > 0 else {
            return nil
        }

        guard let zWet = nodeElevation(id: spec.wetWellNodeID, reference: spec.staticLiftReference, in: model),
              let zDis = nodeElevation(id: dischargeID, reference: spec.staticLiftReference, in: model) else {
            return nil
        }

        let isSI = model.options.flowUnits.isSI
        let lenToM = isSI ? 1.0 : 0.3048
        let staticLiftM = (zDis - zWet) * lenToM
        let eq = model.options.forceMainEquation

        let minVelResolved = spec.resolvedMinVelocity(standard: standard)
        let maxVelResolved = spec.resolvedMaxVelocity(standard: standard)
        let minPumpsResolved = spec.resolvedMinInstalledPumps(standard: standard)
        let standbyResolved = spec.resolvedStandbyPumpsRequired(standard: standard)

        let op = findOperatingPoint(
            staticLiftMeters: staticLiftM,
            lengthMeters: fmLen,
            diameterMeters: fmDiam,
            roughness: fmRough,
            minorLossK: minorK,
            equation: eq,
            curve: curve,
            dutyPumpCount: dutyCount
        )

        let flowStatus: SWMMLiftStationFlowStatus
        let velMS: Double?
        let velStatus: SWMMLiftStationVelocityStatus?
        let rangeStatus: SWMMLiftStationCurveRangeStatus

        if let op {
            flowStatus = op.flowLPS + 1e-6 >= qDesign ? .atOrAboveDesign : .belowDesign
            let area = Double.pi * fmDiam * fmDiam / 4.0
            let v = (op.flowLPS / 1000.0) / area
            velMS = v
            if let minV = minVelResolved?.value, v < minV - 1e-6 {
                velStatus = .belowMinimum
            } else if let maxV = maxVelResolved?.value, v > maxV + 1e-6 {
                velStatus = .aboveMaximum
            } else if minVelResolved == nil || maxVelResolved == nil {
                velStatus = .limitsIncomplete
            } else {
                velStatus = .withinLimits
            }
            let qPerPump = op.flowLPS / Double(dutyCount)
            if curve.minAllowedFlowLPS == nil && curve.maxAllowedFlowLPS == nil {
                rangeStatus = .notDefined
            } else if let lo = curve.minAllowedFlowLPS, qPerPump < lo - 1e-6 {
                rangeStatus = .belowAllowedMin
            } else if let hi = curve.maxAllowedFlowLPS, qPerPump > hi + 1e-6 {
                rangeStatus = .aboveAllowedMax
            } else {
                rangeStatus = .withinAllowedRange
            }
        } else {
            flowStatus = .noIntersection
            velMS = nil
            velStatus = nil
            rangeStatus = (curve.minAllowedFlowLPS == nil && curve.maxAllowedFlowLPS == nil) ? .notDefined : .belowAllowedMin
        }

        // Wet-well cycle time & max starts/hr (worst-case inflow Q_in = Q_p / 2 -> T_min = 4*V / Q_p)
        var minCycleMin: Double? = nil
        var designCycleMin: Double? = nil
        var maxStartsComputed: Double? = nil
        var startsExceeded = false
        if let activeVol = spec.resolvedActiveVolume?.volumeM3, activeVol > 0 {
            let qpM3s = (op?.flowLPS ?? qDesign) / 1000.0
            if qpM3s > 1e-9 {
                let tMinSec = (4.0 * activeVol) / qpM3s
                minCycleMin = tMinSec / 60.0
                let startsHr = 3600.0 / tMinSec
                maxStartsComputed = startsHr
                if let limit = spec.maxStartsPerHour, startsHr > limit + 1e-6 {
                    startsExceeded = true
                }
                let qdM3s = qDesign / 1000.0
                if qdM3s > 1e-9 && qpM3s > qdM3s + 1e-9 {
                    let tDesSec = (activeVol / qdM3s) + (activeVol / (qpM3s - qdM3s))
                    designCycleMin = tDesSec / 60.0
                }
            }
        }

        let submergenceOK: Bool = {
            guard let stop = spec.stopDepthMeters, let minSub = spec.minimumSubmergenceMeters else { return true }
            return stop + 1e-6 >= minSub
        }()

        let redundancyOK: Bool = {
            guard let minInstalled = minPumpsResolved?.value,
                  let standby = standbyResolved?.value else { return false }
            return totalPumps >= max(minInstalled, dutyCount + standby)
        }()

        return SWMMLiftStationHydraulicResult(
            forceMainEquation: eq.rawValue,
            staticLiftMeters: (staticLiftM * 1000.0).rounded() / 1000.0,
            staticLiftReference: spec.staticLiftReference,
            designFlowLPS: qDesign,
            operatingFlowLPS: op.map { ($0.flowLPS * 1000.0).rounded() / 1000.0 },
            operatingHeadMeters: op.map { ($0.headMeters * 1000.0).rounded() / 1000.0 },
            frictionHeadAtOperatingPointM: op.map { ($0.frictionHead * 1000.0).rounded() / 1000.0 },
            minorLossHeadAtOperatingPointM: op.map { ($0.minorLossHead * 1000.0).rounded() / 1000.0 },
            flowStatus: flowStatus,
            forceMainVelocityMS: velMS.map { ($0 * 1000.0).rounded() / 1000.0 },
            standardMinVelocityMS: minVelResolved?.value,
            standardMaxVelocityMS: maxVelResolved?.value,
            minVelocitySource: minVelResolved?.note ?? "no source",
            maxVelocitySource: maxVelResolved?.note ?? "no source",
            velocityStatus: velStatus,
            pumpCurveRangeStatus: rangeStatus,
            minCycleTimeMinutes: minCycleMin.map { ($0 * 100.0).rounded() / 100.0 },
            designCycleTimeMinutes: designCycleMin.map { ($0 * 100.0).rounded() / 100.0 },
            maxStartsPerHourComputed: maxStartsComputed.map { ($0 * 100.0).rounded() / 100.0 },
            maxStartsPerHourLimit: spec.maxStartsPerHour,
            startsPerHourExceeded: startsExceeded,
            submergenceOK: submergenceOK,
            redundancyOK: redundancyOK
        )
    }

    // MARK: T4 SWMM Model Generation (Confirmed Only)

    public static func apply(
        spec: SWMMLiftStationSpec,
        to inputModel: SWMMModel,
        standard: DesignStandard = .awwa,
        confirmed: Bool
    ) -> SWMMLiftStationApplyResult {
        let missing = validateInputs(spec: spec, in: inputModel, standard: standard)
        if !confirmed {
            let basinProxy = SWMMRawTerrainBasin(
                nodeID: spec.wetWellNodeID,
                groundRaw: nodeElevation(id: spec.wetWellNodeID, reference: .designGround, in: inputModel) ?? 0,
                lowestNeighborID: spec.dischargeNodeID ?? "",
                lowestNeighborGroundRaw: spec.dischargeNodeID.flatMap { nodeElevation(id: $0, reference: .designGround, in: inputModel) } ?? 0,
                depthBelowLowestNeighbor: 0
            )
            let card = decisionOptions(forBasin: basinProxy, in: inputModel, standard: standard, stationSpec: spec)
            return .requiresConfirmation(decisionCard: card)
        }
        if !missing.isEmpty {
            return .blocked(missingInputs: missing)
        }

        var model = inputModel
        model.options.routingModel = .dynwave

        let dischargeID = spec.dischargeNodeID!
        let fmLen = spec.forceMainLengthMeters!
        let fmDiam = spec.forceMainDiameterMeters!
        let fmRough = spec.forceMainRoughness!
        let startD = spec.startDepthMeters!
        let stopD = spec.stopDepthMeters!
        let planArea = spec.resolvedPlanAreaM2!.areaM2
        let curve = spec.pumpCurve!
        let dutyCount = spec.dutyPumpCount!

        let isSI = model.options.flowUnits.isSI
        let lenScale = isSI ? 1.0 : 3.280839895 // m -> ft
        let areaScale = isSI ? 1.0 : 10.7639104 // m² -> ft²
        let flowFromLPS: Double = {
            switch model.options.flowUnits {
            case .lps: return 1.0
            case .cms: return 0.001
            case .mld: return 0.0864
            case .cfs: return 0.0353147
            case .gpm: return 15.8503
            case .mgd: return 0.0228245
            }
        }()

        // 1. Convert wetWellNodeID junction to a SWMMStorage node (or update existing SWMMStorage)
        var wetX = 0.0, wetY = 0.0, wetInvert = 0.0, wetMaxD = max(startD * lenScale + 1.0 * lenScale, 3.0 * lenScale)
        var wetGroundRaw: Double? = nil, wetGroundDesign: Double? = nil
        var wetBaseInflow = 0.0
        var wetInflowTS = ""

        if let jIdx = model.junctions.firstIndex(where: { $0.id == spec.wetWellNodeID }) {
            let j = model.junctions.remove(at: jIdx)
            wetX = j.x; wetY = j.y
            wetInvert = j.invertElev
            wetMaxD = max(j.maxDepth, (startD + 0.5) * lenScale)
            wetGroundRaw = j.groundRaw
            wetGroundDesign = j.groundDesign
            wetBaseInflow = j.baseInflow
            wetInflowTS = j.inflowTimeSeries
        } else if let sIdx = model.storages.firstIndex(where: { $0.id == spec.wetWellNodeID }) {
            let s = model.storages.remove(at: sIdx)
            wetX = s.x; wetY = s.y
            wetInvert = s.invertElev
            wetMaxD = max(s.maxDepth, (startD + 0.5) * lenScale)
            wetGroundRaw = s.groundRaw
            wetGroundDesign = s.groundDesign
            wetBaseInflow = s.baseInflow
            wetInflowTS = s.inflowTimeSeries
        }

        let storageID = spec.wetWellNodeID
        let storageNode = SWMMStorage(
            id: storageID,
            x: wetX,
            y: wetY,
            invertElev: wetInvert,
            maxDepth: wetMaxD,
            initDepth: stopD * lenScale,
            coeffA: (planArea * areaScale * 1000.0).rounded() / 1000.0,
            expB: 0.0,
            constC: 0.0,
            groundRaw: wetGroundRaw,
            groundDesign: wetGroundDesign,
            baseInflow: wetBaseInflow,
            inflowTimeSeries: wetInflowTS
        )
        model.storages.append(storageNode)

        // Remove any existing direct gravity conduit between wetWellNodeID and dischargeNodeID
        model.conduits.removeAll {
            ($0.fromNode == storageID && $0.toNode == dischargeID) ||
            ($0.fromNode == dischargeID && $0.toNode == storageID)
        }

        // 2. Pressurized discharge chamber / force-main inlet junction (surcharged, never floods)
        let disCoord = model.nodeCoordinate(dischargeID) ?? Point2D(x: wetX + fmLen, y: wetY)
        let manX = wetX + 0.05 * (disCoord.x - wetX)
        let manY = wetY + 0.05 * (disCoord.y - wetY)
        let maxCurveHeadM = curve.points.map(\.headMeters).max() ?? 0.0
        let dischargeInv = nodeElevation(id: dischargeID, reference: .invert, in: model) ?? wetInvert
        let surchargeAllowance = max(maxCurveHeadM * lenScale + 5.0 * lenScale, abs(dischargeInv - wetInvert) + 10.0 * lenScale)

        let manifoldID = uniqueID("FM-IN-\(spec.stationID)", used: Set(model.allNodeIDs))
        let manifoldNode = SWMMJunction(
            id: manifoldID,
            x: (manX * 100.0).rounded() / 100.0,
            y: (manY * 100.0).rounded() / 100.0,
            invertElev: wetInvert,
            maxDepth: wetMaxD,
            initDepth: 0.0,
            surchargeDepth: (surchargeAllowance * 100.0).rounded() / 100.0,
            pondedArea: 0.0,
            baseInflow: 0.0,
            groundRaw: wetGroundRaw,
            groundDesign: wetGroundDesign
        )
        model.junctions.append(manifoldNode)

        // 3. SWMM [CURVES] entry (for PUMP3: X = Head strictly ascending, Y = Flow)
        let curveID = uniqueID("CRV-\(spec.stationID)", used: Set(model.curves.map(\.id)))
        let swmmCurvePoints = curve.toSWMMCurvePoints(
            dutyPumpCount: dutyCount,
            lenScale: lenScale,
            flowFromLPS: flowFromLPS
        )
        model.curves.append(SWMMCurve(id: curveID, type: curve.curveType, points: swmmCurvePoints))

        // 4. SWMM [PUMPS] link from wet-well storage to pressurized manifold
        let pumpID = uniqueID("PMP-\(spec.stationID)", used: Set(model.allLinkIDs))
        model.pumps.append(SWMMPump(
            id: pumpID,
            fromNode: storageID,
            toNode: manifoldID,
            curveName: curveID,
            initialStatus: "ON",
            startupDepth: (startD * lenScale * 1000.0).rounded() / 1000.0,
            shutoffDepth: (stopD * lenScale * 1000.0).rounded() / 1000.0
        ))

        // 5. SWMM FORCE_MAIN conduit from pressurized manifold to discharge node
        let fmID = uniqueID("FM-\(spec.stationID)", used: Set(model.allLinkIDs))
        let swmmRoughGeom2: Double = {
            if model.options.forceMainEquation == .dw && !isSI {
                return fmRough / 25.4
            }
            return fmRough
        }()
        model.conduits.append(SWMMConduit(
            id: fmID,
            fromNode: manifoldID,
            toNode: dischargeID,
            length: (fmLen * lenScale * 100.0).rounded() / 100.0,
            roughness: 0.012,
            inOffset: 0.0,
            outOffset: 0.0,
            shape: .forceMain,
            geom1: (fmDiam * lenScale * 10000.0).rounded() / 10000.0,
            geom2: (swmmRoughGeom2 * 1000.0).rounded() / 1000.0,
            geom3: 0.0,
            geom4: 0.0,
            barrels: 1
        ))

        let hyd = evaluateHydraulics(spec: spec, in: model, standard: standard)
        let audit = buildInputAudit(spec: spec, hydraulicResult: hyd, standard: standard, equation: model.options.forceMainEquation)

        let record = SWMMLiftStationRecord(
            spec: spec,
            standardName: standard.rawValue,
            storageNodeID: storageID,
            manifoldNodeID: manifoldID,
            pumpLinkID: pumpID,
            forceMainConduitID: fmID,
            curveID: curveID,
            inputAudit: audit,
            hydraulicResult: hyd,
            missingInputs: [],
            createdTimestamp: ElevationTimestamp.nowISO8601()
        )
        model.liftStations.removeAll { $0.id == record.id }
        model.liftStations.append(record)

        return .applied(model: model, record: record)
    }

    // MARK: T5 Review & Compliance Evaluation

    public static func reviewStation(
        record: SWMMLiftStationRecord,
        in model: SWMMModel,
        standard: DesignStandard
    ) -> (issues: [NetworkReviewIssue], compliance: SWMMLiftStationComplianceEntry) {
        let missing = validateInputs(spec: record.spec, in: model, standard: standard)
        let hyd = evaluateHydraulics(spec: record.spec, in: model, standard: standard) ?? record.hydraulicResult
        let audit = buildInputAudit(spec: record.spec, hydraulicResult: hyd, standard: standard, equation: model.options.forceMainEquation)
        var issues: [NetworkReviewIssue] = []
        var findingStrings: [String] = []
        let stID = record.spec.stationID
        let nodeIDs = [record.storageNodeID, record.manifoldNodeID].filter { !$0.isEmpty }
        let linkIDs = [record.pumpLinkID, record.forceMainConduitID].filter { !$0.isEmpty }

        if !missing.isEmpty {
            let qSummary = missing.map { "\($0.field): \($0.question)" }.joined(separator: " | ")
            let msg = "Missing \(missing.count) lift-station input(s): \(qSummary)"
            findingStrings.append(msg)
            issues.append(NetworkReviewIssue(
                severity: .error,
                category: .attribute,
                title: "Lift station \(stID) missing inputs (\(missing.count))",
                detail: msg,
                nodeIDs: nodeIDs,
                linkIDs: linkIDs
            ))
        }

        if let h = hyd {
            if h.startsPerHourExceeded, let actual = h.maxStartsPerHourComputed, let limit = h.maxStartsPerHourLimit {
                let cycStr = h.minCycleTimeMinutes.map { String(format: "%.2f min", $0) } ?? "n/a"
                let msg = String(format: "Wet-well cycle time too short (%@): %.2f starts/hr exceeds engineer limit %.2f starts/hr.", cycStr, actual, limit)
                findingStrings.append(msg)
                issues.append(NetworkReviewIssue(
                    severity: .warning,
                    category: .attribute,
                    title: "Lift station \(stID) wet-well cycle time / starts per hour exceeded",
                    detail: msg,
                    nodeIDs: [record.storageNodeID]
                ))
            }

            if !h.submergenceOK, let stop = record.spec.stopDepthMeters, let minSub = record.spec.minimumSubmergenceMeters {
                let msg = String(format: "Pump stop depth (%.2f m) is below minimum submergence (%.2f m).", stop, minSub)
                findingStrings.append(msg)
                issues.append(NetworkReviewIssue(
                    severity: .warning,
                    category: .attribute,
                    title: "Lift station \(stID) minimum submergence violated",
                    detail: msg,
                    nodeIDs: [record.storageNodeID]
                ))
            }

            if let vStatus = h.velocityStatus, let v = h.forceMainVelocityMS,
               vStatus == .belowMinimum || vStatus == .aboveMaximum {
                let loStr = h.standardMinVelocityMS.map { String(format: "%.2f", $0) } ?? "?"
                let hiStr = h.standardMaxVelocityMS.map { String(format: "%.2f", $0) } ?? "?"
                let msg = String(format: "Force-main velocity %.2f m/s is outside limits (%@–%@ m/s).", v, loStr, hiStr)
                findingStrings.append(msg)
                issues.append(NetworkReviewIssue(
                    severity: .warning,
                    category: .attribute,
                    title: "Lift station \(stID) force-main velocity out of range",
                    detail: msg,
                    linkIDs: [record.forceMainConduitID]
                ))
            }

            if h.flowStatus == .noIntersection {
                let msg = String(format: "Pump curve does not intersect system curve (static lift %.2f m); pump cannot deliver flow.", h.staticLiftMeters)
                findingStrings.append(msg)
                issues.append(NetworkReviewIssue(
                    severity: .error,
                    category: .attribute,
                    title: "Lift station \(stID) operating point outside design range (no intersection)",
                    detail: msg,
                    linkIDs: [record.pumpLinkID]
                ))
            } else if h.flowStatus == .belowDesign, let opQ = h.operatingFlowLPS {
                let msg = String(format: "Operating point flow (%.2f L/s) is below design flow (%.2f L/s).", opQ, h.designFlowLPS)
                findingStrings.append(msg)
                issues.append(NetworkReviewIssue(
                    severity: .warning,
                    category: .attribute,
                    title: "Lift station \(stID) operating point below design flow",
                    detail: msg,
                    linkIDs: [record.pumpLinkID]
                ))
            }

            if h.pumpCurveRangeStatus == .belowAllowedMin || h.pumpCurveRangeStatus == .aboveAllowedMax, let opQ = h.operatingFlowLPS {
                let msg = String(format: "Pump operating point (%.2f L/s total) falls outside the pump curve's allowed operating range.", opQ)
                findingStrings.append(msg)
                issues.append(NetworkReviewIssue(
                    severity: .warning,
                    category: .attribute,
                    title: "Lift station \(stID) operating point outside pump curve range",
                    detail: msg,
                    linkIDs: [record.pumpLinkID]
                ))
            }

            if !h.redundancyOK {
                let msg = "Installed pumps (\(record.spec.numberOfPumps ?? 0), duty \(record.spec.dutyPumpCount ?? 0)) do not satisfy redundancy requirements (\(standard.liftStationRules.redundancyRuleDescription))."
                findingStrings.append(msg)
                issues.append(NetworkReviewIssue(
                    severity: .warning,
                    category: .attribute,
                    title: "Lift station \(stID) redundancy rule violated",
                    detail: msg,
                    linkIDs: [record.pumpLinkID]
                ))
            }
        }

        let entry = SWMMLiftStationComplianceEntry(
            stationID: stID,
            roleTag: "lift station",
            storageNodeID: record.storageNodeID,
            manifoldNodeID: record.manifoldNodeID,
            pumpLinkID: record.pumpLinkID,
            forceMainConduitID: record.forceMainConduitID,
            curveID: record.curveID,
            inputs: audit,
            hydraulicResult: hyd,
            findings: findingStrings,
            missingInputs: missing
        )
        return (issues, entry)
    }

    // MARK: Helpers

    public static func buildInputAudit(
        spec: SWMMLiftStationSpec,
        hydraulicResult: SWMMLiftStationHydraulicResult?,
        standard: DesignStandard,
        equation: SWMMForceMainEquation
    ) -> [SWMMLiftStationAuditEntry] {
        var list: [SWMMLiftStationAuditEntry] = []

        if let q = spec.resolvedDesignFlow {
            let note = q.origin == .derived
                ? String(format: "Derived from averageFlow (%.2f L/s) x peakingFactor (%.2f)", spec.averageFlowLPS ?? 0, spec.peakingFactor ?? 0)
                : ""
            list.append(SWMMLiftStationAuditEntry(parameter: "designFlow", value: String(format: "%.3f", q.flowLPS), unit: "L/s", origin: q.origin, note: note))
        }
        if let d = spec.dischargeNodeID {
            list.append(SWMMLiftStationAuditEntry(parameter: "dischargePoint", value: d, unit: "nodeID", origin: .engineer))
        }
        if let l = spec.forceMainLengthMeters {
            list.append(SWMMLiftStationAuditEntry(parameter: "forceMainLength", value: String(format: "%.2f", l), unit: "m", origin: .engineer))
        }
        if let d = spec.forceMainDiameterMeters {
            list.append(SWMMLiftStationAuditEntry(parameter: "forceMainDiameter", value: String(format: "%.4f", d), unit: "m", origin: .engineer))
        }
        if let m = spec.forceMainMaterial {
            list.append(SWMMLiftStationAuditEntry(parameter: "forceMainMaterial", value: m, unit: "", origin: .engineer))
        }
        if let r = spec.forceMainRoughness {
            list.append(SWMMLiftStationAuditEntry(parameter: "forceMainRoughness", value: String(format: "%.3f", r), unit: equation == .hw ? "H-W C" : "mm (D-W)", origin: .engineer))
        }
        if let k = spec.minorLossK {
            list.append(SWMMLiftStationAuditEntry(parameter: "minorLossK", value: String(format: "%.3f", k), unit: "-", origin: .engineer))
        }
        if let minV = spec.resolvedMinVelocity(standard: standard) {
            list.append(SWMMLiftStationAuditEntry(
                parameter: "minForceMainVelocity",
                value: String(format: "%.2f", minV.value),
                unit: "m/s",
                origin: minV.origin,
                note: minV.note
            ))
        }
        if let maxV = spec.resolvedMaxVelocity(standard: standard) {
            list.append(SWMMLiftStationAuditEntry(
                parameter: "maxForceMainVelocity",
                value: String(format: "%.2f", maxV.value),
                unit: "m/s",
                origin: maxV.origin,
                note: maxV.note
            ))
        }
        if let n = spec.numberOfPumps {
            list.append(SWMMLiftStationAuditEntry(parameter: "numberOfPumps", value: "\(n)", unit: "pumps", origin: .engineer))
        }
        if let d = spec.dutyPumpCount {
            list.append(SWMMLiftStationAuditEntry(parameter: "dutyPumpCount", value: "\(d)", unit: "pumps", origin: .engineer))
        }
        if let minP = spec.resolvedMinInstalledPumps(standard: standard) {
            list.append(SWMMLiftStationAuditEntry(
                parameter: "minInstalledPumpsRule",
                value: "\(minP.value)",
                unit: "pumps",
                origin: minP.origin,
                note: minP.note
            ))
        }
        if let sb = spec.resolvedStandbyPumpsRequired(standard: standard) {
            list.append(SWMMLiftStationAuditEntry(
                parameter: "standbyPumpsRule",
                value: "\(sb.value)",
                unit: "pumps",
                origin: sb.origin,
                note: sb.note
            ))
        }
        if let vol = spec.resolvedActiveVolume {
            list.append(SWMMLiftStationAuditEntry(parameter: "wetWellActiveVolume", value: String(format: "%.3f", vol.volumeM3), unit: "m³", origin: vol.origin))
        }
        if let start = spec.startDepthMeters {
            list.append(SWMMLiftStationAuditEntry(parameter: "startDepth", value: String(format: "%.3f", start), unit: "m", origin: .engineer))
        }
        if let stop = spec.stopDepthMeters {
            list.append(SWMMLiftStationAuditEntry(parameter: "stopDepth", value: String(format: "%.3f", stop), unit: "m", origin: .engineer))
        }
        if let sub = spec.minimumSubmergenceMeters {
            list.append(SWMMLiftStationAuditEntry(parameter: "minimumSubmergence", value: String(format: "%.3f", sub), unit: "m", origin: .engineer))
        }
        if let ms = spec.maxStartsPerHour {
            list.append(SWMMLiftStationAuditEntry(parameter: "maxStartsPerHour", value: String(format: "%.2f", ms), unit: "starts/hr", origin: .engineer))
        }
        if let c = spec.pumpCurve {
            let ptStr = c.points.map { String(format: "(%.2f, %.2f)", $0.flowLPS, $0.headMeters) }.joined(separator: ", ")
            list.append(SWMMLiftStationAuditEntry(parameter: "pumpCurve", value: "\(c.curveType.rawValue): \(ptStr)", unit: "(L/s, m)", origin: .engineer))
        }
        if let h = hydraulicResult {
            list.append(SWMMLiftStationAuditEntry(parameter: "staticLift", value: String(format: "%.3f", h.staticLiftMeters), unit: "m", origin: .derived, note: "reference=\(h.staticLiftReference.rawValue)"))
            if let opQ = h.operatingFlowLPS, let opH = h.operatingHeadMeters {
                list.append(SWMMLiftStationAuditEntry(parameter: "operatingPoint", value: String(format: "Q=%.3f L/s, H=%.3f m", opQ, opH), unit: "", origin: .derived))
            }
            if let v = h.forceMainVelocityMS {
                list.append(SWMMLiftStationAuditEntry(parameter: "forceMainVelocity", value: String(format: "%.3f", v), unit: "m/s", origin: .derived))
            }
            if let cyc = h.minCycleTimeMinutes, let sph = h.maxStartsPerHourComputed {
                list.append(SWMMLiftStationAuditEntry(parameter: "wetWellCycleCheck", value: String(format: "Tmin=%.2f min, maxStarts=%.2f /hr", cyc, sph), unit: "", origin: .derived))
            }
        }
        return list
    }

    private static func nodeElevation(id: String, reference: SWMMStaticLiftReference, in model: SWMMModel) -> Double? {
        if let j = model.junctions.first(where: { $0.id == id }) {
            return reference == .invert ? j.invertElev : j.effectiveGroundDesign
        }
        if let s = model.storages.first(where: { $0.id == id }) {
            return reference == .invert ? s.invertElev : s.effectiveGroundDesign
        }
        if let o = model.outfalls.first(where: { $0.id == id }) {
            return reference == .invert ? o.invertElev : o.effectiveGroundDesign
        }
        return nil
    }

    private static func uniqueID(_ base: String, used: Set<String>) -> String {
        if !used.contains(base) { return base }
        var n = 2
        while used.contains("\(base)-\(n)") { n += 1 }
        return "\(base)-\(n)"
    }
}

// MARK: - Chunked Comment Persistence for Lift Station Records

public enum SWMMLiftStationCommentCodec {
    public static let prefix = ";;@UYU_LIFT_STATIONS "

    public static func encodeLines(_ records: [SWMMLiftStationRecord]) -> [String] {
        guard !records.isEmpty else { return [] }
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys]
        guard let data = try? encoder.encode(records) else { return [] }
        let b64 = data.base64EncodedString()
        let chunkSize = 140
        var out: [String] = []
        var idx = b64.startIndex
        while idx < b64.endIndex {
            let end = b64.index(idx, offsetBy: chunkSize, limitedBy: b64.endIndex) ?? b64.endIndex
            out.append(prefix + String(b64[idx..<end]))
            idx = end
        }
        return out
    }

    public static func extractPayload(from trimmedLine: String) -> String? {
        guard trimmedLine.hasPrefix(prefix) else { return nil }
        return String(trimmedLine.dropFirst(prefix.count)).trimmingCharacters(in: .whitespaces)
    }

    public static func decode(fromBase64 b64: String) -> [SWMMLiftStationRecord] {
        guard !b64.isEmpty, let data = Data(base64Encoded: b64) else { return [] }
        return (try? JSONDecoder().decode([SWMMLiftStationRecord].self, from: data)) ?? []
    }
}
