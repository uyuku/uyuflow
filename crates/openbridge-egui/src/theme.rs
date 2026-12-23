//! Palettes and how they map onto egui's style.

use std::sync::Arc;

use egui::epaint::Shadow;
use egui::style::{HandleShape, ScrollStyle, Selection, TableStyle, TextCursorStyle, WidgetVisuals, Widgets};
use egui::epaint::text::VariationCoords;
use egui::{
    Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, FontTweak, Id, Margin, RichText,
    Stroke, TextStyle, Vec2, Visuals,
};
use serde::{Deserialize, Serialize};

/// Colours for enabled, hovered, pressed, focused and disabled.
#[derive(Debug)]
pub struct States(pub [Color32; 5]);

/// One OpenBridge integration style.
#[derive(Debug)]
pub struct Style {
    pub background: States,
    pub border: States,
    /// Active, neutral and disabled text or icon.
    pub on: [Color32; 3],
}

impl Style {
    /// Background, border and content colour for an interaction state.
    pub fn at(&self, enabled: bool, hovered: bool, pressed: bool) -> (Color32, Color32, Color32) {
        let i = match (enabled, pressed, hovered) {
            (false, ..) => 4,
            (_, true, _) => 2,
            (_, _, true) => 1,
            _ => 0,
        };
        (self.background.0[i], self.border.0[i], self.on[if enabled { 0 } else { 2 }])
    }
}

/// Colour stops from 0 to 1.
pub type Scale = &'static [(f32, Color32)];

#[derive(Debug)]
pub struct Palette {
    pub element_active: Color32,
    pub element_neutral: Color32,
    pub element_inactive: Color32,
    pub element_disabled: Color32,
    pub container_global: Color32,
    pub container_background: Color32,
    pub container_section: Color32,
    pub container_backdrop: Color32,
    pub border_outline: Color32,
    pub border_divider: Color32,
    pub border_silhouette: Color32,
    pub border_focus: Color32,
    pub alarm: Color32,
    pub warning: Color32,
    pub caution: Color32,
    pub running_fill: Color32,
    pub on_alarm: Color32,
    pub on_warning: Color32,
    pub on_caution: Color32,
    pub on_running_fill: Color32,
    pub caution_outline: Color32,
    pub warning_outline: Color32,
    pub enhanced_secondary: Color32,
    pub enhanced_tertiary: Color32,
    pub frame_primary: Color32,
    pub frame_secondary: Color32,
    pub tick_primary: Color32,
    pub tick_secondary: Color32,
    pub shadow_raised: Color32,
    pub shadow_floating: Color32,
    pub shadow_overlay: Color32,
    pub flat_activated: Color32,
    pub normal: Style,
    pub raised: Style,
    pub flat: Style,
    pub indent: Style,
    pub selected: Style,
    pub amplified: Style,
    pub running: Style,
    /// Hues from faint (0) to strong (6).
    pub blue: [Color32; 7],
    pub cyan: [Color32; 7],
    pub red: [Color32; 7],
    pub orange: [Color32; 7],
    pub teal: [Color32; 7],
    pub mint: [Color32; 7],
    pub yellow: [Color32; 7],
    pub purple: [Color32; 7],
    pub indigo: [Color32; 7],
    /// Line colours of charts, in this order. They come from the hue ramps, because the categorical colours of
    /// OpenBridge are too alike for colour-blind readers in three of the four palettes.
    pub series: [Color32; 6],
    pub viridis: Scale,
    pub turbo: Scale,
    pub mako: Scale,
    pub plasma: Scale,
    pub hot_cold: Scale,
    pub regular: Scale,
}

/// The four OpenBridge palettes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Scheme {
    Bright,
    #[default]
    Day,
    Dusk,
    Night,
}

impl Scheme {
    pub const ALL: [Self; 4] = [Self::Bright, Self::Day, Self::Dusk, Self::Night];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Bright => "Bright",
            Self::Day => "Day",
            Self::Dusk => "Dusk",
            Self::Night => "Night",
        }
    }

    pub const fn is_dark(self) -> bool {
        matches!(self, Self::Dusk | Self::Night)
    }

    pub fn palette(self) -> &'static Palette {
        use crate::palette::{BRIGHT, DAY, DUSK, NIGHT};
        match self {
            Self::Bright => &BRIGHT,
            Self::Day => &DAY,
            Self::Dusk => &DUSK,
            Self::Night => &NIGHT,
        }
    }
}

/// OpenBridge sizes its controls for touch; a desk with a mouse can use smaller ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Density {
    #[default]
    Compact,
    Touch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Theme {
    pub scheme: Scheme,
    pub density: Density,
}

/// Sizes that egui's style has no field for.
#[derive(Debug, Clone, Copy)]
pub struct Metrics {
    /// Height of buttons and fields.
    pub control: f32,
    pub icon: f32,
    pub row: f32,
    pub top_bar: f32,
}

impl Density {
    pub const fn metrics(self) -> Metrics {
        match self {
            Self::Compact => Metrics { control: 28.0, icon: 20.0, row: 26.0, top_bar: 44.0 },
            Self::Touch => Metrics { control: 40.0, icon: 24.0, row: 40.0, top_bar: 56.0 },
        }
    }
}

pub const NOTO_SANS: &[u8] = include_bytes!("../assets/NotoSans.ttf");
const SEMIBOLD: &str = "openbridge-semibold";

fn theme_id() -> Id {
    Id::unique("openbridge-theme")
}

/// Theme in use; the default one before [`Theme::apply`] ran.
pub fn current(ctx: &Context) -> Theme {
    ctx.data(|d| d.get_temp(theme_id())).unwrap_or_default()
}

pub fn palette(ctx: &Context) -> &'static Palette {
    current(ctx).scheme.palette()
}

pub fn metrics(ctx: &Context) -> Metrics {
    current(ctx).density.metrics()
}

pub fn semibold(text: impl Into<String>) -> RichText {
    RichText::new(text).family(semibold_family())
}

pub fn semibold_family() -> FontFamily {
    FontFamily::Name(SEMIBOLD.into())
}

/// Installs Noto Sans in the OpenBridge weights and the image loaders. Call once at start.
pub fn install(ctx: &Context) {
    egui_extras::install_image_loaders(ctx);
    let mut fonts = FontDefinitions::default();
    let fallback = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    for (name, weight) in [("openbridge-regular", 400.0), (SEMIBOLD, 600.0)] {
        let tweak = FontTweak { coords: VariationCoords::new([(*b"wght", weight)]), ..Default::default() };
        let data = FontData::from_static(NOTO_SANS).tweak(tweak);
        fonts.font_data.insert(name.to_owned(), Arc::new(data));
        let chain = std::iter::once(name.to_owned()).chain(fallback.iter().cloned()).collect();
        let family = if name == SEMIBOLD { semibold_family() } else { FontFamily::Proportional };
        fonts.families.insert(family, chain);
    }
    ctx.set_fonts(fonts);
}

impl Theme {
    /// Makes this the look of the whole context. Cheap enough to call on every change.
    pub fn apply(self, ctx: &Context) {
        ctx.data_mut(|d| d.insert_temp(theme_id(), self));
        ctx.set_theme(if self.scheme.is_dark() { egui::Theme::Dark } else { egui::Theme::Light });
        let (visuals, touch) = (self.visuals(), self.density == Density::Touch);
        let m = self.density.metrics();
        ctx.all_styles_mut(|s| {
            s.visuals = visuals.clone();
            let body = if touch { 16.0 } else { 13.5 };
            s.text_styles = [
                (TextStyle::Small, FontId::proportional(if touch { 13.0 } else { 11.5 })),
                (TextStyle::Body, FontId::proportional(body)),
                (TextStyle::Button, FontId::proportional(body)),
                (TextStyle::Monospace, FontId::monospace(body - 1.0)),
                (TextStyle::Heading, FontId::new(body + 2.5, semibold_family())),
            ]
            .into();
            let sp = &mut s.spacing;
            sp.item_spacing = Vec2::new(8.0, if touch { 8.0 } else { 5.0 });
            sp.button_padding = Vec2::new(10.0, 4.0);
            sp.interact_size = Vec2::new(m.control, m.control);
            sp.window_margin = Margin::same(12);
            sp.menu_margin = Margin::same(4);
            sp.indent = 16.0;
            sp.icon_width = if touch { 24.0 } else { 18.0 };
            sp.icon_width_inner = if touch { 14.0 } else { 10.0 };
            sp.icon_spacing = 8.0;
            sp.combo_width = 120.0;
            sp.scroll = ScrollStyle { bar_width: 8.0, floating: false, ..ScrollStyle::solid() };
            s.interaction.selectable_labels = false;
            s.interaction.tooltip_delay = 0.4;
            s.animation_time = 0.1;
        });
    }

    fn visuals(self) -> Visuals {
        let p = self.scheme.palette();
        let radius = CornerRadius::same(4);
        let widget = |bg: Color32, border: Color32, text: Color32| WidgetVisuals {
            bg_fill: bg,
            weak_bg_fill: bg,
            bg_stroke: Stroke::new(1.0, border),
            corner_radius: radius,
            fg_stroke: Stroke::new(1.0, text),
            expansion: 0.0,
        };
        let n = &p.normal;
        let state = |i: usize, text| widget(n.background.0[i], n.border.0[i], text);
        let shadow = |y: i8, blur: u8, color| {
            // Night has no light to cast shadows; the token there is an outline colour.
            if self.scheme == Scheme::Night { Shadow::NONE } else { Shadow { offset: [0, y], blur, spread: 0, color } }
        };
        let base = if self.scheme.is_dark() { Visuals::dark() } else { Visuals::light() };
        Visuals {
            dark_mode: self.scheme.is_dark(),
            override_text_color: None,
            weak_text_color: Some(p.element_inactive),
            widgets: Widgets {
                noninteractive: widget(p.container_background, p.border_divider, p.element_active),
                inactive: state(0, n.on[0]),
                hovered: state(1, n.on[0]),
                active: state(2, n.on[0]),
                open: state(1, n.on[0]),
            },
            selection: Selection { bg_fill: p.amplified.border.0[0], stroke: Stroke::new(1.0, p.border_focus) },
            hyperlink_color: p.blue[5],
            faint_bg_color: p.container_section,
            extreme_bg_color: p.frame_primary,
            text_edit_bg_color: Some(n.background.0[0]),
            warn_fg_color: p.warning_outline,
            error_fg_color: p.alarm,
            window_corner_radius: CornerRadius::same(8),
            window_shadow: shadow(8, 32, p.shadow_overlay),
            window_fill: p.container_global,
            window_stroke: Stroke::new(1.0, p.border_outline),
            window_highlight_topmost: false,
            menu_corner_radius: CornerRadius::same(6),
            panel_fill: p.container_background,
            popup_shadow: shadow(4, 16, p.shadow_floating),
            text_cursor: TextCursorStyle { stroke: Stroke::new(2.0, p.element_active), ..Default::default() },
            table: TableStyle {
                striped: false,
                header_fill: p.container_section,
                hovered_row_fill: Some(p.normal.background.0[1]),
                selected_row_fill: Some(p.amplified.background.0[0]),
                header_stroke: Stroke::new(1.0, p.border_outline),
                row_stroke: Stroke::new(1.0, p.border_silhouette),
                cell_margin: Margin::symmetric(6, 2),
                ..Default::default()
            },
            slider_trailing_fill: true,
            handle_shape: HandleShape::Circle,
            interact_cursor: None,
            ..base
        }
    }
}

/// Colour of a scale at `t` in 0..=1.
pub fn sample(scale: Scale, t: f32) -> Color32 {
    let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 };
    let i = scale.partition_point(|s| s.0 <= t).clamp(1, scale.len() - 1);
    let ((a, from), (b, to)) = (scale[i - 1], scale[i]);
    from.lerp_to_gamma(to, (t - a) / (b - a))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(c: Color32) -> f32 {
        let f = |v: u8| {
            let v = f32::from(v) / 255.0;
            if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b())
    }

    #[test]
    fn text_is_readable_in_every_scheme() {
        for s in Scheme::ALL {
            let p = s.palette();
            for (name, fg, bg) in [
                ("body", p.element_active, p.container_background),
                ("secondary", p.element_neutral, p.container_section),
                ("primary button", p.raised.on[0], p.raised.background.0[0]),
                ("selected", p.selected.on[0], p.selected.background.0[0]),
                ("field", p.normal.on[0], p.normal.background.0[0]),
            ] {
                let (a, b) = (luminance(fg), luminance(bg));
                let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                assert!(ratio >= 4.5, "{} {name}: {ratio:.2}", s.name());
            }
        }
    }

    #[test]
    fn scales_hit_their_stops() {
        let p = Scheme::Day.palette();
        for scale in [p.viridis, p.turbo, p.mako, p.plasma, p.hot_cold, p.regular] {
            assert_eq!(scale[0].0, 0.0);
            assert_eq!(scale[scale.len() - 1].0, 1.0);
            for (t, c) in scale {
                assert_eq!(sample(scale, *t), *c);
            }
            assert_eq!(sample(scale, f32::NAN), scale[0].1);
        }
    }
}
