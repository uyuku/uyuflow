import SwiftUI
import AppKit
import UniformTypeIdentifiers
import EPANETCore

struct AIExportSheet: View {
    @ObservedObject var state: AppState
    @Environment(\.dismiss) private var dismiss

    @State private var engineerQuestion: String = ""
    @State private var includeDiagnostics: Bool = true
    @State private var includeStatusReport: Bool = true
    @State private var includeElementsCSV: Bool = true
    @State private var statusBanner: String? = nil

    private var projectBaseName: String {
        if let url = state.currentFileURL {
            return url.deletingPathExtension().lastPathComponent
        }
        return state.engineMode == .swmm ? "SewerNetwork" : "WaterNetwork"
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Image(systemName: "brain.head.profile")
                    .font(.title2)
                    .foregroundStyle(.purple)
                VStack(alignment: .leading, spacing: 2) {
                    Text("Export Project for AI / LLM")
                        .font(.title3).bold()
                    Text("Bundles your .inp, simulation report, diagnostics, element CSV, and editing instructions into one .zip so any AI can diagnose and fix your network.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
                Spacer()
            }

            Divider()

            VStack(alignment: .leading, spacing: 6) {
                Text("Question or Goal for the AI (Optional)")
                    .font(.caption).bold()
                    .foregroundStyle(.secondary)
                TextEditor(text: $engineerQuestion)
                    .font(.system(size: 12))
                    .frame(height: 82)
                    .padding(4)
                    .background(Color(nsColor: .textBackgroundColor), in: RoundedRectangle(cornerRadius: 6))
                    .overlay(RoundedRectangle(cornerRadius: 6).stroke(Color.secondary.opacity(0.25), lineWidth: 1))
                Text("Example: \"Fix surcharging manholes, keep d/D <= 0.70 and velocity <= 3.0 m/s, and return the updated .inp file.\"")
                    .font(.caption2)
                    .foregroundStyle(.secondary)
            }

            VStack(alignment: .leading, spacing: 6) {
                Text("Included in \(projectBaseName)_AI_Bundle.zip")
                    .font(.caption).bold()
                    .foregroundStyle(.secondary)

                VStack(alignment: .leading, spacing: 5) {
                    Label("00_AI_INSTRUCTIONS.md — Tailored prompt & safe .inp editing rules (\(state.designStandard.shortName))", systemImage: "doc.text.fill")
                        .font(.caption)
                    Label("\(projectBaseName).inp — Full \(state.engineMode == .swmm ? "SWMM 5.2.4" : "EPANET 2.3") network model", systemImage: "network")
                        .font(.caption)
                    Toggle("01_NETWORK_DIAGNOSTICS.md — Pre-simulation topology & slope/pressure checks", isOn: $includeDiagnostics)
                        .font(.caption)
                    Toggle("02_SIMULATION_REPORT.md — Peak hydraulic metrics & full solver status report", isOn: $includeStatusReport)
                        .font(.caption)
                    Toggle("03_ELEMENTS_AND_RESULTS.csv — All nodes, links, geometry & computed results", isOn: $includeElementsCSV)
                        .font(.caption)
                    Label("04_STANDARDS_AND_BOQ.md — Active standard limits & recomputed BOQ", systemImage: "list.bullet.rectangle")
                        .font(.caption)
                    Label(
                        state.engineMode == .swmm
                            ? "05_COMPLIANCE_SUMMARY.json — Machine-readable compliance, continuity & infeasible reaches"
                            : "05_COMPLIANCE_SUMMARY.json — Machine-readable EPS pressure, velocity, headloss & Error 220 audit",
                        systemImage: "curlybraces"
                    )
                    .font(.caption)
                    Label(
                        state.engineMode == .swmm
                            ? "06_DESIGN_LOG.md — Conduit upsize/downsize log, infeasible reaches & ground-fit table"
                            : "06_DESIGN_LOG.md — Pipe upsize/downsize log, PRVs/boosters/tanks & residual pressure warnings",
                        systemImage: "doc.plaintext"
                    )
                    .font(.caption)
                }
                .padding(10)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Color.secondary.opacity(0.07), in: RoundedRectangle(cornerRadius: 8))
            }

            if let banner = statusBanner {
                let isErr = banner.hasPrefix("Failed")
                HStack(spacing: 6) {
                    Image(systemName: isErr ? "exclamationmark.triangle.fill" : "checkmark.circle.fill")
                        .foregroundStyle(isErr ? .orange : .green)
                    Text(banner).font(.caption)
                }
            }

            Divider()

            HStack {
                Button("Copy AI Prompt") {
                    copyPrompt()
                }
                .help("Copy 00_AI_INSTRUCTIONS.md to clipboard")

                Spacer()

                Button("Cancel") { dismiss() }
                    .keyboardShortcut(.cancelAction)

                Button {
                    exportZip()
                } label: {
                    Label("Export AI Bundle (.zip)", systemImage: "archivebox.fill")
                }
                .buttonStyle(.borderedProminent)
                .keyboardShortcut(.defaultAction)
            }
        }
        .padding(20)
        .frame(width: 580)
    }

    private func buildBundle() throws -> AIExportBundle {
        let opts = AIExportOptions(
            projectName: projectBaseName,
            engineerQuestion: engineerQuestion,
            designStandard: state.designStandard,
            includeStatusReport: includeStatusReport,
            includeDiagnostics: includeDiagnostics,
            includeElementsCSV: includeElementsCSV
        )
        let packager = AIExportPackager()
        if state.engineMode == .swmm {
            return try packager.packageSWMM(
                model: state.swmmModel,
                results: state.swmmResults,
                period: state.currentPeriod,
                options: opts,
                designResult: state.lastSWMMAutoDesignResult
            )
        } else {
            return try packager.packageEPANET(
                model: state.model,
                results: state.results,
                period: state.currentPeriod,
                options: opts,
                designResult: state.lastEPANETAutoDesignResult
            )
        }
    }

    private func copyPrompt() {
        do {
            let bundle = try buildBundle()
            let pb = NSPasteboard.general
            pb.clearContents()
            pb.setString(bundle.promptMarkdown, forType: .string)
            statusBanner = "Copied AI prompt to clipboard."
        } catch {
            statusBanner = "Failed: \(error.localizedDescription)"
        }
    }

    private func exportZip() {
        do {
            let bundle = try buildBundle()
            let panel = NSSavePanel()
            panel.title = "Export Project Bundle for AI / LLM"
            panel.nameFieldStringValue = "\(projectBaseName)_AI_Bundle.zip"
            panel.allowedContentTypes = [.zip]
            if panel.runModal() == .OK, let url = panel.url {
                try bundle.zipData.write(to: url)
                state.lastRunMessage = "Exported \(url.lastPathComponent) (\(bundle.includedFiles.count) files)"
                dismiss()
            }
        } catch {
            state.presentAlert(title: "AI Export Failed", message: error.localizedDescription)
        }
    }
}
