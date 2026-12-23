# DXF drawing and AI package

Swift: `EPANETCore/Geo/DXFExporter.swift`, `EPANETCore/Export/AIExportPackager.swift`, options of
`EPANETMac/Views/DXFExportSheet.swift` and `AIExportSheet.swift`. Rust: `crates/uyuflow-core/src/export/dxf/` and
`crates/uyuflow-core/src/export/ai_package/`.

## Defects found in Swift

### Drawing (`DXFExporter.swift`)

| Swift | Defect | Rust |
|---|---|---|
| 1060–1251 | Declared as AC1015 but without handles, subclass markers, BLOCK_RECORD, BLOCKS and OBJECTS | Complete AC1015 file, checked by an independent reader |
| 1101 | No `$DWGCODEPAGE`, UTF-8 text: Turkish letters break in an R2000 file | ANSI_1254 text, `\U+XXXX` for other characters |
| 1083 | Coordinates rounded to four decimals, which is 11 m for longitude/latitude | Full precision |
| 1102, 453, 930, 1026 | Always "metres", "UTM", E/N and "SCALE 1:1 (METERS)", whatever the project uses | Coordinate system and map unit are named, or "NOT SET"; no unit is claimed then |
| 13–15, 703–745 | Hydrants, valves and house connections are invented by default and counted in the quantities as if they were in the model | Off by default, on own layers, marked as proposals, listed apart, never in the quantities |
| 747–771 | Hydrant spacing by straight-line distance to earlier hydrants; no reach is guaranteed | Every point of the chosen mains has a hydrant within the given reach (straight line) |
| 672, 710, 722 | Every building against every pipe segment, every hydrant against every other | Hash grid |
| 681–690 | House connection starts at the centre of the building and crosses it | Starts at the wall |
| 341, 537 | Text height from the extent of the map, forced between 0.85 and 1.8 units | Paper millimetres and plot scale |
| 373, 576 | Labels only from 22 m pipe length, no check for overlap | Labels are placed without overlap; the number left out is written in the drawing |
| 1242 | Texts at −90° read downwards | Always readable from below or from the right |
| 393–409 | Pumps and valves drawn straight; their vertices are ignored | Drawn along their vertices |
| 603–625 | Pumps, orifices, weirs, outlets, dividers and rain gages of a sewer network are never drawn | All kinds are drawn |
| 615, 620 | Outfalls on layer RESERVOIRS, storage units on layer TANKS | Own layers |
| 234, 494 | Non-circular sewers labelled as DN of their height | Shape with width × height |
| 174, 234 | Lengths grouped by rounded DN, no material | `export::boq`, unpriced lines say "not priced" |
| 289 | Pressure unit fixed to m or psi | Pressure unit of the project |
| 383, 586 | Flow without direction | Arrow in the direction of flow |
| 953 | Date of the clock | Date is an option |
| 959 | "uyuflow CAD Export" entered as engineer | Field stays empty |
| 828 | Extent 0 to 100 when nothing has coordinates | Error, and elements without a position are counted in a note |

### AI package (`AIExportPackager.swift`)

| Swift | Defect | Rust |
|---|---|---|
| 535, 597 | Table header without units | Unit in every header |
| 692 | Area, imperviousness and width of subcatchments in the columns Length, Diameter and Roughness | Own columns |
| 652 | Outfalls: peak flooding in the column of the shown period | Every value in its own column |
| 586, 689 | Pump rows shifted; curve name in a number column | Rows are built by column |
| 596–696 | Orifices, weirs, outlets, dividers missing | All nodes, links and subcatchments |
| 562–692 | Names with commas or quotes break the table | Quoted |
| 663–665 | Missing node counted as invert 0; `LINK_OFFSETS ELEVATION` ignored | Absolute levels from the shared sewer geometry; unknown stays empty |
| 554–557, 639–646 | Peaks start at 0, so a missing result reads as 0 | "not computed" |
| 241, 515 | "Vmax 0.00" and empty violation lists without a simulation | `null` and "not evaluated" with the reason |
| 366–388, 428–460 | Extremes without element and time | Element and time for each |
| 720, 860 | Costs in "$" from a fixed price list | Only the project's own rates and currency |
| 246–252 | The prompt lists files that were switched off | Lists what is in the package |
| 70, 145, 1039 | Time of the clock: no two packages are equal | Time is an argument; same input gives the same bytes |
| 112, 187 | A failed JSON file is left out silently | Error |
| 1045 | Data never derived is reported as "recomputed" now | "not applicable" |
| 106, 181, 725, 865 | The whole export fails when a logged change differs from the model | The log is written as given, with a remark that later edits are not in it |
| 725–776 | Diameters rounded to whole inches | Not rounded |
| whole file | Folder names (user name) and keys in titles, options or file references are passed on | Removed, also inside the encoded project settings of the `.inp` |
| 256 | Tells the AI that the network lies on "Apple Maps" | Coordinate system of the project |
| 1089–1165 | Own ZIP writer, stored without compression | `zip` crate |

Swift tests: `EPANETCoreTests.swift` 666–719 and `Section18Tests.swift` 77–260 mostly search for words in the output.
Their intent is kept with values taken from the model and the results.

## New

- Drawing: blocks with attributes and data for every node and device, layers by diameter, plot scale chosen for the
  smallest suitable sheet, legend, title block, notes, result colours, coordinate grid, north arrow, conversion to another
  coordinate system, note for schematic maps with their length ratio, warning for results that do not match the model.
- AI package: table of all checks with limit, source, worst value, element and time; values per reporting period;
  questions to the engineer for missing input; lift stations; findings of the network review and a design log as
  parameters.
- Sewers: flooding of all nodes stands beside the part that is lost for good. With ponding the engine reports a loss of 0
  while manholes flood.

## Tests run

`cargo test -p uyuflow-core --lib export::dxf` (14 tests, 1 more writes samples on request):

- Every element of Net1, Net3 and both Showcase files is drawn once; handles are unique; every layer, block, style and
  line type that is used is defined; coordinates and Turkish names are read back unchanged.
- No text overlaps another or stands on its head, in all four samples with all labels.
- Text height at 1:1000 and 1:500, statements on the coordinate system, unpriced and priced quantities, result colours
  with their printed limits, flow arrows against the drawn direction, elements without coordinates, empty network,
  cancelling, invalid options.
- Proposals: every point of the mains is within reach of a hydrant; the quantities do not change.
- 5,184 junctions with labels: limit of 10 s.

`cargo test -p uyuflow-core --lib export::ai_package` (16 tests, 1 more writes samples on request):

- Pressures, depths, velocities, violations and extremes of both Showcase files compared with the results, with element
  and time; flooding with ponding.
- Slope, cover, depth and diameter of a small sewer calculated by hand; US units.
- No simulation, failed simulation, results of an earlier state: "not computed" and `null`, never 0.
- Folder names, a user name, a map key and a password in nine places: none is left in any file, and the encoded project
  settings are read back without them. A network without private data is packed unchanged.
- Same input gives the same bytes; findings and design log as given, switched-off files, empty network, cancelling,
  5,000 pipes.

The whole test suite was run with all parts of the program in place: no failure (see [VERIFICATION.md](../VERIFICATION.md)).

Outside the test suite, with `ezdxf` 1.4.5 (Python): `audit()` of nine drawings (four samples with and without results, one
with proposals) reports 0 errors and 0 repairs, also when read in recovery mode. Five of them were drawn as pictures and
looked at: texts, legend, notes and quantities are readable, upright and do not overlap. The texts of both sample packages
were read through once.

## Not covered

- Not opened in AutoCAD, BricsCAD, QGIS or LibreCAD. The files were checked with `ezdxf` only.
- No longitudinal profiles; the Swift program has none in the drawing either.
- One model space drawing; no paper space layout, no surface mesh.
- Networks with schematic maps get large sheets when the scale is chosen automatically.
- Label texts are measured with the widths of Arial. With another font in the CAD program they may touch.
- Fire flow, static pressure without demand and pipe cover of water networks are not computed for the package; it says so.
- Keys are recognised by their form (known prefixes, `key=`, `token=`, `password:` and similar). A secret in free text
  without such a sign is not found.
- The design log is not compared with the network; it is kept as text.
- Personal names that the user typed as project name, title or remark stay in the package.
- No language model was asked to use the package.
