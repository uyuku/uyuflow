//! Mapping between model coordinates and the screen.

use egui::{Event, MouseWheelUnit, Pos2, Rect, Response, Ui, Vec2};
use uyuflow_core::geometry::{BBox, Point2};

#[derive(Debug, Clone, Copy)]
pub struct View {
    pub center: Point2,
    /// Screen points per model unit.
    pub scale: f64,
    pub rect: Rect,
}

impl Default for View {
    fn default() -> Self {
        Self { center: Point2::new(0.0, 0.0), scale: 1.0, rect: Rect::from_min_size(Pos2::ZERO, Vec2::splat(100.0)) }
    }
}

impl View {
    const MIN_SCALE: f64 = 1e-7;
    const MAX_SCALE: f64 = 1e9;
    /// Screen points around the map in which lines are still drawn. Wide, so that the cut does not shift dashes.
    const SURROUNDINGS: f64 = 4000.0;

    pub fn to_screen(&self, p: Point2) -> Pos2 {
        let c = self.rect.center();
        // The offset is computed in f64: projected coordinates have more digits than f32 holds.
        let (dx, dy) = ((p.x - self.center.x) * self.scale, (p.y - self.center.y) * self.scale);
        Pos2::new(c.x + dx.clamp(-1e6, 1e6) as f32, c.y - dy.clamp(-1e6, 1e6) as f32)
    }

    fn offset(&self, p: Point2) -> [f64; 2] {
        [(p.x - self.center.x) * self.scale, (self.center.y - p.y) * self.scale]
    }

    /// Half the size of the drawn surroundings of the map, from its centre.
    fn reach(&self) -> [f64; 2] {
        [self.rect.width(), self.rect.height()].map(|v| f64::from(v) / 2.0 + Self::SURROUNDINGS)
    }

    fn place(&self, [x, y]: [f64; 2]) -> Pos2 {
        self.rect.center() + Vec2::new(x as f32, y as f32)
    }

    /// Pieces of a line in the surroundings of the map. At extreme zoom the rest is millions of points long: too far
    /// for exact positions and endless to dash.
    pub fn line(&self, points: &[Point2]) -> Vec<Vec<Pos2>> {
        let reach = self.reach();
        let at: Vec<[f64; 2]> = points.iter().map(|p| self.offset(*p)).collect();
        let inside = |p: &[f64; 2]| p[0].abs() <= reach[0] && p[1].abs() <= reach[1];
        if at.iter().all(inside) {
            return vec![at.into_iter().map(|p| self.place(p)).collect()];
        }
        let mut pieces: Vec<Vec<Pos2>> = Vec::new();
        let mut joined = false;
        for s in at.windows(2) {
            let (a, d) = (s[0], [s[1][0] - s[0][0], s[1][1] - s[0][1]]);
            let (mut from, mut to) = (0.0f64, 1.0f64);
            for k in 0..2 {
                if d[k] == 0.0 {
                    if a[k].abs() > reach[k] {
                        to = -1.0;
                    }
                } else {
                    let (t, u) = ((-reach[k] - a[k]) / d[k], (reach[k] - a[k]) / d[k]);
                    from = from.max(t.min(u));
                    to = to.min(t.max(u));
                }
            }
            if from > to {
                joined = false;
                continue;
            }
            let point = |t: f64| self.place([a[0] + t * d[0], a[1] + t * d[1]]);
            match pieces.last_mut().filter(|_| joined && from == 0.0) {
                Some(piece) => piece.push(point(to)),
                None => pieces.push(vec![point(from), point(to)]),
            }
            joined = to == 1.0;
        }
        pieces
    }

    /// Part of an area in the surroundings of the map. Edges along the cut are out of sight.
    pub fn area(&self, polygon: &[Point2]) -> Vec<Pos2> {
        let reach = self.reach();
        let mut at: Vec<[f64; 2]> = polygon.iter().map(|p| self.offset(*p)).collect();
        for (k, sign) in [(0, 1.0), (0, -1.0), (1, 1.0), (1, -1.0)] {
            let room = |p: &[f64; 2]| reach[k] - sign * p[k];
            if at.iter().all(|p| room(p) >= 0.0) {
                continue;
            }
            let mut cut = Vec::with_capacity(at.len() + 4);
            for (i, b) in at.iter().enumerate() {
                let a = &at[(i + at.len() - 1) % at.len()];
                let (ra, rb) = (room(a), room(b));
                if (ra < 0.0) != (rb < 0.0) {
                    let t = ra / (ra - rb);
                    cut.push([a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])]);
                }
                if rb >= 0.0 {
                    cut.push(*b);
                }
            }
            at = cut;
        }
        at.into_iter().map(|p| self.place(p)).collect()
    }

    pub fn to_model(&self, p: Pos2) -> Point2 {
        let d = p - self.rect.center();
        Point2::new(self.center.x + f64::from(d.x) / self.scale, self.center.y - f64::from(d.y) / self.scale)
    }

    /// Model distance of a screen distance.
    pub fn distance(&self, points: f32) -> f64 {
        f64::from(points) / self.scale
    }

    pub fn bounds(&self) -> BBox {
        let (a, b) = (self.to_model(self.rect.left_bottom()), self.to_model(self.rect.right_top()));
        BBox::new(a.x, a.y, b.x, b.y)
    }

    pub fn pan(&mut self, by: Vec2) {
        self.center.x -= f64::from(by.x) / self.scale;
        self.center.y += f64::from(by.y) / self.scale;
    }

    /// Zooms so that the model point under `at` stays there.
    pub fn zoom(&mut self, factor: f64, at: Pos2) {
        let fixed = self.to_model(at);
        self.scale = (self.scale * factor).clamp(Self::MIN_SCALE, Self::MAX_SCALE);
        let moved = self.to_model(at);
        self.center.x += fixed.x - moved.x;
        self.center.y += fixed.y - moved.y;
    }

    /// Zooms with the wheel or two fingers and pans with a trackpad.
    pub fn navigate(&mut self, ui: &Ui, r: &Response) {
        let Some(at) = r.hover_pos().filter(|_| r.contains_pointer()) else { return };
        let (wheel, trackpad, pinch) = ui.input(|i| {
            let (mut wheel, mut pad) = (0.0, Vec2::ZERO);
            for e in &i.events {
                if let Event::MouseWheel { unit, delta, modifiers, .. } = e
                    && !modifiers.command
                {
                    match unit {
                        MouseWheelUnit::Point => pad += *delta,
                        MouseWheelUnit::Line => wheel += delta.y,
                        MouseWheelUnit::Page => wheel += delta.y * 3.0,
                    }
                }
            }
            (wheel, pad, i.zoom_delta())
        });
        if wheel != 0.0 {
            self.zoom(1.18f64.powf(f64::from(wheel).clamp(-8.0, 8.0)), at);
        }
        if trackpad != Vec2::ZERO {
            self.pan(trackpad);
        }
        if pinch != 1.0 {
            self.zoom(f64::from(pinch), at);
        }
    }

    pub fn fit(&mut self, b: BBox, margin: f32) {
        self.center = b.center();
        let margin = margin.min(0.15 * self.rect.size().min_elem());
        let size = (self.rect.size() - Vec2::splat(2.0 * margin)).max(Vec2::splat(20.0));
        let (w, h) = (b.width().abs(), b.height().abs());
        let fit = |screen: f32, model: f64| if model > 0.0 { f64::from(screen) / model } else { f64::INFINITY };
        let scale = fit(size.x, w).min(fit(size.y, h));
        // A single point has no size: keep the current zoom.
        if scale.is_finite() {
            self.scale = scale.clamp(Self::MIN_SCALE, Self::MAX_SCALE);
        }
    }

    /// Like [`Self::fit`], into a part of the map.
    pub fn fit_in(&mut self, part: Rect, b: BBox, margin: f32) {
        let all = std::mem::replace(&mut self.rect, part);
        self.fit(b, margin);
        self.rect = all;
        self.pan(part.center() - all.center());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_of_the_map_can_be_filled() {
        let mut v = View { rect: Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0)), ..Default::default() };
        let part = Rect::from_min_size(Pos2::ZERO, Vec2::new(300.0, 600.0));
        v.fit_in(part, BBox::new(0.0, 0.0, 100.0, 50.0), 20.0);
        assert!((v.to_screen(Point2::new(50.0, 25.0)) - part.center()).length() < 0.01);
        assert!((v.to_screen(Point2::new(0.0, 0.0)).x - 20.0).abs() < 0.01 && v.rect.width() == 800.0);
    }

    #[test]
    fn round_trips_at_projected_coordinates() {
        let mut v = View { rect: Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(800.0, 600.0)), ..Default::default() };
        v.fit(BBox::new(486_000.0, 4_428_000.0, 487_000.0, 4_428_400.0), 40.0);
        let p = Point2::new(486_123.456, 4_428_321.654);
        assert!(v.to_model(v.to_screen(p)).distance(p) < 0.01);
        let at = Pos2::new(200.0, 300.0);
        let before = v.to_model(at);
        for _ in 0..50 {
            v.zoom(1.3, at);
        }
        assert!(v.to_model(at).distance(before) < 1e-3);
    }

    #[test]
    fn long_lines_are_cut_but_not_bent() {
        let mut v = View { rect: Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0)), ..Default::default() };
        v.scale = 1e6;
        let middle = v.rect.center();
        // Passes through the centre of the map, with very different distances on both sides.
        let [piece] = &v.line(&[Point2::new(-300.0, -100.0), Point2::new(30_000.0, 10_000.0)])[..] else { panic!() };
        let [a, b] = piece[..] else { panic!() };
        let (d, e) = (b - a, middle - a);
        assert!((d.x * e.y - d.y * e.x).abs() / d.length() < 0.5, "{a} {b}");
        assert!(d.length() < 12_000.0);

        // Leaves and comes back: two pieces, and nothing where it is away.
        let far = [Point2::new(0.0, 0.0), Point2::new(1.0, 0.0), Point2::new(1.0, 1e-4), Point2::new(0.0, 1e-4)];
        assert_eq!(v.line(&far).len(), 2);
        assert!(v.line(&[Point2::new(1.0, -5.0), Point2::new(1.0, 5.0)]).is_empty());
        // Around a corner without touching the map.
        assert!(v.line(&[Point2::new(-9.0, 0.1), Point2::new(0.1, 9.0)]).is_empty());

        // An area around the whole map covers it; one beside it vanishes.
        let square = |x: f64| [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(a, b)| Point2::new(a + x, b));
        let r = Rect::from_points(&v.area(&square(0.0)));
        assert!(r.contains_rect(v.rect) && r.width() < 9000.0, "{r}");
        assert!(v.area(&square(5.0)).is_empty());

        // Untouched at ordinary zoom.
        v.scale = 1.0;
        let p = [Point2::new(-20.0, 5.0), Point2::new(3.0, 4.0), Point2::new(50.0, -9.0)];
        assert_eq!(v.line(&p), [p.map(|q| v.to_screen(q)).to_vec()]);
        assert_eq!(v.area(&p), p.map(|q| v.to_screen(q)));
    }

    #[test]
    fn extreme_zoom_stays_finite() {
        let mut v = View::default();
        for f in [1e-30, 1e60, 0.0] {
            v.zoom(f, Pos2::ZERO);
            assert!(v.scale > 0.0 && v.scale.is_finite());
            assert!(v.to_screen(Point2::new(1e12, -1e12)).is_finite());
        }
        v.fit(BBox::new(5.0, 5.0, 5.0, 5.0), 10.0);
        assert_eq!(v.center, Point2::new(5.0, 5.0));
        assert!(v.scale.is_finite());
    }
}
