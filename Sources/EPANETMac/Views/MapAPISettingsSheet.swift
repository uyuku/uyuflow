import SwiftUI
import EPANETCore

struct MapAPISettingsSheet: View {
    @Environment(\.dismiss) private var dismiss
    @State private var config: MapAPIConfiguration = MapAPISettingsStore.current
    @State private var testStatus: String? = nil
    @State private var isTesting: Bool = false

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Image(systemName: "key.horizontal.fill")
                    .font(.title2)
                    .foregroundStyle(.blue)
                VStack(alignment: .leading, spacing: 2) {
                    Text("Map Data & API Settings")
                        .font(.title3).bold()
                    Text("Leave keys blank to use the free OpenStreetMap Overpass mirrors and free Open-Meteo Copernicus DEM.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
                Spacer()
            }

            Divider()

            Form {
                Section("Roads & Buildings (Auto-Map)") {
                    Picker("Provider", selection: $config.overpassMode) {
                        ForEach(MapDataProviderMode.allCases) { mode in
                            Text(mode.rawValue).tag(mode)
                        }
                    }
                    if config.overpassMode == .customOverpass {
                        TextField("Custom Overpass URL", text: $config.customOverpassURL, prompt: Text("https://your-overpass-server/api/interpreter"))
                        SecureField("Optional API Key / Bearer Token", text: $config.customOverpassAPIKey, prompt: Text("Leave empty if no auth required"))
                    }
                }

                Section("Terrain Elevation & Google Maps Platform") {
                    SecureField("Google Maps API Key (Optional)", text: $config.googleMapsAPIKey, prompt: Text("AIza... (blank = free Open-Meteo DEM)"))
                    Picker("Elevation Source", selection: $config.elevationMode) {
                        ForEach(ElevationProviderMode.allCases) { mode in
                            Text(mode.rawValue).tag(mode)
                        }
                    }
                    if config.elevationMode == .googleMaps && !config.hasGoogleKey {
                        Text("Enter a Google Maps API key above or switch to Auto / Free Open-Meteo.")
                            .font(.caption2)
                            .foregroundStyle(.orange)
                    }
                }

                Section("OpenStreetMap Basemap Tiles") {
                    TextField("Tile URL Template", text: $config.osmTileURLTemplate, prompt: Text("https://tile.openstreetmap.org/{z}/{x}/{y}.png"))
                        .font(.system(size: 11.5, design: .monospaced))
                    HStack(spacing: 6) {
                        Text("Presets:").font(.caption).foregroundStyle(.secondary)
                        Button("Standard OSM") {
                            config.osmTileURLTemplate = "https://tile.openstreetmap.org/{z}/{x}/{y}.png"
                        }
                        .controlSize(.mini)
                        Button("OpenTopoMap") {
                            config.osmTileURLTemplate = "https://tile.opentopomap.org/{z}/{x}/{y}.png"
                        }
                        .controlSize(.mini)
                        Button("CartoDB Light") {
                            config.osmTileURLTemplate = "https://a.basemaps.cartocdn.com/light_all/{z}/{x}/{y}.png"
                        }
                        .controlSize(.mini)
                    }
                }
            }
            .formStyle(.grouped)
            .frame(height: 340)

            HStack(spacing: 8) {
                Image(systemName: "antenna.radiowaves.left.and.right")
                    .foregroundStyle(.secondary)
                Text("Active: \(config.activeSummary)")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                Spacer()
                if isTesting {
                    ProgressView().controlSize(.small)
                }
                Button("Test Elevation") {
                    testElevation()
                }
                .controlSize(.small)
                .disabled(isTesting)
            }

            if let status = testStatus {
                Text(status)
                    .font(.caption)
                    .foregroundStyle(status.hasPrefix("OK") ? .green : .orange)
            }

            Divider()

            HStack {
                Button("Reset to Free Defaults") {
                    config = MapAPIConfiguration()
                    MapAPISettingsStore.reset()
                    testStatus = "Reset to free OSM Overpass + Open-Meteo DEM."
                }
                Spacer()
                Button("Cancel") { dismiss() }
                    .keyboardShortcut(.cancelAction)
                Button("Save") {
                    MapAPISettingsStore.current = config
                    dismiss()
                }
                .buttonStyle(.borderedProminent)
                .keyboardShortcut(.defaultAction)
            }
        }
        .padding(20)
        .frame(width: 560)
    }

    private func testElevation() {
        let draftConfig = config
        isTesting = true
        testStatus = nil
        Task {
            do {
                let res = try await ElevationService().fetchElevationWithProvider(
                    for: GeoCoordinate(latitude: 39.9208, longitude: 32.8541),
                    config: draftConfig
                )
                await MainActor.run {
                    isTesting = false
                    if let note = res.fallbackNote {
                        testStatus = String(format: "Fallback — %.1f m via %@ (Google failed: %@)", res.meters, res.provider, note)
                    } else {
                        testStatus = String(format: "OK — Retrieved sample elevation: %.1f m (%@)", res.meters, res.provider)
                    }
                }
            } catch {
                await MainActor.run {
                    isTesting = false
                    testStatus = "Failed: \(error.localizedDescription)"
                }
            }
        }
    }
}
