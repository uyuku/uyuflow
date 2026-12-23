//! The parts of the window around the map.

pub mod bottom;
pub mod browser;
pub mod inspector;
pub mod map_style;
pub mod status_bar;
pub mod time_bar;
pub mod top_bar;

use egui::{Frame, Margin};
use openbridge_egui::Palette;

/// Background of a side panel.
pub fn panel_frame(p: &Palette) -> Frame {
    Frame::new().fill(p.container_background).inner_margin(Margin::symmetric(8, 6))
}
