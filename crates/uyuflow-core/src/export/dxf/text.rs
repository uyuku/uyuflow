//! Text widths and placement of labels without overlaps.

use std::collections::HashMap;

use crate::geometry::Point2;

/// Advance widths of Arial for `' '..='~'`, in 1/1000 em.
#[rustfmt::skip]
const ADVANCE: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278,
    556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556,
    1015, 667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722, 778,
    667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469, 556,
    333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556,
    556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584,
];
/// Height of capitals, which is what CAD calls the text height, in em.
const CAP_HEIGHT: f64 = 0.716;
/// Reserve for programs that substitute another font.
const RESERVE: f64 = 1.06;

/// Width of a text of height 1.
pub(super) fn width(text: &str) -> f64 {
    let em: u32 = text
        .chars()
        .map(|c| match c {
            ' '..='~' => u32::from(ADVANCE[c as usize - 32]),
            'ı' | 'İ' | 'ì' | 'í' | 'î' => 278,
            c if c.is_uppercase() => 722,
            _ => 580,
        })
        .sum();
    f64::from(em) / 1000.0 / CAP_HEIGHT * RESERVE
}

/// Breaks a text into lines no wider than `max` (in text heights). Longer words are cut.
pub(super) fn wrap(text: &str, max: f64) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() && width(&line) + width(" ") + width(word) > max {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        for c in word.chars() {
            if !line.is_empty() && width(&line) + width(c.encode_utf8(&mut [0; 4])) > max {
                lines.push(std::mem::take(&mut line));
            }
            line.push(c);
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// Rotated rectangle: centre, unit direction, half length along it and half height.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Slab {
    pub center: Point2,
    pub dir: (f64, f64),
    pub half: (f64, f64),
}

impl Slab {
    pub fn upright(center: Point2, half_width: f64, half_height: f64) -> Self {
        Self { center, dir: (1.0, 0.0), half: (half_width, half_height) }
    }

    /// Strip around a segment.
    pub fn along(a: Point2, b: Point2, half_height: f64) -> Self {
        let len = a.distance(b);
        let dir = if len > 0.0 { ((b.x - a.x) / len, (b.y - a.y) / len) } else { (1.0, 0.0) };
        Self { center: a.lerp(b, 0.5), dir, half: (len / 2.0, half_height) }
    }

    /// Half extents of the axis-parallel box around it.
    fn reach(&self) -> (f64, f64) {
        let (c, s) = (self.dir.0.abs(), self.dir.1.abs());
        (self.half.0 * c + self.half.1 * s, self.half.0 * s + self.half.1 * c)
    }

    /// Separating axis test.
    pub fn overlaps(&self, o: &Self) -> bool {
        let d = (o.center.x - self.center.x, o.center.y - self.center.y);
        let cross_free = |a: &Self, b: &Self| {
            let (c, s) = ((a.dir.0 * b.dir.0 + a.dir.1 * b.dir.1).abs(), (a.dir.0 * b.dir.1 - a.dir.1 * b.dir.0).abs());
            let along = (d.0 * a.dir.0 + d.1 * a.dir.1).abs();
            let across = (d.1 * a.dir.0 - d.0 * a.dir.1).abs();
            along >= a.half.0 + b.half.0 * c + b.half.1 * s || across >= a.half.1 + b.half.0 * s + b.half.1 * c
        };
        !cross_free(self, o) && !cross_free(o, self)
    }
}

/// Occupied places of the plan.
pub(super) struct Placer {
    cell: f64,
    cells: HashMap<(i64, i64), Vec<u32>>,
    slabs: Vec<Slab>,
}

impl Placer {
    pub fn new(cell: f64) -> Self {
        Self { cell, cells: HashMap::new(), slabs: Vec::new() }
    }

    fn cells_of(&self, s: &Slab) -> impl Iterator<Item = (i64, i64)> + use<> {
        let (rx, ry) = s.reach();
        let at = |v: f64| (v / self.cell).floor() as i64;
        let (x0, x1, y0, y1) = (at(s.center.x - rx), at(s.center.x + rx), at(s.center.y - ry), at(s.center.y + ry));
        (y0..=y1).flat_map(move |y| (x0..=x1).map(move |x| (x, y)))
    }

    pub fn add(&mut self, s: Slab) {
        let i = self.slabs.len() as u32;
        self.slabs.push(s);
        for c in self.cells_of(&s) {
            self.cells.entry(c).or_default().push(i);
        }
    }

    /// Adds a polyline in short pieces, so that a long diagonal does not fill the cells of its box.
    pub fn add_line(&mut self, points: &[Point2], half_height: f64) {
        for w in points.windows(2) {
            let n = (w[0].distance(w[1]) / self.cell).ceil().clamp(1.0, 10_000.0) as usize;
            for i in 0..n {
                let at = |i: usize| w[0].lerp(w[1], i as f64 / n as f64);
                self.add(Slab::along(at(i), at(i + 1), half_height));
            }
        }
    }

    pub fn is_free(&self, s: &Slab) -> bool {
        !self
            .cells_of(s)
            .any(|c| self.cells.get(&c).is_some_and(|ids| ids.iter().any(|i| self.slabs[*i as usize].overlaps(s))))
    }

    /// Number of pieces in the way, for weighing positions.
    pub fn conflicts(&self, s: &Slab) -> usize {
        let mut hits: Vec<u32> = self
            .cells_of(s)
            .filter_map(|c| self.cells.get(&c))
            .flatten()
            .copied()
            .filter(|i| self.slabs[*i as usize].overlaps(s))
            .collect();
        hits.sort_unstable();
        hits.dedup();
        hits.len()
    }
}
