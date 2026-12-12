import Foundation
import CEPANET

// MARK: - Map / Table / Graph Parameters (Exact EPANET 2.2 Order)

public enum NodeParameter: String, CaseIterable, Identifiable, Codable, Sendable {
    case none = "None"
    case elevation = "Elevation"
    case baseDemand = "Base Demand"
    case initialQuality = "Initial Quality"
    case demand = "Demand"
    case head = "Head"
    case pressure = "Pressure"
    case quality = "Quality"

    public var id: String { rawValue }

    public var isComputed: Bool {
        switch self {
        case .demand, .head, .pressure, .quality: return true
        default: return false
        }
    }

    public func unit(flowUnits: FlowUnit, quality: QualityOptions) -> String {
        switch self {
        case .none: return ""
        case .elevation, .head: return flowUnits.headLabel
        case .baseDemand, .demand: return flowUnits.flowLabel
        case .pressure: return flowUnits.pressureLabel
        case .initialQuality, .quality:
            switch quality.analysisType {
            case .age: return "hours"
            case .trace: return "%"
            case .chemical: return quality.chemicalUnits
            case .none: return ""
            }
        }
    }
}

public enum LinkParameter: String, CaseIterable, Identifiable, Codable, Sendable {
    case none = "None"
    case length = "Length"
    case diameter = "Diameter"
    case roughness = "Roughness"
    case bulkCoeff = "Bulk Coeff."
    case wallCoeff = "Wall Coeff."
    case flow = "Flow"
    case velocity = "Velocity"
    case unitHeadloss = "Unit Headloss"
    case frictionFactor = "Friction Factor"
    case reactionRate = "Reaction Rate"
    case quality = "Quality"

    public var id: String { rawValue }

    public var isComputed: Bool {
        switch self {
        case .flow, .velocity, .unitHeadloss, .frictionFactor, .reactionRate, .quality: return true
        default: return false
        }
    }

    public func unit(flowUnits: FlowUnit, quality: QualityOptions) -> String {
        switch self {
        case .none, .roughness, .frictionFactor: return ""
        case .length: return flowUnits.lengthLabel
        case .diameter: return flowUnits.diameterLabel
        case .bulkCoeff: return "1/day"
        case .wallCoeff: return flowUnits.isSI ? "m/day" : "ft/day"
        case .flow: return flowUnits.flowLabel
        case .velocity: return flowUnits.velocityLabel
        case .unitHeadloss: return flowUnits.unitHeadlossLabel
        case .reactionRate: return "\(quality.chemicalUnits)/day"
        case .quality:
            switch quality.analysisType {
            case .age: return "hours"
            case .trace: return "%"
            case .chemical: return quality.chemicalUnits
            case .none: return ""
            }
        }
    }
}

// MARK: - Pump Energy Summary (Report -> Energy)

public struct PumpEnergySummary: Identifiable, Hashable, Codable, Sendable {
    public var id: String { pumpID }
    public var pumpID: String
    public var percentUtilization: Double
    public var averageEfficiency: Double
    public var kwhPerVolume: Double
    public var averageKW: Double
    public var peakKW: Double
    public var costPerDay: Double

    public init(
        pumpID: String,
        percentUtilization: Double,
        averageEfficiency: Double,
        kwhPerVolume: Double,
        averageKW: Double,
        peakKW: Double,
        costPerDay: Double
    ) {
        self.pumpID = pumpID
        self.percentUtilization = percentUtilization
        self.averageEfficiency = averageEfficiency
        self.kwhPerVolume = kwhPerVolume
        self.averageKW = averageKW
        self.peakKW = peakKW
        self.costPerDay = costPerDay
    }
}

// MARK: - Simulation Results Store

public struct SimulationResults: Sendable {
    public let flowUnits: FlowUnit
    public let qualityOptions: QualityOptions
    public let timestamps: [Int] // seconds
    public let nodeIDs: [String]
    public let linkIDs: [String]
    public let nodeIndex: [String: Int]
    public let linkIndex: [String: Int]

    // [timestepIndex][elementIndex]
    public let nodeDemand: [[Double]]
    public let nodeHead: [[Double]]
    public let nodePressure: [[Double]]
    public let nodeQuality: [[Double]]
    public let nodeDemandDeficit: [[Double]]
    public let nodeFullDemand: [[Double]]

    public let linkFlow: [[Double]]
    public let linkVelocity: [[Double]]
    public let linkUnitHeadloss: [[Double]]
    public let linkFrictionFactor: [[Double]]
    public let linkReactionRate: [[Double]]
    public let linkQuality: [[Double]]
    public let linkStatus: [[Int]]
    public let linkSetting: [[Double]]

    public let energySummaries: [PumpEnergySummary]
    public let totalDemandCharge: Double
    public let statusReport: String
    public let warnings: [String]
    public let errorMessage: String?
    public let succeeded: Bool

    public var periodCount: Int { timestamps.count }

    public func formattedTime(at period: Int) -> String {
        guard period >= 0, period < timestamps.count else { return "0:00" }
        return Self.formatSeconds(timestamps[period])
    }

    public static func formatSeconds(_ secs: Int) -> String {
        let hrs = secs / 3600
        let mins = (secs % 3600) / 60
        return String(format: "%d:%02d", hrs, mins)
    }

    public func nodeValue(id: String, parameter: NodeParameter, period: Int, model: NetworkModel) -> Double? {
        guard period >= 0, period < periodCount else { return nil }
        switch parameter {
        case .none: return nil
        case .elevation:
            if let j = model.junctions.first(where: { $0.id == id }) { return j.elevation }
            if let r = model.reservoirs.first(where: { $0.id == id }) { return r.totalHead }
            if let t = model.tanks.first(where: { $0.id == id }) { return t.elevation }
            return nil
        case .baseDemand:
            return model.junctions.first(where: { $0.id == id })?.baseDemand
        case .initialQuality:
            if let j = model.junctions.first(where: { $0.id == id }) { return j.initialQuality }
            if let r = model.reservoirs.first(where: { $0.id == id }) { return r.initialQuality }
            if let t = model.tanks.first(where: { $0.id == id }) { return t.initialQuality }
            return nil
        case .demand:
            guard let idx = nodeIndex[id] else { return nil }
            return nodeDemand[period][idx]
        case .head:
            guard let idx = nodeIndex[id] else { return nil }
            return nodeHead[period][idx]
        case .pressure:
            guard let idx = nodeIndex[id] else { return nil }
            return nodePressure[period][idx]
        case .quality:
            guard let idx = nodeIndex[id] else { return nil }
            return nodeQuality[period][idx]
        }
    }

    public func linkValue(id: String, parameter: LinkParameter, period: Int, model: NetworkModel) -> Double? {
        guard period >= 0, period < periodCount else { return nil }
        switch parameter {
        case .none: return nil
        case .length:
            return model.pipes.first(where: { $0.id == id })?.length
        case .diameter:
            if let p = model.pipes.first(where: { $0.id == id }) { return p.diameter }
            if let v = model.valves.first(where: { $0.id == id }) { return v.diameter }
            return nil
        case .roughness:
            return model.pipes.first(where: { $0.id == id })?.roughness
        case .bulkCoeff:
            return model.pipes.first(where: { $0.id == id })?.bulkCoeff ?? model.reactions.globalBulk
        case .wallCoeff:
            return model.pipes.first(where: { $0.id == id })?.wallCoeff ?? model.reactions.globalWall
        case .flow:
            guard let idx = linkIndex[id] else { return nil }
            return linkFlow[period][idx]
        case .velocity:
            guard let idx = linkIndex[id] else { return nil }
            return linkVelocity[period][idx]
        case .unitHeadloss:
            guard let idx = linkIndex[id] else { return nil }
            return linkUnitHeadloss[period][idx]
        case .frictionFactor:
            guard let idx = linkIndex[id] else { return nil }
            return linkFrictionFactor[period][idx]
        case .reactionRate:
            guard let idx = linkIndex[id] else { return nil }
            return linkReactionRate[period][idx]
        case .quality:
            guard let idx = linkIndex[id] else { return nil }
            return linkQuality[period][idx]
        }
    }

    public func nodeSeries(id: String, parameter: NodeParameter, model: NetworkModel) -> [(timeHours: Double, value: Double)] {
        (0..<periodCount).compactMap { p in
            guard let v = nodeValue(id: id, parameter: parameter, period: p, model: model) else { return nil }
            return (Double(timestamps[p]) / 3600.0, v)
        }
    }

    public func linkSeries(id: String, parameter: LinkParameter, model: NetworkModel) -> [(timeHours: Double, value: Double)] {
        (0..<periodCount).compactMap { p in
            guard let v = linkValue(id: id, parameter: parameter, period: p, model: model) else { return nil }
            return (Double(timestamps[p]) / 3600.0, v)
        }
    }

    public func nodeRange(parameter: NodeParameter, period: Int?, model: NetworkModel) -> (min: Double, max: Double) {
        var lo = Double.infinity
        var hi = -Double.infinity
        let periods: Range<Int> = period.map { $0..<($0 + 1) } ?? 0..<periodCount
        for p in periods where p < periodCount {
            for id in nodeIDs {
                if let v = nodeValue(id: id, parameter: parameter, period: p, model: model), v.isFinite {
                    if v < lo { lo = v }
                    if v > hi { hi = v }
                }
            }
        }
        if !lo.isFinite || !hi.isFinite { return (0, 100) }
        if lo == hi { return (lo - 1, hi + 1) }
        return (lo, hi)
    }

    public func linkRange(parameter: LinkParameter, period: Int?, model: NetworkModel) -> (min: Double, max: Double) {
        var lo = Double.infinity
        var hi = -Double.infinity
        let periods: Range<Int> = period.map { $0..<($0 + 1) } ?? 0..<periodCount
        for p in periods where p < periodCount {
            for id in linkIDs {
                if let v = linkValue(id: id, parameter: parameter, period: p, model: model), v.isFinite {
                    let av = parameter == .flow ? abs(v) : v
                    if av < lo { lo = av }
                    if av > hi { hi = av }
                }
            }
        }
        if !lo.isFinite || !hi.isFinite { return (0, 10) }
        if lo == hi { return (lo - 1, hi + 1) }
        return (lo, hi)
    }
}

// MARK: - Thread-Safe OWA-EPANET 2.2/2.3 Engine Bridge

public final class EpanetEngine: Sendable {
    public init() {}

    public func run(model: NetworkModel) -> SimulationResults {
        let tmpDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("epanet-mac-\(UUID().uuidString)", isDirectory: true)
        do {
            try FileManager.default.createDirectory(at: tmpDir, withIntermediateDirectories: true)
        } catch {
            return Self.failureResult(model: model, message: "Failed to create temporary simulation directory: \(error.localizedDescription)")
        }
        defer { try? FileManager.default.removeItem(at: tmpDir) }

        let inpURL = tmpDir.appendingPathComponent("network.inp")
        let rptURL = tmpDir.appendingPathComponent("network.rpt")
        let outURL = tmpDir.appendingPathComponent("network.out")

        do {
            try INPWriter().write(model, to: inpURL)
        } catch {
            return Self.failureResult(model: model, message: "Failed to serialize network to .inp: \(error.localizedDescription)")
        }

        return run(inpURL: inpURL, rptURL: rptURL, outURL: outURL, fallbackModel: model)
    }

    public func run(inpURL: URL) -> SimulationResults {
        let parsed = (try? INPParser().parse(url: inpURL)) ?? NetworkModel()
        let tmpDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("epanet-mac-\(UUID().uuidString)", isDirectory: true)
        try? FileManager.default.createDirectory(at: tmpDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tmpDir) }
        return run(
            inpURL: inpURL,
            rptURL: tmpDir.appendingPathComponent("network.rpt"),
            outURL: tmpDir.appendingPathComponent("network.out"),
            fallbackModel: parsed
        )
    }

    private func run(inpURL: URL, rptURL: URL, outURL: URL, fallbackModel: NetworkModel) -> SimulationResults {
        var ph: EN_Project? = nil
        var err = EN_createproject(&ph)
        guard err == 0, let project = ph else {
            return Self.failureResult(model: fallbackModel, message: "EN_createproject failed with code \(err).")
        }
        var isClosed = false
        func closeIfNeeded() {
            if !isClosed {
                EN_close(project)
                isClosed = true
            }
        }
        defer {
            closeIfNeeded()
            EN_deleteproject(project)
        }

        err = EN_open(project, inpURL.path, rptURL.path, outURL.path)
        if err > 100 {
            let msg = epanetErrorText(code: err)
            closeIfNeeded()
            let rpt = Self.readReportFile(at: rptURL)
            return Self.failureResult(model: fallbackModel, message: "EPANET open error (\(err)): \(msg)", statusReport: rpt)
        }

        var warnings: [String] = []
        if err > 0 && err <= 100 {
            warnings.append("Warning \(err): \(epanetErrorText(code: err))")
        }

        // Counts and IDs
        var nNodes: Int32 = 0
        var nLinks: Int32 = 0
        EN_getcount(project, Int32(EN_NODECOUNT.rawValue), &nNodes)
        EN_getcount(project, Int32(EN_LINKCOUNT.rawValue), &nLinks)

        var nodeIDs: [String] = []
        var nodeIndex: [String: Int] = [:]
        nodeIDs.reserveCapacity(Int(nNodes))
        var idBuf = [CChar](repeating: 0, count: Int(EN_MAXID.rawValue) + 4)

        for i in 1...max(1, Int(nNodes)) where nNodes > 0 {
            EN_getnodeid(project, Int32(i), &idBuf)
            let id = String(cString: idBuf)
            nodeIndex[id] = i - 1
            nodeIDs.append(id)
        }

        var linkIDs: [String] = []
        var linkIndex: [String: Int] = [:]
        var linkTypes: [Int32] = []
        var linkLengths: [Double] = []
        linkIDs.reserveCapacity(Int(nLinks))

        for i in 1...max(1, Int(nLinks)) where nLinks > 0 {
            EN_getlinkid(project, Int32(i), &idBuf)
            let id = String(cString: idBuf)
            linkIndex[id] = i - 1
            linkIDs.append(id)
            var lt: Int32 = 0
            EN_getlinktype(project, Int32(i), &lt)
            linkTypes.append(lt)
            var len: Double = 0
            EN_getlinkvalue(project, Int32(i), Int32(EN_LENGTH.rawValue), &len)
            linkLengths.append(len)
        }

        // Flow units & timing parameters
        var flowUnitsCode: Int32 = 1
        EN_getflowunits(project, &flowUnitsCode)
        let flowUnits = mapFlowUnit(flowUnitsCode)

        var reportStep: Int = 3600
        var reportStart: Int = 0
        var duration: Int = 0
        EN_gettimeparam(project, Int32(EN_REPORTSTEP.rawValue), &reportStep)
        EN_gettimeparam(project, Int32(EN_REPORTSTART.rawValue), &reportStart)
        EN_gettimeparam(project, Int32(EN_DURATION.rawValue), &duration)
        if reportStep <= 0 { reportStep = 3600 }

        var qualCode: Int32 = 0
        var traceNodeIdx: Int32 = 0
        EN_getqualtype(project, &qualCode, &traceNodeIdx)
        let runQuality = (qualCode != Int32(EN_NONE.rawValue))

        // Ensure hydraulic status reporting is enabled so Report -> Status is never blank
        var currentStatusReportLevel: Double = 0
        EN_getoption(project, Int32(EN_STATUS_REPORT.rawValue), &currentStatusReportLevel)
        if Int(currentStatusReportLevel.rounded()) == Int(EN_NO_REPORT.rawValue) {
            EN_setstatusreport(project, Int32(EN_NORMAL_REPORT.rawValue))
        }

        // Step-by-step Hydraulic Simulation (saved so Water Quality can follow)
        err = EN_openH(project)
        if err > 100 {
            closeIfNeeded()
            let rpt = Self.readReportFile(at: rptURL)
            return Self.failureResult(model: fallbackModel, message: "Hydraulic open error (\(err)): \(epanetErrorText(code: err))", statusReport: rpt)
        }
        err = EN_initH(project, Int32(EN_SAVE_AND_INIT.rawValue))
        if err > 100 {
            EN_closeH(project)
            closeIfNeeded()
            let rpt = Self.readReportFile(at: rptURL)
            return Self.failureResult(model: fallbackModel, message: "Hydraulic init error (\(err)): \(epanetErrorText(code: err))", statusReport: rpt)
        }

        var timestamps: [Int] = []
        var nodeDemand: [[Double]] = []
        var nodeHead: [[Double]] = []
        var nodePressure: [[Double]] = []
        var nodeQuality: [[Double]] = []
        var nodeDemandDeficit: [[Double]] = []
        var nodeFullDemand: [[Double]] = []

        var linkFlow: [[Double]] = []
        var linkVelocity: [[Double]] = []
        var linkUnitHeadloss: [[Double]] = []
        var linkFrictionFactor: [[Double]] = []
        var linkQuality: [[Double]] = []
        var linkStatus: [[Int]] = []
        var linkSetting: [[Double]] = []

        // Energy accumulation per pump
        struct PumpAccum {
            var activeSeconds: Double = 0
            var totalSeconds: Double = 0
            var weightedEffic: Double = 0
            var totalKWh: Double = 0
            var peakKW: Double = 0
            var totalFlowVol: Double = 0
        }
        var pumpAccums: [Int: PumpAccum] = [:]
        for i in 0..<Int(nLinks) where linkTypes[i] == Int32(EN_PUMP.rawValue) {
            pumpAccums[i] = PumpAccum()
        }

        let isSI = flowUnits.isSI
        let g: Double = isSI ? 9.81 : 32.174

        var t: Int = 0
        var tstep: Int = 1

        repeat {
            let runErr = EN_runH(project, &t)
            if runErr > 100 {
                EN_closeH(project)
                closeIfNeeded()
                let rpt = Self.readReportFile(at: rptURL)
                return Self.failureResult(model: fallbackModel, message: "Hydraulic solver failed at \(SimulationResults.formatSeconds(t)) (error \(runErr)): \(epanetErrorText(code: runErr))", statusReport: rpt)
            } else if runErr > 0 {
                let w = "At \(SimulationResults.formatSeconds(t)): \(epanetErrorText(code: runErr))"
                if !warnings.contains(w) { warnings.append(w) }
            }

            let isReportPoint = (duration == 0 && t == 0) || (t >= reportStart && ((t - reportStart) % reportStep == 0))
            if isReportPoint {
                var nDem = [Double](repeating: 0, count: Int(nNodes))
                var nHd = [Double](repeating: 0, count: Int(nNodes))
                var nPr = [Double](repeating: 0, count: Int(nNodes))
                var nDef = [Double](repeating: 0, count: Int(nNodes))
                var nFull = [Double](repeating: 0, count: Int(nNodes))

                for i in 0..<Int(nNodes) {
                    let idx = Int32(i + 1)
                    EN_getnodevalue(project, idx, Int32(EN_DEMAND.rawValue), &nDem[i])
                    EN_getnodevalue(project, idx, Int32(EN_HEAD.rawValue), &nHd[i])
                    EN_getnodevalue(project, idx, Int32(EN_PRESSURE.rawValue), &nPr[i])
                    EN_getnodevalue(project, idx, Int32(EN_DEMANDDEFICIT.rawValue), &nDef[i])
                    EN_getnodevalue(project, idx, Int32(EN_FULLDEMAND.rawValue), &nFull[i])
                }

                var lFl = [Double](repeating: 0, count: Int(nLinks))
                var lVel = [Double](repeating: 0, count: Int(nLinks))
                var lHl = [Double](repeating: 0, count: Int(nLinks))
                var lFf = [Double](repeating: 0, count: Int(nLinks))
                var lSt = [Int](repeating: 1, count: Int(nLinks))
                var lSet = [Double](repeating: 0, count: Int(nLinks))

                for i in 0..<Int(nLinks) {
                    let idx = Int32(i + 1)
                    EN_getlinkvalue(project, idx, Int32(EN_FLOW.rawValue), &lFl[i])
                    EN_getlinkvalue(project, idx, Int32(EN_VELOCITY.rawValue), &lVel[i])
                    var rawHL: Double = 0
                    EN_getlinkvalue(project, idx, Int32(EN_HEADLOSS.rawValue), &rawHL)
                    var diam: Double = 0
                    EN_getlinkvalue(project, idx, Int32(EN_DIAMETER.rawValue), &diam)
                    var stVal: Double = 1
                    EN_getlinkvalue(project, idx, Int32(EN_STATUS.rawValue), &stVal)
                    EN_getlinkvalue(project, idx, Int32(EN_SETTING.rawValue), &lSet[i])

                    // Unit headloss in m/km (SI) or ft/kft (US) for pipes; total headloss for pumps/valves
                    let len = linkLengths[i]
                    if (linkTypes[i] == Int32(EN_PIPE.rawValue) || linkTypes[i] == Int32(EN_CVPIPE.rawValue)) && len > 0 {
                        lHl[i] = abs(rawHL) * 1000.0 / len
                        // Darcy-Weisbach equivalent friction factor f = 2*g*D*hl / (L * v^2)
                        let dMetersOrFeet = isSI ? (diam / 1000.0) : (diam / 12.0)
                        let v2 = lVel[i] * lVel[i]
                        if v2 > 1e-12 && dMetersOrFeet > 0 {
                            lFf[i] = (2.0 * g * dMetersOrFeet * abs(rawHL)) / (len * v2)
                        }
                    } else {
                        lHl[i] = rawHL
                    }
                    lSt[i] = Int(stVal.rounded())
                }

                // If same timestamp occurred twice due to an event, overwrite with latest converged state
                if let lastT = timestamps.last, lastT == t {
                    let p = timestamps.count - 1
                    nodeDemand[p] = nDem
                    nodeHead[p] = nHd
                    nodePressure[p] = nPr
                    nodeDemandDeficit[p] = nDef
                    nodeFullDemand[p] = nFull
                    linkFlow[p] = lFl
                    linkVelocity[p] = lVel
                    linkUnitHeadloss[p] = lHl
                    linkFrictionFactor[p] = lFf
                    linkStatus[p] = lSt
                    linkSetting[p] = lSet
                } else {
                    timestamps.append(t)
                    nodeDemand.append(nDem)
                    nodeHead.append(nHd)
                    nodePressure.append(nPr)
                    nodeDemandDeficit.append(nDef)
                    nodeFullDemand.append(nFull)
                    linkFlow.append(lFl)
                    linkVelocity.append(lVel)
                    linkUnitHeadloss.append(lHl)
                    linkFrictionFactor.append(lFf)
                    linkStatus.append(lSt)
                    linkSetting.append(lSet)
                }
            }

            EN_nextH(project, &tstep)

            // Accumulate pump energy across the step dt = tstep
            if tstep > 0 && !pumpAccums.isEmpty {
                let dtHours = Double(tstep) / 3600.0
                for i in pumpAccums.keys {
                    let idx = Int32(i + 1)
                    var kw: Double = 0
                    var eff: Double = 0
                    var st: Double = 0
                    var fl: Double = 0
                    EN_getlinkvalue(project, idx, Int32(EN_ENERGY.rawValue), &kw)
                    EN_getlinkvalue(project, idx, Int32(EN_PUMP_EFFIC.rawValue), &eff)
                    EN_getlinkvalue(project, idx, Int32(EN_STATUS.rawValue), &st)
                    EN_getlinkvalue(project, idx, Int32(EN_FLOW.rawValue), &fl)

                    var acc = pumpAccums[i]!
                    acc.totalSeconds += Double(tstep)
                    if st > 0.5 && kw > 0 {
                        acc.activeSeconds += Double(tstep)
                        acc.weightedEffic += eff * Double(tstep)
                        acc.totalKWh += kw * dtHours
                        if kw > acc.peakKW { acc.peakKW = kw }
                        acc.totalFlowVol += abs(fl) * dtHours
                    }
                    pumpAccums[i] = acc
                }
            }
        } while tstep > 0

        EN_closeH(project)

        // Initialize quality matrices
        nodeQuality = Array(repeating: [Double](repeating: 0, count: Int(nNodes)), count: timestamps.count)
        linkQuality = Array(repeating: [Double](repeating: 0, count: Int(nLinks)), count: timestamps.count)

        // Step-by-step Water Quality Simulation (or saveH so EN_report works cleanly)
        if runQuality {
            let qOpenErr = EN_openQ(project)
            if qOpenErr <= 100 {
                let qInitErr = EN_initQ(project, Int32(EN_SAVE.rawValue))
                if qInitErr <= 100 {
                    var timeToPeriod: [Int: Int] = [:]
                    for (p, ts) in timestamps.enumerated() { timeToPeriod[ts] = p }
                    var qt: Int = 0
                    var qtstep: Int = 1
                    repeat {
                        let qRunErr = EN_runQ(project, &qt)
                        if qRunErr > 100 {
                            warnings.append("Water quality solver error (\(qRunErr)): \(epanetErrorText(code: qRunErr))")
                            break
                        }
                        if let p = timeToPeriod[qt] {
                            for i in 0..<Int(nNodes) {
                                EN_getnodevalue(project, Int32(i + 1), Int32(EN_QUALITY.rawValue), &nodeQuality[p][i])
                            }
                            for i in 0..<Int(nLinks) {
                                EN_getlinkvalue(project, Int32(i + 1), Int32(EN_LINKQUAL.rawValue), &linkQuality[p][i])
                            }
                        }
                        EN_nextQ(project, &qtstep)
                    } while qtstep > 0
                }
                EN_closeQ(project)
            }
        } else {
            EN_saveH(project)
        }

        // Write official EPANET text report
        EN_report(project)

        // Compute pump energy summaries
        var globalPrice: Double = 0
        var demandCharge: Double = 0
        EN_getoption(project, Int32(EN_GLOBALPRICE.rawValue), &globalPrice)
        EN_getoption(project, Int32(EN_DEMANDCHARGE.rawValue), &demandCharge)

        var energySummaries: [PumpEnergySummary] = []
        var totalPeakKW = 0.0
        for i in pumpAccums.keys.sorted() {
            let acc = pumpAccums[i]!
            let util = acc.totalSeconds > 0 ? (acc.activeSeconds / acc.totalSeconds * 100.0) : 0
            let avgEff = acc.activeSeconds > 0 ? (acc.weightedEffic / acc.activeSeconds) : 0
            let activeHours = acc.activeSeconds / 3600.0
            let avgKW = activeHours > 0 ? (acc.totalKWh / activeHours) : 0
            let totalDays = max(acc.totalSeconds / 86400.0, 1.0 / 24.0)
            let costDay = (acc.totalKWh * globalPrice) / totalDays
            // Convert flow volume to m³ (SI) or Mgal (US)
            let volUnit = convertVolumeForEnergy(flowTimesHours: acc.totalFlowVol, units: flowUnits)
            let kwhPerVol = volUnit > 1e-9 ? (acc.totalKWh / volUnit) : 0
            totalPeakKW += acc.peakKW
            energySummaries.append(PumpEnergySummary(
                pumpID: linkIDs[i],
                percentUtilization: util,
                averageEfficiency: avgEff,
                kwhPerVolume: kwhPerVol,
                averageKW: avgKW,
                peakKW: acc.peakKW,
                costPerDay: costDay
            ))
        }

        // Flush report and binary output by closing first
        closeIfNeeded()
        let binaryExtras = Self.readBinaryLinkExtras(
            at: outURL,
            expectedPeriods: timestamps.count,
            nNodes: Int(nNodes),
            nLinks: Int(nLinks)
        )
        let finalFrictionFactor = binaryExtras?.frictionFactor ?? linkFrictionFactor
        let linkReactionRate = binaryExtras?.reactionRate ?? Array(
            repeating: [Double](repeating: 0, count: Int(nLinks)),
            count: timestamps.count
        )
        let rawReport = Self.readReportFile(at: rptURL)
        let statusReport: String
        if rawReport.isEmpty {
            statusReport = """
            EPANET 2.3 Hydraulic Simulation Completed
            Nodes: \(nodeIDs.count)   Links: \(linkIDs.count)   Periods: \(timestamps.count)   Units: \(flowUnits.rawValue)
            """ + (warnings.isEmpty ? "" : "\n\nWarnings:\n" + warnings.joined(separator: "\n"))
        } else {
            statusReport = rawReport
        }

        return SimulationResults(
            flowUnits: flowUnits,
            qualityOptions: fallbackModel.quality,
            timestamps: timestamps,
            nodeIDs: nodeIDs,
            linkIDs: linkIDs,
            nodeIndex: nodeIndex,
            linkIndex: linkIndex,
            nodeDemand: nodeDemand,
            nodeHead: nodeHead,
            nodePressure: nodePressure,
            nodeQuality: nodeQuality,
            nodeDemandDeficit: nodeDemandDeficit,
            nodeFullDemand: nodeFullDemand,
            linkFlow: linkFlow,
            linkVelocity: linkVelocity,
            linkUnitHeadloss: linkUnitHeadloss,
            linkFrictionFactor: finalFrictionFactor,
            linkReactionRate: linkReactionRate,
            linkQuality: linkQuality,
            linkStatus: linkStatus,
            linkSetting: linkSetting,
            energySummaries: energySummaries,
            totalDemandCharge: totalPeakKW * demandCharge,
            statusReport: statusReport,
            warnings: warnings,
            errorMessage: nil,
            succeeded: true
        )
    }

    private func epanetErrorText(code: Int32) -> String {
        var buf = [CChar](repeating: 0, count: Int(EN_MAXMSG.rawValue) + 4)
        EN_geterror(code, &buf, Int32(EN_MAXMSG.rawValue))
        return String(cString: buf)
    }

    private func mapFlowUnit(_ code: Int32) -> FlowUnit {
        switch code {
        case Int32(EN_CFS.rawValue): return .cfs
        case Int32(EN_GPM.rawValue): return .gpm
        case Int32(EN_MGD.rawValue): return .mgd
        case Int32(EN_IMGD.rawValue): return .imgd
        case Int32(EN_AFD.rawValue): return .afd
        case Int32(EN_LPS.rawValue): return .lps
        case Int32(EN_LPM.rawValue): return .lpm
        case Int32(EN_MLD.rawValue): return .mld
        case Int32(EN_CMH.rawValue): return .cmh
        case Int32(EN_CMD.rawValue): return .cmd
        case Int32(EN_CMS.rawValue): return .cms
        default: return .gpm
        }
    }

    private func convertVolumeForEnergy(flowTimesHours: Double, units: FlowUnit) -> Double {
        // Returns m³ (for SI) or Mgal (for US)
        switch units {
        case .lps: return flowTimesHours * 3.6 // L/s * 3600s / 1000
        case .lpm: return flowTimesHours * 0.06
        case .mld: return flowTimesHours * (1000.0 / 24.0)
        case .cmh: return flowTimesHours
        case .cmd: return flowTimesHours / 24.0
        case .cms: return flowTimesHours * 3600.0
        case .gpm: return flowTimesHours * 60.0 / 1_000_000.0
        case .cfs: return flowTimesHours * 3600.0 * 7.48052 / 1_000_000.0
        case .mgd: return flowTimesHours / 24.0
        case .imgd: return flowTimesHours * 1.20095 / 24.0
        case .afd: return flowTimesHours * 0.325851 / 24.0
        }
    }

    private static func readReportFile(at url: URL) -> String {
        guard let data = try? Data(contentsOf: url), !data.isEmpty else { return "" }
        let decoded = String(data: data, encoding: .utf8)
            ?? String(data: data, encoding: .isoLatin1)
            ?? String(decoding: data, as: UTF8.self)
        return decoded
            .replacingOccurrences(of: "\r\n", with: "\n")
            .replacingOccurrences(of: "\u{0C}", with: "\n")
            .trimmingCharacters(in: .whitespacesAndNewlines)
    }

    /// Reads exact EPANET 2.3 link reaction rate and Darcy-Weisbach friction factor
    /// directly from the binary `.out` file (matching Windows EPANET 2.2/2.3 bit-for-bit).
    private static func readBinaryLinkExtras(
        at url: URL,
        expectedPeriods: Int,
        nNodes: Int,
        nLinks: Int
    ) -> (reactionRate: [[Double]], frictionFactor: [[Double]])? {
        guard expectedPeriods > 0, nLinks > 0,
              let data = try? Data(contentsOf: url),
              data.count >= 28 else { return nil }

        return data.withUnsafeBytes { raw in
            func readInt32(at offset: Int) -> Int32 {
                Int32(littleEndian: raw.loadUnaligned(fromByteOffset: offset, as: Int32.self))
            }
            func readFloat32(at offset: Int) -> Double {
                let bits = UInt32(littleEndian: raw.loadUnaligned(fromByteOffset: offset, as: UInt32.self))
                let f = Float32(bitPattern: bits)
                return f.isFinite ? Double(f) : 0.0
            }

            let magic = readInt32(at: data.count - 4)
            guard magic == 516114521 else { return nil }
            let nPeriods = Int(readInt32(at: data.count - 12))
            guard nPeriods == expectedPeriods else { return nil }

            let periodBytes = (4 * nNodes + 8 * nLinks) * 4
            let resultsStart = data.count - 28 - nPeriods * periodBytes
            guard resultsStart >= 0 else { return nil }

            var reactRates: [[Double]] = []
            var fricFactors: [[Double]] = []
            reactRates.reserveCapacity(nPeriods)
            fricFactors.reserveCapacity(nPeriods)

            for p in 0..<nPeriods {
                let linksBase = resultsStart + p * periodBytes + (4 * nNodes * 4)
                let reactBase = linksBase + 6 * nLinks * 4
                let fricBase = linksBase + 7 * nLinks * 4
                var rr = [Double](repeating: 0, count: nLinks)
                var ff = [Double](repeating: 0, count: nLinks)
                for i in 0..<nLinks {
                    rr[i] = readFloat32(at: reactBase + i * 4)
                    ff[i] = readFloat32(at: fricBase + i * 4)
                }
                reactRates.append(rr)
                fricFactors.append(ff)
            }
            return (reactRates, fricFactors)
        }
    }

    private static func failureResult(model: NetworkModel, message: String, statusReport: String = "") -> SimulationResults {
        SimulationResults(
            flowUnits: model.hydraulics.flowUnits,
            qualityOptions: model.quality,
            timestamps: [],
            nodeIDs: [],
            linkIDs: [],
            nodeIndex: [:],
            linkIndex: [:],
            nodeDemand: [],
            nodeHead: [],
            nodePressure: [],
            nodeQuality: [],
            nodeDemandDeficit: [],
            nodeFullDemand: [],
            linkFlow: [],
            linkVelocity: [],
            linkUnitHeadloss: [],
            linkFrictionFactor: [],
            linkReactionRate: [],
            linkQuality: [],
            linkStatus: [],
            linkSetting: [],
            energySummaries: [],
            totalDemandCharge: 0,
            statusReport: statusReport.isEmpty ? message : statusReport,
            warnings: [],
            errorMessage: message,
            succeeded: false
        )
    }
}
