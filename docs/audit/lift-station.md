# Lift station designer

Swift: `SWMM/SWMMLiftStation.swift`. Rust: `crates/uyuflow-core/src/swmm/lift_station/`
(`mod` specification and record, `hydraulics`, `audit`, `build`, `decision`).

## Defects found in Swift

| Swift (`SWMMLiftStation.swift`) | Defect | Rust |
|---|---|---|
| 149–157 | 0.70 m/s cited from EN 16932-2 without a clause | `Source::Missing`: the audit asks for a value |
| 131 | Ten States maximum velocity marked "no source" | From `DesignSettings` (49.1) |
| 1335–1343 | Static lift invert to invert or ground to ground; the water level in the well was ignored | Water level at stop and start depth to the discharge level; both limits are computed. Ground reference stays readable and gives a warning |
| 1274–1316 | First crossing of pump and system curve taken; a pump beyond the end of its curve reported as "no intersection" | Curve must fall strictly, so the crossing is unique; "too little head" and "beyond the curve" are separate results |
| 1183 | No transition between laminar and turbulent friction; viscosity other than the engine's | Same friction formula, transition and viscosity as the SWMM engine |
| 1396–1410 | Starts per hour used the entered volume while the simulated well used the plan area; several duty pumps treated as one | One geometry for both, mismatch reported; cycle computed for staged pumps; alternation optional |
| 381–391 | Curve values rounded to 0.001: steps of 1 L/s in a CMS project | Full precision |
| 1622 | Darcy roughness rounded to 0.001 in: 0.01 mm became 0 and the engine stopped | Full precision |
| 1498–1507 | Second, rounded unit table | `FlowUnit` conversions |
| 1605–1630 | Minor losses not passed to SWMM: simulation and design disagreed | Written as conduit loss coefficient |
| 1593–1601 | All duty pumps merged into one link with a scaled curve | One pump link per duty pump, optional separate start levels |
| 1510, 1894 | Wet well that is a divider or outfall: station built at 0, 0 with invert 0 | Divider converted with its data; outfall refused |
| 1519, 1528 | Rim raised silently when the start level was too high | Error, model unchanged |
| 1520–1552 | Existing storage unit lost its curve, seepage and surcharge depth | Kept; only a given plan area replaces the shape |
| 1483 | Routing changed to dynamic wave without telling | Changed and listed in `Applied::notes` |
| 1554 | Gravity sewer removed without telling | Listed in `Applied::removed` |
| 1567–1605, 1644 | Applying again left the old pump, curve, manifold and main in the model | Replaced under the same names; control rules and tags stay valid |
| 1907 | Name check case-sensitive, SWMM is not | Case-insensitive |
| – | Second link at an outfall (SWMM error 141) not noticed | Refused with a reason |
| 1420–1424 | Missing submergence counted as passed | Asked for |
| 1425 ff. | Missing pump rule counted as failed redundancy | Warning with `Source::Missing` |
| 1924, 1944 | Unreadable station data dropped silently | The `.inp` reader reports it; unknown fields and words no longer make a record unreadable |
| 882 ff. | Trench as length × width × depth, own price fields | Trench rules and prices of `UnitRates` only; no total while a rate is missing |

## New

- Required active volume, wet well fill time, pump-down time, retention in well and force main.
- Shaft and motor power, energy per m³, NPSH check, surge screening (Joukowsky, labelled as screening).
- Chart data for 1…n pumps, both system curves, efficiency, duty and design point, allowed range.
- Checks against the model: start level above the sewer inlet or rim, model edited after the design, sewers that
  still drain the well.
- `verify`: pump starts, running time, peak flow and velocity, overflow volume, balance error from a SWMM run.
- `alternatives`, `suggest`, `compare_costs` for reaches the auto-designer cannot solve. A suggestion fills in only
  what follows from the site, the limits in force or another station of the project.

## Tests run (`cargo test -p uyuflow-core --lib lift_station`: 13 passed)

- Hand calculation of a Hazen-Williams duty point; Darcy-Weisbach against the Moody chart and 64/Re.
- V = Q·T/4 at half the pump flow; two staged pumps against a step-by-step water balance (2 %).
- One station built and simulated with SWMM in LPS, CMS, GPM and CFS, with both friction formulas and both offset
  conventions: peak flow within 2–3 % of the design range, well level within 5 cm, number of starts within 1.5.
- Round trip through `.inp` with a Turkish name; record in the older JSON layout with unknown fields.
- Re-applying, removing, name clashes, nine kinds of impossible input with an unchanged model.
- Power, NPSH and surge by hand; costs by hand; 5000-manhole network.

## Not covered

- No project file with a stored lift station was available; the older record layout was rebuilt from the Swift types.
- Surge is a rigid screening value at the pumps. Valve closure, air valves, vessels and high points of the route are
  not modelled.
- Pump curves are computed at full speed: no variable speed drives.
- Buoyancy, structure, ventilation and hydrogen sulphide are not designed; only times are reported.
- Roughness values of `MATERIALS` are customary textbook values without a cited source and are only offered for selection.
- Prices for energy do not exist in `UnitRates`; the cost comparison covers construction only and says so.
