//! Playback of the simulated periods.

use egui::{Align, Layout, RichText, Sense, Ui, vec2};
use openbridge_egui::{Button, Icon, Severity, palette, semibold, tag};

use super::panel_frame;
use crate::command::Command;
use crate::state::State;

pub fn show(ui: &mut Ui, s: &mut State) {
    let n = s.periods();
    if n == 0 {
        return;
    }
    let p = palette(ui.ctx());
    egui::Panel::bottom("time-bar").resizable(false).frame(panel_frame(p)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            let last = n - 1;
            if n > 1 {
                let step = |ui: &mut Ui, icon, name, enabled| ui.add_enabled(enabled, Button::icon_only(icon, name)).clicked();
                if step(ui, Icon::MEDIA_SKIP_PREVIOUS, "First period", s.doc.period > 0) {
                    s.doc.period = 0;
                }
                if step(ui, Icon::CHEVRON_LEFT, "Previous period", s.doc.period > 0) {
                    s.step_period(-1);
                }
                let (icon, name) =
                    if s.playback.playing { (Icon::MEDIA_PAUSE, "Pause (F8)") } else { (Icon::MEDIA_PLAY, "Play (F8)") };
                if ui.add(Button::icon_only(icon, name).selected(s.playback.playing)).clicked() {
                    s.send(Command::PlayPause);
                }
                if step(ui, Icon::CHEVRON_RIGHT, "Next period", s.doc.period < last) {
                    s.step_period(1);
                }
                if step(ui, Icon::MEDIA_SKIP_NEXT, "Last period", s.doc.period < last) {
                    s.doc.period = last;
                }
                if ui.add(Button::icon_only(Icon::MEDIA_LOOP, "Repeat").selected(s.playback.repeat)).clicked() {
                    s.playback.repeat = !s.playback.repeat;
                }
                let speed = s.playback.speed;
                let r = ui.add(Button::flat(format!("{speed}×"))).on_hover_text("Periods per second");
                egui::Popup::menu(&r).show(|ui| {
                    for v in [1.0, 2.0, 4.0, 8.0, 16.0, 30.0] {
                        if ui.selectable_label(v == speed, format!("{v} per second")).clicked() {
                            s.playback.speed = v;
                            ui.close();
                        }
                    }
                });
            }
            let label = s.doc.results().map(|r| r.time_label(s.doc.period)).unwrap_or_default();
            ui.add_space(6.0);
            ui.label(semibold(label).size(16.0));
            ui.add_space(6.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if s.doc.results_outdated() {
                    if ui.add(Button::flat("Run again").icon(Icon::REFRESH)).clicked() {
                        s.send(Command::Run);
                    }
                    tag(ui, Severity::Caution, "Results are older than the model");
                }
                if n > 1 {
                    ui.label(RichText::new(format!("{} of {n}", s.doc.period + 1)).color(p.element_neutral));
                    scrubber(ui, &mut s.doc.period, n);
                }
            });
        });
    });
}

fn scrubber(ui: &mut Ui, period: &mut usize, n: usize) {
    let p = palette(ui.ctx());
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), ui.spacing().interact_size.y), Sense::click_and_drag());
    let track = rect.shrink2(vec2(10.0, 0.0));
    let x_of = |i: usize| egui::lerp(track.x_range(), i as f32 / (n - 1) as f32);
    if let Some(at) = r.interact_pointer_pos() {
        let t = ((at.x - track.left()) / track.width()).clamp(0.0, 1.0);
        *period = (t * (n - 1) as f32).round() as usize;
    }
    if r.has_focus() {
        let (back, forward) =
            ui.input(|i| (i.num_presses(egui::Key::ArrowLeft), i.num_presses(egui::Key::ArrowRight)));
        *period = (*period + forward).min(n - 1).saturating_sub(back);
    }
    let value = *period as f64;
    r.widget_info(|| egui::WidgetInfo::slider(true, value, "Time"));
    let y = rect.center().y;
    let painter = ui.painter();
    let bar = |a: f32, b: f32| egui::Rect::from_x_y_ranges(a..=b, y - 2.0..=y + 2.0);
    painter.rect_filled(bar(track.left(), track.right()), 2.0, p.indent.border.0[0]);
    painter.rect_filled(bar(track.left(), x_of(*period)), 2.0, p.selected.background.0[0]);
    if n <= 100 {
        for i in 0..n {
            painter.vline(x_of(i), y + 5.0..=y + 9.0, egui::Stroke::new(1.0, p.element_inactive));
        }
    }
    let radius = if r.hovered() || r.dragged() { 8.0 } else { 6.5 };
    let focus = if r.has_focus() { p.border_focus } else { p.selected.border.0[0] };
    painter.circle(egui::pos2(x_of(*period), y), radius, p.selected.background.0[0], egui::Stroke::new(1.5, focus));
}
