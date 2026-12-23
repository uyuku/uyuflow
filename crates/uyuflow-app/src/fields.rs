//! Input fields. A value is taken over when the field is left or Enter is pressed. An impossible one stays in the
//! field, marked and with the reason, until it is corrected or Esc restores the old value.

use std::fmt::Debug;
use std::hash::Hash;
use std::ops::RangeInclusive;

use egui::{Align2, Id, Key, RichText, Stroke, TextEdit, Ui};
use openbridge_egui::palette;
use uyuflow_core::util::{fmt_num, parse_num};

#[derive(Clone, Default)]
struct Draft {
    text: String,
    error: String,
}

/// Lower limit for values that must not be zero.
pub const ABOVE_ZERO: f64 = f64::MIN_POSITIVE;

/// Gives the next field of this module the name that screen readers announce.
pub fn name_next(ui: &Ui, name: &str) {
    ui.data_mut(|d| d.insert_temp(Id::unique("field name"), name.to_owned()));
}

/// Number as people type it: a decimal comma is accepted.
pub fn parse_typed(s: &str) -> Option<f64> {
    let s = s.trim();
    if s.matches(',').count() == 1 && !s.contains('.') { parse_num(&s.replace(',', ".")) } else { parse_num(s) }
}

fn check(v: f64, range: &RangeInclusive<f64>, unit: &str) -> Result<f64, String> {
    let (a, b) = (*range.start(), *range.end());
    let n = |v: f64| format!("{} {unit}", fmt_num(v)).trim_end().to_owned();
    match (a.is_finite(), b.is_finite()) {
        _ if range.contains(&v) => Ok(v),
        _ if a == ABOVE_ZERO && v <= 0.0 => Err("Must be greater than 0".into()),
        (true, true) => Err(format!("Must be between {} and {}", fmt_num(a), n(b))),
        (true, false) => Err(format!("Must be at least {}", n(a))),
        _ => Err(format!("Must be at most {}", n(b))),
    }
}

/// Text field that yields a value once it is left with acceptable content.
pub fn parsed<T>(
    ui: &mut Ui, salt: impl Hash + Debug, current: &str, hint: &str, unit: &str, align: Align2,
    parse: impl Fn(&str) -> Result<T, String>,
) -> Option<T> {
    let p = palette(ui.ctx());
    let id = ui.make_persistent_id(salt).with("field");
    let name: Option<String> = ui.data_mut(|d| d.remove_temp(Id::unique("field name")));
    let draft: Option<Draft> = ui.data(|d| d.get_temp(id));
    let error = draft.as_ref().map(|d| d.error.clone()).unwrap_or_default();
    let mut text = draft.as_ref().map_or_else(|| current.to_owned(), |d| d.text.clone());
    let mut done = None;
    ui.scope(|ui| {
        if !error.is_empty() {
            let line = Stroke::new(2.0, openbridge_egui::Severity::Alarm.color(p));
            let w = &mut ui.visuals_mut().widgets;
            [&mut w.inactive, &mut w.hovered, &mut w.active].into_iter().for_each(|w| w.bg_stroke = line);
        }
        let label = (!unit.is_empty()).then(|| {
            let font = egui::TextStyle::Small.resolve(ui.style());
            ui.painter().layout_no_wrap(unit.to_owned(), font, p.element_neutral)
        });
        // Units line up below each other in a form.
        let room = label.as_ref().map_or(0.0, |g| g.size().x.max(30.0) + ui.spacing().item_spacing.x);
        let width = (ui.available_width() - room).max(40.0);
        let r = ui.add(TextEdit::singleline(&mut text).id(id).hint_text(hint).desired_width(width).align(align));
        if let Some(name) = name {
            ui.ctx().accesskit_node_builder(r.id, |n| n.set_label(name));
        }
        if label.is_some() {
            ui.add_sized([room - ui.spacing().item_spacing.x, r.rect.height()], |ui: &mut Ui| {
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.label(RichText::new(unit).small().color(p.element_neutral))
                })
                .inner
            });
        }
        if r.changed() {
            ui.data_mut(|d| d.insert_temp(id, Draft { text: text.clone(), error: String::new() }));
        }
        if r.gained_focus() {
            select_all(ui, id, text.chars().count());
        }
        if r.lost_focus() {
            let draft: Option<Draft> = ui.data(|d| d.get_temp(id));
            let cancelled = ui.input(|i| i.key_pressed(Key::Escape));
            match draft.map(|d| if cancelled { None } else { Some((parse(&d.text), d.text)) }) {
                Some(Some((Err(error), text))) => _ = ui.data_mut(|d| d.insert_temp(id, Draft { text, error })),
                Some(Some((Ok(v), _))) => {
                    done = Some(v);
                    ui.data_mut(|d| d.remove::<Draft>(id));
                }
                _ => ui.data_mut(|d| d.remove::<Draft>(id)),
            }
        }
        if !error.is_empty() {
            r.show_tooltip_text(error);
        }
    });
    done
}

fn select_all(ui: &Ui, id: Id, chars: usize) {
    use egui::text::{CCursor, CCursorRange};
    if let Some(mut state) = TextEdit::load_state(ui.ctx(), id) {
        state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(chars))));
        state.store(ui.ctx(), id);
    }
}

/// Returns whether the value changed.
pub fn number(ui: &mut Ui, salt: impl Hash + Debug, value: &mut f64, unit: &str, range: RangeInclusive<f64>) -> bool {
    let parse = |s: &str| parse_typed(s).ok_or("Not a number".into()).and_then(|v| check(v, &range, unit));
    match parsed(ui, salt, &fmt_num(*value), "", unit, Align2::RIGHT_CENTER, parse) {
        Some(v) if v != *value => {
            *value = v;
            true
        }
        _ => false,
    }
}

/// An empty field means "no value"; `hint` says what applies then.
pub fn optional(
    ui: &mut Ui, salt: impl Hash + Debug, value: &mut Option<f64>, hint: &str, unit: &str, range: RangeInclusive<f64>,
) -> bool {
    let parse = |s: &str| {
        if s.trim().is_empty() {
            return Ok(None);
        }
        parse_typed(s).ok_or("Not a number".into()).and_then(|v| check(v, &range, unit)).map(Some)
    };
    let current = value.map(fmt_num).unwrap_or_default();
    match parsed(ui, salt, &current, hint, unit, Align2::RIGHT_CENTER, parse) {
        Some(v) if v != *value => {
            *value = v;
            true
        }
        _ => false,
    }
}

pub fn text(ui: &mut Ui, salt: impl Hash + Debug, value: &mut String, hint: &str) -> bool {
    match parsed(ui, salt, value, hint, "", Align2::LEFT_CENTER, |s| Ok(s.to_owned())) {
        Some(v) if v != *value => {
            *value = v;
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_numbers() {
        assert_eq!(parse_typed(" 12,5 "), Some(12.5));
        assert_eq!(parse_typed("1.25e3"), Some(1250.0));
        assert_eq!(parse_typed("1,234.5"), None);
        assert_eq!(parse_typed("12 m"), None);
        assert_eq!(parse_typed("inf"), None);
    }

    #[test]
    fn refusals_name_the_limit() {
        assert_eq!(check(5.0, &(0.0..=10.0), "m"), Ok(5.0));
        assert_eq!(check(-1.0, &(0.0..=10.0), "m"), Err("Must be between 0 and 10 m".into()));
        assert_eq!(check(-1.0, &(0.0..=f64::INFINITY), ""), Err("Must be at least 0".into()));
        assert_eq!(check(0.0, &(ABOVE_ZERO..=f64::INFINITY), "m"), Err("Must be greater than 0".into()));
    }
}
