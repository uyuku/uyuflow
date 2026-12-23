//! Property editors for one element.

pub mod epanet;
pub mod form;
pub mod materials;
mod results;
pub mod sections;
pub mod swmm;
#[cfg(test)]
pub mod tests;

pub use results::readable;

use egui::{Align, Align2, Id, Layout, Sense, Ui, vec2};
use openbridge_egui::{Button, Icon, metrics_of, palette, section, semibold};
use uyuflow_core::epanet::model::RenameError;
use uyuflow_core::geo::crs::Crs;
use uyuflow_core::geo::elevation::ElevationProvenance;
use uyuflow_core::geometry::Point2;
use uyuflow_core::util::{fmt_num, fmt_trim};

use crate::command::Command;
use crate::document::Model;
use crate::edit;
use crate::element::{Element, Kind};
use crate::fields;
use crate::panels::browser::kind_icon;
use crate::state::{Pick, State};
use form::{ANY, Form, fact, note};

pub fn show(ui: &mut Ui, s: &mut State, e: &Element) {
    forget_old_pick(s, e);
    if header(ui, s, e) {
        // The element has another ID now; the next frame shows it.
        return;
    }
    match s.doc.model().clone() {
        Model::Epanet(m) => epanet::show(ui, s, &m, e),
        Model::Swmm(m) => swmm::show(ui, s, &m, e),
    }
    results::show(ui, s, e);
    ui.add_space(12.0);
}

/// Returns whether the element was renamed.
fn header(ui: &mut Ui, s: &mut State, e: &Element) -> bool {
    let p = palette(ui.ctx());
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(20.0, metrics_of(ui.ctx()).control), Sense::hover());
        kind_icon(ui, e.kind, egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(20.0)), p.element_active);
        ui.label(semibold(e.kind.name()));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            for c in [Command::Delete, Command::ZoomSelection] {
                let name = if c == Command::Delete { "Delete" } else { "Show on the map" };
                if ui.add(Button::icon_only(c.icon(), name)).clicked() {
                    s.send(c);
                }
            }
        });
    });
    if e.kind == Kind::Label {
        return false;
    }
    let mut renamed = false;
    Form::default().row(ui, "ID", |ui| {
        let check = |new: &str| if new.trim() == e.id { Ok(None) } else { rename_check(s.doc.model(), e, new).map(Some) };
        if let Some(Some(new)) = fields::parsed(ui, "ID", &e.id, "", "", Align2::LEFT_CENTER, check) {
            rename(s, e, &new);
            renamed = true;
        }
        renamed
    });
    renamed
}

/// The ID as it would be stored, or why it cannot be used.
fn rename_check(model: &Model, e: &Element, new: &str) -> Result<String, String> {
    let done = match model {
        Model::Epanet(m) => rename_epanet(&mut (**m).clone(), e, new),
        Model::Swmm(m) => rename_swmm(&mut (**m).clone(), e, new),
    };
    done.map(|()| new.trim().to_owned()).map_err(|e| {
        let text = e.to_string();
        text[..1].to_uppercase() + &text[1..]
    })
}

fn rename_epanet(m: &mut uyuflow_core::epanet::model::EpanetModel, e: &Element, new: &str) -> Result<(), RenameError> {
    if e.kind.is_node() { m.rename_node(&e.id, new) } else { m.rename_link(&e.id, new) }
}

fn rename_swmm(m: &mut uyuflow_core::swmm::model::SwmmModel, e: &Element, new: &str) -> Result<(), RenameError> {
    let target = e.swmm().ok_or_else(|| RenameError::NotFound(e.id.clone()))?;
    m.rename(&target, new)
}

fn rename(s: &mut State, e: &Element, new: &str) {
    let label = format!("Rename {} to {new}", e.phrase());
    s.doc.edit_epanet(&label, |m| _ = rename_epanet(m, e, new));
    s.doc.edit_swmm(&label, |m| _ = rename_swmm(m, e, new));
    s.doc.select_only(Element::new(e.kind, new));
}

/// `Diameter of pipe 12`: the name of an undo step.
fn step(what: &str, e: &Element) -> String {
    format!("{what} of {}", e.phrase())
}

/// Tags and descriptions become part of a line of the file.
pub fn one_line(text: &str) -> Result<String, String> {
    if text.contains([';', '"']) {
        return Err("Cannot contain semicolons or quotation marks".into());
    }
    Ok(text.split_whitespace().collect::<Vec<_>>().join(" "))
}

// --- Position ------------------------------------------------------------------------------

fn position(ui: &mut Ui, s: &mut State, e: &Element) {
    let Some(at) = s.doc.position(e) else { return };
    let (x, y, unit) = match s.doc.crs() {
        Some(Crs::Wgs84) => ("Longitude", "Latitude", "°"),
        Some(Crs::Local { .. }) | None => ("X", "Y", ""),
        Some(_) => ("Easting", "Northing", "m"),
    };
    let (mut f, mut to) = (Form::default(), at);
    f.number(ui, x, &mut to.x, unit, ANY);
    f.number(ui, y, &mut to.y, unit, ANY);
    if f.is_changed() {
        edit::place(s, e, to);
    }
}

/// Where an elevation comes from.
fn elevation_source(ui: &mut Ui, record: Option<&ElevationProvenance>, value: f64) {
    let text = match record {
        // Someone changed the value without the program knowing.
        Some(r) if (r.value - value).abs() > 1e-6 => "Source of the elevation: unknown, it differs from the recorded value".into(),
        Some(r) => {
            let mut t = format!("Source of the elevation: {}", r.origin.display_name().to_lowercase());
            if let Some(name) = &r.source_name {
                t += &format!(", {name}");
            }
            if let Some(size) = r.source_resolution_meters {
                t += &format!(", {} m grid", fmt_num(size));
            }
            if let Some(v) = &r.vertical_reference {
                t += &format!(", heights in {v}");
            }
            if let Some(day) = r.timestamp.get(..10) {
                t += &format!(", {day}");
            }
            t
        }
        None => "Source of the elevation: not recorded".into(),
    };
    note(ui, text);
}

// --- Links ---------------------------------------------------------------------------------

/// Compares the entered length with the line on the map.
fn map_length(ui: &mut Ui, s: &mut State, e: &Element, line: &[Point2], length: f64) {
    let drawn = s.drawn_length(line);
    let unit = s.length_label();
    if !(drawn > 0.0 && drawn.is_finite()) {
        note(ui, "The line on the map has no length.");
        return;
    }
    let scaled = s.doc.crs().is_some();
    let off = (length / drawn - 1.0) * 100.0;
    // Lengths taken from the map are rounded to 0.01.
    let same = (length - drawn).abs() <= 0.006;
    ui.horizontal_wrapped(|ui| {
        let compare = match () {
            _ if same => ", as entered".to_owned(),
            _ if off.abs() < 0.1 => String::new(),
            _ if off > 1000.0 => ". The entered length is much longer".to_owned(),
            _ => format!(". The entered length is {} % {}", fmt_trim(off.abs(), 1), if off > 0.0 { "longer" } else { "shorter" }),
        };
        let r = note(ui, format!("Length on the map: {} {unit}{compare}", fmt_trim(drawn, 2)));
        if !scaled {
            r.on_hover_text("The drawing has no coordinate system. One drawing unit is taken as one length unit.");
        }
        if !same && ui.add(Button::new("Use map length")).clicked() {
            edit::set_drawn_lengths(s, std::slice::from_ref(&e.id), &step("Length", e), None);
        }
    });
    if !scaled && !same {
        note(ui, "The drawing has no coordinate system, so this may not be the true length.");
    }
}

/// Number of bends and reversing.
fn course(ui: &mut Ui, s: &mut State, e: &Element, bends: usize) {
    ui.horizontal_wrapped(|ui| {
        let count = match bends {
            0 => "No bends".to_owned(),
            1 => "1 bend".to_owned(),
            n => format!("{n} bends"),
        };
        ui.label(count);
        if bends > 0 && ui.add(Button::flat("Straighten")).clicked() {
            edit::clear_vertices(s, e);
        }
        if ui.add(Button::flat("Reverse direction").icon(Icon::REVERSE)).clicked() {
            edit::reverse(s, std::slice::from_ref(e));
        }
    });
}

/// Element that a pending choice on the map belongs to.
fn pick_owner() -> Id {
    Id::unique("property pick")
}

fn forget_old_pick(s: &mut State, e: &Element) {
    let ours = s.pick.as_ref().is_some_and(|p| p.key.starts_with("property"));
    if ours && s.ctx.data(|d| d.get_temp::<Element>(pick_owner())).as_ref() != Some(e) {
        s.pick = None;
    }
}

/// What a node reference may point to.
struct Target {
    label: &'static str,
    /// Has to start with "property".
    key: &'static str,
    accepts: fn(Kind) -> bool,
}

/// Reference to a node, typed or chosen on the map. `check` returns the ID as the project spells it.
fn node_row(
    ui: &mut Ui, s: &mut State, f: &mut Form, e: &Element, t: &Target, v: &mut String,
    check: impl Fn(&str) -> Result<String, String>,
) {
    let picked = s.pick.as_ref().filter(|p| p.key == t.key).and_then(|p| p.result.clone());
    if let Some(p) = picked {
        s.pick = None;
        match check(&p.id) {
            Ok(id) if id != *v => {
                *v = id;
                f.mark(t.label);
            }
            Ok(_) => {}
            Err(why) => s.toast(openbridge_egui::Severity::Caution, why),
        }
    }
    f.row(ui, t.label, |ui| {
        let mut changed = false;
        ui.scope(|ui| {
            ui.set_max_width(ui.available_width() - metrics_of(ui.ctx()).control - ui.spacing().item_spacing.x);
            if let Some(id) = fields::parsed(ui, t.label, v, "none", "", Align2::LEFT_CENTER, &check)
                && id != *v
            {
                *v = id;
                changed = true;
            }
        });
        let waiting = s.pick.as_ref().is_some_and(|p| p.key == t.key);
        if ui.add(Button::icon_only(Icon::CURSOR_POINTER, "Choose on the map").selected(waiting)).clicked() {
            s.pick = (!waiting).then(|| {
                let prompt = format!("Choose \"{}\" of {}", t.label, e.phrase());
                Pick { prompt, accepts: t.accepts, key: t.key, result: None }
            });
            s.ctx.data_mut(|d| d.insert_temp(pick_owner(), e.clone()));
        }
        changed
    });
}

const FROM: Target = Target { label: "From", key: "property from", accepts: Kind::is_node };
const TO: Target = Target { label: "To", key: "property to", accepts: Kind::is_node };

/// Both end nodes of a link.
fn ends(
    ui: &mut Ui, s: &mut State, f: &mut Form, e: &Element, from: &mut String, to: &mut String,
    find: impl Fn(&str) -> Result<String, String>,
) {
    let not = |other: &str, id: String| if id == other { Err("Both ends would be the same node".into()) } else { Ok(id) };
    let (a, b) = (from.clone(), to.clone());
    node_row(ui, s, f, e, &FROM, from, |t| find(t).and_then(|id| not(&b, id)));
    node_row(ui, s, f, e, &TO, to, |t| find(t).and_then(|id| not(&a, id)));
}

/// Value that belongs to the numbers of a form but is only shown.
fn shown(ui: &mut Ui, label: &str, v: f64, decimals: usize, unit: &str) {
    fact(ui, label, fmt_trim(v, decimals), unit);
}

/// Value computed once and kept until `key` changes.
pub fn memo<T: Clone + Send + Sync + 'static>(ui: &Ui, salt: &'static str, key: impl std::hash::Hash, make: impl FnOnce() -> T) -> T {
    let key = egui::util::hash(key);
    let id = Id::unique(("memo", salt));
    if let Some((k, v)) = ui.data(|d| d.get_temp::<(u64, T)>(id))
        && k == key
    {
        return v;
    }
    let v = make();
    ui.data_mut(|d| d.insert_temp(id, (key, v.clone())));
    v
}

pub fn heading(ui: &mut Ui, title: &str) {
    ui.add_space(2.0);
    section(ui, title);
}
