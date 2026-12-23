//! A model and the results of one reporting period as plain tables, the common input of every
//! exporter. Missing results stay `Null`; they are never written as zero.

use std::collections::HashMap;

use super::fields::{Units, Value};
use super::{GisError, Result, name_list};
use crate::epanet::model::{EpanetModel, PipeStatus, PumpStatus, QualityAnalysis, ValveStatus, ValveType};
use crate::epanet::results::{EpanetResults, LinkParameter as Lp, LinkState, NodeParameter as Np};
use crate::geo::crs::Crs;
use crate::geometry::Point2;
use crate::swmm::model::{OutfallKind, SwmmModel, XSection};
use crate::swmm::results::{
    SwmmLinkParameter as Sl, SwmmNodeParameter as Sn, SwmmResults, SwmmSubcatchParameter as Ss,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    Epanet,
    Swmm,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Column {
    /// Machine name (`unit_headloss`), used for database columns and colouring options.
    pub key: &'static str,
    pub label: &'static str,
    /// Empty for text and dimensionless values.
    pub unit: String,
    pub text: bool,
    /// Simulation result rather than input data.
    pub computed: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// `Junction`, `Pipe`, `Conduit`, ... as shown in the user interface.
    pub kind: &'static str,
    pub id: String,
    /// Map coordinates: one point, a polyline, or an open polygon ring.
    pub points: Vec<Point2>,
    /// Parallel to [`Table::columns`].
    pub values: Vec<Value>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Table {
    pub columns: Vec<Column>,
    pub rows: Vec<Row>,
}

impl Table {
    pub fn column(&self, key: &str) -> Option<usize> {
        self.columns.iter().position(|c| c.key == key)
    }

    /// Kinds in order of first appearance, with their row counts.
    pub fn kinds(&self) -> Vec<(&'static str, usize)> {
        let mut out: Vec<(&'static str, usize)> = Vec::new();
        for r in &self.rows {
            match out.iter_mut().find(|(k, _)| *k == r.kind) {
                Some((_, n)) => *n += 1,
                None => out.push((r.kind, 1)),
            }
        }
        out
    }

    fn add_columns(&mut self, computed: bool, list: &[(&'static str, &'static str, &str)]) {
        self.columns.extend(list.iter().map(|(key, label, unit)| Column {
            key,
            label,
            unit: if *unit == TEXT { String::new() } else { (*unit).to_owned() },
            text: *unit == TEXT,
            computed,
        }));
    }

    fn push(&mut self, kind: &'static str, id: &str, points: Vec<Point2>, cells: Vec<(&'static str, Value)>) {
        let mut values = vec![Value::Null; self.columns.len()];
        for (key, v) in cells {
            let i = self.column(key).expect("cell keys are declared as columns");
            values[i] = v;
        }
        self.rows.push(Row { kind, id: id.to_owned(), points, values });
    }
}

/// Marks a text column in the column lists below.
const TEXT: &str = "\u{0}text";

#[derive(Debug, Clone, PartialEq)]
pub struct Dataset {
    pub engine: Engine,
    pub title: String,
    pub units: Units,
    /// Simulation time of the exported results, `None` without results.
    pub time_label: Option<String>,
    pub nodes: Table,
    pub links: Table,
    pub areas: Table,
    /// Map labels and rain gages.
    pub annotations: Table,
    /// Elements that could not be exported and why.
    pub warnings: Vec<String>,
}

fn n(v: f64) -> Value {
    Value::num(Some(v))
}

fn t(s: &str) -> Value {
    Value::text(s)
}

fn check_period(periods: usize, period: usize) -> Result<()> {
    if period < periods {
        return Ok(());
    }
    Err(GisError::Empty(match periods {
        0 => "The results contain no reporting period. Run the analysis again.".into(),
        _ => format!("Reporting period {} does not exist; the results have {periods}.", period + 1),
    }))
}

/// Joins end nodes and vertices; collects links that cannot be drawn.
struct Lines<'a> {
    at: HashMap<&'a str, Point2>,
    missing: Vec<String>,
}

impl<'a> Lines<'a> {
    fn get(&mut self, id: &str, a: &str, b: &str, mid: &[Point2]) -> Option<Vec<Point2>> {
        match (self.at.get(a), self.at.get(b)) {
            (Some(&a), Some(&b)) => {
                let inner = mid.iter().copied().filter(|p| p.is_finite());
                Some(std::iter::once(a).chain(inner).chain(std::iter::once(b)).collect())
            }
            _ => {
                self.missing.push(id.to_owned());
                None
            }
        }
    }

    fn finish(self, warnings: &mut Vec<String>) {
        if !self.missing.is_empty() {
            warnings
                .push(format!("Not exported, an end node is missing or has no position: {}", name_list(&self.missing)));
        }
    }
}

impl Dataset {
    pub fn epanet(m: &EpanetModel, results: Option<(&EpanetResults, usize)>) -> Result<Self> {
        if m.is_empty() {
            return Err(GisError::Empty("The network is empty; there is nothing to export.".into()));
        }
        if let Some((r, p)) = results {
            check_period(r.periods(), p)?;
        }
        let units = Units::of_epanet(m);
        let (u, len) = (units.flow, units.flow.length_label());
        let (flow, pres, qual) = (u.label(), units.pressure.label(), m.quality.unit());
        let mut nodes = Table::default();
        nodes.add_columns(
            false,
            &[
                ("elevation", "Elevation", len),
                ("total_head", "Total head", len),
                ("base_demand", "Base demand", flow),
                ("init_level", "Initial level", len),
                ("min_level", "Minimum level", len),
                ("max_level", "Maximum level", len),
                ("tank_diameter", "Tank diameter", len),
                ("description", "Description", TEXT),
                ("tag", "Tag", TEXT),
            ],
        );
        nodes.add_columns(true, &[("pressure", "Pressure", pres), ("head", "Head", len), ("demand", "Demand", flow)]);
        let has_quality = m.quality.analysis != QualityAnalysis::None;
        if has_quality {
            nodes.add_columns(true, &[("quality", "Quality", qual)]);
        }
        let node_result = |id: &str, cells: &mut Vec<(&'static str, Value)>| {
            let Some((r, p)) = results else { return };
            let mut keys = vec![("pressure", Np::Pressure), ("head", Np::Head), ("demand", Np::Demand)];
            if has_quality {
                keys.push(("quality", Np::Quality));
            }
            cells.extend(keys.into_iter().map(|(k, q)| (k, Value::num(r.node_value(id, q, p)))));
        };
        let mut lost: Vec<String> = Vec::new();
        let mut node = |kind, id: &str, x: f64, y: f64, mut cells: Vec<(&'static str, Value)>| {
            let at = Point2::new(x, y);
            if !at.is_finite() {
                lost.push(id.to_owned());
                return;
            }
            node_result(id, &mut cells);
            nodes.push(kind, id, vec![at], cells);
        };
        for j in &m.junctions {
            node(
                "Junction",
                &j.id,
                j.x,
                j.y,
                vec![
                    ("elevation", n(j.elevation)),
                    ("base_demand", n(j.base_demand())),
                    ("description", t(&j.description)),
                    ("tag", t(&j.tag)),
                ],
            );
        }
        for r in &m.reservoirs {
            let cells = vec![("total_head", n(r.head)), ("description", t(&r.description)), ("tag", t(&r.tag))];
            node("Reservoir", &r.id, r.x, r.y, cells);
        }
        for k in &m.tanks {
            node(
                "Tank",
                &k.id,
                k.x,
                k.y,
                vec![
                    ("elevation", n(k.elevation)),
                    ("init_level", n(k.init_level)),
                    ("min_level", n(k.min_level)),
                    ("max_level", n(k.max_level)),
                    ("tank_diameter", n(k.diameter)),
                    ("description", t(&k.description)),
                    ("tag", t(&k.tag)),
                ],
            );
        }

        let mut links = Table::default();
        links.add_columns(
            false,
            &[
                ("start_node", "Start node", TEXT),
                ("end_node", "End node", TEXT),
                ("length", "Length", len),
                ("diameter", "Diameter", u.diameter_label()),
                ("roughness", "Roughness", ""),
                ("minor_loss", "Minor loss", ""),
                ("status", "Initial status", TEXT),
                ("valve_type", "Valve type", TEXT),
                ("setting", "Setting", ""),
                ("setting_unit", "Setting unit", TEXT),
                ("curve", "Curve", TEXT),
                ("power", "Power", if u.is_si() { "kW" } else { "hp" }),
                ("speed", "Relative speed", ""),
                ("description", "Description", TEXT),
                ("tag", "Tag", TEXT),
            ],
        );
        links.add_columns(
            true,
            &[
                ("flow", "Flow", flow),
                ("velocity", "Velocity", u.velocity_label()),
                ("unit_headloss", "Unit headloss", u.unit_headloss_label()),
                ("state", "State", TEXT),
            ],
        );
        let mut lines =
            Lines { at: m.nodes().filter(|v| v.pos.is_finite()).map(|v| (v.id, v.pos)).collect(), missing: Vec::new() };
        let mut link = |kind, id: &str, a: &str, b: &str, mid: &[Point2], mut cells: Vec<(&'static str, Value)>| {
            let Some(points) = lines.get(id, a, b, mid) else { return };
            cells.extend([("start_node", t(a)), ("end_node", t(b))]);
            if let Some((r, p)) = results {
                let keys = [("flow", Lp::Flow), ("velocity", Lp::Velocity), ("unit_headloss", Lp::UnitHeadloss)];
                cells.extend(keys.into_iter().map(|(k, q)| (k, Value::num(r.link_value(id, q, p)))));
                let state = r.link_state(id, p).map_or("", |s| match s {
                    LinkState::Closed => "Closed",
                    LinkState::Open => "Open",
                    LinkState::Active => "Active",
                });
                cells.push(("state", t(state)));
            }
            links.push(kind, id, points, cells);
        };
        for p in &m.pipes {
            link(
                "Pipe",
                &p.id,
                &p.start,
                &p.end,
                &p.vertices,
                vec![
                    ("length", n(p.length)),
                    ("diameter", n(p.diameter)),
                    ("roughness", n(p.roughness)),
                    ("minor_loss", n(p.minor_loss)),
                    ("status", t(if p.status == PipeStatus::CheckValve { "CV" } else { p.status.as_str() })),
                    ("description", t(&p.description)),
                    ("tag", t(&p.tag)),
                ],
            );
        }
        for p in &m.pumps {
            let (status, start_speed) = match p.status {
                PumpStatus::Open => ("Open", None),
                PumpStatus::Closed => ("Closed", None),
                PumpStatus::Speed(v) => ("Open", Some(v)),
            };
            link(
                "Pump",
                &p.id,
                &p.start,
                &p.end,
                &p.vertices,
                vec![
                    ("curve", t(&p.head_curve)),
                    ("power", Value::num(p.power)),
                    ("speed", Value::num(start_speed.or(p.speed))),
                    ("status", t(status)),
                    ("description", t(&p.description)),
                    ("tag", t(&p.tag)),
                ],
            );
        }
        for v in &m.valves {
            let setting_unit = match v.kind {
                ValveType::Prv | ValveType::Psv | ValveType::Pbv => pres,
                ValveType::Fcv => flow,
                ValveType::Pcv => "%",
                ValveType::Tcv | ValveType::Gpv => "",
            };
            let setting = if v.kind == ValveType::Gpv { Value::Null } else { n(v.setting) };
            link(
                "Valve",
                &v.id,
                &v.start,
                &v.end,
                &v.vertices,
                vec![
                    ("diameter", n(v.diameter)),
                    ("valve_type", t(v.kind.as_str())),
                    ("setting", setting),
                    ("setting_unit", t(setting_unit)),
                    ("curve", t(&v.curve)),
                    ("minor_loss", n(v.minor_loss)),
                    ("status", t(if v.status == ValveStatus::None { "" } else { v.status.as_str() })),
                    ("description", t(&v.description)),
                    ("tag", t(&v.tag)),
                ],
            );
        }
        let mut warnings = Vec::new();
        if !lost.is_empty() {
            warnings.push(format!("Not exported, no valid map position: {}", name_list(&lost)));
        }
        lines.finish(&mut warnings);
        let mut annotations = Table::default();
        for l in m.labels.iter().filter(|l| l.x.is_finite() && l.y.is_finite()) {
            annotations.push("Label", &l.text, vec![Point2::new(l.x, l.y)], Vec::new());
        }
        Ok(Self {
            engine: Engine::Epanet,
            title: m.title.first().cloned().unwrap_or_default(),
            units,
            time_label: results.map(|(r, p)| r.time_label(p)),
            nodes,
            links,
            areas: Table::default(),
            annotations,
            warnings,
        })
    }

    pub fn swmm(m: &SwmmModel, results: Option<(&SwmmResults, usize)>) -> Result<Self> {
        if m.is_empty() {
            return Err(GisError::Empty("The drainage model is empty; there is nothing to export.".into()));
        }
        if let Some((r, p)) = results {
            check_period(r.periods(), p)?;
        }
        let units = Units::of_swmm(m);
        let u = m.options.flow_units;
        let (len, flow) = (u.length_label(), u.label());
        let si = u.is_si();
        let mut nodes = Table::default();
        nodes.add_columns(
            false,
            &[
                ("invert_elev", "Invert elevation", len),
                ("max_depth", "Max. depth", len),
                ("top_elev", "Rim elevation", len),
                ("ground_elev", "Ground elevation", len),
                ("init_depth", "Initial depth", len),
                ("surcharge_depth", "Surcharge depth", len),
                ("ponded_area", "Ponded area", if si { "m²" } else { "ft²" }),
                ("base_inflow", "Baseline inflow", flow),
                ("outfall_type", "Outfall type", TEXT),
                ("fixed_stage", "Fixed stage", len),
            ],
        );
        const NODE_RESULTS: [(&str, Sn); 6] = [
            ("depth", Sn::Depth),
            ("head", Sn::Head),
            ("volume", Sn::Volume),
            ("inflow", Sn::TotalInflow),
            ("lateral_inflow", Sn::LateralInflow),
            ("flooding", Sn::Flooding),
        ];
        for (key, q) in NODE_RESULTS {
            nodes.add_columns(true, &[(key, q.as_str(), q.unit(u))]);
        }
        let mut lost: Vec<String> = Vec::new();
        for v in m.nodes() {
            if !v.pos.is_finite() {
                lost.push(v.id.to_owned());
                continue;
            }
            let mut cells = vec![
                ("invert_elev", n(v.invert)),
                ("max_depth", Value::num(v.max_depth)),
                ("top_elev", Value::num(v.rim())),
                ("ground_elev", Value::num(v.ground.raw)),
            ];
            if let Some((r, p)) = results {
                cells.extend(NODE_RESULTS.map(|(k, q)| (k, Value::num(r.node_value(v.id, q, p)))));
            }
            nodes.push(v.kind.as_str(), v.id, vec![v.pos], cells);
        }
        // Attributes the borrowed view does not carry.
        let index: HashMap<String, usize> = nodes.rows.iter().enumerate().map(|(i, r)| (r.id.clone(), i)).collect();
        let col: HashMap<&'static str, usize> = nodes.columns.iter().enumerate().map(|(i, c)| (c.key, i)).collect();
        let mut set = |id: &str, cells: &[(&str, Value)]| {
            if let Some(&i) = index.get(id) {
                for (k, v) in cells {
                    nodes.rows[i].values[col[k]] = v.clone();
                }
            }
        };
        for j in &m.junctions {
            set(
                &j.id,
                &[
                    ("init_depth", n(j.init_depth)),
                    ("surcharge_depth", n(j.surcharge_depth)),
                    ("ponded_area", n(j.ponded_area)),
                    ("base_inflow", n(j.inflow.baseline)),
                ],
            );
        }
        for o in &m.outfalls {
            let stage = if let OutfallKind::Fixed(s) = o.kind { n(s) } else { Value::Null };
            set(
                &o.id,
                &[("outfall_type", t(o.kind.keyword())), ("fixed_stage", stage), ("base_inflow", n(o.inflow.baseline))],
            );
        }
        for s in &m.storages {
            set(
                &s.id,
                &[
                    ("init_depth", n(s.init_depth)),
                    ("surcharge_depth", n(s.surcharge_depth)),
                    ("base_inflow", n(s.inflow.baseline)),
                ],
            );
        }
        for d in &m.dividers {
            set(
                &d.id,
                &[
                    ("init_depth", n(d.init_depth)),
                    ("surcharge_depth", n(d.surcharge_depth)),
                    ("ponded_area", n(d.ponded_area)),
                    ("base_inflow", n(d.inflow.baseline)),
                ],
            );
        }

        let mut links = Table::default();
        links.add_columns(
            false,
            &[
                ("from_node", "From node", TEXT),
                ("to_node", "To node", TEXT),
                ("length", "Length", len),
                ("shape", "Cross-section", TEXT),
                ("diameter", "Height / diameter", len),
                ("geom2", "Section width", len),
                ("geom3", "Section parameter 3", ""),
                ("geom4", "Section parameter 4", ""),
                ("barrels", "Barrels", ""),
                ("roughness", "Manning n", ""),
                ("up_invert", "Upstream invert", len),
                ("down_invert", "Downstream invert", len),
                ("discharge_coeff", "Discharge coefficient", ""),
                ("curve", "Curve", TEXT),
            ],
        );
        const LINK_RESULTS: [(&str, Sl); 5] = [
            ("flow", Sl::Flow),
            ("velocity", Sl::Velocity),
            ("depth", Sl::Depth),
            ("volume", Sl::Volume),
            ("capacity", Sl::Capacity),
        ];
        for (key, q) in LINK_RESULTS {
            links.add_columns(true, &[(key, q.as_str(), q.unit(u))]);
        }
        links.add_columns(true, &[("fullness", "Fullness d/D", "")]);
        let mut lines =
            Lines { at: m.nodes().filter(|v| v.pos.is_finite()).map(|v| (v.id, v.pos)).collect(), missing: Vec::new() };
        let inverts: HashMap<&str, f64> = m.nodes().map(|v| (v.id, v.invert)).collect();
        let level =
            |node: &str, offset: Option<f64>| Value::num(inverts.get(node).map(|z| m.offset_elevation(*z, offset)));
        let section = |x: &XSection| {
            let extra = |i: usize| if x.geom[i] == 0.0 { Value::Null } else { n(x.geom[i]) };
            vec![
                ("shape", t(x.shape.as_str())),
                ("diameter", if x.shape.uses_reference() { Value::Null } else { n(x.geom[0]) }),
                ("geom2", extra(1)),
                ("geom3", extra(2)),
                ("geom4", extra(3)),
                ("barrels", n(f64::from(x.barrels))),
                ("curve", t(&x.reference)),
            ]
        };
        let mut link = |kind, id: &str, a: &str, b: &str, mid: &[Point2], mut cells: Vec<(&'static str, Value)>| {
            let Some(points) = lines.get(id, a, b, mid) else { return };
            cells.extend([("from_node", t(a)), ("to_node", t(b))]);
            if let Some((r, p)) = results {
                cells.extend(LINK_RESULTS.map(|(k, q)| (k, Value::num(r.link_value(id, q, p)))));
                cells.push(("fullness", Value::num(r.link_fullness(id, p))));
            }
            links.push(kind, id, points, cells);
        };
        for c in &m.conduits {
            let mut cells = section(&c.section);
            cells.extend([
                ("length", n(c.length)),
                ("roughness", n(c.roughness)),
                ("up_invert", level(&c.from, c.in_offset)),
                ("down_invert", level(&c.to, c.out_offset)),
            ]);
            link("Conduit", &c.id, &c.from, &c.to, &c.vertices, cells);
        }
        for p in &m.pumps {
            link("Pump", &p.id, &p.from, &p.to, &p.vertices, vec![("curve", t(&p.curve))]);
        }
        for o in &m.orifices {
            let mut cells = section(&o.section);
            cells.extend([("discharge_coeff", n(o.discharge_coeff)), ("up_invert", level(&o.from, o.offset))]);
            link("Orifice", &o.id, &o.from, &o.to, &o.vertices, cells);
        }
        for w in &m.weirs {
            let mut cells = section(&w.section);
            cells.extend([("discharge_coeff", n(w.discharge_coeff)), ("up_invert", level(&w.from, w.crest_offset))]);
            link("Weir", &w.id, &w.from, &w.to, &w.vertices, cells);
        }
        for o in &m.outlets {
            let curve = if o.kind.to_ascii_uppercase().starts_with("TABULAR") { o.params.first() } else { None };
            let cells = vec![("up_invert", level(&o.from, o.offset)), ("curve", t(curve.map_or("", String::as_str)))];
            link("Outlet", &o.id, &o.from, &o.to, &o.vertices, cells);
        }

        let mut areas = Table::default();
        let rain_depth = if si { "mm" } else { "in" };
        areas.add_columns(
            false,
            &[
                ("outlet", "Outlet", TEXT),
                ("rain_gage", "Rain gage", TEXT),
                ("area", "Area", u.area_label()),
                ("imperv_pct", "Imperviousness", "%"),
                ("width", "Width", len),
                ("slope_pct", "Slope", "%"),
                ("n_imperv", "Manning n, impervious", ""),
                ("n_perv", "Manning n, pervious", ""),
                ("s_imperv", "Depression storage, impervious", rain_depth),
                ("s_perv", "Depression storage, pervious", rain_depth),
                ("pct_zero", "Impervious without storage", "%"),
            ],
        );
        const AREA_RESULTS: [(&str, Ss); 3] =
            [("rainfall", Ss::Rainfall), ("runoff", Ss::Runoff), ("infiltration", Ss::Infiltration)];
        for (key, q) in AREA_RESULTS {
            areas.add_columns(true, &[(key, q.as_str(), q.unit(u))]);
        }
        let mut undrawn: Vec<String> = Vec::new();
        for s in &m.subcatchments {
            let mut ring: Vec<Point2> = s.polygon.iter().copied().filter(|p| p.is_finite()).collect();
            while ring.len() > 1 && ring.first() == ring.last() {
                ring.pop();
            }
            if ring.len() < 3 {
                undrawn.push(s.id.clone());
                continue;
            }
            let mut cells = vec![
                ("outlet", t(&s.outlet)),
                ("rain_gage", t(&s.rain_gage)),
                ("area", n(s.area)),
                ("imperv_pct", n(s.imperv_pct)),
                ("width", n(s.width)),
                ("slope_pct", n(s.slope_pct)),
                ("n_imperv", n(s.n_imperv)),
                ("n_perv", n(s.n_perv)),
                ("s_imperv", n(s.s_imperv)),
                ("s_perv", n(s.s_perv)),
                ("pct_zero", n(s.pct_zero)),
            ];
            if let Some((r, p)) = results {
                cells.extend(AREA_RESULTS.map(|(k, q)| (k, Value::num(r.subcatch_value(&s.id, q, p)))));
            }
            areas.push("Subcatchment", &s.id, ring, cells);
        }
        let mut warnings = Vec::new();
        if !lost.is_empty() {
            warnings.push(format!("Not exported, no valid map position: {}", name_list(&lost)));
        }
        lines.finish(&mut warnings);
        if !undrawn.is_empty() {
            warnings.push(format!("Not exported, no polygon drawn: {}", name_list(&undrawn)));
        }
        let mut annotations = Table::default();
        for g in &m.rain_gages {
            if let Some(p) = g.position.filter(|p| p.is_finite()) {
                annotations.push("Rain gage", &g.id, vec![p], Vec::new());
            }
        }
        Ok(Self {
            engine: Engine::Swmm,
            title: m.title.first().cloned().unwrap_or_default(),
            units,
            time_label: results.map(|(r, p)| r.time_label(p)),
            nodes,
            links,
            areas,
            annotations,
            warnings,
        })
    }

    pub fn tables(&self) -> [&Table; 4] {
        [&self.areas, &self.links, &self.nodes, &self.annotations]
    }

    /// Fails when the coordinates cannot belong to `crs`, e.g. a schematic exported as degrees.
    pub(crate) fn check_crs(&self, crs: &Crs) -> Result<()> {
        let outside =
            self.tables().iter().flat_map(|t| &t.rows).flat_map(|r| &r.points).find(|p| !crs.to_geo(**p).is_valid());
        match outside {
            None => Ok(()),
            Some(p) => Err(GisError::CrsMismatch(format!(
                "The point {}, {} lies outside {}. Choose the correct coordinate system of the project.",
                crate::util::fmt_trim(p.x, 3),
                crate::util::fmt_trim(p.y, 3),
                crs.display_name()
            ))),
        }
    }
}

/// Key of the dataset column that shows a map parameter.
pub const fn epanet_node_key(p: Np) -> &'static str {
    match p {
        Np::Elevation => "elevation",
        Np::BaseDemand => "base_demand",
        Np::Demand => "demand",
        Np::Head => "head",
        Np::Pressure => "pressure",
        Np::Quality => "quality",
        Np::InitialQuality | Np::DemandDeficit | Np::EmitterFlow | Np::LeakageFlow => "",
    }
}

/// Key of the dataset column that shows a map parameter; empty when it is not exported.
pub const fn epanet_link_key(p: Lp) -> &'static str {
    match p {
        Lp::Length => "length",
        Lp::Diameter => "diameter",
        Lp::Roughness => "roughness",
        Lp::Flow => "flow",
        Lp::Velocity => "velocity",
        Lp::UnitHeadloss => "unit_headloss",
        Lp::BulkCoeff | Lp::WallCoeff | Lp::FrictionFactor | Lp::ReactionRate | Lp::Quality => "",
    }
}

pub const fn swmm_node_key(p: Sn) -> &'static str {
    match p {
        Sn::Depth => "depth",
        Sn::Head => "head",
        Sn::Volume => "volume",
        Sn::LateralInflow => "lateral_inflow",
        Sn::TotalInflow => "inflow",
        Sn::Flooding => "flooding",
    }
}

pub const fn swmm_link_key(p: Sl) -> &'static str {
    match p {
        Sl::Flow => "flow",
        Sl::Depth => "depth",
        Sl::Velocity => "velocity",
        Sl::Volume => "volume",
        Sl::Capacity => "capacity",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::epanet::{EpanetEngine, inp};
    use crate::swmm::SwmmEngine;

    #[test]
    fn epanet_results_land_in_the_right_cells() {
        let m = inp::parse(include_str!("../../../../assets/samples/Net1.inp")).model;
        let r = EpanetEngine::run(&m).unwrap();
        let d = Dataset::epanet(&m, Some((&r, 0))).unwrap();
        assert_eq!((d.nodes.rows.len(), d.links.rows.len()), (11, 13));
        let row = d.nodes.rows.iter().find(|r| r.id == "11").unwrap();
        // 119.26 psi at hour 0 is the value of the EPANET manual's Net1 run.
        let p = row.values[d.nodes.column("pressure").unwrap()].as_num().unwrap();
        assert!((p - 119.26).abs() < 0.02, "{p}");
        // Net1 has a node 10 and a pipe 10; both must appear with their own data.
        let pipe = d.links.rows.iter().find(|r| r.id == "10").unwrap();
        assert_eq!(pipe.values[d.links.column("diameter").unwrap()], Value::Num(18.0));
        assert!(matches!(Dataset::epanet(&m, Some((&r, 999))), Err(GisError::Empty(_))));
    }

    #[test]
    fn missing_results_are_null_and_broken_links_are_reported() {
        let mut m = SwmmModel::sample_gravity_sewer();
        let r = SwmmEngine::run(&m).unwrap();
        m.junctions[0].id = "Yeni Baca".into();
        let d = Dataset::swmm(&m, Some((&r, 0))).unwrap();
        assert_eq!(d.nodes.rows[0].values[d.nodes.column("depth").unwrap()], Value::Null);
        assert_eq!(d.links.rows.len(), 2);
        assert!(d.warnings[0].contains("C-1"), "{:?}", d.warnings);
        assert!(Dataset::swmm(&SwmmModel::default(), None).is_err());
    }
}
