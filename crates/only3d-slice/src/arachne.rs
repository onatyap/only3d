//! Arachne walls (Bambu Studio's and OrcaSlicer's `wall_generator: arachne`, after Cura's
//! Arachne): walls whose width varies, so thin parts are filled instead of skipped or overfilled.
//!
//! Classic walls are loops of one width at fixed insets: a part thinner than two lines gets one
//! loop whose sides overlap, or nothing at all, and the slivers between walls stay empty. Here a
//! wall loop goes only where two full lines fit side by side. What is too thin for that gets a
//! centre line whose width follows the part's thickness there: one line, or two narrower ones
//! side by side where one would be too wide, down to the smallest feature worth printing.
//!
//! The centre lines are the chordal axis of the thin part: triangulate it (constrained Delaunay,
//! its outline as constraints), then join the midpoints of each triangle's inner edges. A
//! triangle with one inner edge ends a line, one with three joins three lines at its centre.

use std::collections::HashMap;

use spade::{ConstrainedDelaunayTriangulation, Point2, Triangulation};

use crate::poly::{dist, Region, Shape, P};

/// A line of varying width.
#[derive(Clone, Debug, PartialEq)]
pub struct Bead {
    pub pts: Vec<P>,
    /// One width per point (mm).
    pub widths: Vec<f64>,
    pub closed: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Params {
    /// The line width the walls use where they fit (mm).
    pub nominal: f64,
    /// Narrower lines are printed at this width (Bambu's `min_bead_width`).
    pub min_width: f64,
    /// Parts thinner than this are left out (Bambu's `min_feature_size`).
    pub min_feature: f64,
}

/// One line is used up to this many nominal widths; wider, two lines side by side.
const SPLIT: f64 = 1.5;

/// The centre lines of `thin`, a part too narrow for two full lines, each as wide as the part is
/// thick there (at least `min_width`), or as two lines side by side where that is wider than
/// [`SPLIT`] nominal widths.
pub fn centre_lines(thin: &Region, prm: &Params) -> Vec<Bead> {
    let mut out = Vec::new();
    for shape in thin {
        for b in shape_axis(shape, prm) {
            out.extend(finish(b, prm));
        }
    }
    out
}

/// A gap's centre lines (the sliver between the last wall and the infill), as measured, where
/// it is at least `min_width` × ¾ wide.
pub fn gap_lines(gaps: &Region, prm: &Params) -> Vec<Bead> {
    let p = Params { min_feature: prm.min_width * 0.75, ..*prm };
    centre_lines(gaps, &p)
}

fn densify(c: &[P], step: f64) -> Vec<P> {
    let mut out = Vec::with_capacity(c.len());
    for i in 0..c.len() {
        let (a, b) = (c[i], c[(i + 1) % c.len()]);
        let n = (dist(a, b) / step).ceil().max(1.0) as usize;
        for j in 0..n {
            let t = j as f64 / n as f64;
            out.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
        }
    }
    out
}

fn inside(shape: &Shape, p: P) -> bool {
    let mut inside = false;
    for c in shape {
        let n = c.len();
        if n < 3 {
            continue;
        }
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

/// Distance from `p` to the nearest of `segs`.
fn to_edge(segs: &[[P; 2]], p: P) -> f64 {
    let mut best = f64::INFINITY;
    for [a, b] in segs {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l2 = dx * dx + dy * dy;
        let t = if l2 > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
        best = best.min(dist(p, [a[0] + t * dx, a[1] + t * dy]));
    }
    best
}

/// The chordal axis of one shape, as raw polylines with the shape's thickness at each point.
fn shape_axis(shape: &Shape, prm: &Params) -> Vec<Bead> {
    let step = (prm.nominal / 2.0).max(0.05);
    let mut cdt: ConstrainedDelaunayTriangulation<Point2<f64>> = ConstrainedDelaunayTriangulation::new();
    let mut segs: Vec<[P; 2]> = Vec::new();
    for c in shape.iter().filter(|c| c.len() >= 3) {
        let dense = densify(c, step);
        let hs: Vec<_> = dense.iter().filter_map(|p| cdt.insert(Point2::new(p[0], p[1])).ok()).collect();
        for i in 0..hs.len() {
            let (a, b) = (hs[i], hs[(i + 1) % hs.len()]);
            if a != b && cdt.can_add_constraint(a, b) {
                cdt.add_constraint(a, b);
            }
        }
        for i in 0..c.len() {
            segs.push([c[i], c[(i + 1) % c.len()]]);
        }
    }
    let pt = |p: Point2<f64>| [p.x, p.y];
    // the triangles inside the shape
    let mut is_in: HashMap<usize, bool> = HashMap::new();
    for f in cdt.inner_faces() {
        let [a, b, c] = f.positions();
        let centroid = [(a.x + b.x + c.x) / 3.0, (a.y + b.y + c.y) / 3.0];
        is_in.insert(f.fix().index(), inside(shape, centroid));
    }
    // graph: nodes at inner-edge midpoints, junction centres and line ends
    let mut nodes: Vec<P> = Vec::new();
    let mut adj: Vec<Vec<usize>> = Vec::new();
    let mut mid_of: HashMap<usize, usize> = HashMap::new();
    let node = |p: P, nodes: &mut Vec<P>, adj: &mut Vec<Vec<usize>>| {
        nodes.push(p);
        adj.push(Vec::new());
        nodes.len() - 1
    };
    let link = |a: usize, b: usize, adj: &mut Vec<Vec<usize>>| {
        if a != b && !adj[a].contains(&b) {
            adj[a].push(b);
            adj[b].push(a);
        }
    };
    for f in cdt.inner_faces() {
        if !is_in.get(&f.fix().index()).copied().unwrap_or(false) {
            continue;
        }
        // its inner edges: (edge index, ends, the vertex across from it)
        let mut inner: Vec<(usize, [P; 2], Option<P>)> = Vec::new();
        for e in f.adjacent_edges() {
            let u = e.fix().as_undirected();
            let other_in = e.rev().face().as_inner().is_some_and(|o| is_in.get(&o.fix().index()).copied().unwrap_or(false));
            if !cdt.is_constraint_edge(u) && other_in {
                let [a, b] = e.positions();
                inner.push((u.index(), [pt(a), pt(b)], e.opposite_vertex().map(|v| pt(v.position()))));
            }
        }
        let mut mid = |e: &(usize, [P; 2], Option<P>), nodes: &mut Vec<P>, adj: &mut Vec<Vec<usize>>| {
            if let Some(&n) = mid_of.get(&e.0) {
                return n;
            }
            let [a, b] = e.1;
            let n = node([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0], nodes, adj);
            mid_of.insert(e.0, n);
            n
        };
        match inner.len() {
            1 => {
                let m = mid(&inner[0], &mut nodes, &mut adj);
                if let Some(ap) = inner[0].2 {
                    let mp = nodes[m];
                    let d = dist(mp, ap);
                    let keep = (1.0 - prm.min_width / 2.0 / d.max(1e-9)).max(0.0);
                    if d * keep > 1e-3 {
                        let end = node([mp[0] + (ap[0] - mp[0]) * keep, mp[1] + (ap[1] - mp[1]) * keep], &mut nodes, &mut adj);
                        link(m, end, &mut adj);
                    }
                }
            }
            2 => {
                let a = mid(&inner[0], &mut nodes, &mut adj);
                let b = mid(&inner[1], &mut nodes, &mut adj);
                link(a, b, &mut adj);
            }
            3 => {
                let [a, b, c] = f.positions();
                let centre = node([(a.x + b.x + c.x) / 3.0, (a.y + b.y + c.y) / 3.0], &mut nodes, &mut adj);
                for e in &inner {
                    let m = mid(e, &mut nodes, &mut adj);
                    link(m, centre, &mut adj);
                }
            }
            _ => {}
        }
    }
    prune_spurs(&nodes, &mut adj, prm.nominal);
    let widths: Vec<f64> = nodes.iter().map(|p| 2.0 * to_edge(&segs, *p)).collect();
    chains(&adj)
        .into_iter()
        .map(|(ids, closed)| Bead { pts: ids.iter().map(|i| nodes[*i]).collect(), widths: ids.iter().map(|i| widths[*i]).collect(), closed })
        .collect()
}

/// Remove the short branches from a junction to a dead end (the axis runs into each convex
/// corner of a thin part): they would print as stubs and cut the line they leave in two.
fn prune_spurs(nodes: &[P], adj: &mut [Vec<usize>], shorter_than: f64) {
    loop {
        // every spur of the graph as it is, then cut them together, so a junction with two
        // spurs (a line's square end) loses both and the line ends in the middle
        let mut spurs: Vec<Vec<usize>> = Vec::new();
        for leaf in 0..adj.len() {
            if adj[leaf].len() != 1 {
                continue;
            }
            let (mut prev, mut cur, mut path) = (leaf, adj[leaf][0], vec![leaf]);
            let mut len = dist(nodes[prev], nodes[cur]);
            while adj[cur].len() == 2 && len < shorter_than {
                let next = if adj[cur][0] == prev { adj[cur][1] } else { adj[cur][0] };
                path.push(cur);
                prev = cur;
                cur = next;
                len += dist(nodes[prev], nodes[cur]);
            }
            if adj[cur].len() >= 3 && len < shorter_than {
                path.push(cur);
                spurs.push(path);
            }
        }
        if spurs.is_empty() {
            break;
        }
        for path in spurs {
            for w in path.windows(2) {
                let (a, b) = (w[0], w[1]);
                adj[a].retain(|&x| x != b);
                adj[b].retain(|&x| x != a);
            }
        }
    }
}

/// Walk a graph into polylines: from each node that isn't a plain link (degree ≠ 2) to the next,
/// then the loops that are left. Returns node indices and whether the line is closed.
fn chains(adj: &[Vec<usize>]) -> Vec<(Vec<usize>, bool)> {
    let mut used: std::collections::HashSet<(usize, usize)> = std::collections::HashSet::new();
    let key = |a: usize, b: usize| (a.min(b), a.max(b));
    let mut out = Vec::new();
    let walk = |start: usize, next: usize, used: &mut std::collections::HashSet<(usize, usize)>| {
        let mut line = vec![start];
        let (mut prev, mut cur) = (start, next);
        used.insert(key(prev, cur));
        loop {
            line.push(cur);
            if adj[cur].len() != 2 {
                break;
            }
            let Some(&n) = adj[cur].iter().find(|&&n| n != prev && !used.contains(&key(cur, n))) else { break };
            used.insert(key(cur, n));
            prev = cur;
            cur = n;
            if cur == start {
                break;
            }
        }
        line
    };
    for s in 0..adj.len() {
        if adj[s].len() == 2 {
            continue;
        }
        for &n in &adj[s] {
            if !used.contains(&key(s, n)) {
                out.push((walk(s, n, &mut used), false));
            }
        }
    }
    for s in 0..adj.len() {
        for &n in &adj[s] {
            if !used.contains(&key(s, n)) {
                let mut l = walk(s, n, &mut used);
                if l.len() > 2 && l.last() == l.first() {
                    l.pop();
                }
                out.push((l, true));
            }
        }
    }
    out
}

fn length(pts: &[P], closed: bool) -> f64 {
    let mut l: f64 = pts.windows(2).map(|w| dist(w[0], w[1])).sum();
    if closed && pts.len() > 2 {
        l += dist(pts[pts.len() - 1], pts[0]);
    }
    l
}

/// Smooth a raw axis line, cut out what is thinner than the smallest feature, give the rest a
/// printable width, and split it in two side by side where one line would be too wide.
fn finish(mut b: Bead, prm: &Params) -> Vec<Bead> {
    // the midpoints zig-zag a little: average each inner point with its neighbours
    let n = b.pts.len();
    if n >= 3 {
        let src = b.pts.clone();
        for i in 0..n {
            let (prev, next) = match (i, b.closed) {
                (0, false) => continue,
                (i, false) if i == n - 1 => continue,
                (i, _) => (src[(i + n - 1) % n], src[(i + 1) % n]),
            };
            b.pts[i] = [(prev[0] + 2.0 * src[i][0] + next[0]) / 4.0, (prev[1] + 2.0 * src[i][1] + next[1]) / 4.0];
        }
    }
    // cut where the part is thinner than the smallest feature
    let mut pieces: Vec<Bead> = Vec::new();
    let mut cur = Bead { pts: Vec::new(), widths: Vec::new(), closed: false };
    let all_thick = b.widths.iter().all(|w| *w >= prm.min_feature);
    for (p, w) in b.pts.iter().zip(&b.widths) {
        if *w >= prm.min_feature {
            cur.pts.push(*p);
            cur.widths.push(*w);
        } else if !cur.pts.is_empty() {
            pieces.push(std::mem::replace(&mut cur, Bead { pts: Vec::new(), widths: Vec::new(), closed: false }));
        }
    }
    if !cur.pts.is_empty() {
        cur.closed = b.closed && all_thick;
        pieces.push(cur);
    }
    let mut out = Vec::new();
    for mut p in pieces {
        // a stub, or a speck of a loop where a wall ends: not worth a line
        if p.pts.len() < 2 || length(&p.pts, p.closed) < if p.closed { 3.0 } else { 1.0 } * prm.nominal {
            continue;
        }
        let mut sorted = p.widths.clone();
        sorted.sort_by(f64::total_cmp);
        let median = sorted[sorted.len() / 2];
        if median > SPLIT * prm.nominal && median / 2.0 >= prm.min_width {
            // two lines side by side, each half as wide, a quarter of the thickness either side
            let normals = normals(&p.pts, p.closed);
            for side in [-1.0, 1.0] {
                let pts: Vec<P> = p.pts.iter().zip(&normals).zip(&p.widths).map(|((q, nm), w)| [q[0] + side * nm[0] * w / 4.0, q[1] + side * nm[1] * w / 4.0]).collect();
                let widths = p.widths.iter().map(|w| (w / 2.0).max(prm.min_width)).collect();
                out.push(Bead { pts, widths, closed: p.closed });
            }
        } else {
            for w in p.widths.iter_mut() {
                *w = w.max(prm.min_width);
            }
            out.push(p);
        }
    }
    out
}

/// Unit normals of a polyline at its points (the average of the neighbouring segments').
fn normals(pts: &[P], closed: bool) -> Vec<P> {
    let n = pts.len();
    (0..n)
        .map(|i| {
            let a = if i > 0 { pts[i - 1] } else if closed { pts[n - 1] } else { pts[i] };
            let b = if i + 1 < n { pts[i + 1] } else if closed { pts[0] } else { pts[i] };
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let l = (dx * dx + dy * dy).sqrt().max(1e-12);
            [-dy / l, dx / l]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Region {
        vec![vec![vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]]]
    }

    const PRM: Params = Params { nominal: 0.45, min_width: 0.34, min_feature: 0.1 };

    /// A strip 0.3 mm wide and 10 mm long: one line along its middle, at the narrowest printable
    /// width (it is thinner than that), nearly as long as the strip.
    #[test]
    fn a_thin_strip_gets_one_centre_line() {
        let lines = centre_lines(&rect(0.0, 0.0, 10.0, 0.3), &PRM);
        assert_eq!(lines.len(), 1, "{lines:?}");
        let l = &lines[0];
        assert!(!l.closed);
        for (p, w) in l.pts.iter().zip(&l.widths) {
            assert!((p[1] - 0.15).abs() < 0.02, "{p:?}");
            assert!((w - 0.34).abs() < 1e-9, "{w}");
        }
        let len = length(&l.pts, false);
        assert!(len > 9.4 && len <= 10.0, "{len}");
    }

    /// 0.6 mm: one line as wide as the strip. 0.8 mm (wider than 1.5 lines): two lines of 0.4.
    #[test]
    fn width_follows_the_thickness() {
        let one = centre_lines(&rect(0.0, 0.0, 10.0, 0.6), &PRM);
        assert_eq!(one.len(), 1);
        let mid = one[0].widths[one[0].widths.len() / 2];
        assert!((mid - 0.6).abs() < 0.03, "{mid}");
        let two = centre_lines(&rect(0.0, 0.0, 10.0, 0.8), &PRM);
        assert_eq!(two.len(), 2, "{two:?}");
        let ys: Vec<f64> = two.iter().map(|b| b.pts[b.pts.len() / 2][1]).collect();
        assert!((ys[0] - ys[1]).abs() > 0.35 && (ys[0] - ys[1]).abs() < 0.45, "{ys:?}");
        for b in &two {
            let w = b.widths[b.widths.len() / 2];
            assert!((w - 0.4).abs() < 0.03, "{w}");
        }
    }

    /// Thinner than the smallest feature: nothing. A ring: one closed line.
    #[test]
    fn too_thin_is_left_out_and_rings_close() {
        assert!(centre_lines(&rect(0.0, 0.0, 10.0, 0.05), &PRM).is_empty());
        let ring: Region = vec![vec![vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]], vec![[0.4, 0.4], [0.4, 9.6], [9.6, 9.6], [9.6, 0.4]]]];
        let lines = centre_lines(&ring, &PRM);
        assert_eq!(lines.len(), 1, "{}", lines.len());
        assert!(lines[0].closed);
        let len = length(&lines[0].pts, true);
        assert!((len - 4.0 * 9.6).abs() < 1.0, "{len}");
    }

    /// A T of thin strips: three lines meeting.
    #[test]
    fn branches_meet() {
        let t = crate::poly::union(&rect(0.0, 0.0, 10.0, 0.4), &rect(4.8, 0.0, 5.2, 6.0));
        let lines = centre_lines(&t, &PRM);
        assert_eq!(lines.len(), 3, "{lines:?}");
        let total: f64 = lines.iter().map(|b| length(&b.pts, false)).sum();
        assert!(total > 14.0 && total < 16.5, "{total}");
    }
}
