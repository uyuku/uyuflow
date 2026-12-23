//! The written file is read back pair by pair; nothing here trusts the writer.

use std::collections::{BTreeMap, HashMap, HashSet};

use super::*;
use crate::epanet::{EpanetEngine, Junction, Pipe, PipeStatus};
use crate::export::boq::UnitRates;
use crate::geo::osm::{Building, BuildingUse, Way};
use crate::swmm::SwmmEngine;

const NET1: &str = include_str!("../../../../../assets/samples/Net1.inp");
const NET3: &str = include_str!("../../../../../assets/samples/Net3.inp");
const WATER: &str = include_str!("../../../../../assets/samples/uyuflow_EPANET_Showcase.inp");
const SEWER: &str = include_str!("../../../../../assets/samples/uyuflow_SWMM_Showcase.inp");
const UTM36: Crs = Crs::Utm { zone: 36, north: true };

#[derive(Debug, Clone)]
struct Object {
    kind: String,
    section: String,
    pairs: Vec<(i32, String)>,
}

impl Object {
    fn get(&self, code: i32) -> Option<&str> {
        self.pairs.iter().find(|p| p.0 == code).map(|p| p.1.as_str())
    }

    fn num(&self, code: i32) -> f64 {
        self.get(code).unwrap().parse().unwrap()
    }

    fn all(&self, code: i32) -> Vec<f64> {
        self.pairs.iter().filter(|p| p.0 == code).map(|p| p.1.parse().unwrap()).collect()
    }

    fn at(&self) -> Point2 {
        Point2::new(self.num(10), self.num(20))
    }

    fn text(&self) -> String {
        decode(self.get(1).unwrap_or_default())
    }

    fn layer(&self) -> &str {
        self.get(8).unwrap_or_default()
    }
}

fn decode(text: &str) -> String {
    let mut parts = text.split("\\U+");
    let mut out = parts.next().unwrap_or_default().to_owned();
    for p in parts {
        out.push(char::from_u32(u32::from_str_radix(&p[..4], 16).unwrap()).unwrap());
        out.push_str(&p[4..]);
    }
    out
}

/// Character of a byte in Windows code page 1254, the letters where it differs from Latin-1.
fn turkish(b: u8) -> char {
    match b {
        0xD0 => 'Ğ',
        0xDD => 'İ',
        0xDE => 'Ş',
        0xF0 => 'ğ',
        0xFD => 'ı',
        0xFE => 'ş',
        0x80..0xA0 => panic!("byte {b:#x} is not expected here"),
        b => char::from(b),
    }
}

/// Splits the file into objects and checks what every reader relies on.
fn read(data: &[u8]) -> Vec<Object> {
    let text: String = data.iter().map(|b| turkish(*b)).collect();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len() % 2, 0, "codes and values come in pairs");
    let mut objects: Vec<Object> = Vec::new();
    let (mut section, mut order) = (String::new(), Vec::new());
    for p in lines.chunks(2) {
        let (code, value) = (p[0].trim().parse::<i32>().unwrap(), p[1].to_owned());
        if code == 0 {
            objects.push(Object { kind: value.clone(), section: section.clone(), pairs: Vec::new() });
            if value == "ENDSEC" {
                section.clear();
            }
            continue;
        }
        let o = objects.last_mut().unwrap();
        if o.kind == "SECTION" && code == 2 {
            section = value.clone();
            order.push(section.clone());
        }
        if (10..60).contains(&code) || (140..150).contains(&code) {
            assert!(
                value.parse::<f64>().unwrap().is_finite() && value.contains('.') && !value.contains(['e', 'E']),
                "{code} {value}"
            );
        }
        o.pairs.push((code, value));
    }
    assert_eq!(order, ["HEADER", "CLASSES", "TABLES", "BLOCKS", "ENTITIES", "OBJECTS"]);
    assert_eq!(objects.last().unwrap().kind, "EOF");

    let mut handles = HashSet::new();
    let hex = |s: &str| u32::from_str_radix(s, 16).unwrap();
    for o in objects.iter().filter(|o| !matches!(o.section.as_str(), "" | "HEADER" | "CLASSES")) {
        if let Some(h) = o.get(if o.kind == "DIMSTYLE" { 105 } else { 5 }) {
            assert!(handles.insert(hex(h)), "handle {h} used twice");
        } else {
            assert!(matches!(o.kind.as_str(), "SECTION" | "ENDSEC" | "ENDTAB"), "{} without a handle", o.kind);
        }
    }
    let seed = objects.iter().find(|o| o.section.is_empty() && o.pairs.iter().any(|p| p.1 == "$HANDSEED")).unwrap();
    assert!(handles.iter().all(|h| *h < hex(seed.get(5).unwrap())));

    let names = |kind: &str| -> HashSet<String> {
        let table = objects.iter().filter(|o| o.section == "TABLES" && o.kind == kind);
        table.map(|o| o.get(2).unwrap().to_owned()).collect()
    };
    let (layers, types, styles, records) = (names("LAYER"), names("LTYPE"), names("STYLE"), names("BLOCK_RECORD"));
    let blocks: HashSet<String> =
        objects.iter().filter(|o| o.kind == "BLOCK").map(|o| o.get(2).unwrap().to_owned()).collect();
    assert_eq!(blocks, records);
    for o in objects.iter().filter(|o| !matches!(o.section.as_str(), "" | "HEADER" | "CLASSES")) {
        for (code, value) in &o.pairs {
            match code {
                330 | 340 | 350 | 390 => {
                    assert!(hex(value) == 0 || handles.contains(&hex(value)), "{} points to {value}", o.kind)
                }
                _ => {}
            }
        }
        if matches!(o.section.as_str(), "BLOCKS" | "ENTITIES") && o.get(8).is_some() {
            assert!(layers.contains(o.layer()), "layer {}", o.layer());
            assert!(o.get(6).is_none_or(|t| types.contains(t)));
            assert!(o.get(7).is_none_or(|t| styles.contains(t)));
            assert!(o.kind != "INSERT" || blocks.contains(o.get(2).unwrap()));
        }
    }
    // Announced and actual table sizes.
    let mut table: Option<(usize, usize, String)> = None;
    for o in objects.iter().filter(|o| o.section == "TABLES") {
        match (o.kind.as_str(), &mut table) {
            ("TABLE", t) => *t = Some((o.get(70).unwrap().parse().unwrap(), 0, o.get(2).unwrap().to_owned())),
            ("ENDTAB", t) => {
                let (said, found, name) = t.take().unwrap();
                assert_eq!(said, found, "table {name}");
            }
            (_, Some(t)) => t.1 += 1,
            _ => {}
        }
    }
    // Attributes follow their insertion, end with SEQEND and are defined in the block.
    let mut defined: HashMap<String, Vec<String>> = HashMap::new();
    let mut block = String::new();
    for o in objects.iter().filter(|o| o.section == "BLOCKS") {
        match o.kind.as_str() {
            "BLOCK" => block = o.get(2).unwrap().to_owned(),
            "ATTDEF" => defined.entry(block.clone()).or_default().push(o.get(2).unwrap().to_owned()),
            _ => {}
        }
    }
    let entities: Vec<&Object> = objects.iter().filter(|o| o.section == "ENTITIES").collect();
    for (i, o) in entities.iter().enumerate().filter(|(_, o)| o.kind == "INSERT" && o.get(66).is_some()) {
        let tags: Vec<String> =
            entities[i + 1..].iter().take_while(|a| a.kind == "ATTRIB").map(|a| a.get(2).unwrap().to_owned()).collect();
        assert_eq!(entities[i + 1 + tags.len()].kind, "SEQEND");
        assert_eq!(entities[i + 1 + tags.len()].get(330), o.get(5));
        let known = &defined[o.get(2).unwrap()];
        assert!(tags.iter().all(|t| known.contains(t)), "{tags:?} against {known:?}");
    }
    objects
}

/// Insertions of a block that carry data, that is, without those of the legend.
fn placed<'a>(o: &'a [Object], block: &str) -> Vec<&'a Object> {
    o.iter().filter(|o| o.kind == "INSERT" && o.get(2) == Some(block) && o.get(66).is_some()).collect()
}

/// Lines with extended data, by the value of `ID`.
fn lines(o: &[Object]) -> BTreeMap<String, &Object> {
    let id = |o: &Object| {
        o.pairs
            .iter()
            .find_map(|p| (p.0 == 1000).then(|| decode(&p.1)).and_then(|t| t.strip_prefix("ID=").map(str::to_owned)))
    };
    o.iter().filter(|o| o.kind == "LWPOLYLINE").filter_map(|o| Some((id(o)?, o))).collect()
}

fn texts(o: &[Object]) -> Vec<String> {
    o.iter().filter(|o| o.kind == "TEXT").map(Object::text).collect()
}

fn water(text: &str) -> EpanetModel {
    crate::epanet::inp::parse(text).model
}

fn sewer(text: &str) -> SwmmModel {
    crate::swmm::inp::parse(text).model
}

fn plain(m: &EpanetModel, crs: Option<&Crs>, o: &DxfOptions) -> DxfDrawing {
    export_epanet(m, None, crs, None, o, &Job::default()).unwrap()
}

/// SI units.
fn two_junctions(length: f64) -> EpanetModel {
    let mut m = EpanetModel {
        junctions: vec![
            Junction::new("Çeşme-ğüİıÖ", Point2::new(486_000.123_456_789, 4_420_000.1), 850.25),
            Junction::new("J2", Point2::new(486_000.123_456_789 + length, 4_420_000.1), 849.0),
        ],
        pipes: vec![Pipe {
            id: "P1".into(),
            start: "Çeşme-ğüİıÖ".into(),
            end: "J2".into(),
            length,
            diameter: 200.0,
            ..Pipe::default()
        }],
        ..EpanetModel::default()
    };
    m.hydraulics.flow_units = crate::units::FlowUnit::Lps;
    m
}

#[test]
fn every_element_of_the_samples_is_drawn_once() {
    for text in [NET1, NET3, WATER] {
        let m = water(text);
        let o = read(&plain(&m, None, &DxfOptions::default()).data);
        for (block, n) in [
            ("UYU_JUNCTION", m.junctions.len()), ("UYU_RESERVOIR", m.reservoirs.len()), ("UYU_TANK", m.tanks.len()),
            ("UYU_PUMP", m.pumps.len()), ("UYU_VALVE", m.valves.len()),
        ] {
            assert_eq!(placed(&o, block).len(), n, "{block}");
        }
        assert_eq!(lines(&o).len(), m.pipes.len() + m.pumps.len() + m.valves.len());
        let map_texts: Vec<&Object> = o.iter().filter(|o| o.kind == "TEXT" && o.layer() == "UYU_LABELS_MAP").collect();
        assert_eq!(map_texts.len(), m.labels.len());
    }
    let m = sewer(SEWER);
    let o = read(&export_swmm(&m, None, None, None, &DxfOptions::default(), &Job::default()).unwrap().data);
    for (block, n) in [
        ("UYU_MANHOLE", m.junctions.len()), ("UYU_OUTFALL", m.outfalls.len()), ("UYU_STORAGE", m.storages.len()),
        ("UYU_DIVIDER", m.dividers.len()), ("UYU_PUMP", m.pumps.len()), ("UYU_ORIFICE", m.orifices.len()),
        ("UYU_WEIR", m.weirs.len()), ("UYU_OUTLET", m.outlets.len()),
        ("UYU_RAINGAGE", m.rain_gages.iter().filter(|g| g.position.is_some()).count()),
    ] {
        assert_eq!(placed(&o, block).len(), n, "{block}");
    }
    let areas =
        o.iter().filter(|o| o.kind == "LWPOLYLINE" && o.layer() == "UYU_SUBCATCHMENTS" && o.get(70) == Some("1"));
    assert_eq!(areas.count(), m.subcatchments.iter().filter(|c| c.polygon.len() >= 3).count());
}

#[test]
fn coordinates_and_names_survive_exactly() {
    let mut m = two_junctions(250.0);
    m.pipes[0].vertices = vec![Point2::new(486_100.0, 4_420_050.000_000_1)];
    m.pipes[0].status = PipeStatus::Closed;
    let o = read(&plain(&m, Some(&UTM36), &DxfOptions::default()).data);
    let at: Vec<Point2> = placed(&o, "UYU_JUNCTION").iter().map(|j| j.at()).collect();
    assert_eq!(at, m.junctions.iter().map(|j| Point2::new(j.x, j.y)).collect::<Vec<_>>());
    let lines = lines(&o);
    let pipe = lines["P1"];
    assert_eq!(pipe.all(10), [486_000.123_456_789, 486_100.0, 486_250.123_456_789]);
    assert_eq!(pipe.all(20)[1], 4_420_050.000_000_1);
    assert_eq!(pipe.get(6), Some("DASHED"), "closed pipe");
    assert!(texts(&o).contains(&"Çeşme-ğüİıÖ".to_owned()));
    assert!(o.iter().any(|a| a.kind == "ATTRIB" && a.get(2) == Some("ELEVATION") && a.text() == "850.25"));
}

#[test]
fn text_is_neutralised() {
    assert_eq!(writer::encode("Ø200 ş\r\n^J 5%%d"), "Ø200 ş  ^ J 5% %d");
    assert_eq!(writer::encode("水a😀Þ"), "\\U+6C34a?\\U+00DE");
}

#[test]
fn the_drawing_says_which_coordinates_it_has() {
    let m = two_junctions(250.0);
    let head = |o: &[Object], name: &str| {
        let pairs = &o.iter().find(|o| o.pairs.iter().any(|p| p.1 == "$ACADVER")).unwrap().pairs;
        pairs[pairs.iter().position(|p| p.1 == name).unwrap() + 1].1.clone()
    };
    let o = read(&plain(&m, None, &DxfOptions::default()).data);
    let all = texts(&o).join(" ");
    assert!(all.contains("NOT SET") && all.contains("if one drawing unit is 1 m") && all.contains("X 486"));
    assert_eq!((head(&o, "$ACADVER"), head(&o, "$INSUNITS")), ("AC1015".into(), "0".into()));
    assert!(!o.iter().any(|o| o.kind == "INSERT" && o.get(2) == Some("UYU_NORTH")), "north is unknown");

    let o = read(&plain(&m, Some(&UTM36), &DxfOptions::default()).data);
    let all = texts(&o).join(" ");
    assert!(all.contains(&UTM36.display_name()) && all.contains("E 486") && !all.contains("NOT SET"));
    assert_eq!(head(&o, "$INSUNITS"), "6");

    // Degrees are projected; the result is the original UTM position.
    let mut geo = m.clone();
    for j in &mut geo.junctions {
        let g = UTM36.to_geo(Point2::new(j.x, j.y));
        (j.x, j.y) = (g.lon, g.lat);
    }
    let o = read(&plain(&geo, Some(&Crs::Wgs84), &DxfOptions::default()).data);
    let at = placed(&o, "UYU_JUNCTION")[0].at();
    assert!(at.distance(Point2::new(m.junctions[0].x, m.junctions[0].y)) < 1e-3, "{at:?}");
    let wrong = DxfOptions { output_crs: Some(UTM36), ..DxfOptions::default() };
    assert!(matches!(export_epanet(&m, None, None, None, &wrong, &Job::default()), Err(DxfError::Options(_))));
}

#[test]
fn text_size_follows_the_plot_scale() {
    let m = two_junctions(250.0);
    for (scale, height) in [(1000.0, 1.8), (500.0, 0.9)] {
        let d = plain(&m, Some(&UTM36), &DxfOptions { scale: Some(scale), ..DxfOptions::default() });
        let o = read(&d.data);
        let label = o.iter().find(|o| o.kind == "TEXT" && o.layer() == "UYU_LABELS_PIPES").unwrap();
        assert!((label.num(40) - height).abs() < 1e-12);
        assert!(label.text().starts_with("P1  Ø200  L 250 m"), "{}", label.text());
        assert_eq!(d.scale, scale);
    }
}

/// Corners of a text as drawn.
fn slab(o: &Object) -> text::Slab {
    let (h, text) = (o.num(40), o.text());
    let half = text::width(&text) * h / 2.0;
    let angle = o.get(50).map_or(0.0, |a| a.parse::<f64>().unwrap()).to_radians();
    let at = o.at();
    let (dx, dy) = match (o.get(72), o.get(73)) {
        (Some("1"), Some("2")) => (0.0, 0.0),
        (Some("1"), _) => (0.0, h / 2.0),
        (Some("2"), _) => (-half, h / 2.0),
        _ => (half, h / 2.0),
    };
    let (sin, cos) = angle.sin_cos();
    text::Slab {
        center: Point2::new(at.x + dx * cos - dy * sin, at.y + dx * sin + dy * cos),
        dir: (cos, sin),
        half: (half, h / 2.0),
    }
}

#[test]
fn texts_neither_overlap_nor_stand_on_their_head() {
    let results = |m: &EpanetModel| EpanetEngine::run(m).unwrap();
    let view = Some(ResultView { period: Some(0), labels: true, links: None, nodes: None });
    let o = DxfOptions { results: view, ..DxfOptions::default() };
    let mut drawings = Vec::new();
    for text in [NET1, NET3, WATER] {
        let m = water(text);
        drawings.push(export_epanet(&m, Some(&results(&m)), None, None, &o, &Job::default()).unwrap());
    }
    drawings.push(export_swmm(&sewer(SEWER), None, None, None, &DxfOptions::default(), &Job::default()).unwrap());
    for d in drawings {
        let o = read(&d.data);
        // Map labels of the user keep their position, whatever is there.
        let t: Vec<&Object> =
            o.iter().filter(|o| o.kind == "TEXT" && o.section == "ENTITIES" && o.layer() != "UYU_LABELS_MAP").collect();
        assert!(t.len() > 40 && d.labels > 10);
        let boxes: Vec<text::Slab> = t.iter().map(|o| slab(o)).collect();
        for (i, a) in boxes.iter().enumerate() {
            let angle = a.dir.1.atan2(a.dir.0).to_degrees();
            assert!(angle > -90.0 && angle <= 90.0 + 1e-6, "{} at {angle}", t[i].text());
            for (k, b) in boxes.iter().enumerate().skip(i + 1) {
                assert!(!a.overlaps(b), "{:?} covers {:?}", t[i].text(), t[k].text());
            }
        }
    }
}

#[test]
fn missing_prices_are_named_and_given_ones_multiplied() {
    let mut m = two_junctions(250.0);
    let all = texts(&read(&plain(&m, None, &DxfOptions::default()).data));
    assert!(all.iter().any(|t| t == "not priced") && !all.iter().any(|t| t.starts_with("Total")));
    m.settings.rates = UnitRates::example();
    let q = crate::export::boq::for_epanet(&m, &m.settings.design, &m.settings.rates);
    let all = texts(&read(&plain(&m, None, &DxfOptions::default()).data));
    assert!(all.contains(&format!("{:.2}", q.total())), "{}", q.total());
    let none = DxfOptions { boq: false, sheet: false, grid: false, ..DxfOptions::default() };
    assert!(texts(&read(&plain(&m, None, &none).data)).iter().all(|t| !t.contains("priced")));
}

#[test]
fn results_set_arrows_colours_and_legend() {
    let m = water(WATER);
    let r = EpanetEngine::run(&m).unwrap();
    let view = ResultView {
        period: Some(0),
        labels: true,
        links: Some(LinkResult::Velocity),
        nodes: Some(NodeResult::Pressure),
    };
    let o = DxfOptions { results: Some(view), layers_by_diameter: true, ..DxfOptions::default() };
    let d = export_epanet(&m, Some(&r), None, None, &o, &Job::default()).unwrap();
    let drawn = read(&d.data);
    let classes = Classes::new(
        String::new(),
        m.pipes.iter().chain([]).filter_map(|p| r.velocity.get(0, r.link_idx(&p.id)?)).chain(
            m.pumps
                .iter()
                .map(|p| &p.id)
                .chain(m.valves.iter().map(|v| &v.id))
                .filter_map(|id| r.velocity.get(0, r.link_idx(id)?)),
        ),
    )
    .unwrap();
    for (id, line) in lines(&drawn) {
        let v = r.velocity.get(0, r.link_idx(&id).unwrap());
        assert_eq!(line.get(62).unwrap(), classes.color(v).to_string(), "{id}");
        assert!(!line.layer().is_empty());
    }
    // Every arrow lies on a pipe and points with its flow.
    let mut checked = 0;
    for a in
        drawn.iter().filter(|o| o.kind == "INSERT" && o.get(2) == Some("UYU_FLOW") && o.layer() == "UYU_FLOW_ARROWS")
    {
        let hit = m.pipes.iter().find_map(|p| {
            let nodes: HashMap<&str, Point2> = m.nodes().map(|n| (n.id, n.pos)).collect();
            let mut points = vec![nodes[p.start.as_str()]];
            points.extend(&p.vertices);
            points.push(nodes[p.end.as_str()]);
            points.windows(2).find_map(|w| {
                let angle = (w[1].y - w[0].y).atan2(w[1].x - w[0].x);
                (w[0].lerp(w[1], 0.5).distance(a.at()) < 1e-6).then_some((p, angle))
            })
        });
        let Some((p, angle)) = hit else { continue }; // the sign in the legend
        let flow = r.flow.get(0, r.link_idx(&p.id).unwrap()).unwrap();
        let along = (a.get(50).map_or(0.0, |v| v.parse::<f64>().unwrap()).to_radians() - angle).cos();
        assert!(along * flow > 0.0, "{} {flow}", p.id);
        checked += 1;
    }
    assert!(checked > 5, "{checked}");
    let all = texts(&drawn).join("\n");
    assert!(all.contains("Velocity, m/s") && all.contains("Pressure, m") && all.contains("Results at"));

    let late = ResultView { period: Some(9999), ..view };
    let d = export_epanet(
        &m,
        Some(&r),
        None,
        None,
        &DxfOptions { results: Some(late), ..DxfOptions::default() },
        &Job::default(),
    );
    assert!(d.unwrap().notes.iter().any(|n| n.contains("period 10000 does not exist")));
}

#[test]
fn classes_match_their_printed_limits() {
    let c = Classes::new(String::new(), [0.0, 1.0].into_iter()).unwrap();
    assert_eq!(c.limits, [0.2, 0.4, 0.6, 0.8]);
    assert_eq!((c.color(Some(0.2)), c.color(Some(0.199)), c.color(None)), (140, 170, 8));
    assert_eq!(c.rows()[4], (10, "0.80 and above".into()));
    assert_eq!(Classes::new(String::new(), [3.0, 3.0].into_iter()).unwrap().rows().len(), 1);
    assert!(Classes::new(String::new(), [f64::NAN].into_iter()).is_none());
}

#[test]
fn nodes_without_coordinates_are_left_out_and_named() {
    let mut m = two_junctions(250.0);
    m.junctions.push(Junction::new("LOST", Point2::default(), 1.0));
    m.pipes.push(Pipe { id: "P2".into(), start: "J2".into(), end: "LOST".into(), ..m.pipes[0].clone() });
    let d = plain(&m, None, &DxfOptions::default());
    assert_eq!(placed(&read(&d.data), "UYU_JUNCTION").len(), 2);
    let notes = d.notes.join(" ");
    assert!(notes.contains("no coordinates: LOST") && notes.contains("missing: P2"), "{notes}");
}

#[test]
fn refuses_what_it_cannot_draw() {
    let run = |m: &EpanetModel, o: &DxfOptions, job: &Job| export_epanet(m, None, None, None, o, job).map(|_| ());
    assert_eq!(run(&EpanetModel::default(), &DxfOptions::default(), &Job::default()), Err(DxfError::Empty));
    let empty = export_swmm(&SwmmModel::default(), None, None, None, &DxfOptions::default(), &Job::default());
    assert_eq!(empty.map(|_| ()), Err(DxfError::Empty));
    let job = Job::default();
    job.cancel();
    assert_eq!(run(&two_junctions(10.0), &DxfOptions::default(), &job), Err(DxfError::Cancelled));
    let bad = DxfOptions { scale: Some(0.0), ..DxfOptions::default() };
    assert!(matches!(run(&two_junctions(10.0), &bad, &Job::default()), Err(DxfError::Options(_))));
    // A single node has no extent.
    let one = EpanetModel { junctions: vec![Junction::new("A", Point2::new(5.0, 5.0), 0.0)], ..EpanetModel::default() };
    assert_eq!(placed(&read(&plain(&one, None, &DxfOptions::default()).data), "UYU_JUNCTION").len(), 1);
}

#[test]
fn proposals_keep_their_promises_and_stay_apart() {
    // A cross of four mains of 300 m around one node.
    let c = Point2::new(486_000.0, 4_420_000.0);
    let ends = [(300.0, 0.0), (0.0, 300.0), (-300.0, 0.0), (0.0, -300.0)];
    let mut m = EpanetModel { junctions: vec![Junction::new("C", c, 0.0)], ..EpanetModel::default() };
    for (i, (dx, dy)) in ends.into_iter().enumerate() {
        m.junctions.push(Junction::new(format!("E{i}"), Point2::new(c.x + dx, c.y + dy), 0.0));
        let (start, end) = ("C".to_owned(), format!("E{i}"));
        m.pipes.push(Pipe { id: format!("P{i}"), start, end, length: 300.0, diameter: 150.0, ..Pipe::default() });
    }
    // Two houses near the first main, one far from all.
    let house = |x: f64, y: f64| {
        let corner = |dx: f64, dy: f64| UTM36.to_geo(Point2::new(c.x + x + dx, c.y + y + dy));
        let outline = vec![corner(0.0, 0.0), corner(10.0, 0.0), corner(10.0, 10.0), corner(0.0, 10.0)];
        Building { id: 1, usage: BuildingUse::Residential, levels: None, outline, courtyards: Vec::new() }
    };
    let street = Way {
        id: 1,
        class: crate::geo::osm::RoadClass::Residential,
        link: false,
        oneway: false,
        layer: 0,
        name: "Güneş Sokağı".into(),
        width_m: None,
        points: [(-250.0, 12.0), (250.0, 12.0)].map(|(x, y)| (1, UTM36.to_geo(Point2::new(c.x + x, c.y + y)))).to_vec(),
    };
    let map = OsmData {
        ways: vec![street],
        buildings: vec![house(100.0, 20.0), house(200.0, -30.0), house(200.0, 200.0)],
        ..OsmData::default()
    };
    let rules = ProposalRules {
        hydrants: Some(HydrantRule { reach_m: 100.0, min_main_mm: 100.0 }),
        isolation_valves_from_mm: Some(100.0),
        services: Some(ServiceRule { diameter_mm: 32.0, max_length_m: 50.0 }),
    };
    let o = DxfOptions { proposals: rules, scale: Some(1000.0), ..DxfOptions::default() };
    let run = |crs: Option<&Crs>, o: &DxfOptions| export_epanet(&m, None, crs, Some(&map), o, &Job::default()).unwrap();
    let d = run(Some(&UTM36), &o);
    assert_eq!((d.proposals.isolation_valves, d.proposals.service_pipes), (3, 2));
    assert!((d.proposals.service_length_m - 40.0).abs() < 0.1, "{}", d.proposals.service_length_m);
    let drawn = read(&d.data);
    let on =
        |layer: &str, kind: &str| drawn.iter().filter(|o| o.kind == kind && o.layer() == layer).collect::<Vec<_>>();
    assert_eq!((on("UYU_ROADS", "LWPOLYLINE").len(), on("UYU_BUILDINGS_RESIDENTIAL", "LWPOLYLINE").len()), (1, 3));
    assert_eq!(on("UYU_ROAD_NAMES", "TEXT")[0].text(), "Güneş Sokağı");
    assert!(d.notes.iter().any(|n| n.contains("OpenStreetMap")));
    if let Some(out) = std::env::var_os("UYU_DXF_OUT") {
        std::fs::write(std::path::Path::new(&out).join("proposals.dxf"), &d.data).unwrap();
    }
    let hydrants: Vec<Point2> = drawn
        .iter()
        .filter(|o| o.kind == "INSERT" && o.layer() == "UYU_PROPOSED_HYDRANTS" && o.num(10) < c.x + 301.0)
        .map(Object::at)
        .collect();
    assert_eq!(hydrants.len(), d.proposals.hydrants);
    for (dx, dy) in ends {
        for i in 0..=300 {
            let p = Point2::new(c.x + dx * f64::from(i) / 300.0, c.y + dy * f64::from(i) / 300.0);
            assert!(hydrants.iter().any(|h| h.distance(p) <= 100.0), "{p:?}");
        }
    }
    let q = |d: &DxfDrawing| texts(&read(&d.data)).into_iter().filter(|t| t.contains("Water main")).count();
    let none = run(Some(&UTM36), &DxfOptions { proposals: ProposalRules::default(), ..o.clone() });
    assert_eq!((none.proposals, q(&none)), (ProposalCount::default(), q(&d)), "the bill of the model is unchanged");
    let blind = run(None, &o);
    assert_eq!(blind.proposals, ProposalCount::default());
    assert!(blind.notes.iter().any(|n| n.starts_with("Proposals are left out")));
}

#[test]
fn large_networks_take_seconds() {
    let n = 72;
    let id = |x: usize, y: usize| format!("N{x}_{y}");
    let mut m = EpanetModel::default();
    for y in 0..n {
        for x in 0..n {
            m.junctions.push(Junction::new(
                id(x, y),
                Point2::new(486_000.0 + 60.0 * x as f64, 4_420_000.0 + 60.0 * y as f64),
                850.0,
            ));
            for (a, b) in [(x + 1, y), (x, y + 1)] {
                if a < n && b < n {
                    let name = format!("P{}", m.pipes.len());
                    m.pipes.push(Pipe {
                        id: name,
                        start: id(x, y),
                        end: id(a, b),
                        length: 60.0,
                        diameter: 100.0,
                        ..Pipe::default()
                    });
                }
            }
        }
    }
    let start = std::time::Instant::now();
    let d = plain(&m, Some(&UTM36), &DxfOptions { scale: Some(1000.0), ..DxfOptions::default() });
    let took = start.elapsed().as_secs_f64();
    assert!(took < 10.0, "{took:.1} s");
    assert_eq!(placed(&read(&d.data), "UYU_JUNCTION").len(), n * n);
    assert!(d.labels > 9 * n * n / 4, "{} of {}", d.labels, d.labels + d.labels_left_out);
}

/// Writes sample drawings to the folder in `UYU_DXF_OUT`, for a look in a CAD program.
#[test]
#[ignore = "writes files"]
fn write_samples() {
    let Some(out) = std::env::var_os("UYU_DXF_OUT").map(std::path::PathBuf::from) else { return };
    let save = |name: &str, d: DxfDrawing| {
        std::fs::write(out.join(name), &d.data).unwrap();
        println!("{name}: 1:{}, {} labels, {} left out, {:#?}", d.scale, d.labels, d.labels_left_out, d.notes);
    };
    let job = Job::default();
    let view = |links, nodes| Some(ResultView { period: None, labels: true, links: Some(links), nodes: Some(nodes) });
    for (name, text) in [("net1", NET1), ("net3", NET3), ("water", WATER)] {
        let m = water(text);
        save(&format!("{name}.dxf"), plain(&m, None, &DxfOptions::default()));
        let r = EpanetEngine::run(&m).unwrap();
        let o = DxfOptions {
            results: view(LinkResult::Velocity, NodeResult::Pressure),
            layers_by_diameter: true,
            ..DxfOptions::default()
        };
        save(&format!("{name}_results.dxf"), export_epanet(&m, Some(&r), None, None, &o, &job).unwrap());
    }
    let mut m = sewer(SEWER);
    save("sewer.dxf", export_swmm(&m, None, Some(&UTM36), None, &DxfOptions::default(), &job).unwrap());
    let r = SwmmEngine::run(&m).unwrap();
    m.settings.rates = UnitRates::example();
    let o = DxfOptions {
        results: view(LinkResult::Fullness, NodeResult::Depth),
        layers_by_diameter: true,
        ..DxfOptions::default()
    };
    save("sewer_results.dxf", export_swmm(&m, Some(&r), Some(&UTM36), None, &o, &job).unwrap());
}
