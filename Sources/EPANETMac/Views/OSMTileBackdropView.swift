import SwiftUI
import AppKit
import MapKit
import EPANETCore

// MARK: - OpenStreetMap MKTileOverlay (for MapAreaAutoBuildSheet MKMapView)

/// Custom MKTileOverlay that fetches OpenStreetMap standard raster tiles with an OSM-compliant User-Agent header.
final class OSMTileOverlay: MKTileOverlay {
    private static let session: URLSession = {
        let cfg = URLSessionConfiguration.default
        cfg.urlCache = URLCache(memoryCapacity: 64 * 1024 * 1024, diskCapacity: 256 * 1024 * 1024)
        cfg.requestCachePolicy = .returnCacheDataElseLoad
        cfg.httpAdditionalHeaders = [
            "User-Agent": "uyuflow/1.0 (macOS hydraulic modeling)"
        ]
        return URLSession(configuration: cfg)
    }()

    init() {
        let tpl = MapAPISettingsStore.current.effectiveOSMTileTemplate
        super.init(urlTemplate: tpl)
        self.canReplaceMapContent = true
        self.minimumZ = 0
        self.maximumZ = 19
        self.tileSize = CGSize(width: 256, height: 256)
    }

    override func loadTile(at path: MKTileOverlayPath, result: @escaping (Data?, Error?) -> Void) {
        let url = self.url(forTilePath: path)
        var req = URLRequest(url: url, cachePolicy: .returnCacheDataElseLoad, timeoutInterval: 15)
        req.setValue("uyuflow/1.0 (macOS hydraulic modeling)", forHTTPHeaderField: "User-Agent")
        Self.session.dataTask(with: req) { data, response, error in
            if let http = response as? HTTPURLResponse, http.statusCode != 200 {
                result(nil, NSError(domain: "OSMTileOverlay", code: http.statusCode))
                return
            }
            result(data, error)
        }.resume()
    }
}

// MARK: - Pure-Swift OpenStreetMap Slippy Tile Cache & Canvas Backdrop (Zero Metal Occlusion)

@MainActor
final class OSMTileCache: ObservableObject {
    static let shared = OSMTileCache()

    @Published var revision: Int = 0
    private let cache = NSCache<NSString, NSImage>()
    private var inFlight = Set<String>()

    private static let session: URLSession = {
        let cfg = URLSessionConfiguration.default
        cfg.urlCache = URLCache(memoryCapacity: 64 * 1024 * 1024, diskCapacity: 256 * 1024 * 1024)
        cfg.requestCachePolicy = .returnCacheDataElseLoad
        cfg.httpAdditionalHeaders = [
            "User-Agent": "uyuflow/1.0 (macOS hydraulic modeling)"
        ]
        return URLSession(configuration: cfg)
    }()

    private init() {
        cache.countLimit = 400
    }

    func tile(z: Int, x: Int, y: Int) -> NSImage? {
        let key = "\(z)/\(x)/\(y)" as NSString
        if let img = cache.object(forKey: key) {
            return img
        }
        let keyStr = key as String
        guard !inFlight.contains(keyStr) else { return nil }
        inFlight.insert(keyStr)

        let tpl = MapAPISettingsStore.current.effectiveOSMTileTemplate
        let urlStr = tpl
            .replacingOccurrences(of: "{z}", with: "\(z)")
            .replacingOccurrences(of: "{x}", with: "\(x)")
            .replacingOccurrences(of: "{y}", with: "\(y)")
        guard let url = URL(string: urlStr) else {
            inFlight.remove(keyStr)
            return nil
        }
        var req = URLRequest(url: url, cachePolicy: .returnCacheDataElseLoad, timeoutInterval: 15)
        req.setValue("uyuflow/1.0 (macOS hydraulic modeling)", forHTTPHeaderField: "User-Agent")

        Self.session.dataTask(with: req) { [weak self] data, response, _ in
            let validImage: NSImage?
            if let http = response as? HTTPURLResponse, http.statusCode == 200,
               let data, let img = NSImage(data: data) {
                validImage = img
            } else {
                validImage = nil
            }
            Task { @MainActor [weak self] in
                guard let self else { return }
                self.inFlight.remove(keyStr)
                if let validImage {
                    self.cache.setObject(validImage, forKey: keyStr as NSString)
                    self.revision &+= 1
                }
            }
        }.resume()
        return nil
    }
}

/// Renders OpenStreetMap raster tiles underneath the EPANET / SWMM CAD canvas with full coordinate alignment.
struct OSMTileBackdropView: View {
    let crs: CRSDefinition
    let bounds: BoundingBox
    let zoomScale: Double
    let panOffset: CGSize
    let viewportSize: CGSize
    var opacity: Double = 0.92

    @ObservedObject private var tileCache = OSMTileCache.shared

    var body: some View {
        let _ = tileCache.revision
        Canvas { ctx, sz in
            guard sz.width > 10, sz.height > 10 else { return }
            let pad: Double = 56
            let usableW = max(40, Double(sz.width) - 2 * pad)
            let usableH = max(40, Double(sz.height) - 2 * pad)
            let fitScale = min(usableW / max(1e-6, bounds.width), usableH / max(1e-6, bounds.height))
            let s = fitScale * zoomScale
            let cx = (bounds.minX + bounds.maxX) / 2.0
            let cy = (bounds.minY + bounds.maxY) / 2.0
            let ox = Double(sz.width) / 2.0 + Double(panOffset.width) - cx * s
            let oy = Double(sz.height) / 2.0 + Double(panOffset.height) + cy * s

            func worldToScreen(_ pt: Point2D) -> CGPoint {
                CGPoint(x: ox + pt.x * s, y: oy - pt.y * s)
            }
            func screenToWorld(_ pt: CGPoint) -> Point2D {
                Point2D(x: (Double(pt.x) - ox) / s, y: (oy - Double(pt.y)) / s)
            }

            let tf = CoordinateTransform(crs: crs)
            let wTL = screenToWorld(CGPoint(x: 0, y: 0))
            let wBR = screenToWorld(CGPoint(x: sz.width, y: sz.height))
            let gTL = tf.toWGS84(wTL)
            let gBR = tf.toWGS84(wBR)

            let minLat = max(-85.0511, min(85.0511, min(gTL.latitude, gBR.latitude)))
            let maxLat = max(-85.0511, min(85.0511, max(gTL.latitude, gBR.latitude)))
            let minLon = max(-180.0, min(180.0, min(gTL.longitude, gBR.longitude)))
            let maxLon = max(-180.0, min(180.0, max(gTL.longitude, gBR.longitude)))

            let lonSpan = max(1e-6, maxLon - minLon)
            guard lonSpan.isFinite, minLat.isFinite, maxLat.isFinite else { return }

            let rawZ = log2(360.0 / lonSpan * Double(sz.width) / 256.0)
            let z = max(2, min(19, Int(rawZ.rounded())))
            let n = pow(2.0, Double(z))
            let maxIndex = Int(n) - 1

            let xMin = max(0, min(maxIndex, Self.lonToTileX(minLon, z: z)))
            let xMax = max(0, min(maxIndex, Self.lonToTileX(maxLon, z: z)))
            let yMin = max(0, min(maxIndex, Self.latToTileY(maxLat, z: z)))
            let yMax = max(0, min(maxIndex, Self.latToTileY(minLat, z: z)))

            let tileCount = (xMax - xMin + 1) * (yMax - yMin + 1)
            guard tileCount > 0 && tileCount <= 96 else { return }

            ctx.opacity = opacity
            for tx in xMin...xMax {
                let lonW = Self.tileXToLon(tx, z: z)
                let lonE = Self.tileXToLon(tx + 1, z: z)
                for ty in yMin...yMax {
                    let latN = Self.tileYToLat(ty, z: z)
                    let latS = Self.tileYToLat(ty + 1, z: z)

                    let pNW = worldToScreen(tf.fromWGS84(GeoCoordinate(latitude: latN, longitude: lonW)))
                    let pSE = worldToScreen(tf.fromWGS84(GeoCoordinate(latitude: latS, longitude: lonE)))
                    let rect = CGRect(
                        x: min(pNW.x, pSE.x),
                        y: min(pNW.y, pSE.y),
                        width: max(1, abs(pSE.x - pNW.x) + 0.6),
                        height: max(1, abs(pSE.y - pNW.y) + 0.6)
                    )

                    if let img = tileCache.tile(z: z, x: tx, y: ty) {
                        ctx.draw(Image(nsImage: img), in: rect)
                    } else {
                        ctx.fill(Path(rect), with: .color(Color(red: 0.93, green: 0.94, blue: 0.92)))
                        ctx.stroke(Path(rect), with: .color(Color.gray.opacity(0.15)), lineWidth: 0.5)
                    }
                }
            }
        }
        .allowsHitTesting(false)
    }

    private static func lonToTileX(_ lon: Double, z: Int) -> Int {
        Int(floor((lon + 180.0) / 360.0 * pow(2.0, Double(z))))
    }

    private static func latToTileY(_ lat: Double, z: Int) -> Int {
        let clamped = max(-85.0511, min(85.0511, lat))
        let rad = clamped * .pi / 180.0
        return Int(floor((1.0 - log(tan(rad) + 1.0 / cos(rad)) / .pi) / 2.0 * pow(2.0, Double(z))))
    }

    private static func tileXToLon(_ x: Int, z: Int) -> Double {
        Double(x) / pow(2.0, Double(z)) * 360.0 - 180.0
    }

    private static func tileYToLat(_ y: Int, z: Int) -> Double {
        let n = .pi - 2.0 * .pi * Double(y) / pow(2.0, Double(z))
        return 180.0 / .pi * atan(0.5 * (exp(n) - exp(-n)))
    }
}
