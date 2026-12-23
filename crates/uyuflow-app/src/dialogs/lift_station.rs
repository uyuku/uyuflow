use std::sync::Arc;

use egui::{Align, Context, Layout, RichText, ScrollArea, Ui, vec2};
use egui_extras::{Column, TableBuilder};
use openbridge_egui::{
    Button, Dialog, DialogAction, Icon, Severity, choice, message, metrics_of, palette, property, readout, section, segmented,
    semibold, switch, tabs, tag,
};
use uyuflow_core::analysis::standards::Criterion;
use uyuflow_core::swmm::lift_station::{
    self as ls, Charts, CostComparison, DeepReach, EfficiencyPoint, Finding, Hydraulics, InputRow, LiftReference, LiftStationSpec,
    MATERIALS, MissingInput, NoDuty, NpshInput, PipeOption, PumpCurve, PumpPoint, Site, Suggestion, SurgeInput, Verification,
};
use uyuflow_core::swmm::model::{ForceMainEquation, SwmmCurveType, SwmmModel};
use uyuflow_core::util::fmt_trim;

use super::DialogView;
use super::costs::money;
use super::pump_diagram;
use crate::document::Model;
use crate::element::{Element, Kind};
use crate::fields;
use crate::state::State;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Tab {
    Pipe,
    Pumps,
    Well,
    Extra,
}

impl Tab {
    /// Where a missing input is entered.
    fn of(field: &str) -> Self {
        match field {
            "pumpCurve" | "dutyPumpCount" | "numberOfPumps" | "maxStartsPerHour" => Self::Pumps,
            "wetWellPlanAreaM2" | "startDepthMeters" | "stopDepthMeters" | "minimumSubmergenceMeters" => Self::Well,
            _ => Self::Pipe,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum View {
    Diagram,
    Checks,
    Inputs,
    Costs,
}

/// Everything derived from the inputs, computed once per change.
struct Outcome {
    missing: Vec<MissingInput>,
    findings: Vec<Finding>,
    hydraulics: Option<Hydraulics>,
    charts: Charts,
    inputs: Vec<InputRow>,
    suggestion: Suggestion,
    costs: Option<CostComparison>,
    simulated: Option<Verification>,
    /// Head for the design flow before a pump is chosen.
    needed_head_m: Option<f64>,
}

/// Designs a pumping station and builds it as SWMM objects.
pub struct LiftStation {
    spec: LiftStationSpec,
    /// Station of the model that is being changed; `None` for a new one.
    editing: Option<String>,
    /// Specification as it is in the model.
    built: Option<LiftStationSpec>,
    reach: DeepReach,
    cover_m: f64,
    tab: Tab,
    view: View,
    notes: Vec<(Severity, String)>,
    confirm_remove: bool,
    outcome: Option<(u64, LiftStationSpec, Outcome)>,
    /// Network of an unfinished automatic design that the station is meant for.
    designed: Option<Arc<SwmmModel>>,
}

fn severity(s: ls::Severity) -> Severity {
    match s {
        ls::Severity::Info => Severity::Info,
        ls::Severity::Warning => Severity::Caution,
        ls::Severity::Error => Severity::Alarm,
    }
}

fn is_well(k: Kind) -> bool {
    k.is_node() && k != Kind::Outfall
}

impl LiftStation {
    /// Opens the station the selection belongs to, else a new one at the selected node.
    pub fn new(s: &State) -> Self {
        let mut d = Self {
            spec: LiftStationSpec::default(),
            editing: None,
            built: None,
            reach: DeepReach::default(),
            cover_m: 1.0,
            tab: Tab::Pipe,
            view: View::Diagram,
            notes: Vec::new(),
            confirm_remove: false,
            outcome: None,
            designed: None,
        };
        let Some(m) = s.doc.swmm() else { return d };
        if let Some(c) = m.settings.design.resolve(Criterion::MainCover).value {
            d.cover_m = c;
        }
        let selected = s.doc.single_selection();
        let station = selected.and_then(|e| {
            m.lift_stations.iter().find(|r| {
                let pumps_or_main = r.pumps().any(|p| p == e.id) || r.force_main == e.id;
                if e.kind.is_node() { r.storage_node == e.id || r.manifold_node == e.id } else { e.kind.is_link() && pumps_or_main }
            })
        });
        match station.or(m.lift_stations.first().filter(|_| selected.is_none())) {
            Some(r) => d.edit(r.id().to_owned(), m),
            None => {
                d.start_new(m);
                if let Some(e) = selected.filter(|e| is_well(e.kind)) {
                    d.spec.wet_well_node = e.id.clone();
                }
            }
        }
        d
    }

    /// For a sewer that would become too deep in `designed`, the unfinished network of the auto-designer.
    /// The finished station goes back to it instead of into the project.
    pub fn for_design(s: &State, spec: LiftStationSpec, reach: DeepReach, designed: SwmmModel) -> Self {
        let note = "The levels are those of the automatic design. The station is built together with it.";
        Self {
            spec,
            editing: None,
            built: None,
            reach,
            designed: Some(designed.into()),
            notes: vec![(Severity::Info, note.into())],
            ..Self::new(s)
        }
    }

    fn start_new(&mut self, m: &SwmmModel) {
        self.spec = ls::suggest(m, &Site::default(), None, None).spec;
        self.spec.duty_pumps = None;
        self.spec.installed_pumps = None;
        (self.editing, self.built, self.confirm_remove) = (None, None, false);
        self.notes.clear();
    }

    fn edit(&mut self, id: String, m: &SwmmModel) {
        if let Some(r) = m.lift_stations.iter().find(|r| r.id() == id) {
            self.spec = r.spec.clone();
            self.built = Some(r.spec.clone());
            (self.editing, self.confirm_remove) = (Some(id), false);
            self.notes.clear();
        }
    }

    fn site(&self) -> Site {
        Site {
            node: self.spec.wet_well_node.clone(),
            discharge_node: self.spec.discharge_node.clone().unwrap_or_default(),
            peak_lps: self.spec.design_flow().unwrap_or(0.0),
            average_lps: self.spec.average_flow_lps,
            discharge_level: self.spec.discharge_level,
            route: self.spec.vertices.clone(),
            length_m: self.spec.length_m,
        }
    }

    fn compute(&self, s: &State, m: &SwmmModel) -> Outcome {
        let spec = &self.spec;
        let record = self.editing.as_ref().and_then(|id| m.lift_stations.iter().find(|r| r.id() == id));
        // Objects in the model are only judged against the specification they were built from.
        let unchanged = record.filter(|r| r.spec == *spec);
        let hydraulics = ls::evaluate(spec, m);
        // The losses of the compared diameters need the entered pipe data, not a proposal.
        let mut suggestion = ls::suggest(m, &self.site(), s.doc.crs().as_ref(), Some(spec));
        suggestion.notes.clear();
        let needed_head_m = spec.force_main(m.options.force_main).zip(spec.design_flow()).zip(suggestion.static_lift_m);
        Outcome {
            missing: ls::missing_inputs(spec, m),
            findings: unchanged.map_or_else(|| ls::audit(spec, m), |r| ls::review(r, m)),
            charts: hydraulics.as_ref().map(|h| ls::charts(spec, h)).unwrap_or_default(),
            inputs: ls::input_table(spec, m),
            costs: (self.reach.length_m > 0.0)
                .then(|| ls::compare_costs(&self.reach, spec, m, &m.settings.rates, self.cover_m)),
            simulated: unchanged.zip(s.doc.swmm_results().filter(|_| !s.doc.results_outdated())).and_then(|(r, x)| ls::verify(r, x)),
            needed_head_m: needed_head_m.map(|((main, q), lift)| main.head(lift - spec.stop_depth_m.unwrap_or(0.0), q)),
            hydraulics,
            suggestion,
        }
    }

    fn header(&mut self, ui: &mut Ui, m: &SwmmModel) {
        ui.horizontal(|ui| {
            let mut now = self.editing.clone();
            let ids = m.lift_stations.iter().map(|r| Some(r.id().to_owned()));
            let options: Vec<Option<String>> = std::iter::once(None).chain(ids).collect();
            ui.label("Station");
            ui.scope(|ui| {
                ui.set_max_width(260.0);
                choice(ui, "station", &mut now, options, |o| o.clone().unwrap_or_else(|| "New station".into()));
            });
            if now != self.editing {
                match now {
                    Some(id) => self.edit(id, m),
                    None => self.start_new(m),
                }
            }
            ui.label(RichText::new("Metric units, whatever the units of the project").small().color(palette(ui.ctx()).element_neutral));
        });
    }

    fn node_row(&mut self, ui: &mut Ui, s: &mut State, well: bool, needed: bool) {
        let label = if well { "Wet well at node" } else { "Discharge to node" };
        property(ui, label, |ui| {
            ui.horizontal(|ui| {
                let key = if well { "ls-well" } else { "ls-discharge" };
                if ui.add(Button::icon_only(Icon::PIN, format!("{label}: choose on the map"))).clicked() {
                    let accepts: fn(Kind) -> bool = if well { is_well } else { |k| k.is_node() };
                    s.ask_element(key, format!("{label}: click a node"), accepts);
                }
                let mut id = if well { self.spec.wet_well_node.clone() } else { self.spec.discharge_node.clone().unwrap_or_default() };
                if fields::text(ui, key, &mut id, if needed { "needed" } else { "" }) {
                    let id = id.trim().to_owned();
                    // Names are the same to SWMM in any case; the model's own spelling is kept.
                    let known = s.doc.swmm().and_then(|m| m.nodes().find(|n| n.id.eq_ignore_ascii_case(&id)).map(|n| n.id.to_owned()));
                    self.set_node(well, known.unwrap_or(id));
                }
            })
        });
    }

    fn set_node(&mut self, well: bool, id: String) {
        let d = &mut self.spec;
        if well {
            d.wet_well_node = id;
        } else {
            // The level belongs to the place where the force main ended before.
            d.discharge_level = d.discharge_level.filter(|_| d.discharge_node.as_ref() == Some(&id));
            d.discharge_node = Some(id).filter(|i| !i.is_empty());
        }
        // Belonged to the route between the old nodes.
        d.vertices.clear();
    }

    /// Fills empty fields from the map, the limits and another station.
    fn propose(&mut self, s: &State, m: &SwmmModel, from: Option<&str>) {
        let template = from.and_then(|id| m.lift_stations.iter().find(|r| r.id() == id)).map(|r| &r.spec);
        let got = ls::suggest(m, &self.site(), s.doc.crs().as_ref(), template);
        let d = &mut self.spec;
        d.length_m = d.length_m.or(got.spec.length_m);
        d.diameter_m = d.diameter_m.or(got.spec.diameter_m);
        d.fill_from(&got.spec);
        self.notes = got.notes.into_iter().map(|n| (Severity::Info, n)).collect();
    }

    fn pipe_tab(&mut self, ui: &mut Ui, s: &mut State, m: &SwmmModel, o: &Outcome) {
        let need = |f: &str| o.missing.iter().any(|q| q.required && q.field == f);
        section(ui, "Site");
        if self.editing.is_none() {
            property(ui, "Name", |ui| fields::text(ui, "ls-name", &mut self.spec.station_id, "needed"));
        }
        self.node_row(ui, s, true, need("wetWellNodeID"));
        self.node_row(ui, s, false, need("dischargeNodeID"));
        let num = Num { missing: &o.missing };
        let d = &mut self.spec;
        num.row(ui, "Design peak flow", "designFlowLPS", &mut d.design_flow_lps, "L/s", 0.001..=1e6);
        num.row(ui, "Average flow", "averageFlowLPS", &mut d.average_flow_lps, "L/s", 0.001..=1e6);
        if d.design_flow_lps.is_none() {
            num.row(ui, "Peaking factor", "peakingFactor", &mut d.peaking_factor, "", 1.0..=20.0);
        }
        num.hinted(ui, "Discharge level", &mut d.discharge_level, "node invert", "m", -500.0..=9000.0);
        property(ui, "Static lift", |ui| {
            segmented(ui, &mut d.lift_reference, &[(LiftReference::Invert, "Levels"), (LiftReference::DesignGround, "Ground")])
        });

        section(ui, "Force main");
        num.row(ui, "Length", "forceMainLengthMeters", &mut d.length_m, "m", 0.1..=1e6);
        let mut mm = d.diameter_m.map(|v| v * 1000.0);
        if num.row(ui, "Internal diameter", "forceMainDiameterMeters", &mut mm, "mm", 10.0..=5000.0) {
            d.diameter_m = mm.map(|v| v / 1000.0);
        }
        let hw = m.options.force_main == ForceMainEquation::HazenWilliams;
        property(ui, "Material", |ui| {
            let mut now = d.material.clone();
            let names = MATERIALS.iter().map(|x| Some(x.name.to_owned()));
            if choice(ui, "ls-material", &mut now, names, |x| x.clone().unwrap_or_else(|| "Choose".into())) {
                if let Some(x) = MATERIALS.iter().find(|x| Some(x.name) == now.as_deref()) {
                    d.roughness = Some(if hw { x.hazen_williams } else { x.roughness_mm });
                }
                d.material = now;
            }
        });
        let (label, unit, range) = if hw { ("Hazen-Williams C", "", 40.0..=160.0) } else { ("Roughness height", "mm", 0.0001..=20.0) };
        num.row(ui, label, "forceMainRoughness", &mut d.roughness, unit, range);
        num.row(ui, "Sum of loss coefficients", "minorLossK", &mut d.minor_k, "", 0.0..=1000.0);

        let mut copy: Option<Option<String>> = None;
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if ui.add(Button::new("Fill in proposals")).on_hover_text("Fills empty fields: length from the map, diameter from the velocity limits").clicked() {
                copy = Some(None);
            }
            for r in m.lift_stations.iter().filter(|r| Some(r.id()) != self.editing.as_deref()).take(4) {
                let b = Button::flat(format!("Copy pump and well of {}", r.id()));
                if ui.add(b).clicked() {
                    copy = Some(Some(r.id().to_owned()));
                }
            }
        });
        if let Some(from) = copy {
            self.propose(s, m, from.as_deref());
        }
        diameters(ui, &o.suggestion.pipes, &mut self.spec.diameter_m);

        let d = &mut self.spec;
        let settings = &m.settings.design;
        let hint = |c: Criterion| settings.resolve(c).value.map_or_else(|| "no value".into(), |v| fmt_trim(v, 2));
        section(ui, "Limits of this station");
        let num = Num { missing: &[] };
        num.hinted(ui, "Least velocity", &mut d.min_velocity, &hint(Criterion::MinForceMainVelocity), "m/s", 0.01..=10.0);
        num.hinted(ui, "Greatest velocity", &mut d.max_velocity, &hint(Criterion::MaxForceMainVelocity), "m/s", 0.01..=20.0);
        num.count(ui, "Least number of pumps", &mut d.min_pumps, &hint(Criterion::MinPumps), 1.0);
        num.count(ui, "Standby pumps", &mut d.standby_pumps, &hint(Criterion::StandbyPumps), 0.0);
        ui.label(RichText::new("Empty fields use the project's design settings.").small().color(palette(ui.ctx()).element_neutral));
    }

    fn pumps_tab(&mut self, ui: &mut Ui, m: &SwmmModel, o: &Outcome) {
        let num = Num { missing: &o.missing };
        let d = &mut self.spec;
        section(ui, "Pumps");
        num.count(ui, "Running together", &mut d.duty_pumps, "needed", 1.0);
        num.count(ui, "Installed, with standby", &mut d.installed_pumps, "not set", 1.0);
        property(ui, "Lead pump", |ui| switch(ui, &mut d.pumps_alternate, "Takes turns"));
        num.row(ui, "Starts allowed", "maxStartsPerHour", &mut d.max_starts_per_hour, "per hour", 0.1..=120.0);

        section(ui, "Head-flow curve of one pump");
        let mut replace: Option<PumpCurve> = None;
        ui.horizontal_wrapped(|ui| {
            let duty = d.design_flow().zip(o.needed_head_m).filter(|(_, h)| *h > 0.0);
            let share = f64::from(d.duty_pumps.unwrap_or(1).max(1));
            let b = Button::new("Estimate from duty point");
            let r = ui.add_enabled(duty.is_some(), b).on_disabled_hover_text("Enter the design flow and the force main first");
            if r.clicked()
                && let Some((q, h)) = duty
            {
                replace = Some(PumpCurve::from_duty_point(round3(q / share), round3(h)));
            }
            let usable = m.curves.iter().filter(|c| matches!(c.kind, SwmmCurveType::Pump3 | SwmmCurveType::Pump5));
            for c in usable.take(4) {
                if ui.add(Button::flat(format!("Use curve {}", c.id))).clicked() {
                    let (k, unit) = (m.options.flow_units.meters_per_length(), m.options.flow_units.flow_unit());
                    let mut p: Vec<(f64, f64)> = c.points.iter().map(|p| (round3(unit.to_lps(p.y)), round3(p.x * k))).collect();
                    p.sort_by(|a, b| a.0.total_cmp(&b.0));
                    replace = Some(PumpCurve { kind: c.kind, ..PumpCurve::new(&p) });
                }
            }
        });
        if replace.is_some() {
            d.pump_curve = replace;
        }
        let curve = d.pump_curve.get_or_insert_with(PumpCurve::default);
        if curve.assumed {
            message(ui, Severity::Caution, "This curve is an estimate from the duty point. Replace it with the data sheet of the chosen pump.");
        }
        let mut points: Vec<(f64, f64)> = curve.points.iter().map(|p| (p.flow_lps, p.head_m)).collect();
        if pairs(ui, "pump-curve", ["Flow, L/s", "Head, m"], &mut points) {
            curve.points = points.into_iter().map(|(flow_lps, head_m)| PumpPoint { flow_lps, head_m }).collect();
            curve.assumed = false;
        }
        num.hinted(ui, "Least allowed flow", &mut curve.min_flow_lps, "not set", "L/s", 0.0..=1e6);
        num.hinted(ui, "Greatest allowed flow", &mut curve.max_flow_lps, "not set", "L/s", 0.0..=1e6);
        property(ui, "Speed control", |ui| {
            let kinds = [(SwmmCurveType::Pump3, "Fixed speed"), (SwmmCurveType::Pump5, "Affinity laws")];
            segmented(ui, &mut curve.kind, &kinds)
        });
        if curve.points.is_empty() && *curve == PumpCurve::default() {
            d.pump_curve = None;
        }

        section(ui, "Efficiency and motor");
        let mut points: Vec<(f64, f64)> = d.efficiency.iter().map(|p| (p.flow_lps, p.percent)).collect();
        if pairs(ui, "pump-efficiency", ["Flow, L/s", "Efficiency, %"], &mut points) {
            d.efficiency = points.into_iter().map(|(flow_lps, percent)| EfficiencyPoint { flow_lps, percent }).collect();
        }
        num.hinted(ui, "Motor efficiency", &mut d.motor_efficiency_pct, "not set", "%", 1.0..=100.0);
        num.hinted(ui, "Motor reserve", &mut d.motor_margin_pct, "not set", "%", 0.0..=100.0);
        num.hinted(ui, "Rated motor power", &mut d.motor_rated_kw, "not set", "kW", 0.01..=1e5);
    }

    fn well_tab(&mut self, ui: &mut Ui, m: &SwmmModel, o: &Outcome) {
        let num = Num { missing: &o.missing };
        let d = &mut self.spec;
        section(ui, "Levels, as depth above the bottom");
        num.hinted(ui, "Bottom elevation", &mut d.bottom_level, "node invert", "m", -500.0..=9000.0);
        num.row(ui, "Pumps stop at", "stopDepthMeters", &mut d.stop_depth_m, "m", 0.01..=100.0);
        num.row(ui, "First pump starts at", "startDepthMeters", &mut d.start_depth_m, "m", 0.01..=100.0);
        if d.duty_pumps.is_some_and(|n| n > 1) {
            num.hinted(ui, "Next pump starts higher by", &mut d.lag_step_m, "0", "m", 0.0..=20.0);
        }
        num.row(ui, "Least submergence", "minimumSubmergenceMeters", &mut d.min_submergence_m, "m", 0.0..=20.0);
        section(ui, "Size");
        num.row(ui, "Plan area", "wetWellPlanAreaM2", &mut d.plan_area_m2, "m²", 0.01..=1e5);
        if d.plan_area_m2.is_none() {
            num.hinted(ui, "or active volume", &mut d.active_volume_m3, "not set", "m³", 0.001..=1e6);
        }
        let flow = o.hydraulics.as_ref().and_then(|h| h.lead_high.ok()).map(|p| p.flow_lps);
        let flow = flow.or_else(|| Some(d.design_flow()? / f64::from(d.duty_pumps.unwrap_or(1).max(1))));
        if let Some(v) = flow.zip(d.max_starts_per_hour).and_then(|(q, n)| ls::required_active_volume(q, n)) {
            let area = d.levels().map(|(stop, start)| v / (start - stop));
            let text = match area {
                Some(a) => format!("One pump needs {v:.2} m³ between start and stop level to stay within the allowed starts: {a:.2} m² plan area."),
                None => format!("One pump needs {v:.2} m³ between start and stop level to stay within the allowed starts."),
            };
            message(ui, Severity::Info, text);
            if let Some(a) = area.filter(|a| d.plan_area_m2.is_none_or(|p| p < *a - 1e-6))
                && ui.add(Button::new(format!("Use {:.2} m²", (a * 100.0).ceil() / 100.0))).clicked()
            {
                d.plan_area_m2 = Some((a * 100.0).ceil() / 100.0);
            }
        }
        if m.storage(&d.wet_well_node).is_some() && d.plan_area().is_none() {
            message(ui, Severity::Info, "Without an entry the shape of the existing storage unit is used.");
        }
    }

    fn extra_tab(&mut self, ui: &mut Ui) {
        let num = Num { missing: &[] };
        let d = &mut self.spec;
        section(ui, "Suction of dry-installed pumps");
        let mut on = d.npsh.is_some();
        if switch(ui, &mut on, "Check NPSH").changed() {
            d.npsh = on.then(|| NpshInput { water_temp_c: 20.0, ..NpshInput::default() });
        }
        if let Some(n) = &mut d.npsh {
            num.plain(ui, "NPSH required at duty flow", &mut n.required_m, "m", 0.0..=50.0);
            num.plain(ui, "Pump inlet above bottom", &mut n.inlet_height_m, "m", -50.0..=50.0);
            num.plain(ui, "Losses in the suction pipe", &mut n.suction_loss_m, "m", 0.0..=50.0);
            num.plain(ui, "Site altitude", &mut n.altitude_m, "m", -500.0..=6000.0);
            num.plain(ui, "Sewage temperature", &mut n.water_temp_c, "°C", 0.0..=60.0);
        }
        section(ui, "Pressure surge after a power failure");
        let mut on = d.surge.is_some();
        if switch(ui, &mut on, "Estimate the surge").changed() {
            d.surge = on.then(SurgeInput::default);
        }
        if let Some(x) = &mut d.surge {
            num.plain(ui, "Wave speed of the pipe", &mut x.wave_speed_ms, "m/s", 0.0..=1500.0);
            num.hinted(ui, "Flow stops within", &mut x.stop_time_s, "at once", "s", 0.0..=3600.0);
            num.hinted(ui, "Allowed pressure", &mut x.pressure_rating_m, "not set", "m", 0.1..=5000.0);
            ui.label(
                RichText::new("A rough estimate that shows whether a transient analysis is needed. It does not replace one.")
                    .small()
                    .color(palette(ui.ctx()).element_neutral),
            );
        }
        section(ui, "Compare with a deep gravity sewer");
        let r = &mut self.reach;
        let mut changed = num.plain(ui, "Sewer length", &mut r.length_m, "m", 0.0..=1e6);
        let mut mm = r.diameter_m * 1000.0;
        if num.plain(ui, "Sewer diameter", &mut mm, "mm", 0.0..=5000.0) {
            r.diameter_m = mm / 1000.0;
            changed = true;
        }
        changed |= num.plain(ui, "Depth at the start", &mut r.depth_from_m, "m", 0.0..=100.0);
        changed |= num.plain(ui, "Depth at the end", &mut r.depth_to_m, "m", 0.0..=100.0);
        changed |= num.plain(ui, "Cover of the force main", &mut self.cover_m, "m", 0.0..=20.0);
        if changed {
            self.outcome = None;
        }
    }

    fn results(&mut self, ui: &mut Ui, s: &mut State, o: &Outcome) {
        numbers(ui, o);
        ui.add_space(4.0);
        let worst = o.findings.iter().map(|f| f.severity).max();
        let count = o.findings.iter().filter(|f| f.severity > ls::Severity::Info).count();
        let checks = if count > 0 { format!("Checks ({count})") } else { "Checks".into() };
        let icon = worst.filter(|w| *w > ls::Severity::Info).map(|w| severity(w).icon());
        let mut views =
            vec![(View::Diagram, None, "Pump diagram"), (View::Checks, icon, checks.as_str()), (View::Inputs, None, "Inputs")];
        if o.costs.is_some() {
            views.push((View::Costs, None, "Costs"));
        } else if self.view == View::Costs {
            self.view = View::Checks;
        }
        tabs(ui, &mut self.view, &views);
        ui.add_space(4.0);
        let height = (ui.clip_rect().bottom() - ui.cursor().top()).max(120.0);
        ScrollArea::vertical().id_salt("ls-view").auto_shrink([false, false]).max_height(height).show(ui, |ui| match self.view {
            View::Diagram => {
                if o.charts.pumps.is_empty() {
                    let needed: Vec<&MissingInput> = o.missing.iter().filter(|q| q.required).collect();
                    message(ui, Severity::Info, format!("The diagram appears once these {} inputs are entered:", needed.len()));
                    for q in needed {
                        self.question(ui, q);
                    }
                } else {
                    pump_diagram::show(ui, &o.charts, self.spec.duty_pumps.unwrap_or(1), height - 4.0);
                }
            }
            View::Checks => self.checks(ui, s, o),
            View::Inputs => inputs(ui, &o.inputs),
            View::Costs => o.costs.iter().for_each(|c| costs(ui, c)),
        });
    }

    fn question(&mut self, ui: &mut Ui, q: &MissingInput) {
        if ui.add(egui::Button::new(format!("•  {}", q.question)).frame_when_inactive(false).wrap()).clicked() {
            self.tab = Tab::of(q.field);
        }
    }

    fn checks(&mut self, ui: &mut Ui, s: &mut State, o: &Outcome) {
        if let Some(v) = &o.simulated {
            section(ui, &format!("Simulation over {} h", fmt_trim(v.duration_h, 1)));
            for p in &v.pumps {
                let starts = p.starts.map_or_else(|| "–".into(), |n| n.to_string());
                let share = p.running_pct.map_or_else(|| "–".into(), |x| format!("{x:.0} %"));
                ui.label(format!("{}: {starts} starts, running {share} of the time, up to {:.2} L/s", p.id, p.max_flow_lps));
            }
            ui.label(format!(
                "Highest velocity {:.2} m/s, highest water depth {:.2} m, overflow at the well {:.1} m³",
                v.max_velocity, v.max_well_depth_m, v.well_flooding_m3
            ));
            for f in &v.findings {
                message(ui, severity(f.severity), f.message.as_str());
            }
        } else if self.editing.is_some() && self.built.as_ref() == Some(&self.spec) {
            ui.horizontal(|ui| {
                ui.label("Not simulated yet with this station.");
                if ui.add(Button::new("Run simulation").icon(Icon::MEDIA_PLAY)).clicked() {
                    s.send(crate::command::Command::Run);
                }
            });
        }
        section(ui, "Design checks");
        if o.findings.iter().all(|f| matches!(severity(f.severity), Severity::Info)) {
            message(ui, Severity::Ok, "Every check that could be made is passed");
        }
        for f in &o.findings {
            let text = match &f.source {
                Some(x) => format!("{}\n{x}", f.message),
                None => f.message.clone(),
            };
            message(ui, severity(f.severity), text);
        }
    }

    fn accept(&mut self, s: &mut State) {
        let Some(m) = s.doc.swmm() else { return };
        let mut next = SwmmModel::clone(m);
        match ls::apply(&mut next, &self.spec) {
            Ok(done) => {
                let id = self.spec.station_id.clone();
                let label = if self.editing.is_some() { "Change lift station" } else { "Build lift station" };
                let text = format!("{id} is in the model. Run the simulation to check it in operation.");
                let kept = next.clone();
                s.doc.replace_model(label, Model::Swmm(next.into()));
                if let Some(r) = kept.lift_stations.iter().find(|r| r.id() == id) {
                    s.doc.select_only(Element::new(Kind::Storage, r.storage_node.clone()));
                }
                self.edit(id, &kept);
                self.notes = vec![(Severity::Ok, text)];
                self.notes.extend(done.notes.into_iter().map(|n| (Severity::Info, n)));
                self.view = View::Checks;
            }
            Err(e) => self.notes = vec![(Severity::Alarm, e.to_string())],
        }
    }

    fn remove(&mut self, s: &mut State) {
        let (Some(m), Some(id)) = (s.doc.swmm(), self.editing.clone()) else { return };
        let mut next = SwmmModel::clone(m);
        match ls::remove(&mut next, &id) {
            Ok(done) => {
                self.start_new(&next);
                s.doc.replace_model("Remove lift station", Model::Swmm(next.into()));
                self.notes = vec![(Severity::Ok, format!("{id} was removed"))];
                self.notes.extend(done.notes.into_iter().map(|n| (Severity::Info, n)));
            }
            Err(e) => self.notes = vec![(Severity::Alarm, e.to_string())],
        }
    }
}

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

/// Rows with numbers. Fields that are still needed say so.
struct Num<'a> {
    missing: &'a [MissingInput],
}

type Range = std::ops::RangeInclusive<f64>;

impl Num<'_> {
    fn row(&self, ui: &mut Ui, label: &str, field: &str, v: &mut Option<f64>, unit: &str, range: Range) -> bool {
        let hint = match self.missing.iter().find(|q| q.field == field) {
            Some(q) if q.required => "needed",
            _ => "not set",
        };
        self.hinted(ui, label, v, hint, unit, range)
    }

    fn hinted(&self, ui: &mut Ui, label: &str, v: &mut Option<f64>, hint: &str, unit: &str, range: Range) -> bool {
        property(ui, label, |ui| fields::optional(ui, ("ls", label), v, hint, unit, range))
    }

    fn plain(&self, ui: &mut Ui, label: &str, v: &mut f64, unit: &str, range: Range) -> bool {
        property(ui, label, |ui| fields::number(ui, ("ls", label), v, unit, range))
    }

    fn count(&self, ui: &mut Ui, label: &str, v: &mut Option<u32>, hint: &str, least: f64) {
        let mut n = v.map(f64::from);
        if self.hinted(ui, label, &mut n, hint, "", least..=f64::from(ls::MAX_PUMPS)) {
            *v = n.map(|n| n.round() as u32);
        }
    }
}

/// Editable table with two numbers per row.
fn pairs(ui: &mut Ui, name: &str, head: [&str; 2], points: &mut Vec<(f64, f64)>) -> bool {
    let row = metrics_of(ui.ctx()).control + 4.0;
    let mut changed = false;
    let mut gone = None;
    if !points.is_empty() {
        ui.push_id(name, |ui| {
            TableBuilder::new(ui)
                .striped(true)
                .vscroll(false)
                .cell_layout(Layout::left_to_right(Align::Center))
                .column(Column::exact(130.0))
                .column(Column::exact(130.0))
                .column(Column::exact(40.0))
                .header(row, |mut h| {
                    for t in head {
                        h.col(|ui| _ = ui.label(semibold(t)));
                    }
                    h.col(|_| {});
                })
                .body(|mut body| {
                    for (i, (a, b)) in points.iter_mut().enumerate() {
                        body.row(row, |mut r| {
                            r.col(|ui| changed |= fields::number(ui, (name, i, 0), a, "", 0.0..=1e6));
                            r.col(|ui| changed |= fields::number(ui, (name, i, 1), b, "", 0.0..=1e5));
                            r.col(|ui| {
                                if ui.add(Button::icon_only(Icon::DELETE, format!("Remove point {}", i + 1))).clicked() {
                                    gone = Some(i);
                                }
                            });
                        });
                    }
                });
        });
    }
    if let Some(i) = gone {
        points.remove(i);
        changed = true;
    }
    if ui.add(Button::new("Add point").icon(Icon::WIDGET_ADD)).clicked() {
        points.push(points.last().copied().unwrap_or_default());
        changed = true;
    }
    changed
}

/// Listed diameters at the design flow; a click takes one over.
fn diameters(ui: &mut Ui, pipes: &[PipeOption], chosen: &mut Option<f64>) {
    if pipes.is_empty() {
        return;
    }
    let p = palette(ui.ctx());
    egui::CollapsingHeader::new("Compare diameters").id_salt("ls-diameters").show(ui, |ui| {
        egui::Grid::new("ls-diameter-grid").num_columns(4).striped(true).spacing([14.0, 4.0]).show(ui, |ui| {
            for t in ["Diameter", "Velocity", "Losses", "Limits"] {
                ui.label(semibold(t));
            }
            ui.end_row();
            // Far too small or far too large pipes would only make the list long.
            for x in pipes.iter().filter(|x| (0.2..=6.0).contains(&x.velocity)) {
                let on = chosen.is_some_and(|d| (d * 1000.0 - x.diameter_mm).abs() < 0.05);
                if ui.selectable_label(on, format!("{} mm", fmt_trim(x.diameter_mm, 1))).clicked() {
                    *chosen = Some(x.diameter_mm / 1000.0);
                }
                ui.label(format!("{:.2} m/s", x.velocity));
                ui.label(x.losses_m.map_or_else(|| "–".into(), |h| format!("{h:.2} m")));
                match x.allowed {
                    Some(true) => _ = tag(ui, Severity::Ok, "Within"),
                    Some(false) => _ = ui.label(RichText::new("Outside").color(p.element_neutral)),
                    None => _ = ui.label(RichText::new("Not known").color(p.element_neutral)),
                }
                ui.end_row();
            }
        });
    });
}

/// Main results in large figures.
fn numbers(ui: &mut Ui, o: &Outcome) {
    let Some(h) = &o.hydraulics else {
        ui.horizontal(|ui| {
            readout(ui, "Static lift", &o.suggestion.static_lift_m.map_or_else(|| "–".into(), |v| format!("{v:.2}")), "m");
            ui.add_space(18.0);
            readout(ui, "Head for the design flow", &o.needed_head_m.map_or_else(|| "–".into(), |v| format!("{v:.2}")), "m");
        });
        return;
    };
    match &h.duty {
        Ok(d) => {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 20.0;
                readout(ui, "Flow, all duty pumps", &format!("{:.2}", d.flow_lps), "L/s");
                readout(ui, "Head", &format!("{:.2}", d.head_m), "m");
                readout(ui, "Velocity", &format!("{:.2}", d.velocity), "m/s");
                if let Some(c) = &h.cycle {
                    readout(ui, "Most starts", &format!("{:.1}", c.starts_per_hour), "per hour");
                }
                if let Some(x) = &h.power {
                    readout(ui, "Shaft power", &format!("{:.2}", x.shaft_kw), "kW");
                }
            });
        }
        Err(NoDuty::TooLittleHead { pump_head_m, needed_m }) => {
            let text = format!("No duty point: the pump gives {pump_head_m:.2} m and the system needs {needed_m:.2} m. Choose a pump with more head.");
            message(ui, Severity::Alarm, text);
        }
        Err(NoDuty::BeyondCurve { last_flow_lps }) => {
            let text = format!("No duty point: at {last_flow_lps:.2} L/s, the end of the curve, the pump still has head to spare. Extend the curve or choose a smaller pump.");
            message(ui, Severity::Alarm, text);
        }
    }
}

fn inputs(ui: &mut Ui, rows: &[InputRow]) {
    let row = metrics_of(ui.ctx()).row;
    TableBuilder::new(ui)
        .id_salt("ls-inputs")
        .striped(true)
        .vscroll(false)
        .cell_layout(Layout::left_to_right(Align::Center))
        .column(Column::exact(210.0).clip(true))
        .column(Column::exact(110.0).clip(true))
        .column(Column::remainder().clip(true))
        .header(row, |mut h| {
            for t in ["Input", "Value", "Origin"] {
                h.col(|ui| _ = ui.label(semibold(t)));
            }
        })
        .body(|body| {
            body.rows(row, rows.len(), |mut r| {
                let x = &rows[r.index()];
                r.col(|ui| _ = ui.add(egui::Label::new(x.parameter).truncate()));
                r.col(|ui| _ = ui.label(format!("{} {}", x.value, x.unit)));
                r.col(|ui| _ = ui.add(egui::Label::new(&x.origin).truncate()));
            });
        });
}

fn costs(ui: &mut Ui, c: &CostComparison) {
    for (title, lines, total) in
        [("Deep gravity sewer", &c.gravity, c.gravity_total), ("Lift station and force main", &c.station, c.station_total)]
    {
        section(ui, title);
        let cols = [("Item", 0.0, false), ("Quantity", 90.0, true), ("Rate", 80.0, true), ("Amount", 90.0, true)];
        super::list::list(ui, title, &cols, lines.len(), 260.0, |i, c| {
            let l = &lines[i];
            match c {
                0 => l.item.display_name().into(),
                1 => format!("{:.1} {}", l.quantity, l.item.unit()),
                2 => l.rate.map_or_else(|| "no rate".into(), money),
                _ => l.rate.map_or_else(|| "–".into(), |r| money(r * l.quantity)),
            }
        });
        let text = total.map_or_else(|| "Total: not complete".into(), |t| format!("Total: {} {}", money(t), c.currency));
        ui.label(semibold(text));
    }
    ui.add_space(6.0);
    for n in &c.notes {
        message(ui, Severity::Info, n.as_str());
    }
    if !c.source.is_empty() {
        ui.label(RichText::new(format!("Unit rates: {}", c.source)).small().color(palette(ui.ctx()).element_neutral));
    }
}

impl DialogView for LiftStation {
    fn name(&self) -> &'static str {
        "Lift station"
    }

    fn show(&mut self, ctx: &Context, s: &mut State) -> bool {
        let Some(m) = self.designed.clone().or_else(|| s.doc.swmm().cloned()) else { return false };
        for (key, well) in [("ls-well", true), ("ls-discharge", false)] {
            if let Some(e) = s.take_pick(key) {
                self.set_node(well, e.id);
            }
        }
        // Undo behind the dialog can take the station away.
        if self.editing.as_ref().is_some_and(|id| !m.lift_stations.iter().any(|r| r.id() == id)) {
            (self.editing, self.built) = (None, None);
        }
        let revision = s.doc.revision() ^ u64::from(s.doc.swmm_results().is_some() && !s.doc.results_outdated()) << 63;
        let o = match self.outcome.take() {
            Some(o) if o.0 == revision && o.1 == self.spec => o,
            _ => (revision, self.spec.clone(), self.compute(s, &m)),
        };
        let changed = self.built.as_ref() != Some(&self.spec);
        let ready = changed && !o.2.missing.iter().any(|q| q.required);
        let label = match (&self.designed, &self.editing) {
            (Some(_), _) => "Use in the design",
            (None, Some(_)) => "Update station",
            (None, None) => "Build station",
        };
        let (editing, confirm) = (self.editing.is_some(), self.confirm_remove);
        let mut remove = None;
        let action = Dialog::new(self.name(), Icon::LIFT_STATION, [1120.0, 760.0]).accept(label, ready).stays_open().show_with_footer(
            ctx,
            |ui| {
                self.header(ui, &m);
                for (sev, text) in &self.notes {
                    message(ui, *sev, text.as_str());
                }
                ui.add_space(4.0);
                let (width, height) = (ui.available_width(), (ui.clip_rect().bottom() - ui.cursor().top()).max(240.0) - 4.0);
                let side = 430.0f32.min(width * 0.5);
                ui.horizontal_top(|ui| {
                    let top = Layout::top_down(Align::Min);
                    ui.allocate_ui_with_layout(vec2(side, height), top, |ui| {
                        let count = |t: Tab| o.2.missing.iter().filter(|q| q.required && Tab::of(q.field) == t).count();
                        let name = |t: Tab, n: &str| if count(t) > 0 { format!("{n} ({})", count(t)) } else { n.to_owned() };
                        let names = [name(Tab::Pipe, "Pipe"), name(Tab::Pumps, "Pumps"), name(Tab::Well, "Wet well")];
                        let list = [
                            (Tab::Pipe, None, names[0].as_str()),
                            (Tab::Pumps, None, names[1].as_str()),
                            (Tab::Well, None, names[2].as_str()),
                            (Tab::Extra, None, "More"),
                        ];
                        tabs(ui, &mut self.tab, &list);
                        let room = ui.available_height();
                        ScrollArea::vertical().id_salt(("ls-form", self.tab as u8)).auto_shrink([false, false]).max_height(room).show(ui, |ui| {
                            ui.set_max_width((side - 18.0).max(160.0));
                            match self.tab {
                                Tab::Pipe => self.pipe_tab(ui, s, &m, &o.2),
                                Tab::Pumps => self.pumps_tab(ui, &m, &o.2),
                                Tab::Well => self.well_tab(ui, &m, &o.2),
                                Tab::Extra => self.extra_tab(ui),
                            }
                        });
                    });
                    ui.add_space(8.0);
                    ui.allocate_ui_with_layout(vec2((width - side - 24.0).max(180.0), height), top, |ui| self.results(ui, s, &o.2));
                });
            },
            |ui| {
                if editing && !confirm && ui.add(Button::new("Remove station").icon(Icon::DELETE)).clicked() {
                    remove = Some(false);
                }
                if confirm {
                    ui.label("Remove the pumps and the force main? The wet well stays as a node.");
                    if ui.add(Button::new("Remove")).clicked() {
                        remove = Some(true);
                    }
                }
            },
        );
        self.outcome.get_or_insert(o);
        match remove {
            Some(true) => self.remove(s),
            Some(false) => self.confirm_remove = true,
            None => {}
        }
        match action {
            DialogAction::Accept if self.designed.is_some() => {
                s.station_for_design = Some(Box::new(self.spec.clone()));
                return false;
            }
            DialogAction::Accept => self.accept(s),
            DialogAction::Close => return false,
            DialogAction::None => {}
        }
        true
    }
}

#[cfg(test)]
pub mod tests {
    use egui_kittest::kittest::Queryable;
    use openbridge_egui::{Scheme, Theme};
    use uyuflow_core::analysis::standards::{DesignSettings, DesignStandard};
    use uyuflow_core::geo::crs::Crs;
    use uyuflow_core::swmm::model::{Conduit, DirectInflow, Manhole, Outfall, SwmmFlowUnit, XSection};

    use super::*;
    use crate::document::Document;
    use crate::prefs::Prefs;
    use crate::ui_tests::{Window, click_at, shot, window};

    /// Sewer that falls into a low manhole behind which the ground rises.
    pub fn basin() -> SwmmModel {
        let mut m = SwmmModel::new_project(SwmmFlowUnit::Lps);
        m.settings.design = DesignSettings::new(DesignStandard::TenStates);
        m.settings.crs = Some(Crs::Utm { zone: 36, north: true });
        m.options.end_time = "02:00:00".into();
        m.options.report_step = "00:01:00".into();
        m.options.routing_step = "00:00:02".into();
        let nodes = [("MH-UP", 0.0, 97.0, 3.0, 12.0), ("MH-BASIN", 100.0, 87.0, 5.0, 8.0), ("MH-HIGH", 300.0, 99.0, 3.0, 0.0)];
        for (id, x, invert, max_depth, baseline) in nodes {
            let inflow = DirectInflow { baseline, ..DirectInflow::default() };
            let (x, y) = (500_000.0 + x, 4_400_000.0);
            m.junctions.push(Manhole { id: id.into(), x, y, invert, max_depth, inflow, ..Manhole::default() });
        }
        m.outfalls.push(Outfall { id: "OF-1".into(), x: 500_400.0, y: 4_400_020.0, invert: 94.0, ..Outfall::default() });
        for (id, from, to, length, rise) in [("C-1", "MH-UP", "MH-BASIN", 100.0, 3.0), ("C-OUT", "MH-HIGH", "OF-1", 100.0, 0.0)] {
            let (from, to) = (from.into(), to.into());
            let section = XSection::circular(0.3);
            m.conduits.push(Conduit { id: id.into(), from, to, length, out_offset: Some(rise), section, ..Conduit::default() });
        }
        m
    }

    fn open(scheme: Scheme) -> Window {
        let mut w = window(Prefs { theme: Theme { scheme, ..Default::default() }, ..Default::default() }, [1360.0, 860.0]);
        w.state_mut().state.set_document(Document::imported(Model::Swmm(basin().into())));
        w.run_steps(3);
        w
    }

    fn enter(w: &mut Window, d: impl FnOnce(&mut LiftStation)) {
        let mut x = LiftStation::new(&w.state().state);
        d(&mut x);
        w.state_mut().state.open(x);
        w.run_steps(3);
    }

    fn pump() -> PumpCurve {
        PumpCurve {
            min_flow_lps: Some(15.0),
            max_flow_lps: Some(50.0),
            ..PumpCurve::new(&[(0.0, 22.0), (25.0, 18.0), (40.0, 14.0), (55.0, 8.0)])
        }
    }

    #[test]
    fn a_station_is_designed_built_simulated_and_removed() {
        for scheme in [Scheme::Day, Scheme::Night] {
            let mut w = open(scheme);
            w.state_mut().state.doc.select_only(Element::new(Kind::Manhole, "MH-BASIN"));
            w.state_mut().state.send(crate::command::Command::LiftStation);
            w.run_steps(4);
            shot(&mut w, &format!("lift-new-{}", scheme.name()));
            // The discharge is chosen on the map while the dialog is out of the way.
            w.get_by_label("Discharge to node: choose on the map").click();
            w.run_steps(3);
            assert!(w.query_by_label("Lift station").is_none() && w.state().state.is_picking());
            let at = w.state().state.view.to_screen(uyuflow_core::geometry::Point2::new(500_300.0, 4_400_000.0));
            click_at(&mut w, at);
            w.get_by_label("Fill in proposals").click();
            w.run_steps(3);
            assert!(w.query_by_label_contains("Force main length 200 m measured on the map").is_some());
            w.state_mut().state.commands.clear();
            w.get_by_label("Close (Esc)").click();
            w.run_steps(3);

            enter(&mut w, |d| {
                let x = &mut d.spec;
                x.discharge_node = Some("MH-HIGH".into());
                (x.design_flow_lps, x.average_flow_lps) = (Some(25.0), Some(10.0));
                (x.length_m, x.diameter_m, x.roughness, x.minor_k) = (Some(200.0), Some(0.2), Some(130.0), Some(4.0));
                (x.installed_pumps, x.duty_pumps, x.pump_curve) = (Some(2), Some(1), Some(pump()));
                (x.plan_area_m2, x.start_depth_m, x.stop_depth_m) = (Some(12.0), Some(2.0), Some(0.8));
                (x.min_submergence_m, x.max_starts_per_hour) = (Some(0.6), Some(8.0));
                x.efficiency = [(0.0, 0.0), (15.0, 48.0), (30.0, 68.0), (45.0, 66.0), (55.0, 50.0)]
                    .map(|(flow_lps, percent)| EfficiencyPoint { flow_lps, percent })
                    .to_vec();
                d.reach = DeepReach { length_m: 200.0, diameter_m: 0.3, depth_from_m: 5.0, depth_to_m: 12.0, ..DeepReach::default() };
                d.tab = Tab::Pumps;
            });
            shot(&mut w, &format!("lift-diagram-{}", scheme.name()));
            w.get_by_label("Costs").click();
            w.run_steps(3);
            shot(&mut w, &format!("lift-costs-{}", scheme.name()));
            w.get_by_label("Build station").click();
            w.run_steps(3);
            let count = |w: &Window| {
                let m = w.state().state.doc.swmm().unwrap();
                (m.lift_stations.len(), m.pumps.len(), m.storages.len())
            };
            assert_eq!(count(&w), (1, 1, 1));
            assert_eq!(w.state().state.doc.undo_label(), Some("Build lift station"));
            w.get_by_label("Run simulation").click();
            for _ in 0..400 {
                w.step();
                if w.query_by_label_contains("Simulation over").is_some() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            w.run_steps(2);
            assert!(w.query_by_label_contains("PMP-LS-1:").is_some());
            shot(&mut w, &format!("lift-checks-{}", scheme.name()));
            w.get_by_label("Remove station").click();
            w.run_steps(2);
            w.get_by_label("Remove").click();
            w.run_steps(2);
            assert_eq!(count(&w), (0, 0, 1));
        }
    }

    #[test]
    fn two_pumps_and_impossible_inputs() {
        let mut w = open(Scheme::Bright);
        enter(&mut w, |d| {
            let x = &mut d.spec;
            (x.wet_well_node, x.discharge_node) = ("MH-BASIN".into(), Some("MH-HIGH".into()));
            (x.design_flow_lps, x.length_m, x.diameter_m) = (Some(45.0), Some(200.0), Some(0.25));
            (x.roughness, x.minor_k, x.duty_pumps, x.pump_curve) = (Some(130.0), Some(4.0), Some(2), Some(pump()));
            (x.plan_area_m2, x.start_depth_m, x.stop_depth_m) = (Some(12.0), Some(2.0), Some(0.8));
        });
        shot(&mut w, "lift-two-pumps");
        assert!(w.query_by_label("Head").is_some());
        // A pump that is too weak has no duty point, which must be said instead of shown as zero.
        w.get_by_label("Close (Esc)").click();
        w.run_steps(2);
        enter(&mut w, |d| {
            let x = &mut d.spec;
            (x.wet_well_node, x.discharge_node) = ("MH-BASIN".into(), Some("MH-HIGH".into()));
            (x.design_flow_lps, x.length_m, x.diameter_m) = (Some(45.0), Some(200.0), Some(0.25));
            (x.roughness, x.minor_k, x.duty_pumps) = (Some(130.0), Some(4.0), Some(1));
            x.pump_curve = Some(PumpCurve::new(&[(0.0, 6.0), (20.0, 3.0)]));
            (x.plan_area_m2, x.start_depth_m, x.stop_depth_m) = (Some(12.0), Some(2.0), Some(0.8));
        });
        shot(&mut w, "lift-weak-pump");
        assert!(w.query_by_label_contains("No duty point").is_some());
    }
}
