//! Edited copy of a part of the project that is kept until it is applied.

use egui::Ui;
use openbridge_egui::{Button, Severity, message};

pub struct Draft<T> {
    pub value: T,
    base: T,
    revision: u64,
    /// State of the project when it was changed somewhere else while there are edits here.
    newer: Option<T>,
}

impl<T: Clone + PartialEq> Draft<T> {
    pub fn new(value: T, revision: u64) -> Self {
        Self { base: value.clone(), value, revision, newer: None }
    }

    pub fn base(&self) -> &T {
        &self.base
    }

    pub fn is_changed(&self) -> bool {
        self.value != self.base
    }

    pub fn can_apply(&self) -> bool {
        self.is_changed() && self.newer.is_none()
    }

    /// Follows changes of the project, for example by undo, as long as nothing was edited here.
    pub fn follow(&mut self, revision: u64, current: impl FnOnce() -> T) {
        if revision == self.revision {
            return;
        }
        self.revision = revision;
        let now = current();
        if now == self.base {
            self.newer = None;
        } else if self.is_changed() {
            self.newer = Some(now);
        } else {
            (self.base, self.value, self.newer) = (now.clone(), now, None);
        }
    }

    /// Says that edits here do not fit the project any more, and offers its current state.
    pub fn notice(&mut self, ui: &mut Ui) {
        let Some(newer) = &self.newer else { return };
        message(ui, Severity::Caution, "The project was changed elsewhere in the meantime, so the edits here cannot be applied.");
        if ui.add(Button::new("Load the current state")).clicked() {
            (self.base, self.value) = (newer.clone(), newer.clone());
            self.newer = None;
        }
        ui.add_space(6.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_the_project_but_never_overwrites() {
        let mut d = Draft::new(1, 10);
        d.follow(11, || 2);
        assert_eq!((d.value, d.is_changed()), (2, false));
        d.value = 5;
        assert!(d.can_apply());
        d.follow(12, || 2);
        assert!(d.can_apply(), "an unrelated change does not matter");
        d.follow(13, || 3);
        assert_eq!((d.value, d.can_apply()), (5, false));
        d.follow(14, || 2);
        assert!(d.can_apply(), "the other change was undone");
    }
}
