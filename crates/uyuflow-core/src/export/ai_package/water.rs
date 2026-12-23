//! Facts of a water supply network.


use serde_json::json;

use super::facts::{
    ABSENT, Check, Pick, Side, Statistic, Table, at_period, counts, extreme, limit, peak, round, samples,
};
use super::{Dossier, Simulation, elevation_lines, position_text};
use crate::analysis::standards::Criterion as C;
use crate::epanet::{EpanetModel, EpanetResults, PipeStatus, PumpStatus, QualityAnalysis, ValveStatus, ValveType};
use crate::epanet::results::LinkState;
use crate::export::boq;
use crate::series::{Series, format_clock};
use crate::units::FT_TO_M;
use crate::util::{fmt_num, fmt_trim};

pub(super) fn dossier(m: &EpanetModel, sim: Simulation<EpanetResults>, period: Option<usize>) -> Dossier {
    let q = m.hydraulics.flow_units;
    let p_unit = m.hydraulics.pressure_unit();
    let (len, dia, flow, vel, loss) =
        (q.length_label(), q.diameter_label(), q.label(), q.velocity_label(), q.unit_headloss_label());
    let r = sim.results();
    let time = |p: usize| r.map_or_else(String::new, |r| r.time_label(p));

    // Columns of the results that belong to each element; elements the results do not know have none.
    let junctions: Vec<(&str, usize)> = r
        .map(|r| m.junctions.iter().filter_map(|j| Some((j.id.as_str(), r.node_idx(&j.id)?))).collect())
        .unwrap_or_default();
    let open: Vec<(&str, usize)> = r
        .map(|r| {
            let pipes = m.pipes.iter().filter(|p| p.status != PipeStatus::Closed);
            pipes.filter_map(|p| Some((p.id.as_str(), r.link_idx(&p.id)?))).collect()
        })
        .unwrap_or_default();
    let unknown = r.map_or(0, |r| {
        m.nodes().filter(|n| r.node_idx(n.id).is_none()).count()
            + m.links().filter(|l| r.link_idx(l.id).is_none()).count()
    });

    let design = &m.settings.design;
    let metres = (p_unit.from_meters(1.0), p_unit.label());
    let speed = (if q.is_si() { 1.0 } else { 1.0 / FT_TO_M }, vel);
    let to_size = (1.0 / q.mm_per_diameter(), dia);
    let least_pressure = || samples(r.map(|r| &r.pressure), &junctions, Pick::Least);
    let checks = vec![
        Check::physical(
            ("negativePressureNodeIDs", "Negative pressure", "least pressure of each junction over the run"),
            p_unit.label(),
            Side::AtLeast,
            least_pressure(),
        ),
        Check::of(
            ("lowPressureNodeIDs", C::MinPressure.display_name(), "least pressure of each junction over the run"),
            limit(design, C::MinPressure),
            metres,
            Side::AtLeast,
            least_pressure(),
        ),
        Check::of(
            (
                "highPressureNodeIDs",
                C::MaxStaticPressure.display_name(),
                "greatest pressure of each junction over the run; no zero-demand case is simulated",
            ),
            limit(design, C::MaxStaticPressure),
            metres,
            Side::AtMost,
            samples(r.map(|r| &r.pressure), &junctions, Pick::Greatest),
        ),
        Check::of(
            ("highVelocityPipeIDs", C::MaxVelocity.display_name(), "greatest velocity of each open pipe over the run"),
            limit(design, C::MaxVelocity),
            speed,
            Side::AtMost,
            samples(r.map(|r| &r.velocity), &open, Pick::Greatest),
        ),
        Check::of(
            (
                "lowVelocityPipeIDs",
                "Minimum velocity is never reached",
                "greatest velocity of each open pipe over the run",
            ),
            limit(design, C::MinVelocity),
            speed,
            Side::AtLeast,
            samples(r.map(|r| &r.velocity), &open, Pick::Greatest),
        ),
        // Metres per kilometre and feet per thousand feet are the same ratio.
        Check::of(
            (
                "highHeadlossPipeIDs",
                C::MaxUnitHeadloss.display_name(),
                "greatest unit head loss of each open pipe over the run",
            ),
            limit(design, C::MaxUnitHeadloss),
            (1.0, loss),
            Side::AtMost,
            samples(r.map(|r| &r.unit_headloss), &open, Pick::Largest),
        ),
        Check::of(
            ("undersizedMainPipeIDs", C::MinMainDiameter.display_name(), "diameter of each pipe in the model"),
            limit(design, C::MinMainDiameter),
            to_size,
            Side::AtLeast,
            Ok(m.pipes.iter().map(|p| (p.id.clone(), p.diameter, None)).collect()),
        ),
        Check::of(
            ("oldWaterNodeIDs", C::MaxWaterAge.display_name(), "greatest water age of each junction over the run"),
            limit(design, C::MaxWaterAge),
            (1.0, "h"),
            Side::AtMost,
            if m.quality.analysis == QualityAnalysis::Age {
                samples(r.map(|r| &r.node_quality), &junctions, Pick::Greatest)
            } else {
                Err("Water age was not simulated.".into())
            },
        ),
        Check::of(
            ("lowFirePressureNodeIDs", C::FirePressure.display_name(), "pressure while a fire is fought"),
            limit(design, C::FirePressure),
            metres,
            Side::AtLeast,
            Err("This package contains no fire flow simulation.".into()),
        ),
        Check::of(
            ("shallowMainPipeIDs", C::MainCover.display_name(), "ground above the pipe"),
            limit(design, C::MainCover),
            (1.0 / q.meters_per_length(), len),
            Side::AtLeast,
            Err("An EPANET model has no pipe levels.".into()),
        ),
    ];

    let of = |f: fn(&EpanetResults) -> &Series, on: &[(&str, usize)], pick| {
        r.and_then(|r| extreme(f(r), on.iter().copied(), pick))
    };
    let statistics = vec![
        Statistic {
            name: "Least pressure at a junction",
            unit: p_unit.label().into(),
            value: of(|r| &r.pressure, &junctions, Pick::Least),
        },
        Statistic {
            name: "Greatest pressure at a junction",
            unit: p_unit.label().into(),
            value: of(|r| &r.pressure, &junctions, Pick::Greatest),
        },
        Statistic {
            name: "Greatest flow in an open pipe (negative = against the drawn direction)",
            unit: flow.into(),
            value: of(|r| &r.flow, &open, Pick::Largest),
        },
        Statistic {
            name: "Greatest velocity in an open pipe",
            unit: vel.into(),
            value: of(|r| &r.velocity, &open, Pick::Greatest),
        },
        Statistic {
            name: "Greatest unit head loss in an open pipe",
            unit: loss.into(),
            value: of(|r| &r.unit_headloss, &open, Pick::Largest),
        },
    ];

    let timeline = r.map(|r| {
        let mut t = Table {
            head: vec![
                "Time".into(),
                format!("Demand of all junctions [{flow}]"),
                format!("Least pressure [{}]", p_unit.label()),
                "At junction".into(),
                format!("Mean pressure [{}]", p_unit.label()),
                format!("Greatest pressure [{}]", p_unit.label()),
                "At junction".into(),
                format!("Greatest velocity [{vel}]"),
                "In pipe".into(),
            ],
            rows: Vec::new(),
        };
        for p in 0..r.periods() {
            let sum = |s: &Series| junctions.iter().filter_map(|(_, i)| s.get(p, *i)).sum::<f64>();
            let mean = if junctions.is_empty() {
                ABSENT.into()
            } else {
                fmt_trim(sum(&r.pressure) / junctions.len() as f64, 3)
            };
            let mut row = vec![r.time_label(p), fmt_trim(sum(&r.demand), 3)];
            row.extend(at_period(&r.pressure, &junctions, p, Pick::Least));
            row.push(mean);
            row.extend(at_period(&r.pressure, &junctions, p, Pick::Greatest));
            row.extend(at_period(&r.velocity, &open, p, Pick::Greatest));
            t.rows.push(row);
        }
        t
    });

    let mut details = String::new();
    if let Some(r) = r.filter(|r| !r.energy.is_empty()) {
        let volume = if q.is_si() { "kWh/m³" } else { "kWh/Mgal" };
        let mut t =
            Table::new(&["Pump", "Time in use [%]", "Mean efficiency [%]", "Mean power [kW]", "Greatest power [kW]"]);
        t.head.push(format!("Energy per volume [{volume}]"));
        for e in &r.energy {
            let n = |v: f64| fmt_trim(v, 3);
            t.rows.push(vec![
                e.pump.clone(),
                n(e.utilization_pct),
                n(e.efficiency_pct),
                n(e.average_kw),
                n(e.peak_kw),
                n(e.kwh_per_volume),
            ]);
        }
        details = format!("## Pump energy\n\nFrom EPANET's own accounting.\n\n{}\n", t.markdown());
    }

    let mut questions = Vec::new();
    let dry = m.junctions.iter().filter(|j| j.base_demand() == 0.0).count();
    if dry > 0 {
        questions.push(format!("{dry} of {} junctions have no base demand. Is that intended?", m.junctions.len()));
    }
    let map = m.backdrop.file.trim();
    let quality = match m.quality.analysis {
        QualityAnalysis::None => "not simulated".to_owned(),
        a => format!("{a}, {}", m.quality.unit()),
    };
    let snapshot = vec![
        ("Engine", "EPANET 2.3, pressurised water supply".to_owned()),
        (
            "Units",
            format!(
                "flow {flow}, pressure {}, length and elevation {len}, diameter {dia}, velocity {vel}, unit head loss \
                {loss}",
                p_unit.label()
            ),
        ),
        (
            "Head loss formula and demand model",
            format!("{}, {}", m.hydraulics.headloss.display_name(), m.hydraulics.demand_model.display_name()),
        ),
        (
            "Elements",
            counts([
                (m.junctions.len(), "junction"), (m.reservoirs.len(), "reservoir"), (m.tanks.len(), "tank"),
                (m.pipes.len(), "pipe"), (m.pumps.len(), "pump"), (m.valves.len(), "valve"),
            ]),
        ),
        ("Pipe length", format!("{} {len}", fmt_trim(m.pipes.iter().map(|p| p.length).sum(), 1))),
        (
            "Simulated duration",
            if m.times.duration > 0 {
                format!("{} h", format_clock(m.times.duration))
            } else {
                "single period (steady state)".into()
            },
        ),
        ("Water quality", quality),
        ("Coordinates", position_text(m.settings.crs.as_ref())),
    ];

    let mut json = serde_json::Map::new();
    for (k, v) in [
        ("headlossFormula", json!(m.hydraulics.headloss.to_string())),
        ("flowUnits", json!(flow)),
        ("lengthUnit", json!(len)),
        ("pressureUnit", json!(p_unit.label())),
        ("velocityUnit", json!(vel)),
        ("junctionCount", json!(m.junctions.len())),
        ("reservoirCount", json!(m.reservoirs.len())),
        ("tankCount", json!(m.tanks.len())),
        ("pipeCount", json!(m.pipes.len())),
        ("pumpCount", json!(m.pumps.len())),
        ("valveCount", json!(m.valves.len())),
        ("totalLengthMeters", json!(round(m.pipes.iter().map(|p| p.length).sum::<f64>() * q.meters_per_length()))),
        ("minOperatingPressureLimit", json!(design.value(C::MinPressure).map(|v| round(v * metres.0)))),
        ("maxStaticPressureLimit", json!(design.value(C::MaxStaticPressure).map(|v| round(v * metres.0)))),
        ("minVelocityLimit", json!(design.value(C::MinVelocity).map(|v| round(v * speed.0)))),
        ("maxVelocityLimit", json!(design.value(C::MaxVelocity).map(|v| round(v * speed.0)))),
        ("minObservedPressure", json!(statistics[0].value.as_ref().map(|e| round(e.value)))),
        ("maxObservedPressure", json!(statistics[1].value.as_ref().map(|e| round(e.value)))),
        ("maxObservedVelocity", json!(statistics[3].value.as_ref().map(|e| round(e.value.abs())))),
        ("maxObservedUnitHeadloss", json!(statistics[4].value.as_ref().map(|e| round(e.value.abs())))),
        ("epanetReportWarnings", json!(r.map(|r| &r.warnings))),
    ] {
        json.insert(k.into(), v);
    }

    let ids: Vec<&str> = m.nodes().map(|n| n.id).collect();
    Dossier {
        water: true,
        engine: "EPANET",
        inp: crate::epanet::inp::write(m),
        snapshot,
        elements: elements(m, r, period),
        times: (0..r.map_or(0, EpanetResults::periods)).map(time).collect(),
        outcome: sim.outcome(r.map(|r| (r.periods(), r.warnings.as_slice(), r.report.as_str()))),
        unknown,
        external: if map.is_empty() {
            Vec::new()
        } else {
            vec![format!("{map} (map background, not used in the calculation)")]
        },
        statistics,
        timeline,
        details,
        checks,
        boq: boq::for_epanet(m, design, &m.settings.rates),
        design: design.clone(),
        more_limits: String::new(),
        stations: String::new(),
        questions,
        json,
        elevation: elevation_lines(&m.elevation_metadata, &ids, &m.elevation_provenance),
        derived: m.elevation_metadata.clone(),
    }
}

/// One row per element. Empty cells do not apply to the kind of element.
fn elements(m: &EpanetModel, r: Option<&EpanetResults>, period: Option<usize>) -> Table {
    let q = m.hydraulics.flow_units;
    let (len, flow, vel, loss, p_unit) = (
        q.length_label(),
        q.label(),
        q.velocity_label(),
        q.unit_headloss_label(),
        m.hydraulics.pressure_unit().label(),
    );
    let mut head: Vec<String> =
        ["Kind", "ID", "From", "To", "X [map units]", "Y [map units]"].map(String::from).to_vec();
    head.extend([
        format!("Elevation or total head [{len}]"),
        format!("Base demand [{flow}]"),
        format!("Length [{len}]"),
        format!("Diameter [{}]", q.diameter_label()),
        format!("Roughness [{}]", m.hydraulics.headloss),
        "Minor loss coefficient [-]".into(),
        "Initial status".into(),
        "Setting".into(),
        "Tag".into(),
    ]);
    let inputs = head.len();
    let shown = period.zip(r).map(|(p, r)| (p, r.time_label(p)));
    if let Some((_, t)) = &shown {
        head.extend([
            format!("Demand at {t} [{flow}]"),
            format!("Head at {t} [{len}]"),
            format!("Pressure at {t} [{p_unit}]"),
            format!("Flow at {t} [{flow}]"),
            format!("Velocity at {t} [{vel}]"),
            format!("Unit head loss at {t} [{loss}]"),
            format!("Status at {t}"),
        ]);
    }
    for (name, unit) in [
        ("Least head", len), ("Greatest head", len), ("Least pressure", p_unit), ("Greatest pressure", p_unit),
        ("Greatest flow (negative = To to From)", flow), ("Greatest velocity", vel), ("Greatest unit head loss", loss),
    ] {
        head.extend([
            format!("{name} [{unit}]"),
            format!("Time of {}", name.split(" (").next().unwrap_or(name).to_lowercase()),
        ]);
    }
    let width = head.len();
    let num = |v: f64| fmt_num(v);
    let result = |v: Option<f64>| v.filter(|v| v.is_finite()).map_or_else(|| ABSENT.to_owned(), |v| fmt_trim(v, 4));
    let peaks = |s: Option<&Series>, i: Option<usize>, pick: Pick| {
        let e = s.zip(i).and_then(|(s, i)| peak(s, i, pick));
        [result(e.map(|e| e.0)), e.zip(r).map_or_else(|| ABSENT.to_owned(), |(e, r)| r.time_label(e.1))]
    };
    let blank = |n: usize| std::iter::repeat_n(String::new(), n);
    let mut t = Table { head, rows: Vec::new() };

    let mut node =
        |kind: &str, id: &str, x: f64, y: f64, level: f64, demand: Option<f64>, setting: String, tag: &str| {
            let mut row =
                vec![kind.to_owned(), id.to_owned(), String::new(), String::new(), num(x), num(y), num(level)];
            row.push(demand.map(num).unwrap_or_default());
            row.extend(blank(5));
            row.extend([setting, tag.to_owned()]);
            debug_assert_eq!(row.len(), inputs);
            let i = r.and_then(|r| r.node_idx(id));
            // Pressure of tanks and reservoirs is their water depth; the head says the same without confusion.
            let junction = kind == "Junction";
            if let Some((p, _)) = &shown {
                let at = |s: fn(&EpanetResults) -> &Series| result(r.zip(i).and_then(|(r, i)| s(r).get(*p, i)));
                row.extend([
                    at(|r| &r.demand),
                    at(|r| &r.head),
                    if junction { at(|r| &r.pressure) } else { String::new() },
                ]);
                row.extend(blank(4));
            }
            for pick in [Pick::Least, Pick::Greatest] {
                row.extend(peaks(r.map(|r| &r.head), i, pick));
            }
            for pick in [Pick::Least, Pick::Greatest] {
                row.extend(if junction { peaks(r.map(|r| &r.pressure), i, pick) } else { Default::default() });
            }
            row.extend(blank(width - row.len()));
            t.rows.push(row);
        };
    for j in &m.junctions {
        node("Junction", &j.id, j.x, j.y, j.elevation, Some(j.base_demand()), String::new(), &j.tag);
    }
    for v in &m.reservoirs {
        node("Reservoir", &v.id, v.x, v.y, v.head, None, String::new(), &v.tag);
    }
    for v in &m.tanks {
        let n = |v: f64| fmt_trim(v, 3);
        let level = format!(
            "levels {} to {} {len}, initially {} {len}, diameter {} {len}",
            n(v.min_level),
            n(v.max_level),
            n(v.init_level),
            n(v.diameter)
        );
        node("Tank", &v.id, v.x, v.y, v.elevation, None, level, &v.tag);
    }

    let mut link =
        |kind: &str, id: &str, ends: [&str; 2], sizes: [Option<f64>; 4], status: String, setting: String, tag: &str| {
            let mut row = vec![kind.to_owned(), id.to_owned(), ends[0].to_owned(), ends[1].to_owned()];
            row.extend(blank(4));
            row.extend(sizes.map(|v| v.map(num).unwrap_or_default()));
            row.extend([status, setting, tag.to_owned()]);
            debug_assert_eq!(row.len(), inputs);
            let i = r.and_then(|r| r.link_idx(id));
            if let Some((p, _)) = &shown {
                let at = |s: fn(&EpanetResults) -> &Series| result(r.zip(i).and_then(|(r, i)| s(r).get(*p, i)));
                row.extend(blank(3));
                row.extend([at(|r| &r.flow), at(|r| &r.velocity), at(|r| &r.unit_headloss)]);
                row.push(
                    r.and_then(|r| r.link_state(id, *p))
                        .map_or(ABSENT, |s| match s {
                            LinkState::Closed => "closed",
                            LinkState::Open => "open",
                            LinkState::Active => "active",
                        })
                        .to_owned(),
                );
            }
            row.extend(blank(8));
            row.extend(peaks(r.map(|r| &r.flow), i, Pick::Largest));
            row.extend(peaks(r.map(|r| &r.velocity), i, Pick::Greatest));
            row.extend(peaks(r.map(|r| &r.unit_headloss), i, Pick::Largest));
            t.rows.push(row);
        };
    for p in &m.pipes {
        let sizes = [Some(p.length), Some(p.diameter), Some(p.roughness), Some(p.minor_loss)];
        link("Pipe", &p.id, [&p.start, &p.end], sizes, p.status.to_string(), String::new(), &p.tag);
    }
    for p in &m.pumps {
        let own = p.speed.unwrap_or(1.0);
        let (status, speed) = match p.status {
            PumpStatus::Open => ("Open", own),
            PumpStatus::Closed => ("Closed", own),
            PumpStatus::Speed(v) => ("Open", v),
        };
        let drive = match p.power {
            Some(v) => format!("constant power {} {}", fmt_trim(v, 3), if q.is_si() { "kW" } else { "hp" }),
            None if p.head_curve.is_empty() => "no curve".into(),
            None => format!("head curve {}", p.head_curve),
        };
        link(
            "Pump",
            &p.id,
            [&p.start, &p.end],
            [None; 4],
            status.into(),
            format!("{drive}, relative speed {}", fmt_trim(speed, 3)),
            &p.tag,
        );
    }
    for v in &m.valves {
        let s = fmt_trim(v.setting, 4);
        let setting = match v.kind {
            ValveType::Prv | ValveType::Psv | ValveType::Pbv => format!("{} {s} {p_unit}", v.kind),
            ValveType::Fcv => format!("{} {s} {flow}", v.kind),
            ValveType::Tcv => format!("{} loss coefficient {s}", v.kind),
            ValveType::Pcv => format!("{} {s} % open", v.kind),
            ValveType::Gpv => format!("{} head loss curve {}", v.kind, v.curve),
        };
        let status = match v.status {
            ValveStatus::None => "Controlled by its setting",
            ValveStatus::Open => "Open",
            ValveStatus::Closed => "Closed",
        };
        link(
            "Valve",
            &v.id,
            [&v.start, &v.end],
            [None, Some(v.diameter), None, Some(v.minor_loss)],
            status.into(),
            setting,
            &v.tag,
        );
    }
    t
}
