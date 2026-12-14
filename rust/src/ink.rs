//! Ink: the warm palette, pointer smoothing and velocity-thinned, tapered strokes.
//!
//! Strokes are stored as the filtered pointer samples (one per frame), so the spacing
//! between points encodes drawing speed. Rendering derives a pressure-like radius from
//! that spacing, tapers both ends, subdivides with centripetal Catmull-Rom and builds a
//! feathered triangle ribbon. PNG export ([`raster`]) fills the same outline with
//! tiny-skia, so a linked sketch looks exactly like the board.
use super::*;
use std::sync::Arc;

/// Six warm inks that sit on cream paper: graphite, vermilion, ochre, leaf, indigo, plum.
pub(crate) const INKS: [Color32; 6] = [
    Color32::from_rgb(51, 51, 39),
    Color32::from_rgb(196, 66, 44),
    Color32::from_rgb(196, 128, 22),
    Color32::from_rgb(40, 118, 80),
    Color32::from_rgb(44, 92, 152),
    Color32::from_rgb(130, 72, 138),
];
/// The same inks on Night paper: graphite turns to chalk and the hues lift so every stroke
/// keeps its contrast on the dark board.
const NIGHT_INKS: [Color32; 6] = [
    Color32::from_rgb(228, 222, 205),
    Color32::from_rgb(240, 124, 100),
    Color32::from_rgb(232, 178, 74),
    Color32::from_rgb(112, 196, 148),
    Color32::from_rgb(128, 168, 234),
    Color32::from_rgb(200, 150, 214),
];
/// Highlighter versions of the inks, painted translucent.
const MARKS: [[u8; 3]; 6] = [
    [150, 146, 128],
    [246, 112, 92],
    [255, 202, 40],
    [110, 206, 140],
    [96, 166, 238],
    [196, 136, 222],
];
pub(crate) const INK_NAMES: [&str; 6] = ["Graphite", "Vermilion", "Ochre", "Leaf", "Indigo", "Plum"];
/// Full-pressure stroke diameter for S, M, L.
const PEN_SIZES: [f32; 3] = [1.8, 3.0, 5.6];
const MARK_SIZES: [f32; 3] = [10., 17., 28.];
const MARK_ALPHA: u8 = 105;

/// Ink color for the board theme (`dark` is Night paper).
pub(crate) fn ink_on(pen: Pen, dark: bool) -> Color32 {
    let i = (pen.color as usize).min(5);
    if dark {
        NIGHT_INKS[i]
    } else {
        INKS[i]
    }
}
/// Ink color on the active theme.
pub(crate) fn ink(pen: Pen) -> Color32 {
    ink_on(pen, t().dark)
}
/// Bright, opaque version of an ink (the highlighter hue).
pub(crate) fn light(pen: Pen) -> Color32 {
    let [r, g, b] = MARKS[(pen.color as usize).min(5)];
    Color32::from_rgb(r, g, b)
}
/// Paint color of a stroke (premultiplied; highlighters are translucent).
pub(crate) fn color_on(pen: Pen, dark: bool) -> Color32 {
    if pen.marker {
        let [r, g, b] = MARKS[(pen.color as usize).min(5)];
        Color32::from_rgba_unmultiplied(r, g, b, if dark { MARK_ALPHA - 65 } else { MARK_ALPHA })
    } else {
        ink_on(pen, dark)
    }
}
/// Paint color of a stroke on the active theme.
pub(crate) fn color(pen: Pen) -> Color32 {
    color_on(pen, t().dark)
}
/// Largest half-width a stroke with this pen can reach.
pub(crate) fn radius(pen: Pen) -> f32 {
    let i = (pen.size as usize).min(2);
    0.5 * if pen.marker {
        MARK_SIZES[i]
    } else {
        PEN_SIZES[i]
    }
}

/// Add a pointer sample to a stroke being drawn. Streamlines the input (the stored point
/// moves part of the way toward the pointer) and drops samples closer than `min`.
pub(crate) fn feed(pts: &mut Vec<[f32; 2]>, raw: Pos2, min: f32) {
    let Some(&last) = pts.last() else {
        pts.push(raw.into());
        return;
    };
    let last = Pos2::from(last);
    let p = last + (raw - last) * 0.62;
    if p.distance(last) >= min {
        pts.push(p.into());
    }
}
/// End a stroke exactly where the pointer was released.
pub(crate) fn finish(pts: &mut Vec<[f32; 2]>, raw: Pos2) {
    if pts.last().is_none_or(|l| Pos2::from(*l).distance(raw) > 0.4) {
        pts.push(raw.into());
    }
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    1. - (1. - t) * (1. - t)
}
/// Sparse polylines (old boards, agents drawing through the bridge) are not per-frame
/// pointer samples: they keep full weight and straight segments between their points.
fn sparse(pts: &[Pos2], pen: Pen) -> bool {
    if pts.len() < 2 {
        return false;
    }
    // A rectangle from the bridge is five points; a hand stroke that short is a dot or a flick.
    if pts.len() <= 5 {
        return true;
    }
    let mut seg: Vec<f32> = pts.windows(2).map(|w| w[0].distance(w[1])).collect();
    seg.sort_by(f32::total_cmp);
    seg[seg.len() / 2] > (9. + radius(pen) * 5.) * 2.5
}
/// Radius at each stored point from drawing speed (sample spacing), before tapering.
fn radii(pts: &[Pos2], pen: Pen) -> Vec<f32> {
    let max = radius(pen);
    let n = pts.len();
    if pen.marker || n < 2 {
        return vec![max; n];
    }
    let seg: Vec<f32> = (0..n)
        .map(|i| if i == 0 { 0. } else { pts[i].distance(pts[i - 1]) })
        .collect();
    // Spacing between per-frame samples is a proxy for speed: fast strokes thin out.
    let fast = 9. + max * 5.;
    if sparse(pts, pen) {
        return vec![max; n];
    }
    let mut out = Vec::with_capacity(n);
    let mut pressure = 0.;
    for i in 0..n {
        let speed = if i == 0 {
            seg.get(1).copied().unwrap_or(0.)
        } else if i + 1 < n {
            0.5 * (seg[i] + seg[i + 1])
        } else {
            seg[i]
        };
        let target = 1. - 0.62 * (speed / fast).clamp(0., 1.).powf(0.8);
        pressure = if i == 0 {
            target
        } else {
            pressure + (target - pressure) * 0.35
        };
        out.push(max * (0.4 + 0.6 * pressure));
    }
    out
}
/// Thin both ends of a sampled stroke by arc length: a soft start and a longer tail.
fn taper(s: &mut [(Pos2, f32)], pen: Pen) {
    if pen.marker || s.len() < 2 {
        return;
    }
    let max = radius(pen);
    let mut along = vec![0.; s.len()];
    for i in 1..s.len() {
        along[i] = along[i - 1] + s[i].0.distance(s[i - 1].0);
    }
    let total = along[s.len() - 1];
    let start = (total * 0.2).min(6. + max * 5.).max(0.01);
    let end = (total * 0.32).min(10. + max * 9.).max(0.01);
    for (p, a) in s.iter_mut().zip(along) {
        p.1 *= (0.22 + 0.78 * ease(a / start)) * (0.12 + 0.88 * ease((total - a) / end));
    }
}
/// Centripetal Catmull-Rom point between `b` and `c`.
fn catmull(a: Vec2, b: Vec2, c: Vec2, d: Vec2, t: f32) -> Vec2 {
    let k = |p: Vec2, q: Vec2| (q - p).length().sqrt().max(1e-3);
    let (t0, t1) = (0., k(a, b));
    let t2 = t1 + k(b, c);
    let t3 = t2 + k(c, d);
    let t = t1 + (t2 - t1) * t;
    let lerp = |p: Vec2, q: Vec2, s0: f32, s1: f32| p * ((s1 - t) / (s1 - s0)) + q * ((t - s0) / (s1 - s0));
    let a1 = lerp(a, b, t0, t1);
    let a2 = lerp(b, c, t1, t2);
    let a3 = lerp(c, d, t2, t3);
    let b1 = lerp(a1, a2, t0, t2);
    let b2 = lerp(a2, a3, t1, t3);
    lerp(b1, b2, t1, t2)
}
/// Smoothed centerline with radii, in stroke units. `step` is the target spacing.
pub(crate) fn samples(line: &[[f32; 2]], pen: Pen, step: f32) -> Vec<(Pos2, f32)> {
    let pts: Vec<Pos2> = line.iter().map(|p| Pos2::from(*p)).collect();
    let n = pts.len();
    if n == 0 {
        return vec![];
    }
    let rad = radii(&pts, pen);
    let straight = sparse(&pts, pen);
    if n == 1 {
        return vec![(pts[0], rad[0] * if pen.marker { 1. } else { 0.95 })];
    }
    let v = |i: isize| -> Vec2 {
        if i < 0 {
            pts[0].to_vec2() * 2. - pts[1].to_vec2()
        } else if i as usize >= n {
            pts[n - 1].to_vec2() * 2. - pts[n - 2].to_vec2()
        } else {
            pts[i as usize].to_vec2()
        }
    };
    let mut out = vec![(pts[0], rad[0])];
    for i in 0..n - 1 {
        let len = pts[i].distance(pts[i + 1]);
        let k = ((len / step.max(0.05)).ceil() as usize).clamp(1, if straight { 48 } else { 24 });
        let i = i as isize;
        for s in 1..=k {
            let t = s as f32 / k as f32;
            let p = if straight {
                v(i) + (v(i + 1) - v(i)) * t
            } else {
                catmull(v(i - 1), v(i), v(i + 1), v(i + 2), t)
            };
            let r = rad[i as usize] + (rad[i as usize + 1] - rad[i as usize]) * t;
            if p.x.is_finite() && p.y.is_finite() {
                out.push((p.to_pos2(), r));
            }
        }
    }
    taper(&mut out, pen);
    out
}
fn tangents(s: &[(Pos2, f32)]) -> Vec<Vec2> {
    let n = s.len();
    let mut prev = Vec2::X;
    (0..n)
        .map(|i| {
            let a = s[i.saturating_sub(1)].0;
            let b = s[(i + 1).min(n - 1)].0;
            let d = b - a;
            if d.length_sq() > 1e-8 {
                prev = d.normalized();
            }
            prev
        })
        .collect()
}
/// Append a filled disc with a feathered rim.
pub(crate) fn disc(m: &mut Mesh, c: Pos2, r: f32, col: Color32, aa: f32) {
    let segs = ((r * 1.2) as usize).clamp(8, 40);
    let core = (r - aa * 0.5).max(0.);
    let col = if r < aa * 0.5 {
        col.gamma_multiply((2. * r / aa).max(0.))
    } else {
        col
    };
    let base = m.vertices.len() as u32;
    m.colored_vertex(c, col);
    for k in 0..segs {
        let a = std::f32::consts::TAU * k as f32 / segs as f32;
        let d = vec2(a.cos(), a.sin());
        m.colored_vertex(c + d * core, col);
        m.colored_vertex(c + d * (r + aa * 0.5), Color32::TRANSPARENT);
    }
    for k in 0..segs as u32 {
        let j = (k + 1) % segs as u32;
        let (i0, o0, i1, o1) = (base + 1 + 2 * k, base + 2 + 2 * k, base + 1 + 2 * j, base + 2 + 2 * j);
        m.add_triangle(base, i0, i1);
        m.add_triangle(i0, o0, o1);
        m.add_triangle(i0, o1, i1);
    }
}
/// Append a feathered ribbon with round caps along screen-space samples.
/// Opaque strokes also get discs at sharp joins; translucent ones stay a single layer.
pub(crate) fn ribbon(m: &mut Mesh, s: &[(Pos2, f32)], col: Color32, aa: f32) {
    let n = s.len();
    if n == 0 {
        return;
    }
    if n == 1 || s.iter().all(|p| p.0.distance(s[0].0) < 0.05) {
        let r = s.iter().map(|p| p.1).fold(0., f32::max);
        disc(m, s[0].0, r, col, aa);
        return;
    }
    let tan = tangents(s);
    let shade = |r: f32| {
        if r < aa * 0.5 {
            col.gamma_multiply((2. * r / aa).max(0.))
        } else {
            col
        }
    };
    let base = m.vertices.len() as u32;
    for i in 0..n {
        let (c, r) = s[i];
        let nrm = tan[i].rot90();
        let core = (r - aa * 0.5).max(0.);
        let outer = r + aa * 0.5;
        let c_in = shade(r);
        m.colored_vertex(c + nrm * outer, Color32::TRANSPARENT);
        m.colored_vertex(c + nrm * core, c_in);
        m.colored_vertex(c - nrm * core, c_in);
        m.colored_vertex(c - nrm * outer, Color32::TRANSPARENT);
    }
    for i in 0..n as u32 - 1 {
        let a = base + 4 * i;
        let b = a + 4;
        for k in 0..3 {
            m.add_triangle(a + k, a + k + 1, b + k + 1);
            m.add_triangle(a + k, b + k + 1, b + k);
        }
    }
    // Round caps: half discs that share the ribbon's end edge (no double blending).
    for (i, dir) in [(n - 1, 1.), (0, -1.)] {
        let (c, r) = s[i];
        let t = tan[i] * dir;
        let nrm = tan[i].rot90();
        let segs = ((r * 0.9) as usize).clamp(4, 20);
        let core = (r - aa * 0.5).max(0.);
        let c_in = shade(r);
        let center = m.vertices.len() as u32;
        m.colored_vertex(c, c_in);
        for k in 0..=segs {
            let a = std::f32::consts::PI * k as f32 / segs as f32;
            // From the left edge, around the tip, to the right edge (start cap mirrors).
            let side = if dir > 0. { nrm } else { -nrm };
            let d = side * a.cos() + t * a.sin();
            m.colored_vertex(c + d * core, c_in);
            m.colored_vertex(c + d * (r + aa * 0.5), Color32::TRANSPARENT);
        }
        for k in 0..segs as u32 {
            let (i0, o0) = (center + 1 + 2 * k, center + 2 + 2 * k);
            let (i1, o1) = (i0 + 2, o0 + 2);
            m.add_triangle(center, i0, i1);
            m.add_triangle(i0, o0, o1);
            m.add_triangle(i0, o1, i1);
        }
    }
    if col.a() == 255 {
        for i in 1..n - 1 {
            if tan[i - 1].dot(tan[i + 1]) < 0.82 {
                disc(m, s[i].0, s[i].1, col, aa);
            }
        }
    }
}
/// Blend toward paper; used to preview strokes the eraser is about to remove.
pub(crate) fn faded(c: Color32) -> Color32 {
    if c.a() < 255 {
        return c.gamma_multiply(0.3);
    }
    let p = t().paper;
    let mix = |a: u8, b: u8| (a as f32 * 0.28 + b as f32 * 0.72) as u8;
    Color32::from_rgb(mix(c.r(), p.r()), mix(c.g(), p.g()), mix(c.b(), p.b()))
}
/// Paint one stroke (stroke units) at screen `at` with zoom `z`.
pub(crate) fn stroke(m: &mut Mesh, line: &[[f32; 2]], pen: Pen, at: Pos2, z: f32, aa: f32, fade: bool) {
    let s: Vec<_> = samples(line, pen, 2.6 / z.max(0.05))
        .into_iter()
        .map(|(p, r)| (at + p.to_vec2() * z, r * z))
        .collect();
    let col = color(pen);
    ribbon(m, &s, if fade { faded(col) } else { col }, aa);
}
/// An item's tessellated ink, kept between frames (see [`paint`]).
struct Kept {
    /// Hash of everything the meshes depend on except their position.
    key: u64,
    at: Pos2,
    /// Pass number of the last frame that painted it.
    used: u64,
    /// Highlighters, then pens.
    meshes: [Arc<Mesh>; 2],
}
thread_local! {
    static KEPT: std::cell::RefCell<HashMap<u64, Kept>> = Default::default();
}
/// Hash of an item's strokes and of how they are drawn (zoom, pixel size, theme, erase
/// preview): equal keys produce identical meshes up to translation.
fn ink_key(o: &Item, z: f32, aa: f32, erase: &[usize]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    (z.to_bits(), aa.to_bits(), t().dark, erase).hash(&mut h);
    for (i, l) in o.lines.iter().enumerate() {
        let pen = o.stroke_pen(i);
        (pen.color, pen.size, pen.marker, l.len()).hash(&mut h);
        for q in l {
            h.write_u64(u64::from(q[0].to_bits()) << 32 | u64::from(q[1].to_bits()));
        }
    }
    h.finish()
}
/// Paint all strokes of a sketch or drawing. Highlighters go underneath the pens.
/// `erase` lists stroke indices previewed as erased.
///
/// Tessellation is the costly part of a board frame, so the meshes are kept per item:
/// hovering, selecting or redrawing reuses them as they are, and panning only moves their
/// vertices. They are rebuilt when the strokes, the zoom, the theme or the erase preview
/// change. Entries unused for a few seconds are dropped.
pub(crate) fn paint(p: &Painter, o: &Item, at: Pos2, z: f32, erase: &[usize]) {
    let aa = 1. / p.ctx().pixels_per_point();
    let key = ink_key(o, z, aa, erase);
    let pass = p.ctx().cumulative_pass_nr();
    let meshes = KEPT.with(|kept| {
        let mut kept = kept.borrow_mut();
        if pass % 240 == 0 {
            kept.retain(|_, e| pass.saturating_sub(e.used) < 240);
        }
        if let Some(e) = kept.get_mut(&o.id).filter(|e| e.key == key) {
            let d = at - e.at;
            if d != Vec2::ZERO {
                for m in e.meshes.iter_mut().filter(|m| !m.is_empty()) {
                    Arc::make_mut(m).translate(d);
                }
                e.at = at;
            }
            e.used = pass;
            return e.meshes.clone();
        }
        let mut marks = Mesh::default();
        let mut pens = Mesh::default();
        for (i, line) in o.lines.iter().enumerate() {
            let pen = o.stroke_pen(i);
            let mesh = if pen.marker { &mut marks } else { &mut pens };
            stroke(mesh, line, pen, at, z, aa, erase.contains(&i));
        }
        let meshes = [Arc::new(marks), Arc::new(pens)];
        kept.insert(o.id, Kept { key, at, used: pass, meshes: meshes.clone() });
        meshes
    });
    for m in meshes {
        if !m.is_empty() {
            p.add(Shape::Mesh(m));
        }
    }
}
/// Closed outline of a stroke for path filling (stroke units, scaled by `scale`).
fn outline(s: &[(Pos2, f32)], scale: f32) -> Vec<Pos2> {
    let n = s.len();
    let tan = tangents(s);
    let mut left = vec![];
    let mut right = vec![];
    for i in 0..n {
        let nrm = tan[i].rot90();
        left.push(s[i].0 + nrm * s[i].1);
        right.push(s[i].0 - nrm * s[i].1);
    }
    let mut poly = left.clone();
    let arc = |poly: &mut Vec<Pos2>, c: Pos2, r: f32, side: Vec2, t: Vec2| {
        for k in 1..12 {
            let a = std::f32::consts::PI * k as f32 / 12.;
            poly.push(c + (side * a.cos() + t * a.sin()) * r);
        }
    };
    let (c, r) = s[n - 1];
    arc(&mut poly, c, r, tan[n - 1].rot90(), tan[n - 1]);
    poly.extend(right.iter().rev());
    let (c, r) = s[0];
    arc(&mut poly, c, r, -tan[0].rot90(), -tan[0]);
    poly.iter().map(|p| (p.to_vec2() * scale).to_pos2()).collect()
}
/// Rasterize an item's strokes into a pixmap whose origin is the item's drawing area.
/// Always in the Paper inks: linked and exported images stay on Paper.
pub(crate) fn raster(pix: &mut tiny_skia::Pixmap, o: &Item, scale: f32) {
    raster_at(pix, o, scale, Vec2::ZERO);
}
/// [`raster`] with the drawing area's origin at pixel `at` (board exports, see export.rs).
pub(crate) fn raster_at(pix: &mut tiny_skia::Pixmap, o: &Item, scale: f32, at: Vec2) {
    let place = tiny_skia::Transform::from_translate(at.x, at.y);
    for markers in [true, false] {
        for (i, line) in o.lines.iter().enumerate() {
            let pen = o.stroke_pen(i);
            if pen.marker != markers || line.is_empty() {
                continue;
            }
            let c = color_on(pen, false).to_srgba_unmultiplied();
            let mut paint = tiny_skia::Paint::default();
            paint.set_color_rgba8(c[0], c[1], c[2], c[3]);
            paint.anti_alias = true;
            let s = samples(line, pen, 1.);
            let mut path = tiny_skia::PathBuilder::new();
            if s.len() == 1 || s.iter().all(|p| p.0.distance(s[0].0) < 0.05) {
                let r = s.iter().map(|p| p.1).fold(0., f32::max);
                path.push_circle(s[0].0.x * scale, s[0].0.y * scale, r.max(0.3) * scale);
            } else {
                let poly = outline(&s, scale);
                path.move_to(poly[0].x, poly[0].y);
                for q in &poly[1..] {
                    path.line_to(q.x, q.y);
                }
                path.close();
            }
            if let Some(path) = path.finish() {
                pix.fill_path(&path, &paint, tiny_skia::FillRule::Winding, place, None);
            }
        }
    }
}
/// Shortest distance between segments `p1-p2` and `q1-q2`.
pub(crate) fn segment_distance(p1: Pos2, p2: Pos2, q1: Pos2, q2: Pos2) -> f32 {
    let cross = |a: Vec2, b: Vec2| a.x * b.y - a.y * b.x;
    let (d1, d2) = (p2 - p1, q2 - q1);
    let den = cross(d1, d2);
    if den.abs() > 1e-9 {
        let t = cross(q1 - p1, d2) / den;
        let u = cross(q1 - p1, d1) / den;
        if (0. ..=1.).contains(&t) && (0. ..=1.).contains(&u) {
            return 0.;
        }
    }
    let point = |p: Pos2, a: Pos2, b: Pos2| {
        let ab = b - a;
        let t = if ab.length_sq() > 0. {
            ((p - a).dot(ab) / ab.length_sq()).clamp(0., 1.)
        } else {
            0.
        };
        p.distance(a + ab * t)
    };
    point(p1, q1, q2)
        .min(point(p2, q1, q2))
        .min(point(q1, p1, p2))
        .min(point(q2, p1, p2))
}
/// Does the path `a-b` pass within `reach` of the stroke?
pub(crate) fn touches(line: &[[f32; 2]], a: Pos2, b: Pos2, reach: f32) -> bool {
    match line {
        [] => false,
        [p] => segment_distance(Pos2::from(*p), Pos2::from(*p), a, b) <= reach,
        _ => line
            .windows(2)
            .any(|w| segment_distance(Pos2::from(w[0]), Pos2::from(w[1]), a, b) <= reach),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn wobble(n: usize, step: f32) -> Vec<[f32; 2]> {
        (0..n)
            .map(|i| {
                let x = i as f32 * step;
                [x, (x * 0.05).sin() * 20.]
            })
            .collect()
    }
    #[test]
    fn smoothing_is_dense_continuous_and_passes_through_points() {
        let line = wobble(12, 18.);
        let s = samples(&line, Pen::default(), 2.);
        assert!(s.len() > line.len() * 6, "subdivides: {}", s.len());
        assert!(s.windows(2).all(|w| w[0].0.distance(w[1].0) < 4.));
        // Every stored point is on the curve (Catmull-Rom interpolates).
        for p in &line {
            let p = Pos2::from(*p);
            assert!(s.iter().any(|q| q.0.distance(p) < 0.01));
        }
    }
    #[test]
    fn fast_strokes_are_thinner_and_ends_taper() {
        let pen = Pen::default();
        let slow = radii(&wobble(60, 2.).iter().map(|p| Pos2::from(*p)).collect::<Vec<_>>(), pen);
        let fast = radii(&wobble(60, 30.).iter().map(|p| Pos2::from(*p)).collect::<Vec<_>>(), pen);
        let mid = |r: &[f32]| r[r.len() / 2];
        assert!(mid(&fast) < mid(&slow) * 0.75, "{} vs {}", mid(&fast), mid(&slow));
        let s = samples(&wobble(60, 2.), pen, 1.);
        let r: Vec<f32> = s.iter().map(|p| p.1).collect();
        assert!(r[0] < mid(&r) * 0.5 && *r.last().unwrap() < mid(&r) * 0.3);
        // Sparse polylines (old boards, agents) keep their full weight in the middle.
        let line = samples(&[[10., 10.], [90., 90.]], pen, 1.);
        assert!((mid(&line.iter().map(|p| p.1).collect::<Vec<_>>()) - radius(pen)).abs() < 1e-3);
        // Highlighters keep a constant width.
        let marker = Pen {
            marker: true,
            ..pen
        };
        let m = radii(&wobble(20, 30.).iter().map(|p| Pos2::from(*p)).collect::<Vec<_>>(), marker);
        assert!(m.iter().all(|r| (*r - radius(marker)).abs() < 1e-4));
    }
    #[test]
    fn input_filter_streamlines_and_finishes_at_release() {
        let mut pts = vec![];
        feed(&mut pts, pos2(0., 0.), 0.5);
        feed(&mut pts, pos2(10., 0.), 0.5);
        assert_eq!(pts.len(), 2);
        assert!((pts[1][0] - 6.2).abs() < 1e-4, "moves part of the way");
        feed(&mut pts, pos2(6.4, 0.), 0.5);
        assert_eq!(pts.len(), 2, "drops samples closer than the minimum");
        finish(&mut pts, pos2(12., 0.));
        assert_eq!(*pts.last().unwrap(), [12., 0.]);
    }
    #[test]
    fn eraser_reach() {
        let line = vec![[0., 0.], [100., 0.]];
        assert!(touches(&line, pos2(50., -20.), pos2(50., 20.), 1.));
        assert!(touches(&line, pos2(50., 5.), pos2(60., 5.), 6.));
        assert!(!touches(&line, pos2(50., 9.), pos2(60., 9.), 6.));
        assert!(touches(&[[3., 3.]], pos2(0., 0.), pos2(0., 6.), 3.5));
    }
}
