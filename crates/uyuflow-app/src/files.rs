//! Opening and saving projects, native file dialogs, and recovery copies.

use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use openbridge_egui::Severity;
use uyuflow_core::geo::osm::OsmData;
use uyuflow_core::util::write_atomic;

use crate::dialogs::unsaved::Unsaved;
use crate::document::{Document, Model};
use crate::prefs::config_dir;
use crate::state::State;
use crate::vector;

pub type Filters = &'static [(&'static str, &'static [&'static str])];
type Then = Box<dyn FnOnce(&mut State, PathBuf)>;

/// A native file dialog to show before the next frame.
pub struct FileRequest {
    pub title: String,
    /// `Some` = save dialog with this suggested name.
    pub save_as: Option<String>,
    pub filters: Filters,
    then: Then,
}

pub const PROJECTS: Filters = &[("EPANET and SWMM projects", &["inp", "net", "INP", "NET"]), ("All files", &["*"])];
const INP: Filters = &[("Input file", &["inp"])];
const PICTURES: Filters = &[("PNG picture", &["png"]), ("SVG drawing", &["svg"])];

/// What to do once unsaved changes are saved or given up.
#[derive(Debug, Clone)]
pub enum Next {
    NewProject,
    Open,
    OpenPath(PathBuf),
    Samples,
    /// Imported or generated network with a name for its file, and the map data behind it.
    Show(Model, String, Option<Arc<OsmData>>),
    Quit,
}

impl State {
    pub fn ask_open(&mut self, title: &str, filters: Filters, then: impl FnOnce(&mut State, PathBuf) + 'static) {
        self.file_request = Some(FileRequest { title: title.into(), save_as: None, filters, then: Box::new(then) });
        self.ctx.request_repaint();
    }

    /// `name` is the suggested file name.
    pub fn ask_save(
        &mut self, title: &str, name: String, filters: Filters, then: impl FnOnce(&mut State, PathBuf) + 'static,
    ) {
        self.file_request = Some(FileRequest { title: title.into(), save_as: Some(name), filters, then: Box::new(then) });
        self.ctx.request_repaint();
    }

    pub fn save_text(&mut self, title: &str, name: String, filters: Filters, text: String) {
        self.ask_save(title, name, filters, move |s, path| {
            let done = write_atomic(&path, text.as_bytes()).map_err(|e| e.to_string());
            s.report_saved(&path, done);
        });
    }

    /// Asks where to save a report as table or as text; the extension decides.
    pub fn save_report(&mut self, title: &str, name: String, csv: String, markdown: String) {
        self.ask_save(title, name, &[("CSV table", &["csv"]), ("Markdown report", &["md"])], move |s, path| {
            let text = if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("md")) { markdown } else { csv };
            let done = write_atomic(&path, text.as_bytes()).map_err(|e| e.to_string());
            s.report_saved(&path, done);
        });
    }

    /// Asks where to save, then writes what `make` produces and reports the outcome.
    pub fn export(
        &mut self, title: &str, extension: &str, filters: Filters,
        make: impl FnOnce(&State) -> Result<Vec<u8>, String> + 'static,
    ) {
        let name = format!("{}.{extension}", self.doc.file_stem());
        self.ask_save(title, name, filters, move |s, path| {
            let done = make(s).and_then(|b| write_atomic(&path, &b).map_err(|e| e.to_string()));
            s.report_saved(&path, done);
        });
    }

    /// Saves an SVG document as SVG or PNG, whichever the user chooses.
    pub fn save_picture(&mut self, title: &str, name: String, svg: String) {
        self.ask_save(title, format!("{name}.png"), PICTURES, move |s, path| {
            let done = vector::encode(svg, &path).and_then(|b| write_atomic(&path, &b).map_err(|e| e.to_string()));
            s.report_saved(&path, done);
        });
    }

    /// Opens a dropped file: projects directly, other formats through their import dialog.
    pub fn drop_file(&mut self, path: PathBuf) {
        let extension = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
        if matches!(extension.as_str(), "dxf" | "kml" | "kmz" | "gpkg" | "png" | "jpg" | "jpeg" | "bmp") {
            crate::dialogs::import_file(self, path);
        } else {
            self.leave_for(Next::OpenPath(path));
        }
    }

    pub fn report_saved(&mut self, path: &Path, outcome: Result<(), String>) {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        match outcome {
            Ok(()) => self.toast(Severity::Ok, format!("Saved {name}")),
            Err(e) => self.toast(Severity::Alarm, format!("{name} could not be saved: {e}")),
        }
    }

    /// Runs `next` now, or asks first when there are unsaved changes.
    pub fn leave_for(&mut self, next: Next) {
        if self.doc.is_dirty() && !self.doc.model().is_empty() { self.open(Unsaved::new(next)) } else { self.proceed(next) }
    }

    pub fn proceed(&mut self, next: Next) {
        match next {
            Next::NewProject => self.open(crate::dialogs::new_project::NewProject::default()),
            Next::Samples => self.open(crate::dialogs::samples::Samples),
            Next::Show(model, name, map) => {
                let mut doc = Document::imported(model);
                doc.name = Some(name);
                doc.map_data = map;
                self.set_document(doc);
            }
            Next::Open => self.ask_open("Open project", PROJECTS, |s, path| s.open_path(&path)),
            Next::OpenPath(path) => self.open_path(&path),
            Next::Quit => {
                self.quit = true;
                self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    pub fn open_path(&mut self, path: &Path) {
        match Document::open(path) {
            Ok(doc) => {
                self.set_document(doc);
                self.prefs.add_recent(path);
            }
            Err(e) => {
                self.prefs.recent.retain(|p| p != path || p.exists());
                self.toast(Severity::Alarm, e);
            }
        }
    }

    /// Saves to the project's file, or asks for one. `then` runs after a successful save.
    pub fn save(&mut self, then: Option<Next>) {
        match self.doc.path().map(Path::to_owned) {
            Some(path) => self.save_to(&path, then),
            None => self.save_as(then),
        }
    }

    pub fn save_as(&mut self, then: Option<Next>) {
        let name = format!("{}.inp", self.doc.file_stem());
        self.ask_save("Save project", name, INP, move |s, path| s.save_to(&path, then));
    }

    pub fn save_to(&mut self, path: &Path, then: Option<Next>) {
        let outcome = self.doc.save(path).map_err(|e| e.to_string());
        let saved = outcome.is_ok();
        self.report_saved(path, outcome);
        if saved {
            self.prefs.add_recent(path);
            self.recovery.discard();
            if let Some(next) = then {
                self.proceed(next);
            }
        }
    }

    /// Shows a requested native dialog. Blocks until it is closed, as native dialogs do.
    pub fn show_file_dialog(&mut self, frame: &eframe::Frame) {
        let Some(r) = self.file_request.take() else { return };
        let mut d = rfd::FileDialog::new().set_title(r.title).set_parent(frame);
        for (name, extensions) in r.filters {
            d = d.add_filter(*name, extensions);
        }
        let folder = self.doc.base_dir().or_else(|| self.prefs.recent.first().and_then(|p| p.parent()));
        if let Some(dir) = folder.filter(|d| d.is_dir()) {
            d = d.set_directory(dir);
        }
        let path = match r.save_as {
            Some(name) => d.set_file_name(name).save_file().map(|p| with_extension(p, r.filters)),
            None => d.pick_file(),
        };
        if let Some(path) = path {
            (r.then)(self, path);
        }
    }
}

/// Some platforms return a typed name without the extension of the chosen filter.
fn with_extension(path: PathBuf, filters: Filters) -> PathBuf {
    let known: Vec<&str> = filters.iter().flat_map(|f| f.1.iter().copied()).collect();
    let has = path.extension().is_some_and(|e| known.iter().any(|k| e.eq_ignore_ascii_case(k)));
    match known.first() {
        Some(e) if !has => {
            let mut name = path.into_os_string();
            name.push(format!(".{e}"));
            name.into()
        }
        _ => path,
    }
}

/// Copy of unsaved work, so that a crash or power cut does not lose it.
///
/// Each running window locks its own slot; a file in an unlocked slot is left over from a crash.
#[derive(Default)]
pub struct Recovery {
    slot: Option<(PathBuf, File)>,
    revision: u64,
    next: f64,
}

pub struct Recovered {
    pub file: PathBuf,
    pub modified: Option<std::time::SystemTime>,
}

impl Recovery {
    pub fn start() -> (Self, Vec<Recovered>) {
        config_dir().map(|d| Self::start_in(&d.join("recovery"))).unwrap_or_default()
    }

    fn start_in(dir: &Path) -> (Self, Vec<Recovered>) {
        let mut found = Vec::new();
        let mut slot = None;
        if std::fs::create_dir_all(dir).is_err() {
            return Default::default();
        }
        for n in 0..32 {
            let base = dir.join(format!("window-{n}"));
            let lock_file = base.with_extension("lock");
            // Once this window has a slot, those that were never used are of no interest.
            if slot.is_some() && !lock_file.exists() {
                continue;
            }
            let options = OpenOptions::new().create(true).truncate(false).write(true).open(lock_file);
            let Some(lock) = options.ok().filter(|f| f.try_lock().is_ok()) else { continue };
            let file = base.with_extension("inp");
            if let Ok(m) = file.metadata() {
                // Moved aside, so that this window can use the slot while the question is open.
                let age = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis());
                let _ = std::fs::rename(&file, dir.join(format!("recovered-{age}-{n}.inp")));
            }
            if slot.is_none() {
                slot = Some((file, lock));
            }
        }
        // Also those that were not decided on last time.
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if e.file_name().to_string_lossy().starts_with("recovered-") {
                found.push(Recovered { file: e.path(), modified: e.metadata().and_then(|m| m.modified()).ok() });
            }
        }
        found.sort_by_key(|r| std::cmp::Reverse(r.modified));
        (Self { slot, revision: 0, next: 0.0 }, found)
    }

    /// Writes a copy when there are unsaved changes and the interval has passed.
    pub fn tick(&mut self, now: f64, minutes: u32, doc: &Document) {
        if minutes == 0 || now < self.next || !doc.is_dirty() || self.revision == doc.revision() {
            return;
        }
        self.next = now + f64::from(minutes) * 60.0;
        let first = self.revision == 0;
        self.revision = doc.revision();
        if let (Some((file, _)), false) = (&self.slot, first && doc.model().is_empty()) {
            let text = match doc.model() {
                Model::Epanet(m) => uyuflow_core::epanet::inp::write(m),
                Model::Swmm(m) => uyuflow_core::swmm::inp::write(m),
            };
            // Nothing sensible can be done when the copy fails; the work itself is not affected.
            let _ = write_atomic(file, text.as_bytes());
        }
    }

    /// Makes a recovered file the copy of this window, now that its content is open here.
    pub fn take_over(&mut self, recovered: &Path) {
        if let Some((file, _)) = &self.slot {
            // If this fails the file is offered again at the next start.
            let _ = std::fs::rename(recovered, file);
        }
    }

    pub fn discard(&mut self) {
        if let Some((file, _)) = &self.slot {
            let _ = std::fs::remove_file(file);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_is_added_once() {
        assert_eq!(with_extension("a/Şebeke 1.2".into(), INP), PathBuf::from("a/Şebeke 1.2.inp"));
        assert_eq!(with_extension("a/b.INP".into(), INP), PathBuf::from("a/b.INP"));
    }

    #[test]
    fn unsaved_work_is_found_after_a_crash() {
        let dir = std::env::temp_dir().join(format!("uyuflow-recovery-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut doc = Document::new_epanet();
        doc.edit_epanet("Add", |m| {
            m.junctions.push(uyuflow_core::epanet::model::Junction::new("Düğüm", Default::default(), 5.0));
        });
        let (mut a, found) = Recovery::start_in(&dir);
        assert!(found.is_empty());
        a.tick(1.0, 5, &doc);
        // A second window neither reports nor touches the copy of the running one.
        let (b, found) = Recovery::start_in(&dir);
        assert!(found.is_empty());
        assert_ne!(a.slot.as_ref().unwrap().0, b.slot.as_ref().unwrap().0);
        drop((a, b));
        let (_, found) = Recovery::start_in(&dir);
        assert_eq!(found.len(), 1);
        // Without a decision it is offered again.
        let (mut c, found) = Recovery::start_in(&dir);
        assert_eq!(found.len(), 1);
        let doc = Document::open(&found[0].file).unwrap();
        assert_eq!(doc.epanet().unwrap().junctions[0].id, "Düğüm");
        // Opened but not saved, then another crash: still there. Saved: gone.
        c.take_over(&found[0].file);
        drop(c);
        let (mut d, found) = Recovery::start_in(&dir);
        assert_eq!(found.len(), 1);
        d.take_over(&found[0].file);
        d.discard();
        drop(d);
        assert!(Recovery::start_in(&dir).1.is_empty());
        let locks = std::fs::read_dir(&dir).unwrap().count();
        assert_eq!(locks, 2, "one per window that was open at the same time");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
