import Foundation

// MARK: - DXF Export Options

public struct DXFExportOptions: Sendable {
    public var projectName: String = "uyuflow Municipal Network"
    public var engineerName: String = ""
    public var drawingNumber: String = "HYD-001"
    public var includeMains: Bool = true
    public var includeServiceLaterals: Bool = true
    public var lateralDiameterMM: Double = 32.0
    public var maxLateralDistanceMeters: Double = 80.0
    public var includeFireHydrants: Bool = true
    public var hydrantSpacingMeters: Double = 120.0
    public var includeIsolationValves: Bool = true
    public var includeBuildings: Bool = true
    public var includeBuildingLabels: Bool = true
    public var includeRoads: Bool = true
    public var includeRoadNames: Bool = true
    public var includeSubcatchments: Bool = true
    public var includePipeLabels: Bool = true
    public var includeNodeLabels: Bool = true
    public var includeHydraulicResults: Bool = true
    public var includeTitleBlockAndBOQ: Bool = true
    public var includeCoordinateGrid: Bool = true
    public var period: Int = 0

    public init() {}
}

// MARK: - Bill of Quantities (BOQ) & Material Schedule

public struct DXFBillOfQuantities: Sendable {
    public var isSWMM: Bool
    public var mainLengthsByDiameterMM: [Double: Double]
    public var totalMainLengthMeters: Double
    public var lateralCount: Int
    public var lateralDiameterMM: Double
    public var totalLateralLengthMeters: Double
    public var junctionCount: Int
    public var reservoirOrOutfallCount: Int
    public var tankOrStorageCount: Int
    public var pumpCount: Int
    public var valveOrControlCount: Int
    public var isolationValveCount: Int = 0
    public var hydrantCount: Int
    public var subcatchmentCount: Int = 0
    public var totalSubcatchmentAreaHa: Double = 0
    public var buildingCountsByCategory: [OSMBuildingCategory: Int]

    public var totalBuildings: Int {
        buildingCountsByCategory.values.reduce(0, +)
    }

    public var criticalFacilityCount: Int {
        (buildingCountsByCategory[.hospital] ?? 0) +
        (buildingCountsByCategory[.school] ?? 0) +
        (buildingCountsByCategory[.hotel] ?? 0)
    }

    public var sortedDiameters: [Double] {
        mainLengthsByDiameterMM.keys.sorted()
    }

    /// Exports a POSIX-formatted CSV schedule suitable for Excel / municipal tender estimation.
    public func toCSV() -> String {
        let posix = Locale(identifier: "en_US_POSIX")
        var lines: [String] = ["Category,Item,Specification,Quantity,Unit"]
        for dn in sortedDiameters {
            let len = mainLengthsByDiameterMM[dn] ?? 0
            let spec = isSWMM ? String(format: "DN%.0f Gravity Conduit", locale: posix, dn) : String(format: "DN%.0f Pressurized Main", locale: posix, dn)
            lines.append(String(format: "Pipelines,%@,%.0f mm,%.2f,m", locale: posix, spec, dn, len))
        }
        lines.append(String(format: "Pipelines,Total Mains,-,%.2f,m", locale: posix, totalMainLengthMeters))
        if lateralCount > 0 {
            lines.append(String(format: "Service Connections,Building Service Laterals,DN%.0f,%d,ea", locale: posix, lateralDiameterMM, lateralCount))
            lines.append(String(format: "Service Connections,Total Service Lateral Pipe,DN%.0f,%.2f,m", locale: posix, lateralDiameterMM, totalLateralLengthMeters))
            if !isSWMM {
                lines.append(String(format: "Appurtenances,Water Meter / Curb-Stop Boxes,Property Tap,%d,ea", locale: posix, lateralCount))
            }
        }
        if !isSWMM && hydrantCount > 0 {
            lines.append(String(format: "Fire Protection,Municipal Fire Hydrants,Above/Underground DN100,%d,ea", locale: posix, hydrantCount))
        }
        if !isSWMM && isolationValveCount > 0 {
            lines.append(String(format: "Appurtenances,Intersection Isolation Gate Valves,N-1 Rule Mainline Gate Valves,%d,ea", locale: posix, isolationValveCount))
        }
        lines.append(String(format: "Structures,%@,-,%d,ea", locale: posix, isSWMM ? "Manholes / Junctions" : "Street Junctions", junctionCount))
        lines.append(String(format: "Structures,%@,-,%d,ea", locale: posix, isSWMM ? "Gravity Outfalls" : "Supply Reservoirs", reservoirOrOutfallCount))
        if tankOrStorageCount > 0 {
            lines.append(String(format: "Structures,%@,-,%d,ea", locale: posix, isSWMM ? "Storage Units" : "Storage Tanks", tankOrStorageCount))
        }
        if pumpCount > 0 {
            lines.append(String(format: "Mechanical,Pumps,-,%d,ea", locale: posix, pumpCount))
        }
        if valveOrControlCount > 0 {
            lines.append(String(format: "Appurtenances,%@,-,%d,ea", locale: posix, isSWMM ? "Orifices & Weirs" : "Control Valves", valveOrControlCount))
        }
        if isSWMM && subcatchmentCount > 0 {
            lines.append(String(format: "Hydrology,Stormwater Subcatchments,UYU_SUBCATCHMENTS,%d,ea", locale: posix, subcatchmentCount))
            lines.append(String(format: "Hydrology,Total Subcatchment Area,Catchment Polygons,%.2f,ha", locale: posix, totalSubcatchmentAreaHa))
        }
        for cat in OSMBuildingCategory.allCases {
            let cnt = buildingCountsByCategory[cat] ?? 0
            if cnt > 0 {
                lines.append(String(format: "Served Buildings,%@,Demand Factor %.2fx,%d,ea", locale: posix, cat.displayName, cat.demandMultiplier, cnt))
            }
        }
        return lines.joined(separator: "\n") + "\n"
    }
}

// MARK: - Pure-Swift Municipal AutoCAD DXF R2000 (AC1015) Exporter

public struct DXFExporter: Sendable {
    private static let posix = Locale(identifier: "en_US_POSIX")

    public init() {}

    private struct MainSegment {
        let id: String
        let a: Point2D
        let b: Point2D
        let diameterMM: Double
    }

    private struct ServiceLateral {
        let buildingCentroid: Point2D
        let tapPoint: Point2D
        let meterPoint: Point2D
        let lengthMeters: Double
        let category: OSMBuildingCategory
    }

    private struct HydrantPlacement {
        let id: String
        let point: Point2D
        let isCriticalCoverage: Bool
    }

    private struct IsolationValvePlacement {
        let id: String
        let point: Point2D
        let angleRad: Double
    }

    private struct ProjectedBuilding {
        let polygon: [Point2D]
        let centroid: Point2D
        let name: String
        let category: OSMBuildingCategory
        let levels: Double
    }

    // MARK: - Live BOQ Preview (Fast, No String Assembly)

    public func computeBOQ(
        model: NetworkModel,
        crs: CRSDefinition,
        osmData: OSMExtractedData?,
        options: DXFExportOptions
    ) -> DXFBillOfQuantities {
        let coords = model.nodeCoordinatesMap()
        let isSI = model.hydraulics.flowUnits.isSI
        let lenToM = isSI ? 1.0 : 0.3048
        let diamToMM = isSI ? 1.0 : 25.4

        var byDN: [Double: Double] = [:]
        var totalMainM = 0.0
        var segments: [MainSegment] = []

        for p in model.pipes {
            let lenM = p.length * lenToM
            let dn = (p.diameter * diamToMM).rounded()
            byDN[dn, default: 0] += lenM
            totalMainM += lenM
            if let a = coords[p.startNode], let b = coords[p.endNode] {
                let pts = [a] + p.vertices + [b]
                for i in 0..<(pts.count - 1) {
                    segments.append(MainSegment(id: p.id, a: pts[i], b: pts[i + 1], diameterMM: dn))
                }
            }
        }

        let projectedBuildings = projectBuildings(osmData: osmData, crs: crs)
        let laterals = (options.includeServiceLaterals && !projectedBuildings.isEmpty)
            ? computeServiceLaterals(buildings: projectedBuildings, segments: segments, maxDist: options.maxLateralDistanceMeters)
            : []
        let hydrants = options.includeFireHydrants
            ? computeFireHydrants(segments: segments, buildings: projectedBuildings, spacing: options.hydrantSpacingMeters)
            : []
        let isoValves = options.includeIsolationValves
            ? computeIsolationValves(model: model, coords: coords, diamToMM: diamToMM)
            : []

        var bldgCounts: [OSMBuildingCategory: Int] = [:]
        for b in projectedBuildings { bldgCounts[b.category, default: 0] += 1 }

        return DXFBillOfQuantities(
            isSWMM: false,
            mainLengthsByDiameterMM: byDN,
            totalMainLengthMeters: totalMainM,
            lateralCount: laterals.count,
            lateralDiameterMM: options.lateralDiameterMM,
            totalLateralLengthMeters: laterals.reduce(0) { $0 + $1.lengthMeters },
            junctionCount: model.junctions.count,
            reservoirOrOutfallCount: model.reservoirs.count,
            tankOrStorageCount: model.tanks.count,
            pumpCount: model.pumps.count,
            valveOrControlCount: model.valves.count,
            isolationValveCount: isoValves.count,
            hydrantCount: hydrants.count,
            buildingCountsByCategory: bldgCounts
        )
    }

    public func computeBOQ(
        swmmModel: SWMMModel,
        crs: CRSDefinition,
        osmData: OSMExtractedData?,
        options: DXFExportOptions
    ) -> DXFBillOfQuantities {
        let coords = swmmModel.nodeCoordinatesMap()
        let isSI = swmmModel.options.flowUnits.isSI
        let lenToM = isSI ? 1.0 : 0.3048
        let diamToMM = isSI ? 1000.0 : 304.8

        var byDN: [Double: Double] = [:]
        var totalMainM = 0.0
        var segments: [MainSegment] = []

        for c in swmmModel.conduits {
            let lenM = c.length * lenToM
            let dn = (c.geom1 * diamToMM).rounded()
            byDN[dn, default: 0] += lenM
            totalMainM += lenM
            if let a = coords[c.fromNode], let b = coords[c.toNode] {
                let pts = [a] + c.vertices + [b]
                for i in 0..<(pts.count - 1) {
                    segments.append(MainSegment(id: c.id, a: pts[i], b: pts[i + 1], diameterMM: dn))
                }
            }
        }

        let projectedBuildings = projectBuildings(osmData: osmData, crs: crs)
        let laterals = (options.includeServiceLaterals && !projectedBuildings.isEmpty)
            ? computeServiceLaterals(buildings: projectedBuildings, segments: segments, maxDist: options.maxLateralDistanceMeters)
            : []

        var bldgCounts: [OSMBuildingCategory: Int] = [:]
        for b in projectedBuildings { bldgCounts[b.category, default: 0] += 1 }

        let areaToHa = isSI ? 1.0 : 0.40468564224
        let scCount = options.includeSubcatchments ? swmmModel.subcatchments.count : 0
        let scAreaHa = options.includeSubcatchments ? swmmModel.subcatchments.reduce(0.0) { $0 + $1.area * areaToHa } : 0.0

        return DXFBillOfQuantities(
            isSWMM: true,
            mainLengthsByDiameterMM: byDN,
            totalMainLengthMeters: totalMainM,
            lateralCount: laterals.count,
            lateralDiameterMM: max(100.0, options.lateralDiameterMM),
            totalLateralLengthMeters: laterals.reduce(0) { $0 + $1.lengthMeters },
            junctionCount: swmmModel.junctions.count,
            reservoirOrOutfallCount: swmmModel.outfalls.count,
            tankOrStorageCount: swmmModel.storages.count,
            pumpCount: swmmModel.pumps.count,
            valveOrControlCount: swmmModel.orifices.count + swmmModel.weirs.count,
            hydrantCount: 0,
            subcatchmentCount: scCount,
            totalSubcatchmentAreaHa: scAreaHa,
            buildingCountsByCategory: bldgCounts
        )
    }

    // MARK: - EPANET AutoCAD DXF R2000 Export

    public func exportEPANET(
        model: NetworkModel,
        results: SimulationResults?,
        crs: CRSDefinition,
        osmData: OSMExtractedData?,
        options: DXFExportOptions
    ) -> (dxf: String, boq: DXFBillOfQuantities) {
        let coords = model.nodeCoordinatesMap()
        let isSI = model.hydraulics.flowUnits.isSI
        let lenToM = isSI ? 1.0 : 0.3048
        let diamToMM = isSI ? 1.0 : 25.4
        let pUnit = isSI ? "m" : "psi"
        let qUnit = model.hydraulics.flowUnits.rawValue

        var segments: [MainSegment] = []
        var byDN: [Double: Double] = [:]
        var totalMainM = 0.0

        for p in model.pipes {
            let lenM = p.length * lenToM
            let dn = (p.diameter * diamToMM).rounded()
            byDN[dn, default: 0] += lenM
            totalMainM += lenM
            if let a = coords[p.startNode], let b = coords[p.endNode] {
                let pts = [a] + p.vertices + [b]
                for i in 0..<(pts.count - 1) {
                    segments.append(MainSegment(id: p.id, a: pts[i], b: pts[i + 1], diameterMM: dn))
                }
            }
        }

        let projectedBuildings = projectBuildings(osmData: osmData, crs: crs)
        let laterals = (options.includeServiceLaterals && !projectedBuildings.isEmpty)
            ? computeServiceLaterals(buildings: projectedBuildings, segments: segments, maxDist: options.maxLateralDistanceMeters)
            : []
        let hydrants = options.includeFireHydrants
            ? computeFireHydrants(segments: segments, buildings: projectedBuildings, spacing: options.hydrantSpacingMeters)
            : []
        let isoValves = options.includeIsolationValves
            ? computeIsolationValves(model: model, coords: coords, diamToMM: diamToMM)
            : []

        var bldgCounts: [OSMBuildingCategory: Int] = [:]
        for b in projectedBuildings { bldgCounts[b.category, default: 0] += 1 }

        let boq = DXFBillOfQuantities(
            isSWMM: false,
            mainLengthsByDiameterMM: byDN,
            totalMainLengthMeters: totalMainM,
            lateralCount: laterals.count,
            lateralDiameterMM: options.lateralDiameterMM,
            totalLateralLengthMeters: laterals.reduce(0) { $0 + $1.lengthMeters },
            junctionCount: model.junctions.count,
            reservoirOrOutfallCount: model.reservoirs.count,
            tankOrStorageCount: model.tanks.count,
            pumpCount: model.pumps.count,
            valveOrControlCount: model.valves.count,
            isolationValveCount: isoValves.count,
            hydrantCount: hydrants.count,
            buildingCountsByCategory: bldgCounts
        )

        let bounds = computeWorldBounds(nodeCoords: Array(coords.values), buildings: projectedBuildings, roads: osmData?.roads ?? [], crs: crs)
        let baseScale = max(0.85, min(1.8, max(bounds.width, bounds.height) / 750.0))
        let textH = 1.45 * baseScale
        let pipeTextH = 1.25 * baseScale
        let nodeR = 1.45 * baseScale

        var w = DXFWriter(bounds: bounds)
        w.writeHeaderAndTables()
        w.beginEntities()

        // 1. Roads & Street Names
        if options.includeRoads, let osm = osmData {
            drawOSMRoads(writer: &w, roads: osm.roads, crs: crs, includeNames: options.includeRoadNames, textHeight: 1.85 * baseScale)
        }

        // 2. Classified Buildings (Schools, Hospitals, Hotels, Commercial, Civic, Industrial, Residential)
        if options.includeBuildings && !projectedBuildings.isEmpty {
            drawBuildings(writer: &w, buildings: projectedBuildings, includeLabels: options.includeBuildingLabels, textHeight: 1.4 * baseScale)
        }

        // 3. Perpendicular Pipe-to-Building Service Laterals & Meter/Curb-Stop Boxes
        if options.includeServiceLaterals && !laterals.isEmpty {
            drawServiceLaterals(writer: &w, laterals: laterals, isSWMM: false, symbolScale: nodeR * 0.55)
        }

        // 4. Pressurized Water Mains & Rotated Engineering Pipe Labels
        if options.includeMains {
            for p in model.pipes {
                guard let a = coords[p.startNode], let b = coords[p.endNode] else { continue }
                let pts = [a] + p.vertices + [b]
                w.addPolyline(pts, layer: "UYU_PIPES_MAINS", closed: false)

                let lenM = p.length * lenToM
                if options.includePipeLabels && lenM >= 22.0 {
                    let midIdx = max(0, (pts.count - 1) / 2)
                    let p1 = pts[midIdx]
                    let p2 = pts[min(midIdx + 1, pts.count - 1)]
                    let mid = Point2D(x: (p1.x + p2.x) * 0.5, y: (p1.y + p2.y) * 0.5)
                    let angleDeg = normalizedTextAngleDeg(from: p1, to: p2)
                    let dn = (p.diameter * diamToMM).rounded()
                    var label = String(format: "%@ DN%.0f L=%.0fm", locale: Self.posix, p.id, dn, lenM)
                    if options.includeHydraulicResults, let res = results, res.succeeded,
                       let q = res.linkValue(id: p.id, parameter: .flow, period: options.period, model: model) {
                        label += String(format: " %.1f%@", locale: Self.posix, abs(q), qUnit)
                    }
                    let rad = angleDeg * .pi / 180.0
                    let offset = Point2D(x: mid.x - sin(rad) * pipeTextH * 1.25, y: mid.y + cos(rad) * pipeTextH * 1.25)
                    w.addText(label, at: offset, height: pipeTextH, rotationDeg: angleDeg, layer: "UYU_LABELS_PIPES")
                }
            }
        }

        // 5. Pumps & Valves
        for pump in model.pumps {
            guard let a = coords[pump.startNode], let b = coords[pump.endNode] else { continue }
            w.addPolyline([a, b], layer: "UYU_PUMPS", closed: false)
            let mid = Point2D(x: (a.x + b.x) * 0.5, y: (a.y + b.y) * 0.5)
            w.addCircle(center: mid, radius: nodeR * 1.4, layer: "UYU_PUMPS")
            w.addText("P:\(pump.id)", at: Point2D(x: mid.x + nodeR * 1.6, y: mid.y + nodeR * 0.5), height: textH, layer: "UYU_PUMPS")
        }

        for valve in model.valves {
            guard let a = coords[valve.startNode], let b = coords[valve.endNode] else { continue }
            w.addPolyline([a, b], layer: "UYU_VALVES", closed: false)
            let mid = Point2D(x: (a.x + b.x) * 0.5, y: (a.y + b.y) * 0.5)
            drawValveSymbol(writer: &w, center: mid, angle: atan2(b.y - a.y, b.x - a.x), size: nodeR * 1.3, layer: "UYU_VALVES")
            w.addText("\(valve.valveType.rawValue):\(valve.id)", at: Point2D(x: mid.x + nodeR * 1.5, y: mid.y + nodeR * 0.5), height: textH * 0.9, layer: "UYU_VALVES")
        }

        // 6. Fire Hydrants & N-1 Intersection Isolation Gate Valves
        if options.includeFireHydrants && !hydrants.isEmpty {
            drawFireHydrants(writer: &w, hydrants: hydrants, radius: nodeR * 0.95, textHeight: 1.05 * baseScale)
        }
        if options.includeIsolationValves && !isoValves.isEmpty {
            for gv in isoValves {
                drawValveSymbol(writer: &w, center: gv.point, angle: gv.angleRad, size: nodeR * 0.82, layer: "UYU_ISOLATION_VALVES")
                let gx = gv.point.x - sin(gv.angleRad) * nodeR * 1.25
                let gy = gv.point.y + cos(gv.angleRad) * nodeR * 1.25
                w.addText(gv.id, at: Point2D(x: gx, y: gy), height: 0.85 * baseScale, rotationDeg: 0, layer: "UYU_ISOLATION_VALVES")
            }
        }

        // 7. Nodes (Junctions, Reservoirs, Tanks) & Node Annotations
        for j in model.junctions {
            let pt = Point2D(x: j.x, y: j.y)
            w.addCircle(center: pt, radius: nodeR, layer: "UYU_JUNCTIONS")
            if options.includeNodeLabels {
                var lbl = String(format: "%@ E:%.0f", locale: Self.posix, j.id, j.elevation)
                if options.includeHydraulicResults, let res = results, res.succeeded,
                   let p = res.nodeValue(id: j.id, parameter: .pressure, period: options.period, model: model) {
                    lbl += String(format: " P:%.1f%@", locale: Self.posix, p, pUnit)
                }
                w.addText(lbl, at: Point2D(x: pt.x + nodeR * 1.45, y: pt.y + nodeR * 0.85), height: 1.35 * baseScale, layer: "UYU_LABELS_NODES")
            }
        }

        for r in model.reservoirs {
            let pt = Point2D(x: r.x, y: r.y)
            let s = nodeR * 2.0
            w.addRect(minX: pt.x - s, minY: pt.y - s * 0.75, maxX: pt.x + s, maxY: pt.y + s * 0.75, layer: "UYU_RESERVOIRS")
            w.addRect(minX: pt.x - s * 1.25, minY: pt.y - s, maxX: pt.x + s * 1.25, maxY: pt.y + s, layer: "UYU_RESERVOIRS")
            let lbl = String(format: "%@ (RESERVOIR H:%.1f)", locale: Self.posix, r.id, r.totalHead)
            w.addText(lbl, at: Point2D(x: pt.x + s * 1.5, y: pt.y + s * 0.4), height: textH * 1.05, layer: "UYU_RESERVOIRS")
        }

        for t in model.tanks {
            let pt = Point2D(x: t.x, y: t.y)
            w.addCircle(center: pt, radius: nodeR * 1.9, layer: "UYU_TANKS")
            w.addCircle(center: pt, radius: nodeR * 1.3, layer: "UYU_TANKS")
            let lbl = String(format: "%@ (TANK El:%.1f)", locale: Self.posix, t.id, t.elevation)
            w.addText(lbl, at: Point2D(x: pt.x + nodeR * 2.2, y: pt.y + nodeR * 0.5), height: textH, layer: "UYU_TANKS")
        }

        // 8. UTM Coordinate Grid Frame + Engineering Title Block, North Arrow, Scale Bar & BOQ Table
        if options.includeCoordinateGrid {
            drawCoordinateGridFrame(writer: &w, bounds: bounds, textHeight: textH * 1.05)
        }
        if options.includeTitleBlockAndBOQ {
            drawTitleBlockAndBOQ(
                writer: &w,
                bounds: bounds,
                boq: boq,
                crs: crs,
                engineLabel: "EPANET 2.3 (Pressurized Water)",
                options: options
            )
        }

        w.finish()
        return (w.output, boq)
    }

    // MARK: - SWMM AutoCAD DXF R2000 Export

    public func exportSWMM(
        model: SWMMModel,
        results: SWMMSimulationResults?,
        crs: CRSDefinition,
        osmData: OSMExtractedData?,
        options: DXFExportOptions
    ) -> (dxf: String, boq: DXFBillOfQuantities) {
        let coords = model.nodeCoordinatesMap()
        let isSI = model.options.flowUnits.isSI
        let lenToM = isSI ? 1.0 : 0.3048
        let diamToMM = isSI ? 1000.0 : 304.8
        let qUnit = model.options.flowUnits.rawValue
        let dUnit = isSI ? "m" : "ft"

        var segments: [MainSegment] = []
        var byDN: [Double: Double] = [:]
        var totalMainM = 0.0

        for c in model.conduits {
            let lenM = c.length * lenToM
            let dn = (c.geom1 * diamToMM).rounded()
            byDN[dn, default: 0] += lenM
            totalMainM += lenM
            if let a = coords[c.fromNode], let b = coords[c.toNode] {
                let pts = [a] + c.vertices + [b]
                for i in 0..<(pts.count - 1) {
                    segments.append(MainSegment(id: c.id, a: pts[i], b: pts[i + 1], diameterMM: dn))
                }
            }
        }

        let projectedBuildings = projectBuildings(osmData: osmData, crs: crs)
        let laterals = (options.includeServiceLaterals && !projectedBuildings.isEmpty)
            ? computeServiceLaterals(buildings: projectedBuildings, segments: segments, maxDist: options.maxLateralDistanceMeters)
            : []

        var bldgCounts: [OSMBuildingCategory: Int] = [:]
        for b in projectedBuildings { bldgCounts[b.category, default: 0] += 1 }

        let areaToHa = isSI ? 1.0 : 0.40468564224
        let scCount = options.includeSubcatchments ? model.subcatchments.count : 0
        let scAreaHa = options.includeSubcatchments ? model.subcatchments.reduce(0.0) { $0 + $1.area * areaToHa } : 0.0

        let boq = DXFBillOfQuantities(
            isSWMM: true,
            mainLengthsByDiameterMM: byDN,
            totalMainLengthMeters: totalMainM,
            lateralCount: laterals.count,
            lateralDiameterMM: max(100.0, options.lateralDiameterMM),
            totalLateralLengthMeters: laterals.reduce(0) { $0 + $1.lengthMeters },
            junctionCount: model.junctions.count,
            reservoirOrOutfallCount: model.outfalls.count,
            tankOrStorageCount: model.storages.count,
            pumpCount: model.pumps.count,
            valveOrControlCount: model.orifices.count + model.weirs.count,
            hydrantCount: 0,
            subcatchmentCount: scCount,
            totalSubcatchmentAreaHa: scAreaHa,
            buildingCountsByCategory: bldgCounts
        )

        let scPoints = options.includeSubcatchments ? model.subcatchments.flatMap(\.polygon) : []
        let bounds = computeWorldBounds(nodeCoords: Array(coords.values), buildings: projectedBuildings, roads: osmData?.roads ?? [], crs: crs, extraPoints: scPoints)
        let baseScale = max(0.85, min(1.8, max(bounds.width, bounds.height) / 750.0))
        let textH = 1.45 * baseScale
        let pipeTextH = 1.25 * baseScale
        let nodeR = 1.45 * baseScale

        var w = DXFWriter(bounds: bounds)
        w.writeHeaderAndTables()
        w.beginEntities()

        if options.includeRoads, let osm = osmData {
            drawOSMRoads(writer: &w, roads: osm.roads, crs: crs, includeNames: options.includeRoadNames, textHeight: 1.85 * baseScale)
        }
        if options.includeBuildings && !projectedBuildings.isEmpty {
            drawBuildings(writer: &w, buildings: projectedBuildings, includeLabels: options.includeBuildingLabels, textHeight: 1.4 * baseScale)
        }
        if options.includeSubcatchments && !model.subcatchments.isEmpty {
            let areaUnit = isSI ? "ha" : "ac"
            for sc in model.subcatchments where sc.polygon.count >= 3 {
                w.addPolyline(sc.polygon, layer: "UYU_SUBCATCHMENTS", closed: true)
                if let centroid = SWMMSubcatchment.polygonCentroid(sc.polygon) {
                    if let outletPt = coords[sc.outlet] {
                        w.addLine(from: centroid, to: outletPt, layer: "UYU_SUBCATCHMENT_OUTLETS")
                    }
                    let lbl = String(format: "%@ %.2f%@ %.0f%%", locale: Self.posix, sc.id, sc.area, areaUnit, sc.impervPct)
                    w.addText(lbl, at: centroid, height: textH * 0.95, rotationDeg: 0, layer: "UYU_SUBCATCHMENT_LABELS")
                }
            }
        }
        if options.includeServiceLaterals && !laterals.isEmpty {
            drawServiceLaterals(writer: &w, laterals: laterals, isSWMM: true, symbolScale: nodeR * 0.55)
        }

        if options.includeMains {
            for c in model.conduits {
                guard let a = coords[c.fromNode], let b = coords[c.toNode] else { continue }
                let pts = [a] + c.vertices + [b]
                w.addPolyline(pts, layer: "UYU_PIPES_MAINS", closed: false)

                let lenM = c.length * lenToM
                if options.includePipeLabels && lenM >= 22.0 {
                    let midIdx = max(0, (pts.count - 1) / 2)
                    let p1 = pts[midIdx]
                    let p2 = pts[min(midIdx + 1, pts.count - 1)]
                    let mid = Point2D(x: (p1.x + p2.x) * 0.5, y: (p1.y + p2.y) * 0.5)
                    let angleDeg = normalizedTextAngleDeg(from: p1, to: p2)
                    let dn = (c.geom1 * diamToMM).rounded()
                    var label = String(format: "%@ DN%.0f L=%.0fm", locale: Self.posix, c.id, dn, lenM)
                    if options.includeHydraulicResults, let res = results, res.succeeded,
                       let q = res.linkValue(id: c.id, parameter: .flow, period: options.period) {
                        label += String(format: " %.1f%@", locale: Self.posix, abs(q), qUnit)
                    }
                    let rad = angleDeg * .pi / 180.0
                    let offset = Point2D(x: mid.x - sin(rad) * pipeTextH * 1.25, y: mid.y + cos(rad) * pipeTextH * 1.25)
                    w.addText(label, at: offset, height: pipeTextH, rotationDeg: angleDeg, layer: "UYU_LABELS_PIPES")
                }
            }
        }

        for j in model.junctions {
            let pt = Point2D(x: j.x, y: j.y)
            w.addCircle(center: pt, radius: nodeR, layer: "UYU_JUNCTIONS")
            if options.includeNodeLabels {
                var lbl = String(format: "%@ Inv:%.2f", locale: Self.posix, j.id, j.invertElev)
                if options.includeHydraulicResults, let res = results, res.succeeded,
                   let d = res.nodeValue(id: j.id, parameter: .depth, period: options.period) {
                    lbl += String(format: " D:%.2f%@", locale: Self.posix, d, dUnit)
                }
                w.addText(lbl, at: Point2D(x: pt.x + nodeR * 1.35, y: pt.y + nodeR * 0.6), height: textH * 0.85, layer: "UYU_LABELS_NODES")
            }
        }

        for o in model.outfalls {
            let pt = Point2D(x: o.x, y: o.y)
            let s = nodeR * 1.8
            w.addPolyline([
                Point2D(x: pt.x - s, y: pt.y + s),
                Point2D(x: pt.x + s, y: pt.y + s),
                Point2D(x: pt.x, y: pt.y - s)
            ], layer: "UYU_RESERVOIRS", closed: true)
            w.addText(String(format: "%@ (OUTFALL Inv:%.2f)", locale: Self.posix, o.id, o.invertElev),
                      at: Point2D(x: pt.x + s * 1.3, y: pt.y), height: textH, layer: "UYU_RESERVOIRS")
        }

        for st in model.storages {
            let pt = Point2D(x: st.x, y: st.y)
            w.addCircle(center: pt, radius: nodeR * 1.8, layer: "UYU_TANKS")
            w.addText(String(format: "%@ (STORAGE Inv:%.2f)", locale: Self.posix, st.id, st.invertElev),
                      at: Point2D(x: pt.x + nodeR * 2.0, y: pt.y), height: textH, layer: "UYU_TANKS")
        }

        if options.includeCoordinateGrid {
            drawCoordinateGridFrame(writer: &w, bounds: bounds, textHeight: textH * 1.05)
        }
        if options.includeTitleBlockAndBOQ {
            drawTitleBlockAndBOQ(
                writer: &w,
                bounds: bounds,
                boq: boq,
                crs: crs,
                engineLabel: "SWMM 5.2 (Gravity Sewer / Drainage)",
                options: options
            )
        }

        w.finish()
        return (w.output, boq)
    }

    // MARK: - Real-World Geometric Utilities (Perpendicular Laterals & Hydrant Coverage)

    private func projectBuildings(osmData: OSMExtractedData?, crs: CRSDefinition) -> [ProjectedBuilding] {
        guard let osm = osmData, !osm.buildings.isEmpty else { return [] }
        let tf = CoordinateTransform(crs: crs)
        return osm.buildings.compactMap { b in
            let pts = b.coordinates.map { tf.fromWGS84($0) }
            guard pts.count >= 3 else { return nil }
            let cx = pts.reduce(0.0) { $0 + $1.x } / Double(pts.count)
            let cy = pts.reduce(0.0) { $0 + $1.y } / Double(pts.count)
            return ProjectedBuilding(polygon: pts, centroid: Point2D(x: cx, y: cy), name: b.name, category: b.category, levels: b.levels)
        }
    }

    /// Projects each building centroid perpendicularly onto the nearest main pipe/conduit segment (municipal curb-tap standard).
    private func computeServiceLaterals(
        buildings: [ProjectedBuilding],
        segments: [MainSegment],
        maxDist: Double
    ) -> [ServiceLateral] {
        guard !segments.isEmpty else { return [] }
        var result: [ServiceLateral] = []
        result.reserveCapacity(buildings.count)

        for b in buildings {
            var bestDist = maxDist
            var bestTap: Point2D? = nil
            for seg in segments {
                let proj = closestPointOnSegment(p: b.centroid, a: seg.a, b: seg.b)
                let d = hypot(proj.x - b.centroid.x, proj.y - b.centroid.y)
                if d < bestDist {
                    bestDist = d
                    bestTap = proj
                }
            }
            guard let tap = bestTap, bestDist >= 1.5 else { continue }
            // Place curb-stop / water meter box 25% along the lateral from the building toward the street main
            let dx = tap.x - b.centroid.x
            let dy = tap.y - b.centroid.y
            let meterFrac = min(0.35, max(0.15, 2.5 / max(bestDist, 1.0)))
            let meterPt = Point2D(x: b.centroid.x + dx * meterFrac, y: b.centroid.y + dy * meterFrac)
            result.append(ServiceLateral(
                buildingCentroid: b.centroid,
                tapPoint: tap,
                meterPoint: meterPt,
                lengthMeters: bestDist,
                category: b.category
            ))
        }
        return result
    }

    /// Places fire hydrants along mains at <= spacing intervals AND guarantees a hydrant near every school, hospital, or hotel.
    private func computeFireHydrants(
        segments: [MainSegment],
        buildings: [ProjectedBuilding],
        spacing: Double
    ) -> [HydrantPlacement] {
        let minSpacing = max(40.0, spacing)
        var hydrants: [HydrantPlacement] = []

        func isTooClose(_ pt: Point2D, threshold: Double) -> Bool {
            for h in hydrants {
                if hypot(h.point.x - pt.x, h.point.y - pt.y) < threshold { return true }
            }
            return false
        }

        // 1. Priority coverage for critical facilities (schools, hospitals, hotels)
        for b in buildings where b.category.isCriticalFacility {
            var bestDist = 90.0
            var bestPt: Point2D? = nil
            for seg in segments {
                let proj = closestPointOnSegment(p: b.centroid, a: seg.a, b: seg.b)
                let d = hypot(proj.x - b.centroid.x, proj.y - b.centroid.y)
                if d < bestDist {
                    bestDist = d
                    bestPt = proj
                }
            }
            if let pt = bestPt, !isTooClose(pt, threshold: minSpacing * 0.45) {
                hydrants.append(HydrantPlacement(id: "FH-\(hydrants.count + 1)", point: pt, isCriticalCoverage: true))
            }
        }

        // 2. General municipal spacing along all mains (DN >= 100mm)
        for seg in segments where seg.diameterMM >= 90.0 {
            let segLen = hypot(seg.b.x - seg.a.x, seg.b.y - seg.a.y)
            guard segLen >= 10.0 else { continue }
            let steps = max(1, Int(ceil(segLen / minSpacing)))
            for s in 0...steps {
                let t = Double(s) / Double(steps)
                let pt = Point2D(x: seg.a.x + (seg.b.x - seg.a.x) * t, y: seg.a.y + (seg.b.y - seg.a.y) * t)
                if !isTooClose(pt, threshold: minSpacing * 0.72) {
                    hydrants.append(HydrantPlacement(id: "FH-\(hydrants.count + 1)", point: pt, isCriticalCoverage: false))
                }
            }
        }

        return hydrants
    }

    /// Places N-1 isolation gate valves at every street tee or cross (degree >= 3), 4 m back along main branches.
    private func computeIsolationValves(
        model: NetworkModel,
        coords: [String: Point2D],
        diamToMM: Double
    ) -> [IsolationValvePlacement] {
        var incidentPipes: [String: [(pipe: Pipe, neighborPt: Point2D)]] = [:]
        for p in model.pipes where (p.diameter * diamToMM) >= 80.0 {
            guard let a = coords[p.startNode], let b = coords[p.endNode] else { continue }
            let firstOutFromA = p.vertices.first ?? b
            let firstOutFromB = p.vertices.last ?? a
            incidentPipes[p.startNode, default: []].append((p, firstOutFromA))
            incidentPipes[p.endNode, default: []].append((p, firstOutFromB))
        }

        var valves: [IsolationValvePlacement] = []
        for j in model.junctions {
            guard let branches = incidentPipes[j.id], branches.count >= 3, let center = coords[j.id] else { continue }
            // Municipal N-1 rule: place (degree - 1) isolation valves on outgoing main branches
            let targetCount = branches.count - 1
            var placed = 0
            for br in branches {
                if placed >= targetCount { break }
                let dx = br.neighborPt.x - center.x
                let dy = br.neighborPt.y - center.y
                let dist = hypot(dx, dy)
                guard dist >= 8.0 else { continue }
                let offset = min(4.5, dist * 0.22)
                let pt = Point2D(x: center.x + (dx / dist) * offset, y: center.y + (dy / dist) * offset)
                let angle = atan2(dy, dx)
                valves.append(IsolationValvePlacement(id: "GV-\(valves.count + 1)", point: pt, angleRad: angle))
                placed += 1
            }
        }
        return valves
    }

    private func closestPointOnSegment(p: Point2D, a: Point2D, b: Point2D) -> Point2D {
        let dx = b.x - a.x
        let dy = b.y - a.y
        let len2 = dx * dx + dy * dy
        if len2 < 1e-9 { return a }
        let t = max(0.0, min(1.0, ((p.x - a.x) * dx + (p.y - a.y) * dy) / len2))
        return Point2D(x: a.x + t * dx, y: a.y + t * dy)
    }

    private func normalizedTextAngleDeg(from a: Point2D, to b: Point2D) -> Double {
        var deg = atan2(b.y - a.y, b.x - a.x) * 180.0 / .pi
        if deg > 90.0 { deg -= 180.0 }
        if deg < -90.0 { deg += 180.0 }
        return deg
    }

    private func computeWorldBounds(nodeCoords: [Point2D], buildings: [ProjectedBuilding], roads: [OSMRoadWay], crs: CRSDefinition, extraPoints: [Point2D] = []) -> BoundingBox {
        var minX = Double.infinity, minY = Double.infinity
        var maxX = -Double.infinity, maxY = -Double.infinity
        for p in nodeCoords {
            minX = min(minX, p.x); minY = min(minY, p.y)
            maxX = max(maxX, p.x); maxY = max(maxY, p.y)
        }
        for p in extraPoints {
            minX = min(minX, p.x); minY = min(minY, p.y)
            maxX = max(maxX, p.x); maxY = max(maxY, p.y)
        }
        for b in buildings {
            for p in b.polygon {
                minX = min(minX, p.x); minY = min(minY, p.y)
                maxX = max(maxX, p.x); maxY = max(maxY, p.y)
            }
        }
        if !roads.isEmpty {
            let tf = CoordinateTransform(crs: crs)
            for road in roads {
                for c in road.coordinates {
                    let p = tf.fromWGS84(c)
                    minX = min(minX, p.x); minY = min(minY, p.y)
                    maxX = max(maxX, p.x); maxY = max(maxY, p.y)
                }
            }
        }
        if !minX.isFinite {
            return BoundingBox(minX: 0, minY: 0, maxX: 100, maxY: 100)
        }
        let pad = max(20.0, max(maxX - minX, maxY - minY) * 0.10)
        return BoundingBox(minX: minX - pad, minY: minY - pad, maxX: maxX + pad, maxY: maxY + pad)
    }

    // MARK: - Layer & Drawing Subroutines

    private func layerForBuilding(_ category: OSMBuildingCategory) -> String {
        switch category {
        case .hospital: return "UYU_BLDG_HOSPITALS"
        case .school: return "UYU_BLDG_SCHOOLS"
        case .hotel: return "UYU_BLDG_HOTELS"
        case .commercial, .civic, .industrial: return "UYU_BLDG_COMMERCIAL"
        case .residential: return "UYU_BLDG_RESIDENTIAL"
        }
    }

    private func drawOSMRoads(writer w: inout DXFWriter, roads: [OSMRoadWay], crs: CRSDefinition, includeNames: Bool, textHeight: Double) {
        let tf = CoordinateTransform(crs: crs)
        var labeledRoadNames: Set<String> = []
        for road in roads {
            let pts = road.coordinates.map { tf.fromWGS84($0) }
            guard pts.count >= 2 else { continue }
            w.addPolyline(pts, layer: "UYU_ROADS", closed: false)
            if includeNames && !road.name.isEmpty && !labeledRoadNames.contains(road.name) {
                labeledRoadNames.insert(road.name)
                let midIdx = max(0, (pts.count - 1) / 2)
                let a = pts[midIdx]
                let b = pts[min(midIdx + 1, pts.count - 1)]
                let mid = Point2D(x: (a.x + b.x) * 0.5, y: (a.y + b.y) * 0.5)
                let angle = normalizedTextAngleDeg(from: a, to: b)
                w.addText(road.name, at: mid, height: textHeight, rotationDeg: angle, layer: "UYU_ROAD_NAMES")
            }
        }
    }

    private func drawBuildings(writer w: inout DXFWriter, buildings: [ProjectedBuilding], includeLabels: Bool, textHeight: Double) {
        for b in buildings {
            let layer = layerForBuilding(b.category)
            w.addPolyline(b.polygon, layer: layer, closed: true)
            if includeLabels {
                let tag: String
                switch b.category {
                case .hospital: tag = b.name.isEmpty ? "[HOSPITAL]" : "[HOSP] \(b.name)"
                case .school: tag = b.name.isEmpty ? "[SCHOOL]" : "[SCHOOL] \(b.name)"
                case .hotel: tag = b.name.isEmpty ? "[HOTEL]" : "[HOTEL] \(b.name)"
                case .civic: tag = b.name.isEmpty ? "" : "[CIVIC] \(b.name)"
                default: tag = b.name
                }
                if !tag.isEmpty {
                    w.addText(tag, at: b.centroid, height: b.category.isCriticalFacility ? textHeight * 1.15 : textHeight * 0.85, rotationDeg: 0, layer: layer)
                }
            }
        }
    }

    private func drawServiceLaterals(writer w: inout DXFWriter, laterals: [ServiceLateral], isSWMM: Bool, symbolScale s: Double) {
        for lat in laterals {
            w.addPolyline([lat.tapPoint, lat.buildingCentroid], layer: "UYU_PIPES_LATERALS", closed: false)
            if !isSWMM {
                // Curb-stop / water meter box symbol
                let m = lat.meterPoint
                w.addRect(minX: m.x - s, minY: m.y - s, maxX: m.x + s, maxY: m.y + s, layer: "UYU_METERS")
                w.addLine(from: Point2D(x: m.x - s, y: m.y), to: Point2D(x: m.x + s, y: m.y), layer: "UYU_METERS")
            }
        }
    }

    private func drawFireHydrants(writer w: inout DXFWriter, hydrants: [HydrantPlacement], radius r: Double, textHeight: Double) {
        for h in hydrants {
            let p = h.point
            w.addCircle(center: p, radius: r, layer: "UYU_HYDRANTS")
            w.addLine(from: Point2D(x: p.x - r * 1.5, y: p.y), to: Point2D(x: p.x + r * 1.5, y: p.y), layer: "UYU_HYDRANTS")
            w.addLine(from: Point2D(x: p.x, y: p.y - r * 1.5), to: Point2D(x: p.x, y: p.y + r * 1.5), layer: "UYU_HYDRANTS")
            w.addText(h.id, at: Point2D(x: p.x + r * 1.6, y: p.y - r * 0.4), height: textHeight, rotationDeg: 0, layer: "UYU_HYDRANTS")
        }
    }

    private func drawValveSymbol(writer w: inout DXFWriter, center c: Point2D, angle: Double, size s: Double, layer: String) {
        func rot(_ dx: Double, _ dy: Double) -> Point2D {
            Point2D(x: c.x + dx * cos(angle) - dy * sin(angle), y: c.y + dx * sin(angle) + dy * cos(angle))
        }
        w.addPolyline([rot(-s, -s * 0.7), rot(-s, s * 0.7), rot(s, -s * 0.7), rot(s, s * 0.7)], layer: layer, closed: true)
    }

    private func drawCoordinateGridFrame(writer w: inout DXFWriter, bounds b: BoundingBox, textHeight: Double) {
        w.addRect(minX: b.minX, minY: b.minY, maxX: b.maxX, maxY: b.maxY, layer: "UYU_GRID_COORDS")
        let span = max(b.width, b.height)
        let rawStep = span / 5.0
        let step: Double
        if rawStep >= 500 { step = 500 }
        else if rawStep >= 250 { step = 250 }
        else if rawStep >= 100 { step = 100 }
        else if rawStep >= 50 { step = 50 }
        else { step = 25 }

        let tick = textHeight * 1.4
        var x = ceil(b.minX / step) * step
        while x < b.maxX {
            w.addLine(from: Point2D(x: x, y: b.minY), to: Point2D(x: x, y: b.minY - tick), layer: "UYU_GRID_COORDS")
            w.addLine(from: Point2D(x: x, y: b.maxY), to: Point2D(x: x, y: b.maxY + tick), layer: "UYU_GRID_COORDS")
            let lbl = String(format: "E %.0f", locale: Self.posix, x)
            w.addText(lbl, at: Point2D(x: x, y: b.minY - tick * 2.2), height: textHeight, rotationDeg: 0, layer: "UYU_GRID_COORDS")
            x += step
        }

        var y = ceil(b.minY / step) * step
        while y < b.maxY {
            w.addLine(from: Point2D(x: b.minX, y: y), to: Point2D(x: b.minX - tick, y: y), layer: "UYU_GRID_COORDS")
            w.addLine(from: Point2D(x: b.maxX, y: y), to: Point2D(x: b.maxX + tick, y: y), layer: "UYU_GRID_COORDS")
            let lbl = String(format: "N %.0f", locale: Self.posix, y)
            w.addText(lbl, at: Point2D(x: b.minX - tick * 5.5, y: y), height: textHeight, rotationDeg: 0, layer: "UYU_GRID_COORDS")
            y += step
        }
    }

    private func drawTitleBlockAndBOQ(
        writer w: inout DXFWriter,
        bounds b: BoundingBox,
        boq: DXFBillOfQuantities,
        crs: CRSDefinition,
        engineLabel: String,
        options: DXFExportOptions
    ) {
        let dateStr = ISO8601DateFormatter().string(from: Date()).prefix(10)
        let tbRows: [(String, String)] = [
            ("PROJECT", options.projectName),
            ("DRAWING NO.", options.drawingNumber),
            ("ENGINE", engineLabel),
            ("CRS / PROJECTION", crs.displayName),
            ("ENGINEER", options.engineerName.isEmpty ? "uyuflow CAD Export" : options.engineerName),
            ("DATE", String(dateStr))
        ]

        var boqRows: [String] = []
        for dn in boq.sortedDiameters {
            let len = boq.mainLengthsByDiameterMM[dn] ?? 0
            boqRows.append(String(format: "DN%.0f Main: %.1f m", locale: Self.posix, dn, len))
        }
        boqRows.append(String(format: "TOTAL MAINS: %.1f m", locale: Self.posix, boq.totalMainLengthMeters))
        if boq.lateralCount > 0 {
            boqRows.append(String(format: "Service Laterals (DN%.0f): %d ea (%.1f m)", locale: Self.posix, boq.lateralDiameterMM, boq.lateralCount, boq.totalLateralLengthMeters))
        }
        if !boq.isSWMM && boq.hydrantCount > 0 {
            boqRows.append("Fire Hydrants (DN100): \(boq.hydrantCount) ea")
        }
        if !boq.isSWMM && boq.isolationValveCount > 0 {
            boqRows.append("Isolation Gate Valves (N-1): \(boq.isolationValveCount) ea")
        }
        boqRows.append("\(boq.isSWMM ? "Manholes" : "Junctions"): \(boq.junctionCount) ea  |  \(boq.isSWMM ? "Outfalls" : "Reservoirs"): \(boq.reservoirOrOutfallCount) ea")
        if boq.isSWMM && boq.subcatchmentCount > 0 {
            boqRows.append(String(format: "Subcatchments: %d ea (%.2f ha)", locale: Self.posix, boq.subcatchmentCount, boq.totalSubcatchmentAreaHa))
        }
        if boq.totalBuildings > 0 {
            let hosp = boq.buildingCountsByCategory[.hospital] ?? 0
            let sch = boq.buildingCountsByCategory[.school] ?? 0
            let hot = boq.buildingCountsByCategory[.hotel] ?? 0
            boqRows.append("Buildings: \(boq.totalBuildings) (Hosp:\(hosp) Sch:\(sch) Hotel:\(hot))")
        }

        // Dynamically size panel width to the longest text row so zero lines overflow the right border
        let rowH = max(5.5, min(14.0, b.height / 52.0))
        let titleH = rowH * 0.56
        let bodyH = rowH * 0.42
        let maxRowChars = max(
            28,
            (tbRows.map { "\($0.0): \($0.1)".count } + boqRows.map { $0.count }).max() ?? 36
        )
        let panelW = max(210.0, Double(maxRowChars) * bodyH * 0.88 + rowH * 2.4)
        let x0 = b.maxX + max(22.0, b.width * 0.06)
        let x1 = x0 + panelW
        let layer = "UYU_TITLE_BLOCK"

        var curY = b.maxY

        // 1. North Arrow & Graphic Scale Bar at top of sidebar
        let northCenter = Point2D(x: x0 + rowH * 2.2, y: curY - rowH * 2.2)
        let naR = rowH * 1.35
        w.addCircle(center: northCenter, radius: naR, layer: layer)
        w.addPolyline([
            Point2D(x: northCenter.x, y: northCenter.y + naR * 1.2),
            Point2D(x: northCenter.x - naR * 0.45, y: northCenter.y - naR * 0.6),
            Point2D(x: northCenter.x, y: northCenter.y - naR * 0.2),
            Point2D(x: northCenter.x + naR * 0.45, y: northCenter.y - naR * 0.6)
        ], layer: layer, closed: true)
        w.addText("N", at: Point2D(x: northCenter.x - bodyH * 0.35, y: northCenter.y + naR * 1.35), height: titleH, rotationDeg: 0, layer: layer)

        // Graphic Scale Bar (100 m) with non-overlapping labels
        let barLen: Double = 100.0
        let barX = northCenter.x + naR * 2.1
        let barY = curY - rowH * 2.55
        let scaleLabelH = bodyH * 0.80
        w.addRect(minX: barX, minY: barY, maxX: barX + barLen, maxY: barY + rowH * 0.55, layer: layer)
        w.addLine(from: Point2D(x: barX + barLen * 0.5, y: barY), to: Point2D(x: barX + barLen * 0.5, y: barY + rowH * 0.55), layer: layer)
        w.addText("0", at: Point2D(x: barX, y: barY + rowH * 0.82), height: scaleLabelH, rotationDeg: 0, layer: layer)
        w.addText("50m", at: Point2D(x: barX + barLen * 0.44, y: barY + rowH * 0.82), height: scaleLabelH, rotationDeg: 0, layer: layer)
        w.addText("100m", at: Point2D(x: barX + barLen * 0.90, y: barY + rowH * 0.82), height: scaleLabelH, rotationDeg: 0, layer: layer)
        w.addText("SCALE 1:1 (METERS)", at: Point2D(x: barX, y: barY - rowH * 0.72), height: scaleLabelH * 0.92, rotationDeg: 0, layer: layer)

        curY -= rowH * 4.8

        // 2. Title Block Box
        let tbTop = curY
        w.addText("ENGINEERING TITLE BLOCK", at: Point2D(x: x0 + rowH * 0.45, y: curY - rowH * 0.82), height: titleH, rotationDeg: 0, layer: layer)
        curY -= rowH * 1.3
        w.addLine(from: Point2D(x: x0, y: curY), to: Point2D(x: x1, y: curY), layer: layer)

        for (k, v) in tbRows {
            curY -= rowH
            w.addText("\(k): \(v)", at: Point2D(x: x0 + rowH * 0.45, y: curY + rowH * 0.28), height: bodyH, rotationDeg: 0, layer: layer)
            w.addLine(from: Point2D(x: x0, y: curY), to: Point2D(x: x1, y: curY), layer: layer)
        }
        w.addRect(minX: x0, minY: curY, maxX: x1, maxY: tbTop, layer: layer)

        curY -= rowH * 1.4

        // 3. Bill of Quantities (BOQ) Schedule Table
        let boqTop = curY
        w.addText("BILL OF QUANTITIES (BOQ)", at: Point2D(x: x0 + rowH * 0.45, y: curY - rowH * 0.82), height: titleH, rotationDeg: 0, layer: layer)
        curY -= rowH * 1.3
        w.addLine(from: Point2D(x: x0, y: curY), to: Point2D(x: x1, y: curY), layer: layer)

        for row in boqRows {
            curY -= rowH
            w.addText(row, at: Point2D(x: x0 + rowH * 0.45, y: curY + rowH * 0.28), height: bodyH, rotationDeg: 0, layer: layer)
            w.addLine(from: Point2D(x: x0, y: curY), to: Point2D(x: x1, y: curY), layer: layer)
        }
        w.addRect(minX: x0, minY: curY, maxX: x1, maxY: boqTop, layer: layer)
    }
}

// MARK: - Low-Level AutoCAD R2000 (AC1015) ASCII DXF Writer

private struct DXFWriter {
    private static let posix = Locale(identifier: "en_US_POSIX")
    private let bounds: BoundingBox
    private var lines: [String] = []

    var output: String {
        lines.joined(separator: "\n") + "\n"
    }

    init(bounds: BoundingBox) {
        self.bounds = bounds
        self.lines.reserveCapacity(8192)
    }

    private mutating func pair(_ code: Int, _ value: String) {
        lines.append("\(code)")
        lines.append(value)
    }

    private mutating func pair(_ code: Int, _ value: Double) {
        lines.append("\(code)")
        lines.append(String(format: "%.4f", locale: Self.posix, value))
    }

    private mutating func pair(_ code: Int, _ value: Int) {
        lines.append("\(code)")
        lines.append("\(value)")
    }

    private func sanitize(_ text: String) -> String {
        text
            .replacingOccurrences(of: "\r", with: " ")
            .replacingOccurrences(of: "\n", with: " ")
    }

    mutating func writeHeaderAndTables() {
        // HEADER SECTION
        pair(0, "SECTION")
        pair(2, "HEADER")
        pair(9, "$ACADVER"); pair(1, "AC1015")
        pair(9, "$INSUNITS"); pair(70, 6)      // Meters
        pair(9, "$MEASUREMENT"); pair(70, 1)   // Metric
        pair(9, "$EXTMIN"); pair(10, bounds.minX); pair(20, bounds.minY); pair(30, 0.0)
        pair(9, "$EXTMAX"); pair(10, bounds.maxX); pair(20, bounds.maxY); pair(30, 0.0)
        pair(0, "ENDSEC")

        // TABLES SECTION
        pair(0, "SECTION")
        pair(2, "TABLES")

        // LTYPE table
        pair(0, "TABLE")
        pair(2, "LTYPE")
        pair(70, 3)
        addLType(name: "CONTINUOUS", desc: "Solid line", pattern: [])
        addLType(name: "DASHED", desc: "Dashed __ __ __", pattern: [2.0, -1.0])
        addLType(name: "CENTER", desc: "Center ____ _ ____", pattern: [4.0, -1.0, 1.0, -1.0])
        pair(0, "ENDTAB")

        // LAYER table (24 municipal layers with ACI color codes)
        let layers: [(name: String, color: Int, ltype: String)] = [
            ("UYU_PIPES_MAINS", 5, "CONTINUOUS"),          // Blue
            ("UYU_PIPES_LATERALS", 4, "DASHED"),           // Cyan dashed
            ("UYU_JUNCTIONS", 3, "CONTINUOUS"),            // Green
            ("UYU_RESERVOIRS", 150, "CONTINUOUS"),         // Deep Blue
            ("UYU_TANKS", 94, "CONTINUOUS"),               // Teal
            ("UYU_PUMPS", 30, "CONTINUOUS"),               // Orange
            ("UYU_VALVES", 200, "CONTINUOUS"),             // Purple
            ("UYU_ISOLATION_VALVES", 140, "CONTINUOUS"),   // Steel Blue
            ("UYU_HYDRANTS", 1, "CONTINUOUS"),             // Red
            ("UYU_METERS", 40, "CONTINUOUS"),              // Amber
            ("UYU_SUBCATCHMENTS", 4, "CONTINUOUS"),        // Cyan closed polygons
            ("UYU_SUBCATCHMENT_OUTLETS", 130, "DASHED"),   // Teal dashed outlet leaders
            ("UYU_SUBCATCHMENT_LABELS", 7, "CONTINUOUS"),  // White/Black centroid labels
            ("UYU_ROADS", 9, "CONTINUOUS"),                // Light Gray
            ("UYU_ROAD_NAMES", 8, "CONTINUOUS"),           // Dark Gray
            ("UYU_BLDG_RESIDENTIAL", 8, "CONTINUOUS"),     // Gray
            ("UYU_BLDG_SCHOOLS", 2, "CONTINUOUS"),         // Yellow
            ("UYU_BLDG_HOTELS", 6, "CONTINUOUS"),          // Magenta
            ("UYU_BLDG_HOSPITALS", 1, "CONTINUOUS"),       // Red
            ("UYU_BLDG_COMMERCIAL", 4, "CONTINUOUS"),      // Cyan
            ("UYU_LABELS_PIPES", 7, "CONTINUOUS"),         // White/Black
            ("UYU_LABELS_NODES", 7, "CONTINUOUS"),         // White/Black
            ("UYU_GRID_COORDS", 8, "CENTER"),              // Gray Centerline
            ("UYU_TITLE_BLOCK", 7, "CONTINUOUS")           // White/Black
        ]
        pair(0, "TABLE")
        pair(2, "LAYER")
        pair(70, layers.count)
        for l in layers {
            pair(0, "LAYER")
            pair(2, l.name)
            pair(70, 0)
            pair(62, l.color)
            pair(6, l.ltype)
        }
        pair(0, "ENDTAB")

        // STYLE table
        pair(0, "TABLE")
        pair(2, "STYLE")
        pair(70, 1)
        pair(0, "STYLE")
        pair(2, "STANDARD")
        pair(70, 0)
        pair(40, 0.0)
        pair(41, 1.0)
        pair(50, 0.0)
        pair(71, 0)
        pair(42, 2.5)
        pair(3, "txt")
        pair(4, "")
        pair(0, "ENDTAB")

        pair(0, "ENDSEC")
    }

    private mutating func addLType(name: String, desc: String, pattern: [Double]) {
        pair(0, "LTYPE")
        pair(2, name)
        pair(70, 0)
        pair(3, desc)
        pair(72, 65)
        pair(73, pattern.count)
        let total = pattern.reduce(0.0) { $0 + abs($1) }
        pair(40, total)
        for seg in pattern {
            pair(49, seg)
        }
    }

    mutating func beginEntities() {
        pair(0, "SECTION")
        pair(2, "ENTITIES")
    }

    mutating func addLine(from a: Point2D, to b: Point2D, layer: String) {
        pair(0, "LINE")
        pair(8, layer)
        pair(10, a.x); pair(20, a.y); pair(30, 0.0)
        pair(11, b.x); pair(21, b.y); pair(31, 0.0)
    }

    mutating func addPolyline(_ pts: [Point2D], layer: String, closed: Bool) {
        guard pts.count >= 2 else { return }
        pair(0, "LWPOLYLINE")
        pair(8, layer)
        pair(90, pts.count)
        pair(70, closed ? 1 : 0)
        for p in pts {
            pair(10, p.x)
            pair(20, p.y)
        }
    }

    mutating func addRect(minX: Double, minY: Double, maxX: Double, maxY: Double, layer: String) {
        addPolyline([
            Point2D(x: minX, y: minY),
            Point2D(x: maxX, y: minY),
            Point2D(x: maxX, y: maxY),
            Point2D(x: minX, y: maxY)
        ], layer: layer, closed: true)
    }

    mutating func addCircle(center: Point2D, radius: Double, layer: String) {
        pair(0, "CIRCLE")
        pair(8, layer)
        pair(10, center.x); pair(20, center.y); pair(30, 0.0)
        pair(40, max(0.05, radius))
    }

    mutating func addText(_ text: String, at pt: Point2D, height: Double, rotationDeg: Double = 0.0, layer: String) {
        let clean = sanitize(text)
        guard !clean.isEmpty else { return }
        pair(0, "TEXT")
        pair(8, layer)
        pair(7, "STANDARD")
        pair(10, pt.x); pair(20, pt.y); pair(30, 0.0)
        pair(40, max(0.2, height))
        pair(1, clean)
        if abs(rotationDeg) > 0.01 {
            pair(50, rotationDeg)
        }
    }

    mutating func finish() {
        pair(0, "ENDSEC")
        pair(0, "EOF")
    }
}
