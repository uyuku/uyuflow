//! Review of SWMM networks.

use std::collections::{HashMap, HashSet};

use super::{Element, Fix, LimitRef, Net, Report, ReviewOptions, Rule, first_not_rising, solver_warnings, spatial};
use crate::analysis::graph::UNREACHED;
use crate::analysis::standards::Criterion;
use crate::analysis::trace::columns;
use crate::swmm::lift_station;
use crate::swmm::model::{
    OutfallKind, RainSource, RoutingModel, StorageShape, SwmmElementKind, SwmmElementRef, SwmmModel, XSection,
    XsectShape, slope_of,
};
use crate::swmm::results::{SwmmLinkParameter, SwmmNodeParameter, SwmmResults};
use crate::units::FT_TO_M;
use crate::util::fmt_trim;

/// Reviews the input data and, when `results` are given, the simulation. The results must belong
/// to the network in its present state.
pub fn review_swmm(m: &SwmmModel, results: Option<&SwmmResults>, options: &ReviewOptions) -> Report {
    let mut r = Report::default();
    if m.node_count() + m.link_count() == 0 {
        r.add(Rule::Empty, Vec::new(), "There is nothing to simulate.").hint("Draw or import a network.");
        return r;
    }
    let net = Net::swmm(m, options);
    let s = Sewer::new(m, &net);
    net.identifiers(SwmmModel::MAX_ID, &mut r);
    net.ends(m.links().map(|l| (l.from, l.to)), &mut r);
    connectivity(m, &net, &mut r);
    values(m, &net, &mut r);
    references(m, &net, &mut r);
    period(m, &mut r);
    spatial::check(&net, &mut r);
    let levels: Vec<Option<f64>> = m.nodes().map(|n| n.ground.raw).collect();
    net.elevations(&m.elevation_metadata, &m.elevation_provenance, &levels, &mut r);
    levels_and_slopes(m, &net, &s, &mut r);
    design(m, &net, &s, &mut r);
    match results {
        Some(res) => simulation(m, &net, &s, res, &mut r),
        None => r.skip(
            "Flooding, surcharge, fullness, velocities and continuity",
            "There are no results. Run the simulation.",
        ),
    }
    lift_stations(m, &mut r);
    r.finish()
}

/// Findings of the lift station audit.
fn lift_stations(m: &SwmmModel, r: &mut Report) {
    let mut designed: HashSet<&str> = HashSet::new();
    for s in &m.lift_stations {
        designed.extend(s.pumps());
        for f in lift_station::review(s, m) {
            let rule = match f.severity {
                lift_station::Severity::Error => Rule::StationError,
                lift_station::Severity::Warning => Rule::StationWarning,
                lift_station::Severity::Info => Rule::StationNote,
            };
            let source = f.source.map_or(String::new(), |s| format!(" ({s})"));
            r.add(rule, vec![Element::Item("Lift station", s.id().to_owned())], format!("{}{source}.", f.message))
                .hint("Open the station in the lift station design.");
        }
    }
    let other: Vec<&str> = m.pumps.iter().map(|p| p.id.as_str()).filter(|id| !designed.contains(id)).collect();
    if !other.is_empty() {
        r.skip("Pump cycles, wet well and force main", format!(
            "These pumps do not belong to a designed lift station: {}.", other.join(", ")
        ));
    }
}

/// A conduit with usable ends; elevations in project units.
struct Run {
    from: usize,
    to: usize,
    upper: f64,
    lower: f64,
    height: f64,
    /// Drop over horizontal length, as SWMM computes it.
    slope: Option<f64>,
    /// Not a pressure pipe.
    gravity: bool,
    /// Gravity flow in a closed section: the limits for sewers apply.
    sewer: bool,
}

struct Sewer {
    /// In conduit order.
    runs: Vec<Option<Run>>,
    invert: Vec<f64>,
    depth: Vec<Option<f64>>,
    /// Ground level: raw ground when known, otherwise the rim.
    ground: Vec<Option<f64>>,
    /// Highest pipe crown at each node.
    crown: Vec<Option<f64>>,
}

impl Sewer {
    fn new(m: &SwmmModel, net: &Net) -> Self {
        let g = &net.graph;
        let invert: Vec<f64> = m.nodes().map(|n| n.invert).collect();
        // Conduits that a pump feeds are pressure pipes even when drawn as circular ones.
        let mains: HashSet<&str> = m.lift_stations.iter().map(|s| s.force_main.as_str()).collect();
        let pumped: HashSet<usize> = m.pumps.iter().filter_map(|p| g.node(&p.to)).collect();
        let runs: Vec<Option<Run>> = m.conduits.iter().enumerate().map(|(l, c)| {
            let (from, to) = g.ends[l].filter(|(a, b)| a != b)?;
            let upper = m.offset_elevation(invert[from], c.in_offset);
            let lower = m.offset_elevation(invert[to], c.out_offset);
            let drop = upper - lower;
            let pressure = c.section.shape == XsectShape::ForceMain || mains.contains(c.id.as_str())
                || pumped.contains(&from) && drop < 0.0;
            let gravity = !pressure && c.section.shape != XsectShape::Dummy;
            let sewer = gravity && !c.section.shape.is_open();
            Some(Run { from, to, upper, lower, height: c.section.height(), slope: slope_of(drop, c.length), gravity, sewer })
        }).collect();
        let mut crown = vec![None::<f64>; invert.len()];
        for r in runs.iter().flatten() {
            for (n, z) in [(r.from, r.upper + r.height), (r.to, r.lower + r.height)] {
                crown[n] = Some(crown[n].map_or(z, |c| c.max(z)));
            }
        }
        Self {
            runs, invert, crown,
            depth: m.nodes().map(|n| n.max_depth).collect(),
            ground: m.nodes().map(|n| n.ground.raw.or(n.rim().filter(|_| n.max_depth.is_some_and(|d| d > 0.0)))).collect(),
        }
    }
}

fn connectivity(m: &SwmmModel, net: &Net, r: &mut Report) {
    let g = &net.graph;
    let n = g.nodes.len();
    let (nj, no, ns) = (m.junctions.len(), m.outfalls.len(), m.storages.len());
    let is_outfall = |i: usize| (nj..nj + no).contains(&i);
    let is_storage = |i: usize| (nj + no..nj + no + ns).contains(&i);
    let is_divider = |i: usize| i >= nj + no + ns;
    let dynamic = m.options.routing == RoutingModel::DynamicWave;
    let routing = m.options.routing.display_name().to_lowercase();
    if no == 0 {
        r.add(Rule::NoOutfall, Vec::new(), "The solver stops with error 145: the water has nowhere to go.")
            .hint("Turn the lowest node into an outfall.");
    }
    let lone: Vec<usize> = (0..n).filter(|&i| g.degree(i) == 0).collect();
    for &i in &lone {
        r.add(Rule::UnlinkedNode, net.node(i), "No link is connected to it.").hint("Connect it or delete it.");
    }

    // Conduits may flow either way under dynamic wave routing, everything else only as drawn.
    let nc = m.conduits.len();
    // An infiltration basin is an end of the network too.
    let basins = m.storages.iter().enumerate().filter(|(_, s)| s.seepage.is_some()).map(|(i, _)| nj + no + i);
    let back = g.reach((nj..nj + no).chain(basins), |l, down, _| dynamic && l < nc || g.ends[l].is_some_and(|(_, b)| b == down));
    let stuck: Vec<usize> = (0..n).filter(|&i| back[i] == UNREACHED && g.degree(i) > 0).collect();
    if no > 0 && !stuck.is_empty() {
        let lost = |i: usize| back[i] == UNREACHED;
        let (part, parts) = g.components(|l| g.ends[l].is_some_and(|(a, b)| lost(a) && lost(b)));
        let mut groups = vec![Vec::new(); parts];
        for &i in &stuck {
            groups[part[i]].push(i);
        }
        for v in groups.into_iter().filter(|v| !v.is_empty()) {
            r.add(Rule::NoRoute, net.all_nodes(v.iter().copied()), format!(
                "Water from {} nodes cannot reach an outfall.", v.len()
            )).hint("Connect this part downstream or correct the direction of its links.");
        }
    }

    let leaving = |i: usize| {
        g.neighbors(i).iter().map(|(l, _)| *l).filter(move |l| g.ends[*l].is_some_and(|(a, _)| a == i))
    };
    for i in nj..nj + no {
        let out: Vec<usize> = leaving(i).collect();
        if g.degree(i) > 1 || !dynamic && !out.is_empty() {
            let f = r.add(Rule::OutfallLinks, net.node(i), format!(
                "The solver stops with error 141: the outfall has {} links, {} of them leaving it. One incoming link is \
                 allowed.",
                g.degree(i), out.len()
            ));
            f.hint("Join the pipes in a manhole just before the outfall, or reverse the link.");
            if let ([l], 1) = (&out[..], g.degree(i)) {
                f.fix(Fix::ReverseLink { link: g.links[*l].clone() });
            }
        }
    }
    let kinds: Vec<SwmmElementKind> = m.links().map(|l| l.kind).collect();
    let dummy = |l: usize| match kinds[l] {
        SwmmElementKind::Conduit => m.conduits[l].section.shape == XsectShape::Dummy,
        SwmmElementKind::Pump => matches!(m.pumps[l - nc].curve.as_str(), "" | "*"),
        _ => false,
    };
    if dynamic {
        for i in 0..n {
            let out: Vec<usize> = leaving(i).collect();
            if out.len() > 1 && let Some(&l) = out.iter().find(|l| dummy(**l)) {
                let mut e = net.node(i);
                e.extend(net.link(l));
                r.add(Rule::DummyLink, e, format!(
                    "The solver stops with error 134: {} must be the only link leaving {}.",
                    net.links[l].label(), net.nodes[i].label()
                )).hint("Give the pump a curve or the conduit a cross section.");
            }
        }
        return;
    }

    for i in 0..n {
        let out = leaving(i).count();
        if is_divider(i) {
            let d = &m.dividers[i - nj - no - ns];
            let known = leaving(i).any(|l| g.links[l].eq_ignore_ascii_case(&d.diverted_link));
            if out > 2 || !known {
                r.add(Rule::DividerLinks, net.node(i), format!(
                    "The divider needs two outgoing links, one of them the diverted link \"{}\"; it has {out}.",
                    d.diverted_link
                )).hint("Connect the second outgoing link and select it as the diverted one.");
            }
        } else if out > 1 && !is_storage(i) && !is_outfall(i) {
            r.add(Rule::MoreOutlets, net.node(i), format!(
                "The solver stops with error 133: {out} links leave the node, and {routing} routing allows one."
            )).hint("Choose dynamic wave routing, or use a flow divider.");
        }
    }
    for l in nc + m.pumps.len()..g.links.len() {
        if let Some((a, _)) = g.ends[l].filter(|(a, _)| !is_storage(*a)) {
            r.add(Rule::Regulator, net.link(l), format!(
                "The solver stops with error 139: with {routing} routing an orifice, weir or outlet must leave a storage \
                 unit, not {}.",
                net.nodes[a].label()
            )).hint("Choose dynamic wave routing or turn the node into a storage unit.");
        }
    }
    // Nodes that remain after stripping all sources and sinks again and again lie on or between loops.
    let mut degree = vec![(0usize, 0usize); n];
    for &(a, b) in g.ends.iter().flatten().filter(|(a, b)| a != b) {
        degree[a].1 += 1;
        degree[b].0 += 1;
    }
    let mut gone = vec![false; n];
    let mut queue: Vec<usize> = (0..n).filter(|&i| degree[i].0 == 0 || degree[i].1 == 0).collect();
    while let Some(i) = queue.pop() {
        if std::mem::replace(&mut gone[i], true) {
            continue;
        }
        for &(l, o) in g.neighbors(i) {
            let Some((a, _)) = g.ends[l].filter(|(a, b)| a != b && !gone[o]) else { continue };
            let left = if a == i { &mut degree[o].0 } else { &mut degree[o].1 };
            *left -= 1;
            if *left == 0 {
                queue.push(o);
            }
        }
    }
    let ring: Vec<usize> = (0..n).filter(|&i| !gone[i]).collect();
    if !ring.is_empty() {
        r.add(Rule::Loop, net.all_nodes(ring.iter().copied()), format!(
            "The solver stops with error 131: links form a loop through these {} nodes, which {routing} routing cannot \
             solve.", ring.len()
        )).hint("Choose dynamic wave routing or correct the direction of a link.");
    }
}

/// Whether SWMM can build a cross section from these dimensions.
fn section_problem(s: &XSection) -> Option<String> {
    use XsectShape::{Circular, Dummy, ForceMain, RectClosed, RectOpen, Trapezoidal, Triangular};
    let bad = match s.shape {
        Dummy => false,
        x if x.uses_reference() => s.reference.is_empty(),
        Circular | ForceMain | RectClosed | RectOpen | Trapezoidal | Triangular => s.full_section().is_none(),
        _ => !(s.geom[0] > 0.0),
    } || s.geom.iter().any(|v| !v.is_finite());
    (bad || s.shape == ForceMain && !(s.geom[1] > 0.0)).then(|| {
        let g = s.geom.iter().map(|v| fmt_trim(*v, 3)).collect::<Vec<_>>().join(", ");
        format!("cross section {} with dimensions {g} (error 211)", s.shape)
    })
}

fn values(m: &SwmmModel, net: &Net, r: &mut Report) {
    for (l, c) in m.conduits.iter().enumerate() {
        let mut wrong = Vec::new();
        if !(c.length > 0.0 && c.length.is_finite()) {
            wrong.push(format!("length {} (error 111)", fmt_trim(c.length, 3)));
        }
        // Natural channels and streets take their roughness from the section.
        let own = !matches!(c.section.shape, XsectShape::Irregular | XsectShape::Street | XsectShape::Dummy);
        if own && !(c.roughness > 0.0 && c.roughness.is_finite()) {
            wrong.push(format!("Manning's n {} (error 113)", fmt_trim(c.roughness, 4)));
        }
        if c.section.barrels == 0 {
            wrong.push("no barrels (error 114)".into());
        }
        wrong.extend(section_problem(&c.section));
        if !wrong.is_empty() {
            r.add(Rule::InvalidValue, net.link(l), format!("The solver does not accept: {}.", wrong.join(", ")))
                .hint("Enter values above zero.");
        }
        if own && c.section.shape != XsectShape::ForceMain && c.roughness > 0.0 && !(0.005..=0.2).contains(&c.roughness) {
            r.add(Rule::Roughness, net.link(l), format!(
                "Manning's n of {} is unusual (about 0.005 to 0.2).", fmt_trim(c.roughness, 5)
            )).hint("Pipes usually have 0.009 to 0.017.");
        }
        let mm = c.section.height() * m.options.flow_units.meters_per_length() * 1000.0;
        if c.section.shape.is_round() && mm > 0.0 && !(50.0..=10_000.0).contains(&mm) {
            r.add(Rule::Diameter, net.link(l), format!(
                "The diameter is {} {}.", fmt_trim(c.section.height(), 3), m.options.flow_units.length_label()
            )).hint("SWMM expects diameters in metres or feet, not in millimetres or inches.");
        }
    }
    let first = m.conduits.len();
    for (i, p) in m.pumps.iter().enumerate() {
        if p.startup_depth > 0.0 && p.startup_depth <= p.shutoff_depth {
            r.add(Rule::PumpDepths, net.link(first + i), format!(
                "The solver stops with error 122: the start depth {} is not above the stop depth {}.",
                fmt_trim(p.startup_depth, 3), fmt_trim(p.shutoff_depth, 3)
            )).hint("Raise the start depth.");
        }
    }
    // Invert, maximum, initial and surcharge depth in node order.
    let depths = m.junctions.iter().map(|n| [n.invert, n.max_depth, n.init_depth, n.surcharge_depth])
        .chain(m.outfalls.iter().map(|n| [n.invert, 0.0, 0.0, 0.0]))
        .chain(m.storages.iter().map(|n| [n.invert, n.max_depth, n.init_depth, n.surcharge_depth]))
        .chain(m.dividers.iter().map(|n| [n.invert, n.max_depth, n.init_depth, n.surcharge_depth]));
    for (i, d) in depths.enumerate() {
        let [_, most, start, surcharge] = d;
        if d.iter().any(|v| !v.is_finite()) || d[1..].iter().any(|v| *v < 0.0) {
            r.add(Rule::InvalidValue, net.node(i), "The invert or a depth is not a usable number.")
                .hint("Depths must not be negative.");
        } else if most > 0.0 && start > most + surcharge {
            r.add(Rule::InitialDepth, net.node(i), format!(
                "The solver stops with error 138: the initial depth {} is above the maximum {}.",
                fmt_trim(start, 3), fmt_trim(most + surcharge, 3)
            )).hint("Lower the initial depth.").fix(Fix::ClampInitial { node: net.graph.nodes[i].clone() });
        }
    }
    for c in &m.curves {
        let e = || vec![Element::Item("Curve", c.id.clone())];
        if let Some(i) = first_not_rising(c.points.iter().map(|p| p.x)) {
            let f = r.add(Rule::CurveOrder, e(), format!(
                "The solver stops with error 171: the X value of point {} is not above the one before.", i + 1
            ));
            f.hint("Sort the points and remove repeated X values.");
            let mut x: Vec<f64> = c.points.iter().map(|p| p.x).collect();
            x.sort_by(f64::total_cmp);
            if first_not_rising(x.into_iter()).is_none() {
                f.fix(Fix::SortCurve { curve: c.id.clone() });
            }
        }
    }
    for s in &m.time_series {
        let mut day = 0.0;
        let mut unreadable = false;
        let hours: Vec<f64> = s.entries.iter().map(|e| {
            if let Some(d) = &e.date {
                match parse_date(d) {
                    Some(v) => day = v,
                    None => unreadable = true,
                }
            }
            parse_hours(&e.time).map_or_else(|| { unreadable = true; 0.0 }, |h| 24.0 * day + h)
        }).collect();
        let e = || vec![Element::Item("Time series", s.id.clone())];
        if unreadable {
            r.add(Rule::SeriesOrder, e(), "A date or time of the series cannot be read.")
                .hint("Write dates as month/day/year and times as hours:minutes.");
        } else if let Some(i) = first_not_rising(hours.into_iter()) {
            r.add(Rule::SeriesOrder, e(), format!(
                "The solver stops with error 173: entry {} is not later than the one before.", i + 1
            )).hint("Sort the entries by time and remove repeated times.");
        }
    }
}

/// Days since a fixed origin of a `MM/DD/YYYY` date.
fn parse_date(s: &str) -> Option<f64> {
    let mut p = s.split(['/', '-']).map(|v| v.trim().parse::<i32>());
    let (month, day, year) = (p.next()?.ok()?, p.next()?.ok()?, p.next()?.ok()?);
    let month = time::Month::try_from(u8::try_from(month).ok()?).ok()?;
    let d = time::Date::from_calendar_date(year, month, u8::try_from(day).ok()?).ok()?;
    p.next().is_none().then(|| f64::from(d.to_julian_day()))
}

/// Hours of `H:MM[:SS]` or decimal hours.
fn parse_hours(s: &str) -> Option<f64> {
    if !s.contains(':') {
        return s.trim().parse().ok().filter(|h: &f64| h.is_finite());
    }
    let mut total = 0.0;
    for (i, p) in s.trim().split(':').enumerate() {
        total += f64::from(p.parse::<u32>().ok()?) / 60f64.powi(i32::try_from(i).ok().filter(|i| *i < 3)?);
    }
    Some(total)
}

fn period(m: &SwmmModel, r: &mut Report) {
    let o = &m.options;
    let at = |d: &str, t: &str| Some(24.0 * parse_date(d)? + parse_hours(t)?);
    let e = || vec![Element::Item("Option", "simulation period".into())];
    let (Some(start), Some(end)) = (at(&o.start_date, &o.start_time), at(&o.end_date, &o.end_time)) else {
        return r.skip("Simulation period", "The start or end date is not written as month/day/year.");
    };
    if end <= start {
        r.add(Rule::Period, e(), "The solver stops with error 191: the simulation does not end after it starts.")
            .hint("Correct the dates in the options.");
        return;
    }
    if at(&o.report_start_date, &o.report_start_time).is_some_and(|t| t >= end) {
        r.add(Rule::Period, e(), "The solver stops with error 193: reporting starts after the end of the simulation.")
            .hint("Correct the report start.");
    }
    if let (Some(report), Some(step)) = (parse_hours(&o.report_step), routing_hours(&o.routing_step))
        && (report < step || end - start < step)
    {
        let text = "The solver stops with error 195: the report step or the simulation is shorter than the routing step.";
        r.add(Rule::Period, e(), text)
            .hint("Use a shorter routing step.");
    }
}

/// The routing step may also be given in plain seconds.
fn routing_hours(s: &str) -> Option<f64> {
    if s.contains(':') { parse_hours(s) } else { s.trim().parse::<f64>().ok().map(|v| v / 3600.0) }
}

fn references(m: &SwmmModel, net: &Net, r: &mut Report) {
    let upper = |s: &str| s.to_ascii_uppercase();
    let curves: HashMap<String, &str> = m.curves.iter().map(|c| (upper(&c.id), c.kind.as_str())).collect();
    let series: HashSet<String> = m.time_series.iter().map(|s| upper(&s.id)).collect();
    let gages: HashSet<String> = m.rain_gages.iter().map(|g| upper(&g.id)).collect();
    let areas: HashSet<String> = m.subcatchments.iter().map(|s| upper(&s.id)).collect();
    let mut missing = |e: Element, what: &str, id: &str, hint: &str| {
        let text =
            if id.is_empty() { format!("No {what} is assigned.") } else { format!("The {what} \"{id}\" does not exist.") };
        r.add(Rule::MissingReference, vec![e], text).hint(hint);
    };
    let sewer = |k, id: &str| Element::Sewer(SwmmElementRef::new(k, id));
    const CHOOSE: &str = "Create it or choose another one.";
    let curve = |id: &str, kinds: &str| curves.get(&upper(id)).is_some_and(|k| k.starts_with(kinds));

    for s in &m.subcatchments {
        let e = || sewer(SwmmElementKind::Subcatchment, &s.id);
        // An outlet that is the subcatchment itself means that its runoff leaves the model.
        if net.graph.node(&s.outlet).is_none() && !areas.contains(&upper(&s.outlet)) {
            missing(e(), "outlet", &s.outlet, "Choose the manhole or subcatchment that receives the runoff.");
        }
        if !gages.contains(&upper(&s.rain_gage)) && s.rain_gage != "*" {
            missing(e(), "rain gage", &s.rain_gage, CHOOSE);
        }
    }
    for g in &m.rain_gages {
        if let RainSource::TimeSeries(id) = &g.source && !series.contains(&upper(id)) {
            missing(sewer(SwmmElementKind::RainGage, &g.id), "rain time series", id, CHOOSE);
        }
    }
    for p in m.pumps.iter().filter(|p| !p.curve.is_empty() && p.curve != "*" && !curve(&p.curve, "PUMP")) {
        missing(sewer(SwmmElementKind::Pump, &p.id), "pump curve", &p.curve, CHOOSE);
    }
    for s in &m.storages {
        if let StorageShape::Tabular(id) = &s.shape && !curve(id, "STORAGE") {
            missing(sewer(SwmmElementKind::Storage, &s.id), "storage curve", id, CHOOSE);
        }
    }
    for o in &m.outfalls {
        let e = || sewer(SwmmElementKind::Outfall, &o.id);
        match &o.kind {
            OutfallKind::Tidal(id) if !curve(id, "TIDAL") => missing(e(), "tidal curve", id, CHOOSE),
            OutfallKind::TimeSeries(id) if !series.contains(&upper(id)) => missing(e(), "stage time series", id, CHOOSE),
            _ => {}
        }
        if !o.route_to.is_empty() && !areas.contains(&upper(&o.route_to)) {
            missing(e(), "receiving subcatchment", &o.route_to, CHOOSE);
        }
    }
    for l in m.outlets.iter().filter(|l| l.kind.to_ascii_uppercase().starts_with("TABULAR")) {
        let id = l.params.first().map_or("", String::as_str);
        if !curve(id, "RATING") {
            missing(sewer(SwmmElementKind::Outlet, &l.id), "rating curve", id, CHOOSE);
        }
    }
    for c in m.conduits.iter().filter(|c| c.section.shape == XsectShape::Custom && !c.section.reference.is_empty()) {
        if !curve(&c.section.reference, "SHAPE") {
            missing(sewer(SwmmElementKind::Conduit, &c.id), "shape curve", &c.section.reference, CHOOSE);
        }
    }
    let inflows = m.junctions.iter().map(|n| (SwmmElementKind::Junction, &n.id, &n.inflow))
        .chain(m.outfalls.iter().map(|n| (SwmmElementKind::Outfall, &n.id, &n.inflow)))
        .chain(m.storages.iter().map(|n| (SwmmElementKind::Storage, &n.id, &n.inflow)))
        .chain(m.dividers.iter().map(|n| (SwmmElementKind::Divider, &n.id, &n.inflow)));
    for (kind, id, q) in inflows.filter(|(.., q)| !q.time_series.is_empty() && !series.contains(&upper(&q.time_series))) {
        missing(sewer(kind, id), "inflow time series", &q.time_series, CHOOSE);
    }
}

fn levels_and_slopes(m: &SwmmModel, net: &Net, s: &Sewer, r: &mut Report) {
    let g = &net.graph;
    let k = m.options.flow_units.meters_per_length();
    let elevation = |z: f64| fmt_trim(z, 3);
    let raw: Vec<Option<f64>> = m.nodes().map(|n| n.ground.raw).collect();
    for (l, (c, run)) in m.conduits.iter().zip(&s.runs).enumerate() {
        let Some(run) = run else { continue };
        for (upstream, z, n) in [(true, run.upper, run.from), (false, run.lower, run.to)] {
            if s.invert[n] - z > 1e-6 {
                r.add(Rule::NegativeOffset, net.link(l), format!(
                    "Its {} end at {} lies below the invert {} of {}; the solver ignores that (warning 03).",
                    if upstream { "upstream" } else { "downstream" }, elevation(z), elevation(s.invert[n]),
                    net.nodes[n].label()
                )).hint("Correct the node's invert or the pipe end.")
                    .fix(Fix::ClearOffset { conduit: c.id.clone(), upstream });
            }
        }
        let drop = run.upper - run.lower;
        if c.section.shape == XsectShape::Dummy {
            continue;
        }
        let dynamic = m.options.routing == RoutingModel::DynamicWave;
        if drop < -1e-6 && (run.gravity || !dynamic) {
            let (a, b) = (net.nodes[run.from].label(), net.nodes[run.to].label());
            let text = format!("It rises by {} from {a} to {b}.", net.length(-drop * k));
            // Reversing the drawing would only hide a level error, so it is left to the user.
            if dynamic {
                r.add(Rule::AdverseSlope, net.link(l), text)
                    .hint("Correct the inverts, or reverse the conduit if it was drawn backwards.");
            } else {
                r.add(Rule::AdverseSlopeError, net.link(l), format!("{text} The solver stops with error 115."))
                    .hint("Correct the inverts, reverse the conduit, or choose dynamic wave routing.");
            }
        } else if run.gravity && drop.abs() < 0.001 * FT_TO_M / k {
            r.add(Rule::NoFall, net.link(l), "Both ends have the same level; the solver assumes a tiny fall (warning 04).")
                .hint("Give the pipe a slope.");
        }
        if run.gravity
            && let (Some(a), Some(b)) = (raw[run.from], raw[run.to])
            && drop >= 0.0 && (b - a) * k > 0.5
        {
            r.add(Rule::AgainstGround, net.link(l), format!(
                "The ground rises by {} along its flow direction.", net.length((b - a) * k)
            )).hint("The trench gets deeper. Compare another route or outfall.");
        }
    }

    let outfalls = m.junctions.len()..m.junctions.len() + m.outfalls.len();
    let tolerance = raw.iter().any(Option::is_some).then(|| net.criterion(Criterion::GroundFitTolerance, r)).flatten();
    for i in 0..g.nodes.len() {
        let (Some(depth), id) = (s.depth[i], &g.nodes[i]) else { continue };
        let storage = i >= outfalls.end && i < outfalls.end + m.storages.len();
        if let Some(c) = s.crown[i] && !storage && depth > 0.0 && c - s.invert[i] > depth + 1e-6 {
            let needed = c - s.invert[i];
            r.add(Rule::CrownAboveRim, net.node(i), format!(
                "The highest pipe crown is {} above the invert but the maximum depth is {}; the solver raises the depth \
                 (warning 02).",
                net.length(needed * k), net.length(depth * k)
            )).hint("Correct the levels, or raise the rim.")
                .fix(Fix::RaiseRim { node: id.clone(), depth: (needed * 1000.0).ceil() / 1000.0 });
        }
        if let (Some(z), Some(limit)) = (raw[i], &tolerance)
            && depth > 0.0 && !storage && ((s.invert[i] + depth - z) * k).abs() > limit.value + 1e-6
        {
            r.add(Rule::RimLevel, net.node(i), format!(
                "The rim is at {} and the ground at {}.", elevation(s.invert[i] + depth), elevation(z)
            )).hint("Fit the maximum depth to the ground.").limit(limit);
        }
        // Lower than every neighbour although water has to go on from here.
        let around: Vec<f64> = g.neighbors(i).iter().filter_map(|(_, o)| raw[*o]).collect();
        if let Some(z) = raw[i] && around.len() > 1 && around.len() == g.degree(i) {
            let rise = around.iter().copied().fold(f64::INFINITY, f64::min) - z;
            if rise * k > 0.5 {
                r.add(Rule::LowPoint, net.node(i), format!(
                    "The ground here is at least {} below all neighbouring nodes.", net.length(rise * k)
                )).hint("Consider a deeper trench, a lift station, an outfall here or another route.");
            }
        }
        // Water stands between an incoming pipe and a higher outgoing one.
        let runs = || g.neighbors(i).iter().filter_map(|(l, _)| s.runs.get(*l)?.as_ref()).filter(|r| r.gravity);
        let lowest_in = runs().filter(|r| r.to == i).map(|r| r.lower).reduce(f64::min);
        let lowest_out = runs().filter(|r| r.from == i).map(|r| r.upper).reduce(f64::min);
        if let (Some(a), Some(b)) = (lowest_in, lowest_out) && !storage && (b - a) * k > 0.01 {
            r.add(Rule::HighOutlet, net.node(i), format!(
                "The outgoing pipe starts {} above the lowest incoming one.", net.length((b - a) * k)
            )).hint("Water stands in the incoming pipe. Lower the outgoing pipe.");
        }
    }
}

fn design(m: &SwmmModel, net: &Net, s: &Sewer, r: &mut Report) {
    let g = &net.graph;
    let k = m.options.flow_units.meters_per_length();
    let small = net.criterion(Criterion::MinSewerDiameter, r);
    let cover = net.criterion(Criterion::SewerCover, r);
    let deep = net.criterion(Criterion::MaxManholeDepth, r);
    let fall = net.criterion(Criterion::DropThreshold, r);
    let percent = |v: f64| format!("{} %", fmt_trim(100.0 * v, 3));
    let mut no_ground = 0;
    for (l, (c, run)) in m.conduits.iter().zip(&s.runs).enumerate() {
        let Some(run) = run.as_ref().filter(|r| r.sewer && r.height > 0.0) else { continue };
        let mm = run.height * k * 1000.0;
        if let Some(x) = small.as_ref().filter(|x| c.section.shape.is_round() && mm < x.value - 0.5) {
            r.add(Rule::SmallSewer, net.link(l), format!(
                "The diameter {} is below {}.", net.diameter(mm), net.diameter(x.value)
            )).hint("Choose a larger pipe.").limit(x);
        }
        let (flattest, steepest, source) = net.design.slope_limits(mm);
        let limit = |name, v: f64| LimitRef { name, unit: "%", value: 100.0 * v, source: source.clone() };
        match run.slope {
            Some(i) if i > 0.0 && i < flattest * (1.0 - 1e-4) => {
                r.add(Rule::FlatSlope, net.link(l), format!(
                    "The slope {} is below {} for {}.", percent(i), percent(flattest), net.diameter(mm)
                )).hint("Increase the slope or prove the self-cleansing velocity.")
                    .limit(&limit("Minimum slope", flattest));
            }
            Some(i) if i > steepest * (1.0 + 1e-4) => {
                r.add(Rule::SteepSlope, net.link(l), format!(
                    "The slope {} is above {} for {}.", percent(i), percent(steepest), net.diameter(mm)
                )).hint("Use drop manholes or prove the velocity.").limit(&limit("Maximum slope", steepest));
            }
            _ => {}
        }
        let spacing = net.design.manhole_spacing(mm);
        if let Some(most) = spacing.value.filter(|v| c.length * k > v + 0.01) {
            let limit = LimitRef { name: "Maximum manhole spacing", unit: "m", value: most, source: spacing.source };
            r.add(Rule::Spacing, net.link(l), format!(
                "The run is {} long; at most {} is allowed for {}.",
                net.length(c.length * k), net.length(most), net.diameter(mm)
            )).hint("Insert a manhole.").limit(&limit);
        }
        if let Some(x) = &cover {
            let ends = [(run.from, run.upper), (run.to, run.lower)];
            no_ground += usize::from(ends.iter().any(|(n, _)| s.ground[*n].is_none()));
            let least = ends.iter().filter_map(|&(n, z)| Some(((s.ground[n]? - z - run.height) * k, n)))
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((v, n)) = least.filter(|(v, _)| *v < x.value - 1e-3) {
                r.add(Rule::Cover, net.link(l), format!(
                    "The cover at {} is {}, below {}.", net.nodes[n].label(), net.length(v), net.length(x.value)
                )).hint("Lower the pipe or protect it against traffic loads.").limit(x);
            }
        }
    }
    if no_ground > 0 {
        r.skip("Cover at some pipe ends", format!(
            "The ground level is unknown at an end of {no_ground} conduits, for example at outfalls."
        ));
    }
    let outfalls = m.junctions.len()..m.junctions.len() + m.outfalls.len();
    for i in (0..g.nodes.len()).filter(|i| !outfalls.contains(i)) {
        let storage = i >= outfalls.end && i < outfalls.end + m.storages.len();
        if let (Some(x), Some(d), false) = (&deep, s.depth[i], storage) && d * k > x.value + 1e-6 {
            r.add(Rule::DeepManhole, net.node(i), format!(
                "The depth {} is above {}.", net.length(d * k), net.length(x.value)
            )).hint("Consider a lift station or another route, or prove the structure.").limit(x);
        }
        let runs = || {
            g.neighbors(i).iter().filter_map(|(l, _)| Some((*l, s.runs.get(*l)?.as_ref()?))).filter(|(_, r)| r.sewer)
        };
        let lowest_out = runs().filter(|(_, r)| r.from == i).map(|(_, r)| r.upper).reduce(f64::min);
        for (l, run) in runs().filter(|(_, r)| r.to == i) {
            if let (Some(x), Some(z), false) = (&fall, lowest_out, storage) && (run.lower - z) * k > x.value + 1e-6 {
                let mut e = net.node(i);
                e.extend(net.link(l));
                r.add(Rule::Drop, e, format!(
                    "{} enters {} above the outgoing pipe.", net.links[l].label(), net.length((run.lower - z) * k)
                )).hint("Provide a drop manhole.").limit(x);
            }
        }
        let widest = |down: bool| {
            runs().filter(|(_, r)| if down { r.from == i } else { r.to == i })
                .max_by(|a, b| a.1.height.total_cmp(&b.1.height)).map(|(l, r)| (l, r.height))
        };
        if let (Some((a, before)), Some((b, after)), false) = (widest(false), widest(true), storage)
            && after < before - 1e-6
        {
            let mut e = net.link(b);
            e.extend(net.link(a));
            r.add(Rule::SmallerDownstream, e, format!(
                "{} ({}) follows {} ({}).", net.links[b].label(), net.diameter(after * k * 1000.0), net.links[a].label(),
                net.diameter(before * k * 1000.0)
            )).hint("Keep at least the upstream diameter, or debris can block the smaller pipe.");
        }
    }
}

fn simulation(m: &SwmmModel, net: &Net, s: &Sewer, res: &SwmmResults, r: &mut Report) {
    let g = &net.graph;
    solver_warnings(&res.warnings, |_| Rule::SolverWarning, r);
    let topic = "Flooding, surcharge, fullness and velocities";
    let (node, link) = match (columns(&g.nodes, |id| res.node_idx(id)), columns(&g.links, |id| res.link_idx(id))) {
        (Ok(n), Ok(l)) => (n, l),
        (Err(e), _) | (_, Err(e)) => return r.skip(topic, e),
    };
    let periods = res.periods();
    if periods == 0 {
        return r.skip(topic, "The results hold no reporting period.");
    }
    let c = &res.continuity;
    for (what, e) in [("runoff", c.runoff), ("flow routing", c.flow), ("quality routing", c.quality)] {
        if e.abs() > 5.0 {
            let rule = if e.abs() > 10.0 { Rule::ContinuityError } else { Rule::ContinuityWarning };
            r.add(rule, Vec::new(), format!(
                "The {what} continuity error is {} %. Results with a large error are not reliable.", fmt_trim(e, 2)
            )).hint("Shorten the routing step and look for very short or steep conduits.");
        }
    }
    let u = m.options.flow_units;
    let k = u.meters_per_length();
    let peak = |v: &mut dyn Iterator<Item = f64>| {
        v.enumerate().filter(|(_, x)| x.is_finite()).max_by(|a, b| a.1.total_cmp(&b.1)).map(|(t, x)| (x, t))
    };
    let (flooding, head) = (res.node_series(SwmmNodeParameter::Flooding), res.node_series(SwmmNodeParameter::Head));
    let outfalls = m.junctions.len()..m.junctions.len() + m.outfalls.len();
    // Smaller rates come from the solver's tolerance.
    let noise = u.flow_unit().from_lps(0.1);
    for i in (0..g.nodes.len()).filter(|i| !outfalls.contains(i)) {
        if let Some((q, t)) = peak(&mut flooding.column(node[i])).filter(|(q, _)| *q > noise) {
            // Trapezoids between reporting times: an estimate, the solver itself uses finer steps.
            let volume: f64 = (1..periods).map(|t| {
                let (a, b) = (flooding.get(t - 1, node[i]).unwrap_or(0.0), flooding.get(t, node[i]).unwrap_or(0.0));
                0.5 * u.flow_unit().to_lps(a + b) / 1000.0 * (res.times[t] - res.times[t - 1]) as f64
            }).sum();
            let volume = if net.si {
                format!("{} m³", fmt_trim(volume, 1))
            } else {
                format!("{} ft³", fmt_trim(volume / FT_TO_M.powi(3), 0))
            };
            r.add(Rule::Flooding, net.node(i), format!(
                "Water leaves the node with up to {} {} at {}, about {volume} in all.",
                fmt_trim(q, 2), u.label(), res.time_label(t)
            )).hint("Enlarge the pipes downstream, add storage or reduce the inflow.");
        }
        let storage = i >= outfalls.end && i < outfalls.end + m.storages.len();
        let above = s.crown[i].filter(|_| !storage).zip(peak(&mut head.column(node[i])));
        if let Some((crown, (h, t))) = above.filter(|(c, (h, _))| (h - c) * k > 0.01) {
            r.add(Rule::Surcharge, net.node(i), format!(
                "The water stands {} above the highest pipe crown at {}.",
                net.length((h - crown) * k), res.time_label(t)
            )).hint("Check for flooding of basements and enlarge the pipes downstream.");
        }
    }
    let full = net.criterion(Criterion::MaxFullness, r);
    let slow = net.criterion(Criterion::MinSewerVelocity, r);
    let fast = net.criterion(Criterion::MaxSewerVelocity, r);
    let (depth, speed) = (res.link_series(SwmmLinkParameter::Depth), res.link_series(SwmmLinkParameter::Velocity));
    let flow = res.link_series(SwmmLinkParameter::Flow);
    for (l, run) in s.runs.iter().enumerate() {
        let Some(run) = run.as_ref().filter(|r| r.sewer && r.height > 0.0) else { continue };
        if let (Some(x), Some((d, t))) = (&full, peak(&mut depth.column(link[l]))) && d / run.height > x.value + 1e-3 {
            r.add(Rule::Fullness, net.link(l), format!(
                "The pipe is {} % full (d/D) at {}, above {} %.",
                fmt_trim(100.0 * d / run.height, 0), res.time_label(t), fmt_trim(100.0 * x.value, 0)
            )).hint("Choose a larger diameter or a steeper slope.").limit(x);
        }
        if let Some((q, t)) = peak(&mut flow.column(link[l]).map(|q| -q)).filter(|(q, _)| *q > noise) {
            r.add(Rule::ReverseFlow, net.link(l), format!(
                "Up to {} {} flow against the direction of the conduit at {}.", fmt_trim(q, 2), u.label(), res.time_label(t)
            )).hint("Backwater from downstream; check the levels and the capacity there.");
        }
        let Some((v, t)) = peak(&mut speed.column(link[l]).map(f64::abs)) else { continue };
        let v = v * k;
        if let Some(x) = fast.as_ref().filter(|x| v > x.value + 1e-6) {
            r.add(Rule::FastSewer, net.link(l), format!(
                "The velocity reaches {} at {}, above {}.", net.velocity(v), res.time_label(t), net.velocity(x.value)
            )).hint("Reduce the slope with drop manholes or choose an abrasion-resistant pipe.").limit(x);
        } else if let Some(x) = slow.as_ref().filter(|x| v < x.value - 1e-6) {
            r.add(Rule::SlowSewer, net.link(l), format!(
                "The highest velocity is {} at {}, below {}.", net.velocity(v), res.time_label(t), net.velocity(x.value)
            )).hint("Deposits can form. Increase the slope, reduce the diameter or plan for flushing.").limit(x);
        }
    }
}
