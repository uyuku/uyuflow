//! OpenBridge icons, and own ones where OpenBridge has none that is clear on its own. They are tinted to the colour of
//! the text they accompany.

use egui::{Color32, Image, Rect, Ui, Vec2};

#[derive(Clone, Copy)]
pub struct Icon {
    uri: &'static str,
    svg: &'static [u8],
}

macro_rules! icons {
    ($dir:literal, $all:ident: $($name:ident = $file:literal,)+) => {
        impl Icon {
            $(pub const $name: Icon = Icon {
                uri: concat!("bytes://", $dir, "/", $file, ".svg"),
                svg: include_bytes!(concat!("../assets/", $dir, "/", $file, ".svg")),
            };)+

            #[cfg(test)]
            const $all: &'static [Icon] = &[$(Icon::$name),+];
        }
    };
}

include!("icon_list.rs");

icons! {
    "own", OWN:
    BARS = "bars",
    BOOK = "book",
    DESIGN = "design",
    FILE_NEW = "file-new",
    FOLDER_OPEN = "folder-open",
    FUNNEL = "funnel",
    LABEL = "label",
    LASSO = "lasso",
    LIFT_STATION = "lift-station",
    LINE_CHART = "line-chart",
    MENU_LINES = "menu-lines",
    PAN = "pan",
    NETWORK_CUT = "network-cut",
    PRICE_TAG = "price-tag",
    PROFILE = "profile",
    REPORT = "report",
    REVERSE = "reverse",
    SELECT_ALL = "select-all",
    TIME_SERIES = "time-series",
    WAVES = "waves",
    ZOOM_IN = "zoom-in",
    ZOOM_OUT = "zoom-out",
}

impl Icon {
    pub fn image(self, size: f32, color: Color32) -> Image<'static> {
        Image::from_bytes(self.uri, self.svg).fit_to_exact_size(Vec2::splat(size)).tint(color)
    }

    pub fn paint(self, ui: &Ui, rect: Rect, color: Color32) {
        self.image(rect.width(), color).paint_at(ui, rect);
    }
}

impl std::fmt::Debug for Icon {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.uri)
    }
}

impl PartialEq for Icon {
    fn eq(&self, other: &Self) -> bool {
        self.uri == other.uri
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_icon_is_a_tintable_square_svg() {
        for icon in super::Icon::ALL.iter().chain(super::Icon::OWN) {
            let svg = std::str::from_utf8(icon.svg).unwrap();
            assert!(svg.starts_with("<svg") && (svg.contains("viewBox=\"0 0 24 24\"") || svg.contains("viewBox=\"0 0 32 32\"")), "{icon:?}");
            assert!(!svg.contains("currentColor") && !svg.contains("var("), "{icon:?}");
        }
    }
}
