import SwiftUI
import EPANETCore

/// Interactive Network Review & Pre-Simulation Diagnostics sheet (EPANET + SWMM).
struct NetworkReviewSheet: View {
    @ObservedObject var state: AppState
    @Environment(\.dismiss) private var dismiss

    @State private var report: NetworkReviewReport?
    @State private var selectedSeverity: ReviewSeverity? = nil
    @State private var selectedCategory: ReviewCategory? = nil

    var body: some View {
        VStack(spacing: 0) {
            // Header
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Network Review & Pre-Simulation Checks")
                        .font(.headline)
                    Text(state.engineMode == .swmm
                         ? "SWMM 5.2.4 gravity drainage topology, outfall connectivity, adverse slopes & geometry"
                         : "EPANET 2.3 pressurized water topology, source supply, proximity & crossing checks")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
                Spacer()
                Menu {
                    ForEach(DesignStandard.allCases) { std in
                        Button {
                            state.runAutoDesign(standard: std, showPopup: false) {
                                refreshReport()
                            }
                        } label: {
                            Text(std.rawValue)
                        }
                    }
                } label: {
                    if state.isAutoDesigning {
                        ProgressView().controlSize(.small)
                    } else {
                        Label("Auto-Design (\(state.designStandard.shortName))", systemImage: "wand.and.stars")
                    }
                } primaryAction: {
                    state.runAutoDesign(showPopup: false) {
                        refreshReport()
                    }
                }
                .disabled(state.isAutoDesigning || !state.hasAnyNodes)
                .help("Auto-size pipes/conduits, grade slopes, add drop manholes & PRVs (click arrow to change standard)")
                Button {
                    refreshReport()
                } label: {
                    Label("Re-check", systemImage: "arrow.clockwise")
                }
                Button {
                    dismiss()
                    state.runAnalysis(showPopup: true)
                } label: {
                    Label("Run Analysis", systemImage: "bolt.fill")
                }
                .buttonStyle(.borderedProminent)
                Button("Close") { dismiss() }
                    .keyboardShortcut(.cancelAction)
            }
            .padding()

            Divider()

            if let rep = report {
                // Summary bar
                HStack(spacing: 12) {
                    summaryBadge(
                        title: "Errors",
                        count: rep.errorCount,
                        icon: "xmark.octagon.fill",
                        tint: rep.errorCount == 0 ? .green : .red,
                        isSelected: selectedSeverity == .error
                    ) {
                        selectedSeverity = (selectedSeverity == .error) ? nil : .error
                    }

                    summaryBadge(
                        title: "Warnings",
                        count: rep.warningCount,
                        icon: "exclamationmark.triangle.fill",
                        tint: rep.warningCount == 0 ? .secondary : .orange,
                        isSelected: selectedSeverity == .warning
                    ) {
                        selectedSeverity = (selectedSeverity == .warning) ? nil : .warning
                    }

                    summaryBadge(
                        title: "Info",
                        count: rep.infoCount,
                        icon: "info.circle.fill",
                        tint: .blue,
                        isSelected: selectedSeverity == .info
                    ) {
                        selectedSeverity = (selectedSeverity == .info) ? nil : .info
                    }

                    Divider().frame(height: 28)

                    VStack(alignment: .leading, spacing: 2) {
                        Text("Network Summary")
                            .font(.caption2)
                            .foregroundStyle(.secondary)
                        Text("\(rep.nodeCount) nodes • \(rep.linkCount) links • \(rep.subnetworkCount) subnetwork\(rep.subnetworkCount == 1 ? "" : "s")")
                            .font(.system(size: 11.5, weight: .medium, design: .monospaced))
                    }

                    Spacer()

                    if state.engineMode == .swmm {
                        Button {
                            state.activeSheet = .liftStation(targetID: nil, targetKind: "manual")
                        } label: {
                            Label("Lift Stations (\(state.swmmModel.liftStations.count))", systemImage: "arrow.up.circle.fill")
                        }
                        .controlSize(.small)
                        .tint(.orange)
                    }

                    Picker("Category", selection: $selectedCategory) {
                        Text("All Categories").tag(ReviewCategory?.none)
                        ForEach(ReviewCategory.allCases) { cat in
                            Text(cat.rawValue).tag(ReviewCategory?.some(cat))
                        }
                    }
                    .frame(width: 175)
                    .controlSize(.small)
                }
                .padding(.horizontal)
                .padding(.vertical, 10)
                .background(Color(nsColor: .controlBackgroundColor))

                Divider()

                let filtered = filteredIssues(rep)
                if filtered.isEmpty {
                    ContentUnavailableView(
                        rep.issues.isEmpty ? "All Checks Passed" : "No Matching Issues",
                        systemImage: rep.issues.isEmpty ? "checkmark.seal.fill" : "line.3.horizontal.decrease.circle",
                        description: Text(
                            rep.issues.isEmpty
                            ? "No orphan nodes, unsupplied subnetworks, crossing links, or attribute errors were found."
                            : "Clear the severity or category filter to view all \(rep.issues.count) issue(s)."
                        )
                    )
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                } else {
                    List(filtered) { issue in
                        HStack(alignment: .top, spacing: 10) {
                            Image(systemName: icon(for: issue.severity))
                                .foregroundStyle(color(for: issue.severity))
                                .font(.system(size: 15))
                                .padding(.top, 2)

                            VStack(alignment: .leading, spacing: 3) {
                                HStack(spacing: 6) {
                                    Text(issue.title)
                                        .font(.system(size: 12.5, weight: .semibold))
                                    Text(issue.category.rawValue)
                                        .font(.system(size: 10, weight: .medium))
                                        .padding(.horizontal, 6)
                                        .padding(.vertical, 1.5)
                                        .background(Color.secondary.opacity(0.14), in: Capsule())
                                        .foregroundStyle(.secondary)
                                }
                                Text(issue.detail)
                                    .font(.system(size: 11.5))
                                    .foregroundStyle(.secondary)
                            }

                            Spacer()

                            if state.engineMode == .epanet,
                               issue.title.hasPrefix("Isolated-sector numerical-zero pressure")
                               || issue.detail.contains("System disconnected") {
                                Button("Fix Isolated Sectors") {
                                    state.fixClosedValveIsolatedSectors {
                                        refreshReport()
                                    }
                                }
                                .buttonStyle(.borderedProminent)
                                .tint(.teal)
                                .controlSize(.small)
                                .help("Add high-resistance micro-bleed bypass pipes across closed isolating valves to eliminate EPANET disconnected/negative-pressure warnings")
                            }

                            if state.engineMode == .swmm && isLiftStationCandidate(issue) {
                                Button("Lift Station...") {
                                    openLiftStation(for: issue)
                                }
                                .buttonStyle(.borderedProminent)
                                .tint(.orange)
                                .controlSize(.small)
                            }

                            if issue.primaryNodeID != nil || issue.primaryLinkID != nil {
                                Button("Locate") {
                                    locate(issue)
                                }
                                .controlSize(.small)
                            }
                        }
                        .padding(.vertical, 4)
                    }
                    .listStyle(.inset)
                }
            } else {
                ProgressView("Reviewing network...")
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .frame(width: 780, height: 520)
        .onAppear {
            refreshReport()
        }
    }

    private func refreshReport() {
        report = state.runNetworkReview()
    }

    private func filteredIssues(_ rep: NetworkReviewReport) -> [NetworkReviewIssue] {
        rep.issues.filter { issue in
            if let sev = selectedSeverity, issue.severity != sev { return false }
            if let cat = selectedCategory, issue.category != cat { return false }
            return true
        }
    }

    private func isLiftStationCandidate(_ issue: NetworkReviewIssue) -> Bool {
        let lower = (issue.title + " " + issue.detail).lowercased()
        return lower.contains("basin") || lower.contains("infeasible") || lower.contains("lift station") || lower.contains("uphill")
    }

    private func openLiftStation(for issue: NetworkReviewIssue) {
        let lower = issue.title.lowercased()
        if lower.contains("infeasible") || (issue.primaryLinkID != nil && !lower.contains("basin")) {
            state.activeSheet = .liftStation(targetID: issue.primaryLinkID ?? issue.primaryNodeID, targetKind: "infeasible_reach")
        } else {
            state.activeSheet = .liftStation(targetID: issue.primaryNodeID ?? issue.primaryLinkID, targetKind: "basin")
        }
    }

    private func locate(_ issue: NetworkReviewIssue) {
        if state.engineMode == .swmm {
            if let nid = issue.primaryNodeID, let kind = state.swmmModel.nodeKind(nid) {
                state.focusOnSWMMElement(kind: kind, id: nid)
                dismiss()
            } else if let lid = issue.primaryLinkID, let kind = state.swmmModel.linkKind(lid) {
                state.focusOnSWMMElement(kind: kind, id: lid)
                dismiss()
            }
        } else {
            if let nid = issue.primaryNodeID, let kind = state.model.nodeKind(nid) {
                state.focusOnElement(kind: kind, id: nid)
                dismiss()
            } else if let lid = issue.primaryLinkID, let kind = state.model.linkKind(lid) {
                state.focusOnElement(kind: kind, id: lid)
                dismiss()
            }
        }
    }

    private func summaryBadge(
        title: String,
        count: Int,
        icon: String,
        tint: Color,
        isSelected: Bool,
        action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            HStack(spacing: 6) {
                Image(systemName: icon)
                    .foregroundStyle(tint)
                VStack(alignment: .leading, spacing: 0) {
                    Text("\(count)")
                        .font(.system(size: 13, weight: .bold, design: .monospaced))
                    Text(title)
                        .font(.system(size: 10))
                        .foregroundStyle(.secondary)
                }
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 5)
            .background(
                RoundedRectangle(cornerRadius: 7)
                    .fill(isSelected ? tint.opacity(0.20) : tint.opacity(0.08))
            )
            .overlay(
                RoundedRectangle(cornerRadius: 7)
                    .stroke(isSelected ? tint : Color.clear, lineWidth: 1.5)
            )
        }
        .buttonStyle(.plain)
    }

    private func icon(for severity: ReviewSeverity) -> String {
        switch severity {
        case .error: return "xmark.octagon.fill"
        case .warning: return "exclamationmark.triangle.fill"
        case .info: return "info.circle.fill"
        }
    }

    private func color(for severity: ReviewSeverity) -> Color {
        switch severity {
        case .error: return .red
        case .warning: return .orange
        case .info: return .blue
        }
    }
}
