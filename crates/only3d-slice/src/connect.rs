//! Joining sparse infill lines along the edge of their area, as Bambu Studio's `connect_infill`
//! does. Two line ends next to each other on the edge are joined by the piece of edge between
//! them when that piece is shorter than `anchor_max`; an end left alone gets a short hook along
//! the edge (`anchor`), which sticks the line to the wall. A join follows the edge: it never cuts
//! across the area, so it adds no line where the pattern has none.

use crate::poly::{dist, Contour, Region, P};

/// An edge of the area with its length along the way, so places on it are a single number.
struct Edge<'a> {
    pts: &'a Contour,
    /// `cum[i]`: length from point 0 to point i; `cum[n]` is the whole way round.
    cum: Vec<f64>,
}

impl<'a> Edge<'a> {
    fn new(pts: &'a Contour) -> Self {
        let n = pts.len();
        let mut cum = Vec::with_capacity(n + 1);
        let mut l = 0.0;
        cum.push(0.0);
        for i in 0..n {
            l += dist(pts[i], pts[(i + 1) % n]);
            cum.push(l);
        }
        Edge { pts, cum }
    }

    fn len(&self) -> f64 {
        *self.cum.last().unwrap()
    }

    /// The point `t` along the way (wrapped into the loop).
    fn at(&self, t: f64) -> P {
        let n = self.pts.len();
        let t = t.rem_euclid(self.len());
        let i = self.cum.partition_point(|c| *c <= t).clamp(1, n) - 1;
        let (a, b) = (self.pts[i], self.pts[(i + 1) % n]);
        let l = self.cum[i + 1] - self.cum[i];
        let f = if l > 0.0 { ((t - self.cum[i]) / l).clamp(0.0, 1.0) } else { 0.0 };
        [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f]
    }

    /// The way from `t` over a length `d`, forwards or backwards: the corners passed, then the
    /// point where it ends. The point at `t` itself is left out.
    fn walk(&self, t: f64, d: f64, forward: bool) -> Vec<P> {
        let n = self.pts.len();
        let total = self.len();
        let t = t.rem_euclid(total);
        let mut out = Vec::new();
        if forward {
            // corners at cum[i] in (t, t + d), going round at most once
            let mut i = self.cum.partition_point(|c| *c <= t);
            let mut base = 0.0;
            loop {
                if i > n {
                    (i, base) = (1, base + total);
                }
                let c = self.cum[i] + base;
                if c >= t + d {
                    break;
                }
                out.push(self.pts[i % n]);
                i += 1;
            }
            out.push(self.at(t + d));
        } else {
            let mut i = self.cum.partition_point(|c| *c < t) as isize - 1;
            let mut base = 0.0;
            loop {
                if i < 0 {
                    (i, base) = (n as isize - 1, base - total);
                }
                let c = self.cum[i as usize] + base;
                if c <= t - d {
                    break;
                }
                out.push(self.pts[i as usize % n]);
                i -= 1;
            }
            out.push(self.at(t - d));
        }
        out
    }
}

/// Where `p` lies on the edges: (edge, length along it), when it is within `tol` of one.
fn locate(edges: &[Edge], p: P, tol: f64) -> Option<(usize, f64)> {
    let mut best: Option<(f64, usize, f64)> = None;
    for (ei, e) in edges.iter().enumerate() {
        let n = e.pts.len();
        for i in 0..n {
            let (a, b) = (e.pts[i], e.pts[(i + 1) % n]);
            if p[0] < a[0].min(b[0]) - tol || p[0] > a[0].max(b[0]) + tol || p[1] < a[1].min(b[1]) - tol || p[1] > a[1].max(b[1]) + tol {
                continue;
            }
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let l2 = dx * dx + dy * dy;
            let f = if l2 > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
            let d = dist(p, [a[0] + dx * f, a[1] + dy * f]);
            if d <= tol && best.is_none_or(|b| d < b.0) {
                best = Some((d, ei, e.cum[i] + f * l2.sqrt()));
            }
        }
    }
    best.map(|b| (b.1, b.2))
}

/// How far a join may stray from the edge it follows, to leave out the edge's finest points.
const JOIN_TOLERANCE: f64 = 0.02;

/// `l` without the points that lie within `tol` of the line through their kept neighbours
/// (Douglas–Peucker); the ends stay.
fn straighten(l: &[P], tol: f64) -> Vec<P> {
    if l.len() < 3 {
        return l.to_vec();
    }
    let mut keep = vec![false; l.len()];
    (keep[0], keep[l.len() - 1]) = (true, true);
    let mut stack = vec![(0, l.len() - 1)];
    while let Some((i, j)) = stack.pop() {
        let (a, b) = (l[i], l[j]);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l2 = dx * dx + dy * dy;
        let (mut worst, mut at) = (tol, None);
        for (k, q) in l.iter().enumerate().take(j).skip(i + 1) {
            let f = if l2 > 0.0 { (((q[0] - a[0]) * dx + (q[1] - a[1]) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
            let d = dist(*q, [a[0] + f * dx, a[1] + f * dy]);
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
    l.iter().zip(keep).filter(|(_, k)| *k).map(|(p, _)| *p).collect()
}

fn find(uf: &mut [usize], mut i: usize) -> usize {
    while uf[i] != i {
        uf[i] = uf[uf[i]];
        i = uf[i];
    }
    i
}

/// Join `lines` (open, their ends on the edge of `area`) along that edge. Ends whose neighbour on
/// the edge is nearer than `anchor_max` along it are joined, shortest first, each end once and
/// never into a ring. Every other end on the edge gets a hook of up to `anchor` towards the side
/// with more free edge, stopping a line `width` short of what its neighbour took.
pub fn connect(lines: Vec<Vec<P>>, area: &Region, anchor: f64, anchor_max: f64, width: f64) -> Vec<Vec<P>> {
    let lines: Vec<Vec<P>> = lines.into_iter().filter(|l| l.len() >= 2).collect();
    if lines.is_empty() || anchor_max <= 0.0 {
        return lines;
    }
    let edges: Vec<Edge> = area.iter().flatten().filter(|c| c.len() >= 3).map(Edge::new).collect();
    // node 2i is the start of line i, node 2i + 1 its end
    let n = lines.len() * 2;
    let end = |node: usize| if node.is_multiple_of(2) { lines[node / 2][0] } else { *lines[node / 2].last().unwrap() };
    let place: Vec<Option<(usize, f64)>> = (0..n).map(|node| locate(&edges, end(node), 1e-3)).collect();
    // the ends on each edge, in order along it
    let mut on: Vec<Vec<usize>> = vec![Vec::new(); edges.len()];
    for (node, p) in place.iter().enumerate() {
        if let Some((e, _)) = p {
            on[*e].push(node);
        }
    }
    // a gap: from one end to the next one along the edge
    struct Gap {
        from: usize,
        to: usize,
        len: f64,
        joined: bool,
        /// edge taken by a hook from each side
        hooked: [f64; 2],
    }
    let mut gaps: Vec<Gap> = Vec::new();
    // per node: its gap to the next end and to the previous one
    let mut next_gap: Vec<Option<usize>> = vec![None; n];
    let mut prev_gap: Vec<Option<usize>> = vec![None; n];
    for (e, nodes) in on.iter_mut().enumerate() {
        nodes.sort_by(|a, b| place[*a].unwrap().1.total_cmp(&place[*b].unwrap().1));
        let total = edges[e].len();
        for k in 0..nodes.len() {
            let (a, b) = (nodes[k], nodes[(k + 1) % nodes.len()]);
            let len = if nodes.len() == 1 { total } else { (place[b].unwrap().1 - place[a].unwrap().1).rem_euclid(total) };
            next_gap[a] = Some(gaps.len());
            prev_gap[b] = Some(gaps.len());
            gaps.push(Gap { from: a, to: b, len, joined: false, hooked: [0.0; 2] });
        }
    }
    let mut order: Vec<usize> = (0..gaps.len()).collect();
    order.sort_by(|a, b| gaps[*a].len.total_cmp(&gaps[*b].len));
    // joins: node -> (the node it is joined to, the way there)
    let mut link: Vec<Option<(usize, Vec<P>)>> = vec![None; n];
    let mut uf: Vec<usize> = (0..lines.len()).collect();
    for g in order {
        let (a, b, len) = (gaps[g].from, gaps[g].to, gaps[g].len);
        if a == b || len >= anchor_max || link[a].is_some() || link[b].is_some() {
            continue;
        }
        let (ra, rb) = (find(&mut uf, a / 2), find(&mut uf, b / 2));
        if ra == rb {
            continue;
        }
        uf[ra] = rb;
        let (e, t) = place[a].unwrap();
        // the edge has a point every few hundredths of a millimetre where the model does: keep
        // those that matter; the ends are the two lines' own ends
        let mut way = vec![end(a)];
        way.extend(edges[e].walk(t, len, true));
        *way.last_mut().unwrap() = end(b);
        let mut way = straighten(&way, JOIN_TOLERANCE);
        way.pop();
        way.remove(0);
        let mut back = way.clone();
        back.reverse();
        link[a] = Some((b, way));
        link[b] = Some((a, back));
        gaps[g].joined = true;
    }
    // hooks for the ends left alone
    let mut hook: Vec<Vec<P>> = vec![Vec::new(); n];
    if anchor > 0.0 {
        for node in 0..n {
            let (Some((e, t)), None) = (place[node], &link[node]) else { continue };
            // free edge each way: the gap, less what the neighbour's hook took and a line's width
            let free = |g: Option<usize>, side: usize| match g {
                Some(g) if !gaps[g].joined => {
                    let other = if gaps[g].from == gaps[g].to { 0.0 } else { width };
                    gaps[g].len - gaps[g].hooked[1 - side] - other
                }
                _ => 0.0,
            };
            let (fwd, bwd) = (free(next_gap[node], 0), free(prev_gap[node], 1));
            let (forward, room) = if fwd >= bwd { (true, fwd) } else { (false, bwd) };
            let len = anchor.min(room);
            if len < width {
                continue;
            }
            let mut way = vec![end(node)];
            way.extend(edges[e].walk(t, len, forward));
            hook[node] = straighten(&way, JOIN_TOLERANCE).split_off(1);
            let g = if forward { next_gap[node] } else { prev_gap[node] }.unwrap();
            gaps[g].hooked[if forward { 0 } else { 1 }] = len;
        }
    }
    // walk each chain from a free end to the other
    let mut seen = vec![false; lines.len()];
    let mut out: Vec<Vec<P>> = Vec::new();
    for start in 0..n {
        if seen[start / 2] || link[start].is_some() {
            continue;
        }
        let mut pts: Vec<P> = hook[start].iter().rev().copied().collect();
        let mut node = start;
        loop {
            let line = &lines[node / 2];
            seen[node / 2] = true;
            if node.is_multiple_of(2) {
                pts.extend(line.iter().copied());
            } else {
                pts.extend(line.iter().rev().copied());
            }
            let far = node ^ 1;
            match &link[far] {
                Some((to, way)) => {
                    pts.extend(way.iter().copied());
                    node = *to;
                }
                None => {
                    pts.extend(hook[far].iter().copied());
                    break;
                }
            }
        }
        pts.dedup_by(|a, b| dist(*a, *b) < 1e-6);
        out.push(pts);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::poly;

    fn length(l: &[P]) -> f64 {
        l.windows(2).map(|w| dist(w[0], w[1])).sum()
    }

    fn on_edge(area: &Region, p: P) -> bool {
        let edges: Vec<Edge> = area.iter().flatten().map(Edge::new).collect();
        locate(&edges, p, 1e-6).is_some()
    }

    /// Lines 5 mm apart in a 40 mm square: neighbours are joined along the edge into one zig-zag.
    #[test]
    fn close_ends_are_joined_along_the_edge() {
        let area: Region = vec![vec![vec![[0.0, 0.0], [40.0, 0.0], [40.0, 40.0], [0.0, 40.0]]]];
        let lines: Vec<Vec<P>> = poly::hatch(&area, 0.0, 5.0, 2.5).into_iter().map(|s| s.to_vec()).collect();
        let n = lines.len();
        let plain: f64 = lines.iter().map(|l| length(l)).sum();
        let out = connect(lines, &area, 1.8, 20.0, 0.45);
        assert_eq!(out.len(), 1, "one zig-zag");
        // every join is 5 mm of edge, plus a hook at each end of the chain
        let joined = length(&out[0]);
        assert!((joined - plain - 5.0 * (n as f64 - 1.0) - 2.0 * 1.8).abs() < 1e-6, "{joined} vs {plain}");
        // the joins run along the edge: each point is on it
        for p in &out[0] {
            assert!(on_edge(&area, *p), "{p:?}");
        }
    }

    /// Ends further apart along the edge than `anchor_max` are not joined, however near they are
    /// in a straight line: each line only gets its hooks.
    #[test]
    fn far_ends_get_hooks_and_no_chord() {
        // a comb: two lines end 2 mm apart across a slot whose edge is 16 mm long between them
        let area: Region = vec![vec![vec![[0.0, 0.0], [20.0, 0.0], [20.0, 20.0], [11.0, 20.0], [11.0, 5.0], [9.0, 5.0], [9.0, 20.0], [0.0, 20.0]]]];
        let lines = vec![vec![[1.0, 0.0], [9.0, 12.0]], vec![[19.0, 0.0], [11.0, 12.0]]];
        let out = connect(lines.clone(), &area, 1.8, 10.0, 0.45);
        assert_eq!(out.len(), 2, "not joined across the slot");
        for (l, o) in lines.iter().zip(&out) {
            // a hook at each end
            assert!((length(o) - length(l) - 3.6).abs() < 1e-6, "{}", length(o) - length(l));
        }
        // with a longer limit the ends on the bottom edge (18 mm apart) are joined
        let out = connect(lines, &area, 1.8, 20.0, 0.45);
        assert_eq!(out.len(), 1);
    }

    /// Two lines whose ends are close at both sides are joined once: a ring has no start.
    #[test]
    fn lines_are_not_joined_into_a_ring() {
        let area: Region = vec![vec![vec![[0.0, 0.0], [4.0, 0.0], [4.0, 30.0], [0.0, 30.0]]]];
        let lines = vec![vec![[1.0, 0.0], [1.0, 30.0]], vec![[3.0, 0.0], [3.0, 30.0]]];
        let out = connect(lines, &area, 1.8, 20.0, 0.45);
        assert_eq!(out.len(), 1);
        assert!(dist(out[0][0], *out[0].last().unwrap()) > 0.4, "open");
    }

    /// Ends inside the area (not on its edge) are left as they are.
    #[test]
    fn ends_off_the_edge_stay() {
        let area: Region = vec![vec![vec![[0.0, 0.0], [40.0, 0.0], [40.0, 40.0], [0.0, 40.0]]]];
        let lines = vec![vec![[10.0, 10.0], [30.0, 10.0]], vec![[10.0, 12.0], [30.0, 12.0]]];
        assert_eq!(connect(lines.clone(), &area, 1.8, 20.0, 0.45), lines);
    }
}
