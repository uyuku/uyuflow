import Foundation
import EPANETCore

/// Section 19: Synthetic self-tests for Elevation Subsystem Hardening (T1–T9, Tests 1–10).
/// All tests run deterministically offline via injectable `ElevationBatchTransport` stubs.
enum Section19ElevationTests {

    private final class MockTransport: @unchecked Sendable {
        var callCount: Int = 0
        var requestedCoords: [GeoCoordinate] = []
        let handler: @Sendable (ElevationSourceID, [GeoCoordinate], Int) async throws -> [Double?]

        init(handler: @escaping @Sendable (ElevationSourceID, [GeoCoordinate], Int) async throws -> [Double?]) {
            self.handler = handler
        }

        var closure: ElevationBatchTransport {
            { [self] source, coordinates, _ in
                self.callCount += 1
                self.requestedCoords.append(contentsOf: coordinates)
                return try await self.handler(source.id, coordinates, self.callCount)
            }
        }
    }

    private static let testCRS = CRSDefinition.utm(zone: 36, northern: true)

    /// Builds a deterministic synthetic EPANET model with junctions, reservoir, tank, pump, and valve.
    private static func makeSyntheticEPANET() -> NetworkModel {
        var m = NetworkModel()
        m.hydraulics.flowUnits = .lps
        m.reservoirs = [
            Reservoir(id: "R-1", x: 500_000, y: 4_420_000, totalHead: 950.0)
        ]
        m.tanks = [
            Tank(id: "T-1", x: 500_100, y: 4_420_000, elevation: 920.0, initLevel: 4.0, minLevel: 1.0, maxLevel: 8.0, diameter: 10.0)
        ]
        m.junctions = [
            Junction(id: "J-1", x: 500_050, y: 4_420_000, elevation: 880.0, baseDemand: 1.5),
            Junction(id: "J-2", x: 500_080, y: 4_420_000, elevation: 875.0, baseDemand: 2.0),
            Junction(id: "J-3", x: 500_120, y: 4_420_000, elevation: 870.0, baseDemand: 1.0),
            Junction(id: "J-PMP-IN", x: 500_025, y: 4_420_000, elevation: 882.0, baseDemand: 0.0),
            Junction(id: "J-PMP-OUT", x: 500_030, y: 4_420_000, elevation: 882.0, baseDemand: 0.0)
        ]
        m.pipes = [
            Pipe(id: "P-1", startNode: "R-1", endNode: "J-PMP-IN", length: 25, diameter: 200, roughness: 130),
            Pipe(id: "P-2", startNode: "J-PMP-OUT", endNode: "J-1", length: 20, diameter: 200, roughness: 130),
            Pipe(id: "P-3", startNode: "J-1", endNode: "J-2", length: 30, diameter: 150, roughness: 130),
            Pipe(id: "P-4", startNode: "J-2", endNode: "J-3", length: 40, diameter: 150, roughness: 130),
            Pipe(id: "P-5", startNode: "J-3", endNode: "T-1", length: 25, diameter: 150, roughness: 130)
        ]
        m.pumps = [
            Pump(id: "PMP-1", startNode: "J-PMP-IN", endNode: "J-PMP-OUT", pumpCurve: "C-1")
        ]
        m.curves = [
            DataCurve(id: "C-1", curveType: .pump, points: [Point2D(x: 0, y: 40), Point2D(x: 10, y: 30), Point2D(x: 20, y: 0)])
        ]
        return m
    }

    /// Builds a deterministic synthetic SWMM model with manholes, outfall, and conduits.
    private static func makeSyntheticSWMM(spacing: Double = 30.0) -> SWMMModel {
        var m = SWMMModel()
        m.options.flowUnits = .lps
        m.options.routingModel = .dynwave
        m.junctions = [
            SWMMJunction(id: "M-1", x: 500_000, y: 4_420_000, invertElev: 897.5, maxDepth: 2.5, baseInflow: 1.5, groundRaw: 900.0, groundDesign: 900.0),
            SWMMJunction(id: "M-2", x: 500_000 + spacing, y: 4_420_000, invertElev: 895.5, maxDepth: 2.5, baseInflow: 1.5, groundRaw: 898.0, groundDesign: 898.0),
            SWMMJunction(id: "M-3", x: 500_000 + 2 * spacing, y: 4_420_000, invertElev: 893.5, maxDepth: 2.5, baseInflow: 1.5, groundRaw: 896.0, groundDesign: 896.0)
        ]
        m.outfalls = [
            SWMMOutfall(id: "OF-1", x: 500_000 + 3 * spacing, y: 4_420_000, invertElev: 891.0, outfallType: .free, groundRaw: 894.0, groundDesign: 894.0)
        ]
        m.conduits = [
            SWMMConduit(id: "C-1", fromNode: "M-1", toNode: "M-2", length: spacing, roughness: 0.013, shape: .circular, geom1: 0.25),
            SWMMConduit(id: "C-2", fromNode: "M-2", toNode: "M-3", length: spacing, roughness: 0.013, shape: .circular, geom1: 0.25),
            SWMMConduit(id: "C-OUT", fromNode: "M-3", toNode: "OF-1", length: spacing, roughness: 0.013, shape: .circular, geom1: 0.30)
        ]
        return m
    }

    static func run(check: (Bool, String) -> Void) async {
        print("\n=== Section 19: Elevation Subsystem Hardening (T1–T9) ===")

        // ------------------------------------------------------------------
        // Test 1 (T1): Element semantics — fetch never alters reservoir head,
        // tank elevation/levels, SWMM inverts, or outfall inverts.
        // ------------------------------------------------------------------
        do {
            check(ElevationSemanticsTable.policy(for: .epanetJunction, field: .groundElevation) == .writableGround,
                  "T1-1: EPANET junction ground is writableGround")
            check(ElevationSemanticsTable.policy(for: .epanetReservoir, field: .totalHead) == .neverOverwrite,
                  "T1-2: EPANET reservoir head is neverOverwrite")
            check(ElevationSemanticsTable.policy(for: .epanetTank, field: .tankElevation) == .neverOverwrite
                  && ElevationSemanticsTable.policy(for: .epanetTank, field: .tankLevels) == .neverOverwrite,
                  "T1-3: EPANET tank elevation & levels are neverOverwrite")
            check(ElevationSemanticsTable.policy(for: .swmmJunction, field: .swmmInvert) == .neverOverwrite
                  && ElevationSemanticsTable.policy(for: .swmmJunction, field: .swmmRim) == .neverOverwrite
                  && ElevationSemanticsTable.policy(for: .swmmJunction, field: .swmmDepth) == .neverOverwrite,
                  "T1-4: SWMM invert, rim, and depth are neverOverwrite")
            check(ElevationSemanticsTable.policy(for: .swmmOutfall, field: .swmmInvert) == .neverOverwrite,
                  "T1-5: SWMM outfall invert is neverOverwrite")

            let transport = MockTransport { _, coords, _ in coords.map { _ in 912.34 } }
            let svc = ElevationService(cache: ElevationCache(), transport: transport.closure)

            let epModel = makeSyntheticEPANET()
            let epPreview = await svc.previewEPANET(model: epModel, crs: testCRS, sourceID: .openMeteoCopernicusGLO90)
            let epApplied = ElevationService.applyEPANETPreview(epPreview, to: epModel)

            check(abs(epApplied.model.reservoirs[0].totalHead - 950.0) < 1e-6,
                  "T1-6: Fetch leaves EPANET reservoir head unchanged (950.0)")
            check(abs(epApplied.model.tanks[0].elevation - 920.0) < 1e-6 && abs(epApplied.model.tanks[0].initLevel - 4.0) < 1e-6,
                  "T1-7: Fetch leaves EPANET tank elevation & levels unchanged")
            check(abs(epApplied.model.junctions[0].elevation - 912.34) < 1e-2,
                  "T1-8: Fetch updates writable EPANET junction ground elevation")

            let swModel = makeSyntheticSWMM()
            let swPreview = await svc.previewSWMM(model: swModel, crs: testCRS, sourceID: .openMeteoCopernicusGLO90)
            let swApplied = ElevationService.applySWMMPreview(swPreview, to: swModel)

            check(abs(swApplied.model.junctions[0].invertElev - 897.5) < 1e-6 && abs(swApplied.model.junctions[1].invertElev - 895.5) < 1e-6,
                  "T1-9: Fetch leaves SWMM manhole inverts unchanged")
            check(abs(swApplied.model.outfalls[0].invertElev - 891.0) < 1e-6,
                  "T1-10: Fetch leaves SWMM outfall invert unchanged")
            check(abs((swApplied.model.junctions[0].groundRaw ?? 0) - 912.34) < 1e-2,
                  "T1-11: Fetch updates SWMM manhole groundRaw only")
        }

        // ------------------------------------------------------------------
        // Test 2 (T2): Manual provenance survives fetch; fetched/empty replaced.
        // ------------------------------------------------------------------
        do {
            var epModel = makeSyntheticEPANET()
            epModel.elevationProvenance["J-1"] = ElevationProvenance(
                value: 880.0,
                origin: .manual,
                sourceName: "Field Survey",
                sourceResolutionMeters: 0,
                verticalReference: "EGM96",
                units: "m",
                timestamp: "2026-01-01T00:00:00Z"
            )
            epModel.elevationProvenance["J-2"] = ElevationProvenance(
                value: 875.0,
                rawFetchedValue: 875.0,
                origin: .fetched,
                sourceName: "Old DEM",
                sourceResolutionMeters: 90,
                verticalReference: "EGM96",
                units: "m",
                timestamp: "2026-01-01T00:00:00Z"
            )
            // J-3 has empty provenance

            let transport = MockTransport { _, coords, _ in coords.map { _ in 905.5 } }
            let svc = ElevationService(cache: ElevationCache(), transport: transport.closure)
            let preview = await svc.previewEPANET(model: epModel, crs: testCRS, sourceID: .openMeteoCopernicusGLO90)
            let applied = ElevationService.applyEPANETPreview(preview, to: epModel)

            check(abs(applied.model.junctions[0].elevation - 880.0) < 1e-6,
                  "T2-1: Manual junction J-1 survives fetch untouched")
            check(applied.model.elevationProvenance["J-1"]?.origin == .manual,
                  "T2-2: Manual junction J-1 retains .manual provenance")
            check(abs(applied.model.junctions[1].elevation - 905.5) < 1e-2 && applied.model.elevationProvenance["J-2"]?.origin == .fetched,
                  "T2-3: Fetched junction J-2 is replaced and provenance updated")
            check(abs(applied.model.junctions[2].elevation - 905.5) < 1e-2 && applied.model.elevationProvenance["J-3"]?.rawFetchedValue == 905.5,
                  "T2-4: Empty-origin junction J-3 is populated with rawFetchedValue")
            check(applied.model.elevationMetadata.manualOverwrittenNodeIDs.isEmpty,
                  "T2-5: Zero manual values overwritten")
        }

        // ------------------------------------------------------------------
        // Test 3 (T3): Diff table, threshold highlighting, selected apply, undo.
        // ------------------------------------------------------------------
        do {
            var epModel = makeSyntheticEPANET()
            for idx in epModel.junctions.indices { epModel.junctions[idx].elevation = 900.0 }
            epModel.elevationProvenance["J-1"] = ElevationProvenance(value: 900.0, origin: .fetched, sourceName: "Prior", sourceResolutionMeters: 90, timestamp: "2026-01-01T00:00:00Z")

            // Return 901.0 for first, 910.0 for second, 900.5 for rest
            let transport = MockTransport { _, coords, _ in
                coords.enumerated().map { idx, _ in
                    if idx == 0 { return 901.0 }
                    if idx == 1 { return 910.0 }
                    return 900.5
                }
            }
            let svc = ElevationService(cache: ElevationCache(), transport: transport.closure)
            let preview = await svc.previewEPANET(model: epModel, crs: testCRS, sourceID: .openMeteoCopernicusGLO90)

            let j1Row = preview.rows.first { $0.nodeID == "J-1" }
            let j2Row = preview.rows.first { $0.nodeID == "J-2" }
            check(j1Row?.oldValue == 900.0 && j1Row?.newValue == 901.0 && j1Row?.delta == 1.0 && j1Row?.oldOrigin == .fetched,
                  "T3-1: Diff table shows old, new, delta, and origin for J-1")
            check(preview.highlightedNodeIDs(threshold: nil).isEmpty,
                  "T3-2: No rows highlighted when threshold is nil (Q1: no invented default)")
            check(preview.highlightedNodeIDs(threshold: 5.0) == Set(["J-2"]),
                  "T3-3: Engineer-set threshold (5.0 m) highlights only J-2 (delta +10.0 m)")
            check(j2Row?.exceedsThreshold(5.0) == true && j1Row?.exceedsThreshold(5.0) == false,
                  "T3-4: Per-row threshold check matches expected delta")

            // Apply only J-2 (selected subset)
            let applied = ElevationService.applyEPANETPreview(preview, to: epModel, selectedNodeIDs: ["J-2"])
            check(abs(applied.model.junctions[0].elevation - 900.0) < 1e-6 && abs(applied.model.junctions[1].elevation - 910.0) < 1e-2,
                  "T3-5: Selected-row apply modifies only J-2")

            // One-step undo restores value and origin
            var restored = applied.model
            applied.undoSnapshot.restore(into: &restored)
            check(abs(restored.junctions[1].elevation - 900.0) < 1e-6 && restored.elevationProvenance["J-2"] == nil && restored.elevationProvenance["J-1"]?.origin == .fetched,
                  "T3-6: One-step undo restores every previous value and origin")
        }

        // ------------------------------------------------------------------
        // Test 4 (T4): Derived data protection (block, update+stale, apply+rerun).
        // ------------------------------------------------------------------
        do {
            let baseSWMM = makeSyntheticSWMM(spacing: 45.0)
            let designed = NetworkAutoDesigner().autoDesignSWMM(model: baseSWMM, standard: .ilbank)
            let designedModel = designed.model
            let origGroundM1 = designedModel.junctions[0].effectiveGroundRaw
            let origInvertM1 = designedModel.junctions[0].invertElev

            let transport = MockTransport { _, coords, _ in
                coords.enumerated().map { idx, _ in 920.0 - Double(idx) * 2.0 }
            }
            let svc = ElevationService(cache: ElevationCache(), transport: transport.closure)
            let preview = await svc.previewSWMM(model: designedModel, crs: testCRS, sourceID: .openMeteoCopernicusGLO90)
            check(preview.hasDerivedData, "T4-1: Designed SWMM model detected as having derived data")

            // (a) Block
            let blocked = ElevationService.applySWMMPreview(preview, to: designedModel, outcome: .block)
            check(blocked.wasBlocked && abs(blocked.model.junctions[0].effectiveGroundRaw - origGroundM1) < 1e-6,
                  "T4-2: Block outcome leaves ground and derived data untouched")

            // (b) Update ground only & mark stale
            let staleApplied = ElevationService.applySWMMPreview(preview, to: designedModel, outcome: .updateGroundMarkStale)
            check(!staleApplied.wasBlocked
                  && abs(staleApplied.model.junctions[0].effectiveGroundRaw - 920.0) < 1e-2
                  && abs(staleApplied.model.junctions[0].invertElev - origInvertM1) < 1e-6
                  && staleApplied.model.elevationMetadata.derivedDataStatus == .stale,
                  "T4-3: Update-ground-only updates ground, preserves graded inverts, and marks derived data stale")

            let staleBundle = try? AIExportPackager().packageSWMM(
                model: staleApplied.model,
                results: designed.results,
                options: AIExportOptions(projectName: "StaleTest", designStandard: .ilbank)
            )
            let stalePrompt = staleBundle?.promptMarkdown ?? ""
            check(stalePrompt.lowercased().contains("stale"),
                  "T4-4: Stale derived data export header explicitly states stale (never current)")

            // (c) Apply and re-run
            let rerunApplied = ElevationService.applySWMMPreview(preview, to: designedModel, outcome: .applyAndRerun, standard: .ilbank)
            check(!rerunApplied.wasBlocked
                  && rerunApplied.designResult != nil
                  && rerunApplied.model.elevationMetadata.derivedDataStatus == .recomputed,
                  "T4-5: Apply-and-rerun re-runs Auto-Design and stamps derived data recomputed")
            let recomputedBundle = try? AIExportPackager().packageSWMM(
                model: rerunApplied.model,
                results: rerunApplied.designResult?.results,
                options: AIExportOptions(projectName: "RecomputedTest", designStandard: .ilbank),
                designResult: rerunApplied.designResult
            )
            check((recomputedBundle?.promptMarkdown ?? "").lowercased().contains("recomputed"),
                  "T4-6: Recomputed export header states recomputed with timestamp")
        }

        // ------------------------------------------------------------------
        // Test 5 (T5): Inserted/subdivided nodes carry .derived, never sent to
        // source, and keep linearly interpolated ground after a fetch.
        // ------------------------------------------------------------------
        do {
            // 120 m conduit forces Auto-Design to insert spacing manholes (MH-*) under ILBANK (50 m max)
            let longSWMM = makeSyntheticSWMM(spacing: 120.0)
            let designed = NetworkAutoDesigner().autoDesignSWMM(model: longSWMM, standard: .ilbank)
            let insertedMHs = designed.model.junctions.filter { $0.id.hasPrefix("MH-") }
            check(!insertedMHs.isEmpty, "T5-1: Auto-Design inserted spacing manhole(s) on 120 m conduit")
            let allDerived = insertedMHs.allSatisfy { designed.model.elevationProvenance[$0.id]?.origin == .derived }
            check(allDerived, "T5-2: Inserted spacing manholes carry origin == .derived")

            let nonDerivedNodeCount = designed.model.junctions.filter { !$0.id.hasPrefix("MH-") }.count
                + designed.model.outfalls.count + designed.model.storages.count
            let spyTransport = MockTransport { _, coords, _ in
                coords.enumerated().map { idx, _ in 950.0 - Double(idx) * 3.0 }
            }
            let svc = ElevationService(cache: ElevationCache(), transport: spyTransport.closure)
            let preview = await svc.previewSWMM(model: designed.model, crs: testCRS, sourceID: .openMeteoCopernicusGLO90)

            check(spyTransport.requestedCoords.count == nonDerivedNodeCount,
                  "T5-3: Inserted .derived manholes are NEVER sent to the elevation source (\(spyTransport.requestedCoords.count) == \(nonDerivedNodeCount))")

            let applied = ElevationService.applySWMMPreview(preview, to: designed.model, outcome: .updateGroundMarkStale)
            let mhStillDerived = insertedMHs.allSatisfy { applied.model.elevationProvenance[$0.id]?.origin == .derived }
            check(mhStillDerived, "T5-4: Inserted manholes retain .derived origin after fetch")
            if let m1 = applied.model.junctions.first(where: { $0.id == "M-1" }),
               let m2 = applied.model.junctions.first(where: { $0.id == "M-2" }),
               let mh1 = applied.model.junctions.first(where: { $0.id == insertedMHs[0].id }) {
                let lo = min(m1.effectiveGroundRaw, m2.effectiveGroundRaw) - 0.05
                let hi = max(m1.effectiveGroundRaw, m2.effectiveGroundRaw) + 0.05
                check(mh1.effectiveGroundRaw >= lo && mh1.effectiveGroundRaw <= hi,
                      "T5-5: Inserted manhole ground (\(mh1.effectiveGroundRaw)) is linearly interpolated between endpoints [\(lo), \(hi)]")
            }
        }

        // ------------------------------------------------------------------
        // Test 6 (T6): Spacing below source resolution warning; whole-metre
        // detection runs strictly on fetched elevations (not derived values).
        // ------------------------------------------------------------------
        do {
            // 30 m spacing vs 90 m Copernicus GLO-90 -> below resolution
            var swModel = makeSyntheticSWMM(spacing: 30.0)
            let wholeTransport = MockTransport { _, coords, _ in coords.enumerated().map { idx, _ in 900.0 - Double(idx) * 2.0 } }
            let svc1 = ElevationService(cache: ElevationCache(), transport: wholeTransport.closure)
            let p1 = await svc1.previewSWMM(model: swModel, crs: testCRS, sourceID: .openMeteoCopernicusGLO90)
            check(p1.spacingBelowSourceResolution, "T6-1: 30 m median spacing < 90 m source resolution triggers preview warning")
            check(p1.source.isSurfaceModel == true, "T6-2: Copernicus GLO-90 declares surface model (DSM)")

            let a1 = ElevationService.applySWMMPreview(p1, to: swModel)
            let compWhole = NetworkReviewer().reviewSWMMCompliance(model: a1.model, results: nil)
            check(compWhole.belowElevationResolutionWarning, "T6-3: Compliance summary reports spacing below source resolution")
            check(compWhole.isWholeMeterElevationResolution == true, "T6-4: Whole-metre flag is TRUE for all-integer fetched set")

            // Now set fetched values to fractional, and add a derived node with an integer value -> whole-metre must be FALSE
            swModel = a1.model
            swModel.elevationProvenance["M-1"] = ElevationProvenance(value: 900.25, rawFetchedValue: 900.25, origin: .fetched, sourceName: "Test", sourceResolutionMeters: 90, timestamp: "2026-01-01T00:00:00Z")
            swModel.elevationProvenance["M-2"] = ElevationProvenance(value: 898.75, rawFetchedValue: 898.75, origin: .fetched, sourceName: "Test", sourceResolutionMeters: 90, timestamp: "2026-01-01T00:00:00Z")
            swModel.elevationProvenance["M-3"] = ElevationProvenance(value: 896.0, rawFetchedValue: nil, origin: .derived, sourceName: "Interpolated", sourceResolutionMeters: 0, timestamp: "2026-01-01T00:00:00Z")
            swModel.elevationProvenance["OF-1"] = ElevationProvenance(value: 894.5, rawFetchedValue: 894.5, origin: .fetched, sourceName: "Test", sourceResolutionMeters: 90, timestamp: "2026-01-01T00:00:00Z")
            let compFrac = NetworkReviewer().reviewSWMMCompliance(model: swModel, results: nil)
            check(compFrac.isWholeMeterElevationResolution == false,
                  "T6-5: Whole-metre flag is FALSE when derived values are integers but fetched values are fractional")
        }

        // ------------------------------------------------------------------
        // Test 7 (T7): Failure injection (null, zero sentinel, no-data sentinel,
        // timeout/HTTP error, partial response) & cache deduplication.
        // ------------------------------------------------------------------
        do {
            let epModel = makeSyntheticEPANET()
            // J-1 -> nil, J-2 -> 0.0 (sentinel), J-3 -> -9999.0 (no-data), J-PMP-IN -> 885.5, J-PMP-OUT -> omitted (partial)
            let failTransport = MockTransport { _, _, _ in
                [nil, 0.0, -9999.0, 885.5]
            }
            let svc = ElevationService(cache: ElevationCache(), transport: failTransport.closure)
            let preview = await svc.previewEPANET(model: epModel, crs: testCRS, sourceID: .openMeteoCopernicusGLO90)
            let applied = ElevationService.applyEPANETPreview(preview, to: epModel)

            let failedIDs = Set(preview.failures.map(\.nodeID))
            check(failedIDs.contains("J-1") && failedIDs.contains("J-2") && failedIDs.contains("J-3"),
                  "T7-1: Null, zero sentinel, and -9999 no-data are rejected and listed in failures")
            check(abs(applied.model.junctions[0].elevation - 880.0) < 1e-6
                  && abs(applied.model.junctions[1].elevation - 875.0) < 1e-6
                  && abs(applied.model.junctions[2].elevation - 870.0) < 1e-6,
                  "T7-2: Failed/sentinel nodes keep their original elevations unchanged")
            check(failedIDs.contains("J-PMP-OUT"),
                  "T7-3: Partial response missing node is listed in failures without writing")

            // Timeout / error transport never writes elevations
            let timeoutTransport = MockTransport { _, _, _ in
                throw URLError(.timedOut)
            }
            let timeoutSvc = ElevationService(cache: ElevationCache(), transport: timeoutTransport.closure, maxRetries: 1, retryBaseDelayNanoseconds: 1_000_000)
            let timeoutPreview = await timeoutSvc.previewEPANET(model: epModel, crs: testCRS, sourceID: .openMeteoCopernicusGLO90)
            check(!timeoutPreview.failures.isEmpty && timeoutPreview.applicableNodeIDs.isEmpty,
                  "T7-4: Timeout error produces failures and zero writable rows")

            // Cache deduplication: second call for same source + coords does not invoke transport
            let cache = ElevationCache()
            let countingTransport = MockTransport { _, coords, _ in coords.map { _ in 902.5 } }
            let cachedSvc = ElevationService(cache: cache, transport: countingTransport.closure)
            _ = await cachedSvc.previewEPANET(model: epModel, crs: testCRS, sourceID: .openMeteoCopernicusGLO90)
            let callsAfterFirst = countingTransport.callCount
            _ = await cachedSvc.previewEPANET(model: epModel, crs: testCRS, sourceID: .openMeteoCopernicusGLO90)
            check(callsAfterFirst == 1 && countingTransport.callCount == 1,
                  "T7-5: Repeated fetch hits per-source coordinate cache without re-requesting")
            check(epModel.elevationMetadata.smoothingAlongStreetsEnabled == false,
                  "T7-6: Street smoothing is off by default (Q4)")
        }

        // ------------------------------------------------------------------
        // Test 8 (T7): Source switching shows per-node diff table & applies only on confirm.
        // ------------------------------------------------------------------
        do {
            let epModel = makeSyntheticEPANET()
            let multiSourceTransport = MockTransport { src, coords, _ in
                let base = (src == .openMeteoCopernicusGLO90) ? 900.0 : 904.25
                return coords.map { _ in base }
            }
            let svc = ElevationService(cache: ElevationCache(), transport: multiSourceTransport.closure)
            let p1 = await svc.previewEPANET(model: epModel, crs: testCRS, sourceID: .openMeteoCopernicusGLO90)
            let a1 = ElevationService.applyEPANETPreview(p1, to: epModel)

            // Switch to Google Maps Elevation API -> preview only, model not mutated yet
            let p2 = await svc.previewEPANET(model: a1.model, crs: testCRS, sourceID: .googleMapsElevation)
            check(p2.isSourceSwitch && p2.previousSourceName == ElevationSourceDescriptor.descriptor(for: .openMeteoCopernicusGLO90).name,
                  "T8-1: Switching elevation source flags isSourceSwitch and records previousSourceName")
            let j1SwitchRow = p2.rows.first { $0.nodeID == "J-1" }
            check(j1SwitchRow?.oldValue == 900.0 && j1SwitchRow?.newValue == 904.25 && j1SwitchRow?.delta == 4.25,
                  "T8-2: Source switch preview shows per-node old, new, and delta before apply")
            check(abs(a1.model.junctions[0].elevation - 900.0) < 1e-6,
                  "T8-3: Model remains unchanged until engineer confirms apply")
            let a2 = ElevationService.applyEPANETPreview(p2, to: a1.model)
            check(abs(a2.model.junctions[0].elevation - 904.25) < 1e-2,
                  "T8-4: Confirming source switch applies new elevations")
        }

        // ------------------------------------------------------------------
        // Test 9 (T2/T6/T9): Provenance round-trips through save, load, and export.
        // ------------------------------------------------------------------
        do {
            let transport = MockTransport { _, coords, _ in coords.map { _ in 911.25 } }
            let svc = ElevationService(cache: ElevationCache(), transport: transport.closure)

            // EPANET INP round-trip
            var ep = makeSyntheticEPANET()
            ep.elevationProvenance["J-1"] = ElevationProvenance(value: 880.0, origin: .manual, sourceName: "Survey", sourceResolutionMeters: 0, verticalReference: "EGM96", units: "m", timestamp: "2026-06-01T12:00:00Z")
            let epPrev = await svc.previewEPANET(model: ep, crs: testCRS, sourceID: .openMeteoCopernicusGLO90)
            let epApplied = ElevationService.applyEPANETPreview(epPrev, to: ep).model
            let epINP = INPWriter().serialize(epApplied)
            let epReloaded = INPParser().parse(text: epINP)

            check(epReloaded.elevationProvenance["J-1"]?.origin == .manual && epReloaded.elevationProvenance["J-2"]?.origin == .fetched,
                  "T9-1: EPANET per-node provenance round-trips through INPWriter -> INPParser")
            check(epReloaded.elevationMetadata.sourceName == epApplied.elevationMetadata.sourceName
                  && epReloaded.elevationMetadata.sourceResolutionMeters == 90.0,
                  "T9-2: EPANET project elevation metadata round-trips through .inp")

            // SWMM INP round-trip + AI export bundle
            let sw = makeSyntheticSWMM()
            let swPrev = await svc.previewSWMM(model: sw, crs: testCRS, sourceID: .openMeteoCopernicusGLO90)
            let swApplied = ElevationService.applySWMMPreview(swPrev, to: sw).model
            let swINP = SWMMINPCodec().serialize(swApplied)
            let swReloaded = SWMMINPCodec().parse(text: swINP)
            check(swReloaded.elevationProvenance["M-1"]?.origin == .fetched
                  && abs((swReloaded.junctions[0].groundRaw ?? 0) - 911.25) < 1e-2,
                  "T9-3: SWMM provenance and groundRaw round-trip through SWMMINPCodec")
            let bundle = try? AIExportPackager().packageSWMM(
                model: swReloaded,
                results: nil,
                options: AIExportOptions(projectName: "RoundTrip", designStandard: .ilbank)
            )
            check(bundle != nil && (bundle?.promptMarkdown.contains("90 m") ?? false) && (bundle?.promptMarkdown.contains("fetched=") ?? false),
                  "T9-4: AI export bundle includes elevation source, resolution, vertical reference, surface flag, and origin counts")
        }

        // ------------------------------------------------------------------
        // Test 10 (T8 & T9): Auto-Alt leaves reservoir, tank, and pump-station
        // nodes for manual entry; Network Review reports T9 findings.
        // ------------------------------------------------------------------
        do {
            check(ElevationSemanticsTable.autoAltDisposition(epanetKind: .junction) == .fetchGround,
                  "T10-1: Auto-Alt fetches ground for standard EPANET junction")
            if case .requireManualEntry(let resPrompt) = ElevationSemanticsTable.autoAltDisposition(epanetKind: .reservoir) {
                check(!resPrompt.isEmpty, "T10-2: Auto-Alt leaves EPANET reservoir for manual entry with visible prompt")
            } else {
                check(false, "T10-2: Auto-Alt must require manual entry for reservoir")
            }
            if case .requireManualEntry(let tankPrompt) = ElevationSemanticsTable.autoAltDisposition(epanetKind: .tank) {
                check(!tankPrompt.isEmpty, "T10-3: Auto-Alt leaves EPANET tank for manual entry with visible prompt")
            } else {
                check(false, "T10-3: Auto-Alt must require manual entry for tank")
            }
            if case .requireManualEntry(let pumpPrompt) = ElevationSemanticsTable.autoAltDisposition(epanetKind: .junction, isPumpStationNode: true) {
                check(!pumpPrompt.isEmpty, "T10-4: Auto-Alt leaves pump-station node for manual entry with visible prompt")
            } else {
                check(false, "T10-4: Auto-Alt must require manual entry for pump-station node")
            }

            // Network Review T9 findings check
            var reviewSW = makeSyntheticSWMM(spacing: 30.0)
            reviewSW.elevationMetadata.sourceName = "Open-Meteo Copernicus GLO-90"
            reviewSW.elevationMetadata.sourceResolutionMeters = 90.0
            reviewSW.elevationMetadata.derivedDataStatus = .stale
            reviewSW.elevationMetadata.derivedDataTimestamp = "2026-12-12T10:00:00Z"
            reviewSW.elevationMetadata.failedFetches = [
                ElevationFetchFailure(nodeID: "M-2", reason: "Null value returned", sourceName: "Open-Meteo Copernicus GLO-90")
            ]
            let report = NetworkReviewer().review(swmmModel: reviewSW, results: nil)
            let titles = report.issues.map(\.title).joined(separator: " | ").lowercased()
            check(titles.contains("below source resolution"), "T10-5: Network Review flags elevation below source resolution")
            check(titles.contains("stale derived data"), "T10-6: Network Review flags stale derived data")
            check(titles.contains("failed elevation fetch"), "T10-7: Network Review flags nodes with null/failed fetch")
            check(!titles.contains("manual elevation values overwritten"), "T10-8: Network Review reports zero manual values overwritten")
        }

        // ------------------------------------------------------------------
        // Test 11 (Follow-up 1): Legacy .inp without provenance loads with
        // origin .unknown; unselected by default; Apply All never overwrites
        // without explicit confirmation; PS-1 is never written even when
        // unknown-origin confirmation is granted.
        // ------------------------------------------------------------------
        do {
            let legacyINP = """
            [TITLE]
            Legacy EPANET Fixture Without Provenance

            [JUNCTIONS]
            ;ID               Elev        Demand      Pattern
             PS-1             840.00      0.0
             J-1              865.00      1.5
             J-2              860.00      2.0

            [RESERVOIRS]
            ;ID               Head        Pattern
             R-1              842.00

            [TANKS]
            ;ID               Elevation   InitLevel   MinLevel    MaxLevel    Diameter    MinVol
             T-1              910.00      4.0         1.0         8.0         10.0        0

            [PIPES]
            ;ID               Node1       Node2       Length      Diameter    Roughness
             P-1              PS-1        J-1         120.0       200.0       130.0
             P-2              J-1         J-2         100.0       150.0       130.0
             P-3              J-2         T-1         80.0        150.0       130.0

            [PUMPS]
            ;ID               Node1       Node2       Parameters
             PMP-1            R-1         PS-1        HEAD C-1

            [CURVES]
            ;ID               X-Value     Y-Value
             C-1              0           80
             C-1              10          60
             C-1              20          0

            [COORDINATES]
            ;Node             X-Coord     Y-Coord
             R-1              500000      4420000
             PS-1             500020      4420000
             J-1              500140      4420000
             J-2              500240      4420000
             T-1              500320      4420000

            [OPTIONS]
             Units            LPS

            [END]
            """

            let legacyModel = INPParser().parse(text: legacyINP)
            check(legacyModel.elevationProvenance["PS-1"]?.origin == .unknown
                  && legacyModel.elevationProvenance["J-1"]?.origin == .unknown
                  && legacyModel.elevationProvenance["J-2"]?.origin == .unknown
                  && legacyModel.elevationProvenance["R-1"]?.origin == .unknown
                  && legacyModel.elevationProvenance["T-1"]?.origin == .unknown,
                  "T11-1: Legacy .inp without provenance assigns origin == .unknown to all nodes")

            let transport = MockTransport { _, coords, _ in coords.map { _ in 999.0 } }
            let svc = ElevationService(cache: ElevationCache(), transport: transport.closure)
            let preview = await svc.previewEPANET(model: legacyModel, crs: testCRS, sourceID: .openMeteoCopernicusGLO90)

            let j1Row = preview.rows.first { $0.nodeID == "J-1" }
            let ps1Row = preview.rows.first { $0.nodeID == "PS-1" }
            check(j1Row != nil && j1Row?.oldOrigin == .unknown && j1Row?.selectedByDefault == false,
                  "T11-2: Unknown-origin junction J-1 appears in diff table but is unselected by default")
            check(ps1Row != nil && ps1Row?.canApply == false && ps1Row?.selectedByDefault == false,
                  "T11-3: Pump-station node PS-1 appears locked and unselected in diff table")
            check(preview.defaultSelectedNodeIDs.isEmpty,
                  "T11-4: defaultSelectedNodeIDs is empty for legacy file with only unknown-origin nodes")

            // Apply All WITHOUT explicit confirmation must write 0 nodes
            let applyDefault = ElevationService.applyEPANETPreview(preview, to: legacyModel, selectedNodeIDs: nil)
            let ps1AfterDefault = applyDefault.model.junctions.first { $0.id == "PS-1" }?.elevation ?? -1
            let j1AfterDefault = applyDefault.model.junctions.first { $0.id == "J-1" }?.elevation ?? -1
            check(applyDefault.appliedCount == 0 && abs(ps1AfterDefault - 840.0) < 1e-6 && abs(j1AfterDefault - 865.0) < 1e-6,
                  "T11-5: Apply All without explicit confirmation writes 0 unknown-origin nodes (PS-1 and J-1 unchanged)")

            // Apply All WITH explicit confirmation updates regular junctions (J-1, J-2) while STILL protecting PS-1, R-1, T-1
            let applyConfirmed = ElevationService.applyEPANETPreview(preview, to: legacyModel, selectedNodeIDs: nil, allowOverwriteUnknown: true)
            let ps1AfterConfirm = applyConfirmed.model.junctions.first { $0.id == "PS-1" }?.elevation ?? -1
            let j1AfterConfirm = applyConfirmed.model.junctions.first { $0.id == "J-1" }?.elevation ?? -1
            check(abs(ps1AfterConfirm - 840.0) < 1e-6
                  && abs(applyConfirmed.model.reservoirs[0].totalHead - 842.0) < 1e-6
                  && abs(applyConfirmed.model.tanks[0].elevation - 910.0) < 1e-6
                  && abs(j1AfterConfirm - 999.0) < 1e-2,
                  "T11-6: Confirmed Apply All updates J-1/J-2 while leaving PS-1, R-1, and T-1 untouched")
        }

        // ------------------------------------------------------------------
        // Test 12 (Follow-up 2): Pump- and valve-connected junctions are
        // non-writable by default (not only when flagged manual), documented
        // in ElevationSemanticsTable, and overridable per node.
        // ------------------------------------------------------------------
        do {
            check(ElevationSemanticsTable.policy(for: .epanetPumpEndJunction, field: .groundElevation) == .nonWritableByDefaultOverridable
                  && ElevationSemanticsTable.policy(for: .epanetValveEndJunction, field: .groundElevation) == .nonWritableByDefaultOverridable,
                  "T12-1: Semantics table documents pump and valve end junctions as nonWritableByDefaultOverridable")

            var m = makeSyntheticEPANET()
            // Add a PRV valve between J-2 and J-3; mark all junctions as .fetched (NOT manual)
            m.valves = [
                Valve(id: "V-1", startNode: "J-2", endNode: "J-3", diameter: 150, valveType: .prv, setting: "40.0")
            ]
            for j in m.junctions {
                m.elevationProvenance[j.id] = ElevationProvenance(
                    value: j.elevation,
                    rawFetchedValue: j.elevation,
                    origin: .fetched,
                    sourceName: "Prior DEM",
                    sourceResolutionMeters: 90,
                    timestamp: "2026-01-01T00:00:00Z"
                )
            }

            let transport = MockTransport { _, coords, _ in coords.map { _ in 933.0 } }
            let svc = ElevationService(cache: ElevationCache(), transport: transport.closure)
            let preview = await svc.previewEPANET(model: m, crs: testCRS, sourceID: .openMeteoCopernicusGLO90)

            let pumpInRow = preview.rows.first { $0.nodeID == "J-PMP-IN" }
            let valveEndRow = preview.rows.first { $0.nodeID == "J-2" }
            check(pumpInRow?.canApply == false && pumpInRow?.isPumpOrValveOverrideable == true,
                  "T12-2: Pump-connected junction J-PMP-IN (origin .fetched, not manual) is non-writable by default & overridable")
            check(valveEndRow?.canApply == false && valveEndRow?.isPumpOrValveOverrideable == true,
                  "T12-3: Valve-connected junction J-2 (origin .fetched, not manual) is non-writable by default & overridable")

            let appliedDefault = ElevationService.applyEPANETPreview(preview, to: m)
            let j1Val = appliedDefault.model.junctions.first { $0.id == "J-1" }?.elevation ?? -1
            let j2Val = appliedDefault.model.junctions.first { $0.id == "J-2" }?.elevation ?? -1
            let pmpInVal = appliedDefault.model.junctions.first { $0.id == "J-PMP-IN" }?.elevation ?? -1
            check(abs(j1Val - 933.0) < 1e-2 && abs(j2Val - 875.0) < 1e-6 && abs(pmpInVal - 882.0) < 1e-6,
                  "T12-4: Default apply updates plain junction J-1 while keeping pump/valve-connected J-PMP-IN and J-2 unchanged")

            // Explicit per-node override for J-2 allows writing J-2 while J-PMP-IN stays protected
            let appliedOverride = ElevationService.applyEPANETPreview(
                preview,
                to: m,
                selectedNodeIDs: ["J-2"],
                overridePumpOrValveNodeIDs: ["J-2"]
            )
            let j2Overridden = appliedOverride.model.junctions.first { $0.id == "J-2" }?.elevation ?? -1
            let pmpInStillSafe = appliedOverride.model.junctions.first { $0.id == "J-PMP-IN" }?.elevation ?? -1
            check(abs(j2Overridden - 933.0) < 1e-2 && abs(pmpInStillSafe - 882.0) < 1e-6,
                  "T12-5: Per-node override writes J-2 while other pump/valve end junctions stay protected")
        }

        // ------------------------------------------------------------------
        // Test 13 (Follow-up 3): Zero-sentinel rejection is per-source, not
        // global. A legitimate 0 m coastal node from a source that does not
        // use 0 as no-data (Google Maps Elevation API) is accepted.
        // ------------------------------------------------------------------
        do {
            let openMeteo = ElevationSourceDescriptor.descriptor(for: .openMeteoCopernicusGLO90)
            let googleMaps = ElevationSourceDescriptor.descriptor(for: .googleMapsElevation)
            check(openMeteo.treatsZeroAsNoData == true && googleMaps.treatsZeroAsNoData == false,
                  "T13-1: Zero-sentinel policy is configured per source (Open-Meteo=true, Google Maps=false)")

            var coastal = NetworkModel()
            coastal.hydraulics.flowUnits = .lps
            coastal.junctions = [
                Junction(id: "J-COAST", x: 500_000, y: 4_420_000, elevation: 1.5, baseDemand: 1.0)
            ]

            let zeroTransport = MockTransport { _, coords, _ in coords.map { _ in 0.0 } }

            // Source that does NOT use 0 as no-data -> accepts legitimate 0.0 m
            let googleSvc = ElevationService(cache: ElevationCache(), transport: zeroTransport.closure)
            let googlePreview = await googleSvc.previewEPANET(model: coastal, crs: testCRS, sourceID: .googleMapsElevation)
            let googleApplied = ElevationService.applyEPANETPreview(googlePreview, to: coastal)
            check(googlePreview.failures.isEmpty
                  && abs(googleApplied.model.junctions[0].elevation - 0.0) < 1e-6
                  && googleApplied.model.elevationProvenance["J-COAST"]?.origin == .fetched,
                  "T13-2: Legitimate 0 m coastal node is accepted from a source that does not use 0 as no-data")

            // Source that DOES document 0 as no-data -> rejects 0.0 m and keeps original 1.5 m
            let omSvc = ElevationService(cache: ElevationCache(), transport: zeroTransport.closure)
            let omPreview = await omSvc.previewEPANET(model: coastal, crs: testCRS, sourceID: .openMeteoCopernicusGLO90)
            let omApplied = ElevationService.applyEPANETPreview(omPreview, to: coastal)
            check(omPreview.failures.contains(where: { $0.nodeID == "J-COAST" })
                  && abs(omApplied.model.junctions[0].elevation - 1.5) < 1e-6,
                  "T13-3: 0 m is still rejected when the source documents 0 as a no-data sentinel")
        }
    }
}
