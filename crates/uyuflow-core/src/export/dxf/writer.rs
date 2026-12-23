//! ASCII DXF of AutoCAD 2000 (AC1015): the oldest version with handles, layouts and line weights,
//! read by every CAD and GIS program. Text is in the Turkish code page the header names; characters
//! outside it are written as `\U+XXXX`.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt::{Display, Write as _};

use super::symbols::{Block, Prim};
use crate::geometry::{BBox, Point2};

/// Layer with colour index and line weight (1/100 mm).
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Layer {
    pub name: Cow<'static, str>,
    pub color: i16,
    pub weight: i16,
    pub dashed: bool,
    /// Name in the legend, for lines that appear there.
    pub title: Cow<'static, str>,
}

impl Layer {
    pub const fn new(name: &'static str, color: i16, weight: i16) -> Self {
        Self::titled(name, color, weight, "")
    }

    pub const fn titled(name: &'static str, color: i16, weight: i16, title: &'static str) -> Self {
        Self { name: Cow::Borrowed(name), color, weight, dashed: false, title: Cow::Borrowed(title) }
    }

    pub const fn dashed(name: &'static str, color: i16, weight: i16) -> Self {
        Self { name: Cow::Borrowed(name), color, weight, dashed: true, title: Cow::Borrowed("") }
    }
}

/// Deviations of one entity from its layer.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Style {
    pub color: Option<i16>,
    pub dashed: bool,
}

/// Data field of a symbol: tag, prompt with unit, value.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Attr {
    pub tag: &'static str,
    pub prompt: String,
    pub value: String,
}

impl Attr {
    pub fn new(tag: &'static str, prompt: impl Into<String>, value: impl Into<String>) -> Self {
        Self { tag, prompt: prompt.into(), value: value.into() }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum HAlign {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum VAlign {
    Baseline,
    Middle,
}

pub(super) const APP: &str = "UYUFLOW";
const STYLE: &str = "UYU_TEXT";

// Handles of the fixed objects; everything else counts up from FIRST_FREE.
const LAYERS: u32 = 0x1;
const LTYPES: u32 = 0x2;
const APPIDS: u32 = 0x3;
const DIMSTYLES: u32 = 0x4;
const STYLES: u32 = 0x5;
const UCSS: u32 = 0x6;
const VIEWS: u32 = 0x7;
const VPORTS: u32 = 0x8;
const RECORDS: u32 = 0x9;
const ROOT: u32 = 0xA;
const GROUPS: u32 = 0xC;
const LAYOUTS: u32 = 0xD;
const MLINESTYLES: u32 = 0x10;
const PLOTSETTINGS: u32 = 0x11;
const PLOTSTYLES: u32 = 0x12;
const PLOTSTYLE: u32 = 0x13;
const MODEL: u32 = 0x17;
const MODEL_LAYOUT: u32 = 0x1A;
const PAPER: u32 = 0x1B;
const PAPER_LAYOUT: u32 = 0x1E;
const MLINESTYLE: u32 = 0x22;
const VPORT: u32 = 0x23;
const FIRST_FREE: u32 = 0x100;

/// Real number with full precision and always a decimal point, never an exponent.
fn real(v: f64) -> String {
    let s = format!("{}", if v.is_finite() && v != 0.0 { v } else { 0.0 });
    if s.contains('.') { s } else { s + ".0" }
}

/// Byte of a character in the code page ANSI_1254.
fn ansi_1254(c: char) -> Option<u8> {
    Some(match c {
        ' '..='~' | '\n' => c as u8,
        'Ğ' => 0xD0,
        'İ' => 0xDD,
        'Ş' => 0xDE,
        'ğ' => 0xF0,
        'ı' => 0xFD,
        'ş' => 0xFE,
        // Their places are taken by the letters above.
        'Ð' | 'Ý' | 'Þ' | 'ð' | 'ý' | 'þ' => return None,
        '\u{A0}'..='\u{FF}' => c as u8,
        '€' => 0x80,
        '…' => 0x85,
        '‘' => 0x91,
        '’' => 0x92,
        '“' => 0x93,
        '”' => 0x94,
        '–' => 0x96,
        '—' => 0x97,
        _ => return None,
    })
}

/// Prepares a string value: one line, only characters of the code page or escapes, caret and
/// percent codes neutralised.
pub(super) fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '^' => out.push_str("^ "),
            // Two percent signs would start a control code.
            '%' if out.ends_with('%') => out.push_str(" %"),
            c if c.is_control() => out.push(' '),
            c if ansi_1254(c).is_some() => out.push(c),
            c if u32::from(c) <= 0xFFFF => {
                let _ = write!(out, "\\U+{:04X}", u32::from(c));
            }
            _ => out.push('?'), // the escape has four digits
        }
    }
    out
}

/// Pairs of group code and value.
#[derive(Default)]
struct Pairs(String);

impl Pairs {
    fn put(&mut self, code: i32, value: impl Display) {
        let _ = writeln!(self.0, "{code:>3}\n{value}");
    }

    fn real(&mut self, code: i32, value: f64) {
        self.put(code, real(value));
    }

    fn point(&mut self, code: i32, p: Point2) {
        self.real(code, p.x);
        self.real(code + 10, p.y);
        self.real(code + 20, 0.0);
    }

    fn handle(&mut self, code: i32, h: u32) {
        self.put(code, format_args!("{h:X}"));
    }

    fn table(&mut self, name: &str, handle: u32, entries: usize) {
        self.put(0, "TABLE");
        self.put(2, name);
        self.handle(5, handle);
        self.handle(330, 0);
        self.put(100, "AcDbSymbolTable");
        self.put(70, entries);
    }

    fn record(&mut self, kind: &str, class: &str, handle: u32, owner: u32, name: &str) {
        self.put(0, kind);
        self.handle(if kind == "DIMSTYLE" { 105 } else { 5 }, handle);
        self.handle(330, owner);
        self.put(100, "AcDbSymbolTableRecord");
        self.put(100, class);
        self.put(2, name);
    }

    fn dictionary(&mut self, handle: u32, owner: u32, entries: &[(&str, u32)]) {
        self.put(0, "DICTIONARY");
        self.handle(5, handle);
        self.handle(330, owner);
        self.put(100, "AcDbDictionary");
        self.put(281, 1);
        for (name, h) in entries {
            self.put(3, name);
            self.handle(350, *h);
        }
    }

    /// Head of a graphic entity up to its own subclass.
    fn entity(&mut self, kind: &str, handle: u32, owner: u32, layer: &str, style: Style) {
        self.put(0, kind);
        self.handle(5, handle);
        self.handle(330, owner);
        self.put(100, "AcDbEntity");
        self.put(8, layer);
        if style.dashed {
            self.put(6, "DASHED");
        }
        if let Some(c) = style.color {
            self.put(62, c);
        }
    }

    #[expect(clippy::too_many_arguments)]
    fn text_body(&mut self, text: &str, at: Point2, height: f64, angle: f64, h: HAlign, v: VAlign, class: &str) {
        self.put(100, "AcDbText");
        self.point(10, at);
        self.real(40, height);
        self.put(1, encode(text));
        if angle != 0.0 {
            self.real(50, angle);
        }
        self.put(7, STYLE);
        let aligned = h != HAlign::Left || v != VAlign::Baseline;
        if aligned {
            self.put(72, h as i32);
            self.point(11, at);
        }
        self.put(100, class);
        // Attributes keep the vertical alignment under another code, after their tag.
        if aligned && class == "AcDbText" {
            self.put(73, if v == VAlign::Middle { 2 } else { 0 });
        }
    }
}

/// Values of the file header.
pub(super) struct Header {
    /// Drawing units per millimetre of paper; scales line patterns.
    pub unit: f64,
    /// `$INSUNITS`: 0 none, 2 feet, 6 metres.
    pub insunits: i32,
}

pub(super) struct Writer {
    entities: Pairs,
    next: u32,
    layers: BTreeMap<String, Layer>,
    /// Attribute definitions of every block in use, taken from its first insertion.
    blocks: BTreeMap<Block, Vec<Attr>>,
    bounds: Option<BBox>,
}

impl Writer {
    pub fn new() -> Self {
        Self {
            entities: Pairs::default(),
            next: FIRST_FREE,
            layers: BTreeMap::new(),
            blocks: BTreeMap::new(),
            bounds: None,
        }
    }

    fn handle(&mut self) -> u32 {
        self.next += 1;
        self.next - 1
    }

    fn begin(&mut self, kind: &str, layer: &Layer, style: Style, extent: impl IntoIterator<Item = Point2>) {
        if !self.layers.contains_key(layer.name.as_ref()) {
            self.layers.insert(layer.name.clone().into_owned(), layer.clone());
        }
        self.bounds =
            BBox::from_points(extent.into_iter().chain(
                self.bounds.iter().flat_map(|b| [Point2::new(b.min_x, b.min_y), Point2::new(b.max_x, b.max_y)]),
            ));
        let h = self.handle();
        self.entities.entity(kind, h, MODEL, &layer.name, style);
    }

    pub fn line(&mut self, layer: &Layer, a: Point2, b: Point2) {
        self.begin("LINE", layer, Style::default(), [a, b]);
        self.entities.put(100, "AcDbLine");
        self.entities.point(10, a);
        self.entities.point(11, b);
    }

    /// `data` becomes extended data of the entity, readable in CAD and GIS.
    pub fn polyline(&mut self, layer: &Layer, points: &[Point2], closed: bool, style: Style, data: &[String]) {
        self.begin("LWPOLYLINE", layer, style, points.iter().copied());
        let e = &mut self.entities;
        e.put(100, "AcDbPolyline");
        e.put(90, points.len());
        e.put(70, i32::from(closed));
        for p in points {
            e.real(10, p.x);
            e.real(20, p.y);
        }
        if !data.is_empty() {
            e.put(1001, APP);
            for d in data {
                let mut text = encode(d);
                // Limit of the format; an escape must not be cut in two.
                if text.chars().count() > 255 {
                    text = encode(&d.chars().take(36).collect::<String>());
                }
                e.put(1000, text);
            }
        }
    }

    pub fn rect(&mut self, layer: &Layer, a: Point2, b: Point2) {
        self.polyline(layer, &[a, Point2::new(b.x, a.y), b, Point2::new(a.x, b.y)], true, Style::default(), &[]);
    }

    /// `angle` in degrees, counter-clockwise.
    #[expect(clippy::too_many_arguments)]
    pub fn text(&mut self, layer: &Layer, text: &str, at: Point2, height: f64, angle: f64, h: HAlign, v: VAlign) {
        if !text.trim().is_empty() {
            self.begin("TEXT", layer, Style::default(), [at]);
            self.entities.text_body(text, at, height, angle, h, v, "AcDbText");
        }
    }

    /// Places a symbol drawn in millimetres of paper; `unit` scales it. Its attributes are invisible.
    #[expect(clippy::too_many_arguments)]
    pub fn insert(
        &mut self,
        layer: &Layer,
        block: Block,
        at: Point2,
        unit: f64,
        angle: f64,
        style: Style,
        attrs: &[Attr],
    ) {
        self.blocks.entry(block).or_insert_with(|| attrs.to_vec());
        self.begin("INSERT", layer, style, [at]);
        let insert = self.next - 1;
        let e = &mut self.entities;
        e.put(100, "AcDbBlockReference");
        if !attrs.is_empty() {
            e.put(66, 1);
        }
        e.put(2, block.name());
        e.point(10, at);
        for code in 41..=43 {
            e.real(code, unit);
        }
        if angle != 0.0 {
            e.real(50, angle);
        }
        if attrs.is_empty() {
            return;
        }
        for a in attrs {
            let h = self.handle();
            let e = &mut self.entities;
            e.entity("ATTRIB", h, MODEL, &layer.name, Style::default());
            e.text_body(&a.value, at, unit, 0.0, HAlign::Left, VAlign::Baseline, "AcDbAttribute");
            e.put(2, a.tag);
            e.put(70, 1);
        }
        let h = self.handle();
        self.entities.entity("SEQEND", h, insert, &layer.name, Style::default());
    }

    pub fn finish(mut self, head: &Header) -> Vec<u8> {
        let mut f = Pairs::default();
        let b = self.bounds.unwrap_or(BBox::new(0.0, 0.0, 1.0, 1.0)).non_degenerate();
        let layers: Vec<Layer> =
            std::iter::once(Layer::new("0", 7, -3)).chain(std::mem::take(&mut self.layers).into_values()).collect();
        let blocks: Vec<(Block, Vec<Attr>, u32)> =
            std::mem::take(&mut self.blocks).into_iter().map(|(b, a)| (b, a, self.handle())).collect();

        // The block section and tables use handles, so the header with the next free one comes last.
        let mut body = Pairs::default();
        self.tables(&mut body, &layers, &blocks, b);
        self.block_section(&mut body, &blocks);
        body.put(0, "SECTION");
        body.put(2, "ENTITIES");
        body.0.push_str(&std::mem::take(&mut self.entities.0));
        body.put(0, "ENDSEC");
        objects(&mut body, b);

        f.put(0, "SECTION");
        f.put(2, "HEADER");
        let var = |f: &mut Pairs, name: &str, code: i32, value: &dyn Display| {
            f.put(9, name);
            f.put(code, value);
        };
        var(&mut f, "$ACADVER", 1, &"AC1015");
        var(&mut f, "$DWGCODEPAGE", 3, &"ANSI_1254");
        for (name, x, y) in [("$EXTMIN", b.min_x, b.min_y), ("$EXTMAX", b.max_x, b.max_y)] {
            f.put(9, name);
            f.point(10, Point2::new(x, y));
        }
        for (name, x, y) in [("$LIMMIN", b.min_x, b.min_y), ("$LIMMAX", b.max_x, b.max_y)] {
            f.put(9, name);
            f.real(10, x);
            f.real(20, y);
        }
        var(&mut f, "$LTSCALE", 40, &real(head.unit));
        var(&mut f, "$TEXTSIZE", 40, &real(1.8 * head.unit));
        var(&mut f, "$TEXTSTYLE", 7, &STYLE);
        var(&mut f, "$CLAYER", 8, &"0");
        var(&mut f, "$LUNITS", 70, &2);
        var(&mut f, "$LUPREC", 70, &3);
        var(&mut f, "$AUNITS", 70, &0);
        var(&mut f, "$MEASUREMENT", 70, &i32::from(head.insunits != 2));
        var(&mut f, "$INSUNITS", 70, &head.insunits);
        var(&mut f, "$LWDISPLAY", 290, &1);
        f.put(9, "$HANDSEED");
        f.handle(5, self.next);
        f.put(0, "ENDSEC");

        f.put(0, "SECTION");
        f.put(2, "CLASSES");
        for (dxf, cpp) in [
            ("ACDBDICTIONARYWDFLT", "AcDbDictionaryWithDefault"),
            ("ACDBPLACEHOLDER", "AcDbPlaceHolder"),
            ("LAYOUT", "AcDbLayout"),
        ] {
            f.put(0, "CLASS");
            f.put(1, dxf);
            f.put(2, cpp);
            f.put(3, "ObjectDBX Classes");
            f.put(90, 0);
            f.put(280, 0);
            f.put(281, 0);
        }
        f.put(0, "ENDSEC");
        f.0.push_str(&body.0);
        f.put(0, "EOF");
        f.0.chars().map(|c| ansi_1254(c).unwrap_or(b'?')).collect()
    }

    fn tables(&mut self, f: &mut Pairs, layers: &[Layer], blocks: &[(Block, Vec<Attr>, u32)], b: BBox) {
        f.put(0, "SECTION");
        f.put(2, "TABLES");

        f.table("VPORT", VPORTS, 1);
        f.record("VPORT", "AcDbViewportTableRecord", VPORT, VPORTS, "*Active");
        f.put(70, 0);
        for (code, x, y) in [
            (10, 0.0, 0.0),
            (11, 1.0, 1.0),
            (12, b.center().x, b.center().y),
            (13, 0.0, 0.0),
            (14, 10.0, 10.0),
            (15, 10.0, 10.0),
        ] {
            f.real(code, x);
            f.real(code + 10, y);
        }
        f.real(16, 0.0);
        f.real(26, 0.0);
        f.real(36, 1.0);
        f.point(17, Point2::default());
        const ASPECT: f64 = 1.6;
        f.real(40, 1.05 * b.height().max(b.width() / ASPECT));
        f.real(41, ASPECT);
        f.real(42, 50.0);
        for code in [43, 44, 50, 51] {
            f.real(code, 0.0);
        }
        for (code, v) in [(71, 0), (72, 1000), (73, 1), (74, 3), (75, 0), (76, 0), (77, 0), (78, 0)] {
            f.put(code, v);
        }
        f.put(0, "ENDTAB");

        let types: [(&str, &str, &[f64]); 4] = [
            ("ByBlock", "", &[]),
            ("ByLayer", "", &[]),
            ("Continuous", "Solid line", &[]),
            ("DASHED", "__ __ __ __", &[3.0, -1.5]),
        ];
        f.table("LTYPE", LTYPES, types.len());
        for (name, description, pattern) in types {
            let h = self.handle();
            f.record("LTYPE", "AcDbLinetypeTableRecord", h, LTYPES, name);
            f.put(70, 0);
            f.put(3, description);
            f.put(72, 65);
            f.put(73, pattern.len());
            f.real(40, pattern.iter().map(|v| v.abs()).sum());
            for v in pattern {
                f.real(49, *v);
                f.put(74, 0);
            }
        }
        f.put(0, "ENDTAB");

        f.table("LAYER", LAYERS, layers.len());
        for l in layers {
            let h = self.handle();
            f.record("LAYER", "AcDbLayerTableRecord", h, LAYERS, &l.name);
            f.put(70, 0);
            f.put(62, l.color);
            f.put(6, if l.dashed { "DASHED" } else { "Continuous" });
            f.put(370, l.weight);
            f.handle(390, PLOTSTYLE);
        }
        f.put(0, "ENDTAB");

        f.table("STYLE", STYLES, 2);
        for (name, font) in [("Standard", "txt"), (STYLE, "arial.ttf")] {
            let h = self.handle();
            f.record("STYLE", "AcDbTextStyleTableRecord", h, STYLES, name);
            f.put(70, 0);
            f.real(40, 0.0);
            f.real(41, 1.0);
            f.real(50, 0.0);
            f.put(71, 0);
            f.real(42, 2.5);
            f.put(3, font);
            f.put(4, "");
        }
        f.put(0, "ENDTAB");
        f.table("VIEW", VIEWS, 0);
        f.put(0, "ENDTAB");
        f.table("UCS", UCSS, 0);
        f.put(0, "ENDTAB");

        f.table("APPID", APPIDS, 2);
        for name in ["ACAD", APP] {
            let h = self.handle();
            f.record("APPID", "AcDbRegAppTableRecord", h, APPIDS, name);
            f.put(70, 0);
        }
        f.put(0, "ENDTAB");

        f.table("DIMSTYLE", DIMSTYLES, 1);
        f.put(100, "AcDbDimStyleTable");
        let h = self.handle();
        f.record("DIMSTYLE", "AcDbDimStyleTableRecord", h, DIMSTYLES, "Standard");
        f.put(70, 0);
        f.put(0, "ENDTAB");

        f.table("BLOCK_RECORD", RECORDS, blocks.len() + 2);
        let fixed = [("*Model_Space", MODEL, MODEL_LAYOUT), ("*Paper_Space", PAPER, PAPER_LAYOUT)];
        for (name, h, layout) in fixed.into_iter().chain(blocks.iter().map(|(b, _, h)| (b.name(), *h, 0))) {
            f.record("BLOCK_RECORD", "AcDbBlockTableRecord", h, RECORDS, name);
            f.handle(340, layout);
        }
        f.put(0, "ENDTAB");
        f.put(0, "ENDSEC");
    }

    fn block_section(&mut self, f: &mut Pairs, blocks: &[(Block, Vec<Attr>, u32)]) {
        f.put(0, "SECTION");
        f.put(2, "BLOCKS");
        let spaces = [("*Model_Space", None, MODEL), ("*Paper_Space", None, PAPER)];
        for (name, content, record) in
            spaces.into_iter().chain(blocks.iter().map(|(b, attrs, h)| (b.name(), Some((b, attrs)), *h)))
        {
            let h = self.handle();
            f.entity("BLOCK", h, record, "0", Style::default());
            f.put(100, "AcDbBlockBegin");
            f.put(2, name);
            f.put(70, if content.is_some_and(|c| !c.1.is_empty()) { 2 } else { 0 });
            f.point(10, Point2::default());
            f.put(3, name);
            f.put(1, "");
            // Colour 0 takes the colour of the insertion.
            let by_block = Style { color: Some(0), dashed: false };
            for prim in content.map_or(&[][..], |c| c.0.shape()) {
                let h = self.handle();
                match prim {
                    Prim::Circle(x, y, r) => {
                        f.entity("CIRCLE", h, record, "0", by_block);
                        f.put(100, "AcDbCircle");
                        f.point(10, Point2::new(*x, *y));
                        f.real(40, *r);
                    }
                    Prim::Line(points, closed) => {
                        f.entity("LWPOLYLINE", h, record, "0", by_block);
                        f.put(100, "AcDbPolyline");
                        f.put(90, points.len());
                        f.put(70, i32::from(*closed));
                        for (x, y) in *points {
                            f.real(10, *x);
                            f.real(20, *y);
                        }
                    }
                    Prim::Fill([a, b, c]) => {
                        f.entity("SOLID", h, record, "0", by_block);
                        f.put(100, "AcDbTrace");
                        for (code, p) in [(10, a), (11, b), (12, c), (13, c)] {
                            f.point(code, Point2::new(p.0, p.1));
                        }
                    }
                }
            }
            for a in content.map_or(&[][..], |c| c.1) {
                let h = self.handle();
                f.entity("ATTDEF", h, record, "0", Style::default());
                f.text_body("", Point2::default(), 1.0, 0.0, HAlign::Left, VAlign::Baseline, "AcDbAttributeDefinition");
                f.put(3, encode(&a.prompt));
                f.put(2, a.tag);
                f.put(70, 1);
            }
            let h = self.handle();
            f.entity("ENDBLK", h, record, "0", Style::default());
            f.put(100, "AcDbBlockEnd");
        }
        f.put(0, "ENDSEC");
    }
}

fn objects(f: &mut Pairs, b: BBox) {
    f.put(0, "SECTION");
    f.put(2, "OBJECTS");
    f.dictionary(
        ROOT,
        0,
        &[
            ("ACAD_GROUP", GROUPS), ("ACAD_LAYOUT", LAYOUTS), ("ACAD_MLINESTYLE", MLINESTYLES),
            ("ACAD_PLOTSETTINGS", PLOTSETTINGS), ("ACAD_PLOTSTYLENAME", PLOTSTYLES),
        ],
    );
    f.dictionary(GROUPS, ROOT, &[]);
    f.dictionary(LAYOUTS, ROOT, &[("Model", MODEL_LAYOUT), ("Layout1", PAPER_LAYOUT)]);
    f.dictionary(MLINESTYLES, ROOT, &[("Standard", MLINESTYLE)]);
    f.dictionary(PLOTSETTINGS, ROOT, &[]);
    f.put(0, "ACDBDICTIONARYWDFLT");
    f.handle(5, PLOTSTYLES);
    f.handle(330, ROOT);
    f.put(100, "AcDbDictionary");
    f.put(281, 1);
    f.put(3, "Normal");
    f.handle(350, PLOTSTYLE);
    f.put(100, "AcDbDictionaryWithDefault");
    f.handle(340, PLOTSTYLE);
    f.put(0, "ACDBPLACEHOLDER");
    f.handle(5, PLOTSTYLE);
    f.handle(330, PLOTSTYLES);

    for (name, handle, record, tab, flags) in
        [("Model", MODEL_LAYOUT, MODEL, 0, 1024), ("Layout1", PAPER_LAYOUT, PAPER, 1, 0)]
    {
        f.put(0, "LAYOUT");
        f.handle(5, handle);
        f.handle(330, LAYOUTS);
        f.put(100, "AcDbPlotSettings");
        f.put(1, "");
        f.put(2, "none_device");
        f.put(4, "");
        f.put(6, "");
        // A1 landscape with 10 mm margins, plotted to fit.
        for (code, v) in [
            (40, 10.0), (41, 10.0), (42, 10.0), (43, 10.0), (44, 841.0), (45, 594.0), (46, 0.0), (47, 0.0), (48, 0.0),
            (49, 0.0), (140, 0.0), (141, 0.0), (142, 1.0), (143, 1.0),
        ] {
            f.real(code, v);
        }
        for (code, v) in [(70, flags), (72, 1), (73, 0), (74, 5)] {
            f.put(code, v);
        }
        f.put(7, "");
        f.put(75, 16);
        f.real(147, 1.0);
        f.real(148, 0.0);
        f.real(149, 0.0);
        f.put(100, "AcDbLayout");
        f.put(1, name);
        f.put(70, 1);
        f.put(71, tab);
        let (lo, hi) = if tab == 0 { ((b.min_x, b.min_y), (b.max_x, b.max_y)) } else { ((0.0, 0.0), (841.0, 594.0)) };
        for (code, (x, y)) in [(10, lo), (11, hi)] {
            f.real(code, x);
            f.real(code + 10, y);
        }
        for (code, x, y) in [(12, 0.0, 0.0), (14, lo.0, lo.1), (15, hi.0, hi.1)] {
            f.point(code, Point2::new(x, y));
        }
        f.real(146, 0.0);
        for (code, x, y) in [(13, 0.0, 0.0), (16, 1.0, 0.0), (17, 0.0, 1.0)] {
            f.point(code, Point2::new(x, y));
        }
        f.put(76, 0);
        f.handle(330, record);
    }

    f.put(0, "MLINESTYLE");
    f.handle(5, MLINESTYLE);
    f.handle(330, MLINESTYLES);
    f.put(100, "AcDbMlineStyle");
    f.put(2, "Standard");
    f.put(70, 0);
    f.put(3, "");
    f.put(62, 256);
    f.real(51, 90.0);
    f.real(52, 90.0);
    f.put(71, 2);
    for offset in [0.5, -0.5] {
        f.real(49, offset);
        f.put(62, 256);
        f.put(6, "BYLAYER");
    }
    f.put(0, "ENDSEC");
}
