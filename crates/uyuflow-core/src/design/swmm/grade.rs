//! Levels and diameters in one pass from the heads of the sewers to their outlets.

use super::Cleansing;
use super::limits::{Limits, Size};
use super::manning::{capacity, fall, slope_for_velocity};
use super::net::{NONE, Net};
use super::route::Layout;
use crate::swmm::model::slope_of;

/// What the simulations have taught about each pipe so far.
#[derive(Debug, Clone)]
pub(super) struct Demand {
    /// Design flow in m³/s.
    pub q: Vec<f64>,
    /// Least diameter.
    pub least: Vec<f64>,
    /// Greatest slope, below the limit of the diameter where the simulated velocity asks for it.
    pub steepest: Vec<f64>,
    /// How often `least` was raised to lower a water level.
    pub steps: Vec<u8>,
}

impl Demand {
    pub fn new(q: Vec<f64>) -> Self {
        let n = q.len();
        Self { q, least: vec![0.0; n], steepest: vec![f64::INFINITY; n], steps: vec![0; n] }
    }

    /// Repeats the values of each pipe for all its parts after manholes were inserted.
    pub fn spread(&mut self, parts: &[usize]) {
        fn repeat<T: Copy>(v: &mut Vec<T>, parts: &[usize]) {
            *v = v.iter().zip(parts).flat_map(|(x, n)| std::iter::repeat_n(*x, *n)).collect();
        }
        repeat(&mut self.q, parts);
        repeat(&mut self.least, parts);
        repeat(&mut self.steepest, parts);
        repeat(&mut self.steps, parts);
    }
}

/// How a sewer that is not the main outlet of its manhole starts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Start {
    Main,
    /// At least cover, above the main outlet.
    Head,
    /// This far above the main outlet, as drawn, but not above least cover.
    Above(f64),
}

/// Why a pipe has its diameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Why {
    #[default]
    Least,
    Upstream,
    Flow,
    WaterLevel,
}

#[derive(Debug, Clone)]
pub(super) struct Graded {
    pub why: Vec<Why>,
    /// Pipe upstream that fixes the start level of each pipe; [`NONE`] where the ground does.
    pub feeder: Vec<usize>,
    /// Pipes that need this many parts to follow steep ground.
    pub steep: Vec<(usize, usize)>,
    /// Pipes too small for their flow although the diameter list is exhausted.
    pub small: Vec<usize>,
}

/// Position of one pipe for a given size.
#[derive(Debug, Clone, Copy)]
struct Fit {
    start: f64,
    end: f64,
    /// The level at the lower end follows from the ground there, not from upstream.
    at_ground: bool,
    parts: usize,
}

impl Net {
    fn slopes(&self, i: usize, s: &Size, lim: &Limits, need: &Demand) -> (f64, f64) {
        let q = need.q[i] / self.pipes[i].barrels;
        // Five digits: more would let the noise of a simulation move the levels.
        let most = slope_for_velocity(q, s.d, s.n, lim.fastest, s.flattest, s.steepest).min(need.steepest[i]);
        let most = ((most * 1e5).floor() / 1e5).max(s.flattest);
        let least = match lim.cleansing {
            Cleansing::FullFlow => s.flattest,
            Cleansing::PeakFlow if q <= 0.0 => s.flattest,
            Cleansing::PeakFlow => {
                let v = slope_for_velocity(q, s.d, s.n, lim.slowest, s.flattest, most);
                ((v * 1e5).ceil() / 1e5).min(most)
            }
        };
        (least, most)
    }

    /// Shallowest position of a pipe that starts at or below `top`.
    fn fit(&self, i: usize, s: &Size, top: f64, lim: &Limits, need: &Demand) -> Fit {
        let p = &self.pipes[i];
        let (here, next) = (&self.nodes[p.from], &self.nodes[p.to]);
        let (least, most) = self.slopes(i, s, lim, need);
        let mut goal = lim.highest(next.ground, s.d);
        if next.anchor {
            goal = goal.max(next.floor);
        }
        let by_slope = top - fall(least, p.length);
        let end = self.round_down(goal.min(by_slope));
        let steep = end + fall(most, p.length);
        let mut start = top;
        let mut parts = 1;
        if steep < top - 1e-9 {
            start = self.round_down(steep);
            if here.anchor {
                start = start.max(here.floor.min(top));
            }
            if here.ground - start > p.limit {
                // Each part starts with a drop. A centimetre is kept for rounding.
                let room = p.limit - (here.ground - lim.highest(here.ground, s.d)) - 0.01;
                let excess = lim.highest(here.ground, s.d) - end - fall(most, p.length);
                parts = if room > 0.0 { (excess / room - 1e-6).ceil().max(1.0) as usize } else { 1 };
            }
        }
        Fit { start, end, at_ground: goal < by_slope, parts }
    }

    fn carries(&self, i: usize, s: &Size, f: &Fit, lim: &Limits, need: &Demand) -> bool {
        let p = &self.pipes[i];
        let slope = slope_of(f.start - f.end, p.length).unwrap_or(0.0);
        need.q[i] / p.barrels <= capacity(s.d, slope, s.n, lim.fill) * (1.0 + 1e-9)
    }

    /// Chooses the smallest diameter from `widest_above` on that carries the flow and puts the pipe
    /// in place. `top` gives the highest start level for a diameter.
    fn place(
        &mut self, i: usize, widest_above: f64, top: impl Fn(&Size) -> f64, lim: &Limits, need: &Demand, done: &mut Graded,
    ) -> Fit {
        let least = widest_above.max(need.least[i]);
        let mut chosen = None;
        for (at, s) in lim.sizes.iter().enumerate().filter(|(_, s)| s.d >= least - 5e-4) {
            let f = self.fit(i, s, self.round_down(top(s)), lim, need);
            let enough = self.carries(i, s, &f, lim, need);
            chosen = Some((at, f, enough));
            if enough {
                break;
            }
        }
        // Upstream pipes that are kept can be wider than the list.
        let last = lim.sizes.len() - 1;
        let (at, f, enough) =
            chosen.unwrap_or_else(|| (last, self.fit(i, &lim.sizes[last], self.round_down(top(&lim.sizes[last])), lim, need), true));
        let s = &lim.sizes[at];
        let starts_at = |d: f64| lim.sizes.iter().position(|s| s.d >= d - 5e-4).unwrap_or(last);
        done.why[i] = if at > starts_at(least) {
            Why::Flow
        } else if at == 0 {
            Why::Least
        } else if need.least[i] > widest_above {
            Why::WaterLevel
        } else {
            Why::Upstream
        };
        if !enough {
            done.small.push(i);
        }
        if f.parts > 1 {
            done.steep.push((i, f.parts));
        }
        let p = &mut self.pipes[i];
        (p.d, p.n, p.start, p.end) = (s.d, s.n, f.start, f.end);
        f
    }

    /// Lowers the end of an incoming pipe to `level` when the step would be smaller than a drop
    /// manhole, as far as its greatest slope allows. Larger steps become drops.
    fn join(&mut self, i: usize, level: f64, lim: &Limits, need: &Demand) {
        let p = &self.pipes[i];
        let gap = p.end - level;
        if gap <= 1e-9 || gap >= lim.drop {
            return;
        }
        let Some(s) = lim.size(p.d) else { return };
        let most = self.slopes(i, s, lim, need).1;
        let lowest = p.start - fall(most, p.length);
        let q = self.quantum();
        let end = (level.max(lowest) / q - 1e-5).ceil() * q;
        self.pipes[i].end = end.min(self.pipes[i].end);
    }

    pub fn grade(&mut self, lay: &Layout, starts: &[Start], lim: &Limits, need: &Demand) -> Graded {
        let count = self.nodes.len();
        let mut done = Graded {
            why: vec![Why::default(); self.pipes.len()],
            feeder: vec![NONE; self.pipes.len()],
            steep: Vec::new(),
            small: Vec::new(),
        };
        let (mut into, mut out) = (vec![Vec::new(); count], vec![Vec::new(); count]);
        for (i, p) in self.pipes.iter().enumerate() {
            into[p.to].push(i);
            out[p.from].push(i);
        }
        // Pipes whose lower end follows from upstream.
        let mut hung = vec![false; self.pipes.len()];
        for &n in &lay.order {
            if !self.nodes[n].used {
                continue;
            }
            let node = self.nodes[n].clone();
            let mut roof = f64::INFINITY;
            for &i in out[n].iter().filter(|i| starts[**i] == Start::Head) {
                let f = self.place(i, 0.0, |s| lim.highest(node.ground, s.d).max(anchored(&node)), lim, need, &mut done);
                hung[i] = !f.at_ground;
                roof = roof.min(self.pipes[i].start);
            }
            for &i in out[n].iter().filter(|i| matches!(starts[**i], Start::Above(h) if h > 0.0)) {
                roof = roof.min(self.round_down(lim.highest(node.ground, self.pipes[i].d.max(lim.sizes[0].d))));
            }
            let main = lay.main[n];
            let outlet = if main == NONE { None } else { self.pipe(main) };
            let mut sill = node.floor;
            if let Some(i) = outlet {
                let widest = into[n].iter().map(|j| self.pipes[*j].d).fold(node.given_d, f64::max);
                let above: Vec<(f64, f64, usize)> = into[n].iter().map(|j| (self.pipes[*j].end, self.pipes[*j].d, *j)).collect();
                // The main outlet lies below every other one. Water from a force main or a given sewer
                // must not take the others at all, or it would run back to the lift station: there
                // they start above the greatest allowed depth of flow.
                let quantum = self.quantum();
                let ceiling = |s: &Size| roof - if node.given.is_finite() { lim.fill * s.d } else { quantum };
                let drawn = if node.storage { self.pipes[i].drawn } else { f64::INFINITY };
                let top = |s: &Size| {
                    let joined = above.iter().map(|(end, d, _)| end - lim.step(s.d, *d)).fold(f64::INFINITY, f64::min);
                    let z = lim.highest(node.ground, s.d).min(joined).min(node.given).min(ceiling(s)).min(drawn);
                    if node.anchor { z.max(anchored(&node)) } else { z }
                };
                let f = self.place(i, widest, top, lim, need, &mut done);
                let p = &self.pipes[i];
                sill = p.start;
                let hangs = above.iter().filter(|(end, d, _)| end - lim.step(p.d, *d) < lim.highest(node.ground, p.d) - 1e-6);
                let lowest = hangs.min_by(|a, b| (a.0 - lim.step(p.d, a.1)).total_cmp(&(b.0 - lim.step(p.d, b.1))));
                if let Some((_, _, j)) = lowest.filter(|(_, _, j)| hung[*j]) {
                    done.feeder[i] = *j;
                }
                hung[i] = !f.at_ground;
                let (outgoing, sill) = (p.d, p.start);
                for &j in &into[n] {
                    let level = sill + lim.step(outgoing, self.pipes[j].d);
                    self.join(j, level, lim, need);
                }
            } else {
                for &j in &into[n] {
                    self.join(j, node.floor, lim, need);
                }
            }
            for &i in &out[n] {
                if let Start::Above(h) = starts[i] {
                    let top = |s: &Size| (sill + h).min(lim.highest(node.ground, s.d)).max(anchored(&node));
                    let f = self.place(i, 0.0, top, lim, need, &mut done);
                    hung[i] = !f.at_ground;
                }
            }
        }
        done
    }
}

/// Lowest level at which a sewer may leave a node: the invert of a given structure.
fn anchored(n: &super::net::Node) -> f64 {
    if n.anchor { n.invert } else { f64::NEG_INFINITY }
}
