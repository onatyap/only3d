//! Lightning infill (Cura's, and Bambu Studio's `lightning`): thin trees that hold up only what
//! needs it. Planned top-down. On each layer the part of the infill area with no infill above
//! it (a top surface, or open air) is an overhang; points are spread over it a supporting
//! radius apart, and each joins the nearest branch or, when the wall is nearer, starts a new
//! tree there. The trees then carry on to the layer below with their tips cut back by a layer
//! height (45°), so every branch leans on the one beneath it and retreats to the wall.
//!
//! The supporting radius is the line width over the density: denser means more, closer branches.
//! With no top layers the top layer's whole area is overhang, and the branches are the surface.

use std::collections::HashMap;

use crate::poly::{self, dist, Region, P};

/// A forest: every node has a place and, unless it is a root (on the wall), a parent. Parents
/// come before their children.
#[derive(Clone, Default)]
struct Forest {
    p: Vec<P>,
    parent: Vec<Option<usize>>,
}

impl Forest {
    fn add(&mut self, p: P, parent: Option<usize>) -> usize {
        self.p.push(p);
        self.parent.push(parent);
        self.p.len() - 1
    }

    /// A branch from node `from` to `to` in steps of at most `step`; returns its last node.
    fn branch(&mut self, from: usize, to: P, step: f64) -> usize {
        let a = self.p[from];
        let n = (dist(a, to) / step).ceil().max(1.0) as usize;
        let mut at = from;
        for k in 1..=n {
            let t = k as f64 / n as f64;
            at = self.add([a[0] + (to[0] - a[0]) * t, a[1] + (to[1] - a[1]) * t], Some(at));
        }
        at
    }

    fn kids(&self) -> Vec<Vec<usize>> {
        let mut kids = vec![Vec::new(); self.p.len()];
        for (i, par) in self.parent.iter().enumerate() {
            if let Some(par) = par {
                kids[*par].push(i);
            }
        }
        kids
    }

    /// Cut `len` off every tip, along its branch (Cura's prune). Returns which nodes are left.
    fn prune(&mut self, len: f64) -> Vec<bool> {
        let n = self.p.len();
        let kids = self.kids();
        let mut alive = vec![true; n];
        // how much was cut below each node; children come after parents, so go backwards
        let mut cut = vec![0.0f64; n];
        for i in (0..n).rev() {
            let mut most: f64 = 0.0;
            for &k in &kids[i] {
                if cut[k] >= len {
                    most = most.max(cut[k]);
                    continue;
                }
                let edge = dist(self.p[i], self.p[k]);
                if cut[k] + edge <= len {
                    alive[k] = false;
                    most = most.max(cut[k] + edge);
                } else {
                    // the cut ends on this edge: the child moves to where it stops
                    let t = (len - cut[k]) / edge;
                    let (a, b) = (self.p[i], self.p[k]);
                    self.p[k] = [b[0] + (a[0] - b[0]) * t, b[1] + (a[1] - b[1]) * t];
                    most = most.max(len);
                }
            }
            // a node keeps the rest of the cut only while it has nothing else left below it
            cut[i] = if kids[i].iter().any(|&k| alive[k]) { len.max(most) } else { most };
        }
        alive
    }

    /// Pull each node on a plain run (one child) towards the straight line between its
    /// neighbours, by at most `max`.
    fn straighten(&mut self, alive: &[bool], max: f64) {
        let kids = self.kids();
        let old = self.p.clone();
        for i in 0..old.len() {
            let live: Vec<usize> = kids[i].iter().copied().filter(|&k| alive[k]).collect();
            if let (Some(par), [k]) = (self.parent[i], live.as_slice()) {
                let mid = [(old[par][0] + old[*k][0]) / 2.0, (old[par][1] + old[*k][1]) / 2.0];
                let d = dist(old[i], mid);
                if d > 1e-9 {
                    let t = (max / d).min(1.0);
                    self.p[i] = [old[i][0] + (mid[0] - old[i][0]) * t, old[i][1] + (mid[1] - old[i][1]) * t];
                }
            }
        }
    }

    /// The forest one layer down, inside `area`: nodes outside it go, and what they carried
    /// is rooted again on the nearest wall.
    fn onto(&self, alive: &[bool], area: &Region, step: f64) -> Forest {
        let mut out = Forest::default();
        let mut map: Vec<Option<usize>> = vec![None; self.p.len()];
        for i in 0..self.p.len() {
            if !alive[i] || !inside(area, self.p[i]) {
                continue;
            }
            let parent = self.parent[i].and_then(|p| map[p]);
            map[i] = Some(match parent {
                Some(par) => out.add(self.p[i], Some(par)),
                None => {
                    let wall = nearest_on_boundary(area, self.p[i]).0;
                    let root = out.add(wall, None);
                    if dist(wall, self.p[i]) > 1e-3 { out.branch(root, self.p[i], step) } else { root }
                }
            });
        }
        out.without_lone_roots()
    }

    fn without_lone_roots(self) -> Forest {
        let kids = self.kids();
        let mut out = Forest::default();
        let mut map: Vec<Option<usize>> = vec![None; self.p.len()];
        for i in 0..self.p.len() {
            if self.parent[i].is_none() && kids[i].is_empty() {
                continue;
            }
            map[i] = Some(out.add(self.p[i], self.parent[i].and_then(|p| map[p])));
        }
        out
    }

    /// The branches as polylines: each runs from a root or a fork to a tip.
    fn lines(&self) -> Vec<Vec<P>> {
        let kids = self.kids();
        let mut out = Vec::new();
        // (the node a line starts from, its first step)
        let mut todo: Vec<(usize, usize)> = Vec::new();
        for r in (0..self.p.len()).filter(|&i| self.parent[i].is_none()) {
            todo.extend(kids[r].iter().map(|&k| (r, k)));
        }
        while let Some((from, mut at)) = todo.pop() {
            let mut line = vec![self.p[from], self.p[at]];
            while let Some((&next, rest)) = kids[at].split_first() {
                todo.extend(rest.iter().map(|&k| (at, k)));
                line.push(self.p[next]);
                at = next;
            }
            out.push(line);
        }
        out
    }
}

fn inside(r: &Region, p: P) -> bool {
    let mut inside = false;
    for c in r.iter().flatten() {
        let n = c.len();
        let mut j = n.wrapping_sub(1);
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

/// The point of `r`'s outline nearest `p`, and how far it is.
fn nearest_on_boundary(r: &Region, p: P) -> (P, f64) {
    let (mut best, mut at) = (f64::INFINITY, p);
    for c in r.iter().flatten() {
        let n = c.len();
        for i in 0..n {
            let (a, b) = (c[i], c[(i + 1) % n]);
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let l2 = dx * dx + dy * dy;
            let t = if l2 > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
            let q = [a[0] + t * dx, a[1] + t * dy];
            let d = dist(p, q);
            if d < best {
                (best, at) = (d, q);
            }
        }
    }
    (at, best)
}

/// Nodes by grid cell, to find the nearest one.
struct Near {
    cell: f64,
    map: HashMap<(i64, i64), Vec<usize>>,
}

impl Near {
    fn key(&self, p: P) -> (i64, i64) {
        ((p[0] / self.cell).floor() as i64, (p[1] / self.cell).floor() as i64)
    }
    fn add(&mut self, i: usize, p: P) {
        let k = self.key(p);
        self.map.entry(k).or_default().push(i);
    }
    /// The nearest node within `max` of `p`.
    fn nearest(&self, f: &Forest, p: P, max: f64) -> Option<(usize, f64)> {
        let (ci, cj) = self.key(p);
        let mut best: Option<(usize, f64)> = None;
        let rings = (max / self.cell).ceil() as i64 + 1;
        for ring in 0..=rings {
            // nothing in this ring or beyond can beat what is already found
            if best.is_some_and(|b| b.1 <= (ring - 1) as f64 * self.cell) {
                break;
            }
            for di in -ring..=ring {
                for dj in -ring..=ring {
                    if di.abs().max(dj.abs()) != ring {
                        continue;
                    }
                    for &i in self.map.get(&(ci + di, cj + dj)).map(Vec::as_slice).unwrap_or_default() {
                        let d = dist(f.p[i], p);
                        if d <= max && best.is_none_or(|b| d < b.1) {
                            best = Some((i, d));
                        }
                    }
                }
            }
        }
        best
    }
}

/// New branches so every part of `overhang` is within `radius` of one. Points nearest the wall
/// go first, so the trees grow inwards from it.
fn grow(f: &mut Forest, overhang: &Region, area: &Region, radius: f64) {
    if overhang.is_empty() {
        return;
    }
    // sample points on a grid fixed to the plate, about two to a radius
    let step = radius / 2.0;
    let mut pts: Vec<(P, f64, P)> = Vec::new();
    for seg in poly::hatch(overhang, 0.0, step, 0.0) {
        let (x0, x1) = (seg[0][0].min(seg[1][0]), seg[0][0].max(seg[1][0]));
        let mut k = (x0 / step).ceil() as i64;
        while k as f64 * step <= x1 {
            let p = [k as f64 * step, seg[0][1]];
            let (wall, d) = nearest_on_boundary(area, p);
            pts.push((p, d, wall));
            k += 1;
        }
    }
    if pts.is_empty() {
        return;
    }
    pts.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0[1].total_cmp(&b.0[1])).then(a.0[0].total_cmp(&b.0[0])));
    let mut near = Near { cell: radius, map: HashMap::new() };
    for (i, p) in f.p.iter().enumerate() {
        near.add(i, *p);
    }
    for (p, to_wall, wall) in pts {
        // held up already: a branch passes within the radius
        if near.nearest(f, p, radius).is_some() {
            continue;
        }
        let before = f.p.len();
        match near.nearest(f, p, to_wall) {
            Some((node, _)) => f.branch(node, p, radius),
            None => {
                let root = f.add(wall, None);
                f.branch(root, p, radius)
            }
        };
        for i in before..f.p.len() {
            near.add(i, f.p[i]);
        }
    }
}

/// Lightning infill for one object. `areas[l]` is where it may print on layer `l` (empty where
/// the layer has another pattern), `infill[l]` the layer's sparse infill of any pattern (what
/// needs no holding up from below), `radius[l]` the supporting radius there and `heights[l]`
/// the layer height. Returns each layer's lines.
pub fn generate(areas: &[Region], infill: &[Region], radius: &[f64], heights: &[f64]) -> Vec<Vec<Vec<P>>> {
    let n = areas.len();
    let mut out: Vec<Vec<Vec<P>>> = vec![Vec::new(); n];
    let mut trees = Forest::default();
    let empty: Region = Vec::new();
    for l in (0..n).rev() {
        let area = &areas[l];
        if area.is_empty() {
            trees = Forest::default();
            continue;
        }
        let (r, h) = (radius[l].max(0.05), heights[l]);
        // the trees of the layer above, a layer's reach (45°) shorter and straighter
        let mut cur = if trees.p.is_empty() {
            Forest::default()
        } else {
            let alive = trees.prune(h);
            trees.straighten(&alive, h);
            trees.onto(&alive, area, r)
        };
        // the walls hold up what is within a layer height of them
        let above = if l + 1 < n { &infill[l + 1] } else { &empty };
        let overhang = poly::difference(&poly::offset(area, -h), above);
        grow(&mut cur, &overhang, area, r);
        out[l] = cur.lines();
        trees = cur;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(a: f64) -> Region {
        vec![vec![vec![[0.0, 0.0], [a, 0.0], [a, a], [0.0, a]]]]
    }

    fn total(lines: &[Vec<P>]) -> f64 {
        lines.iter().map(|l| l.windows(2).map(|w| dist(w[0], w[1])).sum::<f64>()).sum()
    }

    /// Under a closed top the trees cover the top layer, thin out below, and every layer's
    /// branches lie over the layer beneath (within the 45° reach).
    #[test]
    fn trees_hold_up_the_top_and_retreat_to_the_walls() {
        let n = 40;
        let area = square(30.0);
        // the top 3 layers are solid: no sparse infill there
        let areas: Vec<Region> = (0..n).map(|l| if l < n - 3 { area.clone() } else { Vec::new() }).collect();
        let (radius, heights) = (vec![3.0; n], vec![0.2; n]);
        let out = generate(&areas, &areas, &radius, &heights);
        let top = n - 4;
        assert!(out[top + 1].is_empty());
        // every point of the top layer's area is within the radius of a branch or the wall
        let nodes: Vec<P> = out[top].iter().flatten().copied().collect();
        for i in 0..30 {
            for j in 0..30 {
                let p = [i as f64 + 0.5, j as f64 + 0.5];
                let d = nodes.iter().map(|q| dist(*q, p)).fold(f64::INFINITY, f64::min);
                assert!(d <= 3.0 + 1e-6 || nearest_on_boundary(&area, p).1 <= 0.2 + 1.5, "{p:?} is {d} from a branch");
            }
        }
        // less and less going down, and far less than the top layer near the bottom
        let lens: Vec<f64> = out.iter().map(|l| total(l)).collect();
        for l in 1..=top {
            assert!(lens[l - 1] <= lens[l] + 1e-6, "layer {l}: {} below {}", lens[l - 1], lens[l]);
        }
        assert!(lens[top] > 100.0 && lens[0] < lens[top] * 0.6, "{} → {}", lens[top], lens[0]);
        // each branch point rests on the layer below: a branch there within a layer's reach
        for l in 1..=top {
            let below: Vec<P> = out[l - 1].iter().flatten().copied().collect();
            for p in out[l].iter().flatten() {
                let on_wall = nearest_on_boundary(&area, *p).1 <= 0.45;
                let d = below.iter().map(|q| dist(*q, *p)).fold(f64::INFINITY, f64::min);
                assert!(on_wall || d <= 3.0 + 0.45, "layer {l}: {p:?} hangs {d} from the layer below");
            }
        }
    }

    /// With nothing above (no top layers) the top layer is covered; denser means more line.
    #[test]
    fn an_open_top_is_covered_and_density_adds_branches() {
        let area = square(20.0);
        let lens: Vec<f64> = [1.8, 0.9]
            .iter()
            .map(|&r| {
                let out = generate(std::slice::from_ref(&area), std::slice::from_ref(&area), &[r], &[0.2]);
                for p in out[0].iter().flatten() {
                    assert!(p[0] > -1e-6 && p[0] < 20.0 + 1e-6 && p[1] > -1e-6 && p[1] < 20.0 + 1e-6, "{p:?}");
                }
                total(&out[0])
            })
            .collect();
        assert!(lens[0] > 100.0 && lens[1] > lens[0] * 1.5, "{lens:?}");
    }

    #[test]
    fn nothing_without_an_area() {
        assert!(generate(&[Vec::new()], &[Vec::new()], &[1.0], &[0.2]).iter().all(Vec::is_empty));
    }
}
