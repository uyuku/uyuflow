# EPANET `.net` import

Swift: `Parser/NETParser.swift`. Rust: `crates/uyuflow-core/src/epanet/net_file.rs`.
Property order, version numbers and marker values were checked against the published source of the
EPANET 2.2 Windows program (USEPA/EPANET2.2, `Uglobals.pas`, `Ufileio.pas`, `Uexport.pas`, `consts.txt`).

## Defects found in Swift

| Swift (`NETParser.swift`) | Defect | Rust |
|---|---|---|
| 517 | Wall reaction order is stored as `Zero`/`First` but parsed as a number: zero order became first order | Both words are read |
| 516 | Tank reaction order never set | Same as the bulk order, as the Windows program exports it |
| 476–483 | Unknown flow unit or head loss formula silently kept GPM and H-W | Import refused with the unknown word |
| 263–265 | Missing or unreadable pipe length, diameter, roughness became 1000, 12, 100 | Set to 0 and reported per pipe |
| 326, 310 | Missing valve diameter became 12, unknown valve type became PRV | 0 and reported; unknown type is left out and reported |
| 416–418 | `1,000` read as 1.0 (decimal comma guess) | Not a number: reported |
| 422–425 | `-9999999` (node not on the map) taken as a real coordinate; the older marker `-1e10` silently became 0 | Both markers mean "no position"; the nodes are placed at 0, 0 and named in the issues |
| 87, 91 | Unreadable pattern multipliers dropped (later hours shift), empty pattern became `[1.0]` | Replaced by 1.0 in place and reported |
| 103–110 | Curve pairs dropped without notice | Reported |
| 132–140 | Demand list of one entry overrode the property demand | List used only from two entries on, as in the Windows program |
| 143, 159 | Source without strength kept | Ignored, as in the Windows program |
| 486, 543, 544 | `Int(v)` crashes on huge numbers | Clamped |
| 525 | Quality time step without a unit read as hours although values above 1 mean minutes | Read as minutes and reported |
| 398, 723 | Memory reserved from an unchecked count (up to 2³¹) | A count above the remaining bytes is an error before any allocation |
| 672–703 | Tags for double and currency values missing | All value tags of the format are read |
| 341–387 | Damage after the network (labels, backdrop) failed the whole import | Network kept, damage reported |
| 61–63 | Element counts of the header not checked | Difference reported |
| 467–469 | Control lines before the first `RULE` got an invented rule | Left out and reported |
| 614–619 | Windows-1252 only: `ğ ş ı İ` wrong | UTF-8, else code page 1254 |
| – | Duplicate IDs and links to missing nodes not noticed | Reported; the second definition is left out |
| Tests 832 ff. | Tests of real files skipped themselves when the files were missing; no damage test | Files are compiled into the tests |

## New

- `NetError` says what is wrong and in which part of the file.
- EPANET 2.2 options (head error, flow change, demand model, tank overflow) and wide strings.
- Every doubtful value is listed in `Parsed::issues`.

## Tests run (`cargo test -p uyuflow-core --lib net_file`: 6 passed)

- Net1–Net3 `.net` against their `.inp`: every element, option, pattern, curve, control and rule equal; map
  positions within the 0.005 rounding of the `.inp` files. Node 177 of Net3 has no position in the original file.
- Net1–Net3: head, pressure, flow and quality of both versions equal to 1e-6 in every period.
- Net4 (2.2, L/s, pressure driven): parses, simulates, balances, survives `.inp`.
- Synthetic file with Turkish text, tank options and doubtful values; refused files; absurd counts and lengths.
- Truncation at every 7th byte and 1000 variants with 1–4 random bytes per file (4 files): no panic; a cut inside the
  network is always an error.

## Not covered

- Only one real 2.2 file (Net4) was available, and none with tank overflow set to Yes, a Chezy-Manning
  or Darcy-Weisbach formula or a backdrop; those paths are tested with synthetic streams or not at all (backdrop).
- Calibration files, legends, fonts, page setup and saved graphs of the Windows program are not imported.
- Files before version 2.00 are refused.
