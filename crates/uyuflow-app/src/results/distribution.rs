//! How a quantity is spread over the network at one time.

use std::collections::HashSet;

use egui::{Align, Align2, Layout, PopupAnchor, Rect, RichText, ScrollArea, Sense, Tooltip, Ui, UiBuilder, pos2, vec2};
use openbridge_egui::{Button, Icon, Severity, choice, palette, switch};

use super::data::{Limit, Quantity, class, default_quantity, is_force_main, limits};
use super::plot::{Axis, Dash, Pen, decimals, fixed, nice_range, runs, step_decimals, stepped};
use super::{Rows, exact, export, export_menu, facts, hint};
use crate::document::{Document, Model};
use crate::element::{Element, Kind};
use crate::panels::browser::ids;
use crate::state::{Highlight, State};
use crate::vector;

/// Values of all elements of one kind, smallest first.
#[derive(Debug, Clone, Default)]
struct Spread {
    values: Vec<(f64, Element)>,
    /// Share of the network, in percent, with a value up to this one.
    shares: Vec<f64>,
    mean: f64,
}

impl Spread {
    /// `weight` is 1 for each element or its length.
    fn of(mut items: Vec<(f64, f64, Element)>) -> Self {
        items.retain(|i| i.0.is_finite() && i.1 > 0.0);
        items.sort_by(|a, b| a.0.total_cmp(&b.0));
        let total: f64 = items.iter().map(|i| i.1).sum();
        let mut sum = 0.0;
        let shares = items.iter().map(|i| {
            sum += i.1;
            sum / total * 100.0
        }).collect();
        let mean = items.iter().map(|i| i.0 * i.1).sum::<f64>() / total;
        Self { values: items.into_iter().map(|i| (i.0, i.2)).collect(), shares, mean }
    }

    /// Share with a value up to `v`.
    fn up_to(&self, v: f64) -> f64 {
        self.values.partition_point(|x| x.0 <= v).checked_sub(1).map_or(0.0, |i| self.shares[i])
    }

    /// Smallest value that at least this share stays within.
    fn quantile(&self, percent: f64) -> f64 {
        self.shares.iter().position(|s| *s >= percent - 1e-9).map_or(f64::NAN, |i| self.values[i].0)
    }

    fn outside<'a>(&'a self, l: &'a Limit) -> impl Iterator<Item = &'a Element> {
        self.values.iter().filter(|v| l.broken_by(v.0)).map(|v| &v.1)
    }
}

#[derive(PartialEq, Clone)]
struct Key {
    serial: u64,
    revision: u64,
    period: usize,
    kind: Kind,
    quantity: Quantity,
    by_length: bool,
}

#[derive(Default)]
pub struct DistributionView {
    kind: Option<Kind>,
    quantity: Option<Quantity>,
    by_length: bool,
    key: Option<Key>,
    spread: Spread,
    limits: Vec<Limit>,
    name: String,
    unit: String,
}

impl DistributionView {
    pub fn show(&mut self, ui: &mut Ui, s: &mut State, choose: &mut dyn FnMut(&mut Ui, &State)) {
        let kinds: Vec<Kind> = s.doc.model().kinds().iter().copied().filter(|k| offered(&s.doc, *k).next().is_some()).collect();
        let Some(first) = kinds.first().copied() else { return hint(ui, "The network has no elements with results.") };
        let mut kind = self.kind.filter(|k| kinds.contains(k)).unwrap_or(first);
        let mut exported = None;
        ui.horizontal(|ui| {
            choose(ui, s);
            ui.scope(|ui| {
                ui.set_max_width(135.0);
                choice(ui, "distribution kind", &mut kind, kinds, |k| k.plural().to_owned());
            });
            let options: Vec<Quantity> = offered(&s.doc, kind).collect();
            let usual = Some(default_quantity(&s.doc, kind)).filter(|q| options.contains(q)).unwrap_or(options[0]);
            let mut quantity = self.quantity.filter(|q| options.contains(q)).unwrap_or(usual);
            ui.scope(|ui| {
                ui.set_max_width(160.0);
                choice(ui, "distribution quantity", &mut quantity, options, |q| q.name(&s.doc));
            });
            (self.kind, self.quantity) = (Some(kind), Some(quantity));
            if matches!(kind, Kind::Pipe | Kind::Conduit) && ui.available_width() > 190.0 {
                switch(ui, &mut self.by_length, "By length").on_hover_text("Count metres or feet of pipe instead of pipes");
            }
            let any = !self.spread.values.is_empty();
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| exported = export_menu(ui, any, true));
        });
        self.update(&s.doc);
        if let Some(what) = exported {
            let title = format!("{}: distribution of {}", s.doc.file_stem(), self.name.to_lowercase());
            export(s, what, "Distribution", || self.picture(&title), || self.rows());
        }
        if self.spread.values.is_empty() {
            return hint(ui, "There are no values at this time.");
        }
        let area = ui.available_rect_before_wrap();
        let (plot, list) = area.split_left_right_at_x(area.right() - (area.width() * 0.4).min(300.0));
        self.plot(&mut ui.new_child(UiBuilder::new().max_rect(plot)));
        self.list(&mut ui.new_child(UiBuilder::new().max_rect(list.with_min_x(list.left() + 12.0))), s);
    }

    fn update(&mut self, doc: &Document) {
        let (Some(kind), Some(quantity)) = (self.kind, self.quantity) else { return };
        let by_length = self.by_length && matches!(kind, Kind::Pipe | Kind::Conduit);
        let key = Key { serial: doc.results_serial, revision: doc.revision(), period: doc.period, kind, quantity, by_length };
        if self.key.as_ref() == Some(&key) {
            return;
        }
        let lengths: Vec<f64> = match doc.model() {
            Model::Epanet(m) if by_length => m.pipes.iter().map(|p| p.length).collect(),
            Model::Swmm(m) if by_length => m.conduits.iter().map(|c| c.length).collect(),
            _ => Vec::new(),
        };
        let items = ids(doc, kind).into_iter().enumerate().filter_map(|(i, (id, _))| {
            let e = Element::new(kind, id);
            let v = quantity.source(doc, &e)?.at(doc.period)?;
            // The direction of a flow says nothing about its size.
            Some((if quantity.is_signed_flow() { v.abs() } else { v }, lengths.get(i).copied().unwrap_or(1.0), e))
        });
        self.spread = Spread::of(items.collect());
        let mains = doc.swmm().is_some_and(|m| self.spread.values.iter().any(|v| is_force_main(m, &v.1.id)));
        // Limits for gravity sewers would count force mains as faults.
        self.limits = if mains { Vec::new() } else { limits(doc, quantity, kind) };
        (self.name, self.unit) = (quantity.name(doc), quantity.unit(doc));
        self.key = Some(key);
    }

    #[cfg(test)]
    pub fn prepare(&mut self, doc: &Document, kind: Kind) {
        (self.kind, self.quantity) = (Some(kind), Some(default_quantity(doc, kind)));
        self.update(doc);
    }

    fn heading(&self) -> String {
        if self.unit.is_empty() { self.name.clone() } else { format!("{}, {}", self.name, self.unit) }
    }

    fn whole(&self) -> String {
        let kinds = self.kind.map_or("elements".into(), |k| k.plural().to_lowercase());
        if self.key.as_ref().is_some_and(|k| k.by_length) { format!("length of {kinds}") } else { kinds }
    }

    fn paint(&self, pen: &Pen, area: Rect, pointed: Option<f32>) -> Axis {
        let left = pen.width("100") + 12.0;
        let rect = Rect::from_min_max(area.min + vec2(left, pen.row() + 6.0), area.max - vec2(16.0, 2.0 * pen.row() + 8.0));
        let values: Vec<f64> = self.spread.values.iter().map(|v| v.0).collect();
        let (lo, hi) = (values.first().copied().unwrap_or(0.0), values.last().copied().unwrap_or(1.0));
        // Limits close to the values belong in the picture.
        let reach = (hi - lo).max(hi.abs() * 0.1);
        let near = |l: &&Limit| l.value > lo - reach && l.value < hi + reach;
        let (lo, hi) = self.limits.iter().filter(near).fold((lo, hi), |(a, b), l| (a.min(l.value), b.max(l.value)));
        let (range, step) = nice_range((if lo > 0.0 && lo < 0.35 * hi { 0.0 } else { lo }, hi), (rect.width() / 80.0) as usize);
        let (x, y) = (Axis::new(range, [rect.left(), rect.right()]), Axis::new((0.0, 100.0), [rect.bottom(), rect.top()]));
        let p = pen.p;
        let title = format!("% of {} with a value up to", self.whole());
        pen.text(pos2(rect.left(), area.top()), Align2::LEFT_TOP, title, p.element_active);
        pen.y_grid(rect, &y, if rect.height() > 160.0 { 20.0 } else { 50.0 }, |v| fixed(v, 0));
        let d = step_decimals(step);
        pen.x_grid(rect, &x, step, |v| fixed(v, d));
        pen.text(pos2(rect.center().x, area.bottom()), Align2::CENTER_BOTTOM, self.heading(), p.element_active);
        for run in runs(&values, &self.spread.shares, &x, &y) {
            let mut line = vec![pos2(run[0].x, rect.bottom())];
            line.extend(stepped(&run));
            pen.line(&line, 2.0, p.series[0], Dash::Solid);
        }
        for (i, l) in self.limits.iter().filter(|l| (x.lo..=x.hi).contains(&l.value)).enumerate() {
            let at = x.at(l.value);
            pen.reference(pos2(at, rect.top()), pos2(at, rect.bottom()), p.element_neutral);
            let text = format!("{} {}", l.name, fixed(l.value, 2));
            let align = if at + pen.width(&text) + 8.0 > rect.right() { Align2::RIGHT_TOP } else { Align2::LEFT_TOP };
            let side = if align == Align2::LEFT_TOP { 6.0 } else { -6.0 };
            pen.label(pos2(at + side, rect.top() + 4.0 + i as f32 * (pen.row() + 3.0)), align, &text, p.element_neutral);
        }
        if let Some(px) = pointed {
            pen.segment(pos2(px, rect.top()), pos2(px, rect.bottom()), 1.0, p.tick_primary);
            pen.dot(pos2(px, y.at(self.spread.up_to(x.value(px)))), p.series[0]);
        }
        x
    }

    fn plot(&self, ui: &mut Ui) {
        let (rect, r) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, format!("Distribution of {}", self.heading())));
        let pen = Pen::new(ui, palette(ui.ctx()).container_background);
        let pointer = r.hover_pos().map(|p| p.x).filter(|x| (rect.left() + 40.0..=rect.right() - 16.0).contains(x));
        let x = self.paint(&pen, rect, pointer);
        if let Some(px) = pointer {
            let v = x.value(px);
            let share = self.spread.up_to(v);
            Tooltip::always_open(ui.ctx().clone(), ui.layer_id(), ui.scope_id().with("share"), PopupAnchor::Pointer).gap(16.0).show(|ui| {
                ui.label(format!("{} up to {} {}", self.name, fixed(v, decimals(x.hi)), self.unit));
                ui.label(format!("{} % of {}", fixed(share, 1), self.whole()));
            });
        }
    }

    fn numbers(&self) -> Vec<(String, String)> {
        let d = decimals(self.spread.values.last().map_or(0.0, |v| v.0));
        let number = |v: f64| format!("{} {}", fixed(v, d), self.unit).trim_end().to_owned();
        let at = |i: Option<&(f64, Element)>| i.map_or("–".into(), |v| number(v.0));
        let v = &self.spread.values;
        vec![
            (self.kind.map_or("Elements".into(), |k| k.plural().to_owned()), v.len().to_string()),
            ("Lowest".into(), at(v.first())),
            ("5 % are up to".into(), number(self.spread.quantile(5.0))),
            ("Half are up to".into(), number(self.spread.quantile(50.0))),
            ("Mean".into(), number(self.spread.mean)),
            ("95 % are up to".into(), number(self.spread.quantile(95.0))),
            ("Highest".into(), at(v.last())),
        ]
    }

    fn list(&self, ui: &mut Ui, s: &mut State) {
        ScrollArea::vertical().id_salt("distribution").auto_shrink([false, false]).show(ui, |ui| {
            facts(ui, &self.numbers());
            for (l, i) in self.limits.iter().zip(0..) {
                ui.add_space(8.0);
                let side = if l.lower { "below" } else { "above" };
                let n = self.spread.outside(l).count();
                let text = format!("{n} {side} {} {} {}", l.name.to_lowercase(), fixed(l.value, 2), self.unit);
                ui.label(text).on_hover_text(&l.origin);
                let r = ui.push_id(i, |ui| ui.add_enabled(n > 0, Button::new("Show on map").icon(Icon::LOCATION_LABEL))).inner;
                if r.on_disabled_hover_text("No element is outside this limit").clicked() {
                    let found: HashSet<String> = self.spread.outside(l).map(|e| e.id.clone()).collect();
                    let nodes = self.kind.is_some_and(|k| class(k) == 0);
                    let (nodes, links) = if nodes { (found, HashSet::new()) } else { (HashSet::new(), found) };
                    s.highlight = Some(Highlight {
                        title: format!("{} {side} {} {}", self.name, fixed(l.value, 2), self.unit),
                        severity: Severity::Warning, nodes, links,
                    });
                }
            }
            if self.quantity.is_some_and(Quantity::is_signed_flow) {
                ui.add_space(8.0);
                ui.label(RichText::new("Sizes without direction").small().color(palette(ui.ctx()).element_neutral));
            }
        });
    }

    fn rows(&self) -> Rows {
        let mut out = vec![vec!["ID".into(), self.heading(), format!("Share of {} up to this value, %", self.whole())]];
        out.extend(self.spread.values.iter().zip(&self.spread.shares).map(|(v, s)| vec![v.1.id.clone(), exact(v.0), exact(*s)]));
        out
    }

    fn picture(&self, title: &str) -> String {
        vector::draw(vec2(1000.0, 560.0), &|_| None, |ui| {
            let area = ui.max_rect().shrink(16.0);
            let pen = Pen::new(ui, palette(ui.ctx()).frame_primary);
            pen.painter.text(area.min, Align2::LEFT_TOP, title, pen.bold.clone(), pen.p.element_active);
            self.paint(&pen, area.with_min_y(area.top() + 28.0), None);
        })
    }
}

/// Quantities whose spread says something.
fn offered(doc: &Document, kind: Kind) -> impl Iterator<Item = Quantity> {
    let skip = matches!(kind, Kind::Label | Kind::RainGage);
    Quantity::computed(doc, kind).into_iter().filter(move |q| !skip && !matches!(q, Quantity::Status | Quantity::Setting))
}

#[cfg(test)]
mod tests {
    use uyuflow_core::epanet::results::{LinkParameter, NodeParameter};

    use super::*;
    use crate::canvas::symbology::Field;
    use crate::results::view_tests::{save_picture, simulated};

    #[test]
    fn shares_count_elements_or_length() {
        let e = |id: &str| Element::new(Kind::Pipe, id);
        let s = Spread::of(vec![(3.0, 1.0, e("c")), (1.0, 1.0, e("a")), (2.0, 2.0, e("b")), (f64::NAN, 1.0, e("x"))]);
        assert_eq!(s.values.iter().map(|v| v.0).collect::<Vec<_>>(), [1.0, 2.0, 3.0]);
        assert_eq!(s.shares, [25.0, 75.0, 100.0]);
        assert_eq!([0.5, 1.0, 2.5, 9.0].map(|v| s.up_to(v)), [0.0, 25.0, 75.0, 100.0]);
        assert_eq!([5.0, 25.0, 50.0, 100.0].map(|p| s.quantile(p)), [1.0, 1.0, 2.0, 3.0]);
        assert_eq!(s.mean, 2.0);
    }

    #[test]
    fn values_and_limits_are_those_of_the_network() {
        let mut doc = simulated("Net3");
        doc.period = 4;
        let q = Quantity::Map(Field::Node(NodeParameter::Pressure));
        let mut v = DistributionView { kind: Some(Kind::Junction), quantity: Some(q), ..Default::default() };
        v.update(&doc);
        let r = doc.epanet_results().unwrap();
        assert_eq!(v.spread.values.len(), doc.epanet().unwrap().junctions.len());
        assert!(v.spread.values.iter().all(|(p, e)| r.node_value(&e.id, NodeParameter::Pressure, 4) == Some(*p)));
        let low = v.limits.iter().find(|l| l.lower).unwrap();
        assert_eq!(v.spread.outside(low).count(), v.spread.values.iter().filter(|x| x.0 < low.value).count());
        save_picture("distribution-export", &v.picture("Net3: distribution of pressure"));
        // Flows against the direction of their pipe count by size, and long pipes count more.
        v = DistributionView {
            kind: Some(Kind::Pipe), quantity: Some(Quantity::Map(Field::Link(LinkParameter::Flow))), by_length: true,
            ..Default::default()
        };
        v.update(&doc);
        assert!(v.spread.values[0].0 >= 0.0);
        let total: f64 = doc.epanet().unwrap().pipes.iter().map(|p| p.length).sum();
        let first = doc.epanet().unwrap().pipe(&v.spread.values[0].1.id).unwrap().length;
        assert!((v.spread.shares[0] - first / total * 100.0).abs() < 1e-9);
    }
}
