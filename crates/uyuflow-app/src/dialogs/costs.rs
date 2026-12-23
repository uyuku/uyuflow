use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use egui::{Align, Context, Layout, Ui};
use egui_extras::{Column, TableBuilder};
use openbridge_egui::{
    Button, Dialog, DialogAction, Icon, Severity, choice, message, metrics_of, property, section, semibold, tabs,
};
use uyuflow_core::export::boq::{self, BillOfQuantities, Currency, UnitRate, UnitRates, WorkItem};
use uyuflow_core::util::read_text_file;

use super::DialogView;
use crate::document::Model;
use crate::fields;
use crate::state::State;

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Bill,
    Rates,
    Trench,
}

/// Unit rates of the project and the bill of quantities they give.
pub struct Costs {
    draft: UnitRates,
    tab: Tab,
    /// Bill for the model revision and the rates shown.
    bill: Option<(u64, BillOfQuantities)>,
    /// Text of a chosen price file.
    import: Rc<RefCell<Option<Result<String, String>>>>,
    problem: Option<String>,
}

const CSV: &[(&str, &[&str])] = &[("CSV table", &["csv"])];

pub fn bill_of(s: &State, rates: &UnitRates) -> BillOfQuantities {
    let design = &s.doc.model().settings().design;
    match s.doc.model() {
        Model::Epanet(m) => boq::for_epanet(m, design, rates),
        Model::Swmm(m) => boq::for_swmm(m, design, rates),
    }
}

/// `1234567.8` → `1 234 567.80`
pub fn money(v: f64) -> String {
    grouped(v, 2)
}

pub fn grouped(v: f64, decimals: usize) -> String {
    let text = format!("{:.decimals$}", v.abs());
    let (whole, rest) = text.split_at(text.find('.').unwrap_or(text.len()));
    let mut out = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) {
            out.push('\u{202f}');
        }
        out.push(c);
    }
    format!("{}{out}{rest}", if v < 0.0 { "−" } else { "" })
}

impl Costs {
    pub fn new(s: &State) -> Self {
        let draft = s.doc.model().settings().rates.clone();
        let tab = if draft.rates.is_empty() { Tab::Rates } else { Tab::Bill };
        Self { draft, tab, bill: None, import: Rc::default(), problem: None }
    }

    fn take_import(&mut self) {
        let Some(text) = self.import.borrow_mut().take() else { return };
        let done = text.and_then(|t| self.draft.import_csv(&t).map_err(|e| format!("Prices not imported, {e}")));
        self.problem = done.err();
        self.bill = None;
    }

    fn rates(&mut self, ui: &mut Ui, s: &mut State) {
        let mut changed = false;
        property(ui, "Currency", |ui| {
            changed |= choice(ui, "currency", &mut self.draft.currency, Currency::ALL.iter().copied(), |c| c.to_string());
        });
        property(ui, "Price source", |ui| {
            changed |= fields::text(ui, "source", &mut self.draft.source, "Price list and year");
        });
        property(ui, "Contingency", |ui| changed |= fields::number(ui, "extra", &mut self.draft.contingency_pct, "%", 0.0..=100.0));
        property(ui, "VAT", |ui| changed |= fields::number(ui, "vat", &mut self.draft.vat_pct, "%", 0.0..=100.0));
        section(ui, "Unit rates");
        ui.horizontal_wrapped(|ui| {
            if ui.add(Button::new("Add rate").icon(Icon::WIDGET_ADD)).clicked() {
                self.draft.rates.push(UnitRate { item: WorkItem::WaterPipe, spec: String::new(), up_to: None, rate: 0.0 });
                changed = true;
            }
            if ui.add(Button::new("Import CSV…")).clicked() {
                let slot = self.import.clone();
                s.ask_open("Import unit rates", CSV, move |_, path: PathBuf| {
                    *slot.borrow_mut() = Some(read_text_file(&path).map_err(|e| e.to_string()));
                });
            }
            if ui.add_enabled(!self.draft.rates.is_empty(), Button::new("Export CSV…")).clicked() {
                let text = self.draft.to_csv();
                s.export("Export unit rates", "csv", CSV, move |_| Ok(text.into_bytes()));
            }
            if self.draft.rates.is_empty() && ui.add(Button::flat("Fill with example rates")).clicked() {
                let trench = std::mem::take(&mut self.draft.trench);
                self.draft = UnitRates { trench, ..UnitRates::example() };
                changed = true;
            }
        });
        if let Some(e) = &self.problem {
            message(ui, Severity::Alarm, e.as_str());
        }
        ui.add_space(4.0);
        changed |= rate_table(ui, &mut self.draft.rates);
        if changed {
            self.bill = None;
        }
    }

    fn trench(&mut self, ui: &mut Ui) {
        let t = &mut self.draft.trench;
        let mut changed = false;
        let mut row = |ui: &mut Ui, label: &str, v: &mut f64, max: f64| {
            property(ui, label, |ui| changed |= fields::number(ui, label, v, "m", 0.0..=max));
        };
        section(ui, "Trench width");
        row(ui, "Least width, shallow trench", &mut t.min_width_shallow, 5.0);
        row(ui, "Least width, deep trench", &mut t.min_width_deep, 5.0);
        row(ui, "Deep from", &mut t.shallow_depth, 20.0);
        section(ui, "Working space on each side of the pipe");
        let mut from = 0.0;
        for (up_to, side) in &mut t.side_clearance {
            let label = if *up_to >= 1e6 { format!("Over {from} mm") } else { format!("Up to {up_to} mm") };
            row(ui, &label, side, 3.0);
            from = *up_to;
        }
        section(ui, "Bedding and shoring");
        row(ui, "Bedding thickness", &mut t.bedding_thickness, 2.0);
        row(ui, "Shoring in trenches deeper than", &mut t.shoring_from_depth, 20.0);
        ui.add_space(6.0);
        message(
            ui,
            Severity::Info,
            "The standard widths follow the İLBANK specification for water supply projects (2013), 5.7.5 K. Bedding and \
             shoring are customary values: confirm them.",
        );
        if changed {
            self.bill = None;
        }
    }

    fn bill(&mut self, ui: &mut Ui, s: &mut State) {
        let revision = s.doc.revision();
        if self.bill.as_ref().is_none_or(|b| b.0 != revision) {
            self.bill = Some((revision, bill_of(s, &self.draft)));
        }
        let Some((_, bill)) = &self.bill else { return };
        for r in bill.remarks() {
            let severity = if r.starts_with("Unit rate source: not") || r.contains("no unit rate") { Severity::Caution } else { Severity::Info };
            message(ui, severity, r);
        }
        let row = metrics_of(ui.ctx()).row;
        let right = Layout::right_to_left(Align::Center);
        let cell = |ui: &mut Ui, t: String| _ = ui.add(egui::Label::new(t).truncate());
        TableBuilder::new(ui)
            .id_salt("bill")
            .striped(true)
            .vscroll(false)
            .cell_layout(Layout::left_to_right(Align::Center))
            .column(Column::remainder().at_least(170.0).clip(true))
            .column(Column::exact(80.0).clip(true))
            .column(Column::exact(120.0).clip(true))
            .column(Column::exact(100.0))
            .column(Column::exact(90.0))
            .column(Column::exact(120.0))
            .header(row, |mut h| {
                for t in ["Work item", "Type", "Size"] {
                    h.col(|ui| _ = ui.label(semibold(t)));
                }
                for t in ["Quantity".to_owned(), "Rate".into(), format!("Amount, {}", bill.currency)] {
                    h.col(|ui| _ = ui.with_layout(right, |ui| ui.label(semibold(t))));
                }
            })
            .body(|body| {
                body.rows(row, bill.lines.len(), |mut r| {
                    let l = &bill.lines[r.index()];
                    r.col(|ui| cell(ui, l.item.display_name().into()));
                    r.col(|ui| cell(ui, l.spec.clone()));
                    r.col(|ui| cell(ui, l.size.clone()));
                    let none = || "–".to_owned();
                    let quantity = format!("{} {}", grouped(l.quantity, usize::from(l.item.unit() != "each")), l.item.unit());
                    for t in [quantity, l.rate.map_or_else(none, money), l.amount().map_or_else(none, money)] {
                        r.col(|ui| _ = ui.with_layout(right, |ui| cell(ui, t)));
                    }
                });
            });
        ui.separator();
        let mut total = |label: String, v: f64, strong: bool| {
            ui.with_layout(right, |ui| {
                let text = format!("{label}   {} {}", money(v), bill.currency);
                ui.label(if strong { semibold(text) } else { text.into() });
            });
        };
        if bill.is_priced() {
            total("Subtotal".into(), bill.subtotal(), false);
            if bill.contingency_pct != 0.0 {
                total(format!("Contingency {} %", bill.contingency_pct), bill.contingency(), false);
            }
            if bill.vat_pct != 0.0 {
                total(format!("VAT {} %", bill.vat_pct), bill.vat(), false);
            }
            total(if bill.unpriced() > 0 { "Total of the priced items".into() } else { "Total".into() }, bill.total(), true);
        }
    }
}

fn rate_table(ui: &mut Ui, rates: &mut Vec<UnitRate>) -> bool {
    let row = metrics_of(ui.ctx()).control + 4.0;
    let (mut changed, mut delete) = (false, None);
    TableBuilder::new(ui)
        .id_salt("rates")
        .vscroll(false)
        .cell_layout(Layout::left_to_right(Align::Center))
        .column(Column::remainder().at_least(200.0).clip(true))
        .column(Column::exact(110.0))
        .column(Column::exact(130.0))
        .column(Column::exact(130.0))
        .column(Column::exact(32.0))
        .header(row, |mut h| {
            for t in ["Work item", "Type", "Up to size", "Rate per unit", ""] {
                h.col(|ui| _ = ui.label(semibold(t)));
            }
        })
        .body(|body| {
            body.rows(row, rates.len(), |mut r| {
                let i = r.index();
                let q = &mut rates[i];
                r.col(|ui| changed |= choice(ui, ("item", i), &mut q.item, WorkItem::ALL.iter().copied(), |w| w.display_name().into()));
                r.col(|ui| changed |= fields::text(ui, ("spec", i), &mut q.spec, "any"));
                r.col(|ui| {
                    if q.item.size_unit().is_empty() {
                        q.up_to = None;
                        ui.weak("–");
                    } else {
                        changed |= fields::optional(ui, ("size", i), &mut q.up_to, "any", q.item.size_unit(), 0.0..=1e7);
                    }
                });
                r.col(|ui| changed |= fields::number(ui, ("rate", i), &mut q.rate, &format!("/{}", q.item.unit()), 0.0..=1e12));
                r.col(|ui| {
                    if ui.add(Button::icon_only(Icon::DELETE, "Remove rate")).clicked() {
                        delete = Some(i);
                    }
                });
            });
        });
    if let Some(i) = delete {
        rates.remove(i);
    }
    changed || delete.is_some()
}

impl DialogView for Costs {
    fn name(&self) -> &'static str {
        "Unit rates and quantities"
    }

    fn show(&mut self, ctx: &Context, s: &mut State) -> bool {
        self.take_import();
        let changed = self.draft != s.doc.model().settings().rates;
        let mut export = false;
        let tab = self.tab;
        let action = Dialog::new(self.name(), Icon::PRICE_TAG, [800.0, 640.0]).accept("Apply", changed).show_with_footer(
            ctx,
            |ui| {
                let list = [(Tab::Bill, None, "Bill of quantities"), (Tab::Rates, None, "Unit rates"), (Tab::Trench, None, "Trench")];
                tabs(ui, &mut self.tab, &list);
                ui.add_space(6.0);
                match self.tab {
                    Tab::Bill => self.bill(ui, s),
                    Tab::Rates => self.rates(ui, s),
                    Tab::Trench => self.trench(ui),
                }
            },
            |ui| export = tab == Tab::Bill && ui.add(Button::new("Export bill…")).clicked(),
        );
        if export && let Some((_, bill)) = &self.bill {
            let text = bill.to_csv();
            s.export("Export bill of quantities", "csv", CSV, move |_| Ok(text.into_bytes()));
        }
        if action == DialogAction::Accept {
            let draft = self.draft.clone();
            s.doc.edit_settings("Unit rates", None, |p| p.rates = draft);
        }
        action == DialogAction::None
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn money_is_grouped() {
        let plain = |v: f64| super::money(v).replace('\u{202f}', " ");
        assert_eq!(plain(1_234_567.891), "1 234 567.89");
        assert_eq!(plain(999.0), "999.00");
        assert_eq!(plain(-1000.0), "−1 000.00");
        assert_eq!(plain(0.0), "0.00");
        assert_eq!(super::grouped(12.0, 0), "12");
    }
}
