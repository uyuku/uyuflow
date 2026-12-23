# Manual

## Start

Open a sample first: **File > Open sample…**. Run it with `Ctrl+R`, then move the time bar below the map.

A new project asks whether it is a water network (EPANET) or a sewer network (SWMM), for the units, the design basis and
the coordinate system. All can be changed later. A project is an ordinary `.inp` file; data that EPANET and SWMM do not
know, such as unit rates, design basis, coordinate system and lift stations, is kept in comment lines that both programs
ignore.

If the window stays empty or flickers, the graphics driver may be faulty. Start the program with `uyuflow --software`; it then
draws without the graphics card, more slowly. **Help > About uyuflow** names the device in use.

## Window

| Part | Use |
| --- | --- |
| Top | menus, the name of the project, common actions, **Run**, and the buttons of the window |
| Left | all elements, grouped by kind, with a filter |
| Middle | the map, with drawing tools at its edge |
| Right | properties and results of the selection |
| Bottom | chart, table, profile and report |
| Below the map | time of the shown results, and playback |

The top bar is the title bar of the window: drag its free space to move the window, double-click it to maximize. On
macOS the name of the program and the menus are in the menu bar of the system instead.

`Ctrl+1`, `Ctrl+2` and `Ctrl+3` hide and show the panels. **Settings** (`Ctrl+,`) has the four OpenBridge palettes (Day,
Bright, Dusk, Night), the size of all texts and controls, and the density.

## Map

- Wheel: zoom at the pointer. Middle or right button, or space and left button: move the map.
- Click selects. `Ctrl`+click adds or removes. Drag on empty ground draws a frame; the lasso tool takes any outline.
- Drag selected nodes to move them. Lengths follow if **Lengths from the map** is on in the defaults.
- To draw a pipe, choose the tool, click the start node, click bends, click the end node. `Esc` stops.
- The map style button sets which values colour nodes and links, their labels, the legend and the backgrounds: street map,
  backdrop picture, flood surface. **Overview map** shows the whole network in a corner; click or drag it to go elsewhere.

The street map needs the coordinate system of the drawing (**Network > Coordinate system…**). The program never guesses
it silently: it lists the systems in which the network would lie on land, and you choose.

## Work steps

### Generate a network from the street map

**File > Generate from map…** (`Ctrl+Shift+M`). Choose the area by place name or by the visible map, the kinds of streets,
and the terrain data. The result is a proposal of nodes and links along the streets, with ground levels. It is shown
before it replaces the project. Needs the internet.

### Import

DXF, KML/KMZ and GeoPackage through **File > Import**, or by dropping the file on the window. `.inp` and EPANET `.net`
files are opened directly. A DXF file does not say its unit or its position reliably, so both are asked.

### Ground levels

**Network > Get altitudes…** fetches levels for the selection or all nodes, from a service, a GeoTIFF or a CSV file. A list
shows old and new level of every node before anything changes. Levels marked as surveyed are not touched unless you ask.

### Edit values

Click an element and change its values on the right. A name that cannot be used turns red and says why. An empty field means
"not set"; the hint shows what the engine then takes. All windows below work on a copy: nothing changes before
**Apply**, and one `Ctrl+Z` takes it all back.

| Command | Use |
| --- | --- |
| **Edit > Edit selected elements…** | One property of many elements: set, add, multiply. Shows count and range before and after |
| **Edit > Select by value…** | Selects by property or result, for example all pipes above 2 m/s |
| **Network > Analysis options…** | Times, hydraulics, quality, energy, reporting. Says which steps do not fit together |
| **Network > Curves…**, **Patterns…**, **Time series…** | Table and picture side by side. Pattern bars can be dragged |
| **Network > Controls and rules…** | Text with a check of each line and the next possible words. Remarks after `;` are kept |
| **Network > Coordinate system…** | States the system, converts or moves the network. Shows limits and size before it changes anything |
| **Network > Defaults for new elements…** | Diameters, roughness and names of what you draw next |

Changing the flow unit does not convert the numbers of the project. The window says so.

SWMM transects, streets, inlets, LID controls, pollutants, land uses, snow packs, aquifers and climate data have no window
of their own. Their lines in the file are kept as they are.

### Design storm

**Network > Design storm…** (SWMM) builds the rainfall from the statistics of your station for one return period: depths for
several durations, or a formula `i = a / (t + b)^c`. The storm has the entered depth for every duration around its peak
(alternating blocks). It becomes a time series and is assigned to the rain gages that you tick. The program suggests no
rainfall, because it differs from place to place.

### Check

**Analysis > Review network…** (`Ctrl+Shift+K`) finds what the engine would refuse, what it would accept but calculate
wrongly, and drawing mistakes. Where a correction is unambiguous a button makes it; each is one undo step.

### Simulate

`Ctrl+R`. Errors of the engine are shown with their number, the engine's own text and the elements concerned. Results stay
visible after an edit, marked as outdated.

### Read the results

The time bar sets the period for the map and for all views in the lower panel (`Ctrl+3`).

- **Map**: the tab **Map** on the right sets which value colours nodes and links. **Colour the area between the nodes** draws
  contours; the values run straight from node to node, and gaps wider than the longest link stay empty.
- **Chart**: select up to 12 elements; the pin keeps one in the chart. Each quantity has its own plot on a common time axis.
  Click or drag to set the period. **Measured data** loads a CSV file (time, value) and shows mean error, RMSE and Nash-Sutcliffe
  efficiency. The first list also has the whole system, the distribution of a value, energy per pump, and the pump curve with the
  curve of the network and the operating points.
- **Table**: the current period, minimum, maximum and mean over the run, one element over time, or balances. Search for a name or
  a bound, such as `pressure < 20`. Values outside the design basis are marked.
- **Profile**: from the selected links, from a node to the outfall, or between two nodes that you pick on the map. It shows
  water level or head, energy line, highest level of the run, and marks for surcharge, flooding and negative pressure. **Tracks**
  adds other values below, on the same distance axis.
- **Report**: the report of the engine. **Go to** starts with the balance errors; look at these first.

Each view has its own **Export**: SVG, PNG, PDF by printing, CSV and copy. Profiles are kept until the program closes.

### Design basis

**Network > Design criteria…** lists every limit used by checks and designs, with its value and its source. Values come from
İLBANK, Ten States, EN or WHO documents and name the clause. Where a document gives no value, the field is empty and
says so; the program does not fill it in. Your own values are marked as such, need a reason, are saved with the project and
printed in every export.

### Auto-design

`Ctrl+Alt+D`. The design is a proposal beside the project. **Apply** takes over the changes you marked as one undo step.

*Water:* sizes pipes from the diameters of the design basis, separates pressure zones with reducing valves or pumps, places
balancing tanks, and checks fire flow, water age and disinfectant if you ask for it. After you unmark changes, **Check
selection** simulates the rest; it does not repeat the fire flow check. Pump curves can be the duty point,
three points, or real curves of the project.

*Sewers:* sets flow directions by the terrain, then diameters, slopes, levels, manholes and drops, and checks the result
with a full simulation. Where gravity does not work within the limits, the **Decisions** page lists the sewer, the reason
and the ways out: deeper trench, lower outlet, raised ground, another route, drop manholes, or a lift station. The lift
station opens in its own designer with the levels of the design.

### Lift station

**Analysis > Lift station…** designs force main, pumps and wet well together. It asks for what is missing instead of assuming
it, shows pump and system curve, and compares the cost with a deep sewer. **Build station** adds storage node, pumps, check
valve, controls and force main to the model.

### Fire flow and resilience

**Fire flow…** computes for each junction the flow available at the residual pressure, and the element that limits it.
**Resilience…** shows what is delivered when pressure is low, what each broken pipe would cut off, which valves isolate a
break, and the Todini index.

### 2D flood surface

**2D flood surface…** makes a triangle mesh from ground levels, a GeoTIFF or a CSV of points inside an outline, and couples
it to manholes. The water that leaves the manholes in the simulation spreads over it. This is a storage spreading model, not
a solution of the shallow water equations: it shows where water collects, not how fast it flows.

### Costs

**Network > Unit rates…** The program contains no prices. Enter yours with currency and source; items without a rate are
listed as not priced and the total says that it is incomplete.

## Export

| Format | Content |
| --- | --- |
| Map image | the visible map as PNG or SVG |
| DXF drawing | plan with blocks, layers, labels, title block, legend, optional results and quantities |
| KML / KMZ | Google Earth, with results |
| GeoJSON, GeoPackage | GIS, with results |
| CSV | tables of nodes and links |
| WNTR Python script | water networks only |
| AI package | zip with model, checks, results, design basis and quantities as text for a language model. Your files stay on your computer until you hand them over yourself |
| Report as text | report of the engine |

## Shortcuts

`F1` shows all of them.

| Keys | Action | Keys | Action |
| --- | --- | --- | --- |
| `Ctrl+N` | New project | `Ctrl+Shift+K` | Review network |
| `Ctrl+O` | Open | `Ctrl+Alt+D` | Auto-design |
| `Ctrl+S`, `Ctrl+Shift+S` | Save, Save as | `Ctrl+Shift+M` | Generate from map |
| `Ctrl+Z`, `Ctrl+Shift+Z` | Undo, Redo | `Ctrl+Shift+D` | DXF drawing |
| `Ctrl+A`, `Delete` | Select all, Delete | `Ctrl+Shift+E` | AI package |
| `Ctrl+F` | Find | `Ctrl+Shift+C` | Copy map |
| `Ctrl+R`, `F8` | Run, Play | `Ctrl+P` | Print map |
| `Ctrl+0`, `Ctrl++`, `Ctrl+-` | Whole network, zoom in, zoom out | `Esc` | Cancel, close |

On macOS use `Cmd` for `Ctrl`.

## After a crash

The program saves a copy of changed projects every five minutes (**Settings** changes that), in a place of its own. If it did not close properly, it
offers that copy at the next start. Your file is never overwritten without asking.
