//! Tables of numbers: a table with two columns, and pasting from a spreadsheet.

use egui::{Align, Context, Event, Id, Layout, Ui, ViewportCommand};
use egui_extras::{Column, TableBuilder};
use openbridge_egui::{Button, Icon, metrics_of, palette, semibold};
use uyuflow_core::geometry::Point2;
use uyuflow_core::util::fmt_num;

use crate::fields;
use crate::properties::form::ANY;

/// Cells of copied text. Spreadsheets separate them with tabs; semicolons and spaces work as well.
pub fn cells(text: &str) -> Vec<Vec<&str>> {
    let lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let separated = |l: &'static [char], line| -> Vec<&str> { str::split(line, l).map(str::trim).collect() };
    lines
        .map(|l| match () {
            _ if l.contains('\t') => separated(&['\t'], l),
            _ if l.contains(';') => separated(&[';'], l),
            // A comma between two numbers with decimal points separates them.
            _ if l.contains(',') && l.contains('.') => separated(&[','], l),
            _ => l.split_whitespace().collect(),
        })
        .collect()
}

/// Rows of numbers. A first line with headings is skipped; anything else that is no number is an error.
pub fn numbers(text: &str, columns: usize) -> Result<Vec<Vec<f64>>, String> {
    let mut out = Vec::new();
    for (i, row) in cells(text).into_iter().enumerate() {
        let values: Option<Vec<f64>> = row.iter().take(columns).map(|c| fields::parse_typed(c)).collect();
        match values {
            Some(v) if v.len() == columns => out.push(v),
            _ if i == 0 && row.iter().all(|c| fields::parse_typed(c).is_none()) => {}
            Some(_) => return Err(format!("Line {} of the copied text has fewer than {columns} numbers", i + 1)),
            None => return Err(format!("Line {} of the copied text is not readable: {}", i + 1, row.join(" "))),
        }
    }
    if out.is_empty() { Err("The clipboard holds no numbers".into()) } else { Ok(out) }
}

fn waiting() -> Id {
    Id::unique("table paste")
}

/// Text that was pasted as a table: after the button, or with Ctrl+V when it has several cells. A single value goes into
/// the field that has the focus.
pub fn take_paste(ctx: &Context) -> Option<String> {
    let asked = ctx.data(|d| d.get_temp::<bool>(waiting())).unwrap_or(false);
    let mut found = None;
    ctx.input_mut(|i| {
        i.events.retain(|e| match e {
            Event::Paste(t) if asked || t.trim().contains(['\n', '\t']) => {
                found = Some(t.clone());
                false
            }
            _ => true,
        });
    });
    if found.is_some() {
        ctx.data_mut(|d| d.remove::<bool>(waiting()));
    }
    found
}

pub fn paste_button(ui: &mut Ui, what: &str) {
    let paste_key = if cfg!(target_os = "macos") { "Cmd+V" } else { "Ctrl+V" };
    if ui.add(Button::flat("Paste").icon(Icon::CLIPBOARD)).on_hover_text(format!("Replaces the table with {what} copied from a spreadsheet ({paste_key})")).clicked() {
        ui.data_mut(|d| d.insert_temp(waiting(), true));
        ui.ctx().send_viewport_cmd(ViewportCommand::RequestPaste);
    }
}

pub fn copy_button(ui: &mut Ui, text: impl FnOnce() -> String) {
    if ui.add(Button::flat("Copy").icon(Icon::CONTENT_COPY)).on_hover_text("Copies the table for a spreadsheet").clicked() {
        let text = text();
        ui.ctx().copy_text(text);
    }
}

pub fn points_as_text(points: &[Point2]) -> String {
    points.iter().map(|p| format!("{}\t{}\n", fmt_num(p.x), fmt_num(p.y))).collect()
}

/// A round number at or above `v`: 1, 2, 2.5 or 5 times a power of ten.
pub fn round_up(v: f64) -> f64 {
    let base = 10_f64.powf(v.max(1e-9).log10().floor());
    [1.0, 2.0, 2.5, 5.0, 10.0].into_iter().map(|k| k * base).find(|x| *x >= v * 0.999_999).unwrap_or(v)
}

/// Four to six round numbers between two limits, each with the distance to the next.
pub fn ticks(low: f64, high: f64) -> Vec<(f64, f64)> {
    let step = round_up((high - low) / 5.0);
    let first = (low / step - 1e-6).ceil();
    let count = ((high / step + 1e-6).floor() - first).clamp(0.0, 20.0) as usize;
    (0..=count).map(|i| ((first + i as f64) * step, step)).collect()
}

/// Input of the empty row at the end.
#[derive(Clone, Default)]
struct NewRow {
    x: Option<f64>,
    y: Option<f64>,
    focus: bool,
}

/// Table of points with an empty row at the end for the next one. Returns whether something changed.
pub fn points(ui: &mut Ui, salt: impl std::hash::Hash, heads: [&str; 2], list: &mut Vec<Point2>, height: f32) -> bool {
    let row = metrics_of(ui.ctx()).control + 4.0;
    let neutral = palette(ui.ctx()).element_neutral;
    let id = Id::unique(("new point", egui::util::hash(&salt)));
    let mut new: NewRow = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    let mut changed = false;
    let mut remove = None;
    let count = list.len();
    TableBuilder::new(ui)
        .id_salt(("points", egui::util::hash(&salt)))
        .striped(true)
        .max_scroll_height(height)
        .min_scrolled_height(height.min(200.0))
        .auto_shrink([false, true])
        .cell_layout(Layout::left_to_right(Align::Center))
        .column(Column::exact(30.0))
        .columns(Column::remainder().at_least(70.0), 2)
        .column(Column::exact(34.0))
        .header(row, |mut h| {
            h.col(|_| {});
            for t in heads {
                h.col(|ui| _ = ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.add(egui::Label::new(semibold(t)).truncate())));
            }
            h.col(|_| {});
        })
        .body(|body| {
            body.rows(row, count + 1, |mut r| {
                let i = r.index();
                if let Some(p) = list.get_mut(i) {
                    r.col(|ui| _ = ui.colored_label(neutral, (i + 1).to_string()));
                    for (axis, v) in [&mut p.x, &mut p.y].into_iter().enumerate() {
                        r.col(|ui| {
                            fields::name_next(ui, &format!("{}, row {}", heads[axis], i + 1));
                            changed |= fields::number(ui, (i, axis), v, "", ANY);
                        });
                    }
                    r.col(|ui| {
                        if ui.add(Button::icon_only(Icon::DELETE, format!("Remove row {}", i + 1))).clicked() {
                            remove = Some(i);
                        }
                    });
                } else {
                    r.col(|_| {});
                    r.col(|ui| {
                        if std::mem::take(&mut new.focus) {
                            let field = ui.make_persistent_id("new x").with("field");
                            ui.memory_mut(|m| m.request_focus(field));
                        }
                        fields::name_next(ui, &format!("{}, new row", heads[0]));
                        fields::optional(ui, "new x", &mut new.x, "add", "", ANY);
                    });
                    r.col(|ui| {
                        fields::name_next(ui, &format!("{}, new row", heads[1]));
                        fields::optional(ui, "new y", &mut new.y, "", "", ANY);
                    });
                    r.col(|_| {});
                }
            });
        });
    if let Some(i) = remove {
        list.remove(i);
        changed = true;
    }
    if let (Some(x), Some(y)) = (new.x, new.y) {
        list.push(Point2::new(x, y));
        new = NewRow { focus: true, ..Default::default() };
        changed = true;
    }
    ui.data_mut(|d| d.insert_temp(id, new));
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spreadsheet_text_is_read() {
        let want = Ok(vec![vec![0.0, 40.0], vec![12.5, 30.0]]);
        for t in ["0\t40\n12.5\t30\n", "0\t40\r\n12,5\t30", "0; 40\n12,5; 30", "0,40.0\n12.5,30.0", "0 40\n\n12.5 30", "Flow\tHead\n0\t40\n12.5\t30"] {
            assert_eq!(numbers(t, 2), want, "{t}");
        }
        assert_eq!(numbers("1\t2\t9", 2), Ok(vec![vec![1.0, 2.0]]));
        assert_eq!(numbers("1\n2", 1), Ok(vec![vec![1.0], vec![2.0]]));
    }

    #[test]
    fn scales_have_round_numbers() {
        assert_eq!([0.9, 1.0, 1.2, 2.2, 4.0, 9.0].map(round_up), [1.0, 1.0, 2.0, 2.5, 5.0, 10.0]);
        let t = |a, b| ticks(a, b).into_iter().map(|(v, _)| v).collect::<Vec<_>>();
        assert_eq!(t(0.0, 2.5), [0.0, 0.5, 1.0, 1.5, 2.0, 2.5]);
        assert_eq!(t(-3.0, 130.0), [0.0, 50.0, 100.0]);
        assert_eq!(t(12.0, 12.0), [12.0]);
    }

    #[test]
    fn unreadable_lines_are_named() {
        assert!(numbers("1\t2\nabc\t3", 2).unwrap_err().contains("Line 2"));
        assert!(numbers("1\t2\n3", 2).unwrap_err().contains("fewer than 2"));
        assert!(numbers("Flow\tHead", 2).is_err());
        assert!(numbers("", 1).is_err());
    }
}
