#!/usr/bin/env swift
import AppKit
import CoreGraphics

let args = CommandLine.arguments
let outDir = args.count > 1 ? args[1] : "AppIcon.iconset"
let fm = FileManager.default
try? fm.createDirectory(atPath: outDir, withIntermediateDirectories: true)

func renderIcon(size: Int) -> Data {
    let s = CGFloat(size)
    let colorSpace = CGColorSpaceCreateDeviceRGB()
    let ctx = CGContext(
        data: nil,
        width: size,
        height: size,
        bitsPerComponent: 8,
        bytesPerRow: 0,
        space: colorSpace,
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
    )!

    ctx.setAllowsAntialiasing(true)
    ctx.setShouldAntialias(true)

    // macOS rounded icon inset & squircle background
    let inset = s * 0.08
    let rect = CGRect(x: inset, y: inset, width: s - 2 * inset, height: s - 2 * inset)
    let cornerRadius = rect.width * 0.225
    let bgPath = CGPath(roundedRect: rect, cornerWidth: cornerRadius, cornerHeight: cornerRadius, transform: nil)

    ctx.saveGState()
    ctx.addPath(bgPath)
    ctx.clip()

    // Deep hydraulic blue gradient
    let gradColors = [
        CGColor(red: 0.06, green: 0.24, blue: 0.48, alpha: 1.0),
        CGColor(red: 0.09, green: 0.45, blue: 0.72, alpha: 1.0),
        CGColor(red: 0.14, green: 0.62, blue: 0.84, alpha: 1.0)
    ] as CFArray
    let grad = CGGradient(colorsSpace: colorSpace, colors: gradColors, locations: [0.0, 0.55, 1.0])!
    ctx.drawLinearGradient(
        grad,
        start: CGPoint(x: rect.minX, y: rect.minY),
        end: CGPoint(x: rect.maxX, y: rect.maxY),
        options: []
    )

    // Subtle engineering grid lines
    ctx.setStrokeColor(CGColor(red: 1, green: 1, blue: 1, alpha: 0.08))
    ctx.setLineWidth(max(1.0, s * 0.004))
    let step = rect.width / 6.0
    for i in 1..<6 {
        let x = rect.minX + CGFloat(i) * step
        ctx.move(to: CGPoint(x: x, y: rect.minY))
        ctx.addLine(to: CGPoint(x: x, y: rect.maxY))
        let y = rect.minY + CGFloat(i) * step
        ctx.move(to: CGPoint(x: rect.minX, y: y))
        ctx.addLine(to: CGPoint(x: rect.maxX, y: y))
    }
    ctx.strokePath()

    // Network pipe graph (nodes + connecting pipes in crisp white/cyan)
    func pt(_ nx: CGFloat, _ ny: CGFloat) -> CGPoint {
        CGPoint(x: rect.minX + nx * rect.width, y: rect.minY + ny * rect.height)
    }

    let pRes = pt(0.20, 0.74)
    let pPump = pt(0.36, 0.74)
    let pJ1 = pt(0.55, 0.74)
    let pTank = pt(0.80, 0.78)
    let pJ2 = pt(0.30, 0.42)
    let pJ3 = pt(0.60, 0.44)
    let pJ4 = pt(0.78, 0.34)
    let pJ5 = pt(0.45, 0.22)

    let pipes: [(CGPoint, CGPoint, CGColor)] = [
        (pRes, pPump, CGColor(red: 0.55, green: 0.90, blue: 1.0, alpha: 0.95)),
        (pPump, pJ1, CGColor(red: 1.0, green: 1.0, blue: 1.0, alpha: 0.95)),
        (pJ1, pTank, CGColor(red: 0.45, green: 0.95, blue: 0.72, alpha: 0.95)),
        (pPump, pJ2, CGColor(red: 1.0, green: 1.0, blue: 1.0, alpha: 0.90)),
        (pJ1, pJ3, CGColor(red: 0.55, green: 0.90, blue: 1.0, alpha: 0.95)),
        (pJ2, pJ3, CGColor(red: 1.0, green: 0.88, blue: 0.35, alpha: 0.95)),
        (pJ3, pJ4, CGColor(red: 0.55, green: 0.90, blue: 1.0, alpha: 0.92)),
        (pJ2, pJ5, CGColor(red: 1.0, green: 1.0, blue: 1.0, alpha: 0.88)),
        (pJ3, pJ5, CGColor(red: 0.45, green: 0.95, blue: 0.72, alpha: 0.90)),
        (pJ5, pJ4, CGColor(red: 1.0, green: 1.0, blue: 1.0, alpha: 0.88))
    ]

    ctx.setLineCap(.round)
    ctx.setLineWidth(max(2.0, s * 0.036))
    for (a, b, col) in pipes {
        ctx.setStrokeColor(col)
        ctx.move(to: a)
        ctx.addLine(to: b)
        ctx.strokePath()
    }

    // Draw reservoir square
    let resSize = s * 0.11
    ctx.setFillColor(CGColor(red: 1.0, green: 0.72, blue: 0.18, alpha: 1.0))
    ctx.fill(CGRect(x: pRes.x - resSize / 2, y: pRes.y - resSize / 2, width: resSize, height: resSize))

    // Draw tank cylinder glyph
    let tankW = s * 0.11
    let tankH = s * 0.13
    ctx.setFillColor(CGColor(red: 0.32, green: 0.92, blue: 0.62, alpha: 1.0))
    let tankPath = CGPath(roundedRect: CGRect(x: pTank.x - tankW / 2, y: pTank.y - tankH / 2, width: tankW, height: tankH), cornerWidth: s * 0.025, cornerHeight: s * 0.025, transform: nil)
    ctx.addPath(tankPath)
    ctx.fillPath()

    // Draw junction circles
    let nodeR = s * 0.048
    for p in [pPump, pJ1, pJ2, pJ3, pJ4, pJ5] {
        ctx.setFillColor(CGColor(red: 1, green: 1, blue: 1, alpha: 1))
        ctx.fillEllipse(in: CGRect(x: p.x - nodeR, y: p.y - nodeR, width: nodeR * 2, height: nodeR * 2))
        ctx.setFillColor(CGColor(red: 0.07, green: 0.34, blue: 0.62, alpha: 1))
        let innerR = nodeR * 0.45
        ctx.fillEllipse(in: CGRect(x: p.x - innerR, y: p.y - innerR, width: innerR * 2, height: innerR * 2))
    }

    ctx.restoreGState()

    // Subtle crisp border
    ctx.addPath(bgPath)
    ctx.setStrokeColor(CGColor(red: 1, green: 1, blue: 1, alpha: 0.22))
    ctx.setLineWidth(max(1.0, s * 0.012))
    ctx.strokePath()

    let image = ctx.makeImage()!
    let rep = NSBitmapImageRep(cgImage: image)
    return rep.representation(using: .png, properties: [:])!
}

let sizes: [(String, Int)] = [
    ("icon_16x16.png", 16),
    ("icon_16x16@2x.png", 32),
    ("icon_32x32.png", 32),
    ("icon_32x32@2x.png", 64),
    ("icon_128x128.png", 128),
    ("icon_128x128@2x.png", 256),
    ("icon_256x256.png", 256),
    ("icon_256x256@2x.png", 512),
    ("icon_512x512.png", 512),
    ("icon_512x512@2x.png", 1024)
]

for (name, px) in sizes {
    let data = renderIcon(size: px)
    try data.write(to: URL(fileURLWithPath: "\(outDir)/\(name)"))
}
print("Generated iconset in \(outDir)")
