import Foundation

/// Serializes `NetworkModel` to standard EPANET 2.2 / 2.3 `.inp` text.
public struct INPWriter {
    public init() {}

    public func write(_ model: NetworkModel, to url: URL) throws {
        let text = serialize(model)
        try text.write(to: url, atomically: true, encoding: .utf8)
    }

    public func serialize(_ model: NetworkModel) -> String {
        var out: [String] = []

        // [TITLE]
        out.append("[TITLE]")
        for line in model.title {
            out.append(" \(line)")
        }
        out.append("")

        // [JUNCTIONS]
        out.append("[JUNCTIONS]")
        out.append(";ID\tElev\tDemand\tPattern")
        for j in model.junctions {
            let cmt = j.description.isEmpty ? ";" : ";\(j.description)"
            out.append(" \(j.id)\t\(fmt(j.elevation))\t\(fmt(j.baseDemand))\t\(j.demandPattern)\t\(cmt)")
        }
        out.append("")

        // [RESERVOIRS]
        out.append("[RESERVOIRS]")
        out.append(";ID\tHead\tPattern")
        for r in model.reservoirs {
            let cmt = r.description.isEmpty ? ";" : ";\(r.description)"
            out.append(" \(r.id)\t\(fmt(r.totalHead))\t\(r.headPattern)\t\(cmt)")
        }
        out.append("")

        // [TANKS]
        out.append("[TANKS]")
        out.append(";ID\tElevation\tInitLevel\tMinLevel\tMaxLevel\tDiameter\tMinVol\tVolCurve\tOverflow")
        for t in model.tanks {
            let cmt = t.description.isEmpty ? ";" : ";\(t.description)"
            var line = " \(t.id)\t\(fmt(t.elevation))\t\(fmt(t.initLevel))\t\(fmt(t.minLevel))\t\(fmt(t.maxLevel))\t\(fmt(t.diameter))\t\(fmt(t.minVolume))"
            if t.canOverflow {
                let vc = t.volumeCurve.isEmpty ? "*" : t.volumeCurve
                line += "\t\(vc)\tYES"
            } else if !t.volumeCurve.isEmpty {
                line += "\t\(t.volumeCurve)"
            }
            line += "\t\(cmt)"
            out.append(line)
        }
        out.append("")

        // [PIPES]
        out.append("[PIPES]")
        out.append(";ID\tNode1\tNode2\tLength\tDiameter\tRoughness\tMinorLoss\tStatus")
        for p in model.pipes {
            let cmt = p.description.isEmpty ? ";" : ";\(p.description)"
            out.append(" \(p.id)\t\(p.startNode)\t\(p.endNode)\t\(fmt(p.length))\t\(fmt(p.diameter))\t\(fmt(p.roughness))\t\(fmt(p.minorLoss))\t\(p.initialStatus.rawValue)\t\(cmt)")
        }
        out.append("")

        // [PUMPS]
        out.append("[PUMPS]")
        out.append(";ID\tNode1\tNode2\tParameters")
        for p in model.pumps {
            var params: [String] = []
            if !p.pumpCurve.isEmpty { params.append("HEAD \(p.pumpCurve)") }
            if let power = p.power { params.append("POWER \(fmt(power))") }
            if let speed = p.speed { params.append("SPEED \(fmt(speed))") }
            if !p.speedPattern.isEmpty { params.append("PATTERN \(p.speedPattern)") }
            let cmt = p.description.isEmpty ? ";" : ";\(p.description)"
            out.append(" \(p.id)\t\(p.startNode)\t\(p.endNode)\t\(params.joined(separator: " "))\t\(cmt)")
        }
        out.append("")

        // [VALVES]
        out.append("[VALVES]")
        out.append(";ID\tNode1\tNode2\tDiameter\tType\tSetting\tMinorLoss")
        for v in model.valves {
            let cmt = v.description.isEmpty ? ";" : ";\(v.description)"
            out.append(" \(v.id)\t\(v.startNode)\t\(v.endNode)\t\(fmt(v.diameter))\t\(v.valveType.rawValue)\t\(v.setting)\t\(fmt(v.minorLoss))\t\(cmt)")
        }
        out.append("")

        // [TAGS]
        out.append("[TAGS]")
        for j in model.junctions where !j.tag.isEmpty { out.append(" NODE\t\(j.id)\t\(j.tag)") }
        for r in model.reservoirs where !r.tag.isEmpty { out.append(" NODE\t\(r.id)\t\(r.tag)") }
        for t in model.tanks where !t.tag.isEmpty { out.append(" NODE\t\(t.id)\t\(t.tag)") }
        for p in model.pipes where !p.tag.isEmpty { out.append(" LINK\t\(p.id)\t\(p.tag)") }
        for p in model.pumps where !p.tag.isEmpty { out.append(" LINK\t\(p.id)\t\(p.tag)") }
        for v in model.valves where !v.tag.isEmpty { out.append(" LINK\t\(v.id)\t\(v.tag)") }
        out.append("")

        // [DEMANDS]
        out.append("[DEMANDS]")
        out.append(";Junction\tDemand\tPattern\tCategory")
        for j in model.junctions {
            for d in j.demandCategories {
                let cmt = d.category.isEmpty ? "" : ";\(d.category)"
                out.append(" \(j.id)\t\(fmt(d.baseDemand))\t\(d.pattern)\t\(cmt)")
            }
        }
        out.append("")

        // [STATUS]
        out.append("[STATUS]")
        out.append(";ID\tStatus/Setting")
        for p in model.pumps where p.initialStatus.caseInsensitiveCompare("Open") != .orderedSame && !p.initialStatus.isEmpty {
            out.append(" \(p.id)\t\(p.initialStatus)")
        }
        for v in model.valves where v.fixedStatus != .none {
            out.append(" \(v.id)\t\(v.fixedStatus.rawValue)")
        }
        out.append("")

        // [PATTERNS]
        out.append("[PATTERNS]")
        out.append(";ID\tMultipliers")
        for pat in model.patterns {
            if !pat.comment.isEmpty {
                out.append(";\(pat.comment)")
            }
            let chunkSize = 6
            var idx = 0
            while idx < pat.multipliers.count {
                let end = min(idx + chunkSize, pat.multipliers.count)
                let slice = pat.multipliers[idx..<end].map { fmt($0) }.joined(separator: "\t")
                out.append(" \(pat.id)\t\(slice)")
                idx = end
            }
        }
        out.append("")

        // [CURVES]
        out.append("[CURVES]")
        out.append(";ID\tX-Value\tY-Value")
        for curve in model.curves {
            let header = curve.comment.isEmpty ? ";\(curve.curveType.rawValue):" : ";\(curve.curveType.rawValue): \(curve.comment)"
            out.append(header)
            for pt in curve.points {
                out.append(" \(curve.id)\t\(fmt(pt.x))\t\(fmt(pt.y))")
            }
        }
        out.append("")

        // [CONTROLS]
        out.append("[CONTROLS]")
        for c in model.simpleControls {
            out.append(" \(c)")
        }
        out.append("")

        // [RULES]
        out.append("[RULES]")
        for rule in model.rules {
            out.append("RULE \(rule.name)")
            for line in rule.lines {
                out.append("\(line)")
            }
            out.append("")
        }

        // [ENERGY]
        out.append("[ENERGY]")
        out.append(" Global Efficiency\t\(fmt(model.energy.globalEfficiency))")
        out.append(" Global Price\t\(fmt(model.energy.globalPrice))")
        if !model.energy.pricePattern.isEmpty {
            out.append(" Global Pattern\t\(model.energy.pricePattern)")
        }
        out.append(" Demand Charge\t\(fmt(model.energy.demandCharge))")
        for p in model.pumps {
            if !p.efficiencyCurve.isEmpty { out.append(" Pump\t\(p.id)\tEfficiency\t\(p.efficiencyCurve)") }
            if let ep = p.energyPrice { out.append(" Pump\t\(p.id)\tPrice\t\(fmt(ep))") }
            if !p.pricePattern.isEmpty { out.append(" Pump\t\(p.id)\tPattern\t\(p.pricePattern)") }
        }
        out.append("")

        // [EMITTERS]
        out.append("[EMITTERS]")
        out.append(";Junction\tCoefficient")
        for j in model.junctions {
            if let ec = j.emitterCoeff, ec != 0 {
                out.append(" \(j.id)\t\(fmt(ec))")
            }
        }
        out.append("")

        // [QUALITY]
        out.append("[QUALITY]")
        out.append(";Node\tInitQual")
        for j in model.junctions where j.initialQuality != 0 { out.append(" \(j.id)\t\(fmt(j.initialQuality))") }
        for r in model.reservoirs where r.initialQuality != 0 { out.append(" \(r.id)\t\(fmt(r.initialQuality))") }
        for t in model.tanks where t.initialQuality != 0 { out.append(" \(t.id)\t\(fmt(t.initialQuality))") }
        out.append("")

        // [SOURCES]
        out.append("[SOURCES]")
        out.append(";Node\tType\tQuality\tPattern")
        for j in model.junctions {
            if let st = j.sourceType, let sq = j.sourceQuality {
                out.append(" \(j.id)\t\(st.rawValue)\t\(fmt(sq))\t\(j.sourcePattern)")
            }
        }
        for r in model.reservoirs {
            if let st = r.sourceType, let sq = r.sourceQuality {
                out.append(" \(r.id)\t\(st.rawValue)\t\(fmt(sq))\t\(r.sourcePattern)")
            }
        }
        for t in model.tanks {
            if let st = t.sourceType, let sq = t.sourceQuality {
                out.append(" \(t.id)\t\(st.rawValue)\t\(fmt(sq))\t\(t.sourcePattern)")
            }
        }
        out.append("")

        // [REACTIONS]
        out.append("[REACTIONS]")
        out.append(";Type\tPipe/Tank\tCoefficient")
        for p in model.pipes {
            if let b = p.bulkCoeff { out.append(" Bulk\t\(p.id)\t\(fmt(b))") }
            if let w = p.wallCoeff { out.append(" Wall\t\(p.id)\t\(fmt(w))") }
        }
        for t in model.tanks {
            if let rc = t.reactionCoeff { out.append(" Tank\t\(t.id)\t\(fmt(rc))") }
        }
        out.append(" Order Bulk\t\(fmt(model.reactions.bulkOrder))")
        out.append(" Order Tank\t\(fmt(model.reactions.tankOrder))")
        out.append(" Order Wall\t\(fmt(model.reactions.wallOrder))")
        out.append(" Global Bulk\t\(fmt(model.reactions.globalBulk))")
        out.append(" Global Wall\t\(fmt(model.reactions.globalWall))")
        out.append(" Limiting Potential\t\(fmt(model.reactions.limitingPotential))")
        out.append(" Roughness Correlation\t\(fmt(model.reactions.roughnessCorrelation))")
        out.append("")

        // [MIXING]
        out.append("[MIXING]")
        out.append(";Tank\tModel")
        for t in model.tanks where t.mixingModel != .mixed {
            if let mf = t.mixingFraction {
                out.append(" \(t.id)\t\(t.mixingModel.rawValue)\t\(fmt(mf))")
            } else {
                out.append(" \(t.id)\t\(t.mixingModel.rawValue)")
            }
        }
        out.append("")

        // [TIMES]
        out.append("[TIMES]")
        out.append(" Duration\t\(model.times.duration)")
        out.append(" Hydraulic Timestep\t\(model.times.hydraulicTimestep)")
        out.append(" Quality Timestep\t\(model.times.qualityTimestep)")
        out.append(" Pattern Timestep\t\(model.times.patternTimestep)")
        out.append(" Pattern Start\t\(model.times.patternStart)")
        out.append(" Report Timestep\t\(model.times.reportTimestep)")
        out.append(" Report Start\t\(model.times.reportStart)")
        if !model.times.ruleTimestep.isEmpty {
            out.append(" Rule Timestep\t\(model.times.ruleTimestep)")
        }
        out.append(" Start ClockTime\t\(model.times.startClocktime)")
        out.append(" Statistic\t\(model.times.statistic.rawValue)")
        out.append("")

        // [REPORT]
        out.append("[REPORT]")
        out.append(" Status\t\(model.report.status)")
        out.append(" Summary\t\(model.report.summary)")
        out.append(" Page\t\(model.report.page)")
        if model.report.energy.caseInsensitiveCompare("Yes") == .orderedSame {
            out.append(" Energy\tYes")
        }
        for line in model.report.extraLines {
            out.append(" \(line)")
        }
        out.append("")

        // [OPTIONS]
        out.append("[OPTIONS]")
        out.append(" Units\t\(model.hydraulics.flowUnits.rawValue)")
        if !model.hydraulics.pressureUnits.isEmpty {
            out.append(" Pressure\t\(model.hydraulics.pressureUnits)")
        }
        out.append(" Headloss\t\(model.hydraulics.headlossFormula.rawValue)")
        out.append(" Specific Gravity\t\(fmt(model.hydraulics.specificGravity))")
        out.append(" Viscosity\t\(fmt(model.hydraulics.relativeViscosity))")
        out.append(" Trials\t\(model.hydraulics.maxTrials)")
        out.append(" Accuracy\t\(fmt(model.hydraulics.accuracy))")
        out.append(" CHECKFREQ\t\(model.hydraulics.checkFreq)")
        out.append(" MAXCHECK\t\(model.hydraulics.maxCheck)")
        out.append(" DAMPLIMIT\t\(fmt(model.hydraulics.dampLimit))")
        if model.hydraulics.headError > 0 {
            out.append(" HEADERROR\t\(fmt(model.hydraulics.headError))")
        }
        if model.hydraulics.flowChange > 0 {
            out.append(" FLOWCHANGE\t\(fmt(model.hydraulics.flowChange))")
        }
        out.append(" Unbalanced\t\(model.hydraulics.unbalanced)")
        if !model.hydraulics.defaultPattern.isEmpty {
            out.append(" Pattern\t\(model.hydraulics.defaultPattern)")
        }
        out.append(" Demand Multiplier\t\(fmt(model.hydraulics.demandMultiplier))")
        out.append(" Emitter Exponent\t\(fmt(model.hydraulics.emitterExponent))")
        out.append(" Demand Model\t\(model.hydraulics.demandModel.rawValue)")
        if model.hydraulics.demandModel == .pda {
            out.append(" Minimum Pressure\t\(fmt(model.hydraulics.minimumPressure))")
            out.append(" Required Pressure\t\(fmt(model.hydraulics.requiredPressure))")
            out.append(" Pressure Exponent\t\(fmt(model.hydraulics.pressureExponent))")
        }
        switch model.quality.analysisType {
        case .none:
            out.append(" Quality\tNone")
        case .age:
            out.append(" Quality\tAge")
        case .trace:
            out.append(" Quality\tTrace \(model.quality.traceNode)")
        case .chemical:
            out.append(" Quality\t\(model.quality.chemicalName) \(model.quality.chemicalUnits)")
        }
        out.append(" Diffusivity\t\(fmt(model.quality.relativeDiffusivity))")
        out.append(" Tolerance\t\(fmt(model.quality.tolerance))")
        out.append("")

        // [COORDINATES]
        out.append("[COORDINATES]")
        out.append(";Node\tX-Coord\tY-Coord")
        for j in model.junctions { out.append(" \(j.id)\t\(fmtCoord(j.x))\t\(fmtCoord(j.y))") }
        for r in model.reservoirs { out.append(" \(r.id)\t\(fmtCoord(r.x))\t\(fmtCoord(r.y))") }
        for t in model.tanks { out.append(" \(t.id)\t\(fmtCoord(t.x))\t\(fmtCoord(t.y))") }
        out.append("")

        // [VERTICES]
        out.append("[VERTICES]")
        out.append(";Link\tX-Coord\tY-Coord")
        for p in model.pipes {
            for v in p.vertices { out.append(" \(p.id)\t\(fmtCoord(v.x))\t\(fmtCoord(v.y))") }
        }
        for p in model.pumps {
            for v in p.vertices { out.append(" \(p.id)\t\(fmtCoord(v.x))\t\(fmtCoord(v.y))") }
        }
        for v in model.valves {
            for pt in v.vertices { out.append(" \(v.id)\t\(fmtCoord(pt.x))\t\(fmtCoord(pt.y))") }
        }
        out.append("")

        // [LABELS]
        out.append("[LABELS]")
        out.append(";X-Coord\tY-Coord\tLabel & Anchor Node")
        for l in model.labels {
            let anchor = l.anchorNode.isEmpty ? "" : "\t\(l.anchorNode)"
            out.append(" \(fmtCoord(l.x))\t\(fmtCoord(l.y))\t\"\(l.text)\"\(anchor)")
        }
        out.append("")

        // [BACKDROP]
        out.append("[BACKDROP]")
        if let d = model.backdrop.dimensions {
            out.append(" DIMENSIONS\t\(fmtCoord(d.minX))\t\(fmtCoord(d.minY))\t\(fmtCoord(d.maxX))\t\(fmtCoord(d.maxY))")
        }
        out.append(" UNITS\t\(model.backdrop.units.rawValue)")
        out.append(" FILE\t\(model.backdrop.file)")
        out.append(" OFFSET\t\(fmtCoord(model.backdrop.offset.x))\t\(fmtCoord(model.backdrop.offset.y))")
        out.append("")

        // Preserved extra sections
        for (sec, secLines) in model.extraSections.sorted(by: { $0.key < $1.key }) {
            out.append("[\(sec)]")
            out.append(contentsOf: secLines)
            out.append("")
        }

        // Lossless elevation provenance & metadata comments (chunked <= 160 chars/line, ignored by EPANET C solver)
        if model.elevationMetadata != ElevationProjectMetadata() {
            out.append(contentsOf: ElevationCommentCodec.encodeMetadataLines(model.elevationMetadata))
        }
        out.append(contentsOf: ElevationCommentCodec.encodeProvenanceLines(model.elevationProvenance))

        out.append("[END]")
        return out.joined(separator: "\n") + "\n"
    }

    private func fmt(_ v: Double) -> String {
        if v.isNaN || v.isInfinite { return "0" }
        if abs(v - v.rounded()) < 1e-12 && abs(v) < 1e12 {
            return String(format: "%.0f", v)
        }
        return String(format: "%.15g", v)
    }

    private func fmtCoord(_ v: Double) -> String {
        if v.isNaN || v.isInfinite { return "0.00" }
        return String(format: "%.6f", v)
            .replacingOccurrences(of: "0+$", with: "", options: .regularExpression)
            .replacingOccurrences(of: "\\.$", with: ".00", options: .regularExpression)
    }
}
