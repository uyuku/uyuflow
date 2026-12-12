import Foundation
import CSWMM

public enum SWMMNodeParameter: String, CaseIterable, Identifiable, Codable, Sendable {
    case depth = "Depth"
    case head = "Head (HGL)"
    case lateralInflow = "Lateral Inflow"
    case inflow = "Total Inflow"
    case flooding = "Flooding"

    public var id: String { rawValue }
    public func unit(flowUnits: SWMMFlowUnits) -> String {
        switch self {
        case .depth, .head: return flowUnits.lengthLabel
        case .lateralInflow, .inflow, .flooding: return flowUnits.flowLabel
        }
    }
}

public enum SWMMLinkParameter: String, CaseIterable, Identifiable, Codable, Sendable {
    case flow = "Flow"
    case depth = "Flow Depth"
    case velocity = "Velocity"
    case capacity = "Fullness (d/D)"

    public var id: String { rawValue }
    public func unit(flowUnits: SWMMFlowUnits) -> String {
        switch self {
        case .flow: return flowUnits.flowLabel
        case .depth: return flowUnits.lengthLabel
        case .velocity: return flowUnits.velocityLabel
        case .capacity: return "ratio"
        }
    }
}

public struct SWMMSimulationResults: Sendable {
    public let flowUnits: SWMMFlowUnits
    public let periodCount: Int
    public let reportStepSeconds: Int
    public let nodeIDs: [String]
    public let linkIDs: [String]
    public let nodeIndex: [String: Int]
    public let linkIndex: [String: Int]

    // [period][element]
    public let nodeDepth: [[Double]]
    public let nodeHead: [[Double]]
    public let nodeLateralInflow: [[Double]]
    public let nodeInflow: [[Double]]
    public let nodeFlooding: [[Double]]

    public let linkFlow: [[Double]]
    public let linkDepth: [[Double]]
    public let linkVelocity: [[Double]]
    public let linkCapacity: [[Double]]

    // Water quality / pollutant concentrations extracted from SWMM 5.2 binary .out
    // [pollutantIndex][period][elementIndex]
    public let pollutantNames: [String]
    public let pollutantUnits: [String]
    public let nodePollutants: [[[Double]]]
    public let linkPollutants: [[[Double]]]

    public let flowRoutingErrorPct: Double
    public let statusReport: String
    public let warningsCount: Int
    public let errorMessage: String?
    public let succeeded: Bool

    public init(
        flowUnits: SWMMFlowUnits = .lps,
        periodCount: Int,
        reportStepSeconds: Int,
        nodeIDs: [String],
        linkIDs: [String],
        nodeIndex: [String: Int]? = nil,
        linkIndex: [String: Int]? = nil,
        nodeDepth: [[Double]],
        nodeHead: [[Double]],
        nodeLateralInflow: [[Double]] = [],
        nodeInflow: [[Double]],
        nodeFlooding: [[Double]],
        linkFlow: [[Double]],
        linkDepth: [[Double]],
        linkVelocity: [[Double]],
        linkCapacity: [[Double]],
        pollutantNames: [String] = [],
        pollutantUnits: [String] = [],
        nodePollutants: [[[Double]]] = [],
        linkPollutants: [[[Double]]] = [],
        flowRoutingErrorPct: Double,
        statusReport: String,
        warningsCount: Int,
        errorMessage: String?,
        succeeded: Bool
    ) {
        self.flowUnits = flowUnits
        self.periodCount = periodCount
        self.reportStepSeconds = reportStepSeconds
        self.nodeIDs = nodeIDs
        self.linkIDs = linkIDs
        self.nodeIndex = nodeIndex ?? Dictionary(uniqueKeysWithValues: nodeIDs.enumerated().map { ($0.element, $0.offset) })
        self.linkIndex = linkIndex ?? Dictionary(uniqueKeysWithValues: linkIDs.enumerated().map { ($0.element, $0.offset) })
        self.nodeDepth = nodeDepth
        self.nodeHead = nodeHead
        self.nodeLateralInflow = nodeLateralInflow
        self.nodeInflow = nodeInflow
        self.nodeFlooding = nodeFlooding
        self.linkFlow = linkFlow
        self.linkDepth = linkDepth
        self.linkVelocity = linkVelocity
        self.linkCapacity = linkCapacity
        self.pollutantNames = pollutantNames
        self.pollutantUnits = pollutantUnits
        self.nodePollutants = nodePollutants
        self.linkPollutants = linkPollutants
        self.flowRoutingErrorPct = flowRoutingErrorPct
        self.statusReport = statusReport
        self.warningsCount = warningsCount
        self.errorMessage = errorMessage
        self.succeeded = succeeded
    }

    public func formattedTime(at period: Int) -> String {
        let secs = period * reportStepSeconds
        let h = secs / 3600
        let m = (secs % 3600) / 60
        return String(format: "%d:%02d", h, m)
    }

    public func nodeValue(id: String, parameter: SWMMNodeParameter, period: Int) -> Double? {
        guard period >= 0, period < periodCount, let idx = nodeIndex[id] else { return nil }
        switch parameter {
        case .depth: return nodeDepth[period][idx]
        case .head: return nodeHead[period][idx]
        case .lateralInflow:
            guard period < nodeLateralInflow.count, idx < nodeLateralInflow[period].count else { return 0.0 }
            return nodeLateralInflow[period][idx]
        case .inflow: return nodeInflow[period][idx]
        case .flooding: return nodeFlooding[period][idx]
        }
    }

    public func linkValue(id: String, parameter: SWMMLinkParameter, period: Int) -> Double? {
        guard period >= 0, period < periodCount, let idx = linkIndex[id] else { return nil }
        switch parameter {
        case .flow: return linkFlow[period][idx]
        case .depth: return linkDepth[period][idx]
        case .velocity: return linkVelocity[period][idx]
        case .capacity: return linkCapacity[period][idx]
        }
    }

    public func nodePollutantValue(id: String, pollutantIndex: Int, period: Int) -> Double? {
        guard pollutantIndex >= 0, pollutantIndex < nodePollutants.count,
              period >= 0, period < nodePollutants[pollutantIndex].count,
              let idx = nodeIndex[id],
              idx < nodePollutants[pollutantIndex][period].count else { return nil }
        return nodePollutants[pollutantIndex][period][idx]
    }

    public func linkPollutantValue(id: String, pollutantIndex: Int, period: Int) -> Double? {
        guard pollutantIndex >= 0, pollutantIndex < linkPollutants.count,
              period >= 0, period < linkPollutants[pollutantIndex].count,
              let idx = linkIndex[id],
              idx < linkPollutants[pollutantIndex][period].count else { return nil }
        return linkPollutants[pollutantIndex][period][idx]
    }

    public func nodeRange(parameter: SWMMNodeParameter, period: Int) -> (min: Double, max: Double) {
        guard period >= 0, period < periodCount else { return (0, 1) }
        let arr: [Double]
        switch parameter {
        case .depth: arr = nodeDepth[period]
        case .head: arr = nodeHead[period]
        case .lateralInflow: arr = period < nodeLateralInflow.count ? nodeLateralInflow[period] : []
        case .inflow: arr = nodeInflow[period]
        case .flooding: arr = nodeFlooding[period]
        }
        guard let lo = arr.min(), let hi = arr.max(), lo.isFinite, hi.isFinite else { return (0, 1) }
        return lo == hi ? (lo, lo + 1) : (lo, hi)
    }

    public func linkRange(parameter: SWMMLinkParameter, period: Int) -> (min: Double, max: Double) {
        guard period >= 0, period < periodCount else { return (0, 1) }
        let arr: [Double]
        switch parameter {
        case .flow: arr = linkFlow[period].map { abs($0) }
        case .depth: arr = linkDepth[period]
        case .velocity: arr = linkVelocity[period]
        case .capacity: arr = linkCapacity[period]
        }
        guard let lo = arr.min(), let hi = arr.max(), lo.isFinite, hi.isFinite else { return (0, 1) }
        return lo == hi ? (lo, lo + 1) : (lo, hi)
    }
}

/// Thread-safe bridge to the statically compiled OWA-SWMM 5.2 C solver.
public final class SWMMEngine: @unchecked Sendable {
    private static let lock = NSLock()

    public init() {}

    public func run(model: SWMMModel) -> SWMMSimulationResults {
        Self.lock.lock()
        defer { Self.lock.unlock() }

        let tmpDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("swmm-mac-\(UUID().uuidString)", isDirectory: true)
        do {
            try FileManager.default.createDirectory(at: tmpDir, withIntermediateDirectories: true)
        } catch {
            return Self.failure(model: model, message: "Temp dir error: \(error.localizedDescription)")
        }
        defer { try? FileManager.default.removeItem(at: tmpDir) }

        let inpURL = tmpDir.appendingPathComponent("network.inp")
        let rptURL = tmpDir.appendingPathComponent("network.rpt")
        let outURL = tmpDir.appendingPathComponent("network.out")

        do {
            try SWMMINPCodec().write(model, to: inpURL, include2DSections: false)
        } catch {
            return Self.failure(model: model, message: "Failed to write SWMM .inp: \(error.localizedDescription)")
        }

        let openErr = swmm_open(inpURL.path, rptURL.path, outURL.path)
        if openErr != 0 {
            var buf = [CChar](repeating: 0, count: 512)
            swmm_getError(&buf, 511)
            swmm_close()
            let rpt = (try? String(contentsOf: rptURL, encoding: .utf8)) ?? ""
            return Self.failure(model: model, message: "SWMM open error (\(openErr)): \(String(cString: buf))", report: rpt)
        }

        let startErr = swmm_start(1)
        if startErr != 0 {
            var buf = [CChar](repeating: 0, count: 512)
            swmm_getError(&buf, 511)
            swmm_close()
            let rpt = (try? String(contentsOf: rptURL, encoding: .utf8)) ?? ""
            return Self.failure(model: model, message: "SWMM start error (\(startErr)): \(String(cString: buf))", report: rpt)
        }

        var elapsed: Double = 0
        var stepErr: Int32 = 0
        repeat {
            stepErr = swmm_step(&elapsed)
        } while elapsed > 0 && stepErr == 0

        swmm_end()

        // Read metadata and saved time-series before closing
        let nNodes = Int(swmm_getCount(Int32(swmm_NODE.rawValue)))
        let nLinks = Int(swmm_getCount(Int32(swmm_LINK.rawValue)))
        let totalPeriods = max(1, Int(swmm_getValue(Int32(swmm_TOTALSTEPS.rawValue), 0)))
        let reportStep = max(60, Int(swmm_getValue(Int32(swmm_REPORTSTEP.rawValue), 0)))

        var nodeIDs: [String] = []
        var nodeIndex: [String: Int] = [:]
        var nameBuf = [CChar](repeating: 0, count: 128)
        for i in 0..<nNodes {
            swmm_getName(Int32(swmm_NODE.rawValue), Int32(i), &nameBuf, 127)
            let id = String(cString: nameBuf)
            nodeIDs.append(id)
            nodeIndex[id] = i
        }

        var linkIDs: [String] = []
        var linkIndex: [String: Int] = [:]
        var linkFullDepth: [Double] = []
        for i in 0..<nLinks {
            swmm_getName(Int32(swmm_LINK.rawValue), Int32(i), &nameBuf, 127)
            let id = String(cString: nameBuf)
            linkIDs.append(id)
            linkIndex[id] = i
            let fd = swmm_getValue(Int32(swmm_LINK_FULLDEPTH.rawValue), Int32(i))
            linkFullDepth.append(max(0.01, fd))
        }

        var nodeDepth = Array(repeating: [Double](repeating: 0, count: nNodes), count: totalPeriods)
        var nodeHead = Array(repeating: [Double](repeating: 0, count: nNodes), count: totalPeriods)
        var nodeLateralInflow = Array(repeating: [Double](repeating: 0, count: nNodes), count: totalPeriods)
        var nodeInflow = Array(repeating: [Double](repeating: 0, count: nNodes), count: totalPeriods)
        var nodeFlooding = Array(repeating: [Double](repeating: 0, count: nNodes), count: totalPeriods)

        var linkFlow = Array(repeating: [Double](repeating: 0, count: nLinks), count: totalPeriods)
        var linkDepth = Array(repeating: [Double](repeating: 0, count: nLinks), count: totalPeriods)
        var linkVelocity = Array(repeating: [Double](repeating: 0, count: nLinks), count: totalPeriods)
        var linkCapacity = Array(repeating: [Double](repeating: 0, count: nLinks), count: totalPeriods)

        for p in 1...totalPeriods {
            let arrIdx = p - 1
            for i in 0..<nNodes {
                nodeDepth[arrIdx][i] = swmm_getSavedValue(Int32(swmm_NODE_DEPTH.rawValue), Int32(i), Int32(p))
                nodeHead[arrIdx][i] = swmm_getSavedValue(Int32(swmm_NODE_HEAD.rawValue), Int32(i), Int32(p))
                nodeLateralInflow[arrIdx][i] = swmm_getSavedValue(Int32(swmm_NODE_LATFLOW.rawValue), Int32(i), Int32(p))
                nodeInflow[arrIdx][i] = swmm_getSavedValue(Int32(swmm_NODE_INFLOW.rawValue), Int32(i), Int32(p))
                nodeFlooding[arrIdx][i] = swmm_getSavedValue(Int32(swmm_NODE_OVERFLOW.rawValue), Int32(i), Int32(p))
            }
            for i in 0..<nLinks {
                linkFlow[arrIdx][i] = swmm_getSavedValue(Int32(swmm_LINK_FLOW.rawValue), Int32(i), Int32(p))
                let d = swmm_getSavedValue(Int32(swmm_LINK_DEPTH.rawValue), Int32(i), Int32(p))
                linkDepth[arrIdx][i] = d
                linkVelocity[arrIdx][i] = swmm_getSavedValue(Int32(swmm_LINK_VELOCITY.rawValue), Int32(i), Int32(p))
                linkCapacity[arrIdx][i] = d / linkFullDepth[i]
            }
        }

        var rErr: Float = 0, fErr: Float = 0, qErr: Float = 0
        swmm_getMassBalErr(&rErr, &fErr, &qErr)
        let warns = Int(swmm_getWarnings())

        swmm_report()
        swmm_close()

        let reportText = (try? String(contentsOf: rptURL, encoding: .utf8)) ?? "SWMM simulation completed."

        if stepErr != 0 {
            return Self.failure(model: model, message: "SWMM step error (\(stepErr))", report: reportText)
        }

        let pollutants = Self.parseBinaryPollutants(
            from: outURL,
            expectedPeriods: totalPeriods,
            nodeIndex: nodeIndex,
            nodeCount: nNodes,
            linkIndex: linkIndex,
            linkCount: nLinks
        )

        return SWMMSimulationResults(
            flowUnits: model.options.flowUnits,
            periodCount: totalPeriods,
            reportStepSeconds: reportStep,
            nodeIDs: nodeIDs,
            linkIDs: linkIDs,
            nodeIndex: nodeIndex,
            linkIndex: linkIndex,
            nodeDepth: nodeDepth,
            nodeHead: nodeHead,
            nodeLateralInflow: nodeLateralInflow,
            nodeInflow: nodeInflow,
            nodeFlooding: nodeFlooding,
            linkFlow: linkFlow,
            linkDepth: linkDepth,
            linkVelocity: linkVelocity,
            linkCapacity: linkCapacity,
            pollutantNames: pollutants.names,
            pollutantUnits: pollutants.units,
            nodePollutants: pollutants.nodeValues,
            linkPollutants: pollutants.linkValues,
            flowRoutingErrorPct: Double(fErr),
            statusReport: reportText,
            warningsCount: warns,
            errorMessage: nil,
            succeeded: true
        )
    }

    private struct BinaryPollutantData {
        let names: [String]
        let units: [String]
        let nodeValues: [[[Double]]]
        let linkValues: [[[Double]]]
    }

    /// Reads pollutant concentrations directly from the SWMM 5.2 binary `.out` file when `nPolluts > 0`.
    private static func parseBinaryPollutants(
        from outURL: URL,
        expectedPeriods: Int,
        nodeIndex: [String: Int],
        nodeCount: Int,
        linkIndex: [String: Int],
        linkCount: Int
    ) -> BinaryPollutantData {
        let empty = BinaryPollutantData(names: [], units: [], nodeValues: [], linkValues: [])
        guard let data = try? Data(contentsOf: outURL), data.count >= 52 else { return empty }

        func readInt32(at offset: Int) -> Int32? {
            guard offset >= 0, offset + 4 <= data.count else { return nil }
            var val: Int32 = 0
            _ = withUnsafeMutableBytes(of: &val) { data.copyBytes(to: $0, from: offset..<(offset + 4)) }
            return Int32(littleEndian: val)
        }

        func readFloat(at offset: Int) -> Float? {
            guard offset >= 0, offset + 4 <= data.count else { return nil }
            var bits: UInt32 = 0
            _ = withUnsafeMutableBytes(of: &bits) { data.copyBytes(to: $0, from: offset..<(offset + 4)) }
            return Float(bitPattern: UInt32(littleEndian: bits))
        }

        func readString(cursor: inout Int) -> String? {
            guard let len32 = readInt32(at: cursor) else { return nil }
            let len = Int(len32)
            cursor += 4
            guard len >= 0, cursor + len <= data.count else { return nil }
            let str = String(data: data[cursor..<(cursor + len)], encoding: .utf8) ?? ""
            cursor += len
            return str
        }

        // Header: magic, version, flowUnits, nSubcatch, nNodes, nLinks, nPolluts
        guard let magic1 = readInt32(at: 0), magic1 == 516114522,
              let nSubcatch32 = readInt32(at: 12),
              let nNodes32 = readInt32(at: 16),
              let nLinks32 = readInt32(at: 20),
              let nPolluts32 = readInt32(at: 24) else { return empty }

        let nSubcatch = Int(nSubcatch32)
        let nNodesOut = Int(nNodes32)
        let nLinksOut = Int(nLinks32)
        let nPolluts = Int(nPolluts32)
        guard nPolluts > 0 else { return empty }

        // Footer (last 24 bytes): idStartPos, inputStartPos, outputStartPos, numPeriods, errCode, magic2
        let footerStart = data.count - 24
        guard let idStartPos32 = readInt32(at: footerStart),
              let outputStartPos32 = readInt32(at: footerStart + 8),
              let numPeriods32 = readInt32(at: footerStart + 12),
              let magic2 = readInt32(at: footerStart + 20),
              magic2 == 516114522, numPeriods32 > 0 else { return empty }

        let idStartPos = Int(idStartPos32)
        let outputStartPos = Int(outputStartPos32)
        let numPeriods = Int(numPeriods32)
        let periodsToRead = min(numPeriods, expectedPeriods)
        guard periodsToRead > 0, outputStartPos < footerStart else { return empty }

        var cursor = idStartPos
        for _ in 0..<nSubcatch {
            guard readString(cursor: &cursor) != nil else { return empty }
        }
        var outNodeToModelIdx: [Int?] = []
        outNodeToModelIdx.reserveCapacity(nNodesOut)
        for _ in 0..<nNodesOut {
            guard let id = readString(cursor: &cursor) else { return empty }
            outNodeToModelIdx.append(nodeIndex[id])
        }
        var outLinkToModelIdx: [Int?] = []
        outLinkToModelIdx.reserveCapacity(nLinksOut)
        for _ in 0..<nLinksOut {
            guard let id = readString(cursor: &cursor) else { return empty }
            outLinkToModelIdx.append(linkIndex[id])
        }
        var names: [String] = []
        names.reserveCapacity(nPolluts)
        for _ in 0..<nPolluts {
            guard let name = readString(cursor: &cursor) else { return empty }
            names.append(name)
        }
        var units: [String] = []
        units.reserveCapacity(nPolluts)
        for _ in 0..<nPolluts {
            guard let code = readInt32(at: cursor) else { return empty }
            cursor += 4
            switch code {
            case 0: units.append("mg/L")
            case 1: units.append("µg/L")
            case 2: units.append("#/L")
            default: units.append("mg/L")
            }
        }

        let numSubcatchVars = 8 + nPolluts
        let numNodeVars = 6 + nPolluts
        let numLinkVars = 5 + nPolluts
        let totalDataBytes = footerStart - outputStartPos
        let bytesPerPeriod = totalDataBytes / numPeriods
        guard bytesPerPeriod > 8 else { return empty }

        var nodeValues = Array(
            repeating: Array(repeating: [Double](repeating: 0.0, count: nodeCount), count: expectedPeriods),
            count: nPolluts
        )
        var linkValues = Array(
            repeating: Array(repeating: [Double](repeating: 0.0, count: linkCount), count: expectedPeriods),
            count: nPolluts
        )

        for p in 0..<periodsToRead {
            let periodStart = outputStartPos + p * bytesPerPeriod
            let nodesStart = periodStart + 8 + (nSubcatch * numSubcatchVars) * 4
            for ni in 0..<nNodesOut {
                if let targetIdx = outNodeToModelIdx[ni] {
                    let base = nodesStart + (ni * numNodeVars + 6) * 4
                    for q in 0..<nPolluts {
                        if let f = readFloat(at: base + q * 4), f.isFinite {
                            nodeValues[q][p][targetIdx] = Double(f)
                        }
                    }
                }
            }
            let linksStart = nodesStart + (nNodesOut * numNodeVars) * 4
            for li in 0..<nLinksOut {
                if let targetIdx = outLinkToModelIdx[li] {
                    let base = linksStart + (li * numLinkVars + 5) * 4
                    for q in 0..<nPolluts {
                        if let f = readFloat(at: base + q * 4), f.isFinite {
                            linkValues[q][p][targetIdx] = Double(f)
                        }
                    }
                }
            }
        }

        return BinaryPollutantData(names: names, units: units, nodeValues: nodeValues, linkValues: linkValues)
    }

    private static func failure(model: SWMMModel, message: String, report: String = "") -> SWMMSimulationResults {
        SWMMSimulationResults(
            flowUnits: model.options.flowUnits,
            periodCount: 0,
            reportStepSeconds: 900,
            nodeIDs: [],
            linkIDs: [],
            nodeIndex: [:],
            linkIndex: [:],
            nodeDepth: [],
            nodeHead: [],
            nodeLateralInflow: [],
            nodeInflow: [],
            nodeFlooding: [],
            linkFlow: [],
            linkDepth: [],
            linkVelocity: [],
            linkCapacity: [],
            pollutantNames: [],
            pollutantUnits: [],
            nodePollutants: [],
            linkPollutants: [],
            flowRoutingErrorPct: 0,
            statusReport: report.isEmpty ? message : report,
            warningsCount: 0,
            errorMessage: message,
            succeeded: false
        )
    }
}
