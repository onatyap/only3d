//! Mesh → per-layer polygon regions. Topological segment chaining (by mesh edge identity) makes
//! this exact on watertight meshes and tolerant of vertices lying on the cutting plane.

use std::collections::HashMap;

use only3d_geom::Mesh;
use rayon::prelude::*;

use crate::poly::{self, dist, Contour, Region, P};

/// Layer stack shared by every object on a plate.
#[derive(Clone, Debug, serde::Serialize)]
pub struct LayerStack {
    /// Top Z of each layer.
    pub tops: Vec<f64>,
    /// Thickness of each layer.
    pub heights: Vec<f64>,
}

impl LayerStack {
    pub fn new(max_z: f64, first: f64, h: f64) -> Self {
        let mut tops = Vec::new();
        let mut heights = Vec::new();
        if max_z <= 0.0 {
            return LayerStack { tops, heights };
        }
        let mut z = first;
        tops.push(z);
        heights.push(first);
        while z + 1e-6 < max_z {
            // last layer may be slightly thinner to land exactly on the top
            let step = if max_z - z < h * 0.5 { (max_z - z).max(h * 0.5) } else { h };
            z += step;
            tops.push((z * 1e4).round() / 1e4);
            heights.push(step);
        }
        LayerStack { tops, heights }
    }

    pub fn len(&self) -> usize {
        self.tops.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tops.is_empty()
    }

    /// Z at which each layer is cut (the middle of the layer).
    pub fn cut_planes(&self) -> Vec<f64> {
        self.tops.iter().zip(&self.heights).map(|(t, h)| t - h / 2.0).collect()
    }
}

/// Slice a mesh at the given planes. Returns one region per plane.
pub fn slice_mesh(mesh: &Mesh, planes: &[f64]) -> (Vec<Region>, usize) {
    let (r, issues) = slice_mesh_checked(mesh, planes);
    (r, issues.open)
}

/// Slice a mesh at the given planes. Returns one region per plane plus what went wrong: open
/// chains that could not be closed, and contours that simplifying would have distorted.
pub fn slice_mesh_checked(mesh: &Mesh, planes: &[f64]) -> (Vec<Region>, SliceIssues) {
    let pos: Vec<[f64; 3]> = mesh.positions.iter().map(|p| [p.x as f64, p.y as f64, p.z as f64]).collect();
    // bucket triangles by the planes they cross: zmin < z <= zmax
    let mut buckets: Vec<Vec<u32>> = vec![Vec::new(); planes.len()];
    for (ti, t) in mesh.indices.iter().enumerate() {
        let zs = [pos[t[0] as usize][2], pos[t[1] as usize][2], pos[t[2] as usize][2]];
        let zmin = zs[0].min(zs[1]).min(zs[2]);
        let zmax = zs[0].max(zs[1]).max(zs[2]);
        let start = planes.partition_point(|&z| z <= zmin);
        let end = planes.partition_point(|&z| z <= zmax);
        for b in &mut buckets[start..end] {
            b.push(ti as u32);
        }
    }
    let results: Vec<(Region, usize, usize)> = buckets
        .par_iter()
        .zip(planes.par_iter())
        .map(|(tris, &z)| {
            let (loops, open) = slice_layer(&pos, &mesh.indices, tris, z);
            let mut distorted_here = 0;
            let simple: Vec<Contour> = loops
                .into_iter()
                .map(|c| {
                    let s = simplify_closed(&c, SIMPLIFY_TOL);
                    if distorted(&c, &s) {
                        // keep the contour as the mesh has it rather than print a wrong one
                        distorted_here += 1;
                        c
                    } else {
                        s
                    }
                })
                .collect();
            (poly::from_loops(&simple), open, distorted_here)
        })
        .collect();
    let open = results.iter().map(|r| r.1).sum();
    let distorted = results.iter().map(|r| r.2).sum();
    (results.into_iter().map(|r| r.0).collect(), SliceIssues { open, distorted })
}

/// How far a sliced contour may stray from the mesh's cross-section, in mm.
const SIMPLIFY_TOL: f64 = 0.004;

/// What went wrong while cutting a mesh into contours.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SliceIssues {
    /// Open chains that could not be closed across a small gap: the mesh is broken.
    pub open: usize,
    /// Contours whose simplified outline lost or gained area against the mesh's cross-section
    /// (a hole or island that would shrink, grow or vanish). They are kept unsimplified.
    pub distorted: usize,
}

type Key = (u32, u32);

fn edge_point(pos: &[[f64; 3]], a: u32, b: u32, z: f64) -> P {
    let (a, b) = if a < b { (a, b) } else { (b, a) };
    let (pa, pb) = (pos[a as usize], pos[b as usize]);
    let t = (z - pa[2]) / (pb[2] - pa[2]);
    [pa[0] + (pb[0] - pa[0]) * t, pa[1] + (pb[1] - pa[1]) * t]
}

fn key(a: u32, b: u32) -> Key {
    if a < b {
        (a, b)
    } else {
        (b, a)
    }
}

fn slice_layer(pos: &[[f64; 3]], idx: &[[u32; 3]], tris: &[u32], z: f64) -> (Vec<Contour>, usize) {
    struct Seg {
        from: Key,
        to: Key,
        a: P,
    }
    let mut segs: Vec<Seg> = Vec::with_capacity(tris.len());
    for &ti in tris {
        let t = idx[ti as usize];
        let above = [pos[t[0] as usize][2] >= z, pos[t[1] as usize][2] >= z, pos[t[2] as usize][2] >= z];
        let n_above = above.iter().filter(|&&a| a).count();
        if n_above == 0 || n_above == 3 {
            continue;
        }
        // the lone vertex is the one on its own side
        let lone = if n_above == 1 { above.iter().position(|&a| a).unwrap() } else { above.iter().position(|&a| !a).unwrap() };
        let l = t[lone];
        let nx = t[(lone + 1) % 3];
        let pv = t[(lone + 2) % 3];
        let (from, to) = if above[lone] { ((l, nx), (pv, l)) } else { ((pv, l), (l, nx)) };
        segs.push(Seg { from: key(from.0, from.1), to: key(to.0, to.1), a: edge_point(pos, from.0, from.1, z) });
    }
    // Non-manifold edges (bodies touching along an edge, common in OpenSCAD output) start
    // several segments at the same key, so keep every candidate.
    let mut start: HashMap<Key, Vec<usize>> = HashMap::with_capacity(segs.len());
    for (i, s) in segs.iter().enumerate() {
        start.entry(s.from).or_default().push(i);
    }
    let mut used = vec![false; segs.len()];
    let mut loops = Vec::new();
    let mut open_chains: Vec<Contour> = Vec::new();
    for s0 in 0..segs.len() {
        if used[s0] {
            continue;
        }
        let mut chain = Vec::new();
        let mut cur = s0;
        let closed = loop {
            used[cur] = true;
            chain.push(segs[cur].a);
            let cands = start.get(&segs[cur].to).map(|v| v.as_slice()).unwrap_or(&[]);
            let next = if cands.contains(&s0) && (chain.len() >= 3 || cands.iter().all(|&c| used[c])) {
                None
            } else {
                // prefer the candidate that turns least sharply away (keeps touching bodies apart)
                cands.iter().copied().filter(|&c| !used[c]).min_by(|&a, &b| dist(segs[a].a, segs[cur].a).total_cmp(&dist(segs[b].a, segs[cur].a)))
            };
            match next {
                None if cands.contains(&s0) => break true,
                Some(nxt) => cur = nxt,
                _ => {
                    // keep the end point of an open chain
                    let s = &segs[cur];
                    chain.push(edge_point(pos, s.to.0, s.to.1, z));
                    break false;
                }
            }
        };
        if closed {
            if chain.len() >= 3 {
                loops.push(chain);
            }
        } else {
            open_chains.push(chain);
        }
    }
    // a few open edges left in a mesh break a contour by a hair: those are joined, and only
    // the chains whose ends stay apart count as open
    let (closed, dropped) = close_open_chains(open_chains, 1.0);
    loops.extend(closed);
    (loops, dropped)
}

/// Join open polylines end-to-start when the gap is small; close a chain when its ends meet.
/// Returns the closed loops and how many chains were given up on.
fn close_open_chains(mut chains: Vec<Contour>, tol: f64) -> (Vec<Contour>, usize) {
    let mut out = Vec::new();
    let mut dropped = 0;
    while let Some(mut c) = chains.pop() {
        loop {
            let end = *c.last().unwrap();
            if c.len() >= 3 && dist(end, c[0]) <= tol {
                out.push(c);
                break;
            }
            let best = chains.iter().enumerate().map(|(i, o)| (i, dist(end, o[0]))).min_by(|a, b| a.1.total_cmp(&b.1));
            match best {
                Some((i, d)) if d <= tol => {
                    let o = chains.swap_remove(i);
                    c.extend(o);
                }
                _ => {
                    // give up on this chain; a stray segment or two is not a missing wall
                    if c.len() > 2 {
                        dropped += 1;
                    }
                    break;
                }
            }
        }
    }
    (out, dropped)
}

/// Simplify a closed contour so that it stays within `tol` of the original everywhere
/// (Douglas-Peucker). The bound is against the original contour, not against the points kept
/// so far, so a curve made of very short segments keeps its shape: dropping points one at a
/// time by their distance to the neighbours that are left lets the error add up without limit,
/// and turns a finely meshed bore into a square.
pub fn simplify_closed(c: &Contour, tol: f64) -> Contour {
    if c.len() <= 3 {
        return c.clone();
    }
    let mut pts: Vec<P> = Vec::with_capacity(c.len());
    for &p in c {
        if pts.last().is_none_or(|q| dist(*q, p) > 1e-6) {
            pts.push(p);
        }
    }
    while pts.len() > 1 && dist(pts[0], *pts.last().unwrap()) <= 1e-6 {
        pts.pop();
    }
    let n = pts.len();
    if n <= 3 {
        return pts;
    }
    // two anchors that are certainly on the outline: the leftmost point and the one farthest
    // from it; each half between them is simplified as an open line
    let a = (0..n).min_by(|&i, &j| pts[i][0].total_cmp(&pts[j][0]).then(pts[i][1].total_cmp(&pts[j][1]))).unwrap();
    let b = (0..n).max_by(|&i, &j| dist(pts[a], pts[i]).total_cmp(&dist(pts[a], pts[j]))).unwrap();
    if a == b {
        return pts;
    }
    let at = |i: usize| pts[i % n];
    let mut keep = vec![false; n];
    keep[a] = true;
    keep[b] = true;
    // index ranges run forward round the loop, the second one past its end
    let (lo, hi) = (a.min(b), a.max(b));
    let mut stack = vec![(lo, hi), (hi, lo + n)];
    while let Some((i, j)) = stack.pop() {
        if j <= i + 1 {
            continue;
        }
        let (p, q) = (at(i), at(j));
        let (mut far, mut far_d) = (i, -1.0);
        for k in i + 1..j {
            let d = dist_to_segment(at(k), p, q);
            if d > far_d {
                (far, far_d) = (k, d);
            }
        }
        if far_d >= tol {
            keep[far % n] = true;
            stack.push((i, far));
            stack.push((far, j));
        }
    }
    let out: Contour = (0..n).filter(|&i| keep[i]).map(|i| pts[i]).collect();
    if out.len() < 3 {
        // thinner than the tolerance all round: nothing to gain from simplifying it
        return pts;
    }
    out
}

fn dist_to_segment(p: P, a: P, b: P) -> f64 {
    let ab = [b[0] - a[0], b[1] - a[1]];
    let len2 = ab[0] * ab[0] + ab[1] * ab[1];
    if len2 < 1e-24 {
        return dist(a, p);
    }
    let t = (((p[0] - a[0]) * ab[0] + (p[1] - a[1]) * ab[1]) / len2).clamp(0.0, 1.0);
    dist(p, [a[0] + ab[0] * t, a[1] + ab[1] * t])
}

/// Whether simplifying changed a contour's area by more than its tolerance allows: more than
/// 2% and more than 0.02 mm². A sound simplification never does; this guards the outline that
/// walls are made from, so a hole can't shrink or vanish unnoticed.
fn distorted(raw: &Contour, simplified: &Contour) -> bool {
    let (a, b) = (poly::contour_area(raw), poly::contour_area(simplified));
    let lost = (a - b).abs();
    lost > 0.02 && lost > 0.02 * a.abs()
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;
    use only3d_geom::shapes;

    #[test]
    fn slices_a_box_with_a_hole() {
        let b = shapes::cuboid(Vec3::new(20.0, 20.0, 10.0)).unwrap();
        let stack = LayerStack::new(10.0, 0.2, 0.2);
        assert_eq!(stack.len(), 50);
        let (regions, open) = slice_mesh(&b, &stack.cut_planes());
        assert_eq!(open, 0);
        for r in &regions {
            assert!((poly::region_area(r) - 400.0).abs() < 1e-3);
        }
        // plane exactly through vertices (z = 0 / 10 boundaries) must not break
        let (r2, open2) = slice_mesh(&b, &[0.0, 10.0, 5.0]);
        assert_eq!(open2, 0);
        assert!((poly::region_area(&r2[2]) - 400.0).abs() < 1e-3);
    }

    #[test]
    fn slices_a_cylinder_tube() {
        let mut outer = shapes::cylinder(10.0, 10.0, 5.0, Some(64), Default::default(), Default::default()).unwrap();
        let mut inner = shapes::cylinder(5.0, 5.0, 5.0, Some(64), Default::default(), Default::default()).unwrap();
        inner.flip(); // inverted inner surface == hole
        outer.append(&inner);
        outer.weld(1e-5);
        let (regions, _) = slice_mesh(&outer, &[2.5]);
        let a = poly::region_area(&regions[0]);
        let expect = std::f64::consts::PI * (100.0 - 25.0);
        assert!((a - expect).abs() / expect < 0.01, "{a} vs {expect}");
        assert_eq!(regions[0].len(), 1);
        assert_eq!(regions[0][0].len(), 2);
    }

    fn tube(bore_segments: u32) -> Mesh {
        let mut outer = shapes::cylinder(20.0, 20.0, 40.0, Some(96), Default::default(), Default::default()).unwrap();
        let mut inner = shapes::cylinder(4.0, 4.0, 40.0, Some(bore_segments), Default::default(), Default::default()).unwrap();
        inner.flip();
        outer.append(&inner);
        outer
    }

    /// A bore meshed with very short segments (down to 0.0065 mm) used to be simplified into
    /// an octagon, a square, a slot and then nothing as the segments got shorter.
    #[test]
    fn finely_meshed_bore_stays_round() {
        let true_area = std::f64::consts::PI * 16.0;
        for n in [96, 480, 960, 1920, 3840] {
            let (regions, issues) = slice_mesh_checked(&tube(n), &[20.0]);
            assert_eq!(issues, SliceIssues::default(), "{n} segments");
            assert_eq!(regions[0].len(), 1, "{n} segments");
            assert_eq!(regions[0][0].len(), 2, "{n} segments: the bore is gone");
            let hole = &regions[0][0][1];
            let area = poly::contour_area(hole).abs();
            assert!((area - true_area).abs() < 0.07, "{n} segments: hole area {area} vs {true_area}");
            for p in hole {
                let r = (p[0] * p[0] + p[1] * p[1]).sqrt();
                assert!((r - 4.0).abs() < 1e-3, "{n} segments: bore point at radius {r}");
            }
            // simplified, not kept point for point
            assert!(hole.len() <= 200, "{n} segments: {} points", hole.len());
        }
    }

    #[test]
    fn simplify_stays_within_tolerance_of_the_original() {
        // a wavy ring of 20,000 points 0.003 mm apart
        let n = 20_000;
        let c: Contour = (0..n)
            .map(|i| {
                let a = i as f64 / n as f64 * std::f64::consts::TAU;
                let r = 10.0 + 0.5 * (a * 7.0).sin();
                [r * a.cos(), r * a.sin()]
            })
            .collect();
        let s = simplify_closed(&c, 0.005);
        assert!(s.len() < n / 20, "{} points left", s.len());
        for p in &c {
            let d = (0..s.len()).map(|i| dist_to_segment(*p, s[i], s[(i + 1) % s.len()])).fold(f64::INFINITY, f64::min);
            assert!(d < 0.005 + 1e-9, "point {p:?} is {d} mm from the simplified contour");
        }
        assert!((poly::contour_area(&c) - poly::contour_area(&s)).abs() < 0.005 * 70.0);
        // straight runs still collapse to their corners
        let mut sq: Contour = Vec::new();
        for (a, b) in [([0.0, 0.0], [10.0, 0.0]), ([10.0, 0.0], [10.0, 10.0]), ([10.0, 10.0], [0.0, 10.0]), ([0.0, 10.0], [0.0, 0.0])] {
            sq.extend((0..1000).map(|i| [a[0] + (b[0] - a[0]) * i as f64 / 1000.0, a[1] + (b[1] - a[1]) * i as f64 / 1000.0]));
        }
        assert_eq!(simplify_closed(&sq, 0.005).len(), 4);
    }

    #[test]
    fn a_contour_that_lost_area_is_flagged() {
        let ring: Contour = (0..64).map(|i| (i as f64 / 64.0 * std::f64::consts::TAU).sin_cos()).map(|(s, c)| [4.0 * c, 4.0 * s]).collect();
        let square: Contour = ring.iter().step_by(16).copied().collect();
        assert!(distorted(&ring, &square));
        assert!(!distorted(&ring, &simplify_closed(&ring, SIMPLIFY_TOL)));
        // a speck is not worth a warning
        let dot: Contour = ring.iter().map(|p| [p[0] * 0.01, p[1] * 0.01]).collect();
        assert!(!distorted(&dot, &dot.iter().step_by(16).copied().collect()));
    }
}
