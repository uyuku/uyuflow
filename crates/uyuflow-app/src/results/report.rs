//! Text report of the last run, with problems first.

use egui::{Color32, FontId, Popup, ScrollArea, TextFormat, TextStyle, Ui, text::LayoutJob};
use openbridge_egui::{Button, Icon, Severity, message, palette, search_field, tag};

use super::balance::{Balance, from_report, verdict};
use super::plot::fixed;
use crate::command::Command;
use crate::document::Results;
use crate::state::State;

#[derive(Default)]
pub struct ReportView {
    search: String,
    /// Line that the search jumps to next.
    jump: Option<usize>,
    text: String,
    /// Bytes of each line of the text.
    lines: Vec<std::ops::Range<usize>>,
    headings: Vec<(usize, String)>,
    balances: Vec<Balance>,
}

impl ReportView {
    pub fn show(&mut self, ui: &mut Ui, s: &mut State) {
        let issues: Vec<String> = s.doc.issues.iter().map(ToString::to_string).collect();
        let error = s.run_error.as_ref().map(ToString::to_string);
        let warnings = s.doc.results().map(Results::warnings).unwrap_or_default().to_vec();
        self.read(match &s.run_error {
            Some(e) => &e.report,
            None => s.doc.results().map(Results::report).unwrap_or_default(),
        });
        let (mut find_next, mut go) = (false, None);
        ui.horizontal(|ui| {
            ui.scope(|ui| {
                ui.set_max_width(260.0);
                let r = search_field(ui, &mut self.search, "Find in report");
                find_next = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            });
            find_next |= ui.add_enabled(!self.search.is_empty(), Button::icon_only(Icon::CHEVRON_DOWN, "Next match")).clicked();
            let r = ui.add_enabled(!self.headings.is_empty(), Button::flat("Go to").trailing(Icon::CHEVRON_DOWN));
            Popup::menu(&r).show(|ui| {
                ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                    for (at, name) in &self.headings {
                        if ui.button(name).clicked() {
                            go = Some(*at);
                        }
                    }
                });
            });
            if ui.add_enabled(!self.text.is_empty(), Button::flat("Copy").icon(Icon::CONTENT_COPY)).clicked() {
                ui.ctx().copy_text(self.text.clone());
            }
            if ui.add_enabled(Command::ExportReport.is_enabled(s), Button::flat("Save").icon(Icon::SAVE)).clicked() {
                s.send(Command::ExportReport);
            }
        });
        let lines = |i: usize| &self.text[self.lines[i].clone()];
        let count = self.lines.len();
        let needle = self.search.trim().to_lowercase();
        let matches = |l: &str| !needle.is_empty() && l.to_lowercase().contains(&needle);
        if find_next {
            let from = self.jump.map_or(0, |j| j + 1);
            let hit = |range: std::ops::Range<usize>| range.into_iter().find(|i| matches(lines(*i)));
            self.jump = hit(from.min(count)..count).or_else(|| hit(0..count));
        }
        if go.is_some() {
            self.jump = go;
        }
        let p = palette(ui.ctx());
        let font = TextStyle::Monospace.resolve(ui.style());
        let height = ui.fonts_mut(|f| f.row_height(&font));
        ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
            if error.is_none() && self.balances.iter().any(|b| b.error.is_some()) {
                ui.horizontal(|ui| {
                    ui.label("Not accounted for:");
                    for b in &self.balances {
                        if let Some(e) = b.error {
                            let text = format!("{} {} %", b.title.trim_end_matches(" balance"), fixed(e, 2));
                            tag(ui, verdict(e), &text).on_hover_text("Up to 1 % is normal; above 10 % do not use the results.");
                        }
                    }
                });
            }
            if let Some(e) = &error {
                message(ui, Severity::Alarm, e.as_str());
            }
            for w in &warnings {
                message(ui, Severity::Caution, w.as_str());
            }
            for i in &issues {
                message(ui, Severity::Warning, i.as_str());
            }
            if count == 0 && error.is_none() && issues.is_empty() {
                ui.label("Run the simulation to see its report.");
            }
            ui.spacing_mut().item_spacing.y = 0.0;
            // Reports of large networks have many thousands of lines, so only visible ones are laid out.
            let top = ui.cursor().top();
            let clip = ui.clip_rect();
            let first = (((clip.top() - top) / height).floor().max(0.0) as usize).min(count);
            let last = (((clip.bottom() - top) / height).ceil().max(0.0) as usize).min(count);
            ui.add_space(first as f32 * height);
            for i in first..last {
                let l = lines(i);
                let marked = matches(l);
                let current = self.jump == Some(i);
                let fill = if current { p.caution } else if marked { p.amplified.background.0[0] } else { Color32::TRANSPARENT };
                let color = if current { p.on_caution } else { p.element_active };
                line(ui, l, &font, color, fill);
            }
            ui.add_space((count - last) as f32 * height);
            if let Some(j) = self.jump.filter(|_| find_next || go.is_some()) {
                let y = top + j as f32 * height;
                let x = ui.clip_rect().left();
                let target = egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(10.0, height));
                ui.scroll_to_rect(target, Some(if go.is_some() { egui::Align::Min } else { egui::Align::Center }));
            }
        });
    }

    fn read(&mut self, report: &str) {
        if self.text == report {
            return;
        }
        self.text = report.to_owned();
        let start = self.text.as_ptr() as usize;
        self.lines = self.text.lines().map(|l| (l.as_ptr() as usize - start)..(l.as_ptr() as usize - start + l.len())).collect();
        self.headings = headings(&self.text);
        self.balances = from_report(&self.text);
        self.jump = None;
    }
}

/// Lines with a rule of stars around them, or a rule of dashes or equal signs below.
fn headings(report: &str) -> Vec<(usize, String)> {
    let lines: Vec<&str> = report.lines().map(str::trim).collect();
    let rule = |i: usize, sign: &str| lines.get(i).is_some_and(|l| l.starts_with(sign));
    let mut out = Vec::new();
    for (i, l) in lines.iter().enumerate().skip(1).filter(|(_, l)| l.starts_with(char::is_alphabetic)) {
        let starred = rule(i - 1, "****") && rule(i + 1, "****");
        let underlined = lines[i - 1].is_empty() && (rule(i + 1, "----") || rule(i + 1, "===="));
        if starred || underlined {
            // The headings of balances continue with their units.
            let name = l.split("  ").next().unwrap_or(l).trim_end_matches(':');
            out.push((i, name.to_owned()));
        }
    }
    out
}

fn line(ui: &mut Ui, text: &str, font: &FontId, color: Color32, background: Color32) {
    let format = TextFormat { font_id: font.clone(), color, background, ..Default::default() };
    let job = LayoutJob::single_section(if text.is_empty() { " ".into() } else { text.to_owned() }, format);
    ui.add(egui::Label::new(job).selectable(true).extend());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::results::view_tests::simulated;

    #[test]
    fn headings_of_both_engines_are_found() {
        let titles = |name: &str| -> Vec<String> {
            let doc = simulated(name);
            headings(doc.results().unwrap().report()).into_iter().map(|h| h.1).collect()
        };
        let swmm = titles("SWMM showcase");
        for t in ["Runoff Quantity Continuity", "Flow Routing Continuity", "Node Depth Summary", "Link Flow Summary"] {
            assert!(swmm.iter().any(|x| x == t), "{t} in {swmm:?}");
        }
        let epanet = titles("EPANET showcase");
        for t in ["Hydraulic Status", "Hydraulic Flow Balance (L/s)", "Water Quality Mass Balance (mg)"] {
            assert!(epanet.iter().any(|x| x == t), "{t} in {epanet:?}");
        }
    }

    #[test]
    fn lines_are_kept_by_their_place() {
        let mut v = ReportView::default();
        v.read("one\r\n\n  zwölf\nlast");
        let lines: Vec<&str> = v.lines.iter().map(|r| &v.text[r.clone()]).collect();
        assert_eq!(lines, ["one", "", "  zwölf", "last"]);
    }
}
