//! Zip file with everything a language model needs to review a network: input file, checks,
//! results with units, limits with their sources, quantities and a prompt.
//!
//! The same input gives the same bytes. Folder names and access keys are removed. A value that
//! was not computed is named as such, never replaced by zero.

mod facts;
mod privacy;
mod sewer;
#[cfg(test)]
mod tests;
mod water;

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::{Cursor, Write as _};

use serde_json::{Value, json};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipWriter};

use crate::analysis::standards::{DesignSettings, Source};
use crate::cancel::Job;
use crate::epanet::results::SimulationError;
use crate::epanet::{EpanetModel, EpanetResults};
use crate::export::boq::BillOfQuantities;
use crate::geo::crs::Crs;
use crate::geo::elevation::{ElevationProjectMetadata, ElevationProvenance, origin_counts};
use crate::swmm::{SwmmModel, SwmmResults};
use crate::util::fmt_trim;

pub use crate::swmm::lift_station::Severity;
use facts::{Check, Statistic, Table, counted};
use privacy::{Removed, scrub, scrub_input_file, scrub_model};

pub const INSTRUCTIONS: &str = "00_AI_INSTRUCTIONS.md";
pub const DIAGNOSTICS: &str = "01_NETWORK_DIAGNOSTICS.md";
pub const REPORT: &str = "02_SIMULATION_REPORT.md";
pub const ELEMENTS: &str = "03_ELEMENTS_AND_RESULTS.csv";
pub const STANDARDS: &str = "04_STANDARDS_AND_BOQ.md";
pub const SUMMARY: &str = "05_COMPLIANCE_SUMMARY.json";
pub const DESIGN_LOG: &str = "06_DESIGN_LOG.md";

/// Rows of the table per period; longer runs are thinned.
const MAX_PERIODS: usize = 200;
/// Characters of the engine's report kept at its start and end.
const REPORT_HEAD: usize = 60_000;
const REPORT_TAIL: usize = 20_000;

#[derive(Debug, Clone, PartialEq)]
pub struct AiPackageOptions {
    /// Names the input file.
    pub project: String,
    /// What the engineer wants to know; empty = general review.
    pub question: String,
    /// Printed as given, the only time in the package that is not part of the project.
    pub timestamp: String,
    /// Period with its own columns in the element table, besides the extremes.
    pub period: Option<usize>,
    pub diagnostics: bool,
    pub report: bool,
    pub elements: bool,
}

impl Default for AiPackageOptions {
    fn default() -> Self {
        Self {
            project: String::new(),
            question: String::new(),
            timestamp: String::new(),
            period: None,
            diagnostics: true,
            report: true,
            elements: true,
        }
    }
}

/// State of the simulation. Results must come from the model they are packed with.
#[derive(Debug)]
pub enum Simulation<'a, R> {
    NotRun,
    Failed(&'a SimulationError),
    Done(&'a R),
}

impl<R> Clone for Simulation<'_, R> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<R> Copy for Simulation<'_, R> {}

/// Finding of the network review.
#[derive(Debug, Clone, PartialEq)]
pub struct ReviewFinding {
    pub severity: Severity,
    pub elements: Vec<String>,
    pub text: String,
}

/// One line of the design log, in words. `old` and `new` carry their unit; empty = no such value.
#[derive(Debug, Clone, PartialEq)]
pub struct DesignChange {
    pub element: String,
    pub what: String,
    pub old: String,
    pub new: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AiPackage {
    pub zip: Vec<u8>,
    /// Text of the instructions, for pasting into a chat.
    pub prompt: String,
    /// Names and sizes in bytes, in the order of the zip file.
    pub files: Vec<(String, usize)>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum AiPackageError {
    #[error("There is nothing to pack: the network has no elements.")]
    Empty,
    #[error("Cancelled.")]
    Cancelled,
    #[error("The network contains a value that is not a number ({0}). Correct it, then export again.")]
    Model(String),
    #[error("The zip file could not be written: {0}")]
    Zip(String),
}

/// `findings` are those of the network review and `changes` the log of the last design run;
/// `None` = not available, which the package then says.
pub fn package_epanet(
    m: &EpanetModel,
    simulation: Simulation<EpanetResults>,
    findings: Option<&[ReviewFinding]>,
    changes: Option<&[DesignChange]>,
    o: &AiPackageOptions,
    job: &Job,
) -> Result<AiPackage, AiPackageError> {
    if m.is_empty() {
        return Err(AiPackageError::Empty);
    }
    let mut removed = Removed::default();
    let m = scrub_model(m, &mut removed).map_err(|e| AiPackageError::Model(e.to_string()))?;
    let (period, note) = valid_period(o.period, simulation.results().map(EpanetResults::periods));
    pack(water::dossier(&m, simulation, period), note, findings, changes, o, removed, job)
}

/// See [`package_epanet`].
pub fn package_swmm(
    m: &SwmmModel,
    simulation: Simulation<SwmmResults>,
    findings: Option<&[ReviewFinding]>,
    changes: Option<&[DesignChange]>,
    o: &AiPackageOptions,
    job: &Job,
) -> Result<AiPackage, AiPackageError> {
    if m.is_empty() {
        return Err(AiPackageError::Empty);
    }
    let mut removed = Removed::default();
    let mut m = scrub_model(m, &mut removed).map_err(|e| AiPackageError::Model(e.to_string()))?;
    // A folder of this computer, useless elsewhere.
    m.options.extra.retain(|(k, _)| !k.eq_ignore_ascii_case("TEMPDIR"));
    let (period, note) = valid_period(o.period, simulation.results().map(SwmmResults::periods));
    pack(sewer::dossier(&m, simulation, period), note, findings, changes, o, removed, job)
}

fn valid_period(wanted: Option<usize>, periods: Option<usize>) -> (Option<usize>, Option<String>) {
    match (wanted, periods) {
        (Some(p), Some(n)) if p >= n => (
            None,
            Some(format!("Period {} does not exist; the run has {n}. The element table shows extremes only.", p + 1)),
        ),
        _ => (wanted, None),
    }
}

struct Outcome {
    /// One sentence.
    text: String,
    done: bool,
    warnings: Vec<String>,
    report: String,
}

impl<'a, R> Simulation<'a, R> {
    fn results(self) -> Option<&'a R> {
        if let Self::Done(r) = self { Some(r) } else { None }
    }

    fn outcome(self, done: Option<(usize, &[String], &str)>) -> Outcome {
        match (self, done) {
            (Self::Failed(e), _) => Outcome {
                text: format!("FAILED with code {}: {}", e.code, e.message.trim()),
                done: false,
                warnings: Vec::new(),
                report: e.report.clone(),
            },
            (_, Some((periods, warnings, report))) => Outcome {
                text: format!(
                    "completed, {}, {}",
                    counted(periods, "reporting period"),
                    counted(warnings.len(), "warning")
                ),
                done: true,
                warnings: warnings.to_vec(),
                report: report.to_owned(),
            },
            _ => Outcome { text: "not run".into(), done: false, warnings: Vec::new(), report: String::new() },
        }
    }
}

/// Everything the files are written from.
struct Dossier {
    water: bool,
    engine: &'static str,
    inp: String,
    snapshot: Vec<(&'static str, String)>,
    outcome: Outcome,
    /// Elements of the model the results do not contain.
    unknown: usize,
    /// Files the model refers to.
    external: Vec<String>,
    /// Label of every reporting period.
    times: Vec<String>,
    statistics: Vec<Statistic>,
    timeline: Option<Table>,
    details: String,
    checks: Vec<Check>,
    elements: Table,
    boq: BillOfQuantities,
    design: DesignSettings,
    more_limits: String,
    stations: String,
    questions: Vec<String>,
    json: serde_json::Map<String, Value>,
    elevation: Vec<String>,
    derived: ElevationProjectMetadata,
}

fn position_text(crs: Option<&Crs>) -> String {
    crs.map_or_else(|| "no coordinate system is set in the project.".into(), |c| format!("{}.", c.display_name()))
}

fn elevation_lines(
    e: &ElevationProjectMetadata,
    ids: &[&str],
    origins: &BTreeMap<String, ElevationProvenance>,
) -> Vec<String> {
    let mut out = vec![e.derived_data_header()];
    if e.source_id.is_some() {
        let resolution = if e.source_resolution_meters > 0.0 {
            format!("{} m", fmt_trim(e.source_resolution_meters, 2))
        } else {
            "not known".into()
        };
        out.push(format!(
            "Source of the last fetch: {}. {}. Resolution {resolution}. Vertical reference: {}.",
            e.source_name,
            e.model_type_description(),
            e.vertical_reference.as_deref().unwrap_or("not known")
        ));
    } else {
        out.push("No terrain source is recorded.".into());
    }
    if e.spacing_below_source_resolution {
        out.push("The nodes are closer together than the resolution of the terrain source; slopes between them are \
            uncertain.".into());
    }
    if !e.failed_fetches.is_empty() {
        out.push(format!("{} nodes got no elevation from the source.", e.failed_fetches.len()));
    }
    let counts: Vec<String> = origin_counts(ids.iter().copied(), origins)
        .iter()
        .map(|(o, n)| format!("{} {n}", o.display_name().to_lowercase()))
        .collect();
    out.push(format!("Origin of the node elevations, number of nodes: {}.", counts.join(", ")));
    out
}

/// File name from a project name: letters, digits and a few signs.
fn safe_name(project: &str) -> String {
    let name: String = project
        .trim()
        .chars()
        .map(|c| if c.is_alphanumeric() || matches!(c, '-' | '_') { c } else { '_' })
        .take(60)
        .collect();
    if name.chars().any(char::is_alphanumeric) { name } else { "network".into() }
}

fn bullets(items: &[String]) -> String {
    items.iter().fold(String::new(), |out, i| out + "- " + i + "\n")
}

fn instructions(
    d: &Dossier,
    inp: &str,
    o: &AiPackageOptions,
    findings: Option<&[ReviewFinding]>,
    names: &[&str],
) -> String {
    let (role, goals) = if d.water {
        (
            "You review a pressurised water supply network for EPANET 2.3.",
            "1. valid hydraulics without negative pressures, 2. compliance with the design limits in every period, 3. \
            pressure zones, tank turnover and water age, 4. cost",
        )
    } else {
        (
            "You review a drainage network for SWMM 5.2.",
            "1. valid hydraulics, 2. compliance with the design limits, 3. buildability: depth, cover, rising \
            reaches, 4. cost",
        )
    };
    let mut out = format!("# Role\n\n{role} Priorities: {goals}.\n\n# Request of the engineer\n\n");
    let question = o.question.trim();
    let _ = writeln!(
        out,
        "{}\n\n# Network\n",
        if question.is_empty() {
            "Review the network, explain every violation listed in the files and propose corrections."
        } else {
            question
        }
    );
    let project = if o.project.trim().is_empty() { "not stated" } else { o.project.trim() };
    let exported = if o.timestamp.trim().is_empty() { "not stated" } else { o.timestamp.trim() };
    let _ = writeln!(out, "- Project: {project}\n- Exported: {exported}");
    for (name, value) in &d.snapshot {
        let _ = writeln!(out, "- {name}: {value}");
    }
    let _ = writeln!(out, "- Simulation: {}", d.outcome.text);
    if d.unknown > 0 {
        let _ = writeln!(
            out,
            "- The results do not match the network: {} elements have none. Results may be outdated.",
            d.unknown
        );
    }
    let _ = writeln!(out, "- Design standard: {}", d.design.standard.display_name());
    d.elevation.iter().for_each(|l| out += &format!("- {l}\n"));
    let (mut bad, mut open) = (Vec::new(), 0);
    for c in &d.checks {
        match &c.violations {
            Ok(v) if !v.is_empty() => bad.push(format!("{}: {}", c.title, v.len())),
            Ok(_) => {}
            Err(_) => open += 1,
        }
    }
    let bad = if bad.is_empty() { "none among the evaluated checks".into() } else { bad.join("; ") };
    let _ = writeln!(out, "- Violations: {bad}. Checks not evaluated: {open} of {}.", d.checks.len());
    match findings {
        Some(f) => {
            let count = |s| f.iter().filter(|f| f.severity == s).count();
            let _ = writeln!(
                out,
                "- Network review: {}, {}",
                counted(count(Severity::Error), "error"),
                counted(count(Severity::Warning), "warning")
            );
        }
        None => out += "- Network review: not part of this package, so connectivity has not been checked\n",
    }

    out += "\n# Files\n\n";
    let purpose = |name: &str| match name {
        INSTRUCTIONS => "this text",
        DIAGNOSTICS => "checks against the design limits and findings of the network review",
        REPORT => "statistics with element and time, values per period, warnings and report of the engine",
        ELEMENTS => "every element with its input and results; units are in the header",
        STANDARDS => "design limits with their source, materials, bill of quantities",
        SUMMARY => "all checks and statistics in machine-readable form with complete lists of elements",
        DESIGN_LOG => "changes of the last design run, origin of the elevations, lift stations, open questions",
        _ => "complete input file in the present state of the project",
    };
    names.iter().for_each(|n| out += &format!("- `{n}`: {}\n", purpose(n)));
    if !d.external.is_empty() {
        out += "\nThe model refers to these files, which are not in the package:\n\n";
        out += &bullets(&d.external);
    }
    let _ = writeln!(
        out,
        "\nEmpty cells of the element table do not apply to that kind of element. \"{}\" means that no result exists: \
        do not read it as zero or as compliance.",
        facts::ABSENT
    );

    let _ = writeln!(out, "\n# Rules for changes to `{inp}`\n");
    let mut rules = vec![
        "Return the complete, valid input file, not a part of it.".to_owned(),
        "Keep coordinates, vertices and polygons, and all comment lines that start with `;;@UYU_`; they hold project \
        data in encoded form.".into(),
        "Do not invent input. Ask for missing demands, loads, curves, roughness, ground levels, prices and limits \
        instead of assuming them.".into(),
        "Use only limits from the files and give their source as written there. Do not add clause numbers of your \
        own.".into(),
        "Keep names unique, no link from a node to itself, no reference to a missing element.".into(),
    ];
    if d.water {
        rules.push("Do not connect a PRV, PSV or FCV directly to a tank or reservoir, and do not join PRVs in series \
            or at a common downstream node; EPANET rejects this (errors 219 and 220).".into());
        rules.push("Settings of PRVs, PSVs and PBVs are pressures and those of FCVs flows, in the units above.".into());
    } else {
        rules.push("Keep the routing model and the meaning of the conduit offsets (`LINK_OFFSETS`).".into());
        rules.push("An outfall takes a single link.".into());
        rules.push("Greatest depth of a manhole = rim level - invert. Recompute it whenever an invert changes.".into());
        rules.push("Do not bury sewers deeper than the greatest manhole depth to force gravity flow. Report the reach \
            and propose a drop, another route or a lift station.".into());
        rules.push("Do not enlarge a sewer because of low velocity, or because it rises: many rising sewers point to \
            a wrong flow direction or terrain data.".into());
        rules.push("Report doubtful ground levels. Do not hide them by changing inverts.".into());
    }
    rules.push("Mark every value that was not simulated again after a change as \"not verified\". Quantities and \
        costs are outdated after a change.".into());
    rules.iter().enumerate().for_each(|(i, r)| out += &format!("{}. {r}\n", i + 1));

    out += "\n# Answer\n\n1. Findings: issue, number, elements, severity.\n2. Changes: element, parameter, old value, \
        new value with unit, reason.\n";
    out += "3. Comparison before and after, with what is not verified.\n4. The input file.\n5. Open questions to the \
        engineer.\n";
    out
}

fn diagnostics(d: &Dossier, findings: Option<&[ReviewFinding]>, time: &dyn Fn(usize) -> String) -> String {
    let mut out = format!(
        "# Diagnostics of the {} network\n\nSimulation: {}.\n\n## Checks against limits\n\n",
        d.engine, d.outcome.text
    );
    out += &facts::checks_markdown(&d.checks, time);
    out += "\n## Network review\n\n";
    match findings {
        None => {
            out += "The review is not part of this package. Connectivity, duplicate names and input errors have not \
                been checked.\n"
        }
        Some([]) => out += "The review was run and has no findings.\n",
        Some(f) => {
            let mut t = Table::new(&["Severity", "Finding", "Elements"]);
            for severity in [Severity::Error, Severity::Warning, Severity::Info] {
                t.rows.extend(
                    f.iter()
                        .filter(|f| f.severity == severity)
                        .map(|f| vec![severity.to_string(), f.text.clone(), facts::names(&f.elements)]),
                );
            }
            out += &t.markdown();
        }
    }
    out
}

/// Shortens a long report at line ends and says so.
fn shorten(report: &str) -> String {
    if report.len() <= REPORT_HEAD + REPORT_TAIL + 2000 {
        return report.trim_end().to_owned();
    }
    let cut = |at: usize| (0..=at).rev().find(|i| report.is_char_boundary(*i)).unwrap_or(0);
    let head = &report[..cut(REPORT_HEAD)];
    let head = &head[..head.rfind('\n').unwrap_or(head.len())];
    let tail = &report[cut(report.len() - REPORT_TAIL)..];
    let tail = &tail[tail.find('\n').map_or(0, |i| i + 1)..];
    let left_out = report[head.len()..report.len() - tail.len()].trim_start_matches(['\r', '\n']).lines().count();
    format!("{head}\n\n[... {left_out} lines left out ...]\n\n{}", tail.trim_end())
}

fn report(d: &Dossier, time: &dyn Fn(usize) -> String) -> String {
    let mut out = format!("# Simulation report, {}\n\nSimulation: {}.\n\n", d.engine, d.outcome.text);
    if d.unknown > 0 {
        let _ = writeln!(
            out,
            "{} elements of the network are not in the results. The results may belong to an earlier state.\n",
            d.unknown
        );
    }
    if d.outcome.done {
        out += "## Extremes over the whole run\n\n";
        out += &facts::statistics_markdown(&d.statistics, time);
        out.push('\n');
        if let Some(t) = &d.timeline {
            let step = t.rows.len().div_ceil(MAX_PERIODS).max(1);
            out += "## Values per reporting period\n\n";
            if step > 1 {
                let _ = writeln!(
                    out,
                    "Every {step}th of {} periods is shown. The extremes above cover all of them.\n",
                    t.rows.len()
                );
            }
            let thin = Table { head: t.head.clone(), rows: t.rows.iter().step_by(step).cloned().collect() };
            out += &(thin.markdown() + "\n");
        }
        out += &d.details;
    } else {
        out += "There are no results. Every hydraulic value in this package is therefore absent.\n\n";
    }
    if d.outcome.done {
        out += "## Warnings of the engine\n\n";
        out += &match d.outcome.warnings.len() {
            0 => "None.\n".to_owned(),
            n if n > 100 => {
                format!("{}- and {} more, see the report below\n", bullets(&d.outcome.warnings[..100]), n - 100)
            }
            _ => bullets(&d.outcome.warnings),
        };
    }
    if !d.outcome.report.trim().is_empty() {
        // A fence longer than any in the text.
        let _ = writeln!(out, "\n## Report of the engine\n\n~~~~~~text\n{}\n~~~~~~", shorten(&d.outcome.report));
    }
    out
}

fn design_log(d: &Dossier, changes: Option<&[DesignChange]>) -> String {
    let mut out = format!(
        "# Design log\n\n## Elevations and derived data\n\n{}\n## Changes of the last design run\n\n",
        bullets(&d.elevation)
    );
    match changes {
        None => out += "No log is available. That does not mean that nothing was changed.\n",
        Some([]) => out += "The last design run changed nothing.\n",
        Some(changes) => {
            let mut t = Table::new(&["Element", "Change", "Old", "New", "Reason"]);
            let value = |v: &str| if v.trim().is_empty() { "-".to_owned() } else { v.to_owned() };
            t.rows.extend(changes.iter().map(|c| {
                vec![c.element.clone(), c.what.clone(), value(&c.old), value(&c.new), c.reason.clone()]
            }));
            out += &t.markdown();
            out += "\nEdits made after the design run are not in this list; the input file holds the present state.\n";
        }
    }
    if !d.stations.is_empty() {
        out += &format!("\n## Lift stations\n\n{}", d.stations);
    }
    out += "\n## Open questions to the engineer\n\n";
    let mut questions = d.questions.clone();
    for (c, r) in
        d.design.table().into_iter().filter(|(c, r)| c.is_water_supply() == d.water && r.source == Source::Missing)
    {
        let unit = if c.unit().is_empty() { String::new() } else { format!(" [{}]", c.unit()) };
        debug_assert!(r.value.is_none());
        questions.push(format!("{}{unit}: no value is set.", c.display_name()));
    }
    out += &if questions.is_empty() { "None known.\n".to_owned() } else { bullets(&questions) };
    out
}

fn summary(mut d: Dossier, time: &dyn Fn(usize) -> String, o: &AiPackageOptions) -> Result<String, AiPackageError> {
    let mut map = std::mem::take(&mut d.json);
    facts::violations_json(&d.checks, &mut map);
    let e = &d.derived;
    for (k, v) in [
        ("schemaVersion", json!(2)),
        ("engine", json!(d.engine)),
        ("exported", json!((!o.timestamp.trim().is_empty()).then(|| o.timestamp.trim()))),
        ("standard", json!(d.design.standard.as_str())),
        ("simulation", json!(d.outcome.text)),
        ("simulated", json!(d.outcome.done)),
        ("elementsWithoutResults", json!(d.outcome.done.then_some(d.unknown))),
        ("reportingPeriods", json!(d.outcome.done.then_some(d.times.len()))),
        ("statistics", facts::statistics_json(&d.statistics, time)),
        ("checks", Value::Array(d.checks.iter().map(|c| c.json(time)).collect())),
        ("derivedDataStatus", json!(e.derived_data_status)),
        ("derivedDataTimestamp", json!(e.derived_data_timestamp)),
        ("elevationSource", json!(e.source_id.is_some().then_some(&e.source_name))),
        ("elevationResolutionMeters", json!((e.source_resolution_meters > 0.0).then_some(e.source_resolution_meters))),
        ("elevationVerticalReference", json!(e.vertical_reference)),
        ("elevationIsSurfaceModel", json!(e.is_surface_model)),
        (
            "note",
            json!(
                "null means not computed or not known. Lists of names are null when the check was not evaluated and \
                empty when nothing violates the limit."
            ),
        ),
    ] {
        map.insert(k.into(), v);
    }
    serde_json::to_string_pretty(&Value::Object(map)).map_err(|e| AiPackageError::Model(e.to_string()))
}

fn pack(
    d: Dossier,
    note: Option<String>,
    findings: Option<&[ReviewFinding]>,
    changes: Option<&[DesignChange]>,
    o: &AiPackageOptions,
    mut removed: Removed,
    job: &Job,
) -> Result<AiPackage, AiPackageError> {
    let check = |done: f64| {
        job.set_progress(done);
        if job.is_cancelled() { Err(AiPackageError::Cancelled) } else { Ok(()) }
    };
    check(0.4)?;
    let times = d.times.clone();
    let time = |p: usize| times.get(p).cloned().unwrap_or_default();
    let inp = safe_name(&scrub(&o.project, &mut Removed::default())) + ".inp";
    let mut notes: Vec<String> = note.into_iter().collect();
    if !d.outcome.done {
        notes.push("The package has no results: run the simulation first for a full review.".into());
    } else if d.unknown > 0 {
        notes.push(format!("{} elements have no results. Run the simulation again.", d.unknown));
    }
    if !d.external.is_empty() {
        notes.push(format!("Not included: {}.", d.external.join("; ")));
    }

    let mut names = vec![INSTRUCTIONS, inp.as_str()];
    names.extend(o.diagnostics.then_some(DIAGNOSTICS));
    names.extend(o.report.then_some(REPORT));
    names.extend(o.elements.then_some(ELEMENTS));
    names.extend([STANDARDS, SUMMARY, DESIGN_LOG]);

    let prompt = scrub(&instructions(&d, &inp, o, findings, &names), &mut removed);
    let mut files: Vec<(String, String)> =
        vec![(INSTRUCTIONS.into(), prompt.clone()), (inp.clone(), scrub_input_file(&d.inp, &mut removed))];
    if o.diagnostics {
        files.push((DIAGNOSTICS.into(), scrub(&diagnostics(&d, findings, &time), &mut removed)));
    }
    if o.report {
        files.push((REPORT.into(), scrub(&report(&d, &time), &mut removed)));
    }
    check(0.6)?;
    if o.elements {
        files.push((ELEMENTS.into(), scrub(&d.elements.csv(), &mut removed)));
    }
    let standards = format!(
        "# Standards and quantities\n\n{}\n{}{}",
        facts::standards_markdown(&d.design, d.water),
        d.more_limits,
        facts::quantities_markdown(&d.boq)
    );
    files.push((STANDARDS.into(), scrub(&standards, &mut removed)));
    let log = scrub(&design_log(&d, changes), &mut removed);
    files.push((SUMMARY.into(), scrub(&summary(d, &time, o)?, &mut removed)));
    files.push((DESIGN_LOG.into(), log));
    check(0.8)?;

    if removed.folders > 0 {
        notes.push("Folder names were removed, file names kept.".into());
    }
    if removed.secrets > 0 {
        notes.push("Text that looks like an access key or password was removed.".into());
    }
    let zip = archive(&files).map_err(|e| AiPackageError::Zip(e.to_string()))?;
    check(1.0)?;
    let files = files.into_iter().map(|(n, t)| (n, t.len())).collect();
    Ok(AiPackage { zip, prompt, files, notes })
}

/// Zip file with fixed times, so that equal contents give equal bytes.
fn archive(files: &[(String, String)]) -> zip::result::ZipResult<Vec<u8>> {
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .last_modified_time(DateTime::default())
        .unix_permissions(0o644);
    let mut z = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in files {
        z.start_file(name.as_str(), options)?;
        z.write_all(text.as_bytes())?;
    }
    Ok(z.finish()?.into_inner())
}
