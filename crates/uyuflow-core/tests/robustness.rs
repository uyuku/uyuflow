//! Large networks, damaged files and awkward paths.

use std::path::{Path, PathBuf};
use std::time::Instant;

use uyuflow_core::cancel::Job;
use uyuflow_core::epanet::{self, EpanetEngine, NodeParameter};
use uyuflow_core::swmm::{self, SwmmEngine};

fn samples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/samples")
}

/// Looped grid with `n` × `n` junctions.
fn grid(n: usize) -> String {
    let mut s = String::from("[JUNCTIONS]\n");
    let id = |i: usize, j: usize| format!("N{i}_{j}");
    for i in 0..n {
        for j in 0..n {
            s += &format!("{} {} 0.05\n", id(i, j), (i * 7 + j * 3) % 20);
        }
    }
    s += "[RESERVOIRS]\nR 90\n[PIPES]\nPR R N0_0 100 800 130\n";
    for i in 0..n {
        for j in 0..n {
            for (di, dj, name) in [(0, 1, 'H'), (1, 0, 'V')] {
                if i + di < n && j + dj < n {
                    s += &format!("{name}{i}_{j} {} {} 100 250 130\n", id(i, j), id(i + di, j + dj));
                }
            }
        }
    }
    s += "[OPTIONS]\nUNITS LPS\nHEADLOSS H-W\n[TIMES]\nDURATION 24\nHYDRAULIC TIMESTEP 1:00\n[COORDINATES]\nR -100 0\n";
    for i in 0..n {
        for j in 0..n {
            s += &format!("{} {} {}\n", id(i, j), j * 100, i * 100);
        }
    }
    s + "[END]\n"
}

#[test]
fn a_network_of_ten_thousand_pipes_loads_and_runs() {
    let text = grid(71);
    let t = Instant::now();
    let m = epanet::inp::parse(&text).model;
    assert_eq!((m.junctions.len(), m.pipes.len()), (5041, 9941));
    assert_eq!(epanet::inp::parse(&epanet::inp::write(&m)).model, m);
    let files = t.elapsed();
    let r = EpanetEngine::run(&m).unwrap();
    assert_eq!(r.times.len(), 25);
    assert!(r.node_value("N70_70", NodeParameter::Pressure, 24).unwrap() > 0.0);
    // Generous: a quadratic lookup anywhere would take minutes.
    assert!(files.as_secs_f64() < 10.0, "reading and writing took {files:?}");
}

#[test]
fn deleting_many_elements_is_quick() {
    let mut m = epanet::inp::parse(&grid(71)).model;
    let half: Vec<_> = m.junctions.iter().step_by(2).map(|j| epanet::ElementRef::new(epanet::ElementKind::Junction, &j.id)).collect();
    let t = Instant::now();
    m.delete(&half);
    assert!(t.elapsed().as_secs_f64() < 5.0, "{:?}", t.elapsed());
    // In a chequerboard every pipe loses one end.
    assert_eq!((m.junctions.len(), m.pipes.len()), (2520, 0));
}

#[test]
fn a_run_can_be_cancelled() {
    let m = epanet::inp::parse(&grid(40)).model;
    let job = Job::default();
    job.cancel();
    assert!(EpanetEngine::run_job(&m, &job).is_err());
    let s = swmm::inp::read(&samples().join("uyuflow_SWMM_Showcase.inp")).unwrap().model;
    assert!(SwmmEngine::run_job(&s, None, &job).is_err());
    // The engine must be usable again afterwards.
    assert!(SwmmEngine::run(&s).is_ok());
}

#[test]
fn turkish_and_long_paths() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Şebeke projeleri – İçme suyu ğüşıöç").join("alt klasör");
    std::fs::create_dir_all(&folder).unwrap();
    let m = epanet::inp::read(&samples().join("Net1.inp")).unwrap().model;
    let path = folder.join("Kâğıthane 1. etap.inp");
    epanet::inp::save(&m, &path).unwrap();
    assert_eq!(epanet::inp::read(&path).unwrap().model, m);

    let s = swmm::inp::read(&samples().join("uyuflow_SWMM_Showcase.inp")).unwrap().model;
    let path = folder.join("yağmur suyu.inp");
    swmm::inp::save(&s, &path).unwrap();
    let back = swmm::inp::read(&path).unwrap().model;
    assert_eq!(back, s);
    assert!(SwmmEngine::run_job(&back, Some(&folder), &Job::default()).is_ok());
}

/// Cut, garbled and wrongly typed files must never panic, and what is read must be writable.
#[test]
fn damaged_files_do_not_panic() {
    let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
    let mut random = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    for name in ["Net1.inp", "Net2.inp", "uyuflow_EPANET_Showcase.inp", "uyuflow_SWMM_Showcase.inp"] {
        let bytes = std::fs::read(samples().join(name)).unwrap();
        for round in 0..60 {
            let mut b = bytes.clone();
            match round % 3 {
                0 => b.truncate(random(b.len())),
                1 => (0..40).for_each(|_| {
                    let i = random(b.len());
                    b[i] = random(256) as u8;
                }),
                _ => {
                    let (i, n) = (random(b.len() - 400), random(400));
                    b.drain(i..i + n);
                }
            }
            let text = uyuflow_core::util::decode_text(&b);
            let e = epanet::inp::parse(&text);
            epanet::inp::parse(&epanet::inp::write(&e.model));
            let s = swmm::inp::parse(&text);
            swmm::inp::parse(&swmm::inp::write(&s.model));
        }
    }
    for text in ["", "\0\0\0", "[", "[]", "[TITLE", "\u{feff}", ";only a comment", "[JUNCTIONS]\n\"\n"] {
        assert!(epanet::inp::parse(text).model.is_empty());
        assert!(swmm::inp::parse(text).model.is_empty());
    }
}

/// Broken models must give a readable error, not a crash of the engine.
#[test]
fn engines_refuse_impossible_networks() {
    let base = "[OPTIONS]\nUNITS LPS\nHEADLOSS H-W\n[END]\n";
    for (text, word) in [
        ("[JUNCTIONS]\nJ 0 1\nK 0 1\n[PIPES]\nP J K 10 100 100\n", "no tanks"),
        ("[RESERVOIRS]\nR 10\n", "node"),
        ("[JUNCTIONS]\nJ 0 1\nK 0 1\n[RESERVOIRS]\nR 10\n[PIPES]\nP R J 10 100 100\n", "K"),
        ("[JUNCTIONS]\nJ 0 1\n[RESERVOIRS]\nR 10\n[PIPES]\nP R J 0 100 100\n", "P"),
    ] {
        let m = epanet::inp::parse(&format!("{text}{base}")).model;
        match EpanetEngine::run(&m) {
            Ok(r) => assert!(!r.warnings.is_empty(), "{text:?} ran without a word"),
            Err(e) => assert!(format!("{e} {}", e.report).contains(word), "{text:?}: {e} {}", e.report),
        }
    }
    let loose = "[OPTIONS]\nFLOW_UNITS CMS\n[JUNCTIONS]\nJ1 1 2\n[CONDUITS]\n";
    let e = SwmmEngine::run(&swmm::inp::parse(loose).model).unwrap_err();
    assert!(!e.to_string().is_empty());
}
