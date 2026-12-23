use std::path::Path;

use egui::{Context, Label, Ui};
use openbridge_egui::{Button, Dialog, DialogAction, Icon, Severity, message, progress, property, section, switch};
use uyuflow_core::geometry::BBox;
use uyuflow_core::project::Backdrop as Settings;

use super::DialogView;
use crate::canvas::backdrop::{load, locate, settings, world_file};
use crate::fields;
use crate::files::Filters;
use crate::state::State;
use crate::task::Task;

pub const PICTURES: Filters = &[("Pictures", &["png", "jpg", "jpeg", "bmp"])];

type Placed = Result<(Settings, String), String>;

/// Places a picture below the network. Changes show on the map at once and can be undone.
pub struct Backdrop {
    opening: Option<Task<Placed>>,
    /// Where the position of a new picture comes from, or why there is none.
    note: Option<Result<String, String>>,
    keep_shape: bool,
}

impl Backdrop {
    pub fn new(s: &State) -> Self {
        let mut d = Self { opening: None, note: None, keep_shape: true };
        // EPANET's own backdrop is named in the file but placed by rules of its map window.
        let named = s.doc.epanet().map(|m| m.backdrop.file.clone()).filter(|f| !f.is_empty());
        if let (None, Some(f)) = (settings(&s.doc), named) {
            d.choose(s, &locate(&s.doc, &f));
        }
        d
    }

    pub fn choose(&mut self, s: &State, path: &Path) {
        let (path, around) = (path.to_owned(), s.view);
        self.note = None;
        self.opening = Some(Task::spawn(&s.ctx, "Reading the picture", move |_| {
            let size = load(&path)?.size;
            let pixels = format!("{} × {} pixels. ", size[0], size[1]);
            let (extent, note) = match world_file(&path, size) {
                Some(Ok(b)) => (b, "Placed by the world file beside it.".to_owned()),
                other => {
                    // Shown in the middle of the map until the position is entered.
                    let (a, z) = (around.to_model(around.rect.left_bottom()), around.to_model(around.rect.right_top()));
                    let ratio = f64::from(size[0]) / f64::from(size[1].max(1));
                    let w = ((z.x - a.x) * 0.8).min((z.y - a.y) * 0.8 * ratio);
                    let (cx, cy, h) = ((a.x + z.x) / 2.0, (a.y + z.y) / 2.0, w / ratio);
                    let why = match other {
                        Some(Err(e)) => format!("{e}. Enter the position below."),
                        _ => "It has no world file: enter its position below.".into(),
                    };
                    (BBox::new(cx - w / 2.0, cy - h / 2.0, cx + w / 2.0, cy + h / 2.0), why)
                }
            };
            let file = path.to_string_lossy().into_owned();
            Ok((Settings { file, extent, opacity: 1.0, visible: true }, pixels + &note))
        }));
    }

    fn position(&mut self, ui: &mut Ui, b: &mut Settings, unit: &str) {
        section(ui, "Position");
        let e = &mut b.extent;
        let any = -1e9..=1e9;
        let (mut w, mut h) = (e.max_x - e.min_x, e.max_y - e.min_y);
        let ratio = h / w;
        let (mut left, mut bottom) = (e.min_x, e.min_y);
        property(ui, "Left edge, X", |ui| fields::number(ui, "left", &mut left, unit, any.clone()));
        property(ui, "Bottom edge, Y", |ui| fields::number(ui, "bottom", &mut bottom, unit, any));
        let wide = property(ui, "Width", |ui| fields::number(ui, "width", &mut w, unit, 1e-6..=1e8));
        let high = property(ui, "Height", |ui| fields::number(ui, "height", &mut h, unit, 1e-6..=1e8));
        switch(ui, &mut self.keep_shape, "Keep proportions");
        if self.keep_shape && ratio.is_finite() && ratio > 0.0 {
            if wide {
                h = w * ratio;
            } else if high {
                w = h / ratio;
            }
        }
        if (left, bottom) != (e.min_x, e.min_y) || wide || high {
            *e = BBox::new(left, bottom, left + w, bottom + h);
        }
    }
}

impl DialogView for Backdrop {
    fn name(&self) -> &'static str {
        "Backdrop picture"
    }

    fn show(&mut self, ctx: &Context, s: &mut State) -> bool {
        if let Some(path) = s.take_file(self.name()) {
            self.choose(s, &path);
        }
        if let Some(r) = self.opening.as_mut().and_then(Task::poll) {
            self.opening = None;
            self.note = Some(r.and_then(|r| r).map(|(b, note)| {
                s.doc.edit_settings("Backdrop", None, |x| x.backdrop = Some(b));
                note
            }));
        }
        let before = settings(&s.doc).cloned();
        let mut b = before.clone();
        let unit = match s.doc.crs() {
            Some(c) if c.is_geographic() => "°",
            Some(_) => "m",
            None => "",
        };
        let mut remove = false;
        let action = Dialog::new(self.name(), Icon::IMAGE, [520.0, 560.0]).show(ctx, |ui| {
            property(ui, "File", |ui| {
                ui.horizontal(|ui| {
                    if ui.add(Button::new("Choose…").icon(Icon::FOLDER_OPEN)).clicked() {
                        s.ask_open("Backdrop picture", PICTURES, |s, path| s.chosen_file = Some(("Backdrop picture", path)));
                    }
                    let name = b.as_ref().map_or("none", |b| b.file.rsplit(['/', '\\']).next().unwrap_or(&b.file));
                    ui.add(Label::new(name).truncate());
                })
            });
            if let Some(t) = &self.opening {
                progress(ui, None, &t.title);
            }
            match (&self.note, &s.backdrop.problem) {
                (Some(Err(e)), _) | (_, Some(e)) => _ = message(ui, Severity::Alarm, e.as_str()),
                (Some(Ok(n)), None) => _ = message(ui, Severity::Info, n.as_str()),
                _ => {}
            }
            let Some(b) = &mut b else { return };
            self.position(ui, b, unit);
            section(ui, "Appearance");
            switch(ui, &mut b.visible, "Show the picture");
            property(ui, "Opacity", |ui| ui.add(egui::Slider::new(&mut b.opacity, 0.1..=1.0).show_value(false)));
            ui.add_space(6.0);
            remove = ui.add(Button::new("Remove picture").icon(Icon::DELETE)).clicked();
        });
        if remove {
            b = None;
            self.note = None;
        }
        if b != before {
            let key = if remove { None } else { Some("backdrop") };
            s.doc.edit_settings("Backdrop", key, |x| x.backdrop = b);
        }
        action != DialogAction::Close
    }
}
