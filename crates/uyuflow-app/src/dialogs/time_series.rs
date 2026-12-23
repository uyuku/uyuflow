//! Time series of a SWMM project: rain, inflows, water levels and pump or gate settings over time.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use egui::{Align, Align2, Context, Id, Layout, Ui};
use egui_extras::{Column, TableBuilder};
use openbridge_egui::{Button, Dialog, DialogAction, Icon, Severity, message, metrics_of, palette, segmented, semibold};
use uyuflow_core::epanet::inp::format_time;
use uyuflow_core::swmm::model::{RainGage, RainSource, SwmmModel, TimeSeries, TimeSeriesEntry};
use uyuflow_core::util::{fmt_num, fmt_trim};

use super::DialogView;
use super::book::{Book, empty, visible_height};
use super::curves::plot;
use super::dates::{self, Date};
use super::items::Item;
use super::table;
use crate::document::Model;
use crate::fields;
use crate::properties::form::{ANY, Form, note, typed_time};
use crate::state::State;

#[derive(Debug, Clone, PartialEq, Default)]
struct Body {
    entries: Vec<TimeSeriesEntry>,
    file: Option<String>,
}

fn read(model: &Model) -> Vec<(String, Body)> {
    let Model::Swmm(m) = model else { return Vec::new() };
    m.time_series.iter().map(|t| (t.id.clone(), Body { entries: t.entries.clone(), file: t.file.clone() })).collect()
}

fn write(m: &mut SwmmModel, list: Vec<(String, Body)>) {
    m.time_series = list.into_iter().map(|(id, b)| TimeSeries { id, entries: b.entries, file: b.file }).collect();
}

/// Time of an entry in seconds: `H:MM[:SS]` or decimal hours.
fn time_of(text: &str) -> Option<i64> {
    typed_time(text).ok()
}

/// Seconds of every entry, since the start of the simulation or, with dates, since 1970. An entry without a date belongs
/// to the last one before it. `None` for text that is no time.
fn moments(entries: &[TimeSeriesEntry]) -> Vec<Option<i64>> {
    let mut day = 0;
    let moment = |e: &TimeSeriesEntry| {
        if let Some(d) = &e.date {
            day = Date::from_file(d)?.number();
        }
        Some(day * 86_400 + time_of(&e.time)?)
    };
    entries.iter().map(moment).collect()
}

/// The same moments with dates, or as hours since `start`. `None` when a time is not readable or before the start.
fn restated(entries: &[TimeSeriesEntry], start: i64, dated: bool) -> Option<Vec<TimeSeriesEntry>> {
    let has_dates = entries.iter().any(|e| e.date.is_some());
    let mut last = None;
    let entry = |(e, at): (&TimeSeriesEntry, Option<i64>)| {
        let at = if has_dates { at? } else { at? + start };
        if !dated {
            return (at >= start).then(|| TimeSeriesEntry::new(format_time(at - start), e.value));
        }
        let day = at.div_euclid(86_400);
        let date = (last.replace(day) != Some(day)).then(|| Date::from_number(day).to_file());
        Some(TimeSeriesEntry { date, time: format_time(at.rem_euclid(86_400)), value: e.value })
    };
    entries.iter().zip(moments(entries)).map(entry).collect()
}

/// Start of the simulation in seconds.
fn start_of(m: &SwmmModel) -> Option<i64> {
    moment(&m.options.start_date, &m.options.start_time)
}

fn moment(date: &str, time: &str) -> Option<i64> {
    Some(Date::from_file(date)?.number() * 86_400 + dates::seconds(time).unwrap_or(0))
}

/// What the values are, from the first rain gage that uses the series.
fn quantity(m: &SwmmModel, origin: Option<&str>) -> Option<String> {
    let used = |g: &&RainGage| matches!((&g.source, origin), (RainSource::TimeSeries(t), Some(o)) if t.eq_ignore_ascii_case(o));
    let depth = if m.is_si() { "mm" } else { "in" };
    Some(match m.rain_gages.iter().find(used)?.format.as_str() {
        "VOLUME" => format!("Rain in each interval, {depth}"),
        "CUMULATIVE" => format!("Rain since the start, {depth}"),
        _ => format!("Rain intensity, {depth}/h"),
    })
}

/// Why the engine would refuse the series.
fn fatal(b: &Body) -> Option<String> {
    if let Some(file) = &b.file {
        return file.trim().is_empty().then(|| "Choose the file with the values.".into());
    }
    if b.entries.is_empty() {
        return Some("The time series has no values.".into());
    }
    let at = moments(&b.entries);
    if let Some(i) = at.iter().position(Option::is_none) {
        return Some(format!("The time in row {} is not readable.", i + 1));
    }
    let i = at.windows(2).position(|w| w[1] <= w[0])?;
    Some(format!("The times have to rise. Row {} is not later than row {}.", i + 2, i + 1))
}

/// Shortest time between two values.
fn spacing(entries: &[TimeSeriesEntry]) -> Option<i64> {
    let at = moments(entries);
    at.windows(2).filter_map(|w| Some(w[1]? - w[0]?)).filter(|d| *d > 0).min()
}

/// What is worked out from the values once per change. Records of many years have a hundred thousand rows.
struct Check {
    fatal: Option<String>,
    spacing: Option<i64>,
    /// First and last moment when there are dates.
    ends: Option<(i64, i64)>,
    start: Option<Date>,
    /// Hours since the start and values.
    points: Vec<[f64; 2]>,
}

impl Check {
    fn of(b: &Body) -> Self {
        let at = moments(&b.entries);
        let start = b.entries.iter().find_map(|e| e.date.as_deref()).and_then(Date::from_file);
        let zero = start.map_or(0, |d| d.number() * 86_400);
        let hours = |t: i64| (t - zero) as f64 / 3600.0;
        let points = at.iter().zip(&b.entries).filter_map(|(t, e)| Some([hours((*t)?), e.value])).collect();
        let ends = at.first().copied().flatten().zip(at.last().copied().flatten()).filter(|_| start.is_some());
        Self { fatal: fatal(b), spacing: spacing(&b.entries), ends, start, points: thinned(points) }
    }
}

/// Keeps the lowest and highest of neighbouring points, which looks the same.
fn thinned(points: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    const GROUPS: usize = 1500;
    if points.len() <= 2 * GROUPS {
        return points;
    }
    let pick = |group: &[[f64; 2]]| {
        let low = group.iter().copied().min_by(|a, b| a[1].total_cmp(&b[1]));
        let high = group.iter().copied().max_by(|a, b| a[1].total_cmp(&b[1]));
        let (low, high) = (low.unwrap_or_default(), high.unwrap_or_default());
        if low[0] <= high[0] { [low, high] } else { [high, low] }
    };
    points.chunks(points.len().div_ceil(GROUPS)).flat_map(pick).collect()
}

fn fingerprint(b: &Body) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    b.file.hash(&mut h);
    b.entries.iter().for_each(|e| (&e.date, &e.time, e.value.to_bits()).hash(&mut h));
    h.finish()
}

#[derive(Default)]
struct Checks(HashMap<u64, Rc<Check>>);

impl Checks {
    fn of(&mut self, b: &Body) -> Rc<Check> {
        if self.0.len() > 500 {
            self.0.clear();
        }
        self.0.entry(fingerprint(b)).or_insert_with(|| Rc::new(Check::of(b))).clone()
    }
}

/// How the recording interval of a rain gage fits to the values.
fn interval_remark(g: &RainGage, spacing: Option<i64>) -> Option<String> {
    let (interval, spacing) = (time_of(&g.interval)?, spacing?);
    let (gage, values) = (format_time(interval), format_time(spacing));
    match interval.cmp(&spacing) {
        Ordering::Equal => None,
        Ordering::Greater => Some(format!(
            "Rain gage {} records every {gage}, but there are values only {values} apart. The simulation does not start until its recording interval is {values}.",
            g.id
        )),
        Ordering::Less => Some(format!(
            "Rain gage {} records every {gage}, but the values are at least {values} apart. SWMM lets it rain for {gage} after each value and then stop.",
            g.id
        )),
    }
}

/// The engine does not look at a gage that no subcatchment uses.
fn gives_rain(m: &SwmmModel, g: &RainGage) -> bool {
    m.subcatchments.iter().any(|s| s.rain_gage.eq_ignore_ascii_case(&g.id))
}

/// The same for a rain gage of the project.
pub fn gage_remark(m: &SwmmModel, g: &RainGage) -> Option<String> {
    if !gives_rain(m, g) {
        return None;
    }
    let RainSource::TimeSeries(id) = &g.source else { return None };
    let series = m.time_series.iter().find(|t| t.id.eq_ignore_ascii_case(id)).filter(|t| t.file.is_none())?;
    interval_remark(g, spacing(&series.entries))
}

/// What does not fit to the rain gages that use the series, or to the simulated time.
fn remarks(m: &SwmmModel, origin: Option<&str>, owners: &[String], b: &Body, check: &Check) -> Vec<String> {
    let mut out = Vec::new();
    let is_rain = |o: &String| m.rain_gages.iter().any(|g| gives_rain(m, g) && *o == format!("rain gage {}", g.id));
    if let (Some(gage), Some(other)) = (owners.iter().find(|o| is_rain(o)), owners.iter().find(|o| !o.starts_with("rain gage"))) {
        out.push(format!("This is the rain of {gage}, and also used by {other}. SWMM does not start then. Give one of them a copy."));
    }
    if b.file.is_some() {
        return out;
    }
    let uses = |g: &&RainGage| matches!((&g.source, origin), (RainSource::TimeSeries(t), Some(id)) if t.eq_ignore_ascii_case(id));
    out.extend(m.rain_gages.iter().filter(uses).filter(|g| gives_rain(m, g)).filter_map(|g| interval_remark(g, check.spacing)));
    let o = &m.options;
    if let (Some(start), Some(end)) = (start_of(m), moment(&o.end_date, &o.end_time))
        && let Some((first, last)) = check.ends
        && (last < start || first > end)
    {
        let shown = |d: &str| dates::shown_date(d);
        out.push(format!("All values are outside the simulated time, {} to {}.", shown(&o.start_date), shown(&o.end_date)));
    }
    out
}

/// Rows with a time and a value, or a date, a time and a value. A first line with headings is skipped.
fn pasted(text: &str) -> Result<Vec<TimeSeriesEntry>, String> {
    let mut out = Vec::new();
    for (i, row) in table::cells(text).into_iter().enumerate() {
        // Spreadsheets put the date and the time into one cell.
        let words: Vec<&str> = row.iter().flat_map(|c| c.split_whitespace()).collect();
        let entry = match words[..] {
            [time, value] => typed_time(time).ok().zip(fields::parse_typed(value)).map(|(t, v)| (None, t, v)),
            [date, time, value] => {
                let date = dates::typed_date(date).ok();
                date.zip(typed_time(time).ok()).zip(fields::parse_typed(value)).map(|((d, t), v)| (Some(d), t, v))
            }
            _ => None,
        };
        match entry {
            Some((date, t, value)) => out.push(TimeSeriesEntry { date: date.map(Date::to_file), time: format_time(t), value }),
            None if i == 0 && words.last().is_none_or(|w| fields::parse_typed(w).is_none()) => {}
            None => return Err(format!("Line {} of the copied text is not a time and a value: {}", i + 1, row.join(" "))),
        }
    }
    if out.is_empty() { Err("The clipboard holds no times and values".into()) } else { Ok(out) }
}

/// Rows as they can be pasted into a spreadsheet and back.
fn as_text(entries: &[TimeSeriesEntry]) -> String {
    let row = |e: &TimeSeriesEntry| {
        let date = e.date.as_deref().map(|d| dates::shown_date(d) + "\t").unwrap_or_default();
        format!("{date}{}\t{}\n", e.time, fmt_num(e.value))
    };
    entries.iter().map(row).collect()
}

/// Input of the row at the end.
#[derive(Default)]
struct NewRow {
    time: Option<i64>,
    value: Option<f64>,
    focus: bool,
}

pub struct SeriesBook {
    book: Book<Body>,
    checks: Checks,
    outcome: Option<Result<usize, String>>,
    new: NewRow,
}

fn chosen_file() -> Id {
    Id::unique("time series file")
}

impl SeriesBook {
    pub fn new(s: &State) -> Self {
        Self { book: Book::new(Item::Series, read(s.doc.model()), s.doc.revision()), checks: Checks::default(), outcome: None, new: NewRow::default() }
    }

    fn blocked(&mut self) -> Option<String> {
        self.book.edited().find_map(|n| self.checks.of(&n.body).fatal.as_ref().map(|why| format!("Time series {}: {why}", n.id)))
    }

    fn editor(&mut self, ui: &mut Ui, s: &mut State, model: &Model, m: &SwmmModel, height: f32) {
        let mut f = Form::default();
        self.book.name_row(ui, &mut f, model);
        let owners = self.book.owners(model).to_vec();
        let Some(n) = self.book.current() else {
            return empty(ui, Item::Series, "Rain gages, inflows, outfalls and control rules use time series.");
        };
        let (id, origin, b) = (n.id.clone(), n.origin.clone(), &mut n.body);
        let mut external = b.file.is_some();
        f.row(ui, "Values", |ui| segmented(ui, &mut external, &[(false, "In the project"), (true, "In a file")]));
        if external != b.file.is_some() {
            b.file = external.then(String::new);
        }
        if !owners.is_empty() {
            ui.add(egui::Label::new(egui::RichText::new(format!("Used by {}", owners.join(", "))).small()).truncate());
        }
        ui.add_space(4.0);
        if let Some(file) = &mut b.file {
            f.text(ui, "File", file, "path of the file");
            if ui.add(Button::flat("Choose a file…")).clicked() {
                s.ask_open("Time series file", &[("Time series", &["dat", "txt", "csv"])], |s, path| {
                    s.ctx.data_mut(|d| d.insert_temp(chosen_file(), path.display().to_string()));
                });
            }
            note(ui, "Each line of the file has a date (month/day/year), a time and a value, separated by spaces. The date may be left out.");
            if !b.entries.is_empty() {
                note(ui, format!("The {} values in the project are not used, and are lost when you save.", b.entries.len()));
            }
        } else {
            let room = (height - 186.0).max(240.0);
            let was_dated = b.entries.iter().any(|e| e.date.is_some());
            let mut dated = was_dated;
            if let Some(start) = start_of(m).filter(|_| !b.entries.is_empty()) {
                f.help("The first date and time of the simulation is the start. Changing this keeps every value at the same moment.");
                f.row(ui, "Times", |ui| segmented(ui, &mut dated, &[(false, "Since the start"), (true, "With dates")]));
                if dated != was_dated {
                    match restated(&b.entries, start, dated) {
                        Some(new) => (b.entries, self.outcome) = (new, None),
                        None => {
                            let why = "Some values are before the start of the simulation, or have a time that is not readable, so they need their dates";
                            (dated, self.outcome) = (was_dated, Some(Err(why.into())));
                        }
                    }
                }
            }
            ui.horizontal_top(|ui| {
                let width = if dated { 330.0 } else { 260.0_f32 };
                ui.allocate_ui(egui::vec2(width.min(ui.available_width() * 0.55), room), |ui| {
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            table::paste_button(ui, "a column of times and a column of values, or dates, times and values");
                            table::copy_button(ui, || as_text(&b.entries));
                        });
                        if rows(ui, &id, b, dated, &mut self.new, room - 76.0) {
                            self.outcome = None;
                        }
                    });
                });
                let rain = quantity(m, origin.as_deref());
                let check = self.checks.of(b);
                ui.vertical(|ui| chart(ui, &check, rain, room - 40.0));
            });
        }
        match &self.outcome {
            Some(Ok(1)) => _ = note(ui, "1 row was pasted."),
            Some(Ok(rows)) => _ = note(ui, format!("{rows} rows were pasted.")),
            Some(Err(why)) => _ = message(ui, Severity::Caution, format!("Nothing was changed. {why}.")),
            None => {}
        }
        let check = self.checks.of(b);
        match &check.fatal {
            Some(why) => _ = message(ui, Severity::Warning, why.as_str()),
            None => remarks(m, origin.as_deref(), &owners, b, &check).into_iter().for_each(|r| _ = message(ui, Severity::Caution, r)),
        }
    }
}

/// Table of the values with a row for the next one at the end. Returns whether something changed.
fn rows(ui: &mut Ui, id: &str, b: &mut Body, dated: bool, new: &mut NewRow, height: f32) -> bool {
    let row = metrics_of(ui.ctx()).control + 4.0;
    let neutral = palette(ui.ctx()).element_neutral;
    let count = b.entries.len();
    let (mut changed, mut remove) = (false, None);
    let mut builder = TableBuilder::new(ui)
        .id_salt(("series", id))
        .striped(true)
        .max_scroll_height(height)
        .min_scrolled_height(height.min(200.0))
        .auto_shrink([false, true])
        .cell_layout(Layout::left_to_right(Align::Center))
        .column(Column::exact(38.0));
    if dated {
        builder = builder.column(Column::remainder().at_least(92.0));
    }
    let header = |h: &mut egui_extras::TableRow<'_, '_>, text: &str| {
        h.col(|ui| _ = ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(semibold(text))));
    };
    // The engine continues with the last date when an entry has none.
    let last_date = |entries: &[TimeSeriesEntry], i: usize| entries[..i].iter().rev().find_map(|e| e.date.clone());
    builder
        .columns(Column::remainder().at_least(64.0), 2)
        .column(Column::exact(34.0))
        .header(row, |mut h| {
            h.col(|_| {});
            if dated {
                header(&mut h, "Date");
            }
            header(&mut h, "Time");
            header(&mut h, "Value");
            h.col(|_| {});
        })
        .body(|body| {
            body.rows(row, count + 1, |mut r| {
                let i = r.index();
                if i == count {
                    r.col(|_| {});
                    if dated {
                        r.col(|_| {});
                    }
                    r.col(|ui| {
                        if std::mem::take(&mut new.focus) {
                            let field = ui.make_persistent_id("new time").with("field");
                            ui.memory_mut(|m| m.request_focus(field));
                        }
                        fields::name_next(ui, "Time, new row");
                        let shown = new.time.map(format_time).unwrap_or_default();
                        let parse = |t: &str| if t.trim().is_empty() { Ok(None) } else { typed_time(t).map(Some) };
                        if let Some(t) = fields::parsed(ui, "new time", &shown, "add", "", Align2::RIGHT_CENTER, parse) {
                            new.time = t;
                        }
                    });
                    r.col(|ui| {
                        fields::name_next(ui, "Value, new row");
                        fields::optional(ui, "new value", &mut new.value, "", "", ANY);
                    });
                    r.col(|_| {});
                    return;
                }
                r.col(|ui| _ = ui.colored_label(neutral, (i + 1).to_string()));
                if dated {
                    r.col(|ui| {
                        fields::name_next(ui, &format!("Date, row {}", i + 1));
                        let shown = b.entries[i].date.as_deref().map(dates::shown_date).unwrap_or_default();
                        let hint = last_date(&b.entries, i).map(|d| dates::shown_date(&d)).unwrap_or_default();
                        let parse = |t: &str| if t.trim().is_empty() { Ok(None) } else { dates::typed_date(t).map(|d| Some(d.to_file())) };
                        if let Some(d) = fields::parsed(ui, (i, "date"), &shown, &hint, "", Align2::RIGHT_CENTER, parse) && d != b.entries[i].date {
                            b.entries[i].date = d;
                            changed = true;
                        }
                    });
                }
                let e = &mut b.entries[i];
                r.col(|ui| {
                    fields::name_next(ui, &format!("Time, row {}", i + 1));
                    let old = time_of(&e.time);
                    let shown = old.map_or_else(|| e.time.clone(), format_time);
                    if let Some(t) = fields::parsed(ui, (i, "time"), &shown, "", "", Align2::RIGHT_CENTER, typed_time) && Some(t) != old {
                        e.time = format_time(t);
                        changed = true;
                    }
                });
                r.col(|ui| {
                    fields::name_next(ui, &format!("Value, row {}", i + 1));
                    changed |= fields::number(ui, (i, "value"), &mut e.value, "", ANY);
                });
                r.col(|ui| {
                    if ui.add(Button::icon_only(Icon::DELETE, format!("Remove row {}", i + 1))).clicked() {
                        remove = Some(i);
                    }
                });
            });
        });
    if let Some(i) = remove {
        b.entries.remove(i);
        changed = true;
    }
    if let (Some(t), Some(value)) = (new.time, new.value) {
        b.entries.push(TimeSeriesEntry::new(format_time(t), value));
        *new = NewRow { focus: true, ..NewRow::default() };
        changed = true;
    }
    changed
}

/// Values over the hours since the first date, or since the start of the simulation. Rain stays the same until the next value.
fn chart(ui: &mut Ui, check: &Check, rain: Option<String>, height: f32) {
    let points = &check.points;
    let line = if rain.is_some() {
        let corner = points.windows(2).flat_map(|w| [w[0], [w[1][0], w[0][1]]]);
        corner.chain(points.last().copied()).collect()
    } else {
        points.clone()
    };
    let axes = [check.start.map_or("Hours since the start".to_owned(), |d| format!("Hours since {d}")), rain.unwrap_or_else(|| "Value".to_owned())];
    // Marks on thousands of values would only hide the line.
    let marks = if points.len() <= 200 { points.as_slice() } else { &[] };
    plot(ui, &axes, &line, marks, height, |v| format!("{} h\n{}", fmt_trim(v[0], 2), fmt_trim(v[1], 3)));
}

impl DialogView for SeriesBook {
    fn name(&self) -> &'static str {
        "Time series"
    }

    fn show(&mut self, ctx: &Context, s: &mut State) -> bool {
        let model = s.doc.model().clone();
        // A project of the other engine was opened.
        let Model::Swmm(m) = &model else { return false };
        self.book.sync(s, || read(&model), Body::default);
        if let Some(path) = ctx.data_mut(|d| d.remove_temp::<String>(chosen_file())) && let Some(n) = self.book.current() {
            n.body.file = Some(path);
        }
        if let Some(text) = table::take_paste(ctx) && let Some(n) = self.book.current().filter(|n| n.body.file.is_none()) {
            self.outcome = Some(pasted(&text).map(|rows| {
                n.body.entries = rows;
                n.body.entries.len()
            }));
        }
        let blocked = self.blocked();
        let can = self.book.draft.can_apply() && blocked.is_none();
        let action = Dialog::new(self.name(), Icon::TIME_SERIES, [860.0, 600.0]).accept("Apply", can).show(ctx, |ui| {
            self.book.draft.notice(ui);
            // The editor says it for the open series.
            let open = self.book.current().map(|n| format!("Time series {}: ", n.id)).unwrap_or_default();
            if let Some(why) = blocked.filter(|why| !why.starts_with(&open)) {
                message(ui, Severity::Warning, why);
                ui.add_space(4.0);
            }
            let height = visible_height(ui);
            ui.horizontal_top(|ui| {
                let side = 220.0_f32.min(ui.available_width() * 0.35);
                ui.allocate_ui(egui::vec2(side, height), |ui| {
                    ui.vertical(|ui| {
                        let detail = |b: &Body| match (&b.file, b.entries.len()) {
                            (Some(_), _) => "file".to_owned(),
                            (_, 1) => "1 value".into(),
                            (_, n) => format!("{n} values"),
                        };
                        self.book.list(ui, &model, height, Body::default, detail, |b| self.checks.of(b).fatal.is_some());
                    });
                });
                ui.add_space(metrics_of(ui.ctx()).row / 4.0);
                ui.vertical(|ui| self.editor(ui, s, &model, m, height));
            });
        });
        if action == DialogAction::Accept {
            self.book.apply_swmm(s, "Edit time series", write);
        }
        action == DialogAction::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uyuflow_core::swmm::model::Subcatchment;

    fn body(rows: &[(Option<&str>, &str, f64)]) -> Body {
        let entry = |(d, t, v): &(Option<&str>, &str, f64)| TimeSeriesEntry { date: d.map(String::from), time: (*t).into(), value: *v };
        Body { entries: rows.iter().map(entry).collect(), file: None }
    }

    #[test]
    fn times_have_to_rise_across_days() {
        let b = body(&[(Some("01/31/2026"), "23:00", 1.0), (None, "23:30", 2.0), (Some("02/01/2026"), "0:15", 0.0)]);
        assert_eq!((fatal(&b), spacing(&b.entries)), (None, Some(1800)));
        assert!(fatal(&body(&[(None, "0:15", 1.0), (None, "0.25", 2.0)])).unwrap().contains("Row 2"), "decimal hours");
        assert!(fatal(&body(&[(None, "0:15", 1.0), (None, "later", 2.0)])).unwrap().contains("row 2"));
        assert!(fatal(&Body::default()).is_some());
        assert!(fatal(&Body { file: Some(" ".into()), ..Body::default() }).is_some());
        assert_eq!(fatal(&body(&[(None, "23:00", 1.0), (None, "25:00", 2.0)])), None, "more than a day");
    }

    #[test]
    fn long_records_keep_their_peaks() {
        let points: Vec<[f64; 2]> = (0..100_000).map(|i| [f64::from(i), if i == 77_777 { 90.0 } else { f64::from(i % 7) }]).collect();
        let few = thinned(points.clone());
        assert!(few.len() <= 3000 && few.contains(&[77_777.0, 90.0]));
        assert!(few.windows(2).all(|w| w[0][0] <= w[1][0]), "in order of time");
        assert_eq!(thinned(points[..100].to_vec()).len(), 100);
    }

    #[test]
    fn dates_can_be_added_and_removed() {
        let start = moment("01/31/2026", "06:00:00").unwrap();
        let plain = body(&[(None, "0:00", 1.0), (None, "17:30", 2.0), (None, "18:00", 3.0), (None, "19:00", 4.0)]).entries;
        let dated = restated(&plain, start, true).unwrap();
        let wanted = [(Some("01/31/2026"), "6:00", 1.0), (None, "23:30", 2.0), (Some("02/01/2026"), "0:00", 3.0), (None, "1:00", 4.0)];
        assert_eq!(dated, body(&wanted).entries);
        assert_eq!(restated(&dated, start, false), Some(plain));
        assert_eq!(restated(&dated, start + 60, false), None, "a value before the start");
    }

    #[test]
    fn copied_rows_come_back() {
        let rows = pasted("Date\tRain\n2026-01-31 23:00\t1,5\n2026-02-01 00:15:00\t0").unwrap();
        assert_eq!(rows, body(&[(Some("01/31/2026"), "23:00", 1.5), (Some("02/01/2026"), "0:15", 0.0)]).entries);
        assert_eq!(pasted(&as_text(&rows)), Ok(rows));
        assert_eq!(pasted("0:00 5\n0:15 18"), Ok(body(&[(None, "0:00", 5.0), (None, "0:15", 18.0)]).entries));
        assert!(pasted("0:00 5\nsoon 18").unwrap_err().contains("Line 2"));
        assert!(pasted("").is_err());
    }

    #[test]
    fn gages_have_to_fit() {
        let found = |m: &SwmmModel, origin: Option<&str>, owners: &[String], b: &Body| remarks(m, origin, owners, b, &Check::of(b));
        let mut m = SwmmModel::default();
        m.ensure_rain_gage();
        let id = m.time_series[0].id.clone();
        let b = Body { entries: m.time_series[0].entries.clone(), file: None };
        m.rain_gages[0].interval = "1:00".into();
        assert!(found(&m, Some(&id), &[], &b).is_empty(), "nothing uses the gage");
        let mut area = Subcatchment::new("S", true, m.options.infiltration);
        area.rain_gage = m.rain_gages[0].id.clone();
        m.subcatchments.push(area);
        let both = [format!("rain gage {}", m.rain_gages[0].id), "control rules".to_owned()];
        assert!(found(&m, Some(&id), &both, &b)[0].contains("control rules"));
        m.rain_gages[0].interval = "1:00".into();
        assert!(found(&m, Some(&id), &[], &b)[0].contains("does not start"));
        m.rain_gages[0].interval = "0:05".into();
        assert!(found(&m, Some(&id), &[], &b)[0].contains("then stop"));
        assert!(found(&m, Some("OTHER"), &[], &b).is_empty());
        (m.options.start_date, m.options.end_date) = ("01/01/2026".into(), "01/02/2026".into());
        assert!(found(&m, None, &[], &body(&[(Some("03/01/2026"), "0:00", 1.0)]))[0].contains("outside"));
    }
}
