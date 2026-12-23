//! The open project: model, file, undo history, selection and results.

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use uyuflow_core::epanet::inp::ParseIssue;
use uyuflow_core::epanet::model::{EpanetModel, HeadlossFormula};
use uyuflow_core::epanet::results::EpanetResults;
use uyuflow_core::epanet::{self, net_file};
use uyuflow_core::export::ai_package::DesignChange;
use uyuflow_core::geo::crs::{Crs, CrsGuess};
use uyuflow_core::geo::osm::OsmData;
use uyuflow_core::geometry::{BBox, Point2};
use uyuflow_core::project::ProjectSettings;
use uyuflow_core::swmm::model::SwmmModel;
use uyuflow_core::swmm::results::SwmmResults;
use uyuflow_core::units::FlowUnit;
use uyuflow_core::{swmm, util};

use crate::element::{Element, Kind};

#[derive(Debug, Clone)]
pub enum Model {
    Epanet(Arc<EpanetModel>),
    Swmm(Arc<SwmmModel>),
}

impl Model {
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Epanet(m) => m.is_empty(),
            Self::Swmm(m) => m.is_empty(),
        }
    }

    pub fn bounds(&self) -> Option<BBox> {
        match self {
            Self::Epanet(m) => m.bounds(),
            Self::Swmm(m) => m.bounds(),
        }
    }

    pub fn is_si(&self) -> bool {
        match self {
            Self::Epanet(m) => m.is_si(),
            Self::Swmm(m) => m.is_si(),
        }
    }

    pub fn settings(&self) -> &ProjectSettings {
        match self {
            Self::Epanet(m) => &m.settings,
            Self::Swmm(m) => &m.settings,
        }
    }

    pub fn crs_guess(&self) -> CrsGuess {
        match self {
            Self::Epanet(m) => CrsGuess::for_epanet(m),
            Self::Swmm(m) => CrsGuess::for_swmm(m),
        }
    }

    pub fn kinds(&self) -> &'static [Kind] {
        match self {
            Self::Epanet(_) => Kind::EPANET,
            Self::Swmm(_) => Kind::SWMM,
        }
    }

    /// Whether both are the same snapshot; undoing returns to the earlier snapshot itself.
    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Epanet(a), Self::Epanet(b)) => Arc::ptr_eq(a, b),
            (Self::Swmm(a), Self::Swmm(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }

    pub fn engine_name(&self) -> &'static str {
        match self {
            Self::Epanet(_) => "EPANET",
            Self::Swmm(_) => "SWMM",
        }
    }
}

#[derive(Debug, Clone)]
pub enum Results {
    Epanet(Arc<EpanetResults>),
    Swmm(Arc<SwmmResults>),
}

impl Results {
    pub fn times(&self) -> &[i64] {
        match self {
            Self::Epanet(r) => &r.times,
            Self::Swmm(r) => &r.times,
        }
    }

    pub fn periods(&self) -> usize {
        self.times().len()
    }

    pub fn time_label(&self, period: usize) -> String {
        match self {
            Self::Epanet(r) => r.time_label(period),
            Self::Swmm(r) => r.time_label(period),
        }
    }

    pub fn warnings(&self) -> &[String] {
        match self {
            Self::Epanet(r) => &r.warnings,
            Self::Swmm(r) => &r.warnings,
        }
    }

    pub fn report(&self) -> &str {
        match self {
            Self::Epanet(r) => &r.report,
            Self::Swmm(r) => &r.report,
        }
    }
}

struct Step {
    label: String,
    model: Model,
    /// Consecutive edits with the same key form one step.
    merge: Option<String>,
}

const MAX_UNDO: usize = 200;
/// Name of the step of an automatic design.
const DESIGN: &str = "Auto-design";

/// Numbers are never used twice, so caches also notice when another document is opened.
fn next_revision() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    LAST.fetch_add(1, Ordering::Relaxed) + 1
}

pub struct Document {
    model: Model,
    /// Changes with every edit; caches compare it.
    revision: u64,
    /// Snapshot in the file; `None` = never saved.
    saved: Option<Model>,
    path: Option<PathBuf>,
    /// Name to show while there is no file.
    pub name: Option<String>,
    undo: Vec<Step>,
    redo: Vec<Step>,
    pub selection: BTreeSet<Element>,
    results: Option<Results>,
    /// Snapshot the results belong to.
    simulated: Option<Model>,
    /// Changes whenever other results are shown.
    pub results_serial: u64,
    /// Reporting period on display.
    pub period: usize,
    /// Lines of the opened file that could not be used.
    pub issues: Vec<ParseIssue>,
    /// What the last automatic design changed, until it is undone.
    pub design_log: Option<Arc<Vec<DesignChange>>>,
    /// Streets and buildings the network was generated from, in this session only.
    pub map_data: Option<Arc<OsmData>>,
}

/// Errors a person can act on, already in words.
pub type Outcome<T> = Result<T, String>;

impl Document {
    pub fn new(model: Model) -> Self {
        Self {
            saved: Some(model.clone()),
            model,
            revision: next_revision(),
            name: None,
            path: None,
            undo: Vec::new(),
            redo: Vec::new(),
            selection: BTreeSet::new(),
            results: None,
            simulated: None,
            results_serial: next_revision(),
            period: 0,
            issues: Vec::new(),
            map_data: None,
            design_log: None,
        }
    }

    pub fn new_epanet() -> Self {
        Self::new(Model::Epanet(Arc::new(EpanetModel::new_project(FlowUnit::Lps, HeadlossFormula::HazenWilliams))))
    }

    #[cfg(test)]
    pub fn new_swmm() -> Self {
        Self::new(Model::Swmm(Arc::new(SwmmModel::new_project(uyuflow_core::swmm::model::SwmmFlowUnit::Lps))))
    }

    /// A model from an importer or generator: unsaved, without a file.
    pub fn imported(model: Model) -> Self {
        Self { saved: None, ..Self::new(model) }
    }

    pub fn open(path: &Path) -> Outcome<Self> {
        let bytes = std::fs::read(path).map_err(|e| e.to_string());
        let doc = bytes.and_then(|b| Self::from_bytes(&b)).map_err(|e| format!("{} could not be opened: {e}", path.display()))?;
        // The binary format is read only, so saving asks for an .inp file.
        Ok(if doc.saved.is_some() { Self { path: Some(path.to_owned()), ..doc } } else { doc })
    }

    /// Reads any project format this application understands.
    pub fn from_bytes(bytes: &[u8]) -> Outcome<Self> {
        if net_file::is_net(bytes) {
            let parsed = net_file::parse(bytes).map_err(|e| e.to_string())?;
            return Ok(Self { issues: parsed.issues, ..Self::imported(Model::Epanet(Arc::new(parsed.model))) });
        }
        let text = util::decode_text(bytes);
        let (model, issues) = if swmm::inp::is_swmm(&text) {
            let p = swmm::inp::parse(&text);
            (Model::Swmm(Arc::new(p.model)), p.issues)
        } else if epanet::inp::looks_like_inp(&text) {
            let p = epanet::inp::parse(&text);
            (Model::Epanet(Arc::new(p.model)), p.issues)
        } else {
            return Err("it is not an EPANET or SWMM project".into());
        };
        Ok(Self { issues, ..Self::new(model) })
    }

    pub fn save(&mut self, path: &Path) -> io::Result<()> {
        match &self.model {
            Model::Epanet(m) => epanet::inp::save(m, path)?,
            Model::Swmm(m) => swmm::inp::save(m, path)?,
        }
        self.path = Some(path.to_owned());
        self.saved = Some(self.model.clone());
        Ok(())
    }

    pub fn model(&self) -> &Model {
        &self.model
    }

    pub fn epanet(&self) -> Option<&Arc<EpanetModel>> {
        if let Model::Epanet(m) = &self.model { Some(m) } else { None }
    }

    pub fn swmm(&self) -> Option<&Arc<SwmmModel>> {
        if let Model::Swmm(m) = &self.model { Some(m) } else { None }
    }

    pub fn is_epanet(&self) -> bool {
        matches!(self.model, Model::Epanet(_))
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn base_dir(&self) -> Option<&Path> {
        self.path.as_deref().and_then(Path::parent)
    }

    pub fn file_stem(&self) -> String {
        let stem = self.path.as_deref().and_then(Path::file_stem);
        let name = || self.name.clone().unwrap_or_else(|| "Untitled".into());
        stem.map_or_else(name, |s| s.to_string_lossy().into_owned())
    }

    pub fn is_dirty(&self) -> bool {
        !self.saved.as_ref().is_some_and(|m| m.same(&self.model))
    }

    // --- Editing -------------------------------------------------------------------------

    fn record(&mut self, label: &str, merge: Option<&str>) {
        let continues = merge.is_some() && self.undo.last().is_some_and(|s| s.merge.as_deref() == merge);
        if !continues {
            self.undo.push(Step { label: label.into(), model: self.model.clone(), merge: merge.map(Into::into) });
            if self.undo.len() > MAX_UNDO {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.revision = next_revision();
    }

    /// Changes the EPANET model as one undo step. Returns `None` for a SWMM project.
    pub fn edit_epanet<R>(&mut self, label: &str, f: impl FnOnce(&mut EpanetModel) -> R) -> Option<R> {
        self.edit_epanet_merged(label, None, f)
    }

    pub fn edit_swmm<R>(&mut self, label: &str, f: impl FnOnce(&mut SwmmModel) -> R) -> Option<R> {
        self.edit_swmm_merged(label, None, f)
    }

    /// Like [`Self::edit_epanet`]; consecutive calls with the same `merge` key undo together
    /// (dragging, typing into one field).
    pub fn edit_epanet_merged<R>(
        &mut self, label: &str, merge: Option<&str>, f: impl FnOnce(&mut EpanetModel) -> R,
    ) -> Option<R> {
        if !self.is_epanet() {
            return None;
        }
        self.record(label, merge);
        let Model::Epanet(m) = &mut self.model else { unreachable!() };
        Some(f(Arc::make_mut(m)))
    }

    pub fn edit_swmm_merged<R>(
        &mut self, label: &str, merge: Option<&str>, f: impl FnOnce(&mut SwmmModel) -> R,
    ) -> Option<R> {
        if self.is_epanet() {
            return None;
        }
        self.record(label, merge);
        let Model::Swmm(m) = &mut self.model else { unreachable!() };
        Some(f(Arc::make_mut(m)))
    }

    pub fn edit_settings(&mut self, label: &str, merge: Option<&str>, f: impl FnOnce(&mut ProjectSettings)) {
        self.record(label, merge);
        match &mut self.model {
            Model::Epanet(m) => f(&mut Arc::make_mut(m).settings),
            Model::Swmm(m) => f(&mut Arc::make_mut(m).settings),
        }
    }

    /// Replaces the model of the same engine, for example with a design result.
    pub fn replace_model(&mut self, label: &str, model: Model) {
        self.record(label, None);
        self.model = model;
        self.prune_selection();
    }

    /// Lets the next edits with this merge key join the last undo step.
    pub fn continue_step(&mut self, key: &str) {
        if let Some(s) = self.undo.last_mut() {
            s.merge = Some(key.into());
        }
    }

    /// Ends merging, so that the next edit starts its own undo step.
    pub fn end_merge(&mut self) {
        if let Some(s) = self.undo.last_mut() {
            s.merge = None;
        }
    }

    pub fn undo_label(&self) -> Option<&str> {
        self.undo.last().map(|s| s.label.as_str())
    }

    pub fn redo_label(&self) -> Option<&str> {
        self.redo.last().map(|s| s.label.as_str())
    }

    /// Takes over a designed network as one step.
    pub fn apply_design(&mut self, model: Model, changes: Vec<DesignChange>) {
        self.replace_model(DESIGN, model);
        self.design_log = Some(changes.into());
    }

    pub fn undo(&mut self) -> Option<String> {
        let step = self.undo.pop()?;
        if step.label == DESIGN {
            self.design_log = None;
        }
        let current = std::mem::replace(&mut self.model, step.model);
        self.redo.push(Step { label: step.label.clone(), model: current, merge: None });
        self.after_history();
        Some(step.label)
    }

    pub fn redo(&mut self) -> Option<String> {
        let step = self.redo.pop()?;
        let current = std::mem::replace(&mut self.model, step.model);
        self.undo.push(Step { label: step.label.clone(), model: current, merge: None });
        self.after_history();
        Some(step.label)
    }

    fn after_history(&mut self) {
        self.revision = next_revision();
        self.prune_selection();
    }

    fn prune_selection(&mut self) {
        let model = &self.model;
        self.selection.retain(|e| match model {
            Model::Epanet(m) => e.epanet().is_some_and(|r| m.contains(&r)),
            Model::Swmm(m) => e.swmm().is_some_and(|r| m.contains(&r)),
        });
    }

    /// Deletes the selection with everything that depends on it. Returns the number of elements.
    pub fn delete_selection(&mut self) -> usize {
        let targets = std::mem::take(&mut self.selection);
        if targets.is_empty() {
            return 0;
        }
        let label = match targets.len() {
            1 => format!("Delete {}", targets.first().map(Element::title).unwrap_or_default()),
            n => format!("Delete {n} elements"),
        };
        let epanet: Vec<_> = targets.iter().filter_map(Element::epanet).collect();
        let swmm: Vec<_> = targets.iter().filter_map(Element::swmm).collect();
        self.edit_epanet(&label, |m| m.delete(&epanet).len())
            .or_else(|| self.edit_swmm(&label, |m| m.delete(&swmm).len()))
            .unwrap_or(0)
    }

    pub fn select_only(&mut self, e: Element) {
        self.selection.clear();
        self.selection.insert(e);
    }

    /// The element shown in the inspector: the only one selected.
    pub fn single_selection(&self) -> Option<&Element> {
        if self.selection.len() == 1 { self.selection.first() } else { None }
    }

    /// Position of a node, label or gage.
    pub fn position(&self, e: &Element) -> Option<Point2> {
        match &self.model {
            Model::Epanet(m) if e.kind == Kind::Label => m.label(&e.id).map(|l| Point2::new(l.x, l.y)),
            Model::Epanet(m) => m.node(&e.id).map(|n| n.pos),
            Model::Swmm(m) if e.kind == Kind::RainGage => {
                m.rain_gages.iter().find(|g| g.id == e.id).and_then(|g| g.position)
            }
            Model::Swmm(m) => m.node(&e.id).map(|n| n.pos),
        }
    }

    // --- Results -------------------------------------------------------------------------

    pub fn results(&self) -> Option<&Results> {
        self.results.as_ref()
    }

    pub fn epanet_results(&self) -> Option<&Arc<EpanetResults>> {
        if let Some(Results::Epanet(r)) = &self.results { Some(r) } else { None }
    }

    pub fn swmm_results(&self) -> Option<&Arc<SwmmResults>> {
        if let Some(Results::Swmm(r)) = &self.results { Some(r) } else { None }
    }

    /// `model` is the snapshot the simulation ran with.
    pub fn set_results(&mut self, results: Results, model: Model) {
        self.period = self.period.min(results.periods().saturating_sub(1));
        self.results = Some(results);
        self.simulated = Some(model);
        self.results_serial = next_revision();
    }

    /// Snapshot the shown results belong to; the model may have changed since.
    pub fn simulated(&self) -> Option<&Model> {
        self.simulated.as_ref()
    }

    /// The model changed after the shown results were computed.
    pub fn results_outdated(&self) -> bool {
        self.simulated.as_ref().is_some_and(|m| !m.same(&self.model))
    }

    /// Coordinate system: the confirmed one, or one the coordinates prove.
    pub fn crs(&self) -> Option<Crs> {
        self.model.settings().crs.clone().or_else(|| match self.model.crs_guess() {
            CrsGuess::Certain(c) => Some(c),
            _ => None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uyuflow_core::epanet::model::Junction;

    fn doc_with(ids: &[&str]) -> Document {
        let mut d = Document::new_epanet();
        for id in ids {
            d.edit_epanet("Add", |m| m.junctions.push(Junction::new(*id, Point2::default(), 0.0)));
        }
        d
    }

    fn ids(d: &Document) -> Vec<&str> {
        d.epanet().unwrap().junctions.iter().map(|j| j.id.as_str()).collect()
    }

    #[test]
    fn undo_and_redo_restore_models_and_dirty_state() {
        let mut d = doc_with(&["A", "B"]);
        assert!(d.is_dirty());
        d.select_only(Element::new(Kind::Junction, "B"));
        assert_eq!(d.undo().as_deref(), Some("Add"));
        assert_eq!(ids(&d), ["A"]);
        assert!(d.selection.is_empty(), "a removed element cannot stay selected");
        d.redo();
        assert_eq!(ids(&d), ["A", "B"]);
        d.undo();
        d.edit_epanet("Other", |_| ());
        assert!(d.redo().is_none(), "a new edit discards the redo history");
    }

    #[test]
    fn undoing_to_the_saved_state_is_clean() {
        let path = std::env::temp_dir().join(format!("uyuflow-şğı {}.inp", std::process::id()));
        let mut d = doc_with(&["A"]);
        d.save(&path).unwrap();
        assert!(!d.is_dirty());
        d.edit_epanet("Edit", |m| m.junctions[0].elevation = 5.0);
        assert!(d.is_dirty());
        d.undo();
        assert!(!d.is_dirty());
        let back = Document::open(&path).unwrap();
        assert_eq!(ids(&back), ["A"]);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn merged_edits_undo_together() {
        let mut d = doc_with(&["A"]);
        for x in 1..5 {
            d.edit_epanet_merged("Move", Some("drag"), |m| m.junctions[0].x = f64::from(x));
        }
        d.end_merge();
        d.edit_epanet_merged("Move", Some("drag"), |m| m.junctions[0].x = 9.0);
        d.undo();
        assert_eq!(d.epanet().unwrap().junctions[0].x, 4.0);
        d.undo();
        assert_eq!(d.epanet().unwrap().junctions[0].x, 0.0);
    }

    #[test]
    fn results_become_outdated_by_edits() {
        let mut d = doc_with(&["A"]);
        d.set_results(Results::Epanet(Arc::default()), d.model().clone());
        assert!(!d.results_outdated());
        d.edit_epanet("Edit", |_| ());
        assert!(d.results_outdated());
        d.undo();
        assert!(!d.results_outdated());
    }
}
