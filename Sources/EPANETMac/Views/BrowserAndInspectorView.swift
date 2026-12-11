import SwiftUI
import EPANETCore

/// Exact classic EPANET 2.2 Browser (Data tab & Map tab) + Live Property Editor.
struct BrowserAndInspectorView: View {
    @ObservedObject var state: AppState
    @State private var searchText: String = ""

    var body: some View {
        VStack(spacing: 0) {
            if state.showBrowser {
                browserSection
                    .frame(minHeight: 230, maxHeight: state.showPropertyEditor ? 340 : .infinity)
            }
            if state.showBrowser && state.showPropertyEditor {
                Divider()
            }
            if state.showPropertyEditor {
                PropertyEditorView(state: state)
                    .frame(maxHeight: .infinity)
            }
        }
        .background(Color(nsColor: .controlBackgroundColor))
    }

    // MARK: - Browser (Data / Map Tabs)

    private var browserSection: some View {
        VStack(spacing: 0) {
            HStack {
                Text("Browser")
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundStyle(.secondary)
                Spacer()
                Picker("", selection: $state.browserTab) {
                    ForEach(BrowserTab.allCases) { tab in
                        Text(tab.rawValue).tag(tab)
                    }
                }
                .pickerStyle(.segmented)
                .frame(width: 130)
                .controlSize(.small)
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 6)

            Divider()

            if state.browserTab == .data {
                dataBrowserTab
            } else {
                mapBrowserTab
            }
        }
    }

    private var dataBrowserTab: some View {
        VStack(spacing: 6) {
            Picker("Category", selection: $state.dataCategory) {
                ForEach(DataBrowserCategory.allCases) { cat in
                    Text("\(cat.rawValue) (\(countFor(cat)))").tag(cat)
                }
            }
            .labelsHidden()
            .padding(.horizontal, 8)
            .padding(.top, 6)

            if state.dataCategory != .options && state.dataCategory != .controls {
                TextField("Filter ID...", text: $searchText)
                    .textFieldStyle(.roundedBorder)
                    .controlSize(.small)
                    .padding(.horizontal, 8)
            }

            List {
                switch state.dataCategory {
                case .junctions:
                    ForEach(filtered(state.model.junctions.map(\.id)), id: \.self) { id in
                        browserRow(id: id, kind: .junction)
                    }
                case .reservoirs:
                    ForEach(filtered(state.model.reservoirs.map(\.id)), id: \.self) { id in
                        browserRow(id: id, kind: .reservoir)
                    }
                case .tanks:
                    ForEach(filtered(state.model.tanks.map(\.id)), id: \.self) { id in
                        browserRow(id: id, kind: .tank)
                    }
                case .pipes:
                    ForEach(filtered(state.model.pipes.map(\.id)), id: \.self) { id in
                        browserRow(id: id, kind: .pipe)
                    }
                case .pumps:
                    ForEach(filtered(state.model.pumps.map(\.id)), id: \.self) { id in
                        browserRow(id: id, kind: .pump)
                    }
                case .valves:
                    ForEach(filtered(state.model.valves.map(\.id)), id: \.self) { id in
                        browserRow(id: id, kind: .valve)
                    }
                case .labels:
                    ForEach(state.model.labels) { lbl in
                        HStack {
                            Text(lbl.text).font(.system(size: 12))
                            Spacer()
                        }
                        .contentShape(Rectangle())
                        .onTapGesture {
                            state.selectedElement = ElementSelection(kind: .label, id: lbl.id.uuidString)
                        }
                        .listRowBackground(state.selectedElement?.id == lbl.id.uuidString ? Color.accentColor.opacity(0.2) : Color.clear)
                    }
                case .patterns:
                    ForEach(filtered(state.model.patterns.map(\.id)), id: \.self) { pid in
                        HStack {
                            Image(systemName: "chart.bar.fill").foregroundStyle(.blue).font(.caption)
                            Text(pid).font(.system(size: 12))
                            Spacer()
                            Button("Edit") { state.activeSheet = .patternEditor(patternID: pid) }
                                .controlSize(.mini)
                            Button {
                                state.mutateModel { m in m.patterns.removeAll { $0.id == pid } }
                            } label: {
                                Image(systemName: "trash").foregroundStyle(.secondary)
                            }
                            .buttonStyle(.borderless)
                            .help("Delete pattern \(pid)")
                        }
                    }
                case .curves:
                    ForEach(filtered(state.model.curves.map(\.id)), id: \.self) { cid in
                        let cType = state.model.curves.first(where: { $0.id == cid })?.curveType.rawValue ?? ""
                        HStack {
                            Image(systemName: "point.topleft.down.to.point.bottomright.curvepath").foregroundStyle(.orange).font(.caption)
                            Text("\(cid) (\(cType))").font(.system(size: 12))
                            Spacer()
                            Button("Edit") { state.activeSheet = .curveEditor(curveID: cid) }
                                .controlSize(.mini)
                            Button {
                                state.mutateModel { m in m.curves.removeAll { $0.id == cid } }
                            } label: {
                                Image(systemName: "trash").foregroundStyle(.secondary)
                            }
                            .buttonStyle(.borderless)
                            .help("Delete curve \(cid)")
                        }
                    }
                case .controls:
                    HStack {
                        Text("Simple (\(state.model.simpleControls.count))").font(.system(size: 12))
                        Spacer()
                        Button("Edit") { state.activeSheet = .controlsEditor(isRules: false) }
                            .controlSize(.mini)
                    }
                    HStack {
                        Text("Rule-Based (\(state.model.rules.count))").font(.system(size: 12))
                        Spacer()
                        Button("Edit") { state.activeSheet = .controlsEditor(isRules: true) }
                            .controlSize(.mini)
                    }
                case .options:
                    optionRow("Hydraulics", tab: 0)
                    optionRow("Quality", tab: 1)
                    optionRow("Reactions", tab: 2)
                    optionRow("Times", tab: 3)
                    optionRow("Energy", tab: 4)
                }
            }
            .listStyle(.inset)

            // Classic EPANET [+], [-], [Edit] footer buttons
            HStack(spacing: 6) {
                Button {
                    handleAddButton()
                } label: {
                    Image(systemName: "plus")
                }
                .controlSize(.small)
                .help("Add new item in \(state.dataCategory.rawValue)")

                Button {
                    state.deleteSelected()
                } label: {
                    Image(systemName: "minus")
                }
                .controlSize(.small)
                .disabled(state.selectedElement == nil)
                .help("Delete selected item")

                Button {
                    handleEditButton()
                } label: {
                    Image(systemName: "pencil")
                }
                .controlSize(.small)
                .help("Edit selected category item")

                Spacer()
            }
            .padding(.horizontal, 8)
            .padding(.bottom, 6)
        }
    }

    private func browserRow(id: String, kind: ElementKind) -> some View {
        let isSel = state.selectedElement == ElementSelection(kind: kind, id: id)
        return HStack {
            Text(id).font(.system(size: 12, design: .monospaced))
            Spacer()
            if kind.isNode, let v = state.currentNodeValue(id: id) {
                Text(String(format: "%.2f", v))
                    .font(.system(size: 11, design: .monospaced))
                    .foregroundStyle(.secondary)
            } else if kind.isLink, let v = state.currentLinkValue(id: id) {
                Text(String(format: "%.2f", v))
                    .font(.system(size: 11, design: .monospaced))
                    .foregroundStyle(.secondary)
            }
        }
        .contentShape(Rectangle())
        .onTapGesture {
            state.focusOnElement(kind: kind, id: id)
        }
        .listRowBackground(isSel ? Color.accentColor.opacity(0.22) : Color.clear)
    }

    private func optionRow(_ name: String, tab: Int) -> some View {
        HStack {
            Image(systemName: "gearshape").foregroundStyle(.secondary).font(.caption)
            Text(name).font(.system(size: 12))
            Spacer()
            Button("Edit") { state.activeSheet = .analysisOptions(initialTab: tab) }
                .controlSize(.mini)
        }
    }

    private func filtered(_ ids: [String]) -> [String] {
        guard !searchText.isEmpty else { return ids }
        return ids.filter { $0.localizedCaseInsensitiveContains(searchText) }
    }

    private func countFor(_ cat: DataBrowserCategory) -> Int {
        switch cat {
        case .junctions: return state.model.junctions.count
        case .reservoirs: return state.model.reservoirs.count
        case .tanks: return state.model.tanks.count
        case .pipes: return state.model.pipes.count
        case .pumps: return state.model.pumps.count
        case .valves: return state.model.valves.count
        case .labels: return state.model.labels.count
        case .patterns: return state.model.patterns.count
        case .curves: return state.model.curves.count
        case .controls: return state.model.simpleControls.count + state.model.rules.count
        case .options: return 5
        }
    }

    private func handleAddButton() {
        switch state.dataCategory {
        case .junctions: state.activeTool = .addJunction
        case .reservoirs: state.activeTool = .addReservoir
        case .tanks: state.activeTool = .addTank
        case .pipes: state.activeTool = .addPipe
        case .pumps: state.activeTool = .addPump
        case .valves: state.activeTool = .addValve
        case .labels: state.activeTool = .addLabel
        case .patterns: state.activeSheet = .patternEditor(patternID: nil)
        case .curves: state.activeSheet = .curveEditor(curveID: nil)
        case .controls: state.activeSheet = .controlsEditor(isRules: false)
        case .options: state.activeSheet = .analysisOptions(initialTab: 0)
        }
    }

    private func handleEditButton() {
        switch state.dataCategory {
        case .patterns: state.activeSheet = .patternEditor(patternID: state.model.patterns.first?.id)
        case .curves: state.activeSheet = .curveEditor(curveID: state.model.curves.first?.id)
        case .controls: state.activeSheet = .controlsEditor(isRules: false)
        case .options: state.activeSheet = .analysisOptions(initialTab: 0)
        default: state.showPropertyEditor = true
        }
    }

    // MARK: - Map Browser Tab (Exact EPANET 2.2 Nodes / Links / Time VCR)

    private var mapBrowserTab: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 12) {
                VStack(alignment: .leading, spacing: 4) {
                    Text("Nodes")
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(.secondary)
                    Picker("Nodes", selection: $state.nodeMapParameter) {
                        ForEach(NodeParameter.allCases) { p in
                            Text(p.rawValue).tag(p)
                        }
                    }
                    .labelsHidden()
                }

                VStack(alignment: .leading, spacing: 4) {
                    Text("Links")
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(.secondary)
                    Picker("Links", selection: $state.linkMapParameter) {
                        ForEach(LinkParameter.allCases) { p in
                            Text(p.rawValue).tag(p)
                        }
                    }
                    .labelsHidden()
                }

                Divider()

                VStack(alignment: .leading, spacing: 6) {
                    HStack {
                        Text("Time")
                            .font(.system(size: 11, weight: .semibold))
                            .foregroundStyle(.secondary)
                        Spacer()
                        if let res = state.results, res.succeeded {
                            Text("\(res.formattedTime(at: state.currentPeriod)) hrs")
                                .font(.system(size: 11, weight: .bold, design: .monospaced))
                        } else {
                            Text("Single Period")
                                .font(.system(size: 11))
                                .foregroundStyle(.secondary)
                        }
                    }

                    if let res = state.results, res.succeeded, res.periodCount > 1 {
                        Slider(
                            value: Binding(
                                get: { Double(state.currentPeriod) },
                                set: { state.currentPeriod = Int($0.rounded()) }
                            ),
                            in: 0...Double(res.periodCount - 1),
                            step: 1
                        )

                        // Classic EPANET VCR buttons
                        HStack(spacing: 8) {
                            Spacer()
                            Button { state.currentPeriod = 0; state.stopPlayback() } label: {
                                Image(systemName: "backward.end.fill")
                            }
                            Button { state.stepPeriod(-1) } label: {
                                Image(systemName: "backward.frame.fill")
                            }
                            Button { state.togglePlayback() } label: {
                                Image(systemName: state.isPlaying ? "pause.fill" : "play.fill")
                            }
                            Button { state.stepPeriod(1) } label: {
                                Image(systemName: "forward.frame.fill")
                            }
                            Button { state.currentPeriod = res.periodCount - 1; state.stopPlayback() } label: {
                                Image(systemName: "forward.end.fill")
                            }
                            Spacer()
                        }
                        .controlSize(.small)
                    } else {
                        Text("Run analysis (⌘R) to animate hydraulic & water-quality time periods.")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                }

                Divider()

                VStack(alignment: .leading, spacing: 6) {
                    Text("Display Quick Toggles")
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(.secondary)
                    Toggle("Node IDs", isOn: $state.mapOptions.showNodeIDs).controlSize(.small)
                    Toggle("Node Values", isOn: $state.mapOptions.showNodeValues).controlSize(.small)
                    Toggle("Link IDs", isOn: $state.mapOptions.showLinkIDs).controlSize(.small)
                    Toggle("Link Values", isOn: $state.mapOptions.showLinkValues).controlSize(.small)
                    Toggle("Dark Canvas", isOn: $state.mapOptions.darkCanvasBackground).controlSize(.small)
                }
            }
            .padding(10)
        }
    }
}

// MARK: - Classic EPANET Two-Column Property Editor

struct PropertyEditorView: View {
    @ObservedObject var state: AppState

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Text(headerTitle)
                    .font(.system(size: 11.5, weight: .semibold))
                Spacer()
                if state.selectedElement != nil {
                    Button {
                        state.activeSheet = .graphDialog
                    } label: {
                        Image(systemName: "chart.xyaxis.line")
                    }
                    .buttonStyle(.borderless)
                    .help("Plot time series for selected element")
                }
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 6)
            .background(Color(nsColor: .windowBackgroundColor))

            Divider()

            if let sel = state.selectedElement {
                ScrollView {
                    VStack(spacing: 4) {
                        switch sel.kind {
                        case .junction:
                            if state.model.junctions.contains(where: { $0.id == sel.id }) {
                                junctionEditor(id: sel.id)
                            }
                        case .reservoir:
                            if state.model.reservoirs.contains(where: { $0.id == sel.id }) {
                                reservoirEditor(id: sel.id)
                            }
                        case .tank:
                            if state.model.tanks.contains(where: { $0.id == sel.id }) {
                                tankEditor(id: sel.id)
                            }
                        case .pipe:
                            if state.model.pipes.contains(where: { $0.id == sel.id }) {
                                pipeEditor(id: sel.id)
                            }
                        case .pump:
                            if state.model.pumps.contains(where: { $0.id == sel.id }) {
                                pumpEditor(id: sel.id)
                            }
                        case .valve:
                            if state.model.valves.contains(where: { $0.id == sel.id }) {
                                valveEditor(id: sel.id)
                            }
                        case .label:
                            if let uuid = UUID(uuidString: sel.id),
                               state.model.labels.contains(where: { $0.id == uuid }) {
                                labelEditor(id: uuid)
                            }
                        }
                    }
                    .padding(8)
                    .id(sel)
                }
            } else {
                VStack(spacing: 8) {
                    Spacer()
                    Image(systemName: "cursorarrow.click.2")
                        .font(.title2)
                        .foregroundStyle(.tertiary)
                    Text("Click any Junction, Reservoir, Tank, Pipe, Pump, or Valve on the map or Browser to edit its properties.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .multilineTextAlignment(.center)
                        .padding(.horizontal, 16)
                    Spacer()
                }
            }
        }
    }

    private var headerTitle: String {
        guard let sel = state.selectedElement else { return "Property Editor" }
        if sel.kind == .label { return "Map Label" }
        return "\(sel.kind.rawValue) \(sel.id)"
    }

    private var units: FlowUnit { state.model.hydraulics.flowUnits }

    // MARK: - Safe ID-Based Mutation Helpers

    private func mutateJunction(_ id: String, _ update: @escaping (inout Junction) -> Void) {
        state.mutateModel { m in
            guard let idx = m.junctions.firstIndex(where: { $0.id == id }) else { return }
            update(&m.junctions[idx])
        }
    }

    private func mutateReservoir(_ id: String, _ update: @escaping (inout Reservoir) -> Void) {
        state.mutateModel { m in
            guard let idx = m.reservoirs.firstIndex(where: { $0.id == id }) else { return }
            update(&m.reservoirs[idx])
        }
    }

    private func mutateTank(_ id: String, _ update: @escaping (inout Tank) -> Void) {
        state.mutateModel { m in
            guard let idx = m.tanks.firstIndex(where: { $0.id == id }) else { return }
            update(&m.tanks[idx])
        }
    }

    private func mutatePipe(_ id: String, _ update: @escaping (inout EPANETCore.Pipe) -> Void) {
        state.mutateModel { m in
            guard let idx = m.pipes.firstIndex(where: { $0.id == id }) else { return }
            update(&m.pipes[idx])
        }
    }

    private func mutatePump(_ id: String, _ update: @escaping (inout Pump) -> Void) {
        state.mutateModel { m in
            guard let idx = m.pumps.firstIndex(where: { $0.id == id }) else { return }
            update(&m.pumps[idx])
        }
    }

    private func mutateValve(_ id: String, _ update: @escaping (inout Valve) -> Void) {
        state.mutateModel { m in
            guard let idx = m.valves.firstIndex(where: { $0.id == id }) else { return }
            update(&m.valves[idx])
        }
    }

    private func mutateLabel(_ id: UUID, _ update: @escaping (inout MapLabel) -> Void) {
        state.mutateModel { m in
            guard let idx = m.labels.firstIndex(where: { $0.id == id }) else { return }
            update(&m.labels[idx])
        }
    }

    // MARK: - Element Editors (Matching exact EPANET 2.2 field order)

    @ViewBuilder
    private func junctionEditor(id: String) -> some View {
        if let j = state.model.junctions.first(where: { $0.id == id }) {
            idRow(label: "Junction ID", currentID: j.id, isNode: true)
            doubleRow("X-Coordinate", value: j.x) { v in mutateJunction(id) { $0.x = v } }
            doubleRow("Y-Coordinate", value: j.y) { v in mutateJunction(id) { $0.y = v } }
            textRow("Description", value: j.description) { v in mutateJunction(id) { $0.description = v } }
            textRow("Tag", value: j.tag) { v in mutateJunction(id) { $0.tag = v } }
            doubleRow("Elevation (\(units.headLabel))", value: j.elevation) { v in mutateJunction(id) { $0.elevation = v } }
            doubleRow("Base Demand (\(units.flowLabel))", value: j.baseDemand) { v in mutateJunction(id) { $0.baseDemand = v } }
            textRow("Demand Pattern", value: j.demandPattern) { v in mutateJunction(id) { $0.demandPattern = v } }
            doubleRow("Emitter Coeff.", value: j.emitterCoeff ?? 0) { v in mutateJunction(id) { $0.emitterCoeff = v == 0 ? nil : v } }
            doubleRow("Initial Quality", value: j.initialQuality) { v in mutateJunction(id) { $0.initialQuality = v } }
            nodeComputedRows(id: j.id)
        }
    }

    @ViewBuilder
    private func reservoirEditor(id: String) -> some View {
        if let r = state.model.reservoirs.first(where: { $0.id == id }) {
            idRow(label: "Reservoir ID", currentID: r.id, isNode: true)
            doubleRow("X-Coordinate", value: r.x) { v in mutateReservoir(id) { $0.x = v } }
            doubleRow("Y-Coordinate", value: r.y) { v in mutateReservoir(id) { $0.y = v } }
            textRow("Description", value: r.description) { v in mutateReservoir(id) { $0.description = v } }
            textRow("Tag", value: r.tag) { v in mutateReservoir(id) { $0.tag = v } }
            doubleRow("Total Head (\(units.headLabel))", value: r.totalHead) { v in mutateReservoir(id) { $0.totalHead = v } }
            textRow("Head Pattern", value: r.headPattern) { v in mutateReservoir(id) { $0.headPattern = v } }
            doubleRow("Initial Quality", value: r.initialQuality) { v in mutateReservoir(id) { $0.initialQuality = v } }
            nodeComputedRows(id: r.id)
        }
    }

    @ViewBuilder
    private func tankEditor(id: String) -> some View {
        if let t = state.model.tanks.first(where: { $0.id == id }) {
            idRow(label: "Tank ID", currentID: t.id, isNode: true)
            doubleRow("X-Coordinate", value: t.x) { v in mutateTank(id) { $0.x = v } }
            doubleRow("Y-Coordinate", value: t.y) { v in mutateTank(id) { $0.y = v } }
            textRow("Description", value: t.description) { v in mutateTank(id) { $0.description = v } }
            textRow("Tag", value: t.tag) { v in mutateTank(id) { $0.tag = v } }
            doubleRow("Elevation (\(units.headLabel))", value: t.elevation) { v in mutateTank(id) { $0.elevation = v } }
            doubleRow("Initial Level (\(units.headLabel))", value: t.initLevel) { v in mutateTank(id) { $0.initLevel = v } }
            doubleRow("Minimum Level (\(units.headLabel))", value: t.minLevel) { v in mutateTank(id) { $0.minLevel = v } }
            doubleRow("Maximum Level (\(units.headLabel))", value: t.maxLevel) { v in mutateTank(id) { $0.maxLevel = v } }
            doubleRow("Diameter (\(units.lengthLabel))", value: t.diameter) { v in mutateTank(id) { $0.diameter = v } }
            doubleRow("Minimum Volume", value: t.minVolume) { v in mutateTank(id) { $0.minVolume = v } }
            textRow("Volume Curve", value: t.volumeCurve) { v in mutateTank(id) { $0.volumeCurve = v } }
            pickerRow("Mixing Model", selection: Binding(
                get: { state.model.tanks.first(where: { $0.id == id })?.mixingModel ?? .mixed },
                set: { v in mutateTank(id) { $0.mixingModel = v } }
            ))
            doubleRow("Initial Quality", value: t.initialQuality) { v in mutateTank(id) { $0.initialQuality = v } }
            nodeComputedRows(id: t.id)
        }
    }

    @ViewBuilder
    private func pipeEditor(id: String) -> some View {
        if let p = state.model.pipes.first(where: { $0.id == id }) {
            idRow(label: "Pipe ID", currentID: p.id, isNode: false)
            readOnlyRow("Start Node", value: p.startNode)
            readOnlyRow("End Node", value: p.endNode)
            reverseLinkRow()
            textRow("Description", value: p.description) { v in mutatePipe(id) { $0.description = v } }
            textRow("Tag", value: p.tag) { v in mutatePipe(id) { $0.tag = v } }
            doubleRow("Length (\(units.lengthLabel))", value: p.length) { v in mutatePipe(id) { $0.length = v } }
            doubleRow("Diameter (\(units.diameterLabel))", value: p.diameter) { v in mutatePipe(id) { $0.diameter = v } }
            doubleRow("Roughness", value: p.roughness) { v in mutatePipe(id) { $0.roughness = v } }
            HStack {
                Text("Material Preset").font(.system(size: 11.5)).foregroundStyle(.secondary).frame(width: 125, alignment: .leading)
                Menu("Choose Material...") {
                    let formula = state.model.hydraulics.headlossFormula
                    let isSI = state.model.hydraulics.flowUnits.isSI
                    ForEach(PipeMaterialPreset.epanetPresets) { preset in
                        let r = preset.epanetRoughness(for: formula, isSI: isSI)
                        Button(String(format: "%@ (%.4g)", preset.name, r)) {
                            mutatePipe(id) { $0.roughness = r }
                        }
                    }
                }
                .controlSize(.small)
                Spacer()
            }
            doubleRow("Loss Coeff.", value: p.minorLoss) { v in mutatePipe(id) { $0.minorLoss = v } }
            pickerRow("Initial Status", selection: Binding(
                get: { state.model.pipes.first(where: { $0.id == id })?.initialStatus ?? .open },
                set: { v in mutatePipe(id) { $0.initialStatus = v } }
            ))
            linkComputedRows(id: p.id)
        }
    }

    @ViewBuilder
    private func pumpEditor(id: String) -> some View {
        if let p = state.model.pumps.first(where: { $0.id == id }) {
            idRow(label: "Pump ID", currentID: p.id, isNode: false)
            readOnlyRow("Start Node", value: p.startNode)
            readOnlyRow("End Node", value: p.endNode)
            reverseLinkRow()
            textRow("Description", value: p.description) { v in mutatePump(id) { $0.description = v } }
            textRow("Tag", value: p.tag) { v in mutatePump(id) { $0.tag = v } }
            textRow("Pump Curve", value: p.pumpCurve) { v in mutatePump(id) { $0.pumpCurve = v } }
            doubleRow("Power", value: p.power ?? 0) { v in mutatePump(id) { $0.power = v == 0 ? nil : v } }
            doubleRow("Speed", value: p.speed ?? 1.0) { v in mutatePump(id) { $0.speed = v == 1.0 ? nil : v } }
            textRow("Pattern", value: p.speedPattern) { v in mutatePump(id) { $0.speedPattern = v } }
            textRow("Initial Status", value: p.initialStatus) { v in mutatePump(id) { $0.initialStatus = v } }
            textRow("Efficiency Curve", value: p.efficiencyCurve) { v in mutatePump(id) { $0.efficiencyCurve = v } }
            linkComputedRows(id: p.id)
        }
    }

    @ViewBuilder
    private func valveEditor(id: String) -> some View {
        if let v = state.model.valves.first(where: { $0.id == id }) {
            idRow(label: "Valve ID", currentID: v.id, isNode: false)
            readOnlyRow("Start Node", value: v.startNode)
            readOnlyRow("End Node", value: v.endNode)
            reverseLinkRow()
            textRow("Description", value: v.description) { val in mutateValve(id) { $0.description = val } }
            textRow("Tag", value: v.tag) { val in mutateValve(id) { $0.tag = val } }
            doubleRow("Diameter (\(units.diameterLabel))", value: v.diameter) { val in mutateValve(id) { $0.diameter = val } }
            pickerRow("Type", selection: Binding(
                get: { state.model.valves.first(where: { $0.id == id })?.valveType ?? .prv },
                set: { val in mutateValve(id) { $0.valveType = val } }
            ))
            textRow("Setting", value: v.setting) { val in mutateValve(id) { $0.setting = val } }
            doubleRow("Loss Coeff.", value: v.minorLoss) { val in mutateValve(id) { $0.minorLoss = val } }
            pickerRow("Fixed Status", selection: Binding(
                get: { state.model.valves.first(where: { $0.id == id })?.fixedStatus ?? .none },
                set: { val in mutateValve(id) { $0.fixedStatus = val } }
            ))
            linkComputedRows(id: v.id)
        }
    }

    @ViewBuilder
    private func labelEditor(id: UUID) -> some View {
        if let l = state.model.labels.first(where: { $0.id == id }) {
            textRow("Text", value: l.text) { v in mutateLabel(id) { $0.text = v } }
            doubleRow("X-Coordinate", value: l.x) { v in mutateLabel(id) { $0.x = v } }
            doubleRow("Y-Coordinate", value: l.y) { v in mutateLabel(id) { $0.y = v } }
            textRow("Anchor Node", value: l.anchorNode) { v in mutateLabel(id) { $0.anchorNode = v } }
        }
    }

    // MARK: - Computed Output Rows (Classic Yellow/Tinted Read-Only Rows)

    @ViewBuilder
    private func nodeComputedRows(id: String) -> some View {
        if let res = state.results, res.succeeded {
            Divider().padding(.vertical, 4)
            resultRow("Actual Demand (\(units.flowLabel))", value: res.nodeValue(id: id, parameter: .demand, period: state.currentPeriod, model: state.model))
            resultRow("Total Head (\(units.headLabel))", value: res.nodeValue(id: id, parameter: .head, period: state.currentPeriod, model: state.model))
            resultRow("Pressure (\(units.pressureLabel))", value: res.nodeValue(id: id, parameter: .pressure, period: state.currentPeriod, model: state.model))
            if state.model.quality.analysisType != .none {
                let qu = NodeParameter.quality.unit(flowUnits: units, quality: state.model.quality)
                resultRow("Quality (\(qu))", value: res.nodeValue(id: id, parameter: .quality, period: state.currentPeriod, model: state.model))
            }
        }
    }

    @ViewBuilder
    private func linkComputedRows(id: String) -> some View {
        if let res = state.results, res.succeeded {
            Divider().padding(.vertical, 4)
            resultRow("Flow (\(units.flowLabel))", value: res.linkValue(id: id, parameter: .flow, period: state.currentPeriod, model: state.model))
            resultRow("Velocity (\(units.velocityLabel))", value: res.linkValue(id: id, parameter: .velocity, period: state.currentPeriod, model: state.model))
            resultRow("Unit Headloss (\(units.unitHeadlossLabel))", value: res.linkValue(id: id, parameter: .unitHeadloss, period: state.currentPeriod, model: state.model))
            resultRow("Friction Factor", value: res.linkValue(id: id, parameter: .frictionFactor, period: state.currentPeriod, model: state.model), digits: 3)
            if state.model.quality.analysisType != .none {
                resultRow("Quality", value: res.linkValue(id: id, parameter: .quality, period: state.currentPeriod, model: state.model))
            }
        }
    }

    // MARK: - Row Builders

    private func idRow(label: String, currentID: String, isNode: Bool) -> some View {
        IDEditField(label: label, id: currentID) { newID in
            let finalID = newID.trimmingCharacters(in: .whitespacesAndNewlines)
            // Probe on a copy first so a rejected rename (duplicate or invalid ID) leaves undo history and dirty flag alone.
            var probe = state.model
            let accepted = isNode
                ? probe.renameNode(from: currentID, to: finalID)
                : probe.renameLink(from: currentID, to: finalID)
            guard accepted else { return }
            state.mutateModel { m in
                _ = isNode
                    ? m.renameNode(from: currentID, to: finalID)
                    : m.renameLink(from: currentID, to: finalID)
            }
            if let sel = state.selectedElement {
                state.selectedElement = ElementSelection(kind: sel.kind, id: finalID)
            }
        }
    }

    private func textRow(_ label: String, value: String, onCommit: @escaping (String) -> Void) -> some View {
        BufferedTextRow(label: label, value: value, onCommit: onCommit)
    }

    private func doubleRow(_ label: String, value: Double, onCommit: @escaping (Double) -> Void) -> some View {
        NumericPropertyRow(label: label, value: value, onCommit: onCommit)
    }

    private func reverseLinkRow() -> some View {
        HStack {
            Spacer()
            Button {
                state.reverseSelectedLink()
            } label: {
                Label("Reverse Direction", systemImage: "arrow.left.arrow.right")
                    .font(.system(size: 11))
            }
            .controlSize(.small)
        }
    }

    private func readOnlyRow(_ label: String, value: String) -> some View {
        HStack {
            Text(label).font(.system(size: 11.5)).foregroundStyle(.secondary).frame(width: 125, alignment: .leading)
            Text(value)
                .font(.system(size: 11.5, design: .monospaced))
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 6)
                .padding(.vertical, 3)
                .background(Color.secondary.opacity(0.08), in: RoundedRectangle(cornerRadius: 4))
        }
    }

    private func resultRow(_ label: String, value: Double?, digits: Int = 2) -> some View {
        HStack {
            Text(label).font(.system(size: 11.5, weight: .medium)).frame(width: 125, alignment: .leading)
            Text(value.map { String(format: "%.\(digits)f", $0) } ?? "#N/A")
                .font(.system(size: 11.5, weight: .semibold, design: .monospaced))
                .frame(maxWidth: .infinity, alignment: .trailing)
                .padding(.horizontal, 6)
                .padding(.vertical, 3)
                .background(Color.yellow.opacity(0.16), in: RoundedRectangle(cornerRadius: 4))
        }
    }

    private func pickerRow<T: CaseIterable & Hashable & RawRepresentable & Identifiable>(_ label: String, selection: Binding<T>) -> some View where T.RawValue == String {
        HStack {
            Text(label).font(.system(size: 11.5)).foregroundStyle(.secondary).frame(width: 125, alignment: .leading)
            Picker("", selection: selection) {
                ForEach(Array(T.allCases)) { item in
                    Text(item.rawValue).tag(item)
                }
            }
            .labelsHidden()
            .controlSize(.small)
        }
    }
}

private struct BufferedTextRow: View {
    let label: String
    let value: String
    let onCommit: (String) -> Void
    @State private var draft: String = ""
    @FocusState private var isFocused: Bool

    var body: some View {
        HStack {
            Text(label).font(.system(size: 11.5)).foregroundStyle(.secondary).frame(width: 125, alignment: .leading)
            TextField("", text: $draft)
                .textFieldStyle(.roundedBorder)
                .controlSize(.small)
                .font(.system(size: 11.5))
                .focused($isFocused)
                .onAppear { draft = value }
                .onChange(of: value) { _, newVal in
                    if !isFocused && draft != newVal { draft = newVal }
                }
                .onChange(of: isFocused) { _, focused in
                    if !focused && draft != value { onCommit(draft) }
                }
                .onSubmit {
                    if draft != value { onCommit(draft) }
                }
        }
    }
}

private struct NumericPropertyRow: View {
    let label: String
    let value: Double
    let onCommit: (Double) -> Void
    @State private var draft: String = ""
    @FocusState private var isFocused: Bool

    var body: some View {
        HStack {
            Text(label).font(.system(size: 11.5)).foregroundStyle(.secondary).frame(width: 125, alignment: .leading)
            TextField("", text: $draft)
                .textFieldStyle(.roundedBorder)
                .controlSize(.small)
                .font(.system(size: 11.5, design: .monospaced))
                .focused($isFocused)
                .onAppear { draft = formatNum(value) }
                .onChange(of: value) { _, newVal in
                    if !isFocused {
                        draft = formatNum(newVal)
                    }
                }
                .onChange(of: isFocused) { _, focused in
                    if !focused { commit() }
                }
                .onSubmit { commit() }
        }
    }

    private func commit() {
        let trimmed = draft.trimmingCharacters(in: .whitespaces)
        if let v = Double(trimmed) {
            if abs(v - value) > 1e-12 {
                onCommit(v)
            }
        } else {
            draft = formatNum(value)
        }
    }

    private func formatNum(_ v: Double) -> String {
        if !v.isFinite { return "0" }
        if abs(v - v.rounded()) < 1e-6 && abs(v) < 1e12 {
            return String(format: "%.0f", v)
        }
        if abs(v) >= 1000 && abs(v) < 1e12 {
            return String(format: "%.2f", v)
        }
        return String(format: "%.6g", v)
    }
}

private struct IDEditField: View {
    let label: String
    let id: String
    let onRename: (String) -> Void
    @State private var draft: String = ""
    @FocusState private var isFocused: Bool

    var body: some View {
        HStack {
            Text(label).font(.system(size: 11.5, weight: .semibold)).frame(width: 125, alignment: .leading)
            TextField("", text: $draft)
                .textFieldStyle(.roundedBorder)
                .controlSize(.small)
                .font(.system(size: 11.5, weight: .semibold, design: .monospaced))
                .focused($isFocused)
                .onAppear { draft = id }
                .onChange(of: id) { _, newID in
                    if !isFocused { draft = newID }
                }
                .onChange(of: isFocused) { _, focused in
                    if !focused && draft != id { onRename(draft) }
                }
                .onSubmit {
                    if draft != id { onRename(draft) }
                }
        }
    }
}
