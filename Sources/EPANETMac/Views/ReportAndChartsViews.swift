import SwiftUI
import Charts
import AppKit
import EPANETCore

// MARK: - Report -> Status

struct StatusReportSheet: View {
    @ObservedObject var state: AppState
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Text("Status Report")
                    .font(.headline)
                Spacer()
                Button("Copy") {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(reportText, forType: .string)
                }
                Button("Close") { dismiss() }
                    .keyboardShortcut(.cancelAction)
            }
            .padding()
            Divider()
            ScrollView {
                Text(reportText)
                    .font(.system(size: 11.5, design: .monospaced))
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding()
            }
            .background(Color(nsColor: .textBackgroundColor))
        }
        .frame(width: 720, height: 520)
    }

    private var reportText: String {
        if state.engineMode == .swmm {
            return state.swmmResults?.statusReport ?? "No SWMM simulation has been run yet.\nChoose Project → Run Analysis (⌘R) to generate a SWMM Status Report."
        }
        return state.results?.statusReport ?? "No simulation has been run yet.\nChoose Project → Run Analysis (⌘R) to generate a Status Report."
    }
}

// MARK: - Report -> Energy

struct EnergyReportSheet: View {
    @ObservedObject var state: AppState
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        let isSI = state.model.hydraulics.flowUnits.isSI
        let volHeader = isSI ? "Kw-hr / m³" : "Kw-hr / Mgal"
        VStack(spacing: 0) {
            HStack {
                Text("Energy Report")
                    .font(.headline)
                Spacer()
                Button("Close") { dismiss() }
                    .keyboardShortcut(.cancelAction)
            }
            .padding()
            Divider()

            if let res = state.results, res.succeeded {
                if res.energySummaries.isEmpty {
                    ContentUnavailableView("No Pumps in Network", systemImage: "fan.slash", description: Text("This network does not contain any pump links."))
                } else {
                    Table(res.energySummaries) {
                        TableColumn("Pump") { item in
                            Text(item.pumpID).font(.system(.body, design: .monospaced))
                        }
                        TableColumn("Percent Utilization") { item in
                            Text(String(format: "%.2f%%", item.percentUtilization)).monospacedDigit()
                        }
                        TableColumn("Average Efficiency") { item in
                            Text(String(format: "%.2f%%", item.averageEfficiency)).monospacedDigit()
                        }
                        TableColumn(volHeader) { item in
                            Text(String(format: "%.2f", item.kwhPerVolume)).monospacedDigit()
                        }
                        TableColumn("Average kW") { item in
                            Text(String(format: "%.2f", item.averageKW)).monospacedDigit()
                        }
                        TableColumn("Peak kW") { item in
                            Text(String(format: "%.2f", item.peakKW)).monospacedDigit()
                        }
                        TableColumn("Cost / day") { item in
                            Text(String(format: "%.2f", item.costPerDay)).monospacedDigit()
                        }
                    }

                    Divider()
                    HStack {
                        let totalCost = res.energySummaries.reduce(0) { $0 + $1.costPerDay }
                        Text(String(format: "Total Pump Cost / day: %.2f   •   Demand Charge: %.2f", totalCost, res.totalDemandCharge))
                            .font(.system(size: 12, weight: .semibold, design: .monospaced))
                        Spacer()
                    }
                    .padding(12)
                }
            } else {
                ContentUnavailableView("Run Analysis First", systemImage: "bolt.slash", description: Text("Press ⌘R to run hydraulic simulation before viewing Energy Report."))
            }
        }
        .frame(width: 780, height: 420)
    }
}

// MARK: - Report -> Graph (Classic EPANET Graph Selection + Shortest-Path HGL Profile + Native Swift Charts)

enum GraphTypeChoice: String, CaseIterable, Identifiable {
    case timeSeries = "Time Series"
    case hglProfile = "HGL Path Profile"
    case profilePlot = "Custom Profile"
    case systemFlow = "System Flow"

    var id: String { rawValue }
}

private struct ChartPoint: Identifiable {
    let id = UUID()
    let series: String
    let x: Double
    let xLabel: String
    let y: Double
}

struct GraphDialogSheet: View {
    @ObservedObject var state: AppState
    @Environment(\.dismiss) private var dismiss

    @State private var graphType: GraphTypeChoice = .timeSeries
    @State private var objectIsNodes: Bool = true
    @State private var nodeParam: NodeParameter = .pressure
    @State private var linkParam: LinkParameter = .flow
    @State private var swmmNodeParam: SWMMNodeParameter = .depth
    @State private var swmmLinkParam: SWMMLinkParameter = .flow
    @State private var selectedIDs: [String] = []
    @State private var pickerCandidate: String = ""
    @State private var hglStartNode: String = ""
    @State private var hglEndNode: String = ""

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Text("Graph — \(graphType.rawValue)")
                    .font(.headline)
                Spacer()
                Button("Close") { dismiss() }
                    .keyboardShortcut(.cancelAction)
            }
            .padding()
            Divider()

            HStack(spacing: 0) {
                // Left: Graph Selection Controls
                VStack(alignment: .leading, spacing: 10) {
                    Text("Graph Type").font(.caption).foregroundStyle(.secondary)
                    Picker("", selection: $graphType) {
                        ForEach(availableGraphTypes) { t in Text(t.rawValue).tag(t) }
                    }
                    .pickerStyle(.radioGroup)
                    .labelsHidden()
                    .onChange(of: graphType) { _, newType in
                        if newType == .profilePlot && !objectIsNodes {
                            objectIsNodes = true
                            resetSelectionForObjectType()
                        }
                    }

                    if graphType == .hglProfile {
                        Divider()
                        Text("Shortest-Path HGL Profile").font(.caption).foregroundStyle(.secondary)
                        let allNodes = state.engineMode == .swmm ? state.swmmModel.allNodeIDs : state.model.allNodeIDs
                        Text("Start Node").font(.caption2).foregroundStyle(.secondary)
                        Picker("", selection: $hglStartNode) {
                            ForEach(allNodes, id: \.self) { id in Text(id).tag(id) }
                        }
                        .labelsHidden()

                        Text("End Node").font(.caption2).foregroundStyle(.secondary)
                        Picker("", selection: $hglEndNode) {
                            ForEach(allNodes, id: \.self) { id in Text(id).tag(id) }
                        }
                        .labelsHidden()

                        Button("Swap Start / End") {
                            swap(&hglStartNode, &hglEndNode)
                        }
                        .controlSize(.small)

                        Text("Automatically computes the shortest path via Dijkstra and plots Ground/Invert Elevation vs. Hydraulic Grade Line (HGL).")
                            .font(.caption2)
                            .foregroundStyle(.secondary)
                            .padding(.top, 4)
                    } else if graphType != .systemFlow {
                        Divider()
                        Text("Object Type").font(.caption).foregroundStyle(.secondary)
                        Picker("", selection: $objectIsNodes) {
                            Text("Nodes").tag(true)
                            Text("Links").tag(false)
                        }
                        .pickerStyle(.segmented)
                        .disabled(graphType == .profilePlot)
                        .onChange(of: objectIsNodes) { _, _ in resetSelectionForObjectType() }

                        Text("Parameter").font(.caption).foregroundStyle(.secondary)
                        if state.engineMode == .swmm {
                            if objectIsNodes {
                                Picker("", selection: $swmmNodeParam) {
                                    ForEach(SWMMNodeParameter.allCases) { p in Text(p.rawValue).tag(p) }
                                }.labelsHidden()
                            } else {
                                Picker("", selection: $swmmLinkParam) {
                                    ForEach(SWMMLinkParameter.allCases) { p in Text(p.rawValue).tag(p) }
                                }.labelsHidden()
                            }
                        } else {
                            if objectIsNodes {
                                Picker("", selection: $nodeParam) {
                                    ForEach(NodeParameter.allCases.filter { $0 != .none }) { p in Text(p.rawValue).tag(p) }
                                }.labelsHidden()
                            } else {
                                Picker("", selection: $linkParam) {
                                    ForEach(LinkParameter.allCases.filter { $0 != .none }) { p in Text(p.rawValue).tag(p) }
                                }.labelsHidden()
                            }
                        }

                        Divider()
                        Text(graphType == .profilePlot ? "Nodes Along Profile" : "Items to Graph")
                            .font(.caption).foregroundStyle(.secondary)

                        HStack {
                            Picker("", selection: $pickerCandidate) {
                                ForEach(availableIDs, id: \.self) { id in Text(id).tag(id) }
                            }
                            .labelsHidden()
                            Button("Add") {
                                if !pickerCandidate.isEmpty && !selectedIDs.contains(pickerCandidate) {
                                    selectedIDs.append(pickerCandidate)
                                }
                            }
                            .controlSize(.small)
                        }

                        List {
                            ForEach(selectedIDs, id: \.self) { id in
                                HStack {
                                    Text(id).font(.system(size: 12, design: .monospaced))
                                    Spacer()
                                    Button {
                                        selectedIDs.removeAll { $0 == id }
                                    } label: {
                                        Image(systemName: "xmark.circle.fill").foregroundStyle(.secondary)
                                    }
                                    .buttonStyle(.plain)
                                }
                            }
                        }
                        .listStyle(.bordered)
                        .frame(minHeight: 130)
                    }
                    Spacer()
                }
                .padding(12)
                .frame(width: 245)
                .background(Color(nsColor: .controlBackgroundColor))

                Divider()

                // Right: Native Swift Charts Viewport
                VStack(alignment: .leading, spacing: 8) {
                    if graphType == .hglProfile {
                        hglProfileChartView().padding(16)
                    } else if state.engineMode == .swmm {
                        if let sres = state.swmmResults, sres.succeeded {
                            swmmChartView(results: sres).padding(16)
                        } else {
                            ContentUnavailableView("No SWMM Results", systemImage: "chart.xyaxis.line", description: Text("Run SWMM analysis (⌘R) to populate interactive graphs."))
                        }
                    } else if let res = state.results, res.succeeded {
                        chartView(results: res)
                            .padding(16)
                    } else {
                        ContentUnavailableView("No Simulation Results", systemImage: "chart.xyaxis.line", description: Text("Run analysis (⌘R) to populate interactive graphs."))
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .frame(width: 920, height: 570)
        .onAppear {
            swmmNodeParam = state.swmmNodeParam
            swmmLinkParam = state.swmmLinkParam

            if state.engineMode == .swmm {
                if graphType == .systemFlow { graphType = .timeSeries }
                let allNodes = state.swmmModel.allNodeIDs
                hglStartNode = state.swmmModel.junctions.first?.id ?? allNodes.first ?? ""
                hglEndNode = state.swmmModel.outfalls.first?.id ?? allNodes.last ?? ""
                if let sel = state.swmmSelection {
                    objectIsNodes = sel.kind.isNode
                    selectedIDs = [sel.id]
                    if sel.kind.isNode { hglStartNode = sel.id }
                } else {
                    objectIsNodes = true
                    selectedIDs = Array(allNodes.prefix(3))
                }
                pickerCandidate = availableIDs.first ?? ""
                return
            }

            let allNodes = state.model.allNodeIDs
            hglStartNode = state.model.reservoirs.first?.id ?? state.model.tanks.first?.id ?? allNodes.first ?? ""
            hglEndNode = state.model.junctions.last?.id ?? allNodes.last ?? ""
            if let sel = state.selectedElement {
                if sel.kind.isNode {
                    objectIsNodes = true
                    selectedIDs = [sel.id]
                    if sel.id != hglStartNode { hglEndNode = sel.id }
                } else if sel.kind.isLink {
                    objectIsNodes = false
                    selectedIDs = [sel.id]
                }
            }
            if selectedIDs.isEmpty {
                selectedIDs = Array(state.model.junctions.prefix(3).map(\.id))
            }
            pickerCandidate = availableIDs.first ?? ""
        }
    }

    private var availableGraphTypes: [GraphTypeChoice] {
        if state.engineMode == .swmm {
            return [.timeSeries, .hglProfile, .profilePlot]
        }
        return GraphTypeChoice.allCases
    }

    @ViewBuilder
    private func hglProfileChartView() -> some View {
        let tracer = NetworkTracer()
        let path: HGLProfilePath? = (state.engineMode == .swmm)
            ? tracer.shortestPathProfile(
                swmmModel: state.swmmModel,
                results: state.swmmResults,
                period: state.currentPeriod,
                from: hglStartNode,
                to: hglEndNode
            )
            : tracer.shortestPathProfile(
                model: state.model,
                results: state.results,
                period: state.currentPeriod,
                from: hglStartNode,
                to: hglEndNode
            )

        if let path, !path.points.isEmpty {
            let lenUnit = state.engineMode == .swmm
                ? state.swmmModel.options.flowUnits.lengthLabel
                : state.model.hydraulics.flowUnits.lengthLabel
            let elevUnit = state.engineMode == .swmm
                ? state.swmmModel.options.flowUnits.lengthLabel
                : state.model.hydraulics.flowUnits.headLabel

            let seriesPts: [ChartPoint] = {
                var arr: [ChartPoint] = []
                let elevName = state.engineMode == .swmm ? "Invert Elevation" : "Ground Elevation"
                for pt in path.points {
                    arr.append(ChartPoint(series: elevName, x: pt.distance, xLabel: pt.nodeID, y: pt.elevation))
                    if let rim = pt.crownElevation {
                        arr.append(ChartPoint(series: "Ground / Rim", x: pt.distance, xLabel: pt.nodeID, y: rim))
                    }
                    if let hgl = pt.hgl {
                        arr.append(ChartPoint(series: "Hydraulic Grade Line (HGL)", x: pt.distance, xLabel: pt.nodeID, y: hgl))
                    }
                }
                return arr
            }()

            VStack(alignment: .leading, spacing: 6) {
                HStack {
                    Text("HGL & Elevation Profile: \(hglStartNode) → \(hglEndNode)")
                        .font(.headline)
                    Spacer()
                    Text(String(format: "%d nodes • %.1f %@", path.nodeIDs.count, path.totalLength, lenUnit))
                        .font(.system(size: 11.5, design: .monospaced))
                        .foregroundStyle(.secondary)
                }

                Text("Path: \(path.nodeIDs.joined(separator: " → "))")
                    .font(.system(size: 11, design: .monospaced))
                    .foregroundStyle(.secondary)
                    .lineLimit(2)

                Chart(seriesPts) { pt in
                    LineMark(
                        x: .value("Distance (\(lenUnit))", pt.x),
                        y: .value("Elevation / Head (\(elevUnit))", pt.y)
                    )
                    .foregroundStyle(by: .value("Series", pt.series))
                    .lineStyle(StrokeStyle(lineWidth: pt.series.contains("HGL") ? 2.6 : 1.8))

                    PointMark(
                        x: .value("Distance (\(lenUnit))", pt.x),
                        y: .value("Elevation / Head (\(elevUnit))", pt.y)
                    )
                    .foregroundStyle(by: .value("Series", pt.series))
                    .symbolSize(24)
                }
                .chartXAxisLabel("Cumulative Distance (\(lenUnit))")
                .chartYAxisLabel("Elevation / Head (\(elevUnit))")
                .chartLegend(position: .bottom)
            }
        } else {
            ContentUnavailableView(
                "No Connected Path Found",
                systemImage: "point.topleft.down.to.point.bottomright.curvepath",
                description: Text("Select two connected nodes (\(hglStartNode) → \(hglEndNode)) to plot the shortest-path HGL and elevation profile.")
            )
        }
    }

    @ViewBuilder
    private func swmmChartView(results sres: SWMMSimulationResults) -> some View {
        let ids = selectedIDs.isEmpty ? Array((objectIsNodes ? sres.nodeIDs : sres.linkIDs).prefix(3)) : selectedIDs
        if graphType == .profilePlot {
            let p = min(state.currentPeriod, max(0, sres.periodCount - 1))
            let pts: [ChartPoint] = ids.enumerated().map { (i, id) in
                let v = sres.nodeValue(id: id, parameter: swmmNodeParam, period: p) ?? 0
                return ChartPoint(series: "Profile", x: Double(i), xLabel: id, y: v)
            }
            let yLabel = "\(swmmNodeParam.rawValue) (\(swmmNodeParam.unit(flowUnits: sres.flowUnits)))"
            VStack(alignment: .leading, spacing: 6) {
                Text("SWMM \(swmmNodeParam.rawValue) Profile at \(sres.formattedTime(at: p))")
                    .font(.headline)
                Chart(pts) { pt in
                    AreaMark(x: .value("Node", pt.xLabel), y: .value(yLabel, pt.y))
                        .foregroundStyle(Color.teal.opacity(0.18))
                    LineMark(x: .value("Node", pt.xLabel), y: .value(yLabel, pt.y))
                        .foregroundStyle(Color.teal)
                    PointMark(x: .value("Node", pt.xLabel), y: .value(yLabel, pt.y))
                        .foregroundStyle(Color.teal)
                }
                .chartXAxisLabel("Nodes along profile")
                .chartYAxisLabel(yLabel)
            }
        } else {
            let yLabel = objectIsNodes
                ? "\(swmmNodeParam.rawValue) (\(swmmNodeParam.unit(flowUnits: sres.flowUnits)))"
                : "\(swmmLinkParam.rawValue) (\(swmmLinkParam.unit(flowUnits: sres.flowUnits)))"
            let pts: [ChartPoint] = {
                var arr: [ChartPoint] = []
                for id in ids {
                    for p in 0..<sres.periodCount {
                        let hrs = Double(p * sres.reportStepSeconds) / 3600.0
                        if objectIsNodes {
                            if let v = sres.nodeValue(id: id, parameter: swmmNodeParam, period: p) {
                                arr.append(ChartPoint(series: "Node \(id)", x: hrs, xLabel: id, y: v))
                            }
                        } else {
                            if let v = sres.linkValue(id: id, parameter: swmmLinkParam, period: p) {
                                arr.append(ChartPoint(series: "Link \(id)", x: hrs, xLabel: id, y: v))
                            }
                        }
                    }
                }
                return arr
            }()
            VStack(alignment: .leading, spacing: 6) {
                Text("SWMM 5.2 \(objectIsNodes ? swmmNodeParam.rawValue : swmmLinkParam.rawValue) Time Series")
                    .font(.headline)
                Chart(pts) { pt in
                    LineMark(x: .value("Time (hrs)", pt.x), y: .value(yLabel, pt.y))
                        .foregroundStyle(by: .value("ID", pt.series))
                    PointMark(x: .value("Time (hrs)", pt.x), y: .value(yLabel, pt.y))
                        .foregroundStyle(by: .value("ID", pt.series))
                        .symbolSize(20)
                }
                .chartXAxisLabel("Time (hours)")
                .chartYAxisLabel(yLabel)
                .chartLegend(position: .bottom)
            }
        }
    }

    private var availableIDs: [String] {
        if state.engineMode == .swmm {
            return objectIsNodes ? state.swmmModel.allNodeIDs : state.swmmModel.allLinkIDs
        }
        return objectIsNodes ? state.model.allNodeIDs : state.model.allLinkIDs
    }

    private func resetSelectionForObjectType() {
        selectedIDs = Array(availableIDs.prefix(3))
        pickerCandidate = availableIDs.first ?? ""
    }

    @ViewBuilder
    private func chartView(results res: SimulationResults) -> some View {
        let u = state.model.hydraulics.flowUnits
        switch graphType {
        case .timeSeries:
            let pts = buildTimeSeriesPoints(res)
            let yLabel = objectIsNodes
                ? "\(nodeParam.rawValue) (\(nodeParam.unit(flowUnits: u, quality: state.model.quality)))"
                : "\(linkParam.rawValue) (\(linkParam.unit(flowUnits: u, quality: state.model.quality)))"
            VStack(alignment: .leading, spacing: 6) {
                Text("\(objectIsNodes ? nodeParam.rawValue : linkParam.rawValue) Time Series")
                    .font(.headline)
                Chart(pts) { pt in
                    LineMark(x: .value("Time (hrs)", pt.x), y: .value(yLabel, pt.y))
                        .foregroundStyle(by: .value("ID", pt.series))
                        .interpolationMethod(.linear)
                    PointMark(x: .value("Time (hrs)", pt.x), y: .value(yLabel, pt.y))
                        .foregroundStyle(by: .value("ID", pt.series))
                        .symbolSize(22)
                }
                .chartXAxisLabel("Time (hours)")
                .chartYAxisLabel(yLabel)
                .chartLegend(position: .bottom)
            }

        case .hglProfile:
            hglProfileChartView()

        case .profilePlot:
            let pts = buildProfilePoints(res)
            let yLabel = "\(nodeParam.rawValue) (\(nodeParam.unit(flowUnits: u, quality: state.model.quality)))"
            VStack(alignment: .leading, spacing: 6) {
                Text("\(nodeParam.rawValue) Profile at \(res.formattedTime(at: state.currentPeriod)) hrs")
                    .font(.headline)
                Chart(pts) { pt in
                    AreaMark(x: .value("Node", pt.xLabel), y: .value(yLabel, pt.y))
                        .foregroundStyle(Color.accentColor.opacity(0.18))
                    LineMark(x: .value("Node", pt.xLabel), y: .value(yLabel, pt.y))
                        .foregroundStyle(Color.accentColor)
                    PointMark(x: .value("Node", pt.xLabel), y: .value(yLabel, pt.y))
                        .foregroundStyle(Color.accentColor)
                }
                .chartXAxisLabel("Nodes along path")
                .chartYAxisLabel(yLabel)
            }

        case .systemFlow:
            let pts = buildSystemFlowPoints(res)
            VStack(alignment: .leading, spacing: 6) {
                Text("System Flow Balance (\(u.flowLabel))")
                    .font(.headline)
                Chart(pts) { pt in
                    LineMark(x: .value("Time (hrs)", pt.x), y: .value("Flow (\(u.flowLabel))", pt.y))
                        .foregroundStyle(by: .value("Series", pt.series))
                }
                .chartXAxisLabel("Time (hours)")
                .chartYAxisLabel("Flow (\(u.flowLabel))")
                .chartLegend(position: .bottom)
            }
        }
    }

    private func buildTimeSeriesPoints(_ res: SimulationResults) -> [ChartPoint] {
        var pts: [ChartPoint] = []
        for id in selectedIDs {
            if objectIsNodes {
                for s in res.nodeSeries(id: id, parameter: nodeParam, model: state.model) {
                    pts.append(ChartPoint(series: "Node \(id)", x: s.timeHours, xLabel: id, y: s.value))
                }
            } else {
                for s in res.linkSeries(id: id, parameter: linkParam, model: state.model) {
                    pts.append(ChartPoint(series: "Link \(id)", x: s.timeHours, xLabel: id, y: s.value))
                }
            }
        }
        return pts
    }

    private func buildProfilePoints(_ res: SimulationResults) -> [ChartPoint] {
        var pts: [ChartPoint] = []
        let ids = selectedIDs.isEmpty ? state.model.allNodeIDs : selectedIDs
        for (i, id) in ids.enumerated() {
            let v = res.nodeValue(id: id, parameter: nodeParam, period: state.currentPeriod, model: state.model) ?? 0
            pts.append(ChartPoint(series: "Profile", x: Double(i), xLabel: id, y: v))
        }
        return pts
    }

    private func buildSystemFlowPoints(_ res: SimulationResults) -> [ChartPoint] {
        var pts: [ChartPoint] = []
        let junctionIDs = Set(state.model.junctions.map(\.id))
        for p in 0..<res.periodCount {
            let hrs = Double(res.timestamps[p]) / 3600.0
            var produced = 0.0
            var consumed = 0.0
            for (i, id) in res.nodeIDs.enumerated() {
                let d = res.nodeDemand[p][i]
                if junctionIDs.contains(id) {
                    consumed += max(0, d)
                } else if d < 0 {
                    produced += (-d)
                }
            }
            pts.append(ChartPoint(series: "Produced", x: hrs, xLabel: "", y: produced))
            pts.append(ChartPoint(series: "Consumed", x: hrs, xLabel: "", y: consumed))
        }
        return pts
    }
}

// MARK: - Report -> Table (Exact EPANET 2.2 & SWMM 5.2 Table Modes)

enum TableModeChoice: String, CaseIterable, Identifiable {
    case networkNodes = "Network Nodes"
    case networkLinks = "Network Links"
    case timeSeriesNode = "Time Series (Node)"
    case timeSeriesLink = "Time Series (Link)"

    var id: String { rawValue }
}

private struct NodeTableRow: Identifiable {
    let id: String
    let type: String
    let elevation: Double
    let baseDemand: Double
    let demand: Double
    let head: Double
    let pressure: Double
    let quality: Double
}

private struct LinkTableRow: Identifiable {
    let id: String
    let type: String
    let length: Double
    let diameter: Double
    let flow: Double
    let velocity: Double
    let unitHeadloss: Double
    let frictionFactor: Double
    let status: String
}

private struct SeriesTableRow: Identifiable {
    let id: Int
    let timeText: String
    let v1: Double
    let v2: Double
    let v3: Double
    let v4: Double
}

struct TableDialogSheet: View {
    @ObservedObject var state: AppState
    @Environment(\.dismiss) private var dismiss

    @State private var mode: TableModeChoice = .networkNodes
    @State private var selectedPeriod: Int = 0
    @State private var targetID: String = ""
    @State private var filterText: String = ""

    var body: some View {
        let u = state.model.hydraulics.flowUnits
        VStack(spacing: 0) {
            HStack(spacing: 12) {
                Text("Table Report")
                    .font(.headline)
                    .fixedSize()
                Picker("", selection: $mode) {
                    ForEach(TableModeChoice.allCases) { m in Text(m.rawValue).tag(m) }
                }
                .labelsHidden()
                .pickerStyle(.segmented)
                .fixedSize()

                Spacer()
                Button("Export CSV...") { state.exportResultsCSVPanel() }
                Button("Close") { dismiss() }
                    .keyboardShortcut(.cancelAction)
            }
            .padding()
            Divider()

            // Filter & Period / Target Bar (fixed for both EPANET & SWMM)
            HStack(spacing: 12) {
                if mode == .networkNodes || mode == .networkLinks {
                    if state.engineMode == .swmm, let sres = state.swmmResults, sres.succeeded {
                        Text("Time Period:")
                        Picker("", selection: $selectedPeriod) {
                            ForEach(0..<sres.periodCount, id: \.self) { p in
                                Text(sres.formattedTime(at: p)).tag(p)
                            }
                        }
                        .frame(width: 120)
                    } else if state.engineMode == .epanet, let res = state.results, res.succeeded {
                        Text("Time Period:")
                        Picker("", selection: $selectedPeriod) {
                            ForEach(0..<res.periodCount, id: \.self) { p in
                                Text("\(res.formattedTime(at: p)) hrs").tag(p)
                            }
                        }
                        .frame(width: 120)
                    }
                    TextField("Filter ID...", text: $filterText)
                        .textFieldStyle(.roundedBorder)
                        .frame(width: 160)
                } else {
                    Text(mode == .timeSeriesNode ? "Node:" : "Link:")
                    let ids = (state.engineMode == .swmm)
                        ? (mode == .timeSeriesNode ? state.swmmModel.allNodeIDs : state.swmmModel.allLinkIDs)
                        : (mode == .timeSeriesNode ? state.model.allNodeIDs : state.model.allLinkIDs)
                    Picker("", selection: $targetID) {
                        ForEach(ids, id: \.self) { id in
                            Text(id).tag(id)
                        }
                    }
                    .frame(width: 150)
                }
                Spacer()
            }
            .padding(.horizontal)
            .padding(.vertical, 8)
            .background(Color(nsColor: .controlBackgroundColor))

            Divider()

            if state.engineMode == .swmm {
                if let sres = state.swmmResults, sres.succeeded {
                    let p = min(selectedPeriod, max(0, sres.periodCount - 1))
                    switch mode {
                    case .networkNodes:
                        let rows = sres.nodeIDs.filter { filterText.isEmpty || $0.localizedCaseInsensitiveContains(filterText) }.map { id in
                            NodeTableRow(
                                id: id,
                                type: state.swmmModel.nodeKind(id)?.rawValue ?? "Node",
                                elevation: 0,
                                baseDemand: 0,
                                demand: sres.nodeValue(id: id, parameter: .inflow, period: p) ?? 0,
                                head: sres.nodeValue(id: id, parameter: .head, period: p) ?? 0,
                                pressure: sres.nodeValue(id: id, parameter: .depth, period: p) ?? 0,
                                quality: sres.nodeValue(id: id, parameter: .flooding, period: p) ?? 0
                            )
                        }
                        Table(rows) {
                            TableColumn("Node ID") { r in Text(r.id).font(.system(.body, design: .monospaced)) }
                            TableColumn("Type") { r in Text(r.type) }
                            TableColumn("Inflow (\(sres.flowUnits.flowLabel))") { r in Text(String(format: "%.3f", r.demand)).monospacedDigit() }
                            TableColumn("Head / HGL (\(sres.flowUnits.lengthLabel))") { r in Text(String(format: "%.3f", r.head)).monospacedDigit() }
                            TableColumn("Depth (\(sres.flowUnits.lengthLabel))") { r in Text(String(format: "%.3f", r.pressure)).monospacedDigit() }
                            TableColumn("Flooding (\(sres.flowUnits.flowLabel))") { r in Text(String(format: "%.3f", r.quality)).monospacedDigit() }
                        }

                    case .networkLinks:
                        let rows = sres.linkIDs.filter { filterText.isEmpty || $0.localizedCaseInsensitiveContains(filterText) }.map { id in
                            LinkTableRow(
                                id: id,
                                type: state.swmmModel.linkKind(id)?.rawValue ?? "Link",
                                length: state.swmmModel.conduits.first(where: { $0.id == id })?.length ?? 0,
                                diameter: state.swmmModel.conduits.first(where: { $0.id == id })?.geom1 ?? 0,
                                flow: sres.linkValue(id: id, parameter: .flow, period: p) ?? 0,
                                velocity: sres.linkValue(id: id, parameter: .velocity, period: p) ?? 0,
                                unitHeadloss: sres.linkValue(id: id, parameter: .depth, period: p) ?? 0,
                                frictionFactor: sres.linkValue(id: id, parameter: .capacity, period: p) ?? 0,
                                status: "Active"
                            )
                        }
                        Table(rows) {
                            TableColumn("Link ID") { r in Text(r.id).font(.system(.body, design: .monospaced)) }
                            TableColumn("Type") { r in Text(r.type) }
                            TableColumn("Flow (\(sres.flowUnits.flowLabel))") { r in Text(String(format: "%.3f", r.flow)).monospacedDigit() }
                            TableColumn("Velocity (\(sres.flowUnits.velocityLabel))") { r in Text(String(format: "%.3f", r.velocity)).monospacedDigit() }
                            TableColumn("Depth (\(sres.flowUnits.lengthLabel))") { r in Text(String(format: "%.3f", r.unitHeadloss)).monospacedDigit() }
                            TableColumn("Fullness (d/D)") { r in Text(String(format: "%.2f", r.frictionFactor)).monospacedDigit() }
                        }

                    case .timeSeriesNode:
                        let rows = buildSWMMNodeSeriesRows(sres)
                        Table(rows) {
                            TableColumn("Time") { r in Text(r.timeText).font(.system(.body, design: .monospaced)) }
                            TableColumn("Inflow (\(sres.flowUnits.flowLabel))") { r in Text(String(format: "%.3f", r.v1)).monospacedDigit() }
                            TableColumn("Head / HGL (\(sres.flowUnits.lengthLabel))") { r in Text(String(format: "%.3f", r.v2)).monospacedDigit() }
                            TableColumn("Depth (\(sres.flowUnits.lengthLabel))") { r in Text(String(format: "%.3f", r.v3)).monospacedDigit() }
                            TableColumn("Flooding (\(sres.flowUnits.flowLabel))") { r in Text(String(format: "%.3f", r.v4)).monospacedDigit() }
                        }

                    case .timeSeriesLink:
                        let rows = buildSWMMLinkSeriesRows(sres)
                        Table(rows) {
                            TableColumn("Time") { r in Text(r.timeText).font(.system(.body, design: .monospaced)) }
                            TableColumn("Flow (\(sres.flowUnits.flowLabel))") { r in Text(String(format: "%.3f", r.v1)).monospacedDigit() }
                            TableColumn("Velocity (\(sres.flowUnits.velocityLabel))") { r in Text(String(format: "%.3f", r.v2)).monospacedDigit() }
                            TableColumn("Depth (\(sres.flowUnits.lengthLabel))") { r in Text(String(format: "%.3f", r.v3)).monospacedDigit() }
                            TableColumn("Fullness (d/D)") { r in Text(String(format: "%.2f", r.v4)).monospacedDigit() }
                        }
                    }
                } else {
                    ContentUnavailableView("Run SWMM Analysis First", systemImage: "tablecells", description: Text("Press ⌘R to simulate SWMM 5.2 before inspecting result tables."))
                }
            } else if let res = state.results, res.succeeded {
                switch mode {
                case .networkNodes:
                    let rows = buildNodeRows(res)
                    Table(rows) {
                        TableColumn("Node ID") { r in Text(r.id).font(.system(.body, design: .monospaced)) }
                        TableColumn("Type") { r in Text(r.type) }
                        TableColumn("Elevation (\(u.headLabel))") { r in Text(String(format: "%.2f", r.elevation)).monospacedDigit() }
                        TableColumn("Demand (\(u.flowLabel))") { r in Text(String(format: "%.2f", r.demand)).monospacedDigit() }
                        TableColumn("Head (\(u.headLabel))") { r in Text(String(format: "%.2f", r.head)).monospacedDigit() }
                        TableColumn("Pressure (\(u.pressureLabel))") { r in Text(String(format: "%.2f", r.pressure)).monospacedDigit() }
                        TableColumn("Quality") { r in Text(String(format: "%.2f", r.quality)).monospacedDigit() }
                    }

                case .networkLinks:
                    let rows = buildLinkRows(res)
                    Table(rows) {
                        TableColumn("Link ID") { r in Text(r.id).font(.system(.body, design: .monospaced)) }
                        TableColumn("Type") { r in Text(r.type) }
                        TableColumn("Length (\(u.lengthLabel))") { r in Text(String(format: "%.1f", r.length)).monospacedDigit() }
                        TableColumn("Diam (\(u.diameterLabel))") { r in Text(String(format: "%.1f", r.diameter)).monospacedDigit() }
                        TableColumn("Flow (\(u.flowLabel))") { r in Text(String(format: "%.2f", r.flow)).monospacedDigit() }
                        TableColumn("Velocity (\(u.velocityLabel))") { r in Text(String(format: "%.2f", r.velocity)).monospacedDigit() }
                        TableColumn("Unit HL (\(u.unitHeadlossLabel))") { r in Text(String(format: "%.2f", r.unitHeadloss)).monospacedDigit() }
                        TableColumn("Status") { r in Text(r.status) }
                    }

                case .timeSeriesNode:
                    let rows = buildNodeSeriesRows(res)
                    Table(rows) {
                        TableColumn("Time") { r in Text(r.timeText).font(.system(.body, design: .monospaced)) }
                        TableColumn("Demand (\(u.flowLabel))") { r in Text(String(format: "%.2f", r.v1)).monospacedDigit() }
                        TableColumn("Head (\(u.headLabel))") { r in Text(String(format: "%.2f", r.v2)).monospacedDigit() }
                        TableColumn("Pressure (\(u.pressureLabel))") { r in Text(String(format: "%.2f", r.v3)).monospacedDigit() }
                        TableColumn("Quality") { r in Text(String(format: "%.2f", r.v4)).monospacedDigit() }
                    }

                case .timeSeriesLink:
                    let rows = buildLinkSeriesRows(res)
                    Table(rows) {
                        TableColumn("Time") { r in Text(r.timeText).font(.system(.body, design: .monospaced)) }
                        TableColumn("Flow (\(u.flowLabel))") { r in Text(String(format: "%.2f", r.v1)).monospacedDigit() }
                        TableColumn("Velocity (\(u.velocityLabel))") { r in Text(String(format: "%.2f", r.v2)).monospacedDigit() }
                        TableColumn("Unit HL (\(u.unitHeadlossLabel))") { r in Text(String(format: "%.2f", r.v3)).monospacedDigit() }
                        TableColumn("Friction Factor") { r in Text(String(format: "%.3f", r.v4)).monospacedDigit() }
                    }
                }
            } else {
                ContentUnavailableView("Run Analysis First", systemImage: "tablecells", description: Text("Press ⌘R to simulate hydraulics before inspecting result tables."))
            }
        }
        .frame(width: 920, height: 560)
        .onAppear {
            selectedPeriod = state.currentPeriod
            if state.engineMode == .swmm {
                targetID = state.swmmSelection?.id ?? state.swmmModel.allNodeIDs.first ?? ""
            } else {
                targetID = state.selectedElement?.id ?? state.model.allNodeIDs.first ?? ""
            }
        }
        .onChange(of: mode) { _, newMode in
            if state.engineMode == .swmm {
                if newMode == .timeSeriesNode {
                    targetID = state.swmmModel.allNodeIDs.first ?? ""
                } else if newMode == .timeSeriesLink {
                    targetID = state.swmmModel.allLinkIDs.first ?? ""
                }
            } else {
                if newMode == .timeSeriesNode {
                    targetID = state.model.allNodeIDs.first ?? ""
                } else if newMode == .timeSeriesLink {
                    targetID = state.model.allLinkIDs.first ?? ""
                }
            }
        }
    }

    private func buildSWMMNodeSeriesRows(_ sres: SWMMSimulationResults) -> [SeriesTableRow] {
        (0..<sres.periodCount).map { p in
            SeriesTableRow(
                id: p,
                timeText: sres.formattedTime(at: p),
                v1: sres.nodeValue(id: targetID, parameter: .inflow, period: p) ?? 0,
                v2: sres.nodeValue(id: targetID, parameter: .head, period: p) ?? 0,
                v3: sres.nodeValue(id: targetID, parameter: .depth, period: p) ?? 0,
                v4: sres.nodeValue(id: targetID, parameter: .flooding, period: p) ?? 0
            )
        }
    }

    private func buildSWMMLinkSeriesRows(_ sres: SWMMSimulationResults) -> [SeriesTableRow] {
        (0..<sres.periodCount).map { p in
            SeriesTableRow(
                id: p,
                timeText: sres.formattedTime(at: p),
                v1: sres.linkValue(id: targetID, parameter: .flow, period: p) ?? 0,
                v2: sres.linkValue(id: targetID, parameter: .velocity, period: p) ?? 0,
                v3: sres.linkValue(id: targetID, parameter: .depth, period: p) ?? 0,
                v4: sres.linkValue(id: targetID, parameter: .capacity, period: p) ?? 0
            )
        }
    }

    private func buildNodeRows(_ res: SimulationResults) -> [NodeTableRow] {
        let p = min(selectedPeriod, max(0, res.periodCount - 1))
        return res.nodeIDs.filter { filterText.isEmpty || $0.localizedCaseInsensitiveContains(filterText) }.map { id in
            let kind = state.model.nodeKind(id)?.rawValue ?? "Node"
            return NodeTableRow(
                id: id,
                type: kind,
                elevation: res.nodeValue(id: id, parameter: .elevation, period: p, model: state.model) ?? 0,
                baseDemand: res.nodeValue(id: id, parameter: .baseDemand, period: p, model: state.model) ?? 0,
                demand: res.nodeValue(id: id, parameter: .demand, period: p, model: state.model) ?? 0,
                head: res.nodeValue(id: id, parameter: .head, period: p, model: state.model) ?? 0,
                pressure: res.nodeValue(id: id, parameter: .pressure, period: p, model: state.model) ?? 0,
                quality: res.nodeValue(id: id, parameter: .quality, period: p, model: state.model) ?? 0
            )
        }
    }

    private func buildLinkRows(_ res: SimulationResults) -> [LinkTableRow] {
        let p = min(selectedPeriod, max(0, res.periodCount - 1))
        return res.linkIDs.filter { filterText.isEmpty || $0.localizedCaseInsensitiveContains(filterText) }.map { id in
            let kind = state.model.linkKind(id)?.rawValue ?? "Link"
            let idx = res.linkIndex[id] ?? 0
            let rawSt = res.linkStatus[p][idx]
            let st = rawSt == 0 ? "Closed" : (rawSt == 2 ? "Active" : "Open")
            return LinkTableRow(
                id: id,
                type: kind,
                length: res.linkValue(id: id, parameter: .length, period: p, model: state.model) ?? 0,
                diameter: res.linkValue(id: id, parameter: .diameter, period: p, model: state.model) ?? 0,
                flow: res.linkValue(id: id, parameter: .flow, period: p, model: state.model) ?? 0,
                velocity: res.linkValue(id: id, parameter: .velocity, period: p, model: state.model) ?? 0,
                unitHeadloss: res.linkValue(id: id, parameter: .unitHeadloss, period: p, model: state.model) ?? 0,
                frictionFactor: res.linkValue(id: id, parameter: .frictionFactor, period: p, model: state.model) ?? 0,
                status: st
            )
        }
    }

    private func buildNodeSeriesRows(_ res: SimulationResults) -> [SeriesTableRow] {
        (0..<res.periodCount).map { p in
            SeriesTableRow(
                id: p,
                timeText: res.formattedTime(at: p),
                v1: res.nodeValue(id: targetID, parameter: .demand, period: p, model: state.model) ?? 0,
                v2: res.nodeValue(id: targetID, parameter: .head, period: p, model: state.model) ?? 0,
                v3: res.nodeValue(id: targetID, parameter: .pressure, period: p, model: state.model) ?? 0,
                v4: res.nodeValue(id: targetID, parameter: .quality, period: p, model: state.model) ?? 0
            )
        }
    }

    private func buildLinkSeriesRows(_ res: SimulationResults) -> [SeriesTableRow] {
        (0..<res.periodCount).map { p in
            SeriesTableRow(
                id: p,
                timeText: res.formattedTime(at: p),
                v1: res.linkValue(id: targetID, parameter: .flow, period: p, model: state.model) ?? 0,
                v2: res.linkValue(id: targetID, parameter: .velocity, period: p, model: state.model) ?? 0,
                v3: res.linkValue(id: targetID, parameter: .unitHeadloss, period: p, model: state.model) ?? 0,
                v4: res.linkValue(id: targetID, parameter: .frictionFactor, period: p, model: state.model) ?? 0
            )
        }
    }
}

// MARK: - Project -> Resilience & Pipe Criticality (WNTR-Style Native Analyzer)

struct ResilienceAnalyzerSheet: View {
    @ObservedObject var state: AppState
    @Environment(\.dismiss) private var dismiss

    @State private var minPressure: Double = 20.0
    @State private var maxVelocity: Double = 2.0
    @State private var didInitDefaults: Bool = false
    @State private var sweepItems: [PipeCriticalityItem] = []
    @State private var isSweeping: Bool = false

    var body: some View {
        let u = state.model.hydraulics.flowUnits
        VStack(spacing: 0) {
            HStack {
                VStack(alignment: .leading) {
                    Text("Hydraulic Resilience & Pipe Criticality")
                        .font(.headline)
                    Text("Native multi-core PDA pipe-break sweep & Todini resilience index (WNTR-inspired)")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
                Spacer()
                Button("Export WNTR .py...") { state.exportWNTRScriptPanel() }
                Button("Close") { dismiss() }
                    .keyboardShortcut(.cancelAction)
            }
            .padding()
            Divider()

            HStack(spacing: 16) {
                HStack {
                    Text("Min Pressure (\(u.pressureLabel)):")
                    TextField("", value: $minPressure, format: .number)
                        .textFieldStyle(.roundedBorder)
                        .frame(width: 70)
                }
                HStack {
                    Text("Max Velocity (\(u.velocityLabel)):")
                    TextField("", value: $maxVelocity, format: .number)
                        .textFieldStyle(.roundedBorder)
                        .frame(width: 70)
                }
                Spacer()
                Button {
                    runSweep()
                } label: {
                    if isSweeping {
                        ProgressView().controlSize(.small)
                    } else {
                        Label("Run Pipe-Break Sweep (\(state.model.pipes.count) pipes)", systemImage: "bolt.shield.fill")
                    }
                }
                .buttonStyle(.borderedProminent)
                .disabled(isSweeping || state.model.pipes.isEmpty)
            }
            .padding()
            .background(Color(nsColor: .controlBackgroundColor))

            Divider()

            if let res = state.results, res.succeeded {
                let s = ResilienceAnalyzer().summarize(
                    model: state.model,
                    results: res,
                    period: state.currentPeriod,
                    minPressureThreshold: minPressure,
                    maxVelocityThreshold: maxVelocity
                )
                HStack(spacing: 12) {
                    metricCard("Todini Index", value: String(format: "%.3f", s.todiniIndex), tint: s.todiniIndex > 0.3 ? .green : .orange)
                    metricCard("Service Availability", value: String(format: "%.1f%%", s.waterServiceAvailability * 100), tint: s.waterServiceAvailability > 0.95 ? .blue : .red)
                    metricCard("Min Pressure", value: String(format: "%.2f %@", s.minPressure, u.pressureLabel), tint: s.minPressure >= minPressure ? .teal : .red)
                    metricCard("Deficient Nodes", value: "\(s.lowPressureNodeCount)", tint: s.lowPressureNodeCount == 0 ? .green : .orange)
                    metricCard("High-Vel Pipes", value: "\(s.highVelocityPipeCount)", tint: s.highVelocityPipeCount == 0 ? .green : .orange)
                }
                .padding()
            }

            if !sweepItems.isEmpty {
                Table(sweepItems) {
                    TableColumn("Pipe ID") { item in
                        Button(item.pipeID) {
                            state.focusOnElement(kind: .pipe, id: item.pipeID)
                            dismiss()
                        }
                        .buttonStyle(.link)
                        .font(.system(.body, design: .monospaced))
                    }
                    TableColumn("Worst Min Pressure") { item in
                        Text(item.minPressureDuringBreak < -500 ? "Disconnected" : String(format: "%.2f %@", item.minPressureDuringBreak, u.pressureLabel))
                            .monospacedDigit()
                            .foregroundStyle(item.minPressureDuringBreak < minPressure ? .red : .primary)
                    }
                    TableColumn("Max Pressure Drop") { item in
                        Text(item.pressureDrop > 500 ? "Critical" : String(format: "%.2f", item.pressureDrop)).monospacedDigit()
                    }
                    TableColumn("Deficient Nodes") { item in
                        Text("\(item.deficientNodes)").monospacedDigit()
                    }
                    TableColumn("Worst WSA") { item in
                        Text(String(format: "%.1f%%", item.serviceAvailability * 100))
                            .monospacedDigit()
                            .foregroundStyle(item.serviceAvailability < 0.9 ? .red : .primary)
                    }
                }
            } else {
                Spacer()
                Text("Click \"Run Pipe-Break Sweep\" to test closing each pipe under Pressure-Driven Analysis (PDA) in parallel across all CPU cores.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .padding()
                Spacer()
            }
        }
        .frame(width: 820, height: 540)
        .onAppear {
            if !didInitDefaults {
                didInitDefaults = true
                maxVelocity = u.isSI ? 2.0 : 6.5
            }
        }
    }

    private func metricCard(_ title: String, value: String, tint: Color) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(title).font(.caption).foregroundStyle(.secondary)
            Text(value).font(.system(size: 16, weight: .bold, design: .monospaced)).foregroundStyle(tint)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(10)
        .background(tint.opacity(0.08), in: RoundedRectangle(cornerRadius: 8))
    }

    private func runSweep() {
        isSweeping = true
        let modelSnap = state.model
        let thresh = minPressure
        Task.detached {
            let items = await ResilienceAnalyzer().runPipeCriticalitySweep(model: modelSnap, minPressureThreshold: thresh)
            await MainActor.run {
                self.sweepItems = items
                self.isSweeping = false
            }
        }
    }
}
