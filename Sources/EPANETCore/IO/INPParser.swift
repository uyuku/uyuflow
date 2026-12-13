import Foundation

public enum INPParserError: LocalizedError {
    case unreadableFile(String)

    public var errorDescription: String? {
        switch self {
        case .unreadableFile(let path):
            return "Could not read EPANET input file at \(path)."
        }
    }
}

/// Lossless EPANET 2.2 / 2.3 `.inp` parser.
public struct INPParser {
    public init() {}

    public func parse(url: URL) throws -> NetworkModel {
        let data = try Data(contentsOf: url)
        let text = String(data: data, encoding: .utf8)
            ?? String(data: data, encoding: .isoLatin1)
            ?? String(decoding: data, as: UTF8.self)
        return parse(text: text)
    }

    public func parse(text: String) -> NetworkModel {
        var model = NetworkModel()
        var currentSection = ""

        // Track comments immediately preceding pattern/curve blocks
        var pendingComment = ""
        var currentRule: RuleControl? = nil

        // Indexed lookup for fast patching of coordinates, quality, emitters, reactions, etc.
        var junctionIdx: [String: Int] = [:]
        var reservoirIdx: [String: Int] = [:]
        var tankIdx: [String: Int] = [:]
        var pipeIdx: [String: Int] = [:]
        var pumpIdx: [String: Int] = [:]
        var valveIdx: [String: Int] = [:]
        var patternIdx: [String: Int] = [:]
        var curveIdx: [String: Int] = [:]
        var elevMetaB64 = ""
        var elevProvB64 = ""

        func flushRule() {
            if let r = currentRule {
                model.rules.append(r)
                currentRule = nil
            }
        }

        // Windows-saved files often start with a UTF-8 BOM, which would hide the first [SECTION] header.
        let cleanedText = text.hasPrefix("\u{FEFF}") ? String(text.dropFirst()) : text
        let lines = cleanedText.replacingOccurrences(of: "\r\n", with: "\n")
            .replacingOccurrences(of: "\r", with: "\n")
            .components(separatedBy: "\n")

        for rawLine in lines {
            let trimmed = rawLine.trimmingCharacters(in: .whitespaces)

            // Detect section header: [SECTION]
            if trimmed.hasPrefix("[") && trimmed.contains("]") {
                flushRule()
                pendingComment = ""
                if let closeIdx = trimmed.firstIndex(of: "]") {
                    let name = trimmed[trimmed.index(after: trimmed.startIndex)..<closeIdx]
                        .trimmingCharacters(in: .whitespaces)
                        .uppercased()
                    currentSection = name
                }
                continue
            }

            if currentSection == "END" {
                break
            }

            if currentSection == "TITLE" {
                if !trimmed.isEmpty {
                    model.title.append(trimmed)
                }
                continue
            }

            if trimmed.isEmpty {
                continue
            }

            // Pure comment line (including lossless uyuflow elevation metadata/provenance tags)
            if trimmed.hasPrefix(";") {
                if let chunk = ElevationCommentCodec.extractPayload(prefix: ElevationCommentCodec.metaPrefix, from: trimmed) {
                    elevMetaB64 += chunk
                    continue
                }
                if let chunk = ElevationCommentCodec.extractPayload(prefix: ElevationCommentCodec.provPrefix, from: trimmed) {
                    elevProvB64 += chunk
                    continue
                }
                let commentBody = String(trimmed.dropFirst()).trimmingCharacters(in: .whitespaces)
                if !commentBody.isEmpty && !commentBody.uppercased().hasPrefix("ID") && !commentBody.uppercased().hasPrefix("X-COORD") && !commentBody.uppercased().hasPrefix("NODE") && !commentBody.uppercased().hasPrefix("LINK") && !commentBody.uppercased().hasPrefix("JUNCTION") && !commentBody.uppercased().hasPrefix("TANK") && !commentBody.uppercased().hasPrefix("TYPE") {
                    pendingComment = commentBody
                }
                continue
            }

            // Split inline comment cleanly (respecting quotes)
            let (codePart, inlineComment) = splitInlineComment(rawLine)
            let tokens = tokenize(codePart)
            if tokens.isEmpty { continue }

            switch currentSection {
            case "JUNCTIONS":
                let id = tokens[0]
                let elev = tokens.count > 1 ? (Double(tokens[1]) ?? 0) : 0
                let demand = tokens.count > 2 ? (Double(tokens[2]) ?? 0) : 0
                let pattern = tokens.count > 3 ? tokens[3] : ""
                let j = Junction(id: id, description: inlineComment, elevation: elev, baseDemand: demand, demandPattern: pattern)
                junctionIdx[id] = model.junctions.count
                model.junctions.append(j)

            case "RESERVOIRS":
                let id = tokens[0]
                let head = tokens.count > 1 ? (Double(tokens[1]) ?? 0) : 0
                let pattern = tokens.count > 2 ? tokens[2] : ""
                let r = Reservoir(id: id, description: inlineComment, totalHead: head, headPattern: pattern)
                reservoirIdx[id] = model.reservoirs.count
                model.reservoirs.append(r)

            case "TANKS":
                let id = tokens[0]
                let elev = tokens.count > 1 ? (Double(tokens[1]) ?? 0) : 0
                let initLvl = tokens.count > 2 ? (Double(tokens[2]) ?? 0) : 0
                let minLvl = tokens.count > 3 ? (Double(tokens[3]) ?? 0) : 0
                let maxLvl = tokens.count > 4 ? (Double(tokens[4]) ?? 0) : 0
                let diam = tokens.count > 5 ? (Double(tokens[5]) ?? 0) : 0
                let minVol = tokens.count > 6 ? (Double(tokens[6]) ?? 0) : 0
                var volCurve = ""
                var canOverflow = false
                if tokens.count > 7 {
                    let t7 = tokens[7]
                    if t7 == "*" {
                        volCurve = ""
                    } else if t7.uppercased() == "YES" || t7.uppercased() == "NO" {
                        canOverflow = (t7.uppercased() == "YES")
                    } else {
                        volCurve = t7
                    }
                }
                if tokens.count > 8 {
                    canOverflow = (tokens[8].uppercased() == "YES")
                }
                let t = Tank(
                    id: id,
                    description: inlineComment,
                    elevation: elev,
                    initLevel: initLvl,
                    minLevel: minLvl,
                    maxLevel: maxLvl,
                    diameter: diam,
                    minVolume: minVol,
                    volumeCurve: volCurve,
                    canOverflow: canOverflow
                )
                tankIdx[id] = model.tanks.count
                model.tanks.append(t)

            case "PIPES":
                guard tokens.count >= 6 else { continue }
                let id = tokens[0]
                let n1 = tokens[1]
                let n2 = tokens[2]
                let len = Double(tokens[3]) ?? 0
                let diam = Double(tokens[4]) ?? 0
                let rough = Double(tokens[5]) ?? 100
                let minor = tokens.count > 6 ? (Double(tokens[6]) ?? 0) : 0
                let statusStr = tokens.count > 7 ? tokens[7].uppercased() : "OPEN"
                let status: PipeInitialStatus = statusStr == "CLOSED" ? .closed : (statusStr == "CV" ? .cv : .open)
                let pipe = Pipe(
                    id: id,
                    startNode: n1,
                    endNode: n2,
                    description: inlineComment,
                    length: len,
                    diameter: diam,
                    roughness: rough,
                    minorLoss: minor,
                    initialStatus: status
                )
                pipeIdx[id] = model.pipes.count
                model.pipes.append(pipe)

            case "PUMPS":
                guard tokens.count >= 3 else { continue }
                let id = tokens[0]
                let n1 = tokens[1]
                let n2 = tokens[2]
                var pump = Pump(id: id, startNode: n1, endNode: n2, description: inlineComment)
                var i = 3
                while i + 1 < tokens.count {
                    let key = tokens[i].uppercased()
                    let val = tokens[i + 1]
                    switch key {
                    case "HEAD":
                        pump.pumpCurve = val
                    case "POWER":
                        pump.power = Double(val)
                    case "SPEED":
                        pump.speed = Double(val)
                    case "PATTERN":
                        pump.speedPattern = val
                    default:
                        break
                    }
                    i += 2
                }
                pumpIdx[id] = model.pumps.count
                model.pumps.append(pump)

            case "VALVES":
                guard tokens.count >= 6 else { continue }
                let id = tokens[0]
                let n1 = tokens[1]
                let n2 = tokens[2]
                let diam = Double(tokens[3]) ?? 0
                let vType = ValveType(rawValue: tokens[4].uppercased()) ?? .prv
                let setting = tokens[5]
                let minor = tokens.count > 6 ? (Double(tokens[6]) ?? 0) : 0
                let valve = Valve(
                    id: id,
                    startNode: n1,
                    endNode: n2,
                    description: inlineComment,
                    diameter: diam,
                    valveType: vType,
                    setting: setting,
                    minorLoss: minor
                )
                valveIdx[id] = model.valves.count
                model.valves.append(valve)

            case "TAGS":
                guard tokens.count >= 3 else { continue }
                let objType = tokens[0].uppercased()
                let id = tokens[1]
                let tag = tokens[2]
                if objType == "NODE" {
                    if let idx = junctionIdx[id] { model.junctions[idx].tag = tag }
                    else if let idx = reservoirIdx[id] { model.reservoirs[idx].tag = tag }
                    else if let idx = tankIdx[id] { model.tanks[idx].tag = tag }
                } else if objType == "LINK" {
                    if let idx = pipeIdx[id] { model.pipes[idx].tag = tag }
                    else if let idx = pumpIdx[id] { model.pumps[idx].tag = tag }
                    else if let idx = valveIdx[id] { model.valves[idx].tag = tag }
                }

            case "DEMANDS":
                guard tokens.count >= 2 else { continue }
                let id = tokens[0]
                let demand = Double(tokens[1]) ?? 0
                let pat = tokens.count > 2 ? tokens[2] : ""
                let cat = inlineComment
                if let idx = junctionIdx[id] {
                    model.junctions[idx].demandCategories.append(DemandCategory(baseDemand: demand, pattern: pat, category: cat))
                }

            case "STATUS":
                guard tokens.count >= 2 else { continue }
                let id = tokens[0]
                let val = tokens[1]
                if let idx = pipeIdx[id] {
                    if val.uppercased() == "CLOSED" { model.pipes[idx].initialStatus = .closed }
                    else if val.uppercased() == "OPEN" { model.pipes[idx].initialStatus = .open }
                } else if let idx = pumpIdx[id] {
                    model.pumps[idx].initialStatus = val
                } else if let idx = valveIdx[id] {
                    if val.uppercased() == "OPEN" { model.valves[idx].fixedStatus = .open }
                    else if val.uppercased() == "CLOSED" { model.valves[idx].fixedStatus = .closed }
                }

            case "PATTERNS":
                guard tokens.count >= 2 else { continue }
                let id = tokens[0]
                let mults = tokens.dropFirst().compactMap { Double($0) }
                if let idx = patternIdx[id] {
                    model.patterns[idx].multipliers.append(contentsOf: mults)
                } else {
                    patternIdx[id] = model.patterns.count
                    model.patterns.append(TimePattern(id: id, comment: pendingComment, multipliers: mults))
                    pendingComment = ""
                }

            case "CURVES":
                guard tokens.count >= 3, let x = Double(tokens[1]), let y = Double(tokens[2]) else { continue }
                let id = tokens[0]
                if let idx = curveIdx[id] {
                    model.curves[idx].points.append(Point2D(x: x, y: y))
                } else {
                    var cType: CurveType = .pump
                    var comment = pendingComment
                    let upperComment = pendingComment.uppercased()
                    for ct in CurveType.allCases {
                        if upperComment.hasPrefix(ct.rawValue + ":") {
                            cType = ct
                            comment = String(pendingComment.dropFirst(ct.rawValue.count + 1)).trimmingCharacters(in: .whitespaces)
                            break
                        }
                    }
                    curveIdx[id] = model.curves.count
                    model.curves.append(DataCurve(id: id, curveType: cType, comment: comment, points: [Point2D(x: x, y: y)]))
                    pendingComment = ""
                }

            case "CONTROLS":
                model.simpleControls.append(codePart.trimmingCharacters(in: .whitespaces))

            case "RULES":
                let clean = codePart.trimmingCharacters(in: .whitespaces)
                if tokens[0].uppercased() == "RULE" {
                    flushRule()
                    let ruleName = tokens.count > 1 ? tokens.dropFirst().joined(separator: " ") : "Rule\(model.rules.count + 1)"
                    currentRule = RuleControl(name: ruleName, lines: [])
                } else {
                    if currentRule == nil {
                        currentRule = RuleControl(name: "Rule\(model.rules.count + 1)", lines: [])
                    }
                    currentRule?.lines.append(clean)
                }

            case "ENERGY":
                let upper0 = tokens[0].uppercased()
                if upper0 == "GLOBAL" && tokens.count >= 3 {
                    let key = tokens[1].uppercased()
                    if key.hasPrefix("EFF") { model.energy.globalEfficiency = Double(tokens[2]) ?? 75 }
                    else if key.hasPrefix("PRI") { model.energy.globalPrice = Double(tokens[2]) ?? 0 }
                    else if key.hasPrefix("PAT") { model.energy.pricePattern = tokens[2] }
                } else if upper0 == "DEMAND" && tokens.count >= 3 && tokens[1].uppercased().hasPrefix("CHARGE") {
                    model.energy.demandCharge = Double(tokens[2]) ?? 0
                } else if upper0 == "PUMP" && tokens.count >= 4 {
                    let pid = tokens[1]
                    let key = tokens[2].uppercased()
                    let val = tokens[3]
                    if let idx = pumpIdx[pid] {
                        if key.hasPrefix("EFF") { model.pumps[idx].efficiencyCurve = val }
                        else if key.hasPrefix("PRI") { model.pumps[idx].energyPrice = Double(val) }
                        else if key.hasPrefix("PAT") { model.pumps[idx].pricePattern = val }
                    }
                }

            case "EMITTERS":
                guard tokens.count >= 2, let coeff = Double(tokens[1]) else { continue }
                if let idx = junctionIdx[tokens[0]] {
                    model.junctions[idx].emitterCoeff = coeff
                }

            case "QUALITY":
                guard tokens.count >= 2, let q = Double(tokens[1]) else { continue }
                let id = tokens[0]
                if let idx = junctionIdx[id] { model.junctions[idx].initialQuality = q }
                else if let idx = reservoirIdx[id] { model.reservoirs[idx].initialQuality = q }
                else if let idx = tankIdx[id] { model.tanks[idx].initialQuality = q }

            case "SOURCES":
                guard tokens.count >= 3, let val = Double(tokens[2]) else { continue }
                let id = tokens[0]
                let stype = SourceQualityType(rawValue: tokens[1].uppercased()) ?? .concen
                let spat = tokens.count > 3 ? tokens[3] : ""
                if let idx = junctionIdx[id] {
                    model.junctions[idx].sourceType = stype
                    model.junctions[idx].sourceQuality = val
                    model.junctions[idx].sourcePattern = spat
                } else if let idx = reservoirIdx[id] {
                    model.reservoirs[idx].sourceType = stype
                    model.reservoirs[idx].sourceQuality = val
                    model.reservoirs[idx].sourcePattern = spat
                } else if let idx = tankIdx[id] {
                    model.tanks[idx].sourceType = stype
                    model.tanks[idx].sourceQuality = val
                    model.tanks[idx].sourcePattern = spat
                }

            case "REACTIONS":
                let k0 = tokens[0].uppercased()
                if k0 == "ORDER" && tokens.count >= 3 {
                    let k1 = tokens[1].uppercased()
                    let v = Double(tokens[2]) ?? 1
                    if k1 == "BULK" { model.reactions.bulkOrder = v }
                    else if k1 == "WALL" { model.reactions.wallOrder = v }
                    else if k1 == "TANK" { model.reactions.tankOrder = v }
                } else if k0 == "GLOBAL" && tokens.count >= 3 {
                    let k1 = tokens[1].uppercased()
                    let v = Double(tokens[2]) ?? 0
                    if k1 == "BULK" { model.reactions.globalBulk = v }
                    else if k1 == "WALL" { model.reactions.globalWall = v }
                } else if k0 == "LIMITING" && tokens.count >= 3 {
                    model.reactions.limitingPotential = Double(tokens[2]) ?? 0
                } else if k0 == "ROUGHNESS" && tokens.count >= 3 {
                    model.reactions.roughnessCorrelation = Double(tokens[2]) ?? 0
                } else if k0 == "BULK" && tokens.count >= 3, let v = Double(tokens[2]) {
                    if let idx = pipeIdx[tokens[1]] { model.pipes[idx].bulkCoeff = v }
                } else if k0 == "WALL" && tokens.count >= 3, let v = Double(tokens[2]) {
                    if let idx = pipeIdx[tokens[1]] { model.pipes[idx].wallCoeff = v }
                } else if k0 == "TANK" && tokens.count >= 3, let v = Double(tokens[2]) {
                    if let idx = tankIdx[tokens[1]] { model.tanks[idx].reactionCoeff = v }
                }

            case "MIXING":
                guard tokens.count >= 2 else { continue }
                if let idx = tankIdx[tokens[0]] {
                    model.tanks[idx].mixingModel = TankMixingModel(rawValue: tokens[1].uppercased()) ?? .mixed
                    if tokens.count >= 3 {
                        model.tanks[idx].mixingFraction = Double(tokens[2])
                    }
                }

            case "TIMES":
                parseTimeOption(tokens: tokens, into: &model.times)

            case "REPORT":
                let k0 = tokens[0].uppercased()
                if k0 == "STATUS" && tokens.count >= 2 { model.report.status = tokens[1] }
                else if k0 == "SUMMARY" && tokens.count >= 2 { model.report.summary = tokens[1] }
                else if k0 == "PAGE" && tokens.count >= 2 { model.report.page = Int(tokens[1]) ?? 0 }
                else if k0 == "ENERGY" && tokens.count >= 2 { model.report.energy = tokens[1] }
                else { model.report.extraLines.append(codePart.trimmingCharacters(in: .whitespaces)) }

            case "OPTIONS":
                parseOption(tokens: tokens, into: &model)
                // Keep options the app does not model (MAP, HYDRAULICS, SEGMENTS, ...) so saving does not drop them.
                let knownOptions: Set<String> = [
                    "UNITS", "HEADLOSS", "SPECIFIC", "VISCOSITY", "TRIALS", "ACCURACY", "CHECKFREQ",
                    "MAXCHECK", "DAMPLIMIT", "HEADERROR", "FLOWCHANGE", "UNBALANCED", "PATTERN", "DEMAND",
                    "MINIMUM", "REQUIRED", "PRESSURE", "EMITTER", "QUALITY", "DIFFUSIVITY", "TOLERANCE"
                ]
                if !knownOptions.contains(tokens[0].uppercased()) {
                    model.extraSections["OPTIONS", default: []].append(" " + codePart.trimmingCharacters(in: .whitespaces))
                }

            case "COORDINATES":
                guard tokens.count >= 3, let x = Double(tokens[1]), let y = Double(tokens[2]) else { continue }
                let id = tokens[0]
                if let idx = junctionIdx[id] { model.junctions[idx].x = x; model.junctions[idx].y = y }
                else if let idx = reservoirIdx[id] { model.reservoirs[idx].x = x; model.reservoirs[idx].y = y }
                else if let idx = tankIdx[id] { model.tanks[idx].x = x; model.tanks[idx].y = y }

            case "VERTICES":
                guard tokens.count >= 3, let x = Double(tokens[1]), let y = Double(tokens[2]) else { continue }
                let id = tokens[0]
                let pt = Point2D(x: x, y: y)
                if let idx = pipeIdx[id] { model.pipes[idx].vertices.append(pt) }
                else if let idx = pumpIdx[id] { model.pumps[idx].vertices.append(pt) }
                else if let idx = valveIdx[id] { model.valves[idx].vertices.append(pt) }

            case "LABELS":
                guard tokens.count >= 3, let x = Double(tokens[0]), let y = Double(tokens[1]) else { continue }
                let text = tokens[2]
                let anchor = tokens.count > 3 ? tokens[3] : ""
                model.labels.append(MapLabel(x: x, y: y, text: text, anchorNode: anchor))

            case "BACKDROP":
                let k0 = tokens[0].uppercased()
                if k0 == "DIMENSIONS" && tokens.count >= 5,
                   let x1 = Double(tokens[1]), let y1 = Double(tokens[2]),
                   let x2 = Double(tokens[3]), let y2 = Double(tokens[4]) {
                    model.backdrop.dimensions = BoundingBox(minX: x1, minY: y1, maxX: x2, maxY: y2)
                } else if k0 == "UNITS" && tokens.count >= 2 {
                    model.backdrop.units = MapUnits.allCases.first { $0.rawValue.caseInsensitiveCompare(tokens[1]) == .orderedSame } ?? .none
                } else if k0 == "FILE" && tokens.count >= 2 {
                    model.backdrop.file = tokens.dropFirst().joined(separator: " ")
                } else if k0 == "OFFSET" && tokens.count >= 3,
                          let ox = Double(tokens[1]), let oy = Double(tokens[2]) {
                    model.backdrop.offset = Point2D(x: ox, y: oy)
                }

            default:
                if !currentSection.isEmpty {
                    model.extraSections[currentSection, default: []].append(rawLine)
                }
            }
        }

        flushRule()
        if let meta = ElevationCommentCodec.decodeMetadata(fromBase64: elevMetaB64) {
            model.elevationMetadata = meta
        }
        if let prov = ElevationCommentCodec.decodeProvenance(fromBase64: elevProvB64) {
            model.elevationProvenance = prov
        }
        // Legacy files loaded without provenance tags receive origin `.unknown` on every untagged node.
        let units = model.hydraulics.flowUnits.isSI ? "m" : "ft"
        let parseTS = ElevationTimestamp.nowISO8601()
        for j in model.junctions where model.elevationProvenance[j.id] == nil {
            model.elevationProvenance[j.id] = ElevationProvenance(value: j.elevation, origin: .unknown, units: units, timestamp: parseTS)
        }
        for r in model.reservoirs where model.elevationProvenance[r.id] == nil {
            model.elevationProvenance[r.id] = ElevationProvenance(value: r.totalHead, origin: .unknown, units: units, timestamp: parseTS)
        }
        for t in model.tanks where model.elevationProvenance[t.id] == nil {
            model.elevationProvenance[t.id] = ElevationProvenance(value: t.elevation, origin: .unknown, units: units, timestamp: parseTS)
        }
        return model
    }

    // MARK: - Option Parsers

    private func parseTimeOption(tokens: [String], into times: inout TimeOptions) {
        let k0 = tokens[0].uppercased()
        let k1 = tokens.count > 1 ? tokens[1].uppercased() : ""
        if k0 == "DURATION" && tokens.count >= 2 {
            times.duration = tokens.dropFirst().joined(separator: " ")
        } else if k0 == "HYDRAULIC" && k1 == "TIMESTEP" && tokens.count >= 3 {
            times.hydraulicTimestep = tokens.dropFirst(2).joined(separator: " ")
        } else if k0 == "QUALITY" && k1 == "TIMESTEP" && tokens.count >= 3 {
            times.qualityTimestep = tokens.dropFirst(2).joined(separator: " ")
        } else if k0 == "RULE" && k1 == "TIMESTEP" && tokens.count >= 3 {
            times.ruleTimestep = tokens.dropFirst(2).joined(separator: " ")
        } else if k0 == "PATTERN" && k1 == "TIMESTEP" && tokens.count >= 3 {
            times.patternTimestep = tokens.dropFirst(2).joined(separator: " ")
        } else if k0 == "PATTERN" && k1 == "START" && tokens.count >= 3 {
            times.patternStart = tokens.dropFirst(2).joined(separator: " ")
        } else if k0 == "REPORT" && k1 == "TIMESTEP" && tokens.count >= 3 {
            times.reportTimestep = tokens.dropFirst(2).joined(separator: " ")
        } else if k0 == "REPORT" && k1 == "START" && tokens.count >= 3 {
            times.reportStart = tokens.dropFirst(2).joined(separator: " ")
        } else if k0 == "START" && k1.hasPrefix("CLOCK") && tokens.count >= 3 {
            times.startClocktime = tokens.dropFirst(2).joined(separator: " ")
        } else if k0 == "STATISTIC" && tokens.count >= 2 {
            times.statistic = ReportStatistic.allCases.first { $0.rawValue.caseInsensitiveCompare(tokens[1]) == .orderedSame } ?? .none
        }
    }

    private func parseOption(tokens: [String], into model: inout NetworkModel) {
        let k0 = tokens[0].uppercased()
        let k1 = tokens.count > 1 ? tokens[1].uppercased() : ""

        switch k0 {
        case "UNITS":
            if tokens.count >= 2, let u = FlowUnit(rawValue: tokens[1].uppercased()) {
                model.hydraulics.flowUnits = u
            }
        case "HEADLOSS":
            if tokens.count >= 2 {
                let raw = tokens[1].uppercased()
                if raw == "H-W" || raw == "HW" { model.hydraulics.headlossFormula = .hw }
                else if raw == "D-W" || raw == "DW" { model.hydraulics.headlossFormula = .dw }
                else if raw == "C-M" || raw == "CM" { model.hydraulics.headlossFormula = .cm }
            }
        case "SPECIFIC":
            if k1 == "GRAVITY" && tokens.count >= 3 { model.hydraulics.specificGravity = Double(tokens[2]) ?? 1.0 }
        case "VISCOSITY":
            if tokens.count >= 2 { model.hydraulics.relativeViscosity = Double(tokens[1]) ?? 1.0 }
        case "TRIALS":
            if tokens.count >= 2 { model.hydraulics.maxTrials = Int(tokens[1]) ?? 40 }
        case "ACCURACY":
            if tokens.count >= 2 { model.hydraulics.accuracy = Double(tokens[1]) ?? 0.001 }
        case "CHECKFREQ":
            if tokens.count >= 2 { model.hydraulics.checkFreq = Int(tokens[1]) ?? 2 }
        case "MAXCHECK":
            if tokens.count >= 2 { model.hydraulics.maxCheck = Int(tokens[1]) ?? 10 }
        case "DAMPLIMIT":
            if tokens.count >= 2 { model.hydraulics.dampLimit = Double(tokens[1]) ?? 0.0 }
        case "HEADERROR":
            if tokens.count >= 2 { model.hydraulics.headError = Double(tokens[1]) ?? 0.0 }
        case "FLOWCHANGE":
            if tokens.count >= 2 { model.hydraulics.flowChange = Double(tokens[1]) ?? 0.0 }
        case "UNBALANCED":
            if tokens.count >= 2 { model.hydraulics.unbalanced = tokens.dropFirst().joined(separator: " ") }
        case "PATTERN":
            if tokens.count >= 2 { model.hydraulics.defaultPattern = tokens[1] }
        case "DEMAND":
            if k1 == "MULTIPLIER" && tokens.count >= 3 {
                model.hydraulics.demandMultiplier = Double(tokens[2]) ?? 1.0
            } else if k1 == "MODEL" && tokens.count >= 3 {
                model.hydraulics.demandModel = tokens[2].uppercased() == "PDA" ? .pda : .dda
            }
        case "MINIMUM":
            if k1 == "PRESSURE" && tokens.count >= 3 { model.hydraulics.minimumPressure = Double(tokens[2]) ?? 0.0 }
        case "REQUIRED":
            if k1 == "PRESSURE" && tokens.count >= 3 { model.hydraulics.requiredPressure = Double(tokens[2]) ?? 0.1 }
        case "PRESSURE":
            if k1 == "EXPONENT" && tokens.count >= 3 {
                model.hydraulics.pressureExponent = Double(tokens[2]) ?? 0.5
            } else if tokens.count >= 2 {
                model.hydraulics.pressureUnits = tokens[1].uppercased()
            }
        case "EMITTER":
            if k1 == "EXPONENT" && tokens.count >= 3 { model.hydraulics.emitterExponent = Double(tokens[2]) ?? 0.5 }
        case "QUALITY":
            if tokens.count >= 2 {
                let q1 = tokens[1].uppercased()
                if q1 == "NONE" {
                    model.quality.analysisType = .none
                } else if q1 == "AGE" {
                    model.quality.analysisType = .age
                } else if q1 == "TRACE" {
                    model.quality.analysisType = .trace
                    model.quality.traceNode = tokens.count >= 3 ? tokens[2] : ""
                } else {
                    model.quality.analysisType = .chemical
                    model.quality.chemicalName = tokens[1]
                    model.quality.chemicalUnits = tokens.count >= 3 ? tokens[2] : "mg/L"
                }
            }
        case "DIFFUSIVITY":
            if tokens.count >= 2 { model.quality.relativeDiffusivity = Double(tokens[1]) ?? 1.0 }
        case "TOLERANCE":
            if tokens.count >= 2 { model.quality.tolerance = Double(tokens[1]) ?? 0.01 }
        default:
            break
        }
    }

    // MARK: - Tokenizer Helpers

    private func splitInlineComment(_ line: String) -> (String, String) {
        var inQuotes = false
        for idx in line.indices {
            let ch = line[idx]
            if ch == "\"" {
                inQuotes.toggle()
            } else if ch == ";" && !inQuotes {
                let code = String(line[..<idx])
                let comment = String(line[line.index(after: idx)...]).trimmingCharacters(in: .whitespaces)
                return (code, comment)
            }
        }
        return (line, "")
    }

    private func tokenize(_ text: String) -> [String] {
        var result: [String] = []
        var current = ""
        var inQuotes = false

        for ch in text {
            if ch == "\"" {
                if inQuotes {
                    result.append(current)
                    current = ""
                    inQuotes = false
                } else {
                    if !current.isEmpty {
                        result.append(current)
                        current = ""
                    }
                    inQuotes = true
                }
            } else if (ch == " " || ch == "\t") && !inQuotes {
                if !current.isEmpty {
                    result.append(current)
                    current = ""
                }
            } else {
                current.append(ch)
            }
        }
        if !current.isEmpty {
            result.append(current)
        }
        return result
    }
}
