//! Tables, extremes and limit checks shared by both engines.

use std::fmt::Write as _;

use serde_json::{Map, Value, json};

use crate::analysis::standards::{Criterion, DesignSettings, Resolved, Source};
use crate::export::boq::BillOfQuantities;
use crate::series::Series;
use crate::util::{csv_field, fmt_trim};

/// Cell of a value that belongs to the element but has no result.
pub(super) const ABSENT: &str = "not computed";
/// Longest list of names in a text file; the full lists are in the JSON file.
const SHOWN: usize = 60;

/// Table with units in its header.
#[derive(Debug, Clone, PartialEq, Default)]
pub(super) struct Table {
    pub head: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

impl Table {
    pub fn new(head: &[&str]) -> Self {
        Self { head: head.iter().map(|h| (*h).to_owned()).collect(), rows: Vec::new() }
    }

    pub fn markdown(&self) -> String {
        let line = |cells: &[String]| {
            let clean: Vec<String> = cells.iter().map(|c| c.replace('|', "/").replace(['\r', '\n'], " ")).collect();
            format!("| {} |\n", clean.join(" | "))
        };
        let mut out = line(&self.head) + "|" + &"---|".repeat(self.head.len()) + "\n";
        self.rows.iter().for_each(|r| out += &line(r));
        out
    }

    pub fn csv(&self) -> String {
        let line = |cells: &[String]| cells.iter().map(|c| csv_field(c)).collect::<Vec<_>>().join(",") + "\n";
        std::iter::once(&self.head).chain(&self.rows).map(|r| line(r)).collect()
    }
}

/// Extreme value with the element and the period it belongs to.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Extreme {
    pub value: f64,
    pub element: String,
    pub period: usize,
}

/// Which value of a series counts as its extreme.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Pick {
    Least,
    Greatest,
    /// Greatest magnitude, sign kept: flows.
    Largest,
}

impl Pick {
    fn prefers(self, new: f64, old: f64) -> bool {
        match self {
            Self::Least => new < old,
            Self::Greatest => new > old,
            Self::Largest => new.abs() > old.abs(),
        }
    }
}

/// Extreme of one element and its period.
pub(super) fn peak(series: &Series, element: usize, pick: Pick) -> Option<(f64, usize)> {
    let values = series.column(element).enumerate().filter(|(_, v)| v.is_finite()).map(|(p, v)| (v, p));
    values.reduce(|a, b| if pick.prefers(b.0, a.0) { b } else { a })
}

/// Extreme over many elements, given as name and column.
pub(super) fn extreme<'a>(
    series: &Series,
    elements: impl Iterator<Item = (&'a str, usize)>,
    pick: Pick,
) -> Option<Extreme> {
    elements
        .filter_map(|(id, i)| peak(series, i, pick).map(|(v, p)| (id, v, p)))
        .reduce(|a, b| if pick.prefers(b.1, a.1) { b } else { a })
        .map(|(id, value, period)| Extreme { value, element: id.to_owned(), period })
}

/// Extreme over elements within one period, as value and name for a table.
pub(super) fn at_period(series: &Series, elements: &[(&str, usize)], period: usize, pick: Pick) -> [String; 2] {
    let values = elements.iter().filter_map(|(id, i)| Some((series.get(period, *i).filter(|v| v.is_finite())?, *id)));
    let best = values.reduce(|a, b| if pick.prefers(b.0, a.0) { b } else { a });
    best.map_or_else(|| [ABSENT.to_owned(), String::new()], |(v, id)| [fmt_trim(v, 3), id.to_owned()])
}

/// Extreme of every element, for a check. Magnitudes come without their sign.
pub(super) fn samples(series: Option<&Series>, elements: &[(&str, usize)], pick: Pick) -> Result<Vec<Sample>, String> {
    let series = series.ok_or("There are no simulation results.")?;
    let one = |(id, i): &(&str, usize)| {
        let (v, p) = peak(series, *i, pick)?;
        Some(((*id).to_owned(), if pick == Pick::Largest { v.abs() } else { v }, Some(p)))
    };
    Ok(elements.iter().filter_map(one).collect())
}

/// One line of the statistics.
pub(super) struct Statistic {
    pub name: &'static str,
    pub unit: String,
    pub value: Option<Extreme>,
}

/// Comparison of the network with one limit.
pub(super) struct Check {
    /// Name of the list of violations in the JSON file.
    pub key: &'static str,
    pub title: String,
    /// Limit in the unit of the design basis and in the unit of the model.
    pub limit: Option<(f64, &'static str)>,
    pub limit_model: Option<f64>,
    pub unit: String,
    pub source: String,
    /// What was compared.
    pub basis: &'static str,
    pub checked: usize,
    pub worst: Option<Sample>,
    /// Elements beyond the limit; `None` when the comparison was not possible, with the reason.
    pub violations: Result<Vec<String>, String>,
}

/// How a limit is compared.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Side {
    /// Values must not be below the limit.
    AtLeast,
    AtMost,
}

/// Element, value in model units and period.
pub(super) type Sample = (String, f64, Option<usize>);

impl Check {
    /// `factor` converts the metric limit to the unit of the model.
    pub fn of(
        (key, title, basis): (&'static str, &str, &'static str),
        limit: (Resolved, &'static str),
        (factor, unit): (f64, &str),
        side: Side,
        samples: Result<Vec<Sample>, String>,
    ) -> Self {
        let (resolved, metric) = limit;
        let limit_model = resolved.value.map(|v| v * factor);
        Self::judge(
            (key, title, basis),
            resolved.value.map(|v| (v, metric)),
            limit_model,
            unit,
            resolved.source.to_string(),
            side,
            samples,
        )
    }

    /// Check against a physical condition instead of a design limit.
    pub fn physical(
        (key, title, basis): (&'static str, &str, &'static str),
        unit: &str,
        side: Side,
        samples: Result<Vec<Sample>, String>,
    ) -> Self {
        Self::judge(
            (key, title, basis),
            None,
            Some(0.0),
            unit,
            "Physical condition, no design limit".into(),
            side,
            samples,
        )
    }

    fn judge(
        (key, title, basis): (&'static str, &str, &'static str),
        limit: Option<(f64, &'static str)>,
        limit_model: Option<f64>,
        unit: &str,
        source: String,
        side: Side,
        samples: Result<Vec<Sample>, String>,
    ) -> Self {
        let samples = samples.map(|s| s.into_iter().filter(|s| s.1.is_finite()).collect::<Vec<_>>());
        let worse = |a: f64, b: f64| if side == Side::AtLeast { a < b } else { a > b };
        let (mut checked, mut worst) = (0, None);
        let violations = match (samples, limit_model) {
            (Err(why), _) => Err(why),
            (Ok(_), None) => Err("The design basis has no value for this limit.".into()),
            (Ok(s), Some(limit)) => {
                checked = s.len();
                worst = s.iter().cloned().reduce(|a, b| if worse(b.1, a.1) { b } else { a });
                // Conversions of units must not turn a value at the limit into a violation.
                let slack = 1e-6 * limit.abs();
                Ok(s.into_iter()
                    .filter(|v| worse(v.1, limit + if side == Side::AtLeast { -slack } else { slack }))
                    .map(|v| v.0)
                    .collect())
            }
        };
        Self {
            key,
            title: title.into(),
            limit,
            limit_model,
            unit: unit.into(),
            source,
            basis,
            checked,
            worst,
            violations,
        }
    }

    fn limit_text(&self) -> String {
        let unit = |u: &str| if u.is_empty() { String::new() } else { format!(" {u}") };
        match (self.limit, self.limit_model) {
            (Some((v, u)), Some(m)) if u != self.unit => {
                format!("{}{} = {}{}", fmt_trim(v, 4), unit(u), fmt_trim(m, 3), unit(&self.unit))
            }
            (Some((v, u)), _) => format!("{}{}", fmt_trim(v, 4), unit(u)),
            (None, Some(m)) => format!("{}{}", fmt_trim(m, 3), unit(&self.unit)),
            (None, None) => "no value".into(),
        }
    }

    pub fn json(&self, time: &dyn Fn(usize) -> String) -> Value {
        json!({
            "check": self.title,
            "comparedValue": self.basis,
            "limit": self.limit.map(|l| round(l.0)),
            "limitUnit": self.limit.map(|l| l.1),
            "limitInModelUnits": self.limit_model.map(round),
            "modelUnit": self.unit,
            "limitSource": self.source,
            "elementsChecked": self.checked,
            "worstValue": self.worst.as_ref().map(|w| round(w.1)),
            "worstElement": self.worst.as_ref().map(|w| w.0.clone()),
            "worstTime": self.worst.as_ref().and_then(|w| w.2.map(time)),
            "violations": self.violations.as_ref().ok(),
            "notEvaluatedBecause": self.violations.as_ref().err(),
        })
    }
}

/// Four decimals: more than any input, and no noise of single precision results.
/// Capital first letter, but "d/D" stays.
pub(super) fn capital(text: &str) -> String {
    if !text.chars().nth(1).is_some_and(char::is_alphabetic) {
        return text.to_owned();
    }
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

/// "1 pump, 2 valves".
pub(super) fn counts<const N: usize>(items: [(usize, &str); N]) -> String {
    items.map(|(n, one)| counted(n, one)).join(", ")
}

/// "1 pump", "2 pumps".
pub(super) fn counted(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

pub(super) fn round(v: f64) -> f64 {
    (v * 1e4).round() / 1e4
}

/// Names for a text file.
pub(super) fn names(ids: &[String]) -> String {
    let shown = ids.iter().take(SHOWN).map(|i| format!("`{i}`")).collect::<Vec<_>>().join(", ");
    match ids.len() {
        0 => "none".into(),
        n if n > SHOWN => format!("{shown} and {} more (all in the JSON file)", n - SHOWN),
        _ => shown,
    }
}

/// Table of all checks followed by the elements of every violated one.
pub(super) fn checks_markdown(checks: &[Check], time: &dyn Fn(usize) -> String) -> String {
    let mut t = Table::new(&[
        "Check",
        "Limit",
        "Source of the limit",
        "Compared value",
        "Elements checked",
        "Worst value",
        "At",
        "Violations",
    ]);
    for c in checks {
        let worst = c.worst.as_ref();
        let unit = if c.unit.is_empty() { String::new() } else { format!(" {}", c.unit) };
        t.rows.push(vec![
            c.title.clone(),
            c.limit_text(),
            c.source.clone(),
            c.basis.into(),
            c.checked.to_string(),
            worst.map_or_else(|| "-".into(), |w| format!("{}{unit}", fmt_trim(w.1, 3))),
            worst.map_or_else(|| "-".into(), |w| w.2.map_or_else(|| w.0.clone(), |p| format!("{}, {}", w.0, time(p)))),
            c.violations.as_ref().map_or_else(|_| "not evaluated".into(), |v| v.len().to_string()),
        ]);
    }
    let mut out = t.markdown() + "\n";
    for c in checks {
        match &c.violations {
            Ok(v) if !v.is_empty() => {
                let _ = writeln!(out, "- {}: {}", c.title, names(v));
            }
            Err(why) => {
                let _ = writeln!(out, "- {}: not evaluated. {why}", c.title);
            }
            _ => {}
        }
    }
    out
}

/// Statistics with element and time.
pub(super) fn statistics_markdown(stats: &[Statistic], time: &dyn Fn(usize) -> String) -> String {
    let mut t = Table::new(&["Statistic", "Value", "Unit", "Element", "Time"]);
    for s in stats {
        let e = s.value.as_ref();
        t.rows.push(vec![
            s.name.into(),
            e.map_or_else(|| ABSENT.into(), |e| fmt_trim(e.value, 3)),
            s.unit.clone(),
            e.map_or_else(|| "-".into(), |e| e.element.clone()),
            e.map_or_else(|| "-".into(), |e| time(e.period)),
        ]);
    }
    t.markdown()
}

/// Limits in force and the materials the design basis assigns, with their origin.
pub(super) fn standards_markdown(design: &DesignSettings, water: bool) -> String {
    let mut out =
        format!("## Design limits\n\nStandard selected in the project: {}.\n\n", design.standard.display_name());
    let mut t = Table::new(&["Criterion", "Value", "Unit", "Source"]);
    for (c, r) in design.table().into_iter().filter(|(c, _)| c.is_water_supply() == water) {
        t.rows.push(vec![
            c.display_name().into(),
            r.value.map_or_else(|| "not set, ask the engineer".into(), |v| fmt_trim(v, 4)),
            c.unit().into(),
            r.source.to_string(),
        ]);
    }
    out += &t.markdown();
    out += "\nA \"Preset\" is a customary starting value without a verified clause. Do not cite a clause for \
        it.\n\n## Materials of the design basis\n\n";
    let mut t = Table::new(&[
        "Up to diameter [mm]",
        "Material",
        if water { "Hazen-Williams C [-]" } else { "Manning n [s/m^(1/3)]" },
    ]);
    let mut row = |up_to: f64, label: &str, k: f64| {
        let up_to = if up_to < 1e6 { fmt_trim(up_to, 1) } else { "any".into() };
        t.rows.push(vec![up_to, label.to_owned(), fmt_trim(k, 5)]);
    };
    if water {
        design.main_materials.iter().for_each(|m| row(m.up_to_mm, &m.label, m.hazen_williams));
    } else {
        design.sewer_materials.iter().for_each(|m| row(m.up_to_mm, &m.label, m.manning_n));
    }
    out + &t.markdown()
}

/// Bill with costs only where the project has unit rates.
pub(super) fn quantities_markdown(q: &BillOfQuantities) -> String {
    let mut out = String::from("## Bill of quantities\n\n");
    if q.lines.is_empty() {
        return out + "The model contains nothing to count.\n";
    }
    let mut t = Table::new(&["No", "Work item", "Type", "Size", "Quantity", "Unit"]);
    t.head.extend([format!("Unit rate [{}]", q.currency), format!("Amount [{}]", q.currency)]);
    let money = |v: Option<f64>| v.map_or_else(|| "not priced".to_owned(), |v| format!("{v:.2}"));
    for (i, l) in q.lines.iter().enumerate() {
        t.rows.push(vec![
            (i + 1).to_string(),
            l.item.display_name().into(),
            l.spec.clone(),
            l.size.clone(),
            format!("{:.2}", l.quantity),
            l.item.unit().into(),
            money(l.rate),
            money(l.amount()),
        ]);
    }
    out += &t.markdown();
    out.push('\n');
    if q.is_priced() {
        let of = if q.unpriced() > 0 { " of the priced items only" } else { "" };
        let _ = writeln!(out, "- Subtotal{of}: {:.2} {}", q.subtotal(), q.currency);
        let _ =
            writeln!(out, "- Contingency {} %: {:.2} {}", fmt_trim(q.contingency_pct, 2), q.contingency(), q.currency);
        let _ = writeln!(out, "- VAT {} %: {:.2} {}", fmt_trim(q.vat_pct, 2), q.vat(), q.currency);
        let _ = writeln!(out, "- Total{of}: {:.2} {}", q.total(), q.currency);
        q.remarks().iter().for_each(|r| out += &format!("- {r}\n"));
    } else {
        out += "- The project has no unit rates for these items, so there are no costs. Ask the engineer for prices.\n";
        q.notes.iter().for_each(|r| out += &format!("- {r}\n"));
    }
    out
}

/// Adds an entry for every statistic: value, unit, element, time.
pub(super) fn statistics_json(stats: &[Statistic], time: &dyn Fn(usize) -> String) -> Value {
    let rows = stats.iter().map(|s| {
        json!({
            "statistic": s.name,
            "unit": s.unit,
            "value": s.value.as_ref().map(|e| round(e.value)),
            "element": s.value.as_ref().map(|e| e.element.clone()),
            "time": s.value.as_ref().map(|e| time(e.period)),
        })
    });
    Value::Array(rows.collect())
}

pub(super) fn violations_json(checks: &[Check], into: &mut Map<String, Value>) {
    for c in checks {
        into.insert(c.key.into(), json!(c.violations.as_ref().ok()));
    }
}

/// Limit without a value or clause of its own, for conditions the design basis does not list.
pub(super) fn with_source(value: f64, source: Source) -> Resolved {
    Resolved { value: Some(value), source }
}

pub(super) fn limit(design: &DesignSettings, c: Criterion) -> (Resolved, &'static str) {
    (design.resolve(c), c.unit())
}
