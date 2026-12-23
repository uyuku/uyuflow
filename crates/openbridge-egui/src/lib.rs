//! OpenBridge design system for egui.
//!
//! Colours, sizes, typography and icons come from the OpenBridge web components (Apache-2.0);
//! `tools/openbridge_assets.py` regenerates them. The components here are egui versions of the
//! OpenBridge parts a desktop tool needs.

pub mod icons;
mod palette;
pub mod theme;
pub mod widgets;

pub use icons::Icon;
pub use theme::{Density, Palette, Scheme, Theme, metrics as metrics_of, palette, semibold};
pub use widgets::*;
