//! Gyroid infill (Bambu Studio's and OrcaSlicer's `gyroid`): the surface
//! `sin x·cos y + sin y·cos z + sin z·cos x = 0`, cut at each layer's height. A layer's lines are
//! waves whose shape and direction change with z, so the layers lock together and the infill is
//! nearly as strong one way as another. Each line is solved in closed form, as a function of x
//! (or of y, at the heights where that is the well-posed way), then clipped to the area.

use std::f64::consts::{PI, TAU};

use crate::poly::{self, Region, P};

/// Scale between the density and the gyroid's period: Bambu Studio's `FillGyroid::DensityAdjust`.
/// The waves alone come out about a tenth short of the density; the joins along the walls
/// ([`crate::connect`]) make up the rest, as they do in Bambu Studio.
const DENSITY_ADJUST: f64 = 2.44;

/// The gyroid's lines at height `z` (mm) inside `area`, for lines `spacing` apart at full
/// density and a sparse density of `density` (0..1).
pub fn lines(area: &Region, z: f64, spacing: f64, density: f64) -> Vec<Vec<P>> {
    if area.is_empty() || density <= 0.0 || spacing <= 0.0 {
        return Vec::new();
    }
    // mm per radian of the gyroid's own coordinates
    let scale = spacing / (density.min(1.0) * DENSITY_ADJUST);
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for p in area.iter().flatten().flatten() {
        lo = [lo[0].min(p[0]), lo[1].min(p[1])];
        hi = [hi[0].max(p[0]), hi[1].max(p[1])];
    }
    if lo[0] > hi[0] {
        return Vec::new();
    }
    let (u0, u1) = (lo[0] / scale - PI, hi[0] / scale + PI);
    let (v0, v1) = (lo[1] / scale - PI, hi[1] / scale + PI);
    let zz = z / scale;
    let (s, c) = (zz.sin(), zz.cos());
    // about 0.3 mm between samples, and never coarser than π/10 of the wave
    let step = (0.3 / scale).min(PI / 10.0);
    let mut out: Vec<Vec<P>> = Vec::new();
    if s.abs() <= c.abs() {
        // y as a function of x: c·sin y + sin x·cos y = −s·cos x, i.e. r·sin(y + t) = −s·cos x
        // with t = atan(sin x / c) and r = c / cos t (|r| ≥ |s·cos x| while |s| ≤ |c|)
        let xs = samples(u0, u1, step);
        for k in ((v0 / TAU).floor() as i64 - 1)..=((v1 / TAU).ceil() as i64 + 1) {
            for branch in [false, true] {
                let line: Vec<P> = xs
                    .iter()
                    .map(|&x| {
                        let t = (x.sin() / c).atan();
                        let r = c / t.cos();
                        let a = (-s * x.cos() / r).clamp(-1.0, 1.0).asin();
                        let y = -t + if branch { PI - a } else { a } + TAU * k as f64;
                        [x * scale, y * scale]
                    })
                    .collect();
                out.push(line);
            }
        }
    } else {
        // x as a function of y: cos y·sin x + s·cos x = −c·sin y, i.e. r·cos(x − f) = −c·sin y
        // with f = atan(cos y / s) and r = s / cos f
        let ys = samples(v0, v1, step);
        for k in ((u0 / TAU).floor() as i64 - 1)..=((u1 / TAU).ceil() as i64 + 1) {
            for branch in [false, true] {
                let line: Vec<P> = ys
                    .iter()
                    .map(|&y| {
                        let f = (y.cos() / s).atan();
                        let r = s / f.cos();
                        let a = (-c * y.sin() / r).clamp(-1.0, 1.0).acos();
                        let x = f + if branch { -a } else { a } + TAU * k as f64;
                        [x * scale, y * scale]
                    })
                    .collect();
                out.push(line);
            }
        }
    }
    // keep the lines that cross the area, then their parts inside it
    out.retain(|l| l.iter().any(|p| p[0] >= lo[0] && p[0] <= hi[0] && p[1] >= lo[1] && p[1] <= hi[1]));
    poly::clip_lines_inside(&out, area).into_iter().filter(|l| length(l) >= spacing).map(|l| simplify(&l, 0.02)).collect()
}

/// Drop points that keep the line within `tol` mm of where it was (Douglas–Peucker).
fn simplify(l: &[P], tol: f64) -> Vec<P> {
    if l.len() < 3 {
        return l.to_vec();
    }
    let mut keep = vec![false; l.len()];
    keep[0] = true;
    keep[l.len() - 1] = true;
    let mut stack = vec![(0, l.len() - 1)];
    while let Some((a, b)) = stack.pop() {
        let (pa, pb) = (l[a], l[b]);
        let (dx, dy) = (pb[0] - pa[0], pb[1] - pa[1]);
        let len = (dx * dx + dy * dy).sqrt().max(1e-12);
        let (mut far, mut at) = (0.0, a);
        for (i, p) in l.iter().enumerate().take(b).skip(a + 1) {
            let d = ((p[0] - pa[0]) * dy - (p[1] - pa[1]) * dx).abs() / len;
            if d > far {
                (far, at) = (d, i);
            }
        }
        if far > tol {
            keep[at] = true;
            stack.push((a, at));
            stack.push((at, b));
        }
    }
    l.iter().zip(keep).filter(|(_, k)| *k).map(|(p, _)| *p).collect()
}

fn samples(a: f64, b: f64, step: f64) -> Vec<f64> {
    let n = ((b - a) / step).ceil().max(1.0) as usize;
    (0..=n).map(|i| a + (b - a) * i as f64 / n as f64).collect()
}

fn length(l: &[P]) -> f64 {
    l.windows(2).map(|w| poly::dist(w[0], w[1])).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(a: f64) -> Region {
        vec![vec![vec![[0.0, 0.0], [a, 0.0], [a, a], [0.0, a]]]]
    }

    fn g(p: P, scale: f64, z: f64) -> f64 {
        let (x, y, z) = (p[0] / scale, p[1] / scale, z / scale);
        x.sin() * y.cos() + y.sin() * z.cos() + z.sin() * x.cos()
    }

    /// Every point lies on the gyroid, inside the area, at heights where either way of solving it
    /// is used, and the line length tracks the density.
    #[test]
    fn lines_lie_on_the_gyroid_inside_the_area() {
        let area = square(40.0);
        let (spacing, density) = (0.42, 0.15);
        let scale = spacing / (density * DENSITY_ADJUST);
        let mut lens = Vec::new();
        for z in [0.2, 0.9, 1.7, 2.6, 3.3, 4.1] {
            let ls = lines(&area, z, spacing, density);
            assert!(!ls.is_empty(), "z {z}");
            for l in &ls {
                for p in l {
                    assert!(p[0] > -1e-6 && p[0] < 40.0 + 1e-6 && p[1] > -1e-6 && p[1] < 40.0 + 1e-6, "{p:?}");
                }
                // interior points (not the clipped ends) are on the surface
                for p in &l[1..l.len().saturating_sub(1)] {
                    assert!(g(*p, scale, z).abs() < 1e-6, "z {z}: G = {}", g(*p, scale, z));
                }
            }
            lens.push(ls.iter().map(|l| length(l)).sum::<f64>());
        }
        // the extruded share of the area is near the density at every height
        for len in &lens {
            let share = len * spacing / 1600.0;
            assert!(share > density * 0.8 && share < density * 1.6, "share {share}");
        }
        // denser asks for more line
        let dense: f64 = lines(&area, 1.0, spacing, 0.3).iter().map(|l| length(l)).sum();
        let sparse: f64 = lines(&area, 1.0, spacing, 0.15).iter().map(|l| length(l)).sum();
        assert!(dense > sparse * 1.7, "{dense} vs {sparse}");
    }

    #[test]
    fn nothing_for_no_area_or_no_density() {
        assert!(lines(&Vec::new(), 1.0, 0.42, 0.15).is_empty());
        assert!(lines(&square(10.0), 1.0, 0.42, 0.0).is_empty());
    }
}
