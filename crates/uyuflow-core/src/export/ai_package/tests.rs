use std::io::Read;

use super::*;
use crate::epanet::{EpanetEngine, Junction, LinkParameter, NodeParameter, Pipe, PipeStatus, Reservoir};
use crate::geometry::Point2;
use crate::swmm::{
    Conduit, Ground, Manhole, Outfall, RainGage, RainSource, SwmmEngine, SwmmLinkParameter, SwmmNodeParameter,
    TimeSeries, XSection,
};

const NET1: &str = include_str!("../../../../../assets/samples/Net1.inp");
const NET3: &str = include_str!("../../../../../assets/samples/Net3.inp");
const WATER: &str = include_str!("../../../../../assets/samples/uyuflow_EPANET_Showcase.inp");
const SEWER: &str = include_str!("../../../../../assets/samples/uyuflow_SWMM_Showcase.inp");

fn water(text: &str) -> EpanetModel {
    crate::epanet::inp::parse(text).model
}

fn sewer(text: &str) -> SwmmModel {
    crate::swmm::inp::parse(text).model
}

fn options() -> AiPackageOptions {
    AiPackageOptions {
        project: "Köy İçme Suyu 1/2".into(),
        timestamp: "2026-12-23 10:00".into(),
        ..AiPackageOptions::default()
    }
}

fn water_package(m: &EpanetModel, r: Option<&EpanetResults>, o: &AiPackageOptions) -> AiPackage {
    let sim = r.map_or(Simulation::NotRun, Simulation::Done);
    package_epanet(m, sim, None, None, o, &Job::default()).unwrap()
}

fn sewer_package(m: &SwmmModel, r: Option<&SwmmResults>, o: &AiPackageOptions) -> AiPackage {
    let sim = r.map_or(Simulation::NotRun, Simulation::Done);
    package_swmm(m, sim, None, None, o, &Job::default()).unwrap()
}

fn unzip(p: &AiPackage) -> Vec<(String, String)> {
    let mut z = zip::ZipArchive::new(Cursor::new(p.zip.clone())).unwrap();
    let mut out: Vec<(String, String)> = Vec::new();
    for i in 0..z.len() {
        let mut f = z.by_index(i).unwrap();
        let mut text = String::new();
        f.read_to_string(&mut text).unwrap();
        out.push((f.name().unwrap().into_owned(), text));
    }
    assert_eq!(out.iter().map(|(n, t)| (n.clone(), t.len())).collect::<Vec<_>>(), p.files);
    out
}

fn file(p: &AiPackage, name: &str) -> String {
    unzip(p).into_iter().find(|f| f.0 == name).unwrap_or_else(|| panic!("{name} is missing")).1
}

fn json_of(p: &AiPackage) -> Value {
    serde_json::from_str(&file(p, SUMMARY)).unwrap()
}

/// Rows of the element table by kind and name, each as header to cell.
fn cells(p: &AiPackage) -> BTreeMap<(String, String), BTreeMap<String, String>> {
    let text = file(p, ELEMENTS);
    let mut rows = text.lines().map(|line| {
        let (mut out, mut cell, mut quoted) = (Vec::new(), String::new(), false);
        for c in line.chars() {
            match c {
                '"' => quoted = !quoted,
                ',' if !quoted => out.push(std::mem::take(&mut cell)),
                c => cell.push(c),
            }
        }
        out.push(cell);
        out
    });
    let head = rows.next().unwrap();
    let mut out = BTreeMap::new();
    for r in rows {
        assert_eq!(r.len(), head.len(), "{r:?}");
        let old = out.insert((r[0].clone(), r[1].clone()), head.iter().cloned().zip(r).collect());
        assert!(old.is_none());
    }
    out
}

fn names_in(v: &Value) -> Vec<&str> {
    v.as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect()
}

#[test]
fn water_package_agrees_with_the_results() {
    let m = water(WATER);
    let r = EpanetEngine::run(&m).unwrap();
    let p = water_package(&m, Some(&r), &AiPackageOptions { period: Some(0), ..options() });
    let names: Vec<&str> = p.files.iter().map(|f| f.0.as_str()).collect();
    assert_eq!(
        names,
        [INSTRUCTIONS, "Köy_İçme_Suyu_1_2.inp", DIAGNOSTICS, REPORT, ELEMENTS, STANDARDS, SUMMARY, DESIGN_LOG]
    );
    assert_eq!(p.prompt, file(&p, INSTRUCTIONS));
    assert!(names.iter().all(|n| p.prompt.contains(&format!("`{n}`"))));
    assert_eq!(
        p,
        water_package(&m, Some(&r), &AiPackageOptions { period: Some(0), ..options() }),
        "same input, same bytes"
    );
    assert_eq!(water(&file(&p, names[1])), m, "the input file is the network");

    let table = cells(&p);
    assert_eq!(table.len(), m.nodes().count() + m.links().count());
    let t0 = r.time_label(0);
    for j in &m.junctions {
        let row = &table[&("Junction".to_owned(), j.id.clone())];
        let series: Vec<f64> =
            (0..r.periods()).map(|p| r.node_value(&j.id, NodeParameter::Pressure, p).unwrap()).collect();
        let least = series.iter().copied().fold(f64::INFINITY, f64::min);
        assert!((row["Least pressure [m]"].parse::<f64>().unwrap() - least).abs() < 1e-3, "{}", j.id);
        assert!((row[&format!("Pressure at {t0} [m]")].parse::<f64>().unwrap() - series[0]).abs() < 1e-3);
        let first = series.iter().position(|v| *v == least).unwrap();
        assert_eq!(row["Time of least pressure"], r.time_label(first));
        assert_eq!((row["Length [m]"].as_str(), row["Greatest velocity [m/s]"].as_str()), ("", ""), "not applicable");
    }
    let v = json_of(&p);
    let limit = v["maxVelocityLimit"].as_f64().unwrap();
    let fast: Vec<&str> = m
        .pipes
        .iter()
        .filter(|p| p.status != PipeStatus::Closed)
        .filter(|p| (0..r.periods()).any(|t| r.link_value(&p.id, LinkParameter::Velocity, t).unwrap() > limit))
        .map(|p| p.id.as_str())
        .collect();
    assert_eq!(names_in(&v["highVelocityPipeIDs"]), fast);
    assert_eq!(v["simulated"], true);
    assert!(
        v["lowFirePressureNodeIDs"].is_null() && v["oldWaterNodeIDs"].is_null(),
        "not evaluated is not 'no violation'"
    );
    let report = file(&p, REPORT);
    assert_eq!(report.lines().filter(|l| l.starts_with(&format!("| {t0} |"))).count(), 1);
}

#[test]
fn sewer_package_agrees_with_the_results() {
    let m = sewer(SEWER);
    let r = SwmmEngine::run(&m).unwrap();
    let o = AiPackageOptions { period: Some(0), ..options() };
    let p = sewer_package(&m, Some(&r), &o);
    assert_eq!(p.files.len(), 8);
    assert_eq!(p.zip, sewer_package(&m, Some(&r), &o).zip);
    let table = cells(&p);
    let (c, t0) = (&m.conduits[0].id, r.time_label(0));
    let first = &table[&("Conduit".to_owned(), c.clone())];
    let shown = |head: String| first[&head].parse::<f64>().unwrap();
    assert!((shown(format!("d/D at {t0} [-]")) - r.link_fullness(c, 0).unwrap()).abs() < 1e-3);
    let flow = r.link_value(c, SwmmLinkParameter::Flow, 0).unwrap();
    assert!((shown(format!("Flow (negative = To to From) at {t0} [L/s]")) - flow).abs() < 1e-3);
    assert_eq!(table.len(), m.node_count() + m.link_count() + m.subcatchments.len());
    for n in m.nodes().filter(|n| n.kind == crate::swmm::SwmmElementKind::Junction) {
        let depth = r.max_node_value(n.id, SwmmNodeParameter::Depth).unwrap();
        let row = &table[&("Manhole".to_owned(), n.id.to_owned())];
        assert!((row["Greatest water depth [m]"].parse::<f64>().unwrap() - depth).abs() < 1e-3);
    }
    let v = json_of(&p);
    let limit = m.settings.design.value(crate::analysis::standards::Criterion::MaxFullness).unwrap();
    let closed = m.conduits.iter().filter(|c| !c.section.shape.is_open());
    let full: Vec<&str> = closed
        .filter(|c| (0..r.periods()).any(|t| r.link_fullness(&c.id, t).unwrap() > limit))
        .map(|c| c.id.as_str())
        .collect();
    assert_eq!(names_in(&v["highFullnessConduitIDs"]), full);
    assert!(!full.is_empty());
    let flow = m
        .conduits
        .iter()
        .flat_map(|c| r.link_series(SwmmLinkParameter::Flow).column(r.link_idx(&c.id).unwrap()))
        .fold(0.0f64, |a, b| a.max(b.abs()));
    let said = v["statistics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["statistic"].as_str().unwrap().starts_with("Greatest flow"))
        .unwrap();
    assert!(
        (said["value"].as_f64().unwrap().abs() - flow).abs() < 1e-3
            && said["unit"] == "L/s"
            && said["time"].is_string()
    );
    let report = file(&p, REPORT);
    assert!(report.contains("Continuity errors"));
    // Ponded water returns, so the engine counts no loss while manholes flood.
    let mut lines = report
        .lines()
        .skip_while(|l| !l.starts_with("| Time |"))
        .map(|l| l.split('|').map(str::trim).collect::<Vec<_>>());
    let head = lines.next().unwrap();
    let column = |name: &str| head.iter().position(|h| h.starts_with(name)).unwrap();
    let row = lines.find(|l| l[1] == "1:45").unwrap();
    let period = (0..r.periods()).find(|&t| r.time_label(t) == "1:45").unwrap();
    let nodes = m.nodes().filter(|n| n.kind != crate::swmm::SwmmElementKind::Outfall);
    let sum: f64 = nodes.map(|n| r.node_value(n.id, SwmmNodeParameter::Flooding, period).unwrap()).sum();
    assert!(sum > 100.0 && (row[column("Flooding of all nodes")].parse::<f64>().unwrap() - sum).abs() < 1e-2);
    assert_eq!(row[column("Flooding lost for good")], "0");
}

#[test]
fn every_number_has_a_unit() {
    let m = water(NET3);
    let s = sewer(SEWER);
    for text in
        [file(&water_package(&m, None, &options()), ELEMENTS), file(&sewer_package(&s, None, &options()), ELEMENTS)]
    {
        let texts = ["Kind", "ID", "From", "To", "Initial status", "Setting", "Tag", "Shape", "Barrels", "Details"];
        for h in text.lines().next().unwrap().split(',') {
            assert!(texts.contains(&h) || h.starts_with("Time of") || h.contains(" ["), "{h}");
        }
    }
    // US units: the metric limit is converted. EPANET counts 0.4333 psi per foot of water.
    let v = json_of(&water_package(&m, None, &options()));
    let metric = m.settings.design.value(crate::analysis::standards::Criterion::MinPressure).unwrap();
    assert_eq!(v["pressureUnit"], "psi");
    assert!((v["minOperatingPressureLimit"].as_f64().unwrap() - metric / 0.3048 * 0.4333).abs() < 0.01);
}

#[test]
fn absent_results_are_never_zero() {
    let m = water(NET1);
    let error = SimulationError {
        code: 110,
        message: "cannot solve network hydraulic equations".into(),
        report: "Error 110".into(),
    };
    let failed = package_epanet(&m, Simulation::Failed(&error), None, None, &options(), &Job::default()).unwrap();
    assert!(failed.prompt.contains("FAILED with code 110") && file(&failed, REPORT).contains("Error 110"));
    let idle = water_package(&m, None, &options());
    assert!(idle.prompt.contains("Simulation: not run"));
    for p in [failed, idle] {
        let v = json_of(&p);
        for key in [
            "minObservedPressure",
            "maxObservedVelocity",
            "lowPressureNodeIDs",
            "negativePressureNodeIDs",
            "epanetReportWarnings",
            "reportingPeriods",
        ] {
            assert!(v[key].is_null(), "{key}: {}", v[key]);
        }
        assert!(v["undersizedMainPipeIDs"].is_array(), "needs no simulation");
        assert_eq!(cells(&p)[&("Junction".to_owned(), "10".to_owned())]["Least pressure [psi]"], facts::ABSENT);
        assert!(p.notes.iter().any(|n| n.contains("no results")));
    }
}

#[test]
fn results_of_an_earlier_state_are_noticed() {
    let mut m = water(NET1);
    let r = EpanetEngine::run(&m).unwrap();
    m.junctions.push(Junction::new("NEW", Point2::new(1.0, 1.0), 700.0));
    let p = water_package(&m, Some(&r), &options());
    assert!(p.prompt.contains("1 elements have none"), "{}", p.prompt);
    assert_eq!(json_of(&p)["elementsWithoutResults"], 1);
    assert_eq!(cells(&p)[&("Junction".to_owned(), "NEW".to_owned())]["Least pressure [psi]"], facts::ABSENT);
}

#[test]
fn nothing_private_leaves() {
    let secret = format!("AIza{}", "Q".repeat(35));
    let mut m = sewer(SEWER);
    m.title.push(r"kaynak: C:\Users\ayse.demir\Masaüstü\iş\ağ.inp".into());
    m.options.extra.push(("TEMPDIR".into(), r#""C:\Users\ayse.demir\Temp""#.into()));
    m.settings.rates.source = r"\\sunucu\ayse.demir\fiyat.xlsx".into();
    m.elevation_metadata.source_id = Some("api".into());
    m.elevation_metadata.source_name = format!("https://dem.example/v1?key={secret}");
    m.time_series.push(TimeSeries {
        id: "TSF".into(),
        entries: Vec::new(),
        file: Some("/home/ayse.demir/yağış.dat".into()),
    });
    let source = RainSource::File {
        path: "D:\\ayse.demir\\veri dosyaları\\rain.dat".into(),
        station: "S1".into(),
        units: "MM".into(),
    };
    m.rain_gages.push(RainGage {
        id: "RGF".into(),
        format: "INTENSITY".into(),
        interval: "0:05".into(),
        snow_catch: 1.0,
        source,
        position: None,
    });
    let error = SimulationError {
        code: 303,
        message: r"cannot open C:\Users\ayse.demir\x y\run.inp".into(),
        report: r"file C:\Users\ayse.demir\x y\run.rpt".into(),
    };
    let o = AiPackageOptions {
        question: format!(r"password: hunter2 and C:\Users\ayse.demir\q.txt, {secret}"),
        ..options()
    };
    let p = package_swmm(&m, Simulation::Failed(&error), None, None, &o, &Job::default()).unwrap();
    for (name, text) in unzip(&p) {
        for bad in ["ayse", "Users", "sunucu", "hunter2", &secret, "TEMPDIR", "veri dosyaları"] {
            assert!(!text.contains(bad), "{bad} in {name}");
        }
    }
    // The project settings are encoded in the file; read them back.
    let back = sewer(&file(&p, &p.files[1].0));
    assert_eq!(back.settings.rates.source, "fiyat.xlsx");
    assert!(back.elevation_metadata.source_name.ends_with("key=[removed]"), "{}", back.elevation_metadata.source_name);
    assert_eq!(back.time_series.last().unwrap().file.as_deref(), Some("yağış.dat"));
    for wanted in ["rain.dat (rainfall of gage RGF)", "yağış.dat (time series TSF)"] {
        assert!(p.prompt.contains(wanted), "{wanted}");
    }
    assert!(p.notes.iter().any(|n| n.contains("Folder names")) && p.notes.iter().any(|n| n.contains("access key")));
    // Without anything private the network is packed unchanged.
    let clean = sewer(SEWER);
    assert_eq!(sewer(&file(&sewer_package(&clean, None, &options()), "Köy_İçme_Suyu_1_2.inp")), clean);
}

#[test]
fn only_included_files_are_announced() {
    let o = AiPackageOptions { diagnostics: false, report: false, elements: false, ..options() };
    let p = water_package(&water(NET1), None, &o);
    assert_eq!(p.files.len(), 5);
    for name in [DIAGNOSTICS, REPORT, ELEMENTS] {
        assert!(!p.prompt.contains(name), "{name}");
    }
    assert!(!p.prompt.contains('$') && file(&p, STANDARDS).contains("not priced"), "no invented costs");
}

#[test]
fn findings_and_design_log_are_told_as_given() {
    let m = water(NET1);
    let finding = [ReviewFinding {
        severity: Severity::Error,
        elements: vec!["11".into(), "12".into()],
        text: "Two | parts".into(),
    }];
    let change = |element: &str, what: &str, old: &str, new: &str| {
        let [element, what, old, new] = [element, what, old, new].map(String::from);
        DesignChange { element, what, old, new, reason: "Carries 60 L/s | 1.2 m/s".into() }
    };
    let changes = [change("Pipe 10", "Diameter", "80 mm", "250 mm"), change("Şebeke", "Added", "", "")];
    let pack = |f, c| package_epanet(&m, Simulation::NotRun, f, c, &options(), &Job::default()).unwrap();
    let p = pack(Some(&finding[..]), Some(&changes[..]));
    assert!(file(&p, DIAGNOSTICS).contains("| Error | Two / parts | `11`, `12` |"));
    let log = file(&p, DESIGN_LOG);
    assert!(log.contains("| Pipe 10 | Diameter | 80 mm | 250 mm | Carries 60 L/s / 1.2 m/s |"), "{log}");
    assert!(log.contains("| Şebeke | Added | - | - |"));
    let none = pack(None, None);
    assert!(
        file(&none, DIAGNOSTICS).contains("have not been checked")
            && file(&none, DESIGN_LOG).contains("No log is available")
    );
    let empty = pack(Some(&[]), Some(&[]));
    assert!(file(&empty, DIAGNOSTICS).contains("has no findings"));
    assert!(file(&empty, DESIGN_LOG).contains("changed nothing"));
}

/// Manholes at 100.0 and 99.0 m, ground 102 m; one conduit of 50 m and Ø 0.3 m between them.
fn one_sewer() -> SwmmModel {
    let node = |id: &str, x: f64, invert: f64| Manhole {
        id: id.into(),
        x,
        invert,
        max_depth: 102.0 - invert,
        ground: Ground { raw: Some(102.0), design: None },
        ..Manhole::default()
    };
    SwmmModel {
        junctions: vec![node("A", 0.0, 100.0), node("B", 50.0, 99.0)],
        outfalls: vec![Outfall { id: "O".into(), x: 90.0, invert: 99.5, ..Outfall::default() }],
        conduits: vec![
            Conduit {
                id: "C1".into(),
                from: "A".into(),
                to: "B".into(),
                length: 50.0,
                section: XSection::circular(0.3),
                ..Conduit::default()
            },
            Conduit {
                id: "C2".into(),
                from: "B".into(),
                to: "O".into(),
                length: 40.0,
                section: XSection::circular(0.1),
                ..Conduit::default()
            },
        ],
        ..SwmmModel::default()
    }
}

#[test]
fn geometry_checks_by_hand() {
    use crate::analysis::standards::{Criterion, Override};
    let mut m = one_sewer();
    for (c, value) in
        [(Criterion::SewerCover, 2.0), (Criterion::MaxManholeDepth, 2.5), (Criterion::MinSewerDiameter, 200.0)]
    {
        m.settings.design.overrides.insert(c, Override { value, reference: "contract".into() });
    }
    let p = sewer_package(&m, None, &options());
    let v = json_of(&p);
    // Cover of C1: 102 - 100 - 0.3 = 1.7 m at A; B is 3 m deep; C2 rises by 0.5 m and has 100 mm.
    assert_eq!(names_in(&v["shallowPipeCoverConduitIDs"]), ["C1"]);
    assert_eq!(names_in(&v["deepManholeIDs"]), ["B"]);
    assert_eq!(names_in(&v["adverseSlopeConduitIDs"]), ["C2"]);
    assert_eq!(names_in(&v["undersizedDiameterConduitIDs"]), ["C2"]);
    let row = &cells(&p)[&("Conduit".to_owned(), "C1".to_owned())];
    assert_eq!((row["Cover at start [m]"].as_str(), row["Cover at end [m]"].as_str()), ("1.7", "2.7"));
    assert!((row["Slope [%]"].parse::<f64>().unwrap() - 2.0004).abs() < 1e-3);
    let check =
        v["checks"].as_array().unwrap().iter().find(|c| c["check"] == Criterion::SewerCover.display_name()).unwrap();
    assert_eq!(check["limitSource"], "Set by the engineer: contract");
    assert_eq!((check["worstElement"].as_str(), check["worstValue"].as_f64()), (Some("C1"), Some(1.7)));
}

#[test]
fn greatest_pressure_keeps_its_sign() {
    let mut s = crate::series::Series::new(2);
    s.push_row(&[-50.0, 30.0]);
    s.push_row(&[-10.0, f64::NAN]);
    let on = [("a", 0), ("b", 1)];
    let e = |p| facts::extreme(&s, on.into_iter(), p).map(|e| (e.value, e.element, e.period));
    assert_eq!(e(facts::Pick::Greatest), Some((30.0, "b".into(), 0)));
    assert_eq!(e(facts::Pick::Least), Some((-50.0, "a".into(), 0)));
    assert_eq!(e(facts::Pick::Largest), Some((-50.0, "a".into(), 0)));
}

#[test]
fn long_reports_are_cut_openly() {
    let line = "şşşşşşşşş satır\n";
    let text = line.repeat(20_000);
    let short = shorten(&text);
    assert!(short.len() < 90_000);
    let left_out: usize = short.lines().find_map(|l| l.strip_prefix("[... ")?.split(' ').next()?.parse().ok()).unwrap();
    assert_eq!(left_out + short.lines().filter(|l| *l == line.trim_end()).count(), 20_000);
    assert_eq!(shorten("short\n"), "short");
}

#[test]
fn refuses_empty_and_cancelled() {
    let o = options();
    let run = |m: &EpanetModel, job: &Job| package_epanet(m, Simulation::NotRun, None, None, &o, job).map(|_| ());
    assert_eq!(run(&EpanetModel::default(), &Job::default()), Err(AiPackageError::Empty));
    let job = Job::default();
    job.cancel();
    assert_eq!(run(&water(NET1), &job), Err(AiPackageError::Cancelled));
    assert_eq!(
        package_swmm(&SwmmModel::default(), Simulation::NotRun, None, None, &o, &Job::default()).map(|_| ()),
        Err(AiPackageError::Empty)
    );
    let mut bad = water(NET1);
    bad.junctions[0].elevation = f64::NAN;
    assert!(matches!(run(&bad, &Job::default()), Err(AiPackageError::Model(_))));
    assert_eq!((safe_name("../.."), safe_name(r"a\b:c")), ("network".to_owned(), "a_b_c".to_owned()));
}

#[test]
fn large_networks_take_seconds() {
    let mut m = EpanetModel {
        reservoirs: vec![Reservoir { id: "R".into(), head: 100.0, ..Reservoir::default() }],
        ..EpanetModel::default()
    };
    let mut start = "R".to_owned();
    for i in 0..5000 {
        let id = format!("J{i}");
        m.junctions.push(Junction::new(id.clone(), Point2::new(f64::from(i), 0.0), 10.0));
        m.pipes.push(Pipe {
            id: format!("P{i}"),
            start,
            end: id.clone(),
            length: 10.0,
            diameter: 300.0,
            ..Pipe::default()
        });
        start = id;
    }
    let r = EpanetEngine::run(&m).unwrap();
    let clock = std::time::Instant::now();
    let p = water_package(&m, Some(&r), &options());
    let took = clock.elapsed().as_secs_f64();
    assert!(took < 10.0, "{took:.1} s");
    assert_eq!(cells(&p).len(), 10_001);
}

/// Writes sample packages to the folder in `UYU_AI_OUT`, for reading.
#[test]
#[ignore = "writes files"]
fn write_samples() {
    let Some(out) = std::env::var_os("UYU_AI_OUT").map(std::path::PathBuf::from) else { return };
    let (m, s) = (water(WATER), sewer(SEWER));
    let (r, t) = (EpanetEngine::run(&m).unwrap(), SwmmEngine::run(&s).unwrap());
    let o = AiPackageOptions { period: Some(0), ..options() };
    for (name, p) in [("water", water_package(&m, Some(&r), &o)), ("sewer", sewer_package(&s, Some(&t), &o))] {
        let folder = out.join(name);
        std::fs::create_dir_all(&folder).unwrap();
        for (file, text) in unzip(&p) {
            std::fs::write(folder.join(file), text).unwrap();
        }
        std::fs::write(out.join(format!("{name}.zip")), &p.zip).unwrap();
        println!("{name}: {:?} {:#?}", p.files, p.notes);
    }
}
