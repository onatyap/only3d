//! Hilbert curve infill (Bambu Studio's `hilbertcurve`): one space-filling curve of right-angle
//! turns on a square grid, the same on every layer, clipped to the area. The grid's cell is the
//! line spacing over the density, so the curve lays the same length of line as straight infill
//! of that density. Printed with no top layers it is a maze-like texture (moss, short grass).

use crate::poly::{self, Region, P};

/// Cell (x, y) of step `d` along the Hilbert curve that fills a square of `side` cells
/// (`side` a power of two).
fn d2xy(side: u64, d: u64) -> (u64, u64) {
    let (mut x, mut y, mut t) = (0u64, 0u64, d);
    let mut s = 1;
    while s < side {
        let rx = 1 & (t / 2);
        let ry = 1 & (t ^ rx);
        if ry == 0 {
            if rx == 1 {
                x = s - 1 - x;
                y = s - 1 - y;
            }
            std::mem::swap(&mut x, &mut y);
        }
        x += s * rx;
        y += s * ry;
        t /= 4;
        s *= 2;
    }
    (x, y)
}

/// The curve's lines inside `area`, for lines `spacing` apart at full density and a sparse
/// density of `density` (0..1).
pub fn lines(area: &Region, spacing: f64, density: f64) -> Vec<Vec<P>> {
    if area.is_empty() || density <= 0.0 || spacing <= 0.0 {
        return Vec::new();
    }
    let cell = spacing / density.min(1.0);
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for p in area.iter().flatten().flatten() {
        lo = [lo[0].min(p[0]), lo[1].min(p[1])];
        hi = [hi[0].max(p[0]), hi[1].max(p[1])];
    }
    if lo[0] > hi[0] {
        return Vec::new();
    }
    // the grid sits on whole cells of the plate, so the curve does not shift with the outline
    let (i0, j0) = ((lo[0] / cell).floor() - 1.0, (lo[1] / cell).floor() - 1.0);
    let need = (((hi[0] / cell).ceil() - i0).max((hi[1] / cell).ceil() - j0) + 2.0) as u64;
    let side = need.next_power_of_two().clamp(2, 4096);
    let at = |d: u64| -> P {
        let (x, y) = d2xy(side, d);
        [(i0 + x as f64 + 0.5) * cell, (j0 + y as f64 + 0.5) * cell]
    };
    // the curve fills the whole square: keep the runs that pass near the area
    let near = |p: P| p[0] >= lo[0] - cell && p[0] <= hi[0] + cell && p[1] >= lo[1] - cell && p[1] <= hi[1] + cell;
    let mut runs: Vec<Vec<P>> = Vec::new();
    let mut run: Vec<P> = Vec::new();
    for d in 0..side * side {
        let p = at(d);
        if near(p) {
            // straight runs need only their ends
            let k = run.len();
            if k >= 2 && ((run[k - 2][0] == run[k - 1][0] && run[k - 1][0] == p[0]) || (run[k - 2][1] == run[k - 1][1] && run[k - 1][1] == p[1])) {
                run[k - 1] = p;
            } else {
                run.push(p);
            }
        } else if !run.is_empty() {
            runs.push(std::mem::take(&mut run));
        }
    }
    if !run.is_empty() {
        runs.push(run);
    }
    runs.retain(|r| r.len() >= 2);
    poly::clip_lines_inside(&runs, area).into_iter().filter(|l| l.len() >= 2 && l.windows(2).map(|w| poly::dist(w[0], w[1])).sum::<f64>() >= spacing).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(a: f64) -> Region {
        vec![vec![vec![[0.0, 0.0], [a, 0.0], [a, a], [0.0, a]]]]
    }

    /// The curve visits every cell of its square once, a step at a time.
    #[test]
    fn the_curve_steps_through_every_cell() {
        let side = 16;
        let mut seen = std::collections::HashSet::new();
        let mut last = d2xy(side, 0);
        seen.insert(last);
        for d in 1..side * side {
            let p = d2xy(side, d);
            assert_eq!(p.0.abs_diff(last.0) + p.1.abs_diff(last.1), 1, "step {d}");
            assert!(seen.insert(p), "cell {p:?} twice");
            last = p;
        }
        assert_eq!(seen.len() as u64, side * side);
    }

    /// Lines stay inside the area, run along the axes, and their length follows the density.
    #[test]
    fn lines_fill_the_area_at_the_density() {
        let area = square(40.0);
        let spacing = 0.45;
        for density in [0.2, 0.4, 0.6] {
            let ls = lines(&area, spacing, density);
            assert!(!ls.is_empty());
            let mut len = 0.0;
            for l in &ls {
                for w in l.windows(2) {
                    assert!((w[0][0] - w[1][0]).abs() < 1e-6 || (w[0][1] - w[1][1]).abs() < 1e-6, "axis-aligned: {w:?}");
                    len += poly::dist(w[0], w[1]);
                }
                for p in l {
                    assert!(p[0] > -1e-6 && p[0] < 40.0 + 1e-6 && p[1] > -1e-6 && p[1] < 40.0 + 1e-6, "{p:?}");
                }
            }
            let share = len * spacing / 1600.0;
            assert!(share > density * 0.85 && share < density * 1.1, "density {density}: share {share}");
        }
        assert!(lines(&area, spacing, 0.0).is_empty());
        assert!(lines(&Vec::new(), spacing, 0.5).is_empty());
    }
}
