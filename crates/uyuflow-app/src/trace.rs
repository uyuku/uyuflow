//! Highlights what lies upstream, downstream or connected.

use openbridge_egui::Severity;
use uyuflow_core::analysis::trace::{Basis, Trace, Tracer};

use crate::command::Command;
use crate::document::Model;
use crate::state::{Highlight, State};

/// Directions of the period on display, or of the drawing when there are no results for this network.
pub fn tracer(s: &State) -> Result<Tracer, String> {
    let period = s.doc.period;
    let current = !s.doc.results_outdated();
    match s.doc.model() {
        Model::Epanet(m) => Tracer::epanet(m, s.doc.epanet_results().filter(|_| current).map(|r| (&**r, period))),
        Model::Swmm(m) => Tracer::swmm(m, s.doc.swmm_results().filter(|_| current).map(|r| (&**r, period))),
    }
}

pub fn run(s: &mut State, direction: Command) {
    match find(s, direction) {
        Ok(h) => s.highlight = Some(h),
        Err(e) => s.toast(Severity::Caution, e),
    }
}

fn find(s: &State, direction: Command) -> Result<Highlight, String> {
    let e = s.doc.single_selection().ok_or("Select one node or link")?;
    let t = tracer(s)?;
    let from = |node: &str| match direction {
        Command::TraceUpstream => t.upstream(node),
        Command::TraceDownstream => t.downstream(node),
        _ => t.connected(node),
    };
    let found: Trace = if e.kind.is_node() {
        from(&e.id)?
    } else {
        let link = t.graph.link(&e.id).ok_or("Select one node or link")?;
        let (up, down) = t.direction(link).ok_or_else(|| format!("{} carries no water at this time", e.title()))?;
        let start = if direction == Command::TraceUpstream { up } else { down };
        let mut found = from(&t.graph.nodes[start])?;
        if !found.links.contains(&e.id) {
            found.links.push(e.id.clone());
        }
        found
    };
    let what = match direction {
        Command::TraceUpstream => "Upstream of",
        Command::TraceDownstream => "Downstream of",
        _ => "Connected to",
    };
    let basis = match (direction, t.basis) {
        (Command::TraceConnected, _) => "through open links".to_owned(),
        (_, Basis::Results { .. }) => match s.doc.results() {
            Some(r) => format!("by the flows at {}", r.time_label(s.doc.period)),
            None => String::new(),
        },
        (_, Basis::Drawn) => "in the direction the links were drawn; run the simulation for real flows".into(),
    };
    let count = |n: usize, one: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") };
    let title = format!("{what} {}: {}, {}, {basis}", e.id, count(found.nodes.len(), "node"), count(found.links.len(), "link"));
    Ok(Highlight {
        title,
        severity: Severity::Info,
        nodes: found.nodes.into_iter().collect(),
        links: found.links.into_iter().collect(),
    })
}
