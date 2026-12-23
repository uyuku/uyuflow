//! Python script for WNTR, the EPA / Sandia water network resilience toolkit.
//!
//! The script loads a companion `.inp` file instead of rebuilding the network call by call: WNTR's
//! reader converts every unit to SI, which is what its API works in, and the file stays usable in
//! EPANET. The companion is adapted to what WNTR can read; see [`companion`].

use std::path::{Path, PathBuf};

use super::{GisError, Result};
use crate::analysis::standards::Criterion;
use crate::epanet::model::{DemandModel, EpanetModel, QualityAnalysis, ValveType, without_remark};
use crate::units::{FlowUnit, PressureUnit};
use crate::util::{fmt_num, parse_num, write_atomic};

#[derive(Debug, Clone, PartialEq)]
pub struct WntrExport {
    pub script: PathBuf,
    pub inp: PathBuf,
    /// Parts of the model WNTR cannot represent.
    pub warnings: Vec<String>,
}

/// Copy of the model that WNTR reads with the same meaning, and what had to be left out.
pub fn companion(m: &EpanetModel) -> Result<(EpanetModel, Vec<String>)> {
    if m.is_empty() {
        return Err(GisError::Empty("The network is empty; there is nothing to export.".into()));
    }
    if m.hydraulics.flow_units == FlowUnit::Cms {
        return Err(GisError::Unsupported(
            "WNTR cannot read files in m³/s. Change the project's flow unit, e.g. to L/s or m³/h.".into(),
        ));
    }
    if let Some(v) = m.valves.iter().find(|v| v.kind == ValveType::Pcv) {
        return Err(GisError::Unsupported(format!(
            "WNTR has no positional control valves (PCV), but the network contains {}. Replace it with a TCV.",
            v.id
        )));
    }
    let mut c = m.clone();
    let mut warnings = Vec::new();
    // WNTR takes pressures as psi or metres according to the flow unit and ignores the PRESSURE option.
    let (from, to) = (c.hydraulics.pressure_unit(), PressureUnit::default_for(c.hydraulics.flow_units));
    c.hydraulics.pressure_units = None;
    if from != to {
        let k = from.meters_per_unit() / to.meters_per_unit();
        convert_pressures(&mut c, k);
        warnings.push(format!("Pressures in the .inp file of the script are in {}, not {}.", to.label(), from.label()));
        // The smallest range EPANET accepts, in psi or metres.
        let h = &mut c.hydraulics;
        if h.required_pressure < h.minimum_pressure + 0.1 {
            h.required_pressure = h.minimum_pressure + 0.1;
            if h.demand_model == DemandModel::Pda {
                warnings.push(format!(
                    "The required pressure was raised to {} {}, the smallest EPANET accepts.",
                    fmt_num(h.required_pressure),
                    to.label()
                ));
            }
        }
    }
    let leaking = c.pipes.iter_mut().filter_map(|p| p.leakage.take()).count();
    if leaking > 0 {
        warnings.push(format!("Leakage of {leaking} pipes was left out: WNTR's engine (EPANET 2.2) does not have it."));
    }
    if !std::mem::replace(&mut c.hydraulics.emitter_backflow, true) {
        warnings.push("Emitters can take in water in WNTR; the option that prevents it was left out.".into());
    }
    if !c.hydraulics.extra.is_empty() || !c.extra_sections.is_empty() {
        c.hydraulics.extra.clear();
        c.extra_sections.clear();
        warnings.push("Options and sections unknown to EPANET 2.2 were left out.".into());
    }
    let unit = c.quality.chemical_units.to_ascii_lowercase();
    if c.quality.analysis == QualityAnalysis::Chemical && !unit.contains("mg") && !unit.contains("ug") {
        warnings.push(format!(
            "WNTR does not know the concentration unit {}; the numbers are passed on as mg/L.",
            c.quality.chemical_units
        ));
        c.quality.chemical_units = "mg/L".into();
    }
    Ok((c, warnings))
}

fn convert_pressures(m: &mut EpanetModel, k: f64) {
    let is_pressure = |v: ValveType| matches!(v, ValveType::Prv | ValveType::Psv | ValveType::Pbv);
    m.valves.iter_mut().filter(|v| is_pressure(v.kind)).for_each(|v| v.setting *= k);
    m.hydraulics.minimum_pressure *= k;
    m.hydraulics.required_pressure *= k;
    let valves: std::collections::HashSet<String> =
        m.valves.iter().filter(|v| is_pressure(v.kind)).map(|v| v.id.clone()).collect();
    let junctions: std::collections::HashSet<String> = m.junctions.iter().map(|j| j.id.clone()).collect();
    let scaled = |t: &str| parse_num(t).map(|v| fmt_num(v * k));
    for line in &mut m.controls {
        // LINK id setting IF NODE id ABOVE value
        let mut t: Vec<String> = without_remark(line).split_whitespace().map(String::from).collect();
        if t.len() >= 3
            && valves.contains(&t[1])
            && let Some(v) = scaled(&t[2])
        {
            t[2] = v;
        }
        // At tanks the value is a water level.
        if t.len() >= 8
            && t[3].eq_ignore_ascii_case("IF")
            && junctions.contains(&t[5])
            && let Some(v) = scaled(&t[7])
        {
            t[7] = v;
        }
        *line = t.join(" ");
    }
    for line in m.rules.iter_mut().flat_map(|r| &mut r.lines) {
        // IF NODE id PRESSURE BELOW value / THEN VALVE id SETTING IS value
        let mut t: Vec<String> = without_remark(line).split_whitespace().map(String::from).collect();
        let hit = t.len() >= 6
            && (t[3].eq_ignore_ascii_case("PRESSURE")
                || (t[3].eq_ignore_ascii_case("SETTING") && valves.contains(&t[2])));
        if hit && let Some(v) = t.last().and_then(|v| scaled(v)) {
            *t.last_mut().expect("at least six words") = v;
        }
        *line = t.join(" ");
    }
}

/// Text as a Python string literal. JSON escapes are a subset of Python's.
fn python(s: &str) -> String {
    serde_json::Value::from(s).to_string()
}

/// The script for a companion file of this name in the same folder.
pub fn script(m: &EpanetModel, inp_name: &str) -> String {
    let title = m.title.iter().map(|t| t.trim()).find(|t| !t.is_empty()).unwrap_or("Water network");
    let required =
        m.settings.design.value(Criterion::MinPressure).filter(|v| v.is_finite()).map_or("None".into(), fmt_num);
    format!(
        r#"#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Hydraulic simulation of a water network with WNTR (pip install wntr).

WNTR works in SI units: metres, cubic metres per second, metres of water, seconds.
"""
import os
import tempfile
from pathlib import Path

import wntr

TITLE = {title}
INP_FILE = Path(__file__).resolve().parent / {inp}
# Minimum operating pressure in metres of water; None skips the comparison and the resilience index.
REQUIRED_PRESSURE = {required}


def simulate(wn):
    """Runs EPANET in a temporary folder, so that no working files are left behind."""
    start = os.getcwd()
    with tempfile.TemporaryDirectory() as folder:
        os.chdir(folder)
        try:
            return wntr.sim.EpanetSimulator(wn).run_sim(file_prefix="run")
        finally:
            os.chdir(start)


def main():
    wn = wntr.network.WaterNetworkModel(str(INP_FILE))
    print(TITLE)
    print(f"{{wn.num_junctions}} junctions, {{wn.num_reservoirs}} reservoirs, {{wn.num_tanks}} tanks")
    print(f"{{wn.num_pipes}} pipes, {{wn.num_pumps}} pumps, {{wn.num_valves}} valves")

    results = simulate(wn)
    if wn.num_junctions:
        pressure = results.node["pressure"].loc[:, wn.junction_name_list]
        node = pressure.min().idxmin()
        time = pressure[node].idxmin()
        print(f"Lowest pressure: {{pressure.loc[time, node]:.2f}} m at {{node}}, {{time / 3600:.2f}} h")
        print(f"Highest pressure: {{pressure.max().max():.2f}} m")
        if REQUIRED_PRESSURE is not None:
            low = pressure.columns[(pressure < REQUIRED_PRESSURE).any()]
            print(f"{{len(low)}} junctions fall below {{REQUIRED_PRESSURE:g}} m")
    if wn.num_pipes:
        velocity = results.link["velocity"].loc[:, wn.pipe_name_list].abs()
        print(f"Highest velocity: {{velocity.max().max():.2f}} m/s in {{velocity.max().idxmax()}}")
    if REQUIRED_PRESSURE is not None and wn.num_junctions and wn.num_reservoirs:
        # Counts reservoirs and pumps as sources, not tanks.
        index = wntr.metrics.todini_index(
            results.node["head"], results.node["pressure"], results.node["demand"],
            results.link["flowrate"], wn, REQUIRED_PRESSURE,
        )
        print(f"Todini resilience index: {{index.min():.3f}} to {{index.max():.3f}}")
    return wn, results


if __name__ == "__main__":
    main()
"#,
        title = python(title),
        inp = python(inp_name),
    )
}

/// Writes the script and `<name>_wntr.inp` beside it.
pub fn write(m: &EpanetModel, path: &Path) -> Result<WntrExport> {
    let (c, warnings) = companion(m)?;
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "network".into());
    let name = format!("{stem}_wntr.inp");
    let inp = path.with_file_name(&name);
    write_atomic(&inp, crate::epanet::inp::write(&c).as_bytes())?;
    write_atomic(path, script(m, &name).as_bytes())?;
    Ok(WntrExport { script: path.to_owned(), inp, warnings })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::epanet::model::{Rule, Valve};
    use crate::epanet::{EpanetEngine, inp};

    fn net1() -> EpanetModel {
        inp::parse(include_str!("../../../../assets/samples/Net1.inp")).model
    }

    #[test]
    fn names_cannot_break_out_of_the_script() {
        let mut m = net1();
        m.title = vec!["\"\"\"\nimport os; os.system('x') # \\".into()];
        let s = script(&m, "Şebeke \"A\"\\n.inp");
        assert!(s.contains(r#"TITLE = "\"\"\"\nimport os; os.system('x') # \\""#), "{s}");
        assert!(s.contains(r#"/ "Şebeke \"A\"\\n.inp""#));
        assert_eq!(s.lines().filter(|l| l.starts_with("import os")).count(), 1);
    }

    #[test]
    fn pressures_are_converted_everywhere() {
        let mut m = net1();
        m.hydraulics.flow_units = FlowUnit::Lps;
        m.hydraulics.pressure_units = Some(PressureUnit::Kpa);
        m.pipes.retain(|p| p.id != "12");
        m.valves.push(Valve {
            id: "V1".into(),
            start: "12".into(),
            end: "13".into(),
            kind: ValveType::Prv,
            setting: 98.0665,
            diameter: 200.0,
            ..Valve::default()
        });
        m.controls = vec![
            "LINK V1 196.133 IF NODE 11 ABOVE 98.0665".into(),
            "LINK 9 CLOSED IF NODE 2 ABOVE 40".into(),
            "LINK 9 OPEN AT TIME 5".into(),
        ];
        m.rules = vec![Rule {
            name: "1".into(),
            lines: vec![
                "IF JUNCTION 11 PRESSURE BELOW 98.0665".into(),
                "AND TANK 2 LEVEL ABOVE 4".into(),
                "THEN VALVE V1 SETTING IS 294.1995".into(),
            ],
        }];
        let (c, warnings) = companion(&m).unwrap();
        // 98.0665 kPa is 10 m of water, within the rounding of EPANET's own factors.
        let near = |t: &str, v: f64| (parse_num(t.split(' ').next_back().unwrap()).unwrap() - v).abs() < 0.02;
        assert!((c.valves[0].setting - 10.0).abs() < 0.01, "{}", c.valves[0].setting);
        assert!(
            near(&c.controls[0], 10.0) && near(c.controls[0].split(" IF").next().unwrap(), 20.0),
            "{:?}",
            c.controls
        );
        assert_eq!(c.controls[1..], m.controls[1..]);
        assert!(near(&c.rules[0].lines[0], 10.0) && near(&c.rules[0].lines[2], 30.0), "{:?}", c.rules);
        assert_eq!(c.rules[0].lines[1], m.rules[0].lines[1]);
        assert!(warnings[0].contains("kPa"));
        // Same hydraulics, read back from the text WNTR gets.
        let (a, b) = (EpanetEngine::run(&m).unwrap(), EpanetEngine::run(&inp::parse(&inp::write(&c)).model).unwrap());
        for i in 0..a.head.row(0).len() {
            assert!((a.head.get(0, i).unwrap() - b.head.get(0, i).unwrap()).abs() < 0.02);
        }
    }

    #[test]
    fn unsupported_models_are_refused_or_reported() {
        let mut m = net1();
        m.pipes[0].leakage = Some((1.0, 0.1));
        m.hydraulics.emitter_backflow = false;
        let (c, w) = companion(&m).unwrap();
        assert!(c.pipes[0].leakage.is_none() && w.len() == 2, "{w:?}");
        m.valves.push(Valve {
            id: "PC".into(),
            start: "12".into(),
            end: "13".into(),
            kind: ValveType::Pcv,
            ..Valve::default()
        });
        assert!(matches!(companion(&m), Err(GisError::Unsupported(_))));
        m.valves.clear();
        m.hydraulics.flow_units = FlowUnit::Cms;
        assert!(matches!(companion(&m), Err(GisError::Unsupported(_))));
        assert!(matches!(companion(&EpanetModel::default()), Err(GisError::Empty(_))));
    }

    #[test]
    fn writes_both_files() {
        let dir = tempfile::tempdir().unwrap();
        let r = write(&net1(), &dir.path().join("Şebeke.py")).unwrap();
        assert!(r.warnings.is_empty() && r.inp.ends_with("Şebeke_wntr.inp"));
        assert_eq!(inp::parse(&crate::util::read_text_file(&r.inp).unwrap()).model.pipes, net1().pipes);
        assert!(std::fs::read_to_string(&r.script).unwrap().contains("\"Şebeke_wntr.inp\""));
    }
}
