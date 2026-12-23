//! Coordinate frame and the panel beside the plan: title block, legend, notes, quantities.

use super::plan::nice;
use super::symbols::{self as s, Block};
use super::text::{width, wrap};
use super::writer::{HAlign, Layer, Style, VAlign, Writer};
use super::*;

/// Width of a panel column and the gap between columns, mm.
const COLUMN: f64 = 190.0;
const GAP: f64 = 12.0;
/// Heights of body text, small captions and headings, mm.
const BODY: f64 = 2.0;
const SMALL: f64 = 1.6;
const HEAD: f64 = 3.0;
/// Distance between lines of body text.
const LINE: f64 = 3.6;

pub(super) struct Facts<'a> {
    pub notes: &'a [String],
    pub scale: f64,
    pub count: ProposalCount,
    pub arrows: bool,
}

/// Content in millimetres: x from the left edge of the column, y down from the top of the section.
enum Item {
    Text { x: f64, y: f64, height: f64, align: HAlign, text: String },
    Line((f64, f64), (f64, f64)),
    Sample { layer: Layer, y: f64, style: Style },
    Swatch { y: f64, color: i16 },
    Symbol { block: Block, layer: &'static Layer, x: f64, y: f64, angle: f64 },
}

struct Section {
    layer: &'static Layer,
    items: Vec<Item>,
    height: f64,
}

impl Section {
    fn new(layer: &'static Layer, heading: &str) -> Self {
        let mut s = Self { layer, items: Vec::new(), height: HEAD };
        s.put(0.0, HEAD, HAlign::Left, heading);
        s.height += 1.6;
        s.items.push(Item::Line((0.0, s.height), (COLUMN, s.height)));
        s.height += 1.4;
        s
    }

    /// Text on the current baseline.
    fn put(&mut self, x: f64, height: f64, align: HAlign, text: &str) {
        self.items.push(Item::Text { x, y: self.height, height, align, text: text.to_owned() });
    }

    /// Wrapped text from `x` to the right edge, starting on a new line.
    fn paragraph(&mut self, x: f64, text: &str) {
        for line in wrap(text, (COLUMN - x) / BODY) {
            self.height += LINE;
            self.put(x, BODY, HAlign::Left, &line);
        }
    }

    /// Caption on the left, wrapped value on the right.
    fn field(&mut self, caption: &str, value: &str) {
        let top = self.height + LINE;
        self.paragraph(36.0, value);
        self.items.push(Item::Text { x: 0.0, y: top, height: SMALL, align: HAlign::Left, text: caption.to_owned() });
        self.height += 0.8;
    }

    /// Legend row; the caller adds the sign at the returned height.
    fn row(&mut self, text: &str) -> f64 {
        self.height += 1.8;
        let top = self.height;
        self.paragraph(18.0, text);
        self.height += 0.6;
        top + LINE - BODY / 2.0
    }
}

fn title_block(scene: &Scene, frame: &Frame, o: &DxfOptions, scale: f64) -> Section {
    let t = &o.title;
    let stated = |v: &str| if v.trim().is_empty() { "not stated".to_owned() } else { v.trim().to_owned() };
    let mut b = Section::new(&s::TITLE, if t.drawing.trim().is_empty() { scene.subject } else { t.drawing.trim() });
    b.field("PROJECT", &stated(&t.project));
    b.field("DRAWING NO.", &stated(&t.number));
    b.field("PREPARED BY", &stated(&t.prepared_by));
    b.field("CHECKED BY", &stated(&t.checked_by));
    b.field("DATE", &stated(&t.date));
    let assumed = if frame.metres.is_none() { ", if one drawing unit is 1 m" } else { "" };
    b.field("SCALE", &format!("1:{}{assumed}", fmt_trim(scale, 2)));
    b.field("COORDINATES", frame.notes.join(" ").trim_start_matches("Coordinate system: "));
    b.field("MODEL", scene.engine);

    // Scale bar of four parts, in ground units.
    let ground = scale / 1000.0;
    let part = nice(12.0 * ground);
    let mm = part / ground;
    b.height += 7.0;
    let y = b.height;
    b.items.push(Item::Line((0.0, y), (4.0 * mm, y)));
    for i in 0..=4 {
        let x = f64::from(i) * mm;
        b.items.push(Item::Line((x, y), (x, y - 1.8)));
        let mut text = fmt_trim(part * f64::from(i), 6);
        if i == 4 {
            text += if frame.metres.is_none() { " drawing units" } else { " m" };
        }
        let align = if matches!(i, 0 | 4) { HAlign::Left } else { HAlign::Center };
        let x = if i == 4 { x - width(&fmt_trim(part * 4.0, 6)) * SMALL / 2.0 } else { x };
        b.items.push(Item::Text { x, y: y - 2.6, height: SMALL, align, text });
    }
    if let Some(angle) = frame.north {
        let x = COLUMN - 14.0;
        b.items.push(Item::Symbol { block: Block::North, layer: &s::TITLE, x, y: y - 6.0, angle });
        let (sin, cos) = angle.to_radians().sin_cos();
        let text = "N".to_owned();
        b.items.push(Item::Text {
            x: x - sin * 11.0,
            y: y - 6.0 - cos * 11.0 + 1.5,
            height: HEAD,
            align: HAlign::Center,
            text,
        });
        b.height += 5.0;
    }
    b.height += 1.0;
    b
}

fn legend(scene: &Scene, o: &DxfOptions, facts: &Facts) -> Section {
    let mut b = Section::new(&s::LEGEND, "Legend");
    let mut shown: Vec<&Layer> = Vec::new();
    for e in &scene.edges {
        if e.device.is_none() && !shown.iter().any(|l| l.name == e.layer.name) {
            shown.push(&e.layer);
        }
    }
    // Pipes first, and 90 mm before 110 mm.
    shown.sort_by_key(|l| (!l.title.starts_with("Pipe"), l.title.len(), l.title.clone()));
    for l in shown {
        let y = b.row(&l.title);
        // With result colours the layer's own colour does not appear in the plan.
        let color = scene.link_classes.as_ref().map(|_| 7);
        b.items.push(Item::Sample { layer: l.clone(), y, style: Style { color, dashed: false } });
    }
    if let Some(e) = scene.edges.iter().find(|e| e.dashed) {
        let y = b.row("Closed pipe");
        b.items.push(Item::Sample { layer: e.layer.clone(), y, style: Style { color: None, dashed: true } });
    }
    let mut blocks: Vec<(Block, &'static Layer)> = scene
        .symbols
        .iter()
        .map(|s| (s.block, s.layer))
        .chain(scene.edges.iter().filter_map(|e| e.device.as_ref().map(|d| (d.block, d.layer))))
        .collect();
    blocks.extend(facts.arrows.then_some((Block::Flow, &s::FLOW_ARROWS)));
    blocks.extend((facts.count.hydrants > 0).then_some((Block::Hydrant, &s::HYDRANTS)));
    blocks.extend((facts.count.isolation_valves > 0).then_some((Block::IsolationValve, &s::ISOLATION_VALVES)));
    blocks.sort_by_key(|b| b.0);
    blocks.dedup_by_key(|b| b.0);
    for (block, layer) in blocks {
        b.height += if block.radius() > 1.5 { 1.0 } else { 0.0 };
        let y = b.row(block.title());
        b.items.push(Item::Symbol { block, layer, x: 7.0, y, angle: 0.0 });
        b.height += if block.radius() > 1.5 { 0.8 } else { 0.0 };
    }
    if !scene.areas.is_empty() {
        for (layer, text) in [
            (&s::SUBCATCHMENTS, "Subcatchment boundary"),
            (&s::SUBCATCHMENT_OUTLETS, "Runoff of a subcatchment to its outlet"),
        ] {
            let y = b.row(text);
            b.items.push(Item::Sample { layer: layer.clone(), y, style: Style::default() });
        }
    }
    if facts.count.service_pipes > 0
        && let Some(rule) = o.proposals.services
    {
        let y = b.row(&format!("Service pipe, proposed, {} mm", fmt_trim(rule.diameter_mm, 1)));
        b.items.push(Item::Sample { layer: s::SERVICE_PIPES.clone(), y, style: Style::default() });
    }
    b.height += 2.0;
    for (sign, meaning) in &scene.keys {
        b.height += LINE;
        b.put(0.0, BODY, HAlign::Left, sign);
        b.height -= LINE;
        b.paragraph(18.0, meaning);
    }
    b
}

fn results(scene: &Scene) -> Option<Section> {
    let time = scene.result_time.as_ref()?;
    let mut b = Section::new(&s::LEGEND, "Simulation results");
    b.paragraph(0.0, &format!("{time}."));
    for c in [&scene.link_classes, &scene.node_classes].into_iter().flatten() {
        b.height += 1.6;
        b.paragraph(0.0, &c.title);
        for (color, text) in c.rows() {
            let y = b.row(&text);
            b.items.push(Item::Swatch { y, color });
        }
        let y = b.row("no result");
        b.items.push(Item::Swatch { y, color: Classes::NO_VALUE });
    }
    Some(b)
}

fn proposals(count: ProposalCount) -> Option<Section> {
    let rows = [
        (count.hydrants > 0, format!("Hydrants: {}", count.hydrants)),
        (count.isolation_valves > 0, format!("Isolation valves: {}", count.isolation_valves)),
        (
            count.service_pipes > 0,
            format!("Service pipes: {}, total length {:.1} m", count.service_pipes, count.service_length_m),
        ),
    ];
    let mut b = Section::new(&s::BOQ, "Proposed objects, not in the model");
    let empty = rows.iter().all(|r| !r.0);
    rows.iter().filter(|r| r.0).for_each(|r| b.paragraph(0.0, &r.1));
    (!empty).then_some(b)
}

/// Right edge for numbers, left edge for texts.
const COLUMNS: [(f64, HAlign, &str); 8] = [
    (6.0, HAlign::Right, "No"),
    (9.0, HAlign::Left, "Work item"),
    (53.0, HAlign::Left, "Type"),
    (82.0, HAlign::Left, "Size"),
    (124.0, HAlign::Right, "Quantity"),
    (126.0, HAlign::Left, "Unit"),
    (157.0, HAlign::Right, "Rate"),
    (190.0, HAlign::Right, "Amount"),
];
/// Width available to work item, type and size.
const WRAPPED: [f64; 3] = [43.0, 28.0, 26.0];

/// Bill of quantities, in parts no higher than `limit`.
fn quantities(q: &BillOfQuantities, limit: f64) -> Vec<Section> {
    let start = |heading: &str| {
        let mut b = Section::new(&s::BOQ, heading);
        b.height += LINE;
        for (x, align, name) in COLUMNS {
            let name =
                if matches!(name, "Rate" | "Amount") { format!("{name}, {}", q.currency) } else { name.to_owned() };
            b.put(x, SMALL, align, &name);
        }
        b.height += 1.2;
        b.items.push(Item::Line((0.0, b.height), (COLUMN, b.height)));
        b
    };
    let mut parts = Vec::new();
    let mut b = start("Bill of quantities");
    if q.lines.is_empty() {
        b.paragraph(0.0, "The model contains nothing to count.");
    }
    for (i, l) in q.lines.iter().enumerate() {
        let cells = [l.item.display_name(), &l.spec, &l.size];
        let wrapped: Vec<Vec<String>> = cells.iter().zip(WRAPPED).map(|(t, w)| wrap(t, w / BODY)).collect();
        let rows = wrapped.iter().map(Vec::len).max().unwrap_or(1).max(1);
        if b.height + rows as f64 * LINE > limit {
            parts.push(std::mem::replace(&mut b, start("Bill of quantities, continued")));
        }
        let top = b.height + LINE;
        for (k, lines) in wrapped.iter().enumerate() {
            for (j, text) in lines.iter().enumerate() {
                b.height = top + j as f64 * LINE;
                b.put(COLUMNS[k + 1].0, BODY, HAlign::Left, text);
            }
        }
        b.height = top;
        let money = |v: Option<f64>| v.map_or_else(|| "not priced".to_owned(), |v| format!("{v:.2}"));
        b.put(COLUMNS[0].0, BODY, HAlign::Right, &(i + 1).to_string());
        b.put(COLUMNS[4].0, BODY, HAlign::Right, &format!("{:.2}", l.quantity));
        b.put(COLUMNS[5].0, BODY, HAlign::Left, l.item.unit());
        b.put(COLUMNS[6].0, BODY, HAlign::Right, &money(l.rate));
        b.put(COLUMNS[7].0, BODY, HAlign::Right, &money(l.amount()));
        b.height = top + (rows - 1) as f64 * LINE + 0.6;
    }
    b.height += 1.0;
    b.items.push(Item::Line((0.0, b.height), (COLUMN, b.height)));
    if q.is_priced() {
        let priced = if q.unpriced() > 0 { " of the priced items" } else { "" };
        let mut sums = vec![(format!("Subtotal{priced}"), q.subtotal())];
        if q.contingency_pct != 0.0 {
            sums.push((format!("Contingency {} %", fmt_trim(q.contingency_pct, 2)), q.contingency()));
        }
        if q.vat_pct != 0.0 {
            sums.push((format!("VAT {} %", fmt_trim(q.vat_pct, 2)), q.vat()));
        }
        sums.push((format!("Total{priced}, {}", q.currency), q.total()));
        for (name, v) in sums {
            b.height += LINE;
            b.put(COLUMNS[6].0, BODY, HAlign::Right, &name);
            b.put(COLUMNS[7].0, BODY, HAlign::Right, &format!("{v:.2}"));
        }
    } else if !q.lines.is_empty() {
        b.paragraph(0.0, "No prices: the project has no unit rates for these items. Enter them to get costs.");
    }
    b.height += 1.0;
    for r in if q.is_priced() { q.remarks() } else { q.notes.clone() } {
        b.paragraph(0.0, &format!("{}.", r.trim_end_matches('.')));
    }
    parts.push(b);
    parts
}

/// Frame around the plan with coordinates every 80 mm or more.
fn grid(w: &mut Writer, u: f64, area: BBox, named: bool) {
    let (a, b) = (Point2::new(area.min_x, area.min_y), Point2::new(area.max_x, area.max_y));
    w.rect(&s::GRID, a, b);
    let step = nice((80.0 * u).max(area.width().max(area.height()) / 40.0));
    let decimals = (-step.log10().floor()).clamp(0.0, 8.0) as usize;
    let ticks = |lo: f64, hi: f64| {
        let first = (lo / step).ceil() as i64;
        (0..=42).map(move |i| (first + i) as f64 * step).take_while(move |v| *v <= hi).collect::<Vec<f64>>()
    };
    let (xs, ys) = (ticks(area.min_x, area.max_x), ticks(area.min_y, area.max_y));
    let (east, north) = if named { ("E", "N") } else { ("X", "Y") };
    let (tick, h) = (2.0 * u, 1.8 * u);
    for x in &xs {
        w.line(&s::GRID, Point2::new(*x, a.y), Point2::new(*x, a.y - tick));
        let at = Point2::new(*x, a.y - tick - 1.5 * u - h);
        w.text(&s::GRID, &format!("{east} {}", fmt_trim(*x, decimals)), at, h, 0.0, HAlign::Center, VAlign::Baseline);
    }
    for y in &ys {
        w.line(&s::GRID, Point2::new(a.x, *y), Point2::new(a.x - tick, *y));
        let at = Point2::new(a.x - tick - 1.5 * u, *y);
        w.text(&s::GRID, &format!("{north} {}", fmt_trim(*y, decimals)), at, h, 90.0, HAlign::Center, VAlign::Baseline);
    }
    let arm = 1.5 * u;
    for x in &xs {
        for y in &ys {
            w.line(&s::GRID, Point2::new(x - arm, *y), Point2::new(x + arm, *y));
            w.line(&s::GRID, Point2::new(*x, y - arm), Point2::new(*x, y + arm));
        }
    }
}

pub(super) fn finish(w: &mut Writer, u: f64, plan: BBox, scene: &Scene, frame: &Frame, o: &DxfOptions, facts: &Facts) {
    let area = plan.expanded(6.0 * u);
    if o.grid {
        grid(w, u, area, frame.target.is_some());
    }
    let limit = (area.height() / u).max(380.0);
    let mut sections = Vec::new();
    if o.sheet {
        sections.push(title_block(scene, frame, o, facts.scale));
        sections.push(legend(scene, o, facts));
        sections.extend(results(scene));
        if facts.notes.len() > frame.notes.len() {
            let mut b = Section::new(&s::NOTES, "Notes");
            for (i, n) in facts.notes[frame.notes.len()..].iter().enumerate() {
                b.height += LINE;
                b.put(0.0, BODY, HAlign::Left, &format!("{}.", i + 1));
                b.height -= LINE;
                b.paragraph(7.0, n);
                b.height += 0.8;
            }
            sections.push(b);
        }
    }
    if let Some(q) = &scene.boq {
        sections.extend(proposals(facts.count));
        sections.extend(quantities(q, limit));
    }
    let (mut column, mut top) = (0u32, 0.0);
    for section in sections {
        if top > 0.0 && top + section.height > limit {
            column += 1;
            top = 0.0;
        }
        let left = area.max_x + (GAP + f64::from(column) * (COLUMN + GAP)) * u;
        let at = |x: f64, y: f64| Point2::new(left + x * u, area.max_y - (top + y) * u);
        for item in &section.items {
            match item {
                Item::Text { x, y, height, align, text } => {
                    w.text(section.layer, text, at(*x, *y), height * u, 0.0, *align, VAlign::Baseline);
                }
                Item::Line(a, b) => w.line(section.layer, at(a.0, a.1), at(b.0, b.1)),
                Item::Sample { layer, y, style } => w.polyline(layer, &[at(1.0, *y), at(13.0, *y)], false, *style, &[]),
                Item::Swatch { y, color } => {
                    let style = Style { color: Some(*color), dashed: false };
                    for k in -4..=4 {
                        let y = y + f64::from(k) * 0.25;
                        w.polyline(section.layer, &[at(1.0, y), at(13.0, y)], false, style, &[]);
                    }
                }
                Item::Symbol { block, layer, x, y, angle } => {
                    w.insert(layer, *block, at(*x, *y), u, *angle, Style::default(), &[])
                }
            }
        }
        top += section.height + 7.0;
    }
}
