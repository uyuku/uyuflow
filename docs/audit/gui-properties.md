# Properties and network editors

Swift: `Views/BrowserAndInspectorView.swift` (B), `Views/EditorsAndDialogs.swift` (E), `Views/SWMMWorkspaceViews.swift` (S).
Rust: `crates/uyuflow-app/src/properties/` and in `src/dialogs/`: `options/`, `defaults`, `coordinates`, `curves`,
`patterns`, `time_series`, `controls/`, `group_edit`, `query`, `summary`; shared parts `draft`, `book`, `items`, `table`,
`dates`, `attributes`.

## Defects found in Swift

### Properties

| Where | Defect | Now |
|---|---|---|
| B 713–716 | A refused name changes nothing and says nothing | The field turns red with the reason: in use, too long, not allowed characters |
| B 763 | Missing results as `#N/A`, no unit, no minimum or maximum | Value, unit, minimum and maximum with their time, button for the chart; outdated results are marked |
| B 541, 632 | 0 and "not set" are the same (emitter, power) | Optional fields are empty, with the engine's default as hint |
| B 605 | Roughness presets rounded to four digits and the same for every headloss formula | Materials give C, height or n for the formula and units of the project |
| B, junction | One demand and one pattern per junction; the others are lost from sight | All demand categories |
| B, all | No sources, reaction coefficients, leakage, mixing fraction, energy price, overflow, efficiency curve | All fields of the model |
| B, all | Patterns and curves are free text without a check; valve settings without unit | Lists of the existing ones with a link to the editor; unit and label follow the valve type |
| S 2181 | Conduits have only one size, whatever the shape; also for shapes that need three | The sizes the shape uses, with limits |
| S 2273 | Horton values for every infiltration method | The parameters of the chosen method, also where a subcatchment has its own |
| S 2282, 2293 | A missing result is shown as 0 | It is left out |
| S, all | No renaming, few units, only fixed outfalls, only functional storages, nothing for gages, dividers, outlets | All element kinds and types |

### Editors

| Where | Defect | Now |
|---|---|---|
| E 9 ff. | Times are unchecked text; no check of steps that do not fit together | Checked; the effect of report, pattern and hydraulic step on each other is said |
| S 2448 ff. | Options are changed directly, without undo and without cancel | A copy that is applied as one step |
| S 2502 | "10-year storm" for an invented example | Named an example |
| E 1105, 1187 | Values rounded to three or four digits when a pattern or curve is opened and saved | Full precision |
| E 1107, 1189 | New ID = number of patterns + 1 may replace an existing one | First free ID |
| E 1039–1195 | Unreadable values are dropped; OK does nothing when something is wrong; renaming leaves the references behind; no check of the type | Refused with the line; references follow; checks by type, pump curve fit shown |
| E 1195 | Controls are plain text without any check | Checked while typing against the grammar of the engine and the names of the project; next words offered |
| E 841 | "Equal" accepts 1 % or 0.01 without saying so | Relative tolerance of 1e-6, for the single precision of results |
| E 862, 891 | Flow as absolute value, everything else with its sign | Values with their sign, as shown elsewhere |
| E 1001–1010 | SWMM: group edit changes all elements, not the selected ones; three properties | Selected elements only; count and range before and after; every numeric property and choice |
| E 207 ff. | Summary counts only | Totals, position, copy as table |
| E 274 ff. | Map dimensions typed by hand | They follow the network and are converted with it |

## Behaviour worth knowing

- Every field writes through one undo step named after the field. Typing in one field is one step.
- Dialogs work on a copy. When the project is changed elsewhere in the meantime, Apply is off until the present state is
  loaded. Mistakes that were in the file before do not block Apply, new ones do.
- Changing flow units does not convert numbers. The dialog says so.
- Defaults of new elements are stored in the settings record of the `.inp` file, only when they differ from the usual ones.
- Coordinates: nothing is converted without a stated system. Conversion and movement show the limits, the centre and the
  size afterwards before anything changes. The picture below the network follows, but it cannot be turned.
- Rules of SWMM found in the engine and checked here: a rain series may not be used by anything else (error 158), the
  recording interval may not be longer than the spacing of the series, clauses need a line of their own.

## Deviations from OpenBridge

- Text of controls in a monospaced field with line numbers. A faulty line has the warning symbol, an underline and its reason
  below the field, so colour is never the only sign.
- Pattern bars can be dragged. The table beside them does the same by keyboard.
- Facts that cannot be edited stand in the same grid as the fields, without a frame.

## Tests

96 tests belong to the properties and the editors of this page. The whole test suite was run with all parts of the program in
place: no failure (see [VERIFICATION.md](../VERIFICATION.md)).

What the tests do:

- A table of field labels: every field of every element kind is typed into, only its own value in the model changes, and undo
  restores it.
- Refused inputs leave the model unchanged. Renaming updates references and the selection.
- Edited networks are written as `.inp`, read again and run in EPANET and SWMM; so is every cross-section.
- Sentences of controls and rules are given to the checks here and to both engines, which must agree.
- Every dialog is opened and used; a dialog does not overwrite changes made elsewhere.

Pictures looked at: properties of all element kinds, options, defaults, curves, patterns, controls, coordinates, summary, query,
group edit, and the menu of the list, in Day or Night, most in both; time series only in Day. In Bright with large controls:
options, controls, patterns, query and a pump at 100 %; defaults, coordinates, curves, patterns, query, summary, time series and
a conduit at 200 %. Not looked at: Dusk, and group edit in Bright. The small charts were redrawn late; the values that they show
under the pointer were not tried.

## Not covered

- Converting the numbers of a project when its units change.
- Descriptions of SWMM elements (comment lines above an object) are not in the core model.
- Tags of SWMM elements can be edited one by one, not in group edit or queries.
- Editors for SWMM transects, streets, inlets, LID controls, pollutants, land uses, snow packs, aquifers and climate data. Their
  lines are kept as they are; transects and streets can be chosen for a conduit.
- A picture path in the `[BACKDROP]` section of SWMM is not converted with the coordinates.
- The syntax check of SWMM math expressions covers names and brackets, not the order of operators.
