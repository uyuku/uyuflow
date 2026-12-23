# Verification report

What was checked in the Rust application, how, what was found, and what was **not** checked.
Computer: Windows 11, Rust 1.100 (MSVC), 23 December 2026.

## Result

- `cargo test --workspace`: **571 tests passed, 0 failed, 2 skipped** (the skipped ones only write sample files). 237 of them
  belong to the program and its windows, 304 to the calculations and files, 27 run whole projects through files and engines, and
  3 test the OpenBridge controls.
- `cargo clippy --workspace --all-targets`: no message. The exceptions are listed with their reason in `Cargo.toml`.
- Type check for macOS (Apple silicon) and Linux (x86-64): no error. Neither was run there.
- Open points are listed under [Not verified](#not-verified).

## Method

1. Every Swift source file was read against the engine manuals, the engine sources and the texts of the standards. Each defect
   got a row: place in Swift, defect, solution in Rust. The rows are in [audit](audit).
2. The Rust code was written new and does not copy those defects. Expected values in tests are calculated by hand, taken from
   the engine, or taken from another program. They are not copied from the output of the code under test.
3. The user interface is tested through its real windows: tests click, type and read what is on the screen, and save pictures,
   which were looked at in the Day, Bright and Night palettes.

| Part | Document |
| --- | --- |
| EPANET `.net` import | [net-import.md](audit/net-import.md) |
| Terrain and street map | [terrain-osm.md](audit/terrain-osm.md) |
| Review, tracing, fire flow, resilience | [review.md](audit/review.md) |
| Lift station | [lift-station.md](audit/lift-station.md) |
| 2D surface | [mesh.md](audit/mesh.md) |
| KML, GeoPackage, GeoJSON, WNTR, DXF import | [gis.md](audit/gis.md) |
| DXF drawing and AI package | [dxf-ai-export.md](audit/dxf-ai-export.md) |
| Auto-design of water networks | [auto-design-epanet.md](audit/auto-design-epanet.md) |
| Auto-design of sewers | [auto-design-swmm.md](audit/auto-design-swmm.md) |
| Charts, tables, profiles, report, contours | [gui-results.md](audit/gui-results.md) |
| Properties and editors | [gui-properties.md](audit/gui-properties.md) |
| Models, `.inp` files, engines, units, coordinates, standards, costs, interface | below |

## Defects found in Swift: models, files and engines

### EPANET

| Defect | Rust |
| --- | --- |
| PCV valve type missing | Read, edited, simulated and written |
| Deleting or renaming a node also changed controls of a link with the same ID, and the reverse | Nodes and links are kept apart |
| `[LEAKAGE]` rows stayed after their pipe was deleted | Removed with the pipe |
| Pump energy read after `EN_nextH`, one step late; price patterns and prices per pump ignored; demand charge from the sum of individual peaks | Read before the step advances, with the engine's own price rules and the highest simultaneous power |
| Pressure always labelled m or psi | Unit of the file, kPa and bar included |
| Statistic mode shown differently in each view; reaction rate silently 0 | One definition; values that the engine does not give are shown as missing |
| Base demand written twice when `[DEMANDS]` existed | Written once |
| Lookup of an element walked the whole list, for every element | Index |
| Length of IDs not checked (engine limit 31 bytes) | Checked while typing and before a run |
| File names with non-ASCII letters failed on Windows | UTF-8 file functions for both engines |

### EPANET `.inp` files

| Defect | Rust |
| --- | --- |
| Malformed numbers became 0 or a default | Reported with line number; the original text is kept |
| Unknown valve, source or mixing type replaced by PRV, CONCEN, MIXED | Reported and kept |
| Pressures of the PDA model dropped when the mode was DDA | Kept |
| `UNBALANCED CONTINUE n` misread; ID ranges in `[STATUS]`, `[QUALITY]`, `[REACTIONS]` ignored | Read as the engine reads them |
| Section and keyword abbreviations refused, though EPANET accepts them | Accepted |
| References before the definition of the element lost | Resolved after the whole file is read |
| Tanks without volume data in `[TANKS]` (reservoirs of old files) read as tanks | Reservoirs |
| Time units and AM/PM ignored in some fields | One time reader with the rules of the engine |
| Tags of several words cut after the first | Kept |
| Remarks after `;` in controls and rules lost | Kept, also when the rule is edited |
| `BACKFLOW ALLOWED` lost | Kept |

### SWMM

| Defect | Rust |
| --- | --- |
| Every project saved with `INFILTRATION HORTON` and `ALLOW_PONDING YES` | Options of the project, all models |
| `LINK_OFFSETS ELEVATION` ignored | Converted on reading and writing |
| Tabular storage, tidal and time series outfalls and unknown cross-sections replaced by others | All of them supported |
| Dividers, outlets, `[LOSSES]`, additional weir and orifice values, curve types, bends of links other than conduits, `RouteTo` of subareas lost | Kept |
| Unknown options and sections dropped | Kept in the file |
| Dates in time series and rain gage files misread | Read as the engine reads them |
| Scale and pattern of inflows lost | Kept |
| Results one report step too early; zeros invented for missing periods | Times from the output file; no results means none are shown |
| Report step never below 60 s | As entered |
| A "fullness" was shown for pumps | Only for links that have one |
| Continuity errors discarded | Shown, with the engine's warnings |
| Subcatchments without an outlet silently connected | Reported by the review |

### Coordinates, standards, costs

| Defect | Rust |
| --- | --- |
| A drawing without a system was put in UTM 36N or at Ankara | Asked for; candidates are offered |
| Transverse Mercator series cut short | Full series; below 1 mm against published control values |
| Areas from large coordinates lost digits | Computed around a local origin |
| Limits cited standards without a clause | Clause for every value, or "missing" |
| "IDF" storms for 2 to 100 years made of factors in the code, the same for every place | Built from the statistics that the user enters |
| Prices in fixed US dollar curves, fixed trench depth, manholes not priced, drop manholes found by the letters of the ID | Rates of the project with source, depth from the profile, drops from the levels |

### Tests of the Swift application

Many of its checks only searched for a word in an output or repeated a constant from the code. Where the intent was clear it was
kept and tied to a value from the model, the engine or a hand calculation.

## Defects found in the Rust version while testing

All corrected; each has a test.

- Unknown sections of an `.inp` file stopped the engine. They are kept in the file but not passed on.
- Commas between values of an EPANET file were not read as separators.
- SWMM references in kept text did not follow a rename when written in another case.
- `Ctrl+Z`, `Ctrl+A` and `Delete` did nothing after a click on the map.
- The element list stayed empty after opening a sample.
- The hot–cold colour scale could not be seen on the map background.
- At 200 % the menus covered each other; in small windows the map became a strip.
- Extreme zoom drew lines across the window.
- Each undo step copied the whole surface mesh.
- Trenches of box culverts were as wide as the culvert is high, and culverts of different width were counted as one. The
  total read 0 when nothing had a price.
- Letters outside the font of the program, such as Chinese names, were missing in exported pictures.
- Notices covered the buttons of dialogs, and dialogs covered the element they pointed at.
- Proposed flows and pressures showed rounding noise, such as 25.000001.
- Every start left a lock file for recovery behind, and recovered work that was neither opened nor discarded was not offered again.
- Screen readers saw every button as a switch and could not press it. They could not choose tabs, kinds of elements and
  entries of lists, and the search field had no name.
- Menus were 600 points wide.

## Safety of the calls into the engines

All `unsafe` blocks were read. EPANET projects are owned handles that are closed on every path, errors included. SWMM keeps its
state in global variables, so a lock allows one run at a time. Texts are checked for zero bytes and length before they
are passed on. Buffers returned by the engines are copied at once. Tests run both engines in parallel, repeat failed runs, and stop
runs halfway.

## Size and speed

Measured on the computer above with the build that the tests use, on one to three processors.

| Task | Time |
| --- | --- |
| Water network of 4,902 pipes designed | 25 s |
| Sewer of 5,000 conduits designed, 3 simulations included | 10.9 s |
| Table of 5,000 elements over 200 periods | 0.5 s |
| System plots and 20 distributions of 5,000 elements | 62 ms |
| Crossings of one pipe with a grid of 9,662 pipes | 76 ms |

## Not verified

- **macOS and Linux.** The code has no Windows-only parts outside marked places, and the build workflow covers all three systems,
  but it was never run there. This includes the menus in the menu bar of
  macOS and the place of the window buttons there. The code was type-checked for both systems from
  Windows, which finds missing functions but not wrong behaviour.
- **Packages.** No release package was built. The scripts for Windows, macOS and Linux and the installer script were not run
  to the end. All tests and the start in a real window used the development build of the same code.
- **Other programs.** No exported file was opened in QGIS, Google Earth or AutoCAD, because none was available.
  DXF files were read back with `ezdxf`, GeoPackages with SQLite, KML and GeoJSON with independent parsers.
- **Online services.** Google elevations need a key and were tested with recorded answers. OpenStreetMap and Open-Meteo were
  used once for a real place (see [terrain-osm.md](audit/terrain-osm.md)); the tests use recorded or made-up answers.
- **Computers without a graphics card.** The software renderer of Windows was tried with `uyuflow --software` on a computer
  that has a graphics card, not on one without.
- **Standards.** Values are cited from İLBANK 2013 and Ten States 2014, whose texts were read. EN and WHO documents
  were not available in full text; their values are left empty unless a source could be read.
- **Engineering judgement.** The designs meet the listed limits in the simulation. They were not compared with a network designed by
  an engineer, nor with commercial design software.

Each document in [audit](audit) ends with the points of its own part.
