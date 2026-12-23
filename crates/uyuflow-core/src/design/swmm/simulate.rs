//! Runs of the SWMM engine and what the design needs from them.

use std::collections::HashMap;
use std::sync::Arc;

use super::net::{NONE, Net};
use super::route::Layout;
use super::{DesignError, Options};
use crate::cancel::Job;
use crate::swmm::engine::SwmmEngine;
use crate::swmm::model::{RainSource, SwmmFlowUnit, SwmmModel};
use crate::swmm::results::{SwmmLinkParameter, SwmmNodeParameter, SwmmResults};
use crate::units::FT3_L;

/// Peak values of one simulation, by node and link index of the model that was run. The status
/// report has the peaks of every routing step but few digits, the results file has all digits but
/// only the reporting times; both are lower bounds after half a digit is taken off the former.
#[derive(Debug, Clone)]
pub(super) struct Run {
    pub results: Arc<SwmmResults>,
    /// Greatest forward flow, m³/s.
    pub flow: Vec<f64>,
    /// The same at the reporting times only.
    seen: Vec<f64>,
    pub velocity: Vec<f64>,
    /// Greatest depth ratio.
    pub fullness: Vec<f64>,
    /// Greatest water depth above the node invert, m.
    pub depth: Vec<f64>,
    /// Overflow volume, m³.
    pub flooding: Vec<f64>,
}

/// Rows of a summary table of the status report, split at blanks.
fn table<'a>(report: &'a str, title: &str) -> Vec<Vec<&'a str>> {
    let Some(at) = report.find(title) else { return Vec::new() };
    let mut rules = 0;
    // The title is followed by a line of asterisks; the next one belongs to the next table.
    report[at..]
        .lines()
        .skip(2)
        .take_while(|l| !l.trim_start().starts_with("****"))
        .skip_while(|l| {
            rules += usize::from(l.trim_start().starts_with("-----"));
            rules < 2
        })
        .skip(1)
        .take_while(|l| !l.trim().is_empty())
        .map(|l| l.split_whitespace().collect())
        .collect()
}

/// Half of the last digit of the flows in the report.
fn half_digit(units: SwmmFlowUnit) -> f64 {
    if matches!(units, SwmmFlowUnit::Cms | SwmmFlowUnit::Mgd) { 0.000_5 } else { 0.005 }
}

fn number(row: &[&str], at: usize) -> f64 {
    row.get(at).and_then(|t| t.trim_start_matches('>').parse().ok()).unwrap_or(0.0)
}

impl Run {
    pub fn new(m: &SwmmModel, o: &Options, job: &Job) -> Result<Self, DesignError> {
        let r = SwmmEngine::run_job(m, o.base_dir.as_deref(), job)
            .map_err(|e| if e.is_cancelled() { DesignError::Cancelled } else { DesignError::Engine(e) })?;
        Self::read(m, r)
    }

    fn read(m: &SwmmModel, r: SwmmResults) -> Result<Self, DesignError> {
        let units = m.options.flow_units;
        let (k, to_m3s) = (units.meters_per_length(), units.flow_unit().lps_per_unit() / 1000.0);
        let gone = |what: &str| DesignError::Engine(crate::epanet::results::SimulationError::new(0, format!("{what} is not in the results")));
        let nodes = m.nodes().map(|n| r.node_idx(n.id).ok_or_else(|| gone(n.id))).collect::<Result<Vec<_>, _>>()?;
        let links = m.links().map(|l| r.link_idx(l.id).ok_or_else(|| gone(l.id))).collect::<Result<Vec<_>, _>>()?;
        let link_peaks = |p| -> Vec<f64> { (0..links.len()).map(|i| r.link_series(p).column(i).fold(0.0, f64::max)).collect() };
        let seen = link_peaks(SwmmLinkParameter::Flow);
        let mut flow = seen.clone();
        let mut velocity = link_peaks(SwmmLinkParameter::Velocity);
        let mut fullness = link_peaks(SwmmLinkParameter::Depth);
        for (f, full) in fullness.iter_mut().zip(&r.link_full_depth) {
            *f = if *full > 0.0 { *f / full } else { 0.0 };
        }
        let half = half_digit(units);
        let raise = |v: &mut f64, printed: f64, half: f64| *v = v.max(printed - half);
        for row in table(&r.report, "Link Flow Summary") {
            // name, type, flow, day, time, velocity, flow ratio, depth ratio
            let Some(i) = row.first().and_then(|id| r.link_idx(id)) else { continue };
            raise(&mut flow[i], number(&row, 2), half);
            if row.len() == 8 && row[1] == "CONDUIT" {
                raise(&mut velocity[i], number(&row, 5), 0.005);
                raise(&mut fullness[i], number(&row, 7), 0.005);
            }
        }
        let mut depth: Vec<f64> =
            (0..nodes.len()).map(|i| r.node_series(SwmmNodeParameter::Depth).column(i).fold(0.0, f64::max)).collect();
        for row in table(&r.report, "Node Depth Summary") {
            // name, type, average, greatest depth, ...
            if let Some(i) = row.first().and_then(|id| r.node_idx(id)) {
                raise(&mut depth[i], number(&row, 3), 0.005);
            }
        }
        let mut flooding = vec![0.0; nodes.len()];
        let volume = if units.is_si() { 1000.0 } else { FT3_L / 7.48 * 1000.0 };
        for row in table(&r.report, "Node Flooding Summary") {
            // name, hours, rate, day, time, volume in 10⁶ litres or gallons, ponded
            if let Some(i) = row.first().and_then(|id| r.node_idx(id)) {
                // A row alone proves flooding, even if its volume rounds to zero.
                flooding[i] = (number(&row, 5) * volume).max(1e-3);
            }
        }
        let by = |v: &[f64], at: &[usize], scale: f64| at.iter().map(|i| v[*i] * scale).collect::<Vec<_>>();
        Ok(Self {
            flow: by(&flow, &links, to_m3s),
            seen: by(&seen, &links, to_m3s),
            velocity: by(&velocity, &links, k),
            fullness: by(&fullness, &links, 1.0),
            depth: by(&depth, &nodes, k),
            flooding: by(&flooding, &nodes, 1.0),
            results: Arc::new(r),
        })
    }

    /// Water that surges into empty pipes, also from the outfall, is no design flow. Between the
    /// reporting times only as much counts as can come from the inflows upstream.
    pub fn without_surges(&mut self, net: &Net, lay: &Layout, inflow: &Inflow) {
        for (p, most) in net.pipes.iter().zip(inflow.limits(net, lay)) {
            self.flow[p.link] = self.flow[p.link].min(most).max(self.seen[p.link]);
        }
    }

    /// Mean flow of a link over the simulation, L/s.
    pub fn mean_flow(&self, id: &str) -> Option<f64> {
        let r = &self.results;
        let i = r.link_idx(id)?;
        let sum: f64 = r.link_series(SwmmLinkParameter::Flow).column(i).sum();
        (r.periods() > 0).then(|| r.flow_units.flow_unit().to_lps(sum / r.periods() as f64))
    }
}

/// Flows that enter the network at its nodes. They do not depend on the sewers.
#[derive(Debug, Clone, Default)]
pub(super) struct Inflow {
    /// m³/s per reporting period, by node name; nodes without inflow are left out.
    at: HashMap<String, Vec<f64>>,
    /// Greatest inflow of any routing step, m³/s.
    peak: HashMap<String, f64>,
    periods: usize,
}

impl Inflow {
    pub fn read(r: &SwmmResults) -> Self {
        let to_m3s = r.flow_units.flow_unit().lps_per_unit() / 1000.0;
        let series = r.node_series(SwmmNodeParameter::LateralInflow);
        let at = r.node_ids.iter().enumerate().filter_map(|(i, id)| {
            let q: Vec<f64> = series.column(i).map(|q| q.max(0.0) * to_m3s).collect();
            q.iter().any(|q| *q > 1e-9).then(|| (id.to_ascii_uppercase(), q))
        });
        // name, type, greatest lateral inflow, ...
        let half = half_digit(r.flow_units);
        let peak = table(&r.report, "Node Inflow Summary").into_iter()
            .filter_map(|row| Some((row.first()?.to_ascii_uppercase(), (number(&row, 2) + half) * to_m3s)));
        Self { at: at.collect(), peak: peak.collect(), periods: r.periods() }
    }

    pub fn is_empty(&self) -> bool {
        self.at.is_empty()
    }

    /// Sum of the greatest inflows upstream of every pipe, whenever they occur.
    fn limits(&self, net: &Net, lay: &Layout) -> Vec<f64> {
        let mut sum: Vec<f64> = net.graph.nodes.iter().map(|id| self.peak.get(&id.to_ascii_uppercase()).copied().unwrap_or(0.0)).collect();
        let mut out = vec![0.0; net.pipes.len()];
        for &n in lay.order.iter().filter(|n| lay.main[**n] != NONE) {
            if let Some(p) = net.pipe(lay.main[n]) {
                out[p] = sum[n];
            }
            sum[net.other_end(lay.main[n], n)] += sum[n];
        }
        out
    }

    /// Peak flow of every pipe when all inflows run to the outlets without delay: a safe first
    /// estimate for the simulation to correct.
    pub fn collect(&self, net: &Net, lay: &Layout) -> Vec<f64> {
        let mut q = vec![0.0; net.pipes.len()];
        let mut waiting: HashMap<usize, Vec<f64>> = HashMap::new();
        for &n in &lay.order {
            let mut sum = waiting.remove(&n).unwrap_or_default();
            if let Some(own) = self.at.get(&net.id(n).to_ascii_uppercase()) {
                sum.resize(self.periods, 0.0);
                sum.iter_mut().zip(own).for_each(|(a, b)| *a += b);
            }
            let l = lay.main[n];
            if l == NONE || sum.is_empty() {
                continue;
            }
            if let Some(p) = net.pipe(l) {
                q[p] = sum.iter().copied().fold(0.0, f64::max);
            }
            match waiting.entry(net.other_end(l, n)) {
                std::collections::hash_map::Entry::Vacant(e) => {
                    e.insert(sum);
                }
                std::collections::hash_map::Entry::Occupied(mut e) => e.get_mut().iter_mut().zip(&sum).for_each(|(a, b)| *a += b),
            }
        }
        q
    }
}

/// What the project lacks to produce any flow; `None` if there is a source.
pub(super) fn missing_flow(m: &SwmmModel) -> Option<String> {
    let has = |names: &[&str]| {
        m.extra_sections.iter().any(|(s, lines)| {
            names.iter().any(|n| s.eq_ignore_ascii_case(n)) && lines.iter().any(|l| !l.trim().is_empty() && !l.trim_start().starts_with(';'))
        })
    };
    if has(&["DWF", "RDII", "GROUNDWATER"]) {
        return None;
    }
    let direct = m.junctions.iter().map(|n| &n.inflow)
        .chain(m.storages.iter().map(|n| &n.inflow))
        .chain(m.dividers.iter().map(|n| &n.inflow))
        .any(|q| !q.is_empty());
    if direct {
        return None;
    }
    let node = |id: &str| m.nodes().any(|n| n.id.eq_ignore_ascii_case(id));
    let areas = || m.subcatchments.iter().filter(|s| s.area > 0.0);
    if m.subcatchments.is_empty() {
        return Some("Enter dry weather flow or inflows at the manholes, or draw subcatchments with a rain gage and a design storm".into());
    }
    if m.rain_gages.is_empty() {
        return Some("The subcatchments have no rain gage; add one with the design storm".into());
    }
    let falls = |g: &crate::swmm::model::RainGage| match &g.source {
        RainSource::File { .. } => true,
        RainSource::TimeSeries(id) => m.time_series.iter().any(|t| {
            t.id.eq_ignore_ascii_case(id) && (t.file.is_some() || t.entries.iter().any(|e| e.value > 0.0))
        }),
    };
    if !m.rain_gages.iter().any(falls) {
        return Some("The rain gage has no rainfall; assign a time series with the design storm".into());
    }
    if !areas().any(|s| node(&s.outlet) || m.subcatchments.iter().any(|o| o.id.eq_ignore_ascii_case(&s.outlet))) {
        return Some("No subcatchment drains to the network; choose their outlet manholes".into());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_tables_end_where_the_next_one_begins() {
        let report = "\n  *****\n  Node Flooding Summary\n  *****\n  \n  No nodes were flooded.\n  \n  *****\n  Outfall Loading Summary\n  *****\n  \n\
            \x20 -----\n  Outfall Node  Pcnt\n  -----\n  OUT  99.0  1.5\n  B  >50.00\n\n  *****\n";
        assert!(table(report, "Node Flooding Summary").is_empty());
        let rows = table(report, "Outfall Loading Summary");
        assert_eq!(rows, [vec!["OUT", "99.0", "1.5"], vec!["B", ">50.00"]]);
        assert_eq!((number(&rows[0], 2), number(&rows[1], 1), number(&rows[1], 7)), (1.5, 50.0, 0.0));
        assert!(table(report, "Link Flow Summary").is_empty());
    }
}
