//! Table with rows that can be clicked, for the results of an analysis.

use egui::{Align, Label, Layout, RichText, Sense, Ui};
use egui_extras::{Column, TableBuilder};
use openbridge_egui::{metrics_of, semibold};

/// Title, width (0 = the remaining room) and whether the values are numbers.
pub type Col<'a> = (&'a str, f32, bool);

/// Height that fills a dialog when the table comes last in it.
pub fn rest(ui: &Ui) -> f32 {
    (ui.clip_rect().bottom() - ui.cursor().top() - metrics_of(ui.ctx()).row - 8.0).max(160.0)
}

/// Draws the visible rows only. Returns the row that was clicked.
pub fn list(ui: &mut Ui, id: &str, cols: &[Col<'_>], rows: usize, height: f32, cell: impl Fn(usize, usize) -> String) -> Option<usize> {
    let row = metrics_of(ui.ctx()).row;
    let mut clicked = None;
    let align = |number: bool| if number { Layout::right_to_left(Align::Center) } else { Layout::left_to_right(Align::Center) };
    ui.push_id(id, |ui| {
        let mut t = TableBuilder::new(ui)
            .striped(true)
            .sense(Sense::click())
            .auto_shrink([false, true])
            .max_scroll_height(height)
            .min_scrolled_height(height.min(80.0))
            .cell_layout(Layout::left_to_right(Align::Center));
        for (_, width, _) in cols {
            t = t.column(if *width > 0.0 { Column::exact(*width).clip(true) } else { Column::remainder().at_least(80.0).clip(true) });
        }
        t.header(row, |mut h| {
            for (title, _, number) in cols {
                h.col(|ui| _ = ui.with_layout(align(*number), |ui| ui.add(Label::new(semibold(*title)).truncate())));
            }
        })
        .body(|body| {
            body.rows(row, rows, |mut r| {
                let i = r.index();
                for (c, (_, _, number)) in cols.iter().enumerate() {
                    let text = cell(i, c);
                    r.col(|ui| {
                        ui.with_layout(align(*number), |ui| ui.add(Label::new(RichText::new(text)).selectable(false).truncate()));
                    });
                }
                if r.response().clicked() {
                    clicked = Some(i);
                }
            });
        });
    });
    clicked
}
