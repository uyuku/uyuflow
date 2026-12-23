# Results views

Swift: `EPANETMac/Views/ReportAndChartsViews.swift` (R), `EPANETMac/Views/SWMMMultiTrackProfileView.swift` (P),
`EPANETCore/Analysis/NetworkTracer.swift` (N), `EPANETCore/SWMM/SWMMEngine.swift` (E).
Rust: `crates/uyuflow-app/src/results/`.

## Defects found in Swift

| Swift | Defect | Rust |
|---|---|---|
| E 126; R 946, 1205 | SWMM time is `period × report step`; the first period lies one step after the start, so every value was shown one step early | `data::Clock` with the times of the engine, as clock or elapsed time (`data.rs`) |
| R 1104, 1385–1410, 1539–1555, 1565–1649; P 145–210 | A missing value was shown and exported as 0 | "–" on screen, an empty cell in files, a gap in the line |
| R 1413 | Every SWMM link "Active" | Status and setting only where the engine gives them |
| R 1405–1406 | Length and diameter searched in a list for each row (n²) | Columns built once per model and kept |
| R 1324 | "Export CSV" of the table exported another table | Exports the rows, columns, order and filter on screen |
| R 17, 40 | Failed saves ignored | Message with the reason |
| R 661, 884, 985 | Without a selection the first three elements were drawn | Follows the selection and says what to select |
| R 1084–1110, 1560–1655 | Units and inputs taken from the edited model, not from the one that was simulated | Units, inputs and limits of the simulated snapshot |
| R 1110–1130 | System flow ignored negative junction demand (sources) and the flow into tanks | Supply, consumption and flow into tanks, which add up; stored volume as a second plot |
| R 850–855 | Median and "percent less than" wrong for even counts and equal values: the lowest value got 0 % | Share of elements, or of length, with a value up to x |
| R 192, 221 | Cost without a remark on currency, 0.00 when no price is set | Unit "per day", "–" and a note without a price; demand charge as a note |
| R 886–912, 1100 | "Profile plot" joined nodes in the order of the list, evenly spaced | Only real paths with distances |
| N 401, 406–411, 445–461 | Pumps, valves, orifices and weirs added 1.0 to the distance and at least 0.01 per pipe | Distance is the sum of the conduit lengths; other links have no length and are drawn as a short gap with a symbol |
| N 443–462 | Outlets missing from the path search | All kinds of links |
| N 465–478 | Flow dividers missing from the levels: invert 0 | All kinds of nodes |
| N 418 | Reservoir head drawn as ground | A reservoir has a water level and no pipe elevation |
| N 505–509 | Offsets always read as a depth; wrong for projects with `LINK_OFFSETS ELEVATION` | Both conventions |
| N 501–503, 559; P 354, 366 | Pipe size 0.3, at least 0.05 and ground "invert + 2" or "+ 0.5" made up | Unknown levels are left out of the drawing and the table |
| N 519, 545; P 189; R 1422, 1442 | "Fullness (d/D)" was the capacity, a share of the area | d/D and capacity are separate tracks and columns, each with its own meaning |
| N 562–565 | Energy line from the mean of neighbouring velocities at a node | v²/2g per conduit, a step at the manhole |
| N 570 | Flooded when the level is above the ground, also under a closed cover (surcharge depth) and at outfalls | Flooding of the engine, or water above the rim where nothing holds it back; closed manholes count as surcharged |
| P 169–182 | Sign of the flow not adapted when the path runs against the link; velocity without sign | Positive in the direction of the path, explained at the plot |
| P 372–386 | Water drawn as one area from node to node, across pipe walls and soil | Water inside pipes and shafts only; the level above the crown is a line |
| P 398 | Manholes 4–8 pixels wide | Real width to scale (storage: from its area), at least visible |
| P 333–345 | Axis marks at uneven numbers | Steps of 1, 2 or 5 |
| R 24–40 | PNG only | SVG, PNG, print or PDF, CSV and copy |
| R 661–700 | Pickers with every element of the network | Selection on the map, picking on the map, search |

## New

- Contour plots (R 258–430) are a layer of the map (`canvas/contour.rs`). Swift interpolated by inverse distance, which makes
  rings around nodes and values outside the network. Now the values run straight between neighbouring nodes.
- **Chart**: up to 12 elements, pinned ones stay; one plot per quantity on one time axis; click or drag sets the period;
  min, max and mean with their times; measured data from CSV with mean error, RMSE and Nash-Sutcliffe; system plots;
  distribution; pump curve with network curve, operating points and efficiency; energy per pump.
- **Table**: current period, statistics over the run, one element over time, balances; sorting, columns, search with
  bounds ("pressure < 20"), limits from the design basis marked with colour and arrow; selection shared with the map.
- **Profile**: from selected links, from a node to the outfall or between two picked nodes; several paths; table band;
  highest level of the run; surcharge, flooding and negative pressure marked with sign and text; tracks for every
  computed quantity on the same axis.
- **Report**: headings to jump to, balance errors first.
- The network curve of a pump comes from extra runs of the engine at the chosen time, in the background and with a
  Cancel button. Without a tank or reservoir on one side the view explains why there is no curve.

## Deviations from OpenBridge

- Tab icons for chart, profile and report are chosen for being clear at first sight; they are hidden in a narrow panel.
- Legends and tables use text colours only; the colour is in the line sample. Beyond six lines a dash pattern repeats
  the colours.
- Charts are painted directly instead of with `egui_plot`, which gives steps, bars, limits, the time marker and the same
  picture on screen and in the file.

## Tests run (`cargo test --workspace -- results:: dialogs::`)

All 68 tests of `results::` pass.

- Values of charts and tables equal those of the engine for the EPANET and SWMM showcase; head − elevation = pressure;
  level at a manhole = invert + depth; v²/2g by hand; distance = sum of lengths; path in a network with a branch.
- Supply = consumption + flow into tanks; change of stored volume = net flow; SWMM inflow = outflow + flooding + storage
  change within the balance error of the engine; balances and full pipe flow against the report.
- Operating points lie on the pump curve; the network curve passes through the operating point; efficiency and power
  against the energy account of the engine.
- Water above a closed manhole is surcharge, not flooding.
- Each view opened, clicked and resized in Day and Night, some in Dusk and Bright, at 100 % and 200 %; exported SVG read
  back.
- Speed (debug build): table with 5,000 elements × 200 periods 0.5 s for all steps of the test; 150 nodes × 200 periods
  of a profile 16 ms; system plots and 20 distributions of 5,000 elements 62 ms.

## Not covered

- The 2D water surface (P 437–457) is not drawn in the profile.
- Stored profiles last until the program closes; the project file has no field for them.
- The command "Results as CSV…" opens the export dialog for whole networks (`dialogs/export.rs`); the table on screen is
  exported from its own Export menu.
- The network curve of a pump is not offered when other pumps or valves change their state in the extra runs.
- Where the level in a pipe differs from the levels at its ends, the drawing uses the mean pipe depth of the engine.
