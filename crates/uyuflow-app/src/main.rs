#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod canvas;
mod command;
mod dialogs;
mod document;
mod edit;
mod element;
mod fields;
mod files;
mod menu;
mod panels;
mod prefs;
mod properties;
mod results;
mod scene;
mod state;
mod task;
mod trace;
mod vector;
mod window_bar;

#[cfg(test)]
mod ui_tests;

use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui_wgpu::WgpuSetup;
use eframe::wgpu;

const HELP: &str = "uyuflow – water supply and drainage network modelling

Usage: uyuflow [--software] [FILE]

FILE        EPANET or SWMM project (.inp) or EPANET network file (.net) to open
--software  Draw without the graphics card, for computers with a faulty graphics driver";

fn software_renderer(all: &[wgpu::Adapter], window: Option<&wgpu::Surface<'_>>) -> Result<wgpu::Adapter, String> {
    let fits = |a: &&wgpu::Adapter| a.get_info().device_type == wgpu::DeviceType::Cpu && window.is_none_or(|w| a.is_surface_supported(w));
    all.iter().find(fits).cloned().ok_or_else(|| "This system has no software renderer".into())
}

fn main() -> eframe::Result {
    let (mut file, mut software) = (None, false);
    for a in std::env::args_os().skip(1) {
        match a.to_str() {
            Some("--help" | "-h") => {
                println!("{HELP}");
                return Ok(());
            }
            Some("--version" | "-V") => {
                println!("uyuflow {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            Some("--software") => software = true,
            _ => file = Some(PathBuf::from(a)),
        }
    }
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../../../assets/icon.png"));
    let mut viewport = egui::ViewportBuilder::default()
        .with_app_id("uyuflow")
        .with_title("uyuflow")
        .with_inner_size([1360.0, 860.0])
        .with_min_inner_size([760.0, 480.0])
        .with_drag_and_drop(true);
    viewport = window_bar::WindowBar::native().setup(viewport);
    if let Ok(icon) = icon {
        viewport = viewport.with_icon(icon);
    }
    let mut options = eframe::NativeOptions { viewport, centered: true, ..Default::default() };
    if software && let WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup {
        setup.native_adapter_selector = Some(Arc::new(software_renderer));
    }
    let start = |cc: &eframe::CreationContext<'_>| {
        let mut app = app::App::new(&cc.egui_ctx, None);
        if let Some(r) = &cc.wgpu_render_state {
            let i = r.adapter.get_info();
            app.state.graphics = format!("{} ({})", i.name, i.backend);
        }
        #[cfg(target_os = "macos")]
        app.install_system_menu(&cc.egui_ctx);
        app.start_recovery();
        if let Some(f) = &file {
            app.state.open_path(f);
        }
        Ok(Box::new(app) as Box<dyn eframe::App>)
    };
    eframe::run_native("uyuflow", options, Box::new(start)).inspect_err(|e| {
        // Without a window this is the only way to tell the user.
        let text = format!("uyuflow needs a graphics driver with Direct3D 12, Vulkan or Metal.\n\n{e}");
        rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error).set_title("uyuflow").set_description(text).show();
    })
}
