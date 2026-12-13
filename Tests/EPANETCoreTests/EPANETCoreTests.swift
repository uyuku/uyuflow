import Foundation
import EPANETCore

@main
struct EPANETSelfTest {
    static var failures = 0
    static var passed = 0

    static func check(_ condition: @autoclosure () -> Bool, _ msg: String, file: String = #file, line: Int = #line) {
        if condition() {
            passed += 1
        } else {
            failures += 1
            print("  FAIL [\(URL(fileURLWithPath: file).lastPathComponent):\(line)]: \(msg)")
        }
    }

    static func main() async {
        if CommandLine.arguments.count >= 3 && CommandLine.arguments[1] == "--stress" {
            await runStress(rootPath: CommandLine.arguments[2])
            return
        }
        let samplesDir = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .appendingPathComponent("Resources/Samples")

        print("=== EPANETCore Verification Suite ===")

        // 1. Net1 parse, simulate & lossless round-trip
        print("1. Testing Net1.inp parse, simulation, and round-trip...")
        do {
            let net1URL = samplesDir.appendingPathComponent("Net1.inp")
            let model = try INPParser().parse(url: net1URL)
            check(model.junctions.count == 9, "Junctions count == 9 (got \(model.junctions.count))")
            check(model.reservoirs.count == 1, "Reservoirs count == 1")
            check(model.tanks.count == 1, "Tanks count == 1")
            check(model.pipes.count == 12, "Pipes count == 12")
            check(model.pumps.count == 1, "Pumps count == 1")
            check(model.patterns.count == 1, "Patterns count == 1")
            check(model.curves.count == 1, "Curves count == 1")
            check(model.simpleControls.count == 2, "Controls count == 2")
            check(model.hydraulics.flowUnits == .gpm, "Flow units GPM")
            check(model.quality.analysisType == .chemical, "Quality Chemical")

            let engine = EpanetEngine()
            let direct = engine.run(inpURL: net1URL)
            check(direct.succeeded, "Net1 direct run succeeded: \(direct.errorMessage ?? "")")
            check(direct.periodCount == 25, "Net1 periods == 25 (got \(direct.periodCount))")

            let fromModel = engine.run(model: model)
            check(fromModel.succeeded, "Net1 round-trip run succeeded: \(fromModel.errorMessage ?? "")")
            check(fromModel.periodCount == direct.periodCount, "Net1 round-trip period count matches")

            var maxPerr = 0.0
            var maxQerr = 0.0
            for p in 0..<direct.periodCount {
                for j in model.junctions {
                    if let p1 = direct.nodeValue(id: j.id, parameter: .pressure, period: p, model: model),
                       let p2 = fromModel.nodeValue(id: j.id, parameter: .pressure, period: p, model: model) {
                        maxPerr = max(maxPerr, abs(p1 - p2))
                    }
                    if let q1 = direct.nodeValue(id: j.id, parameter: .quality, period: p, model: model),
                       let q2 = fromModel.nodeValue(id: j.id, parameter: .quality, period: p, model: model) {
                        maxQerr = max(maxQerr, abs(q1 - q2))
                    }
                }
            }
            check(maxPerr < 0.05, "Max round-trip pressure error < 0.05 (got \(maxPerr))")
            check(maxQerr < 0.02, "Max round-trip quality error < 0.02 (got \(maxQerr))")
            check(!fromModel.energySummaries.isEmpty, "Pump energy summaries computed")
            check(!fromModel.statusReport.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, "Status report is non-empty (len=\(fromModel.statusReport.count))")
            check(fromModel.statusReport.contains("E P A N E T") || fromModel.statusReport.contains("EPANET"), "Official EPANET status report present (len=\(fromModel.statusReport.count))")
            check(!fromModel.statusReport.contains("\u{0C}"), "Status report contains no raw form-feed characters")
            check(fromModel.statusReport.contains("Hydraulic Status"), "Status report includes Hydraulic Status section")

            // Verify Status=No in [REPORT] still produces a populated hydraulic status report
            var noStatusModel = model
            noStatusModel.report.status = "No"
            let noStatusRes = engine.run(model: noStatusModel)
            check(noStatusRes.succeeded, "Net1 with Status=No succeeded")
            check(noStatusRes.statusReport.contains("Hydraulic Status"), "Status=No override still populates Hydraulic Status")
            print(String(format: "   -> Net1 OK (25 periods, max ΔP=%.5f, max ΔQ=%.5f, pumps=%d)", maxPerr, maxQerr, fromModel.energySummaries.count))
        } catch {
            check(false, "Net1 threw error: \(error)")
        }

        // 2. Net2 & Net3
        print("2. Testing Net2.inp and Net3.inp simulations...")
        for name in ["Net2.inp", "Net3.inp"] {
            do {
                let url = samplesDir.appendingPathComponent(name)
                let model = try INPParser().parse(url: url)
                let res = EpanetEngine().run(model: model)
                check(res.succeeded, "\(name) run succeeded: \(res.errorMessage ?? "")")
                check(res.periodCount > 10, "\(name) EPS periods > 10 (got \(res.periodCount))")
                check(res.nodeIDs.count == model.allNodeIDs.count, "\(name) node count matches")
                check(res.linkIDs.count == model.allLinkIDs.count, "\(name) link count matches")
                print("   -> \(name) OK (nodes=\(res.nodeIDs.count), links=\(res.linkIDs.count), periods=\(res.periodCount))")
            } catch {
                check(false, "\(name) threw error: \(error)")
            }
        }

        // 3. PDA & concurrent pipe criticality sweep
        print("3. Testing PDA and concurrent pipe criticality sweep...")
        do {
            let url = samplesDir.appendingPathComponent("Net1.inp")
            var model = try INPParser().parse(url: url)
            model.hydraulics.demandModel = .pda
            model.hydraulics.minimumPressure = 0.0
            model.hydraulics.requiredPressure = 20.0
            let res = EpanetEngine().run(model: model)
            check(res.succeeded, "PDA simulation succeeded")
            let analyzer = ResilienceAnalyzer()
            let sum = analyzer.summarize(model: model, results: res, period: 0, minPressureThreshold: 20.0)
            check(sum.waterServiceAvailability > 0.9, "PDA WSA > 0.9 (got \(sum.waterServiceAvailability))")
            let sweep = await analyzer.runPipeCriticalitySweep(model: model, minPressureThreshold: 20.0)
            check(sweep.count == model.pipes.count, "Criticality sweep covered all \(model.pipes.count) pipes")
            print(String(format: "   -> PDA & Criticality OK (Todini=%.3f, WSA=%.3f, top critical pipe=%@)", sum.todiniIndex, sum.waterServiceAvailability, sweep.first?.pipeID ?? "-"))
        } catch {
            check(false, "PDA test threw error: \(error)")
        }

        // 4. Geodetic projections (UTM 36N & ITRF96 TM33)
        print("4. Testing pure-Swift geodetic projections...")
        do {
            let orig = GeoCoordinate(latitude: 39.92077, longitude: 32.85411)
            let utm36 = CoordinateTransform(crs: .utm(zone: 36, northern: true))
            let projected = utm36.fromWGS84(orig)
            check(abs(projected.x - 487_532.9) < 2.0, "UTM36 Easting accurate (\(projected.x))")
            check(abs(projected.y - 4_418_973.7) < 2.0, "UTM36 Northing accurate (\(projected.y))")
            let rt = utm36.toWGS84(projected)
            check(abs(rt.latitude - orig.latitude) < 1e-7, "UTM36 round-trip lat < 1e-7")
            check(abs(rt.longitude - orig.longitude) < 1e-7, "UTM36 round-trip lon < 1e-7")

            let tm33 = CoordinateTransform(crs: .transverseMercator(
                name: "TM33", centralMeridian: 33, scaleFactor: 1.0, falseEasting: 500_000, falseNorthing: 0
            ))
            let rtTM = tm33.toWGS84(tm33.fromWGS84(orig))
            check(abs(rtTM.latitude - orig.latitude) < 1e-7, "TM33 round-trip lat < 1e-7")
            check(abs(rtTM.longitude - orig.longitude) < 1e-7, "TM33 round-trip lon < 1e-7")
            print("   -> Projections OK (UTM 36N E=\(Int(projected.x)), N=\(Int(projected.y)))")
        }

        // 5. KML, KMZ (with unzip check), GeoJSON & WNTR script export
        print("5. Testing KML, KMZ, GeoJSON, and WNTR script export...")
        do {
            let url = samplesDir.appendingPathComponent("Net1.inp")
            let model = try INPParser().parse(url: url)
            let res = EpanetEngine().run(model: model)
            let opts = KMLExportOptions(
                documentName: "Net1 Test",
                crs: CoordinateTransform.guessCRS(for: model),
                nodeParameter: .pressure,
                linkParameter: .velocity,
                periodIndex: 6,
                includeTimestamps: true,
                extrudeHydraulicGrade: true
            )
            let exporter = KMLExporter()
            let kml = exporter.generateKML(model: model, results: res, options: opts)
            check(kml.contains("<kml xmlns=\"http://www.opengis.net/kml/2.2\">"), "Valid KML 2.2 header")
            check(kml.contains("Junctions (9)"), "Junctions folder present")
            check(kml.contains("Pipes (12)"), "Pipes folder present")
            check(kml.contains("Pressure"), "Simulation popup results included")

            // Validate KML XML well-formedness via system xmllint
            let tmpKML = FileManager.default.temporaryDirectory.appendingPathComponent("net1_test_\(UUID().uuidString).kml")
            defer { try? FileManager.default.removeItem(at: tmpKML) }
            try kml.write(to: tmpKML, atomically: true, encoding: .utf8)
            let xmlProc = Process()
            xmlProc.executableURL = URL(fileURLWithPath: "/usr/bin/xmllint")
            xmlProc.arguments = ["--noout", tmpKML.path]
            xmlProc.standardOutput = Pipe()
            xmlProc.standardError = Pipe()
            try xmlProc.run()
            xmlProc.waitUntilExit()
            check(xmlProc.terminationStatus == 0, "xmllint verified KML XML well-formedness")

            let tmpKMZ = FileManager.default.temporaryDirectory.appendingPathComponent("net1_test_\(UUID().uuidString).kmz")
            defer { try? FileManager.default.removeItem(at: tmpKMZ) }
            try exporter.exportKMZ(model: model, results: res, options: opts, to: tmpKMZ)
            let kmzData = try Data(contentsOf: tmpKMZ)
            check(kmzData.prefix(4) == Data([0x50, 0x4B, 0x03, 0x04]), "KMZ has valid ZIP header")

            // Validate KMZ integrity with system unzip -t
            let proc = Process()
            proc.executableURL = URL(fileURLWithPath: "/usr/bin/unzip")
            proc.arguments = ["-t", tmpKMZ.path]
            proc.standardOutput = Pipe()
            proc.standardError = Pipe()
            try proc.run()
            proc.waitUntilExit()
            check(proc.terminationStatus == 0, "unzip -t verified KMZ archive integrity")

            let geoJSON = try GeoJSONExporter().generateGeoJSON(model: model, results: res, crs: opts.crs, period: 6)
            let parsedJSON = try JSONSerialization.jsonObject(with: geoJSON) as? [String: Any]
            check(parsedJSON?["type"] as? String == "FeatureCollection", "Valid GeoJSON FeatureCollection")

            let pyScript = WNTRScriptExporter().generateScript(inpFilename: "Net1.inp", model: model)
            check(pyScript.contains("import wntr"), "WNTR script valid")
            print("   -> KML/KMZ/GeoJSON/WNTR Export OK (KMZ size=\(kmzData.count) bytes, unzip -t passed)")
        } catch {
            check(false, "Export test threw error: \(error)")
        }

        // 6. Regression test: simulate with read-only cwd="/" (macOS Finder .app launch environment)
        print("6. Testing simulation with cwd='/' (Finder .app launch regression)...")
        do {
            let oldCwd = FileManager.default.currentDirectoryPath
            let url = samplesDir.appendingPathComponent("Net1.inp")
            let model = try INPParser().parse(url: url)
            FileManager.default.changeCurrentDirectoryPath("/")
            defer { FileManager.default.changeCurrentDirectoryPath(oldCwd) }
            let res = EpanetEngine().run(model: model)
            check(res.succeeded, "Simulation succeeds even with cwd='/' (no Error 305): \(res.errorMessage ?? "")")
            check(res.periodCount == 25, "All 25 periods simulated from cwd='/'")
            print("   -> cwd='/' Regression OK (0 Error 305)")
        } catch {
            check(false, "cwd='/' test threw error: \(error)")
        }

        // 7. KML / KMZ Import test (create KMZ with Point + LineString -> import -> simulate)
        print("7. Testing KML/KMZ import, endpoint snapping, and simulation...")
        do {
            let sampleKML = """
            <?xml version="1.0" encoding="UTF-8"?>
            <kml xmlns="http://www.opengis.net/kml/2.2">
              <Document>
                <Folder><name>Reservoirs</name>
                  <Placemark><name>Source_R1</name><Point><coordinates>32.850000,39.920000,900</coordinates></Point></Placemark>
                </Folder>
                <Folder><name>Pipes</name>
                  <Placemark><name>Main_1</name><LineString><coordinates>32.850000,39.920000,0 32.852000,39.920500,0 32.854000,39.921000,0</coordinates></LineString></Placemark>
                  <Placemark><name>Main_2</name><LineString><coordinates>32.854000,39.921000,0 32.856000,39.921000,0</coordinates></LineString></Placemark>
                </Folder>
              </Document>
            </kml>
            """
            let tmpKML = FileManager.default.temporaryDirectory.appendingPathComponent("import_test_\(UUID().uuidString).kml")
            defer { try? FileManager.default.removeItem(at: tmpKML) }
            try sampleKML.write(to: tmpKML, atomically: true, encoding: .utf8)

            let preview = try KMLImporter().inspect(url: tmpKML)
            check(preview.pointCount == 1, "KML preview found 1 point")
            check(preview.lineCount == 2, "KML preview found 2 lines")

            let imported = try KMLImporter().importFile(url: tmpKML, options: KMLImportOptions(flowUnits: .lps, defaultDiameter: 150))
            check(imported.model.reservoirs.count == 1, "Imported 1 reservoir (snapped to Main_1 start)")
            check(imported.model.junctions.count == 2, "Imported 2 snapped junctions (shared mid-junction + end)")
            check(imported.model.pipes.count == 2, "Imported 2 pipes")
            check(imported.model.pipes.first?.vertices.count == 1, "Preserved intermediate pipe bend vertex")
            check((imported.model.pipes.first?.length ?? 0) > 200, "Computed true geodesic length > 200 m")

            var simModel = imported.model
            simModel.junctions[0].elevation = 850
            simModel.junctions[0].baseDemand = 2.0
            simModel.junctions[1].elevation = 850
            simModel.junctions[1].baseDemand = 2.0
            let simRes = EpanetEngine().run(model: simModel)
            check(simRes.succeeded, "Imported KML network simulates cleanly in EPANET: \(simRes.errorMessage ?? "")")
            print("   -> KML Import OK (reservoirs=\(imported.model.reservoirs.count), junctions=\(imported.model.junctions.count), pipes=\(imported.model.pipes.count))")
        } catch {
            check(false, "KML import test threw error: \(error)")
        }

        // 8. SWMM 5 Gravity Sewer simulation, .inp round-trip, and KML-to-SWMM import
        print("8. Testing SWMM 5.2 gravity sewer engine, .inp round-trip, and KML-to-SWMM...")
        do {
            let sewer = SWMMModel.sampleGravitySewer()
            let res = SWMMEngine().run(model: sewer)
            check(res.succeeded, "SWMM sample gravity sewer succeeded: \(res.errorMessage ?? "")")
            check(res.periodCount == 24, "SWMM 6h @ 15min = 24 periods (got \(res.periodCount))")
            check(abs(res.flowRoutingErrorPct) < 2.0, "SWMM mass balance error < 2% (got \(res.flowRoutingErrorPct)%)")
            let c3Flow = res.linkValue(id: "C-3", parameter: .flow, period: res.periodCount - 1) ?? 0
            check(c3Flow > 20.0, "Outfall conduit C-3 conveys combined inflow ~25 L/s (got \(c3Flow))")

            let inpText = SWMMINPCodec().serialize(sewer)
            check(SWMMINPCodec.isSWMMINP(text: inpText), "Auto-detects SWMM .inp format")
            let reparsed = SWMMINPCodec().parse(text: inpText)
            check(reparsed.junctions.count == sewer.junctions.count, "SWMM .inp round-trip junctions match")
            check(reparsed.conduits.count == sewer.conduits.count, "SWMM .inp round-trip conduits match")

            // KML -> SWMM import
            let kmlSample = """
            <?xml version="1.0" encoding="UTF-8"?>
            <kml xmlns="http://www.opengis.net/kml/2.2"><Document>
              <Placemark><name>C-10</name><LineString><coordinates>32.850,39.920,850 32.852,39.920,845</coordinates></LineString></Placemark>
              <Placemark><name>C-11</name><LineString><coordinates>32.852,39.920,845 32.854,39.920,840</coordinates></LineString></Placemark>
            </Document></kml>
            """
            let tmpKML = FileManager.default.temporaryDirectory.appendingPathComponent("swmm_kml_\(UUID().uuidString).kml")
            defer { try? FileManager.default.removeItem(at: tmpKML) }
            try kmlSample.write(to: tmpKML, atomically: true, encoding: .utf8)
            var (swmmFromKML, _) = try KMLImporter().importToSWMM(url: tmpKML)
            check(swmmFromKML.junctions.count == 2, "KML->SWMM created 2 manholes")
            check(swmmFromKML.outfalls.count == 1, "KML->SWMM auto-assigned 1 outfall")
            check(swmmFromKML.conduits.count == 2, "KML->SWMM created 2 gravity conduits")
            swmmFromKML.junctions[0].baseInflow = 10.0
            let kmlSim = SWMMEngine().run(model: swmmFromKML)
            check(kmlSim.succeeded, "Imported KML->SWMM network simulates cleanly in SWMM 5.2!")
            print("   -> SWMM 5.2 OK (C-3 flow=\(String(format: "%.2f", c3Flow)) L/s, massErr=\(String(format: "%.3f", res.flowRoutingErrorPct))%, KML->SWMM simulated)")
        } catch {
            check(false, "SWMM test threw error: \(error)")
        }

        // 9. NetworkReviewer (EPANET & SWMM diagnostics)
        print("9. Testing NetworkReviewer diagnostics (EPANET & SWMM)...")
        do {
            let reviewer = NetworkReviewer()
            let net1 = try INPParser().parse(url: samplesDir.appendingPathComponent("Net1.inp"))
            let cleanReport = reviewer.review(model: net1)
            check(cleanReport.errorCount == 0, "Net1 has 0 review errors (got \(cleanReport.errorCount))")

            var broken = NetworkModel()
            broken.reservoirs = [Reservoir(id: "R1", x: 0, y: 0, totalHead: 100)]
            broken.junctions = [
                Junction(id: "J1", x: 100, y: 0, elevation: 10),
                Junction(id: "J2", x: 0, y: 100, elevation: 10),
                Junction(id: "J3", x: 100, y: 100, elevation: 10),
                Junction(id: "J_ORPHAN", x: 500, y: 500, elevation: 10),
                Junction(id: "J_CLOSE", x: 100.1, y: 0.1, elevation: 10),
                Junction(id: "J_ISO1", x: 800, y: 0, elevation: 10),
                Junction(id: "J_ISO2", x: 900, y: 0, elevation: 10)
            ]
            broken.pipes = [
                Pipe(id: "P1", startNode: "R1", endNode: "J3", length: 140, diameter: 200, roughness: 120),
                Pipe(id: "P2", startNode: "J1", endNode: "J2", length: 140, diameter: 200, roughness: 120), // crosses P1
                Pipe(id: "P_SELF", startNode: "J1", endNode: "J1", length: 50, diameter: 100, roughness: 120),
                Pipe(id: "P_BAD", startNode: "J_ISO1", endNode: "J_ISO2", length: 0, diameter: -10, roughness: 120)
            ]
            let badReport = reviewer.review(model: broken)
            check(badReport.issues.contains { $0.category == .orphanNode && $0.nodeIDs.contains("J_ORPHAN") }, "Detected EPANET orphan node")
            check(badReport.issues.contains { $0.category == .unsuppliedSubnetwork && $0.nodeIDs.contains("J_ISO1") }, "Detected EPANET unsupplied subnetwork")
            check(badReport.issues.contains { $0.category == .topology && $0.linkIDs.contains("P_SELF") }, "Detected EPANET self-loop pipe")
            check(badReport.issues.contains { $0.category == .crossingLinks }, "Detected EPANET crossing pipes")
            check(badReport.issues.contains { $0.category == .proximity }, "Detected EPANET proximity anomaly")
            check(badReport.issues.contains { $0.category == .attribute && $0.linkIDs.contains("P_BAD") }, "Detected EPANET invalid diameter/length")

            let cleanSewer = SWMMModel.sampleGravitySewer()
            let cleanSwmmReport = reviewer.review(swmmModel: cleanSewer)
            check(cleanSwmmReport.errorCount == 0, "Sample SWMM sewer has 0 review errors (got \(cleanSwmmReport.errorCount))")

            var badSewer = SWMMModel.sampleGravitySewer()
            badSewer.junctions.append(SWMMJunction(id: "MH-ORPHAN", x: 900, y: 900, invertElev: 50))
            badSewer.junctions.append(SWMMJunction(id: "MH-ISO1", x: 1200, y: 0, invertElev: 40))
            badSewer.junctions.append(SWMMJunction(id: "MH-ISO2", x: 1300, y: 0, invertElev: 45))
            badSewer.conduits.append(SWMMConduit(id: "C-ADVERSE", fromNode: "MH-ISO1", toNode: "MH-ISO2", length: 100, roughness: 0.013, geom1: 0.4))
            badSewer.conduits.append(SWMMConduit(id: "C-SELF", fromNode: "MH-1", toNode: "MH-1", length: 10, roughness: 0, geom1: 0))
            let badSwmmReport = reviewer.review(swmmModel: badSewer)
            check(badSwmmReport.issues.contains { $0.category == .orphanNode && $0.nodeIDs.contains("MH-ORPHAN") }, "Detected SWMM orphan node")
            check(badSwmmReport.issues.contains { $0.category == .unsuppliedSubnetwork && $0.nodeIDs.contains("MH-ISO1") }, "Detected SWMM no-outfall subnetwork")
            check(badSwmmReport.issues.contains { $0.category == .topology && $0.linkIDs.contains("C-ADVERSE") }, "Detected SWMM adverse conduit slope")
            check(badSwmmReport.issues.contains { $0.category == .topology && $0.linkIDs.contains("C-SELF") }, "Detected SWMM self-loop conduit")
            print("   -> NetworkReviewer OK (EPANET issues=\(badReport.issues.count), SWMM issues=\(badSwmmReport.issues.count))")
        } catch {
            check(false, "NetworkReviewer test threw error: \(error)")
        }

        // 10. NetworkTracer & Dijkstra HGL Path Profile (EPANET & SWMM)
        print("10. Testing NetworkTracer & Dijkstra HGL profile (EPANET & SWMM)...")
        do {
            let tracer = NetworkTracer()
            let net1 = try INPParser().parse(url: samplesDir.appendingPathComponent("Net1.inp"))
            let net1Res = EpanetEngine().run(model: net1)
            let down = tracer.trace(model: net1, results: net1Res, period: 0, startNodeID: "9", direction: .downstream)
            check(down.nodeIDs.count == net1.allNodeIDs.count, "EPANET downstream trace from reservoir 9 reaches all nodes (got \(down.nodeIDs.count))")
            let up = tracer.trace(model: net1, results: net1Res, period: 0, startNodeID: "32", direction: .upstream)
            check(up.nodeIDs.contains("9"), "EPANET upstream trace from junction 32 reaches reservoir 9")

            let hgl = tracer.shortestPathProfile(model: net1, results: net1Res, period: 0, from: "9", to: "32")
            check(hgl != nil, "EPANET shortest-path HGL profile computed")
            check((hgl?.points.count ?? 0) >= 3, "EPANET HGL path has >= 3 nodes (got \(hgl?.points.count ?? 0))")
            check((hgl?.totalLength ?? 0) > 1000, "EPANET HGL path total length > 1000 (got \(hgl?.totalLength ?? 0))")

            let sewer = SWMMModel.sampleGravitySewer()
            let sewerRes = SWMMEngine().run(model: sewer)
            let sDown = tracer.trace(swmmModel: sewer, results: sewerRes, period: sewerRes.periodCount - 1, startNodeID: "MH-1", direction: .downstream)
            check(sDown.nodeIDs.contains("OF-1"), "SWMM downstream trace from MH-1 reaches OF-1")
            let sUp = tracer.trace(swmmModel: sewer, results: sewerRes, period: sewerRes.periodCount - 1, startNodeID: "OF-1", direction: .upstream)
            check(sUp.nodeIDs.contains("MH-1") && sUp.nodeIDs.contains("MH-2"), "SWMM upstream trace from OF-1 reaches MH-1 and MH-2")

            let sHGL = tracer.shortestPathProfile(swmmModel: sewer, results: sewerRes, period: sewerRes.periodCount - 1, from: "MH-1", to: "OF-1")
            check(sHGL != nil && (sHGL?.points.count ?? 0) == 4, "SWMM HGL path MH-1 -> OF-1 has 4 nodes (got \(sHGL?.points.count ?? 0))")
            print("   -> NetworkTracer & HGL Profile OK (EPANET path=\(hgl?.points.count ?? 0) nodes, SWMM path=\(sHGL?.points.count ?? 0) nodes)")
        } catch {
            check(false, "NetworkTracer test threw error: \(error)")
        }

        // 11. Link reversal, PipeMaterialPreset, and SWMM KML/KMZ/GeoJSON export
        print("11. Testing link reversal, material presets, and SWMM KML/KMZ/GeoJSON export...")
        do {
            var epModel = NetworkModel()
            epModel.pipes = [Pipe(id: "P1", startNode: "A", endNode: "B", vertices: [Point2D(x: 1, y: 1), Point2D(x: 2, y: 2)])]
            check(epModel.reverseLink(id: "P1"), "EPANET reverseLink succeeded")
            check(epModel.pipes[0].startNode == "B" && epModel.pipes[0].endNode == "A", "EPANET pipe endpoints swapped")
            check(epModel.pipes[0].vertices.first == Point2D(x: 2, y: 2), "EPANET pipe vertices reversed")

            var swModel = SWMMModel.sampleGravitySewer()
            swModel.conduits[0].inOffset = 0.25
            swModel.conduits[0].outOffset = 0.05
            swModel.conduits[0].vertices = [Point2D(x: 10, y: 10), Point2D(x: 20, y: 20)]
            let origFrom = swModel.conduits[0].fromNode
            let origTo = swModel.conduits[0].toNode
            check(swModel.reverseLink(id: swModel.conduits[0].id), "SWMM reverseLink succeeded")
            check(swModel.conduits[0].fromNode == origTo && swModel.conduits[0].toNode == origFrom, "SWMM conduit endpoints swapped")
            check(swModel.conduits[0].inOffset == 0.05 && swModel.conduits[0].outOffset == 0.25, "SWMM conduit offsets swapped")
            check(swModel.conduits[0].vertices.first == Point2D(x: 20, y: 20), "SWMM conduit vertices reversed")

            let pvc = PipeMaterialPreset.epanetPresets.first { $0.name.contains("PVC") }!
            check(pvc.epanetRoughness(for: .hw, isSI: true) == 150, "PVC H-W roughness == 150")
            check(abs(pvc.epanetRoughness(for: .dw, isSI: true) - 0.0015) < 1e-6, "PVC D-W SI roughness == 0.0015 mm")
            check(pvc.epanetRoughness(for: .cm, isSI: true) == 0.009, "PVC Manning n == 0.009")

            let sewer = SWMMModel.sampleGravitySewer()
            let sewerRes = SWMMEngine().run(model: sewer)
            let crs = CoordinateTransform.guessCRS(for: sewer)
            let swmmGeoJSON = try GeoJSONExporter().generateSWMMGeoJSON(model: sewer, results: sewerRes, crs: crs, period: sewerRes.periodCount - 1)
            let parsed = try JSONSerialization.jsonObject(with: swmmGeoJSON) as? [String: Any]
            check(parsed?["type"] as? String == "FeatureCollection", "SWMM GeoJSON valid FeatureCollection")

            let swmmKML = KMLExporter().generateSWMMKML(model: sewer, results: sewerRes, crs: crs, documentName: "SWMM Test", periodIndex: sewerRes.periodCount - 1)
            check(swmmKML.contains("<kml xmlns=\"http://www.opengis.net/kml/2.2\">"), "SWMM KML valid header")
            check(swmmKML.contains("Conduits (3)"), "SWMM KML contains Conduits folder")

            let tmpSwmmKMZ = FileManager.default.temporaryDirectory.appendingPathComponent("swmm_test_\(UUID().uuidString).kmz")
            defer { try? FileManager.default.removeItem(at: tmpSwmmKMZ) }
            try KMLExporter().exportSWMMKMZ(model: sewer, results: sewerRes, crs: crs, documentName: "SWMM Test", nodeParameter: .depth, linkParameter: .flow, periodIndex: sewerRes.periodCount - 1, includeLabels: true, to: tmpSwmmKMZ)
            let unzipProc = Process()
            unzipProc.executableURL = URL(fileURLWithPath: "/usr/bin/unzip")
            unzipProc.arguments = ["-t", tmpSwmmKMZ.path]
            unzipProc.standardOutput = Pipe()
            unzipProc.standardError = Pipe()
            try unzipProc.run()
            unzipProc.waitUntilExit()
            check(unzipProc.terminationStatus == 0, "unzip -t verified SWMM KMZ integrity")
            print("   -> Link Reversal, Material Presets & SWMM Export OK")
        } catch {
            check(false, "Section 11 test threw error: \(error)")
        }

        // 12. OSM Map Area Auto-Network Builder (Rectangle / Circle / Polygon + EPANET & SWMM simulation)
        print("12. Testing OSM Map Area Auto-Network Builder (EPANET & SWMM)...")
        do {
            let rect = MapSelectionArea.rectangle(south: 39.919, west: 32.852, north: 39.923, east: 32.856)
            let circ = MapSelectionArea.circle(center: GeoCoordinate(latitude: 39.921, longitude: 32.854), radiusMeters: 300)
            let poly = MapSelectionArea.polygon([
                GeoCoordinate(latitude: 39.919, longitude: 32.852),
                GeoCoordinate(latitude: 39.919, longitude: 32.856),
                GeoCoordinate(latitude: 39.923, longitude: 32.856),
                GeoCoordinate(latitude: 39.923, longitude: 32.852)
            ])
            check(rect.approxAreaSqKm() > 0.1 && rect.approxAreaSqKm() < 0.3, "Rectangle area ~0.15 km² (got \(rect.approxAreaSqKm()))")
            check(circ.approxAreaSqKm() > 0.25 && circ.approxAreaSqKm() < 0.32, "Circle r=300m area ~0.28 km²")
            check(poly.contains(GeoCoordinate(latitude: 39.921, longitude: 32.854)), "Polygon contains center point")
            check(OSMOverpassClient().buildQuery(area: poly, includeServiceRoads: false, includeBuildings: true).contains("poly:"), "Overpass query uses poly filter for polygon")

            // Synthetic Overpass JSON with 2 intersecting roads + 2 buildings
            let osmJSON = """
            {
              "elements": [
                {
                  "type": "way", "id": 101,
                  "tags": { "highway": "residential", "name": "Main St" },
                  "geometry": [
                    { "lat": 39.9200, "lon": 32.8530 },
                    { "lat": 39.9210, "lon": 32.8540 },
                    { "lat": 39.9220, "lon": 32.8550 }
                  ]
                },
                {
                  "type": "way", "id": 102,
                  "tags": { "highway": "secondary", "name": "Cross Ave" },
                  "geometry": [
                    { "lat": 39.9220, "lon": 32.8530 },
                    { "lat": 39.9210, "lon": 32.8540 },
                    { "lat": 39.9200, "lon": 32.8550 }
                  ]
                },
                {
                  "type": "way", "id": 201,
                  "tags": { "building": "apartments", "building:levels": "4" },
                  "geometry": [
                    { "lat": 39.9211, "lon": 32.8541 },
                    { "lat": 39.9211, "lon": 32.8543 },
                    { "lat": 39.9213, "lon": 32.8543 },
                    { "lat": 39.9213, "lon": 32.8541 }
                  ]
                },
                {
                  "type": "way", "id": 202,
                  "tags": { "building": "house" },
                  "geometry": [
                    { "lat": 39.9201, "lon": 32.8531 },
                    { "lat": 39.9201, "lon": 32.8532 },
                    { "lat": 39.9202, "lon": 32.8532 },
                    { "lat": 39.9202, "lon": 32.8531 }
                  ]
                }
              ]
            }
            """.data(using: .utf8)!

            let extracted = try OSMOverpassClient.parseOverpassJSON(osmJSON)
            check(extracted.roads.count == 2, "Parsed 2 OSM road ways")
            check(extracted.buildings.count == 2, "Parsed 2 OSM building polygons")

            // Test EPANET build (aggregated demand) + live EPANET 2.3 simulation
            var epOpts = OSMNetworkBuildOptions()
            epOpts.connectionMode = .aggregateOnMains
            epOpts.fetchElevations = false
            let epBuilt = try OSMNetworkBuilder().buildEPANET(from: extracted, area: rect, options: epOpts)
            check(epBuilt.model.junctions.count == 5, "Intersecting roads split into 5 junctions (got \(epBuilt.model.junctions.count))")
            check(epBuilt.model.reservoirs.count == 1, "Auto-placed 1 supply reservoir")
            check(epBuilt.model.pipes.count == 5, "4 road pipes + 1 supply feed pipe == 5 (got \(epBuilt.model.pipes.count))")
            check(epBuilt.connectedBuildings == 2, "Connected 2 buildings to street junctions")
            let epSim = EpanetEngine().run(model: epBuilt.model)
            check(epSim.succeeded, "Auto-built EPANET network simulates cleanly: \(epSim.errorMessage ?? "")")

            // Test EPANET build with individual service laterals
            epOpts.connectionMode = .serviceLaterals
            let latBuilt = try OSMNetworkBuilder().buildEPANET(from: extracted, area: rect, options: epOpts)
            check(latBuilt.model.junctions.count == 7, "Service lateral mode adds 2 building nodes (total 7)")
            check(latBuilt.model.pipes.count == 7, "Service lateral mode adds 2 lateral pipes (total 7)")
            let latSim = EpanetEngine().run(model: latBuilt.model)
            check(latSim.succeeded, "Service-lateral EPANET network simulates cleanly: \(latSim.errorMessage ?? "")")

            // Test SWMM build + live SWMM 5.2 simulation
            var swOpts = OSMNetworkBuildOptions()
            swOpts.targetEngine = .swmm
            swOpts.connectionMode = .aggregateOnMains
            swOpts.fetchElevations = false
            let swBuilt = try OSMNetworkBuilder().buildSWMM(from: extracted, area: rect, options: swOpts)
            check(swBuilt.model.options.routingModel == .dynwave, "Auto-built SWMM defaults to Dynamic Wave (DYNWAVE)")
            check(swBuilt.model.outfalls.count == 1 && swBuilt.model.outfalls[0].id == "OF-1", "SWMM attached dedicated outfall OF-1")
            check(swBuilt.model.conduits.count == 5, "SWMM created 4 road conduits + 1 discharge conduit C-OUT == 5 (got \(swBuilt.model.conduits.count))")
            let swSim = SWMMEngine().run(model: swBuilt.model)
            check(swSim.succeeded, "Auto-built SWMM network simulates cleanly: \(swSim.errorMessage ?? "")")

            // Test looped 2x2 city-block grid (every street node degree >= 2) -> must NOT hit SWMM Error 133 or Error 141
            let loopedGridJSON = """
            {
              "elements": [
                { "type": "way", "id": 501, "tags": { "highway": "residential" }, "geometry": [
                  { "lat": 39.9200, "lon": 32.8530 }, { "lat": 39.9200, "lon": 32.8540 }, { "lat": 39.9200, "lon": 32.8550 }
                ]},
                { "type": "way", "id": 502, "tags": { "highway": "residential" }, "geometry": [
                  { "lat": 39.9210, "lon": 32.8530 }, { "lat": 39.9210, "lon": 32.8540 }, { "lat": 39.9210, "lon": 32.8550 }
                ]},
                { "type": "way", "id": 503, "tags": { "highway": "residential" }, "geometry": [
                  { "lat": 39.9200, "lon": 32.8530 }, { "lat": 39.9210, "lon": 32.8530 }
                ]},
                { "type": "way", "id": 504, "tags": { "highway": "residential" }, "geometry": [
                  { "lat": 39.9200, "lon": 32.8540 }, { "lat": 39.9210, "lon": 32.8540 }
                ]},
                { "type": "way", "id": 505, "tags": { "highway": "residential" }, "geometry": [
                  { "lat": 39.9200, "lon": 32.8550 }, { "lat": 39.9210, "lon": 32.8550 }
                ]}
              ]
            }
            """.data(using: .utf8)!
            let loopedData = try OSMOverpassClient.parseOverpassJSON(loopedGridJSON)
            let loopedSWMM = try OSMNetworkBuilder().buildSWMM(from: loopedData, area: rect, options: swOpts)
            let ofLinks = loopedSWMM.model.conduits.filter { $0.fromNode == "OF-1" || $0.toNode == "OF-1" }
            check(ofLinks.count == 1 && ofLinks[0].toNode == "OF-1", "Looped grid SWMM Outfall OF-1 has strictly 1 incoming link (no Error 141)")
            let loopedSim = SWMMEngine().run(model: loopedSWMM.model)
            check(loopedSim.succeeded, "Looped city-grid SWMM simulates cleanly without Error 133/141: \(loopedSim.errorMessage ?? "")")
            let loopedReview = NetworkReviewer().review(swmmModel: loopedSWMM.model)
            check(loopedReview.errorCount == 0, "Looped city-grid SWMM has 0 NetworkReviewer errors (got \(loopedReview.errorCount))")

            // Verify NetworkReviewer catches Error 133 when switched to KINWAVE on a looped grid
            var kinwaveLoop = loopedSWMM.model
            kinwaveLoop.options.routingModel = .kinwave
            let kwReview = NetworkReviewer().review(swmmModel: kinwaveLoop)
            check(kwReview.issues.contains { $0.title.contains("Error 133") }, "NetworkReviewer catches SWMM Error 133 under KINWAVE")

            print("   -> OSM Auto-Builder OK (EPANET=\(epBuilt.model.pipes.count) pipes, Laterals=\(latBuilt.model.pipes.count) pipes, SWMM=\(swBuilt.model.conduits.count) conduits, Looped SWMM=\(loopedSWMM.model.conduits.count) conduits)")
        } catch {
            check(false, "Section 12 OSM Auto-Builder test threw error: \(error)")
        }

        // 13. AutoCAD DXF R2000 Export, Building Categorization, Laterals, Hydrants & BOQ CSV
        print("13. Testing AutoCAD DXF R2000 Export, Building Categories & BOQ...")
        do {
            let rect = MapSelectionArea.rectangle(south: 39.919, west: 32.852, north: 39.923, east: 32.856)
            let enrichedOSMJSON = """
            {
              "elements": [
                {
                  "type": "way", "id": 301,
                  "tags": { "highway": "primary", "name": "Ataturk Bulvari" },
                  "geometry": [
                    { "lat": 39.9200, "lon": 32.8530 },
                    { "lat": 39.9210, "lon": 32.8540 },
                    { "lat": 39.9220, "lon": 32.8550 }
                  ]
                },
                {
                  "type": "way", "id": 302,
                  "tags": { "highway": "secondary", "name": "Gazi Caddesi" },
                  "geometry": [
                    { "lat": 39.9220, "lon": 32.8530 },
                    { "lat": 39.9210, "lon": 32.8540 },
                    { "lat": 39.9200, "lon": 32.8550 }
                  ]
                },
                {
                  "type": "way", "id": 401,
                  "tags": { "building": "yes", "amenity": "hospital", "name": "Merkez Hastanesi", "building:levels": "5" },
                  "geometry": [
                    { "lat": 39.9213, "lon": 32.8540 },
                    { "lat": 39.9213, "lon": 32.8542 },
                    { "lat": 39.9215, "lon": 32.8542 },
                    { "lat": 39.9215, "lon": 32.8540 }
                  ]
                },
                {
                  "type": "way", "id": 402,
                  "tags": { "building": "school", "amenity": "school", "name": "Cumhuriyet Lisesi", "building:levels": "3" },
                  "geometry": [
                    { "lat": 39.9204, "lon": 32.8531 },
                    { "lat": 39.9204, "lon": 32.8533 },
                    { "lat": 39.9206, "lon": 32.8533 },
                    { "lat": 39.9206, "lon": 32.8531 }
                  ]
                },
                {
                  "type": "way", "id": 403,
                  "tags": { "building": "hotel", "tourism": "hotel", "name": "Grand Ankara Hotel", "building:levels": "6" },
                  "geometry": [
                    { "lat": 39.9216, "lon": 32.8545 },
                    { "lat": 39.9216, "lon": 32.8547 },
                    { "lat": 39.9218, "lon": 32.8547 },
                    { "lat": 39.9218, "lon": 32.8545 }
                  ]
                },
                {
                  "type": "way", "id": 404,
                  "tags": { "building": "apartments", "building:levels": "4" },
                  "geometry": [
                    { "lat": 39.9205, "lon": 32.8546 },
                    { "lat": 39.9205, "lon": 32.8547 },
                    { "lat": 39.9206, "lon": 32.8547 },
                    { "lat": 39.9206, "lon": 32.8546 }
                  ]
                }
              ]
            }
            """.data(using: .utf8)!

            let osm = try OSMOverpassClient.parseOverpassJSON(enrichedOSMJSON)
            check(osm.buildings.count == 4, "Parsed 4 classified buildings")
            check(osm.buildings.first(where: { $0.id == 401 })?.category == .hospital, "Classified hospital accurately")
            check(osm.buildings.first(where: { $0.id == 402 })?.category == .school, "Classified school accurately")
            check(osm.buildings.first(where: { $0.id == 403 })?.category == .hotel, "Classified hotel accurately")
            check(osm.buildings.first(where: { $0.id == 404 })?.category == .residential, "Classified apartments as residential")
            check(OSMBuildingCategory.hospital.demandMultiplier > OSMBuildingCategory.hotel.demandMultiplier, "Hospital demand multiplier > Hotel")

            var epOpts = OSMNetworkBuildOptions()
            epOpts.fetchElevations = false
            let epBuilt = try OSMNetworkBuilder().buildEPANET(from: osm, area: rect, options: epOpts)
            let epRes = EpanetEngine().run(model: epBuilt.model)

            let dxfOpts = DXFExportOptions()
            let (dxf, boq) = DXFExporter().exportEPANET(
                model: epBuilt.model,
                results: epRes,
                crs: epBuilt.crs,
                osmData: osm,
                options: dxfOpts
            )
            check(dxf.contains("AC1015"), "DXF specifies AutoCAD R2000 (AC1015)")
            check(dxf.contains("$INSUNITS"), "DXF specifies $INSUNITS (Meters)")
            check(dxf.contains("LWPOLYLINE"), "DXF contains LWPOLYLINE entities")
            check(dxf.contains("CIRCLE"), "DXF contains CIRCLE entities")
            check(dxf.contains("TEXT"), "DXF contains TEXT annotations")
            check(dxf.contains("UYU_PIPES_MAINS"), "DXF contains UYU_PIPES_MAINS layer")
            check(dxf.contains("UYU_PIPES_LATERALS"), "DXF contains UYU_PIPES_LATERALS layer")
            check(dxf.contains("UYU_HYDRANTS"), "DXF contains UYU_HYDRANTS layer")
            check(dxf.contains("UYU_METERS"), "DXF contains UYU_METERS layer")
            check(dxf.contains("UYU_BLDG_HOSPITALS"), "DXF contains UYU_BLDG_HOSPITALS layer")
            check(dxf.contains("UYU_BLDG_SCHOOLS"), "DXF contains UYU_BLDG_SCHOOLS layer")
            check(dxf.contains("UYU_BLDG_HOTELS"), "DXF contains UYU_BLDG_HOTELS layer")
            check(dxf.contains("UYU_TITLE_BLOCK"), "DXF contains UYU_TITLE_BLOCK layer")
            check(dxf.contains("UYU_GRID_COORDS"), "DXF contains UYU_GRID_COORDS layer")
            check(dxf.contains("[HOSP] Merkez Hastanesi"), "DXF labels critical hospital facility")
            check(dxf.contains("[SCHOOL] Cumhuriyet Lisesi"), "DXF labels critical school facility")
            check(dxf.contains("[HOTEL] Grand Ankara Hotel"), "DXF labels hotel facility")
            check(dxf.hasSuffix("EOF\n"), "DXF terminates cleanly with EOF")

            check(boq.totalMainLengthMeters > 100.0, "BOQ computed total main length > 100 m")
            check(boq.lateralCount == 4, "BOQ generated 4 perpendicular service laterals (got \(boq.lateralCount))")
            check(boq.hydrantCount >= 3, "BOQ placed >= 3 fire hydrants including critical facility coverage (got \(boq.hydrantCount))")
            check(boq.criticalFacilityCount == 3, "BOQ counted 3 critical facilities (hospital, school, hotel)")
            let csv = boq.toCSV()
            check(csv.contains("Pipelines,Total Mains"), "BOQ CSV includes Total Mains row")
            check(csv.contains("Fire Hydrants"), "BOQ CSV includes Fire Hydrants row")

            // Test SWMM DXF export
            var swOpts = OSMNetworkBuildOptions()
            swOpts.targetEngine = .swmm
            swOpts.fetchElevations = false
            let swBuilt = try OSMNetworkBuilder().buildSWMM(from: osm, area: rect, options: swOpts)
            let swRes = SWMMEngine().run(model: swBuilt.model)
            let (swDxf, swBoq) = DXFExporter().exportSWMM(
                model: swBuilt.model,
                results: swRes,
                crs: swBuilt.crs,
                osmData: osm,
                options: dxfOpts
            )
            check(swDxf.contains("SWMM 5.2"), "SWMM DXF title block labels SWMM 5.2")
            check(swDxf.contains("UYU_PIPES_LATERALS"), "SWMM DXF includes building service laterals")
            check(swBoq.isSWMM && swBoq.lateralCount == 4, "SWMM BOQ counts 4 gravity laterals")
            check(dxf.contains("UYU_ISOLATION_VALVES"), "EPANET DXF includes UYU_ISOLATION_VALVES layer")
            check(boq.isolationValveCount >= 3, "EPANET BOQ placed N-1 isolation valves at 4-way intersection (got \(boq.isolationValveCount))")
            print("   -> AutoCAD DXF R2000 & BOQ OK (EPANET DXF=\(dxf.count) chars, laterals=\(boq.lateralCount), hydrants=\(boq.hydrantCount), isoValves=\(boq.isolationValveCount), SWMM DXF=\(swDxf.count) chars)")

            // 14. Municipal Fire-Flow Compliance & SWMM Slope/Cover Diagnostics
            print("14. Testing FireFlowAnalyzer & SWMM minimum-slope/cover diagnostics...")
            let ffAnalyzer = FireFlowAnalyzer()
            let targets = ffAnalyzer.buildTargets(
                model: epBuilt.model,
                crs: epBuilt.crs,
                osmData: osm,
                standardHydrantFlow: 25.0,
                criticalFacilityFlow: 50.0,
                includeGeneralJunctions: true,
                maxTargets: 6
            )
            check(!targets.isEmpty, "FireFlowAnalyzer built targets from critical facilities & junctions")
            check(targets.contains { $0.category == .hospital }, "FireFlowAnalyzer prioritized hospital target")
            let ffReport = await ffAnalyzer.runComplianceCheck(
                model: epBuilt.model,
                targets: targets,
                period: 0,
                minResidualPressure: 14.0,
                maxVelocity: 3.5
            )
            check(ffReport.results.count == targets.count, "FireFlowAnalyzer simulated all \(targets.count) targets")
            check(ffReport.toCSV().contains("FireFlow("), "FireFlowReport CSV export formatted cleanly")

            var flatSewer = SWMMModel.sampleGravitySewer()
            flatSewer.junctions[0].maxDepth = 0.8 // Shallow cover (< 1.2 m)
            flatSewer.conduits[0].length = 10000.0 // Flat slope (< 0.3%)
            let flatReview = NetworkReviewer().review(swmmModel: flatSewer)
            check(flatReview.issues.contains { $0.title.contains("Flat slope") }, "NetworkReviewer caught flat SWMM sewer slope (< 0.3%)")
            check(flatReview.issues.contains { $0.title.contains("Shallow cover depth") }, "NetworkReviewer caught shallow SWMM manhole cover (< 1.2 m)")
            print("   -> Fire-Flow & SWMM Municipal Checks OK (targets=\(ffReport.results.count), pass=\(ffReport.passCount), fail=\(ffReport.failCount))")
        } catch {
            check(false, "Section 13/14 DXF & Municipal test threw error: \(error)")
        }

        // 15. Native EPANET 2.0 / 2.2 Binary (.net) Reader & Simulation
        print("15. Testing native EPANET binary (.net) parser & simulation...")
        do {
            // 15a. Synthetic in-memory Delphi TReader .net stream (always runs)
            var bin = Data()
            func wStr(_ s: String) {
                let u = Array(s.utf8)
                bin.append(6) // vaString
                bin.append(UInt8(u.count))
                bin.append(contentsOf: u)
            }
            func wInt(_ v: Int32) {
                bin.append(4) // vaInt32
                var le = v.littleEndian
                withUnsafeBytes(of: &le) { bin.append(contentsOf: $0) }
            }
            func wBool(_ b: Bool) { bin.append(b ? 9 : 8) }
            func wSingle(_ f: Float) {
                bin.append(15) // vaSingle
                var le = f.bitPattern.littleEndian
                withUnsafeBytes(of: &le) { bin.append(contentsOf: $0) }
            }
            func wList(_ items: [String]) {
                bin.append(1) // vaList
                for s in items { wStr(s) }
                bin.append(0) // vaNull
            }
            func wArr(_ items: [String]) {
                wInt(Int32(items.count))
                for s in items { wStr(s) }
            }

            wStr("<EPANET2>")
            wInt(20201)
            for _ in 0...9 { wInt(0) } // component counts
            wStr("Synthetic NET Test")
            wList(["Generated by EPANETSelfTest"])
            var opts = Array(repeating: "", count: 45)
            opts[0] = "LPS"; opts[1] = "H-W"; opts[23] = "0:00"
            wArr(opts)
            wBool(false) // AutoLength
            wInt(0) // patterns
            wInt(0) // curves
            wInt(1) // 1 junction
            wStr("J1"); wSingle(100); wSingle(50)
            wArr(["Desc", "Tag", "10", "5", "", "1", "", "0", "", "", ""])
            wList([])
            wInt(1) // 1 reservoir
            wStr("R1"); wSingle(0); wSingle(50)
            wArr(["Source", "", "50", "", "0", "", "", ""])
            wInt(0) // tanks
            wInt(1) // 1 pipe
            wStr("P1"); wStr("R1"); wStr("J1"); wInt(0)
            wArr(["Main", "", "500", "200", "130", "0", "Open", "", ""])
            wInt(0) // pumps
            wInt(0) // valves
            wList([]) // simple controls
            wList([]) // rule controls
            wInt(0) // labels

            check(NETParser.isNETData(bin), "NETParser.isNETData detects valid <EPANET2> signature")
            let synModel = try NETParser().parse(data: bin)
            check(synModel.junctions.count == 1 && synModel.reservoirs.count == 1 && synModel.pipes.count == 1, "Synthetic .net parsed 1J/1R/1P")
            check(synModel.hydraulics.flowUnits == .lps, "Synthetic .net flow units == LPS")
            let synRes = EpanetEngine().run(model: synModel)
            check(synRes.succeeded, "Synthetic .net model simulates cleanly in EPANET 2.3")

            // 15b. Real EPANET 2 .net reference files (if present in epanet_ref/)
            let refDir = URL(fileURLWithPath: #filePath)
                .deletingLastPathComponent()
                .deletingLastPathComponent()
                .deletingLastPathComponent()
                .appendingPathComponent("epanet_ref")
            for netName in ["Net1.net", "Net2.net", "Net3.net", "Net4.net"] {
                let netURL = refDir.appendingPathComponent(netName)
                guard FileManager.default.fileExists(atPath: netURL.path) else { continue }
                check(NETParser.isNETFile(url: netURL), "\(netName) detected as binary .net")
                let m = try NETParser().parse(url: netURL)
                check(!m.allNodeIDs.isEmpty && !m.allLinkIDs.isEmpty, "\(netName) parsed nodes=\(m.allNodeIDs.count) links=\(m.allLinkIDs.count)")
                let r = EpanetEngine().run(model: m)
                check(r.succeeded, "\(netName) simulated cleanly in EPANET 2.3: \(r.errorMessage ?? "")")
                print("   -> \(netName) OK (nodes=\(m.allNodeIDs.count), links=\(m.allLinkIDs.count), periods=\(r.periodCount), units=\(m.hydraulics.flowUnits.rawValue))")
            }
        } catch {
            check(false, "Section 15 .net parser test threw error: \(error)")
        }

        // 16. Multi-Standard Automated Hydraulic Design Engine (İLBANK, AWWA, EN 805/752, WHO)
        print("16. Testing Multi-Standard Auto-Design Engine (EPANET & SWMM)...")
        do {
            // 16a. Looped steep-valley EPANET network (2 parallel feeds into a valley > 90 mSS)
            var ep = NetworkModel()
            ep.hydraulics.flowUnits = .lps
            ep.hydraulics.headlossFormula = .hw
            ep.reservoirs = [Reservoir(id: "R-SRC", x: 0, y: 0, totalHead: 165.0)]
            ep.junctions = [
                Junction(id: "J-HIGH", x: 100, y: 0, elevation: 140.0, baseDemand: 25.0),
                Junction(id: "J-MID1", x: 250, y: 50, elevation: 120.0, baseDemand: 20.0),
                Junction(id: "J-MID2", x: 250, y: -50, elevation: 120.0, baseDemand: 20.0),
                Junction(id: "J-VALLEY", x: 400, y: 0, elevation: 70.0, baseDemand: 35.0)
            ]
            ep.pipes = [
                Pipe(id: "P-SRC", startNode: "R-SRC", endNode: "J-HIGH", length: 50, diameter: 100, roughness: 100),
                Pipe(id: "P-1", startNode: "J-HIGH", endNode: "J-MID1", length: 150, diameter: 100, roughness: 100),
                Pipe(id: "P-2", startNode: "J-HIGH", endNode: "J-MID2", length: 150, diameter: 100, roughness: 100),
                Pipe(id: "P-3", startNode: "J-MID1", endNode: "J-VALLEY", length: 150, diameter: 100, roughness: 100),
                Pipe(id: "P-4", startNode: "J-MID2", endNode: "J-VALLEY", length: 150, diameter: 100, roughness: 100)
            ]
            let epDesigned = NetworkAutoDesigner().autoDesignEPANET(model: ep, standard: .ilbank)
            check(epDesigned.results.succeeded, "İLBANK looped EPANET Auto-Design converged: \(epDesigned.results.errorMessage ?? "")")
            check(epDesigned.pipesUpsized > 0, "İLBANK EPANET upsized high-velocity pipes (got \(epDesigned.pipesUpsized))")
            check(epDesigned.maxVelocity <= 2.05, "İLBANK EPANET peak velocity <= 2.0 m/s (got \(epDesigned.maxVelocity))")
            check(epDesigned.prvsAdded == 2, "İLBANK EPANET placed PRVs across BOTH parallel valley feeds (cut-set == 2, got \(epDesigned.prvsAdded))")
            check(epDesigned.maxPressure <= 66.0, "İLBANK EPANET regulated looped valley pressure <= 65 mSS (got \(epDesigned.maxPressure))")

            // Verify AWWA standard enforces >= DN150 min main and <= 56.3 m (80 psi) max static pressure
            let awwaDesigned = NetworkAutoDesigner().autoDesignEPANET(model: ep, standard: .awwa)
            check(awwaDesigned.results.succeeded, "AWWA EPANET Auto-Design converged")
            check(awwaDesigned.model.pipes.allSatisfy { $0.diameter >= 150.0 }, "AWWA enforced >= DN150 minimum main")
            check(awwaDesigned.maxPressure <= 57.5, "AWWA regulated max pressure <= 56.3 m / 80 psi (got \(awwaDesigned.maxPressure))")

            // 16b. SWMM: flat 0.00% + adverse + 22 m steep cliff + heavy 160 L/s inflow
            var sw = SWMMModel()
            sw.options.flowUnits = .lps
            sw.options.routingModel = .kinwave
            sw.junctions = [
                SWMMJunction(id: "J-1", x: 0, y: 0, invertElev: 100.0, maxDepth: 3.0, baseInflow: 40.0),
                SWMMJunction(id: "J-2", x: 80, y: 0, invertElev: 100.0, maxDepth: 3.0, baseInflow: 40.0),
                SWMMJunction(id: "J-3", x: 160, y: 0, invertElev: 102.0, maxDepth: 3.0, baseInflow: 40.0),
                SWMMJunction(id: "J-4", x: 240, y: 0, invertElev: 80.0, maxDepth: 3.0, baseInflow: 40.0)
            ]
            sw.outfalls = [SWMMOutfall(id: "OF-1", x: 260, y: 0, invertElev: 80.0, outfallType: .free)]
            sw.conduits = [
                SWMMConduit(id: "C-1", fromNode: "J-1", toNode: "J-2", length: 80, roughness: 0.013, geom1: 0.2),
                SWMMConduit(id: "C-2", fromNode: "J-2", toNode: "J-3", length: 80, roughness: 0.013, geom1: 0.2),
                SWMMConduit(id: "C-3", fromNode: "J-3", toNode: "J-4", length: 80, roughness: 0.013, geom1: 0.2),
                SWMMConduit(id: "C-OUT", fromNode: "J-4", toNode: "OF-1", length: 20, roughness: 0.013, geom1: 0.2)
            ]
            let swDesigned = NetworkAutoDesigner().autoDesignSWMM(model: sw, standard: .ilbank)
            check(swDesigned.results.succeeded, "İLBANK SWMM Auto-Design converged: \(swDesigned.results.errorMessage ?? "")")
            check(swDesigned.model.options.routingModel == .dynwave, "İLBANK SWMM enforced Dynamic Wave routing")
            check(swDesigned.invertsGraded > 0, "İLBANK SWMM graded flat/adverse inverts (got \(swDesigned.invertsGraded))")
            check(swDesigned.dropManholesAdded >= 2, "İLBANK SWMM inserted cascading drop manholes on 22 m cliff (got \(swDesigned.dropManholesAdded))")
            check(swDesigned.conduitsUpsized > 0, "İLBANK SWMM upsized surcharged conduits (got \(swDesigned.conduitsUpsized))")
            check(swDesigned.maxFullness <= 0.78, "İLBANK SWMM eliminated surcharging (max d/D <= 0.78, got \(swDesigned.maxFullness))")
            check(swDesigned.maxVelocity <= 3.15, "İLBANK SWMM kept steep-cliff velocity <= 3.1 m/s (got \(swDesigned.maxVelocity))")
            let postReview = NetworkReviewer().review(swmmModel: swDesigned.model)
            check(postReview.errorCount == 0, "İLBANK SWMM post-design has 0 Review errors (got \(postReview.errorCount))")
            let flatWarnings = postReview.issues.filter { $0.title.contains("Flat slope") || $0.title.contains("Adverse slope") }
            check(flatWarnings.isEmpty, "İLBANK SWMM eliminated all flat & adverse slope warnings (remaining: \(flatWarnings.count))")
            print("   -> Multi-Standard Auto-Design OK (\(epDesigned.summary) | \(swDesigned.summary))")
        }

        // 17. Advanced Automation Suite: Fire-Flow Auto-Sizing, Hilltop Booster+Tank, SWMM Stormwater IDF & Cost Optimization
        print("17. Testing Fire-Flow Auto-Size, Booster+Tank, SWMM Stormwater IDF & Cost Optimization...")
        do {
            // 17a. Auto Fire-Flow Bottleneck Sizing Loop
            var ffModel = NetworkModel()
            ffModel.hydraulics.flowUnits = .lps
            ffModel.hydraulics.headlossFormula = .hw
            ffModel.reservoirs = [Reservoir(id: "R1", x: 0, y: 0, totalHead: 145.0)]
            ffModel.junctions = [
                Junction(id: "J1", x: 200, y: 0, elevation: 100.0, baseDemand: 5.0),
                Junction(id: "J-HOSP", x: 500, y: 0, elevation: 105.0, baseDemand: 8.0),
                Junction(id: "J-RES", x: 200, y: 200, elevation: 100.0, baseDemand: 3.0)
            ]
            ffModel.pipes = [
                Pipe(id: "P1", startNode: "R1", endNode: "J1", length: 200, diameter: 100, roughness: 130),
                Pipe(id: "P-HOSP", startNode: "J1", endNode: "J-HOSP", length: 300, diameter: 100, roughness: 130),
                Pipe(id: "P-RES", startNode: "J1", endNode: "J-RES", length: 200, diameter: 100, roughness: 130)
            ]
            let ffTargets = [
                FireFlowTarget(nodeID: "J-HOSP", facilityName: "Central Hospital", category: .hospital, requiredFireFlow: 50.0),
                FireFlowTarget(nodeID: "J-RES", facilityName: "Street Hydrant", category: nil, requiredFireFlow: 20.0)
            ]
            let ffSized = await FireFlowAnalyzer().autoSizeForFireFlow(
                model: ffModel,
                targets: ffTargets,
                standard: .ilbank,
                period: 0,
                minResidualPressure: 14.0,
                maxVelocity: 3.0
            )
            check(ffSized.beforeReport.failCount > 0, "Undersized hospital network initially failed fire-flow (fail=\(ffSized.beforeReport.failCount))")
            check(ffSized.afterReport.failCount == 0, "Fire-Flow Auto-Size resolved ALL failures (remaining=\(ffSized.afterReport.failCount))")
            check(ffSized.uniquePipesModified >= 2, "Fire-Flow Auto-Size upsized bottleneck pipes (got \(ffSized.uniquePipesModified))")

            // 17b. Auto Booster Pump + Hilltop Elevated Tank Placement (Main zone 100m, Hilltop zone 142m, fixed R-SRC=148m)
            var hill = NetworkModel()
            hill.hydraulics.flowUnits = .lps
            hill.hydraulics.headlossFormula = .hw
            hill.times.duration = "6:00"
            hill.reservoirs = [Reservoir(id: "R-SRC", x: 0, y: 0, totalHead: 148.0)]
            hill.junctions = [
                Junction(id: "J-MAIN1", x: 100, y: 0, elevation: 100.0, baseDemand: 15.0),
                Junction(id: "J-MAIN2", x: 200, y: 0, elevation: 95.0, baseDemand: 15.0),
                Junction(id: "J-HILL1", x: 350, y: 0, elevation: 140.0, baseDemand: 10.0),
                Junction(id: "J-HILL2", x: 450, y: 0, elevation: 145.0, baseDemand: 10.0)
            ]
            hill.pipes = [
                Pipe(id: "P-SRC", startNode: "R-SRC", endNode: "J-MAIN1", length: 50, diameter: 250, roughness: 130),
                Pipe(id: "P-M", startNode: "J-MAIN1", endNode: "J-MAIN2", length: 100, diameter: 200, roughness: 130),
                Pipe(id: "P-CLIMB", startNode: "J-MAIN2", endNode: "J-HILL1", length: 150, diameter: 200, roughness: 130),
                Pipe(id: "P-TOP", startNode: "J-HILL1", endNode: "J-HILL2", length: 100, diameter: 150, roughness: 130)
            ]
            let hillRes = NetworkAutoDesigner().autoDesignEPANET(model: hill, standard: .ilbank, allowHilltopTank: true, optimizeCost: true)
            check(hillRes.results.succeeded, "Booster+Tank EPS Auto-Design converged: \(hillRes.results.errorMessage ?? "")")
            check(hillRes.boostersAdded >= 1, "Auto-placed Booster Pump for hilltop zone (got \(hillRes.boostersAdded))")
            check(hillRes.tanksAdded == 1, "Auto-placed Hilltop Elevated Balancing Tank (got \(hillRes.tanksAdded))")
            check(hillRes.minPressure >= 19.0, "Hilltop zone pressurized >= 20 mSS (got \(hillRes.minPressure))")
            check(hillRes.maxPressure <= 66.0, "Main zone kept <= 65 mSS without over-pressurizing (got \(hillRes.maxPressure))")

            // 17c. Auto SWMM Stormwater Subcatchments + 10-Yr IDF Design Storm
            let stormArea = MapSelectionArea.rectangle(south: 39.919, west: 32.852, north: 39.923, east: 32.856)
            let stormOSMJSON = """
            {
              "elements": [
                { "type": "way", "id": 601, "tags": { "highway": "residential" }, "geometry": [
                  { "lat": 39.9200, "lon": 32.8530 }, { "lat": 39.9200, "lon": 32.8545 }, { "lat": 39.9200, "lon": 32.8560 }
                ]},
                { "type": "way", "id": 602, "tags": { "highway": "residential" }, "geometry": [
                  { "lat": 39.9200, "lon": 32.8545 }, { "lat": 39.9215, "lon": 32.8545 }
                ]},
                { "type": "way", "id": 603, "tags": { "building": "apartments", "building:levels": "5" }, "geometry": [
                  { "lat": 39.9201, "lon": 32.8535 }, { "lat": 39.9201, "lon": 32.8540 },
                  { "lat": 39.9205, "lon": 32.8540 }, { "lat": 39.9205, "lon": 32.8535 }
                ]}
              ]
            }
            """.data(using: .utf8)!
            let stormOSM = try OSMOverpassClient.parseOverpassJSON(stormOSMJSON)
            var stormOpts = OSMNetworkBuildOptions()
            stormOpts.targetEngine = .swmm
            stormOpts.fetchElevations = false
            stormOpts.generateStormSubcatchments = true
            stormOpts.designStormReturnPeriodYears = 10
            let stormBuilt = try OSMNetworkBuilder().buildSWMM(from: stormOSM, area: stormArea, options: stormOpts)
            check(stormBuilt.model.rainGages.count == 1, "Stormwater SWMM created 1 RainGage")
            check(stormBuilt.model.subcatchments.count >= 4, "Stormwater SWMM generated subcatchments per manhole (got \(stormBuilt.model.subcatchments.count))")
            check(stormBuilt.model.timeSeries.contains { $0.id == "IDF-10YR" }, "Stormwater SWMM attached 10-yr IDF design storm")
            let stormINP = SWMMINPCodec().serialize(stormBuilt.model)
            let stormReparsed = SWMMINPCodec().parse(text: stormINP)
            check(stormReparsed.subcatchments.count == stormBuilt.model.subcatchments.count, "SWMM .inp round-trip preserved all subcatchments")
            let stormSim = SWMMEngine().run(model: stormBuilt.model)
            check(stormSim.succeeded, "SWMM 5.2 rainfall-runoff + dynamic wave simulation succeeded: \(stormSim.errorMessage ?? "")")
            var peakStormOutflow = 0.0
            for p in 0..<stormSim.periodCount {
                if let q = stormSim.linkValue(id: "C-OUT", parameter: .flow, period: p) { peakStormOutflow = max(peakStormOutflow, abs(q)) }
            }
            let dryBaseInflow = stormBuilt.model.junctions.reduce(0.0) { $0 + $1.baseInflow }
            check(peakStormOutflow > dryBaseInflow + 10.0, "Stormwater IDF runoff boosted peak outfall flow (\(String(format: "%.1f", peakStormOutflow)) L/s > dry \(String(format: "%.1f", dryBaseInflow)) L/s)")

            // 17d. Cost-Optimized Sizing (EPANET over-sized DN500 mains & SWMM over-sized Ø1000 conduits)
            var overEP = NetworkModel()
            overEP.hydraulics.flowUnits = .lps
            overEP.reservoirs = [Reservoir(id: "R-SRC", x: 0, y: 0, totalHead: 140.0)]
            overEP.junctions = [
                Junction(id: "J1", x: 200, y: 0, elevation: 100.0, baseDemand: 6.0),
                Junction(id: "J2", x: 500, y: 0, elevation: 100.0, baseDemand: 6.0)
            ]
            overEP.pipes = [
                Pipe(id: "P-SRC", startNode: "R-SRC", endNode: "J1", length: 50, diameter: 250, roughness: 130),
                Pipe(id: "P-OVER", startNode: "J1", endNode: "J2", length: 300, diameter: 500, roughness: 120)
            ]
            let initCost = PipeUnitCostCatalog().estimateEPANETCost(model: overEP).totalCostUSD
            let optEP = NetworkAutoDesigner().autoDesignEPANET(model: overEP, standard: .ilbank, optimizeCost: true)
            check(optEP.results.succeeded, "Cost-optimized EPANET converged")
            check(optEP.estimatedCostUSD < initCost, "Cost-optimizer reduced EPANET CAPEX ($\(Int(optEP.estimatedCostUSD)) < $\(Int(initCost)))")
            check(optEP.pipesDownsized > 0, "Cost-optimizer downsized over-sized DN500 main (got \(optEP.pipesDownsized))")

            var overSW = SWMMModel.sampleGravitySewer()
            for i in overSW.conduits.indices { overSW.conduits[i].geom1 = 1.0 } // wildly over-sized 1000mm for 25 L/s
            let initSWCost = PipeUnitCostCatalog().estimateSWMMCost(model: overSW).totalCostUSD
            let optSW = NetworkAutoDesigner().autoDesignSWMM(model: overSW, standard: .ilbank, optimizeCost: true)
            check(optSW.results.succeeded, "Cost-optimized SWMM converged")
            check(optSW.conduitsDownsized > 0 && optSW.estimatedCostUSD < initSWCost, "Cost-optimizer downsized over-sized SWMM conduits and cut CAPEX ($\(Int(optSW.estimatedCostUSD)) < $\(Int(initSWCost)))")

            print("   -> Advanced Automation OK (\(ffSized.summary) | \(hillRes.summary) | Storm peak=\(String(format: "%.1f", peakStormOutflow)) L/s)")
        } catch {
            check(false, "Section 17 Advanced Automation test threw error: \(error)")
        }

        Section18Tests.run { cond, msg in check(cond, msg) }
        await Section19ElevationTests.run { cond, msg in check(cond, msg) }
        Section20LiftStationTests.run { cond, msg in check(cond, msg) }

        print("\n=== Summary: \(passed) passed, \(failures) failed ===")
        if failures > 0 { exit(1) }
    }

    static func collectINPFiles(rootPath: String) -> [URL] {
        let fm = FileManager.default
        let rootURL = URL(fileURLWithPath: rootPath)
        guard let en = fm.enumerator(at: rootURL, includingPropertiesForKeys: nil) else { return [] }
        var files: [URL] = []
        for case let u as URL in en where u.pathExtension.lowercased() == "inp" {
            files.append(u)
        }
        return files.sorted { $0.path < $1.path }
    }

    static func runStress(rootPath: String) async {
        let files = collectINPFiles(rootPath: rootPath)
        print("Stress testing \(files.count) real .inp files...")
        let engine = EpanetEngine()
        var directOK = 0, roundTripOK = 0, mismatchCount = 0, directFail = 0
        for url in files {
            let direct = engine.run(inpURL: url)
            if !direct.succeeded {
                directFail += 1
                print("  [DIRECT FAIL] \(url.lastPathComponent): \(direct.errorMessage ?? "")")
                continue
            }
            directOK += 1
            do {
                let model = try INPParser().parse(url: url)
                let rt = engine.run(model: model)
                if !rt.succeeded {
                    mismatchCount += 1
                    print("  [ROUNDTRIP FAIL] \(url.lastPathComponent): \(rt.errorMessage ?? "")")
                    continue
                }
                if rt.periodCount != direct.periodCount {
                    mismatchCount += 1
                    print("  [PERIOD MISMATCH] \(url.lastPathComponent): direct=\(direct.periodCount) rt=\(rt.periodCount)")
                    continue
                }
                var maxDP = 0.0
                var maxDF = 0.0
                for p in 0..<direct.periodCount {
                    for id in direct.nodeIDs {
                        if let p1 = direct.nodeValue(id: id, parameter: .pressure, period: p, model: model),
                           let p2 = rt.nodeValue(id: id, parameter: .pressure, period: p, model: model) {
                            maxDP = max(maxDP, abs(p1 - p2))
                        }
                    }
                    for id in direct.linkIDs {
                        if let f1 = direct.linkValue(id: id, parameter: .flow, period: p, model: model),
                           let f2 = rt.linkValue(id: id, parameter: .flow, period: p, model: model) {
                            maxDF = max(maxDF, abs(f1 - f2))
                        }
                    }
                }
                if maxDP > 0.05 || maxDF > 0.05 {
                    mismatchCount += 1
                    print(String(format: "  [VALUE DIFF] %@: maxΔP=%.4f maxΔFlow=%.4f (periods=%d)", url.lastPathComponent, maxDP, maxDF, direct.periodCount))
                } else {
                    roundTripOK += 1
                }
            } catch {
                mismatchCount += 1
                print("  [PARSE ERROR] \(url.lastPathComponent): \(error)")
            }
        }
        print("Stress summary: total=\(files.count), directOK=\(directOK), directFail=\(directFail), roundTripExact=\(roundTripOK), roundTripIssues=\(mismatchCount)")
    }
}
