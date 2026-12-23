# Automatic sewer design

Swift: `Analysis/NetworkAutoDesigner.swift` (SWMM part, 1449–2482). Rust: `crates/uyuflow-core/src/design/swmm/`
(`mod` public types, `plan` course of a design, `route`, `ground`, `grade`, `limits`, `manning`, `simulate`, `split`,
`check`, `unresolved`, `diff`).

## Defects found in Swift

| Swift (`NetworkAutoDesigner.swift`) | Defect | Rust |
|---|---|---|
| 1554, 2441–2462 | Duplicate names, self-loops and links with a missing end node deleted without telling | `DesignError::Broken` with the list; nothing is deleted |
| 1555, 2346–2393 | `DM-` chains always merged; restart after every merge, O(n²), at most 100 passes, offsets and other data lost | Ordinary manholes; merged only on request in one pass, each removal listed |
| 1563–1565 | Dynamic wave, 15 s step and minimum slope 0 set without telling | Only the routing is changed, listed as a change; all other options stay |
| 1571, 1615–1633 | Missing ground replaced by invert + depth or a burial of 2.2 m; recorded ground rounded to 1 cm and overwritten | `DesignError::MissingGround` with the list. Rims only on request, with a note. Recorded ground is never written |
| 1592–1605, 1763, 2182 | Names decide: `L-…` gets 150 mm and no manholes, `C-OUT` another slope; every conduit at least 5 m long; all offsets set to 0 | No rule depends on a name, except the optional merging of `DM-…`; lengths stay |
| 1597, 1601, 1943 | Channels, rectangular sections, culverts and pressure pipes sized and graded like round sewers | Only circular gravity conduits; everything else keeps its levels and the sewers fit to it |
| 1638–1688 | Shortest path O(n²); only climbs count, not the fall a sewer needs | Priority queue; missing fall counts; then a local search by excavation (at most 3.1 % above the best of all forests in twelve 3 × 3 grids) |
| 1705–1715 | Offsets and entry/exit losses not swapped when a conduit is reversed; loops not mentioned; unreachable nodes ignored | Swapped; conduits outside the drainage forest are named and start as head reaches; `DesignError::NoRoute` |
| 1476–1506 | Ground fit: 120 sweeps that need not converge, then a forced pass that is no best fit | Exact weighted isotonic regression on the drainage forest |
| 1460–1546, 1720 | Surveyed ground moved like fetched ground, without limit; always on | Off by default; only fetched levels, only within the tolerance, every deviation reported with the cover left on the recorded ground |
| 1763 | Reaches to an outfall never divided | Divided like all others |
| 1776, 1781–1783, 1887 | 2.5 % slope cap, 3.5 m, 15 m, 25 m: no source | Slope limits by diameter and depth limit of the design basis |
| 1793, 1846 | Part length rounded to 0.1 m times the number of parts: total length changed; coordinates rounded to 1 cm | Parts add up to the old length; points lie on the drawn line |
| 1817 | Interpolated ground stored as recorded ground | Stored as design ground with origin "derived" |
| 1865, 1875 | At least 2.0 / 2.5 m of depth: no source | Cover of the design basis, least depth on request |
| 1868–1877 | Pre-set levels of storage units overwritten | Kept |
| 1944 | 0.3 % and 0.5 % least slope: no source | Table of the design basis and the slope for the least velocity |
| 1947–1950 | Outfall lowered without telling | Shown as unresolved with four choices; the plan is not compliant until one is taken |
| 1953–1961 | At the depth limit the sewer became flatter than allowed, down to level | Slope is kept, the real depth is shown and the reach is unresolved |
| 1930–1934, 1963–1971 | Unsolvable reach: three fixed sentences, no position, flow or reason, one entry per conduit | One item per row of reaches with reason, position, flow, `DeepReach`, `Site` and choices that `resolve` carries out |
| 1989–1990 | Manhole depth clipped to the limit: rim below the ground | Depth is ground minus invert |
| 2072–2073, 2081, 2087–2092 | Drop at most 4 m, 0.88·vmax, factor 1.12; what did not fit was left as a too steep pipe | Drop as high as needed within the depth limit, otherwise more manholes; velocity from Manning's formula at the peak flow |
| 2130, 2135 | `capacity` (share of the area) compared with the limit for the depth ratio | Depth ratio |
| 2129–2133 | Peaks only at reporting times | Step peaks of the SWMM report where the inflows upstream can explain them |
| 2148–2151 | Factor 1.35 and at least +15 %; too fast flow answered with a larger pipe; no message at the end of the list | Smallest listed size by Manning at the allowed fullness; too fast flow lowers the slope; `Reason::NoDiameter` |
| 2115–2160 | Smaller pipe after a larger one possible | Never smaller than upstream |
| 2110–2173 | Water level, surcharge and flooding not checked | Checked in every round and in the result |
| 2138–2145 | Second table of rounded unit factors | `FlowUnit` |
| 2158, 2176–2213, 2286 | Sizes lowered for at most 12 conduits, chosen by built-in prices in USD | Every pipe starts from its need; cost only with the unit rates of the project |
| 2164–2172, 2215–2226 | Failed simulation: earlier results or the old network returned as a design | `DesignError::Engine` with the SWMM report |
| 2464–2469 | Node lookup by scanning, O(n²) | Indices |
| – | No check for rainfall or inflow, no cancelling, no progress | `DesignError::NoFlow` says what is missing; `Job` |

## New

- `plan` works on a copy and returns the model, all changes with old and new value and reason, figures before and after,
  every reach, drops, systems, limits with their source, and notes on every assumption.
- `resolve` continues with a decision: deeper trench for given conduits, lower outlet, filled ground, other route,
  additional manholes, lift station (built by `lift_station::apply`; the street between station and discharge point
  drains back to the station, the sewer behind starts again below least cover).
- Other routes are tried out before they are offered. Filling is offered only where one manhole governs the level.
- Drops: energy to be absorbed, power, throw of the free jet, least manhole diameter of the design basis.
- Lift station: without an entered discharge level the highest level that the limits allow at the chosen node is used, for
  any node, and a note says so. The sewer that leads on from there starts lower than the street that drains back, by the
  greatest allowed depth of flow, so that pumped water does not return to the station.
- With a force main in the network the sizes come from a simulation in which the pipes were large enough (up to three
  more runs). Otherwise the pumped water backs up and the backflow would count as a design flow.
- Independent systems can be accepted one by one (`Plan::accept`).
- Storage units, pumps, weirs, channels and kept conduits are fixed points; pumped wells receive sewers above the
  highest start level.
- A design that ran through once is found again: a second run changes nothing.

## Methods

- Partly filled pipes: Manning with constant n; levels in thousandths of a project unit, rounded to the safe side.
- Drop: difference of the energy heads (depth + v²/2g) of uniform flow in the incoming and the outgoing pipe; throw
  v·√(2h/g). No structure type is chosen: no source for limits of the types was available.
- Isotonic regression: Pardalos and Xue, 1999.
- Continuity error above 10 %: SWMM user's manual.

## Tests run

`cargo test -p uyuflow-core`, one processor: the 29 tests of `design::swmm` passed. They read their facts from fresh SWMM
runs or hand calculations: three reaches, steep street with drops, flat street and basin with a lift station, discharge
node other than proposed (no pumped water returns), other route, loops, two outfalls, both offset conventions, US and SI
units, storm runoff, backwater, flooding, missing data, dividing and joining, smoothing, repeated design, showcase sample.

- 5,000 conduits: 3 simulations, 10.9 s in total, 4.0 s for one simulation alone; cancelled in less than half of that.
- Repeated design of three grids with 5,000 conduits: 0 changes each (temporary test, before the last changes to
  networks with a force main).
- Afterwards the whole test suite was run with all parts of the program in place: no failure (see
  [VERIFICATION.md](../VERIFICATION.md)).

## Not covered

- The ground between two manholes is taken as straight; cover and depth are checked at the manholes only.
- Routing is a heuristic: a good forest, not a proven optimum. Larger loops than 3 × 3 were not compared with all forests.
- In looped streets without a force main a head reach starts only 1 mm above the outlet of its manhole. When the water
  stands higher, a part of the flow takes that way (up to 0.4 L/s in the 30 L/s test grid). The simulation and the sizes
  include it, and a note says so.
- Self-cleansing at the peak flow is checked with uniform flow. The simulated velocity can be lower (0.46 instead of
  0.50 m/s in the test) where deeper water downstream slows the flow; a note gives the number of sewers and the lowest value.
- If the engineer enters a discharge level, it is used as it is, also when it makes the sewers behind the station deep.
- Drops: energy by Bernoulli with uniform flow and a free jet; no type of structure, no air demand.
- The storm of the project is used as it is; whether it is the right design storm is not checked.
- Only circular gravity sewers are designed. Hydrogen sulphide, buoyancy, pipe strength and crossings with other
  services are not considered.
- Decisions such as a deeper limit belong to the plan and are not saved in the project file: a new design asks again.
- No measured or published design was available for comparison; the checks are hand calculations and fresh SWMM runs.
