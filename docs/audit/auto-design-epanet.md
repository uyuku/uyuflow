# Automatic design of water supply networks

Swift: `EPANETCore/Analysis/NetworkAutoDesigner.swift` (EPANET part), `NetworkReviewer.swift` (bleed pipes), application in
`EPANETMac/AppState.swift`. Rust: `crates/uyuflow-core/src/design/epanet/` (`mod` options and plan, `basis` limits, sizes
and units, `sizing`, `linear` equation solver, `zones` valves, pumps and tanks, `layout` stations and their removal,
`assess` figures and checks, `changes` preview and partial application).

## Defects found in Swift

| Swift (`NetworkAutoDesigner.swift`) | Defect | Rust |
|---|---|---|
| 209–228 | Price table in USD built into the code, interpolated between sizes | `UnitRates` of the project only. Without rates sizes are compared by pipe volume and the cost is empty; sizes without a rate are left out and named |
| 648, 1356–1376 | Duplicate IDs and self-loops removed from the input without telling | Errors of `review` stop the design with the element and the finding |
| 659–674 | Second, rounded table of unit factors | `FlowUnit`, `PressureUnit`; US and SI projects give the same sizes (tested) |
| 693, 721, 830, 1031, 1176 | Pipes treated differently by name (`L-`, `P-SRC`, `P-PRV-`) or by the word "lateral" | No meaning in names. Own objects carry the tag `uyuflow-design`; pipes can be locked by ID |
| 703–705 | Roughness of every pipe overwritten by a material table | Kept by default; the material of the design basis is an option, and each change is listed |
| 713–766 | Pipes stepped up by velocity and head loss, or down for low velocity, in at most six rounds; pressure plays no part. When the solver fails the loop ends without a message | Search on solver runs: smallest sizes for the flow, enlarged where pressure gains most per price, then reduced while every limit holds |
| 778–806 | Water level of the reservoir changed when it is called `R-SRC` | Sources are never changed; missing head is reported with its amount and flow |
| 858–868 | Pump flow from base demand × 1.15 without patterns, at least 5 L/s; head for 10 m above the minimum, held between 12 and 65 m | Highest flow of the simulation and the head that the consumers miss, adjusted on solver runs |
| 865, 873–933 | Pumps in up to four border pipes; further connections stay open, so water can run back | One pumping station per area, all other connections shut |
| 943–949 | Station accepted when the lowest pressure rises by 2 m and the suction side stays above -0.5 | Accepted only when no consumer loses supply in any hour and consumers outside do not fall more than 3 m below the minimum; the final run decides on compliance |
| 957–970 | Tank `T-HILL-1` with a fixed ID, a diameter of 12 m and fixed levels | Volume by the mass curve of the area's demand, optional fire reserve, bottom height from the pressures, free ID |
| 1036–1050, 1072 | Valves only on pipes that cross mainly inwards, at most 12 at a time; the rest stayed open as bypass | Every connection of the zone is fed through a valve or shut; the test looks for a way round |
| 884–891, 1088–1111 | Coordinates, elevations and lengths rounded, elevation interpolated without telling | Lengths add up to the original. Elevation is interpolated only when the station must stand along the pipe, listed as assumption |
| 1105 | Valve setting at least 10 m whatever the limits | Setting from highest pressure, required pressure and valve limit of the design basis |
| 1153–1154 | Zone accepted when the lowest pressure is above 0 and the highest is not worse | See above; otherwise the zone is taken back and the reason reported |
| 1173–1188 | Cost step: 16 pipes, one size each, only savings above 100 USD | All pipes, repeated until no pipe can be smaller |
| 1207–1218 | When the final run failed, the input (without the removed duplicates) was returned with all counters at 0; nothing in the result says so | A failed run is an error with the solver's message; limits that cannot be met give the best design with `compliant() == false` |
| 1378–1440 | Earlier objects found by the word "auto-placed" in the description; joined pipes rounded to 0.1 and given the larger diameter | By tag; original ends, lengths and vertices come back; a second design changes nothing (tested) |
| 1262–1303 | Leftover pressure violations were listed, but for all nodes alike, and velocity and head loss were not | Pressure at consumers, highest pressure at all junctions, velocity, head loss, supply in each hour, demand delivered, energy, age, residual, fire flow |
| – | No preview of single changes, no locking, no cancel, no progress | `Plan` with reasons and groups, `locked`, `Job` |
| `NetworkReviewer.swift` 677–799 | Pipes `BLEED-…` of 10 km and 1 mm around closed valves | Closed valves stay closed |
| `AppState.swift` 1023–1055 | Result replaced the network at once (with undo) and was shown as a summary text | The input is never touched; `apply_selected` returns a new network |

## New

- `Plan`: designed network, changes with old and new value and reason, groups of changes that depend on each other,
  figures before and after, problems with elements and advice, zones, pump duties, limits with source, assumptions, topics
  not checked. CSV and Markdown.
- `apply_selected` refuses a split group and a network that was edited after the design; `evaluate` judges a partial
  application.
- Pumps: duty point, three-point curve by ratios, or curves offered by the user; parallel and standby pumps. The station is
  moved up the pipe where the pressure behind it would otherwise be too high.
- High places enclosed by a low zone keep a main at the higher pressure; the junctions along it are reported.
- Fires at chosen junctions are extra conditions for the sizes. Impossible ones are reported and do not inflate the pipes.

## Method

Limits and sizes come from the design basis or from options. A trial changes diameters inside an open solver session.
Networks up to 12,000 pipes times time steps are judged over the whole simulation in every trial, larger ones for the
governing hours, with a check of the whole simulation after each round. The effect of a pipe on the pressures comes from the
linearised network equations (one sparse solution for all pipes). Small networks also start from the largest sizes and exchange
sizes between pipes, with a fixed sequence of random numbers, so results are repeatable. The method finds good designs, not
proven optima. All figures come from a run of the final network with the project's own options.

## Tests run

`cargo test -p uyuflow-core --lib design::epanet` on one processor: 22 passed, 0 failed, 137 s. Results are checked on a new
run of the solver, not on figures of the design. The part about three-point curves was added to the pump test afterwards; that
test was run again alone and passed.

- Branched network against a hand calculation; the two-loop benchmark of Alperovits and Shamir: 420,000 against 419,000 as
  the best known cost.
- Steep street: closed zones behind reducing valves, no way round them, no consumer without water. A hill inside a low ring:
  the hill is supplied, at most 5 junctions stay above the limit, each named in the problems, and the result is not compliant.
- Missing head with and without permission for pumps, all three kinds of pump curves, parallel and standby pumps, balancing
  tank, fires that can and cannot be met, locked pipes, each group of changes applied alone, controls on a designed pump,
  Turkish and long names, unusable input, water age and residual with and without a limit.
- A second design changes nothing: slope, hill with pumps, with tank, loops, Net1, Net2, Net3 and the showcase.
- The same network in LPS and GPM gives the same pipes and zones.
- 4,902 pipes over 24 hours: 25 s on one processor in the test profile; three zones, all limits held. Cancelling is
  measured in work: less than 5 % more progress.
- Net1, Net2 and Net3 stay valid but do not comply: areas with high pressure cannot be put behind a valve, because a tank is
  filled through them or others would lose their supply, and two consumers of Net2 stay below the lowest pressure. The report
  names each. Velocity and head loss hold in all three. The showcase complies without new valves or pumps.

Afterwards the whole test suite was run with all parts of the program in place: no failure (see
[VERIFICATION.md](../VERIFICATION.md)).

## Not covered

- No proof of the lowest cost. The search is good on the benchmark and only plausible on large networks.
- No timing of a release build. No network above 5,000 pipes was tried.
- Balancing tanks get no level controls for the pumps, and valves no choice of size apart from the diameter of the pipe.
- Water hammer, valve cavitation, pump suction limits (NPSH) and staged construction are not judged.
- Pumps are set for pipes at their final size; a later change of pipes needs a new design.
- `evaluate` does not repeat the fire flow check. Fires are checked only in `plan`.
- `elevation_metadata.derived_data_status` is not set by the design.
