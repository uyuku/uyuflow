import Foundation
import EPANETCore

enum Section20LiftStationTests {
    static func run(check: (Bool, String) -> Void) {
        print("20. Testing SWMM Optional Lift Station Support (T1–T6 + Follow-up 1–5)...")

        // Build a synthetic basin fixture:
        // MH-UP (ground 100, inv 97) -> MH-BASIN (ground 90, inv 87) -> MH-HIGH (ground 102, inv 99) -> OF-1 (ground 96, inv 94)
        func makeBasinFixture() -> SWMMModel {
            var m = SWMMModel()
            m.options.flowUnits = .lps
            m.options.routingModel = .dynwave
            m.options.forceMainEquation = .hw
            m.options.startDate = "01/01/2025"
            m.options.startTime = "00:00:00"
            m.options.reportStartDate = "01/01/2025"
            m.options.reportStartTime = "00:00:00"
            m.options.endDate = "01/01/2025"
            m.options.endTime = "04:00:00"
            m.options.reportStep = "00:15:00"
            m.options.routingStep = "00:00:05"
            m.junctions = [
                SWMMJunction(id: "MH-UP", x: 0, y: 0, invertElev: 97.0, maxDepth: 3.0, baseInflow: 12.0, groundRaw: 100.0, groundDesign: 100.0),
                SWMMJunction(id: "MH-BASIN", x: 100, y: 0, invertElev: 87.0, maxDepth: 3.0, baseInflow: 8.0, groundRaw: 90.0, groundDesign: 90.0),
                SWMMJunction(id: "MH-HIGH", x: 300, y: 0, invertElev: 99.0, maxDepth: 3.0, baseInflow: 0.0, groundRaw: 102.0, groundDesign: 102.0)
            ]
            m.outfalls = [
                SWMMOutfall(id: "OF-1", x: 400, y: 0, invertElev: 94.0, outfallType: .free, groundRaw: 96.0, groundDesign: 96.0)
            ]
            m.conduits = [
                SWMMConduit(id: "C-1", fromNode: "MH-UP", toNode: "MH-BASIN", length: 100, roughness: 0.013, geom1: 0.30),
                SWMMConduit(id: "C-BASIN-OUT", fromNode: "MH-BASIN", toNode: "MH-HIGH", length: 200, roughness: 0.013, geom1: 0.30),
                SWMMConduit(id: "C-OUT", fromNode: "MH-HIGH", toNode: "OF-1", length: 100, roughness: 0.013, geom1: 0.30)
            ]
            return m
        }

        // MARK: - T6.1: Basin reach offers lift station option and applies nothing unconfirmed
        let baseFixture = makeBasinFixture()
        let terrainAnalysis = NetworkReviewer.analyzeRawTerrainOrientation(model: baseFixture)
        check(terrainAnalysis.basins.contains(where: { $0.nodeID == "MH-BASIN" }), "T6.1: MH-BASIN detected as raw-terrain basin")

        if let basin = terrainAnalysis.basins.first(where: { $0.nodeID == "MH-BASIN" }) {
            let card = SWMMLiftStationEngine.decisionOptions(forBasin: basin, in: baseFixture, standard: .awwa)
            let kinds = Set(card.options.map(\.kind))
            check(kinds.contains(.liftStation), "T6.1: Basin decision card offers lift station option")
            check(kinds.contains(.raiseDepthCap) && kinds.contains(.reroute) && kinds.contains(.acceptDeepTrench),
                  "T6.1: Basin decision card offers lift station beside raise cap, reroute, and deep trench")
            check(!card.appliedAutomatically, "T6.1: Decision card does not auto-apply")
            check(card.options.allSatisfy(\.requiresConfirmation), "T6.1: All decision options require explicit confirmation")
        }

        let infeasibleReach = SWMMInfeasibleReach(
            conduitID: "C-BASIN-OUT",
            fromNode: "MH-BASIN",
            toNode: "MH-HIGH",
            length: 200,
            requiredDepth: 15.0,
            maxDepthCap: 6.0,
            options: ["Raise depth cap", "Reroute", "Lift station"]
        )
        let reachCard = SWMMLiftStationEngine.decisionOptions(forInfeasibleReach: infeasibleReach, in: baseFixture, standard: .awwa)
        check(reachCard.options.contains(where: { $0.kind == .liftStation }), "T6.1: Infeasible reach also offers lift station option")

        // Note: Ten States (.awwa) provides verifiable minVelocity (0.61 m/s), minInstalledPumps (2), standby (1);
        // maxVelocity has no binding Ten States clause, so engineer supplies engineerMaxVelocityMS explicitly.
        let completeSpec = SWMMLiftStationSpec(
            stationID: "LS-1",
            wetWellNodeID: "MH-BASIN",
            dischargeNodeID: "MH-HIGH",
            designFlowLPS: 25.0,
            forceMainLengthMeters: 200.0,
            forceMainDiameterMeters: 0.20,
            forceMainMaterial: "HDPE PE100",
            forceMainRoughness: 130.0,
            minorLossK: 4.0,
            engineerMaxVelocityMS: 2.50,
            numberOfPumps: 2,
            dutyPumpCount: 1,
            pumpCurve: SWMMLiftStationPumpCurve(
                curveType: .pump3,
                points: [
                    SWMMPumpCurvePoint(flowLPS: 0.0, headMeters: 22.0),
                    SWMMPumpCurvePoint(flowLPS: 25.0, headMeters: 18.0),
                    SWMMPumpCurvePoint(flowLPS: 40.0, headMeters: 14.0),
                    SWMMPumpCurvePoint(flowLPS: 55.0, headMeters: 8.0)
                ],
                minAllowedFlowLPS: 15.0,
                maxAllowedFlowLPS: 45.0
            ),
            wetWellPlanAreaM2: 12.0,
            startDepthMeters: 2.0,
            stopDepthMeters: 0.8,
            minimumSubmergenceMeters: 0.6,
            maxStartsPerHour: 8.0,
            staticLiftReference: .invert
        )

        let unconfirmedRes = SWMMLiftStationEngine.apply(spec: completeSpec, to: baseFixture, standard: .awwa, confirmed: false)
        if case .requiresConfirmation(let card) = unconfirmedRes {
            check(!card.appliedAutomatically, "T6.1: Unconfirmed apply returns requiresConfirmation without mutating model")
        } else {
            check(false, "T6.1: Unconfirmed apply must return .requiresConfirmation")
        }
        check(baseFixture.storages.isEmpty && baseFixture.pumps.isEmpty && baseFixture.curves.isEmpty && baseFixture.liftStations.isEmpty,
              "T6.1: Base model remains completely untouched when unconfirmed")

        // MARK: - T6.2: Missing inputs block generation and produce a question list
        let emptySpec = SWMMLiftStationSpec(stationID: "LS-EMPTY", wetWellNodeID: "MH-BASIN")
        let blockedRes = SWMMLiftStationEngine.apply(spec: emptySpec, to: baseFixture, standard: .awwa, confirmed: true)
        if case .blocked(let questions) = blockedRes {
            let fields = Set(questions.map(\.field))
            check(questions.count >= 15, "T6.2: Missing inputs produce comprehensive question list (got \(questions.count))")
            for requiredField in ["dischargeNodeID", "designFlowLPS", "forceMainLengthMeters", "forceMainDiameterMeters",
                                  "forceMainMaterial", "forceMainRoughness", "minorLossK", "engineerMaxVelocityMS",
                                  "numberOfPumps", "dutyPumpCount", "startDepthMeters", "stopDepthMeters",
                                  "wetWellActiveVolumeM3", "minimumSubmergenceMeters", "maxStartsPerHour", "pumpCurve"] {
                check(fields.contains(requiredField), "T6.2: Question list includes missing field '\(requiredField)'")
            }
        } else {
            check(false, "T6.2: Incomplete spec must be blocked even when confirmed=true")
        }

        // Verify peaking-factor derived design flow origin
        var pfSpec = completeSpec
        pfSpec.designFlowLPS = nil
        pfSpec.averageFlowLPS = 10.0
        pfSpec.peakingFactor = 2.5
        if let resolved = pfSpec.resolvedDesignFlow {
            check(abs(resolved.flowLPS - 25.0) < 1e-6 && resolved.origin == .derived,
                  "T6.2: averageFlow x peakingFactor resolves design flow as .derived (got \(resolved.flowLPS))")
        } else {
            check(false, "T6.2: Peaking factor failed to resolve design flow")
        }

        // MARK: - T6.3: Hand-computed system curve & pump curve intersection
        let qTarget = 30.0
        let qM3s = qTarget / 1000.0
        let handArea = Double.pi * 0.20 * 0.20 / 4.0
        let handV = qM3s / handArea
        let handHf = 10.67 * 500.0 * pow(qM3s, 1.852) / (pow(130.0, 1.852) * pow(0.20, 4.8704))
        let handHm = 5.0 * handV * handV / (2.0 * 9.80665)
        let handTotalHead = 10.0 + handHf + handHm

        let handCurve = SWMMLiftStationPumpCurve(
            curveType: .pump3,
            points: [
                SWMMPumpCurvePoint(flowLPS: 0.0, headMeters: handTotalHead + 6.0),
                SWMMPumpCurvePoint(flowLPS: 60.0, headMeters: handTotalHead - 6.0)
            ]
        )
        let opHW = SWMMLiftStationEngine.findOperatingPoint(
            staticLiftMeters: 10.0,
            lengthMeters: 500.0,
            diameterMeters: 0.20,
            roughness: 130.0,
            minorLossK: 5.0,
            equation: .hw,
            curve: handCurve,
            dutyPumpCount: 1
        )
        if let op = opHW {
            check(abs(op.flowLPS - qTarget) < 1e-4, String(format: "T6.3: H-W operating flow matches hand calc 30.0000 L/s (got %.6f)", op.flowLPS))
            check(abs(op.headMeters - handTotalHead) < 1e-4, String(format: "T6.3: H-W operating head matches hand calc %.4f m (got %.6f)", handTotalHead, op.headMeters))
            check(abs(op.frictionHead - handHf) < 1e-4, String(format: "T6.3: H-W friction head matches hand calc %.4f m (got %.6f)", handHf, op.frictionHead))
            check(abs(op.minorLossHead - handHm) < 1e-4, String(format: "T6.3: Minor loss head matches hand calc %.4f m (got %.6f)", handHm, op.minorLossHead))
        } else {
            check(false, "T6.3: Failed to find H-W operating point intersection")
        }

        let opDW = SWMMLiftStationEngine.findOperatingPoint(
            staticLiftMeters: 10.0,
            lengthMeters: 500.0,
            diameterMeters: 0.20,
            roughness: 0.05,
            minorLossK: 5.0,
            equation: .dw,
            curve: handCurve,
            dutyPumpCount: 1
        )
        check(opDW != nil && (opDW?.flowLPS ?? 0) > 25.0 && (opDW?.flowLPS ?? 0) < 35.0,
              "T6.3: Darcy-Weisbach force-main equation finds valid operating point (got \(opDW?.flowLPS ?? -1) L/s)")

        // MARK: - T6.4: Generated SWMM model has storage, PUMP, FORCE_MAIN and simulates without warnings
        let applyRes = SWMMLiftStationEngine.apply(spec: completeSpec, to: baseFixture, standard: .awwa, confirmed: true)
        var appliedModel: SWMMModel? = nil
        var appliedRecord: SWMMLiftStationRecord? = nil
        if case .applied(let m, let rec) = applyRes {
            appliedModel = m
            appliedRecord = rec
            check(m.storages.contains(where: { $0.id == "MH-BASIN" }), "T6.4: Generated model contains storage node MH-BASIN")
            check(m.pumps.contains(where: { $0.id == rec.pumpLinkID && $0.startupDepth == 2.0 && $0.shutoffDepth == 0.8 }),
                  "T6.4: Generated model contains PUMP link with start/stop depths")
            check(m.curves.contains(where: { $0.id == rec.curveID && $0.type == .pump3 }),
                  "T6.4: Generated model contains PUMP3 curve")
            check(m.conduits.contains(where: { $0.id == rec.forceMainConduitID && $0.shape == .forceMain }),
                  "T6.4: Generated model contains FORCE_MAIN conduit")
            check(!m.conduits.contains(where: { $0.id == "C-BASIN-OUT" }),
                  "T6.4: Direct uphill gravity conduit replaced by pump + force main")

            let sim = SWMMEngine().run(model: m)
            check(sim.succeeded, "T6.4: Generated lift-station SWMM model simulated cleanly: \(sim.errorMessage ?? "")")
            let comp = NetworkReviewer().reviewSWMMCompliance(model: m, results: sim, standard: .awwa)
            check(comp.swmmReportWarnings.isEmpty, "T6.4: SWMM simulation produced 0 warnings (got \(comp.swmmReportWarnings))")
            check(comp.swmmReportErrors.isEmpty, "T6.4: SWMM simulation produced 0 errors (got \(comp.swmmReportErrors))")
            var peakFMFlow = 0.0
            for p in 0..<sim.periodCount {
                if let q = sim.linkValue(id: rec.forceMainConduitID, parameter: .flow, period: p) {
                    peakFMFlow = max(peakFMFlow, abs(q))
                }
            }
            check(peakFMFlow > 10.0, String(format: "T6.4: Force main actively conveys pumped flow (peak=%.2f L/s)", peakFMFlow))

            let serialized = SWMMINPCodec().serialize(m)
            check(serialized.contains("[CURVES]"), "T6.4: Serialized .inp contains [CURVES] section")
            check(serialized.contains("FORCE_MAIN_EQUATION"), "T6.4: Serialized .inp contains FORCE_MAIN_EQUATION")
            check(serialized.contains("FORCE_MAIN"), "T6.4: Serialized .inp contains FORCE_MAIN cross-section")
            let reparsed = SWMMINPCodec().parse(text: serialized)
            check(reparsed.curves.count == m.curves.count, "T6.4: .inp round-trip preserved curves")
            check(reparsed.liftStations.count == 1, "T6.4: .inp round-trip preserved liftStations metadata")
            check(reparsed.conduits.contains(where: { $0.id == rec.forceMainConduitID && $0.shape == .forceMain }),
                  "T6.4: .inp round-trip preserved FORCE_MAIN shape")

            if let bundle = try? AIExportPackager().packageSWMM(
                model: m,
                results: sim,
                period: max(0, sim.periodCount - 1),
                options: AIExportOptions(projectName: "LiftStationTest", designStandard: .awwa)
            ) {
                let bundleText = String(decoding: bundle.zipData, as: UTF8.self)
                check(bundleText.contains("lift station"), "T6.4: AI bundle marks lift station elements")
                check(bundleText.contains("Pump,\(rec.pumpLinkID)"), "T6.4: AI bundle elements CSV includes Pump row")
                check(bundleText.contains("## 6. Lift Stations"), "T6.4: Design log includes Lift Stations section")
                check(bundleText.contains("| engineer |") && bundleText.contains("| standard |") && bundleText.contains("| derived |"),
                      "T6.4: Design log records engineer, standard, and derived origins")
            } else {
                check(false, "T6.4: AIExportPackager.packageSWMM threw unexpectedly")
            }

            let cleanReview = NetworkReviewer().review(swmmModel: m, results: sim, standard: .awwa)
            check(cleanReview.errorCount == 0, "T6.4: Clean lift-station model has 0 NetworkReviewer errors (got \(cleanReview.errorCount))")
            check(comp.liftStations.count == 1 && comp.liftStations[0].findings.isEmpty,
                  "T6.4: Compliance report lists clean lift station with 0 findings")
        } else {
            check(false, "T6.4: Confirmed complete lift station spec must apply cleanly")
        }

        // MARK: - T6.5: Cost comparison uses only engineer-supplied unit costs and refuses to run without them
        let noCostRes = SWMMLiftStationEngine.compareCosts(
            deepTrenchLengthMeters: 200,
            deepTrenchDepthMeters: 15,
            forceMainLengthMeters: 200,
            engineerCosts: nil
        )
        if case .blocked(let missing) = noCostRes {
            check(missing.count == 6, "T6.5: Nil unit costs blocked with 6 missing cost questions (got \(missing.count))")
        } else {
            check(false, "T6.5: Cost comparison must refuse to run without engineer unit costs")
        }

        let partialCosts = SWMMLiftStationEngineerUnitCosts(
            currency: "USD",
            deepTrenchExcavationPerM3: 45.0,
            deepTrenchShoringPerMeter: 350.0,
            deepTrenchPipePerMeter: 180.0,
            deepTrenchWidthMeters: 2.0,
            liftStationCivilMechanicalLumpSum: 120_000.0,
            forceMainPerMeter: nil
        )
        let partialCostRes = SWMMLiftStationEngine.compareCosts(
            deepTrenchLengthMeters: 200,
            deepTrenchDepthMeters: 15,
            forceMainLengthMeters: 200,
            engineerCosts: partialCosts
        )
        if case .blocked(let missing) = partialCostRes {
            check(missing.count == 1 && missing[0].field == "forceMainPerMeter",
                  "T6.5: Partial unit costs blocked specifically on missing forceMainPerMeter")
        } else {
            check(false, "T6.5: Partial unit costs must block cost comparison")
        }

        var fullCosts = partialCosts
        fullCosts.forceMainPerMeter = 160.0
        let fullCostRes = SWMMLiftStationEngine.compareCosts(
            deepTrenchLengthMeters: 200,
            deepTrenchDepthMeters: 15,
            forceMainLengthMeters: 200,
            engineerCosts: fullCosts
        )
        if case .computed(let cmp) = fullCostRes {
            check(abs(cmp.deepTrenchExcavationVolumeM3 - 6000.0) < 1e-6, "T6.5: Excavation volume == 6000 m³")
            check(abs(cmp.deepTrenchTotalCost - 376_000.0) < 1e-6, "T6.5: Deep-trench cost == 376,000 USD (got \(cmp.deepTrenchTotalCost))")
            check(abs(cmp.liftStationTotalCost - 152_000.0) < 1e-6, "T6.5: Lift station cost == 152,000 USD (got \(cmp.liftStationTotalCost))")
            check(cmp.lowerCostOption == "lift station", "T6.5: Lower cost option correctly identified as lift station")
        } else {
            check(false, "T6.5: Complete engineer unit costs must compute cost comparison")
        }

        // MARK: - T6.6: Review findings fire for cycle time, velocity, operating-point violations, and missing inputs
        let badSpec = SWMMLiftStationSpec(
            stationID: "LS-BAD",
            wetWellNodeID: "MH-BASIN",
            dischargeNodeID: "MH-HIGH",
            designFlowLPS: 35.0,
            forceMainLengthMeters: 200.0,
            forceMainDiameterMeters: 0.60,
            forceMainMaterial: "HDPE PE100",
            forceMainRoughness: 130.0,
            minorLossK: 4.0,
            engineerMaxVelocityMS: 2.50,
            numberOfPumps: 1,
            dutyPumpCount: 1,
            pumpCurve: SWMMLiftStationPumpCurve(
                curveType: .pump3,
                points: [
                    SWMMPumpCurvePoint(flowLPS: 0.0, headMeters: 16.0),
                    SWMMPumpCurvePoint(flowLPS: 15.0, headMeters: 13.0),
                    SWMMPumpCurvePoint(flowLPS: 25.0, headMeters: 9.0)
                ],
                minAllowedFlowLPS: 20.0,
                maxAllowedFlowLPS: 24.0
            ),
            wetWellActiveVolumeM3: 0.5,
            startDepthMeters: 1.5,
            stopDepthMeters: 0.5,
            minimumSubmergenceMeters: 0.8,
            maxStartsPerHour: 6.0,
            staticLiftReference: .invert
        )
        if case .applied(var badModel, _) = SWMMLiftStationEngine.apply(spec: badSpec, to: makeBasinFixture(), standard: .awwa, confirmed: true) {
            let incompleteRecord = SWMMLiftStationRecord(
                spec: SWMMLiftStationSpec(stationID: "LS-INCOMPLETE", wetWellNodeID: "MH-UP"),
                standardName: DesignStandard.awwa.rawValue,
                storageNodeID: "MH-UP",
                manifoldNodeID: "",
                pumpLinkID: "",
                forceMainConduitID: "",
                curveID: "",
                inputAudit: [],
                hydraulicResult: nil,
                missingInputs: SWMMLiftStationEngine.validateInputs(spec: SWMMLiftStationSpec(stationID: "LS-INCOMPLETE", wetWellNodeID: "MH-UP"), in: badModel, standard: .awwa),
                createdTimestamp: "2026-12-13T00:00:00Z"
            )
            badModel.liftStations.append(incompleteRecord)

            let badReview = NetworkReviewer().review(swmmModel: badModel, results: nil, standard: .awwa)
            let titles = badReview.issues.map(\.title)
            check(titles.contains(where: { $0.contains("cycle time") || $0.contains("starts per hour") }),
                  "T6.6: NetworkReviewer fired wet-well cycle time / starts-per-hour violation")
            check(titles.contains(where: { $0.contains("velocity out of range") }),
                  "T6.6: NetworkReviewer fired force-main velocity out-of-range violation")
            check(titles.contains(where: { $0.contains("operating point below design flow") }),
                  "T6.6: NetworkReviewer fired operating point below design flow violation")
            check(titles.contains(where: { $0.contains("operating point outside pump curve range") }),
                  "T6.6: NetworkReviewer fired operating point outside pump curve POR violation")
            check(titles.contains(where: { $0.contains("minimum submergence violated") }),
                  "T6.6: NetworkReviewer fired minimum submergence violation")
            check(titles.contains(where: { $0.contains("redundancy rule violated") }),
                  "T6.6: NetworkReviewer fired redundancy rule violation")
            check(titles.contains(where: { $0.contains("LS-INCOMPLETE missing inputs") }),
                  "T6.6: NetworkReviewer fired missing-inputs finding for incomplete station")

            let badComp = NetworkReviewer().reviewSWMMCompliance(model: badModel, results: nil, standard: .awwa)
            check(badComp.liftStations.count == 2, "T6.6: Compliance summary lists both lift stations")
            if let incEntry = badComp.liftStations.first(where: { $0.stationID == "LS-INCOMPLETE" }) {
                check(!incEntry.missingInputs.isEmpty, "T6.6: Compliance summary exposes missing inputs as explicit questions")
            } else {
                check(false, "T6.6: Compliance summary missing LS-INCOMPLETE entry")
            }
        } else {
            check(false, "T6.6: Failed to build violating lift-station fixture")
        }

        // MARK: - Follow-up 1 (T6.7): Sourced standard table audit — verifiable source or nil ("no source")
        for std in DesignStandard.allCases {
            let r = std.liftStationRules
            if r.minForceMainVelocityMS.value != nil {
                check(r.minForceMainVelocityMS.isSourced && r.minForceMainVelocityMS.sourceReference != "no source",
                      "T6.7: \(std.shortName) minVelocity has verifiable source")
            } else {
                check(r.minForceMainVelocityMS.sourceReference == "no source",
                      "T6.7: \(std.shortName) nil minVelocity reports 'no source'")
            }
            if r.maxForceMainVelocityMS.value != nil {
                check(r.maxForceMainVelocityMS.isSourced && r.maxForceMainVelocityMS.sourceReference != "no source",
                      "T6.7: \(std.shortName) maxVelocity has verifiable source")
            } else {
                check(r.maxForceMainVelocityMS.sourceReference == "no source",
                      "T6.7: \(std.shortName) nil maxVelocity reports 'no source'")
            }
            if r.minInstalledPumps.value != nil {
                check(r.minInstalledPumps.isSourced && r.minInstalledPumps.sourceReference != "no source",
                      "T6.7: \(std.shortName) minInstalledPumps has verifiable source")
            } else {
                check(r.minInstalledPumps.sourceReference == "no source",
                      "T6.7: \(std.shortName) nil minInstalledPumps reports 'no source'")
            }
            if r.standbyPumpsRequired.value != nil {
                check(r.standbyPumpsRequired.isSourced && r.standbyPumpsRequired.sourceReference != "no source",
                      "T6.7: \(std.shortName) standbyPumpsRequired has verifiable source")
            } else {
                check(r.standbyPumpsRequired.sourceReference == "no source",
                      "T6.7: \(std.shortName) nil standbyPumpsRequired reports 'no source'")
            }
        }
        // Verify unsourced fields surface as explicit engineer questions for İLBANK & WHO
        var noEngLimitsSpec = completeSpec
        noEngLimitsSpec.engineerMinVelocityMS = nil
        noEngLimitsSpec.engineerMaxVelocityMS = nil
        noEngLimitsSpec.engineerMinInstalledPumps = nil
        noEngLimitsSpec.engineerStandbyPumpsRequired = nil
        let ilbankQs = Set(SWMMLiftStationEngine.validateInputs(spec: noEngLimitsSpec, in: baseFixture, standard: .ilbank).map(\.field))
        check(ilbankQs.contains("engineerMinVelocityMS") && ilbankQs.contains("engineerMaxVelocityMS")
              && ilbankQs.contains("engineerMinInstalledPumps") && ilbankQs.contains("engineerStandbyPumpsRequired"),
              "T6.7: Unsourced İLBANK rules surface as 4 explicit engineer questions")
        let awwaQs = Set(SWMMLiftStationEngine.validateInputs(spec: noEngLimitsSpec, in: baseFixture, standard: .awwa).map(\.field))
        check(!awwaQs.contains("engineerMinVelocityMS") && !awwaQs.contains("engineerMinInstalledPumps") && !awwaQs.contains("engineerStandbyPumpsRequired")
              && awwaQs.contains("engineerMaxVelocityMS"),
              "T6.7: Ten States (.awwa) uses sourced minV/minPumps/standby and asks only for unsourced maxVelocity")

        // MARK: - Follow-up 4 (T6.8): Manufacturer-style 7-point PUMP3 curve round-trip & point-order validation
        let dupHeadCurve = SWMMLiftStationPumpCurve(
            curveType: .pump3,
            points: [
                SWMMPumpCurvePoint(flowLPS: 0, headMeters: 20.0),
                SWMMPumpCurvePoint(flowLPS: 15, headMeters: 20.0), // duplicate head invalid for SWMM PUMP3
                SWMMPumpCurvePoint(flowLPS: 30, headMeters: 12.0)
            ]
        )
        check(!dupHeadCurve.validateSWMMPump3Ordering().isEmpty,
              "T6.8: Duplicate head values rejected by PUMP3 ordering validator")

        let mfgCurve = SWMMPumpCurveTemplate.templates[1].curve // 7-point manufacturer-style curve (ascending Flow, descending Head)
        var mfgSpec = completeSpec
        mfgSpec.stationID = "LS-MFG7"
        mfgSpec.pumpCurve = mfgCurve
        if case .applied(let mfgModel, let mfgRec) = SWMMLiftStationEngine.apply(spec: mfgSpec, to: makeBasinFixture(), standard: .awwa, confirmed: true) {
            if let crv = mfgModel.curves.first(where: { $0.id == mfgRec.curveID }) {
                check(crv.points.count == 7, "T6.8: 7-point manufacturer-style curve written to [CURVES]")
                let strictlyAscendingX = zip(crv.points, crv.points.dropFirst()).allSatisfy { $0.x < $1.x }
                check(strictlyAscendingX, "T6.8: PUMP3 [CURVES] X-values (Head) are strictly ascending for SWMM")
            } else {
                check(false, "T6.8: Manufacturer curve missing from model.curves")
            }
            let inpText = SWMMINPCodec().serialize(mfgModel)
            let reparsedMfg = SWMMINPCodec().parse(text: inpText)
            if let rCrv = reparsedMfg.curves.first(where: { $0.id == mfgRec.curveID }) {
                check(rCrv.points.count == 7 && zip(rCrv.points, rCrv.points.dropFirst()).allSatisfy { $0.x < $1.x },
                      "T6.8: 7-point PUMP3 curve survived .inp round-trip with strictly ascending Head order")
            } else {
                check(false, "T6.8: Reparsed model missing 7-point curve")
            }
            let mfgSim = SWMMEngine().run(model: reparsedMfg)
            let mfgComp = NetworkReviewer().reviewSWMMCompliance(model: reparsedMfg, results: mfgSim, standard: .awwa)
            check(mfgSim.succeeded && mfgComp.swmmReportWarnings.isEmpty && mfgComp.swmmReportErrors.isEmpty,
                  "T6.8: 7-point manufacturer PUMP3 curve simulates cleanly with 0 warnings/0 errors")
        } else {
            check(false, "T6.8: 7-point manufacturer-style curve spec failed to apply")
        }

        // MARK: - Follow-up 3 (T6.9): Real/Showcase SWMM fixture (uyuflow_SWMM_Showcase.inp)
        let showcaseURL = URL(fileURLWithPath: FileManager.default.currentDirectoryPath)
            .appendingPathComponent("Resources/Samples/uyuflow_SWMM_Showcase.inp")
        if FileManager.default.fileExists(atPath: showcaseURL.path),
           let showcaseRaw = try? SWMMINPCodec().parse(url: showcaseURL) {
            let beforeAuto = NetworkAutoDesigner().autoDesignSWMM(model: showcaseRaw, standard: .awwa)
            let showcaseModel = beforeAuto.model
            let beforeSim = beforeAuto.results
            func invertMap(of model: SWMMModel) -> [String: Double] {
                var map: [String: Double] = [:]
                for j in model.junctions { map[j.id] = j.invertElev }
                for o in model.outfalls { map[o.id] = o.invertElev }
                for s in model.storages { map[s.id] = s.invertElev }
                return map
            }
            let beforeInv = invertMap(of: showcaseModel)
            let beforeAdverse = showcaseModel.conduits.filter { c in
                guard let z1 = beforeInv[c.fromNode], let z2 = beforeInv[c.toNode] else { return false }
                return (z1 + c.inOffset) < (z2 + c.outOffset)
            }.count
            let beforeCost = beforeAuto.estimatedCostUSD

            // Pick lowest-elevation junction and a higher upstream target (static lift ~5-14 m) to test lift station on Showcase
            if let lowJ = showcaseModel.junctions.min(by: { $0.invertElev < $1.invertElev }),
               let highJ = showcaseModel.junctions.first(where: { ($0.invertElev - lowJ.invertElev) >= 5.0 && ($0.invertElev - lowJ.invertElev) <= 14.0 }) {
                let dx = highJ.x - lowJ.x
                let dy = highJ.y - lowJ.y
                let fmLen = max(120.0, hypot(dx, dy))
                let showcaseSpec = SWMMLiftStationSpec(
                    stationID: "LS-SHOWCASE",
                    wetWellNodeID: lowJ.id,
                    dischargeNodeID: highJ.id,
                    designFlowLPS: 20.0, // test placeholder input
                    forceMainLengthMeters: fmLen,
                    forceMainDiameterMeters: 0.20,
                    forceMainMaterial: "HDPE PE100 (test placeholder)",
                    forceMainRoughness: 140.0,
                    minorLossK: 4.5,
                    engineerMaxVelocityMS: 2.50,
                    numberOfPumps: 2,
                    dutyPumpCount: 1,
                    pumpCurve: SWMMPumpCurveTemplate.templates[1].curve,
                    wetWellPlanAreaM2: 10.0,
                    startDepthMeters: 1.8,
                    stopDepthMeters: 0.7,
                    minimumSubmergenceMeters: 0.5,
                    maxStartsPerHour: 8.0,
                    staticLiftReference: .invert
                )
                if case .applied(let afterShowcase, let scRec) = SWMMLiftStationEngine.apply(spec: showcaseSpec, to: showcaseModel, standard: .awwa, confirmed: true) {
                    let afterSim = SWMMEngine().run(model: afterShowcase)
                    let afterComp = NetworkReviewer().reviewSWMMCompliance(model: afterShowcase, results: afterSim, standard: .awwa)
                    let afterInv = invertMap(of: afterShowcase)
                    let afterAdverse = afterShowcase.conduits.filter { c in
                        guard c.shape != .forceMain, let z1 = afterInv[c.fromNode], let z2 = afterInv[c.toNode] else { return false }
                        return (z1 + c.inOffset) < (z2 + c.outOffset)
                    }.count
                    check(afterSim.succeeded, "T6.9: uyuflow_SWMM_Showcase lift-station model simulated cleanly")
                    check(afterComp.swmmReportWarnings.isEmpty, "T6.9: uyuflow_SWMM_Showcase lift-station produced 0 SWMM warnings (got \(afterComp.swmmReportWarnings))")
                    check((scRec.hydraulicResult?.operatingFlowLPS ?? 0) > 10.0, "T6.9: uyuflow_SWMM_Showcase lift-station resolved valid operating point")
                    if let h = scRec.hydraulicResult {
                        print(String(format: "   -> Showcase (%@ -> %@, L=%.0fm, Hstat=%.2fm): opQ=%.2f L/s, opH=%.2f m, v=%.2f m/s, Tmin=%.1f min, starts/hr=%.2f, warnings=%d (adverse before=%d after=%d, beforeCost=%.0f, beforeOK=%@, nodes=%d)",
                                     lowJ.id, highJ.id, fmLen, h.staticLiftMeters,
                                     h.operatingFlowLPS ?? 0, h.operatingHeadMeters ?? 0,
                                     h.forceMainVelocityMS ?? 0, h.minCycleTimeMinutes ?? 0, h.maxStartsPerHourComputed ?? 0,
                                     afterComp.swmmReportWarnings.count, beforeAdverse, afterAdverse, beforeCost, beforeSim.succeeded ? "yes" : "no", afterShowcase.allNodeIDs.count))
                    }
                } else {
                    check(false, "T6.9: Failed to apply lift station to uyuflow_SWMM_Showcase")
                }
            }
        } else {
            check(false, "T6.9: Resources/Samples/uyuflow_SWMM_Showcase.inp not found")
        }

        // MARK: - Follow-up 5 (T6.10): >=100-node SWMM network lift-station simulation with 0 warnings
        var largeModel = SWMMModel()
        largeModel.options.flowUnits = .lps
        largeModel.options.routingModel = .dynwave
        largeModel.options.forceMainEquation = .hw
        largeModel.options.startDate = "01/01/2025"
        largeModel.options.startTime = "00:00:00"
        largeModel.options.reportStartDate = "01/01/2025"
        largeModel.options.reportStartTime = "00:00:00"
        largeModel.options.endDate = "01/01/2025"
        largeModel.options.endTime = "04:00:00"
        largeModel.options.reportStep = "00:15:00"
        largeModel.options.routingStep = "00:00:05"

        // Trunk 1: MH-1..MH-60 descending from invert 120.0 -> 90.5 (basin at MH-60)
        for i in 1...60 {
            let inv = 120.5 - Double(i) * 0.5
            let gnd = inv + 3.0
            largeModel.junctions.append(SWMMJunction(
                id: "MH-\(i)", x: Double(i) * 40.0, y: 0.0,
                invertElev: inv, maxDepth: 3.0, baseInflow: 0.35,
                groundRaw: gnd, groundDesign: gnd
            ))
            if i > 1 {
                largeModel.conduits.append(SWMMConduit(
                    id: "C-\(i - 1)", fromNode: "MH-\(i - 1)", toNode: "MH-\(i)",
                    length: 40.0, roughness: 0.013, geom1: 0.35
                ))
            }
        }
        // Ridge + Trunk 2: MH-61 (invert 102.0, +11.5 m above basin MH-60) descending to MH-119 -> OF-1
        for i in 61...119 {
            let inv = 102.0 - Double(i - 61) * 0.4
            let gnd = inv + 3.0
            largeModel.junctions.append(SWMMJunction(
                id: "MH-\(i)", x: Double(i) * 40.0, y: 0.0,
                invertElev: inv, maxDepth: 3.0, baseInflow: 0.25,
                groundRaw: gnd, groundDesign: gnd
            ))
            if i > 61 {
                largeModel.conduits.append(SWMMConduit(
                    id: "C-\(i - 1)", fromNode: "MH-\(i - 1)", toNode: "MH-\(i)",
                    length: 40.0, roughness: 0.013, geom1: 0.40
                ))
            }
        }
        largeModel.outfalls.append(SWMMOutfall(id: "OF-1", x: 120.0 * 40.0, y: 0.0, invertElev: 78.0, outfallType: .free, groundRaw: 81.0, groundDesign: 81.0))
        largeModel.conduits.append(SWMMConduit(id: "C-119", fromNode: "MH-119", toNode: "OF-1", length: 40.0, roughness: 0.013, geom1: 0.45))
        // Uphill gravity conduit between basin MH-60 and ridge MH-61 (to be replaced by lift station)
        largeModel.conduits.append(SWMMConduit(id: "C-BASIN-60", fromNode: "MH-60", toNode: "MH-61", length: 180.0, roughness: 0.013, geom1: 0.35))

        check(largeModel.allNodeIDs.count == 120, "T6.10: Large network has 120 nodes (>=100)")

        let largeSpec = SWMMLiftStationSpec(
            stationID: "LS-120",
            wetWellNodeID: "MH-60",
            dischargeNodeID: "MH-61",
            designFlowLPS: 25.0,
            forceMainLengthMeters: 180.0,
            forceMainDiameterMeters: 0.20,
            forceMainMaterial: "HDPE PE100",
            forceMainRoughness: 140.0,
            minorLossK: 4.5,
            engineerMaxVelocityMS: 2.50,
            numberOfPumps: 2,
            dutyPumpCount: 1,
            pumpCurve: SWMMPumpCurveTemplate.templates[1].curve,
            wetWellPlanAreaM2: 14.0,
            startDepthMeters: 2.0,
            stopDepthMeters: 0.8,
            minimumSubmergenceMeters: 0.6,
            maxStartsPerHour: 8.0,
            staticLiftReference: .invert
        )
        if case .applied(let largeApplied, let largeRec) = SWMMLiftStationEngine.apply(spec: largeSpec, to: largeModel, standard: .awwa, confirmed: true) {
            let largeRoundTrip = SWMMINPCodec().parse(text: SWMMINPCodec().serialize(largeApplied))
            let largeSim = SWMMEngine().run(model: largeRoundTrip)
            let largeComp = NetworkReviewer().reviewSWMMCompliance(model: largeRoundTrip, results: largeSim, standard: .awwa)
            var peakQ120 = 0.0
            for p in 0..<largeSim.periodCount {
                if let q = largeSim.linkValue(id: largeRec.forceMainConduitID, parameter: .flow, period: p) {
                    peakQ120 = max(peakQ120, abs(q))
                }
            }
            check(largeRoundTrip.allNodeIDs.count >= 100, "T6.10: Simulated large network has \(largeRoundTrip.allNodeIDs.count) nodes (>=100)")
            check(largeSim.succeeded, "T6.10: 120-node lift-station SWMM model simulated cleanly: \(largeSim.errorMessage ?? "")")
            check(largeComp.swmmReportWarnings.isEmpty, "T6.10: 120-node SWMM simulation produced 0 warnings (got \(largeComp.swmmReportWarnings))")
            check(largeComp.swmmReportErrors.isEmpty, "T6.10: 120-node SWMM simulation produced 0 errors")
            check(peakQ120 > 10.0, String(format: "T6.10: 120-node force main actively conveys pumped flow (peak=%.2f L/s)", peakQ120))
            if let h = largeRec.hydraulicResult {
                print(String(format: "   -> 120-Node SWMM Network: nodes=%d, opQ=%.2f L/s, opH=%.2f m, v=%.2f m/s, peakFM=%.2f L/s, massErr=%.3f%%, warnings=%d",
                             largeRoundTrip.allNodeIDs.count, h.operatingFlowLPS ?? 0, h.operatingHeadMeters ?? 0,
                             h.forceMainVelocityMS ?? 0, peakQ120, largeSim.flowRoutingErrorPct, largeComp.swmmReportWarnings.count))
            }
        } else {
            check(false, "T6.10: 120-node lift-station spec failed to apply")
        }

        if let m = appliedModel, let rec = appliedRecord, let h = rec.hydraulicResult {
            print(String(format: "   -> Lift Station T1–T6 OK (opQ=%.2f L/s, opH=%.2f m, v=%.2f m/s, Tmin=%.1f min, nodes=%d, pumps=%d)",
                         h.operatingFlowLPS ?? 0, h.operatingHeadMeters ?? 0, h.forceMainVelocityMS ?? 0,
                         h.minCycleTimeMinutes ?? 0, m.allNodeIDs.count, m.pumps.count))
        }
    }
}
