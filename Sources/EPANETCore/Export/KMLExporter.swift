import Foundation

// MARK: - Classic EPANET 5-Band Color Scale

public struct RGBColor: Hashable, Codable, Sendable {
    public var r: UInt8
    public var g: UInt8
    public var b: UInt8
    public var a: UInt8

    public init(r: UInt8, g: UInt8, b: UInt8, a: UInt8 = 255) {
        self.r = r
        self.g = g
        self.b = b
        self.a = a
    }

    /// KML color format is `aabbggrr` (little-endian hex!)
    public var kmlHex: String {
        String(format: "%02x%02x%02x%02x", a, b, g, r)
    }

    public var cssHex: String {
        String(format: "#%02x%02x%02x", r, g, b)
    }

    /// Classic EPANET 5-color legend ramp: Blue -> Cyan -> Green -> Yellow -> Red
    public static let epanetRamp: [RGBColor] = [
        RGBColor(r: 0, g: 0, b: 255),     // Blue (lowest)
        RGBColor(r: 0, g: 204, b: 255),   // Cyan
        RGBColor(r: 0, g: 196, b: 64),    // Green
        RGBColor(r: 255, g: 204, b: 0),   // Yellow / Amber
        RGBColor(r: 235, g: 30, b: 30)    // Red (highest)
    ]

    public static func colorForValue(_ value: Double, min minVal: Double, max maxVal: Double, ramp: [RGBColor] = epanetRamp) -> RGBColor {
        guard !ramp.isEmpty else { return RGBColor(r: 0, g: 122, b: 255) }
        guard value.isFinite else { return RGBColor(r: 140, g: 140, b: 140) }
        let span = maxVal - minVal
        if span <= 1e-12 { return ramp[ramp.count / 2] }
        let t = Swift.max(0.0, Swift.min(1.0, (value - minVal) / span))
        let idx = Swift.min(ramp.count - 1, Int(t * Double(ramp.count)))
        return ramp[idx]
    }
}

// MARK: - KML / KMZ Export Options & Exporter

public struct KMLExportOptions: Sendable {
    public var documentName: String
    public var crs: CRSDefinition
    public var nodeParameter: NodeParameter
    public var linkParameter: LinkParameter
    public var periodIndex: Int
    public var includeTimestamps: Bool
    public var extrudeHydraulicGrade: Bool
    public var includeLabels: Bool
    public var pipeWidth: Double

    public init(
        documentName: String = "EPANET Network",
        crs: CRSDefinition = .wgs84,
        nodeParameter: NodeParameter = .pressure,
        linkParameter: LinkParameter = .velocity,
        periodIndex: Int = 0,
        includeTimestamps: Bool = false,
        extrudeHydraulicGrade: Bool = false,
        includeLabels: Bool = true,
        pipeWidth: Double = 3.5
    ) {
        self.documentName = documentName
        self.crs = crs
        self.nodeParameter = nodeParameter
        self.linkParameter = linkParameter
        self.periodIndex = periodIndex
        self.includeTimestamps = includeTimestamps
        self.extrudeHydraulicGrade = extrudeHydraulicGrade
        self.includeLabels = includeLabels
        self.pipeWidth = pipeWidth
    }
}

public struct KMLExporter: Sendable {
    public init() {}

    public func generateKML(model: NetworkModel, results: SimulationResults?, options: KMLExportOptions) -> String {
        let transform = CoordinateTransform(crs: options.crs)
        let units = model.hydraulics.flowUnits
        let period = min(max(0, options.periodIndex), max(0, (results?.periodCount ?? 1) - 1))

        let nodeRange: (min: Double, max: Double) = {
            if let r = results, options.nodeParameter != .none {
                return r.nodeRange(parameter: options.nodeParameter, period: period, model: model)
            }
            return (0, 100)
        }()

        let linkRange: (min: Double, max: Double) = {
            if let r = results, options.linkParameter != .none {
                return r.linkRange(parameter: options.linkParameter, period: period, model: model)
            }
            return (0, 5)
        }()

        var xml: [String] = []
        xml.append(#"<?xml version="1.0" encoding="UTF-8"?>"#)
        xml.append(#"<kml xmlns="http://www.opengis.net/kml/2.2">"#)
        xml.append("  <Document>")
        xml.append("    <name>\(escapeXML(options.documentName))</name>")
        let timeNote = results.map { "Simulated Period: \($0.formattedTime(at: period))" } ?? "Design Model (Not Simulated)"
        xml.append("    <description>\(escapeXML("Exported from EPANET Mac • CRS: \(options.crs.displayName) • \(timeNote)"))</description>")

        // Shared base styles for nodes and links (5 color bands + special elements)
        for (i, color) in RGBColor.epanetRamp.enumerated() {
            xml.append("""
                <Style id="node_band_\(i)">
                  <IconStyle>
                    <color>\(color.kmlHex)</color>
                    <scale>0.65</scale>
                    <Icon><href>http://maps.google.com/mapfiles/kml/shapes/placemark_circle.png</href></Icon>
                  </IconStyle>
                  <LabelStyle><scale>\(options.includeLabels ? "0.7" : "0.0")</scale></LabelStyle>
                </Style>
                <Style id="link_band_\(i)">
                  <LineStyle>
                    <color>\(color.kmlHex)</color>
                    <width>\(String(format: "%.1f", options.pipeWidth))</width>
                  </LineStyle>
                </Style>
            """)
        }

        xml.append("""
            <Style id="reservoir_style">
              <IconStyle>
                <color>ffff8800</color>
                <scale>0.95</scale>
                <Icon><href>http://maps.google.com/mapfiles/kml/shapes/water.png</href></Icon>
              </IconStyle>
              <LabelStyle><scale>0.85</scale></LabelStyle>
            </Style>
            <Style id="tank_style">
              <IconStyle>
                <color>ff00aa44</color>
                <scale>0.95</scale>
                <Icon><href>http://maps.google.com/mapfiles/kml/shapes/square.png</href></Icon>
              </IconStyle>
              <LabelStyle><scale>0.85</scale></LabelStyle>
            </Style>
            <Style id="pump_style">
              <LineStyle><color>ff0055ff</color><width>\(String(format: "%.1f", options.pipeWidth + 1.5))</width></LineStyle>
            </Style>
            <Style id="valve_style">
              <LineStyle><color>ffcc00cc</color><width>\(String(format: "%.1f", options.pipeWidth + 1.0))</width></LineStyle>
            </Style>
            <Style id="default_node">
              <IconStyle>
                <color>ffdd6622</color>
                <scale>0.6</scale>
                <Icon><href>http://maps.google.com/mapfiles/kml/shapes/placemark_circle.png</href></Icon>
              </IconStyle>
              <LabelStyle><scale>\(options.includeLabels ? "0.65" : "0.0")</scale></LabelStyle>
            </Style>
            <Style id="default_pipe">
              <LineStyle><color>ffcc7722</color><width>\(String(format: "%.1f", options.pipeWidth))</width></LineStyle>
            </Style>
            <Style id="label_style">
              <IconStyle><scale>0.0</scale></IconStyle>
              <LabelStyle><scale>0.9</scale><color>ffffffff</color></LabelStyle>
            </Style>
        """)

        // Folder: Junctions
        if !model.junctions.isEmpty {
            xml.append("    <Folder>")
            xml.append("      <name>Junctions (\(model.junctions.count))</name>")
            for j in model.junctions {
                let geo = transform.toWGS84(Point2D(x: j.x, y: j.y))
                let styleID = nodeStyleID(id: j.id, model: model, results: results, param: options.nodeParameter, period: period, range: nodeRange)
                let pressureVal = results?.nodeValue(id: j.id, parameter: .pressure, period: period, model: model) ?? 0
                let pressureMeters = units.isSI ? pressureVal : pressureVal * 0.70307
                let altitude = options.extrudeHydraulicGrade ? pressureMeters : 0
                let rows = nodePopupRows(
                    type: "Junction",
                    id: j.id,
                    designRows: [
                        ("Elevation", "\(fmt(j.elevation)) \(units.headLabel)"),
                        ("Base Demand", "\(fmt(j.baseDemand)) \(units.flowLabel)"),
                        ("Pattern", j.demandPattern.isEmpty ? "Default" : j.demandPattern),
                        ("Initial Quality", fmt(j.initialQuality))
                    ],
                    results: results,
                    period: period,
                    model: model
                )
                xml.append(pointPlacemark(
                    name: j.id,
                    styleURL: "#\(styleID)",
                    coord: geo,
                    altitude: max(0, altitude),
                    extrude: options.extrudeHydraulicGrade,
                    descriptionHTML: htmlTable(title: "Junction \(j.id)", subtitle: j.description, rows: rows),
                    timestamp: options.includeTimestamps ? isoTimestamp(seconds: results?.timestamps[safe: period] ?? 0) : nil
                ))
            }
            xml.append("    </Folder>")
        }

        // Folder: Reservoirs
        if !model.reservoirs.isEmpty {
            xml.append("    <Folder>")
            xml.append("      <name>Reservoirs (\(model.reservoirs.count))</name>")
            for r in model.reservoirs {
                let geo = transform.toWGS84(Point2D(x: r.x, y: r.y))
                let rows = nodePopupRows(
                    type: "Reservoir",
                    id: r.id,
                    designRows: [
                        ("Total Head", "\(fmt(r.totalHead)) \(units.headLabel)"),
                        ("Head Pattern", r.headPattern.isEmpty ? "None" : r.headPattern),
                        ("Initial Quality", fmt(r.initialQuality))
                    ],
                    results: results,
                    period: period,
                    model: model
                )
                xml.append(pointPlacemark(
                    name: r.id,
                    styleURL: "#reservoir_style",
                    coord: geo,
                    altitude: 0,
                    extrude: false,
                    descriptionHTML: htmlTable(title: "Reservoir \(r.id)", subtitle: r.description, rows: rows),
                    timestamp: nil
                ))
            }
            xml.append("    </Folder>")
        }

        // Folder: Tanks
        if !model.tanks.isEmpty {
            xml.append("    <Folder>")
            xml.append("      <name>Tanks (\(model.tanks.count))</name>")
            for t in model.tanks {
                let geo = transform.toWGS84(Point2D(x: t.x, y: t.y))
                let rows = nodePopupRows(
                    type: "Tank",
                    id: t.id,
                    designRows: [
                        ("Elevation", "\(fmt(t.elevation)) \(units.headLabel)"),
                        ("Init / Min / Max Level", "\(fmt(t.initLevel)) / \(fmt(t.minLevel)) / \(fmt(t.maxLevel)) \(units.headLabel)"),
                        ("Diameter", "\(fmt(t.diameter)) \(units.lengthLabel)"),
                        ("Mixing Model", t.mixingModel.rawValue)
                    ],
                    results: results,
                    period: period,
                    model: model
                )
                xml.append(pointPlacemark(
                    name: t.id,
                    styleURL: "#tank_style",
                    coord: geo,
                    altitude: 0,
                    extrude: false,
                    descriptionHTML: htmlTable(title: "Tank \(t.id)", subtitle: t.description, rows: rows),
                    timestamp: nil
                ))
            }
            xml.append("    </Folder>")
        }

        // Folder: Pipes
        if !model.pipes.isEmpty {
            xml.append("    <Folder>")
            xml.append("      <name>Pipes (\(model.pipes.count))</name>")
            for p in model.pipes {
                let pts = model.polyline(for: p.id).map { transform.toWGS84($0) }
                guard pts.count >= 2 else { continue }
                let styleID = linkStyleID(id: p.id, model: model, results: results, param: options.linkParameter, period: period, range: linkRange)
                let rows = linkPopupRows(
                    id: p.id,
                    designRows: [
                        ("Start → End", "\(p.startNode) → \(p.endNode)"),
                        ("Length", "\(fmt(p.length)) \(units.lengthLabel)"),
                        ("Diameter", "\(fmt(p.diameter)) \(units.diameterLabel)"),
                        ("Roughness", fmt(p.roughness)),
                        ("Initial Status", p.initialStatus.rawValue)
                    ],
                    results: results,
                    period: period,
                    model: model
                )
                xml.append(linePlacemark(
                    name: p.id,
                    styleURL: "#\(styleID)",
                    coords: pts,
                    descriptionHTML: htmlTable(title: "Pipe \(p.id)", subtitle: p.description, rows: rows),
                    timestamp: options.includeTimestamps ? isoTimestamp(seconds: results?.timestamps[safe: period] ?? 0) : nil
                ))
            }
            xml.append("    </Folder>")
        }

        // Folder: Pumps
        if !model.pumps.isEmpty {
            xml.append("    <Folder>")
            xml.append("      <name>Pumps (\(model.pumps.count))</name>")
            for p in model.pumps {
                let pts = model.polyline(for: p.id).map { transform.toWGS84($0) }
                guard pts.count >= 2 else { continue }
                let rows = linkPopupRows(
                    id: p.id,
                    designRows: [
                        ("Start → End", "\(p.startNode) → \(p.endNode)"),
                        ("Pump Curve", p.pumpCurve.isEmpty ? "Constant Power" : p.pumpCurve),
                        ("Power", p.power.map { fmt($0) } ?? "—"),
                        ("Initial Status", p.initialStatus)
                    ],
                    results: results,
                    period: period,
                    model: model
                )
                xml.append(linePlacemark(
                    name: "Pump \(p.id)",
                    styleURL: "#pump_style",
                    coords: pts,
                    descriptionHTML: htmlTable(title: "Pump \(p.id)", subtitle: p.description, rows: rows),
                    timestamp: nil
                ))
            }
            xml.append("    </Folder>")
        }

        // Folder: Valves
        if !model.valves.isEmpty {
            xml.append("    <Folder>")
            xml.append("      <name>Valves (\(model.valves.count))</name>")
            for v in model.valves {
                let pts = model.polyline(for: v.id).map { transform.toWGS84($0) }
                guard pts.count >= 2 else { continue }
                let rows = linkPopupRows(
                    id: v.id,
                    designRows: [
                        ("Start → End", "\(v.startNode) → \(v.endNode)"),
                        ("Type", v.valveType.rawValue),
                        ("Diameter", "\(fmt(v.diameter)) \(units.diameterLabel)"),
                        ("Setting", v.setting)
                    ],
                    results: results,
                    period: period,
                    model: model
                )
                xml.append(linePlacemark(
                    name: "\(v.valveType.rawValue) \(v.id)",
                    styleURL: "#valve_style",
                    coords: pts,
                    descriptionHTML: htmlTable(title: "Valve \(v.id) (\(v.valveType.rawValue))", subtitle: v.description, rows: rows),
                    timestamp: nil
                ))
            }
            xml.append("    </Folder>")
        }

        // Folder: Map Labels
        if options.includeLabels && !model.labels.isEmpty {
            xml.append("    <Folder>")
            xml.append("      <name>Map Labels (\(model.labels.count))</name>")
            for l in model.labels {
                let geo = transform.toWGS84(Point2D(x: l.x, y: l.y))
                xml.append(pointPlacemark(
                    name: l.text,
                    styleURL: "#label_style",
                    coord: geo,
                    altitude: 0,
                    extrude: false,
                    descriptionHTML: "",
                    timestamp: nil
                ))
            }
            xml.append("    </Folder>")
        }

        xml.append("  </Document>")
        xml.append("</kml>")
        return xml.joined(separator: "\n") + "\n"
    }

    public func exportKML(model: NetworkModel, results: SimulationResults?, options: KMLExportOptions, to url: URL) throws {
        let kml = generateKML(model: model, results: results, options: options)
        try kml.write(to: url, atomically: true, encoding: .utf8)
    }

    /// Exports a valid `.kmz` archive (ZIP containing `doc.kml`) without external dependencies.
    public func exportKMZ(model: NetworkModel, results: SimulationResults?, options: KMLExportOptions, to url: URL) throws {
        let kml = generateKML(model: model, results: results, options: options)
        guard let kmlData = kml.data(using: .utf8) else { return }
        let zipData = MinimalZipBuilder.buildSingleFileZip(filename: "doc.kml", data: kmlData)
        try zipData.write(to: url, options: .atomic)
    }

    // MARK: - SWMM 5.2 KML / KMZ Export

    public func generateSWMMKML(
        model: SWMMModel,
        results: SWMMSimulationResults?,
        crs: CRSDefinition,
        documentName: String = "SWMM Network",
        nodeParameter: SWMMNodeParameter = .depth,
        linkParameter: SWMMLinkParameter = .capacity,
        periodIndex: Int = 0,
        includeLabels: Bool = true,
        pipeWidth: Double = 3.5
    ) -> String {
        let transform = CoordinateTransform(crs: crs)
        let u = model.options.flowUnits
        let period = min(max(0, periodIndex), max(0, (results?.periodCount ?? 1) - 1))
        let nRange = results?.nodeRange(parameter: nodeParameter, period: period) ?? (0, 1)
        let lRange = results?.linkRange(parameter: linkParameter, period: period) ?? (0, 1)

        var xml: [String] = []
        xml.append(#"<?xml version="1.0" encoding="UTF-8"?>"#)
        xml.append(#"<kml xmlns="http://www.opengis.net/kml/2.2">"#)
        xml.append("  <Document>")
        xml.append("    <name>\(escapeXML(documentName))</name>")
        let timeNote = results.map { "Simulated Period: \($0.formattedTime(at: period))" } ?? "Design Model (Not Simulated)"
        xml.append("    <description>\(escapeXML("Exported from uyuflow (SWMM 5.2) • CRS: \(crs.displayName) • \(timeNote)"))</description>")

        for (i, color) in RGBColor.epanetRamp.enumerated() {
            xml.append("""
                <Style id="swmm_node_\(i)">
                  <IconStyle>
                    <color>\(color.kmlHex)</color>
                    <scale>0.65</scale>
                    <Icon><href>http://maps.google.com/mapfiles/kml/shapes/placemark_circle.png</href></Icon>
                  </IconStyle>
                  <LabelStyle><scale>\(includeLabels ? "0.7" : "0.0")</scale></LabelStyle>
                </Style>
                <Style id="swmm_link_\(i)">
                  <LineStyle>
                    <color>\(color.kmlHex)</color>
                    <width>\(String(format: "%.1f", pipeWidth))</width>
                  </LineStyle>
                </Style>
            """)
        }
        xml.append("""
            <Style id="swmm_outfall"><IconStyle><color>ff0088ff</color><scale>0.9</scale><Icon><href>http://maps.google.com/mapfiles/kml/shapes/triangle.png</href></Icon></IconStyle></Style>
            <Style id="swmm_storage"><IconStyle><color>ffcc5533</color><scale>0.9</scale><Icon><href>http://maps.google.com/mapfiles/kml/shapes/square.png</href></Icon></IconStyle></Style>
            <Style id="swmm_default_node"><IconStyle><color>ffaa9900</color><scale>0.65</scale><Icon><href>http://maps.google.com/mapfiles/kml/shapes/placemark_circle.png</href></Icon></IconStyle></Style>
            <Style id="swmm_default_link"><LineStyle><color>ffaa9900</color><width>\(String(format: "%.1f", pipeWidth))</width></LineStyle></Style>
        """)

        func bandIndex(_ v: Double?, range: (min: Double, max: Double)) -> Int? {
            guard let v, v.isFinite else { return nil }
            let span = range.max - range.min
            let t = span > 1e-12 ? max(0.0, min(1.0, (v - range.min) / span)) : 0.5
            return min(RGBColor.epanetRamp.count - 1, Int(t * Double(RGBColor.epanetRamp.count)))
        }

        if !model.junctions.isEmpty {
            xml.append("    <Folder><name>Manholes (\(model.junctions.count))</name>")
            for j in model.junctions {
                let geo = transform.toWGS84(Point2D(x: j.x, y: j.y))
                let v = results?.nodeValue(id: j.id, parameter: nodeParameter, period: period)
                let styleID = bandIndex(v, range: nRange).map { "swmm_node_\($0)" } ?? "swmm_default_node"
                var rows: [(String, String)] = [
                    ("Invert Elev", "\(fmt(j.invertElev)) \(u.lengthLabel)"),
                    ("Max Depth", "\(fmt(j.maxDepth)) \(u.lengthLabel)"),
                    ("Base Inflow", "\(fmt(j.baseInflow)) \(u.flowLabel)")
                ]
                if let r = results, r.succeeded {
                    rows.append(("Depth", "\(fmt(r.nodeValue(id: j.id, parameter: .depth, period: period) ?? 0)) \(u.lengthLabel)"))
                    rows.append(("Head (HGL)", "\(fmt(r.nodeValue(id: j.id, parameter: .head, period: period) ?? 0)) \(u.lengthLabel)"))
                    rows.append(("Flooding", "\(fmt(r.nodeValue(id: j.id, parameter: .flooding, period: period) ?? 0)) \(u.flowLabel)"))
                }
                xml.append(pointPlacemark(name: j.id, styleURL: "#\(styleID)", coord: geo, altitude: 0, extrude: false, descriptionHTML: htmlTable(title: "Manhole \(j.id)", subtitle: "", rows: rows), timestamp: nil))
            }
            xml.append("    </Folder>")
        }

        if !model.outfalls.isEmpty {
            xml.append("    <Folder><name>Outfalls (\(model.outfalls.count))</name>")
            for o in model.outfalls {
                let geo = transform.toWGS84(Point2D(x: o.x, y: o.y))
                let rows: [(String, String)] = [("Invert Elev", "\(fmt(o.invertElev)) \(u.lengthLabel)"), ("Type", o.outfallType.rawValue)]
                xml.append(pointPlacemark(name: o.id, styleURL: "#swmm_outfall", coord: geo, altitude: 0, extrude: false, descriptionHTML: htmlTable(title: "Outfall \(o.id)", subtitle: "", rows: rows), timestamp: nil))
            }
            xml.append("    </Folder>")
        }

        if !model.storages.isEmpty {
            xml.append("    <Folder><name>Storage Units (\(model.storages.count))</name>")
            for s in model.storages {
                let geo = transform.toWGS84(Point2D(x: s.x, y: s.y))
                let rows: [(String, String)] = [("Invert Elev", "\(fmt(s.invertElev)) \(u.lengthLabel)"), ("Max Depth", "\(fmt(s.maxDepth)) \(u.lengthLabel)")]
                xml.append(pointPlacemark(name: s.id, styleURL: "#swmm_storage", coord: geo, altitude: 0, extrude: false, descriptionHTML: htmlTable(title: "Storage \(s.id)", subtitle: "", rows: rows), timestamp: nil))
            }
            xml.append("    </Folder>")
        }

        if !model.conduits.isEmpty {
            xml.append("    <Folder><name>Conduits (\(model.conduits.count))</name>")
            for c in model.conduits {
                let pts = model.polyline(for: c.id).map { transform.toWGS84($0) }
                guard pts.count >= 2 else { continue }
                let rawV = results?.linkValue(id: c.id, parameter: linkParameter, period: period)
                let v = rawV.map { linkParameter == .flow ? abs($0) : $0 }
                let styleID = bandIndex(v, range: lRange).map { "swmm_link_\($0)" } ?? "swmm_default_link"
                var rows: [(String, String)] = [
                    ("From → To", "\(c.fromNode) → \(c.toNode)"),
                    ("Length", "\(fmt(c.length)) \(u.lengthLabel)"),
                    ("Shape / Geom1", "\(c.shape.rawValue) (\(fmt(c.geom1)) \(u.lengthLabel))"),
                    ("Manning n", String(format: "%.4f", c.roughness))
                ]
                if let r = results, r.succeeded {
                    rows.append(("Flow", "\(fmt(r.linkValue(id: c.id, parameter: .flow, period: period) ?? 0)) \(u.flowLabel)"))
                    rows.append(("Velocity", "\(fmt(r.linkValue(id: c.id, parameter: .velocity, period: period) ?? 0)) \(u.velocityLabel)"))
                    rows.append(("Fullness (d/D)", String(format: "%.2f", r.linkValue(id: c.id, parameter: .capacity, period: period) ?? 0)))
                }
                xml.append(linePlacemark(name: c.id, styleURL: "#\(styleID)", coords: pts, descriptionHTML: htmlTable(title: "Conduit \(c.id)", subtitle: "", rows: rows), timestamp: nil))
            }
            xml.append("    </Folder>")
        }

        xml.append("  </Document>")
        xml.append("</kml>")
        return xml.joined(separator: "\n") + "\n"
    }

    public func exportSWMMKML(model: SWMMModel, results: SWMMSimulationResults?, crs: CRSDefinition, documentName: String, nodeParameter: SWMMNodeParameter, linkParameter: SWMMLinkParameter, periodIndex: Int, includeLabels: Bool, to url: URL) throws {
        let kml = generateSWMMKML(model: model, results: results, crs: crs, documentName: documentName, nodeParameter: nodeParameter, linkParameter: linkParameter, periodIndex: periodIndex, includeLabels: includeLabels)
        try kml.write(to: url, atomically: true, encoding: .utf8)
    }

    public func exportSWMMKMZ(model: SWMMModel, results: SWMMSimulationResults?, crs: CRSDefinition, documentName: String, nodeParameter: SWMMNodeParameter, linkParameter: SWMMLinkParameter, periodIndex: Int, includeLabels: Bool, to url: URL) throws {
        let kml = generateSWMMKML(model: model, results: results, crs: crs, documentName: documentName, nodeParameter: nodeParameter, linkParameter: linkParameter, periodIndex: periodIndex, includeLabels: includeLabels)
        guard let kmlData = kml.data(using: .utf8) else { return }
        let zipData = MinimalZipBuilder.buildSingleFileZip(filename: "doc.kml", data: kmlData)
        try zipData.write(to: url, options: .atomic)
    }

    // MARK: - Helpers

    private func nodeStyleID(id: String, model: NetworkModel, results: SimulationResults?, param: NodeParameter, period: Int, range: (min: Double, max: Double)) -> String {
        guard param != .none, let r = results, let v = r.nodeValue(id: id, parameter: param, period: period, model: model), v.isFinite else {
            return "default_node"
        }
        let span = range.max - range.min
        let t = span > 1e-12 ? max(0.0, min(1.0, (v - range.min) / span)) : 0.5
        let band = min(RGBColor.epanetRamp.count - 1, Int(t * Double(RGBColor.epanetRamp.count)))
        return "node_band_\(band)"
    }

    private func linkStyleID(id: String, model: NetworkModel, results: SimulationResults?, param: LinkParameter, period: Int, range: (min: Double, max: Double)) -> String {
        guard param != .none, let r = results, let v = r.linkValue(id: id, parameter: param, period: period, model: model), v.isFinite else {
            return "default_pipe"
        }
        let av = param == .flow ? abs(v) : v
        let span = range.max - range.min
        let t = span > 1e-12 ? max(0.0, min(1.0, (av - range.min) / span)) : 0.5
        let band = min(RGBColor.epanetRamp.count - 1, Int(t * Double(RGBColor.epanetRamp.count)))
        return "link_band_\(band)"
    }

    private func nodePopupRows(type: String, id: String, designRows: [(String, String)], results: SimulationResults?, period: Int, model: NetworkModel) -> [(String, String)] {
        var rows = designRows
        if let r = results, r.succeeded {
            let u = r.flowUnits
            rows.append(("— Simulation (\(r.formattedTime(at: period))) —", ""))
            if let v = r.nodeValue(id: id, parameter: .demand, period: period, model: model) {
                rows.append(("Demand", "\(fmt(v)) \(u.flowLabel)"))
            }
            if let v = r.nodeValue(id: id, parameter: .head, period: period, model: model) {
                rows.append(("Total Head", "\(fmt(v)) \(u.headLabel)"))
            }
            if let v = r.nodeValue(id: id, parameter: .pressure, period: period, model: model) {
                rows.append(("Pressure", "\(fmt(v)) \(u.pressureLabel)"))
            }
            if r.qualityOptions.analysisType != .none,
               let v = r.nodeValue(id: id, parameter: .quality, period: period, model: model) {
                let qu = NodeParameter.quality.unit(flowUnits: u, quality: r.qualityOptions)
                rows.append(("Quality", "\(fmt(v)) \(qu)"))
            }
        }
        return rows
    }

    private func linkPopupRows(id: String, designRows: [(String, String)], results: SimulationResults?, period: Int, model: NetworkModel) -> [(String, String)] {
        var rows = designRows
        if let r = results, r.succeeded {
            let u = r.flowUnits
            rows.append(("— Simulation (\(r.formattedTime(at: period))) —", ""))
            if let v = r.linkValue(id: id, parameter: .flow, period: period, model: model) {
                rows.append(("Flow", "\(fmt(v)) \(u.flowLabel)"))
            }
            if let v = r.linkValue(id: id, parameter: .velocity, period: period, model: model) {
                rows.append(("Velocity", "\(fmt(v)) \(u.velocityLabel)"))
            }
            if let v = r.linkValue(id: id, parameter: .unitHeadloss, period: period, model: model) {
                rows.append(("Unit Headloss", "\(fmt(v)) \(u.unitHeadlossLabel)"))
            }
            if let v = r.linkValue(id: id, parameter: .frictionFactor, period: period, model: model), v > 0 {
                rows.append(("Friction Factor", String(format: "%.4f", v)))
            }
        }
        return rows
    }

    private func htmlTable(title: String, subtitle: String, rows: [(String, String)]) -> String {
        var html = "<div style='font-family:Helvetica,Arial,sans-serif;font-size:12px;'>"
        html += "<h3 style='margin:0 0 4px 0;color:#1b4f72;'>\(escapeXML(title))</h3>"
        if !subtitle.isEmpty {
            html += "<p style='margin:0 0 6px 0;color:#555;'>\(escapeXML(subtitle))</p>"
        }
        html += "<table style='border-collapse:collapse;width:100%;'>"
        for (k, v) in rows {
            if v.isEmpty {
                html += "<tr><td colspan='2' style='padding:4px 0 2px 0;font-weight:bold;color:#1b4f72;border-bottom:1px solid #ccc;'>\(escapeXML(k))</td></tr>"
            } else {
                html += "<tr><td style='padding:2px 8px 2px 0;font-weight:600;color:#333;'>\(escapeXML(k))</td><td style='padding:2px 0;color:#111;'>\(escapeXML(v))</td></tr>"
            }
        }
        html += "</table></div>"
        return html
    }

    private func pointPlacemark(
        name: String,
        styleURL: String,
        coord: GeoCoordinate,
        altitude: Double,
        extrude: Bool,
        descriptionHTML: String,
        timestamp: String?
    ) -> String {
        var lines: [String] = []
        lines.append("      <Placemark>")
        lines.append("        <name>\(escapeXML(name))</name>")
        if !descriptionHTML.isEmpty {
            lines.append("        <description><![CDATA[\(descriptionHTML)]]></description>")
        }
        if let ts = timestamp {
            lines.append("        <TimeStamp><when>\(ts)</when></TimeStamp>")
        }
        lines.append("        <styleUrl>\(styleURL)</styleUrl>")
        lines.append("        <Point>")
        if extrude {
            lines.append("          <extrude>1</extrude>")
            lines.append("          <altitudeMode>relativeToGround</altitudeMode>")
        }
        lines.append(String(format: "          <coordinates>%.7f,%.7f,%.2f</coordinates>", coord.longitude, coord.latitude, altitude))
        lines.append("        </Point>")
        lines.append("      </Placemark>")
        return lines.joined(separator: "\n")
    }

    private func linePlacemark(
        name: String,
        styleURL: String,
        coords: [GeoCoordinate],
        descriptionHTML: String,
        timestamp: String?
    ) -> String {
        let coordStr = coords.map { String(format: "%.7f,%.7f,0", $0.longitude, $0.latitude) }.joined(separator: " ")
        var lines: [String] = []
        lines.append("      <Placemark>")
        lines.append("        <name>\(escapeXML(name))</name>")
        if !descriptionHTML.isEmpty {
            lines.append("        <description><![CDATA[\(descriptionHTML)]]></description>")
        }
        if let ts = timestamp {
            lines.append("        <TimeStamp><when>\(ts)</when></TimeStamp>")
        }
        lines.append("        <styleUrl>\(styleURL)</styleUrl>")
        lines.append("        <LineString>")
        lines.append("          <tessellate>1</tessellate>")
        lines.append("          <coordinates>\(coordStr)</coordinates>")
        lines.append("        </LineString>")
        lines.append("      </Placemark>")
        return lines.joined(separator: "\n")
    }

    private func isoTimestamp(seconds: Int) -> String {
        // Base UTC reference date 2026-01-01T00:00:00Z + elapsed seconds (safe for multi-month EPS!)
        var comps = DateComponents()
        comps.calendar = Calendar(identifier: .gregorian)
        comps.timeZone = TimeZone(secondsFromGMT: 0)
        comps.year = 2026
        comps.month = 1
        comps.day = 1
        let base = comps.date ?? Date(timeIntervalSince1970: 1_767_225_600)
        let dt = base.addingTimeInterval(TimeInterval(seconds))
        let fmt = ISO8601DateFormatter()
        fmt.timeZone = TimeZone(secondsFromGMT: 0)
        fmt.formatOptions = [.withInternetDateTime]
        return fmt.string(from: dt)
    }

    private func fmt(_ v: Double) -> String {
        if !v.isFinite { return "—" }
        return String(format: "%.2f", v)
    }

    private func escapeXML(_ s: String) -> String {
        s.replacingOccurrences(of: "&", with: "&amp;")
            .replacingOccurrences(of: "<", with: "&lt;")
            .replacingOccurrences(of: ">", with: "&gt;")
            .replacingOccurrences(of: "\"", with: "&quot;")
    }
}

// MARK: - GeoJSON, CSV & WNTR Script Exporters

public struct GeoJSONExporter: Sendable {
    public init() {}

    public func generateGeoJSON(model: NetworkModel, results: SimulationResults?, crs: CRSDefinition, period: Int) throws -> Data {
        let transform = CoordinateTransform(crs: crs)
        var features: [[String: Any]] = []

        for j in model.junctions {
            let g = transform.toWGS84(Point2D(x: j.x, y: j.y))
            var props: [String: Any] = ["id": j.id, "type": "Junction", "elevation": j.elevation, "baseDemand": j.baseDemand]
            if let r = results, r.succeeded {
                props["pressure"] = r.nodeValue(id: j.id, parameter: .pressure, period: period, model: model) ?? 0
                props["head"] = r.nodeValue(id: j.id, parameter: .head, period: period, model: model) ?? 0
                props["demand"] = r.nodeValue(id: j.id, parameter: .demand, period: period, model: model) ?? 0
            }
            features.append([
                "type": "Feature",
                "geometry": ["type": "Point", "coordinates": [g.longitude, g.latitude]],
                "properties": props
            ])
        }
        for res in model.reservoirs {
            let g = transform.toWGS84(Point2D(x: res.x, y: res.y))
            features.append([
                "type": "Feature",
                "geometry": ["type": "Point", "coordinates": [g.longitude, g.latitude]],
                "properties": ["id": res.id, "type": "Reservoir", "totalHead": res.totalHead]
            ])
        }
        for t in model.tanks {
            let g = transform.toWGS84(Point2D(x: t.x, y: t.y))
            features.append([
                "type": "Feature",
                "geometry": ["type": "Point", "coordinates": [g.longitude, g.latitude]],
                "properties": ["id": t.id, "type": "Tank", "elevation": t.elevation, "diameter": t.diameter]
            ])
        }
        for p in model.pipes {
            let pts = model.polyline(for: p.id).map { transform.toWGS84($0) }.map { [$0.longitude, $0.latitude] }
            guard pts.count >= 2 else { continue }
            var props: [String: Any] = ["id": p.id, "type": "Pipe", "length": p.length, "diameter": p.diameter, "roughness": p.roughness]
            if let r = results, r.succeeded {
                props["flow"] = r.linkValue(id: p.id, parameter: .flow, period: period, model: model) ?? 0
                props["velocity"] = r.linkValue(id: p.id, parameter: .velocity, period: period, model: model) ?? 0
                props["unitHeadloss"] = r.linkValue(id: p.id, parameter: .unitHeadloss, period: period, model: model) ?? 0
            }
            features.append([
                "type": "Feature",
                "geometry": ["type": "LineString", "coordinates": pts],
                "properties": props
            ])
        }

        let fc: [String: Any] = ["type": "FeatureCollection", "features": features]
        return try JSONSerialization.data(withJSONObject: fc, options: [.prettyPrinted, .sortedKeys])
    }

    public func generateSWMMGeoJSON(model: SWMMModel, results: SWMMSimulationResults?, crs: CRSDefinition, period: Int) throws -> Data {
        let transform = CoordinateTransform(crs: crs)
        var features: [[String: Any]] = []

        for j in model.junctions {
            let g = transform.toWGS84(Point2D(x: j.x, y: j.y))
            var props: [String: Any] = ["id": j.id, "type": "Manhole", "invertElev": j.invertElev, "maxDepth": j.maxDepth, "baseInflow": j.baseInflow]
            if let r = results, r.succeeded {
                props["depth"] = r.nodeValue(id: j.id, parameter: .depth, period: period) ?? 0
                props["head"] = r.nodeValue(id: j.id, parameter: .head, period: period) ?? 0
                props["inflow"] = r.nodeValue(id: j.id, parameter: .inflow, period: period) ?? 0
                props["flooding"] = r.nodeValue(id: j.id, parameter: .flooding, period: period) ?? 0
            }
            features.append(["type": "Feature", "geometry": ["type": "Point", "coordinates": [g.longitude, g.latitude]], "properties": props])
        }
        for o in model.outfalls {
            let g = transform.toWGS84(Point2D(x: o.x, y: o.y))
            features.append(["type": "Feature", "geometry": ["type": "Point", "coordinates": [g.longitude, g.latitude]], "properties": ["id": o.id, "type": "Outfall", "invertElev": o.invertElev, "outfallType": o.outfallType.rawValue]])
        }
        for s in model.storages {
            let g = transform.toWGS84(Point2D(x: s.x, y: s.y))
            features.append(["type": "Feature", "geometry": ["type": "Point", "coordinates": [g.longitude, g.latitude]], "properties": ["id": s.id, "type": "Storage", "invertElev": s.invertElev, "maxDepth": s.maxDepth]])
        }
        for c in model.conduits {
            let pts = model.polyline(for: c.id).map { transform.toWGS84($0) }.map { [$0.longitude, $0.latitude] }
            guard pts.count >= 2 else { continue }
            var props: [String: Any] = ["id": c.id, "type": "Conduit", "length": c.length, "roughness": c.roughness, "shape": c.shape.rawValue, "geom1": c.geom1]
            if let r = results, r.succeeded {
                props["flow"] = r.linkValue(id: c.id, parameter: .flow, period: period) ?? 0
                props["velocity"] = r.linkValue(id: c.id, parameter: .velocity, period: period) ?? 0
                props["depth"] = r.linkValue(id: c.id, parameter: .depth, period: period) ?? 0
                props["capacity"] = r.linkValue(id: c.id, parameter: .capacity, period: period) ?? 0
            }
            features.append(["type": "Feature", "geometry": ["type": "LineString", "coordinates": pts], "properties": props])
        }

        let fc: [String: Any] = ["type": "FeatureCollection", "features": features]
        return try JSONSerialization.data(withJSONObject: fc, options: [.prettyPrinted, .sortedKeys])
    }
}

public struct WNTRScriptExporter: Sendable {
    public init() {}

    public func generateScript(inpFilename: String, model: NetworkModel) -> String {
        let modelFlag = model.hydraulics.demandModel == .pda ? "PDA" : "DDA"
        return """
        #!/usr/bin/env python3
        \"\"\"
        Generated by EPANET Mac — Reproducible WNTR Hydraulic & Resilience Script
        Requires: pip install wntr pandas matplotlib
        \"\"\"
        import wntr

        inp_file = "\(inpFilename)"
        wn = wntr.network.WaterNetworkModel(inp_file)
        wn.options.hydraulic.demand_model = "\(modelFlag)"

        # Run simulation with EPANET 2.2 engine inside WNTR
        sim = wntr.sim.EpanetSimulator(wn)
        results = sim.run_sim()

        pressure = results.node["pressure"]
        flow = results.link["flowrate"]
        velocity = results.link["velocity"]

        print("Simulation complete!")
        print(f"Nodes: {len(wn.node_name_list)}, Links: {len(wn.link_name_list)}")
        print(f"Min Pressure: {pressure.min().min():.2f}, Max Pressure: {pressure.max().max():.2f}")

        # Export GIS / GeoJSON via WNTR
        # gis_data = wn.to_gis()
        # gis_data.write_geojson("network_export")
        """
    }
}

// MARK: - Zero-Dependency Pure-Swift ZIP Writer for .kmz

enum MinimalZipBuilder {
    /// Builds a valid uncompressed (STORE) ZIP archive containing a single UTF-8 file (e.g., `doc.kml`).
    static func buildSingleFileZip(filename: String, data: Data) -> Data {
        let nameData = Data(filename.utf8)
        let crc = crc32(data)
        let size = UInt32(data.count)
        let nameLen = UInt16(nameData.count)

        var out = Data()

        // Local file header
        out.appendLE(UInt32(0x04034b50)) // signature
        out.appendLE(UInt16(20))         // version needed
        out.appendLE(UInt16(0x0800))     // UTF-8 flag
        out.appendLE(UInt16(0))          // compression method: STORE
        out.appendLE(UInt16(0))          // mod time
        out.appendLE(UInt16(0))          // mod date
        out.appendLE(crc)                // crc32
        out.appendLE(size)               // compressed size
        out.appendLE(size)               // uncompressed size
        out.appendLE(nameLen)            // filename len
        out.appendLE(UInt16(0))          // extra len
        out.append(nameData)
        out.append(data)

        let centralDirOffset = UInt32(out.count)

        // Central directory header
        out.appendLE(UInt32(0x02014b50)) // signature
        out.appendLE(UInt16(20))         // version made by
        out.appendLE(UInt16(20))         // version needed
        out.appendLE(UInt16(0x0800))     // UTF-8 flag
        out.appendLE(UInt16(0))          // method: STORE
        out.appendLE(UInt16(0))          // mod time
        out.appendLE(UInt16(0))          // mod date
        out.appendLE(crc)                // crc32
        out.appendLE(size)               // compressed size
        out.appendLE(size)               // uncompressed size
        out.appendLE(nameLen)            // filename len
        out.appendLE(UInt16(0))          // extra len
        out.appendLE(UInt16(0))          // comment len
        out.appendLE(UInt16(0))          // disk start
        out.appendLE(UInt16(0))          // internal attrs
        out.appendLE(UInt32(0))          // external attrs
        out.appendLE(UInt32(0))          // relative offset of local header
        out.append(nameData)

        let centralDirSize = UInt32(out.count) - centralDirOffset

        // End of central directory record
        out.appendLE(UInt32(0x06054b50)) // signature
        out.appendLE(UInt16(0))          // disk number
        out.appendLE(UInt16(0))          // start disk
        out.appendLE(UInt16(1))          // entries on disk
        out.appendLE(UInt16(1))          // total entries
        out.appendLE(centralDirSize)     // size of central directory
        out.appendLE(centralDirOffset)   // offset of central directory
        out.appendLE(UInt16(0))          // comment len

        return out
    }

    private static let crcTable: [UInt32] = (0..<256).map { i in
        var c = UInt32(i)
        for _ in 0..<8 {
            c = (c & 1) != 0 ? (0xedb88320 ^ (c >> 1)) : (c >> 1)
        }
        return c
    }

    private static func crc32(_ data: Data) -> UInt32 {
        var c: UInt32 = 0xffffffff
        for byte in data {
            c = crcTable[Int((c ^ UInt32(byte)) & 0xff)] ^ (c >> 8)
        }
        return c ^ 0xffffffff
    }
}

private extension Data {
    mutating func appendLE<T: FixedWidthInteger>(_ value: T) {
        var v = value.littleEndian
        Swift.withUnsafeBytes(of: &v) { append(contentsOf: $0) }
    }
}

private extension Array {
    subscript(safe index: Int) -> Element? {
        indices.contains(index) ? self[index] : nil
    }
}
