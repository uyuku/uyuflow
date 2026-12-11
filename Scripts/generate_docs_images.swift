#!/usr/bin/env swift
import Foundation
import AppKit
import CoreGraphics

// Generates annotated documentation images with callout badges & arrows in docs/images/
// Run: swift Scripts/generate_docs_images.swift

let fm = FileManager.default
let rootDir = URL(fileURLWithPath: fm.currentDirectoryPath)
let outDir = rootDir.appendingPathComponent("docs/images")
try? fm.createDirectory(at: outDir, withIntermediateDirectories: true)

// MARK: - CoreGraphics Drawing Helpers (Top-Left Origin for Clean Layout)

func makeCanvas(width: Int, height: Int, draw: (CGContext, CGFloat, CGFloat) -> Void) -> NSImage {
    let w = CGFloat(width)
    let h = CGFloat(height)
    let colorSpace = CGColorSpaceCreateDeviceRGB()
    let ctx = CGContext(
        data: nil,
        width: width,
        height: height,
        bitsPerComponent: 8,
        bytesPerRow: width * 4,
        space: colorSpace,
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
    )!

    ctx.setAllowsAntialiasing(true)
    ctx.setShouldAntialias(true)
    ctx.interpolationQuality = .high

    // Flip to top-left origin so coordinates match screen/UI layout
    ctx.translateBy(x: 0, y: h)
    ctx.scaleBy(x: 1, y: -1)

    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(cgContext: ctx, flipped: true)
    draw(ctx, w, h)
    NSGraphicsContext.restoreGraphicsState()

    let cgImg = ctx.makeImage()!
    return NSImage(cgImage: cgImg, size: NSSize(width: w, height: h))
}

func savePNG(_ image: NSImage, to url: URL) {
    guard let tiff = image.tiffRepresentation,
          let rep = NSBitmapImageRep(data: tiff),
          let png = rep.representation(using: .png, properties: [:]) else {
        fatalError("Failed to encode PNG for \(url.path)")
    }
    try! png.write(to: url)
    print("Wrote \(url.path) (\(png.count / 1024) KB)")
}

func rgba(_ r: CGFloat, _ g: CGFloat, _ b: CGFloat, _ a: CGFloat = 1.0) -> NSColor {
    NSColor(red: r/255.0, green: g/255.0, blue: b/255.0, alpha: a)
}

func fillRoundedRect(_ ctx: CGContext, _ rect: CGRect, radius: CGFloat, fill: NSColor, stroke: NSColor? = nil, lineWidth: CGFloat = 1.5, dash: [CGFloat] = []) {
    let path = CGPath(roundedRect: rect, cornerWidth: radius, cornerHeight: radius, transform: nil)
    ctx.saveGState()
    ctx.addPath(path)
    ctx.setFillColor(fill.cgColor)
    ctx.fillPath()
    if let stroke {
        ctx.addPath(path)
        ctx.setStrokeColor(stroke.cgColor)
        ctx.setLineWidth(lineWidth)
        if !dash.isEmpty { ctx.setLineDash(phase: 0, lengths: dash) }
        ctx.strokePath()
    }
    ctx.restoreGState()
}

func drawText(_ text: String, at pt: CGPoint, font: NSFont, color: NSColor, maxWidth: CGFloat? = nil, alignment: NSTextAlignment = .left) {
    let style = NSMutableParagraphStyle()
    style.alignment = alignment
    style.lineSpacing = 2.5
    let attrs: [NSAttributedString.Key: Any] = [
        .font: font,
        .foregroundColor: color,
        .paragraphStyle: style
    ]
    let str = NSAttributedString(string: text, attributes: attrs)
    if let mw = maxWidth {
        str.draw(with: CGRect(x: pt.x, y: pt.y, width: mw, height: 400), options: [.usesLineFragmentOrigin, .usesFontLeading])
    } else {
        str.draw(at: pt)
    }
}

func drawBadge(_ ctx: CGContext, number: String, center: CGPoint, radius: CGFloat = 15, color: NSColor) {
    ctx.saveGState()
    ctx.setShadow(offset: CGSize(width: 0, height: 2), blur: 6, color: NSColor.black.withAlphaComponent(0.45).cgColor)
    let r = CGRect(x: center.x - radius, y: center.y - radius, width: radius * 2, height: radius * 2)
    ctx.setFillColor(color.cgColor)
    ctx.fillEllipse(in: r)
    ctx.setStrokeColor(NSColor.white.cgColor)
    ctx.setLineWidth(2.2)
    ctx.strokeEllipse(in: r)
    ctx.restoreGState()

    let font = NSFont.systemFont(ofSize: radius * 0.98, weight: .bold)
    let attrs: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: NSColor.white]
    let sz = (number as NSString).size(withAttributes: attrs)
    (number as NSString).draw(at: CGPoint(x: center.x - sz.width/2, y: center.y - sz.height/2 - 0.5), withAttributes: attrs)
}

func drawArrow(_ ctx: CGContext, from start: CGPoint, to end: CGPoint, control: CGPoint? = nil, color: NSColor, lineWidth: CGFloat = 2.6, headLength: CGFloat = 11) {
    ctx.saveGState()
    ctx.setStrokeColor(color.cgColor)
    ctx.setFillColor(color.cgColor)
    ctx.setLineWidth(lineWidth)
    ctx.setLineCap(.round)
    ctx.setShadow(offset: CGSize(width: 0, height: 1), blur: 4, color: NSColor.black.withAlphaComponent(0.5).cgColor)

    let path = CGMutablePath()
    path.move(to: start)
    let tangentFrom: CGPoint
    if let cp = control {
        path.addQuadCurve(to: end, control: cp)
        tangentFrom = cp
    } else {
        path.addLine(to: end)
        tangentFrom = start
    }
    ctx.addPath(path)
    ctx.strokePath()

    // Arrowhead
    let angle = atan2(end.y - tangentFrom.y, end.x - tangentFrom.x)
    let p1 = CGPoint(x: end.x - headLength * cos(angle - 0.45), y: end.y - headLength * sin(angle - 0.45))
    let p2 = CGPoint(x: end.x - headLength * cos(angle + 0.45), y: end.y - headLength * sin(angle + 0.45))
    let head = CGMutablePath()
    head.move(to: end)
    head.addLine(to: p1)
    head.addLine(to: p2)
    head.closeSubpath()
    ctx.addPath(head)
    ctx.fillPath()
    ctx.restoreGState()
}

func drawCalloutCard(_ ctx: CGContext, number: String, title: String, subtitle: String, rect: CGRect, accent: NSColor) {
    fillRoundedRect(ctx, rect, radius: 10, fill: rgba(24, 30, 42, 0.96), stroke: accent.withAlphaComponent(0.75), lineWidth: 1.6)
    drawBadge(ctx, number: number, center: CGPoint(x: rect.minX + 22, y: rect.minY + 23), radius: 13, color: accent)
    drawText(title, at: CGPoint(x: rect.minX + 42, y: rect.minY + 12), font: .systemFont(ofSize: 13.5, weight: .bold), color: .white, maxWidth: rect.width - 52)
    drawText(subtitle, at: CGPoint(x: rect.minX + 14, y: rect.minY + 42), font: .systemFont(ofSize: 11.5, weight: .regular), color: rgba(205, 215, 230), maxWidth: rect.width - 26)
}

func drawBackground(_ ctx: CGContext, w: CGFloat, h: CGFloat, title: String, subtitle: String) {
    let grad = CGGradient(colorsSpace: CGColorSpaceCreateDeviceRGB(),
                          colors: [rgba(13, 17, 25).cgColor, rgba(20, 26, 38).cgColor] as CFArray,
                          locations: [0, 1])!
    ctx.drawLinearGradient(grad, start: CGPoint(x: 0, y: 0), end: CGPoint(x: w, y: h), options: [])

    // Subtle header accent bar
    fillRoundedRect(ctx, CGRect(x: 36, y: 24, width: 6, height: 48), radius: 3, fill: rgba(10, 132, 255))
    drawText(title, at: CGPoint(x: 54, y: 22), font: .systemFont(ofSize: 24, weight: .bold), color: .white)
    drawText(subtitle, at: CGPoint(x: 54, y: 52), font: .systemFont(ofSize: 13.5, weight: .medium), color: rgba(155, 172, 198))
}

// MARK: - 1. Annotated Workspace Screenshot (01_workspace_annotated.png)

func generateWorkspaceAnnotated() {
    let shotURL = rootDir.appendingPathComponent("Resources/screenshot.jpg")
    guard let shot = NSImage(contentsOf: shotURL), let shotCG = shot.cgImage(forProposedRect: nil, context: nil, hints: nil) else {
        fatalError("Could not load Resources/screenshot.jpg")
    }

    let img = makeCanvas(width: 1680, height: 1080) { ctx, w, h in
        drawBackground(ctx, w: w, h: h,
                       title: "uyuflow Main Workspace — Visual Reference",
                       subtitle: "Native macOS EPANET 2.3 & SWMM 5.2.4 Hydraulic Modeling Interface")

        // Place real screenshot in center stage
        let stage = CGRect(x: 320, y: 155, width: 1040, height: 634)
        ctx.saveGState()
        ctx.setShadow(offset: CGSize(width: 0, height: 10), blur: 24, color: NSColor.black.withAlphaComponent(0.6).cgColor)
        fillRoundedRect(ctx, stage.insetBy(dx: -2, dy: -2), radius: 12, fill: rgba(30, 36, 48), stroke: rgba(90, 110, 140, 0.5), lineWidth: 1.5)
        ctx.restoreGState()

        // Draw screenshot (unflip locally for CGImage)
        ctx.saveGState()
        let clipPath = CGPath(roundedRect: stage, cornerWidth: 10, cornerHeight: 10, transform: nil)
        ctx.addPath(clipPath)
        ctx.clip()
        ctx.translateBy(x: stage.minX, y: stage.maxY)
        ctx.scaleBy(x: 1, y: -1)
        ctx.draw(shotCG, in: CGRect(x: 0, y: 0, width: stage.width, height: stage.height))
        ctx.restoreGState()

        // Helper to map normalized (0..1) coordinates inside screenshot to canvas coordinates
        func sRect(_ nx: CGFloat, _ ny: CGFloat, _ nw: CGFloat, _ nh: CGFloat) -> CGRect {
            CGRect(x: stage.minX + nx * stage.width, y: stage.minY + ny * stage.height, width: nw * stage.width, height: nh * stage.height)
        }

        let cBlue = rgba(10, 132, 255)
        let cCyan = rgba(46, 196, 182)
        let cOrange = rgba(255, 159, 10)
        let cPurple = rgba(175, 82, 222)
        let cGreen = rgba(48, 209, 88)
        let cRed = rgba(255, 69, 58)
        let cIndigo = rgba(94, 92, 230)
        let cYellow = rgba(255, 214, 10)

        // Highlight boxes on the actual screenshot
        let rToolbar1 = sRect(0.005, 0.042, 0.56, 0.042)
        let rToolbar2 = sRect(0.005, 0.086, 0.48, 0.042)
        let rLegends  = sRect(0.008, 0.138, 0.125, 0.275)
        let rCanvas   = sRect(0.18, 0.34, 0.50, 0.42)
        let rClock    = sRect(0.655, 0.132, 0.075, 0.055)
        let rBrowser  = sRect(0.735, 0.128, 0.260, 0.365)
        let rProps    = sRect(0.735, 0.505, 0.260, 0.440)
        let rStatus   = sRect(0.005, 0.955, 0.990, 0.042)

        for (rect, col) in [
            (rToolbar1, cBlue), (rToolbar2, cCyan), (rLegends, cOrange), (rCanvas, cPurple),
            (rClock, cYellow), (rBrowser, cGreen), (rProps, cIndigo), (rStatus, cRed)
        ] {
            fillRoundedRect(ctx, rect, radius: 5, fill: col.withAlphaComponent(0.09), stroke: col, lineWidth: 2.0, dash: [6, 4])
        }

        // Left Column Callouts (1, 2, 3, 4)
        let card1 = CGRect(x: 28, y: 120, width: 262, height: 105)
        drawCalloutCard(ctx, number: "1", title: "Standard Toolbar",
                        subtitle: "New/Open/Save, Review (⇧⌘K), Run (⌘R), Trace, Graphs, Tables, CAD/GIS, Auto-Map, Resilience & Fire-Flow.",
                        rect: card1, accent: cBlue)
        drawArrow(ctx, from: CGPoint(x: card1.maxX, y: card1.midY), to: CGPoint(x: rToolbar1.minX + 18, y: rToolbar1.midY),
                  control: CGPoint(x: 310, y: card1.midY), color: cBlue)

        let card2 = CGRect(x: 28, y: 245, width: 262, height: 108)
        drawCalloutCard(ctx, number: "2", title: "Map & Underlay Bar",
                        subtitle: "Select, Vertex, Region, Pan, Zoom, Add Junction/Reservoir/Tank/Pipe/Pump/Valve, Apple Maps & Get Altitudes.",
                        rect: card2, accent: cCyan)
        drawArrow(ctx, from: CGPoint(x: card2.maxX, y: card2.minY + 26), to: CGPoint(x: rToolbar2.minX + 12, y: rToolbar2.midY),
                  control: CGPoint(x: 306, y: rToolbar2.midY + 18), color: cCyan)

        let card3 = CGRect(x: 28, y: 375, width: 262, height: 100)
        drawCalloutCard(ctx, number: "3", title: "Dynamic Legends",
                        subtitle: "Auto-scaled 5-band color ramps for Node Pressure / Head and Link Velocity / Flow / Unit Headloss.",
                        rect: card3, accent: cOrange)
        drawArrow(ctx, from: CGPoint(x: card3.maxX, y: card3.midY), to: CGPoint(x: rLegends.minX, y: rLegends.midY), color: cOrange)

        let card4 = CGRect(x: 28, y: 500, width: 262, height: 112)
        drawCalloutCard(ctx, number: "4", title: "Hydraulic Canvas",
                        subtitle: "60 FPS Schematic CAD or 120 FPS native Apple Maps (Standard / Hybrid / Satellite) with live flow arrows & selection.",
                        rect: card4, accent: cPurple)
        drawArrow(ctx, from: CGPoint(x: card4.maxX, y: card4.midY), to: CGPoint(x: rCanvas.minX + 12, y: rCanvas.midY),
                  control: CGPoint(x: 380, y: card4.midY + 10), color: cPurple)

        // Right Column Callouts (5, 6, 7)
        let card5 = CGRect(x: 1390, y: 120, width: 262, height: 92)
        drawCalloutCard(ctx, number: "5", title: "Simulation Clock",
                        subtitle: "Shows active hydraulic reporting day and hour; updates live during timeline scrubbing or animation.",
                        rect: card5, accent: cYellow)
        drawArrow(ctx, from: CGPoint(x: card5.minX, y: card5.midY), to: CGPoint(x: rClock.maxX + 4, y: rClock.midY),
                  control: CGPoint(x: 1250, y: 150), color: cYellow)

        let card6 = CGRect(x: 1390, y: 245, width: 262, height: 115)
        drawCalloutCard(ctx, number: "6", title: "Data & Map Browser",
                        subtitle: "Filter & jump to any Junction, Reservoir, Tank, Pipe, Pump, or Valve. Switch to Map tab for color parameters & playback.",
                        rect: card6, accent: cGreen)
        drawArrow(ctx, from: CGPoint(x: card6.minX, y: card6.midY), to: CGPoint(x: rBrowser.maxX, y: rBrowser.midY), color: cGreen)

        let card7 = CGRect(x: 1390, y: 495, width: 262, height: 122)
        drawCalloutCard(ctx, number: "7", title: "Live Property Editor",
                        subtitle: "Edit elevation, base demand, diameter, roughness (material presets) & view yellow computed hydraulic results instantly.",
                        rect: card7, accent: cIndigo)
        drawArrow(ctx, from: CGPoint(x: card7.minX, y: card7.midY), to: CGPoint(x: rProps.maxX, y: rProps.midY), color: cIndigo)

        // Bottom Callout (8)
        let card8 = CGRect(x: 420, y: 838, width: 840, height: 86)
        drawCalloutCard(ctx, number: "8", title: "Interactive Status Bar",
                        subtitle: "Click Auto-Length to toggle coordinate lengths • Engine badge (EPANET 2.3 / SWMM 5.2) • Flow Units & DDA/PDA • Click Run Status / Warnings badge to jump straight to the Status Report • Live cursor X,Y coordinates.",
                        rect: card8, accent: cRed)
        drawArrow(ctx, from: CGPoint(x: card8.midX, y: card8.minY), to: CGPoint(x: rStatus.midX, y: rStatus.maxY + 2), color: cRed)

        // Footer tip
        drawText("Tip: Press Esc at any time to cancel link drawing and return to Select Object mode  •  Press ⌘0 for Full Extent",
                 at: CGPoint(x: 320, y: 958), font: .systemFont(ofSize: 12.5, weight: .medium), color: rgba(145, 165, 190))
    }

    savePNG(img, to: outDir.appendingPathComponent("01_workspace_annotated.png"))
}

// MARK: - 2. Auto-Map Workflow Diagram (02_automap_workflow.png)

func generateAutoMapWorkflow() {
    let img = makeCanvas(width: 1680, height: 680) { ctx, w, h in
        drawBackground(ctx, w: w, h: h,
                       title: "Auto-Build Network from Apple Maps (⇧⌘M)",
                       subtitle: "Extract OpenStreetMap roads & classified buildings + Copernicus 90m DEM elevations into a ready-to-simulate network")

        let steps: [(num: String, title: String, accent: NSColor, bullets: [String], badgeText: String)] = [
            ("1", "Draw Area on Map", rgba(10, 132, 255),
             ["Jump to any city or street address", "Choose Rectangle, Circle, or Custom Polygon", "Switch Standard / Hybrid / Satellite underlays", "Zero-lag live area preview (km²)"],
             "Apple MapKit"),
            ("2", "Detect OSM Features", rgba(46, 196, 182),
             ["Extracts street centerlines & intersections", "Classifies buildings by real-world use:", "  • Hospital (2.5×) • Hotel (1.8×)", "  • School (1.4×) • Commercial (1.15×)", "  • Residential (1.0×)"],
             "Overpass OSM"),
            ("3", "Build & Fetch DEM", rgba(255, 159, 10),
             ["Snaps intersections & splits crossings", "Aggregates building floor-area demands", "Fetches Copernicus 90m DEM altitudes", "Auto-places elevated Reservoir (EPANET)", "  or lowest-elevation Outfall (SWMM)"],
             "Copernicus DEM"),
            ("4", "Simulate & Inspect", rgba(48, 209, 88),
             ["Opens directly on native Apple Maps", "120 FPS MapPolyline & Annotation render", "Runs EPANET 2.3 or SWMM 5.2 automatically", "Ready for Fire-Flow, Resilience & DXF"],
             "EPANET / SWMM")
        ]

        let cardW: CGFloat = 355
        let cardH: CGFloat = 450
        let gap: CGFloat = 58
        let startX: CGFloat = 42
        let topY: CGFloat = 135

        for (i, st) in steps.enumerated() {
            let x = startX + CGFloat(i) * (cardW + gap)
            let rect = CGRect(x: x, y: topY, width: cardW, height: cardH)
            fillRoundedRect(ctx, rect, radius: 14, fill: rgba(24, 30, 42, 0.96), stroke: st.accent.withAlphaComponent(0.7), lineWidth: 1.8)

            // Top color strip
            fillRoundedRect(ctx, CGRect(x: x + 1, y: topY + 1, width: cardW - 2, height: 8), radius: 4, fill: st.accent)

            drawBadge(ctx, number: st.num, center: CGPoint(x: x + 34, y: topY + 46), radius: 18, color: st.accent)
            drawText(st.title, at: CGPoint(x: x + 62, y: topY + 34), font: .systemFont(ofSize: 17, weight: .bold), color: .white, maxWidth: cardW - 76)

            // Pill badge
            let pillRect = CGRect(x: x + 22, y: topY + 82, width: 155, height: 24)
            fillRoundedRect(ctx, pillRect, radius: 12, fill: st.accent.withAlphaComponent(0.16), stroke: st.accent.withAlphaComponent(0.55), lineWidth: 1)
            drawText(st.badgeText, at: CGPoint(x: pillRect.minX + 12, y: pillRect.minY + 4), font: .systemFont(ofSize: 11.5, weight: .semibold), color: st.accent)

            // Bullet items
            var curY = topY + 128
            for b in st.bullets {
                let isSub = b.hasPrefix("  ")
                if !isSub {
                    ctx.setFillColor(st.accent.cgColor)
                    ctx.fillEllipse(in: CGRect(x: x + 22, y: curY + 6, width: 6, height: 6))
                }
                drawText(b.trimmingCharacters(in: .whitespaces),
                         at: CGPoint(x: x + (isSub ? 42 : 36), y: curY),
                         font: .systemFont(ofSize: isSub ? 12.5 : 13.5, weight: isSub ? .medium : .regular),
                         color: isSub ? rgba(170, 225, 255) : rgba(220, 228, 240),
                         maxWidth: cardW - 52)
                curY += isSub ? 28 : 42
            }

            // Connecting arrow to next step
            if i < steps.count - 1 {
                let aStart = CGPoint(x: rect.maxX + 6, y: rect.midY)
                let aEnd = CGPoint(x: rect.maxX + gap - 6, y: rect.midY)
                drawArrow(ctx, from: aStart, to: aEnd, color: st.accent, lineWidth: 3.2, headLength: 13)
            }
        }

        // Bottom note bar
        let noteRect = CGRect(x: 42, y: 608, width: w - 84, height: 42)
        fillRoundedRect(ctx, noteRect, radius: 8, fill: rgba(30, 38, 54, 0.9), stroke: rgba(100, 120, 150, 0.35), lineWidth: 1)
        drawText("Pro Tip: Extracted OSM roads & classified buildings are automatically saved in memory so you can export a full municipal AutoCAD DXF (⇧⌘D) and run Hospital/School/Hotel Fire-Flow Checks immediately after building.",
                 at: CGPoint(x: 62, y: 621), font: .systemFont(ofSize: 12.5, weight: .medium), color: rgba(195, 210, 232))
    }

    savePNG(img, to: outDir.appendingPathComponent("02_automap_workflow.png"))
}

// MARK: - 3. Municipal QA & Engineering Compliance Pipeline (03_engineering_qa_pipeline.png)

func generateQAPipeline() {
    let img = makeCanvas(width: 1680, height: 660) { ctx, w, h in
        drawBackground(ctx, w: w, h: h,
                       title: "Real-World Municipal QA & Hydraulic Analysis Pipeline",
                       subtitle: "Recommended engineering verification sequence before issuing drawings or .inp models")

        let nodes: [(num: String, title: String, shortcut: String, accent: NSColor, items: [String])] = [
            ("1", "Network Review", "⇧⌘K", rgba(94, 92, 230),
             ["Orphan nodes & dead ends", "Unsupplied / no-outfall zones", "Crossing pipes & self-loops", "SWMM slope < 0.30% warning", "SWMM cover < 1.2 m check"]),
            ("2", "Run Simulation", "⌘R", rgba(10, 132, 255),
             ["EPANET 2.3 (DDA / PDA)", "SWMM 5.2.4 Dynamic Wave", "Clickable warning pill", "Searchable Status Report", "Energy & Pump efficiency"]),
            ("3", "Fire-Flow Check", "Toolbar", rgba(255, 69, 58),
             ["Auto-detects Hospitals, Schools", "  & Hotels from OSM data", "Adds fire demand (L/s or GPM)", "Verifies residual ≥ 14 m / 20 psi", "Checks max pipe velocity + CSV"]),
            ("4", "Resilience & N-1", "Toolbar", rgba(46, 196, 182),
             ["Multi-core pipe-break sweep", "Todini Resilience Index", "Water Service Availability", "Ranks most critical mains", "Exports WNTR .py script"]),
            ("5", "Trace & Profiles", "Toolbar", rgba(255, 159, 10),
             ["Upstream / Downstream trace", "Connected pressure zone", "Dijkstra shortest-path HGL", "Time Series & Frequency plots", "Export CSV, PNG & PDF"])
        ]

        let cardW: CGFloat = 290
        let cardH: CGFloat = 415
        let gap: CGFloat = 36
        let startX: CGFloat = 42
        let topY: CGFloat = 135

        for (i, n) in nodes.enumerated() {
            let x = startX + CGFloat(i) * (cardW + gap)
            let rect = CGRect(x: x, y: topY, width: cardW, height: cardH)
            fillRoundedRect(ctx, rect, radius: 13, fill: rgba(24, 30, 42, 0.96), stroke: n.accent.withAlphaComponent(0.72), lineWidth: 1.8)
            drawBadge(ctx, number: n.num, center: CGPoint(x: x + 30, y: topY + 34), radius: 16, color: n.accent)
            drawText(n.title, at: CGPoint(x: x + 54, y: topY + 23), font: .systemFont(ofSize: 15.5, weight: .bold), color: .white, maxWidth: cardW - 64)

            let scRect = CGRect(x: x + 20, y: topY + 64, width: 90, height: 22)
            fillRoundedRect(ctx, scRect, radius: 6, fill: n.accent.withAlphaComponent(0.18), stroke: n.accent.withAlphaComponent(0.5), lineWidth: 1)
            drawText(n.shortcut, at: CGPoint(x: scRect.minX + 10, y: scRect.minY + 3), font: .monospacedSystemFont(ofSize: 11, weight: .semibold), color: n.accent)

            var curY = topY + 108
            for item in n.items {
                let isCont = item.hasPrefix("  ")
                if !isCont {
                    ctx.setFillColor(n.accent.cgColor)
                    ctx.fillEllipse(in: CGRect(x: x + 20, y: curY + 6, width: 5.5, height: 5.5))
                }
                drawText(item.trimmingCharacters(in: .whitespaces),
                         at: CGPoint(x: x + (isCont ? 34 : 33), y: curY),
                         font: .systemFont(ofSize: 12.5, weight: .regular),
                         color: rgba(215, 224, 238),
                         maxWidth: cardW - 44)
                curY += isCont ? 26 : 38
            }

            if i < nodes.count - 1 {
                drawArrow(ctx,
                          from: CGPoint(x: rect.maxX + 4, y: rect.midY),
                          to: CGPoint(x: rect.maxX + gap - 4, y: rect.midY),
                          color: n.accent, lineWidth: 3.0, headLength: 11)
            }
        }

        // Bottom output bar
        let outRect = CGRect(x: 42, y: 582, width: w - 84, height: 48)
        fillRoundedRect(ctx, outRect, radius: 10, fill: rgba(22, 42, 36, 0.9), stroke: rgba(48, 209, 88, 0.65), lineWidth: 1.4)
        drawText("Deliverables Ready:  AutoCAD DXF R2000 (.dxf)  •  Bill of Quantities (.csv)  •  Google Earth (.kmz)  •  GeoJSON  •  Standard .inp  •  PDF/PNG Charts",
                 at: CGPoint(x: 68, y: 598), font: .systemFont(ofSize: 13.5, weight: .semibold), color: rgba(145, 240, 175))
    }

    savePNG(img, to: outDir.appendingPathComponent("03_engineering_qa_pipeline.png"))
}

// MARK: - 4. Annotated AutoCAD DXF Layer & Drawing Anatomy (04_dxf_cad_layers.png)

func generateDXFLayerAnatomy() {
    let img = makeCanvas(width: 1680, height: 920) { ctx, w, h in
        drawBackground(ctx, w: w, h: h,
                       title: "AutoCAD DXF R2000 (AC1015) Drawing & Layer Anatomy (⇧⌘D)",
                       subtitle: "21 municipal CAD layers, 1:1 true-scale UTM meters, perpendicular service laterals, N-1 isolation valves & live BOQ")

        // Left CAD Viewport Frame
        let cadBox = CGRect(x: 42, y: 112, width: 1020, height: 765)
        fillRoundedRect(ctx, cadBox, radius: 10, fill: rgba(19, 23, 33), stroke: rgba(80, 95, 120, 0.6), lineWidth: 1.5)

        // UTM Grid Dashed Border (UYU_GRID_COORDS)
        let gridRect = CGRect(x: 110, y: 165, width: 610, height: 645)
        fillRoundedRect(ctx, gridRect, radius: 0, fill: .clear, stroke: rgba(130, 140, 160, 0.65), lineWidth: 1.2, dash: [10, 5, 2, 5])

        // UTM Ticks & Labels
        for (i, nVal) in ["N 4416250", "N 4416000", "N 4415750"].enumerated() {
            let y = gridRect.minY + 95 + CGFloat(i) * 210
            drawText(nVal, at: CGPoint(x: 48, y: y - 7), font: .monospacedSystemFont(ofSize: 10, weight: .medium), color: rgba(145, 155, 175))
            ctx.setStrokeColor(rgba(130, 140, 160, 0.7).cgColor)
            ctx.setLineWidth(1)
            ctx.move(to: CGPoint(x: gridRect.minX - 8, y: y))
            ctx.addLine(to: CGPoint(x: gridRect.minX, y: y))
            ctx.strokePath()
        }
        for (i, eVal) in ["E 486750", "E 487000", "E 487250"].enumerated() {
            let x = gridRect.minX + 95 + CGFloat(i) * 200
            drawText(eVal, at: CGPoint(x: x - 26, y: gridRect.maxY + 12), font: .monospacedSystemFont(ofSize: 10, weight: .medium), color: rgba(145, 155, 175))
            ctx.setStrokeColor(rgba(130, 140, 160, 0.7).cgColor)
            ctx.move(to: CGPoint(x: x, y: gridRect.maxY))
            ctx.addLine(to: CGPoint(x: x, y: gridRect.maxY + 8))
            ctx.strokePath()
        }

        // Draw Simulated Municipal Network Inside CAD Frame
        let p1 = CGPoint(x: 215, y: 275)
        let p2 = CGPoint(x: 430, y: 275)
        let p3 = CGPoint(x: 615, y: 275)
        let p4 = CGPoint(x: 215, y: 485)
        let p5 = CGPoint(x: 430, y: 485)
        let p6 = CGPoint(x: 615, y: 485)
        let p7 = CGPoint(x: 215, y: 690)
        let p8 = CGPoint(x: 430, y: 690)

        // Roads (UYU_ROADS)
        ctx.saveGState()
        ctx.setStrokeColor(rgba(110, 120, 138, 0.45).cgColor)
        ctx.setLineWidth(14)
        for (a, b) in [(p1, p3), (p4, p6), (p7, p8), (p1, p7), (p2, p8), (p3, p6)] {
            ctx.move(to: a); ctx.addLine(to: b)
        }
        ctx.strokePath()
        ctx.restoreGState()

        // Classified Buildings
        let hospRect = CGRect(x: 255, y: 315, width: 120, height: 70)
        fillRoundedRect(ctx, hospRect, radius: 2, fill: rgba(255, 69, 58, 0.14), stroke: rgba(255, 69, 58), lineWidth: 1.8)
        drawText("[HOSP] City Medical", at: CGPoint(x: hospRect.minX + 8, y: hospRect.midY - 7), font: .monospacedSystemFont(ofSize: 10, weight: .bold), color: rgba(255, 110, 100))

        let schRect = CGRect(x: 475, y: 315, width: 105, height: 65)
        fillRoundedRect(ctx, schRect, radius: 2, fill: rgba(255, 214, 10, 0.12), stroke: rgba(255, 214, 10), lineWidth: 1.8)
        drawText("[SCHOOL]", at: CGPoint(x: schRect.minX + 20, y: schRect.midY - 7), font: .monospacedSystemFont(ofSize: 10, weight: .bold), color: rgba(255, 224, 80))

        let hotRect = CGRect(x: 475, y: 530, width: 105, height: 65)
        fillRoundedRect(ctx, hotRect, radius: 2, fill: rgba(210, 70, 240, 0.14), stroke: rgba(220, 90, 250), lineWidth: 1.8)
        drawText("[HOTEL]", at: CGPoint(x: hotRect.minX + 26, y: hotRect.midY - 7), font: .monospacedSystemFont(ofSize: 10, weight: .bold), color: rgba(235, 130, 255))

        for r in [CGRect(x: 255, y: 535, width: 55, height: 42), CGRect(x: 330, y: 535, width: 55, height: 42), CGRect(x: 255, y: 605, width: 55, height: 42)] {
            fillRoundedRect(ctx, r, radius: 1, fill: rgba(160, 170, 185, 0.08), stroke: rgba(155, 165, 180, 0.8), lineWidth: 1.2)
        }

        // Perpendicular Service Laterals (UYU_PIPES_LATERALS) + Meter Boxes (UYU_METERS)
        ctx.saveGState()
        ctx.setStrokeColor(rgba(50, 220, 240).cgColor)
        ctx.setLineWidth(1.4)
        ctx.setLineDash(phase: 0, lengths: [5, 3])
        let laterals: [(CGPoint, CGPoint)] = [
            (CGPoint(x: hospRect.midX, y: hospRect.minY), CGPoint(x: hospRect.midX, y: p1.y)),
            (CGPoint(x: schRect.midX, y: schRect.minY), CGPoint(x: schRect.midX, y: p2.y)),
            (CGPoint(x: hotRect.midX, y: hotRect.minY), CGPoint(x: hotRect.midX, y: p5.y)),
            (CGPoint(x: 282, y: 535), CGPoint(x: 282, y: p4.y)),
            (CGPoint(x: 357, y: 535), CGPoint(x: 357, y: p4.y))
        ]
        for (a, b) in laterals {
            ctx.move(to: a); ctx.addLine(to: b)
        }
        ctx.strokePath()
        ctx.restoreGState()

        for (a, b) in laterals {
            let m = CGPoint(x: a.x + (b.x - a.x) * 0.32, y: a.y + (b.y - a.y) * 0.32)
            fillRoundedRect(ctx, CGRect(x: m.x - 4, y: m.y - 4, width: 8, height: 8), radius: 1, fill: rgba(255, 180, 20), stroke: .white, lineWidth: 0.7)
        }

        // Pressurized Water Mains (UYU_PIPES_MAINS)
        ctx.saveGState()
        ctx.setStrokeColor(rgba(55, 145, 255).cgColor)
        ctx.setLineWidth(3.0)
        for (a, b) in [(p1, p2), (p2, p3), (p4, p5), (p5, p6), (p7, p8), (p1, p4), (p4, p7), (p2, p5), (p5, p8), (p3, p6)] {
            ctx.move(to: a); ctx.addLine(to: b)
        }
        ctx.strokePath()
        ctx.restoreGState()

        // Pipe Labels (placed cleanly away from hydrants & junctions)
        drawText("P-12 DN200 L=215m 24.3LPS", at: CGPoint(x: 235, y: 244), font: .monospacedSystemFont(ofSize: 9.2, weight: .semibold), color: .white)
        drawText("P-18 DN150 L=185m 11.4LPS", at: CGPoint(x: 455, y: 462), font: .monospacedSystemFont(ofSize: 9.2, weight: .semibold), color: .white)

        // N-1 Isolation Gate Valves (UYU_ISOLATION_VALVES) around tee/cross p5
        for (pt, lbl, lx, ly) in [
            (CGPoint(x: p5.x - 26, y: p5.y), "GV-1", p5.x - 38, p5.y + 10),
            (CGPoint(x: p5.x + 26, y: p5.y), "GV-2", p5.x + 14, p5.y + 10),
            (CGPoint(x: p5.x, y: p5.y - 26), "GV-3", p5.x - 32, p5.y - 32)
        ] {
            fillRoundedRect(ctx, CGRect(x: pt.x - 5, y: pt.y - 5, width: 10, height: 10), radius: 1, fill: rgba(70, 175, 225), stroke: .white, lineWidth: 0.9)
            drawText(lbl, at: CGPoint(x: lx, y: ly), font: .monospacedSystemFont(ofSize: 8.5, weight: .bold), color: rgba(110, 210, 255))
        }

        // Fire Hydrants (UYU_HYDRANTS)
        for (pt, lbl, dy) in [
            (CGPoint(x: 315, y: p1.y), "FH-1", CGFloat(-22)),
            (CGPoint(x: 528, y: p2.y), "FH-2", CGFloat(-22)),
            (CGPoint(x: 528, y: p5.y), "FH-3", CGFloat(10))
        ] {
            ctx.saveGState()
            ctx.setStrokeColor(rgba(255, 69, 58).cgColor)
            ctx.setLineWidth(1.8)
            ctx.strokeEllipse(in: CGRect(x: pt.x - 6, y: pt.y - 6, width: 12, height: 12))
            ctx.move(to: CGPoint(x: pt.x - 9, y: pt.y)); ctx.addLine(to: CGPoint(x: pt.x + 9, y: pt.y))
            ctx.move(to: CGPoint(x: pt.x, y: pt.y - 9)); ctx.addLine(to: CGPoint(x: pt.x, y: pt.y + 9))
            ctx.strokePath()
            ctx.restoreGState()
            drawText(lbl, at: CGPoint(x: pt.x + 9, y: pt.y + dy), font: .monospacedSystemFont(ofSize: 9.2, weight: .bold), color: rgba(255, 95, 85))
        }

        // Junctions (UYU_JUNCTIONS) & Reservoir
        let jLabels: [(CGPoint, String, CGPoint)] = [
            (p2, "J-1 E:980 P:48.2m", CGPoint(x: p2.x + 8, y: p2.y - 16)),
            (p3, "J-2 E:978 P:50.1m", CGPoint(x: p3.x + 8, y: p3.y - 16)),
            (p4, "J-3 E:982 P:46.5m", CGPoint(x: p4.x + 8, y: p4.y - 16)),
            (p5, "J-4 E:981 P:47.4m", CGPoint(x: p5.x + 12, y: p5.y - 36)),
            (p6, "J-5 E:979 P:49.0m", CGPoint(x: p6.x + 8, y: p6.y - 16)),
            (p7, "J-6 E:985 P:43.8m", CGPoint(x: p7.x + 8, y: p7.y - 16)),
            (p8, "J-7 E:984 P:44.9m", CGPoint(x: p8.x + 8, y: p8.y - 16))
        ]
        for (pt, lbl, lpt) in jLabels {
            ctx.setFillColor(rgba(48, 209, 88).cgColor)
            ctx.fillEllipse(in: CGRect(x: pt.x - 5, y: pt.y - 5, width: 10, height: 10))
            drawText(lbl, at: lpt, font: .monospacedSystemFont(ofSize: 8.5, weight: .medium), color: rgba(225, 232, 245))
        }
        fillRoundedRect(ctx, CGRect(x: p1.x - 10, y: p1.y - 8, width: 20, height: 16), radius: 2, fill: rgba(10, 132, 255), stroke: .white, lineWidth: 1.5)
        drawText("R-SRC (H:1035)", at: CGPoint(x: p1.x - 15, y: p1.y - 26), font: .monospacedSystemFont(ofSize: 9.5, weight: .bold), color: rgba(120, 195, 255))

        // Right Side of CAD Viewport: North Arrow, Scale Bar, Title Block & BOQ
        let sbX: CGFloat = 755
        // North Arrow (circle + crisp pointed needle)
        let naC = CGPoint(x: sbX + 34, y: 205)
        ctx.saveGState()
        ctx.setStrokeColor(NSColor.white.cgColor); ctx.setLineWidth(1.4)
        ctx.strokeEllipse(in: CGRect(x: naC.x - 22, y: naC.y - 22, width: 44, height: 44))
        let naPath = CGMutablePath()
        naPath.move(to: CGPoint(x: naC.x, y: naC.y - 20))
        naPath.addLine(to: CGPoint(x: naC.x - 9, y: naC.y + 12))
        naPath.addLine(to: CGPoint(x: naC.x, y: naC.y + 4))
        naPath.addLine(to: CGPoint(x: naC.x + 9, y: naC.y + 12))
        naPath.closeSubpath()
        ctx.addPath(naPath)
        ctx.setFillColor(rgba(220, 232, 250).cgColor)
        ctx.fillPath()
        ctx.restoreGState()
        drawText("N", at: CGPoint(x: naC.x - 5, y: naC.y - 38), font: .systemFont(ofSize: 13, weight: .bold), color: .white)
        // Scale Bar
        let barX = sbX + 76
        let barY: CGFloat = 200
        fillRoundedRect(ctx, CGRect(x: barX, y: barY, width: 140, height: 12), radius: 0, fill: .clear, stroke: .white, lineWidth: 1.3)
        ctx.setStrokeColor(NSColor.white.cgColor); ctx.move(to: CGPoint(x: barX + 70, y: barY)); ctx.addLine(to: CGPoint(x: barX + 70, y: barY + 12)); ctx.strokePath()
        drawText("0", at: CGPoint(x: barX, y: barY - 16), font: .monospacedSystemFont(ofSize: 9.5, weight: .medium), color: .white)
        drawText("50m", at: CGPoint(x: barX + 60, y: barY - 16), font: .monospacedSystemFont(ofSize: 9.5, weight: .medium), color: .white)
        drawText("100m", at: CGPoint(x: barX + 122, y: barY - 16), font: .monospacedSystemFont(ofSize: 9.5, weight: .medium), color: .white)
        drawText("SCALE 1:1 (METERS)", at: CGPoint(x: barX, y: barY + 16), font: .monospacedSystemFont(ofSize: 9, weight: .medium), color: rgba(190, 200, 215))

        // Engineering Title Block
        let tbRect = CGRect(x: sbX, y: 268, width: 286, height: 195)
        fillRoundedRect(ctx, tbRect, radius: 0, fill: rgba(26, 32, 46), stroke: .white, lineWidth: 1.3)
        drawText("ENGINEERING TITLE BLOCK", at: CGPoint(x: sbX + 10, y: tbRect.minY + 8), font: .systemFont(ofSize: 12, weight: .bold), color: .white)
        for (idx, line) in [
            "PROJECT: Municipal_Water_Net",
            "DRAWING NO.: HYD-001",
            "ENGINE: EPANET 2.3 (Water)",
            "CRS: WGS 84 / UTM Zone 36N",
            "ENGINEER: uyuflow CAD Export",
            "DATE: 2026-12-11"
        ].enumerated() {
            let ly = tbRect.minY + 34 + CGFloat(idx) * 26
            ctx.setStrokeColor(rgba(160, 175, 195, 0.5).cgColor); ctx.setLineWidth(0.8)
            ctx.move(to: CGPoint(x: sbX, y: ly)); ctx.addLine(to: CGPoint(x: tbRect.maxX, y: ly)); ctx.strokePath()
            drawText(line, at: CGPoint(x: sbX + 10, y: ly + 6), font: .monospacedSystemFont(ofSize: 10.5, weight: .regular), color: rgba(220, 228, 240))
        }

        // BOQ Table
        let boqRect = CGRect(x: sbX, y: 495, width: 286, height: 225)
        fillRoundedRect(ctx, boqRect, radius: 0, fill: rgba(26, 32, 46), stroke: .white, lineWidth: 1.3)
        drawText("BILL OF QUANTITIES (BOQ)", at: CGPoint(x: sbX + 10, y: boqRect.minY + 8), font: .systemFont(ofSize: 12, weight: .bold), color: .white)
        for (idx, line) in [
            "DN150 Main: 4789.5 m",
            "DN200 Main: 259.5 m",
            "TOTAL MAINS: 6937.1 m",
            "Service Laterals (DN32): 281 ea",
            "Fire Hydrants (DN100): 44 ea",
            "Isolation Gate Valves: 57 ea",
            "Buildings: 284 (Hosp:1 Sch:3)"
        ].enumerated() {
            let ly = boqRect.minY + 34 + CGFloat(idx) * 26.5
            ctx.setStrokeColor(rgba(160, 175, 195, 0.5).cgColor); ctx.setLineWidth(0.8)
            ctx.move(to: CGPoint(x: sbX, y: ly)); ctx.addLine(to: CGPoint(x: boqRect.maxX, y: ly)); ctx.strokePath()
            drawText(line, at: CGPoint(x: sbX + 10, y: ly + 6), font: .monospacedSystemFont(ofSize: 10.5, weight: .regular), color: rgba(220, 228, 240))
        }

        // Right-Side Callout Cards with Arrows Pointing into CAD Features
        let rx: CGFloat = 1105
        let rw: CGFloat = 535

        let c1 = CGRect(x: rx, y: 112, width: rw, height: 92)
        drawCalloutCard(ctx, number: "1", title: "Pressurized Mains & Rotated Labels (UYU_PIPES_MAINS)",
                        subtitle: "1:1 true-meter polylines with DN, length & simulated flow labels aligned cleanly along each street main.",
                        rect: c1, accent: rgba(10, 132, 255))
        drawArrow(ctx, from: CGPoint(x: c1.minX, y: c1.midY), to: CGPoint(x: 410, y: 272), control: CGPoint(x: 920, y: 135), color: rgba(10, 132, 255))

        let c2 = CGRect(x: rx, y: 222, width: rw, height: 92)
        drawCalloutCard(ctx, number: "2", title: "Perpendicular Service Laterals & Meter Boxes",
                        subtitle: "Auto-projects every building centroid perpendicularly to the nearest main (UYU_PIPES_LATERALS + UYU_METERS).",
                        rect: c2, accent: rgba(46, 196, 182))
        drawArrow(ctx, from: CGPoint(x: c2.minX, y: c2.midY), to: CGPoint(x: 530, y: 298), control: CGPoint(x: 840, y: 255), color: rgba(46, 196, 182))

        let c3 = CGRect(x: rx, y: 332, width: rw, height: 92)
        drawCalloutCard(ctx, number: "3", title: "Classified Critical Facilities (Hospitals / Schools / Hotels)",
                        subtitle: "Separate color-coded DXF layers for UYU_BLDG_HOSPITALS, UYU_BLDG_SCHOOLS, UYU_BLDG_HOTELS & Residential.",
                        rect: c3, accent: rgba(255, 214, 10))
        drawArrow(ctx, from: CGPoint(x: c3.minX, y: c3.midY), to: CGPoint(x: schRect.maxX + 4, y: schRect.midY), color: rgba(255, 214, 10))

        let c4 = CGRect(x: rx, y: 442, width: rw, height: 92)
        drawCalloutCard(ctx, number: "4", title: "Fire Hydrants (UYU_HYDRANTS) & N-1 Gate Valves",
                        subtitle: "Places red DN100 hydrants at ≤ 120 m spacing + critical facilities, and N-1 intersection isolation valves (GV-x).",
                        rect: c4, accent: rgba(255, 69, 58))
        drawArrow(ctx, from: CGPoint(x: c4.minX, y: c4.midY), to: CGPoint(x: 540, y: 485), color: rgba(255, 69, 58))

        let c5 = CGRect(x: rx, y: 552, width: rw, height: 92)
        drawCalloutCard(ctx, number: "5", title: "Auto-Sized Engineering Title Block & BOQ Table",
                        subtitle: "Dynamically fits CRS, engine, pipe totals by DN, lateral count, hydrants, isolation valves & CSV export.",
                        rect: c5, accent: rgba(48, 209, 88))
        drawArrow(ctx, from: CGPoint(x: c5.minX, y: c5.midY), to: CGPoint(x: boqRect.maxX + 4, y: boqRect.midY), color: rgba(48, 209, 88))

        let c6 = CGRect(x: rx, y: 662, width: rw, height: 92)
        drawCalloutCard(ctx, number: "6", title: "UTM Coordinate Grid Frame (UYU_GRID_COORDS)",
                        subtitle: "True-scale Easting & Northing ticks with 10% margin enclosing all mains, buildings & roads for AutoCAD/QGIS.",
                        rect: c6, accent: rgba(175, 82, 222))
        drawArrow(ctx, from: CGPoint(x: c6.minX, y: c6.midY), to: CGPoint(x: gridRect.maxX + 2, y: 740), color: rgba(175, 82, 222))

        let c7 = CGRect(x: rx, y: 772, width: rw, height: 105)
        drawCalloutCard(ctx, number: "7", title: "Compatible CAD & GIS Viewers",
                        subtitle: "Opens cleanly in AutoCAD, Civil 3D, BricsCAD, LibreCAD, VoltPlot, and QGIS (1:1 meters, AC1015 R2000 ASCII DXF).",
                        rect: c7, accent: rgba(140, 160, 195))
    }

    savePNG(img, to: outDir.appendingPathComponent("04_dxf_cad_layers.png"))
}

// Run all generators
generateWorkspaceAnnotated()
generateAutoMapWorkflow()
generateQAPipeline()
generateDXFLayerAnatomy()
print("All documentation images generated successfully.")
