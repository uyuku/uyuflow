import SwiftUI
import EPANETCore

/// Multi-track SWMM longitudinal hydraulic profile viewer.
/// Displays Ground/Rim, manhole shafts, pipe invert/crown barrels (with offsets), HGL water fill,
/// dashed EGL (`HGL + v²/(2g)`), and red inverted-triangle flooding/surcharge markers, aligned
/// directly above synchronized attribute tracks (Lateral Inflow, Total Inflow, Conduit Flow,
/// Velocity, Fullness d/D, Flooding, and Pollutant Concentrations) sharing the same distance axis.
struct SWMMMultiTrackProfileView: View {
    let path: HGLProfilePath
    let flowUnits: SWMMFlowUnits
    let periodCount: Int
    let formattedTime: String
    @Binding var selectedPeriod: Int
    var surface2DWSE: [Double?] = []

    @State private var showEGL: Bool = true
    @State private var show2DWaterSurface: Bool = true
    @State private var showSurchargeMarkers: Bool = true

    private var has2DWaterSurface: Bool {
        surface2DWSE.count == path.points.count && surface2DWSE.contains(where: { $0 != nil })
    }
    @State private var showLateralInflow: Bool = true
    @State private var showTotalInflow: Bool = true
    @State private var showConduitFlow: Bool = true
    @State private var showVelocity: Bool = false
    @State private var showFullness: Bool = false
    @State private var showFlooding: Bool = false
    @State private var enabledPollutants: Set<String> = []
    @State private var didInitPollutants: Bool = false

    @State private var hoverDistance: Double? = nil
    @State private var isPlaying: Bool = false
    @State private var playTask: Task<Void, Never>? = nil

    private let leftPad: CGFloat = 56
    private let rightPad: CGFloat = 18

    private var lenUnit: String { flowUnits.lengthLabel }
    private var flowUnit: String { flowUnits.flowLabel }
    private var velUnit: String { flowUnits.velocityLabel }

    private var floodedCount: Int {
        path.points.filter(\.isFlooded).count
    }

    private var surchargedCount: Int {
        path.points.filter { $0.isSurcharged && !$0.isFlooded }.count
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            // Header + playback scrubber
            HStack(spacing: 10) {
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: 8) {
                        Text("SWMM Profile: \(path.nodeIDs.first ?? "") → \(path.nodeIDs.last ?? "")")
                            .font(.headline)
                        if floodedCount > 0 {
                            Label("\(floodedCount) flooded", systemImage: "exclamationmark.triangle.fill")
                                .font(.caption2.weight(.semibold))
                                .foregroundStyle(.white)
                                .padding(.horizontal, 6)
                                .padding(.vertical, 2)
                                .background(Color.red, in: Capsule())
                        } else if surchargedCount > 0 {
                            Label("\(surchargedCount) surcharged", systemImage: "arrow.up.circle.fill")
                                .font(.caption2.weight(.semibold))
                                .foregroundStyle(.white)
                                .padding(.horizontal, 6)
                                .padding(.vertical, 2)
                                .background(Color.orange, in: Capsule())
                        }
                    }
                    Text(String(format: "Path: %d nodes, %d links • Length: %.1f %@ • Time: %@", path.nodeIDs.count, path.linkIDs.count, path.totalLength, lenUnit, formattedTime))
                        .font(.system(size: 11, design: .monospaced))
                        .foregroundStyle(.secondary)
                }

                Spacer()

                if periodCount > 1 {
                    HStack(spacing: 6) {
                        Button {
                            togglePlayback()
                        } label: {
                            Image(systemName: isPlaying ? "pause.fill" : "play.fill")
                                .frame(width: 16)
                        }
                        .controlSize(.small)
                        .help(isPlaying ? "Pause animation" : "Animate profile over time")

                        Slider(
                            value: Binding(
                                get: { Double(selectedPeriod) },
                                set: { selectedPeriod = max(0, min(periodCount - 1, Int($0.rounded()))) }
                            ),
                            in: 0...Double(max(1, periodCount - 1)),
                            step: 1
                        )
                        .frame(width: 140)

                        Text(formattedTime)
                            .font(.system(size: 11, weight: .semibold, design: .monospaced))
                            .frame(width: 44, alignment: .trailing)
                    }
                }
            }

            // Track visibility controls
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 6) {
                    trackPill("EGL", isOn: $showEGL, color: .indigo)
                    if has2DWaterSurface {
                        trackPill("2D Water Surface", isOn: $show2DWaterSurface, color: .teal)
                    }
                    trackPill("Markers", isOn: $showSurchargeMarkers, color: .red)
                    Divider().frame(height: 14)
                    trackPill("Lateral Inflow", isOn: $showLateralInflow, color: Color(red: 0.78, green: 0.30, blue: 0.36))
                    trackPill("Total Inflow", isOn: $showTotalInflow, color: Color(red: 0.18, green: 0.62, blue: 0.34))
                    trackPill("Conduit Flow", isOn: $showConduitFlow, color: Color(red: 0.12, green: 0.56, blue: 0.76))
                    trackPill("Velocity", isOn: $showVelocity, color: .orange)
                    trackPill("Fullness (d/D)", isOn: $showFullness, color: .purple)
                    trackPill("Flooding", isOn: $showFlooding, color: .red)
                    ForEach(Array(path.pollutantNames.enumerated()), id: \.offset) { idx, name in
                        let unit = idx < path.pollutantUnits.count ? path.pollutantUnits[idx] : "mg/L"
                        let binding = Binding<Bool>(
                            get: { enabledPollutants.contains(name) },
                            set: { on in
                                if on { enabledPollutants.insert(name) } else { enabledPollutants.remove(name) }
                            }
                        )
                        trackPill("\(name) (\(unit))", isOn: binding, color: .pink)
                    }
                }
                .padding(.vertical, 1)
            }

            // Live hover readout strip
            hoverReadoutBar

            // Synchronized Main Profile + Stacked Attribute Tracks
            ScrollView(.vertical) {
                VStack(spacing: 6) {
                    mainLongitudinalProfileCanvas
                        .frame(height: 280)

                    if showLateralInflow {
                        nodeAttributeTrack(
                            title: "Lateral Inflow",
                            unit: flowUnit,
                            color: Color(red: 0.78, green: 0.32, blue: 0.38),
                            values: path.points.map { $0.lateralInflow ?? 0.0 }
                        )
                    }

                    if showTotalInflow {
                        nodeAttributeTrack(
                            title: "Total Inflow",
                            unit: flowUnit,
                            color: Color(red: 0.22, green: 0.66, blue: 0.36),
                            values: path.points.map { $0.totalInflow ?? 0.0 }
                        )
                    }

                    if showConduitFlow {
                        linkAttributeTrack(
                            title: "Conduit Flow",
                            unit: flowUnit,
                            color: Color(red: 0.16, green: 0.60, blue: 0.82),
                            values: path.segments.map { $0.flow ?? 0.0 },
                            referenceLine: nil
                        )
                    }

                    if showVelocity {
                        linkAttributeTrack(
                            title: "Velocity",
                            unit: velUnit,
                            color: Color.orange,
                            values: path.segments.map { abs($0.velocity ?? 0.0) },
                            referenceLine: nil
                        )
                    }

                    if showFullness {
                        linkAttributeTrack(
                            title: "Fullness (d/D)",
                            unit: "ratio",
                            color: Color.purple,
                            values: path.segments.map { $0.fullness ?? 0.0 },
                            referenceLine: 1.0
                        )
                    }

                    if showFlooding {
                        nodeAttributeTrack(
                            title: "Node Flooding",
                            unit: flowUnit,
                            color: Color.red,
                            values: path.points.map { $0.flooding ?? 0.0 }
                        )
                    }

                    ForEach(Array(path.pollutantNames.enumerated()), id: \.offset) { idx, name in
                        if enabledPollutants.contains(name) {
                            let unit = idx < path.pollutantUnits.count ? path.pollutantUnits[idx] : "mg/L"
                            nodeAttributeTrack(
                                title: "\(name) Concentration",
                                unit: unit,
                                color: Color.pink,
                                values: path.points.map { $0.pollutantValues[name] ?? 0.0 }
                            )
                        }
                    }
                }
            }
        }
        .onAppear {
            if !didInitPollutants {
                didInitPollutants = true
                enabledPollutants = Set(path.pollutantNames)
                if floodedCount > 0 { showFlooding = true }
            }
        }
        .onChange(of: path.pollutantNames) { _, newNames in
            for n in newNames where !enabledPollutants.contains(n) {
                enabledPollutants.insert(n)
            }
        }
        .onDisappear {
            stopPlayback()
        }
    }

    // MARK: - Controls & Readout

    private func trackPill(_ label: String, isOn: Binding<Bool>, color: Color) -> some View {
        Button {
            isOn.wrappedValue.toggle()
        } label: {
            HStack(spacing: 4) {
                Circle()
                    .fill(isOn.wrappedValue ? color : Color.secondary.opacity(0.35))
                    .frame(width: 7, height: 7)
                Text(label)
                    .font(.system(size: 11, weight: isOn.wrappedValue ? .semibold : .regular))
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 3)
            .background(
                isOn.wrappedValue ? color.opacity(0.14) : Color.secondary.opacity(0.08),
                in: Capsule()
            )
            .overlay(
                Capsule().stroke(isOn.wrappedValue ? color.opacity(0.45) : Color.clear, lineWidth: 1)
            )
        }
        .buttonStyle(.plain)
    }

    @ViewBuilder
    private var hoverReadoutBar: some View {
        if let dist = hoverDistance, let nearestPt = nearestPoint(to: dist) {
            let seg = segmentContaining(distance: dist)
            HStack(spacing: 10) {
                Text("\(nearestPt.nodeID) @ \(String(format: "%.1f", nearestPt.distance)) \(lenUnit)")
                    .font(.system(size: 11, weight: .bold, design: .monospaced))
                Text(String(format: "Inv %.2f • Rim %.2f", nearestPt.elevation, nearestPt.crownElevation ?? nearestPt.elevation))
                    .font(.system(size: 11, design: .monospaced))
                    .foregroundStyle(.secondary)
                if let h = nearestPt.hgl {
                    Text(String(format: "HGL %.2f", h))
                        .font(.system(size: 11, weight: .semibold, design: .monospaced))
                        .foregroundStyle(.blue)
                }
                if let e = nearestPt.egl {
                    Text(String(format: "EGL %.2f", e))
                        .font(.system(size: 11, design: .monospaced))
                        .foregroundStyle(.indigo)
                }
                if let lat = nearestPt.lateralInflow {
                    Text(String(format: "Lat %.2f %@", lat, flowUnit))
                        .font(.system(size: 11, design: .monospaced))
                        .foregroundStyle(Color(red: 0.78, green: 0.30, blue: 0.36))
                }
                if let seg, let q = seg.flow, let v = seg.velocity {
                    Text(String(format: "| %@: Q=%.2f %@, V=%.2f %@, d/D=%.2f", seg.linkID, q, flowUnit, v, velUnit, seg.fullness ?? 0))
                        .font(.system(size: 11, design: .monospaced))
                        .foregroundStyle(.secondary)
                }
                Spacer()
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 4)
            .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 6))
        } else {
            Text("Move pointer over the profile or any track to inspect synchronized node, conduit, HGL/EGL, inflow, and water quality values.")
                .font(.caption2)
                .foregroundStyle(.secondary)
                .padding(.horizontal, 2)
        }
    }

    // MARK: - Main Longitudinal Profile Canvas

    private var mainLongitudinalProfileCanvas: some View {
        let totalLen = max(path.totalLength, 1e-3)
        let (minElev, maxElev) = elevationBounds()
        let elevSpan = max(maxElev - minElev, 0.5)

        return GeometryReader { geo in
            let plotW = max(20, geo.size.width - leftPad - rightPad)

            Canvas { ctx, size in
                let topPad: CGFloat = 14
                let bottomPad: CGFloat = 24
                let plotH = max(20, size.height - topPad - bottomPad)

                func xOf(_ d: Double) -> CGFloat {
                    leftPad + CGFloat(d / totalLen) * plotW
                }
                func yOf(_ z: Double) -> CGFloat {
                    topPad + CGFloat(1.0 - (z - minElev) / elevSpan) * plotH
                }

                // Plot background
                let plotRect = CGRect(x: leftPad, y: topPad, width: plotW, height: plotH)
                ctx.fill(Path(plotRect), with: .color(Color(nsColor: .textBackgroundColor)))

                // Horizontal gridlines & Y elevation labels (5 ticks)
                let yTicks = 5
                for i in 0...yTicks {
                    let frac = Double(i) / Double(yTicks)
                    let z = minElev + frac * elevSpan
                    let y = yOf(z)
                    var grid = Path()
                    grid.move(to: CGPoint(x: leftPad, y: y))
                    grid.addLine(to: CGPoint(x: leftPad + plotW, y: y))
                    ctx.stroke(grid, with: .color(Color.secondary.opacity(0.16)), lineWidth: 0.8)

                    let lbl = Text(String(format: "%.2f", z))
                        .font(.system(size: 9.5, design: .monospaced))
                        .foregroundColor(.secondary)
                    ctx.draw(lbl, at: CGPoint(x: leftPad - 6, y: y), anchor: .trailing)
                }

                // 1. Ground / Soil surface fill (warm earth tone)
                if path.points.count >= 2 {
                    var groundFill = Path()
                    groundFill.move(to: CGPoint(x: xOf(path.points[0].distance), y: topPad + plotH))
                    for pt in path.points {
                        let rim = pt.crownElevation ?? (pt.elevation + 2.0)
                        groundFill.addLine(to: CGPoint(x: xOf(pt.distance), y: yOf(rim)))
                    }
                    groundFill.addLine(to: CGPoint(x: xOf(path.points.last!.distance), y: topPad + plotH))
                    groundFill.closeSubpath()
                    ctx.fill(groundFill, with: .color(Color(red: 0.83, green: 0.76, blue: 0.69).opacity(0.55)))

                    var groundLine = Path()
                    for (idx, pt) in path.points.enumerated() {
                        let rim = pt.crownElevation ?? (pt.elevation + 2.0)
                        let p = CGPoint(x: xOf(pt.distance), y: yOf(rim))
                        if idx == 0 { groundLine.move(to: p) } else { groundLine.addLine(to: p) }
                    }
                    ctx.stroke(groundLine, with: .color(Color(red: 0.45, green: 0.36, blue: 0.28)), lineWidth: 1.5)
                }

                // 2. HGL Water Fill (translucent cyan/blue between invert/pipe bottom and HGL)
                let hglPoints = path.points.filter { $0.hgl != nil }
                if hglPoints.count >= 2 {
                    var waterPoly = Path()
                    waterPoly.move(to: CGPoint(x: xOf(hglPoints[0].distance), y: yOf(hglPoints[0].elevation)))
                    for pt in hglPoints {
                        waterPoly.addLine(to: CGPoint(x: xOf(pt.distance), y: yOf(pt.hgl!)))
                    }
                    for pt in hglPoints.reversed() {
                        waterPoly.addLine(to: CGPoint(x: xOf(pt.distance), y: yOf(pt.elevation)))
                    }
                    waterPoly.closeSubpath()
                    ctx.fill(waterPoly, with: .color(Color.cyan.opacity(0.30)))
                }

                // 3. Conduit barrels (true stepped invert & crown polygons with drop offsets)
                for seg in path.segments {
                    var barrel = Path()
                    barrel.move(to: CGPoint(x: xOf(seg.fromDistance), y: yOf(seg.fromInvert)))
                    barrel.addLine(to: CGPoint(x: xOf(seg.toDistance), y: yOf(seg.toInvert)))
                    barrel.addLine(to: CGPoint(x: xOf(seg.toDistance), y: yOf(seg.toCrown)))
                    barrel.addLine(to: CGPoint(x: xOf(seg.fromDistance), y: yOf(seg.fromCrown)))
                    barrel.closeSubpath()
                    ctx.fill(barrel, with: .color(Color.white.opacity(0.75)))
                    ctx.stroke(barrel, with: .color(Color(red: 0.22, green: 0.27, blue: 0.35)), lineWidth: 1.3)
                }

                // 4. Vertical Manhole Shafts
                let shaftHalfW: CGFloat = max(2.0, min(4.0, plotW / CGFloat(max(path.points.count * 5, 1))))
                for pt in path.points {
                    let rim = pt.crownElevation ?? (pt.elevation + 2.0)
                    let x = xOf(pt.distance)
                    let yTop = yOf(rim)
                    let yBot = yOf(pt.elevation)
                    let rect = CGRect(x: x - shaftHalfW, y: min(yTop, yBot), width: shaftHalfW * 2, height: max(2, abs(yBot - yTop)))
                    ctx.fill(Path(rect), with: .color(Color.white.opacity(0.88)))
                    ctx.stroke(Path(rect), with: .color(Color(red: 0.30, green: 0.35, blue: 0.42)), lineWidth: 1.0)
                }

                // 5. HGL line
                if hglPoints.count >= 2 {
                    var hglLine = Path()
                    for (idx, pt) in hglPoints.enumerated() {
                        let p = CGPoint(x: xOf(pt.distance), y: yOf(pt.hgl!))
                        if idx == 0 { hglLine.move(to: p) } else { hglLine.addLine(to: p) }
                    }
                    ctx.stroke(hglLine, with: .color(Color(red: 0.04, green: 0.48, blue: 0.88)), lineWidth: 2.2)
                }

                // 6. EGL dashed line (HGL + v²/2g)
                if showEGL {
                    let eglPoints = path.points.filter { $0.egl != nil }
                    if eglPoints.count >= 2 {
                        var eglLine = Path()
                        for (idx, pt) in eglPoints.enumerated() {
                            let p = CGPoint(x: xOf(pt.distance), y: yOf(pt.egl!))
                            if idx == 0 { eglLine.move(to: p) } else { eglLine.addLine(to: p) }
                        }
                        ctx.stroke(
                            eglLine,
                            with: .color(Color(red: 0.12, green: 0.22, blue: 0.62)),
                            style: StrokeStyle(lineWidth: 1.6, dash: [6, 4])
                        )
                    }
                }

                // 6b. 2D Water Surface line (from coupled 2D surface mesh)
                if show2DWaterSurface && has2DWaterSurface {
                    var wse2DLine = Path()
                    var started = false
                    for (idx, pt) in path.points.enumerated() {
                        if let z2d = surface2DWSE[idx] {
                            let p = CGPoint(x: xOf(pt.distance), y: yOf(z2d))
                            if !started {
                                wse2DLine.move(to: p)
                                started = true
                            } else {
                                wse2DLine.addLine(to: p)
                            }
                        } else {
                            started = false
                        }
                    }
                    ctx.stroke(wse2DLine, with: .color(Color.teal), lineWidth: 2.0)
                }

                // 7. Red inverted triangle surcharge / flooding markers
                if showSurchargeMarkers {
                    for pt in path.points where pt.isFlooded || pt.isSurcharged {
                        let x = xOf(pt.distance)
                        let markerZ = pt.isFlooded ? (pt.crownElevation ?? pt.hgl ?? pt.elevation) : (pt.hgl ?? pt.elevation)
                        let y = yOf(markerZ)
                        var tri = Path()
                        tri.move(to: CGPoint(x: x, y: y + 1))
                        tri.addLine(to: CGPoint(x: x - 4.5, y: y - 7.5))
                        tri.addLine(to: CGPoint(x: x + 4.5, y: y - 7.5))
                        tri.closeSubpath()
                        ctx.fill(tri, with: .color(pt.isFlooded ? Color.red : Color.orange))
                        ctx.stroke(tri, with: .color(Color.white.opacity(0.9)), lineWidth: 0.7)
                    }
                }

                // 8. Distance X-axis ticks
                let xTicks = 5
                for i in 0...xTicks {
                    let d = totalLen * Double(i) / Double(xTicks)
                    let x = xOf(d)
                    let lbl = Text(String(format: "%.0f", d))
                        .font(.system(size: 9.5, design: .monospaced))
                        .foregroundColor(.secondary)
                    ctx.draw(lbl, at: CGPoint(x: x, y: topPad + plotH + 10), anchor: .center)
                }
                let xAxisTitle = Text("Distance (\(lenUnit))")
                    .font(.system(size: 9.5, weight: .medium))
                    .foregroundColor(.secondary)
                ctx.draw(xAxisTitle, at: CGPoint(x: leftPad + plotW / 2, y: size.height - 5), anchor: .center)

                // 9. Plot border
                ctx.stroke(Path(plotRect), with: .color(Color.secondary.opacity(0.35)), lineWidth: 1.0)

                // 10. Synchronized hover crosshair
                if let hd = hoverDistance {
                    let hx = xOf(hd)
                    var line = Path()
                    line.move(to: CGPoint(x: hx, y: topPad))
                    line.addLine(to: CGPoint(x: hx, y: topPad + plotH))
                    ctx.stroke(line, with: .color(Color.accentColor.opacity(0.75)), style: StrokeStyle(lineWidth: 1.1, dash: [3, 3]))
                }
            }
            .overlay(alignment: .topTrailing) {
                profileLegendBadge
                    .padding(.top, 18)
                    .padding(.trailing, 24)
            }
            .contentShape(Rectangle())
            .onContinuousHover { phase in
                switch phase {
                case .active(let loc):
                    let clamped = max(0.0, min(1.0, Double((loc.x - leftPad) / plotW)))
                    hoverDistance = clamped * totalLen
                case .ended:
                    hoverDistance = nil
                }
            }
        }
    }

    private var profileLegendBadge: some View {
        HStack(spacing: 10) {
            legendItem(color: Color(red: 0.04, green: 0.48, blue: 0.88), label: "HGL", dashed: false)
            if showEGL {
                legendItem(color: Color(red: 0.12, green: 0.22, blue: 0.62), label: "EGL", dashed: true)
            }
            if show2DWaterSurface && has2DWaterSurface {
                legendItem(color: Color.teal, label: "2D Water Surface", dashed: false)
            }
            legendItem(color: Color(red: 0.45, green: 0.36, blue: 0.28), label: "Ground", dashed: false)
            if showSurchargeMarkers {
                HStack(spacing: 3) {
                    Text("▼").font(.system(size: 9)).foregroundStyle(.red)
                    Text("Flood / Surcharge").font(.system(size: 9.5)).foregroundStyle(.secondary)
                }
            }
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 4)
        .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: 6))
        .overlay(RoundedRectangle(cornerRadius: 6).stroke(Color.secondary.opacity(0.25), lineWidth: 0.7))
    }

    private func legendItem(color: Color, label: String, dashed: Bool) -> some View {
        HStack(spacing: 4) {
            Path { p in
                p.move(to: CGPoint(x: 0, y: 4))
                p.addLine(to: CGPoint(x: 14, y: 4))
            }
            .stroke(color, style: StrokeStyle(lineWidth: 2, dash: dashed ? [4, 2] : []))
            .frame(width: 14, height: 8)
            Text(label).font(.system(size: 9.5)).foregroundStyle(.secondary)
        }
    }

    // MARK: - Synchronized Stacked Attribute Tracks

    private func nodeAttributeTrack(title: String, unit: String, color: Color, values: [Double]) -> some View {
        let totalLen = max(path.totalLength, 1e-3)
        let lo = min(0.0, values.min() ?? 0.0)
        let hiRaw = values.max() ?? 1.0
        let hi = hiRaw > lo + 1e-6 ? hiRaw * 1.12 : lo + 1.0
        let span = max(hi - lo, 1e-6)

        return GeometryReader { geo in
            let plotW = max(20, geo.size.width - leftPad - rightPad)

            Canvas { ctx, size in
                let topPad: CGFloat = 16
                let bottomPad: CGFloat = 8
                let plotH = max(16, size.height - topPad - bottomPad)
                let plotRect = CGRect(x: leftPad, y: topPad, width: plotW, height: plotH)

                ctx.fill(Path(plotRect), with: .color(Color(nsColor: .textBackgroundColor)))

                func xOf(_ d: Double) -> CGFloat {
                    leftPad + CGFloat(d / totalLen) * plotW
                }
                func yOf(_ v: Double) -> CGFloat {
                    topPad + CGFloat(1.0 - (v - lo) / span) * plotH
                }

                // 3 horizontal gridlines + Y labels
                for i in 0...2 {
                    let frac = Double(i) / 2.0
                    let v = lo + frac * span
                    let y = yOf(v)
                    var grid = Path()
                    grid.move(to: CGPoint(x: leftPad, y: y))
                    grid.addLine(to: CGPoint(x: leftPad + plotW, y: y))
                    ctx.stroke(grid, with: .color(Color.secondary.opacity(0.14)), lineWidth: 0.7)

                    let lbl = Text(formatCompact(v))
                        .font(.system(size: 9, design: .monospaced))
                        .foregroundColor(.secondary)
                    ctx.draw(lbl, at: CGPoint(x: leftPad - 6, y: y), anchor: .trailing)
                }

                // Zero baseline
                let yZero = yOf(0.0)
                var baseLine = Path()
                baseLine.move(to: CGPoint(x: leftPad, y: yZero))
                baseLine.addLine(to: CGPoint(x: leftPad + plotW, y: yZero))
                ctx.stroke(baseLine, with: .color(Color.secondary.opacity(0.3)), lineWidth: 0.8)

                // Filled area + curve
                if path.points.count >= 2 && values.count == path.points.count {
                    var area = Path()
                    area.move(to: CGPoint(x: xOf(path.points[0].distance), y: yZero))
                    for (idx, pt) in path.points.enumerated() {
                        area.addLine(to: CGPoint(x: xOf(pt.distance), y: yOf(values[idx])))
                    }
                    area.addLine(to: CGPoint(x: xOf(path.points.last!.distance), y: yZero))
                    area.closeSubpath()
                    ctx.fill(area, with: .color(color.opacity(0.28)))

                    var line = Path()
                    for (idx, pt) in path.points.enumerated() {
                        let p = CGPoint(x: xOf(pt.distance), y: yOf(values[idx]))
                        if idx == 0 { line.move(to: p) } else { line.addLine(to: p) }
                    }
                    ctx.stroke(line, with: .color(color), lineWidth: 1.7)
                }

                // Track title
                let header = Text("\(title) (\(unit))")
                    .font(.system(size: 10, weight: .semibold))
                    .foregroundColor(color)
                ctx.draw(header, at: CGPoint(x: leftPad + 6, y: 8), anchor: .leading)

                ctx.stroke(Path(plotRect), with: .color(Color.secondary.opacity(0.30)), lineWidth: 0.9)

                if let hd = hoverDistance {
                    let hx = xOf(hd)
                    var cross = Path()
                    cross.move(to: CGPoint(x: hx, y: topPad))
                    cross.addLine(to: CGPoint(x: hx, y: topPad + plotH))
                    ctx.stroke(cross, with: .color(Color.accentColor.opacity(0.75)), style: StrokeStyle(lineWidth: 1.1, dash: [3, 3]))
                }
            }
            .contentShape(Rectangle())
            .onContinuousHover { phase in
                switch phase {
                case .active(let loc):
                    let clamped = max(0.0, min(1.0, Double((loc.x - leftPad) / plotW)))
                    hoverDistance = clamped * totalLen
                case .ended:
                    hoverDistance = nil
                }
            }
        }
        .frame(height: 84)
    }

    private func linkAttributeTrack(title: String, unit: String, color: Color, values: [Double], referenceLine: Double?) -> some View {
        let totalLen = max(path.totalLength, 1e-3)
        let lo = min(0.0, values.min() ?? 0.0)
        var hiRaw = values.max() ?? 1.0
        if let ref = referenceLine { hiRaw = max(hiRaw, ref * 1.05) }
        let hi = hiRaw > lo + 1e-6 ? hiRaw * 1.12 : lo + 1.0
        let span = max(hi - lo, 1e-6)

        return GeometryReader { geo in
            let plotW = max(20, geo.size.width - leftPad - rightPad)

            Canvas { ctx, size in
                let topPad: CGFloat = 16
                let bottomPad: CGFloat = 8
                let plotH = max(16, size.height - topPad - bottomPad)
                let plotRect = CGRect(x: leftPad, y: topPad, width: plotW, height: plotH)

                ctx.fill(Path(plotRect), with: .color(Color(nsColor: .textBackgroundColor)))

                func xOf(_ d: Double) -> CGFloat {
                    leftPad + CGFloat(d / totalLen) * plotW
                }
                func yOf(_ v: Double) -> CGFloat {
                    topPad + CGFloat(1.0 - (v - lo) / span) * plotH
                }

                for i in 0...2 {
                    let frac = Double(i) / 2.0
                    let v = lo + frac * span
                    let y = yOf(v)
                    var grid = Path()
                    grid.move(to: CGPoint(x: leftPad, y: y))
                    grid.addLine(to: CGPoint(x: leftPad + plotW, y: y))
                    ctx.stroke(grid, with: .color(Color.secondary.opacity(0.14)), lineWidth: 0.7)

                    let lbl = Text(formatCompact(v))
                        .font(.system(size: 9, design: .monospaced))
                        .foregroundColor(.secondary)
                    ctx.draw(lbl, at: CGPoint(x: leftPad - 6, y: y), anchor: .trailing)
                }

                if let ref = referenceLine, ref >= lo && ref <= hi {
                    let ry = yOf(ref)
                    var refPath = Path()
                    refPath.move(to: CGPoint(x: leftPad, y: ry))
                    refPath.addLine(to: CGPoint(x: leftPad + plotW, y: ry))
                    ctx.stroke(refPath, with: .color(Color.red.opacity(0.6)), style: StrokeStyle(lineWidth: 1.0, dash: [4, 3]))
                }

                let yZero = yOf(0.0)
                if values.count == path.segments.count {
                    for (idx, seg) in path.segments.enumerated() {
                        let x1 = xOf(seg.fromDistance)
                        let x2 = xOf(seg.toDistance)
                        let yVal = yOf(values[idx])
                        let rect = CGRect(
                            x: min(x1, x2),
                            y: min(yVal, yZero),
                            width: max(1.0, abs(x2 - x1)),
                            height: max(1.0, abs(yZero - yVal))
                        )
                        ctx.fill(Path(rect), with: .color(color.opacity(0.32)))
                        var topEdge = Path()
                        topEdge.move(to: CGPoint(x: x1, y: yVal))
                        topEdge.addLine(to: CGPoint(x: x2, y: yVal))
                        ctx.stroke(topEdge, with: .color(color), lineWidth: 1.8)
                    }
                }

                let header = Text("\(title) (\(unit))")
                    .font(.system(size: 10, weight: .semibold))
                    .foregroundColor(color)
                ctx.draw(header, at: CGPoint(x: leftPad + 6, y: 8), anchor: .leading)

                ctx.stroke(Path(plotRect), with: .color(Color.secondary.opacity(0.30)), lineWidth: 0.9)

                if let hd = hoverDistance {
                    let hx = xOf(hd)
                    var cross = Path()
                    cross.move(to: CGPoint(x: hx, y: topPad))
                    cross.addLine(to: CGPoint(x: hx, y: topPad + plotH))
                    ctx.stroke(cross, with: .color(Color.accentColor.opacity(0.75)), style: StrokeStyle(lineWidth: 1.1, dash: [3, 3]))
                }
            }
            .contentShape(Rectangle())
            .onContinuousHover { phase in
                switch phase {
                case .active(let loc):
                    let clamped = max(0.0, min(1.0, Double((loc.x - leftPad) / plotW)))
                    hoverDistance = clamped * totalLen
                case .ended:
                    hoverDistance = nil
                }
            }
        }
        .frame(height: 84)
    }

    // MARK: - Helpers

    private func elevationBounds() -> (Double, Double) {
        var lo = Double.infinity
        var hi = -Double.infinity
        for pt in path.points {
            lo = min(lo, pt.elevation)
            hi = max(hi, pt.elevation)
            if let r = pt.crownElevation { lo = min(lo, r); hi = max(hi, r) }
            if let h = pt.hgl { lo = min(lo, h); hi = max(hi, h) }
            if showEGL, let e = pt.egl { hi = max(hi, e) }
        }
        if show2DWaterSurface && has2DWaterSurface {
            for z in surface2DWSE.compactMap({ $0 }) {
                lo = min(lo, z); hi = max(hi, z)
            }
        }
        for seg in path.segments {
            lo = min(lo, seg.fromInvert, seg.toInvert)
            hi = max(hi, seg.fromCrown, seg.toCrown)
        }
        guard lo.isFinite, hi.isFinite else { return (0, 10) }
        let span = max(hi - lo, 1.0)
        return (lo - span * 0.08, hi + span * 0.14)
    }

    private func nearestPoint(to dist: Double) -> HGLProfilePoint? {
        path.points.min(by: { abs($0.distance - dist) < abs($1.distance - dist) })
    }

    private func segmentContaining(distance: Double) -> HGLProfileLinkSegment? {
        path.segments.first { distance >= $0.fromDistance && distance <= $0.toDistance }
    }

    private func formatCompact(_ v: Double) -> String {
        if abs(v) >= 100 { return String(format: "%.0f", v) }
        if abs(v) >= 10 { return String(format: "%.1f", v) }
        return String(format: "%.2f", v)
    }

    private func togglePlayback() {
        if isPlaying {
            stopPlayback()
        } else {
            isPlaying = true
            let total = periodCount
            playTask = Task { @MainActor in
                while !Task.isCancelled && isPlaying && total > 1 {
                    try? await Task.sleep(nanoseconds: 250_000_000)
                    guard !Task.isCancelled && isPlaying else { break }
                    selectedPeriod = (selectedPeriod + 1) % total
                }
            }
        }
    }

    private func stopPlayback() {
        isPlaying = false
        playTask?.cancel()
        playTask = nil
    }
}
