//! Raw bindings to the bundled OWA-EPANET 2.3 toolkit (`EN_*` project API).
//!
//! Only the functions used by `uyuflow-core` are declared. Safe wrappers live in
//! `uyuflow_core::epanet::engine`; nothing else should call these directly.
//!
//! The toolkit's `long *` time arguments are 32-bit on Windows and 64-bit on
//! macOS/Linux, hence `c_long` rather than a fixed-width integer.
#![allow(non_camel_case_types, non_upper_case_globals)]

use std::ffi::{c_char, c_double, c_int, c_long};

#[repr(C)]
pub struct Project {
    _private: [u8; 0],
}
/// Opaque project handle (`struct Project *`).
pub type EN_Project = *mut Project;

pub const EN_MAXID: usize = 31;
pub const EN_MAXMSG: usize = 255;

// Node properties
pub const EN_ELEVATION: c_int = 0;
pub const EN_BASEDEMAND: c_int = 1;
pub const EN_DEMAND: c_int = 9;
pub const EN_HEAD: c_int = 10;
pub const EN_PRESSURE: c_int = 11;
pub const EN_QUALITY: c_int = 12;
pub const EN_DEMANDDEFICIT: c_int = 27;
pub const EN_EMITTERFLOW: c_int = 29;
pub const EN_LEAKAGEFLOW: c_int = 30;
pub const EN_FULLDEMAND: c_int = 32;

// Link properties
pub const EN_DIAMETER: c_int = 0;
pub const EN_LENGTH: c_int = 1;
pub const EN_ROUGHNESS: c_int = 2;
pub const EN_INITSTATUS: c_int = 4;
pub const EN_INITSETTING: c_int = 5;
pub const EN_FLOW: c_int = 8;
pub const EN_VELOCITY: c_int = 9;
pub const EN_HEADLOSS: c_int = 10;
pub const EN_STATUS: c_int = 11;
pub const EN_SETTING: c_int = 12;
pub const EN_ENERGY: c_int = 13;
pub const EN_LINKQUAL: c_int = 14;
pub const EN_PUMP_STATE: c_int = 16;
pub const EN_PUMP_EFFIC: c_int = 17;

// Time parameters
pub const EN_DURATION: c_int = 0;
pub const EN_HYDSTEP: c_int = 1;
pub const EN_REPORTSTEP: c_int = 5;
pub const EN_REPORTSTART: c_int = 6;
pub const EN_STATISTIC: c_int = 8;

// Object counts
pub const EN_NODECOUNT: c_int = 0;
pub const EN_TANKCOUNT: c_int = 1;
pub const EN_LINKCOUNT: c_int = 2;

// Node types
pub const EN_JUNCTION: c_int = 0;
pub const EN_RESERVOIR: c_int = 1;
pub const EN_TANK: c_int = 2;

// Link types
pub const EN_CVPIPE: c_int = 0;
pub const EN_PIPE: c_int = 1;
pub const EN_PUMP: c_int = 2;
pub const EN_PRV: c_int = 3;
pub const EN_PSV: c_int = 4;
pub const EN_PBV: c_int = 5;
pub const EN_FCV: c_int = 6;
pub const EN_TCV: c_int = 7;
pub const EN_GPV: c_int = 8;
pub const EN_PCV: c_int = 9;

// Status
pub const EN_CLOSED: c_int = 0;
pub const EN_OPEN: c_int = 1;

// Quality analysis
pub const EN_NONE: c_int = 0;

// Options
pub const EN_EMITEXPON: c_int = 3;
pub const EN_GLOBALPRICE: c_int = 9;
pub const EN_DEMANDCHARGE: c_int = 11;
pub const EN_PRESS_UNITS: c_int = 25;
pub const EN_STATUS_REPORT: c_int = 26;

// Pressure units
pub const EN_PSI: c_int = 0;
pub const EN_KPA: c_int = 1;
pub const EN_METERS: c_int = 2;
pub const EN_BAR: c_int = 3;
pub const EN_FEET: c_int = 4;

// Report levels
pub const EN_NO_REPORT: c_int = 0;
pub const EN_NORMAL_REPORT: c_int = 1;

// Simulation save flags
pub const EN_NOSAVE: c_int = 0;
pub const EN_INITFLOW: c_int = 10;
pub const EN_SAVE: c_int = 1;
pub const EN_SAVE_AND_INIT: c_int = 11;

// Demand models
pub const EN_DDA: c_int = 0;
pub const EN_PDA: c_int = 1;

unsafe extern "C" {
    pub fn EN_createproject(ph: *mut EN_Project) -> c_int;
    pub fn EN_deleteproject(ph: EN_Project) -> c_int;
    pub fn EN_open(
        ph: EN_Project,
        inp_file: *const c_char,
        rpt_file: *const c_char,
        out_file: *const c_char,
    ) -> c_int;
    pub fn EN_close(ph: EN_Project) -> c_int;
    pub fn EN_saveinpfile(ph: EN_Project, filename: *const c_char) -> c_int;

    pub fn EN_openH(ph: EN_Project) -> c_int;
    pub fn EN_initH(ph: EN_Project, init_flag: c_int) -> c_int;
    pub fn EN_runH(ph: EN_Project, current_time: *mut c_long) -> c_int;
    pub fn EN_nextH(ph: EN_Project, t_step: *mut c_long) -> c_int;
    pub fn EN_saveH(ph: EN_Project) -> c_int;
    pub fn EN_closeH(ph: EN_Project) -> c_int;
    pub fn EN_solveH(ph: EN_Project) -> c_int;

    pub fn EN_openQ(ph: EN_Project) -> c_int;
    pub fn EN_initQ(ph: EN_Project, save_flag: c_int) -> c_int;
    pub fn EN_runQ(ph: EN_Project, current_time: *mut c_long) -> c_int;
    pub fn EN_nextQ(ph: EN_Project, t_step: *mut c_long) -> c_int;
    pub fn EN_closeQ(ph: EN_Project) -> c_int;

    pub fn EN_report(ph: EN_Project) -> c_int;
    pub fn EN_setstatusreport(ph: EN_Project, level: c_int) -> c_int;
    pub fn EN_getversion(version: *mut c_int) -> c_int;
    pub fn EN_geterror(errcode: c_int, out_errmsg: *mut c_char, max_len: c_int) -> c_int;

    pub fn EN_getcount(ph: EN_Project, object: c_int, count: *mut c_int) -> c_int;
    pub fn EN_getoption(ph: EN_Project, option: c_int, value: *mut c_double) -> c_int;
    pub fn EN_setoption(ph: EN_Project, option: c_int, value: c_double) -> c_int;
    pub fn EN_getflowunits(ph: EN_Project, units: *mut c_int) -> c_int;
    pub fn EN_gettimeparam(ph: EN_Project, param: c_int, value: *mut c_long) -> c_int;
    pub fn EN_settimeparam(ph: EN_Project, param: c_int, value: c_long) -> c_int;
    pub fn EN_getqualtype(ph: EN_Project, qual_type: *mut c_int, trace_node: *mut c_int) -> c_int;

    pub fn EN_getnodeindex(ph: EN_Project, id: *const c_char, index: *mut c_int) -> c_int;
    pub fn EN_getnodeid(ph: EN_Project, index: c_int, out_id: *mut c_char) -> c_int;
    pub fn EN_getnodetype(ph: EN_Project, index: c_int, node_type: *mut c_int) -> c_int;
    pub fn EN_getnodevalue(
        ph: EN_Project,
        index: c_int,
        property: c_int,
        value: *mut c_double,
    ) -> c_int;
    pub fn EN_setnodevalue(
        ph: EN_Project,
        index: c_int,
        property: c_int,
        value: c_double,
    ) -> c_int;

    pub fn EN_getlinkindex(ph: EN_Project, id: *const c_char, index: *mut c_int) -> c_int;
    pub fn EN_getlinkid(ph: EN_Project, index: c_int, out_id: *mut c_char) -> c_int;
    pub fn EN_getlinktype(ph: EN_Project, index: c_int, link_type: *mut c_int) -> c_int;
    pub fn EN_getlinkvalue(
        ph: EN_Project,
        index: c_int,
        property: c_int,
        value: *mut c_double,
    ) -> c_int;
    pub fn EN_setlinkvalue(
        ph: EN_Project,
        index: c_int,
        property: c_int,
        value: c_double,
    ) -> c_int;
    pub fn EN_setbasedemand(ph: EN_Project, node: c_int, category: c_int, base: c_double) -> c_int;
    pub fn EN_setdemandmodel(ph: EN_Project, model: c_int, pmin: c_double, preq: c_double, pexp: c_double) -> c_int;
}
