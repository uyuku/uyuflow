//! Patterns of the project: factors as bars that are shaped with the pointer, and as a table.

use egui::{Align, Align2, Context, Layout, Pos2, Rect, Sense, Stroke, TextStyle, Ui, vec2};
use egui_extras::{Column, TableBuilder};
use openbridge_egui::{Button, Dialog, DialogAction, Icon, Severity, message, metrics_of, palette, semibold};
use uyuflow_core::epanet::inp::format_time;
use uyuflow_core::epanet::model::{EpanetModel, Pattern};
use uyuflow_core::swmm::model::SwmmModel;
use uyuflow_core::util::fmt_trim;

use super::DialogView;
use super::book::{Book, empty, visible_height};
use super::items::Item;
use super::table;
use crate::document::Model;
use crate::fields;
use crate::properties::form::{ANY, Form, note};
use crate::properties::sections::{self, PatternKind, SwmmPattern};
use crate::results::plot::value_tip;
use crate::state::State;

#[derive(Debug, Clone, PartialEq)]
struct Body {
    /// Only in SWMM, where it fixes the number of factors.
    kind: Option<PatternKind>,
    comment: String,
    factors: Vec<f64>,
}

const MOST: usize = 100_000;

fn read(model: &Model) -> Result<Vec<(String, Body)>, String> {
    Ok(match model {
        Model::Epanet(m) => {
            let body = |p: &Pattern| Body { kind: None, comment: p.comment.clone(), factors: p.multipliers.clone() };
            m.patterns.iter().map(|p| (p.id.clone(), body(p))).collect()
        }
        Model::Swmm(m) => {
            let body = |p: SwmmPattern| (p.id, Body { kind: Some(p.kind), comment: String::new(), factors: p.factors });
            sections::patterns(m)?.into_iter().map(body).collect()
        }
    })
}

fn write_epanet(m: &mut EpanetModel, list: Vec<(String, Body)>) {
    m.patterns = list.into_iter().map(|(id, b)| Pattern { id, comment: b.comment, multipliers: b.factors }).collect();
}

fn write_swmm(m: &mut SwmmModel, list: Vec<(String, Body)>) {
    let pattern = |(id, b): (String, Body)| SwmmPattern { id, kind: b.kind.unwrap_or(PatternKind::Hourly), factors: b.factors };
    let list: Vec<_> = list.into_iter().map(pattern).collect();
    sections::set_patterns(m, &list);
}

fn average(v: &[f64]) -> f64 {
    v.iter().sum::<f64>() / v.len().max(1) as f64
}

/// Factors with the same shape and an average of 1. `None` when the average is zero.
fn normalized(v: &[f64]) -> Option<Vec<f64>> {
    let a = average(v);
    (a.abs() > 1e-9).then(|| v.iter().map(|x| round(x / a)).collect())
}

/// Without the noise of a division; six digits are more than any demand is known to.
fn round(v: f64) -> f64 {
    (v * 1e6).round() / 1e6
}

/// What a factor applies to.
fn moment(kind: Option<PatternKind>, i: usize, step: i64) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    match kind {
        None => format_time(i as i64 * step),
        Some(PatternKind::Monthly) => MONTHS.get(i).copied().unwrap_or_default().into(),
        Some(PatternKind::Daily) => DAYS.get(i).copied().unwrap_or_default().into(),
        Some(PatternKind::Hourly | PatternKind::Weekend) => format!("{i}:00"),
    }
}

/// Bars that follow the pointer while it is pressed. Returns whether a factor changed.
fn bars(ui: &mut Ui, v: &mut [f64], name: impl Fn(usize) -> String, height: f32) -> bool {
    let p = palette(ui.ctx());
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "Bars of the factors"));
    if v.is_empty() {
        return false;
    }
    let font = TextStyle::Small.resolve(ui.style());
    let plot = Rect::from_min_max(rect.min + vec2(40.0, 8.0), rect.max - vec2(4.0, 20.0));
    let (low, high) = v.iter().fold((0.0_f64, 0.0_f64), |(a, b), x| (a.min(*x), b.max(*x)));
    // The scale stays as it is while a bar is dragged.
    let id = r.id.with("scale");
    let kept: Option<(f64, f64)> = if r.dragged() || r.is_pointer_button_down_on() { ui.data(|d| d.get_temp(id)) } else { None };
    let (low, high) = kept.unwrap_or_else(|| (if low < 0.0 { -table::round_up(-low) } else { 0.0 }, table::round_up((high * 1.1).max(1e-3))));
    ui.data_mut(|d| d.insert_temp(id, (low, high)));
    let y = |f: f64| plot.bottom() - ((f - low) / (high - low)) as f32 * plot.height();
    let width = plot.width() / v.len() as f32;
    let last = v.len() - 1;
    let index = |x: f32| (((x - plot.left()) / width).floor().max(0.0) as usize).min(last);
    let value = |at: Pos2| {
        let f = low + f64::from((plot.bottom() - at.y) / plot.height()) * (high - low);
        (f.clamp(low, high) * 100.0).round() / 100.0
    };

    let mut changed = false;
    let pointer = r.interact_pointer_pos();
    let before: Option<Pos2> = ui.data(|d| d.get_temp(id));
    match pointer {
        Some(at) => ui.data_mut(|d| _ = d.insert_temp(id, at)),
        None => ui.data_mut(|d| d.remove::<Pos2>(id)),
    }
    if let Some(at) = pointer {
        // A quick movement passes over several bars between two frames.
        let from = before.unwrap_or(at);
        let (a, b) = (index(from.x), index(at.x));
        for i in a.min(b)..=a.max(b) {
            let t = if a == b { 1.0 } else { (i as f32 - a as f32) / (b as f32 - a as f32) };
            let new = value(from + (at - from) * t);
            changed |= v[i] != new;
            v[i] = new;
        }
    }

    let paint = ui.painter_at(rect);
    let grid = Stroke::new(1.0, p.border_divider);
    for (f, _) in table::ticks(low, high) {
        paint.hline(plot.x_range(), y(f), grid);
        paint.text(Pos2::new(plot.left() - 6.0, y(f)), Align2::RIGHT_CENTER, fmt_trim(f, 3), font.clone(), p.element_neutral);
    }
    let hovered = r.hover_pos().filter(|q| plot.x_range().contains(q.x)).map(|q| index(q.x));
    let gap = (width * 0.15).min(4.0);
    for (i, f) in v.iter().enumerate() {
        let x = plot.left() + i as f32 * width;
        let bar = Rect::from_two_pos(Pos2::new(x + gap / 2.0, y(0.0)), Pos2::new(x + width - gap / 2.0, y(*f)));
        paint.rect_filled(bar, 1.0, if hovered == Some(i) { p.element_active } else { p.series[0] });
    }
    let a = average(v);
    paint.extend(egui::Shape::dashed_line(&[Pos2::new(plot.left(), y(a)), Pos2::new(plot.right(), y(a))], Stroke::new(1.5, p.element_active), 6.0, 4.0));
    // As many labels as fit.
    let label = |i: usize| paint.layout_no_wrap(name(i), font.clone(), p.element_neutral);
    let every = ((label(v.len() - 1).size().x + 10.0) / width).ceil().max(1.0) as usize;
    let every = [1, 2, 3, 4, 6, 12, 24].into_iter().find(|n| *n >= every).unwrap_or(every);
    for i in (0..v.len()).step_by(every) {
        let g = label(i);
        paint.galley(Pos2::new(plot.left() + (i as f32 + 0.5) * width - g.size().x / 2.0, plot.bottom() + 4.0), g, p.element_neutral);
    }
    if let Some(i) = hovered {
        value_tip(&r, format!("{}: {}", name(i), fmt_trim(v[i], 4)));
    }
    changed
}

/// Table of the factors. With `free`, rows can be added and removed.
fn factors(ui: &mut Ui, id: &str, v: &mut Vec<f64>, free: bool, name: impl Fn(usize) -> String, height: f32) -> bool {
    let row = metrics_of(ui.ctx()).control + 4.0;
    let neutral = palette(ui.ctx()).element_neutral;
    let (mut changed, mut remove, mut add) = (false, None, None);
    let count = v.len();
    TableBuilder::new(ui)
        .id_salt(("factors", id))
        .striped(true)
        .max_scroll_height(height)
        .auto_shrink([false, true])
        .cell_layout(Layout::left_to_right(Align::Center))
        .column(Column::exact(56.0))
        .column(Column::remainder())
        .column(Column::exact(if free { 34.0 } else { 2.0 }))
        .header(row, |mut h| {
            h.col(|ui| _ = ui.label(semibold("Time")));
            h.col(|ui| _ = ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(semibold("Factor"))));
            h.col(|_| {});
        })
        .body(|body| {
            body.rows(row, count + usize::from(free), |mut r| {
                let i = r.index();
                r.col(|ui| _ = ui.colored_label(neutral, name(i)));
                if let Some(f) = v.get_mut(i) {
                    r.col(|ui| {
                        fields::name_next(ui, &format!("Factor at {}", name(i)));
                        changed |= fields::number(ui, i, f, "", ANY);
                    });
                    r.col(|ui| {
                        if free && ui.add_enabled(count > 1, Button::icon_only(Icon::DELETE, format!("Remove the factor at {}", name(i)))).clicked() {
                            remove = Some(i);
                        }
                    });
                } else {
                    r.col(|ui| {
                        fields::name_next(ui, "New factor");
                        fields::optional(ui, "new", &mut add, "add", "", ANY);
                    });
                    r.col(|_| {});
                }
            });
        });
    if let Some(i) = remove {
        v.remove(i);
    }
    v.extend(add);
    changed || remove.is_some() || add.is_some()
}

pub struct Patterns {
    book: Book<Body>,
    multiply: f64,
    pasted: Option<Result<usize, String>>,
    /// Line of the file that prevents editing.
    unreadable: Option<String>,
}

impl Patterns {
    pub fn new(s: &State) -> Self {
        let (list, unreadable) = match read(s.doc.model()) {
            Ok(list) => (list, None),
            Err(line) => (Vec::new(), Some(line)),
        };
        Self { book: Book::new(Item::Pattern, list, s.doc.revision()), multiply: 1.1, pasted: None, unreadable }
    }

    fn editor(&mut self, ui: &mut Ui, model: &Model, height: f32) {
        let step = match model {
            Model::Epanet(m) => m.times.pattern_step,
            Model::Swmm(_) => 3600,
        };
        let mut f = Form::default();
        self.book.name_row(ui, &mut f, model);
        let owners = self.book.owners(model).join(", ");
        let Some(n) = self.book.current() else { 
            return empty(ui, Item::Pattern, if matches!(model, Model::Epanet(_)) {
                "Patterns change demands, levels and prices over time."
            } else {
                "Patterns change dry weather and other inflows over time."
            });
        };
        let (id, b) = (n.id.clone(), &mut n.body);
        match &mut b.kind {
            Some(kind) => {
                f.choice(ui, "Factors for", kind, PatternKind::ALL, |k| k.name().into());
                b.factors.resize(kind.len(), 1.0);
            }
            None => {
                f.text(ui, "Description", &mut b.comment, "none");
                let mut count = b.factors.len() as u32;
                f.count(ui, "Number of factors", &mut count, 1..=MOST as u32);
                if count as usize != b.factors.len() {
                    b.factors.resize(count as usize, 1.0);
                }
                note(ui, format!("Each factor lasts {} h, so the pattern repeats every {} h.", format_time(step), format_time(step * i64::from(count))));
            }
        }
        if !owners.is_empty() {
            ui.add(egui::Label::new(egui::RichText::new(format!("Used by {owners}")).small()).truncate());
        }
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            table::paste_button(ui, "one column");
            table::copy_button(ui, || b.factors.iter().map(|v| format!("{}\n", uyuflow_core::util::fmt_num(*v))).collect());
            ui.separator();
            let size = vec2(70.0, metrics_of(ui.ctx()).control);
            ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
                fields::name_next(ui, "Multiply by");
                fields::number(ui, "multiply", &mut self.multiply, "", ANY)
            });
            if ui.add(Button::new("Multiply")).on_hover_text("Multiplies every factor").clicked() {
                b.factors.iter_mut().for_each(|v| *v = round(*v * self.multiply));
            }
            let mean = average(&b.factors);
            let even = normalized(&b.factors).filter(|_| (mean - 1.0).abs() > 5e-7);
            let button = ui.add_enabled(even.is_some(), Button::new("Set average to 1"));
            let why = if mean.abs() <= 1e-9 { "The average is 0" } else { "The average is 1" };
            if button.on_hover_text("Keeps the shape. The base demand is then the average demand.").on_disabled_hover_text(why).clicked()
                && let Some(new) = even
            {
                b.factors = new;
            }
        });
        let room = (height - 190.0).max(160.0);
        let name = |i: usize| moment(b.kind, i, step);
        ui.horizontal_top(|ui| {
            ui.allocate_ui(vec2(190.0_f32.min(ui.available_width() * 0.4), room), |ui| {
                ui.vertical(|ui| {
                    if factors(ui, &id, &mut b.factors, b.kind.is_none(), name, room - 40.0) {
                        self.pasted = None;
                    }
                });
            });
            ui.vertical(|ui| {
                bars(ui, &mut b.factors, name, room - 24.0);
                let (low, high) = b.factors.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), x| (a.min(*x), b.max(*x)));
                note(ui, format!("Average {}, lowest {}, highest {}. Draw over the bars to shape them.", fmt_trim(average(&b.factors), 3), fmt_trim(low, 3), fmt_trim(high, 3)));
            });
        });
        match &self.pasted {
            Some(Ok(rows)) => _ = note(ui, if *rows == 1 { "1 factor was pasted.".into() } else { format!("{rows} factors were pasted.") }),
            Some(Err(why)) => _ = message(ui, Severity::Caution, format!("Nothing was pasted. {why}.")),
            None => {}
        }
    }

    fn paste(&mut self, text: &str) {
        let Some(n) = self.book.current() else { return };
        let rows = table::numbers(text, 1).and_then(|rows| {
            let need = n.body.kind.map(PatternKind::len);
            match need {
                Some(need) if need != rows.len() => Err(format!("This pattern needs {need} factors, the clipboard has {}", rows.len())),
                _ if rows.len() > MOST => Err(format!("A pattern can have {MOST} factors at most")),
                _ => Ok(rows),
            }
        });
        if let Ok(rows) = &rows {
            n.body.factors = rows.iter().map(|r| r[0]).collect();
        }
        self.pasted = Some(rows.map(|r| r.len()));
    }
}

impl DialogView for Patterns {
    fn name(&self) -> &'static str {
        "Patterns"
    }

    fn show(&mut self, ctx: &Context, s: &mut State) -> bool {
        let model = s.doc.model().clone();
        let kind = if s.doc.is_epanet() { None } else { Some(PatternKind::Hourly) };
        if self.book.draft.value.iter().any(|n| n.body.kind.is_some() != kind.is_some()) {
            // A project of the other engine was opened.
            return false;
        }
        if let Some(line) = &self.unreadable {
            let action = Dialog::new(self.name(), Icon::BARS, [560.0, 220.0]).show(ctx, |ui| {
                message(ui, Severity::Warning, format!("The patterns cannot be edited, because this line of the file is not readable: {line}"));
                note(ui, "Correct it in the .inp file. It is kept as it is until then.");
            });
            return action == DialogAction::None;
        }
        let fresh = || Body { kind, comment: String::new(), factors: vec![1.0; 24] };
        self.book.sync(s, || read(&model).unwrap_or_default(), fresh);
        if let Some(text) = table::take_paste(ctx) {
            self.paste(&text);
        }
        let can = self.book.draft.can_apply();
        let action = Dialog::new(self.name(), Icon::BARS, [860.0, 620.0]).accept("Apply", can).show(ctx, |ui| {
            self.book.draft.notice(ui);
            let height = visible_height(ui);
            ui.horizontal_top(|ui| {
                let side = 200.0_f32.min(ui.available_width() * 0.35);
                ui.allocate_ui(vec2(side, height), |ui| {
                    ui.vertical(|ui| {
                        let detail = |b: &Body| b.kind.map_or_else(|| format!("{} factors", b.factors.len()), |k| k.keyword().to_lowercase());
                        self.book.list(ui, &model, height, fresh, detail, |b| b.factors.is_empty());
                    });
                });
                ui.add_space(metrics_of(ui.ctx()).row / 4.0);
                ui.vertical(|ui| self.editor(ui, &model, height));
            });
        });
        if action == DialogAction::Accept {
            match &model {
                Model::Epanet(_) => self.book.apply_epanet(s, "Edit patterns", write_epanet),
                Model::Swmm(_) => self.book.apply_swmm(s, "Edit patterns", write_swmm),
            }
        }
        action == DialogAction::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_average_becomes_one() {
        let v = normalized(&[0.5, 1.0, 3.0]).unwrap();
        assert!((average(&v) - 1.0).abs() < 1e-6);
        assert!((v[2] / v[0] - 6.0).abs() < 1e-4);
        assert_eq!(normalized(&[1.0, -1.0]), None);
    }

    #[test]
    fn factors_are_named_by_their_time() {
        assert_eq!(moment(None, 3, 1800), "1:30");
        assert_eq!((moment(Some(PatternKind::Monthly), 11, 0), moment(Some(PatternKind::Daily), 0, 0)), ("Dec".into(), "Sun".into()));
        assert_eq!(moment(Some(PatternKind::Weekend), 23, 0), "23:00");
    }
}
