import SwiftUI
import Charts
import AppKit
import UniformTypeIdentifiers
import EPANETCore

// MARK: - Universal Report / Table / Graph Export Helpers

@MainActor
private enum ReportExportHelper {
    static func saveText(_ content: String, defaultName: String, contentType: UTType) {
        let panel = NSSavePanel()
        panel.allowedContentTypes = [contentType]
        panel.nameFieldStringValue = defaultName
        panel.canCreateDirectories = true
        guard panel.runModal() == .OK, let url = panel.url else { return }
        try? content.write(to: url, atomically: true, encoding: .utf8)
    }

    static func saveCSV(_ csv: String, defaultName: String) {
        saveText(csv, defaultName: defaultName, contentType: .commaSeparatedText)
    }

    static func saveViewAsPNG<V: View>(_ view: V, size: CGSize, defaultName: String) {
        let hosted = view
            .padding(16)
            .frame(width: size.width, height: size.height)
            .background(Color(nsColor: .windowBackgroundColor))
        let renderer = ImageRenderer(content: hosted)
        renderer.scale = 2.0
        guard let cgImage = renderer.cgImage else { return }
        let rep = NSBitmapImageRep(cgImage: cgImage)
        guard let pngData = rep.representation(using: .png, properties: [:]) else { return }

        let panel = NSSavePanel()
        panel.allowedContentTypes = [.png]
        panel.nameFieldStringValue = defaultName
        panel.canCreateDirectories = true
        guard panel.runModal() == .OK, let url = panel.url else { return }
        try? pngData.write(to: url, options: .atomic)
    }
}

// MARK: - Native AppKit Monospaced Report Viewer (Zero SwiftUI Text-Clipping Bugs)

private struct MonospacedReportTextView: NSViewRepresentable {
    let text: String

    func makeNSView(context: Context) -> NSScrollView {
        let scrollView = NSScrollView()
        scrollView.hasVerticalScroller = true
        scrollView.hasHorizontalScroller = true
        scrollView.autohidesScrollers = true
        scrollView.borderType = .noBorder
        scrollView.drawsBackground = true
        scrollView.backgroundColor = .textBackgroundColor

        let textView = NSTextView(frame: NSRect(x: 0, y: 0, width: 760, height: 480))
        textView.isEditable = false
        textView.isSelectable = true
        textView.isRichText = false
        textView.importsGraphics = false
        textView.usesFindBar = true
        textView.isIncrementalSearchingEnabled = true
        textView.font = NSFont.monospacedSystemFont(ofSize: 11.5, weight: .regular)
        textView.textColor = .textColor
        textView.backgroundColor = .textBackgroundColor
        textView.drawsBackground = true
        textView.textContainerInset = NSSize(width: 14, height: 12)
        textView.isVerticallyResizable = true
        textView.isHorizontallyResizable = true
        textView.autoresizingMask = [.width]
        textView.minSize = NSSize(width: 0, height: 0)
        textView.maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
        textView.textContainer?.containerSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
        textView.textContainer?.widthTracksTextView = false
        textView.string = text

        scrollView.documentView = textView
        return scrollView
    }

    func updateNSView(_ scrollView: NSScrollView, context: Context) {
        guard let textView = scrollView.documentView as? NSTextView else { return }
        if textView.string != text {
            textView.string = text
            textView.scrollToBeginningOfDocument(nil)
        }
    }
}

// MARK: - Report -> Status

struct StatusReportSheet: View {
    @ObservedObject var state: AppState
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Status Report")
                        .font(.headline)
                    Text("\(lineCount) lines • Press ⌘F to search")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
                Spacer()
                Button("Copy") {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(reportText, forType: .string)
                }
                Button("Export TXT...") {
                    ReportExportHelper.saveText(reportText, defaultName: "status_report.txt", contentType: .plainText)
                }
                Button("Close") { dismiss() }
                    .keyboardShortcut(.cancelAction)
            }
            .padding()
            Divider()
            MonospacedReportTextView(text: reportText)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .frame(width: 760, height: 540)
    }

    private var lineCount: Int {
        reportText.components(separatedBy: .newlines).count
    }

    private var reportText: String {
        if state.engineMode == .swmm {
            let raw = state.swmmResults?.statusReport.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
            return raw.isEmpty
                ? "No SWMM simulation has been run yet.\nChoose Project → Run Analysis (⌘R) to generate a SWMM Status Report."
                : raw
        }
        let raw = state.results?.statusReport.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        return raw.isEmpty
            ? "No simulation has been run yet.\nChoose Project → Run Analysis (⌘R) to generate a Status Report."
            : raw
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
                Button("Export CSV...") {
                    exportEnergyCSV(volHeader: volHeader)
                }
                .disabled(state.results?.energySummaries.isEmpty ?? true)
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

    private func exportEnergyCSV(volHeader: String) {
        guard let res = state.results, res.succeeded, !res.energySummaries.isEmpty else { return }
        var lines: [String] = [
            "Pump,Percent Utilization (%),Average Efficiency (%),\(volHeader),Average kW,Peak kW,Cost / day"
        ]
        for item in res.energySummaries {
            lines.append(String(format: "\"%@\",%.2f,%.2f,%.2f,%.2f,%.2f,%.2f",
                                item.pumpID, item.percentUtilization, item.averageEfficiency,
                                item.kwhPerVolume, item.averageKW, item.peakKW, item.costPerDay))
        }
        let totalCost = res.energySummaries.reduce(0) { $0 + $1.costPerDay }
        lines.append(String(format: "Total,,,,,,%.2f", totalCost))
        lines.append(String(format: "Demand Charge,,,,,,%.2f", res.totalDemandCharge))
        ReportExportHelper.saveCSV(lines.joined(separator: "\n"), defaultName: "energy_report.csv")
    }
}

// MARK: - Report -> Graph (Classic EPANET 2.2 Graph Selection + Contour & Frequency Plots + Shortest-Path HGL Profile)

enum GraphTypeChoice: String, CaseIterable, Identifiable {
    case timeSeries = "Time Series"
    case profilePlot = "Profile Plot"
    case contourPlot = "Contour Plot"
    case frequencyPlot = "Frequency Plot"
    case systemFlow = "System Flow"
    case hglProfile = "HGL Path Profile"

    var id: String { rawValue }
}

private struct ChartPoint: Identifiable {
    let id = UUID()
    let series: String
    let x: Double
    let xLabel: String
    let y: Double
}

private struct ContourSample {
    let id: String
    let x: Double
    let y: Double
    let value: Double
}

private struct ContourPlotCanvasView: View {
    let title: String
    let subtitle: String
    let unitLabel: String
    let samples: [ContourSample]
    let polylines: [[Point2D]]

    private static func rampColor(_ t: Double) -> Color {
        let clamped = max(0, min(1, t))
        let stops: [(Double, Double, Double, Double)] = [
            (0.00, 0.10, 0.30, 0.85), // Blue
            (0.25, 0.05, 0.72, 0.82), // Cyan
            (0.50, 0.16, 0.76, 0.34), // Green
            (0.75, 0.96, 0.80, 0.12), // Yellow
            (1.00, 0.88, 0.18, 0.16)  // Red
        ]
        for i in 0..<(stops.count - 1) {
            let a = stops[i], b = stops[i + 1]
            if clamped >= a.0 && clamped <= b.0 {
                let f = (clamped - a.0) / max(1e-9, b.0 - a.0)
                return Color(
                    red: a.1 + (b.1 - a.1) * f,
                    green: a.2 + (b.2 - a.2) * f,
                    blue: a.3 + (b.3 - a.3) * f
                )
            }
        }
        return Color.red
    }

    var body: some View {
        let vals = samples.map(\.value)
        let minVal = vals.min() ?? 0
        let maxVal = vals.max() ?? 1
        let span = max(maxVal - minVal, 1e-6)

        VStack(alignment: .leading, spacing: 8) {
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text(title).font(.headline)
                    Text(subtitle).font(.caption).foregroundStyle(.secondary)
                }
                Spacer()
                Text(String(format: "Min: %.2f  •  Max: %.2f %@", minVal, maxVal, unitLabel))
                    .font(.system(size: 11.5, design: .monospaced))
                    .foregroundStyle(.secondary)
            }

            if samples.count < 2 {
                ContentUnavailableView(
                    "Insufficient Spatial Data",
                    systemImage: "map",
                    description: Text("At least 2 positioned nodes with values are required to render a contour plot.")
                )
            } else {
                GeometryReader { _ in
                    Canvas { ctx, size in
                        let pad: CGFloat = 28
                        let drawW = max(20, size.width - pad * 2)
                        let drawH = max(20, size.height - pad * 2)

                        let xs = samples.map(\.x)
                        let ys = samples.map(\.y)
                        let rawMinX = xs.min() ?? 0
                        let rawMaxX = xs.max() ?? 1
                        let rawMinY = ys.min() ?? 0
                        let rawMaxY = ys.max() ?? 1
                        let marginX = max((rawMaxX - rawMinX) * 0.08, 1.0)
                        let marginY = max((rawMaxY - rawMinY) * 0.08, 1.0)
                        let minX = rawMinX - marginX
                        let maxX = rawMaxX + marginX
                        let minY = rawMinY - marginY
                        let maxY = rawMaxY + marginY
                        let worldW = max(maxX - minX, 1e-6)
                        let worldH = max(maxY - minY, 1e-6)

                        let scale = min(drawW / worldW, drawH / worldH)
                        let offsetX = pad + (drawW - worldW * scale) / 2
                        let offsetY = pad + (drawH - worldH * scale) / 2

                        func toScreen(_ p: Point2D) -> CGPoint {
                            CGPoint(
                                x: offsetX + (p.x - minX) * scale,
                                y: offsetY + (maxY - p.y) * scale
                            )
                        }

                        // Render quantized IDW contour field (72 x 52 grid, 10 contour bands)
                        let cols = 72
                        let rows = 52
                        let cellW = (worldW * scale) / CGFloat(cols)
                        let cellH = (worldH * scale) / CGFloat(rows)
                        let bands = 10.0

                        for r in 0..<rows {
                            let wy = maxY - (Double(r) + 0.5) / Double(rows) * worldH
                            let sy = offsetY + CGFloat(r) * cellH
                            for c in 0..<cols {
                                let wx = minX + (Double(c) + 0.5) / Double(cols) * worldW
                                var num = 0.0
                                var den = 0.0
                                for s in samples {
                                    let dx = wx - s.x
                                    let dy = wy - s.y
                                    let d2 = dx * dx + dy * dy
                                    if d2 < 1e-12 {
                                        num = s.value
                                        den = 1.0
                                        break
                                    }
                                    let w = 1.0 / d2
                                    num += w * s.value
                                    den += w
                                }
                                let v = den > 0 ? (num / den) : minVal
                                let norm = max(0, min(1, (v - minVal) / span))
                                let banded = (norm * bands).rounded(.down) / bands
                                let rect = CGRect(x: offsetX + CGFloat(c) * cellW, y: sy, width: cellW + 0.6, height: cellH + 0.6)
                                ctx.fill(Path(rect), with: .color(Self.rampColor(banded).opacity(0.82)))
                            }
                        }

                        // Network links overlay
                        for poly in polylines where poly.count >= 2 {
                            var path = Path()
                            path.move(to: toScreen(poly[0]))
                            for pt in poly.dropFirst() {
                                path.addLine(to: toScreen(pt))
                            }
                            ctx.stroke(path, with: .color(Color.black.opacity(0.45)), lineWidth: 1.4)
                        }

                        // Node markers
                        let showLabels = samples.count <= 40
                        for s in samples {
                            let pt = toScreen(Point2D(x: s.x, y: s.y))
                            let dot = CGRect(x: pt.x - 3.2, y: pt.y - 3.2, width: 6.4, height: 6.4)
                            ctx.fill(Path(ellipseIn: dot), with: .color(.white))
                            ctx.stroke(Path(ellipseIn: dot), with: .color(.black.opacity(0.8)), lineWidth: 1.0)
                            if showLabels {
                                let label = Text(s.id).font(.system(size: 9, weight: .semibold, design: .monospaced)).foregroundColor(.black)
                                ctx.draw(label, at: CGPoint(x: pt.x + 6, y: pt.y - 7), anchor: .leading)
                            }
                        }
                    }
                    .background(Color(nsColor: .textBackgroundColor))
                    .clipShape(RoundedRectangle(cornerRadius: 8))
                    .overlay(RoundedRectangle(cornerRadius: 8).stroke(Color.secondary.opacity(0.25), lineWidth: 1))
                }

                // Classic 5-stop contour color bar legend
                HStack(spacing: 8) {
                    Text(String(format: "%.2f", minVal)).font(.system(size: 11, design: .monospaced))
                    LinearGradient(
                        colors: [
                            Self.rampColor(0.0),
                            Self.rampColor(0.25),
                            Self.rampColor(0.5),
                            Self.rampColor(0.75),
                            Self.rampColor(1.0)
                        ],
                        startPoint: .leading,
                        endPoint: .trailing
                    )
                    .frame(height: 12)
                    .clipShape(RoundedRectangle(cornerRadius: 4))
                    Text(String(format: "%.2f %@", maxVal, unitLabel)).font(.system(size: 11, design: .monospaced))
                }
            }
        }
    }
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
    @State private var selectedPeriod: Int = 0
    @State private var selectedIDs: [String] = []
    @State private var highlightedID: String? = nil
    @State private var pickerCandidate: String = ""
    @State private var hglStartNode: String = ""
    @State private var hglEndNode: String = ""

    private var needsTimePeriod: Bool {
        switch graphType {
        case .profilePlot, .contourPlot, .frequencyPlot, .hglProfile:
            return true
        case .timeSeries, .systemFlow:
            return false
        }
    }

    private var needsItemList: Bool {
        graphType == .timeSeries || graphType == .profilePlot
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Text("Graph Selection — \(graphType.rawValue)")
                    .font(.headline)
                Spacer()
                Button("Export PNG...") { exportCurrentGraphPNG() }
                    .disabled(!hasGraphData)
                Button("Export CSV...") { exportCurrentGraphCSV() }
                    .disabled(!hasGraphData)
                Button("Close") { dismiss() }
                    .keyboardShortcut(.cancelAction)
            }
            .padding()
            Divider()

            HStack(spacing: 0) {
                // Left: Classic EPANET 2.2 Graph Selection Controls
                ScrollView {
                    VStack(alignment: .leading, spacing: 10) {
                        Text("Graph Type").font(.caption).foregroundStyle(.secondary)
                        Picker("", selection: $graphType) {
                            ForEach(availableGraphTypes) { t in Text(t.rawValue).tag(t) }
                        }
                        .pickerStyle(.radioGroup)
                        .labelsHidden()
                        .onChange(of: graphType) { _, newType in
                            if (newType == .profilePlot || newType == .contourPlot) && !objectIsNodes {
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

                            timePeriodPickerSection
                        } else if graphType != .systemFlow {
                            Divider()
                            Text("Object Type").font(.caption).foregroundStyle(.secondary)
                            Picker("", selection: $objectIsNodes) {
                                Text("Nodes").tag(true)
                                Text("Links").tag(false)
                            }
                            .pickerStyle(.segmented)
                            .disabled(graphType == .profilePlot || graphType == .contourPlot)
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

                            timePeriodPickerSection

                            if needsItemList {
                                Divider()
                                Text(objectIsNodes ? "Nodes to Graph" : "Links to Graph")
                                    .font(.caption).foregroundStyle(.secondary)

                                Picker("", selection: $pickerCandidate) {
                                    ForEach(availableIDs, id: \.self) { id in Text(id).tag(id) }
                                }
                                .labelsHidden()

                                HStack(alignment: .top, spacing: 6) {
                                    List(selection: $highlightedID) {
                                        ForEach(selectedIDs, id: \.self) { id in
                                            Text(id)
                                                .font(.system(size: 12, design: .monospaced))
                                                .tag(id)
                                        }
                                    }
                                    .listStyle(.bordered)
                                    .frame(minHeight: 135, maxHeight: 160)

                                    VStack(spacing: 5) {
                                        Button("Add") {
                                            if !pickerCandidate.isEmpty && !selectedIDs.contains(pickerCandidate) {
                                                selectedIDs.append(pickerCandidate)
                                                highlightedID = pickerCandidate
                                            }
                                        }
                                        .frame(width: 78)

                                        Button("Delete") {
                                            if let target = highlightedID {
                                                selectedIDs.removeAll { $0 == target }
                                                highlightedID = selectedIDs.first
                                            }
                                        }
                                        .frame(width: 78)
                                        .disabled(highlightedID == nil)

                                        Button("Move Up") {
                                            moveHighlighted(by: -1)
                                        }
                                        .frame(width: 78)
                                        .disabled(!canMoveHighlighted(by: -1))

                                        Button("Move Down") {
                                            moveHighlighted(by: 1)
                                        }
                                        .frame(width: 78)
                                        .disabled(!canMoveHighlighted(by: 1))
                                    }
                                    .controlSize(.small)
                                }
                            } else if graphType == .contourPlot {
                                Text("Interpolates the selected node parameter across all network coordinates at the chosen Time Period.")
                                    .font(.caption2)
                                    .foregroundStyle(.secondary)
                            } else if graphType == .frequencyPlot {
                                Text("Plots cumulative percentage of all \(objectIsNodes ? "nodes" : "links") with values less than or equal to each level.")
                                    .font(.caption2)
                                    .foregroundStyle(.secondary)
                            }
                        }
                        Spacer(minLength: 4)
                    }
                    .padding(12)
                }
                .frame(width: 265)
                .background(Color(nsColor: .controlBackgroundColor))

                Divider()

                // Right: Native Swift Charts & Contour Viewport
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
        .frame(width: 1040, height: 680)
        .onAppear {
            selectedPeriod = state.currentPeriod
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
                highlightedID = selectedIDs.first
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
            highlightedID = selectedIDs.first
            pickerCandidate = availableIDs.first ?? ""
        }
    }

    @ViewBuilder
    private var timePeriodPickerSection: some View {
        Text("Time Period").font(.caption).foregroundStyle(.secondary)
        if state.engineMode == .swmm, let sres = state.swmmResults, sres.succeeded, sres.periodCount > 0 {
            Picker("", selection: $selectedPeriod) {
                ForEach(0..<sres.periodCount, id: \.self) { p in
                    Text(sres.formattedTime(at: p)).tag(p)
                }
            }
            .labelsHidden()
            .disabled(!needsTimePeriod)
        } else if state.engineMode == .epanet, let res = state.results, res.succeeded, res.periodCount > 0 {
            Picker("", selection: $selectedPeriod) {
                ForEach(0..<res.periodCount, id: \.self) { p in
                    Text("\(res.formattedTime(at: p)) hrs").tag(p)
                }
            }
            .labelsHidden()
            .disabled(!needsTimePeriod)
        } else {
            Text("Run analysis first")
                .font(.caption2)
                .foregroundStyle(.secondary)
        }
    }

    private func canMoveHighlighted(by delta: Int) -> Bool {
        guard let target = highlightedID, let idx = selectedIDs.firstIndex(of: target) else { return false }
        let dest = idx + delta
        return dest >= 0 && dest < selectedIDs.count
    }

    private func moveHighlighted(by delta: Int) {
        guard let target = highlightedID, let idx = selectedIDs.firstIndex(of: target) else { return }
        let dest = idx + delta
        guard dest >= 0 && dest < selectedIDs.count else { return }
        selectedIDs.swapAt(idx, dest)
    }

    private var availableGraphTypes: [GraphTypeChoice] {
        if state.engineMode == .swmm {
            return [.timeSeries, .profilePlot, .contourPlot, .frequencyPlot, .hglProfile]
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
                period: selectedPeriod,
                from: hglStartNode,
                to: hglEndNode
            )
            : tracer.shortestPathProfile(
                model: state.model,
                results: state.results,
                period: selectedPeriod,
                from: hglStartNode,
                to: hglEndNode
            )

        if let path, !path.points.isEmpty {
            if state.engineMode == .swmm {
                let pCount = state.swmmResults?.succeeded == true ? (state.swmmResults?.periodCount ?? 0) : 0
                let timeLabel = (state.swmmResults?.succeeded == true && pCount > 0)
                    ? (state.swmmResults?.formattedTime(at: min(selectedPeriod, pCount - 1)) ?? "0:00")
                    : "Unsimulated"
                let surface2DWSE: [Double?] = {
                    guard !state.swmmModel.surfaceMesh.isEmpty else { return [] }
                    let preview = state.swmmModel.surfaceMesh.evaluatePreview(
                        model: state.swmmModel,
                        results: state.swmmResults,
                        period: selectedPeriod
                    )
                    return path.points.map { pt in
                        guard let coord = state.swmmModel.nodeCoordinate(pt.nodeID),
                              let sample = preview.sampleWaterSurface(at: coord) else { return nil }
                        return sample.wse
                    }
                }()
                SWMMMultiTrackProfileView(
                    path: path,
                    flowUnits: state.swmmModel.options.flowUnits,
                    periodCount: pCount,
                    formattedTime: timeLabel,
                    selectedPeriod: $selectedPeriod,
                    surface2DWSE: surface2DWSE
                )
            } else {
                let lenUnit = state.model.hydraulics.flowUnits.lengthLabel
                let elevUnit = state.model.hydraulics.flowUnits.headLabel

                let seriesPts: [ChartPoint] = {
                    var arr: [ChartPoint] = []
                    for pt in path.points {
                        arr.append(ChartPoint(series: "Ground Elevation", x: pt.distance, xLabel: pt.nodeID, y: pt.elevation))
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
    private func frequencyPlotView(title: String, xLabel: String, values: [Double], accent: Color) -> some View {
        let sorted = values.filter(\.isFinite).sorted()
        if sorted.isEmpty {
            ContentUnavailableView("No Values Available", systemImage: "chart.bar.xaxis", description: Text("No numeric data found for the selected parameter and time period."))
        } else {
            let n = sorted.count
            let mean = sorted.reduce(0, +) / Double(n)
            let median = sorted[n / 2]
            let pts: [ChartPoint] = sorted.enumerated().map { (i, v) in
                let pct = n == 1 ? 100.0 : (Double(i) / Double(n - 1)) * 100.0
                return ChartPoint(series: "Cumulative %", x: v, xLabel: String(format: "%.2f", v), y: pct)
            }
            VStack(alignment: .leading, spacing: 6) {
                HStack {
                    Text(title).font(.headline)
                    Spacer()
                    Text(String(format: "N=%d  •  Min %.2f  •  Med %.2f  •  Avg %.2f  •  Max %.2f", n, sorted.first!, median, mean, sorted.last!))
                        .font(.system(size: 11, design: .monospaced))
                        .foregroundStyle(.secondary)
                }
                Chart(pts) { pt in
                    AreaMark(x: .value(xLabel, pt.x), y: .value("Percent Less Than (%)", pt.y))
                        .foregroundStyle(accent.opacity(0.18))
                    LineMark(x: .value(xLabel, pt.x), y: .value("Percent Less Than (%)", pt.y))
                        .foregroundStyle(accent)
                        .lineStyle(StrokeStyle(lineWidth: 2.2))
                    PointMark(x: .value(xLabel, pt.x), y: .value("Percent Less Than (%)", pt.y))
                        .foregroundStyle(accent)
                        .symbolSize(18)
                }
                .chartYScale(domain: 0...100)
                .chartXAxisLabel(xLabel)
                .chartYAxisLabel("Percent Less Than (%)")
            }
        }
    }

    @ViewBuilder
    private func swmmChartView(results sres: SWMMSimulationResults) -> some View {
        let p = min(selectedPeriod, max(0, sres.periodCount - 1))
        let ids = selectedIDs.isEmpty ? Array((objectIsNodes ? sres.nodeIDs : sres.linkIDs).prefix(3)) : selectedIDs

        switch graphType {
        case .profilePlot:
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

        case .contourPlot:
            let unit = swmmNodeParam.unit(flowUnits: sres.flowUnits)
            let samples: [ContourSample] = sres.nodeIDs.compactMap { id in
                guard let coord = state.swmmModel.nodeCoordinate(id),
                      let val = sres.nodeValue(id: id, parameter: swmmNodeParam, period: p) else { return nil }
                return ContourSample(id: id, x: coord.x, y: coord.y, value: val)
            }
            let polys = state.swmmModel.allLinkIDs.map { state.swmmModel.polyline(for: $0) }
            ContourPlotCanvasView(
                title: "SWMM \(swmmNodeParam.rawValue) Contour Plot",
                subtitle: "Time: \(sres.formattedTime(at: p)) • IDW Spatial Interpolation",
                unitLabel: unit,
                samples: samples,
                polylines: polys
            )

        case .frequencyPlot:
            let vals: [Double] = objectIsNodes
                ? sres.nodeIDs.compactMap { sres.nodeValue(id: $0, parameter: swmmNodeParam, period: p) }
                : sres.linkIDs.compactMap { sres.linkValue(id: $0, parameter: swmmLinkParam, period: p) }
            let xLabel = objectIsNodes
                ? "\(swmmNodeParam.rawValue) (\(swmmNodeParam.unit(flowUnits: sres.flowUnits)))"
                : "\(swmmLinkParam.rawValue) (\(swmmLinkParam.unit(flowUnits: sres.flowUnits)))"
            frequencyPlotView(
                title: "SWMM \(objectIsNodes ? swmmNodeParam.rawValue : swmmLinkParam.rawValue) Frequency at \(sres.formattedTime(at: p))",
                xLabel: xLabel,
                values: vals,
                accent: .teal
            )

        default:
            let yLabel = objectIsNodes
                ? "\(swmmNodeParam.rawValue) (\(swmmNodeParam.unit(flowUnits: sres.flowUnits)))"
                : "\(swmmLinkParam.rawValue) (\(swmmLinkParam.unit(flowUnits: sres.flowUnits)))"
            let pts: [ChartPoint] = {
                var arr: [ChartPoint] = []
                for id in ids {
                    for tp in 0..<sres.periodCount {
                        let hrs = Double(tp * sres.reportStepSeconds) / 3600.0
                        if objectIsNodes {
                            if let v = sres.nodeValue(id: id, parameter: swmmNodeParam, period: tp) {
                                arr.append(ChartPoint(series: "Node \(id)", x: hrs, xLabel: id, y: v))
                            }
                        } else {
                            if let v = sres.linkValue(id: id, parameter: swmmLinkParam, period: tp) {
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
        highlightedID = selectedIDs.first
        pickerCandidate = availableIDs.first ?? ""
    }

    @ViewBuilder
    private func chartView(results res: SimulationResults) -> some View {
        let u = state.model.hydraulics.flowUnits
        let p = min(selectedPeriod, max(0, res.periodCount - 1))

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
            let pts = buildProfilePoints(res, period: p)
            let yLabel = "\(nodeParam.rawValue) (\(nodeParam.unit(flowUnits: u, quality: state.model.quality)))"
            VStack(alignment: .leading, spacing: 6) {
                Text("\(nodeParam.rawValue) Profile at \(res.formattedTime(at: p)) hrs")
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

        case .contourPlot:
            let unit = nodeParam.unit(flowUnits: u, quality: state.model.quality)
            let samples: [ContourSample] = res.nodeIDs.compactMap { id in
                guard let coord = state.model.nodeCoordinate(id),
                      let val = res.nodeValue(id: id, parameter: nodeParam, period: p, model: state.model) else { return nil }
                return ContourSample(id: id, x: coord.x, y: coord.y, value: val)
            }
            let polys = state.model.allLinkIDs.map { state.model.polyline(for: $0) }
            ContourPlotCanvasView(
                title: "\(nodeParam.rawValue) Contour Plot",
                subtitle: "Time: \(res.formattedTime(at: p)) hrs • IDW Spatial Interpolation",
                unitLabel: unit,
                samples: samples,
                polylines: polys
            )

        case .frequencyPlot:
            let vals: [Double] = objectIsNodes
                ? res.nodeIDs.compactMap { res.nodeValue(id: $0, parameter: nodeParam, period: p, model: state.model) }
                : res.linkIDs.compactMap { res.linkValue(id: $0, parameter: linkParam, period: p, model: state.model) }
            let xLabel = objectIsNodes
                ? "\(nodeParam.rawValue) (\(nodeParam.unit(flowUnits: u, quality: state.model.quality)))"
                : "\(linkParam.rawValue) (\(linkParam.unit(flowUnits: u, quality: state.model.quality)))"
            frequencyPlotView(
                title: "\(objectIsNodes ? nodeParam.rawValue : linkParam.rawValue) Frequency Distribution at \(res.formattedTime(at: p)) hrs",
                xLabel: xLabel,
                values: vals,
                accent: .accentColor
            )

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

    private func buildProfilePoints(_ res: SimulationResults, period: Int) -> [ChartPoint] {
        var pts: [ChartPoint] = []
        let ids = selectedIDs.isEmpty ? state.model.allNodeIDs : selectedIDs
        for (i, id) in ids.enumerated() {
            let v = res.nodeValue(id: id, parameter: nodeParam, period: period, model: state.model) ?? 0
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

    private var hasGraphData: Bool {
        if graphType == .hglProfile { return !hglStartNode.isEmpty && !hglEndNode.isEmpty }
        if state.engineMode == .swmm { return state.swmmResults?.succeeded == true }
        return state.results?.succeeded == true
    }

    private func exportCurrentGraphPNG() {
        let slug = graphType.rawValue.lowercased().replacingOccurrences(of: " ", with: "_")
        let viewToRender = Group {
            if graphType == .hglProfile {
                hglProfileChartView()
            } else if state.engineMode == .swmm, let sres = state.swmmResults, sres.succeeded {
                swmmChartView(results: sres)
            } else if let res = state.results, res.succeeded {
                chartView(results: res)
            } else {
                EmptyView()
            }
        }
        ReportExportHelper.saveViewAsPNG(viewToRender, size: CGSize(width: 960, height: 600), defaultName: "uyuflow_\(slug).png")
    }

    private func exportCurrentGraphCSV() {
        let slug = graphType.rawValue.lowercased().replacingOccurrences(of: " ", with: "_")
        var lines: [String] = []

        if graphType == .hglProfile {
            let tracer = NetworkTracer()
            let path: HGLProfilePath? = (state.engineMode == .swmm)
                ? tracer.shortestPathProfile(swmmModel: state.swmmModel, results: state.swmmResults, period: selectedPeriod, from: hglStartNode, to: hglEndNode)
                : tracer.shortestPathProfile(model: state.model, results: state.results, period: selectedPeriod, from: hglStartNode, to: hglEndNode)
            let pollCols = path?.pollutantNames ?? []
            let pollHeader = pollCols.isEmpty ? "" : "," + pollCols.joined(separator: ",")
            lines.append("NodeID,Distance,Elevation,PipeCrown,GroundRim,HGL,EGL,LateralInflow,TotalInflow,Flooding\(pollHeader)")
            for pt in path?.points ?? [] {
                let pc = pt.pipeCrownElevation.map { String(format: "%.4f", $0) } ?? ""
                let rim = pt.crownElevation.map { String(format: "%.4f", $0) } ?? ""
                let hgl = pt.hgl.map { String(format: "%.4f", $0) } ?? ""
                let egl = pt.egl.map { String(format: "%.4f", $0) } ?? ""
                let lat = pt.lateralInflow.map { String(format: "%.4f", $0) } ?? ""
                let tot = pt.totalInflow.map { String(format: "%.4f", $0) } ?? ""
                let fld = pt.flooding.map { String(format: "%.4f", $0) } ?? ""
                let pVals = pollCols.map { name in String(format: "%.4f", pt.pollutantValues[name] ?? 0.0) }
                let pSuffix = pVals.isEmpty ? "" : "," + pVals.joined(separator: ",")
                lines.append(String(format: "\"%@\",%.4f,%.4f,%@,%@,%@,%@,%@,%@,%@%@", pt.nodeID, pt.distance, pt.elevation, pc, rim, hgl, egl, lat, tot, fld, pSuffix))
            }
        } else if state.engineMode == .swmm, let sres = state.swmmResults, sres.succeeded {
            let p = min(selectedPeriod, max(0, sres.periodCount - 1))
            let ids = selectedIDs.isEmpty ? Array((objectIsNodes ? sres.nodeIDs : sres.linkIDs).prefix(3)) : selectedIDs
            switch graphType {
            case .profilePlot:
                lines.append("NodeID,\(swmmNodeParam.rawValue)")
                for id in ids {
                    let v = sres.nodeValue(id: id, parameter: swmmNodeParam, period: p) ?? 0
                    lines.append(String(format: "\"%@\",%.4f", id, v))
                }
            case .contourPlot:
                lines.append("NodeID,X,Y,\(swmmNodeParam.rawValue)")
                for id in sres.nodeIDs {
                    if let c = state.swmmModel.nodeCoordinate(id), let v = sres.nodeValue(id: id, parameter: swmmNodeParam, period: p) {
                        lines.append(String(format: "\"%@\",%.4f,%.4f,%.4f", id, c.x, c.y, v))
                    }
                }
            case .frequencyPlot:
                let vals = (objectIsNodes ? sres.nodeIDs.compactMap { sres.nodeValue(id: $0, parameter: swmmNodeParam, period: p) } : sres.linkIDs.compactMap { sres.linkValue(id: $0, parameter: swmmLinkParam, period: p) }).filter(\.isFinite).sorted()
                lines.append("Value,CumulativePercent")
                for (i, v) in vals.enumerated() {
                    let pct = vals.count <= 1 ? 100.0 : Double(i) / Double(vals.count - 1) * 100.0
                    lines.append(String(format: "%.4f,%.2f", v, pct))
                }
            default:
                lines.append("Series,TimeHours,Value")
                for id in ids {
                    for tp in 0..<sres.periodCount {
                        let hrs = Double(tp * sres.reportStepSeconds) / 3600.0
                        let v = objectIsNodes ? sres.nodeValue(id: id, parameter: swmmNodeParam, period: tp) : sres.linkValue(id: id, parameter: swmmLinkParam, period: tp)
                        if let v { lines.append(String(format: "\"%@\",%.4f,%.4f", id, hrs, v)) }
                    }
                }
            }
        } else if let res = state.results, res.succeeded {
            let p = min(selectedPeriod, max(0, res.periodCount - 1))
            switch graphType {
            case .timeSeries:
                lines.append("Series,TimeHours,Value")
                for pt in buildTimeSeriesPoints(res) {
                    lines.append(String(format: "\"%@\",%.4f,%.4f", pt.series, pt.x, pt.y))
                }
            case .profilePlot:
                lines.append("NodeID,\(nodeParam.rawValue)")
                for pt in buildProfilePoints(res, period: p) {
                    lines.append(String(format: "\"%@\",%.4f", pt.xLabel, pt.y))
                }
            case .contourPlot:
                lines.append("NodeID,X,Y,\(nodeParam.rawValue)")
                for id in res.nodeIDs {
                    if let c = state.model.nodeCoordinate(id), let v = res.nodeValue(id: id, parameter: nodeParam, period: p, model: state.model) {
                        lines.append(String(format: "\"%@\",%.4f,%.4f,%.4f", id, c.x, c.y, v))
                    }
                }
            case .frequencyPlot:
                let vals = (objectIsNodes ? res.nodeIDs.compactMap { res.nodeValue(id: $0, parameter: nodeParam, period: p, model: state.model) } : res.linkIDs.compactMap { res.linkValue(id: $0, parameter: linkParam, period: p, model: state.model) }).filter(\.isFinite).sorted()
                lines.append("Value,CumulativePercent")
                for (i, v) in vals.enumerated() {
                    let pct = vals.count <= 1 ? 100.0 : Double(i) / Double(vals.count - 1) * 100.0
                    lines.append(String(format: "%.4f,%.2f", v, pct))
                }
            case .systemFlow:
                lines.append("Series,TimeHours,Flow")
                for pt in buildSystemFlowPoints(res) {
                    lines.append(String(format: "\"%@\",%.4f,%.4f", pt.series, pt.x, pt.y))
                }
            case .hglProfile:
                break
            }
        }

        guard lines.count > 1 else { return }
        ReportExportHelper.saveCSV(lines.joined(separator: "\n"), defaultName: "uyuflow_\(slug).csv")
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
    let reactionRate: Double
    let quality: Double
    let status: String
}

private struct SeriesTableRow: Identifiable {
    let id: Int
    let timeText: String
    let v1: Double
    let v2: Double
    let v3: Double
    let v4: Double
    var v5: Double = 0
    var v6: Double = 0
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
                                reactionRate: 0,
                                quality: 0,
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
                        TableColumn("Elevation (\(u.headLabel))") { r in Text(fmt2(r.elevation)).monospacedDigit() }
                        TableColumn("Demand (\(u.flowLabel))") { r in Text(fmt2(r.demand)).monospacedDigit() }
                        TableColumn("Head (\(u.headLabel))") { r in Text(fmt2(r.head)).monospacedDigit() }
                        TableColumn("Pressure (\(u.pressureLabel))") { r in Text(fmt2(r.pressure)).monospacedDigit() }
                        TableColumn(qualityColumnTitle) { r in Text(fmt2(r.quality)).monospacedDigit() }
                    }

                case .networkLinks:
                    let rows = buildLinkRows(res)
                    Table(rows) {
                        Group {
                            TableColumn("Link ID") { (r: LinkTableRow) in Text(r.id).font(.system(.body, design: .monospaced)) }
                            TableColumn("Type") { (r: LinkTableRow) in Text(r.type) }
                            TableColumn("Length (\(u.lengthLabel))") { (r: LinkTableRow) in Text(String(format: "%.1f", r.length)).monospacedDigit() }
                            TableColumn("Diam (\(u.diameterLabel))") { (r: LinkTableRow) in Text(String(format: "%.1f", r.diameter)).monospacedDigit() }
                            TableColumn("Flow (\(u.flowLabel))") { (r: LinkTableRow) in Text(fmt2(r.flow)).monospacedDigit() }
                            TableColumn("Velocity (\(u.velocityLabel))") { (r: LinkTableRow) in Text(fmt2(r.velocity)).monospacedDigit() }
                        }
                        Group {
                            TableColumn("Unit HL (\(u.unitHeadlossLabel))") { (r: LinkTableRow) in Text(fmt2(r.unitHeadloss)).monospacedDigit() }
                            TableColumn("Friction Factor") { (r: LinkTableRow) in Text(fmt3(r.frictionFactor)).monospacedDigit() }
                            TableColumn(reactionRateColumnTitle) { (r: LinkTableRow) in Text(fmt2(r.reactionRate)).monospacedDigit() }
                            TableColumn(qualityColumnTitle) { (r: LinkTableRow) in Text(fmt2(r.quality)).monospacedDigit() }
                            TableColumn("Status") { (r: LinkTableRow) in Text(r.status) }
                        }
                    }

                case .timeSeriesNode:
                    let rows = buildNodeSeriesRows(res)
                    Table(rows) {
                        TableColumn("Time") { r in Text(r.timeText).font(.system(.body, design: .monospaced)) }
                        TableColumn("Demand (\(u.flowLabel))") { r in Text(fmt2(r.v1)).monospacedDigit() }
                        TableColumn("Head (\(u.headLabel))") { r in Text(fmt2(r.v2)).monospacedDigit() }
                        TableColumn("Pressure (\(u.pressureLabel))") { r in Text(fmt2(r.v3)).monospacedDigit() }
                        TableColumn(qualityColumnTitle) { r in Text(fmt2(r.v4)).monospacedDigit() }
                    }

                case .timeSeriesLink:
                    let rows = buildLinkSeriesRows(res)
                    Table(rows) {
                        TableColumn("Time") { r in Text(r.timeText).font(.system(.body, design: .monospaced)) }
                        TableColumn("Flow (\(u.flowLabel))") { r in Text(fmt2(r.v1)).monospacedDigit() }
                        TableColumn("Velocity (\(u.velocityLabel))") { r in Text(fmt2(r.v2)).monospacedDigit() }
                        TableColumn("Unit HL (\(u.unitHeadlossLabel))") { r in Text(fmt2(r.v3)).monospacedDigit() }
                        TableColumn("Friction Factor") { r in Text(fmt3(r.v4)).monospacedDigit() }
                        TableColumn(reactionRateColumnTitle) { r in Text(fmt2(r.v5)).monospacedDigit() }
                        TableColumn(qualityColumnTitle) { r in Text(fmt2(r.v6)).monospacedDigit() }
                    }
                }
            } else {
                ContentUnavailableView("Run Analysis First", systemImage: "tablecells", description: Text("Press ⌘R to simulate hydraulics before inspecting result tables."))
            }
        }
        .frame(width: 1120, height: 580)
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

    private func fmt2(_ v: Double) -> String {
        let clean = abs(v) < 0.005 ? 0.0 : v
        return String(format: "%.2f", clean)
    }

    private func fmt3(_ v: Double) -> String {
        let clean = abs(v) < 0.0005 ? 0.0 : v
        return String(format: "%.3f", clean)
    }

    private var qualityColumnTitle: String {
        switch state.model.quality.analysisType {
        case .age: return "Age (hrs)"
        case .trace: return "Trace (%)"
        case .chemical:
            let name = state.model.quality.chemicalName.trimmingCharacters(in: .whitespacesAndNewlines)
            let label = name.isEmpty ? "Chemical" : name
            return "\(label) (\(state.model.quality.chemicalUnits))"
        case .none: return "Quality"
        }
    }

    private var reactionRateColumnTitle: String {
        "Reaction Rate (\(state.model.quality.chemicalUnits)/d)"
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
                reactionRate: res.linkValue(id: id, parameter: .reactionRate, period: p, model: state.model) ?? 0,
                quality: res.linkValue(id: id, parameter: .quality, period: p, model: state.model) ?? 0,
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
                v4: res.linkValue(id: targetID, parameter: .frictionFactor, period: p, model: state.model) ?? 0,
                v5: res.linkValue(id: targetID, parameter: .reactionRate, period: p, model: state.model) ?? 0,
                v6: res.linkValue(id: targetID, parameter: .quality, period: p, model: state.model) ?? 0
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
                Button("Export CSV...") { exportResilienceCSV() }
                    .disabled(sweepItems.isEmpty && (state.results?.succeeded != true))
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

    private func exportResilienceCSV() {
        let u = state.model.hydraulics.flowUnits
        var lines: [String] = []
        if let res = state.results, res.succeeded {
            let s = ResilienceAnalyzer().summarize(
                model: state.model,
                results: res,
                period: state.currentPeriod,
                minPressureThreshold: minPressure,
                maxVelocityThreshold: maxVelocity
            )
            lines.append("Metric,Value")
            lines.append(String(format: "Todini Index,%.4f", s.todiniIndex))
            lines.append(String(format: "Water Service Availability (%%),%.2f", s.waterServiceAvailability * 100))
            lines.append(String(format: "Min Pressure (\(u.pressureLabel)),%.3f", s.minPressure))
            lines.append("Deficient Nodes,\(s.lowPressureNodeCount)")
            lines.append("High-Velocity Pipes,\(s.highVelocityPipeCount)")
            lines.append("")
        }
        if !sweepItems.isEmpty {
            lines.append("Pipe ID,Worst Min Pressure (\(u.pressureLabel)),Max Pressure Drop,Deficient Nodes,Worst WSA (%)")
            for item in sweepItems {
                let pStr = item.minPressureDuringBreak < -500 ? "Disconnected" : String(format: "%.3f", item.minPressureDuringBreak)
                let dStr = item.pressureDrop > 500 ? "Critical" : String(format: "%.3f", item.pressureDrop)
                lines.append(String(format: "\"%@\",%@,%@,%d,%.2f", item.pipeID, pStr, dStr, item.deficientNodes, item.serviceAvailability * 100))
            }
        }
        guard !lines.isEmpty else { return }
        ReportExportHelper.saveCSV(lines.joined(separator: "\n"), defaultName: "resilience_criticality.csv")
    }
}
