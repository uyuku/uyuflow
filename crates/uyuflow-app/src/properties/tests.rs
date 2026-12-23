//! Every field of the inspector, driven like a user would.

use std::sync::Arc;

use egui::{Key, Role};
use egui_kittest::kittest::Queryable;
use openbridge_egui::Scheme;
use uyuflow_core::epanet::inp as ep_inp;
use uyuflow_core::epanet::model::*;
use uyuflow_core::geometry::Point2;
use uyuflow_core::swmm::inp as sw_inp;
use uyuflow_core::swmm::model::*;

use super::sections;
use crate::document::{Document, Model};
use crate::element::{Element, Kind};
use crate::prefs::Prefs;
use crate::ui_tests::{Window, sample, shot, window};

/// One of each kind of element, small enough to read.
pub const EPANET: &str = "\
[JUNCTIONS]
J1 10 5 P1
J2 12 3
J3 11 0
J4 9 1
[RESERVOIRS]
R1 50
[TANKS]
T1 40 3 1 6 12 0
[PIPES]
A1 R1 J1 100 200 130 0 Open
A2 J1 J2 250 150 120 0.5 Open
A3 J3 T1 300 150 120 0 Open
A4 J2 J4 120 100 120 0 Open
A5 J4 J3 120 100 120 0 Open
[PUMPS]
U1 J2 J3 HEAD H1
[VALVES]
V1 J2 J3 150 PRV 30 0
[PATTERNS]
P1 1 1.2 0.8
P2 1 2
[CURVES]
;PUMP:
H1 20 40
;EFFICIENCY:
E1 10 60
E1 30 75
;VOLUME:
T9 0 0
T9 10 1200
;HEADLOSS:
G1 0 0
G1 50 8
;VALVE:
C1 0 0
C1 100 100
[OPTIONS]
UNITS LPS
HEADLOSS H-W
PATTERN P1
[TIMES]
DURATION 6:00
[COORDINATES]
R1 0 0
J1 100 0
J2 350 0
J3 400 100
J4 350 100
T1 700 100
[VERTICES]
A2 200 40
[LABELS]
50 50 \"Water works\"
[END]
";

pub const SWMM: &str = "\
[OPTIONS]
FLOW_UNITS LPS
INFILTRATION HORTON
FLOW_ROUTING KINWAVE
START_DATE 01/01/2026
START_TIME 00:00
REPORT_START_DATE 01/01/2026
REPORT_START_TIME 00:00
END_DATE 01/01/2026
END_TIME 03:00
REPORT_STEP 0:05:00
WET_STEP 0:05:00
DRY_STEP 1:00:00
ROUTING_STEP 15
[RAINGAGES]
G1 INTENSITY 0:15 1 TIMESERIES STORM
[SUBCATCHMENTS]
S1 G1 M1 2 40 100 1 0
[SUBAREAS]
S1 0.012 0.15 1.5 5 25 OUTLET
[INFILTRATION]
S1 75 10 4 7 0
[JUNCTIONS]
M1 100 3 0 0 0
M2 99 3 0 0 0
M3 98.5 3 0 0 0
M4 98 3 0 0 0
[OUTFALLS]
O1 95 FREE NO
O2 95 FREE NO
[STORAGE]
B1 97 4 0 FUNCTIONAL 0 0 500
[DIVIDERS]
D1 99.5 L2 CUTOFF 10 3 0 0 0
[CONDUITS]
L1 M1 D1 100 0.013 0 0 0 0
L2 D1 M2 80 0.013 0 0 0 0
L3 D1 M3 120 0.013 0 0 0 0
L4 M3 B1 90 0.013 0 0 0 0
L5 M2 O2 90 0.013 0 0 0 0
L6 M4 O1 90 0.013 0 0 0 0
[PUMPS]
Q1 B1 M4 PC1 ON 0 0
[ORIFICES]
F1 B1 M4 SIDE 0.5 0.65 NO 0
[WEIRS]
W1 B1 M4 TRANSVERSE 3 1.84 NO 0 0 YES
[OUTLETS]
Y1 B1 M4 0 FUNCTIONAL/DEPTH 10 0.5 NO
[XSECTIONS]
L1 CIRCULAR 0.4 0 0 0 1
L2 CIRCULAR 0.4 0 0 0 1
L3 CIRCULAR 0.4 0 0 0 1
L4 CIRCULAR 0.5 0 0 0 1
L5 CIRCULAR 0.5 0 0 0 1
L6 CIRCULAR 0.5 0 0 0 1
F1 CIRCULAR 0.2 0 0 0
W1 RECT_OPEN 1 2 0 0
[CURVES]
PC1 PUMP4 0 0
PC1 3 40
ST1 STORAGE 0 100
ST1 4 600
TD1 TIDAL 0 95
TD1 23 96
[TIMESERIES]
STORM 0:00 10
STORM 0:15 40
STORM 0:30 0
LEVEL 0:00 95.5
LEVEL 3:00 96
[PATTERNS]
DAY HOURLY 1 1 1 1 1 1 2 2 2 1 1 1 1 1 1 1 1 1 1 1 1 1 1 1
WEEK DAILY 1 1 1 1 1 2 2
[DWF]
M3 FLOW 2 DAY
[COORDINATES]
M1 0 0
D1 100 0
M2 180 0
M3 100 -120
B1 190 -120
M4 260 -120
O1 350 -120
O2 270 0
[POLYGONS]
S1 -100 -50
S1 0 -50
S1 0 50
S1 -100 50
[SYMBOLS]
G1 -150 50
[END]
";

/// All groups are opened, so that every field can be reached.
const GROUPS: [&str; 13] = [
    "Emitter", "Water quality", "Mixing and reaction", "Leakage", "Reaction", "Energy", "Ground surface", "Inflows",
    "Evaporation and seepage", "Flow limits", "Losses", "Culvert", "Curbs and snow",
];

/// Lengths are not taken from the map here, so that moving a node changes nothing else.
pub fn open(text: &str) -> Window {
    let mut w = window(Prefs::default(), [1360.0, 1000.0]);
    let doc = Document::from_bytes(text.as_bytes()).unwrap();
    assert!(doc.issues.is_empty(), "{:?}", doc.issues);
    let mut model = doc.model().clone();
    match &mut model {
        Model::Epanet(m) => Arc::make_mut(m).defaults.auto_length = false,
        Model::Swmm(m) => Arc::make_mut(m).defaults.auto_length = false,
    }
    w.state_mut().state.set_document(Document::new(model));
    let ctx = w.ctx.clone();
    GROUPS.iter().for_each(|t| ctx.data_mut(|d| _ = d.insert_temp(egui::Id::unique(("group", *t)), true)));
    w.run_steps(3);
    w
}

pub fn select(w: &mut Window, e: &Element) {
    w.state_mut().state.doc.select_only(e.clone());
    w.run_steps(3);
}

/// Types into the `nth` field with this label and leaves it with Enter.
pub fn type_into(w: &mut Window, label: &str, nth: usize, text: &str) {
    let find = |w: &Window| {
        let all: Vec<_> = w.query_all_by_role_and_label(Role::TextInput, label).collect();
        assert!(all.len() > nth, "no field \"{label}\" #{nth}");
        all[nth].scroll_to_me();
        all[nth].focus();
    };
    find(w);
    w.run_steps(3);
    w.key_press_modifiers(egui::Modifiers::COMMAND, Key::A);
    if text.is_empty() {
        w.key_press(Key::Delete);
    } else {
        w.event(egui::Event::Text(text.to_owned()));
    }
    w.run_steps(2);
    w.key_press(Key::Enter);
    w.run_steps(3);
}

/// The `nth` widget with a label, or the last one.
fn node<'t>(w: &'t Window, role: Option<Role>, label: &'t str, nth: Option<usize>) -> egui_kittest::Node<'t> {
    let all: Vec<_> = match role {
        Some(role) => w.query_all_by_role_and_label(role, label).collect(),
        None => w.query_all_by_label(label).collect(),
    };
    let at = nth.unwrap_or(all.len().wrapping_sub(1));
    all.into_iter().nth(at).unwrap_or_else(|| panic!("no {role:?} \"{label}\" at {nth:?}"))
}

/// Clicks with the mouse, after scrolling to the place.
fn click(w: &mut Window, role: Option<Role>, label: &str, nth: Option<usize>) {
    node(w, role, label, nth).scroll_to_me();
    w.run_steps(3);
    node(w, role, label, nth).click();
    w.run_steps(4);
}

/// Opens the `nth` list with this label and clicks an entry.
pub fn choose(w: &mut Window, label: &str, nth: usize, entry: &str) {
    click(w, Some(Role::ComboBox), label, Some(nth));
    click(w, None, entry, None);
}

pub fn press(w: &mut Window, label: &str) {
    click(w, None, label, None);
}

/// What a user does with a row.
enum Do {
    Type(&'static str),
    TypeNth(usize, &'static str),
    Pick(&'static str),
    PickNth(usize, &'static str),
    Click,
}
use Do::*;

fn act(w: &mut Window, label: &str, what: &Do) {
    match what {
        Type(t) => type_into(w, label, 0, t),
        TypeNth(n, t) => type_into(w, label, *n, t),
        Pick(t) => choose(w, label, 0, t),
        PickNth(n, t) => choose(w, label, *n, t),
        Click => press(w, label),
    }
}

type EpanetCase = (Kind, &'static str, &'static str, Do, fn(&mut EpanetModel));

/// Row, action and the only change it may make.
fn epanet_cases() -> Vec<EpanetCase> {
    use Kind::*;
    fn j(m: &mut EpanetModel) -> &mut uyuflow_core::epanet::model::Junction {
        m.junction_mut("J1").unwrap()
    }
    fn a(m: &mut EpanetModel) -> &mut uyuflow_core::epanet::model::Pipe {
        m.pipe_mut("A2").unwrap()
    }
    fn u(m: &mut EpanetModel) -> &mut uyuflow_core::epanet::model::Pump {
        m.pump_mut("U1").unwrap()
    }
    fn v(m: &mut EpanetModel) -> &mut uyuflow_core::epanet::model::Valve {
        m.valve_mut("V1").unwrap()
    }
    fn t(m: &mut EpanetModel) -> &mut uyuflow_core::epanet::model::Tank {
        m.tank_mut("T1").unwrap()
    }
    fn r(m: &mut EpanetModel) -> &mut uyuflow_core::epanet::model::Reservoir {
        m.reservoir_mut("R1").unwrap()
    }
    vec![
        (Junction, "J1", "Description", Type("Main street 4"), |m| j(m).description = "Main street 4".into()),
        (Junction, "J1", "Tag", Type("East"), |m| j(m).tag = "East".into()),
        (Junction, "J1", "X", Type("123.45"), |m| j(m).x = 123.45),
        (Junction, "J1", "Y", Type("-7,5"), |m| j(m).y = -7.5),
        (Junction, "J1", "Elevation", Type("14.25"), |m| j(m).elevation = 14.25),
        (Junction, "J1", "Base demand", Type("7.5"), |m| j(m).demands[0].base = 7.5),
        (Junction, "J1", "Demand pattern", Pick("P2"), |m| j(m).demands[0].pattern = "P2".into()),
        (Junction, "J1", "Demand pattern", Pick("P1 (default)"), |m| j(m).demands[0].pattern.clear()),
        (Junction, "J1", "Category", Type("Hotel"), |m| j(m).demands[0].category = "Hotel".into()),
        (Junction, "J1", "Add demand", Click, |m| j(m).demands.push(Demand::default())),
        (Junction, "J1", "Coefficient", Type("0.4"), |m| j(m).emitter = Some(0.4)),
        (Junction, "J1", "Initial quality", Type("0.3"), |m| j(m).initial_quality = 0.3),
        (Junction, "J1", "Source", Pick("Mass per minute"), |m| {
            j(m).source = Some(QualitySource { kind: SourceType::Mass, strength: 0.0, pattern: String::new() });
        }),
        (Reservoir, "R1", "Total head", Type("61"), |m| r(m).head = 61.0),
        (Reservoir, "R1", "Head pattern", Pick("P1"), |m| r(m).head_pattern = "P1".into()),
        (Reservoir, "R1", "Initial quality", Type("1"), |m| r(m).initial_quality = 1.0),
        (Reservoir, "R1", "Tag", Type("Spring"), |m| r(m).tag = "Spring".into()),
        (Tank, "T1", "Bottom elevation", Type("41"), |m| t(m).elevation = 41.0),
        (Tank, "T1", "Initial level", Type("4"), |m| t(m).init_level = 4.0),
        (Tank, "T1", "Minimum level", Type("0.5"), |m| t(m).min_level = 0.5),
        (Tank, "T1", "Maximum level", Type("7"), |m| t(m).max_level = 7.0),
        (Tank, "T1", "Diameter", Type("15"), |m| t(m).diameter = 15.0),
        (Tank, "T1", "Minimum volume", Type("20"), |m| t(m).min_volume = 20.0),
        (Tank, "T1", "Volume curve", Pick("T9"), |m| t(m).volume_curve = "T9".into()),
        (Tank, "T1", "Can overflow", Click, |m| t(m).can_overflow = true),
        (Tank, "T1", "Mixing model", Pick("Last in, first out"), |m| t(m).mixing = MixingModel::Lifo),
        (Tank, "T1", "Bulk coefficient", Type("-0.5"), |m| t(m).bulk_coeff = Some(-0.5)),
        (Pipe, "A2", "From", Type("J4"), |m| a(m).start = "J4".into()),
        (Pipe, "A2", "To", Type(" J3 "), |m| a(m).end = "J3".into()),
        (Pipe, "A2", "Length", Type("260.5"), |m| a(m).length = 260.5),
        (Pipe, "A2", "Use map length", Click, |m| a(m).length = 262.95),
        (Pipe, "A2", "Straighten", Click, |m| a(m).vertices.clear()),
        (Pipe, "A2", "Reverse direction", Click, |m| _ = m.reverse_link("A2")),
        (Pipe, "A2", "Inner diameter", Type("175"), |m| a(m).diameter = 175.0),
        (Pipe, "A2", "Roughness C", Type("125"), |m| a(m).roughness = 125.0),
        (Pipe, "A2", "Minor loss", Type("1.5"), |m| a(m).minor_loss = 1.5),
        (Pipe, "A2", "Status", Pick("Closed"), |m| a(m).status = PipeStatus::Closed),
        (Pipe, "A2", "Status", Pick("Check valve"), |m| a(m).status = PipeStatus::CheckValve),
        (Pipe, "A2", "Leak area", Type("2"), |m| a(m).leakage = Some((2.0, 0.0))),
        (Pipe, "A2", "Growth", Type("0.1"), |m| a(m).leakage = Some((0.0, 0.1))),
        (Pipe, "A2", "Bulk coefficient", Type("-1"), |m| a(m).bulk_coeff = Some(-1.0)),
        (Pipe, "A2", "Wall coefficient", Type("-0.2"), |m| a(m).wall_coeff = Some(-0.2)),
        (Pump, "U1", "Described by", Pick("Constant power"), |m| u(m).head_curve.clear()),
        (Pump, "U1", "Relative speed", Type("0.9"), |m| u(m).speed = Some(0.9)),
        (Pump, "U1", "Speed pattern", Pick("P1"), |m| u(m).speed_pattern = "P1".into()),
        (Pump, "U1", "At the start", Pick("Off"), |m| u(m).status = PumpStatus::Closed),
        (Pump, "U1", "At the start", Pick("On at another speed"), |m| u(m).status = PumpStatus::Speed(1.0)),
        (Pump, "U1", "Efficiency curve", Pick("E1"), |m| u(m).efficiency_curve = "E1".into()),
        (Pump, "U1", "Energy price", Type("0.12"), |m| u(m).energy_price = Some(0.12)),
        (Pump, "U1", "Price pattern", Pick("P2"), |m| u(m).price_pattern = "P2".into()),
        (Valve, "V1", "Pressure setting", Type("25"), |m| v(m).setting = 25.0),
        (Valve, "V1", "Type", Pick("PSV, pressure sustaining"), |m| v(m).kind = ValveType::Psv),
        (Valve, "V1", "Type", Pick("FCV, flow control"), |m| (v(m).kind, v(m).setting) = (ValveType::Fcv, 0.0)),
        (Valve, "V1", "Type", Pick("PCV, positional control"), |m| (v(m).kind, v(m).setting) = (ValveType::Pcv, 100.0)),
        (Valve, "V1", "Type", Pick("GPV, general purpose"), |m| (v(m).kind, v(m).setting) = (ValveType::Gpv, 0.0)),
        (Valve, "V1", "Diameter", Type("125"), |m| v(m).diameter = 125.0),
        (Valve, "V1", "Minor loss", Type("3"), |m| v(m).minor_loss = 3.0),
        (Valve, "V1", "Status", Pick("Fully open"), |m| v(m).status = ValveStatus::Open),
        (Label, "1", "Text", Type("Source"), |m| m.labels[0].text = "Source".into()),
        (Label, "1", "X", Type("60"), |m| m.labels[0].x = 60.0),
        (Label, "1", "Stays with node", Type("R1"), |m| m.labels[0].anchor_node = "R1".into()),
    ]
}

#[test]
fn epanet_fields_write_to_their_own_value() {
    let mut w = open(EPANET);
    let base = (**w.state().state.doc.epanet().unwrap()).clone();
    let label = base.labels[0].key.to_string();
    for (kind, id, row, what, change) in epanet_cases() {
        let id = if kind == Kind::Label { label.as_str() } else { id };
        select(&mut w, &Element::new(kind, id));
        act(&mut w, row, &what);
        let got = (**w.state().state.doc.epanet().unwrap()).clone();
        let mut want = base.clone();
        change(&mut want);
        // Holds the time of the edit.
        want.elevation_provenance.clone_from(&got.elevation_provenance);
        assert!(got != base, "{id}, {row}: nothing changed");
        assert_eq!(got, want, "{id}, {row}");

        // Without its curve such an element has no complete line in the file. The inspector asks for the curve.
        let incomplete = got.pumps.iter().any(|p| p.head_curve.is_empty() && p.power.is_none())
            || got.valves.iter().any(|v| v.kind == ValveType::Gpv && v.curve.is_empty());
        if !incomplete {
            let back = ep_inp::parse(&ep_inp::write(&got));
            assert!(back.issues.is_empty(), "{id}, {row}: {:?}", back.issues);
            assert_eq!(EpanetModel { defaults: got.defaults.clone(), ..back.model }, got, "{id}, {row}: file");
        }
        let doc = &mut w.state_mut().state.doc;
        assert!(doc.undo().is_some(), "{id}, {row}");
        assert_eq!(**doc.epanet().unwrap(), base, "{id}, {row}: undo");
        assert_eq!(doc.undo_label(), None, "{id}, {row}: more than one step");
        w.run_steps(1);
    }
}

type SwmmCase = (Kind, &'static str, &'static str, Do, fn(&mut SwmmModel));

fn swmm_cases() -> Vec<SwmmCase> {
    use Kind::*;
    fn n(m: &mut SwmmModel) -> &mut uyuflow_core::swmm::model::Manhole {
        m.junction_mut("M3").unwrap()
    }
    fn o(m: &mut SwmmModel) -> &mut uyuflow_core::swmm::model::Outfall {
        m.outfall_mut("O1").unwrap()
    }
    fn b(m: &mut SwmmModel) -> &mut uyuflow_core::swmm::model::StorageUnit {
        m.storage_mut("B1").unwrap()
    }
    fn c(m: &mut SwmmModel) -> &mut uyuflow_core::swmm::model::Conduit {
        m.conduit_mut("L4").unwrap()
    }
    fn a(m: &mut SwmmModel) -> &mut uyuflow_core::swmm::model::Subcatchment {
        m.subcatchment_mut("S1").unwrap()
    }
    fn dwf(m: &mut SwmmModel, line: &str) {
        *sections::section_mut(m, "DWF") = vec![line.into()];
    }
    vec![
        (Manhole, "M3", "Tag", Type("North"), |m| sections::set_tag(m, "Node", "M3", "North")),
        (Manhole, "M3", "X", Type("101"), |m| n(m).x = 101.0),
        (Manhole, "M3", "Invert elevation", Type("98.4"), |m| n(m).invert = 98.4),
        (Manhole, "M3", "Depth", Type("3.5"), |m| n(m).max_depth = 3.5),
        (Manhole, "M3", "Rim elevation", Type("101.8"), |m| n(m).max_depth = 3.3),
        (Manhole, "M3", "Initial depth", Type("0.2"), |m| n(m).init_depth = 0.2),
        (Manhole, "M3", "Surcharge depth", Type("1"), |m| n(m).surcharge_depth = 1.0),
        (Manhole, "M3", "Ponded area", Type("50"), |m| n(m).ponded_area = 50.0),
        (Manhole, "M3", "Ground elevation", Type("101.6"), |m| n(m).ground.raw = Some(101.6)),
        (Manhole, "M3", "Design surface", Type("101.9"), |m| n(m).ground.design = Some(101.9)),
        (Manhole, "M3", "Constant inflow", Type("1.5"), |m| n(m).inflow.baseline = 1.5),
        (Manhole, "M3", "Inflow time series", Pick("LEVEL"), |m| n(m).inflow.time_series = "LEVEL".into()),
        (Manhole, "M3", "Dry weather flow", Type("2.5"), |m| dwf(m, "M3\tFLOW\t2.5\tDAY")),
        (Manhole, "M3", "Flow pattern 2", Pick("WEEK"), |m| dwf(m, "M3\tFLOW\t2\tDAY\tWEEK")),
        (Outfall, "O1", "Invert elevation", Type("94"), |m| o(m).invert = 94.0),
        (Outfall, "O1", "Water level", Pick("Fixed level"), |m| o(m).kind = OutfallKind::Fixed(95.0)),
        (Outfall, "O1", "Water level", Pick("Normal depth"), |m| o(m).kind = OutfallKind::Normal),
        (Outfall, "O1", "Flap gate", Click, |m| o(m).gated = true),
        (Outfall, "O1", "Flows onto", Pick("S1"), |m| o(m).route_to = "S1".into()),
        (Storage, "B1", "Depth", Type("5"), |m| b(m).max_depth = 5.0),
        (Storage, "B1", "Initial depth", Type("1"), |m| b(m).init_depth = 1.0),
        (Storage, "B1", "Surcharge depth", Type("0.5"), |m| b(m).surcharge_depth = 0.5),
        (Storage, "B1", "Coefficient A", Type("20"), |m| b(m).shape = StorageShape::Functional { a: 20.0, b: 0.0, c: 500.0 }),
        (Storage, "B1", "Exponent B", Type("1"), |m| b(m).shape = StorageShape::Functional { a: 0.0, b: 1.0, c: 500.0 }),
        (Storage, "B1", "Constant C", Type("400"), |m| b(m).shape = StorageShape::Functional { a: 0.0, b: 0.0, c: 400.0 }),
        (Storage, "B1", "Shape", Pick("Sloped pit"), |m| {
            b(m).shape = StorageShape::Geometric { keyword: "PYRAMIDAL".into(), params: [22.36, 22.36, 0.0] };
        }),
        (Storage, "B1", "Evaporation", Type("0.5"), |m| b(m).evap_fraction = 0.5),
        (Storage, "B1", "Water seeps into the soil", Click, |m| b(m).seepage = Some([0.0; 3])),
        (Divider, "D1", "Cutoff flow", Type("12"), |m| m.dividers[0].params[0] = "12".into()),
        (Divider, "D1", "Diverted link", Pick("L3"), |m| m.dividers[0].diverted_link = "L3".into()),
        (Divider, "D1", "Diverts", Pick("The overflow"), |m| {
            (m.dividers[0].keyword, m.dividers[0].params) = ("OVERFLOW".into(), Vec::new());
        }),
        (Divider, "D1", "Diverts", Pick("Weir"), |m| {
            (m.dividers[0].keyword, m.dividers[0].params) = ("WEIR".into(), vec!["0".into(); 3]);
        }),
        (Conduit, "L4", "Tag", Type("Old"), |m| sections::set_tag(m, "Link", "L4", "Old")),
        (Conduit, "L4", "From", Type("m2"), |m| c(m).from = "M2".into()),
        (Conduit, "L4", "Length", Type("95"), |m| c(m).length = 95.0),
        (Conduit, "L4", "Start offset", Type("0.1"), |m| c(m).in_offset = Some(0.1)),
        (Conduit, "L4", "End offset", Type("0.2"), |m| c(m).out_offset = Some(0.2)),
        (Conduit, "L4", "Diameter", Type("0.6"), |m| c(m).section.geom[0] = 0.6),
        (Conduit, "L4", "Shape", Pick("Trapezoid"), |m| {
            (c(m).section.shape, c(m).section.geom) = (XsectShape::Trapezoidal, [0.5, 0.5, 1.0, 1.0]);
        }),
        (Conduit, "L4", "Shape", Pick("Closed rectangle"), |m| {
            (c(m).section.shape, c(m).section.geom) = (XsectShape::RectClosed, [0.5, 0.5, 0.0, 0.0]);
        }),
        (Conduit, "L4", "Shape", Pick("Egg"), |m| c(m).section.shape = XsectShape::Egg),
        (Conduit, "L4", "Barrels", Type("2"), |m| c(m).section.barrels = 2),
        (Conduit, "L4", "Manning's n", Type("0.011"), |m| c(m).roughness = 0.011),
        (Conduit, "L4", "Initial flow", Type("3"), |m| c(m).init_flow = 3.0),
        (Conduit, "L4", "Greatest flow", Type("300"), |m| c(m).max_flow = 300.0),
        (Conduit, "L4", "Entry loss", Type("0.5"), |m| c(m).losses.entry = 0.5),
        (Conduit, "L4", "Exit loss", Type("1"), |m| c(m).losses.exit = 1.0),
        (Conduit, "L4", "Average loss", Type("0.1"), |m| c(m).losses.average = 0.1),
        (Conduit, "L4", "Seepage", Type("2"), |m| c(m).losses.seepage_rate = 2.0),
        (Conduit, "L4", "Flap gate", Click, |m| c(m).losses.flap_gate = true),
        (Conduit, "L4", "Inlet type", Type("5"), |m| c(m).section.culvert_code = Some(5)),
        (SwmmPump, "Q1", "Pump curve", Pick("Ideal pump"), |m| m.pumps[0].curve = "*".into()),
        (SwmmPump, "Q1", "On at the start", Click, |m| m.pumps[0].initially_on = false),
        (SwmmPump, "Q1", "Switch-on depth", Type("2"), |m| m.pumps[0].startup_depth = 2.0),
        (SwmmPump, "Q1", "Switch-off depth", Type("0.5"), |m| m.pumps[0].shutoff_depth = 0.5),
        (Orifice, "F1", "Opening in", Pick("The bottom"), |m| m.orifices[0].kind = "BOTTOM".into()),
        (Orifice, "F1", "Opening offset", Type("0.6"), |m| m.orifices[0].offset = Some(0.6)),
        (Orifice, "F1", "Diameter", Type("0.25"), |m| m.orifices[0].section.geom[0] = 0.25),
        (Orifice, "F1", "Shape", Pick("Closed rectangle"), |m| {
            (m.orifices[0].section.shape, m.orifices[0].section.geom) = (XsectShape::RectClosed, [0.2, 0.2, 0.0, 0.0]);
        }),
        (Orifice, "F1", "Discharge coeff.", Type("0.6"), |m| m.orifices[0].discharge_coeff = 0.6),
        (Orifice, "F1", "Gate time", Type("0.1"), |m| m.orifices[0].open_close_time = 0.1),
        (Orifice, "F1", "Flap gate", Click, |m| m.orifices[0].flap_gate = true),
        (Weir, "W1", "Crest offset", Type("2.8"), |m| m.weirs[0].crest_offset = Some(2.8)),
        (Weir, "W1", "Opening height", Type("0.8"), |m| m.weirs[0].section.geom[0] = 0.8),
        (Weir, "W1", "Crest length", Type("3"), |m| m.weirs[0].section.geom[1] = 3.0),
        (Weir, "W1", "Discharge coeff.", Type("1.7"), |m| m.weirs[0].discharge_coeff = 1.7),
        (Weir, "W1", "End contractions", Type("2"), |m| m.weirs[0].extra[0] = "2".into()),
        (Weir, "W1", "Can be surcharged", Click, |m| m.weirs[0].extra[2] = "NO".into()),
        (Weir, "W1", "Type", Pick("V-notch"), |m| {
            (m.weirs[0].kind, m.weirs[0].section.shape) = ("V-NOTCH".into(), XsectShape::Triangular);
            m.weirs[0].section.geom = [1.0, 1.0, 0.0, 0.0];
        }),
        (Outlet, "Y1", "Coefficient A", Type("8"), |m| m.outlets[0].params[0] = "8".into()),
        (Outlet, "Y1", "Exponent B", Type("0.6"), |m| m.outlets[0].params[1] = "0.6".into()),
        (Outlet, "Y1", "Rating", Pick("Formula, head"), |m| m.outlets[0].kind = "FUNCTIONAL/HEAD".into()),
        (Outlet, "Y1", "Outlet offset", Type("0.3"), |m| m.outlets[0].offset = Some(0.3)),
        (Subcatchment, "S1", "Outlet", Type("M2"), |m| a(m).outlet = "M2".into()),
        (Subcatchment, "S1", "Area", Type("2.5"), |m| a(m).area = 2.5),
        (Subcatchment, "S1", "Use map area", Click, |m| a(m).area = 1.0),
        (Subcatchment, "S1", "Width", Type("120"), |m| a(m).width = 120.0),
        (Subcatchment, "S1", "Slope", Type("2"), |m| a(m).slope_pct = 2.0),
        (Subcatchment, "S1", "Impervious", Type("55"), |m| a(m).imperv_pct = 55.0),
        (Subcatchment, "S1", "Manning's n", Type("0.013"), |m| a(m).n_imperv = 0.013),
        (Subcatchment, "S1", "Manning's n", TypeNth(1, "0.2"), |m| a(m).n_perv = 0.2),
        (Subcatchment, "S1", "Storage depth", Type("1.2"), |m| a(m).s_imperv = 1.2),
        (Subcatchment, "S1", "Storage depth", TypeNth(1, "6"), |m| a(m).s_perv = 6.0),
        (Subcatchment, "S1", "Without storage", Type("30"), |m| a(m).pct_zero = 30.0),
        (Subcatchment, "S1", "Runoff path", Pick("Over pervious"), |m| a(m).route_to = "PERVIOUS".into()),
        (Subcatchment, "S1", "Max. rate", Type("60"), |m| a(m).infiltration[0] = 60.0),
        (Subcatchment, "S1", "Min. rate", Type("8"), |m| a(m).infiltration[1] = 8.0),
        (Subcatchment, "S1", "Decay constant", Type("3"), |m| a(m).infiltration[2] = 3.0),
        (Subcatchment, "S1", "Drying time", Type("5"), |m| a(m).infiltration[3] = 5.0),
        (Subcatchment, "S1", "Method", Pick("Curve number"), |m| {
            a(m).infiltration_method = Some(InfiltrationMethod::CurveNumber);
            a(m).infiltration = InfiltrationMethod::CurveNumber.defaults(true);
        }),
        (Subcatchment, "S1", "Curb length", Type("80"), |m| a(m).curb_length = 80.0),
        (RainGage, "G1", "Values are", Pick("Depth, mm"), |m| m.rain_gages[0].format = "VOLUME".into()),
        (RainGage, "G1", "Recording interval", Type("5 min"), |m| m.rain_gages[0].interval = "0:05".into()),
        (RainGage, "G1", "Snow catch factor", Type("1.1"), |m| m.rain_gages[0].snow_catch = 1.1),
        (RainGage, "G1", "Rain time series", Pick("LEVEL"), |m| m.rain_gages[0].source = RainSource::TimeSeries("LEVEL".into())),
        (RainGage, "G1", "X", Type("-140"), |m| m.rain_gages[0].position = Some(Point2::new(-140.0, 50.0))),
    ]
}

#[test]
fn swmm_fields_write_to_their_own_value() {
    let mut w = open(SWMM);
    let base = (**w.state().state.doc.swmm().unwrap()).clone();
    for (kind, id, row, what, change) in swmm_cases() {
        select(&mut w, &Element::new(kind, id));
        act(&mut w, row, &what);
        let got = (**w.state().state.doc.swmm().unwrap()).clone();
        let mut want = base.clone();
        change(&mut want);
        want.elevation_provenance.clone_from(&got.elevation_provenance);
        assert!(got != base, "{id}, {row}: nothing changed");
        assert_eq!(got, want, "{id}, {row}");

        let back = sw_inp::parse(&sw_inp::write(&got));
        assert!(back.issues.is_empty(), "{id}, {row}: {:?}", back.issues);
        assert_eq!(SwmmModel { defaults: got.defaults.clone(), ..back.model }, got, "{id}, {row}: file");

        let doc = &mut w.state_mut().state.doc;
        assert!(doc.undo().is_some(), "{id}, {row}");
        assert_eq!(**doc.swmm().unwrap(), base, "{id}, {row}: undo");
        assert_eq!(doc.undo_label(), None, "{id}, {row}: more than one step");
        w.run_steps(1);
    }
}

#[test]
fn refused_input_changes_nothing() {
    let mut w = open(EPANET);
    let base = w.state().state.doc.epanet().unwrap().clone();
    for (kind, id, row, text) in [
        (Kind::Junction, "J1", "ID", "J2"),
        (Kind::Junction, "J1", "ID", "a b"),
        (Kind::Junction, "J1", "ID", ""),
        (Kind::Junction, "J1", "Elevation", "ten"),
        (Kind::Junction, "J1", "Description", "a;b"),
        (Kind::Tank, "T1", "Initial level", "9"),
        (Kind::Tank, "T1", "Minimum level", "4"),
        (Kind::Tank, "T1", "Diameter", "0"),
        (Kind::Pipe, "A2", "Length", "0"),
        (Kind::Pipe, "A2", "Inner diameter", "-5"),
        (Kind::Pipe, "A2", "From", "J2"),
        (Kind::Pipe, "A2", "From", "nowhere"),
        (Kind::Pipe, "A2", "ID", "A1"),
        (Kind::Valve, "V1", "Pressure setting", "-1"),
    ] {
        select(&mut w, &Element::new(kind, id));
        type_into(&mut w, row, 0, text);
        assert_eq!(w.state().state.doc.epanet().unwrap(), &base, "{id}, {row}: {text}");
        assert_eq!(w.state().state.doc.undo_label(), None, "{id}, {row}: {text}");
    }
    drop(w);
    let mut w = open(SWMM);
    let base = w.state().state.doc.swmm().unwrap().clone();
    for (kind, id, row, text) in [
        // Upper and lower case are the same to SWMM.
        (Kind::Manhole, "M3", "ID", "m1"),
        (Kind::Manhole, "M3", "Rim elevation", "90"),
        (Kind::Manhole, "M3", "Initial depth", "4"),
        (Kind::Conduit, "L4", "Diameter", "0"),
        (Kind::Conduit, "L4", "Barrels", "1.5"),
        (Kind::Conduit, "L4", "Start offset", "-1"),
        (Kind::Subcatchment, "S1", "Impervious", "101"),
        (Kind::Subcatchment, "S1", "Outlet", "nowhere"),
        (Kind::RainGage, "G1", "Recording interval", "0"),
    ] {
        select(&mut w, &Element::new(kind, id));
        type_into(&mut w, row, 0, text);
        assert_eq!(w.state().state.doc.swmm().unwrap(), &base, "{id}, {row}: {text}");
        assert_eq!(w.state().state.doc.undo_label(), None, "{id}, {row}: {text}");
    }
}

#[test]
fn renaming_updates_references_and_the_selection() {
    let mut w = open(EPANET);
    select(&mut w, &Element::new(Kind::Junction, "J2"));
    type_into(&mut w, "ID", 0, "Center");
    let s = &w.state().state;
    assert_eq!(s.doc.single_selection(), Some(&Element::new(Kind::Junction, "Center")));
    let m = s.doc.epanet().unwrap();
    assert!(m.junction("J2").is_none());
    assert_eq!((&*m.pipe("A2").unwrap().end, &*m.pump("U1").unwrap().start, &*m.valve("V1").unwrap().start), ("Center", "Center", "Center"));
    // Leaving the field without a change is no undo step.
    let label = s.doc.undo_label().map(str::to_owned);
    assert_eq!(label.as_deref(), Some("Rename junction J2 to Center"));
    type_into(&mut w, "ID", 0, "Center");
    assert_eq!(w.state().state.doc.undo_label(), label.as_deref());
    drop(w);

    let mut w = open(SWMM);
    select(&mut w, &Element::new(Kind::Conduit, "L2"));
    type_into(&mut w, "ID", 0, "Main");
    assert_eq!(w.state().state.doc.swmm().unwrap().dividers[0].diverted_link, "Main");
    select(&mut w, &Element::new(Kind::Manhole, "M3"));
    type_into(&mut w, "ID", 0, "N3");
    let m = w.state().state.doc.swmm().unwrap().clone();
    assert_eq!(sections::dry_inflows(&m, "N3").unwrap().len(), 1);
    assert_eq!(m.conduit("L4").unwrap().from, "N3");
}

#[test]
fn several_demands_are_edited_one_by_one() {
    let mut w = open(EPANET);
    select(&mut w, &Element::new(Kind::Junction, "J1"));
    press(&mut w, "Add demand");
    act(&mut w, "Base demand", &TypeNth(1, "2"));
    act(&mut w, "Category", &TypeNth(1, "School"));
    act(&mut w, "Demand pattern", &PickNth(1, "P2"));
    let demands = |w: &Window| w.state().state.doc.epanet().unwrap().junction("J1").unwrap().demands.clone();
    let row = |base, pattern: &str, category: &str| Demand { base, pattern: pattern.into(), category: category.into() };
    assert_eq!(demands(&w), [row(5.0, "P1", ""), row(2.0, "P2", "School")]);
    press(&mut w, "Remove demand 1");
    assert_eq!(demands(&w), [row(2.0, "P2", "School")]);
    // A junction without demands gets one when a value is typed, not before.
    w.state_mut().state.doc.edit_epanet("Clear", |m| m.junction_mut("J3").unwrap().demands.clear());
    select(&mut w, &Element::new(Kind::Junction, "J3"));
    act(&mut w, "Elevation", &Type("20"));
    assert!(w.state().state.doc.epanet().unwrap().junction("J3").unwrap().demands.is_empty());
    act(&mut w, "Base demand", &Type("4"));
    assert_eq!(w.state().state.doc.epanet().unwrap().junction("J3").unwrap().base_demand(), 4.0);
}

fn run(w: &mut Window) {
    w.state_mut().state.start_run();
    for _ in 0..600 {
        w.step();
        if w.state().state.running().is_none() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    w.run_steps(3);
    let s = &w.state().state;
    assert!(s.run_error.is_none() && s.doc.results().is_some(), "{:?}", s.run_error);
}

#[test]
fn both_engines_accept_edited_networks() {
    let mut w = open(EPANET);
    for (kind, id, row, what) in [
        (Kind::Pipe, "A2", "Inner diameter", Type("250")),
        (Kind::Pipe, "A2", "Leak area", Type("5")),
        (Kind::Tank, "T1", "Volume curve", Pick("T9")),
        (Kind::Pump, "U1", "Efficiency curve", Pick("E1")),
        (Kind::Valve, "V1", "Type", Pick("PCV, positional control")),
        (Kind::Valve, "V1", "Characteristic", Pick("C1")),
        (Kind::Valve, "V1", "Opening", Type("40")),
        (Kind::Junction, "J1", "Coefficient", Type("0.1")),
    ] {
        select(&mut w, &Element::new(kind, id));
        act(&mut w, row, &what);
    }
    run(&mut w);
    let r = w.state().state.doc.epanet_results().unwrap().clone();
    assert!(r.node_series(uyuflow_core::epanet::results::NodeParameter::LeakageFlow).is_some());
    select(&mut w, &Element::new(Kind::Pump, "U1"));
    assert_eq!(w.query_all_by_label("Energy over the simulation").count(), 1);
    drop(w);

    let mut w = open(SWMM);
    for (kind, id, row, what) in [
        (Kind::Conduit, "L4", "Shape", Pick("Egg")),
        (Kind::Storage, "B1", "Shape", Pick("Cone")),
        (Kind::Weir, "W1", "Type", Pick("Trapezoidal")),
        (Kind::Weir, "W1", "Side slope", Type("0.5")),
        (Kind::Orifice, "F1", "Shape", Pick("Closed rectangle")),
        (Kind::Outfall, "O1", "Water level", Pick("Tidal curve")),
        (Kind::Outfall, "O1", "Tidal curve", Pick("TD1")),
        (Kind::Divider, "D1", "Diverts", Pick("Weir")),
        (Kind::Divider, "D1", "Weir height", Type("0.4")),
        (Kind::Divider, "D1", "Coefficient", Type("1.8")),
        (Kind::Subcatchment, "S1", "Method", Pick("Green-Ampt")),
        (Kind::Manhole, "M3", "Flow pattern 2", Pick("WEEK")),
    ] {
        select(&mut w, &Element::new(kind, id));
        act(&mut w, row, &what);
    }
    run(&mut w);
    select(&mut w, &Element::new(Kind::Conduit, "L4"));
    assert_eq!(w.query_all_by_label("Full area used").count(), 1);
}

/// Each shape as the inspector sets it up has to be one the engine can run.
#[test]
fn every_cross_section_runs() {
    let mut w = open(SWMM);
    for shape in XsectShape::ALL.iter().copied().filter(|s| !s.uses_reference()) {
        select(&mut w, &Element::new(Kind::Conduit, "L4"));
        let name = super::swmm::shape_name(shape);
        if shape != XsectShape::Circular {
            choose(&mut w, "Shape", 0, name);
        }
        assert_eq!(w.state().state.doc.swmm().unwrap().conduit("L4").unwrap().section.shape, shape);
        run(&mut w);
        w.state_mut().state.doc.undo();
        w.run_steps(1);
    }
}

#[test]
fn lengths_follow_a_node_that_is_moved_by_its_coordinates() {
    let mut w = open(EPANET);
    w.state_mut().state.doc.edit_epanet("Setting", |m| m.defaults.auto_length = true);
    select(&mut w, &Element::new(Kind::Junction, "J1"));
    type_into(&mut w, "Y", 0, "40");
    let doc = &mut w.state_mut().state.doc;
    let m = doc.epanet().unwrap();
    assert_eq!((m.pipe("A1").unwrap().length, m.pipe("A5").unwrap().length), (107.7, 120.0));
    assert_eq!(doc.undo_label(), Some("Move junction J1"));
    doc.undo();
    assert_eq!((doc.epanet().unwrap().pipe("A1").unwrap().length, doc.undo_label()), (100.0, Some("Setting")));
}

#[test]
fn a_node_is_chosen_on_the_map() {
    let mut w = open(EPANET);
    select(&mut w, &Element::new(Kind::Pipe, "A2"));
    w.query_all_by_label("Choose on the map").next().unwrap().click_accesskit();
    w.run_steps(2);
    assert!(w.state().state.pick.is_some());
    w.state_mut().state.pick.as_mut().unwrap().result = Some(Element::new(Kind::Junction, "J4"));
    w.run_steps(2);
    let s = &w.state().state;
    assert_eq!(s.doc.epanet().unwrap().pipe("A2").unwrap().start, "J4");
    assert!(s.pick.is_none());
    // A choice that was started for one element is not applied to another one.
    w.query_all_by_label("Choose on the map").next().unwrap().click_accesskit();
    w.run_steps(2);
    select(&mut w, &Element::new(Kind::Pipe, "A1"));
    assert!(w.state().state.pick.is_none());
}

#[test]
fn properties_look_right() {
    for (name, scheme, picks) in [
        ("EPANET showcase", Scheme::Day, Kind::EPANET),
        ("EPANET showcase", Scheme::Night, Kind::EPANET),
        ("SWMM showcase", Scheme::Day, Kind::SWMM),
        ("SWMM showcase", Scheme::Night, Kind::SWMM),
    ] {
        let mut w = sample(name, scheme, true);
        for kind in picks {
            let Some((id, _)) = crate::panels::browser::ids(&w.state().state.doc, *kind).into_iter().next() else { continue };
            select(&mut w, &Element::new(*kind, id));
            shot(&mut w, &format!("prop-{}-{kind:?}", scheme.name()));
        }
    }
    // The small network has the kinds the samples lack, with every group open.
    for (text, picks) in [(EPANET, Kind::EPANET), (SWMM, Kind::SWMM)] {
        let mut w = open(text);
        w.set_size(egui::vec2(1360.0, 1600.0));
        for kind in picks {
            let (id, _) = crate::panels::browser::ids(&w.state().state.doc, *kind).remove(0);
            select(&mut w, &Element::new(*kind, id));
            shot(&mut w, &format!("all-{kind:?}"));
        }
    }
}
