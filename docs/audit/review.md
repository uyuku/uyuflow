# Network checks: review, tracing, fire flow, resilience

Swift: `Analysis/NetworkReviewer.swift`, `NetworkTracer.swift`, `FireFlowAnalyzer.swift`, `ResilienceAnalyzer.swift`.
Rust: `crates/uyuflow-core/src/analysis/` (`review/`, `trace.rs`, `fire_flow.rs`, `resilience.rs`, `graph.rs`,
`demand.rs`) and `epanet/engine/session.rs`.

## Defects found in Swift

### NetworkReviewer.swift

| Line | Defect | Rust |
|---|---|---|
| 32 | Random ID per finding | Fixed rule codes `N…` (both), `E…` (EPANET), `S…` (SWMM), one severity each |
| 278–290, 484 | Every valve at a tank or reservoir called "Error 220" | Error 219, for PRV, PSV and FCV only |
| 299, 308 | Any valve next to a pump or another valve called "Error 220 risk" | The solver's own pair rules; checked against the solver |
| 169–176 | Unconnected tank or reservoir is an error | Warning: the solver accepts it |
| 1250–1254 | Snap tolerance 0.5 to 2 map units, whatever the unit | Metres through the coordinate system; without one, 0.5 % of the median drawn length |
| 1263, 1298 | Above 4,000 nodes or 3,000 links the drawing checks are skipped without a word | Grid index, no limit |
| 1289, 1351 | Stops after 50 findings without a word | Complete |
| 461, 618 | Fixed 1.4223 psi per metre; the project's pressure unit is ignored | Conversion of the project's pressure unit |
| 382 | "m/km" shown for US units | ft/kft |
| 325–329, 602 | Findings read from the text of the status report | Warnings of the result, one line per kind with count and first time |
| 522 | "Numerical zero" tolerance decides whether a cut-off node counts | Supply is followed per period; cut-off junctions have their own finding |
| 679–772 | "Fix" that adds artificial `BLEED-` pipes to hide the warning | Not carried over |
| 496, 1582, 1587, 1603 | Special cases by name (`L-`, `C-OUT`, `MH-`) | None |
| 1042–1052 | "Municipal" cover of 1.2 m / 4 ft, compared with the manhole depth | Cover over the crown at both ends against the design basis |
| 1513 | Rim of outfalls invented as invert + 2.5 m | Unknown; listed under "not checked" |
| 1587, 1622, 1629 | Limits loosened by hidden margins (5 % spacing, 15 % slope, 0.05 m cover) | Compared with the limit itself |
| 1613–1614 | Offsets always read as depths | `LINK_OFFSETS ELEVATION` respected |
| 1615 | Slope as drop / length | As SWMM: drop / horizontal length |
| 1650 | `Capacity` (share of the area) used as d/D | Depth / diameter |
| 1672 | "Oversized" below a fixed 0.20 | Dropped: no rule behind it |
| 1186 | "Working minimum Ø300" in the text | Limit and source of the design basis |
| all | Limits shown without source; checks without results or criteria are silent | Source with every limit; `not_checked` list |
| SWMM lists | Outlets and dividers missing from the network | All node and link kinds |

### NetworkTracer.swift

| Line | Defect | Rust |
|---|---|---|
| 245, 250, 280–288 | Pumps and valves have an invented length of 1 | Length 0 |
| 404–411 | Shortest path runs through closed links | Closed links are avoided; if the route needs one it is named |
| 622 | Linear search for the next node: O(n²) | Heap |
| 239 | The initial status counts even when results exist | Status of the period |
| 368–384 | A missing flow silently means "as drawn"; no-flow threshold 1e-6 in any unit | One basis per trace, shown in the result; threshold in L/s |
| 474, 501–503, 559 | Rim of outfalls and diameters (0.3 m, at least 0.05 m) invented | `None` |
| 423, 497–498, 553 | Missing elevation = 0 | Read from the node itself; reservoirs have no ground level |
| 561–587 | Energy line from averaged velocities, sewers only | Per pipe end, EPANET too |
| 269–289 | SWMM outlets and dividers missing | Included |

### FireFlowAnalyzer.swift

| Line | Defect | Rust |
|---|---|---|
| 152, 278 | Fire flow added to the base demand, so pattern and multiplier change it | Own demand category with a constant pattern in a copy of the network |
| 141 | Residual limit 14.0 is taken as psi or m alike | Metric criterion with source, converted; missing means the caller must supply it |
| 142 | Fixed velocity limit 3.0 | Optional, from the design basis or the user |
| 157, 172 | Missing pressure = 0 | Error for the node |
| 162–163 | Failed run stored as −999 | `NotDetermined` with the reason |
| – | Solver warnings and unbalanced runs can pass | Never a pass; noted per node |
| – | With pressure-driven demand the fire flow itself shrinks | Demand-driven during the fire |
| 81, 94, 103 | At most 20 targets, 150 m radius and a 75 % factor without source | Selected or all junctions; flow from the design basis or the user |
| 149 | Unbounded task group | At most 8 solver runs in parallel, cancellable, with progress |
| – | No available flow, no fire duration | Both |
| 240–290 | Pipe enlarging inside the check | Belongs to the auto-designer; not included |

### ResilienceAnalyzer.swift

| Line | Defect | Rust |
|---|---|---|
| 31, 46 | Threshold 20 used as psi or m; fixed 2.30666 ft/psi | Metric limit with source; unit and specific gravity respected |
| 36, 100 | Failed or empty results count as full supply (1.0) | Error |
| 58–66, 94 | Emitter and leakage flow counted as demand | Consumer demand only |
| 80–92 | Only outflowing tanks in the source term | Every source with its sign |
| 99 | Todini index forced into −1…1, 0 when undefined | As computed; `None` with the reason |
| 133 | Required pressure forced to at least 1 | Rejected with an explanation |
| 136 | Failed base run gives an empty list | Error |
| 145 | A closed check valve or controlled pipe opens again | Such links are cut from the copy |
| 150–151 | −999 / 999 for failed scenarios | Error text per scenario |
| 157–170 | Worst pressure of all periods against that of the first | Same periods compared |

Tests in Swift that only check that a list is not empty were not taken over.

## New

- Review: solver errors are announced before the run with an explanation (list under "Tests"); automatic
  corrections that say what they changed; wrong direction of pumps and one-way valves; supply shut off at the start;
  repeated pipes; stale, missing or changed elevations; water age, tank and pump behaviour; continuity errors; reverse
  flow; CSV and Markdown.
- Isolation of a break with usable valves only, affected demand, critical supply path, profiles with energy line.
- Available fire flow by a bounded search on real solver runs; tank limits over the fire duration.
- Pressure-driven supply over time, deficit volumes, break scenarios in parallel, Todini and Prasad–Park indices.
- `HydraulicSession`: repeated solutions without reading the network again.

The findings of the lift station audit join the review in `review/swmm.rs`, function `lift_stations`.

## Tests

`cargo test -p uyuflow-core` on a copy of the main tree with these files and the shared changes: 165 unit and
25 integration tests passed. The 45 tests of `analysis::` include:

- Review, EPANET: 20 broken networks. The solver stops with 202, 203, 204, 205, 206, 207, 215, 219, 220 (two pairs), 222,
  224, 225 (two causes), 226, 227, 230 or 233, and the review announces the same error. Where an automatic correction is
  offered, the corrected network has no error left and the solver runs it.
- Review, SWMM: 17 broken networks with 111, 113, 115, 122, 131, 133, 134, 138, 139, 141 (two causes), 145, 171, 173, 191,
  209 and 211, checked the same way. The corrections of warnings 02 and 03 remove them from the solver's report.
- Tanks that empty, stay full or drift, pumps beyond their curve or idle, continuity errors, lift station findings.
- Pressures only where there is supply; results of another version of the network are refused; water age is "not checked"
  when the simulation is shorter than the limit; flood volume against the water balance; damaged numbers and coordinates.
- 4,900 nodes and 9,662 pipes with one pipe across the whole grid: all 68 crossings found, 76 ms.
- Fire flow: single main against Hazen-Williams (0.2 %). On Net1, Net2, Net3 and the EPANET sample the flow found gives
  the residual pressure in an independent complete run within 0.1 psi or m.
- Pressure-driven supply equals an ordinary run on Net1; index formulas against hand calculation, also with pumps, other
  units, specific gravity and a shifted datum.
- Isolation, supply path and profiles on small networks, Net1 and the sample sewer.

Measured once on a 4,900-node grid (not a test): fire flow for 200 junctions 5.9 s, 200 pipe breaks 4.0 s, with at most
8 parallel runs. Opening such a network takes the solver about 1 s; every parallel run opens it once.

## Not covered

- Review rules without a test of their own: demand shortfall (E410), roughness and diameter plausibility (E211, E212),
  high velocity and head loss (E405, E407; only seen on Net3 and the sample), slow and fast sewers (S504, S505; only seen
  on the sample), conduits without fall (S303), terrain source notes (N302–N304), short links (N206).
- Error 143, 135–137 and 140 of SWMM and the syntax of SWMM control rules are not announced; the solver's own message is
  shown then.
- Limits for roughness, diameter plausibility, tank behaviour and continuity errors are general practice, not clauses of a
  standard. The texts name them without a source.
- Static pressure without flow is not computed; the report says so.
- Flood volumes are estimated from the reporting steps.
- Resilience and fire flow were not compared with another program, only with the solver itself and with hand calculation.
- Jumps of the terrain between neighbouring manholes (Swift 1610) are not reported: no rule gives a limit.
- Enlarging pipes until the fire flow is met belongs to the auto-designer.
