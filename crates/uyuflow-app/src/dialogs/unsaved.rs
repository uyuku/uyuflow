use egui::Context;
use openbridge_egui::{Button, Dialog, DialogAction, Icon};

use super::DialogView;
use crate::files::Next;
use crate::state::State;

/// Asks what to do with unsaved changes before they would be lost.
pub struct Unsaved {
    next: Next,
}

impl Unsaved {
    pub fn new(next: Next) -> Self {
        Self { next }
    }
}

impl DialogView for Unsaved {
    fn name(&self) -> &'static str {
        "Unsaved changes"
    }

    fn show(&mut self, ctx: &Context, s: &mut State) -> bool {
        let mut discard = false;
        let action = Dialog::new(self.name(), Icon::CAUTION, [440.0, 170.0]).accept("Save", true).show_with_footer(
            ctx,
            |ui| {
                ui.label(format!("{} has changes that are not saved.", s.doc.file_stem()));
                if let Some(l) = s.doc.undo_label() {
                    ui.label(format!("Last change: {l}"));
                }
            },
            |ui| discard = ui.add(Button::flat("Don't save").icon(Icon::DELETE)).clicked(),
        );
        match action {
            _ if discard => {
                s.recovery.discard();
                s.proceed(self.next.clone());
                false
            }
            DialogAction::Accept => {
                s.save(Some(self.next.clone()));
                false
            }
            DialogAction::Close => false,
            DialogAction::None => true,
        }
    }
}
