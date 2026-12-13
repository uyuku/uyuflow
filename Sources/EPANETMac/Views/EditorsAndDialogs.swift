import SwiftUI
import Charts
import AppKit
import UniformTypeIdentifiers
import EPANETCore

// MARK: - Project -> Analysis Options (Exact 5 EPANET Tabs)

struct AnalysisOptionsSheet: View {
    @ObservedObject var state: AppState
    @Environment(\.dismiss) private var dismiss
    @State private var selectedTab: Int

    init(state: AppState, initialTab: Int) {
        self.state = state
        self._selectedTab = State(initialValue: initialTab)
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Text("Analysis Options").font(.headline)
                Spacer()
                Button("Run Analysis") {
                    dismiss()
                    state.runAnalysis(showPopup: true)
                }
                .buttonStyle(.borderedProminent)
                Button("Done") { dismiss() }
                    .keyboardShortcut(.cancelAction)
            }
            .padding()
            Divider()

            TabView(selection: $selectedTab) {
                hydraulicsTab.tabItem { Text("Hydraulics") }.tag(0)
                qualityTab.tabItem { Text("Quality") }.tag(1)
                reactionsTab.tabItem { Text("Reactions") }.tag(2)
                timesTab.tabItem { Text("Times") }.tag(3)
                energyTab.tabItem { Text("Energy") }.tag(4)
            }
            .padding()
        }
        .frame(width: 560, height: 520)
    }

    private var hydraulicsTab: some View {
        Form {
            Picker("Flow Units", selection: binding(\.hydraulics.flowUnits)) {
                ForEach(FlowUnit.allCases) { u in Text("\(u.rawValue) (\(u.flowLabel))").tag(u) }
            }
            Picker("Headloss Formula", selection: binding(\.hydraulics.headlossFormula)) {
                ForEach(HeadlossFormula.allCases) { h in Text(h.displayName).tag(h) }
            }
            TextField("Specific Gravity", value: binding(\.hydraulics.specificGravity), format: .number)
            TextField("Relative Viscosity", value: binding(\.hydraulics.relativeViscosity), format: .number)
            TextField("Maximum Trials", value: binding(\.hydraulics.maxTrials), format: .number)
            TextField("Accuracy", value: binding(\.hydraulics.accuracy), format: .number)
            TextField("If Unbalanced", text: binding(\.hydraulics.unbalanced))
            TextField("Default Pattern", text: binding(\.hydraulics.defaultPattern))
            TextField("Demand Multiplier", value: binding(\.hydraulics.demandMultiplier), format: .number)
            TextField("Emitter Exponent", value: binding(\.hydraulics.emitterExponent), format: .number)
            Divider()
            Picker("Demand Model", selection: binding(\.hydraulics.demandModel)) {
                ForEach(DemandModelType.allCases) { d in Text(d.displayName).tag(d) }
            }
            if state.model.hydraulics.demandModel == .pda {
                TextField("Minimum Pressure", value: binding(\.hydraulics.minimumPressure), format: .number)
                TextField("Required Pressure", value: binding(\.hydraulics.requiredPressure), format: .number)
                TextField("Pressure Exponent", value: binding(\.hydraulics.pressureExponent), format: .number)
            }
        }
        .formStyle(.grouped)
    }

    private var qualityTab: some View {
        Form {
            Picker("Parameter", selection: binding(\.quality.analysisType)) {
                ForEach(QualityAnalysisType.allCases) { q in Text(q.rawValue).tag(q) }
            }
            if state.model.quality.analysisType == .chemical {
                TextField("Chemical Name", text: binding(\.quality.chemicalName))
                TextField("Mass Units", text: binding(\.quality.chemicalUnits))
            }
            if state.model.quality.analysisType == .trace {
                TextField("Trace Node ID", text: binding(\.quality.traceNode))
            }
            TextField("Relative Diffusivity", value: binding(\.quality.relativeDiffusivity), format: .number)
            TextField("Quality Tolerance", value: binding(\.quality.tolerance), format: .number)
        }
        .formStyle(.grouped)
    }

    private var reactionsTab: some View {
        Form {
            TextField("Bulk Reaction Order", value: binding(\.reactions.bulkOrder), format: .number)
            TextField("Wall Reaction Order", value: binding(\.reactions.wallOrder), format: .number)
            TextField("Tank Reaction Order", value: binding(\.reactions.tankOrder), format: .number)
            TextField("Global Bulk Coeff.", value: binding(\.reactions.globalBulk), format: .number)
            TextField("Global Wall Coeff.", value: binding(\.reactions.globalWall), format: .number)
            TextField("Limiting Concentration", value: binding(\.reactions.limitingPotential), format: .number)
            TextField("Wall Coeff. Correlation", value: binding(\.reactions.roughnessCorrelation), format: .number)
        }
        .formStyle(.grouped)
    }

    private var timesTab: some View {
        Form {
            TextField("Total Duration (hrs:min)", text: binding(\.times.duration))
            TextField("Hydraulic Time Step", text: binding(\.times.hydraulicTimestep))
            TextField("Quality Time Step", text: binding(\.times.qualityTimestep))
            TextField("Pattern Time Step", text: binding(\.times.patternTimestep))
            TextField("Pattern Start Time", text: binding(\.times.patternStart))
            TextField("Reporting Time Step", text: binding(\.times.reportTimestep))
            TextField("Report Start Time", text: binding(\.times.reportStart))
            TextField("Clock Start Time", text: binding(\.times.startClocktime))
            Picker("Statistic", selection: binding(\.times.statistic)) {
                ForEach(ReportStatistic.allCases) { s in Text(s.rawValue).tag(s) }
            }
        }
        .formStyle(.grouped)
    }

    private var energyTab: some View {
        Form {
            TextField("Pump Efficiency (%)", value: binding(\.energy.globalEfficiency), format: .number)
            TextField("Energy Price / kWh", value: binding(\.energy.globalPrice), format: .number)
            TextField("Price Pattern", text: binding(\.energy.pricePattern))
            TextField("Demand Charge / kW", value: binding(\.energy.demandCharge), format: .number)
        }
        .formStyle(.grouped)
    }

    private func binding<T>(_ kp: WritableKeyPath<NetworkModel, T>) -> Binding<T> {
        Binding(
            get: { state.model[keyPath: kp] },
            set: { newVal in state.mutateModel { $0[keyPath: kp] = newVal } }
        )
    }
}

// MARK: - Project -> Defaults (Exact 3 EPANET Tabs)

struct ProjectDefaultsSheet: View {
    @ObservedObject var state: AppState
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Text("Project Defaults").font(.headline)
                Spacer()
                Button("Done") { dismiss() }.keyboardShortcut(.cancelAction)
            }
            .padding()
            Divider()
            TabView {
                Form {
                    TextField("Junction Prefix", text: $state.model.defaults.junctionPrefix)
                    TextField("Reservoir Prefix", text: $state.model.defaults.reservoirPrefix)
                    TextField("Tank Prefix", text: $state.model.defaults.tankPrefix)
                    TextField("Pipe Prefix", text: $state.model.defaults.pipePrefix)
                    TextField("Pump Prefix", text: $state.model.defaults.pumpPrefix)
                    TextField("Valve Prefix", text: $state.model.defaults.valvePrefix)
                    TextField("ID Increment", value: $state.model.defaults.idIncrement, format: .number)
                }
                .formStyle(.grouped)
                .tabItem { Text("ID Labels") }

                Form {
                    TextField("Node Elevation", value: $state.model.defaults.nodeElevation, format: .number)
                    TextField("Tank Diameter", value: $state.model.defaults.tankDiameter, format: .number)
                    TextField("Tank Height", value: $state.model.defaults.tankHeight, format: .number)
                    TextField("Pipe Length", value: $state.model.defaults.pipeLength, format: .number)
                    Toggle("Auto-Length", isOn: $state.model.defaults.autoLength)
                    TextField("Pipe Diameter", value: $state.model.defaults.pipeDiameter, format: .number)
                    TextField("Pipe Roughness", value: $state.model.defaults.pipeRoughness, format: .number)
                }
                .formStyle(.grouped)
                .tabItem { Text("Properties") }

                Form {
                    Picker("Default Flow Units", selection: $state.model.defaults.flowUnits) {
                        ForEach(FlowUnit.allCases) { u in Text(u.rawValue).tag(u) }
                    }
                    Picker("Default Headloss Formula", selection: $state.model.defaults.headlossFormula) {
                        ForEach(HeadlossFormula.allCases) { h in Text(h.displayName).tag(h) }
                    }
                    Button("Apply Units & Headloss to Current Project") {
                        state.mutateModel { m in
                            m.hydraulics.flowUnits = m.defaults.flowUnits
                            m.hydraulics.headlossFormula = m.defaults.headlossFormula
                        }
                    }
                }
                .formStyle(.grouped)
                .tabItem { Text("Hydraulics") }
            }
            .padding()
        }
        .frame(width: 480, height: 460)
    }
}

// MARK: - Project -> Summary

struct ProjectSummarySheet: View {
    @ObservedObject var state: AppState
    @Environment(\.dismiss) private var dismiss
    @State private var titleText: String = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("Project Summary").font(.headline)
                Spacer()
                Button("Save & Close") {
                    let lines = titleText.components(separatedBy: .newlines).filter { !$0.trimmingCharacters(in: .whitespaces).isEmpty }
                    if state.engineMode == .swmm {
                        state.mutateSWMM { $0.title = lines }
                    } else {
                        state.mutateModel { $0.title = lines }
                    }
                    dismiss()
                }
                .buttonStyle(.borderedProminent)
                .keyboardShortcut(.defaultAction)
                Button("Cancel") { dismiss() }
                    .keyboardShortcut(.cancelAction)
            }
            Divider()
            Text("Title / Notes").font(.caption).foregroundStyle(.secondary)
            TextEditor(text: $titleText)
                .font(.system(size: 12))
                .frame(height: 110)
                .border(Color.secondary.opacity(0.25))

            Text("Network Statistics").font(.caption).foregroundStyle(.secondary)
            if state.engineMode == .swmm {
                Grid(alignment: .leading, horizontalSpacing: 24, verticalSpacing: 6) {
                    GridRow { Text("Manholes:"); Text("\(state.swmmModel.junctions.count)").monospacedDigit().bold(); Text("Conduits:"); Text("\(state.swmmModel.conduits.count)").monospacedDigit().bold() }
                    GridRow { Text("Outfalls:"); Text("\(state.swmmModel.outfalls.count)").monospacedDigit().bold(); Text("Pumps:"); Text("\(state.swmmModel.pumps.count)").monospacedDigit().bold() }
                    GridRow { Text("Storage Units:"); Text("\(state.swmmModel.storages.count)").monospacedDigit().bold(); Text("Orifices / Weirs:"); Text("\(state.swmmModel.orifices.count + state.swmmModel.weirs.count)").monospacedDigit().bold() }
                    GridRow { Text("Subcatchments:"); Text("\(state.swmmModel.subcatchments.count)").monospacedDigit().bold(); Text("Rain Gages:"); Text("\(state.swmmModel.rainGages.count)").monospacedDigit().bold() }
                    GridRow { Text("Flow Units:"); Text(state.swmmModel.options.flowUnits.rawValue).bold(); Text("Routing Model:"); Text(state.swmmModel.options.routingModel.rawValue).bold() }
                }
                .font(.system(size: 12))
                .padding(10)
                .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 8))
            } else {
                Grid(alignment: .leading, horizontalSpacing: 24, verticalSpacing: 6) {
                    GridRow { Text("Number of Junctions:"); Text("\(state.model.junctions.count)").monospacedDigit().bold(); Text("Number of Pipes:"); Text("\(state.model.pipes.count)").monospacedDigit().bold() }
                    GridRow { Text("Number of Reservoirs:"); Text("\(state.model.reservoirs.count)").monospacedDigit().bold(); Text("Number of Pumps:"); Text("\(state.model.pumps.count)").monospacedDigit().bold() }
                    GridRow { Text("Number of Tanks:"); Text("\(state.model.tanks.count)").monospacedDigit().bold(); Text("Number of Valves:"); Text("\(state.model.valves.count)").monospacedDigit().bold() }
                    GridRow { Text("Number of Patterns:"); Text("\(state.model.patterns.count)").monospacedDigit().bold(); Text("Number of Curves:"); Text("\(state.model.curves.count)").monospacedDigit().bold() }
                    GridRow { Text("Flow Units:"); Text(state.model.hydraulics.flowUnits.rawValue).bold(); Text("Headloss Formula:"); Text(state.model.hydraulics.headlossFormula.rawValue).bold() }
                }
                .font(.system(size: 12))
                .padding(10)
                .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 8))
            }
            Spacer()
        }
        .padding()
        .frame(width: 500, height: 390)
        .onAppear {
            titleText = (state.engineMode == .swmm ? state.swmmModel.title : state.model.title).joined(separator: "\n")
        }
    }
}

// MARK: - View -> Dimensions & Map Display Options

struct MapDimensionsSheet: View {
    @ObservedObject var state: AppState
    @Environment(\.dismiss) private var dismiss
    @State private var minX: Double = 0
    @State private var minY: Double = 0
    @State private var maxX: Double = 10000
    @State private var maxY: Double = 10000
    @State private var mapUnits: MapUnits = .none

    var body: some View {
        VStack(spacing: 12) {
            HStack {
                Text("Map Dimensions").font(.headline)
                Spacer()
                Button("Auto-Size") {
                    let b = state.model.computedBounds
                    minX = b.minX; minY = b.minY; maxX = b.maxX; maxY = b.maxY
                }
            }
            Form {
                TextField("Lower Left X", value: $minX, format: .number)
                TextField("Lower Left Y", value: $minY, format: .number)
                TextField("Upper Right X", value: $maxX, format: .number)
                TextField("Upper Right Y", value: $maxY, format: .number)
                Picker("Map Units", selection: $mapUnits) {
                    ForEach(MapUnits.allCases) { u in Text(u.rawValue).tag(u) }
                }
            }
            .formStyle(.grouped)
            HStack {
                Spacer()
                Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction)
                Button("Apply") {
                    state.mutateModel { m in
                        m.backdrop.dimensions = BoundingBox(minX: minX, minY: minY, maxX: maxX, maxY: maxY)
                        m.backdrop.units = mapUnits
                    }
                    state.requestFullExtent()
                    dismiss()
                }
                .buttonStyle(.borderedProminent)
            }
        }
        .padding()
        .frame(width: 400, height: 340)
        .onAppear {
            let b = state.model.backdrop.dimensions ?? state.model.computedBounds
            minX = b.minX; minY = b.minY; maxX = b.maxX; maxY = b.maxY
            mapUnits = state.model.backdrop.units
        }
    }
}

struct MapDisplayOptionsSheet: View {
    @ObservedObject var state: AppState
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Text("Map Display Options").font(.headline)
                Spacer()
                Button("Done") { dismiss() }.keyboardShortcut(.cancelAction)
            }
            .padding()
            Divider()
            Form {
                Section("Nodes & Links") {
                    Slider(value: $state.mapOptions.nodeSize, in: 3...12) { Text("Node Size: \(Int(state.mapOptions.nodeSize))") }
                    Toggle("Display Node Borders", isOn: $state.mapOptions.nodeBorder)
                    Slider(value: $state.mapOptions.linkWidth, in: 1...7) { Text("Link Width: \(String(format: "%.1f", state.mapOptions.linkWidth))") }
                }
                Section("Notation & Labels") {
                    Toggle("Display Node IDs", isOn: $state.mapOptions.showNodeIDs)
                    Toggle("Display Node Values", isOn: $state.mapOptions.showNodeValues)
                    Toggle("Display Link IDs", isOn: $state.mapOptions.showLinkIDs)
                    Toggle("Display Link Values", isOn: $state.mapOptions.showLinkValues)
                    Toggle("Display Map Labels", isOn: $state.mapOptions.showMapLabels)
                    Slider(value: $state.mapOptions.fontSize, in: 8...16) { Text("Font Size: \(Int(state.mapOptions.fontSize)) pt") }
                }
                Section("Flow Arrows & Symbols") {
                    Picker("Flow Arrow Style", selection: $state.mapOptions.flowArrowStyle) {
                        ForEach(ArrowStyle.allCases) { a in Text(a.rawValue).tag(a) }
                    }
                    Slider(value: $state.mapOptions.flowArrowSize, in: 4...14) { Text("Arrow Size: \(Int(state.mapOptions.flowArrowSize))") }
                    Toggle("Display Tank Symbols", isOn: $state.mapOptions.showTankSymbols)
                    Toggle("Display Pump Symbols", isOn: $state.mapOptions.showPumpSymbols)
                    Toggle("Display Valve Symbols", isOn: $state.mapOptions.showValveSymbols)
                    Toggle("Dark Map Background", isOn: $state.mapOptions.darkCanvasBackground)
                }
                Section("SWMM Subcatchments / Zones") {
                    Toggle("Display Subcatchment Polygons", isOn: $state.mapOptions.showSubcatchments)
                    Toggle("Hatch Subcatchment Areas", isOn: $state.mapOptions.hatchSubcatchments)
                        .disabled(!state.mapOptions.showSubcatchments)
                }
            }
            .formStyle(.grouped)
        }
        .frame(width: 460, height: 500)
    }
}

// MARK: - View -> Find, View -> Query, Edit -> Group Edit

struct FindDialogSheet: View {
    @ObservedObject var state: AppState
    @Environment(\.dismiss) private var dismiss

    enum FindMode: Int, CaseIterable {
        case node = 0
        case link = 1
        case sources = 2

        var title: String {
            switch self {
            case .node: return "Node"
            case .link: return "Link"
            case .sources: return "Sources"
            }
        }
    }

    struct FoundRelatedItem: Identifiable, Hashable {
        let id: String
        let subtitle: String
        let isNode: Bool
    }

    @State private var mode: FindMode = .node
    @State private var queryID: String = ""
    @State private var relatedItems: [FoundRelatedItem] = []
    @State private var statusMessage: String? = nil
    @State private var isError: Bool = false

    private var listBoxTitle: String {
        switch mode {
        case .node: return "Adjacent Links"
        case .link: return "Connected Nodes"
        case .sources: return state.engineMode == .swmm ? "Source / Outfall Nodes" : "Source Nodes"
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("Map Finder").font(.headline)
                Spacer()
                Button("Close") { dismiss() }
                    .keyboardShortcut(.cancelAction)
            }

            HStack(alignment: .top, spacing: 14) {
                // Left column: Find radio group + Find button (classic EPANET Map Finder layout)
                VStack(alignment: .leading, spacing: 10) {
                    GroupBox("Find") {
                        VStack(alignment: .leading, spacing: 8) {
                            ForEach(FindMode.allCases, id: \.self) { m in
                                Button {
                                    mode = m
                                    statusMessage = nil
                                    isError = false
                                    if m == .sources {
                                        populateSources()
                                    } else {
                                        relatedItems = []
                                    }
                                } label: {
                                    HStack(spacing: 6) {
                                        Image(systemName: mode == m ? "largecircle.fill.circle" : "circle")
                                            .foregroundStyle(mode == m ? Color.accentColor : .secondary)
                                        Text(m.title)
                                            .foregroundStyle(.primary)
                                    }
                                }
                                .buttonStyle(.plain)
                            }
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(6)
                    }

                    Button("Find") {
                        performFind()
                    }
                    .buttonStyle(.borderedProminent)
                    .frame(maxWidth: .infinity)
                    .keyboardShortcut(.defaultAction)

                    Spacer()
                }
                .frame(width: 125)

                // Right column: ID field + Adjacent Links / Connected Nodes / Sources list
                VStack(alignment: .leading, spacing: 10) {
                    GroupBox("ID") {
                        TextField(mode == .sources ? "All Sources" : "Enter \(mode.title) ID...", text: $queryID)
                            .textFieldStyle(.roundedBorder)
                            .disabled(mode == .sources)
                            .onSubmit { performFind() }
                            .padding(4)
                    }

                    GroupBox(listBoxTitle) {
                        if relatedItems.isEmpty {
                            VStack {
                                Spacer()
                                Text(mode == .sources ? "Click Find to list source nodes" : "No items")
                                    .font(.caption)
                                    .foregroundStyle(.secondary)
                                Spacer()
                            }
                            .frame(maxWidth: .infinity, maxHeight: .infinity)
                        } else {
                            ScrollView {
                                LazyVStack(alignment: .leading, spacing: 2) {
                                    ForEach(relatedItems) { item in
                                        Button {
                                            focusItem(item)
                                        } label: {
                                            HStack {
                                                Text(item.id)
                                                    .font(.system(size: 12, design: .monospaced))
                                                    .foregroundStyle(.primary)
                                                Spacer()
                                                if !item.subtitle.isEmpty {
                                                    Text(item.subtitle)
                                                        .font(.caption2)
                                                        .foregroundStyle(.secondary)
                                                }
                                            }
                                            .padding(.horizontal, 6)
                                            .padding(.vertical, 3)
                                            .contentShape(Rectangle())
                                        }
                                        .buttonStyle(.plain)
                                    }
                                }
                                .padding(4)
                            }
                        }
                    }
                    .frame(minHeight: 135)
                }
            }

            if let msg = statusMessage {
                Text(msg)
                    .font(.caption)
                    .foregroundStyle(isError ? .red : .secondary)
            }
        }
        .padding()
        .frame(width: 420, height: 315)
        .onAppear {
            // Pre-fill ID if an element is currently selected on the map
            if state.engineMode == .swmm, let sel = state.swmmSelection {
                mode = sel.kind.isLink ? .link : .node
                queryID = sel.id
                performFind()
            } else if state.engineMode == .epanet, let sel = state.selectedElement, sel.kind != .label {
                mode = sel.kind.isNode ? .node : .link
                queryID = sel.id
                performFind()
            }
        }
    }

    private func performFind() {
        if mode == .sources {
            populateSources()
            return
        }
        let trimmed = queryID.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else {
            relatedItems = []
            statusMessage = "Enter a \(mode.title.lowercased()) ID."
            isError = true
            return
        }

        if state.engineMode == .swmm {
            if let sc = state.swmmModel.subcatchments.first(where: { $0.id.caseInsensitiveCompare(trimmed) == .orderedSame }) {
                state.focusOnSWMMElement(kind: .subcatchment, id: sc.id)
                relatedItems = sc.outlet.isEmpty ? [] : [FoundRelatedItem(id: sc.outlet, subtitle: "Outlet Node", isNode: true)]
                statusMessage = "Found Subcatchment '\(sc.id)' (Area: \(String(format: "%.2f", sc.area)))."
                isError = false
                return
            }
            if mode == .node {
                guard let kind = state.swmmModel.nodeKind(trimmed) else {
                    relatedItems = []
                    statusMessage = "No matching SWMM node '\(trimmed)' found."
                    isError = true
                    return
                }
                state.focusOnSWMMElement(kind: kind, id: trimmed)
                var adj: [FoundRelatedItem] = []
                for c in state.swmmModel.conduits where c.fromNode == trimmed || c.toNode == trimmed {
                    adj.append(FoundRelatedItem(id: c.id, subtitle: "Conduit (\(c.fromNode) → \(c.toNode))", isNode: false))
                }
                for p in state.swmmModel.pumps where p.fromNode == trimmed || p.toNode == trimmed {
                    adj.append(FoundRelatedItem(id: p.id, subtitle: "Pump", isNode: false))
                }
                for o in state.swmmModel.orifices where o.fromNode == trimmed || o.toNode == trimmed {
                    adj.append(FoundRelatedItem(id: o.id, subtitle: "Orifice", isNode: false))
                }
                for w in state.swmmModel.weirs where w.fromNode == trimmed || w.toNode == trimmed {
                    adj.append(FoundRelatedItem(id: w.id, subtitle: "Weir", isNode: false))
                }
                relatedItems = adj
                statusMessage = "Found \(kind.rawValue) '\(trimmed)' — \(adj.count) adjacent link(s)."
                isError = false
            } else {
                guard let kind = state.swmmModel.linkKind(trimmed),
                      let ep = state.swmmModel.linkEndpoints(trimmed) else {
                    relatedItems = []
                    statusMessage = "No matching SWMM link '\(trimmed)' found."
                    isError = true
                    return
                }
                state.focusOnSWMMElement(kind: kind, id: trimmed)
                relatedItems = [
                    FoundRelatedItem(id: ep.start, subtitle: "From Node", isNode: true),
                    FoundRelatedItem(id: ep.end, subtitle: "To Node", isNode: true)
                ]
                statusMessage = "Found \(kind.rawValue) '\(trimmed)'."
                isError = false
            }
            return
        }

        // EPANET mode
        if mode == .node {
            guard let kind = state.model.nodeKind(trimmed) else {
                relatedItems = []
                statusMessage = "No matching node '\(trimmed)' found."
                isError = true
                return
            }
            state.focusOnElement(kind: kind, id: trimmed)
            var adj: [FoundRelatedItem] = []
            for p in state.model.pipes where p.startNode == trimmed || p.endNode == trimmed {
                adj.append(FoundRelatedItem(id: p.id, subtitle: "Pipe (\(p.startNode) → \(p.endNode))", isNode: false))
            }
            for p in state.model.pumps where p.startNode == trimmed || p.endNode == trimmed {
                adj.append(FoundRelatedItem(id: p.id, subtitle: "Pump (\(p.startNode) → \(p.endNode))", isNode: false))
            }
            for v in state.model.valves where v.startNode == trimmed || v.endNode == trimmed {
                adj.append(FoundRelatedItem(id: v.id, subtitle: "Valve (\(v.startNode) → \(v.endNode))", isNode: false))
            }
            relatedItems = adj
            statusMessage = "Found \(kind.rawValue) '\(trimmed)' — \(adj.count) adjacent link(s)."
            isError = false
        } else {
            guard let kind = state.model.linkKind(trimmed),
                  let ep = state.model.linkEndpoints(trimmed) else {
                relatedItems = []
                statusMessage = "No matching link '\(trimmed)' found."
                isError = true
                return
            }
            state.focusOnElement(kind: kind, id: trimmed)
            relatedItems = [
                FoundRelatedItem(id: ep.start, subtitle: "Start Node", isNode: true),
                FoundRelatedItem(id: ep.end, subtitle: "End Node", isNode: true)
            ]
            statusMessage = "Found \(kind.rawValue) '\(trimmed)'."
            isError = false
        }
    }

    private func populateSources() {
        var items: [FoundRelatedItem] = []
        if state.engineMode == .swmm {
            for j in state.swmmModel.junctions where j.baseInflow > 0 {
                items.append(FoundRelatedItem(id: j.id, subtitle: String(format: "Inflow %.2g", j.baseInflow), isNode: true))
            }
            for s in state.swmmModel.storages {
                items.append(FoundRelatedItem(id: s.id, subtitle: "Storage", isNode: true))
            }
            for o in state.swmmModel.outfalls {
                items.append(FoundRelatedItem(id: o.id, subtitle: "Outfall", isNode: true))
            }
        } else {
            for r in state.model.reservoirs {
                let extra = r.sourceType != nil ? "Reservoir • WQ Source" : "Reservoir"
                items.append(FoundRelatedItem(id: r.id, subtitle: extra, isNode: true))
            }
            for t in state.model.tanks {
                let extra = t.sourceType != nil ? "Tank • WQ Source" : "Tank"
                items.append(FoundRelatedItem(id: t.id, subtitle: extra, isNode: true))
            }
            for j in state.model.junctions {
                if j.sourceType != nil || (j.sourceQuality ?? 0) != 0 {
                    items.append(FoundRelatedItem(id: j.id, subtitle: "WQ Source (\(j.sourceType?.rawValue ?? "SRC"))", isNode: true))
                } else if j.baseDemand < 0 {
                    items.append(FoundRelatedItem(id: j.id, subtitle: "Inflow Junction", isNode: true))
                }
            }
        }
        relatedItems = items
        statusMessage = items.isEmpty ? "No source nodes found." : "Found \(items.count) source node(s). Click any item to focus."
        isError = items.isEmpty
        if let first = items.first {
            focusItem(first)
        }
    }

    private func focusItem(_ item: FoundRelatedItem) {
        if state.engineMode == .swmm {
            if item.isNode, let k = state.swmmModel.nodeKind(item.id) {
                state.focusOnSWMMElement(kind: k, id: item.id)
            } else if !item.isNode, let k = state.swmmModel.linkKind(item.id) {
                state.focusOnSWMMElement(kind: k, id: item.id)
            }
        } else {
            if item.isNode, let k = state.model.nodeKind(item.id) {
                state.focusOnElement(kind: k, id: item.id)
            } else if !item.isNode, let k = state.model.linkKind(item.id) {
                state.focusOnElement(kind: k, id: item.id)
            }
        }
    }
}

struct QueryDialogSheet: View {
    @ObservedObject var state: AppState
    @Environment(\.dismiss) private var dismiss

    struct QueryMatchRow: Identifiable {
        let id: String
        let value: Double
    }

    @State private var swmmNodeParam: SWMMNodeParameter = .depth
    @State private var swmmLinkParam: SWMMLinkParameter = .capacity
    @State private var matchedRows: [QueryMatchRow] = []
    @State private var hasSubmitted: Bool = false

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text("Query").font(.headline)
                Spacer()
                Button("Close") { dismiss() }
                    .keyboardShortcut(.cancelAction)
            }

            // Classic EPANET stacked Query controls
            Picker("", selection: $state.mapQuery.targetIsNodes) {
                Text("Find Nodes with").tag(true)
                Text("Find Links with").tag(false)
            }
            .labelsHidden()

            if state.engineMode == .swmm {
                if state.mapQuery.targetIsNodes {
                    Picker("", selection: $swmmNodeParam) {
                        ForEach(SWMMNodeParameter.allCases) { p in Text(p.rawValue).tag(p) }
                    }
                    .labelsHidden()
                } else {
                    Picker("", selection: $swmmLinkParam) {
                        ForEach(SWMMLinkParameter.allCases) { p in Text(p.rawValue).tag(p) }
                    }
                    .labelsHidden()
                }
            } else {
                if state.mapQuery.targetIsNodes {
                    Picker("", selection: $state.mapQuery.nodeParam) {
                        ForEach(NodeParameter.allCases.filter { $0 != .none }) { p in Text(p.rawValue).tag(p) }
                    }
                    .labelsHidden()
                } else {
                    Picker("", selection: $state.mapQuery.linkParam) {
                        ForEach(LinkParameter.allCases.filter { $0 != .none }) { p in Text(p.rawValue).tag(p) }
                    }
                    .labelsHidden()
                }
            }

            Picker("", selection: $state.mapQuery.op) {
                ForEach(QueryOperator.allCases) { o in Text(o.rawValue).tag(o) }
            }
            .labelsHidden()

            HStack(spacing: 8) {
                TextField("Value", value: $state.mapQuery.threshold, format: .number)
                    .textFieldStyle(.roundedBorder)
                    .onSubmit { runQuery() }
                Button("Submit") {
                    runQuery()
                }
                .buttonStyle(.borderedProminent)
                .keyboardShortcut(.defaultAction)
            }

            // Results box (matching EPANET's bottom results box + clickable matches)
            VStack(alignment: .leading, spacing: 4) {
                HStack {
                    Text(hasSubmitted ? "\(matchedRows.count) item(s) found" : "Submit a query to highlight matching items on the map")
                        .font(.caption)
                        .foregroundStyle(hasSubmitted && !matchedRows.isEmpty ? .primary : .secondary)
                    Spacer()
                    if state.mapQuery.isActive || hasSubmitted {
                        Button("Clear Query") {
                            state.mapQuery.isActive = false
                            matchedRows = []
                            hasSubmitted = false
                        }
                        .controlSize(.small)
                    }
                }

                GroupBox {
                    if !hasSubmitted {
                        Text("Results will appear here.")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .frame(maxWidth: .infinity, maxHeight: .infinity)
                    } else if matchedRows.isEmpty {
                        Text("0 items match the criteria.")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .frame(maxWidth: .infinity, maxHeight: .infinity)
                    } else {
                        ScrollView {
                            LazyVStack(alignment: .leading, spacing: 2) {
                                ForEach(matchedRows) { row in
                                    Button {
                                        focusMatch(id: row.id)
                                    } label: {
                                        HStack {
                                            Text(row.id)
                                                .font(.system(size: 12, design: .monospaced))
                                                .foregroundStyle(.primary)
                                            Spacer()
                                            Text(String(format: "%.3f", row.value))
                                                .font(.system(size: 11, design: .monospaced))
                                                .foregroundStyle(.secondary)
                                        }
                                        .padding(.horizontal, 6)
                                        .padding(.vertical, 3)
                                        .contentShape(Rectangle())
                                    }
                                    .buttonStyle(.plain)
                                }
                            }
                            .padding(2)
                        }
                    }
                }
                .frame(minHeight: 130)
            }
        }
        .padding()
        .frame(width: 340, height: 375)
        .onAppear {
            if state.mapQuery.isActive {
                runQuery()
            }
        }
    }

    private func matches(_ val: Double) -> Bool {
        switch state.mapQuery.op {
        case .below: return val < state.mapQuery.threshold
        case .equalTo: return abs(val - state.mapQuery.threshold) <= max(0.01, abs(state.mapQuery.threshold) * 0.01)
        case .above: return val > state.mapQuery.threshold
        }
    }

    private func runQuery() {
        hasSubmitted = true
        state.mapQuery.isActive = true
        var rows: [QueryMatchRow] = []

        if state.engineMode == .swmm {
            if state.mapQuery.targetIsNodes {
                for id in state.swmmModel.allNodeIDs {
                    if let v = state.swmmResults?.nodeValue(id: id, parameter: swmmNodeParam, period: state.currentPeriod),
                       matches(v) {
                        rows.append(QueryMatchRow(id: id, value: v))
                    }
                }
            } else {
                for id in state.swmmModel.allLinkIDs {
                    if let raw = state.swmmResults?.linkValue(id: id, parameter: swmmLinkParam, period: state.currentPeriod) {
                        let v = swmmLinkParam == .flow ? abs(raw) : raw
                        if matches(v) {
                            rows.append(QueryMatchRow(id: id, value: raw))
                        }
                    }
                }
            }
        } else {
            if state.mapQuery.targetIsNodes {
                for id in state.model.allNodeIDs {
                    let val: Double?
                    if let res = state.results, res.succeeded {
                        val = res.nodeValue(id: id, parameter: state.mapQuery.nodeParam, period: state.currentPeriod, model: state.model)
                    } else {
                        val = state.staticNodeValue(id: id, param: state.mapQuery.nodeParam)
                    }
                    if let v = val, matches(v) {
                        rows.append(QueryMatchRow(id: id, value: v))
                    }
                }
            } else {
                for id in state.model.allLinkIDs {
                    let val: Double?
                    if let res = state.results, res.succeeded {
                        val = res.linkValue(id: id, parameter: state.mapQuery.linkParam, period: state.currentPeriod, model: state.model)
                    } else {
                        val = state.staticLinkValue(id: id, param: state.mapQuery.linkParam)
                    }
                    if let raw = val {
                        let v = state.mapQuery.linkParam == .flow ? abs(raw) : raw
                        if matches(v) {
                            rows.append(QueryMatchRow(id: id, value: raw))
                        }
                    }
                }
            }
        }

        matchedRows = rows
    }

    private func focusMatch(id: String) {
        if state.engineMode == .swmm {
            if state.mapQuery.targetIsNodes, let k = state.swmmModel.nodeKind(id) {
                state.focusOnSWMMElement(kind: k, id: id)
            } else if !state.mapQuery.targetIsNodes, let k = state.swmmModel.linkKind(id) {
                state.focusOnSWMMElement(kind: k, id: id)
            }
        } else {
            if state.mapQuery.targetIsNodes, let k = state.model.nodeKind(id) {
                state.focusOnElement(kind: k, id: id)
            } else if !state.mapQuery.targetIsNodes, let k = state.model.linkKind(id) {
                state.focusOnElement(kind: k, id: id)
            }
        }
    }
}

struct GroupEditSheet: View {
    @ObservedObject var state: AppState
    @Environment(\.dismiss) private var dismiss

    @State private var targetType: Int = 0 // 0=Junctions/Manholes, 1=Pipes/Conduits
    @State private var propertyChoice: Int = 0
    @State private var opChoice: Int = 0 // 0=Replace, 1=Multiply, 2=Add
    @State private var value: Double = 1.0
    @State private var onlyRegionSelected: Bool = false

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(state.engineMode == .swmm ? "Group Edit (SWMM)" : "Group Edit").font(.headline)
            Form {
                Picker("For all", selection: $targetType) {
                    Text(state.engineMode == .swmm ? "Manholes" : "Junctions").tag(0)
                    Text(state.engineMode == .swmm ? "Conduits" : "Pipes").tag(1)
                }
                if state.engineMode == .epanet {
                    Toggle("Only items in selected region (\(targetType == 0 ? state.regionSelectedNodes.count : state.regionSelectedLinks.count))", isOn: $onlyRegionSelected)
                        .disabled(targetType == 0 ? state.regionSelectedNodes.isEmpty : state.regionSelectedLinks.isEmpty)
                }

                Picker("Property", selection: $propertyChoice) {
                    if state.engineMode == .swmm {
                        if targetType == 0 {
                            Text("Invert Elevation").tag(0)
                            Text("Max Depth").tag(1)
                            Text("Base Inflow").tag(2)
                        } else {
                            Text("Diameter / Geom1").tag(0)
                            Text("Manning n").tag(1)
                            Text("Length").tag(2)
                        }
                    } else {
                        if targetType == 0 {
                            Text("Base Demand").tag(0)
                            Text("Elevation").tag(1)
                        } else {
                            Text("Diameter").tag(0)
                            Text("Roughness").tag(1)
                            Text("Length").tag(2)
                        }
                    }
                }
                Picker("Action", selection: $opChoice) {
                    Text("Replace with").tag(0)
                    Text("Multiply by").tag(1)
                    Text("Add").tag(2)
                }
                TextField("Value", value: $value, format: .number)
            }
            .formStyle(.grouped)

            HStack {
                Spacer()
                Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction)
                Button("Apply") {
                    applyGroupEdit()
                    dismiss()
                }
                .buttonStyle(.borderedProminent)
            }
        }
        .padding()
        .frame(width: 430, height: 340)
        .onAppear {
            onlyRegionSelected = !state.regionSelectedNodes.isEmpty || !state.regionSelectedLinks.isEmpty
        }
    }

    private func applyOp(_ old: Double) -> Double {
        switch opChoice {
        case 0: return value
        case 1: return old * value
        default: return old + value
        }
    }

    private func applyGroupEdit() {
        if state.engineMode == .swmm {
            state.mutateSWMM { m in
                if targetType == 0 {
                    for i in m.junctions.indices {
                        if propertyChoice == 0 { m.junctions[i].invertElev = applyOp(m.junctions[i].invertElev) }
                        else if propertyChoice == 1 { m.junctions[i].maxDepth = applyOp(m.junctions[i].maxDepth) }
                        else { m.junctions[i].baseInflow = applyOp(m.junctions[i].baseInflow) }
                    }
                } else {
                    for i in m.conduits.indices {
                        if propertyChoice == 0 { m.conduits[i].geom1 = applyOp(m.conduits[i].geom1) }
                        else if propertyChoice == 1 { m.conduits[i].roughness = applyOp(m.conduits[i].roughness) }
                        else { m.conduits[i].length = applyOp(m.conduits[i].length) }
                    }
                }
            }
            return
        }
        state.mutateModel { m in
            if targetType == 0 {
                for i in m.junctions.indices {
                    if onlyRegionSelected && !state.regionSelectedNodes.contains(m.junctions[i].id) { continue }
                    if propertyChoice == 0 { m.junctions[i].baseDemand = applyOp(m.junctions[i].baseDemand) }
                    else { m.junctions[i].elevation = applyOp(m.junctions[i].elevation) }
                }
            } else {
                for i in m.pipes.indices {
                    if onlyRegionSelected && !state.regionSelectedLinks.contains(m.pipes[i].id) { continue }
                    if propertyChoice == 0 { m.pipes[i].diameter = applyOp(m.pipes[i].diameter) }
                    else if propertyChoice == 1 { m.pipes[i].roughness = applyOp(m.pipes[i].roughness) }
                    else { m.pipes[i].length = applyOp(m.pipes[i].length) }
                }
            }
        }
    }
}

// MARK: - Pattern Editor, Curve Editor & Controls/Rules Editor

struct PatternEditorSheet: View {
    @ObservedObject var state: AppState
    let initialID: String?
    @Environment(\.dismiss) private var dismiss

    @State private var patternID: String = ""
    @State private var comment: String = ""
    @State private var multipliersText: String = "1.0, 1.0, 1.0, 1.0"

    private var parsedValues: [Double] {
        multipliersText
            .replacingOccurrences(of: ",", with: " ")
            .split(whereSeparator: { $0.isWhitespace })
            .compactMap { Double($0) }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Pattern Editor").font(.headline)
            HStack {
                TextField("Pattern ID", text: $patternID).textFieldStyle(.roundedBorder).frame(width: 140)
                TextField("Description", text: $comment).textFieldStyle(.roundedBorder)
            }
            Text("Multipliers (space or comma separated):").font(.caption).foregroundStyle(.secondary)
            TextEditor(text: $multipliersText)
                .font(.system(size: 12, design: .monospaced))
                .frame(height: 70)
                .border(Color.secondary.opacity(0.25))

            let vals = parsedValues
            let avg = vals.isEmpty ? 0 : vals.reduce(0, +) / Double(vals.count)
            Text(String(format: "Periods: %d  •  Average Multiplier: %.3f", vals.count, avg))
                .font(.caption)
                .foregroundStyle(.secondary)

            Chart(Array(vals.enumerated()), id: \.offset) { idx, val in
                BarMark(x: .value("Period", idx + 1), y: .value("Multiplier", val))
                    .foregroundStyle(Color.accentColor)
            }
            .frame(height: 180)

            HStack {
                Spacer()
                Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction)
                Button("OK") {
                    let cleanID = patternID.trimmingCharacters(in: .whitespacesAndNewlines)
                    guard !cleanID.isEmpty, !vals.isEmpty else { return }
                    let newPat = TimePattern(id: cleanID, comment: comment, multipliers: vals)
                    state.mutateModel { m in
                        if let idx = m.patterns.firstIndex(where: { $0.id == initialID || $0.id == cleanID }) {
                            m.patterns[idx] = newPat
                        } else {
                            m.patterns.append(newPat)
                        }
                    }
                    dismiss()
                }
                .buttonStyle(.borderedProminent)
            }
        }
        .padding()
        .frame(width: 560, height: 440)
        .onAppear {
            if let pid = initialID, let existing = state.model.patterns.first(where: { $0.id == pid }) {
                patternID = existing.id
                comment = existing.comment
                multipliersText = existing.multipliers.map { String(format: "%.3g", $0) }.joined(separator: "  ")
            } else {
                patternID = "\(state.model.patterns.count + 1)"
            }
        }
    }
}

struct CurveEditorSheet: View {
    @ObservedObject var state: AppState
    let initialID: String?
    @Environment(\.dismiss) private var dismiss

    @State private var curveID: String = ""
    @State private var curveType: CurveType = .pump
    @State private var comment: String = ""
    @State private var pointsText: String = "1500  250"

    private var parsedPoints: [Point2D] {
        pointsText.components(separatedBy: .newlines).compactMap { line in
            let cols = line.replacingOccurrences(of: ",", with: " ").split(whereSeparator: { $0.isWhitespace })
            guard cols.count >= 2, let x = Double(cols[0]), let y = Double(cols[1]) else { return nil }
            return Point2D(x: x, y: y)
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Curve Editor").font(.headline)
            HStack {
                TextField("Curve ID", text: $curveID).textFieldStyle(.roundedBorder).frame(width: 110)
                Picker("Type", selection: $curveType) {
                    ForEach(CurveType.allCases) { t in Text(t.rawValue).tag(t) }
                }
                .frame(width: 150)
                TextField("Description", text: $comment).textFieldStyle(.roundedBorder)
            }

            HStack(spacing: 12) {
                VStack(alignment: .leading) {
                    Text("X   Y Points (one pair per line):").font(.caption).foregroundStyle(.secondary)
                    TextEditor(text: $pointsText)
                        .font(.system(size: 12, design: .monospaced))
                        .border(Color.secondary.opacity(0.25))
                }
                .frame(width: 210)

                Chart(Array(parsedPoints.enumerated()), id: \.offset) { _, pt in
                    LineMark(x: .value("X", pt.x), y: .value("Y", pt.y))
                    PointMark(x: .value("X", pt.x), y: .value("Y", pt.y))
                }
                .chartXAxisLabel(curveType == .volume ? "Height" : "Flow")
                .chartYAxisLabel(curveType == .volume ? "Volume" : (curveType == .efficiency ? "Efficiency (%)" : "Head"))
            }
            .frame(height: 220)

            HStack {
                Spacer()
                Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction)
                Button("OK") {
                    let cleanID = curveID.trimmingCharacters(in: .whitespacesAndNewlines)
                    guard !cleanID.isEmpty, !parsedPoints.isEmpty else { return }
                    let newCurve = DataCurve(id: cleanID, curveType: curveType, comment: comment, points: parsedPoints)
                    state.mutateModel { m in
                        if let idx = m.curves.firstIndex(where: { $0.id == initialID || $0.id == cleanID }) {
                            m.curves[idx] = newCurve
                        } else {
                            m.curves.append(newCurve)
                        }
                    }
                    dismiss()
                }
                .buttonStyle(.borderedProminent)
            }
        }
        .padding()
        .frame(width: 600, height: 380)
        .onAppear {
            if let cid = initialID, let existing = state.model.curves.first(where: { $0.id == cid }) {
                curveID = existing.id
                curveType = existing.curveType
                comment = existing.comment
                pointsText = existing.points.map { String(format: "%.4g  %.4g", $0.x, $0.y) }.joined(separator: "\n")
            } else {
                curveID = "\(state.model.curves.count + 1)"
            }
        }
    }
}

struct ControlsEditorSheet: View {
    @ObservedObject var state: AppState
    let isRules: Bool
    @Environment(\.dismiss) private var dismiss
    @State private var editorText: String = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(isRules ? "Rule-Based Controls Editor" : "Simple Controls Editor").font(.headline)
            Text(isRules
                 ? "Example:\nRULE 1\nIF TANK 2 LEVEL BELOW 110\nTHEN PUMP 9 STATUS IS OPEN"
                 : "Example:\nLINK 9 OPEN IF NODE 2 BELOW 110")
                .font(.caption)
                .foregroundStyle(.secondary)
            TextEditor(text: $editorText)
                .font(.system(size: 12, design: .monospaced))
                .border(Color.secondary.opacity(0.25))
            HStack {
                Spacer()
                Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction)
                Button("OK") {
                    if isRules {
                        let parsed = INPParser().parse(text: "[RULES]\n\(editorText)\n[END]")
                        state.mutateModel { $0.rules = parsed.rules }
                    } else {
                        let lines = editorText.components(separatedBy: .newlines)
                            .map { $0.trimmingCharacters(in: .whitespaces) }
                            .filter { !$0.isEmpty }
                        state.mutateModel { $0.simpleControls = lines }
                    }
                    dismiss()
                }
                .buttonStyle(.borderedProminent)
            }
        }
        .padding()
        .frame(width: 560, height: 380)
        .onAppear {
            if isRules {
                editorText = state.model.rules.map { "RULE \($0.name)\n" + $0.lines.joined(separator: "\n") }.joined(separator: "\n\n")
            } else {
                editorText = state.model.simpleControls.joined(separator: "\n")
            }
        }
    }
}

// MARK: - File -> Import -> KML / KMZ (Google Earth)

struct KMLImportSheet: View {
    @ObservedObject var state: AppState
    @Environment(\.dismiss) private var dismiss

    @State private var selectedURL: URL? = nil
    @State private var preview: KMLImportPreview? = nil
    @State private var inspectError: String? = nil

    @State private var targetEngine: ProjectEngineMode = .epanet
    @State private var flowUnits: FlowUnit = .lps
    @State private var headloss: HeadlossFormula = .hw
    @State private var defaultDiameter: Double = 150.0
    @State private var defaultRoughness: Double = 130.0
    @State private var snapTolerance: Double = 1.5
    @State private var useWGS84: Bool = false
    @State private var mergeIntoCurrent: Bool = false
    @State private var fetchAltitudes: Bool = true
    @State private var switchToSatellite: Bool = true
    @State private var isImporting: Bool = false

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Image(systemName: "square.and.arrow.down.on.square.fill")
                    .font(.title2)
                    .foregroundStyle(.blue)
                VStack(alignment: .leading) {
                    Text("Import KML / KMZ into EPANET")
                        .font(.headline)
                    Text("Converts Google Earth placemarks & paths into Junctions, Tanks, Reservoirs & Pipes")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
                Spacer()
            }
            Divider()

            HStack {
                Text(selectedURL?.lastPathComponent ?? "No KML or KMZ file selected")
                    .font(.system(size: 12, design: .monospaced))
                    .foregroundStyle(selectedURL == nil ? .secondary : .primary)
                    .lineLimit(1)
                Spacer()
                Button("Choose .kml / .kmz...") { pickFile() }
                    .buttonStyle(.bordered)
            }
            .padding(10)
            .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 8))

            if let err = inspectError {
                Text(err).font(.caption).foregroundStyle(.red)
            } else if let p = preview {
                HStack(spacing: 14) {
                    Label("\(p.pointCount) Points", systemImage: "mappin.circle.fill").font(.caption)
                    Label("\(p.lineCount) LineStrings (Pipes)", systemImage: "line.diagonal").font(.caption)
                    Label("Suggested: \(p.suggestedCRS.displayName)", systemImage: "globe").font(.caption)
                }
                .foregroundStyle(.secondary)
            }

            Form {
                Section("Target Engine") {
                    Picker("Solver Mode", selection: $targetEngine) {
                        Text("Water Supply (EPANET 2.3)").tag(ProjectEngineMode.epanet)
                        Text("Sewer & Drainage (SWMM 5.2)").tag(ProjectEngineMode.swmm)
                    }
                    .pickerStyle(.segmented)
                }
                Section("Network & Hydraulics Defaults") {
                    Picker("Flow Units", selection: $flowUnits) {
                        ForEach(FlowUnit.allCases) { u in Text("\(u.rawValue) (\(u.flowLabel))").tag(u) }
                    }
                    Picker("Headloss Formula", selection: $headloss) {
                        ForEach(HeadlossFormula.allCases) { h in Text(h.displayName).tag(h) }
                    }
                    TextField("Default Pipe Diameter (\(flowUnits.diameterLabel))", value: $defaultDiameter, format: .number)
                    TextField("Default Roughness", value: $defaultRoughness, format: .number)
                    TextField("Endpoint Snap Tolerance (m)", value: $snapTolerance, format: .number)
                }

                Section("Coordinates & Terrain Altitude") {
                    Toggle("Keep WGS 84 Lat/Lon (off = auto-project to UTM meters)", isOn: $useWGS84)
                    Toggle("Fetch Terrain Elevations (Altitude) from Map", isOn: $fetchAltitudes)
                    Toggle("Switch Canvas to Apple Maps (Hybrid)", isOn: $switchToSatellite)
                    Toggle("Merge into Current Network (instead of New Project)", isOn: $mergeIntoCurrent)
                }
            }
            .formStyle(.grouped)

            HStack {
                Spacer()
                Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction)
                Button {
                    performImport()
                } label: {
                    if isImporting {
                        ProgressView().controlSize(.small)
                    } else {
                        Text("Import Network")
                    }
                }
                .buttonStyle(.borderedProminent)
                .disabled(selectedURL == nil || preview == nil || isImporting)
            }
        }
        .padding()
        .frame(width: 560, height: 540)
        .onAppear {
            if selectedURL == nil { pickFile() }
        }
    }

    private func pickFile() {
        let panel = NSOpenPanel()
        panel.title = "Select Google Earth KML or KMZ File"
        panel.allowedContentTypes = [
            UTType(filenameExtension: "kml") ?? .xml,
            UTType(filenameExtension: "kmz") ?? .zip
        ]
        if panel.runModal() == .OK, let url = panel.url {
            selectedURL = url
            inspectError = nil
            do {
                preview = try KMLImporter().inspect(url: url)
                if url.lastPathComponent.lowercased().contains("sewer") || url.lastPathComponent.lowercased().contains("drain") || state.engineMode == .swmm {
                    targetEngine = .swmm
                }
            } catch {
                preview = nil
                inspectError = error.localizedDescription
            }
        }
    }

    private func performImport() {
        guard let url = selectedURL, let preview else { return }
        isImporting = true
        let opts = KMLImportOptions(
            targetCRS: useWGS84 ? .wgs84 : preview.suggestedCRS,
            flowUnits: flowUnits,
            headlossFormula: headloss,
            defaultDiameter: defaultDiameter,
            defaultRoughness: defaultRoughness,
            snapToleranceMeters: snapTolerance,
            mergeIntoExisting: mergeIntoCurrent
        )
        let existing = mergeIntoCurrent ? state.model : nil
        let wantAltitudes = fetchAltitudes
        let wantMap = switchToSatellite
        let chosenEngine = targetEngine
        let chosenDiam = defaultDiameter
        let chosenRough = defaultRoughness
        let chosenSnap = snapTolerance
        let chosenUnits = flowUnits
        let chosenCRS = useWGS84 ? .wgs84 : preview.suggestedCRS

        Task.detached {
            do {
                if chosenEngine == .swmm {
                    let swmmUnits: SWMMFlowUnits = chosenUnits.isSI ? .lps : .gpm
                    let imported = try KMLImporter().importToSWMM(
                        url: url,
                        targetCRS: chosenCRS,
                        flowUnits: swmmUnits,
                        defaultDiameter: chosenDiam > 10 ? chosenDiam / 1000.0 : chosenDiam,
                        defaultRoughness: chosenRough > 1 ? 0.013 : chosenRough,
                        snapToleranceMeters: chosenSnap
                    )
                    var finalSWMM = imported.model
                    var altNote = ""
                    if wantAltitudes && !finalSWMM.allNodeIDs.isEmpty {
                        // T1/T2: KML SWMM altitude fetch writes groundRaw + .fetched provenance only (never invertElev or outfall invert).
                        let tf = CoordinateTransform(crs: imported.crs)
                        let items = finalSWMM.junctions.map { (id: $0.id, coord: tf.toWGS84(Point2D(x: $0.x, y: $0.y))) }
                        let fetchRes = await ElevationService().fetchValidatedElevations(
                            nodes: items,
                            sourceID: ElevationService().resolvedSourceID(for: MapAPISettingsStore.current)
                        )
                        let isSI = finalSWMM.options.flowUnits.isSI
                        let factor = isSI ? 1.0 : 3.280839895
                        let units = isSI ? "m" : "ft"
                        let ts = ElevationTimestamp.nowISO8601()
                        for i in finalSWMM.junctions.indices {
                            let id = finalSWMM.junctions[i].id
                            if let m = fetchRes.validMetersByNode[id] {
                                let g = (m * factor * 100).rounded() / 100.0
                                finalSWMM.junctions[i].groundRaw = g
                                finalSWMM.elevationProvenance[id] = ElevationProvenance(
                                    value: g,
                                    rawFetchedValue: g,
                                    origin: .fetched,
                                    sourceName: fetchRes.source.name,
                                    sourceResolutionMeters: fetchRes.source.resolutionMeters,
                                    verticalReference: fetchRes.source.verticalReference,
                                    units: units,
                                    timestamp: ts
                                )
                            }
                        }
                        finalSWMM.elevationSource = fetchRes.source.name
                        finalSWMM.elevationResolutionMeters = fetchRes.source.resolutionMeters
                        finalSWMM.elevationMetadata.sourceName = fetchRes.source.name
                        finalSWMM.elevationMetadata.sourceResolutionMeters = fetchRes.source.resolutionMeters
                        finalSWMM.elevationMetadata.verticalReference = fetchRes.source.verticalReference
                        finalSWMM.elevationMetadata.isSurfaceModel = fetchRes.source.isSurfaceModel
                        finalSWMM.elevationMetadata.elevationUnits = units
                        finalSWMM.elevationMetadata.lastFetchTimestamp = ts
                        finalSWMM.elevationMetadata.failedFetches = fetchRes.failures
                        altNote = " + terrain ground altitudes (inverts preserved)"
                    }
                    let resSWMM = finalSWMM
                    let finalSwmmAltNote = altNote
                    await MainActor.run {
                        self.state.engineMode = .swmm
                        self.state.swmmModel = resSWMM
                        self.state.projectCRS = imported.crs
                        self.state.swmmResults = nil
                        self.state.swmmSelection = nil
                        self.state.isDirty = true
                        if wantMap { self.state.mapUnderlayMode = .hybrid }
                        self.state.requestFullExtent()
                        self.state.lastRunMessage = "Imported \(resSWMM.conduits.count) conduits, \(resSWMM.allNodeIDs.count) nodes\(finalSwmmAltNote)"
                        self.isImporting = false
                        self.dismiss()
                    }
                    return
                }

                let imported = try KMLImporter().importFile(url: url, options: opts, existingModel: existing)
                var finalModel = imported.model
                var altNote = ""
                if wantAltitudes && !finalModel.allNodeIDs.isEmpty {
                    if let elevated = try? await ElevationService().populateNodeElevations(model: finalModel, crs: imported.crs) {
                        finalModel = elevated
                        altNote = " + terrain altitudes"
                    }
                }
                let finalResult = finalModel
                let finalAltNote = altNote
                await MainActor.run {
                    self.state.undoStack.append(self.state.model)
                    self.state.model = finalResult
                    self.state.projectCRS = imported.crs
                    self.state.results = nil
                    self.state.selectedElement = nil
                    self.state.isDirty = true
                    if wantMap {
                        self.state.mapUnderlayMode = .hybrid
                    }
                    self.state.requestFullExtent()
                    self.state.lastRunMessage = "Imported \(finalResult.pipes.count) pipes, \(finalResult.allNodeIDs.count) nodes\(finalAltNote)"
                    self.isImporting = false
                    self.dismiss()
                }
            } catch {
                await MainActor.run {
                    self.isImporting = false
                    self.inspectError = error.localizedDescription
                }
            }
        }
    }
}

// MARK: - File -> Export -> KML / KMZ (Google Earth)

struct KMLExportSheet: View {
    @ObservedObject var state: AppState
    @Environment(\.dismiss) private var dismiss

    @State private var crsMode: Int = 0 // 0=WGS84, 1=UTM, 2=TUREF/TM, 3=WebMercator, 4=LocalAnchor
    @State private var utmZone: Int = 36
    @State private var utmNorthern: Bool = true
    @State private var tmCentralMeridian: Double = 33.0
    @State private var localLat: Double = 39.9208
    @State private var localLon: Double = 32.8541
    @State private var localMetersPerUnit: Double = 1.0

    @State private var nodeParam: NodeParameter = .pressure
    @State private var linkParam: LinkParameter = .velocity
    @State private var periodIndex: Int = 0
    @State private var includeTimestamps: Bool = false
    @State private var extrude3DHGL: Bool = false
    @State private var includeLabels: Bool = true
    @State private var exportFormatKMZ: Bool = true

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Image(systemName: "globe.europe.africa.fill").font(.title2).foregroundStyle(.blue)
                VStack(alignment: .leading) {
                    Text("Export KML / KMZ for Google Earth").font(.headline)
                    Text("Styled layers with clickable popup tables & simulation results").font(.caption).foregroundStyle(.secondary)
                }
                Spacer()
            }
            Divider()

            Form {
                Section("Coordinate System (CRS) of .inp [COORDINATES]") {
                    Picker("Projection", selection: $crsMode) {
                        Text("WGS 84 Lat/Lon (EPSG:4326)").tag(0)
                        Text("WGS 84 / UTM Zone (Meters)").tag(1)
                        Text("ITRF96 / TUREF Transverse Mercator").tag(2)
                        Text("Web Mercator (EPSG:3857)").tag(3)
                        Text("Local Schematic / CAD Anchor").tag(4)
                    }
                    if crsMode == 1 {
                        HStack {
                            Stepper("UTM Zone: \(utmZone)", value: $utmZone, in: 1...60)
                            Toggle("Northern Hemisphere", isOn: $utmNorthern)
                        }
                    } else if crsMode == 2 {
                        Picker("Central Meridian", selection: $tmCentralMeridian) {
                            Text("TM27 (27°E)").tag(27.0)
                            Text("TM30 (30°E)").tag(30.0)
                            Text("TM33 (33°E)").tag(33.0)
                            Text("TM36 (36°E)").tag(36.0)
                            Text("TM39 (39°E)").tag(39.0)
                            Text("TM42 (42°E)").tag(42.0)
                        }
                    } else if crsMode == 4 {
                        TextField("Anchor Latitude (°N)", value: $localLat, format: .number)
                        TextField("Anchor Longitude (°E)", value: $localLon, format: .number)
                        TextField("Meters per Map Unit", value: $localMetersPerUnit, format: .number)
                    }
                }

                Section("Google Earth Styling & Simulation Overlay") {
                    Picker("Node Color By", selection: $nodeParam) {
                        ForEach(NodeParameter.allCases) { p in Text(p.rawValue).tag(p) }
                    }
                    Picker("Pipe Color By", selection: $linkParam) {
                        ForEach(LinkParameter.allCases) { p in Text(p.rawValue).tag(p) }
                    }
                    if let res = state.results, res.succeeded {
                        Picker("Simulation Period", selection: $periodIndex) {
                            ForEach(0..<res.periodCount, id: \.self) { p in
                                Text("\(res.formattedTime(at: p)) hrs").tag(p)
                            }
                        }
                    }
                    Toggle("Export Compressed KMZ (Recommended for Google Earth)", isOn: $exportFormatKMZ)
                    Toggle("Include KML <TimeStamp>", isOn: $includeTimestamps)
                    Toggle("Extrude 3D Pressure Bars (relativeToGround)", isOn: $extrude3DHGL)
                    Toggle("Show Node & Map Labels", isOn: $includeLabels)
                }
            }
            .formStyle(.grouped)

            HStack {
                Button("Also Export GeoJSON...") {
                    state.projectCRS = buildCRS()
                    state.exportGeoJSONPanel()
                }
                Spacer()
                Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction)
                Button(exportFormatKMZ ? "Export .kmz..." : "Export .kml...") {
                    performExport()
                }
                .buttonStyle(.borderedProminent)
            }
        }
        .padding()
        .frame(width: 560, height: 560)
        .onAppear {
            nodeParam = state.nodeMapParameter
            linkParam = state.linkMapParameter
            periodIndex = state.currentPeriod
            syncFromCurrentCRS(state.projectCRS)
        }
    }

    private func syncFromCurrentCRS(_ crs: CRSDefinition) {
        switch crs {
        case .wgs84: crsMode = 0
        case .utm(let z, let n): crsMode = 1; utmZone = z; utmNorthern = n
        case .transverseMercator(_, let cm, _, _, _): crsMode = 2; tmCentralMeridian = cm
        case .webMercator: crsMode = 3
        case .localAnchor(_, _, let lat, let lon, let mpu, _):
            crsMode = 4; localLat = lat; localLon = lon; localMetersPerUnit = mpu
        }
    }

    private func buildCRS() -> CRSDefinition {
        switch crsMode {
        case 0: return .wgs84
        case 1: return .utm(zone: utmZone, northern: utmNorthern)
        case 2: return .transverseMercator(name: "ITRF96 / TUREF TM\(Int(tmCentralMeridian))", centralMeridian: tmCentralMeridian, scaleFactor: 1.0, falseEasting: 500_000, falseNorthing: 0)
        case 3: return .webMercator
        default:
            let c = (state.engineMode == .swmm ? state.swmmModel.computedBounds : state.model.computedBounds).center
            return .localAnchor(originX: c.x, originY: c.y, originLat: localLat, originLon: localLon, metersPerUnit: localMetersPerUnit, rotationDegrees: 0)
        }
    }

    private func performExport() {
        let crs = buildCRS()
        state.projectCRS = crs
        let ext = exportFormatKMZ ? "kmz" : "kml"
        let defaultName = state.engineMode == .swmm ? "SWMM_Network" : "EPANET_Network"
        let baseName = state.currentFileURL?.deletingPathExtension().lastPathComponent ?? defaultName

        let panel = NSSavePanel()
        panel.title = "Export Google Earth \(ext.uppercased())"
        panel.nameFieldStringValue = "\(baseName).\(ext)"
        panel.allowedContentTypes = [UTType(filenameExtension: ext) ?? .xml]

        if panel.runModal() == .OK, let url = panel.url {
            do {
                if state.engineMode == .swmm {
                    if exportFormatKMZ {
                        try KMLExporter().exportSWMMKMZ(model: state.swmmModel, results: state.swmmResults, crs: crs, documentName: baseName, nodeParameter: state.swmmNodeParam, linkParameter: state.swmmLinkParam, periodIndex: periodIndex, includeLabels: includeLabels, to: url)
                    } else {
                        try KMLExporter().exportSWMMKML(model: state.swmmModel, results: state.swmmResults, crs: crs, documentName: baseName, nodeParameter: state.swmmNodeParam, linkParameter: state.swmmLinkParam, periodIndex: periodIndex, includeLabels: includeLabels, to: url)
                    }
                } else {
                    let opts = KMLExportOptions(
                        documentName: baseName,
                        crs: crs,
                        nodeParameter: nodeParam,
                        linkParameter: linkParam,
                        periodIndex: periodIndex,
                        includeTimestamps: includeTimestamps,
                        extrudeHydraulicGrade: extrude3DHGL,
                        includeLabels: includeLabels
                    )
                    if exportFormatKMZ {
                        try KMLExporter().exportKMZ(model: state.model, results: state.results, options: opts, to: url)
                    } else {
                        try KMLExporter().exportKML(model: state.model, results: state.results, options: opts, to: url)
                    }
                }
                state.lastRunMessage = "Exported \(url.lastPathComponent)"
                NSWorkspace.shared.activateFileViewerSelecting([url])
                dismiss()
            } catch {
                state.presentAlert(title: "KML Export Failed", message: error.localizedDescription)
            }
        }
    }
}

// MARK: - Help -> Reference & About

struct HelpReferenceSheet: View {
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("EPANET for macOS — Quick Reference").font(.headline)
                Spacer()
                Button("Close") { dismiss() }.keyboardShortcut(.cancelAction)
            }
            Divider()
            ScrollView {
                VStack(alignment: .leading, spacing: 10) {
                    Text("Keyboard Shortcuts").font(.subheadline).bold()
                    Text("""
                    • ⌘N  New Project
                    • ⌘O  Open .inp Network
                    • ⌘S  Save Network (.inp)
                    • ⌘R  Run Hydraulic & Water Quality Analysis
                    • ⌘F  Find Node or Link
                    • ⌘+ / ⌘- / ⌘0  Zoom In / Zoom Out / Full Extent
                    • ⌘Z / ⇧⌘Z  Undo / Redo
                    • ⌘⌫  Delete Selected Element
                    • Scroll / Pinch  Zoom Map
                    • Option+Click (Vertex Tool)  Insert Pipe Vertex
                    • Shift+Click (Vertex Tool)  Remove Pipe Vertex
                    """).font(.system(size: 12, design: .monospaced))

                    Text("Drawing & Editing").font(.subheadline).bold()
                    Text("""
                    • Select Add Junction / Reservoir / Tank and click anywhere on the canvas.
                    • Select Add Pipe / Pump / Valve, click a Start Node, click optional intermediate bend points (for pipes), then click an End Node.
                    • With Select Object active, drag any node to reposition it or drag empty space to pan.
                    • With Select Vertex active on a selected pipe, drag vertices or Option-click to insert a vertex.
                    """).font(.system(size: 12))

                    Text("Google Earth KML / KMZ Export").font(.subheadline).bold()
                    Text("Use File → Export → KML / KMZ (Google Earth)... or the toolbar KML button. Pick the coordinate system of your .inp file (WGS84, UTM Zone, ITRF96/TUREF TM, Web Mercator, or Local Anchor) to place color-coded pipes and nodes with interactive popup tables onto real streets in Google Earth.").font(.system(size: 12))
                }
            }
        }
        .padding()
        .frame(width: 560, height: 420)
    }
}

struct AboutEPANETSheet: View {
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(spacing: 14) {
            Image(systemName: "drop.circle.fill")
                .font(.system(size: 52))
                .foregroundStyle(.blue)
            Text("uyuflow")
                .font(.title2).bold()
            Text("Version 2.1.0 • Native Apple Silicon")
                .font(.subheadline).foregroundStyle(.secondary)
            Text("Native macOS hydraulic modeling powered by OpenWaterAnalytics EPANET 2.3 and SWMM 5.2.4, with SwiftUI, Apple MapKit, Swift Charts, KML/KMZ import & export, and multi-core PDA pipe-criticality analysis.")
                .font(.caption)
                .multilineTextAlignment(.center)
                .foregroundStyle(.secondary)
                .padding(.horizontal)
            Button("OK") { dismiss() }
                .buttonStyle(.borderedProminent)
                .keyboardShortcut(.cancelAction)
        }
        .padding(24)
        .frame(width: 420)
    }
}
