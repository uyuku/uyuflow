use egui::{Context, RichText};
use openbridge_egui::{Button, Dialog, DialogAction, Icon, Severity, palette};

use super::DialogView;
use crate::document::Document;
use crate::files::Recovered;
use crate::state::State;

/// Offers work that an earlier run did not save.
pub struct RecoveredWork {
    files: Vec<(Recovered, String)>,
}

impl RecoveredWork {
    pub fn new(found: Vec<Recovered>) -> Self {
        let now = std::time::SystemTime::now();
        let age = |r: &Recovered| match r.modified.and_then(|m| now.duration_since(m).ok()).map(|d| d.as_secs() / 60) {
            Some(m) if m < 60 => format!("Saved {m} min ago"),
            Some(m) if m < 48 * 60 => format!("Saved {} h ago", m / 60),
            Some(m) => format!("Saved {} days ago", m / 1440),
            None => "Time unknown".into(),
        };
        Self { files: found.into_iter().map(|r| (age(&r), r)).map(|(a, r)| (r, a)).collect() }
    }
}

impl DialogView for RecoveredWork {
    fn name(&self) -> &'static str {
        "Unsaved work found"
    }

    fn show(&mut self, ctx: &Context, s: &mut State) -> bool {
        let mut open = None;
        let mut discard = false;
        let action = Dialog::new(self.name(), Icon::HISTORY, [460.0, 220.0]).show_with_footer(
            ctx,
            |ui| {
                ui.label("uyuflow was closed before these projects were saved. What you do not open or delete is offered again next time.");
                ui.add_space(4.0);
                for (i, (r, age)) in self.files.iter().enumerate() {
                    ui.horizontal(|ui| {
                        if ui.add(Button::new("Open").icon(Icon::LOG_OPEN)).clicked() {
                            open = Some(i);
                        }
                        ui.label(age.as_str());
                        let size = r.file.metadata().map_or(0, |m| m.len() / 1024);
                        ui.label(RichText::new(format!("{size} KB")).color(palette(ui.ctx()).element_neutral));
                    });
                }
            },
            |ui| discard = ui.add(Button::flat("Delete all").icon(Icon::DELETE)).clicked(),
        );
        if let Some(i) = open {
            match Document::open(&self.files[i].0.file) {
                Ok(doc) => {
                    // Without its file name, so that saving asks where to put it.
                    s.set_document(Document::imported(doc.model().clone()));
                    s.recovery.take_over(&self.files[i].0.file);
                }
                Err(e) => s.toast(Severity::Alarm, e),
            }
        }
        if discard {
            self.files.iter().for_each(|(r, _)| _ = std::fs::remove_file(&r.file));
        }
        action == DialogAction::None && open.is_none() && !discard
    }
}
