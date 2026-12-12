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
            let epBundle = try packager.packageEPANET(model: epRun1.model, results: epRun1.results, options: aiOpts)
            check(epBundle.zipData.prefix(4) == Data([0x50, 0x4B, 0x03, 0x04]), "EPANET AI bundle has valid PKZIP local header")
            check(epBundle.zipData.range(of: Data([0x50, 0x4B, 0x01, 0x02])) != nil, "EPANET AI bundle has valid PKZIP central directory")
            check(epBundle.zipData.range(of: Data([0x50, 0x4B, 0x05, 0x06])) != nil, "EPANET AI bundle has valid PKZIP EOCD")
            check(epBundle.includedFiles.count == 6, "EPANET AI bundle includes all 6 files (got \(epBundle.includedFiles.count))")
            check(epBundle.promptMarkdown.contains("Check peak velocities"), "EPANET AI instructions include engineer prompt")

            let swBundle = try packager.packageSWMM(model: swRun1.model, results: swRun1.results, options: aiOpts)
            check(swBundle.zipData.prefix(4) == Data([0x50, 0x4B, 0x03, 0x04]), "SWMM AI bundle has valid PKZIP local header")
            check(swBundle.zipData.range(of: Data([0x50, 0x4B, 0x01, 0x02])) != nil, "SWMM AI bundle has valid PKZIP central directory")
            check(swBundle.zipData.range(of: Data([0x50, 0x4B, 0x05, 0x06])) != nil, "SWMM AI bundle has valid PKZIP EOCD")
            check(swBundle.includedFiles.count == 7, "SWMM AI bundle includes all 7 files including 05_COMPLIANCE_SUMMARY.json (got \(swBundle.includedFiles.count))")
            check(swBundle.includedFiles.contains { $0.name == "05_COMPLIANCE_SUMMARY.json" }, "SWMM AI bundle includes 05_COMPLIANCE_SUMMARY.json")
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

        print("   -> Idempotency, Healing, AI Export .zip & Map API Settings OK")
    }
}
