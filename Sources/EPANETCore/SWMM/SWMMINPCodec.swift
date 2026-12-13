import Foundation

public struct SWMMINPCodec {
    public init() {}

    public static func isSWMMINP(url: URL) -> Bool {
        guard let data = try? Data(contentsOf: url) else { return false }
        let text = String(data: data, encoding: .utf8) ?? String(data: data, encoding: .isoLatin1) ?? ""
        return isSWMMINP(text: text)
    }

    public static func isSWMMINP(text: String) -> Bool {
        let upper = text.uppercased()
        return upper.contains("[CONDUITS]") || upper.contains("[OUTFALLS]") || upper.contains("[XSECTIONS]") || upper.contains("[SUBCATCHMENTS]")
    }

    public func parse(url: URL) throws -> SWMMModel {
        let data = try Data(contentsOf: url)
        let text = String(data: data, encoding: .utf8)
            ?? String(data: data, encoding: .isoLatin1)
            ?? String(decoding: data, as: UTF8.self)
        return parse(text: text)
    }

    public func parse(text: String) -> SWMMModel {
        var model = SWMMModel()
        var section = ""
        var jIdx: [String: Int] = [:]
        var oIdx: [String: Int] = [:]
        var sIdx: [String: Int] = [:]
        var cIdx: [String: Int] = [:]
        var orIdx: [String: Int] = [:]
        var wIdx: [String: Int] = [:]
        var tsIdx: [String: Int] = [:]
        var scIdx: [String: Int] = [:]
        var crvIdx: [String: Int] = [:]
        var elevMetaB64 = ""
        var elevProvB64 = ""
        var swmmGroundB64 = ""
        var liftStationsB64 = ""

        let cleanedText = text.hasPrefix("\u{FEFF}") ? String(text.dropFirst()) : text
        let lines = cleanedText.replacingOccurrences(of: "\r\n", with: "\n")
            .replacingOccurrences(of: "\r", with: "\n")
            .components(separatedBy: "\n")

        for rawLine in lines {
            let trimmed = rawLine.trimmingCharacters(in: .whitespaces)
            if trimmed.hasPrefix("[") && trimmed.contains("]") {
                if let close = trimmed.firstIndex(of: "]") {
                    section = trimmed[trimmed.index(after: trimmed.startIndex)..<close]
                        .trimmingCharacters(in: .whitespaces)
                        .uppercased()
                }
                continue
            }
            if trimmed.isEmpty { continue }
            if trimmed.hasPrefix(";") {
                if let chunk = ElevationCommentCodec.extractPayload(prefix: ElevationCommentCodec.metaPrefix, from: trimmed) {
                    elevMetaB64 += chunk
                } else if let chunk = ElevationCommentCodec.extractPayload(prefix: ElevationCommentCodec.provPrefix, from: trimmed) {
                    elevProvB64 += chunk
                } else if let chunk = ElevationCommentCodec.extractPayload(prefix: ElevationCommentCodec.swmmGroundPrefix, from: trimmed) {
                    swmmGroundB64 += chunk
                } else if let chunk = SWMMLiftStationCommentCodec.extractPayload(from: trimmed) {
                    liftStationsB64 += chunk
                }
                continue
            }
            if section == "TITLE" {
                model.title.append(trimmed)
                continue
            }

            let code = rawLine.split(separator: ";", maxSplits: 1).first.map(String.init) ?? rawLine
            let tokens = code.split(whereSeparator: { $0.isWhitespace }).map(String.init)
            if tokens.isEmpty { continue }

            switch section {
            case "OPTIONS":
                let key = tokens[0].uppercased()
                let val = tokens.dropFirst().joined(separator: " ")
                switch key {
                case "FLOW_UNITS": model.options.flowUnits = SWMMFlowUnits(rawValue: val.uppercased()) ?? .lps
                case "FLOW_ROUTING": model.options.routingModel = SWMMRoutingModel(rawValue: val.uppercased()) ?? .dynwave
                case "FORCE_MAIN_EQUATION": model.options.forceMainEquation = SWMMForceMainEquation(rawValue: val.uppercased()) ?? .hw
                case "START_DATE": model.options.startDate = val
                case "START_TIME": model.options.startTime = val
                case "REPORT_START_DATE": model.options.reportStartDate = val
                case "REPORT_START_TIME": model.options.reportStartTime = val
                case "END_DATE": model.options.endDate = val
                case "END_TIME": model.options.endTime = val
                case "REPORT_STEP": model.options.reportStep = val
                case "WET_STEP": model.options.wetStep = val
                case "DRY_STEP": model.options.dryStep = val
                case "ROUTING_STEP": model.options.routingStep = val
                case "MINIMUM_STEP": break
                case "HEAD_TOLERANCE": model.options.headTolerance = Double(val) ?? 0.0015
                case "MIN_SLOPE": model.options.minSlope = Double(val) ?? 0.0
                default: break
                }

            case "RAINGAGES":
                guard tokens.count >= 6 else { continue }
                model.rainGages.append(SWMMRainGage(
                    id: tokens[0],
                    format: tokens[1].uppercased(),
                    interval: tokens[2],
                    scf: Double(tokens[3]) ?? 1.0,
                    seriesName: tokens[5]
                ))

            case "SUBCATCHMENTS":
                guard tokens.count >= 7 else { continue }
                let id = tokens[0]
                scIdx[id] = model.subcatchments.count
                model.subcatchments.append(SWMMSubcatchment(
                    id: id,
                    rainGage: tokens[1],
                    outlet: tokens[2],
                    area: Double(tokens[3]) ?? 0.25,
                    impervPct: Double(tokens[4]) ?? 50.0,
                    width: Double(tokens[5]) ?? 50.0,
                    slopePct: Double(tokens[6]) ?? 2.0,
                    curbLength: tokens.count > 7 ? (Double(tokens[7]) ?? 0.0) : 0.0
                ))

            case "SUBAREAS":
                guard tokens.count >= 6, let i = scIdx[tokens[0]] else { continue }
                model.subcatchments[i].nImperv = Double(tokens[1]) ?? 0.012
                model.subcatchments[i].nPerv = Double(tokens[2]) ?? 0.10
                model.subcatchments[i].sImperv = Double(tokens[3]) ?? 1.5
                model.subcatchments[i].sPerv = Double(tokens[4]) ?? 4.0
                model.subcatchments[i].pctZero = Double(tokens[5]) ?? 25.0

            case "INFILTRATION":
                guard tokens.count >= 5, let i = scIdx[tokens[0]] else { continue }
                model.subcatchments[i].maxRate = Double(tokens[1]) ?? 75.0
                model.subcatchments[i].minRate = Double(tokens[2]) ?? 10.0
                model.subcatchments[i].decay = Double(tokens[3]) ?? 4.0
                model.subcatchments[i].dryTime = Double(tokens[4]) ?? 7.0
                model.subcatchments[i].maxInfil = tokens.count > 5 ? (Double(tokens[5]) ?? 0.0) : 0.0

            case "POLYGONS":
                guard tokens.count >= 3, let x = Double(tokens[1]), let y = Double(tokens[2]), let i = scIdx[tokens[0]] else { continue }
                model.subcatchments[i].polygon.append(Point2D(x: x, y: y))

            case "JUNCTIONS":
                let id = tokens[0]
                let elev = tokens.count > 1 ? (Double(tokens[1]) ?? 0) : 0
                let maxD = tokens.count > 2 ? (Double(tokens[2]) ?? 3.0) : 3.0
                let initD = tokens.count > 3 ? (Double(tokens[3]) ?? 0) : 0
                let surD = tokens.count > 4 ? (Double(tokens[4]) ?? 0) : 0
                let pond = tokens.count > 5 ? (Double(tokens[5]) ?? 0) : 0
                jIdx[id] = model.junctions.count
                model.junctions.append(SWMMJunction(id: id, invertElev: elev, maxDepth: maxD, initDepth: initD, surchargeDepth: surD, pondedArea: pond))

            case "OUTFALLS":
                let id = tokens[0]
                let elev = tokens.count > 1 ? (Double(tokens[1]) ?? 0) : 0
                let typ = tokens.count > 2 ? (SWMMOutfallType(rawValue: tokens[2].uppercased()) ?? .free) : .free
                let stage = tokens.count > 3 ? (Double(tokens[3]) ?? 0) : 0
                let gated = tokens.contains { $0.uppercased() == "YES" }
                oIdx[id] = model.outfalls.count
                model.outfalls.append(SWMMOutfall(id: id, invertElev: elev, outfallType: typ, fixedStage: stage, gated: gated))

            case "STORAGE":
                let id = tokens[0]
                let elev = tokens.count > 1 ? (Double(tokens[1]) ?? 0) : 0
                let maxD = tokens.count > 2 ? (Double(tokens[2]) ?? 5.0) : 5.0
                let initD = tokens.count > 3 ? (Double(tokens[3]) ?? 0) : 0
                let a = tokens.count > 5 ? (Double(tokens[5]) ?? 100) : 100
                let b = tokens.count > 6 ? (Double(tokens[6]) ?? 0) : 0
                let c = tokens.count > 7 ? (Double(tokens[7]) ?? 0) : 0
                sIdx[id] = model.storages.count
                model.storages.append(SWMMStorage(id: id, invertElev: elev, maxDepth: maxD, initDepth: initD, coeffA: a, expB: b, constC: c))

            case "CONDUITS":
                guard tokens.count >= 5 else { continue }
                let id = tokens[0]
                let c = SWMMConduit(
                    id: id,
                    fromNode: tokens[1],
                    toNode: tokens[2],
                    length: Double(tokens[3]) ?? 100,
                    roughness: Double(tokens[4]) ?? 0.013,
                    inOffset: tokens.count > 5 ? (Double(tokens[5]) ?? 0) : 0,
                    outOffset: tokens.count > 6 ? (Double(tokens[6]) ?? 0) : 0,
                    initFlow: tokens.count > 7 ? (Double(tokens[7]) ?? 0) : 0,
                    maxFlow: tokens.count > 8 ? (Double(tokens[8]) ?? 0) : 0
                )
                cIdx[id] = model.conduits.count
                model.conduits.append(c)

            case "PUMPS":
                guard tokens.count >= 4 else { continue }
                let p = SWMMPump(
                    id: tokens[0],
                    fromNode: tokens[1],
                    toNode: tokens[2],
                    curveName: tokens[3],
                    initialStatus: tokens.count > 4 ? tokens[4] : "ON",
                    startupDepth: tokens.count > 5 ? (Double(tokens[5]) ?? 0) : 0,
                    shutoffDepth: tokens.count > 6 ? (Double(tokens[6]) ?? 0) : 0
                )
                model.pumps.append(p)

            case "ORIFICES":
                guard tokens.count >= 6 else { continue }
                let id = tokens[0]
                orIdx[id] = model.orifices.count
                model.orifices.append(SWMMOrifice(
                    id: id,
                    fromNode: tokens[1],
                    toNode: tokens[2],
                    type: tokens[3].uppercased(),
                    offset: Double(tokens[4]) ?? 0,
                    dischargeCoeff: Double(tokens[5]) ?? 0.65
                ))

            case "WEIRS":
                guard tokens.count >= 6 else { continue }
                let id = tokens[0]
                wIdx[id] = model.weirs.count
                model.weirs.append(SWMMWeir(
                    id: id,
                    fromNode: tokens[1],
                    toNode: tokens[2],
                    type: tokens[3].uppercased(),
                    crestHeight: Double(tokens[4]) ?? 0,
                    dischargeCoeff: Double(tokens[5]) ?? 1.84
                ))

            case "XSECTIONS":
                guard tokens.count >= 3 else { continue }
                let id = tokens[0]
                let shape = SWMMConduitShape(rawValue: tokens[1].uppercased()) ?? .circular
                let g1 = Double(tokens[2]) ?? 0.4
                let g2 = tokens.count > 3 ? (Double(tokens[3]) ?? 0) : 0
                let g3 = tokens.count > 4 ? (Double(tokens[4]) ?? 0) : 0
                let g4 = tokens.count > 5 ? (Double(tokens[5]) ?? 0) : 0
                let barrels = tokens.count > 6 ? (Int(tokens[6]) ?? 1) : 1
                if let i = cIdx[id] {
                    model.conduits[i].shape = shape
                    model.conduits[i].geom1 = g1
                    model.conduits[i].geom2 = g2
                    model.conduits[i].geom3 = g3
                    model.conduits[i].geom4 = g4
                    model.conduits[i].barrels = max(1, barrels)
                } else if let i = orIdx[id] {
                    model.orifices[i].shape = shape
                    model.orifices[i].geom1 = g1
                    model.orifices[i].geom2 = g2
                } else if let i = wIdx[id] {
                    model.weirs[i].geom1 = g1
                    model.weirs[i].geom2 = g2
                }

            case "CURVES":
                guard tokens.count >= 3 else { continue }
                let id = tokens[0]
                if tokens.count >= 4, let cType = SWMMCurveType(rawValue: tokens[1].uppercased()),
                   let x = Double(tokens[2]), let y = Double(tokens[3]) {
                    if let i = crvIdx[id] {
                        model.curves[i].type = cType
                        model.curves[i].points.append(SWMMCurvePoint(x: x, y: y))
                    } else {
                        crvIdx[id] = model.curves.count
                        model.curves.append(SWMMCurve(id: id, type: cType, points: [SWMMCurvePoint(x: x, y: y)]))
                    }
                } else if let x = Double(tokens[1]), let y = Double(tokens[2]) {
                    if let i = crvIdx[id] {
                        model.curves[i].points.append(SWMMCurvePoint(x: x, y: y))
                    } else {
                        crvIdx[id] = model.curves.count
                        model.curves.append(SWMMCurve(id: id, type: .pump3, points: [SWMMCurvePoint(x: x, y: y)]))
                    }
                }

            case "INFLOWS":
                guard tokens.count >= 3 else { continue }
                let id = tokens[0]
                let param = tokens[1].uppercased()
                if param == "FLOW", let i = jIdx[id] {
                    let ts = tokens[2]
                    if ts != "\"\"" { model.junctions[i].inflowTimeSeries = ts }
                    if tokens.count >= 7, let base = Double(tokens[6]) {
                        model.junctions[i].baseInflow = base
                    } else if let base = Double(tokens[2]) {
                        model.junctions[i].baseInflow = base
                        model.junctions[i].inflowTimeSeries = ""
                    }
                } else if param == "FLOW", let i = sIdx[id] {
                    let ts = tokens[2]
                    if ts != "\"\"" { model.storages[i].inflowTimeSeries = ts }
                    if tokens.count >= 7, let base = Double(tokens[6]) {
                        model.storages[i].baseInflow = base
                    } else if let base = Double(tokens[2]) {
                        model.storages[i].baseInflow = base
                        model.storages[i].inflowTimeSeries = ""
                    }
                } else {
                    model.extraSections["INFLOWS", default: []].append(rawLine)
                }

            case "TIMESERIES":
                guard tokens.count >= 3 else { continue }
                let id = tokens[0]
                let timeStr: String
                let val: Double
                if tokens.count >= 4, tokens[1].contains("/") || tokens[1].contains("-") {
                    timeStr = tokens[2]
                    val = Double(tokens[3]) ?? 0
                } else {
                    timeStr = tokens[1]
                    val = Double(tokens[2]) ?? 0
                }
                if let i = tsIdx[id] {
                    model.timeSeries[i].entries.append((timeStr, val))
                } else {
                    tsIdx[id] = model.timeSeries.count
                    model.timeSeries.append(SWMMTimeSeries(id: id, entries: [(timeStr, val)]))
                }

            case "COORDINATES":
                guard tokens.count >= 3, let x = Double(tokens[1]), let y = Double(tokens[2]) else { continue }
                let id = tokens[0]
                if let i = jIdx[id] { model.junctions[i].x = x; model.junctions[i].y = y }
                else if let i = oIdx[id] { model.outfalls[i].x = x; model.outfalls[i].y = y }
                else if let i = sIdx[id] { model.storages[i].x = x; model.storages[i].y = y }

            case "VERTICES":
                guard tokens.count >= 3, let x = Double(tokens[1]), let y = Double(tokens[2]) else { continue }
                if let i = cIdx[tokens[0]] {
                    model.conduits[i].vertices.append(Point2D(x: x, y: y))
                }

            case "2D_VERTICES":
                guard tokens.count >= 3, let x = Double(tokens[0]), let y = Double(tokens[1]), let z = Double(tokens[2]) else { continue }
                let tag = tokens.count > 3 ? tokens[3] : ""
                model.surfaceMesh.vertices.append(SWMM2DVertex(x: x, y: y, z: z, tag: tag))

            case "2D_TRIANGLES":
                guard tokens.count >= 3, let v1 = Int(tokens[0]), let v2 = Int(tokens[1]), let v3 = Int(tokens[2]) else { continue }
                let n = tokens.count > 3 ? (Double(tokens[3]) ?? 0.025) : 0.025
                let tag = tokens.count > 4 ? tokens[4] : ""
                model.surfaceMesh.triangles.append(SWMM2DTriangle(v1: v1, v2: v2, v3: v3, manningsN: n, tag: tag))

            case "2D_VERTEX_NODE_MAP":
                guard tokens.count >= 2, let vIdx = Int(tokens[0]) else { continue }
                let cd = tokens.count > 2 ? (Double(tokens[2]) ?? 0.65) : 0.65
                let area = tokens.count > 3 ? (Double(tokens[3]) ?? 2.0) : 2.0
                model.surfaceMesh.couplings.append(SWMM2DCoupling(targetIndex: vIdx, targetTag: "", nodeID: tokens[1], cd: cd, area: area, isTriangle: false))

            case "2D_TRIANGLE_NODE_MAP":
                guard tokens.count >= 2 else { continue }
                let cd = tokens.count > 2 ? (Double(tokens[2]) ?? 0.65) : 0.65
                let area = tokens.count > 3 ? (Double(tokens[3]) ?? 2.0) : 2.0
                if let tIdx = Int(tokens[0]) {
                    model.surfaceMesh.couplings.append(SWMM2DCoupling(targetIndex: tIdx, targetTag: "", nodeID: tokens[1], cd: cd, area: area, isTriangle: true))
                } else {
                    model.surfaceMesh.couplings.append(SWMM2DCoupling(targetIndex: -1, targetTag: tokens[0], nodeID: tokens[1], cd: cd, area: area, isTriangle: true))
                }

            case "REPORT":
                break

            default:
                if !section.isEmpty {
                    model.extraSections[section, default: []].append(rawLine)
                }
            }
        }
        if let meta = ElevationCommentCodec.decodeMetadata(fromBase64: elevMetaB64) {
            model.elevationMetadata = meta
            if meta.sourceName != "Unknown" { model.elevationSource = meta.sourceName }
            if meta.sourceResolutionMeters > 0 { model.elevationResolutionMeters = meta.sourceResolutionMeters }
        }
        if let prov = ElevationCommentCodec.decodeProvenance(fromBase64: elevProvB64) {
            model.elevationProvenance = prov
        }
        if let grounds = ElevationCommentCodec.decodeSWMMGround(fromBase64: swmmGroundB64) {
            for (id, rec) in grounds {
                if let i = jIdx[id] {
                    model.junctions[i].groundRaw = rec.groundRaw
                    model.junctions[i].groundDesign = rec.groundDesign
                } else if let i = oIdx[id] {
                    model.outfalls[i].groundRaw = rec.groundRaw
                    model.outfalls[i].groundDesign = rec.groundDesign
                } else if let i = sIdx[id] {
                    model.storages[i].groundRaw = rec.groundRaw
                    model.storages[i].groundDesign = rec.groundDesign
                }
            }
        }
        if !liftStationsB64.isEmpty {
            model.liftStations = SWMMLiftStationCommentCodec.decode(fromBase64: liftStationsB64)
        }
        // Legacy SWMM files loaded without provenance tags receive origin `.unknown` on every untagged node.
        let units = model.options.flowUnits.isSI ? "m" : "ft"
        let parseTS = ElevationTimestamp.nowISO8601()
        for j in model.junctions where model.elevationProvenance[j.id] == nil {
            model.elevationProvenance[j.id] = ElevationProvenance(value: j.effectiveGroundRaw, origin: .unknown, units: units, timestamp: parseTS)
        }
        for o in model.outfalls where model.elevationProvenance[o.id] == nil {
            model.elevationProvenance[o.id] = ElevationProvenance(value: o.effectiveGroundRaw, origin: .unknown, units: units, timestamp: parseTS)
        }
        for s in model.storages where model.elevationProvenance[s.id] == nil {
            model.elevationProvenance[s.id] = ElevationProvenance(value: s.effectiveGroundRaw, origin: .unknown, units: units, timestamp: parseTS)
        }
        return model
    }

    public func write(_ model: SWMMModel, to url: URL, include2DSections: Bool = true) throws {
        try serialize(model, include2DSections: include2DSections).write(to: url, atomically: true, encoding: .utf8)
    }

    public func serialize(_ model: SWMMModel, include2DSections: Bool = true) -> String {
        var out: [String] = []

        out.append("[TITLE]")
        for l in model.title { out.append(l) }
        out.append("")

        out.append("[OPTIONS]")
        out.append("FLOW_UNITS\t\(model.options.flowUnits.rawValue)")
        out.append("INFILTRATION\tHORTON")
        out.append("FLOW_ROUTING\t\(model.options.routingModel.rawValue)")
        out.append("FORCE_MAIN_EQUATION\t\(model.options.forceMainEquation.rawValue)")
        out.append("LINK_OFFSETS\tDEPTH")
        out.append("MIN_SLOPE\t\(fmt(model.options.minSlope))")
        out.append("ALLOW_PONDING\tYES")
        out.append("START_DATE\t\(model.options.startDate)")
        out.append("START_TIME\t\(model.options.startTime)")
        out.append("REPORT_START_DATE\t\(model.options.reportStartDate)")
        out.append("REPORT_START_TIME\t\(model.options.reportStartTime)")
        out.append("END_DATE\t\(model.options.endDate)")
        out.append("END_TIME\t\(model.options.endTime)")
        out.append("WET_STEP\t\(model.options.wetStep)")
        out.append("DRY_STEP\t\(model.options.dryStep)")
        out.append("ROUTING_STEP\t\(model.options.routingStep)")
        if model.options.routingModel == .dynwave {
            out.append("VARIABLE_STEP\t0.75")
            out.append("INERTIAL_DAMPING\tPARTIAL")
            out.append("NORMAL_FLOW_LIMITED\tBOTH")
        }
        out.append("REPORT_STEP\t\(model.options.reportStep)")
        out.append("HEAD_TOLERANCE\t\(fmt(model.options.headTolerance))")
        out.append("")

        if !model.rainGages.isEmpty {
            out.append("[RAINGAGES]")
            out.append(";;Name\tFormat\tInterval\tSCF\tSource")
            for rg in model.rainGages {
                out.append("\(rg.id)\t\(rg.format)\t\(rg.interval)\t\(fmt(rg.scf))\tTIMESERIES\t\(rg.seriesName)")
            }
            out.append("")
        }

        if !model.subcatchments.isEmpty {
            let fallbackGage = model.rainGages.first?.id ?? "*"
            let fallbackOutlet = model.allNodeIDs.first ?? "*"
            out.append("[SUBCATCHMENTS]")
            out.append(";;Name\tRainGage\tOutlet\tArea\t%Imperv\tWidth\t%Slope\tCurbLen")
            for sc in model.subcatchments {
                let gage = sc.rainGage.trimmingCharacters(in: .whitespaces).isEmpty ? fallbackGage : sc.rainGage
                let outlet = sc.outlet.trimmingCharacters(in: .whitespaces).isEmpty ? fallbackOutlet : sc.outlet
                out.append("\(sc.id)\t\(gage)\t\(outlet)\t\(fmt(sc.area))\t\(fmt(sc.impervPct))\t\(fmt(sc.width))\t\(fmt(sc.slopePct))\t\(fmt(sc.curbLength))")
            }
            out.append("")

            out.append("[SUBAREAS]")
            out.append(";;Subcatchment\tN-Imperv\tN-Perv\tS-Imperv\tS-Perv\tPctZero\tRouteTo")
            for sc in model.subcatchments {
                out.append("\(sc.id)\t\(fmt(sc.nImperv))\t\(fmt(sc.nPerv))\t\(fmt(sc.sImperv))\t\(fmt(sc.sPerv))\t\(fmt(sc.pctZero))\tOUTLET")
            }
            out.append("")

            out.append("[INFILTRATION]")
            out.append(";;Subcatchment\tMaxRate\tMinRate\tDecay\tDryTime\tMaxInfil")
            for sc in model.subcatchments {
                out.append("\(sc.id)\t\(fmt(sc.maxRate))\t\(fmt(sc.minRate))\t\(fmt(sc.decay))\t\(fmt(sc.dryTime))\t\(fmt(sc.maxInfil))")
            }
            out.append("")
        }

        out.append("[JUNCTIONS]")
        out.append(";;Name\tElevation\tMaxDepth\tInitDepth\tSurDepth\tAponded")
        for j in model.junctions {
            out.append("\(j.id)\t\(fmt(j.invertElev))\t\(fmt(j.maxDepth))\t\(fmt(j.initDepth))\t\(fmt(j.surchargeDepth))\t\(fmt(j.pondedArea))")
        }
        out.append("")

        out.append("[OUTFALLS]")
        out.append(";;Name\tElevation\tType\tStageData\tGated")
        for o in model.outfalls {
            let gated = o.gated ? "YES" : "NO"
            if o.outfallType == .fixed {
                out.append("\(o.id)\t\(fmt(o.invertElev))\t\(o.outfallType.rawValue)\t\(fmt(o.fixedStage))\t\(gated)")
            } else {
                out.append("\(o.id)\t\(fmt(o.invertElev))\t\(o.outfallType.rawValue)\t\t\(gated)")
            }
        }
        out.append("")

        if !model.storages.isEmpty {
            out.append("[STORAGE]")
            for s in model.storages {
                out.append("\(s.id)\t\(fmt(s.invertElev))\t\(fmt(s.maxDepth))\t\(fmt(s.initDepth))\tFUNCTIONAL\t\(fmt(s.coeffA))\t\(fmt(s.expB))\t\(fmt(s.constC))")
            }
            out.append("")
        }

        out.append("[CONDUITS]")
        out.append(";;Name\tFromNode\tToNode\tLength\tRoughness\tInOffset\tOutOffset\tInitFlow\tMaxFlow")
        for c in model.conduits {
            out.append("\(c.id)\t\(c.fromNode)\t\(c.toNode)\t\(fmt(c.length))\t\(fmt(c.roughness))\t\(fmt(c.inOffset))\t\(fmt(c.outOffset))\t\(fmt(c.initFlow))\t\(fmt(c.maxFlow))")
        }
        out.append("")

        if !model.pumps.isEmpty {
            out.append("[PUMPS]")
            for p in model.pumps {
                out.append("\(p.id)\t\(p.fromNode)\t\(p.toNode)\t\(p.curveName)\t\(p.initialStatus)\t\(fmt(p.startupDepth))\t\(fmt(p.shutoffDepth))")
            }
            out.append("")
        }

        if !model.orifices.isEmpty {
            out.append("[ORIFICES]")
            for o in model.orifices {
                out.append("\(o.id)\t\(o.fromNode)\t\(o.toNode)\t\(o.type)\t\(fmt(o.offset))\t\(fmt(o.dischargeCoeff))\tNO\t0")
            }
            out.append("")
        }

        if !model.weirs.isEmpty {
            out.append("[WEIRS]")
            for w in model.weirs {
                out.append("\(w.id)\t\(w.fromNode)\t\(w.toNode)\t\(w.type)\t\(fmt(w.crestHeight))\t\(fmt(w.dischargeCoeff))\tNO\t0\t1.72")
            }
            out.append("")
        }

        out.append("[XSECTIONS]")
        out.append(";;Link\tShape\tGeom1\tGeom2\tGeom3\tGeom4\tBarrels")
        for c in model.conduits {
            out.append("\(c.id)\t\(c.shape.rawValue)\t\(fmt(c.geom1))\t\(fmt(c.geom2))\t\(fmt(c.geom3))\t\(fmt(c.geom4))\t\(c.barrels)")
        }
        for o in model.orifices {
            out.append("\(o.id)\t\(o.shape.rawValue)\t\(fmt(o.geom1))\t\(fmt(o.geom2))\t0\t0")
        }
        for w in model.weirs {
            out.append("\(w.id)\tRECT_OPEN\t\(fmt(w.geom1))\t\(fmt(w.geom2))\t0\t0")
        }
        out.append("")

        if let pollLines = model.extraSections["POLLUTANTS"], !pollLines.isEmpty {
            out.append("[POLLUTANTS]")
            out.append(contentsOf: pollLines)
            out.append("")
        }

        let inflowJunctions = model.junctions.filter { $0.baseInflow != 0 || !$0.inflowTimeSeries.isEmpty }
        let inflowStorages = model.storages.filter { $0.baseInflow != 0 || !$0.inflowTimeSeries.isEmpty }
        let extraInflowLines = model.extraSections["INFLOWS"] ?? []
        if !inflowJunctions.isEmpty || !inflowStorages.isEmpty || !extraInflowLines.isEmpty {
            out.append("[INFLOWS]")
            out.append(";;Node\tConstituent\tTimeSeries\tType\tMfactor\tSfactor\tBaseline")
            for j in inflowJunctions {
                let ts = j.inflowTimeSeries.isEmpty ? "\"\"" : j.inflowTimeSeries
                out.append("\(j.id)\tFLOW\t\(ts)\tFLOW\t1.0\t1.0\t\(fmt(j.baseInflow))")
            }
            for s in inflowStorages {
                let ts = s.inflowTimeSeries.isEmpty ? "\"\"" : s.inflowTimeSeries
                out.append("\(s.id)\tFLOW\t\(ts)\tFLOW\t1.0\t1.0\t\(fmt(s.baseInflow))")
            }
            out.append(contentsOf: extraInflowLines)
            out.append("")
        }

        if !model.curves.isEmpty {
            out.append("[CURVES]")
            out.append(";;Name\tType\tX-Value\tY-Value")
            for crv in model.curves {
                for (idx, pt) in crv.points.enumerated() {
                    if idx == 0 {
                        out.append("\(crv.id)\t\(crv.type.rawValue)\t\(fmt(pt.x))\t\(fmt(pt.y))")
                    } else {
                        out.append("\(crv.id)\t\t\(fmt(pt.x))\t\(fmt(pt.y))")
                    }
                }
            }
            out.append("")
        }

        if !model.timeSeries.isEmpty {
            out.append("[TIMESERIES]")
            for ts in model.timeSeries {
                for e in ts.entries {
                    out.append("\(ts.id)\t\(e.time)\t\(fmt(e.value))")
                }
            }
            out.append("")
        }

        out.append("[REPORT]")
        out.append("INPUT\tNO")
        out.append("CONTROLS\tNO")
        out.append("SUBCATCHMENTS\tALL")
        out.append("NODES\tALL")
        out.append("LINKS\tALL")
        out.append("")

        out.append("[COORDINATES]")
        for j in model.junctions { out.append("\(j.id)\t\(fmt(j.x))\t\(fmt(j.y))") }
        for o in model.outfalls { out.append("\(o.id)\t\(fmt(o.x))\t\(fmt(o.y))") }
        for s in model.storages { out.append("\(s.id)\t\(fmt(s.x))\t\(fmt(s.y))") }
        out.append("")

        out.append("[VERTICES]")
        for c in model.conduits {
            for v in c.vertices { out.append("\(c.id)\t\(fmt(v.x))\t\(fmt(v.y))") }
        }
        out.append("")

        let polySubcatchments = model.subcatchments.filter { !$0.polygon.isEmpty }
        if !polySubcatchments.isEmpty {
            out.append("[Polygons]")
            for sc in polySubcatchments {
                for pt in sc.polygon { out.append("\(sc.id)\t\(fmt(pt.x))\t\(fmt(pt.y))") }
            }
            out.append("")
        }

        if include2DSections && !model.surfaceMesh.isEmpty {
            out.append("[2D_VERTICES]")
            out.append(";;X\tY\tZ\tTAG")
            for v in model.surfaceMesh.vertices {
                let tagStr = v.tag.isEmpty ? "" : "\t\(v.tag)"
                out.append("\(fmt(v.x))\t\(fmt(v.y))\t\(fmt(v.z))\(tagStr)")
            }
            out.append("")

            out.append("[2D_TRIANGLES]")
            out.append(";;V1\tV2\tV3\tMANNINGS_N\tTAG")
            for t in model.surfaceMesh.triangles {
                let tagStr = t.tag.isEmpty ? "" : "\t\(t.tag)"
                out.append("\(t.v1)\t\(t.v2)\t\(t.v3)\t\(fmt(t.manningsN))\(tagStr)")
            }
            out.append("")

            let vCouplings = model.surfaceMesh.couplings.filter { !$0.isTriangle }
            if !vCouplings.isEmpty {
                out.append("[2D_VERTEX_NODE_MAP]")
                out.append(";;VERTEX\tSWMM_NODE\tCD\tAREA")
                for c in vCouplings {
                    out.append("\(c.targetIndex)\t\(c.nodeID)\t\(fmt(c.cd))\t\(fmt(c.area))")
                }
                out.append("")
            }

            let tCouplings = model.surfaceMesh.couplings.filter { $0.isTriangle }
            if !tCouplings.isEmpty {
                out.append("[2D_TRIANGLE_NODE_MAP]")
                out.append(";;TRIANGLE_OR_TAG\tSWMM_NODE\tCD\tAREA")
                for c in tCouplings {
                    let target = c.targetIndex >= 0 ? "\(c.targetIndex)" : c.targetTag
                    out.append("\(target)\t\(c.nodeID)\t\(fmt(c.cd))\t\(fmt(c.area))")
                }
                out.append("")
            }
        }

        for (sec, secLines) in model.extraSections.sorted(by: { $0.key < $1.key }) where sec != "POLLUTANTS" && sec != "INFLOWS" {
            if !include2DSections && sec.hasPrefix("2D_") { continue }
            out.append("[\(sec)]")
            out.append(contentsOf: secLines)
            out.append("")
        }

        // Lossless elevation metadata, per-node provenance, SWMM raw/design ground, and lift-station metadata comments (chunked <= 160 chars/line)
        if model.elevationMetadata != ElevationProjectMetadata() {
            out.append(contentsOf: ElevationCommentCodec.encodeMetadataLines(model.elevationMetadata))
        }
        out.append(contentsOf: ElevationCommentCodec.encodeProvenanceLines(model.elevationProvenance))
        out.append(contentsOf: ElevationCommentCodec.encodeSWMMGroundLines(model))
        out.append(contentsOf: SWMMLiftStationCommentCodec.encodeLines(model.liftStations))

        return out.joined(separator: "\n") + "\n"
    }

    private func fmt(_ v: Double) -> String {
        if v.isNaN || v.isInfinite { return "0" }
        if abs(v - v.rounded()) < 1e-12 && abs(v) < 1e12 { return String(format: "%.0f", v) }
        return String(format: "%.15g", v)
    }
}
