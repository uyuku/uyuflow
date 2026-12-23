//! Sortable tables of input data and results, for one period or over the whole run.

use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap, HashSet};

use egui::{Align, Color32, Layout, Popup, PopupCloseBehavior, RichText, ScrollArea, Sense, Ui, pos2, vec2};
use egui_extras::{Column, TableBuilder};
use openbridge_egui::{Button, Icon, Severity, choice, metrics_of, palette, search_field, semibold, tag};
use uyuflow_core::swmm::model::{Conduit, XsectShape};

use super::balance::{Balance, from_report, verdict};
use super::data::{Clock, Limit, Quantity, Source, Stats, is_force_main, limits, setting_unit};
use super::plot::decimals;
use super::section::shape_name;
use super::{Rows, exact, export, export_menu, hint, needs_results};
use crate::canvas::symbology::Field;
use crate::document::{Document, Model};
use crate::element::{Element, Kind};
use crate::panels::browser::ids;
use crate::state::State;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Mode {
    /// Elements at the period on the map.
    #[default]
    Now,
    /// Extremes and means of the run.
    Statistics,
    /// One element at all periods.
    Time,
    Balance,
}

const MODES: [(Mode, &str); 4] =
    [(Mode::Now, "At this time"), (Mode::Statistics, "Over the run"), (Mode::Time, "One element"), (Mode::Balance, "Balance")];

enum Cells {
    Numbers(Vec<f64>),
    Words(Vec<String>),
    /// Periods.
    Times(Vec<Option<usize>>),
}

struct Col {
    title: String,
    /// Added to the title in one column of the statistics.
    part: &'static str,
    unit: String,
    note: String,
    quantity: Option<Quantity>,
    cells: Cells,
    decimals: usize,
    limits: Vec<Limit>,
}

impl Col {
    fn words(title: &str, words: Vec<String>) -> Self {
        Self::new(title, "", Cells::Words(words))
    }

    fn new(title: &str, part: &'static str, cells: Cells) -> Self {
        let largest = |v: &Vec<f64>| v.iter().filter(|v| v.is_finite()).fold(0.0, |m: f64, v| m.max(v.abs()));
        let decimals = if let Cells::Numbers(v) = &cells { decimals(largest(v)) } else { 0 };
        Self {
            title: title.into(), part, unit: String::new(), note: String::new(), quantity: None, cells, decimals, limits: Vec::new(),
        }
    }

    fn heading(&self) -> String {
        let title = if self.part.is_empty() { self.title.clone() } else { format!("{} {}", self.title, self.part) };
        if self.unit.is_empty() { title } else { format!("{title} ({})", self.unit) }
    }

    fn number(&self, row: usize) -> f64 {
        if let Cells::Numbers(v) = &self.cells { v.get(row).copied().unwrap_or(f64::NAN) } else { f64::NAN }
    }

    fn text(&self, row: usize, clock: &Clock, times: &[i64]) -> String {
        match &self.cells {
            Cells::Numbers(_) => {
                let v = self.number(row);
                self.quantity.map_or_else(|| super::plot::fixed(v, self.decimals), |q| q.text(v, self.decimals))
            }
            Cells::Words(w) => w.get(row).cloned().unwrap_or_default(),
            Cells::Times(t) => t.get(row).copied().flatten().and_then(|p| times.get(p)).map_or("–".into(), |t| clock.label(*t)),
        }
    }

    fn file_text(&self, row: usize, clock: &Clock, times: &[i64]) -> String {
        match (&self.cells, self.quantity) {
            (Cells::Numbers(_), q) if q != Some(Quantity::Status) => exact(self.number(row)),
            _ => self.text(row, clock, times).replace('–', ""),
        }
    }

    fn compare(&self, a: usize, b: usize) -> Ordering {
        match &self.cells {
            Cells::Numbers(v) => v[a].total_cmp(&v[b]),
            Cells::Words(w) => natural(&w[a], &w[b]),
            Cells::Times(t) => t[a].cmp(&t[b]),
        }
    }

    fn missing(&self, row: usize) -> bool {
        match &self.cells {
            Cells::Numbers(v) => !v[row].is_finite(),
            Cells::Words(w) => w[row].is_empty(),
            Cells::Times(t) => t[row].is_none(),
        }
    }
}

/// Order in which people count: P2 before P10.
fn natural(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (Some(p), Some(q)) if p.is_ascii_digit() && q.is_ascii_digit() => {
                let run = |it: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut s = String::new();
                    while let Some(c) = it.next_if(char::is_ascii_digit) {
                        s.push(c);
                    }
                    s
                };
                let (m, n) = (run(&mut x), run(&mut y));
                let (m, n) = (m.trim_start_matches('0'), n.trim_start_matches('0'));
                let order = m.len().cmp(&n.len()).then_with(|| m.cmp(n));
                if order != Ordering::Equal {
                    return order;
                }
            }
            (Some(p), Some(q)) => {
                let order = p.to_lowercase().cmp(q.to_lowercase());
                if order != Ordering::Equal {
                    return order;
                }
                x.next();
                y.next();
            }
            (p, q) => return p.is_some().cmp(&q.is_some()).then_with(|| a.cmp(b)),
        }
    }
}

/// What the search field asks for.
#[derive(Debug, PartialEq)]
enum Filter {
    All,
    /// Part of an ID or word.
    Text(String),
    /// Column, whether smaller values are wanted, and the bound.
    Bound(String, bool, f64),
}

fn parse_filter(s: &str) -> Filter {
    let s = s.trim().to_lowercase();
    if let Some(i) = s.find(['<', '>'])
        && let Some(v) = crate::fields::parse_typed(s[i + 1..].trim_start_matches('='))
        && !s[..i].trim().is_empty()
    {
        return Filter::Bound(s[..i].trim().into(), s.as_bytes()[i] == b'<', v);
    }
    if s.is_empty() { Filter::All } else { Filter::Text(s) }
}

#[derive(PartialEq, Clone)]
struct Key {
    serial: u64,
    revision: u64,
    mode: Mode,
    kind: Kind,
    /// Only for tables that depend on them.
    period: usize,
    element: Option<Element>,
}

#[derive(Default)]
pub struct TableView {
    mode: Mode,
    kind: Option<Kind>,
    search: String,
    only_selected: bool,
    only_outside: bool,
    /// Columns switched on or off by the user, by table and name.
    choices: HashMap<(bool, Kind, String), bool>,
    /// Column by its heading, and whether large values come first.
    sort: Option<(String, bool)>,
    names: Vec<String>,
    elements: Vec<Element>,
    cols: Vec<Col>,
    /// Quantities the column menu offers.
    offered: Vec<String>,
    /// Leading columns that do not depend on the period.
    fixed: usize,
    clock: Clock,
    times: Vec<i64>,
    key: Option<Key>,
    /// Rows on display, as indices of `names`.
    order: Vec<usize>,
    order_stale: bool,
    selection: BTreeSet<Element>,
    /// Last row clicked, where a range starts.
    anchor: Option<usize>,
    /// The selection changed on the map: bring it into view.
    scroll: bool,
    /// Period the table of one element last scrolled to.
    shown_period: Option<usize>,
    /// Units of the settings of valves, which depend on the valve.
    units: Vec<String>,
    /// Rows that the design limits do not apply to.
    exempt: HashSet<usize>,
    balances: Vec<Balance>,
}

impl TableView {
    pub fn show(&mut self, ui: &mut Ui, s: &mut State) {
        ui.set_min_size(ui.available_size());
        if self.mode != Mode::Now && needs_results(ui, s) {
            // Input data can be listed before the first run.
            ui.vertical_centered(|ui| {
                if ui.add(Button::flat("Show input data")).clicked() {
                    self.mode = Mode::Now;
                }
            });
            return;
        }
        if s.doc.model().is_empty() {
            hint(ui, "Draw or open a network first.");
            return;
        }
        self.follow(&s.doc);
        self.update(&s.doc);
        self.toolbar(ui, s);
        self.update(&s.doc);
        ui.add_space(2.0);
        match self.mode {
            Mode::Balance => self.balance(ui),
            Mode::Time if self.names.is_empty() => hint(ui, "Select an element on the map to see its values at all times."),
            _ if self.names.is_empty() => {
                let kinds = self.kind.map_or(String::new(), |k| k.plural().to_lowercase());
                hint(ui, &format!("The network has no {kinds}."));
            }
            _ if self.order.is_empty() => hint(ui, "No row matches the search and filters."),
            _ => self.grid(ui, s),
        }
    }

    /// Shows the kind of element that was picked on the map.
    fn follow(&mut self, doc: &Document) {
        let kinds = doc.model().kinds();
        if self.selection != doc.selection {
            let newly = doc.selection.iter().find(|e| !self.selection.contains(e));
            if let Some(e) = newly.or(doc.selection.first()).filter(|e| usable(e.kind)) {
                if !doc.selection.iter().any(|e| Some(e.kind) == self.kind) {
                    self.kind = Some(e.kind);
                }
                self.scroll = true;
            }
            self.selection.clone_from(&doc.selection);
            self.order_stale |= self.only_selected;
        }
        if self.kind.is_none_or(|k| !kinds.contains(&k)) {
            self.kind = kinds.iter().copied().find(|k| usable(*k));
        }
    }

    // --- Data ----------------------------------------------------------------------------

    fn visible(&self, statistics: bool, kind: Kind, doc: &Document, q: Quantity, position: usize) -> bool {
        self.choices.get(&(statistics, kind, q.name(doc))).copied().unwrap_or_else(|| usual(statistics, q, position))
    }

    fn update(&mut self, doc: &Document) {
        let Some(kind) = self.kind else { return };
        let element = doc.selection.iter().find(|e| usable(e.kind)).filter(|_| self.mode == Mode::Time);
        let key = Key {
            serial: doc.results_serial,
            revision: doc.revision(),
            mode: self.mode,
            kind,
            period: if self.mode == Mode::Now { doc.period } else { 0 },
            element: element.cloned(),
        };
        if self.key.as_ref() == Some(&key) {
            self.sort_rows(doc);
            return;
        }
        let same_rows = self.key.as_ref().is_some_and(|k| Key { period: key.period, ..k.clone() } == key);
        self.clock = Clock::of(doc.simulated().unwrap_or(doc.model()), false);
        self.times = doc.results().map(|r| r.times().to_vec()).unwrap_or_default();
        match self.mode {
            Mode::Time => self.build_times(doc, element),
            Mode::Balance => self.balances = doc.results().map(|r| from_report(r.report())).unwrap_or_default(),
            _ if same_rows => {
                // Playback only changes the computed columns.
                self.cols.truncate(self.fixed);
                self.build_computed(doc, kind);
            }
            _ => {
                self.elements = ids(doc, kind).into_iter().map(|(id, _)| Element::new(kind, id)).collect();
                self.names = self.elements.iter().map(|e| e.id.clone()).collect();
                self.offered.clear();
                self.units = match (doc.epanet(), kind) {
                    (Some(m), Kind::Valve) => self.elements.iter().map(|e| setting_unit(m, e)).collect(),
                    _ => Vec::new(),
                };
                self.exempt.clear();
                if let (Some(m), Kind::Conduit) = (doc.swmm(), kind) {
                    // Limits for gravity sewers do not hold for pipes that a pump keeps full.
                    let main = |(i, c): (usize, &Conduit)| (c.section.shape == XsectShape::ForceMain).then_some(i);
                    self.exempt = m.conduits.iter().enumerate().filter_map(main).collect();
                }
                self.cols = self.build_fixed(doc, kind);
                self.fixed = self.cols.len();
                self.build_computed(doc, kind);
            }
        }
        self.order_stale = true;
        if !same_rows {
            self.anchor = None;
        }
        self.key = Some(key);
        self.sort_rows(doc);
    }

    /// Input data: ends of links, types and dimensions.
    fn build_fixed(&mut self, doc: &Document, kind: Kind) -> Vec<Col> {
        let mut cols = Vec::new();
        if self.mode == Mode::Statistics {
            return cols;
        }
        let mut words = |title: &str, map: HashMap<&str, &str>| {
            cols.push(Col::words(title, self.names.iter().map(|n| map.get(n.as_str()).copied().unwrap_or_default().to_owned()).collect()));
        };
        if kind.is_link() {
            let ends: Vec<(&str, &str, &str)> = match doc.model() {
                Model::Epanet(m) => m.links().map(|l| (l.id, l.start, l.end)).collect(),
                Model::Swmm(m) => m.links().map(|l| (l.id, l.from, l.to)).collect(),
            };
            words("Start node", ends.iter().map(|e| (e.0, e.1)).collect());
            words("End node", ends.iter().map(|e| (e.0, e.2)).collect());
        }
        match (doc.model(), kind) {
            (Model::Epanet(m), Kind::Valve) => words("Type", m.valves.iter().map(|v| (v.id.as_str(), v.kind.as_str())).collect()),
            (Model::Swmm(m), Kind::Conduit) => {
                let shapes: Vec<_> = m.conduits.iter().map(|c| (c.id.as_str(), shape_name(c))).collect();
                words("Section", shapes.iter().map(|(id, name)| (*id, name.as_str())).collect());
            }
            (Model::Swmm(m), Kind::Subcatchment) => {
                words("Outlet", m.subcatchments.iter().map(|a| (a.id.as_str(), a.outlet.as_str())).collect());
            }
            _ => {}
        }
        for (i, q) in Quantity::inputs(doc, kind).into_iter().enumerate() {
            let name = q.name(doc);
            let shown = self.visible(false, kind, doc, q, i);
            self.offered.push(name.clone());
            if !shown {
                continue;
            }
            let Quantity::Map(field) = q else { continue };
            let inputs = field.inputs(doc);
            let values = self.names.iter().map(|n| inputs.get(n.as_str()).copied().unwrap_or(f64::NAN)).collect();
            cols.push(Col {
                unit: q.unit(doc),
                note: "Input data".into(),
                limits: limits(doc, q, kind),
                ..Col::new(&name, "", Cells::Numbers(values))
            });
        }
        cols
    }

    fn build_computed(&mut self, doc: &Document, kind: Kind) {
        let statistics = self.mode == Mode::Statistics;
        let periods = doc.results().map_or(0, crate::document::Results::periods);
        for (i, q) in Quantity::computed(doc, kind).into_iter().enumerate() {
            let name = q.name(doc);
            if statistics && q == Quantity::Status {
                continue;
            }
            if !self.offered.contains(&name) {
                self.offered.push(name.clone());
            }
            if !self.visible(statistics, kind, doc, q, i) {
                continue;
            }
            let sources: Vec<Option<Source>> = self.elements.iter().map(|e| q.source(doc, e)).collect();
            let col = |part: &'static str, cells: Cells, limits: Vec<Limit>| Col {
                unit: q.unit(doc), note: q.note(doc).into(), quantity: Some(q), limits, ..Col::new(&name, part, cells)
            };
            let bounds = limits(doc, q, kind);
            if !statistics {
                let values = sources.iter().map(|s| s.and_then(|s| s.at(doc.period)).unwrap_or(f64::NAN)).collect();
                self.cols.push(col("", Cells::Numbers(values), bounds));
                continue;
            }
            let stats = statistics_of(&sources, periods);
            let values = |f: fn(&Stats) -> f64| Cells::Numbers(stats.iter().map(|s| s.as_ref().map_or(f64::NAN, f)).collect());
            // Pressure must never fall below its limit; a cleaning velocity must be reached once.
            let low = bounds.iter().filter(|l| l.lower && !l.once).cloned().collect();
            let high = bounds.iter().filter(|l| !l.lower || l.once).cloned().collect();
            let same = self.cols.len();
            self.cols.push(col("min", values(|s| s.min), low));
            self.cols.push(col("max", values(|s| s.max), high));
            self.cols.push(col("mean", values(|s| s.mean), Vec::new()));
            // Columns of one quantity read best with the same decimals.
            let digits = self.cols[same..].iter().map(|c| c.decimals).min().unwrap_or(2);
            self.cols[same..].iter_mut().for_each(|c| c.decimals = digits);
            let mut when = col("max at", Cells::Times(stats.iter().map(|s| s.as_ref().map(|s| s.at_max)).collect()), Vec::new());
            when.unit.clear();
            when.note = "First report time with the largest value".into();
            self.cols.push(when);
        }
    }

    fn build_times(&mut self, doc: &Document, element: Option<&Element>) {
        self.cols.clear();
        self.offered.clear();
        self.names.clear();
        self.elements.clear();
        self.exempt.clear();
        self.fixed = 0;
        let Some(e) = element else { return };
        self.names = self.times.iter().map(|t| self.clock.label(*t)).collect();
        for q in Quantity::computed(doc, e.kind) {
            let Some(source) = q.source(doc, e) else { continue };
            let unit = match (q, doc.epanet()) {
                (Quantity::Setting, Some(m)) => setting_unit(m, e),
                _ => q.unit(doc),
            };
            self.cols.push(Col {
                unit,
                note: q.note(doc).into(),
                quantity: Some(q),
                limits: if doc.swmm().is_some_and(|m| is_force_main(m, &e.id)) { Vec::new() } else { limits(doc, q, e.kind) },
                ..Col::new(&q.name(doc), "", Cells::Numbers(source.values().collect()))
            });
        }
    }

    fn sort_rows(&mut self, doc: &Document) {
        if !std::mem::take(&mut self.order_stale) {
            return;
        }
        let filter = if self.mode == Mode::Time { Filter::All } else { parse_filter(&self.search) };
        let bound = if let Filter::Bound(name, ..) = &filter {
            self.cols.iter().find(|c| c.heading().to_lowercase().starts_with(name)).or_else(|| {
                self.cols.iter().find(|c| c.heading().to_lowercase().contains(name))
            })
        } else {
            None
        };
        let keep = |i: usize| {
            let found = match &filter {
                Filter::All => true,
                Filter::Text(t) => {
                    let word = |c: &Col| matches!(&c.cells, Cells::Words(w) if w[i].to_lowercase().contains(t));
                    self.names[i].to_lowercase().contains(t) || self.cols.iter().any(word)
                }
                Filter::Bound(_, below, v) => {
                    bound.is_some_and(|c| c.number(i).is_finite() && if *below { c.number(i) < *v } else { c.number(i) > *v })
                }
            };
            found
                && (!self.only_selected || self.mode == Mode::Time || doc.selection.contains(&self.elements[i]))
                && (!self.only_outside || self.cols.iter().any(|c| self.broken(c, i).is_some()))
        };
        let mut order: Vec<usize> = (0..self.names.len()).filter(|i| keep(*i)).collect();
        if let Some((name, down)) = &self.sort {
            if name.is_empty() {
                if self.mode != Mode::Time {
                    order.sort_by(|a, b| natural(&self.names[*a], &self.names[*b]));
                }
                if *down {
                    order.reverse();
                }
            } else if let Some(c) = self.cols.iter().find(|c| c.heading() == *name) {
                // Rows without a value stay at the end whichever way the column is sorted.
                order.sort_by(|a, b| {
                    let by_value = if *down { c.compare(*b, *a) } else { c.compare(*a, *b) };
                    c.missing(*a).cmp(&c.missing(*b)).then(by_value)
                });
            }
        }
        self.order = order;
    }

    /// Limit that a value breaks.
    fn broken<'a>(&self, c: &'a Col, row: usize) -> Option<&'a Limit> {
        let v = c.number(row);
        c.limits.iter().find(|l| v.is_finite() && !self.exempt.contains(&row) && l.broken_by(v))
    }

    fn name(&self) -> String {
        match (self.mode, self.kind, self.key.as_ref().and_then(|k| k.element.as_ref())) {
            (Mode::Balance, ..) => "balance".into(),
            (Mode::Time, _, Some(e)) => e.title(),
            (_, Some(k), _) => k.plural().to_lowercase(),
            _ => "table".into(),
        }
    }

    /// The table on display, as text for files.
    fn rows(&self) -> Rows {
        if self.mode == Mode::Balance {
            return self.balances.iter().flat_map(|b| {
                let head = std::iter::once(b.title.clone()).chain(b.heads.iter().cloned()).collect();
                let rows = b.rows.iter().map(|(n, v)| std::iter::once(n.clone()).chain(v.iter().cloned()).collect());
                std::iter::once(head).chain(rows)
            }).collect();
        }
        let first = if self.mode == Mode::Time { "Time" } else { "ID" };
        let mut out = vec![std::iter::once(first.to_owned()).chain(self.cols.iter().map(Col::heading)).collect::<Vec<_>>()];
        let row = |i: &usize| {
            let cells = self.cols.iter().map(|c| c.file_text(*i, &self.clock, &self.times));
            std::iter::once(self.names[*i].clone()).chain(cells).collect()
        };
        out.extend(self.order.iter().map(row));
        out
    }

    // --- Controls ------------------------------------------------------------------------

    fn toolbar(&mut self, ui: &mut Ui, s: &mut State) {
        let lists = matches!(self.mode, Mode::Now | Mode::Statistics);
        ui.horizontal(|ui| {
            let narrow = ui.available_width() < 640.0;
            ui.scope(|ui| {
                ui.set_max_width(140.0);
                let name = |m: &Mode| MODES.iter().find(|x| x.0 == *m).map_or("", |x| x.1).to_owned();
                choice(ui, "table mode", &mut self.mode, MODES.map(|m| m.0), name);
            });
            if lists && let Some(kind) = &mut self.kind {
                ui.scope(|ui| {
                    ui.set_max_width(135.0);
                    let kinds: Vec<Kind> = s.doc.model().kinds().iter().copied().filter(|k| usable(*k)).collect();
                    choice(ui, "table kind", kind, kinds, |k| k.plural().to_owned());
                });
                ui.scope(|ui| {
                    ui.set_max_width(if narrow { 90.0 } else { 210.0 });
                    let r = search_field(ui, &mut self.search, "Find, or pressure < 20");
                    self.order_stale |= r.changed();
                    r.on_hover_text("Part of an ID, or a column with < or > and a number");
                });
                self.column_menu(ui, narrow);
            }
            if self.mode == Mode::Time && let Some(e) = self.key.as_ref().and_then(|k| k.element.as_ref()) {
                ui.label(semibold(e.title()));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if let Some(what) = export_menu(ui, !self.rows_empty(), false) {
                    export(s, what, &self.name(), String::new, || self.rows());
                }
                if self.mode != Mode::Balance {
                    let shown = if self.order.len() == self.names.len() { self.names.len().to_string() } else {
                        format!("{} of {}", self.order.len(), self.names.len())
                    };
                    ui.label(RichText::new(format!("{shown} rows")).color(palette(ui.ctx()).element_neutral));
                }
            });
        });
    }

    fn rows_empty(&self) -> bool {
        if self.mode == Mode::Balance { self.balances.is_empty() } else { self.order.is_empty() }
    }

    fn column_menu(&mut self, ui: &mut Ui, narrow: bool) {
        let r = if narrow { ui.add(Button::icon_only(Icon::FUNNEL, "Rows and columns")) } else {
            ui.add(Button::flat("Rows and columns").trailing(Icon::CHEVRON_DOWN))
        };
        let statistics = self.mode == Mode::Statistics;
        let Some(kind) = self.kind else { return };
        Popup::menu(&r).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            ui.label(semibold("Rows"));
            self.order_stale |= ui.checkbox(&mut self.only_selected, "Only selected elements").changed();
            let limited = self.cols.iter().any(|c| !c.limits.is_empty());
            let r = ui.add_enabled(limited, egui::Checkbox::new(&mut self.only_outside, "Only outside design limits"));
            self.order_stale |= r.changed();
            r.on_disabled_hover_text("The design standards have no limit for these columns");
            ui.label(semibold("Columns"));
            for name in &self.offered {
                let mut on = self.cols.iter().any(|c| c.title == *name);
                if ui.checkbox(&mut on, name).changed() {
                    self.choices.insert((statistics, kind, name.clone()), on);
                    self.key = None;
                }
            }
        });
        if !self.cols.iter().any(|c| !c.limits.is_empty()) && std::mem::take(&mut self.only_outside) {
            self.order_stale = true;
        }
    }

    // --- Drawing -------------------------------------------------------------------------

    fn grid(&mut self, ui: &mut Ui, s: &mut State) {
        let (p, m) = (palette(ui.ctx()), metrics_of(ui.ctx()));
        let body = egui::TextStyle::Body.resolve(ui.style());
        let small = egui::TextStyle::Small.resolve(ui.style());
        let width = |ui: &Ui, text: &str, font: &egui::FontId| {
            ui.painter().layout_no_wrap(text.to_owned(), font.clone(), p.element_active).size().x
        };
        let scroll = self.scroll_target(s);
        // Wide enough for the heading and the longest text of a few rows.
        let sample: Vec<usize> = self.order.iter().copied().step_by((self.order.len() / 12).max(1)).collect();
        let fit = |ui: &Ui, c: &Col| {
            let title = if c.part.is_empty() { c.title.clone() } else { format!("{} {}", c.title, c.part) };
            let cells = sample.iter().map(|r| width(ui, &c.text(*r, &self.clock, &self.times), &body)).fold(0.0, f32::max);
            (width(ui, &title, &small) + 16.0).max(cells + 24.0).clamp(58.0, 220.0)
        };
        let widths: Vec<f32> = self.cols.iter().map(|c| fit(ui, c)).collect();
        let names = sample.iter().map(|r| width(ui, &self.names[*r], &body)).fold(60.0, f32::max) + 34.0;
        let (mut sort, mut clicked, mut opened) = (None, None, None);
        ScrollArea::horizontal().id_salt("table").auto_shrink([false, false]).show(ui, |ui| {
            let salt = (self.mode as u8, self.kind.map(Kind::name), self.cols.len());
            let mut t = TableBuilder::new(ui).id_salt(salt).striped(true).sense(Sense::click()).auto_shrink([false, false]);
            t = t.cell_layout(Layout::right_to_left(Align::Center)).column(Column::initial(names).at_least(60.0).clip(true).resizable(true));
            for w in &widths {
                t = t.column(Column::initial(*w).at_least(40.0).clip(true).resizable(true));
            }
            if let Some(row) = scroll {
                t = t.scroll_to_row(row, Some(Align::Center));
            }
            let sorted = |name: &str| self.sort.as_ref().filter(|(n, _)| n == name).map(|(_, down)| *down);
            t.header(small.size * 2.0 + 12.0, |mut h| {
                h.col(|ui| {
                    let first = if self.mode == Mode::Time { "Time" } else { "ID" };
                    if head(ui, first, "", true, sorted("")).clicked() {
                        sort = Some(String::new());
                    }
                });
                for c in &self.cols {
                    h.col(|ui| {
                        let title = if c.part.is_empty() { c.title.clone() } else { format!("{} {}", c.title, c.part) };
                        let r = head(ui, &title, &c.unit, matches!(c.cells, Cells::Words(_)), sorted(&c.heading()));
                        let r = r.on_hover_ui(|ui| {
                            ui.label(semibold(c.heading()));
                            if !c.note.is_empty() {
                                ui.label(&c.note);
                            }
                            for l in &c.limits {
                                ui.label(format!("{}: {} {}. {}", l.name, super::plot::short(l.value), c.unit, l.origin));
                            }
                        });
                        if r.clicked() {
                            sort = Some(c.heading());
                        }
                    });
                }
            }).body(|b| b.rows(m.row, self.order.len(), |mut row| {
                let (at, i) = (row.index(), self.order[row.index()]);
                let selected = match self.mode {
                    Mode::Time => i == s.doc.period,
                    _ => self.elements.get(i).is_some_and(|e| self.selection.contains(e)),
                };
                row.set_selected(selected);
                let color = if selected { p.amplified.on[0] } else { p.element_active };
                row.col(|ui| {
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add_space(4.0);
                        if let (Some(k), true) = (self.kind, self.mode != Mode::Time) {
                            let (rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                            crate::panels::browser::kind_icon(ui, k, rect, if selected { color } else { p.element_neutral });
                        }
                        ui.add(egui::Label::new(RichText::new(&self.names[i]).color(color)).truncate().selectable(false));
                    });
                });
                for c in &self.cols {
                    row.col(|ui| self.cell(ui, c, i, color, selected));
                }
                let r = row.response();
                if r.double_clicked() {
                    opened = Some(i);
                } else if r.clicked() {
                    clicked = Some((at, i));
                }
            }));
        });
        if let Some(name) = sort {
            // Large values first, then small ones, then the order of the project.
            self.sort = match self.sort.take() {
                Some((n, down)) if n == name => if down != name.is_empty() { Some((name, !down)) } else { None },
                _ => Some((name.clone(), !name.is_empty())),
            };
            self.order_stale = true;
        }
        if let Some((at, i)) = clicked {
            self.click(ui, s, at, i);
        }
        if let Some(e) = opened.and_then(|i| self.elements.get(i)) {
            s.zoom_to(e);
        }
    }

    fn cell(&self, ui: &mut Ui, c: &Col, row: usize, color: Color32, selected: bool) {
        let p = palette(ui.ctx());
        let mut text = c.text(row, &self.clock, &self.times);
        if c.quantity == Some(Quantity::Setting) && self.mode != Mode::Time
            && let Some(unit) = self.units.get(row).filter(|u| !u.is_empty())
        {
            text = format!("{text} {unit}");
        }
        let broken = self.broken(c, row);
        if broken.is_some() && !selected {
            ui.painter().rect_filled(ui.max_rect(), 0.0, Severity::Warning.color(p).gamma_multiply(0.16));
        }
        let label = egui::Label::new(RichText::new(text).color(color)).truncate().selectable(false);
        if matches!(c.cells, Cells::Words(_)) {
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add_space(4.0);
                ui.add(label);
            });
            return;
        }
        ui.add_space(6.0);
        ui.add(label);
        if let Some(l) = broken {
            // The arrow says on which side of the limit the value lies, without relying on colour.
            let at = pos2(ui.max_rect().left() + 9.0, ui.max_rect().center().y);
            arrow(ui, at, !l.lower, if selected { color } else { Severity::Warning.color(p) });
            let side = if l.lower { "Below" } else { "Above" };
            let text = format!("{side}: {} {} {}\n{}", l.name.to_lowercase(), super::plot::short(l.value), c.unit, l.origin);
            ui.interact(ui.max_rect(), ui.scope_id().with("limit"), Sense::hover()).on_hover_text(text);
        }
    }

    /// Row to bring into view after the selection or the period changed.
    fn scroll_target(&mut self, s: &State) -> Option<usize> {
        let position = |keep: &dyn Fn(usize) -> bool| self.order.iter().position(|i| keep(*i));
        if self.mode == Mode::Time {
            let changed = self.shown_period.replace(s.doc.period) != Some(s.doc.period);
            return position(&|i| i == s.doc.period).filter(|_| changed);
        }
        let first = s.doc.selection.iter().find(|e| Some(e.kind) == self.kind).filter(|_| std::mem::take(&mut self.scroll))?;
        position(&|i| self.elements[i] == *first)
    }

    fn click(&mut self, ui: &Ui, s: &mut State, at: usize, i: usize) {
        if self.mode == Mode::Time {
            s.doc.period = i;
            s.playback.playing = false;
            self.shown_period = Some(i);
            return;
        }
        let Some(e) = self.elements.get(i).cloned() else { return };
        let (toggle, range) = ui.input(|i| (i.modifiers.command, i.modifiers.shift));
        match self.anchor.filter(|_| range) {
            Some(from) => {
                let rows = &self.order[from.min(at)..=from.max(at).min(self.order.len() - 1)];
                s.doc.selection.extend(rows.iter().map(|i| self.elements[*i].clone()));
            }
            None => {
                self.anchor = Some(at);
                if !toggle {
                    s.reveal(e);
                } else if !s.doc.selection.remove(&e) {
                    s.doc.selection.insert(e);
                }
            }
        }
        // The row is in view already.
        self.selection.clone_from(&s.doc.selection);
        self.order_stale |= self.only_selected;
    }

    fn balance(&mut self, ui: &mut Ui) {
        let p = palette(ui.ctx());
        if self.balances.is_empty() {
            hint(ui, "The engine printed no balance for this run.");
            return;
        }
        ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 28.0;
                for (i, b) in self.balances.iter().enumerate() {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        ui.horizontal(|ui| {
                            ui.label(semibold(&b.title));
                            if let Some(e) = b.error {
                                let r = tag(ui, verdict(e), &format!("{} %", super::plot::fixed(e, 2)));
                                r.on_hover_text("Water or mass that is not accounted for. Up to 1 % is normal; above 10 % do not use the results.");
                            }
                        });
                        egui::Grid::new(("balance", i)).num_columns(b.heads.len() + 1).striped(true).show(ui, |ui| {
                            ui.label("");
                            let mut widths = Vec::with_capacity(b.heads.len());
                            for h in &b.heads {
                                let r = ui.label(RichText::new(h).small().color(p.element_neutral));
                                widths.push(r.rect.size());
                            }
                            ui.end_row();
                            for (name, values) in &b.rows {
                                ui.label(name);
                                for (v, w) in values.iter().zip(&widths) {
                                    ui.allocate_ui_with_layout(*w, Layout::right_to_left(Align::Center), |ui| ui.label(v));
                                }
                                ui.end_row();
                            }
                        });
                    });
                }
            });
        });
    }
}

/// Clickable heading with its unit below and an arrow when the column is sorted.
fn head(ui: &mut Ui, title: &str, unit: &str, left: bool, sorted: Option<bool>) -> egui::Response {
    let p = palette(ui.ctx());
    let rect = ui.max_rect();
    let r = ui.interact(rect, ui.scope_id().with("head"), Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ColumnHeader, true, format!("Sort by {title}")));
    if r.hovered() || r.has_focus() {
        ui.painter().rect_filled(rect, 3.0, p.flat.background.0[1]);
    }
    let pen = super::plot::Pen::new(ui, p.container_background);
    let (x, align) = if left { (rect.left() + 4.0, egui::Align2::LEFT_CENTER) } else { (rect.right() - 6.0, egui::Align2::RIGHT_CENTER) };
    let (y, gap) = (rect.center().y, pen.row() / 2.0);
    let used = if unit.is_empty() {
        pen.text_within(pos2(x, y), align, title, p.element_active, rect.width() - 8.0)
    } else {
        pen.text(pos2(x, y + gap), align, unit, p.element_neutral);
        pen.text_within(pos2(x, y - gap), align, title, p.element_active, rect.width() - 8.0)
    };
    if let Some(down) = sorted {
        let at = if left { used.right() + 8.0 } else { used.left() - 8.0 };
        arrow(ui, pos2(at.max(rect.left() + 5.0), used.center().y), !down, p.element_active);
    }
    ui.painter().hline(rect.x_range(), rect.bottom(), egui::Stroke::new(1.0, p.border_divider));
    r
}

/// Small triangle pointing up or down.
fn arrow(ui: &Ui, at: egui::Pos2, up: bool, color: Color32) {
    let k = if up { -1.0 } else { 1.0 };
    let points = vec![at + vec2(-4.0, -2.5 * k), at + vec2(4.0, -2.5 * k), at + vec2(0.0, 3.5 * k)];
    ui.painter().add(egui::Shape::convex_polygon(points, color, egui::Stroke::NONE));
}

fn usable(k: Kind) -> bool {
    !matches!(k, Kind::Label | Kind::RainGage)
}

/// Columns shown until the user chooses others.
fn usual(statistics: bool, q: Quantity, position: usize) -> bool {
    use uyuflow_core::epanet::results::{LinkParameter as L, NodeParameter as N};
    use uyuflow_core::swmm::results::{SwmmLinkParameter as SL, SwmmNodeParameter as SN, SwmmSubcatchParameter as SA};
    if statistics {
        return matches!(
            q,
            Quantity::Level
                | Quantity::Map(
                    Field::Node(N::Pressure | N::Demand) | Field::Link(L::Flow | L::Velocity) | Field::Fullness | Field::Area(SA::Runoff)
                        | Field::SwmmNode(SN::Depth | SN::TotalInflow | SN::Flooding) | Field::SwmmLink(SL::Flow | SL::Velocity)
                )
        );
    }
    let rare = matches!(
        q,
        Quantity::Map(
            Field::Node(N::InitialQuality | N::EmitterFlow | N::LeakageFlow) | Field::Link(L::BulkCoeff | L::WallCoeff | L::FrictionFactor | L::ReactionRate)
                | Field::SwmmLink(SL::Volume)
                | Field::Area(SA::SnowDepth | SA::GroundwaterFlow | SA::GroundwaterElevation | SA::SoilMoisture | SA::Evaporation)
        )
    );
    !rare && position < 12
}

/// Statistics of many elements in one pass along the rows of the matrix.
fn statistics_of(sources: &[Option<Source>], periods: usize) -> Vec<Option<Stats>> {
    let empty = Stats { min: f64::MAX, max: f64::MIN, mean: 0.0, at_min: 0, at_max: 0 };
    let mut out = vec![(empty, 0u32); sources.len()];
    for p in 0..periods {
        for (s, (st, n)) in sources.iter().zip(&mut out) {
            let Some(v) = s.and_then(|s| s.at(p)).filter(|v| v.is_finite()) else { continue };
            if v < st.min {
                (st.min, st.at_min) = (v, p);
            }
            if v > st.max {
                (st.max, st.at_max) = (v, p);
            }
            st.mean += v;
            *n += 1;
        }
    }
    out.into_iter().map(|(s, n)| (n > 0).then(|| Stats { mean: s.mean / f64::from(n), ..s })).collect()
}

#[cfg(test)]
mod tests {
    use uyuflow_core::epanet::results::{LinkParameter, NodeParameter};

    use super::*;
    use crate::results::view_tests::{large, simulated};

    fn table(doc: &Document, mode: Mode, kind: Kind) -> TableView {
        let mut t = TableView { mode, kind: Some(kind), ..Default::default() };
        t.follow(doc);
        t.update(doc);
        t
    }

    fn col<'a>(t: &'a TableView, heading: &str) -> &'a Col {
        t.cols.iter().find(|c| c.heading() == heading).unwrap_or_else(|| panic!("{heading} in {:?}", t.rows()[0]))
    }

    #[test]
    fn ids_sort_as_people_count() {
        let mut v = vec!["P10", "p2", "P2a", "P02", "J1", "P1", ""];
        v.sort_by(|a, b| natural(a, b));
        assert_eq!(v, ["", "J1", "P1", "P02", "p2", "P2a", "P10"]);
    }

    #[test]
    fn searches_are_words_or_bounds() {
        assert_eq!(parse_filter(" J1 "), Filter::Text("j1".into()));
        assert_eq!(parse_filter("Pressure < 2,5"), Filter::Bound("pressure".into(), true, 2.5));
        assert_eq!(parse_filter("flow>=-3"), Filter::Bound("flow".into(), false, -3.0));
        assert_eq!(parse_filter("a < b"), Filter::Text("a < b".into()));
        assert_eq!(parse_filter(""), Filter::All);
    }

    #[test]
    fn values_are_those_of_the_engine() {
        let mut doc = simulated("EPANET showcase");
        doc.period = 7;
        let t = table(&doc, Mode::Now, Kind::Junction);
        let r = doc.epanet_results().unwrap();
        let (head, pressure, elevation) = (col(&t, "Head (m)"), col(&t, "Pressure (m)"), col(&t, "Elevation (m)"));
        for (i, id) in t.names.iter().enumerate() {
            assert_eq!(Some(pressure.number(i)), r.node_value(id, NodeParameter::Pressure, 7));
            assert!((head.number(i) - elevation.number(i) - pressure.number(i)).abs() < 2e-3, "{id}");
        }
        let s = table(&doc, Mode::Statistics, Kind::Pipe);
        let (low, high, at) = (col(&s, "Flow min (L/s)"), col(&s, "Flow max (L/s)"), col(&s, "Flow max at"));
        for (i, id) in s.names.iter().enumerate() {
            let all: Vec<f64> = (0..r.periods()).map(|p| r.link_value(id, LinkParameter::Flow, p).unwrap()).collect();
            assert_eq!(low.number(i), all.iter().copied().fold(f64::MAX, f64::min));
            assert_eq!(high.number(i), all.iter().copied().fold(f64::MIN, f64::max));
            let Cells::Times(t) = &at.cells else { panic!() };
            assert_eq!(all[t[i].unwrap()], high.number(i));
        }
    }

    #[test]
    fn playback_only_renews_computed_columns() {
        let mut doc = simulated("SWMM showcase");
        let mut t = table(&doc, Mode::Now, Kind::Conduit);
        let before = (t.rows()[0].clone(), col(&t, "Flow (L/s)").number(0));
        doc.period = 6;
        t.update(&doc);
        assert_eq!(t.rows()[0], before.0);
        assert_ne!(col(&t, "Flow (L/s)").number(0), before.1);
        assert_eq!(t.rows()[1][..3], ["C1", "MH1", "MH2"]);
        // 912.0 to 908.5 over a pipe of 145 m, by its horizontal length as in the engine.
        assert!((col(&t, "Slope (%)").number(0) - 350.0 / (145.0_f64.powi(2) - 3.5_f64.powi(2)).sqrt()).abs() < 1e-9);
    }

    #[test]
    fn rows_are_sorted_and_filtered() {
        let mut doc = simulated("Net3");
        doc.period = 3;
        let mut t = table(&doc, Mode::Now, Kind::Junction);
        t.sort = Some(("Pressure (psi)".into(), true));
        t.order_stale = true;
        t.sort_rows(&doc);
        let p = col(&t, "Pressure (psi)");
        assert!(t.order.windows(2).all(|w| p.number(w[0]) >= p.number(w[1])));
        (t.search, t.order_stale) = ("pressure < 40".into(), true);
        t.sort_rows(&doc);
        let p = col(&t, "Pressure (psi)");
        let expected = (0..t.names.len()).filter(|i| p.number(*i) < 40.0).count();
        assert!(expected > 0 && t.order.len() == expected && expected < t.names.len());
        assert_eq!(t.rows().len(), expected + 1);
        // Only selected elements, following the selection.
        (t.search, t.only_selected) = (String::new(), true);
        doc.selection = ["15", "35"].map(|id| Element::new(Kind::Junction, id)).into();
        t.follow(&doc);
        t.update(&doc);
        assert_eq!(t.order.len(), 2);
        // Picking a pipe on the map shows the pipes.
        doc.select_only(Element::new(Kind::Pipe, "20"));
        t.follow(&doc);
        t.update(&doc);
        assert_eq!((t.kind, t.order.len()), (Some(Kind::Pipe), 1));
    }

    #[test]
    fn limits_come_from_the_design_basis() {
        let doc = simulated("EPANET showcase");
        let t = table(&doc, Mode::Statistics, Kind::Junction);
        let (low, high) = (col(&t, "Pressure min (m)"), col(&t, "Pressure max (m)"));
        let design = &doc.model().settings().design;
        let least = design.resolve(uyuflow_core::analysis::standards::Criterion::MinPressure).value.unwrap();
        assert_eq!(low.limits.iter().map(|l| l.value).collect::<Vec<_>>(), [least]);
        assert!(high.limits.iter().all(|l| !l.lower));
        for i in 0..t.names.len() {
            assert_eq!(t.broken(low, i).is_some(), low.number(i) < least);
        }
        assert!(col(&t, "Pressure mean (m)").limits.is_empty());
        // Quantities without a criterion show none.
        assert!(col(&t, "Demand min (L/s)").limits.is_empty());
    }

    #[test]
    fn one_element_is_listed_over_time() {
        let mut doc = simulated("Net1");
        doc.select_only(Element::new(Kind::Pump, "9"));
        let t = table(&doc, Mode::Time, Kind::Junction);
        assert_eq!((t.names.len(), t.names[1].as_str(), t.name().as_str()), (25, "01:00", "Pump 9"));
        let status = col(&t, "Status");
        let r = doc.epanet_results().unwrap();
        let closed = (0..25).find(|p| r.status.get(*p, r.link_idx("9").unwrap()) == Some(0.0)).unwrap();
        assert_eq!(status.text(closed, &t.clock, &t.times), "Closed");
        assert_eq!(t.rows()[closed + 1][t.cols.iter().position(|c| c.title == "Status").unwrap() + 1], "Closed");
    }

    #[test]
    fn thousands_of_elements_stay_quick() {
        let mut doc = large();
        let (n, periods) = (doc.epanet().unwrap().junctions.len(), doc.results().unwrap().periods());
        let clock = std::time::Instant::now();
        let mut t = table(&doc, Mode::Statistics, Kind::Junction);
        assert_eq!(t.order.len(), n);
        t.mode = Mode::Now;
        for p in 0..periods {
            doc.period = p;
            t.update(&doc);
        }
        // A debug build needs well under a second per 100 periods; the limit only catches quadratic work.
        assert!(clock.elapsed().as_secs() < 12, "{:?}", clock.elapsed());
        println!("Table, {n} elements, {periods} periods: {:?}", clock.elapsed());
    }
}
