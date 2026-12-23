use std::path::Path;
use std::sync::Arc;

use egui::{Context, Ui};
use openbridge_egui::{
    Button, Dialog, DialogAction, Icon, Severity, choice, message, progress, property, section, segmented, switch, tabs,
};
use uyuflow_core::cancel::Job;
use uyuflow_core::export::dxf::{
    self, DxfDrawing, DxfOptions, HydrantRule, LinkResult, NodeResult, ResultView, ServiceRule,
};
use uyuflow_core::geo::osm::OsmData;
use uyuflow_core::util::write_atomic;

use super::DialogView;
use super::crs_picker::CrsPicker;
use crate::command::Command;
use crate::document::Model;
use crate::fields;
use crate::files::Filters;
use crate::state::State;
use crate::task::Task;

const FILES: Filters = &[("DXF drawing", &["dxf"])];
const TITLE: &str = "Export DXF drawing";

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Content,
    Sheet,
    Results,
    Proposals,
}

type Written = Result<(String, DxfDrawing), String>;

/// Plan with labels, title block and bill of quantities for CAD programs.
pub struct ExportDxf {
    o: DxfOptions,
    tab: Tab,
    /// Draw in the system of the project, or in another.
    own_system: bool,
    system: CrsPicker,
    show_results: bool,
    now: bool,
    view: ResultView,
    map: Option<Arc<OsmData>>,
    task: Option<Task<Written>>,
    done: Option<Written>,
}

impl ExportDxf {
    pub fn new(s: &State) -> Self {
        let epanet = s.doc.is_epanet();
        let mut o = DxfOptions::default();
        o.title.project = match s.doc.model() {
            Model::Epanet(m) => m.title.first().cloned().unwrap_or_default(),
            Model::Swmm(m) => m.title.first().cloned().unwrap_or_default(),
        };
        o.title.date = crate::prefs::now().date().to_string();
        let view = ResultView {
            period: None,
            labels: true,
            links: Some(if epanet { LinkResult::Velocity } else { LinkResult::Fullness }),
            nodes: Some(if epanet { NodeResult::Pressure } else { NodeResult::Depth }),
        };
        Self {
            o,
            tab: Tab::Content,
            own_system: true,
            system: CrsPicker::new(None),
            show_results: false,
            now: false,
            view,
            map: s.doc.map_data.clone(),
            task: None,
            done: None,
        }
    }

    fn start(&mut self, s: &State, path: &Path) {
        let mut o = self.o.clone();
        o.output_crs = if self.own_system { None } else { self.system.crs() };
        let current = s.doc.results().is_some() && !s.doc.results_outdated();
        // Without values on the plan the results still tell the flow directions.
        let view = if self.show_results { self.view } else { ResultView { labels: false, links: None, nodes: None, ..self.view } };
        o.results = current.then_some(ResultView { period: (self.now || !self.show_results).then_some(s.doc.period), ..view });
        let (model, crs, map) = (s.doc.model().clone(), s.doc.crs(), self.map.clone());
        let (net, sewer) = (s.doc.epanet_results().cloned(), s.doc.swmm_results().cloned());
        let path = path.to_owned();
        self.done = None;
        self.task = Some(Task::spawn(&s.ctx, "Drawing the plan", move |job: &Job| {
            let (crs, map) = (crs.as_ref(), map.as_deref());
            let d = match &model {
                Model::Epanet(m) => dxf::export_epanet(m, net.as_deref().filter(|_| current), crs, map, &o, job),
                Model::Swmm(m) => dxf::export_swmm(m, sewer.as_deref().filter(|_| current), crs, map, &o, job),
            }
            .map_err(|e| e.to_string())?;
            write_atomic(&path, &d.data).map_err(|e| e.to_string())?;
            Ok((path.file_name().unwrap_or_default().to_string_lossy().into_owned(), DxfDrawing { data: Vec::new(), ..d }))
        }));
    }

    fn content(&mut self, ui: &mut Ui, s: &mut State) {
        let (o, epanet) = (&mut self.o, s.doc.is_epanet());
        section(ui, if epanet { "Along pipes" } else { "Along conduits" });
        ui.horizontal_wrapped(|ui| {
            let l = &mut o.pipe_labels;
            ui.checkbox(&mut l.id, "Name");
            ui.checkbox(&mut l.diameter, "Diameter");
            ui.checkbox(&mut l.length, "Length");
            if !epanet {
                ui.checkbox(&mut l.slope, "Slope");
            }
            ui.checkbox(&mut l.material, "Material");
        });
        section(ui, "At nodes");
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut o.node_labels.id, "Name");
            ui.checkbox(&mut o.node_labels.levels, "Levels");
        });
        section(ui, "Drawing");
        switch(ui, &mut o.flow_arrows, "Flow direction");
        if !epanet {
            switch(ui, &mut o.subcatchments, "Subcatchments");
        }
        switch(ui, &mut o.layers_by_diameter, "One layer for each pipe size");
        if self.map.is_some() {
            switch(ui, &mut o.roads, "Streets from the street map");
            switch(ui, &mut o.buildings, "Buildings from the street map");
        }
        property(ui, "Coordinates", |ui| {
            segmented(ui, &mut self.own_system, &[(true, "As in the project"), (false, "Another system")])
        });
        if !self.own_system {
            self.system.show(ui, "dxf-crs", false, None);
        }
        if s.doc.crs().is_none() {
            message(ui, Severity::Info, "The project has no coordinate system: the drawing keeps the project's coordinates.");
            if ui.add(Button::flat("Set coordinate system…")).clicked() {
                s.send(Command::Coordinates);
            }
        }
    }

    fn sheet(&mut self, ui: &mut Ui) {
        let o = &mut self.o;
        switch(ui, &mut o.sheet, "Title block, legend, north arrow and scale bar");
        switch(ui, &mut o.grid, "Coordinate grid");
        switch(ui, &mut o.boq, "Bill of quantities beside the plan");
        property(ui, "Scale 1 :", |ui| fields::optional(ui, "scale", &mut o.scale, "automatic", "", 1.0..=1e6));
        property(ui, "Text height on paper", |ui| fields::number(ui, "text", &mut o.text_mm, "mm", 0.5..=20.0));
        section(ui, "Title block");
        let t = &mut o.title;
        for (name, value) in [
            ("Project", &mut t.project),
            ("Drawing", &mut t.drawing),
            ("Number", &mut t.number),
            ("Prepared by", &mut t.prepared_by),
            ("Checked by", &mut t.checked_by),
            ("Date", &mut t.date),
        ] {
            property(ui, name, |ui| fields::text(ui, ("title", name), value, "not stated"));
        }
    }

    fn results(&mut self, ui: &mut Ui, s: &State) {
        let usable = s.doc.results().is_some() && !s.doc.results_outdated();
        if !usable {
            message(ui, Severity::Info, "Run the simulation to draw its results.");
            return;
        }
        switch(ui, &mut self.show_results, "Draw results");
        if !self.show_results {
            return;
        }
        let epanet = s.doc.is_epanet();
        property(ui, "Values", |ui| {
            let now = s.doc.results().map_or(String::new(), |r| format!("At {}", r.time_label(s.doc.period)));
            segmented(ui, &mut self.now, &[(false, "Extremes of the run"), (true, now.as_str())])
        });
        let v = &mut self.view;
        switch(ui, &mut v.labels, "Print the values");
        let links: &[LinkResult] = if epanet {
            &[LinkResult::Flow, LinkResult::Velocity, LinkResult::UnitHeadloss]
        } else {
            &[LinkResult::Flow, LinkResult::Velocity, LinkResult::Fullness]
        };
        let nodes: &[NodeResult] = if epanet {
            &[NodeResult::Pressure, NodeResult::Head]
        } else {
            &[NodeResult::Depth, NodeResult::Head, NodeResult::Flooding]
        };
        property(ui, "Colour of links", |ui| {
            let all = std::iter::once(None).chain(links.iter().copied().map(Some));
            choice(ui, "links", &mut v.links, all, |l| l.map_or("Not coloured".into(), |l| l.to_string()))
        });
        property(ui, "Colour of nodes", |ui| {
            let all = std::iter::once(None).chain(nodes.iter().copied().map(Some));
            choice(ui, "nodes", &mut v.nodes, all, |n| n.map_or("Not coloured".into(), |n| n.to_string()))
        });
    }

    /// Additions to the drawing only; the network itself stays as it is.
    fn proposals(&mut self, ui: &mut Ui) {
        ui.label("Drawn on layers of their own and counted. They are not added to the network.");
        let r = &mut self.o.proposals;
        let mut on = r.hydrants.is_some();
        if switch(ui, &mut on, "Hydrants").changed() {
            r.hydrants = on.then_some(HydrantRule { reach_m: 100.0, min_main_mm: 80.0 });
        }
        if let Some(h) = &mut r.hydrants {
            property(ui, "Farthest from a hydrant", |ui| fields::number(ui, "reach", &mut h.reach_m, "m", 5.0..=1000.0));
            property(ui, "Smallest main", |ui| fields::number(ui, "hydrant-main", &mut h.min_main_mm, "mm", 0.0..=3000.0));
        }
        let mut on = r.isolation_valves_from_mm.is_some();
        if switch(ui, &mut on, "Shut-off valves at junctions of three or more mains").changed() {
            r.isolation_valves_from_mm = on.then_some(100.0);
        }
        if let Some(v) = &mut r.isolation_valves_from_mm {
            property(ui, "Smallest main", |ui| fields::number(ui, "valve-main", v, "mm", 0.0..=3000.0));
        }
        if self.map.is_none() {
            message(ui, Severity::Info, "Service pipes need the buildings of a network generated from the street map in this session.");
            return;
        }
        let mut on = r.services.is_some();
        if switch(ui, &mut on, "Service pipes to buildings").changed() {
            r.services = on.then_some(ServiceRule { diameter_mm: 32.0, max_length_m: 50.0 });
        }
        if let Some(x) = &mut r.services {
            property(ui, "Diameter", |ui| fields::number(ui, "service", &mut x.diameter_mm, "mm", 10.0..=300.0));
            property(ui, "Longest pipe", |ui| fields::number(ui, "service-length", &mut x.max_length_m, "m", 1.0..=1000.0));
        }
        message(ui, Severity::Info, "Distances and sizes are starting values without a standard behind them: enter those of your project.");
    }
}

fn outcome(ui: &mut Ui, d: &Written) {
    match d {
        Ok((file, d)) => {
            let mut text = format!("Saved {file} at scale 1 : {}, {} labels", super::costs::grouped(d.scale, 0), d.labels);
            if d.labels_left_out > 0 {
                text += &format!("; {} found no free place", d.labels_left_out);
            }
            message(ui, Severity::Ok, text);
            let p = &d.proposals;
            if p.hydrants + p.isolation_valves + p.service_pipes > 0 {
                let text = format!(
                    "Proposed: {} hydrants, {} shut-off valves, {} service pipes ({:.0} m)",
                    p.hydrants, p.isolation_valves, p.service_pipes, p.service_length_m
                );
                message(ui, Severity::Info, text);
            }
            super::remarks(ui, &d.notes);
        }
        Err(e) => _ = message(ui, Severity::Alarm, e.as_str()),
    }
}

impl DialogView for ExportDxf {
    fn name(&self) -> &'static str {
        TITLE
    }

    fn show(&mut self, ctx: &Context, s: &mut State) -> bool {
        if let Some(path) = s.take_file(TITLE) {
            self.start(s, &path);
        }
        if let Some(r) = self.task.as_mut().and_then(Task::poll) {
            let cancelled = self.task.take().is_some_and(|t| t.is_cancelled());
            self.done = (!cancelled).then(|| r.and_then(|r| r));
        }
        let ready = self.task.is_none() && (self.own_system || self.system.crs().is_some());
        let action = Dialog::new(TITLE, Icon::ROUTE_EXPORT, [600.0, 620.0]).accept("Save as…", ready).stays_open().show(ctx, |ui| {
            if let Some(t) = &self.task {
                progress(ui, t.progress(), &t.title);
                if ui.add(Button::new("Stop")).clicked() {
                    t.cancel();
                }
            }
            if let Some(d) = &self.done {
                outcome(ui, d);
            }
            let all = [
                (Tab::Content, None, "Plan"),
                (Tab::Sheet, None, "Sheet"),
                (Tab::Results, None, "Results"),
                (Tab::Proposals, None, "Proposals"),
            ];
            tabs(ui, &mut self.tab, &all);
            ui.add_space(4.0);
            match self.tab {
                Tab::Content => self.content(ui, s),
                Tab::Sheet => self.sheet(ui),
                Tab::Results => self.results(ui, s),
                Tab::Proposals => self.proposals(ui),
            }
        });
        match action {
            DialogAction::Accept => {
                s.ask_save(TITLE, format!("{}.dxf", s.doc.file_stem()), FILES, |s, path| s.chosen_file = Some((TITLE, path)));
                true
            }
            DialogAction::Close => false,
            DialogAction::None => true,
        }
    }
}
