//! EPANET input files: everything the engine reads must be understood, kept and written again.

use uyuflow_core::epanet::inp::{parse, write};
use uyuflow_core::epanet::model::*;
use uyuflow_core::epanet::{EpanetEngine, LinkParameter, NodeParameter};
use uyuflow_core::util::decode_text;

/// Uses forms that EPANET accepts but simple readers miss.
const TRICKY: &str = "\
[TITLE]
İçmesuyu şebekesi; ilk etap
ikinci satır
[JUNCTIONS]
 J1  710  0
 J2  700  5  P2 ;Çarşı meydanı
 J3  695
 J4  690  3
[RESERVOIRS]
 R1  760  P1
[TANKS]
 R2  755
 T1  730  3  0.5  5  12  0  *  YES
[PIPES]
 P1  J1 J2 500 200 130 0 Open
 P2  J2 J3 400 150 120 0.5 CV
 P3  J3 J4 300 100 120 Closed
 P4  J4 T1 200 100 120
 P5  R2 J4 250 100 120 1.5 OPEN
 P6  J1 T1 900 200 130
[PUMPS]
 PU1 R1 J1 HEAD C1 SPEED 1.1 PATTERN P1
[VALVES]
 V1 J2 J4 100 PRV 45 0.2
 V2 J3 J1 100 PCV 60 0.3 C2
[DEMANDS]
;junction demand pattern category
 J2 4 P1 ;Domestic
 J2 1 P2 ;Fire station
[STATUS]
 V1 Open
 PU1 0.9
[PATTERNS]
 P1 1 1.2 0.8
 P1 0.6
 P2 0.5 1.5
[CURVES]
;PUMP: main pump
 C1 0 60
 C1 20 50
 C1 40 30
;VALVE: throttling
 C2 0 0
 C2 100 1
[CONTROLS]
 LINK P1 CLOSED IF NODE T1 ABOVE 4.5
[RULES]
RULE 1
IF TANK T1 LEVEL BELOW 1
THEN PUMP PU1 STATUS IS OPEN
PRIORITY 2
[EMITTERS]
 J3 0.4
[QUALITY]
 J1 0.5
[SOURCES]
 J1 SETPOINT 0.6 P1
[MIXING]
 T1 2COMP 0.3
[REACTIONS]
 ORDER BULK 1
 GLOBAL BULK -0.5
 WALL P1 -0.1
 TANK T1 -0.7
[LEAKAGE]
 P2 1.5 0.1
[ENERGY]
 GLOBAL PRICE 0.12
 PUMP PU1 PRICE 0.2
 PUMP PU1 PATTERN P2
 DEMAND CHARGE 3
[OPTIONS]
 UNITS LPS
 HEADLOSS H-W
 PATTERN P1
 DEMAND MULTIPLIER 1.1
 DEMAND MODEL PDA
 MINIMUM PRESSURE 2
 REQUIRED PRESSURE 21
 PRESSURE EXPONENT 0.6
 EMITTER EXPONENT 0.55
 BACKFLOW ALLOWED NO
 UNBALANCED CONTINUE 12
 QUALITY Chlorine mg/L
[TIMES]
 DURATION 1 DAY
 HYDRAULIC TIMESTEP 30 MIN
 PATTERN TIMESTEP 2:00
 REPORT TIMESTEP 3600 SEC
 START CLOCKTIME 6 PM
 STATISTIC NONE
[COORDINATES]
 J1 486100.25 4428200.75
 J2 486600 4428200
 J3 486600 4427800
 J4 486300 4427700
 R1 486000 4428300
 R2 486200 4427500
 T1 486100 4427600
[VERTICES]
 P1 486300 4428250
 P1 486450 4428240
[LABELS]
 486000 4428350 \"Kaynak ve terfi\" R1
[TAGS]
 NODE J1 ana giriş kolu
 LINK P1 DN200
[BACKDROP]
 UNITS METERS
[END]
";

#[test]
fn every_form_of_the_file_is_understood() {
    let p = parse(TRICKY);
    assert!(p.issues.is_empty(), "{:?}", p.issues);
    let m = p.model;
    assert_eq!(m.title, ["İçmesuyu şebekesi; ilk etap", "ikinci satır"]);
    assert_eq!((m.junctions.len(), m.reservoirs.len(), m.tanks.len()), (4, 2, 1));
    // A line in [TANKS] with only a head is a reservoir.
    assert_eq!(m.reservoir("R2").unwrap().head, 755.0);
    assert_eq!(m.reservoir("R1").unwrap().head_pattern, "P1");
    let t = m.tank("T1").unwrap();
    assert!(t.can_overflow && t.volume_curve.is_empty());
    assert_eq!((t.mixing, t.mixing_fraction, t.bulk_coeff), (MixingModel::TwoCompartment, Some(0.3), Some(-0.7)));

    // [DEMANDS] replaces the demand of [JUNCTIONS].
    let j2 = m.junction("J2").unwrap();
    let d: Vec<_> = j2.demands.iter().map(|d| (d.base, d.pattern.as_str(), d.category.as_str())).collect();
    assert_eq!(d, [(4.0, "P1", "Domestic"), (1.0, "P2", "Fire station")]);
    assert_eq!(j2.description, "Çarşı meydanı");
    let j1 = m.junction("J1").unwrap();
    assert_eq!((j1.tag.as_str(), j1.initial_quality, j1.x, j1.y), ("ana giriş kolu", 0.5, 486_100.25, 4_428_200.75));
    assert_eq!(j1.source, Some(QualitySource { kind: SourceType::Setpoint, strength: 0.6, pattern: "P1".into() }));
    assert_eq!(m.junction("J3").unwrap().emitter, Some(0.4));

    let pipe = |id: &str| m.pipe(id).unwrap();
    assert_eq!((pipe("P2").status, pipe("P2").minor_loss, pipe("P2").leakage), (PipeStatus::CheckValve, 0.5, Some((1.5, 0.1))));
    // Seventh value is the status, not a loss coefficient.
    assert_eq!((pipe("P3").status, pipe("P3").minor_loss), (PipeStatus::Closed, 0.0));
    assert_eq!((pipe("P5").status, pipe("P5").minor_loss), (PipeStatus::Open, 1.5));
    assert_eq!((pipe("P1").wall_coeff, pipe("P1").vertices.len()), (Some(-0.1), 2));

    let u = m.pump("PU1").unwrap();
    assert_eq!((u.head_curve.as_str(), u.energy_price, u.price_pattern.as_str()), ("C1", Some(0.2), "P2"));
    let v = m.valve("V1").unwrap();
    assert_eq!((v.kind, v.setting, v.status), (ValveType::Prv, 45.0, ValveStatus::Open));
    let v = m.valve("V2").unwrap();
    assert_eq!((v.kind, v.setting, v.curve.as_str()), (ValveType::Pcv, 60.0, "C2"));

    assert_eq!(m.pattern("P1").unwrap().multipliers, [1.0, 1.2, 0.8, 0.6]);
    assert_eq!((m.curve("C1").unwrap().kind, m.curve("C2").unwrap().kind), (CurveType::Pump, CurveType::Valve));
    assert_eq!((m.controls.len(), m.rules.len()), (1, 1));

    let h = &m.hydraulics;
    assert_eq!((h.demand_model, h.minimum_pressure, h.required_pressure, h.pressure_exponent), (DemandModel::Pda, 2.0, 21.0, 0.6));
    assert_eq!((h.unbalanced, h.unbalanced_trials, h.emitter_backflow), (Unbalanced::Continue, 12, false));
    assert_eq!((m.quality.analysis, m.quality.chemical_name.as_str()), (QualityAnalysis::Chemical, "Chlorine"));
    let t = &m.times;
    assert_eq!((t.duration, t.hydraulic_step, t.pattern_step, t.report_step, t.start_clock), (86_400, 1800, 7200, 3600, 64_800));
    assert_eq!((m.energy.global_price, m.energy.demand_charge), (0.12, 3.0));
    assert_eq!((m.labels[0].text.as_str(), m.labels[0].anchor_node.as_str()), ("Kaynak ve terfi", "R1"));
    assert_eq!(m.backdrop.units, MapUnits::Meters);
}

#[test]
fn writing_keeps_everything() {
    let m = parse(TRICKY).model;
    let again = parse(&write(&m));
    assert!(again.issues.is_empty(), "{:?}", again.issues);
    assert_eq!(again.model, m);
    // Windows line ends and a byte order mark change nothing.
    let mut bytes = b"\xEF\xBB\xBF".to_vec();
    bytes.extend(TRICKY.replace('\n', "\r\n").into_bytes());
    assert_eq!(parse(&decode_text(&bytes)).model, m);
}

#[test]
fn the_engine_agrees_with_our_reading() {
    let direct = EpanetEngine::run_inp_text(TRICKY, &Default::default()).unwrap_or_else(|e| panic!("{e}\n{}", e.report));
    let ours = EpanetEngine::run(&parse(TRICKY).model).unwrap();
    assert_eq!((direct.times.len(), direct.times.last()), (25, ours.times.last()));
    for id in ["J1", "J2", "J3", "J4", "T1"] {
        for t in 0..direct.times.len() {
            for q in [NodeParameter::Pressure, NodeParameter::Demand] {
                let (a, b) = (direct.node_value(id, q, t).unwrap(), ours.node_value(id, q, t).unwrap());
                assert!((a - b).abs() < 1e-3, "{id} {q:?} at {t}: {a} and {b}");
            }
        }
    }
}

/// Wrong input must be reported with its line, not turned into a default.
#[test]
fn problems_are_reported() {
    let cases = [
        ("[JUNCTIONS]\n J1 abc\n", "abc"),
        ("[JUNCTIONS]\n J1 10\n J1 12\n", "J1"),
        ("[JUNCTIONS]\n J1 10\n J2 5\n[VALVES]\n V1 J1 J2 100 XYZ 5\n", "XYZ"),
        ("[JUNCTIONS]\n J1 10\n[SOURCES]\n J1 BOOST 5\n", "BOOST"),
        ("[TANKS]\n T1 10 1 0 5 10 0\n[MIXING]\n T1 STIRRED\n", "STIRRED"),
        ("[JUNCTIONS]\n J1 10\n[PIPES]\n P1 J1 J9 10 100 130\n", "J9"),
        ("[TIMES]\n DURATION soon\n", "soon"),
        ("[OPTIONS]\n UNITS BUCKETS\n", "BUCKETS"),
        ("[COORDINATES]\n J7 1 2\n", "J7"),
        ("[NONSENSE]\n a b c\n", "NONSENSE"),
    ];
    for (text, word) in cases {
        let issues: Vec<String> = parse(text).issues.iter().map(ToString::to_string).collect();
        assert!(issues.iter().any(|i| i.contains(word)), "{text:?} gives {issues:?}");
    }
}

/// Older engines accept shortened section names and commas; unknown sections must not stop a run.
#[test]
fn unusual_sections() {
    let text = "[JUNC]\n J, 0, 1\n[RESE]\n R 50\n[PIPE]\n P R J 10 100 100\n[SCADA]\n a b c\n[OPTI]\n UNITS LPS\n HEADLOSS H-W\n";
    let m = parse(text).model;
    assert_eq!((m.junctions.len(), m.pipes.len()), (1, 1));
    assert!(write(&m).contains("[SCADA]\n a b c"));
    assert_eq!(parse(&write(&m)).model, m);
    assert!(EpanetEngine::run(&m).is_ok());
}

#[test]
fn renaming_and_deleting_keep_the_two_name_spaces_apart() {
    // A junction and a pipe may share a name.
    let text = "[JUNCTIONS]\n A 10\n B 10 2\n[RESERVOIRS]\n R 50\n[PIPES]\n A R A 100 100 130\n X A B 100 100 130\n\
                [CONTROLS]\n LINK A CLOSED IF NODE A ABOVE 20\n[RULES]\nRULE 1\nIF NODE A PRESSURE ABOVE 5\nTHEN PIPE A STATUS IS CLOSED\n";
    let mut m = parse(text).model;
    m.rename_node("A", "N1").unwrap();
    assert_eq!(m.controls, ["LINK A CLOSED IF NODE N1 ABOVE 20"]);
    assert_eq!(m.rules[0].lines, ["IF NODE N1 PRESSURE ABOVE 5", "THEN PIPE A STATUS IS CLOSED"]);
    assert_eq!((m.pipes[0].id.as_str(), m.pipes[0].end.as_str(), m.pipes[1].start.as_str()), ("A", "N1", "N1"));
    m.rename_link("A", "L1").unwrap();
    assert_eq!(m.controls, ["LINK L1 CLOSED IF NODE N1 ABOVE 20"]);
    assert!(m.rename_node("N1", "B").is_err() && m.rename_node("N1", "has space").is_err());
    assert!(m.rename_node("N1", &"x".repeat(32)).is_err());

    m.delete(&[ElementRef::new(ElementKind::Junction, "N1")]);
    assert_eq!((m.junctions.len(), m.pipes.len(), m.controls.len(), m.rules.len()), (1, 0, 0, 0));
}

#[test]
fn us_and_metric_pressures() {
    for (units, factor) in [("GPM", 0.4333), ("LPS", 1.0)] {
        let text = format!("[JUNCTIONS]\n J 0 0\n[RESERVOIRS]\n R 100\n[PIPES]\n P R J 10 100 130\n[OPTIONS]\n UNITS {units}\n HEADLOSS H-W\n[END]\n");
        let r = EpanetEngine::run(&parse(&text).model).unwrap();
        let p = r.node_value("J", NodeParameter::Pressure, 0).unwrap();
        assert!((p - 100.0 * factor).abs() < 0.02, "{units}: {p}");
    }
}

#[test]
fn a_gpv_without_a_curve_stays_without_one() {
    let mut m = EpanetModel::default();
    m.valves.push(Valve { id: "V".into(), start: "A".into(), end: "B".into(), diameter: 100.0, kind: ValveType::Gpv, minor_loss: 2.5, ..Default::default() });
    m.junctions = ["A", "B"].map(|id| Junction { id: id.into(), ..Default::default() }).into();
    let back = parse(&write(&m)).model;
    assert_eq!((back.valves[0].curve.as_str(), back.valves[0].minor_loss), ("", 2.5));
}

#[test]
fn remarks_in_controls_and_rules_are_kept() {
    let text = "[JUNCTIONS]\n J 0 1\n K 0 1\n[RESERVOIRS]\n R 100\n[PIPES]\n P R J 10 100 130\n Q J K 10 100 130\n[CONTROLS]\n\
                ; night tariff, LINK Q\n LINK P  CLOSED AT TIME 2 ; pump room\n LINK Q OPEN AT TIME 1\n\n[RULES]\n; keeps J supplied\n\
                RULE 1 ; agreed in 2024\nIF SYSTEM TIME > 3\n; see NODE J\nTHEN PIPE P STATUS IS OPEN ; again\n; end\n\nRULE 2\n\
                IF SYSTEM TIME > 5\nTHEN PIPE Q STATUS IS OPEN\n[OPTIONS]\n UNITS LPS\n HEADLOSS H-W\n[TIMES]\n DURATION 6\n[END]\n";
    let first = parse(text);
    assert!(first.issues.is_empty(), "{:?}", first.issues);
    let mut m = parse(&write(&first.model)).model;
    assert_eq!((&m.controls, &m.rules), (&first.model.controls, &first.model.rules));
    assert_eq!(m.controls, ["; night tariff, LINK Q", "LINK P CLOSED AT TIME 2 ; pump room", "LINK Q OPEN AT TIME 1"]);
    assert_eq!(m.rules[0].name, "1");
    let lines = ["; keeps J supplied", "; agreed in 2024", "IF SYSTEM TIME > 3", "; see NODE J", "THEN PIPE P STATUS IS OPEN ; again", "; end"];
    assert_eq!(m.rules[0].lines, lines);
    let r = EpanetEngine::run(&m).unwrap();
    let flow = |i| r.link_value("P", LinkParameter::Flow, i).unwrap();
    assert!(flow(0) > 1.0 && flow(2).abs() < 0.1 && flow(4) > 1.0);
    // A name in a remark is no reference.
    m.delete(&[ElementRef::new(ElementKind::Pipe, "Q")]);
    assert_eq!((m.controls.len(), m.rules.len()), (2, 1));
}
