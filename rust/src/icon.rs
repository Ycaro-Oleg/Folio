//! Folio's app icon: a forest-green tile holding two sheets of paper, the front one with a
//! line of ink that ends in a green link dot. Every shape is a signed distance field, so
//! each size is rendered directly (no downscaling) and edges stay crisp from 16 to 256 px.
//!
//! main.rs sets it as the window icon; build.rs embeds it in Folio.exe. This file uses only
//! `std` because build.rs includes it as a module.

/// Straight (not premultiplied) RGBA pixels of the icon, `size` by `size`, rows top down.
pub fn rgba(size: u32) -> Vec<u8> {
    let n = size as f32;
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let c = shade([(x as f32 + 0.5) / n, (y as f32 + 0.5) / n], 1. / n);
            let a = c[3];
            let un = |v: f32| if a > 0. { (v / a * 255.).round().clamp(0., 255.) as u8 } else { 0 };
            out.extend([un(c[0]), un(c[1]), un(c[2]), (a * 255.).round() as u8]);
        }
    }
    out
}

const TILE_TOP: [f32; 3] = rgb(38, 112, 87);
const TILE_BOTTOM: [f32; 3] = rgb(24, 80, 62);
const BACK_SHEET: [f32; 3] = rgb(184, 212, 191);
const SHADOW: [f32; 3] = rgb(8, 36, 27);
const SHEET: [f32; 3] = rgb(255, 251, 236);
const INK: [f32; 3] = rgb(51, 51, 39);
const ACCENT: [f32; 3] = rgb(29, 94, 73);

const fn rgb(r: u8, g: u8, b: u8) -> [f32; 3] {
    [r as f32 / 255., g as f32 / 255., b as f32 / 255.]
}

/// Premultiplied color of the point `p` (unit square, y down); `px` is one pixel.
fn shade(p: [f32; 2], px: f32) -> [f32; 4] {
    let mut c = [0f32; 4];
    let mut paint = |rgb: [f32; 3], alpha: f32| {
        for i in 0..3 {
            c[i] = rgb[i] * alpha + c[i] * (1. - alpha);
        }
        c[3] = alpha + c[3] * (1. - alpha);
    };
    // Pixel coverage of a shape from its signed distance.
    let cover = |d: f32| (0.5 - d / px).clamp(0., 1.);
    let tile = rounded(p, [0.5, 0.5], [0.46, 0.46], 0.2, 0.);
    let t = p[1].clamp(0., 1.);
    paint(
        [0, 1, 2].map(|i| TILE_TOP[i] + (TILE_BOTTOM[i] - TILE_TOP[i]) * t),
        cover(tile),
    );
    let inside = cover(tile);
    paint(BACK_SHEET, cover(rounded(p, [0.565, 0.445], [0.19, 0.245], 0.04, 0.17)) * inside);
    // The front sheet, its soft shadow first.
    let (center, half, angle) = ([0.45, 0.545], [0.205, 0.255], -0.1);
    let lifted = rounded([p[0], p[1] - 0.022], center, half, 0.04, angle);
    paint(SHADOW, 0.32 * (0.5 - lifted / 0.05).clamp(0., 1.) * inside);
    let sheet = rounded(p, center, half, 0.04, angle);
    paint(SHEET, cover(sheet));
    // An S-shaped line of ink across the sheet, in sheet coordinates, ending in a link dot.
    let local = rotate([p[0] - center[0], p[1] - center[1]], -angle);
    let ink = wave(local) - 0.027;
    paint(INK, cover(ink).min(cover(sheet)));
    let dot = length([local[0] - 0.105, local[1] + 0.06]) - 0.048;
    paint(ACCENT, cover(dot));
    c
}

fn length(v: [f32; 2]) -> f32 {
    (v[0] * v[0] + v[1] * v[1]).sqrt()
}

fn rotate(v: [f32; 2], a: f32) -> [f32; 2] {
    let (s, c) = a.sin_cos();
    [v[0] * c - v[1] * s, v[0] * s + v[1] * c]
}

/// Signed distance to a rounded rectangle turned by `angle` radians around its center.
fn rounded(p: [f32; 2], center: [f32; 2], half: [f32; 2], radius: f32, angle: f32) -> f32 {
    let q = rotate([p[0] - center[0], p[1] - center[1]], -angle);
    let d = [q[0].abs() - half[0] + radius, q[1].abs() - half[1] + radius];
    length([d[0].max(0.), d[1].max(0.)]) + d[0].max(d[1]).min(0.) - radius
}

/// Distance to the ink line: two quadratic curves forming a gentle S, sampled as segments.
fn wave(p: [f32; 2]) -> f32 {
    const CURVES: [[[f32; 2]; 3]; 2] = [
        [[-0.115, 0.075], [-0.06, -0.075], [0.0, 0.015]],
        [[0.0, 0.015], [0.055, 0.1], [0.105, -0.06]],
    ];
    let mut best = f32::MAX;
    for [a, b, c] in CURVES {
        let at = |t: f32| {
            let u = 1. - t;
            [0, 1].map(|i| u * u * a[i] + 2. * u * t * b[i] + t * t * c[i])
        };
        let mut prev = a;
        for k in 1..=24 {
            let next = at(k as f32 / 24.);
            best = best.min(segment(p, prev, next));
            prev = next;
        }
    }
    best
}

fn segment(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (pa, ba) = ([p[0] - a[0], p[1] - a[1]], [b[0] - a[0], b[1] - a[1]]);
    let h = ((pa[0] * ba[0] + pa[1] * ba[1]) / (ba[0] * ba[0] + ba[1] * ba[1])).clamp(0., 1.);
    length([pa[0] - ba[0] * h, pa[1] - ba[1] * h])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn icon_layers_render_at_every_size() {
        for size in [16, 32, 256] {
            let px = rgba(size);
            assert_eq!(px.len(), (size * size * 4) as usize);
            let at = |x: u32, y: u32| {
                let i = ((y * size + x) * 4) as usize;
                [px[i], px[i + 1], px[i + 2], px[i + 3]]
            };
            // Transparent corners outside the rounded tile, an opaque tile edge,
            // the cream sheet in the middle-left and green at the link dot.
            assert_eq!(at(0, 0)[3], 0, "{size}");
            assert_eq!(at(size / 2, size * 93 / 100)[3], 255, "{size}");
            let sheet = at(size * 36 / 100, size * 74 / 100);
            assert!(sheet[0] > 240 && sheet[1] > 235, "{size}: {sheet:?}");
            if size >= 32 {
                let dot = at(size * 55 / 100, size * 47 / 100);
                assert!(dot[1] > dot[0] + 30, "{size}: {dot:?}");
            }
            // FOLIO_ICON_PREVIEW=1 writes build/qa-local/icon-<size>.png to look at.
            if std::env::var_os("FOLIO_ICON_PREVIEW").is_some() {
                let dir = std::path::Path::new(crate::terminal::root()).join("build/qa-local");
                std::fs::create_dir_all(&dir).unwrap();
                let file = std::fs::File::create(dir.join(format!("icon-{size}.png"))).unwrap();
                let mut enc = png::Encoder::new(file, size, size);
                enc.set_color(png::ColorType::Rgba);
                enc.set_depth(png::BitDepth::Eight);
                enc.write_header().unwrap().write_image_data(&px).unwrap();
            }
        }
    }
}
