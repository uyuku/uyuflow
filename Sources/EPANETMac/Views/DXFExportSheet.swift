import SwiftUI
import AppKit
import UniformTypeIdentifiers
import EPANETCore

struct DXFExportSheet: View {
    @ObservedObject var state: AppState
    @Environment(\.dismiss) private var dismiss

    @State private var options = DXFExportOptions()
    @State private var statusMessage: String? = nil

    private var isSWMM: Bool { state.engineMode == .swmm }
    private var osmData: OSMExtractedData? { state.lastExtractedOSMData }

    private var liveBOQ: DXFBillOfQuantities {
        let exporter = DXFExporter()
        if isSWMM {
            return exporter.computeBOQ(swmmModel: state.swmmModel, crs: state.projectCRS, osmData: osmData, options: options)
        } else {
            return exporter.computeBOQ(model: state.model, crs: state.projectCRS, osmData: osmData, options: options)
        }
    }

    var body: some View {
        let boq = liveBOQ
        VStack(spacing: 0) {
            // Header
            HStack(spacing: 10) {
                Image(systemName: "square.on.square.dashed")
                    .font(.title2)
                    .foregroundStyle(.blue)
                VStack(alignment: .leading, spacing: 2) {
                    Text("Export AutoCAD DXF (R2000 / AC1015)")
                        .font(.headline)
                    Text("1:1 true-meter CAD drawing with standardized municipal layers, perpendicular building taps, hydrants & BOQ")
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
                // Left: Export Settings & Layer Toggles
                ScrollView {
                    VStack(alignment: .leading, spacing: 12) {
                        GroupBox("Title Block & Project Metadata") {
                            VStack(spacing: 6) {
                                HStack {
                                    Text("Project Name").font(.caption).frame(width: 95, alignment: .leading)
                                    TextField("Project title", text: $options.projectName)
                                        .textFieldStyle(.roundedBorder)
                                }
                                HStack {
                                    Text("Drawing No.").font(.caption).frame(width: 95, alignment: .leading)
                                    TextField("HYD-001", text: $options.drawingNumber)
                                        .textFieldStyle(.roundedBorder)
                                }
                                HStack {
                                    Text("Engineer").font(.caption).frame(width: 95, alignment: .leading)
                                    TextField("Optional", text: $options.engineerName)
                                        .textFieldStyle(.roundedBorder)
                                }
                            }
                            .padding(4)
                        }

                        GroupBox("Hydraulic & Municipal Appurtenances") {
                            VStack(alignment: .leading, spacing: 6) {
                                Toggle(isSWMM ? "Gravity Conduits & Manholes (UYU_PIPES_MAINS)" : "Pressurized Mains & Nodes (UYU_PIPES_MAINS)", isOn: $options.includeMains)
                                if isSWMM {
                                    Toggle("Stormwater Subcatchment Polygons (UYU_SUBCATCHMENTS)", isOn: $options.includeSubcatchments)
                                }
                                Toggle("Perpendicular Pipe-to-Building Laterals & Meter Boxes", isOn: $options.includeServiceLaterals)
                                    .disabled(osmData == nil || (osmData?.buildings.isEmpty ?? true))
                                if options.includeServiceLaterals && !(osmData?.buildings.isEmpty ?? true) {
                                    HStack {
                                        Text("Lateral DN (mm)").font(.caption).foregroundStyle(.secondary)
                                        TextField("", value: $options.lateralDiameterMM, format: .number)
                                            .textFieldStyle(.roundedBorder)
                                            .frame(width: 64)
                                        Spacer()
                                        Text("Max Tap (m)").font(.caption).foregroundStyle(.secondary)
                                        TextField("", value: $options.maxLateralDistanceMeters, format: .number)
                                            .textFieldStyle(.roundedBorder)
                                            .frame(width: 64)
                                    }
                                    .padding(.leading, 18)
                                }

                                if !isSWMM {
                                    Toggle("Intersection Isolation Gate Valves (N-1 Rule)", isOn: $options.includeIsolationValves)
                                    Toggle("Municipal Fire Hydrants (UYU_HYDRANTS)", isOn: $options.includeFireHydrants)
                                    if options.includeFireHydrants {
                                        HStack {
                                            Text("Max Hydrant Spacing (m)").font(.caption).foregroundStyle(.secondary)
                                            Spacer()
                                            TextField("", value: $options.hydrantSpacingMeters, format: .number)
                                                .textFieldStyle(.roundedBorder)
                                                .frame(width: 72)
                                        }
                                        .padding(.leading, 18)
                                    }
                                }
                            }
                            .font(.caption)
                            .padding(4)
                        }

                        GroupBox("GIS Context Layers (OSM Roads & Buildings)") {
                            VStack(alignment: .leading, spacing: 6) {
                                if let osm = osmData, (!osm.buildings.isEmpty || !osm.roads.isEmpty) {
                                    Toggle("Classified Buildings (Schools, Hospitals, Hotels, Residential)", isOn: $options.includeBuildings)
                                    Toggle("Building & Critical Facility Labels ([HOSP], [SCHOOL], [HOTEL])", isOn: $options.includeBuildingLabels)
                                        .disabled(!options.includeBuildings)
                                    Toggle("Road Centerlines (UYU_ROADS)", isOn: $options.includeRoads)
                                    Toggle("Street Name Labels (UYU_ROAD_NAMES)", isOn: $options.includeRoadNames)
                                        .disabled(!options.includeRoads)
                                } else {
                                    HStack(alignment: .top, spacing: 8) {
                                        Image(systemName: "info.circle.fill")
                                            .foregroundStyle(.blue)
                                        VStack(alignment: .leading, spacing: 4) {
                                            Text("No OpenStreetMap buildings or roads are attached to this project yet.")
                                                .font(.caption)
                                            Text("You can still export the full hydraulic network DXF with hydrants, coordinate grid & BOQ — or use Auto-Map to capture buildings (schools, hotels, hospitals) and street footprints.")
                                                .font(.caption2)
                                                .foregroundStyle(.secondary)
                                            Button("Open Auto-Map Builder...") {
                                                state.activeSheet = .mapAreaAutoBuild
                                            }
                                            .controlSize(.small)
                                        }
                                    }
                                    .padding(4)
                                }
                            }
                            .font(.caption)
                            .padding(4)
                        }

                        GroupBox("Annotations & Sheet Layout") {
                            VStack(alignment: .leading, spacing: 6) {
                                Toggle("Rotated Pipe Labels (ID, DN, Length)", isOn: $options.includePipeLabels)
                                Toggle("Node Labels (ID, Elevation)", isOn: $options.includeNodeLabels)
                                Toggle("Include Simulated Pressures / Flows (Period \(state.currentPeriod))", isOn: $options.includeHydraulicResults)
                                Toggle("UTM Coordinate Grid Frame & Ticks (UYU_GRID_COORDS)", isOn: $options.includeCoordinateGrid)
                                Toggle("Title Block, North Arrow, Scale Bar & BOQ Table", isOn: $options.includeTitleBlockAndBOQ)
                            }
                            .font(.caption)
                            .padding(4)
                        }
                    }
                    .padding(14)
                }
                .frame(width: 420)

                Divider()

                // Right: Live Bill of Quantities (BOQ) & Facility Summary
                VStack(alignment: .leading, spacing: 10) {
                    Text("Live Bill of Quantities (BOQ) Preview")
                        .font(.subheadline.weight(.semibold))
                        .padding(.horizontal, 14)
                        .padding(.top, 12)

                    ScrollView {
                        VStack(alignment: .leading, spacing: 10) {
                            // Pipeline summary by Nominal Diameter
                            GroupBox("Pipelines by Nominal Diameter") {
                                VStack(spacing: 4) {
                                    ForEach(boq.sortedDiameters, id: \.self) { dn in
                                        HStack {
                                            Text(String(format: "DN%.0f %@", dn, isSWMM ? "Conduit" : "Main"))
                                                .font(.caption.monospaced())
                                            Spacer()
                                            Text(String(format: "%.1f m", boq.mainLengthsByDiameterMM[dn] ?? 0))
                                                .font(.caption.monospacedDigit().weight(.medium))
                                        }
                                    }
                                    Divider()
                                    HStack {
                                        Text("Total Mains")
                                            .font(.caption.weight(.semibold))
                                        Spacer()
                                        Text(String(format: "%.1f m", boq.totalMainLengthMeters))
                                            .font(.caption.monospacedDigit().weight(.bold))
                                            .foregroundStyle(.blue)
                                    }
                                    if boq.lateralCount > 0 {
                                        HStack {
                                            Text(String(format: "Service Laterals (DN%.0f)", boq.lateralDiameterMM))
                                                .font(.caption)
                                            Spacer()
                                            Text(String(format: "%d ea • %.1f m", boq.lateralCount, boq.totalLateralLengthMeters))
                                                .font(.caption.monospacedDigit())
                                                .foregroundStyle(.teal)
                                        }
                                    }
                                }
                                .padding(4)
                            }

                            // Structures & Appurtenances
                            GroupBox("Structures & Appurtenances") {
                                VStack(spacing: 4) {
                                    boqRow(isSWMM ? "Manholes / Junctions" : "Street Junctions", "\(boq.junctionCount) ea")
                                    boqRow(isSWMM ? "Gravity Outfalls" : "Supply Reservoirs", "\(boq.reservoirOrOutfallCount) ea")
                                    if boq.tankOrStorageCount > 0 {
                                        boqRow(isSWMM ? "Storage Units" : "Storage Tanks", "\(boq.tankOrStorageCount) ea")
                                    }
                                    if boq.pumpCount > 0 {
                                        boqRow("Pumps", "\(boq.pumpCount) ea")
                                    }
                                    if boq.valveOrControlCount > 0 {
                                        boqRow(isSWMM ? "Orifices & Weirs" : "Control Valves", "\(boq.valveOrControlCount) ea")
                                    }
                                    if isSWMM && boq.subcatchmentCount > 0 {
                                        boqRow("Subcatchments (UYU_SUBCATCHMENTS)", String(format: "%d ea • %.2f ha", boq.subcatchmentCount, boq.totalSubcatchmentAreaHa), tint: .teal)
                                    }
                                    if !isSWMM && options.includeIsolationValves {
                                        boqRow("Isolation Gate Valves (N-1)", "\(boq.isolationValveCount) ea", tint: .purple)
                                    }
                                    if !isSWMM && options.includeFireHydrants {
                                        boqRow("Fire Hydrants (DN100)", "\(boq.hydrantCount) ea", tint: .red)
                                    }
                                    if !isSWMM && boq.lateralCount > 0 {
                                        boqRow("Water Meter / Curb-Stop Boxes", "\(boq.lateralCount) ea", tint: .orange)
                                    }
                                }
                                .padding(4)
                            }

                            // Classified Buildings
                            if boq.totalBuildings > 0 {
                                GroupBox("Classified OSM Buildings (\(boq.totalBuildings))") {
                                    VStack(spacing: 4) {
                                        ForEach(OSMBuildingCategory.allCases) { cat in
                                            let cnt = boq.buildingCountsByCategory[cat] ?? 0
                                            if cnt > 0 {
                                                HStack {
                                                    Circle()
                                                        .fill(colorForCategory(cat))
                                                        .frame(width: 8, height: 8)
                                                    Text(cat.displayName)
                                                        .font(.caption)
                                                    Spacer()
                                                    Text("\(cnt)")
                                                        .font(.caption.monospacedDigit().weight(.semibold))
                                                }
                                            }
                                        }
                                    }
                                    .padding(4)
                                }
                            }

                            // CRS Info
                            HStack(spacing: 6) {
                                Image(systemName: "globe")
                                    .foregroundStyle(.secondary)
                                Text("CRS: \(state.projectCRS.displayName) (1:1 Meters)")
                                    .font(.caption2)
                                    .foregroundStyle(.secondary)
                            }
                        }
                        .padding(.horizontal, 14)
                        .padding(.bottom, 12)
                    }

                    if let msg = statusMessage {
                        Text(msg)
                            .font(.caption)
                            .foregroundStyle(.green)
                            .padding(.horizontal, 14)
                    }

                    Divider()

                    HStack(spacing: 10) {
                        Button {
                            exportBOQCSV(boq: boq)
                        } label: {
                            Label("Export BOQ CSV...", systemImage: "tablecells")
                        }
                        .buttonStyle(.bordered)

                        Spacer()

                        Button {
                            exportDXF()
                        } label: {
                            Label("Export AutoCAD .dxf...", systemImage: "square.and.arrow.up")
                        }
                        .buttonStyle(.borderedProminent)
                        .disabled(!state.hasAnyNodes && !(isSWMM && !state.swmmModel.subcatchments.isEmpty))
                    }
                    .padding(14)
                }
                .frame(minWidth: 340, maxWidth: .infinity)
            }
        }
        .frame(width: 820, height: 610)
        .onAppear {
            let base = state.currentFileURL?.deletingPathExtension().lastPathComponent ?? (isSWMM ? "SWMM_Sewer_Network" : "EPANET_Water_Network")
            options.projectName = base
            options.period = state.currentPeriod
            if isSWMM {
                options.lateralDiameterMM = 150.0
                options.includeFireHydrants = false
            }
        }
    }

    private func boqRow(_ label: String, _ value: String, tint: Color = .primary) -> some View {
        HStack {
            Text(label).font(.caption)
            Spacer()
            Text(value).font(.caption.monospacedDigit().weight(.medium)).foregroundStyle(tint)
        }
    }

    private func colorForCategory(_ cat: OSMBuildingCategory) -> Color {
        switch cat {
        case .hospital: return .red
        case .school: return .yellow
        case .hotel: return .purple
        case .commercial: return .cyan
        case .civic: return .blue
        case .industrial: return .orange
        case .residential: return .gray
        }
    }

    private func exportBOQCSV(boq: DXFBillOfQuantities) {
        let panel = NSSavePanel()
        panel.title = "Export Bill of Quantities (CSV)"
        panel.nameFieldStringValue = "\(options.projectName)_BOQ.csv"
        panel.allowedContentTypes = [.commaSeparatedText]
        if panel.runModal() == .OK, let url = panel.url {
            do {
                try boq.toCSV().write(to: url, atomically: true, encoding: .utf8)
                statusMessage = "Saved BOQ CSV to \(url.lastPathComponent)"
                state.lastRunMessage = "Exported BOQ CSV: \(url.lastPathComponent)"
            } catch {
                state.presentAlert(title: "CSV Export Failed", message: error.localizedDescription)
            }
        }
    }

    private func exportDXF() {
        let panel = NSSavePanel()
        panel.title = "Export AutoCAD DXF (R2000 / AC1015)"
        panel.nameFieldStringValue = "\(options.projectName).dxf"
        panel.allowedContentTypes = [UTType(filenameExtension: "dxf") ?? .plainText]
        if panel.runModal() == .OK, let url = panel.url {
            let exporter = DXFExporter()
            let output: (dxf: String, boq: DXFBillOfQuantities)
            if isSWMM {
                output = exporter.exportSWMM(
                    model: state.swmmModel,
                    results: state.swmmResults,
                    crs: state.projectCRS,
                    osmData: osmData,
                    options: options
                )
            } else {
                output = exporter.exportEPANET(
                    model: state.model,
                    results: state.results,
                    crs: state.projectCRS,
                    osmData: osmData,
                    options: options
                )
            }
            do {
                try output.dxf.write(to: url, atomically: true, encoding: .utf8)
                if isSWMM {
                    statusMessage = "Exported \(url.lastPathComponent) (\(output.boq.subcatchmentCount) subcatchments, \(output.boq.lateralCount) laterals)"
                } else {
                    statusMessage = "Exported \(url.lastPathComponent) (\(output.boq.lateralCount) laterals, \(output.boq.hydrantCount) hydrants)"
                }
                state.lastRunMessage = "Exported AutoCAD DXF: \(url.lastPathComponent)"
            } catch {
                state.presentAlert(title: "DXF Export Failed", message: error.localizedDescription)
            }
        }
    }
}
