import SwiftUI
import AppKit
import UniformTypeIdentifiers
import EPANETCore

struct DXFImportSheet: View {
    @ObservedObject var state: AppState
    @Environment(\.dismiss) private var dismiss

    enum ImportTarget: String, CaseIterable, Identifiable {
        case swmmSubcatchments = "SWMM Subcatchments (Closed Polygons)"
        case swmmConduits = "SWMM Conduits & Manholes (Polylines)"
        case epanetPipes = "EPANET Water Pipes & Junctions (Polylines)"

        var id: String { rawValue }
    }

    @State private var preview: DXFImportPreview? = nil
    @State private var selectedLayers: Set<String> = []
    @State private var importTarget: ImportTarget = .swmmSubcatchments
    @State private var defaultPercentImperv: Double = 40.0
    @State private var defaultSlopePercent: Double = 1.0
    @State private var useLabelTextForIDs: Bool = true
    @State private var autoAssignOutlets: Bool = true
    @State private var snapTolerance: Double = 1.0
    @State private var defaultDiameterMM: Double = 300.0
    @State private var defaultRoughness: Double = 0.013
    @State private var errorMessage: String? = nil

    private var eligibleEntityCount: Int {
        guard let preview else { return 0 }
        return preview.layers
            .filter { selectedLayers.contains($0.name) }
            .reduce(0) { acc, l in
                switch importTarget {
                case .swmmSubcatchments: return acc + l.closedPolygonCount
                case .swmmConduits, .epanetPipes: return acc + l.openPolylineCount
                }
            }
    }

    var body: some View {
        VStack(spacing: 0) {
            // Header
            HStack(spacing: 10) {
                Image(systemName: "square.and.arrow.down.on.square")
                    .font(.title2)
                    .foregroundStyle(.teal)
                VStack(alignment: .leading, spacing: 2) {
                    Text("Import AutoCAD DXF (.dxf)")
                        .font(.headline)
                    Text("Import closed subcatchment polygons (e.g. UYU_SUBCATCHMENTS) or pipe/conduit polylines from ASCII DXF drawings")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
                Spacer()
                Button("Close") { dismiss() }
                    .keyboardShortcut(.cancelAction)
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 12)

            Divider()

            HStack(alignment: .top, spacing: 0) {
                // Left: File picker + Layer checklist
                VStack(alignment: .leading, spacing: 10) {
                    HStack {
                        Button {
                            chooseDXFFile()
                        } label: {
                            Label(preview == nil ? "Choose ASCII .dxf File..." : "Change .dxf File...", systemImage: "doc.badge.plus")
                        }
                        .buttonStyle(.borderedProminent)
                        .tint(.teal)

                        if let preview {
                            Text(preview.fileName)
                                .font(.caption.weight(.medium))
                                .lineLimit(1)
                                .truncationMode(.middle)
                        }
                        Spacer()
                    }

                    if let errorMessage {
                        HStack(alignment: .top, spacing: 6) {
                            Image(systemName: "exclamationmark.triangle.fill")
                                .foregroundStyle(.orange)
                            Text(errorMessage)
                                .font(.caption)
                                .foregroundStyle(.secondary)
                        }
                        .padding(8)
                        .background(Color.orange.opacity(0.10))
                        .clipShape(RoundedRectangle(cornerRadius: 6))
                    }

                    if let preview {
                        HStack {
                            Text("DXF Layers (\(preview.layers.count))")
                                .font(.caption.weight(.semibold))
                                .foregroundStyle(.secondary)
                            Spacer()
                            Button("Select All") {
                                selectedLayers = Set(preview.layers.map(\.name))
                            }
                            .buttonStyle(.borderless)
                            .font(.caption2)
                            Button("Clear") {
                                selectedLayers.removeAll()
                            }
                            .buttonStyle(.borderless)
                            .font(.caption2)
                        }

                        List {
                            ForEach(preview.layers) { layer in
                                let isSelected = selectedLayers.contains(layer.name)
                                HStack(spacing: 8) {
                                    Toggle("", isOn: Binding(
                                        get: { isSelected },
                                        set: { on in
                                            if on { selectedLayers.insert(layer.name) }
                                            else { selectedLayers.remove(layer.name) }
                                        }
                                    ))
                                    .labelsHidden()
                                    .toggleStyle(.checkbox)

                                    VStack(alignment: .leading, spacing: 1) {
                                        Text(layer.name)
                                            .font(.caption.monospaced().weight(layer.name.uppercased() == "UYU_SUBCATCHMENTS" ? .semibold : .regular))
                                            .foregroundStyle(layer.name.uppercased() == "UYU_SUBCATCHMENTS" ? .teal : .primary)
                                        Text("\(layer.closedPolygonCount) polygons • \(layer.openPolylineCount) polylines • \(layer.textCount) labels")
                                            .font(.caption2)
                                            .foregroundStyle(.secondary)
                                    }
                                    Spacer()
                                }
                                .padding(.vertical, 2)
                            }
                        }
                        .listStyle(.bordered)
                    } else {
                        Spacer()
                        VStack(spacing: 8) {
                            Image(systemName: "pentagon")
                                .font(.system(size: 32))
                                .foregroundStyle(.tertiary)
                            Text("Select an ASCII DXF file to inspect its layers.")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                            Text("Supports LWPOLYLINE, POLYLINE/VERTEX, LINE, CIRCLE, and TEXT entities.")
                                .font(.caption2)
                                .foregroundStyle(.tertiary)
                        }
                        .frame(maxWidth: .infinity)
                        Spacer()
                    }
                }
                .padding(14)
                .frame(width: 420)

                Divider()

                // Right: Import target & engineering defaults
                VStack(alignment: .leading, spacing: 12) {
                    GroupBox("Import Target") {
                        VStack(alignment: .leading, spacing: 8) {
                            Picker("Import as", selection: $importTarget) {
                                ForEach(ImportTarget.allCases) { target in
                                    Text(target.rawValue).tag(target)
                                }
                            }
                            .pickerStyle(.radioGroup)
                            .font(.caption)
                            .onChange(of: importTarget) { _, newTarget in
                                applyDefaultsForTarget(newTarget)
                            }
                        }
                        .padding(4)
                    }

                    if importTarget == .swmmSubcatchments {
                        GroupBox("Subcatchment Hydrology Defaults") {
                            VStack(alignment: .leading, spacing: 8) {
                                HStack {
                                    Text("Default % Impervious")
                                        .font(.caption)
                                    Spacer()
                                    TextField("", value: $defaultPercentImperv, format: .number)
                                        .textFieldStyle(.roundedBorder)
                                        .frame(width: 72)
                                }
                                HStack {
                                    Text("Default Slope (%)")
                                        .font(.caption)
                                    Spacer()
                                    TextField("", value: $defaultSlopePercent, format: .number)
                                        .textFieldStyle(.roundedBorder)
                                        .frame(width: 72)
                                }
                                Toggle("Auto-assign outlet to nearest SWMM node", isOn: $autoAssignOutlets)
                                    .font(.caption)
                                Toggle("Read IDs from labels inside polygons (UYU_SUBCATCHMENT_LABELS)", isOn: $useLabelTextForIDs)
                                    .font(.caption)
                                Text("Area and characteristic overland flow width are calculated automatically from each polygon's geometry.")
                                    .font(.caption2)
                                    .foregroundStyle(.secondary)
                            }
                            .padding(4)
                        }
                    } else {
                        GroupBox(importTarget == .swmmConduits ? "Conduit & Manhole Defaults" : "Pipe & Junction Defaults") {
                            VStack(alignment: .leading, spacing: 8) {
                                HStack {
                                    Text("Endpoint Snap Tolerance")
                                        .font(.caption)
                                    Spacer()
                                    TextField("", value: $snapTolerance, format: .number)
                                        .textFieldStyle(.roundedBorder)
                                        .frame(width: 72)
                                }
                                HStack {
                                    Text("Default Diameter (mm)")
                                        .font(.caption)
                                    Spacer()
                                    TextField("", value: $defaultDiameterMM, format: .number)
                                        .textFieldStyle(.roundedBorder)
                                        .frame(width: 72)
                                }
                                HStack {
                                    Text(importTarget == .swmmConduits ? "Manning's n" : "Roughness (C / e)")
                                        .font(.caption)
                                    Spacer()
                                    TextField("", value: $defaultRoughness, format: .number)
                                        .textFieldStyle(.roundedBorder)
                                        .frame(width: 72)
                                }
                                Text("Open polylines are converted to links with intermediate bend vertices preserved; shared endpoints within tolerance snap to a single node.")
                                    .font(.caption2)
                                    .foregroundStyle(.secondary)
                            }
                            .padding(4)
                        }
                    }

                    if let b = preview?.bounds {
                        HStack(spacing: 6) {
                            Image(systemName: "viewfinder")
                                .foregroundStyle(.secondary)
                            Text(String(format: "DXF Extents: X [%.1f … %.1f], Y [%.1f … %.1f]", b.minX, b.maxX, b.minY, b.maxY))
                                .font(.caption2.monospacedDigit())
                                .foregroundStyle(.secondary)
                        }
                    }

                    Spacer()

                    Divider()

                    HStack {
                        Text(preview == nil ? "No file loaded" : "\(eligibleEntityCount) eligible entities selected")
                            .font(.caption)
                            .foregroundStyle(eligibleEntityCount > 0 ? .primary : .secondary)
                        Spacer()
                        Button("Cancel") { dismiss() }
                        Button {
                            performImport()
                        } label: {
                            Label("Import into Project", systemImage: "square.and.arrow.down")
                        }
                        .buttonStyle(.borderedProminent)
                        .tint(.teal)
                        .disabled(preview == nil || eligibleEntityCount == 0)
                    }
                }
                .padding(14)
                .frame(minWidth: 340, maxWidth: .infinity)
            }
        }
        .frame(width: 800, height: 540)
        .onAppear {
            if state.engineMode == .epanet {
                importTarget = .epanetPipes
                defaultDiameterMM = 150.0
                defaultRoughness = 130.0
            } else {
                importTarget = .swmmSubcatchments
                defaultDiameterMM = 300.0
                defaultRoughness = 0.013
            }
        }
    }

    private func applyDefaultsForTarget(_ target: ImportTarget) {
        switch target {
        case .swmmSubcatchments:
            if let preview { selectedLayers = preview.defaultSubcatchmentLayers }
        case .swmmConduits:
            defaultDiameterMM = 300.0
            defaultRoughness = 0.013
            if let preview { selectedLayers = preview.defaultPipeLayers }
        case .epanetPipes:
            defaultDiameterMM = 150.0
            defaultRoughness = 130.0
            if let preview { selectedLayers = preview.defaultPipeLayers }
        }
    }

    private func chooseDXFFile() {
        let panel = NSOpenPanel()
        panel.title = "Open AutoCAD ASCII DXF"
        panel.allowedContentTypes = [UTType(filenameExtension: "dxf") ?? .plainText]
        panel.allowsMultipleSelection = false
        guard panel.runModal() == .OK, let url = panel.url else { return }

        do {
            let inspected = try DXFImporter().inspect(url: url)
            preview = inspected
            errorMessage = nil
            switch importTarget {
            case .swmmSubcatchments:
                selectedLayers = inspected.defaultSubcatchmentLayers
            case .swmmConduits, .epanetPipes:
                selectedLayers = inspected.defaultPipeLayers
            }
        } catch {
            preview = nil
            selectedLayers = []
            errorMessage = error.localizedDescription
        }
    }

    private func performImport() {
        guard let preview else { return }
        let importer = DXFImporter()

        switch importTarget {
        case .swmmSubcatchments:
            if state.engineMode != .swmm {
                state.engineMode = .swmm
            }
            let opts = DXFSubcatchmentImportOptions(
                selectedLayers: selectedLayers,
                defaultPercentImperv: defaultPercentImperv,
                defaultSlopePercent: defaultSlopePercent,
                useLabelTextForIDs: useLabelTextForIDs,
                autoAssignOutlets: autoAssignOutlets
            )
            var result = DXFImportResult()
            state.mutateSWMM { m in
                result = importer.importSubcatchments(from: preview.document, into: &m, options: opts, crs: state.projectCRS)
            }
            state.mapOptions.showSubcatchments = true
            state.requestFullExtent()
            state.lastRunMessage = "Imported \(result.subcatchmentsAdded) subcatchment(s) from \(preview.fileName)" + (result.skippedDegenerate > 0 ? " (\(result.skippedDegenerate) skipped)" : "")
            dismiss()

        case .swmmConduits:
            if state.engineMode != .swmm {
                state.engineMode = .swmm
            }
            let opts = DXFPipeImportOptions(
                selectedLayers: selectedLayers,
                snapTolerance: snapTolerance,
                defaultDiameterMM: defaultDiameterMM,
                defaultRoughness: defaultRoughness
            )
            var result = DXFImportResult()
            state.mutateSWMM { m in
                result = importer.importSWMMConduits(from: preview.document, into: &m, options: opts)
            }
            state.requestFullExtent()
            state.lastRunMessage = "Imported \(result.linksAdded) conduit(s) & \(result.nodesAdded) manhole(s) from \(preview.fileName)"
            dismiss()

        case .epanetPipes:
            if state.engineMode != .epanet {
                state.engineMode = .epanet
            }
            let opts = DXFPipeImportOptions(
                selectedLayers: selectedLayers,
                snapTolerance: snapTolerance,
                defaultDiameterMM: defaultDiameterMM,
                defaultRoughness: defaultRoughness
            )
            var result = DXFImportResult()
            state.mutateModel { m in
                result = importer.importEPANETPipes(from: preview.document, into: &m, options: opts)
            }
            state.requestFullExtent()
            state.lastRunMessage = "Imported \(result.linksAdded) pipe(s) & \(result.nodesAdded) junction(s) from \(preview.fileName)"
            dismiss()
        }
    }
}
