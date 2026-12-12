import Foundation
import SQLite3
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

        // 18j. SWMM Subcatchment Geometry, Simulation, DXF Export (UYU_SUBCATCHMENTS) & DXF Import Round-Trip (S1–S6)
        print("18j. Running SWMM Subcatchment & DXF Round-Trip Self-Tests (S1–S6)...")

        // S1: Subcatchment polygon geometry (Shoelace area, centroid, point-in-polygon, SI/US/WGS84, suggestedWidth)
        let sq100: [Point2D] = [
            Point2D(x: 0, y: 0), Point2D(x: 100, y: 0),
            Point2D(x: 100, y: 100), Point2D(x: 0, y: 100)
        ]
        check(abs(SWMMSubcatchment.polygonAreaSquareUnits(sq100) - 10_000.0) < 1e-6, "S1: Shoelace area of 100x100 square is 10,000 m²")
        check(abs(SWMMSubcatchment.computedArea(polygon: sq100, isSI: true, crs: .utm(zone: 36, northern: true)) - 1.0) < 1e-4, "S1: SI computedArea of 100x100 m is 1.0 ha")
        let sqAcre: [Point2D] = [
            Point2D(x: 0, y: 0), Point2D(x: 208.71032557, y: 0),
            Point2D(x: 208.71032557, y: 208.71032557), Point2D(x: 0, y: 208.71032557)
        ]
        check(abs(SWMMSubcatchment.computedArea(polygon: sqAcre, isSI: false, crs: nil) - 1.0) < 1e-3, "S1: US Customary computedArea of 43,560 ft² is 1.0 ac")
        let wgsSq: [Point2D] = [
            Point2D(x: 32.850, y: 39.920), Point2D(x: 32.851, y: 39.920),
            Point2D(x: 32.851, y: 39.921), Point2D(x: 32.850, y: 39.921)
        ]
        let wgsHa = SWMMSubcatchment.computedArea(polygon: wgsSq, isSI: true, crs: .wgs84)
        check(wgsHa > 0.7 && wgsHa < 1.3, "S1: WGS84 ~0.001°x0.001° polygon computes realistic ~0.95 ha (got \(String(format: "%.3f", wgsHa)) ha)")
        if let c = SWMMSubcatchment.polygonCentroid(sq100) {
            check(abs(c.x - 50.0) < 1e-6 && abs(c.y - 50.0) < 1e-6, "S1: Centroid of 100x100 square is (50, 50)")
        } else {
            check(false, "S1: polygonCentroid returned nil")
        }
        check(SWMMSubcatchment.pointInPolygon(Point2D(x: 50, y: 50), polygon: sq100), "S1: Point (50,50) is inside square")
        check(!SWMMSubcatchment.pointInPolygon(Point2D(x: 150, y: 50), polygon: sq100), "S1: Point (150,50) is outside square")
        check(abs(SWMMSubcatchment.suggestedWidth(areaInModelUnits: 1.0, isSI: true) - 100.0) < 0.1, "S1: Suggested width for 1.0 ha is 100.0 m")

        // S2: SWMMModel subcatchment CRUD, ensureDefaultRainGage, bounds, orphan outlet reassignment & NetworkReviewer check
        var scModel = SWMMModel()
        scModel.options.flowUnits = .lps
        scModel.options.routingModel = .dynwave
        scModel.junctions = [
            SWMMJunction(id: "MH-1", x: 50, y: 50, invertElev: 102.0, maxDepth: 3.0, baseInflow: 0.0),
            SWMMJunction(id: "MH-2", x: 150, y: 50, invertElev: 100.5, maxDepth: 3.0, baseInflow: 0.0)
        ]
        scModel.outfalls = [SWMMOutfall(id: "OF-1", x: 250, y: 50, invertElev: 99.0, outfallType: .free)]
        scModel.conduits = [
            SWMMConduit(id: "C-1", fromNode: "MH-1", toNode: "MH-2", length: 100, roughness: 0.013, geom1: 0.4),
            SWMMConduit(id: "C-2", fromNode: "MH-2", toNode: "OF-1", length: 100, roughness: 0.013, geom1: 0.4)
        ]
        let rgID = scModel.ensureDefaultRainGage()
        check(rgID == "RG-1" && scModel.rainGages.count == 1 && !scModel.timeSeries.isEmpty, "S2: ensureDefaultRainGage creates RG-1 and storm TimeSeries")
        let scID1 = scModel.nextID(for: .subcatchment)
        check(scID1 == "SC-1", "S2: nextID(.subcatchment) returns SC-1")
        scModel.subcatchments.append(SWMMSubcatchment(
            id: scID1, rainGage: rgID, outlet: "MH-1", area: 1.0, impervPct: 75.0, width: 100.0, slopePct: 2.0, polygon: sq100
        ))
        check(scModel.computedBounds.minX <= 0 && scModel.computedBounds.maxY >= 100, "S2: computedBounds expands to include subcatchment polygon")

        var orphanTest = scModel
        orphanTest.deleteElement(SWMMSelection(kind: .junction, id: "MH-1"))
        check(orphanTest.subcatchments.first?.outlet == "MH-2", "S2: Deleting outlet manhole MH-1 reassigns subcatchment to nearest node MH-2")

        var brokenSC = scModel
        brokenSC.subcatchments[0].outlet = "MISSING-NODE"
        let brokenRev = NetworkReviewer().review(swmmModel: brokenSC)
        check(brokenRev.issues.contains { $0.title.contains("Subcatchment SC-1 missing valid outlet") && $0.severity == .error },
              "S2: NetworkReviewer flags subcatchment with missing/invalid outlet")

        // S3: SWMMINPCodec round-trip + real SWMM 5.2.4 stormwater runoff simulation
        let scINP = codec.serialize(scModel)
        check(SWMMINPCodec.isSWMMINP(text: scINP) && scINP.contains("[SUBCATCHMENTS]") && scINP.contains("[Polygons]"),
              "S3: SWMMINPCodec serializes [SUBCATCHMENTS] and [Polygons]")
        let scReparsed = codec.parse(text: scINP)
        check(scReparsed.subcatchments.count == 1 && scReparsed.subcatchments[0].polygon.count == 4,
              "S3: SWMMINPCodec round-trips subcatchment and all 4 polygon vertices")
        let scSim = SWMMEngine().run(model: scReparsed)
        check(scSim.succeeded, "S3: SWMM 5.2.4 simulation with subcatchment & rain gage succeeded: \(scSim.errorMessage ?? "")")
        let peakStormFlow = (0..<max(1, scSim.periodCount)).compactMap { scSim.linkValue(id: "C-2", parameter: .flow, period: $0) }.max() ?? 0
        check(peakStormFlow > 1.0, "S3: Stormwater runoff from SC-1 produced non-zero conduit flow (peak C-2 flow = \(String(format: "%.2f", peakStormFlow)) L/s)")

        // S4: DXFExporter emits UYU_SUBCATCHMENTS, UYU_SUBCATCHMENT_OUTLETS, UYU_SUBCATCHMENT_LABELS & BOQ
        let dxfExp = DXFExporter()
        var dxfOpts = DXFExportOptions()
        dxfOpts.includeSubcatchments = true
        let dxfOut = dxfExp.exportSWMM(model: scModel, results: scSim, crs: .utm(zone: 36, northern: true), osmData: nil, options: dxfOpts)
        check(dxfOut.dxf.contains("UYU_SUBCATCHMENTS"), "S4: SWMM DXF export emits UYU_SUBCATCHMENTS layer")
        check(dxfOut.dxf.contains("UYU_SUBCATCHMENT_OUTLETS"), "S4: SWMM DXF export emits UYU_SUBCATCHMENT_OUTLETS layer")
        check(dxfOut.dxf.contains("UYU_SUBCATCHMENT_LABELS"), "S4: SWMM DXF export emits UYU_SUBCATCHMENT_LABELS layer")
        check(dxfOut.boq.subcatchmentCount == 1 && abs(dxfOut.boq.totalSubcatchmentAreaHa - 1.0) < 1e-3,
              "S4: DXF BOQ reports 1 subcatchment (1.00 ha)")
        check(dxfOut.boq.toCSV().contains("UYU_SUBCATCHMENTS"), "S4: DXF BOQ CSV includes UYU_SUBCATCHMENTS row")

        // S5: DXFImporter round-trip (subcatchments + conduits + EPANET pipes)
        let dxfImp = DXFImporter()
        do {
            let preview = try dxfImp.inspect(content: dxfOut.dxf, fileName: "RoundTrip.dxf")
            check(preview.defaultSubcatchmentLayers.contains("UYU_SUBCATCHMENTS"),
                  "S5: DXFImporter auto-selects UYU_SUBCATCHMENTS layer")
            check(preview.layers.first(where: { $0.name == "UYU_SUBCATCHMENTS" })?.closedPolygonCount == 1,
                  "S5: DXFImporter counts 1 closed polygon on UYU_SUBCATCHMENTS")

            var freshSWMM = SWMMModel()
            freshSWMM.options.flowUnits = .lps
            freshSWMM.junctions = scModel.junctions
            freshSWMM.outfalls = scModel.outfalls
            let impSCRes = dxfImp.importSubcatchments(
                from: preview.document,
                into: &freshSWMM,
                options: DXFSubcatchmentImportOptions(selectedLayers: preview.defaultSubcatchmentLayers),
                crs: .utm(zone: 36, northern: true)
            )
            check(impSCRes.subcatchmentsAdded == 1 && impSCRes.rainGageCreated,
                  "S5: DXFImporter imported 1 subcatchment and auto-created default rain gage")
            check(freshSWMM.subcatchments.first?.id == "SC-1",
                  "S5: DXFImporter matched subcatchment ID 'SC-1' from UYU_SUBCATCHMENT_LABELS")
            check(freshSWMM.subcatchments.first?.outlet == "MH-1",
                  "S5: DXFImporter auto-assigned nearest outlet node MH-1")
            check(abs((freshSWMM.subcatchments.first?.area ?? 0) - 1.0) < 0.01,
                  "S5: DXFImporter recomputed 1.0 ha area from polygon")

            var pipeSWMM = SWMMModel()
            let impCondRes = dxfImp.importSWMMConduits(
                from: preview.document,
                into: &pipeSWMM,
                options: DXFPipeImportOptions(selectedLayers: preview.defaultPipeLayers, snapTolerance: 1.0)
            )
            check(impCondRes.linksAdded == 2 && impCondRes.nodesAdded == 3,
                  "S5: DXFImporter imported 2 conduits and snapped shared endpoints to 3 manholes (got \(impCondRes.linksAdded) conduits, \(impCondRes.nodesAdded) nodes)")

            var epDXFModel = NetworkModel()
            let impEPRes = dxfImp.importEPANETPipes(
                from: preview.document,
                into: &epDXFModel,
                options: DXFPipeImportOptions(selectedLayers: preview.defaultPipeLayers, snapTolerance: 1.0, defaultDiameterMM: 150, defaultRoughness: 130)
            )
            check(impEPRes.linksAdded == 2 && impEPRes.nodesAdded == 3,
                  "S5: DXFImporter imported 2 EPANET pipes & 3 junctions with endpoint snapping")
        } catch {
            check(false, "S5: DXFImporter round-trip threw error: \(error)")
        }

        // S6: DXFImporter edge cases (binary DXF rejection, classic POLYLINE/VERTEX/SEQEND, self-closing LWPOLYLINE)
        var binaryRejected = false
        do {
            _ = try dxfImp.inspect(content: "AutoCAD Binary DXF\r\n\u{1A}\0", fileName: "bin.dxf")
        } catch DXFImportError.binaryDXFNotSupported {
            binaryRejected = true
        } catch {}
        check(binaryRejected, "S6: DXFImporter rejects binary DXF with binaryDXFNotSupported")

        let classicDXF = """
        0
        SECTION
        2
        ENTITIES
        0
        POLYLINE
        8
        ZONES
        70
        1
        0
        VERTEX
        10
        0.0
        20
        0.0
        0
        VERTEX
        10
        50.0
        20
        0.0
        0
        VERTEX
        10
        50.0
        20
        50.0
        0
        VERTEX
        10
        0.0
        20
        50.0
        0
        SEQEND
        0
        LWPOLYLINE
        8
        ZONES
        70
        0
        10
        100.0
        20
        0.0
        10
        150.0
        20
        0.0
        10
        150.0
        20
        50.0
        10
        100.0
        20
        0.0
        0
        ENDSEC
        0
        EOF
        """
        do {
            let classicPrev = try dxfImp.inspect(content: classicDXF, fileName: "classic.dxf")
            check(classicPrev.layers.first(where: { $0.name == "ZONES" })?.closedPolygonCount == 2,
                  "S6: DXFImporter parses both classic POLYLINE/VERTEX/SEQEND and self-closing LWPOLYLINE as closed polygons")
            check(classicPrev.document.polylines.allSatisfy { $0.isClosed && $0.points.count >= 3 && $0.points.first != $0.points.last },
                  "S6: DXFImporter strips duplicate closing vertex on self-closing polygons")
        } catch {
            check(false, "S6: Classic DXF parse threw error: \(error)")
        }

        // 18k. SWMM Multi-Track Profile (EGL, Lateral Inflow, Binary Pollutants) & EPANET Isolated-Sector Classifier (P1–P4)
        print("18k. Running SWMM Multi-Track Profile & EPANET Isolated-Sector Classifier Self-Tests (P1–P4)...")

        // P1–P3: SWMM 5.2.4 simulation with [POLLUTANTS] (TSS) + [INFLOWS] -> lateral inflow, binary .out pollutants, EGL & segments
        let pollINP = """
        [TITLE]
        SWMM Multi-Track Profile & Pollutant Test

        [OPTIONS]
        FLOW_UNITS           LPS
        INFILTRATION         HORTON
        FLOW_ROUTING         DYNWAVE
        START_DATE           01/01/2026
        START_TIME           00:00:00
        REPORT_START_DATE    01/01/2026
        REPORT_START_TIME    00:00:00
        END_DATE             01/01/2026
        END_TIME             02:00:00
        REPORT_STEP          00:15:00
        ROUTING_STEP         0:00:10

        [JUNCTIONS]
        ;;Name           Elevation  MaxDepth   InitDepth  SurDepth   Aponded
        J1               102.0      3.0        0          0          0
        J2               101.0      3.0        0          0          0

        [OUTFALLS]
        ;;Name           Elevation  Type       Stage Data       Gated
        OF1              100.0      FREE

        [CONDUITS]
        ;;Name           From Node        To Node          Length     Roughness  InOffset   OutOffset
        C1               J1               J2               100        0.013      0          0
        C2               J2               OF1              100        0.013      0          0

        [XSECTIONS]
        ;;Link           Shape        Geom1            Geom2      Geom3      Geom4      Barrels
        C1               CIRCULAR     0.40             0          0          0          1
        C2               CIRCULAR     0.40             0          0          0          1

        [POLLUTANTS]
        ;;Name           Units  Crain      Cgw        Crdii      Kdecay     SnowOnly   Co-Pollutant
        TSS              MG/L   0          0          0          0          NO         *

        [INFLOWS]
        ;;Node           Constituent      Time Series      Type     Mfactor  Sfactor  Baseline
        J1               FLOW             ""               FLOW     1.0      1.0      25.0
        J1               TSS              ""               CONCEN   1.0      1.0      120.0
        J2               FLOW             ""               FLOW     1.0      1.0      15.0
        J2               TSS              ""               CONCEN   1.0      1.0      80.0

        [REPORT]
        NODES ALL
        LINKS ALL
        """
        let pollModel = SWMMINPCodec().parse(text: pollINP)
        let pollSim = SWMMEngine().run(model: pollModel)
        check(pollSim.succeeded, "P1: SWMM 5.2.4 water-quality simulation with [POLLUTANTS] succeeded: \(pollSim.errorMessage ?? "")")
        let lastPer = max(0, pollSim.periodCount - 1)
        let latJ1 = pollSim.nodeValue(id: "J1", parameter: .lateralInflow, period: lastPer) ?? 0
        check(latJ1 > 20.0, "P1: swmm_NODE_LATFLOW captures lateral inflow at J1 (got \(String(format: "%.2f", latJ1)) L/s)")
        check(pollSim.pollutantNames == ["TSS"] && pollSim.pollutantUnits == ["mg/L"],
              "P2: Binary .out reader extracted pollutant TSS (mg/L) (got \(pollSim.pollutantNames) / \(pollSim.pollutantUnits))")
        let tssJ1 = pollSim.nodePollutantValue(id: "J1", pollutantIndex: 0, period: lastPer) ?? 0
        let tssC1 = pollSim.linkPollutantValue(id: "C1", pollutantIndex: 0, period: lastPer) ?? 0
        check(tssJ1 > 50.0 && tssC1 > 50.0,
              "P2: Binary .out reader extracted non-zero TSS at J1 (\(String(format: "%.1f", tssJ1)) mg/L) and C1 (\(String(format: "%.1f", tssC1)) mg/L)")

        if let prof = NetworkTracer().shortestPathProfile(swmmModel: pollModel, results: pollSim, period: lastPer, from: "J1", to: "OF1") {
            check(prof.points.count == 3 && prof.segments.count == 2, "P3: HGLProfilePath returned 3 nodes and 2 conduit segments")
            let ptJ1 = prof.points[0]
            check(ptJ1.hgl != nil && ptJ1.egl != nil && (ptJ1.egl! >= ptJ1.hgl!),
                  "P3: HGLProfilePoint computes EGL >= HGL (HGL=\(String(format: "%.3f", ptJ1.hgl ?? 0)), EGL=\(String(format: "%.3f", ptJ1.egl ?? 0)))")
            check((ptJ1.lateralInflow ?? 0) > 20.0 && (ptJ1.pollutantValues["TSS"] ?? 0) > 50.0,
                  "P3: HGLProfilePoint carries synchronized lateralInflow and pollutantValues[TSS]")
            check((prof.segments[0].flow ?? 0) > 20.0 && (prof.segments[0].velocity ?? 0) > 0.1,
                  "P3: HGLProfileLinkSegment carries conduit flow, velocity, and crown/invert geometry")
        } else {
            check(false, "P3: shortestPathProfile returned nil for J1 -> OF1")
        }

        // P4: EPANET sectorized irrigation closed-PRV numerical-zero classification vs genuine negative pressure
        var irrModel = NetworkModel()
        irrModel.hydraulics.flowUnits = .cmh
        irrModel.hydraulics.headlossFormula = .dw
        irrModel.reservoirs = [Reservoir(id: "R1", x: 0, y: 0, totalHead: 100.0)]
        irrModel.junctions = [
            Junction(id: "HDR", x: 50, y: 0, elevation: 40.0, baseDemand: 0.0),
            Junction(id: "S1_IN", x: 100, y: 20, elevation: 40.0, baseDemand: 0.0),
            Junction(id: "S1_SP", x: 150, y: 20, elevation: 40.0, baseDemand: 0.0, emitterCoeff: 0.5),
            Junction(id: "S2_IN", x: 100, y: -20, elevation: 40.0, baseDemand: 0.0),
            Junction(id: "S2_SP", x: 150, y: -20, elevation: 40.02, baseDemand: 0.0, emitterCoeff: 0.5)
        ]
        irrModel.pipes = [
            Pipe(id: "P_MAIN", startNode: "R1", endNode: "HDR", length: 50, diameter: 100, roughness: 0.01),
            Pipe(id: "P_S1", startNode: "S1_IN", endNode: "S1_SP", length: 50, diameter: 63, roughness: 0.01),
            Pipe(id: "P_S2", startNode: "S2_IN", endNode: "S2_SP", length: 50, diameter: 63, roughness: 0.01)
        ]
        irrModel.valves = [
            Valve(id: "V_SEC1", startNode: "HDR", endNode: "S1_IN", diameter: 63, valveType: .prv, setting: "45", fixedStatus: .none),
            Valve(id: "V_SEC2", startNode: "HDR", endNode: "S2_IN", diameter: 63, valveType: .prv, setting: "45", fixedStatus: .closed)
        ]
        let irrSim = EpanetEngine().run(model: irrModel)
        check(irrSim.succeeded, "P4: Sectorized closed-PRV irrigation model simulated cleanly")
        let s2P = irrSim.nodeValue(id: "S2_SP", parameter: .pressure, period: 0, model: irrModel) ?? 0
        let irrComp = NetworkReviewer().reviewEPANETCompliance(model: irrModel, results: irrSim, standard: .ilbank)
        let irrRev = NetworkReviewer().review(model: irrModel, results: irrSim, standard: .ilbank)
        check(!irrComp.negativePressureNodeIDs.contains("S2_SP"),
              "P4: Idle closed-PRV node S2_SP (P=\(String(format: "%.5f", s2P)) m) is NOT falsely flagged in negativePressureNodeIDs")
        check(!irrComp.lowPressureNodeIDs.contains("S2_SP"),
              "P4: Idle closed-PRV node S2_SP is NOT falsely flagged as low operating pressure while disconnected")
        if s2P < -1e-4 {
            check(irrComp.isolatedNumericalZeroNodeIDs.contains("S2_SP"),
                  "P4: Tiny negative pressure behind CLOSED PRV (\(String(format: "%.5f", s2P)) m) classified into isolatedNumericalZeroNodeIDs")
            check(irrRev.issues.contains { $0.title.contains("Isolated-sector numerical-zero") && $0.severity == .info },
                  "P4: NetworkReviewer emits .info guidance for isolated closed-PRV numerical-zero sector")
        }

        // 18l. Closed-Valve Irrigation Sector Quick-Fix & OGC GeoPackage (.gpkg) Export (G1–G3)
        print("18l. Running Closed-Valve Sector Quick-Fix & GeoPackage Export Self-Tests (G1–G3)...")

        // G1: One-click Fix Closed-Valve Isolated Sectors (micro-bleed bypass + idempotency)
        let origS1P = irrSim.nodeValue(id: "S1_SP", parameter: .pressure, period: 0, model: irrModel) ?? 0
        let bleedFix1 = NetworkReviewer.fixClosedValveIsolatedSectors(model: irrModel, results: irrSim)
        let irrFixed = bleedFix1.model
        check(bleedFix1.addedBypassPipeIDs.contains("BLEED-V_SEC2"),
              "G1: fixClosedValveIsolatedSectors inserted BLEED-V_SEC2 micro-bleed bypass (added: \(bleedFix1.addedBypassPipeIDs))")
        let irrFixedSim = EpanetEngine().run(model: irrFixed)
        check(irrFixedSim.succeeded, "G1: Repaired closed-PRV irrigation model simulated cleanly")
        let fixedStatusLower = irrFixedSim.statusReport.lowercased()
        check(!fixedStatusLower.contains("disconnected") && !fixedStatusLower.contains("negative pressures"),
              "G1: Repaired irrigation model eliminated disconnected and negative-pressure warnings")
        let fixedS1P = irrFixedSim.nodeValue(id: "S1_SP", parameter: .pressure, period: 0, model: irrFixed) ?? 0
        check(abs(fixedS1P - origS1P) < 0.05,
              "G1: Active irrigation sector S1_SP pressure unchanged within 0.05 m (orig=\(String(format: "%.3f", origS1P)), fixed=\(String(format: "%.3f", fixedS1P)))")
        let bleedFix2 = NetworkReviewer.fixClosedValveIsolatedSectors(model: irrFixed, results: irrFixedSim)
        check(bleedFix2.addedBypassPipeIDs.isEmpty,
              "G1: Second call to fixClosedValveIsolatedSectors is idempotent (0 new bleed pipes)")

        // Helper to inspect SQLite GeoPackage tables & GPKG WKB headers
        func queryInt(_ db: OpaquePointer, _ sql: String) -> Int {
            var stmt: OpaquePointer?
            defer { sqlite3_finalize(stmt) }
            guard sqlite3_prepare_v2(db, sql, -1, &stmt, nil) == SQLITE_OK,
                  sqlite3_step(stmt) == SQLITE_ROW else { return -1 }
            return Int(sqlite3_column_int(stmt, 0))
        }
        func firstGeomHasGPHeader(_ db: OpaquePointer, table: String) -> Bool {
            var stmt: OpaquePointer?
            defer { sqlite3_finalize(stmt) }
            guard sqlite3_prepare_v2(db, "SELECT geom FROM \(table) LIMIT 1;", -1, &stmt, nil) == SQLITE_OK,
                  sqlite3_step(stmt) == SQLITE_ROW,
                  let raw = sqlite3_column_blob(stmt, 0) else { return false }
            let count = Int(sqlite3_column_bytes(stmt, 0))
            guard count >= 8 else { return false }
            let bytes = raw.assumingMemoryBound(to: UInt8.self)
            return bytes[0] == 0x47 && bytes[1] == 0x50
        }

        let gpkgExporter = GeoPackageExporter()
        let tmpDir = FileManager.default.temporaryDirectory

        // G2: EPANET OGC GeoPackage (.gpkg) export verification
        let epGPKG = tmpDir.appendingPathComponent("uyuflow_test_epanet_\(UUID().uuidString).gpkg")
        defer { try? FileManager.default.removeItem(at: epGPKG) }
        do {
            try gpkgExporter.exportEPANET(model: irrFixed, results: irrFixedSim, crs: .utm(zone: 36, northern: true), period: 0, to: epGPKG)
            var db: OpaquePointer?
            check(sqlite3_open_v2(epGPKG.path, &db, SQLITE_OPEN_READONLY, nil) == SQLITE_OK && db != nil,
                  "G2: Exported EPANET .gpkg opened as valid SQLite3 database")
            if let db {
                defer { sqlite3_close(db) }
                check(queryInt(db, "PRAGMA application_id;") == 1196444487,
                      "G2: EPANET .gpkg has OGC GeoPackage application_id 1196444487 (GPKG)")
                check(queryInt(db, "SELECT COUNT(*) FROM gpkg_contents WHERE table_name IN ('nodes', 'links');") == 2,
                      "G2: EPANET .gpkg registers nodes & links layers in gpkg_contents")
                let expectedEPNodes = irrFixed.junctions.count + irrFixed.reservoirs.count + irrFixed.tanks.count
                let expectedEPLinks = irrFixed.pipes.count + irrFixed.pumps.count + irrFixed.valves.count
                check(queryInt(db, "SELECT COUNT(*) FROM nodes;") == expectedEPNodes,
                      "G2: EPANET .gpkg nodes row count matches model (\(expectedEPNodes))")
                check(queryInt(db, "SELECT COUNT(*) FROM links;") == expectedEPLinks,
                      "G2: EPANET .gpkg links row count matches model (\(expectedEPLinks))")
                check(firstGeomHasGPHeader(db, table: "nodes") && firstGeomHasGPHeader(db, table: "links"),
                      "G2: EPANET .gpkg geometry blobs carry valid GPKG 'GP' binary headers")
            }
        } catch {
            check(false, "G2: EPANET GeoPackage export threw error: \(error)")
        }

        // G3: SWMM OGC GeoPackage (.gpkg) export verification (nodes, links, subcatchments)
        let swGPKG = tmpDir.appendingPathComponent("uyuflow_test_swmm_\(UUID().uuidString).gpkg")
        defer { try? FileManager.default.removeItem(at: swGPKG) }
        do {
            try gpkgExporter.exportSWMM(model: scModel, results: scSim, crs: .utm(zone: 36, northern: true), period: 0, to: swGPKG)
            var db: OpaquePointer?
            check(sqlite3_open_v2(swGPKG.path, &db, SQLITE_OPEN_READONLY, nil) == SQLITE_OK && db != nil,
                  "G3: Exported SWMM .gpkg opened as valid SQLite3 database")
            if let db {
                defer { sqlite3_close(db) }
                check(queryInt(db, "PRAGMA application_id;") == 1196444487,
                      "G3: SWMM .gpkg has OGC GeoPackage application_id 1196444487 (GPKG)")
                check(queryInt(db, "SELECT COUNT(*) FROM gpkg_contents WHERE table_name IN ('nodes', 'links', 'subcatchments');") == 3,
                      "G3: SWMM .gpkg registers nodes, links & subcatchments layers in gpkg_contents")
                check(queryInt(db, "SELECT COUNT(*) FROM nodes;") == 3 && queryInt(db, "SELECT COUNT(*) FROM links;") == 2 && queryInt(db, "SELECT COUNT(*) FROM subcatchments;") == 1,
                      "G3: SWMM .gpkg row counts match model (3 nodes, 2 links, 1 subcatchment)")
                check(firstGeomHasGPHeader(db, table: "nodes") && firstGeomHasGPHeader(db, table: "links") && firstGeomHasGPHeader(db, table: "subcatchments"),
                      "G3: SWMM .gpkg Point, LineString & Polygon geometry blobs carry valid GPKG 'GP' headers")
            }
        } catch {
            check(false, "G3: SWMM GeoPackage export threw error: \(error)")
        }

        // 18m. OpenSWMM 2D Surface Mesh & OGC GeoPackage (.gpkg) Import Round-Trip (M1–M4)
        print("18m. Running OpenSWMM 2D Surface Mesh & GeoPackage Import Self-Tests (M1–M4)...")

        // M1: Parse OpenSWMM 2D .inp ([2D_VERTICES], [2D_TRIANGLES], [2D_VERTEX_NODE_MAP], [2D_TRIANGLE_NODE_MAP], [2D_OPTIONS]), round-trip & simulate cleanly
        let openSWMM2DINP = """
        [TITLE]
        OpenSWMM 2D Surface Mesh Round-Trip Test

        [OPTIONS]
        FLOW_UNITS           LPS
        INFILTRATION         HORTON
        FLOW_ROUTING         DYNWAVE
        START_DATE           01/01/2026
        START_TIME           00:00:00
        REPORT_START_DATE    01/01/2026
        REPORT_START_TIME    00:00:00
        END_DATE             01/01/2026
        END_TIME             01:00:00
        REPORT_STEP          00:15:00
        ROUTING_STEP         0:00:10

        [JUNCTIONS]
        J1               100.0      2.0        0          0          50
        J2               99.0       2.0        0          0          50

        [OUTFALLS]
        OF1              98.0       FREE

        [CONDUITS]
        C1               J1               J2               50         0.013      0          0
        C2               J2               OF1              50         0.013      0          0

        [XSECTIONS]
        C1               CIRCULAR     0.20             0          0          0          1
        C2               CIRCULAR     0.20             0          0          0          1

        [INFLOWS]
        J1               FLOW             ""               FLOW     1.0      1.0      80.0

        [COORDINATES]
        J1               10         10
        J2               60         10
        OF1              110        10

        [2D_OPTIONS]
        TIME_STEP            1.0
        MIN_DEPTH            0.001

        [2D_VERTICES]
        0   0   102.5
        60  0   101.5
        120 0   100.5
        0   30  102.5
        60  30  101.5
        120 30  100.5

        [2D_TRIANGLES]
        0 1 4 0.025 street
        0 4 3 0.025 street
        1 2 5 0.025 outlet
        1 5 4 0.025 outlet

        [2D_VERTEX_NODE_MAP]
        0 J1 0.65 2.0
        1 J2 0.65 2.0

        [2D_TRIANGLE_NODE_MAP]
        street J1 0.60 1.5
        """
        let mesh2DModel = codec.parse(text: openSWMM2DINP)
        check(mesh2DModel.surfaceMesh.vertices.count == 6, "M1: Parsed 6 [2D_VERTICES] from OpenSWMM 2D .inp")
        check(mesh2DModel.surfaceMesh.triangles.count == 4, "M1: Parsed 4 [2D_TRIANGLES] from OpenSWMM 2D .inp")
        check(mesh2DModel.surfaceMesh.couplings.count == 3, "M1: Parsed 3 1D-2D couplings ([2D_VERTEX_NODE_MAP] + [2D_TRIANGLE_NODE_MAP])")
        let serWith2D = codec.serialize(mesh2DModel, include2DSections: true)
        check(serWith2D.contains("[2D_VERTICES]") && serWith2D.contains("[2D_TRIANGLES]") && serWith2D.contains("[2D_VERTEX_NODE_MAP]"),
              "M1: SWMMINPCodec serializes [2D_*] sections when include2DSections=true")
        let serWithout2D = codec.serialize(mesh2DModel, include2DSections: false)
        check(!serWithout2D.contains("[2D_VERTICES]") && !serWithout2D.contains("[2D_TRIANGLES]") && !serWithout2D.contains("[2D_OPTIONS]"),
              "M1: SWMMINPCodec strips all [2D_*] sections when include2DSections=false")
        let reparsed2D = codec.parse(text: serWith2D)
        check(reparsed2D.surfaceMesh.vertices.count == 6 && reparsed2D.surfaceMesh.triangles.count == 4 && reparsed2D.surfaceMesh.couplings.count == 3,
              "M1: OpenSWMM 2D mesh survives full serialize -> parse round-trip")
        let sim2D = SWMMEngine().run(model: mesh2DModel)
        check(sim2D.succeeded, "M1: Bundled SWMM 5.2.4 simulates OpenSWMM 2D .inp cleanly without unknown-section errors: \(sim2D.errorMessage ?? "")")

        // M2: Auto-generate overland mesh + evaluatePreview on flooding SWMM model
        let autoMesh = SWMMSurfaceMesh.generateOverlandMesh(for: mesh2DModel, cols: 8, rows: 4)
        check(autoMesh.vertices.count == 45 && autoMesh.triangles.count == 64 && autoMesh.couplings.count == 3,
              "M2: generateOverlandMesh created 45 vertices, 64 triangles, and 3 1D node couplings")
        let peakPeriod2D = max(0, sim2D.periodCount - 1)
        let preview2D = autoMesh.evaluatePreview(model: mesh2DModel, results: sim2D, period: peakPeriod2D)
        check(preview2D.wetCount > 0 && preview2D.maxDepth > 0 && preview2D.maxSpeed > 0,
              "M2: evaluatePreview computed overland flood plume (wet=\(preview2D.wetCount), maxDepth=\(String(format: "%.3f", preview2D.maxDepth))m, maxSpeed=\(String(format: "%.3f", preview2D.maxSpeed))m/s)")
        let sampledWSE = preview2D.sampleWaterSurface(at: Point2D(x: 10, y: 10))
        check(sampledWSE != nil && sampledWSE!.wse.isFinite && sampledWSE!.depth > 0,
              "M2: sampleWaterSurface(at:) returns finite 2D WSE at flooded manhole J1")

        // M3: EPANET GeoPackage (.gpkg) export -> GeoPackageImporter round-trip
        let gpkgImporter = GeoPackageImporter()
        do {
            let epImported = try gpkgImporter.importGeoPackage(from: epGPKG, targetCRS: .utm(zone: 36, northern: true))
            if case .epanet(let m) = epImported.network {
                let expectedN = irrFixed.junctions.count + irrFixed.reservoirs.count + irrFixed.tanks.count
                let expectedL = irrFixed.pipes.count + irrFixed.pumps.count + irrFixed.valves.count
                check(epImported.nodeCount == expectedN && epImported.linkCount == expectedL,
                      "M3: EPANET .gpkg round-trip restored \(epImported.nodeCount)/\(expectedN) nodes and \(epImported.linkCount)/\(expectedL) links")
                check(m.reservoirs.count == irrFixed.reservoirs.count && m.valves.count == irrFixed.valves.count,
                      "M3: EPANET .gpkg round-trip preserved reservoirs and valves")
            } else {
                check(false, "M3: EPANET .gpkg was misclassified as SWMM")
            }
        } catch {
            check(false, "M3: EPANET GeoPackage import threw error: \(error)")
        }

        // M4: SWMM GeoPackage (.gpkg) export (with subcatchment polygon) -> GeoPackageImporter round-trip
        do {
            let swImported = try gpkgImporter.importGeoPackage(from: swGPKG, targetCRS: .utm(zone: 36, northern: true))
            if case .swmm(let m) = swImported.network {
                check(swImported.nodeCount == 3 && swImported.linkCount == 2 && swImported.subcatchmentCount == 1,
                      "M4: SWMM .gpkg round-trip restored 3 nodes, 2 links, and 1 subcatchment")
                check((m.subcatchments.first?.polygon.count ?? 0) >= 4 && m.outfalls.count == 1,
                      "M4: SWMM .gpkg round-trip preserved subcatchment polygon vertices and outfall")
            } else {
                check(false, "M4: SWMM .gpkg was misclassified as EPANET")
            }
        } catch {
            check(false, "M4: SWMM GeoPackage import threw error: \(error)")
        }

        // 18n. Full-Feature Showcase Sample INP Verification (EPANET + SWMM)
        print("18n. Verifying Full-Feature EPANET & SWMM Showcase Samples...")
        let repoRoot = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .deletingLastPathComponent()
        let samplesDir = repoRoot.appendingPathComponent("Resources/Samples")

        // N1: EPANET Full-Feature Showcase (.inp)
        let epShowcaseURL = samplesDir.appendingPathComponent("uyuflow_EPANET_Showcase.inp")
        check(FileManager.default.fileExists(atPath: epShowcaseURL.path), "N1: uyuflow_EPANET_Showcase.inp exists in Resources/Samples")
        check(!SWMMINPCodec.isSWMMINP(url: epShowcaseURL), "N1: uyuflow_EPANET_Showcase.inp is classified as EPANET (not SWMM)")
        do {
            let epShow = try INPParser().parse(url: epShowcaseURL)
            check(CoordinateTransform.guessCRS(for: epShow) == .utm(zone: 36, northern: true),
                  "N1: EPANET showcase auto-resolves to UTM Zone 36N (Ankara)")
            check(epShow.junctions.count == 12 && epShow.reservoirs.count == 1 && epShow.tanks.count == 1,
                  "N1: EPANET showcase has 12 junctions, 1 reservoir, 1 tank")
            check(epShow.pipes.count == 13 && epShow.pumps.count == 1 && epShow.valves.count == 3,
                  "N1: EPANET showcase has 13 pipes, 1 booster pump, and 3 valves (PRV/FCV/TCV)")
            check(epShow.patterns.count == 3 && epShow.curves.count == 3 && !epShow.simpleControls.isEmpty && !epShow.rules.isEmpty,
                  "N1: EPANET showcase includes 3 patterns, 3 curves, simple controls & rule-based controls")
            check(epShow.junctions.contains { ($0.emitterCoeff ?? 0) > 0 } && epShow.pipes.contains { !$0.vertices.isEmpty } && !epShow.labels.isEmpty,
                  "N1: EPANET showcase includes emitter, curved pipe vertices, and map labels")
            let epShowSim = EpanetEngine().run(model: epShow)
            check(epShowSim.succeeded, "N1: EPANET showcase 24-hr EPS + PDA + Chlorine simulation succeeded: \(epShowSim.errorMessage ?? "")")
            check(epShowSim.warnings.isEmpty, "N1: EPANET showcase converged with 0 warnings (got \(epShowSim.warnings.count): \(epShowSim.warnings.prefix(2).joined(separator: "; ")))")
            check(epShowSim.periodCount >= 24, "N1: EPANET showcase produced >= 24 EPS periods (got \(epShowSim.periodCount))")
            let lastShowPeriod = max(0, epShowSim.periodCount - 1)
            let j9Qual = epShowSim.nodeValue(id: "J9", parameter: .quality, period: lastShowPeriod, model: epShow) ?? 0
            check(j9Qual > 0.05 && j9Qual < 1.25, "N1: EPANET showcase tracks chlorine residual at J9 (\(String(format: "%.3f", j9Qual)) mg/L)")
            let pipeFrictionMax = epShow.pipes.compactMap { epShowSim.linkValue(id: $0.id, parameter: .frictionFactor, period: lastShowPeriod, model: epShow) }.max() ?? 0
            let pipeReactMax = epShow.pipes.compactMap { epShowSim.linkValue(id: $0.id, parameter: .reactionRate, period: lastShowPeriod, model: epShow).map(abs) }.max() ?? 0
            let pipeQualMax = epShow.pipes.compactMap { epShowSim.linkValue(id: $0.id, parameter: .quality, period: lastShowPeriod, model: epShow) }.max() ?? 0
            check(pipeFrictionMax > 0.005, "N1: EPANET showcase extracts non-zero pipe friction factor from .out (max=\(String(format: "%.3f", pipeFrictionMax)))")
            check(pipeReactMax > 1e-4, "N1: EPANET showcase extracts non-zero chlorine reaction rate from .out (max=\(String(format: "%.3f", pipeReactMax)) mg/L/d)")
            check(pipeQualMax > 0.05, "N1: EPANET showcase extracts non-zero link quality (max=\(String(format: "%.3f", pipeQualMax)) mg/L)")
            check(!epShowSim.energySummaries.isEmpty, "N1: EPANET showcase computes pump energy report (\(epShowSim.energySummaries.count) pump(s))")
        } catch {
            check(false, "N1: EPANET showcase parse failed: \(error)")
        }

        // N2: SWMM Full-Feature Showcase (.inp)
        let swShowcaseURL = samplesDir.appendingPathComponent("uyuflow_SWMM_Showcase.inp")
        check(FileManager.default.fileExists(atPath: swShowcaseURL.path), "N2: uyuflow_SWMM_Showcase.inp exists in Resources/Samples")
        check(SWMMINPCodec.isSWMMINP(url: swShowcaseURL), "N2: uyuflow_SWMM_Showcase.inp is classified as SWMM")
        do {
            let swShow = try SWMMINPCodec().parse(url: swShowcaseURL)
            check(CoordinateTransform.guessCRS(for: swShow) == .utm(zone: 36, northern: true),
                  "N2: SWMM showcase auto-resolves to UTM Zone 36N (Ankara)")
            check(swShow.junctions.count == 8 && swShow.outfalls.count == 2 && swShow.storages.count == 1,
                  "N2: SWMM showcase has 8 manholes, 2 outfalls, and 1 detention storage unit")
            check(swShow.conduits.count == 8 && swShow.pumps.count == 1 && swShow.orifices.count == 1 && swShow.weirs.count == 1,
                  "N2: SWMM showcase has 8 conduits, 1 lift pump, 1 side orifice, and 1 overflow weir")
            let xShapes = Set(swShow.conduits.map(\.shape))
            check(xShapes.contains(.circular) && xShapes.contains(.rectClosed) && xShapes.contains(.trapezoidal),
                  "N2: SWMM showcase exercises Circular, Rect-Closed, and Trapezoidal cross-sections")
            check(swShow.subcatchments.count == 5 && swShow.rainGages.count == 1 && swShow.subcatchments.allSatisfy { $0.polygon.count >= 4 },
                  "N2: SWMM showcase has 5 closed subcatchment polygons + 1 rain gage")
            check(swShow.surfaceMesh.vertices.count == 15 && swShow.surfaceMesh.triangles.count == 16 && swShow.surfaceMesh.couplings.count == 5,
                  "N2: SWMM showcase includes OpenSWMM 2D surface mesh (15 vertices, 16 triangles, 5 1D-2D couplings)")
            let swShowSim = SWMMEngine().run(model: swShow)
            check(swShowSim.succeeded, "N2: SWMM showcase DYNWAVE storm + quality simulation succeeded: \(swShowSim.errorMessage ?? "")\n\(swShowSim.statusReport)")
            check(swShowSim.periodCount >= 20, "N2: SWMM showcase produced >= 20 reporting periods (got \(swShowSim.periodCount))")
            check(swShowSim.pollutantNames.contains("TSS") && swShowSim.pollutantNames.contains("BOD"),
                  "N2: SWMM showcase binary .out extracted TSS & BOD pollutants (got \(swShowSim.pollutantNames))")
            var bestPeriod = 0
            var bestDepth = 0.0
            for p in 0..<swShowSim.periodCount {
                let d = swShowSim.nodeValue(id: "MH4", parameter: .depth, period: p) ?? 0
                if d > bestDepth { bestDepth = d; bestPeriod = p }
            }
            check(bestDepth > 1.5, "N2: SWMM showcase MH4 experiences significant storm surcharge/flooding (peak depth = \(String(format: "%.2f", bestDepth)) m)")
            let show2DPreview = swShow.surfaceMesh.evaluatePreview(model: swShow, results: swShowSim, period: bestPeriod)
            check(show2DPreview.wetCount > 0 && show2DPreview.maxDepth > 0,
                  "N2: SWMM showcase 2D surface mesh evaluates overland flood plume at peak storm (wet=\(show2DPreview.wetCount), maxD=\(String(format: "%.3f", show2DPreview.maxDepth)) m)")
            if let prof = NetworkTracer().shortestPathProfile(swmmModel: swShow, results: swShowSim, period: bestPeriod, from: "MH1", to: "OUT1") {
                check(prof.points.count >= 6 && prof.segments.count >= 5,
                      "N2: SWMM showcase multi-track profile traces MH1 -> OUT1 (\(prof.points.count) nodes, \(prof.segments.count) links)")
                let hasPoll = prof.points.contains { ($0.pollutantValues["TSS"] ?? 0) > 1.0 && ($0.pollutantValues["BOD"] ?? 0) > 1.0 }
                check(hasPoll, "N2: SWMM showcase profile carries live TSS & BOD pollutant concentrations")
            } else {
                check(false, "N2: SWMM showcase shortestPathProfile MH1 -> OUT1 returned nil")
            }
        } catch {
            check(false, "N2: SWMM showcase parse failed: \(error)")
        }

        print("   -> Idempotency, Healing, Part D (1–9), Round-2 (T1–T7), EPANET (E1–E5), Subcatchments & DXF (S1–S6), Multi-Track Profile & Sectorized EPANET (P1–P4), Bleed Fix & GeoPackage (G1–G3), 2D Surface Mesh & GPKG Import (M1–M4), Full-Feature Showcases (N1–N2) OK")
    }
}
