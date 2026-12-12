import Foundation
import SQLite3

/// Pure-Swift OGC GeoPackage 1.2 (.gpkg) importer for EPANET 2.3 and SWMM 5.2 networks.
/// Reads standard GPKG WKB Point, LineString, and Polygon geometries via macOS libsqlite3
/// and reconstructs either an EPANET NetworkModel or a SWMM SWMMModel (including subcatchments).
public struct GeoPackageImporter: Sendable {
    public init() {}

    public enum ImportError: Error, LocalizedError {
        case cannotOpenDatabase(String)
        case noFeatureLayersFound
        case sqlError(String)

        public var errorDescription: String? {
            switch self {
            case .cannotOpenDatabase(let msg): return "Could not open GeoPackage: \(msg)"
            case .noFeatureLayersFound: return "No readable feature layers (nodes/links) found in GeoPackage."
            case .sqlError(let msg): return "GeoPackage SQL error: \(msg)"
            }
        }
    }

    public enum ImportedNetwork: Sendable {
        case epanet(NetworkModel)
        case swmm(SWMMModel)
    }

    public struct ImportResult: Sendable {
        public let network: ImportedNetwork
        public let nodeCount: Int
        public let linkCount: Int
        public let subcatchmentCount: Int
        public let summary: String
    }

    public func importGeoPackage(from url: URL, targetCRS: CRSDefinition = .wgs84) throws -> ImportResult {
        var db: OpaquePointer?
        guard sqlite3_open_v2(url.path, &db, SQLITE_OPEN_READONLY, nil) == SQLITE_OK, let handle = db else {
            let msg = db.flatMap { String(cString: sqlite3_errmsg($0)) } ?? "Failed to open SQLite database"
            if let db { sqlite3_close(db) }
            throw ImportError.cannotOpenDatabase(msg)
        }
        defer { sqlite3_close(handle) }

        let tables = listFeatureTables(db: handle)
        guard !tables.isEmpty else { throw ImportError.noFeatureLayersFound }

        let nodeTable = tables.first { $0.lowercased().contains("node") }
        let linkTable = tables.first { $0.lowercased().contains("link") || $0.lowercased().contains("pipe") || $0.lowercased().contains("conduit") }
        let subTable = tables.first { $0.lowercased().contains("subcatchment") || $0.lowercased().contains("catchment") }

        let nodeCols = nodeTable.map { tableColumns(db: handle, table: $0) } ?? Set<String>()
        let linkCols = linkTable.map { tableColumns(db: handle, table: $0) } ?? Set<String>()

        let isSWMM = subTable != nil || nodeCols.contains("invert_elev") || linkCols.contains("from_node")
        let tf = CoordinateTransform(crs: targetCRS)

        if isSWMM {
            var model = SWMMModel()
            model.title = ["Imported from GeoPackage: \(url.lastPathComponent)"]
            model.options.flowUnits = .lps
            model.options.routingModel = .dynwave

            if let nt = nodeTable {
                try readSWMMNodes(db: handle, table: nt, cols: nodeCols, tf: tf, into: &model)
            }
            if let lt = linkTable {
                try readSWMMLinks(db: handle, table: lt, cols: linkCols, tf: tf, into: &model)
            }
            if let st = subTable {
                let subCols = tableColumns(db: handle, table: st)
                try readSWMMSubcatchments(db: handle, table: st, cols: subCols, tf: tf, into: &model)
            }
            let nCount = model.allNodeIDs.count
            let lCount = model.allLinkIDs.count
            let sCount = model.subcatchments.count
            return ImportResult(
                network: .swmm(model),
                nodeCount: nCount,
                linkCount: lCount,
                subcatchmentCount: sCount,
                summary: "Imported SWMM GeoPackage: \(nCount) nodes, \(lCount) links, \(sCount) subcatchments"
            )
        } else {
            var model = NetworkModel()
            model.title = ["Imported from GeoPackage: \(url.lastPathComponent)"]
            model.hydraulics.flowUnits = .lps
            model.hydraulics.headlossFormula = .hw

            if let nt = nodeTable {
                try readEPANETNodes(db: handle, table: nt, cols: nodeCols, tf: tf, into: &model)
            }
            if let lt = linkTable {
                try readEPANETLinks(db: handle, table: lt, cols: linkCols, tf: tf, into: &model)
            }
            let nCount = model.allNodeIDs.count
            let lCount = model.allLinkIDs.count
            return ImportResult(
                network: .epanet(model),
                nodeCount: nCount,
                linkCount: lCount,
                subcatchmentCount: 0,
                summary: "Imported EPANET GeoPackage: \(nCount) nodes, \(lCount) links"
            )
        }
    }

    // MARK: - EPANET Readers

    private func readEPANETNodes(db: OpaquePointer, table: String, cols: Set<String>, tf: CoordinateTransform, into model: inout NetworkModel) throws {
        let geomCol = geometryColumn(db: db, table: table)
        let sql = "SELECT * FROM \"\(table)\";"
        var stmt: OpaquePointer?
        guard sqlite3_prepare_v2(db, sql, -1, &stmt, nil) == SQLITE_OK else {
            throw ImportError.sqlError(String(cString: sqlite3_errmsg(db)))
        }
        defer { sqlite3_finalize(stmt) }
        let idxMap = columnIndexMap(stmt)
        var counter = 0
        while sqlite3_step(stmt) == SQLITE_ROW {
            counter += 1
            guard let geomData = readBlob(stmt, idxMap[geomCol]),
                  let ptGeo = decodeGPKGPoint(geomData) else { continue }
            let pt = tf.fromWGS84(ptGeo)
            let id = readText(stmt, idxMap["id"]) ?? readText(stmt, idxMap["name"]) ?? "N-\(counter)"
            let kind = (readText(stmt, idxMap["kind"]) ?? "Junction").lowercased()
            let elev = readDouble(stmt, idxMap["elevation"]) ?? 0.0
            let demand = readDouble(stmt, idxMap["base_demand"]) ?? 0.0

            if kind.contains("reservoir") {
                model.reservoirs.append(Reservoir(id: id, x: pt.x, y: pt.y, totalHead: elev))
            } else if kind.contains("tank") {
                model.tanks.append(Tank(id: id, x: pt.x, y: pt.y, elevation: elev))
            } else {
                model.junctions.append(Junction(id: id, x: pt.x, y: pt.y, elevation: elev, baseDemand: demand))
            }
        }
    }

    private func readEPANETLinks(db: OpaquePointer, table: String, cols: Set<String>, tf: CoordinateTransform, into model: inout NetworkModel) throws {
        let geomCol = geometryColumn(db: db, table: table)
        let sql = "SELECT * FROM \"\(table)\";"
        var stmt: OpaquePointer?
        guard sqlite3_prepare_v2(db, sql, -1, &stmt, nil) == SQLITE_OK else {
            throw ImportError.sqlError(String(cString: sqlite3_errmsg(db)))
        }
        defer { sqlite3_finalize(stmt) }
        let idxMap = columnIndexMap(stmt)
        var counter = 0
        while sqlite3_step(stmt) == SQLITE_ROW {
            counter += 1
            let id = readText(stmt, idxMap["id"]) ?? readText(stmt, idxMap["name"]) ?? "L-\(counter)"
            let kind = (readText(stmt, idxMap["kind"]) ?? "Pipe").lowercased()
            let start = readText(stmt, idxMap["start_node"]) ?? ""
            let end = readText(stmt, idxMap["end_node"]) ?? ""
            guard !start.isEmpty, !end.isEmpty else { continue }

            var vertices: [Point2D] = []
            if let geomData = readBlob(stmt, idxMap[geomCol]),
               let line = decodeGPKGLineString(geomData), line.count > 2 {
                vertices = line.dropFirst().dropLast().map { tf.fromWGS84($0) }
            }
            let length = max(1.0, readDouble(stmt, idxMap["length"]) ?? 100.0)
            let diameter = max(1.0, readDouble(stmt, idxMap["diameter"]) ?? 150.0)
            let roughness = max(0.0001, readDouble(stmt, idxMap["roughness"]) ?? 130.0)

            if kind.contains("pump") {
                model.pumps.append(Pump(id: id, startNode: start, endNode: end, vertices: vertices, power: 10.0))
            } else if kind.contains("valve") {
                let vType: ValveType = {
                    for vt in ValveType.allCases where kind.contains(vt.rawValue.lowercased()) { return vt }
                    return .prv
                }()
                model.valves.append(Valve(id: id, startNode: start, endNode: end, vertices: vertices, diameter: diameter, valveType: vType, setting: "40"))
            } else {
                model.pipes.append(Pipe(id: id, startNode: start, endNode: end, vertices: vertices, length: length, diameter: diameter, roughness: roughness))
            }
        }
    }

    // MARK: - SWMM Readers

    private func readSWMMNodes(db: OpaquePointer, table: String, cols: Set<String>, tf: CoordinateTransform, into model: inout SWMMModel) throws {
        let geomCol = geometryColumn(db: db, table: table)
        let sql = "SELECT * FROM \"\(table)\";"
        var stmt: OpaquePointer?
        guard sqlite3_prepare_v2(db, sql, -1, &stmt, nil) == SQLITE_OK else {
            throw ImportError.sqlError(String(cString: sqlite3_errmsg(db)))
        }
        defer { sqlite3_finalize(stmt) }
        let idxMap = columnIndexMap(stmt)
        var counter = 0
        while sqlite3_step(stmt) == SQLITE_ROW {
            counter += 1
            guard let geomData = readBlob(stmt, idxMap[geomCol]),
                  let ptGeo = decodeGPKGPoint(geomData) else { continue }
            let pt = tf.fromWGS84(ptGeo)
            let id = readText(stmt, idxMap["id"]) ?? readText(stmt, idxMap["name"]) ?? "MH-\(counter)"
            let kind = (readText(stmt, idxMap["kind"]) ?? "Manhole").lowercased()
            let inv = readDouble(stmt, idxMap["invert_elev"]) ?? 100.0
            let maxD = readDouble(stmt, idxMap["max_depth"]) ?? 3.0
            let ground = readDouble(stmt, idxMap["ground_elev"])

            if kind.contains("outfall") {
                model.outfalls.append(SWMMOutfall(id: id, x: pt.x, y: pt.y, invertElev: inv, groundRaw: ground, groundDesign: ground))
            } else if kind.contains("storage") {
                model.storages.append(SWMMStorage(id: id, x: pt.x, y: pt.y, invertElev: inv, maxDepth: maxD, groundRaw: ground, groundDesign: ground))
            } else {
                model.junctions.append(SWMMJunction(id: id, x: pt.x, y: pt.y, invertElev: inv, maxDepth: maxD, groundRaw: ground, groundDesign: ground))
            }
        }
    }

    private func readSWMMLinks(db: OpaquePointer, table: String, cols: Set<String>, tf: CoordinateTransform, into model: inout SWMMModel) throws {
        let geomCol = geometryColumn(db: db, table: table)
        let sql = "SELECT * FROM \"\(table)\";"
        var stmt: OpaquePointer?
        guard sqlite3_prepare_v2(db, sql, -1, &stmt, nil) == SQLITE_OK else {
            throw ImportError.sqlError(String(cString: sqlite3_errmsg(db)))
        }
        defer { sqlite3_finalize(stmt) }
        let idxMap = columnIndexMap(stmt)
        var counter = 0
        while sqlite3_step(stmt) == SQLITE_ROW {
            counter += 1
            let id = readText(stmt, idxMap["id"]) ?? readText(stmt, idxMap["name"]) ?? "C-\(counter)"
            let kind = (readText(stmt, idxMap["kind"]) ?? "Conduit").lowercased()
            let from = readText(stmt, idxMap["from_node"]) ?? readText(stmt, idxMap["start_node"]) ?? ""
            let to = readText(stmt, idxMap["to_node"]) ?? readText(stmt, idxMap["end_node"]) ?? ""
            guard !from.isEmpty, !to.isEmpty else { continue }

            var vertices: [Point2D] = []
            if let geomData = readBlob(stmt, idxMap[geomCol]),
               let line = decodeGPKGLineString(geomData), line.count > 2 {
                vertices = line.dropFirst().dropLast().map { tf.fromWGS84($0) }
            }
            let length = max(1.0, readDouble(stmt, idxMap["length"]) ?? 50.0)
            let diam = max(0.05, readDouble(stmt, idxMap["diameter"]) ?? 0.3)
            let rough = max(0.005, readDouble(stmt, idxMap["roughness"]) ?? 0.013)

            if kind.contains("pump") {
                model.pumps.append(SWMMPump(id: id, fromNode: from, toNode: to))
            } else if kind.contains("orifice") {
                model.orifices.append(SWMMOrifice(id: id, fromNode: from, toNode: to, dischargeCoeff: rough, geom1: diam))
            } else if kind.contains("weir") {
                model.weirs.append(SWMMWeir(id: id, fromNode: from, toNode: to, dischargeCoeff: rough, geom1: diam))
            } else {
                model.conduits.append(SWMMConduit(id: id, fromNode: from, toNode: to, vertices: vertices, length: length, roughness: rough, geom1: diam))
            }
        }
    }

    private func readSWMMSubcatchments(db: OpaquePointer, table: String, cols: Set<String>, tf: CoordinateTransform, into model: inout SWMMModel) throws {
        let geomCol = geometryColumn(db: db, table: table)
        let sql = "SELECT * FROM \"\(table)\";"
        var stmt: OpaquePointer?
        guard sqlite3_prepare_v2(db, sql, -1, &stmt, nil) == SQLITE_OK else {
            throw ImportError.sqlError(String(cString: sqlite3_errmsg(db)))
        }
        defer { sqlite3_finalize(stmt) }
        let idxMap = columnIndexMap(stmt)
        var counter = 0
        var createdRG: String? = nil
        while sqlite3_step(stmt) == SQLITE_ROW {
            counter += 1
            guard let geomData = readBlob(stmt, idxMap[geomCol]),
                  let ringGeo = decodeGPKGPolygon(geomData), ringGeo.count >= 3 else { continue }
            var poly = ringGeo.map { tf.fromWGS84($0) }
            if poly.count >= 4, let first = poly.first, let last = poly.last,
               hypot(first.x - last.x, first.y - last.y) < 1e-6 {
                poly.removeLast()
            }
            let id = readText(stmt, idxMap["id"]) ?? readText(stmt, idxMap["name"]) ?? "SC-\(counter)"
            let outlet = readText(stmt, idxMap["outlet"]) ?? model.allNodeIDs.first ?? ""
            var rg = readText(stmt, idxMap["rain_gage"]) ?? ""
            if rg.isEmpty || !model.rainGages.contains(where: { $0.id == rg }) {
                if createdRG == nil { createdRG = model.ensureDefaultRainGage() }
                rg = createdRG ?? "RG-1"
            }
            let area = readDouble(stmt, idxMap["area"]) ?? SWMMSubcatchment.computedArea(polygon: poly, isSI: model.options.flowUnits.isSI, crs: tf.crs)
            let imperv = readDouble(stmt, idxMap["imperv_pct"]) ?? 60.0
            let width = readDouble(stmt, idxMap["width"]) ?? SWMMSubcatchment.suggestedWidth(areaInModelUnits: area, isSI: model.options.flowUnits.isSI)
            let slope = readDouble(stmt, idxMap["slope_pct"]) ?? 2.0

            model.subcatchments.append(SWMMSubcatchment(
                id: id,
                rainGage: rg,
                outlet: outlet,
                area: area,
                impervPct: imperv,
                width: width,
                slopePct: slope,
                polygon: poly
            ))
        }
    }

    // MARK: - SQLite Introspection Helpers

    private func listFeatureTables(db: OpaquePointer) -> [String] {
        var tables: [String] = []
        var stmt: OpaquePointer?
        if sqlite3_prepare_v2(db, "SELECT table_name FROM gpkg_contents WHERE data_type = 'features';", -1, &stmt, nil) == SQLITE_OK {
            while sqlite3_step(stmt) == SQLITE_ROW {
                if let c = sqlite3_column_text(stmt, 0) {
                    tables.append(String(cString: c))
                }
            }
        }
        sqlite3_finalize(stmt)
        return tables
    }

    private func geometryColumn(db: OpaquePointer, table: String) -> String {
        var stmt: OpaquePointer?
        defer { sqlite3_finalize(stmt) }
        if sqlite3_prepare_v2(db, "SELECT column_name FROM gpkg_geometry_columns WHERE table_name = ? LIMIT 1;", -1, &stmt, nil) == SQLITE_OK {
            let transient = unsafeBitCast(-1, to: sqlite3_destructor_type.self)
            sqlite3_bind_text(stmt, 1, table, -1, transient)
            if sqlite3_step(stmt) == SQLITE_ROW, let c = sqlite3_column_text(stmt, 0) {
                return String(cString: c).lowercased()
            }
        }
        return "geom"
    }

    private func tableColumns(db: OpaquePointer, table: String) -> Set<String> {
        var cols = Set<String>()
        var stmt: OpaquePointer?
        if sqlite3_prepare_v2(db, "PRAGMA table_info(\"\(table)\");", -1, &stmt, nil) == SQLITE_OK {
            while sqlite3_step(stmt) == SQLITE_ROW {
                if let c = sqlite3_column_text(stmt, 1) {
                    cols.insert(String(cString: c).lowercased())
                }
            }
        }
        sqlite3_finalize(stmt)
        return cols
    }

    private func columnIndexMap(_ stmt: OpaquePointer?) -> [String: Int32] {
        var map: [String: Int32] = [:]
        let count = sqlite3_column_count(stmt)
        for i in 0..<count {
            if let name = sqlite3_column_name(stmt, i) {
                map[String(cString: name).lowercased()] = i
            }
        }
        return map
    }

    private func readText(_ stmt: OpaquePointer?, _ idx: Int32?) -> String? {
        guard let idx, sqlite3_column_type(stmt, idx) != SQLITE_NULL,
              let c = sqlite3_column_text(stmt, idx) else { return nil }
        return String(cString: c)
    }

    private func readDouble(_ stmt: OpaquePointer?, _ idx: Int32?) -> Double? {
        guard let idx, sqlite3_column_type(stmt, idx) != SQLITE_NULL else { return nil }
        return sqlite3_column_double(stmt, idx)
    }

    private func readBlob(_ stmt: OpaquePointer?, _ idx: Int32?) -> Data? {
        guard let idx, sqlite3_column_type(stmt, idx) == SQLITE_BLOB,
              let ptr = sqlite3_column_blob(stmt, idx) else { return nil }
        let len = Int(sqlite3_column_bytes(stmt, idx))
        guard len > 0 else { return nil }
        return Data(bytes: ptr, count: len)
    }

    // MARK: - GPKG WKB Decoders

    private func wkbOffset(in data: Data) -> Int? {
        guard data.count >= 8, data[0] == 0x47, data[1] == 0x50 else { return nil }
        let flags = data[3]
        let envCode = (flags >> 1) & 0x07
        let envBytes: Int
        switch envCode {
        case 0: envBytes = 0
        case 1: envBytes = 32
        case 2, 3: envBytes = 48
        case 4: envBytes = 64
        default: return nil
        }
        let off = 8 + envBytes
        return off < data.count ? off : nil
    }

    private func readUInt32(_ data: Data, offset: inout Int, littleEndian: Bool) -> UInt32? {
        guard offset + 4 <= data.count else { return nil }
        var raw: UInt32 = 0
        _ = withUnsafeMutableBytes(of: &raw) { data.copyBytes(to: $0, from: offset..<(offset + 4)) }
        offset += 4
        return littleEndian ? UInt32(littleEndian: raw) : UInt32(bigEndian: raw)
    }

    private func readDoubleVal(_ data: Data, offset: inout Int, littleEndian: Bool) -> Double? {
        guard offset + 8 <= data.count else { return nil }
        var bits: UInt64 = 0
        _ = withUnsafeMutableBytes(of: &bits) { data.copyBytes(to: $0, from: offset..<(offset + 8)) }
        offset += 8
        let ordered = littleEndian ? UInt64(littleEndian: bits) : UInt64(bigEndian: bits)
        return Double(bitPattern: ordered)
    }

    private func decodeGPKGPoint(_ data: Data) -> GeoCoordinate? {
        guard var off = wkbOffset(in: data), off + 1 <= data.count else { return nil }
        let le = (data[off] == 1); off += 1
        guard let gType = readUInt32(data, offset: &off, littleEndian: le), (gType & 0xFF) == 1 else { return nil }
        guard let lon = readDoubleVal(data, offset: &off, littleEndian: le),
              let lat = readDoubleVal(data, offset: &off, littleEndian: le) else { return nil }
        return GeoCoordinate(latitude: lat, longitude: lon)
    }

    private func decodeGPKGLineString(_ data: Data) -> [GeoCoordinate]? {
        guard var off = wkbOffset(in: data), off + 1 <= data.count else { return nil }
        let le = (data[off] == 1); off += 1
        guard let gType = readUInt32(data, offset: &off, littleEndian: le) else { return nil }
        let baseType = gType & 0xFF
        if baseType == 5 { // MultiLineString -> read first LineString
            guard let nGeoms = readUInt32(data, offset: &off, littleEndian: le), nGeoms >= 1, off + 1 <= data.count else { return nil }
            let subLE = (data[off] == 1); off += 1
            guard let subType = readUInt32(data, offset: &off, littleEndian: subLE), (subType & 0xFF) == 2 else { return nil }
            return readPointList(data, offset: &off, littleEndian: subLE)
        }
        guard baseType == 2 else { return nil }
        return readPointList(data, offset: &off, littleEndian: le)
    }

    private func decodeGPKGPolygon(_ data: Data) -> [GeoCoordinate]? {
        guard var off = wkbOffset(in: data), off + 1 <= data.count else { return nil }
        let le = (data[off] == 1); off += 1
        guard let gType = readUInt32(data, offset: &off, littleEndian: le) else { return nil }
        let baseType = gType & 0xFF
        if baseType == 6 { // MultiPolygon -> read first Polygon outer ring
            guard let nGeoms = readUInt32(data, offset: &off, littleEndian: le), nGeoms >= 1, off + 1 <= data.count else { return nil }
            let subLE = (data[off] == 1); off += 1
            guard let subType = readUInt32(data, offset: &off, littleEndian: subLE), (subType & 0xFF) == 3,
                  let nRings = readUInt32(data, offset: &off, littleEndian: subLE), nRings >= 1 else { return nil }
            return readPointList(data, offset: &off, littleEndian: subLE)
        }
        guard baseType == 3,
              let nRings = readUInt32(data, offset: &off, littleEndian: le), nRings >= 1 else { return nil }
        return readPointList(data, offset: &off, littleEndian: le)
    }

    private func readPointList(_ data: Data, offset: inout Int, littleEndian: Bool) -> [GeoCoordinate]? {
        guard let nPts = readUInt32(data, offset: &offset, littleEndian: littleEndian), nPts > 0, nPts < 1_000_000 else { return nil }
        var pts: [GeoCoordinate] = []
        pts.reserveCapacity(Int(nPts))
        for _ in 0..<nPts {
            guard let lon = readDoubleVal(data, offset: &offset, littleEndian: littleEndian),
                  let lat = readDoubleVal(data, offset: &offset, littleEndian: littleEndian) else { return nil }
            pts.append(GeoCoordinate(latitude: lat, longitude: lon))
        }
        return pts
    }
}
