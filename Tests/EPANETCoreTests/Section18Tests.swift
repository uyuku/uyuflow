import Foundation
import EPANETCore

enum Section18Tests {
    static func run(check: (Bool, String) -> Void) {
        print("18. Testing Auto-Design Idempotency, Corrupted-Model Healing, AI Export .zip & Map API Settings...")
        let designer = NetworkAutoDesigner()

        // 18a. 3x consecutive SWMM Auto-Design across different standards (.ilbank -> .awwa -> .eurocode)
        var swSteep = SWMMModel()
        swSteep.options.flowUnits = .lps
        swSteep.options.routingModel = .kinwave
        swSteep.junctions = [
            SWMMJunction(id: "J-1", x: 0, y: 0, invertElev: 120.0, maxDepth: 3.0, baseInflow: 30.0),
            SWMMJunction(id: "J-2", x: 80, y: 0, invertElev: 120.0, maxDepth: 3.0, baseInflow: 30.0),
            SWMMJunction(id: "J-3", x: 160, y: 0, invertElev: 95.0, maxDepth: 3.0, baseInflow: 30.0),
            SWMMJunction(id: "J-4", x: 240, y: 0, invertElev: 70.0, maxDepth: 3.0, baseInflow: 30.0)
        ]
        swSteep.outfalls = [SWMMOutfall(id: "OF-1", x: 260, y: 0, invertElev: 69.0, outfallType: .free)]
        swSteep.conduits = [
            SWMMConduit(id: "C-1", fromNode: "J-1", toNode: "J-2", length: 80, roughness: 0.013, geom1: 0.2),
            SWMMConduit(id: "C-2", fromNode: "J-2", toNode: "J-3", length: 80, roughness: 0.013, geom1: 0.2),
            SWMMConduit(id: "C-3", fromNode: "J-3", toNode: "J-4", length: 80, roughness: 0.013, geom1: 0.2),
            SWMMConduit(id: "C-OUT", fromNode: "J-4", toNode: "OF-1", length: 20, roughness: 0.013, geom1: 0.2)
        ]

        let swRun1 = designer.autoDesignSWMM(model: swSteep, standard: .ilbank)
        let swRun2 = designer.autoDesignSWMM(model: swRun1.model, standard: .awwa)
        let swRun3 = designer.autoDesignSWMM(model: swRun2.model, standard: .eurocode)
        check(swRun1.results.succeeded, "SWMM Auto-Design run 1 (.ilbank) succeeded")
        check(swRun2.results.succeeded, "SWMM Auto-Design run 2 (.awwa) succeeded")
        check(swRun3.results.succeeded, "SWMM Auto-Design run 3 (.eurocode) succeeded")
        let sw3NodeIDs = swRun3.model.allNodeIDs
        let sw3LinkIDs = swRun3.model.allLinkIDs
        check(Set(sw3NodeIDs).count == sw3NodeIDs.count, "SWMM 3x Auto-Design has 0 duplicate node IDs")
        check(Set(sw3LinkIDs).count == sw3LinkIDs.count, "SWMM 3x Auto-Design has 0 duplicate link IDs")
        check(swRun3.model.conduits.allSatisfy { $0.fromNode != $0.toNode }, "SWMM 3x Auto-Design has 0 self-loop conduits")
        check(swRun3.model.junctions.count == swRun1.model.junctions.count, "SWMM 3x Auto-Design kept stable junction count (\(swRun3.model.junctions.count) == \(swRun1.model.junctions.count))")

        // 18b. Corrupted SWMM healing (inject duplicate DM-1 + self-loop C-1-2 DM-1 -> DM-1)
        var corruptedSW = swRun1.model
        corruptedSW.junctions.append(SWMMJunction(id: "DM-1", x: 10, y: 10, invertElev: 110.0, maxDepth: 4.0))
        corruptedSW.junctions.append(SWMMJunction(id: "DM-1", x: 10, y: 10, invertElev: 110.0, maxDepth: 4.0))
        corruptedSW.conduits.append(SWMMConduit(id: "C-1-2", fromNode: "DM-1", toNode: "DM-1", length: 20, roughness: 0.011, geom1: 0.3))
        corruptedSW.conduits.append(SWMMConduit(id: "C-1-2", fromNode: "DM-1", toNode: "DM-1", length: 20, roughness: 0.011, geom1: 0.3))
        let healedSW = designer.autoDesignSWMM(model: corruptedSW, standard: .ilbank)
        check(healedSW.results.succeeded, "Corrupted SWMM model healed and simulated cleanly: \(healedSW.results.errorMessage ?? "")")
        check(Set(healedSW.model.allNodeIDs).count == healedSW.model.allNodeIDs.count, "Healed SWMM has 0 duplicate node IDs")
        check(Set(healedSW.model.allLinkIDs).count == healedSW.model.allLinkIDs.count, "Healed SWMM has 0 duplicate link IDs")
        check(healedSW.model.conduits.allSatisfy { $0.fromNode != $0.toNode }, "Healed SWMM stripped all self-loop conduits")
        check(NetworkReviewer().review(swmmModel: healedSW.model).errorCount == 0, "Healed SWMM has 0 NetworkReviewer errors")

        // 18c. 3x consecutive EPANET Auto-Design (.ilbank -> .awwa -> .ilbank)
        var epRepeat = NetworkModel()
        epRepeat.hydraulics.flowUnits = .lps
        epRepeat.hydraulics.headlossFormula = .hw
        epRepeat.reservoirs = [Reservoir(id: "R-SRC", x: 0, y: 0, totalHead: 165.0)]
        epRepeat.junctions = [
            Junction(id: "J-1", x: 100, y: 0, elevation: 135.0, baseDemand: 20.0),
            Junction(id: "J-2", x: 250, y: 0, elevation: 120.0, baseDemand: 20.0),
            Junction(id: "J-VAL", x: 400, y: 0, elevation: 65.0, baseDemand: 25.0)
        ]
        epRepeat.pipes = [
            Pipe(id: "P-SRC", startNode: "R-SRC", endNode: "J-1", length: 50, diameter: 150, roughness: 130),
            Pipe(id: "P-1", startNode: "J-1", endNode: "J-2", length: 150, diameter: 150, roughness: 130),
            Pipe(id: "P-2", startNode: "J-2", endNode: "J-VAL", length: 150, diameter: 150, roughness: 130)
        ]
        let epRun1 = designer.autoDesignEPANET(model: epRepeat, standard: .ilbank)
        let epRun2 = designer.autoDesignEPANET(model: epRun1.model, standard: .awwa)
        let epRun3 = designer.autoDesignEPANET(model: epRun2.model, standard: .ilbank)
        check(epRun1.results.succeeded && epRun2.results.succeeded && epRun3.results.succeeded, "EPANET 3x consecutive Auto-Design all converged")
        check(Set(epRun3.model.allNodeIDs).count == epRun3.model.allNodeIDs.count, "EPANET 3x Auto-Design has 0 duplicate node IDs")
        check(Set(epRun3.model.allLinkIDs).count == epRun3.model.allLinkIDs.count, "EPANET 3x Auto-Design has 0 duplicate link IDs")
        check(epRun3.model.valves.count <= epRun1.model.valves.count + 1, "EPANET 3x Auto-Design did not chain runaway PRVs (\(epRun3.model.valves.count) valves)")

        // 18d. AI / LLM Export Packager (.zip) for EPANET & SWMM
        let packager = AIExportPackager()
        let aiOpts = AIExportOptions(
            projectName: "TestNetwork",
            engineerQuestion: "Check peak velocities and pressure zones.",
            designStandard: .ilbank
        )
        do {
            let epBundle = try packager.packageEPANET(model: epRun1.model, results: epRun1.results, options: aiOpts, designResult: epRun1)
            check(epBundle.zipData.prefix(4) == Data([0x50, 0x4B, 0x03, 0x04]), "EPANET AI bundle has valid PKZIP local header")
            check(epBundle.zipData.range(of: Data([0x50, 0x4B, 0x01, 0x02])) != nil, "EPANET AI bundle has valid PKZIP central directory")
            check(epBundle.zipData.range(of: Data([0x50, 0x4B, 0x05, 0x06])) != nil, "EPANET AI bundle has valid PKZIP EOCD")
            check(epBundle.includedFiles.count == 8, "EPANET AI bundle includes all 8 files including 05_COMPLIANCE_SUMMARY.json & 06_DESIGN_LOG.md (got \(epBundle.includedFiles.count))")
            check(epBundle.includedFiles.contains { $0.name == "05_COMPLIANCE_SUMMARY.json" }, "EPANET AI bundle includes 05_COMPLIANCE_SUMMARY.json")
            check(epBundle.includedFiles.contains { $0.name == "06_DESIGN_LOG.md" }, "EPANET AI bundle includes 06_DESIGN_LOG.md")
            check(epBundle.promptMarkdown.contains("Check peak velocities"), "EPANET AI instructions include engineer prompt")

            let swBundle = try packager.packageSWMM(model: swRun1.model, results: swRun1.results, options: aiOpts, designResult: swRun1)
            check(swBundle.zipData.prefix(4) == Data([0x50, 0x4B, 0x03, 0x04]), "SWMM AI bundle has valid PKZIP local header")
            check(swBundle.zipData.range(of: Data([0x50, 0x4B, 0x01, 0x02])) != nil, "SWMM AI bundle has valid PKZIP central directory")
            check(swBundle.zipData.range(of: Data([0x50, 0x4B, 0x05, 0x06])) != nil, "SWMM AI bundle has valid PKZIP EOCD")
            check(swBundle.includedFiles.count == 8, "SWMM AI bundle includes all 8 files including 05_COMPLIANCE_SUMMARY.json & 06_DESIGN_LOG.md (got \(swBundle.includedFiles.count))")
            check(swBundle.includedFiles.contains { $0.name == "05_COMPLIANCE_SUMMARY.json" }, "SWMM AI bundle includes 05_COMPLIANCE_SUMMARY.json")
            check(swBundle.includedFiles.contains { $0.name == "06_DESIGN_LOG.md" }, "SWMM AI bundle includes 06_DESIGN_LOG.md")
            check(swBundle.promptMarkdown.contains("# Scope limits"), "SWMM AI instructions include # Scope limits")
            check(!swRun1.model.junctions.contains { $0.id.hasPrefix("DM-") }, "SWMM Auto-Design produces zero dummy DM-* nodes")
            check(swRun1.model.junctions.contains { $0.id.hasPrefix("MH-") }, "SWMM Auto-Design inserts real MH-* manholes on >50 m reaches")
            check(swRun1.model.junctions.allSatisfy { $0.maxDepth <= 8.05 }, "SWMM Auto-Design respects 8 m max manhole depth cap")
            print("   -> AI Export .zip OK (EP zip=\(epBundle.zipData.count)B, SW zip=\(swBundle.zipData.count)B)")
        } catch {
            check(false, "AI Export Packager threw error: \(error)")
        }

        // 18e. MapAPIConfiguration provider toggling & defaults
        var apiCfg = MapAPIConfiguration()
        check(!apiCfg.hasGoogleKey && !apiCfg.effectiveUsesGoogleElevation, "Default MapAPIConfiguration uses free OSM & Open-Meteo")
        check(apiCfg.activeSummary.contains("Free OSM") && apiCfg.activeSummary.contains("Open-Meteo"), "Default summary shows Free OSM & Open-Meteo")
        let dummyToken = String(repeating: "x", count: 8)
        apiCfg.googleMapsAPIKey = dummyToken
        check(apiCfg.hasGoogleKey && apiCfg.effectiveUsesGoogleElevation && apiCfg.activeSummary.contains("Google Elevation API"), "Adding Google Maps key activates Google Maps Elevation API in Auto mode")
        apiCfg.overpassMode = .customOverpass
        apiCfg.customOverpassURL = "https://localhost/api/interpreter"
        check(apiCfg.activeSummary.contains("Custom Overpass"), "Custom Overpass endpoint activates cleanly")

        // 18f. NetworkReviewer catches duplicate IDs (SWMM Error 207) and SWMMINPCodec never duplicates [REPORT]
        let corruptReview = NetworkReviewer().review(swmmModel: corruptedSW)
        check(corruptReview.issues.contains { $0.title.contains("Duplicate node ID DM-1") }, "NetworkReviewer caught duplicate SWMM node ID DM-1")
        check(corruptReview.issues.contains { $0.title.contains("Duplicate link ID C-1-2") }, "NetworkReviewer caught duplicate SWMM link ID C-1-2")

        let codec = SWMMINPCodec()
        let ser1 = codec.serialize(healedSW.model)
        let reparsed1 = codec.parse(text: ser1)
        let ser2 = codec.serialize(reparsed1)
        let reportCount = ser2.components(separatedBy: "[REPORT]").count - 1
        check(reportCount == 1, "SWMMINPCodec round-trip emits exactly 1 [REPORT] section (got \(reportCount))")

        // 18g. Part D Self-Tests (1–9): Ground Profile Fit, Interpolation, Infeasible Reach, Guards, Consistency, Warnings, Whole-Metre Ground & Peak Export
        print("18g. Running Part D Sewer Auto-Design & AI Bundle Self-Tests (1–9)...")

        // D1: Length-weighted L2 monotone ground fit + terrain jump suspect detection
        let rawProfile: [String: Double] = ["N1": 100.0, "N2": 102.0, "N3": 99.0, "N4": 103.5, "N5": 95.0]
        let pathEdges: [(from: String, to: String, length: Double)] = [
            ("N1", "N2", 50.0), ("N2", "N3", 50.0), ("N3", "N4", 50.0), ("N4", "N5", 50.0)
        ]
        let fit = NetworkAutoDesigner.fitMonotoneGroundProfile(
            rawGround: rawProfile,
            conduits: pathEdges,
            topoOrder: ["N1", "N2", "N3", "N4", "N5"]
        )
        check(pathEdges.allSatisfy { (fit.groundDesign[$0.from] ?? 0) >= (fit.groundDesign[$0.to] ?? 0) - 1e-6 },
              "D1: Monotone groundDesign satisfies g[u] >= g[v] on every conduit")
        check(fit.deviations.contains { $0.isTerrainJumpSuspect }, "D1: Terrain jump (>3 m) flagged as suspect")

        // D2: Inserted-manhole linear interpolation along monotone groundDesign (0 uphill sub-segments)
        var longReach = SWMMModel()
        longReach.options.flowUnits = .lps
        longReach.elevationSource = "Open-Meteo Copernicus GLO-90"
        longReach.elevationResolutionMeters = 90.0
        longReach.junctions = [
            SWMMJunction(id: "J-1", x: 0, y: 0, invertElev: 100.0, maxDepth: 2.5, baseInflow: 10.0, groundRaw: 102.5),
            SWMMJunction(id: "J-2", x: 140, y: 0, invertElev: 101.0, maxDepth: 2.5, baseInflow: 10.0, groundRaw: 103.5),
            SWMMJunction(id: "J-3", x: 280, y: 0, invertElev: 96.0, maxDepth: 2.5, baseInflow: 10.0, groundRaw: 98.5)
        ]
        longReach.outfalls = [SWMMOutfall(id: "OF-1", x: 300, y: 0, invertElev: 95.0, outfallType: .free, groundRaw: 97.5)]
        longReach.conduits = [
            SWMMConduit(id: "C-1", fromNode: "J-1", toNode: "J-2", length: 140, roughness: 0.013, geom1: 0.2),
            SWMMConduit(id: "C-2", fromNode: "J-2", toNode: "J-3", length: 140, roughness: 0.013, geom1: 0.2),
            SWMMConduit(id: "C-OUT", fromNode: "J-3", toNode: "OF-1", length: 20, roughness: 0.013, geom1: 0.3)
        ]
        let d2Res = designer.autoDesignSWMM(model: longReach, standard: .ilbank)
        let d2Comp = NetworkReviewer().reviewSWMMCompliance(model: d2Res.model, results: d2Res.results, standard: .ilbank, designResult: d2Res)
        check(d2Res.manholesInserted > 0, "D2: Inserted spacing manholes on 140 m reaches (\(d2Res.manholesInserted) inserted)")
        check(d2Comp.uphillByDesignGroundConduitIDs.isEmpty, "D2: 0 uphill-by-design-ground conduits after monotone fit & interpolation")
        check(d2Comp.subSegmentGroundNoiseConduitIDs.isEmpty, "D2: 0 uphill sub-segments on inserted MH-* manholes")
        check(d2Res.model.junctions.first(where: { $0.id == "J-2" })?.groundRaw == 103.5, "D2: Original groundRaw preserved untouched")

        // D3 & D4: Flat long network exceeding 8 m depth cap -> 0 adverse conduits, <= 8.0 m depth, infeasible reach recorded & NEVER upsized
        var flatLong = SWMMModel()
        flatLong.options.flowUnits = .lps
        flatLong.elevationSource = "Open-Meteo Copernicus GLO-90"
        flatLong.elevationResolutionMeters = 90.0
        for i in 1...12 {
            flatLong.junctions.append(SWMMJunction(
                id: "J-\(i)", x: Double(i * 200), y: 0,
                invertElev: 97.5, maxDepth: 2.5, baseInflow: 15.0, groundRaw: 100.0
            ))
        }
        flatLong.outfalls = [SWMMOutfall(id: "OF-1", x: 2600, y: 0, invertElev: 97.0, outfallType: .free, groundRaw: 100.0)]
        for i in 1...11 {
            flatLong.conduits.append(SWMMConduit(id: "C-\(i)", fromNode: "J-\(i)", toNode: "J-\(i + 1)", length: 200, roughness: 0.013, geom1: 0.2))
        }
        flatLong.conduits.append(SWMMConduit(id: "C-OUT", fromNode: "J-12", toNode: "OF-1", length: 20, roughness: 0.013, geom1: 0.3))
        let d3Res = designer.autoDesignSWMM(model: flatLong, standard: .ilbank)
        let d3Comp = NetworkReviewer().reviewSWMMCompliance(model: d3Res.model, results: d3Res.results, standard: .ilbank, designResult: d3Res)
        check(d3Res.results.succeeded, "D3: Flat long depth-capped network converged cleanly")
        check(d3Comp.adverseSlopeConduitIDs.isEmpty, "D3: 0 adverse conduits even when 8 m depth cap is hit (got \(d3Comp.adverseSlopeConduitIDs.count))")
        check(d3Res.model.junctions.allSatisfy { $0.maxDepth <= 8.01 }, "D3: All manholes strictly <= 8.0 m depth cap")
        check(!d3Res.infeasibleReaches.isEmpty, "D3: Recorded infeasible reaches when depth cap exceeded (\(d3Res.infeasibleReaches.count) reach(es))")
        let infIDs = d3Res.infeasibleConduitIDs
        check(d3Res.upsizeLog.allSatisfy { !infIDs.contains($0.conduitID) || $0.rule.contains("Minimum diameter") },
              "D4: Infeasible reaches were never hydraulically upsized")
        check(d3Res.upsizeLog.allSatisfy { $0.slope >= 0 }, "D4: No adverse reach ever appeared in upsizeLog")

        // D5 & D6: Single source of truth (popup == CSV == BOQ == JSON) & MaxDepth == groundDesign - invert
        let d5Bundle = try! packager.packageSWMM(model: d3Res.model, results: d3Res.results, options: aiOpts, designResult: d3Res)
        let boqText = String(data: d5Bundle.zipData, encoding: .isoLatin1) ?? ""
        check(boqText.contains("Recomputed from exported model at"), "D6: 04_STANDARDS_AND_BOQ.md includes recomputed timestamp header")
        check(d3Res.model.junctions.allSatisfy { abs(($0.invertElev + $0.maxDepth) - $0.effectiveGroundDesign) <= 0.02 },
              "D6: Every manhole satisfies InvertElev + MaxDepth == GroundDesign (no stale MaxDepth)")
        let expectedCost = PipeUnitCostCatalog().estimateSWMMCost(model: d3Res.model).totalCostUSD
        check(abs(d3Res.estimatedCostUSD - expectedCost) < 1.0, "D5: Auto-Design cost matches freshly recomputed BOQ cost")
        check(d3Comp.upsizeLog.count == d3Res.conduitsUpsized, "D5: Compliance JSON upsizeLog count matches Auto-Design popup count")

        // D7: SWMM report WARNING lines merged into NetworkReviewReport
        let fakeWarnResults = SWMMSimulationResults(
            periodCount: 1, reportStepSeconds: 900,
            nodeIDs: ["J-1"], linkIDs: ["C-1"],
            nodeDepth: [[0.5]], nodeHead: [[100.5]], nodeInflow: [[1.0]], nodeFlooding: [[0.0]],
            linkFlow: [[1.0]], linkDepth: [[0.2]], linkVelocity: [[0.8]], linkCapacity: [[0.3]],
            flowRoutingErrorPct: 0.1,
            statusReport: "  WARNING 08: elevation drop exceeds length for Conduit C-37\n  WARNING 04: minimum elevation drop used for Conduit C-12",
            warningsCount: 2, errorMessage: nil, succeeded: true
        )
        let warnReview = NetworkReviewer().review(swmmModel: d2Res.model, results: fakeWarnResults, standard: .ilbank)
        check(warnReview.issues.contains { $0.detail.contains("WARNING 08") }, "D7: SWMM WARNING 08 merged into NetworkReviewReport")
        check(warnReview.issues.contains { $0.detail.contains("WARNING 04") }, "D7: SWMM WARNING 04 merged into NetworkReviewReport")

        // D8: Whole-metre resolution flag evaluates GROUND LEVELS, not inverts
        var wholeGroundModel = SWMMModel()
        wholeGroundModel.junctions = [
            SWMMJunction(id: "J-1", invertElev: 97.53, maxDepth: 2.47, groundRaw: 100.0),
            SWMMJunction(id: "J-2", invertElev: 96.21, maxDepth: 2.79, groundRaw: 99.0)
        ]
        let wholeCheck = NetworkReviewer().reviewSWMMCompliance(model: wholeGroundModel, results: nil)
        check(wholeCheck.isWholeMeterElevationResolution, "D8: Whole-metre ground with fractional inverts is flagged TRUE")
        wholeGroundModel.junctions[0].groundRaw = 100.37
        let fracCheck = NetworkReviewer().reviewSWMMCompliance(model: wholeGroundModel, results: nil)
        check(!fracCheck.isWholeMeterElevationResolution, "D8: Sub-metre ground is flagged FALSE")

        // D9: Peak-over-run CSV columns, ReverseFlowFlag, and trimmed 02_SIMULATION_REPORT.md
        check(boqText.contains("GroundRaw,GroundDesign,RimElev,ElevSource"), "D9: CSV includes GroundRaw, GroundDesign, RimElev, ElevSource")
        check(boqText.contains("PeakDepth,SimHead,SimFlooding,PeakFlooding,FloodVolume"), "D9: CSV includes PeakDepth, PeakFlooding, FloodVolume")
        check(boqText.contains("PeakVelocity,MinVelocity,SimFullness,PeakFullness,ReverseFlowFlag"), "D9: CSV includes PeakVelocity, MinVelocity, PeakFullness, ReverseFlowFlag")
        check(!boqText.contains("<<< Node "), "D9: 02_SIMULATION_REPORT.md omits per-period node tables")

        // Synthetic Before/After Fixture Benchmark
        let beforeSim = SWMMEngine().run(model: flatLong)
        let beforeComp = NetworkReviewer().reviewSWMMCompliance(model: flatLong, results: beforeSim, standard: .ilbank)
        let beforeCost = PipeUnitCostCatalog().estimateSWMMCost(model: flatLong)
        print(String(format: "   -> Benchmark Before: %d MH, %d conduits, %d adverse, %d uphill, maxDepth=%.2fm, Est=$%.0f",
                     beforeComp.manholeCount, beforeComp.conduitCount, beforeComp.adverseSlopeConduitIDs.count,
                     beforeComp.uphillConduitIDs.count, beforeComp.maxManholeDepthMeters, beforeCost.totalCostUSD))
        print(String(format: "   -> Benchmark After:  %d MH, %d conduits, %d adverse, %d uphill(design), %d infeasible, maxDepth=%.2fm, Vmax=%.2fm/s, max d/D=%.2f, Est=$%.0f",
                     d3Comp.manholeCount, d3Comp.conduitCount, d3Comp.adverseSlopeConduitIDs.count,
                     d3Comp.uphillByDesignGroundConduitIDs.count, d3Res.infeasibleReaches.count,
                     d3Comp.maxManholeDepthMeters, d3Res.maxVelocity, d3Res.maxFullness, d3Res.estimatedCostUSD))

        // 18h. Round-2 Brief Self-Tests (T1–T7)
        print("18h. Running Round-2 Sewer Auto-Design & AI Export Self-Tests (T1–T7)...")

        // T1: Get Altitudes after Auto-Design guard (isDesignedSWMMModel, block, updateOriginalAndInterpolate, resetAndRedesign)
        let t1Designed = d2Res.model
        check(ElevationService.isDesignedSWMMModel(t1Designed), "T1: Designed SWMM model detected by isDesignedSWMMModel")
        let t1SampleElevs: [String: Double] = Dictionary(uniqueKeysWithValues: t1Designed.junctions.map { ($0.id, $0.effectiveGroundRaw + 1.0) })
        let t1Blocked = ElevationService.applyFetchedSWMMElevations(
            to: t1Designed,
            fetchedGroundByNode: t1SampleElevs,
            sourceName: "Test DEM",
            resolutionMeters: 30.0,
            hasDesignResult: true,
            policy: .block
        )
        check(t1Blocked.wasBlocked && t1Blocked.model.junctions == t1Designed.junctions, "T1: .block policy preserves graded inverts and ground untouched")

        let origInvertsBefore = Dictionary(uniqueKeysWithValues: t1Designed.junctions.map { ($0.id, $0.invertElev) })
        let t1Interp = ElevationService.applyFetchedSWMMElevations(
            to: t1Designed,
            fetchedGroundByNode: t1SampleElevs,
            sourceName: "Test DEM",
            resolutionMeters: 30.0,
            hasDesignResult: true,
            policy: .updateOriginalAndInterpolate
        )
        check(!t1Interp.wasBlocked && t1Interp.model.elevationSource == "Test DEM",
              "T1: .updateOriginalAndInterpolate updates elevation source and original nodes")
        check(t1Interp.model.junctions.allSatisfy { abs($0.invertElev - (origInvertsBefore[$0.id] ?? $0.invertElev)) < 1e-6 },
              "T1: .updateOriginalAndInterpolate preserves graded inverts without resetting to uniform 2.5 m burial")
        let t1Redesign = ElevationService.applyFetchedSWMMElevations(
            to: t1Designed,
            fetchedGroundByNode: t1SampleElevs,
            sourceName: "Test DEM",
            resolutionMeters: 30.0,
            hasDesignResult: true,
            policy: .resetAndRedesign,
            standard: .ilbank
        )
        check(!t1Redesign.wasBlocked && (t1Redesign.designResult?.results.succeeded ?? false),
              "T1: .resetAndRedesign re-runs Auto-Design automatically after fetching altitudes")

        // T2: Ground-fit deviation guard (maxSilentGroundFitDeviation nil -> all deviated nodes reviewRequired; pipeAboveRawTerrain flagged)
        var t2Criteria = DesignStandard.ilbank.criteria
        check(t2Criteria.maxSilentGroundFitDeviation == nil, "T2: maxSilentGroundFitDeviation defaults to nil (no invented default)")
        let t2ResNil = designer.autoDesignSWMM(model: longReach, criteria: t2Criteria)
        check(!t2ResNil.groundFitDeviations.isEmpty && t2ResNil.groundFitDeviations.allSatisfy { $0.reviewRequired || abs($0.delta) <= 0.005 },
              "T2: With nil threshold, every deviated node is marked reviewRequired")
        t2Criteria.maxSilentGroundFitDeviation = 100.0
        let t2ResHigh = designer.autoDesignSWMM(model: longReach, criteria: t2Criteria)
        check(t2ResHigh.groundFitDeviations.allSatisfy { !$0.reviewRequired || $0.pipeAboveRawTerrain },
              "T2: With explicit threshold > max delta, non-above-terrain deviations are not marked reviewRequired")

        var t2Ridge = SWMMModel()
        t2Ridge.options.flowUnits = .lps
        t2Ridge.junctions = [
            SWMMJunction(id: "J-1", x: 0, y: 0, invertElev: 97.5, maxDepth: 2.5, baseInflow: 10.0, groundRaw: 100.0),
            SWMMJunction(id: "J-2", x: 40, y: 0, invertElev: 112.5, maxDepth: 2.5, baseInflow: 10.0, groundRaw: 115.0)
        ]
        t2Ridge.outfalls = [SWMMOutfall(id: "OF-1", x: 80, y: 0, invertElev: 110.0, outfallType: .free, groundRaw: 115.0)]
        t2Ridge.conduits = [
            SWMMConduit(id: "C-1", fromNode: "J-1", toNode: "J-2", length: 40, roughness: 0.013, geom1: 0.2),
            SWMMConduit(id: "C-OUT", fromNode: "J-2", toNode: "OF-1", length: 40, roughness: 0.013, geom1: 0.3)
        ]
        let t2RidgeRes = designer.autoDesignSWMM(model: t2Ridge, standard: .ilbank)
        let t2RidgeComp = NetworkReviewer().reviewSWMMCompliance(model: t2RidgeRes.model, results: t2RidgeRes.results, standard: .ilbank, designResult: t2RidgeRes)
        check(t2RidgeComp.pipeAboveRawTerrainCount > 0 && t2RidgeComp.groundFitReviewRequiredCount > 0,
              "T2: Pipe invert above raw terrain is flagged in SWMMComplianceReport (\(t2RidgeComp.pipeAboveRawTerrainCount) node(s))")
        let t2Bundle = try! packager.packageSWMM(model: t2RidgeRes.model, results: t2RidgeRes.results, options: aiOpts, designResult: t2RidgeRes)
        let t2Text = String(data: t2Bundle.zipData, encoding: .isoLatin1) ?? ""
        check(t2Text.contains("Pipe Above Raw Terrain") && t2Text.contains("review required"),
              "T2: 06_DESIGN_LOG.md includes Pipe Above Raw Terrain and review required columns")

        // T3: Raw-ground climbing metric, basin detection with 4 engineer options, and terrain-first orientation
        var t3BasinModel = SWMMModel()
        t3BasinModel.options.flowUnits = .lps
        t3BasinModel.junctions = [
            SWMMJunction(id: "J-HIGH", x: 0, y: 0, invertElev: 107.5, maxDepth: 2.5, baseInflow: 10.0, groundRaw: 110.0),
            SWMMJunction(id: "J-BASIN", x: 40, y: 0, invertElev: 97.5, maxDepth: 2.5, baseInflow: 10.0, groundRaw: 100.0),
            SWMMJunction(id: "J-RIDGE", x: 80, y: 0, invertElev: 103.5, maxDepth: 2.5, baseInflow: 10.0, groundRaw: 106.0)
        ]
        t3BasinModel.outfalls = [SWMMOutfall(id: "OF-1", x: 120, y: 0, invertElev: 100.0, outfallType: .free, groundRaw: 104.0)]
        t3BasinModel.conduits = [
            SWMMConduit(id: "C-1", fromNode: "J-HIGH", toNode: "J-BASIN", length: 40, roughness: 0.013, geom1: 0.2),
            SWMMConduit(id: "C-2", fromNode: "J-BASIN", toNode: "J-RIDGE", length: 40, roughness: 0.013, geom1: 0.2),
            SWMMConduit(id: "C-OUT", fromNode: "J-RIDGE", toNode: "OF-1", length: 40, roughness: 0.013, geom1: 0.3)
        ]
        let t3Analysis = NetworkReviewer.analyzeRawTerrainOrientation(model: t3BasinModel)
        check(t3Analysis.basins.contains { $0.nodeID == "J-BASIN" && $0.options.count == 4 },
              "T3: Basin detection identifies J-BASIN with 4 engineer options")
        check(t3Analysis.climbingConduitIDs == ["C-2"] && abs(t3Analysis.climbingLengthMeters - 40.0) < 0.1 && t3Analysis.climbPaths.count == 1,
              "T3: Raw-ground climbing metric identifies C-2 (40.0 m across 1 path)")

        // T4: Design log consistency check fails on mismatch; truthful min-slope text when flat/adverse exists
        let t4Design = swRun1
        let t4Consistent = try? packager.packageSWMM(model: t4Design.model, results: t4Design.results, options: aiOpts, designResult: t4Design)
        check(t4Consistent != nil, "T4: Consistent final-model design log passes AIExportPackager validation")
        var t4TamperedModel = t4Design.model
        if let loggedID = t4Design.upsizeLog.first?.conduitID,
           let idx = t4TamperedModel.conduits.firstIndex(where: { $0.id == loggedID }) {
            t4TamperedModel.conduits[idx].geom1 += 0.2
            var threwMismatch = false
            do {
                _ = try packager.packageSWMM(model: t4TamperedModel, results: t4Design.results, options: aiOpts, designResult: t4Design)
            } catch AIExportError.designLogConsistencyMismatch {
                threwMismatch = true
            } catch {}
            check(threwMismatch, "T4: AIExportPackager throws designLogConsistencyMismatch when logged diameter != final model/CSV")
        }
        var t4FlatModel = SWMMModel()
        t4FlatModel.options.flowUnits = .lps
        t4FlatModel.junctions = [
            SWMMJunction(id: "J-1", x: 0, y: 0, invertElev: 100.0, maxDepth: 2.5, baseInflow: 5.0, groundRaw: 102.5),
            SWMMJunction(id: "J-2", x: 50, y: 0, invertElev: 100.0, maxDepth: 2.5, baseInflow: 5.0, groundRaw: 102.5)
        ]
        t4FlatModel.outfalls = [SWMMOutfall(id: "OF-1", x: 70, y: 0, invertElev: 99.5, outfallType: .free, groundRaw: 102.0)]
        t4FlatModel.conduits = [
            SWMMConduit(id: "C-1", fromNode: "J-1", toNode: "J-2", length: 50, roughness: 0.013, geom1: 0.3),
            SWMMConduit(id: "C-OUT", fromNode: "J-2", toNode: "OF-1", length: 20, roughness: 0.013, geom1: 0.3)
        ]
        let t4FlatBundle = try! packager.packageSWMM(model: t4FlatModel, results: nil, options: aiOpts, designResult: nil)
        let t4FlatText = String(data: t4FlatBundle.zipData, encoding: .isoLatin1) ?? ""
        check(t4FlatText.contains("All Reaches Satisfied Minimum Slope**: NO") && !t4FlatText.contains("None — all reaches satisfied minimum slope"),
              "T4: 06_DESIGN_LOG.md reports minimum slope NOT satisfied when flat/adverse reaches remain")

        // T5: Flat whole-metre plateau regrade (uniform 2.5 m burial like post-Get-Altitudes) grades to >= minS with 0 flat conduits
        var t5Plateau = SWMMModel()
        t5Plateau.options.flowUnits = .lps
        for i in 1...6 {
            t5Plateau.junctions.append(SWMMJunction(
                id: "J-\(i)", x: Double(i * 40), y: 0,
                invertElev: 97.5, maxDepth: 2.5, baseInflow: 10.0, groundRaw: 100.0
            ))
        }
        t5Plateau.outfalls = [SWMMOutfall(id: "OF-1", x: 280, y: 0, invertElev: 97.5, outfallType: .free, groundRaw: 100.0)]
        for i in 1...5 {
            t5Plateau.conduits.append(SWMMConduit(id: "C-\(i)", fromNode: "J-\(i)", toNode: "J-\(i + 1)", length: 40, roughness: 0.013, geom1: 0.3))
        }
        t5Plateau.conduits.append(SWMMConduit(id: "C-OUT", fromNode: "J-6", toNode: "OF-1", length: 20, roughness: 0.013, geom1: 0.3))
        let t5Res = designer.autoDesignSWMM(model: t5Plateau, standard: .ilbank)
        let t5Comp = NetworkReviewer().reviewSWMMCompliance(model: t5Res.model, results: t5Res.results, standard: .ilbank, designResult: t5Res)
        check(t5Res.results.succeeded && t5Comp.flatSlopeConduitIDs.isEmpty && t5Comp.adverseSlopeConduitIDs.isEmpty,
              "T5: Flat whole-metre plateau regrades to >= minS with 0 flat and 0 adverse conduits")

        // T6: Steep reach warning severity (never INFO-only) & pipe crown cover check
        var t6Steep = SWMMModel()
        t6Steep.options.flowUnits = .lps
        t6Steep.junctions = [
            SWMMJunction(id: "J-1", x: 0, y: 0, invertElev: 100.0, maxDepth: 2.5, baseInflow: 5.0, groundRaw: 102.5),
            SWMMJunction(id: "J-2", x: 10, y: 0, invertElev: 96.0, maxDepth: 2.5, baseInflow: 5.0, groundRaw: 98.5)
        ]
        t6Steep.outfalls = [SWMMOutfall(id: "OF-1", x: 30, y: 0, invertElev: 95.5, outfallType: .free, groundRaw: 98.0)]
        t6Steep.conduits = [
            SWMMConduit(id: "C-STEEP", fromNode: "J-1", toNode: "J-2", length: 10.7, roughness: 0.013, inOffset: 0.0, outOffset: 1.5, geom1: 0.3),
            SWMMConduit(id: "C-OUT", fromNode: "J-2", toNode: "OF-1", length: 20.0, roughness: 0.013, geom1: 0.3)
        ]
        let t6Rev = NetworkReviewer().review(swmmModel: t6Steep, results: nil, standard: .ilbank)
        let t6Comp = NetworkReviewer().reviewSWMMCompliance(model: t6Steep, results: nil, standard: .ilbank)
        check(t6Rev.issues.contains { $0.title.contains("Steep slope on conduit C-STEEP") && $0.severity == .warning },
              "T6: Steep slope (>15%) is reported as .warning (never .info)")
        check(t6Comp.shallowPipeCoverConduitIDs.contains("C-STEEP"),
              "T6: Shallow pipe crown cover from outOffset (2.5 - 1.5 - 0.3 = 0.7 m < 1.5 m) is flagged in shallowPipeCoverConduitIDs")

        // T7: Oversized-for-flow finding states working minimum Ø300 vs standard Dmin 200 mm; Dmin stays 200 mm
        check(DesignStandard.ilbank.criteria.minSewerMainMM == 200.0, "T7: İLBANK standard minSewerMainMM remains 200 mm")
        var t7LowFlow = SWMMModel()
        t7LowFlow.options.flowUnits = .lps
        t7LowFlow.junctions = [
            SWMMJunction(id: "J-1", x: 0, y: 0, invertElev: 100.0, maxDepth: 2.5, baseInflow: 0.5, groundRaw: 102.5),
            SWMMJunction(id: "J-2", x: 40, y: 0, invertElev: 99.6, maxDepth: 2.5, baseInflow: 0.5, groundRaw: 102.1)
        ]
        t7LowFlow.outfalls = [SWMMOutfall(id: "OF-1", x: 60, y: 0, invertElev: 99.4, outfallType: .free, groundRaw: 101.9)]
        t7LowFlow.conduits = [
            SWMMConduit(id: "C-1", fromNode: "J-1", toNode: "J-2", length: 40, roughness: 0.013, geom1: 0.3),
            SWMMConduit(id: "C-OUT", fromNode: "J-2", toNode: "OF-1", length: 20, roughness: 0.013, geom1: 0.3)
        ]
        let t7Sim = SWMMEngine().run(model: t7LowFlow)
        let t7Rev = NetworkReviewer().review(swmmModel: t7LowFlow, results: t7Sim, standard: .ilbank)
        let t7Oversized = t7Rev.issues.first { $0.title.contains("Oversized-for-flow") }
        check(t7Oversized != nil && (t7Oversized?.detail.contains("Ø300 mm") ?? false) && (t7Oversized?.detail.contains("200 mm") ?? false),
              "T7: Oversized-for-flow finding explains working minimum Ø300 mm vs standard Dmin 200 mm")

        // 18i. EPANET Pressurized-Water Engineering Self-Tests (E1–E5)
        print("18i. Running EPANET Pressurized-Water Self-Tests (E1–E5)...")

        // E1: US Customary (GPM / psi / ft) unit fidelity — psi != ft, PRV setting in psi, reservoir head lift in ft
        var epUS = NetworkModel()
        epUS.hydraulics.flowUnits = .gpm
        epUS.hydraulics.headlossFormula = .hw
        epUS.reservoirs = [Reservoir(id: "R-1", x: 0, y: 0, totalHead: 550.0)]
        epUS.junctions = [
            Junction(id: "J-1", x: 500, y: 0, elevation: 400.0, baseDemand: 150.0),
            Junction(id: "J-LOW", x: 1000, y: 0, elevation: 150.0, baseDemand: 200.0)
        ]
        epUS.pipes = [
            Pipe(id: "P-1", startNode: "R-1", endNode: "J-1", length: 500, diameter: 8, roughness: 130),
            Pipe(id: "P-2", startNode: "J-1", endNode: "J-LOW", length: 500, diameter: 8, roughness: 130)
        ]
        let e1Res = designer.autoDesignEPANET(model: epUS, standard: .awwa)
        check(e1Res.results.succeeded, "E1: US Customary (GPM/psi/ft) EPANET Auto-Design converged")
        check(e1Res.prvsAdded >= 1, "E1: US Customary high-pressure valley (>80 psi) triggered PRV placement")
        if let prv = e1Res.model.valves.first(where: { $0.valveType == .prv }), let settingVal = Double(prv.setting) {
            // Mid-slope PRV vault setting is in psi (~14–80 psi), NOT ft (>100 ft), delivering ~60 psi at J-LOW
            check(settingVal >= 10.0 && settingVal <= 85.0, "E1: US Customary PRV setting is in psi (got \(String(format: "%.1f", settingVal)) psi, not ft)")
        }
        if let jLowP = e1Res.results.nodeValue(id: "J-LOW", parameter: .pressure, period: 0, model: e1Res.model) {
            check(jLowP >= 35.0 && jLowP <= 80.0, "E1: J-LOW valley pressure regulated into AWWA psi window (got \(String(format: "%.1f", jLowP)) psi)")
        }
        check(e1Res.maxPressure <= 85.0, "E1: US Customary max pressure reduced to compliant psi range (got \(String(format: "%.1f", e1Res.maxPressure)) psi)")

        // E2: EPANET Auto-Design idempotency & log reconciliation across standard switches
        let e2Run1 = designer.autoDesignEPANET(model: epRepeat, standard: .ilbank)
        let e2Run2 = designer.autoDesignEPANET(model: e2Run1.model, standard: .awwa)
        let e2Run3 = designer.autoDesignEPANET(model: e2Run2.model, standard: .ilbank)
        check(e2Run1.results.succeeded && e2Run2.results.succeeded && e2Run3.results.succeeded, "E2: Repeated EPANET Auto-Design (İLBANK -> AWWA -> İLBANK) all converged")
        check(e2Run3.model.valves.count == e2Run1.model.valves.count, "E2: Idempotent PRV count across standard switches (\(e2Run3.model.valves.count) == \(e2Run1.model.valves.count))")
        check(e2Run3.model.pumps.count == e2Run1.model.pumps.count, "E2: Idempotent booster pump count across standard switches (\(e2Run3.model.pumps.count) == \(e2Run1.model.pumps.count))")
        check(e2Run1.upsizeLog.allSatisfy { entry in
            e2Run1.model.pipes.first(where: { $0.id == entry.pipeID }).map { abs($0.diameter - entry.newDiameter) < 0.05 } ?? false
        }, "E2: Every upsizeLog entry matches final model pipe diameter")

        // E3: EPANET post-design Get Altitudes guard (block, preserve HGL/towers/vaults, resetAndRedesign)
        var e3Model = e2Run1.model
        e3Model.tanks.append(Tank(id: "T-TOWER", x: 200, y: 100, elevation: 185.0, initLevel: 5, minLevel: 1, maxLevel: 10, diameter: 15))
        check(ElevationService.isDesignedEPANETModel(e3Model), "E3: Designed EPANET model detected by isDesignedEPANETModel")
        let fakeDEM: [String: Double] = [
            "R-SRC": 120.0,
            "T-TOWER": 130.0,
            "J-1": 136.5,
            "J-2": 121.5,
            "J-VAL": 66.5
        ]
        let e3Blocked = ElevationService.applyFetchedEPANETElevations(
            to: e3Model, fetchedGroundByNode: fakeDEM, sourceName: "Test DEM", resolutionMeters: 30.0,
            hasDesignResult: true, policy: .block
        )
        check(e3Blocked.wasBlocked && e3Blocked.model.junctions == e3Model.junctions, "E3: .block preserves EPANET design untouched")
        let origResHead = e3Model.reservoirs.first?.totalHead ?? 0
        let e3Preserve = ElevationService.applyFetchedEPANETElevations(
            to: e3Model, fetchedGroundByNode: fakeDEM, sourceName: "Test DEM", resolutionMeters: 30.0,
            hasDesignResult: true, policy: .updateJunctionsPreserveHGL
        )
        check(!e3Preserve.wasBlocked, "E3: .updateJunctionsPreserveHGL succeeds")
        check(abs((e3Preserve.model.reservoirs.first?.totalHead ?? 0) - origResHead) < 1e-6, "E3: Reservoir totalHead HGL preserved (never dropped to 120 m bare ground)")
        check(abs((e3Preserve.model.tanks.first(where: { $0.id == "T-TOWER" })?.elevation ?? 0) - 185.0) < 1e-6, "E3: Elevated tank tower elevation (185 m) preserved above 130 m ground")
        check(abs((e3Preserve.model.junctions.first(where: { $0.id == "J-1" })?.elevation ?? 0) - 136.5) < 1e-6, "E3: Regular demand junction J-1 updated to 136.5 m")
        let e3Redesign = ElevationService.applyFetchedEPANETElevations(
            to: e3Model, fetchedGroundByNode: fakeDEM, sourceName: "Test DEM", resolutionMeters: 30.0,
            hasDesignResult: true, policy: .resetAndRedesign, standard: .ilbank
        )
        check(!e3Redesign.wasBlocked && (e3Redesign.designResult?.results.succeeded ?? false), "E3: .resetAndRedesign cleanly re-runs EPANET Auto-Design")

        // E4: EPANET Error 220 valve topology check + post-simulation EPS compliance audit
        var e4Bad = NetworkModel()
        e4Bad.hydraulics.flowUnits = .lps
        e4Bad.reservoirs = [Reservoir(id: "R-1", x: 0, y: 0, totalHead: 105.0)]
        e4Bad.junctions = [
            Junction(id: "J-HIGH", x: 100, y: 0, elevation: 120.0, baseDemand: 10.0),
            Junction(id: "J-LOW", x: 200, y: 0, elevation: 20.0, baseDemand: 10.0)
        ]
        e4Bad.valves = [Valve(id: "V-BAD", startNode: "R-1", endNode: "J-HIGH", diameter: 150, valveType: .prv, setting: "40")]
        e4Bad.pipes = [Pipe(id: "P-TINY", startNode: "J-HIGH", endNode: "J-LOW", length: 100, diameter: 50, roughness: 130)]
        let e4PreRev = NetworkReviewer().review(model: e4Bad, results: nil, standard: .ilbank)
        check(e4PreRev.issues.contains { $0.title.contains("Error 220") && $0.severity == .error }, "E4: NetworkReviewer catches EPANET Error 220 (valve directly connected to reservoir)")
        var e4SimModel = NetworkModel()
        e4SimModel.hydraulics.flowUnits = .lps
        e4SimModel.reservoirs = [Reservoir(id: "R-1", x: 0, y: 0, totalHead: 110.0)]
        e4SimModel.junctions = [
            Junction(id: "J-NEG", x: 100, y: 0, elevation: 125.0, baseDemand: 15.0),
            Junction(id: "J-OVER", x: 200, y: 0, elevation: 10.0, baseDemand: 15.0)
        ]
        e4SimModel.pipes = [
            Pipe(id: "P-1", startNode: "R-1", endNode: "J-NEG", length: 100, diameter: 50, roughness: 130),
            Pipe(id: "P-2", startNode: "R-1", endNode: "J-OVER", length: 100, diameter: 200, roughness: 130)
        ]
        let e4Sim = EpanetEngine().run(model: e4SimModel)
        let e4Comp = NetworkReviewer().reviewEPANETCompliance(model: e4SimModel, results: e4Sim, standard: .ilbank)
        let e4FullRev = NetworkReviewer().review(model: e4SimModel, results: e4Sim, standard: .ilbank)
        check(e4Comp.negativePressureNodeIDs.contains("J-NEG"), "E4: EPANET compliance flags negative pressure at J-NEG")
        check(e4Comp.highPressureNodeIDs.contains("J-OVER"), "E4: EPANET compliance flags over-pressure at J-OVER (>80 m)")
        check(e4Comp.undersizedMainPipeIDs.contains("P-1"), "E4: EPANET compliance flags undersized main P-1 (50 mm < 100 mm)")
        check(e4FullRev.issues.contains { $0.title.contains("Negative pressure") && $0.severity == .error }, "E4: Post-sim negative pressure surfaced in NetworkReviewReport")

        // E5: EPANET AI Export 8-file bundle, EPS peak CSV columns, BOQ timestamp, and design-log consistency guard
        let e5Bundle = try! packager.packageEPANET(model: e2Run1.model, results: e2Run1.results, options: aiOpts, designResult: e2Run1)
        let e5Text = String(data: e5Bundle.zipData, encoding: .isoLatin1) ?? ""
        check(e5Bundle.includedFiles.count == 8, "E5: EPANET AI bundle contains 8 files")
        check(e5Text.contains("MinPressure,MaxPressure") && e5Text.contains("PeakFlow,SimVelocity,PeakVelocity,SimUnitHeadloss,PeakUnitHeadloss"),
              "E5: EPANET CSV includes EPS min/max pressure & peak velocity/headloss columns")
        check(e5Text.contains("Recomputed from exported model at"), "E5: EPANET 04_STANDARDS_AND_BOQ.md includes recomputed timestamp")
        var e5Tampered = e2Run1.model
        if let logged = e2Run1.upsizeLog.first ?? e2Run1.downsizeLog.first,
           let idx = e5Tampered.pipes.firstIndex(where: { $0.id == logged.pipeID }) {
            e5Tampered.pipes[idx].diameter += 50.0
            var threwE5 = false
            do {
                _ = try packager.packageEPANET(model: e5Tampered, results: e2Run1.results, options: aiOpts, designResult: e2Run1)
            } catch AIExportError.designLogConsistencyMismatch {
                threwE5 = true
            } catch {}
            check(threwE5, "E5: EPANET AIExportPackager throws designLogConsistencyMismatch when logged pipe diameter != final model")
        }

        print("   -> Idempotency, Healing, Part D (1–9), Round-2 (T1–T7), EPANET (E1–E5), AI Export .zip & Map API Settings OK")
    }
}
