//! Safe bridge to the bundled EPANET 2.3 C engine.
//!
//! Each run owns a private `EN_Project`, so simulations may run concurrently (the pipe
//! criticality sweep does). All engine files live in a unique temporary directory that is
//! removed when the run ends, whatever the outcome.

use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_int, c_long};
use std::path::Path;
use std::ptr;

use cepanet_sys as en;

use super::inp;
use super::model::{EpanetModel, ReportStatistic};
use super::results::{EpanetResults, PumpEnergySummary, SimulationError};
use crate::cancel::Job;
use crate::series::{Series, format_clock};
use crate::util::decode_text;

mod session;
pub use session::{HydraulicSession, LinkStates, PumpState, Solved};

/// Codes above this are errors; 1..=100 are warnings with valid results.
const LAST_WARNING: c_int = 100;

/// Owned toolkit project. Closing and freeing happen exactly once, in `Drop`.
struct Project {
    ph: en::EN_Project,
    open: bool,
}

impl Project {
    fn create() -> Result<Self, SimulationError> {
        let mut ph: en::EN_Project = ptr::null_mut();
        // SAFETY: `ph` is a valid out-pointer.
        let code = unsafe { en::EN_createproject(&mut ph) };
        if code != 0 || ph.is_null() {
            return Err(SimulationError::new(code, format!("EPANET could not start (code {code})")));
        }
        Ok(Self { ph, open: false })
    }

    fn open(&mut self, inp: &Path, rpt: &Path, out: &Path) -> Result<c_int, SimulationError> {
        let (inp, rpt, out) = (c_path(inp)?, c_path(rpt)?, c_path(out)?);
        // EN_open must be paired with EN_close even when it fails, or its files stay open.
        self.open = true;
        // SAFETY: valid project handle and NUL-terminated paths shorter than MAXFNAME.
        let code = unsafe { en::EN_open(self.ph, inp.as_ptr(), rpt.as_ptr(), out.as_ptr()) };
        if code > LAST_WARNING { Err(engine_error("EPANET could not read the network", code)) } else { Ok(code) }
    }

    /// Flushes and closes the report and binary output files.
    fn close(&mut self) {
        if std::mem::take(&mut self.open) {
            // SAFETY: valid project handle; closed at most once.
            unsafe { en::EN_close(self.ph) };
        }
    }

    fn count(&self, object: c_int) -> usize {
        let mut n: c_int = 0;
        // SAFETY: valid project handle and out-pointer.
        unsafe { en::EN_getcount(self.ph, object, &mut n) };
        usize::try_from(n).unwrap_or(0)
    }

    fn node(&self, index: usize, property: c_int) -> f64 {
        let mut v = 0.0;
        // SAFETY: valid project handle and out-pointer; bad indexes return an error code.
        unsafe { en::EN_getnodevalue(self.ph, index as c_int + 1, property, &mut v) };
        v
    }

    fn link(&self, index: usize, property: c_int) -> f64 {
        let mut v = 0.0;
        // SAFETY: as for `node`.
        unsafe { en::EN_getlinkvalue(self.ph, index as c_int + 1, property, &mut v) };
        v
    }

    fn time(&self, param: c_int) -> i64 {
        let mut v: c_long = 0;
        // SAFETY: valid project handle and out-pointer.
        unsafe { en::EN_gettimeparam(self.ph, param, &mut v) };
        i64::from(v)
    }

    fn ids(&self, n: usize, get: unsafe extern "C" fn(en::EN_Project, c_int, *mut c_char) -> c_int) -> Vec<String> {
        (0..n)
            .map(|i| {
                let mut buf = [0 as c_char; en::EN_MAXID + 1];
                // SAFETY: the toolkit writes at most EN_MAXID characters plus a NUL.
                unsafe { get(self.ph, i as c_int + 1, buf.as_mut_ptr()) };
                // SAFETY: `buf` is NUL-terminated (it was zeroed and never fully overwritten).
                decode_text(unsafe { CStr::from_ptr(buf.as_ptr()) }.to_bytes())
            })
            .collect()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        self.close();
        // SAFETY: created by EN_createproject and freed only here.
        unsafe { en::EN_deleteproject(self.ph) };
    }
}

fn c_path(path: &Path) -> Result<CString, SimulationError> {
    path.to_str()
        .and_then(|s| CString::new(s).ok())
        .filter(|s| s.as_bytes().len() < 259)
        .ok_or_else(|| SimulationError::new(302, format!("The path {} cannot be used by the solver", path.display())))
}

/// EPANET's text for an error or warning code.
pub fn error_text(code: c_int) -> String {
    let mut buf = [0 as c_char; en::EN_MAXMSG + 1];
    // SAFETY: at most EN_MAXMSG characters are written into a zeroed EN_MAXMSG + 1 buffer.
    unsafe {
        en::EN_geterror(code, buf.as_mut_ptr(), en::EN_MAXMSG as c_int);
        CStr::from_ptr(buf.as_ptr()).to_string_lossy().trim().to_owned()
    }
}

fn engine_error(context: &str, code: c_int) -> SimulationError {
    let text = error_text(code);
    SimulationError::new(code, if text.is_empty() { format!("{context} (code {code})") } else { format!("{context}: {text}") })
}

fn check(context: &str, code: c_int) -> Result<c_int, SimulationError> {
    if code > LAST_WARNING { Err(engine_error(context, code)) } else { Ok(code) }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct EpanetEngine;

impl EpanetEngine {
    /// `(major, minor, patch)`-style version number, e.g. `20300`.
    pub fn version() -> i32 {
        let mut v = 0;
        // SAFETY: valid out-pointer.
        unsafe { en::EN_getversion(&mut v) };
        v
    }

    pub fn run(model: &EpanetModel) -> Result<EpanetResults, SimulationError> {
        Self::run_job(model, &Job::default())
    }

    /// Runs the full hydraulic (and, if enabled, quality) simulation of `model`.
    pub fn run_job(model: &EpanetModel, job: &Job) -> Result<EpanetResults, SimulationError> {
        Self::run_inp_text(&inp::write_for_engine(model), job)
    }

    /// Runs `.inp` text exactly as given.
    pub fn run_inp_text(text: &str, job: &Job) -> Result<EpanetResults, SimulationError> {
        let dir = tempfile::Builder::new()
            .prefix("uyuflow-epanet-")
            .tempdir()
            .map_err(|e| SimulationError::new(0, format!("Could not create a temporary folder: {e}")))?;
        let inp = dir.path().join("network.inp");
        std::fs::write(&inp, text)
            .map_err(|e| SimulationError::new(0, format!("Could not write the solver input: {e}")))?;
        let (rpt, out) = (dir.path().join("network.rpt"), dir.path().join("network.out"));

        let mut project = Project::create()?;
        let outcome = simulate(&mut project, &inp, &rpt, &out, job);
        // The engine buffers its report; it is complete only after closing.
        project.close();
        let report = std::fs::read(&rpt).map(|b| tidy_report(&decode_text(&b))).unwrap_or_default();
        match outcome {
            Err(e) => Err(SimulationError { report, ..e }),
            Ok(mut results) => {
                results.report = report;
                read_binary_output(&out, &mut results)?;
                Ok(results)
            }
        }
    }
}

fn tidy_report(raw: &str) -> String {
    raw.replace("\r\n", "\n").replace('\u{0C}', "\n").trim_matches(['\n', '\r', ' ']).to_owned()
}

fn simulate(p: &mut Project, inp: &Path, rpt: &Path, out: &Path, job: &Job) -> Result<EpanetResults, SimulationError> {
    let mut warnings: Vec<String> = Vec::new();
    let code = p.open(inp, rpt, out)?;
    if code > 0 {
        warnings.push(error_text(code));
    }

    let (nn, nl) = (p.count(en::EN_NODECOUNT), p.count(en::EN_LINKCOUNT));
    let node_ids = p.ids(nn, en::EN_getnodeid);
    let link_ids = p.ids(nl, en::EN_getlinkid);
    let index = |ids: &[String]| -> HashMap<String, usize> {
        ids.iter().enumerate().map(|(i, id)| (id.clone(), i)).collect()
    };
    let (node_index, link_index) = (index(&node_ids), index(&link_ids));
    let is_pipe: Vec<bool> = (0..nl)
        .map(|i| {
            let mut t: c_int = 0;
            // SAFETY: valid project handle and out-pointer.
            unsafe { en::EN_getlinktype(p.ph, i as c_int + 1, &mut t) };
            t <= en::EN_PIPE
        })
        .collect();
    let length: Vec<f64> = (0..nl).map(|i| p.link(i, en::EN_LENGTH)).collect();

    // The status report is always wanted, even if the file switches it off.
    let mut level = 0.0;
    // SAFETY: valid project handle and out-pointer throughout this function.
    unsafe {
        en::EN_getoption(p.ph, en::EN_STATUS_REPORT, &mut level);
        if level as c_int == en::EN_NO_REPORT {
            en::EN_setstatusreport(p.ph, en::EN_NORMAL_REPORT);
        }
    }

    let duration = p.time(en::EN_DURATION);
    let report_start = p.time(en::EN_REPORTSTART);
    let report_step = p.time(en::EN_REPORTSTEP).max(1);
    let (mut qual_type, mut trace_node) = (0, 0);
    // SAFETY: as above.
    unsafe { en::EN_getqualtype(p.ph, &mut qual_type, &mut trace_node) };

    let mut r = EpanetResults { node_ids, link_ids, node_index, link_index, ..EpanetResults::default() };
    for s in [
        &mut r.demand, &mut r.head, &mut r.pressure, &mut r.demand_deficit, &mut r.full_demand,
        &mut r.emitter_flow, &mut r.leakage_flow,
    ] {
        *s = Series::new(nn);
    }
    for s in [&mut r.flow, &mut r.velocity, &mut r.unit_headloss, &mut r.status, &mut r.setting] {
        *s = Series::new(nl);
    }

    // SAFETY: as above.
    unsafe {
        check("The hydraulic solver could not start", en::EN_openH(p.ph))?;
        check("The hydraulic solver could not start", en::EN_initH(p.ph, en::EN_SAVE_AND_INIT))?;
    }

    let (mut node_row, mut link_row) = (vec![0.0; nn], vec![0.0; nl]);
    loop {
        if job.is_cancelled() {
            return Err(SimulationError::new(SimulationError::CANCELLED, "Simulation cancelled"));
        }
        let mut now: c_long = 0;
        // SAFETY: as above.
        let code = unsafe { en::EN_runH(p.ph, &mut now) };
        let t = i64::from(now);
        check(&format!("The hydraulic solution failed at {}", format_clock(t)), code)?;
        if code > 0 {
            warnings.push(format!("At {}: {}", format_clock(t), error_text(code)));
        }

        if t >= report_start && (t - report_start) % report_step == 0 {
            // A control event can make the solver revisit the same instant: keep the last state.
            let replace = r.times.last() == Some(&t);
            if !replace {
                r.times.push(t);
            }
            let period = r.times.len() - 1;
            let store = |series: &mut Series, row: &[f64]| {
                if replace { series.row_mut(period).copy_from_slice(row) } else { series.push_row(row) }
            };
            for (series, property) in [
                (&mut r.demand, en::EN_DEMAND),
                (&mut r.head, en::EN_HEAD),
                (&mut r.pressure, en::EN_PRESSURE),
                (&mut r.demand_deficit, en::EN_DEMANDDEFICIT),
                (&mut r.full_demand, en::EN_FULLDEMAND),
                (&mut r.emitter_flow, en::EN_EMITTERFLOW),
                (&mut r.leakage_flow, en::EN_LEAKAGEFLOW),
            ] {
                node_row.iter_mut().enumerate().for_each(|(i, v)| *v = p.node(i, property));
                store(series, &node_row);
            }
            for (series, property) in [
                (&mut r.flow, en::EN_FLOW),
                (&mut r.velocity, en::EN_VELOCITY),
                (&mut r.status, en::EN_STATUS),
                (&mut r.setting, en::EN_SETTING),
            ] {
                link_row.iter_mut().enumerate().for_each(|(i, v)| *v = p.link(i, property));
                store(series, &link_row);
            }
            // Per 1000 length units for pipes; total head change across pumps and valves.
            for (i, v) in link_row.iter_mut().enumerate() {
                let h = p.link(i, en::EN_HEADLOSS);
                *v = if is_pipe[i] && length[i] > 0.0 { h * 1000.0 / length[i] } else { h };
            }
            store(&mut r.unit_headloss, &link_row);
        }
        if duration > 0 {
            job.set_progress(t as f64 / duration as f64 * if qual_type == en::EN_NONE { 1.0 } else { 0.5 });
        }

        let mut step: c_long = 0;
        // SAFETY: as above.
        check("The hydraulic solution failed", unsafe { en::EN_nextH(p.ph, &mut step) })?;
        if step <= 0 {
            break;
        }
    }
    // SAFETY: as above.
    unsafe { en::EN_closeH(p.ph) };

    r.node_quality = Series::zeros(r.times.len(), nn);
    r.link_quality = Series::zeros(r.times.len(), nl);
    r.friction_factor = Series::zeros(r.times.len(), nl);
    r.reaction_rate = Series::zeros(r.times.len(), nl);

    if qual_type == en::EN_NONE {
        // Writes the binary results file that the report and the energy table come from.
        // SAFETY: as above.
        check("The results could not be saved", unsafe { en::EN_saveH(p.ph) })?;
    } else {
        let period_at: HashMap<i64, usize> = r.times.iter().enumerate().map(|(i, &t)| (t, i)).collect();
        // SAFETY: as above.
        unsafe {
            check("The water quality solver could not start", en::EN_openQ(p.ph))?;
            check("The water quality solver could not start", en::EN_initQ(p.ph, en::EN_SAVE))?;
        }
        loop {
            if job.is_cancelled() {
                return Err(SimulationError::new(SimulationError::CANCELLED, "Simulation cancelled"));
            }
            let (mut now, mut step): (c_long, c_long) = (0, 0);
            // SAFETY: as above.
            check("The water quality solution failed", unsafe { en::EN_runQ(p.ph, &mut now) })?;
            let t = i64::from(now);
            if let Some(&period) = period_at.get(&t) {
                for (i, v) in r.node_quality.row_mut(period).iter_mut().enumerate() {
                    *v = p.node(i, en::EN_QUALITY);
                }
                for (i, v) in r.link_quality.row_mut(period).iter_mut().enumerate() {
                    *v = p.link(i, en::EN_LINKQUAL);
                }
            }
            if duration > 0 {
                job.set_progress(0.5 + 0.5 * t as f64 / duration as f64);
            }
            // SAFETY: as above.
            check("The water quality solution failed", unsafe { en::EN_nextQ(p.ph, &mut step) })?;
            if step <= 0 {
                break;
            }
        }
        // SAFETY: as above.
        unsafe { en::EN_closeQ(p.ph) };
    }
    // SAFETY: as above.
    let code = unsafe { en::EN_report(p.ph) };
    if code > LAST_WARNING {
        warnings.push(format!("The status report is incomplete: {}", error_text(code)));
    }
    r.warnings = warnings;
    job.set_progress(1.0);
    Ok(r)
}

/// Adds what only the binary output file holds: pump energy, friction factors and reaction
/// rates. If the project asks for a time statistic (average, minimum, ...) the file holds a
/// single period with that statistic, which then replaces the time series, as in EPANET.
fn read_binary_output(path: &Path, r: &mut EpanetResults) -> Result<(), SimulationError> {
    let corrupt = |what: &str| SimulationError::new(309, format!("The solver's results file is unreadable ({what})"));
    let data = std::fs::read(path).map_err(|e| corrupt(&e.to_string()))?;
    let int = |at: usize| -> Option<i32> { Some(i32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?)) };
    let real = |at: usize| -> f64 {
        let v = data.get(at..at + 4).map_or(0.0, |b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        if v.is_finite() { f64::from(v) } else { 0.0 }
    };
    const MAGIC: i32 = 516_114_521;
    let len = data.len();
    if len < 884 + 28 || int(0) != Some(MAGIC) || int(len - 4) != Some(MAGIC) {
        return Err(corrupt("incomplete file"));
    }
    let header = |i: usize| int(i * 4).and_then(|v| usize::try_from(v).ok()).unwrap_or(0);
    let (nn, nt, nl, np) = (header(2), header(3), header(4), header(5));
    let statistic = header(11);
    let periods = int(len - 12).and_then(|v| usize::try_from(v).ok()).unwrap_or(0);
    if nn != r.node_ids.len() || nl != r.link_ids.len() {
        return Err(corrupt("element count mismatch"));
    }

    let energy = 884 + 36 * nn + 52 * nl + 8 * nt;
    let results = energy + 28 * np + 4;
    let period_bytes = 4 * (4 * nn + 8 * nl);
    if results + periods * period_bytes + 28 != len {
        return Err(corrupt("unexpected size"));
    }

    r.energy = (0..np)
        .filter_map(|i| {
            let at = energy + 28 * i;
            let link = usize::try_from(int(at)?).ok()?.checked_sub(1)?;
            Some(PumpEnergySummary {
                pump: r.link_ids.get(link)?.clone(),
                utilization_pct: real(at + 4),
                efficiency_pct: real(at + 8),
                kwh_per_volume: real(at + 12),
                average_kw: real(at + 16),
                peak_kw: real(at + 20),
                cost_per_day: real(at + 24),
            })
        })
        .collect();
    r.demand_charge = real(energy + 28 * np);

    let read = |period: usize, offset: usize, n: usize| -> Vec<f64> {
        let base = results + period * period_bytes + 4 * offset;
        (0..n).map(|i| real(base + 4 * i)).collect()
    };
    let is_series = ReportStatistic::ALL.get(statistic).is_none_or(|s| *s == ReportStatistic::None);
    if !is_series {
        r.times.truncate(1);
        let node = |k: usize| { let mut s = Series::new(nn); if periods == 1 { s.push_row(&read(0, k * nn, nn)); } s };
        let link = |k: usize| { let mut s = Series::new(nl); if periods == 1 { s.push_row(&read(0, 4 * nn + k * nl, nl)); } s };
        (r.demand, r.head, r.pressure, r.node_quality) = (node(0), node(1), node(2), node(3));
        (r.flow, r.velocity, r.unit_headloss, r.link_quality) = (link(0), link(1), link(2), link(3));
        (r.setting, r.reaction_rate, r.friction_factor) = (link(5), link(6), link(7));
        // Statistics of status codes and of values EPANET does not aggregate are meaningless.
        r.status = Series::new(nl);
        for s in [&mut r.demand_deficit, &mut r.full_demand, &mut r.emitter_flow, &mut r.leakage_flow] {
            *s = Series::new(nn);
        }
        return Ok(());
    }
    if periods != r.times.len() {
        return Err(corrupt("reporting period mismatch"));
    }
    for period in 0..periods {
        r.reaction_rate.row_mut(period).copy_from_slice(&read(period, 4 * nn + 6 * nl, nl));
        r.friction_factor.row_mut(period).copy_from_slice(&read(period, 4 * nn + 7 * nl, nl));
    }
    Ok(())
}
