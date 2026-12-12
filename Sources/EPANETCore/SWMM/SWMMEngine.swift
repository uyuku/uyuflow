import Foundation
import CSWMM

public enum SWMMNodeParameter: String, CaseIterable, Identifiable, Codable, Sendable {
    case depth = "Depth"
    case head = "Head (HGL)"
    case inflow = "Total Inflow"
    case flooding = "Flooding"

    public var id: String { rawValue }
    public func unit(flowUnits: SWMMFlowUnits) -> String {
        switch self {
        case .depth, .head: return flowUnits.lengthLabel
        case .inflow, .flooding: return flowUnits.flowLabel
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
    public let nodeInflow: [[Double]]
    public let nodeFlooding: [[Double]]

    public let linkFlow: [[Double]]
    public let linkDepth: [[Double]]
    public let linkVelocity: [[Double]]
    public let linkCapacity: [[Double]]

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
        nodeInflow: [[Double]],
        nodeFlooding: [[Double]],
        linkFlow: [[Double]],
        linkDepth: [[Double]],
        linkVelocity: [[Double]],
        linkCapacity: [[Double]],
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
        self.nodeInflow = nodeInflow
        self.nodeFlooding = nodeFlooding
        self.linkFlow = linkFlow
        self.linkDepth = linkDepth
        self.linkVelocity = linkVelocity
        self.linkCapacity = linkCapacity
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

    public func nodeRange(parameter: SWMMNodeParameter, period: Int) -> (min: Double, max: Double) {
        guard period >= 0, period < periodCount else { return (0, 1) }
        let arr: [Double]
        switch parameter {
        case .depth: arr = nodeDepth[period]
        case .head: arr = nodeHead[period]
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
            try SWMMINPCodec().write(model, to: inpURL)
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
            nodeInflow: nodeInflow,
            nodeFlooding: nodeFlooding,
            linkFlow: linkFlow,
            linkDepth: linkDepth,
            linkVelocity: linkVelocity,
            linkCapacity: linkCapacity,
            flowRoutingErrorPct: Double(fErr),
            statusReport: reportText,
            warningsCount: warns,
            errorMessage: nil,
            succeeded: true
        )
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
            nodeInflow: [],
            nodeFlooding: [],
            linkFlow: [],
            linkDepth: [],
            linkVelocity: [],
            linkCapacity: [],
            flowRoutingErrorPct: 0,
            statusReport: report.isEmpty ? message : report,
            warningsCount: 0,
            errorMessage: message,
            succeeded: false
        )
    }
}
