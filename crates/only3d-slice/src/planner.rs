//! Layer regions → ordered toolpaths (walls, infill, surfaces, brim).

use rayon::prelude::*;
use serde::Serialize;

use crate::poly::{self, dist, Contour, Region, Shape, P};
use crate::{arachne, connect, gyroid, hilbert, lightning};
use crate::settings::{FuzzySkin, InfillPattern, SeamPosition, SliceSettings, SupportType, WallGenerator, WallOrder};
use crate::slicer::LayerStack;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Feature {
    Brim,
    InnerWall,
    OuterWall,
    SparseInfill,
    SolidInfill,
    Bridge,
    BottomSurface,
    TopSurface,
    Ironing,
    Support,
    SupportInterface,
    PrimeTower,
}

impl Feature {
    /// Name Bambu Studio writes in `; FEATURE:` comments.
    pub fn bambu_name(self) -> &'static str {
        match self {
            Feature::Brim => "Brim",
            Feature::InnerWall => "Inner wall",
            Feature::OuterWall => "Outer wall",
            Feature::SparseInfill => "Sparse infill",
            Feature::SolidInfill => "Internal solid infill",
            Feature::Bridge => "Bridge",
            Feature::BottomSurface => "Bottom surface",
            Feature::TopSurface => "Top surface",
            Feature::Ironing => "Ironing",
            Feature::Support => "Support",
            Feature::SupportInterface => "Support interface",
            Feature::PrimeTower => "Prime tower",
        }
    }

    pub const ALL: [Feature; 12] = [
        Feature::Brim,
        Feature::InnerWall,
        Feature::OuterWall,
        Feature::SparseInfill,
        Feature::SolidInfill,
        Feature::Bridge,
        Feature::BottomSurface,
        Feature::TopSurface,
        Feature::Ironing,
        Feature::Support,
        Feature::SupportInterface,
        Feature::PrimeTower,
    ];

    /// Display colour used by previews (close to Bambu's palette).
    pub fn color(self) -> [u8; 3] {
        match self {
            Feature::Brim => [0, 140, 120],
            Feature::InnerWall => [255, 200, 60],
            Feature::OuterWall => [255, 120, 30],
            Feature::SparseInfill => [180, 40, 40],
            Feature::SolidInfill => [160, 60, 200],
            Feature::Bridge => [70, 120, 200],
            Feature::BottomSurface => [110, 170, 110],
            Feature::TopSurface => [230, 60, 60],
            Feature::Ironing => [255, 160, 160],
            Feature::Support => [120, 200, 120],
            Feature::SupportInterface => [60, 160, 80],
            Feature::PrimeTower => [140, 140, 150],
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Path {
    pub feature: Feature,
    pub pts: Vec<P>,
    pub closed: bool,
    pub width: f64,
    /// Flow multiplier on top of the filament flow ratio.
    pub flow: f64,
    /// Target speed (mm/s), already capped by the volumetric limit.
    pub speed: f64,
    /// Index into the job's objects.
    pub object: usize,
    /// A width per point, for lines whose width varies along them (Arachne walls); empty means
    /// `width` throughout.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub widths: Vec<f64>,
    /// A speed limit per point (mm/s), where the line slows down along its way (walls over an
    /// overhang): a segment runs at the lower of its ends' limits and of `speed`. Empty means
    /// `speed` throughout.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub limits: Vec<f64>,
}

impl Path {
    pub fn length(&self) -> f64 {
        let mut l: f64 = self.pts.windows(2).map(|w| dist(w[0], w[1])).sum();
        if self.closed && self.pts.len() > 1 {
            l += dist(*self.pts.last().unwrap(), self.pts[0]);
        }
        l
    }
    /// The speed of the segment that ends at point `i` (point `len` is the start of a closed
    /// path again).
    pub fn segment_speed(&self, i: usize) -> f64 {
        if self.limits.len() != self.pts.len() || i == 0 {
            return self.speed;
        }
        self.speed.min(self.limits[i - 1]).min(self.limits[i % self.limits.len()])
    }
    pub fn start(&self) -> P {
        self.pts[0]
    }
    pub fn end(&self) -> P {
        if self.closed {
            self.pts[0]
        } else {
            *self.pts.last().unwrap()
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct LayerPlan {
    pub index: usize,
    pub z: f64,
    pub height: f64,
    pub paths: Vec<Path>,
    /// With `avoid_crossing_walls`: for path `i`, the points the nozzle passes on its way to the
    /// path's start (a detour along a wall). Empty when every travel of the layer is straight.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub travels: Vec<Vec<P>>,
    /// Objects that have material on this layer.
    pub objects: Vec<usize>,
}

/// Per-object input to the planner.
pub struct PlannerObject<'a> {
    pub regions: &'a [Region],
    pub settings: &'a SliceSettings,
    /// For a body of a multi-part object: the whole object's regions per layer, so a surface
    /// covered by another body (another colour) is not a top or bottom skin. None = `regions`.
    pub cover: Option<&'a [Region]>,
    /// Plan supports for this object (only the first body of a multi-part object does, under
    /// the whole object).
    pub support: bool,
    /// The object index the supports' roofs print as, when they print in another filament.
    pub interface_object: Option<usize>,
    /// Height ranges with settings of their own: (from z, up to z, settings). A layer whose
    /// middle lies in a range prints with that range's settings.
    pub ranges: &'a [(f64, f64, SliceSettings)],
}

impl<'a> PlannerObject<'a> {
    /// The settings layer `l` prints with: its height range's, else the object's.
    pub fn at(&self, stack: &LayerStack, l: usize) -> &'a SliceSettings {
        if self.ranges.is_empty() {
            return self.settings;
        }
        let mid = stack.tops[l] - stack.heights[l] / 2.0;
        self.ranges.iter().find(|r| mid >= r.0 && mid < r.1).map_or(self.settings, |r| &r.2)
    }
}

/// What fills an island's inside on one layer.
#[derive(Default)]
struct Fill {
    top: Region,
    bottom: Region,
    internal_solid: Region,
    /// The band behind a slope (`ensure_vertical_shell_thickness`), filled with loops along it.
    slope: Region,
    sparse: Region,
}

/// Z gap layers above the supports: none when their roof prints in another filament.
pub(crate) fn top_gap(s: &SliceSettings) -> usize {
    if s.support_interface_filament > 0 { 0 } else { s.support_z_gap_layers as usize }
}

struct Island {
    object: usize,
    /// Wall levels in print order (with inner walls first: the innermost level, …, the outer
    /// wall). The pieces of a level are visited nearest-first when the layer is ordered.
    walls: Vec<Vec<Path>>,
    infill_area: Region,
}

/// A sparse infill line end that has no neighbour to join gets a hook this many line widths long
/// along the wall (Bambu Studio's `sparse_infill_anchor`, 400%).
const SPARSE_ANCHOR: f64 = 4.0;
/// Sparse infill line ends are joined along the wall when the way between them is shorter than
/// this (Bambu Studio's `sparse_infill_anchor_max`, 20 mm).
const SPARSE_ANCHOR_MAX: f64 = 20.0;

/// Infill areas narrower than (1 - this) solid-line spacings are dropped (PrusaSlicer's value).
const INSET_OVERLAP_TOLERANCE: f64 = 0.4;

fn cap_speed(s: &SliceSettings, v: f64, w: f64, h: f64) -> f64 {
    let a = SliceSettings::bead_area(w, h);
    v.min(s.max_volumetric_speed / a).max(1.0)
}

/// Rotate a closed contour so it starts at index `i`.
fn rotate_to(c: &Contour, i: usize) -> Contour {
    let mut v = c[i..].to_vec();
    v.extend_from_slice(&c[..i]);
    v
}

fn seam_index(c: &Contour, seam: SeamPosition, near: P) -> usize {
    match seam {
        SeamPosition::Nearest => (0..c.len()).min_by(|&a, &b| dist(c[a], near).total_cmp(&dist(c[b], near))).unwrap_or(0),
        SeamPosition::Rear => {
            let ymax = c.iter().map(|p| p[1]).fold(f64::NEG_INFINITY, f64::max);
            // among rear-most points (within 0.5 mm), prefer the sharpest corner (hides the seam)
            let n = c.len();
            (0..n)
                .filter(|&i| c[i][1] >= ymax - 0.5)
                .max_by(|&a, &b| {
                    let sharp = |i: usize| {
                        let (p, q, r) = (c[(i + n - 1) % n], c[i], c[(i + 1) % n]);
                        let (u, v) = ([q[0] - p[0], q[1] - p[1]], [r[0] - q[0], r[1] - q[1]]);
                        let lu = (u[0] * u[0] + u[1] * u[1]).sqrt().max(1e-9);
                        let lv = (v[0] * v[0] + v[1] * v[1]).sqrt().max(1e-9);
                        1.0 - (u[0] * v[0] + u[1] * v[1]) / (lu * lv)
                    };
                    sharp(a).total_cmp(&sharp(b)).then(c[a][1].total_cmp(&c[b][1]))
                })
                .unwrap_or(0)
        }
    }
}

/// Small deterministic generator (SplitMix64), so the same plate slices to the same G-code.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Rng(seed ^ 0x9E37_79B9_7F4A_7C15)
    }
    /// Uniform in [0, 1).
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Bambu Studio's `should_fuzzify`: which wall loops get fuzzy skin.
fn should_fuzzify(s: &SliceSettings, layer: usize, loop_index: u32, is_contour: bool) -> bool {
    if s.fuzzy_skin == FuzzySkin::None || (layer == 0 && !s.fuzzy_skin_first_layer) {
        return false;
    }
    let contours = loop_index == 0 || s.fuzzy_skin == FuzzySkin::AllWalls;
    let holes = contours && matches!(s.fuzzy_skin, FuzzySkin::All | FuzzySkin::AllWalls);
    if is_contour { contours } else { holes }
}

/// Bambu Studio's classic fuzzy skin (`fuzzy_polyline`, closed): new points every 0.75 to 1.25
/// point distances along the loop, each pushed sideways by a uniform random amount within
/// ±thickness. The loop keeps its start (the seam) as the first new point lies on its first edge.
fn fuzzy_loop(pts: &[P], thickness: f64, point_distance: f64, rng: &mut Rng) -> Vec<P> {
    let n = pts.len();
    if n < 3 || point_distance <= 0.0 {
        return pts.to_vec();
    }
    let min_gap = point_distance * 0.75;
    let range = point_distance * 0.5;
    let mut left_over = rng.next() * min_gap / 2.0;
    let mut out = Vec::with_capacity(n * 2);
    for i in 0..n {
        let (p0, p1) = (pts[i], pts[(i + 1) % n]);
        let (dx, dy) = (p1[0] - p0[0], p1[1] - p0[1]);
        let len = (dx * dx + dy * dy).sqrt();
        let mut d = left_over;
        while d < len {
            let r = (rng.next() * 2.0 - 1.0) * thickness;
            let t = d / len;
            out.push([p0[0] + dx * t - dy / len * r, p0[1] + dy * t + dx / len * r]);
            d += min_gap + rng.next() * range;
        }
        left_over = d - len;
    }
    if out.len() >= 3 { out } else { pts.to_vec() }
}

fn walls_for_shape(shape: &Shape, layer: usize, h: f64, s: &SliceSettings, object: usize) -> Island {
    if s.wall_generator == WallGenerator::Arachne {
        return arachne_walls(shape, layer, h, s, object);
    }
    let first = layer == 0;
    let w_o = if first { s.first_layer_width } else { s.outer_wall_width };
    let w_i = if first { s.first_layer_width } else { s.inner_wall_width };
    let (sp_o, sp_i) = (SliceSettings::spacing(w_o, h), SliceSettings::spacing(w_i, h));
    let v_o = cap_speed(s, if first { s.first_layer_speed } else { s.outer_wall_speed }, w_o, h);
    let v_i = cap_speed(s, if first { s.first_layer_speed } else { s.inner_wall_speed }, w_i, h);

    let mut last_inset = 0.0;
    let mut last_width = w_o;
    let mut outer_seam: Option<P> = None;
    let mut inner_loops: Vec<Vec<Path>> = Vec::new();
    for k in 0..s.wall_loops.max(1) {
        let d = if k == 0 { w_o / 2.0 } else { w_o / 2.0 + (sp_o + sp_i) / 2.0 + (k - 1) as f64 * sp_i };
        let ring = poly::offset_shape(shape, -d);
        if ring.is_empty() {
            break;
        }
        last_inset = d;
        last_width = if k == 0 { w_o } else { w_i };
        let loops = ring_paths(&ring, k, layer, s, object, last_width, if k == 0 { v_o } else { v_i }, &mut outer_seam);
        inner_loops.push(loops);
    }
    inner_loops.retain(|l| !l.is_empty());
    if s.wall_order == WallOrder::InnerOuter {
        inner_loops.reverse();
    }
    let walls = inner_loops;
    let infill_area = if walls.is_empty() {
        Vec::new()
    } else {
        // The infill area reaches `infill_wall_overlap` into the last wall. Open it (shrink, then
        // grow back) by most of a solid line so strips too narrow for a line vanish, as
        // PrusaSlicer and Bambu Studio do. Otherwise, where the loops from two sides already
        // meet, the overlap alone leaves a sliver and the fill lays a full line in it.
        let inset = last_inset + SliceSettings::spacing(last_width, h) / 2.0 - s.infill_wall_overlap * w_i;
        let w_fill = if first { s.first_layer_width } else { s.solid_infill_width };
        let open = SliceSettings::spacing(w_fill, h) * (1.0 - INSET_OVERLAP_TOLERANCE) / 2.0;
        let core = poly::offset_shape(shape, -(inset + open));
        poly::drop_small(poly::offset(&core, open), 0.05)
    };
    Island { object, walls, infill_area }
}

/// The loops of wall `k` along the edges of `ring` (the wall's centre region), seam placed: the
/// outer wall's at `s.seam` (remembered in `outer_seam`), inner ones nearest to it.
#[allow(clippy::too_many_arguments)]
fn ring_paths(ring: &Region, k: u32, layer: usize, s: &SliceSettings, object: usize, width: f64, speed: f64, outer_seam: &mut Option<P>) -> Vec<Path> {
    let mut loops = Vec::new();
    for (si, sh) in ring.iter().enumerate() {
        for (ci, c) in sh.iter().enumerate() {
            if c.len() < 3 {
                continue;
            }
            let start = if k == 0 {
                let i = seam_index(c, s.seam, [0.0, 0.0]);
                if outer_seam.is_none() {
                    *outer_seam = Some(c[i]);
                }
                i
            } else {
                seam_index(c, SeamPosition::Nearest, outer_seam.unwrap_or(c[0]))
            };
            let mut pts = rotate_to(c, start);
            if should_fuzzify(s, layer, k, ci == 0) {
                let seed = ((object as u64) << 48) ^ ((layer as u64) << 24) ^ ((k as u64) << 16) ^ ((si as u64) << 8) ^ ci as u64;
                pts = fuzzy_loop(&pts, s.fuzzy_skin_thickness, s.fuzzy_skin_point_distance, &mut Rng::new(seed));
            }
            loops.push(Path { feature: if k == 0 { Feature::OuterWall } else { Feature::InnerWall }, pts, closed: true, width, flow: 1.0, speed, object, widths: Vec::new(), limits: Vec::new() });
        }
    }
    loops
}

/// Arachne's lines of varying width as paths of `feature`, each at the speed its widest point
/// allows.
fn bead_paths(beads: Vec<arachne::Bead>, feature: Feature, speed: f64, s: &SliceSettings, h: f64, object: usize) -> Vec<Path> {
    beads
        .into_iter()
        .map(|b| {
            let wmax = b.widths.iter().copied().fold(0.0, f64::max);
            let mean = b.widths.iter().sum::<f64>() / b.widths.len().max(1) as f64;
            Path { feature, pts: b.pts, closed: b.closed, width: mean, flow: 1.0, speed: cap_speed(s, speed, wmax, h), object, widths: b.widths, limits: Vec::new() }
        })
        .collect()
}

/// Arachne walls (`wall_generator: arachne`): wall `k` loops only where two full lines fit side
/// by side; what is too thin for that gets centre lines as wide as it is thick, and so does the
/// sliver left between the last wall and the infill.
fn arachne_walls(shape: &Shape, layer: usize, h: f64, s: &SliceSettings, object: usize) -> Island {
    let first = layer == 0;
    let w_o = if first { s.first_layer_width } else { s.outer_wall_width };
    let w_i = if first { s.first_layer_width } else { s.inner_wall_width };
    let (sp_o, sp_i) = (SliceSettings::spacing(w_o, h), SliceSettings::spacing(w_i, h));
    let v_o = cap_speed(s, if first { s.first_layer_speed } else { s.outer_wall_speed }, w_o, h);
    let v_i = cap_speed(s, if first { s.first_layer_speed } else { s.inner_wall_speed }, w_i, h);
    let prm = |w: f64| arachne::Params { nominal: w, min_width: s.min_bead_width.max(h), min_feature: s.min_feature_size };

    // `area`: where wall k's lines go, out to their outer edges
    let mut area: Region = vec![shape.clone()];
    let mut levels: Vec<Vec<Path>> = Vec::new();
    let mut outer_seam: Option<P> = None;
    let mut last_ring: Option<(Region, f64)> = None;
    for k in 0..s.wall_loops.max(1) {
        let (w, sp, v) = if k == 0 { (w_o, sp_o, v_o) } else { (w_i, sp_i, v_i) };
        let feature = if k == 0 { Feature::OuterWall } else { Feature::InnerWall };
        // where two lines fit side by side; the rest (bigger than a sliver) is thin
        let open = poly::offset(&poly::offset(&area, -sp), sp);
        let thin = poly::drop_small(poly::difference(&area, &open), w * w * 0.25);
        let thick = poly::difference(&area, &thin);
        let ring = poly::offset(&thick, -w / 2.0);
        let mut level = ring_paths(&ring, k, layer, s, object, w, v, &mut outer_seam);
        level.extend(bead_paths(arachne::centre_lines(&thin, &prm(w)), feature, v, s, h, object));
        if !level.is_empty() {
            levels.push(level);
        }
        if ring.is_empty() {
            last_ring = None;
            break;
        }
        area = poly::offset(&ring, -(sp + sp_i) / 2.0 + w_i / 2.0);
        last_ring = Some((ring, sp));
        if area.is_empty() {
            break;
        }
    }
    let infill_area = match last_ring {
        None => Vec::new(),
        Some((ring, sp)) => {
            // as classic walls: the infill reaches `infill_wall_overlap` into the last wall,
            // opened so strips too narrow for a line vanish; those strips get centre lines
            let w_fill = if first { s.first_layer_width } else { s.solid_infill_width };
            let open = SliceSettings::spacing(w_fill, h) * (1.0 - INSET_OVERLAP_TOLERANCE) / 2.0;
            let inside = poly::offset(&ring, -sp / 2.0);
            let gaps = poly::drop_small(poly::difference(&inside, &poly::offset(&poly::offset(&inside, -open), open)), 0.01);
            if let Some(level) = levels.last_mut() {
                level.extend(bead_paths(arachne::gap_lines(&gaps, &prm(w_i)), Feature::InnerWall, v_i, s, h, object));
            }
            let core = poly::offset(&ring, -(sp / 2.0 - s.infill_wall_overlap * w_i) - open);
            poly::drop_small(poly::offset(&core, open), 0.05)
        }
    };
    if s.wall_order == WallOrder::InnerOuter {
        levels.reverse();
    }
    Island { object, walls: levels, infill_area }
}

/// The box around a contour: min x, min y, max x, max y.
fn contour_box(c: &Contour) -> [f64; 4] {
    c.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |b, p| [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])])
}

/// The box around a region (its outer contours).
fn region_box(r: &Region) -> [f64; 4] {
    r.iter().filter_map(|sh| sh.first()).map(contour_box).fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])])
}

/// Whether two boxes overlap or touch. Shapes whose boxes don't can't intersect.
fn boxes_touch(a: [f64; 4], b: [f64; 4]) -> bool {
    a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3]
}

fn point_in_region(r: &[Shape], p: P) -> bool {
    let mut inside = false;
    for s in r {
        for c in s {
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
    }
    inside
}

/// How far `cur` is from the nearest place a path of `group` can start (either end of an open
/// path).
fn entry_dist(group: &[Path], cur: P) -> f64 {
    group.iter().map(|p| if p.closed { dist(p.start(), cur) } else { dist(p.start(), cur).min(dist(p.end(), cur)) }).fold(f64::INFINITY, f64::min)
}

/// Move `group` to `out` nearest-first from `cur`, which follows the nozzle. Open paths print
/// from whichever end is nearer; closed ones keep their start (the seam).
fn nearest_first(mut group: Vec<Path>, cur: &mut P, out: &mut Vec<Path>) {
    out.reserve(group.len());
    while !group.is_empty() {
        let (mut best, mut best_d, mut rev) = (0, f64::INFINITY, false);
        for (i, p) in group.iter().enumerate() {
            let d = dist(p.start(), *cur);
            if d < best_d {
                (best, best_d, rev) = (i, d, false);
            }
            if !p.closed {
                let d = dist(p.end(), *cur);
                if d < best_d {
                    (best, best_d, rev) = (i, d, true);
                }
            }
        }
        let mut p = group.swap_remove(best);
        if rev {
            p.pts.reverse();
            p.widths.reverse();
            p.limits.reverse();
        }
        *cur = p.end();
        out.push(p);
    }
}

/// Distance from `p` to the nearest edge of `r`.
fn dist_to_boundary(r: &[Shape], p: P) -> f64 {
    let mut best = f64::INFINITY;
    for c in r.iter().flatten() {
        let n = c.len();
        for i in 0..n {
            let (a, b) = (c[i], c[(i + 1) % n]);
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let l2 = dx * dx + dy * dy;
            let t = if l2 > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
            best = best.min(dist(p, [a[0] + t * dx, a[1] + t * dy]));
        }
    }
    best
}

/// Turn hatch segments into as few polylines as possible by joining neighbouring ends with a
/// short extruded connector. Hatch ends lie on the area's edge, so a connector between them
/// runs along that edge: accept it when its midpoint is inside the area or within a quarter
/// line of the edge (a strict inside test fails at random on straight edges).
fn link_segments(segs: Vec<[P; 2]>, area: &Region, max_link: f64, width: f64) -> Vec<Vec<P>> {
    // Several chains stay open at once, so lines split by a hole (or any notch) grow one zig-zag
    // per side instead of jumping across the gap after every line.
    let ok = |a: P, b: P| {
        let mid = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
        dist(a, b) <= max_link && (point_in_region(area, mid) || dist_to_boundary(area, mid) <= width * 0.25)
    };
    let mut out: Vec<Vec<P>> = Vec::new();
    for seg in segs {
        let mut best: Option<(f64, usize, bool)> = None;
        for (ci, cur) in out.iter().enumerate() {
            let end = *cur.last().unwrap();
            for flip in [false, true] {
                let start = if flip { seg[1] } else { seg[0] };
                let d = dist(end, start);
                if best.is_none_or(|b| d < b.0) && ok(end, start) {
                    best = Some((d, ci, flip));
                }
            }
        }
        match best {
            Some((_, ci, flip)) => {
                let (a, b) = if flip { (seg[1], seg[0]) } else { (seg[0], seg[1]) };
                out[ci].push(a);
                out[ci].push(b);
            }
            None => out.push(vec![seg[0], seg[1]]),
        }
    }
    out
}

fn fill_paths(area: &Region, feature: Feature, angle: f64, spacing: f64, width: f64, speed: f64, flow: f64, object: usize, phase: f64) -> Vec<Path> {
    let segs = poly::hatch(area, angle, spacing, phase);
    link_segments(segs, area, spacing * 2.5, width)
        .into_iter()
        .map(|pts| Path { feature, pts, closed: false, width, flow, speed, object, widths: Vec::new(), limits: Vec::new() })
        .collect()
}

/// Fill `area`, the band behind a slope, with loops that follow it (Bambu Studio fills its
/// "floating vertical shell" the same way): a loop along each edge where two lines fit side by
/// side, and a centre line as wide as the band where they do not. A zig-zag across a band one or
/// two lines wide is all turns: it prints slowly, shakes the printer and overfills.
fn slope_loops(area: &Region, w: f64, h: f64, speed: f64, s: &SliceSettings, object: usize) -> Vec<Path> {
    let sp = SliceSettings::spacing(w, h);
    let prm = arachne::Params { nominal: w, min_width: s.min_bead_width.max(h), min_feature: s.min_feature_size };
    let v = cap_speed(s, speed, w, h);
    let mut out = Vec::new();
    // where the next loop's lines go, out to their outer edges
    let mut area = area.clone();
    for _ in 0..200 {
        let open = poly::offset(&poly::offset(&area, -sp), sp);
        let thin = poly::drop_small(poly::difference(&area, &open), w * w * 0.25);
        // the axis of a band has a point per outline point and wavers with its edges: straighten
        // it (a quarter of a line at most, inside solid fill) and leave out dabs shorter than
        // they are wide
        let lines = arachne::centre_lines(&thin, &prm).into_iter().map(|b| straighten(b, w * 0.25)).filter(|b| b.closed || b.pts.windows(2).map(|p| dist(p[0], p[1])).sum::<f64>() >= 2.0 * w);
        out.extend(bead_paths(lines.collect(), Feature::SolidInfill, speed, s, h, object));
        let ring = poly::offset(&poly::difference(&area, &thin), -w / 2.0);
        if ring.is_empty() {
            break;
        }
        for c in ring.iter().flatten().filter(|c| c.len() >= 3) {
            let p = Path { feature: Feature::SolidInfill, pts: c.clone(), closed: true, width: w, flow: 1.0, speed: v, object, widths: Vec::new(), limits: Vec::new() };
            // a speck of a loop, where the band is just wide enough for two lines: not worth a
            // travel (the centre lines leave out the same)
            if p.length() >= 3.0 * w {
                out.push(p);
            }
        }
        area = poly::offset(&ring, w / 2.0 - sp);
        if area.is_empty() {
            break;
        }
    }
    out
}

/// A line of varying width without the points that lie within `tol` of the line through their
/// kept neighbours (Douglas–Peucker); a closed one keeps its first point. The points that stay
/// take the width of the stretch around them.
fn straighten(b: arachne::Bead, tol: f64) -> arachne::Bead {
    let n = b.pts.len();
    if n < 3 {
        return b;
    }
    let mut pts = b.pts.clone();
    if b.closed {
        pts.push(pts[0]);
    }
    let m = pts.len();
    let mut keep = vec![false; m];
    (keep[0], keep[m - 1]) = (true, true);
    if b.closed {
        // a loop needs a third point to stay a loop: the one farthest from the first
        let far = (1..m - 1).max_by(|&i, &j| dist(pts[i], pts[0]).total_cmp(&dist(pts[j], pts[0]))).unwrap();
        keep[far] = true;
    }
    let mut stack: Vec<(usize, usize)> = Vec::new();
    let mut prev = 0;
    for i in 1..m {
        if keep[i] {
            stack.push((prev, i));
            prev = i;
        }
    }
    while let Some((i, j)) = stack.pop() {
        let (a, c) = (pts[i], pts[j]);
        let (dx, dy) = (c[0] - a[0], c[1] - a[1]);
        let l2 = dx * dx + dy * dy;
        let (mut worst, mut at) = (tol, None);
        for (k, q) in pts.iter().enumerate().take(j).skip(i + 1) {
            let t = if l2 > 0.0 { (((q[0] - a[0]) * dx + (q[1] - a[1]) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
            let d = dist(*q, [a[0] + t * dx, a[1] + t * dy]);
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
    let idx: Vec<usize> = (0..n).filter(|&i| keep[i]).collect();
    // each kept point speaks for the stretch around it: the median width from the kept point
    // before it to the one after (a single point's width may be a pinch at a corner)
    let widths = (0..idx.len())
        .map(|j| {
            let (lo, hi) = (idx[j.saturating_sub(1)], idx[(j + 1).min(idx.len() - 1)]);
            let mut ws = b.widths[lo..=hi].to_vec();
            ws.sort_by(f64::total_cmp);
            ws[ws.len() / 2]
        })
        .collect();
    arachne::Bead { pts: idx.iter().map(|&i| b.pts[i]).collect(), widths, closed: b.closed }
}

/// The layer below, for measuring how far a wall hangs over it: its shapes with their bounding
/// boxes, so a point is only measured against the shapes near it.
struct Below<'a> {
    shapes: Vec<([f64; 4], &'a Shape)>,
}

impl<'a> Below<'a> {
    fn new(r: &'a Region) -> Self {
        let shapes = r
            .iter()
            .filter(|s| !s.is_empty() && s[0].len() >= 3)
            .map(|s| {
                let mut b = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
                for p in &s[0] {
                    b = [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])];
                }
                (b, s)
            })
            .collect();
        Below { shapes }
    }

    /// How far `p` is outside the layer below (negative: that far inside), looking no further
    /// than `reach`; `reach` itself when nothing is that near.
    fn outside(&self, p: P, reach: f64) -> f64 {
        let (mut d, mut inside) = (reach, false);
        for (b, shape) in &self.shapes {
            if p[0] < b[0] - reach || p[1] < b[1] - reach || p[0] > b[2] + reach || p[1] > b[3] + reach {
                continue;
            }
            let one = std::slice::from_ref(*shape);
            d = d.min(dist_to_boundary(one, p));
            inside ^= point_in_region(one, p);
        }
        if inside { -d } else { d }
    }
}

/// Slow the walls of a layer down where they hang over the layer `below` (Bambu Studio's
/// overhang speeds): each point gets the speed for the share of the line's width that has
/// nothing under it there. Long segments are measured every millimetre, and get a point where
/// the speed changes.
fn slow_overhangs(walls: &mut [Vec<Path>], below: &Below, s: &SliceSettings) {
    for p in walls.iter_mut().flatten() {
        let w = p.width;
        let limit = |q: P| {
            // the line reaches w/2 past its centre: hanging share of its width
            let share = (below.outside(q, w) + w / 2.0) / w;
            let band = if share >= 1.0 - 1e-6 {
                4
            } else if share >= 0.75 {
                3
            } else if share >= 0.5 {
                2
            } else if share >= 0.25 {
                1
            } else if share >= 0.1 {
                0
            } else {
                return p.speed;
            };
            let v = s.overhang_speeds[band];
            if v > 0.0 { v.min(p.speed) } else { p.speed }
        };
        let n = p.pts.len();
        if n < 2 {
            continue;
        }
        if !p.widths.is_empty() {
            // a line of varying width keeps its points
            let limits: Vec<f64> = p.pts.iter().map(|q| limit(*q)).collect();
            if limits.iter().any(|v| *v < p.speed) {
                p.limits = limits;
            }
            continue;
        }
        let (mut pts, mut limits): (Vec<P>, Vec<f64>) = (Vec::with_capacity(n), Vec::with_capacity(n));
        let segments = if p.closed { n } else { n - 1 };
        for i in 0..segments {
            let (a, b) = (p.pts[i], p.pts[(i + 1) % n]);
            let la = limit(a);
            pts.push(a);
            limits.push(la);
            let steps = dist(a, b).ceil() as usize;
            let at = |k: usize| {
                let t = k as f64 / steps as f64;
                [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
            };
            let (mut last, mut pushed) = (la, 0);
            for k in 1..steps {
                let lq = limit(at(k));
                if lq != last {
                    // a point on each side of the change: the stretch before it keeps its speed
                    if pushed + 1 < k {
                        pts.push(at(k - 1));
                        limits.push(last);
                    }
                    pts.push(at(k));
                    limits.push(lq);
                    (last, pushed) = (lq, k);
                }
            }
        }
        if !p.closed {
            pts.push(p.pts[n - 1]);
            limits.push(limit(p.pts[n - 1]));
        }
        if limits.iter().any(|v| *v < p.speed) {
            p.pts = pts;
            p.limits = limits;
        }
    }
}

/// Pick the bridge direction that gives the shortest unsupported spans.
fn bridge_angle(area: &Region, spacing: f64) -> f64 {
    let mut best = (f64::INFINITY, 45.0);
    for a in [0.0, 45.0, 90.0, 135.0] {
        let segs = poly::hatch(area, a, spacing.max(0.5), 0.0);
        if segs.is_empty() {
            continue;
        }
        let maxlen = segs.iter().map(|s| dist(s[0], s[1])).fold(0.0, f64::max);
        if maxlen < best.0 {
            best = (maxlen, a);
        }
    }
    best.1
}

/// One layer of an object's supports.
#[derive(Clone, Debug, Default)]
pub struct SupportLayer {
    /// Grid supports: filled with lines. Tree supports: branch cross-sections, a loop each.
    pub body: Region,
    /// Dense interface lines under the part (the roof).
    pub iface: Region,
    /// Dense interface lines where tree branches stand on the part (always in the part's
    /// filament).
    pub floor: Region,
    /// Tree supports above the first layer: the loop round each branch.
    pub loops: Vec<Contour>,
    /// Tree supports: second loops, in thick trunks and the lowest millimetres of each branch.
    pub walls: Vec<Contour>,
    /// Tree supports: short lines under walls of the layer above that would otherwise hang over
    /// a trunk's hollow inside (where branches merge).
    pub ribs: Vec<Vec<P>>,
}

/// Parts of each layer that need support: not resting on the layer below, allowing overhangs
/// up to `support_angle` from horizontal, without slivers thinner than a line.
pub fn overhangs(regions: &[Region], stack: &LayerStack, s: &SliceSettings) -> Vec<Region> {
    let angle = s.support_angle.clamp(5.0, 85.0).to_radians();
    let w = s.outer_wall_width;
    (0..regions.len())
        .into_par_iter()
        .map(|l| {
            if l == 0 {
                return Vec::new();
            }
            let allow = stack.heights[l] / angle.tan();
            let o = poly::difference(&regions[l], &poly::offset(&regions[l - 1], allow));
            poly::drop_small(poly::offset(&poly::offset(&o, -w / 2.0), w / 2.0), 1.0)
        })
        .collect()
}

/// Support areas per layer for one object: (body, interface). `obstacles` are every object's
/// layers on the plate (tree branches keep clear of them all). Grid supports ("normal"):
/// overhangs are carried straight down until they reach the plate (or the model, unless
/// `support_on_plate_only`), keeping an XY and a Z gap to the part. Tree supports: see
/// [`crate::tree`].
pub fn support_regions(regions: &[Region], obstacles: &[Region], stack: &LayerStack, s: &SliceSettings) -> Vec<SupportLayer> {
    let n = regions.len();
    let mut out = vec![(Vec::new(), Vec::new()); n];
    if !s.support || n < 3 {
        return vec![SupportLayer::default(); n];
    }
    if s.support_type == SupportType::Tree {
        return crate::tree::support_regions(&crate::tree::overhangs(regions, stack, s), obstacles, stack, s);
    }
    let overhang = overhangs(regions, stack, s);
    let gap = top_gap(s) + 1;
    let blocked: Vec<Region> = regions.par_iter().map(|r| poly::offset(r, s.support_xy_gap)).collect();
    // sweep down from the top, carrying the column outline
    let mut carry: Region = Vec::new();
    let mut fresh: Vec<Region> = vec![Vec::new(); n];
    for l in (0..n).rev() {
        let mut add: Region = Vec::new();
        if l + gap < n {
            add = overhang[l + gap].clone();
        }
        carry = poly::union(&carry, &add);
        if carry.is_empty() {
            continue;
        }
        if s.support_on_plate_only {
            // a column that hits the model is dropped entirely below that point
            let hit = poly::intersection(&carry, &regions[l]);
            if !hit.is_empty() {
                carry = poly::difference(&carry, &poly::offset(&hit, s.support_spacing));
            }
        }
        let body = poly::drop_small(poly::difference(&carry, &blocked[l]), 2.0);
        if !s.support_on_plate_only {
            // columns stop where they land on the model
            carry = poly::difference(&carry, &regions[l]);
        }
        fresh[l] = add;
        out[l].0 = body;
    }
    // interface: the top layers of each column
    for l in 0..n {
        let mut top: Region = Vec::new();
        for k in 0..s.support_interface_layers as usize {
            if l + gap + k < n {
                top = poly::union(&top, &overhang[l + gap + k]);
            }
        }
        if !top.is_empty() && !out[l].0.is_empty() {
            let iface = poly::intersection(&out[l].0, &poly::offset(&top, 0.5));
            out[l].0 = poly::drop_small(poly::difference(&out[l].0, &iface), 1.0);
            out[l].1 = poly::drop_small(iface, 1.0);
        }
    }
    let _ = fresh;
    out.into_iter().map(|(body, iface)| SupportLayer { body, iface, ..Default::default() }).collect()
}

/// Tree branches: a loop around each, hollow like Bambu Studio's organic trees, with the
/// second loops and ribs the tree planned. The first layer is filled for grip on the plate.
fn tree_paths(sup: &SupportLayer, first: bool, w: f64, h: f64, v: f64, object: usize) -> Vec<Path> {
    let path = |pts: Vec<P>, closed: bool| Path { feature: Feature::Support, pts, closed, width: w, flow: 1.0, speed: v, object, widths: Vec::new(), limits: Vec::new() };
    let mut out: Vec<Path> = if first { poly::offset(&sup.body, -w / 2.0).into_iter().flatten().filter(|c| c.len() >= 3).map(|c| path(c, true)).collect() } else { sup.loops.iter().map(|c| path(c.clone(), true)).collect() };
    out.extend(sup.walls.iter().filter(|c| c.len() >= 3).map(|c| path(c.clone(), true)));
    out.extend(sup.ribs.iter().filter(|r| r.len() >= 2).map(|r| path(r.clone(), false)));
    if first {
        let sp = SliceSettings::spacing(w, h);
        let inner = poly::offset(&sup.body, -w / 2.0 - sp * 0.5);
        out.extend(fill_paths(&inner, Feature::Support, 0.0, sp, w, v, 1.0, object, 0.0));
    }
    out
}

/// Plan every layer. `regions[obj][layer]` are the sliced regions.
pub fn plan(objects: &[PlannerObject], stack: &LayerStack, global: &SliceSettings) -> Vec<LayerPlan> {
    let n = stack.len();
    // Pass 1: walls and infill areas, per layer in parallel.
    let islands: Vec<Vec<Island>> = (0..n)
        .into_par_iter()
        .map(|l| {
            let h = stack.heights[l];
            let mut out = Vec::new();
            for (oi, o) in objects.iter().enumerate() {
                let s = o.at(stack, l);
                // what the walls rest on: the whole object a layer down, all its bodies
                let below = (l > 0 && s.overhang_slowdown).then(|| Below::new(&o.cover.unwrap_or(o.regions)[l - 1]));
                for shape in &o.regions[l] {
                    let mut isl = walls_for_shape(shape, l, h, s, oi);
                    if let Some(below) = &below {
                        slow_overhangs(&mut isl.walls, below, s);
                    }
                    out.push(isl);
                }
            }
            out
        })
        .collect();

    // supports stay where the nozzle reaches: everything outside is in the way
    let outside: Option<Region> = global.support_area.map(|a| {
        let rect = |x0: f64, y0: f64, x1: f64, y1: f64| -> Region { vec![vec![vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]]] };
        let (m, e) = (100.0, global.outer_wall_width);
        poly::difference(&rect(a[0] - m, a[1] - m, a[2] + m, a[3] + m), &rect(a[0] + e, a[1] + e, a[2] - e, a[3] - e))
    });
    // tree branches keep clear of every object on the plate, not just their own
    let tree = objects.iter().any(|o| o.support && o.settings.support && o.settings.support_type == SupportType::Tree);
    let obstacles: Vec<Region> = if tree && (objects.len() > 1 || outside.is_some()) {
        (0..n).into_par_iter().map(|l| objects.iter().fold(outside.clone().unwrap_or_default(), |acc, o| poly::union(&acc, &o.cover.unwrap_or(o.regions)[l]))).collect()
    } else {
        Vec::new()
    };
    let mut supports: Vec<Vec<SupportLayer>> = objects
        .iter()
        .map(|o| {
            let own = o.cover.unwrap_or(o.regions);
            if o.support { support_regions(own, if obstacles.is_empty() { own } else { &obstacles }, stack, o.settings) } else { vec![SupportLayer::default(); n] }
        })
        .collect();
    if let Some(out) = &outside {
        for sup in supports.iter_mut().flatten() {
            sup.body = poly::difference(&sup.body, out);
            sup.iface = poly::difference(&sup.iface, out);
            sup.floor = poly::difference(&sup.floor, out);
        }
    }
    // the brim has the first layer around the parts to itself
    if global.brim_width > 0.0 && n > 0 && supports.iter().any(|s| !s[0].body.is_empty() || !s[0].iface.is_empty() || !s[0].floor.is_empty()) {
        let first: Region = objects.iter().fold(Vec::new(), |acc, o| poly::union(&acc, &o.regions[0]));
        let outer: Region = first.iter().map(|s| vec![s[0].clone()]).collect();
        let zone = poly::difference(&poly::offset(&outer, global.brim_gap + global.brim_width + global.first_layer_width / 2.0), &outer);
        for sup in &mut supports {
            sup[0].body = poly::difference(&sup[0].body, &zone);
            sup[0].iface = poly::difference(&sup[0].iface, &zone);
            sup[0].floor = poly::difference(&sup[0].floor, &zone);
        }
    }

    // What each layer has inside its walls, all objects together: where a neighbouring layer has
    // none of it, that layer has a wall or nothing there (see `ensure_vertical_shell_thickness`).
    let inside: Vec<Region> = if objects.iter().any(|o| o.settings.ensure_vertical_shell_thickness) {
        islands.par_iter().map(|layer| layer.iter().fold(Vec::new(), |acc, isl| poly::union(&acc, &isl.infill_area))).collect()
    } else {
        Vec::new()
    };

    // Pass 2: classify infill (solid shells, surfaces, bridges, sparse).
    let fills: Vec<Vec<Fill>> = (0..n)
        .into_par_iter()
        .map(|l| {
            let first = l == 0;
            islands[l]
                .iter()
                .map(|isl| {
                    let o = &objects[isl.object];
                    let s = o.at(stack, l);
                    let infill = &isl.infill_area;
                    if infill.is_empty() {
                        return Fill::default();
                    }
                    // what covers this body above and below: the whole object, all its bodies
                    let cov = o.cover.unwrap_or(o.regions);
                    let empty: Region = Vec::new();
                    let above = if l + 1 < n { &cov[l + 1] } else { &empty };
                    let below = if l > 0 { &cov[l - 1] } else { &empty };
                    // The infill lies inside this layer's outline, so a layer with the very same
                    // outline (a straight stretch of wall, cut to the same points) takes nothing
                    // from it: no overlay is run against it, nor twice against the same one.
                    let here = &cov[l];
                    let uncovered = |layers: &mut dyn Iterator<Item = Option<usize>>| -> Region {
                        let mut cover: Option<Region> = None;
                        let mut last: Option<&Region> = None;
                        for j in layers {
                            let r = j.map_or(&empty, |j| &cov[j]);
                            if r == here || last == Some(r) {
                                continue;
                            }
                            cover = Some(match cover {
                                None => r.clone(),
                                Some(c) => poly::intersection(&c, r),
                            });
                            last = Some(r);
                        }
                        cover.map(|c| poly::difference(infill, &c)).unwrap_or_default()
                    };
                    let shell_top = uncovered(&mut (1..=s.top_layers as usize).map(|j| (l + j < n).then_some(l + j)));
                    let shell_bot = uncovered(&mut (1..=s.bottom_layers as usize).map(|j| l.checked_sub(j)));
                    let min_area = 4.0 * s.solid_infill_width * s.solid_infill_width;
                    // no top (bottom) layers: nothing closes the infill, it is the surface
                    let top = if s.top_layers == 0 || above == here { Vec::new() } else { poly::drop_small(poly::difference(infill, above), min_area) };
                    let bottom = if s.bottom_layers == 0 || (!first && below == here) {
                        Vec::new()
                    } else if first {
                        infill.clone()
                    } else {
                        poly::drop_small(poly::difference(infill, below), min_area)
                    };
                    let shell = poly::union(&shell_top, &shell_bot);
                    let surfaces = poly::union(&top, &bottom);
                    if s.ensure_vertical_shell_thickness && !inside.is_empty() {
                        // Solid too where one of those layers has only a wall over (under) this
                        // spot: on a slope the walls step sideways and would leave the shell one
                        // wall thick, with sparse infill right behind it.
                        // (past the first or last layer the ordinary shells cover it)
                        let mut open = infill.clone();
                        // one layer fewer each way than the shells, as Bambu Studio counts them
                        let (lo, hi) = (l.saturating_sub((s.bottom_layers as usize).saturating_sub(1)), (l + (s.top_layers as usize).saturating_sub(1)).min(n - 1));
                        // Only what lies over this island counts. Against the whole plate every
                        // island paid for every other object's outline, on each of these layers.
                        // A layer with the same infill there as this one, or as the layer just
                        // taken, changes nothing and is passed over.
                        let bb = region_box(infill);
                        let near = |j: usize| inside[j].iter().filter(move |sh| boxes_touch(bb, contour_box(&sh[0])));
                        let mut last: Option<usize> = None;
                        for j in (lo..=hi).filter(|&j| j != l) {
                            if open.is_empty() {
                                break;
                            }
                            if near(j).eq(near(l)) || last.is_some_and(|k| near(j).eq(near(k))) {
                                continue;
                            }
                            open = poly::intersection(&open, &near(j).cloned().collect());
                            last = Some(j);
                        }
                        // (no layer taken: the infill is as it was, and there is no band)
                        let band = if last.is_some() { poly::difference(infill, &open) } else { Vec::new() };
                        // What is inside this layer (not its own top or bottom surface) and
                        // solid, the shells and the band together, tidied as Bambu Studio does
                        // (`discover_vertical_shells`): without slivers thinner than two thirds
                        // of a line, and with gaps too narrow for sparse infill closed.
                        let internal = poly::difference(infill, &surfaces);
                        let raw = poly::intersection(&poly::union(&shell, &band), &internal);
                        let sp = SliceSettings::spacing(s.solid_infill_width, stack.heights[l]) * 1.05;
                        let (thin, gap) = (0.325 * sp, 0.6 * sp);
                        let tidy = poly::offset(&poly::offset(&poly::offset(&raw, -thin), thin + gap), -gap);
                        // Then without the small patches: any under 1.5 mm of line, and those
                        // under 8 mm that lie wholly inside the object (under the layer above and
                        // over the layer below). Such a patch is the far end of a shell that the
                        // walls already close; solid there only adds starts and stops. A patch
                        // that is all there is of an island's inside stays.
                        let volume = if tidy.is_empty() { Vec::new() } else { poly::intersection(above, below) };
                        let islands = internal.iter().flatten().count();
                        let kept: Region = tidy
                            .into_iter()
                            .filter(|piece| {
                                let piece = std::slice::from_ref(piece);
                                let area = poly::region_area(&piece.to_vec());
                                let small = area < 1.5 * sp || (area < 8.0 * sp && poly::region_area(&poly::difference(&piece.to_vec(), &volume)) < 1e-6);
                                !small || poly::difference(&internal, &poly::offset(&piece.to_vec(), sp)).iter().flatten().count() < islands
                            })
                            .collect();
                        let solid = poly::intersection(&kept, &internal);
                        // The ordinary shells get a zig-zag where at least two lines fit side by
                        // side; the rest of it (the band, and shells as narrow as a band) gets
                        // loops of its own.
                        let shells = poly::intersection(&solid, &shell);
                        let internal_solid = poly::drop_small(poly::intersection(&poly::offset(&poly::offset(&shells, -sp), sp), &shells), min_area);
                        let slope = poly::drop_small(poly::difference(&solid, &internal_solid), s.solid_infill_width * s.solid_infill_width);
                        let sparse = poly::drop_small(poly::difference(&internal, &poly::union(&internal_solid, &slope)), min_area);
                        return Fill { top, bottom, internal_solid, slope, sparse };
                    }
                    let internal_solid = poly::drop_small(poly::difference(&shell, &surfaces), min_area);
                    let sparse = poly::drop_small(poly::difference(infill, &poly::union(&shell, &surfaces)), min_area);
                    let slope = Vec::new();
                    Fill { top, bottom, internal_solid, slope, sparse }
                })
                .collect()
        })
        .collect();

    // Lightning infill grows down from what it holds up, so each object's is planned top-down
    // over all its layers before the layers are filled.
    let lightning: Vec<Vec<Vec<Vec<P>>>> = objects
        .par_iter()
        .enumerate()
        .map(|(oi, o)| {
            let is = |l: usize| {
                let s = o.at(stack, l);
                s.infill_pattern == InfillPattern::Lightning && s.infill_density > 0.0
            };
            if !(0..n).any(is) {
                return Vec::new();
            }
            let sparse: Vec<Region> = (0..n)
                .map(|l| if o.at(stack, l).infill_density > 0.0 { islands[l].iter().zip(&fills[l]).filter(|(isl, _)| isl.object == oi).flat_map(|(_, f)| f.sparse.iter().cloned()).collect() } else { Vec::new() })
                .collect();
            let areas: Vec<Region> = (0..n).map(|l| if is(l) { sparse[l].clone() } else { Vec::new() }).collect();
            let radius: Vec<f64> = (0..n)
                .map(|l| {
                    let s = o.at(stack, l);
                    (if l == 0 { s.first_layer_width } else { s.infill_width }) / s.infill_density.clamp(0.01, 1.0)
                })
                .collect();
            lightning::generate(&areas, &sparse, &radius, &stack.heights)
        })
        .collect();

    // Then fill the areas and order everything.
    let mut layers: Vec<LayerPlan> = (0..n)
        .into_par_iter()
        .map(|l| {
            let h = stack.heights[l];
            let first = l == 0;
            // per island: its wall levels, then everything else it prints
            let mut by_island: Vec<(Vec<Vec<Path>>, Vec<Path>)> = Vec::new();
            let mut present = Vec::new();
            for (isl, fill) in islands[l].iter().zip(&fills[l]) {
                let o = &objects[isl.object];
                let s = o.at(stack, l);
                if !present.contains(&isl.object) {
                    present.push(isl.object);
                }
                let mut paths: Vec<Path> = Vec::new();
                if !isl.infill_area.is_empty() {
                    let Fill { top, bottom, internal_solid, sparse, .. } = fill;
                    let w_s = if first { s.first_layer_width } else { s.solid_infill_width };
                    let w_t = s.top_surface_width;
                    let w_sp = if first { s.first_layer_width } else { s.infill_width };
                    let solid_angle = if l % 2 == 0 { s.infill_angle } else { s.infill_angle + 90.0 };
                    let v_first = s.first_layer_infill_speed;
                    // sparse
                    if s.infill_density > 0.0 && !sparse.is_empty() {
                        let sp = SliceSettings::spacing(w_sp, h);
                        let v = cap_speed(s, if first { v_first } else { s.sparse_infill_speed }, w_sp, h);
                        // Lines stop half a line short of the area's edge and are joined along
                        // that inner edge, as in Bambu Studio.
                        let inner = poly::offset(sparse, -sp / 2.0);
                        let (anchor, anchor_max) = (SPARSE_ANCHOR * w_sp, SPARSE_ANCHOR_MAX);
                        let joined = |lines: Vec<Vec<P>>| -> Vec<Path> {
                            connect::connect(lines, &inner, anchor, anchor_max, w_sp)
                                .into_iter()
                                .map(|pts| Path { feature: Feature::SparseInfill, pts, closed: false, width: w_sp, flow: 1.0, speed: v, object: isl.object, widths: Vec::new(), limits: Vec::new() })
                                .collect()
                        };
                        match s.infill_pattern {
                            InfillPattern::Grid => {
                                // both directions are joined together: an end's neighbour on the
                                // edge is often a line of the other direction
                                let spacing = 2.0 * sp / s.infill_density;
                                let mut segs = poly::hatch(&inner, s.infill_angle, spacing, 0.0);
                                segs.extend(poly::hatch(&inner, s.infill_angle + 90.0, spacing, 0.0));
                                paths.extend(joined(segs.into_iter().map(|s| s.to_vec()).collect()));
                            }
                            InfillPattern::Rectilinear => {
                                let spacing = sp / s.infill_density;
                                paths.extend(joined(poly::hatch(&inner, solid_angle, spacing, 0.0).into_iter().map(|s| s.to_vec()).collect()));
                            }
                            InfillPattern::Gyroid => paths.extend(joined(gyroid::lines(&inner, stack.tops[l], sp, s.infill_density))),
                            InfillPattern::HilbertCurve => {
                                for pts in hilbert::lines(sparse, sp, s.infill_density) {
                                    paths.push(Path { feature: Feature::SparseInfill, pts, closed: false, width: w_sp, flow: 1.0, speed: v, object: isl.object, widths: Vec::new(), limits: Vec::new() });
                                }
                            }
                            InfillPattern::Lightning => {
                                let own = lightning.get(isl.object).and_then(|o| o.get(l)).map(Vec::as_slice).unwrap_or_default();
                                for pts in poly::clip_lines_inside(own, sparse).into_iter().filter(|p| p.len() >= 2) {
                                    paths.push(Path { feature: Feature::SparseInfill, pts, closed: false, width: w_sp, flow: 1.0, speed: v, object: isl.object, widths: Vec::new(), limits: Vec::new() });
                                }
                            }
                            InfillPattern::Concentric => {
                                let spacing = sp / s.infill_density;
                                let mut ring = poly::offset(sparse, -w_sp / 2.0);
                                let mut guard = 0;
                                while !ring.is_empty() && guard < 500 {
                                    for sh in &ring {
                                        for c in sh {
                                            paths.push(Path { feature: Feature::SparseInfill, pts: c.clone(), closed: true, width: w_sp, flow: 1.0, speed: v, object: isl.object, widths: Vec::new(), limits: Vec::new() });
                                        }
                                    }
                                    ring = poly::offset(&ring, -spacing);
                                    guard += 1;
                                }
                            }
                        }
                    }
                    // The first solid layer over sparse infill spans from infill line to infill
                    // line: wide patches of it print as a bridge (slow, fan on, along the shortest
                    // span). Bands narrower than 3 mm, as behind a slope, stay solid infill.
                    let mut over_sparse: Region = Vec::new();
                    if !first && !internal_solid.is_empty() {
                        // the sparse infill below this island; other islands' is out of reach
                        let bb = region_box(internal_solid);
                        let under: Region = fills[l - 1].iter().fold(Vec::new(), |acc, f| {
                            let near: Region = f.sparse.iter().filter(|sh| boxes_touch(bb, contour_box(&sh[0]))).cloned().collect();
                            poly::union(&acc, &near)
                        });
                        let hang = poly::intersection(internal_solid, &under);
                        over_sparse = poly::drop_small(poly::intersection(&poly::offset(&poly::offset(&hang, -1.5), 1.5 + w_s), internal_solid), 9.0);
                    }
                    let on_solid;
                    let internal_solid = if over_sparse.is_empty() {
                        internal_solid
                    } else {
                        on_solid = poly::difference(internal_solid, &over_sparse);
                        &on_solid
                    };
                    if !over_sparse.is_empty() {
                        let a = bridge_angle(&over_sparse, 1.0);
                        let v = cap_speed(s, s.bridge_speed, w_s, h);
                        paths.extend(fill_paths(&over_sparse, Feature::Bridge, a, SliceSettings::spacing(w_s, h), w_s, v, 1.0, isl.object, 0.0));
                    }
                    if !fill.slope.is_empty() {
                        paths.extend(slope_loops(&fill.slope, w_s, h, if first { v_first } else { s.vertical_shell_speed }, s, isl.object));
                    }
                    if !internal_solid.is_empty() {
                        let v = cap_speed(s, if first { v_first } else { s.solid_infill_speed }, w_s, h);
                        paths.extend(fill_paths(internal_solid, Feature::SolidInfill, solid_angle, SliceSettings::spacing(w_s, h), w_s, v, 1.0, isl.object, 0.0));
                    }
                    if !bottom.is_empty() {
                        if first {
                            let v = cap_speed(s, v_first, w_s, h);
                            paths.extend(fill_paths(bottom, Feature::BottomSurface, solid_angle, SliceSettings::spacing(w_s, h), w_s, v, 1.0, isl.object, 0.0));
                        } else {
                            let a = bridge_angle(bottom, 1.0);
                            let v = cap_speed(s, s.bridge_speed, w_s, h);
                            paths.extend(fill_paths(bottom, Feature::Bridge, a, SliceSettings::spacing(w_s, h), w_s, v, 1.0, isl.object, 0.0));
                        }
                    }
                    if !top.is_empty() {
                        let v = cap_speed(s, if first { v_first } else { s.top_surface_speed }, w_t, h);
                        paths.extend(fill_paths(top, Feature::TopSurface, solid_angle, SliceSettings::spacing(w_t, h), w_t, v, 1.0, isl.object, 0.0));
                        if s.ironing && !first {
                            let iron = poly::offset(top, -w_t / 2.0);
                            paths.extend(fill_paths(&iron, Feature::Ironing, solid_angle + 90.0, 0.1, w_t, 30.0, 0.1, isl.object, 0.0));
                        }
                    }
                }
                if !isl.walls.is_empty() || !paths.is_empty() {
                    by_island.push((isl.walls.clone(), paths));
                }
            }
            // supports are islands of their own
            for (oi, sup) in supports.iter().enumerate() {
                let (body, iface) = (&sup[l].body, &sup[l].iface);
                let s = objects[oi].settings;
                let w = if first { s.first_layer_width } else { s.outer_wall_width };
                let mut paths = Vec::new();
                if !body.is_empty() {
                    let v = cap_speed(s, if first { s.first_layer_speed } else { s.support_speed }, w, h);
                    let a = if l % 2 == 0 { 0.0 } else { 90.0 };
                    if s.support_type == SupportType::Tree {
                        paths.extend(tree_paths(&sup[l], first, w, h, v, oi));
                    } else {
                        paths.extend(fill_paths(body, Feature::Support, a, s.support_spacing, w, v, 1.0, oi, 0.0));
                    }
                }
                let v = cap_speed(s, if first { s.first_layer_speed } else { s.support_interface_speed }, w, h);
                let a = if l % 2 == 0 { 45.0 } else { 135.0 };
                if !iface.is_empty() {
                    // a roof in another filament is solid and prints as its own object
                    let (spacing, obj) = match objects[oi].interface_object {
                        Some(io) if s.support_interface_filament > 0 => (SliceSettings::spacing(w, h), io),
                        _ => (s.support_interface_spacing, oi),
                    };
                    paths.extend(fill_paths(iface, Feature::SupportInterface, a, spacing, w, v, 1.0, obj, 0.0));
                }
                if !sup[l].floor.is_empty() {
                    paths.extend(fill_paths(&sup[l].floor, Feature::SupportInterface, a, s.support_interface_spacing, w, v, 1.0, oi, 0.0));
                }
                if !paths.is_empty() {
                    by_island.push((Vec::new(), paths));
                }
            }
            // Group what each island prints: its wall levels in planned order, then the rest by
            // feature. The pieces of a group are ordered below, where the nozzle position is known.
            let islands_out: Vec<Vec<Vec<Path>>> = by_island
                .into_iter()
                .map(|(mut groups, paths)| {
                    for f in [Feature::Support, Feature::SupportInterface, Feature::SparseInfill, Feature::SolidInfill, Feature::Bridge, Feature::BottomSurface, Feature::TopSurface, Feature::Ironing] {
                        let group: Vec<Path> = paths.iter().filter(|p| p.feature == f).cloned().collect();
                        if !group.is_empty() {
                            groups.push(group);
                        }
                    }
                    groups
                })
                .collect();
            (LayerPlan { index: l, z: stack.tops[l], height: h, paths: Vec::new(), travels: Vec::new(), objects: present }, islands_out)
        })
        .collect::<Vec<_>>()
        .into_iter()
        .scan([0.0f64, 0.0f64], |cur, (mut plan, mut islands)| {
            // The nearest island first, then inside it the nearest piece of each group, carrying
            // the nozzle position along and across layers. On a hollow part this walks around the
            // ring, where an order fixed beforehand jumped from side to side across the hollow.
            while !islands.is_empty() {
                let i = (0..islands.len()).min_by(|&a, &b| entry_dist(&islands[a][0], *cur).total_cmp(&entry_dist(&islands[b][0], *cur))).unwrap();
                for group in islands.swap_remove(i) {
                    nearest_first(group, cur, &mut plan.paths);
                }
            }
            Some(plan)
        })
        .collect();

    // Brim on the first layer, printed before anything else. Each object has its own width
    // (its settings start from the plate's); objects with the same brim share loops, and a
    // brim stops short of objects with another brim or none.
    let mut brim_reach = 0.0f64;
    if n > 0 {
        let w = global.first_layer_width;
        let sp = SliceSettings::spacing(w, stack.heights[0]);
        // (width, gap, the members' first-layer region, member indices), widest first
        let mut groups: Vec<(f64, f64, Region, Vec<usize>)> = Vec::new();
        for (i, o) in objects.iter().enumerate() {
            let (bw, gap) = (o.settings.brim_width, o.settings.brim_gap.max(0.0));
            let Some(first) = o.regions.first().filter(|r| !r.is_empty() && bw > 0.0) else { continue };
            match groups.iter_mut().find(|g| g.0 == bw && g.1 == gap) {
                Some(g) => {
                    g.2 = poly::union(&g.2, first);
                    g.3.push(i);
                }
                None => groups.push((bw, gap, first.clone(), vec![i])),
            }
        }
        groups.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut taken: Region = Vec::new(); // brims laid down so far
        let mut brim = Vec::new();
        for (bw, gap, first, members) in &groups {
            brim_reach = brim_reach.max(bw + gap);
            // outer contours only
            let outer: Region = first.iter().map(|s| vec![s[0].clone()]).collect();
            let mut keepout = taken.clone();
            for (_, o) in objects.iter().enumerate().filter(|(i, _)| !members.contains(i)) {
                if let Some(r) = o.regions.first() {
                    keepout = poly::union(&keepout, &poly::offset(r, o.settings.brim_gap.max(0.0) + w / 2.0));
                }
            }
            let loops = (bw / sp).ceil() as usize;
            let speed = cap_speed(global, global.first_layer_speed, w, stack.heights[0]);
            for k in 0..loops {
                let rings: Vec<Contour> = poly::offset(&outer, gap + w / 2.0 + k as f64 * sp).into_iter().filter_map(|s| s.into_iter().next()).collect();
                if keepout.is_empty() {
                    brim.extend(rings.into_iter().map(|c| Path { feature: Feature::Brim, pts: c, closed: true, width: w, flow: 1.0, speed, object: 0, widths: Vec::new(), limits: Vec::new() }));
                } else {
                    brim.extend(poly::clip_loops_outside(&rings, &keepout).into_iter().map(|c| Path { feature: Feature::Brim, pts: c, closed: false, width: w, flow: 1.0, speed, object: 0, widths: Vec::new(), limits: Vec::new() }));
                }
            }
            taken = poly::union(&taken, &poly::offset(&outer, gap + bw + w / 2.0));
        }
        if !brim.is_empty() {
            brim.reverse(); // outermost first, finishing next to the part
            let mut l0 = std::mem::take(&mut layers[0].paths);
            brim.append(&mut l0);
            layers[0].paths = brim;
        }
    }
    // Skirt: loops around everything on the first layer, printed first.
    if global.skirt_loops > 0 && n > 0 {
        let w = global.first_layer_width;
        let sp = SliceSettings::spacing(w, stack.heights[0]);
        let mut first_region: Region = Vec::new();
        for o in objects {
            first_region = poly::union(&first_region, &o.regions[0]);
        }
        let outer: Region = first_region.iter().map(|s| vec![s[0].clone()]).collect();
        let base = global.skirt_distance.max(0.5) + brim_reach;
        let mut skirt = Vec::new();
        for k in (0..global.skirt_loops as usize).rev() {
            // merge nearby islands so the skirt is one loop around close parts
            let ring = poly::offset(&poly::offset(&outer, base + w / 2.0 + k as f64 * sp + 3.0), -3.0);
            for s in ring {
                if let Some(c) = s.first() {
                    skirt.push(Path { feature: Feature::Brim, pts: c.clone(), closed: true, width: w, flow: 1.0, speed: cap_speed(global, global.first_layer_speed, w, stack.heights[0]), object: 0, widths: Vec::new(), limits: Vec::new() });
                }
            }
        }
        let mut l0 = std::mem::take(&mut layers[0].paths);
        skirt.append(&mut l0);
        layers[0].paths = skirt;
    }
    layers
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slicer::{slice_mesh, LayerStack};

    #[test]
    fn supports_a_floating_shelf() {
        // a T: thin post with a wide slab on top -> the slab overhang needs support
        let mut post = only3d_geom::shapes::cuboid(glam::Vec3::new(4.0, 4.0, 10.0)).unwrap();
        let mut slab = only3d_geom::shapes::cuboid(glam::Vec3::new(30.0, 10.0, 2.0)).unwrap();
        slab.translate(glam::Vec3::new(0.0, 0.0, 10.0));
        post.append(&slab);
        post.translate(glam::Vec3::new(100.0, 100.0, 0.0));
        let stack = LayerStack::new(12.0, 0.2, 0.2);
        let (regions, _) = slice_mesh(&post, &stack.cut_planes());
        let s = SliceSettings { support: true, support_type: SupportType::Normal, ..Default::default() };
        let sup = support_regions(&regions, &regions, &stack, &s);
        let area0 = poly::region_area(&sup[0].body) + poly::region_area(&sup[0].iface);
        // 30x10 slab minus the 4x4 post and gaps: roughly 280 mm² of columns at the bed
        assert!(area0 > 200.0 && area0 < 300.0, "{area0}");
        // the layer right under the slab (z gap 1) is empty, the one below has interface
        let top = 10.0 / 0.2;
        assert!(sup[top as usize - 1].body.is_empty() && sup[top as usize - 1].iface.is_empty());
        assert!(!sup[top as usize - 2].iface.is_empty());
        let layers = plan(&[PlannerObject { regions: &regions, settings: &s, cover: None, support: true, interface_object: None, ranges: &[] }], &stack, &s);
        assert!(layers[5].paths.iter().any(|p| p.feature == Feature::Support));
    }
    use glam::Vec3;
    use only3d_geom::shapes;

    fn solid_mm(layer: &LayerPlan) -> f64 {
        layer.paths.iter().filter(|p| p.feature == Feature::SolidInfill).map(|p| p.pts.windows(2).map(|w| dist(w[0], w[1])).sum::<f64>()).sum()
    }

    #[test]
    fn far_objects_plan_as_they_do_alone() {
        // two cones 150 mm apart: each one's shells behind its slope and its bridges come out as
        // when it is alone on the plate, though each only looks at what lies over it
        let cone = |x: f32| {
            let mut c = shapes::cylinder(30.0, 30.0 - 30.0 / 60f32.to_radians().tan(), 30.0, Some(96), Default::default(), Default::default()).unwrap();
            c.translate(Vec3::new(x, 100.0, 0.0));
            c
        };
        let stack = LayerStack::new(30.0, 0.2, 0.2);
        let (a, _) = slice_mesh(&cone(60.0), &stack.cut_planes());
        let (b, _) = slice_mesh(&cone(210.0), &stack.cut_planes());
        let s = SliceSettings::default();
        let obj = |r| PlannerObject { regions: r, settings: &s, cover: None, support: false, interface_object: None, ranges: &[] };
        let (alone_a, alone_b, both) = (plan(&[obj(&a)], &stack, &s), plan(&[obj(&b)], &stack, &s), plan(&[obj(&a), obj(&b)], &stack, &s));
        let mm = |layer: &LayerPlan, object: Option<usize>, f: Feature| -> f64 { layer.paths.iter().filter(|p| p.feature == f && object.is_none_or(|o| p.object == o)).map(Path::length).sum() };
        for l in 0..stack.len() {
            // (not to the millimetre: the overlay's grid follows the size of what it is given, and
            // a band right at the two-thirds-of-a-line limit, or a patch right at the size that is
            // kept, falls either way)
            for f in [Feature::SolidInfill, Feature::SparseInfill, Feature::Bridge, Feature::TopSurface] {
                for (o, alone) in [(0, &alone_a), (1, &alone_b)] {
                    let (got, want) = (mm(&both[l], Some(o), f), mm(&alone[l], None, f));
                    assert!((got - want).abs() <= 0.1 * want + 2.0, "layer {l} object {o} {f:?}: {got} mm together, {want} mm alone");
                }
            }
        }
        // both slopes keep their band (about 130 mm of it each)
        assert!(solid_mm(&both[75]) > 240.0, "{}", solid_mm(&both[75]));
    }

    #[test]
    fn slopes_get_a_full_shell_behind_their_walls() {
        // a 60° cone, 30 mm tall: halfway up, the walls of the layers above step 0.12 mm inwards
        // per layer, so four of them still leave a band of sparse infill right behind the walls
        let mut cone = shapes::cylinder(30.0, 30.0 - 30.0 / 60f32.to_radians().tan(), 30.0, Some(96), Default::default(), Default::default()).unwrap();
        cone.translate(Vec3::new(100.0, 100.0, 0.0));
        let stack = LayerStack::new(30.0, 0.2, 0.2);
        let (regions, _) = slice_mesh(&cone, &stack.cut_planes());
        let on = SliceSettings::default();
        let off = SliceSettings { ensure_vertical_shell_thickness: false, ..Default::default() };
        let run = |s: &SliceSettings| plan(&[PlannerObject { regions: &regions, settings: s, cover: None, support: false, interface_object: None, ranges: &[] }], &stack, s);
        let (with, without) = (run(&on), run(&off));
        let l = 75;
        assert!(solid_mm(&without[l]) < 1.0, "{}", solid_mm(&without[l]));
        // a ring about 130 mm round and up to two lines wide: one wide line or two side by side
        let area: f64 = with[l].paths.iter().filter(|p| p.feature == Feature::SolidInfill).map(|p| p.length() * p.width).sum();
        assert!(solid_mm(&with[l]) > 120.0 && area > 50.0, "{} mm, {area} mm²", solid_mm(&with[l]));
        // a narrow band behind a slope is not a bridge
        assert!(!with[l].paths.iter().any(|p| p.feature == Feature::Bridge));
    }

    #[test]
    fn the_fill_behind_a_slope_follows_the_wall() {
        let mut cone = shapes::cylinder(30.0, 30.0 - 30.0 / 60f32.to_radians().tan(), 30.0, Some(96), Default::default(), Default::default()).unwrap();
        cone.translate(Vec3::new(100.0, 100.0, 0.0));
        let stack = LayerStack::new(30.0, 0.2, 0.2);
        let (regions, _) = slice_mesh(&cone, &stack.cut_planes());
        let s = SliceSettings::default();
        let layers = plan(&[PlannerObject { regions: &regions, settings: &s, cover: None, support: false, interface_object: None, ranges: &[] }], &stack, &s);
        let solid: Vec<&Path> = layers[75].paths.iter().filter(|p| p.feature == Feature::SolidInfill).collect();
        assert!(!solid.is_empty());
        for p in solid {
            // loops round the cone at the shell's own speed, not a zig-zag across the band:
            // no turn sharper than a right angle
            assert!(p.length() > 40.0 && p.speed <= s.vertical_shell_speed + 1e-9, "{} mm at {}", p.length(), p.speed);
            for w in p.pts.windows(3) {
                let (a, b, c) = (w[0], w[1], w[2]);
                let dot = (b[0] - a[0]) * (c[0] - b[0]) + (b[1] - a[1]) * (c[1] - b[1]);
                assert!(dot > 0.0, "sharp turn at {b:?}");
            }
        }
    }

    #[test]
    fn walls_slow_down_over_an_overhang() {
        let outer = |mesh: &only3d_geom::Mesh, s: &SliceSettings| {
            let stack = LayerStack::new(10.0, 0.2, 0.2);
            let (regions, _) = slice_mesh(mesh, &stack.cut_planes());
            let layers = plan(&[PlannerObject { regions: &regions, settings: s, cover: None, support: false, interface_object: None, ranges: &[] }], &stack, s);
            layers[25].paths.iter().find(|p| p.feature == Feature::OuterWall).cloned().unwrap()
        };
        let at = |mut m: only3d_geom::Mesh| {
            m.translate(Vec3::new(100.0, 100.0, 0.0));
            m
        };
        let s = SliceSettings::default();
        // a funnel that widens 0.3 mm a layer: 0.7 of the outer wall's width hangs in the air
        let funnel = at(shapes::cylinder(10.0, 25.0, 10.0, Some(96), Default::default(), Default::default()).unwrap());
        let wall = outer(&funnel, &s);
        assert_eq!(wall.limits.len(), wall.pts.len());
        assert!(wall.limits.iter().all(|v| *v == s.overhang_speeds[2]), "{:?}", &wall.limits[..4]);
        assert_eq!(wall.segment_speed(1), 30.0);
        // switched off, and on a straight wall, nothing slows down
        assert!(outer(&funnel, &SliceSettings { overhang_slowdown: false, ..Default::default() }).limits.is_empty());
        let post = at(shapes::cylinder(10.0, 10.0, 10.0, Some(96), Default::default(), Default::default()).unwrap());
        assert!(outer(&post, &s).limits.is_empty());
    }

    #[test]
    fn first_solid_layer_over_sparse_infill_is_a_bridge() {
        let mut block = shapes::cuboid(Vec3::new(40.0, 40.0, 10.0)).unwrap();
        block.translate(Vec3::new(100.0, 100.0, 0.0));
        let stack = LayerStack::new(10.0, 0.2, 0.2);
        let (regions, _) = slice_mesh(&block, &stack.cut_planes());
        let s = SliceSettings::default();
        let layers = plan(&[PlannerObject { regions: &regions, settings: &s, cover: None, support: false, interface_object: None, ranges: &[] }], &stack, &s);
        let bridged: Vec<usize> = layers.iter().filter(|l| l.paths.iter().any(|p| p.feature == Feature::Bridge)).map(|l| l.index).collect();
        // 50 layers, the top `top_layers` are shell: the lowest of them lies on sparse infill
        assert_eq!(bridged, vec![50 - s.top_layers as usize]);
        assert!(solid_mm(&layers[bridged[0]]) < 200.0 && solid_mm(&layers[bridged[0] + 1]) > 2000.0);
    }

    #[test]
    fn solid_fill_around_a_hole_is_two_zigzags() {
        // 40x40 square with an 8 mm hole: every 45° hatch line through the hole splits in two,
        // and the pieces must still chain into one zig-zag per side (the first H2D test tile
        // printed 61 separate lines with a travel between each)
        let sq: Vec<P> = vec![[0.0, 0.0], [40.0, 0.0], [40.0, 40.0], [0.0, 40.0]];
        let hole: Vec<P> = (0..48).rev().map(|i| {
            let a = i as f64 / 48.0 * std::f64::consts::TAU;
            [20.0 + 4.0 * a.cos(), 20.0 + 4.0 * a.sin()]
        }).collect();
        let area: Region = vec![vec![sq, hole]];
        let paths = fill_paths(&area, Feature::BottomSurface, 45.0, 0.457, 0.5, 50.0, 1.0, 0, 0.0);
        assert!(paths.len() <= 3, "{} separate fill paths", paths.len());
        let n: usize = paths.iter().map(|p| p.pts.len()).sum();
        assert!(n > 150, "{n} points");
    }

    /// Plan a 40 mm square tube with walls `wall` thick and return the paths of a mid layer.
    fn tube_mid_layer(wall: f64) -> Vec<Path> {
        let sq = |x0: f64, s: f64| -> Contour { vec![[x0, x0], [x0 + s, x0], [x0 + s, x0 + s], [x0, x0 + s]] };
        let mut hole = sq(100.0 + wall, 40.0 - 2.0 * wall);
        hole.reverse();
        let ring = poly::from_loops(&[sq(100.0, 40.0), hole]);
        let stack = LayerStack::new(10.0, 0.2, 0.2);
        let regions: Vec<Region> = vec![ring; stack.len()];
        let s = SliceSettings::default();
        plan(&[PlannerObject { regions: &regions, settings: &s, cover: None, support: true, interface_object: None, ranges: &[] }], &stack, &s).swap_remove(25).paths
    }

    #[test]
    fn thin_wall_whose_loops_meet_gets_no_infill() {
        // two loops a side need ~1.61 mm; at 1.6 mm the loops meet and the only area left is
        // the infill/wall overlap, which used to get a full-width extruded line every layer
        // (hex pen cup: +7 g and over-extruded walls)
        let paths = tube_mid_layer(1.6);
        let infill: Vec<&Path> = paths.iter().filter(|p| !matches!(p.feature, Feature::InnerWall | Feature::OuterWall)).collect();
        assert!(infill.is_empty(), "{} infill paths, {:.1} mm", infill.len(), infill.iter().map(|p| p.length()).sum::<f64>());
        assert_eq!(paths.len(), 4, "two loops on each side");
    }

    #[test]
    fn real_gap_between_wall_loops_is_still_filled() {
        // 2.4 mm leaves a ~0.8 mm gap between the outer and hole loops: that must not become a void
        let paths = tube_mid_layer(2.4);
        assert!(paths.iter().any(|p| p.feature == Feature::SparseInfill));
    }

    /// Arachne (`wall_generator: arachne`): a 0.3 mm fin that classic walls leave out gets a
    /// line, a 0.6 mm fin gets one line instead of a loop whose sides overlap, and the plastic
    /// laid matches the fin's area.
    #[test]
    fn arachne_fills_thin_fins_classic_skips_or_overfills() {
        let fin = |t: f64| -> Shape { vec![vec![[0.0, 0.0], [10.0, 0.0], [10.0, t], [0.0, t]]] };
        let h = 0.2;
        let classic = SliceSettings::default();
        let arachne = SliceSettings { wall_generator: WallGenerator::Arachne, ..Default::default() };
        let area_laid = |paths: &[Path]| -> f64 {
            paths
                .iter()
                .map(|p| {
                    let ws = if p.widths.is_empty() { vec![p.width; p.pts.len()] } else { p.widths.clone() };
                    p.pts.windows(2).zip(ws.windows(2)).map(|(q, w)| dist(q[0], q[1]) * SliceSettings::spacing((w[0] + w[1]) / 2.0, h)).sum::<f64>()
                        + if p.closed { dist(*p.pts.last().unwrap(), p.pts[0]) * SliceSettings::spacing(p.width, h) } else { 0.0 }
                })
                .sum()
        };
        assert!(walls_for_shape(&fin(0.3), 5, h, &classic, 0).walls.is_empty(), "classic leaves a 0.3 mm fin out");
        let thin = walls_for_shape(&fin(0.3), 5, h, &arachne, 0).walls.concat();
        assert_eq!(thin.len(), 1, "{thin:?}");
        assert!(!thin[0].closed && thin[0].widths.iter().all(|w| (*w - arachne.min_bead_width).abs() < 1e-9));

        let mid = walls_for_shape(&fin(0.6), 5, h, &arachne, 0).walls.concat();
        assert_eq!(mid.len(), 1, "one line, not a loop");
        let laid = area_laid(&mid);
        assert!(laid > 0.6 * 10.0 * 0.85 && laid < 0.6 * 10.0 * 1.1, "{laid:.2} mm² for 6 mm²");
        let overfilled = area_laid(&walls_for_shape(&fin(0.6), 5, h, &classic, 0).walls.concat());
        assert!(overfilled > laid * 1.3, "classic's loop overlaps itself: {overfilled:.2} vs {laid:.2}");
    }

    /// A thick part: Arachne's walls are classic's loops.
    #[test]
    fn arachne_walls_on_a_thick_part_are_the_classic_loops() {
        let sq: Shape = vec![vec![[0.0, 0.0], [20.0, 0.0], [20.0, 20.0], [0.0, 20.0]]];
        let classic = walls_for_shape(&sq, 5, 0.2, &SliceSettings::default(), 0);
        let arachne = walls_for_shape(&sq, 5, 0.2, &SliceSettings { wall_generator: WallGenerator::Arachne, ..Default::default() }, 0);
        let (cw, aw) = (classic.walls.concat(), arachne.walls.concat());
        assert_eq!(cw.len(), aw.len());
        for (a, b) in cw.iter().zip(&aw) {
            assert!((a.length() - b.length()).abs() < 0.05, "{} vs {}", a.length(), b.length());
            assert_eq!(a.feature, b.feature);
        }
        assert!((poly::region_area(&classic.infill_area) - poly::region_area(&arachne.infill_area)).abs() < 0.5);
    }

    /// A comb: a 50 x 30 block with a row of 2 mm slots cut 12 mm deep into one side, like the
    /// teeth of a patterned roller.
    fn comb() -> Region {
        let mut c: Contour = vec![[100.0, 100.0], [150.0, 100.0], [150.0, 130.0]];
        for k in (0..6).rev() {
            let x = 105.0 + 8.0 * k as f64;
            c.extend([[x + 2.0, 130.0], [x + 2.0, 118.0], [x, 118.0], [x, 130.0]]);
        }
        c.push([100.0, 130.0]);
        poly::from_loops(&[c])
    }

    #[test]
    fn sparse_infill_lines_are_joined_along_the_wall_not_across_the_part() {
        let stack = LayerStack::new(10.0, 0.2, 0.2);
        let regions: Vec<Region> = vec![comb(); stack.len()];
        for pattern in [InfillPattern::Grid, InfillPattern::Rectilinear] {
            let s = SliceSettings { infill_pattern: pattern, infill_density: 0.1, ..Default::default() };
            let layers = plan(&[PlannerObject { regions: &regions, settings: &s, cover: None, support: false, interface_object: None, ranges: &[] }], &stack, &s);
            let l = 25;
            let isl = walls_for_shape(&regions[l][0], l, 0.2, &s, 0);
            let sp = SliceSettings::spacing(s.infill_width, 0.2);
            let sparse: Vec<&Path> = layers[l].paths.iter().filter(|p| p.feature == Feature::SparseInfill).collect();
            assert!(!sparse.is_empty());
            let (mut lines, mut joins) = (0.0, 0.0);
            for p in &sparse {
                for w in p.pts.windows(2) {
                    // a stroke is a line of the pattern (at 45° or 135°) or runs along the edge
                    // of the infill area, half a line inside it (a little more round a corner)
                    let (dx, dy) = (w[1][0] - w[0][0], w[1][1] - w[0][1]);
                    if (dx.abs() - dy.abs()).abs() < 1e-6 * (dx.abs() + dy.abs()) {
                        lines += dist(w[0], w[1]);
                        continue;
                    }
                    joins += dist(w[0], w[1]);
                    for q in [w[0], w[1], [(w[0][0] + w[1][0]) / 2.0, (w[0][1] + w[1][1]) / 2.0]] {
                        let d = dist_to_boundary(&isl.infill_area, q);
                        assert!(d > sp / 2.0 - 0.02 && d < sp, "{pattern:?}: a join {d} mm from the wall at {q:?}");
                    }
                }
            }
            // the lines lay the density; the joins add to it, but stay a fraction of it
            let want = poly::region_area(&isl.infill_area) * s.infill_density / sp;
            assert!(lines > want * 0.75 && lines < want * 1.25, "{pattern:?}: {lines} mm of lines for {want}");
            assert!(joins > 0.0 && joins < lines * 0.5, "{pattern:?}: {joins} mm of joins on {lines} mm of lines");
        }
    }

    #[test]
    fn small_solid_patches_inside_the_object_are_left_sparse() {
        // a 30 mm block with a stud on its side that ends half way up: under the stud's top the
        // shell reaches a patch of the stud's inside. A small stud's patch is dropped, as in
        // Bambu Studio; a big one's stays solid.
        let run = |stud: f64| {
            let block = |with: bool| -> Region {
                let mut c: Contour = vec![[100.0, 100.0], [130.0, 100.0]];
                if with {
                    c.extend([[130.0, 115.0 - stud / 2.0], [130.0 + stud, 115.0 - stud / 2.0], [130.0 + stud, 115.0 + stud / 2.0], [130.0, 115.0 + stud / 2.0]]);
                }
                c.extend([[130.0, 130.0], [100.0, 130.0]]);
                poly::from_loops(&[c])
            };
            let stack = LayerStack::new(10.0, 0.2, 0.2);
            let regions: Vec<Region> = (0..stack.len()).map(|l| block(l < 25)).collect();
            let s = SliceSettings::default();
            let layers = plan(&[PlannerObject { regions: &regions, settings: &s, cover: None, support: false, interface_object: None, ranges: &[] }], &stack, &s);
            // two layers under the stud's top
            solid_mm(&layers[22])
        };
        assert!(run(2.4) < 1e-9, "{}", run(2.4));
        assert!(run(8.0) > 30.0, "{}", run(8.0));
    }

    #[test]
    fn plans_gyroid_infill() {
        let mut m = shapes::cuboid(Vec3::new(20.0, 20.0, 10.0)).unwrap();
        m.translate(Vec3::new(100.0, 100.0, 0.0));
        let stack = LayerStack::new(10.0, 0.2, 0.2);
        let (regions, _) = slice_mesh(&m, &stack.cut_planes());
        let s = SliceSettings { infill_pattern: InfillPattern::Gyroid, ..Default::default() };
        let layers = plan(&[PlannerObject { regions: &regions, settings: &s, cover: None, support: false, interface_object: None, ranges: &[] }], &stack, &s);
        let sparse = |l: &LayerPlan| l.paths.iter().filter(|p| p.feature == Feature::SparseInfill).map(|p| p.length()).sum::<f64>();
        let (a, b) = (sparse(&layers[20]), sparse(&layers[30]));
        assert!(a > 50.0 && b > 50.0, "{a} {b}");
        // the waves move with height
        let first = |l: &LayerPlan| l.paths.iter().find(|p| p.feature == Feature::SparseInfill).map(|p| p.pts[0]).unwrap();
        assert!(dist(first(&layers[20]), first(&layers[21])) > 0.01);
    }

    #[test]
    fn plans_a_cube() {
        let mut m = shapes::cuboid(Vec3::new(20.0, 20.0, 10.0)).unwrap();
        m.translate(Vec3::new(100.0, 100.0, 0.0));
        let stack = LayerStack::new(10.0, 0.2, 0.2);
        let (regions, _) = slice_mesh(&m, &stack.cut_planes());
        let s = SliceSettings::default();
        let layers = plan(&[PlannerObject { regions: &regions, settings: &s, cover: None, support: true, interface_object: None, ranges: &[] }], &stack, &s);
        assert_eq!(layers.len(), 50);
        let feats = |l: &LayerPlan| l.paths.iter().map(|p| p.feature).collect::<std::collections::BTreeSet<_>>();
        assert!(feats(&layers[0]).contains(&Feature::BottomSurface));
        assert!(feats(&layers[25]).contains(&Feature::SparseInfill));
        assert!(!feats(&layers[25]).contains(&Feature::TopSurface));
        assert!(feats(&layers[49]).contains(&Feature::TopSurface));
        assert!(feats(&layers[46]).contains(&Feature::SolidInfill));
        // outer wall is the last wall and inset by half a line width
        let outer: Vec<&Path> = layers[10].paths.iter().filter(|p| p.feature == Feature::OuterWall).collect();
        assert_eq!(outer.len(), 1);
        let xs: Vec<f64> = outer[0].pts.iter().map(|p| p[0]).collect();
        let xmin = xs.iter().cloned().fold(f64::INFINITY, f64::min);
        assert!((xmin - (90.0 + 0.21)).abs() < 1e-3, "{xmin}");
    }

    fn tube_layers(fuzzy: FuzzySkin) -> Vec<LayerPlan> {
        let sq = |x0: f64, s: f64| -> Contour { vec![[x0, x0], [x0 + s, x0], [x0 + s, x0 + s], [x0, x0 + s]] };
        let mut hole = sq(110.0, 20.0);
        hole.reverse();
        let ring = poly::from_loops(&[sq(100.0, 40.0), hole]);
        let stack = LayerStack::new(10.0, 0.2, 0.2);
        let regions: Vec<Region> = vec![ring; stack.len()];
        let s = SliceSettings { fuzzy_skin: fuzzy, wall_loops: 3, ..Default::default() };
        plan(&[PlannerObject { regions: &regions, settings: &s, cover: None, support: true, interface_object: None, ranges: &[] }], &stack, &s)
    }

    fn worst_offset(p: &Path, plain: &Path) -> f64 {
        let r: Region = vec![vec![plain.pts.clone()]];
        p.pts.iter().map(|&q| dist_to_boundary(&r, q)).fold(0.0, f64::max)
    }

    #[test]
    fn fuzzy_skin_roughens_only_the_outside_outer_wall() {
        let plain = tube_layers(FuzzySkin::None);
        let fuzzy = tube_layers(FuzzySkin::External);
        let outer = |l: &LayerPlan, outside: bool| -> Path {
            l.paths.iter().find(|p| p.feature == Feature::OuterWall && p.pts.iter().any(|q| q[0] < 105.0) == outside).unwrap().clone()
        };
        let (f, p) = (outer(&fuzzy[25], true), outer(&plain[25], true));
        // 160 mm around at 0.6..1.0 mm per point
        assert!(f.pts.len() > 150 && f.pts.len() < 270, "{}", f.pts.len());
        let w = worst_offset(&f, &p);
        assert!(w > 0.2 && w <= 0.3 + 1e-9, "jitter {w}");
        // the hole's outer wall, every inner wall and the first layer stay as they were
        assert_eq!(outer(&fuzzy[25], false).pts, outer(&plain[25], false).pts);
        let inner = |l: &LayerPlan| l.paths.iter().filter(|p| p.feature == Feature::InnerWall).map(|p| p.pts.clone()).collect::<Vec<_>>();
        assert_eq!(inner(&fuzzy[25]), inner(&plain[25]));
        assert_eq!(outer(&fuzzy[0], true).pts, outer(&plain[0], true).pts);
        // the same plate slices to the same G-code
        assert_eq!(tube_layers(FuzzySkin::External)[25].paths[0].pts, fuzzy[25].paths[0].pts);
    }

    #[test]
    fn fuzzy_skin_modes_pick_their_loops() {
        let plain = tube_layers(FuzzySkin::None);
        let count = |l: &LayerPlan, f: Feature| l.paths.iter().filter(|p| p.feature == f).map(|p| p.pts.len()).sum::<usize>();
        let all = tube_layers(FuzzySkin::All);
        // contour and hole outer walls both roughened, inner walls not
        assert!(count(&all[25], Feature::OuterWall) > 200);
        assert_eq!(count(&all[25], Feature::InnerWall), count(&plain[25], Feature::InnerWall));
        let every = tube_layers(FuzzySkin::AllWalls);
        assert!(count(&every[25], Feature::InnerWall) > 4 * count(&plain[25], Feature::InnerWall));
    }
}

