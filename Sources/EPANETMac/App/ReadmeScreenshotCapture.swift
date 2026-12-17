import SwiftUI
import AppKit
import EPANETCore

@MainActor
enum ReadmeScreenshotCapture {
    static func run(outputDir: String) async {
        let fm = FileManager.default
        let outURL = URL(fileURLWithPath: outputDir, isDirectory: true)
        try? fm.createDirectory(at: outURL, withIntermediateDirectories: true)

        let repoRoot = URL(fileURLWithPath: outputDir)
            .deletingLastPathComponent()
            .deletingLastPathComponent()
        let samplesDir = repoRoot.appendingPathComponent("Resources/Samples")
        let epanetSample = samplesDir.appendingPathComponent("uyuflow_EPANET_Showcase.inp")
        let swmmSample = samplesDir.appendingPathComponent("uyuflow_SWMM_Showcase.inp")

        let state = AppState()

        // 1. EPANET 2.3 Showcase — full workspace, charts, table, elevation diff, DXF export
        if fm.fileExists(atPath: epanetSample.path) {
            state.openFile(url: epanetSample, autoRun: true)
            try? await Task.sleep(nanoseconds: 450_000_000)
            if let firstJ = state.model.junctions.first {
                state.selectedElement = ElementSelection(kind: .junction, id: firstJ.id)
            }
            state.requestFullExtent()
            try? await Task.sleep(nanoseconds: 350_000_000)

            await snapshot(
                MainWorkspaceView(state: state),
                size: CGSize(width: 1280, height: 800),
                to: outURL.appendingPathComponent("epanet_workspace.png")
            )

            await snapshot(
                GraphDialogSheet(state: state),
                size: CGSize(width: 860, height: 600),
                to: outURL.appendingPathComponent("charts_profile.png")
            )

            await snapshot(
                TableDialogSheet(state: state),
                size: CGSize(width: 960, height: 600),
                to: outURL.appendingPathComponent("table_results.png")
            )

            await snapshot(
                DXFExportSheet(state: state),
                size: CGSize(width: 780, height: 640),
                to: outURL.appendingPathComponent("dxf_export.png")
            )

            // Offline deterministic elevation diff preview showing protected reservoir/tank/pump nodes + unknown legacy rows
            let mockService = ElevationService(
                transport: { _, coords, _ in
                    coords.enumerated().map { idx, _ in
                        902.0 + Double((idx * 7) % 19) * 0.65
                    }
                },
                maxRetries: 1,
                retryBaseDelayNanoseconds: 0
            )
            let preview = await mockService.previewEPANET(
                model: state.model,
                crs: state.projectCRS,
                sourceID: .openMeteoCopernicusGLO90
            )
            await snapshot(
                ElevationFetchSheet(state: state, initialPreview: preview),
                size: CGSize(width: 900, height: 640),
                to: outURL.appendingPathComponent("elevation_diff.png")
            )
        }

        // 2. SWMM 5.2.4 Showcase — full workspace, Network Review, Lift Station sheet
        if fm.fileExists(atPath: swmmSample.path) {
            state.openFile(url: swmmSample, autoRun: true)
            try? await Task.sleep(nanoseconds: 450_000_000)
            if let firstJ = state.swmmModel.junctions.first {
                state.swmmSelection = SWMMSelection(kind: .junction, id: firstJ.id)
            }
            state.requestFullExtent()
            try? await Task.sleep(nanoseconds: 350_000_000)

            await snapshot(
                MainWorkspaceView(state: state),
                size: CGSize(width: 1280, height: 800),
                to: outURL.appendingPathComponent("swmm_workspace.png")
            )

            await snapshot(
                NetworkReviewSheet(state: state),
                size: CGSize(width: 820, height: 600),
                to: outURL.appendingPathComponent("network_review.png")
            )

            state.designStandard = .awwa
            let lowJ = state.swmmModel.junctions.min(by: { $0.invertElev < $1.invertElev })?.id
            await snapshot(
                LiftStationSheet(state: state, initialTargetID: lowJ, initialTargetKind: "basin"),
                size: CGSize(width: 860, height: 680),
                to: outURL.appendingPathComponent("lift_station.png")
            )
        }

        print("CAPTURED_README_SCREENSHOTS: \(outURL.path)")
        fflush(stdout)
        exit(0)
    }

    private static func snapshot<V: View>(_ view: V, size: CGSize, to url: URL) async {
        let wrapped = view
            .frame(width: size.width, height: size.height)
            .background(Color(nsColor: .windowBackgroundColor))
            .preferredColorScheme(.dark)

        let hosting = NSHostingView(rootView: wrapped)
        hosting.frame = NSRect(origin: .zero, size: size)
        hosting.appearance = NSAppearance(named: .darkAqua)

        let window = NSWindow(
            contentRect: NSRect(origin: NSPoint(x: -10000, y: -10000), size: size),
            styleMask: [.titled, .closable, .resizable],
            backing: .buffered,
            defer: false
        )
        window.isReleasedWhenClosed = false
        window.appearance = NSAppearance(named: .darkAqua)
        window.contentView = hosting
        window.orderBack(nil)
        hosting.layoutSubtreeIfNeeded()

        // Allow SwiftUI .task / layout / Canvas / Swift Charts to settle
        try? await Task.sleep(nanoseconds: 450_000_000)
        hosting.layoutSubtreeIfNeeded()
        hosting.displayIfNeeded()

        guard let rep = hosting.bitmapImageRepForCachingDisplay(in: hosting.bounds) else {
            window.orderOut(nil)
            return
        }
        hosting.cacheDisplay(in: hosting.bounds, to: rep)
        if let png = rep.representation(using: .png, properties: [:]) {
            try? png.write(to: url)
            print("  Saved \(url.lastPathComponent) (\(png.count) bytes)")
        }
        window.orderOut(nil)
    }
}
