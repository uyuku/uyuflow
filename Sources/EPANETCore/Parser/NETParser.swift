import Foundation

public enum NETParserError: LocalizedError {
    case invalidHeader
    case unsupportedVersion(Int)
    case unexpectedEOF
    case invalidValueType(UInt8, offset: Int)

    public var errorDescription: String? {
        switch self {
        case .invalidHeader:
            return "File is not a valid EPANET 2 binary (.net) project file."
        case .unsupportedVersion(let v):
            return "Unsupported EPANET .net file version (\(v))."
        case .unexpectedEOF:
            return "Unexpected end of file while reading EPANET .net binary stream."
        case .invalidValueType(let tag, let offset):
            return "Unexpected Delphi stream tag 0x\(String(tag, radix: 16)) at byte offset \(offset)."
        }
    }
}

/// Pure-Swift reader for classic Windows EPANET 2.0 / 2.2 binary project files (`.net`).
/// Implements the Borland Delphi `TReader` tagged binary stream format (`Ufileio.pas` / `Uglobals.pas`).
public struct NETParser: Sendable {
    public init() {}

    /// Fast magic-byte check (`0x06 0x09 "<EPANET2>"`).
    public static func isNETData(_ data: Data) -> Bool {
        let sig: [UInt8] = [0x06, 0x09, 0x3C, 0x45, 0x50, 0x41, 0x4E, 0x45, 0x54, 0x32, 0x3E]
        guard data.count >= sig.count else { return false }
        return data.prefix(sig.count).elementsEqual(sig)
    }

    public static func isNETFile(url: URL) -> Bool {
        guard let fh = try? FileHandle(forReadingFrom: url) else { return false }
        defer { try? fh.close() }
        guard let head = try? fh.read(upToCount: 16) else { return false }
        return isNETData(head)
    }

    public func parse(url: URL) throws -> NetworkModel {
        let data = try Data(contentsOf: url)
        return try parse(data: data)
    }

    public func parse(data: Data) throws -> NetworkModel {
        var r = DelphiBinaryReader(data: data)

        // 1. Header marker & version
        let header = try r.readString().trimmingCharacters(in: .whitespacesAndNewlines)
        guard header == "<EPANET2>" else {
            throw NETParserError.invalidHeader
        }
        let version = try r.readInteger()
        guard version >= 20000 && version <= 20399 else {
            throw NETParserError.unsupportedVersion(version)
        }

        // 2. Component counts (JUNCS=0 ... CNTRLS=9)
        for _ in 0...9 {
            _ = try r.readInteger()
        }

        var model = NetworkModel()

        // 3. Title, Notes, Options array, AutoLength
        let titleLine = try r.readString().trimmingCharacters(in: .whitespacesAndNewlines)
        let notesList = try r.readStringList()
        if !titleLine.isEmpty { model.title.append(titleLine) }
        for n in notesList {
            let t = n.trimmingCharacters(in: .whitespacesAndNewlines)
            if !t.isEmpty { model.title.append(t) }
        }

        let optData = try r.readStringArray()
        applyOptions(optData, version: version, to: &model)

        model.defaults.autoLength = try r.readBoolean()

        // 4. Time Patterns
        let nPatterns = try r.readInteger()
        for _ in 0..<max(0, nPatterns) {
            let id = try r.readString().trimmingCharacters(in: .whitespacesAndNewlines)
            let comment = try r.readString()
            let multStrings = try r.readStringList()
            let mults = multStrings.compactMap { parseNum($0) }
            model.patterns.append(TimePattern(
                id: id,
                comment: comment,
                multipliers: mults.isEmpty ? [1.0] : mults
            ))
        }

        // 5. Data Curves
        let nCurves = try r.readInteger()
        for _ in 0..<max(0, nCurves) {
            let id = try r.readString().trimmingCharacters(in: .whitespacesAndNewlines)
            let comment = try r.readString()
            let ctypeRaw = try r.readString().trimmingCharacters(in: .whitespacesAndNewlines).uppercased()
            let xs = try r.readStringList()
            let ys = try r.readStringList()
            let count = min(xs.count, ys.count)
            var pts: [Point2D] = []
            pts.reserveCapacity(count)
            for k in 0..<count {
                if let x = parseNum(xs[k]), let y = parseNum(ys[k]) {
                    pts.append(Point2D(x: x, y: y))
                }
            }
            let ctype: CurveType = {
                if ctypeRaw.hasPrefix("PUMP") { return .pump }
                if ctypeRaw.hasPrefix("EFF") { return .efficiency }
                if ctypeRaw.hasPrefix("VOL") { return .volume }
                if ctypeRaw.hasPrefix("HEAD") { return .headloss }
                return .generic
            }()
            model.curves.append(DataCurve(id: id, curveType: ctype, comment: comment, points: pts))
        }

        // 6. Junctions
        let nJuncs = try r.readInteger()
        for _ in 0..<max(0, nJuncs) {
            let id = try r.readString().trimmingCharacters(in: .whitespacesAndNewlines)
            let rawX = try r.readFloat()
            let rawY = try r.readFloat()
            let d = try r.readStringArray()
            let rawDemands = try r.readStringList()

            let x = sanitizeCoord(rawX)
            let y = sanitizeCoord(rawY)
            let baseDemand = parseNum(val(d, 3)) ?? 0
            let demandPattern = val(d, 4)

            var demandCats: [DemandCategory] = []
            for entry in rawDemands {
                if let cat = parseDemandCategoryLine(entry) {
                    demandCats.append(cat)
                }
            }

            let emitterVal = parseNum(val(d, 6))
            let srcQual = parseNum(val(d, 8))
            let srcPat = val(d, 9)
            let srcType = parseSourceType(val(d, 10))

            model.junctions.append(Junction(
                id: id,
                x: x,
                y: y,
                description: val(d, 0),
                tag: val(d, 1),
                elevation: parseNum(val(d, 2)) ?? 0,
                baseDemand: baseDemand,
                demandPattern: demandPattern,
                demandCategories: demandCats,
                emitterCoeff: (emitterVal ?? 0) != 0 ? emitterVal : nil,
                initialQuality: parseNum(val(d, 7)) ?? 0,
                sourceType: srcQual != nil ? (srcType ?? .concen) : nil,
                sourceQuality: srcQual,
                sourcePattern: srcPat
            ))
        }

        // 7. Reservoirs
        let nReservs = try r.readInteger()
        for _ in 0..<max(0, nReservs) {
            let id = try r.readString().trimmingCharacters(in: .whitespacesAndNewlines)
            let x = sanitizeCoord(try r.readFloat())
            let y = sanitizeCoord(try r.readFloat())
            let d = try r.readStringArray()

            let srcQual = parseNum(val(d, 5))
            let srcPat = val(d, 6)
            let srcType = parseSourceType(val(d, 7))

            model.reservoirs.append(Reservoir(
                id: id,
                x: x,
                y: y,
                description: val(d, 0),
                tag: val(d, 1),
                totalHead: parseNum(val(d, 2)) ?? 0,
                headPattern: val(d, 3),
                initialQuality: parseNum(val(d, 4)) ?? 0,
                sourceType: srcQual != nil ? (srcType ?? .concen) : nil,
                sourceQuality: srcQual,
                sourcePattern: srcPat
            ))
        }

        // 8. Tanks
        let nTanks = try r.readInteger()
        for _ in 0..<max(0, nTanks) {
            let id = try r.readString().trimmingCharacters(in: .whitespacesAndNewlines)
            let x = sanitizeCoord(try r.readFloat())
            let y = sanitizeCoord(try r.readFloat())
            let d = try r.readStringArray()

            let mixModel: TankMixingModel = {
                switch val(d, 9).uppercased() {
                case "2COMP": return .twoComp
                case "FIFO": return .fifo
                case "LIFO": return .lifo
                default: return .mixed
                }
            }()
            let mixFrac = parseNum(val(d, 10))
            let kBulk = parseNum(val(d, 11))
            let srcQual = parseNum(val(d, 13))
            let srcPat = val(d, 14)
            let srcType = parseSourceType(val(d, 15))
            let overflowStr = version >= 20200 ? val(d, 16).uppercased() : "NO"

            model.tanks.append(Tank(
                id: id,
                x: x,
                y: y,
                description: val(d, 0),
                tag: val(d, 1),
                elevation: parseNum(val(d, 2)) ?? 0,
                initLevel: parseNum(val(d, 3)) ?? 0,
                minLevel: parseNum(val(d, 4)) ?? 0,
                maxLevel: parseNum(val(d, 5)) ?? 0,
                diameter: parseNum(val(d, 6)) ?? 0,
                minVolume: parseNum(val(d, 7)) ?? 0,
                volumeCurve: val(d, 8),
                canOverflow: overflowStr == "YES" || overflowStr == "TRUE" || overflowStr == "1",
                mixingModel: mixModel,
                mixingFraction: mixFrac,
                reactionCoeff: kBulk,
                initialQuality: parseNum(val(d, 12)) ?? 0,
                sourceType: srcQual != nil ? (srcType ?? .concen) : nil,
                sourceQuality: srcQual,
                sourcePattern: srcPat
            ))
        }

        // 9. Pipes
        let nPipes = try r.readInteger()
        for _ in 0..<max(0, nPipes) {
            let id = try r.readString().trimmingCharacters(in: .whitespacesAndNewlines)
            let node1 = try r.readString().trimmingCharacters(in: .whitespacesAndNewlines)
            let node2 = try r.readString().trimmingCharacters(in: .whitespacesAndNewlines)
            let verts = try readVertices(&r)
            let d = try r.readStringArray()

            let status: PipeInitialStatus = {
                switch val(d, 6).uppercased() {
                case "CLOSED": return .closed
                case "CV": return .cv
                default: return .open
                }
            }()

            model.pipes.append(Pipe(
                id: id,
                startNode: node1,
                endNode: node2,
                vertices: verts,
                description: val(d, 0),
                tag: val(d, 1),
                length: parseNum(val(d, 2)) ?? 1000,
                diameter: parseNum(val(d, 3)) ?? 12,
                roughness: parseNum(val(d, 4)) ?? 100,
                minorLoss: parseNum(val(d, 5)) ?? 0,
                initialStatus: status,
                bulkCoeff: parseNum(val(d, 7)),
                wallCoeff: parseNum(val(d, 8))
            ))
        }

        // 10. Pumps
        let nPumps = try r.readInteger()
        for _ in 0..<max(0, nPumps) {
            let id = try r.readString().trimmingCharacters(in: .whitespacesAndNewlines)
            let node1 = try r.readString().trimmingCharacters(in: .whitespacesAndNewlines)
            let node2 = try r.readString().trimmingCharacters(in: .whitespacesAndNewlines)
            let verts = try readVertices(&r)
            let d = try r.readStringArray()

            let statusRaw = val(d, 6)
            model.pumps.append(Pump(
                id: id,
                startNode: node1,
                endNode: node2,
                vertices: verts,
                description: val(d, 0),
                tag: val(d, 1),
                pumpCurve: val(d, 2),
                power: parseNum(val(d, 3)),
                speed: parseNum(val(d, 4)),
                speedPattern: val(d, 5),
                initialStatus: statusRaw.isEmpty ? "Open" : statusRaw,
                efficiencyCurve: val(d, 7),
                energyPrice: parseNum(val(d, 8)),
                pricePattern: val(d, 9)
            ))
        }

        // 11. Valves
        let nValves = try r.readInteger()
        for _ in 0..<max(0, nValves) {
            let id = try r.readString().trimmingCharacters(in: .whitespacesAndNewlines)
            let node1 = try r.readString().trimmingCharacters(in: .whitespacesAndNewlines)
            let node2 = try r.readString().trimmingCharacters(in: .whitespacesAndNewlines)
            let verts = try readVertices(&r)
            let d = try r.readStringArray()

            let vType = ValveType(rawValue: val(d, 3).uppercased()) ?? .prv
            let fixedStatus: ValveFixedStatus = {
                switch val(d, 6).uppercased() {
                case "OPEN": return .open
                case "CLOSED": return .closed
                default: return .none
                }
            }()

            model.valves.append(Valve(
                id: id,
                startNode: node1,
                endNode: node2,
                vertices: verts,
                description: val(d, 0),
                tag: val(d, 1),
                diameter: parseNum(val(d, 2)) ?? 12,
                valveType: vType,
                setting: val(d, 4).isEmpty ? "0" : val(d, 4),
                minorLoss: parseNum(val(d, 5)) ?? 0,
                fixedStatus: fixedStatus
            ))
        }

        // 12. Simple Controls & Rule-Based Controls
        let simpleControls = try r.readStringList()
        model.simpleControls = simpleControls.filter { !$0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }

        let ruleLines = try r.readStringList()
        model.rules = parseRuleLines(ruleLines)

        // 13. Map Labels
        if !r.isAtEnd {
            let nLabels = try r.readInteger()
            for _ in 0..<max(0, nLabels) {
                let text = try r.readString()
                let x = sanitizeCoord(try r.readFloat())
                let y = sanitizeCoord(try r.readFloat())
                let anchor = try r.readString().trimmingCharacters(in: .whitespacesAndNewlines)
                _ = try r.readString()  // FontName
                _ = try r.readInteger() // FontSize
                _ = try r.readBoolean() // FontBold
                _ = try r.readBoolean() // FontItalic
                _ = try r.readInteger() // MeterType
                _ = try r.readString()  // MeterId
                model.labels.append(MapLabel(x: x, y: y, text: text, anchorNode: anchor))
            }
        }

        // 14. Map Dimensions
        if !r.isAtEnd {
            let llX = try r.readFloat()
            let llY = try r.readFloat()
            let urX = try r.readFloat()
            let urY = try r.readFloat()
            let unitCode = try r.readInteger()
            if llX.isFinite && llY.isFinite && urX.isFinite && urY.isFinite && urX > llX && urY > llY {
                model.backdrop.dimensions = BoundingBox(minX: llX, minY: llY, maxX: urX, maxY: urY)
            }
            switch unitCode {
            case 0: model.backdrop.units = .feet
            case 1: model.backdrop.units = .meters
            case 2: model.backdrop.units = .degrees
            default: model.backdrop.units = .none
            }
        }

        // 15. Map Backdrop (optional trailing GUI metadata follows and is safely ignored)
        if !r.isAtEnd {
            let file = try r.readString()
            let offX = try r.readFloat()
            let offY = try r.readFloat()
            model.backdrop.file = file
            model.backdrop.offset = Point2D(
                x: offX.isFinite ? offX : 0,
                y: offY.isFinite ? offY : 0
            )
        }

        return model
    }

    // MARK: - Helpers

    private func readVertices(_ r: inout DelphiBinaryReader) throws -> [Point2D] {
        let count = try r.readInteger()
        guard count > 0 else { return [] }
        var out: [Point2D] = []
        out.reserveCapacity(count)
        for _ in 0..<count {
            let x = sanitizeCoord(try r.readFloat())
            let y = sanitizeCoord(try r.readFloat())
            out.append(Point2D(x: x, y: y))
        }
        return out
    }

    private func val(_ arr: [String], _ index: Int) -> String {
        guard index >= 0 && index < arr.count else { return "" }
        return arr[index].trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private func parseNum(_ s: String) -> Double? {
        let trimmed = s.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return nil }
        if let v = Double(trimmed) { return v }
        if trimmed.contains(",") {
            return Double(trimmed.replacingOccurrences(of: ",", with: "."))
        }
        return nil
    }

    private func sanitizeCoord(_ v: Double) -> Double {
        guard v.isFinite, v > -1e9, v < 1e12 else { return 0 }
        return v
    }

    private func parseSourceType(_ s: String) -> SourceQualityType? {
        switch s.uppercased() {
        case "CONCEN": return .concen
        case "MASS": return .mass
        case "SETPOINT": return .setpoint
        case "FLOWPACED": return .flowpaced
        default: return nil
        }
    }

    private func parseDemandCategoryLine(_ raw: String) -> DemandCategory? {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return nil }
        // EPANET2W stores Demands items as "demand\rpattern\rcategory" (or tab/space separated)
        let parts: [String]
        if raw.contains("\r") {
            parts = raw.components(separatedBy: "\r").map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
        } else if raw.contains("\t") {
            parts = raw.components(separatedBy: "\t").map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
        } else {
            parts = trimmed.split(whereSeparator: { $0.isWhitespace }).map(String.init)
        }
        guard let demand = parseNum(parts.first ?? "") else { return nil }
        let pat = parts.count > 1 ? parts[1] : ""
        let cat = parts.count > 2 ? parts.dropFirst(2).joined(separator: " ") : ""
        return DemandCategory(baseDemand: demand, pattern: pat, category: cat)
    }

    private func parseRuleLines(_ lines: [String]) -> [RuleControl] {
        var rules: [RuleControl] = []
        var current: RuleControl? = nil
        for raw in lines {
            let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
            if trimmed.isEmpty { continue }
            if trimmed.uppercased().hasPrefix("RULE ") {
                if let c = current { rules.append(c) }
                let name = trimmed.dropFirst(5).trimmingCharacters(in: .whitespaces)
                current = RuleControl(name: name.isEmpty ? "Rule \(rules.count + 1)" : name, lines: [])
            } else if current != nil {
                current?.lines.append(trimmed)
            } else {
                current = RuleControl(name: "Rule \(rules.count + 1)", lines: [trimmed])
            }
        }
        if let c = current { rules.append(c) }
        return rules
    }

    private func applyOptions(_ d: [String], version: Int, to model: inout NetworkModel) {
        if let u = FlowUnit(rawValue: val(d, 0).uppercased()) {
            model.hydraulics.flowUnits = u
            model.defaults.flowUnits = u
        }
        if let f = HeadlossFormula(rawValue: val(d, 1).uppercased()) {
            model.hydraulics.headlossFormula = f
            model.defaults.headlossFormula = f
        }
        if let v = parseNum(val(d, 2)) { model.hydraulics.specificGravity = v }
        if let v = parseNum(val(d, 3)) { model.hydraulics.relativeViscosity = v }
        if let v = parseNum(val(d, 4)) { model.hydraulics.maxTrials = Int(v) }
        if let v = parseNum(val(d, 5)) { model.hydraulics.accuracy = v }
        let unbal = val(d, 6)
        if !unbal.isEmpty { model.hydraulics.unbalanced = unbal }
        model.hydraulics.defaultPattern = val(d, 7)
        if let v = parseNum(val(d, 8)) { model.hydraulics.demandMultiplier = v }
        if let v = parseNum(val(d, 9)) { model.hydraulics.emitterExponent = v }
        let statusRpt = val(d, 10)
        if !statusRpt.isEmpty { model.report.status = statusRpt }

        // Water quality options
        let qParam = val(d, 11)
        switch qParam.uppercased() {
        case "", "NONE":
            model.quality.analysisType = .none
        case "AGE":
            model.quality.analysisType = .age
        case "TRACE":
            model.quality.analysisType = .trace
        default:
            model.quality.analysisType = .chemical
            model.quality.chemicalName = qParam
        }
        let qUnits = val(d, 12)
        if !qUnits.isEmpty { model.quality.chemicalUnits = qUnits }
        if let v = parseNum(val(d, 13)) { model.quality.relativeDiffusivity = v }
        model.quality.traceNode = val(d, 14)
        if let v = parseNum(val(d, 15)) { model.quality.tolerance = v }

        // Reaction options
        if let v = parseNum(val(d, 17)) { model.reactions.bulkOrder = v }
        if let v = parseNum(val(d, 18)) { model.reactions.wallOrder = v }
        if let v = parseNum(val(d, 19)) { model.reactions.globalBulk = v }
        if let v = parseNum(val(d, 20)) { model.reactions.globalWall = v }
        if let v = parseNum(val(d, 21)) { model.reactions.limitingPotential = v }
        if let v = parseNum(val(d, 22)) { model.reactions.roughnessCorrelation = v }

        // Time options
        if !val(d, 23).isEmpty { model.times.duration = val(d, 23) }
        if !val(d, 24).isEmpty { model.times.hydraulicTimestep = val(d, 24) }
        if !val(d, 25).isEmpty { model.times.qualityTimestep = val(d, 25) }
        if !val(d, 26).isEmpty { model.times.patternTimestep = val(d, 26) }
        if !val(d, 27).isEmpty { model.times.patternStart = val(d, 27) }
        if !val(d, 28).isEmpty { model.times.reportTimestep = val(d, 28) }
        if !val(d, 29).isEmpty { model.times.reportStart = val(d, 29) }
        if !val(d, 30).isEmpty { model.times.startClocktime = val(d, 30) }
        if let stat = ReportStatistic.allCases.first(where: { $0.rawValue.caseInsensitiveCompare(val(d, 31)) == .orderedSame }) {
            model.times.statistic = stat
        }

        // Energy options
        if let v = parseNum(val(d, 32)) { model.energy.globalEfficiency = v }
        if let v = parseNum(val(d, 33)) { model.energy.globalPrice = v }
        model.energy.pricePattern = val(d, 34)
        if let v = parseNum(val(d, 35)) { model.energy.demandCharge = v }

        // Extended convergence & EPANET 2.2 PDA options
        if let v = parseNum(val(d, 36)) { model.hydraulics.checkFreq = Int(v) }
        if let v = parseNum(val(d, 37)) { model.hydraulics.maxCheck = Int(v) }
        if let v = parseNum(val(d, 38)) { model.hydraulics.dampLimit = v }

        if version >= 20200 {
            if let v = parseNum(val(d, 39)) { model.hydraulics.headError = v }
            if let v = parseNum(val(d, 40)) { model.hydraulics.flowChange = v }
            if val(d, 41).uppercased() == "PDA" {
                model.hydraulics.demandModel = .pda
            } else {
                model.hydraulics.demandModel = .dda
            }
            if let v = parseNum(val(d, 42)) { model.hydraulics.minimumPressure = v }
            if let v = parseNum(val(d, 43)) { model.hydraulics.requiredPressure = v }
            if let v = parseNum(val(d, 44)) { model.hydraulics.pressureExponent = v }
        }
    }
}

// MARK: - Borland Delphi TReader Binary Stream Decoder

private struct DelphiBinaryReader {
    let bytes: [UInt8]
    var offset: Int = 0

    init(data: Data) {
        self.bytes = Array(data)
    }

    var isAtEnd: Bool { offset >= bytes.count }

    private mutating func readByte() throws -> UInt8 {
        guard offset < bytes.count else { throw NETParserError.unexpectedEOF }
        let b = bytes[offset]
        offset += 1
        return b
    }

    private func peekByte() throws -> UInt8 {
        guard offset < bytes.count else { throw NETParserError.unexpectedEOF }
        return bytes[offset]
    }

    private mutating func readBytes(_ count: Int) throws -> ArraySlice<UInt8> {
        guard count >= 0, offset + count <= bytes.count else { throw NETParserError.unexpectedEOF }
        let slice = bytes[offset..<(offset + count)]
        offset += count
        return slice
    }

    private mutating func readUInt16LE() throws -> UInt16 {
        let s = try readBytes(2)
        let i = s.startIndex
        return UInt16(s[i]) | (UInt16(s[i + 1]) << 8)
    }

    private mutating func readUInt32LE() throws -> UInt32 {
        let s = try readBytes(4)
        let i = s.startIndex
        return UInt32(s[i])
            | (UInt32(s[i + 1]) << 8)
            | (UInt32(s[i + 2]) << 16)
            | (UInt32(s[i + 3]) << 24)
    }

    private mutating func readUInt64LE() throws -> UInt64 {
        let lo = UInt64(try readUInt32LE())
        let hi = UInt64(try readUInt32LE())
        return lo | (hi << 32)
    }

    private func decodeANSI(_ slice: ArraySlice<UInt8>) -> String {
        let d = Data(slice)
        if let s = String(data: d, encoding: .utf8) { return s }
        if let s = String(data: d, encoding: .windowsCP1252) { return s }
        return String(decoding: slice, as: UTF8.self)
    }

    mutating func readString() throws -> String {
        let tagOffset = offset
        let tag = try readByte()
        switch tag {
        case 6, 7: // vaString, vaIdent (1-byte length + ANSI)
            let len = Int(try readByte())
            return decodeANSI(try readBytes(len))
        case 12: // vaLString (4-byte length + ANSI)
            let len = Int(try readUInt32LE())
            return decodeANSI(try readBytes(len))
        case 18: // vaWString (4-byte UTF-16 code unit count + UTF-16LE)
            let count = Int(try readUInt32LE())
            let raw = try readBytes(count * 2)
            return String(data: Data(raw), encoding: .utf16LittleEndian) ?? ""
        case 20: // vaUTF8String (4-byte byte length + UTF-8)
            let len = Int(try readUInt32LE())
            let raw = try readBytes(len)
            return String(decoding: raw, as: UTF8.self)
        default:
            throw NETParserError.invalidValueType(tag, offset: tagOffset)
        }
    }

    mutating func readInteger() throws -> Int {
        let tagOffset = offset
        let tag = try readByte()
        switch tag {
        case 2: // vaInt8
            return Int(Int8(bitPattern: try readByte()))
        case 3: // vaInt16
            return Int(Int16(bitPattern: try readUInt16LE()))
        case 4: // vaInt32
            return Int(Int32(bitPattern: try readUInt32LE()))
        case 19: // vaInt64
            return Int(Int64(bitPattern: try readUInt64LE()))
        default:
            throw NETParserError.invalidValueType(tag, offset: tagOffset)
        }
    }

    mutating func readBoolean() throws -> Bool {
        let tagOffset = offset
        let tag = try readByte()
        switch tag {
        case 8: return false // vaFalse
        case 9: return true  // vaTrue
        default:
            throw NETParserError.invalidValueType(tag, offset: tagOffset)
        }
    }

    mutating func readFloat() throws -> Double {
        let tagOffset = offset
        let tag = try readByte()
        switch tag {
        case 5: // vaExtended (10-byte x87 80-bit IEEE 754 extended float)
            let mantissa = try readUInt64LE()
            let expSign = try readUInt16LE()
            let sign: Double = (expSign & 0x8000) != 0 ? -1.0 : 1.0
            let exp = Int(expSign & 0x7FFF)
            if exp == 0 && mantissa == 0 {
                return sign < 0 ? -0.0 : 0.0
            }
            if exp == 0x7FFF {
                return (mantissa & 0x7FFF_FFFF_FFFF_FFFF) == 0 ? sign * .infinity : .nan
            }
            return sign * scalbn(Double(mantissa), exp - 16383 - 63)
        case 15: // vaSingle (4-byte IEEE 754 float)
            return Double(Float(bitPattern: try readUInt32LE()))
        case 17: // vaDate (8-byte IEEE 754 double)
            return Double(bitPattern: try readUInt64LE())
        case 2:
            return Double(Int8(bitPattern: try readByte()))
        case 3:
            return Double(Int16(bitPattern: try readUInt16LE()))
        case 4:
            return Double(Int32(bitPattern: try readUInt32LE()))
        case 19:
            return Double(Int64(bitPattern: try readUInt64LE()))
        default:
            throw NETParserError.invalidValueType(tag, offset: tagOffset)
        }
    }

    mutating func readStringList() throws -> [String] {
        let tagOffset = offset
        let tag = try readByte()
        guard tag == 1 else { // vaList
            throw NETParserError.invalidValueType(tag, offset: tagOffset)
        }
        var items: [String] = []
        while try peekByte() != 0 { // vaNull
            items.append(try readString())
        }
        _ = try readByte() // consume vaNull
        return items
    }

    mutating func readStringArray() throws -> [String] {
        let count = try readInteger()
        guard count > 0 else { return [] }
        var items: [String] = []
        items.reserveCapacity(count)
        for _ in 0..<count {
            items.append(try readString())
        }
        return items
    }
}
