//! Reaches that cannot be designed within the limits, with everything needed to decide.

use super::check::{View, starts};
use super::grade::Demand;
use super::manning::fall;
use super::net::{NONE, Net};
use super::route::Layout;
use super::*;
use crate::geometry::point_along;
use crate::swmm::lift_station::suggest;

/// Smaller excesses are rounding.
const TOLERANCE: f64 = 0.002;
/// Limits of the search for other routes.
const TRIALS: usize = 200;
const TRIALS_EACH: usize = 12;

/// How far a graded network breaks the depth limit and the levels of its outlets, summed up.
fn excess(net: &Net) -> f64 {
    net.pipes.iter().map(|p| {
        let deep = (net.nodes[p.from].ground - p.start - p.limit).max(net.nodes[p.to].ground - p.end - p.limit).max(0.0);
        let end = &net.nodes[p.to];
        deep + if end.anchor { (end.floor - p.end).max(0.0) } else { 0.0 }
    }).sum()
}

/// Height rounded up to a centimetre.
fn up(v: f64) -> f64 {
    (v * 100.0 - 1e-6).ceil() / 100.0
}

impl Net {
    /// The network with the directions of another layout.
    fn turned(&self, lay: &Layout) -> Self {
        let mut net = self.clone();
        for l in &lay.reversed {
            if let Some(p) = net.pipe(*l) {
                let p = &mut net.pipes[p];
                std::mem::swap(&mut p.from, &mut p.to);
            }
        }
        net
    }
}

impl View<'_> {
    fn below_limit(&self, i: usize) -> bool {
        self.depths(i).iter().any(|d| *d > self.net.pipes[i].limit + TOLERANCE)
    }

    fn short_of_outlet(&self, i: usize) -> f64 {
        let p = &self.net.pipes[i];
        let end = &self.net.nodes[p.to];
        if end.anchor { end.floor - p.end } else { 0.0 }
    }

    pub fn unresolved(&self) -> Vec<Unresolved> {
        let net = self.net;
        let mut rank = vec![0; net.nodes.len()];
        self.lay.order.iter().enumerate().for_each(|(r, n)| rank[*n] = r);
        let mut deep: Vec<usize> = (0..net.pipes.len()).filter(|i| self.below_limit(*i)).collect();
        deep.sort_by_key(|i| (rank[net.pipes[*i].from], *i));
        // A row goes on in the outlet of a manhole; where rows meet, the lowest one does.
        let mut rows: Vec<Vec<usize>> = Vec::new();
        let mut row_of = vec![NONE; net.pipes.len()];
        for i in deep {
            let up = self.into[net.pipes[i].from].iter().copied().filter(|j| row_of[*j] != NONE);
            let up = up.min_by(|a, b| net.pipes[*a].end.total_cmp(&net.pipes[*b].end)).filter(|_| self.is_main(i));
            let row = up.map_or(NONE, |j| row_of[j]);
            row_of[i] = if row == NONE { rows.len() } else { row };
            match rows.get_mut(row_of[i]) {
                Some(r) => r.push(i),
                None => rows.push(vec![i]),
            }
        }
        let mut trials = 0;
        let mut out: Vec<Unresolved> = rows.iter().map(|r| self.too_deep(r, &mut trials)).collect();
        for i in (0..net.pipes.len()).filter(|i| self.short_of_outlet(*i) > TOLERANCE) {
            out.push(self.too_low(i, &mut trials));
        }
        for &i in &self.graded.small {
            out.push(self.too_small(i));
        }
        out
    }

    fn item(&self, reason: Reason, row: &[usize], text: String, site: Site) -> Unresolved {
        let (net, i) = (self.net, row[0]);
        let p = &net.pipes[i];
        let c = &self.m.conduits[p.link];
        let line: Vec<Point2> =
            std::iter::once(net.nodes[p.from].pos).chain(c.vertices.iter().copied()).chain([net.nodes[p.to].pos]).collect();
        let reaches = row.iter().map(|j| {
            let q = &net.pipes[*j];
            let [depth_from_m, depth_to_m] = self.depths(*j);
            DeepReach {
                conduit: net.name(*j).into(), from: net.id(q.from).into(), to: net.id(q.to).into(), length_m: q.length,
                diameter_m: q.d, depth_from_m, depth_to_m, depth_limit_m: q.limit,
            }
        });
        Unresolved {
            reason,
            conduit: net.name(i).to_owned(),
            position: point_along(&line, 0.5).map_or(line[0], |p| p.0),
            text,
            reaches: reaches.collect(),
            site,
            choices: Vec::new(),
        }
    }

    fn too_deep(&self, row: &[usize], trials: &mut usize) -> Unresolved {
        let (net, show) = (self.net, self.show);
        let i = row[0];
        let p = &net.pipes[i];
        let chain = self.chain(i);
        let cause = net.pipes[chain[0]].from;
        let deepest = row.iter().flat_map(|j| self.depths(*j)).fold(0.0, f64::max);
        let [from, to] = self.depths(i);
        let at = if from > p.limit + TOLERANCE { p.from } else { p.to };
        let steep = self.graded.steep.iter().any(|(j, _)| *j == i);
        let rise = net.nodes[p.to].ground - net.nodes[cause].ground;
        let reason = if steep {
            Reason::SteepGround
        } else if rise > 0.0 {
            Reason::GroundRises
        } else {
            Reason::LongFlatRoute
        };
        let head = format!("{} would be {} deep at {}; the limit is {}.", net.name(i), show.length(from.max(to)), net.id(at), show.length(p.limit));
        let start = net.id(cause);
        let why = match reason {
            Reason::SteepGround => "The ground falls faster than the sewer may.".to_owned(),
            Reason::GroundRises => format!("From {start} on the ground rises by {} on the way to the outlet.", show.length(rise)),
            _ => format!("The sewer runs {} from {start} at the least slope, faster than the ground falls.", show.length(self.length(&chain))),
        };
        // A hollow is drained at its lowest place, a long street as late as possible.
        let low = |a: &usize, b: &usize| net.nodes[net.pipes[*a].from].ground.total_cmp(&net.nodes[net.pipes[*b].from].ground);
        let well = match reason {
            Reason::GroundRises => (0..chain.len()).rev().min_by(|a, b| low(&chain[*a], &chain[*b])).unwrap_or(0),
            _ => chain.len() - 1,
        };
        let way = [&chain[well..], &self.way(p.to)].concat();
        let height = |k: &usize| net.nodes[net.pipes[way[*k]].to].ground;
        let far = match reason {
            Reason::GroundRises => (0..chain.len() - well - 1 + row.len()).max_by(|a, b| height(a).total_cmp(&height(b))).map_or(1, |k| k + 1),
            _ => 1,
        };
        let mut u = self.item(reason, row, format!("{head} {why}"), self.site(&way, far));
        if steep && !self.state.options.add_manholes {
            u.choices.push(Choice::AddManholes);
        }
        u.choices.extend(self.other_routes(&chain, trials));
        u.choices.extend(self.fill(&chain, row, deepest - p.limit));
        u.choices.extend(self.station(&u.site));
        u.choices.push(Choice::AllowDepth { conduits: row.iter().map(|j| net.name(*j).to_owned()).collect(), limit_m: up(deepest) });
        u
    }

    fn too_low(&self, i: usize, trials: &mut usize) -> Unresolved {
        let (net, show, p) = (self.net, self.show, &self.net.pipes[i]);
        let chain = self.chain(i);
        let short = self.short_of_outlet(i);
        let text = format!(
            "{} arrives {} below the lowest level that {} can take. The sewer runs {} from {} at the least slope.",
            net.name(i), show.length(short), net.id(p.to), show.length(self.length(&chain)), net.id(net.pipes[chain[0]].from)
        );
        let mut u = self.item(Reason::OutletTooHigh, &[i], text, self.site(&[i], 1));
        u.choices.extend(self.other_routes(&chain, trials));
        u.choices.extend(self.fill(&chain, &[i], short));
        u.choices.extend(self.station(&u.site));
        u.choices.push(Choice::LowerOutlet { node: net.id(p.to).to_owned(), level_m: p.end });
        u
    }

    fn too_small(&self, i: usize) -> Unresolved {
        let (net, show, p) = (self.net, self.show, &self.net.pipes[i]);
        let text = format!(
            "{} has to carry {}, more than the largest listed diameter {} can. Add larger diameters to the design basis or divert flow.",
            net.name(i), show.flow(1000.0 * self.run.flow[p.link]), show.diameter(1000.0 * p.d)
        );
        self.item(Reason::NoDiameter, &[i], text, self.site(&[i], 1))
    }

    /// The sewers that lead from the place where the ground fixes the level down to pipe `i`.
    fn chain(&self, i: usize) -> Vec<usize> {
        let mut out = vec![i];
        while let Some(j) = out.last().map(|j| self.graded.feeder[*j]).filter(|j| *j != NONE) {
            out.push(j);
        }
        out.reverse();
        out
    }

    fn length(&self, pipes: &[usize]) -> f64 {
        pipes.iter().map(|p| self.net.pipes[*p].length).sum()
    }

    /// Sewers from a node to the outlet.
    fn way(&self, from: usize) -> Vec<usize> {
        let (mut out, mut at) = (Vec::new(), from);
        while let Some(p) = self.net.pipe(self.lay.main[at]) {
            out.push(p);
            at = self.net.pipes[p].to;
        }
        out
    }

    fn flattest(&self, d: f64) -> f64 {
        self.lim.size(d).map_or(self.lim.sizes[0].flattest, |s| s.flattest)
    }

    /// Whether sewers that start at least cover get from the first node of `way` to the surface or
    /// to the outlet within the depth limit.
    fn runs_free(&self, way: &[usize]) -> bool {
        let net = self.net;
        let Some(first) = way.first().map(|p| &net.pipes[*p]) else { return true };
        let mut level = self.lim.highest(net.nodes[first.from].ground, first.d);
        for p in way.iter().map(|p| &net.pipes[*p]) {
            let next = &net.nodes[p.to];
            let goal = self.lim.highest(next.ground, p.d);
            let end = level - fall(self.flattest(p.d), p.length);
            if next.anchor {
                return end >= next.floor - 1e-6;
            }
            if end >= goal {
                return true;
            }
            if next.ground - end > p.limit {
                return false;
            }
            level = end;
        }
        true
    }

    /// Whether the sewers of `way`, turned round, drain back to its first node.
    fn drains_back(&self, way: &[usize]) -> bool {
        let net = self.net;
        let Some(last) = way.last().map(|p| &net.pipes[*p]) else { return true };
        let mut level = self.lim.highest(net.nodes[last.to].ground, last.d);
        way.iter().rev().map(|p| &net.pipes[*p]).all(|p| {
            let g = net.nodes[p.from].ground;
            level = self.lim.highest(g, p.d).min(level - fall(self.flattest(p.d), p.length));
            g - level <= p.limit
        })
    }

    /// A lift station at the start of `way`. It pumps to the first manhole on the way from where
    /// gravity takes over again, or `far` conduits downstream if there is none.
    fn site(&self, way: &[usize], far: usize) -> Site {
        let net = self.net;
        let reach = (1..=way.len()).take_while(|k| self.drains_back(&way[..k - 1])).last().unwrap_or(1);
        let k = (1..=reach).find(|k| self.runs_free(&way[*k..])).unwrap_or(far.clamp(1, reach));
        let way = &way[..k];
        let last = &net.pipes[way[k - 1]];
        let mut route = Vec::new();
        for (j, p) in way.iter().map(|p| &net.pipes[*p]).enumerate() {
            if j > 0 {
                route.push(net.nodes[p.from].pos);
            }
            route.extend(self.m.conduits[p.link].vertices.iter().copied());
        }
        // With rain in the project the mean of the simulation is not a mean sewage flow.
        let dry = self.m.subcatchments.is_empty();
        Site {
            node: net.id(net.pipes[way[0]].from).to_owned(),
            discharge_node: net.id(last.to).to_owned(),
            peak_lps: way.iter().map(|p| 1000.0 * self.run.flow[net.pipes[*p].link]).fold(0.0, f64::max),
            average_lps: if dry { self.run.mean_flow(&net.graph.links[last.link]) } else { None },
            discharge_level: Some(net.discharge_level(self.lim, &self.lay.main, last.to, last.d)),
            route,
            length_m: Some(self.length(way)),
        }
    }

    fn station(&self, site: &Site) -> Option<Choice> {
        let well = self.net.graph.node(&site.node).map(|n| &self.net.nodes[n])?;
        if site.discharge_node.is_empty() || well.anchor {
            return None;
        }
        Some(Choice::LiftStation(Box::new(suggest(self.m, site, self.m.settings.crs.as_ref(), None).spec)))
    }

    /// Filling at the node that fixes the level lifts the whole row, unless another manhole on the
    /// way has too little cover for it.
    fn fill(&self, chain: &[usize], row: &[usize], by: f64) -> Option<Choice> {
        let net = self.net;
        let spare = |i: &usize| {
            let p = &net.pipes[*i];
            self.lim.highest(net.nodes[p.from].ground, p.d) - p.start
        };
        if chain[1..].iter().chain(&row[1..]).any(|i| spare(i) < by) {
            return None;
        }
        let n = net.pipes[chain[0]].from;
        Some(Choice::RaiseGround { node: net.id(n).to_owned(), level_m: up(net.nodes[n].ground + by) })
    }

    /// Other outlets for the nodes along `chain` that solve the problem at its end.
    fn other_routes(&self, chain: &[usize], trials: &mut usize) -> Vec<Choice> {
        let (net, before) = (self.net, excess(self.net));
        let Some(&last) = chain.last() else { return Vec::new() };
        let own = self.depths(last).iter().map(|d| d - net.pipes[last].limit).fold(self.short_of_outlet(last), f64::max);
        let mut found: Vec<(f64, Choice)> = Vec::new();
        let mut tried = 0;
        for at in chain.iter().map(|i| net.pipes[*i].from) {
            for &(l, _) in net.graph.neighbors(at) {
                if *trials >= TRIALS || tried >= TRIALS_EACH {
                    break;
                }
                let Some(main) = net.switched(&self.lay.main, at, l) else { continue };
                (tried, *trials) = (tried + 1, *trials + 1);
                let lay = net.orient(main, None);
                let mut other = net.turned(&lay);
                let need = Demand::new(self.state.inflow.collect(&other, &lay));
                other.grade(&lay, &starts(&other, &lay), self.lim, &need);
                let after = excess(&other);
                if after < before - 0.9 * own {
                    found.push((after, Choice::Reroute { node: net.id(at).to_owned(), conduit: net.graph.links[l].clone() }));
                }
            }
        }
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        found.into_iter().take(2).map(|f| f.1).collect()
    }
}
