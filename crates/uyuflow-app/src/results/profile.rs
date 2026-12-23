//! Longitudinal profiles along stored paths.

use std::collections::HashSet;

use egui::{Align, Align2, Layout, Popup, PopupAnchor, PopupCloseBehavior, RichText, ScrollArea, Sense, Tooltip, Ui, vec2};
use openbridge_egui::{Button, Icon, Severity, choice, palette, semibold, tag};
use uyuflow_core::series::finite_range;
use uyuflow_core::swmm::results::{SwmmLinkParameter, SwmmNodeParameter};

use super::data::{Clock, Quantity, class, limits};
use super::path::{Graph, Path};
use super::plot::{Pen, decimals, fixed, window, zoom};
use super::section::{Condition, Levels, Row, Section, rows, summary};
use super::sheet::{Content, Track};
use super::{export, export_menu, facts, hint};
use crate::canvas::symbology::Field;
use crate::document::Document;
use crate::element::{Element, Kind};
use crate::state::{Highlight, Pick, State};
use crate::vector;

/// Question that the map is asked to answer.
const PICK: &str = "profile";

/// Node picked on the map next.
#[derive(Debug, Clone, PartialEq)]
enum Ask {
    Start,
    End(Element),
    /// The current path goes on to this node.
    Extension,
}

#[derive(PartialEq)]
struct Key {
    serial: u64,
    revision: u64,
    path: Path,
    tracks: Vec<Quantity>,
}

pub struct ProfileView {
    paths: Vec<Path>,
    current: usize,
    graph: Graph,
    graph_revision: Option<u64>,
    asking: Option<Ask>,
    /// Why the last attempt gave no path.
    problem: Option<String>,
    energy: bool,
    envelope: bool,
    /// Lines of the table that the user switched on or off.
    rows: Vec<(Row, bool)>,
    show_tracks: bool,
    /// Tracks chosen by the user; the usual ones otherwise.
    chosen: Option<Vec<Quantity>>,
    zoom: Option<(f64, f64)>,
    key: Option<Key>,
    section: Section,
    tracks: Vec<Track>,
    levels: Option<Levels>,
    /// Period of `levels` and of the values in the tracks.
    period: Option<usize>,
}

impl Default for ProfileView {
    fn default() -> Self {
        Self {
            paths: Vec::new(), current: 0, graph: Graph::default(), graph_revision: None, asking: None, problem: None, energy: false,
            envelope: true, rows: Vec::new(), show_tracks: false, chosen: None, zoom: None, key: None, section: Section::default(),
            tracks: Vec::new(), levels: None, period: None,
        }
    }
}

impl ProfileView {
    pub fn show(&mut self, ui: &mut Ui, s: &mut State) {
        ui.set_min_size(ui.available_size());
        self.renew(&s.doc);
        self.receive(s);
        if self.paths.is_empty() || self.asking.is_some() {
            self.begin(ui, s);
            return;
        }
        self.current = self.current.min(self.paths.len() - 1);
        self.toolbar(ui, s);
        let Some(path) = self.paths.get(self.current).cloned() else { return };
        ui.add_space(2.0);
        if !self.graph.holds(&path) {
            hint(ui, &format!("{} is no longer connected. Remove this profile or undo the change.", path.name()));
            return;
        }
        self.update(&s.doc, path);
        self.drawing(ui, s);
    }

    /// Makes a profile from the selected links or nodes, or asks for its nodes on the map.
    pub fn start_from_selection(&mut self, s: &mut State) {
        self.renew(&s.doc);
        self.problem = None;
        let links = s.doc.selection.iter().filter(|e| e.kind.is_link());
        let nodes: Vec<&Element> = s.doc.selection.iter().filter(|e| e.kind.is_node()).collect();
        let found = match nodes[..] {
            _ if links.clone().next().is_some() => {
                let path = self.graph.chain(links);
                if path.is_none() {
                    self.problem = Some("The selected links do not form one line without branches.".into());
                }
                path
            }
            [a, b] => {
                let path = self.graph.between(a, b);
                if path.is_none() {
                    self.problem = Some(format!("{} and {} are not connected.", a.id, b.id));
                }
                path
            }
            [a] => {
                // Sewers have an obvious end; mains do not.
                let path = self.graph.to_outfall(a).filter(|p| !p.links.is_empty());
                if path.is_none() {
                    self.ask(s, Ask::End(a.clone()));
                }
                path
            }
            [] => {
                self.ask(s, Ask::Start);
                None
            }
            _ => {
                self.problem = Some("Select one or two nodes, or the links of one line.".into());
                None
            }
        };
        if let Some(path) = found {
            self.add(s, path);
        }
    }

    // --- Paths ---------------------------------------------------------------------------

    fn ask(&mut self, s: &mut State, ask: Ask) {
        let prompt = match &ask {
            Ask::Start => "Click the first node of the profile".into(),
            Ask::End(a) => format!("Click the last node of the profile from {}", a.id),
            Ask::Extension => "Click the node where the profile goes on".into(),
        };
        self.problem = None;
        s.pick = Some(Pick { prompt, accepts: Kind::is_node, key: PICK, result: None });
        self.asking = Some(ask);
    }

    /// Takes the node that was clicked on the map.
    fn receive(&mut self, s: &mut State) {
        let Some(ask) = self.asking.clone() else { return };
        let Some(pick) = s.pick.as_ref().filter(|p| p.key == PICK) else {
            // Cancelled, or another part of the program asks for something.
            self.asking = None;
            return;
        };
        let Some(e) = pick.result.clone() else { return };
        s.pick = None;
        self.asking = None;
        let extends = ask == Ask::Extension;
        let from = match ask {
            Ask::Start => return self.ask(s, Ask::End(e)),
            Ask::End(a) => a,
            Ask::Extension => match self.paths.get(self.current).and_then(|p| p.nodes.last()) {
                Some(last) => last.clone(),
                None => return,
            },
        };
        match self.graph.between(&from, &e).filter(|p| !p.links.is_empty()) {
            Some(more) if extends => {
                let path = &mut self.paths[self.current];
                path.nodes.extend(more.nodes.into_iter().skip(1));
                path.links.extend(more.links);
                self.zoom = None;
                self.mark(s);
            }
            Some(path) => self.add(s, path),
            None if from == e => self.problem = Some("The first and the last node are the same.".into()),
            None => self.problem = Some(format!("{} and {} are not connected.", from.id, e.id)),
        }
        if let Some(problem) = self.problem.clone().filter(|_| !self.paths.is_empty()) {
            s.toast(Severity::Warning, problem);
        }
    }

    fn add(&mut self, s: &mut State, path: Path) {
        self.current = self.paths.iter().position(|p| *p == path).unwrap_or_else(|| {
            self.paths.push(path);
            self.paths.len() - 1
        });
        self.zoom = None;
        self.mark(s);
    }

    /// Shows the course of the profile on the map.
    fn mark(&self, s: &mut State) {
        let Some(path) = self.paths.get(self.current) else { return };
        let ids = |v: &[Element]| v.iter().map(|e| e.id.clone()).collect::<HashSet<_>>();
        s.highlight = Some(Highlight {
            title: format!("Profile {}", path.name()), severity: Severity::Info,
            nodes: ids(&path.nodes), links: ids(&path.links),
        });
    }

    /// Follows changes of the network.
    fn renew(&mut self, doc: &Document) {
        if self.graph_revision == Some(doc.revision()) {
            return;
        }
        self.graph = Graph::of(doc.model());
        self.graph_revision = Some(doc.revision());
        // A path whose ends are gone belongs to another project.
        self.paths.retain(|p| p.nodes.iter().any(|n| self.graph.knows(n)));
    }

    // --- Data ----------------------------------------------------------------------------

    /// Quantities on offer along the path, those of links first.
    fn offered(doc: &Document, path: &Path) -> Vec<Quantity> {
        let mut kinds: Vec<Kind> = path.links.iter().chain(&path.nodes).map(|e| e.kind).collect();
        let mut seen = HashSet::new();
        kinds.retain(|k| seen.insert(*k));
        // Pipes come before pumps and valves, whose status and setting say little along a line.
        kinds.sort_by_key(|k| (class(*k) != 1, !matches!(k, Kind::Pipe | Kind::Conduit)));
        let mut out = Vec::new();
        for q in kinds.into_iter().flat_map(|k| Quantity::computed(doc, k)) {
            if !out.contains(&q) && !matches!(q, Quantity::Status | Quantity::Setting) {
                out.push(q);
            }
        }
        out
    }

    fn usual(doc: &Document) -> Vec<Quantity> {
        use uyuflow_core::epanet::results::{LinkParameter as L, NodeParameter as N};
        use SwmmLinkParameter as S;
        let fields = if doc.is_epanet() {
            vec![Field::Node(N::Pressure), Field::Link(L::Flow), Field::Link(L::Velocity), Field::Link(L::UnitHeadloss)]
        } else {
            vec![Field::SwmmLink(S::Flow), Field::SwmmLink(S::Velocity), Field::Fullness, Field::SwmmLink(S::Capacity)]
        };
        fields.into_iter().map(Quantity::Map).collect()
    }

    fn update(&mut self, doc: &Document, path: Path) {
        let quantities = if self.show_tracks { self.chosen.clone().unwrap_or_else(|| Self::usual(doc)) } else { Vec::new() };
        let key = Key { serial: doc.results_serial, revision: doc.revision(), path, tracks: quantities };
        if self.key.as_ref() != Some(&key) {
            self.section = Section::of(doc, &key.path);
            let offered = Self::offered(doc, &key.path);
            self.tracks = key.tracks.iter().filter(|q| offered.contains(q)).map(|q| self.track(doc, &key.path, *q)).collect();
            self.key = Some(key);
            self.period = None;
        }
        if self.period == Some(doc.period) {
            return;
        }
        self.period = Some(doc.period);
        self.levels = self.section.levels(doc, doc.period);
        let Some(path) = self.key.as_ref().map(|k| &k.path) else { return };
        for t in &mut self.tracks {
            let elements = if t.of_links { &path.links } else { &path.nodes };
            let signs = self.section.reaches.iter().map(|r| if r.forward { 1.0 } else { -1.0 });
            let signed = t.of_links && t.quantity.is_signed_flow();
            t.values.clear();
            // Elements without the quantity have no span either.
            let value = |(e, span): (&Element, &Option<_>)| {
                span.and_then(|_| t.quantity.source(doc, e)?.at(doc.period)).unwrap_or(f64::NAN)
            };
            t.values.extend(elements.iter().zip(&t.spans).map(value));
            if signed {
                t.values.iter_mut().zip(signs).for_each(|(v, s)| *v *= s);
            }
        }
    }

    /// Velocity and losses mean something in pipes only; flow and quality go on through pumps and valves.
    fn applies(&self, doc: &Document, q: Quantity, i: usize, e: &Element) -> bool {
        use uyuflow_core::epanet::results::LinkParameter as L;
        use SwmmLinkParameter as S;
        let passes = matches!(q, Quantity::Map(Field::Link(L::Flow | L::Quality) | Field::SwmmLink(S::Flow) | Field::SwmmLinkQuality(_)));
        let pipe = e.kind.is_node() || self.section.reaches.get(i).is_some_and(|r| r.length.is_some());
        (pipe || passes) && Quantity::computed(doc, e.kind).contains(&q)
    }

    fn track(&self, doc: &Document, path: &Path, q: Quantity) -> Track {
        let of_links = path.links.iter().any(|e| Quantity::computed(doc, e.kind).contains(&q));
        let elements = if of_links { &path.links } else { &path.nodes };
        let (mut lo, mut hi) = (0.0_f64, 0.0_f64);
        let applies = |i: usize, e: &Element| self.applies(doc, q, i, e);
        let spans = elements.iter().enumerate().map(|(i, e)| {
            let sign = if of_links && q.is_signed_flow() && !self.section.reaches[i].forward { -1.0 } else { 1.0 };
            let source = applies(i, e).then(|| q.source(doc, e)).flatten()?;
            let span = finite_range(source.values().map(|v| v * sign))?;
            (lo, hi) = (lo.min(span.0), hi.max(span.1));
            Some(span)
        }).collect();
        if of_links && q == Quantity::Map(Field::SwmmLink(SwmmLinkParameter::Flow)) {
            // The flow of the full pipes belongs in the picture unless it is far from the flows.
            let full = self.section.reaches.iter().filter_map(|r| r.capacity).filter(|c| *c <= 2.5 * hi);
            hi = full.fold(hi, f64::max);
        }
        let common = |k: &Kind| matches!(k, Kind::Pipe | Kind::Conduit | Kind::Junction | Kind::Manhole);
        let kind = elements.iter().map(|e| e.kind).find(common);
        Track {
            quantity: q, title: q.name(doc), unit: q.unit(doc), of_links, values: Vec::new(), spans, range: (lo, hi),
            limits: kind.map(|k| limits(doc, q, k)).unwrap_or_default(),
        }
    }

    fn shown_rows(&self) -> Vec<Row> {
        let on = |r: &Row| self.rows.iter().find(|x| x.0 == *r).map_or(r.usual(), |x| x.1);
        Row::all(self.section.drainage).iter().copied().filter(on).collect()
    }

    // --- Controls ------------------------------------------------------------------------

    fn begin(&mut self, ui: &mut Ui, s: &mut State) {
        if s.doc.model().is_empty() {
            hint(ui, "Draw or open a network first.");
            return;
        }
        if let Some(pick) = s.pick.as_ref().filter(|_| self.asking.is_some()) {
            hint(ui, &format!("{} on the map.", pick.prompt));
            ui.vertical_centered(|ui| {
                if ui.add(Button::new("Cancel")).clicked() {
                    (s.pick, self.asking) = (None, None);
                }
            });
            return;
        }
        let text = if s.doc.is_epanet() {
            "A profile shows elevation and head along the pipes between two nodes."
        } else {
            "A profile shows ground, pipes and water level from a manhole to the outfall, or between two nodes."
        };
        let selected = s.doc.selection.iter().any(|e| e.kind.is_node() || e.kind.is_link());
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            hint(ui, self.problem.as_deref().unwrap_or(text));
            ui.vertical_centered(|ui| {
                let text = "Use the selection";
                let r = ui.add_enabled(selected, if selected { Button::raised(text) } else { Button::new(text) });
                if r.on_disabled_hover_text("Select one or two nodes, or the links of one line").clicked() {
                    self.start_from_selection(s);
                }
                if ui.add(if selected { Button::new("Pick two nodes") } else { Button::raised("Pick two nodes") }).clicked() {
                    self.ask(s, Ask::Start);
                }
            });
        });
    }

    fn toolbar(&mut self, ui: &mut Ui, s: &mut State) {
        ui.horizontal(|ui| {
            let narrow = ui.available_width() < 640.0;
            let before = self.current;
            let names: Vec<String> = self.paths.iter().map(Path::name).collect();
            ui.scope(|ui| {
                ui.set_max_width(if narrow { 130.0 } else { 190.0 });
                choice(ui, "profile path", &mut self.current, 0..names.len(), |i| names[*i].clone());
            });
            if self.current != before {
                self.zoom = None;
                self.mark(s);
            }
            let r = if narrow { ui.add(Button::icon_only(Icon::ROUTE, "Paths")) } else {
                ui.add(Button::flat("Path").trailing(Icon::CHEVRON_DOWN))
            };
            Popup::menu(&r).show(|ui| self.path_menu(ui, s));
            let r = if narrow { ui.add(Button::icon_only(Icon::CHART_DISPLAY_SETTINGS, "Show")) } else {
                ui.add(Button::flat("Show").trailing(Icon::CHEVRON_DOWN))
            };
            Popup::menu(&r).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| self.show_menu(ui));
            let r = if narrow { ui.add(Button::icon_only(Icon::TIME_SERIES, "Tracks")) } else {
                ui.add(Button::flat("Tracks").trailing(Icon::CHEVRON_DOWN))
            };
            let r = r.on_hover_text("Flow, velocity and other values below the profile");
            Popup::menu(&r).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| self.track_menu(ui, &s.doc));
            if ui.available_width() > 330.0 {
                ui.label(RichText::new(summary(&self.section)).color(palette(ui.ctx()).element_neutral));
            }
            let whole = Button::icon_only(Icon::SCREEN_FIT, "Show the whole profile (double-click)");
            if self.zoom.is_some() && ui.add(whole).clicked() {
                self.zoom = None;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if let Some(what) = export_menu(ui, self.key.is_some(), true) {
                    let time = self.levels.as_ref().and(s.doc.results()).and_then(|r| r.times().get(s.doc.period));
                    let clock = Clock::of(s.doc.simulated().unwrap_or(s.doc.model()), false);
                    let time = time.map_or(String::new(), |t| format!(", {}", clock.label(*t)));
                    let name = names.get(self.current).cloned().unwrap_or_default();
                    let title = format!("{}: profile {name}{time}", s.doc.file_stem());
                    let quantities: Vec<Quantity> = self.tracks.iter().map(|t| t.quantity).collect();
                    let table = rows(&s.doc, &self.section, self.levels.as_ref(), &quantities, s.doc.period);
                    export(s, what, "Profile", || self.picture(&title), || table);
                }
                if let Some(l) = &self.levels {
                    let count = |c| l.conditions.iter().filter(|x| **x == c).count();
                    for (c, severity, name) in [
                        (Condition::Surcharged, Severity::Warning, "surcharged"),
                        (Condition::Flooded, Severity::Alarm, "flooded"),
                        (Condition::Suction, Severity::Alarm, "below zero pressure"),
                    ] {
                        let n = count(c);
                        if n > 0 && ui.available_width() > 90.0 {
                            tag(ui, severity, &format!("{n} {name}")).on_hover_text("Nodes of this profile at the time on the map");
                        }
                    }
                }
            });
        });
    }

    fn path_menu(&mut self, ui: &mut Ui, s: &mut State) {
        let selected = s.doc.selection.iter().any(|e| e.kind.is_node() || e.kind.is_link());
        if ui.button("New from two nodes…").clicked() {
            self.ask(s, Ask::Start);
        }
        let r = ui.add_enabled(selected, egui::Button::new("New from the selection"));
        if r.on_disabled_hover_text("Select one or two nodes, or the links of one line").clicked() {
            self.start_from_selection(s);
            if let Some(problem) = self.problem.take() {
                s.toast(Severity::Warning, problem);
            }
        }
        ui.separator();
        if ui.button("Extend to another node…").clicked() {
            self.ask(s, Ask::Extension);
        }
        if ui.button("Reverse direction").clicked() {
            self.paths[self.current] = self.paths[self.current].reversed();
            self.zoom = None;
        }
        if ui.button("Show on map").clicked() {
            self.mark(s);
        }
        ui.separator();
        if ui.button(format!("Remove {}", self.paths[self.current].name())).clicked() {
            self.paths.remove(self.current);
            (self.zoom, self.key) = (None, None);
            s.highlight = None;
        }
    }

    fn show_menu(&mut self, ui: &mut Ui) {
        ui.label(semibold("Lines"));
        ui.checkbox(&mut self.energy, "Energy line").on_hover_text("Water level or head plus the velocity head v²/2g");
        let name = if self.section.drainage { "Highest level of the run" } else { "Range over the run" };
        ui.checkbox(&mut self.envelope, name);
        ui.label(semibold("Table"));
        let shown = self.shown_rows();
        for row in Row::all(self.section.drainage) {
            let mut on = shown.contains(row);
            if ui.checkbox(&mut on, row.title(&self.section)).changed() {
                self.rows.retain(|r| r.0 != *row);
                self.rows.push((*row, on));
            }
        }
    }

    fn track_menu(&mut self, ui: &mut Ui, doc: &Document) {
        let Some(path) = self.paths.get(self.current) else { return };
        let offered = Self::offered(doc, path);
        if offered.is_empty() {
            ui.small("Run the simulation to see flow and velocity along the path.");
        }
        let mut chosen = if self.show_tracks { self.chosen.clone().unwrap_or_else(|| Self::usual(doc)) } else { Vec::new() };
        if !offered.is_empty() {
            let mut on = self.show_tracks;
            if ui.checkbox(&mut on, semibold("Show tracks")).changed() {
                self.show_tracks = on;
            }
            ui.separator();
        }
        let mut group = None;
        for q in &offered {
            let links = path.links.iter().any(|e| Quantity::computed(doc, e.kind).contains(q));
            if group.replace(links) != Some(links) {
                ui.label(semibold(if links { "Links" } else { "Nodes" }));
            }
            let mut on = chosen.contains(q);
            if ui.checkbox(&mut on, q.name(doc)).changed() {
                if on { chosen.push(*q) } else { chosen.retain(|x| x != q) }
                // Always in the order of the menu.
                chosen.sort_by_key(|q| offered.iter().position(|o| o == q));
                (self.show_tracks, self.chosen) = (!chosen.is_empty(), Some(chosen.clone()).filter(|c| !c.is_empty()));
            }
        }
    }

    // --- Drawing -------------------------------------------------------------------------

    fn content<'a>(&'a self, rows: &'a [Row], least: f32) -> Content<'a> {
        Content {
            section: &self.section, levels: self.levels.as_ref(), rows, tracks: &self.tracks, energy: self.energy,
            envelope: self.envelope, least,
        }
    }

    fn drawing(&mut self, ui: &mut Ui, s: &mut State) {
        let rows = self.shown_rows();
        ScrollArea::vertical().id_salt("profile").auto_shrink([false, false]).show(ui, |ui| {
            let pen = Pen::new(ui, palette(ui.ctx()).container_background);
            let width = ui.available_width() - 8.0;
            // A low panel shows the section first; the table follows below.
            let section = (ui.available_height() * 0.65).clamp(90.0, 150.0);
            let least = self.content(&rows, section).least_height(&pen, width, self.zoom);
            let (rect, r) = ui.allocate_exact_size(vec2(width, ui.available_height().max(least)), Sense::click_and_drag());
            let name = self.paths.get(self.current).map(Path::name).unwrap_or_default();
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, format!("Profile {name}")));
            let content = self.content(&rows, section);
            let f = content.layout(&pen, rect, self.zoom);
            let inside = |p: &egui::Pos2| (f.x.px[0] - 8.0..=f.x.px[1] + 8.0).contains(&p.x);
            let at = r.hover_pos().filter(inside).map(|p| f.x.value(p.x).clamp(0.0, self.section.width()));
            content.paint(ui, &pen, &f, at);
            let all = (0.0, self.section.width());
            let mut view = self.zoom;
            if let Some(x) = at {
                let near = self.near(x, 8.0 / f.x.scale());
                self.tooltip(ui, &s.doc, x, near);
                view = zoom(ui, x, all, view, all.1 * 0.01, f.section.width());
                if r.clicked() {
                    let path = &self.paths[self.current];
                    let e = near.map_or_else(|i| path.links.get(i), |i| path.nodes.get(i));
                    if let Some(e) = e.cloned() {
                        s.reveal(e);
                    }
                }
            }
            if r.dragged() && let Some((lo, hi)) = view {
                view = window(lo - f64::from(r.drag_delta().x) / f.x.scale(), hi - lo, all);
            }
            self.zoom = if r.double_clicked() { None } else { view };
        });
    }

    /// The node within `reach` of a place, or the link there.
    fn near(&self, x: f64, reach: f64) -> Result<usize, usize> {
        let n = &self.section.stations;
        let next = n.partition_point(|s| s.x < x);
        let close = |i: &usize| n.get(*i).is_some_and(|s| (s.x - x).abs() <= reach.max(s.width / 2.0));
        let found = [next.checked_sub(1), Some(next)].into_iter().flatten().filter(close);
        found.min_by(|a, b| (n[*a].x - x).abs().total_cmp(&(n[*b].x - x).abs())).ok_or(next.saturating_sub(1).min(n.len().saturating_sub(2)))
    }

    fn tooltip(&self, ui: &Ui, doc: &Document, x: f64, near: Result<usize, usize>) {
        let (s, l) = (&self.section, self.levels.as_ref());
        let unit = s.length_unit;
        let Some(path) = self.paths.get(self.current) else { return };
        let mut lines: Vec<(String, String)> = Vec::new();
        let mut add = |name: &str, v: Option<f64>, unit: &str| {
            if let Some(v) = v.filter(|v| v.is_finite()) {
                lines.push((name.to_owned(), format!("{} {unit}", fixed(v, 2)).trim_end().to_owned()));
            }
        };
        let (element, note) = match near {
            Ok(i) => {
                let Some(n) = s.stations.get(i) else { return };
                let head = l.map(|l| l.heads[i]);
                add("Distance", Some(n.chainage), unit);
                if s.drainage {
                    add("Ground", n.ground, unit);
                    add("Invert", n.bottom, unit);
                    add("Water level", head, unit);
                    add("Water depth", head.zip(n.bottom).map(|(h, b)| h - b), unit);
                    add("Highest level", n.heads.map(|h| h.1), unit);
                    let q = Quantity::Map(Field::SwmmNode(SwmmNodeParameter::Flooding));
                    let spill = q.source(doc, &n.element).and_then(|q| q.at(doc.period)).filter(|v| *v > 0.0);
                    add("Flooding", spill, &q.unit(doc));
                } else {
                    add("Elevation", n.bottom, unit);
                    add("Head", head, unit);
                    add(if n.rim.is_some() { "Water depth" } else { "Pressure head" }, head.zip(n.bottom).map(|(h, b)| h - b), unit);
                    add("Lowest head", n.heads.map(|h| h.0), unit);
                }
                let note = match l.map(|l| l.conditions[i]) {
                    Some(Condition::Surcharged) => "Surcharged: the water stands above the pipes.",
                    Some(Condition::Flooded) => "Flooded: water leaves at the top.",
                    Some(Condition::Suction) => "Negative pressure: the head lies below the pipe.",
                    _ => "",
                };
                (path.nodes.get(i), note.to_owned())
            }
            Err(i) => {
                let (Some(r), Some(a), Some(b)) = (s.reaches.get(i), s.stations.get(i), s.stations.get(i + 1)) else { return };
                let t = if b.x > a.x { (x - a.x) / (b.x - a.x) } else { 0.0 };
                let on = |v: [f64; 2]| v[0] + t * (v[1] - v[0]);
                add("Distance", Some(on([a.chainage, b.chainage])), unit);
                add("Slope", r.slope.map(|v| v * 100.0), "%");
                add(if s.drainage { "Invert" } else { "Elevation" }, r.inverts.map(on), unit);
                if let Some(l) = l {
                    add(if s.drainage { "Water level" } else { "Head" }, Some(on(l.water[i])), unit);
                    add("Velocity head", r.length.is_some().then_some(l.energy[i][0] - l.water[i][0]), unit);
                }
                add("Full pipe flow", r.capacity, &Quantity::Map(Field::SwmmLink(SwmmLinkParameter::Flow)).unit(doc));
                let back = self.tracks.iter().any(|t| t.quantity.is_signed_flow() && t.values.get(i).is_some_and(|v| *v < 0.0));
                (path.links.get(i), if back { "Negative: against the direction of the profile.".to_owned() } else { String::new() })
            }
        };
        for t in &self.tracks {
            let i = match near {
                _ if t.of_links => near.unwrap_or_else(|i| i).min(s.reaches.len().saturating_sub(1)),
                Ok(i) => i,
                Err(_) => continue,
            };
            // The value of a link would be ambiguous at a node.
            if t.of_links && near.is_ok() {
                continue;
            }
            if let Some(v) = t.values.get(i).filter(|v| v.is_finite()) {
                let d = decimals(t.range.0.abs().max(t.range.1));
                lines.push((t.title.clone(), format!("{} {}", fixed(*v, d), t.unit).trim_end().to_owned()));
            }
        }
        let Some(element) = element else { return };
        let size = near.err().and_then(|i| s.reaches.get(i)).map(|r| match &r.shape {
            Some(shape) if *shape != r.size => format!("{shape} {}", r.size),
            _ => r.size.clone(),
        });
        Tooltip::always_open(ui.ctx().clone(), ui.layer_id(), ui.scope_id().with("values"), PopupAnchor::Pointer).gap(16.0).show(|ui| {
            ui.spacing_mut().item_spacing = vec2(12.0, 1.0);
            ui.spacing_mut().interact_size.y = 0.0;
            ui.label(semibold(element.title()));
            if let Some(size) = size.filter(|s| !s.is_empty()) {
                ui.small(size);
            }
            facts(ui, &lines);
            if !note.is_empty() {
                ui.small(note);
            }
        });
    }

    /// Drawing for paper of the part in view.
    fn picture(&self, title: &str) -> String {
        let rows = self.shown_rows();
        let content = self.content(&rows, 150.0);
        let mut size = vec2(1400.0, 900.0);
        let mut svg = String::new();
        // The first pass finds the height, which depends on the fonts.
        for _ in 0..2 {
            let mut height = 0.0;
            svg = vector::draw(size, &|_| None, |ui| {
                let area = ui.max_rect().shrink(16.0);
                let pen = Pen::new(ui, palette(ui.ctx()).frame_primary);
                pen.painter.text(area.min, Align2::LEFT_TOP, title, pen.bold.clone(), pen.p.element_active);
                let body = area.with_min_y(area.top() + 26.0);
                height = content.least_height(&pen, body.width(), self.zoom) + 300.0;
                content.paint(ui, &pen, &content.layout(&pen, body, self.zoom), None);
            });
            size.y = height;
        }
        svg
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::results::view_tests::{large, save_picture, simulated};

    fn view(doc: &Document, path: Path) -> ProfileView {
        let mut v = ProfileView { show_tracks: true, energy: true, ..Default::default() };
        v.renew(doc);
        v.paths.push(path.clone());
        v.update(doc, path);
        v
    }

    #[test]
    fn tracks_follow_the_direction_of_the_path() {
        let mut doc = simulated("SWMM showcase");
        doc.period = 7;
        let down = Graph::of(doc.model()).to_outfall(&Element::new(Kind::Manhole, "MH1")).unwrap();
        let (a, b) = (view(&doc, down.clone()), view(&doc, down.reversed()));
        let titles: Vec<&str> = a.tracks.iter().map(|t| t.title.as_str()).collect();
        assert_eq!(titles, ["Flow", "Velocity", "Fullness (d/D)", "Capacity used"]);
        let n = down.links.len();
        for i in 0..n {
            assert_eq!(a.tracks[0].values[i], -b.tracks[0].values[n - 1 - i]);
            assert_eq!(a.tracks[2].values[i], b.tracks[2].values[n - 1 - i]);
            let (lo, hi) = a.tracks[0].spans[i].unwrap();
            assert!((lo..=hi).contains(&a.tracks[0].values[i]));
        }
        let r = doc.swmm_results().unwrap();
        assert!((a.tracks[2].values[1] - r.link_fullness("C2", 7).unwrap()).abs() < 1e-9);
        save_picture("profile-swmm-export", &a.picture("Showcase: profile MH1 – OUT1"));
    }

    #[test]
    fn the_nearest_element_is_named() {
        let doc = simulated("SWMM showcase");
        let v = view(&doc, Graph::of(doc.model()).to_outfall(&Element::new(Kind::Manhole, "MH1")).unwrap());
        assert_eq!((v.near(146.0, 5.0), v.near(100.0, 5.0), v.near(0.0, 5.0)), (Ok(1), Err(0), Ok(0)));
        assert_eq!(v.near(v.section.width() - 20.0, 5.0), Err(v.section.reaches.len() - 1));
    }

    #[test]
    fn mains_are_drawn_with_their_pressure() {
        let doc = simulated("EPANET showcase");
        let g = Graph::of(doc.model());
        let path = g.between(&Element::new(Kind::Reservoir, "R_WTP"), &Element::new(Kind::Junction, "J8")).unwrap();
        let v = view(&doc, path);
        assert!(!v.tracks[0].of_links && v.tracks[1].of_links);
        // The reservoir has no pressure and the pump no velocity, but the pump has a flow.
        assert!(v.tracks[0].values[0].is_nan() && v.tracks[2].values[0].is_nan() && v.tracks[1].values[0] > 0.0);
        save_picture("profile-epanet-export", &v.picture("Showcase: profile R_WTP – J8"));
    }

    #[test]
    fn playing_a_long_profile_is_quick() {
        let mut doc = large();
        let path = Graph::of(doc.model()).between(&Element::new(Kind::Reservoir, "R"), &Element::new(Kind::Junction, "J4999")).unwrap();
        let mut v = view(&doc, path.clone());
        let clock = std::time::Instant::now();
        for p in 0..doc.results().unwrap().periods() {
            doc.period = p;
            v.update(&doc, path.clone());
        }
        println!("Profile, 150 nodes, 200 periods: {:?}", clock.elapsed());
        assert!(clock.elapsed().as_secs() < 5);
    }
}
