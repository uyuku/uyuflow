import Foundation

public struct GeoCoordinate: Hashable, Codable, Sendable {
    public var latitude: Double
    public var longitude: Double

    public init(latitude: Double, longitude: Double) {
        self.latitude = latitude
        self.longitude = longitude
    }
}

public enum CRSDefinition: Hashable, Codable, Sendable {
    /// Coordinates are already Longitude (X) and Latitude (Y) in WGS84 degrees (EPSG:4326)
    case wgs84
    /// Universal Transverse Mercator on WGS84 ellipsoid (EPSG:326xx North / EPSG:327xx South)
    case utm(zone: Int, northern: Bool)
    /// Generic Transverse Mercator (e.g., TUREF / ITRF96 TM27/TM30/TM33/TM36/TM39/TM42)
    case transverseMercator(
        name: String,
        centralMeridian: Double,
        scaleFactor: Double,
        falseEasting: Double,
        falseNorthing: Double
    )
    /// Web Mercator (EPSG:3857)
    case webMercator
    /// Local Cartesian coordinates anchored to a known WGS84 point
    case localAnchor(
        originX: Double,
        originY: Double,
        originLat: Double,
        originLon: Double,
        metersPerUnit: Double,
        rotationDegrees: Double
    )

    public var displayName: String {
        switch self {
        case .wgs84:
            return "WGS 84 Geographic (EPSG:4326)"
        case .utm(let zone, let northern):
            let hemi = northern ? "N" : "S"
            let epsg = (northern ? 32600 : 32700) + zone
            return "WGS 84 / UTM Zone \(zone)\(hemi) (EPSG:\(epsg))"
        case .transverseMercator(let name, let cm, _, _, _):
            return "\(name) (CM \(Int(cm))°E)"
        case .webMercator:
            return "Web Mercator (EPSG:3857)"
        case .localAnchor(_, _, let lat, let lon, _, _):
            return String(format: "Local Cartesian Anchor (%.4f, %.4f)", lat, lon)
        }
    }

    public static let commonPresets: [CRSDefinition] = [
        .wgs84,
        .utm(zone: 35, northern: true),
        .utm(zone: 36, northern: true),
        .utm(zone: 37, northern: true),
        .utm(zone: 38, northern: true),
        .transverseMercator(name: "ITRF96 / TUREF TM30", centralMeridian: 30, scaleFactor: 1.0, falseEasting: 500_000, falseNorthing: 0),
        .transverseMercator(name: "ITRF96 / TUREF TM33", centralMeridian: 33, scaleFactor: 1.0, falseEasting: 500_000, falseNorthing: 0),
        .transverseMercator(name: "ITRF96 / TUREF TM36", centralMeridian: 36, scaleFactor: 1.0, falseEasting: 500_000, falseNorthing: 0),
        .webMercator
    ]
}

/// Pure-Swift WGS84 geodetic projection engine (zero Python/GDAL dependencies).
public struct CoordinateTransform: Sendable {
    // WGS84 ellipsoid constants
    private static let a: Double = 6_378_137.0
    private static let f: Double = 1.0 / 298.257223563
    private static let e2: Double = 2.0 * f - f * f
    private static let ePrime2: Double = e2 / (1.0 - e2)

    public let crs: CRSDefinition

    public init(crs: CRSDefinition) {
        self.crs = crs
    }

    public func toWGS84(_ point: Point2D) -> GeoCoordinate {
        switch crs {
        case .wgs84:
            return GeoCoordinate(latitude: point.y, longitude: point.x)

        case .utm(let zone, let northern):
            let cm = Double(zone - 1) * 6.0 - 180.0 + 3.0
            let fn = northern ? 0.0 : 10_000_000.0
            return Self.inverseTransverseMercator(
                easting: point.x,
                northing: point.y,
                centralMeridianDeg: cm,
                scaleFactor: 0.9996,
                falseEasting: 500_000.0,
                falseNorthing: fn
            )

        case .transverseMercator(_, let cm, let k0, let fe, let fn):
            return Self.inverseTransverseMercator(
                easting: point.x,
                northing: point.y,
                centralMeridianDeg: cm,
                scaleFactor: k0,
                falseEasting: fe,
                falseNorthing: fn
            )

        case .webMercator:
            let lon = (point.x / Self.a) * (180.0 / .pi)
            let lat = (2.0 * atan(exp(point.y / Self.a)) - .pi / 2.0) * (180.0 / .pi)
            return GeoCoordinate(latitude: lat, longitude: lon)

        case .localAnchor(let ox, let oy, let lat0, let lon0, let mPerUnit, let rotDeg):
            let dx0 = (point.x - ox) * mPerUnit
            let dy0 = (point.y - oy) * mPerUnit
            let rad = rotDeg * .pi / 180.0
            let dx = dx0 * cos(rad) - dy0 * sin(rad)
            let dy = dx0 * sin(rad) + dy0 * cos(rad)
            let latRad = lat0 * .pi / 180.0
            let metersPerDegLat = 111_132.92 - 559.82 * cos(2 * latRad) + 1.175 * cos(4 * latRad)
            let metersPerDegLon = 111_412.84 * cos(latRad) - 93.5 * cos(3 * latRad)
            let lat = lat0 + dy / metersPerDegLat
            let lon = lon0 + dx / max(metersPerDegLon, 1.0)
            return GeoCoordinate(latitude: lat, longitude: lon)
        }
    }

    public func fromWGS84(_ coord: GeoCoordinate) -> Point2D {
        switch crs {
        case .wgs84:
            return Point2D(x: coord.longitude, y: coord.latitude)

        case .utm(let zone, let northern):
            let cm = Double(zone - 1) * 6.0 - 180.0 + 3.0
            let fn = northern ? 0.0 : 10_000_000.0
            return Self.forwardTransverseMercator(
                latitudeDeg: coord.latitude,
                longitudeDeg: coord.longitude,
                centralMeridianDeg: cm,
                scaleFactor: 0.9996,
                falseEasting: 500_000.0,
                falseNorthing: fn
            )

        case .transverseMercator(_, let cm, let k0, let fe, let fn):
            return Self.forwardTransverseMercator(
                latitudeDeg: coord.latitude,
                longitudeDeg: coord.longitude,
                centralMeridianDeg: cm,
                scaleFactor: k0,
                falseEasting: fe,
                falseNorthing: fn
            )

        case .webMercator:
            let x = Self.a * coord.longitude * .pi / 180.0
            let clampedLat = max(-85.05112878, min(85.05112878, coord.latitude))
            let y = Self.a * log(tan(.pi / 4.0 + (clampedLat * .pi / 180.0) / 2.0))
            return Point2D(x: x, y: y)

        case .localAnchor(let ox, let oy, let lat0, let lon0, let mPerUnit, let rotDeg):
            let latRad = lat0 * .pi / 180.0
            let metersPerDegLat = 111_132.92 - 559.82 * cos(2 * latRad) + 1.175 * cos(4 * latRad)
            let metersPerDegLon = 111_412.84 * cos(latRad) - 93.5 * cos(3 * latRad)
            let dx = (coord.longitude - lon0) * metersPerDegLon
            let dy = (coord.latitude - lat0) * metersPerDegLat
            let rad = -rotDeg * .pi / 180.0
            let rx = (dx * cos(rad) - dy * sin(rad)) / max(mPerUnit, 1e-9)
            let ry = (dx * sin(rad) + dy * cos(rad)) / max(mPerUnit, 1e-9)
            return Point2D(x: ox + rx, y: oy + ry)
        }
    }

    /// Heuristic guess of likely CRS from network bounding box.
    public static func guessCRS(for model: NetworkModel) -> CRSDefinition {
        let b = model.computedBounds
        if model.backdrop.units == .degrees || (abs(b.minX) <= 180 && abs(b.maxX) <= 180 && abs(b.minY) <= 90 && abs(b.maxY) <= 90 && b.width < 10 && b.height < 10 && (abs(b.minX) > 1 || abs(b.minY) > 1)) {
            if abs(b.center.x) > 0.01 && abs(b.center.y) > 0.01 && b.width < 20 && b.height < 20 {
                // Distinguish small schematic coords like Net1 (0..100) from real lat/lon
                if b.width < 5 && b.height < 5 && b.minY >= -90 && b.maxY <= 90 && abs(b.minX) <= 180 && abs(b.maxX) <= 180 {
                    if model.backdrop.units == .degrees || (b.minX.truncatingRemainder(dividingBy: 1) != 0 && b.width < 1.0) {
                        return .wgs84
                    }
                }
            }
        }
        if b.minX >= 100_000 && b.maxX <= 900_000 && b.minY >= 1_000_000 && b.maxY <= 9_500_000 {
            return .utm(zone: 36, northern: true)
        }
        if abs(b.minX) > 1_000_000 && abs(b.maxX) <= 20_040_000 && abs(b.minY) > 1_000_000 && abs(b.maxY) <= 20_040_000 {
            return .webMercator
        }
        return .localAnchor(
            originX: b.center.x,
            originY: b.center.y,
            originLat: 39.9208,
            originLon: 32.8541,
            metersPerUnit: model.hydraulics.flowUnits.isSI ? 1.0 : 0.3048,
            rotationDegrees: 0
        )
    }

    /// Heuristic guess of likely CRS from a SWMM network bounding box.
    public static func guessCRS(for swmmModel: SWMMModel) -> CRSDefinition {
        let b = swmmModel.computedBounds
        if abs(b.minX) <= 180 && abs(b.maxX) <= 180 && abs(b.minY) <= 90 && abs(b.maxY) <= 90
            && b.width < 5 && b.height < 5
            && (abs(b.center.x) > 0.01 || abs(b.center.y) > 0.01)
            && b.minX.truncatingRemainder(dividingBy: 1) != 0 && b.width < 1.0 {
            return .wgs84
        }
        if b.minX >= 100_000 && b.maxX <= 900_000 && b.minY >= 1_000_000 && b.maxY <= 9_500_000 {
            return .utm(zone: 36, northern: true)
        }
        if abs(b.minX) > 1_000_000 && abs(b.maxX) <= 20_040_000 && abs(b.minY) > 1_000_000 && abs(b.maxY) <= 20_040_000 {
            return .webMercator
        }
        return .localAnchor(
            originX: b.center.x,
            originY: b.center.y,
            originLat: 39.9208,
            originLon: 32.8541,
            metersPerUnit: swmmModel.options.flowUnits.isSI ? 1.0 : 0.3048,
            rotationDegrees: 0
        )
    }

    // MARK: - Transverse Mercator Math (USGS / Snyder Formulas on WGS84)

    private static func forwardTransverseMercator(
        latitudeDeg: Double,
        longitudeDeg: Double,
        centralMeridianDeg: Double,
        scaleFactor k0: Double,
        falseEasting fe: Double,
        falseNorthing fn: Double
    ) -> Point2D {
        let phi = latitudeDeg * .pi / 180.0
        let lam = longitudeDeg * .pi / 180.0
        let lam0 = centralMeridianDeg * .pi / 180.0

        let sinPhi = sin(phi)
        let cosPhi = cos(phi)
        let tanPhi = tan(phi)

        let n = a / sqrt(1.0 - e2 * sinPhi * sinPhi)
        let t = tanPhi * tanPhi
        let c = ePrime2 * cosPhi * cosPhi
        let A = cosPhi * (lam - lam0)

        let e4 = e2 * e2
        let e6 = e4 * e2
        let m = a * (
            (1.0 - e2 / 4.0 - 3.0 * e4 / 64.0 - 5.0 * e6 / 256.0) * phi
            - (3.0 * e2 / 8.0 + 3.0 * e4 / 32.0 + 45.0 * e6 / 1024.0) * sin(2.0 * phi)
            + (15.0 * e4 / 256.0 + 45.0 * e6 / 1024.0) * sin(4.0 * phi)
            - (35.0 * e6 / 3072.0) * sin(6.0 * phi)
        )

        let A2 = A * A
        let A3 = A2 * A
        let A4 = A2 * A2
        let A5 = A4 * A
        let A6 = A4 * A2

        let easting = fe + k0 * n * (
            A
            + (1.0 - t + c) * A3 / 6.0
            + (5.0 - 18.0 * t + t * t + 72.0 * c - 58.0 * ePrime2) * A5 / 120.0
        )

        let northing = fn + k0 * (
            m + n * tanPhi * (
                A2 / 2.0
                + (5.0 - t + 9.0 * c + 4.0 * c * c) * A4 / 24.0
                + (61.0 - 58.0 * t + t * t + 600.0 * c - 330.0 * ePrime2) * A6 / 720.0
            )
        )

        return Point2D(x: easting, y: northing)
    }

    private static func inverseTransverseMercator(
        easting: Double,
        northing: Double,
        centralMeridianDeg: Double,
        scaleFactor k0: Double,
        falseEasting fe: Double,
        falseNorthing fn: Double
    ) -> GeoCoordinate {
        let x = easting - fe
        let y = northing - fn

        let e4 = e2 * e2
        let e6 = e4 * e2
        let m = y / k0
        let mu = m / (a * (1.0 - e2 / 4.0 - 3.0 * e4 / 64.0 - 5.0 * e6 / 256.0))

        let e1 = (1.0 - sqrt(1.0 - e2)) / (1.0 + sqrt(1.0 - e2))
        let e1_2 = e1 * e1
        let e1_3 = e1_2 * e1
        let e1_4 = e1_2 * e1_2

        let phi1 = mu
            + (3.0 * e1 / 2.0 - 27.0 * e1_3 / 32.0) * sin(2.0 * mu)
            + (21.0 * e1_2 / 16.0 - 55.0 * e1_4 / 32.0) * sin(4.0 * mu)
            + (151.0 * e1_3 / 96.0) * sin(6.0 * mu)
            + (1097.0 * e1_4 / 512.0) * sin(8.0 * mu)

        let sinPhi1 = sin(phi1)
        let cosPhi1 = cos(phi1)
        let tanPhi1 = tan(phi1)

        let n1 = a / sqrt(1.0 - e2 * sinPhi1 * sinPhi1)
        let t1 = tanPhi1 * tanPhi1
        let c1 = ePrime2 * cosPhi1 * cosPhi1
        let r1 = a * (1.0 - e2) / pow(1.0 - e2 * sinPhi1 * sinPhi1, 1.5)
        let d = x / (n1 * k0)

        let d2 = d * d
        let d3 = d2 * d
        let d4 = d2 * d2
        let d5 = d4 * d
        let d6 = d4 * d2

        let latRad = phi1 - (n1 * tanPhi1 / r1) * (
            d2 / 2.0
            - (5.0 + 3.0 * t1 + 10.0 * c1 - 4.0 * c1 * c1 - 9.0 * ePrime2) * d4 / 24.0
            + (61.0 + 90.0 * t1 + 298.0 * c1 + 45.0 * t1 * t1 - 252.0 * ePrime2 - 3.0 * c1 * c1) * d6 / 720.0
        )

        let lonRad = (centralMeridianDeg * .pi / 180.0) + (
            d
            - (1.0 + 2.0 * t1 + c1) * d3 / 6.0
            + (5.0 - 2.0 * c1 + 28.0 * t1 - 3.0 * c1 * c1 + 8.0 * ePrime2 + 24.0 * t1 * t1) * d5 / 120.0
        ) / cosPhi1

        return GeoCoordinate(
            latitude: latRad * 180.0 / .pi,
            longitude: lonRad * 180.0 / .pi
        )
    }
}
