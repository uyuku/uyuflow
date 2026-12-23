//! Settings of the application, kept between runs in one JSON file.

use std::path::{Path, PathBuf};

use openbridge_egui::Theme;
use serde::{Deserialize, Serialize};
use uyuflow_core::geo::map_settings::MapSettings;
use uyuflow_core::util::write_atomic;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub theme: Theme,
    pub ui_scale: f32,
    pub recent: Vec<PathBuf>,
    pub show_basemap: bool,
    pub basemap_opacity: f32,
    pub map: MapSettings,
    pub show_grid: bool,
    pub show_overview: bool,
    /// Colours the area between the nodes by their values.
    pub show_contours: bool,
    pub show_node_labels: bool,
    pub show_link_labels: bool,
    pub show_values: bool,
    pub show_arrows: bool,
    pub symbol_size: f32,
    pub autosave_minutes: u32,
}

const MAX_RECENT: usize = 12;

impl Default for Prefs {
    fn default() -> Self {
        Self {
            theme: Theme::default(),
            ui_scale: 1.0,
            recent: Vec::new(),
            show_basemap: false,
            basemap_opacity: 0.8,
            map: MapSettings::default(),
            show_grid: false,
            show_overview: false,
            show_contours: false,
            show_node_labels: true,
            show_link_labels: false,
            show_values: false,
            show_arrows: true,
            symbol_size: 1.0,
            autosave_minutes: 5,
        }
    }
}

fn base(windows: &str, mac: &str, xdg: &str, fallback: &str) -> Option<PathBuf> {
    let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let dir = if cfg!(windows) {
        var(windows)?
    } else if cfg!(target_os = "macos") {
        var("HOME")?.join(mac)
    } else {
        var(xdg).or_else(|| Some(var("HOME")?.join(fallback)))?
    };
    Some(dir.join("uyuflow"))
}

/// Folder for settings and recovery files.
pub fn config_dir() -> Option<PathBuf> {
    base("APPDATA", "Library/Application Support", "XDG_CONFIG_HOME", ".config")
}

/// Time of day here; UTC where the system does not tell the zone.
pub fn now() -> time::OffsetDateTime {
    time::OffsetDateTime::now_local().unwrap_or_else(|_| time::OffsetDateTime::now_utc())
}

/// Folder for data that may be deleted at any time.
pub fn cache_dir() -> Option<PathBuf> {
    base("LOCALAPPDATA", "Library/Caches", "XDG_CACHE_HOME", ".cache").map(|d| d.join("cache"))
}

impl Prefs {
    /// Missing or damaged settings start over with the defaults.
    pub fn load() -> Self {
        let text = config_dir().and_then(|d| std::fs::read(d.join("settings.json")).ok());
        text.and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let Some(dir) = config_dir() else { return Ok(()) };
        std::fs::create_dir_all(&dir)?;
        let json = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        write_atomic(&dir.join("settings.json"), &json)
    }

    pub fn add_recent(&mut self, path: &Path) {
        self.recent.retain(|p| p != path);
        self.recent.insert(0, path.to_owned());
        self.recent.truncate(MAX_RECENT);
    }
}
