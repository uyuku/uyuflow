import SwiftUI
import EPANETCore

/// T3 / T4 / T6 / T7: Interactive Get Altitudes preview, diff table, source switching,
/// threshold highlighting, derived-data outcome selector, failure report, and one-step undo.
public struct ElevationFetchSheet: View {
    @ObservedObject var state: AppState
    @Environment(\.dismiss) private var dismiss

    @State private var selectedSource: ElevationSourceID = ElevationService().resolvedSourceID(for: MapAPISettingsStore.current)
    @State private var preview: ElevationFetchPreview? = nil
    @State private var isLoading: Bool = false
    @State private var errorMessage: String? = nil

    /// Q1 (unanswered): Engineer-set delta highlight threshold (m/ft). Blank by default — no invented default.
    @State private var deltaThresholdText: String = ""
    @State private var selectedNodeIDs: Set<String> = []
    @State private var overriddenPumpValveNodeIDs: Set<String> = []
    @State private var pendingPumpValveOverrideNodeID: String? = nil
    @State private var showUnknownApplyAllConfirm: Bool = false
    @State private var showUnknownSelectedConfirm: Bool = false

    /// Q3 (unanswered): Engineer must explicitly choose a T4 outcome when derived data exists.
    @State private var selectedDerivedOutcome: ElevationDerivedDataOutcome? = nil

    /// Q4 (unanswered): Optional street smoothing documented and off by default.
    @State private var smoothingAlongStreetsEnabled: Bool = false

    @State private var statusBanner: String? = nil

    public init(state: AppState) {
        self.state = state
    }

    private var parsedDeltaThreshold: Double? {
        let trimmed = deltaThresholdText.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, let v = Double(trimmed), v >= 0 else { return nil }
        return v
    }

    private var activeSourceDescriptor: ElevationSourceDescriptor {
        ElevationSourceDescriptor.descriptor(for: selectedSource)
    }

    private var hasUndoAvailable: Bool {
        state.engineMode == .swmm ? (state.lastSWMMElevationUndo != nil) : (state.lastEPANETElevationUndo != nil)
    }

    private var canConfirmApply: Bool {
        guard let p = preview, !isLoading else { return false }
        if p.hasDerivedData && selectedDerivedOutcome == nil { return false }
        return !p.applicableNodeIDs.isEmpty || (p.hasDerivedData && selectedDerivedOutcome == .block)
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            headerBar
            sourceControlsBar

            if let p = preview {
                sourceMetadataStrip(p)

                if p.spacingBelowSourceResolution, let warn = p.spacingWarning {
                    HStack(alignment: .top, spacing: 8) {
                        Image(systemName: "exclamationmark.triangle.fill")
                            .foregroundStyle(.orange)
                        Text(warn)
                            .font(.callout)
                    }
                    .padding(10)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(Color.orange.opacity(0.12))
                    .clipShape(RoundedRectangle(cornerRadius: 8))
                }

                if p.isSourceSwitch, let prevSrc = p.previousSourceName {
                    HStack(spacing: 8) {
                        Image(systemName: "arrow.left.arrow.right.circle.fill")
                            .foregroundStyle(.blue)
                        Text("Source switch preview: comparing \(prevSrc) -> \(p.source.name). Changes apply only on confirm.")
                            .font(.callout)
                    }
                    .padding(8)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(Color.blue.opacity(0.10))
                    .clipShape(RoundedRectangle(cornerRadius: 8))
                }

                if p.hasDerivedData {
                    derivedDataOutcomeBox
                }

                diffTable(p)

                if !p.failures.isEmpty {
                    failuresBox(p.failures)
                }
            } else if isLoading {
                VStack(spacing: 10) {
                    ProgressView()
                    Text("Fetching elevation preview from \(activeSourceDescriptor.name)...")
                        .foregroundStyle(.secondary)
                }
                .frame(maxWidth: .infinity, minHeight: 220)
            } else if let err = errorMessage {
                Text(err)
                    .foregroundStyle(.red)
                    .frame(maxWidth: .infinity, minHeight: 160, alignment: .center)
            }

            if let banner = statusBanner {
                Text(banner)
                    .font(.callout)
                    .foregroundStyle(.secondary)
            }

            footerBar
        }
        .padding(18)
        .frame(minWidth: 820, minHeight: 600)
        .task {
            await loadPreview()
        }
        .onChange(of: selectedSource) { _, _ in
            Task { await loadPreview() }
        }
        .alert("Override Pump/Valve-Connected Junction?", isPresented: Binding(get: { pendingPumpValveOverrideNodeID != nil }, set: { if !$0 { pendingPumpValveOverrideNodeID = nil } })) {
            Button("Cancel", role: .cancel) { pendingPumpValveOverrideNodeID = nil }
            Button("Unlock & Select Node", role: .destructive) {
                if let nid = pendingPumpValveOverrideNodeID {
                    overriddenPumpValveNodeIDs.insert(nid)
                    selectedNodeIDs.insert(nid)
                }
                pendingPumpValveOverrideNodeID = nil
            }
        } message: {
            if let nid = pendingPumpValveOverrideNodeID {
                Text("Node \(nid) is directly connected to a pump or valve and is non-writable by default so station/control levels are not overwritten by ground DEM data. Unlock this node for fetch overwrite?")
            }
        }
        .alert("Unknown-Origin Legacy Nodes Present", isPresented: $showUnknownApplyAllConfirm) {
            Button("Cancel", role: .cancel) {}
            Button("Skip Unknown-Origin Nodes") {
                applyPreview(nodeSubset: nil, allowOverwriteUnknown: false)
            }
            Button("Overwrite Unknown-Origin Nodes Too", role: .destructive) {
                applyPreview(nodeSubset: nil, allowOverwriteUnknown: true)
            }
        } message: {
            let count = preview?.unknownOriginNodeIDs.count ?? 0
            Text("\(count) legacy node(s) have unknown provenance (unselected by default). Choose whether to skip them or explicitly confirm overwriting them.")
        }
        .alert("Confirm Overwriting Unknown-Origin Nodes", isPresented: $showUnknownSelectedConfirm) {
            Button("Cancel", role: .cancel) {}
            Button("Overwrite Selected", role: .destructive) {
                applyPreview(nodeSubset: selectedNodeIDs, allowOverwriteUnknown: true)
            }
        } message: {
            let count = selectedNodeIDs.intersection(preview?.unknownOriginNodeIDs ?? []).count
            Text("Your selection includes \(count) legacy node(s) with unknown provenance. Confirm that you want to overwrite their elevations?")
        }
    }

    // MARK: - Sections

    private var headerBar: some View {
        HStack {
            VStack(alignment: .leading, spacing: 2) {
                Text("Get Altitudes — Elevation Preview & Diff")
                    .font(.title3.bold())
                Text(state.engineMode == .swmm
                     ? "SWMM ground elevation update (inverts, rims, depths, and outfall inverts are protected)."
                     : "EPANET junction ground update (reservoir heads, tank levels, and manual nodes are protected).")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            Spacer()
            if hasUndoAvailable {
                Button {
                    state.undoLastElevationApply()
                    statusBanner = "Restored previous elevations and provenance (one-step undo)."
                    Task { await loadPreview() }
                } label: {
                    Label("Undo Last Apply", systemImage: "arrow.uturn.backward")
                }
            }
        }
    }

    private var sourceControlsBar: some View {
        HStack(spacing: 14) {
            Picker("Source", selection: $selectedSource) {
                ForEach(ElevationSourceDescriptor.catalog) { desc in
                    let resStr = desc.resolutionMeters > 0 ? String(format: "%.0f m", desc.resolutionMeters) : "variable"
                    Text("\(desc.name) (\(resStr))").tag(desc.id)
                }
            }
            .frame(maxWidth: 340)

            HStack(spacing: 6) {
                Text("Highlight |Δ| >")
                    .font(.callout)
                TextField("none", text: $deltaThresholdText)
                    .textFieldStyle(.roundedBorder)
                    .frame(width: 72)
                Text(preview?.units ?? "m")
                    .font(.callout)
                    .foregroundStyle(.secondary)
            }
            .help("Optional engineer-set threshold. Leave blank for no delta highlighting.")

            Toggle("Smooth along streets", isOn: $smoothingAlongStreetsEnabled)
                .disabled(true)
                .help("Optional street-profile smoothing is off by default pending engineer method specification (Q4).")

            Spacer()

            Button {
                Task { await loadPreview() }
            } label: {
                Label("Refresh", systemImage: "arrow.clockwise")
            }
            .disabled(isLoading)
        }
    }

    private func sourceMetadataStrip(_ p: ElevationFetchPreview) -> some View {
        HStack(spacing: 16) {
            Label("\(p.source.name)", systemImage: "mountain.2")
            Label(p.source.resolutionMeters > 0 ? String(format: "%.0f m grid", p.source.resolutionMeters) : "Variable resolution", systemImage: "square.grid.3x3")
            Label(p.source.modelTypeLabel, systemImage: p.source.isSurfaceModel ? "building.2" : "globe.europe.africa")
            Label("Datum: \(p.source.verticalReference) (\(p.units), no auto-conversion)", systemImage: "ruler")
            Spacer()
            if let med = p.medianNodeSpacingMeters {
                Text(String(format: "Median spacing: %.1f m", med))
                    .foregroundStyle(p.spacingBelowSourceResolution ? .orange : .secondary)
            }
        }
        .font(.caption)
        .padding(.horizontal, 10)
        .padding(.vertical, 6)
        .background(Color.secondary.opacity(0.08))
        .clipShape(RoundedRectangle(cornerRadius: 6))
    }

    private var derivedDataOutcomeBox: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("Derived Data Present — Choose Explicit Outcome (Required)")
                .font(.callout.bold())
            HStack(spacing: 12) {
                ForEach(ElevationDerivedDataOutcome.allCases) { outcome in
                    Button {
                        selectedDerivedOutcome = outcome
                    } label: {
                        HStack(spacing: 6) {
                            Image(systemName: selectedDerivedOutcome == outcome ? "largecircle.fill.circle" : "circle")
                            Text(outcome.displayName)
                                .font(.callout)
                        }
                        .padding(.horizontal, 10)
                        .padding(.vertical, 6)
                        .background(selectedDerivedOutcome == outcome ? Color.accentColor.opacity(0.16) : Color.secondary.opacity(0.08))
                        .clipShape(RoundedRectangle(cornerRadius: 6))
                    }
                    .buttonStyle(.plain)
                }
            }
        }
        .padding(10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Color.yellow.opacity(0.10))
        .clipShape(RoundedRectangle(cornerRadius: 8))
    }

    private func diffTable(_ p: ElevationFetchPreview) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            if !p.unknownOriginNodeIDs.isEmpty {
                HStack(spacing: 6) {
                    Image(systemName: "questionmark.circle.fill")
                        .foregroundStyle(.orange)
                    Text("\(p.unknownOriginNodeIDs.count) legacy node(s) have unknown provenance — unselected by default and never overwritten by Apply All without explicit confirmation.")
                        .font(.caption)
                }
                .padding(6)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Color.orange.opacity(0.10))
                .clipShape(RoundedRectangle(cornerRadius: 6))
            }

            HStack {
                let highlightedCount = p.highlightedNodeIDs(threshold: parsedDeltaThreshold).count
                Text("Preview Rows: \(p.rows.count) total • \(p.defaultSelectedNodeIDs.count) default writable • \(selectedNodeIDs.count) selected"
                     + (parsedDeltaThreshold != nil ? " • \(highlightedCount) above threshold" : ""))
                    .font(.caption)
                    .foregroundStyle(.secondary)
                Spacer()
                Button("Select Default Writable") {
                    selectedNodeIDs = p.defaultSelectedNodeIDs
                }
                .controlSize(.small)
                Button("Clear Selection") {
                    selectedNodeIDs.removeAll()
                }
                .controlSize(.small)
            }

            ScrollView {
                LazyVStack(spacing: 0) {
                    // Header row
                    HStack(spacing: 8) {
                        Text("").frame(width: 24)
                        Text("Node ID").frame(width: 90, alignment: .leading)
                        Text("Element").frame(width: 110, alignment: .leading)
                        Text("Old (\(p.units))").frame(width: 80, alignment: .trailing)
                        Text("New (\(p.units))").frame(width: 80, alignment: .trailing)
                        Text("Delta").frame(width: 75, alignment: .trailing)
                        Text("Old Origin").frame(width: 85, alignment: .leading)
                        Text("Status / Note").frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .font(.caption.bold())
                    .padding(.horizontal, 8)
                    .padding(.vertical, 6)
                    .background(Color.secondary.opacity(0.12))

                    ForEach(p.rows) { row in
                        let isHighlighted = row.exceedsThreshold(parsedDeltaThreshold)
                        let isOverridden = overriddenPumpValveNodeIDs.contains(row.nodeID)
                        HStack(spacing: 8) {
                            if row.canApply || (row.isPumpOrValveOverrideable && isOverridden) {
                                Toggle("", isOn: Binding(
                                    get: { selectedNodeIDs.contains(row.nodeID) },
                                    set: { on in
                                        if on { selectedNodeIDs.insert(row.nodeID) } else { selectedNodeIDs.remove(row.nodeID) }
                                    }
                                ))
                                .labelsHidden()
                                .frame(width: 24)
                            } else if row.isPumpOrValveOverrideable {
                                Button {
                                    pendingPumpValveOverrideNodeID = row.nodeID
                                } label: {
                                    Image(systemName: "lock.trianglebadge.exclamationmark.fill")
                                        .font(.caption2)
                                        .foregroundStyle(.orange)
                                }
                                .buttonStyle(.plain)
                                .help("Pump/valve-connected junction: click to override with confirmation")
                                .frame(width: 24)
                            } else {
                                Image(systemName: "lock.fill")
                                    .font(.caption2)
                                    .foregroundStyle(.secondary)
                                    .frame(width: 24)
                            }

                            Text(row.nodeID).font(.system(.caption, design: .monospaced)).frame(width: 90, alignment: .leading)
                            Text(row.elementLabel).font(.caption).frame(width: 110, alignment: .leading)
                            Text(row.oldValue.map { String(format: "%.2f", $0) } ?? "—").font(.system(.caption, design: .monospaced)).frame(width: 80, alignment: .trailing)
                            Text(row.newValue.map { String(format: "%.2f", $0) } ?? "—").font(.system(.caption, design: .monospaced)).frame(width: 80, alignment: .trailing)
                            Text(row.delta.map { String(format: "%+.2f", $0) } ?? "—")
                                .font(.system(.caption, design: .monospaced))
                                .foregroundStyle(isHighlighted ? .orange : .primary)
                                .frame(width: 75, alignment: .trailing)
                            Text(row.oldOrigin?.rawValue ?? "empty").font(.caption).frame(width: 85, alignment: .leading)
                            Text(isOverridden ? "Overridden by engineer (pump/valve end)" : (row.skipReason ?? (isHighlighted ? "Exceeds delta threshold" : "Writable")))
                                .font(.caption)
                                .foregroundStyle((row.canApply || isOverridden) ? (isHighlighted ? .orange : .secondary) : .secondary)
                                .lineLimit(1)
                                .frame(maxWidth: .infinity, alignment: .leading)
                        }
                        .padding(.horizontal, 8)
                        .padding(.vertical, 4)
                        .background(isHighlighted ? Color.orange.opacity(0.14) : Color.clear)
                        Divider()
                    }
                }
            }
            .frame(minHeight: 220, maxHeight: 320)
            .overlay(RoundedRectangle(cornerRadius: 6).stroke(Color.secondary.opacity(0.25)))
        }
    }

    private func failuresBox(_ failures: [ElevationFetchFailure]) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text("Fetch Failures / Rejected Values (\(failures.count)) — Existing Values Left Unchanged")
                .font(.caption.bold())
                .foregroundStyle(.red)
            ScrollView {
                VStack(alignment: .leading, spacing: 2) {
                    ForEach(failures) { f in
                        Text("• \(f.nodeID): \(f.reason)")
                            .font(.caption)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .frame(maxHeight: 70)
        }
        .padding(8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Color.red.opacity(0.08))
        .clipShape(RoundedRectangle(cornerRadius: 6))
    }

    private var footerBar: some View {
        HStack {
            Button("Close") { dismiss() }
                .keyboardShortcut(.cancelAction)
            Spacer()
            Button("Apply Selected (\(selectedNodeIDs.count))") {
                let unknownSelected = selectedNodeIDs.intersection(preview?.unknownOriginNodeIDs ?? [])
                if !unknownSelected.isEmpty {
                    showUnknownSelectedConfirm = true
                } else {
                    applyPreview(nodeSubset: selectedNodeIDs, allowOverwriteUnknown: false)
                }
            }
            .disabled(!canConfirmApply || (selectedNodeIDs.isEmpty && !(preview?.hasDerivedData == true && selectedDerivedOutcome == .block)))

            Button("Apply All Writable") {
                if !(preview?.unknownOriginNodeIDs.isEmpty ?? true) {
                    showUnknownApplyAllConfirm = true
                } else {
                    applyPreview(nodeSubset: nil, allowOverwriteUnknown: false)
                }
            }
            .buttonStyle(.borderedProminent)
            .disabled(!canConfirmApply)
        }
    }

    // MARK: - Actions

    private func loadPreview() async {
        await MainActor.run {
            isLoading = true
            errorMessage = nil
        }
        let service = ElevationService()
        let crs = state.projectCRS
        let src = selectedSource
        let result: ElevationFetchPreview
        if state.engineMode == .swmm {
            result = await service.previewSWMM(model: state.swmmModel, crs: crs, sourceID: src)
        } else {
            result = await service.previewEPANET(model: state.model, crs: crs, sourceID: src)
        }
        await MainActor.run {
            self.preview = result
            self.selectedNodeIDs = result.defaultSelectedNodeIDs
            self.overriddenPumpValveNodeIDs = []
            self.isLoading = false
        }
    }

    private func applyPreview(nodeSubset: Set<String>?, allowOverwriteUnknown: Bool) {
        guard let p = preview else { return }
        let outcome = p.hasDerivedData ? (selectedDerivedOutcome ?? .block) : .updateGroundMarkStale
        let standard = state.designStandard
        if state.engineMode == .swmm {
            let applied = ElevationService.applySWMMPreview(
                p,
                to: state.swmmModel,
                selectedNodeIDs: nodeSubset,
                outcome: outcome,
                standard: standard,
                allowOverwriteUnknown: allowOverwriteUnknown
            )
            state.lastSWMMElevationUndo = applied.undoSnapshot
            if !applied.wasBlocked {
                state.mutateSWMM { m in m = applied.model }
                if let redesign = applied.designResult {
                    state.swmmResults = redesign.results
                    state.lastSWMMAutoDesignResult = redesign
                }
            }
            state.lastRunMessage = applied.message
            statusBanner = applied.message
        } else {
            let applied = ElevationService.applyEPANETPreview(
                p,
                to: state.model,
                selectedNodeIDs: nodeSubset,
                outcome: outcome,
                standard: standard,
                allowOverwriteUnknown: allowOverwriteUnknown,
                overridePumpOrValveNodeIDs: overriddenPumpValveNodeIDs
            )
            state.lastEPANETElevationUndo = applied.undoSnapshot
            if !applied.wasBlocked {
                state.mutateModel { m in m = applied.model }
                if let redesign = applied.designResult {
                    state.results = redesign.results
                    state.lastEPANETAutoDesignResult = redesign
                }
            }
            state.lastRunMessage = applied.message
            statusBanner = applied.message
        }
    }
}
