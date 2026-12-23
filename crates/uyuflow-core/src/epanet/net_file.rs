//! Reader for the binary `.net` project files of the EPANET 2.0 / 2.2 Windows program.
//!
//! The file is a Delphi `TWriter` stream: every value is preceded by a type byte. Layout and
//! property order follow `Ufileio.pas` and `Uglobals.pas` of the published EPANET 2.2 editor;
//! what is written to the engine follows its `Uexport.pas`.

use std::collections::HashSet;
use std::io;
use std::path::Path;

use super::inp::{ParseIssue, Parsed, control_line, parse_time, read_rules};
use super::model::*;
use crate::geometry::{BBox, Point2};
use crate::units::FlowUnit;
use crate::util::{decode_text, parse_num};

const SIGNATURE: &[u8] = b"\x06\x09<EPANET2>";
/// Markers for "not placed on the map", of current and of older editors.
const NO_COORD: [f64; 2] = [-9_999_999.0, -1.0e10];
/// First version with head error, flow change, pressure driven demand and tank overflow.
const VERSION_2_2: i64 = 20_200;

#[derive(Debug, thiserror::Error)]
pub enum NetError {
    #[error("this is not an EPANET 2 network file (.net)")]
    NotNet,
    #[error("this .net file has version {0}, only EPANET 2 files (20000 to 20399) can be read")]
    Version(i64),
    #[error("the file is damaged or incomplete: it ends while reading {0}")]
    Truncated(&'static str),
    #[error("the file is damaged: unexpected data of type {tag} at byte {offset} while reading {section}")]
    Damaged { section: &'static str, tag: u8, offset: usize },
    /// Without it every number in the file would be ambiguous.
    #[error("the file states an unknown {0} \"{1}\"")]
    Unknown(&'static str, String),
    #[error("the file could not be read: {0}")]
    Io(#[from] io::Error),
}

type Res<T> = Result<T, NetError>;

pub fn is_net(bytes: &[u8]) -> bool {
    bytes.starts_with(SIGNATURE)
}

pub fn read(path: &Path) -> Res<Parsed<EpanetModel>> {
    parse(&std::fs::read(path)?)
}

/// Decodes a `.net` file. The network must be complete: damage inside it is an error. Damage in
/// the map decoration behind it, and single unusable values, are reported as issues.
pub fn parse(bytes: &[u8]) -> Res<Parsed<EpanetModel>> {
    if !is_net(bytes) {
        return Err(NetError::NotNet);
    }
    let mut im = Import {
        r: Stream { data: bytes, at: SIGNATURE.len(), section: "the header" },
        m: EpanetModel::default(),
        issues: Vec::new(),
        nodes: HashSet::new(),
        links: HashSet::new(),
        unplaced: Vec::new(),
    };
    let version = im.r.int()?;
    if !(20_000..=20_399).contains(&version) {
        return Err(NetError::Version(version));
    }
    im.network(version)?;
    Ok(Parsed { model: im.m, issues: im.issues })
}

/// Cursor over the typed values of the stream.
struct Stream<'a> {
    data: &'a [u8],
    at: usize,
    section: &'static str,
}

impl<'a> Stream<'a> {
    fn bytes(&mut self, n: usize) -> Res<&'a [u8]> {
        let end = self.at.checked_add(n).ok_or(NetError::Truncated(self.section))?;
        let s = self.data.get(self.at..end).ok_or(NetError::Truncated(self.section))?;
        self.at = end;
        Ok(s)
    }

    fn array<const N: usize>(&mut self) -> Res<[u8; N]> {
        let mut out = [0; N];
        out.copy_from_slice(self.bytes(N)?);
        Ok(out)
    }

    fn byte(&mut self) -> Res<u8> {
        Ok(self.array::<1>()?[0])
    }

    fn damaged(&self, tag: u8) -> NetError {
        NetError::Damaged { section: self.section, tag, offset: self.at.saturating_sub(1) }
    }

    fn string(&mut self) -> Res<String> {
        let long = |s: &mut Self| -> Res<usize> { Ok(u32::from_le_bytes(s.array()?) as usize) };
        Ok(match self.byte()? {
            6 | 7 => {
                let n = usize::from(self.byte()?);
                decode_text(self.bytes(n)?)
            }
            12 => {
                let n = long(self)?;
                decode_text(self.bytes(n)?)
            }
            18 => {
                let n = long(self)?.checked_mul(2).ok_or(NetError::Truncated(self.section))?;
                let units = self.bytes(n)?.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c));
                char::decode_utf16(units).map(|c| c.unwrap_or('\u{FFFD}')).collect()
            }
            20 => {
                let n = long(self)?;
                String::from_utf8_lossy(self.bytes(n)?).into_owned()
            }
            tag => return Err(self.damaged(tag)),
        })
    }

    fn int(&mut self) -> Res<i64> {
        let tag = self.byte()?;
        self.int_body(tag)
    }

    fn int_body(&mut self, tag: u8) -> Res<i64> {
        Ok(match tag {
            2 => i8::from_le_bytes(self.array()?).into(),
            3 => i16::from_le_bytes(self.array()?).into(),
            4 => i32::from_le_bytes(self.array()?).into(),
            19 => i64::from_le_bytes(self.array()?),
            tag => return Err(self.damaged(tag)),
        })
    }

    /// A number of items. Each takes at least one byte, so larger counts prove damage and are
    /// refused before any loop runs.
    fn count(&mut self) -> Res<usize> {
        let n = usize::try_from(self.int()?).map_err(|_| self.damaged(0))?;
        if n > self.data.len() - self.at { Err(NetError::Truncated(self.section)) } else { Ok(n) }
    }

    fn boolean(&mut self) -> Res<bool> {
        match self.byte()? {
            8 => Ok(false),
            9 => Ok(true),
            tag => Err(self.damaged(tag)),
        }
    }

    fn float(&mut self) -> Res<f64> {
        Ok(match self.byte()? {
            // 80-bit x87 number: explicit 64-bit mantissa, 15-bit exponent, sign.
            5 => {
                let mantissa = u64::from_le_bytes(self.array()?);
                let word = u16::from_le_bytes(self.array()?);
                let magnitude = match i32::from(word & 0x7FFF) {
                    0x7FFF => f64::NAN,
                    e => mantissa as f64 * 2f64.powi(e - 16_383 - 63),
                };
                if word & 0x8000 != 0 { -magnitude } else { magnitude }
            }
            15 => f32::from_le_bytes(self.array()?).into(),
            16 => i64::from_le_bytes(self.array()?) as f64 / 1e4,
            17 | 21 => f64::from_le_bytes(self.array()?),
            tag => self.int_body(tag)? as f64,
        })
    }

    /// Strings up to an end marker.
    fn list(&mut self) -> Res<Vec<String>> {
        match self.byte()? {
            1 => {}
            tag => return Err(self.damaged(tag)),
        }
        let mut out = Vec::new();
        loop {
            match self.data.get(self.at) {
                Some(0) => {
                    self.at += 1;
                    return Ok(out);
                }
                Some(_) => out.push(self.string()?),
                None => return Err(NetError::Truncated(self.section)),
            }
        }
    }

    /// Property texts of one element, addressed by the editor's property numbers.
    fn props(&mut self) -> Res<Props> {
        let n = self.count()?;
        (0..n).map(|_| self.string()).collect::<Res<_>>().map(Props)
    }

    fn id(&mut self) -> Res<String> {
        Ok(self.string()?.trim().to_owned())
    }
}

struct Props(Vec<String>);

impl Props {
    /// Blank when absent; `#N/A` is the editor's text for "no value".
    fn s(&self, i: usize) -> &str {
        self.0.get(i).map_or("", |s| s.trim()).trim_start_matches("#N/A")
    }

    fn own(&self, i: usize) -> String {
        self.s(i).to_owned()
    }
}

/// Element being read, for messages.
type Owner<'a> = (&'static str, &'a str);

struct Import<'a> {
    r: Stream<'a>,
    m: EpanetModel,
    issues: Vec<ParseIssue>,
    nodes: HashSet<String>,
    links: HashSet<String>,
    /// Nodes without usable coordinates.
    unplaced: Vec<String>,
}

impl Import<'_> {
    fn issue(&mut self, message: impl Into<String>) {
        self.issues.push(ParseIssue { line: 0, message: message.into() });
    }

    /// Optional number: `None` when blank, reported when unreadable.
    fn opt(&mut self, d: &Props, i: usize, (kind, id): Owner<'_>, what: &str) -> Option<f64> {
        let text = d.s(i);
        if text.is_empty() {
            return None;
        }
        let v = parse_num(text);
        if v.is_none() {
            self.issue(format!("{kind} \"{id}\": the {what} \"{text}\" is not a number and was left out"));
        }
        v
    }

    /// Number the engine cannot do without. A missing one becomes 0, which the engine rejects or
    /// the engineer sees, rather than a plausible invention.
    fn req(&mut self, d: &Props, i: usize, (kind, id): Owner<'_>, what: &str) -> f64 {
        parse_num(d.s(i)).unwrap_or_else(|| {
            self.issue(format!("{kind} \"{id}\" has no usable {what} (\"{}\"); it was set to 0, please enter it", d.s(i)));
            0.0
        })
    }

    fn coord(&mut self) -> Res<Option<Point2>> {
        let p = Point2::new(self.r.float()?, self.r.float()?);
        let good = |v: f64| v.is_finite() && v.abs() < 1e12 && !NO_COORD.contains(&v);
        Ok((good(p.x) && good(p.y)).then_some(p))
    }

    /// ID and map position of a node.
    fn node(&mut self) -> Res<(String, Point2)> {
        let (id, p) = (self.r.id()?, self.coord()?);
        if p.is_none() {
            self.unplaced.push(id.clone());
        }
        Ok((id, p.unwrap_or_default()))
    }

    /// Whether the element can be added: named, and named only once in its ID space.
    fn admit(&mut self, (kind, id): Owner<'_>, link: bool) -> bool {
        if id.is_empty() {
            self.issue(format!("a {kind} without an ID was left out"));
            return false;
        }
        if let Err(e) = validate_id(id, EpanetModel::MAX_ID) {
            self.issue(format!("{kind} \"{id}\" must be renamed before a simulation: {e}"));
        }
        let fresh = if link { &mut self.links } else { &mut self.nodes }.insert(id.to_owned());
        if !fresh {
            self.issue(format!("{kind} \"{id}\" is defined twice; the second definition was left out"));
        }
        fresh
    }

    /// Source strength, pattern and type are neighbours in every node type. The editor passes a
    /// source to the engine only when its strength is positive.
    fn source(&mut self, d: &Props, at: usize, owner: Owner<'_>) -> Option<QualitySource> {
        let strength = self.opt(d, at, owner, "source quality").filter(|v| *v > 0.0)?;
        let kind = SourceType::parse(d.s(at + 2));
        if kind.is_none() {
            self.issue(format!("{} \"{}\": \"{}\" is not a source type; the source was left out", owner.0, owner.1, d.s(at + 2)));
        }
        Some(QualitySource { kind: kind?, strength, pattern: d.own(at + 1) })
    }

    fn network(&mut self, version: i64) -> Res<()> {
        let mut stated = [0i64; 10];
        for n in &mut stated {
            *n = self.r.int()?;
        }
        self.r.section = "the project options";
        let title = self.r.string()?;
        let notes = self.r.list()?;
        self.m.title = std::iter::once(&title).chain(&notes).map(|l| l.trim().to_owned()).filter(|l| !l.is_empty()).collect();
        let options = self.r.props()?;
        self.options(&options, version)?;
        self.m.defaults = ProjectDefaults::for_units(self.m.hydraulics.flow_units, self.m.hydraulics.headloss);
        self.m.defaults.auto_length = self.r.boolean()?;

        self.r.section = "the time patterns";
        for _ in 0..self.r.count()? {
            self.pattern()?;
        }
        self.r.section = "the curves";
        for _ in 0..self.r.count()? {
            self.curve()?;
        }
        self.r.section = "the junctions";
        for _ in 0..self.r.count()? {
            self.junction()?;
        }
        self.r.section = "the reservoirs";
        for _ in 0..self.r.count()? {
            self.reservoir()?;
        }
        self.r.section = "the tanks";
        for _ in 0..self.r.count()? {
            self.tank(version)?;
        }
        self.r.section = "the pipes";
        for _ in 0..self.r.count()? {
            self.pipe()?;
        }
        self.r.section = "the pumps";
        for _ in 0..self.r.count()? {
            self.pump()?;
        }
        self.r.section = "the valves";
        for _ in 0..self.r.count()? {
            self.valve()?;
        }
        self.r.section = "the controls";
        self.controls()?;

        if let Err(e) = self.decoration() {
            self.issue(format!("the network is complete, but its map labels or backdrop could not be read ({e})"));
        }
        self.check(&stated);
        Ok(())
    }

    fn pattern(&mut self) -> Res<()> {
        let (id, comment, rows) = (self.r.id()?, self.r.string()?, self.r.list()?);
        let mut multipliers = Vec::with_capacity(rows.len());
        for (i, text) in rows.iter().enumerate() {
            multipliers.push(parse_num(text).unwrap_or_else(|| {
                // Dropping it would shift every later value in time.
                self.issue(format!("pattern \"{id}\": multiplier {} (\"{}\") is not a number and was set to 1", i + 1, text.trim()));
                1.0
            }));
        }
        self.m.patterns.push(Pattern { id, comment: comment.trim().to_owned(), multipliers });
        Ok(())
    }

    fn curve(&mut self) -> Res<()> {
        let (id, comment, kind) = (self.r.id()?, self.r.string()?, self.r.string()?);
        let (xs, ys) = (self.r.list()?, self.r.list()?);
        if xs.len() != ys.len() {
            self.issue(format!("curve \"{id}\" has {} X values but {} Y values; only complete pairs were read", xs.len(), ys.len()));
        }
        let mut points = Vec::with_capacity(xs.len().min(ys.len()));
        for (x, y) in xs.iter().zip(&ys) {
            match (parse_num(x), parse_num(y)) {
                (Some(x), Some(y)) => points.push(Point2::new(x, y)),
                _ if x.trim().is_empty() && y.trim().is_empty() => {}
                _ => self.issue(format!("curve \"{id}\": the point (\"{}\", \"{}\") is not numeric and was left out", x.trim(), y.trim())),
            }
        }
        let kind = CurveType::parse(&kind).unwrap_or(CurveType::Generic);
        self.m.curves.push(Curve { id, kind, comment: comment.trim().to_owned(), points });
        Ok(())
    }

    fn junction(&mut self) -> Res<()> {
        let ((id, p), d, list) = (self.node()?, self.r.props()?, self.r.list()?);
        let owner = ("junction", id.as_str());
        let mut j = Junction { x: p.x, y: p.y, description: d.own(0), tag: d.own(1), ..Junction::default() };
        j.elevation = self.req(&d, 2, owner, "elevation");
        // The list counts only from two categories on; a single demand is kept in the properties.
        if list.len() >= 2 {
            for row in &list {
                let mut part = row.split('\r').map(str::trim);
                let (base, pattern, category) = (part.next().unwrap_or(""), part.next().unwrap_or(""), part.next().unwrap_or(""));
                match parse_num(base) {
                    Some(base) => j.demands.push(Demand { base, pattern: pattern.into(), category: category.into() }),
                    None if base.is_empty() && pattern.is_empty() => {}
                    None => self.issue(format!("junction \"{id}\": the demand \"{base}\" is not a number and was left out")),
                }
            }
        } else {
            let base = self.opt(&d, 3, owner, "base demand").unwrap_or(0.0);
            let category = list.first().and_then(|r| r.split('\r').nth(2)).map_or("", str::trim).to_owned();
            if base != 0.0 || !d.s(4).is_empty() || !category.is_empty() {
                j.demands.push(Demand { base, pattern: d.own(4), category });
            }
        }
        j.emitter = self.opt(&d, 6, owner, "emitter coefficient").filter(|v| *v != 0.0);
        j.initial_quality = self.opt(&d, 7, owner, "initial quality").unwrap_or(0.0);
        j.source = self.source(&d, 8, owner);
        if self.admit(owner, false) {
            self.m.junctions.push(Junction { id, ..j });
        }
        Ok(())
    }

    fn reservoir(&mut self) -> Res<()> {
        let ((id, p), d) = (self.node()?, self.r.props()?);
        let owner = ("reservoir", id.as_str());
        let r = Reservoir {
            x: p.x,
            y: p.y,
            description: d.own(0),
            tag: d.own(1),
            head: self.req(&d, 2, owner, "total head"),
            head_pattern: d.own(3),
            initial_quality: self.opt(&d, 4, owner, "initial quality").unwrap_or(0.0),
            source: self.source(&d, 5, owner),
            ..Reservoir::default()
        };
        if self.admit(owner, false) {
            self.m.reservoirs.push(Reservoir { id, ..r });
        }
        Ok(())
    }

    fn tank(&mut self, version: i64) -> Res<()> {
        let ((id, p), d) = (self.node()?, self.r.props()?);
        let owner = ("tank", id.as_str());
        let mixing = match d.s(9) {
            "" => MixingModel::Mixed,
            text => MixingModel::parse(text).unwrap_or_else(|| {
                self.issue(format!("tank \"{id}\": \"{text}\" is not a mixing model; complete mixing is assumed"));
                MixingModel::Mixed
            }),
        };
        let t = Tank {
            x: p.x,
            y: p.y,
            description: d.own(0),
            tag: d.own(1),
            elevation: self.req(&d, 2, owner, "elevation"),
            init_level: self.req(&d, 3, owner, "initial level"),
            min_level: self.req(&d, 4, owner, "minimum level"),
            max_level: self.req(&d, 5, owner, "maximum level"),
            diameter: self.req(&d, 6, owner, "diameter"),
            min_volume: self.opt(&d, 7, owner, "minimum volume").unwrap_or(0.0),
            volume_curve: d.own(8),
            can_overflow: version >= VERSION_2_2 && d.s(16).eq_ignore_ascii_case("YES"),
            mixing,
            mixing_fraction: self.opt(&d, 10, owner, "mixing fraction").filter(|_| mixing == MixingModel::TwoCompartment),
            bulk_coeff: self.opt(&d, 11, owner, "reaction coefficient"),
            initial_quality: self.opt(&d, 12, owner, "initial quality").unwrap_or(0.0),
            source: self.source(&d, 13, owner),
            ..Tank::default()
        };
        if self.admit(owner, false) {
            self.m.tanks.push(Tank { id, ..t });
        }
        Ok(())
    }

    /// ID, end nodes, vertices and properties, common to all links.
    fn link(&mut self) -> Res<(String, String, String, Vec<Point2>, Props)> {
        let (id, start, end) = (self.r.id()?, self.r.id()?, self.r.id()?);
        let n = self.r.count()?;
        let bends = (0..n).map(|_| self.coord()).collect::<Res<Vec<_>>>()?;
        let vertices: Vec<Point2> = bends.iter().copied().flatten().collect();
        if vertices.len() < bends.len() {
            self.issue(format!("link \"{id}\": bends without usable coordinates were left out"));
        }
        Ok((id, start, end, vertices, self.r.props()?))
    }

    fn pipe(&mut self) -> Res<()> {
        let (id, start, end, vertices, d) = self.link()?;
        let owner = ("pipe", id.as_str());
        let status = PipeStatus::parse(d.s(6)).unwrap_or_else(|| {
            if !d.s(6).is_empty() {
                self.issue(format!("pipe \"{id}\": \"{}\" is not a status; the pipe was left open", d.s(6)));
            }
            PipeStatus::Open
        });
        let p = Pipe {
            start,
            end,
            vertices,
            description: d.own(0),
            tag: d.own(1),
            length: self.req(&d, 2, owner, "length"),
            diameter: self.req(&d, 3, owner, "diameter"),
            roughness: self.req(&d, 4, owner, "roughness"),
            minor_loss: self.opt(&d, 5, owner, "minor loss coefficient").unwrap_or(0.0),
            status,
            bulk_coeff: self.opt(&d, 7, owner, "bulk coefficient"),
            wall_coeff: self.opt(&d, 8, owner, "wall coefficient"),
            ..Pipe::default()
        };
        if self.admit(owner, true) {
            self.m.pipes.push(Pipe { id, ..p });
        }
        Ok(())
    }

    fn pump(&mut self) -> Res<()> {
        let (id, start, end, vertices, d) = self.link()?;
        let owner = ("pump", id.as_str());
        let p = Pump {
            start,
            end,
            vertices,
            description: d.own(0),
            tag: d.own(1),
            head_curve: d.own(2),
            power: self.opt(&d, 3, owner, "power"),
            speed: self.opt(&d, 4, owner, "speed"),
            speed_pattern: d.own(5),
            status: if d.s(6).eq_ignore_ascii_case("CLOSED") { PumpStatus::Closed } else { PumpStatus::Open },
            efficiency_curve: d.own(7),
            energy_price: self.opt(&d, 8, owner, "energy price"),
            price_pattern: d.own(9),
            ..Pump::default()
        };
        if p.head_curve.is_empty() && p.power.is_none() {
            self.issue(format!("pump \"{id}\" has neither a head curve nor a power; enter one before a simulation"));
        }
        if self.admit(owner, true) {
            self.m.pumps.push(Pump { id, ..p });
        }
        Ok(())
    }

    fn valve(&mut self) -> Res<()> {
        let (id, start, end, vertices, d) = self.link()?;
        let owner = ("valve", id.as_str());
        let Some(kind) = ValveType::parse(d.s(3)) else {
            self.issue(format!("valve \"{id}\" has the unknown type \"{}\" and was left out", d.s(3)));
            return Ok(());
        };
        let gpv = kind == ValveType::Gpv;
        let v = Valve {
            start,
            end,
            vertices,
            description: d.own(0),
            tag: d.own(1),
            diameter: self.req(&d, 2, owner, "diameter"),
            kind,
            setting: if gpv { 0.0 } else { self.opt(&d, 4, owner, "setting").unwrap_or(0.0) },
            curve: if gpv { d.own(4) } else { String::new() },
            minor_loss: self.opt(&d, 5, owner, "minor loss coefficient").unwrap_or(0.0),
            status: ValveStatus::parse(d.s(6)).unwrap_or(ValveStatus::None),
            ..Valve::default()
        };
        if self.admit(owner, true) {
            self.m.valves.push(Valve { id, ..v });
        }
        Ok(())
    }

    fn controls(&mut self) -> Res<()> {
        for line in self.r.list()? {
            let line = control_line(&line);
            if !line.is_empty() {
                self.m.controls.push(line);
            }
        }
        let lines = self.r.list()?;
        let (rules, early) = read_rules(lines.iter().map(String::as_str));
        self.m.rules = rules;
        for i in early {
            self.issue(format!("the control line \"{}\" comes before any RULE header and was left out", lines[i].trim()));
        }
        Ok(())
    }

    /// Labels, map extent and backdrop. Display settings, legends, calibration file names and page
    /// setup of the Windows program follow and are not used.
    fn decoration(&mut self) -> Res<()> {
        self.r.section = "the map labels";
        for key in 1..=self.r.count()? {
            let text = self.r.string()?;
            let p = Point2::new(self.r.float()?, self.r.float()?);
            let anchor_node = self.r.id()?;
            self.r.string()?; // font name, size, bold, italic, meter type, metered element
            self.r.int()?;
            self.r.boolean()?;
            self.r.boolean()?;
            self.r.int()?;
            self.r.string()?;
            if p.is_finite() && p.x.abs() < 1e12 && p.y.abs() < 1e12 {
                self.m.labels.push(MapLabel { key: key as u32, x: p.x, y: p.y, text, anchor_node });
            }
        }
        self.r.section = "the map dimensions";
        let (x1, y1, x2, y2) = (self.r.float()?, self.r.float()?, self.r.float()?, self.r.float()?);
        if x1.is_finite() && y1.is_finite() && x2.is_finite() && y2.is_finite() && x1 != x2 && y1 != y2 {
            self.m.backdrop.dimensions = Some(BBox::new(x1.min(x2), y1.min(y2), x1.max(x2), y1.max(y2)));
        }
        self.m.backdrop.units = match self.r.int()? {
            0 => MapUnits::Feet,
            1 => MapUnits::Meters,
            2 => MapUnits::Degrees,
            _ => MapUnits::None,
        };
        self.r.section = "the backdrop";
        let file = self.r.string()?;
        let offset = Point2::new(self.r.float()?, self.r.float()?);
        self.m.backdrop.file = file.trim().to_owned();
        self.m.backdrop.offset = if offset.is_finite() { offset } else { Point2::default() };
        Ok(())
    }

    /// Cross-checks that need the whole network.
    fn check(&mut self, stated: &[i64; 10]) {
        let m = &self.m;
        let found = [
            ("junctions", m.junctions.len()), ("reservoirs", m.reservoirs.len()), ("tanks", m.tanks.len()),
            ("pipes", m.pipes.len()), ("pumps", m.pumps.len()), ("valves", m.valves.len()),
        ];
        let mut notes: Vec<String> = found
            .iter()
            .zip(stated)
            .filter(|((_, n), s)| i64::try_from(*n) != Ok(**s))
            .map(|((what, n), s)| format!("the file announces {s} {what} but {n} were read"))
            .collect();
        for l in m.links() {
            for end in [l.start, l.end] {
                if !self.nodes.contains(end) {
                    notes.push(format!("{} \"{}\" refers to node \"{end}\", which does not exist", l.kind, l.id));
                }
            }
        }
        if !self.unplaced.is_empty() {
            let more = if self.unplaced.len() > 5 { ", …" } else { "" };
            let names = self.unplaced.iter().take(5).map(String::as_str).collect::<Vec<_>>().join(", ");
            notes.push(format!("no map position in the file, placed at 0, 0: {names}{more} ({} nodes)", self.unplaced.len()));
        }
        for n in notes {
            self.issue(n);
        }
    }

    fn options(&mut self, d: &Props, version: i64) -> Res<()> {
        let project: Owner<'_> = ("project", "options");
        self.m.hydraulics.flow_units =
            FlowUnit::parse(d.s(0)).ok_or_else(|| NetError::Unknown("flow unit", d.own(0)))?;
        self.m.hydraulics.headloss =
            HeadlossFormula::parse(d.s(1)).ok_or_else(|| NetError::Unknown("head loss formula", d.own(1)))?;
        macro_rules! set {
            ($($i:literal $what:literal => $($field:ident).+;)+) => { $(
                if let Some(v) = self.opt(d, $i, project, $what) { self.m.$($field).+ = v; }
            )+ };
        }
        macro_rules! set_int {
            ($($i:literal $what:literal => $($field:ident).+;)+) => { $(
                if let Some(v) = self.opt(d, $i, project, $what) { self.m.$($field).+ = v.clamp(0.0, 1e9) as u32; }
            )+ };
        }
        set! {
            2 "specific gravity" => hydraulics.specific_gravity;
            3 "viscosity" => hydraulics.viscosity;
            5 "accuracy" => hydraulics.accuracy;
            8 "demand multiplier" => hydraulics.demand_multiplier;
            9 "emitter exponent" => hydraulics.emitter_exponent;
            13 "diffusivity" => quality.diffusivity;
            15 "quality tolerance" => quality.tolerance;
            17 "bulk reaction order" => reactions.bulk_order;
            // The editor has one bulk order for pipes and tanks.
            17 "bulk reaction order" => reactions.tank_order;
            19 "global bulk coefficient" => reactions.global_bulk;
            20 "global wall coefficient" => reactions.global_wall;
            21 "limiting concentration" => reactions.limiting_potential;
            22 "wall coefficient correlation" => reactions.roughness_correlation;
            32 "pump efficiency" => energy.global_efficiency;
            33 "energy price" => energy.global_price;
            35 "demand charge" => energy.demand_charge;
            38 "damping limit" => hydraulics.damp_limit;
        }
        set_int! {
            4 "number of trials" => hydraulics.trials;
            36 "status check frequency" => hydraulics.check_freq;
            37 "maximum status checks" => hydraulics.max_check;
        }
        (self.m.hydraulics.unbalanced, self.m.hydraulics.unbalanced_trials) =
            if d.s(6).eq_ignore_ascii_case("STOP") { (Unbalanced::Stop, 0) } else { (Unbalanced::Continue, 10) };
        self.m.hydraulics.default_pattern = d.own(7);
        self.m.energy.price_pattern = d.own(34);
        if !d.s(10).is_empty() {
            self.m.report.status = d.s(10).to_ascii_uppercase();
        }
        // Stored as a word, unlike the bulk order.
        self.m.reactions.wall_order = if ["ZERO", "0"].contains(&d.s(18).to_ascii_uppercase().as_str()) { 0.0 } else { 1.0 };

        let q = &mut self.m.quality;
        match QualityAnalysis::parse(d.s(11)) {
            None if d.s(11).is_empty() => {}
            Some(a) => q.analysis = a,
            None => (q.analysis, q.chemical_name) = (QualityAnalysis::Chemical, d.own(11)),
        }
        if !d.s(12).is_empty() {
            q.chemical_units = d.own(12);
        }
        q.trace_node = d.own(14);

        let mut time = |i: usize, what: &str| {
            let text = d.s(i);
            let mut words = text.split_whitespace();
            let v = parse_time(words.next()?, words.next().unwrap_or(""));
            if v.is_none() {
                self.issue(format!("the {what} \"{text}\" is not a time; EPANET's default is used"));
            }
            v
        };
        let read = [
            time(23, "duration"), time(24, "hydraulic time step"), time(26, "pattern time step"),
            time(27, "pattern start"), time(28, "report time step"), time(29, "report start"), time(30, "clock start time"),
        ];
        let mut quality_step = time(25, "quality time step");
        // Early files hold the quality step in minutes; a plain number above 1 cannot be hours.
        if let Some(minutes) = parse_num(d.s(25)).filter(|v| *v > 1.0) {
            quality_step = Some((minutes * 60.0).round() as i64);
            self.issue(format!("the quality time step \"{}\" was read as minutes, as EPANET does", d.s(25)));
        }
        let t = &mut self.m.times;
        let step = |v: Option<i64>, old: i64| v.filter(|v| *v > 0).unwrap_or(old);
        t.duration = read[0].unwrap_or(t.duration);
        t.hydraulic_step = step(read[1], t.hydraulic_step);
        t.pattern_step = step(read[2], t.pattern_step);
        t.pattern_start = read[3].unwrap_or(t.pattern_start);
        t.report_step = step(read[4], t.pattern_step);
        t.report_start = read[5].unwrap_or(t.report_start);
        t.start_clock = read[6].unwrap_or(t.start_clock) % 86_400;
        t.quality_step = quality_step.filter(|v| *v > 0);
        t.statistic = ReportStatistic::parse(d.s(31)).unwrap_or(ReportStatistic::None);

        if version >= VERSION_2_2 {
            set! {
                39 "head error limit" => hydraulics.head_error;
                40 "flow change limit" => hydraulics.flow_change;
                42 "minimum pressure" => hydraulics.minimum_pressure;
                43 "required pressure" => hydraulics.required_pressure;
                44 "pressure exponent" => hydraulics.pressure_exponent;
            }
            self.m.hydraulics.demand_model = DemandModel::parse(d.s(41)).unwrap_or(DemandModel::Dda);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::epanet::engine::EpanetEngine;
    use crate::epanet::inp;

    const NETS: [&[u8]; 4] = [
        include_bytes!("../../../../assets/net_ref/Net1.net"),
        include_bytes!("../../../../assets/net_ref/Net2.net"),
        include_bytes!("../../../../assets/net_ref/Net3.net"),
        include_bytes!("../../../../assets/net_ref/Net4.net"),
    ];
    const INPS: [&str; 3] = [
        include_str!("../../../../assets/samples/Net1.inp"),
        include_str!("../../../../assets/samples/Net2.inp"),
        include_str!("../../../../assets/samples/Net3.inp"),
    ];

    /// Writer of the same stream format, for synthetic files.
    #[derive(Default)]
    struct Out(Vec<u8>);

    impl Out {
        fn int(&mut self, v: i32) -> &mut Self {
            self.0.push(4);
            self.0.extend(v.to_le_bytes());
            self
        }
        fn raw(&mut self, s: &[u8]) -> &mut Self {
            self.0.extend([6, s.len() as u8]);
            self.0.extend(s);
            self
        }
        fn s(&mut self, s: &str) -> &mut Self {
            self.raw(s.as_bytes())
        }
        fn f(&mut self, v: f64) -> &mut Self {
            self.0.push(21);
            self.0.extend(v.to_le_bytes());
            self
        }
        fn list(&mut self, items: &[&str]) -> &mut Self {
            self.0.push(1);
            items.iter().for_each(|i| { self.s(i); });
            self.0.push(0);
            self
        }
        fn props(&mut self, n: usize, set: &[(usize, &str)]) -> &mut Self {
            self.int(n as i32);
            for i in 0..n {
                let text = set.iter().find(|s| s.0 == i).map_or("", |s| s.1);
                self.s(text);
            }
            self
        }
        /// Header, counts, title and options of a 2.2 file.
        fn start(counts: [i32; 10], options: &[(usize, &str)]) -> Self {
            let mut o = Self::default();
            o.s("<EPANET2>").int(20_201);
            counts.iter().for_each(|c| { o.int(*c); });
            o.s("Test").list(&[]).props(45, options);
            o.0.push(8);
            o
        }
    }

    #[test]
    fn reference_files_equal_their_inp_versions() {
        for (k, (net, text)) in NETS.iter().zip(INPS).enumerate() {
            assert!(is_net(net));
            let a = parse(net).unwrap();
            // Junction 177 of Net3 was never placed on the map of the original file.
            let issues: Vec<&str> = a.issues.iter().map(|i| i.message.as_str()).collect();
            let expected: &[&str] = if k == 2 { &["no map position in the file, placed at 0, 0: 177 (1 nodes)"] } else { &[] };
            assert_eq!(issues, expected);
            let (mut a, b) = (a.model, inp::parse(text).model);

            // The .inp samples round coordinates to two decimals and do not store these two.
            let near = |p: Point2, q: Point2| (p.x - q.x).abs() < 0.0051 && (p.y - q.y).abs() < 0.0051;
            for (p, q) in a.nodes().zip(b.nodes()) {
                assert!(p.id == q.id && (near(p.pos, q.pos) || k == 2 && p.id == "177"), "Net{}: {} {:?} {:?}", k + 1, p.id, p.pos, q.pos);
            }
            for (p, q) in a.links().zip(b.links()) {
                assert_eq!((p.id, p.vertices.len()), (q.id, q.vertices.len()));
                assert!(p.vertices.iter().zip(q.vertices).all(|(v, w)| near(*v, *w)), "{}", p.id);
            }
            for (p, q) in a.labels.iter().zip(&b.labels) {
                assert!(p.text == q.text && near(Point2::new(p.x, p.y), Point2::new(q.x, q.y)));
            }
            macro_rules! copy { ($list:ident: $($f:ident),+) => {
                assert_eq!(a.$list.len(), b.$list.len(), stringify!($list));
                for (p, q) in a.$list.iter_mut().zip(&b.$list) { $( p.$f = q.$f.clone(); )+ }
            } }
            copy!(junctions: x, y);
            copy!(reservoirs: x, y);
            copy!(tanks: x, y);
            copy!(pipes: vertices);
            copy!(pumps: vertices);
            copy!(valves: vertices);
            copy!(labels: x, y);

            assert_eq!(a.title, b.title);
            assert_eq!(a.junctions, b.junctions);
            assert_eq!(a.reservoirs, b.reservoirs);
            assert_eq!(a.tanks, b.tanks);
            assert_eq!(a.pipes, b.pipes);
            assert_eq!(a.pumps, b.pumps);
            assert_eq!(a.valves, b.valves);
            assert_eq!(a.labels, b.labels);
            assert_eq!(a.patterns, b.patterns);
            assert_eq!(a.curves, b.curves);
            assert_eq!(a.controls, b.controls);
            assert_eq!(a.rules, b.rules);
            assert_eq!(a.hydraulics, b.hydraulics);
            assert_eq!(a.quality, b.quality);
            assert_eq!(a.reactions, b.reactions);
            assert_eq!(a.times, b.times);
            assert_eq!(a.energy, b.energy);
            assert_eq!(a.report.status, b.report.status);
            assert_eq!(a.backdrop.units, b.backdrop.units);
        }
    }

    #[test]
    fn hydraulics_equal_the_inp_results() {
        for (k, (net, text)) in NETS.iter().zip(INPS).enumerate() {
            let a = EpanetEngine::run(&parse(net).unwrap().model).unwrap();
            let b = EpanetEngine::run(&inp::parse(text).model).unwrap();
            assert_eq!((&a.times, &a.node_ids, &a.link_ids), (&b.times, &b.node_ids, &b.link_ids));
            assert!(a.periods() > 20);
            for (x, y) in [(&a.head, &b.head), (&a.pressure, &b.pressure), (&a.flow, &b.flow), (&a.node_quality, &b.node_quality)] {
                for p in 0..a.periods() {
                    for (u, v) in x.row(p).iter().zip(y.row(p)) {
                        assert!((u - v).abs() <= 1e-6 * v.abs().max(1.0), "Net{} period {p}: {u} {v}", k + 1);
                    }
                }
            }
        }
    }

    #[test]
    fn version_2_2_file_with_wide_strings_and_pda() {
        let p = parse(NETS[3]).unwrap();
        assert!(p.issues.is_empty(), "{:?}", p.issues);
        let m = p.model;
        assert_eq!((m.junctions.len(), m.reservoirs.len(), m.pipes.len()), (9, 2, 14));
        assert_eq!((m.hydraulics.flow_units, m.hydraulics.demand_model), (FlowUnit::Lps, DemandModel::Pda));
        assert_eq!(m.junctions[0].elevation, 90.0);
        assert_eq!(m.junctions[0].base_demand(), 25.0);
        let r = EpanetEngine::run(&m).unwrap();
        // Every junction demands 25 or more L/s somewhere; supply equals consumption.
        let supplied: f64 = r.demand.row(0).iter().sum();
        assert!(r.periods() >= 1 && supplied.abs() < 1e-3 && r.demand.row(0).iter().any(|q| *q > 1.0), "{supplied}");
        // Survives a trip through the text format.
        let back = inp::parse(&inp::write(&m));
        assert_eq!((back.model.junctions, back.model.pipes), (m.junctions, m.pipes));
    }

    #[test]
    fn turkish_text_tank_options_and_doubtful_values() {
        let options = [
            (0, "CMH"), (1, "D-W"), (4, "80"), (6, "Stop"), (11, "Klor"), (17, "2"), (18, "Zero"),
            (23, "48"), (25, "5"), (30, "1:30 pm"), (41, "PDA"), (43, "15"),
        ];
        let mut o = Out::start([2, 0, 1, 1, 0, 2, 0, 1, 0, 0], &options);
        o.int(1).s("P1").s("").list(&["1", "x", "0.5"]); // pattern
        o.int(0); // curves
        o.int(2);
        o.raw(b"\xDEebeke").f(500_000.5).f(4_400_000.25);
        o.props(27, &[(2, "12.5"), (3, "9"), (8, "0"), (10, "MASS")]).list(&["7\rP1\rEv", "3\r \rSanayi"]);
        o.s("J2").f(NO_COORD[0]).f(NO_COORD[0]).props(27, &[(2, "")]).list(&["0\r \r "]);
        o.int(0); // reservoirs
        o.int(1).s("T1").f(1.0).f(2.0);
        o.props(27, &[(2, "50"), (3, "3"), (4, "1"), (5, "6"), (6, "10"), (9, "2Comp"), (10, "0.4"), (16, "Yes")]);
        o.int(1).s("B1").s("T1").raw(b"\xDEebeke").int(1).f(5.0).f(6.0).props(26, &[(2, "1,000"), (3, "200"), (4, "0.1"), (6, "CV")]);
        o.int(0); // pumps
        o.int(2).s("V1").s("T1").s("J2").int(0).props(26, &[(2, "100"), (3, "XYZ")]);
        o.s("V2").s("T1").s("J9").int(0).props(26, &[(2, "100"), (3, "GPV"), (4, "C1"), (6, "Open")]);
        o.list(&["LINK B1  CLOSED AT TIME 3 ; gece"]).list(&["RULE Gece", "IF TANK T1 LEVEL > 5", "", "THEN PIPE B1 STATUS IS CLOSED"]);

        let p = parse(&o.0).unwrap();
        let m = &p.model;
        assert_eq!(m.junctions[0].id, "Şebeke");
        assert_eq!((m.junctions[0].x, m.junctions[0].y), (500_000.5, 4_400_000.25));
        assert_eq!(m.junctions[0].demands[1], Demand { base: 3.0, pattern: String::new(), category: "Sanayi".into() });
        // The editor ignores sources without strength, and the property demand once there is a list.
        assert_eq!((m.junctions[0].source.is_none(), m.junctions[0].base_demand()), (true, 10.0));
        assert!(m.junctions[1].demands.is_empty());
        let t = &m.tanks[0];
        assert_eq!((t.can_overflow, t.mixing, t.mixing_fraction), (true, MixingModel::TwoCompartment, Some(0.4)));
        assert_eq!(m.reactions.wall_order, 0.0);
        assert_eq!((m.reactions.bulk_order, m.reactions.tank_order), (2.0, 2.0));
        assert_eq!((m.times.duration, m.times.quality_step, m.times.start_clock), (48 * 3600, Some(300), 13 * 3600 + 1800));
        assert_eq!((m.hydraulics.unbalanced, m.hydraulics.trials), (Unbalanced::Stop, 80));
        assert_eq!((m.quality.analysis, m.quality.chemical_name.as_str()), (QualityAnalysis::Chemical, "Klor"));
        assert_eq!(m.patterns[0].multipliers, [1.0, 1.0, 0.5]);
        assert_eq!((m.pipes[0].status, m.pipes[0].length), (PipeStatus::CheckValve, 0.0));
        assert_eq!((m.valves.len(), m.valves[0].curve.as_str(), m.valves[0].status), (1, "C1", ValveStatus::Open));
        assert_eq!(m.controls, ["LINK B1 CLOSED AT TIME 3 ; gece"]);
        assert_eq!((m.rules[0].name.as_str(), m.rules[0].lines.len()), ("Gece", 2));

        let all = p.issues.iter().map(|i| i.message.as_str()).collect::<Vec<_>>().join("\n");
        for expected in [
            "multiplier 2 (\"x\")", "junction \"J2\" has no usable elevation", "read as minutes", "(\"1,000\")", "unknown type \"XYZ\"",
            "announces 2 valves but 1", "\"J9\", which does not exist", "placed at 0, 0: J2", "map labels or backdrop",
        ] {
            assert!(all.contains(expected), "{expected} missing in:\n{all}");
        }
    }

    #[test]
    fn unusable_files_are_refused() {
        assert!(matches!(parse(b""), Err(NetError::NotNet)));
        assert!(matches!(parse(b"[TITLE]\n"), Err(NetError::NotNet)));
        let mut o = Out::default();
        o.s("<EPANET2>").int(10_000);
        assert!(matches!(parse(&o.0), Err(NetError::Version(10_000))));
        // An unknown unit would make every number ambiguous.
        assert!(matches!(parse(&Out::start([0; 10], &[(0, "XYZ"), (1, "H-W")]).0), Err(NetError::Unknown(..))));
        // Two thousand million junctions in a file of a few hundred bytes.
        let mut o = Out::start([0; 10], &[(0, "LPS"), (1, "H-W")]);
        o.int(0).int(0).int(i32::MAX);
        assert!(matches!(parse(&o.0), Err(NetError::Truncated("the junctions"))));
        let mut o = Out::start([0; 10], &[(0, "LPS"), (1, "H-W")]);
        o.int(0).int(0).int(-5);
        assert!(matches!(parse(&o.0), Err(NetError::Damaged { .. })));
        // A string that claims to be 4 GB long.
        let mut o = Out::start([0; 10], &[(0, "LPS"), (1, "H-W")]);
        o.0.extend([4, 1, 0, 0, 0, 12, 0xFF, 0xFF, 0xFF, 0xFF]);
        assert!(matches!(parse(&o.0), Err(NetError::Truncated("the time patterns"))));
    }

    #[test]
    fn damaged_files_never_panic() {
        // xorshift: reproducible without a dependency.
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed as usize
        };
        for net in NETS {
            let network_end = 1 + (0..net.len()).rev().find(|&n| matches!(parse(&net[..n]), Err(NetError::Truncated(_)))).unwrap();
            for n in (0..net.len()).step_by(7) {
                // A cut inside the network is an error, never a silently shortened model.
                assert_eq!(parse(&net[..n]).is_err(), n < network_end, "cut at {n} of {}", net.len());
            }
            let mut survived = 0;
            for _ in 0..1000 {
                let mut bad = net.to_vec();
                for _ in 0..1 + next() % 4 {
                    let at = next() % bad.len();
                    bad[at] = next() as u8;
                }
                survived += usize::from(parse(&bad).is_ok());
            }
            assert!(survived > 0 && survived < 1000, "{survived}");
        }
    }
}
