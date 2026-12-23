//! Exchange with GIS, CAD and scripting tools.
//!
//! Export: build one [`Dataset`] from a model and optional results, then hand it to [`kml`],
//! [`geojson`], [`csv`] or [`gpkg`]. Import: scan the file, let the user confirm layers, units and
//! coordinate system, then build; every import returns [`Imported`] with the finished model and an
//! [`ImportReport`] of what was added, skipped or needs attention.

mod build;
pub mod csv;
pub mod dataset;
pub mod dxf_import;
mod dxf_parse;
pub mod fields;
pub mod geojson;
pub mod gpkg;
pub mod gpkg_import;
mod ids;
pub mod kml;
pub mod kml_import;
mod topology;
pub mod wntr;

use std::collections::BTreeMap;

pub use build::{BuildOptions, ZMeaning};
pub use dataset::Dataset;
pub use fields::{Field, Role};

use crate::geo::crs::Crs;

#[derive(Debug, thiserror::Error)]
pub enum GisError {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    /// The file is damaged or is not what its name says.
    #[error("{0}")]
    Invalid(String),
    /// Valid, but a kind of file this application does not read.
    #[error("{0}")]
    Unsupported(String),
    #[error("{0}")]
    Empty(String),
    /// Nothing says where the coordinates belong: ask the user and call again.
    #[error("{0}")]
    CrsRequired(String),
    /// A coordinate system is stated but not implemented, or contradicts the project.
    #[error("{0}")]
    CrsMismatch(String),
    #[error("GeoPackage database error: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("cancelled")]
    Cancelled,
}

/// Where imported coordinates belong. The user answers this; it is never assumed.
#[derive(Debug, Clone, PartialEq)]
pub enum Placement {
    /// A plan without a map position. Coordinates are in the project's length unit.
    Local,
    Crs(Crs),
}

impl Placement {
    pub const fn crs(&self) -> Option<&Crs> {
        match self {
            Self::Local => None,
            Self::Crs(c) => Some(c),
        }
    }
}

pub type Result<T> = std::result::Result<T, GisError>;

/// Outcome of an import: the base model with the additions, and what happened on the way.
#[derive(Debug, Clone)]
pub struct Imported<M> {
    pub model: M,
    pub report: ImportReport,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ImportReport {
    /// IDs of the added elements.
    pub nodes: Vec<String>,
    pub links: Vec<String>,
    pub subcatchments: Vec<String>,
    /// Reason → number of features left out.
    pub skipped: BTreeMap<String, usize>,
    /// What the engineer has to check or complete, most important first.
    pub warnings: Vec<String>,
    /// System of the model's coordinates; `None` = local metres or feet without a map position.
    pub crs: Option<Crs>,
}

impl ImportReport {
    fn skip(&mut self, reason: impl Into<String>, count: usize) {
        if count > 0 {
            *self.skipped.entry(reason.into()).or_default() += count;
        }
    }

    /// Columns of the file whose values were dropped because their names mean nothing here.
    fn warn_unused(&mut self, names: std::collections::BTreeSet<String>) {
        let names: Vec<String> = names.into_iter().filter(|n| !n.trim().is_empty()).collect();
        if !names.is_empty() {
            self.warnings.push(format!("Attributes without a known meaning were not imported: {}", name_list(&names)));
        }
    }

    /// Adds `"{names} {text}"` with at most five names, when there are any.
    fn warn_ids(&mut self, ids: &[String], text: &str) {
        if !ids.is_empty() {
            self.warnings.push(format!("{} {text}", name_list(ids)));
        }
    }

    pub fn skipped_total(&self) -> usize {
        self.skipped.values().sum()
    }

    /// One line for the status bar.
    pub fn summary(&self) -> String {
        let mut s = format!("Imported {} nodes and {} links", self.nodes.len(), self.links.len());
        if !self.subcatchments.is_empty() {
            s += &format!(", {} subcatchments", self.subcatchments.len());
        }
        if self.skipped_total() > 0 {
            s += &format!("; {} features skipped", self.skipped_total());
        }
        if !self.warnings.is_empty() {
            s += &format!("; {} notes to check", self.warnings.len());
        }
        s
    }
}

fn name_list(ids: &[String]) -> String {
    let shown = ids.iter().take(5).map(String::as_str).collect::<Vec<_>>().join(", ");
    if ids.len() > 5 { format!("{shown} and {} more", ids.len() - 5) } else { shown }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cancel::Job;
    use crate::epanet::model::{EpanetModel, HeadlossFormula};
    use crate::geo::crs::GeoCoord;
    use crate::geometry::Point2;
    use crate::swmm::model::{SwmmFlowUnit, SwmmModel};
    use crate::units::FlowUnit;

    fn town(side: usize, crs: &Crs) -> EpanetModel {
        use crate::epanet::model::{Junction, Pipe};
        let mut m = EpanetModel::new_project(FlowUnit::Lps, HeadlossFormula::HazenWilliams);
        let o = crs.from_geo(GeoCoord::new(39.9, 32.8));
        let id = |i: usize, j: usize| format!("Dğ-{i}-{j}");
        for i in 0..side {
            for j in 0..side {
                m.junctions.push(Junction::new(
                    id(i, j),
                    Point2::new(o.x + 60.0 * i as f64, o.y + 60.0 * j as f64),
                    850.0 + i as f64,
                ));
                for (a, b) in [(i + 1, j), (i, j + 1)] {
                    if a < side && b < side {
                        let n = m.pipes.len() + 1;
                        m.pipes.push(Pipe {
                            id: format!("P{n}"),
                            start: id(i, j),
                            end: id(a, b),
                            length: 60.0,
                            ..Pipe::default()
                        });
                    }
                }
            }
        }
        m.settings.crs = Some(crs.clone());
        m
    }

    #[test]
    fn damaged_files_never_panic() {
        let dir = tempfile::tempdir().unwrap();
        let (gp, gp2) = (dir.path().join("a.gpkg"), dir.path().join("b.gpkg"));
        let crs = Crs::turef(33);
        let d = Dataset::epanet(&town(3, &crs), None).unwrap();
        gpkg::write(&d, Some(&crs), &gp).unwrap();
        let kml_text = kml::to_kml(&d, &crs, &kml::KmlOptions::default()).unwrap();
        let line = "0\nLWPOLYLINE\n8\nBORU\n70\n1\n10\n0\n20\n0\n42\n0.5\n10\n9\n20\n5\n10\n3\n20\n8\n0\nSPLINE\n8\nBORU\n71\n2\n40\n0\n40\n0\n40\n0\n\
            40\n1\n40\n1\n40\n1\n10\n0\n20\n0\n10\n5\n20\n5\n10\n9\n20\n0\n0\nINSERT\n8\nBACA\n2\nB\n10\n1\n20\n1\n";
        let dxf = format!(
            "0\nSECTION\n2\nBLOCKS\n0\nBLOCK\n2\nB\n10\n0\n20\n0\n0\nCIRCLE\n8\n0\n10\n0\n20\n0\n40\n1\n0\nENDBLK\n0\nENDSEC\n\
            0\nSECTION\n2\nENTITIES\n{}0\nENDSEC\n0\nEOF\n",
            line.repeat(4)
        );
        let files: [Vec<u8>; 4] =
            [std::fs::read(&gp).unwrap(), kml::to_kmz(&kml_text).unwrap(), kml_text.into_bytes(), dxf.into_bytes()];
        let (o, job, place) = (BuildOptions::default(), Job::default(), Placement::Crs(crs.clone()));
        let water = || EpanetModel::new_project(FlowUnit::Lps, HeadlossFormula::HazenWilliams);
        let mut seed = 7u64;
        let mut random = |n: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as usize % n
        };
        const ROUNDS: usize = 240;
        let mut built = 0;
        for round in 0..ROUNDS {
            let kind = round % 4;
            let mut bytes = files[kind].clone();
            for _ in 0..1 + random(12) {
                let i = random(bytes.len());
                bytes[i] = random(256) as u8;
            }
            if random(4) == 0 {
                bytes.truncate(random(bytes.len()));
            }
            built += usize::from(match kind {
                0 => {
                    std::fs::write(&gp2, &bytes).unwrap();
                    gpkg_import::scan(&gp2)
                        .and_then(|s| gpkg_import::import_epanet(&s, water(), &place, &o, &job))
                        .is_ok()
                }
                1 | 2 => kml_import::parse(&bytes).and_then(|k| k.import_epanet(water(), &crs, &o, &job)).is_ok(),
                _ => dxf_import::scan_bytes(&bytes, &job)
                    .and_then(|s| {
                        let o = dxf_import::DxfOptions {
                            explode_blocks: true,
                            z_from_drawing: true,
                            ..dxf_import::DxfOptions::new(1.0)
                        };
                        dxf_import::import_swmm(
                            &s,
                            SwmmModel::new_project(SwmmFlowUnit::Lps),
                            &Placement::Local,
                            &o,
                            &job,
                        )
                    })
                    .is_ok(),
            });
        }
        // Both outcomes occur, so the damage is neither always fatal nor always harmless.
        assert!((20..220).contains(&built), "{built}");
    }

    #[test]
    fn five_thousand_nodes_go_out_and_come_back_quickly() {
        let crs = Crs::turef(33);
        let m = town(71, &crs);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("kent.gpkg");
        let start = std::time::Instant::now();
        let d = Dataset::epanet(&m, None).unwrap();
        gpkg::write(&d, Some(&crs), &path).unwrap();
        geojson::to_geojson(&d, &crs).unwrap();
        csv::links(&d, csv::CsvStyle::European);
        let text = kml::to_kml(&d, &crs, &kml::KmlOptions::default()).unwrap();
        let new = || EpanetModel::new_project(FlowUnit::Lps, HeadlossFormula::HazenWilliams);
        let (o, job) = (BuildOptions::default(), Job::default());
        let a = kml_import::parse(text.as_bytes()).unwrap().import_epanet(new(), &crs, &o, &job).unwrap().model;
        let b = gpkg_import::import_epanet(&gpkg_import::scan(&path).unwrap(), new(), &Placement::Crs(crs), &o, &job)
            .unwrap()
            .model;
        assert!(start.elapsed().as_secs_f64() < 10.0, "{:?}", start.elapsed());
        for x in [&a, &b] {
            assert_eq!((x.junctions.len(), x.pipes.len()), (5041, 9940));
            assert!(
                m.pipes
                    .iter()
                    .zip(&x.pipes)
                    .all(|(p, q)| (&p.id, &p.start, &p.end, p.length) == (&q.id, &q.start, &q.end, q.length))
            );
        }
        let cancelled = Job::default();
        cancelled.cancel();
        assert!(matches!(
            kml_import::parse(text.as_bytes()).unwrap().import_epanet(new(), &Crs::turef(33), &o, &cancelled),
            Err(GisError::Cancelled)
        ));
    }
}
