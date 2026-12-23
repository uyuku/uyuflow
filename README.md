# uyuflow

Desktop program for water supply networks (EPANET 2.3) and storm and sanitary sewers (SWMM 5.2), for Windows, macOS
and Linux. Written in Rust with [egui](https://github.com/emilk/egui) on wgpu and the
[OpenBridge](https://www.openbridge.no) design system. The two engines are the original C code, compiled in.

## Run from source

Needs a current [Rust toolchain](https://rustup.rs) and a C compiler (Visual Studio Build Tools, Xcode command line tools
or gcc/clang).

    cargo run --release -p uyuflow-app

A network file can be given as argument: `uyuflow network.inp`. Files can also be dropped on the window.

## Packages

| System | Command | Result in `dist/` |
| --- | --- | --- |
| Windows | `pwsh packaging/windows/build.ps1` | portable zip, and an installer when [NSIS](https://nsis.sourceforge.io) is installed |
| macOS | `packaging/macos/build.sh` | universal app in a disk image |
| Linux | `packaging/linux/build.sh` | tar archive with an install script |

The packages are not signed. Windows SmartScreen and macOS Gatekeeper warn about unsigned programs; for macOS the script
signs with the certificate in `SIGN_IDENTITY`.

## Parts

| Crate | Content |
| --- | --- |
| `cepanet-sys`, `cswmm-sys` | the C engines and their bindings |
| `uyuflow-core` | models, files, simulation, review, design, costs, exchange formats; no user interface |
| `openbridge-egui` | OpenBridge palettes, icons and controls for egui |
| `uyuflow-app` | the program |

`cargo test --workspace` runs all tests. With `UYUFLOW_SHOTS=<folder>` the window tests also save pictures.

## Documents

- [Changes and corrected defects](CHANGELOG.md)
- [Verification report](docs/VERIFICATION.md)
- [Manual](docs/MANUAL.md)
- [Third-party material](NOTICE.md)

MIT licence, © Necdet Omer BARUT.
