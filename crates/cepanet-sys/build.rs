include!("../engine-shim/build_support.rs");

fn main() {
    let src = Path::new("vendor/src");
    engine_build()
        .files(c_sources(src, &[]))
        .include("vendor/include")
        .include(src)
        .include("vendor/src/util")
        // Linked statically: neither dllexport nor dllimport applies.
        .define("DLLEXPORT", "")
        .compile("uyu_epanet");
}
