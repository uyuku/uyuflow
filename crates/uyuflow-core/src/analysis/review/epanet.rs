//! Review of EPANET networks.

use std::collections::{HashMap, HashSet};

use super::{Element, Fix, Net, Report, ReviewOptions, Rule, first_not_rising, solver_warnings, spatial};
use crate::analysis::demand::Demands;
use crate::analysis::graph::UNREACHED;
use crate::analysis::standards::Criterion;
use crate::analysis::trace::{columns, controlled, initially_closed, one_way};
use crate::epanet::engine::error_text;
use crate::epanet::model::{
    CurveType, DemandModel, ElementRef, EpanetModel, HeadlossFormula, PipeStatus, QualityAnalysis, Valve, ValveType,
};
use crate::epanet::results::EpanetResults;
use crate::geometry::Point2;
use crate::series::Series;
use crate::util::fmt_trim;

/// Reviews the input data and, when `results` are given, the simulation. The results must belong
/// to the network in its present state.
pub fn review_epanet(m: &EpanetModel, results: Option<&EpanetResults>, options: &ReviewOptions) -> Report {
    let mut r = Report::default();
    if m.is_empty() {
        r.add(Rule::Empty, Vec::new(), "There is nothing to simulate.").hint("Draw or import a network.");
        return r;
    }
    let net = Net::epanet(m, options);
    net.identifiers(EpanetModel::MAX_ID, &mut r);
    net.ends(m.links().map(|l| (l.start, l.end)), &mut r);
    connectivity(m, &net, &mut r);
    values(m, &net, &mut r);
    references(m, &mut r);
    controls(m, &net, &mut r);
    pumps_and_curves(m, &net, &mut r);
    valves(m, &net, &mut r);
    spatial::check(&net, &mut r);
    // The elevation of a reservoir is a water level, not ground.
    let mut levels: Vec<Option<f64>> = m.junctions.iter().map(|j| Some(j.elevation)).collect();
    levels.resize(m.junctions.len() + m.reservoirs.len(), None);
    levels.extend(m.tanks.iter().map(|t| Some(t.elevation)));
    net.elevations(&m.elevation_metadata, &m.elevation_provenance, &levels, &mut r);
    if let Some(limit) = net.criterion(Criterion::MinMainDiameter, &mut r) {
        let k = m.hydraulics.flow_units.mm_per_diameter();
        for (l, p) in m.pipes.iter().enumerate().filter(|(_, p)| p.diameter > 0.0 && p.diameter * k < limit.value - 0.5) {
            r.add(Rule::SmallMain, net.link(l), format!(
                "The diameter {} is below {}.", net.diameter(p.diameter * k), net.diameter(limit.value)
            )).hint("Choose a larger pipe, or accept it for a service connection.").limit(&limit);
        }
    }
    r.skip("Disinfectant residual", "The design basis has no limit for it.");
    match results {
        Some(res) => simulation(m, &net, res, &mut r),
        None => r.skip(
            "Pressures, velocities, head loss, water age, tanks and pumps in operation",
            "There are no results. Run the simulation.",
        ),
    }
    r.finish()
}

fn connectivity(m: &EpanetModel, net: &Net, r: &mut Report) {
    let g = &net.graph;
    let (nj, n) = (m.junctions.len(), g.nodes.len());
    if nj == n {
        r.add(Rule::NoSource, Vec::new(), "The solver stops with error 224: nothing supplies water.")
            .hint("Add a reservoir or a tank.");
    }
    for i in (0..n).filter(|&i| g.degree(i) == 0) {
        if i >= nj {
            r.add(Rule::UnlinkedSource, net.node(i), "Nothing is connected to it.").hint("Connect it or delete it.");
            continue;
        }
        let idle = m.junctions[i].demands.iter().all(|d| d.base == 0.0) && m.junctions[i].emitter.is_none();
        let f = r.add(Rule::UnlinkedJunction, net.node(i), "The solver stops with error 233: the junction has no link.");
        f.hint("Connect it to a pipe or delete it.");
        // With demand it was probably meant to be connected.
        if idle {
            f.fix(Fix::Delete(net.nodes[i].clone()));
        }
    }
    let demands = Demands::new(m);
    let demand_of = |nodes: &[usize]| {
        let q: f64 = nodes.iter().filter(|n| **n < nj).map(|n| demands.average(&m.junctions[*n])).sum();
        format!("{} {}", fmt_trim(q, 2), m.hydraulics.flow_units.label())
    };
    let (part, parts) = g.components(|_| true);
    let mut members = vec![Vec::new(); parts];
    for i in 0..n {
        members[part[i]].push(i);
    }
    let sourced: Vec<bool> = members.iter().map(|v| v.iter().any(|i| *i >= nj)).collect();
    if nj < n {
        for v in members.iter().zip(&sourced).filter(|(v, s)| !**s && v.len() > 1).map(|(v, _)| v) {
            r.add(Rule::NoSupply, net.all_nodes(v.iter().copied()), format!(
                "{} nodes with {} average demand are not connected to any tank or reservoir.", v.len(), demand_of(v)
            )).hint("Look for a missing pipe between this part and the rest of the network.");
        }
    }

    // Controls may open a closed link later, so only links without one count as shut.
    let (closed, directed, controlled) = (initially_closed(m), one_way(m), controlled(m));
    let open = |l: usize| !closed[l] || controlled.contains(g.links[l].as_str());
    let from_start = |l: usize, from: usize| !directed[l] || g.ends[l].is_some_and(|(a, _)| a == from);
    let supplied = g.reach(nj..n, |l, from, _| open(l) && from_start(l, from));
    for l in (0..g.links.len()).filter(|&l| directed[l] && open(l)) {
        let Some((a, b)) = g.ends[l].filter(|(a, b)| a != b) else { continue };
        if supplied[a] == UNREACHED && supplied[b] != UNREACHED {
            r.add(Rule::WrongDirection, net.link(l), format!(
                "It passes water only from {} to {}, but only {} has a supply.", g.nodes[a], g.nodes[b], g.nodes[b]
            )).hint("Reverse the link if it was drawn backwards.").fix(Fix::ReverseLink { link: g.links[l].clone() });
        }
    }
    let cut: Vec<usize> = (0..nj)
        .filter(|&i| supplied[i] == UNREACHED && sourced[part[i]] && demands.average(&m.junctions[i]) > 0.0).collect();
    if !cut.is_empty() {
        r.add(Rule::CutOff, net.all_nodes(cut.iter().copied()), format!(
            "{} junctions with {} average demand are behind closed links, check valves or pumps that let no water through.",
            cut.len(), demand_of(&cut)
        )).hint("Open a link, correct a direction, or remove the demand of areas out of use.");
    }
    let dead: Vec<usize> = (0..nj).filter(|&i| g.degree(i) == 1).collect();
    if !dead.is_empty() {
        r.add(Rule::DeadEnds, net.all_nodes(dead.iter().copied()), format!(
            "{} junctions are at the end of a single pipe.", dead.len()
        )).hint("Water ages there and one break cuts them off. Close the loop or plan for flushing.");
    }
}

fn values(m: &EpanetModel, net: &Net, r: &mut Report) {
    let h = &m.hydraulics;
    let mut bad = |e: Vec<Element>, what: String| {
        r.add(Rule::InvalidValue, e, what).hint("Enter a value the solver accepts.");
    };
    let above_zero = |v: f64| v > 0.0 && v.is_finite();
    for (i, j) in m.junctions.iter().enumerate() {
        let emitter = j.emitter.is_none_or(|c| c >= 0.0 && c.is_finite());
        if !(j.elevation.is_finite() && emitter && j.demands.iter().all(|d| d.base.is_finite())) {
            bad(net.node(i), "The elevation, a demand or the emitter coefficient is not a usable number.".into());
        }
    }
    for (i, v) in m.reservoirs.iter().enumerate().filter(|(_, v)| !v.head.is_finite()) {
        bad(net.node(m.junctions.len() + i), format!("The head {} is not a number.", v.head));
    }
    for (l, p) in m.pipes.iter().enumerate() {
        let wrong: Vec<String> = [("length", p.length), ("diameter", p.diameter), ("roughness", p.roughness)].iter()
            .filter(|(_, v)| !above_zero(*v)).map(|(n, v)| format!("{n} {}", fmt_trim(*v, 4)))
            .chain((!(p.minor_loss >= 0.0)).then(|| format!("minor loss {}", fmt_trim(p.minor_loss, 4))))
            .collect();
        if !wrong.is_empty() {
            bad(net.link(l), format!(
                "Length, diameter and roughness must be above zero and the minor loss not negative: {}.",
                wrong.join(", ")
            ));
        }
    }
    let first = m.pipes.len() + m.pumps.len();
    for (l, v) in m.valves.iter().enumerate() {
        if !above_zero(v.diameter) || !(v.minor_loss >= 0.0) || !v.setting.is_finite() {
            let text = "The diameter must be above zero, the minor loss not negative and the setting a number.";
            bad(net.link(first + l), text.into());
        }
    }
    for (l, p) in m.pumps.iter().enumerate() {
        if p.power.is_some_and(|v| p.head_curve.is_empty() && !above_zero(v)) || p.speed.is_some_and(|v| !(v >= 0.0)) {
            bad(net.link(m.pipes.len() + l), "The power must be above zero and the speed not negative.".into());
        }
    }

    // Typical values of each formula; far outside them the number usually belongs to another one.
    let (low, high, unit) = match h.headloss {
        HeadlossFormula::HazenWilliams => (40.0, 160.0, ""),
        HeadlossFormula::DarcyWeisbach if net.si => (0.0001, 10.0, " mm"),
        HeadlossFormula::DarcyWeisbach => (0.0003, 33.0, " thousandths of a foot"),
        HeadlossFormula::ChezyManning => (0.005, 0.1, ""),
    };
    let k = h.flow_units.mm_per_diameter();
    for (l, p) in m.pipes.iter().enumerate() {
        if above_zero(p.roughness) && !(low..=high).contains(&p.roughness) {
            r.add(Rule::Roughness, net.link(l), format!(
                "The roughness {} is unusual for the {} formula (about {low} to {high}{unit}).",
                fmt_trim(p.roughness, 5), h.headloss
            )).hint("Check the value and the head loss formula of the project.");
        }
        if above_zero(p.diameter) && !(10.0..=5000.0).contains(&(p.diameter * k)) {
            r.add(Rule::Diameter, net.link(l), format!("The diameter is {}.", net.diameter(p.diameter * k)))
                .hint(if net.si { "Diameters are in millimetres." } else { "Diameters are in inches." });
        }
    }

    let first = m.junctions.len() + m.reservoirs.len();
    for (i, t) in m.tanks.iter().enumerate() {
        let e = || net.node(first + i);
        let numbers = [t.elevation, t.init_level, t.min_level, t.max_level, t.diameter, t.min_volume];
        if numbers.iter().any(|v| !v.is_finite()) || t.diameter < 0.0 {
            r.add(Rule::InvalidValue, e(), "The elevation, a level, the diameter or the minimum volume is not usable.")
                .hint("Enter numbers; the diameter must not be negative.");
            continue;
        }
        if t.diameter == 0.0 && t.volume_curve.is_empty() {
            let text = "Without a diameter or a volume curve the solver treats the tank as a reservoir that never empties.";
            r.add(Rule::TankLevels, e(), text)
                .hint("Enter the diameter.");
            continue;
        }
        let levels = format!(
            "minimum {}, initial {}, maximum {}",
            fmt_trim(t.min_level, 3), fmt_trim(t.init_level, 3), fmt_trim(t.max_level, 3)
        );
        if t.min_level > t.max_level || !(t.min_level..=t.max_level).contains(&t.init_level) {
            let f = r.add(Rule::TankLevels, e(), format!("The solver stops with error 225: {levels}."));
            f.hint("The initial level must lie between the minimum and the maximum.");
            if t.min_level <= t.max_level {
                f.fix(Fix::ClampInitial { node: t.id.clone() });
            }
        } else if let Some(c) = m.curves.iter().find(|c| c.id == t.volume_curve)
            && let (Some(a), Some(b)) = (c.points.first(), c.points.last())
            && (t.min_level < a.x - 1e-6 || t.max_level > b.x + 1e-6)
        {
            r.add(Rule::TankLevels, e(), format!(
                "The solver stops with error 225: volume curve {} covers levels {} to {} only ({levels}).",
                c.id, fmt_trim(a.x, 3), fmt_trim(b.x, 3)
            )).hint("Extend the curve or narrow the levels.");
        }
    }
    let (least, required) = (h.minimum_pressure, h.required_pressure);
    let usable = least >= 0.0 && required - least >= 0.1 && h.pressure_exponent > 0.0;
    if h.demand_model == DemandModel::Pda && !usable {
        r.add(Rule::PressureDemand, Vec::new(), format!(
            "Pressure-driven demand needs a required pressure at least 0.1 above the minimum, and an exponent above zero \
             (minimum {}, required {}, exponent {}).",
            fmt_trim(h.minimum_pressure, 3), fmt_trim(h.required_pressure, 3), fmt_trim(h.pressure_exponent, 3)
        )).hint("Correct them in the hydraulic options.");
    }
}

/// Patterns, curves and the traced node that do not exist.
fn references(m: &EpanetModel, r: &mut Report) {
    let patterns: HashSet<&str> = m.patterns.iter().map(|p| p.id.as_str()).collect();
    // A curve without points is not written to the solver's input.
    let curves: HashSet<&str> = m.curves.iter().filter(|c| !c.points.is_empty()).map(|c| c.id.as_str()).collect();
    let mut missing: HashMap<(&'static str, &str), Vec<Element>> = HashMap::new();
    use crate::epanet::model::ElementKind as K;
    let net = |k, id: &str| Element::Net(ElementRef::new(k, id));
    let mut uses: Vec<(&'static str, &str, Element)> = Vec::new();
    for j in &m.junctions {
        uses.extend(j.demands.iter().map(|d| ("Pattern", d.pattern.as_str(), net(K::Junction, &j.id))));
        uses.extend(j.source.iter().map(|s| ("Pattern", s.pattern.as_str(), net(K::Junction, &j.id))));
    }
    for v in &m.reservoirs {
        uses.push(("Pattern", &v.head_pattern, net(K::Reservoir, &v.id)));
        uses.extend(v.source.iter().map(|s| ("Pattern", s.pattern.as_str(), net(K::Reservoir, &v.id))));
    }
    for t in &m.tanks {
        uses.push(("Curve", &t.volume_curve, net(K::Tank, &t.id)));
        uses.extend(t.source.iter().map(|s| ("Pattern", s.pattern.as_str(), net(K::Tank, &t.id))));
    }
    for p in &m.pumps {
        for (kind, id) in [
            ("Curve", &p.head_curve), ("Curve", &p.efficiency_curve),
            ("Pattern", &p.speed_pattern), ("Pattern", &p.price_pattern),
        ] {
            uses.push((kind, id, net(K::Pump, &p.id)));
        }
    }
    let with_curve = m.valves.iter().filter(|v| matches!(v.kind, ValveType::Gpv | ValveType::Pcv));
    uses.extend(with_curve.map(|v| ("Curve", v.curve.as_str(), net(K::Valve, &v.id))));
    uses.push(("Pattern", &m.energy.price_pattern, Element::Item("Option", "global energy price".into())));
    for (kind, id, e) in uses {
        let known = if kind == "Pattern" { &patterns } else { &curves };
        if !id.is_empty() && !known.contains(id) {
            missing.entry((kind, id)).or_default().push(e);
        }
    }
    let mut missing: Vec<_> = missing.into_iter().collect();
    missing.sort_by_key(|(k, _)| *k);
    for ((kind, id), users) in missing {
        r.add(Rule::MissingReference, users, format!("{kind} \"{id}\" does not exist or is empty."))
            .hint(format!("Create the {} or choose another one.", kind.to_lowercase()));
    }
    let q = &m.quality;
    if q.analysis == QualityAnalysis::Trace && m.node(&q.trace_node).is_none() {
        r.add(Rule::MissingReference, vec![Element::Item("Option", "traced node".into())], format!(
            "The traced node \"{}\" does not exist.", q.trace_node
        )).hint("Choose an existing node in the quality options.");
    }
}

/// Elements named in simple controls and rules.
fn controls(m: &EpanetModel, net: &Net, r: &mut Report) {
    let g = &net.graph;
    // Kind of object, tested by the same abbreviations that the solver accepts.
    let is = |word: &str, list: &[&str]| {
        let w = word.to_ascii_uppercase();
        list.iter().any(|k| w.starts_with(k))
    };
    const NODES: [&str; 4] = ["NODE", "JUNC", "RESERV", "TANK"];
    const LINKS: [&str; 4] = ["LINK", "PIPE", "PUMP", "VALVE"];
    let missing = |w: &[&str]| -> Option<String> {
        let [kind, id] = w else { return None };
        if is(kind, &LINKS) && g.link(id).is_none() {
            Some(format!("link \"{id}\""))
        } else if is(kind, &NODES) && g.node(id).is_none() {
            Some(format!("node \"{id}\""))
        } else {
            None
        }
    };
    for line in &m.controls {
        let words: Vec<&str> = line.split(';').next().unwrap_or("").split_whitespace().collect();
        let e = || vec![Element::Item("Control", line.trim().to_owned())];
        // LINK id setting [IF NODE id ...]
        let named = [words.get(0..2), words.get(4..6)].into_iter().flatten();
        let lost: Vec<String> = named.filter_map(&missing).collect();
        if !lost.is_empty() {
            r.add(Rule::ControlTarget, e(), format!("The control names {}, which does not exist.", lost.join(" and ")))
                .hint("Correct the name or remove the control.").fix(Fix::RemoveControl { line: line.clone() });
        } else if let Some(l) = words.get(1).and_then(|id| g.link(id)) {
            let valve = l.checked_sub(m.pipes.len() + m.pumps.len()).map(|v| &m.valves[v]);
            let setting = words.get(2).is_some_and(|w| w.parse::<f64>().is_ok());
            if m.pipes.get(l).is_some_and(|p| p.status == PipeStatus::CheckValve) {
                r.add(Rule::ControlledCheckValve, e(), format!(
                    "The solver stops with error 207: pipe {} is a check valve.", g.links[l]
                )).hint("Remove the control, or make the pipe an ordinary one.")
                    .fix(Fix::RemoveControl { line: line.clone() });
            } else if valve.is_some_and(|v| v.kind == ValveType::Gpv) && setting {
                r.add(Rule::ControlledCheckValve, e(), format!(
                    "The solver stops with error 207: valve {} is a GPV without a setting.", g.links[l]
                )).hint("Use OPEN or CLOSED in the control.");
            }
        }
    }
    for rule in &m.rules {
        let lost: Vec<String> = rule.lines.iter().filter_map(|line| {
            let w: Vec<&str> = line.split(';').next().unwrap_or("").split_whitespace().collect();
            const CLAUSES: [&str; 5] = ["IF", "AND", "OR", "THEN", "ELSE"];
            let clause = w.first().is_some_and(|k| CLAUSES.iter().any(|c| k.eq_ignore_ascii_case(c)));
            clause.then(|| missing(w.get(1..3)?)).flatten()
        }).collect();
        if !lost.is_empty() {
            r.add(Rule::ControlTarget, vec![Element::Item("Rule", rule.name.clone())], format!(
                "The rule names {}, which does not exist.", lost.join(" and ")
            )).hint("Correct the rule or delete it.");
        }
    }
}

/// Why EPANET refuses a head curve, following its own three cases.
fn curve_problem(p: &[Point2]) -> Option<&'static str> {
    const TINY: f64 = 1e-6;
    match p {
        [] => Some("it has no points"),
        [a] => (a.x < TINY || a.y < TINY).then_some("flow and head of its design point must be above zero"),
        // Shutoff head, design and maximum flow define a power function.
        [a, b, c] if a.x == 0.0 => {
            if a.y < TINY || a.y - b.y < TINY || b.y - c.y < TINY || b.x < TINY || c.x - b.x < TINY {
                return Some("the head must fall while the flow rises");
            }
            let e = ((a.y - c.y) / (a.y - b.y)).ln() / (c.x / b.x).ln();
            (e <= 0.0 || e > 20.0).then_some("no power function fits its three points")
        }
        _ => p.windows(2).any(|w| w[1].y >= w[0].y).then_some("the head must fall from point to point"),
    }
}

fn pumps_and_curves(m: &EpanetModel, net: &Net, r: &mut Report) {
    let np = m.pipes.len();
    for (i, p) in m.pumps.iter().enumerate() {
        if p.head_curve.is_empty() {
            if p.power.is_none() {
                let text = "The solver stops with error 226: the pump has neither a head curve nor a power.";
                r.add(Rule::PumpUndefined, net.link(np + i), text)
                    .hint("Assign a head curve.");
            }
        } else if let Some(c) = m.curves.iter().find(|c| c.id == p.head_curve && !c.points.is_empty())
            && let Some(why) = curve_problem(&c.points)
        {
            r.add(Rule::PumpCurve, net.link(np + i), format!(
                "The solver stops with error 227 on curve {}: {why}.", p.head_curve
            )).hint("Correct the curve with the manufacturer's data.");
        }
    }
    for c in &m.curves {
        let e = || vec![Element::Item("Curve", c.id.clone())];
        if c.points.iter().any(|p| !p.is_finite()) {
            r.add(Rule::InvalidValue, e(), "A point of the curve is not a number.").hint("Correct the point.");
        } else if let Some(i) = first_not_rising(c.points.iter().map(|p| p.x)) {
            let f = r.add(Rule::CurveOrder, e(), format!(
                "The solver stops with error 230: the X value of point {} is not above the one before.", i + 1
            ));
            f.hint("Sort the points and remove repeated X values.");
            let mut x: Vec<f64> = c.points.iter().map(|p| p.x).collect();
            x.sort_by(f64::total_cmp);
            if first_not_rising(x.into_iter()).is_none() {
                f.fix(Fix::SortCurve { curve: c.id.clone() });
            }
        } else if c.kind == CurveType::Volume && first_not_rising(c.points.iter().map(|p| p.y)).is_some() {
            r.add(Rule::CurveOrder, e(), "The volume must rise with the level.").hint("Correct the volume curve.");
        }
    }
}

fn valves(m: &EpanetModel, net: &Net, r: &mut Report) {
    use ValveType::{Fcv, Gpv, Prv, Psv};
    let g = &net.graph;
    let (first, nj) = (m.pipes.len() + m.pumps.len(), m.junctions.len());
    let mut at: HashMap<usize, Vec<usize>> = HashMap::new();
    for (i, v) in m.valves.iter().enumerate() {
        let l = first + i;
        if v.kind == Gpv {
            let points = m.curves.iter().find(|c| c.id == v.curve).map_or(0, |c| c.points.len());
            if v.curve.is_empty() || points == 1 {
                let text = "A general purpose valve needs a head loss curve with at least two points.";
                r.add(Rule::MissingReference, net.link(l), text)
                    .hint("Assign its head loss curve.");
            }
        }
        let Some((a, b)) = g.ends[l] else { continue };
        if !matches!(v.kind, Prv | Psv | Fcv) {
            continue;
        }
        let source = if a >= nj { Some(a) } else { (b >= nj).then_some(b) };
        if let Some(s) = source {
            r.add(Rule::ValveAtSource, net.link(l), format!(
                "The solver stops with error 219: a {} may not be connected directly to {}.", v.kind, net.nodes[s].label()
            )).hint("Put a short pipe between them.").fix(Fix::SeparateValve { valve: v.id.clone() });
        }
        for n in if a == b { vec![a] } else { vec![a, b] } {
            at.entry(n).or_default().push(i);
        }
    }
    // Pairs that share a node, tested with the solver's own rules.
    let mut pairs: Vec<(usize, usize)> = at.values()
        .flat_map(|v| v.iter().enumerate().flat_map(move |(k, &i)| v[k + 1..].iter().map(move |&j| (i.min(j), i.max(j)))))
        .collect();
    pairs.sort_unstable();
    pairs.dedup();
    let against = |i: usize, j: usize| {
        let (a, b) = g.ends[first + i].expect("indexed above");
        let (c, d) = g.ends[first + j].expect("indexed above");
        match (m.valves[i].kind, m.valves[j].kind) {
            (Prv, Prv) => b == d || a == d || b == c,
            (Psv, Psv) => a == c || a == d || b == c,
            (Prv, Psv) => b == c,
            (Fcv, Psv) => b == c,
            (Fcv, Prv) => a == d,
            _ => false,
        }
    };
    for (i, j) in pairs {
        if against(i, j) || against(j, i) {
            let mut e = net.link(first + i);
            e.extend(net.link(first + j));
            r.add(Rule::ValvePair, e, format!(
                "The solver stops with error 220: {} {} and {} {} meet at one node and both try to fix its pressure or flow.",
                m.valves[i].kind, m.valves[i].id, m.valves[j].kind, m.valves[j].id
            )).hint("Put a pipe between them or remove one.");
        }
    }
    if m.valves.iter().any(|v| v.kind == Prv) && let Some(limit) = net.criterion(Criterion::PrvSetting, r) {
        let unit = m.hydraulics.pressure_unit();
        let high = |v: &Valve| v.kind == Prv && unit.to_meters(v.setting) > limit.value + 1e-6;
        for (i, v) in m.valves.iter().enumerate().filter(|(_, v)| high(v)) {
            r.add(Rule::PrvSetting, net.link(first + i), format!(
                "The setting {} is above {} {}.",
                fmt_trim(v.setting, 1), fmt_trim(unit.from_meters(limit.value), 1), unit.label()
            )).hint("Lower the setting or confirm the zone's pressure.").limit(&limit);
        }
    }
}

/// Extreme of `values` with its time index; `sign` 1 finds the largest, -1 the smallest.
fn extreme(values: impl Iterator<Item = (usize, f64)>, sign: f64) -> Option<(f64, usize)> {
    values.filter(|(_, v)| v.is_finite()).map(|(t, v)| (v, t)).max_by(|a, b| (sign * a.0).total_cmp(&(sign * b.0)))
}

fn simulation(m: &EpanetModel, net: &Net, res: &EpanetResults, r: &mut Report) {
    let g = &net.graph;
    solver_warnings(&res.warnings, |t| {
        if [1, 2].iter().any(|c| t == error_text(*c)) { Rule::Unbalanced } else { Rule::SolverWarning }
    }, r);
    let topic = "Pressures, velocities, head loss, water age, tanks and pumps in operation";
    let (node, link) = match (columns(&g.nodes, |id| res.node_idx(id)), columns(&g.links, |id| res.link_idx(id))) {
        (Ok(n), Ok(l)) => (n, l),
        (Err(e), _) | (_, Err(e)) => return r.skip(topic, e),
    };
    if res.periods() == 0 || res.status.rows() != res.periods() {
        return r.skip(topic, "The results hold a statistic instead of a time series. Set the report statistic to None.");
    }
    let h = &m.hydraulics;
    let nj = m.junctions.len();
    let periods = res.periods();
    let at = |t: usize| res.time_label(t);
    let directed = one_way(m);
    // Whether each junction is connected to a source, period by period.
    let supplied: Vec<Vec<bool>> = (0..periods).map(|t| {
        let s = res.status.row(t);
        let via = g.reach(nj..g.nodes.len(), |l, from, _| {
            s[link[l]] > 0.5 && (!directed[l] || g.ends[l].is_some_and(|(a, _)| a == from))
        });
        via[..nj].iter().map(|v| *v != UNREACHED).collect()
    }).collect();

    let unit = h.pressure_unit();
    let pressure = |p: f64| format!("{} {}", fmt_trim(p, 2), unit.label());
    let low = net.criterion(Criterion::MinPressure, r);
    let high = net.criterion(Criterion::MaxStaticPressure, r);
    let demands = Demands::new(m);
    for (i, j) in m.junctions.iter().enumerate() {
        let consumer = demands.average(j) > 0.0;
        // Pressures of cut-off junctions are numerical leftovers.
        let series = || (0..periods).filter(|t| supplied[*t][i]).filter_map(|t| Some((t, res.pressure.get(t, node[i])?)));
        let wanted = |t: usize| res.full_demand.get(t, node[i]).filter(|q| *q > 0.0);
        let dry: Vec<usize> = (0..periods).filter(|&t| !supplied[t][i] && wanted(t).is_some()).collect();
        if let Some(&t) = dry.first() {
            r.add(Rule::Unsupplied, net.node(i), format!(
                "Closed links cut the junction off from every source in {} of {periods} periods, first at {}, while it has \
                 demand.", dry.len(), at(t)
            )).hint("Check the valve states and controls.");
        }
        let short = (0..periods).filter_map(|t| {
            Some((t, 1.0 - res.demand_deficit.get(t, node[i])? / wanted(t)?))
        });
        if let Some((s, t)) = extreme(short, -1.0).filter(|(s, t)| *s < 0.999 && supplied[*t][i]) {
            r.add(Rule::DemandNotMet, net.node(i), format!(
                "Only {} % of the demand is met at {}.", fmt_trim(100.0 * s, 1), at(t)
            )).hint("Raise the pressure or enlarge the supplying pipes.");
        }
        let Some((p, t)) = extreme(series(), -1.0) else { continue };
        if p < -unit.from_meters(0.01) {
            r.add(Rule::NegativePressure, net.node(i), format!("The pressure falls to {} at {}.", pressure(p), at(t)))
                .hint("The computed flows cannot occur in reality. Raise the head, enlarge pipes or lower the demand.");
        } else if consumer && let Some(l) = low.as_ref().filter(|l| unit.to_meters(p) < l.value - 1e-6) {
            r.add(Rule::LowPressure, net.node(i), format!(
                "The lowest pressure is {} at {}, below {}.", pressure(p), at(t), pressure(unit.from_meters(l.value))
            )).hint("Raise the head, enlarge the supplying pipes or change the pressure zone.").limit(l);
        }
        if let (Some(l), Some((p, t))) = (&high, extreme(series(), 1.0)) && unit.to_meters(p) > l.value + 1e-6 {
            r.add(Rule::HighPressure, net.node(i), format!(
                "The highest pressure is {} at {}, above {}.", pressure(p), at(t), pressure(unit.from_meters(l.value))
            )).hint("Add a pressure reducing valve or change the pressure zone.").limit(l);
        }
    }

    let k = h.flow_units.meters_per_length();
    let (slow, fast) = (net.criterion(Criterion::MinVelocity, r), net.criterion(Criterion::MaxVelocity, r));
    let steep = net.criterion(Criterion::MaxUnitHeadloss, r);
    let peak = |s: &Series, l: usize| extreme(s.column(link[l]).map(f64::abs).enumerate(), 1.0);
    for l in 0..m.pipes.len() {
        let Some((v, t)) = peak(&res.velocity, l) else { continue };
        let v = v * k;
        if let Some(x) = fast.as_ref().filter(|x| v > x.value + 1e-6) {
            r.add(Rule::HighVelocity, net.link(l), format!(
                "The velocity reaches {} at {}, above {}.", net.velocity(v), at(t), net.velocity(x.value)
            )).hint("Choose a larger diameter.").limit(x);
        } else if let Some(x) = slow.as_ref().filter(|x| v < x.value - 1e-6) {
            let text = if v < 1e-4 { "No water flows through the pipe at any time.".into() } else {
                format!("The highest velocity is {} at {}, below {}.", net.velocity(v), at(t), net.velocity(x.value))
            };
            r.add(Rule::LowVelocity, net.link(l), text)
                .hint("Water stays long in the pipe. Reduce the diameter where pressure and fire flow allow.").limit(x);
        }
        if let (Some(x), Some((s, t))) = (&steep, peak(&res.unit_headloss, l)) && s > x.value + 1e-6 {
            let u = h.flow_units.unit_headloss_label();
            r.add(Rule::HighHeadloss, net.link(l), format!(
                "The unit head loss reaches {} {u} at {}, above {} {u}.", fmt_trim(s, 2), at(t), fmt_trim(x.value, 2)
            )).hint("Choose a larger diameter.").limit(x);
        }
    }
    let why = "Only pressures during the simulation are compared with the maximum static pressure.";
    r.skip("Pressure without flow", why);
    water_age(m, net, res, &node, r);
    tanks(m, net, res, &node, r);

    for (i, p) in m.pumps.iter().enumerate() {
        if periods > 1 && res.flow.column(link[m.pipes.len() + i]).all(|q| q.abs() < 1e-6) {
            r.add(Rule::PumpIdle, net.link(m.pipes.len() + i), "The pump never delivers water.")
                .hint("Normal for a standby pump; otherwise check its status, controls and head.");
        }
        let Some(c) = m.curves.iter().find(|c| c.id == p.head_curve) else { continue };
        // A single design point stands for a curve that ends at twice its flow.
        let end = if let [a] = &c.points[..] { 2.0 * a.x } else { c.points.last().map_or(f64::INFINITY, |p| p.x) };
        let l = m.pipes.len() + i;
        let over = (0..periods).filter_map(|t| {
            let speed = res.setting.get(t, link[l]).filter(|s| *s > 0.0)?;
            Some((t, res.flow.get(t, link[l])? / (end * speed)))
        });
        if let Some((x, t)) = extreme(over, 1.0).filter(|(x, _)| *x > 1.0 + 1e-6) {
            let speed = res.setting.get(t, link[l]).unwrap_or(1.0);
            let u = h.flow_units.label();
            r.add(Rule::PumpRange, net.link(l), format!(
                "The pump delivers {} {u} at {}, beyond the end of its curve at {} {u}.",
                fmt_trim(x * end * speed, 2), at(t), fmt_trim(end * speed, 2)
            )).hint("Choose a larger pump or extend the curve with the manufacturer's data.");
        }
    }
}

fn water_age(m: &EpanetModel, net: &Net, res: &EpanetResults, node: &[usize], r: &mut Report) {
    let Some(limit) = net.criterion(Criterion::MaxWaterAge, r) else { return };
    if m.quality.analysis != QualityAnalysis::Age {
        return r.skip("Water age", "The quality analysis is not set to Age.");
    }
    let end = *res.times.last().expect("checked by the caller");
    if (end as f64) < limit.value * 3600.0 {
        r.skip("Water age", format!(
            "The simulation of {} h is shorter than the limit of {} h, so older water cannot show.",
            fmt_trim(end as f64 / 3600.0, 1), fmt_trim(limit.value, 1)
        ));
    }
    // The start values are arbitrary; only the last day shows the settled state.
    let first = res.times.partition_point(|t| *t < end - 86_400);
    for (i, _) in m.junctions.iter().enumerate() {
        let ages = (first..res.periods()).filter_map(|t| Some((t, res.node_quality.get(t, node[i])?)));
        if let Some((a, t)) = extreme(ages, 1.0).filter(|(a, _)| *a > limit.value) {
            r.add(Rule::WaterAge, net.node(i), format!(
                "The water is {} h old at {}, above {} h.", fmt_trim(a, 1), res.time_label(t), fmt_trim(limit.value, 1)
            )).hint("Flush the pipe, reduce diameters or storage, or close a loop.").limit(&limit);
        }
    }
}

fn tanks(m: &EpanetModel, net: &Net, res: &EpanetResults, node: &[usize], r: &mut Report) {
    if m.tanks.is_empty() {
        return;
    }
    if m.times.duration <= 0 {
        return r.skip("Filling and emptying of tanks", "The simulation covers a single instant.");
    }
    let first = m.junctions.len() + m.reservoirs.len();
    let unit = m.hydraulics.flow_units.length_label();
    for (i, t) in m.tanks.iter().enumerate() {
        let range = t.max_level - t.min_level;
        let level: Vec<f64> = res.head.column(node[first + i]).map(|h| h - t.elevation).collect();
        let (Some(&start), Some(&end)) = (level.first(), level.last()) else { continue };
        if !(range > 0.0) || t.diameter == 0.0 && t.volume_curve.is_empty() {
            continue;
        }
        let show = |v: f64| format!("{} {unit}", fmt_trim(v, 2));
        let e = || net.node(first + i);
        let tol = 0.005 * range;
        if let Some(p) = level.iter().position(|v| *v <= t.min_level + tol) {
            r.add(Rule::TankEmpties, e(), format!(
                "The level reaches the minimum of {} at {}.", show(t.min_level), res.time_label(p)
            )).hint("Enlarge the storage, or start the pumps earlier.");
        }
        let full = level.iter().filter(|v| **v >= t.max_level - tol).count();
        if 2 * full > level.len() {
            r.add(Rule::TankStaysFull, e(), format!("The tank is full in {full} of {} periods.", level.len()))
                .hint("Its volume is hardly used and the water ages. Lower the inlet head or the switching levels.");
        }
        if m.times.duration >= 86_400 && (end - start).abs() > 0.1 * range {
            r.add(Rule::TankDrift, e(), format!(
                "The level goes from {} to {} over the simulation instead of returning.", show(start), show(end)
            )).hint("Inflow and outflow do not balance over the day. Adjust the pump schedule first.");
        }
    }
}
