//! Travel moves between the paths of a layer: how much of them crosses open air, and detours
//! along the walls for the ones that would cross a hole or a notch (`avoid_crossing_walls`).

use rayon::prelude::*;

use crate::planner::{Feature, LayerPlan};
use crate::poly::{self, dist, Contour, Region, P};
use crate::settings::SliceSettings;

/// A gap narrower than this is not worth a detour, and not counted as open air.
const MIN_GAP: f64 = 1.0;

/// Travel between the paths of one part, over the whole print.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize)]
pub struct TravelStats {
    /// mm travelled between paths of the same object (supports, brim and tower left out).
    pub total_mm: f64,
    /// The part of it over open air: across a hole or between two places of the part.
    pub air_mm: f64,
    /// The part of `air_mm` across a hole or a notch of one outline, which a detour along its
    /// wall avoids.
    pub avoidable_mm: f64,
    /// How many travels cross open air.
    pub air_moves: usize,
    /// Travels that take a detour along the walls.
    pub detours: usize,
}

/// The contours of a region, for inside tests and for following them.
struct Boundary {
    contours: Vec<Contour>,
    boxes: Vec<[f64; 4]>,
}

/// Where a segment crosses a contour: position along the segment (0..1), contour, edge, point.
type Crossing = (f64, usize, usize, P);

impl Boundary {
    fn new(r: &Region) -> Self {
        let contours: Vec<Contour> = r.iter().flatten().filter(|c| c.len() >= 3).cloned().collect();
        let boxes = contours.iter().map(|c| c.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |b, p| [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])])).collect();
        Boundary { contours, boxes }
    }

    fn inside(&self, p: P) -> bool {
        let mut inside = false;
        for (c, b) in self.contours.iter().zip(&self.boxes) {
            if p[1] < b[1] || p[1] > b[3] || p[0] > b[2] {
                continue;
            }
            let n = c.len();
            let mut j = n - 1;
            for i in 0..n {
                let (a, b) = (c[i], c[j]);
                if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0] {
                    inside = !inside;
                }
                j = i;
            }
        }
        inside
    }

    /// Every crossing of `a`→`b` with the contours, in order along the segment.
    fn crossings(&self, a: P, b: P) -> Vec<Crossing> {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let (x0, x1, y0, y1) = (a[0].min(b[0]), a[0].max(b[0]), a[1].min(b[1]), a[1].max(b[1]));
        let mut out = Vec::new();
        for (ci, (c, bx)) in self.contours.iter().zip(&self.boxes).enumerate() {
            if x1 < bx[0] || x0 > bx[2] || y1 < bx[1] || y0 > bx[3] {
                continue;
            }
            let n = c.len();
            for e in 0..n {
                let (p, q) = (c[e], c[(e + 1) % n]);
                if (p[0] < x0 && q[0] < x0) || (p[0] > x1 && q[0] > x1) || (p[1] < y0 && q[1] < y0) || (p[1] > y1 && q[1] > y1) {
                    continue;
                }
                let (ex, ey) = (q[0] - p[0], q[1] - p[1]);
                let den = dx * ey - dy * ex;
                if den.abs() < 1e-12 {
                    continue;
                }
                let t = ((p[0] - a[0]) * ey - (p[1] - a[1]) * ex) / den;
                let u = ((p[0] - a[0]) * dy - (p[1] - a[1]) * dx) / den;
                if t > 0.0 && t < 1.0 && (0.0..1.0).contains(&u) {
                    out.push((t, ci, e, [a[0] + t * dx, a[1] + t * dy]));
                }
            }
        }
        out.sort_by(|a, b| a.0.total_cmp(&b.0));
        out
    }

    /// The stretches of `a`→`b` outside the region that are at least `MIN_GAP` long, as the
    /// crossings they lie between (None: the segment starts or ends outside).
    fn gaps(&self, a: P, b: P) -> Vec<(Option<Crossing>, Option<Crossing>, f64)> {
        let d = dist(a, b);
        if d < MIN_GAP {
            return Vec::new();
        }
        let xs = self.crossings(a, b);
        let mut out = Vec::new();
        for i in 0..=xs.len() {
            let (from, to) = (i.checked_sub(1).map(|j| xs[j]), xs.get(i).copied());
            let (t0, t1) = (from.map_or(0.0, |x| x.0), to.map_or(1.0, |x| x.0));
            let len = (t1 - t0) * d;
            let tm = (t0 + t1) / 2.0;
            if len >= MIN_GAP && !self.inside([a[0] + (b[0] - a[0]) * tm, a[1] + (b[1] - a[1]) * tm]) {
                out.push((from, to, len));
            }
        }
        out
    }

    /// (mm outside the region, mm of it in gaps a detour avoids, number of gaps) along `a`→`b`.
    fn air(&self, a: P, b: P) -> (f64, f64, usize) {
        let g = self.gaps(a, b);
        let same = |g: &&(Option<Crossing>, Option<Crossing>, f64)| matches!((g.0, g.1), (Some(x), Some(y)) if x.1 == y.1);
        (g.iter().map(|g| g.2).sum(), g.iter().filter(same).map(|g| g.2).sum(), g.len())
    }

    /// The points to pass on the way from `a` to `b` so that a gap whose two sides are the same
    /// contour (a hole, a notch) is walked around along that contour, the shorter way. A gap
    /// between two contours (two parts, or a part inside a hole) is crossed straight.
    fn route(&self, a: P, b: P) -> Vec<P> {
        let mut out = Vec::new();
        for (from, to, _) in self.gaps(a, b) {
            let (Some((_, c0, e0, p0)), Some((_, c1, e1, p1))) = (from, to) else { continue };
            if c0 != c1 {
                continue;
            }
            let c = &self.contours[c0];
            let n = c.len();
            let mut fwd = vec![p0];
            let mut i = e0;
            while i != e1 {
                i = (i + 1) % n;
                fwd.push(c[i]);
            }
            fwd.push(p1);
            let mut back = vec![p0];
            let mut i = e0;
            loop {
                back.push(c[i]);
                if i == (e1 + 1) % n {
                    break;
                }
                i = (i + n - 1) % n;
            }
            back.push(p1);
            let len = |v: &[P]| v.windows(2).map(|w| dist(w[0], w[1])).sum::<f64>();
            out.extend(if len(&fwd) <= len(&back) { fwd } else { back });
        }
        out
    }
}

/// Drop the points of a polyline that lie within `tol` of the line through their kept
/// neighbours (Douglas-Peucker).
fn simplify(pts: &[P], tol: f64) -> Vec<P> {
    if pts.len() < 3 {
        return pts.to_vec();
    }
    let mut keep = vec![false; pts.len()];
    keep[0] = true;
    keep[pts.len() - 1] = true;
    let mut stack = vec![(0, pts.len() - 1)];
    while let Some((i, j)) = stack.pop() {
        let (a, b) = (pts[i], pts[j]);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l2 = dx * dx + dy * dy;
        let (mut worst, mut at) = (tol, None);
        for k in i + 1..j {
            let p = pts[k];
            let t = if l2 > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
            let d = dist(p, [a[0] + t * dx, a[1] + t * dy]);
            if d > worst {
                (worst, at) = (d, Some(k));
            }
        }
        if let Some(k) = at {
            keep[k] = true;
            stack.push((i, k));
            stack.push((k, j));
        }
    }
    pts.iter().zip(&keep).filter(|(_, k)| **k).map(|(p, _)| *p).collect()
}

fn is_part(f: Feature) -> bool {
    !matches!(f, Feature::Brim | Feature::Support | Feature::SupportInterface | Feature::PrimeTower)
}

/// Measure the travels of every layer against the material of that layer (`material(layer
/// index)`: every object's region there) and, with `avoid_crossing_walls`, give the ones that
/// cross a hole or a notch a detour along its wall (`LayerPlan::travels`), unless the detour adds
/// more than `max_travel_detour` mm. Call it last, when the paths are in their final order.
pub fn route(layers: &mut [LayerPlan], material: &(dyn Fn(usize) -> Region + Sync), s: &SliceSettings) -> TravelStats {
    // where the nozzle is when each layer starts
    let mut last: Option<(P, usize, Feature)> = None;
    let mut prev: Vec<Option<(P, usize, Feature)>> = Vec::with_capacity(layers.len());
    for l in layers.iter() {
        prev.push(last);
        if let Some(p) = l.paths.iter().rev().find(|p| p.pts.len() >= 2) {
            last = Some((p.end(), p.object, p.feature));
        }
    }
    // the detours run just inside the surface, about where the outer wall's centre line is
    let inset = 0.45 * s.outer_wall_width;
    layers
        .par_iter_mut()
        .zip(prev)
        .map(|(layer, prev)| {
            let mut st = TravelStats::default();
            let region = material(layer.index);
            let real = Boundary::new(&region);
            let walk = s.avoid_crossing_walls.then(|| Boundary::new(&poly::offset(&region, -inset)));
            let mut travels: Vec<Vec<P>> = vec![Vec::new(); if walk.is_some() { layer.paths.len() } else { 0 }];
            let mut cur = prev;
            for (i, p) in layer.paths.iter().enumerate() {
                if p.pts.len() < 2 {
                    continue;
                }
                let to = p.start();
                if let Some((from, object, feature)) = cur {
                    let direct = dist(from, to);
                    let mut via: Vec<P> = Vec::new();
                    if let Some(w) = walk.as_ref().filter(|_| direct >= MIN_GAP) {
                        let r = w.route(from, to);
                        if !r.is_empty() {
                            let mut all = vec![from];
                            all.extend(r);
                            all.push(to);
                            let all = simplify(&all, 0.05);
                            let len: f64 = all.windows(2).map(|w| dist(w[0], w[1])).sum();
                            if s.max_travel_detour <= 0.0 || len - direct <= s.max_travel_detour {
                                via = all[1..all.len() - 1].to_vec();
                            }
                        }
                    }
                    if object == p.object && is_part(feature) && is_part(p.feature) {
                        let mut a = from;
                        let mut gaps = 0;
                        for &b in via.iter().chain([&to]) {
                            let (mm, avoidable, n) = real.air(a, b);
                            st.total_mm += dist(a, b);
                            st.air_mm += mm;
                            st.avoidable_mm += avoidable;
                            gaps += n;
                            a = b;
                        }
                        st.air_moves += (gaps > 0) as usize;
                    }
                    if !via.is_empty() {
                        st.detours += 1;
                        travels[i] = via;
                    }
                }
                cur = Some((p.end(), p.object, p.feature));
            }
            layer.travels = if travels.iter().all(|t| t.is_empty()) { Vec::new() } else { travels };
            st
        })
        .reduce(TravelStats::default, |a, b| TravelStats { total_mm: a.total_mm + b.total_mm, air_mm: a.air_mm + b.air_mm, avoidable_mm: a.avoidable_mm + b.avoidable_mm, air_moves: a.air_moves + b.air_moves, detours: a.detours + b.detours })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn circle(r: f64, n: usize, ccw: bool) -> Contour {
        let mut c: Contour = (0..n).map(|i| (i as f64 / n as f64 * std::f64::consts::TAU).sin_cos()).map(|(s, c)| [r * c, r * s]).collect();
        if !ccw {
            c.reverse();
        }
        c
    }

    #[test]
    fn a_travel_across_a_ring_walks_around_the_hole() {
        let ring: Region = vec![vec![circle(20.0, 90, true), circle(17.0, 90, false)]];
        let b = Boundary::new(&ring);
        let (from, to) = ([-18.5, 0.5], [18.5, 0.5]);
        // straight, it is 34 mm of air
        let (air, avoidable, gaps) = b.air(from, to);
        assert!(gaps == 1 && (air - 34.0).abs() < 0.1 && avoidable == air, "{air} {gaps}");
        // the detour runs a little inside the wall, as `route` plans it
        let walk = Boundary::new(&vec![vec![circle(19.8, 90, true), circle(17.2, 90, false)]]);
        let via = walk.route(from, to);
        assert!(via.len() > 10);
        // the detour stays in the wall: no point of it is in the hole or outside
        let mut all = vec![from];
        all.extend(via);
        all.push(to);
        let all = simplify(&all, 0.05);
        assert!(all.len() < 60, "{}", all.len());
        for w in all.windows(2) {
            assert!(b.air(w[0], w[1]).0 < 1.0, "{w:?}");
            let r = (w[1][0].powi(2) + w[1][1].powi(2)).sqrt();
            assert!((17.1..=19.8).contains(&r), "{r}");
        }
        // and it is the short way round: half the hole's circumference, give or take
        let len: f64 = all.windows(2).map(|w| dist(w[0], w[1])).sum();
        assert!(len > 50.0 && len < 60.0, "{len}");
        // a hop that stays inside the wall is left alone
        assert!(walk.route([-18.5, 0.0], [-18.3, 3.0]).is_empty());
    }

    #[test]
    fn a_gap_between_two_parts_is_crossed_straight() {
        let sq = |x: f64| -> Contour { vec![[x, 0.0], [x + 10.0, 0.0], [x + 10.0, 10.0], [x, 10.0]] };
        let two: Region = vec![vec![sq(0.0)], vec![sq(30.0)]];
        let b = Boundary::new(&two);
        assert!(b.route([5.0, 5.0], [35.0, 5.0]).is_empty());
        let (air, avoidable, _) = b.air([5.0, 5.0], [35.0, 5.0]);
        assert!((air - 20.0).abs() < 1e-9 && avoidable == 0.0);
    }
}
