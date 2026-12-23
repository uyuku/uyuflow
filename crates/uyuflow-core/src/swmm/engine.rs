//! Safe bridge to the bundled SWMM 5.2.4 C engine.
//!
//! SWMM's state is process-global, so a mutex serialises runs. Results are read from the
//! binary output file in one pass; the per-value `swmm_getSavedValue` API seeks the file for
//! every number.

use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_float, c_int};
use std::path::Path;
use std::sync::{Mutex, PoisonError};

use cswmm_sys as sw;

use super::inp::{self, WriteOptions};
use super::model::{SwmmFlowUnit, SwmmModel};
use super::results::{
    ContinuityErrors, Pollutant, SwmmLinkParameter, SwmmNodeParameter, SwmmResults, SwmmSubcatchParameter,
    SwmmSystemParameter,
};
use crate::cancel::Job;
use crate::epanet::results::SimulationError;
use crate::series::Series;
use crate::util::decode_text;

static ENGINE: Mutex<()> = Mutex::new(());

/// Marks the engine as in use and closes it on every exit path.
struct Session;

impl Session {
    fn open(inp: &Path, rpt: &Path, out: &Path) -> Result<Self, SimulationError> {
        let (inp, rpt, out) = (c_path(inp)?, c_path(rpt)?, c_path(out)?);
        // Created first: SWMM allocates before it validates, so a failed open needs closing too.
        let session = Self;
        // SAFETY: the caller holds `ENGINE`; paths are NUL-terminated and shorter than MAXFNAME.
        let code = unsafe { sw::swmm_open(inp.as_ptr(), rpt.as_ptr(), out.as_ptr()) };
        if code != 0 { Err(engine_error("SWMM could not read the network", code)) } else { Ok(session) }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: the caller still holds `ENGINE`. Both calls are no-ops when not applicable.
        unsafe {
            sw::swmm_end();
            sw::swmm_close();
        }
    }
}

fn c_path(path: &Path) -> Result<CString, SimulationError> {
    path.to_str()
        .and_then(|s| CString::new(s).ok())
        .filter(|s| s.as_bytes().len() < 259)
        .ok_or_else(|| SimulationError::new(303, format!("The path {} cannot be used by the solver", path.display())))
}

fn engine_error(context: &str, code: c_int) -> SimulationError {
    let mut buf = [0 as c_char; 1025];
    // SAFETY: at most 1024 characters are written into a zeroed 1025-byte buffer.
    let text = unsafe {
        sw::swmm_getError(buf.as_mut_ptr(), 1024);
        decode_text(CStr::from_ptr(buf.as_ptr()).to_bytes())
    };
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    SimulationError::new(code, if text.is_empty() { format!("{context} (code {code})") } else { format!("{context}: {text}") })
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SwmmEngine;

impl SwmmEngine {
    /// Engine version, e.g. `52004`.
    pub fn version() -> i32 {
        // SAFETY: returns a constant.
        unsafe { sw::swmm_getVersion() }
    }

    pub fn run(model: &SwmmModel) -> Result<SwmmResults, SimulationError> {
        Self::run_job(model, None, &Job::default())
    }

    /// Simulates `model`. `base_dir` is the folder of the project file; relative names of rain,
    /// time series and hot start files are resolved against it.
    pub fn run_job(model: &SwmmModel, base_dir: Option<&Path>, job: &Job) -> Result<SwmmResults, SimulationError> {
        Self::run_inp_text(&inp::write_with(model, &WriteOptions::for_engine(base_dir)), job)
    }

    /// Runs `.inp` text exactly as given. Objects excluded by its `[REPORT]` section have no
    /// results; [`Self::run_job`] always asks for all of them.
    pub fn run_inp_text(text: &str, job: &Job) -> Result<SwmmResults, SimulationError> {
        let dir = tempfile::Builder::new()
            .prefix("uyuflow-swmm-")
            .tempdir()
            .map_err(|e| SimulationError::new(0, format!("Could not create a temporary folder: {e}")))?;
        let inp = dir.path().join("network.inp");
        std::fs::write(&inp, text)
            .map_err(|e| SimulationError::new(0, format!("Could not write the solver input: {e}")))?;
        let (rpt, out) = (dir.path().join("network.rpt"), dir.path().join("network.out"));

        // A panic in an earlier run cannot corrupt `()`; the engine itself is reset by swmm_open.
        let guard = ENGINE.lock().unwrap_or_else(PoisonError::into_inner);
        let outcome = simulate(&inp, &rpt, &out, job);
        drop(guard);

        let report = std::fs::read(&rpt)
            .map(|b| decode_text(&b).replace("\r\n", "\n").trim_matches(['\n', '\r', ' ']).to_owned())
            .unwrap_or_default();
        let run = outcome.map_err(|e| SimulationError { report: report.clone(), ..e })?;
        let mut results = read_binary_output(&out, run.start_date)?;
        results.continuity = run.continuity;
        results.warning_count = run.warnings;
        results.warnings =
            report.lines().map(str::trim).filter(|l| l.starts_with("WARNING")).map(str::to_owned).collect();
        results.report = report;
        Ok(results)
    }
}

struct RunInfo {
    continuity: ContinuityErrors,
    warnings: u32,
    /// Simulation start as a SWMM date (days since 1899-12-30).
    start_date: f64,
}

fn simulate(inp: &Path, rpt: &Path, out: &Path, job: &Job) -> Result<RunInfo, SimulationError> {
    let session = Session::open(inp, rpt, out)?;
    // SAFETY (all calls below): `ENGINE` is held and the project is open.
    let code = unsafe { sw::swmm_start(1) };
    if code != 0 {
        return Err(engine_error("The simulation could not start", code));
    }
    let start_date = unsafe { sw::swmm_getValue(sw::swmm_STARTDATE, 0) };
    let total_days =
        unsafe { sw::swmm_getValue(sw::swmm_TOTALSTEPS, 0) * sw::swmm_getValue(sw::swmm_REPORTSTEP, 0) } / 86_400.0;

    let mut elapsed = 0.0;
    let mut count = 0u32;
    loop {
        let code = unsafe { sw::swmm_step(&mut elapsed) };
        if code != 0 {
            return Err(engine_error("The simulation failed", code));
        }
        if elapsed <= 0.0 {
            break;
        }
        count = count.wrapping_add(1);
        if count.is_multiple_of(64) {
            if job.is_cancelled() {
                return Err(SimulationError::new(SimulationError::CANCELLED, "Simulation cancelled"));
            }
            if total_days > 0.0 {
                job.set_progress(elapsed / total_days);
            }
        }
    }
    let code = unsafe { sw::swmm_end() };
    if code != 0 {
        return Err(engine_error("The simulation could not finish", code));
    }
    let (mut runoff, mut flow, mut quality): (c_float, c_float, c_float) = (0.0, 0.0, 0.0);
    let warnings = unsafe {
        sw::swmm_getMassBalErr(&mut runoff, &mut flow, &mut quality);
        sw::swmm_getWarnings()
    };
    drop(session);
    job.set_progress(1.0);
    Ok(RunInfo {
        continuity: ContinuityErrors { runoff: runoff.into(), flow: flow.into(), quality: quality.into() },
        warnings: u32::try_from(warnings).unwrap_or(0),
        start_date,
    })
}

/// Cursor over the results file.
struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let s = self.data.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(s)
    }

    fn int(&mut self) -> Option<i32> {
        Some(i32::from_le_bytes(self.bytes(4)?.try_into().ok()?))
    }

    fn count(&mut self) -> Option<usize> {
        usize::try_from(self.int()?).ok()
    }

    fn real(&mut self) -> Option<f64> {
        Some(f64::from(f32::from_le_bytes(self.bytes(4)?.try_into().ok()?)))
    }

    fn double(&mut self) -> Option<f64> {
        Some(f64::from_le_bytes(self.bytes(8)?.try_into().ok()?))
    }

    fn name(&mut self) -> Option<String> {
        let n = self.count()?;
        Some(decode_text(self.bytes(n)?))
    }

    fn names(&mut self, n: usize) -> Option<Vec<String>> {
        (0..n).map(|_| self.name()).collect()
    }
}

fn read_binary_output(path: &Path, start_date: f64) -> Result<SwmmResults, SimulationError> {
    let corrupt = |what: &str| SimulationError::new(0, format!("The solver's results file is unreadable ({what})"));
    let data = std::fs::read(path).map_err(|e| corrupt(&e.to_string()))?;
    parse_binary_output(&data, start_date).ok_or_else(|| corrupt("incomplete file"))
}

fn parse_binary_output(data: &[u8], start_date: f64) -> Option<SwmmResults> {
    const MAGIC: i32 = 516_114_522;
    let mut f = Reader { data, at: data.len().checked_sub(24)? };
    let (ids_at, input_at, results_at, periods) = (f.count()?, f.count()?, f.count()?, f.count()?);
    if f.int()? != 0 || f.int()? != MAGIC {
        return None;
    }
    f.at = 0;
    if f.int()? != MAGIC {
        return None;
    }
    f.int()?; // engine version
    let flow_units = *SwmmFlowUnit::ALL.get(f.count()?)?;
    let (ns, nn, nl, np) = (f.count()?, f.count()?, f.count()?, f.count()?);

    f.at = ids_at;
    let (subcatch_ids, node_ids, link_ids) = (f.names(ns)?, f.names(nn)?, f.names(nl)?);
    let names = f.names(np)?;
    let pollutants = names
        .into_iter()
        .map(|name| Some(Pollutant { name, unit: ["mg/L", "µg/L", "#/L"].get(f.count()?).copied()? }))
        .collect::<Option<Vec<_>>>()?;

    // Input properties: each block is a count, that many codes, then the values.
    f.at = input_at;
    let block = |f: &mut Reader| -> Option<()> { let n = f.count()?; f.bytes(4 * n).map(|_| ()) };
    block(&mut f)?;
    f.bytes(4 * ns)?;
    block(&mut f)?;
    f.bytes(12 * nn)?;
    block(&mut f)?;
    let link_full_depth = (0..nl)
        .map(|_| {
            f.bytes(12)?;
            let depth = f.real()?;
            f.bytes(4)?;
            Some(depth)
        })
        .collect::<Option<Vec<_>>>()?;

    let vars = |n: usize, cols: usize| vec![Series::zeros(periods, cols); n];
    let mut subcatch_vars = vars(SwmmSubcatchParameter::ALL.len(), ns);
    let mut node_vars = vars(SwmmNodeParameter::ALL.len(), nn);
    let mut link_vars = vars(SwmmLinkParameter::ALL.len(), nl);
    let mut node_quality = vars(np, nn);
    let mut link_quality = vars(np, nl);
    let mut system = Series::zeros(periods, SwmmSystemParameter::ALL.len());
    let mut times = Vec::with_capacity(periods);

    f.at = results_at;
    for p in 0..periods {
        times.push(((f.double()? - start_date) * 86_400.0).round() as i64);
        for i in 0..ns {
            for v in &mut subcatch_vars {
                v.row_mut(p)[i] = f.real()?;
            }
            f.bytes(4 * np)?; // washoff concentrations
        }
        for i in 0..nn {
            for v in node_vars.iter_mut().chain(&mut node_quality) {
                v.row_mut(p)[i] = f.real()?;
            }
        }
        for i in 0..nl {
            for v in link_vars.iter_mut().chain(&mut link_quality) {
                v.row_mut(p)[i] = f.real()?;
            }
        }
        for v in system.row_mut(p) {
            *v = f.real()?;
        }
    }

    let index = |ids: &[String]| -> HashMap<String, usize> {
        ids.iter().enumerate().map(|(i, id)| (id.clone(), i)).collect()
    };
    Some(SwmmResults {
        flow_units,
        node_index: index(&node_ids),
        link_index: index(&link_ids),
        subcatch_index: index(&subcatch_ids),
        node_ids,
        link_ids,
        subcatch_ids,
        times,
        node_vars,
        link_vars,
        subcatch_vars,
        system,
        pollutants,
        node_quality,
        link_quality,
        link_full_depth,
        continuity: ContinuityErrors::default(),
        warning_count: 0,
        warnings: Vec::new(),
        report: String::new(),
    })
}
