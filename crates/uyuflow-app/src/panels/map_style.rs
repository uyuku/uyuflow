//! What the map shows and in which colours.

use egui::{DragValue, Ui};
use openbridge_egui::{Button, Icon, Severity, choice, message, palette, property, section, switch};

use crate::canvas::surface::SurfaceView;
use crate::canvas::symbology::{CLASSES, Field, Layer, Ramp};
use crate::command::Command;
use crate::state::State;

pub fn show(ui: &mut Ui, s: &mut State) {
    let options = [
        ("Nodes", Field::node_options(&s.doc)),
        ("Links", Field::link_options(&s.doc)),
        ("Subcatchments", Field::area_options(&s.doc)),
    ];
    for (i, (title, fields)) in options.into_iter().enumerate() {
        if fields.len() < 2 {
            continue;
        }
        section(ui, title);
        let doc = &s.doc;
        let layer = match i {
            0 => &mut s.symbology.nodes,
            1 => &mut s.symbology.links,
            _ => &mut s.symbology.areas,
        };
        ui.push_id(title, |ui| {
            let changed = property(ui, "Colour by", |ui| choice(ui, "field", &mut layer.field, fields, |f| f.name(doc)));
            if changed {
                layer.legend.manual = None;
            }
            if layer.field != Field::None {
                legend(ui, layer);
            }
        });
        if i == 0 && s.symbology.nodes.field != Field::None {
            switch(ui, &mut s.prefs.show_contours, "Colour the area between the nodes")
                .on_hover_text("Contours: the values run straight from node to node");
        }
    }

    if s.surface.exists() {
        section(ui, "Flood surface");
        surface(ui, s);
    }

    section(ui, "Labels and symbols");
    let p = &mut s.prefs;
    switch(ui, &mut p.show_node_labels, "Node names");
    switch(ui, &mut p.show_link_labels, "Link names");
    switch(ui, &mut p.show_values, "Values");
    switch(ui, &mut p.show_arrows, "Flow direction");
    property(ui, "Symbol size", |ui| {
        ui.add(egui::Slider::new(&mut p.symbol_size, 0.5..=2.5).custom_formatter(|v, _| format!("{:.0} %", v * 100.0)));
    });

    section(ui, "Background");
    let has_crs = s.doc.crs().is_some();
    ui.add_enabled_ui(has_crs, |ui| {
        switch(ui, &mut p.show_basemap, "Street map (OpenStreetMap)")
            .on_disabled_hover_text("Set the coordinate system first");
        if p.show_basemap && has_crs {
            property(ui, "Opacity", |ui| {
                ui.add(egui::Slider::new(&mut p.basemap_opacity, 0.1..=1.0).show_value(false));
            });
        }
    });
    switch(ui, &mut p.show_grid, "Grid");
    switch(ui, &mut p.show_overview, "Overview map").on_hover_text("The whole network in a corner; click or drag it to go elsewhere");
    if let Some(mut b) = crate::canvas::backdrop::settings(&s.doc).cloned()
        && switch(ui, &mut b.visible, "Backdrop picture").changed()
    {
        s.doc.edit_settings("Backdrop", Some("backdrop"), |x| x.backdrop = Some(b));
    }
    if !has_crs && ui.add(Button::new("Set coordinate system").icon(Icon::COORDINATE)).clicked() {
        s.send(Command::Coordinates);
    }
}

fn surface(ui: &mut Ui, s: &mut State) {
    let x = &mut s.surface;
    property(ui, "Show", |ui| {
        let name = |v: &SurfaceView| SurfaceView::ALL.iter().find(|x| x.0 == *v).map_or("", |x| x.1).to_owned();
        choice(ui, "surface", &mut x.view, SurfaceView::ALL.map(|v| v.0), name)
    });
    switch(ui, &mut x.edges, "Triangle edges");
    if !matches!(x.view, SurfaceView::Depth | SurfaceView::Deepest) {
        return;
    }
    match &x.preview {
        _ if x.is_computing() => _ = ui.label("Spreading the flood water…"),
        None => _ = message(ui, Severity::Info, "Run the simulation to see where water leaves the sewers."),
        Some(Err(e)) => _ = message(ui, Severity::Caution, e.as_str()),
        Some(Ok(f)) => {
            if f.depth_range(None).is_none() {
                message(ui, Severity::Ok, "No water leaves the sewers in this simulation.");
            } else if let Some(b) = f.balance.get(s.doc.period).filter(|_| x.view == SurfaceView::Depth) {
                ui.label(format!("On the surface now: {:.0} m³. Ran off the edge: {:.0} m³.", b.stored_m3, b.left_m3));
            }
            f.notes.iter().for_each(|n| _ = message(ui, Severity::Info, n.as_str()));
        }
    }
}

fn legend(ui: &mut Ui, layer: &mut Layer) {
    let scheme = openbridge_egui::theme::current(ui.ctx()).scheme;
    let p = palette(ui.ctx());
    property(ui, "Colours", |ui| {
        let name = |r: &Ramp| Ramp::ALL.iter().find(|x| x.0 == *r).map_or("", |x| x.1).to_owned();
        choice(ui, "ramp", &mut layer.legend.ramp, Ramp::ALL.map(|r| r.0), name);
    });
    switch(ui, &mut layer.legend.inverted, "Reverse colours");
    let mut own = layer.legend.manual.is_some();
    if switch(ui, &mut own, "Own class limits").changed() {
        layer.legend.manual = own.then_some(layer.breaks);
    }
    if let Some(mut breaks) = layer.legend.manual {
        let span = (breaks[CLASSES - 2] - breaks[0]).abs().max(1.0);
        for class in 0..CLASSES - 1 {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(18.0, 14.0), egui::Sense::hover());
                ui.painter().rect_filled(r, 2.0, layer.class_color(class, p, scheme));
                ui.label("below");
                ui.add(DragValue::new(&mut breaks[class]).speed(span / 400.0).max_decimals(4));
            });
        }
        // Limits must rise; a limit dragged past the next one pushes it along.
        for i in 1..breaks.len() {
            breaks[i] = breaks[i].max(breaks[i - 1]);
        }
        layer.legend.manual = Some(breaks);
    }
}
