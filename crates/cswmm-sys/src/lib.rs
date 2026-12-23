//! Raw bindings to the bundled OWA-SWMM 5.2.4 engine (`swmm_*` API).
//!
//! SWMM keeps its entire state in C globals: **only one simulation may exist in a
//! process at a time**. `uyuflow_core::swmm::engine` owns the process-wide lock that
//! enforces this; nothing else should call these functions.
#![allow(non_upper_case_globals)]

use std::ffi::{c_char, c_double, c_float, c_int};

// swmm_Object
pub const swmm_GAGE: c_int = 0;
pub const swmm_SUBCATCH: c_int = 1;
pub const swmm_NODE: c_int = 2;
pub const swmm_LINK: c_int = 3;

// swmm_LinkProperty
pub const swmm_LINK_TYPE: c_int = 400;
pub const swmm_LINK_FULLDEPTH: c_int = 405;
pub const swmm_LINK_FULLFLOW: c_int = 406;

// swmm_NodeProperty
pub const swmm_NODE_MAXDEPTH: c_int = 302;

// swmm_SystemProperty
pub const swmm_STARTDATE: c_int = 0;
pub const swmm_REPORTSTEP: c_int = 5;
pub const swmm_TOTALSTEPS: c_int = 6;
pub const swmm_FLOWUNITS: c_int = 8;

// `swmm5.h` declares the API __stdcall on Windows and plain C elsewhere.
unsafe extern "system" {
    pub fn swmm_open(f1: *const c_char, f2: *const c_char, f3: *const c_char) -> c_int;
    pub fn swmm_start(save_flag: c_int) -> c_int;
    pub fn swmm_step(elapsed_time: *mut c_double) -> c_int;
    pub fn swmm_stride(stride_step: c_int, elapsed_time: *mut c_double) -> c_int;
    pub fn swmm_end() -> c_int;
    pub fn swmm_report() -> c_int;
    pub fn swmm_close() -> c_int;
    pub fn swmm_getMassBalErr(
        runoff_err: *mut c_float,
        flow_err: *mut c_float,
        qual_err: *mut c_float,
    ) -> c_int;
    pub fn swmm_getVersion() -> c_int;
    pub fn swmm_getError(err_msg: *mut c_char, msg_len: c_int) -> c_int;
    pub fn swmm_getWarnings() -> c_int;
    pub fn swmm_getCount(obj_type: c_int) -> c_int;
    pub fn swmm_getName(obj_type: c_int, index: c_int, name: *mut c_char, size: c_int);
    pub fn swmm_getValue(property: c_int, index: c_int) -> c_double;
    pub fn swmm_getSavedValue(property: c_int, index: c_int, period: c_int) -> c_double;
}
