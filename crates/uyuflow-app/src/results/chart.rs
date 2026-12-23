//! Values over time of the selected elements or of the whole system, and other plots of a run.

use std::cell::RefCell;
use std::rc::Rc;

use egui::{Align, Align2, Layout, Popup, PopupCloseBehavior, Rect, ScrollArea, Sense, Tooltip, Ui, UiBuilder, pos2, vec2};
use openbridge_egui::{Button, Icon, Severity, choice, metrics_of, palette, segmented, semibold};
use uyuflow_core::util::read_text_file;

use super::data::{Clock, Line, Plot, Quantity, class, default_quantity, limits, setting_unit, system};
use super::distribution::DistributionView;
use super::measured::{self, Measured, fit};
use super::plot::{Pen, fixed, short, zoom};
use super::pump_view::PumpView;
use super::series::{Figure, KEY, LEAST_HEIGHT, Look, key};
use super::{energy, export, export_menu, hint, needs_results};
use crate::document::Document;
use crate::element::{Element, Kind};
use crate::state::State;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum View {
    #[default]
    Elements,
    System,
    Distribution,
    Pump,
    Energy,
}

impl View {
    const ALL: [Self; 5] = [Self::Elements, Self::System, Self::Distribution, Self::Pump, Self::Energy];

    const fn name(self) -> &'static str {
        match self {
            Self::Elements => "Elements",
            Self::System => "System",
            Self::Distribution => "Distribution",
            Self::Pump => "Pump curve",
            Self::Energy => "Energy",
        }
    }

    /// Pumps of drainage networks have neither a duty point nor an energy account.
    fn exists(self, doc: &Document) -> bool {
        doc.is_epanet() || !matches!(self, Self::Pump | Self::Energy)
    }
}

fn choose_view(ui: &mut Ui, view: &mut View, doc: &Document) {
    ui.scope(|ui| {
        ui.set_max_width(if ui.available_width() < 620.0 { 110.0 } else { 130.0 });
        choice(ui, "chart view", view, View::ALL.into_iter().filter(|v| v.exists(doc)), |v| v.name().to_owned());
    });
}

const TABLES: &[(&str, &[&str])] = &[("Text table", &["csv", "txt", "tsv", "dat"]), ("All files", &["*"])];

/// More lines than this cannot be told apart.
const MAX_LINES: usize = 12;

#[derive(PartialEq)]
struct Key {
    serial: u64,
    revision: u64,
    view: View,
    elapsed: bool,
    elements: Vec<Element>,
    chosen: [Vec<Quantity>; 3],
}

/// File of measured values that was just chosen.
type Inbox = Rc<RefCell<Option<(Element, Quantity, String, Result<String, String>)>>>;

#[derive(Default)]
pub struct ChartView {
    view: View,
    elapsed: bool,
    /// Quantities ticked for nodes, links and areas; empty = the usual one.
    chosen: [Vec<Quantity>; 3],
    pinned: Vec<Element>,
    /// Colour of each element on display; it keeps it while others come and go.
    slots: Vec<(Element, usize)>,
    /// Selected elements that did not fit.
    left_out: usize,
    measured: Vec<Measured>,
    inbox: Inbox,
    zoom: Option<(f64, f64)>,
    hot: Option<(usize, usize)>,
    figure: Figure,
    key: Option<Key>,
    distribution: DistributionView,
    pump: PumpView,
}

impl ChartView {
    pub fn show(&mut self, ui: &mut Ui, s: &mut State) {
        // The panel takes the size of its content.
        ui.set_min_size(ui.available_size());
        if needs_results(ui, s) {
            return;
        }
        if !self.view.exists(&s.doc) {
            self.view = View::Elements;
        }
        let mut view = self.view;
        let mut choose = |ui: &mut Ui, s: &State| choose_view(ui, &mut view, &s.doc);
        match self.view {
            View::Distribution => self.distribution.show(ui, s, &mut choose),
            View::Pump => self.pump.show(ui, s, &mut choose),
            View::Energy => energy::show(ui, s, &mut choose),
            View::Elements | View::System => return self.lines(ui, s),
        }
        self.view = view;
    }

    /// Values over time.
    fn lines(&mut self, ui: &mut Ui, s: &mut State) {
        self.receive(s);
        self.update(&s.doc);
        self.toolbar(ui, s);
        ui.add_space(2.0);
        if self.figure.plots.is_empty() {
            self.nothing(ui, s);
            return;
        }
        let area = ui.available_rect_before_wrap();
        let list_width = (area.width() * 0.42).min(372.0);
        let (plots, list) = area.split_left_right_at_x(area.right() - list_width);
        self.plots(&mut ui.new_child(UiBuilder::new().max_rect(plots)), s);
        self.list(&mut ui.new_child(UiBuilder::new().max_rect(list.with_min_x(list.left() + 10.0))), s);
    }

    fn nothing(&mut self, ui: &mut Ui, s: &State) {
        let text = if s.doc.selection.is_empty() {
            "Select elements on the map to see their values over time."
        } else {
            "The selection has no results. Run the simulation again if it is new."
        };
        hint(ui, text);
        ui.vertical_centered(|ui| {
            if ui.add(Button::new("Show the whole system")).clicked() {
                self.view = View::System;
            }
        });
    }

    // --- Data ----------------------------------------------------------------------------

    /// Pinned elements first, then the selection, as far as they have results.
    fn elements(&mut self, doc: &Document) -> Vec<Element> {
        let known = |e: &Element| default_quantity(doc, e.kind).source(doc, e).is_some();
        self.pinned.retain(known);
        let mut out = self.pinned.clone();
        self.left_out = 0;
        for e in doc.selection.iter().filter(|e| !matches!(e.kind, Kind::Label | Kind::RainGage)) {
            if !self.pinned.contains(e) && known(e) {
                if out.len() < MAX_LINES { out.push(e.clone()) } else { self.left_out += 1 }
            }
        }
        out
    }

    fn update(&mut self, doc: &Document) {
        let elements = if self.view == View::Elements { self.elements(doc) } else { Vec::new() };
        let key = Key {
            serial: doc.results_serial,
            revision: doc.revision(),
            view: self.view,
            elapsed: self.elapsed,
            elements,
            chosen: self.chosen.clone(),
        };
        if self.key.as_ref() == Some(&key) {
            return;
        }
        let Some(results) = doc.results() else { return };
        self.slots.retain(|(e, _)| key.elements.contains(e));
        for e in &key.elements {
            if !self.slots.iter().any(|(x, _)| x == e) {
                let free = (0..).find(|i| !self.slots.iter().any(|(_, s)| s == i)).unwrap_or(0);
                self.slots.push((e.clone(), free));
            }
        }
        let plots = match self.view {
            View::Elements => self.element_plots(doc, &key.elements),
            _ => system(doc),
        };
        let clock = Clock::of(doc.simulated().unwrap_or(doc.model()), self.elapsed);
        let figure = Figure::new(results.times(), clock, plots);
        if figure.times != self.figure.times {
            self.zoom = None;
        }
        self.figure = figure;
        self.hot = None;
        self.key = Some(key);
    }

    /// Everything that depends on the whole network, without drawing it.
    #[cfg(test)]
    pub fn summarise(&mut self, doc: &Document) {
        self.view = View::System;
        self.update(doc);
        self.distribution.prepare(doc, Kind::Junction);
    }

    /// Quantities on offer for the elements of one class.
    fn options(doc: &Document, elements: &[Element], group: usize) -> Vec<Quantity> {
        let mut out = Vec::new();
        for kind in Kind::EPANET.iter().chain(Kind::SWMM).filter(|k| class(**k) == group) {
            if elements.iter().any(|e| e.kind == *kind) {
                for q in Quantity::computed(doc, *kind) {
                    if !out.contains(&q) {
                        out.push(q);
                    }
                }
            }
        }
        out
    }

    /// Quantities shown for one class: the ticked ones, or the usual one of each kind.
    fn shown(&self, doc: &Document, elements: &[Element], group: usize) -> Vec<Quantity> {
        let options = Self::options(doc, elements, group);
        let mut out: Vec<Quantity> = options.iter().copied().filter(|q| self.chosen[group].contains(q)).collect();
        if out.is_empty() {
            for e in elements.iter().filter(|e| class(e.kind) == group) {
                let q = default_quantity(doc, e.kind);
                if options.contains(&q) && !out.contains(&q) {
                    out.push(q);
                }
            }
        }
        out
    }

    fn element_plots(&self, doc: &Document, elements: &[Element]) -> Vec<Plot> {
        let mut plots = Vec::new();
        for group in 0..3 {
            for q in self.shown(doc, elements, group) {
                let mut lines: Vec<Line> = Vec::new();
                for e in elements.iter().filter(|e| class(e.kind) == group && Quantity::computed(doc, e.kind).contains(&q)) {
                    let Some(source) = q.source(doc, e) else { continue };
                    let slot = self.slots.iter().find(|(x, _)| x == e).map_or(0, |s| s.1);
                    lines.push(Line { element: Some(e.clone()), ..Line::new(e.id.clone(), slot, source.values().collect()) });
                }
                let Some(first) = lines.first().and_then(|l| l.element.clone()) else { continue };
                let one_kind = lines.iter().all(|l| l.element.as_ref().is_some_and(|e| e.kind == first.kind));
                let unit = match (q, doc.epanet()) {
                    (Quantity::Setting, Some(m)) if lines.len() == 1 => setting_unit(m, &first),
                    _ => q.unit(doc),
                };
                plots.push(Plot {
                    title: q.name(doc),
                    unit,
                    note: q.note(doc),
                    quantity: Some(q),
                    mark: if matches!(q, Quantity::Status | Quantity::Setting) { super::data::Mark::Steps } else { Default::default() },
                    limits: if one_kind { limits(doc, q, first.kind) } else { Vec::new() },
                    lines,
                });
            }
        }
        plots
    }

    // --- Controls ------------------------------------------------------------------------

    fn toolbar(&mut self, ui: &mut Ui, s: &mut State) {
        let elements = self.view == View::Elements && !self.figure.plots.is_empty();
        ui.horizontal(|ui| {
            // What does not fit moves into a menu.
            let narrow = ui.available_width() < 620.0;
            choose_view(ui, &mut self.view, &s.doc);
            if elements {
                self.quantity_menu(ui, &s.doc);
            }
            if !narrow {
                segmented(ui, &mut self.elapsed, &[(false, "Clock"), (true, "Elapsed")]);
                if elements {
                    let r = ui.add(Button::flat("Measured data").trailing(Icon::CHEVRON_DOWN));
                    let r = r.on_hover_text("Compare with measured values from a CSV file");
                    Popup::menu(&r).show(|ui| self.measured_menu(ui, s));
                }
            }
            let whole = Button::icon_only(Icon::SCREEN_FIT, "Show the whole run (double-click)");
            if self.zoom.is_some() && ui.add(whole).clicked() {
                self.zoom = None;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if narrow {
                    let r = ui.add(Button::icon_only(Icon::MORE, "More"));
                    Popup::menu(&r).show(|ui| {
                        for (elapsed, name) in [(false, "Clock time"), (true, "Elapsed time")] {
                            ui.radio_value(&mut self.elapsed, elapsed, name);
                        }
                        if elements {
                            ui.separator();
                            self.measured_menu(ui, s);
                        }
                    });
                }
                if let Some(what) = export_menu(ui, !self.figure.plots.is_empty(), true) {
                    let titles: Vec<&str> = self.figure.plots.iter().map(|p| p.title.as_str()).collect();
                    let title = format!("{}: {}", s.doc.file_stem(), titles.join(", "));
                    let figure = &self.figure;
                    export(s, what, "Chart", || figure.picture(&title, self.zoom, &self.measured), || figure.rows());
                }
            });
        });
    }

    fn quantity_menu(&mut self, ui: &mut Ui, doc: &Document) {
        let elements: Vec<Element> = self.key.as_ref().map(|k| k.elements.clone()).unwrap_or_default();
        let names: Vec<&str> = self.figure.plots.iter().map(|p| p.title.as_str()).collect();
        let most = if ui.available_width() < 330.0 { 1 } else { 2 };
        let label = if names.len() > most { format!("{} quantities", names.len()) } else { names.join(", ") };
        let r = ui.add(Button::new(label).trailing(Icon::CHEVRON_DOWN)).on_hover_text("Quantities to show");
        Popup::menu(&r).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            for (group, title) in ["Nodes", "Links", "Subcatchments"].into_iter().enumerate() {
                let options = Self::options(doc, &elements, group);
                if options.is_empty() {
                    continue;
                }
                ui.label(semibold(title));
                let shown = self.shown(doc, &elements, group);
                for q in options {
                    let mut on = shown.contains(&q);
                    if ui.checkbox(&mut on, q.name(doc)).changed() {
                        self.chosen[group] = shown.clone();
                        if on { self.chosen[group].push(q) } else { self.chosen[group].retain(|x| *x != q) }
                    }
                }
            }
        });
    }

    fn measured_menu(&mut self, ui: &mut Ui, s: &mut State) {
        ui.set_max_width(300.0);
        for (plot, line) in self.figure.plots.iter().flat_map(|p| p.lines.iter().map(move |l| (p, l))) {
            let (Some(q), Some(e)) = (plot.quantity.filter(|q| *q != Quantity::Status), &line.element) else { continue };
            let text = format!("Measured data for {}, {}…", line.name, plot.heading());
            if ui.button(text).on_hover_text(measured::FORMAT).clicked() {
                let (inbox, e) = (Rc::clone(&self.inbox), e.clone());
                s.ask_open("Open measured values", TABLES, move |_, path| {
                    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    *inbox.borrow_mut() = Some((e, q, name, read_text_file(&path).map_err(|e| e.to_string())));
                });
            }
        }
        let mut remove = None;
        for (i, m) in self.measured.iter().enumerate() {
            if i == 0 {
                ui.separator();
            }
            if ui.button(format!("Remove {} ({})", m.name, m.element.id)).clicked() {
                remove = Some(i);
            }
        }
        if let Some(i) = remove {
            self.measured.remove(i);
        }
    }

    /// Takes over a file of measured values once it is chosen.
    fn receive(&mut self, s: &mut State) {
        let Some((element, quantity, name, text)) = self.inbox.borrow_mut().take() else { return };
        let clock = Clock::of(s.doc.simulated().unwrap_or(s.doc.model()), false);
        match text.and_then(|t| measured::parse(&t, &clock)) {
            Ok((points, skipped)) => {
                let end = self.figure.times.last().copied().unwrap_or(0.0);
                let inside = points.iter().filter(|(t, _)| (0.0..=end).contains(t)).count();
                let note = if skipped > 0 { format!(" {skipped} lines were not usable.") } else { String::new() };
                if inside == 0 {
                    let count = points.len();
                    let text = format!("{name}: none of the {count} values lies within the simulated time.{note}");
                    s.toast(Severity::Warning, text);
                } else {
                    let severity = if skipped > 0 { Severity::Caution } else { Severity::Ok };
                    s.toast(severity, format!("{name}: {inside} values within the simulated time.{note}"));
                }
                self.measured.retain(|m| (&m.element, m.quantity) != (&element, quantity));
                self.measured.push(Measured { element, quantity, name, points });
            }
            Err(e) => s.toast(Severity::Alarm, format!("{name}: {e}")),
        }
    }

    // --- Drawing -------------------------------------------------------------------------

    fn plots(&mut self, ui: &mut Ui, s: &mut State) {
        let least = LEAST_HEIGHT * self.figure.plots.len() as f32;
        ScrollArea::vertical().id_salt("chart").auto_shrink([false, false]).show(ui, |ui| {
            let size = vec2(ui.available_width(), ui.available_height().max(least));
            let (rect, r) = ui.allocate_exact_size(size, Sense::click_and_drag());
            let summary = || format!("Chart of {}", self.figure.plots.iter().map(Plot::heading).collect::<Vec<_>>().join(", "));
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, summary()));
            let pen = Pen::new(ui, palette(ui.ctx()).container_background);
            let frames = self.figure.layout(&pen, rect, self.zoom, &self.measured);
            let pointer = r.hover_pos().filter(|p| (frames.x.px[0] - 8.0..=frames.x.px[1] + 8.0).contains(&p.x));
            let pointed = pointer.and_then(|p| self.figure.nearest(frames.x.value(p.x)));
            if let Some(p) = r.interact_pointer_pos().filter(|_| r.dragged() || r.clicked())
                && let Some(i) = self.figure.nearest(frames.x.value(p.x))
            {
                s.doc.period = i;
                s.playback.playing = false;
            }
            let look = Look { now: Some(s.doc.period), pointed, hot: self.hot, measured: &self.measured };
            self.figure.paint(&pen, &frames, look);
            for ((plot, (area, ..)), i) in self.figure.plots.iter().zip(&frames.plots).zip(0..) {
                if !plot.note.is_empty() {
                    note(ui, &pen, *area, plot, i);
                }
            }
            if let Some(p) = pointer {
                // Two report steps are the closest view that still shows a line.
                let least = self.figure.times.get(1).map_or(1.0, |t| t - self.figure.times[0]) * 2.0;
                self.zoom = zoom(ui, frames.x.value(p.x), self.figure.span(), self.zoom, least, rect.width());
                if let Some(i) = pointed {
                    self.tooltip(ui, &pen, i);
                }
            }
            if r.double_clicked() {
                self.zoom = None;
            }
        });
    }

    fn tooltip(&self, ui: &Ui, pen: &Pen, period: usize) {
        let Some(t) = self.figure.times.get(period) else { return };
        Tooltip::always_open(ui.ctx().clone(), ui.layer_id(), ui.scope_id().with("values"), egui::PopupAnchor::Pointer).gap(16.0).show(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 2.0);
            ui.spacing_mut().interact_size.y = 0.0;
            ui.label(semibold(self.figure.clock.label(*t as i64)));
            for (i, plot) in self.figure.plots.iter().enumerate() {
                let d = plot.decimals();
                ui.add_space(3.0);
                ui.label(egui::RichText::new(plot.heading()).small().color(pen.p.element_neutral));
                egui::Grid::new(i).num_columns(3).min_row_height(pen.row()).show(ui, |ui| {
                    for l in &plot.lines {
                        let (rect, _) = ui.allocate_exact_size(KEY, Sense::hover());
                        key(&Pen { painter: ui.painter().clone(), ..pen.clone() }, rect, l.slot, plot.mark);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(semibold(plot.text(l.values.get(period).copied().unwrap_or(f64::NAN), d)));
                        });
                        ui.label(&l.name);
                        ui.end_row();
                    }
                });
            }
        });
    }

    /// Lines with their values: legend and statistics in one.
    fn list(&mut self, ui: &mut Ui, s: &mut State) {
        let (p, row) = (palette(ui.ctx()), metrics_of(ui.ctx()).row);
        let pen = Pen::new(ui, p.container_background);
        let now = s.doc.period;
        let time = self.figure.times.get(now).map(|t| self.figure.clock.short(*t as i64)).unwrap_or_default();
        let heads = [time.as_str(), "Min", "Max", "Mean"];
        let cells = |plot: &Plot, l: &Line| {
            let d = plot.decimals();
            let v = |f: fn(&super::data::Stats) -> f64| l.stats.as_ref().map_or(f64::NAN, f);
            let mean = if plot.quantity == Some(Quantity::Status) { "–".into() } else { plot.text(v(|s| s.mean), d) };
            let current = plot.text(l.values.get(now).copied().unwrap_or(f64::NAN), d);
            [current, plot.text(v(|s| s.min), d), plot.text(v(|s| s.max), d), mean]
        };
        let plots = self.figure.plots.iter();
        let table: Vec<Vec<[String; 4]>> = plots.map(|p| p.lines.iter().map(|l| cells(p, l)).collect()).collect();
        let mut widths = heads.map(|h| pen.width(h));
        for (w, text) in table.iter().flatten().flat_map(|c| (0..4).map(move |i| (i, &c[i]))) {
            widths[w] = widths[w].max(pen.width(text));
        }
        // Columns that do not fit are left out from the right.
        let mut columns = 4;
        let left = KEY.x + 34.0;
        let needed = |n: usize| left + 72.0 + widths[..n].iter().map(|w| w + 12.0).sum::<f32>();
        while columns > 1 && needed(columns) > ui.available_width() {
            columns -= 1;
        }
        let (mut hot, mut pin, mut find) = (None, None, None);
        ScrollArea::vertical().id_salt("values").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let width = ui.available_width() - 6.0;
            let right = |rect: Rect, i: usize| rect.right() - widths[i + 1..columns].iter().map(|w| w + 12.0).sum::<f32>();
            let numbers = widths[..columns].iter().map(|w| w + 12.0).sum::<f32>();
            for (i, plot) in self.figure.plots.iter().enumerate() {
                let (rect, _) = ui.allocate_exact_size(vec2(width, row), Sense::hover());
                let y = rect.center().y;
                let galley = pen.painter.layout_no_wrap(plot.heading(), pen.bold.clone(), p.element_active);
                let fits = galley.size().x < width - numbers;
                let clip = Rect::from_min_max(rect.min, pos2(rect.right() - if fits { numbers } else { 0.0 }, rect.bottom()));
                pen.clipped(clip).painter.galley(pos2(rect.left(), y - galley.size().y / 2.0), galley, p.element_active);
                let head_row = if fits { rect } else { ui.allocate_exact_size(vec2(width, pen.row()), Sense::hover()).0 };
                for (k, h) in heads.iter().take(columns).enumerate() {
                    pen.text(pos2(right(head_row, k), head_row.center().y), Align2::RIGHT_CENTER, *h, p.element_neutral);
                }
                ui.painter().hline(rect.x_range(), head_row.bottom() - 0.5, egui::Stroke::new(1.0, p.border_divider));
                for (k, l) in plot.lines.iter().enumerate() {
                    let (rect, r) = ui.allocate_exact_size(vec2(width, row), Sense::click());
                    let y = rect.center().y;
                    if r.hovered() {
                        hot = Some((i, k));
                        ui.painter().rect_filled(rect, 3.0, p.flat.background.0[1]);
                    }
                    let mut x = rect.left() + 2.0;
                    if let Some(e) = &l.element {
                        let on = self.pinned.contains(e);
                        let at = Rect::from_center_size(pos2(x + 9.0, y), vec2(20.0, 20.0));
                        let name = if on { format!("Release {}", e.id) } else { format!("Keep {} in the chart", e.id) };
                        if toggle(ui, at, Icon::PIN, &name, on, ui.scope_id().with((i, k, "pin"))) {
                            pin = Some(e.clone());
                        }
                        x += 24.0;
                    }
                    key(&pen, Rect::from_min_size(pos2(x, y - KEY.y / 2.0), KEY), l.slot, plot.mark);
                    x += KEY.x + 6.0;
                    pen.text_within(pos2(x, y), Align2::LEFT_CENTER, &l.name, p.element_active, rect.right() - numbers - x);
                    for (c, text) in table[i][k].iter().take(columns).enumerate() {
                        pen.text(pos2(right(rect, c), y), Align2::RIGHT_CENTER, text.as_str(), p.element_active);
                    }
                    if let Some(e) = &l.element {
                        let name = format!("Show {} on the map", l.name);
                        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
                        if r.clicked() {
                            find = Some(e.clone());
                        }
                    }
                    let f = &self.figure;
                    let when = |i: usize| f.times.get(i).map(|t| f.clock.label(*t as i64)).unwrap_or_default();
                    if let Some(st) = l.stats {
                        r.on_hover_ui(|ui| {
                            ui.label(semibold(&l.name));
                            ui.label(format!("Lowest {} at {}", table[i][k][1], when(st.at_min)));
                            ui.label(format!("Highest {} at {}", table[i][k][2], when(st.at_max)));
                            ui.small("Mean of the values at the report times");
                        });
                    }
                    for m in self.measured.iter().filter(|m| plot.shows(m) && Some(&m.element) == l.element.as_ref()) {
                        agreement(ui, &pen, m, fit(&self.figure.times, &l.values, &m.points), l, width);
                    }
                }
                ui.add_space(6.0);
            }
            if self.left_out > 0 {
                let total = self.left_out + self.key.as_ref().map_or(0, |k| k.elements.len());
                ui.label(egui::RichText::new(format!("{MAX_LINES} of {total} elements shown")).small().color(p.element_neutral));
            }
        });
        self.hot = hot;
        if let Some(e) = pin {
            match self.pinned.iter().position(|x| *x == e) {
                Some(i) => _ = self.pinned.remove(i),
                None => self.pinned.push(e),
            }
        }
        if let Some(e) = find {
            s.zoom_to(&e);
        }
    }
}

/// Measured values below their line: how many, and how far off the computed ones are.
fn agreement(ui: &mut Ui, pen: &Pen, m: &Measured, f: Option<measured::Fit>, line: &Line, width: f32) {
    let p = pen.p;
    let text = match f {
        Some(f) => {
            let nse = f.nse.map_or("–".into(), |v| fixed(v, 2));
            format!("{}: {} values, bias {}, RMSE {}, NSE {nse}", m.name, f.count, short(f.bias), short(f.rmse))
        }
        None => format!("{}: no values within the simulated time", m.name),
    };
    let left = KEY.x + 32.0;
    let galley = pen.painter.layout(text, pen.small.clone(), p.element_neutral, width - left);
    let (rect, r) = ui.allocate_exact_size(vec2(width, galley.size().y + 4.0), Sense::hover());
    let color = super::plot::series_style(p, line.slot).0;
    let at = pos2(rect.left() + 26.0 + KEY.x / 2.0, rect.top() + pen.row() / 2.0);
    ui.painter().circle(at, 3.5, pen.surface, egui::Stroke::new(1.5, color));
    ui.painter().galley(pos2(rect.left() + left, rect.top()), galley, p.element_neutral);
    if let Some(f) = f {
        r.on_hover_ui(|ui| {
            egui::Grid::new("fit").show(ui, |ui| {
                for (name, v) in [
                    ("Values within the simulated time", f.count.to_string()),
                    ("Bias (mean of computed − measured)", short(f.bias)),
                    ("Mean absolute error", short(f.mean_abs)),
                    ("Root mean square error (RMSE)", short(f.rmse)),
                    ("Nash–Sutcliffe efficiency (NSE)", f.nse.map_or("–".into(), |v| fixed(v, 3))),
                ] {
                    ui.label(name);
                    ui.label(semibold(v));
                    ui.end_row();
                }
            });
            ui.small("NSE 1: perfect, 0: no better than the mean of the measurements.");
        });
    }
}

/// Information mark behind the heading of a plot.
fn note(ui: &Ui, pen: &Pen, area: Rect, plot: &Plot, i: usize) {
    let width = pen.painter.layout_no_wrap(plot.heading(), pen.bold.clone(), pen.p.element_active).size().x;
    let at = Rect::from_center_size(pos2(area.left() + width + 13.0, area.top() - 4.0 - pen.row() / 2.0), vec2(15.0, 15.0));
    Icon::INFO.paint(ui, at, pen.p.element_inactive);
    ui.interact(at.expand(3.0), ui.scope_id().with((i, "note")), Sense::hover()).on_hover_text(plot.note);
}

/// Small icon that is on or off, for rows too low for a button.
fn toggle(ui: &Ui, rect: Rect, icon: Icon, name: &str, on: bool, id: egui::Id) -> bool {
    let p = palette(ui.ctx());
    let r = ui.interact(rect, id, Sense::click());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, name));
    let style = if on { &p.selected } else { &p.flat };
    let (bg, _, fg) = style.at(true, r.hovered(), r.is_pointer_button_down_on());
    ui.painter().rect_filled(rect, 3.0, bg);
    if r.has_focus() {
        ui.painter().rect_stroke(rect, 3.0, egui::Stroke::new(2.0, p.border_focus), egui::StrokeKind::Outside);
    }
    icon.paint(ui, rect.shrink(3.0), if on { fg } else { p.element_inactive });
    let clicked = r.clicked();
    r.on_hover_text(name);
    clicked
}

#[cfg(test)]
mod tests {
    use uyuflow_core::epanet::results::{LinkParameter, NodeParameter};

    use super::*;
    use crate::canvas::symbology::Field;
    use crate::results::view_tests::{save_picture, simulated};

    fn select(doc: &mut Document, ids: &[(Kind, &str)]) {
        doc.selection = ids.iter().map(|(k, id)| Element::new(*k, *id)).collect();
    }

    #[test]
    fn lines_show_engine_values_in_separate_plots_per_quantity() {
        let mut doc = simulated("EPANET showcase");
        select(&mut doc, &[(Kind::Junction, "J3"), (Kind::Tank, "T_HIGH"), (Kind::Pipe, "P2")]);
        let mut v = ChartView::default();
        v.update(&doc);
        let titles: Vec<String> = v.figure.plots.iter().map(Plot::heading).collect();
        assert_eq!(titles, ["Pressure (m)", "Water level (m)", "Flow (L/s)"]);
        let r = doc.epanet_results().unwrap();
        let (tank, elevation) = (r.node_idx("T_HIGH").unwrap(), doc.epanet().unwrap().tank("T_HIGH").unwrap().elevation);
        for p in 0..r.periods() {
            let level = v.figure.plots[1].lines[0].values[p];
            assert!((level - (r.head.get(p, tank).unwrap() - elevation)).abs() < 1e-9);
            // Water level and pressure of a tank are the same in metres.
            assert!((level - r.pressure.get(p, tank).unwrap()).abs() < 2e-3, "{level}");
            assert_eq!(Some(v.figure.plots[2].lines[0].values[p]), r.link_value("P2", LinkParameter::Flow, p));
        }
        save_picture("chart-export", &v.figure.picture("EPANET showcase: Pressure", None, &[]));
        // The exported table holds the same numbers.
        let rows = v.figure.rows();
        let lines = ["J3 pressure (m)", "T_HIGH pressure (m)", "T_HIGH water level (m)", "P2 flow (L/s)"];
        assert_eq!(rows[0], [&["Time", "Elapsed (h)"][..], &lines].concat());
        assert_eq!(rows.len(), r.periods() + 1);
        assert_eq!((rows[2][0].as_str(), rows[2][1].as_str()), ("01:00", "1"));
        let j3 = r.node_value("J3", NodeParameter::Pressure, 1).unwrap();
        assert!((rows[2][2].parse::<f64>().unwrap() - j3).abs() < 1e-4);
    }

    #[test]
    fn colours_stay_with_their_elements() {
        let mut doc = simulated("Net3");
        let slot = |v: &ChartView, id: &str| v.slots.iter().find(|(e, _)| e.id == id).map(|s| s.1);
        let mut v = ChartView::default();
        select(&mut doc, &[(Kind::Junction, "10"), (Kind::Junction, "15"), (Kind::Junction, "20")]);
        v.update(&doc);
        let before = slot(&v, "20");
        v.pinned.push(Element::new(Kind::Junction, "20"));
        select(&mut doc, &[(Kind::Junction, "35")]);
        v.update(&doc);
        assert_eq!(slot(&v, "20"), before);
        assert_eq!((slot(&v, "35"), slot(&v, "10")), (Some(0), None));
        assert_eq!(v.figure.plots[0].lines.len(), 2);
        // Too many elements: the first ones are shown, the rest is counted.
        doc.selection = doc.epanet().unwrap().junctions.iter().map(|j| Element::new(Kind::Junction, j.id.clone())).collect();
        let all = doc.selection.len();
        v.update(&doc);
        assert_eq!((v.figure.plots[0].lines.len(), v.left_out), (MAX_LINES, all - MAX_LINES));
        // Another project: what was pinned is gone.
        v.update(&simulated("SWMM showcase"));
        assert!(v.pinned.is_empty() && v.figure.plots.is_empty());
    }

    #[test]
    fn water_that_enters_leaves_or_stays() {
        for name in ["EPANET showcase", "Net1", "Net2", "Net3"] {
            let doc = simulated(name);
            let plots = system(&doc);
            let line = |n: &str| &plots[0].lines.iter().find(|l| l.name == n).unwrap().values;
            let (supply, used, tanks) = (line("Supply"), line("Consumption"), line("Into tanks"));
            let largest = used.iter().copied().fold(0.0, f64::max);
            for p in 0..supply.len() {
                let error = supply[p] - used[p] - tanks[p];
                assert!(error.abs() < largest * 2e-3 + 1e-3, "{name} period {p}: {} = {} + {}", supply[p], used[p], tanks[p]);
            }
        }
    }

    #[test]
    fn stored_volume_changes_by_what_flows_in() {
        // Net1 has one cylindrical tank and flows in gallons per minute.
        let doc = simulated("Net1");
        let plots = system(&doc);
        let flow = &plots[0].lines.iter().find(|l| l.name == "Into tanks").unwrap().values;
        let volume = &plots[1].lines[0].values;
        assert_eq!((plots[0].unit.as_str(), plots[1].unit.as_str()), ("gpm", "ft³"));
        let per_hour = 0.133_680_56 * 60.0;
        let mut checked = 0;
        for p in 0..flow.len() - 1 {
            // The pump switches between two report times when the direction changes.
            if flow[p] * flow[p + 1] > 0.0 {
                let (change, expected) = (volume[p + 1] - volume[p], flow[p] * per_hour);
                assert!((change - expected).abs() < 0.06 * expected.abs(), "period {p}: {change} instead of {expected}");
                checked += 1;
            }
        }
        assert!(checked > 15, "{checked}");
    }

    #[test]
    fn drainage_flows_add_up() {
        let doc = simulated("SWMM showcase");
        let plots = system(&doc);
        assert_eq!(plots.iter().map(Plot::heading).collect::<Vec<_>>(), ["Rainfall (mm/h)", "Flows (L/s)", "Water in the network (m³)"]);
        let r = doc.swmm_results().unwrap();
        // Total inflow is the sum of the lateral inflows of all nodes.
        let inflow = &plots[1].lines.iter().find(|l| l.name == "Total inflow").unwrap().values;
        for p in 0..r.periods() {
            let sum: f64 = r.node_vars[uyuflow_core::swmm::results::SwmmNodeParameter::LateralInflow as usize].row(p).iter().sum();
            assert!((inflow[p] - sum).abs() < 0.02 * sum + 0.5, "period {p}: {} {sum}", inflow[p]);
        }
        // The axis starts with the simulation although the first report comes one step later.
        let v = Figure::new(&r.times, Clock::default(), plots);
        assert_eq!((v.span().0, v.times[0]), (0.0, 900.0));
    }

    #[test]
    fn quantities_on_offer_exist_in_the_results() {
        for name in ["EPANET showcase", "SWMM showcase", "Net1"] {
            let doc = simulated(name);
            for kind in if doc.is_epanet() { Kind::EPANET } else { Kind::SWMM } {
                let first = crate::panels::browser::ids(&doc, *kind).into_iter().next();
                let Some(e) = first.map(|(id, _)| Element::new(*kind, id)) else { continue };
                for q in Quantity::computed(&doc, *kind) {
                    let source = q.source(&doc, &e).unwrap_or_else(|| panic!("{name}: {} of {}", q.name(&doc), e.id));
                    assert_eq!(source.values().count(), doc.results().unwrap().periods());
                }
            }
        }
        let doc = simulated("Net1");
        let quality = Quantity::Map(Field::Node(NodeParameter::Quality));
        assert!(Quantity::computed(&doc, Kind::Junction).contains(&quality), "Net1 computes chlorine");
        assert!(!Quantity::computed(&doc, Kind::Junction).contains(&Quantity::Level));
    }
}
