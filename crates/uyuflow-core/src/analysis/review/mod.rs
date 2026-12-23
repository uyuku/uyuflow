//! Network review: finds errors that stop the solver, doubtful data and design limits not met.
//!
//! A check that cannot run is listed in [`Report::not_checked`], so silence always means "checked
//! and in order".

mod epanet;
mod fix;
mod spatial;
mod swmm;

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

pub use epanet::review_epanet;
pub use fix::Fix;
pub use swmm::review_swmm;

use super::graph::Graph;
use super::standards::{Criterion, DesignSettings, Source};
use crate::epanet::model::{ElementRef, EpanetModel, RenameError, validate_id};
use crate::geo::crs::Crs;
use crate::geometry::Point2;
use crate::string_enum;
use crate::swmm::model::{SwmmElementRef, SwmmModel};
use crate::units::FT_TO_M;
use crate::util::{csv_field, fmt_trim};

string_enum! {
    /// In order of importance.
    pub enum Severity { Error = "Error", Warning = "Warning", Info = "Info" }
}

string_enum! {
    pub enum Category {
        Connectivity = "Connectivity",
        Data = "Input data",
        Geometry = "Geometry",
        Devices = "Pumps and valves",
        Elevation = "Elevation",
        Design = "Design limits",
        Results = "Results",
    }
}

macro_rules! rules {
    ($($name:ident $code:literal $severity:ident $category:ident $title:literal;)+) => {
        /// What a finding is about. Codes are stable: `N` both engines, `E` EPANET, `S` SWMM.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Rule { $($name),+ }

        impl Rule {
            pub const ALL: &'static [Self] = &[$(Self::$name),+];

            pub const fn code(self) -> &'static str {
                match self { $(Self::$name => $code),+ }
            }

            pub const fn severity(self) -> Severity {
                match self { $(Self::$name => Severity::$severity),+ }
            }

            pub const fn category(self) -> Category {
                match self { $(Self::$name => Category::$category),+ }
            }

            pub const fn title(self) -> &'static str {
                match self { $(Self::$name => $title),+ }
            }
        }
    };
}

rules! {
    Empty "N100" Error Connectivity "The network has no nodes or links";
    DanglingLink "N101" Error Connectivity "Link end does not exist";
    SelfLoop "N102" Error Connectivity "Link starts and ends at the same node";
    DuplicateId "N103" Error Data "ID used twice";
    InvalidId "N104" Error Data "ID not accepted by the solver";
    InvalidValue "N105" Error Data "Value not accepted by the solver";
    MissingReference "N106" Error Data "Reference to something that does not exist";
    CurveOrder "N107" Error Data "Curve values not in rising order";
    NearNodes "N201" Warning Geometry "Nodes on top of each other";
    NodeOnLink "N202" Warning Geometry "Node lies on a link it is not connected to";
    Crossing "N203" Info Geometry "Links cross without a node";
    RepeatedLink "N204" Warning Geometry "Two links on the same route";
    LengthMismatch "N205" Warning Geometry "Length differs from the drawing";
    ShortLink "N206" Warning Geometry "Very short link";
    NoPosition "N207" Info Geometry "Nodes without coordinates";
    StaleDerived "N301" Warning Elevation "Data derived from outdated elevations";
    FailedElevation "N302" Warning Elevation "Elevation could not be fetched";
    SurfaceModel "N303" Info Elevation "Elevations include buildings and trees";
    CoarseElevation "N304" Info Elevation "Elevation grid coarser than the node spacing";
    ZeroElevation "N305" Warning Elevation "Elevation probably missing";
    ChangedElevation "N306" Info Elevation "Elevation changed since its source was recorded";
    SolverWarning "N401" Warning Results "Warning of the solver";

    NoSource "E101" Error Connectivity "No tank or reservoir";
    UnlinkedJunction "E102" Error Connectivity "Junction without a link";
    UnlinkedSource "E103" Warning Connectivity "Tank or reservoir without a link";
    NoSupply "E104" Error Connectivity "Part of the network has no source";
    CutOff "E105" Warning Connectivity "Supply shut off at the start";
    DeadEnds "E106" Info Connectivity "Dead ends";
    TankLevels "E201" Error Data "Tank data not usable";
    PumpUndefined "E202" Error Devices "Pump without a curve or power";
    PumpCurve "E203" Error Devices "Pump curve not usable";
    ControlTarget "E204" Error Data "Control or rule names a missing element";
    ControlledCheckValve "E205" Error Data "Control on a check valve or GPV setting";
    ValveAtSource "E206" Error Devices "PRV, PSV or FCV directly at a tank or reservoir";
    ValvePair "E207" Error Devices "Control valves that work against each other";
    WrongDirection "E208" Warning Devices "Pump or valve points against its supply";
    PrvSetting "E209" Warning Devices "Pressure reducing valve set above the limit";
    PressureDemand "E210" Error Data "Pressure limits of the demand model";
    Roughness "E211" Warning Data "Roughness outside the usual range of its formula";
    Diameter "E212" Warning Data "Diameter looks like a wrong unit";
    SmallMain "E301" Warning Design "Main below the minimum diameter";
    Unbalanced "E401" Error Results "Hydraulics not balanced";
    NegativePressure "E402" Error Results "Negative pressure";
    LowPressure "E403" Warning Results "Pressure below the limit";
    HighPressure "E404" Warning Results "Pressure above the limit";
    HighVelocity "E405" Warning Results "Velocity above the limit";
    LowVelocity "E406" Info Results "Velocity never reaches the minimum";
    HighHeadloss "E407" Warning Results "Unit head loss above the limit";
    WaterAge "E408" Warning Results "Water too old";
    Unsupplied "E409" Warning Results "Consumers without supply at times";
    DemandNotMet "E410" Warning Results "Demand not fully met";
    TankEmpties "E411" Warning Results "Tank runs empty";
    TankStaysFull "E412" Info Results "Tank full most of the time";
    TankDrift "E413" Info Results "Tank level does not return";
    PumpRange "E414" Warning Results "Pump works beyond its curve";
    PumpIdle "E415" Info Results "Pump never runs";

    NoOutfall "S101" Error Connectivity "No outfall";
    UnlinkedNode "S102" Warning Connectivity "Node without a link";
    NoRoute "S103" Error Connectivity "No route to an outfall";
    OutfallLinks "S104" Error Connectivity "Outfall connected more than once or drained by a link";
    MoreOutlets "S105" Error Connectivity "More than one outlet needs dynamic wave routing";
    Loop "S106" Error Connectivity "Loop needs dynamic wave routing";
    Regulator "S107" Error Connectivity "Regulator at a node without storage";
    DummyLink "S108" Error Connectivity "Dummy conduit or ideal pump next to other outlets";
    DividerLinks "S109" Error Connectivity "Flow divider not usable";
    PumpDepths "S201" Error Devices "Pump starts below its stop level";
    InitialDepth "S202" Error Data "Initial depth above the maximum depth";
    SeriesOrder "S203" Error Data "Time series not in rising order";
    Period "S204" Error Data "Simulation period";
    AdverseSlopeError "S301" Error Geometry "Conduit rises downstream";
    AdverseSlope "S302" Warning Geometry "Conduit rises downstream";
    NoFall "S303" Warning Geometry "Conduit without fall";
    NegativeOffset "S304" Warning Geometry "Conduit end below its node";
    CrownAboveRim "S305" Warning Geometry "Pipe crown above the manhole rim";
    HighOutlet "S306" Info Geometry "Outgoing pipe above the incoming pipe";
    RimLevel "S307" Warning Elevation "Rim does not match the ground";
    AgainstGround "S308" Info Geometry "Sewer runs against the ground slope";
    LowPoint "S309" Info Geometry "Ground low point on the route";
    FlatSlope "S401" Warning Design "Slope below the minimum";
    SteepSlope "S402" Warning Design "Slope above the maximum";
    SmallSewer "S403" Warning Design "Sewer below the minimum diameter";
    Cover "S404" Warning Design "Cover below the minimum";
    DeepManhole "S405" Warning Design "Manhole deeper than the maximum";
    Drop "S406" Info Design "Drop manhole needed";
    Spacing "S407" Warning Design "Manholes too far apart";
    SmallerDownstream "S408" Warning Design "Pipe gets smaller downstream";
    Flooding "S501" Error Results "Flooding";
    Surcharge "S502" Warning Results "Water level above the pipe crown";
    Fullness "S503" Warning Results "Sewer fuller than allowed";
    FastSewer "S504" Warning Results "Velocity above the limit";
    SlowSewer "S505" Info Results "Velocity never reaches the minimum";
    ContinuityError "S506" Error Results "Continuity error above 10 %";
    ContinuityWarning "S507" Warning Results "Continuity error above 5 %";
    ReverseFlow "S508" Info Results "Water flows backwards at times";
    StationError "S601" Error Devices "Lift station does not work as designed";
    StationWarning "S602" Warning Devices "Lift station needs attention";
    StationNote "S603" Info Devices "Lift station";
}

/// What a finding points at, for selection in the map and tables.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Element {
    Net(ElementRef),
    Sewer(SwmmElementRef),
    /// Curve, pattern, control, ... with its ID.
    Item(&'static str, String),
}

impl Element {
    pub fn id(&self) -> &str {
        match self {
            Self::Net(r) => &r.id,
            Self::Sewer(r) => &r.id,
            Self::Item(_, id) => id,
        }
    }

    pub fn label(&self) -> String {
        match self {
            Self::Net(r) => format!("{} {}", r.kind, r.id),
            Self::Sewer(r) => format!("{} {}", r.kind, r.id),
            Self::Item(kind, id) => format!("{kind} {id}"),
        }
    }
}

/// Design limit behind a finding. `value` is metric, in the criterion's own unit.
#[derive(Debug, Clone, PartialEq)]
pub struct LimitRef {
    pub name: &'static str,
    pub unit: &'static str,
    pub value: f64,
    pub source: Source,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Finding {
    pub rule: Rule,
    pub elements: Vec<Element>,
    pub message: String,
    pub suggestion: String,
    pub limit: Option<LimitRef>,
    /// A safe correction the program can make.
    pub fix: Option<Fix>,
}

impl Finding {
    pub fn severity(&self) -> Severity {
        self.rule.severity()
    }

    fn hint(&mut self, text: impl Into<String>) -> &mut Self {
        self.suggestion = text.into();
        self
    }

    fn limit(&mut self, l: &LimitRef) -> &mut Self {
        self.limit = Some(l.clone());
        self
    }

    fn fix(&mut self, f: Fix) -> &mut Self {
        self.fix = Some(f);
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotChecked {
    pub topic: String,
    pub reason: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Report {
    /// Errors first, then in rule order.
    pub findings: Vec<Finding>,
    pub not_checked: Vec<NotChecked>,
}

impl Report {
    fn add(&mut self, rule: Rule, elements: Vec<Element>, message: impl Into<String>) -> &mut Finding {
        let f = Finding { rule, elements, message: message.into(), suggestion: String::new(), limit: None, fix: None };
        self.findings.push(f);
        self.findings.last_mut().expect("just added")
    }

    fn skip(&mut self, topic: impl Into<String>, reason: impl Into<String>) {
        self.not_checked.push(NotChecked { topic: topic.into(), reason: reason.into() });
    }

    fn finish(mut self) -> Self {
        self.findings.sort_by_key(|f| (f.severity(), f.rule));
        self
    }

    pub fn count(&self, s: Severity) -> usize {
        self.findings.iter().filter(|f| f.severity() == s).count()
    }

    /// Findings per rule, most important first.
    pub fn by_rule(&self) -> Vec<(Rule, usize)> {
        let mut n: BTreeMap<(Severity, Rule), usize> = BTreeMap::new();
        for f in &self.findings {
            *n.entry((f.severity(), f.rule)).or_default() += 1;
        }
        n.into_iter().map(|((_, r), n)| (r, n)).collect()
    }

    pub fn summary(&self) -> String {
        let mut s = format!(
            "Errors: {}, warnings: {}, notes: {}.",
            self.count(Severity::Error), self.count(Severity::Warning), self.count(Severity::Info)
        );
        if !self.not_checked.is_empty() {
            let _ = write!(s, " Topics not checked: {}.", self.not_checked.len());
        }
        s
    }

    pub fn to_csv(&self) -> String {
        let mut s = String::from(
            "Severity,Code,Category,Title,Elements,Finding,What to do,Limit,Source of the limit,Automatic fix\n",
        );
        for f in &self.findings {
            let ids: Vec<String> = f.elements.iter().map(Element::label).collect();
            let row = [
                f.severity().as_str(), f.rule.code(), f.rule.category().as_str(), f.rule.title(), &ids.join("; "),
                &f.message, &f.suggestion, &f.limit.as_ref().map_or(String::new(), LimitRef::text),
                &f.limit.as_ref().map_or(String::new(), |l| l.source.to_string()),
                &f.fix.as_ref().map_or(String::new(), Fix::describe),
            ];
            let _ = writeln!(s, "{}", row.map(csv_field).join(","));
        }
        for n in &self.not_checked {
            let _ = writeln!(s, "Not checked,,,{},,{},,,,", csv_field(&n.topic), csv_field(&n.reason));
        }
        s
    }

    pub fn to_markdown(&self) -> String {
        let cell = |s: &str| s.replace('|', "\\|").replace(['\n', '\r'], " ");
        let mut s = format!("# Network review\n\n{}\n", self.summary());
        for &severity in Severity::ALL {
            if self.count(severity) == 0 {
                continue;
            }
            let _ = write!(s, "\n## {severity} ({})\n\n", self.count(severity));
            s.push_str("| Code | Elements | Finding | What to do | Limit |\n|---|---|---|---|---|\n");
            for f in self.findings.iter().filter(|f| f.severity() == severity) {
                const SHOWN: usize = 12;
                let mut ids = f.elements.iter().take(SHOWN).map(Element::label).collect::<Vec<_>>().join(", ");
                if f.elements.len() > SHOWN {
                    let _ = write!(ids, " and {} more", f.elements.len() - SHOWN);
                }
                let limit = f.limit.as_ref().map_or(String::new(), |l| format!("{} ({})", l.text(), l.source));
                let _ = writeln!(
                    s, "| {} {} | {} | {} | {} | {} |", f.rule.code(), cell(f.rule.title()), cell(&ids),
                    cell(&f.message), cell(&f.suggestion), cell(&limit)
                );
            }
        }
        if !self.not_checked.is_empty() {
            s.push_str("\n## Not checked\n\n");
            for n in &self.not_checked {
                let _ = writeln!(s, "- {}: {}", cell(&n.topic), cell(&n.reason));
            }
        }
        s
    }
}

impl LimitRef {
    fn text(&self) -> String {
        format!("{}: {} {}", self.name, fmt_trim(self.value, 4), self.unit).trim_end().to_owned()
    }
}

/// Tolerances of the data checks. They find drawing and typing mistakes and come from no standard.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewOptions {
    /// Accepted relative difference between entered and drawn length.
    pub length_tolerance: f64,
    /// Distance in metres below which nodes count as coincident. Without a coordinate system 0.5 %
    /// of the median drawn link length is used.
    pub snap_distance: f64,
    /// Links shorter than this many metres are reported.
    pub short_link: f64,
}

impl Default for ReviewOptions {
    fn default() -> Self {
        Self { length_tolerance: 0.1, snap_distance: 0.5, short_link: 1.0 }
    }
}

/// What both engines' checks need to know about a network, in graph index order.
struct Net<'a> {
    graph: Graph,
    nodes: Vec<Element>,
    links: Vec<Element>,
    pos: Vec<Point2>,
    vertices: Vec<&'a [Point2]>,
    /// Entered length in metres; `None` for links without one.
    lengths: Vec<Option<f64>>,
    crs: Option<&'a Crs>,
    design: &'a DesignSettings,
    options: &'a ReviewOptions,
    si: bool,
}

impl<'a> Net<'a> {
    fn epanet(m: &'a EpanetModel, options: &'a ReviewOptions) -> Self {
        let k = m.hydraulics.flow_units.meters_per_length();
        Self {
            graph: Graph::epanet(m),
            nodes: m.nodes().map(|n| Element::Net(ElementRef::new(n.kind, n.id))).collect(),
            links: m.links().map(|l| Element::Net(ElementRef::new(l.kind, l.id))).collect(),
            pos: m.nodes().map(|n| n.pos).collect(),
            vertices: m.links().map(|l| l.vertices).collect(),
            lengths: (0..m.link_count()).map(|i| m.pipes.get(i).map(|p| p.length * k)).collect(),
            crs: m.settings.crs.as_ref(),
            design: &m.settings.design,
            options,
            si: m.is_si(),
        }
    }

    fn swmm(m: &'a SwmmModel, options: &'a ReviewOptions) -> Self {
        let k = m.options.flow_units.meters_per_length();
        Self {
            graph: Graph::swmm(m),
            nodes: m.nodes().map(|n| Element::Sewer(SwmmElementRef::new(n.kind, n.id))).collect(),
            links: m.links().map(|l| Element::Sewer(SwmmElementRef::new(l.kind, l.id))).collect(),
            pos: m.nodes().map(|n| n.pos).collect(),
            vertices: m.links().map(|l| l.vertices).collect(),
            lengths: (0..m.link_count()).map(|i| m.conduits.get(i).map(|c| c.length * k)).collect(),
            crs: m.settings.crs.as_ref(),
            design: &m.settings.design,
            options,
            si: m.is_si(),
        }
    }

    fn node(&self, n: usize) -> Vec<Element> {
        vec![self.nodes[n].clone()]
    }

    fn link(&self, l: usize) -> Vec<Element> {
        vec![self.links[l].clone()]
    }

    fn all_nodes(&self, n: impl IntoIterator<Item = usize>) -> Vec<Element> {
        n.into_iter().map(|n| self.nodes[n].clone()).collect()
    }

    /// Metres as text in the project's length unit.
    fn length(&self, m: f64) -> String {
        if self.si { format!("{} m", fmt_trim(m, 2)) } else { format!("{} ft", fmt_trim(m / FT_TO_M, 2)) }
    }

    fn velocity(&self, v: f64) -> String {
        if self.si { format!("{} m/s", fmt_trim(v, 2)) } else { format!("{} ft/s", fmt_trim(v / FT_TO_M, 2)) }
    }

    fn diameter(&self, mm: f64) -> String {
        if self.si { format!("{} mm", fmt_trim(mm, 0)) } else { format!("{} in", fmt_trim(mm / 25.4, 1)) }
    }

    /// The design value of `c`; without one the topic is listed as not checked.
    fn criterion(&self, c: Criterion, r: &mut Report) -> Option<LimitRef> {
        let v = self.design.resolve(c);
        if v.value.is_none() {
            r.skip(c.display_name(), "The design basis has no value for it.");
        }
        v.value.map(|value| LimitRef { name: c.display_name(), unit: c.unit(), value, source: v.source })
    }

    fn identifiers(&self, max_len: usize, r: &mut Report) {
        for (what, elements) in [("nodes", &self.nodes), ("links", &self.links)] {
            let mut seen: HashMap<String, usize> = HashMap::with_capacity(elements.len());
            for e in elements {
                if let Err(why) = validate_id(e.id(), max_len).and_then(|t| {
                    if t == e.id() { Ok(()) } else { Err(RenameError::InvalidCharacter) }
                }) {
                    r.add(Rule::InvalidId, vec![e.clone()], format!(
                        "The solver cannot read the ID \"{}\": {why}.", e.id()
                    )).hint("Rename the element.");
                }
                let key = match e {
                    Element::Sewer(_) => e.id().to_ascii_uppercase(),
                    _ => e.id().to_owned(),
                };
                *seen.entry(key).or_default() += 1;
            }
            let mut twice: Vec<_> = seen.into_iter().filter(|(_, n)| *n > 1).collect();
            twice.sort();
            for (id, n) in twice {
                let same = |e: &&Element| match e {
                    Element::Sewer(s) => s.id.eq_ignore_ascii_case(&id),
                    _ => e.id() == id,
                };
                let which: Vec<Element> = elements.iter().filter(same).cloned().collect();
                let id = which[0].id().to_owned();
                let f = r.add(Rule::DuplicateId, which, format!(
                    "{n} {what} have the ID \"{id}\"; the solver refuses the network."
                ));
                f.hint("Rename all but one of them.");
                // Links refer to nodes by ID, so renaming a node would leave open which one is meant.
                if what == "links" {
                    f.fix(Fix::RenameDuplicates { id });
                }
            }
        }
    }

    fn ends(&self, link_ends: impl Iterator<Item = (&'a str, &'a str)>, r: &mut Report) {
        for (l, (a, b)) in link_ends.enumerate() {
            let missing: Vec<&str> = [a, b].into_iter().filter(|id| self.graph.node(id).is_none()).collect();
            if !missing.is_empty() {
                let ids = missing.iter().map(|m| format!("\"{m}\"")).collect::<Vec<_>>().join(" and ");
                r.add(Rule::DanglingLink, self.link(l), format!("The link refers to {ids}, which does not exist."))
                    .hint("Connect the link to an existing node or delete it.");
            } else if self.graph.ends[l].is_some_and(|(a, b)| a == b) {
                r.add(Rule::SelfLoop, self.link(l), format!("Both ends are at node \"{a}\"."))
                    .hint("Connect one end to another node or delete the link.")
                    .fix(Fix::Delete(self.links[l].clone()));
            }
        }
    }

    /// Checks shared by both engines on where elevations come from.
    fn elevations(
        &self, meta: &crate::geo::elevation::ElevationProjectMetadata,
        provenance: &BTreeMap<String, crate::geo::elevation::ElevationProvenance>, levels: &[Option<f64>], r: &mut Report,
    ) {
        use crate::geo::elevation::{DerivedDataStatus, ElevationOrigin};
        if meta.derived_data_status == DerivedDataStatus::Stale {
            r.add(Rule::StaleDerived, Vec::new(), meta.derived_data_header())
                .hint("Run the design and the simulation again before using depths, quantities or compliance results.");
        }
        let failed: Vec<_> = meta.failed_fetches.iter().filter_map(|f| Some((self.graph.node(&f.node_id)?, f))).collect();
        if let Some((_, first)) = failed.first() {
            let text = format!(
                "The elevation of {} nodes could not be fetched from {}; they keep an earlier value. First reason: {}",
                failed.len(), first.source_name, first.reason
            );
            r.add(Rule::FailedElevation, self.all_nodes(failed.iter().map(|f| f.0)), text)
                .hint("Fetch them again, choose another source or enter surveyed values.");
        }
        if meta.is_surface_model == Some(true) {
            r.add(Rule::SurfaceModel, Vec::new(), format!(
                "{} is a surface model: near buildings and trees it lies above the ground.", meta.source_name
            )).hint("Compare with a survey or use a terrain model before final design.");
        }
        if meta.spacing_below_source_resolution {
            let spacing = meta.median_node_spacing_meters.map_or(String::new(), |s| format!(" of {}", self.length(s)));
            r.add(Rule::CoarseElevation, Vec::new(), format!(
                "The median node spacing{spacing} is below the grid of {} ({}), so neighbouring nodes share one height and \
                 slopes between them are not reliable.", meta.source_name, self.length(meta.source_resolution_meters)
            )).hint("Use a finer terrain model or surveyed levels.");
        }
        // An elevation of exactly 0 among clearly higher ones was most likely never entered.
        let mut other: Vec<f64> = levels.iter().flatten().copied().filter(|z| *z != 0.0).collect();
        other.sort_by(f64::total_cmp);
        let median = other.get(other.len() / 2).copied().unwrap_or(0.0);
        let entered = |n: usize| {
            provenance.get(self.nodes[n].id()).is_some_and(|p| !matches!(p.origin, ElevationOrigin::Unknown))
        };
        let zero: Vec<usize> = (0..levels.len()).filter(|&n| levels[n] == Some(0.0) && !entered(n)).collect();
        if !zero.is_empty() && other.len() > zero.len() && other[0] > 5.0 && median > 20.0 {
            r.add(Rule::ZeroElevation, self.all_nodes(zero.iter().copied()), format!(
                "{} nodes have elevation 0 although the median of the others is {}.",
                zero.len(), fmt_trim(median, 1)
            )).hint("Enter or fetch the elevation of these nodes.");
        }
        let changed: Vec<usize> = provenance.iter()
            .filter_map(|(id, p)| Some((self.graph.node(id)?, p)))
            .filter(|(n, p)| levels[*n].is_some_and(|z| (z - p.value).abs() > 0.01))
            .map(|(n, _)| n)
            .collect();
        if !changed.is_empty() {
            r.add(Rule::ChangedElevation, self.all_nodes(changed.iter().copied()), format!(
                "{} nodes have another elevation than the one recorded with its source.", changed.len()
            )).hint("Confirm the new values; the recorded source no longer applies to them.");
        }
        if provenance.is_empty() && meta.last_fetch_timestamp.is_none() && !levels.is_empty() {
            r.skip("Source of the elevations", "The project does not record where its elevations come from.");
        }
    }
}

/// One finding per distinct solver warning, with how often and when it first came.
fn solver_warnings(warnings: &[String], rule: impl Fn(&str) -> Rule, r: &mut Report) {
    let mut seen: Vec<(&str, &str, usize)> = Vec::new();
    for w in warnings {
        // EPANET warnings read "At H:MM: text".
        let text = w.strip_prefix("At ").and_then(|t| t.split_once(": ")).map_or(w.as_str(), |t| t.1);
        match seen.iter_mut().find(|s| s.0 == text) {
            Some(s) => s.2 += 1,
            None => seen.push((text, w, 1)),
        }
    }
    for (text, first, n) in seen {
        let times = if n > 1 { format!(" ({n} times)") } else { String::new() };
        let rule = rule(text);
        r.add(rule, Vec::new(), format!("{}{times}.", first.trim_end_matches('.'))).hint(match rule {
            Rule::Unbalanced => "Do not use these results. Look for closed links, extreme values and too few trials.",
            _ => "Check whether the results are still usable at that time.",
        });
    }
}

/// Position of the first value that does not exceed the one before it.
fn first_not_rising(x: impl Iterator<Item = f64>) -> Option<usize> {
    let v: Vec<f64> = x.collect();
    v.windows(2).position(|w| !(w[1] > w[0])).map(|i| i + 1)
}

#[cfg(test)]
mod tests;
