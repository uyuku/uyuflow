//! Rows of a form: label, editor and unit. A form remembers which row changed, which names the undo step.

use std::ops::RangeInclusive;

use egui::{Align2, Response, RichText, Sense, Ui};
use openbridge_egui::{Button, Icon, Severity, metrics_of, palette, property, semibold, switch};
use uyuflow_core::epanet::inp::{format_time, parse_time};

use crate::dialogs::items::{self, Item};
use crate::fields;
use crate::state::State;

pub const ANY: RangeInclusive<f64> = f64::NEG_INFINITY..=f64::INFINITY;
pub const NOT_NEGATIVE: RangeInclusive<f64> = 0.0..=f64::INFINITY;
pub const POSITIVE: RangeInclusive<f64> = fields::ABOVE_ZERO..=f64::INFINITY;
pub const FRACTION: RangeInclusive<f64> = 0.0..=1.0;
pub const PERCENT: RangeInclusive<f64> = 0.0..=100.0;

#[derive(Default)]
pub struct Form {
    changed: Option<String>,
    help: Option<&'static str>,
}

/// `1:30`, `90 min` or hours as a number, to seconds.
pub fn typed_time(text: &str) -> Result<i64, String> {
    let text = text.trim().replace(',', ".");
    let split = text.find(|c: char| c.is_alphabetic()).unwrap_or(text.len());
    let (value, unit) = text.split_at(split);
    let unit = match unit.trim() {
        "h" => "HOURS",
        "s" => "SEC",
        "d" => "DAYS",
        u => u,
    };
    parse_time(value.trim(), &unit.to_ascii_uppercase()).ok_or_else(|| "Not a time. Write 1:30, 90 min or 1.5".to_owned())
}

impl Form {
    /// The label of the last row that changed.
    pub fn finish(self) -> Option<String> {
        self.changed
    }

    pub fn is_changed(&self) -> bool {
        self.changed.is_some()
    }

    pub fn mark(&mut self, what: impl Into<String>) {
        self.changed = Some(what.into());
    }

    /// Text shown when the pointer rests on the next row.
    pub fn help(&mut self, text: &'static str) -> &mut Self {
        self.help = Some(text);
        self
    }

    pub fn row(&mut self, ui: &mut Ui, label: &str, edit: impl FnOnce(&mut Ui) -> bool) {
        let help = self.help.take();
        let r = ui.scope(|ui| {
            property(ui, label, |ui| {
                fields::name_next(ui, label);
                edit(ui)
            })
        });
        if let Some(help) = help {
            r.response.on_hover_text(help);
        }
        if r.inner {
            self.mark(label);
        }
    }

    pub fn number(&mut self, ui: &mut Ui, label: &str, v: &mut f64, unit: &str, range: RangeInclusive<f64>) {
        self.row(ui, label, |ui| fields::number(ui, label, v, unit, range));
    }

    /// An empty field means "no value"; `hint` says what applies then.
    pub fn optional(
        &mut self, ui: &mut Ui, label: &str, v: &mut Option<f64>, hint: &str, unit: &str, range: RangeInclusive<f64>,
    ) {
        self.row(ui, label, |ui| fields::optional(ui, label, v, hint, unit, range));
    }

    pub fn text(&mut self, ui: &mut Ui, label: &str, v: &mut String, hint: &str) {
        self.row(ui, label, |ui| fields::text(ui, label, v, hint));
    }

    /// Text that `check` may refuse.
    pub fn checked(
        &mut self, ui: &mut Ui, label: &str, v: &mut String, hint: &str, check: impl Fn(&str) -> Result<String, String>,
    ) {
        self.row(ui, label, |ui| match fields::parsed(ui, label, v, hint, "", Align2::LEFT_CENTER, check) {
            Some(new) if new != *v => {
                *v = new;
                true
            }
            _ => false,
        });
    }

    pub fn count(&mut self, ui: &mut Ui, label: &str, v: &mut u32, range: RangeInclusive<u32>) {
        let (a, b) = (*range.start(), *range.end());
        let parse = |t: &str| match t.trim().parse::<u32>() {
            Ok(n) if range.contains(&n) => Ok(n),
            Ok(_) if b == u32::MAX => Err(format!("Must be at least {a}")),
            Ok(_) => Err(format!("Must be between {a} and {b}")),
            Err(_) => Err("Not a whole number".to_owned()),
        };
        self.row(ui, label, |ui| match fields::parsed(ui, label, &v.to_string(), "", "", Align2::RIGHT_CENTER, parse) {
            Some(n) if n != *v => {
                *v = n;
                true
            }
            _ => false,
        });
    }

    /// Duration in seconds, shown as `h:mm`.
    pub fn time(&mut self, ui: &mut Ui, label: &str, v: &mut i64, least: i64) {
        let parse = |t: &str| typed_time(t).and_then(|t| at_least(t, least));
        self.row(ui, label, |ui| match fields::parsed(ui, label, &format_time(*v), "", "h:mm", Align2::RIGHT_CENTER, parse) {
            Some(t) if t != *v => {
                *v = t;
                true
            }
            _ => false,
        });
    }

    pub fn optional_time(&mut self, ui: &mut Ui, label: &str, v: &mut Option<i64>, hint: &str, least: i64) {
        let parse = |t: &str| {
            if t.trim().is_empty() { Ok(None) } else { typed_time(t).and_then(|t| at_least(t, least)).map(Some) }
        };
        let current = v.map(format_time).unwrap_or_default();
        self.row(ui, label, |ui| match fields::parsed(ui, label, &current, hint, "h:mm", Align2::RIGHT_CENTER, parse) {
            Some(t) if t != *v => {
                *v = t;
                true
            }
            _ => false,
        });
    }

    pub fn choice<T: PartialEq + Clone>(
        &mut self, ui: &mut Ui, label: &str, v: &mut T, options: impl IntoIterator<Item = T>, name: impl Fn(&T) -> String,
    ) {
        self.row(ui, label, |ui| choice(ui, label, v, options, name));
    }

    pub fn switch(&mut self, ui: &mut Ui, label: &str, v: &mut bool) {
        let r = switch(ui, v, label);
        let changed = r.changed();
        if let Some(help) = self.help.take() {
            r.on_hover_text(help);
        }
        if changed {
            self.mark(label);
        }
    }

    /// Choice of a curve, pattern or time series, with a button that opens it in its editor. `none` is the text for an
    /// empty reference; an empty `none` means that something has to be chosen.
    pub fn reference(&mut self, ui: &mut Ui, s: &mut State, label: &str, v: &mut String, item: Item, none: &str) {
        self.row(ui, label, |ui| reference(ui, s, label, v, item, none));
    }
}

fn at_least(t: i64, least: i64) -> Result<i64, String> {
    if t >= least { Ok(t) } else { Err(format!("Must be at least {}", format_time(least))) }
}

/// Drop-down that screen readers announce with the label of its row.
pub fn choice<T: PartialEq + Clone>(
    ui: &mut Ui, label: &str, v: &mut T, options: impl IntoIterator<Item = T>, name: impl Fn(&T) -> String,
) -> bool {
    let id = ui.make_persistent_id(egui::IdSalt::new(label));
    let changed = openbridge_egui::choice(ui, label, v, options, &name);
    ui.ctx().accesskit_node_builder(id, |n| n.set_label(label));
    let shown = name(v);
    // Long names are cut off in the closed list.
    if shown.chars().count() > 14 && let Some(r) = ui.ctx().read_response(id) {
        r.on_hover_text(shown);
    }
    changed
}

pub fn reference(ui: &mut Ui, s: &mut State, label: &str, v: &mut String, item: Item, none: &str) -> bool {
    let mut changed = false;
    let current = v.clone();
    let known = current.is_empty() || items::exists(s.doc.model(), item, &current);
    let shown = |id: &String| match id.as_str() {
        "" if none.is_empty() => format!("Choose a {}", item.noun()),
        "" => none.to_owned(),
        id if !known && id == current => format!("{id} (missing)"),
        id => id.to_owned(),
    };
    ui.scope(|ui| {
        ui.set_max_width(ui.available_width() - metrics_of(ui.ctx()).control - ui.spacing().item_spacing.x);
        let mut value = v.clone();
        let ids = items::ids(s.doc.model(), item).into_iter();
        let options = (!none.is_empty()).then(String::new).into_iter().chain(ids);
        changed = choice(ui, label, &mut value, options, shown);
        if changed {
            *v = value;
        }
    });
    let (icon, action) = match v.as_str() {
        "" => (Icon::WIDGET_ADD, format!("New {}", item.noun())),
        id => (Icon::EDIT, format!("Edit {} {id}", item.noun())),
    };
    if ui.add(Button::icon_only(icon, action.as_str())).clicked() {
        items::open(s, item, (known && !v.is_empty()).then_some(v.as_str()));
    }
    changed
}

/// Section that opens on a click. It starts open when `used`, and says so while it is closed.
pub fn group(ui: &mut Ui, title: &str, used: bool, add: impl FnOnce(&mut Ui)) {
    let (p, row) = (palette(ui.ctx()), metrics_of(ui.ctx()).row);
    // The choice holds for every element, so that one can click through the network with the same group open.
    let id = egui::Id::unique(("group", title));
    let chosen: Option<bool> = ui.data(|d| d.get_temp(id));
    let mut open = chosen.unwrap_or(used);
    ui.add_space(4.0);
    let (rect, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), row), Sense::click());
    if r.clicked() {
        open = !open;
        ui.data_mut(|d| d.insert_temp(id, open));
    }
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::DisclosureTriangle, true, open, title));
    let (bg, _, _) = p.flat.at(true, r.hovered(), r.is_pointer_button_down_on());
    ui.painter().rect_filled(rect, 4.0, bg);
    if r.has_focus() {
        ui.painter().rect_stroke(rect, 4.0, ui.visuals().selection.stroke, egui::StrokeKind::Inside);
    }
    let icon = if open { Icon::CHEVRON_DOWN } else { Icon::CHEVRON_RIGHT };
    let at = egui::Rect::from_center_size(egui::pos2(rect.left() + 9.0, rect.center().y), egui::Vec2::splat(16.0));
    icon.paint(ui, at, p.element_neutral);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.with_min_x(at.right() + 5.0)));
    child.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.add(egui::Label::new(semibold(title).color(p.element_neutral)).selectable(false));
        if used && !open {
            ui.add(egui::Label::new(RichText::new("in use").small().color(p.element_neutral)).selectable(false));
        }
    });
    if open {
        add(ui);
    }
}

/// Small explaining text below a row.
pub fn note(ui: &mut Ui, text: impl Into<String>) -> Response {
    let color = palette(ui.ctx()).element_neutral;
    ui.add(egui::Label::new(RichText::new(text).small().color(color)).wrap())
}

/// A fact about the element that cannot be edited here.
pub fn fact(ui: &mut Ui, label: &str, value: impl Into<String>, unit: &str) {
    let p = palette(ui.ctx());
    property(ui, label, |ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let g = ui.painter().layout_no_wrap(unit.to_owned(), egui::TextStyle::Small.resolve(ui.style()), p.element_neutral);
            if !unit.is_empty() {
                // Same place as the units of the fields above and below.
                let (rect, _) = ui.allocate_exact_size(egui::vec2(g.size().x.max(30.0), g.size().y), Sense::hover());
                ui.painter().galley(egui::pos2(rect.left(), rect.top()), g, p.element_neutral);
            }
            ui.add(egui::Label::new(value.into()).truncate());
        });
    });
}

pub fn warn(ui: &mut Ui, text: impl Into<String>) {
    openbridge_egui::message(ui, Severity::Caution, text.into());
}

#[cfg(test)]
mod tests {
    use super::typed_time;

    #[test]
    fn times_as_people_type_them() {
        assert_eq!(typed_time("1:30"), Ok(5400));
        assert_eq!(typed_time(" 1,5 "), Ok(5400));
        assert_eq!(typed_time("90 min"), Ok(5400));
        assert_eq!(typed_time("90min"), Ok(5400));
        assert_eq!(typed_time("30 s"), Ok(30));
        assert_eq!(typed_time("2 d"), Ok(172_800));
        assert_eq!(typed_time("0:05:30"), Ok(330));
        assert!(typed_time("soon").is_err());
        assert!(typed_time("-1").is_err());
        assert!(typed_time("").is_err());
    }
}
