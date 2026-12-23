include!("../engine-shim/build_support.rs");

/// Helpers that exist in both engines with external linkage. Renaming them keeps
/// EPANET and SWMM independent inside one executable; without it the linker could
/// silently bind one engine to the other engine's (different) implementation.
/// `tests/symbols.rs` in `uyuflow-core` runs both engines side by side.
const RENAMED: &[&str] = &[
    "cstr_duplicate",
    "cstr_isvalid",
    "cstr_isnullterm",
    "HTcreate",
    "HTinsert",
    "HTfind",
    "HTfree",
    "mempool_create",
    "mempool_delete",
    "mempool_reset",
    "mempool_alloc",
    "findmatch",
    "strcomp",
    "match",
];

fn main() {
    let solver = Path::new("vendor/src/solver");
    let mut build = engine_build();
    build
        // toolkit.c is the optional PySWMM API; it is not part of the public SWMM 5.2 interface.
        .files(c_sources(Path::new("vendor/src"), &["toolkit.c"]))
        .include("vendor/include")
        .include("vendor/src")
        .include("vendor/src/shared")
        .include(solver);
    for name in RENAMED {
        build.define(name, format!("swmm_{name}").as_str());
    }
    build.compile("uyu_swmm");
}
