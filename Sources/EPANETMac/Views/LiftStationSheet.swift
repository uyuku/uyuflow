import SwiftUI
import EPANETCore

/// Interactive SWMM Lift Station Decision Support, T2 Input Form, Cost Comparison,
/// Hydraulic Check, Findings List, and Confirmed-Only Apply sheet.
/// Every T2 numeric input starts blank (`nil`) so nothing is silently prefilled.
struct LiftStationSheet: View {
    @ObservedObject var state: AppState
    let initialTargetID: String?
    let initialTargetKind: String // "basin", "infeasible_reach", or "manual"
    @Environment(\.dismiss) private var dismiss

    // Standard selection (selectable across all DesignStandards)
    @State private var selectedStandard: DesignStandard = .awwa

    // Station identifiers
    @State private var stationID: String = ""
    @State private var wetWellNodeID: String = ""
    @State private var dischargeNodeID: String = ""
    @State private var staticLiftRef: SWMMStaticLiftReference = .invert

    // Flow inputs (all blank by default)
    @State private var designFlowText: String = ""
    @State private var averageFlowText: String = ""
    @State private var peakingFactorText: String = ""

    // Force-main inputs (all blank by default)
    @State private var fmLengthText: String = ""
    @State private var fmDiameterText: String = ""
    @State private var fmMaterialText: String = ""
    @State private var fmRoughnessText: String = ""
    @State private var minorLossKText: String = ""

    // Engineer-supplied velocity / redundancy limits (used when active standard has "no source" or engineer overrides)
    @State private var engMinVelText: String = ""
    @State private var engMaxVelText: String = ""
    @State private var engMinPumpsText: String = ""
    @State private var engStandbyPumpsText: String = ""

    // Pump & wet-well inputs (all blank by default)
    @State private var numberOfPumpsText: String = ""
    @State private var dutyPumpCountText: String = ""
    @State private var activeVolumeText: String = ""
    @State private var planAreaText: String = ""
    @State private var startDepthText: String = ""
    @State private var stopDepthText: String = ""
    @State private var minSubmergenceText: String = ""
    @State private var maxStartsPerHourText: String = ""

    // Multi-point pump curve (empty by default; engineer enters points or picks a template explicitly)
    @State private var curveType: SWMMCurveType = .pump3
    @State private var curveRows: [EditableCurveRow] = []
    @State private var porMinText: String = ""
    @State private var porMaxText: String = ""

    // Cost comparison inputs (all blank by default)
    @State private var currencyText: String = ""
    @State private var trenchLengthText: String = ""
    @State private var trenchDepthText: String = ""
    @State private var trenchWidthText: String = ""
    @State private var excCostPerM3Text: String = ""
    @State private var shoringCostPerMText: String = ""
    @State private var gravityPipeCostPerMText: String = ""
    @State private var liftStationLumpSumText: String = ""
    @State private var forceMainCostPerMText: String = ""

    // Confirmation & status
    @State private var confirmApply: Bool = false
    @State private var runSimAfterApply: Bool = true
    @State private var statusBanner: String? = nil
    @State private var statusIsError: Bool = false
    @State private var selectedTab: Int = 0

    private struct EditableCurveRow: Identifiable, Hashable {
        let id = UUID()
        var flowText: String
        var headText: String
    }

    var body: some View {
        VStack(spacing: 0) {
            headerBar
            Divider()

            Picker("", selection: $selectedTab) {
                Text("Decision & T2 Inputs").tag(0)
                Text("Pump Curve (PUMP3)").tag(1)
                Text("Cost Comparison").tag(2)
                Text("Hydraulics & Findings (\(existingFindingsCount))").tag(3)
            }
            .pickerStyle(.segmented)
            .padding(.horizontal, 16)
            .padding(.vertical, 8)

            Divider()

            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    switch selectedTab {
                    case 0:
                        decisionAndStandardSection
                        t2InputsSection
                    case 1:
                        pumpCurveSection
                    case 2:
                        costComparisonSection
                    default:
                        hydraulicsAndFindingsSection
                    }
                }
                .padding(16)
            }

            Divider()
            footerBar
        }
        .frame(width: 860, height: 670)
        .onAppear {
            initializeTargetContext()
        }
    }

    // MARK: - Header & Footer

    private var headerBar: some View {
        HStack(spacing: 12) {
            Image(systemName: "arrow.up.circle.fill")
                .font(.title2)
                .foregroundStyle(.orange)
            VStack(alignment: .leading, spacing: 2) {
                Text("SWMM Lift Station — Decision Support & Design")
                    .font(.headline)
                Text("Optional engineer-confirmed lift station • zero prefilled defaults • sourced standard rules")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            Spacer()
            Picker("Standard", selection: $selectedStandard) {
                ForEach(DesignStandard.allCases) { std in
                    Text(std.rawValue).tag(std)
                }
            }
            .frame(width: 220)
            .controlSize(.small)
            Button("Close") { dismiss() }
                .keyboardShortcut(.cancelAction)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
    }

    private var footerBar: some View {
        let spec = buildSpec()
        let missing = SWMMLiftStationEngine.validateInputs(spec: spec, in: state.swmmModel, standard: selectedStandard)
        return VStack(spacing: 8) {
            if let banner = statusBanner {
                HStack(spacing: 8) {
                    Image(systemName: statusIsError ? "exclamationmark.triangle.fill" : "checkmark.circle.fill")
                        .foregroundStyle(statusIsError ? .orange : .green)
                    Text(banner)
                        .font(.caption)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 6)
                .background((statusIsError ? Color.orange : Color.green).opacity(0.12), in: RoundedRectangle(cornerRadius: 6))
            }

            HStack(spacing: 12) {
                Toggle("I confirm applying this lift station to the SWMM model", isOn: $confirmApply)
                    .toggleStyle(.checkbox)
                    .font(.system(size: 12, weight: .medium))

                Toggle("Simulate after apply", isOn: $runSimAfterApply)
                    .toggleStyle(.checkbox)
                    .font(.caption)

                Spacer()

                if !missing.isEmpty {
                    Label("\(missing.count) missing input(s)", systemImage: "questionmark.circle.fill")
                        .font(.caption)
                        .foregroundStyle(.orange)
                }

                Button("Check Unconfirmed") {
                    let res = SWMMLiftStationEngine.apply(
                        spec: spec,
                        to: state.swmmModel,
                        standard: selectedStandard,
                        confirmed: false
                    )
                    if case .requiresConfirmation(let card) = res {
                        statusIsError = false
                        statusBanner = "Unconfirmed preview: model unchanged (appliedAutomatically=\(card.appliedAutomatically), \(card.missingStationInputs.count) missing input(s)). Check confirmation to apply."
                    }
                }
                .controlSize(.regular)

                Button("Apply Lift Station (Confirmed)") {
                    applyConfirmed(spec: spec)
                }
                .buttonStyle(.borderedProminent)
                .disabled(!confirmApply || !missing.isEmpty)
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
        .background(Color(nsColor: .controlBackgroundColor))
    }

    // MARK: - Tab 0: Decision Card, Sourced Standard Table, & T2 Inputs

    private var decisionAndStandardSection: some View {
        let rules = selectedStandard.liftStationRules
        let card = currentDecisionCard()
        return VStack(alignment: .leading, spacing: 12) {
            // Decision Card
            GroupBox {
                VStack(alignment: .leading, spacing: 8) {
                    HStack {
                        Label("Decision Options for \(card.targetKind == "infeasible_reach" ? "Infeasible Reach" : (card.targetKind == "basin" ? "Raw-Terrain Basin" : "Selected Target")) \(card.targetID)", systemImage: "signpost.right.and.left.fill")
                            .font(.subheadline).bold()
                        Spacer()
                        Text("Auto-applied: No")
                            .font(.caption2.monospaced())
                            .padding(.horizontal, 6).padding(.vertical, 2)
                            .background(Color.teal.opacity(0.15), in: Capsule())
                    }
                    LazyVGrid(columns: [GridItem(.flexible()), GridItem(.flexible())], spacing: 8) {
                        ForEach(card.options) { opt in
                            VStack(alignment: .leading, spacing: 3) {
                                HStack {
                                    Text(opt.label)
                                        .font(.system(size: 12, weight: .semibold))
                                        .foregroundStyle(opt.kind == .liftStation ? .orange : .primary)
                                    Spacer()
                                    if opt.kind == .liftStation {
                                        Text("Selected")
                                            .font(.caption2)
                                            .foregroundStyle(.orange)
                                    }
                                }
                                Text(opt.description)
                                    .font(.caption)
                                    .foregroundStyle(.secondary)
                            }
                            .padding(8)
                            .frame(maxWidth: .infinity, alignment: .topLeading)
                            .background(
                                RoundedRectangle(cornerRadius: 7)
                                    .fill(opt.kind == .liftStation ? Color.orange.opacity(0.10) : Color.secondary.opacity(0.06))
                            )
                            .overlay(
                                RoundedRectangle(cornerRadius: 7)
                                    .stroke(opt.kind == .liftStation ? Color.orange.opacity(0.5) : Color.clear, lineWidth: 1)
                            )
                        }
                    }
                }
                .padding(4)
            }

            // Sourced Standard Rules Audit Table
            GroupBox("Active Standard Rules & Source Verification (\(rules.standardName))") {
                VStack(alignment: .leading, spacing: 6) {
                    standardRuleRow(
                        label: "Min Force-Main Velocity",
                        valueText: rules.minForceMainVelocityMS.value.map { String(format: "%.2f m/s", $0) } ?? "nil (engineer question)",
                        source: rules.minForceMainVelocityMS.sourceReference,
                        isSourced: rules.minForceMainVelocityMS.isSourced
                    )
                    standardRuleRow(
                        label: "Max Force-Main Velocity",
                        valueText: rules.maxForceMainVelocityMS.value.map { String(format: "%.2f m/s", $0) } ?? "nil (engineer question)",
                        source: rules.maxForceMainVelocityMS.sourceReference,
                        isSourced: rules.maxForceMainVelocityMS.isSourced
                    )
                    standardRuleRow(
                        label: "Min Installed Pumps",
                        valueText: rules.minInstalledPumps.value.map { "\($0) pumps" } ?? "nil (engineer question)",
                        source: rules.minInstalledPumps.sourceReference,
                        isSourced: rules.minInstalledPumps.isSourced
                    )
                    standardRuleRow(
                        label: "Standby Pumps Required",
                        valueText: rules.standbyPumpsRequired.value.map { "\($0) standby" } ?? "nil (engineer question)",
                        source: rules.standbyPumpsRequired.sourceReference,
                        isSourced: rules.standbyPumpsRequired.isSourced
                    )
                }
                .padding(4)
            }
        }
    }

    private func standardRuleRow(label: String, valueText: String, source: String, isSourced: Bool) -> some View {
        HStack(alignment: .top, spacing: 8) {
            Image(systemName: isSourced ? "checkmark.seal.fill" : "questionmark.circle.fill")
                .foregroundStyle(isSourced ? .green : .orange)
                .font(.caption)
            Text(label)
                .font(.caption.bold())
                .frame(width: 155, alignment: .leading)
            Text(valueText)
                .font(.caption.monospaced())
                .foregroundStyle(isSourced ? Color.primary : Color.orange)
                .frame(width: 145, alignment: .leading)
            Text(source)
                .font(.caption2)
                .foregroundStyle(.secondary)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    private var t2InputsSection: some View {
        let eq = state.swmmModel.options.forceMainEquation
        let rules = selectedStandard.liftStationRules
        return GroupBox("T2 Engineer Inputs (All Blank Until Entered or Explicitly Selected)") {
            VStack(alignment: .leading, spacing: 10) {
                HStack(spacing: 12) {
                    labeledField("Station ID", text: $stationID, placeholder: "e.g. LS-1")
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Wet-Well Node").font(.caption).foregroundStyle(.secondary)
                        Picker("", selection: $wetWellNodeID) {
                            Text("Select node...").tag("")
                            ForEach(state.swmmModel.allNodeIDs, id: \.self) { nid in
                                Text(nid).tag(nid)
                            }
                        }
                        .labelsHidden()
                        .controlSize(.small)
                    }
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Discharge Node").font(.caption).foregroundStyle(.secondary)
                        Picker("", selection: $dischargeNodeID) {
                            Text("Select node...").tag("")
                            ForEach(state.swmmModel.allNodeIDs, id: \.self) { nid in
                                Text(nid).tag(nid)
                            }
                        }
                        .labelsHidden()
                        .controlSize(.small)
                    }
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Static Lift Datum").font(.caption).foregroundStyle(.secondary)
                        Picker("", selection: $staticLiftRef) {
                            ForEach(SWMMStaticLiftReference.allCases) { r in
                                Text(r.label).tag(r)
                            }
                        }
                        .labelsHidden()
                        .controlSize(.small)
                    }
                }

                Divider()

                // Flow
                HStack(spacing: 12) {
                    labeledField("Design Flow (L/s)", text: $designFlowText, placeholder: "Direct L/s")
                    labeledField("or Avg Flow (L/s)", text: $averageFlowText, placeholder: "Optional")
                    labeledField("× Peaking Factor", text: $peakingFactorText, placeholder: "Optional")
                }

                // Force Main
                HStack(spacing: 12) {
                    labeledField("Force Main Length (m)", text: $fmLengthText, placeholder: "m")
                    labeledField("Internal Diameter (m)", text: $fmDiameterText, placeholder: "e.g. 0.20")
                    labeledField("Material", text: $fmMaterialText, placeholder: "e.g. HDPE PE100")
                    labeledField(eq == .hw ? "H-W Roughness C" : "D-W Roughness (mm)", text: $fmRoughnessText, placeholder: eq == .hw ? "C" : "mm")
                    labeledField("Minor Loss ΣK", text: $minorLossKText, placeholder: "e.g. 4.5")
                }

                // Optional Engineer-Selectable Material Table Menu
                HStack {
                    Menu("Pick Material & Roughness from Reference Table...") {
                        ForEach(SWMMForceMainMaterialOption.catalog) { mat in
                            Button("\(mat.name) — H-W C=\(Int(mat.hazenWilliamsC)), D-W=\(mat.darcyWeisbachMM) mm") {
                                fmMaterialText = mat.name
                                fmRoughnessText = eq == .hw
                                    ? String(format: "%.0f", mat.hazenWilliamsC)
                                    : String(format: "%.3f", mat.darcyWeisbachMM)
                            }
                        }
                    }
                    .controlSize(.small)
                    Text("Optional engineer-chosen reference; never applied automatically.")
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                }

                Divider()

                // Velocity & Redundancy Limits (required when standard rule is nil)
                HStack(spacing: 12) {
                    labeledField(
                        rules.minForceMainVelocityMS.isSourced ? "Min Velocity Override (m/s)" : "Min Velocity *Required* (m/s)",
                        text: $engMinVelText,
                        placeholder: rules.minForceMainVelocityMS.value.map { String(format: "Std %.2f", $0) } ?? "No std source"
                    )
                    labeledField(
                        rules.maxForceMainVelocityMS.isSourced ? "Max Velocity Override (m/s)" : "Max Velocity *Required* (m/s)",
                        text: $engMaxVelText,
                        placeholder: rules.maxForceMainVelocityMS.value.map { String(format: "Std %.2f", $0) } ?? "No std source"
                    )
                    labeledField(
                        rules.minInstalledPumps.isSourced ? "Min Pumps Override" : "Min Pumps *Required*",
                        text: $engMinPumpsText,
                        placeholder: rules.minInstalledPumps.value.map { "Std \($0)" } ?? "No std source"
                    )
                    labeledField(
                        rules.standbyPumpsRequired.isSourced ? "Standby Override" : "Standby *Required*",
                        text: $engStandbyPumpsText,
                        placeholder: rules.standbyPumpsRequired.value.map { "Std \($0)" } ?? "No std source"
                    )
                }

                Divider()

                // Pumps & Wet Well
                HStack(spacing: 12) {
                    labeledField("Total Pumps Installed", text: $numberOfPumpsText, placeholder: "count")
                    labeledField("Duty Pumps", text: $dutyPumpCountText, placeholder: "count")
                    labeledField("Active Volume (m³)", text: $activeVolumeText, placeholder: "or Plan Area")
                    labeledField("Wet-Well Plan Area (m²)", text: $planAreaText, placeholder: "m²")
                }

                HStack(spacing: 12) {
                    labeledField("Start Depth (m)", text: $startDepthText, placeholder: "m")
                    labeledField("Stop Depth (m)", text: $stopDepthText, placeholder: "m")
                    labeledField("Min Submergence (m)", text: $minSubmergenceText, placeholder: "m")
                    labeledField("Max Starts / hr", text: $maxStartsPerHourText, placeholder: "starts/hr")
                }
            }
            .padding(4)
        }
    }

    // MARK: - Tab 1: Multi-Point Pump Curve (PUMP3)

    private var pumpCurveSection: some View {
        let parsedCurve = buildPumpCurve()
        let orderingErrors = parsedCurve?.validateSWMMPump3Ordering() ?? ["Enter at least 2 (Flow, Head) points or select a manufacturer-style template."]
        return VStack(alignment: .leading, spacing: 12) {
            GroupBox("Pump Curve Configuration (SWMM [CURVES])") {
                VStack(alignment: .leading, spacing: 10) {
                    HStack(spacing: 12) {
                        Picker("SWMM Curve Type", selection: $curveType) {
                            Text("PUMP3 (Head vs Flow — Standard Centrifugal)").tag(SWMMCurveType.pump3)
                            Text("PUMP2 (Depth vs Flow — Stepwise)").tag(SWMMCurveType.pump2)
                            Text("PUMP4 (Depth vs Flow — Continuous)").tag(SWMMCurveType.pump4)
                        }
                        .frame(width: 340)

                        Spacer()

                        Menu("Load Manufacturer-Style Template...") {
                            ForEach(SWMMPumpCurveTemplate.templates) { tpl in
                                Button("\(tpl.name) — \(tpl.description)") {
                                    curveType = tpl.curve.curveType
                                    curveRows = tpl.curve.points.map {
                                        EditableCurveRow(
                                            flowText: String(format: "%.1f", $0.flowLPS),
                                            headText: String(format: "%.2f", $0.headMeters)
                                        )
                                    }
                                    porMinText = tpl.curve.minAllowedFlowLPS.map { String(format: "%.1f", $0) } ?? ""
                                    porMaxText = tpl.curve.maxAllowedFlowLPS.map { String(format: "%.1f", $0) } ?? ""
                                }
                            }
                        }
                        .controlSize(.small)

                        Button("Add Point") {
                            curveRows.append(EditableCurveRow(flowText: "", headText: ""))
                        }
                        .controlSize(.small)
                    }

                    Text("SWMM 5.2 PUMP3 Rule: [CURVES] stores X = Head difference in strictly increasing order and Y = Flow rate. You may enter manufacturer points in ascending Flow (descending Head); uyuflow validates uniqueness and exports strictly ascending Head for SWMM.")
                        .font(.caption)
                        .foregroundStyle(.secondary)

                    HStack(spacing: 12) {
                        labeledField("Allowed POR Min Flow (L/s, optional)", text: $porMinText, placeholder: "L/s per pump")
                        labeledField("Allowed POR Max Flow (L/s, optional)", text: $porMaxText, placeholder: "L/s per pump")
                    }

                    if curveRows.isEmpty {
                        Text("No pump curve points entered yet. Click \"Add Point\" or choose a manufacturer-style template above.")
                            .font(.caption)
                            .foregroundStyle(.orange)
                            .padding(.vertical, 8)
                    } else {
                        VStack(spacing: 4) {
                            HStack {
                                Text("#").font(.caption.bold()).frame(width: 28, alignment: .leading)
                                Text("Flow per Pump (L/s)").font(.caption.bold()).frame(maxWidth: .infinity, alignment: .leading)
                                Text("Total Dynamic Head (m)").font(.caption.bold()).frame(maxWidth: .infinity, alignment: .leading)
                                Spacer().frame(width: 32)
                            }
                            ForEach($curveRows) { $row in
                                HStack {
                                    let idx = (curveRows.firstIndex(of: row) ?? 0) + 1
                                    Text("\(idx)").font(.caption.monospaced()).frame(width: 28, alignment: .leading)
                                    TextField("L/s", text: $row.flowText).textFieldStyle(.roundedBorder).controlSize(.small)
                                    TextField("m", text: $row.headText).textFieldStyle(.roundedBorder).controlSize(.small)
                                    Button {
                                        curveRows.removeAll { $0.id == row.id }
                                    } label: {
                                        Image(systemName: "trash").foregroundStyle(.red)
                                    }
                                    .buttonStyle(.plain)
                                    .frame(width: 32)
                                }
                            }
                        }
                    }

                    if !orderingErrors.isEmpty {
                        ForEach(orderingErrors, id: \.self) { err in
                            Label(err, systemImage: "exclamationmark.triangle.fill")
                                .font(.caption)
                                .foregroundStyle(.orange)
                        }
                    } else if let c = parsedCurve {
                        let exported = c.toSWMMCurvePoints(dutyPumpCount: Int(dutyPumpCountText) ?? 1, lenScale: 1.0, flowFromLPS: 1.0)
                        VStack(alignment: .leading, spacing: 3) {
                            Label("Valid SWMM \(c.curveType.rawValue) export order (X ascending):", systemImage: "checkmark.circle.fill")
                                .font(.caption.bold())
                                .foregroundStyle(.green)
                            Text(exported.map { String(format: "(X=%.2f, Y=%.2f)", $0.x, $0.y) }.joined(separator: "  →  "))
                                .font(.caption2.monospaced())
                                .foregroundStyle(.secondary)
                        }
                    }
                }
                .padding(4)
            }
        }
    }

    // MARK: - Tab 2: Cost Comparison Panel

    private var costComparisonSection: some View {
        let costs = buildEngineerCosts()
        let result = SWMMLiftStationEngine.compareCosts(
            deepTrenchLengthMeters: Double(trenchLengthText),
            deepTrenchDepthMeters: Double(trenchDepthText),
            forceMainLengthMeters: Double(fmLengthText),
            engineerCosts: costs
        )
        return VStack(alignment: .leading, spacing: 12) {
            GroupBox("Engineer-Supplied Unit Costs (Zero Defaults)") {
                VStack(alignment: .leading, spacing: 10) {
                    HStack(spacing: 12) {
                        labeledField("Currency", text: $currencyText, placeholder: "e.g. TRY or USD")
                        labeledField("Deep-Trench Length (m)", text: $trenchLengthText, placeholder: "m")
                        labeledField("Deep-Trench Depth (m)", text: $trenchDepthText, placeholder: "m")
                        labeledField("Trench Width (m)", text: $trenchWidthText, placeholder: "m")
                    }
                    HStack(spacing: 12) {
                        labeledField("Excavation (cost/m³)", text: $excCostPerM3Text, placeholder: "unit cost")
                        labeledField("Shoring/Dewatering (cost/m)", text: $shoringCostPerMText, placeholder: "unit cost")
                        labeledField("Gravity Pipe (cost/m)", text: $gravityPipeCostPerMText, placeholder: "unit cost")
                    }
                    HStack(spacing: 12) {
                        labeledField("Lift Station Civil+Mech Lump Sum", text: $liftStationLumpSumText, placeholder: "lump sum")
                        labeledField("Force Main Installed (cost/m)", text: $forceMainCostPerMText, placeholder: "unit cost")
                    }
                }
                .padding(4)
            }

            GroupBox("Cost Comparison Result (Deep Trench vs. Lift Station)") {
                switch result {
                case .blocked(let missing):
                    VStack(alignment: .leading, spacing: 6) {
                        Label("Cost comparison blocked — \(missing.count) engineer unit-cost input(s) missing:", systemImage: "lock.fill")
                            .font(.caption.bold())
                            .foregroundStyle(.orange)
                        ForEach(missing) { q in
                            Text("• \(q.question) [\(q.expectedUnit)]")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                        }
                    }
                    .padding(4)
                case .computed(let cmp):
                    VStack(alignment: .leading, spacing: 8) {
                        HStack(spacing: 20) {
                            metricCard(
                                title: "Deep Trench Gravity",
                                value: String(format: "%.0f %@", cmp.deepTrenchTotalCost, cmp.currency),
                                subtitle: String(format: "%.1f m × %.2f m depth (%.1f m³ exc.)", cmp.deepTrenchLengthMeters, cmp.deepTrenchDepthMeters, cmp.deepTrenchExcavationVolumeM3),
                                tint: cmp.lowerCostOption == "deep trench" ? .green : .secondary
                            )
                            metricCard(
                                title: "Lift Station + Force Main",
                                value: String(format: "%.0f %@", cmp.liftStationTotalCost, cmp.currency),
                                subtitle: String(format: "Force main %.1f m", cmp.liftStationForceMainLengthMeters),
                                tint: cmp.lowerCostOption == "lift station" ? .green : .secondary
                            )
                            metricCard(
                                title: "Lower-Cost Option",
                                value: cmp.lowerCostOption.capitalized,
                                subtitle: String(format: "Δ (Lift − Trench): %+.0f %@", cmp.differenceLiftMinusTrench, cmp.currency),
                                tint: .blue
                            )
                        }
                    }
                    .padding(4)
                }
            }
        }
    }

    // MARK: - Tab 3: Hydraulics, Missing Questions & Findings List

    private var hydraulicsAndFindingsSection: some View {
        let spec = buildSpec()
        let missing = SWMMLiftStationEngine.validateInputs(spec: spec, in: state.swmmModel, standard: selectedStandard)
        let hyd = SWMMLiftStationEngine.evaluateHydraulics(spec: spec, in: state.swmmModel, standard: selectedStandard)

        return VStack(alignment: .leading, spacing: 12) {
            if !missing.isEmpty {
                GroupBox("Missing Required Inputs & Unsourced Standard Questions (\(missing.count))") {
                    VStack(alignment: .leading, spacing: 4) {
                        ForEach(missing) { q in
                            HStack(alignment: .top, spacing: 6) {
                                Image(systemName: "questionmark.circle.fill").foregroundStyle(.orange).font(.caption)
                                Text("\(q.field): \(q.question) [\(q.expectedUnit)]")
                                    .font(.caption)
                            }
                        }
                    }
                    .padding(4)
                }
            }

            if let h = hyd {
                GroupBox("Live Hydraulic Check (Draft Specification)") {
                    VStack(alignment: .leading, spacing: 8) {
                        HStack(spacing: 12) {
                            metricCard(
                                title: "Static Lift",
                                value: String(format: "%.2f m", h.staticLiftMeters),
                                subtitle: h.staticLiftReference.label,
                                tint: .teal
                            )
                            metricCard(
                                title: "Operating Point",
                                value: h.operatingFlowLPS != nil && h.operatingHeadMeters != nil
                                    ? String(format: "%.2f L/s @ %.2f m", h.operatingFlowLPS!, h.operatingHeadMeters!)
                                    : "No intersection",
                                subtitle: "Flow status: \(h.flowStatus.rawValue)",
                                tint: h.flowStatus == .atOrAboveDesign ? .green : .orange
                            )
                            metricCard(
                                title: "Force-Main Velocity",
                                value: h.forceMainVelocityMS.map { String(format: "%.2f m/s", $0) } ?? "—",
                                subtitle: h.velocityStatus?.rawValue ?? "n/a",
                                tint: h.velocityStatus == .withinLimits ? .green : .orange
                            )
                            metricCard(
                                title: "Wet-Well Cycle",
                                value: h.minCycleTimeMinutes.map { String(format: "%.1f min", $0) } ?? "—",
                                subtitle: h.maxStartsPerHourComputed.map { String(format: "%.2f starts/hr", $0) } ?? "—",
                                tint: h.startsPerHourExceeded ? .red : .green
                            )
                        }
                        HStack(spacing: 16) {
                            Label("Submergence: \(h.submergenceOK ? "OK" : "Violation")", systemImage: h.submergenceOK ? "checkmark.circle.fill" : "exclamationmark.triangle.fill")
                                .font(.caption).foregroundStyle(h.submergenceOK ? .green : .orange)
                            Label("Redundancy: \(h.redundancyOK ? "OK" : "Violation / Incomplete")", systemImage: h.redundancyOK ? "checkmark.circle.fill" : "exclamationmark.triangle.fill")
                                .font(.caption).foregroundStyle(h.redundancyOK ? .green : .orange)
                            Label("Pump Curve POR: \(h.pumpCurveRangeStatus.rawValue)", systemImage: "waveform.path.ecg")
                                .font(.caption).foregroundStyle(.secondary)
                        }
                    }
                    .padding(4)
                }
            }

            GroupBox("Configured Lift Stations & Network Review Findings (\(state.swmmModel.liftStations.count))") {
                if state.swmmModel.liftStations.isEmpty {
                    Text("No lift stations have been applied to this SWMM model yet.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .padding(6)
                } else {
                    VStack(alignment: .leading, spacing: 8) {
                        ForEach(state.swmmModel.liftStations) { rec in
                            let rev = SWMMLiftStationEngine.reviewStation(record: rec, in: state.swmmModel, standard: selectedStandard)
                            VStack(alignment: .leading, spacing: 4) {
                                HStack {
                                    Text("\(rec.spec.stationID)")
                                        .font(.caption.bold())
                                    Text("Storage \(rec.storageNodeID) → Pump \(rec.pumpLinkID) → FM \(rec.forceMainConduitID) → \(rec.spec.dischargeNodeID ?? "?")")
                                        .font(.caption2.monospaced())
                                        .foregroundStyle(.secondary)
                                    Spacer()
                                    if rev.issues.isEmpty {
                                        Label("Compliant", systemImage: "checkmark.seal.fill").font(.caption2).foregroundStyle(.green)
                                    } else {
                                        Label("\(rev.issues.count) finding(s)", systemImage: "exclamationmark.triangle.fill").font(.caption2).foregroundStyle(.orange)
                                    }
                                }
                                ForEach(rev.issues) { issue in
                                    Text("• [\(issue.severity.rawValue)] \(issue.title): \(issue.detail)")
                                        .font(.caption2)
                                        .foregroundStyle(issue.severity == .error ? .red : .orange)
                                }
                            }
                            .padding(8)
                            .background(Color.secondary.opacity(0.06), in: RoundedRectangle(cornerRadius: 6))
                        }
                    }
                    .padding(4)
                }
            }
        }
    }

    // MARK: - Helpers

    private var existingFindingsCount: Int {
        state.swmmModel.liftStations.reduce(0) { acc, rec in
            acc + SWMMLiftStationEngine.reviewStation(record: rec, in: state.swmmModel, standard: selectedStandard).issues.count
        }
    }

    private func initializeTargetContext() {
        selectedStandard = state.designStandard
        guard let tid = initialTargetID, !tid.isEmpty else {
            stationID = "LS-\(state.swmmModel.liftStations.count + 1)"
            return
        }
        if initialTargetKind == "infeasible_reach",
           let reach = state.lastSWMMAutoDesignResult?.infeasibleReaches.first(where: { $0.conduitID == tid }) {
            stationID = "LS-\(reach.fromNode)"
            wetWellNodeID = reach.fromNode
            dischargeNodeID = reach.toNode
        } else if initialTargetKind == "infeasible_reach",
                  let c = state.swmmModel.conduits.first(where: { $0.id == tid }) {
            stationID = "LS-\(c.fromNode)"
            wetWellNodeID = c.fromNode
            dischargeNodeID = c.toNode
        } else {
            stationID = "LS-\(tid)"
            wetWellNodeID = tid
            if let basin = NetworkReviewer.analyzeRawTerrainOrientation(model: state.swmmModel).basins.first(where: { $0.nodeID == tid }) {
                dischargeNodeID = basin.lowestNeighborID
            }
        }
    }

    private func currentDecisionCard() -> SWMMLiftStationDecisionCard {
        let spec = buildSpec()
        let costs = buildEngineerCosts()
        if initialTargetKind == "infeasible_reach",
           let tid = initialTargetID,
           let reach = state.lastSWMMAutoDesignResult?.infeasibleReaches.first(where: { $0.conduitID == tid }) {
            return SWMMLiftStationEngine.decisionOptions(
                forInfeasibleReach: reach,
                in: state.swmmModel,
                standard: selectedStandard,
                stationSpec: spec,
                engineerCosts: costs
            )
        }
        let targetNode = wetWellNodeID.isEmpty ? (initialTargetID ?? "Target") : wetWellNodeID
        let basin = NetworkReviewer.analyzeRawTerrainOrientation(model: state.swmmModel).basins.first(where: { $0.nodeID == targetNode })
            ?? SWMMRawTerrainBasin(
                nodeID: targetNode,
                groundRaw: 0,
                lowestNeighborID: dischargeNodeID,
                lowestNeighborGroundRaw: 0,
                depthBelowLowestNeighbor: 0
            )
        return SWMMLiftStationEngine.decisionOptions(
            forBasin: basin,
            in: state.swmmModel,
            standard: selectedStandard,
            stationSpec: spec,
            engineerCosts: costs,
            deepTrenchLengthMeters: Double(trenchLengthText),
            deepTrenchDepthMeters: Double(trenchDepthText)
        )
    }

    private func buildPumpCurve() -> SWMMLiftStationPumpCurve? {
        let pts: [SWMMPumpCurvePoint] = curveRows.compactMap { row in
            guard let q = Double(row.flowText.trimmingCharacters(in: .whitespaces)),
                  let h = Double(row.headText.trimmingCharacters(in: .whitespaces)) else { return nil }
            return SWMMPumpCurvePoint(flowLPS: q, headMeters: h)
        }
        guard !pts.isEmpty else { return nil }
        return SWMMLiftStationPumpCurve(
            curveType: curveType,
            points: pts,
            minAllowedFlowLPS: Double(porMinText),
            maxAllowedFlowLPS: Double(porMaxText)
        )
    }

    private func buildSpec() -> SWMMLiftStationSpec {
        SWMMLiftStationSpec(
            stationID: stationID.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? "LS-1" : stationID.trimmingCharacters(in: .whitespacesAndNewlines),
            wetWellNodeID: wetWellNodeID,
            dischargeNodeID: dischargeNodeID.isEmpty ? nil : dischargeNodeID,
            designFlowLPS: Double(designFlowText),
            averageFlowLPS: Double(averageFlowText),
            peakingFactor: Double(peakingFactorText),
            forceMainLengthMeters: Double(fmLengthText),
            forceMainDiameterMeters: Double(fmDiameterText),
            forceMainMaterial: fmMaterialText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? nil : fmMaterialText,
            forceMainRoughness: Double(fmRoughnessText),
            minorLossK: Double(minorLossKText),
            engineerMinVelocityMS: Double(engMinVelText),
            engineerMaxVelocityMS: Double(engMaxVelText),
            engineerMinInstalledPumps: Int(engMinPumpsText),
            engineerStandbyPumpsRequired: Int(engStandbyPumpsText),
            numberOfPumps: Int(numberOfPumpsText),
            dutyPumpCount: Int(dutyPumpCountText),
            pumpCurve: buildPumpCurve(),
            wetWellActiveVolumeM3: Double(activeVolumeText),
            wetWellPlanAreaM2: Double(planAreaText),
            startDepthMeters: Double(startDepthText),
            stopDepthMeters: Double(stopDepthText),
            minimumSubmergenceMeters: Double(minSubmergenceText),
            maxStartsPerHour: Double(maxStartsPerHourText),
            staticLiftReference: staticLiftRef
        )
    }

    private func buildEngineerCosts() -> SWMMLiftStationEngineerUnitCosts? {
        let hasAny = ![
            currencyText, excCostPerM3Text, shoringCostPerMText,
            gravityPipeCostPerMText, trenchWidthText, liftStationLumpSumText, forceMainCostPerMText
        ].allSatisfy { $0.trimmingCharacters(in: .whitespaces).isEmpty }
        guard hasAny else { return nil }
        return SWMMLiftStationEngineerUnitCosts(
            currency: currencyText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? nil : currencyText,
            deepTrenchExcavationPerM3: Double(excCostPerM3Text),
            deepTrenchShoringPerMeter: Double(shoringCostPerMText),
            deepTrenchPipePerMeter: Double(gravityPipeCostPerMText),
            deepTrenchWidthMeters: Double(trenchWidthText),
            liftStationCivilMechanicalLumpSum: Double(liftStationLumpSumText),
            forceMainPerMeter: Double(forceMainCostPerMText)
        )
    }

    private func applyConfirmed(spec: SWMMLiftStationSpec) {
        let res = SWMMLiftStationEngine.apply(
            spec: spec,
            to: state.swmmModel,
            standard: selectedStandard,
            confirmed: confirmApply
        )
        switch res {
        case .requiresConfirmation:
            statusIsError = true
            statusBanner = "Confirmation required before modifying the SWMM model."
        case .blocked(let missing):
            statusIsError = true
            statusBanner = "Blocked: \(missing.count) required input(s) missing. Switch to Hydraulics & Findings tab to view the question list."
        case .applied(let updatedModel, let record):
            state.designStandard = selectedStandard
            state.mutateSWMM { m in m = updatedModel }
            state.lastRunMessage = "Applied lift station \(record.spec.stationID) (Storage \(record.storageNodeID), Pump \(record.pumpLinkID), FM \(record.forceMainConduitID))"
            statusIsError = false
            statusBanner = "Applied lift station \(record.spec.stationID) to SWMM model."
            if runSimAfterApply {
                state.runAnalysis(showPopup: false)
            }
            selectedTab = 3
        }
    }

    private func labeledField(_ label: String, text: Binding<String>, placeholder: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(label).font(.caption).foregroundStyle(.secondary)
            TextField(placeholder, text: text)
                .textFieldStyle(.roundedBorder)
                .controlSize(.small)
        }
    }

    private func metricCard(title: String, value: String, subtitle: String, tint: Color) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(title).font(.caption2).foregroundStyle(.secondary)
            Text(value).font(.system(size: 13, weight: .bold, design: .monospaced)).foregroundStyle(tint)
            Text(subtitle).font(.caption2).foregroundStyle(.secondary)
        }
        .padding(8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(tint.opacity(0.08), in: RoundedRectangle(cornerRadius: 7))
    }
}
