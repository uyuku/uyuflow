//! Facts of a drainage network.

use std::collections::HashMap;
use std::fmt::Write as _;

use serde_json::json;

use super::facts::{
    ABSENT, Check, Pick, Sample, Side, Statistic, Table, at_period, capital, counts, extreme, limit, peak, round,
    samples, with_source,
};
use super::{Dossier, Simulation, elevation_lines, position_text};
use crate::analysis::standards::{Criterion as C, Source};
use crate::export::boq;
use crate::series::Series;
use crate::swmm::lift_station::{input_table, missing_inputs, review, verify};
use crate::swmm::model::slope_of;
use crate::swmm::results::SwmmSystemParameter as Sys;
use crate::swmm::{
    Conduit, RainSource, StorageShape, SwmmElementKind as Kind, SwmmLinkParameter as LinkP, SwmmModel,
    SwmmNodeParameter as NodeP, SwmmNodeView, SwmmResults, SwmmSubcatchParameter as SubP, XSection, XsectShape,
};
use crate::util::{fmt_num, fmt_trim};

/// Conduit with everything derived from its end nodes, in model units.
struct Reach<'a> {
    c: &'a Conduit,
    inverts: Option<(f64, f64)>,
    slope: Option<f64>,
    /// Ground above the crown at both ends.
    cover: [Option<f64>; 2],
    /// Full height in millimetres.
    mm: f64,
}

impl Reach<'_> {
    fn is_force_main(&self) -> bool {
        self.c.section.shape == XsectShape::ForceMain
    }

    fn is_gravity_sewer(&self) -> bool {
        !self.is_force_main() && !self.c.section.shape.is_open()
    }
}

fn reaches<'a>(m: &'a SwmmModel, nodes: &HashMap<&str, SwmmNodeView>) -> Vec<Reach<'a>> {
    let end = |id: &str, offset: Option<f64>, height: f64| {
        let n = nodes.get(id)?;
        let invert = m.offset_elevation(n.invert, offset);
        let ground = n.ground.raw.or_else(|| n.rim());
        Some((invert, ground.map(|g| g - invert - height)))
    };
    let mm = m.options.flow_units.meters_per_length() * 1000.0;
    m.conduits
        .iter()
        .map(|c| {
            let height = c.section.height();
            let (a, b) = (end(&c.from, c.in_offset, height), end(&c.to, c.out_offset, height));
            let inverts = a.zip(b).map(|(a, b)| (a.0, b.0));
            let slope = inverts.and_then(|(a, b)| slope_of(a - b, c.length));
            Reach { c, inverts, slope, cover: [a.and_then(|a| a.1), b.and_then(|b| b.1)], mm: height * mm }
        })
        .collect()
}

pub(super) fn dossier(m: &SwmmModel, sim: Simulation<SwmmResults>, period: Option<usize>) -> Dossier {
    let q = m.options.flow_units;
    let (len, flow, vel) = (q.length_label(), q.label(), q.velocity_label());
    let per_metre = 1.0 / q.meters_per_length();
    let r = sim.results();
    let time = |p: usize| r.map_or_else(String::new, |r| r.time_label(p));
    let nodes: HashMap<&str, SwmmNodeView> = m.nodes().map(|n| (n.id, n)).collect();
    let reaches = reaches(m, &nodes);
    let node_series = |p| r.map(|r| r.node_series(p));
    let link_series = |p| r.map(|r| r.link_series(p));

    let columns = |keep: &dyn Fn(&Reach) -> bool| -> Vec<(&str, usize)> {
        let Some(r) = r else { return Vec::new() };
        reaches.iter().filter(|c| keep(c)).filter_map(|x| Some((x.c.id.as_str(), r.link_idx(&x.c.id)?))).collect()
    };
    let (gravity, forced, all) =
        (columns(&|x| !x.is_force_main()), columns(&|x| x.is_force_main()), columns(&|_| true));
    let closed = columns(&|x| x.is_gravity_sewer());
    let node_columns = |keep: &dyn Fn(Kind) -> bool| -> Vec<(&str, usize)> {
        let Some(r) = r else { return Vec::new() };
        m.nodes().filter(|n| keep(n.kind)).filter_map(|n| Some((n.id, r.node_idx(n.id)?))).collect()
    };
    let (inner, outfalls) = (node_columns(&|k| k != Kind::Outfall), node_columns(&|k| k == Kind::Outfall));
    let unknown = r.map_or(0, |r| {
        m.nodes().filter(|n| r.node_idx(n.id).is_none()).count()
            + m.links().filter(|l| r.link_idx(l.id).is_none()).count()
            + m.subcatchments.iter().filter(|c| r.subcatch_idx(&c.id).is_none()).count()
    });
    // d/D of closed gravity sewers.
    let fullness = || -> Result<Vec<Sample>, String> {
        let depths = samples(link_series(LinkP::Depth), &closed, Pick::Greatest)?;
        let full = |id: &str| r.and_then(|r| r.link_full_depth.get(r.link_idx(id)?).copied()).filter(|d| *d > 0.0);
        Ok(depths.into_iter().filter_map(|(id, d, p)| full(&id).map(|f| (id, d / f, p))).collect())
    };

    let design = &m.settings.design;
    let speed = (per_metre, vel);
    let depth = (per_metre, len);
    let (size, size_k) = if q.is_si() { ("mm", 1.0) } else { ("in", 1.0 / 25.4) };
    let sewers = || reaches.iter().filter(|x| x.is_gravity_sewer());
    let per_reach = |f: &dyn Fn(&Reach) -> Option<f64>| -> Result<Vec<Sample>, String> {
        Ok(sewers().filter_map(|x| Some((x.c.id.clone(), f(x)?, None))).collect())
    };
    // Limits that depend on the diameter are compared as a margin: negative = beyond the limit.
    let basis_of = |s: Option<Source>| s.unwrap_or(Source::Missing);
    let slope_source = basis_of(sewers().next().map(|x| design.slope_limits(x.mm).2));
    let spacing_source = basis_of(sewers().next().map(|x| design.manhole_spacing(x.mm).source));
    let covered: Vec<Sample> = sewers()
        .filter_map(|x| Some((x.c.id.clone(), x.cover.into_iter().flatten().reduce(f64::min)?, None)))
        .collect();
    let checks = vec![
        Check::physical(
            ("floodedNodeIDs", "Flooding", "greatest flooding of each node over the run"),
            flow,
            Side::AtMost,
            samples(node_series(NodeP::Flooding), &inner, Pick::Greatest),
        ),
        Check::of(
            (
                "highFullnessConduitIDs",
                C::MaxFullness.display_name(),
                "greatest d/D of each closed gravity conduit over the run",
            ),
            limit(design, C::MaxFullness),
            (1.0, ""),
            Side::AtMost,
            fullness(),
        ),
        Check::of(
            (
                "lowVelocityConduitIDs",
                "Self-cleansing velocity is never reached",
                "greatest velocity of each gravity conduit over the run",
            ),
            limit(design, C::MinSewerVelocity),
            speed,
            Side::AtLeast,
            samples(link_series(LinkP::Velocity), &gravity, Pick::Largest),
        ),
        Check::of(
            (
                "highVelocityConduitIDs",
                C::MaxSewerVelocity.display_name(),
                "greatest velocity of each gravity conduit over the run",
            ),
            limit(design, C::MaxSewerVelocity),
            speed,
            Side::AtMost,
            samples(link_series(LinkP::Velocity), &gravity, Pick::Largest),
        ),
        Check::of(
            (
                "lowVelocityForceMainIDs",
                C::MinForceMainVelocity.display_name(),
                "greatest velocity of each force main over the run",
            ),
            limit(design, C::MinForceMainVelocity),
            speed,
            Side::AtLeast,
            samples(link_series(LinkP::Velocity), &forced, Pick::Largest),
        ),
        Check::of(
            (
                "highVelocityForceMainIDs",
                C::MaxForceMainVelocity.display_name(),
                "greatest velocity of each force main over the run",
            ),
            limit(design, C::MaxForceMainVelocity),
            speed,
            Side::AtMost,
            samples(link_series(LinkP::Velocity), &forced, Pick::Largest),
        ),
        Check::physical(
            (
                "reverseFlowConduitIDs",
                "Main flow against the drawn direction",
                "flow of greatest magnitude of each conduit, with sign",
            ),
            flow,
            Side::AtLeast,
            link_series(LinkP::Flow).ok_or_else(|| "There are no simulation results.".to_owned()).map(|s| {
                all.iter()
                    .filter_map(|(id, i)| peak(s, *i, Pick::Largest).map(|(v, p)| ((*id).to_owned(), v, Some(p))))
                    .collect()
            }),
        ),
        Check::physical(
            (
                "adverseSlopeConduitIDs",
                "Conduit rises in the drawn direction",
                "slope of each closed gravity conduit in %",
            ),
            "%",
            Side::AtLeast,
            per_reach(&|x| x.slope.map(|s| s * 100.0)),
        ),
        Check::of(
            (
                "flatSlopeConduitIDs",
                "Slope below the minimum for the diameter",
                "slope of each falling conduit minus the least slope for its size, in %",
            ),
            (with_source(0.0, slope_source.clone()), "%"),
            (1.0, "%"),
            Side::AtLeast,
            per_reach(&|x| x.slope.filter(|s| *s >= 0.0).map(|s| (s - design.slope_limits(x.mm).0) * 100.0)),
        ),
        Check::of(
            (
                "steepSlopeConduitIDs",
                "Slope above the maximum for the diameter",
                "slope of each falling conduit minus the greatest slope for its size, in %",
            ),
            (with_source(0.0, slope_source), "%"),
            (1.0, "%"),
            Side::AtMost,
            per_reach(&|x| x.slope.filter(|s| *s >= 0.0).map(|s| (s - design.slope_limits(x.mm).1) * 100.0)),
        ),
        Check::of(
            (
                "undersizedDiameterConduitIDs",
                C::MinSewerDiameter.display_name(),
                "height of each closed gravity conduit",
            ),
            limit(design, C::MinSewerDiameter),
            (size_k, size),
            Side::AtLeast,
            per_reach(&|x| Some(x.mm * size_k)),
        ),
        Check::of(
            (
                "shallowPipeCoverConduitIDs",
                C::SewerCover.display_name(),
                "least cover at the ends of each closed gravity conduit, below ground or rim",
            ),
            limit(design, C::SewerCover),
            depth,
            Side::AtLeast,
            Ok(covered),
        ),
        Check::of(
            ("deepManholeIDs", C::MaxManholeDepth.display_name(), "invert to rim of each manhole"),
            limit(design, C::MaxManholeDepth),
            depth,
            Side::AtMost,
            Ok(m.junctions.iter().filter(|n| n.max_depth > 0.0).map(|n| (n.id.clone(), n.max_depth, None)).collect()),
        ),
        Check::of(
            (
                "excessSpacingConduitIDs",
                "Manhole spacing",
                "length of each closed gravity conduit minus the greatest spacing for its size",
            ),
            (with_source(0.0, spacing_source), "m"),
            depth,
            Side::AtMost,
            per_reach(&|x| design.manhole_spacing(x.mm).value.map(|v| x.c.length - v * per_metre)),
        ),
    ];

    let of = |s: Option<&Series>, on: &[(&str, usize)], pick| s.and_then(|s| extreme(s, on.iter().copied(), pick));
    let runoff: Vec<(&str, usize)> = r
        .map(|r| m.subcatchments.iter().filter_map(|c| Some((c.id.as_str(), r.subcatch_idx(&c.id)?))).collect())
        .unwrap_or_default();
    let statistic = |name, unit: &str, value| Statistic { name, unit: unit.into(), value };
    let statistics = vec![
        statistic(
            "Greatest water depth at a node, outfalls excluded",
            len,
            of(node_series(NodeP::Depth), &inner, Pick::Greatest),
        ),
        statistic("Greatest flooding of a node", flow, of(node_series(NodeP::Flooding), &inner, Pick::Greatest)),
        statistic(
            "Greatest inflow of an outfall",
            flow,
            of(node_series(NodeP::TotalInflow), &outfalls, Pick::Greatest),
        ),
        statistic(
            "Greatest flow in a conduit (negative = against the drawn direction)",
            flow,
            of(link_series(LinkP::Flow), &all, Pick::Largest),
        ),
        statistic("Greatest velocity in a conduit", vel, of(link_series(LinkP::Velocity), &all, Pick::Largest)),
        statistic(
            "Greatest runoff of a subcatchment",
            flow,
            of(r.map(|r| r.subcatch_series(SubP::Runoff)), &runoff, Pick::Greatest),
        ),
    ];

    let timeline = r.map(|r| {
        let system = [
            (Sys::Rainfall, "Rainfall", q.rain_label()),
            (Sys::Runoff, "Runoff", flow),
            (Sys::TotalLateralInflow, "Total lateral inflow", flow),
            (Sys::Flooding, "Flooding lost for good", flow),
            (Sys::OutfallFlow, "Outfall flow", flow),
            (Sys::StoredVolume, "Stored volume", q.flow_unit().volume_label()),
        ];
        let mut head = vec!["Time".to_owned()];
        head.extend(system.iter().map(|(_, name, u)| format!("{name} [{u}]")));
        head.push(format!("Flooding of all nodes, ponding included [{flow}]"));
        head.extend([
            format!("Greatest water depth [{len}]"),
            "At node".into(),
            format!("Greatest velocity [{vel}]"),
            "In conduit".into(),
        ]);
        let mut t = Table { head, rows: Vec::new() };
        for p in 0..r.periods() {
            let mut row = vec![r.time_label(p)];
            row.extend(
                system
                    .iter()
                    .map(|(s, ..)| r.system.get(p, *s as usize).map_or_else(|| ABSENT.to_owned(), |v| fmt_trim(v, 3))),
            );
            let flooding = r.node_series(NodeP::Flooding);
            let sum: Option<f64> = inner.iter().map(|&(_, i)| flooding.get(p, i)).sum();
            row.push(sum.map_or_else(|| ABSENT.to_owned(), |v| fmt_trim(v, 3)));
            row.extend(at_period(r.node_series(NodeP::Depth), &inner, p, Pick::Greatest));
            row.extend(at_period(r.link_series(LinkP::Velocity), &all, p, Pick::Largest));
            t.rows.push(row);
        }
        t
    });
    let details = r.map_or_else(String::new, |r| {
        let mut t = Table::new(&["Balance", "Error [%]"]);
        for (name, v) in [
            ("Runoff", r.continuity.runoff),
            ("Flow routing", r.continuity.flow),
            ("Water quality", r.continuity.quality),
        ] {
            t.rows.push(vec![name.into(), fmt_trim(v, 3)]);
        }
        format!(
            "## Continuity errors\n\nFrom SWMM's own mass balance; 0 also when the process was not simulated.\n\n{}\n",
            t.markdown()
        )
    });

    let mut more_limits = String::new();
    let mut heights: Vec<i64> = sewers().map(|x| x.mm.round() as i64).collect();
    heights.sort_unstable();
    heights.dedup();
    if !heights.is_empty() {
        let mut t = Table::new(&[
            "Height [mm]",
            "Least slope [%]",
            "Greatest slope [%]",
            "Source of the slopes",
            "Greatest manhole spacing [m]",
            "Source of the spacing",
        ]);
        for h in heights {
            let ((low, high, source), spacing) = (design.slope_limits(h as f64), design.manhole_spacing(h as f64));
            t.rows.push(vec![
                h.to_string(), fmt_trim(low * 100.0, 3), fmt_trim(high * 100.0, 3), source.to_string(),
                spacing.value.map_or_else(|| "not set".into(), |v| fmt_trim(v, 1)), spacing.source.to_string(),
            ]);
        }
        more_limits = format!("## Limits by size of the sewers in this network\n\n{}\n", t.markdown());
    }

    let mut external = Vec::new();
    for g in &m.rain_gages {
        if let RainSource::File { path, .. } = &g.source {
            external.push(format!("{path} (rainfall of gage {})", g.id));
        }
    }
    external
        .extend(m.time_series.iter().filter_map(|t| t.file.as_ref().map(|f| format!("{f} (time series {})", t.id))));
    for (section, lines) in &m.extra_sections {
        let uses_file = |l: &&String| {
            section.eq_ignore_ascii_case("FILES") || l.to_ascii_uppercase().split_whitespace().any(|w| w == "FILE")
        };
        external.extend(
            lines
                .iter()
                .filter(|l| !l.trim_start().starts_with(';') && !l.trim().is_empty())
                .filter(uses_file)
                .map(|l| format!("{} (section {section})", l.trim())),
        );
    }

    let mut questions = Vec::new();
    let mut stations = String::new();
    for s in &m.lift_stations {
        let _ = writeln!(
            stations,
            "### Lift station {}\n\nWet well {}, pumps {}, force main {}.\n",
            s.id(),
            s.storage_node,
            s.pumps().collect::<Vec<_>>().join(", "),
            s.force_main
        );
        let mut t = Table::new(&["Input", "Value", "Unit", "Origin"]);
        t.rows.extend(
            input_table(&s.spec, m).into_iter().map(|i| vec![i.parameter.into(), i.value, i.unit.into(), i.origin]),
        );
        stations += &(t.markdown() + "\n");
        for f in review(s, m).into_iter().chain(r.and_then(|r| verify(s, r)).into_iter().flat_map(|v| v.findings)) {
            let _ = writeln!(stations, "- {}: {}", f.severity, f.message);
        }
        for i in missing_inputs(&s.spec, m) {
            let unit = if i.unit.is_empty() { String::new() } else { format!(" [{}]", i.unit) };
            questions.push(format!("Lift station {}: {}{unit}", s.id(), i.question));
        }
        stations.push('\n');
    }
    let open_ground = m.nodes().filter(|n| n.kind != Kind::Outfall && n.ground.raw.is_none()).count();
    if open_ground > 0 {
        questions.push(format!(
            "{open_ground} nodes have no ground level; cover was measured from their rim. What are the ground levels?"
        ));
    }

    let map = m.map_units.as_deref().unwrap_or("not stated");
    let snapshot = vec![
        ("Engine", "SWMM 5.2, drainage".to_owned()),
        (
            "Units",
            format!(
                "flow {flow}, length, depth and level {len}, velocity {vel}, area {}, rainfall {}",
                q.area_label(),
                q.rain_label()
            ),
        ),
        (
            "Routing and infiltration",
            format!("{}, {}", m.options.routing.display_name(), m.options.infiltration.display_name()),
        ),
        ("Conduit offsets in the file", format!("{} (levels in the CSV file are absolute)", m.options.link_offsets)),
        (
            "Elements",
            counts([
                (m.junctions.len(), "manhole"), (m.outfalls.len(), "outfall"), (m.storages.len(), "storage unit"),
                (m.dividers.len(), "divider"), (m.conduits.len(), "conduit"), (m.pumps.len(), "pump"),
                (m.orifices.len(), "orifice"), (m.weirs.len(), "weir"), (m.outlets.len(), "outlet"),
                (m.subcatchments.len(), "subcatchment"), (m.rain_gages.len(), "rain gage"),
            ]),
        ),
        ("Conduit length", format!("{} {len}", fmt_trim(m.conduits.iter().map(|c| c.length).sum(), 1))),
        (
            "Simulated period",
            format!(
                "{} {} to {} {}",
                m.options.start_date, m.options.start_time, m.options.end_date, m.options.end_time
            ),
        ),
        ("Coordinates", format!("{} Map units in the file: {map}.", position_text(m.settings.crs.as_ref()))),
    ];

    let mut json = serde_json::Map::new();
    let deepest =
        m.junctions.iter().map(|n| n.max_depth).fold(None, |a: Option<f64>, b| Some(a.map_or(b, |a| a.max(b))));
    for (k, v) in [
        ("flowUnits", json!(flow)),
        ("lengthUnit", json!(len)),
        ("velocityUnit", json!(vel)),
        ("routingModel", json!(m.options.routing.to_string())),
        ("manholeCount", json!(m.junctions.len())),
        ("outfallCount", json!(m.outfalls.len())),
        ("storageCount", json!(m.storages.len())),
        ("conduitCount", json!(m.conduits.len())),
        ("pumpCount", json!(m.pumps.len())),
        ("subcatchmentCount", json!(m.subcatchments.len())),
        ("totalLengthMeters", json!(round(m.conduits.iter().map(|c| c.length).sum::<f64>() * q.meters_per_length()))),
        ("maxManholeDepthMeters", json!(deepest.map(|d| round(d * q.meters_per_length())))),
        ("runoffContinuityErrorPercent", json!(r.map(|r| round(r.continuity.runoff)))),
        ("flowRoutingContinuityErrorPercent", json!(r.map(|r| round(r.continuity.flow)))),
        ("swmmReportWarnings", json!(r.map(|r| &r.warnings))),
        ("liftStations", json!(m.lift_stations.iter().map(|s| s.id()).collect::<Vec<_>>())),
    ] {
        json.insert(k.into(), v);
    }

    let ids: Vec<&str> = m.nodes().map(|n| n.id).collect();
    Dossier {
        water: false,
        engine: "SWMM",
        inp: crate::swmm::inp::write(m),
        snapshot,
        elements: elements(m, &reaches, r, period),
        times: (0..r.map_or(0, SwmmResults::periods)).map(time).collect(),
        outcome: sim.outcome(r.map(|r| (r.periods(), r.warnings.as_slice(), r.report.as_str()))),
        unknown,
        external,
        statistics,
        timeline,
        details,
        checks,
        boq: boq::for_swmm(m, design, &m.settings.rates),
        design: design.clone(),
        more_limits,
        stations,
        questions,
        json,
        elevation: elevation_lines(&m.elevation_metadata, &ids, &m.elevation_provenance),
        derived: m.elevation_metadata.clone(),
    }
}

/// One row per element. Empty cells do not apply to the kind of element.
fn elements(m: &SwmmModel, reaches: &[Reach], r: Option<&SwmmResults>, period: Option<usize>) -> Table {
    let q = m.options.flow_units;
    let (len, flow, vel) = (q.length_label(), q.label(), q.velocity_label());
    let shown = period.zip(r).map(|(p, r)| (p, r.time_label(p)));
    let mut head: Vec<String> =
        ["Kind", "ID", "From", "To", "X [map units]", "Y [map units]"].map(String::from).to_vec();
    head.extend(
        ["Invert", "Ground (survey or terrain)", "Ground (design)", "Rim", "Greatest depth"]
            .map(|n| format!("{n} [{len}]")),
    );
    head.extend([
        format!("Length [{len}]"),
        "Shape".into(),
        format!("Section height [{len}]"),
        format!("Section width [{len}]"),
        "Barrels".into(),
    ]);
    head.extend([
        "Manning n [s/m^(1/3)]".into(),
        format!("Invert at start [{len}]"),
        format!("Invert at end [{len}]"),
        "Slope [%]".into(),
    ]);
    head.extend([format!("Cover at start [{len}]"), format!("Cover at end [{len}]")]);
    head.extend([
        format!("Area [{}]", q.area_label()),
        "Impervious [%]".into(),
        format!("Subcatchment width [{len}]"),
        "Ground slope [%]".into(),
        "Details".into(),
    ]);
    let inputs = head.len();
    // Results: name, unit; each with its value at the chosen time, its extreme and the time of that.
    let results = [
        ("water depth", len),
        ("head", len),
        ("total inflow", flow),
        ("flooding", flow),
        ("flow (negative = To to From)", flow),
        ("velocity", vel),
        ("d/D", "-"),
        ("runoff", flow),
    ];
    for (name, unit) in results {
        if let Some((_, t)) = &shown {
            head.push(format!("{} at {t} [{unit}]", capital(name)));
        }
        head.extend([
            format!("Greatest {name} [{unit}]"),
            format!("Time of greatest {}", name.split(" (").next().unwrap_or(name)),
        ]);
    }
    let width = head.len();
    let each = 2 + usize::from(shown.is_some());
    let mut t = Table { head, rows: Vec::new() };
    let num = |v: Option<f64>| v.map(fmt_num).unwrap_or_default();
    let trim = |v: Option<f64>| v.map(|v| fmt_trim(v, 4)).unwrap_or_default();
    let blank = |n: usize| std::iter::repeat_n(String::new(), n);
    let triple = |series: Option<&Series>, i: Option<usize>, scale: Option<f64>| -> Vec<String> {
        let show = |v: Option<f64>| v.zip(scale).map_or_else(|| ABSENT.to_owned(), |(v, k)| fmt_trim(v * k, 4));
        let e = series.zip(i).and_then(|(s, i)| peak(s, i, Pick::Largest));
        let mut out: Vec<String> =
            shown.iter().map(|(p, _)| show(series.zip(i).and_then(|(s, i)| s.get(*p, i)))).collect();
        out.extend([show(e.map(|e| e.0)), e.zip(r).map_or_else(|| ABSENT.to_owned(), |(e, r)| r.time_label(e.1))]);
        out
    };

    let storage: HashMap<&str, String> = m
        .storages
        .iter()
        .map(|s| {
            let text = match &s.shape {
                StorageShape::Functional { a, b, c } => {
                    format!("area = {} depth^{} + {}", fmt_num(*a), fmt_num(*b), fmt_num(*c))
                }
                StorageShape::Tabular(c) => format!("storage curve {c}"),
                StorageShape::Geometric { keyword, params } => {
                    format!("{} {}", keyword.to_lowercase(), params.map(fmt_num).join(" "))
                }
            };
            (s.id.as_str(), text)
        })
        .chain(m.outfalls.iter().map(|f| (f.id.as_str(), format!("boundary {}", f.kind.keyword()))))
        .chain(m.dividers.iter().map(|d| (d.id.as_str(), format!("{} to {}", d.keyword, d.diverted_link))))
        .collect();
    for n in m.nodes() {
        let kind = match n.kind {
            Kind::Outfall => "Outfall",
            Kind::Storage => "Storage unit",
            Kind::Divider => "Divider",
            _ => "Manhole",
        };
        let mut row =
            vec![kind.to_owned(), n.id.to_owned(), String::new(), String::new(), fmt_num(n.pos.x), fmt_num(n.pos.y)];
        row.extend([num(Some(n.invert)), num(n.ground.raw), num(n.ground.design), num(n.rim()), num(n.max_depth)]);
        row.extend(blank(inputs - 1 - row.len()));
        row.push(storage.get(n.id).cloned().unwrap_or_default());
        let i = r.and_then(|r| r.node_idx(n.id));
        for p in [NodeP::Depth, NodeP::Head, NodeP::TotalInflow, NodeP::Flooding] {
            row.extend(triple(r.map(|r| r.node_series(p)), i, Some(1.0)));
        }
        row.extend(blank(width - row.len()));
        t.rows.push(row);
    }

    let mut link =
        |kind: &str, id: &str, ends: [&str; 2], section: Option<&XSection>, reach: Option<&Reach>, details: String| {
            let mut row = vec![kind.to_owned(), id.to_owned(), ends[0].to_owned(), ends[1].to_owned()];
            row.extend(blank(7));
            row.push(num(reach.map(|x| x.c.length)));
            let sized = section.filter(|s| !s.shape.uses_reference());
            row.push(section.map(|s| format!("{} {}", s.shape, s.reference).trim().to_owned()).unwrap_or_default());
            row.push(num(sized.map(|s| s.geom[0])));
            row.push(num(sized.map(|s| s.geom[1]).filter(|w| *w > 0.0)));
            row.push(section.map(|s| s.barrels.to_string()).unwrap_or_default());
            row.push(num(reach.map(|x| x.c.roughness)));
            row.extend([
                trim(reach.and_then(|x| x.inverts).map(|i| i.0)),
                trim(reach.and_then(|x| x.inverts).map(|i| i.1)),
            ]);
            row.push(trim(reach.and_then(|x| x.slope).map(|s| s * 100.0)));
            row.extend(reach.map_or([None; 2], |x| x.cover).map(trim));
            row.extend(blank(4));
            row.push(details);
            debug_assert_eq!(row.len(), inputs);
            let i = r.and_then(|r| r.link_idx(id));
            row.extend(blank(4 * each));
            row.extend(triple(r.map(|r| r.link_series(LinkP::Flow)), i, Some(1.0)));
            if reach.is_some() {
                row.extend(triple(r.map(|r| r.link_series(LinkP::Velocity)), i, Some(1.0)));
                let full = r.zip(i).and_then(|(r, i)| r.link_full_depth.get(i)).filter(|d| **d > 0.0);
                row.extend(triple(r.map(|r| r.link_series(LinkP::Depth)), i, full.map(|d| 1.0 / d)));
            }
            row.extend(blank(width - row.len()));
            t.rows.push(row);
        };
    for x in reaches {
        link("Conduit", &x.c.id, [&x.c.from, &x.c.to], Some(&x.c.section), Some(x), String::new());
    }
    for p in &m.pumps {
        let curve = if p.curve == "*" { "ideal pump".to_owned() } else { format!("pump curve {}", p.curve) };
        let text = format!(
            "{curve}, starts at depth {} {len}, stops at {} {len}",
            fmt_trim(p.startup_depth, 3),
            fmt_trim(p.shutoff_depth, 3)
        );
        link("Pump", &p.id, [&p.from, &p.to], None, None, text);
    }
    for o in &m.orifices {
        link(
            "Orifice",
            &o.id,
            [&o.from, &o.to],
            Some(&o.section),
            None,
            format!("{}, discharge coefficient {}", o.kind, fmt_trim(o.discharge_coeff, 4)),
        );
    }
    for w in &m.weirs {
        link(
            "Weir",
            &w.id,
            [&w.from, &w.to],
            Some(&w.section),
            None,
            format!("{}, discharge coefficient {}", w.kind, fmt_trim(w.discharge_coeff, 4)),
        );
    }
    for o in &m.outlets {
        link("Outlet", &o.id, [&o.from, &o.to], None, None, format!("{} {}", o.kind, o.params.join(" ")));
    }
    for c in &m.subcatchments {
        let mut row = vec!["Subcatchment".to_owned(), c.id.clone(), String::new(), c.outlet.clone()];
        let at = c.centroid();
        row.extend([trim(at.map(|p| p.x)), trim(at.map(|p| p.y))]);
        row.extend(blank(inputs - 5 - row.len()));
        row.extend([
            num(Some(c.area)),
            num(Some(c.imperv_pct)),
            num(Some(c.width)),
            num(Some(c.slope_pct)),
            format!("rain gage {}", c.rain_gage),
        ]);
        row.extend(blank(7 * each));
        row.extend(triple(
            r.map(|r| r.subcatch_series(SubP::Runoff)),
            r.and_then(|r| r.subcatch_idx(&c.id)),
            Some(1.0),
        ));
        t.rows.push(row);
    }
    t
}
