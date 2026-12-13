import Foundation

public struct AIExportOptions: Sendable {
    public var projectName: String
    public var engineerQuestion: String
    public var designStandard: DesignStandard
    public var includeStatusReport: Bool
    public var includeDiagnostics: Bool
    public var includeElementsCSV: Bool

    public init(
        projectName: String = "Network",
        engineerQuestion: String = "",
        designStandard: DesignStandard = .ilbank,
        includeStatusReport: Bool = true,
        includeDiagnostics: Bool = true,
        includeElementsCSV: Bool = true
    ) {
        self.projectName = projectName
        self.engineerQuestion = engineerQuestion
        self.designStandard = designStandard
        self.includeStatusReport = includeStatusReport
        self.includeDiagnostics = includeDiagnostics
        self.includeElementsCSV = includeElementsCSV
    }
}

public enum AIExportError: Error, LocalizedError, Sendable {
    case designLogConsistencyMismatch(String)

    public var errorDescription: String? {
        switch self {
        case .designLogConsistencyMismatch(let detail):
            return "AI Export consistency check failed: \(detail)"
        }
    }
}

public struct AIExportBundle: Sendable {
    public let zipData: Data
    public let promptMarkdown: String
    public let includedFiles: [(name: String, sizeBytes: Int)]
}

/// Packages a complete hydraulic network (.inp), simulation results, diagnostics, element CSV,
/// design criteria, BOQ, and tailored LLM editing instructions into a single portable .zip archive.
public struct AIExportPackager: Sendable {
    public init() {}

    public func packageEPANET(
        model: NetworkModel,
        results: SimulationResults?,
        period: Int = 0,
        options: AIExportOptions,
        designResult: EPANETAutoDesignResult? = nil
    ) throws -> AIExportBundle {
        let safeBase = Self.sanitizeFilename(options.projectName.isEmpty ? "WaterNetwork" : options.projectName)
        let inpName = "\(safeBase).inp"
        let inpText = INPWriter().serialize(model)
        let reviewer = NetworkReviewer()
        let review = reviewer.review(model: model, results: results, standard: options.designStandard)
        let compliance = reviewer.reviewEPANETCompliance(
            model: model,
            results: results,
            standard: options.designStandard,
            designResult: designResult
        )
        let cost = PipeUnitCostCatalog().estimateEPANETCost(model: model)
        let criteria = options.designStandard.criteria
        let exportTimestamp = ISO8601DateFormatter().string(from: Date())

        var entries: [(name: String, data: Data)] = []

        let prompt = buildEPANETPrompt(
            inpName: inpName,
            model: model,
            results: results,
            review: review,
            compliance: compliance,
            cost: cost,
            criteria: criteria,
            options: options
        )
        entries.append(("00_AI_INSTRUCTIONS.md", Data(prompt.utf8)))
        entries.append((inpName, Data(inpText.utf8)))

        if options.includeDiagnostics {
            let diag = formatEPANETDiagnosticsMarkdown(review: review, compliance: compliance)
            entries.append(("01_NETWORK_DIAGNOSTICS.md", Data(diag.utf8)))
        }

        if options.includeStatusReport {
            let simDoc = formatEPANETSimulationMarkdown(model: model, results: results, period: period)
            entries.append(("02_SIMULATION_REPORT.md", Data(simDoc.utf8)))
        }

        let csv = formatEPANETElementsCSV(model: model, results: results, period: period)
        if options.includeElementsCSV {
            entries.append(("03_ELEMENTS_AND_RESULTS.csv", Data(csv.utf8)))
        }

        let boq = formatEPANETStandardsAndBOQ(model: model, criteria: criteria, cost: cost, compliance: compliance, timestamp: exportTimestamp)
        entries.append(("04_STANDARDS_AND_BOQ.md", Data(boq.utf8)))

        // E5: Export consistency check — fail if upsizeLog/downsizeLog disagrees with final model, CSV, or BOQ
        if compliance.derivedDataStatus != .stale {
            try validateEPANETDesignLogConsistency(compliance: compliance, model: model, results: results, csv: csv, boq: boq)
        }

        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
        if let complianceJSON = try? encoder.encode(compliance) {
            entries.append(("05_COMPLIANCE_SUMMARY.json", complianceJSON))
        }

        let designLog = formatEPANETDesignLogMarkdown(compliance: compliance, model: model)
        entries.append(("06_DESIGN_LOG.md", Data(designLog.utf8)))

        let zipData = PureSwiftZIPWriter.createArchive(entries: entries)
        let manifest = entries.map { ($0.name, $0.data.count) }
        return AIExportBundle(zipData: zipData, promptMarkdown: prompt, includedFiles: manifest)
    }

    public func packageSWMM(
        model: SWMMModel,
        results: SWMMSimulationResults?,
        period: Int = 0,
        options: AIExportOptions,
        designResult: SWMMAutoDesignResult? = nil
    ) throws -> AIExportBundle {
        let safeBase = Self.sanitizeFilename(options.projectName.isEmpty ? "SewerNetwork" : options.projectName)
        let inpName = "\(safeBase).inp"
        let inpText = SWMMINPCodec().serialize(model)
        let reviewer = NetworkReviewer()
        let review = reviewer.review(swmmModel: model, results: results, standard: options.designStandard)
        let compliance = reviewer.reviewSWMMCompliance(
            model: model,
            results: results,
            standard: options.designStandard,
            period: period,
            designResult: designResult
        )
        let cost = PipeUnitCostCatalog().estimateSWMMCost(model: model)
        let criteria = options.designStandard.criteria
        let exportTimestamp = ISO8601DateFormatter().string(from: Date())

        var entries: [(name: String, data: Data)] = []

        let prompt = buildSWMMPrompt(
            inpName: inpName,
            model: model,
            results: results,
            review: review,
            compliance: compliance,
            cost: cost,
            criteria: criteria,
            options: options
        )
        entries.append(("00_AI_INSTRUCTIONS.md", Data(prompt.utf8)))
        entries.append((inpName, Data(inpText.utf8)))

        if options.includeDiagnostics {
            let diag = formatSWMMDiagnosticsMarkdown(review: review, compliance: compliance)
            entries.append(("01_NETWORK_DIAGNOSTICS.md", Data(diag.utf8)))
        }

        if options.includeStatusReport {
            let simDoc = formatSWMMSimulationMarkdown(model: model, results: results, compliance: compliance, period: period)
            entries.append(("02_SIMULATION_REPORT.md", Data(simDoc.utf8)))
        }

        let csv = formatSWMMElementsCSV(model: model, results: results, period: period)
        if options.includeElementsCSV {
            entries.append(("03_ELEMENTS_AND_RESULTS.csv", Data(csv.utf8)))
        }

        let boq = formatSWMMStandardsAndBOQ(model: model, criteria: criteria, cost: cost, compliance: compliance, timestamp: exportTimestamp)
        entries.append(("04_STANDARDS_AND_BOQ.md", Data(boq.utf8)))

        // T4: Export consistency check — fail the export if upsizeLog/downsizeLog disagrees with final model, CSV, or BOQ.
        if compliance.derivedDataStatus != .stale {
            try validateSWMMDesignLogConsistency(compliance: compliance, model: model, results: results, csv: csv, boq: boq)
        }

        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
        if let complianceJSON = try? encoder.encode(compliance) {
            entries.append(("05_COMPLIANCE_SUMMARY.json", complianceJSON))
        }

        let designLog = formatSWMMDesignLogMarkdown(compliance: compliance, model: model)
        entries.append(("06_DESIGN_LOG.md", Data(designLog.utf8)))

        let zipData = PureSwiftZIPWriter.createArchive(entries: entries)
        let manifest = entries.map { ($0.name, $0.data.count) }
        return AIExportBundle(zipData: zipData, promptMarkdown: prompt, includedFiles: manifest)
    }

    // MARK: - Prompt Builders

    private func buildEPANETPrompt(
        inpName: String,
        model: NetworkModel,
        results: SimulationResults?,
        review: NetworkReviewReport,
        compliance: EPANETComplianceReport,
        cost: NetworkCostEstimate,
        criteria: HydraulicDesignCriteria,
        options: AIExportOptions
    ) -> String {
        let q = options.engineerQuestion.trimmingCharacters(in: .whitespacesAndNewlines)
        let userGoal = q.isEmpty
            ? "Review this pressurized water distribution network across all EPS periods, diagnose any negative/low/high pressures, excessive velocities/headlosses, Error 220 valve topology issues, or booster/PRV zoning problems, and produce a fixed, ready-to-import `\(inpName)` file."
            : q

        let simStatus: String = {
            guard let r = results else { return "Not run yet" }
            if !r.succeeded { return "FAILED — \(r.errorMessage ?? "see 02_SIMULATION_REPORT.md")" }
            return "Succeeded (\(r.periodCount) periods, \(compliance.epanetReportWarnings.count) warning(s))"
        }()
        let pRangeDesc: String = {
            guard let lo = compliance.minObservedPressure, let hi = compliance.maxObservedPressure else { return "n/a" }
            return String(format: "%.1f–%.1f %@", lo, hi, compliance.pressureUnit)
        }()

        return """
        # Role
        Pressurized water distribution design reviewer for EPANET 2.3 networks generated by uyuflow.
        Objective order: (1) hydraulic validity & zero negative pressures, (2) compliance with the active standard across all EPS periods,
        (3) pressure zoning, tank turnover & water age, (4) cost.

        ## Engineer's Request
        \(userGoal)

        ## Project Snapshot
        - **Engine**: OWA-EPANET 2.3 (Pressurized Water Distribution)
        - **Network File**: `\(inpName)` (`\(model.hydraulics.flowUnits.rawValue)` | `\(model.hydraulics.headlossFormula.rawValue)` | `\(model.hydraulics.demandModel.rawValue)`)
        - **Derived Data Status**: \(Self.derivedStatusHeader(status: compliance.derivedDataStatus, timestamp: compliance.derivedDataTimestamp))
        - **Elevation Metadata**: \(Self.formatElevationSummaryLine(source: compliance.elevationSource, resM: compliance.elevationResolutionMeters, vref: compliance.elevationVerticalReference, isSurface: compliance.elevationIsSurfaceModel, belowRes: compliance.belowElevationResolutionWarning, medianM: compliance.medianNodeSpacingMeters, originCounts: compliance.elevationOriginCounts, failures: compliance.fetchFailures))
        - **Elements**: \(model.junctions.count) junctions, \(model.reservoirs.count) reservoirs, \(model.tanks.count) tanks, \(model.pipes.count) pipes, \(model.pumps.count) pumps, \(model.valves.count) valves
        - **Simulation Status**: \(simStatus) | Observed P: \(pRangeDesc) | Vmax: \(String(format: "%.2f", compliance.maxObservedVelocity)) \(compliance.velocityUnit)
        - **Active Standard**: \(criteria.standard.rawValue) (P: \(String(format: "%.1f–%.1f", compliance.minOperatingPressureLimit, compliance.maxStaticPressureLimit)) \(compliance.pressureUnit), V: \(String(format: "%.2f–%.2f", compliance.minVelocityLimit, compliance.maxVelocityLimit)) \(compliance.velocityUnit), Jmax: \(String(format: "%.1f", criteria.maxUnitHeadlossMPerKm)) m/km, Dmin: \(String(format: "%.0f", criteria.minWaterMainMM)) mm)
        - **Pre-Audit Summary**: \(review.errorCount) error(s), \(compliance.negativePressureNodeIDs.count) negative-P, \(compliance.lowPressureNodeIDs.count) low-P, \(compliance.highPressureNodeIDs.count) high-P, \(compliance.highVelocityPipeIDs.count) high-V, \(compliance.highHeadlossPipeIDs.count) high-J, \(compliance.error220ValveIDs.count) Error-220 valve(s), Est. $\(Int(cost.totalCostUSD))

        ## Inputs Included in This Bundle
        1. `\(inpName)` — Full EPANET 2.3 input file (exact project state).
        2. `01_NETWORK_DIAGNOSTICS.md` — Pre-simulation topology, Error 220 & EPS hydraulic compliance checks.
        3. `02_SIMULATION_REPORT.md` — Computed pressure/velocity summary and full EPANET status report.
        4. `03_ELEMENTS_AND_RESULTS.csv` — Complete node & link table with geometry, snapshot results, and EPS min/max peaks.
        5. `04_STANDARDS_AND_BOQ.md` — Municipal standard limits and recomputed diameter/appurtenance Bill of Quantities.
        6. `05_COMPLIANCE_SUMMARY.json` — Machine-readable EPANET compliance metrics and violation element IDs.
        7. `06_DESIGN_LOG.md` — Pipe upsize/downsize log, auto-placed PRVs/boosters/tanks, and residual pressure violations.

        ## Rules When Editing `\(inpName)`
        1. Return a **complete, valid EPANET 2.2/2.3 `.inp` file** (not a partial snippet) so the engineer can open it directly in `uyuflow`.
        2. Preserve all `[COORDINATES]` and `[VERTICES]` so the network stays georeferenced on Apple Maps.
        3. Never invent missing demands, fire-flow requirements, C-factors, or pump curves — list missing engineering inputs as explicit questions.
        4. Never introduce duplicate node/link IDs, self-loops (`Node1 == Node2`), dangling references, or Error 220 valve connections (valves directly attached to reservoirs, tanks, pumps, or other valves).
        5. Respect unit conventions: in US Customary units (`GPM`/`CFS`/`MGD`), elevations and heads are in `ft` while pressures and PRV settings are in `psi` (`1 psi = 2.307 ft`).
        6. Mark any metric not re-simulated in EPANET as `unverified`, and include a Findings table + Changelog above the `.inp` file.
        """
    }

    private func buildSWMMPrompt(
        inpName: String,
        model: SWMMModel,
        results: SWMMSimulationResults?,
        review: NetworkReviewReport,
        compliance: SWMMComplianceReport,
        cost: NetworkCostEstimate,
        criteria: HydraulicDesignCriteria,
        options: AIExportOptions
    ) -> String {
        let q = options.engineerQuestion.trimmingCharacters(in: .whitespacesAndNewlines)
        let engineerSection = q.isEmpty ? "" : "\n# Engineer's Request\n\(q)\n"

        let simStatus: String = {
            guard let r = results else { return "Not run yet" }
            if !r.succeeded { return "FAILED — \(r.errorMessage ?? "see 02_SIMULATION_REPORT.md")" }
            return String(format: "Succeeded (%d periods, mass routing error %.3f%%, %d SWMM report warning(s))", r.periodCount, r.flowRoutingErrorPct, compliance.swmmReportWarnings.count)
        }()

        return """
        # Role
        Gravity sewer design reviewer for SWMM 5.2.4 networks generated by uyuflow.
        Objective order: (1) hydraulic validity, (2) compliance with the active standard,
        (3) buildability (depth, cover, uphill reaches), (4) cost.
        \(engineerSection)
        # Project Snapshot
        - Network File: `\(inpName)` (`\(model.options.flowUnits.rawValue)`, `\(model.options.routingModel.rawValue)`)
        - Derived Data Status: \(Self.derivedStatusHeader(status: compliance.derivedDataStatus, timestamp: compliance.derivedDataTimestamp))
        - Elements: \(model.junctions.count) manholes, \(model.outfalls.count) outfalls, \(model.storages.count) storages, \(model.conduits.count) conduits, \(model.subcatchments.count) subcatchments
        - Elevation Metadata: \(Self.formatElevationSummaryLine(source: compliance.elevationSource, resM: compliance.elevationResolutionMeters, vref: compliance.elevationVerticalReference, isSurface: compliance.elevationIsSurfaceModel, belowRes: compliance.belowElevationResolutionWarning, medianM: compliance.medianNodeSpacingMeters, originCounts: compliance.elevationOriginCounts, failures: compliance.fetchFailures))
        - Simulation: \(simStatus)
        - Active Standard: \(criteria.standard.rawValue) (Dmin \(Int(criteria.minSewerMainMM)) mm, max d/D \(String(format: "%.2f", criteria.maxSewerFullness)), V \(String(format: "%.2f–%.2f", criteria.minSewerVelocityMS, criteria.maxSewerVelocityMS)) m/s, cover ≥ \(String(format: "%.2f", criteria.minCoverDepthM)) m, depth cap ≤ \(String(format: "%.1f", criteria.maxManholeDepthM)) m)
        - Pre-Audit Summary: \(review.errorCount) topology error(s), \(compliance.uphillByDesignGroundConduitIDs.count) uphill-by-design-ground conduit(s), \(compliance.infeasibleReaches.count) infeasible reach(es), \(compliance.deepManholeIDs.count) manhole(s) > \(Int(criteria.maxManholeDepthM)) m (max \(String(format: "%.2f", compliance.maxManholeDepthMeters)) m), \(compliance.terrainJumpConduitIDs.count) terrain-jump suspect(s), Est. $\(Int(cost.totalCostUSD))

        # Inputs
        `\(inpName)`, `03_ELEMENTS_AND_RESULTS.csv`, `04_STANDARDS_AND_BOQ.md`,
        `01_NETWORK_DIAGNOSTICS.md`, `05_COMPLIANCE_SUMMARY.json`, `06_DESIGN_LOG.md`.
        The raw SWMM report (`02_SIMULATION_REPORT.md`) is consulted only for
        continuity, flooding summary, outfall loading, and WARNING/ERROR lines.

        # Required analysis before any edit
        - Recompute ground level per node (`GroundRaw`, `GroundDesign`, and `RimElev = InvertElev + MaxDepth`) and list every conduit whose downstream ground is higher than upstream by more than 0.5 m.
        - List every violation of the active standard with element IDs: velocity (with the flow it was computed at), d/D, cover, diameter (undersized and oversized-for-flow), slope, manhole depth above cap, reverse flow, and infeasible reaches.
        - Separate terrain-data suspects (raw ground jump above 3 m between adjacent nodes, or whole-metre ground resolution, or conduit lengths below DEM resolution) from true design problems.
        - Cross-check diagnostics against SWMM WARNING/ERROR lines and report mismatches.

        # Allowed edits
        Invert elevations, conduit diameters, in/out offsets, roughness by material,
        real drop manholes at existing nodes (dummy DM chains replaced), flow direction
        changes only where the geometry allows it. Coordinates, vertices and polygons
        remain untouched. IDs stay unique, with no self-loops and a single link into the outfall.
        Routing stays DYNWAVE.

        # Not allowed
        Numeric values are never invented. Missing inputs (peaking factor, unit costs,
        roughness by material, DEM source, load allocation) are listed as explicit
        questions at the end. When terrain data looks wrong, the AI flags it and stops
        short of "fixing" it by adjusting inverts.

        # Scope limits
        - Adverse or flat slopes on a large share of conduits point to a flow-direction or
          terrain problem. Invert edits alone are not accepted as the fix.
        - Pipes are not buried beyond the engineer-supplied depth cap to force gravity flow.
          When the cap is hit, the AI reports the reach and proposes a drop, reroute or
          lift station.
        - Never upsize adverse, flat, or infeasible reaches; never use low dry-weather velocity to drive upsizing or deeper burial.
        - MaxDepth is recomputed as rim minus invert for every edited node. Stale values
          are reported as a finding.
        - Cost and BOQ are marked "not recomputed" unless re-derived from the edited model.
        - Elevation resolution is checked on ground levels: if all raw ground levels are whole metres or conduit lengths are below DEM resolution, the AI states slope design is below data resolution.
        - Missing inputs (depth cap, peaking factor, unit costs, DEM source) are listed as
          explicit questions, with no assumed values.

        # Output
        1. Findings table: issue, count, element IDs, severity.
        2. Changelog table: element, parameter, old value, new value, reason.
        3. Before/after metrics: violations per type, max depth, total excavation
           depth proxy, conduit length per diameter.
        4. Complete valid .inp.
        5. Open questions and anything not verifiable without re-running SWMM
           (marked as "unverified").
        """
    }

    // MARK: - Section Formatters

    private func formatReviewMarkdown(_ review: NetworkReviewReport, title: String) -> String {
        var out = "# \(title)\n\n"
        out += "- Errors: \(review.errorCount)\n"
        out += "- Warnings: \(review.warningCount)\n"
        out += "- Info: \(review.infoCount)\n\n"
        if review.issues.isEmpty {
            out += "No issues detected.\n"
            return out
        }
        for issue in review.issues {
            out += "- **[\(issue.severity.rawValue.uppercased())]** (\(issue.category.rawValue)) \(issue.title)\n"
            out += "  - \(issue.detail)\n"
        }
        return out
    }

    private func formatEPANETSimulationMarkdown(model: NetworkModel, results: SimulationResults?, period: Int) -> String {
        guard let res = results else {
            return "# EPANET Simulation Report\n\nSimulation has not been run yet.\n"
        }
        var out = "# EPANET 2.3 Simulation Report\n\n"
        out += "- **Succeeded**: \(res.succeeded)\n"
        out += "- **Periods**: \(res.periodCount) (current period: \(res.formattedTime(at: period)))\n"
        if let err = res.errorMessage { out += "- **Error**: \(err)\n" }
        if !res.warnings.isEmpty {
            out += "\n## Warnings\n"
            for w in res.warnings { out += "- \(w)\n" }
        }
        if res.succeeded {
            let pRange = res.nodeRange(parameter: .pressure, period: period, model: model)
            let vRange = res.linkRange(parameter: .velocity, period: period, model: model)
            out += "\n## Hydraulic Snapshot (Period \(res.formattedTime(at: period)))\n"
            out += String(format: "- Pressure Range: %.2f to %.2f\n", pRange.min, pRange.max)
            out += String(format: "- Velocity Range: %.2f to %.2f\n", vRange.min, vRange.max)
        }
        out += "\n## Raw EPANET Status Report\n```\n\(res.statusReport)\n```\n"
        return out
    }

    private func formatSWMMDiagnosticsMarkdown(review: NetworkReviewReport, compliance: SWMMComplianceReport) -> String {
        var out = formatReviewMarkdown(review, title: "SWMM 5.2.4 Network Diagnostics")
        out += "\n## Standard Compliance & Terrain QA (\(compliance.standard))\n\n"
        out += String(format: "- **Total Length**: %.1f m across %d conduits and %d manholes\n", compliance.totalLengthMeters, compliance.conduitCount, compliance.manholeCount)
        out += String(format: "- **Max Manhole Depth**: %.2f m\n", compliance.maxManholeDepthMeters)
        out += "- **Whole-Meter Elevation Resolution**: \(compliance.isWholeMeterElevationResolution ? "YES (slope design below DEM resolution)" : "No (sub-meter precision)")\n"
        out += String(format: "- **Uphill Conduits by Design Ground (downstream > upstream + 0.5 m)**: %d (%.1f m) %@\n", compliance.uphillByDesignGroundConduitIDs.count, compliance.uphillLengthMeters, Self.formatIDList(compliance.uphillByDesignGroundConduitIDs))
        out += String(format: "- **Flow Climbing Against Raw Ground (downstream GroundRaw > upstream + 0.5 m)**: %d (%.1f m across %d path(s)) %@\n", compliance.rawGroundClimbingConduitIDs.count, compliance.rawGroundClimbingLengthMeters, compliance.rawGroundClimbPaths.count, Self.formatIDList(compliance.rawGroundClimbingConduitIDs))
        out += "- **Raw Terrain Basin Nodes**: \(compliance.rawTerrainBasins.count) \(Self.formatIDList(compliance.rawTerrainBasins.map(\.nodeID)))\n"
        out += "- **Ground-Fit Deviations Requiring Review**: \(compliance.groundFitReviewRequiredCount) \(Self.formatIDList(compliance.groundFitReviewRequiredNodeIDs))\n"
        out += "- **Pipe Invert Above Raw Terrain**: \(compliance.pipeAboveRawTerrainCount) \(Self.formatIDList(compliance.pipeAboveRawTerrainNodeIDs))\n"
        out += "- **Terrain-Data Suspects (|ground jump| > 3.0 m)**: \(compliance.terrainJumpConduitIDs.count) \(Self.formatIDList(compliance.terrainJumpConduitIDs))\n"
        out += "- **Manholes > Depth Cap**: \(compliance.deepManholeIDs.count) \(Self.formatIDList(compliance.deepManholeIDs))\n"
        out += "- **Shallow Cover Manholes**: \(compliance.shallowCoverManholeIDs.count) \(Self.formatIDList(compliance.shallowCoverManholeIDs))\n"
        out += "- **Shallow Pipe Crown Cover Conduits**: \(compliance.shallowPipeCoverConduitIDs.count) \(Self.formatIDList(compliance.shallowPipeCoverConduitIDs))\n"
        out += "- **Low Velocity Conduits**: \(compliance.lowVelocityConduitIDs.count) \(Self.formatIDList(compliance.lowVelocityConduitIDs))\n"
        out += "- **High Velocity Conduits**: \(compliance.highVelocityConduitIDs.count) \(Self.formatIDList(compliance.highVelocityConduitIDs))\n"
        out += "- **High Fullness (d/D) Conduits**: \(compliance.highFullnessConduitIDs.count) \(Self.formatIDList(compliance.highFullnessConduitIDs))\n"
        out += "- **Undersized Diameter Conduits**: \(compliance.undersizedDiameterConduitIDs.count) \(Self.formatIDList(compliance.undersizedDiameterConduitIDs))\n"
        out += "- **Adverse Slope Conduits**: \(compliance.adverseSlopeConduitIDs.count) \(Self.formatIDList(compliance.adverseSlopeConduitIDs))\n"
        out += "- **Flat Slope Conduits**: \(compliance.flatSlopeConduitIDs.count) \(Self.formatIDList(compliance.flatSlopeConduitIDs))\n"
        out += "- **Steep Slope Conduits**: \(compliance.steepSlopeConduitIDs.count) \(Self.formatIDList(compliance.steepSlopeConduitIDs))\n"
        out += "- **Conduits Exceeding Max Manhole Spacing**: \(compliance.excessSpacingConduitIDs.count) \(Self.formatIDList(compliance.excessSpacingConduitIDs))\n"
        out += "\n## Raw SWMM Report WARNING / ERROR Lines\n"
        if compliance.swmmReportErrors.isEmpty && compliance.swmmReportWarnings.isEmpty {
            out += "None.\n"
        } else {
            for e in compliance.swmmReportErrors { out += "- [ERROR] \(e)\n" }
            for w in compliance.swmmReportWarnings { out += "- [WARNING] \(w)\n" }
        }
        return out
    }

    private static func formatIDList(_ ids: [String]) -> String {
        guard !ids.isEmpty else { return "" }
        let shown = ids.prefix(25).joined(separator: ", ")
        return ids.count > 25 ? "[\(shown), ... +\(ids.count - 25) more]" : "[\(shown)]"
    }

    private func formatSWMMSimulationMarkdown(model: SWMMModel, results: SWMMSimulationResults?, compliance: SWMMComplianceReport, period: Int) -> String {
        guard let res = results else {
            return "# SWMM Simulation Report\n\nSimulation has not been run yet.\n"
        }
        var out = "# SWMM 5.2.4 Simulation Report (Options, Continuity, Flooding, Outfall & Warnings)\n\n"
        out += "- **Succeeded**: \(res.succeeded)\n"
        out += "- **Periods**: \(res.periodCount) (snapshot period: \(res.formattedTime(at: period)))\n"
        out += String(format: "- **Flow Routing Mass Balance Error**: %.3f%%\n", res.flowRoutingErrorPct)
        if let fPct = compliance.floodVolumeShareOfInflow {
            out += String(format: "- **Flooding Loss Share of Inflow**: %.1f%%\n", fPct)
        }
        if let oPct = compliance.outfallShareOfInflow {
            out += String(format: "- **Outfall Discharge Share of Inflow**: %.1f%%\n", oPct)
        }
        out += "- **SWMM Report Errors**: \(compliance.swmmReportErrors.count) | **SWMM Report Warnings**: \(compliance.swmmReportWarnings.count)\n"
        if let err = res.errorMessage { out += "- **Error**: \(err)\n" }

        out += "\n## SWMM Report WARNING / ERROR Lines\n"
        if compliance.swmmReportErrors.isEmpty && compliance.swmmReportWarnings.isEmpty {
            out += "None.\n"
        } else {
            for e in compliance.swmmReportErrors { out += "- \(e)\n" }
            for w in compliance.swmmReportWarnings { out += "- \(w)\n" }
        }
        let compactExcerpt = Self.extractCompactSWMMReportExcerpt(res.statusReport)
        if !compactExcerpt.isEmpty {
            out += "\n## SWMM Report Summary Sections (Per-Period Tables Omitted)\n```\n\(compactExcerpt)\n```\n"
        }
        return out
    }

    /// Part B3: Retain strictly Analysis Options, Continuity, Highest Continuity Errors, Node Flooding Summary,
    /// Outfall Loading Summary, and WARNING/ERROR lines (omitting all per-period & per-element time-step tables).
    private static func extractCompactSWMMReportExcerpt(_ raw: String) -> String {
        let allowedSectionMarkers = [
            "Analysis Options",
            "Runoff Quantity Continuity",
            "Flow Routing Continuity",
            "Highest Continuity Errors",
            "Node Flooding Summary",
            "Outfall Loading Summary"
        ]
        let lines = raw.components(separatedBy: .newlines)
        var kept: [String] = []
        var inAllowedSection = false
        for line in lines {
            let t = line.trimmingCharacters(in: .whitespaces)
            if t.hasPrefix("WARNING ") || t.contains("WARNING 0") || t.contains("WARNING 1") || t.hasPrefix("ERROR ") {
                kept.append(line)
                continue
            }
            if t.hasPrefix("<<< Node ") || t.hasPrefix("<<< Link ") || t.hasPrefix("<<< Subcatchment ") {
                inAllowedSection = false
                continue
            }
            if t.hasPrefix("***") || t.hasPrefix("---") {
                // Keep dividers inside allowed sections
                if inAllowedSection { kept.append(line) }
                continue
            }
            if let _ = allowedSectionMarkers.first(where: { t.contains($0) }) {
                inAllowedSection = true
                kept.append("")
                kept.append(line)
                continue
            }
            if t.hasPrefix("Node Depth Summary") || t.hasPrefix("Node Inflow Summary") || t.hasPrefix("Node Surcharge Summary")
                || t.hasPrefix("Link Flow Summary") || t.hasPrefix("Conduit Surcharge Summary")
                || t.hasPrefix("Subcatchment Runoff Summary") || t.hasPrefix("Time-Step Critical")
                || t.hasPrefix("Highest Flow Instability") || t.hasPrefix("Routing Time Step Summary") {
                inAllowedSection = false
                continue
            }
            if inAllowedSection {
                kept.append(line)
            }
        }
        return kept.joined(separator: "\n").trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private func formatEPANETDiagnosticsMarkdown(review: NetworkReviewReport, compliance: EPANETComplianceReport) -> String {
        var out = formatReviewMarkdown(review, title: "EPANET 2.3 Network Diagnostics")
        out += "\n## Pressurized Water Compliance & EPS Audit (\(compliance.standard))\n\n"
        out += String(format: "- **Total Pipe Length**: %.1f m across %d pipes, %d junctions, %d pumps, %d valves, %d tanks, %d reservoirs\n", compliance.totalLengthMeters, compliance.pipeCount, compliance.junctionCount, compliance.pumpCount, compliance.valveCount, compliance.tankCount, compliance.reservoirCount)
        if let lo = compliance.minObservedPressure, let hi = compliance.maxObservedPressure {
            out += String(format: "- **EPS Pressure Range**: %.2f to %.2f %@ (Limits: %.1f – %.1f %@)\n", lo, hi, compliance.pressureUnit, compliance.minOperatingPressureLimit, compliance.maxStaticPressureLimit, compliance.pressureUnit)
        }
        out += String(format: "- **Peak Velocity**: %.2f %@ (Limit: %.2f %@) | **Peak Unit Headloss**: %.2f m/km\n", compliance.maxObservedVelocity, compliance.velocityUnit, compliance.maxVelocityLimit, compliance.velocityUnit, compliance.maxObservedUnitHeadloss)
        out += "- **Negative Pressure Nodes (< 0)**: \(compliance.negativePressureNodeIDs.count) \(Self.formatIDList(compliance.negativePressureNodeIDs))\n"
        out += "- **Low Pressure Nodes**: \(compliance.lowPressureNodeIDs.count) \(Self.formatIDList(compliance.lowPressureNodeIDs))\n"
        out += "- **High Pressure Nodes**: \(compliance.highPressureNodeIDs.count) \(Self.formatIDList(compliance.highPressureNodeIDs))\n"
        out += "- **High Velocity Pipes**: \(compliance.highVelocityPipeIDs.count) \(Self.formatIDList(compliance.highVelocityPipeIDs))\n"
        out += "- **High Unit Headloss Pipes**: \(compliance.highHeadlossPipeIDs.count) \(Self.formatIDList(compliance.highHeadlossPipeIDs))\n"
        out += "- **Undersized Water Mains**: \(compliance.undersizedMainPipeIDs.count) \(Self.formatIDList(compliance.undersizedMainPipeIDs))\n"
        out += "- **Low-Velocity / Stagnant Mains**: \(compliance.lowVelocityPipeIDs.count) \(Self.formatIDList(compliance.lowVelocityPipeIDs))\n"
        out += "- **EPANET Error 220 Valves (Connected to Reservoir/Tank)**: \(compliance.error220ValveIDs.count) \(Self.formatIDList(compliance.error220ValveIDs))\n"
        out += "\n## Raw EPANET Status Report Warnings / Errors\n"
        if compliance.epanetReportErrors.isEmpty && compliance.epanetReportWarnings.isEmpty {
            out += "None.\n"
        } else {
            for e in compliance.epanetReportErrors { out += "- [ERROR] \(e)\n" }
            for w in compliance.epanetReportWarnings { out += "- [WARNING] \(w)\n" }
        }
        return out
    }

    private func formatEPANETElementsCSV(model: NetworkModel, results: SimulationResults?, period: Int) -> String {
        var lines = ["Kind,ID,FromNode,ToNode,ElevationOrHead,BaseDemand,Length,Diameter,Roughness,StatusOrSetting,SimHead,SimPressure,MinPressure,MaxPressure,SimFlow,PeakFlow,SimVelocity,PeakVelocity,SimUnitHeadloss,PeakUnitHeadloss"]
        let pCount = max(1, results?.periodCount ?? 0)

        func nodePressurePeaks(_ id: String) -> (minP: Double?, maxP: Double?) {
            guard let res = results, res.succeeded, res.periodCount > 0 else { return (nil, nil) }
            var lo = Double.infinity, hi = -Double.infinity
            for p in 0..<pCount {
                if let v = res.nodeValue(id: id, parameter: .pressure, period: p, model: model), v.isFinite {
                    lo = min(lo, v); hi = max(hi, v)
                }
            }
            return (lo.isFinite ? lo : nil, hi.isFinite ? hi : nil)
        }

        func linkPeaks(_ id: String) -> (peakQ: Double?, peakV: Double?, peakHL: Double?) {
            guard let res = results, res.succeeded, res.periodCount > 0 else { return (nil, nil, nil) }
            var hiQ = 0.0, hiV = 0.0, hiHL = 0.0
            for p in 0..<pCount {
                if let q = res.linkValue(id: id, parameter: .flow, period: p, model: model), q.isFinite { hiQ = max(hiQ, abs(q)) }
                if let v = res.linkValue(id: id, parameter: .velocity, period: p, model: model), v.isFinite { hiV = max(hiV, abs(v)) }
                if let hl = res.linkValue(id: id, parameter: .unitHeadloss, period: p, model: model), hl.isFinite { hiHL = max(hiHL, abs(hl)) }
            }
            return (hiQ, hiV, hiHL)
        }

        for j in model.junctions {
            let h = results?.nodeValue(id: j.id, parameter: .head, period: period, model: model)
            let p = results?.nodeValue(id: j.id, parameter: .pressure, period: period, model: model)
            let pk = nodePressurePeaks(j.id)
            lines.append("Junction,\(j.id),,,\(fmt(j.elevation)),\(fmt(j.baseDemand)),,,,,\(fmtOpt(h)),\(fmtOpt(p)),\(fmtOpt(pk.minP)),\(fmtOpt(pk.maxP)),,,,,,")
        }
        for r in model.reservoirs {
            let h = results?.nodeValue(id: r.id, parameter: .head, period: period, model: model)
            lines.append("Reservoir,\(r.id),,,\(fmt(r.totalHead)),,,,,,\(fmtOpt(h)),,,,,,,,,")
        }
        for t in model.tanks {
            let h = results?.nodeValue(id: t.id, parameter: .head, period: period, model: model)
            let p = results?.nodeValue(id: t.id, parameter: .pressure, period: period, model: model)
            let pk = nodePressurePeaks(t.id)
            lines.append("Tank,\(t.id),,,\(fmt(t.elevation)),,,,\(fmt(t.diameter)),,\(fmtOpt(h)),\(fmtOpt(p)),\(fmtOpt(pk.minP)),\(fmtOpt(pk.maxP)),,,,,,")
        }
        for p in model.pipes {
            let q = results?.linkValue(id: p.id, parameter: .flow, period: period, model: model)
            let v = results?.linkValue(id: p.id, parameter: .velocity, period: period, model: model)
            let hl = results?.linkValue(id: p.id, parameter: .unitHeadloss, period: period, model: model)
            let pk = linkPeaks(p.id)
            lines.append("Pipe,\(p.id),\(p.startNode),\(p.endNode),,,\(fmt(p.length)),\(fmt(p.diameter)),\(fmt(p.roughness)),\(p.initialStatus.rawValue),,,,,\(fmtOpt(q)),\(fmtOpt(pk.peakQ)),\(fmtOpt(v)),\(fmtOpt(pk.peakV)),\(fmtOpt(hl)),\(fmtOpt(pk.peakHL))")
        }
        for pm in model.pumps {
            let q = results?.linkValue(id: pm.id, parameter: .flow, period: period, model: model)
            let pk = linkPeaks(pm.id)
            lines.append("Pump,\(pm.id),\(pm.startNode),\(pm.endNode),,,,,,\(pm.pumpCurve),,,,,\(fmtOpt(q)),\(fmtOpt(pk.peakQ)),,,,")
        }
        for v in model.valves {
            let q = results?.linkValue(id: v.id, parameter: .flow, period: period, model: model)
            let pk = linkPeaks(v.id)
            lines.append("Valve-\(v.valveType.rawValue),\(v.id),\(v.startNode),\(v.endNode),,,,\(fmt(v.diameter)),,\(v.setting),,,,,\(fmtOpt(q)),\(fmtOpt(pk.peakQ)),,,,")
        }
        return lines.joined(separator: "\n")
    }

    private func formatSWMMElementsCSV(model: SWMMModel, results: SWMMSimulationResults?, period: Int) -> String {
        var lines = ["Kind,ID,FromNode,ToNode,GroundRaw,GroundDesign,RimElev,ElevSource,InvertElev,MaxDepth,BaseInflow,Length,Diameter,Roughness,InOffset,OutOffset,SlopePct,SimDepth,PeakDepth,SimHead,SimFlooding,PeakFlooding,FloodVolume,SimFlow,SimVelocity,PeakVelocity,MinVelocity,SimFullness,PeakFullness,ReverseFlowFlag,ElementRole"]
        var invMap: [String: Double] = [:]
        for j in model.junctions { invMap[j.id] = j.invertElev }
        for o in model.outfalls { invMap[o.id] = o.invertElev }
        for s in model.storages { invMap[s.id] = s.invertElev }

        var liftStationElementIDs = Set<String>()
        for ls in model.liftStations {
            liftStationElementIDs.insert(ls.storageNodeID)
            liftStationElementIDs.insert(ls.manifoldNodeID)
            liftStationElementIDs.insert(ls.pumpLinkID)
            liftStationElementIDs.insert(ls.forceMainConduitID)
        }
        func roleTag(_ id: String) -> String {
            liftStationElementIDs.contains(id) ? "lift station" : ""
        }

        let elevSrc = model.elevationSource.replacingOccurrences(of: ",", with: " ")
        let pCount = max(1, results?.periodCount ?? 0)
        let stepSec = Double(max(1, results?.reportStepSeconds ?? 900))
        let flowToM3s: Double = {
            switch model.options.flowUnits {
            case .lps: return 0.001
            case .cms: return 1.0
            case .mld: return 1.0 / 86.4
            case .cfs: return 0.0283168
            case .gpm: return 0.0000630902
            case .mgd: return 0.0438126
            }
        }()

        func nodePeaks(id: String) -> (peakD: Double?, peakF: Double?, floodVolM3: Double?) {
            guard let res = results, res.succeeded, res.periodCount > 0 else { return (nil, nil, nil) }
            var maxD = 0.0, maxF = 0.0, vol = 0.0
            for p in 0..<pCount {
                if let d = res.nodeValue(id: id, parameter: .depth, period: p) { maxD = max(maxD, d) }
                if let f = res.nodeValue(id: id, parameter: .flooding, period: p) {
                    maxF = max(maxF, f)
                    vol += max(0.0, f) * flowToM3s * stepSec
                }
            }
            return (maxD, maxF, vol)
        }

        for j in model.junctions {
            let d = results?.nodeValue(id: j.id, parameter: .depth, period: period)
            let h = results?.nodeValue(id: j.id, parameter: .head, period: period)
            let f = results?.nodeValue(id: j.id, parameter: .flooding, period: period)
            let pk = nodePeaks(id: j.id)
            lines.append("Manhole,\(j.id),,,\(fmt(j.effectiveGroundRaw)),\(fmt(j.effectiveGroundDesign)),\(fmt(j.rimElev)),\(elevSrc),\(fmt(j.invertElev)),\(fmt(j.maxDepth)),\(fmt(j.baseInflow)),,,,,,,\(fmtOpt(d)),\(fmtOpt(pk.peakD)),\(fmtOpt(h)),\(fmtOpt(f)),\(fmtOpt(pk.peakF)),\(fmtOpt(pk.floodVolM3)),,,,,,,\(roleTag(j.id))")
        }
        for o in model.outfalls {
            let d = results?.nodeValue(id: o.id, parameter: .depth, period: period)
            let h = results?.nodeValue(id: o.id, parameter: .head, period: period)
            let pk = nodePeaks(id: o.id)
            lines.append("Outfall,\(o.id),,,\(fmt(o.effectiveGroundRaw)),\(fmt(o.effectiveGroundDesign)),\(fmt(o.effectiveGroundDesign)),\(elevSrc),\(fmt(o.invertElev)),,,,,,,,,\(fmtOpt(d)),\(fmtOpt(pk.peakD)),\(fmtOpt(h)),\(fmtOpt(pk.peakF)),\(fmtOpt(pk.peakF)),\(fmtOpt(pk.floodVolM3)),,,,,,,\(roleTag(o.id))")
        }
        for s in model.storages {
            let d = results?.nodeValue(id: s.id, parameter: .depth, period: period)
            let h = results?.nodeValue(id: s.id, parameter: .head, period: period)
            let pk = nodePeaks(id: s.id)
            lines.append("Storage,\(s.id),,,\(fmt(s.effectiveGroundRaw)),\(fmt(s.effectiveGroundDesign)),\(fmt(s.rimElev)),\(elevSrc),\(fmt(s.invertElev)),\(fmt(s.maxDepth)),\(fmt(s.baseInflow)),,,,,,,\(fmtOpt(d)),\(fmtOpt(pk.peakD)),\(fmtOpt(h)),,\(fmtOpt(pk.peakF)),\(fmtOpt(pk.floodVolM3)),,,,,,,\(roleTag(s.id))")
        }
        for c in model.conduits {
            let z1 = (invMap[c.fromNode] ?? 0) + c.inOffset
            let z2 = (invMap[c.toNode] ?? 0) + c.outOffset
            let slopePct = c.length > 0 ? ((z1 - z2) / c.length) * 100.0 : 0
            let q = results?.linkValue(id: c.id, parameter: .flow, period: period)
            let v = results?.linkValue(id: c.id, parameter: .velocity, period: period)
            let cap = results?.linkValue(id: c.id, parameter: .capacity, period: period)
            var peakV: Double? = nil, minV: Double? = nil, peakCap: Double? = nil
            var revFlag = ""
            if let res = results, res.succeeded, res.periodCount > 0 {
                var hiV = 0.0, loV = Double.infinity, hiC = 0.0, rev = false
                for p in 0..<pCount {
                    if let vp = res.linkValue(id: c.id, parameter: .velocity, period: p) {
                        let av = abs(vp)
                        hiV = max(hiV, av)
                        loV = min(loV, av)
                    }
                    if let cp = res.linkValue(id: c.id, parameter: .capacity, period: p) { hiC = max(hiC, cp) }
                    if let qp = res.linkValue(id: c.id, parameter: .flow, period: p), qp < -1e-4 { rev = true }
                }
                peakV = hiV
                minV = loV.isFinite ? loV : 0.0
                peakCap = hiC
                revFlag = rev ? "YES" : "NO"
            }
            lines.append("Conduit,\(c.id),\(c.fromNode),\(c.toNode),,,,,,,,\(fmt(c.length)),\(fmt(c.geom1)),\(fmt(c.roughness)),\(fmt(c.inOffset)),\(fmt(c.outOffset)),\(fmt(slopePct)),,,,,,,\(fmtOpt(q)),\(fmtOpt(v)),\(fmtOpt(peakV)),\(fmtOpt(minV)),\(fmtOpt(cap)),\(fmtOpt(peakCap)),\(revFlag),\(roleTag(c.id))")
        }
        for pmp in model.pumps {
            let q = results?.linkValue(id: pmp.id, parameter: .flow, period: period)
            lines.append("Pump,\(pmp.id),\(pmp.fromNode),\(pmp.toNode),,,,,,,,,,,,,,,,,,,,\(fmtOpt(q)),,,,,,,\(roleTag(pmp.id))")
        }
        for sc in model.subcatchments {
            lines.append("Subcatchment,\(sc.id),,\(sc.outlet),,,,,,,,\(fmt(sc.area)),\(fmt(sc.impervPct)),\(fmt(sc.width)),,,\(fmt(sc.slopePct)),,,,,,,,,,,,,,")
        }
        return lines.joined(separator: "\n")
    }

    private func formatEPANETStandardsAndBOQ(model: NetworkModel, criteria: HydraulicDesignCriteria, cost: NetworkCostEstimate, compliance: EPANETComplianceReport, timestamp: String) -> String {
        let isSI = model.hydraulics.flowUnits.isSI
        let diamUnit = isSI ? "mm" : "in"
        let lenUnit = isSI ? "m" : "ft"
        var byDiam: [Int: Double] = [:]
        for p in model.pipes {
            let key = Int(p.diameter.rounded())
            byDiam[key, default: 0] += p.length
        }
        var out = "# Design Standard & Bill of Quantities\n\n"
        let statusHeader = compliance.derivedDataStatus == .stale
            ? "stale (since `\(compliance.derivedDataTimestamp.isEmpty ? timestamp : compliance.derivedDataTimestamp)`) — DO NOT treat derived BOQ/cost as current until hydraulic design is re-run"
            : "Recomputed from exported model at `\(compliance.derivedDataTimestamp.isEmpty ? timestamp : compliance.derivedDataTimestamp)`"
        out += "- **Derived Data / BOQ Status**: \(statusHeader)\n"
        out += "- **Elevation Metadata**: \(Self.formatElevationSummaryLine(source: compliance.elevationSource, resM: compliance.elevationResolutionMeters, vref: compliance.elevationVerticalReference, isSurface: compliance.elevationIsSurfaceModel, belowRes: compliance.belowElevationResolutionWarning, medianM: compliance.medianNodeSpacingMeters, originCounts: compliance.elevationOriginCounts, failures: compliance.fetchFailures))\n"
        out += "- **Standard**: \(criteria.standard.rawValue)\n"
        out += String(format: "- **Operating Pressure**: %.1f – %.1f m\n", criteria.minOperatingPressureM, criteria.maxStaticPressureM)
        out += String(format: "- **Velocity**: %.2f – %.2f m/s | **Max Unit Headloss**: %.1f m/km\n\n", criteria.minWaterVelocityMS, criteria.maxWaterVelocityMS, criteria.maxUnitHeadlossMPerKm)
        out += "## Pipe Quantities\n| Diameter (\(diamUnit)) | Total Length (\(lenUnit)) |\n|---|---|\n"
        for d in byDiam.keys.sorted() {
            out += String(format: "| Ø%d | %.1f |\n", d, byDiam[d] ?? 0)
        }
        out += String(format: "\n- **Appurtenances**: %d Valve(s), %d Pump(s), %d Tank(s)\n", model.valves.count, model.pumps.count, model.tanks.count)
        out += String(format: "- **Pipe Cost**: $%.0f\n- **Excavation Cost**: $%.0f\n- **Appurtenances (PRVs/Pumps/Tanks)**: $%.0f\n- **Estimated Total**: $%.0f\n", cost.pipeCostUSD, cost.excavationCostUSD, cost.appurtenanceCostUSD, cost.totalCostUSD)
        return out
    }

    /// E5: Export consistency check comparing EPANET upsizeLog/downsizeLog against the final model, CSV, and BOQ.
    private func validateEPANETDesignLogConsistency(
        compliance: EPANETComplianceReport,
        model: NetworkModel,
        results: SimulationResults?,
        csv: String,
        boq: String
    ) throws {
        let allEntries = compliance.upsizeLog + compliance.downsizeLog
        guard !allEntries.isEmpty else { return }

        let pipeMap = Dictionary(uniqueKeysWithValues: model.pipes.map { ($0.id, $0) })
        var csvDiamByID: [String: Double] = [:]
        for line in csv.components(separatedBy: .newlines).dropFirst() {
            let cols = line.split(separator: ",", omittingEmptySubsequences: false)
            if cols.count > 7, cols[0] == "Pipe", let d = Double(cols[7]) {
                csvDiamByID[String(cols[1])] = d
            }
        }

        for entry in allEntries {
            guard let p = pipeMap[entry.pipeID] else {
                throw AIExportError.designLogConsistencyMismatch("Logged pipe \(entry.pipeID) does not exist in final EPANET model.")
            }
            if abs(p.diameter - entry.newDiameter) > 1e-2 {
                throw AIExportError.designLogConsistencyMismatch(
                    String(format: "Pipe %@ logged diameter %.2f != final model diameter %.2f.", entry.pipeID, entry.newDiameter, p.diameter)
                )
            }
            if let csvD = csvDiamByID[entry.pipeID], abs(csvD - entry.newDiameter) > 1e-2 {
                throw AIExportError.designLogConsistencyMismatch(
                    String(format: "Pipe %@ logged diameter %.2f != CSV diameter %.2f.", entry.pipeID, entry.newDiameter, csvD)
                )
            }
            let dInt = Int(entry.newDiameter.rounded())
            if !boq.contains("Ø\(dInt)") {
                throw AIExportError.designLogConsistencyMismatch("Pipe \(entry.pipeID) logged diameter Ø\(dInt) missing from BOQ.")
            }
            if let sim = results, sim.succeeded, sim.periodCount > 0 {
                var peakQ = 0.0
                for per in 0..<sim.periodCount {
                    if let q = sim.linkValue(id: entry.pipeID, parameter: .flow, period: per, model: model) {
                        peakQ = max(peakQ, abs(q))
                    }
                }
                if abs(peakQ - entry.peakFlow) > max(0.2, peakQ * 0.05) {
                    throw AIExportError.designLogConsistencyMismatch(
                        String(format: "Pipe %@ logged peak flow %.2f != final simulation peak flow %.2f.", entry.pipeID, entry.peakFlow, peakQ)
                    )
                }
            }
        }
    }

    private func formatEPANETDesignLogMarkdown(compliance: EPANETComplianceReport, model: NetworkModel) -> String {
        let isSI = model.hydraulics.flowUnits.isSI
        let diamUnit = isSI ? "mm" : "in"
        let flowUnit = model.hydraulics.flowUnits.rawValue
        let velUnit = compliance.velocityUnit

        var out = "# EPANET Auto-Design Log\n\n"
        out += "- **Derived Data Status**: \(Self.derivedStatusHeader(status: compliance.derivedDataStatus, timestamp: compliance.derivedDataTimestamp))\n"
        out += "- **Elevation Metadata**: \(Self.formatElevationSummaryLine(source: compliance.elevationSource, resM: compliance.elevationResolutionMeters, vref: compliance.elevationVerticalReference, isSurface: compliance.elevationIsSurfaceModel, belowRes: compliance.belowElevationResolutionWarning, medianM: compliance.medianNodeSpacingMeters, originCounts: compliance.elevationOriginCounts, failures: compliance.fetchFailures))\n"
        out += "- **Standard**: \(compliance.standard) (`\(compliance.flowUnits)` / `\(compliance.headlossFormula)`)\n"
        out += "- **Upsized Pipes Logged**: \(compliance.upsizeLog.count) | **Downsized Pipes Logged**: \(compliance.downsizeLog.count)\n"
        out += "- **Appurtenances Added (PRVs/Boosters/Tanks)**: \(compliance.appurtenancesAdded.count)\n"
        out += "- **Residual Pressure Violations**: \(compliance.residualViolations.count)\n\n"

        out += "## 1. Pipe Upsize Log (Final Model)\n"
        if compliance.upsizeLog.isEmpty {
            out += "No pipes were upsized in the final model.\n\n"
        } else {
            out += "| Pipe | Old D (\(diamUnit)) | New D (\(diamUnit)) | Peak Flow (\(flowUnit)) | Peak V (\(velUnit)) | Peak J (m/km) | Rule |\n"
            out += "|---|---|---|---|---|---|---|\n"
            for e in compliance.upsizeLog {
                out += String(format: "| %@ | %.1f | %.1f | %.2f | %.2f | %.2f | %@ |\n", e.pipeID, e.oldDiameter, e.newDiameter, e.peakFlow, e.peakVelocity, e.peakUnitHeadloss, e.rule)
            }
            out += "\n"
        }

        out += "## 2. Pipe Downsize Log (Final Model)\n"
        if compliance.downsizeLog.isEmpty {
            out += "No pipes were downsized in the final model.\n\n"
        } else {
            out += "| Pipe | Old D (\(diamUnit)) | New D (\(diamUnit)) | Peak Flow (\(flowUnit)) | Peak V (\(velUnit)) | Peak J (m/km) | Rule |\n"
            out += "|---|---|---|---|---|---|---|\n"
            for e in compliance.downsizeLog {
                out += String(format: "| %@ | %.1f | %.1f | %.2f | %.2f | %.2f | %@ |\n", e.pipeID, e.oldDiameter, e.newDiameter, e.peakFlow, e.peakVelocity, e.peakUnitHeadloss, e.rule)
            }
            out += "\n"
        }

        out += "## 3. Auto-Placed Appurtenances (PRVs, Booster Pumps, Tanks)\n"
        if compliance.appurtenancesAdded.isEmpty {
            out += "No PRVs, booster pumps, or balancing tanks were added.\n\n"
        } else {
            out += "| Kind | ID | Upstream | Downstream | Setting / Head | Reason |\n"
            out += "|---|---|---|---|---|---|\n"
            for a in compliance.appurtenancesAdded {
                out += "| \(a.kind) | \(a.elementID) | \(a.upstreamNode) | \(a.downstreamNode) | \(a.settingOrHead) | \(a.reason) |\n"
            }
            out += "\n"
        }

        out += "## 4. Residual Pressure Violations\n"
        if compliance.residualViolations.isEmpty {
            out += "None — all junctions remained within operating pressure limits across all EPS periods.\n"
        } else {
            out += "| Node | Issue | Observed | Limit | Engineer Options |\n"
            out += "|---|---|---|---|---|\n"
            for v in compliance.residualViolations {
                out += String(format: "| %@ | %@ | %.2f %@ | %.2f %@ | %@ |\n", v.nodeID, v.violationType, v.observedPressure, v.unit, v.limitPressure, v.unit, v.options.joined(separator: "; "))
            }
        }
        return out
    }

    private func formatSWMMStandardsAndBOQ(model: SWMMModel, criteria: HydraulicDesignCriteria, cost: NetworkCostEstimate, compliance: SWMMComplianceReport, timestamp: String) -> String {
        var byDiam: [Int: Double] = [:]
        let isSI = model.options.flowUnits.isSI
        for c in model.conduits {
            let mm = Int((c.geom1 * (isSI ? 1000.0 : 304.8)).rounded())
            byDiam[mm, default: 0] += c.length
        }
        var out = "# Design Standard & Bill of Quantities\n\n"
        let statusHeader = compliance.derivedDataStatus == .stale
            ? "stale (since `\(compliance.derivedDataTimestamp.isEmpty ? timestamp : compliance.derivedDataTimestamp)`) — DO NOT treat derived inverts, depth, BOQ, or cost as current until Auto-Design is re-run"
            : "Recomputed from exported model at `\(compliance.derivedDataTimestamp.isEmpty ? timestamp : compliance.derivedDataTimestamp)`"
        out += "- **Derived Data / BOQ Status**: \(statusHeader)\n"
        out += "- **Elevation Metadata**: \(Self.formatElevationSummaryLine(source: compliance.elevationSource, resM: compliance.elevationResolutionMeters, vref: compliance.elevationVerticalReference, isSurface: compliance.elevationIsSurfaceModel, belowRes: compliance.belowElevationResolutionWarning, medianM: compliance.medianNodeSpacingMeters, originCounts: compliance.elevationOriginCounts, failures: compliance.fetchFailures))\n"
        out += "- **Standard**: \(criteria.standard.rawValue)\n"
        out += String(format: "- **Max Fullness (d/D)**: %.2f | **Velocity**: %.2f – %.2f m/s | **Min Cover**: %.2f m | **Depth Cap**: %.1f m\n\n", criteria.maxSewerFullness, criteria.minSewerVelocityMS, criteria.maxSewerVelocityMS, criteria.minCoverDepthM, criteria.maxManholeDepthM)
        out += "## Conduit Quantities\n| Diameter (mm) | Total Length |\n|---|---|\n"
        for d in byDiam.keys.sorted() {
            out += String(format: "| Ø%d mm | %.1f |\n", d, byDiam[d] ?? 0)
        }
        out += String(format: "\n- **Conduit Cost**: $%.0f\n- **Excavation Cost**: $%.0f\n- **Drop Manholes**: $%.0f\n- **Estimated Total**: $%.0f\n", cost.pipeCostUSD, cost.excavationCostUSD, cost.appurtenanceCostUSD, cost.totalCostUSD)
        return out
    }

    /// T4: Export consistency check comparing upsizeLog/downsizeLog against the final model, CSV, and BOQ.
    private func validateSWMMDesignLogConsistency(
        compliance: SWMMComplianceReport,
        model: SWMMModel,
        results: SWMMSimulationResults?,
        csv: String,
        boq: String
    ) throws {
        let allEntries = compliance.upsizeLog + compliance.downsizeLog
        guard !allEntries.isEmpty else { return }

        let isSI = model.options.flowUnits.isSI
        let conduitMap = Dictionary(uniqueKeysWithValues: model.conduits.map { ($0.id, $0) })

        // Parse CSV conduit diameters for cross-check
        var csvDiamByID: [String: Double] = [:]
        for line in csv.components(separatedBy: .newlines).dropFirst() {
            let cols = line.split(separator: ",", omittingEmptySubsequences: false)
            if cols.count > 12, cols[0] == "Conduit", let d = Double(cols[12]) {
                csvDiamByID[String(cols[1])] = d
            }
        }

        for entry in allEntries {
            guard let c = conduitMap[entry.conduitID] else {
                throw AIExportError.designLogConsistencyMismatch("Logged conduit \(entry.conduitID) does not exist in final model.")
            }
            if abs(c.geom1 - entry.newDiameter) > 1e-3 {
                throw AIExportError.designLogConsistencyMismatch(
                    String(format: "Conduit %@ logged diameter %.3f != final model diameter %.3f.", entry.conduitID, entry.newDiameter, c.geom1)
                )
            }
            if let csvD = csvDiamByID[entry.conduitID], abs(csvD - entry.newDiameter) > 1e-3 {
                throw AIExportError.designLogConsistencyMismatch(
                    String(format: "Conduit %@ logged diameter %.3f != CSV diameter %.3f.", entry.conduitID, entry.newDiameter, csvD)
                )
            }
            let mm = Int((entry.newDiameter * (isSI ? 1000.0 : 304.8)).rounded())
            if !boq.contains("Ø\(mm) mm") {
                throw AIExportError.designLogConsistencyMismatch("Conduit \(entry.conduitID) logged diameter Ø\(mm) mm missing from BOQ.")
            }
            if let sim = results, sim.succeeded, sim.periodCount > 0 {
                var peakQ = 0.0
                for p in 0..<sim.periodCount {
                    if let q = sim.linkValue(id: entry.conduitID, parameter: .flow, period: p) {
                        peakQ = max(peakQ, abs(q))
                    }
                }
                if abs(peakQ - entry.flow) > max(0.1, peakQ * 0.05) {
                    throw AIExportError.designLogConsistencyMismatch(
                        String(format: "Conduit %@ logged flow %.2f != final simulation peak flow %.2f.", entry.conduitID, entry.flow, peakQ)
                    )
                }
            }
        }
    }

    private func formatSWMMDesignLogMarkdown(compliance: SWMMComplianceReport, model: SWMMModel) -> String {
        let isSI = model.options.flowUnits.isSI
        let lenUnit = isSI ? "m" : "ft"
        let flowUnit = model.options.flowUnits.flowLabel
        let maxSilentDesc: String = compliance.maxSilentGroundFitDeviation.map { String(format: "%.2f %@", $0, lenUnit) } ?? "Not set (all deviations require review)"
        let allMinSlopeSatisfied = compliance.infeasibleReaches.isEmpty && compliance.adverseSlopeConduitIDs.isEmpty && compliance.flatSlopeConduitIDs.isEmpty

        var out = "# SWMM Auto-Design Log\n\n"
        out += "- **Derived Data Status**: \(Self.derivedStatusHeader(status: compliance.derivedDataStatus, timestamp: compliance.derivedDataTimestamp))\n"
        out += "- **Elevation Metadata**: \(Self.formatElevationSummaryLine(source: compliance.elevationSource, resM: compliance.elevationResolutionMeters, vref: compliance.elevationVerticalReference, isSurface: compliance.elevationIsSurfaceModel, belowRes: compliance.belowElevationResolutionWarning, medianM: compliance.medianNodeSpacingMeters, originCounts: compliance.elevationOriginCounts, failures: compliance.fetchFailures))\n"
        out += "- **Upsized Conduits Logged**: \(compliance.upsizeLog.count) | **Downsized Conduits Logged**: \(compliance.downsizeLog.count)\n"
        out += "- **Infeasible Reaches**: \(compliance.infeasibleReaches.count) | **All Reaches Satisfied Minimum Slope**: \(allMinSlopeSatisfied ? "YES" : "NO")\n"
        out += "- **Ground Profile Fit Deviations**: \(compliance.groundFitDeviations.count) (Review Required: \(compliance.groundFitReviewRequiredCount), Pipe Above Raw Terrain: \(compliance.pipeAboveRawTerrainCount), Max Silent Deviation: \(maxSilentDesc))\n"
        out += String(format: "- **Uphill Length**: Design Ground %.1f m (%d conduit(s)) | Raw Ground %.1f m (%d conduit(s), %d path(s)) | Basins: %d\n\n", compliance.uphillLengthMeters, compliance.uphillByDesignGroundConduitIDs.count, compliance.rawGroundClimbingLengthMeters, compliance.rawGroundClimbingConduitIDs.count, compliance.rawGroundClimbPaths.count, compliance.rawTerrainBasins.count)

        out += "## 1. Conduit Upsize Log (Final Model)\n"
        if compliance.upsizeLog.isEmpty {
            out += "No conduits were upsized in the final model.\n\n"
        } else {
            out += "| Conduit | Old D (\(lenUnit)) | New D (\(lenUnit)) | Peak Flow (\(flowUnit)) | Slope (%) | d/D Before | d/D After | Rule |\n"
            out += "|---|---|---|---|---|---|---|---|\n"
            for e in compliance.upsizeLog {
                out += String(format: "| %@ | %.3f | %.3f | %.2f | %.3f | %.2f | %.2f | %@ |\n", e.conduitID, e.oldDiameter, e.newDiameter, e.flow, e.slope * 100.0, e.fullnessBefore, e.fullnessAfter, e.rule)
            }
            out += "\n"
        }

        out += "## 2. Conduit Downsize Log (Final Model)\n"
        if compliance.downsizeLog.isEmpty {
            out += "No conduits were downsized in the final model.\n\n"
        } else {
            out += "| Conduit | Old D (\(lenUnit)) | New D (\(lenUnit)) | Peak Flow (\(flowUnit)) | Slope (%) | d/D Before | d/D After | Rule |\n"
            out += "|---|---|---|---|---|---|---|---|\n"
            for e in compliance.downsizeLog {
                out += String(format: "| %@ | %.3f | %.3f | %.2f | %.3f | %.2f | %.2f | %@ |\n", e.conduitID, e.oldDiameter, e.newDiameter, e.flow, e.slope * 100.0, e.fullnessBefore, e.fullnessAfter, e.rule)
            }
            out += "\n"
        }

        out += "## 3. Infeasible Reaches (Depth Cap Exceeded)\n"
        if compliance.infeasibleReaches.isEmpty {
            if allMinSlopeSatisfied {
                out += "None — all reaches satisfied minimum slope within the manhole depth cap.\n\n"
            } else {
                out += "No depth-cap infeasible reaches logged, but \(compliance.adverseSlopeConduitIDs.count) adverse and \(compliance.flatSlopeConduitIDs.count) flat (< min slope) conduit(s) remain — minimum slope is NOT satisfied across all reaches.\n\n"
            }
        } else {
            let totalLen = compliance.infeasibleReaches.reduce(0.0) { $0 + $1.length }
            out += String(format: "Total affected length: %.1f %@ across %d reach(es).\n\n", totalLen, lenUnit, compliance.infeasibleReaches.count)
            out += "| Conduit | From | To | Length (\(lenUnit)) | Required Depth (\(lenUnit)) | Cap (\(lenUnit)) | Engineer Options |\n"
            out += "|---|---|---|---|---|---|---|\n"
            for r in compliance.infeasibleReaches {
                out += String(format: "| %@ | %@ | %@ | %.1f | %.2f | %.2f | %@ |\n", r.conduitID, r.fromNode, r.toNode, r.length, r.requiredDepth, r.maxDepthCap, r.options.joined(separator: "; "))
            }
            out += "\n"
        }

        out += "## 4. Ground Profile Fit Deviations\n"
        if compliance.groundFitDeviations.isEmpty {
            out += "Raw ground profile was already monotone along all flow paths.\n\n"
        } else {
            out += "| Node | GroundRaw (\(lenUnit)) | GroundDesign (\(lenUnit)) | Delta (\(lenUnit)) | Invert - GroundRaw (\(lenUnit)) | Pipe Above Raw Terrain | Review Required | Terrain-Jump Suspect (>3 m) |\n"
            out += "|---|---|---|---|---|---|---|---|\n"
            for d in compliance.groundFitDeviations {
                out += String(format: "| %@ | %.2f | %.2f | %+.2f | %+.2f | %@ | %@ | %@ |\n", d.nodeID, d.groundRaw, d.groundDesign, d.delta, d.invertMinusGroundRaw, d.pipeAboveRawTerrain ? "YES (pipe above raw terrain)" : "No", d.reviewRequired ? "review required" : "No", d.isTerrainJumpSuspect ? "YES" : "No")
            }
            out += "\n"
        }

        out += "## 5. Raw-Ground Climbing Paths & Local Terrain Basins\n"
        if compliance.rawGroundClimbPaths.isEmpty {
            out += "No conduits climb against raw ground (> 0.5 m).\n\n"
        } else {
            out += "| Path | Start | End | Conduits | Climbing Length (m) | Total Raw Rise (m) |\n"
            out += "|---|---|---|---|---|---|\n"
            for p in compliance.rawGroundClimbPaths {
                out += String(format: "| %@ | %@ | %@ | %@ | %.1f | %.2f |\n", p.pathID, p.startNode, p.endNode, p.conduitIDs.joined(separator: " -> "), p.climbingLength, p.totalRawRise)
            }
            out += "\n"
        }
        if compliance.rawTerrainBasins.isEmpty {
            out += "No local raw-terrain basin nodes detected.\n\n"
        } else {
            out += "| Basin Node | GroundRaw (m) | Lowest Neighbor | Neighbor GroundRaw (m) | Depth Below Neighbor (m) | Engineer Options |\n"
            out += "|---|---|---|---|---|---|\n"
            for b in compliance.rawTerrainBasins {
                out += String(format: "| %@ | %.2f | %@ | %.2f | %.2f | %@ |\n", b.nodeID, b.groundRaw, b.lowestNeighborID, b.lowestNeighborGroundRaw, b.depthBelowLowestNeighbor, b.options.joined(separator: "; "))
            }
            out += "\n"
        }

        out += "## 6. Lift Stations\n"
        if compliance.liftStations.isEmpty {
            out += "No lift stations configured.\n"
        } else {
            for ls in compliance.liftStations {
                out += "### Station `\(ls.stationID)` (Role: `\(ls.roleTag)`)\n"
                out += "- **Elements (`lift station`)**: Wet Well Storage `\(ls.storageNodeID)`, Manifold `\(ls.manifoldNodeID)`, Pump `\(ls.pumpLinkID)` (Curve `\(ls.curveID)`), Force Main `\(ls.forceMainConduitID)`\n"
                out += "\n| Parameter | Value | Unit | Origin | Note |\n"
                out += "|---|---|---|---|---|\n"
                for inp in ls.inputs {
                    out += "| \(inp.parameter) | \(inp.value) | \(inp.unit) | \(inp.origin.rawValue) | \(inp.note) |\n"
                }
                if !ls.findings.isEmpty {
                    out += "\n**Findings**:\n"
                    for f in ls.findings { out += "- \(f)\n" }
                }
                if !ls.missingInputs.isEmpty {
                    out += "\n**Missing Inputs (Engineer Questions)**:\n"
                    for q in ls.missingInputs { out += "- `\(q.field)` (\(q.expectedUnit)): \(q.question)\n" }
                }
                out += "\n"
            }
        }
        return out
    }

    private static func derivedStatusHeader(status: DerivedDataStatus, timestamp: String) -> String {
        let ts = timestamp.isEmpty ? ElevationTimestamp.nowISO8601() : timestamp
        switch status {
        case .stale:
            return "stale (`\(ts)`) — derived data (inverts, depth, BOQ, cost, design log, compliance summary) is NOT current"
        case .recomputed:
            return "recomputed (`\(ts)`)"
        case .none:
            return "recomputed (`\(ts)`)"
        }
    }

    private static func formatElevationSummaryLine(
        source: String,
        resM: Double,
        vref: String,
        isSurface: Bool?,
        belowRes: Bool,
        medianM: Double?,
        originCounts: [String: Int],
        failures: [ElevationFetchFailure]
    ) -> String {
        let resDesc = resM > 0 ? String(format: "%.0f m", resM) : "unknown resolution"
        let modelType: String = {
            guard let s = isSurface else { return "unknown surface/terrain model" }
            return s ? "Surface model (DSM — includes buildings/vegetation)" : "Terrain model (DTM — bare earth)"
        }()
        let origins = originCounts.sorted(by: { $0.key < $1.key }).filter { $0.value > 0 }.map { "\($0.key)=\($0.value)" }.joined(separator: ", ")
        let failDesc = failures.isEmpty ? "0 failures" : "\(failures.count) failure(s): " + failures.prefix(8).map { "\($0.nodeID) (\($0.reason))" }.joined(separator: ", ")
        var line = "\(source) (\(resDesc), ref: \(vref), \(modelType)); origins: [\(origins.isEmpty ? "none" : origins)]; fetch: \(failDesc)"
        if belowRes {
            let medStr = medianM.map { String(format: "%.1f m", $0) } ?? "n/a"
            line += " | WARNING: median node spacing (\(medStr)) < source resolution (\(resDesc)) — slopes, grades, and pressures derived from these elevations are below data resolution."
        }
        return line
    }

    private func fmt(_ v: Double) -> String { String(format: "%.3f", v) }
    private func fmtOpt(_ v: Double?) -> String { v.map { String(format: "%.3f", $0) } ?? "" }

    private static func sanitizeFilename(_ name: String) -> String {
        let allowed = CharacterSet.alphanumerics.union(CharacterSet(charactersIn: "-_"))
        let cleaned = name.unicodeScalars.map { allowed.contains($0) ? Character($0) : "_" }
        let s = String(cleaned).trimmingCharacters(in: CharacterSet(charactersIn: "_"))
        return s.isEmpty ? "Network" : s
    }
}

// MARK: - Pure-Swift PKZIP Writer (Zero External Dependencies)

public enum PureSwiftZIPWriter {
    public static func createArchive(entries: [(name: String, data: Data)]) -> Data {
        var out = Data()
        var centralDirectory = Data()
        var entryCount: UInt16 = 0

        for entry in entries {
            let nameData = Data(entry.name.utf8)
            let payload = entry.data
            let crc = crc32(payload)
            let localOffset = UInt32(out.count)
            let size32 = UInt32(payload.count)
            let nameLen = UInt16(nameData.count)

            // Local file header (PK\x03\x04)
            out.appendLE(UInt32(0x04034B50))
            out.appendLE(UInt16(20))       // version needed
            out.appendLE(UInt16(0x0800))   // UTF-8 filename flag
            out.appendLE(UInt16(0))        // store (method 0)
            out.appendLE(UInt16(0))        // mod time
            out.appendLE(UInt16(0x5421))   // mod date
            out.appendLE(crc)
            out.appendLE(size32)
            out.appendLE(size32)
            out.appendLE(nameLen)
            out.appendLE(UInt16(0))        // extra length
            out.append(nameData)
            out.append(payload)

            // Central directory header (PK\x01\x02)
            centralDirectory.appendLE(UInt32(0x02014B50))
            centralDirectory.appendLE(UInt16(20))       // version made by
            centralDirectory.appendLE(UInt16(20))       // version needed
            centralDirectory.appendLE(UInt16(0x0800))   // UTF-8 flag
            centralDirectory.appendLE(UInt16(0))        // store
            centralDirectory.appendLE(UInt16(0))        // mod time
            centralDirectory.appendLE(UInt16(0x5421))   // mod date
            centralDirectory.appendLE(crc)
            centralDirectory.appendLE(size32)
            centralDirectory.appendLE(size32)
            centralDirectory.appendLE(nameLen)
            centralDirectory.appendLE(UInt16(0))        // extra len
            centralDirectory.appendLE(UInt16(0))        // comment len
            centralDirectory.appendLE(UInt16(0))        // disk start
            centralDirectory.appendLE(UInt16(0))        // internal attrs
            centralDirectory.appendLE(UInt32(0))        // external attrs
            centralDirectory.appendLE(localOffset)
            centralDirectory.append(nameData)

            entryCount &+= 1
        }

        let cdOffset = UInt32(out.count)
        let cdSize = UInt32(centralDirectory.count)
        out.append(centralDirectory)

        // End of central directory record (PK\x05\x06)
        out.appendLE(UInt32(0x06054B50))
        out.appendLE(UInt16(0))          // disk number
        out.appendLE(UInt16(0))          // cd start disk
        out.appendLE(entryCount)
        out.appendLE(entryCount)
        out.appendLE(cdSize)
        out.appendLE(cdOffset)
        out.appendLE(UInt16(0))          // comment len

        return out
    }

    private static let crcTable: [UInt32] = {
        (0..<256).map { i -> UInt32 in
            var c = UInt32(i)
            for _ in 0..<8 {
                c = (c & 1) != 0 ? (0xEDB88320 ^ (c >> 1)) : (c >> 1)
            }
            return c
        }
    }()

    private static func crc32(_ data: Data) -> UInt32 {
        var crc: UInt32 = 0xFFFFFFFF
        for byte in data {
            let idx = Int((crc ^ UInt32(byte)) & 0xFF)
            crc = crcTable[idx] ^ (crc >> 8)
        }
        return crc ^ 0xFFFFFFFF
    }
}

private extension Data {
    mutating func appendLE(_ value: UInt16) {
        var v = value.littleEndian
        Swift.withUnsafeBytes(of: &v) { append(contentsOf: $0) }
    }

    mutating func appendLE(_ value: UInt32) {
        var v = value.littleEndian
        Swift.withUnsafeBytes(of: &v) { append(contentsOf: $0) }
    }
}
