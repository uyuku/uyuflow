// Shared by the build scripts of `cepanet-sys` and `cswmm-sys` via `include!`.

use std::path::{Path, PathBuf};

fn c_sources(dir: &Path, exclude: &[&str]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let entries = std::fs::read_dir(&d).unwrap_or_else(|e| panic!("{}: {e}", d.display()));
        for entry in entries {
            let path = entry.expect("readable directory entry").path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "c") {
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                if !exclude.contains(&name.as_str()) {
                    out.push(path);
                }
            }
        }
    }
    out.sort();
    out
}

/// Compiler configuration common to both engines.
///
/// Floating point is pinned to strict IEEE evaluation without contraction so
/// that every platform and architecture produces the same hydraulic results as
/// the upstream engines (Clang and GCC fuse multiply-adds by default on ARM64).
fn engine_build() -> cc::Build {
    let shim = Path::new(env!("CARGO_MANIFEST_DIR")).join("../engine-shim/uyu_compat.h");
    println!("cargo:rerun-if-changed={}", shim.display());
    println!("cargo:rerun-if-changed=vendor");
    println!("cargo:rerun-if-changed=build.rs");

    let mut build = cc::Build::new();
    build.warnings(false).extra_warnings(false);
    // The solvers dominate run time; keep them optimised in debug builds too.
    build.opt_level(2);
    let compiler = build.get_compiler();
    if compiler.is_like_msvc() {
        build
            .flag(format!("/FI{}", shim.display()))
            .flag("/fp:precise")
            .flag("/w")
            .flag("/utf-8");
    } else {
        build
            .flag("-include")
            .flag(shim.to_str().expect("UTF-8 workspace path"))
            .flag("-ffp-contract=off")
            .flag("-w");
    }
    build
}
