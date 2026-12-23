//! SWMM input files: everything the engine reads must be understood, kept and written again.

use uyuflow_core::swmm::inp::{parse, write};
use uyuflow_core::swmm::model::*;
use uyuflow_core::swmm::{SwmmEngine, SwmmLinkParameter, SwmmNodeParameter};
use uyuflow_core::util::decode_text;

/// Object kinds and options that simple readers drop or replace.
const RICH: &str = "\
[TITLE]
Yağmur suyu; 2. etap
[OPTIONS]
FLOW_UNITS           CMS
INFILTRATION         CURVE_NUMBER
FLOW_ROUTING         DYNWAVE
LINK_OFFSETS         ELEVATION
MIN_SLOPE            0
ALLOW_PONDING        NO
SKIP_STEADY_STATE    NO
START_DATE           03/01/2026
START_TIME           00:00:00
REPORT_START_DATE    03/01/2026
REPORT_START_TIME    00:00:00
END_DATE             03/01/2026
END_TIME             04:00:00
REPORT_STEP          00:00:30
WET_STEP             00:01:00
DRY_STEP             00:10:00
ROUTING_STEP         5
INERTIAL_DAMPING     PARTIAL
VARIABLE_STEP        0.75
SURCHARGE_METHOD     SLOT
[EVAPORATION]
CONSTANT 2.5
DRY_ONLY NO
[RAINGAGES]
RG1 INTENSITY 0:10 1.0 TIMESERIES STORM
[SUBCATCHMENTS]
S1 RG1 J1 1.5 60 90 1.2 0
S2 RG1 S1 0.8 20 50 2 0
[SUBAREAS]
S1 0.012 0.15 1.5 4 25 PERVIOUS 30
S2 0.013 0.2 1.5 4 25 OUTLET
[INFILTRATION]
S1 74 0.5 4
S2 70 0.5 4
[JUNCTIONS]
J1 100.0 2.5 0 0.5 20
J2 99.5 3 0 0 0
J3 99.0 3
[OUTFALLS]
O1 98.0 TIDAL TIDE YES
O2 97.5 TIMESERIES STAGE NO
O3 97.0 FIXED 97.2
O4 97.0 FREE
O5 97.0 NORMAL
[DIVIDERS]
D1 98.8 C9 CUTOFF 0.2 3 0 0 0
[STORAGE]
ST1 97.0 4 0.2 TABULAR BASIN 0 0.5
ST2 97.0 3 0 FUNCTIONAL 100 0.5 10 0 0 90 3 0.25
ST3 96.5 3 0 CYLINDRICAL 5 4 0 0 0
[CONDUITS]
C1 J1 J2 50 0.013 100.1 99.6 0 0
C2 j2 J3 50 0.013 99.5 99.0
C3 J3 D1 40 0.015 99.0 98.8
C9 D1 ST1 30 0.013 98.8 97.5
C4 D1 O1 30 0.013 98.8 98.0
[PUMPS]
PU1 st1 ST2 pc1 ON 1.0 0.3
[ORIFICES]
OR1 ST2 ST3 BOTTOM 97.0 0.65 YES 0
[WEIRS]
W1 ST3 O2 SIDEFLOW 98.5 1.84 NO 1 0.5 YES
W2 ST2 O5 V-NOTCH 99.0 1.4 NO
[OUTLETS]
OL1 ST3 O3 96.6 TABULAR/DEPTH RATE YES
OL2 ST2 O4 97.5 FUNCTIONAL/HEAD 0.4 0.5 NO
[XSECTIONS]
C1 EGG 0.6 0 0 0 1
C2 RECT_CLOSED 0.8 0.6 0 0 2
C3 TRAPEZOIDAL 1 1.5 2 2 1
C9 CIRCULAR 0.5 0 0 0 1
C4 IRREGULAR DERE
OR1 CIRCULAR 0.3 0 0 0
W1 RECT_OPEN 0.6 2 0 0
W2 TRIANGULAR 0.6 1.2 0 0
[TRANSECTS]
NC 0.05 0.05 0.035
X1 DERE 4 1 5 0 0 0 0 0
GR 2 0 0 1 0 5 2 6
[LOSSES]
C1 0.5 1.0 0.1 YES 0
[INFLOWS]
J2 FLOW DRY FLOW 1.0 0.5 0.01 DAY
[DWF]
j3 FLOW 0.004 \"DAY\"
[PATTERNS]
DAY HOURLY 1 1 1 1 1 1 1.2 1.4 1.3 1.1 1 1
DAY 1 1 1 1 1 1.1 1.2 1.3 1.2 1.1 1 1
[CURVES]
PC1 PUMP4 0 0 1 0.05
PC1 2 0.1
BASIN STORAGE 0 50 2 80 4 120
RATE RATING 0 0 1 0.05 3 0.1
TIDE TIDAL 0 97 6 98.2 12 97 18 98.2 24 97
[TIMESERIES]
STORM 0:00 0 0:10 20 0:20 60
STORM 0:30 35
STORM 0:40 0
DRY 03/01/2026 00:00 0.01
DRY 03/01/2026 02:00 0.03
STAGE 0 97.6 4 97.9
[CONTROLS]
RULE R1
IF NODE st1 DEPTH > 1.2
THEN PUMP PU1 STATUS = ON
PRIORITY 1
[REPORT]
INPUT NO
CONTROLS YES
SUBCATCHMENTS ALL
NODES ALL
LINKS ALL
[TAGS]
Node J1 bacalı kavşak
[MAP]
DIMENSIONS 0 0 500 400
UNITS Meters
[COORDINATES]
J1 10 100
J2 60 100
J3 110 100
D1 150 100
O1 180 120
O2 260 60
O3 260 20
O4 270 20
O5 280 20
ST1 180 90
ST2 210 90
ST3 240 90
[VERTICES]
C1 30 110
W1 250 80
[Polygons]
S1 0 0
S1 100 0
S1 100 90
S2 100 0
S2 200 0
S2 200 90
[SYMBOLS]
RG1 5 5
";

#[test]
fn every_object_is_understood() {
    let p = parse(RICH);
    assert!(p.issues.is_empty(), "{:?}", p.issues);
    let m = p.model;
    let o = &m.options;
    assert_eq!((o.infiltration, o.link_offsets, o.allow_ponding), (InfiltrationMethod::CurveNumber, LinkOffsets::Elevation, false));
    assert_eq!((o.report_step.as_str(), o.routing_step.as_str()), ("00:00:30", "5"));
    assert!(o.extra.iter().any(|(k, v)| k == "SURCHARGE_METHOD" && v == "SLOT"));

    assert_eq!(m.outfall("O1").unwrap().kind, OutfallKind::Tidal("TIDE".into()));
    assert_eq!(m.outfall("O2").unwrap().kind, OutfallKind::TimeSeries("STAGE".into()));
    assert!(m.outfall("O1").unwrap().gated && !m.outfall("O2").unwrap().gated);
    assert_eq!(m.dividers.len(), 1);
    assert_eq!(m.storage("ST1").unwrap().shape, StorageShape::Tabular("BASIN".into()));
    assert!(matches!(&m.storage("ST3").unwrap().shape, StorageShape::Geometric { keyword, .. } if keyword == "CYLINDRICAL"));

    let shape = |id: &str| m.conduit(id).unwrap().section.clone();
    assert_eq!((shape("C1").shape, shape("C2").barrels, shape("C4").reference.as_str()), (XsectShape::Egg, 2, "DERE"));
    let c1 = m.conduit("C1").unwrap();
    assert_eq!((c1.losses.entry, c1.losses.flap_gate, c1.vertices.len()), (0.5, true, 1));
    // Offsets are elevations in this file: 0.1 m above the inverts.
    let (a, b) = m.conduit_inverts(c1).unwrap();
    assert!((a - 100.1).abs() < 1e-9 && (b - 99.6).abs() < 1e-9);
    assert!((m.conduit_slope(c1).unwrap() - 0.5 / (50.0_f64.powi(2) - 0.25).sqrt()).abs() < 1e-12);

    assert_eq!((m.orifices.len(), m.weirs.len(), m.outlets.len()), (1, 2, 2));
    assert_eq!((m.weirs[1].kind.as_str(), m.weirs[0].vertices.len()), ("V-NOTCH", 1));
    let f = &m.junction("J2").unwrap().inflow;
    assert_eq!((f.time_series.as_str(), f.scale, f.baseline, f.baseline_pattern.as_str()), ("DRY", 0.5, 0.01, "DAY"));

    let s1 = m.subcatchment("S1").unwrap();
    assert_eq!((s1.route_to.as_str(), s1.pct_routed, s1.infiltration.as_slice()), ("PERVIOUS", 30.0, &[74.0, 0.5, 4.0][..]));
    assert_eq!(m.subcatchment("S2").unwrap().outlet, "S1");

    // Several pairs on a line, and dates.
    let series = |id: &str| m.time_series.iter().find(|t| t.id == id).unwrap();
    assert_eq!(series("STORM").entries.len(), 5);
    assert_eq!(series("DRY").entries[1].date.as_deref(), Some("03/01/2026"));
    assert_eq!(m.curve("PC1").unwrap().points.len(), 3);
    assert!(m.report.iter().any(|l| l.to_uppercase().contains("CONTROLS")));
}

#[test]
fn writing_keeps_everything() {
    let m = parse(RICH).model;
    let text = write(&m);
    let again = parse(&text);
    assert!(again.issues.is_empty(), "{:?}", again.issues);
    assert_eq!(again.model, m);
    for word in ["EVAPORATION", "TRANSECTS", "DWF", "CONTROLS", "INERTIAL_DAMPING", "bacalı kavşak", "Yağmur suyu; 2. etap"] {
        assert!(text.contains(word), "{word} was lost");
    }
    assert_eq!(parse(&decode_text(RICH.replace('\n', "\r\n").as_bytes())).model, m);
}

#[test]
fn the_engine_agrees_with_our_reading() {
    let direct = SwmmEngine::run_inp_text(RICH, &Default::default()).unwrap();
    let ours = SwmmEngine::run(&parse(RICH).model).unwrap();
    // 4 h at 30 s.
    assert_eq!((direct.times.len(), ours.times.len()), (480, 480));
    let same = |a: Option<f64>, b: Option<f64>, what: &str| {
        let (a, b) = (a.unwrap(), b.unwrap());
        assert!((a - b).abs() <= 1e-4 * a.abs().max(1.0), "{what}: {a} and {b}");
    };
    for t in (0..480).step_by(37) {
        for id in ["J1", "J3", "ST1", "ST3"] {
            same(direct.node_value(id, SwmmNodeParameter::Depth, t), ours.node_value(id, SwmmNodeParameter::Depth, t), id);
        }
        for id in ["C1", "C4", "W1", "OL1", "PU1"] {
            same(direct.link_value(id, SwmmLinkParameter::Flow, t), ours.link_value(id, SwmmLinkParameter::Flow, t), id);
        }
    }
}

#[test]
fn problems_are_reported() {
    let cases = [
        ("[JUNCTIONS]\nJ1 abc 2\n", "abc"),
        ("[OPTIONS]\nFLOW_UNITS BUCKETS\n", "BUCKETS"),
        ("[JUNCTIONS]\nJ1 1 2\nJ2 0 2\n[CONDUITS]\nC1 J1 J9 10 0.013 0 0\n", "J9"),
        ("[JUNCTIONS]\nJ1 1 2\nJ2 0 2\n[CONDUITS]\nC1 J1 J2 10 0.013 0 0\n[XSECTIONS]\nC1 HEXAGON 1 0 0 0\n", "HEXAGON"),
        ("[JUNCTIONS]\nJ1 1 2\nj1 1 2\n", "j1"),
        ("[TIMESERIES]\nT 0:00 x\n", "x"),
    ];
    for (text, word) in cases {
        let issues: Vec<String> = parse(text).issues.iter().map(ToString::to_string).collect();
        assert!(issues.iter().any(|i| i.contains(word)), "{text:?} gives {issues:?}");
    }
}

#[test]
fn names_ignore_case_and_references_follow() {
    let mut m = parse(RICH).model;
    m.rename(&SwmmElementRef::new(SwmmElementKind::Junction, "J2"), "K2").unwrap();
    assert_eq!((m.conduit("C1").unwrap().to.as_str(), m.conduit("C2").unwrap().from.as_str()), ("K2", "K2"));
    let gone = m.delete(&[SwmmElementRef::new(SwmmElementKind::Junction, "J3")]);
    assert!(gone.len() >= 3, "{gone:?}");
    assert!(m.conduit("C2").is_none() && m.conduit("C3").is_none());
    // The dry weather inflow of the deleted node must not stay behind, or the engine refuses the file.
    let text = write(&m);
    let dwf = text.split("[DWF]").nth(1).map(|t| t.split('[').next().unwrap_or("").to_owned()).unwrap_or_default();
    assert!(!dwf.contains("j3"), "{dwf}");
    // Spelling follows the object, also for curves.
    assert_eq!((m.pumps[0].from.as_str(), m.pumps[0].curve.as_str()), ("ST1", "PC1"));
    m.rename(&SwmmElementRef::new(SwmmElementKind::Storage, "ST1"), "WELL").unwrap();
    assert!(write(&m).contains("IF NODE WELL DEPTH"));
}
