import Foundation

public enum MapDataProviderMode: String, CaseIterable, Identifiable, Codable, Sendable {
    case freeOSM = "Free OpenStreetMap (Auto-Mirrors)"
    case customOverpass = "Custom Overpass / Private Mirror"

    public var id: String { rawValue }
}

public enum ElevationProviderMode: String, CaseIterable, Identifiable, Codable, Sendable {
    case auto = "Auto (Google if key set, else Free Open-Meteo)"
    case openMeteo = "Free Open-Meteo Copernicus DEM"
    case googleMaps = "Google Maps Elevation API"

    public var id: String { rawValue }
}

public struct MapAPIConfiguration: Codable, Equatable, Sendable {
    public var overpassMode: MapDataProviderMode = .freeOSM
    public var customOverpassURL: String = ""
    public var customOverpassAPIKey: String = ""
    public var googleMapsAPIKey: String = ""
    public var elevationMode: ElevationProviderMode = .auto
    public var osmTileURLTemplate: String = "https://tile.openstreetmap.org/{z}/{x}/{y}.png"

    public init(
        overpassMode: MapDataProviderMode = .freeOSM,
        customOverpassURL: String = "",
        customOverpassAPIKey: String = "",
        googleMapsAPIKey: String = "",
        elevationMode: ElevationProviderMode = .auto,
        osmTileURLTemplate: String = "https://tile.openstreetmap.org/{z}/{x}/{y}.png"
    ) {
        self.overpassMode = overpassMode
        self.customOverpassURL = customOverpassURL
        self.customOverpassAPIKey = customOverpassAPIKey
        self.googleMapsAPIKey = googleMapsAPIKey
        self.elevationMode = elevationMode
        self.osmTileURLTemplate = osmTileURLTemplate
    }

    public var effectiveOSMTileTemplate: String {
        let trimmed = osmTileURLTemplate.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? "https://tile.openstreetmap.org/{z}/{x}/{y}.png" : trimmed
    }

    public var hasGoogleKey: Bool {
        !googleMapsAPIKey.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    public var effectiveUsesGoogleElevation: Bool {
        switch elevationMode {
        case .auto: return hasGoogleKey
        case .googleMaps: return hasGoogleKey
        case .openMeteo: return false
        }
    }

    public var activeSummary: String {
        let roadSrc: String
        if overpassMode == .customOverpass, !customOverpassURL.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            roadSrc = "Custom Overpass"
        } else {
            roadSrc = "Free OSM Overpass"
        }
        let elevSrc = effectiveUsesGoogleElevation ? "Google Elevation API" : "Free Open-Meteo DEM"
        return "\(roadSrc) • \(elevSrc)"
    }
}

/// Thread-safe UserDefaults-backed configuration store for map data & elevation API keys.
public enum MapAPISettingsStore {
    private static let defaultsKey = "uyuflow.mapAPIConfiguration.v1"

    public static var current: MapAPIConfiguration {
        get {
            guard let data = UserDefaults.standard.data(forKey: defaultsKey),
                  let decoded = try? JSONDecoder().decode(MapAPIConfiguration.self, from: data) else {
                return MapAPIConfiguration()
            }
            return decoded
        }
        set {
            if let data = try? JSONEncoder().encode(newValue) {
                UserDefaults.standard.set(data, forKey: defaultsKey)
            }
        }
    }

    public static func reset() {
        UserDefaults.standard.removeObject(forKey: defaultsKey)
    }
}
