import Foundation
import SQLite3

/// Pure-Swift OGC GeoPackage 1.2 (.gpkg) exporter for EPANET 2.3 and SWMM 5.2 networks.
/// Uses macOS system libsqlite3 with zero external dependencies and writes standard
/// GeoPackage Binary (GPKG WKB) Point, LineString, and Polygon geometries in EPSG:4326 (WGS84).
public struct GeoPackageExporter: Sendable {
    public init() {}

    public enum ExportError: Error, LocalizedError {
        case cannotOpenDatabase(String)
        case sqlError(String)

        public var errorDescription: String? {
            switch self {
            case .cannotOpenDatabase(let msg): return "Failed to create GeoPackage database: \(msg)"
            case .sqlError(let msg): return "GeoPackage SQL error: \(msg)"
            }
        }
    }

    // MARK: - EPANET 2.3 Export

    public func exportEPANET(
        model: NetworkModel,
        results: SimulationResults?,
        crs: CRSDefinition,
        period: Int = 0,
        to url: URL
    ) throws {
        try prepareFreshDatabase(at: url) { db in
            try initGeoPackageCoreTables(db: db)

            try exec(db, """
                CREATE TABLE nodes (
                    fid INTEGER PRIMARY KEY AUTOINCREMENT,
                    geom BLOB,
                    id TEXT NOT NULL,
                    kind TEXT NOT NULL,
                    elevation REAL,
                    base_demand REAL,
                    pressure REAL,
                    head REAL,
                    demand REAL
                );
                CREATE TABLE links (
                    fid INTEGER PRIMARY KEY AUTOINCREMENT,
                    geom BLOB,
                    id TEXT NOT NULL,
                    kind TEXT NOT NULL,
                    start_node TEXT,
                    end_node TEXT,
                    length REAL,
                    diameter REAL,
                    roughness REAL,
                    flow REAL,
                    velocity REAL,
                    unit_headloss REAL
                );
                """)

            let tf = CoordinateTransform(crs: crs)
            let coords = model.nodeCoordinatesMap()
            var nodeBounds = BBox()
            var linkBounds = BBox()

            try exec(db, "BEGIN TRANSACTION;")

            let insertNodeSQL = "INSERT INTO nodes (geom, id, kind, elevation, base_demand, pressure, head, demand) VALUES (?, ?, ?, ?, ?, ?, ?, ?);"
            var stmt: OpaquePointer?
            guard sqlite3_prepare_v2(db, insertNodeSQL, -1, &stmt, nil) == SQLITE_OK else {
                throw ExportError.sqlError(lastError(db))
            }
            defer { sqlite3_finalize(stmt) }

            func insertNode(id: String, kind: String, pt: Point2D, elev: Double, baseDemand: Double) throws {
                let g = tf.toWGS84(pt)
                guard g.latitude.isFinite, g.longitude.isFinite else { return }
                nodeBounds.include(lon: g.longitude, lat: g.latitude)
                let blob = makeGPKGPoint(lon: g.longitude, lat: g.latitude)
                sqlite3_reset(stmt)
                sqlite3_clear_bindings(stmt)
                bindBlob(stmt, 1, blob)
                bindText(stmt, 2, id)
                bindText(stmt, 3, kind)
                sqlite3_bind_double(stmt, 4, elev)
                sqlite3_bind_double(stmt, 5, baseDemand)
                if let res = results, res.succeeded {
                    bindOptionalDouble(stmt, 6, res.nodeValue(id: id, parameter: .pressure, period: period, model: model))
                    bindOptionalDouble(stmt, 7, res.nodeValue(id: id, parameter: .head, period: period, model: model))
                    bindOptionalDouble(stmt, 8, res.nodeValue(id: id, parameter: .demand, period: period, model: model))
                } else {
                    sqlite3_bind_null(stmt, 6)
                    sqlite3_bind_null(stmt, 7)
                    sqlite3_bind_null(stmt, 8)
                }
                guard sqlite3_step(stmt) == SQLITE_DONE else {
                    throw ExportError.sqlError(lastError(db))
                }
            }

            for j in model.junctions {
                try insertNode(id: j.id, kind: "Junction", pt: Point2D(x: j.x, y: j.y), elev: j.elevation, baseDemand: j.baseDemand)
            }
            for r in model.reservoirs {
                try insertNode(id: r.id, kind: "Reservoir", pt: Point2D(x: r.x, y: r.y), elev: r.totalHead, baseDemand: 0)
            }
            for t in model.tanks {
                try insertNode(id: t.id, kind: "Tank", pt: Point2D(x: t.x, y: t.y), elev: t.elevation, baseDemand: 0)
            }

            let insertLinkSQL = "INSERT INTO links (geom, id, kind, start_node, end_node, length, diameter, roughness, flow, velocity, unit_headloss) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?);"
            var lstmt: OpaquePointer?
            guard sqlite3_prepare_v2(db, insertLinkSQL, -1, &lstmt, nil) == SQLITE_OK else {
                throw ExportError.sqlError(lastError(db))
            }
            defer { sqlite3_finalize(lstmt) }

            func insertLink(id: String, kind: String, start: String, end: String, vertices: [Point2D], length: Double, diam: Double, rough: Double) throws {
                guard let p1 = coords[start], let p2 = coords[end] else { return }
                let geoPts = ([p1] + vertices + [p2]).map { tf.toWGS84($0) }.filter { $0.latitude.isFinite && $0.longitude.isFinite }
                guard geoPts.count >= 2 else { return }
                for gp in geoPts { linkBounds.include(lon: gp.longitude, lat: gp.latitude) }
                let blob = makeGPKGLineString(geoPts)
                sqlite3_reset(lstmt)
                sqlite3_clear_bindings(lstmt)
                bindBlob(lstmt, 1, blob)
                bindText(lstmt, 2, id)
                bindText(lstmt, 3, kind)
                bindText(lstmt, 4, start)
                bindText(lstmt, 5, end)
                sqlite3_bind_double(lstmt, 6, length)
                sqlite3_bind_double(lstmt, 7, diam)
                sqlite3_bind_double(lstmt, 8, rough)
                if let res = results, res.succeeded {
                    bindOptionalDouble(lstmt, 9, res.linkValue(id: id, parameter: .flow, period: period, model: model))
                    bindOptionalDouble(lstmt, 10, res.linkValue(id: id, parameter: .velocity, period: period, model: model))
                    bindOptionalDouble(lstmt, 11, res.linkValue(id: id, parameter: .unitHeadloss, period: period, model: model))
                } else {
                    sqlite3_bind_null(lstmt, 9)
                    sqlite3_bind_null(lstmt, 10)
                    sqlite3_bind_null(lstmt, 11)
                }
                guard sqlite3_step(lstmt) == SQLITE_DONE else {
                    throw ExportError.sqlError(lastError(db))
                }
            }

            for p in model.pipes {
                try insertLink(id: p.id, kind: "Pipe", start: p.startNode, end: p.endNode, vertices: p.vertices, length: p.length, diam: p.diameter, rough: p.roughness)
            }
            for p in model.pumps {
                try insertLink(id: p.id, kind: "Pump", start: p.startNode, end: p.endNode, vertices: [], length: 0, diam: 0, rough: 0)
            }
            for v in model.valves {
                try insertLink(id: v.id, kind: "Valve (\(v.valveType.rawValue))", start: v.startNode, end: v.endNode, vertices: [], length: 0, diam: v.diameter, rough: 0)
            }

            try registerLayer(db: db, tableName: "nodes", identifier: "EPANET Nodes", geomType: "POINT", bounds: nodeBounds)
            try registerLayer(db: db, tableName: "links", identifier: "EPANET Links", geomType: "LINESTRING", bounds: linkBounds)
            try exec(db, "COMMIT;")
        }
    }

    // MARK: - SWMM 5.2 Export

    public func exportSWMM(
        model: SWMMModel,
        results: SWMMSimulationResults?,
        crs: CRSDefinition,
        period: Int = 0,
        to url: URL
    ) throws {
        try prepareFreshDatabase(at: url) { db in
            try initGeoPackageCoreTables(db: db)

            try exec(db, """
                CREATE TABLE nodes (
                    fid INTEGER PRIMARY KEY AUTOINCREMENT,
                    geom BLOB,
                    id TEXT NOT NULL,
                    kind TEXT NOT NULL,
                    invert_elev REAL,
                    max_depth REAL,
                    ground_elev REAL,
                    depth REAL,
                    head REAL,
                    inflow REAL,
                    lateral_inflow REAL,
                    flooding REAL
                );
                CREATE TABLE links (
                    fid INTEGER PRIMARY KEY AUTOINCREMENT,
                    geom BLOB,
                    id TEXT NOT NULL,
                    kind TEXT NOT NULL,
                    from_node TEXT,
                    to_node TEXT,
                    length REAL,
                    diameter REAL,
                    roughness REAL,
                    flow REAL,
                    velocity REAL,
                    fullness REAL
                );
                CREATE TABLE subcatchments (
                    fid INTEGER PRIMARY KEY AUTOINCREMENT,
                    geom BLOB,
                    id TEXT NOT NULL,
                    outlet TEXT,
                    rain_gage TEXT,
                    area REAL,
                    imperv_pct REAL,
                    width REAL,
                    slope_pct REAL
                );
                """)

            let tf = CoordinateTransform(crs: crs)
            let coords = model.nodeCoordinatesMap()
            var nodeBounds = BBox()
            var linkBounds = BBox()
            var subBounds = BBox()

            try exec(db, "BEGIN TRANSACTION;")

            let insertNodeSQL = "INSERT INTO nodes (geom, id, kind, invert_elev, max_depth, ground_elev, depth, head, inflow, lateral_inflow, flooding) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?);"
            var stmt: OpaquePointer?
            guard sqlite3_prepare_v2(db, insertNodeSQL, -1, &stmt, nil) == SQLITE_OK else {
                throw ExportError.sqlError(lastError(db))
            }
            defer { sqlite3_finalize(stmt) }

            func insertNode(id: String, kind: String, pt: Point2D, inv: Double, maxD: Double, ground: Double) throws {
                let g = tf.toWGS84(pt)
                guard g.latitude.isFinite, g.longitude.isFinite else { return }
                nodeBounds.include(lon: g.longitude, lat: g.latitude)
                let blob = makeGPKGPoint(lon: g.longitude, lat: g.latitude)
                sqlite3_reset(stmt)
                sqlite3_clear_bindings(stmt)
                bindBlob(stmt, 1, blob)
                bindText(stmt, 2, id)
                bindText(stmt, 3, kind)
                sqlite3_bind_double(stmt, 4, inv)
                sqlite3_bind_double(stmt, 5, maxD)
                sqlite3_bind_double(stmt, 6, ground)
                if let res = results, res.succeeded {
                    bindOptionalDouble(stmt, 7, res.nodeValue(id: id, parameter: .depth, period: period))
                    bindOptionalDouble(stmt, 8, res.nodeValue(id: id, parameter: .head, period: period))
                    bindOptionalDouble(stmt, 9, res.nodeValue(id: id, parameter: .inflow, period: period))
                    bindOptionalDouble(stmt, 10, res.nodeValue(id: id, parameter: .lateralInflow, period: period))
                    bindOptionalDouble(stmt, 11, res.nodeValue(id: id, parameter: .flooding, period: period))
                } else {
                    for idx: Int32 in 7...11 { sqlite3_bind_null(stmt, idx) }
                }
                guard sqlite3_step(stmt) == SQLITE_DONE else {
                    throw ExportError.sqlError(lastError(db))
                }
            }

            for j in model.junctions {
                try insertNode(id: j.id, kind: "Manhole", pt: Point2D(x: j.x, y: j.y), inv: j.invertElev, maxD: j.maxDepth, ground: j.effectiveGroundDesign)
            }
            for o in model.outfalls {
                try insertNode(id: o.id, kind: "Outfall", pt: Point2D(x: o.x, y: o.y), inv: o.invertElev, maxD: 0, ground: o.effectiveGroundDesign)
            }
            for s in model.storages {
                try insertNode(id: s.id, kind: "Storage", pt: Point2D(x: s.x, y: s.y), inv: s.invertElev, maxD: s.maxDepth, ground: s.effectiveGroundDesign)
            }

            let insertLinkSQL = "INSERT INTO links (geom, id, kind, from_node, to_node, length, diameter, roughness, flow, velocity, fullness) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?);"
            var lstmt: OpaquePointer?
            guard sqlite3_prepare_v2(db, insertLinkSQL, -1, &lstmt, nil) == SQLITE_OK else {
                throw ExportError.sqlError(lastError(db))
            }
            defer { sqlite3_finalize(lstmt) }

            func insertLink(id: String, kind: String, from: String, to: String, vertices: [Point2D], length: Double, diam: Double, rough: Double) throws {
                guard let p1 = coords[from], let p2 = coords[to] else { return }
                let geoPts = ([p1] + vertices + [p2]).map { tf.toWGS84($0) }.filter { $0.latitude.isFinite && $0.longitude.isFinite }
                guard geoPts.count >= 2 else { return }
                for gp in geoPts { linkBounds.include(lon: gp.longitude, lat: gp.latitude) }
                let blob = makeGPKGLineString(geoPts)
                sqlite3_reset(lstmt)
                sqlite3_clear_bindings(lstmt)
                bindBlob(lstmt, 1, blob)
                bindText(lstmt, 2, id)
                bindText(lstmt, 3, kind)
                bindText(lstmt, 4, from)
                bindText(lstmt, 5, to)
                sqlite3_bind_double(lstmt, 6, length)
                sqlite3_bind_double(lstmt, 7, diam)
                sqlite3_bind_double(lstmt, 8, rough)
                if let res = results, res.succeeded {
                    bindOptionalDouble(lstmt, 9, res.linkValue(id: id, parameter: .flow, period: period))
                    bindOptionalDouble(lstmt, 10, res.linkValue(id: id, parameter: .velocity, period: period))
                    bindOptionalDouble(lstmt, 11, res.linkValue(id: id, parameter: .capacity, period: period))
                } else {
                    sqlite3_bind_null(lstmt, 9)
                    sqlite3_bind_null(lstmt, 10)
                    sqlite3_bind_null(lstmt, 11)
                }
                guard sqlite3_step(lstmt) == SQLITE_DONE else {
                    throw ExportError.sqlError(lastError(db))
                }
            }

            for c in model.conduits {
                try insertLink(id: c.id, kind: "Conduit", from: c.fromNode, to: c.toNode, vertices: c.vertices, length: c.length, diam: c.geom1, rough: c.roughness)
            }
            for p in model.pumps {
                try insertLink(id: p.id, kind: "Pump", from: p.fromNode, to: p.toNode, vertices: [], length: 0, diam: 0, rough: 0)
            }
            for o in model.orifices {
                try insertLink(id: o.id, kind: "Orifice", from: o.fromNode, to: o.toNode, vertices: [], length: 0, diam: o.geom1, rough: o.dischargeCoeff)
            }
            for w in model.weirs {
                try insertLink(id: w.id, kind: "Weir", from: w.fromNode, to: w.toNode, vertices: [], length: 0, diam: w.geom1, rough: w.dischargeCoeff)
            }

            let insertSubSQL = "INSERT INTO subcatchments (geom, id, outlet, rain_gage, area, imperv_pct, width, slope_pct) VALUES (?, ?, ?, ?, ?, ?, ?, ?);"
            var sstmt: OpaquePointer?
            guard sqlite3_prepare_v2(db, insertSubSQL, -1, &sstmt, nil) == SQLITE_OK else {
                throw ExportError.sqlError(lastError(db))
            }
            defer { sqlite3_finalize(sstmt) }

            for sc in model.subcatchments {
                var ring = sc.polygon.map { tf.toWGS84($0) }.filter { $0.latitude.isFinite && $0.longitude.isFinite }
                guard ring.count >= 3 else { continue }
                if let first = ring.first, let last = ring.last,
                   abs(first.latitude - last.latitude) > 1e-9 || abs(first.longitude - last.longitude) > 1e-9 {
                    ring.append(first)
                }
                for gp in ring { subBounds.include(lon: gp.longitude, lat: gp.latitude) }
                let blob = makeGPKGPolygon(ring)
                sqlite3_reset(sstmt)
                sqlite3_clear_bindings(sstmt)
                bindBlob(sstmt, 1, blob)
                bindText(sstmt, 2, sc.id)
                bindText(sstmt, 3, sc.outlet)
                bindText(sstmt, 4, sc.rainGage)
                sqlite3_bind_double(sstmt, 5, sc.area)
                sqlite3_bind_double(sstmt, 6, sc.impervPct)
                sqlite3_bind_double(sstmt, 7, sc.width)
                sqlite3_bind_double(sstmt, 8, sc.slopePct)
                guard sqlite3_step(sstmt) == SQLITE_DONE else {
                    throw ExportError.sqlError(lastError(db))
                }
            }

            try registerLayer(db: db, tableName: "nodes", identifier: "SWMM Nodes", geomType: "POINT", bounds: nodeBounds)
            try registerLayer(db: db, tableName: "links", identifier: "SWMM Links", geomType: "LINESTRING", bounds: linkBounds)
            try registerLayer(db: db, tableName: "subcatchments", identifier: "SWMM Subcatchments", geomType: "POLYGON", bounds: subBounds)
            try exec(db, "COMMIT;")
        }
    }

    // MARK: - GeoPackage Core Schema & SQLite Helpers

    private struct BBox {
        var minX = Double.infinity
        var minY = Double.infinity
        var maxX = -Double.infinity
        var maxY = -Double.infinity
        mutating func include(lon: Double, lat: Double) {
            minX = min(minX, lon)
            maxX = max(maxX, lon)
            minY = min(minY, lat)
            maxY = max(maxY, lat)
        }
        var isValid: Bool { minX.isFinite && maxX.isFinite && minY.isFinite && maxY.isFinite }
    }

    private func prepareFreshDatabase(at url: URL, body: (OpaquePointer) throws -> Void) throws {
        let fm = FileManager.default
        if fm.fileExists(atPath: url.path) {
            try fm.removeItem(at: url)
        }
        var db: OpaquePointer?
        let rc = sqlite3_open_v2(url.path, &db, SQLITE_OPEN_READWRITE | SQLITE_OPEN_CREATE, nil)
        guard rc == SQLITE_OK, let handle = db else {
            let msg = db.flatMap { String(cString: sqlite3_errmsg($0)) } ?? "sqlite3_open failed (\(rc))"
            if let db { sqlite3_close(db) }
            throw ExportError.cannotOpenDatabase(msg)
        }
        defer { sqlite3_close(handle) }
        try body(handle)
    }

    private func initGeoPackageCoreTables(db: OpaquePointer) throws {
        // OGC GeoPackage 1.2 application_id = 0x47504B47 ("GPKG") and user_version = 10200
        try exec(db, "PRAGMA application_id = 1196444487;")
        try exec(db, "PRAGMA user_version = 10200;")
        try exec(db, """
            CREATE TABLE gpkg_spatial_ref_sys (
                srs_name TEXT NOT NULL,
                srs_id INTEGER NOT NULL PRIMARY KEY,
                organization TEXT NOT NULL,
                organization_coordsys_id INTEGER NOT NULL,
                definition TEXT NOT NULL,
                description TEXT
            );
            INSERT INTO gpkg_spatial_ref_sys VALUES
                ('Undefined Cartesian SRS', -1, 'NONE', -1, 'undefined', 'undefined cartesian coordinate reference system'),
                ('Undefined Geographic SRS', 0, 'NONE', 0, 'undefined', 'undefined geographic coordinate reference system'),
                ('WGS 84 geodetic', 4326, 'EPSG', 4326,
                 'GEOGCS["WGS 84",DATUM["WGS_1984",SPHEROID["WGS 84",6378137,298.257223563]],PRIMEM["Greenwich",0],UNIT["degree",0.0174532925199433]]',
                 'longitude/latitude coordinates in decimal degrees on the WGS 84 spheroid');

            CREATE TABLE gpkg_contents (
                table_name TEXT NOT NULL PRIMARY KEY,
                data_type TEXT NOT NULL,
                identifier TEXT UNIQUE,
                description TEXT DEFAULT '',
                last_change DATETIME NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
                min_x DOUBLE,
                min_y DOUBLE,
                max_x DOUBLE,
                max_y DOUBLE,
                srs_id INTEGER,
                CONSTRAINT fk_gc_r_srs_id FOREIGN KEY (srs_id) REFERENCES gpkg_spatial_ref_sys(srs_id)
            );

            CREATE TABLE gpkg_geometry_columns (
                table_name TEXT NOT NULL,
                column_name TEXT NOT NULL,
                geometry_type_name TEXT NOT NULL,
                srs_id INTEGER NOT NULL,
                z TINYINT NOT NULL,
                m TINYINT NOT NULL,
                CONSTRAINT pk_geom_cols PRIMARY KEY (table_name, column_name),
                CONSTRAINT uk_gc_table_name UNIQUE (table_name),
                CONSTRAINT fk_gc_tn FOREIGN KEY (table_name) REFERENCES gpkg_contents(table_name),
                CONSTRAINT fk_gc_srs FOREIGN KEY (srs_id) REFERENCES gpkg_spatial_ref_sys(srs_id)
            );
            """)
    }

    private func registerLayer(db: OpaquePointer, tableName: String, identifier: String, geomType: String, bounds: BBox) throws {
        let sql = "INSERT INTO gpkg_contents (table_name, data_type, identifier, description, min_x, min_y, max_x, max_y, srs_id) VALUES (?, 'features', ?, 'Exported by uyuflow', ?, ?, ?, ?, 4326);"
        var stmt: OpaquePointer?
        guard sqlite3_prepare_v2(db, sql, -1, &stmt, nil) == SQLITE_OK else {
            throw ExportError.sqlError(lastError(db))
        }
        defer { sqlite3_finalize(stmt) }
        bindText(stmt, 1, tableName)
        bindText(stmt, 2, identifier)
        if bounds.isValid {
            sqlite3_bind_double(stmt, 3, bounds.minX)
            sqlite3_bind_double(stmt, 4, bounds.minY)
            sqlite3_bind_double(stmt, 5, bounds.maxX)
            sqlite3_bind_double(stmt, 6, bounds.maxY)
        } else {
            for idx: Int32 in 3...6 { sqlite3_bind_null(stmt, idx) }
        }
        guard sqlite3_step(stmt) == SQLITE_DONE else {
            throw ExportError.sqlError(lastError(db))
        }

        let gsql = "INSERT INTO gpkg_geometry_columns (table_name, column_name, geometry_type_name, srs_id, z, m) VALUES (?, 'geom', ?, 4326, 0, 0);"
        var gstmt: OpaquePointer?
        guard sqlite3_prepare_v2(db, gsql, -1, &gstmt, nil) == SQLITE_OK else {
            throw ExportError.sqlError(lastError(db))
        }
        defer { sqlite3_finalize(gstmt) }
        bindText(gstmt, 1, tableName)
        bindText(gstmt, 2, geomType)
        guard sqlite3_step(gstmt) == SQLITE_DONE else {
            throw ExportError.sqlError(lastError(db))
        }
    }

    private func exec(_ db: OpaquePointer, _ sql: String) throws {
        var errPtr: UnsafeMutablePointer<CChar>?
        let rc = sqlite3_exec(db, sql, nil, nil, &errPtr)
        if rc != SQLITE_OK {
            let msg = errPtr.map { String(cString: $0) } ?? lastError(db)
            if let errPtr { sqlite3_free(errPtr) }
            throw ExportError.sqlError(msg)
        }
    }

    private func lastError(_ db: OpaquePointer) -> String {
        String(cString: sqlite3_errmsg(db))
    }

    private func bindText(_ stmt: OpaquePointer?, _ idx: Int32, _ value: String) {
        let transient = unsafeBitCast(-1, to: sqlite3_destructor_type.self)
        sqlite3_bind_text(stmt, idx, value, -1, transient)
    }

    private func bindBlob(_ stmt: OpaquePointer?, _ idx: Int32, _ data: Data) {
        let transient = unsafeBitCast(-1, to: sqlite3_destructor_type.self)
        _ = data.withUnsafeBytes { raw in
            sqlite3_bind_blob(stmt, idx, raw.baseAddress, Int32(data.count), transient)
        }
    }

    private func bindOptionalDouble(_ stmt: OpaquePointer?, _ idx: Int32, _ val: Double?) {
        if let v = val, v.isFinite {
            sqlite3_bind_double(stmt, idx, v)
        } else {
            sqlite3_bind_null(stmt, idx)
        }
    }

    // MARK: - GeoPackage Binary (GPKG WKB) Encoders

    private func appendGPKGHeader(to data: inout Data, srsID: Int32 = 4326) {
        data.append(0x47) // 'G'
        data.append(0x50) // 'P'
        data.append(0x00) // version 0
        data.append(0x01) // flags: little-endian, no envelope, standard binary
        var srs = srsID.littleEndian
        withUnsafeBytes(of: &srs) { data.append(contentsOf: $0) }
    }

    private func appendUInt32LE(_ v: UInt32, to data: inout Data) {
        var le = v.littleEndian
        withUnsafeBytes(of: &le) { data.append(contentsOf: $0) }
    }

    private func appendDoubleLE(_ v: Double, to data: inout Data) {
        var bits = v.bitPattern.littleEndian
        withUnsafeBytes(of: &bits) { data.append(contentsOf: $0) }
    }

    private func makeGPKGPoint(lon: Double, lat: Double) -> Data {
        var data = Data(capacity: 29)
        appendGPKGHeader(to: &data)
        data.append(0x01) // WKB little-endian
        appendUInt32LE(1, to: &data) // Point
        appendDoubleLE(lon, to: &data)
        appendDoubleLE(lat, to: &data)
        return data
    }

    private func makeGPKGLineString(_ pts: [GeoCoordinate]) -> Data {
        var data = Data(capacity: 17 + pts.count * 16)
        appendGPKGHeader(to: &data)
        data.append(0x01) // WKB little-endian
        appendUInt32LE(2, to: &data) // LineString
        appendUInt32LE(UInt32(pts.count), to: &data)
        for p in pts {
            appendDoubleLE(p.longitude, to: &data)
            appendDoubleLE(p.latitude, to: &data)
        }
        return data
    }

    private func makeGPKGPolygon(_ ring: [GeoCoordinate]) -> Data {
        var data = Data(capacity: 21 + ring.count * 16)
        appendGPKGHeader(to: &data)
        data.append(0x01) // WKB little-endian
        appendUInt32LE(3, to: &data) // Polygon
        appendUInt32LE(1, to: &data) // 1 linear ring
        appendUInt32LE(UInt32(ring.count), to: &data)
        for p in ring {
            appendDoubleLE(p.longitude, to: &data)
            appendDoubleLE(p.latitude, to: &data)
        }
        return data
    }
}
