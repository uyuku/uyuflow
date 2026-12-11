import SwiftUI
import AppKit
import UniformTypeIdentifiers
import EPANETCore

struct FireFlowComplianceSheet: View {
    @ObservedObject var state: AppState
    @Environment(\.dismiss) private var dismiss

    @State private var minResidualPressure: Double = 14.0
    @State private var maxVelocity: Double = 3.0
    @State private var standardHydrantFlow: Double = 30.0
    @State private var criticalFacilityFlow: Double = 60.0
    @State private var includeGeneralJunctions: Bool = true
    @State private var isRunning: Bool = false
    @State private var isAutoSizing: Bool = false
    @State private var autoSizeNote: String? = nil
    @State private var report: FireFlowReport? = nil

    private var isSI: Bool { state.model.hydraulics.flowUnits.isSI }
    private var pUnit: String { isSI ? "m" : "psi" }
    private var vUnit: String { isSI ? "m/s" : "ft/s" }
    private var qUnit: String { state.model.hydraulics.flowUnits.rawValue }

    var body: some View {
        VStack(spacing: 0) {
            // Header
            HStack(spacing: 10) {
                Image(systemName: "flame.fill")
                    .font(.title2)
                    .foregroundStyle(.red)
                VStack(alignment: .leading, spacing: 2) {
                    Text("Municipal Fire-Flow Compliance Check")
                        .font(.headline)
                    Text("Tests hospital, school, hotel & street hydrants under peak fire demand using multi-core EPANET 2.3")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
                Spacer()
                if let r = report {
                    if r.failCount > 0 {
                        Button {
                            runAutoSize()
                        } label: {
                            HStack(spacing: 4) {
                                if isAutoSizing {
                                    ProgressView().controlSize(.mini)
                                } else {
                                    Image(systemName: "wand.and.stars")
                                }
                                Text(isAutoSizing ? "Sizing..." : "Auto-Size Bottlenecks")
                            }
                        }
                        .buttonStyle(.borderedProminent)
                        .tint(.orange)
                        .controlSize(.small)
                        .disabled(isRunning || isAutoSizing)
                    }
                    Button {
                        exportCSV(r)
                    } label: {
                        Label("Export CSV...", systemImage: "tablecells")
                    }
                    .controlSize(.small)
                }
                Button("Close") { dismiss() }
                    .keyboardShortcut(.cancelAction)
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 12)

            Divider()

            // Parameters Bar
            HStack(spacing: 14) {
                paramField("Min Residual (\(pUnit))", value: $minResidualPressure, width: 58)
                paramField("Max Vel (\(vUnit))", value: $maxVelocity, width: 54)
                paramField("Hydrant (\(qUnit))", value: $standardHydrantFlow, width: 64)
                paramField("Hospital/Crit (\(qUnit))", value: $criticalFacilityFlow, width: 64)
                Toggle("Street Hydrants", isOn: $includeGeneralJunctions)
                    .toggleStyle(.checkbox)
                    .font(.caption)
                Spacer()
                Button {
                    runCheck()
                } label: {
                    HStack(spacing: 6) {
                        if isRunning {
                            ProgressView().controlSize(.small)
                        } else {
                            Image(systemName: "bolt.fill")
                        }
                        Text(isRunning ? "Simulating..." : "Run Fire-Flow Check")
                    }
                }
                .buttonStyle(.borderedProminent)
                .tint(.red)
                .disabled(isRunning || state.model.junctions.isEmpty)
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 10)
            .background(Color(nsColor: .controlBackgroundColor))

            Divider()

            if let r = report {
                // KPI Summary Strip
                VStack(spacing: 6) {
                    HStack(spacing: 12) {
                        kpiCard("Compliant", "\(r.passCount) / \(r.results.count)", color: r.failCount == 0 ? .green : .blue)
                        kpiCard("Deficient", "\(r.failCount)", color: r.failCount > 0 ? .red : .green)
                        kpiCard("Lowest Residual", String(format: "%.1f %@", r.lowestResidualPressure, pUnit), color: r.lowestResidualPressure < r.minResidualPressure ? .red : .green)
                        kpiCard("Peak Pipe Velocity", String(format: "%.2f %@", r.peakVelocity, vUnit), color: r.peakVelocity > r.maxVelocity ? .orange : .teal)
                    }
                    if let note = autoSizeNote {
                        HStack(spacing: 6) {
                            Image(systemName: "checkmark.seal.fill").foregroundStyle(.green)
                            Text(note).font(.caption).foregroundStyle(.secondary)
                            Spacer()
                        }
                    }
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 10)

                Divider()

                // Results Table
                Table(r.results) {
                    TableColumn("Status") { row in
                        Text(row.passed ? "PASS" : "FAIL")
                            .font(.caption2.weight(.bold))
                            .padding(.horizontal, 6)
                            .padding(.vertical, 2)
                            .background((row.passed ? Color.green : Color.red).opacity(0.18), in: Capsule())
                            .foregroundStyle(row.passed ? .green : .red)
                    }
                    .width(50)

                    TableColumn("Node") { row in
                        Button(row.target.nodeID) {
                            state.focusOnElement(kind: .junction, id: row.target.nodeID)
                        }
                        .buttonStyle(.link)
                        .font(.caption.monospaced())
                    }
                    .width(62)

                    TableColumn("Facility / Location") { row in
                        Text(row.target.facilityName)
                            .font(.caption)
                            .lineLimit(1)
                    }
                    .width(min: 130, ideal: 165)

                    TableColumn("Fire Flow") { row in
                        Text(String(format: "%.0f %@", row.target.requiredFireFlow, qUnit))
                            .font(.caption.monospacedDigit())
                    }
                    .width(72)

                    TableColumn("Base P") { row in
                        Text(String(format: "%.1f %@", row.baselinePressure, pUnit))
                            .font(.caption.monospacedDigit())
                    }
                    .width(62)

                    TableColumn("Fire Residual") { row in
                        Text(String(format: "%.1f %@", row.fireNodePressure, pUnit))
                            .font(.caption.monospacedDigit().weight(.semibold))
                            .foregroundStyle(row.fireNodePressure < r.minResidualPressure ? .red : .green)
                    }
                    .width(78)

                    TableColumn("Min Sys P") { row in
                        Text(String(format: "%.1f (%@)", row.minSystemPressure, row.worstNodeID))
                            .font(.caption.monospacedDigit())
                            .foregroundStyle(row.minSystemPressure < r.minResidualPressure ? .red : .primary)
                    }
                    .width(92)

                    TableColumn("Max Vel") { row in
                        Text(String(format: "%.2f %@", row.maxSystemVelocity, vUnit))
                            .font(.caption.monospacedDigit())
                            .foregroundStyle(row.maxSystemVelocity > r.maxVelocity ? .orange : .primary)
                    }
                    .width(70)

                    TableColumn("Compliance Notes") { row in
                        Text(row.failureReason)
                            .font(.caption2)
                            .foregroundStyle(row.passed ? Color.secondary : Color.red)
                            .lineLimit(2)
                            .help(row.failureReason)
                    }
                    .width(min: 205, ideal: 280)
                }
            } else {
                VStack(spacing: 12) {
                    Spacer()
                    Image(systemName: "flame.circle")
                        .font(.system(size: 46))
                        .foregroundStyle(.secondary.opacity(0.6))
                    Text("Click \"Run Fire-Flow Check\" to test hydrant compliance")
                        .font(.headline)
                    Text("Tests every hospital, school, and hotel hydrant (plus top street junctions) by adding municipal fire demand on top of period \(state.currentPeriod) demands and verifying residual pressure ≥ \(String(format: "%.0f", minResidualPressure)) \(pUnit).")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .multilineTextAlignment(.center)
                        .frame(maxWidth: 480)
                    Spacer()
                }
                .frame(maxWidth: .infinity)
            }
        }
        .frame(width: 1060, height: 600)
        .onAppear {
            if !isSI {
                minResidualPressure = 20.0   // 20 psi NFPA standard
                maxVelocity = 10.0           // 10 ft/s
                standardHydrantFlow = 500.0  // 500 GPM
                criticalFacilityFlow = 1000.0 // 1000 GPM
            }
        }
    }

    private func paramField(_ label: String, value: Binding<Double>, width: CGFloat) -> some View {
        HStack(spacing: 4) {
            Text(label).font(.caption).foregroundStyle(.secondary)
            TextField("", value: value, format: .number)
                .textFieldStyle(.roundedBorder)
                .frame(width: width)
                .controlSize(.small)
        }
    }

    private func kpiCard(_ title: String, _ value: String, color: Color) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(title).font(.caption2).foregroundStyle(.secondary)
            Text(value).font(.title3.bold().monospacedDigit()).foregroundStyle(color)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(10)
        .background(color.opacity(0.08), in: RoundedRectangle(cornerRadius: 8))
        .overlay(RoundedRectangle(cornerRadius: 8).stroke(color.opacity(0.2)))
    }

    private func runCheck() {
        isRunning = true
        let model = state.model
        let crs = state.projectCRS
        let osm = state.lastExtractedOSMData
        let period = state.currentPeriod
        let minP = minResidualPressure
        let maxV = maxVelocity
        let stdQ = standardHydrantFlow
        let critQ = criticalFacilityFlow
        let incGen = includeGeneralJunctions

        Task.detached(priority: .userInitiated) {
            let analyzer = FireFlowAnalyzer()
            let targets = analyzer.buildTargets(
                model: model,
                crs: crs,
                osmData: osm,
                standardHydrantFlow: stdQ,
                criticalFacilityFlow: critQ,
                includeGeneralJunctions: incGen,
                maxTargets: 25
            )
            let rep = await analyzer.runComplianceCheck(
                model: model,
                targets: targets,
                period: period,
                minResidualPressure: minP,
                maxVelocity: maxV
            )
            await MainActor.run {
                self.report = rep
                self.isRunning = false
            }
        }
    }

    private func runAutoSize() {
        isAutoSizing = true
        autoSizeNote = nil
        let model = state.model
        let crs = state.projectCRS
        let osm = state.lastExtractedOSMData
        let std = state.designStandard
        let period = state.currentPeriod
        let minP = minResidualPressure
        let maxV = maxVelocity
        let stdQ = standardHydrantFlow
        let critQ = criticalFacilityFlow
        let incGen = includeGeneralJunctions

        Task.detached(priority: .userInitiated) {
            let analyzer = FireFlowAnalyzer()
            let targets = analyzer.buildTargets(
                model: model,
                crs: crs,
                osmData: osm,
                standardHydrantFlow: stdQ,
                criticalFacilityFlow: critQ,
                includeGeneralJunctions: incGen,
                maxTargets: 25
            )
            let sized = await analyzer.autoSizeForFireFlow(
                model: model,
                targets: targets,
                standard: std,
                period: period,
                minResidualPressure: minP,
                maxVelocity: maxV
            )
            let freshSim = EpanetEngine().run(model: sized.model)
            await MainActor.run {
                if sized.pipesUpsized > 0 {
                    self.state.undoStack.append(self.state.model)
                    self.state.model = sized.model
                    self.state.results = freshSim.succeeded ? freshSim : self.state.results
                    self.state.isDirty = true
                    self.state.lastRunMessage = sized.summary
                }
                self.report = sized.afterReport
                self.autoSizeNote = sized.summary
                self.isAutoSizing = false
            }
        }
    }

    private func exportCSV(_ rep: FireFlowReport) {
        let panel = NSSavePanel()
        panel.title = "Export Fire-Flow Compliance Report (CSV)"
        let base = state.currentFileURL?.deletingPathExtension().lastPathComponent ?? "Network"
        panel.nameFieldStringValue = "\(base)_FireFlow_Compliance.csv"
        panel.allowedContentTypes = [.commaSeparatedText]
        if panel.runModal() == .OK, let url = panel.url {
            do {
                try rep.toCSV().write(to: url, atomically: true, encoding: .utf8)
                state.lastRunMessage = "Exported Fire-Flow CSV: \(url.lastPathComponent)"
            } catch {
                state.presentAlert(title: "Export Failed", message: error.localizedDescription)
            }
        }
    }
}
