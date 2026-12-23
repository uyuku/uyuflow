//! Controls of pumps, valves and gates as text, checked line by line while typing.

mod epanet;
mod names;
mod swmm;

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use egui::text::{CCursor, CCursorRange, LayoutJob};
use egui::{Context, FontId, Galley, Id, Key, Margin, Modifiers, ScrollArea, Sense, Stroke, TextEdit, TextFormat, TextStyle, Ui, pos2, vec2};
use openbridge_egui::{Button, Dialog, DialogAction, Icon, Severity, message, metrics_of, palette, semibold, tabs};
use uyuflow_core::epanet::inp::{control_line, read_rules};

use self::names::{Names, Next, Problem};
use super::DialogView;
use super::book::visible_height;
use super::draft::Draft;
use crate::document::Model;
use crate::element::Kind;
use crate::properties::form::note;
use crate::properties::sections::section_mut;
use crate::state::State;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Simple,
    Rules,
}

/// Text of both pages. SWMM has only rules.
#[derive(Debug, Clone, PartialEq, Default)]
struct Texts {
    simple: String,
    rules: String,
}

impl Texts {
    fn of(model: &Model) -> Self {
        match model {
            Model::Epanet(m) => Self { simple: m.controls.iter().map(|l| format!("{l}\n")).collect(), rules: epanet::text_of(&m.rules) },
            Model::Swmm(m) => {
                let lines = m.extra_sections.iter().find(|(name, _)| name == "CONTROLS").map_or(&[][..], |(_, l)| l);
                Self { simple: String::new(), rules: lines.iter().map(|l| format!("{l}\n")).collect() }
            }
        }
    }

    fn page(&mut self, page: Page) -> &mut String {
        match page {
            Page::Simple => &mut self.simple,
            Page::Rules => &mut self.rules,
        }
    }

    fn check(&self, page: Page, swmm: bool, names: &Names) -> Vec<Problem> {
        match page {
            Page::Simple => epanet::controls(&self.simple, names),
            Page::Rules if swmm => swmm::rules(&self.rules, names),
            Page::Rules => epanet::rules(&self.rules, names),
        }
    }
}

/// Problems of both pages for one state of the text and the project.
struct Checked {
    key: u64,
    names: Names,
    simple: Vec<Problem>,
    rules: Vec<Problem>,
    /// First serious problem that was not there before the edits. The simulation would not start.
    new: Option<(Page, usize)>,
}

fn problem_lines<'a>(text: &'a str, problems: &'a [Problem]) -> impl Iterator<Item = (&'a str, &'a Problem)> {
    let lines: Vec<&str> = text.lines().collect();
    problems.iter().filter(|p| p.serious).map(move |p| (lines.get(p.line).copied().unwrap_or_default(), p))
}

impl Checked {
    fn new(key: u64, model: &Model, draft: &Draft<Texts>) -> Self {
        let (names, swmm) = (Names::of(model), matches!(model, Model::Swmm(_)));
        let mut new = None;
        let mut check = |page: Page, text: fn(&Texts) -> &str| {
            let (now, base) = (draft.value.check(page, swmm, &names), draft.base().check(page, swmm, &names));
            let old: HashSet<(&str, &str)> = problem_lines(text(draft.base()), &base).map(|(l, p)| (l.trim(), &*p.text)).collect();
            let fresh = problem_lines(text(&draft.value), &now).find(|(l, p)| !old.contains(&(l.trim(), &*p.text))).map(|(_, p)| (page, p.line));
            new = new.or(fresh);
            now
        };
        let (simple, rules) = (check(Page::Simple, |t| &t.simple), check(Page::Rules, |t| &t.rules));
        Self { key, names, simple, rules, new }
    }

    fn page(&self, page: Page) -> &[Problem] {
        match page {
            Page::Simple => &self.simple,
            Page::Rules => &self.rules,
        }
    }
}

pub struct Controls {
    page: Page,
    draft: Draft<Texts>,
    checked: Option<Checked>,
    /// Position in the text, in bytes, and where it should go next.
    cursor: Option<usize>,
    go_to: Option<usize>,
}

impl Controls {
    pub fn new(s: &State) -> Self {
        let texts = Texts::of(s.doc.model());
        let page = if s.doc.is_epanet() && (texts.rules.is_empty() || !texts.simple.is_empty()) { Page::Simple } else { Page::Rules };
        Self { page, draft: Draft::new(texts, s.doc.revision()), checked: None, cursor: None, go_to: None }
    }

    fn apply(&self, s: &mut State) {
        let texts = self.draft.value.clone();
        let lines = |text: &str| text.lines().map(|l| l.trim_end().to_owned()).collect::<Vec<_>>();
        if s.doc.is_epanet() {
            s.doc.edit_epanet("Edit controls", |m| {
                m.controls = texts.simple.lines().map(control_line).filter(|l| !l.is_empty()).collect();
                m.rules = read_rules(texts.rules.lines()).0;
            });
        } else {
            s.doc.edit_swmm("Edit controls", |m| {
                *section_mut(m, "CONTROLS") = lines(texts.rules.trim_end());
                m.extra_sections.retain(|(name, lines)| name != "CONTROLS" || !lines.is_empty());
            });
        }
    }

    /// Menu with ready lines, made with elements of the project.
    fn examples(&mut self, ui: &mut Ui, s: &State, model: &Model) {
        let button = ui.add(Button::flat("Add an example").icon(Icon::WIDGET_ADD).trailing(Icon::CHEVRON_DOWN));
        egui::Popup::menu(&button).show(|ui| {
            let text = self.draft.value.page(self.page);
            let list = match (model, self.page) {
                (Model::Epanet(m), Page::Simple) => {
                    let selected = s.doc.single_selection();
                    let id = |fits: fn(Kind) -> bool| selected.as_ref().filter(|e| fits(e.kind)).map(|e| &*e.id);
                    epanet::templates(m, id(Kind::is_link), id(Kind::is_node))
                }
                (Model::Epanet(m), _) => epanet::rule_templates(m, text),
                (Model::Swmm(m), _) => swmm::templates(m, text),
            };
            for (label, example) in list {
                let r = ui.add_enabled(example.is_ok(), egui::Button::new(label));
                match example {
                    Ok(lines) if r.clicked() => {
                        if !text.is_empty() && !text.ends_with('\n') {
                            text.push('\n');
                        }
                        if self.page == Page::Rules && !text.trim().is_empty() && !text.ends_with("\n\n") {
                            text.push('\n');
                        }
                        text.push_str(&lines);
                        text.push('\n');
                        self.go_to = Some(text.len() - 1);
                    }
                    Err(why) => _ = r.on_disabled_hover_text(why),
                    _ => {}
                }
            }
        });
    }

    /// Text with line numbers. Lines with a problem are marked and underlined.
    fn text(&mut self, ui: &mut Ui, problems: &[Problem], next: &Next, height: f32) {
        let p = palette(ui.ctx());
        let font = TextStyle::Monospace.resolve(ui.style());
        let id = Id::unique(("controls text", self.page == Page::Simple));
        let text = self.draft.value.page(self.page);
        // Tab takes the first of the words that can follow, once some letters were typed.
        if let (Some(at), Some(word)) = (self.cursor, next.words.first())
            && ui.memory(|m| m.has_focus(id))
            && text[..at].chars().next_back().is_some_and(|c| !c.is_whitespace())
            && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Tab))
        {
            self.go_to = Some(take(text, at, word));
        }
        if let Some(to) = self.go_to {
            let mut state = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            let at = CCursor::new(text[..to].chars().count());
            state.cursor.set_char_range(Some(CCursorRange::one(at)));
            state.store(ui.ctx(), id);
            ui.memory_mut(|m| m.request_focus(id));
        }
        let marked: BTreeMap<usize, bool> = problems.iter().map(|p| (p.line, p.serious)).collect();
        let color = |serious: bool| if serious { p.warning_outline } else { p.caution_outline };
        let digits = text.lines().count().max(99).to_string().len();
        let width = ui.fonts_mut(|f| f.glyph_width(&font, '0'));
        let gutter = width * digits as f32 + 30.0;
        let mut layouter = |ui: &Ui, text: &dyn egui::TextBuffer, _: f32| -> Arc<Galley> {
            let mut job = LayoutJob::default();
            for (i, line) in text.as_str().split_inclusive('\n').enumerate() {
                let line_mark = marked.get(&i).map(|serious| Stroke::new(1.0, color(*serious)));
                let (code, comment) = line.split_at(line.find(';').unwrap_or(line.len()));
                let format = |color, underline: Option<Stroke>| TextFormat {
                    font_id: font.clone(), color, underline: underline.unwrap_or(Stroke::NONE), ..Default::default()
                };
                job.append(code, 0.0, format(p.element_active, line_mark));
                if !comment.is_empty() {
                    job.append(comment, 0.0, format(p.element_neutral, None));
                }
            }
            ui.fonts_mut(|f| f.layout_job(job))
        };
        let line = ui.fonts_mut(|f| f.row_height(&font));
        egui::Frame::new().fill(ui.visuals().text_edit_bg_color()).stroke(Stroke::new(1.0, p.border_outline)).corner_radius(3.0).show(ui, |ui| {
            let area = ScrollArea::both().id_salt(id).max_height(height).auto_shrink([false, false]);
            area.show(ui, |ui| {
                let rows = ((height - 12.0) / line) as usize;
                let out = TextEdit::multiline(text)
                    .id(id)
                    .font(font.clone())
                    .frame(egui::Frame::NONE.inner_margin(Margin { left: gutter as i8, right: 8, top: 6, bottom: 6 }))
                    .desired_width(f32::INFINITY)
                    .desired_rows(rows)
                    .layouter(&mut layouter)
                    .show(ui);
                let name = if self.page == Page::Simple { "Simple controls" } else { "Rules" };
                out.response.response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::MultilineTextInput, true, name));
                numbers(ui, &out.galley, out.galley_pos, gutter, &font, problems);
                if let Some(range) = out.cursor_range {
                    self.cursor = Some(text.char_indices().nth(range.primary.index.0).map_or(text.len(), |(i, _)| i));
                }
                // A click elsewhere takes the focus away once more, so the place is kept until the cursor is there.
                if let (Some(_), Some(range)) = (self.go_to, out.cursor_range) {
                    self.go_to = None;
                    let caret = out.galley.pos_from_cursor(range.primary).translate(out.galley_pos.to_vec2());
                    ui.scroll_to_rect(caret.expand2(vec2(40.0, line)), None);
                }
            });
        });
    }

    /// What can follow at the cursor, and what the line does.
    fn assistant(&mut self, ui: &mut Ui, model: &Model, next: &Next, height: f32) {
        ui.label(semibold("Next word"));
        let Some(at) = self.cursor else {
            note(ui, "Click into a line to see the words that can follow.");
            return forms(ui, self.page, model);
        };
        let text = self.draft.value.page(self.page);
        if !next.hint.is_empty() {
            note(ui, next.hint.as_str());
        }
        let meaning = |ui: &mut Ui, names: Option<&Names>| {
            let (Model::Epanet(m), Page::Simple, Some(names)) = (model, self.page, names) else { return };
            let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
            let line = text[start..].lines().next().unwrap_or_default();
            if let Some(what) = epanet::meaning(m, line, names) {
                ui.add_space(8.0);
                ui.label(semibold("This line"));
                note(ui, what);
            }
        };
        let mut taken = None;
        if !next.words.is_empty() {
            let room = (height - 170.0).max(80.0);
            ScrollArea::vertical().id_salt("next words").max_height(room).auto_shrink([false, true]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for (i, w) in next.words.iter().enumerate() {
                    let r = ui.add(Button::flat(w.as_str())).on_hover_text(if i == 0 { "Insert (Tab, after the first letter)" } else { "Insert" });
                    if r.clicked() {
                        taken = Some(w);
                    }
                }
            });
        } else if next.hint.is_empty() {
            note(ui, "Nothing more is needed in this line.");
        }
        meaning(ui, self.checked.as_ref().map(|c| &c.names));
        if let Some(word) = taken {
            self.go_to = Some(take(text, at, word));
        }
    }
}

/// Puts `word` in place of the one at `at` and gives the position after it.
fn take(text: &mut String, at: usize, word: &str) -> usize {
    let line = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let start = names_start(&text[line..at]) + line;
    let end = text[at..].find(char::is_whitespace).map_or(text.len(), |i| at + i);
    let word = if word.contains(char::is_whitespace) { format!("\"{word}\" ") } else { format!("{word} ") };
    let end = if text[end..].starts_with(' ') { end + 1 } else { end };
    text.replace_range(start..end, &word);
    start + word.len()
}

/// Where the unfinished word at the end of `line` begins.
fn names_start(line: &str) -> usize {
    match names::before(line).1 {
        "" => line.len(),
        word => line.len() - word.len() - usize::from(line[..line.len() - word.len()].ends_with('"')),
    }
}

/// Line numbers, and a mark at each line with a problem.
fn numbers(ui: &Ui, galley: &Galley, at: egui::Pos2, gutter: f32, font: &FontId, problems: &[Problem]) {
    let p = palette(ui.ctx());
    let clip = ui.clip_rect();
    let mut line = 0;
    for row in &galley.rows {
        let rect = row.rect().translate(at.to_vec2());
        if rect.bottom() >= clip.top() && rect.top() <= clip.bottom() {
            let right = pos2(at.x - 10.0, rect.center().y);
            ui.painter().text(right, egui::Align2::RIGHT_CENTER, (line + 1).to_string(), font.clone(), p.element_neutral);
            if let Some(found) = problems.iter().find(|x| x.line == line) {
                let icon = egui::Rect::from_center_size(pos2(at.x - gutter + 11.0, rect.center().y), vec2(14.0, 14.0));
                let color = if found.serious { p.warning_outline } else { p.caution_outline };
                Icon::WARNING.paint(ui, icon, color);
                ui.interact(icon.expand(3.0), Id::unique(("problem", line)), Sense::hover()).on_hover_text(&found.text);
            }
        }
        line += usize::from(row.ends_with_newline);
    }
}

/// Short reminder of the forms while nothing is being written.
fn forms(ui: &mut Ui, page: Page, model: &Model) {
    ui.add_space(8.0);
    ui.label(semibold("Forms"));
    let forms: &[&str] = match (page, model) {
        (Page::Simple, _) => &["LINK id OPEN IF NODE id BELOW level", "LINK id CLOSED AT TIME hours", "LINK id 1.2 AT CLOCKTIME 6 AM"],
        (_, Model::Epanet(_)) => &["RULE name", "IF TANK id LEVEL BELOW 2", "AND SYSTEM CLOCKTIME >= 6 AM", "THEN PUMP id STATUS IS OPEN", "ELSE PUMP id STATUS IS CLOSED", "PRIORITY 1"],
        _ => &["RULE name", "IF NODE id DEPTH > 1.5", "AND SIMULATION TIME > 2", "THEN PUMP id STATUS = ON", "ELSE ORIFICE id SETTING = 0.5", "PRIORITY 1"],
    };
    for f in forms {
        ui.add(egui::Label::new(egui::RichText::new(*f).text_style(TextStyle::Monospace)).wrap());
    }
}

impl DialogView for Controls {
    fn name(&self) -> &'static str {
        "Controls and rules"
    }

    fn show(&mut self, ctx: &Context, s: &mut State) -> bool {
        let model = s.doc.model().clone();
        self.draft.follow(s.doc.revision(), || Texts::of(&model));
        let key = egui::util::hash((s.doc.revision(), &self.draft.value.simple, &self.draft.value.rules));
        if self.checked.as_ref().is_none_or(|c| c.key != key) {
            self.checked = Some(Checked::new(key, &model, &self.draft));
        }
        let length = self.draft.value.page(self.page).len();
        self.cursor = self.cursor.filter(|at| *at <= length && self.draft.value.page(self.page).is_char_boundary(*at));
        let (problems, others, new, next) = match &self.checked {
            Some(c) => {
                let next = self.cursor.map(|at| {
                    let text = &*self.draft.value.page(self.page);
                    let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
                    let (above, line) = (text[..start].lines(), &text[start..at]);
                    match (&model, self.page) {
                        (Model::Epanet(m), Page::Simple) => epanet::next_in_control(m, line, &c.names),
                        (Model::Epanet(m), Page::Rules) => epanet::next_in_rule(m, above, line, &c.names),
                        (Model::Swmm(m), _) => swmm::next(m, above, line, &c.names),
                    }
                });
                (c.page(self.page).to_vec(), [c.simple.len(), c.rules.len()], c.new, next.unwrap_or_default())
            }
            None => Default::default(),
        };
        let can = self.draft.can_apply() && new.is_none();
        let action = Dialog::new(self.name(), Icon::CODE, [860.0, 600.0]).accept("Apply", can).show(ctx, |ui| {
            self.draft.notice(ui);
            if let Some((page, line)) = new.filter(|(page, _)| *page != self.page) {
                let name = if page == Page::Simple { "simple controls" } else { "rules" };
                message(ui, Severity::Warning, format!("Line {} of the {name} has a mistake.", line + 1));
                ui.add_space(4.0);
            }
            let height = visible_height(ui);
            ui.horizontal(|ui| {
                if s.doc.is_epanet() {
                    let label = |name: &str, n: usize| if n == 0 { name.to_owned() } else { format!("{name} ({n} to check)") };
                    let (simple, rules) = (label("Simple controls", others[0]), label("Rules", others[1]));
                    if tabs(ui, &mut self.page, &[(Page::Simple, None, &*simple), (Page::Rules, None, &*rules)]) {
                        self.cursor = None;
                    }
                }
                self.examples(ui, s, &model);
            });
            ui.add_space(4.0);
            let list = if problems.is_empty() { 0.0 } else { (problems.len() as f32 * 26.0).clamp(30.0, 110.0) };
            let room = (height - metrics_of(ui.ctx()).control - 44.0 - list).max(160.0);
            ui.horizontal_top(|ui| {
                let side = 230.0_f32.min(ui.available_width() * 0.35);
                let wide = ui.available_width() - side - 12.0;
                ui.allocate_ui(vec2(wide, room), |ui| self.text(ui, &problems, &next, room));
                ui.vertical(|ui| self.assistant(ui, &model, &next, room));
            });
            ui.add_space(4.0);
            if problems.is_empty() {
                let empty = self.draft.value.page(self.page).trim().is_empty();
                note(ui, if empty { "There are no controls here." } else { "No mistakes found." });
            }
            ScrollArea::vertical().id_salt("problems").max_height(list).auto_shrink([false, true]).show(ui, |ui| {
                for x in problems.iter().take(100) {
                    let r = ui.add(egui::Label::new(format!("Line {}: {}", x.line + 1, x.text)).sense(Sense::click()).wrap());
                    if r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Go to this line").clicked() {
                        let text = self.draft.value.page(self.page);
                        let start: usize = text.split_inclusive('\n').take(x.line).map(str::len).sum();
                        self.go_to = Some(start + text[start..].lines().next().unwrap_or_default().trim_end().len());
                    }
                }
            });
        });
        if action == DialogAction::Accept {
            self.apply(s);
        }
        action == DialogAction::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_is_replaced_at_the_cursor() {
        let mut t = "LINK P\nLINK P2 OPEN".to_owned();
        assert_eq!(take(&mut t, 6, "P1"), 8);
        assert_eq!(t, "LINK P1 \nLINK P2 OPEN");
        let at = t.find("P2").unwrap() + 1;
        take(&mut t, at, "Pump 7");
        assert_eq!(t, "LINK P1 \nLINK \"Pump 7\" OPEN");
        let mut t = "LINK ".to_owned();
        assert_eq!((take(&mut t, 5, "A"), &*t), (7, "LINK A "));
    }
}
