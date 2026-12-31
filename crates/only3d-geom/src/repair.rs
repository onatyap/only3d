//! Repair downloaded meshes so they slice and combine: weld near-duplicate vertices, drop
//! degenerate and duplicate faces, stitch faces that meet mid-edge, turn every face of a piece
//! the same way (outward), and close small holes with fans. What can't be fixed safely (edges shared by three or more faces) is
//! reported, not guessed at.

use std::collections::{HashMap, HashSet, VecDeque};

use glam::Vec3;
use serde::Serialize;

use crate::Mesh;

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct RepairReport {
    pub vertices_merged: usize,
    pub faces_removed: usize,
    /// Open edges cut at the vertices lying on them, so the faces on both sides share edges.
    pub edges_split: usize,
    pub faces_flipped: usize,
    pub holes_filled: usize,
    /// Holes left open (too large or not a clean loop).
    pub holes_left: usize,
    pub watertight: bool,
}

impl RepairReport {
    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        if self.vertices_merged > 0 {
            parts.push(format!("merged {} duplicate vertices", self.vertices_merged));
        }
        if self.faces_removed > 0 {
            parts.push(format!("removed {} degenerate or duplicate faces", self.faces_removed));
        }
        if self.edges_split > 0 {
            parts.push(format!("stitched {} edge(s) where faces met mid-edge", self.edges_split));
        }
        if self.faces_flipped > 0 {
            parts.push(format!("turned {} faces outward", self.faces_flipped));
        }
        if self.holes_filled > 0 {
            parts.push(format!("closed {} hole(s)", self.holes_filled));
        }
        if self.holes_left > 0 {
            parts.push(format!("{} hole(s) too big to close safely", self.holes_left));
        }
        let what = if parts.is_empty() { "nothing to fix".to_string() } else { parts.join(", ") };
        format!("{what}; {}", if self.watertight { "now watertight" } else { "still not watertight" })
    }
}

/// Repair in place. Holes with more than `max_hole_edges` edges are left open.
pub fn repair(m: &mut Mesh, max_hole_edges: usize) -> RepairReport {
    let mut rep = RepairReport::default();
    // 1. weld and drop degenerate / duplicate faces
    let before_v = m.positions.len();
    m.weld(1e-4);
    let before_f = m.indices.len();
    m.remove_degenerate();
    let mut seen = HashSet::new();
    m.indices.retain(|t| {
        let mut k = *t;
        k.sort_unstable();
        seen.insert(k)
    });
    m.compact();
    rep.vertices_merged = before_v.saturating_sub(m.positions.len());
    rep.faces_removed = before_f - m.indices.len();

    // 1b. faces that meet mid-edge: cut the long edge at the vertices on it, or every such
    // seam stays open and the hole filler chains the seams into loops that are not holes
    rep.edges_split = split_mid_edge(m, SEAM_TOL);

    // 2. orient: walk each piece face by face; a shared edge must run opposite ways
    let mut flipped = vec![false; m.indices.len()];
    orient(m, &mut flipped);

    // 3. close holes: boundary edges chained into loops, each filled with a fan to its centre
    let n_before_fill = m.indices.len();
    let mut boundary: HashMap<u32, Vec<u32>> = HashMap::new(); // from → to (the hole runs the other way)
    let mut counts: HashMap<(u32, u32), usize> = HashMap::new();
    for t in &m.indices {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            *counts.entry((a.min(b), a.max(b))).or_default() += 1;
        }
    }
    for t in &m.indices {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            if counts[&(a.min(b), a.max(b))] == 1 {
                // the face uses a→b, so the hole's rim, seen from outside, runs b→a
                boundary.entry(b).or_default().push(a);
            }
        }
    }
    let mut used: HashSet<(u32, u32)> = HashSet::new();
    let starts: Vec<u32> = boundary.keys().copied().collect();
    for s0 in starts {
        let Some(nexts) = boundary.get(&s0).cloned() else { continue };
        for first in nexts {
            if used.contains(&(s0, first)) {
                continue;
            }
            // follow the rim until it comes back to s0. Rims that touch at a vertex are one
            // tangle to this walk, so a vertex met twice closes a loop of its own: filled as
            // one fan, the tangle would put four faces on the edge from that vertex to the centre
            let mut lp = vec![s0];
            let mut at: HashMap<u32, usize> = HashMap::from([(s0, 0)]);
            let mut loops: Vec<Vec<u32>> = Vec::new();
            let mut cur = first;
            used.insert((s0, first));
            let mut ok = true;
            loop {
                if let Some(&i) = at.get(&cur) {
                    for v in &lp[i + 1..] {
                        at.remove(v);
                    }
                    loops.push(lp.split_off(i));
                    if i == 0 {
                        break;
                    }
                }
                at.insert(cur, lp.len());
                lp.push(cur);
                if lp.len() > max_hole_edges.max(3) * 4 {
                    ok = false;
                    break;
                }
                let next = boundary.get(&cur).and_then(|cands| cands.iter().copied().find(|c| !used.contains(&(cur, *c))));
                let Some(nx) = next else {
                    ok = false;
                    break;
                };
                used.insert((cur, nx));
                cur = nx;
            }
            if !ok {
                rep.holes_left += 1;
            }
            for lp in loops {
                if lp.len() < 3 || lp.len() > max_hole_edges {
                    rep.holes_left += 1;
                    continue;
                }
                if lp.len() == 3 {
                    m.indices.push([lp[0], lp[1], lp[2]]);
                } else {
                    let c = lp.iter().map(|&i| m.positions[i as usize]).sum::<Vec3>() / lp.len() as f32;
                    let ci = m.positions.len() as u32;
                    m.positions.push(c);
                    for k in 0..lp.len() {
                        let (a, b) = (lp[k], lp[(k + 1) % lp.len()]);
                        m.indices.push([a, b, ci]);
                    }
                }
                rep.holes_filled += 1;
            }
        }
    }
    // 4. the pieces the fills joined up may still disagree with each other
    if rep.holes_filled > 0 {
        flipped.resize(m.indices.len(), false);
        orient(m, &mut flipped);
    }
    rep.faces_flipped = flipped.iter().take(n_before_fill).filter(|&&f| f).count();
    rep.watertight = m.analyze().watertight;
    rep
}

/// Turn the faces of each piece the same way, toggling `flipped` for every face turned. A
/// closed piece ends up pointing outward. An open piece has no inside to measure, so it keeps
/// the way most of its faces already pointed.
fn orient(m: &mut Mesh, flipped: &mut [bool]) {
    let mut by_edge: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
    for (fi, t) in m.indices.iter().enumerate() {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            by_edge.entry((a.min(b), a.max(b))).or_default().push(fi);
        }
    }
    let has_dir = |t: &[u32; 3], a: u32, b: u32| (0..3).any(|k| t[k] == a && t[(k + 1) % 3] == b);
    let n = m.indices.len();
    let mut done = vec![false; n];
    for start in 0..n {
        if done[start] {
            continue;
        }
        done[start] = true;
        let mut piece = vec![start];
        let mut turned = 0;
        let mut closed = true;
        let mut q = VecDeque::from([start]);
        while let Some(f) = q.pop_front() {
            let t = m.indices[f];
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                let nb = &by_edge[&(a.min(b), a.max(b))];
                if nb.len() != 2 {
                    closed = false;
                    continue; // boundary or non-manifold: don't propagate across it
                }
                for &g in nb {
                    if g == f || done[g] {
                        continue;
                    }
                    // g must traverse a→b the other way (b→a)
                    if has_dir(&m.indices[g], a, b) {
                        m.indices[g].swap(1, 2);
                        flipped[g] = !flipped[g];
                        turned += 1;
                    }
                    done[g] = true;
                    piece.push(g);
                    q.push_back(g);
                }
            }
        }
        let inside_out = if closed {
            let vol: f64 = piece
                .iter()
                .map(|&f| {
                    let [a, b, c] = m.indices[f].map(|i| m.positions[i as usize].as_dvec3());
                    a.dot(b.cross(c)) / 6.0
                })
                .sum();
            vol < 0.0
        } else {
            turned * 2 > piece.len()
        };
        if inside_out {
            for &f in &piece {
                m.indices[f].swap(1, 2);
                flipped[f] = !flipped[f];
            }
        }
    }
}

/// How far (mm) a vertex may sit from an open edge and still count as lying on it.
const SEAM_TOL: f32 = 1e-3;

/// Cut open edges at the open-edge vertices lying on them. A file exported patch by patch has
/// faces of one patch ending in the middle of an edge of the next: nothing is missing there, but
/// the long edge and the short ones along it share no vertices, so all of them read as open.
/// Each face with such an edge becomes a fan from its far corner. Returns how many edges were cut.
fn split_mid_edge(m: &mut Mesh, tol: f32) -> usize {
    let mut split = 0;
    // a face can have vertices on all three edges; each pass cuts one edge per face
    for _ in 0..8 {
        let mut counts: HashMap<(u32, u32), u32> = HashMap::with_capacity(m.indices.len() * 3 / 2);
        for t in &m.indices {
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                *counts.entry((a.min(b), a.max(b))).or_default() += 1;
            }
        }
        let open: Vec<(u32, u32)> = counts.iter().filter(|(_, &n)| n == 1).map(|(&e, _)| e).collect();
        if open.is_empty() {
            break;
        }
        // open-edge vertices in a grid about as fine as the open edges are long
        let pos = &m.positions;
        let mean = open.iter().map(|&(a, b)| pos[a as usize].distance(pos[b as usize]) as f64).sum::<f64>() / open.len() as f64;
        let cell = mean.max(tol as f64 * 8.0);
        let key = |p: glam::DVec3| ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64, (p.z / cell).floor() as i64);
        let mut grid: HashMap<(i64, i64, i64), Vec<u32>> = HashMap::new();
        let mut rim: HashSet<u32> = HashSet::new();
        for &(a, b) in &open {
            for v in [a, b] {
                if rim.insert(v) {
                    grid.entry(key(pos[v as usize].as_dvec3())).or_default().push(v);
                }
            }
        }
        // the vertices strictly inside a→b, in order along it
        let on_edge = |a: u32, b: u32, c: u32| -> Vec<u32> {
            let (pa, pb) = (pos[a as usize].as_dvec3(), pos[b as usize].as_dvec3());
            let d = pb - pa;
            let len = d.length();
            if len <= tol as f64 * 2.0 {
                return Vec::new();
            }
            let steps = (len / cell).ceil() as usize;
            let mut cand: Vec<u32> = Vec::new();
            let mut last = None;
            for s in 0..=steps {
                let k = key(pa + d * (s as f64 / steps as f64));
                if last == Some(k) {
                    continue;
                }
                last = Some(k);
                for (dx, dy, dz) in (-1..=1).flat_map(|x| (-1..=1).flat_map(move |y| (-1..=1).map(move |z| (x, y, z)))) {
                    if let Some(vs) = grid.get(&(k.0 + dx, k.1 + dy, k.2 + dz)) {
                        cand.extend(vs.iter().copied().filter(|&v| v != a && v != b && v != c));
                    }
                }
            }
            cand.sort_unstable();
            cand.dedup();
            let mut hits: Vec<(f64, u32)> = cand
                .into_iter()
                .filter_map(|v| {
                    let p = pos[v as usize].as_dvec3();
                    let along = (p - pa).dot(d) / len;
                    let off = (p - pa - d * (along / len)).length();
                    (along > tol as f64 && len - along > tol as f64 && off <= tol as f64).then_some((along, v))
                })
                .collect();
            hits.sort_by(|x, y| x.0.total_cmp(&y.0));
            hits.into_iter().map(|h| h.1).collect()
        };
        let mut cuts: Vec<(usize, usize, Vec<u32>)> = Vec::new();
        for (fi, t) in m.indices.iter().enumerate() {
            for k in 0..3 {
                let (a, b, c) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
                if counts[&(a.min(b), a.max(b))] != 1 {
                    continue;
                }
                let mid = on_edge(a, b, c);
                if !mid.is_empty() {
                    cuts.push((fi, k, mid));
                    break;
                }
            }
        }
        if cuts.is_empty() {
            break;
        }
        split += cuts.len();
        for (fi, k, mid) in cuts {
            let t = m.indices[fi];
            let (a, b, c) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
            let chain: Vec<u32> = std::iter::once(a).chain(mid).chain(std::iter::once(b)).collect();
            m.indices[fi] = [chain[0], chain[1], c];
            for w in chain[1..].windows(2) {
                m.indices.push([w[0], w[1], c]);
            }
        }
    }
    split
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shapes;

    #[test]
    fn closes_holes_and_turns_faces_outward() {
        let mut cube = shapes::cuboid(Vec3::new(10.0, 10.0, 10.0)).unwrap();
        let good = cube.analyze().volume_mm3;
        // break it: drop the two triangles of one face, flip one more, add a duplicate
        let top: Vec<usize> = (0..cube.indices.len()).filter(|&i| cube.triangle(i).iter().all(|p| p.z > 9.99)).collect();
        assert_eq!(top.len(), 2);
        for &i in top.iter().rev() {
            cube.indices.remove(i);
        }
        cube.indices[0].swap(1, 2);
        let dup = cube.indices[3];
        cube.indices.push(dup);
        let r = cube.analyze();
        assert!(!r.watertight);
        let rep = repair(&mut cube, 200);
        assert!(rep.watertight, "{rep:?}");
        assert_eq!(rep.holes_filled, 1);
        assert_eq!(rep.faces_removed, 1);
        assert!(rep.faces_flipped >= 1);
        let after = cube.analyze();
        assert!(after.watertight && !after.inverted);
        assert!((after.volume_mm3 - good).abs() < 1.0, "{} vs {good}", after.volume_mm3);
        assert!(rep.summary().contains("now watertight"));
        // an inside-out mesh comes back right side out
        let mut inv = shapes::cuboid(Vec3::new(5.0, 5.0, 5.0)).unwrap();
        inv.flip();
        repair(&mut inv, 200);
        assert!(!inv.analyze().inverted && inv.volume() > 0.0);
    }

    /// Cut some faces in four at their edge midpoints and leave their neighbours whole, so
    /// faces meet mid-edge the way they do in files exported patch by patch.
    fn with_mid_edge_seams(m: &Mesh, pick: impl Fn(usize) -> bool) -> Mesh {
        let mut soup = Vec::new();
        for (i, [a, b, c]) in m.triangles().enumerate() {
            if pick(i) {
                let (ab, bc, ca) = ((a + b) / 2.0, (b + c) / 2.0, (c + a) / 2.0);
                soup.extend([[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]);
            } else {
                soup.push([a, b, c]);
            }
        }
        Mesh::from_soup(&soup)
    }

    #[test]
    fn faces_that_meet_mid_edge_are_stitched() {
        use crate::shapes::EdgeFinish;
        let cone = shapes::cylinder(30.0, 8.0, 40.0, Some(96), EdgeFinish::Sharp, EdgeFinish::Sharp).unwrap();
        let ball = shapes::sphere(20.0, Some(64)).unwrap();
        let slab = shapes::cuboid(Vec3::new(40.0, 30.0, 5.0)).unwrap();
        for (what, good) in [("cone", cone), ("ball", ball), ("slab", slab)] {
            let picks: [(&str, Box<dyn Fn(usize) -> bool>); 3] =
                [("thirds", Box::new(|i| i % 3 == 0)), ("scattered", Box::new(|i| (i * 2654435761) % 7 < 3)), ("half", Box::new(|i| i % 2 == 0))];
            for (how, pick) in picks {
                let mut m = with_mid_edge_seams(&good, pick);
                let before = m.analyze();
                assert!(before.boundary_edges > 0, "{what} {how}: the seams should be open");
                let rep = repair(&mut m, 400);
                let after = m.analyze();
                assert!(rep.watertight, "{what} {how}: {rep:?} {after:?}");
                assert!(rep.edges_split > 0 && rep.holes_filled == 0 && rep.holes_left == 0, "{what} {how}: {rep:?}");
                assert_eq!(after.degenerate_triangles, 0, "{what} {how}");
                let want = good.analyze();
                assert!((after.volume_mm3 - want.volume_mm3).abs() < 1e-3 * want.volume_mm3, "{what} {how}: {} vs {}", after.volume_mm3, want.volume_mm3);
                assert!((after.area_mm2 - want.area_mm2).abs() < 1e-3 * want.area_mm2, "{what} {how}");
                assert!(rep.summary().contains("mid-edge"), "{}", rep.summary());
            }
        }
    }

    /// Where the finer patch follows a curve, its mid-edge vertices sit off the coarse edge and
    /// the seam is a real sliver. Slivers touch at their ends, so the rims form one tangle.
    #[test]
    fn slivers_along_a_seam_are_closed_one_by_one() {
        let good = shapes::sphere(20.0, Some(64)).unwrap();
        for bulge in [1.0002f32, 1.0005] {
            let mut m = with_mid_edge_seams(&good, |i| (i * 2654435761) % 7 < 3);
            // the vertices added by the cut move out onto the sphere, like a finer tessellation
            let centre = good.bounds().center();
            for p in &mut m.positions {
                if (*p - centre).length() < 19.99 {
                    *p = centre + (*p - centre).normalize() * 20.0 * bulge;
                }
            }
            let before = m.analyze();
            assert!(before.boundary_edges > 1000, "{before:?}");
            let rep = repair(&mut m, 400);
            let after = m.analyze();
            assert!(rep.watertight && rep.holes_left == 0, "{rep:?} {after:?}");
            assert_eq!(after.non_manifold_edges, 0);
            assert!((after.volume_mm3 - good.volume()).abs() < 0.01 * good.volume(), "{} vs {}", after.volume_mm3, good.volume());
            assert!((after.area_mm2 - good.area()).abs() < 0.03 * good.area(), "{} vs {}", after.area_mm2, good.area());
        }
    }
}
